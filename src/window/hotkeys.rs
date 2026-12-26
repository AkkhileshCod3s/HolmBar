//! Keys that work in every app: "alt+space" in the settings, registered
//! with Windows for the island's window.

use std::fmt;

use serde::{Deserialize, Deserializer};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, UnregisterHotKey, VK_F1, VK_INSERT, VK_OEM_3, VK_SNAPSHOT,
    VK_SPACE,
};

/// What a key does; its number with Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Job {
    Search = 1,
    Screenshot = 2,
    Voice = 3,
    Dictate = 4,
}

pub const JOBS: [Job; 4] = [Job::Search, Job::Screenshot, Job::Voice, Job::Dictate];

impl Job {
    pub fn from_id(id: usize) -> Option<Job> {
        JOBS.into_iter().find(|j| *j as usize == id)
    }
}

/// A key with at least one of Ctrl, Alt, Shift and Win; or none at all.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Hotkey(Option<(u32, u16)>);

const MODS: [(&str, HOT_KEY_MODIFIERS); 4] = [("ctrl", MOD_CONTROL), ("alt", MOD_ALT), ("shift", MOD_SHIFT), ("win", MOD_WIN)];

fn key_code(name: &str) -> Option<u16> {
    match name {
        "space" => return Some(VK_SPACE.0),
        "printscreen" | "print screen" => return Some(VK_SNAPSHOT.0),
        "insert" => return Some(VK_INSERT.0),
        "`" => return Some(VK_OEM_3.0),
        _ => {}
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) {
        return (1..=24).contains(&n).then(|| VK_F1.0 + n - 1);
    }
    let one = name.as_bytes();
    (one.len() == 1 && one[0].is_ascii_alphanumeric()).then(|| u16::from(one[0].to_ascii_uppercase()))
}

fn key_name(vk: u16) -> String {
    match vk {
        k if k == VK_SPACE.0 => "Space".into(),
        k if k == VK_SNAPSHOT.0 => "Print Screen".into(),
        k if k == VK_INSERT.0 => "Insert".into(),
        k if k == VK_OEM_3.0 => "`".into(),
        k if (VK_F1.0..VK_F1.0 + 24).contains(&k) => format!("F{}", k - VK_F1.0 + 1),
        k => char::from(k as u8).to_string(),
    }
}

impl Hotkey {
    pub fn capture(vk: u16) -> Option<Self> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        if !(matches!(vk,0x30..=0x39|0x41..=0x5a|0x70..=0x87|0x20|0x2d|0x2c|0xc0)) {
            return None;
        }
        let pressed = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) < 0 };
        let mut mods = 0;
        for (key, m) in [(VK_CONTROL, MOD_CONTROL), (VK_MENU, MOD_ALT), (VK_SHIFT, MOD_SHIFT), (VK_LWIN, MOD_WIN), (VK_RWIN, MOD_WIN)] {
            if pressed(key) {
                mods |= m.0;
            }
        }
        let key = Self(Some((mods, vk)));
        Self::parse(&key.to_string())
    }
    pub fn available(self, hwnd: HWND) -> bool {
        let Some((mods, vk)) = self.0 else {
            return true;
        };
        unsafe {
            if RegisterHotKey(Some(hwnd), 101, HOT_KEY_MODIFIERS(mods), vk.into()).is_err() {
                return false;
            }
            let _ = UnregisterHotKey(Some(hwnd), 101);
        }
        true
    }
    pub fn trigger(self) -> Option<u16> {
        self.0.map(|(_, vk)| vk)
    }
    /// `"ctrl+shift+x"`, or `"off"`. A letter alone (or with Shift only)
    /// would be lost for typing, so it is refused.
    pub fn parse(s: &str) -> Option<Hotkey> {
        let s = s.trim().to_ascii_lowercase();
        if s == "off" {
            return Some(Hotkey(None));
        }
        let mut parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let vk = key_code(parts.pop()?)?;
        let mut mods = 0;
        for p in parts {
            mods |= MODS.iter().find(|(n, _)| *n == p)?.1.0;
        }
        (mods & !MOD_SHIFT.0 != 0).then_some(Hotkey(Some((mods, vk))))
    }

    /// As written in the settings file.
    pub fn is(&self, s: &str) -> bool {
        Hotkey::parse(s) == Some(*self)
    }
}

/// "Alt+Space", as people write it.
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some((mods, vk)) = self.0 else { return f.write_str("Off") };
        for (name, m) in MODS {
            if mods & m.0 != 0 {
                write!(f, "{}{}+", name[..1].to_uppercase(), &name[1..])?;
            }
        }
        f.write_str(&key_name(vk))
    }
}

impl<'de> Deserialize<'de> for Hotkey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        // A value nobody can press must not throw away the whole config.
        match Hotkey::parse(&s) {
            Some(k) => Ok(k),
            None => {
                crate::log::debug("invalid hotkey combination: left off");
                Ok(Hotkey::default())
            }
        }
    }
}

/// The keys registered now, one per job.
#[derive(Default)]
pub struct Hotkeys([Hotkey; JOBS.len()]);

impl Hotkeys {
    // Release changed chords first so a swap can't conflict with our own keys.
    pub fn sync(&mut self, hwnd: HWND, mut keys: [Hotkey; JOBS.len()]) -> Vec<Hotkey> {
        // A hand-edited conflict must never displace an existing shortcut.
        let mut refused = Vec::new();
        for i in 1..keys.len() {
            if keys[i].0.is_some() && keys[..i].contains(&keys[i]) {
                refused.push(keys[i]);
                keys[i] = Hotkey::default();
            }
        }
        for (job, key) in JOBS.into_iter().zip(keys) {
            if self.0[job as usize - 1] != key {
                self.set(hwnd, job, Hotkey::default());
            }
        }
        refused.extend(JOBS.into_iter().zip(keys).filter_map(|(job, key)| (!self.set(hwnd, job, key)).then_some(key)));
        refused
    }

