//! Deleting media: what uses an item, and taking it out of everything that does.
//!
//! Deleted items wait in [`Project::deleted_media`], so undoing the removal of a clip also
//! brings back the media it plays. They are never saved with the project.

use std::collections::HashSet;

use crate::backdrop::Background;
use crate::edit::Edit;
use crate::model::{Clip, ClipSource, Id, Project, Sequence};

/// How much of a project uses some media.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaUse {
    /// Timeline clips that play it (a video's linked sound is a clip of its own).
    pub clips: usize,
    /// Sounds in Audio Edit.
    pub sounds: usize,
    /// Fills, backgrounds and light maps made of it.
    pub pictures: usize,
}

impl MediaUse {
    pub fn any(self) -> bool {
        self != MediaUse::default()
    }

    /// "2 clips and 1 sound in Audio Edit" ("" when nothing uses it).
    pub fn text(self) -> String {
        let count = |n: usize, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
        let parts: Vec<String> = [
            count(self.clips, "clip", "clips"),
            count(self.sounds, "sound in Audio Edit", "sounds in Audio Edit"),
            count(self.pictures, "fill or background", "fills or backgrounds"),
        ]
        .into_iter()
        .flatten()
        .collect();
        match parts.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [first @ .., last] => format!("{} and {last}", first.join(", ")),
        }
    }
}

/// The media named by an Advance Lighting effect's text (see [`crate::LightMap`]).
fn map_of(text: &str) -> Option<Id> {
    uuid::Uuid::parse_str(text.split_whitespace().next()?).ok().map(Id)
}

/// The media a clip plays, and those it only shows in a fill or uses as a light map.
fn clip_media(c: &Clip) -> (Option<Id>, impl Iterator<Item = Id> + '_) {
    let (plays, fill) = match &c.source {
        ClipSource::Media(m) => (Some(*m), None),
        ClipSource::Shape { style, .. } => (None, style.fill_media),
        ClipSource::Title { style, .. } => (None, style.background_media),
        _ => (None, None),
    };
    (plays, fill.into_iter().chain(c.effects.iter().filter_map(|e| map_of(&e.text))))
}

fn clips(s: &Sequence) -> impl Iterator<Item = &Clip> {
    s.tracks.iter().flat_map(|t| &t.clips)
}

impl Sequence {
    /// Takes media out of the sequence as one edit: clips that play it go (on locked tracks
    /// too), and fills, backgrounds and light maps made of it are cleared. `None` if it
    /// isn't used here.
    pub fn without_media(&self, media: &[Id]) -> Option<Edit> {
        let gone = |id: Id| media.contains(&id);
        let mut edits = Vec::new();
        if clips(self).any(|c| {
            let (plays, mut shows) = clip_media(c);
            plays.is_some_and(gone) || shows.any(gone)
        }) {
            let mut tracks = self.tracks.clone();
            for t in &mut tracks {
                t.clips.retain(|c| !clip_media(c).0.is_some_and(gone));
                for c in &mut t.clips {
                    match &mut c.source {
                        ClipSource::Shape { style, .. } => style.fill_media = style.fill_media.filter(|m| !gone(*m)),
                        ClipSource::Title { style, .. } => style.background_media = style.background_media.filter(|m| !gone(*m)),
                        _ => {}
                    }
                    c.effects.iter_mut().filter(|e| map_of(&e.text).is_some_and(gone)).for_each(|e| e.text.clear());
                }
            }
            edits.push(Edit::SetTracks(tracks));
        }
        if matches!(self.drawing.background, Background::Picture(m) if gone(m)) {
            edits.push(Edit::SetDrawing(crate::Drawing { background: Background::default(), ..self.drawing.clone() }));
        }
        (!edits.is_empty()).then_some(Edit::Batch(edits))
    }
}

impl Project {
    /// What uses any of `media`, in every sequence and Audio Edit.
    pub fn media_use(&self, media: &[Id]) -> MediaUse {
        let gone = |id: Id| media.contains(&id);
        let mut u = MediaUse::default();
        for s in &self.sequences {
            for c in clips(s) {
                let (plays, shows) = clip_media(c);
                u.clips += usize::from(plays.is_some_and(gone));
                u.pictures += shows.filter(|m| gone(*m)).count();
            }
            u.pictures += usize::from(matches!(s.drawing.background, Background::Picture(m) if gone(m)));
        }
        u.sounds = self.sound.tracks.iter().flat_map(|t| &t.sounds).filter(|s| gone(s.media) || s.takes.iter().any(|t| gone(t.media))).count();
        u
    }

    /// The media in a folder and the folders inside it.
    pub fn media_within(&self, folder: &str) -> Vec<Id> {
        self.media.iter().filter(|m| crate::folders::is_within(&m.bin, folder)).map(|m| m.id).collect()
    }

    /// Takes items out of the media pool; returns how many. Take them out of what uses them
    /// first ([`Sequence::without_media`], [`crate::SoundEdit::drop_media`]).
    pub fn delete_media(&mut self, media: &[Id]) -> usize {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.media).into_iter().partition(|m| media.contains(&m.id));
        self.media = kept;
        let n = gone.len();
        self.deleted_media.extend(gone);
        n
    }

    /// Puts deleted media back (with its folder) if something uses it again. Call after
    /// every undo and redo.
    pub fn restore_used_media(&mut self) {
        if self.deleted_media.is_empty() {
            return;
        }
        let mut used = HashSet::new();
        for s in &self.sequences {
            for c in clips(s) {
                let (plays, shows) = clip_media(c);
                used.extend(plays.into_iter().chain(shows));
            }
            if let Background::Picture(m) = s.drawing.background {
                used.insert(m);
            }
        }
        for s in self.sound.tracks.iter().flat_map(|t| &t.sounds) {
            used.insert(s.media);
            used.extend(s.takes.iter().map(|t| t.media));
        }
        let (back, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deleted_media).into_iter().partition(|m| used.contains(&m.id));
        self.deleted_media = gone;
        if !back.is_empty() {
            self.media.extend(back);
            self.repair_folders();
        }
    }
}

