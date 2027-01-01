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

const LETTER_SCALE: f32 = 0.80;
const WRITE_START: f32 = 0.36;
const WRITE_SECONDS: f32 = 1.84;
const FADE_START: f32 = WRITE_START + WRITE_SECONDS + 0.22;
pub const END: f32 = FADE_START + 0.58;
pub const TIMEOUT_MS: u32 = (END * 1000.) as u32 + 500;
fn ease(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}
pub fn reveal(t: f32) -> f32 {
    ease(t, END - 0.24, END)
}
pub fn clean(s: &str) -> String {
    // Older builds saved the whole greeting. Never write the prefix twice.
    let mut name = s.trim();
    while name.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("hello")) && name[5..].starts_with(|c: char| c.is_whitespace() || c == ',') {
        name = name[5..].trim_start_matches(',').trim_start();
    }
    if name.eq_ignore_ascii_case("hello") {
        return String::new();
    }
    name.chars().filter(|c| !c.is_control()).take(36).collect()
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
// Original pen samples for names. Each pair is an (x,y) point, each
// slice a pen-down stroke. The x-height and baseline match HELLO.
type Glyph = (i16, &'static [&'static [i16]]);
#[rustfmt::skip]
fn glyph(c: char) -> Option<Glyph> {
    Some(match c {
        ' ' => (16,&[]),
        '-' => (18,&[&[2,28,14,27]]),
        '.' => (9,&[&[3,38,4,37]]),
        '\'' | '’' => (9,&[&[7,6,3,14]]),
        'a' => (21,&[&[17,24,12,20,5,23,1,32,3,39,10,36,17,22,14,34,16,39,23,33]]),
        'b' => (21,&[&[0,32,12,17,17,5,15,2,10,7,3,28,2,39,6,27,14,20,18,24,15,34,8,39,5,35,15,34,23,30]]),
        'c' => (18,&[&[15,25,14,21,9,20,3,26,1,34,5,39,13,37,20,31]]),
        'd' => (22,&[&[17,24,12,20,5,23,1,32,3,39,10,36,18,21,25,2,20,14,15,34,17,39,24,32]]),
        'e' => (18,&[&[0,33,11,28,14,22,10,20,4,24,1,33,5,39,13,37,20,31]]),
        'f' => (17,&[&[0,31,13,14,17,4,14,2,8,12,2,43,1,53,5,54,11,44,7,31,11,33,19,30]]),
        'g' => (21,&[&[17,24,12,20,5,23,1,32,3,39,10,36,17,21,13,38,6,53,-2,54,0,47,23,30]]),
        'h' => (21,&[&[0,32,12,16,17,4,15,1,9,8,1,39,6,28,12,21,17,22,15,35,17,39,23,32]]),
        'i' => (11,&[&[0,31,7,21,3,34,5,39,13,31],&[10,12,11,11]]),
        'j' => (12,&[&[0,31,10,21,4,44,-3,55,-9,52,-6,46,14,30],&[13,12,14,11]]),
        'k' => (21,&[&[0,32,12,16,17,4,15,1,9,8,1,39],&[4,30,13,21,18,22,15,28,7,31,13,38,17,39,23,32]]),
        'l' => (15,&[&[0,32,12,14,16,3,13,1,6,10,1,30,3,38,8,38,17,30]]),
        'm' => (32,&[&[0,31,7,21,3,39,10,25,16,21,14,38,22,24,27,21,26,35,29,39,34,32]]),
        'n' => (22,&[&[0,31,7,21,3,39,10,26,17,21,16,35,18,39,24,32]]),
        'o' => (20,&[&[0,31,6,22,14,21,17,27,14,35,8,39,2,37,1,30,5,23,11,21,10,25,16,29,22,28]]),
        'p' => (22,&[&[0,31,9,20,0,54,5,34,13,22,19,23,18,31,11,39,7,35,15,37,24,31]]),
        'q' => (21,&[&[17,24,12,20,5,23,1,32,3,39,10,36,17,21,10,54,15,42,23,32]]),
        'r' => (17,&[&[0,32,8,20,6,18,4,23,13,24,10,35,13,39,19,31]]),
        's' => (17,&[&[0,32,11,20,10,25,13,33,9,39,2,37,8,37,19,31]]),
        't' => (14,&[&[0,31,12,9,4,34,7,39,16,31],&[0,20,17,18]]),
        'u' => (22,&[&[0,31,7,21,3,35,6,39,13,33,19,21,16,35,19,39,24,32]]),
        'v' => (20,&[&[0,30,6,21,4,36,8,39,16,31,18,21,15,25,22,28]]),
        'w' => (30,&[&[0,30,6,21,3,36,7,39,16,23,14,35,18,39,26,31,28,21,25,25,32,28]]),
        'x' => (19,&[&[0,27,6,21,14,38,21,31],&[18,21,1,39]]),
        'y' => (21,&[&[0,30,7,21,3,35,6,39,13,33,19,21,13,40,6,53,-2,54,0,47,23,30]]),
        'z' => (18,&[&[0,28,7,21,16,22,6,35,13,34,11,46,3,54,-2,51,20,31]]),
        'A' => (32,&[&[0,38,6,33,23,4,27,3,24,22,23,36,27,39,34,32],&[4,26,30,23]]),
        'B' => (30,&[&[15,6,5,39],&[0,15,10,5,26,3,29,10,22,18,12,21,25,22,26,31,16,38,5,39]]),
        'C' => (29,&[&[24,16,30,6,24,2,12,7,3,23,4,35,14,39,29,30]]),
        'D' => (33,&[&[15,7,5,39],&[0,14,9,5,24,3,31,12,28,28,17,37,4,39]]),
        'E' => (27,&[&[25,10,26,4,17,2,8,9,8,17,15,19,7,21,1,31,5,38,16,39,28,31]]),
        'F' => (28,&[&[1,12,7,5,32,3],&[19,5,8,39],&[3,22,25,19]]),
        'G' => (32,&[&[25,15,30,6,24,2,12,7,3,23,4,35,12,39,24,30,27,22,16,24,27,22,22,39]]),
        'H' => (34,&[&[0,14,14,3,4,39],&[4,24,34,19],&[34,3,24,35,27,39,36,31]]),
        'I' => (18,&[&[1,13,17,3,13,19,6,36,0,38,8,38,20,31]]),
        'J' => (22,&[&[3,14,20,3,16,25,8,43,-2,48,-5,42,23,25]]),
        'K' => (32,&[&[0,14,14,3,4,39],&[34,3,11,23,15,23,25,38,34,32]]),
        'L' => (26,&[&[0,30,17,15,22,4,18,2,11,11,6,32,0,39,8,37,20,39,28,32]]),
        'M' => (42,&[&[0,38,7,28,17,3,14,35,25,18,39,3,32,35,36,39,44,32]]),
        'N' => (35,&[&[0,38,6,31,16,3,23,38,35,3]]),
        'O' => (32,&[&[22,6,15,4,5,15,2,31,9,39,23,35,31,17,28,4,17,4,13,13]]),
        'P' => (30,&[&[15,7,5,39],&[0,15,10,5,26,3,29,11,20,22,10,24]]),
        'Q' => (33,&[&[22,6,15,4,5,15,2,31,9,39,23,35,31,17,28,4,17,4,13,13],&[14,31,26,40,34,38]]),
        'R' => (32,&[&[15,7,5,39],&[0,15,10,5,26,3,29,11,20,21,11,23,16,24,25,38,34,31]]),
        'S' => (28,&[&[23,14,28,5,21,2,9,6,7,14,22,27,19,36,6,39,1,33,6,29]]),
        'T' => (28,&[&[0,13,7,5,33,3],&[20,5,10,35,13,39,24,32]]),
        'U' => (34,&[&[0,13,14,3,5,32,10,39,23,29,34,3,25,34,29,39,36,32]]),
        'V' => (31,&[&[0,13,13,3,6,38,25,17,31,3]]),
        'W' => (45,&[&[0,13,13,3,6,38,25,9,21,38,39,19,45,3]]),
        'X' => (31,&[&[0,12,9,3,23,37,32,32],&[32,3,2,39]]),
        'Y' => (33,&[&[0,12,13,3,7,28,14,31,31,3,19,42,9,53,2,49,32,26]]),
        'Z' => (31,&[&[0,13,8,4,30,4,2,38,23,38,32,32],&[7,23,24,20]]),
        _ => return None,
    })
}

