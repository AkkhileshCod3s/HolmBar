//! One resumable transfer at a time. A partial file is never a selectable model.
use super::catalog::*;
use std::{
    fs,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
use windows::Win32::{Security::Cryptography::*, Storage::FileSystem::GetDiskFreeSpaceExW, System::SystemInformation::GetSystemDirectoryW};
use windows::core::HSTRING;
pub const WORKER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/voice-worker.bin"));
type Outcome<T> = Result<T, &'static str>;
const IO: &str = "Cannot write voice files. Check space and permissions.";
const NETWORK: &str = "Connection interrupted. Check your network and retry.";
const STOP: &str = "Paused";
const RESERVE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Default)]
pub struct State {
    pub id: Option<usize>,
    pub bytes: u64,
    pub total: u64,
    pub message: &'static str,
    pub busy: bool,
}
static STATE: Mutex<State> = Mutex::new(State { id: None, bytes: 0, total: 0, message: "", busy: false });
static ACTION: AtomicU8 = AtomicU8::new(0);
pub fn state() -> State {
    *STATE.lock().unwrap()
}
pub fn root() -> PathBuf {
    crate::config::data_dir().join("eva-v1")
}
const DLL: &[&str] = &["onnxruntime.dll", "sherpa-onnx-c-api.dll"];
const KWS: &[&str] = &[
    "tokens.txt",
    "encoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx",
    "decoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx",
    "joiner-epoch-12-avg-2-chunk-16-left-64.int8.onnx",
];
const PARA: &[&str] = &["tokens.txt", "encoder.int8.onnx", "encoder.int8.weights", "decoder.int8.onnx", "joiner.int8.onnx"];
fn members(a: &Asset) -> Option<(&'static str, &'static str, &'static [&'static str])> {
    match a.path {
        "runtime.tar.bz2" => Some(("", "sherpa-onnx-v2.0.4-win-x64-shared-MT-Release-lib/lib", DLL)),
        "wake.tar.bz2" => Some(("kws", "sherpa-onnx-kws-zipformer-gigaspeech-3.3M-2024-01-01", KWS)),
        "parakeet.tar.bz2" => Some(("whisper/parakeet", "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8", PARA)),
        _ => None,
    }
}
fn files(dir: &Path, a: &Asset) -> Vec<PathBuf> {
    if let Some((dest, _, names)) = members(a) { names.iter().map(|name| dir.join(dest).join(name)).collect() } else { vec![dir.join(a.path)] }
}
fn complete(dir: &Path, a: &Asset) -> bool {
    files(dir, a).iter().all(|f| f.is_file()) && dir.join(a.sha).is_file()
}
fn bundle(i: usize) -> impl Iterator<Item = &'static Asset> {
    FILES[..COMMON].iter().chain(std::iter::once(&FILES[COMMON + i]))
}
pub fn installed(i: usize) -> bool {
    let dir = root();
    i < MODELS.len() && bundle(i).all(|a| complete(&dir, a))
}
pub fn delete(i: usize) -> Outcome<()> {
    if i >= MODELS.len() || state().busy {
        return Err("Wait for the transfer to finish.");
    }
    remove_model(&root(), i)
}
fn remove_model(dir: &Path, i: usize) -> Outcome<()> {
    let asset = &FILES[COMMON + i];
    for path in files(dir, asset).into_iter().chain([dir.join(asset.sha), partial(dir, asset)]) {
        if path.exists() {
            fs::remove_file(path).map_err(|_| "Model in use. Disable voice and try again.")?;
        }
    }
    Ok(())
}
fn partial(dir: &Path, a: &Asset) -> PathBuf {
    dir.join(format!("{}.part", a.sha))
}
fn length(p: &Path) -> u64 {
    fs::metadata(p).map_or(0, |m| m.len())
}
fn system(name: &str) -> Outcome<Command> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("Windows system directory unavailable.");
    }
    let mut c = Command::new(PathBuf::from(String::from_utf16_lossy(&buf[..n])).join(name));
    c.creation_flags(0x08000000).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(c)
}
fn sha256(file: &Path) -> Outcome<String> {
    let mut input = fs::File::open(file).map_err(|_| IO)?;
    let mut h = BCRYPT_HASH_HANDLE::default();
    unsafe {
        BCryptCreateHash(BCRYPT_ALG_HANDLE(BCRYPT_SHA256_ALG_HANDLE.0), &mut h, None, None, 0).ok().map_err(|_| IO)?;
    }
    let result = (|| {
        let mut buf = vec![0u8; 1024 * 256];
        loop {
            let n = input.read(&mut buf).map_err(|_| IO)?;
            if n == 0 {
                break;
            }
            unsafe {
                BCryptHashData(h, &buf[..n], 0).ok().map_err(|_| IO)?;
            }
        }
        let mut digest = [0u8; 32];
        unsafe {
            BCryptFinishHash(h, &mut digest, 0).ok().map_err(|_| IO)?;
        }
        Ok(digest.iter().map(|v| format!("{v:02x}")).collect())
    })();
    unsafe {
        let _ = BCryptDestroyHash(h);
    }
    result
}
fn verify(p: &Path, a: &Asset) -> Outcome<()> {
    if length(p) != a.bytes || sha256(p)? != a.sha {
        let _ = fs::remove_file(p);
        return Err("Checksum mismatch. File discarded. Retry.");
    }
    Ok(())
}

