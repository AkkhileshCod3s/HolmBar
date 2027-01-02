//! Only the exposed border is sampled. The interior is ordinary live DWM
//! transparency. No capture of the window itself, no files or network.
use super::device::RenderDevice;
use crate::config::Theme;
use crate::layout::{RectF, RectI};
use crate::tools::capture::{Shot, grab};
use std::{
    cell::RefCell,
    collections::HashMap,
    hash::Hasher,
    rc::{Rc, Weak},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::Foundation::Numerics::Vector2;
use windows::UI::Composition::*;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

pub fn enable_host(hwnd: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
    let on = 1i32;
    unsafe { DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&on as *const i32).cast(), 4).is_ok() }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Shape {
    pub size: Vector2,
    pub offset: Vector2,
    pub origin: Vector2,
    pub body: Vector2,
    pub radius: f32,
    pub scale: f32,
}

impl Shape {
    fn bounds(self, pt: POINT) -> RectI {
        let left = pt.x + self.offset.x.round() as i32;
        let top = pt.y + self.offset.y.round() as i32;
        RectI {
            left,
            top,
            right: left + self.size.x.round() as i32,
            bottom: top + self.size.y.round() as i32,
        }
    }

    fn depth(self) -> f32 {
        (self.size.x.min(self.size.y) * 0.24).min(12. * self.scale)
    }
}

// Snell's law for a rounded glass edge against air. A grazing ray samples
// further beyond the contour than one reaching the flat centre.
fn ray(t: f32) -> f32 {
    let angle = (1. - t.clamp(0., 1.)).asin();
    (angle - (angle.sin() / 1.48).asin()).tan()
}

fn strips(r: RectI, n: i32, screen: RectI) -> [RectI; 4] {
    let (x, y, w, h) = (r.left, r.top, r.right, r.bottom);
    [(x - n, y - n, w + n, y), (x - n, h, w + n, h + n), (x - n, y, x, h), (w, y, w + n, h)].map(|(l, t, r, b)| RectI {
        left: l.max(screen.left),
        top: t.max(screen.top),
        right: r.min(screen.right),
        bottom: b.min(screen.bottom),
    })
}

fn sample(edges: &[Option<Shot>; 4], x: i32, y: i32) -> Option<[u8; 3]> {
    for s in edges.iter().flatten() {
        if s.at.contains(x, y) {
            let k = ((y - s.at.top) * s.at.width() + x - s.at.left) as usize * 4;
            return Some([s.px[k], s.px[k + 1], s.px[k + 2]]);
        }
    }
    None
}

// Signed distance to the rounded body. Follow the outward normal through
// the bevel, including around curved corners and along vertical docks.
fn render(shape: Shape, area: RectI, edges: &[Option<Shot>; 4]) -> Vec<u8> {
    let (w, h) = (area.width(), area.height());
    let (bx, by) = (shape.body.x * 0.5, shape.body.y * 0.5);
    let (cx, cy) = (shape.origin.x + bx, shape.origin.y + by);
    let r = shape.radius.min(bx.min(by));
    let depth = shape.depth();
    let mut out = vec![0; w as usize * h as usize * 4];
    let border = (depth + r + shape.origin.x.abs() + shape.origin.y.abs() + 2.).ceil() as i32;
    for j in 0..h {
        let cut = if j < border || j >= h - border { w } else { border.min(w) };
        for i in (0..cut).chain((w - cut).max(cut)..w) {
            let (x, y) = (i as f32 + 0.5, j as f32 + 0.5);
            let (dx, dy) = (x - cx, y - cy);
            let (qx, qy) = (dx.abs() - bx + r, dy.abs() - by + r);
            let len = qx.max(0.).hypot(qy.max(0.));
            let d = r - len - qx.max(qy).min(0.);
            if !(0.0..depth).contains(&d) {
                continue;
            }
            let (nx, ny) = if len > 0.001 {
                (dx.signum() * qx.max(0.) / len, dy.signum() * qy.max(0.) / len)
            } else if qx > qy {
                (dx.signum(), 0.)
            } else {
                (0., dy.signum())
            };
            let t = d / depth;
            let reach = d + 1.5 + depth * 1.7 * ray(t);
            let sx = (x + nx * reach).floor() as i32;
            let sy = (y + ny * reach).floor() as i32;
            let rgb = sample(edges, area.left + sx, area.top + sy).or_else(|| {
                // A curved corner can project into the unpainted shoulder
                // of the bounding box. Continue to the nearest outside strip.
                if sx < 0 || sx >= w || sy < 0 || sy >= h {
                    return None;
                }
                let (sx, sy) = if nx.abs() > ny.abs() {
                    (if nx < 0. { -1 } else { w }, sy)
                } else {
                    (sx, if ny < 0. { -1 } else { h })
                };
                sample(edges, area.left + sx, area.top + sy)
            });
            let light = (nx * 0.48 + ny * 0.87).abs();
            let glint = (1. - d / (1.6 * shape.scale)).max(0.) * (0.33 + 0.66 * light * light) + 0.13 * (1. - t).powi(3) * light;
            let a = if rgb.is_some() { 0.89 * (1. - t * t * (3. - 2. * t)) } else { 0. };
            let pixel = &mut out[((j * w + i) * 4) as usize..][..4];
            for (v, c) in pixel.iter_mut().zip(rgb.unwrap_or_default()) {
                *v = (glint * 255. + (1. - glint) * a * c as f32) as u8;
            }
            pixel[3] = ((glint + (1. - glint) * a) * 255.) as u8;
        }
    }
    out
}

