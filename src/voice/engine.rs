//! Local wake and speech recognition on a worker. Only verified questions
//! go to chat, as text. The Windows list recognizer is an app-only fallback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Foundation::Collections::IIterable;
use windows::Foundation::TimeSpan;
use windows::Media::SpeechRecognition::{
    SpeechRecognitionConfidence, SpeechRecognitionListConstraint, SpeechRecognitionResult, SpeechRecognitionResultStatus,
    SpeechRecognizer,
};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::core::{Error, HRESULT, HSTRING, PCWSTR, w};

use crate::events::{AppEvent, EventSender};
use crate::i18n::{tr, trf};
use crate::log;
use crate::voice::Trouble;
use crate::voice::apps;
use crate::voice::ask;
use crate::voice::audio::MicCapture;
use crate::voice::commands::{self, Command, PHRASE_CAP, WAKE_WORDS};
use crate::voice::listener::{Heard as Input, Listener};
use crate::voice::sherpa::{SherpaEngine, SherpaPaths};
use crate::voice::state::{self, Ev, LISTEN_SILENCE_MS, Phase, Said, VoiceState};

/// Messages from the UI thread to the worker.
enum Ctrl {
    /// The voice key: restart wake detection.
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
    wake: bool,
    dictation: bool,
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
    dictations: Sender<Option<super::dictate::Recording>>,
    ctrl: Sender<Ctrl>,
    picks: Sender<(u64, usize)>,
    tx: EventSender,
    tuning: Tuning,
    paths: SherpaPaths,
    alive: Arc<AtomicBool>,
    cancel_slot: CancelSlot,
}

impl VoiceWatch {
    pub fn start(tx: EventSender, debug: bool, low_wake: bool, paths: SherpaPaths, wake: bool, dictation: bool) -> VoiceWatch {
        crate::voice::set_status(crate::voice::VoiceStatus::Starting);
        let tuning = Tuning { debug, low_wake, wake, dictation };
        let (ctx, crx) = channel();
        let (picks, clicks) = channel();
        let (dictations, requests) = channel();
        let alive = Arc::new(AtomicBool::new(true));
        let cancel_slot: CancelSlot = Arc::new(Mutex::new(None));
        let worker_alive = Arc::clone(&alive);
        let worker_cancel = Arc::clone(&cancel_slot);
        let worker_tx = tx.clone();
        let worker_paths = paths.clone();
        let spawned = std::thread::Builder::new().name("voice".into()).spawn(move || {
            let _guard = AliveGuard(worker_alive.clone());
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            worker(&crx, &clicks, &requests, &worker_alive, &worker_tx, tuning, &worker_cancel, &worker_paths);
        });
        if let Err(e) = spawned {
            alive.store(false, Ordering::Release);
            log::debug(&format!("voice thread failed: {e}"));
        } else {
            log::debug("voice: worker thread started");
        }
        VoiceWatch { dictations, picks, ctrl: ctx, tx, tuning, paths, alive, cancel_slot }
    }

    pub fn dictate(&self, key: u16, hold: bool) {
        let _ = self.dictations.send(super::dictate::Recording::new(key, hold));
    }

    pub fn pick(&self, id: u64, index: usize) {
        let _ = self.picks.send((id, index));
    }

