//! Edits that take a few steps: copy and paste, duplicate, speed, freeze frame. Each
//! works out one [`Edit`] (so one undo step), shared by the app and the AI tools.

use crate::edit::{Edit, EditError, apply};
use crate::model::{Clip, ClipSource, Id, Sequence, Smooth, Track, TrackKind, Transition};
use crate::time::Frame;

/// A clip on the clipboard: where it was, so pasting keeps the layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Copied {
    pub track: Id,
    pub kind: TrackKind,
    pub clip: Clip,
}

/// Copies clips, in the order of their tracks.
pub fn copy(seq: &Sequence, clips: &[Id]) -> Vec<Copied> {
    seq.tracks
        .iter()
        .flat_map(|t| t.clips.iter().filter(|c| clips.contains(&c.id)).map(|c| Copied { track: t.id, kind: t.kind, clip: c.clone() }))
        .collect()
}

/// Pastes copies so the earliest starts at `at`. Each goes back on its own track if it's
/// free there, else on another free track of its kind, else on a new one: nothing is
/// overwritten. Returns the edit and the new clips' ids.
pub fn paste(seq: &Sequence, copied: &[Copied], at: Frame) -> Result<(Edit, Vec<Id>), EditError> {
    let first = copied.iter().map(|c| c.clip.start).min().ok_or(EditError::NothingToDo)?;
    let mut tracks = seq.tracks.clone();
    let mut links = std::collections::HashMap::new();
    let mut ids = Vec::new();
    // Clips copied from one track stay together on one track.
    let mut homes: Vec<Id> = copied.iter().map(|c| c.track).collect();
    homes.dedup();
    for home in homes {
        let group: Vec<Clip> = copied
            .iter()
            .filter(|c| c.track == home)
            .map(|c| {
                let mut n = c.clip.clone();
                n.id = Id::new();
                n.start = (at.max(0) + c.clip.start - first).max(0);
                n.link = n.link.map(|l| *links.entry(l).or_insert_with(Id::new));
                for e in &mut n.effects {
                    e.id = Id::new();
                }
                n
            })
            .collect();
        let kind = copied.iter().find(|c| c.track == home).expect("from the list").kind;
        let fits = |t: &Track| t.kind == kind && !t.locked && group.iter().all(|c| t.is_free(c.start, c.duration, None));
        let own = tracks.iter().position(|t| t.id == home && fits(t));
        let to = own.or_else(|| tracks.iter().position(fits)).unwrap_or_else(|| new_track(&mut tracks, kind));
        ids.extend(group.iter().map(|c| c.id));
        tracks[to].clips.extend(group);
        tracks[to].sort();
    }
    Ok((Edit::SetTracks(tracks), ids))
}

/// Adds an empty track on top (video) or at the bottom (audio); returns its index.
fn new_track(tracks: &mut Vec<Track>, kind: TrackKind) -> usize {
    let at = match kind {
        TrackKind::Video => tracks.iter().rposition(|t| t.kind == kind).map_or(0, |i| i + 1),
        TrackKind::Audio => tracks.len(),
    };
    tracks.insert(at, Track::new(kind, if kind == TrackKind::Video { "V0" } else { "A0" }));
    at
}

/// Copies clips to right after the last of them.
pub fn duplicate(seq: &Sequence, clips: &[Id]) -> Result<(Edit, Vec<Id>), EditError> {
    let c = copy(seq, clips);
    let end = c.iter().map(|c| c.clip.end()).max().ok_or(EditError::NoSuchClip)?;
    paste(seq, &c, end)
}

/// Gives clips the look (or for sound clips, the sound) of `from`: placement, fit, crop,
/// blend, color and effects; or volume, fades and audio effects.
pub fn paste_look(seq: &Sequence, from: &Copied, to: &[Id]) -> Result<Edit, EditError> {
    let edits: Vec<Edit> = to
        .iter()
        .filter_map(|id| seq.find_clip(*id))
        .filter(|(t, _)| t.kind == from.kind)
        .map(|(_, c)| {
            let (mut n, f) = (c.clone(), from.clip.clone());
            n.effects = f.effects;
            for e in &mut n.effects {
                e.id = Id::new();
            }
            if from.kind == TrackKind::Audio {
                n.volume_db = f.volume_db;
            } else {
                n.transform = f.transform;
                n.fit = f.fit;
                n.crop = f.crop;
                n.blend = f.blend;
                n.color = f.color;
            }
            Edit::ReplaceClip { clip: n }
        })
        .collect();
    if edits.is_empty() { Err(EditError::NothingToDo) } else { Ok(Edit::Batch(edits)) }
}

