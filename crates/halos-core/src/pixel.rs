//! Pixel art: a pen that paints whole pixels (never half-covered ones), and the work
//! around it: shading, dithering, exact fills and resizing, outlines, fewer colors, and
//! turning a picture into pixel art.
//!
//! The pen plugs into [`Stroke`](crate::paint::Stroke) with
//! [`Stroke::with_pixels`](crate::paint::Stroke::with_pixels), so symmetry, limits (alpha
//! lock, clipping, selections), pressure and undo work the same as for every other brush.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::drawing::FillOptions;
use crate::guides::place;
use crate::paint::{Flat, PaintLimit, PaintOp, Point, Raster, Stroke, TILE};
use crate::{Edit, Sequence};

/// A picture at most this big opens as pixel art, px.
pub const TINY: u32 = 128;

/// Biggest pixel pen, px.
pub const PEN_MAX: u32 = 64;

/// What the pixel pen puts down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    /// The color.
    #[default]
    Paint,
    /// What's there, a step lighter and warmer.
    Lighten,
    /// What's there, a step darker and cooler.
    Darken,
    /// The color on a checkered pattern, denser with more pressure.
    Dither,
}

impl Ink {
    pub const ALL: [Ink; 4] = [Ink::Paint, Ink::Lighten, Ink::Darken, Ink::Dither];

    pub fn name(self) -> &'static str {
        match self {
            Ink::Paint => "paint",
            Ink::Lighten => "lighten",
            Ink::Darken => "darken",
            Ink::Dither => "dither",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Ink::Paint => "Pixel Pen",
            Ink::Lighten => "Lighten",
            Ink::Darken => "Darken",
            Ink::Dither => "Dither",
        }
    }

    pub fn parse(s: &str) -> Option<Ink> {
        Ink::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }
}

/// The pixel pen's settings (its color and opacity are the brush's).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PixelPen {
    /// Side of the tip, px.
    pub size: u32,
    /// A round tip instead of a square one.
    pub round: bool,
    /// Pixel-perfect: a 1 px line has no doubled corners.
    pub perfect: bool,
    pub ink: Ink,
    /// How far one stroke of Lighten or Darken goes, percent.
    pub shade: f32,
    /// How much of the pattern Dither covers, percent.
    pub density: f32,
    /// Pen pressure changes the size (with Dither: the density) and opacity, as `press` says.
    pub pressure: bool,
    pub press: crate::paint::Press,
    /// Tile mode: what leaves one side comes in at the other, for seamless patterns.
    pub tile: bool,
    /// The Fill tool's options on a pixel canvas.
    pub fill: FillOptions,
}

impl Default for PixelPen {
    fn default() -> Self {
        PixelPen { size: 1, round: false, perfect: true, ink: Ink::Paint, shade: 12.0, density: 50.0, pressure: true, press: Default::default(), tile: false, fill: FillOptions { tolerance: 0.0, ..FillOptions::default() } }
    }
}

impl PixelPen {
    pub(crate) fn is_default(&self) -> bool {
        *self == PixelPen::default()
    }

    /// Side of the tip at `pressure` (0..1).
    pub fn size_at(&self, pressure: f32) -> u32 {
        let s = self.size.clamp(1, PEN_MAX);
        if self.pressure && self.ink != Ink::Dither { ((s as f32 * self.press.size_at(pressure)).round() as u32).clamp(1, s) } else { s }
    }
}

/// The pixel a tip of `size` stands on with the pen at (x, y).
fn cell(x: f32, y: f32, size: u32) -> [i32; 2] {
    let k = if size % 2 == 0 { 0.5 } else { 0.0 };
    [(x - k).floor() as i32, (y - k).floor() as i32]
}

/// The box of pixels (x0, y0, x1, y1) under a tip of `size` with the pen at (x, y).
pub fn tip_box(x: f32, y: f32, size: u32) -> [i32; 4] {
    let ([cx, cy], s) = (cell(x, y, size), size as i32);
    let k = (s - 1) / 2;
    [cx - k, cy - k, cx - k + s, cy - k + s]
}

/// Threshold (0..1) of the 4×4 ordered dither at a pixel; half of it is a checkerboard.
pub fn bayer(x: i32, y: i32) -> f32 {
    const M: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    (M[y.rem_euclid(4) as usize][x.rem_euclid(4) as usize] as f32 + 0.5) / 16.0
}

/// A pixel pen on its way along a stroke.
pub(crate) struct Trail {
    pen: PixelPen,
    last: Option<([i32; 2], f32)>,
    /// The latest steps, and the pixels each touched, while corners can still be undone.
    path: Vec<([i32; 2], Vec<(i32, i32)>)>,
    /// How many steps touched each pixel.
    count: HashMap<(i32, i32), u32>,
}

impl Trail {
    pub(crate) fn new(pen: PixelPen) -> Self {
        Trail { pen, last: None, path: Vec::new(), count: HashMap::new() }
    }
}

/// The pen moves to `p`, over every pixel on the way.
pub(crate) fn add(s: &mut Stroke, out: &mut Raster, p: Point) {
    let Some(mut t) = s.pixels.take() else { return };
    let to = cell(p.x, p.y, t.pen.size_at(p.pressure));
    match t.last {
        None => step(s, &mut t, out, to, p.pressure),
        Some((from, was)) => {
            let cells = line(from, to);
            let n = cells.len().max(2) - 1;
            for (i, c) in cells.into_iter().enumerate().skip(1) {
                step(s, &mut t, out, c, was + (p.pressure - was) * i as f32 / n as f32);
            }
        }
    }
    t.last = Some((to, p.pressure));
    s.pixels = Some(t);
}

