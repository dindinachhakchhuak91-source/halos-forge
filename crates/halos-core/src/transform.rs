//! Moving, resizing, turning, flipping and bending what's drawn on a layer, or only the
//! selected part of it.

use std::borrow::Cow;

use crate::paint::{Raster, TILE};
use crate::selection::Selection;
use crate::vector::VectorStroke;
use crate::warp::Bend;

/// A change of shape and place.
#[derive(Debug, Clone, PartialEq)]
pub enum Reshape {
    /// Resized (negative flips) and turned (radians, clockwise) around `center`, then moved.
    Affine { center: [f32; 2], scale: [f32; 2], turn: f32, by: [f32; 2] },
    /// The box `from` (x0, y0, x1, y1) bent.
    Bend { from: [f32; 4], to: Bend },
}

impl Reshape {
    /// Mirrored left to right (`across`) or top to bottom around the middle of a box.
    pub fn flip(b: [f32; 4], across: bool) -> Reshape {
        Reshape::Affine { center: middle(b), scale: if across { [-1.0, 1.0] } else { [1.0, -1.0] }, turn: 0.0, by: [0.0; 2] }
    }

    /// As big as fits a `w`×`h` canvas, in its middle.
    pub fn fit(b: [f32; 4], w: u32, h: u32) -> Reshape {
        let k = (w as f32 / (b[2] - b[0]).max(1.0)).min(h as f32 / (b[3] - b[1]).max(1.0));
        let c = middle(b);
        Reshape::Affine { center: c, scale: [k, k], turn: 0.0, by: [w as f32 / 2.0 - c[0], h as f32 / 2.0 - c[1]] }
    }

    /// [`raster`](Self::raster) for pixel art: every pixel stays whole, in its own color.
    pub fn raster_hard(&self, r: &Raster) -> Raster {
        match self {
            Reshape::Affine { center: [cx, cy], scale: [sx, sy], turn, by } => {
                let Some(b) = r.bounds() else { return Raster::default() };
                if sx.abs() < 1e-6 || sy.abs() < 1e-6 {
                    return Raster::default();
                }
                let corners = [[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]].map(|p| self.map(p));
                let side = |k: usize, f: fn(f32, f32) -> f32, z: f32| corners.iter().map(|c| c[k]).fold(z, f);
                let rect = [side(0, f32::min, f32::MAX).floor() as i32, side(1, f32::min, f32::MAX).floor() as i32, side(0, f32::max, f32::MIN).ceil() as i32, side(1, f32::max, f32::MIN).ceil() as i32];
                let (s, c) = turn.sin_cos();
                crate::pixel::nearest(r, rect, |x, y| {
                    let (x, y) = (x - by[0] - cx, y - by[1] - cy);
                    // A hair inward, so whole flips and turns land on the right pixel.
                    (cx + (x * c + y * s) / sx + 1e-4, cy + (y * c - x * s) / sy + 1e-4)
                })
            }
            Reshape::Bend { .. } => crate::pixel::snapped(&self.raster(r), r),
        }
    }

    pub fn raster(&self, r: &Raster) -> Raster {
        match self {
            Reshape::Affine { center: [cx, cy], scale: [sx, sy], turn, by } => {
                // Flips keep every pixel as it is; other sizes are resampled.
                let mut r = Cow::Borrowed(r);
                let (mut sx, mut sy) = (*sx, *sy);
                let whole = |c: f32| ((c * 2.0).round() - c * 2.0).abs() < 1e-3;
                if (sx + 1.0).abs() < 1e-6 && whole(*cx) {
                    r = Cow::Owned(r.mirrored_around(true, (cx * 2.0).round() as i32));
                    sx = 1.0;
                }
                if (sy + 1.0).abs() < 1e-6 && whole(*cy) {
                    r = Cow::Owned(r.mirrored_around(false, (cy * 2.0).round() as i32));
                    sy = 1.0;
                }
                if (sx - 1.0).abs() > 1e-5 || (sy - 1.0).abs() > 1e-5 {
                    r = Cow::Owned(r.scaled(*cx, *cy, sx, sy));
                }
                if turn.abs() > 1e-5 {
                    r = Cow::Owned(r.rotated(*cx, *cy, *turn));
                }
                r.translated(by[0].round() as i32, by[1].round() as i32)
            }
            Reshape::Bend { from, to } => crate::warp::bent(r, *from, to),
        }
    }

    /// Where a point goes.
    pub fn map(&self, p: [f32; 2]) -> [f32; 2] {
        match self {
            Reshape::Affine { center: [cx, cy], scale, turn, by } => {
                let (x, y) = ((p[0] - cx) * scale[0], (p[1] - cy) * scale[1]);
                let (s, c) = turn.sin_cos();
                [cx + x * c - y * s + by[0], cy + x * s + y * c + by[1]]
            }
            Reshape::Bend { from, to } => to.at((p[0] - from[0]) / (from[2] - from[0]).max(1.0), (p[1] - from[1]) / (from[3] - from[1]).max(1.0)),
        }
    }

