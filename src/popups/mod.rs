//! Short popups (volume, mic, caps lock, brightness, Bluetooth, errors,
//! notifications), one at a time: levels and single words in a small pill,
//! the rest at `SizeClass::Popup`.

pub mod osd;
pub mod sources;
pub mod volume_keys;

use std::collections::VecDeque;
use std::mem::discriminant;

use crate::i18n::{tr, trf};
use crate::config::Rgba;
use crate::layout::{RectF, SizeClass};
use crate::ui::painter::{Align, Painter, TextCache, TextStyle};
use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_METRICS, IDWriteFactory};

#[derive(Clone, Debug, PartialEq)]
pub enum PopupKind {
    Volume { level: f32, muted: bool },
    Mic(bool),
    Caps(bool),
    Brightness(u8),
    Bluetooth { name: String, battery: Option<u8> },
    /// A Bluetooth device went away (#74).
    BluetoothGone { name: String },
    /// A Wi-Fi network joined, or left (#74).
    Wifi { name: String, connected: bool },
    Error(String),
    /// The Widgets tab's timer ran out.
    Timer { minutes: u32 },
    /// A reminder from the Calendar tab.
    Reminder { what: String, when: String },
    /// `aumid`: the app it came from, opened by a click (empty: unknown).
    Notification { app: String, title: String, aumid: String },
    /// Something the Tools tab has done (or couldn't do).
    Note { glyph: char, title: String, detail: String },
    /// Voice control's words, under a microphone: what it heard, is about to
    /// do, or what stands in its way. `hold`: stays while the worker waits.
    /// `link`: a `ms-settings:…` page a click opens (trouble only).
    Voice { text: String, hold: bool, link: Option<String>, choices: Option<crate::voice::Choices> },
}

const ERROR_MS: u64 = 5000;
const TIMER_MS: u64 = 8_000;
const REMINDER_MS: u64 = 12_000;
const LONG_MS: u64 = 3000;
/// A voice result stays this long.
const VOICE_MS: u64 = 2_000;
/// "Listening…" outlives one round of recognition; the next popup replaces it.
const VOICE_HOLD_MS: u64 = 15_000;
/// Longer structured AI answers stay visible long enough to read and scroll.
const VOICE_READ_MS: u64 = 45_000;

impl PopupKind {
    /// How long this kind shows; `configured` is `popups.duration_ms`.
    fn duration(&self, configured: u64) -> u64 {
        match self {
            PopupKind::Error(_) => ERROR_MS,
            PopupKind::Timer { .. } => TIMER_MS,
            PopupKind::Reminder { .. } => REMINDER_MS,
            PopupKind::Bluetooth { .. } | PopupKind::BluetoothGone { .. } | PopupKind::Wifi { .. } | PopupKind::Notification { .. } | PopupKind::Note { .. } => LONG_MS,
            PopupKind::Voice { text, hold: true, .. } if is_rich_voice_text(text) => VOICE_READ_MS,
            PopupKind::Voice { hold: true, .. } => VOICE_HOLD_MS,
            PopupKind::Voice { .. } => VOICE_MS,
            _ => configured,
        }
    }

    /// The island's size for it.
    pub fn size(&self) -> SizeClass {
        match self {
            PopupKind::Volume { .. } | PopupKind::Brightness(_) | PopupKind::Mic(_) | PopupKind::Caps(_) => SizeClass::Level,
            PopupKind::Bluetooth { .. } | PopupKind::BluetoothGone { .. } | PopupKind::Wifi { .. } | PopupKind::Error(_) | PopupKind::Timer { .. } | PopupKind::Reminder { .. } | PopupKind::Notification { .. } | PopupKind::Note { .. } | PopupKind::Voice { .. } => {
                SizeClass::Popup
            },
        }
    }

    /// Windows has a popup of its own for it.
    pub fn doubles_windows(&self) -> bool {
        matches!(self, PopupKind::Volume { .. } | PopupKind::Brightness(_))
    }

    /// Waits until it can be seen, when the island is hidden or open.
    pub fn can_wait(&self) -> bool {
        matches!(self, PopupKind::Reminder { .. })
    }

    /// `other` takes its place; two reminders both show.
    fn same_variant(&self, other: &PopupKind) -> bool {
        discriminant(self) == discriminant(other) && (!self.can_wait() || self == other)
    }
}

/// One popup at a time. A popup of the same kind replaces the showing one
/// (or a waiting one) and restarts its timer; other kinds wait in order. A
/// waiting popup's time starts when the one before it ends.
#[derive(Default)]
pub struct PopupQueue {
    showing: Option<(PopupKind, u64)>,
    waiting: VecDeque<(PopupKind, u64)>,
}

