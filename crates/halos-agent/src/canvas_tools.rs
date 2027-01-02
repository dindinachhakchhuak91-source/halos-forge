//! The drawing-app side of the animation tools: selections, transforms, adjustments,
//! liquify, layers, canvas, guides, colors, pictures, text and layered files. Listed and
//! called through [`crate::tools`].

use halos_core::canvas_ops::CanvasOp;
use halos_core::drawing::{DrawState, LassoKind};
use halos_core::paint::Raster;
use halos_core::selection::Join;
use halos_core::transform::{Reshape, lift};
use halos_core::warp::{Bend, Liquify, LiquifyMode};
use halos_core::{Drawing, Edit, GuideKind, LayerBlend, Palette, Selection, Symmetry};
use serde_json::{Value, json};

use crate::Host;
use crate::tools::{ToolDef, apply, b, cel_target, color_arg, drawing, f32_arg, frame_number, get, layer_id, layer_name, media_id, n, need, need_str, rgba, s, seq, set_cel, size_arg, stroke_points, tool};

fn list_of(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "description": what })
}

fn points(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": what })
}

pub(crate) fn one_of(names: &[&str], what: &str) -> Value {
    json!({ "type": "string", "enum": names, "description": what })
}

pub(crate) fn list() -> Vec<ToolDef> {
    let frame = || n("Frame number from 1, default the current frame");
    let layer = || s("Layer id or name, default the active layer");
    vec![
        tool("move_drawing", "Move, resize, flip, turn, distort or warp what is drawn on a layer of an animation frame (the app's Transform). With a selection (select_area) only the selected part changes, and the selection goes along. `dx`/`dy` move by whole pixels; `scale`, or `scale_x`/`scale_y`, resize (1.0 = unchanged); `flip_x` mirrors left-right, `flip_y` top-bottom; `rotate` turns clockwise in degrees. These pivot around the drawing's center (or `center`). `fit`:true makes it as big as fits the canvas, centered. `corners` moves the four corners of the box around the drawing (free distort, in perspective); `mesh` bends it with a 4x4 net. Coordinates are canvas px from the top-left. E.g. {\"frame\":2,\"dx\":40,\"dy\":-10}, {\"scale\":1.5,\"rotate\":45}, {\"flip_x\":true}, or {\"corners\":[[100,100],[500,160],[500,400],[100,460]]}.", json!({
            "dx": n("px, + right"), "dy": n("px, + down"), "scale": n("Uniform scale, 0-20 (1.5 = 150%)"), "scale_x": n("Horizontal scale (overrides `scale`)"), "scale_y": n("Vertical scale (overrides `scale`)"),
            "flip_x": b("Mirror left to right"), "flip_y": b("Mirror top to bottom"), "rotate": n("Clockwise degrees"), "center": list_of("[x, y] to scale and turn around (default the drawing's center)"), "fit": b("As big as fits the canvas, centered"),
            "corners": points("Where the box's corners go: [top left, top right, bottom right, bottom left], each [x, y]"), "mesh": points("Where a 4x4 net over the box goes: 16 [x, y], row by row from the top left"), "frame": frame(), "layer": layer() }), &[]),
        tool("select_area", "Select part of the canvas (the app's Lasso): draw, fill, liquify, adjust_drawing, move_drawing, copy_drawing and clear_drawing then change only what's inside, on any layer and frame, until it is cleared. Give one area: `rect` [x,y,w,h], `ellipse` [cx,cy,rx,ry], `points` (a freehand outline, closed by itself), `at` [x,y] (everything of similar color around that spot, within `tolerance` percent), `subject`:true (what stands out from the background of a photo), `drawn`:true (what's drawn on the layer) or `all`:true. `mode` joins it to the selection there is: replace (default), add, remove or intersect. `invert`:true selects the rest instead; `feather` softens the edge by px. `clear`:true removes the selection. Coordinates are canvas px from the top-left. The selection isn't an undo step. E.g. {\"ellipse\":[960,540,200,240],\"feather\":10}, then {\"clear\":true} when done.", json!({
            "rect": list_of("[x, y, width, height]"), "ellipse": list_of("[center x, center y, radius x, radius y]"), "points": points("A closed outline: [[x, y], ...]"), "at": list_of("[x, y]: the area of similar color there"), "tolerance": n("With `at`: percent of color difference, default 12"),
            "subject": b("What stands out from the background of a photo"), "drawn": b("What's drawn on the layer"), "all": b("The whole canvas"), "mode": one_of(&["replace", "add", "remove", "intersect"], "How it joins the selection there is"), "invert": b("Select the rest instead"), "feather": n("Soft edge, px"), "clear": b("No selection"), "frame": frame(), "layer": s("With `at` and `drawn`: layer id or name, default the active layer") }), &[]),
        tool("copy_drawing", "Copy what's drawn on a layer (only the selected part, if there's a selection) onto another layer or frame, at the same place. By default it goes on a new layer above, like Ctrl+J. `cut`:true takes it away from where it was. E.g. {\"layer\":\"Head\",\"to_frame\":3,\"to_layer\":\"Head\"} or {\"cut\":true,\"name\":\"Arm\"}.", json!({ "cut": b("Take it away from the layer it's on"), "to_layer": s("Existing layer id or name to put it on (over what's there); default a new layer"), "name": s("Name of the new layer"), "to_frame": n("Frame number it goes to, default the same frame"), "frame": frame(), "layer": layer() }), &[]),
        tool("adjust_drawing", "Change the look of what's drawn on a layer (the app's Adjustments), inside the selection if there is one, as one undo step. Adjustments and settings: call it with no `adjustment` to list them all (hsb = hue, saturation, brightness; color_balance, curves, levels, brightness_contrast, temperature_tint, gradient_map, black_white, invert, line_art = paper turns clear and lines stay, blurs, sharpen, film_grain, glow, chromatic_aberration, pixelate, posterize, drop_shadow, wave). `settings` sets some by name; the rest keep their defaults. `all_frames`:true does it on every frame. E.g. {\"adjustment\":\"hsb\",\"settings\":{\"Hue\":40,\"Saturation\":20}} or {\"adjustment\":\"gaussian_blur\",\"settings\":{\"Amount\":12}}.", json!({ "adjustment": s("Its id or name; leave out to list them"), "settings": json!({ "type": "object", "description": "Setting name: value" }), "all_frames": b("On every frame of the animation"), "frame": frame(), "layer": layer() }), &[]),
        tool("liquify", "Push the paint of a layer around like wet clay, along a path (the app's Liquify brush), one undo step. Modes: push (drags paint along the path), twirl_right, twirl_left, pinch (pulls in), expand (pushes out), crystals (jagged shards), edge (pulls paint to the path). To swell or twirl one spot, give one point and raise `times`. E.g. {\"mode\":\"push\",\"points\":[[400,500],[460,480]],\"size\":160,\"strength\":70} or {\"mode\":\"expand\",\"points\":[[700,300]],\"size\":200,\"times\":10}.", json!({ "mode": one_of(&LiquifyMode::ALL.map(|m| m.name())[..7], "Default push"), "points": points("The brush's path, canvas px"), "size": n("Brush diameter px, default the current brush size"), "strength": n("Percent 0-100, default 60"), "times": n("How many times it goes along the path, 1-100"), "frame": frame(), "layer": layer() }), &["points"]),
        tool("duplicate_layer", "Copy an animation layer (its drawing in every frame) just above it, and make the copy active. E.g. {\"layer\":\"Head\"}.", json!({ "layer": layer() }), &[]),
        tool("merge_layers", "Merge a layer into the one below it (in every frame, looking the same), or with `all`:true make all visible layers one (hidden layers are removed). E.g. {\"layer\":\"Shading\"}.", json!({ "layer": layer(), "all": b("Flatten: every visible layer becomes one") }), &[]),
        tool("add_picture", "Put a picture (PNG, JPEG, WebP..., or a picture in the project's media) on a new layer of the animation, on one frame: a sketch to trace, a photo, a texture. It is painted on as pixels, scaled to fit the canvas unless `width` or `scale` is given. For a background behind everything, set_background is simpler. E.g. {\"picture\":\"C:/art/sketch.png\",\"opacity\":40,\"name\":\"Sketch\"}.", json!({ "picture": s("Absolute path, or a picture's media name or id"), "x": n("Its center, canvas px; default the middle"), "y": n(""), "width": n("Width px (height follows)"), "scale": n("Or a scale: 1 = its own size"), "name": s("Layer name; default the picture's"), "opacity": n("Layer opacity percent, default 100"), "still": b("Show it on every frame"), "frame": frame() }), &["picture"]),
        tool("add_text", "Write text on an animation layer as paint (a new layer by default). (x, y) is the top of the first line: its left end, middle or right end as `align` says. list_fonts gives the fonts. E.g. {\"text\":\"POW!\",\"x\":960,\"y\":200,\"align\":\"center\",\"font\":\"Impact\",\"size\":220,\"color\":[226,40,40]}.", json!({ "text": s("\\n for new lines"), "x": n("Canvas px; default the middle"), "y": n("Canvas px"), "font": s("Default Segoe UI"), "bold": b(""), "italic": b(""), "size": n("px, default 120"), "color": rgba("Default the current color"), "align": one_of(&["left", "center", "right"], "Default left"), "line_spacing": n("Default 1"), "layer": s("Existing layer to write on; default a new layer"), "frame": frame() }), &["text"]),
        tool("pick_color", "The color seen at a spot of an animation frame, background included (the app's eyedropper). `use`:true also draws with it from now on. E.g. {\"x\":300,\"y\":420}.", json!({ "x": n("Canvas px from the left"), "y": n("Canvas px from the top"), "use": b("Make it the current color"), "frame": frame() }), &["x", "y"]),
        tool("set_guide", "Drawing guide shown over the animation canvas, with drawing assist: grid, isometric or perspective lines that strokes keep to, or symmetry that mirrors every stroke. It also applies to the draw tool. Turn `assist` off to only show the lines, or `kind` off for no guide. Symmetry: vertical (left-right), horizontal, quadrant or radial (8 slices); `rotational` turns the copies instead of mirroring. E.g. {\"kind\":\"symmetry\",\"symmetry\":\"vertical\"} draws faces and vases by halves; {\"kind\":\"perspective\",\"vanishing\":[[400,300],[1600,300]]}. Guides never show in snapshots or exports.", json!({ "kind": one_of(&GuideKind::ALL.map(|k| k.name()), ""), "assist": b("Strokes follow the guide"), "size": n("Gap between lines, 4-2000 px"), "opacity": n("Of the lines, percent"), "color": rgba("Of the lines"), "center": list_of("[x, y] canvas px of the guide's middle"), "symmetry": one_of(&Symmetry::ALL.map(|k| k.name()), ""), "rotational": b("Turn the copies around the center"), "vanishing": points("1-3 vanishing points [x, y] in canvas px (they may be off the canvas)") }), &[]),
        tool("change_canvas", "Flip, turn, crop or resize the whole animation canvas with every drawing on it, as one undo step. (set_animation changes the size without touching the drawings.) E.g. {\"action\":\"flip_x\"}, {\"action\":\"crop\",\"rect\":[200,100,1200,800]} (a box larger than the canvas extends it) or {\"action\":\"resize\",\"width\":1280,\"height\":720}.", json!({ "action": one_of(&["flip_x", "flip_y", "turn_right", "turn_left", "crop", "resize"], ""), "rect": list_of("For crop: [x, y, width, height] px"), "width": n("For resize"), "height": n("For resize; leave one out to keep the shape") }), &["action"]),
        tool("export_psd", "Save an animation frame as a layered Photoshop file (.psd) with layer names, opacity and blend modes, for Photoshop, Procreate, Krita and others. E.g. {\"path\":\"C:/art/hero.psd\"}.", json!({ "path": s("Absolute path ending in .psd (overwritten if it exists)"), "frame": frame() }), &["path"]),
        tool("get_palettes", "The user's color palettes (shared by every project) and the colors drawn with lately in any project, newest first (`recent`, at most 10).", json!({}), &[]),
        tool("save_palette", "Make or change a color palette: give `colors`, or `picture` to take the main colors of a picture. A palette by that name is replaced, or with `add`:true the colors go after the ones it has (ones already there are skipped). At most 30 colors. E.g. {\"name\":\"Sunset\",\"colors\":[[255,94,58],[255,149,0],[88,30,90]]}, then {\"name\":\"Sunset\",\"colors\":[[20,20,60]],\"add\":true} for one more.", json!({ "name": s("1-40 characters"), "colors": points("[[r, g, b], ...] 0-255"), "picture": s("Absolute path of a picture"), "count": n("With `picture`: how many colors, default 10"), "add": b("Keep the palette's colors and add these") }), &["name"]),
        tool("delete_palette", "Delete one of the user's color palettes.", json!({ "name": s("") }), &["name"]),
    ]
}

