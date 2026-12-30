//! Things done to a character as a whole: its pages, putting it in an animation, and the
//! user's library of characters.

use std::path::{Path, PathBuf};

use super::{Channel, Character, Puppet, Track, View, other_side, puppet, rig};
use crate::drawing::{DrawFrame, DrawLayer, Drawing};
use crate::paint::Raster;
use crate::{Frame, Id, Project, SeqKind, Sequence};

/// The rows keys are shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Body,
    Head,
    Arms,
    Legs,
    Face,
}

impl Group {
    pub const ALL: [Group; 5] = [Group::Body, Group::Head, Group::Arms, Group::Legs, Group::Face];
    pub fn label(self) -> &'static str {
        ["Body", "Head", "Arms", "Legs", "Face"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Group> {
        Self::ALL.into_iter().find(|g| g.label().eq_ignore_ascii_case(s.trim()))
    }

    /// Where the keys of a track are shown.
    pub fn of(c: &Character, t: &Track) -> Group {
        let Some(b) = t.bone else {
            return if matches!(t.channel, Channel::MoveX | Channel::MoveY | Channel::Size) { Group::Body } else { Group::Face };
        };
        let n = c.bone(b).map(|b| b.name.to_lowercase()).unwrap_or_default();
        let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
        if has(&["head", "neck", "hair"]) {
            Group::Head
        } else if has(&["arm", "hand", "finger", "shoulder", "wing"]) {
            Group::Arms
        } else if has(&["leg", "thigh", "shin", "foot", "toe"]) {
            Group::Legs
        } else {
            Group::Body
        }
    }
}

impl Character {
    /// Adds a page for the character seen from `yaw`, `pitch`. Returns its index, or that
    /// of the page there is for it already.
    pub fn add_page(d: &mut Drawing, yaw: f32, pitch: f32) -> Option<usize> {
        let c = d.character.as_deref_mut()?;
        let yaw = yaw.rem_euclid(360.0);
        if let Some(v) = c.views.iter().find(|v| rig::wrap(v.yaw - yaw).abs() < 2.0 && (v.pitch - pitch).abs() < 2.0) {
            let id = v.frame;
            return d.frame_index(id);
        }
        if c.views.len() >= 24 {
            return None;
        }
        // Around the character first, then the tilted ones.
        let nth = |v: &View| (v.pitch != 0.0, v.yaw);
        let f = DrawFrame::new();
        let new = View { frame: f.id, yaw, pitch };
        let k = c.views.iter().position(|v| nth(v) > nth(&new)).unwrap_or(c.views.len());
        let at = c.views.get(k).and_then(|v| d.frames.iter().position(|f| f.id == v.frame)).unwrap_or(d.frames.len());
        c.views.insert(k, new);
        d.frames.insert(at, f);
        Some(at)
    }

    /// Starts page `to` from what's drawn on `from`; `flip` mirrors it left to right, with
    /// left parts becoming right ones.
    pub fn copy_page(d: &mut Drawing, from: usize, to: usize, flip: bool, w: u32) -> bool {
        if from == to || from >= d.frames.len() || to >= d.frames.len() || d.frames[from].cels.is_empty() {
            return false;
        }
        let mut cels = d.frames[from].cels.clone();
        if flip {
            for c in &mut cels {
                c.raster = c.raster.mirrored(true, w);
                for v in &mut c.vectors {
                    v.points.iter_mut().for_each(|p| p[0] = w as f32 - p[0]);
                }
                let twin = d.layers.iter().find(|l| l.id == c.layer).and_then(|l| other_side(&l.name)).and_then(|n| d.layers.iter().find(|l| l.name.trim().eq_ignore_ascii_case(&n)));
                if let Some(t) = twin {
                    c.layer = t.id;
                }
            }
        }
        d.frames[to].cels = cels;
        let (a, b) = (d.frames[from].id, d.frames[to].id);
        if let Some(c) = d.character.as_deref_mut() {
            // Joints placed by hand go along.
            let names: Vec<(Id, String)> = c.bones.iter().map(|b| (b.id, b.name.clone())).collect();
            let mut put = Vec::new();
            for bone in &c.bones {
                let Some(p) = bone.on(a).filter(|p| p.by_hand) else { continue };
                let mut p = super::Placed { frame: b, ..*p };
                let mut id = bone.id;
                if flip {
                    (p.from[0], p.to[0]) = (w as f32 - p.from[0], w as f32 - p.to[0]);
                    if let Some(t) = other_side(&bone.name).and_then(|n| names.iter().find(|x| x.1.eq_ignore_ascii_case(&n))) {
                        id = t.0;
                    }
                }
                put.push((id, p));
            }
            for (id, p) in put {
                if let Some(b) = c.bone_mut(id) {
                    b.place(p);
                }
            }
        }
        true
    }

