//! The Settings window: a normal app window with Windows 11 acrylic glass,
//! a sidebar of pages with coloured icons, and rows of switches, choices
//! and sliders grouped into glass cards. Every change is
//! written straight into config.toml, which the island already watches, so
//! it applies live.

use std::cell::Cell;
use std::ops::Range;
use std::time::{Duration, Instant};

use windows::Foundation::Numerics::Vector2;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionDrawingSurface, CompositionStretch, SpriteVisual};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMWA_CAPTION_COLOR, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_ESCAPE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, KillTimer, SetTimer, WM_TIMER, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetSystemMetrics, GetWindowLongPtrW, HICON, IDC_ARROW, IMAGE_ICON, IsIconic, LR_DEFAULTCOLOR, LoadCursorW, LoadIconW, LoadImageW, MINMAXINFO,
    SM_CXSMICON, SM_CYSMICON, RegisterClassExW, SW_RESTORE, SW_SHOWNORMAL,
    SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY,
    WM_SIZE, WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, Result, w};

use super::ai_providers::{self, AiHit, Form};
use super::apps::{self, AppsHit};
use super::calendars::{self, CalHit, PROVIDERS};
use super::edit::{toml_array, toml_string};
use crate::calendar::feeds::{self, Check};
use super::model::{Control, Page, Row, cards, chosen_language, languages, pages, slider_toml, slider_value, toggle_panel};
use super::widgets::{self, INSET, Look, Pointer, R_CARD, R_CONTROL, WHITE, faint, lit};
use crate::config::{self, Config, Rgba, Theme};
use crate::i18n::{tr, trf};
use crate::layout::RectF;
use crate::log;
use crate::render::device::RenderDevice;
use crate::update::Status;
use crate::ui::painter::{Align, Painter, TextCache, TextStyle, draw_on};
use crate::ui::touch;

const CLASS: PCWSTR = w!("HolmbarSettings");
const START_W: f32 = 940.0;
/// Tall enough for the sidebar's pages and the Support link under them.
const START_H: f32 = 700.0;
const MIN_W: f32 = 780.0;
const MIN_H: f32 = 520.0;
const SIDEBAR_W: f32 = 236.0;
const PAD: f32 = 32.0;
/// Where the page's title and the line under it sit.
const TITLE_Y: f32 = 26.0;
const SUBTITLE_Y: f32 = 64.0;
/// Where the page's cards start to show (they scroll under the title).
const TOP: f32 = 104.0;
/// Pages get no wider than this, however wide the window.
const CONTENT_MAX_W: f32 = 1400.0;
/// Between two cards.
const CARD_GAP: f32 = 18.0;
/// Room left under the last card when scrolled to the end.
const BOTTOM_ROOM: f32 = 28.0;
const WHEEL_STEP: f32 = 60.0;
/// The sidebar's pages: where the first is, how far apart, how tall.
const NAV_TOP: f32 = 82.0;
const NAV_STEP: f32 = 40.0;
const NAV_H: f32 = 36.0;
/// From the window's side to a sidebar line.
const NAV_X: f32 = 8.0;
/// A sidebar line's icon, and the accent bar of the chosen one.
const NAV_ICON: f32 = 16.0;
const NAV_BAR_W: f32 = 3.0;
const NAV_BAR_H: f32 = 16.0;
/// The island preview at the top of Appearance.
const PREVIEW_H: f32 = 122.0;
/// Windows' message when the pointer leaves the window.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Set in a mouse message's wparam while the left button is down.
const MK_LBUTTON: usize = 0x0001;

thread_local! {
    /// The open window, so the tray brings it forward instead of opening a second.
    static OPEN: Cell<isize> = const { Cell::new(0) };
}

#[derive(Clone, Debug)]
enum Hit {
    Greeting,
    WelcomePreview,
    Nav(usize),
    Toggle(&'static str, &'static str, bool),
    Choice(&'static str, &'static str, &'static str),
    Language(&'static str),
    Slider(usize, RectF),
    Panel(&'static str, bool),
    Theme(String),
    Model(super::voice::Action),
    Coat(&'static str, &'static str),
    Unmute(String),
    /// Keep the clipboard copies of this app again.
    Unskip(String),
    OpenData,
    OpenConfig,
    Project,
    CheckUpdate,
    InstallUpdate,
    Cal(CalHit),
    Apps(AppsHit),
    Ai(AiHit),
}

/// Looks again while a calendar link is being checked.
const TIMER_CHECK: usize = 1;
/// Looks again while the apps on this PC are being read.
const TIMER_APPS: usize = 2;
const CHECK_MS: u32 = 250;
/// Redraws a switch while it slides.
const TIMER_SLIDE: usize = 3;
const TIMER_LIBRARY: usize = 5;
const SLIDE_FRAME_MS: u32 = 15;

struct Win {
    hwnd: HWND,
    dev: RenderDevice,
    _target: DesktopWindowTarget,
    content: SpriteVisual,
    surface: CompositionDrawingSurface,
    text: TextCache,
    view: View,
    hits: Vec<(RectF, Hit)>,
    /// A finger down: where, its last height, and whether it has dragged.
    finger: Option<((f32, f32), f32, bool)>,
    /// Windows will say when the mouse leaves.
    tracking: bool,
    scale: f32,
    /// The first half of a character that comes in two.
    half_char: Option<u16>,
}

/// What the window shows, and everything needed to draw it.
struct View {
    greeting: crate::ui::textbox::TextBox,
    pages: Vec<Page>,
    page: usize,
    library: super::voice::Library,
    cfg: Config,
    scroll: f32,
    /// Slider being dragged: (row index, track, value shown).
    drag: Option<(usize, RectF, f32)>,
    /// Whose steps "Your calendars" shows.
    provider: usize,
    /// The Chat providers' forms, one each.
    ai: Vec<Form>,
    /// What the last Paste link found wrong.
    apps_said: Option<&'static str>,
    /// The mouse, for what lights up under it.
    ptr: Pointer,
    /// The client area in DIPs.
    size: (f32, f32),
    /// The switch flipped last: its table, key, the side it went to, and when.
    flip: Option<(&'static str, &'static str, bool, Instant)>,
}

/// Opens the Settings window, or brings it forward if it is already open.
pub fn open(dev: &RenderDevice) {
    let open = OPEN.with(|o| o.get());
    if open != 0 {
        let h = HWND(open as *mut _);
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            raise(h);
        }
        return;
    }
    if let Err(e) = create(dev) {
        log::debug(&format!("settings window failed: {e}"));
    }
}

pub fn offer_voice(dev: &RenderDevice) {
    open(dev);
    let h = OPEN.get();
    if h == 0 {
        return;
    }
    if let Some(w) = state(HWND(h as *mut _)) {
        w.view.page = w.view.pages.iter().position(|p| p.title == "Voice").unwrap_or(0);
        w.view.library.offer = true;
        w.view.scroll = 0.;
        w.redraw();
        let _ = std::fs::write(crate::config::data_dir().join("voice-offered"), []);
    }
}

/// Something it shows has changed elsewhere.
pub fn captured_reserved_key() -> bool {
    if let Some(w) = state(HWND(OPEN.get() as *mut _))
        && w.view.library.capture
    {
        w.view.library.capture = false;
        w.view.library.message = Some("HolmBar already uses this shortcut. Choose another.");
        w.redraw();
        return true;
    }
    false
}

pub fn refresh() {
    if let Some(w) = state(HWND(OPEN.get() as *mut _)) {
        w.redraw();
    }
}

/// The settings themselves mean something else now.
pub fn reread() {
    if let Some(w) = state(HWND(OPEN.get() as *mut _)) {
        w.view.cfg = read_config();
        glass(w.hwnd, &w.view.cfg.general.panel_theme);
        w.retitle();
        w.redraw();
    }
}

/// A provider's key was saved or forgotten elsewhere: read them again.
pub fn refresh_ai_keys() {
    if let Some(w) = state(HWND(OPEN.get() as *mut _)) {
        w.reload_ai();
        w.redraw();
    }
}

fn create(dev: &RenderDevice) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // The app icon (resource 1) on the title bar and taskbar button.
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default(),
            hIconSm: LoadImageW(Some(instance.into()), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_DEFAULTCOLOR)
                .map(|h| HICON(h.0))
                .unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            &HSTRING::from(tr("Holmbar Settings")),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            START_W as i32,
            START_H as i32,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
        let _ = SetWindowPos(hwnd, None, 0, 0, (START_W * scale) as i32, (START_H * scale) as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE);
        let win = Win::new(hwnd, dev.clone(), scale)?;
        glass(hwnd, &win.view.cfg.general.panel_theme);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(Box::new(win)) as isize);
        OPEN.with(|o| o.set(hwnd.0 as isize));
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        raise(hwnd);
        if let Some(w) = state(hwnd) {
            w.layout();
        }
    }
    Ok(())
}

/// Brings the window to the front. Windows may refuse focus to a process
/// the user isn't using, so it is also lifted in the z-order directly.
pub fn raise(h: HWND) {
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        let _ = SetWindowPos(h, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        let _ = SetForegroundWindow(h);
    }
}

/// The saved choice also applies to the separate uninstaller process.
pub fn glass(hwnd: HWND, preference: &str) {
    use windows::UI::ViewManagement::{UIColorType, UISettings};
    let light = match preference {
        "light" => true,
        "dark" => false,
        _ => UISettings::new().and_then(|ui| ui.GetColorValue(UIColorType::Background)).is_ok_and(|c| c.G > 128),
    };
    widgets::LIGHT.set(light);
    unsafe {
        let dark = BOOL((!light) as i32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&dark as *const BOOL).cast(), size_of::<BOOL>() as u32);
        // Older Windows 11 builds ignore these and keep the dark title bar.
        for (attr, color) in [(DWMWA_CAPTION_COLOR, if light { 0xffffffu32 } else { 0 }), (DWMWA_TEXT_COLOR, if light { 0 } else { 0xffffffu32 })] {
            let _ = DwmSetWindowAttribute(hwnd, attr, (&color as *const u32).cast(), size_of::<u32>() as u32);
        }
        let kind = DWMSBT_MAINWINDOW;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &kind as *const _ as *const std::ffi::c_void, size_of_val(&kind) as u32);
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    }
}