/// Drawing-tool options of set_draw_tool that only matter to the user's own strokes.
pub(crate) fn touch_named(v: &str) -> Result<halos_core::Touch, String> {
    halos_core::Touch::parse(v).ok_or_else(|| format!("no touch {v}: {}", halos_core::Touch::ALL.map(|t| t.name()).join(", ")))
}

pub(crate) fn tool_options(h: &mut dyn Host, args: &Value) -> Result<(), String> {
    let mut st = h.project().view.draw.clone();
    let was = st.clone();
    for (key, slot) in [("quick_shape", &mut st.quick_shape), ("textured_eraser", &mut st.textured_eraser), ("frame_bar", &mut st.frames_open), ("tray", &mut st.tray_open), ("colors_card", &mut st.colors_open), ("fill_all_layers", &mut st.fill.all_layers), ("on_mask", &mut st.on_mask), ("mask_show", &mut st.mask_show)] {
        if let Some(v) = get(args, key) {
            *slot = v.as_bool().ok_or_else(|| format!("`{key}` is true or false"))?;
        }
    }
    if let Some(v) = f32_arg(args, "fill_tolerance") {
        st.fill.tolerance = v.clamp(0.0, 100.0);
    }
    if let Some(v) = f32_arg(args, "fill_gap") {
        st.fill.gap = v.clamp(0.0, halos_core::drawing::GAP_MAX as f32) as u32;
    }
    if let Some(v) = get(args, "liquify_mode").and_then(Value::as_str) {
        st.liquify = LiquifyMode::parse(v).ok_or_else(|| format!("no liquify mode {v}: {}", LiquifyMode::ALL.map(|m| m.name()).join(", ")))?;
    }
    if let Some(v) = get(args, "touch").and_then(Value::as_str) {
        st.touch = touch_named(v)?;
    }
    if let Some(v) = get(args, "lasso").and_then(Value::as_str) {
        st.lasso = LassoKind::ALL.into_iter().find(|k| k.label().eq_ignore_ascii_case(v)).ok_or("`lasso` is freehand, rectangle, ellipse or automatic")?;
    }
    let p = &mut st.pixel;
    for (key, slot) in [("round_tip", &mut p.round), ("pixel_perfect", &mut p.perfect), ("tile", &mut p.tile), ("shape_filled", &mut st.figure_filled), ("gradient_radial", &mut st.radial)] {
        if let Some(v) = get(args, key) {
            *slot = v.as_bool().ok_or_else(|| format!("`{key}` is true or false"))?;
        }
    }
    match get(args, "pixel_pressure") {
        None => {}
        Some(Value::Bool(on)) => p.pressure = *on,
        Some(v) => (p.press, p.pressure) = (crate::tools::press_arg(v, p.press).map_err(|e| format!("`pixel_pressure` {e}"))?, true),
    }
    if let Some(v) = f32_arg(args, "pixel_size") {
        p.size = pixel_size(v, "pixel_size")?;
    }
    if let Some(v) = get(args, "ink").and_then(Value::as_str) {
        p.ink = ink_named(v)?;
    }
    for (key, slot) in [("shade", &mut p.shade), ("density", &mut p.density)] {
        if let Some(v) = f32_arg(args, key) {
            *slot = v.clamp(1.0, 100.0);
        }
    }
    if let Some(v) = get(args, "shape").and_then(Value::as_str) {
        st.figure = halos_core::pixel::Figure::parse(v).ok_or("`shape` is line, rectangle or ellipse")?;
    }
    if get(args, "gradient_to").is_some_and(|v| v == "nothing") {
        st.gradient_to = None;
    } else if let Some(c) = crate::tools::color_arg(args, "gradient_to")? {
        st.gradient_to = Some([c[0], c[1], c[2]]);
    }
    if st != was {
        h.project_mut().view.draw = st;
    }
    Ok(())
}

