//! The Rotoscope tool: draw roughly around somebody, and the outline fits itself to them and
//! follows them through the clip. Its circles can be moved by hand in any frame, before and
//! after. The work itself is `halos_agent::roto_tools`, the same the AI tools use.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Stroke};
use egui_phosphor::regular as icon;
use halos_agent::roto_tools::{self, Watch, source_frame};
use halos_core::roto::{Outline, Roto};
use halos_core::{Clip, ClipSource, Edit, Frame, Id, Mask, MediaKind, TrackKind};

use crate::app::Editor;
use crate::panels::canvas::{self, Xf};
use crate::theme;

/// The color of masks on the picture.
const LINE: Color32 = Color32::from_rgb(255, 214, 10);
/// How close (screen pixels) the pointer must be to take a circle or the line.
const GRAB: f32 = 8.0;
/// How far apart points are when the outline is drawn in one go.
const STRIDE: f32 = 9.0;

/// An outline being drawn.
struct Draft {
    clip: Id,
    frame: Frame,
    points: Vec<[f32; 2]>,
    /// Points there were when the button went down.
    from: usize,
}

/// A circle being pulled.
struct Drag {
    clip: Id,
    mask: Id,
    frame: Frame,
    circle: u32,
    /// Where it started, in the clip's pixels.
    start: [f32; 2],
    /// The rotoscope as it was then: every move is made from it anew.
    was: Roto,
    /// Changing the softness instead.
    soft: Option<f32>,
    key: u64,
}

/// The subject being followed, in the background.
struct Job {
    work: halos_audio::measure::Work,
    watch: Arc<Watch>,
    done: std::sync::mpsc::Receiver<Result<halos_agent::sound_tools::After, String>>,
    /// When the first outline came, for the time left.
    first: Option<(Instant, usize)>,
    hidden: bool,
}

impl Drop for Job {
    fn drop(&mut self) {
        // The engine is a program of its own: it mustn't go on for nobody.
        self.work.stop();
    }
}

pub struct State {
    draft: Option<Draft>,
    drag: Option<Drag>,
    job: Option<Job>,
    /// Look at every second frame only.
    fast: bool,
    /// Place in [`DETAIL`].
    detail: usize,
    /// How many frames around follow a correction.
    reach: Frame,
    /// Drawing anew in a frame of a rotoscope that is there already.
    again: bool,
    /// The circle the right-click menu is for.
    menu: Option<u32>,
}

const DETAIL: [(&str, f32); 3] = [("Loose", 0.5), ("Normal", 1.0), ("Fine", 2.0)];

impl Default for State {
    fn default() -> Self {
        Self { draft: None, drag: None, job: None, fast: false, detail: 1, reach: roto_tools::REACH, again: false, menu: None }
    }
}

impl State {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Forgets what was being drawn.
    pub fn rest(&mut self) {
        (self.draft, self.drag, self.again) = (None, None, false);
    }

    /// Esc: gives up the outline being drawn. False if there is none.
    pub fn cancel(&mut self) -> bool {
        let any = self.draft.is_some() || self.again;
        self.rest();
        any
    }
}

/// The selected picture or video under the playhead, its frame there, and the rotoscope of
/// it that is worked on.
struct Target {
    clip: Clip,
    rel: Frame,
    frame: Frame,
    mask: Option<Id>,
}

impl Target {
    fn of(ed: &Editor) -> Option<Self> {
        let (clip, rel) = canvas::editable_selected(ed)?;
        let ClipSource::Media(id) = clip.source else { return None };
        ed.project.media(id).filter(|m| m.kind != MediaKind::Audio)?;
        let is = |m: &&Mask| m.roto.is_some();
        let picked = ed.picked_mask().map(|(_, m)| m);
        let mask = clip.masks.iter().filter(is).find(|m| Some(m.id) == picked).or(clip.masks.iter().find(is)).map(|m| m.id);
        Some(Self { rel, frame: source_frame(&clip, clip.start + rel), mask, clip })
    }

    fn roto(&self) -> Option<&Roto> {
        self.clip.masks.iter().find(|m| Some(m.id) == self.mask)?.roto.as_ref()
    }

    fn outline(&self) -> Option<Arc<Outline>> {
        self.roto()?.at(self.clip.source_time((self.clip.start + self.rel) as f64))
    }
}

