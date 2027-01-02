//! The Image workspace's tools: starting, opening and saving a picture, and pixel art.
//! Painting on it uses the same tools as the animation (draw, fill, select_area,
//! adjust_drawing, layers...). Listed and called through [`crate::tools`].

use halos_core::backdrop::Background;
use halos_core::paint::{Raster, Stroke, limit_change};
use halos_core::pixel::{self, Figure};
use halos_core::{DrawTool, Edit, canvas_ops};
use serde_json::{Map, Value, json};

use crate::Host;
use crate::canvas_tools::{flag, frame_of, nums, one_of, paper};
use crate::tools::{ToolDef, animation_overview, apply, b, cel_target, paint_target, color_arg, drawing, f32_arg, get, layer_id, layer_name, n, need, need_str, rgba, s, seq, set_cel, tool};

/// The most pixels `get_image` spells out.
const ROWS_MAX: u32 = 128 * 128;
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+*#@$%&=?!";

/// Tools that work on the Image workspace's picture. draw_pixels, draw_shape and
/// draw_gradient aren't here: they work on an animation too.
pub(crate) const PICTURE_TOOLS: [&str; 6] = ["get_image", "new_image", "open_image", "set_image", "make_pixel_art", "save_image"];

pub(crate) fn list() -> Vec<ToolDef> {
    let frame = || n("Animation only: frame number from 1, default the current frame");
    let layer = || s("Layer id or name, default the active layer");
    let transparent = || b("No background: saved pictures are see-through where nothing is drawn");
    vec![
        tool("get_image", "The Image workspace's picture: its size, whether it is pixel art, layers (top first), background, selection and the tool in use. It opens that picture, so draw, fill, layers, select_area, adjust_drawing... then work on it (not on the animation). `pixels`:true also spells out its pixels as rows of letters with what color each letter is (\".\" = empty), to read pixel art exactly: at most 16384 pixels and 74 colors, so give `rect` for a part of a larger one, and `layer` for one layer instead of the whole picture. draw_pixels takes the same rows back. E.g. {\"pixels\":true}.", json!({ "pixels": b("Spell out the pixels"), "rect": json!({ "type": "array", "items": { "type": "number" }, "description": "[x, y, width, height] to spell out, default all" }), "layer": s("Only this layer, default the whole picture") }), &[]),
        tool("new_image", "Start a new picture in the Image workspace, in place of the one there (one undo step brings that back). Pictures and pixel art have a canvas each, so a new one of either leaves the other alone. `pixel_art`:true makes a canvas for pixel art: painted pixel by pixel, never blurred, transparent unless `background` is given; use 16x16 for icons, 32x32 for characters, 64x64 or 128x128 for scenes. Otherwise a white canvas to paint on, 1920x1080 by default. Sizes are 1-16384 px. E.g. {\"width\":32,\"height\":32,\"pixel_art\":true} or {\"width\":2480,\"height\":3508,\"background\":[250,249,245]}.", json!({ "width": n("px"), "height": n("px"), "pixel_art": b("A canvas for pixel art"), "background": rgba("Plain color behind the layers"), "transparent": transparent() }), &[]),
        tool("open_image", "Open a picture file (PNG, JPEG, WebP, BMP, GIF, TIFF) to edit in the Image workspace: the canvas gets its size and it goes on a layer, in place of the picture there (one undo step brings that back). Pictures of at most 128 px open as pixel art unless `pixel_art`:false. To put a picture on a layer of the current canvas instead, use add_picture. E.g. {\"path\":\"C:/photos/cat.jpg\"}.", json!({ "path": s("Absolute path"), "pixel_art": b("Edit it as pixel art") }), &["path"]),
        tool("set_image", "Switch the workspace, `mode`: edit (photos: adjustments, retouching, masks) and paint (brushes) are two sets of tools for the picture; pixel_art (whole pixels, hard edges, the pixel pen; the same as `pixel_art`:true) opens the pixel art canvas, which is a separate one with its own size and undo, 64x64 when new. Neither changes the other; to turn a photo or painting into pixel art use make_pixel_art. The size of the open canvas changes with change_canvas, the background with set_background. E.g. {\"mode\":\"edit\"}.", json!({ "mode": one_of(&["edit", "paint", "pixel_art"], ""), "pixel_art": b("Instead of `mode`") }), &[]),
        tool("make_pixel_art", "Make pixel art from the picture, on the pixel art canvas in place of what is there (one undo step brings that back); the picture stays as it is, and set_image {\"mode\":\"edit\"} goes back to it. It is shrunk to `width` pixels across (height follows), its layers become one, and its colors are cut down to `colors`. `dither` mixes the colors in a pattern for smoother shades. E.g. {\"width\":64,\"colors\":16}. Then clean it up with draw_pixels, and look with snapshot.", json!({ "width": n("1-1024 px, no more than now; default 64"), "colors": n("2-256, default 24"), "dither": b("") }), &[]),
        tool("draw_pixels", "Set exact pixels on a layer, as one undo step: the best way to draw pixel art. Give `rows`, a list of strings with one character per pixel, and `colors`, what each character is: [r,g,b], [r,g,b,a] or null to erase; \".\" and space leave the pixel alone. (`x`, `y`) is where the rows' top left goes, default 0, 0. Or give `pixels`: [[x,y], ...] in `color`, or [[x,y,[r,g,b]], ...]. A selection, alpha lock and clipping keep it to where paint may go. It works on the picture that is open, or else on the animation. E.g. a heart: {\"x\":4,\"y\":4,\"rows\":[\".R.R.\",\"RRRRR\",\"RRRRR\",\".RRR.\",\"..R..\"],\"colors\":{\"R\":[222,48,42]}}.", json!({ "rows": json!({ "type": "array", "items": { "type": "string" }, "description": "One string per row, one character per pixel" }), "colors": json!({ "type": "object", "description": "Character: [r,g,b], [r,g,b,a] or null (erase)" }), "x": n("Left of the rows, px"), "y": n("Top of the rows, px"), "pixels": json!({ "type": "array", "items": { "type": "array" }, "description": "[[x,y], ...] or [[x,y,[r,g,b]], ...]" }), "color": rgba("For `pixels`; default the current color"), "frame": frame(), "layer": layer() }), &[]),
        tool("draw_path", "The app's Pen: a path through `points`, used as one of `as`: fill (its inside in the color), outline (a line in the current brush), select (its inside becomes the selection) or mask (only its inside stays visible on the layer; nothing is erased). Each point is [x,y] in canvas px for a corner, or [x,y,out_x,out_y] for a curve, where out is how far the handle leaving the point reaches from it (the one coming in mirrors it), or [x,y,out_x,out_y,in_x,in_y] with both. `smooth`:true instead curves it through all points by itself: best for traced outlines. It is `closed` unless you say false (a line). The path isn't kept: to fill and outline the same shape, call it twice. It works on the picture that is open, or else on the animation; not on pixel art. E.g. {\"as\":\"fill\",\"points\":[[300,500],[500,200],[700,500]],\"smooth\":true,\"color\":[40,120,90]}.", json!({ "as": one_of(&["fill", "outline", "select", "mask"], "Default fill"), "points": json!({ "type": "array", "items": { "type": "array", "items": { "type": "number" } } }), "smooth": b("Curve through the points by itself"), "closed": b("Default true"), "color": rgba("Default the current color"), "size": n("Outline px, default the current size"), "opacity": n("Percent, default the current one"), "mask": b("Fill and outline: on the layer's mask, which hides it there"), "show": b("With mask: brings it back"), "frame": frame(), "layer": layer() }), &["points"]),
        tool("draw_shape", "Draw a line, rectangle or ellipse from one corner to the opposite one, `from` [x,y] `to` [x,y] in canvas px, as one undo step (the app's Shapes tool). `filled` fills it with the color, otherwise it is an outline in the current brush (on pixel art the pixel pen: both corners are included, so from [2,2] to [9,9] is 8 pixels wide). Symmetry (set_guide) mirrors it. It works on the picture that is open, or else on the animation. E.g. {\"shape\":\"ellipse\",\"from\":[300,200],\"to\":[700,500],\"filled\":true,\"color\":[245,158,11]}.", json!({ "shape": one_of(&Figure::ALL.map(|f| f.name()), ""), "from": json!({ "type": "array", "items": { "type": "number" } }), "to": json!({ "type": "array", "items": { "type": "number" } }), "filled": b("Default false"), "color": rgba("Default the current color"), "size": n("Outline px, default the current size"), "mask": b("On the layer's mask: hides it there"), "show": b("With mask: brings it back"), "opacity": n("Percent, default the current one"), "frame": frame(), "layer": layer() }), &["shape", "from", "to"]),
        tool("draw_gradient", "Paint a gradient over a layer (only inside the selection, if there is one), as one undo step: `color` at `from` [x,y] turning into `to_color` at `to` [x,y], in canvas px. Leave `to_color` out and it fades to nothing. `radial` goes out from `from` in a circle that ends at `to`. On pixel art it is two colors mixed in a pattern. It works on the picture that is open, or else on the animation. E.g. a sky: {\"from\":[0,0],\"to\":[0,700],\"color\":[40,90,180],\"to_color\":[250,214,170]}.", json!({ "from": json!({ "type": "array", "items": { "type": "number" } }), "to": json!({ "type": "array", "items": { "type": "number" } }), "color": rgba("Default the current color"), "to_color": rgba("Default: fades to nothing"), "radial": b("In a circle"), "mask": b("On the layer's mask: hidden at `from`, fading to visible at `to`"), "show": b("With mask: the other way, visible at `from`"), "opacity": n("Percent, default 100"), "frame": frame(), "layer": layer() }), &["from", "to"]),
        tool("save_image", "Save the picture as a file, in the format of the path's ending: .png, .webp (both exact), .jpg (`quality`), .bmp, or .psd (with its layers). `scale` makes each pixel that many across, still sharp: pixel art of 32x32 with scale 16 is 512x512. `transparent`:true leaves the background out (png and webp; a transparent background always is). The project itself is saved with save_project. E.g. {\"path\":\"C:/art/hero.png\",\"scale\":8}.", json!({ "path": s("Absolute path (overwritten if it exists)"), "scale": n("Whole number from 1, default 1"), "quality": n("For .jpg, 1-100, default 90"), "transparent": transparent() }), &["path"]),
    ]
}

