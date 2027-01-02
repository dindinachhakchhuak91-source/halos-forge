//! Works the Audio Edit page the way a user does, over real sound files.

use std::path::PathBuf;
use std::sync::OnceLock;

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use halos_core::sound::*;
use halos_core::{Clip, ClipSource, MediaItem, MediaKind, Project, Track, TrackKind};

use super::audio::*;
use super::audio_act::{self as act, Lib, PICKED};
use super::audio_desk::{self as desk, Ask, Took, wait};
use super::audio_panels::{self as panels, Panel};
use super::audio_windows::Window;
use crate::app::Editor;
use crate::keymap::Action;
use crate::theme;

const SIZE: egui::Vec2 = vec2(1400.0, 800.0);

/// Where these tests keep sounds, and what the app makes meanwhile.
fn dir() -> PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = halos_scratch::dir().join(format!("halos-page-tests-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        // Safety: before any other thread of these tests reads it.
        unsafe { std::env::set_var("HALOS_SOUNDS", d.join("made")) };
        d
    })
    .clone()
}

/// A file of so many seconds: a buzzing voice that talks 0.8 s and waits 0.5 s, or a chord.
fn file(name: &str, secs: f64, talks: bool) -> PathBuf {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let path = dir().join(format!("{name}.wav"));
    if !path.exists() {
        let x: Vec<[f32; 2]> = (0..(secs * 48000.0) as usize)
            .map(|i| {
                let t = i as f64 / 48000.0;
                let v = if talks {
                    if t % 1.3 < 0.8 { (1..20).map(|h| (t * 140.0 * h as f64 * std::f64::consts::TAU).sin() / h as f64).sum::<f64>() * 0.2 } else { 0.0 }
                } else {
                    [220.0, 277.2, 329.6].iter().map(|f| (t * f * std::f64::consts::TAU).sin()).sum::<f64>() * 0.1
                };
                [v as f32; 2]
            })
            .collect();
        halos_audio::wav::save(&path, &x, halos_audio::wav::Bits::I24).unwrap();
    }
    path
}

/// The page with someone to use it.
struct Bench {
    ctx: egui::Context,
    ed: Editor,
    time: f64,
    mods: Modifiers,
}

impl Bench {
    fn empty() -> Bench {
        dir();
        let ctx = egui::Context::default();
        theme::install_fonts(&ctx);
        let mut b = Bench { ctx, ed: Editor::new(Project::new("Test")), time: 0.0, mods: Modifiers::NONE };
        b.frame(vec![]);
        b
    }

    /// Two voices and music: "Talk" 2 to 12 s, "Guest" 14 to 22 s, "Song" 0 to 30 s.
    fn new() -> Bench {
        let mut b = Bench::empty();
        for (track, kind, name, at, secs) in [("Voice", Kind::Voice, "Talk", 2.0, 10.0), ("Voice", Kind::Voice, "Guest", 14.0, 8.0), ("Music", Kind::Music, "Song", 0.0, 30.0)] {
            let path = file(name, secs, kind == Kind::Voice);
            desk::with(&mut b.ed, |p| {
                let m = p.add_media(&path, name);
                let i = p.doc.add_track(track, kind);
                p.doc.tracks[i].sounds.push(Sound::new(name, m, at, secs));
            });
        }
        b.ed.audio_page.snap = false;
        b.rest();
        b
    }

    fn doc(&self) -> &SoundEdit {
        &self.ed.project.sound
    }

    fn page(&mut self) -> &mut Page {
        &mut self.ed.audio_page
    }

    fn sound(&self, name: &str) -> &Sound {
        self.doc().tracks.iter().flat_map(|t| &t.sounds).find(|s| s.name == name).unwrap_or_else(|| panic!("no {name}"))
    }

