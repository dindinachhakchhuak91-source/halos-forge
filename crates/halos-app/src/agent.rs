//! AI agents driving the open app: `halos-mcp` connects through the local bridge
//! (`halos_agent::bridge`) and every tool runs here, on the UI thread, on the editor the
//! user sees, through the same undo history as a person's edits.

use std::sync::mpsc::{Receiver, Sender, channel};

use halos_agent::bridge::{self, Listening, Request};
use halos_agent::{Host, sound_tools, tools};
use halos_core::{Edit, EditError, Frame, Id, Project};
use serde_json::{Value, json};

use crate::app::Editor;

/// Runs one tool on the open editor, as an AI would: buttons that do what a tool does
/// call it here, so the app and the AI share one way of doing it.
pub fn run_tool(ed: &mut Editor, ctx: &egui::Context, name: &str, args: &Value) -> Result<Value, String> {
    tools::call(&mut Live { ed, ctx }, name, args)
}

/// The editor as a tool host, for one frame.
pub(crate) struct Live<'a> {
    pub(crate) ed: &'a mut Editor,
    pub(crate) ctx: &'a egui::Context,
}

impl Host for Live<'_> {
    fn mode(&self) -> &'static str {
        "live"
    }
    fn project(&self) -> &Project {
        &self.ed.project
    }
    fn project_mut(&mut self) -> &mut Project {
        self.ed.dirty = true;
        &mut self.ed.project
    }
    fn seq_index(&self) -> usize {
        self.ed.seq_index
    }
    fn use_sequence(&mut self, index: usize) {
        // The app's workspace follows (`HalosApp::sync_sequence`).
        self.ed.switch_to(index);
    }
    fn remove_sequence(&mut self, index: usize) {
        self.ed.remove_sequence(index);
    }
    fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        let seq = &mut self.ed.project.sequences[self.ed.seq_index];
        self.ed.history.apply(seq, &edit)?;
        self.ed.dirty = true;
        self.ed.fix_selection();
        Ok(())
    }
    fn undo(&mut self) -> bool {
        self.ed.undo();
        self.ed.status != "Nothing to undo"
    }
    fn redo(&mut self) -> bool {
        self.ed.redo();
        self.ed.status != "Nothing to redo"
    }
    fn playhead(&self) -> Frame {
        self.ed.playhead_frame()
    }
    fn set_playhead(&mut self, at: Frame) {
        self.ed.playing = false;
        self.ed.playhead = at.max(0) as f64;
    }
    fn selection(&self) -> Vec<Id> {
        self.ed.selection.clone()
    }
    fn select(&mut self, clips: Vec<Id>) {
        self.ed.selected_mask = None;
        self.ed.selection = clips;
    }
    fn project_path(&self) -> Option<std::path::PathBuf> {
        self.ed.project_path.clone()
    }
    fn dirty(&self) -> bool {
        self.ed.dirty
    }
    fn save(&mut self, path: Option<std::path::PathBuf>) -> Result<String, String> {
        let target = path.or_else(|| self.ed.project_path.clone()).ok_or("no file yet: give a path ending in .hls")?;
        self.ed.save_project_to(self.ctx, target.clone());
        if self.ed.saving.is_none() {
            return Err(self.ed.status.clone());
        }
        Ok(format!("Saving {} in the background (media is copied in; get_project shows unsaved_changes:false when done)", target.display()))
    }
    fn open(&mut self, path: std::path::PathBuf) -> Result<(), String> {
        self.ed.open_path(path);
        if self.ed.status.starts_with("Opened") { Ok(()) } else { Err(self.ed.status.clone()) }
    }
    fn new_project(&mut self, project: Project) {
        self.ed.new_project(project);
    }
    fn brushes(&mut self) -> &mut halos_core::BrushLibrary {
        &mut self.ed.brushes
    }
    fn sound_step(&mut self, name: &str) {
        crate::panels::audio_desk::with(self.ed, |p| {
            if !name.is_empty() {
                p.step = name.into();
            }
            p.keep_now();
        });
    }
    fn sound_steps(&mut self) -> &mut halos_core::SoundSteps {
        &mut self.ed.audio_page.engine.steps
    }
    fn shelf(&mut self) -> &mut halos_core::SoundShelf {
        &mut self.ed.audio_page.engine.shelf
    }
    fn sound_show(&mut self, track: Option<usize>, sound: Option<Id>, at: Option<f64>, play: Option<bool>) -> Result<(), String> {
        self.ed.go_to = Some(crate::app::Workspace::AudioEdit);
        crate::panels::audio_desk::with(self.ed, |p| {
            if let Some(t) = track {
                p.pick(t, sound);
            }
            if let Some(t) = at {
                p.go(t);
            }
            match play {
                Some(true) => p.play(),
                Some(false) => p.stop(),
                None => {}
            }
        });
        Ok(())
    }
}