/// `None` when there's no such tool here.
pub(crate) fn call(h: &mut dyn Host, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "get_image" => get_image(h, args),
        "new_image" => new_image(h, args),
        "open_image" => open_image(h, args),
        "set_image" => set_image(h, args),
        "make_pixel_art" => make_pixel_art(h, args),
        "draw_pixels" => draw_pixels(h, args),
        "draw_shape" => draw_shape(h, args),
        "draw_gradient" => draw_gradient(h, args),
        "draw_path" => draw_path(h, args),
        "save_image" => save_image(h, args),
        _ => return None,
    })
}

/// The picture in short: what isn't about frames, sound or brush lists.
fn overview(h: &dyn Host) -> Value {
    let all = animation_overview(h);
    let mut v: Map<String, Value> = Map::new();
    v.insert("pixel_art".into(), json!(seq(h).drawing.pixel_art));
    v.insert("mode".into(), json!(if seq(h).drawing.pixel_art { "pixel_art" } else if h.project().view.draw.painting { "paint" } else { "edit" }));
    for k in ["started", "size", "layers", "groups", "background", "selection", "guide", "tool", "color", "brush", "brush_size", "brush_opacity", "options"] {
        v.insert(k.into(), all[k].clone());
    }
    Value::Object(v)
}

fn get_image(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    if seq(h).kind != halos_core::SeqKind::Image {
        return Ok(json!({ "started": false, "note": "There is no picture yet: new_image or open_image" }));
    }
    let mut out = overview(h);
    if !seq(h).drawing.is_started() {
        out["note"] = json!("Nothing is there yet: new_image or open_image");
        return Ok(out);
    }
    if !flag(args, "pixels") {
        return Ok(out);
    }
    let (w, ht, d) = (seq(h).width, seq(h).height, &seq(h).drawing);
    let r = match get(args, "layer").and_then(Value::as_str) {
        Some(k) => {
            let id = layer_id(d, k)?;
            d.frames[0].looks(id, w, ht).map(|r| r.into_owned()).unwrap_or_default()
        }
        None => d.flattened(0, w, ht),
    };
    let [x, y, rw, rh] = nums::<4>(args, "rect")?.unwrap_or([0.0, 0.0, w as f32, ht as f32]).map(|v| v.round().clamp(0.0, 1.0e6) as u32);
    let (x1, y1) = ((x + rw).min(w), (y + rh).min(ht));
    if x >= x1 || y >= y1 {
        return Err(format!("`rect` is outside the picture: it is {w}x{ht} px"));
    }
    if (x1 - x) as u64 * (y1 - y) as u64 > ROWS_MAX as u64 {
        return Err(format!("{}x{} is too many pixels to spell out: give a `rect` of at most {ROWS_MAX}", x1 - x, y1 - y));
    }
    let letters: Vec<char> = LETTERS.chars().collect();
    let mut seen: Vec<[u8; 4]> = Vec::new();
    let mut rows = Vec::new();
    for py in y..y1 {
        let mut row = String::new();
        for px in x..x1 {
            let p = straight(r.pixel(px as i32, py as i32));
            if p[3] == 0 {
                row.push('.');
                continue;
            }
            let i = seen.iter().position(|c| *c == p).unwrap_or_else(|| {
                seen.push(p);
                seen.len() - 1
            });
            row.push(*letters.get(i).ok_or(format!("more than {} colors there: give a smaller `rect`, or adjust_drawing \"reduce_colors\" first", letters.len()))?);
        }
        rows.push(row);
    }
    out["x"] = json!(x);
    out["y"] = json!(y);
    out["rows"] = json!(rows);
    out["colors"] = seen.iter().zip(&letters).map(|(c, l)| (l.to_string(), if c[3] == 255 { json!(c[..3]) } else { json!(c) })).collect::<Map<_, _>>().into();
    Ok(out)
}