fn step(s: &mut Stroke, t: &mut Trail, out: &mut Raster, at: [i32; 2], pressure: f32) {
    let size = t.pen.size_at(pressure);
    let touched = stamp(s, t, out, at, size, pressure);
    if !t.pen.perfect || size != 1 {
        t.path.clear();
        return;
    }
    t.path.push((at, touched));
    if let [.., (a, _), (b, _), (c, _)] = &t.path[..] {
        let beside = |p: &[i32; 2], q: &[i32; 2]| (p[0] - q[0]).abs() + (p[1] - q[1]).abs() == 1;
        if beside(a, b) && beside(b, c) && a[0] != c[0] && a[1] != c[1] {
            // An L: its corner goes back to how it was.
            let i = t.path.len() - 2;
            for q in t.path.remove(i).1 {
                if let Some(n) = t.count.get_mut(&q) {
                    *n -= 1;
                    if *n == 0 {
                        t.count.remove(&q);
                        let was = s.base.pixel(q.0, q.1);
                        put(s, out, q, was);
                    }
                }
            }
        }
    }
    if t.path.len() > 2 {
        t.path.remove(0);
    }
}

/// The tip put down at `at` and at its symmetry copies. Returns the pixels touched.
fn stamp(s: &mut Stroke, t: &mut Trail, out: &mut Raster, at: [i32; 2], size: u32, pressure: f32) -> Vec<(i32, i32)> {
    let half = if size % 2 == 0 { 1.0 } else { 0.5 };
    let r = size as f32 / 2.0;
    let mut touched = Vec::new();
    for i in 0..s.pens.len() {
        let (cx, cy) = place(&s.pens[i].0, at[0] as f32 + half, at[1] as f32 + half);
        let (x0, y0) = ((cx - r).round() as i32, (cy - r).round() as i32);
        for dy in 0..size as i32 {
            for dx in 0..size as i32 {
                if t.pen.round && size > 2 && (dx as f32 + 0.5 - r).hypot(dy as f32 + 0.5 - r) > r {
                    continue;
                }
                let (mut x, mut y) = (x0 + dx, y0 + dy);
                if t.pen.tile {
                    (x, y) = (x.rem_euclid(s.w.max(1)), y.rem_euclid(s.h.max(1)));
                } else if x < 0 || y < 0 || x >= s.w || y >= s.h {
                    continue;
                }
                if t.pen.ink == Ink::Dither && s.spec.op == PaintOp::Paint {
                    let d = t.pen.density / 100.0 * if t.pen.pressure { t.pen.press.size_at(pressure) } else { 1.0 };
                    if d <= bayer(x, y) {
                        continue;
                    }
                }
                let n = t.count.entry((x, y)).or_insert(0);
                *n += 1;
                if *n == 1 {
                    let v = inked(s, &t.pen, x, y, pressure);
                    put(s, out, (x, y), v);
                }
                touched.push((x, y));
            }
        }
    }
    touched
}

/// What the pen makes of the pixel at (x, y), pressed by `pressure`.
fn inked(s: &Stroke, pen: &PixelPen, x: i32, y: i32, pressure: f32) -> [u8; 4] {
    let o = s.base.pixel(x, y);
    let k = s.spec.opacity.clamp(0.0, 1.0) * if pen.pressure { pen.press.opacity_at(pressure) } else { 1.0 };
    let n = match s.spec.op {
        PaintOp::Erase => o.map(|v| (v as f32 * (1.0 - k)).round() as u8),
        PaintOp::Clone => match &s.source {
            Some((r, by)) => over(o, r.pixel(x + by[0], y + by[1]).map(|v| v as f32 * k)),
            None => o,
        },
        _ => match pen.ink {
            Ink::Lighten => shaded(o, pen.shade / 100.0 * k),
            Ink::Darken => shaded(o, -pen.shade / 100.0 * k),
            Ink::Paint | Ink::Dither => over(o, premultiplied(s.spec.color).map(|v| v * k)),
        },
    };
    s.limit.as_ref().map_or(n, |l| l.held(o, n, x, y))
}

fn put(s: &mut Stroke, out: &mut Raster, (x, y): (i32, i32), v: [u8; 4]) {
    if out.pixel(x, y) != v {
        out.put_pixel(x, y, v);
        s.dirty.insert((x.div_euclid(TILE), y.div_euclid(TILE)));
    }
}

fn premultiplied(c: [u8; 4]) -> [f32; 4] {
    let a = c[3] as f32 / 255.0;
    [c[0] as f32 * a, c[1] as f32 * a, c[2] as f32 * a, c[3] as f32]
}

/// `top` (premultiplied, 0..255) over `under`.
fn over(under: [u8; 4], top: [f32; 4]) -> [u8; 4] {
    let k = 1.0 - top[3] / 255.0;
    std::array::from_fn(|c| (top[c] + under[c] as f32 * k).round().clamp(0.0, 255.0) as u8)
}

/// A pixel `by` (-1..1) lighter or darker. Lights lean to yellow and shadows to blue, the
/// way pixel artists shade.
pub fn shaded(p: [u8; 4], by: f32) -> [u8; 4] {
    if p[3] == 0 || by == 0.0 {
        return p;
    }
    let a = p[3] as f32;
    let (mut h, s, l) = to_hsl([0, 1, 2].map(|k| p[k] as f32 / a));
    if s > 0.02 {
        let to = if by > 0.0 { 1.0 / 6.0 } else { 2.0 / 3.0 };
        let away = (to - h + 0.5).rem_euclid(1.0) - 0.5;
        h = (h + away.clamp(-by.abs() * 0.3, by.abs() * 0.3)).rem_euclid(1.0);
    }
    let c = from_hsl(h, s, (l + by).clamp(0.0, 1.0));
    [(c[0] * a).round() as u8, (c[1] * a).round() as u8, (c[2] * a).round() as u8, p[3]]
}

/// Hue, saturation and lightness (0..1 each) of a color.
pub fn to_hsl(c: [f32; 3]) -> (f32, f32, f32) {
    let (x, n) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let (l, d) = ((x + n) / 2.0, x - n);
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
    let h = if x == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.0) } else if x == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 };
    (h / 6.0, s, l)
}

