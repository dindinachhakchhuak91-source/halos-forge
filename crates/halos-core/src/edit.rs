//! Editing commands and undo/redo history.
//!
//! Every change to a sequence goes through [`Edit`], applied with [`History::apply`].
//! History currently stores a snapshot of the sequence before each edit, which is simple
//! and always correct; it can be swapped for per-command inverses if projects get large.

use crate::model::{Clip, Id, Marker, Sequence, Track, TrackKind};
use crate::time::{Frame, FrameRate};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Edit {
    AddClip { track: Id, clip: Clip },
    RemoveClip { clip: Id },
    /// Remove a clip and pull every later clip on its track left to close the gap.
    RippleDelete { clip: Id },
    /// Move a clip to a new start and (possibly different, same-kind) track.
    MoveClip { clip: Id, track: Id, start: Frame },
    /// Cut a clip in two at `at` (razor tool). Linked clips under `at` are cut too.
    Split { clip: Id, at: Frame },
    /// Cut every clip under `at` on unlocked tracks.
    SplitAll { at: Frame },
    /// Change a clip's start edge (`new_start`) and/or end edge (`new_end`).
    Trim { clip: Id, new_start: Frame, new_end: Frame },
    /// Replace a clip's settings (transform, effects, speed, title, ...). The clip may
    /// also change its start/duration if the new range is free.
    ReplaceClip { clip: Clip },
    /// Move several clips at once (group drag). All clips are lifted first, so clips in
    /// the group may move into each other's old positions.
    MoveMany { moves: Vec<ClipMove> },
    /// Insert a track: video tracks go above the existing video tracks, audio below.
    AddTrack { track: Track },
    /// Insert a track at `index` in `Sequence::tracks` (video tracks must stay before
    /// audio tracks). Used for "add track above / below".
    InsertTrack { track: Track, index: usize },
    /// Remove a track and the clips on it. Audio tracks may all go; one video track stays.
    RemoveTrack { track: Id },
    /// Rename or change the lock/visibility/mute/solo flags of a track.
    SetTrack { track: Id, name: String, locked: bool, enabled: bool, solo: bool },
    /// Change a track's color (`None` = default for its kind).
    SetTrackColor { track: Id, color: Option<[u8; 3]> },
    SetMarkers(Vec<Marker>),
    SetInOut { in_point: Option<Frame>, out_point: Option<Frame> },
    /// Change sequence settings. Changing the frame rate re-times every clip.
    SetSequenceSettings { name: String, width: u32, height: u32, rate: FrameRate },
    /// Replace the frame-by-frame drawing (frames, layers, onion skin).
    SetDrawing(crate::drawing::Drawing),
    /// Replace what's drawn on one layer of one frame (a stroke, a fill, clearing):
    /// its pixels, and its Vector Pen strokes when `vectors` is given (else they stay).
    SetCel {
        frame: Id,
        layer: Id,
        raster: crate::paint::Raster,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vectors: Option<Vec<crate::vector::VectorStroke>>,
    },
    /// Replace every track, for changes that touch many clips at once (see [`crate::ops`]).
    SetTracks(Vec<Track>),
    /// Several edits applied as one all-or-nothing step.
    Batch(Vec<Edit>),
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ClipMove {
    pub clip: Id,
    pub track: Id,
    pub start: Frame,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    NoSuchClip,
    NoSuchTrack,
    TrackLocked,
    WrongTrackKind,
    Overlap,
    OutOfRange,
    NothingToDo,
    LastTrack,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            EditError::NoSuchClip => "clip not found",
            EditError::NoSuchTrack => "track not found",
            EditError::TrackLocked => "track is locked",
            EditError::WrongTrackKind => "clip cannot go on that kind of track",
            EditError::Overlap => "clips would overlap",
            EditError::OutOfRange => "position is out of range",
            EditError::NothingToDo => "nothing to do",
            EditError::LastTrack => "a sequence needs at least one video track",
        };
        f.write_str(s)
    }
}

impl std::error::Error for EditError {}

fn track_index_of_clip(seq: &Sequence, clip: Id) -> Result<(usize, usize), EditError> {
    seq.tracks
        .iter()
        .enumerate()
        .find_map(|(ti, t)| t.clips.iter().position(|c| c.id == clip).map(|ci| (ti, ci)))
        .ok_or(EditError::NoSuchClip)
}

/// Cuts `clip` at `at`, returning the right part. Keyframes, transitions and the source
/// position follow each part.
fn split_clip(clip: &mut Clip, at: Frame) -> Clip {
    let offset = at - clip.start;
    let mut right = clip.clone();
    right.id = Id::new();
    right.start = at;
    right.duration = clip.duration - offset;
    (right.source_in, right.source_part) = clip.source_in_for(at, clip.end());
    right.shift_keys(-offset);
    right.gain_keys.retain(|k| k.at >= 0);
    right.trans_in = None;
    (clip.source_in, clip.source_part) = clip.source_in_for(clip.start, at);
    clip.duration = offset;
    clip.gain_keys.retain(|k| k.at < offset);
    clip.trans_out = None;
    right
}

/// Splits every clip in `targets` (track index, clip index) at `at`; right halves of
/// linked clips get a fresh shared link id.
fn split_many(seq: &mut Sequence, mut targets: Vec<(usize, usize)>, at: Frame) {
    // Highest clip index first so earlier inserts don't shift later targets.
    targets.sort_by(|a, b| b.cmp(a));
    let mut relink: std::collections::HashMap<Id, Id> = Default::default();
    for (ti, ci) in targets {
        let t = &mut seq.tracks[ti];
        let mut right = split_clip(&mut t.clips[ci], at);
        if let Some(l) = right.link {
            right.link = Some(*relink.entry(l).or_insert_with(Id::new));
        }
        t.clips.insert(ci + 1, right);
    }
}