fn state(hwnd: HWND) -> Option<&'static mut Win> {
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Win;
    // SAFETY: set from Box::into_raw in `create`, cleared in WM_NCDESTROY; only
    // this window's procedure (one UI thread) touches it.
    unsafe { p.as_mut() }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCDESTROY {
        let p = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut Win;
        if !p.is_null() {
            drop(unsafe { Box::from_raw(p) });
        }
        OPEN.with(|o| o.set(0));
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if msg == WM_GETMINMAXINFO {
        let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
        let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
        info.ptMinTrackSize.x = (MIN_W * scale) as i32;
        info.ptMinTrackSize.y = (MIN_H * scale) as i32;
        return LRESULT(0);
    }
    match state(hwnd) {
        Some(w) => w.handle(msg, wparam, lparam).unwrap_or_else(|| unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }),
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

impl Win {
    fn new(hwnd: HWND, dev: RenderDevice, scale: f32) -> Result<Win> {
        let c = &dev.compositor;
        let interop: ICompositorDesktopInterop = c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, false)? };
        let root = c.CreateContainerVisual()?;
        root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        target.SetRoot(&root)?;
        let content = c.CreateSpriteVisual()?;
        root.Children()?.InsertAtTop(&content)?;
        let surface = dev.create_surface(1.0, 1.0)?;
        Ok(Win {
            hwnd,
            dev,
            _target: target,
            content,
            surface,
            text: TextCache::default(),
            view: View {
                library: Default::default(),
                pages: pages(),
                page: 0,
                cfg: read_config(),
                scroll: 0.0,
                drag: None,
                provider: 0,
                greeting: Default::default(),
                ai: ai_providers::load_forms(),
                apps_said: None,
                ptr: Pointer::default(),
                size: (0.0, 0.0),
                flip: None,
            },
            hits: Vec::new(),
            finger: None,
            tracking: false,
            scale,
            half_char: None,
        })
    }

    fn handle(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_SIZE => self.layout(),
            windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE => {
                glass(self.hwnd, &self.view.cfg.general.panel_theme);
                self.redraw();
            }
            WM_DPICHANGED => {
                self.scale = (wparam.0 & 0xFFFF) as f32 / 96.0;
                let r = unsafe { &*(lparam.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                self.layout();
            }
            WM_ACTIVATE => {
                if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE {
                    self.view.library.capture = false;
                    // The keyboard went elsewhere: the AI boxes let go of it.
                    ai_providers::release_all(&mut self.view.ai);
                } else {
                    self.reload_ai();
                }
                // Pick up edits made in the file or the island meanwhile.
                self.view.cfg = read_config();
                self.redraw();
                return None;
            }
            WM_CHAR if self.view.greeting.keys.active() => {
                if let Some(c) = crate::app::joined(&mut self.half_char, wparam.0 as u16) {
                    if c == '\r' {
                        self.save_greeting();
                    } else {
                        let field = &mut self.view.greeting;
                        field.on_char(c, self.hwnd);
                        if field.text().chars().count() > 36 {
                            let short: String = field.text().chars().take(36).collect();
                            field.set(&short);
                        }
                    }
                }
                self.redraw();
            }
            WM_KEYDOWN if self.view.greeting.keys.active() => {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                if key == VK_ESCAPE {
                    self.view.greeting.keys.release();
                } else {
                    self.view.greeting.on_key(key);
                }
                self.redraw();
            }
            WM_CHAR => {
                // Typed text belongs to the AI box that has the keyboard.
                let Some((i, kind)) = ai_providers::active_index(&self.view.ai) else { return None };
                let Some(c) = crate::app::joined(&mut self.half_char, wparam.0 as u16) else { return Some(LRESULT(0)) };
                if c == '\r' {
                    // Enter saves the form being typed in.
                    if let Some(f) = self.view.ai.get_mut(i) {
                        let _ = ai_providers::save(f);
                    }
                } else if let Some(t) = self.view.ai.get_mut(i).and_then(|f| f.field(kind)) {
                    t.on_char(c, self.hwnd);
                }
                self.redraw();
            }
            WM_KEYDOWN | windows::Win32::UI::WindowsAndMessaging::WM_SYSKEYDOWN if self.view.library.capture => {
                if wparam.0 == VK_ESCAPE.0 as usize {
                    self.view.library.capture = false;
                } else if let Some(key) = crate::window::hotkeys::Hotkey::capture(wparam.0 as u16) {
                    self.view.library.capture = false;
                    let c = &self.view.cfg;
                    if [c.voice.hotkey, c.search.key, c.screenshots.key].contains(&key) || (key != c.voice.dictation_key && !key.available(self.hwnd)) {
                        self.view.library.message = Some("Shortcut in use. Choose another.");
                    } else {
                        self.view.library.message = None;
                        self.write("voice", "dictation_key", &toml_string(&key.to_string()));
                    }
                }
                self.redraw();
            }
            WM_KEYDOWN => {
                let Some((i, kind)) = ai_providers::active_index(&self.view.ai) else { return None };
                let key = VIRTUAL_KEY(wparam.0 as u16);
                if key == VK_ESCAPE {
                    ai_providers::release_all(&mut self.view.ai);
                    self.redraw();
                    return Some(LRESULT(0));
                }
                // Arrows, Home, End and Delete go to the box being typed in.
                let used = self.view.ai.get_mut(i).and_then(|f| f.field(kind)).is_some_and(|t| t.on_key(key));
                if used {
                    self.redraw();
                    return Some(LRESULT(0));
                }
                return None;
            }
            WM_LBUTTONDOWN => {
                let at = self.dip(lparam);
                // A finger lost on the way never lifted: start afresh.
                self.finger = None;
                self.view.ptr = Pointer { at: Some(at), down: true };
                // A finger may be scrolling: its tap counts when it lifts.
                if touch::from_finger() && !matches!(self.hit_at(at), Some(Hit::Slider(..))) {
                    self.finger = Some((at, at.1, false));
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.redraw();
                } else {
                    self.on_down(at);
                }
            }
            WM_MOUSEMOVE if self.finger.is_some() => {
                let (x, y) = self.dip(lparam);
                if let Some(((sx, sy), last, moved)) = self.finger.as_mut() {
                    *moved = *moved || touch::is_drag(x - *sx, y - *sy);
                    if *moved {
                        // The page follows the finger, and nothing stays pressed.
                        self.view.scroll -= y - *last;
                        *last = y;
                        self.view.ptr = Pointer::default();
                        self.redraw();
                    }
                }
            }
            WM_LBUTTONUP if self.finger.is_some() => {
                // Taken first: letting go of the mouse sends WM_CAPTURECHANGED
                // straight away, and that clears it.
                let finger = self.finger.take();
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.view.ptr = Pointer::default();
                match finger {
                    Some((at, _, false)) => self.on_down(at),
                    _ => self.redraw(),
                }
            }
            // Taken away (Alt+Tab, a dialog): no button-up follows.
            WM_CAPTURECHANGED => {
                self.finger = None;
                if self.view.drag.is_some() {
                    self.on_drag_end();
                }
            }
            WM_MOUSEMOVE if self.view.drag.is_some() => self.on_drag(self.dip(lparam).0),
            WM_LBUTTONUP if self.view.drag.is_some() => {
                self.on_drag(self.dip(lparam).0);
                self.on_drag_end();
            }
            WM_MOUSEMOVE => self.on_hover(self.dip(lparam), wparam.0 & MK_LBUTTON != 0),
            WM_LBUTTONUP => {
                if self.view.ptr.down {
                    self.view.ptr.down = false;
                    self.redraw();
                }
            }
            WM_MOUSELEAVE => self.on_leave(),
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                self.view.scroll -= delta / 120.0 * WHEEL_STEP;
                self.redraw();
            }
            WM_TIMER if wparam.0 == TIMER_LIBRARY => {
                self.redraw();
                if !crate::voice::downloads::state().busy
                    && !matches!(crate::voice::status(), crate::voice::VoiceStatus::Starting)
                    && (self.view.cfg.voice.enabled || self.view.cfg.voice.dictation) == (crate::voice::status() != crate::voice::VoiceStatus::Off)
                {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_LIBRARY);
                    }
                }
            }
            WM_TIMER if wparam.0 == TIMER_APPS => {
                if !apps::looking() {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_APPS);
                    }
                }
                self.redraw();
            }
            WM_TIMER if wparam.0 == TIMER_SLIDE => {
                let done = self.view.flip.is_none_or(|(.., at)| at.elapsed() >= Duration::from_millis(widgets::SWITCH_MS));
                if done {
                    self.view.flip = None;
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_SLIDE);
                    }
                }
                self.redraw();
            }
            WM_TIMER if wparam.0 == TIMER_CHECK => {
                if feeds::check() != Check::Checking {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_CHECK);
                    }
                }
                self.redraw();
            }
            WM_CLOSE => unsafe {
                self.save_greeting();
                let _ = DestroyWindow(self.hwnd);
            },
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn dip(&self, lparam: LPARAM) -> (f32, f32) {
        let x = (lparam.0 & 0xFFFF) as i16 as f32;
        let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
        (x / self.scale, y / self.scale)
    }

    /// The mouse moved: redraws only when it is over something else now.
    fn on_hover(&mut self, at: (f32, f32), down: bool) {
        if touch::from_finger() {
            return;
        }
        self.track_leave();
        let was = (under(&self.hits, self.view.ptr.at), self.view.ptr.down);
        self.view.ptr = Pointer { at: Some(at), down };
        if (under(&self.hits, self.view.ptr.at), down) != was {
            self.redraw();
        }
    }

    fn on_leave(&mut self) {
        self.tracking = false;
        let was = under(&self.hits, self.view.ptr.at);
        self.view.ptr = Pointer::default();
        if was.is_some() {
            self.redraw();
        }
    }

    /// Asks Windows for WM_MOUSELEAVE, once each time the mouse comes in.
    fn track_leave(&mut self) {
        if self.tracking {
            return;
        }
        let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
        self.tracking = unsafe { TrackMouseEvent(&mut t).is_ok() };
    }

    /// Matches the drawing surface to the client area and redraws.
    fn layout(&mut self) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        let (pw, ph) = ((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32);
        if (pw, ph) != (self.view.size.0 * self.scale, self.view.size.1 * self.scale) || self.view.size.0 == 0.0 {
            if let Err(e) = self.resize(pw, ph) {
                log::debug(&format!("settings resize failed: {e}"));
                return;
            }
            self.view.size = (pw / self.scale, ph / self.scale);
        }
        self.redraw();
    }

    fn resize(&mut self, pw: f32, ph: f32) -> Result<()> {
        self.surface = self.dev.create_surface(pw, ph)?;
        let brush = self.dev.compositor.CreateSurfaceBrushWithSurface(&self.surface)?;
        brush.SetStretch(CompositionStretch::None)?;
        brush.SetHorizontalAlignmentRatio(0.0)?;
        brush.SetVerticalAlignmentRatio(0.0)?;
        self.content.SetBrush(&brush)?;
        self.content.SetSize(Vector2 { x: pw, y: ph })
    }

    /// Slides the switch for `table`.`key` over to `on`.
    fn start_slide(&mut self, table: &'static str, key: &'static str, on: bool) {
        self.view.flip = Some((table, key, on, Instant::now()));
        unsafe {
            SetTimer(Some(self.hwnd), TIMER_SLIDE, SLIDE_FRAME_MS, None);
        }
    }

    fn redraw(&mut self) {
        let theme = Theme { text: faint(255), subtext: faint(0x9E), accent: widgets::accent(), ..Theme::default() };
        let mut hits = Vec::new();
        let surface = self.surface.clone();
        let dwrite = self.dev.dwrite.clone();
        self.view.clamp_scroll();
        let view = &mut self.view;
        let res = draw_on(&surface, &dwrite, &self.text, &theme, self.scale, |p| view.draw(p, &mut hits));
        if let Err(e) = res {
            log::debug(&format!("settings draw failed: {e}"));
        }
        self.hits = hits;
    }

    /// What is under (`x`, `y`): the topmost hit.
    fn hit_at(&self, (x, y): (f32, f32)) -> Option<Hit> {
        self.hits.iter().rev().find(|(r, _)| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h).map(|(_, h)| h.clone())
    }

    fn save_greeting(&mut self) {
        if self.view.greeting.keys.active() {
            self.view.greeting.keys.release();
            let value = crate::welcome::clean(self.view.greeting.text());
            if self.view.cfg.island.greeting != value {
                self.write("island", "greeting", &toml_string(&value));
            }
        }
    }

    fn on_down(&mut self, (x, y): (f32, f32)) {
        let hit = self.hit_at((x, y));
        if !matches!(hit, Some(Hit::Greeting)) { self.save_greeting(); }
        // A press away from the AI boxes takes the keyboard from them.
        if !matches!(hit, Some(Hit::Ai(AiHit::Field(..)))) && ai_providers::active_index(&self.view.ai).is_some() {
            ai_providers::release_all(&mut self.view.ai);
            if hit.is_none() {
                self.redraw();
            }
        }
        let Some(hit) = hit else {
            return;
        };
        self.view.library.capture = false;
        match hit {
            Hit::Greeting => {
                self.view.greeting.keys.focus(self.hwnd);
                self.view.greeting.press(x, y);
                self.redraw();
            }
            Hit::WelcomePreview => crate::welcome::preview(),
            Hit::Model(a) => self.model_action(a),
            Hit::Nav(i) => {
                self.view.library.confirm = None;
                if self.view.pages[i].title == "Voice" && crate::voice::downloads::state().busy {
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_LIBRARY, 200, None);
                    }
                } else {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_LIBRARY);
                    }
                }
                self.view.page = i;
                self.view.scroll = 0.0;
                self.view.apps_said = None;
                if self.view.pages[i].rows.iter().any(|r| matches!(r.control, Control::AiProviders)) {
                    // What was saved elsewhere shows up here too.
                    self.reload_ai();
                }
                if self.view.pages[i].rows.iter().any(|r| matches!(r.control, Control::AiAdd)) {
                    // What was installed since is found too.
                    apps::look_again();
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_APPS, CHECK_MS, None);
                    }
                }
            }
            Hit::Toggle("voice", "dictation", true) if self.view.cfg.voice.dictation_key.trigger().is_none() => {
                self.view.library.message = Some("Choose a dictation shortcut first.");
            }
            Hit::Toggle("voice", key @ ("enabled" | "dictation"), true) if !self.can_enable(key) => {
                self.view.page = self.view.pages.iter().position(|p| p.title == "Voice").unwrap_or(0);
                self.view.scroll = 0.;
                self.view.library.pending = Some(key);
                self.view.library.message = None;
            }
            Hit::Toggle(t, k, on) => {
                self.start_slide(t, k, on);
                if t == "voice" && matches!(k, "enabled" | "dictation") {
                    self.view.library.pending = None;
                    self.view.library.message = None;
                    unsafe {
                        SetTimer(Some(self.hwnd), TIMER_LIBRARY, 350, None);
                    }
                }
                self.write(t, k, &on.to_string());
            }
            Hit::Choice(t, k, v) => self.write(t, k, &toml_string(v)),
            Hit::Panel(name, on) => {
                let list = toggle_panel(&self.view.cfg.panels, name, on);
                if list.is_empty() {
                    // At least one tab stays.
                    self.redraw();
                    return;
                }
                self.start_slide("panels", name, on);
                self.write_all("", &[("panels", &toml_array(&list)), ("panels_version", &config::PANELS_VERSION.to_string())]);
            }
            Hit::Coat(kind, color) => self.write_all("island", &[("pet_kind", &toml_string(kind)), ("pet_color", &toml_string(color))]),
            Hit::Theme(name) => self.write("", "theme", &toml_string(&name)),
            Hit::Language(code) => self.write("general", "language", &toml_string(code)),
            Hit::Unmute(app) => {
                let list: Vec<String> = self.view.cfg.notifications.muted_apps.iter().filter(|a| **a != app).cloned().collect();
                self.write("notifications", "muted_apps", &toml_array(&list));
            }
            Hit::Unskip(app) => {
                let list: Vec<String> = self.view.cfg.clipboard.skip_apps.iter().filter(|a| **a != app).cloned().collect();
                self.write("clipboard", "skip_apps", &toml_array(&list));
            }
            Hit::OpenData => shell_open(&config::data_dir().to_string_lossy()),
            Hit::OpenConfig => shell_open(&config::config_path().to_string_lossy()),
            Hit::Project => shell_open(crate::update::PAGE),
            Hit::CheckUpdate => crate::update::check_now(),
            Hit::InstallUpdate => crate::update::ask_install(),
            Hit::Slider(i, track) => {
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.view.drag = Some((i, track, 0.0));
                self.on_drag(x);
                return;
            }
            Hit::Cal(h) => self.on_calendar(h),
            Hit::Apps(h) => self.on_apps(h),
            Hit::Ai(h) => self.on_ai(h, (x, y)),
        }
        self.redraw();
    }

    fn on_ai(&mut self, h: AiHit, at: (f32, f32)) {
        match h {
            AiHit::Field(i, kind) => {
                // Only one box at a time holds the keyboard.
                ai_providers::release_all(&mut self.view.ai);
                if let Some(t) = self.view.ai.get_mut(i).and_then(|f| f.field(kind)) {
                    t.keys.focus(self.hwnd);
                    t.press(at.0, at.1);
                }
            }
            AiHit::Save(i) => {
                if let Some(f) = self.view.ai.get_mut(i) {
                    let _ = ai_providers::save(f);
                }
            }
            AiHit::Remove(i) => {
                if let Some(f) = self.view.ai.get_mut(i) {
                    let _ = ai_providers::remove(f);
                }
            }
        }
    }

    /// Reads the AI forms again from disk, unless that would lose edits.
    fn reload_ai(&mut self) {
        if ai_providers::active_index(&self.view.ai).is_some() || ai_providers::dirty(&self.view.ai) {
            return;
        }
        let said: Vec<Option<&'static str>> = self.view.ai.iter().map(|f| f.status).collect();
        self.view.ai = ai_providers::load_forms();
        // The forms keep their order, so each keeps its last word.
        for (f, s) in self.view.ai.iter_mut().zip(said) {
            f.status = s;
        }
    }

    fn can_enable(&self, key: &str) -> bool {
        let cfg = &self.view.cfg.voice;
        if let Some(i) = crate::voice::catalog::index(&cfg.model) {
            return crate::voice::downloads::installed(i);
        }
        let paths = crate::voice::sherpa::SherpaPaths::from_config(cfg);
        if key == "dictation" {
            let root = paths.dll_path().parent().unwrap().join("whisper");
            return root.join(crate::voice::whisper::SMALL).is_file() && root.join("eva-whisper.exe").is_file();
        }
        paths.validate().is_ok()
    }

    fn model_action(&mut self, a: super::voice::Action) {
        use super::voice::Action::*;
        use crate::voice::{catalog, downloads};
        let prior = self.view.library.confirm.take();
        self.view.library.message = None;
        match a {
            Skip => unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            RecordKey => {
                self.view.library.capture = true;
            }
            Setup => {
                let i = catalog::index(&self.view.cfg.voice.model).unwrap_or_else(|| (0..catalog::IDS.len()).find(|&i| downloads::installed(i)).unwrap_or(0));
                if !downloads::state().busy {
                    self.model_action(Download(i));
                } else {
                    self.view.library.pending = None;
                    self.view.library.message = Some("A download is running. Choose Use when it finishes.");
                }
            }
            Download(i) => {
                let enable = self.view.library.pending.take().or_else(|| self.view.library.offer.then_some("enabled"));
                self.view.library.offer = false;
                downloads::start(i, enable);
                self.view.scroll = 230.;
                self.view.clamp_scroll();
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_LIBRARY, 200, None);
                }
            }
            Pause => downloads::pause(),
            Cancel => downloads::cancel(),
            Remove(i) => self.view.library.confirm = Some(i),
            Delete(i) if prior == Some(i) => {
                let v = &self.view.cfg.voice;
                self.view.library.message = Some(if (v.enabled || v.dictation) && v.model == catalog::IDS[i] {
                    "Disable voice before deleting the active model."
                } else {
                    downloads::delete(i).err().unwrap_or("Model deleted.")
                });
            }
            Use(i) if downloads::installed(i) => {
                self.view.library.offer = false;
                let key = self.view.library.pending.take().unwrap_or(if self.view.cfg.voice.dictation && !self.view.cfg.voice.enabled {
                    "dictation"
                } else {
                    "enabled"
                });
                self.write_all("voice", &[("model", &toml_string(catalog::IDS[i])), (key, "true")]);
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_LIBRARY, 350, None);
                }
                if self.view.library.message.is_none() {
                    self.view.library.message = Some("Model selected.");
                }
            }
            Legacy => self.write_all("voice", &[("model", "\"bundled\""), ("enabled", "true")]),
            _ => {}
        }
    }

    fn on_apps(&mut self, h: AppsHit) {
        let cfg = &self.view.cfg;
        let add = |w: &mut Self, new: config::AiApp| match apps::apps_after_adding(&w.view.cfg, new) {
            Some(list) => {
                w.write("ai", "apps", &crate::ai::apps_toml(&list));
                w.view.apps_said = None;
            }
            None => w.view.apps_said = Some(k!("It is in the AI tab already.")),
        };
        match h {
            AppsHit::Show(id, show) => {
                if let Some(list) = apps::hidden_after(cfg, id, show) {
                    self.write("ai", "hidden", &toml_array(&list));
                }
            }
            AppsHit::Remove(i) => {
                let list: Vec<config::AiApp> = cfg.ai.apps.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, a)| a.clone()).collect();
                self.write("ai", "apps", &crate::ai::apps_toml(&list));
            }
            AppsHit::Add(new) => add(self, new),
            AppsHit::Paste => {
                // Only on a press: the clipboard is read once and not kept.
                let text = crate::clipboard::watch::read_text(self.hwnd).unwrap_or_default();
                match crate::ai::from_paste(&text) {
                    Some(new) => add(self, new),
                    None => self.view.apps_said = Some(k!("The clipboard has no link or program path.")),
                }
            }
            AppsHit::Player(id) => self.write("music", "player", &toml_string(&id)),
        }
    }

    fn on_calendar(&mut self, h: CalHit) {
        match h {
            CalHit::Provider(i) => self.view.provider = i,
            CalHit::Open(i) => shell_open(PROVIDERS[i.min(PROVIDERS.len() - 1)].page),
            CalHit::Paste => {
                // Only on a press: the clipboard is read once and not kept.
                let text = crate::clipboard::watch::read_text(self.hwnd).unwrap_or_default();
                feeds::add(&text);
                unsafe {
                    SetTimer(Some(self.hwnd), TIMER_CHECK, CHECK_MS, None);
                }
            }
            CalHit::Remove(i) => feeds::remove(i),
        }
    }

    fn on_drag(&mut self, x: f32) {
        let Some((i, track, _)) = self.view.drag else { return };
        let Some((_, _, min, max, step)) = self.view.slider_of(i) else { return };
        let v = slider_value((x - track.x) / track.w, min, max, step);
        self.view.drag = Some((i, track, v));
        self.redraw();
    }

    fn on_drag_end(&mut self) {
        // Taken before letting go, which runs WM_CAPTURECHANGED at once.
        let drag = self.view.drag.take();
        unsafe {
            let _ = ReleaseCapture();
        }
        // A finger leaves nothing under it to light up.
        self.view.ptr = if touch::from_finger() { Pointer::default() } else { Pointer { down: false, ..self.view.ptr } };
        let Some((i, _, v)) = drag else { return };
        if let Some((t, k, _, _, step)) = self.view.slider_of(i) {
            self.write(t, k, &slider_toml(v, step));
        }
        self.redraw();
    }

    /// Sets one key in config.toml (the island reloads it by itself).
    fn write(&mut self, table: &str, key: &str, value: &str) {
        self.write_all(table, &[(key, value)]);
    }

    /// The title bar, in the current language.
    fn retitle(&self) {
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(tr("Holmbar Settings")));
        }
    }

    fn write_all(&mut self, table: &str, keys: &[(&str, &str)]) {
        match super::edit::save_keys(table, keys) {
            Ok(c) => {
                // The words change at once; the island follows when it reads the file.
                if crate::i18n::apply(&c.general.language) {
                    self.retitle();
                }
                self.view.cfg = c;
                if table == "general" {
                    glass(self.hwnd, &self.view.cfg.general.panel_theme);
                }
            }
            Err(_) => {
                if table == "voice" {
                    self.view.library.message = Some("Can't save settings. Check the data folder permissions.");
                }
                log::debug("settings: failed to save preferences");
            }
        }
    }
}

