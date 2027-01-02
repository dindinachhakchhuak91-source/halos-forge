//! Inspector sections for how a clip looks, plays and sounds: blend, crop, color, speed,
//! transitions and volume.

use egui::{Color32, DragValue, Pos2, RichText, Sense, Stroke, vec2};
use egui_phosphor::regular as icon;
use halos_core::{BlendMode, Clip, ClipSource, ColorCorrect, Crop, FitMode, Frame, Id, MediaKind, Param, Smooth, TrackKind, Transition};

use crate::app::Editor;
use crate::panels::inspector::{replace, row};
use crate::theme;

/// A collapsible section; its title is highlighted while `on` (it changes the clip).
fn section(ui: &mut egui::Ui, title: &str, on: bool, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    let text = RichText::new(title).strong();
    egui::CollapsingHeader::new(if on { text.color(theme::ACCENT_TEXT) } else { text }).id_salt(("look", title)).default_open(open).show(ui, add);
}

/// The stopwatch (animate) and, once animated, the button that adds or removes the
/// keyframe at `rel`.
pub fn key_buttons(ui: &mut egui::Ui, p: &mut Param, rel: Frame) {
    let animated = p.is_animated();
    let sw = egui::Button::new(RichText::new(icon::TIMER).color(if animated { theme::ACCENT_TEXT } else { theme::TEXT_DIM })).frame(false);
    if ui.add(sw).on_hover_text(if animated { "Stop animating (keeps the value here)" } else { "Animate: keyframe this value" }).clicked() {
        p.toggle_animation(rel);
    }
    if p.is_animated() {
        let here = p.key_index(rel).is_some();
        let d = egui::Button::new(RichText::new(if here { icon::DIAMOND } else { icon::PLUS }).color(if here { theme::ACCENT_TEXT } else { theme::TEXT_DIM })).frame(false);
        if ui.add(d).on_hover_text(if here { "Remove the keyframe here" } else { "Add a keyframe here" }).clicked() {
            p.toggle_key(rel);
        }
    }
}

/// A slider for an animatable value; double-click its label to reset it.
fn slider(ui: &mut egui::Ui, label: &str, p: &mut Param, rel: Frame, range: std::ops::RangeInclusive<f32>, neutral: f32, unit: &str) {
    ui.horizontal(|ui| {
        let l = ui.add_sized([72.0, 20.0], egui::Label::new(RichText::new(label).color(theme::TEXT_DIM)).sense(Sense::click()));
        if l.on_hover_text("Double-click to reset").double_clicked() {
            p.set_at(rel, neutral);
        }
        let mut v = p.at(rel as f32);
        ui.spacing_mut().slider_width = (ui.available_width() - 104.0).clamp(40.0, 220.0);
        let digits = if range.end() - range.start() <= 20.0 { 2 } else { 0 };
        if ui.add(egui::Slider::new(&mut v, range).max_decimals(digits).suffix(unit)).changed() {
            p.set_at(rel, v);
        }
        key_buttons(ui, p, rel);
    });
}

/// Applies `c` if it differs from the clip in the sequence.
fn commit(ed: &mut Editor, c: Clip, what: &str) {
    if ed.seq().find_clip(c.id).is_some_and(|(_, old)| *old != c) {
        replace(ed, c, what);
    }
}