    /// True while the background voice worker thread is still running.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    /// The voice key: retry the listener. Returns `false` if the worker
    /// thread is no longer running so the caller can restart it.
    pub fn command(&self) -> bool {
        if !self.is_alive() {
            log::debug("voice: hotkey pressed but worker thread is not running");
            return false;
        }
        say(&self.tx, tr("Say “Hey Eva” and your request."), false);
        if let Err(e) = self.ctrl.send(Ctrl::Command) {
            log::debug(&format!("voice: failed to send hotkey command to worker: {e}"));
            return false;
        }
        // Interrupt a pending Windows wake round so the key takes effect immediately.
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
    pub fn tuning(&self) -> (bool, bool, &SherpaPaths, bool, bool) {
        (self.tuning.debug, self.tuning.low_wake, &self.paths, self.tuning.wake, self.tuning.dictation)
    }
}

impl Drop for VoiceWatch {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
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
/// blamed on the microphone. The code and failing call go
/// to the debug log — never anything anyone said.
fn speech_trouble(e: &Error, api: &str, debug: bool) -> Trouble {
    let code = e.code().0 as u32;
    log::debug(&format!("voice: {api} failed, HRESULT {code:#010x}"));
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
        let Ok(devices): Result<IMMDeviceEnumerator, Error> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return false;
        };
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
    if SpeechRecognizer::SystemSpeechLanguage().is_err() {
        return Some(Trouble { text: tr("Install a Windows speech language.").into(), settings: LANGUAGE_SETTINGS });
    }
    mic_consent_trouble()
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
    /// The key came while showing a result. Resume the wake listener now.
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
    Stop,
}

fn wait_for_recovery(crx: &Receiver<Ctrl>, delay: Duration) -> WaitEnd {
    match crx.recv_timeout(delay) {
        Ok(Ctrl::Stop) | Err(RecvTimeoutError::Disconnected) => WaitEnd::Stop,
        Ok(Ctrl::Command | Ctrl::AudioChanged) | Err(RecvTimeoutError::Timeout) => WaitEnd::Retry,
    }
}

/// How one recogniser session ended.
enum Session {
    /// A command round finished and produced a message to display.
    Done(Said),
    /// Audio devices changed during wake listening; rebuild the recogniser.
    RestartWake,
    /// Transient microphone or engine failure; retry with exponential backoff.
    Recover,
    /// Voice control went off.
    Stop,
}

/// Use a fresh Windows recognizer per session. Both backends retry failures
/// with backoff and allow the user to retry immediately after fixing permissions.
fn worker(
    crx: &Receiver<Ctrl>,
    clicks: &Receiver<(u64, usize)>,
    requests: &Receiver<Option<super::dictate::Recording>>,
    alive: &Arc<AtomicBool>,
    tx: &EventSender,
    t: Tuning,
    cancel_slot: &CancelSlot,
    paths: &SherpaPaths,
) {
    if !t.wake {
        dictation_only(requests, alive, tx, paths);
        return;
    }
    // Prefer offline sherpa-onnx when the DLL and models are installed;
    // otherwise fall back seamlessly to Windows' built-in SpeechRecognizer.
    match SherpaEngine::try_load(paths) {
        Ok(mut engine) => {
            log::debug("voice: using sherpa-onnx offline backend");
            sherpa_worker(crx, clicks, requests, alive, tx, t, &mut engine, paths);
            return;
        }
        Err(_) if super::catalog::index(&paths.model).is_some() => {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(Trouble {
                text: "Voice files unavailable. Download the model in Settings.".into(),
                settings: SOUND_SETTINGS,
            })));
            crate::voice::set_status(crate::voice::VoiceStatus::Trouble("Check voice files".into()));
            return;
        }
        Err(_) => {
            log::debug("voice: offline engine unavailable, using Windows app commands");
        }
    }

    let mut failures = 0u32;
    loop {
        if drain_ctrl(crx) == CtrlState::Stop {
            return;
        }
        let outcome = if let Some(trouble) = precheck_trouble() {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
            Session::Recover
        } else {
            match SpeechRecognizer::new() {
                Ok(rec) => {
                    crate::voice::set_status(crate::voice::VoiceStatus::Ready);
                    let mut st = VoiceState::waking();
                    let outcome = session(crx, tx, &rec, &mut st, t, cancel_slot);
                    let _ = rec.Close();
                    if let Session::Done(said) = outcome {
                        if matches!(show(crx, tx, said, &mut st), Showed::Stop) {
                            return;
                        }
                        failures = 0;
                        continue;
                    }
                    outcome
                }
                Err(e) => {
                    tx.send(AppEvent::Voice(crate::voice::News::Trouble(speech_trouble(&e, "SpeechRecognizer::new", t.debug))));
                    Session::Recover
                }
            }
        };
        match outcome {
            Session::Stop => return,
            Session::RestartWake | Session::Done(_) => continue,
            Session::Recover => {
                if matches!(wait_for_recovery(crx, recovery_delay(failures)), WaitEnd::Stop) {
                    return;
                }
                failures = failures.saturating_add(1);
            }
        }
    }
}

fn say(tx: &EventSender, text: &str, hold: bool) {
    tx.send(AppEvent::Voice(crate::voice::News::Said { text: text.into(), hold }));
}