impl View {
    fn draw(&mut self, p: &mut Painter, hits: &mut Vec<(RectF, Hit)>) {
        let (w, h) = self.size;
        background(p, w, h);

        p.round_rect(RectF { x: SIDEBAR_W, y: 0., w: 1., h }, 0., faint(18));
        self.draw_sidebar(p, hits);
        self.draw_page(p, RectF { x: SIDEBAR_W, y: 0.0, w: w - SIDEBAR_W, h }, hits);
    }

    fn draw_sidebar(&self, p: &mut Painter, hits: &mut Vec<(RectF, Hit)>) {
        draw_brand(p);
        let step = NAV_STEP.min((self.size.1 - NAV_TOP - 8.) / self.pages.len() as f32);
        for (i, page) in self.pages.iter().enumerate() {
            let r = RectF { x: NAV_X, y: NAV_TOP + i as f32 * step, w: SIDEBAR_W - 2.0 * NAV_X, h: NAV_H.min(step - 2.) };
            self.draw_nav(p, r, page, i == self.page);
            hits.push((r, Hit::Nav(i)));
        }
    }

    /// One page in the sidebar: its icon in its colour and its name, on a
    /// lighter layer with the accent's bar beside it when chosen.
    fn draw_nav(&self, p: &mut Painter, r: RectF, page: &Page, on: bool) {
        nav_item(p, r, self.ptr.look(r), on, page.colour, page.glyph, tr(page.title));
    }