/// The clip and the clips linked to it that cover the same time: (track, clip) indices.
fn with_sync(seq: &Sequence, clip: Id) -> Result<Vec<(usize, usize)>, EditError> {
    let (_, c) = seq.find_clip(clip).ok_or(EditError::NoSuchClip)?;
    let (link, span) = (c.link, (c.start, c.duration));
    let mut out = Vec::new();
    for (ti, t) in seq.tracks.iter().enumerate() {
        for (ci, o) in t.clips.iter().enumerate() {
            if o.id == clip || (link.is_some() && o.link == link && (o.start, o.duration) == span) {
                if t.locked {
                    return Err(EditError::TrackLocked);
                }
                out.push((ti, ci));
            }
        }
    }
    Ok(out)
}

/// Puts a transition on a clip's start or end (`None` removes it). On a cut between two
/// touching clips it is one transition, whichever clip it was asked for on.
pub fn set_transition(seq: &Sequence, clip: Id, at_start: bool, tr: Option<Transition>) -> Result<Edit, EditError> {
    let (t, c) = seq.find_clip(clip).ok_or(EditError::NoSuchClip)?;
    let i = t.clips.iter().position(|x| x.id == clip).expect("found");
    let mut out = Vec::new();
    let cut = if at_start {
        i.checked_sub(1).map(|j| (&t.clips[j], c)).filter(|(p, _)| p.end() == c.start)
    } else {
        t.clips.get(i + 1).map(|n| (c, n)).filter(|(_, n)| n.start == c.end())
    };
    match cut {
        Some((a, b)) => {
            out.push(Clip { trans_out: None, ..a.clone() });
            out.push(Clip { trans_in: tr, ..b.clone() });
        }
        None if at_start => out.push(Clip { trans_in: tr, ..c.clone() }),
        None => out.push(Clip { trans_out: tr, ..c.clone() }),
    }
    Ok(Edit::Batch(out.into_iter().map(|clip| Edit::ReplaceClip { clip }).collect()))
}

/// The transition at a clip's start or end, wherever it is kept.
pub fn transition_of(track: &Track, clip: Id, at_start: bool) -> Option<&Transition> {
    track.transitions().find(|s| if at_start { s.to } else { s.from }.is_some_and(|c| c.id == clip)).map(|s| s.transition)
}

/// Adds an adjustment layer over `start..start+duration`, on the top video track if it's
/// free there, else on a new one above. Returns the edit and the clip's id.
pub fn adjustment_layer(seq: &Sequence, start: Frame, duration: Frame) -> (Edit, Id) {
    let clip = Clip::new("Adjustment", ClipSource::Adjustment, start.max(0), duration.max(1));
    let id = clip.id;
    let top = seq.tracks_of(TrackKind::Video).last().filter(|t| !t.locked && t.is_free(clip.start, clip.duration, None)).map(|t| t.id);
    let edit = match top {
        Some(track) => Edit::AddClip { track, clip },
        None => {
            let mut track = Track::new(TrackKind::Video, "V0");
            track.clips.push(clip);
            Edit::AddTrack { track }
        }
    };
    (edit, id)
}

/// Plays a clip (and its linked sound or picture) at `speed` percent: it gets shorter or
/// longer, and later clips on its tracks move to keep their gaps.
pub fn set_speed(seq: &Sequence, clip: Id, speed: f32, reverse: bool) -> Result<Edit, EditError> {
    retime(seq, clip, speed, reverse, None)
}

