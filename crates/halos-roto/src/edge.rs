//! From the model's coarse answer to the true edge: the picture itself says where the
//! subject ends, how softly, and the lines around it are drawn from that.

use crate::track::SIDE;

/// A picture in the size outlines are made in: RGB.
#[derive(Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// As the model wants it.
    pub fn square(&self) -> Vec<u8> {
        self.sized(SIDE, SIDE).rgb
    }

    /// In another size. Every pixel counts when it shrinks.
    pub fn sized(&self, w: usize, h: usize) -> Picture {
        if (w, h) == (self.w, self.h) {
            return self.clone();
        }
        let mut out = vec![0u8; w * h * 3];
        let spans = |n: usize, to: usize| -> Vec<(usize, usize)> { (0..to).map(|i| (i * n / to, ((i + 1) * n).div_ceil(to).max(i * n / to + 1).min(n))).collect() };
        let (xs, ys) = (spans(self.w, w), spans(self.h, h));
        for (y, (y0, y1)) in ys.iter().enumerate() {
            for (x, (x0, x1)) in xs.iter().enumerate() {
                let mut s = [0u32; 3];
                for v in *y0..*y1 {
                    for p in self.rgb[(v * self.w + x0) * 3..(v * self.w + x1) * 3].chunks_exact(3) {
                        for c in 0..3 {
                            s[c] += p[c] as u32;
                        }
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                for c in 0..3 {
                    out[(y * w + x) * 3 + c] = ((s[c] + n / 2) / n) as u8;
                }
            }
        }
        Picture { w, h, rgb: out }
    }
}

/// How much of every pixel belongs to the subject, in a part of the picture.
pub struct Cover {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    a: Vec<f32>,
}

/// Mean over a square of `2 r + 1` pixels around every pixel.
fn blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut mid = vec![0.0f32; v.len()];
    for (row, out) in v.chunks_exact(w).zip(mid.chunks_exact_mut(w)) {
        let mut s: f32 = row[..r.min(w)].iter().sum();
        for x in 0..w {
            if x + r < w {
                s += row[x + r];
            }
            if x > r {
                s -= row[x - r - 1];
            }
            out[x] = s / ((x + r).min(w - 1) + 1 - x.saturating_sub(r)) as f32;
        }
    }
    let mut out = vec![0.0f32; v.len()];
    let mut s = vec![0.0f32; w];
    for row in mid.chunks_exact(w).take(r.min(h)) {
        s.iter_mut().zip(row).for_each(|(s, v)| *s += v);
    }
    for y in 0..h {
        if y + r < h {
            s.iter_mut().zip(&mid[(y + r) * w..][..w]).for_each(|(s, v)| *s += v);
        }
        if y > r {
            s.iter_mut().zip(&mid[(y - r - 1) * w..][..w]).for_each(|(s, v)| *s -= v);
        }
        let n = ((y + r).min(h - 1) + 1 - y.saturating_sub(r)) as f32;
        out[y * w..][..w].iter_mut().zip(&s).for_each(|(o, s)| *o = s / n);
    }
    out
}