    fn row_height(&self, r: &Row) -> f32 {
        row_height(r, self.content_w(), &self.cfg)
    }

    /// How wide the page's cards are.
    fn content_w(&self) -> f32 {
        (self.size.0 - SIDEBAR_W - 2.0 * PAD).min(CONTENT_MAX_W)
    }

    /// The preview's height and the gap under it, on the page that has one
    /// (the one with the themes).
    fn preview_room(page: &Page) -> f32 {
        if page.rows.iter().any(|r| matches!(r.control, Control::Themes)) { PREVIEW_H + CARD_GAP } else { 0.0 }
    }

    /// How tall each row of the page is.
    fn row_heights(&self) -> Vec<f32> {
        self.pages[self.page].rows.iter().map(|r| self.row_height(r)).collect()
    }

    /// Keeps the page's scroll within its content.
    fn clamp_scroll(&mut self) {
        let page = &self.pages[self.page];
        let (_, rows) = stack(&self.row_heights(), &cards(&page.rows));
        let total = Self::preview_room(page) + rows;
        let view_h = self.size.1 - TOP;
        self.scroll = self.scroll.clamp(0.0, (total - view_h + BOTTOM_ROOM).max(0.0));
    }

    fn draw_page(&mut self, p: &mut Painter, area: RectF, hits: &mut Vec<(RectF, Hit)>) {
        let (x, w) = (area.x + PAD, self.content_w());
        let page = &self.pages[self.page];
        draw_head(p, page, x, w, page.title == "Voice" && self.library.has_banner());
        let voice = page.title == "Voice";
        let view = RectF { x: area.x, y: TOP, w: area.w, h: area.h - TOP };
        if self.scroll > 0.0 {
            // A fine line where the cards slide under the title.
            widgets::hairline(p, area.x, TOP - 1.0, area.w);
        }
        p.push_clip(view);
        let mut y = TOP - self.scroll;
        let room = Self::preview_room(&self.pages[self.page]);
        if room > 0.0 {
            self.draw_preview(p, RectF { x, y, w, h: PREVIEW_H });
            y += room;
        }
        let heights = self.row_heights();
        let groups = cards(&self.pages[self.page].rows);
        let (ys, _) = stack(&heights, &groups);
        let shows = |r: RectF| r.y + r.h > view.y && r.y < view.y + view.h;
        for g in groups {
            let last = g.end - 1;
            for i in g.clone() {
                let r = RectF { x, y: y + ys[i], w, h: heights[i] };
                if !shows(r) {
                    continue;
                }
                // Each setting on a card of its own, a little apart.
                let c = row_card(r, i == g.start, i == last);
                widgets::card(p, c);
                let row = self.pages[self.page].rows[i];
                if row.control.flips() {
                    widgets::card_lit(p, c, self.ptr.look(r));
                }
                self.draw_row(p, r, i, &row, hits);
            }
        }
        p.pop_clip();
        hits.retain(|(r, h)| matches!(h, Hit::Nav(_)) || shows(*r));
        if voice {
            self.library.banner(p, x, w, |r, a| hits.push((r, Hit::Model(a))));
        }
    }

