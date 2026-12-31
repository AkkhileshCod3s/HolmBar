//! Original articulated pets. All distances in the gait model are in animal-local units.
mod art;
mod stage;
pub use stage::{Stage, clock_area};

use crate::{
    config::{IslandCfg, Rgba},
    ui::painter::Painter,
};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Cat,
    Dog,
    Monkey,
    Wolf,
    Panda,
    Bear,
    Chicken,
    Duck,
    Cow,
    Rabbit,
    Fox,
    Penguin,
    Frog,
}
use Kind::*;

#[derive(Clone, Copy)]
pub struct Breed {
    pub name: &'static str,
    kind: Kind,
    coats: [u32; 3],
    stride: f32,
    period: f32,
    jump: f32,
    air: f32,
    stance: f32,
}
macro_rules! breed {
    ($k:ident,$a:expr,$b:expr,$c:expr,$s:expr,$p:expr,$j:expr,$air:expr,$d:expr) => {
        Breed {
            name: stringify!($k),
            kind: $k,
            coats: [$a, $b, $c],
            stride: $s,
            period: $p,
            jump: $j,
            air: $air,
            stance: $d,
        }
    };
}
pub const BREEDS: [Breed; 13] = [
    breed!(
        Cat, 0xf9a252, 0x98a8be, 0xf9e5c6, 15., 0.68, 10., 0.48, 0.58
    ),
    breed!(Dog, 0xe4a568, 0xc38255, 0xf6dcab, 18., 0.54, 9., 0.44, 0.47),
    breed!(
        Monkey, 0xaf7046, 0xebad69, 0x856458, 21., 0.60, 16., 0.70, 0.54
    ),
    breed!(
        Wolf, 0x8899b3, 0xccdbe0, 0x716c80, 23., 0.73, 11., 0.54, 0.53
    ),
    breed!(
        Panda, 0xfff9eb, 0xe5cdfb, 0xb7e7d9, 10., 0.95, 5., 0.39, 0.69
    ),
    breed!(
        Bear, 0xb07b56, 0xf7eddd, 0x836352, 16., 1.05, 6., 0.42, 0.71
    ),
    breed!(
        Chicken, 0xfff7e1, 0xe5ab5d, 0xb2c9db, 10., 0.39, 8., 0.51, 0.55
    ),
    breed!(
        Duck, 0xffd45e, 0x78bdae, 0xf6f4ec, 11., 0.74, 6., 0.38, 0.62
    ),
    breed!(Cow, 0xfff8eb, 0xe8b188, 0xb5d5ec, 14., 0.97, 4., 0.37, 0.70),
    breed!(
        Rabbit, 0xf3e9dc, 0xacb6d0, 0xe3a883, 22., 0.76, 13., 0.49, 0.36
    ),
    breed!(
        Fox, 0xf77b39, 0xf2d3b3, 0x99a0bb, 20., 0.58, 15., 0.59, 0.45
    ),
    breed!(
        Penguin, 0x52647c, 0x7973a6, 0x428e99, 9., 0.72, 7., 0.40, 0.63
    ),
    breed!(
        Frog, 0x80cf61, 0x43c4a2, 0xe3c44b, 42., 1.64, 17., 0.69, 0.58
    ),
];
pub const COLORS: [&str; 3] = ["natural", "soft", "bright"];
pub fn chosen(c: &IslandCfg) -> Breed {
    BREEDS
        .iter()
        .find(|b| b.name == c.pet_kind)
        .copied()
        .unwrap_or(BREEDS[0])
}
pub fn color(c: &IslandCfg) -> usize {
    COLORS.iter().position(|v| *v == c.pet_color).unwrap_or(0)
}
fn rgb(v: u32) -> Rgba {
    Rgba((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}
pub fn seconds() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    (START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        % 86400.) as f32
}

#[derive(Clone, Copy)]
struct Pose {
    x: f32,
    facing: f32,
    phase: f32,
    lift: f32,
    time: f32,
    moving: bool,
    slide: bool,
    idle: f32,
}
fn arc(t: f32) -> f32 {
    4. * t * (1. - t)
}
impl Breed {
    pub fn coat(self, i: usize) -> Rgba {
        rgb(self.coats[i])
    }
    fn timing(self, span: f32) -> (f32, f32, f32) {
        if matches!(self.kind, Rabbit | Frog) {
            return ((span / self.stride).ceil() * self.period, 0., 0.);
        }
        let speed = self.stride / self.period;
        let jump = (speed * self.air * 1.6).min(span * 0.48);
        ((span - jump) / speed, self.air, jump)
    }
    // Walk a measured distance. During stance the foot's local displacement
    // exactly cancels the body's travel, even after changing scale or tempo.
    fn pose(self, time: f32, span: f32) -> Pose {
        let span = span.max(0.);
        let (walk, air, jump_distance) = self.timing(span);
        let speed = self.stride / self.period;
        let hop = matches!(self.kind, Rabbit | Frog);
        let rest = match self.kind {
            Panda => 2.3,
            Chicken => 1.55,
            Frog => 1.1,
            Fox => 0.95,
            _ => 1.35,
        };
        let leg = walk + air + rest;
        let back = (time / leg).floor() as i32 % 2 != 0;
        let t = time % leg;
        let moving = t < walk + air;
        let idle = (t - walk - air).max(0.);
        let slide = self.kind == Penguin && back && t < walk * 0.6;
        let (x, lift, phase) = if hop {
            let k = t.min(walk) / self.period;
            let u = ((k.fract() - self.stance) / (1. - self.stance)).clamp(0., 1.);
            let start = k.floor() * self.stride;
            (
                start + (span - start).clamp(0., self.stride) * u,
                arc(u) * self.jump,
                k.fract(),
            )
        } else {
            let u = ((t - walk * 0.55) / air).clamp(0., 1.);
            let ground = (t - air * u).min(walk) * speed;
            (
                ground + jump_distance * u,
                arc(u) * self.jump,
                (ground / self.stride).fract(),
            )
        };
        let turn = ((idle - rest + 0.38) / 0.38).clamp(0., 1.);
        let facing = (turn * TAU * 0.5).cos() * if back { -1. } else { 1. };
        Pose {
            x: if back {
                span - x.clamp(0., span)
            } else {
                x.clamp(0., span)
            },
            facing,
            phase,
            lift,
            time,
            moving,
            slide,
            idle,
        }
    }

    fn foot(self, phase: f32) -> (f32, f32) {
        let d = self.stance;
        if phase < d {
            ((d * 0.5 - phase) * self.stride, 0.)
        } else {
            let u = (phase - d) / (1. - d);
            (
                (u * u * (3. - 2. * u) - 0.5) * d * self.stride,
                arc(u) * 3.2,
            )
        }
    }
    pub fn preview(self, p: &mut Painter, x: f32, y: f32, index: usize, t: f32) {
        let pose = self.pose(t, 34.);
        self.paint(p, x + (pose.x - 17.) * 1.05, y, 1.05, index, pose, 1.);
    }
}

#[test]
fn distinct_gaits_keep_their_feet_planted_and_turn_inside_the_lane() {
    for b in BREEDS {
        for i in 0..2400 {
            let a = b.pose(i as f32 * 0.013, 87.);
            assert!((0.0..=87.).contains(&a.x) && a.lift >= 0.);
        }
        let (a, _) = b.foot(0.1);
        let (z, _) = b.foot(0.3);
        assert!((a - z - b.stride * 0.2).abs() < 0.001);
        assert_ne!(b.coat(0), b.coat(1));
        assert_ne!(b.coat(1), b.coat(2));
    }
}

#[test]
fn walking_stance_is_stationary_in_world_coordinates() {
    for b in BREEDS {
        if matches!(b.kind, Rabbit | Frog) {
            continue;
        }
        let position = |t: f32| {
            let a = b.pose(t, 300.);
            let (foot, y) = b.foot(a.phase);
            assert!(a.moving && a.lift == 0. && y == 0.);
            a.x + foot
        };
        assert!(
            (position(b.period * 0.08) - position(b.period * 0.29)).abs() < 0.001,
            "{}",
            b.name
        );
    }
}
