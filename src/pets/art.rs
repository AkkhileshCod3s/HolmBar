//! The supplied artwork is packed offline. Both atlases follow BREEDS order.
//! Motion rows have three idle, walk, run, jump and sit poses, then two sleep poses.
use super::*;
use crate::layout::RectF;

const PORTRAITS: &[u8] = include_bytes!("../../res/pets/portraits.png");
const MOTION: &[u8] = include_bytes!("../../res/pets/motion.png");
const CELL: usize = 64;
const ICON: usize = 112;

fn column(a: Pose) -> usize {
    let cycle = |t: f32| [0, 1, 2, 1][(t * 4.) as usize % 4];
    if a.lift > 0.01 {
        return 9 + ((a.air_phase * 3.) as usize).min(2);
    }
    if !a.moving {
        return match a.idle {
            t if t < 0.45 => cycle(t / 0.45),
            t if t < 1.05 => 12 + cycle((t - 0.45) / 0.60),
            t => 15 + ((t - 1.05) * 2.) as usize % 2,
        };
    }
    let first = if a.running { 6 } else { 3 };
    first + cycle(a.phase)
}

fn sheet(portrait: bool, index: usize) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    // Window threads initialize COM. Direct2D's headless pixel tests do not.
    #[cfg(test)]
    let init = unsafe {
        use windows::Win32::System::Com::*;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok()
    };
    let decoded = crate::render::image::decode_pixels(if portrait { PORTRAITS } else { MOTION }, 2048);
    #[cfg(test)]
    if init {
        unsafe { windows::Win32::System::Com::CoUninitialize() }
    }
    let (w, h, mut px) = decoded?;
    if index != 0 {
        // Tint once at upload, retaining outline, highlights and premultiplied alpha.
        for (y, row) in px.chunks_exact_mut(w as usize * 4).enumerate() {
            for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
                let alpha = pixel[3] as u32;
                if alpha == 0 {
                    continue;
                }
                let light = (pixel[0] as u32 + 2 * pixel[1] as u32 + pixel[2] as u32) / 4;
                if light * 5 < alpha {
                    continue;
                }
                let b = BREEDS[if portrait { x / ICON } else { y / CELL }];
                let Rgba(r, g, blue, _) = b.coat(index);
                for (v, tone) in pixel[..3].iter_mut().zip([blue, g, r]) {
                    let tinted = (light * tone as u32 / 200).min(alpha);
                    *v = ((*v as u32 + 3 * tinted) / 4) as u8;
                }
            }
        }
    }
    Ok((w, h, px))
}

impl Breed {
    fn sprite(self, p: &Painter, portrait: bool, frame: usize, coat: usize, dst: RectF) {
        let row = self.kind as usize;
        let (x, y, side) = if portrait { (row, 0, ICON) } else { (frame, row, CELL) };
        let src = RectF { x: (x * side) as f32, y: (y * side) as f32, w: side as f32, h: side as f32 };
        p.pet_sprite(portrait, coat, src, dst, || {
            let (w, h, px) = sheet(portrait, coat)?;
            crate::render::image::upload_to_context(&p.ctx, w, h, &px)
        });
    }

    pub fn preview(self, p: &mut Painter, x: f32, ground: f32, index: usize) {
        self.sprite(p, true, 0, index, RectF { x: x - 24., y: ground - 48., w: 48., h: 48. });
    }

    pub(super) fn paint(self, p: &mut Painter, x: f32, ground: f32, s: f32, index: usize, a: Pose, jump_scale: f32) {
        let side = 36. * s;
        let bob = if a.moving && a.lift == 0. { (a.phase * TAU).sin().abs() * 0.65 } else { 0. };
        let y = ground - s * (33.75 + a.lift * jump_scale + bob);
        self.sprite(p, false, column(a), index, RectF { x: x - side / 2., y, w: side, h: side });
    }
}

#[test]
fn pet_sheets_cover_all_animals_and_actions() {
    for (portrait, cell, cols, rows) in [(true, ICON, 13, 1), (false, CELL, 17, 13)] {
        let (w, h, pixels) = sheet(portrait, 0).unwrap();
        assert_eq!((w as usize, h as usize), (cols * cell, rows * cell));
        for y in 0..rows {
            for x in 0..cols {
                let visible = (0..cell)
                    .map(|dy| {
                        let start = ((y * cell + dy) * w as usize + x * cell) * 4;
                        pixels[start..start + cell * 4].chunks_exact(4).filter(|px| px[3] > 128).count()
                    })
                    .sum::<usize>();
                assert!(visible > cell * cell / 8 && visible < cell * cell * 9 / 10, "{x} {y}: {visible}");
            }
        }
    }
    for (row, b) in BREEDS.iter().enumerate() {
        assert_eq!(b.kind as usize, row);
    }
}

#[test]
fn pet_motion_uses_supplied_sequences() {
    let mut seen = [false; 17];
    for tick in 0..1200 {
        let mut a = BREEDS[Panda as usize].pose(tick as f32 * 0.01, 90.);
        seen[column(a)] = true;
        a.running = true;
        seen[column(a)] = true;
    }
    assert!(seen.into_iter().all(|used| used), "{seen:?}");
}
