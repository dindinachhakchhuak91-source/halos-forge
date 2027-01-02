//! Photo editing tools: adjustment layers, layer masks, taking things out of a picture and
//! hiding its background. Listed and called through [`crate::tools`].

use halos_core::drawing::Tones;
use halos_core::paint::Raster;
use halos_core::{Edit, Id, cutout, heal, photo};
use serde_json::{Value, json};

use crate::Host;
use crate::canvas_tools::{flag, frame_of, one_of, settings, settings_json};
use crate::tools::{ToolDef, apply, b, cel_target, drawing, get, layer_id, layer_name, n, need_str, s, seq, set_cel, tool};

pub(crate) const NAMES: [&str; 4] = ["adjust_layer", "layer_mask", "remove_object", "remove_background"];

pub(crate) fn list() -> Vec<ToolDef> {
    let frame = || n("Animation only: frame number from 1, default the current frame");
    let layer = || s("Layer id or name, default the active layer");
    vec![
        tool("adjust_layer", "Change light and color without touching the picture: adds an adjustment layer above the active layer (or `above`), which changes everything under it and can be changed again, hidden or removed at any time. The best way to edit a photo. `adjustment` is light (Exposure, Contrast, Highlights, Shadows, Whites, Blacks: each -100 to 100), vibrance (Vibrance, Saturation), temperature_tint (white balance), curves, levels, hsb, color_balance, black_white, gradient_map, invert, posterize...; adjust_drawing without arguments lists all their settings. `auto`:true instead balances the light by itself (or says it's fine). If something is selected (select_area), it only works there; draw with `mask`:true on it keeps more parts out. To change one that is there, give its `layer` and only the `settings` that change. update_layer sets its opacity, blend, visible and `clip`:true (only affects the layer below it). E.g. {\"adjustment\":\"light\",\"settings\":{\"Shadows\":40,\"Highlights\":-30}} or {\"layer\":\"Light\",\"settings\":{\"Exposure\":10}}.", json!({ "adjustment": s("What a new layer does: id or name"), "settings": json!({ "type": "object", "description": "Setting name: value" }), "auto": b("A new layer that balances the light by itself"), "layer": s("An adjustment layer to change, instead of adding one"), "above": s("Layer the new one goes above, default the active one"), "name": s("Name for a new one") }), &[]),
        tool("layer_mask", "A layer's mask hides parts of it without erasing them. `action`: add (with a selection only what's selected stays visible; without one all of it does), hide or show (what's selected, or everything), invert, apply (erase what's hidden and take the mask off), remove (everything shows again). For soft or freehand edges paint on it: draw, draw_shape, draw_gradient and fill take `mask`:true (hides) and `show`:true (brings back). get_image tells which layers have one. E.g. select_area {\"ellipse\":[600,400,300,350],\"feather\":40}, then {\"action\":\"add\"}: a soft vignette cut.", json!({ "action": one_of(&["add", "hide", "show", "invert", "apply", "remove"], ""), "layer": layer(), "frame": frame() }), &["action"]),
        tool("remove_object", "Take something out of a photo: what's selected on the layer is filled in from the picture around it, as one undo step. Select it first with select_area, a little generously, or give a `rect`. For small spots, draw {\"tool\":\"heal\",\"points\":[...],\"size\":30} heals what it passes over. It copies texture from nearby, so it suits things on grass, walls, sky or water; check with snapshot. E.g. {\"rect\":[820,400,90,160]}.", json!({ "rect": json!({ "type": "array", "items": { "type": "number" }, "description": "[x, y, width, height] px instead of the selection" }), "layer": layer(), "frame": frame() }), &[]),
        tool("remove_background", "Hide what's behind the subject of a photo with a layer mask (nothing is erased: layer_mask remove brings it back). It goes by color and shape, not by knowing what things are: it works well when the subject stands out from what's at the top and sides of the picture, and says so when it finds none. Check with snapshot, then fix edges with draw {\"mask\":true} and {\"mask\":true,\"show\":true}. select_area {\"subject\":true} selects the subject instead. Save with a see-through background as .png. E.g. {}.", json!({ "layer": layer(), "frame": frame() }), &[]),
    ]
}

