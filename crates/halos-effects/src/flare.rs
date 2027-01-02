//! Optical Flare: what a bright light does inside a camera lens, added to the picture as
//! light: a glow, rays, a long streak, a halo ring, and ghosts (pictures of the iris) lined
//! up from the light through the middle of the frame.
//!
//! This file is the one definition of the effect: its settings, its ready-made looks, and
//! the CPU version the shader is tested against (`fx.wgsl`, operation 61: change both
//! together). Everything is worked out per pixel; there are no image files.
//!
//! Sizes are parts of half the frame's diagonal, so a flare looks the same at every preview
//! quality, export size and shape of frame.

use std::f32::consts::{PI, TAU};

use crate::apply::rand01;
use crate::image::Image;
use crate::light::Layer;

pub const ID: &str = "optical_flare";

/// Where each setting is in the effect's values (catalog order).
pub mod p {
    pub const X: usize = 0;
    pub const Y: usize = 1;
    pub const BRIGHTNESS: usize = 2;
    pub const SIZE: usize = 3;
    pub const COLOR: usize = 4;
    pub const GLOW: usize = 7;
    pub const RAYS: usize = 8;
    pub const STREAK: usize = 9;
    pub const HALO: usize = 10;
    pub const GHOSTS: usize = 11;
    pub const ROTATION: usize = 12;
    pub const RAY_COUNT: usize = 13;
    pub const STREAK_LENGTH: usize = 14;
    pub const BLADES: usize = 15;
    pub const FRINGE: usize = 16;
    pub const FLICKER: usize = 17;
    pub const FLICKER_SPEED: usize = 18;
    /// How many settings there are.
    pub const COUNT: usize = 19;
}

/// The settings a look decides. Where the light is, how bright, how turned and how it
/// flickers stay as they are.
pub const STYLE: [usize; 13] = [p::SIZE, p::COLOR, p::COLOR + 1, p::COLOR + 2, p::GLOW, p::RAYS, p::STREAK, p::HALO, p::GHOSTS, p::RAY_COUNT, p::STREAK_LENGTH, p::BLADES, p::FRINGE];

/// A ready-made flare: a value for each of [`STYLE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub name: &'static str,
    pub v: [f32; 13],
}

/// The first one is what a new flare looks like (the catalog's defaults).
#[rustfmt::skip]
pub const LOOKS: &[Look] = &[
    //                          size   r      g      b      glow   rays   streak halo   ghosts count length blades fringe
    Look { name: "Warm Sun",    v: [100.0, 255.0, 196.0, 128.0, 100.0, 70.0,  20.0,  60.0,  80.0,  12.0, 80.0,  7.0, 40.0] },
    Look { name: "Blue Streak", v: [80.0,  96.0,  156.0, 255.0, 60.0,  10.0,  150.0, 0.0,   60.0,  8.0,  150.0, 12.0, 30.0] },
    Look { name: "Soft Glow",   v: [150.0, 255.0, 226.0, 196.0, 110.0, 0.0,   0.0,   0.0,   15.0,  8.0,  100.0, 7.0, 20.0] },
    Look { name: "Starburst",   v: [90.0,  255.0, 240.0, 218.0, 60.0,  170.0, 0.0,   0.0,   25.0,  8.0,  100.0, 8.0, 60.0] },
    Look { name: "Old Lens",    v: [110.0, 255.0, 170.0, 110.0, 90.0,  30.0,  0.0,   130.0, 160.0, 6.0,  100.0, 6.0, 100.0] },
    Look { name: "Night Lamp",  v: [60.0,  255.0, 206.0, 140.0, 80.0,  80.0,  70.0,  0.0,   30.0,  6.0,  60.0,  6.0, 50.0] },
];

fn val(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().unwrap_or(0.0)
}

/// Which look these values are, or `None` when they were changed.
pub fn look_of(v: &[f32]) -> Option<usize> {
    LOOKS.iter().position(|l| STYLE.iter().zip(l.v).all(|(i, want)| (val(v, *i) - want).abs() < 0.05))
}

