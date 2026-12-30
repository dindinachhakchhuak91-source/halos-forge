//! A character: one page per side to draw, bones to place, and a timeline to move it on.
//!
//! - The Character button (top left) makes, opens and keeps characters.
//! - Draw | Rig | Animate at the top: Draw is the usual canvas with the pages under it;
//!   the other two are in `cast_pose.rs`.

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::character::{Character, Pose, Puppet, Role, Template, ops, recolor, sample};
use halos_core::{Drawing, Edit, Id, SeqKind, Stage};

use super::anim_paint::{Page, Paint, cel_sig};
use super::anim_tasks::{heading, menu_scroll, pill, row};
use super::animation::{bar_frame, current, divider, round_button};
use crate::app::Editor;
use crate::theme;

/// How tall the pages under the canvas are.
pub(super) const PAGES_H: f32 = 96.0;

/// What the character screens remember while the app runs.
#[derive(Default)]
pub struct Cast {
    pub(super) puppet: Option<(Id, Puppet)>,
    /// Poses on the GPU: the one shown, the two ghosts, and an export's.
    pub(super) shown: std::collections::HashMap<usize, super::cast_pose::Shown>,
    pub(super) drag: Option<super::cast_pose::Drag>,
    /// Rig: trying poses out, and the pose tried.
    pub(super) testing: bool,
    pub(super) adding: bool,
    pub(super) test: Option<Pose>,
    /// The playhead while Draw or Rig is open.
    pub(super) time: i64,
    pub(super) joints: Option<(u64, usize, Vec<Option<halos_core::character::Placed>>)>,
    pub(super) keys: super::cast_pose::Keys,
    pub(super) no_lines: bool,
    pub(super) more: bool,
    angle: f32,
    /// Asked to remove the character: waiting for a yes.
    sure: bool,
    fresh: Fresh,
    /// The list of kinds in the menu is unfolded.
    kinds: bool,
    recolor: Option<Recolor>,
    jobs: Option<(u64, Vec<(recolor::Job, [u8; 3])>)>,
    pub(super) film: Option<Film>,
}

struct Fresh {
    kind: Template,
    views: usize,
    up_down: bool,
}

impl Default for Fresh {
    fn default() -> Self {
        Fresh { kind: Template::Person, views: 5, up_down: false }
    }
}

/// A part's color being changed: everything as it was before.
struct Recolor {
    base: Drawing,
    layer: Id,
    page: usize,
    from: [u8; 3],
    to: [u8; 3],
    range: f32,
    only: bool,
    key: u64,
}

/// A character being written as a video file beside the app.
pub struct Film {
    name: String,
    path: std::path::PathBuf,
    all: i64,
    done: std::sync::Arc<std::sync::atomic::AtomicI64>,
    end: std::sync::mpsc::Receiver<Result<(), String>>,
}

pub(super) fn is(ed: &Editor) -> bool {
    ed.seq().kind == SeqKind::Character
}

pub(super) fn stage(ed: &Editor) -> Stage {
    ed.project.view.draw.stage
}

pub(super) fn character(ed: &Editor) -> Option<&Character> {
    ed.seq().drawing.character.as_deref()
}

/// Changes the character as one undo step (steps with the same `merge` become one).
pub(super) fn change(ed: &mut Editor, merge: Option<u64>, f: impl FnOnce(&mut Character)) -> bool {
    let mut d = ed.seq().drawing.clone();
    let Some(c) = d.character.as_deref_mut() else { return false };
    f(c);
    d != ed.seq().drawing && ed.edit_merging(Edit::SetDrawing(d), merge)
}

pub(super) fn set_stage(ed: &mut Editor, cast: &mut Cast, to: Stage) {
    let from = stage(ed);
    if from == to {
        return;
    }
    ed.playing = false;
    if from == Stage::Animate {
        cast.time = ed.playhead_frame();
    } else {
        ed.project.view.draw.page = current(ed);
    }
    ed.project.view.draw.stage = to;
    (cast.drag, cast.test, cast.testing, cast.adding) = (None, None, false, false);
    let page = ed.project.view.draw.page.min(ed.seq().drawing.frames.len().saturating_sub(1));
    ed.playhead = if to == Stage::Animate { cast.time } else { ed.seq().drawing.start_of(page) } as f64;
}