    /// Heights on page `i` to line the others up with: name and canvas y.
    pub fn guide_lines(d: &Drawing, i: usize) -> Vec<(&'static str, f32)> {
        let Some(f) = d.frames.get(i) else { return Vec::new() };
        let of = |n: &str| d.layers.iter().find(|l| l.name.trim().eq_ignore_ascii_case(n)).and_then(|l| f.layer_bounds(l.id));
        let mut out = Vec::new();
        let head = of("Head");
        if let Some(b) = head {
            out.push(("Head", of("Hair").map_or(b[1], |h| h[1].min(b[1]))));
        }
        let eyes: Vec<[f32; 4]> = ["Left Eye", "Right Eye"].iter().filter_map(|n| of(n)).collect();
        if !eyes.is_empty() {
            out.push(("Eyes", eyes.iter().map(|b| (b[1] + b[3]) / 2.0).sum::<f32>() / eyes.len() as f32));
        }
        if let Some(b) = head {
            out.push(("Chin", b[3]));
        }
        if let Some(b) = of("Body") {
            out.push((if head.is_some() { "Shoulders" } else { "Top" }, b[1]));
            out.push((if head.is_some() { "Hips" } else { "Bottom" }, b[3]));
        }
        let feet = ["Left Foot", "Right Foot", "Left Leg", "Right Leg"].iter().filter_map(|n| of(n)).map(|b| b[3]).fold(0.0f32, f32::max);
        if feet > 0.0 {
            out.push(("Feet", feet));
        }
        out
    }
}

/// Draws a character's animation into a frame-by-frame one, as a layer called `name` (its
/// drawings are replaced if it's there), from frame time `at`. `place` is the character's
/// size (1 as it is) and its offset, px. Returns the changed drawing.
pub fn bake(s: &Sequence, into: &Sequence, name: &str, at: Frame, place: [f32; 3]) -> Result<(Drawing, Id), String> {
    let c = s.drawing.character.as_deref().ok_or("that isn't a character")?;
    let p = Puppet::new(s).ok_or("that isn't a character")?;
    let (w, h) = (into.width, into.height);
    let ratio = s.rate.as_f64() / into.rate.as_f64();
    let long = ((c.length as f64 / ratio).ceil() as Frame).max(1);
    if long > 1500 {
        return Err("at most 1500 frames can be drawn into an animation: shorten the character's animation, or use it in the video instead".into());
    }
    // The character's canvas lands in the middle of the animation's.
    let fit = (w as f32 / s.width as f32).min(h as f32 / s.height as f32);
    let k = fit * place[0].clamp(0.02, 20.0);
    let view = [k, (w as f32 - s.width as f32 * k) / 2.0 + place[1], (h as f32 - s.height as f32 * k) / 2.0 + place[2]];
    let mut shots: Vec<(Frame, Raster)> = Vec::new();
    let mut last: Option<(rig::Pose, Vec<u8>)> = None;
    for i in 0..long {
        let t = puppet::held(c, (i as f64 * ratio) as f32);
        let pose = rig::Pose::at(c, t);
        if last.as_ref().is_some_and(|l| l.0 == pose) && c.parts.iter().all(|p| p.loose == 0.0) {
            continue;
        }
        let px = p.paint_at(c, t, (w, h), view);
        if last.as_ref().is_none_or(|l| l.1 != px) {
            shots.push((at + i, Raster::from_rgba(w, h, &straight(&px), 0, 0)));
        }
        last = Some((pose, px));
    }
    let mut d = into.drawing.clone();
    d.ensure_started();
    let layer = match d.layers.iter().find(|l| l.name == name) {
        Some(l) => {
            let id = l.id;
            d.frames.iter_mut().for_each(|f| f.cels.retain(|c| c.layer != id));
            id
        }
        None => {
            d.layers.insert(0, DrawLayer::new(name));
            d.layers[0].id
        }
    };
    let end = at + long;
    if d.len() < end {
        let more = end - d.len();
        d.insert_frame(d.frames.len(), more as u32);
    }
    // A frame starts wherever the character changes.
    let mut cuts: Vec<Frame> = shots.iter().map(|s| s.0).collect();
    cuts.push(end);
    for cut in cuts {
        let Some(i) = d.index_at(cut) else { continue };
        let start = d.start_of(i);
        if start == cut || cut >= d.len() {
            continue;
        }
        let mut rest = d.frames[i].clone();
        rest.id = Id::new();
        rest.hold = d.frames[i].hold.max(1) - (cut - start) as u32;
        d.frames[i].hold = (cut - start) as u32;
        d.frames.insert(i + 1, rest);
    }
    for i in 0..d.frames.len() {
        let start = d.start_of(i);
        if start >= at
            && start < end
            && let Some((_, r)) = shots.iter().rev().find(|s| s.0 <= start)
        {
            d.frames[i].set_cel(layer, r.clone());
        }
    }
    Ok((d, layer))
}

fn straight(px: &[u8]) -> Vec<u8> {
    let mut v = px.to_vec();
    for p in v.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            (0..3).for_each(|i| p[i] = ((p[i] as u32 * 255 + a / 2) / a).min(255) as u8);
        }
    }
    v
}

