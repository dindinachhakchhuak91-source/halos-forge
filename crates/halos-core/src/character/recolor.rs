//! Linked colors: a part's color changes on every page at once, its shading along with it.

use rayon::prelude::*;

use super::{Character, other_side};
use crate::drawing::Drawing;
use crate::paint::Raster;
use crate::{Edit, Id};

/// How different a color may be and still change along, percent.
pub const RANGE: f32 = 35.0;

fn light(c: [f32; 3]) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

/// How far apart colors are, with shades of one color close together.
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (la, lb) = (light(a), light(b));
    let hue = |c: [f32; 3], l: f32| [c[0] - l, c[2] - l];
    let (x, y) = (hue(a, la), hue(b, lb));
    // The same paint in shadow: darker by a factor, hue and all.
    let k = if lb > 8.0 { (la / lb).clamp(0.45, 1.6) } else { 1.0 };
    let d = (x[0] - y[0] * k).hypot(x[1] - y[1] * k);
    (d * 1.1).hypot((la - lb) * 0.55)
}

/// `c` as it is when the paint `from` becomes `to`: as much lighter or darker.
fn shaded(c: [f32; 3], from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let (l, f) = (light(c), light(from));
    if l <= f {
        let k = if f > 1.0 { l / f } else { 1.0 };
        to.map(|v| v * k)
    } else {
        let k = ((l - f) / (255.0 - f).max(1.0)).clamp(0.0, 1.0);
        to.map(|v| v + (255.0 - v) * k)
    }
}

/// `c` with the paint `from` changed to `to`.
pub fn color(c: [u8; 3], from: [u8; 3], to: [u8; 3], range: f32) -> [u8; 3] {
    let (c, from, to) = (c.map(f32::from), from.map(f32::from), to.map(f32::from));
    let far = range.clamp(0.0, 100.0) * 1.6 + 1.0;
    let k = 1.0 - super::rig::smooth(far * 0.7, far, apart(c, from));
    let n = shaded(c, from, to);
    std::array::from_fn(|i| (c[i] + (n[i] - c[i]) * k).round().clamp(0.0, 255.0) as u8)
}

/// A drawing with one paint changed (`None`: there's none of it).
pub fn raster(r: &Raster, from: [u8; 3], to: [u8; 3], range: f32) -> Option<Raster> {
    let made: Vec<((i32, i32), Vec<u8>)> = r
        .tiles()
        .collect::<Vec<_>>()
        .into_par_iter()
        .filter_map(|(at, t)| {
            let mut px = t.px().to_vec();
            let mut any = false;
            let mut last: Option<([u8; 4], [u8; 4])> = None;
            for p in px.chunks_exact_mut(4).filter(|p| p[3] > 0) {
                let q = [p[0], p[1], p[2], p[3]];
                let n = match last {
                    Some((a, b)) if a == q => b,
                    _ => {
                        let a = q[3] as u32;
                        let c = [0, 1, 2].map(|k| ((q[k] as u32 * 255 + a / 2) / a).min(255) as u8);
                        let n = color(c, from, to, range);
                        let v = if n == c { q } else { [(n[0] as u32 * a / 255) as u8, (n[1] as u32 * a / 255) as u8, (n[2] as u32 * a / 255) as u8, q[3]] };
                        last = Some((q, v));
                        v
                    }
                };
                any |= n != q;
                p.copy_from_slice(&n);
            }
            any.then_some((at, px))
        })
        .collect();
    if made.is_empty() {
        return None;
    }
    let mut out = r.clone();
    for (at, px) in made {
        out.put_tile(at, px);
    }
    Some(out)
}

/// What a color is for on a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Base,
    Line,
    Shadow,
    Highlight,
    Other,
}

impl Job {
    pub fn label(self) -> &'static str {
        ["Base", "Line", "Shadow", "Light", "Detail"][self as usize]
    }
}

