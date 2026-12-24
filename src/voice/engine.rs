//! The voice worker: one thread that owns the recogniser and never touches
//! the UI, answering with `AppEvent::Voice(..)`. Phase A listens for the
//! wake word continuously; a wake word or the voice key starts phase B, one
//! recognition of "open/close <app>" phrases built from the apps this PC has
//! right now. Only list constraints are compiled, so nothing uses the online
//! speech service; no audio is kept, and nothing anyone says is logged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Foundation::Collections::IIterable;
use windows::Foundation::TimeSpan;
use windows::Media::SpeechRecognition::{
    SpeechRecognitionConfidence, SpeechRecognitionListConstraint, SpeechRecognitionResult, SpeechRecognitionResultStatus, SpeechRecognizer,
};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoInitializeEx, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::core::{Error, HSTRING, HRESULT, PCWSTR, w};

use crate::events::{AppEvent, EventSender};
use crate::i18n::{tr, trf};
use crate::log;
use crate::voice::apps;
use crate::voice::ask;
use crate::voice::audio::MicCapture;
use crate::voice::commands::{self, Command, PHRASE_CAP, WAKE_WORDS};
use crate::voice::sherpa::{SherpaEngine, SherpaPaths};
use crate::voice::state::{self, Ev, LISTEN_SILENCE_MS, Phase, Said, VoiceState};
use crate::voice::Trouble;

/// Messages from the UI thread to the worker.
enum Ctrl {
    /// The voice key: start phase B now.
    Command,
    /// An audio device was added or removed: re-check and recover cleanly.
    AudioChanged,
    /// `[voice] enabled` went off: let go of the microphone and end.
    Stop,
}

/// How long a wake round waits for the first words before trying again.
const WAKE_SILENCE_MS: u64 = 4_000;
/// Exponential backoff bounds for automatic recovery after transient mic failures.
const RECOVERY_BASE_MS: u64 = 1_000;
const RECOVERY_MAX_MS: u64 = 30_000;
/// The smallest command list worth trying after compile failures.
const PHRASE_MIN: usize = 40;
/// "Speech recognition is disabled by policy" — the privacy switch is off.
/// (0x80070005, a denied microphone, comes back as itself and reads the same.)
const PRIVACY_DENIED: HRESULT = HRESULT(0x80045509u32 as i32);
/// E_ACCESSDENIED: Windows refused the microphone for this program.
const ACCESS_DENIED: u32 = 0x8007_0005;
/// The Windows settings page for each kind of trouble.
const SPEECH_SETTINGS: &str = "ms-settings:privacy-speech";
const MIC_SETTINGS: &str = "ms-settings:privacy-microphone";
const SOUND_SETTINGS: &str = "ms-settings:sound";
const LANGUAGE_SETTINGS: &str = "ms-settings:regionlanguage";
/// The self-test settings, carried into the worker.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Tuning {
    /// Show short island messages for each step; never logged.
    debug: bool,
    /// Also take the wake word at Low confidence.
    low_wake: bool,
}

/// Shared handle to the recogniser currently waiting in the wake phase so the
/// hotkey or Stop can interrupt it immediately instead of waiting for silence.
type CancelSlot = Arc<Mutex<Option<SpeechRecognizer>>>;

/// Clears `CancelSlot` on every exit path from a recognition call.
struct CancelGuard<'a>(&'a CancelSlot);

impl Drop for CancelGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = None;
        }
    }
}

/// Asks the currently active wake recogniser to stop without holding the lock.
fn interrupt_wake(slot: &CancelSlot) {
    let rec = slot.lock().ok().and_then(|mut g| g.take());
    if let Some(rec) = rec {
        if let Err(e) = rec.StopRecognitionAsync() {
            log::debug(&format!("voice: StopRecognitionAsync failed: {e}"));
        }
    }
}

/// Marks the worker as stopped on every exit path, including early returns.
struct AliveGuard(Arc<AtomicBool>);

impl Drop for AliveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Keeps the worker alive while voice control is on. Dropping it stops the
/// thread and releases the microphone.
pub struct VoiceWatch {
    ctrl: Sender<Ctrl>,
    tx: EventSender,
    tuning: Tuning,
    paths: SherpaPaths,
    alive: Arc<AtomicBool>,
    cancel_slot: CancelSlot,
}

impl VoiceWatch {
    pub fn start(tx: EventSender, debug: bool, low_wake: bool, paths: SherpaPaths) -> VoiceWatch {
        crate::voice::set_status(crate::voice::VoiceStatus::Starting);
        let tuning = Tuning { debug, low_wake };
        let (ctx, crx) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        let cancel_slot: CancelSlot = Arc::new(Mutex::new(None));
        let worker_alive = Arc::clone(&alive);
        let worker_cancel = Arc::clone(&cancel_slot);
        let worker_tx = tx.clone();
        let worker_paths = paths.clone();
        let spawned = std::thread::Builder::new().name("voice".into()).spawn(move || {
            let _guard = AliveGuard(worker_alive);
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            worker(&crx, &worker_tx, tuning, &worker_cancel, &worker_paths);
        });
        if let Err(e) = spawned {
            alive.store(false, Ordering::Release);
            log::debug(&format!("voice thread failed: {e}"));
        } else {
            log::debug("voice: worker thread started");
        }
        VoiceWatch { ctrl: ctx, tx, tuning, paths, alive, cancel_slot }
    }

    /// True while the background voice worker thread is still running.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// The voice key: straight to a command. Returns `false` if the worker
    /// thread is no longer running so the caller can restart it.
    pub fn command(&self) -> bool {
        if !self.is_alive() {
            log::debug("voice: hotkey pressed but worker thread is not running");
            return false;
        }
        if self.tuning.debug {
            self.tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Hotkey pressed").into(), hold: false }));
        }
        if let Err(e) = self.ctrl.send(Ctrl::Command) {
            log::debug(&format!("voice: failed to send hotkey command to worker: {e}"));
            return false;
        }
        // Wake-phase recognition blocks until silence otherwise; stop it now so
        // the user can speak a command straight after pressing Ctrl+Alt+H.
        interrupt_wake(&self.cancel_slot);
        true
    }

    /// An audio device connected, disconnected, or changed default endpoint.
    /// Interrupts wake listening so the worker re-initialises on the new device.
    pub fn audio_changed(&self) {
        if !self.is_alive() {
            return;
        }
        let _ = self.ctrl.send(Ctrl::AudioChanged);
        interrupt_wake(&self.cancel_slot);
    }

