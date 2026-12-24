//! Lists installed and running apps across Windows sources (AppsFolder,
//! Start Menu shortcuts, App Paths registry, Uninstall registrations, and
//! safe built-in Windows tools), decides what a voice command should do,
//! and opens or politely closes them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::{HSTRING, PCWSTR, PWSTR};

use crate::search::shell::app_list;
use crate::taskbar::icons::shell_name;
use crate::taskbar::pins::{entry_for_window, invoke_item, launch_app};
use crate::taskbar::tasks::{TaskWindow, window_key};
use crate::taskbar::winwatch::{activate, enum_tasks, process_of, request_close};
use crate::voice::commands::{Command, Match, best_match_with_hints, normalise};

/// Safe allowlist of built-in Windows apps used as fallback when discovery
/// doesn't expose them (e.g. `ms-settings:` URI).
const BUILTIN_APPS: &[(&str, &str)] = &[
    ("Settings", "ms-settings:"),
    ("Notepad", "notepad.exe"),
    ("Calculator", "calc.exe"),
    ("File Explorer", "explorer.exe"),
    ("Command Prompt", "cmd.exe"),
    ("PowerShell", "powershell.exe"),
    ("Task Manager", "taskmgr.exe"),
    ("Paint", "mspaint.exe"),
    ("Snipping Tool", "ms-screenclip:"),
    ("Control Panel", "control.exe"),
];

/// Critical Windows processes that voice control must never ask to close.
const PROTECTED_PROCESSES: &[&str] = &[
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "smss.exe",
    "svchost.exe",
    "dwm.exe",
    "sihost.exe",
    "fontdrvhost.exe",
    "system",
    "idle",
    "registry",
    "memory compression",
    "secure system",
];

/// Words in Start Menu shortcut names or Uninstall entries that indicate
/// uninstallers/documentation rather than launchable applications.
const SKIP_ENTRY_WORDS: &[&str] = &[
    "uninstall",
    "uninstaller",
    "readme",
    "release notes",
    "license",
    "help",
    "manual",
    "documentation",
    "website",
    "web site",
    "update",
    "redistributable",
    "runtime",
    "sdk",
];

/// How an installed app can be launched safely without arbitrary command lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchTarget {
    /// An item in `shell:AppsFolder` (Store/MSIX or registered desktop app).
    AppsFolder(String),
    /// A discovered `.exe` or `.lnk` file on disk.
    Path(PathBuf),
    /// A static entry from `BUILTIN_APPS`.
    Builtin(&'static str),
}

/// An app installed on this PC discovered from Windows' app sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    pub name: String,
    pub target: LaunchTarget,
    /// Optional alternate names (e.g. exe stem `chrome`, `WINWORD`).
    pub hints: Vec<String>,
}

/// A running app and the real top-level windows grouped under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub name: String,
    pub exe: String,
    pub hints: Vec<String>,
    pub windows: Vec<isize>,
}

/// What a parsed voice command should do given the installed and running app lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Focus(String),
    Launch(String),
    Close(String),
    Choose(Vec<String>),
    NotFound,
}

/// True when `hwnd` belongs to this Holmbar process.
fn is_own_window(hwnd: isize) -> bool {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(HWND(hwnd as *mut _), Some(&mut pid)) };
    pid == std::process::id()
}

/// True when `exe` names a critical Windows system process that must never be closed.
fn is_protected_process(exe: &str) -> bool {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or(exe).to_ascii_lowercase();
    PROTECTED_PROCESSES.iter().any(|p| *p == file)
}

/// Extracts the file stem of an executable path (e.g. `chrome` from `C:\...\chrome.exe`).
fn exe_stem(path: &str) -> Option<String> {
    let file = path.rsplit(['\\', '/']).next()?;
    let stem = file
        .strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .or_else(|| file.strip_suffix(".lnk"))
        .or_else(|| file.strip_suffix(".LNK"))
        .unwrap_or(file);
    let trimmed = stem.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// True when a discovered name looks like an uninstaller, docs link, or runtime helper.
fn should_skip_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SKIP_ENTRY_WORDS.iter().any(|w| lower.contains(w))
}