pub(super) fn go_to_page(ed: &mut Editor, i: usize) {
    ed.playing = false;
    ed.playhead = ed.seq().drawing.start_of(i) as f64;
}

fn open(ed: &mut Editor, paint: &mut Paint, i: usize) {
    paint.cancel();
    paint.cast = Cast { film: paint.cast.film.take(), ..Default::default() };
    ed.switch_to(i);
    let v = &mut ed.project.view.draw;
    (v.stage, v.page, v.bone, v.layer) = (Stage::Draw, 0, None, None);
    ed.playhead = 0.0;
}

fn add(ed: &mut Editor, paint: &mut Paint, mut s: halos_core::Sequence) -> usize {
    let taken = |n: &str| ed.project.sequences.iter().any(|s| s.name == n);
    let name = s.name.clone();
    let mut k = 2;
    while taken(&s.name) {
        s.name = format!("{name} {k}");
        k += 1;
    }
    ed.project.sequences.push(s);
    ed.dirty = true;
    let i = ed.project.sequences.len() - 1;
    open(ed, paint, i);
    i
}

// ---------------------------------------------------------------------------------
// The Character button

pub(super) fn button(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let r = round_button(ui, icon::PERSON_ARMS_SPREAD, is(ed)).on_hover_text("Character: draw it from a few sides, then move it like a 3D one");
    let open = egui::Popup::menu(&r).gap(10.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        menu_scroll(canvas).show(ui, |ui| menu(ui, ed, paint));
    });
    if open.is_none() {
        paint.cast.kinds = false;
    }
}