impl PopupQueue {
    pub fn has_voice(&self) -> bool {
        matches!(self.showing, Some((PopupKind::Voice { .. }, _))) || self.waiting.iter().any(|(k, _)| matches!(k, PopupKind::Voice { .. }))
    }

    pub fn choosing_app(&self) -> bool {
        matches!(self.showing, Some((PopupKind::Voice { choices: Some(_), .. }, _)))
    }

    pub fn push(&mut self, k: PopupKind, now_ms: u64, duration_ms: u64) {
        let dur = k.duration(duration_ms);
        if let Some((cur, deadline)) = &mut self.showing {
            if cur.same_variant(&k) {
                *cur = k;
                *deadline = now_ms + dur;
                return;
            }
        } else {
            self.showing = Some((k, now_ms + dur));
            return;
        }
        if let Some(slot) = self.waiting.iter_mut().find(|(w, _)| w.same_variant(&k)) {
            *slot = (k, dur);
        } else {
            self.waiting.push_back((k, dur));
        }
    }

    /// The popup to show at `now_ms`, advancing past expired ones.
    pub fn current(&mut self, now_ms: u64) -> Option<&PopupKind> {
        while let Some((_, deadline)) = self.showing {
            if now_ms < deadline {
                break;
            }
            self.showing = self.waiting.pop_front().map(|(k, d)| (k, deadline + d));
        }
        self.showing.as_ref().map(|(k, _)| k)
    }

    /// When the showing popup ends (for arming a one-shot timer).
    pub fn deadline(&self) -> Option<u64> {
        self.showing.as_ref().map(|(_, d)| *d)
    }

    /// Extends the currently showing popup's deadline (e.g. while the user scrolls).
    pub fn extend(&mut self, now_ms: u64, duration_ms: u64) {
        if let Some((_, deadline)) = &mut self.showing {
            *deadline = (*deadline).max(now_ms + duration_ms);
        }
    }

    /// Empties it; those that hadn't shown yet and must be seen come back.
    pub fn clear(&mut self) -> Vec<PopupKind> {
        self.showing = None;
        self.waiting.drain(..).map(|(k, _)| k).filter(PopupKind::can_wait).collect()
    }
}

/// What a popup shows: an icon, a title, a detail line and optionally a level bar.
#[derive(Clone, Debug, PartialEq)]
pub struct PopupContent {
    pub glyph: char,
    pub title: String,
    pub detail: String,
    /// 0..=1 for level popups (volume, brightness).
    pub level: Option<f32>,
    /// Muted: its level bar is dimmed.
    pub muted: bool,
}

fn on_off(b: bool) -> String {
    if b { tr("On").into() } else { tr("Off").into() }
}

pub fn popup_content(k: &PopupKind) -> PopupContent {
    let (glyph, title, detail, level) = match k {
        PopupKind::Volume { level, muted } => {
            let glyph = match (*muted, *level) {
                (true, _) => '\u{E74F}',
                (_, l) if l < 0.01 => '\u{E992}',
                (_, l) if l < 0.34 => '\u{E993}',
                (_, l) if l < 0.67 => '\u{E994}',
                _ => '\u{E995}',
            };
            let detail = if *muted { tr("Muted").into() } else { format!("{}%", (level * 100.0).round() as u32) };
            (glyph, tr("Volume").into(), detail, Some(*level))
        }
        PopupKind::Mic(muted) => {
            let glyph = if *muted { '\u{EC54}' } else { '\u{E720}' };
            (glyph, tr("Microphone").into(), if *muted { tr("Muted").into() } else { tr("On").into() }, None)
        }
        PopupKind::Caps(on) => ('\u{E765}', tr("Caps Lock").into(), on_off(*on), None),
        PopupKind::Brightness(b) => ('\u{E706}', tr("Brightness").into(), format!("{b}%"), Some(*b as f32 / 100.0)),
        PopupKind::Bluetooth { name, battery } => {
            let detail = match battery {
                Some(b) => format!("{} · {b}%", tr("Connected")),
                None => tr("Connected").into(),
            };
            ('\u{E702}', name.clone(), detail, None)
        }
        PopupKind::BluetoothGone { name } => ('\u{E702}', name.clone(), tr("Disconnected").into(), None),
        PopupKind::Wifi { name, connected } => {
            let word = if *connected { tr("Connected") } else { tr("Disconnected") };
            ('\u{E701}', name.clone(), word.into(), None)
        }
        PopupKind::Error(msg) => ('\u{E783}', tr("Settings error").into(), msg.clone(), None),
        PopupKind::Timer { minutes } => ('\u{E916}', tr("Time's up").into(), trf("Your {} minute timer", &[minutes]), None),
        PopupKind::Reminder { what, when } => ('\u{E787}', what.clone(), when.clone(), None),
        PopupKind::Notification { app, title, .. } => ('\u{EA8F}', app.clone(), title.clone(), None),
        PopupKind::Note { glyph, title, detail } => (*glyph, title.clone(), detail.clone(), None),
        PopupKind::Voice { text, link, .. } => {
            let detail = if link.is_some() { tr("Click to open Settings").into() } else { String::new() };
            ('\u{E720}', text.clone(), detail, None)
        }
    };
    let muted = matches!(k, PopupKind::Volume { muted: true, .. });
    PopupContent { glyph, title, detail, level, muted }
}