    /// The self-test settings this watch was started with, so the UI can tell
    /// when a reload needs a fresh worker.
    pub fn tuning(&self) -> (bool, bool, &SherpaPaths) {
        (self.tuning.debug, self.tuning.low_wake, &self.paths)
    }
}

impl Drop for VoiceWatch {
    fn drop(&mut self) {
        log::debug("voice: watch dropped, telling the worker to stop");
        crate::voice::set_status(crate::voice::VoiceStatus::Off);
        let _ = self.ctrl.send(Ctrl::Stop);
        interrupt_wake(&self.cancel_slot);
    }
}

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

/// The user-facing trouble for a speech error, with the settings page that
/// fixes it. Only E_ACCESSDENIED is a microphone refusal; the privacy-policy
/// code is online speech being off; anything else is reported as itself, not
/// blamed on the microphone. The code, the failing call and the exe path go
/// to the debug log — never anything anyone said.
fn speech_trouble(e: &Error, api: &str, debug: bool) -> Trouble {
    let code = e.code().0 as u32;
    log::debug(&format!("voice: {api} failed, HRESULT {code:#010x}, exe {:?}: {e}", std::env::current_exe()));
    let (base, settings, always_code) = if e.code() == PRIVACY_DENIED {
        (tr("Turn on Speech in Windows Settings, Privacy and security."), SPEECH_SETTINGS, false)
    } else if code == ACCESS_DENIED {
        (tr("Allow desktop apps to use the microphone in Windows Settings, Privacy and security, Microphone."), MIC_SETTINGS, false)
    } else {
        (tr("Speech recognition couldn't start."), SPEECH_SETTINGS, true)
    };
    let text = if debug || always_code { trf("{} (HRESULT {})", &[&base, &format!("{code:#010x}")]) } else { base.into() };
    Trouble { text, settings }
}

/// The confidence as one word for the self-test popup.
fn confidence_word(c: SpeechRecognitionConfidence) -> String {
    if c == SpeechRecognitionConfidence::High {
        tr("High").into()
    } else if c == SpeechRecognitionConfidence::Medium {
        tr("Medium").into()
    } else if c == SpeechRecognitionConfidence::Low {
        tr("Low").into()
    } else {
        tr("Rejected").into()
    }
}

/// Self-test: one recognition result as its phrase and confidence, or
/// "heard nothing" when the round timed out. Shown only, never logged.
fn debug_result(tx: &EventSender, res: &SpeechRecognitionResult) {
    let text = res.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
    let ok = res.Status().is_ok_and(|s| s == SpeechRecognitionResultStatus::Success);
    let msg = if ok && !text.is_empty() {
        let conf = res.Confidence().map(confidence_word).unwrap_or_default();
        trf("Heard: {} ({})", &[&text, &conf])
    } else {
        tr("heard nothing").into()
    };
    tx.send(AppEvent::Voice(crate::voice::News::Said { text: msg, hold: false }));
}

/// True when Windows has a capture device to open.
fn has_microphone() -> bool {
    unsafe {
        let Ok(devices): Result<IMMDeviceEnumerator, Error> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return false };
        devices.GetDefaultAudioEndpoint(eCapture, eConsole).is_ok()
    }
}

/// The trouble this PC can see without opening the microphone: no device,
/// online speech off, no speech language, or a microphone refusal in Windows'
/// own privacy settings. Reading those settings means the microphone is only
/// blamed when it is actually denied — not for every error.
fn precheck_trouble() -> Option<Trouble> {
    if !has_microphone() {
        return Some(Trouble { text: tr("No microphone found.").into(), settings: SOUND_SETTINGS });
    }
    if online_speech_off() {
        return Some(Trouble { text: tr("Turn on Speech in Windows Settings, Privacy and security.").into(), settings: SPEECH_SETTINGS });
    }
    if SpeechRecognizer::SystemSpeechLanguage().is_err() {
        return Some(Trouble { text: tr("Install a Windows speech language.").into(), settings: LANGUAGE_SETTINGS });
    }
    mic_consent_trouble()
}

