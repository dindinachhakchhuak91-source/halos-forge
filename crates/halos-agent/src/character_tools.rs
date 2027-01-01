//! Characters: drawn from a few sides, given bones, then turned and moved like 3D. Listed
//! and called through [`crate::tools`]; drawing on a character's pages uses the same tools
//! as the animation (draw, fill, layers...), with `frame` the page number.

use std::path::{Path, PathBuf};

use halos_core::character::motion::{self, Mood, Motion};
use halos_core::character::ops::{self, Group};
use halos_core::character::{Channel, Character, Placed, Pose, Puppet, Role, SavedPose, Template, Track, recolor, rig, sample};
use halos_core::{Edit, Frame, Id, MediaItem, SeqKind, Sequence, Stage, TrackKind};
use serde_json::{Map, Value, json};

use crate::Host;
use crate::canvas_tools::{flag, nums, one_of};
use crate::time::show as show_time;
use crate::tools::{ToolDef, apply, b, color_arg, drawing, f32_arg, frame_number, get, layer_id, n, need_str, rgba, s, seq, t, time_arg, tool};

/// Every tool here works on a character's own sequence.
pub(crate) const NAMES: [&str; 14] = [
    "get_character", "new_character", "open_character", "set_page", "set_part", "recolor_part", "set_bone", "pose_character", "set_pose_keys", "animate_character", "character_talk", "set_character", "use_character", "character_library",
];

const WHOLE: &str = "move_x, move_y (canvas px, + right / down), size (100 = as drawn), look_x, look_y (-100..100, where the eyes look), blink, wink_left, wink_right (0-100 closed), brows (-100 angry/low..100 raised), mouth (0 as drawn, 1 open, 2 wide, 3 round, 4 closed, 5 teeth), open (0-100 jaw), smile (-100..100)";

pub(crate) fn list() -> Vec<ToolDef> {
    let who = || s("Character's name; default the open one, or the only one");
    let at = || t("Time in the character's own animation; default the playhead (frame 0 unless the Animate screen is open)");
    let part = || s("Part (layer) id or name, e.g. \"Left Arm\"");
    let kinds = Template::ALL.map(|k| k.name());
    let roles = Role::ALL.map(|r| r.name());
    let motions = Motion::ALL.map(|m| m.name());
    let moods = Mood::ALL.map(|m| m.name());
    let groups = ["body", "head", "arms", "legs", "face"];
    vec![
        tool("get_character", "A character: a 2D drawing made from a few sides (pages: front, side, back...) that turns, bends and moves like 3D. Lists its pages with their angle and the parts drawn on other pages but not there, parts (its layers) with their bone and colors, bones with where they are on `page`, movements, kept poses, key times, and the names of all characters. The steps are: new_character; draw every page (draw/fill/... with `frame` = page number and `layer` = part, the same part at the same height on each page); check the bones (snapshot with bones:true); then pose_character / animate_character; look with snapshot.", json!({ "character": who(), "page": n("Page whose bone positions to list, from 1; default 1") }), &[]),
        tool("new_character", "Start a character and open it. `kind` gives the usual parts and bones: person (head, hair, body, arms, legs, face), face, animal, object (one part) or blank. `sides` is how many pages to draw: 1, 3 (front to side), 5 (front, 3/4, side, 3/4 back, back; best for most) or 8 (all around, for things whose left and right differ). With fewer than 8, the other side is the mirror of the drawn one. `sample`:true instead opens a finished person to try or change. E.g. {\"name\":\"Mia\",\"kind\":\"person\",\"sides\":5}.", json!({ "name": s("Default the kind"), "kind": one_of(&kinds, "Default person"), "sides": n("1, 2, 3, 4, 5 or 8; default 5"), "up_down": b("Also a page seen from above and one from below"), "sample": b("A finished person instead"), "width": n("Canvas px, default the animation's"), "height": n("Canvas px"), "fps": n("Frames per second") }), &[]),
        tool("open_character", "Open a character and one of its screens in the app: draw (its pages), rig (bones on the pages) or animate (posed over time). Snapshot and the playhead follow: on draw and rig the playhead is the page, on animate it is the time.", json!({ "character": who(), "screen": one_of(&["draw", "rig", "animate"], "Default as it is"), "page": n("Page to show on draw and rig, from 1") }), &[]),
        tool("set_page", "Change a page of a character: start it from another page (`copy_from`, `mirrored` for its mirror image), put its `yaw` right, delete it, or add one at a new angle with `add_yaw` (0 front, 45, 90 side, 135, 180 back; a drawing at an in-between angle makes turning truer there). E.g. {\"add_yaw\":20} or {\"page\":2,\"copy_from\":1}.", json!({ "character": who(), "page": n("Page number from 1"), "copy_from": n("Page to copy all parts from"), "mirrored": b("Copy it mirrored"), "yaw": n("Degrees this page is turned"), "pitch": n("Degrees seen from: + face up, - face down"), "add_yaw": n("Add a page at this angle, 0-359"), "delete": b("Delete the page") }), &[]),
        tool("set_part", "What a part is on the character. `role`: solid (keeps its shape), limb (bends along its bones), face (drawn on the head), eye, iris (moves inside the eye), brow, mouth and the mouth shapes mouth_open, mouth_wide, mouth_round, mouth_closed, mouth_teeth (each drawn on its own part; shown one at a time), behind. `bones`: names it moves with, upper first, e.g. [\"Left Upper Arm\",\"Left Forearm\"]. `loose`: how much it swings after the movement (hair, cloth). `order` on `page`: front, behind or auto (by depth).", json!({ "character": who(), "part": part(), "role": one_of(&roles, "What it is"), "bones": json!({ "type": "array", "items": { "type": "string" } }), "loose": n("Percent 0-100"), "order": one_of(&["front", "behind", "auto"], "On `page`"), "page": n("Page for `order`, from 1") }), &["part"]),
        tool("recolor_part", "Change a part's color on every page at once, and on the matching left/right part: shadows and highlights of that color shift along, outlines stay. get_character lists each part's colors by job (base, line, shadow, highlight). `page` changes only that page, which later changes for all pages then leave alone. E.g. {\"part\":\"Left Arm\",\"to\":[40,120,200]}. (Filling a part with `fill` also goes to all pages while link_colors is on.)", json!({ "character": who(), "part": part(), "from": rgba("Color to change; default the part's base color"), "to": rgba("New color"), "range": n("How different a color may be and still change along, 1-100; default 35"), "page": n("Only this page, from 1") }), &["part", "to"]),
        tool("set_bone", "Move, change, add or remove a bone. Where a bone starts and ends is set per page in canvas px (`from`, `to`, `page`); pages you don't set are worked out from the drawings. Joined bones follow. `add`:true makes a new one (give name, parent, from, to). `smooth` bends as one tube with its parent (elbow, knee); off, it turns on top like a toy's joint. `planted` keeps its end in place when the body moves (a foot on the ground). E.g. {\"bone\":\"Left Forearm\",\"page\":1,\"from\":[812,520],\"to\":[790,660]}.", json!({ "character": who(), "bone": s("Bone's name"), "page": n("Page of from/to, from 1; default 1"), "from": json!({ "type": "array", "items": { "type": "number" }, "description": "[x, y] of its start" }), "to": json!({ "type": "array", "items": { "type": "number" }, "description": "[x, y] of its end" }), "add": b("Make a new bone called `bone`"), "parent": s("Bone it hangs from"), "name": s("New name"), "smooth": b("One tube with its parent"), "softness": n("How far the bend reaches, percent"), "limit": json!({ "type": ["array", "null"], "items": { "type": "number" }, "description": "[least, most] swing in degrees, null for none" }), "planted": b("Its end stays put"), "suggest": b("Forget where it was put on `page`"), "remove": b("Remove it") }), &["bone"]),
        tool("pose_character", "Pose a character at a time; each value you give becomes a key there and the movement between keys is worked out. `bones`: {name: {swing, turn, tilt, stretch}} in degrees from how it was drawn (stretch in percent): swing bends in the picture (+ clockwise), turn spins around the bone like a 3D turn (+ to the right; turn \"Hips\" to turn everything, \"Head\" for the head, \"Left Forearm\" for only that), tilt leans toward the viewer (+) or away. `reach`: {bone: [x,y]} bends the arm or leg so that bone's end gets to that canvas point. `whole` moves the whole character and its face. Example: {\"at\":12,\"bones\":{\"Head\":{\"turn\":40}},\"expression\":\"happy\"}.", json!({ "character": who(), "at": at(), "bones": json!({ "type": "object", "description": "E.g. {\"Head\":{\"turn\":40},\"Left Forearm\":{\"swing\":-60,\"turn\":90}}" }), "reach": json!({ "type": "object", "description": "E.g. {\"Left Forearm\":[600,300]}; give the forearm or shin to place the wrist or ankle" }), "whole": json!({ "type": "object", "description": WHOLE }), "expression": one_of(&moods, "Brows, eyes and mouth together"), "saved": s("Start from this kept pose"), "reset": b("Start from as drawn"), "mirror": b("Swap left and right of the result"), "hold": b("Also key every other value as it is now, so nothing drifts here"), "save_as": s("Keep the pose under this name") }), &[]),
        tool("set_pose_keys", "Move or delete the keys at a time, all or one group: body, head, arms, legs or face. E.g. {\"at\":12,\"to\":18} or {\"at\":24,\"delete\":true,\"group\":\"arms\"}.", json!({ "character": who(), "at": at(), "to": t("Move them here"), "delete": b("Delete them"), "group": one_of(&groups, "Default all"), "clear": b("Delete every key of the group, at any time") }), &[]),
        tool("animate_character", "Add a ready-made movement as ordinary keys you can change after: idle, walk, run (on the spot; key move_x to travel), wave, nod, shake_head, jump, talk, blink, turn_around. `times` repeats it, `strength` 100 is normal. Makes the animation longer if needed and returns where it ends. E.g. {\"movement\":\"walk\",\"times\":4}.", json!({ "character": who(), "movement": one_of(&motions, "Which"), "at": at(), "times": n("Default 1"), "strength": n("Percent 10-300, default 100") }), &["movement"]),
        tool("character_talk", "Lip sync. Give `text` (timed as people talk, or over `seconds`), exact `words` [[start s, end s, \"word\"], ...] from `at`, or `sound`:true to follow how loud the character's sound is (put one on it with add_sound first). Uses the mouth shapes that are drawn, or opens the drawn mouth.", json!({ "character": who(), "at": at(), "text": s("What it says"), "seconds": n("How long `text` takes"), "words": json!({ "type": "array", "items": { "type": "array" } }), "sound": b("Follow the sound") }), &[]),
        tool("set_character", "Settings of a character: `length` of its animation, `step` (how many frames each pose holds: 1 smooth, 2 hand-drawn, 3 snappy), auto_blink, mirror (the sides not drawn are the mirror of those that are), pair_colors (left and right parts recolor together), link_colors (fills go to every page), fps, new `name`.", json!({ "character": who(), "name": s("New name"), "length": t("How long the animation is"), "step": n("1-4"), "auto_blink": b("Blinks on its own"), "mirror": b(""), "pair_colors": b(""), "link_colors": b(""), "fps": n("1-120") }), &[]),
        tool("use_character", "Put a character to use. `in`: video (rendered with its sound to a see-through .mov and put on the video edit at the playhead or `start`; takes a while), file (only the .mov, at `path`) or animation (its frames become a layer of the frame-by-frame animation, to draw over and to put several characters together: `x`, `y` move it in canvas px, `scale` 1 = same size; the same character again replaces its layer).", json!({ "character": who(), "in": one_of(&["video", "file", "animation"], "Where"), "path": s("The .mov file; default beside the project"), "start": t("Time in the video edit or animation"), "x": n("Animation: canvas px"), "y": n("Animation: canvas px"), "scale": n("Animation: default 1") }), &["in"]),
        tool("character_library", "Characters kept for all projects: without arguments their names; `keep`:true keeps the open one, `open`:name adds a kept one to this project, `delete_character`:true removes `character` from this project.", json!({ "character": who(), "keep": b(""), "open": s("Name"), "delete_character": b("Remove it from this project") }), &[]),
    ]
}

