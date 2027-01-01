//! Follow the player's timeline, including skips, speed changes and seeks.
use super::lyrics::{LyricLine, current_line};
use crate::config::Rgba;
use crate::layout::RectF;
use crate::ui::painter::{Align, Painter, TextStyle};

#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub current: &'a str,
    previous: &'a str,
    next: &'a str,
    elapsed: u64,
    span: u64,
    rate: f64,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl<'a> Frame<'a> {
    pub fn at(lines: &'a [LyricLine], pos: u64, duration: u64, rate: f64) -> Option<Self> {
        let first = lines.first()?;
        let i = current_line(lines, pos);
        let line = i.map(|i| &lines[i]);
        let start = line.map_or(0, |l| l.at_ms as u64);
        let next = i.map_or(Some(first), |i| lines.get(i + 1));
        let end = next.map_or(duration, |l| l.at_ms as u64);
        Some(Self {
            previous: i.and_then(|n| n.checked_sub(1)).map_or("", |n| lines[n].text.as_str()),
            current: line.map_or("", |l| l.text.as_str()),
            next: next.map_or("", |l| l.text.as_str()),
            elapsed: pos.saturating_sub(start),
            span: if end > start { end - start } else { 5000 },
            rate: if rate.is_finite() && rate > 0. { rate } else { 0. },
        })
    }

    fn shift(self) -> f32 {
        ease(self.elapsed as f32 / (self.span as f32 * 0.4).min(270.))
    }

    fn pan(self) -> f32 {
        // Pause at both ends so a long line is readable.
        ease((self.elapsed as f32 / self.span as f32 - 0.12) / 0.76)
    }

    pub fn wake(self, moving: bool) -> Option<u32> {
        let left = self.span.saturating_sub(self.elapsed);
        if self.rate == 0. || left == 0 {
            return None;
        }
        let until = (left as f64 / self.rate).ceil() as u32;
        Some(until.clamp(16, if moving { 25 } else { 1000 }))
    }

    /// Only request fast repaints while text moves.
    pub fn draw(self, p: &mut Painter, r: RectF, expanded: bool, animate: bool) -> Option<u32> {
        let Rgba(red, green, blue, a) = p.theme.text;
        let ink = |opacity: f32| Rgba(red, green, blue, (a as f32 * opacity) as u8);
        let shift = if animate { self.shift() } else { 1. };
        let step = if expanded { 20. } else { r.h.min(22.) };
        let y = if expanded { r.y } else { r.y + (r.h - step) * 0.5 };
        let current = TextStyle {
            size: if expanded { 15. } else { 13.5 },
            weight: 700,
            align: Align::Center,
            color: ink(0.48 + 0.52 * shift),
            ..Default::default()
        };
        let line = RectF { y, h: step, ..r };
        p.push_clip(r);
        if shift < 1. && !self.previous.is_empty() {
            p.text(
                self.previous,
                RectF { y: y - step * shift, ..line },
                &TextStyle {
                    color: ink(1. - shift),
                    ..current
                },
            );
        }
        let width = p.text_width(self.current, &current).ceil() + 3.;
        let overflow = (width - r.w).max(0.);
        let pan = self.pan();
        let mut active = RectF {
            y: y + step * (1. - shift),
            ..line
        };
        if animate && overflow > 0. {
            active.x -= overflow * pan;
            active.w = width;
        }
        p.text(self.current, active, &current);
        if expanded && !self.next.is_empty() {
            p.text(
                self.next,
                RectF {
                    y: active.y + step,
                    h: 18.,
                    ..r
                },
                &TextStyle {
                    size: 12.5,
                    weight: 500,
                    color: ink(0.52 * shift),
                    align: Align::Center,
                    ..current
                },
            );
        }
        p.pop_clip();
        self.wake(animate && (shift < 1. || (overflow > 0. && pan < 1.)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::lyrics::parse_lrc;
    use super::*;
    #[test]
    fn timestamps_drive_both_directions_and_gaps() {
        let lines = parse_lrc("[00:01]First\n[00:03]Second\n[00:05]\n[00:06]Third");
        let at = |ms| Frame::at(&lines, ms, 9000, 1.).unwrap();
        assert_eq!(at(400).current, "");
        assert_eq!(at(400).wake(false), Some(600));
        assert_eq!(at(3000).previous, "First");
        assert_eq!(at(3000).shift(), 0.);
        assert_eq!(at(3300).shift(), 1.);
        assert_eq!(at(4000).current, "Second");
        assert_eq!(at(5400).current, "");
        assert_eq!(at(6400).current, "Third");
        assert_eq!(at(1600).current, "First");
        assert_eq!(at(9000).wake(true), None);
        assert!(Frame::at(&[], 100, 200, 1.).is_none());
    }
    #[test]
    fn pan_holds_the_ends_and_scheduler_respects_playback_speed() {
        let lines = parse_lrc("[00:00]Test\n[00:04]Next");
        let at = |ms, rate| Frame::at(&lines, ms, 8000, rate).unwrap();
        assert_eq!(at(200, 1.).pan(), 0.);
        assert_eq!(at(2000, 1.).pan(), 0.5);
        assert_eq!(at(3700, 1.).pan(), 1.);
        assert_eq!(at(3700, 2.).wake(false), Some(150));
        assert_eq!(at(2000, 1.).wake(true), Some(25));
        assert_eq!(at(2000, 0.).wake(true), None);
    }

    #[test]
    #[ignore = "render a silent sample of the compact lyric animation"]
    fn render_strip() {
        use crate::ui::painter::shot;
        use std::io::Write;
        let lines = parse_lrc(
            "[00:00]I found a map inside my coat\n[00:01.50]The streets were drawn in rain\n[00:03.00]A little ink ran down the road\n[00:04.50]And spelled your name again",
        );
        let dev = shot::device();
        std::fs::create_dir_all(".tmp").unwrap();
        let mut file = std::fs::File::create(".tmp/lyric-strip.bgra").unwrap();
        for i in 0..180 {
            let pos = i * 1000 / 30;
            let data = shot::drawn(&dev, (800, 140), 2., (0, 0), Rgba(171, 187, 206, 255), |p| {
                p.round_rect(
                    RectF {
                        x: 37.,
                        y: -17.,
                        w: 326.,
                        h: 51.,
                    },
                    17.,
                    Rgba(0, 0, 0, 255),
                );
                p.icon(
                    '\u{e8d6}',
                    RectF {
                        x: 48.,
                        y: 5.,
                        w: 24.,
                        h: 24.,
                    },
                    15.,
                    Rgba(133, 223, 212, 255),
                );
                let area = RectF {
                    x: 80.,
                    y: 0.,
                    w: 240.,
                    h: 34.,
                };
                Frame::at(&lines, pos, 6000, 1.).unwrap().draw(p, area, false, true);
                for n in 0..4 {
                    let h = 10. + 6. * (i as f32 * 0.3 + n as f32 * 1.6).sin();
                    p.round_rect(
                        RectF {
                            x: 332. + n as f32 * 4.,
                            y: 17. - h * 0.5,
                            w: 2.5,
                            h,
                        },
                        1.25,
                        Rgba(133, 223, 212, 255),
                    );
                }
            });
            file.write_all(&data).unwrap();
        }
    }
}
