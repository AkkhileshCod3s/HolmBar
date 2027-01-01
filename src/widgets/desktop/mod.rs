//! Optional desktop cards. Their files, timers and windows belong to them,
//! independently of the Widgets tab and the notch's lifetime on screen.
mod apps;
mod draw;
mod window;

use super::weather::{self, Report, Trouble};
use crate::config::{TempUnit, WidgetsCfg};
use crate::layout::RectF;
use crate::ui::textbox::TextBox;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
pub use window::{shutdown, sync};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Local,
    Stats,
    World,
    Weather,
    Apps,
    Note,
    Watch,
    Month,
    Power,
    Uptime,
}
use Kind::*;
const ALL: [Kind; 10] = [Local, Stats, World, Weather, Apps, Note, Watch, Month, Power, Uptime];
impl Kind {
    fn enabled(self, c: &WidgetsCfg) -> bool {
        c.desktop
            && match self {
                Local => c.local_clock,
                Stats => c.stats,
                World => c.world_clock,
                Weather => c.weather,
                Apps => c.launcher,
                Note => c.quick_note,
                Watch => c.stopwatch,
                Month => c.month,
                Power => c.power,
                Uptime => c.uptime,
            }
    }
    fn info(self) -> (&'static str, &'static str, char) {
        match self {
            Local => ("local_clock", "Local clock", '\u{e823}'),
            World => ("world_clock", "World clock", '\u{e774}'),
            Stats => ("stats", "System stats", '\u{e9d9}'),
            Weather => ("weather", "Weather", '\u{e753}'),
            Apps => ("launcher", "Quick access", '\u{e71d}'),
            Note => ("quick_note", "Quick note", '\u{e70f}'),
            Watch => ("stopwatch", "Stopwatch", '\u{e916}'),
            Month => ("month", "Calendar", '\u{e787}'),
            Power => ("power", "Battery", '\u{e83f}'),
            Uptime => ("uptime", "Uptime", '\u{e7f8}'),
        }
    }
    fn minimum(self) -> (f32, f32) {
        (
            232.,
            match self {
                Month => 218.,
                Weather | Apps => 174.,
                _ => 152.,
            },
        )
    }
    fn file(self) -> PathBuf {
        #[cfg(not(test))]
        let dir = crate::config::data_dir().join("desktop-widgets");
        #[cfg(test)]
        let dir = std::env::temp_dir().join(format!("holmbar-widget-window-test-{}", std::process::id()));
        dir.join(format!("{}.json", self.info().0))
    }
}

// Positions are virtual desktop pixels (including negative origins), sizes DIPs.
#[derive(Default, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Saved {
    bounds: Option<[i32; 4]>,
    note: String,
    city: String,
    zone: usize,
    apps: [Option<PathBuf>; 4],
}
impl Saved {
    fn read(file: &Path) -> Self {
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn write(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(self)?)?;
        std::fs::rename(tmp, file)
    }
}

const ZONES: &[(&str, chrono_tz::Tz)] = &[
    ("London", chrono_tz::Europe::London),
    ("Paris", chrono_tz::Europe::Paris),
    ("Berlin", chrono_tz::Europe::Berlin),
    ("Cairo", chrono_tz::Africa::Cairo),
    ("Johannesburg", chrono_tz::Africa::Johannesburg),
    ("Istanbul", chrono_tz::Europe::Istanbul),
    ("Moscow", chrono_tz::Europe::Moscow),
    ("Dubai", chrono_tz::Asia::Dubai),
    ("Karachi", chrono_tz::Asia::Karachi),
    ("New Delhi", chrono_tz::Asia::Kolkata),
    ("Kathmandu", chrono_tz::Asia::Kathmandu),
    ("Dhaka", chrono_tz::Asia::Dhaka),
    ("Bangkok", chrono_tz::Asia::Bangkok),
    ("Singapore", chrono_tz::Asia::Singapore),
    ("Beijing", chrono_tz::Asia::Shanghai),
    ("Hong Kong", chrono_tz::Asia::Hong_Kong),
    ("Tokyo", chrono_tz::Asia::Tokyo),
    ("Seoul", chrono_tz::Asia::Seoul),
    ("Sydney", chrono_tz::Australia::Sydney),
    ("Auckland", chrono_tz::Pacific::Auckland),
    ("Honolulu", chrono_tz::Pacific::Honolulu),
    ("Los Angeles", chrono_tz::America::Los_Angeles),
    ("Denver", chrono_tz::America::Denver),
    ("Chicago", chrono_tz::America::Chicago),
    ("Mexico City", chrono_tz::America::Mexico_City),
    ("New York", chrono_tz::America::New_York),
    ("Toronto", chrono_tz::America::Toronto),
    ("São Paulo", chrono_tz::America::Sao_Paulo),
    ("UTC", chrono_tz::UTC),
];