    /// The island as it will look: closed and open, in the current theme.
    fn draw_preview(&self, p: &mut Painter, r: RectF) {
        widgets::card(p, r);
        let theme = self.cfg.active_theme();
        // Preview a drag without rewriting the config on every mouse move.
        let mut preview = self.cfg.island.clone();
        if let Some((row, _, v)) = self.drag {
            if let Some(("island", key, ..)) = self.slider_of(row) {
                match key {
                    "collapsed_w" => preview.collapsed_w = v,
                    "collapsed_h" => preview.collapsed_h = v,
                    "expanded_w" => preview.expanded_w = v,
                    "expanded_h" => preview.expanded_h = v,
                    "radius_collapsed" => preview.radius_collapsed = v,
                    "radius_expanded" => preview.radius_expanded = v,
                    "clock_size" => preview.clock_size = v,
                    "top_offset" => preview.top_offset = v,
                    _ => {}
                }
            }
        }
        let isl = &preview;
        let gap = if isl.shape == crate::config::Shape::Floating { isl.top_offset } else { 0. };
        let fill = Rgba(theme.tint.0, theme.tint.1, theme.tint.2, theme.tint.3.max(0xC0));
        use crate::layout::{SizeClass, corner_radius, island_size_dip, shoulder_dip};
        let (w, h) = island_size_dip(isl, SizeClass::Idle);
        let cw = (w - 2. * shoulder_dip(isl, SizeClass::Idle)).min(r.w / 2.0 - 40.0);
        let closed = RectF { x: r.x + r.w * 0.25 - cw / 2.0, y: r.y + (r.h - h) / 2. + gap * 0.5, w: cw, h };
        let radius = corner_radius(isl, SizeClass::Idle, 1.);
        p.round_rect(closed, radius, if isl.solid { Rgba(fill.0, fill.1, fill.2, 255) } else { fill });
        p.round_rect_stroke(closed, radius, 1., faint(88));
        if isl.eyes {
            let mut eyes = crate::eyes::Eyes::default();
            eyes.update(150, 0., 0.);
            eyes.draw(p, closed, crate::eyes::color(&isl.eye_color), theme.tint);
        } else {
            p.circle(closed.x + closed.w - 18.0, closed.y + closed.h / 2.0, 3.5, theme.accent);
        }
        if !isl.time_on_taskbar() {
            let clock = if isl.eyes { crate::eyes::clock(closed, isl.time_position == "left") } else { closed };
            p.text("10:08", clock, &TextStyle { size: 12. * isl.clock_scale(), weight: 600, color: theme.text, align: Align::Center, ..Default::default() });
        }
        // A fixed reference scale lets both open dimensions change independently.
        let k = ((r.h - 16.) / 400.).min((r.w * 0.5 - 24.) / 800.);
        let open = RectF { w: isl.expanded_w * k, h: isl.expanded_h * k, x: r.x + r.w * 0.75 - isl.expanded_w * k / 2.0, y: r.y + (r.h - isl.expanded_h * k) / 2. + gap * k };
        p.round_rect(open, isl.radius_expanded * k, fill);
        p.round_rect_stroke(open, isl.radius_expanded * k, 1., faint(88));
        let st = TextStyle { size: 11.0, align: Align::Center, ..TextStyle::default() };
        p.text(&format!("{} · {} · {}", tr("Music"), tr("Tasks"), tr("Clipboard")), RectF { y: open.y + 8.0, h: 16.0, ..open }, &TextStyle { color: theme.text, ..st });
        p.progress(RectF { x: open.x + 16.0, y: open.y + open.h - 22.0, w: open.w - 32.0, h: 4.0 }, 0.4, theme.accent);
    }

    /// How wide a row's control is, so its words stop short of it.
    fn control_w(&self, p: &Painter, row: &Row) -> f32 {
        match &row.control {
            Control::Toggle { .. } | Control::Panel(_) => {
                let st = TextStyle { size: 14.0, ..TextStyle::default() };
                let words = p.text_width(tr("On"), &st).max(p.text_width(tr("Off"), &st)).ceil();
                widgets::SWITCH_W + widgets::SWITCH_WORDS_GAP + words
            }
            Control::Greeting => 305.,
            Control::Choice { key: "eye_color" | "greeting_color", .. } => 231.,
            Control::Choice { key: "dictation_key", .. } => 200.,
            Control::Choice { options, .. } => widgets::segments_width(p, &labels(options)),
            Control::Slider { .. } => SLIDER_W + VALUE_W,
            _ => 0.0,
        }
    }

    /// How far on the switch for `table`.`key` is drawn, from 0 to 1: `on`,
    /// unless it was just flipped there and is still sliding.
    fn slid(&self, table: &str, key: &str, on: bool) -> f32 {
        let settled = if on { 1.0 } else { 0.0 };
        match self.flip {
            Some((t, k, to, at)) if t == table && k == key && to == on => {
                let s = widgets::slide(at.elapsed().as_millis() as u64);
                if on { s } else { 1.0 - s }
            }
            _ => settled,
        }
    }

    fn draw_row(&mut self, p: &mut Painter, r: RectF, i: usize, row: &Row, hits: &mut Vec<(RectF, Hit)>) {
        // A switch's whole card is pressed to flip it, so the whole card lights up.
        let look = if row.control.flips() { self.ptr.look(r) } else { Look::Idle };
        self.draw_label(p, r, row);
        let cy = r.y + r.h / 2.0;
        let right = r.x + r.w - INSET;
        match &row.control {
            Control::Toggle { table, key, get } => {
                let on = get(&self.cfg);
                widgets::switch_at(p, right, cy, self.slid(table, key, on), look);
                widgets::switch_words(p, right, cy, tr(if on { "On" } else { "Off" }));
                hits.push((r, Hit::Toggle(table, key, !on)));
            }
            Control::Panel(name) => {
                let on = self.cfg.panels.iter().any(|p| p == name);
                widgets::switch_at(p, right, cy, self.slid("panels", name, on), look);
                widgets::switch_words(p, right, cy, tr(if on { "On" } else { "Off" }));
                hits.push((r, Hit::Panel(name, !on)));
            }
            Control::Greeting => {
                let field = &mut self.greeting;
                if !field.keys.active() {
                    let name = crate::welcome::clean(&self.cfg.island.greeting);
                    field.set_one_line(true);
                    if field.text() != name { field.set(&name); }
                }
                let b = RectF { x: right - 305., y: cy - 16., w: 207., h: 32. };
                p.round_rect(b, 6., faint(20));
                if field.keys.active() { p.round_rect_stroke(b, 6., 1., widgets::accent()); }
                field.draw(p, RectF { x: b.x + 8., y: b.y + 4., w: b.w - 16., h: 24. }, "Optional name", 13.);
                hits.push((b, Hit::Greeting));
                let button = widgets::button(p, &self.ptr, right - 89., cy - 15., "Preview");
                hits.push((button, Hit::WelcomePreview));
            }
            Control::Choice { key: key @ ("eye_color" | "greeting_color"), options, get, .. } => {
                for (i, &(value, _)) in options.iter().enumerate() {
                    let cx = right - 15. - (6 - i) as f32 * 33.;
                    let b = RectF { x: cx - 14., y: cy - 14., w: 28., h: 28. };
                    p.circle(cx, cy, 11., Rgba(12, 12, 12, 255));
                    p.circle(cx, cy, 8., crate::eyes::color(value));
                    if get(&self.cfg) == value {
                        p.round_rect_stroke(b, 14., 2., widgets::accent());
                    }
                    hits.push((b, Hit::Choice("island", key, value)));
                }
            }
            Control::Choice { key: "dictation_key", .. } => {
                let b = RectF { x: right - 200., y: cy - 16., w: 200., h: 32. };
                p.round_rect(b, 6., faint(20));
                let name = if self.library.capture { "Press keys…".to_string() } else { self.cfg.voice.dictation_key.to_string() };
                p.text(&name, b, &TextStyle { size: 13., align: crate::ui::painter::Align::Center, color: faint(255), ..Default::default() });
                hits.push((b, Hit::Model(super::voice::Action::RecordKey)));
            }
            Control::Choice { table, key, options, get } => {
                let names = labels(options);
                // An unset preference follows Windows until the user makes a choice.
                let cur = match (*key, get(&self.cfg)) {
                    ("panel_theme", "") if widgets::light() => "light",
                    ("panel_theme", "") => "dark",
                    (_, value) => value,
                };
                let chosen = options.iter().position(|(v, _)| *v == cur);
                let x = right - widgets::segments_width(p, &names);
                let segs = widgets::segments(p, &self.ptr, x, cy, &names, chosen);
                hits.extend(segs.into_iter().zip(options.iter()).map(|(s, (v, _))| (s, Hit::Choice(table, key, v))));
            }
            Control::Slider { .. } => self.draw_slider(p, right, cy, i, row, hits),
            Control::Models => self.library.draw(p, r, &self.cfg, &self.ptr, |rect, a| hits.push((rect, Hit::Model(a)))),
            Control::Pets => self.draw_pets(p, r, hits),
            Control::Themes => self.draw_themes(p, r, hits),
            Control::Muted => {
                let hint = tr("None. Use the bell-off button on a notification to mute its app.");
                self.draw_chips(p, r, &self.cfg.notifications.muted_apps, hint, Hit::Unmute, hits);
            }
            Control::Skipped => {
                let hint = tr("None. Use the button on a clipboard item to skip its app.");
                self.draw_chips(p, r, &self.cfg.clipboard.skip_apps, hint, Hit::Unskip, hits);
            }
            Control::DataFolder => draw_data(p, &self.ptr, r, hits),
            Control::Updates => draw_updates(p, &self.ptr, r, &crate::update::status(), hits),
            Control::Language => self.draw_languages(p, r, hits),
            Control::Calendars => {
                let mut cal = Vec::new();
                calendars::draw(p, &self.ptr, r, self.provider, &mut cal);
                hits.extend(cal.into_iter().map(|(r, h)| (r, Hit::Cal(h))));
            }
            Control::AiProviders => {
                let mut got = Vec::new();
                ai_providers::draw(p, &self.ptr, r, &mut self.ai, &mut got);
                hits.extend(got.into_iter().map(|(r, h)| (r, Hit::Ai(h))));
            }
            Control::AiAssistants | Control::AiAdd | Control::Player => {
                let mut got = Vec::new();
                match row.control {
                    Control::AiAssistants => apps::draw_assistants(p, &self.ptr, r, &self.cfg, &mut got),
                    Control::AiAdd => apps::draw_add(p, &self.ptr, r, &self.cfg, self.apps_said.map(tr), &mut got),
                    _ => apps::draw_player(p, &self.ptr, r, &self.cfg, &mut got),
                }
                hits.extend(got.into_iter().map(|(r, h)| (r, Hit::Apps(h))));
            }
        }
    }

    /// The row's name, and what it does under it; a block's sit at its top.
    fn draw_label(&self, p: &mut Painter, r: RectF, row: &Row) {
        let room = self.control_w(p, row);
        let w = r.w - 2.0 * INSET - if room > 0.0 { room + 16.0 } else { 0.0 };
        let has_desc = !row.desc.is_empty();
        let top = if row.control.is_block() || has_desc { r.y + 12.0 } else { r.y + (r.h - 20.0) / 2.0 };
        let label = TextStyle { size: 14.0, color: faint(255), ..TextStyle::default() };
        p.text(tr(row.label), RectF { x: r.x + INSET, y: top, w, h: 20.0 }, &label);
        if has_desc {
            let d = TextStyle { size: 12.0, color: faint(0xA8), ..TextStyle::default() };
            let live = if matches!(row.control, Control::Toggle { table: "voice", key: "enabled", .. }) {
                let status = if !self.cfg.voice.enabled {
                    tr("Off").to_string()
                } else {
                    match crate::voice::status() {
                        crate::voice::VoiceStatus::Off => tr("Off").to_string(),
                        crate::voice::VoiceStatus::Starting => tr("Starting…").to_string(),
                        crate::voice::VoiceStatus::Ready => tr("Listening for Hey Eva").to_string(),
                        crate::voice::VoiceStatus::Listening => tr("Listening…").to_string(),
                        crate::voice::VoiceStatus::Processing => tr("Processing command").to_string(),
                        crate::voice::VoiceStatus::Trouble(msg) => msg,
                    }
                };
                Some(format!("{status} · {}", tr(row.desc)))
            } else {
                None
            };
            p.text(live.as_deref().unwrap_or_else(|| tr(row.desc)), RectF { x: r.x + INSET, y: top + 21.0, w, h: 18.0 }, &d);
        }
    }

