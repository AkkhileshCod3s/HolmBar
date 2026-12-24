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
    level: Level,
    history: VecDeque<f32>,
    elapsed: usize,
    verified: bool,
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
            if engine.accept_wake(pcm).as_deref() != Some("eva") {
                return None;
            }
            engine.reset_command();
            self.elapsed = 1;
            engine.accept_command(self.history.make_contiguous());
            for c in self.history.make_contiguous().chunks(640) {
                engine.accept_hints(c, &mut self.hints);
            }
            self.history.clear();
            return None;
        }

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
        self.reset(engine);
        Some(outcome)
    }
}

// The general English recognizer sometimes splits an app name or hears
// a common word. Require independent acoustic support for any correction.
fn resolve(words: &str, hints: &[String]) -> Heard {
    let has = |name: &str| hints.iter().any(|h| h == name);
    let mut words = words.to_owned();
    // Short Hindi imperatives often come back as one English-sounding
    // token. Require a second detection of the verb and an exact app name.
    if let Some((name, verb)) = words.rsplit_once(' ') {
        let action = match verb {
            "coldo" if has("khol") => Some("open"),
            "bangaro" | "bungaro" if has("band") => Some("close"),
            _ => None,
        };
        if let Some(action) = action
            && !name.contains(' ')
            && has(name)
        {
            return Heard::Request(format!("{action} {name}"));
        }
    }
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
    if !commands::clear_request(&words) {
        return Heard::Repeat;
    }
    if commands::parse(&words).is_none() {
        let first = words.split_whitespace().next().unwrap_or_default();
        if !matches!(first, "what" | "where" | "when" | "why" | "how" | "who" | "is" | "does" | "explain")
            && (words.contains(" you open ")
                || words.contains(" you close ")
                || words.ends_with(" coldo")
                || words.ends_with(" bangaro")
                || words.ends_with(" bungaro"))
        {
            return Heard::Repeat;
        }
        if matches!(first, "chrome" | "calculator" | "notepad")
            && words.split_whitespace().count() <= 3
            && (words.split_whitespace().count() == 1
                || words.ends_with(" karo")
                || words.ends_with(" do")
                || words.ends_with(" cordo")
                || words.ends_with(" como"))
        {
            return Heard::Repeat;
        }
    }
    Heard::Request(words)
}

// These spellings are accepted only AFTER an acoustic Hey Eva hit. Requiring
// the wake at the beginning keeps earlier conversation out of a chat request.
fn after_keyword(text: &str) -> Option<&str> {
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
    assert_eq!(resolve("chrome bangaro", &[]), Heard::Repeat);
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
        for (label, level, speed, noisy) in [
            ("quiet", 1.0, 1.0, false),
            ("typing", 1.0, 1.0, true),
            ("soft", 0.1, 1.0, false),
            ("loud", 2.0, 1.0, false),
            ("fast", 1.0, 1.15, false),
            ("slow", 1.0, 0.85, false),
        ] {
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
                input.resize(7 * RATE, 0.0);
                if noisy {
                    let gain = rms(clip) / rms(&noise) / 10f32.powf(10.0 / 20.0);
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
                                use crate::voice::apps::{Outcome, decide};
                                let catalog = ["Google Chrome", "Calculator", "Notepad"].map(String::from);
                                let running = if matches!(command, Command::Close(_)) { &catalog[..] } else { &[] };
                                let outcome = decide(&command, &catalog, running);
                                if matches!(outcome, Outcome::Launch(_) | Outcome::Close(_)) {
                                    if Some(command) == parse(wanted) { correct += 1 } else { wrong += 1 }
                                }
                            } else if i == 7 && words == wanted {
                                questions += 1;
                            } else {
                                misrouted += 1;
                            }
                            break;
                        }
                        Some(Heard::Repeat) => break,
                        None => {}
                    }
                }
                if woke {
                    if i < expected.len() { hits += 1 } else { false_hits += 1 }
                }
            }
            assert_eq!(wrong, 0, "incorrect app action in {label}");
            assert_eq!(false_hits, 0, "unexpected wake in {label}");
            assert!(hits > 0 && correct > 0);
            println!(
                "{label} wakes={hits}/8 misses={} false={false_hits}/4 commands={correct}/7 questions={questions}/1 wrong={wrong} unexpected_chat={misrouted}",
                8 - hits
            );
        }
    }
}
