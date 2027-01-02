//! Optical Flare (`set_flare`): a bright light shining into the lens, on any clip or an
//! adjustment layer. The effect itself is `halos_effects::flare`.

use halos_core::{Edit, TrackKind};
use halos_effects::flare::{self, LOOKS, STYLE, p};
use serde_json::{Value, json};

use crate::Host;
use crate::tools::{ToolDef, apply, b, clip_of, color_arg, f32_arg, get, n, new_effect, s, seq, t, time_arg, tool};

pub const NAME: &str = "set_flare";

/// The numbers, by the name an agent gives them.
const NUMBERS: [(&str, usize); 16] = [
    ("x", p::X),
    ("y", p::Y),
    ("brightness", p::BRIGHTNESS),
    ("size", p::SIZE),
    ("glow", p::GLOW),
    ("rays", p::RAYS),
    ("streak", p::STREAK),
    ("halo", p::HALO),
    ("ghosts", p::GHOSTS),
    ("rotation", p::ROTATION),
    ("ray_count", p::RAY_COUNT),
    ("streak_length", p::STREAK_LENGTH),
    ("blades", p::BLADES),
    ("fringe", p::FRINGE),
    ("flicker", p::FLICKER),
    ("flicker_speed", p::FLICKER_SPEED),
];

fn key_of(name: &str) -> String {
    name.to_lowercase().replace(' ', "_")
}

pub fn list() -> Vec<ToolDef> {
    vec![tool(
        NAME,
        "Optical Flare: a bright light shining into the lens (lens flare), added to the picture as light. Adds the effect to a clip, or changes the one it has; only what you give changes. To light a whole scene put it on an adjustment layer (add_adjustment_layer); on a title or logo it stays with it when that moves. Start with a `look`: warm_sun (default), blue_streak (a long blue anamorphic line), soft_glow (no rays), starburst (strong star), old_lens (ring and many ghosts), night_lamp (small street light); it sets everything except place, brightness, rotation and flicker, and other values given in the same call win over it. `x`/`y` place the light in percent across the clip (0,0 its top-left corner, 100,100 bottom-right; -100 to 200, so it can come in from outside): put it on a lamp, the sun or a glint that is in the picture. The ghosts line up from the light through the middle of the frame, so they show best when the light isn't in the middle. `brightness` percent 0-400 (keyframe 0 -> 100 to switch it on), `size` percent 5-400, `color` [r,g,b] (the middle stays white). The parts, each percent 0-300, 0 = off: `glow`, `rays`, `streak` (the long line), `halo` (ring), `ghosts` (iris shapes). Finer: `rotation` degrees (rays, streak and ghost shapes), `ray_count` 2-32, `streak_length` percent 10-400, `blades` 3-16 (corners of the ghosts), `fringe` 0-100 (color splitting), `flicker` percent 0-100 with `flicker_speed` in Hz (0.1-30). With keyframe:true the numbers are keyframed at `at`, to move or fade the light. Values are also effects.N.params.M for set_property and set_curve. Check with snapshot. E.g. {\"clip\":\"Sunset\",\"look\":\"warm_sun\",\"x\":22,\"y\":18}, then to sweep it: {\"clip\":\"Sunset\",\"x\":-10,\"at\":0,\"keyframe\":true} and {\"clip\":\"Sunset\",\"x\":70,\"at\":\"4s\",\"keyframe\":true}.",
        json!({
            "clip": s("Clip id, or its unique name"),
            "look": json!({ "type": "string", "enum": LOOKS.iter().map(|l| key_of(l.name)).collect::<Vec<_>>() }),
            "x": n("Light across the clip, percent"), "y": n("Light down the clip, percent"),
            "brightness": n("Percent, 0-400"), "size": n("Percent, 5-400"),
            "color": json!({ "type": "array", "items": { "type": "number" }, "description": "[r, g, b] 0-255" }),
            "glow": n("Percent, 0-300"), "rays": n("Percent, 0-300"), "streak": n("Percent, 0-300"), "halo": n("Percent, 0-300"), "ghosts": n("Percent, 0-300"),
            "rotation": n("Degrees"), "ray_count": n("2-32"), "streak_length": n("Percent, 10-400"), "blades": n("3-16"), "fringe": n("0-100"),
            "flicker": n("Percent, 0-100"), "flicker_speed": n("Hz, 0.1-30"),
            "on": b("Switch the effect on or off"), "remove": b("Take the flare off the clip"),
            "at": t("Sequence time of the keyframe; default the playhead"), "keyframe": b("Keyframe the numbers given"),
        }),
        &["clip"],
    )]
}