    fn draw_slider(&self, p: &mut Painter, right: f32, cy: f32, i: usize, row: &Row, hits: &mut Vec<(RectF, Hit)>) {
        let Control::Slider { min, max, step, unit, get, .. } = &row.control else { return };
        let dragged = matches!(self.drag, Some((di, _, _)) if di == i);
        let v = match self.drag {
            Some((di, _, dv)) if di == i => dv,
            _ => get(&self.cfg),
        };
        let track = RectF { x: right - SLIDER_W, y: cy - 10.0, w: SLIDER_W, h: 20.0 };
        let hit = RectF { x: track.x - 10.0, y: cy - 14.0, w: track.w + 20.0, h: 28.0 };
        let look = if dragged { Look::Pressed } else { self.ptr.look(hit) };
        widgets::slider(p, track, (v - min) / (max - min), look);
        let st = TextStyle { size: 12.0, color: faint(0xC8), align: Align::Right, mono: true, ..TextStyle::default() };
        p.text(&format!("{}{unit}", slider_toml(v, *step)), RectF { x: track.x - VALUE_W, y: cy - 9.0, w: VALUE_W - 16.0, h: 18.0 }, &st);
        hits.push((hit, Hit::Slider(i, track)));
    }

    fn draw_pets(&self, p: &mut Painter, r: RectF, hits: &mut Vec<(RectF, Hit)>) {
        use crate::pets::*;
        let cfg = &self.cfg.island;
        let n = pet_columns(r.w);
        let pitch = (r.w - 2. * INSET) / n as f32;
        let style = TextStyle { size: 12., weight: 600, color: faint(255), align: Align::Center, ..Default::default() };
        for (i, b) in BREEDS.iter().enumerate() {
            let tile = RectF {
                x: r.x + INSET + (i % n) as f32 * pitch + 3.,
                y: r.y + 58. + (i / n) as f32 * 106.,
                w: pitch - 6.,
                h: 99.,
            };
            let on = b.name == chosen(cfg).name;
            let mid = tile.x + tile.w / 2.;
            let look = self.ptr.look(tile);
            p.round_rect(tile, 10., lit(if on { 0x25 } else { 0x0B }, look));
            if on {
                p.round_rect_stroke(tile, 10., 1.6, widgets::accent());
            }
            b.preview(p, mid, tile.y + 50., color(cfg));
            p.text(
                b.name,
                RectF {
                    y: tile.y + 51.,
                    h: 18.,
                    ..tile
                },
                &style,
            );
            hits.push((RectF { h: 70., ..tile }, Hit::Choice("island", "pet_kind", b.name)));
            for (j, key) in COLORS.iter().enumerate() {
                let x = mid + (j as f32 - 1.) * 23.;
                let y = tile.y + 83.;
                if on && color(cfg) == j {
                    p.circle(x, y, 8.5, WHITE);
                    p.circle(x, y, 7., Rgba(32, 32, 32, 255));
                }
                p.circle(x, y, 5.8, b.coat(j));
                hits.push((
                    RectF {
                        x: x - 11.,
                        y: y - 11.,
                        w: 22.,
                        h: 22.,
                    },
                    Hit::Coat(b.name, key),
                ));
            }
        }
    }

    fn draw_themes(&self, p: &mut Painter, r: RectF, hits: &mut Vec<(RectF, Hit)>) {
        let in_row = themes_in_row(r.w);
        for (i, name) in self.cfg.theme_names().into_iter().enumerate() {
            let Some(t) = self.cfg.themes.get(name) else { continue };
            let x = r.x + INSET + (i % in_row) as f32 * (SWATCH_W + SWATCH_GAP);
            let card = RectF { x, y: r.y + 60.0 + (i / in_row) as f32 * SWATCH_STEP, w: SWATCH_W, h: 62.0 };
            let look = self.ptr.look(card);
            let ring = RectF { x: card.x - 3.5, y: card.y - 3.5, w: card.w + 7.0, h: card.h + 7.0 };
            if *name == self.cfg.theme {
                p.round_rect_stroke(ring, R_CARD + 2.0, 2.0, widgets::accent());
            } else if look != Look::Idle {
                p.round_rect_stroke(ring, R_CARD + 2.0, 1.5, lit(0x40, look));
            }
            let fill = Rgba(t.tint.0, t.tint.1, t.tint.2, t.tint.3.max(0xD0));
            p.round_rect(card, R_CARD - 1.0, fill);
            p.sheen(card, R_CARD - 1.0, WHITE, 0x14);
            p.round_rect_stroke(card, R_CARD - 1.0, 1.0, faint(0x18));
            p.round_rect(RectF { x: card.x + 14.0, y: card.y + 14.0, w: 44.0, h: 10.0 }, 5.0, Rgba(t.text.0, t.text.1, t.text.2, 0xE0));
            p.circle(card.x + card.w - 18.0, card.y + 19.0, 5.0, t.accent);
            let st = TextStyle { size: 12.0, weight: 600, color: t.text, ..TextStyle::default() };
            p.text(&theme_name(name), RectF { x: card.x + 14.0, y: card.y + 34.0, w: card.w - 20.0, h: 18.0 }, &st);
            if look == Look::Pressed {
                p.round_rect(card, R_CARD - 1.0, Rgba(0, 0, 0, 0x30));
            }
            hits.push((card, Hit::Theme(name.to_string())));
        }
    }

    /// Every language as a chip; "Same as Windows" says which one that is.
    fn draw_languages(&self, p: &mut Painter, r: RectF, hits: &mut Vec<(RectF, Hit)>) {
        let in_row = languages_in_row(r.w);
        // The chips share the card's width.
        let w = (r.w - 2.0 * INSET - (in_row - 1) as f32 * LANG_GAP) / in_row as f32;
        let chosen = chosen_language(&self.cfg.general.language);
        for (i, (code, name)) in languages().into_iter().enumerate() {
            let x = r.x + INSET + (i % in_row) as f32 * (w + LANG_GAP);
            let chip = RectF { x, y: r.y + LANG_TOP + (i / in_row) as f32 * LANG_STEP, w, h: LANG_H };
            let system = code == crate::i18n::SYSTEM;
            let sub = system.then(|| crate::i18n::windows_lang().native_name());
            widgets::chip(p, &self.ptr, chip, if system { tr(name) } else { name }, sub, code == chosen);
            hits.push((chip, Hit::Language(code)));
        }
    }

    /// A list of apps as chips, each with × to take it off; `hint` when empty.
    fn draw_chips(&self, p: &mut Painter, r: RectF, list: &[String], hint: &str, off: fn(String) -> Hit, hits: &mut Vec<(RectF, Hit)>) {
        let y = r.y + 58.0;
        if list.is_empty() {
            let st = TextStyle { size: 12.0, color: faint(0x80), ..TextStyle::default() };
            p.text(hint, RectF { x: r.x + INSET, y, w: r.w - 2.0 * INSET, h: 20.0 }, &st);
            return;
        }
        let st = TextStyle { size: 12.0, color: faint(255), ..TextStyle::default() };
        let mut x = r.x + INSET;
        for app in list {
            let w = p.text_width(app, &st).ceil() + 40.0;
            let chip = RectF { x, y, w, h: 28.0 };
            p.round_rect(chip, R_CONTROL, faint(0x14));
            p.round_rect_stroke(chip, R_CONTROL, 1.0, faint(0x14));
            p.text(app, RectF { x: chip.x + 12.0, w: chip.w - 34.0, ..chip }, &st);
            let x_btn = RectF { x: chip.x + chip.w - 26.0, w: 24.0, ..chip };
            widgets::cross(p, &self.ptr, x_btn, 9.0);
            hits.push((x_btn, off(app.clone())));
            x += w + 8.0;
        }
    }

    fn slider_of(&self, i: usize) -> Option<(&'static str, &'static str, f32, f32, f32)> {
        match self.pages[self.page].rows.get(i)?.control {
            Control::Slider { table, key, min, max, step, .. } => Some((table, key, min, max, step)),
            _ => None,
        }
    }
}

/// A tiny island as the logo, the app's name and "Settings".
/// A sidebar line, as Windows' navigation draws it: lit under the pointer;
/// when chosen, on a lighter layer with a short accent bar at its start.
fn nav_item(p: &mut Painter, r: RectF, look: Look, on: bool, _colour: Rgba, glyph: char, name: &str) {
    let fill = match (on, look) {
        (true, Look::Pressed) | (false, Look::Hover) => 0x0A,
        (true, _) => 0x0F,
        (false, Look::Pressed) => 0x06,
        (false, Look::Idle) => 0x00,
    };
    if fill > 0 {
        p.round_rect(r, R_CONTROL, faint(fill));
    }
    if on {
        let bar = RectF { x: r.x, y: r.y + (r.h - NAV_BAR_H) / 2.0, w: NAV_BAR_W, h: NAV_BAR_H };
        p.round_rect(bar, NAV_BAR_W / 2.0, widgets::accent());
    }
    p.icon(glyph, RectF { x: r.x + 14., w: NAV_ICON, ..r }, NAV_ICON, faint(if on { 255 } else { 195 }));
    let st = TextStyle { size: 14.0, color: faint(255), ..TextStyle::default() };
    p.text(name, RectF { x: r.x + 44.0, w: r.w - 50.0, ..r }, &st);
}

