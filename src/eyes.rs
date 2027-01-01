//! Gaze coordinates are in DIPs, independent of monitor scaling.
use crate::{config::Rgba, layout::RectF, ui::painter::Painter};
pub const COLORS: [(&str, &str); 7] =
    [("white", "White"), ("blue", "Blue"), ("green", "Green"), ("yellow", "Yellow"), ("orange", "Orange"), ("pink-red", "Pink-red"), ("purple", "Purple")];
pub fn color(key: &str) -> Rgba {
    let (r, g, b) = match key {
        "blue" => (61, 166, 255),
        "green" => (77, 229, 144),
        "yellow" => (255, 224, 68),
        "orange" => (255, 146, 49),
        "pink-red" => (255, 68, 106),
        "purple" => (181, 117, 255),
        _ => (255, 255, 255),
    };
    Rgba(r, g, b, 255)
}
pub fn clock(r: RectF, left: bool) -> RectF {
    let w = (r.w / 2. - 27.).max(0.);
    RectF { x: if left { r.x } else { r.x + r.w - w }, w, ..r }
}
/// Room for a running countdown and a notification on opposite sides.
pub const NO_CLOCK_WIDTH: f32 = 156.;
pub const TIME: f32 = 78.;
pub fn popup(r: RectF, left: bool) -> (RectF, RectF) {
    (RectF { x: r.x + if left { TIME } else { 0. }, w: r.w - TIME, ..r }, RectF { x: if left { r.x } else { r.x + r.w - TIME }, w: TIME, ..r })
}
#[derive(Default, Debug, Clone, Copy, PartialEq)]
enum Mood {
    #[default]
    Smile,
    Curious,
    Wink,
    Surprise,
    Sleepy,
}

impl Mood {
    fn next(self) -> Self {
        match self {
            Self::Smile => Self::Curious,
            Self::Curious => Self::Wink,
            Self::Wink => Self::Surprise,
            Self::Surprise => Self::Sleepy,
            Self::Sleepy => Self::Smile,
        }
    }

    fn strength(self, ms: u64) -> f32 {
        let (rise, hold, fall): (u64, u64, u64) = match self {
            Self::Smile => (260, 680, 310),
            Self::Curious => (320, 820, 340),
            Self::Wink => (125, 210, 190),
            Self::Surprise => (160, 450, 310),
            Self::Sleepy => (650, 730, 410),
        };
        let t = (ms as f32 / rise as f32).min((rise + hold + fall).saturating_sub(ms) as f32 / fall as f32).min(1.);
        t * t * (3. - 2. * t)
    }
}

#[derive(Default)]
pub struct Eyes {
    x: f32,
    y: f32,
    lid: f32,
    next: u64,
    last: u64,
    pointer: (f32, f32),
    due: u64,
    started: Option<u64>,
    mood: Mood,
    amount: f32,
    pub pet_frame: u64,
}
impl Eyes {
    fn expression(&mut self, now: u64, dt: u64, pointer: (f32, f32), motion: impl FnOnce() -> bool) {
        if self.due == 0 || dt > 300 || pointer != self.pointer {
            self.pointer = pointer;
            self.due = now + 4000;
            self.started = None;
        } else if now >= self.due && self.lid == 1. {
            // Query Windows only at the start of a pose, never on each frame.
            self.due = now + 6000 + now.wrapping_mul(2654435761) % 3200;
            if motion() {
                self.started = Some(now);
                // Keep the normal blink from cutting through a pose.
                self.next = now + 2300;
            }
        }
        if let Some(start) = self.started {
            self.amount = self.mood.strength(now - start);
            if now > start && self.amount == 0. {
                self.started = None;
                self.mood = self.mood.next();
            }
        } else if self.amount > 0. {
            self.amount = (self.amount - dt as f32 / 160.).max(0.);
            if self.amount == 0. {
                self.mood = self.mood.next();
            }
        }
    }