/// `None` when there's no such tool here.
pub(crate) fn call(h: &mut dyn Host, name: &str, args: &Value) -> Option<Result<Value, String>> {
    if !NAMES.contains(&name) {
        return None;
    }
    Some(run(h, name, args))
}

fn run(h: &mut dyn Host, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "new_character" => return new_character(h, args),
        "character_library" if !flag(args, "keep") && !flag(args, "delete_character") => return library(h, args),
        _ => {}
    }
    open(h, args)?;
    match name {
        "get_character" => {}
        "open_character" => {
            if let Some(v) = get(args, "screen").and_then(Value::as_str) {
                let to = Stage::parse(v).ok_or("screen is draw, rig or animate")?;
                show(h, to);
            }
            if let Some(v) = get(args, "page") {
                let i = frame_number(&drawing(h), v, false)?;
                if h.project().view.draw.stage == Stage::Animate {
                    show(h, Stage::Draw);
                }
                let at = seq(h).drawing.start_of(i);
                h.set_playhead(at);
            }
        }
        "set_page" => set_page(h, args)?,
        "set_part" => set_part(h, args)?,
        "recolor_part" => {
            let d = drawing(h);
            let (w, ht) = (seq(h).width, seq(h).height);
            let layer = layer_id(&d, need_str(args, "part")?)?;
            let page = get(args, "page").map(|v| frame_number(&d, v, false)).transpose()?;
            let to = color_arg(args, "to")?.ok_or("`to` is the new color")?;
            let from = match color_arg(args, "from")? {
                Some(c) => [c[0], c[1], c[2]],
                None => {
                    let first = page.or_else(|| d.frames.iter().position(|f| f.cel(layer).is_some() || !f.vectors(layer).is_empty())).ok_or("nothing is drawn on this part")?;
                    let all = recolor::colors(&d, first, layer, w, ht);
                    all.iter().find(|j| j.0 == recolor::Job::Base).or(all.first()).ok_or("nothing is drawn on this part")?.1
                }
            };
            let range = f32_arg(args, "range").unwrap_or(recolor::RANGE).clamp(1.0, 100.0);
            let nd = recolor::changed(&d, layer, page, from, [to[0], to[1], to[2]], range).ok_or_else(|| format!("no color near {from:?} on this part: get_character lists its colors"))?;
            let pages: Vec<usize> = d.frames.iter().zip(&nd.frames).enumerate().filter(|(_, (a, b))| a != b).map(|(i, _)| i + 1).collect();
            apply(h, Edit::SetDrawing(nd))?;
            return Ok(json!({ "from": from, "to": &to[..3], "pages_changed": pages }));
        }
        "set_bone" => set_bone(h, args)?,
        "pose_character" => return pose(h, args),
        "set_pose_keys" => {
            let at = when(h, args)?;
            let group = match get(args, "group").and_then(Value::as_str) {
                Some(g) => Some(Group::parse(g).ok_or("group is body, head, arms, legs or face")?),
                None => None,
            };
            let to = time_arg(h, args, "to")?;
            let (clear, delete) = (flag(args, "clear"), flag(args, "delete"));
            if !clear && !delete && to.is_none() {
                return Err("give `to` to move the keys, or `delete`:true".into());
            }
            change(h, |c| {
                let whole = c.clone();
                let mine = |k: &Track| group.is_none_or(|g| Group::of(&whole, k) == g);
                if clear {
                    for t in whole.key_times(Some(&mine)) {
                        c.remove_keys(t, Some(&mine));
                    }
                } else if !whole.key_times(Some(&mine)).contains(&at) {
                    return Err(format!("no keys there; there are keys at frames {:?}", whole.key_times(Some(&mine))));
                } else if delete {
                    c.remove_keys(at, Some(&mine));
                } else if let Some(to) = to {
                    c.move_keys(at, to.max(0), Some(&mine));
                }
                Ok(())
            })?;
        }
        "animate_character" => {
            let at = when(h, args)?;
            let m = need_str(args, "movement")?;
            let m = Motion::parse(m).ok_or_else(|| format!("no movement {m}: {}", Motion::ALL.map(|m| m.name()).join(", ")))?;
            let times = f32_arg(args, "times").unwrap_or(1.0).clamp(1.0, 500.0) as u32;
            let strength = f32_arg(args, "strength").unwrap_or(100.0).clamp(10.0, 300.0) / 100.0;
            let rate = seq(h).rate;
            let end = change(h, |c| motion::apply(c, m, at, times, strength, rate))?;
            return Ok(json!({ "movement": m.name(), "from": show_time(at, rate), "to": show_time(end, rate), "end_frame": end, "length_frames": seq(h).duration() }));
        }
        "character_talk" => {
            let at = when(h, args)?;
            let rate = seq(h).rate;
            let said = if flag(args, "sound") {
                let db = loudness(seq(h), &h.project().media)?;
                change(h, |c| {
                    c.length = c.length.max(db.len() as Frame).min(halos_core::character::MAX_LENGTH);
                    match motion::talk_loudness(c, &db, 0) {
                        0 => Err("that sound is silent".into()),
                        n => Ok(json!({ "frames_talking": n })),
                    }
                })?
            } else {
                let words: Vec<(f64, f64, String)> = match (get(args, "words"), get(args, "text").and_then(Value::as_str)) {
                    (Some(w), _) => serde_json::from_value(w.clone()).map_err(|_| "`words` is a list of [start seconds, end seconds, \"word\"]")?,
                    (_, Some(t)) => motion::spread(t, get(args, "seconds").and_then(Value::as_f64)),
                    _ => return Err("give `text`, `words` or `sound`:true".into()),
                };
                let end = words.last().map_or(0.0, |w| w.1);
                change(h, |c| match motion::talk(c, &words, at, rate) {
                    0 => Err("no words to say".into()),
                    n => Ok(json!({ "words": n, "seconds": (end * 100.0).round() / 100.0 })),
                })?
            };
            return Ok(said);
        }
        "set_character" => {
            let length = time_arg(h, args, "length")?;
            let step = f32_arg(args, "step");
            if step.is_some_and(|s| !(1.0..=4.0).contains(&s)) {
                return Err("step is 1 to 4 frames".into());
            }
            change(h, |c| {
                if let Some(l) = length {
                    c.length = l.clamp(1, halos_core::character::MAX_LENGTH);
                }
                if let Some(s) = step {
                    c.step = s as u32;
                }
                for (k, v) in [("auto_blink", &mut c.auto_blink), ("mirror", &mut c.mirror), ("pair_colors", &mut c.pair_colors), ("link_colors", &mut c.link_colors)] {
                    if let Some(on) = get(args, k).and_then(Value::as_bool) {
                        *v = on;
                    }
                }
                Ok(())
            })?;
            let (name, fps) = (get(args, "name").and_then(Value::as_str), get(args, "fps").and_then(Value::as_f64));
            if name.is_some() || fps.is_some() {
                let s = seq(h);
                let rate = match fps {
                    Some(f) if (1.0..=120.0).contains(&f) => halos_core::FrameRate::animation(f.round() as i64),
                    Some(_) => return Err("`fps` is 1-120".into()),
                    None => s.rate,
                };
                let name = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or(&s.name).to_string();
                let e = Edit::SetSequenceSettings { name, width: s.width, height: s.height, rate };
                apply(h, e)?;
            }
        }
        "use_character" => return use_it(h, args),
        "character_library" => {
            let name = seq(h).name.clone();
            if flag(args, "delete_character") {
                let gone = h.seq_index();
                let to = h.project_mut().ensure_animation();
                h.use_sequence(to);
                h.remove_sequence(gone);
                return Ok(json!({ "removed": name }));
            }
            let dir = ops::library().ok_or("there's no folder for the library")?;
            ops::keep(&dir, seq(h))?;
            return Ok(json!({ "kept": name, "library": ops::kept(&dir) }));
        }
        _ => {}
    }
    Ok(overview(h, args))
}