struct Stroke {
    line: Vec<Vector2>,
    dist: Vec<f32>,
}
impl Stroke {
    fn new(points: &[(f32, f32)], offset: f32, length: &mut f32) -> Self {
        let mut line = Vec::new();
        let mut dist = Vec::new();
        let mut last = Vector2 {
            x: points[0].0,
            y: points[0].1,
        };
        for i in 0..points.len() - 1 {
            let a = points[i.saturating_sub(1)];
            let b = points[i];
            let c = points[i + 1];
            let d = points[(i + 2).min(points.len() - 1)];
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
                *length += (v.x - last.x).hypot(v.y - last.y);
                line.push(Vector2 { x: v.x + offset, y: v.y });
                dist.push(*length);
                last = v;
            }
        }
        Self { line, dist }
    }
}

pub struct Greeting {
    strokes: Vec<Stroke>,
    length: f32,
    span: f32,
    fallback: String,
    width: f32,
    ink: Rgba,
}
impl Greeting {
    pub fn new(cfg: &IslandCfg) -> Self {
        let name = clean(&cfg.greeting);
        let mut length = 0.;
        let mut strokes = vec![Stroke::new(HELLO, 0., &mut length)];
        let mut span = 108.;
        let mut fallback = String::new();
        if !name.is_empty() {
            span += 15.;
            if let Some(letters) = name.chars().map(glyph).collect::<Option<Vec<_>>>() {
                for (advance, paths) in letters {
                    for path in paths {
                        let points: Vec<_> = path.chunks_exact(2).map(|xy| (xy[0] as f32, xy[1] as f32)).collect();
                        strokes.push(Stroke::new(&points, span, &mut length));
                    }
                    span += advance as f32;
                }
            } else {
                span += name.chars().count() as f32 * 25.;
                fallback = name;
            }
        }
        let width = (span * LETTER_SCALE + 48.).clamp(188., 350.);
        Self {
            strokes,
            length,
            span,
            fallback,
            width,
            ink: crate::eyes::color(&cfg.greeting_color),
        }
    }

