//! What runs behind the Audio Edit page: playing, recording, work in the background, the
//! steps, and the files. Everything that is heard, changed or saved goes through here.
//!
//! While the page works, the project's sound edit and its media are in the page itself
//! ([`with`] puts them there and back), so one `&mut Page` reaches everything.
//! Nothing here runs when nothing happens: the sound card is closed as soon as playing
//! stops, and the page is only drawn again while something moves.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use halos_audio::deeds::{self, Apply, Deed};
use halos_audio::derive::Media;
use halos_audio::filters::S;
use halos_audio::measure::{self, Numbers, Problem, Work};
use halos_audio::pcm::{Pcm, State, store};
use halos_audio::player::{Moment, Player};
use halos_audio::record::{COMPUTER, Recorder, Setup};
use halos_audio::speech::{self, Speaker};
use halos_audio::{spectrum, synth};
use halos_core::sound::*;
use halos_core::{Id, MediaKind, SoundShelf, SoundSteps};

use super::audio::Page;
use super::audio_act::{self as act, line_place};
use super::audio_panels::Panel;
use super::audio_windows::Window;
use crate::app::Editor;

/// What to do with the page once some work is done; says what was done.
pub type After = Box<dyn FnOnce(&mut Page) -> Result<String, String> + Send>;

/// Something being worked out beside the page.
pub struct Job {
    pub name: String,
    pub work: Work,
    /// Nobody needs to be told about it.
    pub quiet: bool,
    done: Receiver<Result<After, String>>,
}

/// What needs a file window, or more of the project than its sound. Done after drawing.
pub enum Ask {
    Import { at: f64, track: Option<Id> },
    Replace(Id),
    Like(Id),
    /// The recording an effect should be like.
    LikeEffect(Rack, Id),
    Cover,
    Save,
    BatchFiles,
    BatchStart,
    SoundFolder,
    PluginFolder,
    OpenMarks,
    SaveMarks,
    SaveText,
    Captions,
    FromVideo,
    ToVideo,
    /// The finished sound, on its way to the video edit: its file and seconds.
    InVideo(PathBuf, f64),
}

/// One microphone being recorded onto a track.
struct Part {
    track: Id,
    rec: Recorder,
    /// The second of the edit its file starts at.
    place: Option<f64>,
    /// Its peaks, 50 a second.
    wave: Vec<f32>,
}

/// A recording going on.
pub struct Taking {
    parts: Vec<Part>,
    /// Where what is kept starts, and where it ends by itself.
    pub at: f64,
    pub until: Option<f64>,
    /// Seconds of one round, when every round is a take.
    round: Option<f64>,
    /// It becomes another take of this sound.
    take_of: Option<Id>,
    since: Instant,
}

impl Taking {
    /// What is drawn on a track meanwhile: from where on, and its peaks (50 a second).
    pub fn wave(&self, track: Id) -> Option<(f64, &[f32])> {
        let p = self.parts.iter().find(|p| p.track == track)?;
        let place = p.place?;
        let skip = (((self.at - place) * 50.0).max(0.0) as usize).min(p.wave.len());
        Some((self.at.max(place), &p.wave[skip..]))
    }
}

/// What a recording is made into.
pub struct Took {
    pub track: Id,
    pub path: PathBuf,
    pub secs: f64,
    pub place: f64,
    pub at: f64,
    pub until: Option<f64>,
    pub round: Option<f64>,
    pub take_of: Option<Id>,
}

/// The whole mix, measured.
pub struct Measured {
    pub of: Arc<SoundEdit>,
    pub numbers: Numbers,
    pub tone: Vec<f32>,
    pub problems: Vec<Problem>,
}

/// The pitch of a sound as it was sung, every 10 ms, and the notes in it.
pub struct Sung {
    pub sound: Id,
    key: (Id, f64, f64),
    pub curve: Vec<f32>,
    pub notes: Vec<Note>,
}

type Tile = (Id, i32, i64, u32);

pub struct Engine {
    player: Option<Player>,
    /// Without a sound card (tests, or a computer without one) time goes on by itself.
    pub silent: bool,
    clock: Option<(Instant, f64)>,
    pub taking: Option<Taking>,
    /// The microphone, open to see how loud it is (in the Recording window).
    ear: Option<Recorder>,
    pub ear_level: ([f32; 2], bool),
    pub ear_error: String,
    trial: Option<Instant>,
    pub jobs: Vec<Job>,
    pub steps: SoundSteps,
    /// The edit as it was after the last change, to notice the next one.
    pub seen: Option<Arc<SoundEdit>>,
    changed: Instant,
    /// When the player last heard of a change.
    sent: Instant,
    unkept: bool,
    pub speakers: Option<Vec<Speaker>>,
    pub shelf: SoundShelf,
    known: HashMap<Id, (String, Result<Arc<Pcm>, String>)>,
    /// Pictures by pitch: a stretch of a file each.
    tiles: HashMap<Tile, (Option<egui::TextureHandle>, u64)>,
    beat: u64,
    /// What is listened to from the library or a window.
    pub listening: Option<String>,
    pub levels: Moment,
    pub measured: Option<Measured>,
    pub sung: Option<Sung>,
    /// The library's sounds, drawn small: their peaks and length.
    pub looks: HashMap<String, (Vec<f32>, f64)>,
    pub mine: Option<Vec<PathBuf>>,
    /// What was copied, the newest first.
    pub clips: Vec<Vec<(usize, Sound)>>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    tone: Vec<f32>,
    /// Lines being written while it plays.
    writing: Vec<Written>,
    ctx: Option<egui::Context>,
    failed: HashSet<String>,
}

/// A control moved while it plays, on its way to being a line.
struct Written {
    track: Id,
    of: LineOf,
    from: f64,
    last: f64,
    v: f32,
    /// What it is where there is no line.
    rest: f32,
    old: Vec<(f64, f32)>,
    new: Vec<(f64, f32)>,
}

impl Written {
    fn new(t: &SoundTrack, of: LineOf, now: f64, v: f32) -> Written {
        Written { track: t.id, of, from: now, last: now, v, rest: line_place(t, of).2, old: t.line(of).unwrap_or(&[]).to_vec(), new: Vec::new() }
    }