fn library(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let dir = ops::library().ok_or("there's no folder for the library")?;
    if let Some(name) = get(args, "open").and_then(Value::as_str) {
        let s = ops::fetch(&dir, name)?;
        add(h, s);
        return Ok(overview(h, args));
    }
    Ok(json!({ "library": ops::kept(&dir), "in_project": names(h) }))
}

fn names(h: &dyn Host) -> Vec<String> {
    h.project().characters().map(|i| h.project().sequences[i].name.clone()).collect()
}

/// Opens the character a tool works on.
fn open(h: &mut dyn Host, args: &Value) -> Result<(), String> {
    let p = h.project();
    let i = if let Some(k) = get(args, "character").and_then(Value::as_str) {
        p.characters().find(|i| p.sequences[*i].name.eq_ignore_ascii_case(k) || p.sequences[*i].id.0.to_string() == k).ok_or_else(|| format!("no character {k}: there are {:?}", names(h)))?
    } else if seq(h).kind == SeqKind::Character {
        return Ok(());
    } else {
        let all: Vec<usize> = p.characters().collect();
        match all.as_slice() {
            [] => return Err("there's no character yet: new_character starts one".into()),
            [one] => *one,
            _ => return Err(format!("which `character`? {:?}", names(h))),
        }
    };
    if i != h.seq_index() {
        h.use_sequence(i);
        let v = &mut h.project_mut().view.draw;
        (v.page, v.bone, v.layer) = (0, None, None);
        if v.stage != Stage::Animate {
            h.set_playhead(0);
        }
    }
    Ok(())
}