pub fn from_hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let f = |n: f32| {
        let k = (n + h * 12.0).rem_euclid(12.0);
        l - c / 2.0 * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// The pixels of a straight line, both ends included.
pub fn line(a: [i32; 2], b: [i32; 2]) -> Vec<[i32; 2]> {
    let (dx, dy) = ((b[0] - a[0]).abs(), -(b[1] - a[1]).abs());
    let (sx, sy) = ((b[0] - a[0]).signum(), (b[1] - a[1]).signum());
    let (mut x, mut y, mut e) = (a[0], a[1], dx + dy);
    let mut out = vec![a];
    while [x, y] != b {
        let e2 = 2 * e;
        if e2 >= dy {
            e += dy;
            x += sx;
        }
        if e2 <= dx {
            e += dx;
            y += sy;
        }
        out.push([x, y]);
    }
    out
}

// ---------------------------------------------------------------------------------
// Lines and shapes

/// What the Shape tool draws, from one corner (or end) to the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Figure {
    #[default]
    Line,
    Rectangle,
    Ellipse,
}

impl Figure {
    pub(crate) fn is_default(&self) -> bool {
        *self == Figure::default()
    }

    pub const ALL: [Figure; 3] = [Figure::Line, Figure::Rectangle, Figure::Ellipse];

    pub fn name(self) -> &'static str {
        match self {
            Figure::Line => "line",
            Figure::Rectangle => "rectangle",
            Figure::Ellipse => "ellipse",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Figure::Line => "Line",
            Figure::Rectangle => "Rectangle",
            Figure::Ellipse => "Ellipse",
        }
    }

    pub fn parse(s: &str) -> Option<Figure> {
        Figure::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }

    /// `b` moved so the figure is even: a square, a circle, or a line at a multiple of 45°.
    pub fn even(self, a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let s = dx.abs().max(dy.abs());
        if self == Figure::Line {
            if dx.abs() > 2.4 * dy.abs() {
                return [b[0], a[1]];
            }
            if dy.abs() > 2.4 * dx.abs() {
                return [a[0], b[1]];
            }
        }
        [a[0] + s * dx.signum(), a[1] + s * dy.signum()]
    }
}

/// Draws a figure with `s`'s brush: its outline, or `filled` with the color.
pub fn figure(s: &mut Stroke, out: &mut Raster, kind: Figure, a: [f32; 2], b: [f32; 2], filled: bool) {
    if ![a, b].iter().flatten().all(|v| v.is_finite()) {
        return;
    }
    let filled = filled && kind != Figure::Line;
    if let Some(mut t) = s.pixels.take() {
        let (a, b) = (a.map(|v| v.floor() as i32), b.map(|v| v.floor() as i32));
        // Far outside the canvas there's nothing to draw.
        let lim = [s.w, s.h];
        let [a, b] = [a, b].map(|p| [0, 1].map(|k| p[k].clamp(-4 * lim[k].max(64), 5 * lim[k].max(64))));
        let size = if filled { 1 } else { t.pen.size_at(1.0) };
        for c in cells(kind, a, b, filled) {
            stamp(s, &mut t, out, c, size, 1.0);
        }
        s.pixels = Some(t);
        return;
    }
    let at = |x: f32, y: f32| Point { x, y, pressure: 1.0 };
    let pts: Vec<Point> = match kind {
        Figure::Line => vec![at(a[0], a[1]), at(b[0], b[1])],
        Figure::Rectangle => [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]], [a[0], a[1]]].map(|p| at(p[0], p[1])).to_vec(),
        Figure::Ellipse => {
            let (c, r) = ([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], [(b[0] - a[0]) / 2.0, (b[1] - a[1]) / 2.0]);
            let n = (r[0].abs().max(r[1].abs()).sqrt() * 10.0).clamp(32.0, 720.0) as usize;
            (0..=n).map(|i| i as f32 / n as f32 * std::f32::consts::TAU).map(|t| at(c[0] + r[0] * t.cos(), c[1] + r[1] * t.sin())).collect()
        }
    };
    if filled {
        let ring: Vec<[f32; 2]> = pts[..pts.len() - 1].iter().map(|p| [p.x, p.y]).collect();
        for i in 0..s.pens.len() {
            let m = s.pens[i].0;
            let ring: Vec<[f32; 2]> = ring.iter().map(|p| place(&m, p[0], p[1])).map(|p| [p.0, p.1]).collect();
            let sel = crate::Selection::polygon(s.w as u32, s.h as u32, &ring);
            s.fill_area(out, &sel);
        }
        return;
    }
    for p in pts {
        s.add(out, p);
    }
    s.finish(out);
}