/// The small pill: an icon, then a bar and its number, or a name and a word.
fn draw_small(p: &mut Painter, r: RectF, c: &PopupContent) {
    let theme = p.theme.clone();
    let icon = RectF { x: r.x + 12.0, y: r.y, w: 20.0, h: r.h };
    p.icon(c.glyph, icon, 15.0, theme.text);
    let word = TextStyle { size: 12.5, weight: 600, color: theme.text, align: Align::Right, ..TextStyle::default() };
    let (left, right) = (icon.x + icon.w + 10.0, r.x + r.w - 16.0);
    // Room for the word, however long it is in this language.
    let word_w = (p.text_width(&c.detail, &word).ceil() + 2.0).clamp(46.0, (right - left) / 2.0);
    p.text(&c.detail, RectF { x: right - word_w, y: r.y, w: word_w, h: r.h }, &word);
    let rest = RectF { x: left, y: r.y, w: right - word_w - 8.0 - left, h: r.h };
    match c.level {
        Some(level) => {
            let color = if c.muted { theme.subtext } else { theme.accent };
            p.progress(RectF { y: r.y + (r.h - 5.0) / 2.0, h: 5.0, ..rest }, level, color);
        }
        None => p.text(&c.title, rest, &TextStyle { align: Align::Left, ..word }),
    }
}

/// Default body size for standard popups (DIPs); short messages stay here.
const POPUP_MIN_W: f32 = 380.0;
const POPUP_MIN_H: f32 = 60.0;
/// Left icon tile (12 + 40 + 12) plus right padding (16).
const POPUP_CHROME_W: f32 = 80.0;
const POPUP_PAD_Y: f32 = 12.0;
const POPUP_LINE_GAP: f32 = 2.0;
const RICH_BLOCK_GAP: f32 = 6.0;
const RICH_BULLET_INDENT: f32 = 14.0;
const RICH_CODE_PAD_X: f32 = 10.0;
const RICH_CODE_PAD_Y: f32 = 8.0;
const SCROLLBAR_W: f32 = 3.0;
const SCROLLBAR_GUTTER: f32 = 10.0;

fn popup_styles(theme_text: Rgba, theme_subtext: Rgba) -> (TextStyle, TextStyle) {
    let title = TextStyle { size: 13.0, weight: 600, color: theme_text, ..TextStyle::default() };
    let sub = TextStyle { size: 12.0, weight: 400, color: theme_subtext, ..TextStyle::default() };
    (title, sub)
}

fn rich_styles(theme_text: Rgba, theme_subtext: Rgba) -> (TextStyle, TextStyle, TextStyle) {
    let heading = TextStyle { size: 13.5, weight: 600, color: theme_text, ..TextStyle::default() };
    let body = TextStyle { size: 12.5, weight: 400, color: theme_text, ..TextStyle::default() };
    let code = TextStyle { size: 11.5, weight: 400, color: theme_subtext, mono: true, ..TextStyle::default() };
    (heading, body, code)
}

/// A parsed block inside a structured AI voice response.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RichBlock {
    Heading(String),
    Bullet(String),
    Code(String),
    Body(String),
}

/// True when a voice popup contains multi-line or markdown-structured content
/// that should use structured notch layout instead of a single bold title line.
pub fn is_rich_voice_text(text: &str) -> bool {
    text.contains('\n') || text.contains("```") || text.contains("**") || text.trim_start().starts_with('#')
}

/// Removes simple inline markdown emphasis markers (`**`, `__`, inline `` ` ``)
/// so raw punctuation does not clutter rendered prose in the notch.
fn strip_inline_md(s: &str) -> String {
    s.replace("**", "").replace("__", "").replace('`', "")
}