fn show(h: &mut dyn Host, to: Stage) {
    let now = h.project().view.draw.stage;
    if now == to {
        return;
    }
    let page = h.project().view.draw.frame_shown(&seq(h).drawing, h.playhead());
    let at = if to == Stage::Animate { 0 } else { seq(h).drawing.start_of(page) };
    let v = &mut h.project_mut().view.draw;
    (v.stage, v.page) = (to, page);
    if now == Stage::Animate || to == Stage::Animate {
        h.set_playhead(at);
    }
}

/// `at`, or the playhead while the character is being animated, or the start.
fn when(h: &dyn Host, args: &Value) -> Result<Frame, String> {
    let now = if h.project().view.draw.stage == Stage::Animate { h.playhead() } else { 0 };
    Ok(time_arg(h, args, "at")?.unwrap_or(now).clamp(0, halos_core::character::MAX_LENGTH))
}

fn character(h: &dyn Host) -> Result<&Character, String> {
    seq(h).drawing.character.as_deref().ok_or_else(|| "this isn't a character".into())
}

/// Changes the character as one undo step; an error changes nothing.
fn change<T>(h: &mut dyn Host, f: impl FnOnce(&mut Character) -> Result<T, String>) -> Result<T, String> {
    let mut d = drawing(h);
    let out = f(d.character.as_deref_mut().ok_or("this isn't a character")?)?;
    if d != seq(h).drawing {
        apply(h, Edit::SetDrawing(d))?;
    }
    Ok(out)
}

fn add(h: &mut dyn Host, mut s: Sequence) {
    let base = s.name.clone();
    let mut k = 2;
    while h.project().sequences.iter().any(|x| x.name.eq_ignore_ascii_case(&s.name)) {
        s.name = format!("{base} {k}");
        k += 1;
    }
    h.project_mut().sequences.push(s);
    let i = h.project().sequences.len() - 1;
    start(h, i);
}

fn start(h: &mut dyn Host, i: usize) {
    h.use_sequence(i);
    let v = &mut h.project_mut().view.draw;
    (v.stage, v.page, v.bone, v.layer) = (Stage::Draw, 0, None, None);
    h.set_playhead(0);
}

fn new_character(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let kind = match get(args, "kind").and_then(Value::as_str) {
        Some(k) => Template::parse(k).ok_or_else(|| format!("no kind {k}: {}", Template::ALL.map(|k| k.name()).join(", ")))?,
        None => Template::Person,
    };
    let sides = get(args, "sides").and_then(Value::as_u64).unwrap_or(5) as usize;
    if !halos_core::character::VIEW_COUNTS.contains(&sides) {
        return Err(format!("sides is one of {:?}", halos_core::character::VIEW_COUNTS));
    }
    let name = get(args, "name").and_then(Value::as_str);
    let size = |k: &str| -> Result<Option<u32>, String> {
        match get(args, k).and_then(Value::as_f64) {
            Some(v) if (16.0..=8192.0).contains(&v) => Ok(Some(v as u32)),
            Some(_) => Err(format!("{k} is 16 to 8192 px")),
            None => Ok(None),
        }
    };
    let (w, ht) = (size("width")?, size("height")?);
    let fps = match get(args, "fps").and_then(Value::as_f64) {
        Some(f) if (1.0..=120.0).contains(&f) => Some(halos_core::FrameRate::animation(f.round() as i64)),
        Some(_) => return Err("`fps` is 1-120".into()),
        None => None,
    };
    if flag(args, "sample") {
        let mut s = sample::sample(fps.unwrap_or(halos_core::FrameRate::FPS_24), w.unwrap_or(1920), ht.unwrap_or(1080));
        if let Some(n) = name {
            s.name = n.to_string();
        }
        add(h, s);
        return Ok(overview(h, args));
    }
    let i = h.project_mut().add_character(name.unwrap_or(kind.label()), kind, sides, flag(args, "up_down"));
    let q = &mut h.project_mut().sequences[i];
    (q.width, q.height, q.rate) = (w.unwrap_or(q.width), ht.unwrap_or(q.height), fps.unwrap_or(q.rate));
    start(h, i);
    Ok(overview(h, args))
}

fn set_page(h: &mut dyn Host, args: &Value) -> Result<(), String> {
    let mut d = drawing(h);
    let mut go = None;
    let angle = |k: &str, r: [f32; 2]| -> Result<Option<f32>, String> {
        match f32_arg(args, k) {
            Some(v) if v < r[0] || v > r[1] => Err(format!("`{k}` is {} to {} degrees", r[0], r[1])),
            v => Ok(v),
        }
    };
    let (yaw, pitch) = (angle("yaw", [0.0, 360.0])?, angle("pitch", [-89.0, 89.0])?);
    if let Some(a) = angle("add_yaw", [0.0, 360.0])? {
        go = Some(Character::add_page(&mut d, a % 360.0, pitch.unwrap_or(0.0)).ok_or("that's as many pages as a character can have")?);
    }
    let page = match get(args, "page") {
        Some(v) => Some(frame_number(&d, v, false)?),
        None => go,
    };
    if go.is_none() || get(args, "copy_from").is_some() {
        let i = page.ok_or("which `page`? (or `add_yaw` for a new one)")?;
        let id = d.frames[i].id;
        if flag(args, "delete") {
            if !d.remove_frame(i) {
                return Err("a character keeps at least one page".into());
            }
        } else {
            if let Some(v) = get(args, "copy_from") {
                let from = frame_number(&d, v, false)?;
                if !Character::copy_page(&mut d, from, i, flag(args, "mirrored"), seq(h).width) {
                    return Err("nothing to copy: that page is empty, or it's the same page".into());
                }
            }
            if go.is_none()
                && let Some(v) = d.character.as_deref_mut().and_then(|c| c.views.iter_mut().find(|v| v.frame == id))
            {
                (v.yaw, v.pitch) = (yaw.map_or(v.yaw, |y| y % 360.0), pitch.unwrap_or(v.pitch));
            }
        }
    }
    if d != seq(h).drawing {
        apply(h, Edit::SetDrawing(d))?;
    }
    Ok(())
}