// ---------------------------------------------------------------------------------
// The library: a project file per character, for every project

/// `%APPDATA%\Halos\characters`.
pub fn library() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("Halos").join("characters"))
}

fn file_name(name: &str) -> String {
    let n: String = name.trim().chars().map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' }).take(60).collect();
    if n.trim().is_empty() { "Character".into() } else { n.trim().to_string() }
}

/// The names of the characters kept in `dir`.
pub fn kept(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "hls")).filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Keeps a character in `dir` under its name (in place of one with the same name).
pub fn keep(dir: &Path, s: &Sequence) -> Result<PathBuf, String> {
    if s.kind != SeqKind::Character {
        return Err("that isn't a character".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    let mut p = Project::new(s.name.clone());
    let mut s = s.clone();
    // Sound and pictures stay with the project they came from.
    s.tracks.clear();
    p.sequences = vec![s];
    let path = dir.join(format!("{}.hls", file_name(&p.name)));
    let new = path.with_extension("new");
    crate::pack::write_fresh(&new, &p, &[], &mut |_| {}).map_err(|e| format!("can't save {}: {e}", path.display()))?;
    std::fs::rename(&new, &path).map_err(|e| format!("can't save {}: {e}", path.display()))?;
    Ok(path)
}

/// A kept character, as a new sequence.
pub fn fetch(dir: &Path, name: &str) -> Result<Sequence, String> {
    let path = dir.join(format!("{}.hls", file_name(name)));
    if !path.is_file() {
        return Err(format!("there's no character called \"{name}\" in the library"));
    }
    let (p, _) = crate::pack::read_project(&path)?;
    let mut s = p.sequences.into_iter().find(|s| s.kind == SeqKind::Character).ok_or("that file holds no character")?;
    s.id = Id::new();
    Ok(s)
}