/// The pixels of a figure between two corners (both included).
fn cells(kind: Figure, a: [i32; 2], b: [i32; 2], filled: bool) -> Vec<[i32; 2]> {
    if kind == Figure::Line {
        return line(a, b);
    }
    let (x0, x1, y0, y1) = (a[0].min(b[0]), a[0].max(b[0]), a[1].min(b[1]), a[1].max(b[1]));
    let c = [(x0 + x1 + 1) as f32 / 2.0, (y0 + y1 + 1) as f32 / 2.0];
    let r = [(x1 - x0 + 1) as f32 / 2.0, (y1 - y0 + 1) as f32 / 2.0];
    let inside = |x: i32, y: i32| {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        kind == Figure::Rectangle || r[0] <= 1.0 || r[1] <= 1.0 || ((x as f32 + 0.5 - c[0]) / r[0]).powi(2) + ((y as f32 + 0.5 - c[1]) / r[1]).powi(2) <= 1.0
    };
    let mut out = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            if inside(x, y) && (filled || !(inside(x - 1, y) && inside(x + 1, y) && inside(x, y - 1) && inside(x, y + 1))) {
                out.push([x, y]);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------
// Gradients

/// A color fading into another between two points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gradient {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Straight RGBA at each end.
    pub start: [u8; 4],
    pub end: [u8; 4],
    /// Out from `from` in a circle, instead of straight across.
    pub radial: bool,
    /// Only the two colors, mixed as a pattern (pixel art).
    pub dither: bool,
}

/// `base` with the gradient over it, where `limit` allows.
pub fn gradient(base: &Raster, w: u32, h: u32, g: &Gradient, limit: Option<&PaintLimit>) -> Raster {
    let (dx, dy) = (g.to[0] - g.from[0], g.to[1] - g.from[1]);
    let len2 = (dx * dx + dy * dy).max(1e-3);
    let (a, b) = (premultiplied(g.start), premultiplied(g.end));
    let mut f = Flat::new([0, 0, w as i32, h as i32]);
    for (i, p) in f.px.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i as u32 % w.max(1)) as i32, (i as u32 / w.max(1)) as i32);
        let (px, py) = (x as f32 + 0.5 - g.from[0], y as f32 + 0.5 - g.from[1]);
        let mut t = if g.radial { ((px * px + py * py) / len2).sqrt() } else { (px * dx + py * dy) / len2 }.clamp(0.0, 1.0);
        if g.dither {
            t = if t > bayer(x, y) { 1.0 } else { 0.0 };
        }
        for k in 0..4 {
            p[k] = (a[k] + (b[k] - a[k]) * t).round() as u8;
        }
    }
    let mut out = base.under(&f.to_raster());
    if let Some(l) = limit {
        crate::paint::limit_change(base, &mut out, l);
    }
    out
}

// ---------------------------------------------------------------------------------
// Exact pixels

/// Every pixel fully there or not at all, in its own color.
pub fn hardened(r: &Raster) -> Raster {
    each_pixel(r, |_, _, p| if p[3] < 128 { [0; 4] } else { opaque(p) })
}

fn opaque(p: [u8; 4]) -> [u8; 4] {
    let a = p[3].max(1) as u32;
    let c = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
    [c(p[0]), c(p[1]), c(p[2]), 255]
}

fn each_pixel(r: &Raster, f: impl Fn(i32, i32, [u8; 4]) -> [u8; 4]) -> Raster {
    let mut out = Raster::default();
    for ((tx, ty), t) in r.tiles() {
        let mut px = t.px().to_vec();
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            if p[3] > 0 {
                let v = f(tx * TILE + i as i32 % TILE, ty * TILE + i as i32 / TILE, [p[0], p[1], p[2], p[3]]);
                p.copy_from_slice(&v);
            }
        }
        out.put_tile((tx, ty), px);
    }
    out.prune();
    out
}

/// The pixels in `rect` taken from `r` through `from` (canvas point → point on `r`), with
/// no blending.
pub(crate) fn nearest(r: &Raster, rect: [i32; 4], from: impl Fn(f32, f32) -> (f32, f32)) -> Raster {
    let mut f = Flat::new(rect);
    let src = match r.bounds() {
        Some(b) => Flat::of(r, b.map(|v| v as i32)),
        None => return Raster::default(),
    };
    for y in rect[1]..rect[3] {
        for x in rect[0]..rect[2] {
            let (sx, sy) = from(x as f32 + 0.5, y as f32 + 0.5);
            f.put(x, y, src.get(sx.floor() as i32, sy.floor() as i32));
        }
    }
    f.to_raster()
}

/// `r` with the colors its soft copies (`soft`) are nearest to: undoes blending.
pub(crate) fn snapped(soft: &Raster, r: &Raster) -> Raster {
    let mut colors: Vec<[u8; 3]> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (_, t) in r.tiles() {
        for p in t.px().chunks_exact(4).filter(|p| p[3] > 0) {
            let c = opaque([p[0], p[1], p[2], p[3]]);
            if colors.len() < 256 && seen.insert(c) {
                colors.push([c[0], c[1], c[2]]);
            }
        }
    }
    let near = Nearest::new(colors);
    let near = std::cell::RefCell::new(near);
    each_pixel(&hardened(soft), |_, _, p| near.borrow_mut().of(p))
}

/// The area a fill colors on a pixel canvas, with exact edges. See [`FillOptions::fill`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn fill(base: &Raster, looks: &Raster, w: u32, h: u32, x: i32, y: i32, color: [u8; 4], o: &FillOptions) -> Option<Raster> {
    let tolerance = (o.tolerance / 100.0).clamp(0.0, 1.0);
    let (iw, ih) = (w as i32, h as i32);
    if x < 0 || y < 0 || x >= iw || y >= ih {
        return None;
    }
    let inside: Vec<bool> = if o.similar {
        let seed = looks.pixel(x, y);
        let flat = Flat::of(looks, [0, 0, iw, ih]);
        flat.px.chunks_exact(4).map(|p| (0..4).all(|k| p[k].abs_diff(seed[k]) as f32 <= tolerance * 255.0)).collect()
    } else {
        crate::paint::flood(looks, iw, ih, x, y, tolerance, o.gap.min(crate::drawing::GAP_MAX) as i32)?
    };
    let mut f = Flat::of(base, [0, 0, iw, ih]);
    let c = premultiplied(color);
    for (p, _) in f.px.chunks_exact_mut(4).zip(inside).filter(|(_, i)| *i) {
        let v = over([p[0], p[1], p[2], p[3]], c);
        p.copy_from_slice(&v);
    }
    let mut out = base.clone();
    out.put_flat(&f);
    out.prune();
    Some(out)
}

/// A picture (4 bytes a pixel) `k` times as big, every pixel a sharp square.
pub fn enlarged(px: &[u8], w: u32, h: u32, k: u32) -> (Vec<u8>, u32, u32) {
    if k <= 1 {
        return (px.to_vec(), w, h);
    }
    let mut out = Vec::with_capacity(px.len() * (k * k) as usize);
    for row in px.chunks_exact(w.max(1) as usize * 4) {
        let wide: Vec<u8> = row.chunks_exact(4).flat_map(|p| std::iter::repeat_n(p, k as usize).flatten().copied()).collect();
        for _ in 0..k {
            out.extend_from_slice(&wide);
        }
    }
    (out, w * k, h * k)
}