    /// Registers `key` for `job` in place of its old one; false when
    /// another program has it.
    fn set(&mut self, hwnd: HWND, job: Job, key: Hotkey) -> bool {
        let slot = &mut self.0[job as usize - 1];
        if *slot == key {
            return true;
        }
        unsafe {
            if slot.0.is_some() {
                let _ = UnregisterHotKey(Some(hwnd), job as i32);
            }
            let ours = match key.0 {
                Some((mods, vk)) => RegisterHotKey(Some(hwnd), job as i32, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, u32::from(vk)).is_ok(),
                None => true,
            };
            // Refused: the next call tries again.
            *slot = if ours { key } else { Hotkey::default() };
            ours
        }
    }
}

/// Keys another program had, and how often they were asked for.
#[derive(Default)]
pub struct Refused(Vec<(Hotkey, u32)>);

impl Refused {
    /// The keys refused this time. Gives those to tell the user about: the
    /// second time only, as a copy of ours may just be closing.
    pub fn note(&mut self, now: &[Hotkey]) -> Vec<Hotkey> {
        let times = |k: &Hotkey| self.0.iter().find(|(o, _)| o == k).map_or(1, |(_, n)| n + 1);
        self.0 = now.iter().map(|k| (*k, times(k))).collect();
        self.0.iter().filter(|(_, n)| *n == 2).map(|(k, _)| *k).collect()
    }

    /// When to ask again (ms).
    pub fn wait(&self) -> Option<u32> {
        let least = self.0.iter().map(|(_, n)| *n).min()?;
        Some(if least == 1 { 3_000 } else { 30_000 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "temporarily registers four global chords on a hidden window"]
    fn live_shortcuts_register_swap_and_release() {
        use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
        let hwnd = crate::window::overlay::create().unwrap();
        let mut keys = Hotkeys::default();
        let mut chords = ["ctrl+alt+shift+f17", "ctrl+alt+shift+f18", "ctrl+alt+shift+f19", "ctrl+alt+shift+f20"].map(|s| Hotkey::parse(s).unwrap());
        assert!(keys.sync(hwnd, chords).is_empty());
        let mut clash = chords;
        clash[3] = chords[0];
        assert_eq!(keys.sync(hwnd, clash), vec![chords[0]]);
        assert_eq!(keys.0[3], Hotkey::default());
        chords.swap(0, 2);
        assert!(keys.sync(hwnd, chords).is_empty());
        assert!(keys.sync(hwnd, Default::default()).is_empty());
        unsafe { DestroyWindow(hwnd).unwrap() };
    }

    #[test]
    fn a_refused_key_is_asked_for_again_and_told_once() {
        let key = Hotkey::parse("alt+space").unwrap();
        let mut r = Refused::default();
        assert!(r.note(&[key]).is_empty() && r.wait() == Some(3_000));
        assert_eq!(r.note(&[key]), [key]);
        assert!(r.note(&[key]).is_empty() && r.wait() == Some(30_000));
        assert!(r.note(&[]).is_empty() && r.wait().is_none());
    }

    #[test]
    fn keys_are_read_as_people_write_them() {
        let shot = Hotkey::parse("ctrl+printscreen").unwrap();
        assert_eq!(Hotkey::parse(&shot.to_string()), Some(shot));
        assert_eq!(Hotkey::parse("alt+space").unwrap().to_string(), "Alt+Space");
        assert_eq!(Hotkey::parse(" Ctrl + Shift + x ").unwrap().to_string(), "Ctrl+Shift+X");
        assert_eq!(Hotkey::parse("ctrl+printscreen").unwrap().to_string(), "Ctrl+Print Screen");
        assert_eq!(Hotkey::parse("win+f12").unwrap().to_string(), "Win+F12");
        assert_eq!(Hotkey::parse("off").unwrap(), Hotkey::default());
    }

    #[test]
    fn keys_needed_for_typing_are_refused() {
        for s in ["a", "space", "shift+a", "ctrl+", "ctrl+nonsense", "foo+a", "", "alt+f25"] {
            assert_eq!(Hotkey::parse(s), None, "{s:?}");
        }
    }

    #[test]
    fn jobs_come_back_from_their_numbers() {
        for j in JOBS {
            assert_eq!(Job::from_id(j as usize), Some(j));
        }
        assert_eq!(Job::from_id(0), None);
    }

    #[test]
    fn the_voice_job_is_listed_and_its_keys_parse() {
        assert!(JOBS.contains(&Job::Voice));
        assert_eq!(Hotkey::parse("ctrl+alt+h").unwrap().to_string(), "Ctrl+Alt+H");
        assert_eq!(Hotkey::parse("ctrl+alt+f9").unwrap().to_string(), "Ctrl+Alt+F9");
    }

    #[test]
    fn a_hotkey_nobody_can_press_leaves_the_config_loading() {
        let v: crate::config::VoiceCfg = toml::from_str("enabled = true\nhotkey = \"not a key\"\n").unwrap();
        assert!(v.enabled);
        assert_eq!(v.hotkey, Hotkey::default());
        let ok: crate::config::VoiceCfg = toml::from_str("hotkey = \"ctrl+alt+f9\"\n").unwrap();
        assert_eq!(ok.hotkey, Hotkey::parse("ctrl+alt+f9").unwrap());
    }
}