/// "Online speech recognition" is off in Windows' privacy settings.
fn online_speech_off() -> bool {
    crate::controls::registry::read_number(w!(r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy"), w!("HasAccepted")) == Some(0)
}

/// A microphone refusal Windows records for apps in general, for desktop apps,
/// or for this very exe — each with its own sentence. A switch that isn't
/// there is on, as Windows takes it; only an explicit "Deny" is trouble.
fn mic_consent_trouble() -> Option<Trouble> {
    const MIC: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone";
    let denied = |key: &str| {
        let k = HSTRING::from(key);
        crate::controls::registry::read_string(PCWSTR(k.as_ptr()), w!("Value")).is_some_and(|v| v.eq_ignore_ascii_case("Deny"))
    };
    let mic = |text: &str| Trouble { text: text.into(), settings: MIC_SETTINGS };
    if denied(MIC) {
        return Some(mic(tr("Allow apps to use the microphone in Windows Settings.")));
    }
    let desktop = format!(r"{MIC}\NonPackaged");
    if denied(&desktop) {
        return Some(mic(tr("Allow desktop apps to use the microphone in Windows Settings, Privacy and security, Microphone.")));
    }
    if let Ok(exe) = std::env::current_exe() {
        // Windows names a desktop app's key by its path, with '\' as '#'.
        let key = format!(r"{desktop}\{}", exe.to_string_lossy().replace('\\', "#"));
        if denied(&key) {
            return Some(mic(tr("Allow Holmbar to use the microphone in Windows Settings.")));
        }
    }
    None
}

/// Where a finished round goes next.
enum Showed {
    /// Back to phase A.
    Wake,
    /// The key came while the result showed: another command at once.
    Command,
    /// Voice control went off.
    Stop,
}

/// Exponential backoff delay (1s, 2s, 4s, ..., capped at 30s) for transient errors.
fn recovery_delay(attempt: u32) -> Duration {
    let shift = attempt.min(5);
    let ms = RECOVERY_BASE_MS.saturating_mul(1u64 << shift).min(RECOVERY_MAX_MS);
    Duration::from_millis(ms)
}

/// True when a speech error is caused by a permanent privacy/permission setting
/// that requires user action rather than automatic retry.
fn is_permission_error(e: &Error) -> bool {
    e.code() == PRIVACY_DENIED || (e.code().0 as u32) == ACCESS_DENIED
}

/// Outcome of draining all currently queued control messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CtrlState {
    None,
    /// One or more hotkey presses arrived (coalesced into one).
    Command,
    /// Audio devices changed; rebuild the recogniser cleanly.
    AudioChanged,
    /// Stop was requested or the sender disconnected.
    Stop,
}

/// Drains queued control messages without blocking so repeated hotkey taps
/// coalesce into a single session and `Stop` always wins.
fn drain_ctrl(crx: &Receiver<Ctrl>) -> CtrlState {
    let mut saw_command = false;
    let mut saw_audio = false;
    loop {
        match crx.try_recv() {
            Ok(Ctrl::Stop) | Err(TryRecvError::Disconnected) => return CtrlState::Stop,
            Ok(Ctrl::Command) => saw_command = true,
            Ok(Ctrl::AudioChanged) => saw_audio = true,
            Err(TryRecvError::Empty) => {
                return if saw_command {
                    CtrlState::Command
                } else if saw_audio {
                    CtrlState::AudioChanged
                } else {
                    CtrlState::None
                };
            }
        }
    }
}

/// Waits for `delay` during automatic recovery, waking early on hotkey,
/// audio-device change, or stop.
enum WaitEnd {
    Retry,
    Command,
    Stop,
}

fn wait_for_recovery(crx: &Receiver<Ctrl>, delay: Duration) -> WaitEnd {
    match crx.recv_timeout(delay) {
        Ok(Ctrl::Stop) | Err(RecvTimeoutError::Disconnected) => WaitEnd::Stop,
        Ok(Ctrl::Command) => WaitEnd::Command,
        Ok(Ctrl::AudioChanged) | Err(RecvTimeoutError::Timeout) => WaitEnd::Retry,
    }
}

/// How one recogniser session ended.
enum Session {
    /// A command round finished and produced a message to display.
    Done(Said),
    /// The hotkey interrupted wake listening; open a fresh recogniser and go
    /// straight to the command round without racing the stopped one.
    RestartCommand,
    /// Audio devices changed during wake listening; rebuild the recogniser.
    RestartWake,
    /// Permanent privacy/permission error; wait for the hotkey before retrying.
    Parked,
    /// Transient microphone or engine failure; retry with exponential backoff.
    Recover,
    /// Voice control went off.
    Stop,
}

/// The thread body: creates a fresh `SpeechRecognizer` for each session so
/// every command starts with clean microphone and constraint state and
/// releases the previous session immediately when done. Permission errors park
/// until the hotkey; transient microphone/engine errors recover automatically
/// with exponential backoff.
fn worker(crx: &Receiver<Ctrl>, tx: &EventSender, t: Tuning, cancel_slot: &CancelSlot, paths: &SherpaPaths) {
    // Prefer offline sherpa-onnx when the DLL and models are installed;
    // otherwise fall back seamlessly to Windows' built-in SpeechRecognizer.
    match SherpaEngine::try_load(paths) {
        Ok(mut engine) => {
            log::debug("voice: using sherpa-onnx offline backend");
            sherpa_worker(crx, tx, t, &mut engine);
            return;
        }
        Err(reason) => {
            log::debug(&format!("voice: sherpa-onnx unavailable ({reason}); using Windows speech fallback"));
        }
    }

    let mut st = VoiceState::waking();
    let mut straight_to_command = false;
    let mut failures: u32 = 0;

    if let Some(trouble) = precheck_trouble() {
        log::debug(&format!("voice: precheck trouble: {}", trouble.text));
        tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
        match waits_for_key(crx) {
            true => straight_to_command = true,
            false => return,
        }
    } else {
        log::debug("voice: microphone and speech language ready");
        crate::voice::set_status(crate::voice::VoiceStatus::Ready);
    }
    loop {
        match drain_ctrl(crx) {
            CtrlState::Stop => {
                log::debug("voice: worker stopped");
                return;
            }
            CtrlState::Command => straight_to_command = true,
            CtrlState::AudioChanged | CtrlState::None => {}
        }
        match SpeechRecognizer::new() {
            Ok(rec) => {
                let tag = rec.CurrentLanguage().and_then(|l| l.LanguageTag()).map(|t| t.to_string_lossy()).unwrap_or_else(|_| "?".into());
                log::debug(&format!("voice: recogniser ready, language {tag}"));
                failures = 0;
                let outcome = session(crx, tx, &rec, &mut st, t, straight_to_command, cancel_slot);
                // Always close the recogniser before waiting or starting the next
                // session so Windows releases the microphone capture graph cleanly.
                if let Err(e) = rec.Close() {
                    log::debug(&format!("voice: rec.Close failed: {e}"));
                }
                straight_to_command = false;
                match outcome {
                    Session::Done(said) => match show(crx, tx, said, &mut st) {
                        Showed::Wake => {}
                        Showed::Command => {
                            st = state::step(&st, &Ev::Hotkey, now_ms());
                            straight_to_command = true;
                        }
                        Showed::Stop => {
                            log::debug("voice: worker stopped");
                            return;
                        }
                    },
                    Session::RestartCommand => {
                        st = state::step(&st, &Ev::Hotkey, now_ms());
                        straight_to_command = true;
                    }
                    Session::RestartWake => {
                        log::debug("voice: restarting wake listener after audio device change");
                    }
                    Session::Parked => {
                        if !waits_for_key(crx) {
                            return;
                        }
                        straight_to_command = true;
                    }
                    Session::Recover => {
                        let delay = recovery_delay(failures);
                        failures = failures.saturating_add(1);
                        log::debug(&format!("voice: recovering microphone in {} ms (attempt {failures})", delay.as_millis()));
                        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Recovering microphone…").into(), hold: false }));
                        match wait_for_recovery(crx, delay) {
                            WaitEnd::Stop => return,
                            WaitEnd::Command => straight_to_command = true,
                            WaitEnd::Retry => {}
                        }
                    }
                    Session::Stop => {
                        log::debug("voice: worker stopped");
                        return;
                    }
                }
            }
            Err(e) => {
                let trouble = speech_trouble(&e, "SpeechRecognizer::new", t.debug);
                tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
                if is_permission_error(&e) {
                    if !waits_for_key(crx) {
                        return;
                    }
                    straight_to_command = true;
                } else {
                    let delay = recovery_delay(failures);
                    failures = failures.saturating_add(1);
                    log::debug(&format!("voice: retrying recogniser init in {} ms (attempt {failures})", delay.as_millis()));
                    match wait_for_recovery(crx, delay) {
                        WaitEnd::Stop => return,
                        WaitEnd::Command => straight_to_command = true,
                        WaitEnd::Retry => {}
                    }
                }
            }
        }
    }
}

/// Full offline `sherpa-onnx` loop: lightweight KWS wake-word monitoring,
/// streaming ASR (+ optional VAD) for commands and questions, app control via
/// `voice::apps`, and AI questions via HolmBar's existing AI chat pipeline.
fn sherpa_worker(crx: &Receiver<Ctrl>, tx: &EventSender, t: Tuning, engine: &mut SherpaEngine) {
    let mut failures: u32 = 0;
    let mut pcm = Vec::with_capacity(4096);
    let mut listening = false;
    let mut listen_started = std::time::Instant::now();
    const MAX_LISTEN: Duration = Duration::from_secs(12);

    loop {
        match drain_ctrl(crx) {
            CtrlState::Stop => {
                log::debug("voice: sherpa-onnx worker stopped");
                return;
            }
            CtrlState::Command => {
                if let Err(e) = engine.ensure_asr() {
                    log::debug(&format!("voice: failed to lazy-load ASR: {e}"));
                    tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Speech recognition couldn't start.").into(), hold: false }));
                    continue;
                }
                engine.reset_command();
                engine.reset_wake();
                listening = true;
                listen_started = std::time::Instant::now();
                tx.send(AppEvent::Voice(crate::voice::News::Listening));
            }
            CtrlState::AudioChanged | CtrlState::None => {}
        }

        let mut mic = match MicCapture::open() {
            Ok(m) => {
                failures = 0;
                if !listening {
                    crate::voice::set_status(crate::voice::VoiceStatus::Ready);
                }
                if t.debug && !listening {
                    tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Voice is on").into(), hold: false }));
                }
                m
            }
            Err(e) => {
                let delay = recovery_delay(failures);
                failures = failures.saturating_add(1);
                log::debug(&format!("voice: WASAPI mic open failed ({e}); retrying in {} ms", delay.as_millis()));
                if failures == 1 {
                    tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Recovering microphone…").into(), hold: false }));
                } else {
                    tx.send(AppEvent::Voice(crate::voice::News::Trouble(crate::voice::Trouble {
                        text: tr("No microphone found.").into(),
                        settings: SOUND_SETTINGS,
                    })));
                }
                match wait_for_recovery(crx, delay) {
                    WaitEnd::Stop => return,
                    WaitEnd::Command => {
                        listening = true;
                        listen_started = std::time::Instant::now();
                    }
                    WaitEnd::Retry => {}
                }
                continue;
            }
        };

        let mut got_audio = false;
        loop {
            match drain_ctrl(crx) {
                CtrlState::Stop => return,
                CtrlState::AudioChanged => {
                    log::debug("voice: audio device changed; reopening WASAPI mic");
                    break;
                }
                CtrlState::Command => {
                    if let Err(e) = engine.ensure_asr() {
                        log::debug(&format!("voice: failed to lazy-load ASR: {e}"));
                        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Speech recognition couldn't start.").into(), hold: false }));
                        continue;
                    }
                    engine.reset_command();
                    engine.reset_wake();
                    listening = true;
                    listen_started = std::time::Instant::now();
                    log::debug("voice: hotkey started sherpa-onnx command session");
                    tx.send(AppEvent::Voice(crate::voice::News::Listening));
                }
                CtrlState::None => {}
            }

            if let Err(e) = mic.read_16k_mono(&mut pcm) {
                log::debug(&format!("voice: mic read error ({e}); recovering"));
                tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Recovering microphone…").into(), hold: false }));
                break;
            }

            if !pcm.is_empty() {
                if !got_audio {
                    got_audio = true;
                    log::debug(&format!("voice: receiving 16 kHz PCM audio ({} samples in first chunk)", pcm.len()));
                }
                if !listening {
                    if let Some(wake) = engine.accept_wake(&pcm) {
                        log::debug("voice: sherpa-onnx wake word detected");
                        if t.debug {
                            tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Wake word detected").into(), hold: false }));
                        }
                        if commands::is_wake(&wake) || !wake.is_empty() {
                            if let Err(e) = engine.ensure_asr() {
                                log::debug(&format!("voice: failed to lazy-load ASR after wake word: {e}"));
                                tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Speech recognition couldn't start.").into(), hold: false }));
                                continue;
                            }
                            engine.reset_command();
                            listening = true;
                            listen_started = std::time::Instant::now();
                            tx.send(AppEvent::Voice(crate::voice::News::Listening));
                        }
                    }
                } else if let Some(transcript) = engine.accept_command(&pcm) {
                    log::debug(&format!("voice: ASR session complete ({} chars)", transcript.len()));
                    drop(mic);
                    handle_sherpa_utterance(tx, t, engine, &transcript);
                    listening = false;
                    engine.reset_wake();
                    break;
                }
            }

            if listening && listen_started.elapsed() >= MAX_LISTEN {
                let tail = engine.finish_and_take_asr();
                listening = false;
                if !tail.is_empty() {
                    log::debug(&format!("voice: ASR session flushed on timeout ({} chars)", tail.len()));
                    drop(mic);
                    handle_sherpa_utterance(tx, t, engine, &tail);
                    engine.reset_wake();
                    break;
                } else {
                    log::debug("voice: ASR session timed out with empty transcript");
                    tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("I didn't catch that").into(), hold: false }));
                    if t.debug {
                        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Voice is on").into(), hold: false }));
                    }
                }
            }

            // Drain capture packets promptly during active speech while staying
            // ultra-lightweight during idle wake-word monitoring.
            let poll_ms = if listening { 15 } else { 40 };
            std::thread::sleep(Duration::from_millis(poll_ms));
        }
    }
}

