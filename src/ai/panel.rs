//! The AI tab: a tile for every assistant the user keeps (#27), with
//! drag-to-reorder, and a Chat view for the user's own providers.

use std::collections::HashMap;
use std::time::Instant;

use windows::Win32::Graphics::DirectWrite::{DWRITE_TEXT_METRICS, IDWriteTextLayout};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_SHIFT};

use super::chat::keys::{self, KeyEntry};
use super::chat::providers::{self, Choice};
use super::chat::{self, Message, Reply, Role};
use super::{Face, Tile, reordered, tiles};
use crate::config::{Rgba, Theme};
use crate::controls::system;
use crate::events::AppEvent;
use crate::i18n::tr;
use crate::layout::RectF;
use crate::net::{self, Net};
use crate::panels::{Ctx, Panel, PanelId};
use crate::ui::brand::Brands;
use crate::ui::field::Field;
use crate::ui::hit::{Action, HitRegion};
use crate::ui::painter::{Align, Painter, TextStyle};
use crate::ui::textbox::TextBox;
use crate::window::tray::TrayCommand;

const COLUMNS: usize = 7;
const GAP: f32 = 6.0;
const RADIUS: f32 = 16.0;
const TILE_ALPHA: u8 = 0x12;
const LOGO: f32 = 30.0;
const LABEL_H: f32 = 16.0;
/// Between a logo and its name.
const SPACE: f32 = 10.0;

/// The top bar of both views: the Chat button over the tiles, or the chat
/// controls.
const TOP_H: f32 = 26.0;
const TOP_GAP: f32 = 6.0;
const BACK_W: f32 = 62.0;
const CHIP_W: f32 = 120.0;
const NEW_CHAT_W: f32 = 72.0;
const BAR_GAP: f32 = 6.0;
const CHAT_BTN_W: f32 = 68.0;
const CHAT_BTN_H: f32 = 24.0;

const INPUT_H: f32 = 52.0;
const INPUT_GAP: f32 = 6.0;
const NOTICE_H: f32 = 26.0;
const NOTICE_GAP: f32 = 4.0;
const SETTINGS_W: f32 = 104.0;

const TEXT_SIZE: f32 = 12.5;
const BUBBLE_PAD_X: f32 = 9.0;
const BUBBLE_PAD_Y: f32 = 6.0;
const BUBBLE_GAP: f32 = 6.0;
const BUBBLE_INSET: f32 = 4.0;
const BUBBLE_RIGHT_INSET: f32 = 12.0;
const BUBBLE_MAX_FRAC: f32 = 0.78;
const BODY_PAD: f32 = 2.0;

const DROP_COLS: usize = 2;
const DROP_PAD: f32 = 4.0;
const DROP_CELL_W: f32 = 122.0;
const DROP_CELL_H: f32 = 22.0;
const DROP_GAP: f32 = 2.0;

const WHEEL_STEP: f32 = 42.0;

/// A website's tile and an app's until its icon is read.
const GLYPH_SITE: char = '\u{E774}';
const GLYPH_APP: char = '\u{E71D}';
const GLYPH_BACK: char = '\u{E72B}';
const GLYPH_CHEVRON: char = '\u{E76C}';

const DANGER: Rgba = Rgba(0xFF, 0x6B, 0x62, 0xFF);

/// Pointer travel (DIP) before a press turns into a reorder drag.
const DRAG_START_DIP: f32 = 6.0;
const SLOT_INSET: f32 = 2.0;
const OVERFLOW_DIP: f32 = 6.0;
const LIFT_GROW: f32 = 2.5;

/// Critically damped spring rates (1/s): framerate-independent.
const OMEGA_SLOT: f32 = 22.0;
const OMEGA_FOLLOW: f32 = 55.0;
const OMEGA_DROP: f32 = 24.0;
const OMEGA_LIFT: f32 = 26.0;
const MAX_DT: f32 = 0.05;
const REST_POS: f32 = 0.15;
const REST_VEL: f32 = 3.0;
const REST_LIFT: f32 = 0.005;
const REST_LIFT_VEL: f32 = 0.05;
const FRAME_MS: u32 = 16;

/// What a click in the AI tab's Chat view asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatAction {
    Show,
    Back,
    NewChat,
    ToggleProviders,
    CloseProviders,
    Provider(usize),
    FocusInput,
    FocusModel,
    OpenSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Tiles,
    Chat,
}

/// What Enter, Shift+Enter or Esc does in the message box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keyed {
    Send,
    Newline,
    Escape,
    Char,
}

fn typed_key(c: char, shift: bool) -> Keyed {
    match c {
        '\r' | '\n' if !shift => Keyed::Send,
        '\r' | '\n' => Keyed::Newline,
        '\u{1b}' => Keyed::Escape,
        _ => Keyed::Char,
    }
}

fn shift_held() -> bool {
    unsafe { GetKeyState(VK_SHIFT.0.into()) < 0 }
}

#[derive(Clone, Copy, Debug, Default)]
struct Spring {
    pos: f32,
    vel: f32,
}

impl Spring {
    fn at(pos: f32) -> Self {
        Self { pos, vel: 0.0 }
    }

    fn snap(&mut self, target: f32) {
        self.pos = target;
        self.vel = 0.0;
    }

    fn step(&mut self, target: f32, omega: f32, dt: f32, rest_dist: f32, rest_vel: f32) -> bool {
        let dt = dt.clamp(0.0, MAX_DT);
        let decay = (-omega * dt).exp();
        let from = self.pos - target;
        let carry = (self.vel + omega * from) * dt;
        self.pos = target + (from + carry) * decay;
        self.vel = (self.vel - omega * carry) * decay;
        let moving = (self.pos - target).abs() > rest_dist || self.vel.abs() > rest_vel;
        if !moving {
            self.snap(target);
        }
        moving
    }
}

#[derive(Clone, Copy, Debug)]
struct Motion {
    x: Spring,
    y: Spring,
    lift: Spring,
}

impl Motion {
    fn at(x: f32, y: f32) -> Self {
        Self { x: Spring::at(x), y: Spring::at(y), lift: Spring::at(0.0) }
    }
}

struct Drag {
    key: String,
    index: usize,
    before: Vec<String>,
    origin: (f32, f32),
    grab: (f32, f32),
    pointer: (f32, f32),
    active: bool,
}

struct ChatToolbar {
    back: RectF,
    chip: RectF,
    model: RectF,
    new_chat: RectF,
}

struct ChatLayout {
    body: RectF,
    notice: Option<RectF>,
    input: RectF,
}

struct Bubble {
    x: f32,
    top: f32,
    w: f32,
    h: f32,
    text: String,
    lines: Option<IDWriteTextLayout>,
    color: Rgba,
    fill: Rgba,
}

pub struct AiPanel {
    brands: Brands,
    tiles: Vec<Tile>,
    area: Option<RectF>,
    drag: Option<Drag>,
    floating: Option<String>,
    motion: HashMap<String, Motion>,
    last_step: Option<Instant>,
    animating: bool,
    view: View,
    entries: Vec<KeyEntry>,
    choices: Vec<Choice>,
    provider: String,
    model: Field,
    input: TextBox,
    messages: Vec<Message>,
    error: Option<String>,
    pending: Option<u64>,
    next_id: u64,
    provider_open: bool,
    scroll: f32,
    stick_bottom: bool,
    body: RectF,
    over_body: bool,
}

