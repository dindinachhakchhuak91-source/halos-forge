//! Rotoscoping (`rotoscope`, `edit_rotoscope`): an outline of circles follows somebody or
//! something through a clip. The app's Rotoscope tool and its Track button do it here too.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use halos_audio::measure::Work;
use halos_core::roto::{Outline, Roto};
use halos_core::{Clip, ClipSource, Edit, Frame, Id, Mask, MediaKind, Track, TrackKind};
use halos_roto::Job;
use serde_json::{Value, json};

use crate::Host;
use crate::sound_tools::{Answer, Slow};
use crate::tools::{ToolDef, apply, b, clip_of, get, mask_of, n, rate, s, seq, t, time_arg, tool};

pub const NAME: &str = "rotoscope";
const EDIT: &str = "edit_rotoscope";

/// How many frames a correction reaches to each side, unless said otherwise.
pub const REACH: Frame = 12;

/// The program with the engine in it, where that isn't the one running (tests).
pub static PROGRAM: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

pub fn list() -> Vec<ToolDef> {
    let clip = || s("Clip id, or its unique name");
    let pairs = |d: &str| json!({ "type": "array", "items": { "type": "array", "items": { "type": "number" } }, "description": d });
    vec![
        tool(
            NAME,
            "Cuts somebody or something out of a moving picture: outline them roughly in one frame, and a small AI model fits the outline to them and follows them through the whole clip, changing its shape with theirs. Runs on any computer's processor, in about half a second to a second per frame, so trim the clip first. Makes a mask on the clip (only the subject shows; `invert` shows everything but it); then lay it over another background, or use edit_rotoscope {\"own_layer\":true} to put text or effects behind the subject. Give `box` or `points` at `at`, in the clip's own pixels around its center like add_mask (for a clip that fills a 1920x1080 frame, -960..960 and -540..540; look with snapshot first). A box close around the subject is usually enough. Without them it follows the clip's rotoscope again from `at`, starting with the outline as it is there: correct it with edit_rotoscope where it went wrong, then call this with just clip and `at`. Frames corrected by hand are kept and learned from. The first time the AI model has to be downloaded: the reply says how big it is; ask the user, and call again with download:true only if they agree. Look at several frames with snapshot afterwards. E.g. {\"clip\":\"Dancer\",\"at\":\"2s\",\"box\":[-120,-400,210,540]}.",
            json!({
                "clip": clip(),
                "at": t("The frame that is outlined, in the sequence (default: the playhead). Best where the subject is clear and whole"),
                "box": json!({ "type": "array", "items": { "type": "number" }, "minItems": 4, "maxItems": 4, "description": "[left, top, right, bottom] around the subject" }),
                "points": pairs("Instead of a box: a rough outline, [[x,y],...]"),
                "mask": s("The rotoscope to follow again, by id or name, if the clip has several"),
                "direction": json!({ "type": "string", "enum": ["both", "forward", "backward"], "description": "From `at` (default: both for a new one, forward when following again)" }),
                "only_this_frame": b("Just fit the outline to the subject in this frame, without following"),
                "fast": b("Look at every second frame only; twice as quick, fine for calm movement"),
                "exact": b("Follow the outline exactly as given instead of fitting it to the subject first"),
                "detail": n("How finely circles follow the shape: 1 usual, 2 fine, 0.5 loose"),
                "invert": b("Show everything but the subject"),
                "feather": n("Extra softness of the whole edge, px"),
                "name": s("A name for it"),
                "download": b("The user agreed to download the AI model"),
            }),
            &["clip"],
        ),
        tool(
            EDIT,
            "Looks at or corrects a rotoscope (see rotoscope) at one frame, by hand. Without changes it lists the circles of the outline there: [number, x, y, softness px], in the clip's own pixels around its center. A circle keeps its number from frame to frame. Changes also carry on to the frames around, fading over `reach` frames (default 12; 0 = this frame only). `move` [[number, x, y],...] puts circles somewhere; `soften` [[number, px],...]; `add` [[x,y],...] puts new circles on the line closest to there and then there; `remove` [numbers]; `outline` [[x,y],...] draws it anew at this frame (a list of such lists for more than one part or holes); `gone`:true says the subject isn't in the picture in this frame. `own_layer`:true copies the cut-out subject to a clip above and leaves the whole picture below: put text or effects in between to have them behind the subject. Afterwards call rotoscope {clip, at} to follow on from the correction. Remove it with remove_mask.",
            json!({
                "clip": clip(),
                "mask": s("The rotoscope's id or name, if the clip has several"),
                "at": t("In the sequence (default: the playhead)"),
                "move": pairs("[[number, x, y],...]"),
                "soften": pairs("[[number, px],...]"),
                "add": pairs("[[x, y],...]"),
                "remove": json!({ "type": "array", "items": { "type": "integer" } }),
                "outline": json!({ "type": "array", "description": "[[x,y],...], or several of them" }),
                "gone": b("The subject isn't in this frame"),
                "reach": n("Frames to each side that follow the change, less and less"),
                "invert": b("Show everything but the subject"),
                "feather": n("Extra softness of the whole edge, px"),
                "own_layer": b("Copy the subject to a clip of its own above"),
            }),
            &["clip"],
        ),
    ]
}