/// The app's name over "Settings", beside its logo.
fn draw_brand(p: &mut Painter) {
    p.holmbar_logo(RectF { x: 18.0, y: 24.0, w: 30.0, h: 30.0 });
    let title = TextStyle { size: 14.0, weight: 600, color: faint(255), ..TextStyle::default() };
    p.text("Holmbar", RectF { x: 56.0, y: 22.0, w: 160.0, h: 20.0 }, &title);
    let sub = TextStyle { size: 12.0, color: faint(0xA8), ..TextStyle::default() };
    p.text(tr("Settings"), RectF { x: 56.0, y: 41.0, w: 160.0, h: 16.0 }, &sub);
}

/// The page's title, large as Windows' Settings has it, with its one line under it.
fn draw_head(p: &mut Painter, page: &Page, x: f32, w: f32, banner: bool) {
    let title = TextStyle { size: 28.0, weight: 600, color: faint(255), ..TextStyle::default() };
    p.text(tr(page.title), RectF { x, y: TITLE_Y, w, h: 38.0 }, &title);
    let sub = TextStyle { size: 13.0, color: faint(0xA8), ..TextStyle::default() };
    if banner {
        return;
    }
    p.text(tr(page.subtitle), RectF { x, y: SUBTITLE_Y, w, h: 20.0 }, &sub);
}

/// Between two settings' cards in a group.
const ROW_GAP: f32 = 4.0;

/// A row's card: its rect, a little in from the next row on each side it has one.
fn row_card(r: RectF, first: bool, last: bool) -> RectF {
    let top = if first { 0.0 } else { ROW_GAP / 2.0 };
    let bottom = if last { 0.0 } else { ROW_GAP / 2.0 };
    RectF { y: r.y + top, h: r.h - top - bottom, ..r }
}

/// A row: without a description, and with one.
const ROW_H: f32 = 50.0;
const ROW_DESC_H: f32 = 64.0;

/// A slider's track, and the room for its value to its left.
const SLIDER_W: f32 = 220.0;
const VALUE_W: f32 = 80.0;

/// Theme cards.
const SWATCH_W: f32 = 104.0;
const SWATCH_GAP: f32 = 14.0;
const SWATCH_STEP: f32 = 76.0;

/// Language chips: from the row's top to the first, their least width and
/// their height, and the step from one line of them to the next.
const LANG_TOP: f32 = 60.0;
const LANG_W: f32 = 130.0;
const LANG_H: f32 = 42.0;
const LANG_GAP: f32 = 10.0;
const LANG_STEP: f32 = LANG_H + LANG_GAP;

fn languages_in_row(w: f32) -> usize {
    ((w - 2.0 * INSET + LANG_GAP) / (LANG_W + LANG_GAP)).max(1.0) as usize
}

/// The language row's height in a card this wide.
fn language_height(w: f32) -> f32 {
    LANG_TOP + languages().len().div_ceil(languages_in_row(w)) as f32 * LANG_STEP - LANG_GAP + 20.0
}

/// How many fit side by side in a row this wide.
fn pet_columns(w: f32) -> usize {
    ((w - 2. * INSET) / 86.).floor().max(1.) as usize
}

fn themes_in_row(w: f32) -> usize {
    ((w - 2.0 * INSET + SWATCH_GAP) / (SWATCH_W + SWATCH_GAP)).max(1.0) as usize
}

fn row_height(r: &Row, w: f32, cfg: &Config) -> f32 {
    match r.control {
        Control::Models => super::voice::height(),
        Control::Pets => 68. + 106. * 13usize.div_ceil(pet_columns(w)) as f32,
        Control::Themes => 66.0 + cfg.themes.len().div_ceil(themes_in_row(w)) as f32 * SWATCH_STEP,
        Control::AiAssistants => apps::assistants_height(cfg, w),
        Control::AiAdd => apps::add_height(cfg, w),
        Control::Player => apps::player_height(cfg, w),
        Control::Muted | Control::Skipped => 100.0,
        Control::DataFolder => 150.0,
        Control::Updates => 112.0,
        Control::Calendars => calendars::height(feeds::feeds().len()),
        Control::AiProviders => ai_providers::height(w),
        Control::Language => language_height(w),
        _ if r.desc.is_empty() => ROW_H,
        _ => ROW_DESC_H,
    }
}

/// The words of a choice's options, in the current language.
fn labels(options: &[(&'static str, &'static str)]) -> Vec<&'static str> {
    options.iter().map(|(_, l)| tr(l)).collect()
}

pub fn background(p: &mut Painter, w: f32, h: f32) {
    p.round_rect(RectF { x: 0., y: 0., w, h }, 0., widgets::on_accent());
}

fn draw_data(p: &mut Painter, ptr: &Pointer, r: RectF, hits: &mut Vec<(RectF, Hit)>) {
    let mono = TextStyle { size: 12.0, color: faint(0xD8), mono: true, ..TextStyle::default() };
    let dir = config::data_dir();
    p.text(&dir.to_string_lossy(), RectF { x: r.x + INSET, y: r.y + 58.0, w: r.w - 2.0 * INSET, h: 18.0 }, &mono);
    draw_buttons(p, ptr, r.x + INSET, r.y + 86.0, [(tr("Open data folder"), Hit::OpenData), (tr("Open config file"), Hit::OpenConfig)], hits);
    let ident = if crate::notifications::listener::has_package_identity() { tr("Notifications: set up") } else { tr("Notifications: not set up yet: see the Notifications tab") };
    let st = TextStyle { size: 11.5, color: faint(0x88), ..TextStyle::default() };
    p.text(ident, RectF { x: r.x + INSET, y: r.y + 124.0, w: r.w - 2.0 * INSET, h: 18.0 }, &st);
}

fn draw_buttons<const N: usize>(p: &mut Painter, ptr: &Pointer, mut x: f32, y: f32, all: [(&str, Hit); N], hits: &mut Vec<(RectF, Hit)>) {
    for (label, hit) in all {
        let b = widgets::button(p, ptr, x, y, label);
        hits.push((b, hit));
        x += b.w + 10.0;
    }
}

/// Where things stand (if there is anything to say), and what the button is for.
fn update_words(s: &Status) -> (Option<String>, &'static str, Hit) {
    let check = |words: &str| ((!words.is_empty()).then(|| words.to_string()), tr("Check for updates"), Hit::CheckUpdate);
    match s {
        Status::Unknown if crate::store::STORE => check(tr("Updates come from the Microsoft Store")),
        Status::Unknown => check(""),
        Status::Looking => check(tr("Looking…")),
        Status::Latest => check(tr("This is the newest")),
        Status::Trouble => check(tr("GitHub couldn't be asked")),
        Status::Ready(o) => (Some(trf("{} is ready", &[&o.version])), tr("Install and restart"), Hit::InstallUpdate),
    }
}

fn draw_updates(p: &mut Painter, ptr: &Pointer, r: RectF, status: &Status, hits: &mut Vec<(RectF, Hit)>) {
    let (words, label, hit) = update_words(status);
    let st = TextStyle { size: 12.0, color: faint(0xD8), ..TextStyle::default() };
    let version = trf("Version {}", &[&env!("CARGO_PKG_VERSION")]);
    let line = match words {
        Some(w) => format!("{version} · {w}"),
        None => version,
    };
    p.text(&line, RectF { x: r.x + INSET, y: r.y + 40.0, w: r.w - 2.0 * INSET, h: 18.0 }, &st);
    draw_buttons(p, ptr, r.x + INSET, r.y + 68.0, [(label, hit), (tr("Project page"), Hit::Project)], hits);
}

/// What a theme card says: the built-in ones in the current language,
/// one of the user's own as it is named.
fn theme_name(name: &str) -> String {
    let builtin = match name {
        config::WALLPAPER_THEME => k!("Wallpaper"),
        "glass" => k!("Glass"),
        "mono" => k!("Mono"),
        "black" => k!("Black"),
        "graphite" => k!("Graphite"),
        "light" => k!("Light"),
        "ocean" => k!("Ocean"),
        "forest" => k!("Forest"),
        "sunset" => k!("Sunset"),
        "rose" => k!("Rose"),
        "violet" => k!("Violet"),
        _ => return capitalise(name),
    };
    tr(builtin).to_string()
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn read_config() -> Config {
    let text = std::fs::read_to_string(config::config_path()).unwrap_or_default();
    config::parse(&text).unwrap_or_default()
}

fn shell_open(path: &str) {
    unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(path), None, None, SW_SHOWNORMAL);
    }
}

/// Where each row starts below the top of the page's content, and how tall
/// it all is: the rows of a card touch, and cards stand `CARD_GAP` apart.
fn stack(heights: &[f32], cards: &[Range<usize>]) -> (Vec<f32>, f32) {
    let mut ys = vec![0.0; heights.len()];
    let mut y = 0.0;
    for (k, card) in cards.iter().enumerate() {
        if k > 0 {
            y += CARD_GAP;
        }
        for i in card.clone() {
            ys[i] = y;
            y += heights[i];
        }
    }
    (ys, y)
}