/// Routes a completed `sherpa-onnx` transcript: open/close commands go to
/// `voice::apps`; any other natural sentence or question goes through HolmBar's
/// existing AI chat pipeline and displays the response directly on the notch.
fn handle_sherpa_utterance(tx: &EventSender, t: Tuning, engine: &SherpaEngine, text: &str) {
    if t.debug {
        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Processing command").into(), hold: false }));
    }
    if let Some(cmd) = commands::parse(text) {
        let installed = apps::installed();
        let running = apps::running();
        let inst_names: Vec<String> = installed.iter().map(|a| a.name.clone()).collect();
        let inst_hints: Vec<&[String]> = installed.iter().map(|a| a.hints.as_slice()).collect();
        let run_names: Vec<String> = running.iter().map(|a| a.name.clone()).collect();
        let run_hints: Vec<&[String]> = running.iter().map(|a| a.hints.as_slice()).collect();
        let outcome = apps::decide_with_hints(&cmd, &inst_names, &inst_hints, &run_names, &run_hints);
        let outcome_kind = match &outcome {
            apps::Outcome::Focus(_) => "focus",
            apps::Outcome::Launch(_) => "launch",
            apps::Outcome::Close(_) => "close",
            apps::Outcome::Choose(_) => "choose",
            apps::Outcome::NotFound => "not_found",
        };
        log::debug(&format!(
            "voice: routing command ({}, outcome={outcome_kind}, installed={}, running={})",
            if matches!(cmd, Command::Open(_)) { "open" } else { "close" },
            installed.len(),
            running.len()
        ));
        let (said, hold) = match outcome {
            apps::Outcome::Focus(name) => {
                let done = running.iter().find(|a| a.name == name).is_some_and(|a| { apps::focus(a); true });
                (if done { Said::Opening(name) } else { Said::NotRunning }, false)
            }
            apps::Outcome::Launch(name) => {
                let done = installed.iter().find(|a| a.name == name).is_some_and(|a| apps::launch(a));
                (if done { Said::Opening(name) } else { Said::NotInstalled }, false)
            }
            apps::Outcome::Close(name) => {
                let done = running.iter().find(|a| a.name == name).is_some_and(|a| apps::close_app(a) > 0);
                (if done { Said::Closing(name) } else { Said::NotRunning }, false)
            }
            apps::Outcome::Choose(names) => (Said::Ambiguous(names), true),
            apps::Outcome::NotFound => (
                match cmd {
                    Command::Open(_) => Said::NotInstalled,
                    Command::Close(_) => Said::NotRunning,
                },
                false,
            ),
        };
        tx.send(AppEvent::Voice(crate::voice::News::Said { text: state::said_text(&said), hold }));
        return;
    }

    // Normal spoken question: dispatch on its own thread so the voice worker
    // never blocks on network latency and immediately resumes wake-word monitoring.
    let question = text.to_string();
    let tx_ai = tx.clone();
    log::debug(&format!("voice: routing {} chars to AI chat", question.len()));
    tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Sending to AI…").into(), hold: true }));
    let _ = engine; // TTS remains decoupled for future playback.
    crate::net::spawn("voice ai", move || {
        match ask::ask_ai(&question) {
            Ok(reply) => {
                tx_ai.send(AppEvent::Voice(crate::voice::News::Said { text: reply, hold: true }));
            }
            Err(err) => {
                tx_ai.send(AppEvent::Voice(crate::voice::News::Said { text: err, hold: false }));
            }
        }
    });
}

