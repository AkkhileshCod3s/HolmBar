//! Lightweight WASAPI microphone capture outputting 16 kHz mono `f32` PCM
//! samples for `sherpa-onnx`. Releases all audio resources cleanly on `Drop`.

use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator,
    MMDeviceEnumerator, WAVEFORMATEX, WAVE_FORMAT_PCM, eCapture, eConsole,
};

/// `WAVE_FORMAT_IEEE_FLOAT` tag (mmreg.h).
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};

/// Target sample rate expected by sherpa-onnx KWS and ASR models.
pub const TARGET_SAMPLE_RATE: u32 = 16_000;
/// Half-width of the windowed-sinc anti-aliasing FIR kernel (total taps = 2 * HALF_TAPS + 1).
const HALF_TAPS: usize = 8;

/// Active shared-mode capture stream from the default Windows capture device.
pub struct MicCapture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    channels: usize,
    sample_rate: u32,
    bits_per_sample: u16,
    is_float: bool,
    resample_pos: f64,
    /// Trailing mono input samples from the previous packet so windowed-sinc
    /// resampling is seamless across packet boundaries with zero clamping.
    history: Vec<f32>,
    /// Combined `history` + current packet buffer reused to avoid allocations.
    scratch: Vec<f32>,
}

impl MicCapture {
    /// Opens the default capture endpoint and starts streaming PCM audio.
    /// Call with COM initialised on the voice worker thread.
    pub fn open() -> Result<Self, String> {
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("IMMDeviceEnumerator failed: {e}"))?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eCapture, eConsole)
                .map_err(|e| format!("no default microphone: {e}"))?;
            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("IAudioClient activate failed: {e}"))?;

            let fmt_ptr = client
                .GetMixFormat()
                .map_err(|e| format!("GetMixFormat failed: {e}"))?;
            if fmt_ptr.is_null() {
                return Err("microphone returned null mix format".into());
            }
            let fmt = *fmt_ptr;
            let is_float = is_ieee_float(fmt_ptr);
            if fmt.nChannels == 0 || fmt.nSamplesPerSec == 0 || !matches!(fmt.wBitsPerSample, 16 | 24 | 32) {
                CoTaskMemFree(Some(fmt_ptr.cast()));
                return Err("unsupported microphone format".into());
            }

            // 500 ms buffer in 100 ns units prevents dropped frames during CPU
            // inference spikes or first-time ASR model loading.
            // Pass `fmt_ptr` directly (NOT `&fmt`): on Windows 11 `GetMixFormat`
            // returns a 40-byte `WAVEFORMATEXTENSIBLE`, and copying into a plain
            // `WAVEFORMATEX` truncates its trailing 22 bytes and makes Initialize fail.
            let buffer_duration = 5_000_000i64;
            let init_res = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                0,
                buffer_duration,
                0,
                fmt_ptr,
                None,
            );
            CoTaskMemFree(Some(fmt_ptr.cast()));
            init_res.map_err(|e| format!("IAudioClient::Initialize failed: {e}"))?;

            let capture: IAudioCaptureClient = client
                .GetService()
                .map_err(|e| format!("GetService(IAudioCaptureClient) failed: {e}"))?;
            client
                .Start()
                .map_err(|e| format!("IAudioClient::Start failed: {e}"))?;

            let sample_rate = fmt.nSamplesPerSec.max(1);
            let channels = fmt.nChannels.max(1);
            let bits_per_sample = fmt.wBitsPerSample;
            crate::log::debug(&format!(
                "voice: WASAPI mic ready (rate={sample_rate} Hz, ch={channels}, bits={bits_per_sample}, float={is_float}, buf=500ms)"
            ));

            Ok(Self {
                client,
                capture,
                channels: channels as usize,
                sample_rate,
                bits_per_sample,
                is_float,
                resample_pos: 0.0,
                history: Vec::with_capacity(HALF_TAPS * 2 + 1),
                scratch: Vec::with_capacity(8192),
            })
        }
    }

    /// Reads all currently queued packets, mixes down to mono, and resamples to
    /// 16 kHz `f32` PCM into `out`. Returns `Err` if the device disconnected.
    pub fn read_16k_mono(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        out.clear();
        let mut mono = Vec::new();
        unsafe {
            loop {
                let packet_len = self
                    .capture
                    .GetNextPacketSize()
                    .map_err(|e| format!("GetNextPacketSize failed: {e}"))?;
                if packet_len == 0 {
                    break;
                }
                let mut data_ptr = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                self.capture
                    .GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None)
                    .map_err(|e| format!("GetBuffer failed: {e}"))?;

                let frame_count = frames as usize;
                // AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY == 0x1
                if flags & 0x1 != 0 {
                    crate::log::debug("voice: WASAPI audio discontinuity (buffer overflow or glitch)");
                }
                // AUDCLNT_BUFFERFLAGS_SILENT == 0x2
                if flags & 0x2 != 0 || data_ptr.is_null() {
                    mono.extend(std::iter::repeat_n(0.0f32, frame_count));
                } else {
                    decode_mono(
                        data_ptr,
                        frame_count,
                        self.channels,
                        self.bits_per_sample,
                        self.is_float,
                        &mut mono,
                    );
                }

                self.capture
                    .ReleaseBuffer(frames)
                    .map_err(|e| format!("ReleaseBuffer failed: {e}"))?;
            }
        }
        if !mono.is_empty() {
            self.resample(&mono, out);
        }
        Ok(())
    }

    /// Anti-aliased windowed-sinc resampling from `self.sample_rate` to
    /// `TARGET_SAMPLE_RATE` (16 kHz). Prevents high-frequency consonant energy
    /// (above 8 kHz Nyquist) from aliasing back into the speech band when
    /// downsampling from 44.1 kHz / 48 kHz microphones.
    fn resample(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.sample_rate == TARGET_SAMPLE_RATE {
            out.extend_from_slice(input);
            return;
        }
        let ratio = self.sample_rate as f64 / TARGET_SAMPLE_RATE as f64;
        // Cutoff slightly below the 16 kHz Nyquist to preserve crisp consonants
        // while attenuating aliasing frequencies.
        let cutoff = if self.sample_rate > TARGET_SAMPLE_RATE {
            0.90 / ratio
        } else {
            0.90
        };

        self.scratch.clear();
        self.scratch.extend_from_slice(&self.history);
        self.scratch.extend_from_slice(input);

        let total = self.scratch.len();
        let half = HALF_TAPS as f64;
        let max_pos = total as f64 - half - 1.0;
        let mut pos = self.resample_pos.max(half);
        let pi = std::f64::consts::PI;

        while pos <= max_pos {
            let center = pos.floor() as isize;
            let mut acc = 0.0f64;
            let mut wsum = 0.0f64;
            for k in -(HALF_TAPS as isize)..=(HALF_TAPS as isize) {
                let idx = center + k;
                if idx < 0 || idx >= total as isize {
                    continue;
                }
                let x = idx as f64 - pos;
                let sinc = if x.abs() < 1e-6 {
                    1.0
                } else {
                    let arg = pi * x * cutoff;
                    arg.sin() / arg
                };
                // Hamming window over [-HALF_TAPS, HALF_TAPS].
                let win = 0.54 + 0.46 * (pi * x / (half + 1.0)).cos();
                let w = sinc * win;
                acc += self.scratch[idx as usize] as f64 * w;
                wsum += w;
            }
            let sample = if wsum.abs() > 1e-9 { (acc / wsum) as f32 } else { 0.0 };
            out.push(sample.clamp(-1.0, 1.0));
            pos += ratio;
        }

        // Keep enough trailing samples for the next chunk's filter lookbehind/lookahead.
        let keep = (HALF_TAPS * 2 + 2).min(total);
        let dropped = total - keep;
        self.history.clear();
        self.history.extend_from_slice(&self.scratch[dropped..]);
        self.resample_pos = pos - dropped as f64;
    }
}