fn set_part(h: &mut dyn Host, args: &Value) -> Result<(), String> {
    let mut d = drawing(h);
    let id = layer_id(&d, need_str(args, "part")?)?;
    let page = get(args, "page").map(|v| frame_number(&d, v, false)).transpose()?.map(|i| d.frames[i].id);
    let l = d.layers.iter().find(|l| l.id == id).cloned().ok_or("no such part")?;
    let c = d.character.as_deref_mut().ok_or("this isn't a character")?;
    let mut p = c.part(&l);
    if let Some(r) = get(args, "role").and_then(Value::as_str) {
        p.role = Role::parse(r).ok_or_else(|| format!("no role {r}: {}", Role::ALL.map(|r| r.name()).join(", ")))?;
    }
    if let Some(v) = get(args, "bones") {
        let all: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| "`bones` is a list of names")?;
        if all.is_empty() {
            return Err("a part needs at least one bone".into());
        }
        p.bones = all.iter().map(|n| bone(c, n)).collect::<Result<_, _>>()?;
    }
    if let Some(v) = f32_arg(args, "loose") {
        p.loose = v.clamp(0.0, 100.0);
    }
    if let Some(o) = get(args, "order").and_then(Value::as_str) {
        let v = match o {
            "front" => 1,
            "behind" => -1,
            "auto" => 0,
            _ => return Err("order is front, behind or auto".into()),
        };
        let f = page.ok_or("`order` needs a `page`")?;
        p.order.retain(|x| x.0 != f);
        if v != 0 {
            p.order.push((f, v));
        }
    }
    *c.part_mut(&l) = p;
    if d != seq(h).drawing {
        apply(h, Edit::SetDrawing(d))?;
    }
    Ok(())
}

fn bone(c: &Character, name: &str) -> Result<Id, String> {
    c.bones
        .iter()
        .find(|b| b.name.eq_ignore_ascii_case(name) || b.id.0.to_string() == name)
        .map(|b| b.id)
        .ok_or_else(|| format!("no bone {name}: {}", c.bones.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", ")))
}

fn set_bone(h: &mut dyn Host, args: &Value) -> Result<(), String> {
    let mut d = drawing(h);
    let page = get(args, "page").map(|v| frame_number(&d, v, false)).transpose()?.unwrap_or(0);
    let f = d.frames[page].id;
    let (from, to) = (nums::<2>(args, "from")?, nums::<2>(args, "to")?);
    let name = need_str(args, "bone")?;
    let now = rig::placed(character(h)?, &d, page, seq(h).width, seq(h).height);
    let c = d.character.as_deref_mut().ok_or("this isn't a character")?;
    let parent = get(args, "parent").and_then(Value::as_str).map(|n| bone(c, n)).transpose()?;
    let id = if flag(args, "add") {
        let (Some(a), Some(b)) = (from, to) else { return Err("a new bone needs `from` and `to` on the page".into()) };
        let up = parent.or(c.bones.first().map(|b| b.id));
        c.add_bone(name, up, f, a, b)?
    } else {
        bone(c, name)?
    };
    let i = c.bone_index(id).ok_or("no such bone")?;
    if flag(args, "remove") {
        if !c.remove_bone(id) {
            return Err("the first bone carries the whole character: it stays".into());
        }
        return apply(h, Edit::SetDrawing(d));
    }
    if !flag(args, "add") {
        if flag(args, "suggest") {
            c.bones[i].at.retain(|p| p.frame != f);
        }
        let mut now = now;
        for (end, at) in [(false, from), (true, to)] {
            let Some(at) = at else { continue };
            match (from, to) {
                // Known from the caller even where Halos can't tell.
                (Some(a), Some(b)) if now[i].is_none() => now[i] = Some(Placed { frame: f, from: a, to: b, by_hand: true }),
                _ if now[i].is_none() => return Err("this bone isn't on that page yet: give both `from` and `to`".into()),
                _ => {}
            }
            rig::move_joint(c, &now, f, i, end, at);
            // What moved so far, for the other end.
            for (k, b) in c.bones.iter().enumerate() {
                if let Some(p) = b.on(f) {
                    now[k] = Some(*p);
                }
            }
        }
        if let Some(p) = parent {
            c.bones[i].parent = Some(p);
        }
    }
    let b = &mut c.bones[i];
    if let Some(v) = get(args, "name").and_then(Value::as_str).filter(|v| !v.trim().is_empty()) {
        b.name = v.trim().to_string();
    }
    for (k, v) in [("smooth", &mut b.smooth), ("planted", &mut b.planted)] {
        if let Some(on) = get(args, k).and_then(Value::as_bool) {
            *v = on;
        }
    }
    if let Some(v) = f32_arg(args, "softness") {
        b.softness = v.clamp(0.0, 100.0);
    }
    if let Some(v) = args.get("limit") {
        b.limit = if v.is_null() { None } else { nums::<2>(args, "limit")?.map(|l| [l[0].min(l[1]), l[0].max(l[1])]) };
    }
    if let Some(p) = c.problem() {
        return Err(p.into());
    }
    if d != seq(h).drawing {
        apply(h, Edit::SetDrawing(d))?;
    }
    Ok(())
}

fn pose(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let at = when(h, args)?;
    let puppet = get(args, "reach").map(|_| Puppet::new(seq(h)).ok_or("nothing is drawn on this character yet")).transpose()?;
    let c0 = character(h)?.clone();
    let before = c0.snapshot(at as f32);
    let mut want: Vec<(Option<Id>, Channel, f32)> = Vec::new();
    if flag(args, "reset") {
        want.extend(before.iter().map(|(b, ch, _)| (*b, *ch, ch.rest())));
    }
    if let Some(n) = get(args, "saved").and_then(Value::as_str) {
        let p = c0.poses.iter().find(|p| p.name.eq_ignore_ascii_case(n)).ok_or_else(|| format!("no kept pose {n}: {:?}", c0.poses.iter().map(|p| &p.name).collect::<Vec<_>>()))?;
        want.extend(p.values.iter().copied());
    }
    if let Some(m) = get(args, "expression").and_then(Value::as_str) {
        let m = Mood::parse(m).ok_or_else(|| format!("no expression {m}: {}", Mood::ALL.map(|m| m.name()).join(", ")))?;
        want.extend(m.values().map(|(ch, v)| (None, ch, v)));
    }
    let num = |k: &str, v: &Value| v.as_f64().map(|v| v as f32).ok_or_else(|| format!("{k} is a number"));
    if let Some(m) = get(args, "whole") {
        for (k, v) in m.as_object().ok_or("`whole` is {name: number}")? {
            let ch = Channel::parse(k).filter(|c| Channel::WHOLE.contains(c)).ok_or_else(|| format!("no value {k} for the whole character: {WHOLE}"))?;
            want.push((None, ch, num(k, v)?));
        }
    }
    if let Some(m) = get(args, "bones") {
        for (name, vals) in m.as_object().ok_or("`bones` is {name: {swing, turn, tilt, stretch}}")? {
            let id = bone(&c0, name)?;
            for (k, v) in vals.as_object().ok_or("a bone's values are {swing, turn, tilt, stretch}")? {
                let ch = Channel::parse(k).filter(|c| Channel::BONE.contains(c)).ok_or_else(|| format!("no value {k} for a bone: swing, turn, tilt or stretch"))?;
                want.push((Some(id), ch, num(k, v)?));
            }
        }
    }
    for (b, ch, v) in &want {
        let r = ch.range();
        if !v.is_finite() || *v < r[0] - 0.01 || *v > r[1] + 0.01 {
            let who = b.and_then(|b| c0.bone(b)).map_or(String::new(), |b| format!("{}: ", b.name));
            return Err(format!("{who}{} is {} to {}", ch.name(), r[0], r[1]));
        }
    }
    let mut reached = Map::new();
    let mirror = flag(args, "mirror");
    let save = get(args, "save_as").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    change(h, |c| {
        for (b, ch, v) in &want {
            c.set(*b, *ch, at, *v, true);
        }
        if let (Some(p), Some(m)) = (&puppet, get(args, "reach")) {
            for (name, v) in m.as_object().ok_or("`reach` is {bone: [x, y]}")? {
                let goal: [f32; 2] = serde_json::from_value(v.clone()).map_err(|_| "`reach` is {bone: [x, y]}")?;
                let id = bone(c, name)?;
                let i = c.bone_index(id).ok_or("no such bone")?;
                let now = Pose::at(c, at as f32);
                // An arm or leg bends as two; anything else turns by itself.
                let chain = if p.rig.bones[i].limb && p.rig.bones[i].parent.is_some_and(|u| p.rig.bones[u].limb) { 2 } else { 1 };
                for (bi, k, v) in p.rig.reach(c, &now, i, goal, chain) {
                    let id = c.bones[bi].id;
                    c.set(Some(id), Channel::BONE[k], at, v, true);
                }
                let got = p.rig.pose(c, &Pose::at(c, at as f32)).bones[i].to;
                let miss = (got[0] - goal[0]).hypot(got[1] - goal[1]);
                reached.insert(name.clone(), json!({ "at": got.map(f32::round), "short_by_px": miss.round() }));
            }
        }
        if mirror {
            let m = c.mirrored_pose(&c.snapshot(at as f32));
            for (b, ch, v) in m {
                if (c.value(b, ch, at as f32) - v).abs() > 1e-3 {
                    c.set(b, ch, at, v, true);
                }
            }
        }
        if flag(args, "hold") {
            let all = c.snapshot(at as f32);
            c.put_pose(&all, at, true);
        }
        c.length = c.length.max((at + 1).min(halos_core::character::MAX_LENGTH));
        if let Some(name) = save {
            let values = c.snapshot(at as f32);
            c.poses.retain(|p| p.name != name);
            c.poses.push(SavedPose { name: name.to_string(), values });
        }
        Ok(())
    })?;
    let c = character(h)?;
    let mut v = json!({ "at_frame": at, "pose": pose_json(c, at), "keys": c.key_times(None) });
    if !reached.is_empty() {
        v["reached"] = Value::Object(reached);
    }
    Ok(v)
}