/// With the tool taken in hand, there should be something to work on: the picture of the
/// selected sound, or else the topmost picture under the playhead.
pub fn pick_clip(ed: &mut Editor) {
    if Target::of(ed).is_some() {
        return;
    }
    let at = ed.playhead_frame();
    let link = ed.single_selected().and_then(|id| ed.seq().find_clip(id)).and_then(|(_, c)| c.link);
    let video = |c: &&Clip| c.contains(at) && matches!(c.source, ClipSource::Media(id) if ed.project.media(id).is_some_and(|m| m.kind != MediaKind::Audio));
    let all: Vec<&Clip> = ed.seq().tracks.iter().rev().filter(|t| t.kind == TrackKind::Video && t.enabled && !t.locked).flat_map(|t| &t.clips).filter(video).collect();
    let found = all.iter().find(|c| link.is_some() && c.link == link).or(all.first().filter(|_| ed.selection.is_empty())).map(|c| c.id);
    if let Some(id) = found {
        ed.select_only(id);
    }
}

/// Puts a changed rotoscope into its clip, as one step with others of the same `key`.
fn put(ed: &mut Editor, mut clip: Clip, mask: Id, roto: Roto, key: u64) {
    if let Some(m) = clip.masks.iter_mut().find(|m| m.id == mask) {
        m.roto = Some(roto);
        ed.edit_merging(Edit::ReplaceClip { clip }, Some(key));
    }
}

/// The outline's circle under `pos`.
fn circle_at(o: &Outline, xf: Xf, pos: Pos2) -> Option<u32> {
    let near = |p: [f32; 2]| xf.to_screen(p).distance(pos);
    o.rings.iter().flatten().filter(|d| near(d.pos) <= GRAB).min_by(|a, b| near(a.pos).total_cmp(&near(b.pos))).map(|d| d.id)
}

/// Is `pos` on the line of a mask's rotoscope?
pub fn on_line(clip: &Clip, m: &Mask, rel: f32, xf: Xf, pos: Pos2) -> bool {
    let o = m.roto.as_ref().and_then(|r| r.at(clip.source_time(clip.start as f64 + rel as f64)));
    o.and_then(|o| o.nearest(xf.to_layer(pos))).is_some_and(|n| n.3 * xf.k <= GRAB)
}

/// Presses, drags and releases on the picture with the Rotoscope tool.
pub fn interact(ui: &mut egui::Ui, ed: &mut Editor, frame: Rect, resp: &egui::Response) {
    let (pressed, released, mods, pointer) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_released(), i.modifiers, i.pointer.interact_pos()));
    if pressed && resp.hovered() && ed.selection.is_empty() {
        pick_clip(ed);
    }
    let Some(t) = Target::of(ed) else {
        ed.roto.rest();
        if pressed && resp.hovered() {
            ed.status = "Select a picture or video clip at the playhead first".into();
        }
        return;
    };
    let xf = canvas::layer_xf(ed, frame, &t.clip, t.rel as f32);
    // Another picture or clip: what was begun doesn't belong there.
    if ed.roto.draft.as_ref().is_some_and(|d| d.clip != t.clip.id || d.frame != t.frame) {
        ed.roto.draft = None;
    }
    let keys = !ui.ctx().egui_wants_keyboard_input();
    if keys && ed.roto.draft.is_some() {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            finish(ed, &t);
            return;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
            && let Some(d) = &mut ed.roto.draft
        {
            d.points.pop();
        }
    }
    let drawing = t.mask.is_none() || ed.roto.again;
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if pressed && resp.hovered() && let Some(pos) = pointer {
        if ed.roto.busy() {
            ed.status = "Wait until the subject is followed".into();
        } else if drawing {
            let q = xf.to_layer(pos);
            let d = ed.roto.draft.get_or_insert_with(|| Draft { clip: t.clip.id, frame: t.frame, points: Vec::new(), from: 0 });
            if d.points.len() >= 3 && xf.to_screen(d.points[0]).distance(pos) <= GRAB {
                finish(ed, &t);
                return;
            }
            d.from = d.points.len();
            d.points.push(q);
        } else if let (Some(mask), Some(roto), Some(o)) = (t.mask, t.roto(), t.outline()) {
            ed.selected_mask = Some((t.clip.id, mask));
            let key = canvas::fresh_key(ui);
            let mut roto = roto.clone();
            let circle = circle_at(&o, xf, pos).or_else(|| {
                // On the line: a new circle, at once under the pointer.
                let (ring, i, u, _) = o.nearest(xf.to_layer(pos)).filter(|n| n.3 * xf.k <= GRAB)?;
                let id = roto.insert(t.frame, ring, i, u, ed.roto.reach)?;
                put(ed, t.clip.clone(), mask, roto.clone(), key);
                Some(id)
            });
            if let Some(circle) = circle {
                let soft = roto.at(t.frame as f64).and_then(|o| o.find(circle).map(|d| d.soft)).filter(|_| mods.alt);
                ed.roto.drag = Some(Drag { clip: t.clip.id, mask, frame: t.frame, circle, start: xf.to_layer(pos), was: roto, soft, key });
            }
        }
    }
    if let (true, Some(pos)) = (resp.dragged_by(egui::PointerButton::Primary), pointer) {
        if let Some(d) = &mut ed.roto.draft {
            // Drawing in one go.
            if d.points.last().is_none_or(|p| xf.to_screen(*p).distance(pos) >= STRIDE) {
                d.points.push(xf.to_layer(pos));
            }
        }
        if let Some(d) = ed.roto.drag.as_ref().filter(|d| d.clip == t.clip.id && d.frame == t.frame) {
            let q = xf.to_layer(pos);
            let by = [q[0] - d.start[0], q[1] - d.start[1]];
            let mut r = d.was.clone();
            match d.soft {
                Some(s) => r.soften(d.frame, d.circle, (s + (by[0] - by[1]) * 0.5).clamp(0.0, 400.0), ed.roto.reach),
                None => r.shift(d.frame, d.circle, by, if mods.shift { 4 } else { 0 }, ed.roto.reach),
            }
            let (mask, key) = (d.mask, d.key);
            put(ed, t.clip.clone(), mask, r, key);
        }
    }
    if released {
        ed.roto.drag = None;
        // Drawn in one go: letting go closes it.
        if ed.roto.draft.as_ref().is_some_and(|d| d.points.len() >= d.from + 8) {
            finish(ed, &t);
        }
    }
    menu(ui, ed, &t, xf, resp, pointer);
}

