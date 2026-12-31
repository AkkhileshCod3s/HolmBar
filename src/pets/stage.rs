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
        root.SetSize(Vector2 { x: side as f32, y: side as f32 })?;
        let surface = dev.create_surface(side as f32, side as f32)?;
        root.SetBrush(&comp.CreateSurfaceBrushWithSurface(&surface)?)?;
        target.SetRoot(&root)?;
        Ok(Self { _target: target, surface, window, side })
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
    last: f32,
    upper: [Option<(f32, f32, Pose)>; 3],
    tracks: [Option<Track>; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    Notch,
    Dock,
}

#[derive(Clone, Copy)]
struct Track {
    zone: Zone,
    progress: f32,
}

// Each leg is measured in gait units. Resizing the dock keeps the animal
// at the same fraction of its route instead of reinterpreting elapsed time.
#[derive(Clone, Copy)]
struct Leg {
    scale: f32,
    span: f32,
    duration: f32,
    start: f32,
    pause: f32,
}

impl Leg {
    fn new(b: Breed, width: f32, scale: f32) -> Self {
        // At the join the outgoing tail and incoming nose meet the two clips.
        let span = width / scale + 26.;
        let (walk, air, _) = b.timing(span);
        let hopper = matches!(b.kind, Frog | Rabbit);
        let start = if hopper { b.period * b.stance } else { 0. };
        // Take a short rest on long walks, never at either handoff.
        let pause = if hopper || walk < 7. {
            0.
        } else {
            match b.kind {
                Panda => 2.3,
                Chicken => 1.55,
                Fox => 0.95,
                _ => 1.35,
            }
        };
        Self { scale, span, duration: walk + air - start + pause, start, pause }
    }
    fn sample(self, mut b: Breed, progress: f32) -> (f32, f32, Pose) {
        // Divide hops evenly so the last one doesn't stall at the exit.
        if matches!(b.kind, Frog | Rabbit) {
            let hops = (self.span / b.stride).ceil();
            b.stride = self.span / hops;
        }
        let time = self.start + progress * self.duration;
        let stop = (self.duration - self.pause) * 0.29;
        let idle = (time - stop).clamp(0., self.pause);
        let mut a = b.pose(time - idle, self.span);
        a.time = time;
        if idle > 0. && idle < self.pause {
            a.idle = idle;
            a.moving = false;
        }
        a.slide = b.kind == Penguin && (0.12..0.26).contains(&progress) && a.lift == 0. && a.moving;
        ((a.x - 10.) * self.scale, self.scale, a)
    }
}

#[derive(Clone, Copy)]
struct Route {
    notch: Option<Leg>,
    dock: Option<Leg>,
}

impl Route {
    fn new(cfg: &IslandCfg, idle: bool, voice: bool, area: RectF, dock: Option<(RectI, f32)>) -> Self {
        let b = chosen(cfg);
        let size = cfg.pet_size.clamp(24, 48) as f32;
        let notch = (idle && !voice && cfg.pet_location != "taskbar" && area.w > 120. && area.h > 10.).then(|| {
            let width = area.w - clock_area(area).w;
            let scale = ((area.h - 4.) / 34. * (0.68 + 0.32 * (size - 24.) / 24.)).min(size / 36.).min(width / 44.);
            Leg::new(b, width, scale)
        });
        let dock = dock
            .filter(|(r, dpi)| {
                (voice || cfg.pet_location != "notch") && r.width() as f32 > 180. * dpi && r.height() as f32 > 12. * dpi
            })
            .map(|(r, dpi)| {
                Leg::new(b, r.width() as f32, (size * dpi / 36.).min((r.height() as f32 - 3. * dpi) / 34.))
            });
        Self { notch, dock }
    }
    fn leg(self, zone: Zone) -> Option<Leg> {
        match zone {
            Zone::Notch => self.notch,
            Zone::Dock => self.dock,
        }
    }
    fn advance(self, track: &mut Option<Track>, i: usize, count: usize, dt: f32) -> Option<(Zone, Leg, f32)> {
        let first = if self.notch.is_some() { Zone::Notch } else { Zone::Dock };
        self.leg(first)?;
        let state = track.get_or_insert_with(|| {
            if self.dock.is_some() && self.notch.is_some() && i > 0 {
                Track { zone: Zone::Dock, progress: i as f32 / count as f32 }
            } else {
                Track { zone: first, progress: (i as f32 + 0.18) / count as f32 }
            }
        });
        if self.leg(state.zone).is_none() {
            state.zone = first;
        }
        let leg = self.leg(state.zone)?;
        state.progress += dt / leg.duration;
        if state.progress >= 1. {
            let next = match state.zone {
                Zone::Notch => Zone::Dock,
                Zone::Dock => Zone::Notch,
            };
            let remaining = (state.progress - 1.) * leg.duration;
            if self.leg(next).is_some() {
                state.zone = next;
            }
            state.progress = remaining / self.leg(state.zone)?.duration;
        }
        Some((state.zone, self.leg(state.zone)?, state.progress))
    }
}

