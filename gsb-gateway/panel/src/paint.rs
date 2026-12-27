//! Scenery drawn either live (`Shape`, the desktop) or once into an image
//! (`Raster`, phones). Rune splits every shape gradient into triangles and
//! blends them again on each frame; a phone's GPU spends most of a frame on
//! that, while a finished image costs one textured rectangle.
use std::f32::consts::TAU;

use rune::{Color, LineCap, Path, Pixels, Shape, ShapeGradient};

pub type P = [f32; 2];

/// Positions along a gradient, 0 to 1, and their colours.
pub type Stops<'a> = &'a [(f32, Color)];

pub trait Paint {
    /// Fills everything, from `a` to `b`.
    fn linear(&mut self, a: P, b: P, stops: Stops);
    /// Fills everything, from `c` out to the radii `r`.
    fn radial(&mut self, c: P, r: P, stops: Stops);
    fn disc(&mut self, c: P, r: f32, color: Color);
    /// A disc coloured by a radial gradient with a centre and radius of its own.
    fn ball(&mut self, c: P, r: f32, from: P, reach: f32, stops: Stops);
    fn arc(&mut self, c: P, r: f32, start: f32, end: f32, width: f32, cap: LineCap, color: Color);
    fn line(&mut self, a: P, b: P, width: f32, cap: LineCap, color: Color);
    fn polygon(&mut self, points: Vec<P>, color: Color);
}

/// Draws with Rune's canvas; `size` is what the full-size fills cover.
pub struct Live { pub shape: Shape, pub size: P }

impl Live {
    pub fn new(size: P) -> Live { Live { shape: Shape::new(), size } }

    fn add(&mut self, f: impl FnOnce(Shape) -> Shape) { self.shape = f(std::mem::take(&mut self.shape)); }
}

impl Paint for Live {
    fn linear(&mut self, a: P, b: P, stops: Stops) {
        let all = [0.0, 0.0, self.size[0], self.size[1]];
        self.add(|s| s.rect_gradient(all, ShapeGradient::linear(a, b, stops)));
    }
    fn radial(&mut self, c: P, r: P, stops: Stops) {
        let all = [0.0, 0.0, self.size[0], self.size[1]];
        self.add(|s| s.rect_gradient(all, ShapeGradient::radial(c, r, stops)));
    }
    fn disc(&mut self, [x, y]: P, r: f32, color: Color) { self.add(|s| s.rounded_rect([x - r, y - r, r * 2.0, r * 2.0], r, color)); }
    fn ball(&mut self, [x, y]: P, r: f32, from: P, reach: f32, stops: Stops) {
        self.add(|s| s.rounded_rect_gradient([x - r, y - r, r * 2.0, r * 2.0], r, ShapeGradient::radial(from, reach, stops)));
    }
    fn arc(&mut self, c: P, r: f32, start: f32, end: f32, width: f32, cap: LineCap, color: Color) {
        self.add(|s| s.stroke_path(&Path::arc(c, r, start, end), width, cap, color));
    }
    fn line(&mut self, a: P, b: P, width: f32, cap: LineCap, color: Color) { self.add(|s| s.line(a, b, width, cap, color)); }
    fn polygon(&mut self, points: Vec<P>, color: Color) { self.add(|s| s.fill_path(&Path::new().polygon(points), color)); }
}

type Rgba = [f32; 4];

fn ramp(stops: Stops) -> Vec<(f32, Rgba)> { stops.iter().map(|(t, c)| (*t, c.premul_srgb(1.0))).collect() }

fn at(ramp: &[(f32, Rgba)], t: f32) -> Rgba {
    let i = ramp.partition_point(|s| s.0 < t);
    if i == 0 { return ramp[0].1 }
    if i == ramp.len() { return ramp[i - 1].1 }
    let ((t0, a), (t1, b)) = (ramp[i - 1], ramp[i]);
    let k = (t - t0) / (t1 - t0);
    std::array::from_fn(|n| a[n] + (b[n] - a[n]) * k)
}

fn smooth(d: f32) -> f32 { (0.5 - d).clamp(0.0, 1.0) }

fn hypot(x: f32, y: f32) -> f32 { (x * x + y * y).sqrt() }

/// A horizontal slice of an image being painted, in premultiplied sRGB.
struct Raster { w: usize, top: usize, rows: usize, scale: f32, px: Vec<Rgba> }

