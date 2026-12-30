//! What a path drawn with the canvas's Pen becomes on a drawing: a filled shape, an
//! outline or a selection. The app and the AI tools share it. Points are canvas pixels.

use crate::compose::{LayerBlend, Sheet, merge};
use crate::guides::{Copy6, place};
use crate::paint::{PaintLimit, Point, Raster, Stroke, limit_change, run_stroke};
use crate::selection::Join;
use crate::{BezierPath, Selection};

/// The line the path follows, in short straight pieces.
fn line(p: &BezierPath) -> Vec<[f32; 2]> {
    p.flatten(48)
}

/// What the path surrounds (an open one is closed straight across), once for each of the
/// symmetry `copies`.
pub fn area(p: &BezierPath, copies: &[Copy6], w: u32, h: u32) -> Selection {
    let ring = line(p);
    let one = |m: &Copy6| Selection::polygon(w, h, &ring.iter().map(|q| place(m, q[0], q[1])).map(|q| [q.0, q.1]).collect::<Vec<_>>());
    let mut out = copies.first().map_or_else(|| Selection::polygon(w, h, &ring), one);
    for m in copies.iter().skip(1) {
        out = out.joined(&one(m), Join::Add);
    }
    out
}

/// `base` with `area` painted over in `color`, `opacity` 0..1.
pub fn filled(base: &Raster, area: &Selection, color: [u8; 4], opacity: f32, limit: Option<&PaintLimit>) -> Raster {
    let shape = area.as_drawing();
    let paint = Sheet { tint: Some([color[0], color[1], color[2]]), ..Sheet::new(&shape, color[3] as f32 / 255.0 * opacity, LayerBlend::Normal) };
    let mut out = merge(&[Sheet::new(base, 1.0, LayerBlend::Normal), paint]);
    if let Some(l) = limit {
        limit_change(base, &mut out, l);
    }
    out
}

/// The path drawn on `r` with the brush set up in `stroke`.
pub fn outlined(r: &mut Raster, stroke: Stroke, p: &BezierPath) {
    let mut pts = line(p);
    if p.closed {
        pts.extend(pts.first().copied());
    }
    run_stroke(r, stroke, &pts.iter().map(|q| Point { x: q[0], y: q[1], pressure: 1.0 }).collect::<Vec<_>>());
}

/// Gives every point handles so the path runs smoothly through all of them.
pub fn smooth(p: &mut BezierPath) {
    let n = p.points.len();
    let at: Vec<[f32; 2]> = p.points.iter().map(|q| q.pos).collect();
    for i in 0..n {
        if n < 3 || (!p.closed && (i == 0 || i == n - 1)) {
            continue;
        }
        let (a, b) = (at[(i + n - 1) % n], at[(i + 1) % n]);
        let t = [(b[0] - a[0]) / 6.0, (b[1] - a[1]) / 6.0];
        (p.points[i].handle_out, p.points[i].handle_in) = (t, [-t[0], -t[1]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PathPoint;

    #[test]
    fn paths_fill_and_curve() {
        let mut p = BezierPath { points: [[20.0, 20.0], [80.0, 20.0], [80.0, 80.0], [20.0, 80.0]].map(|q| PathPoint::corner(q[0], q[1])).to_vec(), closed: true };
        let red = |p: &BezierPath| filled(&Raster::default(), &area(p, &[], 100, 100), [200, 0, 0, 255], 1.0, None);
        let r = red(&p);
        assert_eq!((r.pixel(50, 50), r.pixel(50, 15), r.pixel(10, 50)[3]), ([200, 0, 0, 255], [0; 4], 0));
        // Half strength over what's there.
        let half = filled(&r, &area(&p, &[], 100, 100), [0, 0, 200, 255], 0.5, None).pixel(50, 50);
        assert!((98..=102).contains(&half[0]) && (98..=102).contains(&half[2]) && half[3] == 255, "{half:?}");
        // Smooth, it bulges past the straight sides.
        smooth(&mut p);
        assert_eq!(red(&p).pixel(50, 15)[3], 255);
    }
}