/// Every value that isn't at rest.
fn pose_json(c: &Character, at: Frame) -> Value {
    let (mut bones, mut whole) = (Map::new(), Map::new());
    for (b, ch, v) in c.snapshot(at as f32) {
        if (v - ch.rest()).abs() < 0.05 {
            continue;
        }
        let v = json!((v as f64 * 10.0).round() / 10.0);
        match b.and_then(|b| c.bone(b)) {
            Some(b) => {
                bones.entry(b.name.clone()).or_insert_with(|| json!({}))[ch.name()] = v;
            }
            None => {
                whole.insert(ch.name().into(), v);
            }
        }
    }
    json!({ "bones": bones, "whole": whole })
}

fn overview(h: &dyn Host, args: &Value) -> Value {
    let s = seq(h);
    let d = &s.drawing;
    let Some(c) = d.character.as_deref() else { return json!({}) };
    let missing = c.missing(d);
    let page = get(args, "page").and_then(|v| frame_number(d, v, false).ok()).unwrap_or(0);
    let placed = rig::placed(c, d, page, s.width, s.height);
    let st = &h.project().view.draw;
    let at = if st.stage == Stage::Animate { h.playhead() } else { 0 };
    json!({
        "name": s.name, "kind": c.kind.name(), "size": [s.width, s.height], "fps": s.rate.as_f64(), "characters": names(h),
        "screen": st.stage.label().to_lowercase(), "page_shown": st.frame_shown(d, h.playhead()) + 1,
        "pages": d.frames.iter().enumerate().map(|(i, f)| {
            let v = c.view_of(f.id);
            json!({ "page": i + 1, "name": v.map(|v| v.name()), "yaw": v.map(|v| v.yaw), "pitch": v.map(|v| v.pitch), "not_drawn": missing.iter().filter(|m| m.0 == i).map(|m| &m.1).collect::<Vec<_>>() })
        }).collect::<Vec<_>>(),
        "parts": d.layers.iter().map(|l| {
            let p = c.part(l);
            let first = d.frames.iter().position(|f| f.cel(l.id).is_some());
            let colors: Map<String, Value> = first.map(|i| recolor::colors(d, i, l.id, s.width, s.height)).unwrap_or_default().into_iter().map(|(j, c)| (j.label().to_lowercase(), json!(c))).collect();
            json!({ "part": l.name, "id": l.id, "role": p.role.name(), "bones": p.bones.iter().filter_map(|b| c.bone(*b)).map(|b| &b.name).collect::<Vec<_>>(), "loose": p.loose, "colors": colors })
        }).collect::<Vec<_>>(),
        "bones_page": page + 1,
        "bones": c.bones.iter().zip(&placed).map(|(b, p)| json!({
            "bone": b.name, "parent": b.parent.and_then(|u| c.bone(u)).map(|u| &u.name),
            "from": p.map(|p| p.from.map(f32::round)), "to": p.map(|p| p.to.map(f32::round)), "placed_by_hand": p.is_some_and(|p| p.by_hand),
            "smooth": b.smooth, "limit": b.limit, "planted": b.planted,
        })).collect::<Vec<_>>(),
        "animation": { "length_frames": c.length, "step": c.step, "auto_blink": c.auto_blink, "keys": c.key_times(None), "pose_at": at, "pose": pose_json(c, at) },
        "links": { "mirror": c.mirror, "pair_colors": c.pair_colors, "link_colors": c.link_colors },
        "kept_poses": c.poses.iter().map(|p| &p.name).collect::<Vec<_>>(),
        "movements": motion::for_kind(c.kind).iter().map(|m| m.name()).collect::<Vec<_>>(),
    })
}