fn rail(screen: RectI, dpi: f32) -> Option<(RectI, f32)> {
    if let Some((mut r, scale)) = crate::taskbar::pet_lane() {
        // Stay inside the rounded ends even as the pet crosses a clip.
        let pad = (scale * 10.).ceil() as i32;
        r.left += pad;
        r.right -= pad;
        return Some((r, scale));
    }
    if crate::taskbar::enabled() {
        return None;
    }
    // Windows' primary display always begins at the desktop origin.
    let (screen, dpi) = if screen.left == 0 && screen.top == 0 {
        (screen, dpi)
    } else {
        let m = crate::monitors::enumerate().into_iter().find(|m| m.primary)?;
        (m.rect, m.scale)
    };
    let work = crate::monitors::work_area(screen)?;
    (work.bottom < screen.bottom)
        .then_some((RectI { top: work.bottom, right: screen.right - screen.width() / 5, ..screen }, dpi))
}

pub fn clock_area(r: RectF) -> RectF {
    let inset = ((r.w - 100.) * 0.5).clamp(0., 50.);
    RectF { x: r.x + inset, w: r.w - 2. * inset, ..r }
}
#[allow(clippy::too_many_arguments)]
fn draw_dock_pet(
    p: &mut Painter,
    b: Breed,
    clip: RectF,
    x: f32,
    ground: f32,
    s: f32,
    index: usize,
    pose: Pose,
    jump: f32,
) {
    p.push_clip(clip);
    b.paint(p, x, ground, s, index, pose, jump);
    p.pop_clip();
}