/// The colors a part is painted in on a page, most used first (at most 6).
pub fn colors(d: &Drawing, page: usize, layer: Id, w: u32, h: u32) -> Vec<(Job, [u8; 3])> {
    let Some(r) = d.frames.get(page).and_then(|f| f.looks(layer, w, h)) else { return Vec::new() };
    let mut n: std::collections::HashMap<[u8; 3], (u32, [u32; 3])> = Default::default();
    for (_, t) in r.tiles() {
        for p in t.px().chunks_exact(4).filter(|p| p[3] > 250) {
            let e = n.entry([p[0] >> 3, p[1] >> 3, p[2] >> 3]).or_default();
            e.0 += 1;
            (0..3).for_each(|k| e.1[k] += p[k] as u32);
        }
    }
    let all: u32 = n.values().map(|v| v.0).sum();
    let mut list: Vec<(u32, [f32; 3])> = n.values().map(|v| (v.0, v.1.map(|s| s as f32 / v.0 as f32))).collect();
    list.sort_by(|a, b| b.0.cmp(&a.0).then(light(a.1).total_cmp(&light(b.1))));
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    let mut out: Vec<(u32, [f32; 3])> = Vec::new();
    for (k, c) in list.into_iter().take(400) {
        match out.iter_mut().find(|o| near(o.1, c) < 26.0) {
            Some(o) => o.0 += k,
            None => out.push((k, c)),
        }
    }
    out.retain(|o| o.0 * 160 >= all.max(160));
    out.sort_by_key(|o| std::cmp::Reverse(o.0));
    out.truncate(6);
    let base = out.iter().find(|o| light(o.1) > 55.0 || out.len() == 1).or(out.first()).map(|o| o.1);
    let dark = out.iter().filter(|o| Some(o.1) != base && light(o.1) < base.map_or(0.0, light) * 0.6).min_by(|a, b| light(a.1).total_cmp(&light(b.1))).map(|o| o.1);
    out.iter()
        .map(|(_, c)| {
            let job = if Some(*c) == base {
                Job::Base
            } else if Some(*c) == dark {
                Job::Line
            } else if let Some(b) = base.filter(|b| apart(*c, *b) < 50.0) {
                if light(*c) < light(b) { Job::Shadow } else { Job::Highlight }
            } else {
                Job::Other
            };
            (job, c.map(|v| v.round() as u8))
        })
        .collect()
}

/// The layers whose color goes with `layer`'s: itself, and its other side.
pub fn linked(c: &Character, d: &Drawing, layer: Id) -> Vec<Id> {
    let mut v = vec![layer];
    if c.pair_colors
        && let Some(n) = d.layers.iter().find(|l| l.id == layer).and_then(|l| other_side(&l.name))
        && let Some(o) = d.layers.iter().find(|l| l.name.trim().eq_ignore_ascii_case(&n))
    {
        v.push(o.id);
    }
    v
}

/// Changes the paint `from` on a part to `to`, as one edit: on `page` only, or on every page
/// (but the ones with a color of their own) and its other side. `None` when there's none.
pub fn change(d: &Drawing, layer: Id, page: Option<usize>, from: [u8; 3], to: [u8; 3], range: f32) -> Option<Edit> {
    let c = d.character.as_deref();
    let layers = match (c, page) {
        (Some(c), None) => linked(c, d, layer),
        _ => vec![layer],
    };
    let mut edits = Vec::new();
    for (i, f) in d.frames.iter().enumerate().filter(|(i, _)| page.is_none_or(|p| p == *i)) {
        for id in &layers {
            if page.is_none() && c.is_some_and(|c| c.parts.iter().any(|p| p.layer == *id && p.own_color.contains(&f.id))) {
                continue;
            }
            let Some(cel) = f.cels.iter().find(|c| c.layer == *id) else { continue };
            let new = raster(&cel.raster, from, to, range);
            let mut vectors = cel.vectors.clone();
            for v in &mut vectors {
                let n = color([v.color[0], v.color[1], v.color[2]], from, to, range);
                v.color[..3].copy_from_slice(&n);
            }
            let lines = vectors != cel.vectors;
            if new.is_some() || lines {
                edits.push(Edit::SetCel { frame: d.frames[i].id, layer: *id, raster: new.unwrap_or_else(|| cel.raster.clone()), vectors: Some(vectors) });
            }
        }
    }
    (!edits.is_empty()).then_some(Edit::Batch(edits))
}