    pub fn stroke(&self, s: &VectorStroke) -> VectorStroke {
        match self {
            Reshape::Affine { center: [cx, cy], scale, turn, by } => s.scaled(*cx, *cy, scale[0], scale[1]).rotated(*cx, *cy, *turn).translated(by[0].round(), by[1].round()),
            Reshape::Bend { from, to } => {
                let (w, h) = ((from[2] - from[0]).max(1.0), (from[3] - from[1]).max(1.0));
                let points = s.points.iter().map(|p| to.at((p[0] - from[0]) / w, (p[1] - from[1]) / h)).zip(&s.points).map(|(q, p)| [q[0], q[1], p[2]]).collect();
                VectorStroke { points, ..s.clone() }
            }
        }
    }
}

fn middle(b: [f32; 4]) -> [f32; 2] {
    [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]
}

/// What a transform or copy works on: all of a layer's drawing, or its selected part
/// (`None` for the rest then).
pub struct Lifted {
    /// What moves.
    pub raster: Raster,
    pub vectors: Vec<VectorStroke>,
    /// What stays behind.
    pub rest: Raster,
    pub selection: Option<Selection>,
    /// Pixel art: pixels are moved whole, never blended.
    pub hard: bool,
}

/// Takes the selected part out of a layer's drawing (all of it without a selection). A
/// partly selected layer's vector lines become pixels.
pub fn lift(raster: &Raster, vectors: &[VectorStroke], selection: Option<&Selection>, w: u32, h: u32) -> Lifted {
    match selection {
        None => Lifted { raster: raster.clone(), vectors: vectors.to_vec(), rest: Raster::default(), selection: None, hard: false },
        Some(s) => {
            let flat = crate::vector::flatten(raster, vectors, w, h);
            let (inside, rest) = s.split(&flat);
            Lifted { raster: inside, vectors: Vec::new(), rest, selection: Some(s.clone()), hard: false }
        }
    }
}

impl Lifted {
    /// The box around what moves.
    pub fn bounds(&self) -> Option<[f32; 4]> {
        let all = self.vectors.iter().map(|v| v.bounds()).chain(self.raster.bounds());
        all.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])])
    }

    /// Puts it back changed: the layer's new drawing, and where the selection is now.
    pub fn put(&self, how: &Reshape) -> (Raster, Vec<VectorStroke>, Option<Selection>) {
        let turn = |r: &Raster| if self.hard { how.raster_hard(r) } else { how.raster(r) };
        let moved = turn(&self.raster);
        let raster = if self.rest.is_empty() { moved } else { self.rest.under(&moved) };
        let selection = self.selection.as_ref().map(|s| Selection::of_drawing(&turn(&s.as_drawing()), s.w, s.h));
        (raster, self.vectors.iter().map(|v| how.stroke(v)).collect(), selection)
    }
}

impl Raster {
    /// This drawing with `top` laid over it.
    pub fn under(&self, top: &Raster) -> Raster {
        let mut out = self.clone();
        for ((tx, ty), t) in top.tiles() {
            let mut px = self.tile((tx, ty)).map_or_else(|| vec![0; (TILE * TILE * 4) as usize], |t| t.px().to_vec());
            for (d, s) in px.chunks_exact_mut(4).zip(t.px().chunks_exact(4)) {
                let keep = 255 - s[3] as u32;
                for k in 0..4 {
                    d[k] = (s[k] as u32 + (d[k] as u32 * keep + 127) / 255).min(255) as u8;
                }
            }
            out.put_tile((tx, ty), px);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selected_part_moves_and_the_rest_stays() {
        let mut r = Raster::default();
        for x in 0..40 {
            for y in 0..4 {
                r.put_pixel(x, 10 + y, [x as u8, 0, 0, 255]);
            }
        }
        let sel = Selection::rect(100, 100, [0.0, 0.0, 10.0, 100.0]);
        let l = lift(&r, &[], Some(&sel), 100, 100);
        assert_eq!(l.bounds(), Some([0.0, 10.0, 10.0, 14.0]));
        let (out, _, s) = l.put(&Reshape::Affine { center: [0.0; 2], scale: [1.0; 2], turn: 0.0, by: [50.0, 20.0] });
        assert_eq!((out.pixel(3, 11)[3], out.pixel(53, 31), out.pixel(20, 11)), (0, [3, 0, 0, 255], [20, 0, 0, 255]));
        assert_eq!(s.unwrap().bounds(), Some([50.0, 20.0, 60.0, 100.0]), "the selection goes along");

        // Flipping is exact, and twice is as it was.
        let b = r.bounds().unwrap();
        let f = Reshape::flip(b, true);
        let once = f.raster(&r);
        assert_eq!((once.pixel(0, 11)[0], once.pixel(39, 11)[0]), (39, 0));
        assert_eq!(f.raster(&once), r);
        let big = Reshape::fit(b, 400, 400).raster(&r).bounds().unwrap();
        assert!((big[2] - big[0] - 400.0).abs() < 4.0 && (big[1] - 180.0).abs() < 3.0, "{big:?}");

        // Vector lines bend as lines.
        let v = VectorStroke { color: [0, 0, 0, 255], size: 4.0, smooth: false, points: vec![[0.0, 0.0, 1.0], [10.0, 10.0, 1.0]] };
        let bend = Reshape::Bend { from: [0.0, 0.0, 10.0, 10.0], to: Bend::Corners([[0.0, 0.0], [20.0, 0.0], [30.0, 30.0], [0.0, 20.0]]) };
        let q = bend.stroke(&v).points[1];
        assert!((q[0] - 30.0).abs() < 0.01 && (q[1] - 30.0).abs() < 0.01);
    }
}
