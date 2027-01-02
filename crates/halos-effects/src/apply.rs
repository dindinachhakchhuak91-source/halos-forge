//! Effect implementations.

use std::f32::consts::PI;

use crate::color::{self, hsv_to_rgb, rgb_to_hsv, smoothstep};
use crate::image::{Image, Px, add4, blur, box_blur, lerp4, luma, scale4};

/// What an effect may need besides its parameters.
pub struct Ctx<'a> {
    /// Render scale (preview quality): multiply pixel sizes by this.
    pub scale: f32,
    /// Sequence frame being rendered (for animated noise).
    pub frame: i64,
    /// Seconds since the clip started (for waves etc.).
    pub seconds: f64,
    /// The effect's text setting (e.g. LUT path).
    pub text: &'a str,
}

pub fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
pub fn rand01(a: u32, b: u32, c: u32) -> f32 {
    (hash(a.wrapping_mul(73_856_093) ^ hash(b.wrapping_mul(19_349_663) ^ hash(c.wrapping_add(83_492_791)))) & 0xFFFFFF) as f32 / 16_777_216.0
}

fn p(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().unwrap_or(0.0)
}

/// Averages `n` samples taken by `at(k)` for k in 0..n.
#[inline]
fn average(n: usize, at: impl Fn(usize) -> Px) -> Px {
    let mut s = [0.0; 4];
    for k in 0..n {
        s = add4(s, at(k));
    }
    scale4(s, 1.0 / n as f32)
}

