//! The Background button in the Animation Tray's options: what the frames are drawn on.
//! A plain color, a paper texture, or a picture of the user's own (PNG or JPEG).

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use egui_phosphor::regular as icon;
use halos_core::backdrop::{Background, PaperTexture};
use halos_core::{Edit, MediaKind};

use crate::app::Editor;
use crate::theme;

/// Undo merge key for dragging in the color picker (one undo step per drag).
const PICKER_MERGE: u64 = 0xBAC6_0001;

/// The Tray's Background button (a square) and its panel.
pub fn background_option(ui: &mut egui::Ui, ed: &mut Editor) {
    background_option_inner(ui, ed, None);
}

#[derive(Clone, Copy)]
struct TestRects {
    btn: Rect,
    kraft: Rect,
    color_btn: Rect,
    picker: Rect,
}

impl Default for TestRects {
    fn default() -> Self {
        Self { btn: Rect::NOTHING, kraft: Rect::NOTHING, color_btn: Rect::NOTHING, picker: Rect::NOTHING }
    }
}

fn background_option_inner(ui: &mut egui::Ui, ed: &mut Editor, mut rects: Option<&mut TestRects>) {
    let bg = ed.seq().drawing.background.clone();
    let resp = super::animation::round_button(ui, "", false);
    if let Some(tr) = rects.as_deref_mut() {
        tr.btn = resp.rect;
    }
    // The current background as a rounded box inside the Tray button.
    let box_rect = Rect::from_center_size(resp.rect.center(), vec2(18.0, 18.0));
    let r = CornerRadius::same(4);
    let p = ui.painter();
    match &bg {
        Background::Color(c) => {
            p.rect_filled(box_rect, r, Color32::from_rgb(c[0], c[1], c[2]));
        }
        Background::Texture(t) => {
            let tex = ed.backdrops.tile(ui.ctx(), *t);
            let uv = Rect::from_min_max(pos2(0.04, 0.04), pos2(0.22, 0.22));
            p.add(egui::epaint::RectShape::filled(box_rect, r, Color32::WHITE).with_texture(tex.id(), uv));
        }
        Background::Clear => {
            let tex = ed.backdrops.checks(ui.ctx());
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.5, 1.5));
            p.add(egui::epaint::RectShape::filled(box_rect, r, Color32::WHITE).with_texture(tex.id(), uv));
        }
        Background::Picture(_) => {
            p.rect_filled(box_rect, r, theme::WIDGET);
            p.text(box_rect.center(), Align2::CENTER_CENTER, icon::IMAGE, FontId::proportional(12.0), theme::TEXT);
        }
    }
    let edge = if resp.hovered() { Color32::WHITE } else { theme::TEXT };
    p.rect_stroke(box_rect, r, Stroke::new(1.5, edge), StrokeKind::Middle);
    let resp = resp.on_hover_text("Background");
    let popup_id = egui::Popup::default_response_id(&resp);
    let custom_id = resp.id.with("custom_color");
    let picker_h_id = resp.id.with("custom_color_h");
    let slide_id = resp.id.with("custom_color_slide");
    let shown_h_id = resp.id.with("custom_color_shown_h");
    let (mut custom_open, picker_h, prev_shown_h) = ui.data(|d| {
        (
            d.get_temp::<bool>(custom_id).unwrap_or(false),
            d.get_temp::<f32>(picker_h_id).unwrap_or(206.0),
            d.get_temp::<f32>(shown_h_id).unwrap_or(0.0),
        )
    });
    let popup_open = egui::Popup::is_id_open(ui.ctx(), popup_id);
    // Finite-time cubic ease-out slide (0.18 s) with zero overshoot or tail stepping.
    let out = if popup_open { slide_ease(ui, slide_id, custom_open) } else { 0.0 };
    let shown_h = if out > 0.001 {
        use egui::emath::GuiRounding as _;
        (picker_h * out).round_to_pixels(ui.ctx().pixels_per_point()).round_ui().max(0.0)
    } else {
        0.0
    };
    if popup_open
        && (shown_h - prev_shown_h).abs() > 0.01
        && let Some(mut st) = egui::AreaState::load(ui.ctx(), popup_id)
        && let Some(sz) = st.size
    {
        st.size = Some(vec2(sz.x, (sz.y + shown_h - prev_shown_h).max(1.0)));
        ui.ctx().memory_mut(|m| m.areas_mut().set_state(egui::LayerId::new(egui::Order::Foreground, popup_id), st));
    }

    let shown = egui::Popup::from_toggle_button_response(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_START)
        .align_alternatives(&[])
        .gap(10.0)
        .show(|ui| {
            ui.set_width(268.0);
            let mut pick: Option<(Background, Option<u64>)> = None;

            let none = bg == Background::Clear;
            if ui.selectable_label(none, format!("{}  None (transparent)", icon::CHECKERBOARD)).on_hover_text("Saved pictures are see-through where nothing is drawn").clicked() && !none {
                pick = Some((Background::Clear, None));
            }
            ui.add_space(6.0);
            heading(ui, "Color");
            let base = bg.base_color();
            // Zero vertical spacing inside this group so toggling `slot` adds no `item_spacing.y` jump.
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    let (r, cres) = ui.allocate_exact_size(vec2(38.0, 20.0), Sense::click());
                    if let Some(tr) = rects.as_deref_mut() {
                        tr.color_btn = r;
                    }
                    let fill = Color32::from_rgb(base[0], base[1], base[2]);
                    ui.painter().rect_filled(r, CornerRadius::same(4), fill);
                    let edge = if custom_open { Stroke::new(2.0, theme::ON) } else { Stroke::new(1.0, if cres.hovered() { Color32::WHITE } else { theme::BORDER }) };
                    ui.painter().rect_stroke(r, CornerRadius::same(4), edge, StrokeKind::Outside);
                    let tip = if custom_open { "Hide color picker" } else { "Pick background color" };
                    let caret = if custom_open { icon::CARET_UP } else { icon::CARET_DOWN };
                    let mut toggle = cres.on_hover_text(tip).clicked();
                    ui.label(egui::RichText::new(hex(base)).size(11.5).monospace().color(theme::TEXT_DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cbtn = ui.add(egui::Button::new(egui::RichText::new(caret).size(12.0).color(theme::TEXT_DIM)).frame(false));
                        toggle |= cbtn.on_hover_text(tip).clicked();
                    });
                    if toggle {
                        custom_open = !custom_open;
                        ui.data_mut(|d| d.insert_temp(custom_id, custom_open));
                        ui.ctx().request_repaint();
                    }
                });
                if out > 0.001 {
                    let (slot, _) = ui.allocate_exact_size(vec2(258.0, shown_h), Sense::hover());
                    let full = Rect::from_min_size(slot.min, vec2(258.0, 1000.0));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(full).layout(egui::Layout::top_down(egui::Align::Min)));
                    child.set_clip_rect(slot.expand2(vec2(8.0, 0.0)).intersect(ui.clip_rect()));
                    child.set_opacity((out * 1.4).clamp(0.0, 1.0));
                    child.add_space(6.0);
                    let mut col = [base[0], base[1], base[2], 255];
                    let prev_y = child.cursor().top();
                    if color_picker(&mut child, &mut col, false, 258.0) {
                        pick = Some((Background::Color([col[0], col[1], col[2]]), Some(PICKER_MERGE)));
                    }
                    child.allocate_space(vec2(1.0, 3.0));
                    let measured = child.min_rect().height();
                    if let Some(tr) = rects.as_deref_mut() {
                        tr.picker = Rect::from_min_max(pos2(child.min_rect().left(), prev_y), pos2(child.min_rect().left() + 258.0, prev_y + (measured - 9.0).max(0.0))).intersect(slot);
                    }
                    ui.data_mut(|d| d.insert_temp(picker_h_id, measured));
                }
            });
            ui.data_mut(|d| d.insert_temp(shown_h_id, shown_h));

        ui.add_space(8.0);
        heading(ui, "Texture");
        egui::Grid::new("anim_bg_textures").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
            for (i, t) in PaperTexture::ALL.into_iter().enumerate() {
                let tres = texture_tile(ui, ed, t, bg == Background::Texture(t));
                if t == PaperTexture::Kraft
                    && let Some(tr) = rects.as_deref_mut()
                {
                    tr.kraft = tres.rect;
                }
                if tres.clicked() {
                    pick = Some((Background::Texture(t), None));
                }
                if i % 4 == 3 {
                    ui.end_row();
                }
            }
        });

        ui.add_space(8.0);
        heading(ui, "Picture");
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Picture…", icon::IMAGE)).on_hover_text("A PNG or JPEG of your own, covering the page").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Picture", &["png", "jpg", "jpeg"]).pick_file()
            {
                match crate::panels::media::import_one(ed, path) {
                    Some(m) if ed.project.media(m).is_some_and(|m| m.kind == MediaKind::Image) => pick = Some((Background::Picture(m), None)),
                    _ => ed.status = "Pick a PNG or JPEG picture".into(),
                }
            }
            if let Background::Picture(m) = &bg {
                let name = ed.project.media(*m).map_or("Missing picture".to_string(), |m| m.name.clone());
                ui.label(egui::RichText::new(name).size(11.5).color(theme::TEXT_DIM)).on_hover_text("The background now");
            }
        });

        if let Some((new, merge)) = pick
            && new != ed.seq().drawing.background
        {
            let mut d = ed.seq().drawing.clone();
            d.background = new;
            ed.edit_merging(Edit::SetDrawing(d), merge);
        }
    });
    if shown.is_none() {
        ui.data_mut(|d| {
            d.insert_temp(custom_id, false);
            d.insert_temp(slide_id, (0.0_f32, 0.0_f32, false, 0.0_f32, 0.0_f32));
            d.insert_temp(shown_h_id, 0.0_f32);
        });
    }
}

