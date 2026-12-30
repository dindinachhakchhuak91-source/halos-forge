//! Text drawn onto a layer.

use ab_glyph::{Font, FontVec, ScaleFont, point};
use halos_core::paint::{Flat, Raster};

/// How text looks.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLook {
    /// A family from the font list, or a font file.
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    /// Height of a line of letters, px.
    pub size: f32,
    pub color: [u8; 4],
    /// 0 left, 0.5 centered, 1 right.
    pub align: f32,
    /// Distance between lines, in line heights.
    pub leading: f32,
}

impl Default for TextLook {
    fn default() -> Self {
        TextLook { font: "Segoe UI".into(), bold: false, italic: false, size: 120.0, color: [20, 20, 20, 255], align: 0.0, leading: 1.0 }
    }
}

/// `text` as paint. (x, y) is the top of the first line, at its left end, middle or right
/// end as `align` says.
pub fn draw(text: &str, look: &TextLook, x: f32, y: f32) -> Result<Raster, String> {
    if text.trim().is_empty() {
        return Err("the text is empty".into());
    }
    if text.chars().count() > 2000 {
        return Err("at most 2000 characters".into());
    }
    if !(4.0..=2000.0).contains(&look.size) {
        return Err("text size is 4-2000 px".into());
    }
    let name = halos_core::fonts::check(&look.font)?;
    let file = halos_core::fonts::face_file(&name, look.bold, look.italic).ok_or_else(|| format!("font {name} isn't installed"))?;
    let bytes = std::fs::read(&file).map_err(|e| format!("can't read {}: {e}", file.display()))?;
    let font = FontVec::try_from_vec(bytes).map_err(|_| format!("{} isn't a font that can be used", file.display()))?;
    let f = font.as_scaled(look.size);
    let step = (f.height() + f.line_gap()) * look.leading.clamp(0.3, 5.0);

    let mut glyphs = Vec::new();
    let mut area: Option<[f32; 4]> = None;
    for (i, line) in text.lines().enumerate() {
        let mut width = 0.0;
        let mut last = None;
        let mut row = Vec::new();
        for c in line.chars() {
            let id = f.glyph_id(c);
            if let Some(l) = last {
                width += f.kern(l, id);
            }
            row.push((id, width));
            width += f.h_advance(id);
            last = Some(id);
        }
        let base = y + f.ascent() + step * i as f32;
        for (id, at) in row {
            if let Some(o) = font.outline_glyph(id.with_scale_and_position(look.size, point(x - width * look.align + at, base))) {
                let b = o.px_bounds();
                let b = [b.min.x, b.min.y, b.max.x, b.max.y];
                area = Some(area.map_or(b, |a| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]));
                glyphs.push(o);
            }
        }
    }
    let Some(a) = area else { return Err("the font has no letters for this text".into()) };
    if (a[2] - a[0]) * (a[3] - a[1]) > 100_000_000.0 {
        return Err("the text is too big: use a smaller size or shorter lines".into());
    }
    let mut out = Flat::new([a[0].floor() as i32, a[1].floor() as i32, a[2].ceil() as i32, a[3].ceil() as i32]);
    let ca = look.color[3] as f32 / 255.0;
    for g in glyphs {
        let b = g.px_bounds();
        let (ox, oy) = (b.min.x as i32, b.min.y as i32);
        g.draw(|gx, gy, cover| {
            let (px, py) = (ox + gx as i32, oy + gy as i32);
            let a = cover.clamp(0.0, 1.0) * ca;
            let under = out.get(px, py);
            // Letters that touch don't double up.
            if a * 255.0 > under[3] as f32 {
                out.put(px, py, [look.color[0] as f32 * a, look.color[1] as f32 * a, look.color[2] as f32 * a, 255.0 * a].map(|v| v.round() as u8));
            }
        });
    }
    Ok(out.to_raster())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_painted_where_asked() {
        let Some(font) = halos_core::fonts::installed().first().map(|f| f.to_string()) else { return };
        let look = TextLook { font, size: 60.0, color: [200, 0, 0, 255], ..Default::default() };
        let one = draw("Hi", &look, 100.0, 50.0).unwrap().bounds().unwrap();
        assert!(one[0] >= 98.0 && one[0] < 112.0 && one[1] >= 50.0 && one[3] < 115.0, "{one:?}");
        let mid = draw("Hi", &TextLook { align: 0.5, ..look.clone() }, 100.0, 50.0).unwrap().bounds().unwrap();
        assert!(((mid[0] + mid[2]) / 2.0 - 100.0).abs() < 6.0, "{mid:?}");
        let two = draw("Hi\nHi", &look, 100.0, 50.0).unwrap().bounds().unwrap();
        assert!(two[3] > one[3] + 40.0);
        assert!(draw("  ", &look, 0.0, 0.0).is_err() && draw("a", &TextLook { font: "No such font".into(), ..look }, 0.0, 0.0).is_err());
    }
}