#[derive(Default)]
struct Stopwatch {
    elapsed: Duration,
    since: Option<Instant>,
}
impl Stopwatch {
    fn value(&self, now: Instant) -> Duration {
        self.elapsed + self.since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }
    fn toggle(&mut self, now: Instant) {
        if self.since.is_some() {
            self.elapsed = self.value(now);
            self.since = None
        } else {
            self.since = Some(now)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Step(i32),
    Today,
    Edit,
    Lookup,
    Toggle,
    Reset,
    Slot(usize),
    Remove(usize),
}
enum Reply {
    Forecast(Result<Report, Trouble>),
    Choice(usize, Option<PathBuf>),
    Launched(bool),
}

struct Model {
    kind: Kind,
    saved: Saved,
    hits: Vec<(RectF, Action)>,
    edit: TextBox,
    watch: Stopwatch,
    units: TempUnit,
    forecast: Option<Result<Report, Trouble>>,
    pending: Option<Receiver<Reply>>,
    last_fetch: Option<Instant>,
    month: i32,
    cpu: Option<f32>,
    last_cpu: Option<(u64, u64)>,
    dirty: bool,
    error: Option<&'static str>,
}
impl Model {
    fn new(kind: Kind, mut saved: Saved, cfg: &WidgetsCfg) -> Self {
        saved.zone %= ZONES.len();
        let mut edit = TextBox::default();
        if kind == Note {
            edit.set(&saved.note);
        }
        if kind == Weather {
            edit.set_one_line(true);
            if saved.city.is_empty() {
                saved.city = cfg.place.clone();
            }
            edit.set(&saved.city);
        }
        Self {
            kind,
            saved,
            hits: vec![],
            edit,
            watch: Default::default(),
            units: cfg.units,
            forecast: None,
            pending: None,
            last_fetch: None,
            month: 0,
            cpu: None,
            last_cpu: None,
            dirty: false,
            error: None,
        }
    }
    fn save(&mut self) {
        if self.kind == Note {
            self.saved.note = self.edit.text().into();
        }
        self.dirty = self.saved.write(&self.kind.file()).is_err();
        if self.dirty {
            self.error = Some("Save failed");
        } else if self.error == Some("Save failed") {
            self.error = None;
        }
    }
    fn tick(&mut self) {
        if self.kind == Stats {
            use crate::taskmgr::sys;
            let cur = sys::system_times();
            self.cpu = self.last_cpu.zip(cur).map(|(old, new)| sys::system_cpu(old, new));
            self.last_cpu = cur;
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => self.error = Some("Try again"),
                Ok(Reply::Choice(i, Some(path))) => {
                    if apps::allowed(&path) {
                        self.saved.apps[i] = Some(path);
                        self.save()
                    } else {
                        self.error = Some("Choose an app")
                    }
                }
                Ok(Reply::Choice(_, None)) => {}
                Ok(Reply::Launched(ok)) => {
                    if !ok {
                        self.error = Some("App unavailable")
                    }
                }
                Ok(Reply::Forecast(result)) => self.forecast = Some(result),
            }
            self.pending = None;
        }
        if self.kind == Weather && !self.saved.city.is_empty() && self.last_fetch.is_none_or(|t| t.elapsed() >= Duration::from_secs(900)) {
            let city = self.saved.city.clone();
            self.last_fetch = Some(Instant::now());
            let (tx, rx) = mpsc::channel();
            self.pending = Some(rx);
            crate::net::spawn("desktop-weather", move || {
                let result = weather::look_up(&city).unwrap_or(Err(Trouble::Offline));
                let _ = tx.send(Reply::Forecast(result));
            });
        }
    }
    fn interval(&self) -> Option<u32> {
        if self.pending.is_some() {
            return Some(250);
        }
        match self.kind {
            Stats => Some(1500),
            Local | World => Some(1000),
            Watch if self.watch.since.is_some() => Some(50),
            Month | Power | Uptime => Some(15000),
            Weather if !self.saved.city.is_empty() => Some(60000),
            _ => None,
        }
    }
    fn act(&mut self, a: Action) {
        self.error = None;
        match a {
            Action::Step(by) if self.kind == World => {
                self.saved.zone = (self.saved.zone as i32 + by).rem_euclid(ZONES.len() as i32) as usize;
                self.save();
            }
            Action::Step(by) => self.month = (self.month + by).clamp(-1200, 1200),
            Action::Today => self.month = 0,
            Action::Reset => self.watch = Stopwatch::default(),
            Action::Toggle => self.watch.toggle(Instant::now()),
            Action::Lookup => {
                if self.pending.is_some() && self.edit.text().trim() == self.saved.city {
                    return;
                }
                self.saved.city = self.edit.text().trim().chars().take(100).collect();
                self.edit.set(&self.saved.city);
                self.edit.keys.let_go();
                self.forecast = None;
                self.last_fetch = None;
                self.pending = None;
                self.save();
                self.tick();
            }
            Action::Remove(i) if self.pending.is_none() => {
                self.saved.apps[i] = None;
                self.save();
            }
            Action::Slot(i) if self.pending.is_none() => self.pending = Some(apps::open(i, self.saved.apps[i].clone())),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_widgets_are_opt_in_and_individually_configurable() {
        let c = crate::config::parse("[widgets]\nplace='London'\nunits='celsius'\n").unwrap();
        assert!(ALL.iter().all(|k| !k.enabled(&c.widgets)));
        for kind in ALL {
            let text = format!("[widgets]\ndesktop=true\n{}=true\n", kind.info().0);
            assert!(kind.enabled(&crate::config::parse(&text).unwrap().widgets));
            let text = text.replace(&format!("{}=true", kind.info().0), &format!("{}=false", kind.info().0));
            assert!(!kind.enabled(&crate::config::parse(&text).unwrap().widgets));
        }
    }
    #[test]
    fn world_clock_offsets_in_january_and_july() {
        use chrono::{TimeZone, Utc};
        // Minutes east of UTC. Include fractional zones and both hemispheres.
        let offsets = [
            (0, 60),
            (60, 120),
            (60, 120),
            (120, 180),
            (120, 120),
            (180, 180),
            (180, 180),
            (240, 240),
            (300, 300),
            (330, 330),
            (345, 345),
            (360, 360),
            (420, 420),
            (480, 480),
            (480, 480),
            (480, 480),
            (540, 540),
            (540, 540),
            (660, 600),
            (780, 720),
            (-600, -600),
            (-480, -420),
            (-420, -360),
            (-360, -300),
            (-360, -360),
            (-300, -240),
            (-300, -240),
            (-180, -180),
            (0, 0),
        ];
        assert_eq!(ZONES.len(), offsets.len());
        for (&(name, zone), (jan, jul)) in ZONES.iter().zip(offsets) {
            for (month, expected) in [(1, jan), (7, jul)] {
                let at = Utc.with_ymd_and_hms(2026, month, 15, 12, 0, 0).unwrap();
                let local = at.with_timezone(&zone).naive_local();
                assert_eq!((local - at.naive_utc()).num_minutes(), expected, "{name}");
            }
        }
    }

    #[test]
    fn watch_pauses_without_counting_the_gap() {
        let mut watch = Stopwatch::default();
        let start = Instant::now();
        watch.toggle(start);
        watch.toggle(start + Duration::from_secs(5));
        assert_eq!(watch.value(start + Duration::from_secs(9)).as_secs(), 5);
        watch.toggle(start + Duration::from_secs(12));
        assert_eq!(watch.value(start + Duration::from_secs(14)).as_secs(), 7);
    }
    #[test]
    fn four_slots_and_local_data_round_trip() {
        let mut state = Saved {
            bounds: Some([-428, 10, 308, 216]),
            note: "नमस्ते\nhello".into(),
            zone: 4,
            ..Default::default()
        };
        for (i, slot) in state.apps.iter_mut().enumerate() {
            let p = PathBuf::from(format!(r"C:\Apps\Test {i}.EXE"));
            assert!(apps::allowed(&p));
            *slot = Some(p);
        }
        assert!(apps::allowed(Path::new(r"C:\Tools\Program.lnk")));
        assert!(!apps::allowed(Path::new("https://example.com/a.exe")));
        assert!(!apps::allowed(Path::new(r"C:\Test.cmd")));
        let file = std::env::temp_dir().join(format!("holmbar-widget-test-{}.json", std::process::id()));
        state.write(&file).unwrap();
        state.apps[2] = None;
        state.write(&file).unwrap();
        assert_eq!(state, Saved::read(&file));
        std::fs::remove_file(file).unwrap();
    }
    #[test]
    fn render_widgets_on_scaled_displays() {
        use crate::ui::painter::shot;
        let dev = shot::device();
        for kind in ALL {
            let mut model = Model::new(kind, Saved::default(), &WidgetsCfg::default());
            if kind == Weather {
                model.forecast = Some(Ok(Report {
                    place: "Mumbai".into(),
                    country: "IN".into(),
                    now: 28.,
                    feels: 29.,
                    sky: crate::widgets::sky::Sky::Partly,
                    words: "Partly cloudy",
                    is_day: true,
                    days: vec![],
                }));
            }
            if kind == Apps {
                model.saved.apps[0] = Some("Calculator.exe".into());
            }
            for scale in [1., 1.5, 2.] {
                let (w, h) = kind.minimum();
                let px = ((w * scale) as u32, (h * scale) as u32);
                let data = shot::drawn(&dev, px, scale, (0, 0), crate::config::Rgba(0, 0, 0, 0), |p| model.draw(p, w, h));
                assert!(data.chunks_exact(4).any(|px| px[3] > 100));
                assert!(model.hits.iter().all(|(r, _)| r.x >= 0. && r.y >= 0. && r.x + r.w <= w && r.y + r.h <= h));
                if kind == Apps {
                    assert_eq!(model.hits.iter().filter(|(_, a)| matches!(a, Action::Slot(_))).count(), 4)
                }
                if scale == 1.5 && std::env::var_os("HOLMBAR_WIDGET_SHOTS").is_some() {
                    std::fs::write(format!(".tmp/widget-{}.bgra", kind.info().0), data).unwrap();
                }
            }
        }
    }
}
