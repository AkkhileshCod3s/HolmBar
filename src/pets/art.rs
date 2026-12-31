//! Original rounded mascots. Coordinates are relative to the feet, in gait units.
use super::*;
use crate::layout::RectF;
use windows::Foundation::Numerics::Vector2;

struct Canvas<'a, 'b> {
    p: &'a mut Painter<'b>,
    x: f32,
    y: f32,
    scale: f32,
}
impl Canvas<'_, '_> {
    fn at(&self, x: f32, y: f32) -> Vector2 {
        Vector2 { x: self.x + x * self.scale, y: self.y - y * self.scale }
    }
    fn oval(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let a = self.at(x, y);
        let w = w * self.scale;
        let h = h * self.scale;
        self.p.round_rect(RectF { x: a.x - w * 0.5, y: a.y - h * 0.5, w, h }, w.min(h) * 0.49, c);
    }
    fn path(&mut self, points: &[(f32, f32)], weight: f32, c: Rgba) {
        let mut pts = [Vector2::default(); 8];
        for (i, (x, y)) in points.iter().enumerate() {
            pts[i] = self.at(*x, *y);
        }
        if weight == 0. {
            self.p.fill_polygon(&pts[..points.len()], c)
        } else {
            self.p.stroke(&pts[..points.len()], weight * self.scale, c);
        }
    }
}

const DARK: Rgba = Rgba(37, 22, 38, 255);
const MILK: Rgba = Rgba(255, 246, 227, 255);

impl Canvas<'_, '_> {
    fn bean(&mut self, x: f32, y: f32, w: f32, h: f32, fill: Rgba, line: Rgba) {
        self.oval(x, y, w + 3., h + 3., line);
        self.oval(x, y, w, h, fill);
    }
    fn ear(&mut self, x: f32, y: f32, side: f32, coat: Rgba, inside: Rgba, ink: Rgba) {
        let outline = [(x - 5. * side, y - 2.), (x + 2. * side, y + 6.), (x + 4. * side, y - 3.)];
        self.path(&outline, 3., ink);
        self.path(&outline, 0., coat);
        self.path(&[(x - 2. * side, y - 1.), (x + 1.6 * side, y + 3.), (x + 2.5 * side, y - 1.)], 0., inside);
    }
}