/// The look called `name`, however it is written ("Warm Sun", "warm_sun").
pub fn look_named(name: &str) -> Option<&'static Look> {
    let plain = |s: &str| s.to_lowercase().replace(['_', '-'], " ");
    LOOKS.iter().find(|l| plain(l.name) == plain(name.trim()))
}

/// How much of its light a flickering flare has at `seconds`: 1 - `amount` at the darkest.
fn flicker(amount: f32, speed: f32, seconds: f32) -> f32 {
    let noise = |f: f32, ch: u32| {
        let x = seconds.max(0.0) * f;
        let (i, u) = (x.floor() as u32, x.fract());
        let (a, b) = (rand01(i, 61, ch), rand01(i + 1, 61, ch));
        a + (b - a) * u * u * (3.0 - 2.0 * u)
    };
    1.0 - amount * (noise(speed, 1) * 0.7 + noise(speed * 2.3, 2) * 0.3)
}

/// Numbers in [`setup`].
pub const SETUP: usize = 19;

/// What the shader (and [`light_at`]) need, worked out once per frame from the effect's
/// values `v`: the light's place in pixels, half the frame's diagonal, size, color (3), glow,
/// rays, streak, halo, ghosts, rotation, ray count, streak length, blades, fringe,
/// brightness, and how far the fine rays have turned. `None` when there is no light to add.
pub fn setup(v: &[f32], seconds: f32, layer: Layer, size: [f32; 2]) -> Option<[f32; SETUP]> {
    let bright = val(v, p::BRIGHTNESS) / 100.0 * flicker((val(v, p::FLICKER) / 100.0).clamp(0.0, 1.0), val(v, p::FLICKER_SPEED).max(0.0), seconds);
    if bright <= 0.0 || (p::GLOW..=p::GHOSTS).all(|i| val(v, i) <= 0.0) {
        return None;
    }
    let (qx, qy) = (val(v, p::X) / 50.0 - 1.0, val(v, p::Y) / 50.0 - 1.0);
    let light = [0, 1].map(|i| layer.center[i] + layer.half_w[i] * qx + layer.half_h[i] * qy);
    let reach = ((size[0] * size[0] + size[1] * size[1]).sqrt() / 2.0).max(1.0);
    // A light that leaves the frame stops reaching the lens: its ring and ghosts fade.
    let out = [0, 1].map(|i| (-light[i]).max(light[i] - size[i]).max(0.0) / reach);
    let lens = 1.0 / (1.0 + 9.0 * (out[0] * out[0] + out[1] * out[1]));
    let away = ((light[0] - size[0] / 2.0).powi(2) + (light[1] - size[1] / 2.0).powi(2)).sqrt() / reach;
    let part = |i: usize| val(v, i).max(0.0) / 100.0;
    Some([
        light[0], light[1], reach, part(p::SIZE).max(0.01),
        val(v, p::COLOR) / 255.0, val(v, p::COLOR + 1) / 255.0, val(v, p::COLOR + 2) / 255.0,
        part(p::GLOW), part(p::RAYS), part(p::STREAK), part(p::HALO) * lens, part(p::GHOSTS) * lens,
        val(v, p::ROTATION).to_radians(), val(v, p::RAY_COUNT).round().clamp(2.0, 32.0), part(p::STREAK_LENGTH).max(0.01),
        val(v, p::BLADES).round().clamp(3.0, 16.0), part(p::FRINGE), bright, away * 0.6,
    ])
}

type V3 = [f32; 3];

