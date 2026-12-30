//! Changes to the whole drawing canvas (flip, turn, crop, resize) and the layered
//! Photoshop file of a frame.

use crate::backdrop::Backdrop;
use crate::compose::LayerBlend;
use crate::paint::Raster;
use crate::psd::PsdLayer;
use crate::{Edit, Sequence};

/// Largest canvas side, px.
pub const CANVAS_MAX: u32 = 16384;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasOp {
    /// Left and right (or top and bottom) swapped.
    FlipAcross,
    FlipDown,
    TurnRight,
    TurnLeft,
    /// Cut or extended to this box of the canvas: x, y, width, height.
    Crop(i32, i32, u32, u32),
    /// The canvas and everything drawn, resized.
    Resize(u32, u32),
}

impl CanvasOp {
    /// One undo step that does it to `seq`'s drawing, or why it can't be done.
    pub fn edit(self, seq: &Sequence) -> Result<Edit, String> {
        let (w, h) = (seq.width, seq.height);
        let mut d = seq.drawing.clone();
        d.ensure_started();
        // Videos need even sizes, pictures don't.
        let picture = seq.kind == crate::SeqKind::Image;
        let min = canvas_min(seq);
        let even = |v: u32| if picture { v } else { (v + 1) & !1 };
        let check = |a: u32, b: u32| if (min..=CANVAS_MAX).contains(&a) && (min..=CANVAS_MAX).contains(&b) { Ok((even(a), even(b))) } else { Err(format!("a canvas is {min}-{CANVAS_MAX} px on each side")) };
        let size = match self {
            CanvasOp::FlipAcross => {
                d.flip_canvas(true, w, h);
                (w, h)
            }
            CanvasOp::FlipDown => {
                d.flip_canvas(false, w, h);
                (w, h)
            }
            CanvasOp::TurnRight => {
                d.turn_canvas(h);
                (h, w)
            }
            CanvasOp::TurnLeft => {
                d.turn_canvas(h);
                d.turn_canvas(w);
                d.turn_canvas(h);
                (h, w)
            }
            CanvasOp::Crop(x, y, cw, ch) => {
                let s = check(cw, ch)?;
                d.crop_canvas(x, y, s.0, s.1);
                s
            }
            CanvasOp::Resize(nw, nh) => {
                let s = check(nw, nh)?;
                d.scale_canvas((w, h), s);
                s
            }
        };
        let mut edits = vec![Edit::SetDrawing(d)];
        if size != (w, h) {
            edits.push(Edit::SetSequenceSettings { name: seq.name.clone(), width: size.0, height: size.1, rate: seq.rate });
        }
        Ok(Edit::Batch(edits))
    }
}

/// Another size for the canvas of `seq`: what's drawn is resized with it (`scale`), or keeps
/// its size and place in the middle, cut off where it doesn't fit.
pub fn resized(seq: &Sequence, w: u32, h: u32, scale: bool) -> Result<Edit, String> {
    let mid = |old: u32, new: u32| (old as i32 - new as i32).div_euclid(2);
    if scale { CanvasOp::Resize(w, h) } else { CanvasOp::Crop(mid(seq.width, w), mid(seq.height, h), w, h) }.edit(seq)
}

/// Starts the picture `seq` afresh as one undo step: a `w`×`h` canvas on `background`, with
/// `art` (a name and what's drawn) on its only layer, if any.
pub fn begin(seq: &Sequence, w: u32, h: u32, background: crate::backdrop::Background, pixel_art: bool, art: Option<(String, Raster)>) -> Result<Edit, String> {
    let min = canvas_min(seq);
    if !(min..=CANVAS_MAX).contains(&w) || !(min..=CANVAS_MAX).contains(&h) {
        return Err(format!("a canvas is {min}-{CANVAS_MAX} px on each side"));
    }
    let mut d = crate::Drawing { background, pixel_art, ..crate::Drawing::starter() };
    d.onion.on = false;
    if let Some((name, r)) = art {
        let l = &mut d.layers[0];
        if !name.trim().is_empty() {
            l.name = name.trim().chars().take(40).collect();
        }
        let id = l.id;
        d.frames[0].set_cel(id, r);
    }
    Ok(Edit::Batch(vec![Edit::SetDrawing(d), Edit::SetSequenceSettings { name: seq.name.clone(), width: w, height: h, rate: seq.rate }]))
}

/// Smallest side the canvas of `seq` can have, px.
pub fn canvas_min(seq: &Sequence) -> u32 {
    if seq.kind == crate::SeqKind::Image { 1 } else { 16 }
}