fn install(dir: &Path, a: &Asset, action: &AtomicU8) -> Outcome<()> {
    let part = partial(dir, a);
    verify(&part, a)?;
    if action.load(Ordering::Acquire) != 0 {
        return Err(STOP);
    }
    if let Some((dest, prefix, names)) = members(a) {
        let stage = dir.join(format!("{}.stage", a.sha));
        fs::create_dir_all(&stage).map_err(|_| IO)?;
        let mut tar = system("tar.exe")?;
        tar.arg("-xf").arg(&part).arg("-C").arg(&stage).arg("--strip-components").arg(prefix.split('/').count().to_string());
        for name in names {
            tar.arg(format!("{prefix}/{name}"));
        }
        let mut child = tar.spawn().map_err(|_| "Windows tar.exe is unavailable.")?;
        loop {
            if action.load(Ordering::Acquire) != 0 {
                let _ = child.kill();
                let _ = child.wait();
                for name in names {
                    let _ = fs::remove_file(stage.join(name));
                }
                let _ = fs::remove_dir(&stage);
                return Err(STOP);
            }
            if let Some(exit) = child.try_wait().map_err(|_| IO)? {
                if !exit.success() {
                    return Err("Cannot unpack this model. Check Windows tar.exe and disk space.");
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
        }
        fs::create_dir_all(dir.join(dest)).map_err(|_| IO)?;
        for name in names {
            fs::rename(stage.join(name), dir.join(dest).join(name)).map_err(|_| IO)?;
        }
        let _ = fs::remove_dir(stage);
        let _ = fs::remove_file(part);
    } else {
        let out = dir.join(a.path);
        fs::create_dir_all(out.parent().unwrap()).map_err(|_| IO)?;
        fs::rename(part, out).map_err(|_| IO)?;
    }
    fs::write(dir.join(a.sha), []).map_err(|_| IO)
}
fn extra(a: &Asset) -> u64 {
    match a.path {
        "runtime.tar.bz2" => 25_000_000,
        "wake.tar.bz2" => 6_000_000,
        "parakeet.tar.bz2" => 675_000_000,
        _ => 0,
    }
}
fn needed(dir: &Path, i: usize) -> u64 {
    RESERVE + bundle(i).filter(|a| !complete(dir, a)).map(|a| a.bytes.saturating_sub(length(&partial(dir, a))) + extra(a)).sum::<u64>()
}
fn check_space(free: u64, need: u64) -> Outcome<()> {
    if free < need { Err("Not enough free disk space. Free space and retry.") } else { Ok(()) }
}
fn fetch(dir: &Path, a: &Asset, base: u64, action: &AtomicU8) -> Outcome<()> {
    let part = partial(dir, a);
    if length(&part) > a.bytes {
        fs::remove_file(&part).map_err(|_| IO)?;
    }
    for pass in 0..2 {
        if length(&part) == a.bytes {
            break;
        }
        if action.load(Ordering::Acquire) != 0 {
            return Err(STOP);
        }
        let mut cmd = system("curl.exe")?;
        cmd.args([
            "-q",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--fail",
            "--silent",
            "--location",
            "--connect-timeout",
            "12",
            "--speed-limit",
            "256",
            "--speed-time",
            "30",
            "--max-filesize",
            &a.bytes.to_string(),
            "--output",
        ])
        .arg(&part);
        let resume = length(&part) > 0;
        if resume {
            cmd.args(["--continue-at", "-"]);
        }
        let mut child = cmd.arg(a.url).spawn().map_err(|_| "Windows curl.exe is unavailable.")?;
        let code = loop {
            if action.load(Ordering::Acquire) != 0 {
                let _ = child.kill();
                let _ = child.wait();
                return Err(STOP);
            }
            STATE.lock().unwrap().bytes = base + length(&part);
            if let Some(status) = child.try_wait().map_err(|_| NETWORK)? {
                break status.code();
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if code == Some(0) {
            break;
        }
        if resume && pass == 0 && matches!(code, Some(33 | 36)) {
            fs::remove_file(&part).map_err(|_| IO)?;
        } else {
            return Err(NETWORK);
        }
    }
    if length(&part) != a.bytes {
        return Err(NETWORK);
    }
    Ok(())
}
fn transfer(dir: &Path, i: usize, action: &AtomicU8) -> Outcome<()> {
    fs::create_dir_all(dir).map_err(|_| IO)?;
    fs::write(dir.join("NOTICE.txt"), include_bytes!("../../res/voice-notices.txt")).map_err(|_| IO)?;
    let mut free = 0;
    unsafe {
        GetDiskFreeSpaceExW(&HSTRING::from(dir.as_os_str()), Some(&mut free), None, None).map_err(|_| IO)?;
    }
    check_space(free, needed(dir, i))?;
    let files: Vec<_> = bundle(i).filter(|a| !complete(dir, a)).collect();
    STATE.lock().unwrap().total = files.iter().map(|a| a.bytes).sum();
    let mut base = 0;
    for a in files {
        STATE.lock().unwrap().message = "Downloading";
        fetch(dir, a, base, action)?;
        STATE.lock().unwrap().message = "Verifying and installing";
        if action.load(Ordering::Acquire) != 0 {
            return Err(STOP);
        }
        install(dir, a, action)?;
        base += a.bytes;
    }
    Ok(())
}
pub fn start(i: usize, enable: Option<&'static str>) {
    static PENDING: Mutex<Option<(usize, &'static str)>> = Mutex::new(None);
    let mut state = STATE.lock().unwrap();
    if state.busy || i >= MODELS.len() {
        return;
    }
    if WORKER.is_empty() {
        *state = State { message: "Decoder missing. Install the complete HolmBar build.", ..Default::default() };
        return;
    }
    let mut pending = PENDING.lock().unwrap();
    if let Some(key) = enable {
        *pending = Some((i, key));
    }
    let activate = pending.filter(|(id, _)| *id == i && state.message != "Cancelled").map(|(_, key)| key).or(enable);
    drop(pending);
    *state = State { id: Some(i), busy: true, message: "Checking disk space", ..Default::default() };
    ACTION.store(0, Ordering::Release);
    drop(state);
    crate::net::spawn("voice download", move || {
        let dir = root();
        let result = transfer(&dir, i, &ACTION).and_then(|_| {
            if ACTION.load(Ordering::Acquire) == 2 {
                return Err(STOP);
            }
            if let Some(key) = activate {
                use crate::settings::edit::{save_keys, toml_string};
                save_keys("voice", &[("model", &toml_string(IDS[i])), (key, "true")]).map_err(|_| "Installed. Could not save settings. Select Use.")?;
            }
            Ok(())
        });
        let mut state = STATE.lock().unwrap();
        state.busy = false;
        if result.is_ok() || ACTION.load(Ordering::Acquire) == 2 {
            *PENDING.lock().unwrap() = None;
        }
        state.message = match (result, ACTION.load(Ordering::Acquire)) {
            (Ok(()), _) if activate.is_some() => "Installed and enabled.",
            (Ok(()), _) => "Installed. Choose Use to enable.",
            (_, 2) => {
                discard(&dir, i);
                "Cancelled"
            }
            (Err(reason), _) => reason,
        };
    });
}
pub fn pause() {
    ACTION.store(1, Ordering::Release);
}
fn discard(dir: &Path, i: usize) {
    for a in bundle(i) {
        let _ = fs::remove_file(partial(dir, a));
    }
}
pub fn shutdown() {
    if !state().busy {
        return;
    }
    pause();
    // Allow the transfer thread to stop its child and keep the partial for next launch.
    for _ in 0..25 {
        if !state().busy {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
pub fn cancel() {
    let mut s = STATE.lock().unwrap();
    ACTION.store(2, Ordering::Release);
    if !s.busy
        && let Some(i) = s.id
    {
        discard(&root(), i);
        s.message = "Cancelled";
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disk_corruption_pause_and_safe_removal() {
        let dir = std::env::temp_dir().join(format!("eva-unittest-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(check_space(100, needed(&dir, 4)).is_err());
        let a = &FILES[COMMON];
        let path = partial(&dir, a);
        fs::write(&path, b"abc").unwrap();
        assert_eq!(sha256(&path).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(fetch(&dir, a, 0, &AtomicU8::new(1)), Err(STOP));
        assert_eq!(length(&path), 3);
        let offline = Asset { url: "https://127.0.0.1:1/unavailable", ..*a };
        assert_eq!(fetch(&dir, &offline, 0, &AtomicU8::new(0)), Err(NETWORK));
        assert_eq!(length(&path), 3);
        assert!(verify(&path, a).is_err());
        assert!(!path.exists());
        fs::create_dir_all(dir.join("whisper")).unwrap();
        fs::write(dir.join(a.path), b"model").unwrap();
        fs::write(dir.join("unrelated"), b"keep").unwrap();
        fs::write(&path, b"partial").unwrap();
        discard(&dir, 0);
        assert!(!path.exists() && dir.join(a.path).exists());
        remove_model(&dir, 0).unwrap();
        assert!(!dir.join(a.path).exists() && dir.join("unrelated").is_file());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    #[ignore = "downloads public runtime and Small into a temporary folder"]
    fn live_model_manager() {
        let dir = std::env::current_dir().unwrap().join(".tmp/studio-download-test");
        let action = std::sync::Arc::new(AtomicU8::new(0));
        let other = action.clone();
        let d = dir.clone();
        let task = std::thread::spawn(move || transfer(&d, 0, &other));
        for _ in 0..500 {
            if task.is_finished() || STATE.lock().unwrap().bytes > 256000 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        action.store(1, Ordering::Release);
        let first = task.join().unwrap();
        println!("first={first:?} bytes={}", state().bytes);
        action.store(0, Ordering::Release);
        transfer(&dir, 0, &action).unwrap();
        assert!(bundle(0).all(|a| complete(&dir, a)));
        assert!(!WORKER.is_empty());
        println!("shared runtime and Small verified");
    }

    #[test]
    #[ignore = "downloads all public models into the isolated test folder"]
    fn live_model_switch() {
        let dir = std::env::current_dir().unwrap().join(".tmp/studio-download-test");
        let speech = fs::read(".tmp/speech.pcm").unwrap();
        for (i, &model) in MODELS.iter().enumerate() {
            println!("Fetching {}", NAMES[i]);
            transfer(&dir, i, &AtomicU8::new(0)).unwrap();
            assert!(bundle(i).all(|a| complete(&dir, a)));
            let mut decoder = crate::voice::whisper::Decoder::start(&dir.join("whisper"), model).unwrap();
            let samples = || speech[..128000].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.).collect();
            for round in 0..2 {
                let start = std::time::Instant::now();
                let (text, _) = decoder.transcribe(samples()).unwrap();
                println!("{} round {round} took {} ms, matched={}", NAMES[i], start.elapsed().as_millis(), text.contains("chrome"));
                assert!(!text.is_empty());
            }
        }
    }

    #[test]
    #[ignore = "requires a disposable test exe in .tmp/eyes-sandbox and the verified local model cache"]
    fn auto_enable_after_verified_transfer() {
        let sandbox = std::env::current_dir().unwrap().join(".tmp/eyes-sandbox");
        assert_eq!(std::env::current_exe().unwrap().parent().unwrap().canonicalize().unwrap(), sandbox.canonicalize().unwrap());
        let dir = root();
        let cached = std::env::current_dir().unwrap().join(".tmp/studio-download-test");
        for asset in bundle(0) {
            for src in files(&cached, asset).into_iter().chain([cached.join(asset.sha)]) {
                let dst = dir.join(src.strip_prefix(&cached).unwrap());
                fs::create_dir_all(dst.parent().unwrap()).unwrap();
                if !dst.exists() {
                    fs::copy(&src, dst).unwrap();
                }
            }
        }
        for key in ["enabled", "dictation"] {
            let path = crate::config::config_path();
            let legacy = key == "dictation";
            fs::write(&path, if legacy { "[island]\npets=true\n[voice]\nenabled=false" } else { "" }).unwrap();
            let asset = &FILES[COMMON];
            fs::remove_file(dir.join(asset.sha)).unwrap();
            fs::rename(dir.join(asset.path), partial(&dir, asset)).unwrap();
            assert!(!installed(0));
            start(0, Some(key));
            for _ in 0..500 {
                if !state().busy {
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            assert!(installed(0));
            let c = crate::config::parse(&fs::read_to_string(path).unwrap()).unwrap();
            assert_eq!(c.voice.enabled, !legacy);
            assert_eq!(c.voice.dictation, legacy);
            assert_eq!(c.island.pets, legacy);
            assert_eq!(c.voice.model, "small");
        }
    }
}