/// Everything below Transform and the clip's own settings, for a clip on a video track.
pub fn picture_sections(ui: &mut egui::Ui, ed: &mut Editor, id: Id, rel: Frame, locked: bool) {
    let Some((_, clip)) = ed.seq().find_clip(id) else { return };
    let mut c = clip.clone();
    let kind = match &c.source {
        ClipSource::Media(m) => ed.project.media(*m).map(|m| m.kind),
        _ => None,
    };
    let adjustment = c.source == ClipSource::Adjustment;
    ui.add_enabled_ui(!locked, |ui| {
        color(ui, &mut c, rel);
        section(ui, "Crop", !c.crop.is_identity(), false, |ui| {
            let k = &mut c.crop;
            for (label, p) in [("Left", &mut k.left), ("Right", &mut k.right), ("Top", &mut k.top), ("Bottom", &mut k.bottom)] {
                slider(ui, label, p, rel, 0.0..=100.0, 0.0, " %");
            }
            slider(ui, "Feather", &mut k.feather, rel, 0.0..=200.0, 0.0, " px");
            if ui.small_button("Reset").clicked() {
                *k = Crop::default();
            }
        });
        if !adjustment {
            section(ui, "Blend", c.blend != BlendMode::Normal, false, |ui| {
                row(ui, "Mode", |ui| {
                    egui::ComboBox::from_id_salt(("blend", id)).selected_text(c.blend.label()).show_ui(ui, |ui| {
                        for b in BlendMode::ALL {
                            ui.selectable_value(&mut c.blend, b, b.label());
                        }
                    });
                });
                if kind.is_some() {
                    row(ui, "Fit", |ui| {
                        for (f, name, tip) in [
                            (FitMode::Fit, "Fit", "Show all of it"),
                            (FitMode::Fill, "Fill", "Fill the frame, cutting what sticks out"),
                            (FitMode::Stretch, "Stretch", "Stretch it to the frame"),
                            (FitMode::Original, "1:1", "Its own size in pixels"),
                        ] {
                            ui.selectable_value(&mut c.fit, f, name).on_hover_text(tip);
                        }
                    });
                }
            });
        }
    });
    commit(ed, c, "look");
    if kind == Some(MediaKind::Video) {
        speed(ui, ed, id, locked);
    }
    transitions(ui, ed, id, locked);
}

/// Volume, fades, speed and transitions, for a clip on an audio track.
pub fn sound_sections(ui: &mut egui::Ui, ed: &mut Editor, id: Id, locked: bool) {
    let Some((_, clip)) = ed.seq().find_clip(id) else { return };
    let mut c = clip.clone();
    let max = ed.seq().rate.frames_to_seconds(c.duration) as f32;
    ui.add_enabled_ui(!locked, |ui| {
        section(ui, "Volume", false, true, |ui| {
            row(ui, "Volume", |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() - 72.0).clamp(40.0, 260.0);
                ui.add(egui::Slider::new(&mut c.volume_db, -60.0..=15.0).max_decimals(1).suffix(" dB"));
                if c.volume_db != 0.0 && ui.small_button(icon::ARROW_COUNTER_CLOCKWISE).on_hover_text("Reset to 0 dB").clicked() {
                    c.volume_db = 0.0;
                }
            });
            // Fades are kept as the clip's Fade effect.
            let at = c.effects.iter().position(|e| e.kind == "audio_fade");
            let old = at.map_or([0.0, 0.0], |i| [0, 1].map(|k| c.effects[i].params.get(k).map_or(0.0, |p| p.value)));
            let mut v = old;
            for (label, x) in ["Fade in", "Fade out"].into_iter().zip(&mut v) {
                row(ui, label, |ui| {
                    ui.add(DragValue::new(x).speed(0.02).range(0.0..=max).max_decimals(2).suffix(" s"));
                });
            }
            if v != old {
                match at {
                    Some(i) if v == [0.0, 0.0] => {
                        c.effects.remove(i);
                    }
                    Some(i) => {
                        c.effects[i].enabled = true;
                        c.effects[i].params = v.map(Param::new).to_vec();
                    }
                    None => c.effects.extend(halos_agent::tools::new_effect("audio_fade", Some(&v))),
                }
            }
        });
    });
    commit(ed, c, "sound");
    speed(ui, ed, id, locked);
    transitions(ui, ed, id, locked);
}

fn color(ui: &mut egui::Ui, c: &mut Clip, rel: Frame) {
    let on = c.color.enabled && !c.color.is_identity();
    section(ui, "Color", on, false, |ui| {
        let k = &mut c.color;
        ui.horizontal(|ui| {
            ui.checkbox(&mut k.enabled, "On").on_hover_text("Turn off to compare with the original");
            if ui.small_button("Reset").clicked() {
                *k = ColorCorrect::default();
            }
        });
        ui.add_enabled_ui(k.enabled, |ui| {
            slider(ui, "Exposure", &mut k.exposure, rel, -5.0..=5.0, 0.0, "");
            slider(ui, "Contrast", &mut k.contrast, rel, -100.0..=100.0, 0.0, "");
            slider(ui, "Highlights", &mut k.highlights, rel, -100.0..=100.0, 0.0, "");
            slider(ui, "Shadows", &mut k.shadows, rel, -100.0..=100.0, 0.0, "");
            slider(ui, "Saturation", &mut k.saturation, rel, 0.0..=200.0, 100.0, " %");
            slider(ui, "Vibrance", &mut k.vibrance, rel, -100.0..=100.0, 0.0, "");
            slider(ui, "Warmth", &mut k.temperature, rel, -100.0..=100.0, 0.0, "");
            slider(ui, "Tint", &mut k.tint, rel, -100.0..=100.0, 0.0, "");
            ui.add_space(4.0);
            let size = ((ui.available_width() - 24.0) / 3.0).clamp(48.0, 92.0);
            ui.horizontal(|ui| {
                for (label, tip, v) in [("Shadows", "Colors the dark parts", &mut k.lift), ("Midtones", "Colors the middle", &mut k.gamma), ("Highlights", "Colors the bright parts", &mut k.gain)] {
                    ui.vertical(|ui| wheel(ui, label, tip, v, size));
                }
            });
        });
    });
}

