//! Model library UI. Transfers live independently of this view.
use super::widgets::{self, Pointer, faint};
use crate::{
    config::Config,
    layout::RectF,
    ui::painter::{Align, Painter, TextStyle},
    voice::{catalog::*, downloads as dl},
};
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Setup,
    RecordKey,
    Download(usize),
    Use(usize),
    Remove(usize),
    Delete(usize),
    Back,
    Pause,
    Cancel,
    Skip,
    Legacy,
}
#[derive(Default)]
pub struct Library {
    pub pending: Option<&'static str>,
    pub capture: bool,
    pub confirm: Option<usize>,
    pub message: Option<&'static str>,
    pub offer: bool,
}
pub fn height() -> f32 {
    465.
}
fn label(p: &mut Painter, r: RectF, s: &str, bold: bool) {
    p.text(
        s,
        r,
        &TextStyle {
            size: if bold { 13.5 } else { 12. },
            weight: if bold { 600 } else { 400 },
            color: faint(if bold { 255 } else { 195 }),
            ..Default::default()
        },
    );
}
impl Library {
    pub fn draw(&self, p: &mut Painter, r: RectF, cfg: &Config, ptr: &Pointer, mut hit: impl FnMut(RectF, Action)) {
        let l = r.x + 18.;
        let right = r.x + r.w - 18.;
        let row = |y: f32, w: f32| RectF { x: l, y: r.y + y, w, h: 20. };
        let btn = |p: &mut Painter, x: f32, y: f32, w: f32, title: &str, action: Action, primary: bool| {
            let b = RectF { x: x - w, y: r.y + y, w, h: 30. };
            let col = if primary { widgets::accent() } else { widgets::lit(19, ptr.look(b)) };
            p.round_rect(b, 5., col);
            p.text(
                title,
                b,
                &TextStyle {
                    size: 12.5,
                    weight: 600,
                    color: if primary { widgets::on_accent() } else { faint(255) },
                    align: Align::Center,
                    ..Default::default()
                },
            );
            (b, action)
        };
        let transfer = dl::state();
        let ask = self.confirm;
        let line = if self.offer {
            "Voice is optional. Download a model to enable Hey Eva."
        } else {
            "Includes local wake detection and Silero VAD. RAM estimates are for the PC."
        };
        label(p, row(36., r.w - 38.), line, false);
        if self.offer {
            let (b, h) = btn(p, right, 7., 86., "Not now", Action::Skip, false);
            hit(b, h);
        } else if crate::voice::sherpa::bundled_files_present() && cfg.voice.model != "bundled" {
            let (b, h) = btn(p, right, 7., 108., "Use bundled", Action::Legacy, false);
            hit(b, h);
        }
        for i in 0..5 {
            let y = 66. + i as f32 * 63.;
            let ready = dl::installed(i);
            let active = (cfg.voice.enabled || cfg.voice.dictation) && cfg.voice.model == IDS[i];
            let selected = transfer.id == Some(i);
            let deleting = ask == Some(i);
            widgets::hairline(p, l, r.y + y - 4., r.w - 36.);
            let title = if deleting {
                format!("Delete {}?", NAMES[i])
            } else if i == 0 {
                format!("{}   ·   Recommended", NAMES[i])
            } else {
                NAMES[i].into()
            };
            let info = if deleting {
                "Shared files and settings stay on this PC.".to_owned()
            } else {
                let languages = if i == 4 { "25 languages · No Hindi" } else { "Hindi + other languages" };
                format!("{} MB  ·  {} RAM  ·  {}", FILES[COMMON + i].bytes.div_ceil(1_000_000), RAM[i], languages)
            };
            label(p, row(y + 4., r.w - 185.), &title, true);
            label(p, row(y + 27., r.w - 178.), &info, false);
            let mut x = right;
            let mut add = |p: &mut Painter, w: f32, s: &str, a: Action, on: bool| {
                let (b, h) = btn(p, x, y + 10., w, s, a, on);
                hit(b, h);
                x -= w + 6.;
            };
            if deleting {
                add(p, 64., "Delete", Action::Delete(i), true);
                add(p, 62., "Keep", Action::Back, false);
            } else if selected && transfer.busy {
                add(p, 64., "Cancel", Action::Cancel, false);
                add(p, 60., "Pause", Action::Pause, false);
            } else if active && ready {
                label(p, RectF { x: right - 60., ..row(y + 15., 60.) }, "In use", true);
            } else if ready && !transfer.busy {
                add(p, 55., "Use", Action::Use(i), true);
                add(p, 64., "Delete", Action::Remove(i), false);
            } else if !transfer.busy {
                let paused = selected && transfer.message == "Paused";
                let retry = selected && !matches!(transfer.message, "Cancelled" | "Installed. Choose Use to enable.");
                add(
                    p,
                    if retry { 66. } else { 88. },
                    if paused {
                        "Resume"
                    } else if retry {
                        "Retry"
                    } else {
                        "Download"
                    },
                    Action::Download(i),
                    i == 0 || paused,
                );
                if retry {
                    add(p, 64., "Cancel", Action::Cancel, false);
                }
            }
        }
        let status = if let Some(msg) = self.message {
            msg.to_owned()
        } else if transfer.busy {
            format!("{}   ·   {:.1} of {:.1} MB", transfer.message, transfer.bytes as f32 / 1e6, transfer.total as f32 / 1e6)
        } else if !transfer.message.is_empty() {
            transfer.message.into()
        } else {
            format!("Shared files {} MB   ·   Models and dictation stay on this PC.", FILES[..COMMON].iter().map(|a| a.bytes).sum::<u64>().div_ceil(1_000_000))
        };
        let bar = RectF { x: l, y: r.y + 388., w: r.w - 36., h: 4. };
        p.round_rect(bar, 2., faint(24));
        if transfer.busy && transfer.total > 0 {
            p.round_rect(RectF { w: bar.w * (transfer.bytes as f32 / transfer.total as f32).min(1.), ..bar }, 2., widgets::accent());
        }
        label(p, row(399., r.w - 36.), &status, false);
        label(p, row(425., r.w - 36.), "Whisper & Silero · MIT     Parakeet V3 · NVIDIA CC BY 4.0     sherpa-onnx · Apache 2.0", false);
    }
}