fn retime(seq: &mut Sequence, to: FrameRate) {
    let f = to.as_f64() / seq.rate.as_f64();
    let r = |x: Frame| (x as f64 * f).round() as Frame;
    for t in &mut seq.tracks {
        for c in &mut t.clips {
            let (s, e) = (r(c.start), r(c.end()));
            c.start = s;
            c.duration = (e - s).max(1);
            c.source_in = ((c.source_in as f64 + c.source_part as f64) * f).round() as Frame;
            c.source_part = 0.0;
            c.scale_keys(f);
            for tr in [&mut c.trans_in, &mut c.trans_out].into_iter().flatten() {
                tr.duration = r(tr.duration).max(1);
            }
            if let Some(st) = &mut c.stabilize {
                st.path.clear();
            }
        }
    }
    for m in &mut seq.markers {
        m.at = r(m.at);
    }
    seq.in_point = seq.in_point.map(r);
    seq.out_point = seq.out_point.map(r);
    seq.rate = to;
}

/// Applies an edit in place. On error the sequence is left unchanged.
pub fn apply(seq: &mut Sequence, edit: &Edit) -> Result<(), EditError> {
    match edit {
        Edit::AddClip { track, clip } => {
            let t = seq.track_mut(*track).ok_or(EditError::NoSuchTrack)?;
            if t.locked {
                return Err(EditError::TrackLocked);
            }
            if clip.start < 0 || clip.duration <= 0 {
                return Err(EditError::OutOfRange);
            }
            if !t.is_free(clip.start, clip.duration, None) {
                return Err(EditError::Overlap);
            }
            t.clips.push(clip.clone());
            t.sort();
        }
        Edit::RemoveClip { clip } => {
            let (ti, ci) = track_index_of_clip(seq, *clip)?;
            if seq.tracks[ti].locked {
                return Err(EditError::TrackLocked);
            }
            seq.tracks[ti].clips.remove(ci);
        }
        Edit::RippleDelete { clip } => {
            let (ti, ci) = track_index_of_clip(seq, *clip)?;
            let t = &mut seq.tracks[ti];
            if t.locked {
                return Err(EditError::TrackLocked);
            }
            let removed = t.clips.remove(ci);
            for c in t.clips.iter_mut().filter(|c| c.start >= removed.end()) {
                c.start -= removed.duration;
            }
        }
        Edit::MoveClip { clip, track, start } => {
            if *start < 0 {
                return Err(EditError::OutOfRange);
            }
            let (ti, ci) = track_index_of_clip(seq, *clip)?;
            let to = seq.tracks.iter().position(|t| t.id == *track).ok_or(EditError::NoSuchTrack)?;
            if seq.tracks[ti].locked || seq.tracks[to].locked {
                return Err(EditError::TrackLocked);
            }
            if seq.tracks[ti].kind != seq.tracks[to].kind {
                return Err(EditError::WrongTrackKind);
            }
            let dur = seq.tracks[ti].clips[ci].duration;
            if !seq.tracks[to].is_free(*start, dur, Some(*clip)) {
                return Err(EditError::Overlap);
            }
            let mut c = seq.tracks[ti].clips.remove(ci);
            c.start = *start;
            seq.tracks[to].clips.push(c);
            seq.tracks[to].sort();
        }
        Edit::Split { clip, at } => {
            let (ti, ci) = track_index_of_clip(seq, *clip)?;
            if seq.tracks[ti].locked {
                return Err(EditError::TrackLocked);
            }
            let c = &seq.tracks[ti].clips[ci];
            if *at <= c.start || *at >= c.end() {
                return Err(EditError::OutOfRange);
            }
            let mut targets = vec![(ti, ci)];
            if let Some(l) = c.link {
                for (tj, t) in seq.tracks.iter().enumerate().filter(|(_, t)| !t.locked) {
                    for (cj, o) in t.clips.iter().enumerate() {
                        if o.link == Some(l) && o.id != *clip && *at > o.start && *at < o.end() {
                            targets.push((tj, cj));
                        }
                    }
                }
            }
            split_many(seq, targets, *at);
        }
        Edit::SplitAll { at } => {
            let targets: Vec<(usize, usize)> = seq
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.locked)
                .filter_map(|(ti, t)| t.clips.iter().position(|c| *at > c.start && *at < c.end()).map(|ci| (ti, ci)))
                .collect();
            if targets.is_empty() {
                return Err(EditError::NothingToDo);
            }
            split_many(seq, targets, *at);
        }
        Edit::Trim { clip, new_start, new_end } => {
            let (ti, ci) = track_index_of_clip(seq, *clip)?;
            let t = &seq.tracks[ti];
            if t.locked {
                return Err(EditError::TrackLocked);
            }
            if *new_end <= *new_start || *new_start < 0 {
                return Err(EditError::OutOfRange);
            }
            let c = &t.clips[ci];
            let (new_in, new_part) = c.source_in_for(*new_start, *new_end);
            if new_in < 0 {
                return Err(EditError::OutOfRange);
            }
            if !t.is_free(*new_start, new_end - new_start, Some(*clip)) {
                return Err(EditError::Overlap);
            }
            let c = &mut seq.tracks[ti].clips[ci];
            let shift = new_start - c.start;
            c.shift_keys(-shift);
            (c.source_in, c.source_part) = (new_in, new_part);
            c.start = *new_start;
            c.duration = new_end - new_start;
        }
        Edit::ReplaceClip { clip } => {
            let (ti, ci) = track_index_of_clip(seq, clip.id)?;
            let t = &mut seq.tracks[ti];
            if t.locked {
                return Err(EditError::TrackLocked);
            }
            if clip.start < 0 || clip.duration <= 0 || clip.source_in < 0 {
                return Err(EditError::OutOfRange);
            }
            if !t.is_free(clip.start, clip.duration, Some(clip.id)) {
                return Err(EditError::Overlap);
            }
            t.clips[ci] = clip.clone();
            t.sort();
        }
        Edit::MoveMany { moves } => {
            if moves.is_empty() {
                return Err(EditError::NothingToDo);
            }
            let mut work = seq.clone();
            // Lift every moved clip out of its track.
            let mut lifted = Vec::with_capacity(moves.len());
            for m in moves {
                if m.start < 0 {
                    return Err(EditError::OutOfRange);
                }
                let (ti, ci) = track_index_of_clip(&work, m.clip)?;
                let to = work.tracks.iter().position(|t| t.id == m.track).ok_or(EditError::NoSuchTrack)?;
                if work.tracks[ti].locked || work.tracks[to].locked {
                    return Err(EditError::TrackLocked);
                }
                if work.tracks[ti].kind != work.tracks[to].kind {
                    return Err(EditError::WrongTrackKind);
                }
                let mut c = work.tracks[ti].clips.remove(ci);
                c.start = m.start;
                lifted.push((to, c));
            }
            // Put them back at their new places.
            for (to, c) in lifted {
                if !work.tracks[to].is_free(c.start, c.duration, None) {
                    return Err(EditError::Overlap);
                }
                work.tracks[to].clips.push(c);
                work.tracks[to].sort();
            }
            *seq = work;
        }
        Edit::AddTrack { track } => {
            let at = match track.kind {
                TrackKind::Video => seq.tracks.iter().rposition(|t| t.kind == TrackKind::Video).map(|i| i + 1).unwrap_or(0),
                TrackKind::Audio => seq.tracks.len(),
            };
            seq.tracks.insert(at, track.clone());
            seq.renumber_tracks();
        }
        Edit::InsertTrack { track, index } => {
            let videos = seq.tracks_of(TrackKind::Video).count();
            let ok = match track.kind {
                TrackKind::Video => *index <= videos,
                TrackKind::Audio => *index >= videos && *index <= seq.tracks.len(),
            };
            if !ok {
                return Err(EditError::OutOfRange);
            }
            seq.tracks.insert(*index, track.clone());
            seq.renumber_tracks();
        }
        Edit::RemoveTrack { track } => {
            let i = seq.tracks.iter().position(|t| t.id == *track).ok_or(EditError::NoSuchTrack)?;
            let kind = seq.tracks[i].kind;
            if kind == TrackKind::Video && seq.tracks_of(kind).count() <= 1 {
                return Err(EditError::LastTrack);
            }
            if seq.tracks[i].locked {
                return Err(EditError::TrackLocked);
            }
            seq.tracks.remove(i);
            seq.renumber_tracks();
        }
        Edit::SetTrack { track, name, locked, enabled, solo } => {
            let t = seq.track_mut(*track).ok_or(EditError::NoSuchTrack)?;
            t.name = name.clone();
            t.locked = *locked;
            t.enabled = *enabled;
            t.solo = *solo;
        }
        Edit::SetTrackColor { track, color } => {
            seq.track_mut(*track).ok_or(EditError::NoSuchTrack)?.color = *color;
        }
        Edit::SetMarkers(m) => {
            let mut m = m.clone();
            m.sort_by_key(|k| k.at);
            seq.markers = m;
        }
        Edit::SetInOut { in_point, out_point } => {
            if let (Some(a), Some(b)) = (in_point, out_point) {
                if b < a {
                    return Err(EditError::OutOfRange);
                }
            }
            seq.in_point = *in_point;
            seq.out_point = *out_point;
        }
        Edit::SetSequenceSettings { name, width, height, rate } => {
            // Pictures can be tiny (pixel art) or as big as a canvas gets.
            let sides = if seq.kind == crate::model::SeqKind::Image { 1..=crate::canvas_ops::CANVAS_MAX } else { 16..=8192 };
            if !sides.contains(width) || !sides.contains(height) || rate.as_f64() <= 0.0 {
                return Err(EditError::OutOfRange);
            }
            if *rate != seq.rate {
                retime(seq, *rate);
            }
            seq.name = name.clone();
            seq.width = *width;
            seq.height = *height;
        }
        Edit::SetDrawing(d) => {
            if d.problem().is_some() {
                return Err(EditError::OutOfRange);
            }
            if *d == seq.drawing {
                return Err(EditError::NothingToDo);
            }
            seq.drawing = d.clone();
        }
        Edit::SetCel { frame, layer, raster, vectors } => {
            let d = &mut seq.drawing;
            if !d.has_cels(*layer) {
                return Err(EditError::OutOfRange);
            }
            if vectors.iter().flatten().any(|v| v.problem().is_some()) {
                return Err(EditError::OutOfRange);
            }
            let f = d.frames.iter_mut().find(|f| f.id == *frame).ok_or(EditError::OutOfRange)?;
            let vectors = vectors.clone().unwrap_or_else(|| f.vectors(*layer).to_vec());
            let same_px = f.cel(*layer).map_or(raster.is_empty(), |r| r == raster);
            if same_px && f.vectors(*layer) == vectors.as_slice() {
                return Err(EditError::NothingToDo);
            }
            f.set_art(*layer, raster.clone(), vectors.clone());
            // A layer that's the same on every frame changes on all of them.
            if d.layers.iter().any(|l| l.still && l.id == *layer) {
                for f in &mut d.frames {
                    f.set_art(*layer, raster.clone(), vectors.clone());
                }
            }
        }
        Edit::SetTracks(tracks) => {
            let videos = tracks.iter().take_while(|t| t.kind == TrackKind::Video).count();
            if videos == 0 && seq.tracks_of(TrackKind::Video).next().is_some() {
                return Err(EditError::LastTrack);
            }
            if tracks[videos..].iter().any(|t| t.kind == TrackKind::Video) {
                return Err(EditError::WrongTrackKind);
            }
            for t in tracks {
                if t.clips.iter().any(|c| c.start < 0 || c.duration <= 0 || c.source_in < 0) {
                    return Err(EditError::OutOfRange);
                }
                if t.clips.windows(2).any(|w| w[0].end() > w[1].start) {
                    return Err(EditError::Overlap);
                }
            }
            seq.tracks = tracks.clone();
            seq.renumber_tracks();
        }
        Edit::Batch(edits) => {
            // A part that changes nothing is skipped; the whole fails only if none does.
            let mut work = seq.clone();
            let mut changed = false;
            for e in edits {
                match apply(&mut work, e) {
                    Ok(()) => changed = true,
                    Err(EditError::NothingToDo) => {}
                    Err(e) => return Err(e),
                }
            }
            if !changed {
                return Err(EditError::NothingToDo);
            }
            *seq = work;
        }
    }
    Ok(())
}

