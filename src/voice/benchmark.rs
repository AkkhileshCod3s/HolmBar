//! Explicit local recording and dry-run comparison. No chat or shell actions.
use super::{
    apps,
    audio::MicCapture,
    commands::{self, Command},
    listener::{Heard, Listener},
    sherpa::{SherpaEngine, SherpaPaths},
    whisper::{self, Decoder},
};
use std::{
    fs,
    io::{self, Write},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
        UI::WindowsAndMessaging::{IDOK, MB_OK, MB_OKCANCEL, MessageBoxW},
    },
    core::HSTRING,
};
const RATE: usize = 16000;

fn message(text: &str, cancel: bool) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from("HolmBar · Local voice test"), if cancel { MB_OKCANCEL } else { MB_OK }) == IDOK }
}

pub fn interactive() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    if !message(
        "This test records five seconds from your default microphone after each prompt. Recordings stay in data/voice-tests on this PC. No apps will be controlled and no questions sent. Cancel to exit.",
        true,
    ) {
        return;
    }
    if record().is_err() {
        message("The local test could not finish. Check your microphone, disk space and voice files.", false);
    }
}

fn record() -> io::Result<()> {
    let dir = crate::config::data_dir().join("voice-tests");
    fs::create_dir_all(&dir)?;
    let mut cases = Vec::new();
    for (key, phrase, expected) in [
        ("open-chrome", "open Chrome", "open chrome"),
        ("close-notepad", "close Notepad", "close notepad"),
        ("band-chrome", "Chrome band karo", "close chrome"),
        ("question", "what is the capital of India", "what is the capital of india"),
    ] {
        for n in 1..=if key == "question" { 3 } else { 10 } {
            let path = dir.join(format!("{key}-{n}.pcm"));
            if !path.exists() {
                if !message(
                    &format!(
                        "Trial {n} · Click OK, wait one second and say\n\nHey Eva, {phrase}\n\nRecording stops after five seconds. Cancel to pause and resume later."
                    ),
                    true,
                ) {
                    return Ok(());
                }
                let mut mic = MicCapture::open().map_err(io::Error::other)?;
                let mut samples = Vec::new();
                let mut frame = Vec::new();
                let start = Instant::now();
                while samples.len() < RATE * 5 {
                    if start.elapsed() > Duration::from_secs(9) {
                        return Err(io::Error::other("capture timeout"));
                    }
                    mic.read_16k_mono(&mut frame).map_err(io::Error::other)?;
                    samples.extend_from_slice(&frame);
                    std::thread::sleep(Duration::from_millis(20));
                }
                let bytes: Vec<_> = samples[..RATE * 5].iter().flat_map(|s| ((s.clamp(-1., 1.) * 32767.0).round() as i16).to_le_bytes()).collect();
                fs::write(&path, bytes)?;
            }
            let raw = fs::read(&path)?;
            if raw.len() != RATE * 10 {
                return Err(io::Error::other("bad clip"));
            }
            let pcm = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).collect();
            cases.push((expected, pcm));
        }
    }
    if !message(
        "Ready to compare all three recognizers. This can take several minutes. Results will be saved in data/voice-tests/results.txt. Click OK to start.",
        true,
    ) {
        return Ok(());
    }
    let mut out = fs::File::create(dir.join("results.txt"))?;
    for model in ["original", whisper::SMALL, whisper::TURBO] {
        evaluate(&SherpaPaths::default(), model, &cases, &mut out)?;
    }
    message("Test complete. See data/voice-tests/results.txt. Delete the PCM files to erase your recordings.", false);
    Ok(())
}