/// Blocks until the key starts another try (true) or voice goes off (false).
fn waits_for_key(crx: &Receiver<Ctrl>) -> bool {
    loop {
        match crx.recv() {
            Ok(Ctrl::Command) => {
                log::debug("voice: key pressed, trying again");
                return true;
            }
            Ok(Ctrl::AudioChanged) => {
                log::debug("voice: audio device changed while parked, retrying");
                return true;
            }
            Ok(Ctrl::Stop) | Err(_) => {
                log::debug("voice: worker stopped");
                return false;
            }
        }
    }
}

/// How the wake phase ended.
enum WakeEnd {
    /// Wake word heard on this recogniser: go straight to `command_round`.
    WakeWord,
    /// Hotkey interrupted wake listening: start a fresh recogniser for the command.
    Hotkey,
    /// Audio devices changed: rebuild the recogniser on the new endpoint.
    AudioChanged,
    /// Voice control went off.
    Stop,
}

/// One wake phase (unless skipped by the hotkey) followed by one command round
/// on a dedicated `SpeechRecognizer` instance.
fn session(
    crx: &Receiver<Ctrl>,
    tx: &EventSender,
    rec: &SpeechRecognizer,
    st: &mut VoiceState,
    t: Tuning,
    straight_to_command: bool,
    cancel_slot: &CancelSlot,
) -> Session {
    if !straight_to_command {
        match wake_phase(crx, tx, rec, st, t, cancel_slot) {
            Ok(WakeEnd::WakeWord) => {}
            Ok(WakeEnd::Hotkey) => return Session::RestartCommand,
            Ok(WakeEnd::AudioChanged) => return Session::RestartWake,
            Ok(WakeEnd::Stop) => return Session::Stop,
            Err(e) => {
                tx.send(AppEvent::Voice(crate::voice::News::Trouble(speech_trouble(&e, "wake_phase", t.debug))));
                return if is_permission_error(&e) { Session::Parked } else { Session::Recover };
            }
        }
    } else if t.debug {
        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Voice is on").into(), hold: false }));
    }
    match command_round(crx, tx, rec, st, t) {
        Round::Heard(said) => Session::Done(said),
        Round::Trouble(trouble, permission) => {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
            if permission { Session::Parked } else { Session::Recover }
        }
        Round::Stop => Session::Stop,
    }
}

/// Phase A: listen for the wake word in one-shot rounds.
///
/// A continuous session is deliberately not used: stopping one leaves the
/// recogniser unable to run the command round's `RecognizeAsync` (it stalls
/// after "Listening…"). One-shot rounds use the same reliable path as commands.
fn wake_phase(
    crx: &Receiver<Ctrl>,
    tx: &EventSender,
    rec: &SpeechRecognizer,
    st: &mut VoiceState,
    t: Tuning,
    cancel_slot: &CancelSlot,
) -> Result<WakeEnd, Error> {
    if t.debug {
        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Voice is on").into(), hold: false }));
    }
    set_constraint(rec, &wake_phrases())?;
    loop {
        if let Ok(mut slot) = cancel_slot.lock() {
            *slot = Some(rec.clone());
        }
        let result = {
            let _clear = CancelGuard(cancel_slot);
            recognize(crx, rec, WAKE_SILENCE_MS, 800, 3_000, true)
        };
        // Honour a hotkey, audio change, or stop that interrupted the round
        // (whether it came back Ok or Err) before emitting a debug message.
        match drain_ctrl(crx) {
            CtrlState::Stop => return Ok(WakeEnd::Stop),
            CtrlState::Command => {
                log::debug("voice: key pressed, interrupting wake phase");
                return Ok(WakeEnd::Hotkey);
            }
            CtrlState::AudioChanged => return Ok(WakeEnd::AudioChanged),
            CtrlState::None => {}
        }
        match result? {
            Heard::Stop => return Ok(WakeEnd::Stop),
            Heard::Hotkey => {
                log::debug("voice: key pressed during the wake phase");
                return Ok(WakeEnd::Hotkey);
            }
            Heard::Result(res) => {
                if t.debug {
                    debug_result(tx, &res);
                }
                if heard_wake(&res, t.low_wake) {
                    let next = state::step(st, &Ev::Wake, now_ms());
                    if next.phase == Phase::Listening {
                        log::debug("voice: wake word heard");
                        if t.debug {
                            tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Wake word detected").into(), hold: false }));
                        }
                        *st = next;
                        return Ok(WakeEnd::WakeWord);
                    }
                }
            }
        }
    }
}