/// The place of the topmost thing under the pointer, if any.
fn under(hits: &[(RectF, Hit)], at: Option<(f32, f32)>) -> Option<RectF> {
    let (x, y) = at?;
    hits.iter().rev().map(|(r, _)| *r).find(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window at its first size, less the title bar.
    const W: f32 = START_W;
    const H: f32 = START_H - 32.0;

    fn view(title: &str, ptr: Pointer) -> View {
        let pages = pages();
        let page = pages.iter().position(|p| p.title == title).expect("page");
        let mut v = View {
            library: Default::default(),
            pages,
            page,
            cfg: Config::default(),
            scroll: 0.0,
            drag: None,
            provider: 0,
            greeting: Default::default(),
            ai: ai_providers::load_forms(),
            apps_said: None,
            ptr,
            size: (W, H),
            flip: None,
        };
        v.clamp_scroll();
        v
    }

    fn drawn(name: &str, v: &mut View) -> Vec<(RectF, Hit)> {
        let mut hits = Vec::new();
        crate::ui::painter::shot::take(name, W as u32, H as u32, |p| v.draw(p, &mut hits));
        hits
    }

    #[test]
    fn widgets_can_be_switched_individually_from_settings() {
        let mut page = view("Widgets", Pointer::default());
        let mut hits = drawn("widget-settings", &mut page);
        page.scroll = 10000.;
        page.clamp_scroll();
        hits.extend(drawn("widget-settings-end", &mut page));
        for key in ["desktop", "weather", "local_clock", "world_clock", "launcher", "quick_note", "stats", "month", "power", "uptime", "stopwatch"] {
            assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Toggle("widgets", k, _) if *k == key)), "{key}");
        }
    }

    #[test]
    fn liquid_glass_switch_is_reachable_in_appearance() {
        let mut page = view("Appearance", Pointer::default());
        page.scroll = 375.;
        page.clamp_scroll();
        for current in [false, true] {
            page.cfg.island.liquid_glass = current;
            let hits = drawn("liquid-switch", &mut page);
            assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Toggle("island", "liquid_glass", next) if *next != current)));
        }
    }

    #[test]
    fn welcome_controls_are_reachable_and_separate_from_eye_color() {
        let mut page = view("Appearance", Pointer::default());
        page.scroll = 10000.;
        page.clamp_scroll();
        let hits = drawn("welcome-controls", &mut page);
        assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Greeting)));
        assert!(hits.iter().any(|(_, h)| matches!(h, Hit::WelcomePreview)));
        assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Toggle("island", "welcome", false))));
        assert_eq!(hits.iter().filter(|(_, h)| matches!(h, Hit::Choice("island", "greeting_color", _))).count(), 7);
        assert_eq!(page.greeting.text(), "");
    }

    #[test]
    fn notch_preview_follows_theme_and_has_a_visible_edge() {
        use crate::ui::painter::shot;
        let dev = shot::device();
        let mut page = view("Appearance", Pointer::default());
        page.cfg.island.eyes = true;
        page.cfg.island.time_position = "off".into();
        let r = RectF { x: 0., y: 0., w: 640., h: 120. };
        for light in [false, true] {
            widgets::LIGHT.set(light);
            for theme in ["black", "ocean", "light"] {
                page.cfg.theme = theme.into();
                let pixels = shot::drawn(&dev, (1280, 240), 2., (0, 0), WHITE, |p| page.draw_preview(p, r));
                let pixel = |x: usize| &pixels[(120 * 1280 + x) * 4..][..3];
                let fill = pixel(240);
                match theme {
                    "black" => assert_eq!(fill, &[0, 0, 0]),
                    "ocean" => assert!(fill[0] > fill[2]),
                    _ => assert!(fill[2] > 170),
                }
                // Left edge of the 156 DIP pill, centred at x = 160.
                assert_ne!(pixel(164), pixel(150));
                if theme == "light" {
                    assert!((293..304).any(|x| pixel(x)[2] < 150), "white eye needs a dark edge");
                }
                drawn(&format!("preview-{theme}-{light}"), &mut page);
            }
        }
        widgets::LIGHT.set(false);
    }

    #[test]
    fn mascot_panels() {
        for (light, name) in [(true, "appearance-white"), (false, "appearance-black")] {
            widgets::LIGHT.set(light);
            let mut page = view("Appearance", Pointer::default());
            page.cfg.island.eyes = true;
            if !light {
                page.cfg.island.time_position = "off".into();
            }
            page.cfg.general.panel_theme = if light { "light" } else { "dark" }.into();
            let hits = drawn(name, &mut page);
            assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Choice("island", "time_position", "off"))));
            assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Choice("general", "panel_theme", "dark"))));
        }
        widgets::LIGHT.set(false);
    }

    #[test]
    fn eyes_voice_setup_and_upgrade() {
        let mut page = view("Appearance", Pointer::default());
        page.cfg.island.eyes = true;
        let hits = drawn("appearance-eyes", &mut page);
        assert_eq!(hits.iter().filter(|(_, h)| matches!(h, Hit::Choice("island", "eye_color", _))).count(), 7);
        let mut v = view("Voice", Pointer::default());
        for key in ["dictation", "enabled"] {
            v.library.pending = Some(key);
            let hits = drawn("missing-voice", &mut v);
            assert!(hits.iter().any(|(r, h)| r.y < TOP && matches!(h, Hit::Model(super::super::voice::Action::Setup))));
        }
    }
    #[test]
    fn voice_setup() {
        for light in [false, true] {
            widgets::LIGHT.set(light);
            let mut v = view("Voice", Pointer::default());
            v.library.offer = true;
            let hits = drawn(if light { "voice-light" } else { "voice-dark" }, &mut v);
            assert!(hits.iter().any(|(_, h)| matches!(h, Hit::Model(_))));
        }
        widgets::LIGHT.set(false);
    }

    #[test]
    fn pet_gallery_draws_all_coats() {
        let hits = drawn("pets-gallery", &mut view("Pets", Pointer::default()));
        assert_eq!(hits.iter().filter(|(_, h)| matches!(h, Hit::Coat(..))).count(), 39);
    }

    #[test]
    fn every_page_draws_inside_the_window() {
        for page in pages() {
            let hits = drawn("settings-any", &mut view(page.title, Pointer::default()));
            assert!(hits.iter().any(|(_, h)| !matches!(h, Hit::Nav(_))), "{}", page.title);
            for (r, h) in &hits {
                assert!(r.x >= 0.0 && r.x + r.w <= W && r.y + r.h > 0.0, "{}: {h:?} at {r:?}", page.title);
            }
        }
    }

    #[test]
    fn a_flipped_switch_slides_from_its_old_side() {
        let mut v = view("General", Pointer::default());
        v.flip = Some(("general", "start_with_windows", true, Instant::now()));
        assert!(v.slid("general", "start_with_windows", true) < 0.2, "just flipped: still near off");
        assert_eq!(v.slid("general", "other", true), 1.0, "other switches stay put");
        assert_eq!(v.slid("general", "start_with_windows", false), 0.0, "the change did not take: no slide");
        v.flip = Some(("general", "start_with_windows", false, Instant::now() - Duration::from_secs(1)));
        assert_eq!(v.slid("general", "start_with_windows", false), 0.0, "settled off");
    }

    #[test]
    fn a_switch_flips_from_anywhere_on_its_row() {
        let hits = drawn("settings-general", &mut view("General", Pointer::default()));
        let (r, _) = hits.iter().find(|(_, h)| matches!(h, Hit::Toggle("general", "start_with_windows", _))).expect("switch row");
        assert!(r.w > W - SIDEBAR_W - 2.0 * PAD - 1.0 && r.h >= ROW_H, "{r:?}");
    }

    /// Run with NP_SHOTS set to look at them.
    /// Long and non-Latin text in the Settings window. Run alone with NP_SHOTS
    /// set: it changes the app's language while it draws.
    #[test]
    #[ignore]
    fn picture_settings_languages() {
        use crate::i18n::{Lang, set};
        for (lang, name) in [(Lang::Ja, "ja"), (Lang::Hi, "hi"), (Lang::De, "de"), (Lang::Ru, "ru"), (Lang::ZhCn, "zh"), (Lang::Ko, "ko"), (Lang::Es, "es"), (Lang::He, "he")] {
            set(lang);
            drawn(&format!("settings-taskbar-{name}"), &mut view("Taskbar", Pointer::default()));
        }
        set(Lang::En);
    }

    #[test]
    #[ignore = "pictures to look at"]
    fn picture_settings_about() {
        drawn("settings-about", &mut view("Data & about", Pointer::default()));
    }

    #[test]
    #[ignore = "pictures to look at"]
    fn picture_settings_ai() {
        let mut v = view("AI", Pointer::default());
        v.cfg.ai.hidden = vec!["poe".into(), "kimi".into()];
        v.cfg.ai.apps = vec![
            config::AiApp { name: "Claude".into(), target: r"shell:AppsFolder\Claude_pzs8sxrjxfjjc!Claude".into() },
            config::AiApp { name: "Phind".into(), target: "https://www.phind.com/".into() },
        ];
        v.apps_said = Some("The clipboard has no link or program path.");
        drawn("settings-ai", &mut v);
        v.scroll = f32::MAX;
        v.clamp_scroll();
        drawn("settings-ai-end", &mut v);
        let mut m = view("Music", Pointer::default());
        m.cfg.music.player = "Spotify.exe".into();
        drawn("settings-music", &mut m);
    }

    #[test]
    #[ignore = "pictures to look at"]
    fn picture_settings() {
        let at = |x: f32, y: f32| Pointer { at: Some((x, y)), down: false };
        drawn("settings-general", &mut view("General", at(600.0, 140.0)));
        let mut language = view("General", at(560.0, 560.0));
        language.scroll = f32::MAX;
        language.clamp_scroll();
        drawn("settings-language", &mut language);
        drawn("settings-appearance", &mut view("Appearance", at(120.0, 98.0)));
        drawn("settings-taskbar", &mut view("Taskbar", Pointer { at: Some((697.0, 282.0)), down: true }));
        drawn("settings-tabs", &mut view("Tabs", at(780.0, 190.0)));
        drawn("settings-data", &mut view("Data & about", at(330.0, 205.0)));
        drawn("settings-calendar", &mut view("Calendar", Pointer::default()));
        drawn("settings-ai-providers", &mut view("AI providers", at(520.0, 240.0)));
        let mut narrow = view("Taskbar", at(330.0, 210.0));
        narrow.size = (MIN_W, MIN_H - 32.0);
        let mut hits = Vec::new();
        crate::ui::painter::shot::take("settings-narrow", MIN_W as u32, (MIN_H - 32.0) as u32, |p| narrow.draw(p, &mut hits));
    }

    #[test]
    fn rows_of_a_card_touch_and_cards_stand_apart() {
        let (ys, total) = stack(&[50.0, 64.0, 50.0, 120.0], &[0..2, 2..3, 3..4]);
        assert_eq!(ys, [0.0, 50.0, 114.0 + CARD_GAP, 164.0 + 2.0 * CARD_GAP]);
        assert_eq!(total, 284.0 + 2.0 * CARD_GAP);
        assert_eq!(stack(&[], &[]), (vec![], 0.0));
    }

    #[test]
    fn the_pointer_is_over_the_topmost_thing() {
        let a = RectF { x: 0.0, y: 0.0, w: 100.0, h: 40.0 };
        let b = RectF { x: 60.0, y: 10.0, w: 20.0, h: 20.0 };
        let hits = [(a, Hit::Nav(0)), (b, Hit::OpenData)];
        assert_eq!(under(&hits, Some((70.0, 20.0))), Some(b));
        assert_eq!(under(&hits, Some((10.0, 20.0))), Some(a));
        assert_eq!(under(&hits, Some((10.0, 50.0))), None);
        assert_eq!(under(&hits, None), None);
    }
}