fn straight(p: [u8; 4]) -> [u8; 4] {
    let a = p[3] as u32;
    if a == 0 {
        return [0; 4];
    }
    let c = |v: u8| ((v as u32 * 255 + a / 2) / a).min(255) as u8;
    [c(p[0]), c(p[1]), c(p[2]), p[3]]
}

fn premultiplied(c: [u8; 4]) -> [u8; 4] {
    let m = |v: u8| ((v as u32 * c[3] as u32 + 127) / 255) as u8;
    [m(c[0]), m(c[1]), m(c[2]), c[3]]
}

/// Opens the canvas for pictures, or the one for pixel art.
fn open_canvas(h: &mut dyn Host, pixels: bool) {
    if seq(h).kind != halos_core::SeqKind::Image || seq(h).drawing.pixel_art != pixels {
        let i = h.project_mut().ensure_canvas(pixels);
        h.use_sequence(i);
        fresh(h);
    }
}

fn begin(h: &mut dyn Host, size: [u32; 2], background: Background, pixel_art: bool, art: Option<(String, Raster)>) -> Result<Value, String> {
    let blank = art.is_none();
    open_canvas(h, pixel_art);
    let e = canvas_ops::begin(seq(h), size[0], size[1], background, pixel_art, art)?;
    apply(h, e)?;
    fresh(h);
    // A picture is there to be edited, a blank page to be painted on.
    h.project_mut().view.draw.painting = blank;
    Ok(overview(h))
}