/// A snapshot asked for: taken once the picture has settled at the requested time.
struct PendingSnap {
    reply: Sender<Result<Value, String>>,
    max_width: u32,
    /// Frames drawn since it was asked for.
    frames: u32,
    since: std::time::Instant,
}

/// Work on the sound edit an agent asked for, done beside the app.
struct Working {
    reply: Sender<Result<Value, String>>,
    done: Receiver<Result<sound_tools::After, String>>,
    tool: String,
}

pub struct Agents {
    working: Vec<Working>,
    rx: Receiver<Request>,
    _listening: Option<Listening>,
    snaps: Vec<PendingSnap>,
    /// Screenshots asked of the window and not delivered yet.
    shooting: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// An agent changed the project this frame (for the status bar).
    pub last_tool: Option<String>,
}

impl Agents {
    /// Starts accepting agents (localhost only). `None` if the port couldn't be opened.
    pub fn start(ctx: &egui::Context) -> Option<Agents> {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let listening = bridge::listen(move |r| {
            if tx.send(r).is_ok() {
                ctx.request_repaint();
            }
        })
        .ok()?;
        Some(Agents { _listening: Some(listening), ..Agents::on(rx) })
    }

    /// Answers what comes in here.
    pub fn on(rx: Receiver<Request>) -> Agents {
        Agents { rx, _listening: None, snaps: Vec::new(), working: Vec::new(), shooting: Default::default(), last_tool: None }
    }

    /// True while a snapshot is being prepared (the picture is drawn without selection
    /// outlines and handles).
    pub fn snapping(&self) -> bool {
        !self.snaps.is_empty() || self.shooting.load(std::sync::atomic::Ordering::Relaxed) > 0
    }