fn menu(ui: &egui::Ui, ed: &mut Editor, t: &Target, xf: Xf, resp: &egui::Response, pointer: Option<Pos2>) {
    let (Some(mask), Some(o)) = (t.mask, t.outline()) else { return };
    if ed.roto.busy() {
        return;
    }
    if resp.secondary_clicked() {
        ed.roto.menu = pointer.and_then(|p| circle_at(&o, xf, p));
    }
    let key = canvas::fresh_key(ui);
    egui::Popup::context_menu(resp).show(|ui| {
        let change = |ed: &mut Editor, f: &dyn Fn(&mut Roto, Frame)| {
            if let Some(mut r) = t.roto().cloned() {
                f(&mut r, ed.roto.reach);
                put(ed, t.clip.clone(), mask, r, key);
            }
        };
        if let Some(id) = ed.roto.menu {
            if ui.button("Delete Circle").clicked() {
                change(ed, &|r, reach| r.remove(t.frame, id, reach));
            }
            ui.separator();
        }
        if ui.button("Draw Again Here").clicked() {
            ed.roto.again = true;
        }
        if ui.button("Not in This Frame").clicked() {
            change(ed, &|r, _| r.redraw(t.frame, &[]));
        }
        ui.separator();
        if ui.button("Delete Rotoscope").clicked() {
            let mut clip = t.clip.clone();
            clip.masks.retain(|m| m.id != mask);
            ed.edit(Edit::ReplaceClip { clip });
        }
    });
}

/// Closes the outline being drawn.
fn finish(ed: &mut Editor, t: &Target) {
    let Some(d) = ed.roto.draft.take() else { return };
    if d.points.len() < 3 {
        ed.status = "Go all the way around the subject".into();
        return;
    }
    let mut clip = t.clip.clone();
    let id = match clip.masks.iter_mut().find(|m| Some(m.id) == t.mask && ed.roto.again) {
        Some(m) => {
            m.roto.get_or_insert_default().redraw(d.frame, &[d.points]);
            m.id
        }
        None => {
            let mut m = Mask::new(format!("Rotoscope {}", clip.masks.iter().filter(|m| m.roto.is_some()).count() + 1));
            m.roto = Some(Roto::drawn(d.frame, &d.points));
            let id = m.id;
            clip.masks.push(m);
            id
        }
    };
    ed.roto.again = false;
    ed.selected_mask = Some((clip.id, id));
    ed.edit(Edit::ReplaceClip { clip });
    ed.status = "Now Track: the outline fits itself to the subject and follows it".into();
}