    fn frame(&mut self, mut events: Vec<Event>) {
        self.time += 0.05;
        events.insert(0, Event::ModifiersChanged(self.mods));
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(self.time), events, ..Default::default() };
        let ed = &mut self.ed;
        self.ctx.run_ui(input, |ui| show(ui, ed)).textures_delta.clear();
    }

    /// Until the files are read and everything is worked out.
    fn rest(&mut self) {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        for m in self.doc().media() {
            let since = std::time::Instant::now();
            while desk::with(&mut self.ed, |p| matches!(p.pcm(m), Err(Ok(_)))) {
                assert!(since.elapsed().as_secs() < 30, "a file is never read");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
        wait(&mut self.ed, &self.ctx.clone());
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn button(&self, pos: Pos2, button: PointerButton, pressed: bool) -> Event {
        Event::PointerButton { pos, button, pressed, modifiers: self.mods }
    }

    fn click_with(&mut self, at: Pos2, button: PointerButton) {
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![self.button(at, button, true)]);
        self.frame(vec![self.button(at, button, false)]);
        // Long enough that the next one isn't a double click.
        self.time += 0.6;
        self.frame(vec![]);
    }

    fn click(&mut self, at: Pos2) {
        self.click_with(at, PointerButton::Primary);
    }

    fn drag(&mut self, a: Pos2, b: Pos2) {
        self.frame(vec![Event::PointerMoved(a)]);
        self.frame(vec![self.button(a, PointerButton::Primary, true)]);
        for k in [0.2, 0.5, 0.8, 1.0, 1.0] {
            self.frame(vec![Event::PointerMoved(a.lerp(b, k))]);
        }
        self.frame(vec![self.button(b, PointerButton::Primary, false)]);
        self.time += 0.6;
        self.frame(vec![]);
    }

    /// On a track at a second, `down` points under its top.
    fn at(&mut self, track: usize, t: f64, down: f32) -> Pos2 {
        let p = self.page();
        pos2(p.scale.unwrap().x(t), p.rows.0 + track as f32 * p.rows.1 + down)
    }

    fn undo(&mut self) {
        run(&mut self.ed, Action::Undo);
        self.frame(vec![]);
    }

    fn act(&mut self, a: Action) {
        run(&mut self.ed, a);
        self.rest();
    }

    /// Does a thing on the page and waits for it.
    fn with<R>(&mut self, f: impl FnOnce(&mut Page) -> R) -> R {
        let r = desk::with(&mut self.ed, f);
        self.rest();
        r
    }

    fn ask(&mut self, a: Ask, files: &[PathBuf]) {
        PICKED.with(|p| *p.borrow_mut() = files.to_vec());
        self.ed.audio_page.asks.push(a);
        self.rest();
    }
}

fn near(a: f64, b: f64, by: f64) {
    assert!((a - b).abs() < by, "{a} is not {b}");
}

/// The keys and menus here must never change the video edit behind the page.
#[test]
fn keys_leave_the_video_edit_alone() {
    let mut b = Bench::new();
    let before = format!("{:?}", b.ed.seq());
    for a in [Action::SelectAll, Action::CopyClips, Action::PasteClips, Action::CutAtPlayhead, Action::Delete, Action::RippleDelete, Action::Undo, Action::Redo, Action::PlayPause, Action::AddAdjustment, Action::ZoomIn, Action::DuplicateClips, Action::RazorTool] {
        assert!(run(&mut b.ed, a));
        b.frame(vec![]);
    }
    assert_eq!(before, format!("{:?}", b.ed.seq()));
    assert!(!b.ed.playing && b.ed.selection.is_empty());
    assert_eq!(b.page().tool, Tool::Cut);
    assert!(!run(&mut b.ed, Action::SaveProject), "the project's own actions still work");
}

#[test]
fn the_ruler_and_the_tracks_answer_the_mouse() {
    let mut b = Bench::new();
    b.ed.dirty = false;
    let ruler = |b: &mut Bench, t: f64| pos2(b.at(0, t, 0.0).x, BARS_H + 20.0);
    let (from, to) = (ruler(&mut b, 5.0), ruler(&mut b, 17.0));
    b.drag(from, to);
    near(b.page().playhead, 17.0, 0.1);
    let at = b.at(0, 6.0, 50.0);
    b.click(at);
    let talk = b.sound("Talk").id;
    assert_eq!((b.page().track, b.page().sounds.clone()), (0, vec![talk]));
    // More of them with Ctrl, one less with it again.
    b.mods = Modifiers::COMMAND;
    let at = b.at(1, 16.0, 50.0);
    b.click(at);
    assert_eq!(b.page().sounds.len(), 2);
    b.click(at);
    assert_eq!(b.page().sounds, [talk]);
    b.mods = Modifiers::NONE;
    // Beside a sound: nothing is picked, and the playhead goes there.
    let at = b.at(1, 5.0, 50.0);
    b.click(at);
    assert!(b.page().sounds.is_empty());
    near(b.page().playhead, 5.0, 0.1);
    let header = pos2(30.0, b.at(2, 0.0, 20.0).y);
    b.click(header);
    assert_eq!(b.page().track, 2);
    // A box around two of them.
    let (a, z) = (b.at(0, 1.0, 4.0), b.at(1, 15.0, 60.0));
    b.drag(a, z);
    assert_eq!(b.page().sounds.len(), 2);
    assert!(!b.ed.dirty, "looking around changes nothing");
}

#[test]
fn sounds_are_moved_trimmed_faded_and_stretched_by_hand() {
    let mut b = Bench::new();
    let was = b.doc().clone();
    // Later, and onto the other track.
    let (a, z) = (b.at(0, 6.0, 50.0), b.at(0, 9.0, 50.0));
    b.drag(a, z);
    near(b.sound("Talk").start, 5.0, 0.05);
    b.undo();
    assert_eq!(b.doc(), &was, "one drag is one step");
    let (a, z) = (b.at(0, 6.0, 50.0), b.at(2, 25.0, 50.0));
    b.drag(a, z);
    assert_eq!(b.doc().find(b.sound("Talk").id).unwrap().0, 2);
    near(b.sound("Talk").start, 21.0, 0.05);
    b.undo();
    // Past the right edge it goes along at a calm pace, and it all shows again after.
    let (a, z) = (b.at(0, 6.0, 50.0), pos2(1200.0, 200.0));
    b.drag(a, z);
    let start = b.sound("Talk").start;
    let room = (b.page().zoom, b.page().room);
    assert!(room.0 == 1.0 && room.1 > start + 10.0, "{room:?}");
    assert!((25.0..45.0).contains(&start), "{start}");
    b.undo();
    b.frame(vec![]);
    // Copies with Alt; the first one stays.
    b.mods = Modifiers::ALT;
    let (a, z) = (b.at(1, 16.0, 50.0), b.at(1, 26.0, 50.0));
    b.drag(a, z);
    b.mods = Modifiers::NONE;
    assert_eq!(b.doc().tracks[1].sounds.len(), 2);
    near(b.doc().tracks[1].sounds[1].start, 24.0, 0.05);
    near(b.doc().tracks[1].sounds[0].start, 14.0, 1e-9);
    b.undo();
    // Its end, then its start; and back out no further than its file goes.
    let (a, z) = (b.at(0, 11.95, 50.0), b.at(0, 9.0, 50.0));
    b.drag(a, z);
    near(b.sound("Talk").end(), 9.0, 0.1);
    let (a, z) = (b.at(0, 2.05, 50.0), b.at(0, 4.0, 50.0));
    b.drag(a, z);
    near(b.sound("Talk").start, 4.0, 0.1);
    near(b.sound("Talk").offset, 2.0, 0.1);
    let (a, z) = (b.at(0, 8.95, 50.0), b.at(0, 20.0, 50.0));
    b.drag(a, z);
    near(b.sound("Talk").end(), 12.0, 0.01);
    (0..3).for_each(|_| b.undo());
    assert_eq!(b.doc(), &was);
    // A fade from its corner, once it is picked.
    let at = b.at(0, 6.0, 50.0);
    b.click(at);
    let (a, z) = (b.at(0, 2.0, 18.0), b.at(0, 4.0, 18.0));
    b.drag(a, z);
    near(b.sound("Talk").fade_in as f64, 2.0, 0.15);
    // Longer with the Stretch tool: slower, all of it still there.
    b.page().tool = Tool::Stretch;
    let (a, z) = (b.at(1, 21.9, 50.0), b.at(1, 29.9, 50.0));
    b.drag(a, z);
    let s = b.sound("Guest");
    near(s.len, 16.0, 0.2);
    near(s.speed as f64, 50.0, 0.7);
    near(s.len * s.rate(), 8.0, 0.01);
}

#[test]
fn the_tray_cuts_silences_and_writes_lines() {
    let mut b = Bench::new();
    b.page().tool = Tool::Cut;
    let at = b.at(0, 7.0, 50.0);
    b.click(at);
    let l = &b.doc().tracks[0].sounds;
    assert_eq!(l.len(), 2);
    near(l[1].start, 7.0, 0.05);
    near(l[1].offset, 5.0, 0.05);
    b.undo();
    b.page().tool = Tool::Erase;
    let (a, z) = (b.at(0, 5.0, 50.0), b.at(0, 8.0, 50.0));
    b.drag(a, z);
    let l = &b.doc().tracks[0].sounds;
    assert_eq!((l.len(), b.doc().tracks[1].sounds.len()), (2, 1));
    near(l[0].end(), 5.0, 0.1);
    near(l[1].start, 8.0, 0.1);
    b.undo();
    assert_eq!(b.doc().tracks[0].sounds.len(), 1);
    // A line: two points, one dragged, one taken away.
    b.page().tool = Tool::Volume;
    for t in [4.0, 10.0] {
        let at = b.at(0, t, 60.0);
        b.click(at);
    }
    let line = |b: &Bench| b.doc().tracks[0].line(LineOf::Volume).map(<[_]>::to_vec).unwrap_or_default();
    let was = line(&b);
    assert_eq!(was.len(), 2);
    let (a, z) = (b.at(0, 10.0, 60.0), b.at(0, 11.0, 90.0));
    b.drag(a, z);
    let now = line(&b);
    near(now[1].0, 11.0, 0.1);
    assert!(now[1].1 < was[1].1 - 1.0 && now[0] == was[0], "{was:?} {now:?}");
    let p = b.at(0, 11.0, 90.0);
    b.click_with(p, PointerButton::Secondary);
    assert_eq!(line(&b).len(), 1);
}

#[test]
fn a_picked_part_is_cut_copied_and_kept() {
    let mut b = Bench::new();
    let was = b.doc().clone();
    b.page().tool = Tool::Range;
    let (a, z) = (b.at(0, 4.0, 50.0), b.at(1, 16.0, 50.0));
    b.drag(a, z);
    let (from, to) = b.page().range.unwrap();
    near(from, 4.0, 0.1);
    near(to, 16.0, 0.1);
    assert_eq!(b.page().span, [0, 1]);
    b.with(|p| p.range = Some((4.0, 16.0)));
    b.with(|p| p.part("Silence"));
    near(b.sound("Talk").end(), 4.0, 1e-6);
    near(b.sound("Guest").start, 16.0, 1e-6);
    near(b.sound("Song").len, 30.0, 1e-6);
    b.undo();
    // Out of every track: what is after it closes up.
    b.with(|p| (p.range, p.span) = (Some((4.0, 16.0)), Vec::new()));
    b.with(|p| p.part("Cut"));
    near(b.doc().length(), 18.0, 1e-6);
    near(b.sound("Guest").start, 4.0, 1e-6);
    // And in again at the end.
    b.with(|p| p.playhead = 18.0);
    b.act(Action::PasteClips);
    near(b.doc().length(), 30.0, 1e-6);
    b.undo();
    b.undo();
    assert_eq!(b.doc(), &was);
    b.with(|p| (p.range, p.span) = (Some((4.0, 16.0)), Vec::new()));
    b.with(|p| p.part("Keep Only"));
    near(b.doc().length(), 12.0, 1e-6);
    near(b.sound("Talk").offset, 2.0, 1e-6);
}

#[test]
fn copies_go_where_the_playhead_is() {
    let mut b = Bench::new();
    let talk = b.sound("Talk").id;
    b.with(|p| p.pick(0, Some(talk)));
    b.act(Action::CopyClips);
    b.with(|p| p.playhead = 12.0);
    b.act(Action::PasteClips);
    assert_eq!(b.doc().tracks[0].sounds.iter().map(|s| s.start).collect::<Vec<_>>(), [2.0, 12.0]);
    near(b.page().playhead, 22.0, 1e-6);
    b.act(Action::DuplicateClips);
    near(b.doc().tracks[0].end(), 32.0, 1e-6);
    // The library's Clipboard keeps it, and puts it in again.
    assert_eq!(b.page().engine.clips.len(), 1);
    b.with(|p| p.add_lib(&Lib::Clip(0), 40.0, None));
    near(b.doc().length(), 50.0, 1e-6);
    b.act(Action::Delete);
    b.act(Action::SelectAll);
    b.act(Action::Delete);
    assert_eq!(b.doc().length(), 0.0);
}

#[test]
fn it_snaps_to_what_is_near() {
    let mut b = Bench::new();
    b.page().snap = true;
    // The end of Talk to the start of Guest.
    let (a, z) = (b.at(0, 6.0, 50.0), b.at(0, 8.1, 50.0));
    b.drag(a, z);
    near(b.sound("Talk").end(), 14.0, 1e-6);
}

#[test]
fn steps_go_back_and_forward_by_name() {
    let mut b = Bench::new();
    let talk = b.sound("Talk").id;
    b.with(|p| p.pick(0, Some(talk)));
    b.act(Action::Delete);
    b.with(|p| p.doc.tracks[1].volume = -6.0);
    let names: Vec<String> = b.page().engine.steps.names().map(String::from).collect();
    println!("{names:?}");
    let n = names.len();
    b.with(|p| p.go_to_step(n - 3));
    assert!(b.doc().sound(talk).is_some() && b.doc().tracks[1].volume == 0.0);
    b.act(Action::Redo);
    b.act(Action::Redo);
    assert!(b.doc().sound(talk).is_none() && b.doc().tracks[1].volume == -6.0);
    assert!(b.ed.dirty);
}

/// Clicks all over the page, with every panel and window open and with nothing on it:
/// whatever is hit, it holds together and the video edit stays as it was.
#[test]
fn clicking_anywhere_breaks_nothing() {
    let mut open: Vec<(Option<Panel>, Option<Window>)> = panels::PANELS.iter().map(|p| (Some(p.0), None)).collect();
    open.extend(Window::ALL.map(|w| (None, Some(w))));
    std::thread::scope(|sc| {
        for (round, (panel, window)) in open.into_iter().enumerate() {
            sc.spawn(move || {
                let mut b = Bench::new();
                let talk = b.sound("Talk").media;
                b.with(|p| {
                    p.doc.words.push(Words { media: talk, words: std::sync::Arc::new((0..12).map(|i| Word { text: format!("word{i}"), start: i as f32 * 0.8, end: i as f32 * 0.8 + 0.6, kind: [Said::Word, Said::Filler, Said::Pause][i % 3] }).collect()), who: vec![(0, 0), (6, 1)] });
                    let id = p.doc.tracks[0].sounds[0].id;
                    p.doc.add_take(id, None, talk, 0.0);
                    p.mark(MarkKind::Chapter);
                });
                let before = format!("{:?}", b.ed.seq());
                let mut seed = 7u32 + round as u32 * 977;
                let mut any = || {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    (seed >> 8) as f32 / (1 << 24) as f32
                };
                for i in 0..70 {
                    b.page().panel = panel;
                    b.page().window = window;
                    if i == 60 {
                        b.with(|p| p.doc = SoundEdit::default());
                    }
                    // Mostly where the open thing is.
                    let y = if panel.is_some() && i % 3 != 0 { 1.0 - any() * 0.33 } else { any() };
                    let pos = pos2(any() * SIZE.x, y * SIZE.y);
                    match i % 5 {
                        0 => b.click_with(pos, PointerButton::Secondary),
                        1 => b.drag(pos, pos + vec2(any() * 200.0 - 100.0, any() * 80.0 - 40.0)),
                        _ => b.click(pos),
                    }
                    if i % 9 == 8 {
                        b.frame(vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
                    }
                }
                assert_eq!(before, format!("{:?}", b.ed.seq()));
                desk::with(&mut b.ed, |p| p.engine.jobs.iter().for_each(|j| j.work.stop()));
            });
        }
    });
}

#[test]
fn deleting_every_track_leaves_an_empty_page() {
    let mut b = Bench::new();
    b.page().panel = Some(Panel::Mixer);
    for left in (0..3).rev() {
        b.page().trash = Some(left);
        b.frame(vec![]);
        assert_eq!(b.doc().tracks.len(), left);
    }
    b.with(|p| p.open_panel(Panel::Takes));
    assert_eq!(b.ed.status, "Add a sound first");
    b.with(|p| p.open_panel(Panel::Library));
    assert_eq!(b.page().panel, Some(Panel::Library), "the library works on an empty page");
}

#[test]
fn the_time_reads_every_way() {
    let mut p = Page::default();
    assert_eq!(p.time(83.5), "01:23.50");
    assert_eq!(p.time(12.4), "00:12.40");
    p.clock = Clock::Frames;
    assert_eq!(p.time(83.5), "01:23:15");
    p.clock = Clock::Bars;
    assert_eq!(p.time(2.5), "2.2.00");
    p.clock = Clock::Samples;
    assert_eq!(p.time(1.0), "48000");
}

#[test]
fn files_come_in_and_the_finished_sound_goes_out() {
    let mut b = Bench::empty();
    let (talk, song) = (file("Talk", 10.0, true), file("Song", 30.0, false));
    b.ask(Ask::Import { at: 3.0, track: None }, &[talk.clone()]);
    near(b.sound("Talk").start, 3.0, 1e-6);
    near(b.sound("Talk").len, 10.0, 1e-3);
    // One is swapped for another file.
    let id = b.sound("Talk").id;
    b.ask(Ask::Replace(id), &[song]);
    near(b.sound("Song").len, 10.0, 1e-6);
    // Saved, and read back.
    let out = dir().join("out.wav");
    b.with(|p| p.window = Some(Window::Save));
    b.ask(Ask::Save, &[out.clone()]);
    assert!(b.ed.status.starts_with("Saved"), "{}", b.ed.status);
    assert!(b.page().window.is_none());
    let p = halos_audio::pcm::store().media_now(&out.to_string_lossy()).unwrap();
    near(p.secs(), 13.0, 0.01);
    assert!(p.peak_between(0.0, 2.9) < 1e-4 && p.peak_between(4.0, 5.0) > 0.05);
    // On the video edit's own track; a second time in its place.
    for _ in 0..2 {
        b.ask(Ask::ToVideo, &[]);
        b.rest();
    }
    let t: Vec<&Track> = b.ed.project.sequences[0].tracks.iter().filter(|t| t.name == halos_audio::deeds::FINISHED).collect();
    assert_eq!((t.len(), t[0].clips.len(), t[0].clips[0].duration), (1, 1, 390));
}

#[test]
fn the_videos_sound_is_taken_over() {
    let mut b = Bench::empty();
    let m = MediaItem { has_audio: true, duration_secs: Some(10.0), ..MediaItem::new("Talk.wav", file("Talk", 10.0, true).to_string_lossy(), MediaKind::Audio, "") };
    let seq = &mut b.ed.project.sequences[0];
    let mut t = Track::new(TrackKind::Audio, "A9");
    t.clips.push(Clip::new("Talk", ClipSource::Media(m.id), 60, 150));
    seq.tracks.push(t);
    b.ed.project.media.push(m);
    b.ask(Ask::FromVideo, &[]);
    let s = b.sound("Talk");
    near(s.start, 2.0, 1e-6);
    near(s.len, 5.0, 1e-6);
    assert_eq!(b.doc().tracks[0].name, "A9 (video)");
    // Sent back, the first one is off: it isn't heard twice.
    b.ask(Ask::ToVideo, &[]);
    b.rest();
    let of = |n: &str| b.ed.project.sequences[0].tracks.iter().find(|t| t.name == n).unwrap().enabled;
    assert!(!of("A9") && of(halos_audio::deeds::FINISHED));
}

#[test]
fn words_become_captions_and_files() {
    let mut b = Bench::new();
    let media = b.sound("Talk").media;
    let w = |t: &str, a: f32| Word { text: t.into(), start: a, end: a + 0.4, kind: Said::Word };
    b.with(|p| p.doc.words.push(Words { media, words: std::sync::Arc::new(vec![w("Hello", 0.5), w("there.", 1.0)]), who: vec![(0, 0)] }));
    let out = dir().join("words.srt");
    b.ask(Ask::SaveText, &[out.clone()]);
    let text = std::fs::read_to_string(out).unwrap();
    assert!(text.contains("00:00:02,500 -->") && text.contains("Hello there."), "{text}");
    b.ask(Ask::Captions, &[]);
    b.ask(Ask::Captions, &[]);
    let t: Vec<&Track> = b.ed.project.sequences[0].tracks.iter().filter(|t| t.name == halos_core::subtitles::TRACK).collect();
    assert_eq!((t.len(), t[0].clips.len()), (1, 1), "a second time they take the place of the first");
    // Markers go out and come back.
    b.with(|p| {
        (0..3).for_each(|i| p.doc.add_mark(MarkKind::Chapter, i as f64 * 10.0, 0.0, Some(&format!("Part {i}"))));
    });
    let was = b.doc().marks.clone();
    let out = dir().join("chapters.txt");
    b.ask(Ask::SaveMarks, &[out.clone()]);
    b.with(|p| p.doc.marks.clear());
    b.ask(Ask::OpenMarks, &[out]);
    let names = |m: &[SoundMark]| m.iter().map(|m| (m.at, m.name.clone())).collect::<Vec<_>>();
    assert_eq!(names(&b.doc().marks), names(&was));
}

/// What the mouse moves while it plays becomes a line; let go, it is what it was before.
#[test]
fn a_fader_moved_while_playing_writes_a_line() {
    let mut b = Bench::new();
    b.page().line_mode = 1;
    b.with(|p| p.play());
    assert!(b.page().playing());
    let hold = pos2(700.0, 30.0);
    b.frame(vec![Event::PointerMoved(hold), b.button(hold, PointerButton::Middle, true)]);
    for k in 1..=6 {
        std::thread::sleep(std::time::Duration::from_millis(60));
        desk::with(&mut b.ed, |p| p.doc.tracks[0].volume = -2.0 * k as f32);
        b.frame(vec![]);
    }
    let up = b.button(hold, PointerButton::Middle, false);
    b.frame(vec![up]);
    b.frame(vec![]);
    b.with(|p| p.stop());
    let t = &b.doc().tracks[0];
    assert_eq!(t.volume, 0.0, "the fader is where it was");
    let line = t.line(LineOf::Volume).unwrap();
    println!("{line:?}");
    let low = line.iter().fold(0.0f32, |m, p| m.min(p.1));
    assert!((-12.1..=-9.0).contains(&low), "{low}");
    assert!(line.last().unwrap().1.abs() < 0.01, "and back again after it");
    b.undo();
    assert!(b.doc().tracks[0].line(LineOf::Volume).is_none_or(<[_]>::is_empty), "all of it is one step");
}

#[test]
fn recordings_land_in_time_and_rounds_are_takes() {
    let mut b = Bench::new();
    let path = file("Talk", 10.0, true);
    let track = b.doc().tracks[1].id;
    // It was heard from a bar before; that part is hidden, not lost.
    let took = |place: f64, at: f64, until, round, take_of| Took { track, path: path.clone(), secs: 10.0, place, at, until, round, take_of };
    b.with(|p| p.keep_take(took(1.0, 3.0, Some(7.0), None, None)));
    let s = b.doc().tracks[1].sounds[0].clone();
    assert_eq!((s.start, s.len, s.offset), (3.0, 4.0, 2.0));
    b.with(|p| p.keep_take(took(3.0, 3.0, None, None, Some(s.id))));
    assert_eq!(b.doc().sound(s.id).unwrap().takes.len(), 2);
    // Three rounds of three seconds.
    b.with(|p| p.keep_take(took(24.0, 24.0, None, Some(3.0), None)));
    let s = b.doc().tracks[1].sounds.last().unwrap();
    assert_eq!((s.start, s.len, s.takes.len()), (24.0, 3.0, 3));
}

#[test]
fn a_take_is_used_where_it_is_painted() {
    let mut b = Bench::new();
    let (id, media) = (b.sound("Talk").id, b.sound("Guest").media);
    b.with(|p| {
        p.doc.add_take(id, None, media, 0.0);
        p.doc.sound_mut(id).unwrap().use_take(0);
        p.pick(0, Some(id));
        p.panel = Some(Panel::Takes);
    });
    // The second take's lane is the third row; its waves start after the names.
    let r = Rect::from_min_max(pos2(0.0, SIZE.y - panels::PANEL_H), pos2(SIZE.x, SIZE.y));
    let y = r.top() + panels::TABS_H + 10.0 + 62.0 * 2.0 + 8.0 + 30.0;
    b.drag(pos2(700.0, y), pos2(1000.0, y));
    let s = b.doc().sound(id).unwrap();
    println!("{:?}", s.parts);
    assert_eq!(s.parts.iter().map(|p| p.1).collect::<Vec<_>>(), [0, 1, 0]);
}

#[test]
fn a_noise_is_picked_in_the_pitches_and_healed() {
    let mut b = Bench::new();
    b.page().spectrum = true;
    b.page().tool = Tool::Range;
    let (a, z) = (b.at(0, 4.0, 40.0), b.at(0, 5.0, 60.0));
    b.drag(a, z);
    assert!(b.page().area.as_ref().is_some_and(|a| a.shapes.len() == 1));
    b.with(|p| p.mend("Heal"));
    let m = &b.sound("Talk").mends;
    assert_eq!(m.len(), 1);
    near(m[0].shape[0].0, 2.0, 0.1);
    // Taken out: it is on a track of its own.
    let (a, z) = (b.at(0, 4.0, 40.0), b.at(0, 5.0, 60.0));
    b.drag(a, z);
    b.with(|p| p.mend("Take Out"));
    assert_eq!(b.doc().tracks.last().unwrap().name, "Taken Out");
}

/// Every item of the menus does something, or says why it can't.
#[test]
fn every_menu_item_answers() {
    let names = ["Edit as Text", "Remove Ums and Pauses", "Takes", "Correct Pitch", "Markers", "Find Problems", "Match Loudness", "Music and Sound Effects", "Tone or Noise", "History", "Mix", "Every Track on Its Own", "Many Files at Once", "Text to Voice", "Voice from Music", "Drums, Bass, Voice, Rest", "One Track per Speaker", "Recording", "Script", "Plug-ins", "Import Sound", "Sound of the Video Edit", "Paste", "Fix My Voice", "Remove Noise", "Voice Changer", "Remove Silence", "Pitch and Speed", "Send to Video Edit", "Cut at Playhead", "Copy", "Join Sounds", "Cut at Every Pause", "Line Up Recordings", "Find the Beat", "To the Beat", "Normalize", "Reverse", "Duck Music Under Voice", "Remove Hum", "Remove Echo", "Remove Clicks", "Remove Breaths", "Fix Distortion", "Soften S Sounds", "Keep in My Sounds"];
    assert!(act::repairs().all(|k| k.is_some()), "every repair is an effect");
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|sc| {
        for _ in 0..6 {
            sc.spawn(|| {
                loop {
                    let Some(name) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) else { return };
                    let mut b = Bench::new();
                    let talk = b.sound("Talk").id;
                    b.with(|p| {
                        p.pick(0, Some(talk));
                        p.playhead = 5.0;
                    });
                    let state = |b: &mut Bench| {
                        let doc = b.doc().clone();
                        let p = b.page();
                        (p.panel, p.window, p.side, p.voice_part, p.engine.clips.len(), p.engine.shelf.mine.len(), doc)
                    };
                    b.page().voice_part = Some(1);
                    b.ed.status.clear();
                    let was = state(&mut b);
                    b.with(|p| p.act(name));
                    let tracks = b.ed.project.sequences[0].tracks.len();
                    // "Import Sound" opens a file window: nothing is picked in it here.
                    assert!(state(&mut b) != was || !b.ed.status.is_empty() || *name == "Import Sound" || tracks > 5, "{name} does nothing");
                    assert!(!b.ed.status.contains("error"), "{name}: {}", b.ed.status);
                }
            });
        }
    });
}