fn menu(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    ui.set_width(224.0);
    if is(ed) {
        heading(ui, "This character");
        let mut name = ed.seq().name.clone();
        if ui.add(egui::TextEdit::singleline(&mut name).margin(vec2(8.0, 4.0)).desired_width(f32::INFINITY).char_limit(60)).on_hover_text("Name").changed() && !name.trim().is_empty() {
            let s = ed.seq();
            let e = Edit::SetSequenceSettings { name, width: s.width, height: s.height, rate: s.rate };
            ed.edit_merging(e, Some(0x4e41_4d45));
        }
        let busy = paint.cast.film.is_some();
        ui.add_enabled_ui(!busy, |ui| {
            if row(ui, icon::FILM_SLATE, "Use in Video", "").on_hover_text("Puts it on the video edit, with nothing behind it").clicked() {
                film(ed, paint);
                ui.close();
            }
        });
        if row(ui, icon::FILM_STRIP, "Add to Animation", "").on_hover_text("As a layer of the frame-by-frame animation, to draw over").clicked() {
            to_animation(ed, paint);
            ui.close();
            return;
        }
        if row(ui, icon::BOOKMARK_SIMPLE, "Keep in Library", "").on_hover_text("For your other projects").clicked() {
            let kept = ops::library().ok_or("there's no folder for it".to_string()).and_then(|d| ops::keep(&d, ed.seq()));
            ed.status = match kept {
                Ok(_) => format!("Kept {} in the library", ed.seq().name),
                Err(e) => e,
            };
            ui.close();
        }
        // It can't be undone, so it asks.
        if paint.cast.sure {
            ui.horizontal(|ui| {
                ui.label("Remove it for good?");
                if ui.button("Keep").clicked() {
                    paint.cast.sure = false;
                }
                if ui.button("Remove").clicked() {
                    let gone = ed.seq_index;
                    to_frames(ed, paint);
                    ed.remove_sequence(gone);
                    ui.close();
                }
            });
            if !is(ed) {
                return;
            }
        } else if row(ui, icon::TRASH, "Remove…", "").clicked() {
            paint.cast.sure = true;
        }
    }
    let list: Vec<(usize, String)> = ed.project.characters().map(|i| (i, ed.project.sequences[i].name.clone())).collect();
    if !list.is_empty() {
        heading(ui, "Open");
        if row(ui, icon::FILM_STRIP, "Frame by Frame", if is(ed) { "" } else { icon::CHECK }).clicked() {
            to_frames(ed, paint);
            ui.close();
        }
        for (i, name) in list {
            let on = ed.seq_index == i;
            if row(ui, icon::PERSON, &name, if on { icon::CHECK } else { "" }).clicked() && !on {
                open(ed, paint, i);
                ui.close();
            }
        }
    }
    heading(ui, "New");
    let f = &mut paint.cast.fresh;
    ui.spacing_mut().item_spacing.y = 6.0;
    labeled(ui, "Kind", |ui| {
        let caret = if paint.cast.kinds { icon::CARET_UP } else { icon::CARET_DOWN };
        if field(ui, f.kind.label(), caret).clicked() {
            paint.cast.kinds = !paint.cast.kinds;
        }
    });
    // Unfolds in place: a popup opened inside a menu closes the menu.
    if paint.cast.kinds {
        labeled(ui, "", |ui| {
            egui::Frame::new().fill(theme::BG).corner_radius(6).inner_margin(3).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for k in Template::ALL {
                        if choice(ui, k.label(), f.kind == k).clicked() {
                            f.kind = k;
                            paint.cast.kinds = false;
                        }
                    }
                });
            });
        });
    }
    labeled(ui, "Sides", |ui| segments(ui, &[1, 3, 5, 8], &mut f.views)).on_hover_text("Pages to draw: more sides turn more truly");
    labeled(ui, "", |ui| {
        ui.label(RichText::new(sides(f.views)).size(11.5).color(theme::TEXT_DIM));
    });
    labeled(ui, "", |ui| {
        ui.checkbox(&mut f.up_down, "Above and below too");
    });
    ui.add_space(2.0);
    let (kind, views, up_down) = (f.kind, f.views, f.up_down);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (w, h) = (ui.available_width(), 28.0);
        let side = 72.0;
        let start = egui::Button::new(RichText::new("Start Drawing").color(Color32::WHITE)).fill(theme::ACCENT);
        if ui.add_sized([w - side - 6.0, h], start).clicked() {
            let i = ed.project.add_character(kind.label(), kind, views, up_down);
            ed.dirty = true;
            open(ed, paint, i);
            ui.close();
        }
        if ui.add_sized([side, h], egui::Button::new("Sample").fill(theme::WIDGET)).on_hover_text("A finished one to try").clicked() {
            let s = sample::sample(halos_core::FrameRate::FPS_24, 1920, 1080);
            add(ed, paint, s);
            set_stage(ed, &mut paint.cast, Stage::Animate);
            ui.close();
        }
    });
    ui.spacing_mut().item_spacing.y = 2.0;
    let Some(dir) = ops::library() else { return };
    let kept = ops::kept(&dir);
    if !kept.is_empty() {
        heading(ui, "Library");
        for name in kept {
            let r = row(ui, icon::BOOKMARK_SIMPLE, &name, "");
            if r.clicked() {
                match ops::fetch(&dir, &name) {
                    Ok(s) => {
                        add(ed, paint, s);
                    }
                    Err(e) => ed.status = e,
                }
                ui.close();
            }
        }
    }
}

/// A dim name on the left, and what it names in a column beside it.
fn labeled(ui: &mut egui::Ui, name: &str, add: impl FnOnce(&mut egui::Ui)) -> egui::Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (r, _) = ui.allocate_exact_size(vec2(48.0, 16.0), Sense::hover());
        ui.painter().text(r.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(13.0), theme::TEXT_DIM);
        add(ui);
    })
    .response
}

/// The closed part of a dropdown.
fn field(ui: &mut egui::Ui, text: &str, caret: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(6), if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
    p.text(pos2(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), theme::TEXT);
    p.text(pos2(r.right() - 14.0, r.center().y), Align2::CENTER_CENTER, caret, FontId::proportional(12.0), theme::TEXT_DIM);
    resp
}

/// One line of an open dropdown.
fn choice(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(r, CornerRadius::same(4), theme::WIDGET_HOVER);
    }
    p.text(pos2(r.left() + 7.0, r.center().y), Align2::LEFT_CENTER, text, FontId::proportional(13.0), theme::TEXT);
    if on {
        p.text(pos2(r.right() - 11.0, r.center().y), Align2::CENTER_CENTER, icon::CHECK, FontId::proportional(12.0), theme::TEXT);
    }
    resp
}