    pub fn draw(&self, p: &mut Painter, t: f32, rest: RectF, cfg: &IslandCfg, fill: Rgba) {
        let drop = ease(t, 0., 0.33);
        let grow = ease(t, 0.10, WRITE_START);
        let shrink = ease(t, FADE_START + 0.10, END - 0.17);
        let mix = |a: f32, b: f32, u: f32| a + (b - a) * u;
        let w = mix(mix(92., self.width.max(rest.w), grow), rest.w, shrink);
        let h = mix(mix(28., 60_f32.max(rest.h), grow), rest.h, shrink);
        let y = mix(-h, rest.y, drop);
        let x = rest.x + (rest.w - w) * 0.5;
        let radius = mix(19., cfg.radius_collapsed, shrink).min(h * 0.5);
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
        let progress = ((t - WRITE_START) / WRITE_SECONDS).clamp(0., 1.);
        let alpha = 1. - ease(t, FADE_START, FADE_START + 0.22);
        if progress <= 0. || alpha <= 0. {
            return;
        }
        let mut ink = self.ink;
        if ink.0 == 255 && ink.1 == 255 && ink.2 == 255 && fill.1 > 170 {
            ink = Rgba(28, 28, 30, 255)
        }
        ink.3 = (255. * alpha) as u8;
        let scale = ((self.width - 44.) / self.span).min(LETTER_SCALE);
        let left = x + (w - self.span * scale) * 0.5;
        let mid = y + h * 0.5;
        let map = |v: &Vector2| Vector2 {
            x: left + v.x * scale,
            y: mid + (v.y - 20.) * scale,
        };
        let ratio = if self.fallback.is_empty() { 1. } else { (108. / self.span).max(0.25) };
        let end = self.length * (progress / ratio).min(1.);
        for path in &self.strokes {
            let n = path.dist.partition_point(|&d| d <= end);
            if n == 0 {
                break;
            }
            let mut stroke: Vec<_> = path.line[..n].iter().map(map).collect();
            if n < path.line.len() {
                let u = (end - path.dist[n - 1]) / (path.dist[n] - path.dist[n - 1]);
                let (a, b) = (path.line[n - 1], path.line[n]);
                stroke.push(map(&Vector2 {
                    x: mix(a.x, b.x, u),
                    y: mix(a.y, b.y, u),
                }));
            }
            let pen = 3.65 * scale;
            if stroke.len() > 1 {
                p.stroke(&stroke, pen, ink)
            }
            for v in [stroke.first().unwrap(), stroke.last().unwrap()] {
                p.circle(v.x, v.y, pen / 2., ink)
            }
            if n < path.line.len() {
                break;
            }
        }
        if progress > ratio {
            p.script(
                &self.fallback,
                RectF {
                    x: left + 123. * scale,
                    y,
                    w: (self.span - 123.) * scale,
                    h,
                },
                (progress - ratio) / (1. - ratio),
                ink,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeline_and_limits() {
        assert_eq!(clean("  "), "");
        assert_eq!(clean(" hello Akhilesh "), "Akhilesh");
        assert_eq!(clean(&"é".repeat(100)).chars().count(), 36);
        let g = Greeting::new(&IslandCfg::default());
        assert_eq!(g.strokes.len(), 1);
        assert_eq!(g.width, 188.);
        assert!(END <= 3.01 && WRITE_SECONDS > 1.8);
        assert!(g.strokes[0].dist.windows(2).all(|a| a[0] < a[1]));
        assert_eq!(reveal(2.), 0.);
        assert_eq!(reveal(END), 1.);
    }

    #[test]
    fn name_continues_the_original_stroke_timeline() {
        let make = |s: &str| {
            Greeting::new(&IslandCfg {
                greeting: s.into(),
                ..Default::default()
            })
        };
        let hello = make("");
        assert_eq!(make("hello").length, hello.length);
        let named = make("Akhilesh");
        assert_eq!(named.length, make("hello Akhilesh").length);
        assert!(named.width < 280.);
        assert_eq!(make(&"W".repeat(36)).width, 350.);
        assert_eq!(named.strokes[0].dist, hello.strokes[0].dist);
        assert_eq!(named.strokes[1].dist[0], hello.length);
        assert!(named.length > hello.length);
        assert!(named.fallback.is_empty());
        for c in ('a'..='z').chain('A'..='Z') {
            let g = make(&c.to_string());
            assert!(g.strokes.len() > 1);
            for path in &g.strokes {
                assert!(path.dist.windows(2).all(|pair| pair[0] < pair[1]));
            }
        }
        let other = make("आशा");
        assert_eq!(other.fallback, "आशा");
        assert_eq!(other.strokes[0].dist, hello.strokes[0].dist);
    }

    #[test]
    #[ignore = "render welcome preview frames"]
    fn film() {
        use crate::ui::painter::shot;
        use std::io::Write;
        let dev = shot::device();
        let cfg = IslandCfg::default();
        std::fs::create_dir_all(".tmp").unwrap();
        for (file_name, text) in [("welcome", ""), ("welcome-name", "Akhilesh")] {
            let mut file = std::fs::File::create(format!(".tmp/{file_name}.bgra")).unwrap();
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
