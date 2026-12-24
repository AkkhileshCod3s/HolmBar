//! Dynamic runtime bindings to the official `sherpa-onnx` C API
//! (`sherpa-onnx-c-api.dll`).
//!
//! Loading at runtime avoids adding C++ build dependencies or new Rust crates
//! while letting users keep model files and runtime DLLs separate from the
//! HolmBar executable (by default under `data\voice\`). When the DLL or models
//! are not present, the voice engine falls back cleanly to Windows speech
//! recognition.

use std::ffi::{CStr, CString, c_char, c_float, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LoadLibraryExW,
};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::HSTRING;

use crate::config::data_dir;
use crate::log;

/// Hardware capability tier used to pick model precision and CPU thread counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardwareTier {
    /// < 8 GB RAM, <= 4 logical cores, or no AVX2: prefer int8 and minimal threads.
    Low,
    /// Mid-range desktop/laptop: lightweight KWS, balanced streaming ASR.
    Balanced,
    /// >= 16 GB RAM, >= 8 logical cores, and AVX2: allow higher-quality ASR.
    High,
}

/// Detected CPU/memory profile; never requires a GPU or assumes AVX2 support.
#[derive(Clone, Copy, Debug)]
pub struct HardwareProfile {
    pub ram_gb: u64,
    pub cores: usize,
    pub has_avx2: bool,
    pub tier: HardwareTier,
    pub prefer_int8_asr: bool,
    pub kws_threads: c_int,
    pub asr_threads: c_int,
    pub tts_threads: c_int,
    pub max_active_paths: c_int,
}

impl HardwareProfile {
    pub fn detect() -> Self {
        let ram_gb = total_ram_gb();
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2);
        #[cfg(target_arch = "x86_64")]
        let has_avx2 = std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(target_arch = "x86_64"))]
        let has_avx2 = false;

        let tier = if ram_gb < 8 || cores <= 4 || !has_avx2 {
            HardwareTier::Low
        } else if ram_gb >= 16 && cores >= 8 {
            HardwareTier::High
        } else {
            HardwareTier::Balanced
        };

        let (prefer_int8_asr, asr_threads, tts_threads, max_active_paths) = match tier {
            HardwareTier::Low => (true, 1, 1, 2),
            HardwareTier::Balanced => (true, 2, 1, 4),
            // Prefer full-precision fp32 on High tier when installed for better
            // accuracy on fast/fluent speech; falls back to int8 automatically.
            HardwareTier::High => (false, (cores / 2).clamp(2, 4) as c_int, 2, 4),
        };

        Self {
            ram_gb,
            cores,
            has_avx2,
            tier,
            prefer_int8_asr,
            // Wake-word monitoring stays lightweight (1 thread, int8 preferred) on every PC.
            kws_threads: 1,
            asr_threads,
            tts_threads,
            max_active_paths,
        }
    }
}

fn total_ram_gb() -> u64 {
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
        mem.ullTotalPhys / (1024 * 1024 * 1024)
    } else {
        8
    }
}

/// Configurable directories/files for `sherpa-onnx` runtime and ONNX models.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SherpaPaths {
    pub sherpa_dir: String,
    pub kws_model_dir: String,
    pub asr_model_dir: String,
    pub vad_model_path: String,
    pub tts_model_dir: String,
}

impl SherpaPaths {
    /// Directory containing the HolmBar executable, used to locate bundled
    /// default runtime DLLs and lightweight models regardless of CWD.
    fn bundled_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("voice")))
            .unwrap_or_else(|| PathBuf::from("voice"))
    }

    fn user_dir() -> PathBuf {
        data_dir().join("voice")
    }

    /// Resolves a candidate path across: explicit config path -> user data dir
    /// (optional downloaded upgrades that survive updates) -> bundled exe dir.
    fn resolve(&self, explicit: &str, relative: &str, check: impl Fn(&Path) -> bool) -> PathBuf {
        if !explicit.trim().is_empty() {
            return PathBuf::from(explicit.trim());
        }
        if !self.sherpa_dir.trim().is_empty() {
            return PathBuf::from(self.sherpa_dir.trim()).join(relative);
        }
        let user = Self::user_dir().join(relative);
        if check(&user) {
            return user;
        }
        let bundled = Self::bundled_dir().join(relative);
        if check(&bundled) {
            return bundled;
        }
        user
    }

    pub fn dll_path(&self) -> PathBuf {
        self.resolve("", "sherpa-onnx-c-api.dll", |p| p.is_file())
    }

    pub fn kws_dir(&self) -> PathBuf {
        self.resolve(&self.kws_model_dir, "kws", |p| p.is_dir())
    }

    pub fn asr_dir(&self) -> PathBuf {
        self.resolve(&self.asr_model_dir, "asr", |p| p.is_dir())
    }

    pub fn vad_path(&self) -> PathBuf {
        self.resolve(&self.vad_model_path, "silero_vad.onnx", |p| p.is_file())
    }

    pub fn tts_dir(&self) -> PathBuf {
        self.resolve(&self.tts_model_dir, "tts", |p| p.is_dir())
    }

    /// Validates that required runtime and default model files exist before
    /// attempting to load `sherpa-onnx`.
    pub fn validate(&self) -> Result<(), String> {
        let dll = self.dll_path();
        if !dll.is_file() {
            return Err(format!("missing sherpa-onnx-c-api.dll at {}", dll.display()));
        }
        if let Some(dir) = dll.parent() {
            let ort = dir.join("onnxruntime.dll");
            if !ort.is_file() {
                log::debug(&format!("voice: onnxruntime.dll not found next to {}", dll.display()));
            }
        }
        let kws = self.kws_dir();
        if !kws.join("tokens.txt").is_file() || !kws.join("keywords.txt").is_file() {
            return Err(format!("missing KWS tokens.txt or keywords.txt in {}", kws.display()));
        }
        let asr = self.asr_dir();
        if !asr.join("tokens.txt").is_file() {
            return Err(format!("missing ASR tokens.txt in {}", asr.display()));
        }
        Ok(())
    }
}