/// Numbers side by side in one bar, one of them on.
fn segments(ui: &mut egui::Ui, all: &[usize], v: &mut usize) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().rect_filled(r, CornerRadius::same(6), theme::WIDGET);
    let w = r.width() / all.len() as f32;
    for (i, n) in all.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(r.left() + w * i as f32, r.top()), vec2(w, r.height()));
        let resp = ui.interact(cell, ui.scope_id().with(("segment", i)), Sense::click());
        if resp.clicked() {
            *v = *n;
        }
        let on = *v == *n;
        if on || resp.hovered() {
            ui.painter().rect_filled(cell.shrink(2.0), CornerRadius::same(5), if on { theme::ACCENT_SOFT } else { theme::WIDGET_HOVER });
        }
        ui.painter().text(cell.center(), Align2::CENTER_CENTER, n.to_string(), FontId::proportional(13.0), if on { Color32::WHITE } else { theme::TEXT });
    }
}

fn sides(n: usize) -> &'static str {
    match n {
        1 => "Front only, hardly turns",
        3 => "Front to side",
        5 => "Front to back, then mirrored",
        _ => "All around, nothing mirrored",
    }
}

fn to_frames(ed: &mut Editor, paint: &mut Paint) {
    let i = ed.project.ensure_animation();
    open(ed, paint, i);
}

fn to_animation(ed: &mut Editor, paint: &mut Paint) {
    let s = ed.seq().clone();
    let i = ed.project.ensure_animation();
    match ops::bake(&s, &ed.project.sequences[i], &s.name, 0, [1.0, 0.0, 0.0]) {
        Ok((d, layer)) => {
            open(ed, paint, i);
            if ed.edit(Edit::SetDrawing(d)) {
                ed.project.view.draw.layer = Some(layer);
                ed.project.view.draw.frames_open = true;
                ed.status = format!("Added {} as a layer", s.name);
            }
        }
        Err(e) => ed.status = e,
    }
}

/// Starts writing the character as a see-through video for the video edit.
fn film(ed: &mut Editor, paint: &mut Paint) {
    use std::sync::{Arc, atomic::AtomicI64, mpsc::channel};
    let s = ed.seq().clone();
    let path = halos_agent::character_tools::film_path(ed.project_path.as_deref(), &s.name);
    let all = s.duration();
    let (done, (tx, end)) = (Arc::new(AtomicI64::new(0)), channel());
    let (to, count, media) = (path.clone(), done.clone(), ed.project.media.clone());
    let name = s.name.clone();
    std::thread::spawn(move || {
        let _ = tx.send(halos_export::character::film(&s, &media, &to, &count));
    });
    paint.cast.film = Some(Film { name, path, all, done, end });
}

/// Puts a finished film on the video edit. Call once per frame, whatever is open.
pub fn poll(ctx: &egui::Context, ed: &mut Editor) {
    let Some(f) = &ed.anim_paint.cast.film else { return };
    let end = match f.end.try_recv() {
        Ok(r) => r,
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            let n = f.done.load(std::sync::atomic::Ordering::Relaxed);
            ed.status = format!("Making {}: {}%", f.name, n * 100 / f.all.max(1));
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
            return;
        }
        Err(_) => Err("it stopped".into()),
    };
    let f = ed.anim_paint.cast.film.take().unwrap();
    let back = ed.seq_index;
    let put = end.and_then(|()| halos_agent::character_tools::put_in_video(&mut crate::agent::Live { ed, ctx }, &f.path, &f.name));
    ed.switch_to(back);
    ed.status = match put {
        Ok(_) => format!("{} is on the video edit", f.name),
        Err(e) => format!("Couldn't make {}: {e}", f.name),
    };
}

// ---------------------------------------------------------------------------------
// Draw | Rig | Animate

pub(super) fn switch(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    let now = stage(ed);
    egui::Area::new(egui::Id::unique("cast_stage")).order(egui::Order::Middle).pivot(Align2::CENTER_TOP).fixed_pos(pos2(canvas.center().x, canvas.top() + 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                for s in Stage::ALL {
                    let tip = ["Draw each side on its page", "Put the joints in place and try them", "Move it over time"][s as usize];
                    if pill(ui, "", s.label(), now == s).on_hover_text(tip).clicked() {
                        paint.cancel();
                        set_stage(ed, &mut paint.cast, s);
                    }
                }
            });
        });
    });
}