/// The outline, its circles, and the bar with what to do next, over the picture.
pub fn overlay(ui: &mut egui::Ui, ed: &mut Editor, p: &egui::Painter, frame: Rect, area: Rect) {
    let t = Target::of(ed);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    if let Some(t) = &t {
        let xf = canvas::layer_xf(ed, frame, &t.clip, t.rel as f32);
        if let Some(o) = t.outline() {
            let invert = t.clip.masks.iter().any(|m| Some(m.id) == t.mask && m.invert);
            if !ed.roto.again {
                canvas::dim(p, &o, xf, invert, frame);
            }
            draw(p, &o, xf, if ed.roto.again { 0.35 } else { 1.0 }, pointer.filter(|_| ed.roto.drag.is_none()), ed.roto.drag.as_ref().map(|d| d.circle));
        }
        if let Some(d) = &ed.roto.draft {
            let pts: Vec<Pos2> = d.points.iter().map(|q| xf.to_screen(*q)).collect();
            p.add(egui::Shape::line(pts.clone(), Stroke::new(1.5, LINE)));
            if let (Some(a), Some(b)) = (pts.last(), pointer.filter(|q| frame.expand(20.0).contains(*q))) {
                p.line_segment([*a, b], Stroke::new(1.0, LINE.gamma_multiply(0.5)));
            }
            for (i, q) in pts.iter().enumerate() {
                circle(p, *q, if i == 0 { 5.0 } else { 3.0 }, 1.0, i == 0);
            }
        }
    }
    if ed.export.is_none() {
        bar(ui, ed, t, frame, area);
    }
}

fn circle(p: &egui::Painter, c: Pos2, r: f32, strength: f32, full: bool) {
    p.circle_stroke(c, r + 1.0, Stroke::new(1.0, Color32::from_black_alpha((140.0 * strength) as u8)));
    p.circle(c, r, if full { LINE } else { Color32::from_black_alpha(60) }, Stroke::new(1.5, LINE.gamma_multiply(strength)));
}

/// The line and its circles; the wider a circle, the softer the edge there.
fn draw(p: &egui::Painter, o: &Outline, xf: Xf, strength: f32, pointer: Option<Pos2>, held: Option<u32>) {
    for r in &o.rings {
        let pts = halos_core::roto::line(r, 4.0 / xf.k.max(1e-3)).into_iter().map(|(q, _)| xf.to_screen(q)).collect();
        p.add(egui::Shape::closed_line(pts, Stroke::new(1.5, LINE.gamma_multiply(strength))));
    }
    let hot = held.or_else(|| circle_at(o, xf, pointer?));
    for d in o.rings.iter().flatten() {
        let c = xf.to_screen(d.pos);
        if p.clip_rect().expand(10.0).contains(c) {
            circle(p, c, 2.8 + (d.soft * xf.k * 0.5).min(30.0) + if hot == Some(d.id) { 1.5 } else { 0.0 }, strength, hot == Some(d.id));
        }
    }
}

/// The line alone, with another tool in hand.
pub fn thin(p: &egui::Painter, clip: &Clip, m: &Mask, rel: f32, xf: Xf, stroke: Stroke) {
    for r in m.roto.as_ref().and_then(|r| r.at(clip.source_time(clip.start as f64 + rel as f64))).iter().flat_map(|o| &o.rings) {
        p.add(egui::Shape::closed_line(halos_core::roto::line(r, 4.0 / xf.k.max(1e-3)).into_iter().map(|(q, _)| xf.to_screen(q)).collect(), stroke));
    }
}

/// What is asked of the work.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    /// Fit the outline in this frame only.
    Fit,
    /// The whole clip.
    All,
    Forward,
    Backward,
}

fn strong(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(text).color(theme::ON_INK)).fill(theme::ON))
}

fn ask_buttons(ui: &mut egui::Ui, followed: bool, still: bool) -> Option<Ask> {
    let mut ask = None;
    if still {
        if strong(ui, "Fit").on_hover_text("Fits the outline to the subject").clicked() {
            ask = Some(Ask::Fit);
        }
    } else if !followed {
        if ui.button("Fit").on_hover_text("Fits the outline to the subject in this frame, to check it first").clicked() {
            ask = Some(Ask::Fit);
        }
        if strong(ui, "Track").on_hover_text("Follows the subject through the whole clip").clicked() {
            ask = Some(Ask::All);
        }
    } else {
        if ui.button(icon::CARET_LEFT).on_hover_text("Track backward from this frame").clicked() {
            ask = Some(Ask::Backward);
        }
        if strong(ui, "Track from Here").on_hover_text("Follows the subject again from this frame on, starting with the outline as it is now").clicked() {
            ask = Some(Ask::Forward);
        }
    }
    ask
}