/// True when the bundled voice runtime and model folders exist under `voice_dir`:
/// `asr/`, `kws/`, `sherpa-onnx-c-api.dll`, and `onnxruntime.dll`.
pub fn bundled_files_present_in(voice_dir: &Path) -> bool {
    voice_dir.join("asr").is_dir()
        && voice_dir.join("kws").is_dir()
        && voice_dir.join("sherpa-onnx-c-api.dll").is_file()
        && voice_dir.join("onnxruntime.dll").is_file()
}

/// True when the bundled voice files sit beside the executable (`voice\`).
pub fn bundled_files_present() -> bool {
    bundled_files_present_in(&SherpaPaths::bundled_dir())
}

// ---------- Official sherpa-onnx C API struct layouts ----------

#[repr(C)]
struct FeatureConfig {
    sample_rate: c_int,
    feature_dim: c_int,
}

#[repr(C)]
struct TransducerModelConfig {
    encoder: *const c_char,
    decoder: *const c_char,
    joiner: *const c_char,
}

#[repr(C)]
struct ParaformerModelConfig {
    encoder: *const c_char,
    decoder: *const c_char,
}

#[repr(C)]
struct Zipformer2CtcModelConfig {
    model: *const c_char,
}

#[repr(C)]
struct SingleModelConfig {
    model: *const c_char,
}

#[repr(C)]
struct KaldiModelConfig {
    model_dir: *const c_char,
}

#[repr(C)]
struct HomophoneReplacerConfig {
    dict_dir: *const c_char,
    lexicon: *const c_char,
    rule_fsts: *const c_char,
}

#[repr(C)]
struct OnlineModelConfig {
    transducer: TransducerModelConfig,
    paraformer: ParaformerModelConfig,
    zipformer2_ctc: Zipformer2CtcModelConfig,
    tokens: *const c_char,
    num_threads: c_int,
    provider: *const c_char,
    debug: c_int,
    model_type: *const c_char,
    modeling_unit: *const c_char,
    bpe_vocab: *const c_char,
    tokens_buf: *const c_char,
    tokens_buf_size: c_int,
    nemo_ctc: SingleModelConfig,
    t_one_ctc: SingleModelConfig,
    kaldi: KaldiModelConfig,
}

#[repr(C)]
struct OnlineCtcFstDecoderConfig {
    graph: *const c_char,
    max_active: c_int,
}

#[repr(C)]
struct OnlineRecognizerConfig {
    feat_config: FeatureConfig,
    model_config: OnlineModelConfig,
    decoding_method: *const c_char,
    max_active_paths: c_int,
    enable_endpoint: c_int,
    rule1_min_trailing_silence: c_float,
    rule2_min_trailing_silence: c_float,
    rule3_min_utterance_length: c_float,
    hotwords_file: *const c_char,
    hotwords_score: c_float,
    ctc_fst_decoder_config: OnlineCtcFstDecoderConfig,
    rule_fsts: *const c_char,
    rule_fars: *const c_char,
    blank_penalty: c_float,
    hotwords_buf: *const c_char,
    hotwords_buf_size: c_int,
    hr: HomophoneReplacerConfig,
}

#[repr(C)]
struct KeywordSpotterConfig {
    feat_config: FeatureConfig,
    model_config: OnlineModelConfig,
    max_active_paths: c_int,
    num_trailing_blanks: c_int,
    keywords_score: c_float,
    keywords_threshold: c_float,
    keywords_file: *const c_char,
    keywords_buf: *const c_char,
    keywords_buf_size: c_int,
}

#[repr(C)]
struct SileroVadModelConfig {
    model: *const c_char,
    threshold: c_float,
    min_silence_duration: c_float,
    min_speech_duration: c_float,
    window_size: c_int,
    max_speech_duration: c_float,
}

#[repr(C)]
struct TenVadModelConfig {
    model: *const c_char,
    threshold: c_float,
    min_silence_duration: c_float,
    min_speech_duration: c_float,
    window_size: c_int,
    max_speech_duration: c_float,
}

#[repr(C)]
struct FireRedVadModelConfig {
    model: *const c_char,
    threshold: c_float,
    min_silence_duration: c_float,
    min_speech_duration: c_float,
    max_speech_duration: c_float,
}

