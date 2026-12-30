//! What photo editing does to a drawing: masks, healing and cutting out. The app and the
//! AI tools share it. A mask is black paint: as much of it as there is, the layer is hidden.

use crate::paint::{Flat, PaintLimit, Raster, TILE, limit_change};
use crate::transform::Reshape;
use crate::{Drawing, Id, Selection};

/// The mask that shows only what's selected (everything without a selection).
pub fn hidden_outside(shown: Option<&Selection>) -> Raster {
    shown.map_or_else(Raster::default, |s| cover_mask(&Raster::default(), &s.inverted(), false))
}

/// `mask` with what `area` covers hidden too, or shown again.
pub fn cover_mask(mask: &Raster, area: &Selection, show: bool) -> Raster {
    let mut f = Flat::of(mask, [0, 0, area.w as i32, area.h as i32]);
    for (i, p) in f.px.chunks_exact_mut(4).enumerate() {
        let c = area.at((i as u32 % area.w) as i32, (i as u32 / area.w) as i32);
        let a = p[3] as f32;
        *<&mut [u8; 4]>::try_from(p).expect("a pixel") = [0, 0, 0, if show { a * (1.0 - c) } else { a + (255.0 - a) * c }.round() as u8];
    }
    let mut out = mask.clone();
    out.put_flat(&f);
    out.prune();
    out
}

/// A mask painted on in white: the white takes away what was hidden.
pub fn shown_by_white(r: &Raster) -> Raster {
    let mut out = Raster::default();
    for (at, t) in r.tiles() {
        out.put_tile(at, t.px().chunks_exact(4).flat_map(|p| [0, 0, 0, p[3].saturating_sub(p[0])]).collect());
    }
    out.prune();
    out
}

/// The opposite of a mask, over the whole `w`×`h` canvas.
pub fn inverted_mask(mask: &Raster, w: u32, h: u32) -> Raster {
    let mut f = Flat::of(mask, [0, 0, w as i32, h as i32]);
    f.px.chunks_exact_mut(4).for_each(|p| p[3] = 255 - p[3]);
    let mut out = f.to_raster();
    out.prune();
    out
}

/// A mask as it moves along with its layer. Bent layers leave theirs where it is.
pub fn moved_mask(mask: &Raster, how: &Reshape, hard: bool) -> Raster {
    match how {
        Reshape::Bend { .. } => mask.clone(),
        _ if hard => how.raster_hard(mask),
        _ => how.raster(mask),
    }
}

/// `mask` (of `layer`) with the area that looks like the spot (x, y) hidden, or shown:
/// Fill on a mask. An adjustment layer goes by the whole picture. `None`: no change.
#[allow(clippy::too_many_arguments)]
pub fn fill_mask(d: &Drawing, frame: usize, layer: Id, (x, y): (i32, i32), tolerance: f32, show: bool, w: u32, h: u32, limit: Option<&PaintLimit>) -> Option<Raster> {
    let f = d.frames.get(frame)?;
    let l = d.layers.iter().find(|l| l.id == layer)?;
    let none = Raster::default();
    let mask = f.cel(l.mask?).unwrap_or(&none);
    let art = if l.adjust.is_some() { d.flattened(frame, w, h) } else { f.looks(layer, w, h)?.into_owned() };
    let area = Selection::by_color(&art, w, h, x, y, (tolerance / 100.0).clamp(0.0, 1.0));
    let mut out = cover_mask(mask, &area, show);
    if let Some(l) = limit {
        limit_change(mask, &mut out, l);
    }
    (out != *mask).then_some(out)
}

/// `before` healed where it was painted over to get `after`. `None`: nothing to heal, or
/// nothing around it to heal it with.
pub fn healed(before: &Raster, after: &Raster, w: u32, h: u32, limit: Option<&PaintLimit>) -> Option<Raster> {
    let mut cover = vec![0u8; (w * h) as usize];
    let mut any = false;
    for (at, t) in after.tiles() {
        let old = before.tile(at);
        if old.is_some_and(|o| o.serial() == t.serial()) {
            continue;
        }
        for (i, p) in t.px().chunks_exact(4).enumerate() {
            let (x, y) = (at.0 * TILE + i as i32 % TILE, at.1 * TILE + i as i32 / TILE);
            if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 && old.map_or(p != [0; 4], |o| o.px()[i * 4..i * 4 + 4] != *p) {
                cover[(y as u32 * w + x as u32) as usize] = 255;
                any = true;
            }
        }
    }
    if !any {
        return None;
    }
    crate::heal::heal(before, w, h, &Selection::from_cover(w, h, cover).feathered(2.0), limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_are_hidden_shown_and_filled() {
        let (w, h) = (40u32, 20u32);
        let left = Selection::rect(w, h, [0.0, 0.0, 20.0, 20.0]);
        let m = hidden_outside(Some(&left));
        assert_eq!((m.pixel(5, 5)[3], m.pixel(30, 5)), (0, [0, 0, 0, 255]));
        assert!(hidden_outside(None).is_empty());
        assert_eq!(inverted_mask(&m, w, h).pixel(5, 5), [0, 0, 0, 255]);
        assert!(cover_mask(&m, &Selection::all(w, h), true).is_empty());
        // White paint shows: half a coat, half as much.
        let mut p = m.clone();
        p.put_pixel(30, 5, [128, 128, 128, 255]);
        p.put_pixel(5, 5, [255; 4]);
        let p = shown_by_white(&p);
        assert_eq!((p.pixel(30, 5)[3], p.pixel(5, 5)[3], p.pixel(31, 5)[3]), (127, 0, 255));
        // Fill hides everything of one color, and brings it back.
        let mut d = Drawing::starter();
        let l = d.layers[0].id;
        let px: Vec<u8> = (0..w * h).flat_map(|i| if i % w < 20 { [30, 90, 200, 255] } else { [200, 180, 40, 255] }).collect();
        d.frames[0].set_cel(l, Raster::from_rgba(w, h, &px, 0, 0));
        assert!(fill_mask(&d, 0, l, (3, 3), 10.0, false, w, h, None).is_none(), "no mask yet");
        let id = d.add_mask(l, Raster::default()).unwrap();
        let m = fill_mask(&d, 0, l, (3, 3), 10.0, false, w, h, None).unwrap();
        assert_eq!((m.pixel(3, 3)[3], m.pixel(30, 3)[3]), (255, 0));
        d.frames[0].set_cel(id, m);
        assert!(fill_mask(&d, 0, l, (3, 3), 10.0, true, w, h, None).unwrap().is_empty());
    }

    #[test]
    fn painting_over_a_spot_heals_it() {
        let (w, h) = (160, 120);
        let clean = Raster::from_rgba(w, h, &[120, 140, 90, 255].repeat((w * h) as usize), 0, 0);
        let mut spot = clean.clone();
        (0..36).for_each(|i| spot.put_pixel(80 + i % 6, 60 + i / 6, [10, 10, 10, 255]));
        let mut painted = spot.clone();
        (0..144).for_each(|i| painted.put_pixel(77 + i % 12, 57 + i / 12, [255, 70, 90, 255]));
        let out = healed(&spot, &painted, w, h, None).unwrap();
        let near = |p: [u8; 4]| p.iter().zip([120, 140, 90, 255]).all(|(a, b)| a.abs_diff(b) < 4);
        assert!((55..70).all(|y| (74..92).all(|x| near(out.pixel(x, y)))));
        assert!(healed(&spot, &spot, w, h, None).is_none());
    }
}