impl Default for AiPanel {
    fn default() -> Self {
        Self {
            brands: Brands::default(),
            tiles: tiles(&Default::default()),
            area: None,
            drag: None,
            floating: None,
            motion: HashMap::new(),
            last_step: None,
            animating: false,
            view: View::Tiles,
            entries: Vec::new(),
            choices: Vec::new(),
            provider: String::new(),
            model: Field::default(),
            input: TextBox::default(),
            messages: Vec::new(),
            error: None,
            pending: None,
            next_id: 0,
            provider_open: false,
            scroll: 0.0,
            stick_bottom: true,
            body: RectF::default(),
            over_body: false,
        }
    }
}

fn faint(c: Rgba, a: u8) -> Rgba {
    Rgba(c.0, c.1, c.2, a)
}

/// Where the tiles go: below the toolbar that holds the Chat button.
fn tiles_area(area: RectF) -> RectF {
    RectF { y: area.y + TOP_H + TOP_GAP, h: (area.h - TOP_H - TOP_GAP).max(0.0), ..area }
}

fn chat_toolbar(area: RectF) -> ChatToolbar {
    let back = RectF { x: area.x, y: area.y, w: BACK_W, h: TOP_H };
    let new_chat = RectF { x: area.x + area.w - NEW_CHAT_W, y: area.y, w: NEW_CHAT_W, h: TOP_H };
    let room = (new_chat.x - BAR_GAP - (back.x + back.w + BAR_GAP) - 80.0).max(56.0);
    let chip = RectF { x: back.x + back.w + BAR_GAP, y: area.y, w: CHIP_W.min(room), h: TOP_H };
    let model_x = chip.x + chip.w + BAR_GAP;
    let model = RectF { x: model_x, y: area.y, w: (new_chat.x - BAR_GAP - model_x).max(0.0), h: TOP_H };
    ChatToolbar { back, chip, model, new_chat }
}

fn chat_layout(area: RectF, notice: bool) -> ChatLayout {
    let top = area.y + TOP_H + TOP_GAP;
    let notice_rect = notice.then(|| RectF { x: area.x, y: top, w: area.w, h: NOTICE_H });
    let body_y = top + if notice { NOTICE_H + NOTICE_GAP } else { 0.0 };
    let input = RectF { x: area.x, y: area.y + area.h - INPUT_H, w: area.w, h: INPUT_H };
    let body_h = (input.y - INPUT_GAP - body_y).max(0.0);
    ChatLayout { body: RectF { x: area.x, y: body_y, w: area.w, h: body_h }, notice: notice_rect, input }
}

fn dropdown_rect(anchor: RectF, count: usize, area: RectF) -> RectF {
    if count == 0 {
        return RectF::default();
    }
    let cols = count.min(DROP_COLS).max(1);
    let rows = count.div_ceil(cols);
    let w = DROP_PAD * 2.0 + cols as f32 * DROP_CELL_W + (cols - 1) as f32 * DROP_GAP;
    let h = DROP_PAD * 2.0 + rows as f32 * DROP_CELL_H + (rows - 1) as f32 * DROP_GAP;
    let max_x = (area.x + area.w - w - 4.0).max(area.x + 4.0);
    let x = anchor.x.min(max_x).max(area.x + 4.0);
    let max_y = (area.y + area.h - h - 4.0).max(area.y + 4.0);
    let y = (anchor.y + anchor.h + 4.0).min(max_y).max(area.y + 4.0);
    RectF { x, y, w, h }
}

fn choice_rects(drop: RectF, count: usize) -> Vec<RectF> {
    let cols = count.min(DROP_COLS).max(1);
    (0..count)
        .map(|i| {
            let col = i % cols;
            let row = i / cols;
            RectF {
                x: drop.x + DROP_PAD + col as f32 * (DROP_CELL_W + DROP_GAP),
                y: drop.y + DROP_PAD + row as f32 * (DROP_CELL_H + DROP_GAP),
                w: DROP_CELL_W,
                h: DROP_CELL_H,
            }
        })
        .collect()
}

fn make_bubble(p: &Painter, body_w: f32, top: f32, text: &str, user: bool, color: Rgba, fill: Rgba, max_w: f32) -> Bubble {
    let st = TextStyle { size: TEXT_SIZE, color, ..TextStyle::default() };
    let text_w = (max_w - 2.0 * BUBBLE_PAD_X).max(20.0);
    let lines = p.lines(text, text_w, &st);
    let mut tw = p.text_width(text, &st).min(text_w);
    let mut th = TEXT_SIZE * 1.4;
    if let Some(l) = &lines {
        let mut m = DWRITE_TEXT_METRICS::default();
        if unsafe { l.GetMetrics(&mut m) }.is_ok() {
            tw = m.widthIncludingTrailingWhitespace;
            th = m.height;
        }
    }
    let w = (tw.ceil() + 2.0 * BUBBLE_PAD_X).clamp(24.0, max_w.max(24.0));
    let h = th.max(TEXT_SIZE * 1.35).ceil() + 2.0 * BUBBLE_PAD_Y;
    let x = if user { (body_w - BUBBLE_RIGHT_INSET - w).max(BUBBLE_INSET) } else { BUBBLE_INSET };
    Bubble { x, top, w, h, text: text.to_string(), lines, color, fill }
}

fn chat_rows(p: &Painter, body: RectF, messages: &[Message], pending: bool, error: Option<&str>) -> (Vec<Bubble>, f32) {
    let theme = p.theme;
    let usable = (body.w - BUBBLE_INSET - BUBBLE_RIGHT_INSET).max(1.0);
    let max_w = (usable * BUBBLE_MAX_FRAC).max(60.0).min(usable);
    let mut bubbles = Vec::new();
    let mut top = 0.0f32;
    let mut add = |text: &str, user: bool, color: Rgba, fill: Rgba| {
        let b = make_bubble(p, body.w, top, text, user, color, fill, max_w);
        top += b.h + BUBBLE_GAP;
        bubbles.push(b);
    };
    for message in messages {
        let (color, fill) = match message.role {
            Role::User => (theme.text, faint(theme.accent, 0x48)),
            Role::Assistant => (theme.text, faint(theme.text, 0x16)),
        };
        add(&message.text, message.role == Role::User, color, fill);
    }
    if pending {
        add(tr("Thinking..."), false, theme.subtext, faint(theme.text, 0x10));
    }
    if let Some(err) = error {
        add(err, false, DANGER, faint(DANGER, 0x1E));
    }
    let content = if bubbles.is_empty() { 0.0 } else { top - BUBBLE_GAP + 2.0 * BODY_PAD };
    (bubbles, content)
}

