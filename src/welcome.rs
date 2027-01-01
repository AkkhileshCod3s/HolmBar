//! Short, display-paced introduction. Coordinates are logical pixels.
use crate::config::{IslandCfg, Rgba, Shape};
use crate::layout::RectF;
use crate::ui::painter::Painter;
#[cfg(test)]
use crate::ui::painter::{Align, TextStyle};
use windows::Foundation::Numerics::Vector2;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};

thread_local! {
    static HOST: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}
pub fn register(hwnd: HWND) {
    HOST.set(hwnd.0 as isize);
}
pub fn preview() {
    if HOST.get() != 0 {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(HOST.get() as *mut _)),
                crate::events::WM_WELCOME,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

pub struct Playback {
    pub layer: crate::render::island::WelcomeLayer,
    pub greeting: Greeting,
    pub frames: crate::ui::glide::Frames,
    pub start: Option<std::time::Instant>,
}

pub const END: f32 = 2.68;
fn ease(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}
pub fn reveal(t: f32) -> f32 {
    ease(t, 2.38, END)
}
pub fn clean(s: &str) -> String {
    let text: String = s.trim().chars().filter(|c| !c.is_control()).take(36).collect();
    if text.is_empty() { "hello".into() } else { text }
}

// Original pen route. A loop through the ascender leads into each downstroke.
// Points are interpolated once at launch, then revealed by distance, not index.
const HELLO: &[(f32, f32)] = &[
    (0., 34.),
    (9., 27.),
    (20., 14.),
    (24., 4.),
    (22., 1.),
    (17., 4.),
    (12., 16.),
    (6., 39.),
    (11., 28.),
    (17., 21.),
    (22., 21.),
    (23., 25.),
    (21., 35.),
    (24., 39.),
    (31., 35.),
    (40., 29.),
    (43., 23.),
    (40., 20.),
    (34., 23.),
    (30., 32.),
    (33., 38.),
    (41., 38.),
    (53., 28.),
    (63., 12.),
    (65., 3.),
    (62., 1.),
    (55., 8.),
    (49., 27.),
    (50., 37.),
    (55., 39.),
    (66., 29.),
    (77., 11.),
    (79., 3.),
    (76., 1.),
    (69., 9.),
    (63., 28.),
    (65., 38.),
    (71., 38.),
    (78., 29.),
    (84., 22.),
    (92., 21.),
    (95., 27.),
    (92., 35.),
    (86., 39.),
    (80., 37.),
    (79., 30.),
    (83., 23.),
    (89., 21.),
    (88., 25.),
    (94., 29.),
    (101., 28.),
    (108., 23.),
];
pub struct Greeting {
    text: String,
    line: Vec<Vector2>,
    dist: Vec<f32>,
    width: f32,
    ink: Rgba,
}
impl Greeting {
    pub fn new(cfg: &IslandCfg) -> Self {
        let text = clean(&cfg.greeting);
        let mut line = Vec::new();
        let mut dist = Vec::new();
        let mut length = 0.;
        let mut last = Vector2 { x: 0., y: 34. };
        for i in 0..HELLO.len() - 1 {
            let a = HELLO[i.saturating_sub(1)];
            let b = HELLO[i];
            let c = HELLO[i + 1];
            let d = HELLO[(i + 2).min(HELLO.len() - 1)];
            for j in 0..=10 {
                if i > 0 && j == 0 {
                    continue;
                }
                let u = j as f32 / 10.;
                let spline =
                    |a: f32, b: f32, c: f32, d: f32| b + 0.5 * u * ((c - a) + u * ((2. * a - 5. * b + 4. * c - d) + u * (3. * (b - c) + d - a)));
                let v = Vector2 {
                    x: spline(a.0, b.0, c.0, d.0),
                    y: spline(a.1, b.1, c.1, d.1),
                };
                length += (v.x - last.x).hypot(v.y - last.y);
                line.push(v);
                dist.push(length);
                last = v;
            }
        }
        let width = (115. + text.chars().count() as f32 * 20.).clamp(268., 490.);
        Self {
            text,
            line,
            dist,
            width,
            ink: crate::eyes::color(&cfg.greeting_color),
        }
    }

    pub fn draw(&self, p: &mut Painter, t: f32, rest: RectF, cfg: &IslandCfg, fill: Rgba) {
        let drop = ease(t, 0., 0.33);
        let grow = ease(t, 0.14, 0.55);
        let shrink = ease(t, 2.05, 2.48);
        let mix = |a: f32, b: f32, u: f32| a + (b - a) * u;
        let w = mix(mix(92., self.width, grow), rest.w, shrink);
        let h = mix(mix(28., 82., grow), rest.h, shrink);
        let y = mix(-h, rest.y, drop);
        let x = rest.x + (rest.w - w) * 0.5;
        let radius = mix(25., cfg.radius_collapsed, shrink).min(h * 0.5);
        let top = if cfg.shape == Shape::Hanging { radius } else { 0. };
        p.round_rect(
            RectF {
                x,
                y: y - top,
                w,
                h: h + top,
            },
            radius,
            Rgba(fill.0, fill.1, fill.2, 255),
        );
        let progress = ((t - 0.42) / 1.28).clamp(0., 1.);
        let alpha = 1. - ease(t, 1.89, 2.14);
        if progress <= 0. || alpha <= 0. {
            return;
        }
        let mut ink = self.ink;
        if ink.0 == 255 && ink.1 == 255 && ink.2 == 255 && fill.1 > 170 {
            ink = Rgba(28, 28, 30, 255)
        }
        ink.3 = (255. * alpha) as u8;
        let area = RectF {
            x: x + 16.,
            y,
            w: w - 32.,
            h,
        };
        if self.text != "hello" {
            p.script(&self.text, area, progress, ink);
            return;
        }
        let end = self.dist.last().unwrap() * progress;
        let n = self.dist.partition_point(|&d| d <= end);
        let map = |v: &Vector2| Vector2 {
            x: x + w * 0.5 + (v.x - 54.) * 1.12,
            y: y + h * 0.5 + (v.y - 20.) * 1.12,
        };
        let mut stroke: Vec<_> = self.line[..n].iter().map(map).collect();
        if n < self.line.len() {
            let u = (end - self.dist[n - 1]) / (self.dist[n] - self.dist[n - 1]);
            let (a, b) = (self.line[n - 1], self.line[n]);
            stroke.push(map(&Vector2 {
                x: mix(a.x, b.x, u),
                y: mix(a.y, b.y, u),
            }));
        }
        if stroke.len() > 1 {
            p.stroke(&stroke, 4.1, ink)
        }
        for v in [stroke.first().unwrap(), stroke.last().unwrap()] {
            p.circle(v.x, v.y, 2.05, ink)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeline_and_limits() {
        assert_eq!(clean("  "), "hello");
        assert_eq!(clean(" hello Akhilesh "), "hello Akhilesh");
        assert_eq!(clean(&"é".repeat(100)).chars().count(), 36);
        let g = Greeting::new(&IslandCfg::default());
        assert!(g.dist.windows(2).all(|a| a[0] < a[1]));
        assert_eq!(reveal(2.), 0.);
        assert_eq!(reveal(END), 1.);
    }

    #[test]
    #[ignore = "render welcome preview frames"]
    fn film() {
        use crate::ui::painter::shot;
        use std::io::Write;
        let dev = shot::device();
        let cfg = IslandCfg::default();
        std::fs::create_dir_all(".tmp").unwrap();
        let mut file = std::fs::File::create(".tmp/welcome.bgra").unwrap();
        for text in ["hello", "hello Akhilesh"] {
            let g = Greeting::new(&IslandCfg {
                greeting: text.into(),
                ..cfg.clone()
            });
            for i in 0..96 {
                let t = i as f32 / 30.;
                let bytes = shot::drawn(&dev, (900, 240), 1.5, (0, 0), Rgba(172, 189, 203, 255), |p| {
                    let r = RectF {
                        x: 190.,
                        y: 0.,
                        w: 220.,
                        h: 34.,
                    };
                    g.draw(p, t, r, &cfg, Rgba(0, 0, 0, 255));
                    let c = Rgba(255, 255, 255, (reveal(t) * 255.) as u8);
                    for x in [288., 304.] {
                        p.round_rect(RectF { x, y: 9., w: 7., h: 16. }, 3.5, c)
                    }
                    p.text(
                        "10:08",
                        RectF { x: 329., w: 70., ..r },
                        &TextStyle {
                            size: 13.,
                            color: c,
                            align: Align::Center,
                            ..Default::default()
                        },
                    );
                });
                file.write_all(&bytes).unwrap();
            }
        }
    }
}