/// Open and warm both models before starting capture. A first request mustn't
/// lose words while the recognizer loads, or touch a null stream after a retry.
fn sherpa_worker(
    crx: &Receiver<Ctrl>,
    clicks: &Receiver<(u64, usize)>,
    requests: &Receiver<Option<super::dictate::Recording>>,
    alive: &Arc<AtomicBool>,
    tx: &EventSender,
    t: Tuning,
    engine: &mut SherpaEngine,
    paths: &SherpaPaths,
) {
    use super::whisper;
    let root = paths.dll_path().parent().unwrap().join("whisper");
    let managed = super::catalog::index(&paths.model);
    let model = managed.map(|i| super::catalog::MODELS[i]).unwrap_or(whisper::SMALL);
    let mut decoder = whisper::Decoder::start(&root, model);
    if let Some(worker) = &mut decoder {
        worker.alive = Some(alive.clone());
    }
    if managed.is_some() && decoder.is_none() {
        tx.send(AppEvent::Voice(crate::voice::News::Trouble(Trouble {
            text: "Model unavailable. Check the download and CPU support.".into(),
            settings: SOUND_SETTINGS,
        })));
        crate::voice::set_status(crate::voice::VoiceStatus::Trouble("Model unavailable".into()));
        return;
    }
    let mut failures = 0u32;
    let mut pcm = Vec::with_capacity(4096);
    let mut listener = Listener::default();
    let mut answer: Option<Receiver<Result<String, String>>> = None;
    'reopen: loop {
        if drain_ctrl(crx) == CtrlState::Stop {
            return;
        }
        if engine.ensure_asr().is_err() {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(Trouble {
                text: tr("Speech recognition couldn't start.").into(),
                settings: SOUND_SETTINGS,
            })));
            if matches!(wait_for_recovery(crx, recovery_delay(failures)), WaitEnd::Stop) {
                return;
            }
            failures = failures.saturating_add(1);
            continue;
        }
        listener.reset(engine);
        if mic_consent_trouble().is_none()
            && let Ok(mut mic) = MicCapture::open()
        {
            let mut last_packet = std::time::Instant::now();
            let mut ready = false;
            let mut chooser: Option<Chooser> = None;
            let mut recording: Option<super::dictate::Recording> = None;
            'capture: loop {
                if !alive.load(Ordering::Acquire) {
                    return;
                }
                match drain_ctrl(crx) {
                    CtrlState::Stop => return,
                    CtrlState::AudioChanged => continue 'reopen,
                    CtrlState::Command => {
                        recording = None;
                        chooser = None;
                        answer = None;
                        listener.reset(engine);
                    }
                    CtrlState::None => {}
                }
                while let Ok((id, index)) = clicks.try_recv() {
                    if id != 0 && chooser.as_ref().is_some_and(|c| c.id == id)
                        && let Some(c) = chooser.take()
                    {
                        if index == 1 && c.options.len() == 1 {
                            say(tx, tr("Listening for Hey Eva"), false);
                            continue;
                        }
                        let (current, _) = resolve_options(&c.cmd, c.alternate.as_ref());
                        let said = match c.selected(index, &current) {
                            Some(target) => execute(crx, target, t.debug, ""),
                            None => Said::Missed,
                        };
                        say(tx, &state::said_text(&said), false);
                    }
                }
                if let Some(reply) = answer.as_ref() {
                    match reply.try_recv() {
                        Ok(Ok(text)) => {
                            say(tx, &text, true);
                            answer = None;
                        }
                        Ok(Err(error)) => {
                            say(tx, &error, true);
                            answer = None;
                        }
                        Err(TryRecvError::Disconnected) => {
                            say(tx, tr("The provider had a problem. Try again later."), true);
                            answer = None;
                        }
                        Err(TryRecvError::Empty) => {}
                    }
                }
                if mic.read_16k_mono(&mut pcm).is_err() || last_packet.elapsed() > Duration::from_secs(3) {
                    break;
                }
                if !pcm.is_empty() {
                    if !ready {
                        if t.debug || failures > 0 {
                            say(tx, tr("Listening for Hey Eva"), false);
                        }
                        crate::voice::set_status(crate::voice::VoiceStatus::Ready);
                        failures = 0;
                        ready = true;
                    }
                    last_packet = std::time::Instant::now();
                }
                while let Ok(request) = requests.try_recv() {
                    if let Some(r) = &mut recording {
                        r.finish = true;
                        continue;
                    }
                    if decoder.is_none() {
                        say(tx, "Choose a speech model in Settings for dictation.", true);
                        continue;
                    }
                    if let Some(r) = request {
                        answer = None;
                        chooser = None;
                        listener.reset(engine);
                        recording = Some(r);
                        say(tx, "Dictating locally", true);
                    } else {
                        say(tx, "Select a text field before dictating.", true);
                    }
                }
                if let Some(r) = &mut recording {
                    if !r.current() {
                        recording = None;
                        say(tx, "Dictation cancelled. Focus changed.", false);
                        continue;
                    }
                    r.pcm.extend_from_slice(&pcm);
                    if r.ready() {
                        let mut r = recording.take().unwrap();
                        tx.send(AppEvent::Voice(crate::voice::News::Processing));
                        finish_dictation(&mut r, &mut decoder, alive, tx);
                        listener.reset(engine);
                        if mic.read_16k_mono(&mut pcm).is_err() {
                            break;
                        }
                        last_packet = std::time::Instant::now();
                    }
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                if managed.is_some() && decoder.is_none() {
                    crate::voice::set_status(crate::voice::VoiceStatus::Trouble("Restart voice in Settings".into()));
                    return;
                }
                let mut decoded = false;
                for chunk in pcm.chunks_mut(640) {
                    if managed.is_some() && decoder.is_none() {
                        break;
                    }
                    let mut event = listener.feed(engine, chunk);
                    if listener.confirmed_wake
                        && matches!(event, Some(Input::Request(_) | Input::Repeat))
                        && let Some(worker) = decoder.as_mut()
                    {
                        tx.send(AppEvent::Voice(crate::voice::News::Processing));
                        decoded = true;
                        event = match whisper::refine(&mut listener, event.unwrap(), worker) {
                            Some(result) => Some(result),
                            None => {
                                decoder = None;
                                trace(t.debug, "", "whisper", "", "worker unavailable");
                                Some(Input::Repeat)
                            }
                        };
                    }
                    if listener.confirmed_wake && event.is_some() {
                        listener.audio = Vec::new();
                        listener.confirmed_wake = false;
                    }
                    match event {
                        None => {}
                        Some(Input::Listening) => {
                            // Disable clicks immediately. Only a single proposal can still
                            // be accepted by a spoken confirmation in this wake round.
                            if let Some(c) = chooser.as_mut() {
                                c.id = 0;
                            }
                            trace(t.debug, "", "wake", "", "listening");
                            // A slow reply to an earlier question can't replace this session.
                            answer = None;
                            tx.send(AppEvent::Voice(crate::voice::News::Listening));
                        }
                        Some(Input::Repeat) => {
                            chooser = None;
                            trace(t.debug, &listener.last, "unclear", "", "repeat");
                            say(tx, &state::said_text(&Said::Missed), true);
                        }
                        Some(Input::Request(words)) => {
                            match drain_ctrl(crx) {
                                CtrlState::None => {}
                                CtrlState::Stop => return,
                                _ => break 'capture,
                            }
                            tx.send(AppEvent::Voice(crate::voice::News::Processing));
                            let prior = chooser.take();
                            if matches!(words.as_str(), "confirm" | "yes confirm" | "cancel") {
                                if let Some(proposal) = prior
                                    && proposal.accepts(&words)
                                {
                                    let (current, _) = resolve_options(&proposal.cmd, proposal.alternate.as_ref());
                                    if let Some(target) = proposal.selected(0, &current) {
                                        let said = execute(crx, target, t.debug, &words);
                                        say(tx, &state::said_text(&said), false);
                                        continue;
                                    }
                                }
                                trace(t.debug, &words, "confirm", "", "cancelled or expired");
                                say(tx, tr("Listening for Hey Eva"), false);
                            } else if let Some(cmd) = catalog_request(&words) {
                                let heard = &listener.last;
                                let (options, uncertain) = resolve_options(&cmd, listener.alternate.as_ref());
                                match options.as_slice() {
                                    [target] if !listener.check && !uncertain && catalog_request(heard).as_ref() == Some(&cmd) => {
                                        let said = execute(crx, target, t.debug, heard);
                                        say(tx, &state::said_text(&said), false);
                                        continue;
                                    }
                                    [target] => {
                                        let reason = if uncertain { "uncertain app" } else { "uncertain speech" };
                                        trace(t.debug, heard, verb(&cmd), target.name(), reason);
                                    }
                                    [a, b] if commands::normalise(a.name()) != commands::normalise(b.name()) => {
                                        trace(t.debug, heard, verb(&cmd), "", "two matches");
                                    }
                                    _ => {
                                        trace(t.debug, heard, verb(&cmd), "", "no unique match");
                                        say(tx, &state::said_text(&Said::Missed), true);
                                        continue;
                                    }
                                }
                                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                                let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let labels = [0, 1].map(|i| match options.get(i) {
                                    Some(a) => format!("{} {}", verb(&cmd), a.name()),
                                    None => tr("Cancel").to_owned(),
                                });
                                chooser = Some(Chooser {
                                    id, cmd, alternate: listener.alternate.clone(), options, when: std::time::Instant::now(),
                                });
                                tx.send(AppEvent::Voice(crate::voice::News::Choose(crate::voice::Choices { id, labels })));
                            } else {
                                trace(t.debug, "", "chat", "", "question redacted");
                                let (send, recv) = channel();
                                answer = Some(recv);
                                crate::net::spawn("voice ai", move || {
                                    let _ = send.send(ask::ask_ai(&words));
                                });
                            }
                        }
                    }
                }
                if decoded {
                    // Discard packets queued during inference, never replay a stale request.
                    if mic.read_16k_mono(&mut pcm).is_err() {
                        break;
                    }
                    last_packet = std::time::Instant::now();
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        if failures == 0 {
            let trouble = mic_consent_trouble()
                .unwrap_or_else(|| Trouble { text: tr("Recovering microphone…").into(), settings: SOUND_SETTINGS });
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
        }
        if matches!(wait_for_recovery(crx, recovery_delay(failures)), WaitEnd::Stop) {
            return;
        }
        failures = failures.saturating_add(1);
    }
}

fn verb(cmd: &Command) -> &'static str {
    match cmd {
        Command::Open(_) => "Open",
        Command::Close(_) => "Close",
    }
}

