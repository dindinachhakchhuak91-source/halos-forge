//! The Export page: pick a preset or a format (video, animation, picture or sound), its
//! size, frame rate, quality and sound, the range and the file, then export. The same
//! settings are open to AI agents through the `export_video` tool.

use egui::{Color32, CornerRadius, RichText, Stroke, vec2};
use egui_phosphor::regular as icon;
use halos_export::{BITRATES, Format, HEIGHTS, Kind, Quality, RATES, Settings};

use crate::app::{Editor, ExportRequest};
use crate::theme;

const CARD_W: f32 = 400.0;

pub fn show(ui: &mut egui::Ui, ed: &mut Editor) {
    let full = ui.available_rect_before_wrap();
    let gap = 16.0;
    let card = egui::Rect::from_min_max(egui::pos2(full.right() - CARD_W - gap, full.top() + gap), egui::pos2(full.right() - gap, full.bottom() - gap));
    let left = egui::Rect::from_min_max(full.min + vec2(gap, gap), egui::pos2(card.left() - gap, full.bottom() - gap));
    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| preview(ui, ed));
    ui.scope_builder(egui::UiBuilder::new().max_rect(card), |ui| {
        egui::Frame::new().fill(theme::PANEL).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(10)).inner_margin(18).show(ui, |ui| {
            ui.set_min_size(card.size() - vec2(36.0, 36.0));
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| settings(ui, ed));
        });
    });
    // While exporting, keep the progress moving.
    if ed.export.is_some() {
        ui.ctx().request_repaint();
    }
}

/// The picture at the playhead, the playhead slider and the range.
fn preview(ui: &mut egui::Ui, ed: &mut Editor) {
    ui.label(RichText::new("Export").size(24.0).strong());
    ui.label(RichText::new(&ed.project.name).color(theme::TEXT_DIM));
    ui.add_space(12.0);
    let below = 96.0;
    let avail = ui.available_size();
    let (area, _) = ui.allocate_exact_size(vec2(avail.x, (avail.y - below).max(60.0)), egui::Sense::hover());
    let p = ui.painter_at(area);
    p.rect_filled(area, CornerRadius::same(8), theme::BG_DEEP);
    let frame = crate::panels::monitor::fit_frame(ed, area.shrink(12.0));
    if ed.export.is_none() {
        if ed.seq().kind.is_drawing() {
            let s = ed.seq();
            let fi = s.drawing.index_at(ed.playhead_frame()).unwrap_or(0);
            let pg = crate::panels::anim_paint::Page::flat(frame, s.width);
            if ed.export_settings.transparent {
                const CELL: f32 = 8.0;
                let uv = egui::Rect::from_min_size(egui::Pos2::ZERO, frame.size() / (2.0 * CELL));
                p.image(ed.frames.checker(p.ctx()), frame, uv, Color32::WHITE);
            } else {
                ed.backdrops.paint(ui.ctx(), &p, &ed.project, pg.corners(), &s.drawing.background, [s.width, s.height]);
            }
            let mut paint = std::mem::take(&mut ed.anim_paint);
            paint.draw(ui.ctx(), &ui.painter_at(frame), ed, fi, pg, true, ed.export_settings.transparent);
            ed.anim_paint = paint;
            p.rect_stroke(frame, CornerRadius::ZERO, Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Outside);
        } else {
            crate::panels::canvas::paint_frame(&p, frame, ed);
        }
    } else {
        p.text(frame.center(), egui::Align2::CENTER_CENTER, "Rendering…", egui::FontId::proportional(14.0), theme::TEXT_DIM);
    }
    ui.add_space(10.0);
    let seq = ed.seq();
    let (rate, dur, inp, out) = (seq.rate, seq.duration(), seq.in_point, seq.out_point);
    let picture = ed.export_settings.format.kind() == Kind::Picture;
    ui.add_enabled_ui(ed.export.is_none(), |ui| {
        ui.horizontal(|ui| {
            let mut at = ed.playhead.floor() as i64;
            ui.label(RichText::new(rate.timecode(at)).monospace().color(theme::TEXT));
            ui.spacing_mut().slider_width = (ui.available_width() - 8.0).max(40.0);
            if ui.add(egui::Slider::new(&mut at, 0..=(dur - 1).max(0)).show_value(false)).changed() {
                ed.playhead = at as f64;
            }
        });
        ui.add_space(6.0);
        if picture {
            ui.label(RichText::new(format!("{}  The frame at {}", icon::IMAGE, rate.timecode(ed.playhead.floor() as i64))).color(theme::TEXT_DIM));
        } else {
            let has_io = inp.is_some() || out.is_some();
            ui.horizontal(|ui| {
                ui.label(RichText::new("Range").color(theme::TEXT_DIM));
                ui.radio_value(&mut ed.export_in_out, false, "Whole sequence");
                ui.add_enabled_ui(has_io, |ui| {
                    ui.radio_value(&mut ed.export_in_out, true, "In to Out").on_disabled_hover_text("Set In (I) and Out (O) on the timeline first");
                });
            });
            let (a, b) = if ed.export_in_out && has_io { (inp.unwrap_or(0), out.unwrap_or(dur)) } else { (0, dur) };
            ui.label(RichText::new(format!("{} – {}  ·  {:.1} s", rate.timecode(a), rate.timecode(b), rate.frames_to_seconds(b - a))).color(theme::TEXT_DIM));
        }
    });
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(14.0);
    ui.label(RichText::new(title).size(11.0).strong().color(theme::TEXT_DIM));
    ui.add_space(2.0);
}

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([96.0, 22.0], egui::Label::new(RichText::new(label).color(theme::TEXT_DIM)));
        add(ui);
    });
}

