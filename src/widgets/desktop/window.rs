use super::*;
use crate::config::{Backdrop, Config, Rgba, Theme};
use crate::layout::RectI;
use crate::render::device::RenderDevice;
use crate::ui::painter::{TextCache, draw_on};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use windows::Foundation::Numerics::Vector2;
use crate::render::island::IslandVisual;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::{
    HiDpi::GetDpiForWindow,
    Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_ESCAPE},
    WindowsAndMessaging::*,
};
use windows::core::{HSTRING, Result, w};

const CLASS: windows::core::PCWSTR = w!("HolmbarDesktopWidget");
const TICK: usize = 1;
const SAVE: usize = 2;
thread_local! {
    // A native move/resize loop can dispatch messages for another card.
    static OPEN:RefCell<HashMap<isize,Rc<RefCell<Card>>>>=RefCell::new(HashMap::new());
}

struct Card {
    hwnd: HWND,
    dev: RenderDevice,
    visual: IslandVisual,
    cache: TextCache,
    model: Model,
    theme: Theme,
    scale: f32,
    pixels: (i32, i32),
    half: Option<u16>,
    selecting: bool,
}

fn palette(cfg: &Config) -> Theme {
    let mut t = cfg.active_theme().clone();
    if t.backdrop == Backdrop::Liquid {
        return t;
    }
    t.backdrop = Backdrop::Solid;
    let light = match cfg.general.panel_theme.as_str() {
        "light" => true,
        "dark" => false,
        _ => {
            use windows::UI::ViewManagement::{UIColorType, UISettings};
            UISettings::new()
                .and_then(|ui| ui.GetColorValue(UIColorType::Background))
                .is_ok_and(|c| c.G > 128)
        }
    };
    if light {
        t.tint = Rgba(252, 252, 253, 255);
        t.text = Rgba(24, 25, 29, 255);
        t.subtext = Rgba(84, 87, 96, 255);
        t.accent = Rgba(0, 96, 174, 255);
    } else {
        t.tint = Rgba(24, 25, 29, 255);
        t.text = Rgba(250, 250, 251, 255);
        t.subtext = Rgba(187, 190, 199, 255);
        t.accent = Rgba(120, 197, 255, 255);
    }
    t
}
fn snapshot() -> Vec<Rc<RefCell<Card>>> {
    OPEN.with(|o| o.borrow().values().cloned().collect())
}