/// Puts an audio clip on the first unlocked audio track that's free for its time, or on
/// a new audio track (one undo step either way).
pub fn add_audio(seq: &Sequence, clip: Clip) -> Edit {
    let free = seq.tracks.iter().find(|t| t.kind == TrackKind::Audio && !t.locked && t.clips.iter().all(|c| c.end() <= clip.start || c.start >= clip.end())).map(|t| t.id);
    match free {
        Some(track) => Edit::AddClip { track, clip },
        None => {
            let t = Track::new(TrackKind::Audio, "A0");
            let id = t.id;
            Edit::Batch(vec![Edit::AddTrack { track: t }, Edit::AddClip { track: id, clip }])
        }
    }
}

/// Undo histories and playheads of the sequences not being worked on: each sequence
/// keeps its own while another one is open (see [`Parked::switch`]).
#[derive(Debug, Default)]
pub struct Parked {
    held: std::collections::HashMap<crate::model::Id, (History, f64)>,
}

impl Parked {
    /// Leaves sequence `from` (keeping its history and playhead) and returns those of
    /// `to` (empty history, playhead 0 the first time).
    pub fn switch(&mut self, from: crate::model::Id, history: &mut History, playhead: &mut f64, to: crate::model::Id) {
        if from == to {
            return;
        }
        let (h, p) = self.held.remove(&to).unwrap_or_default();
        self.held.insert(from, (std::mem::replace(history, h), std::mem::replace(playhead, p)));
    }
}