/// Frame `index` as a picture: straight RGBA8, `w`×`h`. See-through where nothing is drawn
/// when `clear` (always with no background), else on `paper`.
pub fn picture(seq: &Sequence, index: usize, paper: &Backdrop, clear: bool) -> Vec<u8> {
    let (w, h) = (seq.width, seq.height);
    if !clear && seq.drawing.background != crate::backdrop::Background::Clear {
        return seq.drawing.render_frame(index, w, h, w, paper).0;
    }
    let mut f = crate::paint::Flat::of(&seq.drawing.flattened(index, w, h), [0, 0, w as i32, h as i32]);
    for p in f.px.chunks_exact_mut(4).filter(|p| p[3] > 0 && p[3] < 255) {
        let a = p[3] as u32;
        (0..3).for_each(|k| p[k] = ((p[k] as u32 * 255 + a / 2) / a).min(255) as u8);
    }
    f.px
}

/// Frame `index` as a layered `.psd` on `paper` (its lowest layer).
pub fn psd(seq: &Sequence, index: usize, paper: &Backdrop) -> Vec<u8> {
    let (w, h) = (seq.width, seq.height);
    let d = &seq.drawing;
    let (flat, _, _) = d.render_frame(index, w, h, w, paper);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let c = paper.at(x, y, w, h);
            px.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    let base = Raster::from_rgba(w, h, &px, 0, 0);
    let f = d.frames.get(index);
    let mask = |l: &crate::DrawLayer| l.mask.and_then(|m| f?.cel(m));
    // Other apps don't know our adjustments: they're worked into the layers under them.
    let looks: Vec<_> = d
        .layers
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, l)| l.adjust.is_none())
        .map(|(i, l)| {
            let art = f.and_then(|f| f.looks(l.id, w, h)).map(|r| r.into_owned()).unwrap_or_default();
            let tones: Vec<_> = f.into_iter().flat_map(|f| d.layers[..i].iter().rev().filter(|a| a.adjust.is_some() && d.shows(a.id) && d.clip_base(a.id).is_none_or(|b| b == l.id)).filter_map(move |a| d.look(f, a, w, h))).collect();
            let sheets: Vec<_> = std::iter::once(crate::compose::Sheet::new(&art, 1.0, LayerBlend::Normal)).chain(tones.iter().map(|t| crate::compose::Sheet { within: None, ..t.sheet() })).collect();
            let r = if tones.is_empty() || art.is_empty() { None } else { Some(crate::compose::merge(&sheets)) };
            (l, r.unwrap_or(art))
        })
        .collect();
    let mut layers = vec![PsdLayer { name: "Background".into(), raster: &base, opacity: 1.0, visible: true, clip: false, blend: LayerBlend::Normal, mask: None }];
    // Paint on a clipped layer is already inside the layer below, so it needs no clipping
    // there (which would thin its soft edges twice).
    layers.extend(looks.iter().map(|(l, r)| PsdLayer { name: l.name.clone(), raster: r, opacity: l.opacity / 100.0, visible: d.shows(l.id), clip: false, blend: l.blend, mask: mask(l) }));
    crate::psd::write(w, h, &layers, &flat)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FrameRate, History};

    #[test]
    fn canvas_changes_are_one_undo_step() {
        let mut s = Sequence { width: 200, height: 100, ..Sequence::new("A", FrameRate::animation(24)) };
        s.drawing = crate::Drawing::starter();
        let l = s.drawing.layers[0].id;
        let mut r = Raster::default();
        r.put_pixel(10, 20, [255; 4]);
        s.drawing.frames[0].set_cel(l, r);
        let was = s.clone();
        let mut hist = History::default();
        for (op, size, at) in [
            (CanvasOp::FlipAcross, (200, 100), (189, 20)),
            (CanvasOp::TurnRight, (100, 200), (79, 10)),
            (CanvasOp::TurnLeft, (100, 200), (20, 189)),
            (CanvasOp::Crop(5, 5, 51, 40), (52, 40), (5, 15)),
        ] {
            let e = op.edit(&s).unwrap();
            hist.apply(&mut s, &e).unwrap();
            assert_eq!((s.width, s.height), size, "{op:?}");
            assert_eq!(s.drawing.frames[0].cel(l).unwrap().pixel(at.0, at.1), [255; 4], "{op:?}");
            assert!(hist.undo(&mut s));
            assert_eq!(s, was);
        }
        // Cutting off an empty side changes no drawing, only the size.
        let e = CanvasOp::Crop(0, 0, 40, 30).edit(&s).unwrap();
        hist.apply(&mut s, &e).unwrap();
        assert_eq!((s.width, s.height), (40, 30));
        assert!(hist.undo(&mut s));
        assert!(CanvasOp::Resize(4, 100000).edit(&s).is_err());
        let f = psd(&s, 0, &Backdrop::color([255; 3]));
        assert_eq!(&f[..4], b"8BPS");
    }
}