/// A human-readable name for a running window's app.
fn app_name_for(w: &TaskWindow) -> String {
    if let Some(name) = shell_name(&entry_for_window(w)) {
        return name;
    }
    if let Some(stem) = exe_stem(&w.exe) {
        return stem;
    }
    String::new()
}

/// Strips quotes and trailing icon indices (e.g. `",0"`) from a registry path string.
fn clean_exe_path(raw: &str) -> Option<PathBuf> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(quoted) = s.strip_prefix('"') {
        s = quoted.split('"').next().unwrap_or("");
    } else if let Some((before_comma, _)) = s.rsplit_once(',') {
        s = before_comma.trim();
    }
    // Trim any arguments after `.exe` when unquoted.
    let lower = s.to_ascii_lowercase();
    if let Some(idx) = lower.find(".exe") {
        s = &s[..idx + 4];
    }
    let path = PathBuf::from(s.trim());
    let is_exe = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let helper = ["unins", "uninstall", "setup", "update"].iter().any(|p| stem.starts_with(p));
    (is_exe && !helper && path.is_absolute() && path.is_file()).then_some(path)
}

/// Reads a `REG_SZ` / `REG_EXPAND_SZ` value from an open registry key.
fn read_reg_string(key: HKEY, value_name: Option<&str>) -> Option<String> {
    let name_w = value_name.map(HSTRING::from);
    let name_ptr = name_w.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr()));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let mut size = 0u32;
    let ok = unsafe { RegGetValueW(key, PCWSTR::null(), name_ptr, flags, None, None, Some(&mut size)) };
    if ok.is_err() || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let ok = unsafe {
        RegGetValueW(
            key,
            PCWSTR::null(),
            name_ptr,
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if ok.is_err() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Enumerates immediate subkey names under `root\subkey`.
fn enum_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let mut out = Vec::new();
    let subkey_w = HSTRING::from(subkey);
    let mut handle = HKEY::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), Some(0), KEY_READ, &mut handle) }.is_err() {
        return out;
    }
    let mut buf = [0u16; 256];
    for idx in 0u32.. {
        let mut len = buf.len() as u32;
        let res = unsafe {
            RegEnumKeyExW(handle, idx, Some(PWSTR(buf.as_mut_ptr())), &mut len, None, None, None, None)
        };
        if res.is_err() {
            break;
        }
        out.push(String::from_utf16_lossy(&buf[..len as usize]));
    }
    unsafe {
        let _ = RegCloseKey(handle);
    }
    out
}

/// Adds an entry if its normalised name hasn't already been registered by a higher-priority source.
fn push_unique(out: &mut Vec<AppEntry>, seen: &mut HashSet<String>, entry: AppEntry) {
    let norm = normalise(&entry.name);
    if norm.is_empty() || should_skip_name(&entry.name) {
        return;
    }
    if seen.insert(norm) {
        out.push(entry);
    }
}

/// Walks a Start Menu `Programs` directory (bounded depth) collecting `.lnk` shortcuts.
fn collect_shortcuts(dir: &Path, depth: usize, out: &mut Vec<AppEntry>, seen: &mut HashSet<String>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for item in entries.flatten() {
        let path = item.path();
        if path.is_dir() {
            collect_shortcuts(&path, depth - 1, out, seen);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            let name = stem.trim();
            if name.is_empty() || should_skip_name(name) {
                continue;
            }
            push_unique(
                out,
                seen,
                AppEntry {
                    name: name.to_string(),
                    target: LaunchTarget::Path(path),
                    hints: Vec::new(),
                },
            );
        }
    }
}

// App Paths may re-list an AppsFolder item by executable stem. Only
// collapse it if all three identities agree. Keep genuine collisions.
fn registered_alias(apps:&[AppEntry],stem:&str,exe:&Path)->bool{
    let key=normalise(stem);
    let product=crate::voice::commands::resolve_alias(&key);
    key!=product && exe.file_stem().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case(stem))
        && apps.iter().any(|app|normalise(&app.name)==product &&
            matches!(&app.target,LaunchTarget::AppsFolder(id) if id.eq_ignore_ascii_case(stem)))
}

#[test]
fn only_collapse_corresponding_app_path(){
    let apps=[AppEntry{name:"Google Chrome".into(),target:LaunchTarget::AppsFolder("Chrome".into()),hints:vec![]}];
    assert!(registered_alias(&apps,"chrome",Path::new("chrome.exe")));
    assert!(!registered_alias(&apps,"chrome",Path::new("other.exe")));
    assert!(!registered_alias(&apps,"code",Path::new("code.exe")));
}

