//! Voice control: wake-word detection and spoken command parsing.

pub mod apps;
pub mod catalog;
pub mod downloads;
mod dictate;
pub mod ask;
pub mod audio;
pub mod commands;
pub mod engine;
mod listener;
pub mod whisper;
pub mod benchmark;
pub mod sherpa;
pub mod state;

use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    pub id: u64,
    pub labels: [String; 2],
}

/// News from the voice worker; the UI thread turns it into island popups.
#[derive(Debug)]
pub enum News {
    /// A command round has begun: the island shows "Listening…".
    Listening,
    Processing,
    Choose(Choices),
    /// A round said something; `hold` keeps it up while the worker waits for
    /// an answer (choosing between apps) instead of for `SHOW_MS`.
    Said { text: String, hold: bool },
    /// Microphone or speech trouble: a sentence to show and then park, with
    /// the Windows settings page that fixes it (opened by a click).
    Trouble(Trouble),
}

/// What stands in voice's way, and the settings page that puts it right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub text: String,
    /// A `ms-settings:…` URI for the matching Windows page.
    pub settings: &'static str,
}

/// Live state of the voice worker, shown under the "Voice commands" switch in Settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum VoiceStatus {
    #[default]
    Off,
    /// Starting up or loading models.
    Starting,
    /// Ready and listening for the wake word or voice key.
    Ready,
    /// Listening for a spoken command.
    Listening,
    Processing,
    /// Stopped or blocked by an error.
    Trouble(String),
}

fn status_cell() -> &'static Mutex<VoiceStatus> {
    static STATUS: OnceLock<Mutex<VoiceStatus>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new(VoiceStatus::Off))
}

pub fn set_status(status: VoiceStatus) {
    if let Ok(mut s) = status_cell().lock() {
        *s = status;
    }
}

pub fn status() -> VoiceStatus {
    status_cell().lock().map(|s| s.clone()).unwrap_or_default()
}
