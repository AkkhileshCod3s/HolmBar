//! Voice control: wake-word detection and spoken command parsing.

pub mod apps;
pub mod ask;
pub mod audio;
pub mod commands;
pub mod engine;
pub mod sherpa;
pub mod state;

/// News from the voice worker; the UI thread turns it into island popups.
#[derive(Debug)]
pub enum News {
    /// A command round has begun: the island shows "Listening…".
    Listening,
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