    /// The line as it is now. While it is written (`on`) the value is held a little ahead,
    /// so it is heard at once; then it goes back to what was there.
    fn line(&self, on: bool) -> Vec<(f64, f32)> {
        let old = |t: f64| line_at(&self.old, t).unwrap_or(self.rest);
        let mut out: Vec<(f64, f32)> = self.old.iter().copied().filter(|p| p.0 < self.from - 0.011).collect();
        if self.from > 0.02 {
            out.push((self.from - 0.01, old(self.from - 0.01)));
        }
        out.extend(&self.new);
        let end = self.last + if on { 0.4 } else { 0.12 };
        out.push((end, if on { self.v } else { old(end) }));
        out.extend(self.old.iter().copied().filter(|p| p.0 > end));
        out
    }
}

impl Default for Engine {
    fn default() -> Self {
        Engine {
            player: None,
            silent: cfg!(test),
            clock: None,
            taking: None,
            ear: None,
            ear_level: Default::default(),
            ear_error: String::new(),
            trial: None,
            jobs: Vec::new(),
            steps: SoundSteps::default(),
            seen: None,
            changed: Instant::now(),
            sent: Instant::now(),
            unkept: false,
            speakers: None,
            shelf: SoundShelf::default(),
            known: HashMap::new(),
            tiles: HashMap::new(),
            beat: 0,
            listening: None,
            levels: Moment::default(),
            measured: None,
            sung: None,
            looks: HashMap::new(),
            mine: None,
            clips: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            tone: Vec::new(),
            writing: Vec::new(),
            ctx: None,
            failed: HashSet::new(),
        }
    }
}

/// Gives the page the project's sound and media for a moment.
pub fn with<R>(ed: &mut Editor, f: impl FnOnce(&mut Page) -> R) -> R {
    let page = &mut ed.audio_page;
    std::mem::swap(&mut page.doc, &mut ed.project.sound);
    std::mem::swap(&mut page.media, &mut ed.project.media);
    page.fps = ed.project.sequences.first().map_or(30.0, |s| s.rate.as_f64());
    if page.folder != ed.folder {
        page.folder.clone_from(&ed.folder);
    }
    let r = f(page);
    std::mem::swap(&mut page.doc, &mut ed.project.sound);
    std::mem::swap(&mut page.media, &mut ed.project.media);
    if std::mem::take(&mut page.dirty) {
        ed.dirty = true;
        // A step back may have brought back sounds of deleted media.
        ed.project.restore_used_media();
    }
    let said = std::mem::take(&mut page.said);
    if !said.is_empty() {
        ed.status = said;
    }
    r
}

/// Every frame, before anything is drawn. `shown`: the page is what the user sees.
pub fn tick(ctx: &egui::Context, ed: &mut Editor, shown: bool) {
    let page = &mut ed.audio_page;
    // Nothing was ever done with sound here.
    if !shown && page.engine.seen.is_none() && ed.project.sound.tracks.is_empty() && page.engine.jobs.is_empty() {
        return;
    }
    with(ed, |p| p.tick(ctx, shown));
    if !shown {
        act::answer(ed);
    }
}

impl Page {
    fn tick(&mut self, ctx: &egui::Context, shown: bool) {
        if self.engine.ctx.is_none() {
            self.engine.ctx = Some(ctx.clone());
            let c = ctx.clone();
            store().on_ready(move || c.request_repaint());
        }
        if self.engine.seen.is_none() {
            self.engine.seen = Some(Arc::new(self.doc.clone()));
            self.engine.steps.keep(&self.doc, "Opened");
        }
        if !shown && (self.playing() || self.engine.listening.is_some()) {
            self.stop();
        }
        self.finish_jobs();
        self.move_along(ctx);
        self.hear_input(ctx, shown);
        // Changed from outside: an AI tool, or undone.
        self.settle(ctx);
    }

    /// Notices what was changed: the player hears of it, and it becomes a step once the
    /// mouse is let go.
    pub fn settle(&mut self, ctx: &egui::Context) {
        let down = ctx.input(|i| i.pointer.any_down());
        let changed = self.engine.seen.as_deref() != Some(&self.doc);
        if changed && self.playing() && self.engine.sent.elapsed() < Duration::from_millis(40) {
            // While something is dragged the player hears of it 25 times a second.
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        }
        if changed {
            self.engine.sent = Instant::now();
            if self.playing() && !self.recording() {
                self.write_lines();
            }
            self.tidy();
            self.engine.seen = Some(Arc::new(self.doc.clone()));
            self.engine.changed = Instant::now();
            self.engine.unkept = true;
            self.dirty = true;
            if self.playing() {
                self.send();
            }
            let used: HashSet<Id> = self.doc.media().into_iter().collect();
            self.engine.known.retain(|id, _| used.contains(id));
        }
        if self.engine.unkept && !down && self.engine.writing.is_empty() && !ctx.egui_wants_keyboard_input() {
            self.engine.unkept = false;
            let name = std::mem::take(&mut self.step);
            self.engine.steps.keep(&self.doc, &name);
        }
    }

    /// Something was changed that isn't a step yet.
    pub fn unkept(&self) -> bool {
        self.engine.unkept
    }

    /// Nothing points at what is gone.
    pub fn tidy(&mut self) {
        self.track = self.track.min(self.doc.tracks.len().saturating_sub(1));
        let doc = &self.doc;
        self.sounds.retain(|id| doc.sound(*id).is_some());
        if self.effect.is_some_and(|(r, e)| doc.rack(r).is_none_or(|l| l.len() <= e)) {
            self.effect = None;
        }
        self.span.retain(|i| *i < doc.tracks.len());
    }

    fn finish_jobs(&mut self) {
        let mut i = 0;
        while i < self.engine.jobs.len() {
            let r = match self.engine.jobs[i].done.try_recv() {
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Ok(r) => r,
                Err(TryRecvError::Disconnected) => Err("It stopped unexpectedly".into()),
            };
            let job = self.engine.jobs.remove(i);
            let was = self.doc.clone();
            match r.and_then(|f| f(self)) {
                Ok(s) if !s.is_empty() => self.said = s,
                Ok(_) => {}
                Err(e) => {
                    // Half done is worse than not done.
                    self.doc = was;
                    if e != "Stopped" && !job.quiet {
                        self.said = format!("{}: {e}", job.name);
                    }
                }
            }
        }
    }

    // -- work in the background --------------------------------------------------------