pub fn is(name: &str) -> bool {
    name == NAME || name == EDIT
}

/// The source frame (see [`halos_core::roto`]) a clip shows at sequence frame `at`.
pub fn source_frame(c: &Clip, at: Frame) -> Frame {
    c.source_time(at as f64).round().max(0.0) as Frame
}

/// The sequence frame that shows source frame `f`, if the clip does.
pub fn shown_at(c: &Clip, f: Frame) -> Option<Frame> {
    (c.start..c.end()).min_by_key(|at| ((c.source_time(*at as f64) - f as f64).abs() * 1000.0) as i64).filter(|at| (c.source_time(*at as f64) - f as f64).abs() <= 1.0)
}

/// The source frames a clip shows: from, and up to (not included).
fn range(c: &Clip) -> (Frame, Frame) {
    let (a, b) = (c.source_time(c.start as f64), c.source_time((c.end() - 1).max(c.start) as f64));
    ((a.min(b).floor() as Frame).max(0), a.max(b).ceil().max(0.0) as Frame + 1)
}

/// The rotoscope of a clip that `args` mean.
fn roto_of(c: &Clip, args: &Value) -> Result<Option<Id>, String> {
    if let Some(key) = get(args, "mask").and_then(Value::as_str) {
        let id = mask_of(c, key)?;
        return if c.masks.iter().any(|m| m.id == id && m.roto.is_some()) { Ok(Some(id)) } else { Err(format!("`{key}` is a plain mask, not a rotoscope")) };
    }
    let mut all = c.masks.iter().filter(|m| m.roto.is_some());
    match (all.next(), all.next()) {
        (Some(_), Some(_)) => Err(format!("the clip has several rotoscopes; say which `mask`: {}", c.masks.iter().filter(|m| m.roto.is_some()).map(|m| m.name.as_str()).collect::<Vec<_>>().join(", "))),
        (m, _) => Ok(m.map(|m| m.id)),
    }
}

/// What is known of the work while it goes on, for a progress window.
#[derive(Default)]
pub struct Watch {
    /// The model is being downloaded (the first part of the progress).
    pub loading: AtomicBool,
    /// Outlines found so far.
    found: Mutex<BTreeMap<Frame, Outline>>,
    /// Stop, but keep what there is.
    pub enough: AtomicBool,
    /// How many pictures there are to look at.
    pub pictures: usize,
}

impl Watch {
    pub fn done(&self) -> usize {
        self.found.lock().map_or(0, |f| f.len())
    }

    /// The outline found last, and its source frame.
    pub fn outline(&self, f: Frame) -> Option<Outline> {
        self.found.lock().ok()?.get(&f).cloned()
    }
}