/// How many items at the start and at the end of a list are the same in the next step.
type Same = (usize, usize);

/// Takes out of `list` what `next` has too, at its start and its end.
fn pack<T: PartialEq>(list: &mut Vec<T>, next: &[T]) -> Same {
    let a = list.iter().zip(next).take_while(|(x, y)| x == y).count();
    let room = list.len().min(next.len()) - a;
    let b = list.iter().rev().zip(next.iter().rev()).take(room).take_while(|(x, y)| x == y).count();
    let mid = list.drain(a..list.len() - b).collect();
    *list = mid;
    (a, b)
}

/// Puts back what [`pack`] took out.
fn unpack<T: Clone>(list: &mut Vec<T>, (a, b): Same, next: &[T]) {
    let mut all = Vec::with_capacity(a + list.len() + b);
    all.extend_from_slice(&next[..a]);
    all.append(list);
    all.extend_from_slice(&next[next.len() - b..]);
    *list = all;
}

/// The sequence as it was at one moment.
#[derive(Debug)]
struct Step {
    seq: Sequence,
    /// Bytes of pixels only it holds.
    bytes: usize,
    /// For each track, the clips left out because the step after it has them too, and the
    /// same for the drawing's frames. `None`: nothing is left out.
    same: Option<(Vec<Same>, Same)>,
}

impl Step {
    fn pack(&mut self, next: &Sequence) {
        let tracks = self.seq.tracks.iter_mut().map(|t| next.track(t.id).map_or((0, 0), |n| pack(&mut t.clips, &n.clips))).collect();
        self.same = Some((tracks, pack(&mut self.seq.drawing.frames, &next.drawing.frames)));
    }

    fn unpack(&mut self, next: &Sequence) {
        let Some((tracks, frames)) = self.same.take() else { return };
        for (t, same) in self.seq.tracks.iter_mut().zip(tracks) {
            if let Some(n) = next.track(t.id) {
                unpack(&mut t.clips, same, &n.clips);
            }
        }
        unpack(&mut self.seq.drawing.frames, frames, &next.drawing.frames);
    }
}

/// Moments in a row. The newest is whole; the others hold only what differs from the one
/// after them, so a long history of a big project stays small.
#[derive(Debug, Default)]
struct Steps(std::collections::VecDeque<Step>);

impl Steps {
    fn push(&mut self, seq: Sequence, bytes: usize) {
        if let Some(last) = self.0.back_mut() {
            last.pack(&seq);
        }
        self.0.push_back(Step { seq, bytes, same: None });
    }

    fn pop(&mut self) -> Option<(Sequence, usize)> {
        let s = self.0.pop_back()?;
        if let Some(last) = self.0.back_mut() {
            last.unpack(&s.seq);
        }
        Some((s.seq, s.bytes))
    }
}

