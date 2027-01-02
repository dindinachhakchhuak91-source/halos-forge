//! Inspector (transform of the selected clip), Properties and clip Effects tabs.

use egui_phosphor::regular as icon;
use halos_core::{Clip, ClipSource, Edit, FillKind, Id, MediaKind, ShapeKind, TrackKind};
use egui::{DragValue, RichText};

use crate::app::Editor;
use crate::panels::heading;
use crate::theme;

fn no_selection(ui: &mut egui::Ui) {
    ui.add_space(12.0);
    ui.label(RichText::new("Select a clip on the timeline").color(theme::TEXT_DIM));
}

fn multi_selection(ui: &mut egui::Ui, n: usize) {
    ui.add_space(12.0);
    ui.label(RichText::new(format!("{n} clips selected")).strong());
    ui.add_space(4.0);
    ui.label(RichText::new("Drag any of them to move the group. Del deletes, Shift+Del ripple deletes, C cuts them at the playhead, Esc clears the selection.").color(theme::TEXT_DIM));
}

/// The clip to show: the only one selected, or the clicked side of a video linked to its
/// sound. Otherwise it says what is selected.
fn shown_clip(ui: &mut egui::Ui, ed: &Editor) -> Option<Id> {
    let id = ed.single_selected();
    if id.is_none() {
        match ed.selection.len() {
            0 | 1 => no_selection(ui),
            n => multi_selection(ui, n),
        }
    }
    id
}

/// Font families installed here (looked up once).
fn installed_fonts() -> &'static [&'static str] {
    static FONTS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    FONTS.get_or_init(halos_core::fonts::installed)
}

pub fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([72.0, 20.0], egui::Label::new(RichText::new(label).color(theme::TEXT_DIM)));
        add(ui);
    });
}

pub fn ui(ui: &mut egui::Ui, ed: &mut Editor) {
    if let Some((clip, at_start)) = ed.picked_transition() {
        return crate::panels::look::transition_panel(ui, ed, clip, at_start);
    }
    let Some(id) = shown_clip(ui, ed) else { return };
    let Some((track, clip)) = ed.seq().find_clip(id) else { return no_selection(ui) };
    let (kind, locked, name) = (track.kind, track.locked, clip.name.clone());
    // Keyframe time of the playhead, relative to the clip start (clamped into the clip).
    let rel = (ed.playhead_frame() - clip.start).clamp(0, (clip.duration - 1).max(0));

    // A mask picked on the picture: only its controls.
    if let Some((_, mask)) = ed.picked_mask() {
        return mask_panel(ui, ed, id, mask, rel, locked);
    }

    ui.add_space(4.0);
    ui.label(RichText::new(format!("{}  {name}", source_icon(clip, kind))).strong());
    ui.separator();

    let adjustment = clip.source == ClipSource::Adjustment;
    if adjustment {
        ui.label(RichText::new("Its color and effects change every layer below it. Draw a mask to change only a part.").size(11.0).color(theme::TEXT_DIM));
    }
    if kind == TrackKind::Video {
        // Values as seen at the playhead; only cloned when something actually changes.
        let t = &clip.transform;
        let v0 = [t.pos_x.at(rel as f32), t.pos_y.at(rel as f32), t.scale.at(rel as f32), t.rotation.at(rel as f32), t.opacity.at(rel as f32)];
        let mut v = v0;
        let mut reset = false;
        egui::CollapsingHeader::new(RichText::new("Transform").strong()).default_open(true).show(ui, |ui| {
            ui.add_enabled_ui(!locked, |ui| {
                if !adjustment {
                    row(ui, "Position", |ui| {
                        ui.label("X");
                        ui.add(DragValue::new(&mut v[0]).speed(1.0).fixed_decimals(1));
                        ui.label("Y");
                        ui.add(DragValue::new(&mut v[1]).speed(1.0).fixed_decimals(1));
                    });
                    row(ui, "Scale", |ui| {
                        ui.add(DragValue::new(&mut v[2]).speed(0.5).range(0.0..=1000.0).fixed_decimals(1).suffix(" %"));
                    });
                    row(ui, "Rotation", |ui| {
                        ui.add(DragValue::new(&mut v[3]).speed(0.5).fixed_decimals(1).suffix(" °"));
                    });
                }
                row(ui, "Opacity", |ui| {
                    ui.add(egui::Slider::new(&mut v[4], 0.0..=100.0).fixed_decimals(1).suffix(" %"));
                });
                reset = ui.small_button("Reset").clicked();
            });
        });
        if v != v0 || reset {
            let mut c = clip.clone();
            if reset {
                c.transform = halos_core::Transform::default();
            } else {
                let t = &mut c.transform;
                for (p, (new, old)) in [&mut t.pos_x, &mut t.pos_y, &mut t.scale, &mut t.rotation, &mut t.opacity].into_iter().zip(v.iter().zip(v0)) {
                    if *new != old {
                        p.set_at(rel, *new);
                    }
                }
            }
            // One undo step per drag/typing session on this clip's transform.
            let key = egui::Id::unique(("transform", id)).value();
            ed.edit_merging(Edit::ReplaceClip { clip: c }, Some(key));
        }
        source_section(ui, ed, id, locked);
        crate::panels::look::picture_sections(ui, ed, id, rel, locked);
        let n = ed.seq().find_clip(id).map_or(0, |(_, c)| c.masks.len());
        if n > 0 {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("{} {n} mask{} — click one on the picture to edit it", icon::PEN_NIB, if n == 1 { "" } else { "s" })).size(11.0).color(theme::TEXT_DIM));
        }
    } else {
        crate::panels::look::sound_sections(ui, ed, id, locked);
    }
}

