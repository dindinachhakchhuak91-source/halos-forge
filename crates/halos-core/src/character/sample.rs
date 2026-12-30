//! A small person drawn from five sides, to try posing with before drawing one's own.

use super::{Character, Template};
use crate::paint::{Flat, Raster};
use crate::{FrameRate, Sequence};

type V3 = [f32; 3];

const LINE: [u8; 3] = [38, 34, 44];
const SKIN: [u8; 3] = [240, 190, 150];
const SHIRT: [u8; 3] = [74, 132, 178];
const PANTS: [u8; 3] = [70, 74, 92];
const HAIR: [u8; 3] = [96, 62, 44];
const SHOE: [u8; 3] = [196, 84, 62];

/// Paints where `far` (px outside of a shape) is below 0, with a line along its edge.
fn shape(r: &mut Raster, b: [f32; 4], fill: [u8; 3], line: f32, far: &dyn Fn(f32, f32) -> f32) {
    let rect = [b[0] as i32 - 8, b[1] as i32 - 8, b[2] as i32 + 8, b[3] as i32 + 8];
    let mut f = Flat::of(r, rect);
    let wide = rect[2] - rect[0];
    for (i, p) in f.px.chunks_exact_mut(4).enumerate() {
        let d = far((rect[0] + i as i32 % wide) as f32 + 0.5, (rect[1] + i as i32 / wide) as f32 + 0.5);
        let a = (0.5 - d).clamp(0.0, 1.0);
        if a > 0.0 {
            let inner = if line > 0.0 { (0.5 - d - line).clamp(0.0, 1.0) } else { 1.0 };
            for k in 0..3 {
                let c = LINE[k] as f32 + (fill[k] as f32 - LINE[k] as f32) * inner;
                p[k] = (c * a + p[k] as f32 * (1.0 - a)).round() as u8;
            }
            p[3] = (255.0 * a + p[3] as f32 * (1.0 - a)).round() as u8;
        }
    }
    r.put_flat(&f);
}

fn oval(r: &mut Raster, c: [f32; 2], h: [f32; 2], fill: [u8; 3], line: f32) {
    shape(r, [c[0] - h[0], c[1] - h[1], c[0] + h[0], c[1] + h[1]], fill, line, &|x, y| {
        let (u, v) = ((x - c[0]) / h[0], (y - c[1]) / h[1]);
        let k = u.hypot(v);
        let g = (u / h[0]).hypot(v / h[1]).max(1e-6);
        if k < 1e-3 { -h[0].min(h[1]) } else { k * (k - 1.0) / g }
    });
}

/// A tube through points with a thickness each.
fn tube(r: &mut Raster, pts: &[([f32; 2], f32)], fill: [u8; 3], line: f32) {
    let b = pts.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, (p, w)| [b[0].min(p[0] - w), b[1].min(p[1] - w), b[2].max(p[0] + w), b[3].max(p[1] + w)]);
    shape(r, b, fill, line, &|x, y| {
        pts.windows(2)
            .map(|w| {
                let ((a, ra), (b, rb)) = (w[0], w[1]);
                let d = [b[0] - a[0], b[1] - a[1]];
                let t = (((x - a[0]) * d[0] + (y - a[1]) * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-3)).clamp(0.0, 1.0);
                (x - a[0] - d[0] * t).hypot(y - a[1] - d[1] * t) - (ra + (rb - ra) * t)
            })
            .fold(f32::MAX, f32::min)
    });
}

/// The sample, `w`×`h`.
pub fn sample(rate: FrameRate, w: u32, h: u32) -> Sequence {
    build(rate, w, h, false)
}