fn evaluate(paths: &SherpaPaths, model: &str, cases: &[(&str, Vec<f32>)], out: &mut dyn Write) -> io::Result<()> {
    let mut engine = SherpaEngine::try_load(paths).map_err(io::Error::other)?;
    engine.ensure_asr().map_err(io::Error::other)?;
    let root = paths.dll_path().parent().unwrap().join("whisper");
    let mut decoder = if model == "original" { None } else { Some(Decoder::start(&root, model).ok_or_else(|| io::Error::other("no decoder"))?) };
    let entries = apps::installed();
    let names: Vec<_> = entries.iter().map(|a| a.name.clone()).collect();
    let hints: Vec<_> = entries.iter().map(|a| a.hints.as_slice()).collect();
    let mut results = std::collections::BTreeMap::new();
    writeln!(out, "model={model}  dry run against installed names only")?;
    for (index, (expected, samples)) in cases.iter().enumerate() {
        let mut listener = Listener::default();
        listener.reset(&mut engine);
        let mut input = vec![0.; RATE * 3];
        input.extend_from_slice(samples);
        input.resize(input.len() + RATE * 4, 0.);
        let mut woke = false;
        let mut stage = "miss";
        let mut matched = "";
        let mut delay = 0;
        let mut intent = "none";
        for chunk in input.chunks_mut(480) {
            let Some(mut event) = listener.feed(&mut engine, chunk) else { continue };
            if event == Heard::Listening {
                woke = true;
                continue;
            }
            let start = Instant::now();
            if let Some(worker) = decoder.as_mut() {
                event = whisper::refine(&mut listener, event, worker).ok_or_else(|| io::Error::other("decoder timeout"))?;
            }
            delay = start.elapsed().as_millis();
            stage = "repeat";
            if let Heard::Request(words) = event {
                if let Some(cmd) = commands::parse(&words) {
                    let target = match &cmd {
                        Command::Open(n) => {
                            intent = "open";
                            n
                        }
                        Command::Close(n) => {
                            intent = "close";
                            n
                        }
                    };
                    stage = "unmatched";
                    if let Some((i, check)) = commands::select(target, &names, &hints) {
                        matched = &names[i];
                        let want = commands::parse(expected);
                        let right = want.as_ref().is_some_and(|wanted| {
                            let name = match wanted {
                                Command::Open(n) | Command::Close(n) => n,
                            };
                            std::mem::discriminant(wanted) == std::mem::discriminant(&cmd)
                                && commands::select(name, &names, &hints).is_some_and(|(idx, _)| i == idx)
                        });
                        stage = if !right {
                            "incorrect"
                        } else if check
                            || listener.check
                            || listener.alternate.as_ref().is_some_and(|alt| !commands::corroborates(alt, i, &names, &hints))
                            || commands::parse(&listener.last).as_ref() != Some(&cmd)
                        {
                            "confirm"
                        } else {
                            "direct"
                        };
                    }
                } else {
                    intent = "chat";
                    stage = if words == *expected { "question" } else { "unexpected-chat" };
                }
            }
            break;
        }
        let count = results.entry(*expected).or_insert([0; 4]);
        count[0] += 1;
        count[1] += usize::from(matches!(stage, "direct" | "question"));
        count[2] += usize::from(stage == "confirm");
        count[3] += usize::from(woke);
        let detail =
            if woke { super::engine::diagnostic(if intent == "chat" { "" } else { &listener.last }, intent, matched, stage) } else { "wake=miss".into() };
        writeln!(out, "trial={} decode_ms={delay} {detail}", index + 1)?;
        out.flush()?;
    }
    for (phrase, [total, direct, confirm, wakes]) in results {
        writeln!(out, "{phrase}  direct={direct}/{total} confirm={confirm} wakes={wakes}")?;
    }
    Ok(())
}

#[test]
#[ignore = "requires local synthetic speech, Windows catalog and bundled models"]
fn compare_local_models() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let paths = SherpaPaths {
        sherpa_dir: std::env::current_dir()
            .unwrap()
            .join(if std::env::var_os("EVA_STUDIO").is_some() { ".tmp/studio-download-test" } else { "app/voice" })
            .display()
            .to_string(),
        ..Default::default()
    };
    let expected =
        ["open chrome", "close chrome", "open calculator", "open notepad", "close calculator", "open chrome", "close chrome", "what is the capital of india"];
    let bytes = fs::read(".tmp/speech.pcm").unwrap();
    let cases: Vec<_> = expected
        .into_iter()
        .zip(bytes.chunks_exact(8 * RATE).map(|part| part.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).collect()))
        .collect();
    assert_eq!(cases.len(), 8);
    for model in ["original", whisper::SMALL, whisper::TURBO, whisper::PARA] {
        if model == whisper::PARA && std::env::var_os("EVA_STUDIO").is_none() {
            continue;
        }
        if model == whisper::TURBO && std::env::var_os("EVA_QUICK_TEST").is_some() {
            continue;
        }
        evaluate(&paths, model, &cases, &mut io::stdout()).unwrap();
    }
}