fn source_icon(clip: &Clip, kind: TrackKind) -> &'static str {
    match &clip.source {
        _ if kind == TrackKind::Audio => icon::WAVEFORM,
        ClipSource::Shape { kind, .. } => crate::panels::canvas::shape_icon(*kind),
        ClipSource::Title { .. } => icon::TEXT_T,
        ClipSource::Color { .. } => icon::PAINT_BUCKET,
        ClipSource::Adjustment => icon::SLIDERS_HORIZONTAL,
        ClipSource::Media(_) => icon::FILM_STRIP,
    }
}

/// Applies a changed copy of the clip as one undo step per drag/typing session.
pub fn replace(ed: &mut Editor, clip: Clip, section: &str) {
    let key = egui::Id::unique((section, clip.id)).value();
    ed.edit_merging(Edit::ReplaceClip { clip }, Some(key));
}

fn color_row(ui: &mut egui::Ui, label: &str, c: &mut [u8; 4]) {
    row(ui, label, |ui| {
        ui.color_edit_button_srgba_unmultiplied(c);
    });
}

/// Settings of generated clips: title text, shape size and look, solid color.
fn source_section(ui: &mut egui::Ui, ed: &mut Editor, id: Id, locked: bool) {
    let Some((_, clip)) = ed.seq().find_clip(id) else { return };
    let mut c = clip.clone();
    let mut browse = false;
    let title = match &c.source {
        ClipSource::Title { .. } => "Text",
        ClipSource::Shape { .. } => "Shape",
        ClipSource::Color { .. } => "Solid Color",
        ClipSource::Media(_) | ClipSource::Adjustment => return,
    };
    egui::CollapsingHeader::new(RichText::new(title).strong()).default_open(true).show(ui, |ui| {
        ui.add_enabled_ui(!locked, |ui| match &mut c.source {
            ClipSource::Title { style, .. } => {
                // The text itself is typed on the picture (Text tool, or double-click).
                row(ui, "Font", |ui| {
                    let shown = if halos_core::fonts::is_file(&style.font) {
                        std::path::Path::new(&style.font).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
                    } else {
                        style.font.clone()
                    };
                    egui::ComboBox::from_id_salt(("title_font", id)).selected_text(shown).width(150.0).height(320.0).show_ui(ui, |ui| {
                        for name in installed_fonts() {
                            ui.selectable_value(&mut style.font, name.to_string(), *name);
                        }
                        ui.separator();
                        if ui.button(format!("{}  Font file…", icon::FOLDER_OPEN)).clicked() {
                            if let Some(f) = rfd::FileDialog::new().add_filter("Fonts", &["ttf", "otf", "ttc"]).pick_file() {
                                style.font = f.to_string_lossy().into_owned();
                            }
                        }
                    });
                });
                row(ui, "Size", |ui| {
                    ui.add(DragValue::new(&mut style.size).speed(0.5).range(4.0..=1000.0).suffix(" px"));
                });
                row(ui, "Style", |ui| {
                    ui.toggle_value(&mut style.bold, RichText::new("B").strong());
                    ui.toggle_value(&mut style.italic, RichText::new("I").italics());
                });
                color_row(ui, "Color", &mut style.color);
                // The box behind the text: the same fills as a shape.
                let mut bs = style.background_shape(0.0, 0.0);
                fill_rows(ui, &ed.project, id, "Background", &mut bs, &mut browse);
                style.set_background_fill(&bs);
                if style.background {
                    row(ui, "Padding", |ui| {
                        ui.add(DragValue::new(&mut style.background_padding).speed(0.5).range(0.0..=400.0).suffix(" px"));
                    });
                    row(ui, "Corners", |ui| {
                        let mut r = style.background_radius.unwrap_or(style.background_padding * 0.5);
                        if ui.add(DragValue::new(&mut r).speed(0.5).range(0.0..=1000.0).suffix(" px")).changed() {
                            style.background_radius = Some(r);
                        }
                    });
                }
            }
            ClipSource::Shape { kind, style } => {
                row(ui, "Shape", |ui| {
                    egui::ComboBox::from_id_salt(("shape_kind", id)).selected_text(kind.label()).show_ui(ui, |ui| {
                        for k in ShapeKind::ALL {
                            ui.selectable_value(kind, k, format!("{}  {}", crate::panels::canvas::shape_icon(k), k.label()));
                        }
                    });
                });
                row(ui, "Size", |ui| {
                    ui.label("W");
                    ui.add(DragValue::new(&mut style.width).speed(1.0).fixed_decimals(0));
                    ui.label("H");
                    ui.add(DragValue::new(&mut style.height).speed(1.0).fixed_decimals(0));
                });
                if *kind != ShapeKind::Line {
                    fill_rows(ui, &ed.project, id, "Fill", style, &mut browse);
                    row(ui, "Feather", |ui| {
                        ui.add(DragValue::new(&mut style.feather).speed(0.5).range(0.0..=1000.0).suffix(" px"));
                    });
                    row(ui, "Invert", |ui| {
                        ui.checkbox(&mut style.invert, "").on_hover_text("Fill everything except the shape");
                    });
                }
                row(ui, "Stroke", |ui| {
                    ui.checkbox(&mut style.stroke, "");
                    ui.add_enabled_ui(style.stroke, |ui| {
                        ui.add(DragValue::new(&mut style.stroke_width).speed(0.2).range(0.0..=200.0).suffix(" px"));
                        ui.color_edit_button_srgba_unmultiplied(&mut style.stroke_color);
                    });
                });
                match kind {
                    ShapeKind::Rectangle => row(ui, "Corners", |ui| {
                        ui.add(DragValue::new(&mut style.corner_radius).speed(0.5).range(0.0..=2000.0).suffix(" px"));
                    }),
                    ShapeKind::Polygon => row(ui, "Sides", |ui| {
                        ui.add(DragValue::new(&mut style.sides).range(3..=64));
                    }),
                    ShapeKind::Star => {
                        row(ui, "Points", |ui| {
                            ui.add(DragValue::new(&mut style.sides).range(3..=64));
                        });
                        row(ui, "Inner", |ui| {
                            ui.add(egui::Slider::new(&mut style.inner_ratio, 0.05..=1.0).fixed_decimals(2));
                        });
                    }
                    _ => {}
                }
            }
            ClipSource::Color { rgba } => color_row(ui, "Color", rgba),
            ClipSource::Media(_) | ClipSource::Adjustment => {}
        });
    });
    // Picking a file to fill the shape with: import it, then use it.
    if browse
        && let Some(path) = rfd::FileDialog::new()
            .add_filter("Pictures and videos", &["png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "gif", "mp4", "mov", "mkv", "avi", "webm", "m4v"])
            .pick_file()
        && let Some(m) = crate::panels::media::import_one(ed, path)
    {
        match &mut c.source {
            ClipSource::Shape { style, .. } => {
                style.fill_media = Some(m);
                style.fill_kind = FillKind::Media;
                style.fill = true;
            }
            ClipSource::Title { style, .. } => {
                style.background_media = Some(m);
                style.background_fill = FillKind::Media;
                style.background = true;
            }
            _ => {}
        }
    }
    if let ClipSource::Title { text, .. } = &c.source {
        // The clip is named after its text, as on the timeline.
        if !text.trim().is_empty() {
            c.name = text.lines().next().unwrap_or_default().trim().to_string();
        }
    }
    if ed.seq().find_clip(id).is_some_and(|(_, old)| *old != c) {
        replace(ed, c, "source");
    }
}

/// Fill controls of a shape: on/off, kind, and that kind's settings.
/// Fill controls (on/off, color, gradients, picture) for a shape, or a title's box.
fn fill_rows(ui: &mut egui::Ui, project: &halos_core::Project, id: Id, label: &str, style: &mut halos_core::ShapeStyle, browse: &mut bool) {
    row(ui, label, |ui| {
        // "None" turns the fill off; any other choice turns it on.
        let shown = if style.fill { style.fill_kind.label() } else { "None" };
        egui::ComboBox::from_id_salt(("fill_kind", label, id)).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(!style.fill, "None").clicked() {
                style.fill = false;
            }
            for k in FillKind::ALL {
                if ui.selectable_label(style.fill && style.fill_kind == k, k.label()).clicked() {
                    style.fill = true;
                    style.fill_kind = k;
                }
            }
        });
    });
    if !style.fill {
        return;
    }
    match style.fill_kind {
        FillKind::Solid => color_row(ui, "Color", &mut style.fill_color),
        FillKind::Linear | FillKind::Radial => {
            row(ui, "Colors", |ui| {
                ui.color_edit_button_srgba_unmultiplied(&mut style.fill_color);
                ui.label(RichText::new(icon::ARROW_RIGHT).color(theme::TEXT_DIM));
                ui.color_edit_button_srgba_unmultiplied(&mut style.fill_color2);
                if ui.small_button(icon::ARROWS_LEFT_RIGHT).on_hover_text("Swap").clicked() {
                    std::mem::swap(&mut style.fill_color, &mut style.fill_color2);
                }
            });
            if style.fill_kind == FillKind::Linear {
                row(ui, "Angle", |ui| {
                    ui.add(DragValue::new(&mut style.gradient_angle).speed(1.0).range(-360.0..=360.0).suffix(" °"));
                });
            }
        }
        FillKind::Media => row(ui, "Source", |ui| {
            let name = style.fill_media.and_then(|m| project.media(m)).map_or("None", |m| m.name.as_str());
            egui::ComboBox::from_id_salt(("fill_media", id)).selected_text(name).width(120.0).show_ui(ui, |ui| {
                for m in project.media.iter().filter(|m| matches!(m.kind, MediaKind::Video | MediaKind::Image)) {
                    let glyph = if m.kind == MediaKind::Video { icon::FILM_STRIP } else { icon::IMAGE };
                    ui.selectable_value(&mut style.fill_media, Some(m.id), format!("{glyph}  {}", m.name));
                }
            });
            if ui.button(icon::FOLDER_OPEN).on_hover_text("Pick a file").clicked() {
                *browse = true;
            }
        }),
    }
}