/// The canvas became another one: nothing is selected, and its layer is the active one.
fn fresh(h: &mut dyn Host) {
    let d = &mut h.project_mut().view.draw;
    (d.selection, d.layer) = (None, None);
}

fn side(args: &Value, key: &str, default: u32) -> Result<u32, String> {
    match get(args, key) {
        None => Ok(default),
        Some(v) => v.as_f64().filter(|v| (1.0..=canvas_ops::CANVAS_MAX as f64).contains(v)).map(|v| v.round() as u32).ok_or(format!("`{key}` is 1-{} px", canvas_ops::CANVAS_MAX)),
    }
}

fn new_image(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let pixels = flag(args, "pixel_art");
    // One side given: a square.
    let one = side(args, "width", 0).or_else(|e| if get(args, "width").is_some() { Err(e) } else { Ok(0) })?.max(if get(args, "width").is_none() && get(args, "height").is_some() { side(args, "height", 0)? } else { 0 });
    let (dw, dh) = if one > 0 { (one, one) } else if pixels { (32, 32) } else { (1920, 1080) };
    let size = [side(args, "width", dw)?, side(args, "height", dh)?];
    let color = color_arg(args, "background")?;
    let clear = get(args, "transparent").and_then(Value::as_bool).unwrap_or(pixels && color.is_none());
    let background = match color {
        Some(_) if clear => return Err("give `background` or `transparent`, not both".into()),
        Some(c) => Background::Color([c[0], c[1], c[2]]),
        None if clear => Background::Clear,
        None => Background::Color([255; 3]),
    };
    begin(h, size, background, pixels, None)
}

fn open_image(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let path = need_str(args, "path")?;
    let img = halos_media::decode::load_image(path).ok_or_else(|| format!("can't read {path} as a picture"))?;
    let (w, ht) = img.dimensions();
    let pixels = get(args, "pixel_art").and_then(Value::as_bool).unwrap_or(w.max(ht) <= pixel::TINY);
    let name = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    begin(h, [w, ht], Background::Clear, pixels, Some((name, Raster::from_rgba(w, ht, img.as_raw(), 0, 0))))
}

fn set_image(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mode = get(args, "mode").and_then(Value::as_str);
    let on = match mode {
        Some(m @ ("edit" | "paint")) => {
            h.project_mut().view.draw.painting = m == "paint";
            false
        }
        Some("pixel_art") => true,
        Some(_) => return Err("`mode` is edit, paint or pixel_art".into()),
        None => need(args, "pixel_art")?.as_bool().ok_or("`pixel_art` is true or false")?,
    };
    open_canvas(h, on);
    Ok(overview(h))
}

fn make_pixel_art(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    if seq(h).drawing.frames.iter().all(|f| f.cels.is_empty()) {
        return Err("there is no picture to turn into pixel art: open_image first".into());
    }
    let width = f32_arg(args, "width").map_or(64.min(seq(h).width), |v| v.round().max(0.0) as u32);
    let colors = f32_arg(args, "colors").unwrap_or(24.0).round();
    if !(2.0..=256.0).contains(&colors) {
        return Err("`colors` is 2-256".into());
    }
    let e = pixel::from_picture(seq(h), width, colors as usize, flag(args, "dither"))?;
    open_canvas(h, true);
    apply(h, e)?;
    fresh(h);
    Ok(overview(h))
}

/// A color of `colors` or `pixels`; `None` erases.
fn ink(v: &Value) -> Result<Option<[u8; 4]>, String> {
    if v.is_null() {
        return Ok(None);
    }
    color_arg(&json!({ "color": v }), "color").map(|c| c.map(premultiplied))
}