/// `None` when there's no such tool here.
pub(crate) fn call(h: &mut dyn Host, name: &str, args: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "adjust_layer" => adjust_layer(h, args),
        "layer_mask" => layer_mask(h, args),
        "remove_object" => remove_object(h, args),
        "remove_background" => remove_background(h, args),
        _ => return None,
    })
}

fn adjust_layer(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mut d = drawing(h);
    let (w, ht) = (seq(h).width, seq(h).height);
    let done = |h: &dyn Host, id: Id| {
        let l = seq(h).drawing.layers.iter().find(|l| l.id == id).expect("there");
        let t = l.adjust.as_ref().expect("an adjustment");
        json!({ "layer": l.name, "id": id, "adjustment": t.what, "settings": settings_json(t) })
    };
    if let Some(k) = get(args, "layer").and_then(Value::as_str) {
        let i = d.layer_index(layer_id(&d, k)?).expect("found");
        let l = &mut d.layers[i];
        let Some(t) = &mut l.adjust else { return Err(format!("{} isn't an adjustment layer. Leave `layer` out to add one", l.name)) };
        if l.locked {
            return Err(format!("{} is locked", l.name));
        }
        let mut a = t.adjustment().ok_or("unknown adjustment")?;
        if let Some(k) = get(args, "adjustment").and_then(Value::as_str) {
            let to = find(k)?;
            if to.id != a.id {
                (a, *t) = (to, Tones::new(to));
            }
        }
        t.values = a.fitted(&settings(a, args, t.values.clone())?);
        let id = l.id;
        if d != seq(h).drawing {
            apply(h, Edit::SetDrawing(d))?;
        }
        return Ok(done(h, id));
    }
    let tones = if flag(args, "auto") {
        let fi = frame_of(h, &d, args)?;
        match halos_core::adjust::auto(&d.flattened(fi, w, ht)) {
            Some((a, values)) => Tones { what: a.id.into(), values },
            None => return Ok(json!({ "layer": null, "note": "The light is fine as it is: nothing was added" })),
        }
    } else {
        let a = find(get(args, "adjustment").and_then(Value::as_str).ok_or("give `adjustment` (light, vibrance, curves...), or `auto`:true, or the `layer` to change")?)?;
        Tones { what: a.id.into(), values: a.fitted(&settings(a, args, a.layer_defaults())?) }
    };
    let above = match get(args, "above").and_then(Value::as_str) {
        Some(k) => Some(layer_id(&d, k)?),
        None => h.project().view.draw.active_layer(&d),
    };
    let hidden = photo::hidden_outside(h.project().view.draw.selected(w, ht).map(|s| &**s));
    let id = d.add_adjust_layer(above, tones, hidden);
    if let Some(v) = get(args, "name").and_then(Value::as_str).filter(|v| !v.trim().is_empty()) {
        let i = d.layer_index(id).expect("added");
        d.layers[i].name = v.trim().to_string();
    }
    apply(h, Edit::SetDrawing(d))?;
    h.project_mut().view.draw.layer = Some(id);
    Ok(done(h, id))
}

fn find(key: &str) -> Result<&'static halos_core::adjust::Adjustment, String> {
    let all = || halos_core::adjust::all().iter().filter(|a| a.is_layer()).map(|a| a.id).collect::<Vec<_>>().join(", ");
    match halos_core::adjust::find(key) {
        Some(a) if a.is_layer() => Ok(a),
        Some(a) => Err(format!("{} can't be a layer: run it on the picture with adjust_drawing. Layers: {}", a.name, all())),
        None => Err(format!("no adjustment {key}: {}", all())),
    }
}