#[repr(C)]
struct VadModelConfig {
    silero_vad: SileroVadModelConfig,
    sample_rate: c_int,
    num_threads: c_int,
    provider: *const c_char,
    debug: c_int,
    ten_vad: TenVadModelConfig,
    fire_red_vad: FireRedVadModelConfig,
}

#[repr(C)]
struct RecognizerResult {
    text: *const c_char,
    tokens: *const c_char,
    tokens_arr: *const *const c_char,
    timestamps: *const c_float,
    count: c_int,
    json: *const c_char,
}

#[repr(C)]
struct KeywordResult {
    keyword: *const c_char,
    tokens: *const c_char,
    tokens_arr: *const *const c_char,
    timestamps: *const c_float,
    count: c_int,
    start_time: c_float,
    json: *const c_char,
}

#[repr(C)]
struct SpeechSegment {
    start: c_int,
    samples: *const c_float,
    n: c_int,
}

#[repr(C)]
struct OfflineTtsVitsModelConfig {
    model: *const c_char,
    lexicon: *const c_char,
    tokens: *const c_char,
    data_dir: *const c_char,
    noise_scale: c_float,
    noise_scale_w: c_float,
    length_scale: c_float,
    dict_dir: *const c_char,
}

#[repr(C)]
struct OfflineTtsModelConfig {
    vits: OfflineTtsVitsModelConfig,
    num_threads: c_int,
    debug: c_int,
    provider: *const c_char,
}

#[repr(C)]
struct OfflineTtsConfig {
    model: OfflineTtsModelConfig,
    rule_fsts: *const c_char,
    max_num_sentences: c_int,
    rule_fars: *const c_char,
}

#[repr(C)]
struct GeneratedAudio {
    samples: *const c_float,
    n: c_int,
    sample_rate: c_int,
}

// ---------- Function pointer table ----------

struct Api {
    lib: HMODULE,
    create_kws: unsafe extern "C" fn(*const KeywordSpotterConfig) -> *mut c_void,
    destroy_kws: unsafe extern "C" fn(*mut c_void),
    create_kws_stream: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    is_kws_ready: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    decode_kws: unsafe extern "C" fn(*mut c_void, *mut c_void),
    get_kws_result: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut KeywordResult,
    destroy_kws_result: unsafe extern "C" fn(*mut KeywordResult),
    reset_kws_stream: unsafe extern "C" fn(*mut c_void, *mut c_void),

    create_rec: unsafe extern "C" fn(*const OnlineRecognizerConfig) -> *mut c_void,
    destroy_rec: unsafe extern "C" fn(*mut c_void),
    create_rec_stream: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    accept_waveform: unsafe extern "C" fn(*mut c_void, c_int, *const c_float, c_int),
    is_rec_ready: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    decode_rec: unsafe extern "C" fn(*mut c_void, *mut c_void),
    get_rec_result: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut RecognizerResult,
    destroy_rec_result: unsafe extern "C" fn(*mut RecognizerResult),
    is_endpoint: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    input_finished: Option<unsafe extern "C" fn(*mut c_void)>,
    reset_rec_stream: unsafe extern "C" fn(*mut c_void, *mut c_void),
    destroy_stream: unsafe extern "C" fn(*mut c_void),

    create_vad: Option<unsafe extern "C" fn(*const VadModelConfig, c_float) -> *mut c_void>,
    destroy_vad: Option<unsafe extern "C" fn(*mut c_void)>,
    vad_accept: Option<unsafe extern "C" fn(*mut c_void, *const c_float, c_int)>,
    vad_detected: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    vad_empty: Option<unsafe extern "C" fn(*mut c_void) -> c_int>,
    vad_pop: Option<unsafe extern "C" fn(*mut c_void)>,
    vad_front: Option<unsafe extern "C" fn(*mut c_void) -> *mut SpeechSegment>,
    destroy_segment: Option<unsafe extern "C" fn(*mut SpeechSegment)>,
    vad_reset: Option<unsafe extern "C" fn(*mut c_void)>,

    create_tts: Option<unsafe extern "C" fn(*const OfflineTtsConfig) -> *mut c_void>,
    destroy_tts: Option<unsafe extern "C" fn(*mut c_void)>,
    tts_generate: Option<unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_float) -> *mut GeneratedAudio>,
    destroy_audio: Option<unsafe extern "C" fn(*mut GeneratedAudio)>,
}

impl Drop for Api {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.lib);
        }
    }
}

unsafe fn load_sym<T: Copy>(lib: HMODULE, name: &CStr) -> Result<T, String> {
    let addr = unsafe { GetProcAddress(lib, windows::core::PCSTR(name.as_ptr().cast())) }
        .ok_or_else(|| format!("missing sherpa-onnx symbol {}", name.to_string_lossy()))?;
    Ok(unsafe { std::mem::transmute_copy(&addr) })
}

unsafe fn load_opt<T: Copy>(lib: HMODULE, name: &CStr) -> Option<T> {
    let addr = unsafe { GetProcAddress(lib, windows::core::PCSTR(name.as_ptr().cast())) }?;
    Some(unsafe { std::mem::transmute_copy(&addr) })
}