/// Moves the model's edge to the one in the picture (a guided filter, by color): within a
/// few pixels, what looks like the subject is the subject.
pub fn refine(pic: &Picture, mask: &[f32]) -> Option<Cover> {
    let (pw, ph) = (pic.w, pic.h);
    let mut b = [SIDE, SIDE, 0, 0];
    for (i, _) in mask.iter().enumerate().filter(|(_, v)| **v > 0.0) {
        let (x, y) = (i % SIDE, i / SIDE);
        b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
    }
    if b[2] <= b[0] {
        return None;
    }
    // The model's own grid is 128 cells wide: its edge is off by about one of them.
    let r = (pw.max(ph) as f32 / 128.0 * 1.1).round().max(2.0) as usize;
    let (x0, y0) = ((b[0] * pw / SIDE).saturating_sub(3 * r), (b[1] * ph / SIDE).saturating_sub(3 * r));
    let (x1, y1) = ((b[2] * pw / SIDE + 3 * r).min(pw), (b[3] * ph / SIDE + 3 * r).min(ph));
    let (w, h) = (x1 - x0, y1 - y0);
    let n = w * h;
    let mut p: Vec<f32> = (0..n)
        .map(|i| {
            let at = |v: usize, n: usize| ((v as f32 + 0.5) * SIDE as f32 / n as f32 - 0.5).clamp(0.0, SIDE as f32 - 1.001);
            let (x, y) = (at(x0 + i % w, pw), at(y0 + i / w, ph));
            let (xi, yi, fx, fy) = (x as usize, y as usize, x.fract(), y.fract());
            let m = |x: usize, y: usize| mask[y * SIDE + x];
            let v = (m(xi, yi) * (1.0 - fx) + m(xi + 1, yi) * fx) * (1.0 - fy) + (m(xi, yi + 1) * (1.0 - fx) + m(xi + 1, yi + 1) * fx) * fy;
            1.0 / (1.0 + (-v * 1.5).exp())
        })
        .collect();
    let px = |c: usize| -> Vec<f32> { (0..n).map(|i| pic.rgb[((y0 + i / w) * pw + x0 + i % w) * 3 + c] as f32 / 255.0).collect() };
    let g = [px(0), px(1), px(2)];
    let mean = |v: &[f32]| blur(v, w, h, r);
    let times = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).collect::<Vec<f32>>();
    let mg = g.each_ref().map(|c| mean(c));
    let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)].map(|(a, b)| mean(&times(&g[a], &g[b])));
    // Each round moves the edge most of the way; the second one starts from a clear answer.
    for round in 0..2 {
        let (mp, cov) = (mean(&p), g.each_ref().map(|c| mean(&times(c, &p))));
        let mut line = [vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]];
        // Colors closer than this are taken for the same.
        const ALIKE: f32 = 6e-4;
        for i in 0..n {
            // Nothing to find out where everything around is one or the other.
            if mp[i] < 0.002 || mp[i] > 0.998 {
                line[3][i] = mp[i];
                continue;
            }
            let m = [mg[0][i], mg[1][i], mg[2][i]];
            let s = |k: usize, a: usize, b: usize| pairs[k][i] - m[a] * m[b];
            let (a, b, c, d, e, f) = (s(0, 0, 0) + ALIKE, s(1, 0, 1), s(2, 0, 2), s(3, 1, 1) + ALIKE, s(4, 1, 2), s(5, 2, 2) + ALIKE);
            let v = [0, 1, 2].map(|k| cov[k][i] - m[k] * mp[i]);
            let (ca, cb, cc) = (d * f - e * e, c * e - b * f, b * e - c * d);
            let det = a * ca + b * cb + c * cc;
            let k = [
                (ca * v[0] + cb * v[1] + cc * v[2]) / det,
                (cb * v[0] + (a * f - c * c) * v[1] + (b * c - a * e) * v[2]) / det,
                (cc * v[0] + (b * c - a * e) * v[1] + (a * d - b * b) * v[2]) / det,
            ];
            for c in 0..3 {
                line[c][i] = k[c];
            }
            line[3][i] = mp[i] - k[0] * m[0] - k[1] * m[1] - k[2] * m[2];
        }
        let l = line.each_ref().map(|v| mean(v));
        p = (0..n).map(|i| l[0][i] * g[0][i] + l[1][i] * g[1][i] + l[2][i] * g[2][i] + l[3][i]).map(|v| if round == 0 { (v - 0.5) * 3.0 + 0.5 } else { v }.clamp(0.0, 1.0)).collect();
    }
    Some(Cover { x: x0, y: y0, w, h, a: p })
}

impl Cover {
    fn at(&self, x: isize, y: isize) -> f32 {
        if x < 0 || y < 0 || x >= self.w as isize || y >= self.h as isize { 0.0 } else { self.a[y as usize * self.w + x as usize] }
    }

    /// The closed lines around the subject and around holes in it, in pixels of the
    /// picture (`pw` x `ph`). Where the picture ends the line goes a little beyond it.
    pub fn lines(&self, pw: usize, ph: usize) -> Vec<Vec<[f32; 2]>> {
        use std::collections::HashMap;
        // Marching squares: each cell between four pixels has the line enter and leave
        // through its sides; every side is named by the pixel it starts at and its direction.
        type Side = (isize, isize, bool);
        let (w, h) = (self.w as isize, self.h as isize);
        let mut next: HashMap<Side, Side> = HashMap::new();
        for y in -1..h {
            for x in -1..w {
                let c = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)].map(|(x, y)| self.at(x, y) > 0.5);
                if c[0] == c[1] && c[1] == c[2] && c[2] == c[3] {
                    continue;
                }
                let side: [Side; 4] = [(x, y, false), (x + 1, y, true), (x, y + 1, false), (x, y, true)];
                // Around the cell: a line comes in where it gets inside, and goes out where it
                // gets outside again.
                for i in 0..4 {
                    if !c[i] && c[(i + 1) % 4] {
                        let j = (1..4).map(|k| (i + k) % 4).find(|j| c[*j] && !c[(*j + 1) % 4]).expect("one ends where one begins");
                        next.insert(side[j], side[i]);
                    }
                }
            }
        }
        let least = (pw * ph) as f32 * 2e-4;
        let mut all: Vec<(f32, Vec<[f32; 2]>)> = Vec::new();
        while let Some(first) = next.keys().next().copied() {
            let mut line = Vec::new();
            let mut s = first;
            while let Some(n) = next.remove(&s) {
                let (x, y, down) = s;
                let (a, b) = (self.at(x, y), if down { self.at(x, y + 1) } else { self.at(x + 1, y) });
                let u = ((0.5 - a) / (b - a)).clamp(0.0, 1.0);
                let (u, v) = if down { (0.0, u) } else { (u, 0.0) };
                line.push([self.x as f32 + x as f32 + u + 0.5, self.y as f32 + y as f32 + v + 0.5]);
                s = n;
            }
            let m = line.len();
            let area = (0..m).map(|i| line[i][0] * line[(i + 1) % m][1] - line[(i + 1) % m][0] * line[i][1]).sum::<f32>().abs() / 2.0;
            if area > least {
                all.push((area, line));
            }
        }
        // The steps from pixel to pixel aren't part of the shape.
        for (_, l) in &mut all {
            let n = l.len();
            for _ in 0..8 {
                let was = l.clone();
                for i in 0..n {
                    let (a, b) = (was[(i + n - 1) % n], was[(i + 1) % n]);
                    l[i] = [0, 1].map(|k| (a[k] + 2.0 * was[i][k] + b[k]) / 4.0);
                }
            }
        }
        let most = all.iter().map(|a| a.0).fold(0.0, f32::max);
        all.retain(|a| a.0 > most * 0.01);
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let out = pw.max(ph) as f32 * 0.01;
        let beyond = |v: f32, n: f32| if v < 1.0 { -out } else if v > n - 1.0 { n + out } else { v };
        all.into_iter().map(|(_, l)| l.into_iter().map(|p| [beyond(p[0], pw as f32), beyond(p[1], ph as f32)]).collect()).collect()
    }

    /// How many pixels the edge takes to fade at `p`: 0 for a crisp one.
    pub fn soft(&self, p: [f32; 2]) -> f32 {
        let (x, y) = ((p[0] - 0.5).round() as isize - self.x as isize, (p[1] - 0.5).round() as isize - self.y as isize);
        if x < 2 || y < 2 || x > self.w as isize - 3 || y > self.h as isize - 3 {
            return 0.0;
        }
        // The steepest place close by.
        let steep = (-1..=1)
            .flat_map(|v| (-1..=1).map(move |u| (x + u, y + v)))
            .map(|(x, y)| (self.at(x + 1, y) - self.at(x - 1, y)).hypot(self.at(x, y + 1) - self.at(x, y - 1)) / 2.0)
            .fold(0.0, f32::max);
        // An edge over two pixels is as crisp as pictures get.
        (1.0 / steep.max(0.02) - 2.5).clamp(0.0, 12.0)
    }
}