/// A small bar at the bottom of the picture: what to do next.
fn bar(ui: &mut egui::Ui, ed: &mut Editor, t: Option<Target>, frame: Rect, area: Rect) {
    let at = egui::pos2(frame.center().x, frame.bottom().min(area.bottom()) - 10.0);
    let style = egui::Frame::new().fill(theme::PANEL.gamma_multiply(0.94)).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 5));
    let mut ask = None;
    egui::Area::new(egui::Id::unique("roto_bar")).order(egui::Order::Middle).pivot(Align2::CENTER_BOTTOM).fixed_pos(at).constrain_to(area).show(ui.ctx(), |ui| {
        style.show(ui, |ui| {
            ui.horizontal(|ui| {
                let hint = |ui: &mut egui::Ui, s: &str| ui.add(egui::Label::new(RichText::new(s).size(12.0).color(theme::TEXT)).wrap_mode(egui::TextWrapMode::Extend));
                // First of all: nobody should draw an outline before knowing.
                if ed.roto.job.is_none() && crate::encore::left(halos_encore::Part::Rotoscope) > 0 {
                    ui.set_width(270.0);
                    crate::encore::offer(ui, halos_encore::Part::Rotoscope, "Download Rotoscope");
                    return;
                }
                let Some(t) = &t else {
                    hint(ui, "Select a clip at the playhead");
                    return;
                };
                if let Some(j) = &mut ed.roto.job {
                    ui.add(egui::ProgressBar::new(j.work.progress.get() as f32).desired_width(120.0).desired_height(6.0));
                    if ui.small_button("Show").clicked() {
                        j.hidden = false;
                    }
                } else if ed.roto.draft.is_some() {
                    hint(ui, "Go around, back to the first circle");
                } else if t.mask.is_none() || ed.roto.again {
                    hint(ui, "Draw around the subject");
                    if ed.roto.again && ui.small_button("Cancel").clicked() {
                        ed.roto.again = false;
                    }
                } else {
                    let still = is_still(ed, &t.clip);
                    ask = ask_buttons(ui, t.roto().is_some_and(|r| r.followed()), still);
                }
            });
        });
    });
    if let (Some(ask), Some(t)) = (ask, t) {
        start(ui.ctx(), ed, t.clip.id, t.mask, ask);
    }
}

fn is_still(ed: &Editor, c: &Clip) -> bool {
    c.freeze || !matches!(c.source, ClipSource::Media(id) if ed.project.media(id).is_some_and(|m| m.kind == MediaKind::Video))
}

/// Starts the work. The button it was asked with names the download.
fn start(ctx: &egui::Context, ed: &mut Editor, clip: Id, mask: Option<Id>, ask: Ask) {
    if ed.roto.busy() {
        return;
    }
    ed.playing = false;
    let mut args = serde_json::json!({ "clip": clip, "mask": mask, "at": ed.playhead_frame(), "fast": ed.roto.fast, "detail": DETAIL[ed.roto.detail].1, "download": true });
    match ask {
        Ask::Fit => args["only_this_frame"] = true.into(),
        Ask::All => args["direction"] = "both".into(),
        Ask::Forward => args["direction"] = "forward".into(),
        Ask::Backward => args["direction"] = "backward".into(),
    }
    let (slow, watch) = match roto_tools::begin(&mut crate::agent::Live { ed, ctx }, &args) {
        Ok(s) => s,
        Err(e) => {
            ed.status = e;
            return;
        }
    };
    let work = halos_audio::measure::Work::default();
    let (tx, done) = std::sync::mpsc::channel();
    let (w, c) = (work.clone(), ctx.clone());
    let started = std::thread::Builder::new().name("halos-roto".into()).spawn(move || {
        let _ = tx.send((slow.run)(&w));
        c.request_repaint();
    });
    match started {
        Ok(_) => ed.roto.job = Some(Job { work, watch, done, first: None, hidden: false }),
        Err(e) => ed.status = e.to_string(),
    }
}

fn left(secs: f64) -> String {
    match secs {
        s if s < 8.0 => "a few seconds left".into(),
        s if s < 55.0 => format!("about {} seconds left", (s / 10.0).ceil() as u32 * 10),
        s if s < 90.0 => "about a minute left".into(),
        s => format!("about {} minutes left", (s / 60.0).round() as u32),
    }
}

/// Call every frame: the window that shows how far it is, and what to do when it is done.
pub fn poll(ed: &mut Editor, ctx: &egui::Context) {
    let Some(job) = &mut ed.roto.job else { return };
    match job.done.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            // Often enough for the bar to move.
            ctx.request_repaint_after(Duration::from_millis(250));
            if !job.hidden {
                window(job, ctx);
            }
        }
        r => {
            let kept = job.watch.enough.load(Ordering::Acquire);
            let r = r.unwrap_or_else(|_| Err("It stopped unexpectedly".into()));
            ed.roto.job = None;
            ed.status = match r.and_then(|after| after(&mut crate::agent::Live { ed, ctx })) {
                Ok(v) => {
                    let n = v["pictures"].as_u64().unwrap_or(0);
                    let away = v["not_in_the_picture_at"].as_array().map_or(0, Vec::len);
                    match n {
                        1 => "Outline fitted. Pull its circles, or Track".into(),
                        _ if away > 0 => format!("Tracked {n} frames; not seen in {away} of them"),
                        _ if kept => format!("Kept the {n} frames tracked so far"),
                        _ => format!("Tracked {n} frames. Pull a circle where it is off, then Track from Here"),
                    }
                }
                Err(e) if e == "Stopped" => "Tracking canceled".into(),
                Err(e) => format!("Not tracked: {e}"),
            };
        }
    }
}

