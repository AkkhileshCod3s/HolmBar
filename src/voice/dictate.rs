//! Hotkey dictation is isolated from the command and chat routers. Neither
//! the transcript nor audio is written to the clipboard or the diagnostic log.
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

#[derive(Clone, Copy, PartialEq, Debug)]
struct Target {
    foreground: isize,
    focus: isize,
    pid: u32,
}
fn target() -> Option<Target> {
    unsafe {
        let window = GetForegroundWindow();
        if window.0.is_null() {
            return None;
        }
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(window, Some(&mut pid));
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        GetGUIThreadInfo(thread, &mut info).ok()?;
        let focus = info.hwndFocus;
        if focus.0.is_null() || info.hwndActive != window {
            return None;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(focus, &mut class);
        if String::from_utf16_lossy(&class[..n as usize]).to_lowercase().contains("edit") && GetWindowLongW(focus, GWL_STYLE) & 0x20 != 0 {
            return None;
        }
        Some(Target { foreground: window.0 as isize, focus: focus.0 as isize, pid })
    }
}

pub struct Recording {
    target: Target,
    key: u16,
    hold: bool,
    pub pcm: Vec<f32>,
    pub finish: bool,
}
impl Recording {
    pub fn new(key: u16, hold: bool) -> Option<Self> {
        Some(Self { target: target()?, key, hold, pcm: Vec::new(), finish: false })
    }
    pub fn ready(&self) -> bool {
        self.finished_with_key(unsafe { GetAsyncKeyState(self.key as i32) } < 0)
    }
    fn finished_with_key(&self, down: bool) -> bool {
        self.finish || self.pcm.len() >= 16000 * 17 || (self.hold && !down)
    }
    pub fn current(&self) -> bool {
        target() == Some(self.target)
    }
    pub fn insert(&self, text: &str, alive: &AtomicBool) -> bool {
        let keys = [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN];
        for _ in 0..40 {
            if keys.iter().all(|k| unsafe { GetAsyncKeyState(k.0 as i32) } >= 0) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        if keys.iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0) {
            return false;
        }
        let inputs = unicode(text);
        if inputs.is_empty() || !alive.load(Ordering::Acquire) || !self.current() {
            return false;
        }
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) == inputs.len() as u32 }
    }
}
fn unicode(text: &str) -> Vec<INPUT> {
    text.chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| {
            let mut pair = [0; 2];
            let len = c.encode_utf16(&mut pair).len();
            pair.into_iter().take(len)
        })
        .flat_map(|unit| {
            [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP]
                .map(|flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: unit, dwFlags: flags, ..Default::default() } } })
        })
        .collect()
}
#[test]
fn text_is_unicode_without_control_actions() {
    assert_eq!(unicode("Hello हिन्दी").len(), "Hello हिन्दी".encode_utf16().count() * 2);
    assert!(unicode("\r\n\t").is_empty());
}

#[test]
fn hold_and_toggle_stop_at_the_right_time() {
    let mut r = Recording { target: Target { foreground: 0, focus: 0, pid: 0 }, key: 0, hold: true, pcm: vec![], finish: false };
    assert!(!r.finished_with_key(true));
    assert!(r.finished_with_key(false));
    r.hold = false;
    assert!(!r.finished_with_key(false));
    r.finish = true;
    assert!(r.finished_with_key(true));
    r.finish = false;
    r.pcm.resize(16000 * 17, 0.);
    assert!(r.finished_with_key(true));
}