/// After `layer` was filled at `at` on `page`: the same on the other pages. A color that was
/// there changes everywhere; an empty area is filled where its like is found.
pub fn spread_fill(d: &Drawing, page: usize, layer: Id, at: [i32; 2], to: [u8; 3], w: u32, h: u32) -> Vec<Edit> {
    let Some(c) = d.character.as_deref().filter(|c| c.link_colors) else { return Vec::new() };
    let Some(f) = d.frames.get(page) else { return Vec::new() };
    let Some(r) = f.looks(layer, w, h) else { return Vec::new() };
    let was = r.pixel(at[0], at[1]);
    let pages: Vec<(usize, Id)> = linked(c, d, layer).into_iter().flat_map(|id| (0..d.frames.len()).map(move |i| (i, id))).filter(|(i, id)| (*i, *id) != (page, layer)).filter(|(i, id)| !c.parts.iter().any(|p| p.layer == *id && p.own_color.contains(&d.frames[*i].id))).collect();
    let Some(b) = f.layer_bounds(layer) else { return Vec::new() };
    let spot = [(at[0] as f32 - b[0]) / (b[2] - b[0]).max(1.0), (at[1] as f32 - b[1]) / (b[3] - b[1]).max(1.0)];
    if !(0.0..=1.0).contains(&spot[0]) || !(0.0..=1.0).contains(&spot[1]) {
        return Vec::new();
    }
    pages
        .into_par_iter()
        .filter_map(|(i, id)| {
            let f = &d.frames[i];
            let cel = f.cels.iter().find(|c| c.layer == id)?;
            let done = |raster| Some(Edit::SetCel { frame: f.id, layer: id, raster, vectors: None });
            if was[3] > 200 {
                let from = [0, 1, 2].map(|k| (was[k] as u32 * 255 / was[3] as u32).min(255) as u8);
                return raster(&cel.raster, from, to, 14.0).and_then(done);
            }
            let looks = f.looks(id, w, h)?;
            let b = f.layer_bounds(id)?;
            // The same place on that drawing, or close to it.
            let u = if id == layer { spot[0] } else { 1.0 - spot[0] };
            let around = (0..25).map(|k| { let (r, a) = ((k as f32 / 25.0).sqrt() * 0.22, k as f32 * 2.4); [u + r * a.cos(), spot[1] + r * a.sin()] });
            for p in around.filter(|p| p.iter().all(|v| (0.02..0.98).contains(v))) {
                let (x, y) = ((b[0] + (b[2] - b[0]) * p[0]) as i32, (b[1] + (b[3] - b[1]) * p[1]) as i32);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || looks.pixel(x, y)[3] > 60 {
                    continue;
                }
                // Closed all around, or the color would run out.
                let Some(m) = crate::paint::flood(&looks, w as i32, h as i32, x, y, 0.12, 0) else { continue };
                if m.len() < (w * h) as usize || m[0] || m[w as usize - 1] {
                    continue;
                }
                let mut r = cel.raster.clone();
                if crate::paint::fill_guided(&mut r, Some(&looks), w, h, x, y, [to[0], to[1], to[2], 255], 0.12, 0) {
                    return done(r);
                }
            }
            None
        })
        .collect()
}

/// [`change`] made to a copy of the drawing. A page given its own color is remembered as
/// such, so later changes for every page leave it alone.
pub fn changed(d: &Drawing, layer: Id, page: Option<usize>, from: [u8; 3], to: [u8; 3], range: f32) -> Option<Drawing> {
    let Edit::Batch(edits) = change(d, layer, page, from, to, range)? else { return None };
    let mut d = d.clone();
    put(&mut d, edits);
    if let Some(p) = page
        && let Some(f) = d.frames.get(p).map(|f| f.id)
        && let Some(l) = d.layers.iter().find(|l| l.id == layer).cloned()
        && let Some(c) = d.character.as_deref_mut()
    {
        let part = c.part_mut(&l);
        if !part.own_color.contains(&f) {
            part.own_color.push(f);
        }
    }
    Some(d)
}

/// Puts drawings made by [`change`] or [`spread_fill`] on their pages.
pub fn put(d: &mut Drawing, edits: Vec<Edit>) {
    for e in edits {
        if let Edit::SetCel { frame, layer, raster, vectors } = e
            && let Some(f) = d.frames.iter_mut().find(|f| f.id == frame)
        {
            let v = vectors.unwrap_or_else(|| f.vectors(layer).to_vec());
            f.set_art(layer, raster, v);
        }
    }
}