impl Raster {
    /// Blends `f(x, y)` = (colour, coverage) over the pixels within `area`
    /// ([left, top, right, bottom] in points); `f` works in pixels.
    fn each(&mut self, area: [f32; 4], f: impl Fn(f32, f32) -> (Rgba, f32)) {
        let k = self.scale;
        let clip = |v: f32, max: usize| (v.max(0.0) as usize).min(max);
        let (x0, x1) = (clip(area[0] * k - 1.0, self.w), clip(area[2] * k + 2.0, self.w));
        let (y0, y1) = (clip(area[1] * k - 1.0, self.top + self.rows).max(self.top), clip(area[3] * k + 2.0, self.top + self.rows));
        for y in y0..y1 {
            let row = (y - self.top) * self.w;
            for x in x0..x1 {
                let (c, cover) = f(x as f32 + 0.5, y as f32 + 0.5);
                if cover <= 0.0 { continue }
                let p = &mut self.px[row + x];
                let keep = 1.0 - c[3] * cover;
                for n in 0..4 { p[n] = c[n] * cover + p[n] * keep; }
            }
        }
    }

    fn all(&self) -> [f32; 4] { [0.0, 0.0, f32::MAX, f32::MAX] }
}

fn around([x, y]: P, r: P) -> [f32; 4] { [x - r[0], y - r[1], x + r[0], y + r[1]] }

impl Paint for Raster {
    fn linear(&mut self, a: P, b: P, stops: Stops) {
        let (k, ramp) = (self.scale, ramp(stops));
        let v = [b[0] - a[0], b[1] - a[1]];
        let n = (v[0] * v[0] + v[1] * v[1]) * k;
        self.each(self.all(), |x, y| (at(&ramp, ((x - a[0] * k) * v[0] + (y - a[1] * k) * v[1]) / n), 1.0));
    }
    fn radial(&mut self, c: P, r: P, stops: Stops) {
        let (k, ramp) = (self.scale, ramp(stops));
        // Nothing to do outside a gradient that ends transparent.
        let area = if ramp.last().is_some_and(|s| s.1[3] == 0.0) { around(c, r) } else { self.all() };
        self.each(area, |x, y| (at(&ramp, hypot((x / k - c[0]) / r[0], (y / k - c[1]) / r[1])), 1.0));
    }
    fn disc(&mut self, c: P, r: f32, color: Color) {
        let (k, ink) = (self.scale, color.premul_srgb(1.0));
        // Smaller than a pixel: fainter instead.
        let rp = (r * k).max(0.5);
        let dim = (r * k / rp).powi(2);
        self.each(around(c, [r, r]), |x, y| (ink, smooth(hypot(x - c[0] * k, y - c[1] * k) - rp) * dim));
    }
    fn ball(&mut self, c: P, r: f32, from: P, reach: f32, stops: Stops) {
        let (k, ramp) = (self.scale, ramp(stops));
        self.each(around(c, [r, r]), |x, y| {
            let cover = smooth(hypot(x - c[0] * k, y - c[1] * k) - r * k);
            if cover <= 0.0 { return ([0.0; 4], 0.0) }
            (at(&ramp, hypot(x / k - from[0], y / k - from[1]) / reach), cover)
        });
    }
    fn arc(&mut self, c: P, r: f32, start: f32, end: f32, width: f32, cap: LineCap, color: Color) {
        let (k, ink) = (self.scale, color.premul_srgb(1.0));
        let (cx, cy, r, half) = (c[0] * k, c[1] * k, r * k, width * k / 2.0);
        let ends = [start, end].map(|a| [cx + r * a.cos(), cy + r * a.sin()]);
        let reach = (r + half) / k;
        self.each(around(c, [reach, reach]), |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let d = if (dy.atan2(dx) - start).rem_euclid(TAU) <= end - start { (hypot(dx, dy) - r).abs() }
                else if matches!(cap, LineCap::Round) { ends.iter().map(|e| hypot(x - e[0], y - e[1])).fold(f32::MAX, f32::min) }
                else { return (ink, 0.0) };
            (ink, smooth(d - half))
        });
    }
    fn line(&mut self, a: P, b: P, width: f32, cap: LineCap, color: Color) {
        let (k, ink) = (self.scale, color.premul_srgb(1.0));
        let half = width * k / 2.0;
        let (ax, ay) = (a[0] * k, a[1] * k);
        let (vx, vy) = (b[0] * k - ax, b[1] * k - ay);
        let len = hypot(vx, vy).max(1e-6);
        let (vx, vy) = (vx / len, vy / len);
        let area = [a[0].min(b[0]) - width, a[1].min(b[1]) - width, a[0].max(b[0]) + width, a[1].max(b[1]) + width];
        self.each(area, |x, y| {
            let (dx, dy) = (x - ax, y - ay);
            let (along, off) = (dx * vx + dy * vy, (dx * vy - dy * vx).abs());
            let past = (-along).max(along - len);
            (ink, if matches!(cap, LineCap::Round) { smooth(hypot(past.max(0.0), off) - half) } else { smooth(past) * smooth(off - half) })
        });
    }
    fn polygon(&mut self, points: Vec<P>, color: Color) {
        const SUB: usize = 4;
        let (k, ink) = (self.scale, color.premul_srgb(1.0));
        let mut cover = vec![0.0f32; self.w];
        for y in 0..self.rows {
            cover.fill(0.0);
            let mut any = false;
            for sub in 0..SUB {
                let sy = (self.top + y) as f32 + (sub as f32 + 0.5) / SUB as f32;
                let mut cuts: Vec<f32> = points.iter().zip(points.iter().cycle().skip(1)).filter_map(|(a, b)| {
                    let (ay, by) = (a[1] * k, b[1] * k);
                    ((ay <= sy) != (by <= sy)).then(|| (a[0] + (b[0] - a[0]) * (sy - ay) / (by - ay)) * k)
                }).collect();
                cuts.sort_by(f32::total_cmp);
                for cut in cuts.chunks_exact(2) {
                    any = true;
                    let (l, r) = (cut[0].max(0.0), cut[1].min(self.w as f32));
                    for x in l as usize..(r.ceil().max(0.0) as usize).min(self.w) {
                        cover[x] += ((x as f32 + 1.0).min(r) - (x as f32).max(l)).max(0.0) / SUB as f32;
                    }
                }
            }
            if !any { continue }
            for (p, cover) in self.px[y * self.w..].iter_mut().zip(&cover) {
                let keep = 1.0 - ink[3] * cover;
                for n in 0..4 { p[n] = ink[n] * cover + p[n] * keep; }
            }
        }
    }
}