pub(crate) fn pixel_size(v: f32, key: &str) -> Result<u32, String> {
    let max = halos_core::pixel::PEN_MAX;
    (1.0..=max as f32).contains(&v).then_some(v.round() as u32).ok_or(format!("`{key}` is 1-{max} px on pixel art"))
}

pub(crate) fn ink_named(s: &str) -> Result<halos_core::pixel::Ink, String> {
    halos_core::pixel::Ink::parse(s).ok_or("`ink` is paint, lighten, darken or dither".into())
}

pub(crate) fn options_json(st: &DrawState) -> Value {
    let p = &st.pixel;
    json!({ "pixel": { "size": p.size, "ink": p.ink.name(), "round_tip": p.round, "pixel_perfect": p.perfect, "shade": p.shade, "density": p.density, "pressure": p.pressure, "pressure_settings": p.press, "tile": p.tile }, "shape": st.figure.name(), "shape_filled": st.figure_filled, "gradient_radial": st.radial, "gradient_to": st.gradient_to, "quick_shape": st.quick_shape, "textured_eraser": st.textured_eraser, "frame_bar": st.frames_open, "tray": st.tray_open, "colors_card": st.colors_open, "fill_tolerance": st.fill.tolerance, "fill_gap": st.fill.gap, "fill_all_layers": st.fill.all_layers, "liquify_mode": st.liquify.name(), "lasso": st.lasso.label().to_lowercase(), "touch": st.touch.name(), "on_mask": st.on_mask, "mask_show": st.mask_show })
}

pub(crate) fn guide_json(d: &Drawing) -> Value {
    let g = &d.guides;
    match g.kind {
        GuideKind::Off => json!("off"),
        GuideKind::Symmetry => json!({ "kind": "symmetry", "symmetry": g.symmetry.name(), "rotational": g.rotational, "assist": g.assist }),
        k => json!({ "kind": k.name(), "size": g.size, "assist": g.assist }),
    }
}

pub(crate) fn nums<const N: usize>(args: &Value, key: &str) -> Result<Option<[f32; N]>, String> {
    let Some(v) = get(args, key) else { return Ok(None) };
    let a: Vec<f32> = serde_json::from_value(v.clone()).map_err(|_| format!("`{key}` is {N} numbers"))?;
    <[f32; N]>::try_from(a).map(Some).map_err(|_| format!("`{key}` is {N} numbers"))
}

fn pairs(args: &Value, key: &str) -> Result<Option<Vec<[f32; 2]>>, String> {
    get(args, key).map(|v| serde_json::from_value(v.clone()).map_err(|_| format!("`{key}` is a list of [x, y]"))).transpose()
}

pub(crate) fn flag(args: &Value, key: &str) -> bool {
    get(args, key).and_then(Value::as_bool).unwrap_or(false)
}

/// The frame a tool works on: `frame`, or the current one.
pub(crate) fn frame_of(h: &dyn Host, d: &Drawing, args: &Value) -> Result<usize, String> {
    match get(args, "frame") {
        Some(v) => frame_number(d, v, false),
        None => Ok(h.project().view.draw.frame_shown(d, h.playhead())),
    }
}

/// Puts `art` on a new layer above the active one, in frame `fi` (every frame when
/// `still`), as one undo step. Returns the layer.
fn on_new_layer(h: &mut dyn Host, mut d: Drawing, fi: usize, name: Option<String>, art: Raster, setup: impl FnOnce(&mut halos_core::DrawLayer)) -> Result<halos_core::Id, String> {
    let at = h.project().view.draw.active_layer(&d).and_then(|id| d.layer_index(id)).unwrap_or(0);
    let id = d.insert_layer(at, name);
    let i = d.layer_index(id).expect("added");
    setup(&mut d.layers[i]);
    let still = d.layers[i].still;
    for (k, f) in d.frames.iter_mut().enumerate() {
        if still || k == fi {
            f.set_cel(id, art.clone());
        }
    }
    apply(h, Edit::SetDrawing(d))?;
    h.project_mut().view.draw.layer = Some(id);
    Ok(id)
}

/// `None` when there's no such tool here.
pub(crate) fn call(h: &mut dyn Host, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "move_drawing" => move_drawing(h, args),
        "select_area" => select_area(h, args),
        "copy_drawing" => copy_drawing(h, args),
        "adjust_drawing" => adjust(h, args),
        "liquify" => liquify(h, args),
        "duplicate_layer" => duplicate(h, args),
        "merge_layers" => merge(h, args),
        "add_picture" => add_picture(h, args),
        "add_text" => add_text(h, args),
        "pick_color" => pick_color(h, args),
        "set_guide" => set_guide(h, args),
        "change_canvas" => change_canvas(h, args),
        "export_psd" => export_psd(h, args),
        "get_palettes" => {
            let mut draw = h.project().view.draw.clone();
            let lib = h.brushes();
            draw.recall_colors(&lib.recent);
            Ok(json!({ "palettes": lib.palettes, "recent": draw.recent }))
        }
        "save_palette" => save_palette(h, args),
        "delete_palette" => delete_palette(h, args),
        _ => return None,
    })
}