/// Runs a canvas or source effect in place. Effects handled elsewhere (transform-stage,
/// temporal, blend mode) are ignored here.
pub fn apply(id: &str, img: &mut Image, v: &[f32], cx: &Ctx) {
    if img.is_empty() {
        return;
    }
    let s = cx.scale.max(0.01);
    let (w, h) = (img.w as f32, img.h as f32);
    match id {
        "directional_blur" => {
            let len = p(v, 1) * s;
            if len < 0.5 {
                return;
            }
            let a = p(v, 0).to_radians();
            let (dx, dy) = (a.cos(), a.sin());
            let n = (len / 1.5).clamp(3.0, 64.0) as usize;
            let src = img.clone();
            img.for_each_mut(|x, y, px| {
                let (cx0, cy0) = (x as f32 + 0.5, y as f32 + 0.5);
                *px = average(n, |k| {
                    let o = (k as f32 / (n - 1) as f32 - 0.5) * len;
                    src.sample_clamped(cx0 + dx * o, cy0 + dy * o)
                });
            });
        }
        "radial_blur" => {
            let amount = p(v, 2) / 100.0;
            if amount <= 0.0 {
                return;
            }
            let (ccx, ccy) = (p(v, 0) / 100.0 * w, p(v, 1) / 100.0 * h);
            let n = (amount * 60.0).clamp(6.0, 48.0) as usize;
            let src = img.clone();
            img.for_each_mut(|x, y, px| {
                let (px0, py0) = (x as f32 + 0.5 - ccx, y as f32 + 0.5 - ccy);
                *px = average(n, |k| {
                    let f = 1.0 - amount * 0.4 * (k as f32 / (n - 1) as f32);
                    src.sample_clamped(ccx + px0 * f, ccy + py0 * f)
                });
            });
        }
        "spin_blur" => {
            let ang = p(v, 2).to_radians();
            if ang <= 0.0 {
                return;
            }
            let (ccx, ccy) = (p(v, 0) / 100.0 * w, p(v, 1) / 100.0 * h);
            let n = (ang * 60.0).clamp(6.0, 48.0) as usize;
            let rots: Vec<(f32, f32)> = (0..n).map(|k| (k as f32 / (n - 1) as f32 - 0.5) * ang).map(|a| (a.cos(), a.sin())).collect();
            let src = img.clone();
            img.for_each_mut(|x, y, px| {
                let (dx, dy) = (x as f32 + 0.5 - ccx, y as f32 + 0.5 - ccy);
                *px = average(n, |k| {
                    let (c, sn) = rots[k];
                    src.sample_clamped(ccx + dx * c - dy * sn, ccy + dx * sn + dy * c)
                });
            });
        }
        "crop" => crop(img, p(v, 0), p(v, 1), p(v, 2), p(v, 3), p(v, 4) * s),
        "flip" => {
            let (fh, fv) = (p(v, 0) > 0.5, p(v, 1) > 0.5);
            if !fh && !fv {
                return;
            }
            let src = img.clone();
            let (iw, ih) = (img.w, img.h);
            img.for_each_mut(|x, y, px| {
                let sx = if fh { iw - 1 - x } else { x };
                let sy = if fv { ih - 1 - y } else { y };
                *px = src.px[sy * iw + sx];
            });
        }
        "gaussian_blur" => {
            let r = p(v, 0) * s;
            let clamp = p(v, 2) > 0.5;
            match p(v, 1) as i32 {
                1 => blur(img, r, 0.0, clamp),
                2 => blur(img, 0.0, r, clamp),
                _ => blur(img, r, r, clamp),
            }
        }
        "box_blur" => box_blur(img, (p(v, 0) * s).round() as usize, p(v, 1) > 0.5),
        "sharpen" => unsharp(img, p(v, 0) / 100.0, 1.2 * s, 0.0),
        "unsharp_mask" => unsharp(img, p(v, 0) / 100.0, p(v, 1) * s, p(v, 2) / 255.0),
        "brightness_contrast" => {
            let (b, c) = (p(v, 0) / 100.0 * 0.5, 1.0 + p(v, 1) / 100.0);
            img.map_rgb(|x| x.map(|ch| (ch - 0.5) * c + 0.5 + b));
        }
        "exposure" => {
            let (ev, off, g) = (2f32.powf(p(v, 0)), p(v, 1), p(v, 2).max(0.01));
            img.map_rgb(|x| x.map(|ch| (ch * ev + off).max(0.0).powf(1.0 / g)));
        }
        "saturation_vibrance" => {
            let (sat, vib) = (p(v, 0), p(v, 1));
            img.map_rgb(|x| color::saturate(x, sat, vib));
        }
        "hue_shift" => {
            let d = p(v, 0);
            img.map_rgb(|x| {
                let mut hsv = rgb_to_hsv(x);
                hsv[0] += d;
                hsv_to_rgb(hsv)
            });
        }
        "temperature_tint" => {
            let (t, n) = (p(v, 0), p(v, 1));
            img.map_rgb(|x| color::temp_tint(x, t, n));
        }
        "levels" => {
            let (ib, iw) = (p(v, 0) / 255.0, (p(v, 1) / 255.0).max(p(v, 0) / 255.0 + 1e-3));
            let g = p(v, 2).max(0.01);
            let (ob, ow) = (p(v, 3) / 255.0, p(v, 4) / 255.0);
            img.map_rgb(|x| x.map(|ch| ob + ((ch - ib) / (iw - ib)).clamp(0.0, 1.0).powf(1.0 / g) * (ow - ob)));
        }
        "curves" => {
            let ch = p(v, 0) as usize;
            let lut = color::curve_lut([p(v, 1) / 100.0, p(v, 2) / 100.0, p(v, 3) / 100.0, p(v, 4) / 100.0, p(v, 5) / 100.0]);
            img.map_rgb(|mut x| {
                match ch {
                    1..=3 => x[ch - 1] = color::lut1d(&lut, x[ch - 1]),
                    _ => x = x.map(|c| color::lut1d(&lut, c)),
                }
                x
            });
        }
        "lift_gamma_gain" => {
            let l = [p(v, 0), p(v, 1), p(v, 2)];
            let g = [p(v, 3), p(v, 4), p(v, 5)];
            let k = [p(v, 6), p(v, 7), p(v, 8)];
            img.map_rgb(|x| [0, 1, 2].map(|i| color::lgg(x[i], l[i], g[i], k[i])));
        }
        "lut" => {
            if cx.text.is_empty() {
                return;
            }
            let Ok(lut) = color::load_lut(cx.text) else { return };
            let mix = p(v, 0) / 100.0;
            img.map_rgb(|x| {
                let y = lut.apply(x);
                [0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * mix)
            });
        }
        "black_white" => {
            let a = p(v, 0) / 100.0;
            img.map_rgb(|x| {
                let l = luma(x);
                x.map(|c| c + (l - c) * a)
            });
        }
        "invert" => {
            let a = p(v, 0) / 100.0;
            img.map_rgb(|x| x.map(|c| c + (1.0 - 2.0 * c) * a));
        }
        "vignette" => {
            let amount = p(v, 0) / 100.0;
            let inner = p(v, 1) / 100.0 * 0.9;
            let outer = inner + p(v, 2) / 100.0 * 0.8 + 0.02;
            img.for_each_mut(|x, y, px| {
                let dx = (x as f32 + 0.5) / w * 2.0 - 1.0;
                let dy = (y as f32 + 0.5) / h * 2.0 - 1.0;
                let d = (dx * dx + dy * dy).sqrt() / std::f32::consts::SQRT_2;
                let f = smoothstep(inner, outer, d);
                for c in 0..3 {
                    px[c] = if amount >= 0.0 { px[c] * (1.0 - f * amount) } else { px[c] + (px[3] - px[c]) * f * -amount };
                }
            });
        }
        "glow" => {
            let thr = p(v, 0) / 100.0;
            let mut bright = img.clone();
            bright.for_each_mut(|_, _, px| {
                let a = px[3];
                if a <= 1e-6 {
                    return;
                }
                let l = luma([px[0] / a, px[1] / a, px[2] / a]);
                let k = ((l - thr) / (1.0 - thr).max(0.02)).clamp(0.0, 1.0);
                *px = scale4(*px, k);
            });
            blur(&mut bright, p(v, 1) * s, p(v, 1) * s, false);
            let k = p(v, 2) / 100.0;
            let w0 = img.w;
            img.for_each_mut(|x, y, px| {
                let g = bright.px[y * w0 + x];
                for c in 0..3 {
                    px[c] = (px[c] + g[c] * k).min(1.0);
                }
                px[3] = (px[3] + g[3] * k).min(1.0);
            });
        }
        "film_grain" => {
            let amount = p(v, 0) / 100.0 * 0.35;
            let size = (p(v, 1) * s).max(1.0);
            let colored = p(v, 2) > 0.5;
            let f = cx.frame as u32;
            img.for_each_mut(|x, y, px| {
                let (gx, gy) = ((x as f32 / size) as u32, (y as f32 / size) as u32);
                let n = |ch: u32| (rand01(gx, gy, f.wrapping_mul(3).wrapping_add(ch)) + rand01(gx, gy, f.wrapping_mul(7).wrapping_add(ch + 11)) - 1.0) * amount;
                let mono = n(0);
                for c in 0..3 {
                    let d = if colored { n(c as u32 + 1) } else { mono };
                    px[c] = (px[c] + d * px[3]).clamp(0.0, px[3]);
                }
            });
        }
        "chromatic_aberration" => {
            let amt = p(v, 0) * s;
            if amt <= 0.0 {
                return;
            }
            let radial = p(v, 1) > 0.5;
            let src = img.clone();
            let (hw, hh) = (w / 2.0, h / 2.0);
            let norm = (hw * hw + hh * hh).sqrt();
            img.for_each_mut(|x, y, px| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (ox, oy) = if radial { ((fx - hw) / norm * amt, (fy - hh) / norm * amt) } else { (amt, 0.0) };
                let r = src.sample_clamped(fx + ox, fy + oy);
                let c = src.px[y * src.w + x];
                let b = src.sample_clamped(fx - ox, fy - oy);
                *px = [r[0], c[1], b[2], c[3].max(r[3]).max(b[3])];
            });
        }
        "pixelate" => {
            let b = (p(v, 0) * s).round().max(1.0) as usize;
            if b <= 1 {
                return;
            }
            let (iw, ih) = (img.w, img.h);
            let (bw, bh) = (iw.div_ceil(b), ih.div_ceil(b));
            let mut means = vec![[0.0f32; 4]; bw * bh];
            for (i, m) in means.iter_mut().enumerate() {
                let (bx, by) = (i % bw, i / bw);
                let (x0, y0) = (bx * b, by * b);
                let (x1, y1) = ((x0 + b).min(iw), (y0 + b).min(ih));
                let mut s4 = [0.0; 4];
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        s4 = add4(s4, img.px[yy * iw + xx]);
                    }
                }
                *m = scale4(s4, 1.0 / ((x1 - x0) * (y1 - y0)) as f32);
            }
            img.for_each_mut(|x, y, px| *px = means[(y / b) * bw + x / b]);
        }
        "posterize" => {
            let n = p(v, 0).max(2.0) - 1.0;
            img.map_rgb(|x| x.map(|c| (c * n).round() / n));
        }
        "edge_detect" => {
            let k = p(v, 0) / 100.0;
            let inv = p(v, 1) > 0.5;
            let mix = p(v, 2) / 100.0;
            let src = img.clone();
            let l = |x: isize, y: isize| {
                let q = src.get_clamped(x, y);
                luma([q[0], q[1], q[2]])
            };
            img.for_each_mut(|x, y, px| {
                let (x, y) = (x as isize, y as isize);
                let gx = -l(x - 1, y - 1) - 2.0 * l(x - 1, y) - l(x - 1, y + 1) + l(x + 1, y - 1) + 2.0 * l(x + 1, y) + l(x + 1, y + 1);
                let gy = -l(x - 1, y - 1) - 2.0 * l(x, y - 1) - l(x + 1, y - 1) + l(x - 1, y + 1) + 2.0 * l(x, y + 1) + l(x + 1, y + 1);
                let mut e = ((gx * gx + gy * gy).sqrt() * k).min(1.0);
                if inv {
                    e = 1.0 - e;
                }
                let a = px[3];
                let edge = [e * a, e * a, e * a, a];
                *px = lerp4(edge, *px, mix);
            });
        }
        crate::flare::ID => crate::flare::add(img, v, cx.seconds as f32, crate::light::Layer::full(w, h)),
        crate::light::ID => crate::light::relight(img, None, v, s, crate::light::Layer::full(w, h)),
        "drop_shadow" => {
            let dist = p(v, 0) * s;
            let ang = p(v, 1).to_radians();
            let (ox, oy) = (ang.cos() * dist, ang.sin() * dist);
            let op = p(v, 3) / 100.0;
            let mut shadow = img.clone();
            let src = img.clone();
            shadow.for_each_mut(|x, y, px| {
                let a = src.sample(x as f32 + 0.5 - ox, y as f32 + 0.5 - oy)[3];
                *px = [0.0, 0.0, 0.0, a * op];
            });
            blur(&mut shadow, p(v, 2) * s, p(v, 2) * s, false);
            crate::image::composite(&mut shadow, img, crate::image::Blend::Normal);
            *img = shadow;
        }
        "chroma_key" => {
            let key = p(v, 0);
            let tol = p(v, 1) * 0.9;
            let soft = p(v, 2) * 0.9 + 0.5;
            let min_sat = p(v, 3) / 100.0;
            let spill = p(v, 4) / 100.0;
            img.for_each_mut(|_, _, px| {
                let a = px[3];
                if a <= 1e-6 {
                    return;
                }
                let c = [px[0] / a, px[1] / a, px[2] / a];
                let hsv = rgb_to_hsv(c);
                let d = {
                    let d = (hsv[0] - key).rem_euclid(360.0);
                    d.min(360.0 - d)
                };
                // Weakly colored pixels (greys, skin in shadow) are never keyed.
                let colorful = smoothstep(min_sat * 0.6, min_sat.max(0.01), hsv[1]) * smoothstep(0.04, 0.12, hsv[2]);
                let keep = 1.0 - (1.0 - smoothstep(tol, tol + soft, d)) * colorful;
                // Spill: pull the key color out of what remains near the key hue.
                let near = (1.0 - smoothstep(0.0, tol + soft + 40.0, d)) * spill * hsv[1].min(1.0);
                let l = luma(c);
                let c2 = c.map(|ch| ch + (l - ch) * near);
                let na = a * keep;
                *px = [c2[0] * na, c2[1] * na, c2[2] * na, na];
            });
        }
        "luma_key" => {
            let thr = p(v, 0) / 100.0;
            let soft = (p(v, 1) / 100.0).max(0.005);
            let brights = p(v, 2) > 0.5;
            img.for_each_mut(|_, _, px| {
                let a = px[3];
                if a <= 1e-6 {
                    return;
                }
                let l = luma([px[0] / a, px[1] / a, px[2] / a]);
                let mut keep = smoothstep(thr - soft / 2.0, thr + soft / 2.0, l);
                if brights {
                    keep = 1.0 - smoothstep(1.0 - thr - soft / 2.0, 1.0 - thr + soft / 2.0, l);
                }
                *px = scale4(*px, keep);
            });
        }
        "rect_mask" => {
            let (ccx, ccy) = (p(v, 0) / 100.0 * w, p(v, 1) / 100.0 * h);
            let (hx, hy) = (p(v, 2) / 200.0 * w, p(v, 3) / 200.0 * h);
            let r = p(v, 4) / 100.0 * hx.min(hy) * 2.0;
            let r = r.min(hx.min(hy));
            let f = (p(v, 5) * s).max(1.0);
            let inv = p(v, 6) > 0.5;
            mask(img, inv, |x, y| {
                let qx = (x - ccx).abs() - (hx - r);
                let qy = (y - ccy).abs() - (hy - r);
                let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                let sd = outside + qx.max(qy).min(0.0) - r;
                1.0 - smoothstep(-f / 2.0, f / 2.0, sd)
            });
        }
        "ellipse_mask" => {
            let (ccx, ccy) = (p(v, 0) / 100.0 * w, p(v, 1) / 100.0 * h);
            let (rx, ry) = ((p(v, 2) / 200.0 * w).max(0.5), (p(v, 3) / 200.0 * h).max(0.5));
            let f = (p(v, 4) * s).max(1.0);
            let inv = p(v, 5) > 0.5;
            mask(img, inv, |x, y| {
                let (qx, qy) = ((x - ccx) / rx, (y - ccy) / ry);
                let d = ((qx * qx + qy * qy).sqrt() - 1.0) * rx.min(ry);
                1.0 - smoothstep(-f / 2.0, f / 2.0, d)
            });
        }
        "bezier_mask" => {
            let pts: Vec<(f32, f32)> = (0..4).map(|i| (p(v, i * 2) / 100.0 * w, p(v, i * 2 + 1) / 100.0 * h)).collect();
            let poly = smooth_polygon(&pts, p(v, 8) / 100.0, 24);
            let f = (p(v, 9) * s).max(1.0);
            let inv = p(v, 10) > 0.5;
            mask(img, inv, |x, y| {
                let d = polygon_sdf(&poly, x, y);
                1.0 - smoothstep(-f / 2.0, f / 2.0, d)
            });
        }
        "wave" => {
            let amp = p(v, 0) * s;
            let wl = (p(v, 1) * s).max(1.0);
            let phase = cx.seconds as f32 * p(v, 2) * 2.0 * PI;
            let vertical = p(v, 3) as i32 == 1;
            let src = img.clone();
            img.for_each_mut(|x, y, px| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                *px = if vertical {
                    src.sample_clamped(fx, fy + amp * (fx / wl * 2.0 * PI + phase).sin())
                } else {
                    src.sample_clamped(fx + amp * (fy / wl * 2.0 * PI + phase).sin(), fy)
                };
            });
        }
        "lens_distortion" => {
            let k = p(v, 0) / 100.0 * 0.5;
            let zoom = (p(v, 1) / 100.0).max(0.05);
            let src = img.clone();
            let (hw, hh) = (w / 2.0, h / 2.0);
            let norm = (hw * hw + hh * hh).sqrt();
            img.for_each_mut(|x, y, px| {
                let (dx, dy) = ((x as f32 + 0.5 - hw) / norm, (y as f32 + 0.5 - hh) / norm);
                let r2 = dx * dx + dy * dy;
                let f = (1.0 + k * r2) / zoom;
                *px = src.sample(hw + dx * f * norm, hh + dy * f * norm);
            });
        }
        "mirror" => {
            let mode = p(v, 0) as i32;
            let src = img.clone();
            let (iw, ih) = (img.w, img.h);
            img.for_each_mut(|x, y, px| {
                let (mut sx, mut sy) = (x, y);
                match mode {
                    0 if x >= iw / 2 => sx = iw - 1 - x,
                    1 if x < iw / 2 => sx = iw - 1 - x,
                    2 if y >= ih / 2 => sy = ih - 1 - y,
                    3 if y < ih / 2 => sy = ih - 1 - y,
                    4 => {
                        if x >= iw / 2 {
                            sx = iw - 1 - x;
                        }
                        if y >= ih / 2 {
                            sy = ih - 1 - y;
                        }
                    }
                    _ => {}
                }
                *px = src.px[sy * iw + sx];
            });
        }
        _ => {}
    }
}