/// Reads `App Paths` registry entries (`HKLM` and `HKCU`).
fn collect_app_paths(out: &mut Vec<AppEntry>, seen: &mut HashSet<String>) {
    const SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for name in enum_subkeys(root, SUBKEY) {
            let full = format!(r"{SUBKEY}\{name}");
            let full_w = HSTRING::from(&full);
            let mut handle = HKEY::default();
            if unsafe { RegOpenKeyExW(root, PCWSTR(full_w.as_ptr()), Some(0), KEY_READ, &mut handle) }.is_err() {
                continue;
            }
            let raw = read_reg_string(handle, None);
            unsafe {
                let _ = RegCloseKey(handle);
            }
            let Some(exe) = raw.as_deref().and_then(clean_exe_path) else { continue };
            let Some(stem) = name.strip_suffix(".exe").or_else(|| name.strip_suffix(".EXE")) else { continue };
            let stem = stem.trim();
            if stem.is_empty() || registered_alias(out,stem,&exe) {
                continue;
            }
            let mut hints = Vec::new();
            if let Some(exe_s) = exe.file_stem().and_then(|s| s.to_str())
                && !exe_s.eq_ignore_ascii_case(stem)
            {
                hints.push(exe_s.to_string());
            }
            push_unique(
                out,
                seen,
                AppEntry {
                    name: stem.to_string(),
                    target: LaunchTarget::Path(exe),
                    hints,
                },
            );
        }
    }
}

/// Reads installed application registrations from Windows' `Uninstall` registry keys
/// when they expose a valid `DisplayName` and executable `DisplayIcon`.
fn collect_uninstall_apps(out: &mut Vec<AppEntry>, seen: &mut HashSet<String>) {
    const KEYS: &[(HKEY, &str)] = &[
        (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    ];
    for &(root, subkey) in KEYS {
        for child in enum_subkeys(root, subkey) {
            let full = format!(r"{subkey}\{child}");
            let full_w = HSTRING::from(&full);
            let mut handle = HKEY::default();
            if unsafe { RegOpenKeyExW(root, PCWSTR(full_w.as_ptr()), Some(0), KEY_READ, &mut handle) }.is_err() {
                continue;
            }
            let display_name = read_reg_string(handle, Some("DisplayName"));
            let display_icon = read_reg_string(handle, Some("DisplayIcon"));
            unsafe {
                let _ = RegCloseKey(handle);
            }
            let Some(name) = display_name else { continue };
            if should_skip_name(&name) {
                continue;
            }
            let Some(exe) = display_icon.as_deref().and_then(clean_exe_path) else { continue };
            let hints = exe_stem(&exe.to_string_lossy()).into_iter().collect();
            push_unique(
                out,
                seen,
                AppEntry {
                    name,
                    target: LaunchTarget::Path(exe),
                    hints,
                },
            );
        }
    }
}

/// Lists installed apps from:
/// 1. Windows `shell:AppsFolder` (Microsoft Store / MSIX + registered desktop apps)
/// 2. Windows Start Menu shortcuts (`.lnk`, per-user and all-users)
/// 3. Windows `App Paths` registry entries
/// 4. Windows `Uninstall` application registrations
/// 5. Safe built-in Windows allowlist
///
/// Deduplicated by normalised name, keeping the highest-priority source.
/// Blocks on shell/registry/filesystem enumeration; call from a worker thread
/// with COM initialised, never from the UI thread.
pub fn installed() -> Vec<AppEntry> {
    let mut list: Vec<AppEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. shell:AppsFolder (MSIX / Store + registered desktop apps).
    for (name, id) in app_list() {
        let hints = exe_stem(&id).into_iter().collect();
        push_unique(
            &mut list,
            &mut seen,
            AppEntry {
                name,
                target: LaunchTarget::AppsFolder(id),
                hints,
            },
        );
    }

    // 2. Start Menu shortcuts (all users + current user).
    if let Ok(pd) = std::env::var("ProgramData") {
        collect_shortcuts(&Path::new(&pd).join(r"Microsoft\Windows\Start Menu\Programs"), 4, &mut list, &mut seen);
    }
    if let Ok(ad) = std::env::var("APPDATA") {
        collect_shortcuts(&Path::new(&ad).join(r"Microsoft\Windows\Start Menu\Programs"), 4, &mut list, &mut seen);
    }

    // 3. App Paths registry entries.
    collect_app_paths(&mut list, &mut seen);

    // 4. Uninstall registrations with valid exe paths.
    collect_uninstall_apps(&mut list, &mut seen);

    // 5. Built-in Windows allowlist fallback.
    for &(name, target) in BUILTIN_APPS {
        push_unique(
            &mut list,
            &mut seen,
            AppEntry {
                name: name.to_string(),
                target: LaunchTarget::Builtin(target),
                hints: Vec::new(),
            },
        );
    }

    crate::log::debug(&format!("voice apps: {} unique installed entries discovered", list.len()));
    list
}

/// Lists running apps with real top-level windows (visible, unowned, non-tool,
/// non-cloaked, titled), grouped the same way as the taskbar.
/// Excludes Windows' shell windows, critical system processes, and Holmbar's own windows.
/// Blocks on window and shell queries; call from a worker thread with COM
/// initialised, never from the UI thread.
pub fn running() -> Vec<RunningApp> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, RunningApp> = HashMap::new();

    for w in enum_tasks() {
        if w.title.trim().is_empty() || w.exe.is_empty() || is_own_window(w.hwnd) || is_protected_process(&w.exe) {
            continue;
        }
        let key = window_key(&w);
        match groups.get_mut(&key) {
            Some(app) => app.windows.push(w.hwnd),
            None => {
                let name = app_name_for(&w);
                let mut hints = Vec::new();
                if let Some(stem) = exe_stem(&w.exe)
                    && !stem.eq_ignore_ascii_case(&name)
                {
                    hints.push(stem);
                }
                order.push(key.clone());
                groups.insert(
                    key,
                    RunningApp {
                        name,
                        exe: w.exe.clone(),
                        hints,
                        windows: vec![w.hwnd],
                    },
                );
            }
        }
    }

    order.into_iter().filter_map(|k| groups.remove(&k)).collect()
}

