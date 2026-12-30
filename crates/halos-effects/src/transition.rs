//! Transition implementations: combine the outgoing layer `a` and incoming layer `b`
//! (same size; either may be fully transparent) at progress `t` (0..1).

use crate::apply::{Ctx, rand01};
use crate::color::smoothstep;
use crate::image::{Image, Px, blur, lerp4};

fn ease(t: f32) -> f32 {
    smoothstep(0.0, 1.0, t)
}

/// Unit vector the content moves in for a direction choice (Left, Right, Up, Down).
fn dir(i: f32) -> (f32, f32) {
    match i as i32 {
        0 => (-1.0, 0.0),
        1 => (1.0, 0.0),
        2 => (0.0, -1.0),
        _ => (0.0, 1.0),
    }
}

fn over(top: Px, bottom: Px) -> Px {
    let k = 1.0 - top[3];
    [top[0] + bottom[0] * k, top[1] + bottom[1] * k, top[2] + bottom[2] * k, top[3] + bottom[3] * k]
}

fn param(p: &[f32], i: usize, default: f32) -> f32 {
    p.get(i).copied().unwrap_or(default)
}

pub fn transition(id: &str, a: &Image, b: &Image, t: f32, p: &[f32], cx: &Ctx) -> Image {
    let t = t.clamp(0.0, 1.0);
    let (w, h) = (a.w as f32, a.h as f32);
    let iw = a.w;
    match id {
        "dip_black" | "dip_white" => {
            let c: Px = if id == "dip_black" { [0.0, 0.0, 0.0, 1.0] } else { [1.0, 1.0, 1.0, 1.0] };
            Image::generate(a.w, a.h, |x, y| {
                let i = y * iw + x;
                if t < 0.5 { lerp4(a.px[i], c, ease(t * 2.0)) } else { lerp4(c, b.px[i], ease(t * 2.0 - 1.0)) }
            })
        }
        "wipe" => {
            let (dx, dy) = dir(param(p, 0, 1.0));
            let soft = (param(p, 1, 5.0) / 100.0).max(1.5 / w.max(h));
            let edge = t * (1.0 + soft);
            Image::generate(a.w, a.h, |x, y| {
                let (u, v) = ((x as f32 + 0.5) / w, (y as f32 + 0.5) / h);
                let pos = if dx > 0.0 {
                    u
                } else if dx < 0.0 {
                    1.0 - u
                } else if dy > 0.0 {
                    v
                } else {
                    1.0 - v
                };
                let k = 1.0 - smoothstep(edge - soft, edge, pos);
                let i = y * iw + x;
                lerp4(a.px[i], b.px[i], k)
            })
        }
        "clock_wipe" => {
            let soft = (param(p, 0, 2.0) / 360.0).max(0.002);
            let edge = t * (1.0 + soft);
            Image::generate(a.w, a.h, |x, y| {
                let (dx, dy) = (x as f32 + 0.5 - w / 2.0, y as f32 + 0.5 - h / 2.0);
                let ang = (dx.atan2(-dy) / (2.0 * std::f32::consts::PI)).rem_euclid(1.0);
                let k = 1.0 - smoothstep(edge - soft, edge, ang);
                let i = y * iw + x;
                lerp4(a.px[i], b.px[i], k)
            })
        }
        "slide" | "push" => {
            let (dx, dy) = dir(param(p, 0, 0.0));
            let e = ease(t);
            // `b` comes in from the side opposite the movement.
            let (bx, by) = (-dx * (1.0 - e) * w, -dy * (1.0 - e) * h);
            let (ax, ay) = if id == "push" { (dx * e * w, dy * e * h) } else { (0.0, 0.0) };
            Image::generate(a.w, a.h, |x, y| {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let top = b.sample(fx - bx, fy - by);
                let bottom = a.sample(fx - ax, fy - ay);
                over(top, bottom)
            })
        }
        "zoom" => {
            let k = param(p, 0, 100.0) / 100.0;
            let e = ease(t);
            let sa = 1.0 + k * e;
            let sb = 1.0 / (1.0 + k * (1.0 - e));
            let mix = smoothstep(0.3, 0.7, t);
            let (hw, hh) = (w / 2.0, h / 2.0);
            Image::generate(a.w, a.h, |x, y| {
                let (dx, dy) = (x as f32 + 0.5 - hw, y as f32 + 0.5 - hh);
                let pa = a.sample(hw + dx / sa, hh + dy / sa);
                let pb = b.sample(hw + dx / sb, hh + dy / sb);
                lerp4(pa, pb, mix)
            })
        }
        "blur_dissolve" => {
            let r = param(p, 0, 40.0) * cx.scale * (1.0 - (2.0 * t - 1.0).abs());
            let (mut ba, mut bb) = (a.clone(), b.clone());
            if r >= 0.5 {
                blur(&mut ba, r, r, true);
                blur(&mut bb, r, r, true);
            }
            let k = smoothstep(0.2, 0.8, t);
            Image::generate(a.w, a.h, |x, y| {
                let i = y * iw + x;
                lerp4(ba.px[i], bb.px[i], k)
            })
        }
        "glitch" => {
            let strength = param(p, 0, 60.0) / 100.0 * (1.0 - (2.0 * t - 1.0).abs());
            let seed = (cx.frame as u32).wrapping_mul(2_654_435_761);
            let band_h = (h / 18.0).max(2.0);
            Image::generate(a.w, a.h, |x, y| {
                let band = (y as f32 / band_h) as u32;
                let r1 = rand01(band, seed, 1);
                let r2 = rand01(band, seed, 2);
                let shift = if r1 < strength { (r2 - 0.5) * w * 0.25 * strength } else { 0.0 };
                // Bands near the middle may already show the other clip.
                let use_b = (t > 0.5) ^ (rand01(band, seed, 3) < strength * 0.5);
                let src = if use_b { b } else { a };
                let split = strength * 12.0 * cx.scale;
                let (fx, fy) = (x as f32 + 0.5 + shift, y as f32 + 0.5);
                let r = src.sample_clamped(fx + split, fy);
                let g = src.sample_clamped(fx, fy);
                let bl = src.sample_clamped(fx - split, fy);
                [r[0], g[1], bl[2], g[3].max(r[3]).max(bl[3])]
            })
        }
        // Cross dissolve and anything unknown.
        _ => Image::generate(a.w, a.h, |x, y| {
            let i = y * iw + x;
            lerp4(a.px[i], b.px[i], t)
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_start_at_a_and_end_at_b() {
        let a = Image::filled(32, 18, [1.0, 0.0, 0.0, 1.0]);
        let b = Image::filled(32, 18, [0.0, 0.0, 1.0, 1.0]);
        let cx = Ctx { scale: 1.0, frame: 0, seconds: 0.0, text: "" };
        for spec in crate::catalog::TRANSITIONS {
            let start = transition(spec.id, &a, &b, 0.0, &spec.defaults(), &cx);
            let end = transition(spec.id, &a, &b, 1.0, &spec.defaults(), &cx);
            let mid = start.px[9 * 32 + 16];
            let fin = end.px[9 * 32 + 16];
            assert!(mid[0] > 0.9 && mid[2] < 0.1, "{} start {:?}", spec.id, mid);
            assert!(fin[2] > 0.9 && fin[0] < 0.1, "{} end {:?}", spec.id, fin);
        }
    }
}
