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

        let (prefer_int8_asr, asr_threads, max_active_paths) = match tier {
            HardwareTier::Low => (true, 1, 2),
            HardwareTier::Balanced => (true, 2, 4),
            // Prefer full-precision fp32 on High tier when installed for better
            // accuracy on fast/fluent speech; falls back to int8 automatically.
            HardwareTier::High => (false, (cores / 2).clamp(2, 4) as c_int, 4),
        };

        Self {
            ram_gb,
            cores,
            has_avx2,
            tier,
            prefer_int8_asr,
            // Wake-word monitoring uses one thread on every PC.
            kws_threads: 1,
            asr_threads,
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
    pub model: String,
    pub sherpa_dir: String,
    pub kws_model_dir: String,
    pub asr_model_dir: String,
}

impl SherpaPaths {
    pub fn from_config(v: &crate::config::VoiceCfg) -> Self {
        if super::catalog::index(&v.model).is_some() {
            return Self { model: v.model.clone(), sherpa_dir: super::downloads::root().to_string_lossy().into_owned(), ..Default::default() };
        }
        Self { model: v.model.clone(), sherpa_dir: v.sherpa_dir.clone(), kws_model_dir: v.kws_model_dir.clone(), asr_model_dir: v.asr_model_dir.clone() }
    }
    fn root(&self) -> PathBuf {
        if !self.sherpa_dir.trim().is_empty() {
            return beside_exe().join(self.sherpa_dir.trim());
        }
        default_root(&beside_exe(), &data_dir())
    }

    fn resolve(&self, explicit: &str, relative: &str) -> PathBuf {
        if explicit.trim().is_empty() {
            self.root().join(relative)
        } else {
            beside_exe().join(explicit.trim())
        }
    }

    pub fn dll_path(&self) -> PathBuf {
        self.resolve("", "sherpa-onnx-c-api.dll")
    }

    pub fn kws_dir(&self) -> PathBuf {
        self.resolve(&self.kws_model_dir, "kws")
    }

    pub fn asr_dir(&self) -> PathBuf {
        self.resolve(&self.asr_model_dir, "asr")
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
                return Err("missing onnxruntime.dll".into());
            }
        }
        let kws = self.kws_dir();
        if !kws.join("tokens.txt").is_file() {
            return Err(format!("missing KWS tokens.txt in {}", kws.display()));
        }
        let asr = self.asr_dir();
        if !asr.join("tokens.txt").is_file() {
            return Err(format!("missing ASR tokens.txt in {}", asr.display()));
        }
        Ok(())
    }
}

fn beside_exe() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned)).unwrap_or_default()
}

// Older portable builds used app\voice. Don't mix incomplete upgrades with a bundle.
fn default_root(exe: &Path, data: &Path) -> PathBuf {
    let bundled = exe.join("voice");
    [data.join("voice"), bundled.clone(), exe.join("app/voice")]
        .into_iter().find(|root| bundled_files_present_in(root)).unwrap_or(bundled)
}

fn bundled_files_present_in(root: &Path) -> bool {
    root.join("sherpa-onnx-c-api.dll").is_file()
        && root.join("onnxruntime.dll").is_file()
        && ["kws", "asr"].iter().all(|name| {
            let dir = root.join(name);
            dir.join("tokens.txt").is_file()
                && ["encoder", "decoder", "joiner"].iter().all(|part| find_onnx_adaptive(&dir, part, true).is_some())
        })
}

