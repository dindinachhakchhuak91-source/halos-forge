//! QuickShape: a rough line, circle or box drawn by hand and held at the end becomes a
//! clean one.

use crate::paint::Point;

/// A clean shape found in a rough stroke.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Line([f32; 2], [f32; 2]),
    /// Center, radii, and turn (radians).
    Ellipse { c: [f32; 2], r: [f32; 2], turn: f32 },
    /// Straight sides; closed or not.
    Poly { pts: Vec<[f32; 2]>, closed: bool },
}

impl Shape {
    pub fn label(&self) -> &'static str {
        match self {
            Shape::Line(..) => "Line",
            Shape::Ellipse { r, .. } if (r[0] - r[1]).abs() < 0.5 => "Circle",
            Shape::Ellipse { .. } => "Ellipse",
            Shape::Poly { pts, closed: true } => match pts.len() {
                3 => "Triangle",
                4 if is_rect(pts) => "Rectangle",
                4 => "Quad",
                _ => "Polygon",
            },
            Shape::Poly { .. } => "Polyline",
        }
    }

    /// Made regular: a circle, a square, a line at a multiple of 15°.
    pub fn perfect(&self) -> Shape {
        match self {
            Shape::Line(a, b) => {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let step = 15f32.to_radians();
                let t = (dy.atan2(dx) / step).round() * step;
                let l = dx.hypot(dy);
                Shape::Line(*a, [a[0] + l * t.cos(), a[1] + l * t.sin()])
            }
            Shape::Ellipse { c, r, .. } => {
                let m = (r[0] + r[1]) / 2.0;
                Shape::Ellipse { c: *c, r: [m, m], turn: 0.0 }
            }
            Shape::Poly { pts, closed: true } => {
                let n = pts.len() as f32;
                let c = center(pts);
                let r = pts.iter().map(|p| (p[0] - c[0]).hypot(p[1] - c[1])).sum::<f32>() / n;
                // Squares sit level; other shapes keep their first corner's direction.
                let first = (pts[0][1] - c[1]).atan2(pts[0][0] - c[0]);
                let base = if pts.len() == 4 { std::f32::consts::FRAC_PI_4 * ((first / std::f32::consts::FRAC_PI_4).round()) } else { first };
                let way = if area(pts) >= 0.0 { 1.0 } else { -1.0 };
                let pts = (0..pts.len())
                    .map(|i| {
                        let a = base + way * i as f32 / n * std::f32::consts::TAU;
                        [c[0] + r * a.cos(), c[1] + r * a.sin()]
                    })
                    .collect();
                Shape::Poly { pts, closed: true }
            }
            open => open.clone(),
        }
    }

    /// Grown and turned around `pivot` so that what was at `from` comes to `to` (dragging
    /// a held shape). A line's end follows the pen.
    pub fn dragged(&self, from: [f32; 2], to: [f32; 2]) -> Shape {
        if let Shape::Line(a, _) = self {
            return Shape::Line(*a, to);
        }
        let c = match self {
            Shape::Ellipse { c, .. } => *c,
            Shape::Poly { pts, .. } => center(pts),
            Shape::Line(..) => unreachable!(),
        };
        let (a, b) = ([from[0] - c[0], from[1] - c[1]], [to[0] - c[0], to[1] - c[1]]);
        let (la, lb) = (a[0].hypot(a[1]), b[0].hypot(b[1]));
        if la < 1.0 || lb < 1.0 {
            return self.clone();
        }
        let (k, t) = (lb / la, b[1].atan2(b[0]) - a[1].atan2(a[0]));
        match self {
            Shape::Ellipse { c, r, turn } => Shape::Ellipse { c: *c, r: [r[0] * k, r[1] * k], turn: turn + t },
            Shape::Poly { pts, closed } => {
                let (s, co) = t.sin_cos();
                let f = |p: &[f32; 2]| {
                    let (x, y) = ((p[0] - c[0]) * k, (p[1] - c[1]) * k);
                    [c[0] + x * co - y * s, c[1] + x * s + y * co]
                };
                Shape::Poly { pts: pts.iter().map(f).collect(), closed: *closed }
            }
            Shape::Line(..) => unreachable!(),
        }
    }

    /// Its outline as a pen stroke of even pressure.
    pub fn stroke(&self, pressure: f32) -> Vec<Point> {
        let p = |q: [f32; 2]| Point { x: q[0], y: q[1], pressure };
        match self {
            Shape::Line(a, b) => vec![p(*a), p(*b)],
            Shape::Ellipse { c, r, turn } => {
                let n = ((r[0].max(r[1])).sqrt() * 10.0).clamp(24.0, 720.0) as usize;
                let (s, co) = turn.sin_cos();
                (0..=n)
                    .map(|i| {
                        let a = i as f32 / n as f32 * std::f32::consts::TAU;
                        let (x, y) = (r[0] * a.cos(), r[1] * a.sin());
                        p([c[0] + x * co - y * s, c[1] + x * s + y * co])
                    })
                    .collect()
            }
            Shape::Poly { pts, closed } => {
                let mut v: Vec<Point> = pts.iter().map(|q| p(*q)).collect();
                if *closed {
                    v.push(v[0]);
                }
                v
            }
        }
    }
}