/// Decides what to do for `cmd` against the given installed and running app names.
pub fn decide(cmd: &Command, installed: &[String], running: &[String]) -> Outcome {
    let empty_i: Vec<&[String]> = vec![&[]; installed.len()];
    let empty_r: Vec<&[String]> = vec![&[]; running.len()];
    decide_with_hints(cmd, installed, &empty_i, running, &empty_r)
}

/// Same as `decide`, also matching optional alternate names (such as exe stems).
pub fn decide_with_hints(
    cmd: &Command,
    installed: &[String],
    installed_hints: &[&[String]],
    running: &[String],
    running_hints: &[&[String]],
) -> Outcome {
    match cmd {
        Command::Open(query) => match best_match_with_hints(query, running, running_hints) {
            Match::Found(i) => Outcome::Focus(running[i].clone()),
            Match::Ambiguous(indices) => {
                Outcome::Choose(indices.into_iter().map(|i| running[i].clone()).collect())
            }
            Match::NotFound => match best_match_with_hints(query, installed, installed_hints) {
                Match::Found(i) => Outcome::Launch(installed[i].clone()),
                Match::Ambiguous(indices) => {
                    Outcome::Choose(indices.into_iter().map(|i| installed[i].clone()).collect())
                }
                Match::NotFound => Outcome::NotFound,
            },
        },
        Command::Close(query) => match best_match_with_hints(query, running, running_hints) {
            Match::Found(i) => Outcome::Close(running[i].clone()),
            Match::Ambiguous(indices) => {
                Outcome::Choose(indices.into_iter().map(|i| running[i].clone()).collect())
            }
            Match::NotFound => Outcome::NotFound,
        },
    }
}