impl Drop for MicCapture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}

/// Detects IEEE float mix formats for both plain `WAVEFORMATEX` and `WAVEFORMATEXTENSIBLE`.
unsafe fn is_ieee_float(fmt_ptr: *const WAVEFORMATEX) -> bool {
    let fmt = unsafe { *fmt_ptr };
    if fmt.wFormatTag == WAVE_FORMAT_IEEE_FLOAT {
        return true;
    }
    if fmt.wFormatTag == WAVE_FORMAT_PCM as u16 {
        return false;
    }
    // WAVE_FORMAT_EXTENSIBLE (0xFFFE): SubFormat GUID Data1 is at byte offset 24.
    if fmt.wFormatTag == 0xFFFE && fmt.cbSize >= 22 {
        let base = fmt_ptr.cast::<u8>();
        let sub_data1 = unsafe { u32::from_le_bytes(*(base.add(24).cast::<[u8; 4]>())) };
        return sub_data1 == 0x0000_0003; // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    }
    fmt.wBitsPerSample == 32
}

/// Converts interleaved PCM/float frames into mono `f32` samples in `[-1.0, 1.0]`.
unsafe fn decode_mono(
    data_ptr: *const u8,
    frames: usize,
    channels: usize,
    bits_per_sample: u16,
    is_float: bool,
    out: &mut Vec<f32>,
) {
    let inv_ch = 1.0 / channels as f32;
    if is_float && bits_per_sample == 32 {
        let samples = unsafe { std::slice::from_raw_parts(data_ptr.cast::<f32>(), frames * channels) };
        for frame in samples.chunks_exact(channels) {
            let sum: f32 = frame.iter().copied().sum();
            out.push((sum * inv_ch).clamp(-1.0, 1.0));
        }
    } else if bits_per_sample == 16 {
        let samples = unsafe { std::slice::from_raw_parts(data_ptr.cast::<i16>(), frames * channels) };
        for frame in samples.chunks_exact(channels) {
            let sum: f32 = frame.iter().map(|&s| s as f32 / 32768.0).sum();
            out.push((sum * inv_ch).clamp(-1.0, 1.0));
        }
    } else if bits_per_sample == 24 {
        let bytes = unsafe { std::slice::from_raw_parts(data_ptr, frames * channels * 3) };
        for frame in bytes.chunks_exact(channels * 3) {
            let sum = frame.chunks_exact(3).map(|b| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32).sum::<f32>();
            out.push(sum * inv_ch / 2_147_483_648.0);
        }
    } else if bits_per_sample == 32 {
        let samples = unsafe { std::slice::from_raw_parts(data_ptr.cast::<i32>(), frames * channels) };
        for frame in samples.chunks_exact(channels) {
            let sum: f32 = frame.iter().map(|&s| s as f32 / 2_147_483_648.0).sum();
            out.push((sum * inv_ch).clamp(-1.0, 1.0));
        }
    } else {
        out.extend(std::iter::repeat_n(0.0f32, frames));
    }
}

/// Remove DC and low fan rumble before both decoders. Smooth the gain over
/// syllables and cap it so a quiet room doesn't become full-volume hiss.
#[derive(Default)]
pub struct Level {
    previous: f32,
    high: f32,
    peak: f32,
}

impl Level {
    pub fn apply(&mut self, samples: &mut [f32]) {
        for sample in samples {
            let input = if sample.is_finite() { *sample } else { 0.0 };
            self.high = 0.985 * (self.high + input - self.previous);
            self.previous = input;
            self.peak = (self.peak * 0.9998).max(self.high.abs());
            *sample = self.high * (0.45 / self.peak.max(0.075));
        }
    }
}

#[test]
fn packed_stereo_and_extreme_levels_stay_in_range() {
    let bytes = [0u8, 0, 128, 0, 0, 128, 255, 255, 127, 255, 255, 127];
    let mut out = Vec::new();
    unsafe { decode_mono(bytes.as_ptr(), 2, 2, 24, false, &mut out) };
    assert_eq!(out[0], -1.0);
    assert!(out[1] > 0.999);
    out.push(f32::NAN);
    out.extend([0.0; 512]);
    Level::default().apply(&mut out);
    assert!(out.iter().all(|s| s.abs() < 0.46));
    assert!(out.last().unwrap().abs() < 0.001);
}