/// What is inside closed lines (fractions of the picture), for the model: above 0 inside.
pub fn fill(rings: &[Vec<[f32; 2]>]) -> Vec<f32> {
    let n = SIDE as f32;
    let mut out = vec![-10.0; SIDE * SIDE];
    let mut xs = Vec::new();
    for (y, row) in out.chunks_exact_mut(SIDE).enumerate() {
        let yc = (y as f32 + 0.5) / n;
        xs.clear();
        for r in rings {
            for i in 0..r.len() {
                let (a, b) = (r[i], r[(i + 1) % r.len()]);
                if (a[1] <= yc) != (b[1] <= yc) {
                    xs.push((a[0] + (yc - a[1]) * (b[0] - a[0]) / (b[1] - a[1])) * n);
                }
            }
        }
        xs.sort_by(f32::total_cmp);
        for c in xs.chunks_exact(2) {
            let (a, b) = ((c[0] - 0.5).ceil().max(0.0) as usize, (c[1] - 0.5).ceil().clamp(0.0, n) as usize);
            if a < b {
                row[a..b].fill(10.0);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edge_goes_where_the_picture_has_it() {
        // A bright disk; the model says it is 6 pixels bigger.
        let (w, h) = (640usize, 360usize);
        let d = |x: f32, y: f32| (x - 320.0).hypot(y - 180.0);
        let pic = Picture { w, h, rgb: (0..w * h).flat_map(|i| if d((i % w) as f32 + 0.5, (i / w) as f32 + 0.5) < 100.0 { [200, 190, 180] } else { [60, 80, 70] }).collect() };
        let mask: Vec<f32> = (0..SIDE * SIDE).map(|i| (104.0 - d(((i % SIDE) as f32 + 0.5) * w as f32 / 512.0, ((i / SIDE) as f32 + 0.5) * h as f32 / 512.0)) * 0.5).collect();
        let c = refine(&pic, &mask).unwrap();
        let lines = c.lines(w, h);
        assert_eq!(lines.len(), 1);
        let off = lines[0].iter().map(|p| (d(p[0], p[1]) - 100.0).abs()).fold(0.0, f32::max);
        assert!(off < 1.6, "{off}");
        assert!(c.soft(lines[0][0]) < 2.0, "{}", c.soft(lines[0][0]));
        assert!(refine(&pic, &vec![-1.0; SIDE * SIDE]).is_none());
    }

    #[test]
    fn what_is_drawn_is_what_is_filled() {
        let m = fill(&[vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]], vec![[0.4, 0.4], [0.6, 0.4], [0.6, 0.6], [0.4, 0.6]]]);
        let at = |x: f32, y: f32| m[(y * 512.0) as usize * SIDE + (x * 512.0) as usize] > 0.0;
        assert!(at(0.3, 0.3) && !at(0.5, 0.5) && !at(0.1, 0.5) && at(0.7, 0.5));
    }
}
