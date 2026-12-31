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
#[derive(Default)]
pub struct Eyes {
    x: f32,
    y: f32,
    lid: f32,
    next: u64,
    last: u64,
    pub pet_frame: u64,
}
impl Eyes {
    pub fn update(&mut self, now: u64, dx: f32, dy: f32) -> bool {
        let dt = now.saturating_sub(self.last);
        self.last = now;
        if self.next == 0 || now >= self.next + 180 {
            self.next = now + 2300 + (now.wrapping_mul(2654435761) % 4100);
        }
        let t = ((now.saturating_sub(self.next) as f32 - 90.).abs() / 90.).min(1.);
        let lid = t * t * (3. - 2. * t);
        let factor = 1. - (-(dt as f32) / 48.).exp();
        let dist = dx.hypot(dy).hypot(240.);
        let mut changed = dt > 100 || self.lid != lid;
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
        let h = (16. * self.lid).max(1.6).min(r.h * 0.64);
        for gap in [-8., 8.] {
            let eye = RectF { x: r.x + r.w / 2. + gap + self.x - 3.5, y: r.y + r.h / 2. + self.y - h / 2., w: 7., h };
            if outline {
                let edge = if bg > 0.18 { Rgba(0, 0, 0, 190) } else { Rgba(255, 255, 255, 190) };
                p.round_rect(eye.inset(-1.), 3.5f32.min(h / 2.) + 1., edge);
            }
            p.round_rect(eye, 3.5f32.min(h / 2.), c);
        }
    }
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