// Preserve a complete registered name even when it contains question words
// or is longer than the ordinary command grammar allows.
fn catalog_request(words: &str) -> Option<Command> {
    let parsed = commands::parse(words);
    let Some((verb, name)) = words.split_once(' ') else { return parsed };
    if matches!(&parsed,Some(Command::Open(s)|Command::Close(s)) if s==name) {
        return parsed;
    }
    match verb {
        "open" | "launch" | "start" | "run" if apps::installed().iter().any(|a| commands::normalise(&a.name) == name) => {
            Some(Command::Open(name.into()))
        }
        "close" | "quit" | "exit" | "stop" if apps::running().iter().any(|a| commands::normalise(&a.name) == name) => {
            Some(Command::Close(name.into()))
        }
        _ => parsed,
    }
}

#[derive(PartialEq)]
enum Target {
    Launch(apps::AppEntry),
    Focus(apps::RunningApp),
    Close(apps::RunningApp),
}
impl Target {
    fn name(&self) -> &str {
        match self {
            Self::Launch(a) => &a.name,
            Self::Focus(a) | Self::Close(a) => &a.name,
        }
    }
}
struct Chooser {
    id: u64,
    cmd: Command,
    alternate: Option<Command>,
    options: Vec<Target>,
    when: std::time::Instant,
}

impl Chooser {
    fn selected(&self, index: usize, current: &[Target]) -> Option<&Target> {
        let target = self.options.get(index)?;
        (self.when.elapsed() < Duration::from_secs(15) && current.contains(target)).then_some(target)
    }
}

#[test]
fn choice_is_bound_to_the_original_window_even_after_reordering() {
    let window = |id| Target::Close(apps::RunningApp {
        name: format!("Editor {id}"), exe: "editor.exe".into(), windows: vec![id], hints: vec![],
    });
    let mut c = Chooser {
        id: 1, cmd: Command::Close("editor".into()), alternate: None,
        options: vec![window(1), window(2)], when: std::time::Instant::now(),
    };
    assert!(!c.accepts("confirm"));
    assert!(c.selected(1, &[window(2), window(1)]) == Some(&window(2)));
    assert!(c.selected(0, &[window(2)]).is_none());
    assert!(c.selected(2, &c.options).is_none());
    c.when -= Duration::from_secs(16);
    assert!(c.selected(1, &c.options).is_none());
}

impl Chooser {
    fn accepts(&self, words: &str) -> bool {
        self.options.len() == 1 && matches!(words, "confirm" | "yes confirm") && self.when.elapsed() < Duration::from_secs(15)
    }
}

#[test]
fn an_uncertain_target_needs_a_fresh_explicit_confirmation() {
    let mut proposal = Chooser {
        id: 1, alternate: None,
        when: std::time::Instant::now(),
        cmd: Command::Close("calculator".into()),
        options: vec![Target::Close(apps::RunningApp {
            name: "Calculator".into(),
            exe: "calc.exe".into(),
            windows: vec![1],
            hints: vec![],
        })],
    };
    assert!(proposal.accepts("confirm"));
    for no in ["yes", "cancel", "do not confirm", "confirm chrome"] {
        assert!(!proposal.accepts(no));
    }
    proposal.when -= Duration::from_secs(16);
    assert!(!proposal.accepts("confirm"));
}