/// A picture of the open character: `page` as drawn, or its pose at `at`. `bones` draws
/// them on top. (pixels, width, height, what it shows)
pub(crate) fn picture(h: &dyn Host, args: &Value, paper: &halos_core::backdrop::Backdrop) -> Result<(Vec<u8>, u32, u32, Value), String> {
    let s = seq(h);
    let d = &s.drawing;
    let c = character(h)?;
    let max_w = get(args, "max_width").and_then(Value::as_u64).unwrap_or(960).clamp(64, 4096) as u32;
    let at = time_arg(h, args, "at")?;
    let stage = h.project().view.draw.stage;
    let page = match get(args, "page") {
        Some(v) => Some(frame_number(d, v, false)?),
        None if at.is_none() && stage != Stage::Animate => Some(d.index_at(h.playhead()).unwrap_or(0)),
        None => None,
    };
    let (mut px, w, ht, lines, what);
    if let Some(i) = page {
        (px, w, ht) = d.render_frame(i, s.width, s.height, max_w, paper);
        lines = rig::placed(c, d, i, s.width, s.height).into_iter().flatten().map(|p| (p.from, p.to)).collect::<Vec<_>>();
        what = json!({ "page": i + 1, "side": c.view_of(d.frames[i].id).map(|v| v.name()) });
    } else {
        let at = at.unwrap_or(h.playhead());
        (px, w, ht) = halos_core::character::puppet::render(s, at as f32, max_w.min(s.width), paper, false).ok_or("nothing is drawn on this character yet")?;
        let p = Puppet::new(s).ok_or("nothing is drawn on this character yet")?;
        lines = p.posed(c, at as f32).bones.iter().map(|b| (b.from, b.to)).collect();
        what = json!({ "at": show_time(at, s.rate), "frame": at, "pose": pose_json(c, at) });
    }
    if flag(args, "bones") {
        let k = w as f32 / s.width as f32;
        let mut dot = |x: f32, y: f32, r: f32, c: [u8; 3]| {
            for yy in (y - r).floor() as i32..=(y + r).ceil() as i32 {
                for xx in (x - r).floor() as i32..=(x + r).ceil() as i32 {
                    if xx >= 0 && yy >= 0 && xx < w as i32 && yy < ht as i32 && (xx as f32 - x).hypot(yy as f32 - y) <= r {
                        let o = (yy as usize * w as usize + xx as usize) * 4;
                        px[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                }
            }
        };
        for (a, b) in lines {
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) * k).ceil().clamp(1.0, 4096.0) as i32;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                dot((a[0] + (b[0] - a[0]) * u) * k, (a[1] + (b[1] - a[1]) * u) * k, 1.0, [230, 60, 60]);
            }
            dot(a[0] * k, a[1] * k, 3.5, [230, 60, 60]);
            dot(b[0] * k, b[1] * k, 2.5, [255, 255, 255]);
        }
    }
    Ok((px, w, ht, what))
}

fn use_it(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let name = seq(h).name.clone();
    match need_str(args, "in")? {
        "animation" => {
            let s = seq(h).clone();
            let scale = f32_arg(args, "scale").unwrap_or(1.0);
            if !(0.01..=20.0).contains(&scale) {
                return Err("scale is 0.01 to 20".into());
            }
            let i = h.project_mut().ensure_animation();
            h.use_sequence(i);
            let start = time_arg(h, args, "start")?.unwrap_or(0).max(0);
            let (d, layer) = ops::bake(&s, seq(h), &name, start, [scale, f32_arg(args, "x").unwrap_or(0.0), f32_arg(args, "y").unwrap_or(0.0)])?;
            apply(h, Edit::SetDrawing(d))?;
            Ok(json!({ "layer": layer, "name": name, "frames": seq(h).drawing.frames.len() }))
        }
        k @ ("video" | "file") => {
            let path = match get(args, "path").and_then(Value::as_str) {
                Some(p) => PathBuf::from(p).with_extension("mov"),
                None => film_path(h.project_path().as_deref(), &name),
            };
            halos_export::character::film(seq(h), &h.project().media, &path, &Default::default())?;
            if k == "file" {
                return Ok(json!({ "path": path.to_string_lossy() }));
            }
            let start = get(args, "start").cloned();
            let i = h.project_mut().ensure_edit();
            h.use_sequence(i);
            let start = match start {
                Some(_) => time_arg(h, args, "start")?,
                None => None,
            };
            place(h, &path, &name, start)
        }
        k => Err(format!("in is video, file or animation, not {k}")),
    }
}

/// Where a character's video goes: beside the project, under a name nothing has.
pub fn film_path(project: Option<&Path>, name: &str) -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or(std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let dir = project.and_then(Path::parent).map_or_else(|| home.join("Videos").join("Halos"), Path::to_path_buf);
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' }).collect();
    let clean = if clean.trim().is_empty() { "Character" } else { clean.trim() };
    (1..).map(|i| dir.join(if i == 1 { format!("{clean}.mov") } else { format!("{clean} {i}.mov") })).find(|p| !p.exists()).unwrap()
}

/// Imports a character's video and puts it on the video edit at its playhead.
pub fn put_in_video(h: &mut dyn Host, path: &Path, name: &str) -> Result<Value, String> {
    let i = h.project_mut().ensure_edit();
    h.use_sequence(i);
    place(h, path, name, None)
}

fn place(h: &mut dyn Host, path: &Path, name: &str, start: Option<Frame>) -> Result<Value, String> {
    let p = path.to_string_lossy().to_string();
    crate::tools::import_media(h, &json!({ "paths": [p] }))?;
    let id = h.project().media.iter().find(|m| m.path == p).map(|m| m.id).ok_or("the video couldn't be read")?;
    let start = start.unwrap_or(h.playhead());
    let mut v = crate::tools::call(h, "add_media_clip", &json!({ "media": id, "start": start }))?;
    v["character"] = json!(name);
    v["path"] = json!(p);
    Ok(v)
}