impl Api {
    fn load(dll: &Path) -> Result<Self, String> {
        if !dll.is_file() {
            return Err(format!("sherpa-onnx library not found at {}", dll.display()));
        }
        let wide = HSTRING::from(dll.as_os_str());
        // LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR ensures `onnxruntime.dll` sitting next
        // to `sherpa-onnx-c-api.dll` loads even with `/DEPENDENTLOADFLAG:0x800`.
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
        let lib = unsafe { LoadLibraryExW(&wide, None, flags) }
            .map_err(|e| format!("LoadLibraryExW failed for {}: {e}", dll.display()))?;
        unsafe {
            Ok(Self {
                lib,
                create_kws: load_sym(lib, c"SherpaOnnxCreateKeywordSpotter")?,
                destroy_kws: load_sym(lib, c"SherpaOnnxDestroyKeywordSpotter")?,
                create_kws_stream: load_sym(lib, c"SherpaOnnxCreateKeywordStream")?,
                is_kws_ready: load_sym(lib, c"SherpaOnnxIsKeywordStreamReady")?,
                decode_kws: load_sym(lib, c"SherpaOnnxDecodeKeywordStream")?,
                get_kws_result: load_sym(lib, c"SherpaOnnxGetKeywordResult")?,
                destroy_kws_result: load_sym(lib, c"SherpaOnnxDestroyKeywordResult")?,
                reset_kws_stream: load_sym(lib, c"SherpaOnnxResetKeywordStream")?,

                create_rec: load_sym(lib, c"SherpaOnnxCreateOnlineRecognizer")?,
                destroy_rec: load_sym(lib, c"SherpaOnnxDestroyOnlineRecognizer")?,
                create_rec_stream: load_sym(lib, c"SherpaOnnxCreateOnlineStream")?,
                accept_waveform: load_sym(lib, c"SherpaOnnxOnlineStreamAcceptWaveform")?,
                is_rec_ready: load_sym(lib, c"SherpaOnnxIsOnlineStreamReady")?,
                decode_rec: load_sym(lib, c"SherpaOnnxDecodeOnlineStream")?,
                get_rec_result: load_sym(lib, c"SherpaOnnxGetOnlineStreamResult")?,
                destroy_rec_result: load_sym(lib, c"SherpaOnnxDestroyOnlineRecognizerResult")?,
                is_endpoint: load_sym(lib, c"SherpaOnnxOnlineStreamIsEndpoint")?,
                input_finished: load_opt(lib, c"SherpaOnnxOnlineStreamInputFinished"),
                reset_rec_stream: load_sym(lib, c"SherpaOnnxOnlineStreamReset")?,
                destroy_stream: load_sym(lib, c"SherpaOnnxDestroyOnlineStream")?,

                create_vad: load_opt(lib, c"SherpaOnnxCreateVoiceActivityDetector"),
                destroy_vad: load_opt(lib, c"SherpaOnnxDestroyVoiceActivityDetector"),
                vad_accept: load_opt(lib, c"SherpaOnnxVoiceActivityDetectorAcceptWaveform"),
                vad_detected: load_opt(lib, c"SherpaOnnxVoiceActivityDetectorDetected"),
                vad_empty: load_opt(lib, c"SherpaOnnxVoiceActivityDetectorEmpty"),
                vad_pop: load_opt(lib, c"SherpaOnnxVoiceActivityDetectorPop"),
                vad_front: load_opt(lib, c"SherpaOnnxVoiceActivityDetectorFront"),
                destroy_segment: load_opt(lib, c"SherpaOnnxDestroySpeechSegment"),
                vad_reset: load_opt(lib, c"SherpaOnnxVoiceActivityDetectorReset"),

                create_tts: load_opt(lib, c"SherpaOnnxCreateOfflineTts"),
                destroy_tts: load_opt(lib, c"SherpaOnnxDestroyOfflineTts"),
                tts_generate: load_opt(lib, c"SherpaOnnxOfflineTtsGenerate"),
                destroy_audio: load_opt(lib, c"SherpaOnnxDestroyOfflineTtsGeneratedAudio"),
            })
        }
    }
}

/// Locates an `.onnx` file in `dir` matching `prefix`, preferring quantized
/// (`int8`) or full-precision variants according to `prefer_int8`, and falling
/// back to the other variant when only one is installed.
fn find_onnx_adaptive(dir: &Path, prefix: &str, prefer_int8: bool) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut preferred = None;
    let mut fallback = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if !name.starts_with(prefix) || !name.ends_with(".onnx") {
            continue;
        }
        let is_int8 = name.contains("int8");
        if is_int8 == prefer_int8 {
            preferred = Some(entry.path());
            break;
        } else if fallback.is_none() {
            fallback = Some(entry.path());
        }
    }
    preferred.or(fallback)
}

/// Locates the opposite precision variant for fallback if loading the first fails.
fn find_onnx_variant(dir: &Path, prefix: &str, want_int8: bool) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with(prefix) && name.ends_with(".onnx") && name.contains("int8") == want_int8 {
            return Some(entry.path());
        }
    }
    None
}

fn cstr_path(p: &Path) -> Result<CString, String> {
    CString::new(p.to_string_lossy().as_bytes()).map_err(|_| format!("invalid path: {}", p.display()))
}

