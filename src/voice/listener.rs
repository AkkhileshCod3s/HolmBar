//! One offline session for live WASAPI capture and repeatable PCM replay.
//! Only the local keyword detector sees idle audio. On a hit, replay a short
//! window to verify the phrase and recover words spoken during its lookahead.

use super::{audio::Level, commands, sherpa::SherpaEngine};
use std::collections::VecDeque;

const RATE: usize = 16_000;
const HISTORY: usize = 2 * RATE;
const LIMIT: usize = 14 * RATE;

#[derive(Debug, PartialEq)]
pub enum Heard {
    Listening,
    Repeat,
    Request(String),
}

#[derive(Default)]
pub struct Listener {
    pub last: String,
    pub audio: Vec<f32>,
    pub separate: bool,
    pub confirmed_wake: bool,
    pub check: bool,
    pub alternate: Option<commands::Command>,
    level: Level,
    history: VecDeque<f32>,
    elapsed: usize,
    verified: bool,
    offset_only: bool,
    announced: bool,
    hints: Vec<String>,
    partial: String,
    stable: usize,
}

impl Listener {
    pub fn reset(&mut self, engine: &mut SherpaEngine) {
        engine.reset_wake();
        *self = Self::default();
    }

    pub fn feed(&mut self, engine: &mut SherpaEngine, pcm: &mut [f32]) -> Option<Heard> {
        self.level.apply(pcm);
        if self.elapsed == 0 {
            self.history.extend(pcm.iter().copied());
            self.history.drain(..self.history.len().saturating_sub(HISTORY));
            self.offset_only = engine.accept_wake(pcm)?;
            self.audio.clear();
            self.confirmed_wake = false;
            self.check = false;
            self.alternate = None;
            engine.reset_command();
            self.elapsed = 1;
            engine.accept_command(self.history.make_contiguous());
            for c in self.history.make_contiguous().chunks(640) {
                engine.accept_hints(c, &mut self.hints);
            }
            self.audio.extend(self.history.drain(..));
            return None;
        }

        self.audio.extend_from_slice(pcm);
        engine.accept_hints(pcm, &mut self.hints);
        self.elapsed += pcm.len();
        if self.elapsed >= LIMIT {
            // Don't act on a sentence cut off in the middle.
            let announced = self.announced;
            self.reset(engine);
            return announced.then_some(Heard::Repeat);
        }
        let Some(text) = engine.accept_command(pcm) else {
            let current = engine.take_asr_text();
            if current == self.partial {
                self.stable += pcm.len();
            } else {
                self.partial = current;
                self.stable = 0;
            }
            if !self.announced && after_keyword(&commands::normalise(&self.partial)).is_some() {
                self.announced = true;
                return Some(Heard::Listening);
            }
            return None;
        };
        // This streaming model doesn't report a calibrated confidence. Require
        // agreement with a stable partial before doing anything irreversible.
        let stable = text == self.partial && self.stable >= RATE / 5;
        let norm = commands::normalise(&text);
        let request = if self.verified { Some(norm.as_str()) } else { after_keyword(&norm) };
        if stable && request == Some("") && !self.verified {
            // A deliberate pause after "Hey Eva" is fine. Allow one more turn.
            self.verified = true;
            self.audio.clear();
            self.partial.clear();
            self.stable = 0;
            return None;
        }
        if !self.announced {
            self.reset(engine);
            return None;
        }
        let outcome = match request {
            Some(words) if stable => resolve(words, &self.hints),
            _ => Heard::Repeat,
        };
        // The extra detector recovers missed wakes, but a short fragment
        // with no identifiable intent on that path is too weak for chat.
        let outcome = match outcome {
            Heard::Request(ref words)
                if self.offset_only
                    && words.split_whitespace().count() <= 2
                    && commands::parse(words).is_none()
                    && !matches!(words.as_str(), "confirm" | "yes confirm" | "cancel")
                    && !matches!(
                        words.split_whitespace().next(),
                        Some("who" | "what" | "why" | "when" | "how" | "where" | "explain" | "define" | "translate" | "weather" | "time")
                    ) =>
            {
                Heard::Repeat
            }
            other => other,
        };
        let audio = std::mem::take(&mut self.audio);
        let separate = self.verified;
        self.reset(engine);
        self.audio = audio;
        self.separate = separate;
        self.confirmed_wake = request.is_some();
        self.last = request.unwrap_or_default().to_owned();
        Some(outcome)
    }
}

