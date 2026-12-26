//! Bounded local inference over anonymous pipes. The helper has no HTTP
//! endpoint, never receives keys, and is torn down when voice is disabled.
use super::{
    commands,
    listener::{Heard, Listener, after_keyword},
};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::Duration;

pub const MEDIUM: &str = "ggml-medium-q5_0.bin";
pub const LARGE: &str = "ggml-large-v3-q5_0.bin";
pub const PARA: &str = "parakeet";
pub const SMALL: &str = "ggml-small-q5_1.bin";
pub const TURBO: &str = "ggml-large-v3-turbo-q5_0.bin";

pub struct Decoder {
    child: Child,
    input: SyncSender<(Vec<f32>, bool)>,
    pub alive: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    modern: bool,
    output: Receiver<String>,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Decoder {
    pub fn start(root: &Path, model: &str) -> Option<Self> {
        if !matches!(model, SMALL | TURBO | MEDIUM | LARGE | PARA) || !root.join(model).exists() {
            return None;
        }
        #[cfg(target_arch = "x86_64")]
        if !is_x86_feature_detected!("avx2") || !is_x86_feature_detected!("fma") || !is_x86_feature_detected!("f16c") {
            return None;
        }
        let modern = root.join("silero.bin").is_file();
        let binary = if modern && !super::downloads::WORKER.is_empty() {
            let file = root.join("eva-local.exe");
            if std::fs::read(&file).ok().as_deref() != Some(super::downloads::WORKER) {
                let tmp = root.join("eva-local.new");
                std::fs::write(&tmp, super::downloads::WORKER).ok()?;
                std::fs::rename(tmp, &file).ok()?;
            }
            file
        } else {
            root.join("eva-whisper.exe")
        };
        let mut child = Command::new(binary)
            .arg(model)
            .current_dir(root)
            .creation_flags(0x08000000)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut pipe = child.stdin.take()?;
        let mut reader = BufReader::new(child.stdout.take()?);
        let (input, requests) = mpsc::sync_channel::<(Vec<f32>, bool)>(1);
        let (responses, output) = mpsc::channel();
        let decoder = Self { child, input, output, alive: None, modern };
        std::thread::Builder::new()
            .name("eva-pipe".into())
            .spawn(move || -> std::io::Result<()> {
                let mut line = String::new();
                reader.read_line(&mut line)?;
                if line.trim() != "ready" {
                    return Ok(());
                }
                for (samples, dictation) in requests {
                    let data: Vec<_> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
                    pipe.write_all(&(samples.len() as u32 | ((dictation as u32) << 31)).to_le_bytes())?;
                    pipe.write_all(&data)?;
                    pipe.flush()?;
                    let mut reply = String::new();
                    if reader.read_line(&mut reply)? == 0 || responses.send(reply).is_err() {
                        break;
                    }
                }
                Ok(())
            })
            .ok()?;
        Some(decoder)
    }

    pub fn transcribe(&mut self, pcm: Vec<f32>) -> Option<(String, f32)> {
        self.decode(pcm, false).map(|(text, score)| (commands::normalise(&text), score))
    }

    pub fn decode(&mut self, pcm: Vec<f32>, dictation: bool) -> Option<(String, f32)> {
        self.input.try_send((pcm, dictation && self.modern)).ok()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(if dictation { 60 } else { 25 });
        loop {
            if self.alive.as_ref().is_some_and(|v| !v.load(std::sync::atomic::Ordering::Acquire)) || std::time::Instant::now() >= deadline {
                return None;
            }
            match self.output.recv_timeout(Duration::from_millis(60)) {
                Ok(reply) => {
                    let (score, text) = reply.split_once('\t')?;
                    return Some((text.trim().into(), score.parse().ok()?));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return None,
            }
        }
    }
}

// Find a clear pause after the local keyword in the two-second lookback.
// For continuous speech retain the overlap and require the prefix in text.
fn phrase_gap(pcm: &[f32]) -> Option<usize> {
    let mut active = 0;
    let mut quiet = 0;
    for (i, frame) in pcm.chunks_exact(160).take(245).enumerate() {
        let speech = frame.iter().any(|v| v.abs() > 0.03);
        if speech {
            active += 1;
            quiet = 0;
        } else {
            quiet += 1;
            if active >= 32 && quiet >= 16 && i >= 115 {
                return Some(i * 160);
            }
        }
    }
    None
}

pub fn refine(listener: &mut Listener, legacy: Heard, decoder: &mut Decoder) -> Option<Heard> {
    if !listener.confirmed_wake || listener.audio.is_empty() {
        return Some(legacy);
    }
    let mut audio = std::mem::take(&mut listener.audio);
    let cut = if listener.separate { 0 } else { phrase_gap(&audio).unwrap_or(0) };
    if cut > 0 {
        audio.drain(..cut);
    }
    let (text, score) = decoder.transcribe(audio)?;
    let Some(words) = (if listener.separate || cut > 0 { Some(text.as_str()) } else { after_keyword(&text) }) else {
        return Some(Heard::Repeat);
    };
    let old = std::mem::replace(&mut listener.last, words.to_owned());
    let (out, check) = route(words, score, &old, &legacy);
    listener.check = check;
    if let Heard::Request(s) = &legacy {
        listener.alternate = commands::parse(s);
    }
    Some(out)
}

fn route(words: &str, score: f32, old: &str, legacy: &Heard) -> (Heard, bool) {
    let repeat = (Heard::Repeat, false);
    if !score.is_finite() || score < 0.35 || words.is_empty() || old.is_empty() || words.len() > 1024 {
        return repeat;
    }
    if matches!(words, "confirm" | "cancel" | "yes confirm") {
        return if score >= 0.65 { (Heard::Request(words.into()), false) } else { repeat };
    }
    let previous = match legacy {
        Heard::Request(s) => commands::parse(s),
        _ => None,
    };
    // A clipped or misheard Hindi imperative can still be proposed if
    // both engines heard the very same app. Confirmation remains mandatory.
    if let Some(commands::Command::Open(name)) = &previous
        && let Some((noun, verb)) = words.rsplit_once(' ')
        && noun == name
        && matches!(verb, "called" | "cold" | "koldo" | "koldu" | "coldo" | "kholdo")
    {
        return (Heard::Request(format!("open {name}")), true);
    }
    let mut fixed = words.to_owned();
    for ending in [" koldu", " koldo", " kol do", " kholdo", " coldo", " kholo do"] {
        if let Some(name) = words.strip_suffix(ending) {
            fixed = format!("{name} khol do");
        }
    }
    if let Some(cmd) = commands::parse(&fixed) {
        // A missing secondary parse is not a veto. Resolve competing names
        // against the actual catalog before deciding whether they disagree.
        let check = fixed != words || score < 0.50 || (score < 0.65 && previous.as_ref() != Some(&cmd));
        if let Some(other) = previous
            && std::mem::discriminant(&other) != std::mem::discriminant(&cmd)
        {
            return repeat;
        }
        return (Heard::Request(fixed), check);
    }
    // A likely failed app request never falls through to a chat provider.
    let question = matches!(
        words.split_whitespace().next(),
        Some("what" | "why" | "where" | "when" | "how" | "which" | "who" | "tell" | "explain" | "describe" | "define" | "calculate" | "translate" | "write")
    );
    if previous.is_some()
        || (matches!(legacy, Heard::Repeat) && !question)
        || commands::parse(old).is_some()
        || commands::unclear_action(old)
        || commands::unclear_action(words)
        || !commands::clear_request(words)
        || score < 0.55
        || (words.split_whitespace().count() <= 2 && words != old)
    {
        return repeat;
    }
    (Heard::Request(words.into()), false)
}

#[test]
fn conflicting_app_actions_and_chat_leaks_are_rejected() {
    let old = Heard::Request("close chrome".into());
    assert_eq!(route("open chrome", 0.9, "", &Heard::Repeat).0, Heard::Repeat);
    assert_eq!(route("some unrelated sentence", 0.94, "ambiguous", &Heard::Repeat).0, Heard::Repeat);
    assert_eq!(route("open chrome", 0.99, "close chrome", &old).0, Heard::Repeat);
    assert_eq!(route("some unrelated sentence", 0.94, "close chrome", &old).0, Heard::Repeat);
    assert!(!route("open chrome", 0.94, "open", &Heard::Repeat).1);
    assert!(!route("close chrome", 0.58, "close chrome", &old).1);
    assert!(route("close chrome", 0.48, "close chrome", &old).1);
    assert!(route("close chrome", 0.58, "close", &Heard::Repeat).1);
    assert_eq!(route("chrome band karo", 0.9, "chrome band karo", &old).0, Heard::Request("chrome band karo".into()));
    assert_eq!(
        route("what is the capital of india", 0.95, "what is the capital of india", &Heard::Repeat).0,
        Heard::Request("what is the capital of india".into())
    );
}

#[test]
#[ignore = "needs downloaded Small and local synthetic speech fixture"]
fn local_dictation_and_silence() {
    let root = std::env::current_dir().unwrap().join(".tmp/studio-download-test/whisper");
    let mut d = Decoder::start(&root, SMALL).unwrap();
    let speech = std::fs::read(".tmp/speech.pcm").unwrap();
    let samples = speech[256000..384000].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).collect();
    let (text, score) = d.decode(samples, true).unwrap();
    assert!(text.to_lowercase().contains("calculator") && score >= 0.38);
    assert_eq!(d.decode(vec![0.; 32000], true), Some((String::new(), 0.)));
}