/// The pages under the canvas: Back, the pages, Next.
pub(super) fn pages(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, bar: Rect) {
    ui.painter().rect_filled(bar, CornerRadius::same(6), theme::PANEL);
    let inner = bar.shrink2(vec2(10.0, 8.0));
    let d = ed.seq().drawing.clone();
    let Some(c) = d.character.as_deref() else { return };
    let (cur, n) = (current(ed), d.frames.len());
    let drawing = stage(ed) == Stage::Draw;
    paint.keep_thumbs(&d);
    let missing = c.missing(&d);
    let paper = ed.backdrops.backdrop(&ed.project, &d.background);
    let (cw, ch) = (ed.seq().width, ed.seq().height);
    let mut go = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui.add_enabled(cur > 0, egui::Button::new(format!("{}  Back", icon::CARET_LEFT)).fill(theme::WIDGET).min_size(vec2(72.0, 30.0))).clicked() {
            go = Some(cur - 1);
        }
        if drawing {
            under_menu(ui, ed, paint, &d, cur);
        }
        let right = 104.0;
        let w = (ui.available_width() - right).max(80.0);
        ui.allocate_ui_with_layout(vec2(w, inner.height()), Layout::left_to_right(Align::Center), |ui| {
            egui::ScrollArea::horizontal().id_salt("cast_pages").auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, f) in d.frames.iter().enumerate() {
                    let name = c.view_of(f.id).map_or_else(|| format!("{}", i + 1), |v| v.name());
                    let (r, resp) = ui.allocate_exact_size(vec2(92.0, 76.0), Sense::click());
                    let on = i == cur;
                    let p = ui.painter();
                    p.rect_filled(r, CornerRadius::same(6), if resp.hovered() { theme::WIDGET_HOVER } else { theme::WIDGET });
                    let page = Rect::from_min_max(r.min + vec2(6.0, 6.0), pos2(r.right() - 6.0, r.bottom() - 21.0));
                    let a = cw as f32 / ch.max(1) as f32;
                    let fit = if page.width() / page.height() > a { vec2(page.height() * a, page.height()) } else { vec2(page.width(), page.width() / a) };
                    let page = Rect::from_center_size(page.center(), fit);
                    let b = d.background.base_color();
                    p.rect_filled(page, CornerRadius::same(2), Color32::from_rgb(b[0], b[1], b[2]));
                    if let Some(t) = paint.thumb(ui.ctx(), &d, i, cw, ch, &paper) {
                        p.image(t, page, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    let gone: Vec<&str> = missing.iter().filter(|m| m.0 == i).map(|m| m.1.as_str()).collect();
                    p.text(pos2(r.center().x, r.bottom() - 11.0), Align2::CENTER_CENTER, &name, FontId::proportional(11.5), if on { Color32::WHITE } else { theme::TEXT_DIM });
                    if !gone.is_empty() {
                        p.text(pos2(r.right() - 11.0, r.top() + 11.0), Align2::CENTER_CENTER, icon::WARNING_CIRCLE, FontId::proportional(14.0), theme::CARE);
                    }
                    if on {
                        p.rect_stroke(r, CornerRadius::same(6), Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
                    }
                    let resp = if gone.is_empty() { resp } else { resp.on_hover_text(format!("Not drawn here: {}", gone.join(", "))) };
                    if resp.clicked() {
                        go = Some(i);
                    }
                    resp.context_menu(|ui| {
                        if ui.add_enabled(n > 1, egui::Button::new(format!("{}  Delete Page", icon::TRASH))).clicked() {
                            let mut nd = d.clone();
                            if nd.remove_frame(i) && ed.edit(Edit::SetDrawing(nd)) {
                                go = Some(cur.min(n - 2));
                            }
                            ui.close();
                        }
                    });
                }
                let plus = ui.add(egui::Button::new(RichText::new(icon::PLUS).size(16.0)).fill(theme::WIDGET).min_size(vec2(30.0, 76.0))).on_hover_text("Another side");
                egui::Popup::menu(&plus).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    ui.horizontal(|ui| {
                        ui.label("Turned");
                        ui.add(egui::DragValue::new(&mut paint.cast.angle).range(0.0..=359.0).suffix("°").fixed_decimals(0)).on_hover_text("0 front, 90 side, 180 back");
                        if ui.button("Add").clicked() {
                            go = add_page(ed, paint.cast.angle);
                            ui.close();
                        }
                    });
                });
            });
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let last = cur + 1 >= n;
            let label = if !last { format!("Next  {}", icon::CARET_RIGHT) } else if drawing { "Done".into() } else { "Animate".into() };
            let b = egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(if drawing || last { theme::ACCENT } else { theme::WIDGET }).min_size(vec2(88.0, 30.0));
            if ui.add(b).clicked() {
                if last {
                    paint.cancel();
                    set_stage(ed, &mut paint.cast, if drawing { Stage::Rig } else { Stage::Animate });
                } else {
                    go = Some(cur + 1);
                }
            }
        });
    });
    if let Some(i) = go {
        paint.cancel();
        paint.cast.drag = None;
        go_to_page(ed, i);
    }
}

