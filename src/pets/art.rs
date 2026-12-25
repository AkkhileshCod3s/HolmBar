//! Small side-view characters drawn from joint positions, without sprite assets.
use super::*;
use crate::layout::RectF;
use windows::Foundation::Numerics::Vector2;

struct Canvas<'a, 'b> {
    p: &'a mut Painter<'b>,
    x: f32,
    y: f32,
    scale: f32,
    face: f32,
}
impl Canvas<'_, '_> {
    fn at(&self, x: f32, y: f32) -> Vector2 {
        Vector2 {
            x: self.x + x * self.scale * self.face,
            y: self.y - y * self.scale,
        }
    }
    fn oval(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        let a = self.at(x, y);
        let w = w * self.scale * (0.72 + 0.28 * self.face.abs());
        let h = h * self.scale;
        self.p.round_rect(
            RectF {
                x: a.x - w * 0.5,
                y: a.y - h * 0.5,
                w,
                h,
            },
            w.min(h) * 0.49,
            c,
        );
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
impl Breed {
    pub(super) fn paint(
        self,
        p: &mut Painter,
        x: f32,
        ground: f32,
        s: f32,
        index: usize,
        a: Pose,
        jump_scale: f32,
    ) {
        let kind = self.kind;
        let coat = self.coat(index);
        let ink = rgb(0x292431);
        let cream = rgb(0xfff2da);
        let gold = rgb(0xffa337);
        let pink = rgb(0xf69c98);
        let shade = Rgba(coat.0 / 3 * 2, coat.1 / 3 * 2, coat.2 / 3 * 2, 255);
        let t = a.time;
        let f = a.phase * TAU;
        let step = if a.moving { f.sin() } else { 0. };
        let bounce = step.abs();
        let up = a.lift / self.jump;
        let calm = if a.moving {
            0.
        } else {
            (a.idle * 3.).sin().max(0.)
        };
        let mut g = Canvas {
            p,
            x,
            y: ground - a.lift * s * jump_scale,
            scale: s,
            face: a.facing,
        };
        let breath = 0.38 * (t * (2.1 + self.period)).sin();
        let blink = (t % 3.7) < 0.13;
        let eye = if blink { 0.55 } else { 2.7 };
        // Body centre, head, length and depth. Feet remain on the baseline
        // while shoulders, hips and neck move independently.
        let (body, hx, hy, w, h) = match kind {
            Cat => (10. + bounce * 0.6, 8., 15. + step * 0.45 + calm, 19., 10.),
            Dog => (10. + bounce * 2., 8., 15. + bounce * 2.2 + calm, 18., 11.),
            Monkey => (
                12. + bounce * 1.5,
                7. + step,
                16. + 2. * step + 3. * up,
                15.,
                12.,
            ),
            Wolf => (
                11. + bounce * 0.5,
                10.,
                12. + step * 0.5 + calm * 3.,
                21.,
                10.,
            ),
            Panda => (
                10. + bounce - calm * 3.,
                6. + step,
                16. + bounce - calm * 2.,
                19.,
                16.,
            ),
            Bear => (12. + bounce * 0.8, 8., 14. + 1.2 * step - calm, 22., 16.),
            Chicken => (
                10. + bounce,
                6. + bounce * 2. + calm * 3.,
                18. + step * 1.6 - calm * 12.,
                15.,
                13.,
            ),
            Duck => (
                8. + bounce,
                6. + step * 1.6,
                15. + bounce + calm * 1.8,
                17.,
                11.,
            ),
            Cow => (13. + bounce * 0.5, 9., 15. + step - calm * 5., 22., 13.),
            Rabbit => (
                8. + up * 2.,
                6. + up,
                13. + up * 2. + calm,
                16. + up * 2.,
                13.,
            ),
            Fox => (
                10. + bounce * 1.2 - up,
                9. + up,
                14. + bounce - up * 4. - calm * 2.,
                17.,
                10.,
            ),
            Penguin if a.slide => (6., 8., 8., 20., 10.),
            Penguin => (11. + bounce, 2. + step * 2., 19. + bounce + calm, 15., 19.),
            Frog => (
                6. + up * 2.,
                5. + up * 2.,
                9. + up * 2. + calm,
                16. + up * 3.,
                10.,
            ),
        };
        let b = body + breath;
        let y = hy + breath;
        let sway = (t * 4.).sin();
        match kind {
            Cat => g.path(
                &[
                    (-7., b),
                    (-12., b + 2.),
                    (-15., b + 7.),
                    (-14. + sway * 2., b + 12.),
                    (-11. + sway * 2., b + 13.),
                ],
                2.8,
                coat,
            ),
            Dog => g.path(
                &[
                    (-7., b),
                    (-12., b + 4.),
                    (-14. + (t * 14.).sin() * 3., b + 8. + (t * 14.).cos() * 2.),
                ],
                3.7,
                coat,
            ),
            Monkey => g.path(
                &[
                    (-6., b),
                    (-12., b + 3.),
                    (-15., b + 9. + step),
                    (-13., b + 14. + step),
                    (-8., b + 14.),
                    (-8., b + 10.),
                    (-11., b + 10.),
                ],
                2.5,
                coat,
            ),
            Wolf => g.path(
                &[
                    (-7., b + 3.),
                    (-14., b + 1.),
                    (-18., b - 4. + sway),
                    (-11., b - 3.),
                    (-6., b),
                ],
                0.,
                shade,
            ),
            Fox => {
                g.path(
                    &[
                        (-6., b),
                        (-12., b + 7. + sway),
                        (-18., b + 7.),
                        (-15., b - 1.),
                        (-9., b - 3.),
                    ],
                    0.,
                    coat,
                );
                g.path(
                    &[(-18., b + 7.), (-12., b + 7. + sway), (-15., b + 1.)],
                    0.,
                    cream,
                );
            }
            Cow => {
                g.path(
                    &[(-8., b + 4.), (-12., b + 2.), (-13. + 2. * sway, b - 5.)],
                    1.4,
                    shade,
                );
                g.oval(-13. + 2. * sway, b - 6., 3., 5., ink);
            }
            Chicken | Duck => g.path(
                &[
                    (-4., b + 1.),
                    (-13., b + 6. + sway),
                    (-10., b),
                    (-5., b - 3.),
                ],
                0.,
                shade,
            ),
            Rabbit | Panda | Bear => g.oval(
                -9.,
                b + 1.,
                5.,
                5.,
                if kind == Rabbit { cream } else { shade },
            ),
            _ => {}
        }
        let bird = matches!(kind, Chicken | Duck | Penguin);
        let hopper = matches!(kind, Frog | Rabbit);
        let leg = if bird {
            gold
        } else if matches!(kind, Panda | Fox) {
            ink
        } else {
            shade
        };
        let thick = match kind {
            Bear | Panda => 5.5,
            Chicken => 1.5,
            Duck => 2.4,
            _ => 3.2,
        };
        let lean = match kind {
            Duck => step * 1.9,
            Penguin => step * 2.1,
            Panda => step * 1.3,
            _ => 0.,
        };
        for i in 0..if bird { 2 } else { 4 } {
            let front = i % 2 == 1;
            let far = i >= 2;
            let offset = if matches!(kind, Dog | Fox) {
                0.5
            } else if kind == Monkey {
                0.34
            } else {
                0.24
            };
            let phase = (a.phase
                + if far { 0.5 } else { 0. }
                + if front {
                    if bird { 0.5 } else { offset }
                } else {
                    0.
                })
            .fract();
            let (mut dx, mut dy) = if a.moving && !hopper && !a.slide {
                self.foot(phase)
            } else {
                (0., 0.)
            };
            if up > 0. {
                dx = if front {
                    up * if kind == Monkey { 7. } else { 4. }
                } else {
                    -up * 5.
                };
                dy = if front { up * 3. } else { up };
            }
            // Long-reaching forearms lead a monkey's leap. The frog pushes
            // off with its hind legs extended, then folds them on landing.
            if kind == Monkey && front && up > 0. {
                dy += up * (12. + if far { 4. } else { -2. });
            }
            if kind == Frog && !front {
                dx -= 5. * up;
            }
            let hip = if bird {
                if a.slide { -8. } else { 0. }
            } else if front {
                5.
            } else {
                -6.
            };
            let toe = hip + dx;
            let c = if far && !bird { shade } else { leg };
            g.path(
                &[
                    (hip, b),
                    (
                        hip + dx * 0.45 + if front { 0.8 } else { -1. },
                        b * 0.52 + dy * 0.5,
                    ),
                    (toe, 1.5 + dy),
                ],
                thick,
                c,
            );
            g.oval(
                toe + 1.,
                1.4 + dy,
                if bird || hopper { 6. } else { 4.3 },
                2.7,
                if kind == Cow { ink } else { c },
            );
        }
        g.oval(lean - 1., b, w, h, coat);
        match kind {
            Penguin => {
                g.oval(lean + 1., b - 1., w * 0.70, h * 0.82, cream);
                g.oval(
                    lean - 5. - step * 2.,
                    b,
                    5.,
                    if a.slide { 5. } else { 11. - up * 5. },
                    shade,
                );
            }
            Duck | Chicken => g.oval(-3. + lean, b + 0.5, 10., 6. + up * 3., shade),
            Cow => {
                for (x, y, d) in [(-6., 3., 6.), (1., -2., 5.), (3., 4., 3.)] {
                    g.oval(x, b + y, d, d, ink);
                }
            }
            Frog | Rabbit => g.oval(-5., b - 1., 9., 9. - up * 3., shade),
            Cat => {
                for x in [-6., -2., 2.] {
                    g.oval(x, b + 3.1, 1.8, 3.6, shade);
                }
            }
            Panda => g.oval(3., b, 6., 15., ink),
            Dog => g.oval(5., b + 1., 3., 10., rgb(0xe85951)),
            Fox | Wolf => g.path(&[(4., b + 4.), (10., b + 2.), (7., b - 5.)], 0., cream),
            _ => {}
        }
        if kind == Chicken {
            g.path(&[(3., b + 1.), (hx, y)], 6., coat);
            for j in [-2., 0., 2.] {
                g.oval(hx + j, y + 5., 3., 4. - j.abs() * 0.5, rgb(0xf35049));
            }
        }
        match kind {
            Cat | Fox | Wolf => {
                for q in [-4., 2.] {
                    let x = hx + q;
                    g.path(
                        &[
                            (x - 2., y + 2.),
                            (x - 2. + sway * 0.5, y + 10.),
                            (x + 4., y + 4.),
                        ],
                        0.,
                        coat,
                    );
                    g.path(
                        &[(x - 1., y + 4.), (x - 1., y + 8.), (x + 2., y + 4.)],
                        0.,
                        pink,
                    );
                }
            }
            Bear | Monkey | Panda | Cow => {
                for side in [-1., 1.] {
                    let x = hx + side * 5.;
                    let ey = y + if kind == Monkey { 0. } else { 4. };
                    if kind == Cow {
                        g.oval(x, ey + 2., 2.8, 5., cream);
                    }
                    g.oval(x, ey, 6., 5.5, if kind == Panda { ink } else { shade });
                    if kind == Monkey {
                        g.oval(x, ey, 3.5, 3.5, pink);
                    }
                }
            }
            Rabbit => {
                for j in [-1., 1.] {
                    let x = hx + j * 2.6;
                    let ex = x - 1.5 - up * 4. + sway;
                    g.path(&[(x, y + 3.), (ex, y + 13. - up * 2.)], 4., coat);
                    g.path(&[(x, y + 5.), (ex, y + 12. - up * 2.)], 1.6, pink);
                }
            }
            _ => {}
        }
        g.oval(
            hx,
            y,
            if kind == Chicken { 10. } else { 13. },
            if kind == Frog { 9. } else { 12. },
            coat,
        );
        match kind {
            Dog => g.oval(hx - 4. - step, y - 0.5 + up * 3., 6., 10., shade),
            Monkey | Penguin => g.oval(hx + 1., y - 1., 10., 9., cream),
            Frog => {
                for j in [-3., 3.] {
                    g.oval(hx + j, y + 4., 5.8, 6., coat);
                    g.oval(hx + j, y + 4., 4., 4., cream);
                }
            }
            Panda => {
                for j in [-2.5, 3.] {
                    g.oval(hx + j, y + 1., 4.8, 5.5, ink);
                }
            }
            _ => {}
        }
        if bird {
            g.oval(
                hx + 6.,
                y - 1.,
                if kind == Duck { 8. } else { 5. },
                3.,
                gold,
            );
        } else if kind == Cow {
            g.oval(hx + 2., y - 3., 11., 6., pink);
            for j in [0., 4.] {
                g.oval(hx + j, y - 3., 1.5, 1.8, ink);
            }
        } else if kind == Frog {
            g.path(&[(hx - 2., y), (hx + 1., y - 1.), (hx + 4., y)], 1., ink);
        } else {
            let nose = if matches!(kind, Dog | Wolf | Fox) {
                7.
            } else {
                4.
            };
            g.oval(hx + nose - 2., y - 2., 7., 5., cream);
            g.oval(
                hx + nose,
                y - 1.,
                2.6,
                2.,
                if matches!(kind, Cat | Rabbit) {
                    pink
                } else {
                    ink
                },
            );
        }
        let ey = y + if kind == Frog { 4. } else { 1.5 };
        let ec = if kind == Panda { cream } else { ink };
        g.oval(hx + if kind == Frog { 3. } else { 2. }, ey, 2.4, eye, ec);
        if matches!(kind, Panda | Monkey | Frog | Cat | Cow) {
            g.oval(hx - 2.8, ey, 2.1, eye, ec);
        }
        if !blink && kind != Panda {
            g.oval(hx + 2.35, ey + 0.55, 0.85, 0.85, cream);
        }
    }
}