fn center(pts: &[[f32; 2]]) -> [f32; 2] {
    let n = pts.len().max(1) as f32;
    [pts.iter().map(|p| p[0]).sum::<f32>() / n, pts.iter().map(|p| p[1]).sum::<f32>() / n]
}

fn area(p: &[[f32; 2]]) -> f32 {
    (0..p.len()).map(|i| (p[i], p[(i + 1) % p.len()])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f32>() / 2.0
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn off_line(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let l = dist(a, b);
    if l < 1e-3 {
        return dist(p, a);
    }
    ((b[0] - a[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (b[1] - a[1])).abs() / l
}

/// The corner angle at `b`, degrees (180 = straight on).
fn angle(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    let (u, v) = ([a[0] - b[0], a[1] - b[1]], [c[0] - b[0], c[1] - b[1]]);
    let l = (u[0].hypot(u[1]) * v[0].hypot(v[1])).max(1e-6);
    ((u[0] * v[0] + u[1] * v[1]) / l).clamp(-1.0, 1.0).acos().to_degrees()
}

fn is_rect(p: &[[f32; 2]]) -> bool {
    p.len() == 4 && (0..4).all(|i| (angle(p[(i + 3) % 4], p[i], p[(i + 1) % 4]) - 90.0).abs() < 0.5)
}

/// Evenly spaced points along the line.
fn resample(pts: &[[f32; 2]], n: usize) -> Vec<[f32; 2]> {
    let total: f32 = pts.windows(2).map(|w| dist(w[0], w[1])).sum();
    let step = total / (n - 1) as f32;
    let mut out = vec![pts[0]];
    let mut need = step;
    for w in pts.windows(2) {
        let l = dist(w[0], w[1]);
        let mut at = need;
        while at <= l && out.len() < n {
            let t = at / l;
            out.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
            at += step;
        }
        need = at - l;
    }
    while out.len() < n {
        out.push(*pts.last().expect("has points"));
    }
    out
}

/// The corners of a line: points kept when the rest stays within `eps` of straight sides.
fn corners(p: &[[f32; 2]], eps: f32) -> Vec<[f32; 2]> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let (a, b) = (p[0], p[p.len() - 1]);
    let (i, d) = p.iter().enumerate().map(|(i, q)| (i, off_line(*q, a, b))).fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    if d <= eps {
        return vec![a, b];
    }
    let mut l = corners(&p[..=i], eps);
    l.pop();
    l.extend(corners(&p[i..], eps));
    l
}

/// The clean shape a rough stroke is, if it looks like one.
pub fn recognize(stroke: &[Point]) -> Option<Shape> {
    let raw: Vec<[f32; 2]> = stroke.iter().map(|p| [p.x, p.y]).collect();
    if raw.len() < 2 {
        return None;
    }
    let total: f32 = raw.windows(2).map(|w| dist(w[0], w[1])).sum();
    if total < 12.0 {
        return None;
    }
    let p = resample(&raw, 96);
    let (a, b) = (p[0], p[95]);
    let gap = dist(a, b);
    if p.iter().map(|q| off_line(*q, a, b)).fold(0.0, f32::max) < gap * 0.09 && total < gap * 1.25 {
        return Some(Shape::Line(a, b));
    }
    let bounds = p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |m, q| [m[0].min(q[0]), m[1].min(q[1]), m[2].max(q[0]), m[3].max(q[1])]);
    let diag = (bounds[2] - bounds[0]).hypot(bounds[3] - bounds[1]);
    if gap > total * 0.2 {
        let c = corners(&p, diag * 0.06);
        return (c.len() <= 8).then_some(Shape::Poly { pts: c, closed: false });
    }

    // Closed: an ellipse by its spread, against a polygon by its corners.
    let c = center(&p);
    let (mut xx, mut yy, mut xy) = (0.0, 0.0, 0.0);
    for q in &p {
        let (x, y) = (q[0] - c[0], q[1] - c[1]);
        xx += x * x / 96.0;
        yy += y * y / 96.0;
        xy += x * y / 96.0;
    }
    let mut turn = 0.5 * (2.0 * xy).atan2(xx - yy);
    let (s, co) = turn.sin_cos();
    let along: Vec<[f32; 2]> = p.iter().map(|q| [(q[0] - c[0]) * co + (q[1] - c[1]) * s, -(q[0] - c[0]) * s + (q[1] - c[1]) * co]).collect();
    let mut r = [0, 1].map(|k| (along.iter().map(|q| q[k]).fold(f32::MIN, f32::max) - along.iter().map(|q| q[k]).fold(f32::MAX, f32::min)) / 2.0);
    let miss = along.iter().map(|q| ((q[0] / r[0].max(1.0)).hypot(q[1] / r[1].max(1.0)) - 1.0).abs()).sum::<f32>() / 96.0;

    // Corners, starting from the point farthest out so the start isn't taken for one.
    let far = (0..96).max_by(|i, j| dist(p[*i], c).total_cmp(&dist(p[*j], c))).expect("points");
    let mut ring: Vec<[f32; 2]> = p[far..].iter().chain(&p[..far]).copied().collect();
    ring.push(ring[0]);
    let mut k = corners(&ring, diag * 0.055);
    k.pop();
    // Corners that are nearly straight, or right next to another, aren't corners.
    loop {
        let n = k.len();
        let Some(i) = (0..n).find(|&i| n > 3 && (angle(k[(i + n - 1) % n], k[i], k[(i + 1) % n]) > 152.0 || dist(k[i], k[(i + 1) % n]) < diag * 0.1)) else { break };
        k.remove(i);
    }
    let sides = |q: [f32; 2]| (0..k.len()).map(|i| to_segment(q, k[i], k[(i + 1) % k.len()])).fold(f32::MAX, f32::min);
    let poly_miss = p.iter().map(|q| sides(*q)).sum::<f32>() / 96.0 / (diag / 2.0);
    if (3..=6).contains(&k.len()) && poly_miss < miss && poly_miss < 0.06 {
        if k.len() == 4 && (0..4).all(|i| (angle(k[(i + 3) % 4], k[i], k[(i + 1) % 4]) - 90.0).abs() < 16.0) {
            return Some(Shape::Poly { pts: rectangle(&k), closed: true });
        }
        return Some(Shape::Poly { pts: k, closed: true });
    }
    if miss > 0.2 {
        return None;
    }
    // Nearly round: a circle. Nearly level: level.
    if (r[0] - r[1]).abs() < 0.08 * r[0].max(r[1]) {
        r = [(r[0] + r[1]) / 2.0; 2];
        turn = 0.0;
    } else {
        turn = level(turn);
    }
    // The middle of the box it fills, not of the points (which bunch up).
    let mid = [bounds[0] + bounds[2], bounds[1] + bounds[3]].map(|v| v / 2.0);
    Some(Shape::Ellipse { c: mid, r, turn })
}

/// Snaps an angle to level or upright when it's within 7° of it.
fn level(a: f32) -> f32 {
    let q = std::f32::consts::FRAC_PI_2;
    let n = (a / q).round() * q;
    if (a - n).abs() < 7f32.to_radians() { n } else { a }
}

fn to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

/// Four corners that are nearly square, made square.
fn rectangle(k: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let c = center(k);
    let e = [k[1][0] - k[0][0] + k[2][0] - k[3][0], k[1][1] - k[0][1] + k[2][1] - k[3][1]];
    let t = level(e[1].atan2(e[0]));
    let (s, co) = t.sin_cos();
    let local: Vec<[f32; 2]> = k.iter().map(|p| [(p[0] - c[0]) * co + (p[1] - c[1]) * s, -(p[0] - c[0]) * s + (p[1] - c[1]) * co]).collect();
    let (hw, hh) = (local.iter().map(|p| p[0].abs()).sum::<f32>() / 4.0, local.iter().map(|p| p[1].abs()).sum::<f32>() / 4.0);
    local.iter().map(|p| [hw * p[0].signum(), hh * p[1].signum()]).map(|p| [c[0] + p[0] * co - p[1] * s, c[1] + p[0] * s + p[1] * co]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wobbly(pts: &[[f32; 2]]) -> Vec<Point> {
        let mut out = Vec::new();
        for (j, w) in pts.windows(2).enumerate() {
            for i in 0..20 {
                let t = i as f32 / 20.0;
                let n = ((j * 20 + i) as f32 * 0.9).sin() * 2.0;
                out.push(Point { x: w[0][0] + (w[1][0] - w[0][0]) * t + n, y: w[0][1] + (w[1][1] - w[0][1]) * t - n, pressure: 1.0 });
            }
        }
        out
    }

    #[test]
    fn rough_strokes_become_the_shape_they_look_like() {
        let Some(Shape::Line(a, b)) = recognize(&wobbly(&[[10.0, 10.0], [200.0, 60.0]])) else { panic!("line") };
        assert!(dist(a, [10.0, 10.0]) < 5.0 && dist(b, [200.0, 60.0]) < 15.0);

        let round: Vec<[f32; 2]> = (0..=30).map(|i| i as f32 / 30.0 * 6.2).map(|a| [300.0 + 100.0 * a.cos(), 300.0 + 97.0 * a.sin()]).collect();
        let s = recognize(&wobbly(&round)).expect("circle");
        assert_eq!(s.label(), "Circle", "{s:?}");
        let flat: Vec<[f32; 2]> = (0..=30).map(|i| i as f32 / 30.0 * 6.2).map(|a| [300.0 + 160.0 * a.cos(), 300.0 + 70.0 * a.sin()]).collect();
        let Some(Shape::Ellipse { c, r, turn }) = recognize(&wobbly(&flat)) else { panic!("ellipse") };
        assert!(dist(c, [300.0, 300.0]) < 5.0 && (r[0] - 160.0).abs() < 8.0 && (r[1] - 70.0).abs() < 8.0 && turn.abs() < 0.01, "{c:?} {r:?} {turn}");

        let s = recognize(&wobbly(&[[100.0, 100.0], [300.0, 106.0], [296.0, 220.0], [102.0, 214.0], [103.0, 106.0]])).unwrap();
        assert_eq!(s.label(), "Rectangle", "{s:?}");
        assert_eq!(recognize(&wobbly(&[[100.0, 300.0], [200.0, 100.0], [300.0, 290.0], [106.0, 300.0]])).unwrap().label(), "Triangle");
        assert_eq!(recognize(&wobbly(&[[100.0, 300.0], [200.0, 100.0], [300.0, 290.0]])).unwrap().label(), "Polyline");
        assert_eq!(recognize(&[Point { x: 1.0, y: 1.0, pressure: 1.0 }]), None);
    }

    #[test]
    fn held_shapes_follow_the_pen_and_turn_regular() {
        let l = Shape::Line([0.0, 0.0], [100.0, 8.0]);
        assert_eq!(l.dragged([100.0, 8.0], [50.0, 50.0]), Shape::Line([0.0, 0.0], [50.0, 50.0]));
        let Shape::Line(_, b) = l.perfect() else { panic!() };
        assert!(b[1].abs() < 0.01, "level");
        let e = Shape::Ellipse { c: [0.0, 0.0], r: [10.0, 20.0], turn: 0.0 };
        assert_eq!(e.perfect().label(), "Circle");
        let Shape::Ellipse { r, .. } = e.dragged([10.0, 0.0], [20.0, 0.0]) else { panic!() };
        assert_eq!(r, [20.0, 40.0]);
        let sq = Shape::Poly { pts: vec![[0.0, 0.0], [30.0, 0.0], [30.0, 10.0], [0.0, 10.0]], closed: true }.perfect();
        assert_eq!(sq.label(), "Rectangle");
    }
}