/// Tile number `i` of `n`: up to seven a row, fewer share the width.
fn tile(i: usize, n: usize, area: RectF) -> RectF {
    let cols = n.clamp(1, COLUMNS);
    let rows = n.div_ceil(cols).max(1);
    let w = (area.w - GAP * (cols - 1) as f32) / cols as f32;
    let h = (area.h - GAP * (rows - 1) as f32) / rows as f32;
    RectF { x: area.x + (i % cols) as f32 * (w + GAP), y: area.y + (i / cols) as f32 * (h + GAP), w, h }
}

fn drag_top_left(pointer: (f32, f32), grab: (f32, f32), size: (f32, f32), area: RectF) -> (f32, f32) {
    let min_x = area.x - OVERFLOW_DIP;
    let max_x = (area.x + area.w - size.0 + OVERFLOW_DIP).max(min_x);
    let min_y = area.y - OVERFLOW_DIP;
    let max_y = (area.y + area.h - size.1 + OVERFLOW_DIP).max(min_y);
    ((pointer.0 - grab.0).clamp(min_x, max_x), (pointer.1 - grab.1).clamp(min_y, max_y))
}

fn target_slot(cx: f32, cy: f32, current: usize, count: usize, area: RectF) -> usize {
    if count <= 1 {
        return 0;
    }
    if let Some(idx) = (0..count).find(|&idx| tile(idx, count, area).inset(SLOT_INSET).contains(cx, cy)) {
        return idx;
    }
    let last = tile(count - 1, count, area);
    if cy >= last.y && cx >= last.x + last.w {
        return count - 1;
    }
    if !area.contains(cx, cy) {
        return (0..count)
            .min_by(|&a, &b| {
                let dist = |idx| {
                    let rect = tile(idx, count, area);
                    (rect.x + rect.w / 2.0 - cx).powi(2) + (rect.y + rect.h / 2.0 - cy).powi(2)
                };
                dist(a).total_cmp(&dist(b))
            })
            .unwrap_or(current);
    }
    current
}