pub fn shutdown() {
    for rc in snapshot() {
        let hwnd = rc.borrow().hwnd;
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

pub fn sync(dev: &RenderDevice, cfg: &Config) {
    if !cfg.widgets.desktop {
        shutdown();
        return;
    }
    let theme = palette(cfg);
    let mut existing = vec![];
    for rc in snapshot() {
        let Ok(mut card) = rc.try_borrow_mut() else { continue };
        let kind = card.model.kind;
        if !kind.enabled(&cfg.widgets) {
            let hwnd = card.hwnd;
            drop(card);
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        } else {
            existing.push(kind);
            card.model.units = cfg.widgets.units;
            if card.theme != theme && card.visual.set_theme(&theme).is_ok() {
                card.theme = theme.clone();
            }
            card.paint();
        }
    }
    for kind in ALL {
        if kind.enabled(&cfg.widgets) && !existing.contains(&kind) {
            if let Err(e) = Card::open(dev, cfg, kind, theme.clone()) {
                crate::log::debug(&format!("desktop widget {} failed: {}", kind.info().0, e.code().0));
            }
        }
    }
}

fn fit(bounds: [i32; 4], area: RectI, dpi: f32, kind: Kind) -> [i32; 4] {
    let (min_w, min_h) = kind.minimum();
    let w = (bounds[2].clamp(min_w as i32, 1400) as f32 * dpi).round() as i32;
    let h = (bounds[3].clamp(min_h as i32, 1000) as f32 * dpi).round() as i32;
    let (w, h) = (w.min(area.width()), h.min(area.height()));
    [
        bounds[0].clamp(area.left, area.right - w),
        bounds[1].clamp(area.top, area.bottom - h),
        w,
        h,
    ]
}
fn placement(kind: Kind, bounds: Option<[i32; 4]>) -> Option<[i32; 4]> {
    let monitors = crate::monitors::enumerate();
    let monitor = bounds
        .and_then(|b| monitors.iter().find(|m| m.rect.contains(b[0], b[1])))
        .or_else(|| monitors.iter().find(|m| m.primary))
        .or(monitors.first())?;
    let area = crate::monitors::work_area(monitor.rect).unwrap_or(monitor.rect);
    let dpi = monitor.scale;
    if let Some(b) = bounds.filter(|b| monitor.rect.contains(b[0], b[1])) {
        return Some(fit(b, area, dpi, kind));
    }
    let occupied: Vec<RECT> = snapshot()
        .iter()
        .filter_map(|rc| {
            let mut r = RECT::default();
            unsafe {
                GetWindowRect(rc.try_borrow().ok()?.hwnd, &mut r).ok()?;
            }
            Some(r)
        })
        .collect();
    let height = if kind == Month { 246 } else { 186 };
    let mut best = None;
    for y in (0..area.height()).step_by((24. * dpi) as usize) {
        for x in (0..area.width()).step_by((24. * dpi) as usize) {
            let b = fit(
                [area.right - x - (298. * dpi) as i32, area.top + y + (20. * dpi) as i32, 278, height],
                area,
                dpi,
                kind,
            );
            if best.is_none() {
                best = Some(b)
            }
            if occupied
                .iter()
                .all(|r| b[0] + b[2] + 8 <= r.left || r.right + 8 <= b[0] || b[1] + b[3] + 8 <= r.top || r.bottom + 8 <= b[1])
            {
                return Some(b);
            }
        }
    }
    best
}

fn hit(x: f32, y: f32, w: f32, h: f32) -> u32 {
    let edge = 6.;
    match (x < edge, x >= w - edge, y < edge, y >= h - edge) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (_, _, _, true) => HTBOTTOM,
        _ if x > w - 19. && y > h - 19. => HTBOTTOMRIGHT,
        _ if y < 36. => HTCAPTION,
        _ => HTCLIENT,
    }
}

impl Card {
    fn open(dev: &RenderDevice, cfg: &Config, kind: Kind, theme: Theme) -> Result<()> {
        let saved = Saved::read(&kind.file());
        let Some([x, y, w, h]) = placement(kind, saved.bounds) else {
            return Ok(());
        };
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?;
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: CLASS,
                lpfnWndProc: Some(proc),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP | if kind == Apps { WS_EX_ACCEPTFILES } else { WINDOW_EX_STYLE::default() },
                CLASS,
                &HSTRING::from(kind.info().1),
                WS_POPUP | WS_THICKFRAME,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(instance.into()),
                None,
            )?
        };
        let result = (|| -> Result<Card> {
            let mut visual = IslandVisual::beneath(dev, hwnd)?;
            visual.set_theme(&theme)?;
            let mut card = Card {
                hwnd,
                dev: dev.clone(),
                visual,
                cache: Default::default(),
                model: Model::new(kind, saved, &cfg.widgets),
                theme,
                scale: 1.,
                pixels: (0, 0),
                half: None,
                selecting: false,
            };
            card.resize()?;
            card.model.tick();
            card.schedule();
            card.paint();
            Ok(card)
        })();
        let card = match result {
            Ok(c) => c,
            Err(e) => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return Err(e);
            }
        };
        OPEN.with(|o| o.borrow_mut().insert(hwnd.0 as isize, Rc::new(RefCell::new(card))));
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }
    fn resize(&mut self) -> Result<()> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
            self.scale = GetDpiForWindow(self.hwnd).max(96) as f32 / 96.;
        }
        let (w, h) = (r.right.max(1), r.bottom.max(1));
        if self.pixels != (w, h) {
            self.visual.resize_content(&self.dev, w as f32, h as f32)?;
            self.visual.set_shape(Vector2 { x: w as f32, y: h as f32 }, Vector2::default(), 16. * self.scale, None, 0., false)?;
            self.pixels = (w, h);
        }
        Ok(())
    }
    fn paint(&mut self) {
        let (w, h) = self.pixels;
        let scale = self.scale;
        let _ = draw_on(self.visual.content_surface(), &self.dev.dwrite, &self.cache, &self.theme, scale, |p| {
            self.model.draw(p, w as f32 / scale, h as f32 / scale)
        });
    }
    fn schedule(&self) {
        unsafe {
            if let Some(ms) = self.model.interval() {
                SetTimer(Some(self.hwnd), TICK, ms, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TICK);
            }
        }
    }
    fn remember(&mut self) {
        let mut r = RECT::default();
        if unsafe { GetWindowRect(self.hwnd, &mut r) }.is_ok() {
            self.model.saved.bounds = Some([
                r.left,
                r.top,
                ((r.right - r.left) as f32 / self.scale).round() as i32,
                ((r.bottom - r.top) as f32 / self.scale).round() as i32,
            ]);
            self.model.save();
        }
    }
    fn text_changed(&mut self) {
        if self.model.kind == Note {
            self.model.dirty = true;
            unsafe {
                SetTimer(Some(self.hwnd), SAVE, 400, None);
            }
        }
    }
    fn message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let hwnd = self.hwnd;
        let (x, y) = ((lp.0 as i16) as f32 / self.scale, ((lp.0 >> 16) as i16) as f32 / self.scale);
        match msg {
            WM_NCHITTEST => {
                let mut r = RECT::default();
                unsafe {
                    GetWindowRect(hwnd, &mut r).ok()?;
                }
                let s = self.scale;
                return Some(LRESULT(hit(
                    x - r.left as f32 / s,
                    y - r.top as f32 / s,
                    self.pixels.0 as f32 / s,
                    self.pixels.1 as f32 / s,
                ) as isize));
            }
            WM_GETMINMAXINFO => {
                let min = self.model.kind.minimum();
                unsafe {
                    let info = &mut *(lp.0 as *mut MINMAXINFO);
                    info.ptMinTrackSize.x = (min.0 * self.scale).ceil() as i32;
                    info.ptMinTrackSize.y = (min.1 * self.scale).ceil() as i32;
                }
                return Some(LRESULT(0));
            }
            WM_SIZE => {
                let _ = self.resize();
            }
            WM_EXITSIZEMOVE => self.remember(),
            WM_TIMER if wp.0 == TICK => {
                self.model.tick();
                self.schedule();
            }
            WM_TIMER if wp.0 == SAVE => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), SAVE);
                }
                if self.model.dirty {
                    self.model.save();
                }
            }
            WM_DROPFILES if self.model.kind == Apps => {
                let paths = apps::dropped(wp);
                if self.model.pending.is_some() {
                    self.model.error = Some("Try again");
                } else if apps::add(&mut self.model.saved.apps, paths) > 0 {
                    self.model.error = None;
                    self.model.save();
                } else {
                    self.model.error = Some(if self.model.saved.apps.iter().all(Option::is_some) {
                        "All slots full"
                    } else {
                        "No new apps"
                    });
                }
            }
            WM_LBUTTONDOWN => {
                let action = self.model.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a);
                if action == Some(Action::Edit) {
                    self.model.edit.keys.focus(hwnd);
                    self.model.edit.press(x, y);
                    self.selecting = true;
                    unsafe {
                        SetCapture(hwnd);
                    }
                } else if let Some(a) = action {
                    self.model.act(a);
                    self.schedule();
                }
            }
            WM_MOUSEMOVE if self.selecting => self.model.edit.drag(x, y),
            WM_LBUTTONUP if self.selecting => {
                self.selecting = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED => self.selecting = false,
            WM_MOUSEWHEEL if self.model.kind == Note => self.model.edit.on_wheel((wp.0 >> 16) as i16 as i32),
            WM_KILLFOCUS => {
                self.model.edit.keys.let_go();
                if self.model.dirty {
                    self.model.save();
                }
            }
            WM_KEYDOWN if self.model.edit.keys.active() => {
                let key = VIRTUAL_KEY(wp.0 as u16);
                if key == VK_ESCAPE {
                    self.model.edit.keys.let_go();
                } else if self.model.edit.on_key(key) {
                    self.text_changed();
                }
            }
            WM_CHAR if self.model.edit.keys.active() => {
                if let Some(c) = crate::app::joined(&mut self.half, wp.0 as u16) {
                    if self.model.kind == Weather && c == '\r' {
                        self.model.act(Action::Lookup);
                        self.schedule();
                    } else {
                        self.model.edit.on_char(c, hwnd);
                        self.text_changed();
                    }
                }
            }
            WM_CLOSE => {
                if crate::settings::edit::save_key("widgets", self.model.kind.info().0, "false").is_err() {
                    self.model.error = Some("Save failed");
                }
            }
            _ => return None,
        }
        self.paint();
        Some(LRESULT(0))
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCALCSIZE {
        return LRESULT(0);
    }
    let key = hwnd.0 as isize;
    let rc = OPEN.with(|o| o.borrow().get(&key).cloned());
    if let Some(rc) = rc {
        if msg == WM_NCDESTROY {
            OPEN.with(|o| o.borrow_mut().remove(&key));
            if let Ok(mut c) = rc.try_borrow_mut() {
                if c.model.dirty {
                    c.model.save();
                }
            }
        } else if msg == WM_DPICHANGED {
            let r = unsafe { *(lp.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
            return LRESULT(0);
        } else if msg == WM_DISPLAYCHANGE {
            let (kind, bounds) = {
                let Ok(c) = rc.try_borrow() else { return LRESULT(0) };
                (c.model.kind, c.model.saved.bounds)
            };
            if let Some([x, y, w, h]) = placement(kind, bounds) {
                unsafe {
                    let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                }
            }
            return LRESULT(0);
        } else if let Ok(mut card) = rc.try_borrow_mut() {
            if let Some(result) = card.message(msg, wp, lp) {
                return result;
            }
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn glass_follows_the_surface_theme_independently_of_settings() {
        for name in ["black", "light", "ocean"] {
            let cfg = crate::config::parse(&format!("theme='{name}'\n[general]\npanel_theme='dark'\n[island]\nliquid_glass=true\nopacity=65")).unwrap();
            assert_eq!(palette(&cfg), *cfg.active_theme());
            assert_eq!(palette(&cfg).backdrop, Backdrop::Liquid);
            assert_eq!(cfg.general.panel_theme, "dark");
            assert_eq!(cfg.active_theme().opacity(), 65.);
        }
        let normal = crate::config::parse("theme='black'\n[general]\npanel_theme='light'").unwrap();
        assert_eq!(normal.active_theme().backdrop, Backdrop::Solid);
        assert_eq!(palette(&normal).tint, Rgba(252, 252, 253, 255));
    }
    #[test]
    fn resize_drag_and_content_are_distinct() {
        assert_eq!(hit(100., 16., 250., 185.), HTCAPTION);
        assert_eq!(hit(100., 120., 250., 185.), HTCLIENT);
        assert_eq!(hit(242., 176., 250., 185.), HTBOTTOMRIGHT);
        assert_eq!(hit(2., 2., 250., 185.), HTTOPLEFT);
        assert_eq!(hit(249., 120., 250., 185.), HTRIGHT);
    }
    #[test]
    fn saved_layout_recovers_and_scales() {
        let work = RectI {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1040,
        };
        assert_eq!(fit([-1900, 42, 300, 200], work, 1.5, Local), [-1900, 42, 450, 300]);
        assert_eq!(fit([300, 2000, 1, 1], work, 1., Note), [-232, 888, 232, 152]);
        assert_eq!(fit([-5000, -300, 9000, 8000], work, 2., Month), [-1920, 0, 1920, 1040]);
    }
    #[test]
    #[ignore = "opens isolated widget windows without editing the user's files"]
    fn live_widget_lifecycle() {
        let _queue = crate::ui_thread().unwrap();
        let dev = RenderDevice::new().unwrap();
        let mut cfg = Config::default();
        cfg.widgets.desktop = true;
        cfg.widgets.stopwatch = true;
        cfg.widgets.quick_note = true;
        sync(&dev, &cfg);
        assert_eq!(snapshot().len(), 4);
        let mut glass = crate::config::parse("theme='ocean'\n[island]\nliquid_glass=true").unwrap();
        glass.widgets = cfg.widgets.clone();
        sync(&dev, &glass);
        assert!(snapshot().iter().all(|c| c.borrow().theme == *glass.active_theme()));
        for card in snapshot() {
            let hwnd = card.borrow().hwnd;
            unsafe {
                assert!(IsWindowVisible(hwnd).as_bool());
                SetWindowPos(hwnd, None, 55, 72, 410, 296, SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            }
            assert_eq!(card.borrow().pixels, (410, 296));
            let send = |msg, wp, x: i32, y: i32| unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wp)), Some(LPARAM(((y << 16) | x) as isize))) };
            assert_eq!(send(WM_NCHITTEST, 0, 140, 92).0, HTCAPTION as isize);
            assert_eq!(send(WM_NCHITTEST, 0, 463, 366).0, HTBOTTOMRIGHT as isize);
            send(WM_EXITSIZEMOVE, 0, 0, 0);
            let kind = card.borrow().model.kind;
            assert_eq!(Saved::read(&kind.file()).bounds.unwrap()[0..2], [55, 72]);
            if kind == Watch {
                let r = card.borrow().model.hits[0].0;
                let dpi = card.borrow().scale;
                let click = || send(WM_LBUTTONDOWN, 0, ((r.x + 12.) * dpi) as i32, ((r.y + 12.) * dpi) as i32);
                click();
                assert!(card.borrow().model.watch.since.is_some());
                click();
                assert!(card.borrow().model.watch.since.is_none());
            }
            if kind == Note {
                send(WM_LBUTTONDOWN, 0, 100, 110);
                send(WM_LBUTTONUP, 0, 100, 110);
                for ch in "test note".encode_utf16() {
                    send(WM_CHAR, ch as usize, 0, 0);
                }
                send(WM_KILLFOCUS, 0, 0, 0);
                assert_eq!(Saved::read(&kind.file()).note, "test note");
            }
        }
        sync(&dev, &cfg);
        assert!(snapshot().iter().all(|c| c.borrow().theme == palette(&cfg)));
        cfg.widgets.stats = false;
        sync(&dev, &cfg);
        assert_eq!(snapshot().len(), 3);
        cfg.widgets.desktop = false;
        sync(&dev, &cfg);
        assert!(snapshot().is_empty());
        cfg.widgets.desktop = true;
        sync(&dev, &cfg);
        let cards = snapshot();
        let note = cards.iter().find(|c| c.borrow().model.kind == Note).unwrap();
        assert_eq!(note.borrow().model.edit.text(), "test note");
        assert_eq!(note.borrow().model.saved.bounds.unwrap()[0..2], [55, 72]);
        shutdown();
        for kind in [Local, Watch, Note, Stats] {
            std::fs::remove_file(kind.file()).unwrap();
        }
    }
}