/// Fully initialised offline `sherpa-onnx` engine holding lightweight KWS,
/// lazily loaded streaming ASR, optional VAD, and optional future TTS.
pub struct SherpaEngine {
    api: Api,
    hw: HardwareProfile,
    asr_dir: PathBuf,
    asr_tokens: PathBuf,
    vad_path: PathBuf,
    kws: *mut c_void,
    kws_stream: *mut c_void,
    rec: *mut c_void,
    rec_stream: *mut c_void,
    vad: *mut c_void,
    pub tts: Option<Tts>,
}

// The engine is owned and driven exclusively by the single voice worker thread.
unsafe impl Send for SherpaEngine {}

impl SherpaEngine {
    /// Attempts to load `sherpa-onnx-c-api.dll` and initialise lightweight KWS.
    /// The larger streaming ASR model is loaded lazily on first activation so
    /// HolmBar startup stays fast and idle RAM/CPU stay minimal.
    pub fn try_load(paths: &SherpaPaths) -> Result<Self, String> {
        paths.validate()?;
        let hw = HardwareProfile::detect();
        log::debug(&format!(
            "voice: hardware tier {:?} ({} GB RAM, {} cores, avx2={})",
            hw.tier, hw.ram_gb, hw.cores, hw.has_avx2
        ));

        let dll = paths.dll_path();
        log::debug(&format!("voice: loading {}", dll.display()));
        let api = Api::load(&dll)?;
        log::debug("voice: sherpa-onnx DLL loaded");

        // Always keep wake-word monitoring lightweight: prefer int8 and 1 CPU thread.
        let kws_dir = paths.kws_dir();
        let kws_enc = find_onnx_adaptive(&kws_dir, "encoder", true)
            .ok_or_else(|| format!("missing KWS encoder in {}", kws_dir.display()))?;
        let kws_dec = find_onnx_adaptive(&kws_dir, "decoder", true)
            .ok_or_else(|| format!("missing KWS decoder in {}", kws_dir.display()))?;
        let kws_join = find_onnx_adaptive(&kws_dir, "joiner", true)
            .ok_or_else(|| format!("missing KWS joiner in {}", kws_dir.display()))?;
        let kws_tokens = kws_dir.join("tokens.txt");
        let kws_file = kws_dir.join("keywords.txt");
        if !kws_tokens.is_file() || !kws_file.is_file() {
            return Err(format!("missing tokens.txt or keywords.txt in {}", kws_dir.display()));
        }

        let asr_dir = paths.asr_dir();
        let asr_tokens = asr_dir.join("tokens.txt");
        if !asr_tokens.is_file() {
            return Err(format!("missing tokens.txt in {}", asr_dir.display()));
        }

        let c_kws_enc = cstr_path(&kws_enc)?;
        let c_kws_dec = cstr_path(&kws_dec)?;
        let c_kws_join = cstr_path(&kws_join)?;
        let c_kws_tokens = cstr_path(&kws_tokens)?;
        let c_kws_file = cstr_path(&kws_file)?;
        let c_cpu = c"cpu";

        let kws_cfg = KeywordSpotterConfig {
            feat_config: FeatureConfig { sample_rate: 16_000, feature_dim: 80 },
            model_config: OnlineModelConfig {
                transducer: TransducerModelConfig {
                    encoder: c_kws_enc.as_ptr(),
                    decoder: c_kws_dec.as_ptr(),
                    joiner: c_kws_join.as_ptr(),
                },
                paraformer: ParaformerModelConfig { encoder: ptr::null(), decoder: ptr::null() },
                zipformer2_ctc: Zipformer2CtcModelConfig { model: ptr::null() },
                tokens: c_kws_tokens.as_ptr(),
                num_threads: hw.kws_threads,
                provider: c_cpu.as_ptr(),
                debug: 0,
                model_type: ptr::null(),
                modeling_unit: ptr::null(),
                bpe_vocab: ptr::null(),
                tokens_buf: ptr::null(),
                tokens_buf_size: 0,
                nemo_ctc: SingleModelConfig { model: ptr::null() },
                t_one_ctc: SingleModelConfig { model: ptr::null() },
                kaldi: KaldiModelConfig { model_dir: ptr::null() },
            },
            max_active_paths: hw.max_active_paths,
            num_trailing_blanks: 1,
            // Tuned for custom multi-syllable phrases ("HEY HOLMBAR") on GigaSpeech KWS.
            keywords_score: 1.5,
            keywords_threshold: 0.20,
            keywords_file: c_kws_file.as_ptr(),
            keywords_buf: ptr::null(),
            keywords_buf_size: 0,
        };
        let kws = unsafe { (api.create_kws)(&kws_cfg) };
        if kws.is_null() {
            return Err("SherpaOnnxCreateKeywordSpotter returned null".into());
        }
        let kws_stream = unsafe { (api.create_kws_stream)(kws) };
        if kws_stream.is_null() {
            unsafe { (api.destroy_kws)(kws) };
            return Err("SherpaOnnxCreateKeywordStream returned null".into());
        }
        log::debug("voice: KWS ready (score=1.5, threshold=0.20; ASR will lazy-load on first activation)");

        let tts = Tts::try_load(&api, &paths.tts_dir(), hw);

        Ok(Self {
            api,
            hw,
            asr_dir,
            asr_tokens,
            vad_path: paths.vad_path(),
            kws,
            kws_stream,
            rec: ptr::null_mut(),
            rec_stream: ptr::null_mut(),
            vad: ptr::null_mut(),
            tts,
        })
    }