fn draw_pixels(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mut put: Vec<(i32, i32, Option<[u8; 4]>)> = Vec::new();
    if let Some(rows) = get(args, "rows") {
        let rows = rows.as_array().ok_or("`rows` is a list of strings")?;
        let colors = get(args, "colors").and_then(Value::as_object).ok_or("`rows` needs `colors`: what each character is, e.g. {\"R\":[222,48,42]}")?;
        let mut known: Vec<(char, Option<[u8; 4]>)> = Vec::new();
        for (k, v) in colors {
            let mut c = k.chars();
            let (Some(c), None) = (c.next(), c.next()) else { return Err(format!("\"{k}\" in `colors` must be one character")) };
            known.push((c, ink(v)?));
        }
        let (x, y) = (f32_arg(args, "x").unwrap_or(0.0).floor() as i32, f32_arg(args, "y").unwrap_or(0.0).floor() as i32);
        for (j, row) in rows.iter().enumerate() {
            for (i, c) in row.as_str().ok_or("`rows` is a list of strings")?.chars().enumerate() {
                match known.iter().find(|k| k.0 == c) {
                    Some(k) => put.push((x + i as i32, y + j as i32, k.1)),
                    None if matches!(c, '.' | ' ') => {}
                    None => return Err(format!("`colors` doesn't say what \"{c}\" is (row {})", j + 1)),
                }
            }
        }
    }
    if let Some(list) = get(args, "pixels") {
        let default = color_arg(args, "color")?.unwrap_or(h.project().view.draw.color);
        for p in list.as_array().ok_or("`pixels` is a list of [x, y] or [x, y, color]")? {
            let at = |i: usize| p.get(i).and_then(Value::as_f64).map(|v| v.floor() as i32).ok_or("each pixel is [x, y] or [x, y, [r, g, b]]");
            let c = match p.get(2) {
                Some(c) => ink(c)?,
                None => Some(premultiplied(default)),
            };
            put.push((at(0)?, at(1)?, c));
        }
    }
    if put.is_empty() {
        return Err("nothing to draw: give `rows` and `colors`, or `pixels`".into());
    }
    let (fi, layer) = cel_target(h, args)?;
    let (w, ht) = (seq(h).width as i32, seq(h).height as i32);
    let f = &seq(h).drawing.frames[fi];
    let (fid, base) = (f.id, f.cel(layer).cloned().unwrap_or_default());
    let mut r = base.clone();
    let mut off = 0;
    for (x, y, c) in &put {
        if *x < 0 || *y < 0 || *x >= w || *y >= ht {
            off += 1;
        } else {
            r.put_pixel(*x, *y, c.unwrap_or([0; 4]));
        }
    }
    if off == put.len() {
        return Err(format!("all of it is off the canvas: it is {w}x{ht} px, from the top-left"));
    }
    if let Some(l) = h.project().view.draw.limit(&seq(h).drawing, fi, layer, w as u32, ht as u32) {
        limit_change(&base, &mut r, &l);
    }
    let changed = set_cel(h, fid, layer, r, None)?;
    let mut out = json!({ "layer": layer_name(h, layer), "pixels": put.len() - off, "changed": changed });
    if off > 0 {
        out["off_canvas"] = json!(off);
    }
    Ok(out)
}

fn point(args: &Value, key: &str) -> Result<[f32; 2], String> {
    nums::<2>(args, key)?.filter(|p| p.iter().all(|v| v.is_finite() && v.abs() < 1.0e6)).ok_or(format!("`{key}` is [x, y] in canvas px"))
}