/// An AI at work while the page is open: long work goes on beside it, the user sees every
/// change as a step, and either can undo it.
#[test]
fn an_agent_works_on_the_open_page() {
    use serde_json::{Value, json};
    let mut b = Bench::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut agents = crate::agent::Agents::on(rx);
    let mut ask = |b: &mut Bench, tool: &str, args: Value| -> Value {
        let (reply, answer) = std::sync::mpsc::channel();
        tx.send(halos_agent::bridge::Request { tool: tool.into(), args, reply }).unwrap();
        let since = std::time::Instant::now();
        loop {
            let ctx = b.ctx.clone();
            agents.serve(&ctx, &mut b.ed);
            let start = std::time::Instant::now();
            b.frame(vec![]);
            assert!(start.elapsed().as_secs_f32() < 1.5, "{tool} holds the page up");
            if let Ok(r) = answer.try_recv() {
                return r.unwrap_or_else(|e| panic!("{tool}: {e}"));
            }
            assert!(since.elapsed().as_secs() < 60, "{tool} never answers");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let v = ask(&mut b, "get_sound_edit", json!({}));
    assert_eq!(v["tracks"].as_array().unwrap().len(), 3, "{v}");
    ask(&mut b, "sound_voice", json!({ "track": "Voice", "fix": true }));
    assert_eq!(b.doc().tracks[0].voice.noise, 70.0);
    // Work beside the page: the edit is ready when the answer comes.
    let n = b.doc().tracks[0].sounds.len();
    let v = ask(&mut b, "sound_do", json!({ "job": "cut_pauses", "sound": "Talk" }));
    assert!(b.doc().tracks[0].sounds.len() > n, "{v}");
    let v = ask(&mut b, "sound_measure", json!({ "from": 2, "to": 12 }));
    assert!(v["loudness_lufs"].as_f64().unwrap() > -60.0, "{v}");
    b.rest();
    let names: Vec<String> = b.page().engine.steps.names().map(String::from).collect();
    assert_eq!(names, ["Opened", "Added tracks", "Fix My Voice", "Cut at every pause"], "one step each");
    // The user undoes one with the page's own button, the agent the other.
    b.with(|p| p.undo());
    assert_eq!(b.doc().tracks[0].sounds.len(), n);
    ask(&mut b, "sound_undo", json!({}));
    assert_eq!(b.doc().tracks[0].voice.noise, 0.0);
    ask(&mut b, "sound_play", json!({ "sound": "Guest", "at": 15 }));
    let guest = b.sound("Guest").id;
    assert!(b.ed.go_to == Some(crate::app::Workspace::AudioEdit) && b.page().sounds == [guest] && (b.page().playhead - 15.0).abs() < 1e-6);
}
