//! The clock pill owns the upper lanes. Each travelling pet gets a tiny
//! transparent, non-activating compositor surface, never a screen-sized layer.
use super::*;
use crate::{
    config::Theme,
    layout::{RectF, RectI},
    render::device::RenderDevice,
    ui::painter::{TextCache, draw_on},
};
use windows::{
    Foundation::Numerics::Vector2,
    UI::Composition::{CompositionDrawingSurface, Desktop::DesktopWindowTarget},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, WinRT::Composition::ICompositorDesktopInterop},
        UI::WindowsAndMessaging::*,
    },
    core::{Interface, Result, w},
};

unsafe extern "system" fn pet_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => LRESULT(0),
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
struct Sprite {
    _target: DesktopWindowTarget,
    surface: CompositionDrawingSurface,
    window: Window,
    side: i32,
}
impl Sprite {
    fn new(dev: &RenderDevice, side: i32) -> Result<Self> {
        let window = unsafe {
            let instance = GetModuleHandleW(None)?;
            let name = w!("HolmbarPet");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(pet_proc),
                hInstance: instance.into(),
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let wnd = Window(CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOREDIRECTIONBITMAP,
                name,
                w!(""),
                WS_POPUP,
                0,
                0,
                side,
                side,
                None,
                None,
                Some(instance.into()),
                None,
            )?);
            SetLayeredWindowAttributes(wnd.0, COLORREF(0), 255, LWA_ALPHA)?;
            wnd
        };
        let comp = &dev.compositor;
        let interop: ICompositorDesktopInterop = comp.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(window.0, true)? };
        let root = comp.CreateSpriteVisual()?;
        root.SetSize(Vector2 {
            x: side as f32,
            y: side as f32,
        })?;
        let surface = dev.create_surface(side as f32, side as f32)?;
        root.SetBrush(&comp.CreateSurfaceBrushWithSurface(&surface)?)?;
        target.SetRoot(&root)?;
        Ok(Self {
            _target: target,
            surface,
            window,
            side,
        })
    }
    fn place(&self, x: f32, y: f32) {
        unsafe {
            let _ = SetWindowPos(
                self.window.0,
                Some(HWND_TOPMOST),
                x.round() as i32 - self.side / 2,
                y.round() as i32 - self.side,
                self.side,
                self.side,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOSIZE,
            );
        }
    }
}

#[derive(Default)]
pub struct Stage {
    sprites: [Option<Sprite>; 3],
    pub fullscreen: bool,
    time: f32,
    last: f32,
    upper: [Option<(f32, f32, Pose)>; 3],
}
#[derive(Debug, PartialEq)]
enum Zone {
    Notch,
    Drop(f32),
    Dock,
    Hidden,
}

fn zone(cfg: &IslandCfg, idle: bool, voice: bool, t: f32, dock: bool) -> Zone {
    if voice {
        return if dock { Zone::Dock } else { Zone::Hidden };
    }
    if cfg.pet_location == "notch" {
        return if idle { Zone::Notch } else { Zone::Hidden };
    }
    if !dock {
        return if idle && cfg.pet_location != "taskbar" {
            Zone::Notch
        } else {
            Zone::Hidden
        };
    }
    if !idle || cfg.pet_location == "taskbar" {
        return Zone::Dock;
    }
    match t % 28. {
        v if v < 11. => Zone::Notch,
        v if v < 12. => Zone::Drop(v - 11.),
        _ => Zone::Dock,
    }
}

fn rail(screen: RectI) -> Option<RectI> {
    if let Some(r) = crate::taskbar::pet_lane(screen) {
        return Some(r);
    }
    if crate::taskbar::enabled() {
        return None;
    }
    let work = crate::monitors::work_area(screen)?;
    // Explorer has no Holmbar layout. Leave its notification area alone.
    (work.bottom < screen.bottom).then_some(RectI {
        top: work.bottom,
        right: screen.right - screen.width() / 5,
        ..screen
    })
}

pub fn clock_area(r: RectF) -> RectF {
    let inset = ((r.w - 100.) * 0.5).clamp(0., 50.);
    RectF {
        x: r.x + inset,
        w: r.w - 2. * inset,
        ..r
    }
}
fn upper_pose(cfg: &IslandCfg, r: RectF, t: f32, i: usize) -> (f32, f32, Pose) {
    let lane = clock_area(r).x - r.x;
    let side = if cfg.pet_count == 1 && cfg.pet_location == "both" {
        (t / 28.) as usize % 2
    } else {
        i % 2
    };
    let crowded = cfg.pet_count >= 3 && i != 1;
    let width = if crowded { lane * 0.5 } else { lane };
    let left = if side == 0 { r.x } else { r.x + r.w - lane } + if i == 2 { width } else { 0. };
    let s = ((r.h - 4.) / 34. * (0.68 + 0.32 * (cfg.pet_size.clamp(24, 48) as f32 - 24.) / 24.))
        .min(cfg.pet_size.clamp(24, 48) as f32 / 36.)
        .min((width - 2.).max(1.) / 40.);
    let pose = chosen(cfg).pose(t, (width / s - 40.).max(0.));
    (left + s * (20. + pose.x), s, pose)
}