/// Undo/redo stack for one sequence.
#[derive(Debug, Default)]
pub struct History {
    /// Oldest first. The depth is capped.
    undo: Steps,
    redo: Steps,
    merge_key: Option<u64>,
}

impl History {
    /// Undo steps kept; older ones are dropped to bound memory.
    pub const MAX_STEPS: usize = 200;
    /// Undo steps kept for an animation.
    pub const MAX_DRAWING_STEPS: usize = 80;
    /// Pixels all undo steps together may hold. Full-canvas changes on a big canvas reach
    /// it first; the last [`MIN_STEPS`](Self::MIN_STEPS) are kept whatever they hold.
    pub const MAX_BYTES: usize = 256 << 20;
    pub const MIN_STEPS: usize = 10;

    pub fn apply(&mut self, seq: &mut Sequence, edit: &Edit) -> Result<(), EditError> {
        self.apply_merging(seq, edit, None)
    }

    /// Like [`apply`](Self::apply), but consecutive edits with the same `merge_key`
    /// become a single undo step (e.g. dragging a slider). Call
    /// [`break_merge`](Self::break_merge) when the interaction ends.
    pub fn apply_merging(&mut self, seq: &mut Sequence, edit: &Edit, merge_key: Option<u64>) -> Result<(), EditError> {
        // A merged edit reuses the snapshot taken at the start of the interaction, so
        // dragging a slider doesn't copy the whole sequence every frame.
        let merging = merge_key.is_some() && merge_key == self.merge_key && self.can_undo();
        let before = if merging { None } else { Some(seq.clone()) };
        apply(seq, edit)?;
        if let Some(before) = before {
            // Animations keep fewer steps: each holds the pixels the stroke changed.
            let cap = if seq.kind.is_drawing() { Self::MAX_DRAWING_STEPS } else { Self::MAX_STEPS };
            let bytes = held_by(&before, seq);
            let mut all = bytes + self.undo.0.iter().map(|u| u.bytes).sum::<usize>();
            while self.undo.0.len() >= cap || (all > Self::MAX_BYTES && self.undo.0.len() >= Self::MIN_STEPS) {
                let Some(old) = self.undo.0.pop_front() else { break };
                all -= old.bytes;
            }
            self.undo.push(before, bytes);
        }
        self.merge_key = merge_key;
        self.redo.0.clear();
        Ok(())
    }

    pub fn break_merge(&mut self) {
        self.merge_key = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.0.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.0.is_empty()
    }