fn window(job: &mut Job, ctx: &egui::Context) {
    let (done, all) = (job.watch.done(), job.watch.pictures);
    if job.first.is_none() && done > 0 {
        job.first = Some((Instant::now(), done));
    }
    let frame = egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(10).inner_margin(20);
    egui::Modal::new(egui::Id::unique("roto_progress")).frame(frame).show(ctx, |ui| {
        ui.set_width(320.0);
        let loading = job.watch.loading.load(Ordering::Acquire);
        let title = if loading { "Getting Halos Encore" } else if all == 1 { "Fitting the outline" } else { "Tracking the subject" };
        ui.label(RichText::new(title).size(16.0).strong());
        ui.add_space(10.0);
        let share = job.work.progress.get() as f32;
        ui.add(egui::ProgressBar::new(share).desired_width(ui.available_width()).desired_height(8.0).fill(theme::ON));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let dim = |s: String| RichText::new(s).font(FontId::proportional(12.0)).color(theme::TEXT_DIM);
            ui.label(dim(if loading { "Only this once".into() } else if done == 0 { halos_encore::waiting().unwrap_or_else(|| "Starting…".into()) } else { format!("Frame {done} of {all}") }));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // A guess after only a few frames would jump about.
                if let Some((t, n)) = job.first.filter(|(_, n)| done >= n + 4) {
                    ui.label(dim(left(t.elapsed().as_secs_f64() / (done - n) as f64 * (all - done.min(all)) as f64)));
                } else {
                    ui.label(dim(format!("{:.0}%", share * 100.0)));
                }
            });
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if ui.button("Hide").on_hover_text("Goes on in the background").clicked() {
                job.hidden = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if done > 1 && ui.button("Stop and Keep").on_hover_text("Keeps the frames tracked so far").clicked() {
                    job.watch.enough.store(true, Ordering::Release);
                }
                if ui.button("Cancel").clicked() {
                    job.work.stop();
                }
            });
        });
    });
}

