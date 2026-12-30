//! The sound edit written down: captions and texts from what is said in it, and lists of
//! its markers, for the Audio Edit page and the AI tools.

use crate::sound::{MarkKind, Said, SoundEdit, SoundMark};
use crate::subtitles::Cue;

/// What is heard, a line or two at a time, with when. `None` for the speaker if there is
/// only one.
fn lines(doc: &SoundEdit, most: usize, gap: f64) -> Vec<(Option<usize>, Cue)> {
    let mut out: Vec<(Option<usize>, Cue)> = Vec::new();
    let heard = doc.heard_words();
    for track in 0..doc.tracks.len() {
        let mut open = false;
        for w in heard.iter().filter(|w| w.track == track && !w.cut) {
            let list = &doc.words[w.list];
            let word = &list.words[w.word];
            if word.kind == Said::Pause || word.text.trim().is_empty() {
                continue;
            }
            let who = (doc.people.len() > 1).then(|| list.speaker(w.word));
            let goes_on = open && out.last().is_some_and(|(o, c)| {
                *o == who && w.start - c.to < gap && c.text.chars().count() + word.text.chars().count() < most && !(c.text.ends_with(['.', '?', '!']) && c.text.chars().count() * 3 > most)
            });
            if goes_on {
                let (_, c) = out.last_mut().expect("just looked");
                c.text.push(' ');
                c.text.push_str(word.text.trim());
                c.to = w.end;
            } else {
                out.push((who, Cue { from: w.start, to: w.end, text: word.text.trim().into() }));
                open = true;
            }
        }
    }
    out.sort_by(|a, b| a.1.from.total_cmp(&b.1.from));
    out
}

/// What is said, as captions: short enough to read, and on screen a moment longer than the
/// words are heard.
pub fn captions(doc: &SoundEdit) -> Vec<Cue> {
    let mut out: Vec<Cue> = lines(doc, 72, 0.7).into_iter().map(|l| l.1).collect();
    for i in 0..out.len() {
        let next = out.get(i + 1).map_or(f64::INFINITY, |n| n.from);
        let c = &mut out[i];
        c.to = (c.to + 0.35).max(c.from + 0.8).min(next.max(c.to));
    }
    out
}

/// What is said, to read: a paragraph for each speaker or thought, with when it starts.
pub fn transcript(doc: &SoundEdit) -> String {
    lines(doc, 600, 1.8)
        .into_iter()
        .map(|(who, c)| {
            let name = who.and_then(|w| doc.people.get(w)).map_or(String::new(), |n| format!("{n}  "));
            format!("{name}{}\n{}\n\n", clock(c.from, 0), c.text)
        })
        .collect::<String>()
        .trim_end()
        .to_string()
        + "\n"
}

/// 0:05, 1:02:03.500
fn clock(t: f64, digits: usize) -> String {
    let unit = 10f64.powi(digits as i32);
    let t = (t.max(0.0) * unit).round() / unit;
    let (h, m, s) = (t as u64 / 3600, t as u64 / 60 % 60, t % 60.0);
    let w = if digits > 0 { digits + 3 } else { 2 };
    if h > 0 { format!("{h}:{m:02}:{s:0w$.digits$}") } else { format!("{m}:{s:0w$.digits$}") }
}

fn long(t: f64, dot: char) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{dot}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn srt(cues: &[Cue]) -> String {
    cues.iter().enumerate().map(|(i, c)| format!("{}\n{} --> {}\n{}\n\n", i + 1, long(c.from, ','), long(c.to, ','), c.text)).collect()
}

pub fn vtt(cues: &[Cue]) -> String {
    let body: String = cues.iter().map(|c| format!("{} --> {}\n{}\n\n", long(c.from, '.'), long(c.to, '.'), c.text)).collect();
    format!("WEBVTT\n\n{body}")
}

/// Chapters, markers and regions as a list. Chapters are plain (`0:00 Intro`), as video
/// sites want them.
pub fn marks_text(marks: &[SoundMark]) -> String {
    marks
        .iter()
        .map(|m| {
            // Video sites want whole seconds; the rest is only written where there is any.
            let time = |t: f64| clock(t, if (t - t.round()).abs() < 0.0005 { 0 } else { 3 });
            match m.kind {
                MarkKind::Chapter => format!("{} {}\n", time(m.at), m.name),
                MarkKind::Region => format!("{} - {} {}\n", time(m.at), time(m.at + m.len), m.name),
                MarkKind::Marker => format!("{} [marker] {}\n", time(m.at), m.name),
            }
        })
        .collect()
}

/// `1:02:03.5`, `2:03`, `12.5`
fn seconds(s: &str) -> Option<f64> {
    let s = s.trim().trim_matches(['(', ')', '[', ']']).replace(',', ".");
    if s.is_empty() || s.split(':').count() > 3 || !s.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
        return None;
    }
    s.split(':').try_fold(0.0, |sum, p| p.parse::<f64>().ok().map(|v| sum * 60.0 + v))
}

