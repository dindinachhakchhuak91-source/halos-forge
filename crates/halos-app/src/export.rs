//! Exporting the sequence to a video file.
//!
//! Each frame is drawn exactly like the Sequence monitor draws it (`canvas::paint_frame`),
//! but at the sequence's full size into an off-screen GPU texture, with the same egui
//! renderer the window uses (so video frames, text and shapes look identical). The pixels
//! are read back and piped to an `ffmpeg` process, which encodes H.264 and mixes in the
//! audio clips. One frame is rendered per UI frame or two, so the app stays responsive and
//! the export can be cancelled.
//!
//! A frame is only captured once everything it shows has been on the GPU for a whole UI
//! frame (decoded video uploaded, new text glyphs in the font texture).

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::Instant;

use eframe::{egui_wgpu, wgpu};
use halos_core::Frame;
use serde_json::{Value, json};

use crate::app::Editor;

pub use halos_audio::audio_parts;
use halos_export::{Kind, Pictures, Settings};

/// GPU resources for rendering frames off screen.
struct Target {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    buf: wgpu::Buffer,
    /// Bytes per row in `buf` (rows are padded to 256 bytes).
    stride: u32,
}

/// An export in progress.
pub struct Export {
    pub path: PathBuf,
    pub settings: Settings,
    /// Size of the written pictures (after scaling).
    pub out_size: (u32, u32),
    pub from: Frame,
    pub to: Frame,
    /// Next frame to render.
    pub next: Frame,
    pub width: u32,
    pub height: u32,
    is_anim: bool,
    layer: egui::LayerId,
    /// UI frames in a row that showed `next` fully decoded.
    steady: u32,
    target: Option<Target>,
    tx: Option<SyncSender<Vec<u8>>>,
    /// A frame read back but not taken by the encoder yet (it was busy).
    held: Option<Vec<u8>>,
    writer: Option<JoinHandle<Result<(), String>>>,
    cancel: Arc<AtomicBool>,
    reply: Option<Sender<Result<Value, String>>>,
    started: Instant,
    /// Playhead to put back afterwards.
    playhead: f64,
}