    pub fn update(&mut self, now: u64, dx: f32, dy: f32) -> bool {
        let dt = now.saturating_sub(self.last);
        self.last = now;
        let before = self.amount;
        self.expression(now, dt, (dx, dy), crate::ui::hover::animations_on);
        if self.next == 0 || now >= self.next + 180 {
            self.next = now + 2300 + (now.wrapping_mul(2654435761) % 4100);
        }
        let t = ((now.saturating_sub(self.next) as f32 - 90.).abs() / 90.).min(1.);
        let lid = t * t * (3. - 2. * t);
        let factor = 1. - (-(dt as f32) / 48.).exp();
        let dist = dx.hypot(dy).hypot(240.);
        let mut changed = dt > 100 || self.lid != lid || before != self.amount;
        self.lid = lid;
        for (v, target) in [(&mut self.x, dx / dist * 6.), (&mut self.y, dy / dist * 3.)] {
            if (*v - target).abs() > 0.008 {
                *v += (target - *v) * factor;
                changed = true;
            }
        }
        changed
    }
    pub fn draw(&self, p: &mut Painter, r: RectF, c: Rgba, tint: Rgba) {
        // Keep the chosen eye colour, even for white eyes on a light theme.
        let bg = crate::config::accent::luminance(tint);
        let fg = crate::config::accent::luminance(c);
        let outline = fg.max(bg) + 0.05 < 3.0 * (fg.min(bg) + 0.05);
        let edge = if bg > 0.18 { Rgba(0, 0, 0, 190) } else { Rgba(255, 255, 255, 190) };
        let a = self.amount;
        for gap in [-8., 8.] {
            let (width, height, lift) = match self.mood {
                Mood::Smile => (5., 5., 1.),
                Mood::Wink if gap < 0. => (10., 2.5, 0.),
                Mood::Wink => (7., 14., 1.),
                Mood::Curious if gap < 0. => (8., 15., 2.),
                Mood::Curious => (7., 8., -1.),
                Mood::Surprise => (11., 12., 1.5),
                Mood::Sleepy => (9., 2., -2.),
            };
            let cx = r.x + r.w / 2. + gap + self.x;
            let cy = r.y + r.h / 2. + (self.y - lift * a).clamp(-3., 3.);
            let arch = if self.mood == Mood::Smile { (2. * a - 1.).max(0.) } else { 0. };
            let blend = if self.mood == Mood::Smile { (2. * a).min(1.) } else { a };
            let w = 7. + (width - 7.) * blend;
            let h = ((16. + (height - 16.) * blend) * self.lid).max(1.6).min(r.h * 0.64);
            if arch > 0. {
                let points: [_; 13] = std::array::from_fn(|i| {
                    let t = i as f32 / 6. - 1.;
                    windows::Foundation::Numerics::Vector2 { x: cx + 4.6 * t * arch, y: cy + (4. * t * t - 1.5) * arch }
                });
                let thickness = w - 1.7 * arch;
                if outline {
                    p.stroke(&points, thickness + 2., edge);
                }
                p.stroke(&points, thickness, c);
                continue;
            }
            let eye = RectF { x: cx - w / 2., y: cy - h / 2., w, h };
            let radius = w.min(h) / 2.;
            if outline {
                p.round_rect(eye.inset(-1.), radius + 1., edge);
            }
            p.round_rect(eye, radius, c);
        }
    }
}
#[test]
#[ignore = "renders a visual check of idle expressions with Direct2D"]
fn render_idle_eyes() {
    use crate::ui::painter::shot;
    let dev = shot::device();
    let data = shot::drawn(&dev, (720, 160), 2., (0, 0), Rgba(145, 145, 145, 255), |p| {
        for row in 0..2 {
            let tint = if row == 0 { Rgba(0, 0, 0, 255) } else { color("white") };
            let mut e = Eyes { lid: 1., ..Default::default() };
            for i in 0..6 {
                let r = RectF { x: i as f32 * 60., y: row as f32 * 40. + 4., w: 60., h: 32. };
                p.round_rect(r, 0., tint);
                e.draw(p, r, color("white"), tint);
                if i > 0 {
                    e.mood = e.mood.next();
                }
                e.amount = 1.;
            }
        }
    });
    std::fs::create_dir_all(".tmp").unwrap();
    std::fs::write(".tmp/idle-eyes.bgra", data).unwrap();
}