/// Parses a structured AI answer into headings, bullets, code blocks, and paragraphs.
fn parse_rich_blocks(raw: &str) -> Vec<RichBlock> {
    let mut blocks = Vec::new();
    let mut in_code = false;
    let mut code_lines: Vec<&str> = Vec::new();
    let mut para_lines: Vec<String> = Vec::new();

    let flush_para = |blocks: &mut Vec<RichBlock>, para: &mut Vec<String>| {
        if !para.is_empty() {
            let joined = para.join(" ");
            blocks.push(RichBlock::Body(joined));
            para.clear();
        }
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                if !code_lines.is_empty() {
                    blocks.push(RichBlock::Code(code_lines.join("\n")));
                    code_lines.clear();
                }
                in_code = false;
            } else {
                flush_para(&mut blocks, &mut para_lines);
                in_code = true;
            }
            continue;
        }
        if in_code {
            code_lines.push(line);
            continue;
        }
        if trimmed.is_empty() {
            flush_para(&mut blocks, &mut para_lines);
            continue;
        }
        if let Some(after) = trimmed.strip_prefix('#') {
            flush_para(&mut blocks, &mut para_lines);
            let h = after.trim_start_matches('#').trim();
            if !h.is_empty() {
                blocks.push(RichBlock::Heading(strip_inline_md(h)));
            }
            continue;
        }
        if let Some(bullet) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            flush_para(&mut blocks, &mut para_lines);
            let b = bullet.trim();
            if !b.is_empty() {
                blocks.push(RichBlock::Bullet(strip_inline_md(b)));
            }
            continue;
        }
        // Keep short numbered list steps (e.g. "1. ...") as individual readable lines.
        let is_numbered = trimmed
            .split_once(". ")
            .is_some_and(|(num, _)| !num.is_empty() && num.len() <= 2 && num.chars().all(|c| c.is_ascii_digit()));
        if is_numbered {
            flush_para(&mut blocks, &mut para_lines);
            blocks.push(RichBlock::Body(strip_inline_md(trimmed)));
            continue;
        }
        // Standalone bold-only line (e.g. "**Definition:**") reads best as a heading.
        if let Some(inner) = trimmed.strip_prefix("**").and_then(|s| s.strip_suffix("**"))
            && !inner.is_empty()
            && !inner.contains("**")
        {
            flush_para(&mut blocks, &mut para_lines);
            blocks.push(RichBlock::Heading(inner.trim().to_string()));
            continue;
        }
        para_lines.push(strip_inline_md(trimmed));
    }
    if !code_lines.is_empty() {
        blocks.push(RichBlock::Code(code_lines.join("\n")));
    }
    flush_para(&mut blocks, &mut para_lines);
    blocks
}

fn measure_rich_height(dwrite: &IDWriteFactory, cache: &TextCache, blocks: &[RichBlock], text_w: f32) -> f32 {
    let white = Rgba(0xFF, 0xFF, 0xFF, 0xFF);
    let (h_st, b_st, c_st) = rich_styles(white, white);
    let mut total = 0.0f32;
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            total += RICH_BLOCK_GAP;
        }
        let bh = match block {
            RichBlock::Heading(s) => cache.measure_wrapped_height(dwrite, s, text_w, &h_st).ceil(),
            RichBlock::Bullet(s) => {
                cache.measure_wrapped_height(dwrite, s, (text_w - RICH_BULLET_INDENT).max(1.0), &b_st).ceil()
            }
            RichBlock::Body(s) => cache.measure_wrapped_height(dwrite, s, text_w, &b_st).ceil(),
            RichBlock::Code(s) => {
                let cw = (text_w - 2.0 * RICH_CODE_PAD_X).max(1.0);
                cache.measure_wrapped_height(dwrite, s, cw, &c_st).ceil() + 2.0 * RICH_CODE_PAD_Y
            }
        };
        total += bh;
    }
    total
}