/// [`set_speed`], and Smooth Slow-Mo for the clip (`Some(None)` removes it) in the same step.
pub fn retime(seq: &Sequence, clip: Id, speed: f32, reverse: bool, smooth: Option<Option<Smooth>>) -> Result<Edit, EditError> {
    if !(1.0..=10_000.0).contains(&speed) {
        return Err(EditError::OutOfRange);
    }
    let mut tracks = seq.tracks.clone();
    for (ti, ci) in with_sync(seq, clip)? {
        let c = &mut tracks[ti].clips[ci];
        let (old_end, old) = (c.end(), c.duration);
        c.duration = ((old as f64 * c.speed_factor() / (speed as f64 / 100.0)).round() as Frame).max(1);
        c.speed = speed;
        c.reverse = reverse;
        c.scale_keys(c.duration as f64 / old as f64);
        if let Some(how) = smooth.filter(|_| c.id == clip) {
            c.set_smooth(how);
        }
        let shift = c.duration - old;
        for o in tracks[ti].clips[ci + 1..].iter_mut().filter(|o| o.start >= old_end) {
            o.start += shift;
        }
    }
    Ok(Edit::SetTracks(tracks))
}

/// Holds the picture at `at` still for `hold` frames; what follows moves later (its
/// sound pauses with it). Returns the edit and the still's clip id.
pub fn freeze_frame(seq: &Sequence, clip: Id, at: Frame, hold: Frame) -> Result<(Edit, Id), EditError> {
    let (t, c) = seq.find_clip(clip).ok_or(EditError::NoSuchClip)?;
    if t.kind != TrackKind::Video {
        return Err(EditError::WrongTrackKind);
    }
    if at < c.start || at >= c.end() || hold < 1 {
        return Err(EditError::OutOfRange);
    }
    let mut still = c.clone();
    let rel = (at - c.start) as f32;
    still.id = Id::new();
    still.name = format!("{} (still)", c.name);
    let shown = c.source_time(at as f64).max(0.0);
    (still.source_in, still.source_part) = (shown.floor() as Frame, shown.fract() as f32);
    still.freeze = true;
    still.speed = 100.0;
    still.reverse = false;
    (still.start, still.duration) = (at, hold);
    (still.link, still.trans_in, still.trans_out) = (None, None, None);
    for p in still.params_mut() {
        *p = p.at(rel).into();
    }
    for m in &mut still.masks {
        m.path = crate::shape::AnimPath::new(m.path.at(rel));
    }
    let on: Vec<usize> = with_sync(seq, clip)?.into_iter().map(|(ti, _)| ti).collect();
    let mut work = seq.clone();
    if at > c.start {
        apply(&mut work, &Edit::Split { clip, at })?;
    }
    let video = work.tracks.iter().position(|x| x.id == t.id).expect("same tracks");
    for ti in on {
        for o in work.tracks[ti].clips.iter_mut().filter(|o| o.start >= at) {
            o.start += hold;
        }
    }
    let id = still.id;
    work.tracks[video].clips.push(still);
    work.tracks[video].sort();
    Ok((Edit::SetTracks(work.tracks), id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ClipSource;
    use crate::time::FrameRate;

    /// A 100-frame video with linked sound at 10, then another video at 150.
    fn seq() -> (Sequence, Id, Id, Id) {
        let mut s = Sequence::with_default_tracks("S", FrameRate::FPS_30);
        let link = Some(Id::new());
        let mk = |name: &str, start, dur| Clip::new(name, ClipSource::Media(Id::new()), start, dur);
        let (mut v, mut a, b) = (mk("v", 10, 100), mk("a", 10, 100), mk("b", 150, 50));
        (v.link, a.link) = (link, link);
        v.source_in = 20;
        a.source_in = 20;
        let ids = (v.id, a.id, b.id);
        s.tracks[0].clips = vec![v, b];
        s.tracks[3].clips = vec![a];
        (s, ids.0, ids.1, ids.2)
    }

    fn run(s: &mut Sequence, e: Edit) {
        apply(s, &e).unwrap();
    }

    #[test]
    fn paste_keeps_layout_and_overwrites_nothing() {
        let (mut s, v, a, _) = seq();
        let c = copy(&s, &[v, a]);
        // Free at 300: back on the same tracks, linked to each other but not the originals.
        let (e, ids) = paste(&s, &c, 300).unwrap();
        run(&mut s, e);
        let (t0, n0) = s.find_clip(ids[0]).unwrap();
        let (t1, n1) = s.find_clip(ids[1]).unwrap();
        assert_eq!((t0.id, t1.id, n0.start, n1.start), (s.tracks[0].id, s.tracks[3].id, 300, 300));
        assert!(n0.link.is_some() && n0.link == n1.link && n0.link != s.find_clip(v).unwrap().1.link);
        // On top of itself: other tracks.
        let (e, ids) = paste(&s, &c, 10).unwrap();
        run(&mut s, e);
        assert_ne!(s.find_clip(ids[0]).unwrap().0.id, s.tracks[0].id);
        assert_eq!(s.find_clip(v).unwrap().1.start, 10);
        // Every track taken: a new one is made.
        let videos = s.tracks_of(TrackKind::Video).count();
        for _ in 0..3 {
            let (e, _) = paste(&s, &c, 10).unwrap();
            run(&mut s, e);
        }
        assert!(s.tracks_of(TrackKind::Video).count() > videos);
        assert!(paste(&s, &[], 0).is_err());
    }

    #[test]
    fn duplicate_goes_right_after() {
        let (mut s, _, _, b) = seq();
        let (e, ids) = duplicate(&s, &[b]).unwrap();
        run(&mut s, e);
        assert_eq!(s.find_clip(ids[0]).unwrap().1.start, 200);
    }

    #[test]
    fn smooth_slow_motion_runs_on_through_cuts() {
        let (mut s, v, a, _) = seq();
        let e = retime(&s, v, 30.0, false, Some(Some(Smooth::Motion))).unwrap();
        run(&mut s, e);
        assert_eq!(s.find_clip(v).unwrap().1.smooth(), Some(Smooth::Motion));
        assert!(s.find_clip(a).unwrap().1.effects.is_empty(), "only the picture");
        for reverse in [false, true] {
            let mut s = s.clone();
            s.tracks[0].clips[0].reverse = reverse;
            let whole = s.find_clip(v).unwrap().1.clone();
            // Cut twice, and the last part's start dragged in: each moment shows the same.
            for at in [17, 45] {
                let clip = s.tracks[0].clips.iter().find(|c| c.contains(at)).unwrap().id;
                apply(&mut s, &Edit::Split { clip, at }).unwrap();
            }
            let last = s.tracks[0].clips[2].clone();
            apply(&mut s, &Edit::Trim { clip: last.id, new_start: 52, new_end: last.end() - 5 }).unwrap();
            for c in &s.tracks[0].clips[..3] {
                for t in c.start..c.end() {
                    let (x, y) = (c.source_time(t as f64), whole.source_time(t as f64));
                    assert!((x - y).abs() < 1e-3, "{reverse} {t}: {x} {y}");
                }
            }
            // A still holds the picture shown there, in-between or not.
            let (e, id) = freeze_frame(&s, s.tracks[0].clips[1].id, 20, 10).unwrap();
            run(&mut s, e);
            let still = s.find_clip(id).unwrap().1;
            assert!((still.source_time(25.0) - whole.source_time(20.0)).abs() < 1e-3);
            assert!(still.between_frames(still.source_time(25.0), s.rate, 30.0).is_some());
        }
        // Frames are counted as the video has them: 60 a second at half speed need none made.
        let c = s.find_clip(v).unwrap().1;
        let at = |x, fps| c.between_frames(x, FrameRate::FPS_30, fps).map(|(_, r, i, p)| (r.num, i, p)).unwrap();
        assert_eq!(at(10.5, 30.0), (30, 10, 0.5));
        assert_eq!(at(10.5, 60.0), (60, 21, 0.0));
        assert_eq!(at(10.0, 23.976), (24000, 7, 0.992));
        let e = set_speed(&s, v, 100.0, false).unwrap();
        run(&mut s, e);
        assert!(s.find_clip(v).unwrap().1.between_frames(3.5, s.rate, 30.0).is_none(), "nothing to do at normal speed");
    }

    #[test]
    fn speed_retimes_linked_clips_and_ripples() {
        let (mut s, v, a, b) = seq();
        s.tracks[0].clips[0].transform.scale.keys = vec![crate::Keyframe { at: 50, value: 1.0, ease: Default::default() }];
        let e = set_speed(&s, v, 200.0, false).unwrap();
        run(&mut s, e);
        let c = s.find_clip(v).unwrap().1.clone();
        assert_eq!((c.duration, c.source_in, c.source_out()), (50, 20, 120), "same footage, half as long");
        assert_eq!(c.transform.scale.keys[0].at, 25);
        assert_eq!(s.find_clip(a).unwrap().1.duration, 50, "the sound follows");
        assert_eq!(s.find_clip(b).unwrap().1.start, 100, "the gap stays 40 frames");
        let e = set_speed(&s, v, 50.0, true).unwrap();
        run(&mut s, e);
        assert_eq!((s.find_clip(v).unwrap().1.duration, s.find_clip(b).unwrap().1.start), (200, 250));
        assert!(set_speed(&s, v, 0.0, false).is_err());
    }

    #[test]
    fn freeze_holds_a_frame_and_moves_the_rest() {
        let (mut s, v, a, b) = seq();
        let (e, id) = freeze_frame(&s, v, 40, 60).unwrap();
        run(&mut s, e);
        let still = s.find_clip(id).unwrap().1;
        assert_eq!((still.start, still.duration, still.source_in), (40, 60, 50));
        assert_eq!((still.source_time(40.0), still.source_time(99.0)), (50.0, 50.0));
        assert_eq!(s.find_clip(v).unwrap().1.end(), 40);
        assert_eq!(s.tracks[0].clips.iter().map(|c| (c.start, c.source_in)).collect::<Vec<_>>(), [(10, 20), (40, 50), (100, 50), (210, 0)]);
        assert_eq!(s.find_clip(b).unwrap().1.start, 210);
        // The sound is cut too, with a pause under the still.
        assert_eq!(s.find_clip(a).unwrap().1.end(), 40);
        assert_eq!(s.tracks[3].clips[1].start, 100);
        // A still can be made any length.
        apply(&mut s, &Edit::Batch(vec![Edit::Trim { clip: id, new_start: 45, new_end: 100 }])).unwrap();
        assert_eq!(s.find_clip(id).unwrap().1.source_in, 50);
    }

    #[test]
    fn one_transition_per_cut() {
        let (mut s, v, _, b) = seq();
        s.tracks[0].clips[1].start = 110;
        let tr = |k: &str| Some(Transition { kind: k.into(), duration: 20, params: vec![], pace: Default::default() });
        for (clip, start, kind) in [(v, false, "wipe"), (b, true, "push")] {
            let e = set_transition(&s, clip, start, tr(kind)).unwrap();
            run(&mut s, e);
            let t = &s.tracks[0];
            let spans: Vec<_> = t.transitions().map(|x| (x.start, x.end, x.transition.kind.as_str())).collect();
            assert_eq!(spans, [(100, 120, kind)]);
            assert_eq!(transition_of(t, v, false), transition_of(t, b, true));
        }
        let e = set_transition(&s, v, false, None).unwrap();
        run(&mut s, e);
        assert_eq!(s.tracks[0].transitions().count(), 0);
    }

    #[test]
    fn adjustment_layers_go_on_top() {
        let (mut s, ..) = seq();
        for _ in 0..2 {
            let (e, id) = adjustment_layer(&s, 0, 90);
            run(&mut s, e);
            let top = s.tracks_of(TrackKind::Video).last().unwrap();
            assert_eq!(top.clips[0].id, id);
        }
    }

    #[test]
    fn looks_paste_between_same_kinds() {
        let (mut s, v, a, b) = seq();
        s.tracks[0].clips[0].color.exposure = 1.0.into();
        let from = copy(&s, &[v]).remove(0);
        let e = paste_look(&s, &from, &[a, b]).unwrap();
        run(&mut s, e);
        assert_eq!(s.find_clip(b).unwrap().1.color.exposure.value, 1.0);
        assert_eq!(s.find_clip(b).unwrap().1.start, 150);
        assert_eq!(s.find_clip(a).unwrap().1.color.exposure.value, 0.0);
    }
}