/// Multiplies alpha by a mask computed from pixel-center coordinates.
fn mask(img: &mut Image, invert: bool, m: impl Fn(f32, f32) -> f32 + Sync) {
    img.for_each_mut(|x, y, px| {
        let mut k = m(x as f32 + 0.5, y as f32 + 0.5);
        if invert {
            k = 1.0 - k;
        }
        *px = scale4(*px, k.clamp(0.0, 1.0));
    });
}

/// Crops edges given in percent, with an optional soft edge.
pub fn crop(img: &mut Image, l: f32, r: f32, t: f32, b: f32, feather: f32) {
    if l <= 0.0 && r <= 0.0 && t <= 0.0 && b <= 0.0 {
        return;
    }
    let (w, h) = (img.w as f32, img.h as f32);
    let (x0, x1) = (l / 100.0 * w, w - r / 100.0 * w);
    let (y0, y1) = (t / 100.0 * h, h - b / 100.0 * h);
    let f = feather.max(1.0);
    img.for_each_mut(|x, y, px| {
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        let d = (fx - x0).min(x1 - fx).min(fy - y0).min(y1 - fy);
        let k = if feather > 0.0 { smoothstep(0.0, f, d) } else { (d + 0.5).clamp(0.0, 1.0) };
        *px = scale4(*px, k);
    });
}