/// Launches an installed app safely using its discovered `LaunchTarget`.
/// Never parses spoken text as a shell command line.
/// Blocks on `ShellExecuteExW`; call from a worker thread, never from the UI thread.
pub fn launch(app: &AppEntry) -> bool {
    match &app.target {
        LaunchTarget::AppsFolder(id) => launch_app(id),
        LaunchTarget::Path(path) => {
            if !path.is_file() {
                return false;
            }
            invoke_item(&path.to_string_lossy())
        }
        LaunchTarget::Builtin(target) => {
            // Only targets from our own static BUILTIN_APPS allowlist are accepted.
            if BUILTIN_APPS.iter().any(|(_, t)| t == target) {
                // Bare file names and protocol URIs are not shell item paths.
                let path = match *target {
                    "ms-settings:" | "ms-screenclip:" => target.to_string(),
                    "explorer.exe" => {
                        let Some(dir) = std::env::var_os("SystemRoot") else { return false };
                        PathBuf::from(dir).join("explorer.exe").to_string_lossy().into_owned()
                    }
                    exe => {
                        let name = if exe == "powershell.exe" { r"WindowsPowerShell\v1.0\powershell.exe" } else { exe };
                        let Some(path) = crate::controls::system::system32(name) else { return false };
                        path
                    }
                };
                use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
                unsafe { ShellExecuteW(None, windows::core::w!("open"), &HSTRING::from(path), None, None, SW_SHOWNORMAL).0 as isize > 32 }
            } else {
                false
            }
        }
    }
}

/// Brings a running app's first window to the front, restoring it if minimised.
/// Blocks on window activation calls; call from a worker thread, never from the UI thread.
pub fn focus(app: &RunningApp) {
    if let Some(&hwnd) = app.windows.first() {
        if !is_own_window(hwnd) {
            activate(hwnd);
        }
    }
}

/// Politely asks each window of `app` to close by posting `WM_CLOSE` per window handle.
/// Never closes by process id (Store apps share `ApplicationFrameHost.exe`), never
/// terminates forcefully, never closes critical Windows processes, and never closes
/// Holmbar's own windows. Returns the number of windows asked to close.
pub fn close_app(app: &RunningApp) -> usize {
    if app.exe.is_empty() || is_protected_process(&app.exe) {
        return 0;
    }
    let mut asked = 0;
    for &hwnd in &app.windows {
        // The original window could have closed and its handle been reused.
        if hwnd != 0 && !is_own_window(hwnd)
            && process_of(HWND(hwnd as *mut _)).1.eq_ignore_ascii_case(&app.exe)
            && request_close(hwnd).is_ok()
        {
            asked += 1;
        }
    }
    asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "launches a disposable window built by scripts/test-voice-window.ps1"]
    fn live_voice_window() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap(); }
        let dir = std::env::current_dir().unwrap().join(".tmp");
        let path = dir.join("EvaTestWindow.exe");
        let marker = dir.join("EvaTestWindow.closed");
        assert!(!marker.exists());
        let app = AppEntry { name: "EvaTestWindow".into(), target: LaunchTarget::Path(path.clone()), hints: vec![] };
        assert!(launch(&app));
        let wait = || std::thread::sleep(std::time::Duration::from_millis(50));
        for _ in 0..120 {
            let found = unsafe { FindWindowW(None, windows::core::w!("HolmBar test 564CB226")) };
            if let Ok(hwnd) = found {
                let running = RunningApp {
                    name: app.name, exe: path.display().to_string(), hints: vec![], windows: vec![hwnd.0 as isize],
                };
                assert_eq!(close_app(&running), 1);
                break;
            }
            wait();
        }
        for _ in 0..100 {
            if marker.exists() { return; }
            wait();
        }
        panic!("The test window did not acknowledge the close request");
    }

    #[test]
    fn app_commands_prefer_running_apps_and_never_launch_on_close() {
        let apps = ["Google Chrome".to_string()];
        let open = Command::Open("chrome".into());
        let close = Command::Close("chrome".into());
        assert_eq!(decide(&open, &apps, &[]), Outcome::Launch(apps[0].clone()));
        assert_eq!(decide(&open, &apps, &apps), Outcome::Focus(apps[0].clone()));
        assert_eq!(decide(&close, &apps, &apps), Outcome::Close(apps[0].clone()));
        assert_eq!(decide(&close, &apps, &[]), Outcome::NotFound);
        assert_eq!(decide(&Command::Close("chr".into()), &apps, &apps), Outcome::NotFound);
        assert!(is_protected_process(r"C:\Windows\System32\LSASS.exe"));
    }
}
