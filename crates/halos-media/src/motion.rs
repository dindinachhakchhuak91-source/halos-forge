//! Camera motion analysis for stabilization.
//!
//! Frames are decoded small and grey; the shift between each pair of frames is found by
//! block matching at a grid of points and taking the median. The accumulated shifts form
//! the camera path.

use std::io::Read;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::ffmpeg;

const W: usize = 320;
const H: usize = 180;
const BLOCK: usize = 24;
const SEARCH: i32 = 14;

fn sad(a: &[u8], b: &[u8], x: usize, y: usize, dx: i32, dy: i32) -> u32 {
    let mut s = 0u32;
    for j in 0..BLOCK {
        let ra = (y + j) * W + x;
        let rb = ((y + j) as i32 + dy) as usize * W + (x as i32 + dx) as usize;
        for i in 0..BLOCK {
            s += (a[ra + i] as i32 - b[rb + i] as i32).unsigned_abs();
        }
    }
    s
}

/// Shift (dx, dy) in pixels that moves `prev` onto `cur`.
fn frame_shift(prev: &[u8], cur: &[u8]) -> (f32, f32) {
    let mut dxs = Vec::new();
    let mut dys = Vec::new();
    let m = SEARCH as usize + 2;
    let (cols, rows) = (6, 4);
    for gy in 0..rows {
        for gx in 0..cols {
            let x = m + gx * (W - 2 * m - BLOCK) / (cols - 1);
            let y = m + gy * (H - 2 * m - BLOCK) / (rows - 1);
            // Skip flat blocks: nothing to match.
            let mean = (0..BLOCK).flat_map(|j| (0..BLOCK).map(move |i| (i, j))).map(|(i, j)| prev[(y + j) * W + x + i] as u32).sum::<u32>() / (BLOCK * BLOCK) as u32;
            let var = (0..BLOCK).flat_map(|j| (0..BLOCK).map(move |i| (i, j))).map(|(i, j)| (prev[(y + j) * W + x + i] as i32 - mean as i32).unsigned_abs()).sum::<u32>();
            if var < (BLOCK * BLOCK * 4) as u32 {
                continue;
            }
            let mut best = (u32::MAX, 0, 0);
            for dy in -SEARCH..=SEARCH {
                for dx in -SEARCH..=SEARCH {
                    let s = sad(prev, cur, x, y, dx, dy);
                    if s < best.0 {
                        best = (s, dx, dy);
                    }
                }
            }
            dxs.push(best.1 as f32);
            dys.push(best.2 as f32);
        }
    }
    if dxs.is_empty() {
        return (0.0, 0.0);
    }
    let med = |v: &mut Vec<f32>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    (med(&mut dxs), med(&mut dys))
}

/// Measures the camera path over `count` frames starting at `from` (frames at `rate`).
/// Returns, per frame, the accumulated shift in fractions of the picture size.
/// `progress` gets 0..1; analysis stops early (returning `None`) if `cancel` is set.
pub fn analyze(path: &str, rate: (i64, i64), from: i64, count: usize, progress: &dyn Fn(f32), cancel: &AtomicBool) -> Option<Vec<[f32; 2]>> {
    let t = from as f64 * rate.1 as f64 / rate.0 as f64;
    let vf = format!("fps={}/{},scale={W}:{H},format=gray", rate.0, rate.1);
    let mut child = ffmpeg::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-ss", &format!("{t:.6}"), "-i", &crate::packed::ffmpeg_input(path), "-an", "-vf", &vf, "-frames:v", &count.to_string(), "-f", "rawvideo", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let mut prev = vec![0u8; W * H];
    if out.read_exact(&mut prev).is_err() {
        return None;
    }
    let mut path_v = vec![[0.0f32, 0.0]];
    let mut acc = (0.0f32, 0.0f32);
    let mut cur = vec![0u8; W * H];
    while path_v.len() < count {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            return None;
        }
        if out.read_exact(&mut cur).is_err() {
            break;
        }
        let (dx, dy) = frame_shift(&prev, &cur);
        acc.0 += dx;
        acc.1 += dy;
        path_v.push([acc.0 / W as f32, acc.1 / H as f32]);
        std::mem::swap(&mut prev, &mut cur);
        progress(path_v.len() as f32 / count as f32);
    }
    let _ = child.wait();
    // Hold the last position if the video ended early.
    while path_v.len() < count {
        path_v.push(*path_v.last().unwrap());
    }
    Some(path_v)
}

/// Correction to apply at frame `i`: the smoothed path minus the raw path.
pub fn correction(path: &[[f32; 2]], i: usize, smoothness: f32) -> [f32; 2] {
    if path.is_empty() {
        return [0.0, 0.0];
    }
    let i = i.min(path.len() - 1);
    let radius = (smoothness.clamp(1.0, 100.0) * 0.6) as isize;
    let mut s = [0.0f32; 2];
    let mut wsum = 0.0;
    for k in -radius..=radius {
        let j = (i as isize + k).clamp(0, path.len() as isize - 1) as usize;
        // Gaussian-ish weights keep the smoothed path from lagging.
        let w = (-(k as f32 / (radius as f32 * 0.5 + 0.5)).powi(2)).exp();
        s[0] += path[j][0] * w;
        s[1] += path[j][1] * w;
        wsum += w;
    }
    [s[0] / wsum - path[i][0], s[1] / wsum - path[i][1]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_known_shift() {
        // Textured frame, then the same frame moved right by 3 and down by 2.
        let mut a = vec![0u8; W * H];
        let mut seed = 12345u32;
        for p in a.iter_mut() {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            *p = (seed >> 16) as u8;
        }
        let mut b = vec![0u8; W * H];
        for y in 0..H {
            for x in 0..W {
                let (sx, sy) = (x as i32 - 3, y as i32 - 2);
                if sx >= 0 && sy >= 0 {
                    b[y * W + x] = a[sy as usize * W + sx as usize];
                }
            }
        }
        assert_eq!(frame_shift(&a, &b), (3.0, 2.0));
    }

    #[test]
    fn correction_of_a_straight_path_is_small() {
        let path: Vec<[f32; 2]> = (0..60).map(|i| [i as f32 * 0.01, 0.0]).collect();
        let c = correction(&path, 30, 30.0);
        assert!(c[0].abs() < 1e-4);
    }
}