    /// Runs the tool calls that came in. Call once per frame, before drawing.
    pub fn serve(&mut self, ctx: &egui::Context, ed: &mut Editor) {
        for req in self.rx.try_iter() {
            // The animation's frames are drawn by halos-core (the same as without the app).
            if req.tool == "snapshot" && !ed.seq().kind.is_drawing() {
                let mut live = Live { ed, ctx };
                if let Some(v) = req.args.get("at").filter(|v| !v.is_null()) {
                    match halos_agent::time::parse(v, live.ed.seq().rate) {
                        Ok(at) => live.set_playhead(at),
                        Err(e) => {
                            let _ = req.reply.send(Err(e));
                            continue;
                        }
                    }
                }
                // A minimized window draws nothing to take a picture of: bring it back.
                if ctx.input(|i| i.viewport().minimized == Some(true)) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                }
                let max_width = req.args.get("max_width").and_then(Value::as_u64).unwrap_or(960).clamp(64, 4096) as u32;
                self.snaps.push(PendingSnap { reply: req.reply, max_width, frames: 0, since: std::time::Instant::now() });
                continue;
            }
            if req.tool == "export_video" {
                // Rendered by the app frame by frame; the reply comes when the file is done.
                let parsed = tools::export_ask(&Live { ed, ctx }, &req.args);
                match parsed {
                    Ok(ask) => {
                        if ctx.input(|i| i.viewport().minimized == Some(true)) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        }
                        ed.export_request = Some(crate::app::ExportRequest { path: ask.path, settings: ask.settings, range: ask.range, reply: Some(req.reply) });
                        ctx.request_repaint();
                    }
                    Err(e) => {
                        let _ = req.reply.send(Err(e));
                    }
                }
                continue;
            }
            // What takes a while is worked on beside the app, which goes on as always.
            let (light, roto, encore) = (req.tool == halos_agent::light_tools::NAME, req.tool == halos_agent::roto_tools::NAME, req.tool == halos_agent::encore_tools::NAME);
            let result = if light || roto || encore || sound_tools::is(&req.tool) {
                let host = &mut Live { ed, ctx };
                if light || roto {
                    tools::open_sequence_for(host, &req.tool);
                }
                let begun = match () {
                    _ if light => halos_agent::light_tools::begin(host, &req.args),
                    _ if roto => halos_agent::roto_tools::begin_later(host, &req.args),
                    _ if encore => halos_agent::encore_tools::begin(&req.args),
                    _ => sound_tools::begin(host, &req.tool, &req.args),
                };
                match begun {
                    Ok(sound_tools::Answer::Now(v)) => Ok(v),
                    Ok(sound_tools::Answer::Later(s)) => {
                        let (tx, done) = channel();
                        let c = ctx.clone();
                        let r = std::thread::Builder::new().name("halos-agent-sound".into()).spawn(move || {
                            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (s.run)(&Default::default()))).unwrap_or_else(|_| Err("It stopped unexpectedly".into()));
                            let _ = tx.send(r);
                            c.request_repaint();
                        });
                        match r {
                            Ok(_) => {
                                ed.status = format!("AI: {}…", req.tool.replace('_', " "));
                                self.working.push(Working { reply: req.reply, done, tool: req.tool });
                                continue;
                            }
                            Err(e) => Err(e.to_string()),
                        }
                    }
                    Err(e) => Err(e),
                }
            } else {
                tools::call(&mut Live { ed, ctx }, &req.tool, &req.args)
            };
            if result.is_ok() && !matches!(req.tool.as_str(), "get_project" | "get_clip" | "describe") && !sound_tools::only_reads(&req.tool) {
                ed.status = format!("AI: {}", req.tool.replace('_', " "));
                self.last_tool = Some(req.tool.clone());
            }
            let _ = req.reply.send(result);
        }
        self.working.retain(|w| {
            let r = match w.done.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err("It stopped unexpectedly".into()),
            };
            let r = r.and_then(|after| after(&mut Live { ed, ctx }));
            if r.is_ok() {
                ed.status = format!("AI: {}", w.tool.replace('_', " "));
            }
            let _ = w.reply.send(r);
            false
        });
        if self.snapping() {
            ctx.request_repaint();
        }
    }

    /// Call once per frame after drawing: takes snapshots whose picture is ready.
    pub fn after_frame(&mut self, ctx: &egui::Context, ed: &Editor) {
        let settled = ed.picture_settled() && crate::theme::fonts_settled(ctx);
        let picture = ed.picture_rect;
        let ppp = ctx.pixels_per_point();
        let rate = ed.seq().rate;
        let at = ed.playhead_frame();
        let mut keep = Vec::new();
        for mut s in self.snaps.drain(..) {
            s.frames += 1;
            // A couple of frames for the playhead move to show, then wait for decoded
            // video (at most 5 s).
            let ready = s.frames >= 3 && (settled || s.since.elapsed().as_secs_f32() > 5.0);
            if !ready {
                keep.push(s);
                continue;
            }
            let Some(rect) = picture else {
                let _ = s.reply.send(Err("the Sequence monitor isn't showing: open the Sequence tab".into()));
                continue;
            };
            let (reply, max_w) = (s.reply, s.max_width);
            let time = halos_agent::time::show(at, rate);
            let shooting = self.shooting.clone();
            shooting.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let c = ctx.clone();
            ctx.request_screenshot(move |img| {
                shooting.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                c.request_repaint();
                let _ = reply.send(encode(&img, rect, ppp, max_w).map(|(png, w, h)| json!({ "png": png, "width": w, "height": h, "at": time })));
            });
        }
        self.snaps = keep;
    }
}

/// Crops the screenshot to the picture, scales it to `max_w` wide and makes a PNG.
fn encode(img: &egui::ColorImage, rect: egui::Rect, ppp: f32, max_w: u32) -> Result<(String, u32, u32), String> {
    let [iw, ih] = img.resolution();
    let px = img.pixels();
    let x0 = ((rect.left() * ppp).round().max(0.0) as usize).min(iw);
    let y0 = ((rect.top() * ppp).round().max(0.0) as usize).min(ih);
    let x1 = ((rect.right() * ppp).round() as usize).clamp(x0, iw);
    let y1 = ((rect.bottom() * ppp).round() as usize).clamp(y0, ih);
    let (w, h) = (x1 - x0, y1 - y0);
    if w == 0 || h == 0 {
        return Err("the picture is too small to see".into());
    }
    let mut buf = image::RgbaImage::new(w as u32, h as u32);
    for y in 0..h {
        for x in 0..w {
            let c = px[(y0 + y) * iw + x0 + x];
            buf.put_pixel(x as u32, y as u32, image::Rgba([c.r(), c.g(), c.b(), 255]));
        }
    }
    let buf = if w as u32 > max_w {
        let nh = (h as f32 * max_w as f32 / w as f32).round().max(1.0) as u32;
        image::imageops::resize(&buf, max_w, nh, image::imageops::FilterType::Triangle)
    } else {
        buf
    };
    let mut png = Vec::new();
    buf.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok((halos_agent::base64(&png), buf.width(), buf.height()))
}