// ---------------------------------------------------------------------------------
// Outline and colors

/// `r` with a `size` px line around what's drawn, under it. `corners` closes diagonals too.
pub fn outlined(r: &Raster, w: u32, h: u32, size: u32, color: [u8; 4], corners: bool) -> Raster {
    let Some(b) = r.bounds() else { return r.clone() };
    let s = size.max(1) as i32;
    let rect = [(b[0] as i32 - s).max(0), (b[1] as i32 - s).max(0), (b[2] as i32 + s).min(w as i32), (b[3] as i32 + s).min(h as i32)];
    let flat = Flat::of(r, rect);
    let (iw, ih) = ((rect[2] - rect[0]).max(0), (rect[3] - rect[1]).max(0));
    let mut on: Vec<bool> = flat.px.chunks_exact(4).map(|p| p[3] >= 128).collect();
    let was = on.clone();
    for _ in 0..s {
        let now = on.clone();
        let at = |x: i32, y: i32| x >= 0 && y >= 0 && x < iw && y < ih && now[(y * iw + x) as usize];
        for y in 0..ih {
            for x in 0..iw {
                let i = (y * iw + x) as usize;
                on[i] = now[i] || at(x - 1, y) || at(x + 1, y) || at(x, y - 1) || at(x, y + 1) || (corners && (at(x - 1, y - 1) || at(x + 1, y - 1) || at(x - 1, y + 1) || at(x + 1, y + 1)));
            }
        }
    }
    let c = premultiplied(color);
    let mut line = Flat::new(rect);
    for (i, p) in line.px.chunks_exact_mut(4).enumerate() {
        // Soft edges get the line behind them.
        if on[i] && (!was[i] || flat.px[i * 4 + 3] < 255) {
            for k in 0..4 {
                p[k] = c[k].round() as u8;
            }
        }
    }
    line.to_raster().under(r)
}

/// Finds the closest of a few colors, remembering the answers.
struct Nearest {
    colors: Vec<[u8; 3]>,
    known: HashMap<[u8; 3], [u8; 3]>,
}

impl Nearest {
    fn new(colors: Vec<[u8; 3]>) -> Self {
        Nearest { colors, known: HashMap::new() }
    }

    /// Keeps the alpha of `p`, which is not premultiplied by it (opaque pixels).
    fn of(&mut self, p: [u8; 4]) -> [u8; 4] {
        let c = [p[0], p[1], p[2]];
        let n = *self.known.entry(c).or_insert_with(|| {
            // Eyes notice green most, then red.
            let far = |o: &&[u8; 3]| (0..3).map(|k| [3, 6, 2][k] * (o[k] as i32 - c[k] as i32).pow(2)).sum::<i32>();
            self.colors.iter().min_by_key(far).copied().unwrap_or(c)
        });
        [n[0], n[1], n[2], p[3]]
    }
}