/// Reads such a list, also one of chapters as video sites have them, or the labels of
/// other sound editors (start, end and name, with tabs between).
pub fn read_marks(text: &str) -> Result<Vec<SoundMark>, String> {
    let mut out = Vec::new();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty()) {
        let tabs: Vec<&str> = line.split('\t').collect();
        if let [a, b, rest @ ..] = &tabs[..]
            && let (Some(a), Some(b)) = (seconds(a), seconds(b))
        {
            let name = rest.join(" ").trim().to_string();
            let kind = if b > a { MarkKind::Region } else { MarkKind::Marker };
            out.push(SoundMark { kind, at: a, len: (b - a).max(0.0), name: if name.is_empty() { "Marker".into() } else { name } });
            continue;
        }
        let (first, mut rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let Some(at) = seconds(first) else { continue };
        rest = rest.trim();
        let mut len = 0.0;
        if let Some(r) = rest.strip_prefix(['-', '–']) {
            let r = r.trim();
            let (end, name) = r.split_once(char::is_whitespace).unwrap_or((r, ""));
            if let Some(e) = seconds(end).filter(|e| *e > at) {
                len = e - at;
                rest = name.trim();
            } else {
                rest = r;
            }
        }
        let (kind, name) = match rest.strip_prefix("[marker]") {
            Some(n) => (MarkKind::Marker, n.trim()),
            None if len > 0.0 => (MarkKind::Region, rest),
            None => (MarkKind::Chapter, rest),
        };
        out.push(SoundMark { kind, at, len, name: if name.is_empty() { ["Marker", "Chapter", "Region"][kind as usize].into() } else { name.into() } });
    }
    if out.is_empty() {
        return Err("No times found in it. Each line needs one, like 1:30 Name".into());
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{Kind, Sound, Word, Words};
    use crate::Id;
    use std::sync::Arc;

    fn said(text: &str, two: bool) -> SoundEdit {
        let mut d = SoundEdit::default();
        let media = Id::new();
        let i = d.add_track("Voice", Kind::Voice);
        d.tracks[i].sounds.push(Sound::new("Talk", media, 2.0, 60.0));
        let mut t = 0.0;
        let words: Vec<Word> = text
            .split(' ')
            .map(|w| {
                let kind = if w == "…" { Said::Pause } else { Said::Word };
                let len = if kind == Said::Pause { 2.0 } else { 0.4 };
                t += len;
                Word { text: w.into(), start: t - len, end: t, kind }
            })
            .collect();
        d.people = vec!["Anna".into(), "Ben".into()][..1 + two as usize].to_vec();
        d.words.push(Words { media, who: if two { vec![(0, 0), (4, 1)] } else { vec![(0, 0)] }, words: Arc::new(words) });
        d
    }

    #[test]
    fn captions_are_short_in_time_and_never_overlap() {
        let d = said("This is the first sentence we say today. … And here comes another one that goes on for rather a long time without ever stopping for a breath at all", false);
        let c = captions(&d);
        assert_eq!(c[0].text, "This is the first sentence we say today.");
        assert!((c[0].from - 2.0).abs() < 1e-6, "in the time of the edit");
        assert!(c.len() >= 3 && c.iter().all(|c| c.text.chars().count() <= 80 && c.to > c.from), "{c:?}");
        assert!(c.windows(2).all(|w| w[0].to <= w[1].from + 1e-9));
        let back = crate::subtitles::parse(&srt(&c)).unwrap();
        assert!(back.iter().zip(&c).all(|(a, b)| a.text == b.text && (a.from - b.from).abs() < 0.002));
        assert_eq!(crate::subtitles::parse(&vtt(&c)).unwrap().len(), c.len());
    }

    #[test]
    fn a_text_names_who_speaks() {
        let t = transcript(&said("Hello Ben how are you? I am fine", true));
        assert!(t.contains("Anna  0:02\nHello Ben how are\n") && t.contains("Ben  0:04\nyou? I am fine\n"), "{t}");
        assert!(!transcript(&said("Hello there", false)).contains("Anna"));
    }

    #[test]
    fn a_list_of_markers_comes_back_as_it_was() {
        let m = |kind, at, len, name: &str| SoundMark { kind, at, len, name: name.into() };
        let all = vec![m(MarkKind::Chapter, 0.0, 0.0, "Intro"), m(MarkKind::Marker, 12.345, 0.0, "Fix this"), m(MarkKind::Region, 70.0, 5.5, "Best part"), m(MarkKind::Chapter, 3723.0, 0.0, "The End")];
        let t = marks_text(&all);
        assert!(t.starts_with("0:00 Intro\n") && t.contains("1:02:03 The End"), "{t}");
        assert_eq!(read_marks(&t).unwrap().iter().zip(&all).filter(|(a, b)| a.kind == b.kind && a.name == b.name && (a.at - b.at).abs() < 0.001 && (a.len - b.len).abs() < 0.001).count(), 4);
        let labels = read_marks("1.5\t1.5\tHere\n3.0\t4.0\tThere\n").unwrap();
        assert_eq!((labels[0].kind, labels[1].kind, labels[1].len), (MarkKind::Marker, MarkKind::Region, 1.0));
        assert!(read_marks("nothing here").is_err());
    }
}