fn same_area(a: RectF, b: RectF) -> bool {
    (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5 && (a.w - b.w).abs() < 0.5 && (a.h - b.h).abs() < 0.5
}

impl AiPanel {
    fn open_tile(&self, index: usize, ctx: &mut Ctx) {
        if let Some(item) = self.tiles.get(index) {
            if super::is_site(&item.target) {
                system::open(&item.target);
            } else if super::opens(&item.target) && !crate::taskbar::pins::invoke_item(&item.target) {
                crate::log::debug("ai: the app did not start");
            }
            ctx.tx.send(AppEvent::CloseIsland);
        }
    }

    fn reset_motion(&mut self) {
        self.floating = None;
        self.motion.clear();
        self.last_step = None;
        self.animating = false;
    }

    fn restore_order(&mut self, before: &[String]) {
        self.tiles.sort_by_key(|item| before.iter().position(|key| key == &item.key).unwrap_or(usize::MAX));
    }

    fn cancel_drag(&mut self) {
        if let Some(drag) = self.drag.take()
            && drag.active
        {
            self.restore_order(&drag.before);
        }
    }

    fn update_drag_order(&mut self, area: RectF) {
        let count = self.tiles.len();
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.active) else { return };
        let sample = tile(0, count, area);
        let (tx, ty) = drag_top_left(drag.pointer, drag.grab, (sample.w, sample.h), area);
        let next = target_slot(tx + sample.w / 2.0, ty + sample.h / 2.0, drag.index, count, area);
        if next != drag.index && drag.index < count && next < count {
            let moved = self.tiles.remove(drag.index);
            self.tiles.insert(next, moved);
            drag.index = next;
        }
    }

    fn step_motion(&mut self, area: RectF, dt: f32, animate: bool) {
        let count = self.tiles.len();
        let dragging_key = self.drag.as_ref().filter(|drag| drag.active).map(|drag| drag.key.as_str());
        if count == 0 || (dragging_key.is_none() && self.motion.is_empty()) {
            self.reset_motion();
            return;
        }
        let sample = tile(0, count, area);
        let drag_target = self.drag.as_ref().filter(|drag| drag.active).map(|drag| {
            drag_top_left(drag.pointer, drag.grab, (sample.w, sample.h), area)
        });
        let mut any_moving = dragging_key.is_some();

        for (idx, item) in self.tiles.iter().enumerate() {
            let slot = tile(idx, count, area);
            let is_dragged = dragging_key == Some(item.key.as_str());
            let (tx, ty, target_lift, omega) = if is_dragged {
                let (dx, dy) = drag_target.unwrap_or((slot.x, slot.y));
                (dx, dy, 1.0, OMEGA_FOLLOW)
            } else if self.floating.as_deref() == Some(item.key.as_str()) {
                (slot.x, slot.y, 0.0, OMEGA_DROP)
            } else {
                (slot.x, slot.y, 0.0, OMEGA_SLOT)
            };
            let state = self.motion.entry(item.key.clone()).or_insert_with(|| Motion::at(slot.x, slot.y));
            if !animate {
                state.x.snap(tx);
                state.y.snap(ty);
                state.lift.snap(target_lift);
            } else {
                any_moving |= state.x.step(tx, omega, dt, REST_POS, REST_VEL);
                any_moving |= state.y.step(ty, omega, dt, REST_POS, REST_VEL);
                any_moving |= state.lift.step(target_lift, OMEGA_LIFT, dt, REST_LIFT, REST_LIFT_VEL);
            }
        }

        self.motion.retain(|key, _| self.tiles.iter().any(|item| &item.key == key));
        self.animating = animate && any_moving;
        if !any_moving {
            self.reset_motion();
        }
    }

    fn draw_tile(&mut self, p: &mut Painter, theme: &Theme, item: &Tile, base: RectF, lift: f32) {
        let lift = lift.clamp(0.0, 1.0);
        let (rect, radius) = if lift > 0.01 {
            let grow = LIFT_GROW * lift;
            (RectF { x: base.x - grow, y: base.y - grow, w: base.w + 2.0 * grow, h: base.h + 2.0 * grow }, RADIUS + lift)
        } else {
            (base, RADIUS)
        };
        if lift > 0.01 {
            let ambient = RectF { x: rect.x - 1.5 * lift, y: rect.y + 5.0 * lift, w: rect.w + 3.0 * lift, h: rect.h + 2.0 * lift };
            p.round_rect(ambient, radius + 1.0, Rgba(0, 0, 0, (24.0 * lift).round() as u8));
            p.round_rect(RectF { y: rect.y + 2.5 * lift, ..rect }, radius, Rgba(0, 0, 0, (42.0 * lift).round() as u8));
            p.round_rect(rect, radius, Rgba(theme.tint.0, theme.tint.1, theme.tint.2, (220.0 * lift).round() as u8));
            let alpha = (TILE_ALPHA as f32 + 22.0 * lift).round() as u8;
            p.round_rect(rect, radius, Rgba(theme.text.0, theme.text.1, theme.text.2, alpha));
            p.sheen(rect, radius, theme.text, (24.0 * lift).round() as u8);
            p.round_rect_stroke(rect, radius, 1.0, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, (130.0 * lift).round() as u8));
        } else {
            p.round_rect(rect, radius, Rgba(theme.text.0, theme.text.1, theme.text.2, TILE_ALPHA));
        }

        let logo_size = LOGO + 2.0 * lift;
        let y = rect.y + (rect.h - logo_size - SPACE - LABEL_H) / 2.0;
        let logo = RectF { x: rect.x + (rect.w - logo_size) / 2.0, y, w: logo_size, h: logo_size };
        match &item.face {
            Face::Brand(brand) => self.brands.draw(p, *brand, logo),
            Face::App(source) => match crate::ui::app_icons::get(source) {
                Some(bmp) => p.scaled_image(&bmp, logo),
                None => p.icon(GLYPH_APP, logo, 22.0 + lift, theme.subtext),
            },
            Face::Site => p.icon(GLYPH_SITE, logo, 22.0 + lift, theme.text),
        }
        let name = TextStyle { size: 11.0, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() };
        p.text(&item.name, RectF { y: y + logo_size + SPACE, h: LABEL_H, ..rect }, &name);
    }

    fn draw_tiles_toolbar(&self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let chat = RectF {
            x: area.x + area.w - CHAT_BTN_W,
            y: area.y + (TOP_H - CHAT_BTN_H) / 2.0,
            w: CHAT_BTN_W,
            h: CHAT_BTN_H,
        };
        p.round_rect(chat, CHAT_BTN_H / 2.0, faint(theme.text, 0x12));
        p.text(tr("Chat"), chat, &TextStyle { size: 11.5, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() });
        hits.push(HitRegion { rect: chat, action: Action::Chat(ChatAction::Show), drag: false });
    }

    fn draw_chat_toolbar(&self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        let bar = chat_toolbar(area);

        p.round_rect(bar.back, TOP_H / 2.0, faint(theme.text, 0x12));
        p.icon(GLYPH_BACK, RectF { x: bar.back.x + 8.0, w: 16.0, ..bar.back }, 11.0, theme.text);
        p.text(
            tr("Back"),
            RectF { x: bar.back.x + 25.0, w: (bar.back.w - 30.0).max(0.0), ..bar.back },
            &TextStyle { size: 11.5, weight: 600, color: theme.text, ..TextStyle::default() },
        );
        hits.push(HitRegion { rect: bar.back, action: Action::Chat(ChatAction::Back), drag: false });

        let provider_name = self.choices.iter().find(|c| c.id == self.provider).map(|c| c.name.as_str()).unwrap_or("");
        p.round_rect(bar.chip, TOP_H / 2.0, faint(theme.text, if self.provider_open { 0x24 } else { 0x14 }));
        p.text(
            provider_name,
            RectF { x: bar.chip.x + 10.0, w: (bar.chip.w - 30.0).max(0.0), ..bar.chip },
            &TextStyle {
                size: 11.5,
                weight: 600,
                color: if provider_name.is_empty() { theme.subtext } else { theme.text },
                ..TextStyle::default()
            },
        );
        if bar.chip.w >= 28.0 {
            p.icon(GLYPH_CHEVRON, RectF { x: bar.chip.x + bar.chip.w - 24.0, w: 18.0, ..bar.chip }, 9.0, theme.subtext);
        }
        if !self.choices.is_empty() {
            hits.push(HitRegion { rect: bar.chip, action: Action::Chat(ChatAction::ToggleProviders), drag: false });
        }

        if bar.model.w > 12.0 {
            p.round_rect(bar.model, TOP_H / 2.0, faint(theme.text, if self.model.active() { 0x24 } else { 0x14 }));
            if self.model.active() {
                p.round_rect_stroke(bar.model, TOP_H / 2.0, 1.0, faint(theme.accent, 0x90));
            }
            self.model.draw(
                p,
                RectF { x: bar.model.x + 10.0, w: (bar.model.w - 20.0).max(0.0), ..bar.model },
                tr("Model"),
                11.5,
            );
            hits.push(HitRegion { rect: bar.model, action: Action::Chat(ChatAction::FocusModel), drag: false });
        }

        p.round_rect(bar.new_chat, TOP_H / 2.0, faint(theme.text, 0x12));
        p.text(tr("New chat"), bar.new_chat, &TextStyle { size: 11.5, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() });
        hits.push(HitRegion { rect: bar.new_chat, action: Action::Chat(ChatAction::NewChat), drag: false });
    }

    fn draw_messages(&mut self, p: &mut Painter, body: RectF) {
        let (rows, content) = chat_rows(p, body, &self.messages, self.pending.is_some(), self.error.as_deref());
        let max = (content - body.h).max(0.0);
        if self.stick_bottom {
            self.scroll = max;
        } else {
            self.scroll = self.scroll.clamp(0.0, max);
        }
        crate::ui::scroll::report(body, self.scroll, content, false, WHEEL_STEP);
        p.push_clip(body);
        for bubble in &rows {
            let y = body.y + BODY_PAD + bubble.top - self.scroll;
            if y + bubble.h < body.y || y > body.y + body.h {
                continue;
            }
            let rect = RectF { x: body.x + bubble.x, y, w: bubble.w, h: bubble.h };
            p.round_rect(rect, 10.0, bubble.fill);
            let text = RectF {
                x: rect.x + BUBBLE_PAD_X,
                y: y + BUBBLE_PAD_Y,
                w: (rect.w - 2.0 * BUBBLE_PAD_X).max(0.0),
                h: (rect.h - 2.0 * BUBBLE_PAD_Y).max(0.0),
            };
            match &bubble.lines {
                Some(lines) => p.draw_lines(lines, text.x, text.y, bubble.color),
                None => p.text(&bubble.text, text, &TextStyle { size: TEXT_SIZE, color: bubble.color, ..TextStyle::default() }),
            }
        }
        p.pop_clip();
    }

    fn draw_input(&mut self, p: &mut Painter, input: RectF, hits: &mut Vec<HitRegion>) {
        let theme = p.theme.clone();
        p.round_rect(input, 12.0, faint(theme.text, if self.input.keys.active() { 0x24 } else { 0x14 }));
        if self.input.keys.active() {
            p.round_rect_stroke(input, 12.0, 1.0, faint(theme.accent, 0x90));
        }
        let inner = RectF {
            x: input.x + 8.0,
            y: input.y + 6.0,
            w: (input.w - 16.0).max(0.0),
            h: (input.h - 12.0).max(0.0),
        };
        self.input.draw(p, inner, tr("Type a message…"), TEXT_SIZE);
        hits.push(HitRegion { rect: input, action: Action::Chat(ChatAction::FocusInput), drag: false });
    }

    fn draw_providers(&self, p: &mut Painter, area: RectF, anchor: RectF, hits: &mut Vec<HitRegion>) {
        if self.choices.is_empty() {
            return;
        }
        let theme = p.theme.clone();
        hits.push(HitRegion { rect: area, action: Action::Chat(ChatAction::CloseProviders), drag: false });
        let drop = dropdown_rect(anchor, self.choices.len(), area);
        p.round_rect(
            RectF { x: drop.x - 1.0, y: drop.y + 3.0, w: drop.w + 2.0, h: drop.h + 2.0 },
            12.0,
            Rgba(0, 0, 0, 40),
        );
        p.round_rect(drop, 12.0, Rgba(theme.tint.0, theme.tint.1, theme.tint.2, 0xFF));
        p.round_rect_stroke(drop, 12.0, 1.0, faint(theme.text, 0x28));
        for (i, cell) in choice_rects(drop, self.choices.len()).into_iter().enumerate() {
            let choice = &self.choices[i];
            let chosen = choice.id == self.provider;
            if chosen {
                p.round_rect(cell, 8.0, faint(theme.accent, 0x38));
            }
            let st = TextStyle {
                size: 11.5,
                weight: if chosen { 600 } else { 400 },
                color: if chosen { theme.text } else { theme.subtext },
                ..TextStyle::default()
            };
            p.text(&choice.name, RectF { x: cell.x + 8.0, w: (cell.w - 16.0).max(0.0), ..cell }, &st);
            hits.push(HitRegion { rect: cell, action: Action::Chat(ChatAction::Provider(i)), drag: false });
        }
    }

    fn draw_chat(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        self.draw_chat_toolbar(p, area, hits);
        let layout = chat_layout(area, self.entries.is_empty());
        self.body = layout.body;
        if let Some(notice) = layout.notice {
            let theme = p.theme.clone();
            let words = RectF { x: notice.x + 4.0, w: (notice.w - SETTINGS_W - 16.0).max(0.0), ..notice };
            p.text(tr("No API key is saved yet."), words, &TextStyle { size: 11.5, color: theme.subtext, ..TextStyle::default() });
            let button = RectF { x: notice.x + notice.w - SETTINGS_W, y: notice.y + 2.0, w: SETTINGS_W, h: notice.h - 4.0 };
            p.round_rect(button, button.h / 2.0, faint(theme.accent, 0x38));
            p.text(
                tr("Open Settings"),
                button,
                &TextStyle { size: 11.5, weight: 600, color: theme.text, align: Align::Center, ..TextStyle::default() },
            );
            hits.push(HitRegion { rect: button, action: Action::Chat(ChatAction::OpenSettings), drag: false });
        }
        self.draw_messages(p, layout.body);
        self.draw_input(p, layout.input, hits);
        if self.provider_open {
            let bar = chat_toolbar(area);
            self.draw_providers(p, area, bar.chip, hits);
        }
    }

    fn load_model(&mut self, model: &str) {
        self.model.release();
        self.model = Field::default();
        self.model.text = model.to_string();
    }

    fn remember_model(&mut self, model: &str) {
        let provider = self.provider.clone();
        if let Some(choice) = self.choices.iter_mut().find(|c| c.id == provider) {
            choice.model = model.to_string();
        }
        if let Some(entry) = self.entries.iter_mut().find(|e| e.provider == provider)
            && entry.model != model
        {
            entry.model = model.to_string();
            if !keys::set_key(entry.clone()) {
                crate::log::debug("ai chat: keeping the model failed");
            }
        }
    }

    fn clear_chat(&mut self) {
        self.messages.clear();
        self.error = None;
        self.pending = None;
        self.input.set("");
        self.scroll = 0.0;
        self.stick_bottom = true;
        self.next_id = self.next_id.wrapping_add(1);
    }

    /// Reads the saved providers again, keeping a model being typed.
    fn refresh_keys(&mut self) {
        let provider = self.provider.clone();
        self.entries = keys::list();
        self.choices = providers::choices(&self.entries);
        if let Some(choice) = self.choices.iter().find(|c| c.id == provider).cloned() {
            if !self.model.active() {
                self.load_model(&choice.model);
            }
        } else if let Some(choice) = self.choices.first().cloned() {
            self.provider = choice.id;
            self.load_model(&choice.model);
        } else {
            self.provider.clear();
            self.load_model("");
        }
    }

    fn send(&mut self, ctx: &mut Ctx) {
        if self.pending.is_some() {
            return;
        }
        let Some(choice) = self.choices.iter().find(|c| c.id == self.provider).cloned() else { return };
        let Some(text) = chat::prompt(self.input.text()) else { return };
        let model = self.model.text.trim().to_string();
        let Some(provider) = providers::get(&choice.id) else { return };
        let entry = self.entries.iter().find(|e| e.provider == choice.id).cloned();
        let key = entry.as_ref().map(|e| e.key.clone()).unwrap_or_default();
        let base_url = entry.as_ref().map(|e| e.base_url.clone()).unwrap_or_default();
        let mut trial = self.messages.clone();
        trial.push(Message { role: Role::User, text: text });
        let to_send = chat::messages_to_send(&trial, chat::MOST_SENT);
        let prepared = match providers::prepare(provider, &key, &model, &base_url, &to_send) {
            Ok(prepared) => prepared,
            Err(sentence) => {
                self.error = Some(sentence);
                self.stick_bottom = true;
                return;
            }
        };
        self.messages = trial;
        self.input.set("");
        self.error = None;
        self.provider_open = false;
        self.remember_model(&model);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.pending = Some(id);
        self.stick_bottom = true;
        let dialect = prepared.dialect;
        let url = prepared.url;
        let headers = prepared.headers;
        let body = prepared.body;
        let tx = ctx.tx.clone();
        net::spawn("ai chat", move || {
            let answer = match Net::new() {
                Ok(client) => match client.post_json(&url, &headers, &body) {
                    Ok(Some((status, reply))) => providers::parse_reply(dialect, status, &reply),
                    Ok(None) => providers::parse_reply(dialect, 200, ""),
                    Err(e) => {
                        crate::log::debug(&format!("ai chat failed: {:#010x}", e.code().0));
                        providers::parse_reply(dialect, 0, "")
                    }
                },
                Err(e) => {
                    crate::log::debug(&format!("ai chat setup failed: {:#010x}", e.code().0));
                    providers::parse_reply(dialect, 0, "")
                }
            };
            tx.send(AppEvent::Chat(Reply { id, answer }));
        });
    }

    fn chat_action(&mut self, action: &ChatAction, ctx: &mut Ctx) -> bool {
        match action {
            ChatAction::Show => {
                self.refresh_keys();
                self.view = View::Chat;
                self.provider_open = false;
                self.over_body = false;
                self.model.release();
                self.input.keys.focus(ctx.hwnd);
            }
            ChatAction::Back => {
                self.provider_open = false;
                self.over_body = false;
                self.input.keys.release();
                self.model.release();
                self.view = View::Tiles;
            }
            ChatAction::NewChat => {
                self.messages.clear();
                self.error = None;
                self.pending = None;
                self.next_id = self.next_id.wrapping_add(1);
                self.input.set("");
                self.scroll = 0.0;
                self.stick_bottom = true;
                self.provider_open = false;
                self.model.release();
                self.input.keys.focus(ctx.hwnd);
            }
            ChatAction::ToggleProviders => {
                if !self.choices.is_empty() {
                    self.provider_open = !self.provider_open;
                }
            }
            ChatAction::CloseProviders => self.provider_open = false,
            ChatAction::Provider(i) => {
                if let Some(choice) = self.choices.get(*i).cloned() {
                    self.provider = choice.id;
                    self.load_model(&choice.model);
                    self.provider_open = false;
                    self.input.keys.focus(ctx.hwnd);
                }
            }
            ChatAction::FocusInput => {
                self.model.release();
                self.provider_open = false;
                self.input.keys.focus(ctx.hwnd);
            }
            ChatAction::FocusModel => {
                self.input.keys.release();
                self.provider_open = false;
                self.model.focus(ctx.hwnd);
            }
            ChatAction::OpenSettings => {
                ctx.tx.send(AppEvent::Run(TrayCommand::OpenSettings));
            }
        }
        true
    }
}