    pub fn start(&mut self, name: &str, quiet: bool, f: impl FnOnce(&Work) -> Result<After, String> + Send + 'static) {
        // Asked for again: the older one isn't needed any more.
        for j in self.engine.jobs.iter().filter(|j| j.name == name && quiet) {
            j.work.stop();
        }
        self.engine.jobs.retain(|j| j.name != name || !quiet);
        let work = Work::default();
        let (w, ctx) = (work.clone(), self.engine.ctx.clone());
        let (tx, done) = channel();
        let r = std::thread::Builder::new().name("halos-sound-work".into()).spawn(move || {
            let _ = tx.send(f(&w));
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        if let Err(e) = r {
            self.said = format!("{name}: {e}");
            return;
        }
        self.engine.jobs.push(Job { name: name.into(), work, quiet, done });
    }

    pub fn deed(&mut self, d: Deed) {
        // Also what the edit doesn't use yet: a voice to be like.
        let files: Media = self.media.iter().map(|m| (m.id, m.path.clone())).collect();
        let (doc, name) = (self.doc.clone(), d.name());
        self.start(name, false, move |w| {
            let f = d.work(&doc, &files, w)?;
            Ok(Box::new(move |p| {
                p.step = name.into();
                p.apply(f)
            }))
        });
    }

    pub fn apply(&mut self, f: Apply) -> Result<String, String> {
        let mut doc = std::mem::take(&mut self.doc);
        let r = f(&mut doc, &mut |path, name| self.add_media(path, name));
        self.doc = doc;
        r
    }

    /// The media item of a file, made if there is none.
    pub fn add_media(&mut self, path: &Path, name: &str) -> Id {
        let kind = super::media::kind_of(path).filter(|k| *k != MediaKind::Image).unwrap_or(MediaKind::Audio);
        let n = self.media.len();
        let id = deeds::add_file(&mut self.media, path, name, kind, &self.folder);
        self.dirty |= self.media.len() > n;
        id
    }

    // -- files -------------------------------------------------------------------------

    /// Where every file of the edit is.
    pub fn files(&self) -> Media {
        let used: HashSet<Id> = self.doc.media().into_iter().collect();
        self.media.iter().filter(|m| used.contains(&m.id)).map(|m| (m.id, m.path.clone())).collect()
    }

    /// A file, read and ready; or how far it is, or why it can't be.
    pub fn pcm(&mut self, id: Id) -> Result<Arc<Pcm>, Result<f32, String>> {
        let Some(path) = self.media.iter().find(|m| m.id == id).map(|m| &m.path) else { return Err(Err("Its file is missing".into())) };
        if let Some((was, r)) = self.engine.known.get(&id)
            && was == path
        {
            return r.clone().map_err(Err);
        }
        let r = match store().media(path) {
            State::Ready(p) => Ok(p),
            State::Failed(e) => Err(e),
            State::Working(at) => {
                if let Some(c) = &self.engine.ctx {
                    c.request_repaint_after(Duration::from_millis(200));
                }
                return Err(Ok(at.get()));
            }
        };
        self.engine.known.insert(id, (path.clone(), r.clone()));
        r.map_err(Err)
    }

    // -- playing -----------------------------------------------------------------------

    pub fn playing(&self) -> bool {
        self.engine.clock.is_some() || self.engine.listening.is_none() && self.engine.player.as_ref().is_some_and(|p| p.is_playing())
    }

    pub fn recording(&self) -> bool {
        self.engine.taking.is_some()
    }

    fn player(&mut self) -> &mut Player {
        let device = self.engine.shelf.output.clone();
        self.engine.player.get_or_insert_with(|| {
            let mut p = Player::new();
            p.use_device(&device);
            p
        })
    }

    fn send(&mut self) {
        let (Some(doc), files) = (self.engine.seen.clone(), self.files()) else { return };
        if let Some(p) = &self.engine.player {
            p.set(doc, files);
        }
    }

    /// The part that is repeated.
    fn round(&self) -> Option<(f64, f64)> {
        self.looped.then(|| self.range.unwrap_or((0.0, self.length()))).filter(|r| r.1 - r.0 > 0.05)
    }

    pub fn play(&mut self) {
        if self.playing() || self.length() <= 0.0 {
            if self.length() <= 0.0 {
                self.said = "Add a sound first".into();
            }
            return;
        }
        self.stop();
        let round = self.round();
        let mut at = self.playhead;
        match round {
            Some((a, b)) if at < a || at >= b - 0.01 => at = a,
            None if at >= self.length() - 0.01 => at = 0.0,
            _ => {}
        }
        self.playhead = at;
        if self.line_mode == 3
            && let Some(t) = self.doc.tracks.get(self.track)
        {
            // Every line of the track is written over, with what it is here.
            let all = t.lines.iter().filter(|l| !l.points.is_empty()).map(|l| Written::new(t, l.of, at, line_at(&l.points, at).unwrap_or(0.0))).collect();
            self.engine.writing = all;
        }
        self.roll(at, round, self.metronome.then_some(f64::INFINITY), false);
    }

    /// Starts the player (or, without a sound card, the clock).
    fn roll(&mut self, at: f64, round: Option<(f64, f64)>, clicks: Option<f64>, record: bool) {
        self.engine.seen = Some(Arc::new(self.doc.clone()));
        if self.engine.silent {
            self.engine.clock = Some((Instant::now(), at));
            return;
        }
        let tempo = self.doc.tempo;
        let p = self.player();
        p.repeat(round);
        p.metronome(clicks.map(|_| tempo), clicks.filter(|c| c.is_finite()));
        self.send();
        let p = self.player();
        if let Err(e) = if record { p.roll(at) } else { p.play(at) } {
            self.said = format!("No sound: {e}");
            if record {
                self.engine.clock = Some((Instant::now(), at));
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(t) = self.engine.taking.take() {
            self.end_taking(t);
        }
        let was = self.playing();
        if let Some((since, at)) = self.engine.clock.take() {
            self.playhead = (at + since.elapsed().as_secs_f64()).clamp(0.0, self.length().max(at));
        }
        if let Some(p) = &mut self.engine.player {
            p.stop();
            if was && self.engine.listening.is_none() && !self.engine.silent {
                self.playhead = p.time().max(0.0);
            }
        }
        if was {
            self.end_lines();
        }
        self.engine.listening = None;
        self.engine.levels = Moment::default();
    }

    pub fn toggle_play(&mut self) {
        if self.playing() || self.engine.listening.is_some() { self.stop() } else { self.play() }
    }

    /// Goes somewhere, also while it plays.
    pub fn go(&mut self, t: f64) {
        let t = t.clamp(0.0, self.length());
        self.playhead = t;
        if self.playing() && !self.recording() {
            let round = self.round();
            self.roll(t, round, self.metronome.then_some(f64::INFINITY), false);
        }
    }

    /// Plays something that isn't in the edit. The same again stops it.
    pub fn listen(&mut self, key: &str, load: impl FnOnce(&Work) -> Result<Arc<Pcm>, String> + Send + 'static) {
        let same = self.engine.listening.as_deref() == Some(key);
        self.stop();
        if same {
            return;
        }
        self.engine.listening = Some(key.into());
        let key = key.to_string();
        self.start("Listen", true, move |w| {
            let p = load(w)?;
            Ok(Box::new(move |page| {
                if page.engine.listening.as_deref() != Some(&key) {
                    return Ok(String::new());
                }
                if !page.engine.looks.contains_key(&key) {
                    // What was listened to is drawn from then on.
                    let step = p.secs() / 200.0;
                    let look = (0..200).map(|i| p.peak_between(i as f64 * step, (i + 1) as f64 * step)).collect();
                    page.engine.looks.insert(key.clone(), (look, p.secs()));
                }
                if page.engine.silent {
                    return Ok(String::new());
                }
                // Loud ones aren't louder than quiet ones.
                let gain = 10f32.powf((-18.0 - p.heard.lufs).clamp(-20.0, 12.0).min(-p.heard.peak) / 20.0);
                if let Err(e) = page.player().listen(p, 0.0, gain) {
                    page.engine.listening = None;
                    page.said = format!("No sound: {e}");
                }
                Ok(String::new())
            }))
        });
    }

    /// The loudest right now on a track (0 to 1).
    pub fn level(&self, track: usize) -> f32 {
        if track >= self.doc.tracks.len() { return 0.0 }
        self.engine.levels.peaks.get(track).map_or(0.0, |p| p[0].max(p[1]))
    }

    pub fn bus_level(&self, bus: usize) -> f32 {
        self.engine.levels.peaks.get(self.doc.tracks.len() + bus).map_or(0.0, |p| p[0].max(p[1]))
    }

    /// Both sides of the mix.
    pub fn loudness(&self) -> [f32; 2] {
        self.engine.levels.peaks.last().copied().unwrap_or_default()
    }

    /// The last samples heard, for the graphs.
    pub fn tap(&self, n: usize) -> Vec<S> {
        self.engine.player.as_ref().filter(|p| p.is_playing()).map_or(Vec::new(), |p| p.tap(n))
    }

    /// How much of each pitch is heard right now: `n` places from 20 Hz to 20 kHz, 0 to 1.
    pub fn tone(&mut self, n: usize) -> Vec<f32> {
        const N: usize = 4096;
        let x: Vec<f32> = self.tap(N).iter().map(|s| (s[0] + s[1]) / 2.0).collect();
        let now = if x.len() < N { vec![0.0; n] } else { spread(&spectrum::power(&x, N), N, n, 8.0) };
        let was = &mut self.engine.tone;
        was.resize(n, 0.0);
        // Up at once, down slowly, so it can be read.
        was.iter_mut().zip(now).for_each(|(w, v)| *w = v.max(*w * 0.86));
        was.clone()
    }

    fn move_along(&mut self, ctx: &egui::Context) {
        if !self.engine.silent
            && self.engine.listening.is_some()
            && let Some(p) = &self.engine.player
        {
            if p.is_playing() {
                ctx.request_repaint_after(Duration::from_millis(100));
            } else if p.ended() {
                self.engine.listening = None;
            }
            return;
        }
        if !self.playing() {
            if self.engine.player.as_ref().is_some_and(|p| p.ended()) {
                // It came to the end by itself.
                let end = self.length();
                self.stop();
                self.playhead = end;
            }
            return;
        }
        let now = match self.engine.clock {
            Some((since, at)) => at + since.elapsed().as_secs_f64(),
            None => self.engine.player.as_ref().map_or(0.0, |p| p.time()),
        };
        if !self.scrub {
            self.playhead = now;
        }
        if let Some(p) = &self.engine.player {
            self.engine.levels = p.moment();
            let m = p.missing();
            for e in m.failed {
                if self.engine.failed.insert(e.clone()) {
                    self.said = e;
                }
            }
            if m.later {
                p.look_again();
            }
        }
        if self.engine.clock.is_some() && !self.recording() && now >= self.length() {
            self.stop();
            self.playhead = self.length();
            return;
        }
        if !self.engine.writing.is_empty() {
            self.write_on(now, ctx.input(|i| i.pointer.any_down()));
        }
        self.keep_taking(now);
        // Sixty times a second only where that is cheap.
        ctx.request_repaint_after(Duration::from_secs_f64(1.0 / 60.0));
    }

    // -- lines written while it plays ----------------------------------------------------

    /// Turns what was moved while playing into points of a line, when that is asked for.
    fn write_lines(&mut self) {
        let Some(was) = self.engine.seen.clone().filter(|_| self.line_mode > 0) else { return };
        let now = self.playhead;
        for i in 0..self.doc.tracks.len() {
            let Some(o) = was.tracks.iter().find(|t| t.id == self.doc.tracks[i].id) else { continue };
            let t = &mut self.doc.tracks[i];
            let mut moved: Vec<(LineOf, f32)> = Vec::new();
            // The fader and the side stay: the line goes on top of them.
            if t.volume != o.volume {
                moved.push((LineOf::Volume, (t.volume - o.volume).clamp(-60.0, 12.0)));
                t.volume = o.volume;
            }
            if t.pan != o.pan {
                moved.push((LineOf::Pan, (t.pan - o.pan).clamp(-100.0, 100.0)));
                t.pan = o.pan;
            }
            if t.mute != o.mute {
                moved.push((LineOf::Mute, t.mute as u8 as f32));
                t.mute = o.mute;
            }
            if t.voice.clarity != o.voice.clarity {
                moved.push((LineOf::Clarity, t.voice.clarity));
                t.voice.clarity = o.voice.clarity;
            }
            for b in 0..t.sends.len() {
                if t.sends[b] != o.send(b) {
                    moved.push((LineOf::Send(b), t.sends[b]));
                    t.sends[b] = o.send(b);
                }
            }
            for e in &mut t.effects {
                let Some(x) = o.effect(e.id) else { continue };
                for c in 0..e.values.len().min(x.values.len()) {
                    if e.values[c] != x.values[c] {
                        moved.push((LineOf::Effect(e.id, c), e.values[c]));
                        e.values[c] = x.values[c];
                    }
                }
            }
            for (of, v) in moved {
                match self.engine.writing.iter_mut().find(|w| w.track == t.id && w.of == of) {
                    Some(w) => w.v = v,
                    None => self.engine.writing.push(Written::new(t, of, now, v)),
                }
            }
        }
    }

    /// Goes on writing at `now`. `held`: the mouse is still on the control.
    fn write_on(&mut self, now: f64, held: bool) {
        for mut w in std::mem::take(&mut self.engine.writing) {
            let Some(i) = self.doc.track_index(w.track) else { continue };
            let t = &mut self.doc.tracks[i];
            let again = now < w.last - 0.02;
            if again || self.line_mode == 1 && !held {
                *t.line_mut(w.of) = w.line(false);
                if again && (self.line_mode != 1 || held) {
                    // Repeated: from the start again, over what was just written.
                    w = Written::new(t, w.of, now, w.v);
                } else {
                    continue;
                }
            }
            if w.new.is_empty() || now - w.last > 0.03 {
                // A point only where it isn't straight on: 25 a second are plenty.
                w.new.push((now, w.v));
                thin(&mut w.new, w.from, now, if w.of == LineOf::Volume { 0.15 } else { 0.4 });
                w.last = now;
                *t.line_mut(w.of) = w.line(true);
            }
            self.engine.writing.push(w);
        }
    }

    /// Lets go of the lines: back to what was there before.
    fn end_lines(&mut self) {
        for w in std::mem::take(&mut self.engine.writing) {
            if let Some(i) = self.doc.track_index(w.track) {
                *self.doc.tracks[i].line_mut(w.of) = w.line(false);
            }
        }
    }

    // -- recording -----------------------------------------------------------------------

    /// What is recorded where: (track, input, channels).
    fn wanted(&mut self) -> Vec<(Id, String, usize)> {
        let ok = |t: &SoundTrack| !t.group && !t.locked;
        let mut on: Vec<usize> = (0..self.doc.tracks.len()).filter(|i| self.doc.tracks[*i].armed && ok(&self.doc.tracks[*i])).collect();
        if on.is_empty() {
            on = vec![if self.doc.tracks.get(self.track).is_some_and(ok) { self.track } else { self.doc.add_track("Voice", Kind::Voice) }];
        }
        let f = &self.forms;
        let (both, two) = (f.both, f.channels == 2);
        if (both || two) && on.len() == 1 {
            let next = on[0] + 1;
            let i = match self.doc.tracks.get(next) {
                Some(t) if ok(t) && t.sounds.iter().all(|s| s.end() <= self.playhead) => next,
                _ => self.doc.add_track(if both { "Computer" } else { "Voice" }, if both { Kind::Effects } else { Kind::Voice }),
            };
            on.push(i);
        }
        let f = &self.forms;
        on.iter()
            .enumerate()
            .map(|(k, i)| {
                let t = &self.doc.tracks[*i];
                let input = if both && k == 1 { COMPUTER.into() } else if t.input.is_empty() { f.input.clone() } else { t.input.clone() };
                (t.id, input, if two { 2 + (k % 2) } else { 1 - f.channels.min(1) })
            })
            .collect()
    }

    /// Starts recording on the tracks that are ready, or ends it.
    pub fn record(&mut self, another: Option<Id>) {
        if self.recording() || self.playing() {
            let was = self.recording();
            self.stop();
            if was {
                return;
            }
        }
        self.stop();
        let over = another.and_then(|id| self.doc.sound(id)).map(|s| (s.start, s.end()));
        let round = (self.forms.again || self.looped) && over.is_none();
        let part = over.or(self.range.filter(|_| self.forms.punch || round));
        if round && part.is_none() {
            self.said = "Pick the part to repeat first".into();
            return;
        }
        let at = part.map_or(self.playhead, |p| p.0);
        let mut want = self.wanted();
        if let Some((t, _)) = another.and_then(|id| self.doc.find(id)) {
            want.truncate(1);
            want[0].0 = self.doc.tracks[t].id;
        }
        self.engine.ear = None;
        let bits = [16, 24, 32][self.forms.record_bits.min(2)];
        let mut parts = Vec::new();
        if !self.engine.silent {
            let dir = synth::folder().join("Recordings");
            if let Err(e) = std::fs::create_dir_all(&dir) {
                self.said = format!("Can't make {}: {e}", dir.display());
                return;
            }
            for (track, input, channels) in &want {
                let computer = input == COMPUTER;
                let setup = Setup { input: input.clone(), gain: if computer { 0.0 } else { self.forms.gain }, channels: if computer { 0 } else { *channels }, hear: self.forms.listen && !computer, bits };
                let name = self.doc.track_index(*track).map_or("Voice".into(), |i| halos_audio::save::file_name(&self.doc.tracks[i].name));
                let path = (1..).map(|n| dir.join(format!("{name} {n}.wav"))).find(|p| !p.exists()).unwrap_or_default();
                let r = {
                    let p = self.player();
                    Recorder::open(setup, Some(p))
                };
                match r.and_then(|mut r| r.start(&path).map(|()| r)) {
                    Ok(rec) => parts.push(Part { track: *track, rec, place: None, wave: Vec::new() }),
                    Err(e) => {
                        for mut p in parts {
                            if let Ok(Some(r)) = p.rec.stop() {
                                let _ = std::fs::remove_file(r.path);
                            }
                        }
                        self.said = format!("Can't record: {e}");
                        return;
                    }
                }
            }
        }
        if self.forms.clean {
            for (t, input, _) in &want {
                if let Some(i) = self.doc.track_index(*t).filter(|_| input != COMPUTER) {
                    let t = &mut self.doc.tracks[i];
                    if t.kind == Kind::Voice && t.voice.noise == 0.0 {
                        t.voice.noise = 70.0;
                    }
                }
            }
        }
        // First what is before it, or a bar of clicks.
        let bar = if self.count_in { 240.0 / self.doc.tempo.max(20.0) as f64 } else { 0.0 };
        let before = if self.doc.tracks.iter().flat_map(|t| &t.sounds).any(|s| s.start < at) { (self.forms.lead as f64).min(at) } else { 0.0 };
        let from = at - bar.max(before);
        let clicks = if self.metronome { Some(f64::INFINITY) } else { self.count_in.then_some(at - 0.01) };
        self.roll(from, part.filter(|_| round), clicks, true);
        self.engine.taking = Some(Taking { parts, at, until: part.filter(|_| !round).map(|p| p.1), round: part.filter(|_| round).map(|p| p.1 - p.0), take_of: another, since: Instant::now() });
        self.said = "Recording…".into();
    }

    fn keep_taking(&mut self, now: f64) {
        let Some(t) = &mut self.engine.taking else { return };
        let early = t.since.elapsed() < Duration::from_millis(1200) && t.round.is_none_or(|r| now < t.at + r - 0.2);
        for p in &mut t.parts {
            let (_, first, more) = p.rec.so_far(p.wave.len());
            p.wave.extend(more);
            // Where the file starts, once the sound card says when things are heard.
            if let Some(first) = first.filter(|_| early || p.place.is_none()) {
                p.place = match self.engine.clock {
                    Some((since, at)) => Some(at + if first >= since { (first - since).as_secs_f64() } else { -(since - first).as_secs_f64() }),
                    None => self.engine.player.as_ref().map(|p| p.time_at(first)),
                };
            }
        }
        if t.until.is_some_and(|u| now > u + 0.15) {
            self.stop();
        }
    }

    fn end_taking(&mut self, mut t: Taking) {
        let mut done = Vec::new();
        for p in &mut t.parts {
            match p.rec.stop() {
                Ok(Some(r)) => done.push(Took { track: p.track, path: r.path, secs: r.secs, place: p.place.unwrap_or(t.at), at: t.at, until: t.until, round: t.round, take_of: t.take_of }),
                Ok(None) => self.said = "Nothing came from the microphone".into(),
                Err(e) => self.said = format!("The recording: {e}"),
            }
        }
        let mut n = 0;
        for d in done {
            n += self.keep_take(d) as usize;
        }
        if n > 0 {
            self.step = "Recorded".into();
        }
    }

    /// Puts a recording where it belongs. What was recorded before it is kept in the file.
    pub fn keep_take(&mut self, r: Took) -> bool {
        let start = r.at.max(r.place);
        let offset = start - r.place;
        let len = (r.secs - offset).min(r.until.map_or(f64::INFINITY, |u| u - start));
        if len < 0.1 {
            self.said = "Too short: nothing was kept".into();
            return false;
        }
        let Some(i) = self.doc.track_index(r.track) else { return false };
        let name = r.path.file_stem().map_or("Recording".into(), |n| n.to_string_lossy().into_owned());
        let media = self.add_media(&r.path, &name);
        let at_once = r.take_of.filter(|id| self.doc.sound(*id).is_some_and(|s| s.speed == 100.0 && !s.reverse));
        let (id, said) = if let Some(id) = at_once {
            self.doc.add_take(id, None, media, offset - (start - r.at));
            let n = self.doc.sound(id).map_or(0, |s| s.takes.len());
            (id, format!("Take {n} is used now"))
        } else {
            let whole = r.round.map_or(len, |r| r.min(len));
            let mut s = Sound::new(&name, media, start, whole);
            s.offset = offset;
            let id = s.id;
            self.doc.tracks[i].remove_part(start, start + whole, false);
            self.doc.tracks[i].sounds.push(s);
            self.doc.tracks[i].sort();
            let mut n = 1;
            if let Some(round) = r.round {
                // One that was stopped before its half isn't a take.
                while offset + n as f64 * round + round * 0.5 < r.secs {
                    self.doc.add_take(id, None, media, offset + n as f64 * round);
                    n += 1;
                }
            }
            (id, if n > 1 { format!("{n} takes") } else { format!("Recorded {len:.1} s") })
        };
        self.pick(i, Some(id));
        self.said = said;
        true
    }

    /// How loud the microphone is, while its window is open.
    fn hear_input(&mut self, ctx: &egui::Context, shown: bool) {
        let open = shown && self.window == Some(Window::Record) && !self.recording() && !self.engine.silent;
        if !open {
            self.engine.ear = None;
            self.engine.trial = None;
            return;
        }
        let setup = Setup { input: self.forms.input.clone(), gain: self.forms.gain, channels: 1, hear: self.forms.listen, bits: 24 };
        let same = self.engine.ear.as_ref().is_some_and(|e| (&e.setup.input, e.setup.hear) == (&setup.input, setup.hear));
        if !same {
            self.engine.ear = None;
            let input = setup.input.clone();
            let hear = setup.hear;
            let r = {
                let p = self.player();
                if hear { p.open().and_then(|()| Recorder::open(setup, Some(p))) } else { Recorder::open(setup, Some(p)) }
            };
            match r {
                Ok(r) => {
                    self.engine.ear = Some(r);
                    self.engine.ear_error.clear();
                }
                Err(e) => {
                    // Not tried again every frame.
                    if self.engine.ear_error != e {
                        self.engine.ear_error = e;
                    }
                    let _ = input;
                    return;
                }
            }
        }
        let gain = self.forms.gain;
        if let Some(e) = &mut self.engine.ear {
            if e.setup.gain != gain {
                e.gain(gain);
            }
            let (l, over) = e.level();
            // Falls slowly, so it can be read.
            let was = self.engine.ear_level.0;
            self.engine.ear_level = ([l[0].max(was[0] * 0.88), l[1].max(was[1] * 0.88)], over);
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if self.engine.trial.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
            self.engine.trial = None;
            if let Some(Ok(Some(r))) = self.engine.ear.as_mut().map(|e| e.stop()) {
                self.listen("microphone", move |_| {
                    let p = store().media_now(&r.path.to_string_lossy());
                    let _ = std::fs::remove_file(&r.path);
                    p
                });
            }
        }
    }

    /// Records five seconds and plays them back.
    pub fn try_microphone(&mut self) {
        let path = std::env::temp_dir().join(format!("halos-microphone-{}.wav", Id::new().0));
        match self.engine.ear.as_mut().map(|e| e.start(&path)) {
            Some(Ok(())) => {
                self.engine.trial = Some(Instant::now());
                self.said = "Say something: five seconds…".into();
            }
            Some(Err(e)) => self.said = e,
            None => self.said = "There is no microphone".into(),
        }
    }

    /// How far the microphone's test is (0 to 1).
    pub fn trial(&self) -> Option<f32> {
        self.engine.trial.map(|t| (t.elapsed().as_secs_f32() / 5.0).min(1.0))
    }

    // -- steps -------------------------------------------------------------------------

    pub fn undo(&mut self) {
        self.keep_now();
        match self.engine.steps.undo() {
            Some((name, e)) => self.go_back(e, format!("Undid: {name}")),
            None => self.said = "Nothing to undo".into(),
        }
    }

    pub fn redo(&mut self) {
        match self.engine.steps.redo() {
            Some((name, e)) => self.go_back(e, format!("Did again: {name}")),
            None => self.said = "Nothing to redo".into(),
        }
    }

    pub fn go_to_step(&mut self, k: usize) {
        self.keep_now();
        if let Some(e) = self.engine.steps.go(k) {
            self.go_back(e, String::new());
        }
    }

    pub fn keep_now(&mut self) {
        if self.engine.seen.is_none() {
            self.engine.seen = Some(Arc::new(self.doc.clone()));
        }
        let name = std::mem::take(&mut self.step);
        self.engine.steps.keep(&self.doc, &name);
        self.engine.unkept = false;
    }

    fn go_back(&mut self, e: SoundEdit, said: String) {
        self.doc = e;
        self.engine.seen = Some(Arc::new(self.doc.clone()));
        self.engine.changed = Instant::now();
        self.dirty = true;
        self.said = said;
        self.tidy();
        if self.playing() {
            self.send();
        }
    }

    // -- what the panels show --------------------------------------------------------------

    /// Measures the mix once it hasn't changed for a moment. The panel shows the last
    /// numbers until then.
    pub fn measure_soon(&mut self) {
        let Some(seen) = self.engine.seen.clone() else { return };
        if self.playing() || self.doc.tracks.iter().all(|t| t.sounds.is_empty()) || self.engine.measured.as_ref().is_some_and(|m| Arc::ptr_eq(&m.of, &seen)) {
            return;
        }
        let same = |a: &SoundEdit, b: &SoundEdit| a.tracks == b.tracks && a.master == b.master && a.buses == b.buses && a.crossfade == b.crossfade;
        if let Some(m) = self.engine.measured.as_mut().filter(|m| same(&m.of, &seen)) {
            // Only markers, words or names: nothing to hear.
            m.of = seen;
            return;
        }
        if self.engine.jobs.iter().any(|j| j.name == "Measure" && self.engine.changed.elapsed() > Duration::from_millis(500)) {
            return;
        }
        let wait = Duration::from_millis(500).saturating_sub(self.engine.changed.elapsed());
        if !wait.is_zero() {
            for j in self.engine.jobs.iter().filter(|j| j.name == "Measure") {
                j.work.stop();
            }
            if let Some(c) = &self.engine.ctx {
                c.request_repaint_after(wait);
            }
            return;
        }
        let files = self.files();
        self.start("Measure", true, move |w| {
            let inner = Work::default();
            let (mut m, mut l) = (measure::Meter::default(), halos_audio::pcm::Listen::default());
            let r = measure::render(&seen, &files, None, &inner, |x| {
                m.hear(x);
                l.hear(x);
                w.at(inner.progress.get() as f64 * 0.8)
            });
            // Measured again only when something changes, also when it can't be.
            let numbers = m.done();
            let problems = r.and_then(|()| measure::problems(&seen, &files, Some(&numbers), w));
            if w.at(0.95).is_err() {
                return Err("Stopped".into());
            }
            let tone = l.done().tone;
            Ok(Box::new(move |p| {
                p.engine.measured = Some(Measured { of: seen, numbers, tone, problems: problems.unwrap_or_default() });
                Ok(String::new())
            }))
        });
    }

    /// Finds how a sound is sung, for the Pitch panel.
    pub fn sing(&mut self, id: Id) {
        let Some(s) = self.doc.sound(id).cloned() else { return };
        let key = (s.media, s.offset, s.len * s.rate());
        if self.engine.sung.as_ref().is_some_and(|x| x.sound == id && x.key == key) || self.engine.jobs.iter().any(|j| j.name == "Notes") {
            return;
        }
        let Ok(p) = self.pcm(s.media) else { return };
        self.start("Notes", true, move |_| {
            let curve = deeds::curve_of(&s, &p);
            let notes = halos_audio::pitch::notes(&curve, s.offset);
            Ok(Box::new(move |p| {
                p.engine.sung = Some(Sung { sound: id, key, curve, notes });
                Ok(String::new())
            }))
        });
    }

    /// A picture by pitch of a stretch of a file, `2^level` seconds long; made in the
    /// background.
    pub fn tile(&mut self, media: Id, p: &Arc<Pcm>, level: i32, at: i64, color: egui::Color32) -> Option<egui::TextureId> {
        self.engine.beat += 1;
        let key: Tile = (media, level, at, u32::from_le_bytes(color.to_array()));
        let beat = self.engine.beat;
        if let Some((t, used)) = self.engine.tiles.get_mut(&key) {
            *used = beat;
            return t.as_ref().map(|t| t.id());
        }
        if self.engine.jobs.iter().filter(|j| j.name.starts_with("Picture")).count() >= 3 {
            return None;
        }
        // About 24 MB of pictures at most: the ones not looked at go first.
        while self.engine.tiles.len() > 90 {
            let Some(old) = self.engine.tiles.iter().filter(|t| t.1.0.is_some()).min_by_key(|t| t.1.1).map(|t| *t.0) else { break };
            self.engine.tiles.remove(&old);
        }
        self.engine.tiles.insert(key, (None, beat));
        let (p, ctx) = (p.clone(), self.engine.ctx.clone());
        self.start(&format!("Picture {key:?}"), true, move |_| {
            const W: usize = 512;
            const H: usize = 128;
            let secs = 2f64.powi(level);
            let v = spectrum::picture(&p, at as f64 * secs, (at + 1) as f64 * secs, W, H);
            let dark = egui::Color32::from_gray(13);
            let ramp: Vec<egui::Color32> = (0..256).map(|i| { let v = i as f32 / 255.0; if v < 0.6 { crate::theme::mix(dark, color, v / 0.6) } else { crate::theme::mix(color, egui::Color32::from_rgb(255, 246, 224), (v - 0.6) / 0.4) } }).collect();
            let img = egui::ColorImage::new([W, H], v.into_iter().map(|v| ramp[v as usize]).collect());
            let tex = ctx.map(|c| c.load_texture("pitches", img, egui::TextureOptions::LINEAR));
            Ok(Box::new(move |p| {
                if let Some(t) = p.engine.tiles.get_mut(&key) {
                    t.0 = tex;
                }
                Ok(String::new())
            }))
        });
        None
    }

    pub fn drop_pictures(&mut self) {
        self.engine.tiles.clear();
    }

    /// The small wave of something in the library; made the first time it is seen.
    pub fn look(&mut self, item: usize) -> bool {
        let it = &synth::ITEMS[item];
        if self.engine.looks.contains_key(it.name) {
            return true;
        }
        if !self.engine.jobs.iter().any(|j| j.name == "Look") && !self.playing() {
            self.start("Look", true, move |_| {
                let x = synth::render(item, &synth::Wish::default());
                let look = small(&x);
                let secs = x.len() as f64 / 48000.0;
                Ok(Box::new(move |p| {
                    p.engine.looks.insert(synth::ITEMS[item].name.into(), (look, secs));
                    Ok(String::new())
                }))
            });
        }
        false
    }

    /// Looks through the user's folders for sounds.
    pub fn find_mine(&mut self) {
        if self.engine.mine.is_some() || self.engine.jobs.iter().any(|j| j.name == "My sounds") {
            return;
        }
        let (folders, files) = (self.engine.shelf.folders.clone(), self.engine.shelf.mine.clone());
        self.start("My sounds", true, move |w| {
            let mut out: Vec<PathBuf> = files.iter().map(PathBuf::from).filter(|p| p.is_file()).collect();
            for f in &folders {
                walk(Path::new(f), 5, w, &mut out)?;
            }
            Ok(Box::new(move |p| {
                p.engine.mine = Some(out);
                Ok(String::new())
            }))
        });
    }

    /// Who can read a text out loud; asked for once.
    pub fn find_speakers(&mut self) {
        if self.engine.speakers.is_none() && !self.engine.jobs.iter().any(|j| j.name == "Speakers") {
            self.start("Speakers", true, |_| {
                let all = speech::speakers();
                Ok(Box::new(move |p| {
                    p.engine.speakers = Some(all);
                    Ok(String::new())
                }))
            });
        }
    }

    pub fn save_shelf(&mut self) {
        if let Err(e) = self.engine.shelf.save() {
            self.said = e;
        }
    }

    /// What the computer has to record from and play on, asked for when a list opens.
    pub fn devices(&mut self) {
        if !self.engine.silent {
            self.engine.inputs = halos_audio::record::inputs();
            self.engine.outputs = halos_audio::player::outputs();
        }
    }

    pub fn use_output(&mut self, name: &str) {
        self.engine.shelf.output = name.into();
        if let Some(p) = &mut self.engine.player {
            p.use_device(name);
        }
        self.save_shelf();
    }

    /// Something of this page is moving: a panel over the tracks may want to be measured.
    pub fn wants_measure(&self) -> bool {
        matches!(self.panel, Some(Panel::Mixer | Panel::Measure))
    }
}

/// Sounds in a folder and the ones in it.
fn walk(dir: &Path, deep: usize, w: &Work, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let Ok(list) = std::fs::read_dir(dir) else { return Ok(()) };
    let mut list: Vec<PathBuf> = list.flatten().map(|e| e.path()).collect();
    list.sort();
    for p in list {
        w.at(0.5)?;
        if out.len() >= 3000 {
            break;
        }
        if p.is_dir() {
            if deep > 0 {
                walk(&p, deep - 1, w, out)?;
            }
        } else if super::media::kind_of(&p) == Some(MediaKind::Audio) && !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(())
}

/// The power of every bin of pieces of `size` samples as `n` places from 20 Hz to 20 kHz,
/// 0 to 1 for the loudest `top` decibels down to 72 below that. Tilted, as ears hear it.
pub fn spread(power: &[f32], size: usize, n: usize, top: f32) -> Vec<f32> {
    let bin = |i: f32| 20.0 * 1000f32.powf(i / (n.max(2) - 1) as f32) * size as f32 / 48000.0;
    (0..n)
        .map(|i| {
            let (a, b) = (bin(i as f32 - 0.5), bin(i as f32 + 0.5));
            let k = (a as usize).min(power.len().saturating_sub(2));
            let v = if b - a < 1.0 {
                // Between two bins at the low end.
                let m = bin(i as f32).min((power.len() - 1) as f32);
                let k = (m as usize).min(power.len() - 2);
                power[k] + (power[k + 1] - power[k]) * (m - k as f32)
            } else {
                power[k..(b as usize + 1).min(power.len()).max(k + 1)].iter().fold(0.0f32, |m, v| m.max(*v))
            };
            let tilt = 3.0 * (bin(i as f32) * 48000.0 / size as f32 / 1000.0).log2();
            ((10.0 * v.max(1e-14).log10() + tilt + 72.0 - top) / 72.0).clamp(0.0, 1.0)
        })
        .collect()
}

/// A sound's peaks in 200 steps.
pub fn small(x: &[S]) -> Vec<f32> {
    x.chunks(x.len().div_ceil(200).max(1)).map(|c| c.iter().flatten().fold(0.0f32, |m, v| m.max(v.abs()))).collect()
}

/// Leaves out the points between `a` and `b` that lie on the way from one to the next.
fn thin(line: &mut Vec<(f64, f32)>, a: f64, b: f64, off: f32) {
    let mut i = 1;
    while i + 1 < line.len() {
        let (p, q, r) = (line[i - 1], line[i], line[i + 1]);
        let on = p.1 + (r.1 - p.1) * ((q.0 - p.0) / (r.0 - p.0).max(1e-9)) as f32;
        if q.0 >= a - 1e-6 && q.0 <= b && r.0 <= b + 1e-6 && (on - q.1).abs() < off && r.0 - p.0 < 4.0 {
            line.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Runs the page's work to its end (tests).
#[cfg(test)]
pub fn wait(ed: &mut Editor, ctx: &egui::Context) {
    let since = Instant::now();
    loop {
        tick(ctx, ed, true);
        if ed.audio_page.engine.jobs.is_empty() {
            return;
        }
        assert!(since.elapsed() < Duration::from_secs(60), "{:?} never ends", ed.audio_page.engine.jobs.iter().map(|j| &j.name).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(5));
    }
}
