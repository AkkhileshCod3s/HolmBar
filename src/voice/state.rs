//! The voice worker's flow as pure logic: which phase follows which, the
//! wake-word debounce, and what the island says about each result —
//! shaped like `taskmgr::endtask::end_step` so it can be tested without a
//! microphone.

use crate::i18n::{tr, trf};

/// A wake word this soon after an accepted one is the same call, not a new one.
pub const WAKE_DEBOUNCE_MS: u64 = 1_500;
/// How long the island shows what a command did.
pub const SHOW_MS: u64 = 2_000;
/// How long a round of recognition waits for the first words.
pub const LISTEN_SILENCE_MS: u64 = 6_000;

/// What one round of command recognition came down to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Opening(String),
    Closing(String),
    /// Several apps fit; the user must name one of these.
    Ambiguous(Vec<String>),
    /// Requested app could not be found among installed or running apps.
    NotInstalled,
    /// Requested app to close is not currently running.
    NotRunning,
    /// Nothing was understood, or nothing was said in time.
    Missed,
}

/// Phases of one voice session; `step` is the only thing that moves between them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Voice control is off.
    Idle,
    /// Phase A: listening for the wake word.
    Waking,
    /// Phase B: listening for one command.
    Listening,
    /// Listening once more for a name to choose between.
    Choosing,
    /// Telling what happened, for `SHOW_MS`.
    Showing(Said),
}

/// The phase plus what the debounce still blocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceState {
    pub phase: Phase,
    /// Wake words before this tick are the echo of the accepted one.
    pub wake_blocked_until: u64,
}

impl VoiceState {
    /// A worker starting with voice on: straight to phase A.
    pub fn waking() -> Self {
        VoiceState { phase: Phase::Waking, wake_blocked_until: 0 }
    }
}

/// What happened; `now_ms` is the tick the worker saw it at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ev {
    /// `[voice] enabled` changed.
    Enabled(bool),
    /// A wake word was understood (phase A).
    Wake,
    /// The voice key was pressed; it skips phase A.
    Hotkey,
    /// A round of recognition ended.
    Heard(Said),
    /// The result has been shown long enough.
    Shown,
}

/// The next state; anything a state says nothing about leaves it alone.
pub fn step(s: &VoiceState, ev: &Ev, now_ms: u64) -> VoiceState {
    let held = |phase| VoiceState { phase, wake_blocked_until: s.wake_blocked_until };
    match (&s.phase, ev) {
        (_, Ev::Enabled(false)) => VoiceState { phase: Phase::Idle, wake_blocked_until: 0 },
        (Phase::Idle, Ev::Enabled(true)) => VoiceState::waking(),
        // Only phase A hears the wake word, and never its own echo.
        (Phase::Waking, Ev::Wake) if now_ms >= s.wake_blocked_until => VoiceState {
            phase: Phase::Listening,
            wake_blocked_until: now_ms + WAKE_DEBOUNCE_MS,
        },
        (Phase::Waking, Ev::Hotkey) => held(Phase::Listening),
        (Phase::Listening, Ev::Heard(Said::Ambiguous(_))) => held(Phase::Choosing),
        // Still no single name the second time round: give up politely.
        (Phase::Choosing, Ev::Heard(Said::Ambiguous(_))) => held(Phase::Showing(Said::Missed)),
        (Phase::Listening | Phase::Choosing, Ev::Heard(said)) => held(Phase::Showing(said.clone())),
        (Phase::Showing(_), Ev::Shown) => held(Phase::Waking),
        (Phase::Showing(_), Ev::Hotkey) => held(Phase::Listening),
        _ => s.clone(),
    }
}