impl Stage {
    pub fn in_notch(&self) -> bool {
        self.upper.iter().any(Option::is_some)
    }
    pub fn clear(&mut self) {
        self.sprites = Default::default();
        self.tracks = Default::default();
        self.upper = [None; 3];
    }
    pub fn draw(&self, p: &mut Painter, r: RectF, cfg: &IslandCfg) {
        if self.fullscreen {
            return;
        }
        let clock = clock_area(r);
        for (x, s, a) in self.upper.iter().flatten().copied() {
            // Join both usable strips in pet coordinates. The animal passes
            // behind the clock/eyes without ever painting on their pixels.
            let width = clock.x - r.x;
            for (left, offset) in [(r.x, 0.), (clock.x + clock.w, width)] {
                let local = x - offset;
                if local + 22. * s <= 0. || local - 22. * s >= width {
                    continue;
                }
                p.push_clip(RectF { x: left, w: width, ..r });
                chosen(cfg).paint(p, left + local, r.y + r.h - 2., s, color(cfg), a, 0.18);
                p.pop_clip();
            }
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
        let dt = (now - self.last).clamp(0., 0.16) * cfg.pet_speed.clamp(50, 180) as f32 / 100.;
        self.last = now;
        let dock = rail(screen, dpi);
        let shoulder = crate::layout::shoulder_dip(cfg, crate::layout::SizeClass::Idle);
        let area = RectF {
            x: shoulder,
            y: 0.,
            w: island.width() as f32 / dpi - 2. * shoulder,
            h: island.height() as f32 / dpi,
        };
        let b = chosen(cfg);
        let count = cfg.pet_count.clamp(1, 3) as usize;
        let route = Route::new(cfg, idle, voice, area, dock);
        for i in 0..3 {
            if i >= count {
                self.tracks[i] = None;
                self.sprites[i] = None;
                continue;
            }
            let Some((zone, leg, progress)) = route.advance(&mut self.tracks[i], i, count, dt) else {
                self.sprites[i] = None;
                continue;
            };
            let (offset, s, pose) = leg.sample(b, progress);
            if zone == Zone::Notch {
                self.sprites[i] = None;
                self.upper[i] = Some((offset, s, pose));
                continue;
            }
            let Some((r, scale)) = dock else { continue };
            let x = r.left as f32 + offset;
            let y = r.bottom as f32 - scale.ceil();
            let jump = ((r.height() as f32 - 2. * scale) / s - 33.).max(0.) / b.jump;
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
                    let left = r.left as f32 - x.round() + (side / 2) as f32;
                    let clip = RectF { x: left, y: r.top as f32 - y + w, w: r.width() as f32, h: r.height() as f32 };
                    draw_dock_pet(p, b, clip, origin, w - 1., s, color(cfg), pose, jump.min(1.));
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
    let area = RectF { x: 0., y: 0., w: 196., h: 30. };
    let dock = Some((RectI { left: 187, top: 900, right: 998, bottom: 970 }, 1.));
    for mode in ["notch", "taskbar", "both"] {
        c.pet_location = mode.into();
        let route = Route::new(&c, true, true, area, dock);
        assert!(route.notch.is_none() && route.dock.is_some());
        let hidden = Route::new(&c, false, true, area, None);
        assert!(hidden.notch.is_none() && hidden.dock.is_none());
        let normal = Route::new(&c, true, false, area, dock);
        assert_eq!(normal.notch.is_some(), mode != "taskbar");
        assert_eq!(normal.dock.is_some(), mode != "notch");
    }
}

#[test]
fn edge_handoff_is_immediate_in_both_directions() {
    for b in BREEDS {
        for scale in [0.6, 1., 1.5] {
            let route = Route { notch: Some(Leg::new(b, 96., 0.6)), dock: Some(Leg::new(b, 680., scale)) };
            for (from, to) in [(Zone::Notch, Zone::Dock), (Zone::Dock, Zone::Notch)] {
                let mut track = Some(Track { zone: from, progress: 0.99999 });
                let (zone, leg, t) = route.advance(&mut track, 0, 1, 0.066).unwrap();
                assert_eq!(zone, to);
                assert!(t < 0.05);
                let (x, s, _) = leg.sample(b, t);
                assert!(x >= -10. * s && x < 5. * s);
            }
        }
    }
}

#[test]
fn pet_routes_traverse_both_lanes_without_reversing() {
    for b in BREEDS {
        for w in [48., 96., 100., 690., 1200.] {
            let leg = Leg::new(b, w, 0.75);
            let mut previous = -100.;
            for frame in 0..1000 {
                let (x, s, pose) = leg.sample(b, frame as f32 / 1000.);
                assert!(x >= previous - 0.001 && x >= -10. * s && x <= w + 16.01 * s, "{} at {frame}", b.name);
                assert!(pose.facing > 0.);
                previous = x;
            }
            assert!(previous > w);
        }
    }
}

#[test]
fn pet_dock_clip_contains_every_coat_at_the_edges() {
    use crate::ui::painter::shot;
    let dev = shot::device();
    for b in BREEDS {
        let leg = Leg::new(b, 220., 1.);
        let pixels = shot::drawn(&dev, (300, 96), 1., (0, 0), Rgba(0, 0, 0, 0), |p| {
            for (index, t) in [0., 0.37, 0.97].into_iter().enumerate() {
                let (x, s, pose) = leg.sample(b, t);
                draw_dock_pet(p, b, RectF { x: 40., y: 20., w: 220., h: 52. }, 40. + x, 70., s, index, pose, 1.);
            }
        });
        let mut first = false;
        for (i, px) in pixels.chunks_exact(4).enumerate() {
            if px[3] == 0 {
                continue;
            }
            let (x, y) = (i % 300, i / 300);
            assert!((40..260).contains(&x) && (20..72).contains(&y));
            first |= x < 48;
        }
        assert!(first, "{} must be visible on entry", b.name);
    }
}

#[test]
fn pet_clock_and_preferences() {
    let input = "[island]\npets=true\npet_kind='Duck'\npet_color='soft'\npet_size=38\npet_count=2\npet_speed=125\npet_location='notch'";
    let cfg = crate::config::parse(input).unwrap().island;
    assert_eq!(chosen(&cfg).kind, Duck);
    assert_eq!((color(&cfg), cfg.pet_size, cfg.pet_count, cfg.pet_speed), (1, 38, 2, 125));
    let idle = crate::layout::SizeClass::Idle;
    let width = |cfg: &IslandCfg| crate::layout::island_size_dip(cfg, idle).0;
    assert_eq!(width(&cfg) - width(&IslandCfg::default()), 48.);
    let area = RectF { x: 12., y: 0., w: width(&cfg) - 24., h: 30. };
    let route = Route::new(&cfg, true, false, area, None);
    let leg = route.notch.unwrap();
    let mut previous = f32::NEG_INFINITY;
    for n in 0..500 {
        let (x, _, _) = leg.sample(chosen(&cfg), n as f32 / 500.);
        assert!(x >= previous);
        previous = x;
    }
    assert!(previous > area.w - clock_area(area).w);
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
    for flag in [WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW] {
        assert_ne!(style & flag.0, 0);
    }
    let cpu_ms = || {
        use windows::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
        unsafe {
            GetProcessTimes(GetCurrentProcess(), &mut created, &mut exit, &mut kernel, &mut user).unwrap();
        }
        let ticks = |t: FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        (ticks(kernel) + ticks(user)) as f64 / 10000.
    };
    let cpu_start = cpu_ms();
    let at = std::time::Instant::now();
    for frame in 0..45 {
        let b = BREEDS[0];
        let pose = b.pose(frame as f32 / 15., 160.);
        draw_on(&sprite.surface, &dev.dwrite, &text, &theme, 1., |p| b.paint(p, 40., 78., 1.3, 0, pose, 1.)).unwrap();
        sprite.place(100. + pose.x * 1.3, 240.);
        std::thread::sleep(std::time::Duration::from_millis(66));
    }
    println!("45 paced frames in {:?}, process CPU {:.1} ms", at.elapsed(), cpu_ms() - cpu_start);
    let point = windows::Win32::Foundation::POINT { x: 100 + (BREEDS[0].pose(44. / 15., 160.).x * 1.3) as i32, y: 225 };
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
        draw_on(layer, &dev.dwrite, &text, &theme, 1., |p| b.paint(p, 36., 28., 0.75, 0, b.pose(1., 20.), 0.25))
            .unwrap();
    }
    visual.remove_pets();
}

#[test]
fn pet_clock_pixels_stay_clear() {
    let cfg = IslandCfg { pets: true, pet_count: 3, ..Default::default() };
    let r = RectF { x: 12., y: 0., w: 196., h: 30. };
    let mut stage = Stage::default();
    for i in 0..3 {
        stage.upper[i] = Some((24. + i as f32 * 24., 0.65, chosen(&cfg).pose(0.9, 120.)));
    }
    let dev = crate::ui::painter::shot::device();
    let pixels =
        crate::ui::painter::shot::drawn(&dev, (220, 30), 1., (0, 0), Rgba(0, 0, 0, 0), |p| stage.draw(p, r, &cfg));
    let ink = |left: usize, right: usize| {
        pixels
            .chunks_exact(220 * 4)
            .map(|row| row[left * 4..right * 4].chunks_exact(4).filter(|px| px[3] > 0).count())
            .sum::<usize>()
    };
    assert_eq!(ink(60, 160), 0);
    assert!(ink(0, 60) > 0 && ink(160, 220) > 0);
}