#[cfg(test)]
fn resolve_target(cmd: &Command) -> Option<(Target, bool)> {
    let (mut options, check) = resolve_options(cmd, None);
    (options.len() == 1).then(|| (options.remove(0), check))
}

fn match_catalog(cmd: &Command, alternate: Option<&Command>, names: &[String], hints: &[&[String]]) -> (Vec<usize>, bool) {
    let (Command::Open(query) | Command::Close(query)) = cmd;
    let (mut ids, weak) = commands::candidates(query, names, hints);
    if let [i] = ids.as_slice()
        && let Some(other) = alternate
        && !commands::corroborates(other, *i, names, hints)
    {
        let (Command::Open(name) | Command::Close(name)) = other;
        if let Some((j, false)) = commands::select(name, names, hints) {
            ids.push(j);
        }
        return (ids, true);
    }
    (ids, weak)
}

fn resolve_options(cmd: &Command, alternate: Option<&Command>) -> (Vec<Target>, bool) {
    let running = apps::running();
    let names: Vec<_> = running.iter().map(|a| a.name.clone()).collect();
    let hints: Vec<_> = running.iter().map(|a| a.hints.as_slice()).collect();
    let (run, weak) = match_catalog(cmd, alternate, &names, &hints);
    // Windows are grouped by application. A second window isn't a second app.
    if let Command::Close(_) = cmd {
        return (run.into_iter().map(|i| Target::Close(running[i].clone())).collect(), weak);
    }
    let focus = || run.iter().map(|&i| Target::Focus(running[i].clone())).collect();
    let installed = apps::installed();
    let names: Vec<_> = installed.iter().map(|a| a.name.clone()).collect();
    let hints: Vec<_> = installed.iter().map(|a| a.hints.as_slice()).collect();
    let (ids, check) = match_catalog(cmd, alternate, &names, &hints);
    if !run.is_empty() && (ids.is_empty() || (!weak && (run.len() > 1 || ids.len() == 1 &&
        commands::normalise(&running[run[0]].name) == commands::normalise(&names[ids[0]])))) {
        return (focus(), weak);
    }
    (ids.into_iter().map(|i| Target::Launch(installed[i].clone())).collect(), check)
}

#[test]
fn distinguish_clipped_names_and_competing_apps() {
    let names = ["Notepad", "Google Chrome", "Microsoft Edge", "Microsoft Word"].map(String::from);
    let open = |s: &str| Command::Open(s.into());
    assert_eq!(match_catalog(&open("notepad"), Some(&open("notep")), &names, &[]), (vec![0], false));
    assert_eq!(match_catalog(&open("chrome"), Some(&open("google chrome")), &names, &[]), (vec![1], false));
    assert_eq!(match_catalog(&open("chrome"), Some(&open("notepad")), &names, &[]).0, [1, 0]);
    assert_eq!(match_catalog(&open("microsoft"), None, &names, &[]).0, [2, 3]);
}

fn execute(crx: &Receiver<Ctrl>, target: &Target, debug: bool, heard: &str) -> Said {
    if drain_ctrl(crx) != CtrlState::None {
        return Said::Missed;
    }
    let name = target.name().to_owned();
    let (intent, result, said) = match target {
        Target::Launch(a) if apps::launch(a) => ("Open", "shell accepted", Said::Opening(name)),
        Target::Launch(_) => ("Open", "shell failed", Said::NotInstalled),
        Target::Focus(a) => {
            apps::focus(a);
            ("Open", "focus requested", Said::Opening(name))
        }
        Target::Close(a) if apps::close_app(a) > 0 => ("Close", "close requested", Said::Closing(name)),
        Target::Close(_) => ("Close", "close refused or window gone", Said::NotRunning),
    };
    trace(debug, heard, intent, target.name(), result);
    said
}