impl Export {
    /// Starts exporting `from..to` (sequence frames, `to` exclusive) to `path`.
    #[allow(clippy::too_many_arguments)]
    pub fn start(ed: &Editor, rs: &egui_wgpu::RenderState, path: PathBuf, settings: Settings, from: Frame, to: Frame, reply: Option<Sender<Result<Value, String>>>) -> Result<Export, String> {
        if !halos_media::ffmpeg::available() {
            return Err("FFmpeg wasn't found, so Halos can't encode video".into());
        }
        settings.check()?;
        if to <= from {
            return Err("nothing to export: the range is empty (add clips, or check in/out points)".into());
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("can't make {}: {e}", dir.display()))?;
        }
        let pix_fmt = match rs.target_format {
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => "bgra",
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => "rgba",
            f => return Err(format!("can't read back the GPU's {f:?} pictures")),
        };
        let seq = ed.seq();
        let is_anim = seq.kind.is_drawing();
        if settings.transparent && !is_anim {
            return Err("transparent background is only for animations and pictures".into());
        }
        let (w, h) = (seq.width & !1, seq.height & !1);
        let audio = audio_parts(seq, &ed.project.media, from, to);
        let secs = seq.rate.frames_to_seconds(to - from);
        let base = |writer, tx| Export {
            path: path.clone(),
            settings: settings.clone(),
            out_size: settings.size(w, h),
            from,
            to,
            next: from,
            width: w,
            height: h,
            is_anim,
            layer: egui::LayerId::new(egui::Order::Background, egui::Id::unique("halos-export")),
            steady: 0,
            target: None,
            tx,
            held: None,
            writer: Some(writer),
            cancel: Arc::new(AtomicBool::new(false)),
            reply: reply.clone(),
            started: Instant::now(),
            playhead: ed.playhead,
        };
        // Sound only: no pictures to draw, FFmpeg mixes it on its own.
        if settings.format.kind() == Kind::Audio {
            if audio.is_empty() {
                return Err("nothing to hear: there are no audio clips in the range".into());
            }
            let (out, s) = (path.clone(), settings.clone());
            let writer = std::thread::spawn(move || halos_export::export_audio(&out, &s, &audio, secs));
            let mut x = base(writer, None);
            x.next = to;
            return Ok(x);
        }
        let pictures = Pictures { width: w, height: h, rate: seq.rate, pix_fmt: pix_fmt.into() };
        let args = halos_export::ffmpeg_args(&path, &settings, Some(&pictures), &audio, secs);
        let mut child = halos_media::ffmpeg::command("ffmpeg")
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("couldn't start FFmpeg: {e}"))?;
        let (tx, rx): (SyncSender<Vec<u8>>, Receiver<Vec<u8>>) = sync_channel(3);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let out = path.clone();
        let writer = std::thread::spawn(move || {
            let mut stdin = child.stdin.take().ok_or("no FFmpeg input")?;
            let mut stderr = child.stderr.take();
            // Read errors as they come so FFmpeg never blocks on a full pipe.
            let errs = std::thread::spawn(move || {
                let mut s = String::new();
                if let Some(e) = stderr.as_mut() {
                    let _ = e.read_to_string(&mut s);
                }
                s
            });
            let mut failed = None;
            for frame in rx {
                if let Err(e) = stdin.write_all(&frame) {
                    failed = Some(e.to_string());
                    break;
                }
            }
            drop(stdin);
            if stop.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&out);
                return Err("cancelled".into());
            }
            let status = child.wait().map_err(|e| e.to_string())?;
            let log = errs.join().unwrap_or_default();
            if !status.success() || failed.is_some() {
                return Err(halos_export::failure(&log, failed));
            }
            Ok(())
        });
        let mut x = base(writer, Some(tx));
        x.cancel = cancel;
        Ok(x)
    }

    /// 0..1
    pub fn progress(&self) -> f32 {
        (self.next - self.from) as f32 / (self.to - self.from).max(1) as f32
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.tx = None;
        self.held = None;
    }

    fn target(&mut self, rs: &egui_wgpu::RenderState) -> &Target {
        let (w, h) = (self.width, self.height);
        self.target.get_or_insert_with(|| {
            let tex = rs.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("halos-export"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: rs.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            let stride = (w * 4).div_ceil(256) * 256;
            let buf = rs.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("halos-export-readback"),
                size: stride as u64 * h as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            Target { tex, view, buf, stride }
        })
    }

    /// Renders `prims` (one frame, in points of `ppp`) and returns the tightly packed pixels.
    fn render(&mut self, rs: &egui_wgpu::RenderState, prims: &[egui::ClippedPrimitive], ppp: f32) -> Vec<u8> {
        let (w, h) = (self.width, self.height);
        let transparent = self.is_anim && self.settings.transparent;
        let t = self.target(rs);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
        let mut enc = rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("halos-export") });
        let mut renderer = rs.renderer.write();
        let cmds = renderer.update_buffers(&rs.device, &rs.queue, &mut enc, prims, &sd);
        let clear = if transparent { wgpu::Color::TRANSPARENT } else { wgpu::Color::BLACK };
        {
            let mut pass = enc
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("halos-export"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &t.view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(clear), store: wgpu::StoreOp::Store },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, prims, &sd);
        }
        drop(renderer);
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &t.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &t.buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(t.stride), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        rs.queue.submit(cmds.into_iter().chain([enc.finish()]));
        let slice = t.buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = rs.device.poll(wgpu::PollType::wait_indefinitely());
        let row = (w * 4) as usize;
        let mut px = Vec::with_capacity(row * h as usize);
        {
            let Ok(data) = slice.get_mapped_range() else { return px };
            for y in 0..h as usize {
                let s = y * t.stride as usize;
                px.extend_from_slice(&data[s..s + row]);
            }
        }
        t.buf.unmap();
        if transparent {
            // egui_wgpu writes premultiplied channels; FFmpeg expects straight alpha.
            for c in px.chunks_exact_mut(4) {
                let a = c[3] as u32;
                if a == 0 {
                    c[0] = 0;
                    c[1] = 0;
                    c[2] = 0;
                } else if a < 255 {
                    for ch in &mut c[..3] {
                        *ch = ((*ch as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
        px
    }
}

/// Starts an export from the app or an agent; reports problems in the status bar (and to
/// the agent).
pub fn begin(ed: &mut Editor, frame: &eframe::Frame, path: PathBuf, settings: Settings, range: Option<(Frame, Frame)>, reply: Option<Sender<Result<Value, String>>>) {
    let fail = |ed: &mut Editor, reply: Option<Sender<Result<Value, String>>>, e: String| {
        ed.status = format!("Export: {e}");
        if let Some(r) = reply {
            let _ = r.send(Err(e));
        }
    };
    if ed.export.is_some() {
        return fail(ed, reply, "an export is already running".into());
    }
    let Some(rs) = frame.wgpu_render_state() else {
        return fail(ed, reply, "no GPU renderer".into());
    };
    let seq = ed.seq();
    let (from, to) = range.unwrap_or((seq.in_point.unwrap_or(0), seq.out_point.unwrap_or_else(|| seq.duration())));
    // A picture is one frame: the range's start if given, else the playhead.
    let (from, to) = if settings.format.kind() == Kind::Picture {
        let at = range.map_or(ed.playhead.floor() as Frame, |r| r.0).clamp(0, (seq.duration() - 1).max(0));
        (at, at + 1)
    } else {
        (from, to)
    };
    match Export::start(ed, rs, path, settings, from, to, reply.clone()) {
        Ok(x) => {
            ed.status = format!("Exporting to {}…", x.path.display());
            ed.playing = false;
            ed.export = Some(Box::new(x));
        }
        Err(e) => fail(ed, reply, e),
    }
}

/// Call once per UI frame (before drawing the panels) while an export runs.
pub fn step(ctx: &egui::Context, frame: &eframe::Frame, ed: &mut Editor) {
    let Some(x) = ed.export.as_ref() else { return };
    ctx.request_repaint();
    // All frames sent (or cancelled): wait for FFmpeg to finish writing the file.
    if x.tx.is_none() && x.held.is_none() {
        if !x.writer.as_ref().is_some_and(|w| w.is_finished()) {
            return;
        }
        let mut x = ed.export.take().unwrap();
        let result = x.writer.take().unwrap().join().unwrap_or_else(|_| Err("the encoder crashed".into()));
        ed.playhead = x.playhead;
        let secs = x.started.elapsed().as_secs_f64();
        let frames = x.next - x.from;
        let rate = ed.seq().rate;
        let result = result.map(|()| {
            let kind = x.settings.format.kind();
            let path = if x.settings.format == halos_export::Format::PngSequence { halos_export::sequence_pattern(&x.path) } else { x.path.clone() };
            let mut v = json!({
                "path": path.to_string_lossy(),
                "format": x.settings.format.id(),
                "seconds": rate.frames_to_seconds(frames),
                "took_seconds": (secs * 10.0).round() / 10.0,
            });
            if kind != Kind::Audio {
                v["frames"] = json!(frames);
                v["width"] = json!(x.out_size.0);
                v["height"] = json!(x.out_size.1);
                v["fps"] = json!(x.settings.rate(rate));
            }
            if kind == Kind::Picture {
                v["frame"] = json!(x.from);
            }
            v
        });
        ed.status = match &result {
            Ok(_) => format!("Exported {} in {secs:.1} s", x.path.display()),
            Err(e) => format!("Export stopped: {e}"),
        };
        ed.last_export = Some(match &result {
            Ok(_) => Ok(x.path.clone()),
            Err(e) => Err(e.clone()),
        });
        if let Some(r) = x.reply.take() {
            let _ = r.send(result);
        }
        return;
    }
    let Some(rs) = frame.wgpu_render_state() else { return };
    let ppp = ctx.pixels_per_point();

    // The encoder was busy last frame: hand it the frame it didn't take.
    if let Some(px) = ed.export.as_mut().and_then(|x| x.held.take()) {
        let x = ed.export.as_mut().unwrap();
        if let Some(tx) = &x.tx {
            match tx.try_send(px) {
                Ok(()) => advance(x),
                Err(TrySendError::Full(px)) => x.held = Some(px),
                Err(TrySendError::Disconnected(_)) => x.tx = None,
            }
        }
        return;
    }

    // Draw frame `next` at full size into a layer of its own, and take its shapes so
    // they never reach the screen.
    let Some(x) = ed.export.as_ref() else { return };
    let (next, layer, w, h, is_anim, transparent) = (x.next, x.layer, x.width, x.height, x.is_anim, x.settings.transparent);
    ed.playhead = next as f64;
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32 / ppp, h as f32 / ppp));
    let painter = egui::Painter::new(ctx.clone(), layer, rect);
    let bg_settled = if is_anim {
        let s = ed.seq();
        let (sw, sh) = (s.width, s.height);
        let fi = s.drawing.index_at(next).unwrap_or(0);
        let s_is_cast = s.kind == halos_core::SeqKind::Character;
        let pg = crate::panels::anim_paint::Page::flat(rect, sw);
        if !transparent {
            ed.backdrops.paint(ctx, &painter, &ed.project, pg.corners(), &s.drawing.background, [sw, sh]);
        }
        let mut paint = std::mem::take(&mut ed.anim_paint);
        if s_is_cast {
            crate::panels::cast_pose::draw_at(ctx, &painter, ed, &mut paint, pg, next);
        } else {
            paint.draw(ctx, &painter, ed, fi, pg, true, transparent);
        }
        ed.anim_paint = paint;
        transparent || ed.backdrops.settled(&ed.project, &ed.seq().drawing.background)
    } else {
        crate::panels::canvas::paint_frame(&painter, rect, ed);
        true
    };
    let list = ctx.graphics_mut(|g| std::mem::take(g.entry(layer)));
    let settled = ed.picture_settled() && bg_settled && crate::theme::fonts_settled(ctx);
    let x = ed.export.as_mut().unwrap();
    x.steady = if settled { x.steady + 1 } else { 0 };
    if x.steady < 2 {
        return;
    }
    let shapes: Vec<egui::epaint::ClippedShape> = list.all_entries().cloned().collect();
    let prims = ctx.tessellate(shapes, ppp);
    let px = x.render(rs, &prims, ppp);
    if let Some(tx) = &x.tx {
        match tx.try_send(px) {
            Ok(()) => advance(x),
            Err(TrySendError::Full(px)) => x.held = Some(px),
            Err(TrySendError::Disconnected(_)) => x.tx = None,
        }
    }
}

fn advance(x: &mut Export) {
    x.next += 1;
    x.steady = 0;
    if x.next >= x.to {
        // Closing the channel tells the writer to finish the file.
        x.tx = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::{Clip, ClipSource, FrameRate, MediaItem, MediaKind, Project, Track, TrackKind};

    #[test]
    fn audio_parts_follow_clips_and_range() {
        let mut p = Project::new("T");
        let m = MediaItem::new("music", "C:/music.wav", MediaKind::Audio, "");
        let id = m.id;
        p.media.push(m);
        let seq = &mut p.sequences[0];
        seq.rate = FrameRate::FPS_30;
        let mut a = Track::new(TrackKind::Audio, "A1");
        let mut c = Clip::new("music", ClipSource::Media(id), 30, 90);
        c.source_in = 15;
        c.volume_db = -6.0;
        a.clips.push(c);
        seq.tracks.push(a);
        // Exported from frame 60: the clip is half a second in already.
        let parts = audio_parts(seq, &p.media, 60, 300);
        assert_eq!(parts.len(), 1);
        let pt = &parts[0];
        assert!((pt.source_secs - 1.5).abs() < 1e-9, "{}", pt.source_secs);
        assert!((pt.secs - 2.0).abs() < 1e-9);
        assert_eq!(pt.delay_ms, 0.0);
        assert_eq!(pt.volume_db, -6.0);
        // From the start: delayed by a second.
        assert_eq!(audio_parts(seq, &p.media, 0, 300)[0].delay_ms, 1000.0);
        // Out of range: nothing.
        assert!(audio_parts(seq, &p.media, 200, 300).is_empty());
        // A muted (disabled) track is skipped.
        seq.tracks.last_mut().unwrap().enabled = false;
        assert!(audio_parts(seq, &p.media, 0, 300).is_empty());
    }

}