pub(super) fn add_page(ed: &mut Editor, yaw: f32) -> Option<usize> {
    let mut d = ed.seq().drawing.clone();
    let Some(at) = Character::add_page(&mut d, yaw, 0.0) else {
        ed.status = "That's as many pages as a character can have".into();
        return None;
    };
    (d == ed.seq().drawing || ed.edit(Edit::SetDrawing(d))).then_some(at)
}

/// How the page before shows under this one, and starting from it.
fn under_menu(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, d: &Drawing, cur: usize) {
    let r = ui.add(egui::Button::new(RichText::new(icon::CIRCLES_THREE).size(16.0)).fill(if d.onion.on { theme::ACCENT_SOFT } else { theme::WIDGET }).min_size(vec2(30.0, 30.0))).on_hover_text("The page before, under this one");
    egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(210.0);
        let mut o = d.onion.clone();
        heading(ui, "Page before");
        ui.horizontal(|ui| {
            for (label, on, faded) in [("Off", false, o.faded), ("Tint", true, false), ("Faded", true, true)] {
                let now = o.on == on && (!on || o.faded == faded);
                if ui.selectable_label(now, label).clicked() {
                    (o.on, o.faded) = (on, faded);
                }
            }
        });
        ui.add_enabled_ui(o.on, |ui| {
            ui.spacing_mut().slider_width = 110.0;
            ui.add(egui::Slider::new(&mut o.opacity, 5.0..=100.0).suffix("%").fixed_decimals(0));
            let mut two = o.before > 1;
            if ui.checkbox(&mut two, "The last two pages").changed() {
                o.before = 1 + u32::from(two);
            }
            ui.checkbox(&mut o.front, "The front page too");
        });
        let mut lines = !paint.cast.no_lines;
        ui.checkbox(&mut lines, "Lines to keep heights").on_hover_text("Eyes, chin, shoulders... from the page before");
        paint.cast.no_lines = !lines;
        if o != d.onion {
            o.opacity = o.opacity.round();
            let mut nd = d.clone();
            nd.onion = o;
            ed.edit_merging(Edit::SetDrawing(nd), Some(0x0010_4141));
        }
        heading(ui, "Start this page from it");
        let mut copy = None;
        ui.add_enabled_ui(cur > 0, |ui| {
            if row(ui, icon::COPY, "Copy", "").clicked() {
                copy = Some(false);
            }
            if row(ui, icon::FLIP_HORIZONTAL, "Mirrored Copy", "").clicked() {
                copy = Some(true);
            }
        });
        if let Some(flip) = copy {
            let mut nd = d.clone();
            if Character::copy_page(&mut nd, cur - 1, cur, flip, ed.seq().width) {
                paint.cancel();
                ed.edit(Edit::SetDrawing(nd));
            }
            ui.close();
        }
    });
}

