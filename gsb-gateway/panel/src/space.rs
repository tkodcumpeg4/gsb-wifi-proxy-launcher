//! Space scenery: the star field behind everything and the planet power button.
use std::f32::consts::{PI, TAU};

use rune::tok::{TextStyle, motion};
use rune::{Align, Color, Cx, El, LineCap, LoopSpec, Pixels, Shape, canvas, el, memo, text};

use crate::paint::{Live, P, Paint, bake};
use crate::state::{S, Window};
use crate::theme;

/// Decorative, never interactive, absolutely placed; fills `size`. Static
/// behind a `memo`: polls reuse it, and it never asks for a frame. `image` is
/// the display scale on phones, which show it as a picture painted once.
pub fn sky(size: (f32, f32), image: Option<f32>) -> El {
    memo("sky", (size.0.to_bits(), size.1.to_bits(), image.map(f32::to_bits)), || {
        let (w, h) = (size.0.max(1.0), size.1.max(1.0));
        // Nothing here is finer than half a point; more would only fill memory.
        still("sky", [w, h], image.map(|k| k.min(2.0)), |p| sky_shape(p, w, h))
    })
}

/// A picture that never changes: a canvas, or painted once into an image. The
/// last few images are kept, for turning the phone and switching the tunnel.
fn still(name: &'static str, size: P, image: Option<f32>, draw: impl Fn(&mut dyn Paint) + Sync) -> El {
    type Key = (&'static str, [u32; 3]);
    thread_local!(static DONE: std::cell::RefCell<Vec<(Key, Pixels)>> = const { std::cell::RefCell::new(Vec::new()) });
    let place = |e: El| e.absolute(0.0, 0.0).size(size[0], size[1]).inert();
    let Some(scale) = image else {
        let mut live = Live::new(size);
        draw(&mut live);
        return place(canvas(live.shape));
    };
    let key = (name, [size[0], size[1], scale].map(f32::to_bits));
    DONE.with_borrow_mut(|done| {
        let i = done.iter().position(|d| d.0 == key).unwrap_or_else(|| {
            if done.len() >= 6 { done.remove(0); }
            done.push((key, bake(size, scale, draw)));
            done.len() - 1
        });
        place(el().pixels(&done[i].1))
    })
}

/// A colour that fades out like a cloud, without a visible rim.
fn puff(c: Color, a: f32) -> [(f32, Color); 6] {
    [(0.0, 1.0), (0.2, 0.86), (0.42, 0.52), (0.64, 0.2), (0.84, 0.045), (1.0, 0.0)].map(|(t, k)| (t, c.alpha(a * k)))
}

fn sky_shape(s: &mut dyn Paint, w: f32, h: f32) {
    let far = w.max(h);
    s.linear([0.0, 0.0], [w * 0.35, h], &[(0.0, Color::srgb(0x0b1030)), (0.45, Color::srgb(0x070a1d)), (1.0, Color::srgb(0x03040b))]);
    for (x, y, rx, ry, c, a) in [
        (0.80, 0.10, 0.52, 0.40, Color::srgb(0x5b3fd6), 0.26),
        (0.62, 0.02, 0.26, 0.17, Color::srgb(0xa45bd8), 0.12),
        (0.05, 0.62, 0.40, 0.46, Color::srgb(0x12877f), 0.20),
    ] {
        s.radial([w * x, h * y], [far * rx, far * ry], &puff(c, a));
    }

    // Density follows the area, so a small flyout is as calm as a large window.
    let mut seed = 0x9e37_79b9_u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    for i in 0..((w * h / 5200.0) as usize).clamp(40, 420) {
        let (x, y, m, tint) = (rnd() * w, rnd() * h, rnd(), rnd());
        let m = m * m * m; // few bright, many faint
        let c = match tint {
            t if t < 0.16 => Color::srgb(0xffe2bd),
            t if t < 0.42 => Color::srgb(0xb9ccff),
            _ => Color::srgb(0xf2f5ff),
        };
        if i % 29 == 0 {
            s.ball([x, y], 8.0, [x, y], 8.0, &puff(c, 0.26));
            s.disc([x, y], 1.25, c.alpha(0.9));
        } else {
            s.disc([x, y], 0.45 + 0.6 * m, c.alpha(0.2 + 0.55 * m));
        }
    }

    // A dark world rising past the lower right corner, sunlit from the upper left.
    let r = far * 0.95;
    let c = [w * 0.94, h * 0.80 + r];
    let ion = Color::srgb(0x7f8cff);
    let body = Color::srgb(0x05060f);
    s.radial(c, [r * 1.12, r * 1.12], &[
        (0.0, body), (0.855, body), (0.886, Color::srgb(0x0c1130)), (0.8922, Color::srgb(0x2c3678)),
        (0.8932, ion.alpha(0.40)), (0.8985, ion.alpha(0.15)), (0.925, ion.alpha(0.045)), (1.0, ion.alpha(0.0)),
    ]);
}

#[derive(Clone, Copy, PartialEq, Hash)]
enum Mode { On, Busy, Off }

struct Look { lit: Color, mid: Color, dark: Color, glow: Color, halo: f32 }

impl Mode {
    fn look(self) -> Look {
        let c = Color::srgb;
        match self {
            Mode::On => Look { lit: c(0x6df5c0), mid: c(0x0f7a5f), dark: c(0x04231f), glow: theme::aurora(), halo: 0.55 },
            Mode::Busy => Look { lit: c(0x8f7fd0), mid: c(0x3c2f7c), dark: c(0x120d2e), glow: theme::ion(), halo: 0.32 },
            Mode::Off => Look { lit: c(0x8593b3), mid: c(0x35405f), dark: c(0x0d1226), glow: c(0x8fa3d4), halo: 0.12 },
        }
    }
}

/// The TUN power button: a planet with orbit rings. `d` is the overall diameter.
pub fn planet(s: &S, cx: &mut Cx<S>, d: f32) -> El {
    let tun = &s.status.tun;
    let waiting = tun.starting || s.busy == Some("/api/tun/toggle");
    let mode = if !s.online { Mode::Off } else if waiting { Mode::Busy } else if tun.running { Mode::On } else { Mode::Off };
    let phone = s.window == Window::Phone;
    let label = match mode {
        Mode::On if phone => "Bağlı — Kes",
        Mode::Off if phone => "Bağlan",
        Mode::On => "Açık — Kapat",
        Mode::Busy => "...",
        Mode::Off if s.online && !s.status.is_admin => "Adaptör (Yönetici)",
        Mode::Off => "Sanal Adaptör",
    };
    let usable = s.online && !waiting;

    let image = phone.then(|| cx.env().scale);
    let art = memo("tun/art", (mode, d.to_bits(), image.map(f32::to_bits)), || {
        let name = match mode { Mode::On => "on", Mode::Busy => "busy", Mode::Off => "off" };
        still(name, [d, d], image, |p| planet_shape(p, mode, d))
    });
    // Only the moon's layer moves, on its own slow timer; off draws no frames at all.
    let moon = memo("tun/moon", (mode, d.to_bits()), || {
        let layer = moon_layer(mode, d);
        match mode {
            Mode::On => layer.looping(LoopSpec::rotation(28.0).fps(20.0)),
            // Ongoing work: keeps turning under reduced motion, or it reads as stuck.
            Mode::Busy => layer.looping(LoopSpec::rotation(1.8).fps(30.0).essential(true)),
            Mode::Off => layer,
        }
    });
    let ink = if mode == Mode::Off { theme::fg2() } else { theme::fg() };
    let caption = text(label).font(TextStyle::new((d * 0.06).clamp(10.5, 14.0), 600.0)).color(ink)
        .wrap().align(Align::Center).w(d * 0.52);

    el().key("tun").role("switch").label(if phone { "VPN bağlantısı" } else { "Sanal adaptör" }).checked(mode == Mode::On).focusable(true)
        .aria_disabled(!usable).size(d, d).radius(d / 2.0).focus_ring(2.0, 2.0, theme::ion())
        .motion(motion::SNAPPY).hover_brightness(if usable { 1.14 } else { 1.0 }).press_scale(if usable { 0.97 } else { 1.0 })
        .on_press(move |s: &mut S| if usable && s.busy.is_none() { s.toggle_tun() })
        .child(art).child(moon)
        .child(el().absolute(d * 0.24, d * 0.555).w(d * 0.52).justify_center().child(caption))
}

fn planet_shape(s: &mut dyn Paint, mode: Mode, d: f32) {
    let l = mode.look();
    let c = [d / 2.0, d / 2.0];
    let r = d * 0.335;
    let sun = [c[0] - r * 0.42, c[1] - r * 0.5];

    // Atmosphere, pushed a little towards the light, then the orbits over it.
    let g = [c[0] - r * 0.05, c[1] - r * 0.06];
    let edge = r / (d * 0.47);
    s.ball(g, d * 0.47, g, d * 0.47, &[
        (0.0, l.glow.alpha(l.halo)), (edge, l.glow.alpha(l.halo)), (edge + (1.0 - edge) * 0.3, l.glow.alpha(l.halo * 0.38)),
        (edge + (1.0 - edge) * 0.65, l.glow.alpha(l.halo * 0.09)), (1.0, l.glow.alpha(0.0)),
    ]);
    let bright = if mode == Mode::Off { 0.6 } else { 1.0 };
    s.arc(c, d * 0.46, 0.0, TAU, 1.0, LineCap::Butt, l.glow.alpha(0.30 * bright));
    // The inner orbit is ticked like an instrument.
    for i in 0..60 {
        let (sin, cos) = (i as f32 * TAU / 60.0).sin_cos();
        let (a, b, k) = if i % 15 == 0 { (0.392, 0.412, 0.7) } else { (0.399, 0.407, 0.3) };
        s.line([c[0] + cos * d * a, c[1] + sin * d * a], [c[0] + cos * d * b, c[1] + sin * d * b], 1.0, LineCap::Butt, l.glow.alpha(k * bright));
    }

    // Body, cloud bands, then the night side over both.
    s.ball(c, r, sun, r * 1.75, &[
        (0.0, l.lit), (0.16, l.lit.mix(l.mid, 0.45)), (0.42, l.mid), (0.78, l.mid.mix(l.dark, 0.75)), (1.0, l.dark),
    ]);
    for (lat, thick, a) in [(-0.74, 0.10, 0.10), (-0.47, 0.17, -0.16), (-0.16, 0.07, 0.07), (0.10, 0.22, -0.12), (0.46, 0.09, 0.09), (0.66, 0.14, -0.16)] {
        let ink = if a > 0.0 { l.lit.alpha(a) } else { l.dark.alpha(-a * 1.6) };
        s.polygon(band(c, r * 0.996, lat, thick, -0.32), ink);
    }
    s.ball(c, r, sun, r * 1.8, &[
        (0.0, l.dark.alpha(0.0)), (0.45, l.dark.alpha(0.10)), (0.72, l.dark.alpha(0.55)), (1.0, Color::srgb(0x02030a).alpha(0.88)),
    ]);
    // Rim light: a gradient centred away from the sun only reaches the lit limb.
    let away = [c[0] + r * 0.09, c[1] + r * 0.11];
    s.ball(c, r, away, r * 1.142, &[
        (0.0, l.lit.alpha(0.0)), (0.84, l.lit.alpha(0.0)), (0.95, l.lit.alpha(0.28)), (1.0, l.lit.alpha(0.85)),
    ]);

    // Power sign.
    let ink = if mode == Mode::Off { theme::fg2() } else { theme::fg() };
    let (p, k, w) = ([c[0], c[1] - d * 0.065], d * 0.062, (d * 0.0145).max(1.8));
    s.arc(p, k, -PI / 2.0 + 0.62, 1.5 * PI - 0.62, w, LineCap::Round, ink);
    s.line([p[0], p[1] - k * 1.18], [p[0], p[1] - k * 0.12], w, LineCap::Round, ink);
}

/// A cloud belt on a sphere seen slightly from above: both edges bow downwards.
fn band(c: P, r: f32, lat: f32, thick: f32, turn: f32) -> Vec<P> {
    const N: usize = 28;
    let edge = |lat: f32, back: bool| (0..=N).map(move |i| {
        let t = if back { N - i } else { i } as f32 / N as f32 * PI;
        let half = (1.0 - lat * lat).sqrt();
        let y = lat + 0.16 * half * t.sin();
        let x = -(half * t.cos()).clamp(-1.0, 1.0);
        let k = (x * x + y * y).sqrt().max(1.0);
        let (sin, cos) = turn.sin_cos();
        [c[0] + (x * cos - y * sin) / k * r, c[1] + (x * sin + y * cos) / k * r]
    });
    edge(lat, false).chain(edge(lat + thick, true)).collect()
}

/// The turning layer: a moon with a fading wake, or a bare sweep while waiting.
fn moon_layer(mode: Mode, d: f32) -> El {
    let l = mode.look();
    let c = [d / 2.0, d / 2.0];
    let orbit = d * 0.46;
    let at = |a: f32| [c[0] + orbit * a.cos(), c[1] + orbit * a.sin()];
    let head = -0.72_f32;
    let mut s = Shape::new();
    let sweep = match mode { Mode::On => 1.25, Mode::Busy => 1.9, Mode::Off => 0.0 };
    if sweep > 0.0 {
        const N: usize = 24;
        for i in 0..N {
            let k = i as f32 / N as f32;
            let (a, b) = (head - sweep * (1.0 - k), head - sweep * (1.0 - k - 1.0 / N as f32));
            s = s.line(at(a), at(b), (d * 0.0095).max(1.4), LineCap::Butt, l.glow.alpha(0.85 * k * k));
        }
    }
    // Elements, not shape gradients: those cost a thousand triangles once turned.
    let m = at(head);
    let ball = |r: f32| el().absolute(m[0] - r, m[1] - r).size(r * 2.0, r * 2.0).radius(r);
    let r = d * if mode == Mode::Busy { 0.014 } else { 0.026 };
    let halo = (mode != Mode::Off).then(|| ball(r * 2.6).radial_gradient([0.5, 0.5], r * 2.6, puff(l.glow, 0.7)));
    let (hi, lo) = if mode == Mode::Off { (Color::srgb(0xaab6d2), Color::srgb(0x2b3552)) } else { (Color::srgb(0xffffff), l.glow.mix(l.dark, 0.35)) };
    el().absolute(0.0, 0.0).size(d, d).inert()
        .child(canvas(s).absolute(0.0, 0.0).size(d, d))
        .children(halo)
        .child(ball(r).radial_gradient([0.35, 0.33], r * 1.5, [(0.0, hi), (0.35, hi.mix(lo, 0.35)), (1.0, lo)]))
}