// Only fixed command vocabulary and words in the selected display name may
// appear in a diagnostic. Never write a free-form transcript, path or reply.
pub(super) fn diagnostic(heard: &str, intent: &str, name: &str, result: &str) -> String {
    let name = if name.len() > 80
        || name.contains(['\\', '/', ':', '@', '\n', '\r'])
        || name.split_whitespace().any(|w| w.len() > 22 || w.starts_with("sk-"))
    {
        "[hidden]"
    } else {
        name
    };
    let label = commands::normalise(name);
    let filtered = heard
        .split_whitespace()
        .take(14)
        .map(|word| {
            if label.split_whitespace().any(|w| w == word)
                || matches!(
                    word,
                    "open"
                        | "close"
                        | "launch"
                        | "start"
                        | "quit"
                        | "stop"
                        | "exit"
                        | "run"
                        | "please"
                        | "can"
                        | "you"
                        | "could"
                        | "um"
                        | "uh"
                        | "confirm"
                        | "cancel"
                        | "chrome"
                        | "groom"
                        | "grown"
                        | "calculator"
                        | "notepad"
                        | "notep"
                        | "note"
                        | "pad"
                        | "khol"
                        | "do"
                        | "kholo"
                        | "band"
                        | "karo"
                        | "kar"
                        | "koldo"
                        | "koldu"
                        | "coldo"
                        | "bangaro"
                        | "bandgaro"
                        | "bungaro"
                )
            {
                word
            } else {
                "_"
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!("wake=verified heard=[{filtered}] intent={intent} matched=[{name}] result={result}")
}

fn trace(enabled: bool, heard: &str, intent: &str, name: &str, result: &str) {
    use std::io::Write;
    if !enabled {
        return;
    }
    let path = crate::config::data_dir().join("voice-debug.log");
    let full = path.metadata().is_ok_and(|m| m.len() > 256 * 1024);
    if let Ok(mut file) = std::fs::OpenOptions::new().write(true).create(true).append(!full).truncate(full).open(path) {
        let _ = writeln!(file, "{} {}", now_ms(), diagnostic(heard, intent, name, result));
    }
}

#[test]
fn trace_does_not_persist_free_text() {
    let line = diagnostic("open chrome private arbitrary words", "Open", "Google Chrome", "shell accepted");
    assert!(line.contains("open chrome") && !line.contains("private") && !line.contains("arbitrary"));
}

/// How the wake phase ended.
enum WakeEnd {
    /// Wake word heard on this recogniser: go straight to `command_round`.
    WakeWord,
    /// The shortcut requested a fresh wake session.
    Hotkey,
    /// Audio devices changed: rebuild the recogniser on the new endpoint.
    AudioChanged,
    /// Voice control went off.
    Stop,
}

/// One wake phase followed by one command round
/// on a dedicated `SpeechRecognizer` instance.
fn session(
    crx: &Receiver<Ctrl>,
    tx: &EventSender,
    rec: &SpeechRecognizer,
    st: &mut VoiceState,
    t: Tuning,
    cancel_slot: &CancelSlot,
) -> Session {
    match wake_phase(crx, tx, rec, st, t, cancel_slot) {
        Ok(WakeEnd::WakeWord) => {}
        Ok(WakeEnd::Hotkey | WakeEnd::AudioChanged) => return Session::RestartWake,
        Ok(WakeEnd::Stop) => return Session::Stop,
        Err(e) => {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(speech_trouble(&e, "wake_phase", t.debug))));
            return Session::Recover;
        }
    }
    match command_round(crx, tx, rec, st, t) {
        Round::Heard(said) => Session::Done(said),
        Round::Trouble(trouble) => {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
            Session::Recover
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
                            tx.send(AppEvent::Voice(crate::voice::News::Said {
                                text: tr("Wake word detected").into(),
                                hold: false,
                            }));
                        }
                        *st = next;
                        return Ok(WakeEnd::WakeWord);
                    }
                }
            }
        }
    }
}

/// A rejected result never arms a command, even on the low setting.
fn heard_wake(res: &SpeechRecognitionResult, low_wake: bool) -> bool {
    let Ok(conf) = res.Confidence() else { return false };
    let good = conf == SpeechRecognitionConfidence::High
        || conf == SpeechRecognitionConfidence::Medium
        || (low_wake && conf == SpeechRecognitionConfidence::Low);
    good && res.Status().is_ok_and(|s| s == SpeechRecognitionResultStatus::Success)
        && res.Text().is_ok_and(|s| commands::is_wake(&s.to_string_lossy()))
}