/// Lines across the page at the heights of the page before.
pub(super) fn lines(p: &egui::Painter, ed: &Editor, paint: &Paint, pg: Page) {
    let cur = current(ed);
    let d = &ed.seq().drawing;
    if paint.cast.no_lines || cur == 0 || !d.onion.on {
        return;
    }
    let w = ed.seq().width as f32;
    for (name, y) in Character::guide_lines(d, cur - 1) {
        let c = Color32::from_rgba_unmultiplied(90, 150, 170, 110);
        p.extend(egui::Shape::dashed_line(&[pg.at([0.0, y]), pg.at([w, y])], Stroke::new(1.0, c), 5.0, 5.0));
        p.text(pg.at([6.0, y]), Align2::LEFT_BOTTOM, name, FontId::proportional(10.0), Color32::from_rgba_unmultiplied(70, 120, 140, 190));
    }
}

// ---------------------------------------------------------------------------------
// Parts

/// What the part in use is on the character (under the Parts list in Rig).
pub(super) fn part_rows(ui: &mut egui::Ui, ed: &mut Editor, layer: Id) {
    let d = ed.seq().drawing.clone();
    let (Some(c), Some(l)) = (d.character.as_deref(), d.layers.iter().find(|l| l.id == layer)) else { return };
    let was = c.part(l);
    let mut p = was.clone();
    let page = d.frames[current(ed).min(d.frames.len() - 1)].id;
    ui.add_space(4.0);
    egui::Grid::new("cast_part").num_columns(2).spacing([12.0, 5.0]).show(ui, |ui| {
        ui.label(RichText::new("Is").color(theme::TEXT_DIM));
        egui::ComboBox::from_id_salt("cast_role").width(150.0).selected_text(p.role.label()).show_ui(ui, |ui| {
            for r in Role::ALL {
                ui.selectable_value(&mut p.role, r, r.label());
            }
        });
        ui.end_row();
        ui.label(RichText::new("Bone").color(theme::TEXT_DIM)).on_hover_text("What it moves with");
        let names: Vec<&str> = p.bones.iter().filter_map(|b| c.bone(*b)).map(|b| b.name.as_str()).collect();
        egui::ComboBox::from_id_salt("cast_part_bones").width(150.0).selected_text(names.join(", ")).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(ui, |ui| {
            for b in &c.bones {
                let mut on = p.bones.contains(&b.id);
                if ui.checkbox(&mut on, &b.name).changed() {
                    if on {
                        p.bones.push(b.id);
                        p.bones.sort_by_key(|b| c.bone_index(*b));
                    } else if p.bones.len() > 1 {
                        p.bones.retain(|x| *x != b.id);
                    }
                }
            }
        });
        ui.end_row();
        ui.label(RichText::new("Loose").color(theme::TEXT_DIM)).on_hover_text("Swings after the movement, like hair or cloth");
        ui.spacing_mut().slider_width = 105.0;
        ui.add(egui::Slider::new(&mut p.loose, 0.0..=100.0).suffix("%").fixed_decimals(0));
        ui.end_row();
        ui.label(RichText::new("On this page").color(theme::TEXT_DIM));
        let now = p.order.iter().find(|o| o.0 == page).map_or(0, |o| o.1.signum());
        let mut to = now;
        egui::ComboBox::from_id_salt("cast_order").width(150.0).selected_text(["Behind", "By depth", "In front"][(now + 1) as usize]).show_ui(ui, |ui| {
            for (v, n) in [(0, "By depth"), (1, "In front"), (-1, "Behind")] {
                ui.selectable_value(&mut to, v, n);
            }
        });
        if to != now {
            p.order.retain(|o| o.0 != page);
            if to != 0 {
                p.order.push((page, to));
            }
        }
        ui.end_row();
    });
    if p != was {
        change(ed, Some(layer.0.as_u64_pair().0 ^ 7), |c| *c.part_mut(l) = p);
    }
}