/// How loud a character's sound is on each of its frames, dB.
pub fn loudness(s: &Sequence, media: &[MediaItem]) -> Result<Vec<f32>, String> {
    let end = s.tracks.iter().filter(|t| t.kind == TrackKind::Audio).flat_map(|t| &t.clips).map(|c| c.end()).max().ok_or("this character has no sound: add_sound puts one on it")?;
    let secs = s.rate.frames_to_seconds(end);
    if secs > 600.0 {
        return Err("the sound is longer than 10 minutes".into());
    }
    let parts = halos_audio::audio_parts(s, media, 0, end);
    Ok(halos_audio::levels(&parts, 0.0, secs, s.rate.frames_to_seconds(1)).iter().map(|l| l.rms_db).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;
    use crate::tools::call;

    fn ok(h: &mut Session, name: &str, args: Value) -> Value {
        call(h, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn sample() -> Session {
        let mut h = Session::default();
        ok(&mut h, "new_character", json!({ "sample": true, "name": "Mia", "width": 640, "height": 360 }));
        h
    }

    #[test]
    fn an_agent_draws_and_poses_a_character() {
        let mut h = Session::default();
        let v = ok(&mut h, "new_character", json!({ "name": "Bob", "sides": 3, "width": 400, "height": 400 }));
        assert_eq!((v["pages"].as_array().unwrap().len(), v["pages"][2]["yaw"].as_f64()), (3, Some(90.0)));
        assert_eq!(v["pages"][0]["not_drawn"], json!([]), "nothing is drawn anywhere yet");
        // The usual drawing tools, on a page.
        for page in 1..=3 {
            for (part, r) in [("Head", [160, 40, 80, 80]), ("Body", [160, 120, 80, 120]), ("Left Arm", [240, 130, 24, 110]), ("Left Leg", [205, 235, 26, 120])] {
                ok(&mut h, "draw", json!({ "frame": page, "layer": part, "brush": "hard_pen", "color": [200, 120, 80], "opacity": 100, "rect": r, "fill": true }));
                if (page, part) == (2, "Head") {
                    assert!(ok(&mut h, "get_character", json!({}))["pages"][1]["not_drawn"].as_array().unwrap().iter().any(|p| p == "Body"));
                }
            }
        }
        assert_eq!(h.project().sequences[h.seq_index()].kind, SeqKind::Character, "drawing stays on the character");
        let v = ok(&mut h, "get_character", json!({}));
        assert!(!v["pages"][0]["not_drawn"].as_array().unwrap().iter().any(|p| p == "Head"), "{v}");
        let elbow = v["bones"].as_array().unwrap().iter().find(|b| b["bone"] == "Left Forearm").unwrap().clone();
        assert!(elbow["from"][1].as_f64().unwrap() > 140.0, "{elbow}");
        ok(&mut h, "set_bone", json!({ "bone": "Left Forearm", "page": 1, "from": [252, 190] }));
        // Its color, on every page.
        let v = ok(&mut h, "recolor_part", json!({ "part": "Body", "to": [40, 90, 200] }));
        assert_eq!(v["pages_changed"], json!([1, 2, 3]));
        ok(&mut h, "pose_character", json!({ "at": 0, "bones": { "Left Forearm": { "swing": -80 } } }));
        ok(&mut h, "pose_character", json!({ "at": 12, "bones": { "Hips": { "turn": 60 } } }));
        let a = ok(&mut h, "snapshot", json!({ "at": 0, "max_width": 200 }));
        let b = ok(&mut h, "snapshot", json!({ "at": 12, "max_width": 200 }));
        assert_ne!(a["png"], b["png"]);
        assert_eq!(ok(&mut h, "snapshot", json!({ "page": 2, "bones": true }))["shows"]["page"], 2);
        assert!(call(&mut h, "pose_character", &json!({ "bones": { "Tail": { "swing": 1 } } })).unwrap_err().contains("Left Forearm"));
        assert!(call(&mut h, "pose_character", &json!({ "bones": { "Head": { "spin": 1 } } })).unwrap_err().contains("swing"));
    }

    #[test]
    fn an_agent_animates_and_uses_a_character() {
        let mut h = sample();
        let v = ok(&mut h, "animate_character", json!({ "movement": "walk", "times": 2 }));
        let end = v["end_frame"].as_i64().unwrap();
        assert!(end > 10 && v["length_frames"].as_i64().unwrap() >= end);
        ok(&mut h, "character_talk", json!({ "at": 4, "text": "Hello there, friend." }));
        assert!(ok(&mut h, "pose_character", json!({ "at": 6, "expression": "happy", "hold": true, "save_as": "Hi" }))["keys"].as_array().unwrap().len() > 3);
        assert_eq!(ok(&mut h, "get_character", json!({}))["kept_poses"], json!(["Hi"]));
        let r = ok(&mut h, "pose_character", json!({ "at": 40, "reset": true, "reach": { "Left Forearm": [360, 150] } }));
        assert!(r["reached"]["Left Forearm"]["short_by_px"].as_f64().unwrap() < 30.0, "{r}");
        ok(&mut h, "set_pose_keys", json!({ "at": 40, "to": 44, "group": "arms" }));
        assert!(call(&mut h, "set_pose_keys", &json!({ "at": 40, "delete": true, "group": "arms" })).is_err());
        ok(&mut h, "set_pose_keys", json!({ "clear": true, "group": "arms" }));
        // Turned the page: start one from another, and one more angle.
        assert_eq!(ok(&mut h, "set_page", json!({ "add_yaw": 20 }))["pages"][1]["yaw"], 20.0);
        ok(&mut h, "set_page", json!({ "page": 2, "copy_from": 1 }));
        ok(&mut h, "set_page", json!({ "page": 2, "delete": true }));
        ok(&mut h, "set_part", json!({ "part": "Hair", "loose": 40, "order": "front", "page": 1 }));
        ok(&mut h, "set_onion", json!({ "on": true, "faded": true }));
        ok(&mut h, "set_character", json!({ "step": 2, "length": 8, "name": "Mia Two" }));
        assert_eq!(ok(&mut h, "get_project", json!({}))["characters"], json!(["Mia Two"]));
        // As a layer of the animation, then a second time in its place.
        let v = ok(&mut h, "use_character", json!({ "in": "animation" }));
        assert!(v["frames"].as_i64().unwrap() >= 4);
        let n = seq(&h).drawing.layers.len();
        ok(&mut h, "use_character", json!({ "in": "animation", "character": "mia two", "x": 40 }));
        assert_eq!(seq(&h).drawing.layers.len(), n);
        assert_eq!(seq(&h).kind, SeqKind::Animation);
        assert!(call(&mut h, "get_character", &json!({ "character": "Zed" })).unwrap_err().contains("Mia Two"));
        ok(&mut h, "character_library", json!({ "delete_character": true }));
        assert!(call(&mut h, "get_character", &json!({})).unwrap_err().contains("new_character"));
    }

    #[test]
    fn lips_follow_a_sound() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let mut h = sample();
        assert_eq!(crate::tools::list().len(), 140, "the number AI.md gives");
        assert!(call(&mut h, "character_talk", &json!({ "sound": true })).unwrap_err().contains("add_sound"));
        // Half a second of tone, half a second of nothing.
        let path = std::env::temp_dir().join(format!("halos-lips-{}.wav", std::process::id()));
        assert!(halos_media::ffmpeg::command("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=300:d=0.5", "-af", "apad=whole_dur=1"]).arg(&path).status().unwrap().success());
        ok(&mut h, "import_media", json!({ "paths": [path] }));
        let id = h.project().media.last().unwrap().id;
        ok(&mut h, "add_sound", json!({ "media": id }));
        assert_eq!(seq(&h).kind, SeqKind::Character, "the sound is the character's");
        let v = ok(&mut h, "character_talk", json!({ "sound": true }));
        let _ = std::fs::remove_file(&path);
        assert!((8..=16).contains(&v["frames_talking"].as_u64().unwrap()), "{v}");
        let c = character(&h).unwrap();
        assert!(c.value(None, Channel::Mouth, 5.0) > 0.0 && c.value(None, Channel::Mouth, 20.0) == 0.0);
    }

    #[test]
    fn a_character_becomes_a_see_through_video() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let mut h = sample();
        ok(&mut h, "set_character", json!({ "length": 6 }));
        let path = std::env::temp_dir().join(format!("halos-cast-{}.mov", std::process::id()));
        let v = ok(&mut h, "use_character", json!({ "in": "video", "path": path, "start": 10 }));
        assert_eq!(v["path"], json!(path.to_string_lossy()));
        assert_eq!(seq(&h).kind, SeqKind::Edit);
        let c = &seq(&h).tracks.iter().find(|t| t.kind == TrackKind::Video && !t.clips.is_empty()).unwrap().clips[0];
        assert_eq!(c.start, 10);
        // The first frame: nothing in the corner, somebody in the middle.
        let out = halos_media::ffmpeg::command("ffmpeg").args(["-v", "error", "-i"]).arg(&path).args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).output().unwrap();
        let _ = std::fs::remove_file(&path);
        let px = &out.stdout;
        assert_eq!(px.len(), 640 * 360 * 4);
        assert!(px[3] < 4 && px[(180 * 640 + 320) * 4 + 3] > 250);
    }
}