impl Panel for AiPanel {
    fn id(&self) -> PanelId {
        PanelId::Ai
    }

    fn on_open(&mut self, ctx: &mut Ctx) {
        self.tiles = tiles(&ctx.cfg.ai);
        self.drag = None;
        self.reset_motion();
        self.view = View::Tiles;
        self.provider_open = false;
        self.over_body = false;
        self.clear_chat();
        self.refresh_keys();
        if self.tiles.iter().any(|item| matches!(item.face, Face::App(_))) {
            crate::ui::app_icons::start(ctx.tx.clone());
        }
    }

    fn on_close(&mut self, _ctx: &mut Ctx) {
        self.cancel_drag();
        self.reset_motion();
        self.input.keys.release();
        self.model.release();
        self.provider_open = false;
        self.over_body = false;
        self.clear_chat();
        self.entries.clear();
        self.choices.clear();
    }

    fn tick_ms(&self) -> Option<u32> {
        self.animating.then_some(FRAME_MS)
    }

    fn holds_open(&self) -> bool {
        self.drag.as_ref().is_some_and(|drag| drag.active)
            || self.input.keys.has_keyboard()
            || self.model.has_keyboard()
    }

    fn on_press(&mut self, x: f32, y: f32, ctx: &mut Ctx) -> bool {
        if self.view == View::Chat {
            if self.input.press(x, y) {
                self.model.release();
                self.provider_open = false;
                self.input.keys.focus(ctx.hwnd);
                return true;
            }
            return false;
        }
        if self.tiles.len() <= 1 || crate::ui::touch::from_finger() {
            return false;
        }
        let Some(area) = self.area else { return false };
        let count = self.tiles.len();
        let Some(index) = (0..count).find(|&idx| tile(idx, count, area).contains(x, y)) else { return false };
        let key = self.tiles[index].key.clone();
        let slot = tile(index, count, area);
        let (rx, ry) = self.motion.get(&key).map_or((slot.x, slot.y), |state| (state.x.pos, state.y.pos));
        let before = self.tiles.iter().map(|item| item.key.clone()).collect();
        self.drag = Some(Drag { key, index, before, origin: (x, y), grab: (x - rx, y - ry), pointer: (x, y), active: false });
        true
    }