/// Truly one of the wake words, at Low confidence or better — and at Rejected
/// too when the self-test allows it. The constraint holds only wake phrases, so
/// a result that matches one is the user calling, even when Windows is unsure
/// of the made-up name.
fn heard_wake(res: &SpeechRecognitionResult, low_wake: bool) -> bool {
    let Ok(text) = res.Text() else { return false };
    let Ok(conf) = res.Confidence() else { return false };
    let too_weak = conf == SpeechRecognitionConfidence::Rejected && !low_wake;
    !too_weak && commands::is_wake(&text.to_string_lossy())
}

/// What one command round came to.
enum Round {
    Heard(Said),
    /// Trouble plus whether it is a permanent permission/policy refusal.
    Trouble(Trouble, bool),
    Stop,
}

/// Phase B: fresh app lists, one recognition of the command phrases, and the
/// command run here on this thread — the UI never waits for anything.
fn command_round(crx: &Receiver<Ctrl>, tx: &EventSender, rec: &SpeechRecognizer, st: &mut VoiceState, t: Tuning) -> Round {
    if drain_ctrl(crx) == CtrlState::Stop {
        return Round::Stop;
    }
    tx.send(AppEvent::Voice(crate::voice::News::Listening));
    let installed = apps::installed();
    let running = apps::running();
    let inst_names: Vec<String> = installed.iter().map(|a| a.name.clone()).collect();
    let inst_hints: Vec<&[String]> = installed.iter().map(|a| a.hints.as_slice()).collect();
    let run_names: Vec<String> = running.iter().map(|a| a.name.clone()).collect();
    let run_hints: Vec<&[String]> = running.iter().map(|a| a.hints.as_slice()).collect();
    if let Err(e) = compile_commands(rec, &inst_names, &run_names) {
        return Round::Trouble(speech_trouble(&e, "CompileConstraintsAsync", t.debug), is_permission_error(&e));
    }
    let heard = match one_shot(crx, rec) {
        Ok(Some(res)) => res,
        Ok(None) => return Round::Stop,
        Err(e) => return Round::Trouble(speech_trouble(&e, "RecognizeAsync", t.debug), is_permission_error(&e)),
    };
    if t.debug {
        debug_result(tx, &heard);
    }
    let text = heard.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
    let Some(cmd) = heard_command(&heard, &text) else {
        return Round::Heard(Said::Missed);
    };
    if t.debug {
        tx.send(AppEvent::Voice(crate::voice::News::Said { text: tr("Processing command").into(), hold: false }));
    }
    match apps::decide_with_hints(&cmd, &inst_names, &inst_hints, &run_names, &run_hints) {
        apps::Outcome::Focus(name) => {
            let done = running.iter().find(|a| a.name == name).is_some_and(|a| { apps::focus(a); true });
            Round::Heard(if done { Said::Opening(name) } else { Said::NotRunning })
        }
        apps::Outcome::Launch(name) => {
            let done = installed.iter().find(|a| a.name == name).is_some_and(|a| apps::launch(a));
            Round::Heard(if done { Said::Opening(name) } else { Said::NotInstalled })
        }
        apps::Outcome::Close(name) => {
            let done = running.iter().find(|a| a.name == name).is_some_and(|a| apps::close_app(a) > 0);
            Round::Heard(if done { Said::Closing(name) } else { Said::NotRunning })
        }
        apps::Outcome::Choose(names) => {
            *st = state::step(st, &Ev::Heard(Said::Ambiguous(names.clone())), now_ms());
            let ask = state::said_text(&Said::Ambiguous(names.clone()));
            tx.send(AppEvent::Voice(crate::voice::News::Said { text: ask, hold: true }));
            let name = match choose(crx, tx, rec, &names, t) {
                Choice::Picked(name) => name,
                Choice::Missed => return Round::Heard(Said::Missed),
                Choice::Stop => return Round::Stop,
            };
            match cmd {
                Command::Open(_) => {
                    act_open(&name, &installed, &running);
                    Round::Heard(Said::Opening(name))
                }
                Command::Close(_) => {
                    act_close(&name, &running);
                    Round::Heard(Said::Closing(name))
                }
            }
        }
        apps::Outcome::NotFound => Round::Heard(match cmd {
            Command::Open(_) => Said::NotInstalled,
            Command::Close(_) => Said::NotRunning,
        }),
    }
}

/// Runs an "open" for a chosen name: focus what runs, else launch it.
fn act_open(name: &str, installed: &[apps::AppEntry], running: &[apps::RunningApp]) {
    if let Some(app) = running.iter().find(|a| a.name == name) {
        apps::focus(app);
    } else if let Some(app) = installed.iter().find(|a| a.name == name) {
        apps::launch(app);
    }
}

fn act_close(name: &str, running: &[apps::RunningApp]) {
    if let Some(app) = running.iter().find(|a| a.name == name) {
        apps::close_app(app);
    }
}

/// A result is a command only if it compiled to one with Medium confidence
/// or better; anything else is "I didn't catch that".
fn heard_command(res: &SpeechRecognitionResult, text: &str) -> Option<Command> {
    let status = res.Status().ok()?;
    if status != SpeechRecognitionResultStatus::Success {
        return None;
    }
    let conf = res.Confidence().ok()?;
    if conf == SpeechRecognitionConfidence::Low || conf == SpeechRecognitionConfidence::Rejected {
        return None;
    }
    commands::parse(text)
}

/// Outcome of a disambiguation round.
enum Choice {
    Picked(String),
    Missed,
    Stop,
}