// The general English recognizer sometimes splits an app name or hears
// a common word. Corrections still require explicit confirmation.
fn resolve(words: &str, hints: &[String]) -> Heard {
    let has = |name: &str| hints.iter().any(|h| h == name);
    let mut words = words.to_owned();
    if has("chrome") {
        for ending in ["groom", "grown", "crone", "crome"] {
            if let Some(prefix) = words.strip_suffix(ending) {
                if prefix.ends_with("open ") || prefix.ends_with("close ") || prefix == "close" {
                    words = format!("{} chrome", prefix.trim_end());
                }
                break;
            }
        }
    }
    if has("notepad") {
        for ending in ["north bed", "note bed", "no bed", "nor bed"] {
            if let Some(prefix) = words.strip_suffix(ending)
                && prefix.ends_with("open ")
            {
                words = format!("{prefix}notepad");
                break;
            }
        }
    }
    // A distorted imperative can propose a command, never authorize it.
    // The worker requires confirmation whenever the original parse differs.
    if commands::parse(&words).is_none() {
        if let Some((name, verb)) = words.rsplit_once(' ') {
            let action = match verb {
                "coldo" | "cordo" | "kholo" => Some("open"),
                "bangaro" | "bandgaro" | "bungaro" => Some("close"),
                _ => None,
            };
            if let Some(action) = action
                && !name.contains(' ')
            {
                return Heard::Request(format!("{action} {name}"));
            }
        }
        for (i, verb) in words.split_whitespace().take(5).enumerate() {
            if i > 0 && matches!(verb, "open" | "close") {
                let before = words.split_whitespace().take(i).collect::<Vec<_>>();
                if before.last() == Some(&"you")
                    && before.iter().all(|w| matches!(*w, "am" | "um" | "uh" | "gen" | "gin" | "can" | "you" | "and"))
                {
                    let rest = words.split_whitespace().skip(i).collect::<Vec<_>>().join(" ");
                    if commands::parse(&rest).is_some() {
                        return Heard::Request(rest);
                    }
                }
            }
        }
    }
    if !commands::clear_request(&words) {
        return Heard::Repeat;
    }
    if commands::parse(&words).is_none() && commands::unclear_action(&words) {
        return Heard::Repeat;
    }
    Heard::Request(words)
}

// These spellings are accepted only AFTER an acoustic Hey Eva hit. Requiring
// the wake at the beginning keeps earlier conversation out of a chat request.
pub(super) fn after_keyword(text: &str) -> Option<&str> {
    for phrase in ["hey eva", "he eva", "hey iva", "he iva"] {
        if text == phrase {
            return Some("");
        }
        if let Some(rest) = text.strip_prefix(phrase).and_then(|tail| tail.strip_prefix(' ')) {
            return Some(rest);
        }
    }
    None
}

#[test]
fn the_wake_must_be_complete_and_preceding_speech_never_leaves_the_device() {
    assert_eq!(after_keyword("hey eva open chrome"), Some("open chrome"));
    for no in ["hey ava", "the eva", "hey evan", "open chrome", "eva", "hey steve", "something private hey eva open chrome"] {
        assert_eq!(after_keyword(no), None);
    }
}

#[test]
fn acoustic_hints_cannot_authorize_an_action_on_their_own() {
    let hints = ["chrome".to_owned(), "band".to_owned()];
    assert_eq!(resolve("what is chrome", &hints), Heard::Request("what is chrome".into()));
    for incomplete in ["opened room", "these open calculator", "uh"] {
        assert_eq!(resolve(incomplete, &[]), Heard::Repeat);
    }
    for question in ["can i open chrome", "how do i close a window", "chrome vs edge", "translate open into hindi"] {
        assert_eq!(resolve(question, &[]), Heard::Request(question.into()));
    }
    assert_eq!(resolve("chrome bangaro", &hints), Heard::Request("close chrome".into()));
    assert_ne!(resolve("do not close grown", &hints), Heard::Request("close chrome".into()));
    assert_eq!(resolve("open groom", &hints), Heard::Request("open chrome".into()));
}