/// The right-click menu of a mask. Returns true when Delete was chosen.
pub fn mask_menu(ui: &mut egui::Ui) -> bool {
    let del = ui.button(format!("{}  Delete Mask", icon::TRASH)).clicked();
    if del {
        ui.close();
    }
    del
}

/// The mask picked on the picture: its name, path keyframes and delete.
fn mask_panel(ui: &mut egui::Ui, ed: &mut Editor, id: Id, mask: Id, rel: halos_core::Frame, locked: bool) {
    let Some((_, clip)) = ed.seq().find_clip(id) else { return };
    let mut c = clip.clone();
    let start = c.start;
    let Some(i) = c.masks.iter().position(|m| m.id == mask) else { return };
    let mut jump = None;
    let mut remove = false;
    ui.add_space(4.0);
    let head = ui.add(egui::Label::new(RichText::new(format!("{}  {}", icon::PEN_NIB, c.masks[i].name)).strong()).sense(egui::Sense::click()));
    ui.label(RichText::new(format!("on {}", c.name)).size(11.0).color(theme::TEXT_DIM));
    // Right-click the mask's name for Delete.
    head.context_menu(|ui| {
        if !locked && mask_menu(ui) {
            remove = true;
        }
    });
    ui.separator();
    egui::CollapsingHeader::new(RichText::new("Mask").strong()).default_open(true).show(ui, |ui| {
        ui.add_enabled_ui(!locked, |ui| {
            let m = &mut c.masks[i];
            row(ui, "Name", |ui| {
                ui.add(egui::TextEdit::singleline(&mut m.name).desired_width(120.0));
            });
            // A rotoscope has a section of its own.
            if m.roto.is_none() {
                row(ui, "Path", |ui| {
                    // Stopwatch: keyframe the path (then every change at the playhead makes
                    // or updates a keyframe).
                    let animated = m.path.is_animated();
                    let sw = egui::Button::new(RichText::new(icon::TIMER).color(if animated { theme::ACCENT_TEXT } else { theme::TEXT_DIM })).frame(false);
                    if ui.add(sw).on_hover_text(if animated { "Stop animating the path" } else { "Animate the path" }).clicked() {
                        m.path.toggle_animation(rel);
                    }
                    if animated {
                        let nav = |ui: &mut egui::Ui, glyph: &str, tip: &str, enabled: bool| ui.add_enabled(enabled, egui::Button::new(glyph).frame(false)).on_hover_text(tip).clicked();
                        if nav(ui, icon::CARET_LEFT, "Previous keyframe", m.path.prev_key(rel).is_some()) {
                            jump = m.path.prev_key(rel);
                        }
                        let on_key = m.path.key_index(rel).is_some();
                        let diamond = RichText::new(if on_key { icon::DIAMOND } else { icon::PLUS }).color(if on_key { theme::ACCENT_TEXT } else { theme::TEXT });
                        if ui.add(egui::Button::new(diamond).frame(false)).on_hover_text(if on_key { "Remove this keyframe" } else { "Add a keyframe here" }).clicked() {
                            m.path.toggle_key(rel);
                        }
                        if nav(ui, icon::CARET_RIGHT, "Next keyframe", m.path.next_key(rel).is_some()) {
                            jump = m.path.next_key(rel);
                        }
                    }
                });
                let n = m.path.at(rel as f32).points.len();
                let keys = m.path.keys.len();
                ui.label(RichText::new(format!("{n} points{}", if keys > 0 { format!(" · {keys} keyframes") } else { String::new() })).size(11.0).color(theme::TEXT_DIM));
            }
            row(ui, "Invert", |ui| {
                ui.checkbox(&mut m.invert, "");
            });
            row(ui, "Feather", |ui| {
                ui.add(DragValue::new(&mut m.feather).speed(0.5).range(0.0..=1000.0).suffix(" px"));
            });
            row(ui, "Fill", |ui| {
                ui.checkbox(&mut m.fill, "");
                ui.add_enabled_ui(m.fill, |ui| ui.color_edit_button_srgba_unmultiplied(&mut m.fill_color));
            });
            row(ui, "Stroke", |ui| {
                ui.checkbox(&mut m.stroke, "");
                ui.add_enabled_ui(m.stroke, |ui| {
                    ui.add(DragValue::new(&mut m.stroke_width).speed(0.2).range(0.0..=200.0).suffix(" px"));
                    ui.color_edit_button_srgba_unmultiplied(&mut m.stroke_color);
                });
            });
        });
    });
    if c.masks[i].roto.is_some() {
        egui::CollapsingHeader::new(RichText::new("Rotoscope").strong()).default_open(true).show(ui, |ui| {
            crate::panels::roto::panel(ui, ed, id, mask, locked);
        });
        // It may have been changed there.
        if ed.seq().find_clip(id).is_none_or(|(_, now)| !now.masks.iter().any(|m| m.id == mask)) {
            return;
        }
    }
    if remove {
        ed.delete_picked_mask();
        return;
    }
    if let Some(f) = jump {
        ed.playhead = (start + f) as f64;
    }
    if ed.seq().find_clip(id).is_some_and(|(_, old)| *old != c) {
        replace(ed, c, "masks");
    }
}