impl Breed {
    pub(super) fn paint(self, p: &mut Painter, x: f32, ground: f32, s: f32, index: usize, a: Pose, jump_scale: f32) {
        let coat = self.coat(index);
        let ink = Rgba(32 + coat.0 / 5, 16 + coat.1 / 6, 29 + coat.2 / 6, 255);
        let shade = Rgba(coat.0 / 4 * 3, coat.1 / 4 * 3, coat.2 / 4 * 3, 255);
        let pink = rgb(0xff94a5);
        let gold = rgb(0xffab20);
        let t = a.time;
        let f = a.phase * TAU;
        let step = if a.moving { f.sin() } else { 0. };
        let hop = a.lift / self.jump;
        let rest = if a.moving { 0. } else { (a.idle * 3.).sin().max(0.) };
        let look = a.facing;
        let mut g = Canvas { p, x, y: ground, scale: s };
        g.oval(0., 1., 26. - 7. * hop, 3., Rgba(22, 15, 33, 63));
        g.y -= a.lift * s * jump_scale;
        let k = self.kind;
        // Each silhouette has its own squash, lean and cadence.
        let (w, h, sway, bob) = match k {
            Cat => (23., 20., step * 0.5, 0.6 * step.abs()),
            Dog => (24., 19., step, 2. * step.abs()),
            Monkey => (22., 19., step * 1.4, step.abs() + hop * 2.),
            Wolf => (25., 18., step * 0.45, step.abs() * 0.5 - rest),
            Panda => (26., 21. - rest * 2., step * 1.55, step.abs() * 0.8 - rest),
            Bear => (26., 21., step * 0.85, 0.55 * step.abs()),
            Chicken => (21., 22., step + rest * 2., 1.1 * step - rest * 2.),
            Duck => (25., 17., 1.65 * step, step.abs()),
            Cow => (25., 19., step * 0.7, 0.55 * step.abs() - rest),
            Rabbit => (21. + (1. - hop) * 2., 17. + hop * 3., 0., hop),
            Fox => (23., 19. - 2. * hop, step * 0.6, step.abs() * 1.35 - hop),
            Penguin if a.slide => (28., 13., 0., -0.5),
            Penguin => (21., 23., step * 1.6, step.abs()),
            Frog => (26. - hop * 4., 15. + hop * 4., 0., hop * 2.),
        };
        let base = 4.1 + bob + (t * (2.1 + self.period)).sin() * 0.34;
        let top = base + h;
        let mid = base + h * 0.5;
        let cx = sway * look;
        let face = cx + if k == Frog { 1.6 * look } else { 2.35 * look };
        let tail = cx - 11. * look;
        let wag = match k {
            Dog => (t * 13.).sin() * 3.,
            Cow => (t * 3.).sin() * 2.,
            _ => (t * 4.).sin() * 1.6,
        };
        match k {
            Cat | Dog | Monkey | Cow => {
                let curl = [
                    (tail, mid - 4.),
                    (tail - 4. * look, mid - 2.),
                    (tail - 5. * look, mid + 4. + wag),
                    (tail - 3. * look, mid + 6. + wag),
                ];
                let width = if k == Cow { 1.1 } else { 3.3 };
                g.path(&curl, width + 2.6, ink);
                g.path(&curl, width, coat);
                if k == Cow {
                    g.oval(curl[3].0, curl[3].1, 4., 5., ink);
                }
                if k == Monkey {
                    g.bean(curl[3].0, mid + 4. + wag, 3., 3., coat, ink);
                }
            }
            Fox | Wolf => {
                g.bean(tail - 2. * look, mid - 1. + wag, 10., 12., coat, ink);
                g.oval(tail - 3. * look, mid + 2. + wag, 7., 5., MILK);
            }
            Chicken | Duck | Rabbit => {
                g.bean(tail, mid - 2. + step, 7., 7., if k == Chicken { rgb(0xef454d) } else { MILK }, ink)
            }
            _ => {}
        }
        for side in [-1., 1.] {
            let ph = (a.phase + if side < 0. { 0.5 } else { 0. }).fract();
            let (dx, dy) = if !a.moving || matches!(k, Frog | Rabbit) || a.slide { (0., 0.) } else { self.foot(ph) };
            let foot = match k {
                Chicken | Duck | Penguin => gold,
                Panda | Cow => DARK,
                _ => shade,
            };
            if !a.slide {
                g.bean(side * 6.4 + dx * look, 2.7 + dy * 0.85 + hop, 5.6, 3.1, foot, ink);
            }
            let ex = cx + side * 7.6;
            match k {
                Cat | Wolf | Fox => g.ear(ex, top - 2.4, side, coat, if k == Wolf { shade } else { pink }, ink),
                Rabbit => {
                    let x = cx + side * (4.4 + hop) + step;
                    g.bean(x, top + 2.3 - hop, 5.7, 13., coat, ink);
                    g.oval(x, top + 3. - hop, 2.7, 8., pink);
                }
                Bear | Monkey | Panda => {
                    let (x, y) = if k == Monkey { (cx + 11. * side, mid + 2.) } else { (ex, top - 0.6) };
                    g.bean(x, y, 8., 8., if k == Panda { DARK } else { coat }, ink);
                    if k != Panda {
                        g.oval(x, y, 4.8, 4.8, if k == Monkey { pink } else { shade });
                    }
                }
                Cow => {
                    g.bean(ex, top - 0.5, 4., 6., gold, ink);
                    g.bean(cx + side * 11., top - 4., 7., 4., shade, ink);
                }
                _ => {}
            }
        }
        if k == Chicken {
            for d in [-4f32, 4., 0.] {
                g.bean(cx + d, top + 1.5 - d.abs() * 0.55, 6., 6., rgb(0xff3846), rgb(0x801829));
            }
        }
        // Overlapping lobes give the base a wider, flattened shape.
        let lower = h * 0.71;
        for (pad, c) in [(3., ink), (0., shade)] {
            g.oval(cx, base + lower / 2., w + pad, lower + pad, c);
            g.oval(cx, mid, w * 0.88 + pad, h + pad, c);
        }
        g.oval(cx, mid + 0.7, w * 0.88, h - 1.4, coat);
        g.oval(cx, base + lower / 2. + 0.9, w - 0.45, lower - 1.8, coat);
        let fy = mid
            + 1.6
            + match k {
                Chicken => step * 0.85 - rest * 3.,
                Dog => step.abs() * 0.65,
                Monkey => step,
                Frog => 4.,
                _ => 0.,
            };
        match k {
            Panda | Bear | Dog | Cat | Rabbit | Wolf | Fox => g.oval(cx + look, base + 3.9, w * 0.57, 5.8, MILK),
            Monkey | Penguin => {
                g.oval(face, mid - 1., 16., h - 4., MILK);
                for side in [-1., 1.] {
                    g.oval(face + side * 4., fy, 9., 9., MILK);
                }
            }
            Cow => {
                g.oval(cx - 5. * look, top - 4., 8., 6., ink);
                g.oval(cx + 8. * look, base + 5., 5., 6., ink);
            }
            _ => {}
        }
        if k == Fox {
            g.path(&[(cx - 7., top - 1.), (cx, fy - 1.), (cx + 7., top - 1.)], 0., shade);
        }
        if k == Wolf {
            for side in [-1., 1.] {
                let x = cx + side * 10.;
                g.path(&[(x, mid + 3.), (x + side * 4., mid - 2.), (x - side, mid - 4.)], 0., MILK);
            }
        }
        if k == Cat {
            for d in [-3f32, 0., 3.] {
                g.oval(cx + d, top - 2., 1.9, 4. - d.abs() * 0.45, shade);
            }
        }
        if matches!(k, Chicken | Duck | Penguin) {
            g.bean(cx - 8. * look, base + 5. + step, 5.6, 3.7, coat, ink);
        }
        if k == Duck {
            for (dx, dy) in [(-2., 0.), (2., 0.), (0., 2.), (0., -2.)] {
                g.oval(cx - 6. * look + dx, top + dy, 3.6, 3.6, MILK);
            }
            g.oval(cx - 6. * look, top, 3., 3., gold);
        }
        if k == Frog {
            let stem = [(cx, top), (cx + wag, top + 6.)];
            g.path(&stem, 1.8, ink);
            for side in [-1., 1.] {
                g.bean(cx + wag + 2.25 * side, top + 6., 4.3, 3.5, rgb(0x20ad65), rgb(0x125033));
            }
        }
        let blink = (t + 0.5).rem_euclid(3.35 + self.period) < 0.12;
        for side in [-1., 1.] {
            if k == Dog {
                g.bean(cx + side * 11., top - 4.8 + side * step, 4.7, 10., shade, ink);
            }
            let ex = face + side * if matches!(k, Duck | Chicken | Penguin) { 4.9 } else { 4.25 };
            if k == Frog {
                g.bean(ex, fy, 7.4, 7.2, coat, ink);
            }
            if k == Panda {
                g.oval(ex, fy, 7.1, 7.6, DARK);
            }
            if matches!(k, Fox | Wolf) {
                g.oval(ex, fy - 2., 8., 6.5, MILK);
            }
            g.oval(ex + side * 1.2, fy - 3.1, 3.5, 1.8, Rgba(255, 99, 130, 145));
            g.oval(ex, fy, 3.05, if blink { 0.75 } else { 3.8 }, if k == Panda { MILK } else { DARK });
            if !blink && k != Panda {
                g.oval(ex - 0.45, fy + 0.75, 0.85, 0.85, MILK);
            }
        }
        match k {
            Cow => {
                g.bean(face, fy - 3.9, 10., 5.1, pink, ink);
                for dx in [-2., 2.] {
                    g.oval(face + dx, fy - 3.8, 1.3, 1.7, DARK);
                }
            }
            Chicken | Duck | Penguin => {
                g.bean(face + 0.4 * look, fy - 3.2, if k == Duck { 6.2 } else { 4.8 }, 2.4, gold, rgb(0x813b13));
            }
            Frog | Monkey => g.path(
                &[(face - 2., fy - 2.), (face - 1., fy - 3.), (face + 1., fy - 3.), (face + 2., fy - 2.)],
                1.4,
                DARK,
            ),
            _ => {
                if matches!(k, Dog | Wolf | Bear | Panda) {
                    g.oval(face, fy - 2.9, 7., 5.3, MILK);
                }
                if k == Dog {
                    g.oval(face, fy - 4.3, 2.9, 3.3, pink);
                }
                g.oval(face, fy - 1.8, 3.1, 2., if k == Rabbit { pink } else { DARK });
                g.path(
                    &[
                        (face - 2., fy - 3.3),
                        (face - 1., fy - 3.9),
                        (face, fy - 3.1),
                        (face + 1., fy - 3.9),
                        (face + 2., fy - 3.3),
                    ],
                    1.,
                    DARK,
                );
            }
        }
    }
}