    fn on_press_move(&mut self, x: f32, y: f32) {
        if self.view == View::Chat {
            self.input.drag(x, y);
            return;
        }
        let Some(area) = self.area else { return };
        let Some(drag) = self.drag.as_mut() else { return };
        drag.pointer = (x, y);
        if !drag.active && (x - drag.origin.0).hypot(y - drag.origin.1) >= DRAG_START_DIP {
            drag.active = true;
            let key = drag.key.clone();
            let count = self.tiles.len();
            for (idx, item) in self.tiles.iter().enumerate() {
                let slot = tile(idx, count, area);
                self.motion.entry(item.key.clone()).or_insert_with(|| Motion::at(slot.x, slot.y));
            }
            self.floating = Some(key);
            self.last_step = Some(Instant::now());
            self.animating = crate::ui::hover::animations_on();
        }
        self.update_drag_order(area);
    }

    fn on_press_end(&mut self, let_go: bool, ctx: &mut Ctx) -> bool {
        let Some(drag) = self.drag.take() else { return false };
        if !drag.active {
            if let_go
                && let Some(area) = self.area
                && tile(drag.index, self.tiles.len(), area).contains(drag.pointer.0, drag.pointer.1)
            {
                self.open_tile(drag.index, ctx);
            }
            return false;
        }
        let animate = crate::ui::hover::animations_on();
        self.floating = Some(drag.key);
        if animate {
            self.last_step.get_or_insert_with(Instant::now);
        } else {
            self.last_step = None;
        }
        self.animating = animate;
        if !let_go {
            self.restore_order(&drag.before);
            return true;
        }
        let shown: Vec<String> = self.tiles.iter().map(|item| item.key.clone()).collect();
        if shown != drag.before {
            let order = reordered(&ctx.cfg.ai.order, &shown);
            let toml = crate::settings::edit::toml_array(&order);
            match crate::settings::edit::save_key("ai", "order", &toml) {
                Ok(_) => {
                    crate::settings::window::reread();
                    ctx.tx.send(AppEvent::ConfigChanged);
                }
                Err(err) => crate::log::debug(&err),
            }
        }
        true
    }

    fn on_hover(&mut self, x: f32, y: f32) {
        self.over_body = self.view == View::Chat && self.body.contains(x, y);
    }

    fn on_char(&mut self, c: char, ctx: &mut Ctx) -> bool {
        if self.view != View::Chat {
            return false;
        }
        if self.input.keys.active() {
            match typed_key(c, shift_held()) {
                Keyed::Send => self.send(ctx),
                Keyed::Newline => self.input.on_char('\n', ctx.hwnd),
                Keyed::Escape => self.input.keys.release(),
                Keyed::Char => self.input.on_char(c, ctx.hwnd),
            }
            return true;
        }
        if self.model.active() {
            match c {
                '\u{1b}' | '\r' | '\n' => self.model.release(),
                _ => self.model.type_char(c),
            }
            return true;
        }
        false
    }

    fn on_key(&mut self, key: VIRTUAL_KEY, _ctx: &mut Ctx) -> bool {
        if self.view == View::Chat && self.input.keys.active() {
            return self.input.on_key(key);
        }
        false
    }

    fn smooth_wheel(&self) -> bool {
        self.view == View::Chat
    }

    fn set_scroll(&mut self, offset: f32) {
        if self.view == View::Chat {
            self.scroll = offset;
            self.stick_bottom = false;
        }
    }

    fn on_wheel(&mut self, delta: i32) -> bool {
        if self.view != View::Chat {
            return false;
        }
        if self.over_body {
            self.scroll -= delta as f32 / 120.0 * WHEEL_STEP;
            self.stick_bottom = false;
        } else {
            self.input.on_wheel(delta);
        }
        true
    }