pub fn properties(ui: &mut egui::Ui, ed: &mut Editor) {
    let seq = ed.seq();
    let rate = seq.rate;
    ui.add_space(4.0);
    if let Some((track, clip)) = ed.single_selected().and_then(|id| seq.find_clip(id)) {
        heading(ui, "CLIP");
        egui::Grid::new("clip_props").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            let src = match &clip.source {
                ClipSource::Media(m) => ed.project.media(*m).map(|m| m.name.clone()).unwrap_or_default(),
                ClipSource::Title { .. } => "Title generator".into(),
                ClipSource::Color { .. } => "Solid color".into(),
                ClipSource::Adjustment => "Adjustment layer".into(),
                ClipSource::Shape { kind, .. } => format!("{} shape", kind.label()),
            };
            for (k, v) in [
                ("Name", clip.name.clone()),
                ("Source", src),
                ("Track", track.name.clone()),
                ("Start", rate.timecode(clip.start)),
                ("End", rate.timecode(clip.end())),
                ("Duration", rate.timecode(clip.duration)),
                ("Source In", rate.timecode(clip.source_in)),
            ] {
                ui.label(RichText::new(k).color(theme::TEXT_DIM));
                ui.label(v);
                ui.end_row();
            }
        });
        ui.add_space(10.0);
    }
    heading(ui, "SEQUENCE");
    egui::Grid::new("seq_props").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        for (k, v) in [
            ("Name", seq.name.clone()),
            ("Resolution", format!("{} × {}", seq.width, seq.height)),
            ("Frame rate", format!("{:.3} fps", rate.as_f64())),
            ("Audio", format!("{} Hz", seq.sample_rate)),
            ("Duration", rate.timecode(seq.duration())),
            ("Tracks", format!("{} video, {} audio", seq.tracks_of(TrackKind::Video).count(), seq.tracks_of(TrackKind::Audio).count())),
        ] {
            ui.label(RichText::new(k).color(theme::TEXT_DIM));
            ui.label(v);
            ui.end_row();
        }
    });
}