fn mix3(a: V3, b: V3, t: f32) -> V3 {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The whole number `i` counted around a circle of `m`. (Half a step in, so that a division
/// that isn't exact can't land on the wrong side.)
fn around(i: f32, m: f32) -> u32 {
    (i - m * ((i + 0.5) / m).floor()) as u32
}

/// Smooth random values around a circle: `m` of them, at `x` of the way in cells.
fn ring_noise(x: f32, m: f32, seed: u32) -> f32 {
    let (i, f) = (x.floor(), x - x.floor());
    let at = |k: f32| rand01(around(k, m), seed, 5);
    let u = f * f * (3.0 - 2.0 * f);
    at(i) + (at(i + 1.0) - at(i)) * u
}

/// One ghost: a picture of the iris, `t` of the way from the middle of the frame to the
/// light (negative: on the other side). `d`: the pixel from the middle; `a`: the light from
/// the middle; `rim`: 0 evenly filled, 1 a bright edge.
#[allow(clippy::too_many_arguments)]
fn ghost(u: &[f32; SETUP], d: [f32; 2], a: [f32; 2], px: f32, t: f32, radius: f32, strength: f32, rim: f32, tint: V3) -> V3 {
    let e = [d[0] - a[0] * t, d[1] - a[1] * t];
    let r = (e[0] * e[0] + e[1] * e[1]).sqrt();
    let radius = radius * u[3].sqrt();
    if r > radius * 1.25 + 3.0 * px {
        return [0.0; 3];
    }
    let sector = TAU / u[15];
    let ang = e[1].atan2(e[0]) - u[12] + PI;
    let fold = ang - sector * (ang / sector).floor() - sector / 2.0;
    // 1 on the edge: a polygon with rounded corners.
    let flat = r * fold.cos() / (radius * (sector / 2.0).cos());
    let dist = flat + (r / radius - flat) * 0.3;
    let soft = 0.05 + 1.5 * px / radius;
    let f = u[16] * 0.05;
    // Brighter on the side of the light.
    let lean = 1.0 + 0.45 * (e[0] * a[0] + e[1] * a[1]) / (radius * (a[0] * a[0] + a[1] * a[1]).sqrt().max(0.05));
    let body = [1.0 + f, 1.0, 1.0 - f].map(|k| {
        let x = dist / k;
        let even = 0.55 + 0.45 * x * x;
        let edge = 0.16 + 0.84 * sstep(0.7, 1.0, x);
        (1.0 - sstep(1.0 - soft, 1.0 + soft, x)) * (even + (edge - even) * rim)
    });
    [0, 1, 2].map(|i| body[i] * tint[i] * strength * lean.max(0.0))
}

/// The light a flare adds at pixel `at` (its middle), 0..1 per channel.
pub fn light_at(u: &[f32; SETUP], at: [f32; 2], size: [f32; 2]) -> V3 {
    let (reach, s) = (u[2], u[3]);
    let col = [u[4], u[5], u[6]];
    // Near the light it is almost white; far from it, deeper in color than it is.
    let pale = mix3(col, [1.0; 3], 0.3);
    let deep = mix3(col, col.map(|c| c * c), 0.8);
    // Nothing is thinner than a pixel; it gets fainter instead.
    let px = 0.6 / reach;
    let thin = |w: f32| (w * w + px * px).sqrt();
    let d = [(at[0] - u[0]) / reach, (at[1] - u[1]) / reach];
    let r = (d[0] * d[0] + d[1] * d[1]).sqrt();
    let fr = [u[16], 0.0, -u[16]];
    let mut e = [0.0f32; 3];
    let mut add = |c: V3| (0..3).for_each(|i| e[i] += c[i]);

    // Glow: a white-hot middle, a bright bloom, and a veil over much of the picture.
    if u[7] > 0.0 {
        let w = thin(0.02 * s);
        let core = 9.0 * (-(r / w) * (r / w)).exp();
        let b = r / (0.042 * s);
        let bloom = 2.2 / (1.0 + b * b);
        let veil = 0.5 * (-r / (0.26 * s)).exp();
        add([0, 1, 2].map(|i| u[7] * (core + pale[i] * bloom * (-r / (0.5 * s)).exp() + deep[i] * veil)));
    }

    // Rays: the star of the iris, and a fine shimmer of thin ones between.
    if u[8] > 0.0 {
        let turn = (d[1].atan2(d[0]) - u[12]) / TAU;
        let f = turn * u[13];
        for k in 0..2 {
            let i = f.floor() + k as f32;
            let off = f - i;
            let h = rand01(around(i, u[13]), u[13] as u32, 3);
            let a = off * TAU / u[13];
            let side = (r * a.sin()).abs();
            let long = (0.55 + 0.45 * h) * s;
            let w0 = 0.0045 * s / (1.0 + r / (0.16 * long));
            let w = thin(w0);
            let near = 1.0 - off.abs();
            let line = (-side / w).exp() * w0 / w * near * near * (0.5 + 0.5 * h);
            add([0, 1, 2].map(|c| u[8] * 3.0 * pale[c] * line * (-r / (0.17 * long * (1.0 + 0.45 * fr[c]))).exp()));
        }
        let n = 0.6 * ring_noise(turn * 233.0 + u[18] * 23.0, 233.0, 1) + 0.4 * ring_noise(turn * 97.0 - u[18] * 11.0, 97.0, 2);
        let shimmer = 1.3 * n * n * n * n * (-r / (0.14 * s)).exp();
        add([0, 1, 2].map(|c| u[8].min(0.7) * shimmer * pale[c]));
    }

    // Streak: a long thin line through the light, with a faint pair beside it.
    if u[9] > 0.0 {
        let (sin, cos) = u[12].sin_cos();
        let (x, y) = ((d[0] * cos + d[1] * sin).abs(), d[1] * cos - d[0] * sin);
        let long = 0.34 * s * u[14];
        let w0 = 0.0042 * s.sqrt() / (1.0 + x / (1.6 * long));
        let w = thin(w0);
        let line = |o: f32| {
            let q = (y - o) / w;
            w0 / w / (1.0 + q * q)
        };
        let haze = 0.1 * (-y.abs() / (0.02 * s)).exp();
        let side = 0.16 * line(0.013 * s) + 0.1 * line(-0.019 * s);
        add([0, 1, 2].map(|c| {
            let reach = long * (1.0 - 0.35 * fr[c]);
            let fall = (-x / reach).exp();
            u[9] * (mix3(pale, deep, sstep(0.0, long, x))[c] * line(0.0) * 2.0 * fall + deep[c] * (haze * fall + side * (-x / (0.5 * reach)).exp()))
        }));
    }

    let mid = [size[0] / 2.0, size[1] / 2.0];
    let a = [(u[0] - mid[0]) / reach, (u[1] - mid[1]) / reach];
    let away = (a[0] * a[0] + a[1] * a[1]).sqrt();

    // Halo: a ring around the light, split into colors, brighter away from the middle.
    if u[10] > 0.0 {
        let face = (d[0] * a[0] + d[1] * a[1]) / (r * away).max(1e-4);
        let arc = 1.0 + (0.5 + 0.5 * face - 1.0) * (away * 1.6).min(1.0);
        let turn = d[1].atan2(d[0]) / TAU;
        let worn = 0.55 + 0.45 * ring_noise(turn * 53.0 + u[18] * 7.0, 53.0, 4);
        add([0, 1, 2].map(|c| {
            let ring = 0.36 * s * (1.0 + 0.055 * fr[c]);
            let q = (r - ring) / (if r < ring { 0.05 * s } else { 0.02 * s } + px);
            u[10] * 0.2 * arc * worn * (-q * q).exp() * (0.4 + 0.6 * col[c])
        }));
    }

    // Ghosts.
    if u[11] > 0.0 {
        let c = [(at[0] - mid[0]) / reach, (at[1] - mid[1]) / reach];
        let g = |t, radius, strength, rim, tint: V3| ghost(u, c, a, px, t, radius, strength * u[11], rim, [0, 1, 2].map(|i| tint[i] * (0.45 + 0.55 * col[i])));
        add(g(0.66, 0.030, 0.30, 0.0, [1.0, 0.72, 0.40]));
        add(g(0.43, 0.014, 0.60, 0.0, [0.65, 1.0, 0.85]));
        add(g(0.24, 0.052, 0.16, 1.0, [0.55, 0.75, 1.0]));
        add(g(-0.20, 0.022, 0.42, 0.0, [1.0, 0.62, 0.35]));
        add(g(-0.36, 0.062, 0.17, 0.0, [0.50, 1.0, 0.70]));
        add(g(-0.52, 0.034, 0.30, 0.3, [0.60, 0.70, 1.0]));
        add(g(-0.74, 0.098, 0.13, 0.4, [1.0, 0.58, 0.42]));
        add(g(-0.90, 0.018, 0.50, 0.0, [0.55, 0.95, 1.0]));
        add(g(-1.12, 0.130, 0.15, 0.8, [0.55, 1.0, 0.75]));
        add(g(-1.45, 0.210, 0.12, 1.0, [0.80, 0.55, 1.0]));
    }
    // Like film: a strong light runs into white, whatever its color.
    e.map(|x| 1.0 - (-x * u[17]).exp())
}

/// Adds a flare to `img` (premultiplied) in place. `v`: the effect's values. Where the
/// picture is see-through its light is added without covering what is below.
pub fn add(img: &mut Image, v: &[f32], seconds: f32, layer: Layer) {
    let size = [img.w as f32, img.h as f32];
    let Some(u) = setup(v, seconds, layer, size) else { return };
    img.for_each_mut(|x, y, px| {
        let l = light_at(&u, [x as f32 + 0.5, y as f32 + 0.5], size);
        // A last bit of noise, so that wide glows don't show steps.
        let n = (rand01(x as u32, y as u32, 9) - 0.5) / 255.0;
        for c in 0..3 {
            px[c] += (l[c] + n * (l[c] * 40.0).min(1.0)).clamp(0.0, 1.0) * (1.0 - px[c]).max(0.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> Vec<f32> {
        crate::catalog::effect(ID).unwrap().defaults()
    }

    #[test]
    fn the_catalog_the_indexes_and_the_looks_agree() {
        let spec = crate::catalog::effect(ID).unwrap();
        assert_eq!(spec.params.len(), p::COUNT);
        for (i, name) in [(p::X, "Light X"), (p::BRIGHTNESS, "Brightness"), (p::COLOR, "Color"), (p::GLOW, "Glow"), (p::GHOSTS, "Ghosts"), (p::ROTATION, "Rotation"), (p::BLADES, "Iris Blades"), (p::FLICKER_SPEED, "Flicker Speed")] {
            assert_eq!(spec.params[i].name, name);
        }
        assert_eq!(look_of(&spec.defaults()), Some(0), "a new flare is the first look");
        for l in LOOKS {
            assert!(STYLE.iter().zip(l.v).all(|(i, v)| (spec.params[*i].min..=spec.params[*i].max).contains(&v)), "{}", l.name);
            assert_eq!(look_named(&l.name.to_lowercase().replace(' ', "_")), Some(l));
        }
        let mut v = spec.defaults();
        v[p::X] = 90.0;
        assert_eq!(look_of(&v), Some(0), "moving it keeps the look");
        v[p::RAYS] += 1.0;
        assert_eq!(look_of(&v), None);
    }

    /// The light alone, over black.
    fn shine(v: &[f32], w: usize, h: usize, seconds: f32) -> Image {
        let mut img = Image::filled(w, h, [0.0, 0.0, 0.0, 1.0]);
        add(&mut img, v, seconds, Layer::full(w as f32, h as f32));
        img
    }

    fn sum(i: &Image) -> f32 {
        i.px.iter().map(|q| q[0] + q[1] + q[2]).sum::<f32>() / i.px.len() as f32
    }

    #[test]
    fn a_small_preview_shows_the_same_flare_as_the_export() {
        for l in LOOKS {
            let mut v = values();
            STYLE.iter().zip(l.v).for_each(|(i, x)| v[*i] = x);
            for (w, h) in [(1280, 720), (720, 1280)] {
                let (big, small) = (shine(&v, w, h, 0.0), shine(&v, w / 4, h / 4, 0.0));
                // The big one averaged down: nothing thin may vanish or swell.
                let mut off = 0.0f32;
                for (i, q) in small.px.iter().enumerate() {
                    let (x, y) = (i % small.w * 4, i / small.w * 4);
                    let all = (0..16).map(|k| big.px[(y + k / 4) * w + x + k % 4][0]).sum::<f32>() / 16.0;
                    off += (q[0] - all).abs();
                }
                let off = off / small.px.len() as f32;
                assert!(off < 0.006, "{} at {w}x{h}: {off}", l.name);
                assert!((sum(&small) / sum(&big) - 1.0).abs() < 0.04, "{}: {} {}", l.name, sum(&small), sum(&big));
            }
        }
    }

    #[test]
    fn each_part_adds_light_and_nothing_else_changes() {
        let mut off = values();
        (p::GLOW..=p::GHOSTS).for_each(|i| off[i] = 0.0);
        assert!(setup(&off, 0.0, Layer::full(64.0, 36.0), [64.0, 36.0]).is_none(), "nothing to draw");
        for i in p::GLOW..=p::GHOSTS {
            let mut v = off.clone();
            v[i] = 100.0;
            assert!(sum(&shine(&v, 320, 180, 0.0)) > 0.001, "part {i} shows");
        }
        // See-through stays see-through, and bright pictures don't go past white.
        let mut img = Image::generate(160, 90, |x, _| if x < 80 { [0.0; 4] } else { [1.0, 0.9, 0.8, 1.0] });
        add(&mut img, &values(), 0.0, Layer::full(160.0, 90.0));
        assert!(img.px.iter().enumerate().all(|(i, q)| q[3] == if i % 160 < 80 { 0.0 } else { 1.0 } && q[..3].iter().all(|c| (0.0..=1.0).contains(c))));
    }

    #[test]
    fn flicker_dims_over_time_and_never_by_more_than_asked() {
        let v = values();
        let steady = [0.0, 0.4, 1.7].map(|t| sum(&shine(&v, 96, 54, t)));
        assert!(steady.iter().all(|s| *s == steady[0]));
        let k: Vec<f32> = (0..60).map(|i| flicker(0.5, v[p::FLICKER_SPEED], i as f32 / 30.0)).collect();
        assert!(k.iter().all(|x| (0.5..=1.0).contains(x)), "{k:?}");
        assert!(k.iter().fold(0.0f32, |m, x| m.max(*x)) - k.iter().fold(1.0f32, |m, x| m.min(*x)) > 0.15, "{k:?}");
    }

    /// Every look over a dark and a bright picture, to look at: HALOS_TEST_PNG is a folder
    /// (it gets .ppm files).
    #[test]
    #[ignore]
    fn looks_to_look_at() {
        let dir = std::path::PathBuf::from(std::env::var_os("HALOS_TEST_PNG").expect("set HALOS_TEST_PNG"));
        let (w, h) = (960usize, 540usize);
        for (n, look) in LOOKS.iter().enumerate() {
            for (back, name) in [(0, "dark"), (1, "bright")] {
                let mut v = values();
                STYLE.iter().zip(look.v).for_each(|(i, x)| v[*i] = x);
                let mut img = Image::generate(w, h, |_, y| {
                    let k = y as f32 / h as f32;
                    if back == 0 { [0.03 + 0.03 * k, 0.04 + 0.03 * k, 0.07, 1.0] } else { [0.35 + 0.4 * k, 0.55 + 0.25 * k, 0.85, 1.0] }
                });
                add(&mut img, &v, 0.0, Layer::full(w as f32, h as f32));
                let mut out = format!("P6 {w} {h} 255\n").into_bytes();
                out.extend(img.to_rgba8().chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
                std::fs::write(dir.join(format!("{n}_{name}.ppm")), out).unwrap();
            }
        }
    }
}