#[cfg(test)]
mod replay {
    use super::*;
    use crate::voice::{
        commands::{Command, parse},
        sherpa::SherpaPaths,
    };

    fn load(name: &str) -> Vec<f32> {
        std::fs::read(format!(".tmp/{name}.pcm"))
            .expect("see docs/voice.md")
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0)
            .collect()
    }

    #[test]
    #[ignore = "offline replay with Windows catalog, no actions"]
    fn desktop_voice_trace() {
        use crate::voice::apps;
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        let catalog = apps::installed();
        let names: Vec<_> = catalog.iter().map(|a| a.name.clone()).collect();
        let hints: Vec<_> = catalog.iter().map(|a| a.hints.as_slice()).collect();
        let mut engine = SherpaEngine::try_load(&SherpaPaths {
            sherpa_dir: std::env::current_dir().unwrap().join("app/voice").display().to_string(),
            ..Default::default()
        })
        .unwrap();
        engine.ensure_asr().unwrap();
        for (i, clip) in load("speech").chunks_exact(4 * RATE).enumerate() {
            let mut input = vec![0.0; 3 * RATE];
            input.extend_from_slice(clip);
            input.resize(10 * RATE, 0.0);
            let mut listener = Listener::default();
            listener.reset(&mut engine);
            let mut wake = false;
            let mut stage = "idle";
            for pcm in input.chunks_mut(480) {
                match listener.feed(&mut engine, pcm) {
                    Some(Heard::Listening) => wake = true,
                    Some(Heard::Request(words)) => {
                        stage = if let Some(cmd) = parse(&words) {
                            assert_eq!(matches!(cmd, Command::Close(_)), matches!(i, 1 | 4 | 6));
                            let target = match cmd {
                                Command::Open(s) | Command::Close(s) => s,
                            };
                            if let Some((idx, uncertain)) = commands::select(&target, &names, &hints) {
                                let want = match i {
                                    0 | 1 | 5 | 6 => "chrome",
                                    2 | 4 => "calculator",
                                    3 => "notepad",
                                    _ => panic!("spurious command"),
                                };
                                assert!(commands::normalise(&names[idx]).contains(want));
                                if uncertain || parse(&listener.last) != parse(&words) { "confirm" } else { "matched" }
                            } else {
                                "no match"
                            }
                        } else {
                            "chat"
                        };
                        break;
                    }
                    Some(Heard::Repeat) => {
                        stage = "repeat";
                        break;
                    }
                    None => {}
                }
            }
            println!("clip={} wake={wake} stage={stage}", i + 1);
            if i >= 8 {
                assert!(!wake);
            } else if i == 7 {
                assert_eq!(stage, "chat");
            } else {
                assert!(matches!(stage, "matched" | "confirm"));
            }
        }
    }

    #[test]
    #[ignore = "requires the local models and synthetic PCM fixtures in docs/voice.md"]
    fn replay_eva() {
        let root = std::env::current_dir().unwrap().join("app/voice");
        let mut engine = SherpaEngine::try_load(&SherpaPaths { sherpa_dir: root.display().to_string(), ..Default::default() }).unwrap();
        engine.ensure_asr().unwrap();
        let speech = load("speech");
        let noise = load("noise");
        assert_eq!(speech.len(), 48 * RATE);
        assert_eq!(noise.len(), 16 * RATE);
        let mut background = noise.clone();
        let mut idle = Listener::default();
        assert!(background.chunks_mut(640).all(|frame| idle.feed(&mut engine, frame).is_none()));
        let expected = [
            "open chrome",
            "close chrome",
            "open calculator",
            "open notepad",
            "close calculator",
            "open chrome",
            "close chrome",
            "what is the capital of india",
        ];
        let rms = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len() as f32).sqrt();
        for (label, level, speed, noise_db) in [
            ("quiet", 1.0, 1.0, None),
            ("typing", 1.0, 1.0, Some(10.0)),
            ("equal_noise", 1.0, 1.0, Some(0.0)),
            ("no_pause", 1.0, 1.0, None),
            ("long_pause", 1.0, 1.0, None),
            ("soft", 0.1, 1.0, None),
            ("loud", 2.0, 1.0, None),
            ("fast", 1.0, 1.15, None),
            ("slow", 1.0, 0.85, None),
        ] {
            let mut proposed = 0;
            let (mut hits, mut false_hits, mut correct, mut questions, mut wrong, mut misrouted) = (0, 0, 0, 0, 0, 0);
            for (i, clip) in speech.chunks_exact(4 * RATE).enumerate() {
                // Linear resampling changes pitch as well as tempo.
                let mut input = (0..(clip.len() as f32 / speed) as usize)
                    .map(|n| {
                        let pos = n as f32 * speed;
                        let j = pos as usize;
                        let x = clip[j];
                        let y = clip.get(j + 1).copied().unwrap_or(x);
                        ((x + (y - x) * pos.fract()) * level).clamp(-1.0, 1.0)
                    })
                    .collect::<Vec<_>>();
                // Silent intervals between the phrase and request in these fixtures, in tenths of a second.
                let gaps = [(16, 23), (15, 22), (12, 16), (12, 16), (12, 16), (15, 19), (14, 19), (12, 15)];
                if let Some(&(from, to)) = gaps.get(i) {
                    let gap = from * RATE / 10..to * RATE / 10;
                    match label {
                        "no_pause" => {
                            input.drain(gap);
                        }
                        "long_pause" => {
                            input.splice(gap, std::iter::repeat_n(0.0, 2 * RATE));
                        }
                        _ => {}
                    }
                }
                input.resize(9 * RATE, 0.0);
                if let Some(db) = noise_db {
                    let gain = rms(clip) / rms(&noise) / 10f32.powf(db / 20.0);
                    for (n, sample) in input.iter_mut().enumerate() {
                        *sample = (*sample + gain * noise[(n + i * RATE) % noise.len()]).clamp(-1.0, 1.0);
                    }
                }
                let mut listener = Listener::default();
                listener.reset(&mut engine);
                let mut woke = false;
                for chunk in input.chunks_mut(640) {
                    match listener.feed(&mut engine, chunk) {
                        Some(Heard::Listening) => woke = true,
                        Some(Heard::Request(words)) => {
                            let wanted = expected.get(i).copied().unwrap_or_default();
                            let got = parse(&words);
                            if let Some(command) = got {
                                let catalog = ["Google Chrome", "Calculator", "Notepad"].map(String::from);
                                let target = match &command {
                                    Command::Open(s) | Command::Close(s) => s,
                                };
                                if let Some((idx, uncertain)) = commands::select(target, &catalog, &[]) {
                                    let same_verb =
                                        matches!(command, Command::Close(_)) == matches!(parse(wanted), Some(Command::Close(_)));
                                    let expected_idx = match i {
                                        0 | 1 | 5 | 6 => 0,
                                        2 | 4 => 1,
                                        3 => 2,
                                        _ => usize::MAX,
                                    };
                                    if !same_verb || idx != expected_idx {
                                        wrong += 1;
                                    } else if uncertain || parse(&listener.last) != Some(command) {
                                        proposed += 1;
                                    } else {
                                        correct += 1;
                                    }
                                }
                            } else if i == 7 && words == wanted {
                                questions += 1;
                            } else {
                                println!("{label} unexpected chat in synthetic clip {}", i + 1);
                                misrouted += 1;
                            }
                            break;
                        }
                        Some(Heard::Repeat) => {
                            if i < expected.len() {
                                println!("{label} repeat in synthetic clip {}", i + 1);
                            }
                            break;
                        }
                        None => {}
                    }
                }
                if woke {
                    if i < expected.len() { hits += 1 } else { false_hits += 1 }
                }
            }
            println!(
                "{label} wakes={hits}/8 misses={} false={false_hits}/4 direct={correct}/7 proposed={proposed}/7 questions={questions}/1 wrong={wrong} unexpected_chat={misrouted}",
                8 - hits
            );
            assert_eq!(wrong, 0, "incorrect app action in {label}");
            assert_eq!(false_hits, 0, "unexpected wake in {label}");
            assert_eq!(misrouted, 0);
            if matches!(label, "quiet" | "typing") {
                assert!(hits > 0 && correct + proposed > 0);
            }
        }
    }
}