/// Advance Lighting's Quality list, its AI map and its normal map. A quality this computer
/// can't run is grayed out, with a note saying what it needs. True when a map of the clip
/// is wanted.
fn light_controls(ui: &mut egui::Ui, ed: &mut Editor, clip: &Clip, fx: &mut halos_core::Effect, rel: i64) -> Option<halos_effects::light::Quality> {
    use halos_effects::light::{self, Availability, Quality};
    let small = |t: String| RichText::new(t).size(11.0).color(theme::TEXT_DIM);
    let asked = Quality::from_value(fx.params.first().map_or(0.0, |p| p.at(rel as f32)));
    let mut pick = asked;
    row(ui, "Quality", |ui| {
        egui::ComboBox::from_id_salt(("fx_light_quality", fx.id)).selected_text(asked.name()).show_ui(ui, |ui| {
            for q in Quality::ALL {
                let a = light::availability(q);
                // One that only has to be downloaded can be picked: below it is the download.
                let mut b = egui::Button::selectable(pick == q, q.name());
                if matches!(a, Availability::NeedsModel(_)) {
                    b = b.shortcut_text(format!("{}  {}", icon::DOWNLOAD_SIMPLE, crate::encore::mb(crate::encore::left(if q == Quality::Detailed { halos_encore::Part::LightDetailed } else { halos_encore::Part::Light }))));
                }
                let r = ui.add_enabled(!matches!(a, Availability::NeedsGpu(_)), b);
                if r.clicked() {
                    pick = q;
                }
                if !a.ready() {
                    r.on_hover_text(a.note()).on_disabled_hover_text(a.note());
                }
            }
        });
    });
    if pick != asked
        && let Some(p) = fx.params.first_mut()
    {
        p.set_at(rel, pick as usize as f32);
    }
    let mut want = None;
    let a = light::availability(pick);
    let mapped = halos_core::light_map(&ed.project, &fx.text).is_some_and(|m| m.suits(pick as usize as f32));
    if pick == Quality::Standard {
        // What the grayed-out ones need, in short; the whole note shows on hover.
        for (q, a) in Quality::ALL.map(|q| (q, light::availability(q))).iter().filter(|(_, a)| matches!(a, Availability::NeedsGpu(_))) {
            ui.label(small(q.short_note(a))).on_hover_text(a.note());
        }
    } else if let Some(job) = ed.light_job.as_ref().filter(|j| j.clip == clip.id) {
        let done = job.work.progress.get() as f32;
        row(ui, "", |ui| {
            ui.add(egui::ProgressBar::new(done).desired_width(120.0).desired_height(6.0));
            if ui.small_button("Cancel").clicked() {
                job.work.stop();
            }
        });
        ui.label(small(halos_encore::waiting().unwrap_or_else(|| format!("Making the map… {:.0}%", done * 100.0))));
    } else {
        let whole = mapped && {
            let ctx = ui.ctx().clone();
            halos_agent::light_tools::has_map(&crate::agent::Live { ed, ctx: &ctx }, clip, &fx.text, pick)
        };
        if let Availability::NeedsGpu(n) = &a {
            // Made on another computer: a map that came along still works.
            if !mapped {
                ui.label(small(format!("Shown as Standard here. {n}")));
            }
        } else if !matches!(clip.source, ClipSource::Media(_)) {
            ui.label(small("Only pictures and videos have AI maps. Shown as Standard.".into()));
        } else if !whole && !crate::encore::offer(ui, if pick == Quality::Detailed { halos_encore::Part::LightDetailed } else { halos_encore::Part::Light }, &format!("Download Advance Lighting, {}", pick.name())) {
            ui.label(small("Shown as Standard until then.".into()));
        } else if !whole {
            row(ui, "", |ui| {
                let busy = ed.light_job.is_some();
                let name = if mapped { "Make Map Again" } else { "Make Map" };
                let r = ui.add_enabled(!busy, egui::Button::new(name)).on_disabled_hover_text("Another map is being made");
                if r.clicked() {
                    want = Some(pick);
                }
            });
            ui.label(small(if mapped { "The clip is longer than its map.".into() } else { "Shown as Standard until the map is made.".into() }));
        }
    }
    row(ui, "Normal map", |ui| {
        let now = halos_core::light_map(&ed.project, &fx.text).filter(|m| m.suits(pick as usize as f32)).map(|m| m.media);
        let name = now.and_then(|id| ed.project.media(id)).map_or("From the picture".to_string(), |m| m.name.clone());
        egui::ComboBox::from_id_salt(("fx_light_map", fx.id)).selected_text(name).width(150.0).truncate().show_ui(ui, |ui| {
            if ui.selectable_label(now.is_none(), "From the picture").clicked() {
                fx.text.clear();
            }
            for m in ed.project.media.iter().filter(|m| m.kind != halos_core::MediaKind::Audio) {
                // The one in use stays as it is: it may know where in the clip it begins.
                if ui.selectable_label(now == Some(m.id), &m.name).clicked() && now != Some(m.id) {
                    fx.text = m.id.0.to_string();
                }
            }
        });
    });
    want
}