/// Where files go when none was picked: next to the project, else the Videos folder.
fn default_path(ed: &Editor, f: Format) -> std::path::PathBuf {
    let dir = ed
        .project_path
        .as_ref()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .or_else(|| std::env::var_os("USERPROFILE").map(|h| std::path::PathBuf::from(h).join("Videos")))
        .unwrap_or_default();
    let name: String = ed.project.name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    dir.join(format!("{}.{}", name.trim(), f.ext()))
}

fn settings(ui: &mut egui::Ui, ed: &mut Editor) {
    let busy = ed.export.is_some();
    let anim = ed.seq().kind.is_drawing();
    let (sw, sh, srate) = (ed.seq().width, ed.seq().height, ed.seq().rate);
    let mut path = ed.export_path.clone().unwrap_or_else(|| default_path(ed, ed.export_settings.format));
    let s = &mut ed.export_settings;
    if !anim {
        s.transparent = false;
    }
    ui.add_enabled_ui(!busy, |ui| {
        ui.spacing_mut().combo_width = 230.0;
        section(ui, "PRESET");
        let presets = halos_export::presets();
        let current = presets.iter().find(|(_, p)| p == s).map_or("Custom", |(n, _)| n);
        egui::ComboBox::from_id_salt("export_preset").selected_text(current).width(ui.available_width()).show_ui(ui, |ui| {
            for (name, p) in &presets {
                if ui.selectable_label(current == *name, *name).clicked() {
                    *s = p.clone();
                }
            }
        });

        section(ui, "FORMAT");
        egui::ComboBox::from_id_salt("export_format").selected_text(s.format.label()).width(ui.available_width()).height(420.0).show_ui(ui, |ui| {
            let mut kind = None;
            for f in Format::ALL {
                if kind != Some(f.kind()) {
                    kind = Some(f.kind());
                    ui.label(RichText::new(f.kind().label()).size(11.0).strong().color(theme::TEXT_DIM));
                }
                ui.selectable_value(&mut s.format, f, format!("   {}", f.label()));
            }
        });
        let kind = s.format.kind();

        if kind != Kind::Audio {
            section(ui, "PICTURE");
            row(ui, "Resolution", |ui| {
                let size = |h: Option<u32>| {
                    let (w, h) = Settings { height: h, ..Settings::default() }.size(sw, sh);
                    format!("{w} × {h}")
                };
                let shown = match s.height {
                    None => format!("Sequence ({})", size(None)),
                    Some(h) => format!("{h}p ({})", size(Some(h))),
                };
                egui::ComboBox::from_id_salt("export_height").selected_text(shown).show_ui(ui, |ui| {
                    ui.selectable_value(&mut s.height, None, format!("Sequence ({})", size(None)));
                    for h in HEIGHTS {
                        ui.selectable_value(&mut s.height, Some(h), format!("{h}p ({})", size(Some(h))));
                    }
                });
            });
            if kind != Kind::Picture {
                row(ui, "Frame rate", |ui| {
                    let shown = match s.fps {
                        None => format!("Sequence ({:.3} fps)", srate.as_f64()).replace(".000", ""),
                        Some(f) => format!("{f} fps"),
                    };
                    egui::ComboBox::from_id_salt("export_fps").selected_text(shown).show_ui(ui, |ui| {
                        ui.selectable_value(&mut s.fps, None, "Sequence");
                        for r in RATES {
                            ui.selectable_value(&mut s.fps, Some(r), format!("{r} fps"));
                        }
                    });
                });
            }
            if s.format.has_quality() {
                row(ui, "Quality", |ui| {
                    egui::ComboBox::from_id_salt("export_quality").selected_text(s.quality.label()).show_ui(ui, |ui| {
                        for q in Quality::ALL {
                            ui.selectable_value(&mut s.quality, q, q.label());
                        }
                    });
                });
            }
            if anim {
                if !s.format.has_alpha() {
                    s.transparent = false;
                }
                row(ui, "Background", |ui| {
                    ui.radio_value(&mut s.transparent, false, "With background");
                    ui.add_enabled_ui(s.format.has_alpha(), |ui| {
                        ui.radio_value(&mut s.transparent, true, "Transparent")
                            .on_disabled_hover_text("Choose PNG, PNG sequence, GIF, WebM, or MOV for transparency");
                    });
                });
            }
        }

        section(ui, "SOUND");
        match kind {
            Kind::Animation | Kind::Picture => {
                ui.label(RichText::new("This format has no sound.").color(theme::TEXT_DIM));
            }
            _ => {
                if kind == Kind::Video {
                    row(ui, "Include", |ui| {
                        ui.checkbox(&mut s.audio, "");
                    });
                }
                if s.wants_audio() && s.format.has_bitrate() {
                    row(ui, "Bitrate", |ui| {
                        egui::ComboBox::from_id_salt("export_kbps").selected_text(format!("{} kbps", s.audio_kbps)).show_ui(ui, |ui| {
                            for k in BITRATES {
                                ui.selectable_value(&mut s.audio_kbps, k, format!("{k} kbps"));
                            }
                        });
                    });
                }
            }
        }

        section(ui, "FILE");
        let mut text = path.to_string_lossy().into_owned();
        ui.horizontal(|ui| {
            if ui.add(egui::TextEdit::singleline(&mut text).desired_width(ui.available_width() - 40.0)).changed() {
                path = std::path::PathBuf::from(&text);
            }
            if ui.button(icon::FOLDER_OPEN).on_hover_text("Choose where to save").clicked() {
                let mut d = rfd::FileDialog::new().set_title("Export").add_filter(s.format.label(), &[s.format.ext()]);
                if let Some(dir) = path.parent() {
                    d = d.set_directory(dir);
                }
                if let Some(name) = path.file_name() {
                    d = d.set_file_name(name.to_string_lossy());
                }
                if let Some(p) = d.save_file() {
                    path = halos_export::with_ext(&p, s.format);
                }
            }
        });
        if s.format == Format::PngSequence {
            let pattern = halos_export::sequence_pattern(&path);
            let first = pattern.file_name().map(|n| n.to_string_lossy().replace("%05d", "00001")).unwrap_or_default();
            ui.label(RichText::new(format!("One file per frame: {first}, …")).color(theme::TEXT_DIM));
        } else if path.is_file() {
            ui.label(RichText::new(format!("{}  Replaces the existing file", icon::WARNING)).color(Color32::from_rgb(230, 180, 80)));
        }
    });
    // A new format (picked here, by a preset or by an AI) gets its file extension.
    if ed.export_path_format != Some(s.format) {
        path = halos_export::with_ext(&path, s.format);
        ed.export_path_format = Some(s.format);
    }
    let summary = summary(s, sw, sh, srate);
    let settings = s.clone();
    ed.export_path = Some(path.clone());

    ui.add_space(16.0);
    ui.label(RichText::new(summary).color(theme::TEXT_DIM));
    ui.add_space(8.0);
    if let Some(x) = &mut ed.export {
        let label = if x.settings.format.kind() == Kind::Audio {
            "Mixing sound…".to_string()
        } else if x.next >= x.to {
            "Finishing the file…".to_string()
        } else {
            format!("Frame {} of {}", x.next - x.from + 1, x.to - x.from)
        };
        ui.label(label);
        ui.add(egui::ProgressBar::new(x.progress()).desired_height(8.0).animate(x.next >= x.to));
        ui.add_space(6.0);
        if ui.button("Cancel").clicked() {
            x.cancel();
        }
        return;
    }
    let ok = !path.as_os_str().is_empty() && path.is_absolute();
    let go = egui::Button::new(RichText::new(format!("{}  Export", icon::EXPORT)).size(15.0).strong().color(Color32::WHITE)).fill(theme::ACCENT).min_size(vec2(ui.available_width(), 38.0));
    if ui.add_enabled(ok, go).on_disabled_hover_text("Choose a full file path").clicked() {
        let range = match settings.format.kind() {
            Kind::Picture => {
                let at = ed.playhead.floor() as i64;
                Some((at, at + 1))
            }
            _ if ed.export_in_out => None,
            _ => Some((0, ed.seq().duration())),
        };
        ed.last_export = None;
        ed.export_request = Some(ExportRequest { path, settings, range, reply: None });
    }
    match &ed.last_export {
        Some(Ok(p)) => {
            ui.add_space(10.0);
            ui.label(RichText::new(format!("{}  Saved {}", icon::CHECK_CIRCLE, p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default())).color(Color32::from_rgb(110, 200, 140)));
            if ui.button(format!("{}  Show in folder", icon::FOLDER_OPEN)).clicked() {
                show_in_folder(p);
            }
        }
        Some(Err(e)) => {
            ui.add_space(10.0);
            ui.label(RichText::new(e).color(Color32::from_rgb(235, 110, 110)));
        }
        None => {}
    }
}

