//! Subtitles: `.srt` and `.vtt` files to title clips on a track of their own, and back.

use crate::edit::Edit;
use crate::model::{Clip, ClipSource, Id, Sequence, TitleAnim, TitleStyle, Track, TrackKind};
use crate::time::Frame;

/// Name of the track subtitles are put on.
pub const TRACK: &str = "Subtitles";

/// One subtitle, times in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub from: f64,
    pub to: f64,
    pub text: String,
}

/// "00:01:02,500", "01:02.5" to seconds.
fn stamp(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    s.split(':').try_fold(0.0, |sum, part| part.trim().parse::<f64>().ok().map(|v| sum * 60.0 + v))
}

/// Text without `<i>`, `{\an8}` and similar tags.
fn plain(s: &str) -> String {
    let (mut out, mut until) = (String::new(), None);
    for c in s.chars() {
        match (until, c) {
            (Some(end), c) if c == end => until = None,
            (Some(_), _) => {}
            (None, '<') => until = Some('>'),
            (None, '{') => until = Some('}'),
            (None, c) => out.push(c),
        }
    }
    out.trim().to_string()
}

/// Reads an `.srt` or `.vtt` file's text.
pub fn parse(text: &str) -> Result<Vec<Cue>, String> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let Some((a, b)) = line.split_once("-->") else { continue };
        // WebVTT puts settings after the end time.
        let (Some(from), Some(to)) = (stamp(a), b.split_whitespace().next().and_then(stamp)) else { continue };
        let mut body = Vec::new();
        while let Some(l) = lines.next_if(|l| !l.trim().is_empty()) {
            body.push(plain(l));
        }
        body.retain(|l| !l.is_empty());
        if to > from && !body.is_empty() {
            cues.push(Cue { from, to, text: body.join("\n") });
        }
    }
    if cues.is_empty() { Err("no subtitles found in that file".into()) } else { Ok(cues) }
}

/// Splits lines too long for the frame, near their middle.
fn wrap(text: &str, max: usize) -> String {
    let mut out = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let total = line.chars().count();
        let width = total.div_ceil(total.div_ceil(max.max(1)).max(1));
        let mut cur = String::new();
        for w in words {
            let len = cur.chars().count();
            if len > 0 && (len + 1 + w.chars().count() > max || len >= width) {
                out.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
        out.push(cur);
    }
    out.join("\n")
}

/// How subtitles look unless told otherwise: white with a dark outline, no animation.
pub fn style() -> TitleStyle {
    TitleStyle { size: 54.0, outline: 3.0, anim_in: TitleAnim::None, anim_out: TitleAnim::None, ..Default::default() }
}

/// Puts subtitles, starting at frame `at`, on a new top track. Returns the edit, the
/// track's id and how many clips it has.
pub fn import(seq: &Sequence, cues: &[Cue], at: Frame, style: &TitleStyle) -> (Edit, Id, usize) {
    let mut track = Track::new(TrackKind::Video, TRACK);
    // Characters that fit: about half the size wide each, on 85% of the frame.
    let px = seq.height as f32 / 1080.0 * style.size * 0.52;
    let max = ((seq.width as f32 * 0.85 / px.max(1.0)) as usize).clamp(8, 48);
    let mut cues = cues.to_vec();
    cues.sort_by(|a, b| a.from.total_cmp(&b.from));
    let mut free = 0;
    for c in &cues {
        let start = (at + seq.rate.seconds_to_frames(c.from)).max(free);
        let end = at + seq.rate.seconds_to_frames(c.to);
        if end <= start {
            continue;
        }
        let name = c.text.lines().next().unwrap_or_default().to_string();
        let mut clip = Clip::new(name, ClipSource::Title { text: wrap(&c.text, max), style: style.clone() }, start, end - start);
        clip.transform.pos_y = (seq.height as f32 * 0.38).round().into();
        track.clips.push(clip);
        free = end;
    }
    let (id, n) = (track.id, track.clips.len());
    (Edit::AddTrack { track }, id, n)
}

/// The titles of a track (or of the Subtitles track, or every title) as `.srt` text.
pub fn to_srt(seq: &Sequence, track: Option<Id>) -> Result<String, String> {
    let track = track.or_else(|| seq.tracks.iter().find(|t| t.name == TRACK).map(|t| t.id));
    let mut titles: Vec<(&Clip, &str)> = seq
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Video && track.is_none_or(|id| t.id == id))
        .flat_map(|t| &t.clips)
        .filter(|c| !c.disabled)
        .filter_map(|c| match &c.source {
            ClipSource::Title { text, .. } if !text.trim().is_empty() => Some((c, text.trim())),
            _ => None,
        })
        .collect();
    if titles.is_empty() {
        return Err("there are no titles to save as subtitles".into());
    }
    titles.sort_by_key(|(c, _)| c.start);
    let show = |f: Frame| {
        let ms = (seq.rate.frames_to_seconds(f) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    Ok(titles.iter().enumerate().map(|(i, (c, t))| format!("{}\n{} --> {}\n{t}\n\n", i + 1, show(c.start), show(c.end()))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::FrameRate;

    const SRT: &str = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i> there\r\n\r\n2\r\n00:00:02,400 --> 00:00:05,000\r\nThis one is a good deal longer than would ever fit on a single line\r\nSecond\r\n";

    #[test]
    fn srt_round_trips_through_titles() {
        let cues = parse(SRT).unwrap();
        assert_eq!(cues[0], Cue { from: 1.0, to: 2.5, text: "Hello there".into() });
        let mut s = Sequence::with_video_tracks("S", FrameRate::FPS_30);
        let (e, id, n) = import(&s, &cues, 0, &style());
        crate::edit::apply(&mut s, &e).unwrap();
        assert_eq!(n, 2);
        let t = s.track(id).unwrap();
        assert_eq!((t.name.as_str(), s.tracks.iter().rposition(|t| t.kind == TrackKind::Video)), (TRACK, Some(3)), "on top");
        assert_eq!((t.clips[0].start, t.clips[0].end()), (30, 75));
        assert_eq!(t.clips[1].start, 75, "overlapping subtitles start when the last one ends");
        let ClipSource::Title { text, .. } = &t.clips[1].source else { panic!() };
        assert!(text.lines().count() == 3 && text.lines().all(|l| l.chars().count() <= 48), "{text}");
        let back = parse(&to_srt(&s, None).unwrap()).unwrap();
        assert_eq!((back.len(), back[0].from, back[0].to, back[0].text.as_str()), (2, 1.0, 2.5, "Hello there"));
    }

    #[test]
    fn vtt_and_bad_files() {
        let v = parse("WEBVTT\n\n00:01.000 --> 00:02.000 align:start\n- Hi\n").unwrap();
        assert_eq!((v[0].from, v[0].to), (1.0, 2.0));
        assert!(parse("nothing here").is_err());
        assert!(to_srt(&Sequence::with_video_tracks("S", FrameRate::FPS_30), None).is_err());
    }
}