    fn draw(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<HitRegion>) {
        if self.view == View::Chat {
            self.draw_chat(p, area, hits);
            return;
        }
        let board = tiles_area(area);
        if self.area.is_some_and(|prev| !same_area(prev, board)) {
            self.motion.clear();
            self.floating = self.drag.as_ref().filter(|drag| drag.active).map(|drag| drag.key.clone());
        }
        self.area = Some(board);

        let animate = crate::ui::hover::animations_on();
        let now = Instant::now();
        let dt = self.last_step.map_or(0.0, |prev| now.duration_since(prev).as_secs_f32());
        self.step_motion(board, dt, animate);
        self.last_step = self.animating.then_some(now);

        let theme = p.theme.clone();
        self.draw_tiles_toolbar(p, area, hits);
        let count = self.tiles.len();
        let is_dragging = self.drag.as_ref().is_some_and(|drag| drag.active);
        let floating_key = self.floating.clone();

        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.active) {
            let lift = self.motion.get(&drag.key).map_or(1.0, |state| state.lift.pos).clamp(0.0, 1.0);
            if lift > 0.01 && drag.index < count {
                let slot = tile(drag.index, count, board);
                p.round_rect(slot, RADIUS, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, (16.0 * lift).round() as u8));
                p.round_rect_stroke(slot, RADIUS, 1.25, Rgba(theme.accent.0, theme.accent.1, theme.accent.2, (96.0 * lift).round() as u8));
            }
        }

        let mut floating_draw: Option<(usize, RectF, f32)> = None;
        for idx in 0..count {
            let slot = tile(idx, count, board);
            let key = &self.tiles[idx].key;
            let (rect, lift) = match self.motion.get(key) {
                Some(state) => (RectF { x: state.x.pos, y: state.y.pos, w: slot.w, h: slot.h }, state.lift.pos),
                None => (slot, 0.0),
            };
            if floating_key.as_deref() == Some(key.as_str()) {
                floating_draw = Some((idx, rect, lift));
            } else {
                let item = self.tiles[idx].clone();
                self.draw_tile(p, &theme, &item, rect, lift);
            }
            if !is_dragging {
                hits.push(HitRegion { rect: slot, action: Action::Ai(idx), drag: false });
            }
        }

        if let Some((idx, rect, lift)) = floating_draw {
            let item = self.tiles[idx].clone();
            self.draw_tile(p, &theme, &item, rect, lift);
        }
    }

    fn on_action(&mut self, action: &Action, ctx: &mut Ctx) -> bool {
        match action {
            Action::Ai(index) => {
                self.open_tile(*index, ctx);
                false
            }
            Action::Chat(chat_action) => self.chat_action(chat_action, ctx),
            _ => false,
        }
    }

    fn on_event(&mut self, event: &AppEvent, _ctx: &mut Ctx) -> bool {
        if matches!(event, AppEvent::AiKeysChanged) {
            self.refresh_keys();
            return true;
        }
        let AppEvent::Chat(reply) = event else { return false };
        if self.pending != Some(reply.id) {
            return false;
        }
        self.pending = None;
        match &reply.answer {
            Ok(text) => {
                self.error = None;
                self.messages.push(Message { role: Role::Assistant, text: text.clone() });
            }
            Err(sentence) => self.error = Some(sentence.clone()),
        }
        self.stick_bottom = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: RectF = RectF { x: 0.0, y: 0.0, w: 528.0, h: 202.0 };

    #[test]
    fn every_assistant_has_a_tile_of_its_own_with_room_for_its_name() {
        let mut hits = Vec::new();
        crate::ui::painter::shot::take("ai", 528, 202, |p| {
            AiPanel::default().draw(p, AREA, &mut hits);
            let board = tiles_area(AREA);
            let st = TextStyle { size: 11.0, weight: 600, ..TextStyle::default() };
            for link in &super::super::LINKS {
                assert!(p.text_width(link.name, &st) <= tile(0, super::super::LINKS.len(), board).w, "{}", link.name);
                assert!(link.url.starts_with("https://"));
            }
        });
        let tiles_hit: Vec<&HitRegion> = hits.iter().filter(|h| matches!(h.action, Action::Ai(_))).collect();
        assert_eq!(tiles_hit.len(), super::super::LINKS.len());
        let chat = hits.iter().find(|h| h.action == Action::Chat(ChatAction::Show)).expect("the Chat button");
        assert!(chat.rect.x >= AREA.x && chat.rect.x + chat.rect.w <= AREA.x + AREA.w + 0.01);
        assert!(chat.rect.y + chat.rect.h <= tiles_area(AREA).y + 0.01, "the Chat button stays above the tiles");
        let board = tiles_area(AREA);
        let last = tiles_hit.last().unwrap().rect;
        assert!(last.x + last.w <= board.x + board.w + 0.01 && last.y + last.h <= board.y + board.h + 0.01);
    }

    #[test]
    fn dragging_across_slots_reorders_tiles_and_keeps_gap_hysteresis() {
        let count = super::super::LINKS.len();
        let first = tile(0, count, AREA);
        let second = tile(1, count, AREA);
        let gap_x = first.x + first.w + GAP / 2.0;
        let mid_y = first.y + first.h / 2.0;
        assert_eq!(target_slot(gap_x, mid_y, 0, count, AREA), 0);
        assert_eq!(target_slot(second.x + second.w / 2.0, mid_y, 0, count, AREA), 1);

        let second_row = tile(COLUMNS + 2, count, AREA);
        assert_eq!(
            target_slot(second_row.x + second_row.w / 2.0, second_row.y + second_row.h / 2.0, 0, count, AREA),
            COLUMNS + 2
        );
        assert_eq!(target_slot(AREA.w + 40.0, AREA.h + 40.0, 0, count, AREA), count - 1);
        let last_partial = tile(14, 15, AREA);
        assert_eq!(target_slot(last_partial.x + last_partial.w + 50.0, last_partial.y + last_partial.h / 2.0, 0, 15, AREA), 14);
    }

    #[test]
    fn displaced_tiles_glide_smoothly_and_settle_to_rest() {
        let mut panel = AiPanel::default();
        panel.area = Some(AREA);
        let count = panel.tiles.len();
        let first = tile(0, count, AREA);
        let third = tile(2, count, AREA);
        let start = (first.x + first.w / 2.0, first.y + first.h / 2.0);
        let before: Vec<String> = panel.tiles.iter().map(|item| item.key.clone()).collect();

        panel.drag = Some(Drag {
            key: before[0].clone(),
            index: 0,
            before: before.clone(),
            origin: start,
            grab: (first.w / 2.0, first.h / 2.0),
            pointer: start,
            active: false,
        });

        panel.on_press_move(start.0 + 2.0, start.1 + 1.0);
        assert!(!panel.drag.as_ref().unwrap().active);
        assert_eq!(panel.tiles[0].key, before[0]);

        panel.on_press_move(third.x + third.w / 2.0, third.y + third.h / 2.0);
        assert!(panel.drag.as_ref().unwrap().active);
        assert_eq!(panel.tiles[2].key, before[0]);
        assert_eq!(panel.tiles[0].key, before[1]);

        panel.step_motion(AREA, 0.016, true);
        let shifted = panel.motion.get(&before[1]).expect("spring tracked");
        assert!(shifted.x.pos > first.x && shifted.x.pos < tile(1, count, AREA).x);
        let lifted = panel.motion.get(&before[0]).expect("dragged spring tracked");
        assert!(lifted.lift.pos > 0.0 && lifted.lift.pos < 1.0);
        assert!(panel.tick_ms().is_some());

        panel.drag = None;
        for _ in 0..80 {
            panel.step_motion(AREA, 0.016, true);
        }
        assert!(panel.tick_ms().is_none());
        assert!(panel.floating.is_none());
        assert!(panel.motion.is_empty());
    }

    #[test]
    fn cancelling_a_drag_restores_the_previous_order() {
        let mut panel = AiPanel::default();
        panel.area = Some(AREA);
        let count = panel.tiles.len();
        let first = tile(0, count, AREA);
        let second = tile(1, count, AREA);
        let before: Vec<String> = panel.tiles.iter().map(|item| item.key.clone()).collect();
        panel.drag = Some(Drag {
            key: before[0].clone(),
            index: 0,
            before: before.clone(),
            origin: (first.x + first.w / 2.0, first.y + first.h / 2.0),
            grab: (first.w / 2.0, first.h / 2.0),
            pointer: (first.x + first.w / 2.0, first.y + first.h / 2.0),
            active: false,
        });
        panel.on_press_move(second.x + second.w / 2.0, second.y + second.h / 2.0);
        assert_eq!(panel.tiles[1].key, before[0]);
        panel.cancel_drag();
        assert_eq!(panel.tiles.iter().map(|item| item.key.clone()).collect::<Vec<_>>(), before);
    }

    #[test]
    fn enter_sends_shift_enter_makes_a_new_line_and_esc_leaves_the_box() {
        assert_eq!(typed_key('\r', false), Keyed::Send);
        assert_eq!(typed_key('\n', false), Keyed::Send, "Ctrl+Enter sends too");
        assert_eq!(typed_key('\r', true), Keyed::Newline);
        assert_eq!(typed_key('\n', true), Keyed::Newline);
        assert_eq!(typed_key('\u{1b}', false), Keyed::Escape);
        assert_eq!(typed_key('a', true), Keyed::Char);
    }

    #[test]
    fn chat_toolbar_keeps_its_pieces_inside_the_island_at_any_width() {
        for width in [528.0, 360.0, 280.0, 240.0] {
            let area = RectF { x: 0.0, y: 0.0, w: width, h: 202.0 };
            let bar = chat_toolbar(area);
            for rect in [bar.back, bar.chip, bar.model, bar.new_chat] {
                assert!(rect.x >= area.x - 0.01 && rect.x + rect.w <= area.x + area.w + 0.01, "{width}: {rect:?}");
                assert!(rect.y >= area.y && rect.y + rect.h <= area.y + TOP_H + 0.01, "{width}: {rect:?}");
            }
            assert!(bar.back.x + bar.back.w <= bar.chip.x + 0.01, "{width}");
            assert!(bar.chip.x + bar.chip.w <= bar.model.x + 0.01, "{width}");
            assert!(bar.model.x + bar.model.w <= bar.new_chat.x + 0.01, "{width}");
        }
    }

    #[test]
    fn chat_layout_leaves_room_for_the_messages_between_notice_and_input() {
        let plain = chat_layout(AREA, false);
        let noted = chat_layout(AREA, true);
        assert!(plain.notice.is_none());
        assert!(noted.notice.is_some());
        assert!(noted.body.h < plain.body.h);
        assert!(plain.body.h > 80.0 && noted.body.h > 60.0);
        assert!(plain.input.y + plain.input.h <= AREA.y + AREA.h + 0.01);
        assert!(plain.body.y + plain.body.h < plain.input.y);
        assert!(noted.body.y + noted.body.h < noted.input.y);
    }

    #[test]
    fn provider_list_fits_inside_the_island_and_its_cells_stay_in_the_panel() {
        let bar = chat_toolbar(AREA);
        for count in [1, 2, 3, 9] {
            let drop = dropdown_rect(bar.chip, count, AREA);
            assert!(drop.x >= AREA.x && drop.y >= AREA.y, "{count}");
            assert!(drop.x + drop.w <= AREA.x + AREA.w + 0.01, "{count}");
            assert!(drop.y + drop.h <= AREA.y + AREA.h + 0.01, "{count}");
            let cells = choice_rects(drop, count);
            assert_eq!(cells.len(), count);
            for cell in cells {
                assert!(cell.x >= drop.x && cell.y >= drop.y);
                assert!(cell.x + cell.w <= drop.x + drop.w + 0.01);
                assert!(cell.y + cell.h <= drop.y + drop.h + 0.01);
            }
        }
    }

    #[test]
    fn chat_view_draws_its_controls_and_the_no_key_notice() {
        let mut panel = AiPanel::default();
        panel.view = View::Chat;
        panel.entries.clear();
        panel.choices = providers::choices(&[]);
        panel.provider = providers::OLLAMA.into();
        panel.model = Field::typed("llama3.2");
        panel.messages = vec![Message { role: Role::User, text: "Hello".into() }];
        panel.pending = Some(1);
        panel.provider_open = true;
        let mut hits = Vec::new();
        crate::ui::painter::shot::take("ai-chat", 528, 202, |p| panel.draw(p, AREA, &mut hits));
        let has = |action: ChatAction| hits.iter().any(|h| h.action == Action::Chat(action));
        assert!(has(ChatAction::Back));
        assert!(has(ChatAction::NewChat));
        assert!(has(ChatAction::FocusModel));
        assert!(has(ChatAction::FocusInput));
        assert!(has(ChatAction::OpenSettings));
        assert!(has(ChatAction::ToggleProviders));
        assert!(has(ChatAction::Provider(0)));
        assert!(has(ChatAction::CloseProviders));
    }

    #[test]
    #[ignore = "a picture for the README"]
    fn picture_ai() {
        crate::ui::painter::shot::tab(PanelId::Ai, |p, area, hits| AiPanel::default().draw(p, area, hits));
    }

    #[test]
    #[ignore = "a picture for the chat view"]
    fn picture_ai_chat() {
        let mut panel = AiPanel::default();
        panel.view = View::Chat;
        panel.entries = vec![KeyEntry {
            provider: "custom".into(),
            key: String::new(),
            model: "example-model-with-a-very-long-name-2026".into(),
            base_url: "https://example.invalid/v1".into(),
            display_name: "Example Long Provider Name".into(),
        }];
        panel.choices = providers::choices(&panel.entries);
        panel.provider = "custom".into();
        panel.model = Field::typed("example-model-with-a-very-long-name-2026");
        panel.messages = vec![
            Message {
                role: Role::User,
                text: "Can you suggest a short packing list for a rainy weekend trip with just a backpack and comfortable shoes?".into(),
            },
            Message {
                role: Role::Assistant,
                text: "Sure! Bring a light waterproof jacket, two quick-dry shirts, one warm layer, spare socks, a small folding umbrella, a reusable water bottle, and a pouch for chargers and toiletries.".into(),
            },
        ];
        crate::ui::painter::shot::tab_as("tab-ai-chat", PanelId::Ai, |p, area, hits| panel.draw(p, area, hits));
    }
}