/// How strongly the edge of a color wheel changes a channel.
const WHEEL_REACH: f32 = 0.5;

/// A wheel position (-1..1, y up) as offsets to red, green and blue that sum to zero.
fn wheel_to_rgb(x: f32, y: f32) -> [f32; 3] {
    [0.0f32, 120.0, 240.0].map(|deg| {
        let (s, c) = deg.to_radians().sin_cos();
        (x * c + y * s) * WHEEL_REACH
    })
}

fn rgb_to_wheel(v: [f32; 3]) -> (f32, f32) {
    let k = 2.0 / 3.0 / WHEEL_REACH;
    [0.0f32, 120.0, 240.0].iter().zip(v).fold((0.0, 0.0), |(x, y), (deg, v)| {
        let (s, c) = deg.to_radians().sin_cos();
        (x + v * c * k, y + v * s * k)
    })
}

/// A color wheel: drag the dot to tint, the number below for brightness. Double-click
/// resets it.
fn wheel(ui: &mut egui::Ui, label: &str, tip: &str, v: &mut [f32; 3], size: f32) {
    ui.set_width(size);
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    let (center, radius) = (r.center(), size / 2.0 - 3.0);
    let level = (v[0] + v[1] + v[2]) / 3.0;
    let (mut x, mut y) = rgb_to_wheel(v.map(|c| c - level));
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let d = (pos - center) / radius;
        let k = 1.0 / d.length().max(1.0);
        (x, y) = (d.x * k, -d.y * k);
        *v = wheel_to_rgb(x, y).map(|c| c + level);
    }
    if resp.double_clicked() {
        *v = [0.0; 3];
        (x, y) = (0.0, 0.0);
    }
    if ui.is_rect_visible(r) {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(center, Color32::from_gray(70));
        const N: u32 = 48;
        for i in 0..N {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(center + vec2(a.cos(), -a.sin()) * radius, theme::hsv(i as f32 / N as f32, 0.65, 0.62));
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % N);
        }
        ui.painter().add(mesh);
        ui.painter().circle_stroke(center, radius, Stroke::new(1.5, theme::BORDER));
        let dot: Pos2 = center + vec2(x, -y) * radius;
        ui.painter().circle(dot, 4.0, Color32::from_white_alpha(230), Stroke::new(1.0, Color32::BLACK));
    }
    resp.on_hover_text(format!("{tip}. Double-click to reset."));
    let mut l = level * 100.0;
    if ui.add_sized([size, 18.0], DragValue::new(&mut l).speed(0.3).range(-100.0..=100.0).fixed_decimals(0)).on_hover_text("Brightness").changed() {
        *v = v.map(|c| c - level + l / 100.0);
    }
    ui.vertical_centered(|ui| ui.label(RichText::new(label).size(10.5).color(theme::TEXT_DIM)));
}