/// The `n` colors that suit `r` best (all of them if it has no more).
pub fn main_colors(r: &Raster, n: usize) -> Vec<[u8; 3]> {
    let mut count: HashMap<[u8; 3], u32> = HashMap::new();
    for (_, t) in r.tiles() {
        for p in t.px().chunks_exact(4).filter(|p| p[3] >= 128) {
            let c = opaque([p[0], p[1], p[2], p[3]]);
            *count.entry([c[0], c[1], c[2]]).or_default() += 1;
        }
    }
    let mut all: Vec<([u8; 3], u32)> = count.into_iter().collect();
    all.sort_unstable();
    let n = n.max(1);
    if all.len() <= n {
        return all.into_iter().map(|c| c.0).collect();
    }
    // Boxes of colors, the one spread widest split at its middle until there are enough.
    let spread = |b: &[([u8; 3], u32)]| -> (usize, u64) {
        let (k, wide) = (0..3)
            .map(|k| (k, b.iter().map(|c| c.0[k]).max().unwrap_or(0) - b.iter().map(|c| c.0[k]).min().unwrap_or(0)))
            .max_by_key(|v| v.1)
            .expect("three channels");
        let many: u64 = b.iter().map(|c| c.1 as u64).sum();
        (k, (wide as u64).pow(2) * ((many as f64).sqrt() as u64 + 1))
    };
    let mut boxes = vec![all];
    while boxes.len() < n {
        let Some((i, (k, score))) = boxes.iter().map(|b| spread(b)).enumerate().max_by_key(|v| v.1.1) else { break };
        if score == 0 {
            break;
        }
        let mut b = boxes.swap_remove(i);
        b.sort_by_key(|c| c.0[k]);
        let mean = b.iter().map(|c| c.0[k] as u64 * c.1 as u64).sum::<u64>() / b.iter().map(|c| c.1 as u64).sum::<u64>().max(1);
        let at = b.partition_point(|c| c.0[k] as u64 <= mean).clamp(1, b.len() - 1);
        let rest = b.split_off(at);
        boxes.push(b);
        boxes.push(rest);
    }
    let mut out: Vec<[u8; 3]> = boxes
        .iter()
        .map(|b| {
            let many = b.iter().map(|c| c.1 as u64).sum::<u64>().max(1);
            [0, 1, 2].map(|k| ((b.iter().map(|c| c.0[k] as u64 * c.1 as u64).sum::<u64>() + many / 2) / many) as u8)
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The two colors of `palette` that look most like `c` when mixed as a pattern, the darker
/// first, and how much of the lighter it takes (0..1). Colors far apart make a rough pattern,
/// so they are used only when nothing closer comes near.
fn mix_of(c: [u8; 3], palette: &[[u8; 3]]) -> ([u8; 3], [u8; 3], f32) {
    let far = |a: [f32; 3], b: [f32; 3]| 0.3 * (a[0] - b[0]).powi(2) + 0.59 * (a[1] - b[1]).powi(2) + 0.11 * (a[2] - b[2]).powi(2);
    let f = |c: [u8; 3]| c.map(f32::from);
    let c = f(c);
    // The closest ones are enough, and quick to go through.
    let mut palette = palette.to_vec();
    palette.sort_by(|a, b| far(f(*a), c).total_cmp(&far(f(*b), c)));
    palette.truncate(16);
    let mut best = (f32::MAX, palette[0], palette[0], 0.0);
    for (i, &a) in palette.iter().enumerate() {
        for &b in &palette[i..] {
            let (p, q) = (f(a), f(b));
            let len = far(p, q);
            // Where `c` falls on the line between them.
            let k = if len > 0.0 { ((far(c, p) - far(c, q)) / len * 0.5 + 0.5).clamp(0.0, 1.0) } else { 0.0 };
            let m = std::array::from_fn(|n| p[n] + (q[n] - p[n]) * k);
            let off = far(c, m) + 0.12 * len * (k * (1.0 - k)).sqrt();
            if off < best.0 {
                best = (off, a, b, k);
            }
        }
    }
    let (_, a, b, k) = best;
    let luma = |c: [u8; 3]| c[0] as u32 * 30 + c[1] as u32 * 59 + c[2] as u32 * 11;
    if luma(a) <= luma(b) { (a, b, k) } else { (b, a, 1.0 - k) }
}

/// `r` in at most `n` colors; `dither` mixes them as a pattern where a color is missing.
pub fn reduced(r: &Raster, n: usize, dither: bool) -> Raster {
    recolored(r, main_colors(r, n), dither)
}

/// `r` in only these colors.
pub fn recolored(r: &Raster, colors: Vec<[u8; 3]>, dither: bool) -> Raster {
    if colors.is_empty() {
        return r.clone();
    }
    let mixes = std::cell::RefCell::new(HashMap::<[u8; 3], ([u8; 3], [u8; 3], f32)>::new());
    let palette = colors.clone();
    let near = std::cell::RefCell::new(Nearest::new(colors));
    each_pixel(r, |x, y, p| {
        let c = opaque(p);
        let c = if dither {
            // Close colors share a mix, so few have to be worked out.
            let (dark, light, k) = *mixes.borrow_mut().entry([c[0] & 0xfc, c[1] & 0xfc, c[2] & 0xfc]).or_insert_with(|| mix_of([c[0], c[1], c[2]], &palette));
            let m = if bayer(x, y) < k { light } else { dark };
            [m[0], m[1], m[2], 255]
        } else {
            near.borrow_mut().of(c)
        };
        let a = p[3] as u32;
        [((c[0] as u32 * a + 127) / 255) as u8, ((c[1] as u32 * a + 127) / 255) as u8, ((c[2] as u32 * a + 127) / 255) as u8, p[3]]
    })
}

/// Turns a picture into pixel art `width` px wide in `colors` colors: one undo step that
/// flattens its layers, shrinks the canvas and switches it to pixel art. It is for the
/// pixel art canvas ([`crate::Project::ensure_canvas`]), so the picture itself stays.
pub fn from_picture(seq: &Sequence, width: u32, colors: usize, dither: bool) -> Result<Edit, String> {
    let (w, h) = (seq.width, seq.height);
    if !(1..=1024).contains(&width) {
        return Err("pixel art is 1-1024 px wide".into());
    }
    if width > w {
        return Err(format!("the picture is only {w} px wide"));
    }
    let nh = ((h as f64 * width as f64 / w as f64).round() as u32).max(1);
    let mut d = seq.drawing.clone();
    d.ensure_started();
    let src = Flat::of(&d.flattened(0, w, h), [0, 0, w as i32, h as i32]);
    let mut f = Flat::new([0, 0, width as i32, nh as i32]);
    for y in 0..nh {
        for x in 0..width {
            // The average of what each pixel covers.
            let (x0, x1) = ((x as u64 * w as u64 / width as u64) as i32, ((x + 1) as u64 * w as u64 / width as u64) as i32);
            let (y0, y1) = ((y as u64 * h as u64 / nh as u64) as i32, ((y + 1) as u64 * h as u64 / nh as u64) as i32);
            let mut sum = [0u64; 4];
            for sy in y0..y1.max(y0 + 1) {
                for sx in x0..x1.max(x0 + 1) {
                    let p = src.get(sx, sy);
                    (0..4).for_each(|k| sum[k] += p[k] as u64);
                }
            }
            let n = ((x1 - x0).max(1) * (y1 - y0).max(1)) as u64;
            f.put(x as i32, y as i32, sum.map(|v| ((v + n / 2) / n) as u8));
        }
    }
    let art = reduced(&hardened(&f.to_raster()), colors.clamp(2, 256), dither);
    let layer = d.flatten(w, h);
    d.frames[0].set_cel(layer, art);
    d.pixel_art = true;
    Ok(Edit::Batch(vec![Edit::SetDrawing(d), Edit::SetSequenceSettings { name: "Pixel Art".into(), width, height: nh, rate: seq.rate }]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::BrushSpec;
    use crate::{DrawState, DrawTool, Drawing, History};

    const RED: [u8; 4] = [220, 40, 40, 255];

    fn spec(op: PaintOp) -> BrushSpec {
        let d = DrawState { color: RED, ..DrawState::default() };
        BrushSpec { op, ..d.brush_spec(DrawTool::Brush).unwrap() }
    }

    fn drawn(base: &Raster, pen: PixelPen, op: PaintOp, pts: &[(f32, f32, f32)]) -> Raster {
        let mut out = base.clone();
        let mut s = Stroke::new(spec(op), base, 16, 16).with_pixels(Some(pen));
        for p in pts {
            s.add(&mut out, Point { x: p.0, y: p.1, pressure: p.2 });
        }
        s.finish(&mut out);
        out
    }

    /// The canvas as text: `#` where something is drawn.
    fn text(r: &Raster, w: i32, h: i32) -> Vec<String> {
        (0..h).map(|y| (0..w).map(|x| if r.pixel(x, y)[3] > 0 { '#' } else { '.' }).collect()).collect()
    }

    #[test]
    fn a_line_has_whole_pixels_and_no_doubled_corners() {
        let steps = [(0.5, 0.5, 1.0), (1.5, 0.5, 1.0), (1.5, 1.5, 1.0), (2.5, 1.5, 1.0), (2.5, 2.5, 1.0), (3.5, 3.5, 1.0)];
        let r = drawn(&Raster::default(), PixelPen::default(), PaintOp::Paint, &steps);
        assert_eq!(text(&r, 5, 4), ["#....", ".#...", "..#..", "...#."]);
        assert_eq!(r.pixel(2, 2), RED, "exactly the color");
        let r = drawn(&Raster::default(), PixelPen { perfect: false, ..PixelPen::default() }, PaintOp::Paint, &steps);
        assert_eq!(text(&r, 5, 4), ["##...", ".##..", "..#..", "...#."]);
        // A fast flick has no gaps.
        let r = drawn(&Raster::default(), PixelPen::default(), PaintOp::Paint, &[(0.5, 2.5, 1.0), (15.5, 2.5, 1.0)]);
        assert_eq!(text(&r, 16, 3)[2], "################");
    }

    #[test]
    fn size_follows_pressure_and_tiles_wrap() {
        let pen = PixelPen { size: 4, ..PixelPen::default() };
        let r = drawn(&Raster::default(), pen.clone(), PaintOp::Paint, &[(4.0, 4.0, 1.0)]);
        assert_eq!(r.bounds(), Some([2.0, 2.0, 6.0, 6.0]));
        assert_eq!(tip_box(4.0, 4.0, 4), [2, 2, 6, 6]);
        let r = drawn(&Raster::default(), pen.clone(), PaintOp::Paint, &[(4.5, 4.5, 0.3)]);
        assert_eq!(r.bounds(), Some([4.0, 4.0, 5.0, 5.0]), "a light touch is one pixel");
        let r = drawn(&Raster::default(), PixelPen { pressure: false, ..pen.clone() }, PaintOp::Paint, &[(4.0, 4.0, 0.3)]);
        assert_eq!(r.bounds(), Some([2.0, 2.0, 6.0, 6.0]));
        let r = drawn(&Raster::default(), PixelPen { tile: true, ..pen }, PaintOp::Paint, &[(0.0, 8.0, 1.0)]);
        assert!(r.pixel(15, 8)[3] == 255 && r.pixel(0, 8)[3] == 255, "it comes in at the other side");
    }

    #[test]
    fn symmetry_mirrors_exactly() {
        let mut out = Raster::default();
        let mut s = Stroke::new(spec(PaintOp::Paint), &out.clone(), 16, 16).with_copies(vec![[1.0, 0.0, 0.0, 0.0, 1.0, 0.0], [-1.0, 0.0, 16.0, 0.0, 1.0, 0.0]]).with_pixels(Some(PixelPen { size: 2, ..PixelPen::default() }));
        s.add(&mut out, Point { x: 3.2, y: 5.1, pressure: 1.0 });
        s.add(&mut out, Point { x: 5.7, y: 9.9, pressure: 1.0 });
        assert_eq!(out, out.mirrored(true, 16));
    }

    #[test]
    fn inks_shade_dither_and_erase() {
        let block = Raster::from_rgba(8, 8, &[100, 80, 160, 255].repeat(64), 0, 0);
        let all = [(4.0, 4.0, 1.0)];
        let pen = |ink| PixelPen { size: 8, pressure: false, ink, ..PixelPen::default() };
        let sum = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
        let light = drawn(&block, pen(Ink::Lighten), PaintOp::Paint, &all).pixel(3, 3);
        let dark = drawn(&block, pen(Ink::Darken), PaintOp::Paint, &all).pixel(3, 3);
        assert!(sum(light) > 340 && sum(dark) < 340 && light[3] == 255, "{light:?} {dark:?}");
        assert!(drawn(&Raster::default(), pen(Ink::Darken), PaintOp::Paint, &all).is_empty(), "nothing there to shade");
        let d = drawn(&Raster::default(), pen(Ink::Dither), PaintOp::Paint, &all);
        assert_eq!(text(&d, 4, 4), ["#.#.", ".#.#", "#.#.", ".#.#"]);
        let mut e = drawn(&block, pen(Ink::Paint), PaintOp::Erase, &all);
        e.prune();
        assert!(e.is_empty());
        // Alpha lock keeps the shape.
        let mut out = block.clone();
        let mut s = Stroke::new(spec(PaintOp::Paint), &block, 16, 16).with_limit(Some(PaintLimit { keep_alpha: true, ..Default::default() })).with_pixels(Some(PixelPen { size: 16, ..PixelPen::default() }));
        s.add(&mut out, Point { x: 8.0, y: 8.0, pressure: 1.0 });
        assert_eq!((out.pixel(3, 3), out.pixel(12, 3)[3]), (RED, 0));
    }

    #[test]
    fn figures_are_even_and_exact() {
        let fig = |kind, a, b, filled| {
            let mut out = Raster::default();
            let mut s = Stroke::new(spec(PaintOp::Paint), &Raster::default(), 16, 16).with_pixels(Some(PixelPen::default()));
            figure(&mut s, &mut out, kind, a, b, filled);
            out
        };
        assert_eq!(text(&fig(Figure::Rectangle, [0.5, 0.5], [3.5, 2.5], false), 5, 4), ["####.", "#..#.", "####.", "....."]);
        assert_eq!(text(&fig(Figure::Ellipse, [6.5, 5.5], [0.5, 0.5], true), 7, 6), text(&fig(Figure::Ellipse, [6.5, 5.5], [0.5, 0.5], true).mirrored(true, 7), 7, 6));
        let ring = fig(Figure::Ellipse, [0.5, 0.5], [6.5, 6.5], false);
        assert_eq!(text(&ring, 7, 7), ["..###..", ".#...#.", "#.....#", "#.....#", "#.....#", ".#...#.", "..###.."]);
        assert_eq!(Figure::Line.even([0.0, 0.0], [10.0, 2.0]), [10.0, 0.0]);
        assert_eq!(Figure::Ellipse.even([0.0, 0.0], [-10.0, 2.0]), [-10.0, 10.0]);
        // With a normal brush a filled figure has a soft edge.
        let mut out = Raster::default();
        let mut s = Stroke::new(spec(PaintOp::Paint), &out.clone(), 100, 100);
        figure(&mut s, &mut out, Figure::Ellipse, [10.0, 10.0], [90.0, 90.0], true);
        assert!(out.pixel(50, 50) == RED && out.pixel(12, 12)[3] == 0);
    }

    #[test]
    fn fills_stop_exactly_at_the_edge() {
        let mut d = Drawing { pixel_art: true, ..Drawing::starter() };
        let l = d.layers[0].id;
        // A red block, and a dot of the same red apart from it.
        let mut r = Raster::from_rgba(4, 4, &RED.repeat(16), 2, 2);
        r.put_pixel(10, 10, RED);
        d.frames[0].set_cel(l, r);
        let blue = [20, 40, 200, 255];
        let o = PixelPen::default().fill;
        let f = o.fill(&d, 0, l, 16, 16, 3, 3, blue, None).unwrap();
        assert_eq!((f.pixel(2, 2), f.pixel(1, 2), f.pixel(10, 10)), (blue, [0; 4], RED));
        let f = FillOptions { similar: true, ..o }.fill(&d, 0, l, 16, 16, 3, 3, blue, None).unwrap();
        assert_eq!((f.pixel(5, 5), f.pixel(10, 10)), (blue, blue), "every pixel of that color");
    }

    #[test]
    fn outline_gradient_and_fewer_colors() {
        let mut dot = Raster::default();
        dot.put_pixel(4, 4, RED);
        let o = outlined(&dot, 16, 16, 1, [0, 0, 0, 255], false);
        assert_eq!(text(&o, 8, 6)[3..], ["....#...", "...###..", "....#..."]);
        assert_eq!(o.pixel(4, 4), RED);
        assert_eq!(text(&outlined(&dot, 16, 16, 1, [0, 0, 0, 255], true), 8, 6)[3], "...###..");

        let g = Gradient { from: [0.0, 0.0], to: [16.0, 0.0], start: [0, 0, 0, 255], end: [255, 255, 255, 255], radial: false, dither: true };
        let r = gradient(&Raster::default(), 16, 16, &g, None);
        assert_eq!(main_colors(&r, 9).len(), 2, "only the two colors");
        let r = gradient(&Raster::default(), 16, 16, &Gradient { dither: false, ..g }, None);
        assert_eq!(main_colors(&r, 99).len(), 16);
        assert!(r.pixel(1, 5)[0] < 40 && r.pixel(14, 5)[0] > 215);
        assert!(main_colors(&reduced(&r, 4, false), 99).len() <= 4);
        assert!(main_colors(&reduced(&r, 4, true), 99).len() <= 4);
    }

    #[test]
    fn a_picture_becomes_pixel_art_in_one_step() {
        let mut s = Sequence::image("Image", 200, 101);
        s.drawing = Drawing::starter();
        let px: Vec<u8> = (0..200 * 101).flat_map(|i| [(i % 200) as u8, (i / 200) as u8, 90, 255]).collect();
        let l = s.drawing.layers[0].id;
        s.drawing.frames[0].set_cel(l, Raster::from_rgba(200, 101, &px, 0, 0));
        let was = s.clone();
        let mut hist = History::default();
        let e = from_picture(&s, 25, 8, false).unwrap();
        hist.apply(&mut s, &e).unwrap();
        assert_eq!((s.width, s.height, s.drawing.pixel_art), (25, 13, true));
        let r = s.drawing.frames[0].cel(s.drawing.layers[0].id).unwrap();
        assert!(main_colors(r, 99).len() <= 8 && r.pixel(24, 12)[3] == 255);
        assert!(hist.undo(&mut s));
        assert_eq!(s, was);
        assert!(from_picture(&s, 4000, 8, false).is_err());
    }

    #[test]
    fn enlarging_keeps_squares() {
        let (px, w, h) = enlarged(&[1, 1, 1, 1, 2, 2, 2, 2], 2, 1, 2);
        assert_eq!((w, h, px), (4, 2, [1u8, 1, 2, 2, 1, 1, 2, 2].iter().flat_map(|v| [*v; 4]).collect()));
    }

    #[test]
    fn dithering_mixes_only_colors_close_to_the_picture() {
        // Blue to sand, with a green in the palette that belongs elsewhere.
        let sky = gradient(&Raster::default(), 8, 64, &Gradient { from: [0.0, 0.0], to: [0.0, 64.0], start: [52, 92, 150, 255], end: [250, 206, 160, 255], radial: false, dither: false }, None);
        let palette = vec![[52, 92, 150], [150, 150, 155], [250, 206, 160], [46, 74, 66], [255, 240, 200]];
        let out = recolored(&sky, palette.clone(), true);
        let mut used: Vec<[u8; 4]> = (0..64).flat_map(|y| (0..8).map(move |x| (x, y))).map(|(x, y)| out.pixel(x, y)).collect();
        used.sort();
        used.dedup();
        assert_eq!(used.len(), 3, "only the sky's colors: {used:?}");
        let light = |y: i32| (0..8).map(|x| out.pixel(x, y)[0] as i32).sum::<i32>() / 8;
        assert!(light(1) < 60 && (light(32) - 151).abs() < 40 && light(62) > 240);
        assert_eq!(recolored(&out, palette, true), out, "colors of the palette stay as they are");
    }
}