/// Adds an Optical Flare to a clip or changes the one it has.
pub fn call(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mut c = clip_of(h, args, "clip")?;
    if seq(h).find_clip(c.id).is_some_and(|(t, _)| t.kind == TrackKind::Audio) {
        return Err("a flare goes on a clip on a video track".into());
    }
    let there = c.effects.iter().position(|e| e.kind == flare::ID);
    if get(args, "remove").and_then(Value::as_bool).unwrap_or(false) {
        let i = there.ok_or("this clip has no flare")?;
        c.effects.remove(i);
        apply(h, Edit::ReplaceClip { clip: c })?;
        return Ok(json!({ "removed": true }));
    }
    let spec = halos_effects::catalog::effect(flare::ID).expect("in the catalog");
    let mut values: Vec<(usize, f32)> = Vec::new();
    if let Some(name) = get(args, "look").and_then(Value::as_str) {
        let l = flare::look_named(name).ok_or_else(|| format!("no look \"{name}\": {}", LOOKS.iter().map(|l| key_of(l.name)).collect::<Vec<_>>().join(", ")))?;
        values.extend(STYLE.iter().copied().zip(l.v));
    }
    for (name, i) in NUMBERS {
        if let Some(v) = f32_arg(args, name) {
            let s = &spec.params[i];
            if !(s.min..=s.max).contains(&v) {
                return Err(format!("`{name}` goes from {} to {}", s.min, s.max));
            }
            values.push((i, v));
        }
    }
    if let Some(rgba) = color_arg(args, "color")? {
        values.extend((0..3).map(|k| (p::COLOR + k, rgba[k] as f32)));
    }
    let i = there.unwrap_or_else(|| {
        c.effects.push(new_effect(flare::ID, None).expect("in the catalog"));
        c.effects.len() - 1
    });
    let rel = time_arg(h, args, "at")?.unwrap_or(h.playhead()) - c.start;
    let key = get(args, "keyframe").and_then(Value::as_bool).unwrap_or(false);
    let fx = &mut c.effects[i];
    for (k, v) in values {
        let param = &mut fx.params[k];
        if key && !param.is_animated() {
            param.toggle_animation(rel);
        }
        param.set_at(rel, v);
    }
    if let Some(on) = get(args, "on").and_then(Value::as_bool) {
        fx.enabled = on;
    }
    let fx = fx.clone();
    apply(h, Edit::ReplaceClip { clip: c })?;
    let now: Vec<f32> = fx.params.iter().map(|v| v.at(rel as f32)).collect();
    let mut light: serde_json::Map<String, Value> = NUMBERS.iter().map(|(name, k)| (name.to_string(), json!(now[*k]))).collect();
    light.insert("color".into(), json!(&now[p::COLOR..p::COLOR + 3]));
    Ok(json!({
        "effect": i,
        "added": there.is_none(),
        "on": fx.enabled,
        "look": flare::look_of(&now).map_or("custom".into(), |l| key_of(LOOKS[l].name)),
        "light": light,
        "params": spec.params.iter().enumerate().map(|(k, s)| json!({ "property": format!("effects.{i}.params.{k}"), "name": s.name, "keyframed": fx.params[k].is_animated() })).collect::<Vec<_>>(),
    }))
}