fn unsharp(img: &mut Image, amount: f32, radius: f32, threshold: f32) {
    if amount <= 0.0 {
        return;
    }
    let mut b = img.clone();
    blur(&mut b, radius, radius, true);
    let w = img.w;
    img.for_each_mut(|x, y, px| {
        let bl = b.px[y * w + x];
        for c in 0..3 {
            let d = px[c] - bl[c];
            if d.abs() >= threshold {
                px[c] = (px[c] + d * amount).clamp(0.0, px[3]);
            }
        }
    });
}

/// Closed curve through `pts`: straight edges at `smooth` 0, Catmull-Rom at 1.
pub fn smooth_polygon(pts: &[(f32, f32)], smooth: f32, steps: usize) -> Vec<(f32, f32)> {
    let n = pts.len();
    let mut out = Vec::with_capacity(n * steps);
    for i in 0..n {
        let p0 = pts[(i + n - 1) % n];
        let p1 = pts[i];
        let p2 = pts[(i + 1) % n];
        let p3 = pts[(i + 2) % n];
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let (t2, t3) = (t * t, t * t * t);
            let cr = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            let lin = (p1.0 + (p2.0 - p1.0) * t, p1.1 + (p2.1 - p1.1) * t);
            let curve = (cr(p0.0, p1.0, p2.0, p3.0), cr(p0.1, p1.1, p2.1, p3.1));
            out.push((lin.0 + (curve.0 - lin.0) * smooth, lin.1 + (curve.1 - lin.1) * smooth));
        }
    }
    out
}