fn speed(ui: &mut egui::Ui, ed: &mut Editor, id: Id, locked: bool) {
    let Some((_, c)) = ed.seq().find_clip(id) else { return };
    let (now, mut reverse, freeze) = (c.speed, c.reverse, c.freeze);
    let video = ed.is_video(c);
    let smooth = c.smooth();
    let mut pick = smooth;
    if freeze {
        ui.label(RichText::new(format!("{}  Frozen frame: drag its edges to any length", icon::SNOWFLAKE)).size(11.0).color(theme::TEXT_DIM));
        return;
    }
    let mut set = None;
    section(ui, "Speed", now != 100.0 || reverse, false, |ui| {
        ui.add_enabled_ui(!locked, |ui| {
            // Typed or dragged first, applied when let go: every change moves the clips after.
            let key = egui::Id::unique(("speed", id));
            let mut v: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(now);
            row(ui, "Speed", |ui| {
                let r = ui.add(DragValue::new(&mut v).speed(0.5).range(5.0..=2000.0).max_decimals(1).suffix(" %"));
                if r.dragged() || r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(key, v));
                } else {
                    ui.data_mut(|d| d.remove_temp::<f32>(key));
                    if v != now {
                        set = Some(v);
                    }
                }
            });
            row(ui, "", |ui| {
                for (s, name) in [(25.0, "¼×"), (50.0, "½×"), (100.0, "1×"), (200.0, "2×"), (400.0, "4×")] {
                    if ui.selectable_label(now == s, name).clicked() {
                        set = Some(s);
                    }
                }
            });
            row(ui, "Reverse", |ui| {
                if ui.checkbox(&mut reverse, "").changed() {
                    set = Some(now);
                }
            });
            if video {
                row(ui, "Smooth", |ui| {
                    ui.add_enabled_ui(now < 100.0 || smooth.is_some(), |ui| {
                        let list = egui::ComboBox::from_id_salt(("smooth", id)).selected_text(smooth.map_or("Off", Smooth::name)).show_ui(ui, |ui| {
                            ui.selectable_value(&mut pick, None, "Off");
                            ui.selectable_value(&mut pick, Some(Smooth::Motion), "Motion").on_hover_text("Follows how things move");
                            ui.selectable_value(&mut pick, Some(Smooth::Blend), "Blend").on_hover_text("Lighter, but moving things look double");
                        });
                        list.response.on_hover_text("Fluid slow motion: new pictures between the video's frames").on_disabled_hover_text("For speeds below 100 %");
                    });
                });
            }
        });
    });
    if let Some(s) = set {
        ed.set_speed(id, s, reverse);
    }
    if pick != smooth {
        ed.set_smooth(id, pick);
    }
}

fn transitions(ui: &mut egui::Ui, ed: &mut Editor, id: Id, locked: bool) {
    let Some((track, _)) = ed.seq().find_clip(id) else { return };
    let sound = track.kind == TrackKind::Audio;
    let now = [true, false].map(|start| halos_core::ops::transition_of(track, id, start).cloned());
    let fps = ed.seq().rate.as_f64() as f32;
    let mut change: Option<(bool, Option<Transition>)> = None;
    section(ui, "Transitions", now.iter().any(|t| t.is_some()), false, |ui| {
        ui.add_enabled_ui(!locked, |ui| {
            for (start, label, tr) in [(true, "Start", &now[0]), (false, "End", &now[1])] {
                change = transition_rows(ui, label, (id, start), tr.as_ref(), sound, fps).map(|t| (start, t)).or(change.take());
            }
        });
    });
    if let Some((start, tr)) = change {
        let key = egui::Id::unique(("transition", id, start)).value();
        ed.change_transition(id, start, tr, Some(key));
    }
}

/// The transition picked on the timeline, by itself.
pub fn transition_panel(ui: &mut egui::Ui, ed: &mut Editor, id: Id, start: bool) {
    let Some((track, c)) = ed.seq().find_clip(id) else { return };
    let Some(tr) = halos_core::ops::transition_of(track, id, start).cloned() else { return };
    let (sound, locked) = (track.kind == TrackKind::Audio, track.locked);
    // A fade or wipe between two halves of one shot changes nothing to see.
    let unseen = !sound && start && matches!(tr.kind.as_str(), "cross_dissolve" | "wipe" | "clock_wipe") && track.before(id).is_some_and(|p| c.continues(p));
    let fps = ed.seq().rate.as_f64() as f32;
    ui.add_space(4.0);
    ui.label(RichText::new(format!("{}  Transition", egui_phosphor::regular::INTERSECT)).strong());
    ui.separator();
    let mut change = None;
    let mut delete = false;
    ui.add_enabled_ui(!locked, |ui| {
        change = transition_rows(ui, "Type", (id, start), Some(&tr), sound, fps);
        ui.add_space(4.0);
        delete = ui.button("Delete").clicked();
    });
    if unseen {
        ui.add_space(4.0);
        let text = "Both sides of this cut show the same moment, so this one can't be seen. Trim a side, or pick Dip, Push, Zoom or Blur.";
        ui.label(RichText::new(text).size(11.0).color(theme::TEXT_DIM));
    }
    if delete {
        ed.delete_selected(false);
    } else if let Some(tr) = change {
        let key = egui::Id::unique(("transition", id, start)).value();
        ed.change_transition(id, start, tr, Some(key));
    }
}