#[test]
fn idle_cycle_rests_between_distinct_poses() {
    let mut e = Eyes { lid: 1., ..Default::default() };
    e.expression(0, 0, (0., 0.), || false);
    assert_eq!(e.due, 4000);
    for pose in [Mood::Smile, Mood::Curious, Mood::Wink, Mood::Surprise, Mood::Sleepy] {
        let start = e.due;
        assert_eq!(e.mood, pose);
        for ms in (0..=2000).step_by(10) {
            e.expression(start + ms, 10, (0., 0.), || true);
            assert!((0.0..=1.0).contains(&e.amount));
            if ms == 330 {
                assert_eq!(e.amount, pose.strength(ms));
                assert!(e.amount > 0.);
            }
        }
        assert_eq!(e.amount, 0.);
        assert!(e.started.is_none());
    }
    assert_eq!(e.mood, Mood::Smile);
}

#[test]
fn motion_preference_and_pointer_cancel_idle_poses() {
    let mut e = Eyes { lid: 1., due: 4000, ..Default::default() };
    e.expression(4000, 16, (0., 0.), || false);
    assert!(e.started.is_none());
    let start = e.due;
    e.expression(start, 16, (0., 0.), || true);
    e.expression(start + 280, 280, (0., 0.), || true);
    assert_eq!(e.amount, 1.);
    e.expression(start + 360, 80, (1., 0.), || true);
    assert_eq!(e.amount, 0.5);
    e.expression(start + 440, 80, (1., 0.), || true);
    assert_eq!(e.amount, 0.);
    e.expression(start + 8000, 7560, (1., 0.), || true);
    assert!(e.started.is_none());
}

#[test]
fn eyes_keep_clock_and_pet_lanes_clear() {
    let mut e = Eyes::default();
    e.update(1000, 1000., 0.);
    assert!(e.x <= 6. && e.lid == 1.);
    e.update(e.next + 90, 0., 0.);
    assert_eq!(e.lid, 0.);
    e.update(e.next + 180, 0., 0.);
    assert_eq!(e.lid, 1.);
    for pets in [false, true] {
        let mut c = crate::config::IslandCfg::default();
        c.eyes = true;
        c.pets = pets;
        let size = crate::layout::SizeClass::Idle;
        let (w, h) = crate::layout::island_size_dip(&c, size);
        let r = RectF { x: 0., y: 0., w: w - 2. * crate::layout::shoulder_dip(&c, size), h };
        let inner = if pets { crate::pets::clock_area(r) } else { r };
        assert!(clock(inner, true).x + clock(inner, true).w <= r.w / 2. - 27.);
        assert!(clock(inner, false).x >= r.w / 2. + 27.);
        assert!(clock(inner, false).w >= 82.);
    }
}

#[test]
fn clock_off_is_conditional_and_gaze_settles() {
    let mut cfg = crate::config::IslandCfg::default();
    cfg.time_position = "off".into();
    assert!(!cfg.time_on_taskbar());
    cfg.eyes = true;
    assert!(cfg.time_on_taskbar());
    let off = crate::layout::island_size_dip(&cfg, crate::layout::SizeClass::Idle);
    cfg.time_position = "right".into();
    assert!(crate::layout::island_size_dip(&cfg, crate::layout::SizeClass::Idle).0 > off.0);
    let mut eyes = Eyes::default();
    eyes.update(1000, 0., 0.);
    for n in 1..=40 {
        let last = eyes.x;
        eyes.update(1000 + 16 * n, 900., 0.);
        assert!(eyes.x >= last && eyes.x <= 6.);
    }
    assert!(!eyes.update(1656, 900., 0.));
}