/// What one command round came to.
enum Round {
    Heard(Said),
    Trouble(Trouble),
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
        return Round::Trouble(speech_trouble(&e, "CompileConstraintsAsync", t.debug));
    }
    let heard = match one_shot(crx, rec) {
        Ok(Some(res)) => res,
        Ok(None) => return Round::Stop,
        Err(e) => return Round::Trouble(speech_trouble(&e, "RecognizeAsync", t.debug)),
    };
    if t.debug {
        debug_result(tx, &heard);
    }
    let text = heard.Text().map(|t| t.to_string_lossy()).unwrap_or_default();
    let Some(cmd) = heard_command(&heard, &text) else {
        return Round::Heard(Said::Missed);
    };
    if drain_ctrl(crx) != CtrlState::None {
        return Round::Heard(Said::Missed);
    }
    tx.send(AppEvent::Voice(crate::voice::News::Processing));
    match apps::decide_with_hints(&cmd, &inst_names, &inst_hints, &run_names, &run_hints) {
        apps::Outcome::Focus(name) => {
            let done = running.iter().find(|a| a.name == name).is_some_and(|a| {
                apps::focus(a);
                true
            });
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
    if !heard.Status().is_ok_and(|s| s == SpeechRecognitionResultStatus::Success)
        || !heard.Confidence().is_ok_and(|c| c == SpeechRecognitionConfidence::High || c == SpeechRecognitionConfidence::Medium)
        || drain_ctrl(crx) != CtrlState::None
    {
        return Choice::Missed;
    }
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
    st = state::step(&st, &Ev::Wake, 100);
    assert!(matches!(show(&rx, &ev_tx, Said::Opening("App".into()), &mut st), Showed::Stop));

    let (tx2, rx2) = channel();
    tx2.send(Ctrl::Command).unwrap();
    let mut st2 = VoiceState::waking();
    st2 = state::step(&st2, &Ev::Wake, 100);
    assert!(matches!(show(&rx2, &ev_tx, Said::Opening("App".into()), &mut st2), Showed::Command));
}

#[test]
fn repeated_wake_command_cycles_keep_working() {
    let mut st = VoiceState::waking();
    let mut t = 1_000u64;
    for _ in 0..12 {
        st = state::step(&st, &Ev::Wake, t);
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
    println!("speech recognised: status={status:?}");
    let _ = rec.Close();
}

#[test]
#[ignore = "checks Windows catalog and opens and closes a fresh Calculator window"]
fn real_catalog_and_calculator() {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
    }
    let installed = apps::installed();
    let running = apps::running();
    let names: Vec<_> = installed.iter().map(|a| a.name.clone()).collect();
    let hints: Vec<_> = installed.iter().map(|a| a.hints.as_slice()).collect();
    let mut exact = 0;
    let mut suggested = 0;
    for (i, name) in names.iter().enumerate() {
        if let Some((idx, check)) = commands::select(&commands::normalise(name), &names, &hints) {
            assert_eq!(idx, i, "display name changed target");
            assert!(!check);
            exact += 1;
        } else {
            let (options, _) = commands::candidates(name, &names, &hints);
            assert!(options.len() > 1 && options.contains(&i), "lost a registered app");
            if options.len() == 2 {
                let cmd = Command::Open(commands::normalise(name));
                let (targets, _) = resolve_options(&cmd, None);
                assert_eq!(targets.len(), 2);
                let chooser = Chooser { id: 1, cmd, alternate: None, options: targets, when: std::time::Instant::now() };
                let (current, _) = resolve_options(&chooser.cmd, None);
                for (row, index) in options.iter().enumerate() {
                    assert!(matches!(chooser.selected(row, &current), Some(Target::Launch(app)) if app == &installed[*index]));
                }
                println!("both choices verified against Windows catalog");
            }
            suggested += 1;
        }
    }
    assert_eq!(exact + suggested, names.len());
    println!("catalog normalized names={} exact={exact} ambiguous={suggested}", names.len());
    for phrase in ["hey eva open chrome", "hey eva open calculator", "hey eva open notepad", "hey eva chrome khol do"] {
        let cmd = commands::parse(phrase).unwrap();
        let (indices, check) = match_catalog(&cmd, None, &names, &hints);
        assert_eq!(indices.len(), 1, "{phrase}");
        assert!(!check);
        let outcome = apps::decide_with_hints(&cmd, &names, &hints, &[], &[]);
        println!("{phrase} intent={cmd:?} launch_match={}", matches!(outcome, apps::Outcome::Launch(_)));
    }
    let is_calc = |a: &apps::RunningApp| {
        let exe = a.exe.rsplit('\\').next().unwrap().to_lowercase();
        matches!(exe.as_str(), "calculatorapp.exe" | "calculator.exe" | "calc.exe")
    };
    assert!(!running.iter().any(is_calc), "Calculator already open, skipping");
    let app = installed.iter().find(|a| a.name.eq_ignore_ascii_case("calculator")).unwrap();
    assert!(match &app.target {
        apps::LaunchTarget::AppsFolder(id) => id.starts_with("Microsoft.WindowsCalculator_"),
        apps::LaunchTarget::Builtin("calc.exe") => true,
        _ => false,
    });
    // Only these two synthetic clips may reach the shell. Check both the
    // decoded command and the selected Windows object before dispatch.
    let bytes = std::fs::read(".tmp/speech.pcm").unwrap();
    let mut engine = SherpaEngine::try_load(&SherpaPaths {
        sherpa_dir: std::env::current_dir().unwrap().join("app/voice").display().to_string(),
        ..Default::default()
    })
    .unwrap();
    engine.ensure_asr().unwrap();
    let mut decoder =
        super::whisper::Decoder::start(&std::env::current_dir().unwrap().join("app/voice/whisper"), super::whisper::SMALL).unwrap();
    let mut from_audio = |index: usize| {
        let mut input = vec![0.0; 48000];
        input.extend(
            bytes[index * 128000..(index + 1) * 128000].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0),
        );
        input.resize(160000, 0.0);
        let mut listener = Listener::default();
        listener.reset(&mut engine);
        let mut woke = false;
        for pcm in input.chunks_mut(480) {
            match listener.feed(&mut engine, pcm) {
                Some(Input::Listening) => woke = true,
                Some(event) if woke => {
                    if let Input::Request(words) = super::whisper::refine(&mut listener, event, &mut decoder).unwrap()
                        && !listener.check
                        && words == listener.last
                    {
                        return catalog_request(&words);
                    }
                    return None;
                }
                _ => {}
            }
        }
        None
    };
    let open = from_audio(2).unwrap();
    let close = from_audio(4).unwrap();
    assert_eq!(open, Command::Open("calculator".into()));
    assert_eq!(close, Command::Close("calculator".into()));
    let (_sender, rx) = channel();
    let (target, check) = resolve_target(&open).unwrap();
    assert!(!check && matches!(&target, Target::Launch(a) if a==app));
    let action = execute(&rx, &target, false, "open calculator");
    println!("calculator shell accepted={}", matches!(action, Said::Opening(_)));
    let wait = || std::thread::sleep(Duration::from_millis(300));
    let fresh = (0..25)
        .find_map(|_| {
            wait();
            apps::running().into_iter().find(is_calc)
        })
        .expect("no new Calculator window");
    assert_eq!(fresh.windows.len(), 1);
    let windows = fresh.windows.clone();
    let now = apps::running();
    let names: Vec<_> = now.iter().map(|a| a.name.clone()).collect();
    let hints: Vec<_> = now.iter().map(|a| a.hints.as_slice()).collect();

    let outcome = apps::decide_with_hints(&close, &[], &[], &names, &hints);
    let exact =
        matches!(outcome, apps::Outcome::Close(ref n) if *n == fresh.name && now.iter().filter(|a| a.name == *n).count()==1);
    println!("close matched new window={exact}");
    let selected = resolve_target(&close);
    if let Some((target, false)) = selected
        && matches!(&target,Target::Close(a) if *a==fresh)
    {
        assert!(matches!(execute(&rx, &target, false, "close calculator"), Said::Closing(_)));
    } else {
        apps::close_app(&fresh);
        panic!("could not select the test window");
    }
    assert!((0..20).any(|_| {
        wait();
        !apps::running().iter().any(|a| a.windows == windows)
    }));
    assert!(exact);
}