/// A transition's kind, length, speed and own settings. Returns it changed (`None` in it:
/// taken away).
fn transition_rows(ui: &mut egui::Ui, label: &str, salt: (Id, bool), tr: Option<&Transition>, sound: bool, fps: f32) -> Option<Option<Transition>> {
    use halos_effects::catalog;
    let mut change = None;
    row(ui, label, |ui| {
        let shown = tr.map_or("None", |t| if sound { "Fade" } else { catalog::transition(&t.kind).map_or(t.kind.as_str(), |s| s.name) });
        egui::ComboBox::from_id_salt(("transition", salt)).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(tr.is_none(), "None").clicked() {
                change = Some(None);
            }
            for s in catalog::TRANSITIONS.iter().take(if sound { 1 } else { usize::MAX }) {
                if ui.selectable_label(tr.is_some_and(|t| t.kind == s.id), if sound { "Fade" } else { s.name }).clicked() {
                    let duration = tr.map_or(fps.round() as Frame, |t| t.duration).max(1);
                    change = Some(Some(Transition { kind: s.id.into(), duration, params: s.defaults(), pace: tr.map_or_else(Default::default, |t| t.pace) }));
                }
            }
        });
    });
    let Some(t) = tr else { return change };
    row(ui, "Length", |ui| {
        let mut secs = t.duration as f32 / fps;
        if ui.add(DragValue::new(&mut secs).speed(0.02).range(1.0 / fps..=30.0).max_decimals(2).suffix(" s")).changed() {
            change = Some(Some(Transition { duration: ((secs * fps).round() as Frame).max(1), ..t.clone() }));
        }
    });
    if sound {
        return change;
    }
    row(ui, "Speed", |ui| {
        egui::ComboBox::from_id_salt(("transition_pace", salt)).selected_text(t.pace.label()).show_ui(ui, |ui| {
            for p in halos_core::Pace::ALL {
                if ui.selectable_label(t.pace == p, p.label()).clicked() {
                    change = Some(Some(Transition { pace: p, ..t.clone() }));
                }
            }
        });
    });
    // The transition's own settings.
    let Some(spec) = catalog::transition(&t.kind) else { return change };
    for (i, ps) in spec.params.iter().enumerate() {
        let mut v = t.params.get(i).copied().unwrap_or(ps.default);
        let old = v;
        row(ui, ps.name, |ui| match ps.kind {
            catalog::Kind::Choice(opts) => {
                let k = (v.round().max(0.0) as usize).min(opts.len() - 1);
                egui::ComboBox::from_id_salt(("transition_param", salt, i)).selected_text(opts[k]).show_ui(ui, |ui| {
                    for (j, o) in opts.iter().enumerate() {
                        ui.selectable_value(&mut v, j as f32, *o);
                    }
                });
            }
            _ => {
                ui.add(DragValue::new(&mut v).speed(0.5).range(ps.min..=ps.max).max_decimals(1).suffix(format!(" {}", ps.unit)));
            }
        });
        if v != old {
            let mut n = t.clone();
            n.params = spec.defaults().iter().enumerate().map(|(j, d)| t.params.get(j).copied().unwrap_or(*d)).collect();
            n.params[i] = v;
            change = Some(Some(n));
        }
    }
    change
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheels_round_trip() {
        for (x, y) in [(0.0, 0.0), (0.7, 0.1), (-0.3, 0.6), (0.2, -0.9)] {
            let v = wheel_to_rgb(x, y);
            assert!(v.iter().sum::<f32>().abs() < 1e-5, "brightness stays");
            let (a, b) = rgb_to_wheel(v);
            assert!((a - x).abs() < 1e-4 && (b - y).abs() < 1e-4);
        }
        let red = wheel_to_rgb(1.0, 0.0);
        assert!(red[0] > 0.4 && red[1] < 0.0 && red[2] < 0.0);
    }
}