    pub fn undo(&mut self, seq: &mut Sequence) -> bool {
        self.merge_key = None;
        match self.undo.pop() {
            Some((prev, bytes)) => {
                self.redo.push(std::mem::replace(seq, prev), bytes);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self, seq: &mut Sequence) -> bool {
        self.merge_key = None;
        match self.redo.pop() {
            Some((next, bytes)) => {
                self.undo.push(std::mem::replace(seq, next), bytes);
                true
            }
            None => false,
        }
    }
}

/// Bytes of drawn pixels in `before` that `after` doesn't share.
fn held_by(before: &Sequence, after: &Sequence) -> usize {
    let (a, b) = (&before.drawing.frames, &after.drawing.frames);
    a.iter()
        .enumerate()
        .map(|(i, f)| {
            // Nearly always at the same place.
            let now = b.get(i).filter(|g| g.id == f.id).or_else(|| b.iter().find(|g| g.id == f.id));
            f.cels.iter().map(|c| c.raster.bytes_beyond(now.and_then(|g| g.cel(c.layer)))).sum::<usize>()
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipSource, Track, TrackKind};
    use crate::time::FrameRate;

    fn clip(start: Frame, dur: Frame) -> Clip {
        Clip::new("c", ClipSource::Color { rgba: [0, 0, 0, 255] }, start, dur)
    }

    fn seq() -> (Sequence, Id, Id) {
        let mut s = Sequence::new("s", FrameRate::FPS_30);
        let v1 = Track::new(TrackKind::Video, "V1");
        let v2 = Track::new(TrackKind::Video, "V2");
        let (a, b) = (v1.id, v2.id);
        s.tracks.push(v1);
        s.tracks.push(v2);
        (s, a, b)
    }

    /// Big drawings keep fewer undo steps, so they can't fill the memory.
    #[test]
    fn undo_of_big_drawings_stays_within_its_budget() {
        let mut s = Sequence::animation("A", FrameRate::FPS_24, 2048, 2048);
        s.drawing.ensure_started();
        let (frame, layer) = (s.drawing.frames[0].id, s.drawing.layers[0].id);
        let mut h = History::default();
        let paint = |h: &mut History, s: &mut Sequence, n: u8, size: u32| {
            let px = vec![n; (size * size * 4) as usize];
            let raster = crate::paint::Raster::from_rgba(size, size, &px, 0, 0);
            h.apply(s, &Edit::SetCel { frame, layer, raster, vectors: None }).unwrap();
        };
        for n in 1..=40 {
            paint(&mut h, &mut s, n, 2048);
        }
        let held: usize = h.undo.0.iter().map(|u| u.bytes).sum();
        assert!(held <= History::MAX_BYTES && (History::MIN_STEPS..25).contains(&h.undo.0.len()), "{held} in {}", h.undo.0.len());
        assert!(h.undo(&mut s) && h.redo(&mut s));
        // Small ones keep them all.
        let mut h = History::default();
        for n in 1..=60 {
            paint(&mut h, &mut s, n, 100);
        }
        assert_eq!(h.undo.0.len(), 60);
    }

    #[test]
    fn add_rejects_overlap() {
        let (mut s, v1, _) = seq();
        apply(&mut s, &Edit::AddClip { track: v1, clip: clip(0, 100) }).unwrap();
        assert_eq!(apply(&mut s, &Edit::AddClip { track: v1, clip: clip(50, 100) }), Err(EditError::Overlap));
        apply(&mut s, &Edit::AddClip { track: v1, clip: clip(100, 10) }).unwrap();
        assert_eq!(s.duration(), 110);
    }

    #[test]
    fn split_keeps_source_continuous() {
        let (mut s, v1, _) = seq();
        let mut c = clip(10, 100);
        c.source_in = 5;
        let id = c.id;
        apply(&mut s, &Edit::AddClip { track: v1, clip: c }).unwrap();
        apply(&mut s, &Edit::Split { clip: id, at: 40 }).unwrap();
        let t = s.track(v1).unwrap();
        assert_eq!(t.clips.len(), 2);
        assert_eq!((t.clips[0].start, t.clips[0].duration, t.clips[0].source_in), (10, 30, 5));
        assert_eq!((t.clips[1].start, t.clips[1].duration, t.clips[1].source_in), (40, 70, 35));
        assert_eq!(apply(&mut s, &Edit::Split { clip: id, at: 10 }), Err(EditError::OutOfRange));
    }

    #[test]
    fn split_all_cuts_every_unlocked_track() {
        let (mut s, v1, v2) = seq();
        apply(&mut s, &Edit::AddClip { track: v1, clip: clip(0, 100) }).unwrap();
        apply(&mut s, &Edit::AddClip { track: v2, clip: clip(0, 100) }).unwrap();
        s.track_mut(v2).unwrap().locked = true;
        apply(&mut s, &Edit::SplitAll { at: 50 }).unwrap();
        assert_eq!(s.track(v1).unwrap().clips.len(), 2);
        assert_eq!(s.track(v2).unwrap().clips.len(), 1);
    }

    #[test]
    fn ripple_delete_closes_gap() {
        let (mut s, v1, _) = seq();
        let a = clip(0, 30);
        let aid = a.id;
        apply(&mut s, &Edit::AddClip { track: v1, clip: a }).unwrap();
        apply(&mut s, &Edit::AddClip { track: v1, clip: clip(30, 20) }).unwrap();
        apply(&mut s, &Edit::RippleDelete { clip: aid }).unwrap();
        let t = s.track(v1).unwrap();
        assert_eq!(t.clips.len(), 1);
        assert_eq!(t.clips[0].start, 0);
    }

    #[test]
    fn move_between_tracks_and_trim() {
        let (mut s, v1, v2) = seq();
        let c = clip(20, 50);
        let id = c.id;
        apply(&mut s, &Edit::AddClip { track: v1, clip: c }).unwrap();
        apply(&mut s, &Edit::MoveClip { clip: id, track: v2, start: 100 }).unwrap();
        assert!(s.track(v1).unwrap().clips.is_empty());
        apply(&mut s, &Edit::Trim { clip: id, new_start: 110, new_end: 140 }).unwrap();
        let (_, c) = s.find_clip(id).unwrap();
        assert_eq!((c.start, c.duration, c.source_in), (110, 30, 10));
        // Cannot trim past the start of the source media.
        assert_eq!(apply(&mut s, &Edit::Trim { clip: id, new_start: 90, new_end: 140 }), Err(EditError::OutOfRange));
    }

    #[test]
    fn undo_redo_round_trip() {
        let (mut s, v1, _) = seq();
        let mut h = History::default();
        let c = clip(0, 100);
        let id = c.id;
        h.apply(&mut s, &Edit::AddClip { track: v1, clip: c }).unwrap();
        let after_add = s.clone();
        h.apply(&mut s, &Edit::Split { clip: id, at: 50 }).unwrap();
        assert!(h.undo(&mut s));
        assert_eq!(s, after_add);
        assert!(h.redo(&mut s));
        assert_eq!(s.track(v1).unwrap().clips.len(), 2);
        // A failed edit does not touch the history.
        assert!(h.apply(&mut s, &Edit::RemoveClip { clip: Id::new() }).is_err());
        assert!(h.undo(&mut s) && h.undo(&mut s) && !h.undo(&mut s));
    }

    /// Every kind of change, in a random order, and every moment comes back exactly. Steps
    /// of a long timeline hold only the clips that changed.
    #[test]
    fn undo_steps_hold_only_what_changed_and_bring_back_everything() {
        let (mut s, v1, v2) = seq();
        for k in 0..300 {
            apply(&mut s, &Edit::AddClip { track: v1, clip: clip(k * 20, 20) }).unwrap();
        }
        let mut h = History::default();
        let mut seen = vec![s.clone()];
        let mut n = 7u64;
        let mut rnd = |m: usize| {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (n >> 33) as usize % m
        };
        while seen.len() < 150 {
            let on = |t: Id, k: usize| s.track(t).and_then(|t| t.clips.get(k).or(t.clips.last())).cloned();
            let Some(mut c) = on(v1, rnd(300)) else { break };
            let id = c.id;
            let edit = match rnd(8) {
                0 => Edit::RemoveClip { clip: id },
                1 => Edit::RippleDelete { clip: id },
                2 => Edit::Split { clip: id, at: c.start + 5 },
                3 => Edit::MoveClip { clip: id, track: v2, start: rnd(6000) as Frame },
                4 => Edit::InsertTrack { track: Track::new(TrackKind::Video, "V9"), index: rnd(2) },
                5 => Edit::SplitAll { at: rnd(6000) as Frame },
                _ => {
                    c.transform.scale.value = rnd(100) as f32;
                    Edit::ReplaceClip { clip: c }
                }
            };
            // Now and then two changes are one step, as while dragging.
            let key = (rnd(4) == 0).then_some(1);
            let merged = key.is_some() && h.merge_key == key;
            if h.apply_merging(&mut s, &edit, key).is_ok() {
                if merged {
                    seen.pop();
                }
                seen.push(s.clone());
            }
        }
        let steps = &h.undo.0;
        let kept: usize = steps.iter().rev().skip(1).map(|u| u.seq.tracks.iter().map(|t| t.clips.len()).sum::<usize>()).sum();
        assert!(kept < steps.len() * 100, "{kept} clips in {} steps", steps.len());
        for round in 0..2 {
            for (k, want) in seen.iter().enumerate().rev().skip(1) {
                assert!(h.undo(&mut s));
                assert!(s == *want, "undo {round} to {k}");
            }
            assert!(!h.undo(&mut s));
            for (k, want) in seen.iter().enumerate().skip(1) {
                assert!(h.redo(&mut s));
                assert!(s == *want, "redo {round} to {k}");
            }
            assert!(!h.redo(&mut s));
        }
    }

    #[test]
    fn move_many_allows_swapping_into_old_positions() {
        let (mut s, v1, v2) = seq();
        let (a, b) = (clip(0, 10), clip(10, 10));
        let (aid, bid) = (a.id, b.id);
        apply(&mut s, &Edit::AddClip { track: v1, clip: a }).unwrap();
        apply(&mut s, &Edit::AddClip { track: v1, clip: b }).unwrap();
        // Shift both right by 10: A lands on B's old spot.
        let moves = vec![ClipMove { clip: aid, track: v1, start: 10 }, ClipMove { clip: bid, track: v1, start: 20 }];
        apply(&mut s, &Edit::MoveMany { moves }).unwrap();
        let t = s.track(v1).unwrap();
        assert_eq!((t.clips[0].id, t.clips[0].start, t.clips[1].start), (aid, 10, 20));
        // A group move that would overlap something outside the group fails atomically.
        apply(&mut s, &Edit::AddClip { track: v2, clip: clip(0, 5) }).unwrap();
        let before = s.clone();
        let bad = vec![ClipMove { clip: aid, track: v2, start: 0 }, ClipMove { clip: bid, track: v1, start: 40 }];
        assert_eq!(apply(&mut s, &Edit::MoveMany { moves: bad }), Err(EditError::Overlap));
        assert_eq!(s, before);
    }

    #[test]
    fn batch_is_all_or_nothing() {
        let (mut s, v1, _) = seq();
        let (a, b) = (clip(0, 10), clip(20, 10));
        let (aid, bid) = (a.id, b.id);
        apply(&mut s, &Edit::AddClip { track: v1, clip: a }).unwrap();
        apply(&mut s, &Edit::AddClip { track: v1, clip: b }).unwrap();
        let before = s.clone();
        let bad = Edit::Batch(vec![Edit::RemoveClip { clip: aid }, Edit::RemoveClip { clip: Id::new() }]);
        assert!(apply(&mut s, &bad).is_err());
        assert_eq!(s, before);
        apply(&mut s, &Edit::Batch(vec![Edit::RemoveClip { clip: aid }, Edit::RemoveClip { clip: bid }])).unwrap();
        assert!(s.track(v1).unwrap().clips.is_empty());
    }

    #[test]
    fn merged_edits_are_one_undo_step() {
        let (mut s, v1, _) = seq();
        let c = clip(0, 100);
        let id = c.id;
        apply(&mut s, &Edit::AddClip { track: v1, clip: c }).unwrap();
        let original = s.clone();
        let mut h = History::default();
        for i in 0..5 {
            let mut c = s.find_clip(id).unwrap().1.clone();
            c.transform.scale.value = 100.0 + i as f32;
            h.apply_merging(&mut s, &Edit::ReplaceClip { clip: c }, Some(7)).unwrap();
        }
        assert_eq!(s.find_clip(id).unwrap().1.transform.scale.value, 104.0);
        assert!(h.undo(&mut s));
        assert_eq!(s, original);
        assert!(!h.can_undo());
    }

    #[test]
    fn split_follows_speed_reverse_and_links() {
        let (mut s, v1, v2) = seq();
        let link = Some(Id::new());
        let mut a = clip(0, 100);
        a.speed = 200.0;
        a.reverse = true;
        a.source_in = 10;
        a.link = link;
        a.transform.opacity.toggle_animation(60);
        let mut b = clip(0, 100);
        b.link = link;
        let (aid, bid) = (a.id, b.id);
        apply(&mut s, &Edit::AddClip { track: v1, clip: a }).unwrap();
        apply(&mut s, &Edit::AddClip { track: v2, clip: b }).unwrap();
        apply(&mut s, &Edit::Split { clip: aid, at: 40 }).unwrap();
        let t = s.track(v1).unwrap();
        // Reverse at 2x: the left part plays the later source frames.
        assert_eq!((t.clips[0].source_in, t.clips[0].duration), (10 + 120, 40));
        assert_eq!((t.clips[1].source_in, t.clips[1].duration), (10, 60));
        assert_eq!(t.clips[1].transform.opacity.keys[0].at, 20);
        // The linked clip was cut too, and the right halves form a new link group.
        let t2 = s.track(v2).unwrap();
        assert_eq!(t2.clips.len(), 2);
        assert_eq!(t2.clips[0].id, bid);
        assert_eq!(t.clips[1].link, t2.clips[1].link);
        assert_ne!(t.clips[1].link, link);
    }

    #[test]
    fn retime_keeps_clips_adjacent() {
        let (mut s, v1, _) = seq();
        apply(&mut s, &Edit::AddClip { track: v1, clip: clip(0, 31) }).unwrap();
        apply(&mut s, &Edit::AddClip { track: v1, clip: clip(31, 29) }).unwrap();
        let e = Edit::SetSequenceSettings { name: "x".into(), width: 1280, height: 720, rate: FrameRate::FPS_24 };
        apply(&mut s, &e).unwrap();
        let t = s.track(v1).unwrap();
        assert_eq!(t.clips[0].end(), t.clips[1].start);
        assert_eq!(s.duration(), 48);
    }

    #[test]
    fn tracks_add_and_remove() {
        let (mut s, v1, _) = seq();
        let mut a1 = Track::new(TrackKind::Audio, "A1");
        a1.locked = false;
        let a1id = a1.id;
        apply(&mut s, &Edit::AddTrack { track: a1 }).unwrap();
        apply(&mut s, &Edit::AddTrack { track: Track::new(TrackKind::Video, "V3") }).unwrap();
        assert_eq!(s.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["V3", "V2", "V1", "A1"]);
        // The last audio track may go; the last video track may not.
        apply(&mut s, &Edit::RemoveTrack { track: a1id }).unwrap();
        apply(&mut s, &Edit::RemoveTrack { track: v1 }).unwrap();
        assert_eq!(s.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["V2", "V1"], "default names renumber");
        let last_two: Vec<Id> = s.tracks.iter().map(|t| t.id).collect();
        apply(&mut s, &Edit::RemoveTrack { track: last_two[0] }).unwrap();
        assert_eq!(apply(&mut s, &Edit::RemoveTrack { track: last_two[1] }), Err(EditError::LastTrack));
    }

    #[test]
    fn insert_track_above_and_below() {
        let (mut s, _, _) = seq();
        // Custom names are kept; default names follow position.
        s.tracks[1].name = "Titles".into();
        apply(&mut s, &Edit::InsertTrack { track: Track::new(TrackKind::Video, "V9"), index: 1 }).unwrap();
        // Video tracks count from the top row (the last stored one) down.
        assert_eq!(s.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["V3", "V2", "Titles"]);
        // Audio can't go among the video tracks, nor video after audio.
        assert_eq!(apply(&mut s, &Edit::InsertTrack { track: Track::new(TrackKind::Audio, "A1"), index: 0 }), Err(EditError::OutOfRange));
        apply(&mut s, &Edit::InsertTrack { track: Track::new(TrackKind::Audio, "A1"), index: 3 }).unwrap();
        apply(&mut s, &Edit::InsertTrack { track: Track::new(TrackKind::Audio, "A1"), index: 3 }).unwrap();
        assert_eq!(apply(&mut s, &Edit::InsertTrack { track: Track::new(TrackKind::Video, "V1"), index: 5 }), Err(EditError::OutOfRange));
        assert_eq!(s.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["V3", "V2", "Titles", "A1", "A2"]);
    }

    #[test]
    fn transitions_center_on_cuts_and_stay_inside_free_edges() {
        use crate::model::{Shown, Transition};
        let mut t = Track::new(TrackKind::Video, "V1");
        let tr = |d| Some(Transition { kind: "wipe".into(), duration: d, params: vec![], pace: Default::default() });
        let (mut a, mut b) = (clip(10, 40), clip(50, 40));
        a.trans_in = tr(10);
        b.trans_in = tr(20);
        b.trans_out = tr(10);
        t.clips = vec![a.clone(), b.clone()];
        let at = |f| t.shown_at(f);
        assert!(at(9).is_none() && at(90).is_none());
        assert!(matches!(at(10), Some(Shown::Transition { from: None, to: Some(c), .. }) if c.id == a.id));
        assert!(matches!(at(30), Some(Shown::Clip(c)) if c.id == a.id));
        assert!(matches!(at(40), Some(Shown::Transition { from: Some(x), to: Some(y), t, .. }) if x.id == a.id && y.id == b.id && t < 0.1));
        assert!(matches!(at(59), Some(Shown::Transition { t, .. }) if t > 0.9));
        assert!(matches!(at(60), Some(Shown::Clip(c)) if c.id == b.id));
        assert!(matches!(at(85), Some(Shown::Transition { to: None, .. })));
        // Its pace changes how far it is, not when it plays.
        for p in crate::model::Pace::ALL {
            assert_eq!((p.at(0.0), p.at(1.0)), (0.0, 1.0));
            assert!((0..20).all(|i| p.at(i as f32 / 20.0) < p.at((i + 1) as f32 / 20.0)), "{p:?}");
        }
    }

    #[test]
    fn trims_stop_where_the_source_ends() {
        let mut c = clip(100, 50);
        c.source_in = 20;
        assert_eq!(c.trim_limits(Some(100)), (80, 180));
        c.speed = 200.0;
        assert_eq!(c.trim_limits(Some(140)), (90, 160));
        c.reverse = true;
        assert_eq!(c.trim_limits(Some(140)), (90, 160));
        c.freeze = true;
        assert_eq!(c.trim_limits(Some(140)), (0, Frame::MAX));
    }

    #[test]
    fn history_depth_is_capped() {
        let mut s = Sequence::with_default_tracks("S", crate::time::FrameRate::FPS_30);
        let v1 = s.tracks[0].id;
        let mut h = History::default();
        for i in 0..(History::MAX_STEPS + 50) {
            let name = format!("V{i}");
            h.apply(&mut s, &Edit::SetTrack { track: v1, name, locked: false, enabled: true, solo: false }).unwrap();
        }
        let mut n = 0;
        while h.undo(&mut s) {
            n += 1;
        }
        assert_eq!(n, History::MAX_STEPS);
        assert_eq!(s.tracks[0].name, "V49", "the oldest steps were dropped");
    }
}