impl Stage {
    pub fn in_notch(&self) -> bool {
        self.upper.iter().any(Option::is_some)
    }
    pub fn clear(&mut self) {
        self.sprites = Default::default();
        self.upper = [None; 3];
    }
    pub fn draw(&self, p: &mut Painter, r: RectF, cfg: &IslandCfg) {
        if self.fullscreen {
            return;
        }
        let clock = clock_area(r);
        for (x, s, a) in self.upper.iter().flatten().copied() {
            let clip = if x < clock.x {
                RectF {
                    w: clock.x - r.x,
                    ..r
                }
            } else {
                RectF {
                    x: clock.x + clock.w,
                    w: clock.x - r.x,
                    ..r
                }
            };
            p.push_clip(clip);
            chosen(cfg).paint(p, x, r.y + r.h - 2., s, color(cfg), a, 0.25);
            p.pop_clip();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        dev: &RenderDevice,
        text: &TextCache,
        theme: &Theme,
        cfg: &IslandCfg,
        screen: RectI,
        island: RectI,
        dpi: f32,
        idle: bool,
        voice: bool,
    ) -> bool {
        self.upper = [None; 3];
        if self.fullscreen || !cfg.pets {
            self.clear();
            return false;
        }
        let now = seconds();
        self.time += (now - self.last).clamp(0., 0.16) * cfg.pet_speed.clamp(50, 180) as f32 / 100.;
        self.last = now;
        let dock = rail(screen).filter(|r| r.width() as f32 > 180. * dpi);
        let shoulder = crate::layout::shoulder_dip(cfg, crate::layout::SizeClass::Idle);
        let area = RectF {
            x: shoulder,
            y: 0.,
            w: island.width() as f32 / dpi - 2. * shoulder,
            h: island.height() as f32 / dpi,
        };
        let b = chosen(cfg);
        let count = cfg.pet_count.clamp(1, 3) as usize;
        for i in 0..3 {
            let t = self.time + i as f32 * 4.;
            let location = if i < count {
                zone(cfg, idle, voice, t, dock.is_some())
            } else {
                Zone::Hidden
            };
            if location == Zone::Notch || location == Zone::Hidden {
                self.sprites[i] = None;
                if location == Zone::Notch && area.w > 120. && area.h > 10. {
                    self.upper[i] = Some(upper_pose(cfg, area, t, i));
                }
                continue;
            }
            let Some(r) = dock else { continue };
            let size = cfg.pet_size.clamp(24, 48) as f32 / 36.;
            let lane = r.width() as f32 / count as f32;
            let s = size * dpi;
            let span = (lane / s - 40.).max(0.);
            // Start close to the middle of each stretch, even for a slow walker
            // on a wide monitor. Let a full patrol continue across visits.
            let mut pose = b.pose(t + span * 0.4 * b.period / b.stride, span);
            let mut x = r.left as f32 + lane * i as f32 + (20. + pose.x) * s;
            let mut y = if r.top <= screen.top + (screen.height() / 2) {
                r.bottom as f32
            } else {
                r.top as f32 + 2. * dpi
            };
            let mut scale = s;
            if let Zone::Drop(f) = location {
                let (start, small, _) = upper_pose(cfg, area, t - f, i);
                // Descend out of the notch before moving across the clock.
                let across = ((f - 0.25) / 0.75).max(0.);
                let u = across * across * (3. - 2. * across);
                let top = island.bottom as f32 - 2. * dpi;
                let source = island.left as f32 + start * dpi;
                x = source + (x - source) * u;
                y = top + (y - top) * f * f;
                scale = small * dpi + (s - small * dpi) * u;
                pose.lift = b.jump * arc(f);
                let direction = (r.left as f32 + lane * (i as f32 + 0.5) - source).signum();
                pose.facing = direction + (pose.facing - direction) * u;
            }
            let side = (56. * s).ceil() as i32;
            if self.sprites[i].as_ref().is_none_or(|a| a.side != side) {
                self.sprites[i] = Sprite::new(dev, side).ok();
            }
            if let Some(sprite) = &self.sprites[i] {
                let w = side as f32;
                let _ = draw_on(&sprite.surface, &dev.dwrite, text, theme, 1., |p| {
                    // Compensate for the whole-pixel HWND origin so a stance
                    // foot stays at the same physical pixel throughout a step.
                    let origin = (side / 2) as f32 + (x - x.round());
                    b.paint(p, origin, w - 1., scale, color(cfg), pose, 1.);
                });
                sprite.place(x, y);
            }
        }
        self.in_notch()
    }
}

#[test]
fn voice_preempts_all_locations_and_a_hidden_dock_stays_hidden() {
    let mut c = IslandCfg::default();
    assert_eq!(zone(&c, true, false, 3., true), Zone::Notch);
    assert_eq!(zone(&c, true, false, 11.5, true), Zone::Drop(0.5));
    assert_eq!(zone(&c, true, false, 19., true), Zone::Dock);
    for mode in ["notch", "taskbar", "both"] {
        c.pet_location = mode.into();
        assert_eq!(zone(&c, true, true, 3., true), Zone::Dock);
        assert_eq!(zone(&c, false, true, 3., false), Zone::Hidden);
    }
}

#[test]
fn pet_clock_and_preferences() {
    let input = "[island]\npets=true\npet_kind='Duck'\npet_color='soft'\npet_size=38\npet_count=2\npet_speed=125\npet_location='notch'";
    let cfg = crate::config::parse(input).unwrap().island;
    assert_eq!(chosen(&cfg).kind, Duck);
    assert_eq!(
        (color(&cfg), cfg.pet_size, cfg.pet_count, cfg.pet_speed),
        (1, 38, 2, 125)
    );
    let idle = crate::layout::SizeClass::Idle;
    let width = |cfg: &IslandCfg| crate::layout::island_size_dip(cfg, idle).0;
    assert_eq!(width(&cfg) - width(&IslandCfg::default()), 48.);
    let area = RectF {
        x: 12.,
        y: 0.,
        w: width(&cfg) - 24.,
        h: 30.,
    };
    let clock = clock_area(area);
    for n in 0..500 {
        for i in 0..2 {
            let (x, s, _) = upper_pose(&cfg, area, n as f32 * 0.04, i);
            assert!(x + 19. * s < clock.x || x - 19. * s > clock.x + clock.w);
        }
    }
}

#[test]
#[ignore = "briefly shows a real click-through pet on the Windows desktop"]
fn live_pet_overlay() {
    use crate::render::island::IslandVisual;
    let _queue = crate::ui_thread().unwrap();
    let dev = RenderDevice::new().unwrap();
    let text = TextCache::default();
    let theme = Theme::default();
    let sprite = Sprite::new(&dev, 80).unwrap();
    let style = unsafe { GetWindowLongPtrW(sprite.window.0, GWL_EXSTYLE) } as u32;
    for flag in [
        WS_EX_LAYERED,
        WS_EX_TRANSPARENT,
        WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    ] {
        assert_ne!(style & flag.0, 0);
    }
    let cpu_ms = || {
        use windows::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            )
            .unwrap();
        }
        let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        (ticks(kernel) + ticks(user)) as f64 / 10000.
    };
    let cpu_start = cpu_ms();
    let at = std::time::Instant::now();
    for frame in 0..45 {
        let b = BREEDS[0];
        let pose = b.pose(frame as f32 / 15., 160.);
        draw_on(&sprite.surface, &dev.dwrite, &text, &theme, 1., |p| {
            b.paint(p, 40., 78., 1.3, 0, pose, 1.)
        })
        .unwrap();
        sprite.place(100. + pose.x * 1.3, 240.);
        std::thread::sleep(std::time::Duration::from_millis(66));
    }
    println!(
        "45 paced frames in {:?}, process CPU {:.1} ms",
        at.elapsed(),
        cpu_ms() - cpu_start
    );
    let point = windows::Win32::Foundation::POINT {
        x: 100 + (BREEDS[0].pose(44. / 15., 160.).x * 1.3) as i32,
        y: 225,
    };
    assert_ne!(unsafe { WindowFromPoint(point) }, sprite.window.0);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW,
            w!("Static"),
            w!(""),
            WS_POPUP,
            0,
            0,
            220,
            30,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let _window = Window(hwnd);
    let mut visual = IslandVisual::new(&dev, hwnd).unwrap();
    for b in BREEDS {
        let layer = visual.pet_surface(&dev, 220, 30).unwrap();
        draw_on(layer, &dev.dwrite, &text, &theme, 1., |p| {
            b.paint(p, 36., 28., 0.75, 0, b.pose(1., 20.), 0.25)
        })
        .unwrap();
    }
    visual.remove_pets();
}

#[test]
fn pet_clock_pixels_stay_clear() {
    let cfg = IslandCfg {
        pets: true,
        pet_count: 3,
        ..Default::default()
    };
    let r = RectF {
        x: 12.,
        y: 0.,
        w: 196.,
        h: 30.,
    };
    let mut stage = Stage::default();
    for i in 0..3 {
        stage.upper[i] = Some(upper_pose(&cfg, r, 0.9, i));
    }
    let dev = crate::ui::painter::shot::device();
    let pixels =
        crate::ui::painter::shot::drawn(&dev, (220, 30), 1., (0, 0), Rgba(0, 0, 0, 0), |p| {
            stage.draw(p, r, &cfg)
        });
    let ink = |left: usize, right: usize| {
        pixels
            .chunks_exact(220 * 4)
            .map(|row| {
                row[left * 4..right * 4]
                    .chunks_exact(4)
                    .filter(|px| px[3] > 0)
                    .count()
            })
            .sum::<usize>()
    };
    assert_eq!(ink(60, 160), 0);
    assert!(ink(0, 60) > 0 && ink(160, 220) > 0);
}