pub fn bundled_files_present() -> bool {
    bundled_files_present_in(&SherpaPaths::default().root())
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

// ---------- Function pointer table ----------

struct Api {
    lib: HMODULE,
    create_kws: unsafe extern "C" fn(*const KeywordSpotterConfig) -> *mut c_void,
    destroy_kws: unsafe extern "C" fn(*mut c_void),
    create_kws_stream: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    command_stream: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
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
    reset_rec_stream: unsafe extern "C" fn(*mut c_void, *mut c_void),
    destroy_stream: unsafe extern "C" fn(*mut c_void),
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
        // Keep ownership on all error paths, including missing symbols.
        let result = (|| unsafe {
            Ok(Self {
                lib,
                create_kws: load_sym(lib, c"SherpaOnnxCreateKeywordSpotter")?,
                destroy_kws: load_sym(lib, c"SherpaOnnxDestroyKeywordSpotter")?,
                create_kws_stream: load_sym(lib, c"SherpaOnnxCreateKeywordStream")?,
                command_stream: load_sym(lib, c"SherpaOnnxCreateKeywordStreamWithKeywords")?,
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
                reset_rec_stream: load_sym(lib, c"SherpaOnnxOnlineStreamReset")?,
                destroy_stream: load_sym(lib, c"SherpaOnnxDestroyOnlineStream")?,
            })
        })();
        if result.is_err() {
            unsafe { let _ = FreeLibrary(lib); }
        }
        result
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

// Acoustic hints run only after wake and never authorize an action alone.
const APP_HINTS: &CStr = c"▁O P EN ▁ CH RO ME :4 #0.04 @chrome/▁C LO SE ▁ CH RO ME :4 #0.04 @chrome/\
                       ▁ CH RO ME :5 #0.04 @chrome/▁C H RO ME :5 #0.04 @chrome/\
                       ▁NOT E P AD :5 #0.04 @notepad/▁NO T P AD :5 #0.04 @notepad/\
                       ▁NO T E P AD :5 #0.04 @notepad/▁C AL C UL AT OR :4 #0.06 @calculator";
/// Fully initialised offline `sherpa-onnx` engine holding lightweight KWS,
/// lazily loaded streaming ASR.
pub struct SherpaEngine {
    api: Api,
    hw: HardwareProfile,
    asr_dir: PathBuf,
    asr_tokens: PathBuf,
    kws: *mut c_void,
    kws_stream: *mut c_void,
    offset_wake: *mut c_void,
    hints: [*mut c_void; 3],
    rec: *mut c_void,
    rec_stream: *mut c_void,
}


impl SherpaEngine {
    /// Attempts to load `sherpa-onnx-c-api.dll` and initialise lightweight KWS.
    /// The worker loads ASR separately before it starts capture.
    pub fn try_load(paths: &SherpaPaths) -> Result<Self, String> {
        paths.validate()?;
        let hw = HardwareProfile::detect();
        log::debug(&format!(
            "voice: hardware tier {:?} ({} GB RAM, {} cores, avx2={})",
            hw.tier, hw.ram_gb, hw.cores, hw.has_avx2
        ));

        let dll = paths.dll_path();
        let api = Api::load(&dll)?;
        log::debug("voice: sherpa-onnx DLL loaded");

        // The small wake model still runs on a single thread.
        let kws_dir = paths.kws_dir();
        let kws_enc = find_onnx_adaptive(&kws_dir, "encoder", hw.prefer_int8_asr)
            .ok_or_else(|| format!("missing KWS encoder in {}", kws_dir.display()))?;
        let kws_dec = find_onnx_adaptive(&kws_dir, "decoder", hw.prefer_int8_asr)
            .ok_or_else(|| format!("missing KWS decoder in {}", kws_dir.display()))?;
        let kws_join = find_onnx_adaptive(&kws_dir, "joiner", hw.prefer_int8_asr)
            .ok_or_else(|| format!("missing KWS joiner in {}", kws_dir.display()))?;
        let kws_tokens = kws_dir.join("tokens.txt");
        // The old bundle contains unrelated wake phrases. Supply only Eva,
        // encoded with the English Zipformer vocabulary, even after an update.
        let keywords = "▁HE Y ▁E V A @eva\n▁HE Y ▁I V A @eva\n";

        let asr_dir = paths.asr_dir();
        let asr_tokens = asr_dir.join("tokens.txt");
        if !asr_tokens.is_file() {
            return Err(format!("missing tokens.txt in {}", asr_dir.display()));
        }

        let c_kws_enc = cstr_path(&kws_enc)?;
        let c_kws_dec = cstr_path(&kws_dec)?;
        let c_kws_join = cstr_path(&kws_join)?;
        let c_kws_tokens = cstr_path(&kws_tokens)?;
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
            max_active_paths: 12,
            num_trailing_blanks: 1,

            keywords_score: 3.2,
            keywords_threshold: 0.025,
            keywords_file: ptr::null(),
            keywords_buf: keywords.as_ptr().cast(),
            keywords_buf_size: keywords.len() as c_int,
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
        Ok(Self {
            api,
            hw,
            asr_dir,
            asr_tokens,
            kws,
            kws_stream,
            offset_wake: ptr::null_mut(),
            hints: [ptr::null_mut(); 3],
            rec: ptr::null_mut(),
            rec_stream: ptr::null_mut(),
        })
    }

    /// Loads the streaming ASR model lazily on demand.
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
            log::debug("voice: preferred ASR model failed; trying fallback precision");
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

        // Pre-tokenized English Zipformer hints keep uncommon application names
        // in the beam. Only use vocabulary present in this model.
        let hints = "▁HE Y ▁E V A\n▁OPEN ▁ CH RO ME\n▁C LO SE ▁ CH RO ME\n▁OPEN ▁NOT E P AD\n\
                     ▁ CH RO ME\n▁C LO SE\n▁NOT E P AD\n▁C AL C UL AT OR\n▁SP O TI F Y\n▁ ED GE\n▁FI RE F O X\n\
                     ▁EX CE L\n▁OUT L OOK\n▁DIS C OR D\n▁K H OL ▁DO\n▁BA ND ▁K AR O\n";
        let vocab = std::fs::read_to_string(asr_tokens).map_err(|_| "Unreadable ASR tokens")?;
        let tokens: std::collections::HashSet<_> = vocab.lines().filter_map(|l| l.split_whitespace().next()).collect();
        let hints = hints.lines().filter(|line| line.split_whitespace().all(|t| tokens.contains(t))).collect::<Vec<_>>().join("\n");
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
            // Keep alternatives around long enough for application hints to help.
            decoding_method: c"modified_beam_search".as_ptr(),
            max_active_paths: max_active_paths * 2,
            enable_endpoint: 1,
            rule1_min_trailing_silence: 3.0,
            rule2_min_trailing_silence: 1.3,
            rule3_min_utterance_length: 20.0,
            hotwords_file: ptr::null(),
            hotwords_score: 2.8,
            ctc_fst_decoder_config: OnlineCtcFstDecoderConfig { graph: ptr::null(), max_active: 3000 },
            rule_fsts: ptr::null(),
            rule_fars: ptr::null(),
            blank_penalty: 0.0,
            hotwords_buf: hints.as_ptr().cast(),
            hotwords_buf_size: hints.len() as c_int,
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

    /// Feeds 16 kHz mono samples into the lightweight keyword spotter.
    /// On a hit, reports whether only the offset detector fired.
    pub fn accept_wake(&mut self, samples: &[f32]) -> Option<bool> {
        let first = self.spot(self.kws_stream, samples).as_deref() == Some("eva");
        let second = !self.offset_wake.is_null() && self.spot(self.offset_wake, samples).as_deref() == Some("eva");
        (first || second).then_some(!first)
    }

    pub fn accept_hints(&mut self, samples: &[f32], hints: &mut Vec<String>) {
        for stream in self.hints {
            if !stream.is_null() && let Some(hint) = self.spot(stream, samples)
                && hint != "eva" && !hints.contains(&hint) {
                hints.push(hint);
            }
        }
    }

    fn spot(&mut self, stream: *mut c_void, samples: &[f32]) -> Option<String> {
        unsafe {
            (self.api.accept_waveform)(stream, 16_000, samples.as_ptr(), samples.len() as c_int);
            while (self.api.is_kws_ready)(self.kws, stream) != 0 {
                (self.api.decode_kws)(self.kws, stream);
            }
            let res = (self.api.get_kws_result)(self.kws, stream);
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
                (self.api.reset_kws_stream)(self.kws, stream);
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
            Some(text)
        }
    }

    /// Flush the lookahead with silence. InputFinished permanently seals the
    /// stream, even across OnlineStreamReset, so never call it on a reused stream.
    unsafe fn flush_tail_and_decode(&mut self) {
        const TAIL_SAMPLES: usize = 4_800; // 300 ms at 16 kHz
        let silence = [0.0f32; TAIL_SAMPLES];
        unsafe {
            (self.api.accept_waveform)(self.rec_stream, 16_000, silence.as_ptr(), silence.len() as c_int);
            while (self.api.is_rec_ready)(self.rec, self.rec_stream) != 0 {
                (self.api.decode_rec)(self.rec, self.rec_stream);
            }
        }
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

    /// Use new feature buffers to keep prior audio out of the next transcript.
    pub fn reset_command(&mut self) {
        if self.rec.is_null() || self.rec_stream.is_null() {
            return;
        }
        unsafe {
            let next = (self.api.create_rec_stream)(self.rec);
            if !next.is_null() {
                (self.api.destroy_stream)(self.rec_stream);
                self.rec_stream = next;
            } else {
                (self.api.reset_rec_stream)(self.rec, self.rec_stream);
            }
        }
    }

    /// Resets the keyword spotter stream.
    pub fn reset_wake(&mut self) {
        unsafe {
            let next = (self.api.create_kws_stream)(self.kws);
            if !next.is_null() {
                (self.api.destroy_stream)(self.kws_stream);
                self.kws_stream = next;
            } else {
                (self.api.reset_kws_stream)(self.kws, self.kws_stream);
            }
            // Half a chunk of padding covers the blind spot when the wake
            // straddles the decoder boundary after a long period of silence.
            if !self.offset_wake.is_null() { (self.api.destroy_stream)(self.offset_wake); }
            self.offset_wake = (self.api.create_kws_stream)(self.kws);
            if !self.offset_wake.is_null() {
                let pad = [0.0f32; 1280];
                (self.api.accept_waveform)(self.offset_wake, 16_000, pad.as_ptr(), pad.len() as c_int);
            }
            // A keyword reset leaves acoustic context behind. Replace each
            // feature buffer so old hints can't affect a later request.
            // Decode each hint with staggered frame alignments to handle
            // syllables straddling a chunk boundary. Only runs after a wake.
            for (i, slot) in self.hints.iter_mut().enumerate() {
                if !slot.is_null() {
                    (self.api.destroy_stream)(*slot);
                }
                *slot = (self.api.command_stream)(self.kws, APP_HINTS.as_ptr());
                if i > 0 && !slot.is_null() {
                    let silence = [0.0f32; 2560];
                    (self.api.accept_waveform)(*slot, 16_000, silence.as_ptr(), (i * 1280) as c_int);
                }
            }
        }
    }
}

impl Drop for SherpaEngine {
    fn drop(&mut self) {
        unsafe {
            if !self.rec_stream.is_null() {
                (self.api.destroy_stream)(self.rec_stream);
            }
            if !self.rec.is_null() {
                (self.api.destroy_rec)(self.rec);
            }
            for stream in self.hints {
                if !stream.is_null() {
                    (self.api.destroy_stream)(stream);
                }
            }
            if !self.offset_wake.is_null() { (self.api.destroy_stream)(self.offset_wake); }
            if !self.kws_stream.is_null() {
                (self.api.destroy_stream)(self.kws_stream);
            }
            if !self.kws.is_null() {
                (self.api.destroy_kws)(self.kws);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "run the test executable beside the unpacked portable voice directory"]
    fn portable_voice_starts() {
        assert!(crate::config::parse("").unwrap().voice.enabled);
        assert!(!crate::config::parse("[voice]\nenabled = false").unwrap().voice.enabled);
        let paths = SherpaPaths::default();
        assert_eq!(paths.root(), beside_exe().join("voice"));
        let mut engine = SherpaEngine::try_load(&paths).unwrap();
        engine.ensure_asr().unwrap();
        engine.reset_wake();
        assert!(engine.hints.iter().all(|s| !s.is_null()));
    }

    #[test]
    fn portable_layouts_and_partial_upgrades_resolve_as_one_bundle() {
        let base = std::env::temp_dir().join(format!("holmbar-layout-{}", std::process::id()));
        let data = base.join("data");
        for root in [base.join("app/voice"), base.join("voice"), data.join("voice")] {
            for part in ["asr", "kws"] {
                let dir = root.join(part);
                std::fs::create_dir_all(&dir).unwrap();
                for file in ["tokens.txt", "encoder.int8.onnx", "decoder.onnx", "joiner.onnx"] {
                    std::fs::write(dir.join(file), []).unwrap();
                }
            }
            std::fs::write(root.join("onnxruntime.dll"), []).unwrap();
            assert!(!bundled_files_present_in(&root));
            if root == data.join("voice") {
                assert_eq!(default_root(&base, &data), base.join("voice"));
            }
            std::fs::write(root.join("sherpa-onnx-c-api.dll"), []).unwrap();
            assert_eq!(default_root(&base, &data), root);
        }
        std::fs::remove_dir_all(base).unwrap();
    }
}