/// Finite-time cubic ease-out (`0.0..=1.0` in `0.18 s`) with no overshoot or tail crawl.
fn slide_ease(ui: &egui::Ui, id: egui::Id, target: bool) -> f32 {
    const SECS: f32 = 0.18;
    let (mut value, mut from, mut last_target, mut elapsed, mut duration) = ui.data(|d| d.get_temp::<(f32, f32, bool, f32, f32)>(id).unwrap_or((0.0, 0.0, false, 0.0, 0.0)));
    if target != last_target {
        from = value;
        last_target = target;
        elapsed = 0.0;
        let span = if target { 1.0 - value } else { value };
        duration = SECS * span.max(0.05);
    }
    let end = if target { 1.0 } else { 0.0 };
    if (value - end).abs() > 0.0 {
        let dt = ui.input(|i| i.stable_dt).min(1.0 / 20.0);
        elapsed = (elapsed + dt).min(duration);
        let t = if duration > 0.0 { (elapsed / duration).clamp(0.0, 1.0) } else { 1.0 };
        let eased = 1.0 - (1.0 - t).powi(3);
        value = if t >= 1.0 { end } else { egui::lerp(from..=end, eased) };
        if t < 1.0 {
            ui.ctx().request_repaint();
        }
    }
    ui.data_mut(|d| d.insert_temp(id, (value, from, last_target, elapsed, duration)));
    value
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(11.5).color(theme::TEXT_DIM));
    ui.add_space(2.0);
}