impl crate::SoundEdit {
    /// Takes media out of the sound edit: takes of it are forgotten, and sounds with
    /// nothing else to play go (locked ones too). Returns how many sounds changed.
    pub fn drop_media(&mut self, media: &[Id]) -> usize {
        let gone = |id: Id| media.contains(&id);
        let mut n = 0;
        for t in &mut self.tracks {
            t.sounds.retain_mut(|s| {
                if !gone(s.media) && !s.takes.iter().any(|k| gone(k.media)) {
                    return true;
                }
                n += 1;
                if s.takes.iter().all(|k| gone(k.media)) {
                    return false;
                }
                while let Some(k) = s.takes.iter().position(|k| gone(k.media)) {
                    s.remove_take(k);
                }
                if gone(s.media) {
                    (s.media, s.offset) = (s.takes[0].media, s.takes[0].offset);
                }
                true
            });
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MediaItem, MediaKind, TitleStyle, TrackKind};
    use crate::{FrameRate, History, ShapeKind, ShapeStyle};

    fn item(p: &mut Project, name: &str, kind: MediaKind, folder: &str) -> Id {
        p.media.push(MediaItem::new(name, name, kind, folder));
        p.media.last().unwrap().id
    }

    #[test]
    fn deleted_media_leaves_the_edit_and_undo_brings_it_back() {
        let mut p = Project::new("T");
        p.add_folder("", "A").unwrap();
        let (a, b) = (item(&mut p, "a.mp4", MediaKind::Video, "A"), item(&mut p, "b.mp4", MediaKind::Video, ""));
        let mut shape = Clip::new("s", ClipSource::Shape { kind: ShapeKind::Star, style: ShapeStyle { fill_media: Some(a), ..ShapeStyle::new(ShapeKind::Star, 9.0, 9.0) } }, 200, 50);
        shape.effects.push(crate::Effect { id: Id::new(), kind: "x".into(), enabled: true, params: vec![], text: format!("{} 1 0", a.0) });
        let title = Clip::new("t", ClipSource::Title { text: "t".into(), style: TitleStyle { background_media: Some(a), ..Default::default() } }, 300, 50);
        let t = p.sequences[0].tracks.iter_mut().find(|t| t.kind == TrackKind::Video).unwrap();
        t.clips = vec![Clip::new("a", ClipSource::Media(a), 0, 50), Clip::new("b", ClipSource::Media(b), 50, 50), shape, title];
        t.locked = true;

        let u = p.media_use(&[a]);
        assert_eq!(u, MediaUse { clips: 1, sounds: 0, pictures: 3 });
        assert_eq!(u.text(), "1 clip and 3 fills or backgrounds");
        let before = p.sequences[0].clone();
        let mut h = History::default();
        let e = p.sequences[0].without_media(&[a]).unwrap();
        h.apply(&mut p.sequences[0], &e).unwrap();
        assert!(!p.media_use(&[a]).any());
        assert!(p.sequences[0].without_media(&[a]).is_none());
        assert_eq!(p.media_use(&[b]).clips, 1, "the others stay");

        // The folder went with it; both are back once the clip is.
        assert_eq!(p.delete_folder("A"), Ok(1));
        p.restore_used_media();
        assert!(p.media(a).is_none() && p.bins.is_empty());
        assert!(!p.to_ron().unwrap().contains("a.mp4"), "deleted media isn't saved");
        assert!(h.undo(&mut p.sequences[0]));
        p.restore_used_media();
        assert_eq!(p.sequences[0], before);
        assert!(p.media(a).is_some() && p.has_folder("A") && p.deleted_media.is_empty());
    }

    #[test]
    fn sounds_keep_their_other_takes_and_backgrounds_clear() {
        let mut p = Project::new("T");
        let (a, b) = (item(&mut p, "a.wav", MediaKind::Audio, ""), item(&mut p, "b.wav", MediaKind::Audio, ""));
        let mut two = crate::sound::Sound::new("two", a, 0.0, 1.0);
        two.takes = [a, b].map(|media| crate::sound::Take { name: String::new(), media, offset: 0.5 }).to_vec();
        two.use_take(0);
        let id = two.id;
        p.sound.tracks.push(crate::sound::SoundTrack { sounds: vec![two, crate::sound::Sound::new("one", a, 2.0, 1.0)], ..Default::default() });
        let mut s = Sequence::animation("A", FrameRate::FPS_24, 8, 8);
        s.drawing.background = Background::Picture(a);
        p.sequences.push(s);

        assert_eq!(p.media_use(&[a]), MediaUse { clips: 0, sounds: 2, pictures: 1 });
        assert_eq!(p.sound.drop_media(&[a]), 2);
        assert_eq!(p.sound.tracks[0].sounds.len(), 1);
        let s = p.sound.sound(id).unwrap();
        assert_eq!((s.media, s.offset, s.takes.len()), (b, 0.5, 1));
        let e = p.sequences[1].without_media(&[a]).unwrap();
        crate::edit::apply(&mut p.sequences[1], &e).unwrap();
        assert!(p.sequences[1].drawing.background.is_default() && !p.media_use(&[a]).any());
    }
}