/// Runs `draw` once for an image of `size` points at `scale`, split over the cores.
pub fn bake(size: P, scale: f32, draw: impl Fn(&mut dyn Paint) + Sync) -> Pixels {
    let (w, h) = ((size[0] * scale).round().max(1.0) as usize, (size[1] * scale).round().max(1.0) as usize);
    let mut out = vec![0u8; w * h * 4];
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let rows = h.div_ceil(cores * 2);
    let slices = std::sync::Mutex::new(out.chunks_mut(rows * w * 4).enumerate());
    std::thread::scope(|scope| for _ in 0..cores {
        scope.spawn(|| loop {
            let Some((i, out)) = slices.lock().unwrap().next() else { return };
            let top = i * rows;
            let mut r = Raster { w, top, rows: out.len() / (w * 4), scale, px: vec![[0.0; 4]; out.len() / 4] };
            draw(&mut r);
            for (n, (p, out)) in r.px.iter().zip(out.chunks_exact_mut(4)).enumerate() {
                if p[3] <= 0.0 { continue }
                // A little noise instead of bands in the dark gradients.
                let noise = 0.5 + (hash(n % w, top + n / w) - 0.5) * 0.9;
                for c in 0..3 { out[c] = (p[c] / p[3] * 255.0 + noise) as u8; }
                out[3] = (p[3] * 255.0 + 0.5) as u8;
            }
        });
    });
    Pixels::from_rgba(w as u32, h as u32, out)
}

fn hash(x: usize, y: usize) -> f32 {
    let v = (x as f32 * 0.067_110_56 + y as f32 * 0.005_837_15).fract() * 52.982_918;
    v.fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.size().0 + x) * 4) as usize;
        p.with_rgba(|_, _, b| b[i..i + 4].try_into().unwrap()).unwrap()
    }

    #[test]
    fn slices_meet_and_shapes_land_where_they_should() {
        let red = Color::srgb(0xff0000);
        let img = bake([100.0, 100.0], 2.0, |p| {
            p.disc([50.0, 50.0], 20.0, red);
            p.polygon(vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]], red);
            p.line([80.0, 90.0], [100.0, 90.0], 4.0, LineCap::Butt, red);
        });
        assert_eq!(img.size(), (200, 200));
        for y in 62..138 { assert_eq!(pixel(&img, 100, y), [255, 0, 0, 255], "{y}"); }
        assert_eq!(pixel(&img, 100, 58)[3], 0);
        assert_eq!((pixel(&img, 10, 10)[3], pixel(&img, 21, 10)[3], pixel(&img, 180, 180)[3], pixel(&img, 150, 180)[3]), (255, 0, 255, 0));
    }
}