/// The colors of the part in use, each changed on every page at once.
pub(super) fn part_colors(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint) {
    let page = current(ed);
    let d = &ed.seq().drawing;
    let (Some(c), Some(layer)) = (d.character.as_deref(), ed.project.view.draw.active_layer(d)) else { return };
    let Some(f) = d.frames.get(page) else { return };
    let (w, h) = (ed.seq().width, ed.seq().height);
    let sig = cel_sig(f, layer);
    if paint.cast.jobs.as_ref().is_none_or(|j| j.0 != sig) && !paint.is_drawing() {
        paint.cast.jobs = Some((sig, recolor::colors(d, page, layer, w, h)));
    }
    let jobs = paint.cast.jobs.as_ref().map(|j| j.1.clone()).unwrap_or_default();
    let (mut pair, mut link) = (c.pair_colors, c.link_colors);
    let name = d.layers.iter().find(|l| l.id == layer).map(|l| l.name.clone()).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{name}: every page")).size(11.5).color(theme::TEXT_DIM));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let r = ui.add(egui::Button::new(icon::DOTS_THREE).frame(false)).on_hover_text("How colors are linked");
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.checkbox(&mut pair, "Left and right together");
                ui.checkbox(&mut link, "Fills go to every page").on_hover_text("Fill a part on one page: the others get it in the same place");
            });
        });
    });
    if (pair, link) != (c.pair_colors, c.link_colors) {
        change(ed, None, |c| (c.pair_colors, c.link_colors) = (pair, link));
    }
    if jobs.is_empty() {
        ui.label(RichText::new("Nothing drawn on this part yet").size(11.5).color(theme::TEXT_DIM));
        return;
    }
    let mut redo = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        for (k, (job, color)) in jobs.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
            let p = ui.painter();
            p.rect_filled(Rect::from_min_size(r.min, vec2(34.0, 20.0)), CornerRadius::same(5), Color32::from_rgb(color[0], color[1], color[2]));
            p.rect_stroke(Rect::from_min_size(r.min, vec2(34.0, 20.0)), CornerRadius::same(5), Stroke::new(1.0, if resp.hovered() { theme::ON } else { theme::BORDER }), StrokeKind::Inside);
            p.text(pos2(r.center().x, r.bottom() - 6.0), Align2::CENTER_CENTER, job.label(), FontId::proportional(9.5), theme::TEXT_DIM);
            if resp.clicked() {
                paint.cast.recolor = Some(Recolor { base: ed.seq().drawing.clone(), layer, page, from: *color, to: *color, range: recolor::RANGE, only: false, key: Id::new().0.as_u64_pair().0 });
            }
            let id = egui::Id::unique(("cast_recolor", k));
            egui::Popup::menu(&resp).id(id).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                let Some(x) = paint.cast.recolor.as_mut() else { return };
                ui.set_width(220.0);
                let mut to = Color32::from_rgb(x.to[0], x.to[1], x.to[2]);
                redo |= egui::color_picker::color_picker_color32(ui, &mut to, egui::color_picker::Alpha::Opaque);
                x.to = [to.r(), to.g(), to.b()];
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Range").color(theme::TEXT_DIM)).on_hover_text("How different a color may be and still change along");
                    ui.spacing_mut().slider_width = 100.0;
                    redo |= ui.add(egui::Slider::new(&mut x.range, 1.0..=100.0).suffix("%").fixed_decimals(0)).changed();
                });
                redo |= ui.checkbox(&mut x.only, "This page only").changed();
            });
        }
    });
    if redo && let Some(x) = &paint.cast.recolor {
        let to = recolor::changed(&x.base, x.layer, x.only.then_some(x.page), x.from, x.to, x.range).unwrap_or_else(|| x.base.clone());
        ed.edit_merging(Edit::SetDrawing(to), Some(x.key));
    }
}

/// A divider above what follows in a card.
pub(super) fn rule(ui: &mut egui::Ui) {
    ui.add_space(4.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, theme::BORDER);
    ui.add_space(4.0);
}

/// The bar at the top left while posing: the Character button, undo and redo.
pub(super) fn small_bar(ui: &mut egui::Ui, ed: &mut Editor, paint: &mut Paint, canvas: Rect) {
    egui::Area::new(egui::Id::unique("cast_top_bar")).order(egui::Order::Middle).fixed_pos(pos2(canvas.left() + 12.0, canvas.top() + 12.0)).show(ui.ctx(), |ui| {
        bar_frame().show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.horizontal(|ui| {
                super::anim_tasks::undo_buttons(ui, ed, paint);
                divider(ui);
                button(ui, ed, paint, canvas);
            });
        });
    });
}