/// Measures the popup body `(w, h)` and total scrollable content height in DIPs.
/// Preserves default `380 × 60` for short messages, expands horizontally up to
/// `max_w`, wraps naturally, and grows vertically up to `max_h`.
pub fn measure_layout(dwrite: &IDWriteFactory, cache: &TextCache, k: &PopupKind, max_w: f32, max_h: f32) -> (f32, f32, f32) {
    if k.size() == SizeClass::Level {
        return (230.0, 38.0, 38.0);
    }
    if let PopupKind::Voice { choices: Some(c), .. } = k {
        let style = choice_style(Rgba(255, 255, 255, 255));
        let w = c.labels.iter().map(|l| cache.measure_width(dwrite, l, &style) + 48.0).fold(380.0, f32::max);
        return (w.min(max_w), 102.0, 102.0);
    }
    let max_w = max_w.max(POPUP_MIN_W);
    let max_h = max_h.max(POPUP_MIN_H);

    if let PopupKind::Voice { text, link: None, .. } = k
        && is_rich_voice_text(text)
    {
        let blocks = parse_rich_blocks(text);
        if !blocks.is_empty() {
            let white = Rgba(0xFF, 0xFF, 0xFF, 0xFF);
            let (h_st, b_st, c_st) = rich_styles(white, white);
            let mut widest = 0.0f32;
            for block in &blocks {
                let bw = match block {
                    RichBlock::Heading(s) => cache.measure_width(dwrite, s, &h_st),
                    RichBlock::Bullet(s) => cache.measure_width(dwrite, s, &b_st) + RICH_BULLET_INDENT,
                    RichBlock::Body(s) => cache.measure_width(dwrite, s, &b_st),
                    RichBlock::Code(s) => cache.measure_width(dwrite, s, &c_st) + 2.0 * RICH_CODE_PAD_X,
                };
                widest = widest.max(bw);
            }
            let w = (widest.ceil() + 2.0 + POPUP_CHROME_W + SCROLLBAR_GUTTER).clamp(POPUP_MIN_W.max(460.0).min(max_w), max_w);
            let text_w = (w - POPUP_CHROME_W - SCROLLBAR_GUTTER).max(1.0);
            let content_h = measure_rich_height(dwrite, cache, &blocks, text_w) + 2.0 * POPUP_PAD_Y;
            let h = content_h.clamp(POPUP_MIN_H, max_h);
            return (w, h, content_h);
        }
    }

    let c = popup_content(k);
    let (title_st, sub_st) = popup_styles(Rgba(0xFF, 0xFF, 0xFF, 0xFF), Rgba(0xFF, 0xFF, 0xFF, 0xFF));

    // Pick the tightest width that fits on one line without exceeding max_w.
    let ideal_title_w = cache.measure_width(dwrite, &c.title, &title_st).ceil() + 2.0;
    let ideal_detail_w = cache.measure_width(dwrite, &c.detail, &sub_st).ceil() + 2.0;
    let w = (ideal_title_w.max(ideal_detail_w) + POPUP_CHROME_W).clamp(POPUP_MIN_W, max_w);
    let text_w = (w - POPUP_CHROME_W).max(1.0);

    let title_h = cache.measure_wrapped_height(dwrite, &c.title, text_w, &title_st).ceil();
    let detail_h = if c.detail.is_empty() {
        0.0
    } else {
        cache.measure_wrapped_height(dwrite, &c.detail, text_w, &sub_st).ceil()
    };
    let content_h = if detail_h > 0.0 {
        title_h + POPUP_LINE_GAP + detail_h
    } else {
        title_h
    } + 2.0 * POPUP_PAD_Y;
    let h = content_h.clamp(POPUP_MIN_H, max_h);
    (w, h, content_h)
}

/// Measures the popup body `(w, h)` in DIPs from actual DirectWrite text metrics.
pub fn measure_size(dwrite: &IDWriteFactory, cache: &TextCache, k: &PopupKind, max_w: f32, max_h: f32) -> (f32, f32) {
    let (w, h, _) = measure_layout(dwrite, cache, k, max_w, max_h);
    (w, h)
}

/// Draws a popup filling `r` (the island at the popup's size).
pub fn draw(p: &mut Painter, r: RectF, k: &PopupKind) {
    draw_scrolled(p, r, k, 0.0);
}

fn choice_style(color: Rgba) -> TextStyle {
    TextStyle { size: 14.0, weight: 600, color, align: Align::Center, ..TextStyle::default() }
}

fn choice_row(r: RectF, i: usize) -> RectF {
    RectF { x: r.x + 12.0, y: r.y + 10.0 + 44.0 * i as f32, w: r.w - 24.0, h: 38.0 }
}

pub fn choice_hit(r: RectF, x: f32, y: f32) -> Option<usize> {
    (0..2).find(|&i| choice_row(r, i).contains(x, y))
}

#[test]
fn choice_rows_exclude_shoulders_and_gap() {
    let r = RectF { x: 14.0, y: 0.0, w: 380.0, h: 102.0 };
    assert_eq!(choice_hit(r, 100., 28.), Some(0));
    assert_eq!(choice_hit(r, 100., 72.), Some(1));
    assert_eq!(choice_hit(r, 100., 51.), None);
    assert_eq!(choice_hit(r, 23., 72.), None);
}