fn move_drawing(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (fi, layer) = cel_target(h, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let scale_arg = |k: &str, def: f32| -> Result<f32, String> {
        match get(args, k) {
            Some(v) => {
                let s = v.as_f64().ok_or_else(|| format!("`{k}` must be a number"))? as f32;
                if !s.is_finite() || s <= 0.0 || s > 20.0 {
                    return Err(format!("`{k}` must be between 0 (exclusive) and 20 (flip_x and flip_y mirror)"));
                }
                Ok(s)
            }
            None => Ok(def),
        }
    };
    let base = scale_arg("scale", 1.0)?;
    let (mut sx, mut sy) = (scale_arg("scale_x", base)?, scale_arg("scale_y", base)?);
    if flag(args, "flip_x") {
        sx = -sx;
    }
    if flag(args, "flip_y") {
        sy = -sy;
    }
    let deg = f32_arg(args, "rotate").unwrap_or(0.0);
    let by = [f32_arg(args, "dx").unwrap_or(0.0).round(), f32_arg(args, "dy").unwrap_or(0.0).round()];
    let f = &seq(h).drawing.frames[fi];
    let fid = f.id;
    let mut l = lift(f.cel(layer).unwrap_or(&Raster::default()), f.vectors(layer), h.project().view.draw.selected(w, ht).map(|s| &**s), w, ht);
    l.hard = seq(h).drawing.pixel_art;
    let Some(b) = l.bounds() else {
        let place = if l.selection.is_some() { " inside the selection (select_area {\"clear\":true} removes it)" } else { "" };
        return Err(format!("nothing is drawn on {} in frame {}{place}", layer_name(h, layer), fi + 1));
    };
    let how = if let Some(c) = pairs(args, "corners")? {
        Reshape::Bend { from: b, to: Bend::Corners(c.try_into().map_err(|_| "`corners` is 4 points: top left, top right, bottom right, bottom left")?) }
    } else if let Some(m) = pairs(args, "mesh")? {
        Reshape::Bend { from: b, to: Bend::Net(m.try_into().map_err(|_| "`mesh` is 16 points: a 4x4 net, row by row")?) }
    } else if flag(args, "fit") {
        Reshape::fit(b, w, ht)
    } else {
        let center = nums::<2>(args, "center")?.unwrap_or([(b[0] + b[2]) * 0.5, (b[1] + b[3]) * 0.5]);
        Reshape::Affine { center, scale: [sx, sy], turn: deg.to_radians(), by }
    };
    if let Reshape::Bend { to, .. } = &how
        && !to.points().iter().flatten().all(|v| v.is_finite() && v.abs() < 32768.0)
    {
        return Err("a point is too far off the canvas".into());
    }
    let (r, v, sel) = l.put(&how);
    // The whole layer takes its mask along.
    let mask = seq(h).drawing.layers.iter().find(|x| x.id == layer).and_then(|x| x.mask).filter(|_| l.selection.is_none());
    let mask = mask.and_then(|m| Some((m, halos_core::photo::moved_mask(seq(h).drawing.frames[fi].cel(m)?, &how, l.hard))));
    let changed = match mask {
        Some((m, raster)) => {
            apply(h, Edit::Batch(vec![Edit::SetCel { frame: fid, layer, raster: r, vectors: Some(v) }, Edit::SetCel { frame: fid, layer: m, raster, vectors: None }]))?;
            true
        }
        None => set_cel(h, fid, layer, r, Some(v))?,
    };
    if let Some(s) = sel {
        h.project_mut().view.draw.selection = Some(std::sync::Arc::new(s));
    }
    let now = seq(h).drawing.frames[fi].layer_bounds(layer);
    Ok(json!({ "frame": fi + 1, "layer": layer_name(h, layer), "moved": by, "scaled": [sx, sy], "rotated": deg, "was_box": b, "drawing_box": now, "changed": changed }))
}

fn select_area(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (w, ht) = (seq(h).width, seq(h).height);
    if flag(args, "clear") {
        h.project_mut().view.draw.selection = None;
        return Ok(json!({ "selection": null }));
    }
    let now = h.project().view.draw.selected(w, ht).cloned();
    let area = {
        let d = drawing(h);
        let looks = || -> Result<Raster, String> {
            let fi = frame_of(h, &d, args)?;
            let id = match get(args, "layer").and_then(Value::as_str) {
                Some(k) => layer_id(&d, k)?,
                None => h.project().view.draw.active_layer(&d).ok_or("the animation has no layers")?,
            };
            Ok(d.frames[fi].looks(id, w, ht).map(|r| r.into_owned()).unwrap_or_default())
        };
        if let Some(r) = nums::<4>(args, "rect")? {
            Some(Selection::rect(w, ht, r))
        } else if let Some(e) = nums::<4>(args, "ellipse")? {
            Some(Selection::ellipse(w, ht, e))
        } else if let Some(p) = pairs(args, "points")? {
            if p.len() < 3 {
                return Err("an outline needs at least 3 points".into());
            }
            Some(Selection::polygon(w, ht, &p))
        } else if let Some([x, y]) = nums::<2>(args, "at")? {
            Some(Selection::by_color(&looks()?, w, ht, x as i32, y as i32, f32_arg(args, "tolerance").unwrap_or(12.0).clamp(0.0, 100.0) / 100.0))
        } else if flag(args, "subject") {
            Some(halos_core::cutout::subject(&looks()?, w, ht).ok_or("no clear subject found on that layer: select it by `points` or `at`")?)
        } else if flag(args, "drawn") {
            Some(Selection::of_drawing(&looks()?, w, ht))
        } else if flag(args, "all") {
            Some(Selection::all(w, ht))
        } else {
            None
        }
    };
    let how = match get(args, "mode").and_then(Value::as_str) {
        Some(m) => Join::parse(m).ok_or("`mode` is replace, add, remove or intersect")?,
        None => Join::Replace,
    };
    let mut sel = match (area, now) {
        (Some(a), Some(n)) => n.joined(&a, how),
        (Some(a), None) if how == Join::Remove => a.inverted(),
        (Some(a), None) => a,
        // Only changing the one there is.
        (None, Some(n)) if get(args, "invert").is_some() || get(args, "feather").is_some() => (*n).clone(),
        (None, _) => return Err("give an area: `rect`, `ellipse`, `points`, `at`, `subject`, `drawn` or `all` (or `clear`)".into()),
    };
    if flag(args, "invert") {
        sel = sel.inverted();
    }
    if let Some(f) = f32_arg(args, "feather").filter(|f| *f > 0.0) {
        sel = sel.feathered(f.min(500.0));
    }
    if seq(h).drawing.pixel_art {
        sel = sel.hardened();
    }
    let Some(b) = sel.bounds() else {
        h.project_mut().view.draw.selection = None;
        return Err("that selects nothing (coordinates are canvas px from the top-left); there is no selection now".into());
    };
    h.project_mut().view.draw.selection = Some(std::sync::Arc::new(sel));
    Ok(json!({ "selection": { "x": b[0], "y": b[1], "width": b[2] - b[0], "height": b[3] - b[1] } }))
}

fn copy_drawing(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (fi, layer) = cel_target(h, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let mut d = drawing(h);
    let to = match get(args, "to_frame") {
        Some(v) => frame_number(&d, v, false)?,
        None => fi,
    };
    let f = &d.frames[fi];
    let l = lift(f.cel(layer).unwrap_or(&Raster::default()), f.vectors(layer), h.project().view.draw.selected(w, ht).map(|s| &**s), w, ht);
    if l.bounds().is_none() {
        return Err(format!("nothing to copy: nothing is drawn there on {} in frame {}", layer_name(h, layer), fi + 1));
    }
    if flag(args, "cut") {
        d.frames[fi].set_art(layer, l.rest.clone(), Vec::new());
        d.sync_still(fi);
    }
    let target = match get(args, "to_layer").and_then(Value::as_str) {
        Some(k) => {
            let id = layer_id(&d, k)?;
            if d.layers.iter().any(|l| l.id == id && l.locked) {
                return Err(format!("{k} is locked"));
            }
            id
        }
        None => {
            let at = d.layer_index(layer).expect("found");
            d.insert_layer(at, get(args, "name").and_then(Value::as_str).map(str::to_string))
        }
    };
    let f = &mut d.frames[to];
    let r = f.cel(target).cloned().unwrap_or_default().under(&l.raster);
    let mut v = f.vectors(target).to_vec();
    v.extend(l.vectors);
    f.set_art(target, r, v);
    d.sync_still(to);
    if d == seq(h).drawing {
        return Err("it's already there".into());
    }
    apply(h, Edit::SetDrawing(d))?;
    h.project_mut().view.draw.layer = Some(target);
    Ok(json!({ "layer": layer_name(h, target), "frame": to + 1 }))
}

/// The `settings` of `args` for `a`, over the values `v`.
pub(crate) fn settings(a: &crate::adjust::Adjustment, args: &Value, mut v: Vec<f32>) -> Result<Vec<f32>, String> {
    if let Some(s) = get(args, "settings") {
        for (k, x) in s.as_object().ok_or("`settings` is an object of setting name: value")? {
            let i = a.params.iter().position(|p| p.name.eq_ignore_ascii_case(k.trim())).ok_or_else(|| format!("{} has no setting \"{k}\": {}", a.name, a.params.iter().map(|p| p.name).collect::<Vec<_>>().join(", ")))?;
            v[i] = match (x, a.params[i].kind) {
                (Value::Bool(b), _) => f32::from(*b),
                // A choice by name or number.
                (Value::String(s), halos_effects::Kind::Choice(o)) => o.iter().position(|n| n.eq_ignore_ascii_case(s)).ok_or_else(|| format!("\"{k}\" is one of {}", o.join(", ")))? as f32,
                _ => x.as_f64().ok_or_else(|| format!("\"{k}\" is a number"))? as f32,
            };
        }
    }
    Ok(v)
}

/// An adjustment layer's settings by name.
pub(crate) fn settings_json(t: &halos_core::drawing::Tones) -> Value {
    let names = t.adjustment().map_or(&[][..], |a| a.params);
    names.iter().zip(&t.values).map(|(p, v)| (p.name.to_string(), json!(v))).collect::<serde_json::Map<_, _>>().into()
}

fn adjust(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let Some(key) = get(args, "adjustment").and_then(Value::as_str) else {
        return Ok(json!({ "adjustments": crate::adjust::all().iter().map(|a| json!({ "id": a.id, "name": a.name, "settings": a.params.iter().map(|p| {
            let mut j = json!({ "name": p.name, "min": p.min, "max": p.max, "default": p.default, "unit": p.unit });
            if let halos_effects::Kind::Choice(o) = p.kind {
                j["options"] = json!(o);
            }
            j
        }).collect::<Vec<_>>() })).collect::<Vec<_>>() }));
    };
    let a = crate::adjust::find(key).ok_or_else(|| format!("no adjustment {key}: {}", crate::adjust::all().iter().map(|a| a.id).collect::<Vec<_>>().join(", ")))?;
    let v = settings(a, args, a.defaults())?;
    let (fi, layer) = cel_target(h, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let s = seq(h);
    let still = s.drawing.layers.iter().any(|l| l.id == layer && l.still);
    let frames: Vec<usize> = if flag(args, "all_frames") && !still { (0..s.drawing.frames.len()).collect() } else { vec![fi] };
    let mut edits = Vec::new();
    for i in frames {
        let f = &s.drawing.frames[i];
        let Some(art) = f.looks(layer, w, ht) else { continue };
        let limit = h.project().view.draw.limit(&s.drawing, i, layer, w, ht);
        let out = a.run(&art, w, ht, &v, limit.as_ref());
        if out != *art {
            edits.push(Edit::SetCel { frame: f.id, layer, raster: out, vectors: Some(Vec::new()) });
        }
    }
    let n = edits.len();
    if n > 0 {
        apply(h, Edit::Batch(edits))?;
    }
    Ok(json!({ "adjustment": a.id, "layer": layer_name(h, layer), "frames_changed": n, "settings": a.params.iter().zip(&v).map(|(p, v)| (p.name.to_string(), json!(v))).collect::<serde_json::Map<_, _>>() }))
}

fn liquify(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (fi, layer) = cel_target(h, args)?;
    let mode = match get(args, "mode").and_then(Value::as_str) {
        Some(m) => LiquifyMode::parse(m).filter(|m| *m != LiquifyMode::Reconstruct).ok_or_else(|| format!("no mode {m}: {}", LiquifyMode::ALL[..7].iter().map(|m| m.name()).collect::<Vec<_>>().join(", ")))?,
        None => LiquifyMode::Push,
    };
    let pts = stroke_points(args)?;
    if mode == LiquifyMode::Push && pts.len() < 2 {
        return Err("push needs a path of at least 2 points".into());
    }
    let s = seq(h);
    let (w, ht) = (s.width, s.height);
    let size = size_arg(args)?.unwrap_or(h.project().view.draw.size);
    let strength = f32_arg(args, "strength").unwrap_or(60.0).clamp(0.0, 100.0) / 100.0;
    let times = f32_arg(args, "times").unwrap_or(1.0).clamp(1.0, 100.0) as usize;
    let fid = s.drawing.frames[fi].id;
    let Some(art) = s.drawing.frames[fi].looks(layer, w, ht).map(|r| r.into_owned()) else { return Err(format!("nothing is drawn on {} in frame {}", layer_name(h, layer), fi + 1)) };
    let limit = h.project().view.draw.limit(&s.drawing, fi, layer, w, ht);
    let mut out = art.clone();
    let mut l = Liquify::new(&art, w, ht);
    for _ in 0..times {
        for p in &pts {
            l.drag(&mut out, mode, p.x, p.y, size, strength, limit.as_ref());
        }
        l.lift();
    }
    out.prune();
    let changed = out != art && set_cel(h, fid, layer, out, Some(Vec::new()))?;
    Ok(json!({ "frame": fi + 1, "layer": layer_name(h, layer), "mode": mode.name(), "changed": changed }))
}

fn the_layer(h: &dyn Host, d: &Drawing, args: &Value) -> Result<halos_core::Id, String> {
    match get(args, "layer").and_then(Value::as_str) {
        Some(k) => layer_id(d, k),
        None => h.project().view.draw.active_layer(d).ok_or_else(|| "the animation has no layers".to_string()),
    }
}

fn duplicate(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mut d = drawing(h);
    let id = the_layer(h, &d, args)?;
    let new = d.duplicate_layer(id).ok_or("no such layer")?;
    apply(h, Edit::SetDrawing(d))?;
    h.project_mut().view.draw.layer = Some(new);
    Ok(json!({ "id": new, "name": layer_name(h, new) }))
}

fn merge(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mut d = drawing(h);
    let (w, ht) = (seq(h).width, seq(h).height);
    let left = if flag(args, "all") {
        d.flatten(w, ht)
    } else {
        let id = the_layer(h, &d, args)?;
        if let Some(p) = d.merge_problem(id) {
            return Err(p.into());
        }
        d.merge_down(id, w, ht).ok_or("it can't be merged")?
    };
    apply(h, Edit::SetDrawing(d))?;
    h.project_mut().view.draw.layer = Some(left);
    Ok(json!({ "layer": layer_name(h, left), "layers": seq(h).drawing.layers.len() }))
}

fn add_picture(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let key = need_str(args, "picture")?.to_string();
    let (path, title) = if std::path::Path::new(&key).is_file() {
        (key.clone(), std::path::Path::new(&key).file_stem().map(|s| s.to_string_lossy().into_owned()))
    } else {
        let id = media_id(h, &key)?;
        let m = h.project().media(id).expect("found");
        (m.path.clone(), Some(m.name.clone()))
    };
    let img = halos_media::decode::load_image(&path).ok_or_else(|| format!("can't read {key} as a picture"))?;
    let (iw, ih) = img.dimensions();
    let (w, ht) = (seq(h).width, seq(h).height);
    let d = drawing(h);
    let fi = frame_of(h, &d, args)?;
    let fit = (w as f32 / iw as f32).min(ht as f32 / ih as f32);
    let k = f32_arg(args, "width").map(|v| v / iw as f32).or(f32_arg(args, "scale")).unwrap_or(fit.min(1.0));
    if !(k > 0.0 && k <= 20.0) || k * iw.max(ih) as f32 > 20_000.0 {
        return Err("that size is too big or too small".into());
    }
    let (cx, cy) = (f32_arg(args, "x").unwrap_or(w as f32 / 2.0), f32_arg(args, "y").unwrap_or(ht as f32 / 2.0));
    let art = Raster::from_rgba(iw, ih, img.as_raw(), 0, 0).scaled(0.0, 0.0, k, k);
    let art = if d.pixel_art { halos_core::pixel::hardened(&art) } else { art }.translated((cx - iw as f32 * k / 2.0).round() as i32, (cy - ih as f32 * k / 2.0).round() as i32);
    let name = get(args, "name").and_then(Value::as_str).map(str::to_string).or(title);
    let opacity = f32_arg(args, "opacity").unwrap_or(100.0).clamp(0.0, 100.0);
    let still = flag(args, "still");
    let id = on_new_layer(h, d, fi, name, art, |l| (l.opacity, l.still) = (opacity, still))?;
    Ok(json!({ "layer": layer_name(h, id), "id": id, "frame": fi + 1, "size": [iw as f32 * k, ih as f32 * k] }))
}

fn add_text(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let text = need_str(args, "text")?.to_string();
    let (w, ht) = (seq(h).width, seq(h).height);
    let align = match get(args, "align").and_then(Value::as_str).unwrap_or("left") {
        "left" => 0.0,
        "center" => 0.5,
        "right" => 1.0,
        _ => return Err("`align` is left, center or right".into()),
    };
    let def = crate::text::TextLook::default();
    let look = crate::text::TextLook {
        font: get(args, "font").and_then(Value::as_str).map_or(def.font, str::to_string),
        bold: flag(args, "bold"),
        italic: flag(args, "italic"),
        size: f32_arg(args, "size").unwrap_or(def.size),
        color: color_arg(args, "color")?.unwrap_or(h.project().view.draw.color),
        align,
        leading: f32_arg(args, "line_spacing").unwrap_or(1.0),
    };
    let x = f32_arg(args, "x").unwrap_or(w as f32 * if align == 0.0 { 0.1 } else if align == 0.5 { 0.5 } else { 0.9 });
    let y = f32_arg(args, "y").unwrap_or(ht as f32 / 2.0 - look.size / 2.0);
    let mut art = crate::text::draw(&text, &look, x, y)?;
    if seq(h).drawing.pixel_art {
        art = halos_core::pixel::hardened(&art);
    }
    let area = art.bounds();
    let off = area.is_some_and(|b| b[0] < 0.0 || b[1] < 0.0 || b[2] > w as f32 || b[3] > ht as f32);
    let (fi, id) = if get(args, "layer").is_some() {
        let (fi, layer) = cel_target(h, args)?;
        let f = &seq(h).drawing.frames[fi];
        let (fid, r) = (f.id, f.cel(layer).cloned().unwrap_or_default().under(&art));
        set_cel(h, fid, layer, r, None)?;
        (fi, layer)
    } else {
        let d = drawing(h);
        let fi = frame_of(h, &d, args)?;
        let name: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect();
        (fi, on_new_layer(h, d, fi, Some(name), art, |_| {})?)
    };
    let mut out = json!({ "layer": layer_name(h, id), "frame": fi + 1, "text_box": area });
    if off {
        out["note"] = json!("Part of the text is off the canvas: undo, then use a smaller size or another place.");
    }
    Ok(out)
}

fn pick_color(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let num = |k: &str| f32_arg(args, k).ok_or_else(|| format!("`{k}` must be a number (canvas px)"));
    let (x, y) = (num("x")?, num("y")?);
    let d = drawing(h);
    let fi = frame_of(h, &d, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let c = d.color_at(fi, x.floor() as i32, y.floor() as i32, w, ht, &paper(h)).ok_or_else(|| format!("({x}, {y}) is off the canvas: it is {w}x{ht} px"))?;
    if flag(args, "use") {
        h.project_mut().view.draw.color = [c[0], c[1], c[2], 255];
    }
    Ok(json!({ "color": c, "hex": format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]) }))
}

/// What the animation is drawn on.
pub(crate) fn paper(h: &dyn Host) -> halos_core::backdrop::Backdrop {
    let bg = &seq(h).drawing.background;
    let picture = match bg {
        halos_core::backdrop::Background::Picture(id) => crate::tools::background_picture(h, *id),
        _ => None,
    };
    halos_core::backdrop::Backdrop::new(bg, picture)
}

fn set_guide(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (w, ht) = (seq(h).width as f32, seq(h).height as f32);
    let mut d = drawing(h);
    let g = &mut d.guides;
    if let Some(k) = get(args, "kind").and_then(Value::as_str) {
        g.kind = GuideKind::parse(k).ok_or("`kind` is off, grid, isometric, perspective or symmetry")?;
    }
    if let Some(k) = get(args, "symmetry").and_then(Value::as_str) {
        g.symmetry = Symmetry::parse(k).ok_or("`symmetry` is vertical, horizontal, quadrant or radial")?;
        g.kind = GuideKind::Symmetry;
    }
    for (key, slot) in [("assist", &mut g.assist), ("rotational", &mut g.rotational)] {
        if let Some(v) = get(args, key) {
            *slot = v.as_bool().ok_or_else(|| format!("`{key}` is true or false"))?;
        }
    }
    if let Some(v) = f32_arg(args, "size") {
        g.size = v;
    }
    if let Some(v) = f32_arg(args, "opacity") {
        g.opacity = v;
    }
    if let Some(c) = color_arg(args, "color")? {
        g.color = [c[0], c[1], c[2]];
    }
    if let Some([x, y]) = nums::<2>(args, "center")? {
        g.center = [x / w, y / ht];
    }
    if let Some(v) = pairs(args, "vanishing")? {
        if v.is_empty() || v.len() > 3 {
            return Err("1 to 3 vanishing points".into());
        }
        g.vanishing = v.iter().map(|p| [p[0] / w, p[1] / ht]).collect();
        g.kind = GuideKind::Perspective;
    }
    if let Some(p) = g.problem() {
        return Err(p.into());
    }
    if d != seq(h).drawing {
        apply(h, Edit::SetDrawing(d))?;
    }
    Ok(json!({ "guide": guide_json(&seq(h).drawing) }))
}

fn change_canvas(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let s = seq(h);
    let (w, ht) = (s.width, s.height);
    let op = match need_str(args, "action")? {
        "flip_x" => CanvasOp::FlipAcross,
        "flip_y" => CanvasOp::FlipDown,
        "turn_right" => CanvasOp::TurnRight,
        "turn_left" => CanvasOp::TurnLeft,
        "crop" => {
            let [x, y, cw, ch] = nums::<4>(args, "rect")?.ok_or("crop needs `rect` [x, y, width, height]")?;
            CanvasOp::Crop(x.round() as i32, y.round() as i32, cw.round().max(0.0) as u32, ch.round().max(0.0) as u32)
        }
        "resize" => match (f32_arg(args, "width"), f32_arg(args, "height")) {
            (Some(a), Some(b)) => CanvasOp::Resize(a.max(0.0) as u32, b.max(0.0) as u32),
            (Some(a), None) => CanvasOp::Resize(a.max(0.0) as u32, (a.max(0.0) * ht as f32 / w as f32).round() as u32),
            (None, Some(b)) => CanvasOp::Resize((b.max(0.0) * w as f32 / ht as f32).round() as u32, b.max(0.0) as u32),
            (None, None) => return Err("resize needs `width` and/or `height`".into()),
        },
        a => return Err(format!("no action {a}: flip_x, flip_y, turn_right, turn_left, crop, resize")),
    };
    let e = op.edit(s)?;
    apply(h, e)?;
    h.project_mut().view.draw.selection = None;
    Ok(json!({ "size": [seq(h).width, seq(h).height] }))
}

fn export_psd(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let path = std::path::PathBuf::from(need_str(args, "path")?);
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("psd")) {
        return Err("`path` must end in .psd".into());
    }
    let d = drawing(h);
    let fi = frame_of(h, &d, args)?;
    let bytes = halos_core::canvas_ops::psd(seq(h), fi, &paper(h));
    std::fs::write(&path, &bytes).map_err(|e| format!("can't write {}: {e}", path.display()))?;
    Ok(json!({ "path": path.to_string_lossy(), "layers": d.layers.len() + 1, "bytes": bytes.len() }))
}

fn save_palette(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let name = need_str(args, "name")?.trim().to_string();
    let mut p = match (get(args, "colors"), get(args, "picture").and_then(Value::as_str)) {
        (Some(c), None) => Palette { name, colors: serde_json::from_value(c.clone()).map_err(|_| "`colors` is a list of [r, g, b] (0-255)")? },
        (None, Some(path)) => {
            let img = halos_media::decode::load_image(path).ok_or_else(|| format!("can't read {path} as a picture"))?;
            Palette::from_picture(&name, img.as_raw(), f32_arg(args, "count").unwrap_or(10.0).clamp(1.0, 30.0) as usize)
        }
        _ => return Err("give `colors` or `picture`".into()),
    };
    let lib = h.brushes();
    if get(args, "add").and_then(Value::as_bool).unwrap_or(false)
        && let Some(old) = lib.palette(&p.name).cloned()
    {
        let new = std::mem::replace(&mut p, old);
        for c in new.colors {
            if !p.colors.contains(&c) {
                p.colors.push(c);
            }
        }
    }
    lib.put_palette(p.clone())?;
    lib.save()?;
    Ok(json!({ "saved": p }))
}

fn delete_palette(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let name = need(args, "name")?.as_str().ok_or("`name` is text")?.to_string();
    let lib = h.brushes();
    if !lib.remove_palette(&name) {
        return Err(format!("no palette called \"{name}\""));
    }
    lib.save()?;
    Ok(json!({ "deleted": name }))
}

/// Names of the layer blend modes, for update_layer's description.
pub(crate) fn blend_names() -> Vec<&'static str> {
    LayerBlend::ALL.iter().map(|b| b.name()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use crate::tools;

    fn ok(h: &mut Session, name: &str, args: Value) -> Value {
        tools::call(h, name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
    }

    fn fails(h: &mut Session, name: &str, args: Value) -> String {
        tools::call(h, name, &args).expect_err("should be refused")
    }

    fn canvas() -> Session {
        let mut h = Session::default();
        ok(&mut h, "new_project", json!({ "kind": "drawing", "width": 400, "height": 300 }));
        h.project_mut().view.draw.selection = None;
        ok(&mut h, "set_draw_tool", json!({ "brush": "hard_pen", "size": 20, "opacity": 100, "color": [200, 0, 0] }));
        h
    }

    fn px(h: &Session, layer: usize, x: i32, y: i32) -> [u8; 4] {
        let d = &h.project().sequences[h.project().animation_index().unwrap()].drawing;
        d.frames[0].cel(d.layers[layer].id).map_or([0; 4], |r| r.pixel(x, y))
    }

    #[test]
    fn a_drawing_project_opens_on_its_canvas() {
        let mut h = canvas();
        let a = ok(&mut h, "get_animation", json!({}));
        assert_eq!((a["size"].clone(), a["options"]["frame_bar"].clone()), (json!([400, 300]), json!(false)));
        assert_eq!(h.project().kind, halos_core::ProjectKind::Drawing);
    }

    #[test]
    fn a_selection_limits_every_change() {
        let mut h = canvas();
        let s = ok(&mut h, "select_area", json!({ "rect": [100, 0, 100, 300] }));
        assert_eq!(s["selection"], json!({ "x": 100.0, "y": 0.0, "width": 100.0, "height": 300.0 }));
        ok(&mut h, "draw", json!({ "points": [[20, 100], [380, 100]] }));
        assert_eq!((px(&h, 0, 150, 100)[3], px(&h, 0, 50, 100)[3], px(&h, 0, 250, 100)[3]), (255, 0, 0));
        ok(&mut h, "select_area", json!({ "ellipse": [300, 100, 30, 30], "mode": "add" }));
        ok(&mut h, "fill", json!({ "x": 300, "y": 100, "color": [0, 0, 200] }));
        assert_eq!((px(&h, 0, 300, 100), px(&h, 0, 350, 100)[3]), ([0, 0, 200, 255], 0));
        ok(&mut h, "select_area", json!({ "invert": true }));
        assert_eq!(ok(&mut h, "get_animation", json!({}))["selection"], json!([0.0, 0.0, 400.0, 300.0]));
        ok(&mut h, "select_area", json!({ "rect": [0, 200, 50, 50] }));
        assert!(fails(&mut h, "move_drawing", json!({ "dx": 5 })).contains("selection"), "nothing is drawn out there");
        ok(&mut h, "select_area", json!({ "at": [300, 100] }));
        ok(&mut h, "move_drawing", json!({ "dy": 100 }));
        assert_eq!((px(&h, 0, 300, 100)[3], px(&h, 0, 300, 200), px(&h, 0, 150, 100)[3]), (0, [0, 0, 200, 255], 255));
        assert_eq!(ok(&mut h, "get_animation", json!({}))["selection"][1], 170.0, "the selection moved along");
        // Copy it to a new layer, then clear what's selected on the first.
        ok(&mut h, "copy_drawing", json!({ "name": "Ball" }));
        assert_eq!((px(&h, 0, 300, 200), px(&h, 0, 150, 100)[3]), ([0, 0, 200, 255], 0));
        ok(&mut h, "clear_drawing", json!({ "layer": "Layer 1" }));
        assert_eq!((px(&h, 1, 300, 200)[3], px(&h, 1, 150, 100)[3]), (0, 255));
        ok(&mut h, "select_area", json!({ "clear": true }));
        assert!(fails(&mut h, "select_area", json!({})).contains("rect"));
    }

    #[test]
    fn shapes_change_colors_change_and_paint_is_pushed() {
        let mut h = canvas();
        ok(&mut h, "draw", json!({ "points": [[100, 100], [200, 100]] }));
        let r = ok(&mut h, "move_drawing", json!({ "corners": [[50, 50], [350, 50], [350, 250], [50, 250]] }));
        assert_eq!(r["changed"], true);
        assert!(px(&h, 0, 200, 60)[3] > 200 && px(&h, 0, 200, 240)[3] > 200, "stretched over the box");
        assert!(fails(&mut h, "move_drawing", json!({ "corners": [[1, 1]] })).contains("4 points"));
        ok(&mut h, "adjust_drawing", json!({ "adjustment": "hsb", "settings": { "hue": 120 } }));
        assert!(px(&h, 0, 200, 150)[1] > 150, "red became green");
        assert!(ok(&mut h, "adjust_drawing", json!({}))["adjustments"].as_array().unwrap().len() > 15);
        assert!(fails(&mut h, "adjust_drawing", json!({ "adjustment": "hsb", "settings": { "size": 1 } })).contains("Saturation"));
        assert_eq!(px(&h, 0, 385, 150)[3], 0);
        ok(&mut h, "liquify", json!({ "points": [[330, 150], [395, 150]], "size": 100, "strength": 100 }));
        assert!(px(&h, 0, 370, 150)[3] > 150, "paint went along");
        ok(&mut h, "undo", json!({}));
        assert_eq!(px(&h, 0, 370, 150)[3], 0);
        // Clone copies a spot elsewhere.
        ok(&mut h, "draw", json!({ "tool": "clone", "from": [200, 150], "points": [[20, 20]], "size": 30 }));
        assert!(px(&h, 0, 20, 20)[1] > 150);
        assert!(fails(&mut h, "draw", json!({ "tool": "clone", "points": [[20, 20]] })).contains("from"));
    }

    #[test]
    fn symmetry_and_guides_steer_drawing() {
        let mut h = canvas();
        ok(&mut h, "set_guide", json!({ "symmetry": "quadrant" }));
        ok(&mut h, "draw", json!({ "strokes": [{ "points": [[50, 50], [100, 50]] }, { "points": [[50, 100], [100, 100]], "brush": "vector_pen" }] }));
        for (x, y) in [(75, 50), (325, 50), (75, 250), (325, 250)] {
            assert_eq!(px(&h, 0, x, y)[3], 255, "{x},{y}");
        }
        assert_eq!(ok(&mut h, "get_animation", json!({}))["frames"][0]["vector_strokes"]["Layer 1"], 4);
        ok(&mut h, "set_guide", json!({ "kind": "grid", "size": 50 }));
        ok(&mut h, "draw", json!({ "points": [[150, 150], [250, 165]] }));
        assert_eq!((px(&h, 0, 240, 150)[3], px(&h, 0, 240, 170)[3]), (255, 0), "kept level");
        assert!(fails(&mut h, "set_guide", json!({ "size": 1 })).contains("size"));
    }

    #[test]
    fn layers_blend_merge_and_stay_still() {
        let mut h = canvas();
        ok(&mut h, "draw", json!({ "points": [[100, 100], [200, 100]], "color": [200, 200, 0] }));
        ok(&mut h, "duplicate_layer", json!({}));
        ok(&mut h, "update_layer", json!({ "layer": "Layer 1 copy", "blend": "multiply", "reference": true, "still": true }));
        let a = ok(&mut h, "get_animation", json!({}));
        assert_eq!((a["layers"][0]["blend"].clone(), a["layers"][0]["reference"].clone()), (json!("multiply"), json!(true)));
        let c = ok(&mut h, "pick_color", json!({ "x": 150, "y": 100, "use": true }));
        assert_eq!(c["color"], json!([157, 157, 0]), "200 x 200 / 255");
        ok(&mut h, "add_frame", json!({}));
        assert_eq!(ok(&mut h, "get_animation", json!({}))["frames"][1]["drawn"], json!(["Layer 1 copy"]), "on every frame");
        // Drawing on a still layer changes it on both frames.
        ok(&mut h, "draw", json!({ "points": [[100, 200], [200, 200]], "layer": "Layer 1 copy", "frame": 2 }));
        assert_eq!(px(&h, 0, 150, 200)[3], 255);
        ok(&mut h, "set_frame", json!({ "frame": 2, "to": 1 }));
        ok(&mut h, "undo", json!({}));
        ok(&mut h, "merge_layers", json!({ "layer": "Layer 1 copy" }));
        assert_eq!(px(&h, 0, 150, 100), [157, 157, 0, 255]);
        assert!(fails(&mut h, "merge_layers", json!({})).contains("below"));
        assert!(fails(&mut h, "update_layer", json!({ "layer": "Layer 1", "blend": "shiny" })).contains("overlay"));
    }

    #[test]
    fn pictures_text_canvas_and_files() {
        let mut h = canvas();
        let dir = std::env::temp_dir().join(format!("halos-canvas-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pic = dir.join("half.png");
        image::RgbaImage::from_fn(80, 40, |x, _| if x < 40 { image::Rgba([10, 90, 200, 255]) } else { image::Rgba([250, 180, 0, 255]) }).save(&pic).unwrap();
        let r = ok(&mut h, "add_picture", json!({ "picture": pic.to_string_lossy(), "width": 160 }));
        assert_eq!((r["layer"].clone(), px(&h, 0, 150, 150), px(&h, 0, 250, 150)), (json!("half"), [10, 90, 200, 255], [250, 180, 0, 255]));
        if let Some(font) = halos_core::fonts::installed().first() {
            let r = ok(&mut h, "add_text", json!({ "text": "Hello", "font": font, "size": 60, "x": 200, "y": 20, "align": "center" }));
            assert_eq!(r["layer"], "Hello");
        }
        ok(&mut h, "change_canvas", json!({ "action": "turn_right" }));
        assert_eq!(ok(&mut h, "get_animation", json!({}))["size"], json!([300, 400]));
        ok(&mut h, "change_canvas", json!({ "action": "resize", "width": 150 }));
        assert_eq!(ok(&mut h, "get_animation", json!({}))["size"], json!([150, 200]));
        ok(&mut h, "undo", json!({}));
        assert!(fails(&mut h, "change_canvas", json!({ "action": "crop" })).contains("rect"));
        let psd = dir.join("art.psd");
        ok(&mut h, "export_psd", json!({ "path": psd.to_string_lossy() }));
        assert!(std::fs::read(&psd).unwrap().starts_with(b"8BPS"));

        // Palettes, in a library of the test's own.
        let mut h = canvas();
        *h.brushes() = halos_core::BrushLibrary::load(&dir.join("brushes.ron"));
        let p = ok(&mut h, "save_palette", json!({ "name": "Flag", "picture": pic.to_string_lossy(), "count": 2 }));
        assert_eq!(p["saved"]["colors"].as_array().unwrap().len(), 2);
        assert_eq!(ok(&mut h, "get_palettes", json!({}))["palettes"][0]["name"], "Flag");
        let p = ok(&mut h, "save_palette", json!({ "name": "flag", "colors": [[1, 2, 3], [4, 5, 6], [1, 2, 3]], "add": true }));
        assert_eq!((p["saved"]["name"].as_str(), p["saved"]["colors"].as_array().unwrap().len()), (Some("Flag"), 4), "added after the two it had");
        h.brushes().recent = vec![[9, 9, 9]];
        assert_eq!(ok(&mut h, "get_palettes", json!({}))["recent"], json!([[9, 9, 9]]), "colors used in other projects");
        ok(&mut h, "delete_palette", json!({ "name": "flag" }));
        ok(&mut h, "set_draw_tool", json!({ "brush": "Leaves", "fill_gap": 8, "liquify_mode": "pinch" }));
        assert_eq!(ok(&mut h, "get_animation", json!({}))["options"]["liquify_mode"], "pinch");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn color_goes_under_reference_lines_without_leaking() {
        let mut h = canvas();
        // A box with a break in it, on its own layer.
        ok(&mut h, "draw", json!({ "size": 4, "color": [0, 0, 0], "strokes": [{ "points": [[195, 80], [120, 80], [120, 220], [280, 220], [280, 80], [205, 80]] }] }));
        ok(&mut h, "update_layer", json!({ "layer": "Layer 1", "name": "Lines", "reference": true }));
        ok(&mut h, "add_layer", json!({ "name": "Color" }));
        ok(&mut h, "update_layer", json!({ "layer": "Color", "move": "down" }));
        ok(&mut h, "fill", json!({ "x": 200, "y": 150, "gap": 12, "color": [250, 200, 0] }));
        assert_eq!((px(&h, 1, 200, 150), px(&h, 1, 50, 50)[3]), ([250, 200, 0, 255], 0));
    }
}