/// What the island says about a finished round.
pub fn said_text(said: &Said) -> String {
    match said {
        Said::Opening(name) => trf("Opening {}", &[name]),
        Said::Closing(name) => trf("Closing {}", &[name]),
        Said::Ambiguous(names) => trf("Which one? {}", &[&names.join(", ")]),
        Said::NotInstalled => tr("Application not found. Please check the application name or install it first.").into(),
        Said::NotRunning => tr("This application is not currently running.").into(),
        Said::Missed => tr("I didn't catch that").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn woke(now: u64) -> VoiceState {
        step(&VoiceState::waking(), &Ev::Wake, now)
    }

    #[test]
    fn wake_then_command_returns_to_the_wake_word() {
        let woke = woke(1_000);
        assert_eq!(woke.phase, Phase::Listening);
        let said = step(&woke, &Ev::Heard(Said::Opening("notepad".into())), 2_000);
        assert_eq!(said.phase, Phase::Showing(Said::Opening("notepad".into())));
        assert_eq!(step(&said, &Ev::Shown, 4_000).phase, Phase::Waking);
    }

    #[test]
    fn a_wake_word_right_after_one_is_the_same_call() {
        let mut s = woke(1_000); // blocks echoes until 2_500
        s = step(&s, &Ev::Heard(Said::Missed), 1_100);
        s = step(&s, &Ev::Shown, 1_200);
        assert_eq!(s.phase, Phase::Waking);
        assert_eq!(step(&s, &Ev::Wake, 2_400).phase, Phase::Waking, "still the echo");
        assert_eq!(step(&s, &Ev::Wake, 2_500).phase, Phase::Listening);
    }

    #[test]
    fn missing_and_not_running_apps_have_clear_messages() {
        assert_eq!(
            said_text(&Said::NotInstalled),
            "Application not found. Please check the application name or install it first."
        );
        assert_eq!(
            said_text(&Said::NotRunning),
            "This application is not currently running."
        );
    }

    #[test]
    fn silence_gives_i_didnt_catch_that() {
        let s = step(&woke(0), &Ev::Heard(Said::Missed), LISTEN_SILENCE_MS);
        assert_eq!(s.phase, Phase::Showing(Said::Missed));
        assert_eq!(said_text(&Said::Missed), "I didn't catch that");
    }

    #[test]
    fn a_spoken_name_finishes_the_choice() {
        let ambiguous = step(&woke(0), &Ev::Heard(Said::Ambiguous(vec!["Edge".into(), "Excel".into()])), 100);
        assert_eq!(ambiguous.phase, Phase::Choosing);
        let chosen = step(&ambiguous, &Ev::Heard(Said::Opening("Excel".into())), 3_000);
        assert_eq!(chosen.phase, Phase::Showing(Said::Opening("Excel".into())));
        assert_eq!(said_text(&Said::Opening("Excel".into())), "Opening Excel");
        assert_eq!(said_text(&Said::Ambiguous(vec!["Edge".into(), "Excel".into()])), "Which one? Edge, Excel");
        // Ambiguous again: the round ends instead of asking a third time.
        let again = step(&ambiguous, &Ev::Heard(Said::Ambiguous(vec!["a".into(), "b".into()])), 3_000);
        assert_eq!(again.phase, Phase::Showing(Said::Missed));
    }

    #[test]
    fn the_key_skips_the_wake_word_and_cuts_the_result_short() {
        assert_eq!(step(&VoiceState::waking(), &Ev::Hotkey, 0).phase, Phase::Listening);
        let showing = step(&woke(0), &Ev::Heard(Said::Closing("chrome".into())), 100);
        assert_eq!(step(&showing, &Ev::Hotkey, 500).phase, Phase::Listening);
    }

    #[test]
    fn off_means_no_state_moves_until_it_comes_back_on() {
        let states = [
            VoiceState::waking(),
            woke(0),
            VoiceState { phase: Phase::Choosing, wake_blocked_until: 0 },
            step(&woke(0), &Ev::Heard(Said::Missed), 10),
        ];
        let off = VoiceState { phase: Phase::Idle, wake_blocked_until: 0 };
        for s in states.iter().map(|s| step(s, &Ev::Enabled(false), 0)) {
            assert_eq!(s, off);
            for ev in [Ev::Wake, Ev::Hotkey, Ev::Heard(Said::Missed), Ev::Shown] {
                assert_eq!(step(&s, &ev, 500), off, "{ev:?} while off");
            }
        }
        assert_eq!(step(&off, &Ev::Enabled(true), 500), VoiceState::waking());
    }
}