fn draw_path(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    use halos_core::{BezierPath, PathPoint, pen, photo};
    let how = get(args, "as").and_then(Value::as_str).unwrap_or("fill");
    if !["fill", "outline", "select", "mask"].contains(&how) {
        return Err("`as` is fill, outline, select or mask".into());
    }
    let raw: Vec<Vec<f32>> = serde_json::from_value(need(args, "points")?.clone()).map_err(|_| "`points` is a list of [x, y], [x, y, out_x, out_y] or [x, y, out_x, out_y, in_x, in_y]")?;
    let mut path = BezierPath { points: Vec::new(), closed: get(args, "closed").and_then(Value::as_bool).unwrap_or(true) };
    for p in &raw {
        if !p.iter().all(|v| v.is_finite() && v.abs() < 1.0e6) {
            return Err("a point is too far off the canvas".into());
        }
        path.points.push(match p[..] {
            [x, y] => PathPoint::corner(x, y),
            [x, y, a, b] => PathPoint { pos: [x, y], handle_out: [a, b], handle_in: [-a, -b] },
            [x, y, a, b, c, d] => PathPoint { pos: [x, y], handle_out: [a, b], handle_in: [c, d] },
            _ => return Err("a point has 2, 4 or 6 numbers".into()),
        });
    }
    let least = if how == "outline" { 2 } else { 3 };
    if raw.len() < least || raw.len() > 10_000 {
        return Err(format!("{how} needs {least} to 10000 points"));
    }
    if flag(args, "smooth") {
        pen::smooth(&mut path);
    }
    if seq(h).drawing.pixel_art {
        return Err("the Pen makes soft edges: on pixel art use draw_shape, draw or draw_pixels".into());
    }
    let (w, ht) = (seq(h).width, seq(h).height);
    let copies = seq(h).drawing.guides.copies(w, ht);
    let area = pen::area(&path, &copies, w, ht);
    if how == "select" {
        let b = area.bounds().ok_or("that surrounds nothing on the canvas")?;
        h.project_mut().view.draw.selection = Some(std::sync::Arc::new(area));
        return Ok(json!({ "selection": { "x": b[0], "y": b[1], "width": b[2] - b[0], "height": b[3] - b[1] } }));
    }
    if how == "mask" {
        let mut d = drawing(h);
        let id = match get(args, "layer").and_then(Value::as_str) {
            Some(k) => layer_id(&d, k)?,
            None => h.project().view.draw.active_layer(&d).ok_or("there are no layers")?,
        };
        if area.is_empty() {
            return Err("that surrounds nothing on the canvas".into());
        }
        if d.layers.iter().any(|l| l.id == id && l.locked) {
            return Err(format!("{} is locked", layer_name(h, id)));
        }
        d.add_mask(id, photo::hidden_outside(Some(&area)));
        apply(h, Edit::SetDrawing(d))?;
        return Ok(json!({ "layer": layer_name(h, id), "mask": true }));
    }
    let (fi, layer, masked) = paint_target(h, args)?;
    let d = seq(h).drawing.clone();
    let mut st = h.project().view.draw.clone();
    if let Some(c) = color_arg(args, "color")? {
        st.color = c;
    }
    crate::tools::stroke_size(&mut st, &d, args)?;
    if let Some(v) = f32_arg(args, "opacity") {
        st.opacity = v.clamp(1.0, 100.0);
    }
    st.mask_show = flag(args, "show");
    let f = &d.frames[fi];
    let base = f.cel(layer).cloned().unwrap_or_default();
    let limit = st.limit(&d, fi, layer, w, ht);
    let mut r = base.clone();
    if how == "outline" {
        if masked.is_some() {
            st = st.for_mask(DrawTool::Pen).0;
        }
        let custom = st.custom_brush(DrawTool::Pen, h.brushes()).cloned();
        let stroke = Stroke::new(st.brush_spec(DrawTool::Pen).expect("it paints"), &r, w, ht).with_brush(custom.as_ref()).with_limit(limit).with_pressure(st.pressure(DrawTool::Pen, h.brushes())).with_edge(st.edge(DrawTool::Pen, h.brushes())).with_copies(copies);
        pen::outlined(&mut r, stroke, &path);
        if masked.is_some() && st.mask_show {
            r = photo::shown_by_white(&r);
        }
    } else if masked.is_some() {
        r = photo::cover_mask(&base, &area, st.mask_show);
        if let Some(l) = &limit {
            limit_change(&base, &mut r, l);
        }
    } else {
        r = pen::filled(&base, &area, st.color, st.opacity / 100.0, limit.as_ref());
    }
    let changed = set_cel(h, f.id, layer, r, None)?;
    Ok(json!({ "layer": layer_name(h, layer), "changed": changed }))
}