    /// Loads the streaming ASR model (and optional VAD) lazily on demand.
    pub fn ensure_asr(&mut self) -> Result<(), String> {
        if !self.rec.is_null() && !self.rec_stream.is_null() {
            return Ok(());
        }
        let hw = self.hw;
        let rec = Self::create_asr(
            &self.api,
            &self.asr_dir,
            &self.asr_tokens,
            hw.prefer_int8_asr,
            hw.asr_threads,
            hw.max_active_paths,
        )
        .or_else(|first_err| {
            log::debug(&format!("voice: preferred ASR model failed ({first_err}); trying fallback precision"));
            let alt = !hw.prefer_int8_asr;
            let has_alt = find_onnx_variant(&self.asr_dir, "encoder", alt).is_some()
                && find_onnx_variant(&self.asr_dir, "decoder", alt).is_some()
                && find_onnx_variant(&self.asr_dir, "joiner", alt).is_some();
            if has_alt {
                Self::create_asr(&self.api, &self.asr_dir, &self.asr_tokens, alt, hw.asr_threads.min(2), hw.max_active_paths.min(4))
            } else {
                Err(first_err)
            }
        })?;
        let rec_stream = unsafe { (self.api.create_rec_stream)(rec) };
        if rec_stream.is_null() {
            unsafe { (self.api.destroy_rec)(rec) };
            return Err("SherpaOnnxCreateOnlineStream returned null".into());
        }
        self.rec = rec;
        self.rec_stream = rec_stream;
        if self.vad.is_null() {
            self.vad = Self::try_create_vad(&self.api, &self.vad_path);
            if !self.vad.is_null() {
                log::debug("voice: sherpa-onnx VAD enabled");
            }
        }
        Ok(())
    }

    fn create_asr(
        api: &Api,
        asr_dir: &Path,
        asr_tokens: &Path,
        prefer_int8: bool,
        num_threads: c_int,
        max_active_paths: c_int,
    ) -> Result<*mut c_void, String> {
        let asr_enc = find_onnx_adaptive(asr_dir, "encoder", prefer_int8)
            .ok_or_else(|| format!("missing ASR encoder in {}", asr_dir.display()))?;
        let asr_dec = find_onnx_adaptive(asr_dir, "decoder", prefer_int8)
            .ok_or_else(|| format!("missing ASR decoder in {}", asr_dir.display()))?;
        let asr_join = find_onnx_adaptive(asr_dir, "joiner", prefer_int8)
            .ok_or_else(|| format!("missing ASR joiner in {}", asr_dir.display()))?;

        let c_asr_enc = cstr_path(&asr_enc)?;
        let c_asr_dec = cstr_path(&asr_dec)?;
        let c_asr_join = cstr_path(&asr_join)?;
        let c_asr_tokens = cstr_path(asr_tokens)?;

        let rec_cfg = OnlineRecognizerConfig {
            feat_config: FeatureConfig { sample_rate: 16_000, feature_dim: 80 },
            model_config: OnlineModelConfig {
                transducer: TransducerModelConfig {
                    encoder: c_asr_enc.as_ptr(),
                    decoder: c_asr_dec.as_ptr(),
                    joiner: c_asr_join.as_ptr(),
                },
                paraformer: ParaformerModelConfig { encoder: ptr::null(), decoder: ptr::null() },
                zipformer2_ctc: Zipformer2CtcModelConfig { model: ptr::null() },
                tokens: c_asr_tokens.as_ptr(),
                num_threads,
                provider: c"cpu".as_ptr(),
                debug: 0,
                model_type: ptr::null(),
                modeling_unit: ptr::null(),
                bpe_vocab: ptr::null(),
                tokens_buf: ptr::null(),
                tokens_buf_size: 0,
                nemo_ctc: SingleModelConfig { model: ptr::null() },
                t_one_ctc: SingleModelConfig { model: ptr::null() },
                kaldi: KaldiModelConfig { model_dir: ptr::null() },
            },
            // modified_beam_search uses `max_active_paths` and handles fast,
            // co-articulated English speech far more accurately than greedy_search.
            decoding_method: c"modified_beam_search".as_ptr(),
            max_active_paths,
            enable_endpoint: 1,
            rule1_min_trailing_silence: 3.0,
            rule2_min_trailing_silence: 1.3,
            rule3_min_utterance_length: 20.0,
            hotwords_file: ptr::null(),
            hotwords_score: 1.5,
            ctc_fst_decoder_config: OnlineCtcFstDecoderConfig { graph: ptr::null(), max_active: 3000 },
            rule_fsts: ptr::null(),
            rule_fars: ptr::null(),
            blank_penalty: 0.0,
            hotwords_buf: ptr::null(),
            hotwords_buf_size: 0,
            hr: HomophoneReplacerConfig {
                dict_dir: ptr::null(),
                lexicon: ptr::null(),
                rule_fsts: ptr::null(),
            },
        };
        let rec = unsafe { (api.create_rec)(&rec_cfg) };
        if rec.is_null() {
            Err("SherpaOnnxCreateOnlineRecognizer returned null".into())
        } else {
            log::debug(&format!(
                "voice: ASR model loaded (prefer_int8={prefer_int8}, threads={num_threads})"
            ));
            Ok(rec)
        }
    }