fn layer_mask(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let action = need_str(args, "action")?;
    let mut d = drawing(h);
    let fi = frame_of(h, &d, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let id = match get(args, "layer").and_then(Value::as_str) {
        Some(k) => layer_id(&d, k)?,
        None => h.project().view.draw.active_layer(&d).ok_or("there are no layers")?,
    };
    let l = d.layers.iter().find(|l| l.id == id).expect("found").clone();
    let sel = h.project().view.draw.selected(w, ht).cloned();
    let need = || l.mask.ok_or(format!("{} has no mask: {{\"action\":\"add\"}} first", l.name));
    let now = |m: Id| d.frames[fi].cel(m).cloned().unwrap_or_default();
    let whole = || sel.as_deref().cloned().unwrap_or_else(|| halos_core::Selection::all(w, ht));
    let painted = match action {
        "add" => {
            d.add_mask(id, photo::hidden_outside(sel.as_deref()));
            None
        }
        "hide" | "show" => {
            let m = need()?;
            Some((m, photo::cover_mask(&now(m), &whole(), action == "show")))
        }
        "invert" => {
            let m = need()?;
            Some((m, photo::inverted_mask(&now(m), w, ht)))
        }
        "apply" | "remove" if l.adjust.is_some() => return Err("an adjustment layer keeps its mask; {\"action\":\"show\"} clears it".into()),
        "apply" => {
            need()?;
            d.bake_mask(id, w, ht);
            None
        }
        "remove" => {
            need()?;
            d.drop_mask(id);
            None
        }
        _ => return Err("`action` is add, hide, show, invert, apply or remove".into()),
    };
    let changed = match painted {
        Some((m, r)) => {
            let f = seq(h).drawing.frames[fi].id;
            set_cel(h, f, m, r, None)?
        }
        None => {
            apply(h, Edit::SetDrawing(d))?;
            true
        }
    };
    let now = &seq(h).drawing;
    let mask = now.layers.iter().find(|l| l.id == id).and_then(|l| l.mask);
    Ok(json!({ "layer": l.name, "mask": mask.is_some(), "hides": mask.is_some_and(|m| now.frames[fi].cel(m).is_some_and(|r| !r.is_empty())), "changed": changed }))
}

/// The picture on a layer; an error when there's none.
fn picture(h: &mut dyn Host, args: &Value) -> Result<(usize, Id, Raster), String> {
    let (fi, layer) = cel_target(h, args)?;
    let r = seq(h).drawing.frames[fi].cel(layer).filter(|r| !r.is_empty()).cloned();
    r.map(|r| (fi, layer, r)).ok_or_else(|| format!("there's no picture on {}", layer_name(h, layer)))
}

fn remove_object(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (w, ht) = (seq(h).width, seq(h).height);
    let area = match crate::canvas_tools::nums::<4>(args, "rect")? {
        Some(r) => halos_core::Selection::rect(w, ht, r),
        None => h.project().view.draw.selected(w, ht).map(|s| (**s).clone()).ok_or("select what should go first (select_area), or give `rect`")?,
    };
    if area.is_empty() {
        return Err("that selects nothing".into());
    }
    let (fi, layer, art) = picture(h, args)?;
    let limit = seq(h).drawing.paint_limit(fi, layer, w, ht);
    // A little past the edge, where its color still shows.
    let out = heal::heal(&art, w, ht, &area.feathered(3.0), limit.as_ref()).ok_or("there's nothing around it to fill it in with: select less")?;
    let f = seq(h).drawing.frames[fi].id;
    let changed = set_cel(h, f, layer, out, None)?;
    h.project_mut().view.draw.selection = None;
    Ok(json!({ "layer": layer_name(h, layer), "changed": changed }))
}

fn remove_background(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let (_, layer, art) = picture(h, args)?;
    let (w, ht) = (seq(h).width, seq(h).height);
    let s = cutout::subject(&art, w, ht).ok_or("no clear subject found: select it with select_area, then layer_mask {\"action\":\"add\"}")?;
    let mut d = drawing(h);
    d.add_mask(layer, photo::hidden_outside(Some(&s)));
    apply(h, Edit::SetDrawing(d))?;
    let b = s.bounds().unwrap_or_default();
    Ok(json!({ "layer": layer_name(h, layer), "subject": { "x": b[0], "y": b[1], "width": b[2] - b[0], "height": b[3] - b[1] } }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use crate::tools::call;

    fn ok(h: &mut Session, name: &str, args: Value) -> Value {
        call(h, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// The finished picture's color at (x, y), straight.
    fn at(h: &Session, x: i32, y: i32) -> [u8; 4] {
        let s = seq(h);
        s.drawing.flattened(0, s.width, s.height).pixel(x, y)
    }

    /// A gray wall with an orange ball in front, opened as a file.
    fn photo() -> Session {
        let dir = halos_scratch::dir().join(format!("halos-photo-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("ball.png");
        let px: Vec<u8> = (0..300u32 * 200).flat_map(|i| if ((i % 300) as f32 - 150.0).hypot((i / 300) as f32 - 100.0) < 50.0 { [220, 120, 30, 255] } else { [90, 100, 110, 255] }).collect();
        halos_media::save::picture(&p, &px, 300, 200, 90).unwrap();
        let mut h = Session::default();
        ok(&mut h, "open_image", json!({ "path": p.to_string_lossy() }));
        std::fs::remove_dir_all(dir).ok();
        h
    }

    #[test]
    fn adjustment_layers_change_and_undo_without_touching_the_picture() {
        let mut h = photo();
        let r = ok(&mut h, "adjust_layer", json!({ "adjustment": "light", "settings": { "Exposure": 40 } }));
        assert_eq!((r["layer"].as_str(), r["settings"]["Exposure"].as_f64()), (Some("Light"), Some(40.0)));
        assert!(at(&h, 5, 5)[0] > 110, "{:?}", at(&h, 5, 5));
        // Changed later, only what's given.
        ok(&mut h, "adjust_layer", json!({ "layer": "Light", "settings": { "exposure": -40 } }));
        assert!(at(&h, 5, 5)[0] < 75);
        let l = ok(&mut h, "get_image", json!({}))["layers"].clone();
        assert_eq!((l[0]["adjustment"].as_str(), l[0]["settings"]["Exposure"].as_f64(), l[1]["name"].as_str()), (Some("light"), Some(-40.0), Some("ball")));
        // Kept off a part of the picture by painting on its mask.
        ok(&mut h, "draw", json!({ "points": [[5, 5], [60, 5]], "size": 40, "brush": "hard_pen" }));
        assert_eq!(at(&h, 5, 5), [90, 100, 110, 255], "an adjustment is painted on its mask");
        ok(&mut h, "draw", json!({ "points": [[5, 5], [60, 5]], "size": 60, "brush": "hard_pen", "show": true }));
        assert!(at(&h, 5, 5)[0] < 75);
        assert!(call(&mut h, "adjust_drawing", &json!({ "adjustment": "invert" })).unwrap_err().contains("adjust_layer"));
        ok(&mut h, "update_layer", json!({ "layer": "Light", "visible": false }));
        assert_eq!(at(&h, 5, 5), [90, 100, 110, 255]);
        // Only where something is selected; auto; and what can't be one.
        ok(&mut h, "select_area", json!({ "rect": [0, 0, 150, 200] }));
        ok(&mut h, "adjust_layer", json!({ "adjustment": "invert", "above": "ball", "name": "Flip" }));
        assert_eq!((at(&h, 5, 5), at(&h, 290, 5)), ([165, 155, 145, 255], [90, 100, 110, 255]));
        ok(&mut h, "select_area", json!({ "clear": true }));
        assert_eq!(ok(&mut h, "adjust_layer", json!({ "auto": true }))["adjustment"], "levels");
        assert!(call(&mut h, "adjust_layer", &json!({ "adjustment": "gaussian_blur" })).unwrap_err().contains("adjust_drawing"));
        assert!(call(&mut h, "adjust_layer", &json!({ "layer": "ball" })).is_err());
        ok(&mut h, "undo", json!({}));
        assert_eq!(seq(&h).drawing.layers.len(), 3);
    }

    #[test]
    fn the_background_is_hidden_and_comes_back() {
        let mut h = photo();
        let r = ok(&mut h, "remove_background", json!({}));
        assert!((r["subject"]["width"].as_f64().unwrap() - 100.0).abs() < 8.0, "{r}");
        assert_eq!((at(&h, 5, 5)[3], at(&h, 150, 100)), (0, [220, 120, 30, 255]));
        assert_eq!(ok(&mut h, "get_image", json!({}))["layers"][0]["mask"], json!(true));
        // Fixed by hand, with fill, and moved along with the layer.
        ok(&mut h, "draw", json!({ "mask": true, "show": true, "points": [[5, 5]], "size": 20, "brush": "hard_pen" }));
        assert_eq!(at(&h, 5, 5)[3], 255);
        ok(&mut h, "fill", json!({ "mask": true, "x": 150, "y": 100 }));
        assert_eq!(at(&h, 150, 100)[3], 0);
        ok(&mut h, "fill", json!({ "mask": true, "show": true, "x": 150, "y": 100 }));
        ok(&mut h, "move_drawing", json!({ "dx": 40 }));
        assert_eq!((at(&h, 105, 100)[3], at(&h, 235, 100)), (0, [220, 120, 30, 255]));
        ok(&mut h, "undo", json!({}));
        ok(&mut h, "layer_mask", json!({ "action": "invert" }));
        assert_eq!((at(&h, 290, 190)[3], at(&h, 150, 100)[3]), (255, 0));
        ok(&mut h, "layer_mask", json!({ "action": "remove" }));
        assert_eq!(at(&h, 150, 100)[3], 255);
        assert!(call(&mut h, "layer_mask", &json!({ "action": "invert" })).unwrap_err().contains("add"));
        assert!(call(&mut h, "draw", &json!({ "mask": true, "points": [[1, 1]] })).unwrap_err().contains("layer_mask"));
        // From a selection, faded with a gradient, then made final.
        assert!(ok(&mut h, "select_area", json!({ "subject": true }))["selection"]["x"].as_f64().unwrap() > 90.0);
        ok(&mut h, "layer_mask", json!({ "action": "add" }));
        ok(&mut h, "select_area", json!({ "clear": true }));
        ok(&mut h, "draw_gradient", json!({ "mask": true, "from": [100, 0], "to": [200, 0] }));
        let a = at(&h, 150, 100)[3];
        assert!((100..156).contains(&a), "half hidden: {a}");
        ok(&mut h, "layer_mask", json!({ "action": "apply" }));
        assert!(seq(&h).drawing.layers[0].mask.is_none() && at(&h, 150, 100)[3] == a);
    }

    #[test]
    fn things_are_taken_out_and_touched_up() {
        let mut h = photo();
        assert!(call(&mut h, "remove_object", &json!({})).unwrap_err().contains("select"));
        ok(&mut h, "select_area", json!({ "ellipse": [150, 100, 54, 54] }));
        ok(&mut h, "remove_object", json!({}));
        let near = |p: [u8; 4]| p.iter().zip([90, 100, 110, 255]).all(|(a, b)| a.abs_diff(b) < 6);
        assert!(near(at(&h, 150, 100)) && near(at(&h, 110, 100)), "{:?}", at(&h, 150, 100));
        ok(&mut h, "undo", json!({}));
        // The Heal brush, on a spot.
        ok(&mut h, "draw", json!({ "points": [[30, 30]], "size": 8, "brush": "hard_pen", "color": [0, 0, 0] }));
        ok(&mut h, "draw", json!({ "tool": "heal", "points": [[26, 30], [34, 30]], "size": 18 }));
        assert!(near(at(&h, 30, 30)), "{:?}", at(&h, 30, 30));
        // Touch Up.
        ok(&mut h, "draw", json!({ "tool": "touch", "touch": "lighten", "points": [[40, 150], [80, 150]], "size": 40 }));
        assert!(at(&h, 60, 150)[0] > 100 && at(&h, 60, 60) == [90, 100, 110, 255], "{:?}", at(&h, 60, 150));
        ok(&mut h, "draw", json!({ "tool": "touch", "touch": "fade", "points": [[150, 100]], "size": 40 }));
        let p = at(&h, 150, 100);
        assert!(p[0] - p[2] < 150, "{p:?}");
        assert!(call(&mut h, "draw", &json!({ "tool": "touch", "touch": "sparkle", "points": [[1, 1]] })).unwrap_err().contains("lighten"));
        // The workspace's own switch.
        assert_eq!(ok(&mut h, "get_image", json!({}))["mode"], "edit");
        assert_eq!(ok(&mut h, "set_image", json!({ "mode": "paint" }))["mode"], "paint");
        assert_eq!(ok(&mut h, "set_image", json!({ "mode": "pixel_art" }))["pixel_art"], json!(true));
        assert!(call(&mut h, "draw", &json!({ "tool": "heal", "points": [[1, 1]] })).is_err());
    }

    #[test]
    fn psd_files_carry_the_mask() {
        let mut h = photo();
        let bytes = |h: &Session| halos_core::canvas_ops::psd(seq(h), 0, &crate::canvas_tools::paper(h));
        let plain = bytes(&h).len();
        ok(&mut h, "remove_background", json!({}));
        ok(&mut h, "adjust_layer", json!({ "adjustment": "invert" }));
        let b = bytes(&h);
        assert!(b.len() > plain && b.windows(2).any(|w| w == [0xff, 0xfe]), "a mask channel");
    }

    #[test]
    fn the_pen_fills_outlines_selects_and_masks() {
        let mut h = photo();
        let tri = json!([[20, 20], [100, 20], [100, 100], [20, 100]]);
        ok(&mut h, "draw_path", json!({ "points": tri, "color": [200, 0, 0], "opacity": 100 }));
        assert_eq!((at(&h, 60, 60), at(&h, 60, 15)), ([200, 0, 0, 255], [90, 100, 110, 255]));
        ok(&mut h, "undo", json!({}));
        ok(&mut h, "draw_path", json!({ "points": tri, "color": [200, 0, 0], "opacity": 100, "smooth": true }));
        assert_eq!(at(&h, 60, 12), [200, 0, 0, 255], "smooth sides bulge out");
        ok(&mut h, "undo", json!({}));
        ok(&mut h, "set_draw_tool", json!({ "tool": "pen", "brush": "hard_pen" }));
        ok(&mut h, "draw_path", json!({ "as": "outline", "closed": false, "points": [[20, 20], [100, 20], [100, 100]], "size": 8, "color": [0, 0, 0], "opacity": 100 }));
        assert_eq!((at(&h, 60, 20), at(&h, 60, 60)), ([0, 0, 0, 255], [90, 100, 110, 255]));
        ok(&mut h, "undo", json!({}));
        assert_eq!(ok(&mut h, "draw_path", json!({ "as": "select", "points": tri }))["selection"]["width"].as_f64(), Some(80.0));
        ok(&mut h, "select_area", json!({ "clear": true }));
        ok(&mut h, "draw_path", json!({ "as": "mask", "points": tri }));
        assert_eq!((at(&h, 60, 60)[3], at(&h, 200, 60)[3]), (255, 0));
        ok(&mut h, "draw_path", json!({ "mask": true, "show": true, "points": [[180, 40], [220, 40], [220, 80], [180, 80]] }));
        assert_eq!((at(&h, 200, 60)[3], at(&h, 260, 60)[3]), (255, 0));
        assert!(call(&mut h, "draw_path", &json!({ "points": [[1, 1], [2, 2]] })).is_err() && call(&mut h, "draw_path", &json!({ "points": [[1], [2], [3]] })).is_err());
        ok(&mut h, "set_image", json!({ "pixel_art": true }));
        assert!(call(&mut h, "draw_path", &json!({ "points": tri })).unwrap_err().contains("draw_shape"));
    }
}
