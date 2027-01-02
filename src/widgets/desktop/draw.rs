use super::*;
use crate::config::Rgba;
use crate::ui::painter::{Align, Painter, TextStyle};
use chrono::{Datelike, NaiveDate, Utc};

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}
fn label(p: &mut Painter, s: &str, r: RectF, size: f32, weight: u16, color: Rgba, align: Align) {
    p.text(
        s,
        r,
        &TextStyle {
            size,
            weight,
            color,
            align,
            ..Default::default()
        },
    )
}
fn tint(c: Rgba, a: u8) -> Rgba {
    Rgba(c.0, c.1, c.2, a)
}
fn month_start(today: NaiveDate, offset: i32) -> NaiveDate {
    let m = today.year() * 12 + today.month0() as i32 + offset;
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1).unwrap()
}
impl Model {
    fn button(&mut self, p: &mut Painter, r: RectF, title: &str, action: Action, primary: bool) {
        let fg = p.theme.text;
        p.round_rect(r, 8., if primary { fg } else { tint(fg, 23) });
        label(p, title, r, 13., 600, if primary { p.theme.tint } else { fg }, Align::Center);
        self.hits.push((r, action));
    }
    fn arrows(&mut self, p: &mut Painter, w: f32, y: f32) {
        for (i, step) in [-1, 1].into_iter().enumerate() {
            let r = rect(w - 78. + i as f32 * 32., y, 28., 26.);
            p.round_rect(r, 7., tint(p.theme.text, 22));
            p.icon(if step < 0 { '\u{e76b}' } else { '\u{e76c}' }, r, 11., p.theme.text);
            self.hits.push((r, Action::Step(step)));
        }
    }
    fn calendar(&mut self, p: &mut Painter, w: f32, h: f32) {
        let today = chrono::Local::now().date_naive();
        let first = month_start(today, self.month);
        let title = rect(16., 38., w - 100., 26.);
        label(p, &first.format("%B %Y").to_string(), title, 16., 600, p.theme.text, Align::Left);
        self.hits.push((title, Action::Today));
        self.arrows(p, w, 38.);
        let col = (w - 24.) / 7.;
        let row = (h - 80.) / 7.;
        for (i, day) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
            label(
                p,
                day,
                rect(12. + i as f32 * col, 68., col, row),
                11.,
                600,
                p.theme.subtext,
                Align::Center,
            );
        }
        for i in 0..31 {
            let day = first + chrono::Duration::days(i);
            if day.month() != first.month() {
                break;
            }
            let index = first.weekday().num_days_from_monday() + i as u32;
            let r = rect(12. + (index % 7) as f32 * col, 68. + (index / 7 + 1) as f32 * row, col, row);
            if day == today {
                p.round_rect(r, 7., p.theme.text)
            }
            label(
                p,
                &day.day().to_string(),
                r,
                (row * 0.65).clamp(11., 16.),
                500,
                if day == today { p.theme.tint } else { p.theme.text },
                Align::Center,
            );
        }
    }
    pub(super) fn draw(&mut self, p: &mut Painter, w: f32, h: f32) {
        self.hits.clear();
        let (fg, muted, accent) = (p.theme.text, p.theme.subtext, p.theme.accent);
        let (_, title, icon) = self.kind.info();
        if p.theme.backdrop != crate::config::Backdrop::Liquid {
            p.round_rect(rect(0., 0., w, h), 16., p.theme.tint);
            p.round_rect_stroke(rect(0.5, 0.5, w - 1., h - 1.), 16., 1., tint(fg, 35));
        }
        p.icon(icon, rect(14., 10., 20., 20.), 15., accent);
        label(p, title, rect(40., 7., w - 60., 26.), 13., 600, fg, Align::Left);
        if let Some(e) = self.error {
            label(p, e, rect(w - 135., 7., 120., 26.), 11., 600, accent, Align::Right)
        } else {
            for i in 0..3 {
                for y in [17.5, 22.5] {
                    p.circle(w - 28. + i as f32 * 5., y, 1.1, tint(fg, 110));
                }
            }
        }
        let big = ((h - 64.) * 0.46).min(w * 0.177).clamp(25., 75.);
        let main = rect(14., 37., w - 28., h - 74.);
        let foot = rect(16., h - 40., w - 32., 25.);
        match self.kind {
            Local | World => {
                let (time, detail) = if self.kind == Local {
                    let now = chrono::Local::now();
                    (now.format("%H:%M:%S").to_string(), now.format("%A, %d %B").to_string())
                } else {
                    let (city, tz) = ZONES[self.saved.zone];
                    let now = Utc::now().with_timezone(&tz);
                    self.arrows(p, w, h - 41.);
                    (now.format("%H:%M:%S").to_string(), format!("{city}  ·  {}", now.format("%a %d")))
                };
                label(p, &time, main, big, 600, fg, Align::Center);
                label(
                    p,
                    &detail,
                    RectF {
                        w: if self.kind == World { w - 98. } else { foot.w },
                        ..foot
                    },
                    13.,
                    500,
                    muted,
                    if self.kind == World { Align::Left } else { Align::Center },
                );
            }
            Stats => {
                let (used, total) = crate::taskmgr::sys::memory();
                let ram = (total > 0).then(|| used as f32 / total as f32 * 100.);
                let step = (h - 42.) / 2.;
                for (i, (name, value)) in [("CPU", self.cpu), ("Memory", ram)].into_iter().enumerate() {
                    let y = 36. + step * i as f32;
                    let area = rect(17., y, w - 34., step * 0.60);
                    label(p, name, area, 14., 500, muted, Align::Left);
                    let value_text = value.map_or("—".to_string(), |v| format!("{v:.0}%"));
                    label(p, &value_text, area, 17., 600, fg, Align::Right);
                    p.progress(
                        rect(17., y + step * 0.66, w - 34., 6.),
                        value.unwrap_or_default() / 100.,
                        if i == 0 { accent } else { fg },
                    );
                }
            }
            Apps => {
                let cw = (w - 36.) / 2.;
                let ch = (h - 60.) / 2.;
                for i in 0..4 {
                    let r = rect(14. + (i % 2) as f32 * (cw + 8.), 38. + (i / 2) as f32 * (ch + 8.), cw, ch);
                    p.round_rect(r, 10., tint(fg, 19));
                    self.hits.push((r, Action::Slot(i)));
                    if let Some(path) = &self.saved.apps[i] {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy();
                        label(p, &name, rect(r.x + 8., r.y, r.w - 30., r.h), 13., 600, fg, Align::Left);
                        let remove = rect(r.x + r.w - 24., r.y, 24., r.h);
                        p.icon('\u{e711}', remove, 10., muted);
                        self.hits.push((remove, Action::Remove(i)));
                    } else {
                        label(p, "+ Add app", r, 13., 500, muted, Align::Center)
                    }
                }
            }
            Note => {
                let area = rect(16., 42., w - 32., h - 58.);
                self.edit.draw(p, area, "Write a note…", 15.);
                self.hits.push((area, Action::Edit));
            }
            Weather => {
                let entry = rect(14., h - 46., w - 68., 32.);
                p.round_rect(entry, 8., tint(fg, 18));
                self.edit.draw(p, rect(22., entry.y + 6., entry.w - 16., 21.), "Town or city", 13.);
                self.hits.push((entry, Action::Edit));
                self.button(p, rect(w - 48., entry.y, 34., 32.), "Go", Action::Lookup, false);
                let box_h = h - 93.;
                if let Some(Ok(r)) = &self.forecast {
                    let f = weather::fahrenheit(self.units, &r.country);
                    let side = (box_h * 0.66).min(w * 0.3);
                    crate::widgets::sky::draw(p, rect(w - side - 16., 36., side, side), r.sky, r.is_day);
                    label(
                        p,
                        &weather::degrees_unit(r.now, f),
                        rect(16., 31., w - side - 32., box_h * 0.67),
                        big.min(47.),
                        600,
                        fg,
                        Align::Left,
                    );
                    label(
                        p,
                        &format!("{} · {}", r.place, r.words),
                        rect(16., 34. + box_h * 0.67, w - 32., 25.),
                        13.,
                        500,
                        muted,
                        Align::Left,
                    );
                } else {
                    let message = match self.forecast {
                        Some(Err(Trouble::NoSuchPlace)) => "City not found",
                        Some(Err(_)) => "Offline · Select Go to retry",
                        _ if self.pending.is_some() => "Updating…",
                        _ => "Enter a city below",
                    };
                    label(p, message, rect(14., 36., w - 28., box_h), 14., 500, muted, Align::Center);
                }
            }
            Watch => {
                let elapsed = self.watch.value(Instant::now());
                let s = elapsed.as_secs();
                let time = format!("{:02}:{:02}.{:02}", s / 60, s % 60, elapsed.subsec_millis() / 10);
                label(p, &time, RectF { h: h - 92., ..main }, big.min(w * 0.16), 600, fg, Align::Center);
                let title = if self.watch.since.is_some() {
                    "Pause"
                } else if s == 0 && elapsed.is_zero() {
                    "Start"
                } else {
                    "Resume"
                };
                let cw = (w - 36.) / 2.;
                self.button(p, rect(14., h - 47., cw, 32.), title, Action::Toggle, true);
                self.button(p, rect(22. + cw, h - 47., cw, 32.), "Reset", Action::Reset, false);
            }
            Month => self.calendar(p, w, h),
            Power => {
                if let Some((percent, charging)) = crate::controls::system::battery() {
                    label(p, &format!("{percent}%"), main, big, 600, fg, Align::Center);
                    p.progress(rect(20., h - 48., w - 40., 5.), percent as f32 / 100., accent);
                    label(
                        p,
                        if charging { "Charging" } else { "Battery level" },
                        foot,
                        13.,
                        500,
                        muted,
                        Align::Center,
                    );
                } else {
                    label(p, "No battery detected", main, 15., 500, muted, Align::Center)
                }
            }
            Uptime => {
                let m = crate::widgets::timer::now_ms() / 60000;
                label(
                    p,
                    &format!("{}d {:02}h {:02}m", m / 1440, m / 60 % 24, m % 60),
                    main,
                    big.min(w * 0.13),
                    600,
                    fg,
                    Align::Center,
                );
                label(p, "Since Windows started", foot, 13., 500, muted, Align::Center)
            }
        }
        for (dx, dy) in [(10., 10.), (10., 14.), (14., 10.)] {
            p.circle(w - dx, h - dy, 1., tint(fg, 100));
        }
    }
}