    fn try_create_vad(api: &Api, path: &Path) -> *mut c_void {
        if !path.is_file() {
            return ptr::null_mut();
        }
        let Some(create) = api.create_vad else { return ptr::null_mut() };
        let Ok(c_path) = cstr_path(path) else { return ptr::null_mut() };
        let cfg = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: c_path.as_ptr(),
                threshold: 0.5,
                min_silence_duration: 0.7,
                min_speech_duration: 0.25,
                window_size: 512,
                max_speech_duration: 15.0,
            },
            sample_rate: 16_000,
            num_threads: 1,
            provider: c"cpu".as_ptr(),
            debug: 0,
            ten_vad: TenVadModelConfig {
                model: ptr::null(),
                threshold: 0.5,
                min_silence_duration: 0.5,
                min_speech_duration: 0.25,
                window_size: 256,
                max_speech_duration: 15.0,
            },
            fire_red_vad: FireRedVadModelConfig {
                model: ptr::null(),
                threshold: 0.5,
                min_silence_duration: 0.5,
                min_speech_duration: 0.25,
                max_speech_duration: 15.0,
            },
        };
        unsafe { create(&cfg, 30.0) }
    }

    /// Feeds 16 kHz mono samples into the lightweight keyword spotter.
    /// Returns the detected wake phrase if one fired.
    pub fn accept_wake(&mut self, samples: &[f32]) -> Option<String> {
        unsafe {
            (self.api.accept_waveform)(self.kws_stream, 16_000, samples.as_ptr(), samples.len() as c_int);
            while (self.api.is_kws_ready)(self.kws, self.kws_stream) != 0 {
                (self.api.decode_kws)(self.kws, self.kws_stream);
            }
            let res = (self.api.get_kws_result)(self.kws, self.kws_stream);
            if res.is_null() {
                return None;
            }
            let text = if !(*res).keyword.is_null() {
                CStr::from_ptr((*res).keyword).to_string_lossy().trim().to_string()
            } else {
                String::new()
            };
            (self.api.destroy_kws_result)(res);
            if !text.is_empty() {
                (self.api.reset_kws_stream)(self.kws, self.kws_stream);
                Some(text)
            } else {
                None
            }
        }
    }

    /// Feeds 16 kHz mono samples into the streaming ASR decoder.
    /// Returns `Some(final_text)` when an endpoint is reached, after flushing
    /// trailing context so the final syllable is never cut off.
    pub fn accept_command(&mut self, samples: &[f32]) -> Option<String> {
        unsafe {
            (self.api.accept_waveform)(self.rec_stream, 16_000, samples.as_ptr(), samples.len() as c_int);
            while (self.api.is_rec_ready)(self.rec, self.rec_stream) != 0 {
                (self.api.decode_rec)(self.rec, self.rec_stream);
            }
            let endpoint = (self.api.is_endpoint)(self.rec, self.rec_stream) != 0;
            if !endpoint {
                return None;
            }
            self.flush_tail_and_decode();
            let text = self.take_asr_text();
            self.reset_command();
            (!text.is_empty()).then_some(text)
        }
    }

    /// Feeds 300 ms of trailing silence and signals `input_finished` so the
    /// Zipformer chunk lookahead buffer emits the complete final utterance.
    unsafe fn flush_tail_and_decode(&mut self) {
        const TAIL_SAMPLES: usize = 4_800; // 300 ms at 16 kHz
        let silence = [0.0f32; TAIL_SAMPLES];
        unsafe {
            (self.api.accept_waveform)(self.rec_stream, 16_000, silence.as_ptr(), silence.len() as c_int);
            if let Some(finished) = self.api.input_finished {
                finished(self.rec_stream);
            }
            while (self.api.is_rec_ready)(self.rec, self.rec_stream) != 0 {
                (self.api.decode_rec)(self.rec, self.rec_stream);
            }
        }
    }

    /// Flushes any trailing buffered audio frames through the ASR decoder and
    /// returns the final transcript before resetting the stream.
    pub fn finish_and_take_asr(&mut self) -> String {
        unsafe {
            self.flush_tail_and_decode();
        }
        let text = self.take_asr_text();
        self.reset_command();
        text
    }

    /// Returns any partial or final transcript currently held in the ASR stream.
    pub fn take_asr_text(&mut self) -> String {
        unsafe {
            let res = (self.api.get_rec_result)(self.rec, self.rec_stream);
            if res.is_null() {
                return String::new();
            }
            let text = if !(*res).text.is_null() {
                CStr::from_ptr((*res).text).to_string_lossy().trim().to_string()
            } else {
                String::new()
            };
            (self.api.destroy_rec_result)(res);
            text
        }
    }

    /// Resets the streaming ASR and VAD state cleanly between requests.
    pub fn reset_command(&mut self) {
        if self.rec.is_null() || self.rec_stream.is_null() {
            return;
        }
        unsafe {
            (self.api.reset_rec_stream)(self.rec, self.rec_stream);
            if !self.vad.is_null() {
                if let Some(vad_reset) = self.api.vad_reset {
                    vad_reset(self.vad);
                }
            }
        }
    }

    /// Resets the keyword spotter stream.
    pub fn reset_wake(&mut self) {
        unsafe {
            (self.api.reset_kws_stream)(self.kws, self.kws_stream);
        }
    }
}