/// Signed distance to a closed polygon (negative inside).
pub fn polygon_sdf(poly: &[(f32, f32)], x: f32, y: f32) -> f32 {
    let n = poly.len();
    let mut d2 = f32::MAX;
    let mut inside = false;
    for i in 0..n {
        let (ax, ay) = poly[i];
        let (bx, by) = poly[(i + 1) % n];
        let (ex, ey) = (bx - ax, by - ay);
        let (wx, wy) = (x - ax, y - ay);
        let t = ((wx * ex + wy * ey) / (ex * ex + ey * ey).max(1e-9)).clamp(0.0, 1.0);
        let (qx, qy) = (wx - ex * t, wy - ey * t);
        d2 = d2.min(qx * qx + qy * qy);
        if (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * ex {
            inside = !inside;
        }
    }
    let d = d2.sqrt();
    if inside { -d } else { d }
}

/// Averages neighboring source frames (`frames[center]` is the current one).
pub fn frame_blend(frames: &[Image], center: usize, mix: f32) -> Image {
    let mut out = frames[center].clone();
    if frames.len() < 2 {
        return out;
    }
    let n = frames.len() as f32;
    let w = out.w;
    out.for_each_mut(|x, y, px| {
        let i = y * w + x;
        let mut s = [0.0; 4];
        for f in frames {
            if f.w == w && f.px.len() > i {
                s = add4(s, f.px[i]);
            }
        }
        *px = lerp4(*px, scale4(s, 1.0 / n), mix);
    });
    out
}

/// Blurs `cur` along the motion measured from `prev` to `cur`.
pub fn optical_flow_blur(cur: &Image, prev: &Image, amount: f32, samples: usize) -> Image {
    if prev.w != cur.w || prev.h != cur.h || amount <= 0.0 {
        return cur.clone();
    }
    // Motion field on a coarse grid via block matching of luma.
    const DOWN: usize = 4;
    let (sw, sh) = (cur.w / DOWN, cur.h / DOWN);
    if sw < 16 || sh < 16 {
        return cur.clone();
    }
    let small = |img: &Image| -> Vec<f32> {
        let mut v = vec![0.0; sw * sh];
        for y in 0..sh {
            for x in 0..sw {
                let q = img.px[(y * DOWN + DOWN / 2) * img.w + x * DOWN + DOWN / 2];
                v[y * sw + x] = luma([q[0], q[1], q[2]]);
            }
        }
        v
    };
    let (a, b) = (small(prev), small(cur));
    const BLK: usize = 8;
    const SR: isize = 6;
    let (gw, gh) = (sw / BLK, sh / BLK);
    use rayon::prelude::*;
    let mut field: Vec<(f32, f32)> = (0..gw * gh)
        .into_par_iter()
        .map(|i| {
            let (gx, gy) = (i % gw, i / gw);
            let (x0, y0) = ((gx * BLK) as isize, (gy * BLK) as isize);
            let mut best = (f32::MAX, 0isize, 0isize);
            for dy in -SR..=SR {
                for dx in -SR..=SR {
                    let mut s = 0.0;
                    for j in 0..BLK as isize {
                        for k in 0..BLK as isize {
                            let (px, py) = (x0 + k, y0 + j);
                            let (qx, qy) = ((px + dx).clamp(0, sw as isize - 1), (py + dy).clamp(0, sh as isize - 1));
                            s += (a[py as usize * sw + px as usize] - b[qy as usize * sw + qx as usize]).abs();
                        }
                    }
                    // Prefer no motion on ties (flat areas).
                    let s = s + (dx.abs() + dy.abs()) as f32 * 0.01;
                    if s < best.0 {
                        best = (s, dx, dy);
                    }
                }
            }
            ((best.1 * DOWN as isize) as f32, (best.2 * DOWN as isize) as f32)
        })
        .collect();
    // Smooth the field a little.
    let raw = field.clone();
    for gy in 0..gh {
        for gx in 0..gw {
            let mut s = (0.0, 0.0);
            let mut n = 0.0;
            for j in gy.saturating_sub(1)..(gy + 2).min(gh) {
                for i in gx.saturating_sub(1)..(gx + 2).min(gw) {
                    s.0 += raw[j * gw + i].0;
                    s.1 += raw[j * gw + i].1;
                    n += 1.0;
                }
            }
            field[gy * gw + gx] = (s.0 / n, s.1 / n);
        }
    }
    let cell = (BLK * DOWN) as f32;
    let mut out = cur.clone();
    let samples = samples.max(2);
    out.for_each_mut(|x, y, px| {
        // Bilinear interpolation of the motion vector.
        let fx = ((x as f32 + 0.5) / cell - 0.5).clamp(0.0, (gw - 1) as f32);
        let fy = ((y as f32 + 0.5) / cell - 0.5).clamp(0.0, (gh - 1) as f32);
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let g = |i: usize, j: usize| field[j.min(gh - 1) * gw + i.min(gw - 1)];
        let lerp = |a: (f32, f32), b: (f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let m = lerp(lerp(g(ix, iy), g(ix + 1, iy), tx), lerp(g(ix, iy + 1), g(ix + 1, iy + 1), tx), ty);
        let (mx, my) = (m.0 * amount, m.1 * amount);
        if mx.abs() + my.abs() < 0.5 {
            return;
        }
        let (cx0, cy0) = (x as f32 + 0.5, y as f32 + 0.5);
        *px = average(samples, |k| {
            let o = k as f32 / (samples - 1) as f32 - 0.5;
            cur.sample_clamped(cx0 + mx * o, cy0 + my * o)
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> Ctx<'static> {
        Ctx { scale: 1.0, frame: 0, seconds: 0.0, text: "" }
    }

    #[test]
    fn every_canvas_effect_runs_with_defaults() {
        for spec in crate::catalog::EFFECTS.iter().filter(|e| e.stage != crate::catalog::Stage::Audio) {
            let mut img = Image::generate(64, 36, |x, y| [x as f32 / 64.0, y as f32 / 36.0, 0.5, 1.0]);
            apply(spec.id, &mut img, &spec.defaults(), &cx());
            assert!(img.px.iter().all(|p| p.iter().all(|c| c.is_finite())), "{} produced NaN", spec.id);
            assert_eq!((img.w, img.h), (64, 36), "{}", spec.id);
        }
    }

    #[test]
    fn chroma_key_removes_green_keeps_red() {
        let mut img = Image::from_rgba8(2, 1, &[0, 200, 40, 255, 220, 30, 30, 255]);
        let spec = crate::catalog::effect("chroma_key").unwrap();
        apply("chroma_key", &mut img, &spec.defaults(), &cx());
        assert!(img.px[0][3] < 0.05);
        assert!(img.px[1][3] > 0.95);
    }

    #[test]
    fn polygon_inside_outside() {
        let sq = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        assert!(polygon_sdf(&sq, 5.0, 5.0) < 0.0);
        assert!((polygon_sdf(&sq, 15.0, 5.0) - 5.0).abs() < 1e-4);
    }
}

/// How the Transform and Camera Shake effects move a clip, `seconds` into it: offset
/// (px of a 1080-line frame for shake, sequence px for Transform; see `shake`), scale
/// factor and rotation in degrees. `None` for other effects.
pub fn motion(id: &str, v: &[f32], seconds: f32) -> Option<Motion> {
    let p = |i: usize| v.get(i).copied().unwrap_or(0.0);
    match id {
        "transform" => Some(Motion { offset: [p(0), p(1)], scale: p(2) / 100.0, rotation: p(3), shake: false }),
        "camera_shake" => {
            // Smooth noise: random values at a steady pace, eased between.
            let seed = p(3).max(0.0) as u32;
            let noise = |ch: u32, f: f32| {
                let x = seconds.max(0.0) * f;
                let (i, u) = (x.floor() as u32, x.fract());
                let (a, b) = (rand01(i, seed, ch), rand01(i + 1, seed, ch));
                (a + (b - a) * u * u * (3.0 - 2.0 * u)) * 2.0 - 1.0
            };
            // A slower and a faster wobble together look handheld.
            let wobble = |ch: u32| noise(ch, p(1)) * 0.7 + noise(ch + 10, p(1) * 2.1) * 0.3;
            Some(Motion { offset: [wobble(1) * p(0), wobble(2) * p(0)], scale: 1.0, rotation: wobble(3) * p(2), shake: true })
        }
        _ => None,
    }
}

/// See [`motion`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub offset: [f32; 2],
    pub scale: f32,
    pub rotation: f32,
    /// The offset is in pixels of a 1080-line frame.
    pub shake: bool,
}