fn draw_shape(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let name = need_str(args, "shape")?;
    let kind = Figure::parse(name).ok_or_else(|| format!("no shape {name}: {}", Figure::ALL.map(|f| f.name()).join(", ")))?;
    let (from, to) = (point(args, "from")?, point(args, "to")?);
    let (fi, layer, masked) = paint_target(h, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let d = seq(h).drawing.clone();
    let mut st = h.project().view.draw.clone();
    if let Some(c) = color_arg(args, "color")? {
        st.color = c;
    }
    crate::tools::stroke_size(&mut st, &d, args)?;
    if let Some(v) = f32_arg(args, "opacity") {
        st.opacity = v.clamp(1.0, 100.0);
    }
    st.mask_show = flag(args, "show");
    if masked.is_some() {
        st = st.for_mask(DrawTool::Shape).0;
    }
    let custom = st.custom_brush(DrawTool::Shape, h.brushes()).cloned();
    let (pressure, edge) = (st.pressure(DrawTool::Shape, h.brushes()), st.edge(DrawTool::Shape, h.brushes()));
    let f = &d.frames[fi];
    let mut r = f.cel(layer).cloned().unwrap_or_default();
    let spec = st.brush_spec(DrawTool::Shape).expect("shapes are painted");
    let mut stroke = Stroke::new(spec, &r, w, ht).with_brush(custom.as_ref()).with_limit(st.limit(&d, fi, layer, w, ht)).with_pixels(st.pixel_pen(&d, DrawTool::Shape)).with_pressure(pressure).with_edge(edge).with_copies(d.guides.copies(w, ht));
    pixel::figure(&mut stroke, &mut r, kind, from, to, flag(args, "filled"));
    if masked.is_some() && st.mask_show {
        r = halos_core::photo::shown_by_white(&r);
    }
    let changed = set_cel(h, f.id, layer, r, None)?;
    Ok(json!({ "shape": kind.name(), "layer": layer_name(h, layer), "changed": changed }))
}

fn draw_gradient(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (from, to) = (point(args, "from")?, point(args, "to")?);
    let (fi, layer, masked) = paint_target(h, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let mut st = h.project().view.draw.clone();
    if let Some(c) = color_arg(args, "color")? {
        st.color = c;
    }
    st.gradient_to = color_arg(args, "to_color")?.map(|c| [c[0], c[1], c[2]]);
    st.radial = flag(args, "radial");
    st.opacity = f32_arg(args, "opacity").unwrap_or(100.0).clamp(1.0, 100.0);
    st.mask_show = flag(args, "show");
    if masked.is_some() {
        st = st.for_mask(DrawTool::Gradient).0;
    }
    let d = &seq(h).drawing;
    let f = &d.frames[fi];
    let fid = f.id;
    let mut r = pixel::gradient(&f.cel(layer).cloned().unwrap_or_default(), w, ht, &st.gradient(d, from, to), st.limit(d, fi, layer, w, ht).as_ref());
    if masked.is_some() && st.mask_show {
        r = halos_core::photo::shown_by_white(&r);
    }
    let changed = set_cel(h, fid, layer, r, None)?;
    Ok(json!({ "layer": layer_name(h, layer), "changed": changed }))
}

fn save_image(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let path = std::path::PathBuf::from(need_str(args, "path")?);
    let d = drawing(h);
    if !seq(h).drawing.is_started() {
        return Err("there is no picture yet: new_image or open_image first".into());
    }
    let fi = frame_of(h, &d, &json!({}))?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "psd" {
        let bytes = canvas_ops::psd(seq(h), fi, &paper(h));
        std::fs::write(&path, bytes).map_err(|e| format!("can't write {}: {e}", path.display()))?;
        return Ok(json!({ "path": path.to_string_lossy(), "size": [w, ht] }));
    }
    let scale = f32_arg(args, "scale").unwrap_or(1.0);
    if scale.fract() != 0.0 || scale < 1.0 || w.max(ht) as f32 * scale > canvas_ops::CANVAS_MAX as f32 {
        return Err(format!("`scale` is a whole number from 1, and the picture at most {} px on each side", canvas_ops::CANVAS_MAX));
    }
    // JPEG and BMP have no transparency: the background stays.
    let clear = flag(args, "transparent") && matches!(ext.as_str(), "png" | "webp");
    let px = canvas_ops::picture(seq(h), fi, &paper(h), clear);
    let (px, w, ht) = pixel::enlarged(&px, w, ht, scale as u32);
    halos_media::save::picture(&path, &px, w, ht, f32_arg(args, "quality").unwrap_or(90.0).clamp(1.0, 100.0) as u8)?;
    Ok(json!({ "path": path.to_string_lossy(), "size": [w, ht] }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use crate::tools::call;

    fn ok(h: &mut Session, name: &str, args: Value) -> Value {
        call(h, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn rows(h: &mut Session) -> Vec<String> {
        serde_json::from_value(ok(h, "get_image", json!({ "pixels": true }))["rows"].clone()).unwrap()
    }

    #[test]
    fn pixel_art_is_drawn_read_and_saved() {
        let mut h = Session::default();
        let r = ok(&mut h, "new_image", json!({ "width": 8, "height": 6, "pixel_art": true }));
        assert_eq!((r["size"].clone(), r["pixel_art"].clone(), r["background"].clone()), (json!([8, 6]), json!(true), json!({ "transparent": true })));
        let heart = json!([".R.R.", "RRRRR", ".RRR.", "..R.."]);
        ok(&mut h, "draw_pixels", json!({ "x": 1, "y": 1, "rows": heart, "colors": { "R": [222, 48, 42] } }));
        assert_eq!(rows(&mut h), ["........", "..A.A...", ".AAAAA..", "..AAA...", "...A....", "........"]);
        // The pen, a shape and a fill keep to whole pixels too.
        ok(&mut h, "draw", json!({ "points": [[0, 0], [7, 0]], "color": [0, 0, 255], "size": 1 }));
        ok(&mut h, "draw_shape", json!({ "shape": "rectangle", "from": [6, 4], "to": [7, 5], "color": [0, 200, 0], "filled": true }));
        ok(&mut h, "fill", json!({ "x": 3, "y": 2, "color": [250, 250, 0] }));
        let r = ok(&mut h, "get_image", json!({ "pixels": true }));
        assert_eq!(r["rows"], json!(["AAAAAAAA", "..B.B...", ".BBBBB..", "..BBB...", "...B..CC", "......CC"]));
        assert_eq!(r["colors"], json!({ "A": [0, 0, 255], "B": [250, 250, 0], "C": [0, 200, 0] }));
        // Its own rows go back in; null erases; outside is refused.
        ok(&mut h, "draw_pixels", json!({ "rows": ["AAAA"], "colors": { "A": null } }));
        assert_eq!(rows(&mut h)[0], "....AAAA");
        assert_eq!(ok(&mut h, "draw_pixels", json!({ "pixels": [[0, 0], [99, 0]], "color": [1, 2, 3] }))["off_canvas"], 1);
        assert!(call(&mut h, "draw_pixels", &json!({ "rows": ["Q"], "colors": {} })).unwrap_err().contains('Q'));
        // An outline, then fewer colors.
        ok(&mut h, "undo", json!({}));
        ok(&mut h, "adjust_drawing", json!({ "adjustment": "outline", "settings": { "Red": 9 } }));
        assert_eq!(ok(&mut h, "pick_color", json!({ "x": 2, "y": 4 }))["color"], json!([9, 0, 0]));
        ok(&mut h, "adjust_drawing", json!({ "adjustment": "reduce_colors", "settings": { "Colors": 2 } }));
        assert_eq!(ok(&mut h, "get_image", json!({ "pixels": true }))["colors"].as_object().unwrap().len(), 2);

        let dir = std::env::temp_dir().join(format!("halos-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        assert_eq!(ok(&mut h, "save_image", json!({ "path": p("a.png"), "scale": 8 }))["size"], json!([64, 48]));
        for f in ["a.webp", "a.jpg", "a.psd"] {
            ok(&mut h, "save_image", json!({ "path": p(f) }));
        }
        assert!(call(&mut h, "save_image", &json!({ "path": p("a.xyz") })).is_err());
        // It opens again as it was, as pixel art.
        let before = rows(&mut h);
        ok(&mut h, "open_image", json!({ "path": p("a.webp") }));
        assert_eq!(rows(&mut h), before);
        assert_eq!(ok(&mut h, "undo", json!({}))["undone"], true);
        // Small art is enlarged to be seen.
        assert_eq!(ok(&mut h, "snapshot", json!({ "max_width": 400 }))["width"], 400);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_picture_is_edited_like_in_an_image_editor() {
        let mut h = Session::default();
        assert_eq!(ok(&mut h, "get_image", json!({}))["started"], false);
        assert!(call(&mut h, "save_image", &json!({ "path": "C:/x.png" })).unwrap_err().contains("new_image"));
        ok(&mut h, "new_image", json!({ "width": 301, "height": 200 }));
        ok(&mut h, "draw_gradient", json!({ "from": [0, 0], "to": [300, 0], "color": [0, 0, 0], "to_color": [255, 255, 255] }));
        let at = |h: &mut Session, x: i32| ok(h, "pick_color", json!({ "x": x, "y": 100 }))["color"][0].as_i64().unwrap();
        assert!(at(&mut h, 2) < 5 && (at(&mut h, 150) - 128).abs() < 4 && at(&mut h, 298) > 250);
        // Layers, a selection and shapes work on the picture, not on an animation.
        ok(&mut h, "add_layer", json!({ "name": "Shapes" }));
        ok(&mut h, "select_area", json!({ "rect": [0, 0, 150, 200] }));
        ok(&mut h, "draw_shape", json!({ "shape": "ellipse", "from": [50, 50], "to": [250, 150], "filled": true, "color": [255, 0, 0] }));
        assert_eq!((ok(&mut h, "pick_color", json!({ "x": 120, "y": 100 }))["color"].clone(), at(&mut h, 200) < 200), (json!([255, 0, 0]), true));
        let r = ok(&mut h, "get_image", json!({}));
        assert_eq!((r["layers"].as_array().unwrap().len(), h.project.animation_index()), (2, None));
        ok(&mut h, "select_area", json!({ "clear": true }));
        // Into pixel art and back.
        let r = ok(&mut h, "make_pixel_art", json!({ "width": 43, "colors": 6 }));
        assert_eq!((r["size"].clone(), r["pixel_art"].clone(), r["layers"].as_array().unwrap().len()), (json!([43, 29]), json!(true), 1));
        // The picture is still there, and each canvas keeps its size.
        assert_eq!(ok(&mut h, "set_image", json!({ "mode": "edit" }))["size"], json!([301, 200]));
        assert_eq!(ok(&mut h, "set_image", json!({ "mode": "pixel_art" }))["size"], json!([43, 29]));
        ok(&mut h, "undo", json!({}));
        assert_eq!(ok(&mut h, "get_image", json!({}))["size"], json!([64, 64]));
        ok(&mut h, "new_image", json!({ "width": 32, "height": 32, "pixel_art": true }));
        assert_eq!(ok(&mut h, "set_image", json!({ "mode": "paint" }))["size"], json!([301, 200]));
        // Frames belong to the animation: it opens, and the picture stays.
        ok(&mut h, "add_frame", json!({}));
        ok(&mut h, "draw", json!({ "points": [[10, 10]] }));
        assert!(h.project.animation_index().is_some());
        assert_eq!(ok(&mut h, "get_image", json!({}))["layers"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn pixel_pen_options_are_set_and_followed() {
        let mut h = Session::default();
        ok(&mut h, "new_image", json!({ "width": 16, "height": 4, "pixel_art": true }));
        let r = ok(&mut h, "set_draw_tool", json!({ "tool": "brush", "pixel_size": 2, "ink": "dither", "density": 50, "color": [10, 20, 30] }));
        assert_eq!((r["options"]["pixel"]["size"].clone(), r["options"]["pixel"]["ink"].clone()), (json!(2), json!("dither")));
        ok(&mut h, "draw", json!({ "points": [[1, 1], [14, 1]] }));
        let n: usize = rows(&mut h).iter().map(|r| r.matches('A').count()).sum();
        assert!((10..=18).contains(&n), "half of the pixels: {n}");
        assert!(call(&mut h, "set_draw_tool", &json!({ "ink": "glitter" })).unwrap_err().contains("lighten"));
        assert!(call(&mut h, "draw", &json!({ "points": [[1, 1]], "size": 500 })).is_err());
    }
}