/// The rotoscope's part of the Inspector.
pub fn panel(ui: &mut egui::Ui, ed: &mut Editor, clip: Id, mask: Id, locked: bool) {
    let Some(c) = ed.seq().find_clip(clip).map(|(_, c)| c.clone()) else { return };
    let Some(r) = c.masks.iter().find(|m| m.id == mask).and_then(|m| m.roto.as_ref()) else { return };
    use crate::panels::inspector::row;
    let small = |s: String| RichText::new(s).size(11.0).color(theme::TEXT_DIM);
    let at = ed.playhead_frame();
    let here = c.contains(at);
    let now = source_frame(&c, at.clamp(c.start, c.end() - 1));
    let circles = r.at(now as f64).map_or(0, |o| o.dots());
    let (mut ask, mut jump, mut own) = (None, None, false);
    ui.label(small(if r.followed() { format!("{circles} circles here · {} frames tracked", r.frames.len()) } else { format!("{circles} circles · not tracked yet") }));
    ui.add_space(2.0);
    let ready = crate::encore::offer(ui, halos_encore::Part::Rotoscope, "Download Rotoscope");
    if ready {
        ui.add_enabled_ui(!locked && here && !ed.roto.busy(), |ui| {
            row(ui, "Track", |ui| ask = ask_buttons(ui, r.followed(), is_still(ed, &c)));
            row(ui, "Speed", |ui| {
                egui::ComboBox::from_id_salt("roto_speed").width(120.0).selected_text(if ed.roto.fast { "Fast" } else { "Every frame" }).show_ui(ui, |ui| {
                    ui.selectable_value(&mut ed.roto.fast, false, "Every frame");
                    ui.selectable_value(&mut ed.roto.fast, true, "Fast").on_hover_text("Looks at every second frame: twice as quick, fine for calm movement");
                });
            });
            row(ui, "Detail", |ui| {
                egui::ComboBox::from_id_salt("roto_detail").width(120.0).selected_text(DETAIL[ed.roto.detail].0).show_ui(ui, |ui| {
                    for (i, (name, _)) in DETAIL.iter().enumerate() {
                        ui.selectable_value(&mut ed.roto.detail, i, *name);
                    }
                });
            });
        });
    }
    // Pulling circles by hand needs no model.
    ui.add_enabled_ui(!locked && here && !ed.roto.busy(), |ui| {
        row(ui, "Carry on", |ui| {
            ui.add(egui::DragValue::new(&mut ed.roto.reach).speed(0.2).range(0..=300).suffix(" frames")).on_hover_text("How many frames before and after follow when you pull a circle, less and less");
        });
    });
    let hand: Vec<Frame> = r.frames.iter().filter(|(_, o)| o.hand).filter_map(|(f, _)| roto_tools::shown_at(&c, *f)).collect();
    if r.followed() && !hand.is_empty() {
        row(ui, "Corrected", |ui| {
            let (before, after) = (hand.iter().filter(|f| **f < at).max(), hand.iter().filter(|f| **f > at).min());
            for (glyph, to) in [(icon::CARET_LEFT, before), (icon::CARET_RIGHT, after)] {
                if ui.add_enabled(to.is_some(), egui::Button::new(glyph).frame(false)).on_hover_text("Go to a frame corrected by hand").clicked() {
                    jump = to.copied();
                }
            }
            ui.label(small(format!("{} frames", hand.len())));
        });
    }
    ui.add_enabled_ui(!locked && !ed.roto.busy(), |ui| {
        row(ui, "", |ui| own = ui.button("Subject to Own Layer").on_hover_text("Puts the cut-out subject on a layer above the whole picture. Text or effects in between are behind the subject").clicked());
    });
    if let Some(f) = jump {
        ed.playhead = f as f64;
    }
    if let Some(a) = ask {
        ed.set_canvas_tool(crate::app::CanvasTool::Roto);
        start(ui.ctx(), ed, clip, Some(mask), a);
    }
    if own {
        let r = roto_tools::own_layer(&crate::agent::Live { ed, ctx: &ui.ctx().clone() }, &c, mask);
        match r {
            Ok((edit, layer)) => {
                ed.edit(edit);
                ed.select_only(layer);
                ed.status = "The subject is on a layer of its own".into();
            }
            Err(e) => ed.status = e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::CanvasTool;
    use egui::{Event, Modifiers, PointerButton, pos2, vec2};
    use halos_core::{MediaItem, Project};

    struct Hand {
        ctx: egui::Context,
        ed: Editor,
        time: f64,
        clip: Id,
    }

    const FRAME: Rect = Rect { min: Pos2::ZERO, max: pos2(960.0, 540.0) };

    impl Hand {
        fn new() -> Self {
            let mut p = Project::new("T");
            let mut m = MediaItem::new("v.mp4", "v.mp4", MediaKind::Video, "");
            (m.width, m.height) = (1920, 1080);
            let c = Clip::new("v", ClipSource::Media(m.id), 0, 100);
            let clip = c.id;
            p.media.push(m);
            (p.sequences[0].width, p.sequences[0].height) = (1920, 1080);
            p.sequences[0].tracks[0].clips.push(c);
            let mut ed = Editor::new(p);
            ed.set_canvas_tool(CanvasTool::Roto);
            let mut h = Self { ctx: egui::Context::default(), ed, time: 0.0, clip };
            h.step(vec![], Modifiers::NONE);
            h
        }

        fn step(&mut self, mut events: Vec<Event>, modifiers: Modifiers) {
            events.insert(0, Event::ModifiersChanged(modifiers));
            self.time += 0.1;
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))), time: Some(self.time), events, ..Default::default() };
            let ed = &mut self.ed;
            let mut out = self.ctx.run_ui(input, |ui| {
                let r = ui.interact(FRAME, egui::Id::unique("picture"), egui::Sense::click_and_drag());
                canvas::interact(ui, ed, FRAME, &r, &[]);
                overlay(ui, ed, &ui.painter_at(FRAME), FRAME, FRAME);
                panel_of(ui, ed);
            });
            out.textures_delta.clear();
        }

        fn button(&mut self, at: Pos2, button: PointerButton, pressed: bool, modifiers: Modifiers) {
            self.step(vec![Event::PointerMoved(at), Event::PointerButton { pos: at, button, pressed, modifiers }], modifiers);
        }

        fn drag(&mut self, pts: &[Pos2], m: Modifiers) {
            self.step(vec![Event::PointerMoved(pts[0])], m);
            self.button(pts[0], PointerButton::Primary, true, m);
            for p in &pts[1..] {
                self.step(vec![Event::PointerMoved(*p)], m);
            }
            self.button(pts[pts.len() - 1], PointerButton::Primary, false, m);
        }

        fn masks(&self) -> &[Mask] {
            &self.ed.seq().find_clip(self.clip).unwrap().1.masks
        }

        fn outline(&self) -> Arc<Outline> {
            self.masks()[0].roto.as_ref().unwrap().at(self.ed.playhead).unwrap()
        }
    }

    /// The Inspector's part, wherever it is.
    fn panel_of(ui: &mut egui::Ui, ed: &mut Editor) {
        if let Some((c, m)) = ed.picked_mask() {
            let at = Rect::from_min_size(pos2(0.0, 545.0), vec2(300.0, 150.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| panel(ui, ed, c, m, false));
        }
    }

    fn ring(c: Pos2, r: f32) -> Vec<Pos2> {
        (0..40).map(|i| i as f32 / 40.0 * std::f32::consts::TAU).map(|a| c + vec2(a.cos(), a.sin()) * r).collect()
    }

    #[test]
    fn drawing_around_and_pulling_a_circle() {
        let mut h = Hand::new();
        assert_eq!(h.ed.single_selected(), Some(h.clip), "the clip at the playhead is taken by itself");
        h.drag(&ring(pos2(480.0, 200.0), 100.0), Modifiers::NONE);
        assert_eq!(h.masks().len(), 1, "{}", h.ed.status);
        let o = h.outline();
        assert_eq!(o.rings.len(), 1);
        // The picture is 1920 wide here, at half size: 200 of its pixels.
        let wide = o.rings[0].iter().map(|d| (d.pos[0]).hypot(d.pos[1] + 140.0)).fold(0.0, f32::max);
        assert!((wide - 200.0).abs() < 6.0, "{wide}");

        // Pulling a circle moves it, as one step.
        let d = o.rings[0][0];
        let at = pos2(480.0 + d.pos[0] / 2.0, 270.0 + d.pos[1] / 2.0);
        h.drag(&[at, at + vec2(10.0, 0.0), at + vec2(30.0, 5.0)], Modifiers::NONE);
        let now = *h.outline().find(d.id).unwrap();
        assert!((now.pos[0] - d.pos[0] - 60.0).abs() < 0.5 && (now.pos[1] - d.pos[1] - 10.0).abs() < 0.5, "{now:?} {d:?}");
        assert_eq!(h.masks().len(), 1);
        h.ed.undo();
        assert_eq!(h.outline().find(d.id).unwrap().pos, d.pos, "one undo step");

        // With Alt it gets softer instead.
        h.drag(&[at, at + vec2(10.0, 0.0), at + vec2(20.0, 0.0)], Modifiers::ALT);
        let soft = *h.outline().find(d.id).unwrap();
        assert_eq!(soft.pos, d.pos);
        assert!((soft.soft - d.soft - 20.0).abs() < 0.5, "{soft:?}");

        // On the line between two circles a new one appears under the pointer.
        let (a, b) = (o.rings[0][4].pos, o.rings[0][5].pos);
        let n = h.outline().dots();
        let mid = pos2(480.0 + (a[0] + b[0]) / 4.0, 270.0 + (a[1] + b[1]) / 4.0);
        if [a, b].iter().all(|q| pos2(480.0 + q[0] / 2.0, 270.0 + q[1] / 2.0).distance(mid) > GRAB) {
            h.drag(&[mid, mid + vec2(4.0, 4.0), mid + vec2(12.0, 12.0)], Modifiers::NONE);
            assert_eq!(h.outline().dots(), n + 1);
        }
        // Another tool: the picture is cut, no longer shown whole.
        assert!(h.ed.works_on_roto(h.clip));
        h.ed.set_canvas_tool(CanvasTool::Select);
        assert!(!h.ed.works_on_roto(h.clip));
        h.step(vec![], Modifiers::NONE);
    }

    #[test]
    fn clicking_points_closes_at_the_first() {
        let mut h = Hand::new();
        for p in [pos2(300.0, 100.0), pos2(600.0, 100.0), pos2(600.0, 400.0), pos2(300.0, 400.0)] {
            h.drag(&[p], Modifiers::NONE);
            assert!(h.masks().is_empty());
        }
        h.drag(&[pos2(301.0, 101.0)], Modifiers::NONE);
        assert_eq!(h.masks().len(), 1);
        assert!(h.ed.roto.draft.is_none());
    }

    #[test]
    fn esc_gives_up_the_drawing_and_nothing_else() {
        let mut h = Hand::new();
        h.drag(&[pos2(300.0, 100.0)], Modifiers::NONE);
        assert!(h.ed.roto.cancel() && h.ed.roto.draft.is_none());
        assert!(!h.ed.roto.cancel(), "the next one deselects");
        // With nothing selected, drawing takes the clip that is there.
        h.ed.selection.clear();
        h.step(vec![], Modifiers::NONE);
        h.drag(&ring(pos2(480.0, 200.0), 100.0), Modifiers::NONE);
        assert_eq!(h.masks().len(), 1);
    }

    #[test]
    fn time_left_reads_well() {
        assert_eq!((left(3.0), left(33.0), left(70.0), left(300.0)), ("a few seconds left".into(), "about 40 seconds left".into(), "about a minute left".into(), "about 5 minutes left".into()));
    }
}