/// What to follow, or why it can't be.
fn plan(h: &dyn Host, args: &Value) -> Result<(Clip, Mask, Job), String> {
    let c = clip_of(h, args, "clip")?;
    let ClipSource::Media(id) = c.source else { return Err("only clips of a picture or video can be rotoscoped".into()) };
    let m = h.project().media(id).filter(|m| m.kind != MediaKind::Audio).ok_or("the clip has no picture")?;
    let (w, ht) = if m.width > 0 && m.height > 0 {
        (m.width, m.height)
    } else {
        let p = halos_media::probe(&m.path)?;
        (p.width, p.height)
    };
    let size = c.fit.size([w, ht], [seq(h).width, seq(h).height]);
    let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
    if !c.contains(at) {
        return Err("the clip isn't on screen at `at`".into());
    }
    let at = source_frame(&c, at);
    let flag = |k: &str| get(args, k).and_then(Value::as_bool);
    let drawn: Option<Vec<[f32; 2]>> = match (get(args, "box"), get(args, "points")) {
        (Some(v), _) => {
            let [x0, y0, x1, y1]: [f32; 4] = serde_json::from_value(v.clone()).map_err(|_| "`box` is [left, top, right, bottom]")?;
            if x1 - x0 < 4.0 || y1 - y0 < 4.0 {
                return Err("`box` is [left, top, right, bottom], with right > left and bottom > top".into());
            }
            Some(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
        }
        (None, Some(v)) => Some(points(v)?),
        _ => None,
    };
    let old = match &drawn {
        // A new one, unless an old one is named.
        Some(_) if get(args, "mask").is_none() => None,
        _ => roto_of(&c, args)?,
    };
    let mut mask = match old {
        Some(id) => c.masks.iter().find(|m| m.id == id).cloned().expect("just found"),
        None => Mask::new(format!("Rotoscope {}", c.masks.iter().filter(|m| m.roto.is_some()).count() + 1)),
    };
    let sharp = get(args, "box").is_some();
    match drawn {
        Some(p) => {
            let p: Vec<[f32; 2]> = if sharp {
                // Round corners: nobody is a box.
                let (c, r) = ([(p[0][0] + p[1][0]) / 2.0, (p[0][1] + p[2][1]) / 2.0], [(p[1][0] - p[0][0]) / 2.0, (p[2][1] - p[0][1]) / 2.0]);
                (0..16).map(|i| i as f32 / 16.0 * std::f32::consts::TAU).map(|a| [c[0] + r[0] * a.cos(), c[1] + r[1] * a.sin()]).collect()
            } else {
                p
            };
            match &mut mask.roto {
                Some(r) => r.redraw(at, &[p]),
                None => mask.roto = Some(Roto::drawn(at, &p)),
            }
        }
        None if mask.roto.is_none() => return Err("say where the subject is: `box` [left, top, right, bottom] or `points`, in the clip's own pixels around its center".into()),
        None => {}
    }
    if let Some(v) = flag("invert") {
        mask.invert = v;
    }
    if let Some(v) = get(args, "feather").and_then(Value::as_f64) {
        mask.feather = v.max(0.0) as f32;
    }
    if let Some(v) = get(args, "name").and_then(Value::as_str) {
        mask.name = v.into();
    }
    let still = m.kind != MediaKind::Video || c.freeze;
    let (from, to) = range(&c);
    let one = flag("only_this_frame") == Some(true) || m.kind != MediaKind::Video || c.freeze;
    let roto = mask.roto.as_ref().expect("made above");
    let way = get(args, "direction").and_then(Value::as_str).unwrap_or(if roto.fitted && roto.followed() { "forward" } else { "both" });
    let (from, to) = match way {
        _ if one => (at, at + 1),
        "both" => (from.min(at), to.max(at + 1)),
        "forward" => (at, to.max(at + 1)),
        "backward" => (from.min(at), at + 1),
        _ => return Err("`direction` is both, forward or backward".into()),
    };
    let r = rate(h);
    // More than 30 a second is no better to look at, and takes twice as long.
    let step = if flag("fast") == Some(true) { 2 } else { 1 } * if r.as_f64() > 31.0 { 2 } else { 1 };
    let outline = Outline::clone(&*roto.at(at as f64).ok_or("the outline is empty")?);
    if outline.rings.is_empty() {
        return Err("the outline is empty in this frame; start from one where the subject is in the picture".into());
    }
    let exact = flag("exact").unwrap_or(roto.fitted && !sharp && !(one && flag("only_this_frame") == Some(true)));
    let known = if roto.fitted { roto.frames.iter().filter(|(f, o)| o.hand && **f != at && (from..to).contains(*f)).map(|(f, o)| (*f, Outline::clone(o))).collect() } else { Vec::new() };
    let job = Job {
        source: m.path.clone(),
        still: still && m.kind != MediaKind::Video,
        width: w,
        height: ht,
        rate: (r.num as i64, r.den as i64),
        size,
        at,
        from,
        to,
        step,
        outline,
        exact,
        known,
        detail: get(args, "detail").and_then(Value::as_f64).unwrap_or(1.0) as f32,
        next_id: roto.new_id(),
    };
    Ok((c, mask, job))
}

/// Gets the work ready. The app shows a window with what `Watch` knows meanwhile.
pub fn begin(h: &mut dyn Host, args: &Value) -> Result<(Slow, Arc<Watch>), String> {
    let (clip, mask, job) = plan(h, args)?;
    let mb = halos_roto::to_download().div_ceil(1_000_000);
    if mb > 0 && get(args, "download").and_then(Value::as_bool) != Some(true) {
        return Err(format!("the Rotoscope needs its AI model first: a download of {mb} MB, once, from huggingface.co and nuget.org (EfficientTAM and Microsoft's ONNX Runtime). Ask the user, then call again with download:true"));
    }
    let watch = Arc::new(Watch { pictures: job.pictures(), ..Default::default() });
    let (w, sequence, id) = (watch.clone(), seq(h).id, clip.id);
    let slow = Slow {
        run: Box::new(move |work: &Work| {
            // The download is the first part of the bar when there is one.
            let from = if mb > 0 { 0.3 } else { 0.0 };
            if mb > 0 {
                w.loading.store(true, Ordering::Release);
                halos_roto::install(&|v| work.at(v * from))?;
                w.loading.store(false, Ordering::Release);
            }
            let program = PROGRAM.get().cloned().map_or_else(std::env::current_exe, Ok).map_err(|e| e.to_string())?;
            const ENOUGH: &str = "enough";
            let r = halos_roto::follow(&program, &job, &mut |o| {
                if let (Some((f, o)), Ok(mut all)) = (o, w.found.lock()) {
                    all.insert(f, o);
                }
                let done = w.done();
                if done > 0 && w.enough.load(Ordering::Acquire) {
                    return Err(ENOUGH.into());
                }
                work.at(from + (1.0 - from) * done as f64 / w.pictures.max(1) as f64)
            });
            if let Err(e) = r
                && e != ENOUGH
            {
                return Err(e);
            }
            let found = std::mem::take(&mut *w.found.lock().map_err(|e| e.to_string())?);
            Ok(Box::new(move |h: &mut dyn Host| attach(h, sequence, id, mask, &job, found)))
        }),
    };
    Ok((slow, watch))
}

/// Gives the clip what was found. It may have been changed in the meantime.
fn attach(h: &mut dyn Host, sequence: Id, clip: Id, mask: Mask, job: &Job, found: BTreeMap<Frame, Outline>) -> Result<Value, String> {
    if seq(h).id != sequence
        && let Some(i) = h.project().sequences.iter().position(|s| s.id == sequence)
    {
        h.use_sequence(i);
    }
    let mut c = seq(h).find_clip(clip).map(|(_, c)| c.clone()).ok_or("the clip is gone")?;
    let (pictures, lost) = (found.len(), found.iter().filter(|(_, o)| o.rings.is_empty()).map(|(f, _)| *f).collect::<Vec<_>>());
    let id = mask.id;
    let slot = match c.masks.iter().position(|m| m.id == id) {
        Some(i) => i,
        None => {
            c.masks.push(mask.clone());
            c.masks.len() - 1
        }
    };
    let m = &mut c.masks[slot];
    (m.invert, m.feather, m.name) = (mask.invert, mask.feather, mask.name.clone());
    let roto = m.roto.get_or_insert_with(|| mask.roto.clone().unwrap_or_default());
    roto.take(job.at, found);
    let circles = roto.frames.get(&job.at).map_or(0, |o| o.dots());
    let away: Vec<String> = lost.iter().filter_map(|f| shown_at(&c, *f)).map(|f| rate(h).timecode(f)).take(20).collect();
    apply(h, Edit::ReplaceClip { clip: c })?;
    Ok(json!({ "mask": id, "name": mask.name, "pictures": pictures, "circles": circles, "not_in_the_picture_at": away, "next": "look at several frames with snapshot; correct one with edit_rotoscope, then call rotoscope {clip, at} to follow on from there" }))
}

fn points(v: &Value) -> Result<Vec<[f32; 2]>, String> {
    let p: Vec<[f32; 2]> = serde_json::from_value(v.clone()).map_err(|_| "an outline is [[x,y],...]")?;
    if p.len() < 3 { Err("an outline needs at least 3 points".into()) } else { Ok(p) }
}

fn edit(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mut c = clip_of(h, args, "clip")?;
    let id = roto_of(&c, args)?.ok_or("the clip has no rotoscope yet; make one with rotoscope")?;
    if get(args, "own_layer").and_then(Value::as_bool) == Some(true) {
        let (edits, layer) = own_layer(h, &c, id)?;
        apply(h, edits)?;
        return Ok(json!({ "subject": layer, "below": c.id, "next": "put text or effects on a track between the two" }));
    }
    let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
    if !c.contains(at) {
        return Err("the clip isn't on screen at `at`".into());
    }
    let f = source_frame(&c, at);
    let reach = get(args, "reach").and_then(Value::as_i64).unwrap_or(REACH).clamp(0, 10_000);
    let rows = |k: &str, n: usize| -> Result<Vec<Vec<f32>>, String> {
        let Some(v) = get(args, k) else { return Ok(Vec::new()) };
        let r: Vec<Vec<f32>> = serde_json::from_value(v.clone()).map_err(|_| format!("bad `{k}`"))?;
        if r.iter().any(|r| r.len() != n) { Err(format!("`{k}` takes {n} numbers each")) } else { Ok(r) }
    };
    let m = c.masks.iter_mut().find(|m| m.id == id).expect("just found");
    let mut changed = false;
    if let Some(v) = get(args, "invert").and_then(Value::as_bool) {
        (m.invert, changed) = (v, true);
    }
    if let Some(v) = get(args, "feather").and_then(Value::as_f64) {
        (m.feather, changed) = (v.max(0.0) as f32, true);
    }
    let r = m.roto.as_mut().expect("it is one");
    if let Some(v) = get(args, "outline") {
        let all = match points(v) {
            Ok(p) => vec![p],
            Err(e) => v.as_array().ok_or(e)?.iter().map(points).collect::<Result<_, _>>()?,
        };
        r.redraw(f, &all);
        changed = true;
    }
    if get(args, "gone").and_then(Value::as_bool) == Some(true) {
        r.redraw(f, &[]);
        changed = true;
    }
    let known = |r: &Roto, id: f32| r.at(f as f64).and_then(|o| o.find(id as u32).copied()).ok_or_else(|| format!("there is no circle {id} in this frame"));
    for v in rows("move", 3)? {
        let d = known(r, v[0])?;
        r.shift(f, d.id, [v[1] - d.pos[0], v[2] - d.pos[1]], 0, reach);
        changed = true;
    }
    for v in rows("soften", 2)? {
        let d = known(r, v[0])?;
        r.soften(f, d.id, v[1], reach);
        changed = true;
    }
    for v in rows("add", 2)? {
        let q = [v[0], v[1]];
        let (ring, i, u, _) = r.at(f as f64).and_then(|o| o.nearest(q)).ok_or("there is no outline in this frame; draw one with `outline`")?;
        let new = r.insert(f, ring, i, u, reach).ok_or("no room for a circle there")?;
        let d = known(r, new as f32)?;
        r.shift(f, new, [q[0] - d.pos[0], q[1] - d.pos[1]], 0, reach);
        changed = true;
    }
    for v in get(args, "remove").and_then(Value::as_array).into_iter().flatten() {
        let d = known(r, v.as_f64().unwrap_or(-1.0) as f32)?;
        r.remove(f, d.id, reach);
        changed = true;
    }
    let o = r.at(f as f64).unwrap_or_default();
    let tenth = |v: f32| (v as f64 * 10.0).round() / 10.0;
    let answer = json!({
        "mask": id,
        "followed_pictures": r.frames.len(),
        "corrected_by_hand": o.hand,
        "parts": o.rings.iter().enumerate().map(|(i, r)| json!({ "hole": o.is_hole(i), "circles": r.iter().map(|d| json!([d.id, tenth(d.pos[0]), tenth(d.pos[1]), tenth(d.soft)])).collect::<Vec<_>>() })).collect::<Vec<_>>(),
    });
    if changed {
        apply(h, Edit::ReplaceClip { clip: c })?;
    }
    Ok(answer)
}

/// Copies the cut-out subject to a clip above, and leaves the whole picture where it was.
pub fn own_layer(h: &dyn Host, c: &Clip, mask: Id) -> Result<(Edit, Id), String> {
    let s = seq(h);
    let here = s.tracks.iter().position(|t| t.clips.iter().any(|x| x.id == c.id)).ok_or("the clip is gone")?;
    let mut top = c.clone();
    top.id = Id::new();
    top.link = None;
    top.name = format!("{} subject", c.name);
    top.masks.retain(|m| m.id == mask);
    let mut below = c.clone();
    below.masks.retain(|m| m.id != mask);
    let layer = top.id;
    let mut edits = vec![Edit::ReplaceClip { clip: below }];
    // The top track, above everything: what is in between comes behind the subject.
    let free = |t: &Track| t.kind == TrackKind::Video && !t.locked && t.is_free(c.start, c.duration, None);
    let last = s.tracks.iter().rposition(|t| t.kind == TrackKind::Video).filter(|i| *i > here && free(&s.tracks[*i]));
    let track = match last {
        Some(i) => s.tracks[i].id,
        None => {
            let t = Track::new(TrackKind::Video, "V0");
            let id = t.id;
            edits.push(Edit::AddTrack { track: t });
            id
        }
    };
    edits.push(Edit::AddClip { track, clip: top });
    Ok((Edit::Batch(edits), layer))
}

/// The clip as an AI sees it: thousands of circles say nothing.
pub(crate) fn sum_up(v: &mut Value, c: &Clip) {
    for (m, v) in c.masks.iter().zip(v["masks"].as_array_mut().into_iter().flatten()) {
        if let Some(r) = &m.roto {
            v["roto"] = json!({ "followed_pictures": r.frames.len(), "corrected_by_hand": r.frames.values().filter(|o| o.hand).count(), "note": "edit_rotoscope shows and changes its circles" });
        }
    }
}

/// Undoes [`sum_up`] in a changed clip before it is read; [`put_back`] has the outlines.
pub(crate) fn leave_out(v: &mut Value) {
    for m in v["masks"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
        m.remove("roto");
    }
}

/// The outlines of the clip as it was, for the masks that are still there.
pub(crate) fn put_back(new: &mut Clip, old: &Clip) {
    for m in &mut new.masks {
        m.roto = old.masks.iter().find(|o| o.id == m.id).and_then(|o| o.roto.clone());
    }
}

pub fn call(h: &mut dyn Host, name: &str, args: &Value) -> Result<Value, String> {
    if name == EDIT {
        return edit(h, args);
    }
    let (slow, _) = begin(h, args)?;
    (slow.run)(&Work::default())?(h)
}

/// The same for a host that lets slow work run beside it.
pub fn begin_later(h: &mut dyn Host, args: &Value) -> Result<Answer, String> {
    begin(h, args).map(|(s, _)| Answer::Later(s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use halos_core::MediaItem;

    fn ask(h: &mut Session, name: &str, args: Value) -> Result<Value, String> {
        crate::tools::call(h, name, &args)
    }

    /// A project with a clip of 60 frames, and its id.
    fn session() -> (Session, Id) {
        let mut h = Session::default();
        let mut m = MediaItem::new("dance.mp4", "dance.mp4", MediaKind::Video, "");
        (m.width, m.height) = (1920, 1080);
        m.duration_secs = Some(2.0);
        h.project.media.push(m);
        let r = ask(&mut h, "add_media_clip", json!({ "media": "dance.mp4", "at": 0 })).unwrap();
        let id = serde_json::from_value(r["id"].clone()).unwrap_or_else(|_| seq(&h).tracks.iter().flat_map(|t| &t.clips).next().unwrap().id);
        (h, id)
    }

    fn the_clip(h: &Session, id: Id) -> Clip {
        seq(h).find_clip(id).unwrap().1.clone()
    }

    /// What the engine would answer: the outline moves 10 px to the right every frame.
    fn pretend(h: &mut Session, args: Value) -> Value {
        let (clip, mask, job) = plan(h, &args).unwrap();
        let sequence = seq(h).id;
        let found = (job.from..job.to)
            .map(|f| {
                let mut o = job.outline.clone();
                o.hand = f == job.at;
                o.rings.iter_mut().flatten().for_each(|d| d.pos[0] += (f - job.at) as f32 * 10.0);
                (f, o)
            })
            .collect();
        attach(h, sequence, clip.id, mask, &job, found).unwrap()
    }

    #[test]
    fn a_subject_is_followed_corrected_and_followed_on() {
        let (mut h, id) = session();
        let r = pretend(&mut h, json!({ "clip": id, "at": 20, "box": [-100, -200, 100, 200] }));
        assert_eq!((r["pictures"].as_u64(), r["circles"].as_u64()), (Some(60), Some(16)), "{r}");
        let look = |h: &mut Session, at: i64| ask(h, "edit_rotoscope", json!({ "clip": id, "at": at })).unwrap();
        let spot = |v: &Value, n: i64| v["parts"][0]["circles"].as_array().unwrap().iter().find(|c| c[0] == n).unwrap_or_else(|| panic!("no circle {n}: {v}")).clone();
        let first = look(&mut h, 20);
        let n = first["parts"][0]["circles"][0][0].as_i64().unwrap();
        let (x, y) = (spot(&first, n)[1].as_f64().unwrap(), spot(&first, n)[2].as_f64().unwrap());
        assert_eq!(spot(&look(&mut h, 25), n)[1].as_f64().unwrap(), x + 50.0, "the same circle, further on");
        // A correction: all of it here, half as much halfway, nothing beyond its reach.
        ask(&mut h, "edit_rotoscope", json!({ "clip": id, "at": 20, "move": [[n, x + 40.0, y]], "reach": 10 })).unwrap();
        assert_eq!(spot(&look(&mut h, 20), n)[1].as_f64().unwrap(), x + 40.0);
        let on = spot(&look(&mut h, 25), n)[1].as_f64().unwrap() - (x + 50.0);
        assert!(on > 5.0 && on < 35.0, "{on}");
        assert_eq!(spot(&look(&mut h, 40), n)[1].as_f64().unwrap(), x + 200.0);
        // One undo step.
        ask(&mut h, "undo", json!({})).unwrap();
        assert_eq!(spot(&look(&mut h, 20), n)[1].as_f64().unwrap(), x);
        // Softer, one more, one less, and not there at all.
        let r = ask(&mut h, "edit_rotoscope", json!({ "clip": id, "at": 30, "soften": [[n, 24]], "add": [[260, 30]] })).unwrap();
        assert_eq!(spot(&r, n)[3], 24.0);
        assert_eq!(r["parts"][0]["circles"].as_array().unwrap().len(), 17);
        let r = ask(&mut h, "edit_rotoscope", json!({ "clip": id, "at": 30, "remove": [n] })).unwrap();
        assert_eq!(r["parts"][0]["circles"].as_array().unwrap().len(), 16);
        let r = ask(&mut h, "edit_rotoscope", json!({ "clip": id, "at": 59, "gone": true })).unwrap();
        assert!(r["parts"].as_array().unwrap().is_empty());
        // Following on from a correction keeps what came before it.
        let before = the_clip(&h, id).masks[0].roto.clone().unwrap();
        let (_, _, job) = plan(&h, &json!({ "clip": id, "at": 30 })).unwrap();
        assert_eq!((job.from, job.to, job.exact), (30, 60, true), "forward, with the outline as corrected");
        pretend(&mut h, json!({ "clip": id, "at": 30 }));
        let after = the_clip(&h, id).masks[0].roto.clone().unwrap();
        assert_eq!(before.frames[&10], after.frames[&10]);
        assert_eq!(the_clip(&h, id).masks.len(), 1);
    }

    #[test]
    fn a_cut_or_reversed_clip_keeps_its_outline_in_step() {
        let (mut h, id) = session();
        pretend(&mut h, json!({ "clip": id, "at": 0, "box": [-100, -200, 100, 200] }));
        let c = the_clip(&h, id);
        let left = |c: &Clip, at: Frame| c.masks[0].roto.as_ref().unwrap().at(c.source_time(at as f64)).unwrap().rings[0].iter().map(|d| d.pos[0]).fold(f32::MAX, f32::min);
        let at40 = left(&c, 40);
        ask(&mut h, "split", json!({ "clip": id, "at": 30 })).unwrap();
        let second = seq(&h).tracks.iter().flat_map(|t| &t.clips).find(|c| c.start == 30).unwrap().clone();
        assert_eq!(left(&second, 40), at40);
        assert_eq!(shown_at(&second, 40), Some(40));
        assert_eq!(shown_at(&second, 10), None, "that is in the other half");
    }

    #[test]
    fn the_subject_gets_a_layer_of_its_own() {
        let (mut h, id) = session();
        pretend(&mut h, json!({ "clip": id, "at": 0, "box": [-100, -200, 100, 200] }));
        let r = ask(&mut h, "edit_rotoscope", json!({ "clip": id, "own_layer": true })).unwrap();
        let top: Id = serde_json::from_value(r["subject"].clone()).unwrap();
        let place = |h: &Session, id: Id| seq(h).tracks.iter().find(|t| t.clips.iter().any(|c| c.id == id)).unwrap().name.clone();
        assert_eq!((place(&h, top).as_str(), place(&h, id).as_str()), ("V1", "V2"), "V1 is on top");
        assert!(the_clip(&h, top).masks[0].roto.is_some() && the_clip(&h, id).masks.is_empty());
        ask(&mut h, "undo", json!({})).unwrap();
        assert_eq!(the_clip(&h, id).masks.len(), 1, "one undo step");
    }

    #[test]
    fn what_is_missing_is_said_and_outlines_survive_update_clip() {
        let (mut h, id) = session();
        assert!(ask(&mut h, "rotoscope", json!({ "clip": id })).unwrap_err().contains("box"));
        assert!(ask(&mut h, "edit_rotoscope", json!({ "clip": id })).unwrap_err().contains("no rotoscope yet"));
        if halos_roto::to_download() > 0 {
            let e = ask(&mut h, "rotoscope", json!({ "clip": id, "box": [-100, -200, 100, 200] })).unwrap_err();
            assert!(e.contains("MB") && e.contains("download:true"), "{e}");
        }
        pretend(&mut h, json!({ "clip": id, "at": 0, "box": [-100, -200, 100, 200] }));
        let seen = ask(&mut h, "get_clip", json!({ "clip": id })).unwrap();
        assert!(seen.to_string().len() < 20_000 && seen.to_string().contains("followed_pictures"));
        let was = the_clip(&h, id).masks;
        ask(&mut h, "update_clip", json!({ "clip": id, "patch": { "masks": seen["masks"] } })).unwrap();
        assert_eq!(the_clip(&h, id).masks, was);
        let mask = was[0].id;
        assert!(ask(&mut h, "set_mask_path", json!({ "clip": id, "mask": mask, "points": [[0, 0], [9, 0], [9, 9]] })).unwrap_err().contains("rotoscope"));
    }
}