thread_local! {static CONFLICT:std::cell::Cell<bool>=const{std::cell::Cell::new(false)};}
pub fn conflict(taken: bool) {
    if CONFLICT.replace(taken) != taken {
        super::window::refresh();
    }
}
impl Library {
    pub fn has_banner(&self) -> bool {
        self.capture
            || self.pending.is_some()
            || self.message.is_some()
            || CONFLICT.get()
            || matches!(crate::voice::status(), crate::voice::VoiceStatus::Trouble(_))
    }
    pub fn banner(&self, p: &mut Painter, x: f32, w: f32, mut hit: impl FnMut(RectF, Action)) {
        let message = if self.capture {
            "Press a shortcut with Ctrl or Alt. Esc cancels.".into()
        } else if let Some(key) = self.pending {
            if key == "dictation" { "Dictation needs a speech model." } else { "Hey Eva needs local voice files." }.into()
        } else if CONFLICT.get() {
            "Dictation shortcut in use. Choose another.".into()
        } else if let crate::voice::VoiceStatus::Trouble(t) = crate::voice::status() {
            t
        } else if let Some(s) = self.message {
            s.to_owned()
        } else {
            return;
        };
        let b = RectF { x, y: 61., w, h: 36. };
        p.round_rect(b, 6., faint(17));
        let setup = self.pending.is_some();
        label(p, RectF { x: x + 10., w: w - if setup { 192. } else { 18. }, ..b }, &message, false);
        if setup {
            let button = RectF { x: x + w - 174., y: b.y + 3., w: 170., h: 30. };
            p.round_rect(button, 5., widgets::accent());
            p.text(
                "Download voice models",
                button,
                &TextStyle { size: 12., weight: 600, color: widgets::on_accent(), align: Align::Center, ..Default::default() },
            );
            hit(button, Action::Setup);
        }
    }
}