/// Draws a popup filling `r`, scrolled vertically by `scroll_y` DIPs when taller than `r.h`.
pub fn draw_scrolled(p: &mut Painter, r: RectF, k: &PopupKind, scroll_y: f32) {
    let c = popup_content(k);
    if k.size() == SizeClass::Level {
        return draw_small(p, r, &c);
    }
    let theme = p.theme.clone();
    let accent = if matches!(k, PopupKind::Error(_)) { Rgba(0xFF, 0x6B, 0x6B, 0xFF) } else { theme.accent };

    if let PopupKind::Voice { choices: Some(c), .. } = k {
        for (i, label) in c.labels.iter().enumerate() {
            let row = choice_row(r, i);
            p.round_rect(row, 11.0, Rgba(accent.0, accent.1, accent.2, 0x39));
            p.text(label, row, &choice_style(theme.text));
        }
        return;
    }
    let is_rich = matches!(k, PopupKind::Voice { text, link: None, .. } if is_rich_voice_text(text));
    let tile_y = if is_rich {
        r.y + POPUP_PAD_Y
    } else {
        r.y + (r.h - 40.0) / 2.0
    };
    let tile = RectF { x: r.x + 12.0, y: tile_y, w: 40.0, h: 40.0 };
    // A notification shows its app's own picture once it is ready (#24).
    let app = match k {
        PopupKind::Notification { aumid, .. } => crate::ui::app_icons::get(aumid),
        _ => None,
    };
    match app {
        Some(bmp) => p.scaled_image(&bmp, RectF { x: tile.x + 4.0, y: tile.y + 4.0, w: 32.0, h: 32.0 }),
        None => {
            p.round_rect(tile, 12.0, Rgba(accent.0, accent.1, accent.2, 0x2E));
            p.icon(c.glyph, tile, 18.0, accent);
        }
    }

    let text_x = tile.x + tile.w + 12.0;
    if let PopupKind::Voice { text, link: None, .. } = k
        && is_rich
    {
        let blocks = parse_rich_blocks(text);
        if !blocks.is_empty() {
            let text_w = (r.x + r.w - 16.0 - SCROLLBAR_GUTTER - text_x).max(1.0);
            let (h_st, b_st, c_st) = rich_styles(theme.text, theme.subtext);
            let view = RectF { x: text_x, y: r.y + POPUP_PAD_Y, w: text_w, h: (r.h - 2.0 * POPUP_PAD_Y).max(1.0) };
            let metrics_h = |layout: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout| -> f32 {
                let mut m = DWRITE_TEXT_METRICS::default();
                if unsafe { layout.GetMetrics(&mut m) }.is_ok() { m.height.ceil() } else { 0.0 }
            };

            let mut total_h = 0.0f32;
            let mut y = view.y - scroll_y.max(0.0);
            p.push_clip(view);
            for (i, block) in blocks.iter().enumerate() {
                if i > 0 {
                    y += RICH_BLOCK_GAP;
                    total_h += RICH_BLOCK_GAP;
                }
                match block {
                    RichBlock::Heading(s) => {
                        if let Some(layout) = p.lines(s, text_w, &h_st) {
                            let bh = metrics_h(&layout);
                            p.draw_lines(&layout, text_x, y, h_st.color);
                            y += bh;
                            total_h += bh;
                        }
                    }
                    RichBlock::Bullet(s) => {
                        p.circle(text_x + 4.5, y + 8.0, 2.2, accent);
                        if let Some(layout) = p.lines(s, (text_w - RICH_BULLET_INDENT).max(1.0), &b_st) {
                            let bh = metrics_h(&layout);
                            p.draw_lines(&layout, text_x + RICH_BULLET_INDENT, y, b_st.color);
                            y += bh;
                            total_h += bh;
                        }
                    }
                    RichBlock::Body(s) => {
                        if let Some(layout) = p.lines(s, text_w, &b_st) {
                            let bh = metrics_h(&layout);
                            p.draw_lines(&layout, text_x, y, b_st.color);
                            y += bh;
                            total_h += bh;
                        }
                    }
                    RichBlock::Code(s) => {
                        let cw = (text_w - 2.0 * RICH_CODE_PAD_X).max(1.0);
                        if let Some(layout) = p.lines(s, cw, &c_st) {
                            let lh = metrics_h(&layout);
                            let box_h = lh + 2.0 * RICH_CODE_PAD_Y;
                            let card = RectF { x: text_x, y, w: text_w, h: box_h };
                            p.round_rect(card, 8.0, Rgba(theme.text.0, theme.text.1, theme.text.2, 0x14));
                            p.draw_lines(&layout, text_x + RICH_CODE_PAD_X, y + RICH_CODE_PAD_Y, c_st.color);
                            y += box_h;
                            total_h += box_h;
                        }
                    }
                }
            }
            p.pop_clip();

            // Subtle scrollbar thumb when content overflows the notch height.
            let max_scroll = (total_h - view.h).max(0.0);
            if max_scroll > 1.0 {
                let track_x = r.x + r.w - 10.0;
                let track_h = view.h;
                let thumb_h = (track_h * (view.h / total_h)).clamp(24.0, track_h);
                let frac = (scroll_y / max_scroll).clamp(0.0, 1.0);
                let thumb_y = view.y + frac * (track_h - thumb_h);
                p.round_rect(
                    RectF { x: track_x, y: thumb_y, w: SCROLLBAR_W, h: thumb_h },
                    SCROLLBAR_W / 2.0,
                    Rgba(theme.text.0, theme.text.1, theme.text.2, 0x5A),
                );
            }
            return;
        }
    }

    let text_w = (r.x + r.w - 16.0 - text_x).max(1.0);
    let (title_st, sub_st) = popup_styles(theme.text, theme.subtext);
    let title_layout = p.lines(&c.title, text_w, &title_st);
    let detail_layout = (!c.detail.is_empty()).then(|| p.lines(&c.detail, text_w, &sub_st)).flatten();

    let metrics_h = |layout: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout| -> f32 {
        let mut m = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut m) }.is_ok() { m.height } else { 0.0 }
    };
    let title_h = title_layout.as_ref().map_or(0.0, metrics_h);
    let detail_h = detail_layout.as_ref().map_or(0.0, metrics_h);
    let total_h = if detail_h > 0.0 {
        title_h + POPUP_LINE_GAP + detail_h
    } else {
        title_h
    };
    // Keep short single-line and multi-line messages vertically centred cleanly.
    let start_y = (r.y + (r.h - total_h) / 2.0).max(r.y + POPUP_PAD_Y);
    let view = RectF { x: text_x, y: r.y + POPUP_PAD_Y, w: text_w, h: (r.h - 2.0 * POPUP_PAD_Y).max(1.0) };
    p.push_clip(view);
    if let Some(layout) = &title_layout {
        p.draw_lines(layout, text_x, start_y - scroll_y.max(0.0), title_st.color);
    }
    if let Some(layout) = &detail_layout {
        p.draw_lines(layout, text_x, start_y + title_h + POPUP_LINE_GAP - scroll_y.max(0.0), sub_st.color);
    }
    p.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_content_shows_percent_and_mute_glyph() {
        let c = popup_content(&PopupKind::Volume { level: 0.42, muted: false });
        assert_eq!((c.title.as_str(), c.detail.as_str(), c.level), ("Volume", "42%", Some(0.42)));
        let m = popup_content(&PopupKind::Volume { level: 0.42, muted: true });
        assert_eq!((m.glyph, m.detail.as_str()), ('\u{E74F}', "Muted"));
    }

    #[test]
    fn a_device_or_network_that_goes_away_says_disconnected() {
        // #74, with names made up here.
        let b = popup_content(&PopupKind::BluetoothGone { name: "Buds".into() });
        assert_eq!((b.glyph, b.title.as_str(), b.detail.as_str()), ('\u{E702}', "Buds", "Disconnected"));
        let on = popup_content(&PopupKind::Wifi { name: "Home".into(), connected: true });
        assert_eq!((on.title.as_str(), on.detail.as_str()), ("Home", "Connected"));
        let off = popup_content(&PopupKind::Wifi { name: "Home".into(), connected: false });
        assert_eq!(off.detail, "Disconnected");
        for k in [PopupKind::BluetoothGone { name: "x".into() }, PopupKind::Wifi { name: "x".into(), connected: true }] {
            assert_eq!(k.size(), SizeClass::Popup);
        }
    }

    #[test]
    fn bluetooth_content_shows_battery_when_known() {
        let c = popup_content(&PopupKind::Bluetooth { name: "Buds".into(), battery: Some(80) });
        assert_eq!((c.title.as_str(), c.detail.as_str(), c.level), ("Buds", "Connected · 80%", None));
        let n = popup_content(&PopupKind::Bluetooth { name: "Mouse".into(), battery: None });
        assert_eq!(n.detail, "Connected");
    }

    #[test]
    fn caps_and_mic_content() {
        assert_eq!(popup_content(&PopupKind::Caps(true)).detail, "On");
        assert_eq!(popup_content(&PopupKind::Mic(true)).glyph, '\u{EC54}');
        assert_eq!(popup_content(&PopupKind::Brightness(70)).level, Some(0.7));
    }

    #[test]
    fn same_kind_replaces_and_extends() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Volume { level: 0.2, muted: false }, 0, 1500);
        q.push(PopupKind::Volume { level: 0.4, muted: false }, 1000, 1500);
        assert_eq!(q.current(2400), Some(&PopupKind::Volume { level: 0.4, muted: false }));
        assert_eq!(q.current(2600), None);
    }

    #[test]
    fn different_kind_queues_fifo() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Caps(true), 0, 1500);
        q.push(PopupKind::Mic(true), 100, 1500);
        assert_eq!(q.current(200), Some(&PopupKind::Caps(true)));
        assert_eq!(q.current(1600), Some(&PopupKind::Mic(true)));
        assert_eq!(q.current(3200), None);
    }

    #[test]
    fn two_reminders_for_the_same_time_both_show() {
        let r = |what: &str| PopupKind::Reminder { what: what.into(), when: "Today, 18:00".into() };
        let mut q = PopupQueue::default();
        q.push(r("a"), 0, 1000);
        q.push(r("b"), 0, 1000);
        q.push(r("c"), 0, 1000);
        assert_eq!(q.current(REMINDER_MS - 1), Some(&r("a")));
        assert_eq!(q.current(REMINDER_MS + 1), Some(&r("b")));
        assert_eq!(q.current(2 * REMINDER_MS + 1), Some(&r("c")));
    }

    #[test]
    fn opening_the_island_keeps_the_reminders_not_shown_yet() {
        let r = |what: &str| PopupKind::Reminder { what: what.into(), when: "Today, 18:00".into() };
        let mut q = PopupQueue::default();
        q.push(r("seen"), 0, 1000);
        q.push(PopupKind::Timer { minutes: 5 }, 0, 1000);
        q.push(r("next"), 0, 1000);
        assert_eq!(q.clear(), [r("next")]);
        assert_eq!(q.current(0), None);
    }

    #[test]
    fn expired_popup_advances() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Brightness(50), 0, 1000);
        q.push(PopupKind::Caps(false), 0, 1000);
        assert_eq!(q.current(1001), Some(&PopupKind::Caps(false)));
        assert!(q.deadline().is_some());
    }

    #[test]
    fn error_uses_5000ms() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Error("bad".into()), 0, 1500);
        assert!(q.current(4999).is_some());
        assert!(q.current(5001).is_none());
    }

    #[test]
    fn bluetooth_and_notification_use_3000ms() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Bluetooth { name: "Buds".into(), battery: Some(80) }, 0, 1500);
        assert!(q.current(2999).is_some());
        assert!(q.current(3001).is_none());
    }

    #[test]
    fn voice_popup_shows_its_words_under_a_mic() {
        let c = popup_content(&PopupKind::Voice { choices: None, text: "Opening Visual Studio Code".into(), hold: false, link: None });
        assert_eq!((c.glyph, c.title.as_str(), c.detail.as_str(), c.level), ('\u{E720}', "Opening Visual Studio Code", "", None));
        assert_eq!(PopupKind::Voice { choices: None, text: "x".into(), hold: false, link: None }.size(), SizeClass::Popup);
        let mut q = PopupQueue::default();
        q.push(PopupKind::Voice { choices: None, text: "Listening…".into(), hold: true, link: None }, 0, 1500);
        assert!(q.current(VOICE_HOLD_MS - 1).is_some());
        assert!(q.current(VOICE_HOLD_MS + 1).is_none());
        q.push(PopupKind::Voice { choices: None, text: "Opening Notepad".into(), hold: false, link: None }, 0, 1500);
        assert!(q.current(VOICE_MS - 1).is_some());
        assert!(q.current(VOICE_MS + 1).is_none());
    }

    /// Its picture at the usual width, and at `NP_WIDTH=520` with a long app
    /// name crowded into it.
    #[test]
    #[ignore = "a picture for the README"]
    fn picture_voice_popup() {
        use crate::ui::painter::shot;
        let small = std::env::var("NP_WIDTH").is_ok_and(|w| w == "520");
        let text = if small { "Opening Visual Studio Code - Insiders" } else { "Listening…" };
        let w = if small { 496.0 } else { 380.0 };
        shot::clear("popup-voice", w as u32, 60, |p| draw(p, RectF { x: 0.0, y: 0.0, w, h: 60.0 }, &PopupKind::Voice { choices: None, text: text.into(), hold: false, link: None }));
    }

    #[test]
    #[ignore = "renders the two app buttons with Direct2D"]
    fn picture_eva_choices() {
        let choices = crate::voice::Choices {
            id: 1, labels: ["Open Microsoft Edge".into(), "Open Microsoft Word".into()],
        };
        let k = PopupKind::Voice { text: String::new(), choices: Some(choices), hold: true, link: None };
        let mut queue = PopupQueue::default();
        queue.push(k.clone(), 0, 1500);
        assert!(queue.choosing_app());
        crate::ui::painter::shot::clear("eva-choices", 380, 102, |p| {
            draw(p, RectF { x: 0., y: 0., w: 380., h: 102. }, &k);
        });
        assert!(queue.current(VOICE_HOLD_MS + 1).is_none());
    }

    #[test]
    fn voice_trouble_offers_a_settings_link() {
        let k = PopupKind::Voice { choices: None, text: "Allow Holmbar to use the microphone in Windows Settings.".into(), hold: true, link: Some("ms-settings:privacy-microphone".into()) };
        let c = popup_content(&k);
        assert_eq!(c.detail, "Click to open Settings");
        assert_eq!(k.size(), SizeClass::Popup);
        // Without a link there is no hint and nothing to click.
        assert_eq!(popup_content(&PopupKind::Voice { choices: None, text: "Listening…".into(), hold: true, link: None }).detail, "");
    }

    #[test]
    fn same_kind_waiting_in_queue_is_updated_in_place() {
        let mut q = PopupQueue::default();
        q.push(PopupKind::Caps(true), 0, 1000);
        q.push(PopupKind::Volume { level: 0.1, muted: false }, 0, 1000);
        q.push(PopupKind::Volume { level: 0.9, muted: false }, 10, 1000);
        assert_eq!(q.current(1001), Some(&PopupKind::Volume { level: 0.9, muted: false }));
    }
}