struct Frame {
    area: RectI,
    fingerprint: u64,
    pixels: Option<Vec<u8>>,
}
struct Job {
    area: RectI,
    shape: Shape,
    previous: Option<u64>,
    reply: mpsc::Sender<Frame>,
    alive: std::sync::Weak<()>,
}
fn worker(rx: mpsc::Receiver<Job>) {
    while let Ok(job) = rx.recv() {
        if job.alive.upgrade().is_none() {
            continue;
        }
        let depth = (job.shape.depth() * 2. + 3.).ceil() as i32;
        let edges = strips(job.area, depth, crate::tools::capture::whole()).map(|r| if r.width() > 0 && r.height() > 0 { grab(r).ok() } else { None });
        // Avoid recomputing the lens or uploading a bitmap over a still desktop.
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for s in edges.iter().flatten() {
            hash.write_i32(s.at.left);
            hash.write_i32(s.at.top);
            hash.write(&s.px);
        }
        let fingerprint = hash.finish();
        let pixels = (job.previous != Some(fingerprint)).then(|| render(job.shape, job.area, &edges));
        let _ = job.reply.send(Frame {
            area: job.area,
            fingerprint,
            pixels,
        });
    }
}

thread_local! {
    static CLIENTS: RefCell<HashMap<usize,Weak<RefCell<State>>>> = RefCell::new(HashMap::new());
    static QUEUE: Option<mpsc::SyncSender<Job>> = {
        let (tx,rx)=mpsc::sync_channel(16);
        std::thread::Builder::new().name("glass".into()).spawn(move ||worker(rx)).ok().map(|_|tx)
    };
}
struct State {
    hwnd: HWND,
    shape: Shape,
    surface: CompositionDrawingSurface,
    dev: RenderDevice,
    root: ContainerVisual,
    pending: Option<mpsc::Receiver<Frame>>,
    last: Option<u64>,
    next: Instant,
    alive: std::sync::Arc<()>,
}
impl State {
    fn tick(&mut self) -> Result<()> {
        let mut pt = POINT::default();
        unsafe {
            if !IsWindowVisible(self.hwnd).as_bool()
                || IsIconic(self.hwnd).as_bool()
                || !self.root.IsVisible()?
                || self.root.Opacity()? < 0.01
                || !ClientToScreen(self.hwnd, &mut pt).as_bool()
            {
                return Ok(());
            }
        }
        let area = self.shape.bounds(pt);
        if let Some(rx) = self.pending.take() {
            match rx.try_recv() {
                Ok(frame) if frame.area == area => {
                    if let Some(px) = frame.pixels {
                        let (w, h) = (area.width() as u32, area.height() as u32);
                        let bmp = super::image::upload_pbgra(&self.dev, w, h, &px)?;
                        crate::ui::painter::draw_on(&self.surface, &self.dev.dwrite, &Default::default(), &Theme::default(), 1., |p| {
                            p.scaled_image(
                                &bmp,
                                RectF {
                                    x: 0.,
                                    y: 0.,
                                    w: w as f32,
                                    h: h as f32,
                                },
                            );
                        })?;
                        self.last = Some(frame.fingerprint);
                    } else {
                        self.next = Instant::now() + Duration::from_millis(350);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.pending = Some(rx);
                    return Ok(());
                }
                _ => {}
            }
        }
        if Instant::now() >= self.next {
            let (tx, rx) = mpsc::channel();
            let job = Job {
                area,
                shape: self.shape,
                previous: self.last,
                reply: tx,
                alive: std::sync::Arc::downgrade(&self.alive),
            };
            if QUEUE.with(|q| q.as_ref().is_some_and(|q| q.try_send(job).is_ok())) {
                self.pending = Some(rx);
            }
        }
        Ok(())
    }
}
unsafe extern "system" fn timer(_: HWND, _: u32, id: usize, _: u32) {
    let state = CLIENTS.with(|m| m.borrow().get(&id).and_then(Weak::upgrade));
    if let Some(rc) = state
        && let Ok(mut state) = rc.try_borrow_mut()
    {
        let _ = state.tick();
    }
}
pub struct Rim {
    id: usize,
    state: Rc<RefCell<State>>,
    pub layer: SpriteVisual,
}
impl Rim {
    pub fn new(dev: &RenderDevice, hwnd: HWND, shape: Shape, root: &ContainerVisual) -> Result<Self> {
        let size = shape.size;
        let surface = dev.create_surface(size.x.round(), size.y.round())?;
        let layer = dev.compositor.CreateSpriteVisual()?;
        layer.SetRelativeSizeAdjustment(Vector2 { x: 1., y: 1. })?;
        layer.SetBrush(&dev.compositor.CreateSurfaceBrushWithSurface(&surface)?)?;
        let state = Rc::new(RefCell::new(State {
            hwnd,
            shape,
            surface,
            dev: dev.clone(),
            root: root.clone(),
            pending: None,
            last: None,
            next: Instant::now(),
            alive: Default::default(),
        }));
        let id = unsafe { SetTimer(None, 0, 75, Some(timer)) };
        if id == 0 {
            return Err(windows::core::Error::from_thread());
        }
        CLIENTS.with(|m| m.borrow_mut().insert(id, Rc::downgrade(&state)));
        Ok(Self { id, state, layer })
    }
    pub fn shape(&self) -> Shape {
        self.state.borrow().shape
    }
}
impl Drop for Rim {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(None, self.id);
        }
        let _ = CLIENTS.try_with(|m| m.borrow_mut().remove(&self.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bevel_bends_light_and_keeps_content_clear() {
        assert_eq!(ray(1.), 0.);
        assert!(ray(0.) > 2. * ray(0.5));
        for (x, y, radius) in [(240., 32., 16.), (64., 600., 24.), (880., 64., 24.), (300., 220., 16.)] {
            let size = Vector2 { x, y };
            let shape = Shape {
                size,
                body: size,
                radius,
                scale: 1.,
                ..Default::default()
            };
            let area = shape.bounds(POINT { x: -150, y: 100 });
            let edges = strips(
                area,
                28,
                RectI {
                    left: -2000,
                    right: 2000,
                    top: 0,
                    bottom: 1800,
                },
            )
            .map(|at| {
                assert!(at.right <= area.left || at.left >= area.right || at.bottom <= area.top || at.top >= area.bottom);
                Some(Shot {
                    at,
                    px: vec![255; (at.width() * at.height() * 4) as usize],
                })
            });
            let px = render(shape, area, &edges);
            let alpha = |i: i32, j: i32| px[((j * area.width() + i) * 4 + 3) as usize];
            assert_eq!(alpha(area.width() / 2, area.height() / 2), 0);
            assert!(alpha(area.width() / 2, 1) > 150);
            assert!(alpha(1, area.height() / 2) > 150);
            assert_eq!(alpha(0, 0), 0);
            assert!(px.chunks_exact(4).all(|p| p[..3].iter().all(|c| *c <= p[3])));
        }
    }
    #[test]
    fn flush_edges_never_read_past_the_screen() {
        let screen = RectI {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let dock = RectI { top: 1016, ..screen };
        let bands = strips(dock, 24, screen);
        assert_eq!(bands[0].height(), 24);
        assert_eq!(bands[1].height(), 0);
        assert_eq!(bands[2].width(), 0);
        assert_eq!(bands[3].width(), 0);
    }
}