/// One line on what will be written, e.g. "1920 × 1080 · 30 fps · H.264 · AAC 192 kbps".
fn summary(s: &Settings, sw: u32, sh: u32, rate: halos_core::FrameRate) -> String {
    let (w, h) = s.size(sw, sh);
    let fps = format!("{:.3}", s.rate(rate)).trim_end_matches('0').trim_end_matches('.').to_string();
    let mut parts = Vec::new();
    match s.format.kind() {
        Kind::Audio => {}
        Kind::Picture => parts.push(format!("{w} × {h}")),
        _ => {
            parts.push(format!("{w} × {h}"));
            parts.push(format!("{fps} fps"));
        }
    }
    parts.push(s.format.label().to_string());
    if s.transparent && s.format.has_alpha() {
        parts.push("Transparent".into());
    }
    if s.wants_audio() {
        parts.push(match s.format {
            Format::Wav | Format::MovProres => "PCM sound".into(),
            Format::Webm => format!("Opus {} kbps", s.audio_kbps),
            Format::Mp3 => format!("{} kbps", s.audio_kbps),
            _ => format!("AAC {} kbps", s.audio_kbps),
        });
    }
    parts.join("  ·  ")
}

fn show_in_folder(p: &std::path::Path) {
    #[cfg(windows)]
    {
        let target = if p.exists() { p.to_path_buf() } else { halos_export::sequence_pattern(p).with_file_name(p.file_stem().map(|s| format!("{}_00001.png", s.to_string_lossy())).unwrap_or_default()) };
        let _ = std::process::Command::new("explorer").arg(format!("/select,{}", target.display())).spawn();
    }
    #[cfg(not(windows))]
    if let Some(d) = p.parent() {
        let _ = std::process::Command::new("xdg-open").arg(d).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_draws_every_format_and_fixes_the_extension() {
        let ctx = egui::Context::default();
        let mut ed = Editor::new(halos_core::Project::new("My Film"));
        ed.export_path = Some(std::path::PathBuf::from("C:/out/My Film.mp4"));
        for f in Format::ALL {
            ed.export_settings.format = f;
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0))), ..Default::default() }, |ui| show(ui, &mut ed));
            out.textures_delta.clear();
            assert_eq!(ed.export_path.as_ref().unwrap().extension().unwrap(), f.ext(), "{f:?}");
        }
        assert!(ed.export_request.is_none(), "nothing exports until Export is clicked");
    }

    #[test]
    fn summary_says_what_will_be_written() {
        let r = halos_core::FrameRate::FPS_30;
        assert_eq!(summary(&Settings { height: Some(720), ..Default::default() }, 1920, 1080, r), "1280 × 720  ·  30 fps  ·  MP4 · H.264  ·  AAC 192 kbps");
        assert_eq!(summary(&Settings { format: Format::Mp3, audio_kbps: 320, ..Default::default() }, 1920, 1080, r), "MP3  ·  320 kbps");
        assert_eq!(summary(&Settings { format: Format::Png, ..Default::default() }, 1920, 1080, r), "1920 × 1080  ·  PNG frame");
        assert_eq!(summary(&Settings { format: Format::Png, transparent: true, ..Default::default() }, 1920, 1080, r), "1920 × 1080  ·  PNG frame  ·  Transparent");
    }

    #[test]
    fn animation_export_page_shows_background_choice() {
        let ctx = egui::Context::default();
        let mut p = halos_core::Project::new("Anim");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        ed.export_settings.format = Format::Png;
        ed.export_settings.transparent = true;
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0))), ..Default::default() }, |ui| show(ui, &mut ed));
        out.textures_delta.clear();
        assert!(ed.export_settings.transparent, "PNG keeps transparency on Animation");

        // Switching to MP4 clears transparency since MP4 has no alpha.
        ed.export_settings.format = Format::Mp4;
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1600.0, 900.0))), ..Default::default() }, |ui| show(ui, &mut ed));
        out.textures_delta.clear();
        assert!(!ed.export_settings.transparent);
    }
}