/// One texture to pick: a swatch of it and its name.
fn texture_tile(ui: &mut egui::Ui, ed: &Editor, t: PaperTexture, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(60.0, 62.0), Sense::click());
    let swatch = Rect::from_min_size(r.min, vec2(60.0, 44.0));
    let tex = ed.backdrops.tile(ui.ctx(), t);
    // A 96 × 70 px piece of the tile, so lines and grain show at their real size.
    ui.painter().image(tex.id(), swatch, Rect::from_min_max(Pos2::ZERO, pos2(96.0 / 256.0, 70.0 / 256.0)), Color32::WHITE);
    let edge = if on { Stroke::new(2.0, theme::ON) } else { Stroke::new(1.0, if resp.hovered() { Color32::WHITE } else { theme::BORDER }) };
    ui.painter().rect_stroke(swatch, CornerRadius::same(4), edge, StrokeKind::Outside);
    let text = if on || resp.hovered() { Color32::WHITE } else { theme::TEXT };
    ui.painter().text(pos2(r.center().x, r.bottom()), Align2::CENTER_BOTTOM, t.label(), FontId::proportional(10.5), text);
    resp
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

/// Clean Halos HSV/RGB color picker without egui's emoji copy button.
pub(super) fn color_picker(ui: &mut egui::Ui, rgba: &mut [u8; 4], with_alpha: bool, width: f32) -> bool {
    use egui::ecolor::Hsva;
    let id = ui.scope_id().with("halos_hsv");
    let (mut hsv, last) = ui.data(|d| d.get_temp::<([f32; 3], [u8; 4])>(id)).unwrap_or_else(|| {
        let h = Hsva::from_srgba_unmultiplied(*rgba);
        ([h.h, h.s, h.v], *rgba)
    });
    if *rgba != last {
        let h = Hsva::from_srgba_unmultiplied(*rgba);
        hsv = [h.h, h.s, h.v];
    }
    let mut changed = false;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui.add(egui::Button::new(icon::COPY).fill(theme::WIDGET)).on_hover_text("Copy hex color").clicked() {
            ui.ctx().copy_text(hex([rgba[0], rgba[1], rgba[2]]));
        }
        let mut rgb_edited = false;
        for (i, prefix) in ["R ", "G ", "B "].into_iter().enumerate() {
            rgb_edited |= ui.add(egui::DragValue::new(&mut rgba[i]).speed(0.5).prefix(prefix)).changed();
        }
        if with_alpha {
            changed |= ui.add(egui::DragValue::new(&mut rgba[3]).speed(0.5).prefix("A ")).changed();
        }
        if rgb_edited {
            let h = Hsva::from_srgba_unmultiplied(*rgba);
            hsv = [h.h, h.s, h.v];
            changed = true;
        }
    });
    ui.add_space(4.0);

    // 2D Saturation × Value square.
    let (sv_rect, sv_resp) = ui.allocate_exact_size(vec2(width, 140.0), Sense::click_and_drag());
    let mut sv_mesh = egui::Mesh::default();
    const N: usize = 12;
    for iy in 0..=N {
        let v = 1.0 - iy as f32 / N as f32;
        for ix in 0..=N {
            let s = ix as f32 / N as f32;
            let p = pos2(egui::lerp(sv_rect.left()..=sv_rect.right(), s), egui::lerp(sv_rect.top()..=sv_rect.bottom(), iy as f32 / N as f32));
            sv_mesh.colored_vertex(p, Color32::from(Hsva::new(hsv[0], s, v, 1.0)));
        }
    }
    for iy in 0..N as u32 {
        for ix in 0..N as u32 {
            let i = iy * (N as u32 + 1) + ix;
            let row = N as u32 + 1;
            sv_mesh.add_triangle(i, i + 1, i + row + 1);
            sv_mesh.add_triangle(i, i + row + 1, i + row);
        }
    }
    let p = ui.painter();
    p.add(egui::Shape::mesh(sv_mesh));
    p.rect_stroke(sv_rect, CornerRadius::ZERO, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
    if (sv_resp.clicked() || sv_resp.dragged())
        && let Some(pos) = sv_resp.interact_pointer_pos()
    {
        hsv[1] = ((pos.x - sv_rect.left()) / sv_rect.width()).clamp(0.0, 1.0);
        hsv[2] = (1.0 - (pos.y - sv_rect.top()) / sv_rect.height()).clamp(0.0, 1.0);
        changed = true;
    }
    let knob = pos2(egui::lerp(sv_rect.left()..=sv_rect.right(), hsv[1]), egui::lerp(sv_rect.bottom()..=sv_rect.top(), hsv[2]));
    ui.painter().circle_stroke(knob, 5.5, Stroke::new(2.0, Color32::BLACK));
    ui.painter().circle_stroke(knob, 5.5, Stroke::new(1.2, Color32::WHITE));

    ui.add_space(4.0);
    // 1D Hue bar.
    let (h_rect, h_resp) = ui.allocate_exact_size(vec2(width, 14.0), Sense::click_and_drag());
    let mut h_mesh = egui::Mesh::default();
    for i in 0..=6 {
        let t = i as f32 / 6.0;
        let x = egui::lerp(h_rect.left()..=h_rect.right(), t);
        let c = Color32::from(Hsva::new(t, 1.0, 1.0, 1.0));
        h_mesh.colored_vertex(pos2(x, h_rect.top()), c);
        h_mesh.colored_vertex(pos2(x, h_rect.bottom()), c);
    }
    for i in 0..6u32 {
        let k = i * 2;
        h_mesh.add_triangle(k, k + 2, k + 3);
        h_mesh.add_triangle(k, k + 3, k + 1);
    }
    ui.painter().add(egui::Shape::mesh(h_mesh));
    ui.painter().rect_stroke(h_rect, CornerRadius::ZERO, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
    if (h_resp.clicked() || h_resp.dragged())
        && let Some(pos) = h_resp.interact_pointer_pos()
    {
        hsv[0] = ((pos.x - h_rect.left()) / h_rect.width()).clamp(0.0, 1.0);
        changed = true;
    }
    let hx = egui::lerp(h_rect.left()..=h_rect.right(), hsv[0]);
    let thumb = Rect::from_center_size(pos2(hx, h_rect.center().y), vec2(5.0, h_rect.height() + 4.0));
    ui.painter().rect_filled(thumb, CornerRadius::same(2), Color32::WHITE);
    ui.painter().rect_stroke(thumb, CornerRadius::same(2), Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);

    if with_alpha {
        ui.add_space(4.0);
        let (a_rect, a_resp) = ui.allocate_exact_size(vec2(width, 14.0), Sense::click_and_drag());
        let mut a_mesh = egui::Mesh::default();
        let solid = Color32::from_rgb(rgba[0], rgba[1], rgba[2]);
        a_mesh.colored_vertex(a_rect.left_top(), Color32::from_rgb(45, 45, 50));
        a_mesh.colored_vertex(a_rect.left_bottom(), Color32::from_rgb(45, 45, 50));
        a_mesh.colored_vertex(a_rect.right_top(), solid);
        a_mesh.colored_vertex(a_rect.right_bottom(), solid);
        a_mesh.add_triangle(0, 2, 3);
        a_mesh.add_triangle(0, 3, 1);
        ui.painter().add(egui::Shape::mesh(a_mesh));
        ui.painter().rect_stroke(a_rect, CornerRadius::ZERO, Stroke::new(1.0, theme::BORDER), StrokeKind::Outside);
        if (a_resp.clicked() || a_resp.dragged())
            && let Some(pos) = a_resp.interact_pointer_pos()
        {
            rgba[3] = (((pos.x - a_rect.left()) / a_rect.width()).clamp(0.0, 1.0) * 255.0).round() as u8;
            changed = true;
        }
        let ax = egui::lerp(a_rect.left()..=a_rect.right(), rgba[3] as f32 / 255.0);
        let a_thumb = Rect::from_center_size(pos2(ax, a_rect.center().y), vec2(5.0, a_rect.height() + 4.0));
        ui.painter().rect_filled(a_thumb, CornerRadius::same(2), Color32::WHITE);
        ui.painter().rect_stroke(a_thumb, CornerRadius::same(2), Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
    }

    if changed {
        let [r, g, b, _] = Hsva::new(hsv[0], hsv[1], hsv[2], 1.0).to_srgba_unmultiplied();
        rgba[0] = r;
        rgba[1] = g;
        rgba[2] = b;
    }
    ui.data_mut(|d| d.insert_temp(id, (hsv, *rgba)));
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use halos_core::Project;

    #[test]
    fn picker_opens_and_picks_color_texture_and_custom_color() {
        let mut p = Project::new("A");
        let a = p.ensure_animation();
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let run = |ed: &mut Editor, events: Vec<egui::Event>| -> TestRects {
            let mut tr = TestRects::default();
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                egui::Area::new(egui::Id::unique("test_tray")).fixed_pos(pos2(200.0, 500.0)).show(ui.ctx(), |ui| {
                    background_option_inner(ui, ed, Some(&mut tr));
                });
            });
            out.textures_delta.clear();
            tr
        };
        let click = |pt: Pos2| {
            vec![
                egui::Event::PointerMoved(pt),
                egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: pt, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ]
        };

        // An area's first frames only measure it: let it settle.
        for _ in 0..3 {
            run(&mut ed, vec![]);
        }
        let tr = run(&mut ed, vec![]);
        // Open the popup.
        run(&mut ed, click(tr.btn.center()));
        let tr = run(&mut ed, vec![]);
        assert!(egui::Popup::is_any_open(&ctx), "background popup should open");

        let tr = run(&mut ed, click(tr.kraft.center()));
        assert_eq!(ed.seq().drawing.background, Background::Texture(PaperTexture::Kraft), "picked kraft texture");
        assert!(egui::Popup::is_any_open(&ctx), "popup stays open after picking texture");

        let kraft_y = tr.kraft.top();
        // Click the color picker button to open the inline color picker and check the list below never jitters.
        run(&mut ed, click(tr.color_btn.center()));
        for i in 0..35 {
            let f = run(&mut ed, vec![]);
            assert!((f.kraft.top() - kraft_y).abs() <= 0.5, "open frame {i}: list below jittered from {kraft_y} to {}", f.kraft.top());
        }
        let tr = run(&mut ed, vec![]);
        assert!(egui::Popup::is_any_open(&ctx), "background popup stays open when opening custom color picker");
        assert!(tr.picker.height() > 150.0, "color picker expanded vertically: {:?}", tr.picker);
        let before = ed.seq().drawing.background.clone();
        // Click in the SV square inside the inline color picker.
        let sv_point = pos2(tr.picker.left() + 40.0, tr.picker.bottom() - 40.0);
        run(&mut ed, click(sv_point));
        run(&mut ed, vec![]);
        assert!(egui::Popup::is_any_open(&ctx), "background popup stays open after picking custom color");
        assert_ne!(ed.seq().drawing.background, before, "custom color picker changed background");
        assert!(matches!(ed.seq().drawing.background, Background::Color(_)));

        // Clicking the color swatch again collapses the color picker smoothly without list jitter.
        run(&mut ed, click(tr.color_btn.center()));
        for i in 0..35 {
            let f = run(&mut ed, vec![]);
            assert!((f.kraft.top() - kraft_y).abs() <= 0.5, "close frame {i}: list below jittered from {kraft_y} to {}", f.kraft.top());
        }
        let tr = run(&mut ed, vec![]);
        assert!(egui::Popup::is_any_open(&ctx), "background popup stays open when collapsing custom color picker");
        assert_eq!(tr.picker, Rect::NOTHING, "color picker collapsed back down");
    }
}