pub fn clip_effects(ui: &mut egui::Ui, ed: &mut Editor) {
    use halos_effects::catalog;
    let Some(id) = shown_clip(ui, ed) else { return };
    let Some((track, clip)) = ed.seq().find_clip(id) else { return no_selection(ui) };
    let (locked, clip) = (track.locked, clip.clone());
    let rel = (ed.playhead_frame() - clip.start).clamp(0, (clip.duration - 1).max(0));
    ui.add_space(4.0);
    ui.label(RichText::new(format!("{}  {}", icon::MAGIC_WAND, clip.name)).strong());
    ui.separator();
    if clip.effects.is_empty() {
        ui.label(RichText::new("No effects. Drag one from the Effects list onto the clip.").color(theme::TEXT_DIM));
        return;
    }
    let mut c = clip.clone();
    let mut remove = None;
    let mut map = None;
    ui.add_enabled_ui(!locked, |ui| {
        for (i, fx) in c.effects.iter_mut().enumerate() {
            let spec = catalog::effect(&fx.kind);
            let name = spec.map_or(fx.kind.as_str(), |s| s.name);
            let head = egui::CollapsingHeader::new(RichText::new(name).strong()).id_salt(("clip_fx", fx.id)).default_open(true).show(ui, |ui| {
                row(ui, "On", |ui| {
                    ui.checkbox(&mut fx.enabled, "");
                });
                if !catalog::is_ready(&fx.kind) {
                    ui.label(RichText::new("Not working yet").size(11.0).color(theme::TEXT_DIM));
                }
                if fx.kind == "lut" {
                    row(ui, "File", |ui| {
                        let name = std::path::Path::new(&fx.text).file_name().map_or("Choose…".into(), |n| n.to_string_lossy().into_owned());
                        if ui.button(format!("{}  {name}", icon::FOLDER_OPEN)).clicked()
                            && let Some(f) = rfd::FileDialog::new().add_filter("LUT", &["cube"]).pick_file()
                        {
                            fx.text = f.to_string_lossy().into_owned();
                        }
                    });
                    if !fx.text.is_empty()
                        && let Err(e) = halos_effects::color::load_lut(&fx.text)
                    {
                        ui.label(RichText::new(e).size(11.0).color(theme::TEXT_DIM));
                    }
                }
                let lighting = fx.kind == halos_effects::light::ID;
                if lighting {
                    map = light_controls(ui, ed, &clip, fx, rel).or(map);
                }
                let flare = fx.kind == halos_effects::flare::ID;
                if flare {
                    crate::panels::flare::controls(ui, fx, rel);
                }
                for pi in 0..if flare { 0 } else { fx.params.len() } {
                    // Advance Lighting draws its own Quality list, with what each needs.
                    if lighting && pi == halos_effects::light::p::QUALITY {
                        continue;
                    }
                    let ps = spec.and_then(|s| s.params.get(pi));
                    let label = ps.map_or("Value", |s| s.name);
                    match ps.map(|s| s.kind) {
                        // A color is three params in a row (R, G, B): one picker.
                        Some(catalog::Kind::Color(0)) if pi + 2 < fx.params.len() => {
                            let mut rgb = [0, 1, 2].map(|i| fx.params[pi + i].at(rel as f32).round().clamp(0.0, 255.0) as u8);
                            row(ui, label, |ui| {
                                if ui.color_edit_button_srgb(&mut rgb).changed() {
                                    for (i, v) in rgb.into_iter().enumerate() {
                                        fx.params[pi + i].set_at(rel, v as f32);
                                    }
                                }
                            });
                            continue;
                        }
                        Some(catalog::Kind::Color(_)) => continue,
                        _ => {}
                    }
                    let p = &mut fx.params[pi];
                    let now = p.at(rel as f32);
                    row(ui, label, |ui| {
                        match ps.map(|s| s.kind) {
                            Some(catalog::Kind::Choice(opts)) => {
                                let mut k = (now.round().max(0.0) as usize).min(opts.len() - 1);
                                egui::ComboBox::from_id_salt(("fx_choice", fx.id, pi)).selected_text(opts[k]).show_ui(ui, |ui| {
                                    for (j, o) in opts.iter().enumerate() {
                                        ui.selectable_value(&mut k, j, *o);
                                    }
                                });
                                if k as f32 != now.round() {
                                    p.set_at(rel, k as f32);
                                }
                            }
                            Some(catalog::Kind::Toggle) => {
                                let mut on = now >= 0.5;
                                if ui.checkbox(&mut on, "").changed() {
                                    p.set_at(rel, if on { 1.0 } else { 0.0 });
                                }
                            }
                            _ => {
                                crate::panels::look::key_buttons(ui, p, rel);
                                let (min, max, unit) = ps.map_or((f32::MIN, f32::MAX, ""), |s| (s.min, s.max, s.unit));
                                let mut v = now;
                                if ui.add(DragValue::new(&mut v).speed(((max - min) / 200.0).clamp(0.05, 5.0)).range(min..=max).fixed_decimals(1).suffix(format!(" {unit}"))).changed() {
                                    p.set_at(rel, v);
                                }
                            }
                        }
                    });
                }
                if fx.kind == halos_core::SMOOTH_SLOWMO && clip.speed >= 100.0 && !clip.freeze {
                    ui.label(RichText::new("Set the clip's Speed below 100 % to see it").size(11.0).color(theme::TEXT_DIM));
                }
                if let Some(s) = spec {
                    ui.label(RichText::new(s.about).size(11.0).color(theme::TEXT_DIM));
                }
            });
            head.header_response.context_menu(|ui| {
                if ui.button(format!("{}  Remove Effect", icon::TRASH)).clicked() {
                    remove = Some(i);
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = remove {
        c.effects.remove(i);
    }
    if c != clip {
        replace(ed, c, "clip_fx");
    }
    if let Some(q) = map {
        ed.make_light_map(ui.ctx(), id, q);
    }
}