impl Drop for SherpaEngine {
    fn drop(&mut self) {
        unsafe {
            if !self.vad.is_null() {
                if let Some(destroy_vad) = self.api.destroy_vad {
                    destroy_vad(self.vad);
                }
            }
            if !self.rec_stream.is_null() {
                (self.api.destroy_stream)(self.rec_stream);
            }
            if !self.rec.is_null() {
                (self.api.destroy_rec)(self.rec);
            }
            if !self.kws_stream.is_null() {
                (self.api.destroy_stream)(self.kws_stream);
            }
            if !self.kws.is_null() {
                (self.api.destroy_kws)(self.kws);
            }
        }
    }
}

/// Optional offline TTS handle (kept separate from ASR and AI chat rendering).
pub struct Tts {
    handle: *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
    generate: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_float) -> *mut GeneratedAudio,
    destroy_audio: unsafe extern "C" fn(*mut GeneratedAudio),
}

unsafe impl Send for Tts {}

impl Tts {
    fn try_load(api: &Api, dir: &Path, hw: HardwareProfile) -> Option<Self> {
        let create = api.create_tts?;
        let destroy = api.destroy_tts?;
        let generate = api.tts_generate?;
        let destroy_audio = api.destroy_audio?;
        if !dir.is_dir() {
            return None;
        }
        let model = find_onnx_adaptive(dir, "", hw.prefer_int8_asr)?;
        let tokens = dir.join("tokens.txt");
        if !tokens.is_file() {
            return None;
        }
        let lexicon = dir.join("lexicon.txt");
        let c_model = cstr_path(&model).ok()?;
        let c_tokens = cstr_path(&tokens).ok()?;
        let c_lex = lexicon.is_file().then(|| cstr_path(&lexicon).ok()).flatten();
        let cfg = OfflineTtsConfig {
            model: OfflineTtsModelConfig {
                vits: OfflineTtsVitsModelConfig {
                    model: c_model.as_ptr(),
                    lexicon: c_lex.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
                    tokens: c_tokens.as_ptr(),
                    data_dir: ptr::null(),
                    noise_scale: 0.667,
                    noise_scale_w: 0.8,
                    length_scale: 1.0,
                    dict_dir: ptr::null(),
                },
                num_threads: hw.tts_threads,
                debug: 0,
                provider: c"cpu".as_ptr(),
            },
            rule_fsts: ptr::null(),
            max_num_sentences: 1,
            rule_fars: ptr::null(),
        };
        let handle = unsafe { create(&cfg) };
        if handle.is_null() {
            None
        } else {
            log::debug("voice: sherpa-onnx TTS model loaded");
            Some(Self { handle, destroy, generate, destroy_audio })
        }
    }

    /// Generates PCM samples (`(sample_rate, samples)`) for future spoken playback.
    pub fn generate_samples(&self, text: &str, speaker_id: i32, speed: f32) -> Result<(u32, Vec<f32>), String> {
        let c_text = CString::new(text).map_err(|_| "text contains null byte".to_string())?;
        unsafe {
            let audio = (self.generate)(self.handle, c_text.as_ptr(), speaker_id, speed);
            if audio.is_null() {
                return Err("TTS generation returned null".into());
            }
            let rate = (*audio).sample_rate.max(1) as u32;
            let len = (*audio).n.max(0) as usize;
            let samples = if len > 0 && !(*audio).samples.is_null() {
                std::slice::from_raw_parts((*audio).samples, len).to_vec()
            } else {
                Vec::new()
            };
            (self.destroy_audio)(audio);
            Ok((rate, samples))
        }
    }
}

impl Drop for Tts {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_files_require_asr_kws_and_both_dlls() {
        let base = std::env::temp_dir().join(format!("holmbar-voice-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        assert!(!bundled_files_present_in(&base));

        std::fs::create_dir_all(base.join("asr")).unwrap();
        assert!(!bundled_files_present_in(&base));

        std::fs::create_dir_all(base.join("kws")).unwrap();
        assert!(!bundled_files_present_in(&base));

        std::fs::write(base.join("sherpa-onnx-c-api.dll"), b"").unwrap();
        assert!(!bundled_files_present_in(&base));

        std::fs::write(base.join("onnxruntime.dll"), b"").unwrap();
        assert!(bundled_files_present_in(&base));

        // Removing any one required entry flips it back to false.
        std::fs::remove_file(base.join("onnxruntime.dll")).unwrap();
        assert!(!bundled_files_present_in(&base));

        std::fs::write(base.join("onnxruntime.dll"), b"").unwrap();
        std::fs::remove_dir(base.join("kws")).unwrap();
        assert!(!bundled_files_present_in(&base));

        let _ = std::fs::remove_dir_all(&base);
    }
}