/// `split`: each arm is two layers, closed at the elbow.
pub(crate) fn build(rate: FrameRate, w: u32, h: u32, split: bool) -> Sequence {
    let mut s = Sequence::character("Sample", rate, w, h, Template::Person, 5, false);
    let d = &mut s.drawing;
    if split {
        for side in ["Left", "Right"] {
            let i = d.layers.iter().position(|l| l.name == format!("{side} Arm")).unwrap();
            d.layers[i].name = format!("{side} Forearm");
            d.layers.insert(i + 1, crate::DrawLayer::new(format!("{side} Upper Arm")));
        }
        d.character.as_mut().unwrap().parts.clear();
    }
    let k = (h as f32 / 1080.0).min(w as f32 / 900.0);
    let (cx, top) = (w as f32 / 2.0, h as f32 * 0.5);
    let line = 5.0 * k;
    let c: Character = *d.character.clone().unwrap();
    let layer = |n: &str| d.layers.iter().find(|l| l.name == n).unwrap().id;
    let pages: Vec<_> = c.views.iter().map(|v| v.yaw).collect();
    let mut out: Vec<Vec<(crate::Id, Raster)>> = Vec::new();
    for yaw in pages {
        let (sn, cs) = yaw.to_radians().sin_cos();
        let at = |p: V3| [cx + (p[0] * cs + p[2] * sn) * k, top + p[1] * k];
        let deep = |p: V3| -p[0] * sn + p[2] * cs;
        let mut page: Vec<(crate::Id, Raster)> = Vec::new();
        let mut put = |n: &str, f: &dyn Fn(&mut Raster)| {
            let mut r = Raster::default();
            f(&mut r);
            if !r.is_empty() {
                page.push((layer(n), r));
            }
        };
        let side = sn.abs();
        // Around the middle of the head, by angles.
        let head = [0.0, -300.0, 0.0f32];
        let (hw, hh) = (92.0 - 6.0 * side, 104.0);
        put("Head", &|r| {
            tube(r, &[(at([0.0, -225.0, -4.0]), 27.0 * k), (at([0.0, -165.0, -4.0]), 27.0 * k)], SKIN, line);
            oval(r, at(head), [hw * k, hh * k], SKIN, line);
        });
        let on_head = |a: f32, y: f32| {
            let v = (a + yaw).to_radians();
            (at([0.0, y, 0.0])[0] + v.sin() * hw * 0.94 * k, top + y * k, v.cos())
        };
        for (n, a) in [("Left", -24.0f32), ("Right", 24.0)] {
            let (x, y, z) = on_head(a, -298.0);
            if z < 0.2 {
                continue;
            }
            let thin = z.min(1.0).powf(0.7);
            put(&format!("{n} Eye"), &|r| oval(r, [x, y], [23.0 * k * thin, 27.0 * k], [252, 252, 250], line));
            put(&format!("{n} Iris"), &|r| {
                let x = x + (a + yaw).to_radians().sin() * 4.0 * k;
                oval(r, [x, y + 2.0 * k], [13.0 * k * thin, 15.0 * k], [78, 124, 92], line * 0.7);
                oval(r, [x, y + 2.0 * k], [6.0 * k * thin, 7.5 * k], LINE, 0.0);
                oval(r, [x - 4.0 * k * thin, y - 4.0 * k], [3.6 * k * thin, 4.0 * k], [255, 255, 255], 0.0);
            });
            put(&format!("{n} Brow"), &|r| tube(r, &[([x - 20.0 * k * thin, y - 41.0 * k], 4.0 * k), ([x, y - 46.0 * k], 5.0 * k), ([x + 20.0 * k * thin, y - 41.0 * k], 4.0 * k)], HAIR, 0.0));
        }
        let (mx, my, mz) = on_head(0.0, -240.0);
        if mz > -0.05 {
            let t = mz.max(0.35);
            let mx = mx - side * 10.0 * k;
            put("Mouth", &|r| tube(r, &[([mx - 24.0 * k * t, my - 3.0 * k], 3.2 * k), ([mx - 8.0 * k * t, my + 2.0 * k], 3.6 * k), ([mx + 8.0 * k * t, my + 2.0 * k], 3.6 * k), ([mx + 24.0 * k * t, my - 3.0 * k], 3.2 * k)], [150, 62, 62], 0.0));
        }
        // Hair: a cap that comes down lower at the back.
        put("Hair", &|r| {
            let c = at([0.0, -322.0, -10.0]);
            let (rx, ry) = ((hw + 12.0) * k, 98.0 * k);
            shape(r, [c[0] - rx, c[1] - ry, c[0] + rx, c[1] + ry + 60.0 * k], HAIR, line, &|x, y| {
                let u = (x - c[0]) / rx;
                let round = ((u * u + ((y - c[1]) / ry).powi(2)).sqrt() - 1.0) * rx.min(ry);
                // Its lower edge goes around the head: high over the face, low behind.
                let turn = super::rig::wrap(u.clamp(-1.0, 1.0).asin().to_degrees() - yaw).abs();
                let low = c[1] + (-30.0 + 82.0 * super::rig::smooth(34.0, 78.0, turn)) * k;
                round.max(y - low)
            });
        });
        put("Back Hair", &|r| {
            let c = at([0.0, -290.0, -30.0]);
            oval(r, [c[0], c[1]], [(hw + 6.0) * k * (1.0 - 0.18 * side), 122.0 * k], HAIR, line);
        });
        put("Body", &|r| {
            let (a, b) = (74.0 - 26.0 * side, 58.0 - 14.0 * side);
            tube(r, &[(at([0.0, -128.0, 0.0]), a * k * 0.62), (at([0.0, -110.0, 0.0]), a * k), (at([0.0, -20.0, 0.0]), b * k), (at([0.0, 40.0, 0.0]), (b + 6.0) * k)], SHIRT, line);
            // A pocket on the chest, to see it turn.
            let v = (28.0 + yaw).to_radians();
            if v.cos() > 0.15 {
                let p = [cx + v.sin() * a * 0.92 * k, top - 82.0 * k];
                oval(r, p, [15.0 * k * v.cos(), 17.0 * k], [238, 206, 96], line * 0.7);
            }
        });
        for (n, m) in [("Left", -1.0f32), ("Right", 1.0)] {
            let j = |x: f32, y: f32, z: f32| at([x * m, y, z]);
            let (a, b, c) = (j(88.0, -112.0, 0.0), j(112.0, -8.0, -6.0), j(124.0, 88.0, 6.0));
            if split {
                put(&format!("{n} Upper Arm"), &|r| tube(r, &[(a, 30.0 * k), (b, 27.0 * k)], SHIRT, line));
            }
            put(&if split { format!("{n} Forearm") } else { format!("{n} Arm") }, &|r| {
                if split {
                    tube(r, &[(b, 23.0 * k), (c, 21.0 * k)], SHIRT, line);
                } else {
                    tube(r, &[(a, 30.0 * k), (b, 25.0 * k), (c, 21.0 * k)], SHIRT, line);
                }
                // A patch on the front of the forearm and one on its outside.
                for (t, turn, color) in [(0.62f32, 0.0f32, [238, 206, 96]), (0.62, 90.0 * m, [214, 226, 236])] {
                    let v = (turn + yaw).to_radians();
                    if v.cos() > 0.2 {
                        let q = [b[0] + (c[0] - b[0]) * t + v.sin() * 19.0 * k, b[1] + (c[1] - b[1]) * t];
                        oval(r, q, [10.0 * k * v.cos(), 15.0 * k], color, line * 0.6);
                    }
                }
            });
            put(&format!("{n} Hand"), &|r| {
                let (a, b) = (j(125.0, 98.0, 7.0), j(130.0, 132.0, 10.0));
                tube(r, &[(a, 19.0 * k), (b, 24.0 * k)], SKIN, line);
                let t = j(118.0 - 6.0 * cs.abs(), 116.0, 34.0);
                tube(r, &[(b, 9.0 * k), (t, 9.0 * k)], SKIN, 0.0);
                tube(r, &[([t[0], t[1] - 2.0 * k], 10.0 * k), ([t[0], t[1] + 12.0 * k], 10.0 * k)], SKIN, line * 0.9);
                tube(r, &[(b, 13.0 * k), ([(t[0] + b[0]) / 2.0, t[1] + 5.0 * k], 6.0 * k)], SKIN, 0.0);
            });
            put(&format!("{n} Leg"), &|r| {
                let (a, b, c) = (j(36.0, 62.0, 0.0), j(42.0, 220.0, 8.0), j(44.0, 366.0, -4.0));
                tube(r, &[(a, 40.0 * k), (b, 31.0 * k), (c, 25.0 * k)], PANTS, line);
            });
            put(&format!("{n} Foot"), &|r| {
                let (a, b) = (j(44.0, 384.0, -10.0), j(50.0, 398.0, 48.0));
                let mut p = [(a, 24.0 * k), (b, 20.0 * k)];
                if deep([0.0, 0.0, 1.0]) > 0.0 {
                    p[1].1 += 4.0 * k * cs.abs();
                }
                tube(r, &p, SHOE, line);
            });
        }
        out.push(page);
    }
    for (f, page) in d.frames.iter_mut().zip(out) {
        for (l, r) in page {
            f.set_cel(l, r);
        }
    }
    s
}