/// Asks once more with only the chosen names in the constraint; the name
/// `heard` picks, if one.
fn choose(crx: &Receiver<Ctrl>, tx: &EventSender, rec: &SpeechRecognizer, names: &[String], t: Tuning) -> Choice {
    let Ok(c) = SpeechRecognitionListConstraint::Create(&iterable(names)) else {
        return Choice::Missed;
    };
    if clear_and_compile(rec, &c).is_err() {
        return Choice::Missed;
    }
    log::debug(&format!("voice: {} names compiled for the choice", names.len()));
    let heard = match one_shot(crx, rec) {
        Ok(Some(res)) => res,
        Ok(None) => return Choice::Stop,
        Err(_) => return Choice::Missed,
    };
    if t.debug {
        debug_result(tx, &heard);
    }
    let text = heard.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
    // People answer with the bare name, or with "open Chrome" again.
    let query = commands::parse(&text).map_or(text.clone(), |cmd| match cmd {
        Command::Open(t) | Command::Close(t) => t,
    });
    match commands::best_match(&query, names) {
        commands::Match::Found(i) => Choice::Picked(names[i].clone()),
        _ => Choice::Missed,
    }
}

/// Says the result and holds the island's words for `SHOW_MS`.
fn show(crx: &Receiver<Ctrl>, tx: &EventSender, said: Said, st: &mut VoiceState) -> Showed {
    tx.send(AppEvent::Voice(crate::voice::News::Said { text: state::said_text(&said), hold: false }));
    *st = state::step(st, &Ev::Heard(said), now_ms());
    let cut_short = match crx.recv_timeout(Duration::from_millis(state::SHOW_MS)) {
        Ok(Ctrl::Stop) | Err(RecvTimeoutError::Disconnected) => return Showed::Stop,
        Ok(Ctrl::Command) => true,
        Ok(Ctrl::AudioChanged) | Err(RecvTimeoutError::Timeout) => false,
    };
    *st = state::step(st, &Ev::Shown, now_ms());
    if cut_short { Showed::Command } else { Showed::Wake }
}

/// The wake phrases, as Windows will hear them.
fn wake_phrases() -> Vec<String> {
    WAKE_WORDS.iter().map(|w| commands::normalise(w)).collect()
}

fn iterable(names: &[String]) -> IIterable<HSTRING> {
    let v: Vec<HSTRING> = names.iter().map(|n| HSTRING::from(n.as_str())).collect();
    v.into()
}

/// Points the recogniser at one list of phrases and compiles it.
fn set_constraint(rec: &SpeechRecognizer, phrases: &[String]) -> Result<(), Error> {
    let c = SpeechRecognitionListConstraint::Create(&iterable(phrases))?;
    clear_and_compile(rec, &c)?;
    log::debug(&format!("voice: {} phrases compiled", phrases.len()));
    Ok(())
}

fn clear_and_compile(rec: &SpeechRecognizer, c: &SpeechRecognitionListConstraint) -> Result<(), Error> {
    let constraints = rec.Constraints()?;
    constraints.Clear()?;
    constraints.Append(c)?;
    let done = rec.CompileConstraintsAsync()?.join()?;
    match done.Status() {
        Ok(s) if s == SpeechRecognitionResultStatus::Success => Ok(()),
        Ok(s) => Err(Error::from_hresult(HRESULT(0x80045500u32 as i32 | s.0))),
        Err(e) => Err(e),
    }
}

/// The command list, shrinking and recompiling until it takes.
fn compile_commands(rec: &SpeechRecognizer, installed: &[String], running: &[String]) -> Result<(), Error> {
    let mut cap = PHRASE_CAP;
    loop {
        let phrases = commands::command_phrases(installed, running, cap);
        match set_constraint(rec, &phrases) {
            Ok(()) => return Ok(()),
            Err(e) if cap / 2 < PHRASE_MIN || phrases.is_empty() => return Err(e),
            Err(_) => cap /= 2,
        }
    }
}

/// How one recognition round ended.
enum Heard {
    /// A result came back (it may still be empty or a timeout).
    Result(SpeechRecognitionResult),
    /// Voice control went off.
    Stop,
    /// The voice key was pressed.
    Hotkey,
}

/// One `RecognizeAsync` round, waited out with `.join()` on this thread.
///
/// `.join()` pumps COM and completes round after round on the recogniser's own
/// thread; polling `Status()`, the `.when` callback, or joining from another
/// thread all stall after the first round. Control keys are honoured between
/// rounds (a round is kept short by the timeouts below).
fn recognize(
    crx: &Receiver<Ctrl>,
    rec: &SpeechRecognizer,
    initial_ms: u64,
    end_ms: u64,
    babble_ms: u64,
    watch_hotkey: bool,
) -> Result<Heard, Error> {
    match drain_ctrl(crx) {
        CtrlState::Stop => return Ok(Heard::Stop),
        CtrlState::Command if watch_hotkey => return Ok(Heard::Hotkey),
        _ => {}
    }
    listen_timeouts(rec, initial_ms, end_ms, babble_ms)?;
    let res = rec.RecognizeAsync()?.join()?;
    Ok(Heard::Result(res))
}

/// One command-round recognition with generous end-silence and babble windows
/// so natural pauses don't cut commands short; `Ok(None)`: voice went off.
fn one_shot(crx: &Receiver<Ctrl>, rec: &SpeechRecognizer) -> Result<Option<SpeechRecognitionResult>, Error> {
    match recognize(crx, rec, LISTEN_SILENCE_MS, 1_500, 6_000, false)? {
        Heard::Result(res) => Ok(Some(res)),
        _ => Ok(None),
    }
}

/// How long a recognition round waits: `initial_ms` for the first words, then
/// `end_ms` of trailing silence to finalise, and `babble_ms` on unintelligible
/// noise so a round ends promptly instead of lingering on room sound.
fn listen_timeouts(rec: &SpeechRecognizer, initial_ms: u64, end_ms: u64, babble_ms: u64) -> Result<(), Error> {
    let t = rec.Timeouts()?;
    t.SetInitialSilenceTimeout(TimeSpan { duration: initial_ms as i64 * 10_000, ..Default::default() })?;
    t.SetEndSilenceTimeout(TimeSpan { duration: end_ms as i64 * 10_000, ..Default::default() })?;
    t.SetBabbleTimeout(TimeSpan { duration: babble_ms as i64 * 10_000, ..Default::default() })?;
    Ok(())
}