#[test]
#[ignore = "reads one second from the default Windows microphone without persisting audio"]
fn eva_default_mic_packets() {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
    let mut mic = MicCapture::open().unwrap();
    let mut frame = Vec::new();
    let start = std::time::Instant::now();
    let mut samples = 0;
    let mut signal = false;
    while samples < 16000 && start.elapsed() < Duration::from_secs(4) {
        mic.read_16k_mono(&mut frame).unwrap();
        samples += frame.len();
        signal |= frame.iter().any(|v| v.abs() > 0.0001);
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("default mic samples={samples} non_silent={signal}");
    assert!(samples >= 16000);
}

#[test]
#[ignore = "opens the Windows microphone briefly with local test models"]
fn live_managed_voice_lifecycle() {
    use crate::voice::{VoiceStatus, status};
    let root = std::env::current_dir().unwrap().join(".tmp/studio-download-test");
    let paths = SherpaPaths { model: "small".into(), sherpa_dir: root.display().to_string(), ..Default::default() };
    paths.validate().unwrap();
    let (tx, _rx) = EventSender::new(Default::default());
    let watch = VoiceWatch::start(tx, false, false, paths, true, false);
    let guard = watch.alive.clone();
    for _ in 0..200 {
        if status() == VoiceStatus::Ready {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let ready = status();
    drop(watch);
    for _ in 0..100 {
        if Arc::strong_count(&guard) == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(Arc::strong_count(&guard), 1);
    assert_eq!(status(), VoiceStatus::Off);
    assert_eq!(ready, VoiceStatus::Ready);
}

// With wake disabled no keyword recognizer or continuous microphone is needed.
fn dictation_only(requests: &Receiver<Option<super::dictate::Recording>>, alive: &Arc<AtomicBool>, tx: &EventSender, paths: &SherpaPaths) {
    use super::whisper;
    let root = paths.dll_path().parent().unwrap().join("whisper");
    let model = super::catalog::index(&paths.model).map(|i| super::catalog::MODELS[i]).unwrap_or(whisper::SMALL);
    let mut decoder = whisper::Decoder::start(&root, model);
    if let Some(d) = &mut decoder {
        d.alive = Some(alive.clone());
    } else {
        tx.send(AppEvent::Voice(crate::voice::News::Trouble(Trouble {
            text: "Dictation model unavailable. Check the download and CPU support.".into(),
            settings: SOUND_SETTINGS,
        })));
        return;
    }
    crate::voice::set_status(crate::voice::VoiceStatus::Ready);
    let mut pcm = Vec::new();
    'next: while let Ok(request) = requests.recv() {
        if !alive.load(Ordering::Acquire) {
            return;
        }
        let Some(mut r) = request else {
            say(tx, "Select a text field before dictating.", false);
            continue;
        };
        if let Some(t) = mic_consent_trouble() {
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(t)));
            continue;
        }
        let Ok(mut mic) = MicCapture::open() else {
            let trouble =
                mic_consent_trouble().unwrap_or(Trouble { text: "Cannot open microphone. Check the Windows input device.".into(), settings: SOUND_SETTINGS });
            tx.send(AppEvent::Voice(crate::voice::News::Trouble(trouble)));
            continue;
        };
        say(tx, "Dictating locally", true);
        let mut last = std::time::Instant::now();
        loop {
            if !alive.load(Ordering::Acquire) {
                return;
            }
            if !r.current() {
                say(tx, "Dictation cancelled. Focus changed.", false);
                continue 'next;
            }
            if mic.read_16k_mono(&mut pcm).is_err() || last.elapsed() > Duration::from_secs(3) {
                say(tx, "Microphone disconnected. Check the input device.", false);
                continue 'next;
            }
            if !pcm.is_empty() {
                last = std::time::Instant::now();
                r.pcm.extend_from_slice(&pcm);
            }
            if requests.try_recv().is_ok() || r.ready() {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        drop(mic);
        tx.send(AppEvent::Voice(crate::voice::News::Processing));
        finish_dictation(&mut r, &mut decoder, alive, tx);
        if decoder.is_none() {
            return;
        }
    }
}
fn finish_dictation(r: &mut super::dictate::Recording, decoder: &mut Option<super::whisper::Decoder>, alive: &AtomicBool, tx: &EventSender) {
    let samples = std::mem::take(&mut r.pcm);
    let result = if samples.len() < 3200 { Some((String::new(), 0.)) } else { decoder.as_mut().and_then(|d| d.decode(samples, true)) };
    if !alive.load(Ordering::Acquire) {
        return;
    }
    let message = match result {
        Some((text, score)) if !text.is_empty() && score >= 0.38 => {
            if r.insert(&text, alive) {
                "Dictation inserted"
            } else {
                "Cannot type here. Check focus and permissions."
            }
        }
        Some(_) => "No clear speech detected.",
        None => {
            *decoder = None;
            "Dictation failed. Restart voice in Settings."
        }
    };
    say(tx, message, false);
}

#[test]
#[ignore = "uses the cached Small model without opening the microphone"]
fn dictation_only_releases_idle_worker() {
    use crate::voice::{VoiceStatus, status};
    let root = std::env::current_dir().unwrap().join(".tmp/studio-download-test");
    let paths = SherpaPaths { model: "small".into(), sherpa_dir: root.display().to_string(), ..Default::default() };
    let (tx, _rx) = EventSender::new(Default::default());
    let watch = VoiceWatch::start(tx, false, false, paths, false, true);
    let guard = watch.alive.clone();
    for _ in 0..100 {
        if status() == VoiceStatus::Ready {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(status(), VoiceStatus::Ready);
    drop(watch);
    for _ in 0..100 {
        if Arc::strong_count(&guard) == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(Arc::strong_count(&guard), 1);
    assert_eq!(status(), VoiceStatus::Off);
}