#[test]
fn recovery_backoff_grows_exponentially_and_caps() {
    assert_eq!(recovery_delay(0), Duration::from_secs(1));
    assert_eq!(recovery_delay(1), Duration::from_secs(2));
    assert_eq!(recovery_delay(2), Duration::from_secs(4));
    assert_eq!(recovery_delay(3), Duration::from_secs(8));
    assert_eq!(recovery_delay(4), Duration::from_secs(16));
    assert_eq!(recovery_delay(5), Duration::from_secs(30));
    assert_eq!(recovery_delay(99), Duration::from_secs(30));
}

#[test]
fn drain_ctrl_reports_audio_change_and_command_beats_it() {
    let (tx, rx) = channel();
    tx.send(Ctrl::AudioChanged).unwrap();
    assert_eq!(drain_ctrl(&rx), CtrlState::AudioChanged);
    tx.send(Ctrl::AudioChanged).unwrap();
    tx.send(Ctrl::Command).unwrap();
    assert_eq!(drain_ctrl(&rx), CtrlState::Command);
}

#[test]
fn drain_ctrl_coalesces_hotkeys_and_stop_wins() {
    let (tx, rx) = channel();
    assert_eq!(drain_ctrl(&rx), CtrlState::None);
    tx.send(Ctrl::Command).unwrap();
    tx.send(Ctrl::Command).unwrap();
    tx.send(Ctrl::Command).unwrap();
    assert_eq!(drain_ctrl(&rx), CtrlState::Command);
    assert_eq!(drain_ctrl(&rx), CtrlState::None);
    tx.send(Ctrl::Command).unwrap();
    tx.send(Ctrl::Stop).unwrap();
    assert_eq!(drain_ctrl(&rx), CtrlState::Stop);
    drop(tx);
    assert_eq!(drain_ctrl(&rx), CtrlState::Stop);
}

#[test]
fn show_stops_when_channel_disconnects_and_restarts_on_hotkey() {
    let (ev_tx, _ev_rx) = crate::events::EventSender::new(windows::Win32::Foundation::HWND(std::ptr::null_mut()));
    let (tx, rx) = channel();
    drop(tx);
    let mut st = VoiceState::waking();
    st = state::step(&st, &Ev::Hotkey, 100);
    assert!(matches!(show(&rx, &ev_tx, Said::Opening("App".into()), &mut st), Showed::Stop));

    let (tx2, rx2) = channel();
    tx2.send(Ctrl::Command).unwrap();
    let mut st2 = VoiceState::waking();
    st2 = state::step(&st2, &Ev::Hotkey, 100);
    assert!(matches!(show(&rx2, &ev_tx, Said::Opening("App".into()), &mut st2), Showed::Command));
}

#[test]
fn repeated_wake_command_cycles_keep_working() {
    let mut st = VoiceState::waking();
    let mut t = 1_000u64;
    for _ in 0..12 {
        st = state::step(&st, &Ev::Hotkey, t);
        assert_eq!(st.phase, Phase::Listening);
        st = state::step(&st, &Ev::Heard(Said::Opening("Notepad".into())), t + 100);
        assert_eq!(st.phase, Phase::Showing(Said::Opening("Notepad".into())));
        st = state::step(&st, &Ev::Shown, t + 2_100);
        assert_eq!(st.phase, Phase::Waking);
        t += 5_000;
    }
}

/// Live wiring check for a real microphone: builds the recogniser and
/// compiles the wake and command constraints without listening. Run by hand
/// with `cargo test voice_live_compiles -- --ignored`.
#[test]
#[ignore = "opens Windows' speech recogniser on this PC"]
fn voice_live_compiles_constraints() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let rec = SpeechRecognizer::new().expect("SpeechRecognizer::new");
    set_constraint(&rec, &wake_phrases()).expect("the wake constraint compiles");
    let installed: Vec<String> = apps::installed().into_iter().map(|a| a.name).collect();
    let running: Vec<String> = apps::running().into_iter().map(|a| a.name).collect();
    let phrases = commands::command_phrases(&installed, &running, PHRASE_CAP);
    assert!(!phrases.is_empty(), "this PC has app names to put in the constraint");
    set_constraint(&rec, &phrases).expect("the command constraint compiles");
    println!("speech wiring ok: {} command phrases compile", phrases.len());
}

/// Each error goes to its own sentence and settings page; only E_ACCESSDENIED
/// is blamed on the microphone, and an unknown code is reported as itself.
#[test]
fn speech_errors_are_not_all_blamed_on_the_microphone() {
    let err = |code: u32| Error::from_hresult(HRESULT(code as i32));
    let privacy = speech_trouble(&err(0x8004_5509), "test", false);
    assert_eq!(privacy.settings, SPEECH_SETTINGS);
    assert!(privacy.text.contains("Turn on Speech"), "{}", privacy.text);
    let denied = speech_trouble(&err(0x8007_0005), "test", false);
    assert_eq!(denied.settings, MIC_SETTINGS);
    assert!(denied.text.contains("microphone"), "{}", denied.text);
    let other = speech_trouble(&err(0x8004_5500), "test", false);
    assert_eq!(other.settings, SPEECH_SETTINGS);
    assert!(!other.text.contains("microphone"), "an unknown error must not blame the mic: {}", other.text);
    assert!(other.text.contains("0x80045500"), "the code is shown: {}", other.text);
    // In self-test the known errors also carry their code.
    assert!(speech_trouble(&err(0x8007_0005), "test", true).text.contains("0x80070005"));
}

/// Live check that speech is actually recognised on this PC: the precheck
/// passes and a recognition round returns without a permission error. Run by
/// hand with `cargo test voice_live_recognises -- --ignored --nocapture`.
#[test]
#[ignore = "opens Windows' speech recogniser on this PC"]
fn voice_live_recognises() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    assert!(precheck_trouble().is_none(), "this PC must allow speech and the microphone");
    let rec = SpeechRecognizer::new().expect("SpeechRecognizer::new");
    set_constraint(&rec, &wake_phrases()).expect("the wake constraint compiles");
    rec.Timeouts().unwrap().SetInitialSilenceTimeout(TimeSpan { duration: 2_000 * 10_000, ..Default::default() }).unwrap();
    let res = rec.RecognizeAsync().expect("RecognizeAsync starts").join().expect("recognition returns a result");
    let status = res.Status().expect("a status");
    assert_eq!(status, SpeechRecognitionResultStatus::Success, "recognition ran (say a wake word to hear it matched)");
    println!("speech recognised: status={status:?}, text={:?}", res.Text().map(|t| t.to_string_lossy()));
    let _ = rec.Close();
}
