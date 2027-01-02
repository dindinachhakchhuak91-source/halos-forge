//! The Animation workspace driven the way a hand would: pointer and keys in, drawing out.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use halos_core::drawing::LassoKind;
use halos_core::{DrawTool, Edit, GuideKind, Id, LayerBlend, Project};

use super::anim_input::{TransformBy, XfMode};
use super::anim_paint::{Page, Paint};
use super::{anim_tasks, animation};
use crate::app::Editor;
use crate::keymap::Action;

pub(super) const SCREEN: egui::Vec2 = vec2(1400.0, 900.0);

pub(super) struct Desk {
    pub(super) ctx: egui::Context,
    pub(super) ed: Editor,
    pub(super) time: f64,
    pub(super) mods: Modifiers,
}

impl Desk {
    /// A 1000 x 600 canvas without the frame bar, drawn with a black 20 px pen.
    pub(super) fn new() -> Desk {
        let mut p = Project::new("A");
        let a = p.ensure_animation();
        (p.sequences[a].width, p.sequences[a].height) = (1000, 600);
        let mut ed = Editor::new(p);
        ed.switch_to(a);
        let d = &mut ed.project.view.draw;
        d.use_brush(halos_core::BrushKind::Ink);
        (d.size, d.opacity, d.color, d.frames_open) = (20.0, 100.0, [0, 0, 0, 255], false);
        let mut desk = Desk { ctx: egui::Context::default(), ed, time: 0.0, mods: Modifiers::NONE };
        for _ in 0..3 {
            desk.step(vec![]);
        }
        desk
    }

    pub(super) fn step(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(self.time), events, ..Default::default() };
        let ed = &mut self.ed;
        let mut out = self.ctx.run_ui(input, |ui| animation::show(ui, ed));
        out.textures_delta.clear();
    }

    /// Where a canvas point is on screen.
    pub(super) fn at(&self, x: f32, y: f32) -> Pos2 {
        let area = self.ctx.read_response(egui::Id::unique("anim_canvas")).expect("the canvas is drawn").rect;
        self.page(area).to_screen(pos2(x, y))
    }

    pub(super) fn page(&self, area: Rect) -> Page {
        animation::page(&self.ed, area)
    }

    pub(super) fn button(&self, at: Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: self.mods }
    }

    pub(super) fn drag(&mut self, pts: &[(f32, f32)]) {
        let q: Vec<Pos2> = pts.iter().map(|p| self.at(p.0, p.1)).collect();
        self.step(vec![Event::PointerMoved(q[0])]);
        self.step(vec![self.button(q[0], true)]);
        for w in q.windows(2) {
            for i in 1..=8 {
                self.step(vec![Event::PointerMoved(w[0].lerp(w[1], i as f32 / 8.0))]);
            }
        }
        self.step(vec![self.button(q[q.len() - 1], false)]);
        self.step(vec![]);
    }

    pub(super) fn click(&mut self, x: f32, y: f32) {
        self.drag(&[(x, y)]);
        // Not a double click with the next one.
        self.time += 1.0;
    }

    pub(super) fn run(&mut self, a: Action) {
        let ctx = self.ctx.clone();
        assert!(animation::run(&ctx, &mut self.ed, a), "{a:?}");
        self.step(vec![]);
    }

    pub(super) fn with(&mut self, f: impl FnOnce(&mut Editor, &mut Paint)) {
        let mut paint = std::mem::take(&mut self.ed.anim_paint);
        f(&mut self.ed, &mut paint);
        self.ed.anim_paint = paint;
        self.step(vec![]);
    }

    pub(super) fn tool(&mut self, t: DrawTool) {
        self.ed.project.view.draw.tool = t;
        self.step(vec![]);
    }

    pub(super) fn layer(&self) -> Id {
        self.ed.project.view.draw.active_layer(&self.ed.seq().drawing).expect("a layer")
    }

    /// Opacity of the active layer's pixel in the first frame.
    pub(super) fn alpha(&self, x: i32, y: i32) -> u8 {
        self.ed.seq().drawing.frames[0].looks(self.layer(), 1000, 600).map_or(0, |r| r.pixel(x, y)[3])
    }

    pub(super) fn bounds(&self) -> [f32; 4] {
        self.ed.seq().drawing.frames[0].looks(self.layer(), 1000, 600).and_then(|r| r.bounds()).expect("something is drawn")
    }
}

#[test]
fn a_selection_keeps_strokes_inside_and_delete_erases_it() {
    let mut k = Desk::new();
    k.drag(&[(300.0, 300.0), (700.0, 300.0)]);
    assert!(k.alpha(350, 300) > 200 && k.alpha(650, 300) > 200);
    k.ed.project.view.draw.lasso = LassoKind::Rectangle;
    k.run(Action::LassoTool);
    assert_eq!(k.ed.project.view.draw.tool, DrawTool::Lasso);
    k.drag(&[(500.0, 200.0), (750.0, 450.0)]);
    assert!(k.ed.project.view.draw.selection.is_some());
    k.run(Action::Delete);
    assert!(k.alpha(350, 300) > 200 && k.alpha(650, 300) == 0, "only what's selected is erased");
    k.run(Action::BrushTool);
    k.drag(&[(300.0, 400.0), (700.0, 400.0)]);
    assert!(k.alpha(400, 400) == 0 && k.alpha(600, 400) > 200, "the brush stays inside");
    k.run(Action::InvertArea);
    k.drag(&[(300.0, 420.0), (700.0, 420.0)]);
    assert!(k.alpha(400, 425) > 200);
    k.run(Action::DeselectArea);
    assert!(k.ed.project.view.draw.selection.is_none());
    // One undo step each.
    let n = k.ed.seq().drawing.clone();
    k.run(Action::DuplicateLayer);
    assert_eq!(k.ed.seq().drawing.layers.len(), 2);
    k.ed.undo();
    assert_eq!(k.ed.seq().drawing, n);
}

#[test]
fn copy_and_paste_and_the_layer_actions() {
    let mut k = Desk::new();
    k.drag(&[(300.0, 300.0), (500.0, 300.0)]);
    let was = k.bounds();
    k.run(Action::CopyClips);
    k.run(Action::PasteClips);
    assert_eq!(k.ed.seq().drawing.layers.len(), 2);
    assert_eq!(k.bounds(), was, "pasted in the same place");
    // A picture from another program lands in the middle, ready to move.
    let img = egui::ColorImage::filled([100, 50], egui::Color32::RED);
    let ctx = k.ctx.clone();
    let mut ed = std::mem::replace(&mut k.ed, Editor::new(Project::new("x")));
    let input = egui::RawInput { time: Some(k.time + 0.1), events: vec![Event::PasteImage(img.into())], ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| assert!(animation::run(ui.ctx(), &mut ed, Action::PasteClips)));
    out.textures_delta.clear();
    k.ed = ed;
    k.time += 0.2;
    assert_eq!(k.ed.seq().drawing.layers.len(), 3);
    assert_eq!(k.bounds(), [450.0, 275.0, 550.0, 325.0]);
    assert_eq!(k.ed.project.view.draw.tool, DrawTool::Select);
    k.run(Action::MergeDown);
    assert_eq!(k.ed.seq().drawing.layers.len(), 2);
    k.with(|ed, _| anim_tasks::flatten(ed));
    assert_eq!(k.ed.seq().drawing.layers.len(), 1);
    // Fill puts the color behind what's drawn.
    k.with(|ed, _| {
        ed.project.view.draw.color = [0, 0, 255, 255];
        anim_tasks::fill_layer(ed);
    });
    assert!(k.alpha(5, 5) == 255 && k.alpha(995, 595) == 255);
    k.with(|ed, _| anim_tasks::clear(ed));
    assert_eq!(k.alpha(5, 5), 0);
}

#[test]
fn transform_flips_fits_and_warps_as_one_drawing() {
    let mut k = Desk::new();
    k.drag(&[(200.0, 200.0), (400.0, 200.0), (400.0, 300.0)]);
    let was = k.bounds();
    k.run(Action::TransformTool);
    let steps = |k: &Desk| k.ed.seq().drawing.clone();
    let before = steps(&k);
    k.with(|ed, p| p.transform_by(ed, 0, TransformBy::Flip { across: true }));
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() <= 1.5);
    assert!(near(k.bounds(), was), "it flips in its place: {:?} {was:?}", k.bounds());
    assert_ne!(steps(&k), before);
    k.with(|ed, p| p.transform_by(ed, 0, TransformBy::Fit));
    let b = k.bounds();
    assert!((b[3] - b[1] - 600.0).abs() < 5.0 || (b[2] - b[0] - 1000.0).abs() < 5.0, "{b:?}");
    k.with(|ed, p| p.transform_by(ed, 0, TransformBy::Undo));
    assert!(near(k.bounds(), was), "back to how it was, not a blurred copy");
    // Dragging it moves it.
    k.drag(&[(300.0, 250.0), (400.0, 350.0)]);
    assert!(near(k.bounds(), was.map(|v| v + 100.0)), "{:?} {was:?}", k.bounds());
    for m in [XfMode::Distort, XfMode::Warp] {
        k.with(|_, p| p.set_xf_mode(m));
        let was = k.bounds();
        k.drag(&[(was[2], was[3]), (was[2] + 80.0, was[3] + 60.0)]);
        let b = k.bounds();
        assert!(b[2] > was[2] + 15.0 && b[3] > was[3] + 10.0, "{m:?}: {was:?} -> {b:?}");
    }
    // Escape puts the tool's box away or the tool down, and never the drawing.
    let d = steps(&k);
    k.run(Action::Deselect);
    assert_eq!(steps(&k), d);
}

#[test]
fn adjusting_shows_a_preview_and_changes_the_layer_once_applied() {
    let mut k = Desk::new();
    k.drag(&[(300.0, 300.0), (700.0, 300.0)]);
    let before = k.ed.seq().drawing.clone();
    k.with(|ed, p| anim_tasks::start_adjust(ed, p, "gaussian_blur"));
    for _ in 0..200 {
        k.step(vec![]);
        if k.ed.anim_paint.preview.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(k.ed.anim_paint.preview.is_some(), "the preview came");
    assert_eq!(k.ed.seq().drawing, before, "nothing changes yet");
    // The canvas doesn't take strokes meanwhile.
    k.drag(&[(300.0, 500.0), (700.0, 500.0)]);
    assert_eq!(k.ed.seq().drawing, before);
    k.with(|ed, p| assert!(anim_tasks::enter(ed, p)));
    assert_ne!(k.ed.seq().drawing, before);
    assert!(k.ed.anim_paint.task.is_none() && k.ed.anim_paint.preview.is_none());
    k.ed.undo();
    assert_eq!(k.ed.seq().drawing, before, "one step");
    k.with(|ed, p| anim_tasks::adjust_now(ed, p, "invert"));
    let d = &k.ed.seq().drawing;
    assert!(d.frames[0].looks(k.layer(), 1000, 600).unwrap().pixel(500, 300)[0] > 200, "black became white");
}

#[test]
fn cropping_and_text_and_the_guide_open_and_apply() {
    let mut k = Desk::new();
    k.with(anim_tasks::start_text);
    k.with(|ed, p| assert!(anim_tasks::enter(ed, p)));
    assert_eq!(k.ed.seq().drawing.layers.len(), 2);
    let b = k.bounds();
    assert!((b[0] + b[2] - 1000.0).abs() < 30.0, "in the middle: {b:?}");
    k.tool(DrawTool::Brush);
    k.with(anim_tasks::start_crop);
    // The bottom right corner, pulled in.
    k.drag(&[(1000.0, 600.0), (800.0, 500.0)]);
    k.with(|ed, p| assert!(anim_tasks::enter(ed, p)));
    let (w, h) = (k.ed.seq().width, k.ed.seq().height);
    assert!((w as i32 - 800).abs() <= 4 && (h as i32 - 500).abs() <= 4, "{w} x {h}: {}", k.ed.status);
    k.ed.undo();
    assert_eq!((k.ed.seq().width, k.ed.seq().height), (1000, 600));
    // Every guide draws, and symmetry copies the stroke.
    for g in GuideKind::ALL {
        let mut d = k.ed.seq().drawing.clone();
        d.guides.kind = g;
        d.guides.assist = g == GuideKind::Symmetry;
        k.ed.edit(Edit::SetDrawing(d));
        k.with(|_, p| p.task = Some(anim_tasks::Task::Guide));
    }
    k.with(|ed, p| {
        p.task = None;
        anim_tasks::clear(ed);
    });
    k.drag(&[(200.0, 100.0), (300.0, 100.0)]);
    assert!(k.alpha(250, 100) > 200 && k.alpha(750, 100) > 200, "mirrored across the middle");
}

#[test]
fn colors_drop_in_and_are_picked_from_the_canvas() {
    let mut k = Desk::new();
    k.ed.project.view.draw.color = [200, 30, 40, 255];
    let at = k.at(500.0, 300.0);
    k.with(|ed, p| {
        let page = Page::flat(Rect::from_min_size(at - vec2(500.0, 300.0), vec2(1000.0, 600.0)), 1000);
        p.drop_color(ed, page, at, 0);
    });
    assert_eq!(k.alpha(20, 20), 255);
    k.ed.project.view.draw.color = [0, 0, 0, 255];
    k.run(Action::PickColor);
    k.click(500.0, 300.0);
    assert_eq!(k.ed.project.view.draw.color, [200, 30, 40, 255]);
    assert_eq!(k.ed.project.view.draw.tool, DrawTool::Brush, "back to the brush after picking");
    // X goes back and forth between two colors.
    k.ed.project.view.draw.recent = vec![[200, 30, 40], [1, 2, 3]];
    k.run(Action::SwapColor);
    assert_eq!(k.ed.project.view.draw.color, [1, 2, 3, 255]);
    k.run(Action::SwapColor);
    assert_eq!(k.ed.project.view.draw.color, [200, 30, 40, 255]);
}

#[test]
fn colors_used_before_come_along_to_a_new_project() {
    let mut k = Desk::new();
    for c in [[200, 30, 40], [1, 2, 3]] {
        k.ed.project.view.draw.color = [c[0], c[1], c[2], 255];
        k.drag(&[(400.0, 250.0), (600.0, 350.0)]);
    }
    k.ed.new_project(Project::new("Next"));
    assert_eq!(k.ed.project.view.draw.recent, vec![[1, 2, 3], [200, 30, 40]]);
}

#[test]
fn the_colors_card_grows_with_its_palettes_and_folds() {
    let mut k = Desk::new();
    let tall = |k: &mut Desk| {
        for _ in 0..4 {
            k.step(vec![]);
        }
        k.ctx.memory(|m| m.area_rect(egui::Id::unique("anim_colors"))).expect("the card shows").height()
    };
    k.ed.brushes.add_color(None, [0, 0, 9]).unwrap();
    let one = tall(&mut k);
    for i in 1..30 {
        k.ed.brushes.add_color(None, [i, 0, 9]).unwrap();
    }
    let three = tall(&mut k);
    assert!(three > one + 40.0, "three rows of colors show whole: {one} -> {three}");
    k.ed.project.view.draw.colors_open = false;
    assert!(tall(&mut k) < 50.0);
}

#[test]
fn a_turned_and_mirrored_view_draws_where_the_pointer_is() {
    let mut k = Desk::new();
    k.ed.anim_view.turn = 0.5;
    k.run(Action::MirrorView);
    k.drag(&[(400.0, 250.0), (600.0, 350.0)]);
    assert!(k.alpha(500, 300) > 200);
    assert_eq!(k.alpha(400, 350), 0);
    k.run(Action::ZoomToFit);
    assert!(!k.ed.anim_view.flip && k.ed.anim_view.turn == 0.0);
}

/// The two buttons are really clicked, and a pen really pressed lightly.
#[test]
fn the_tray_hides_and_pen_pressure_is_switched_per_brush() {
    let mut k = Desk::new();
    let settle = |k: &mut Desk| (0..60).for_each(|_| k.step(vec![]));
    let click = |k: &mut Desk, at: Pos2| {
        k.step(vec![Event::PointerMoved(at)]);
        k.step(vec![k.button(at, true)]);
        k.step(vec![k.button(at, false)]);
        k.time += 1.0;
        (0..60).for_each(|_| k.step(vec![]));
    };
    // How tall a line drawn with a light pen is, at canvas height y.
    let light = |k: &mut Desk, y: f32| {
        let pen = |k: &Desk, x: f32, phase| Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos: k.at(x, y), force: Some(0.1) };
        let (from, to) = (k.at(200.0, y), k.at(800.0, y));
        k.step(vec![pen(k, 200.0, egui::TouchPhase::Start), Event::PointerMoved(from), k.button(from, true)]);
        for i in 1..=12 {
            let x = 200.0 + 50.0 * i as f32;
            k.step(vec![pen(k, x, egui::TouchPhase::Move), Event::PointerMoved(k.at(x, y))]);
        }
        k.step(vec![pen(k, 800.0, egui::TouchPhase::End), k.button(to, false), Event::PointerGone]);
        k.step(vec![]);
        k.time += 1.0;
        (-30..30).filter(|d| k.alpha(500, y as i32 + d) > 60).count()
    };
    k.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("anim_tray_more"), true));
    settle(&mut k);
    let (tray, pressure) = (pos2(215.0, 34.0), pos2(875.0, 866.0));

    k.ed.project.view.draw.use_brush(halos_core::BrushKind::HardPen);
    let made = light(&mut k, 60.0);
    assert!(made >= 15, "a hard pen is even: {made}");
    click(&mut k, pressure);
    assert_eq!(k.ed.brushes.pressure.get("hard_pen"), Some(&true), "the button is where it's drawn");
    let thin = light(&mut k, 120.0);
    assert!(thin <= 9, "with pressure on it's thin: {thin}");
    // Ink reacts by itself; switched off, it's even. The hard pen keeps its own setting.
    k.ed.project.view.draw.use_brush(halos_core::BrushKind::Ink);
    assert!(light(&mut k, 180.0) <= 8);
    click(&mut k, pressure);
    assert!(light(&mut k, 240.0) >= 19);
    k.ed.project.view.draw.use_brush(halos_core::BrushKind::HardPen);
    assert!(light(&mut k, 300.0) <= 9);

    click(&mut k, tray);
    assert!(!k.ed.project.view.draw.tray_open);
    assert!(k.ctx.layer_id_at(pressure).is_none_or(|l| l.id != egui::Id::unique("anim_tool_bar")), "nothing of it is left to click");
    click(&mut k, pressure);
    assert_eq!(k.ed.brushes.pressure.get("hard_pen"), Some(&true));
    click(&mut k, tray);
    assert!(k.ed.project.view.draw.tray_open);
}

/// The pressure settings open when pressure is turned on: three lines with a knob each,
/// dragged here with the pointer. They stay open while drawing, in both workspaces.
#[test]
fn the_pressure_settings_open_with_pressure_and_shape_the_line() {
    let mut k = Desk::new();
    let settle = |k: &mut Desk| (0..60).for_each(|_| k.step(vec![]));
    let press = |k: &mut Desk, from: Pos2, to: Pos2| {
        k.step(vec![Event::PointerMoved(from)]);
        k.step(vec![k.button(from, true)]);
        (1..=6).for_each(|i| k.step(vec![Event::PointerMoved(from.lerp(to, i as f32 / 6.0))]));
        k.step(vec![k.button(to, false)]);
        k.time += 1.0;
        (0..30).for_each(|_| k.step(vec![]));
    };
    let panel = |k: &Desk| k.ctx.memory(|m| m.area_rect(egui::Id::unique("anim_press"))).expect("the settings show");
    // A spot on line `i` of the settings, `v` percent along it.
    let knob = |k: &Desk, i: usize, v: f32| {
        let r = panel(k);
        pos2(r.left() + 85.0 + 7.0 + (98.0 - 14.0) * v / 100.0, r.bottom() - 21.0 - 25.0 * (2 - i) as f32)
    };
    let light = |k: &mut Desk, y: f32| {
        let pen = |k: &Desk, x: f32, phase| Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos: k.at(x, y), force: Some(0.25) };
        let (from, to) = (k.at(200.0, y), k.at(600.0, y));
        k.step(vec![pen(k, 200.0, egui::TouchPhase::Start), Event::PointerMoved(from), k.button(from, true)]);
        for i in 1..=8 {
            let x = 200.0 + 50.0 * i as f32;
            k.step(vec![pen(k, x, egui::TouchPhase::Move), Event::PointerMoved(k.at(x, y))]);
        }
        k.step(vec![pen(k, 600.0, egui::TouchPhase::End), k.button(to, false), Event::PointerGone]);
        k.step(vec![]);
        k.time += 1.0;
        let a: Vec<u8> = (-30..30).map(|d| k.alpha(400, y as i32 + d)).collect();
        (a.iter().map(|a| *a as f32 / 255.0).sum::<f32>(), *a.iter().max().unwrap())
    };
    k.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("anim_tray_more"), true));
    k.ed.project.view.draw.use_brush(halos_core::BrushKind::HardPen);
    settle(&mut k);
    assert!(!k.ctx.memory(|m| m.area_rect(egui::Id::unique("anim_press"))).is_some_and(|_| k.ctx.data(|d| d.get_temp(super::animation::press_open_id()).unwrap_or(false))), "closed at first");
    let button = pos2(875.0, 866.0);
    press(&mut k, button, button);
    assert_eq!(k.ed.brushes.pressure.get("hard_pen"), Some(&true));
    let r = panel(&k);
    assert!(r.bottom() < 845.0 && r.bottom() > 800.0 && r.width() < 250.0, "over its button: {r:?}");
    let (thin, _) = light(&mut k, 100.0);
    // Size: from 80% to 20%.
    let (from, to) = (knob(&k, 1, 80.0), knob(&k, 1, 20.0));
    press(&mut k, from, to);
    let set = k.ed.brushes.press.get("hard_pen").copied().expect("set by hand");
    assert!(set.size.abs_diff(20) <= 4 && (set.sensitivity, set.opacity) == (50, 0), "{set:?}");
    let (wide, dark) = light(&mut k, 160.0);
    assert!(wide > thin + 5.0 && dark == 255, "{thin} {wide} {dark}");
    // Opacity: a light touch gets pale. Sensitivity: then a light touch is enough again.
    let (from, to) = (knob(&k, 2, 0.0), knob(&k, 2, 90.0));
    press(&mut k, from, to);
    let (_, pale) = light(&mut k, 220.0);
    assert!(pale < 110, "{pale}");
    let (from, to) = (knob(&k, 0, 50.0), knob(&k, 0, 100.0));
    press(&mut k, from, to);
    let (_, strong) = light(&mut k, 280.0);
    assert!(strong > pale + 60, "{pale} {strong}");
    // The button beside it puts them away, and nothing is drawn through them.
    let (at, n) = (panel(&k).center(), k.ed.seq().drawing.clone());
    press(&mut k, at, at);
    assert_eq!(k.ed.seq().drawing, n);
    press(&mut k, button + vec2(34.0, 0.0), button + vec2(34.0, 0.0));
    assert!(!k.ctx.data(|d| d.get_temp(super::animation::press_open_id()).unwrap_or(true)));

    // The same in the Image workspace; a pixel canvas keeps its own.
    let mut k = pixels(64, 64);
    k.ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique("anim_tray_more"), true);
        d.insert_temp(super::animation::press_open_id(), true);
    });
    settle(&mut k);
    let (from, to) = (knob(&k, 1, 100.0), knob(&k, 1, 0.0));
    press(&mut k, from, to);
    assert!(k.ed.project.view.draw.pixel.press.size <= 2, "{:?}", k.ed.project.view.draw.pixel.press);
    assert!(k.ed.brushes.press.is_empty());
}

/// The third slider on the left: how sharp the brush's edge is.
#[test]
fn the_edge_slider_softens_a_brush() {
    let mut k = Desk::new();
    (0..5).for_each(|_| k.step(vec![]));
    let soft = |k: &mut Desk, y: f32| {
        k.drag(&[(200.0, y), (600.0, y)]);
        k.time += 1.0;
        (-30..30).filter(|d| (6..250).contains(&k.alpha(400, y as i32 + d))).count()
    };
    assert!(soft(&mut k, 100.0) <= 2, "ink is sharp");
    let r = k.ctx.memory(|m| m.area_rect(egui::Id::unique("anim_brush_sliders"))).expect("the sliders show");
    // Its knob is at the top of the last slider; dragged to the bottom.
    let (x, low) = (r.center().x, r.bottom() - 9.0 - 20.0);
    let (from, to) = (pos2(x, low - 90.0), pos2(x, low + 10.0));
    k.step(vec![Event::PointerMoved(from)]);
    k.step(vec![k.button(from, true)]);
    (1..=6).for_each(|i| k.step(vec![Event::PointerMoved(from.lerp(to, i as f32 / 6.0))]));
    k.step(vec![k.button(to, false)]);
    k.time += 1.0;
    k.step(vec![]);
    assert_eq!(k.ed.brushes.edges.get("ink"), Some(&0));
    assert!(soft(&mut k, 160.0) >= 12, "now it's soft");
    // A brush with bristles has no such edge.
    k.ed.project.view.draw.use_brush(halos_core::BrushKind::Bristle);
    (0..3).for_each(|_| k.step(vec![]));
    let less = k.ctx.memory(|m| m.area_rect(egui::Id::unique("anim_brush_sliders"))).unwrap();
    assert!(less.height() < r.height() - 30.0, "{less:?} {r:?}");
}

/// Pressing and holding the Brush button opens the list, which stays while it's held,
/// however long and with whatever, and after it's let go. Then a click picks.
#[test]
fn the_held_brush_list_stays_open() {
    for touch in [false, true] {
        for held in [0.5, 0.75, 1.0, 2.5] {
            let what = format!("{} for {held} s", if touch { "pen" } else { "mouse" });
            let mut k = Desk::new();
            (0..60).for_each(|_| k.step(vec![]));
            let at = pos2(592.0, 866.0);
            let is_open = |k: &Desk| k.ctx.layer_id_at(at - vec2(0.0, 80.0)).is_some_and(|l| l.order == egui::Order::Foreground);
            let pen = |phase, at| Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos: at, force: Some(0.4) };
            let mut down = vec![Event::PointerMoved(at), k.button(at, true)];
            if touch {
                down.insert(0, pen(egui::TouchPhase::Start, at));
            }
            k.step(down);
            let n = (held * 60.0) as usize;
            for i in 0..n {
                // A hand is never quite still.
                let q = at + vec2((i % 3) as f32 - 1.0, 0.0);
                k.step(if touch { vec![pen(egui::TouchPhase::Move, q), Event::PointerMoved(q)] } else { vec![Event::PointerMoved(q)] });
                assert!(i < 26 || is_open(&k), "{what}: closed after {i} frames");
            }
            k.step(if touch { vec![pen(egui::TouchPhase::End, at), k.button(at, false), Event::PointerGone] } else { vec![k.button(at, false)] });
            for i in 0..90 {
                k.step(vec![]);
                assert!(is_open(&k), "{what}: closed {i} frames after letting go");
            }
            let d = &k.ed.project.view.draw;
            assert_eq!((d.brush, &d.custom), (halos_core::BrushKind::Ink, &None), "{what}: nothing out of sight is picked");
        }
    }
}

#[test]
fn liquify_and_clone_change_the_drawing() {
    let mut k = Desk::new();
    k.drag(&[(300.0, 300.0), (700.0, 300.0)]);
    let was = k.bounds();
    k.tool(DrawTool::Liquify);
    k.ed.project.view.draw.size = 120.0;
    k.drag(&[(500.0, 300.0), (500.0, 380.0)]);
    assert!(k.bounds()[3] > was[3] + 10.0, "{was:?} -> {:?}", k.bounds());
    k.tool(DrawTool::Clone);
    k.ed.project.view.draw.size = 30.0;
    k.click(400.0, 300.0);
    assert!(k.ed.project.view.draw.clone_from.is_some(), "the first click sets where to copy from");
    k.drag(&[(400.0, 100.0), (450.0, 100.0)]);
    assert!(k.alpha(425, 100) > 150);
}

/// Every tool, layer look and menu draws without the frame bar and with it.
#[test]
fn everything_draws() {
    let mut k = Desk::new();
    k.drag(&[(300.0, 300.0), (700.0, 300.0)]);
    let mut d = k.ed.seq().drawing.clone();
    let l = d.layers[0].id;
    d.duplicate_layer(l);
    d.layers[1].blend = LayerBlend::Multiply;
    d.layers[0].reference = true;
    d.insert_frame(1, 1);
    assert!(d.set_still(l, true, 0));
    k.ed.edit(Edit::SetDrawing(d));
    for open in [false, true] {
        k.ed.project.view.draw.frames_open = open;
        for t in DrawTool::ALL {
            k.tool(t);
            k.step(vec![Event::PointerMoved(k.at(500.0, 300.0))]);
        }
    }
    for a in halos_agent::adjust::all() {
        k.with(|ed, p| {
            p.task = None;
            ed.project.view.draw.layer = Some(l);
            anim_tasks::start_adjust(ed, p, a.id);
            assert!(p.task.is_some(), "{}: {}", a.id, ed.status);
        });
    }
    k.with(|_, p| {
        p.task = None;
        p.reference = Some(Default::default());
    });
    k.step(vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
}

/// Runs frames of a desk with the real renderer, saving the ones that get a name.
pub(super) fn camera() -> impl FnMut(&mut Desk, Vec<Event>, Option<&str>) {
    use eframe::{egui_wgpu, wgpu};
    let dir = std::path::PathBuf::from(std::env::var_os("HALOS_TEST_PNG").expect("HALOS_TEST_PNG"));
    let backends = if cfg!(windows) { wgpu::Backends::DX12 } else { wgpu::Backends::all() };
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() });
    let adapter = pollster::block_on(inst.request_adapter(&Default::default())).expect("a GPU");
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).expect("a device");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut gpu = egui_wgpu::Renderer::new(&device, format, Default::default());
    let (w, h) = (SCREEN.x as u32, SCREEN.y as u32);
    move |k: &mut Desk, events: Vec<Event>, save: Option<&str>| {
        k.time += 0.05;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(k.time), events, ..Default::default() };
        let ed = &mut k.ed;
        let mut out = k.ctx.run_ui(input, |ui| animation::show(ui, ed));
        for (id, d) in out.textures_delta.set.iter().flat_map(|(id, all)| all.iter().map(move |d| (id, d))) {
            gpu.update_texture(&device, &queue, *id, d);
        }
        out.textures_delta.clear();
        let Some(name) = save else { return };
        let prims = k.ctx.tessellate(out.shapes, 1.0);
        let sd = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: 1.0 };
        let t = halos_render::make_texture(&device, w, h, format);
        let mut enc = device.create_command_encoder(&Default::default());
        gpu.update_buffers(&device, &queue, &mut enc, &prims, &sd);
        let mut pass = halos_render::clear_pass(&mut enc, &t.view).forget_lifetime();
        gpu.render(&mut pass, &prims, &sd);
        drop(pass);
        let stride = (w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (stride * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        enc.copy_texture_to_buffer(t.tex.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } }, t.tex.size());
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().unwrap().to_vec();
        let img = image::RgbaImage::from_fn(w, h, |x, y| {
            let o = (y * stride + x * 4) as usize;
            image::Rgba([data[o], data[o + 1], data[o + 2], 255])
        });
        img.save(dir.join(format!("{name}.png"))).unwrap();
    }
}

/// Pictures of the workspace drawn off screen by the real renderer, to look at. Needs a
/// GPU; run with `HALOS_TEST_PNG=folder` (and `HALOS_TEST_HLS=file` for a drawing).
#[test]
#[ignore]
fn pictures() {
    let mut k = Desk::new();
    if let Some(f) = std::env::var_os("HALOS_TEST_HLS") {
        let (p, _) = halos_core::pack::read_project(std::path::Path::new(&f)).expect("a project");
        let a = p.sequences.iter().position(|s| s.kind == halos_core::SeqKind::Animation).expect("a drawing");
        k.ed = Editor::new(p);
        k.ed.switch_to(a);
    }
    k.ctx = egui::Context::default();
    crate::theme::apply(&k.ctx);
    crate::theme::install_fonts(&k.ctx);
    let mut frame = camera();
    let mut shot = |k: &mut Desk, name: &str, click: Option<Pos2>| {
        // The brush list opens with a right-click.
        let button = if name.ends_with("brushes") { PointerButton::Secondary } else { PointerButton::Primary };
        let press = |at: Pos2, pressed| Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE };
        for _ in 0..2 {
            frame(k, vec![], None);
        }
        if let Some(at) = click {
            frame(k, vec![Event::PointerMoved(at)], None);
            frame(k, vec![press(at, true)], None);
            frame(k, vec![press(at, false)], None);
        }
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(15));
            frame(k, vec![], None);
        }
        frame(k, vec![], Some(name));
        // Puts an open menu away.
        frame(k, vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], None);
        frame(k, vec![Event::PointerGone], None);
    };
    macro_rules! with {
        ($f:expr) => {{
            let mut paint = std::mem::take(&mut k.ed.anim_paint);
            #[allow(clippy::redundant_closure_call)]
            ($f)(&mut k.ed, &mut paint);
            k.ed.anim_paint = paint;
        }};
    }
    shot(&mut k, "01_start", None);
    shot(&mut k, "02_actions", Some(pos2(33.0, 34.0)));
    shot(&mut k, "03_adjustments", Some(pos2(67.0, 34.0)));
    let color = pos2(806.0, 866.0);
    shot(&mut k, "01b_no_colors", None);
    k.ed.project.view.draw.recent = (0..10u8).map(|i| [i * 25, 120, 250 - i * 25]).collect();
    for i in 0..14u8 {
        k.ed.brushes.add_color(None, [250 - i * 17, i * 17, 90]).unwrap();
    }
    shot(&mut k, "01c_colors", None);
    k.ed.project.view.draw.colors_open = false;
    shot(&mut k, "01d_colors_folded", None);
    k.ed.project.view.draw.colors_open = true;
    k.ed.brushes.put_palette(halos_core::Palette { name: "Sky".into(), colors: vec![[90, 160, 240], [240, 200, 120]] }).unwrap();
    shot(&mut k, "04_color", Some(color));
    for (i, name) in ["classic", "harmony", "value", "palettes"].into_iter().enumerate() {
        k.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("anim_color_tab"), super::anim_color::TABS[i + 1]));
        shot(&mut k, &format!("05_{name}"), Some(color));
    }
    let named = |ed: &Editor, n: &str| ed.seq().drawing.layers.iter().find(|l| l.name == n).map(|l| l.id);
    if let Some(l) = named(&k.ed, "Color") {
        k.ed.project.view.draw.layer = Some(l);
    }
    k.ed.project.view.draw.tool = DrawTool::Lasso;
    let (w0, h0) = (k.ed.seq().width, k.ed.seq().height);
    with!(|ed: &mut Editor, p: &mut Paint| p.select(ed, Some(halos_core::Selection::ellipse(w0, h0, [w0 as f32 * 0.5, h0 as f32 * 0.45, w0 as f32 * 0.2, h0 as f32 * 0.3]))));
    shot(&mut k, "06_lasso", None);
    with!(|ed: &mut Editor, p: &mut Paint| p.select(ed, None));
    k.ed.project.view.draw.tool = DrawTool::Select;
    shot(&mut k, "07_transform", None);
    with!(|_: &mut Editor, p: &mut Paint| p.set_xf_mode(XfMode::Warp));
    shot(&mut k, "08_warp", None);
    k.ed.project.view.draw.tool = DrawTool::Fill;
    shot(&mut k, "09_fill", None);
    k.ed.project.view.draw.tool = DrawTool::Liquify;
    shot(&mut k, "10_liquify", None);
    k.ed.project.view.draw.tool = DrawTool::Brush;
    with!(|ed: &mut Editor, p: &mut Paint| anim_tasks::start_adjust(ed, p, "color_balance"));
    shot(&mut k, "11_adjust", None);
    with!(|_: &mut Editor, p: &mut Paint| (p.task, p.preview) = (None, None));
    with!(anim_tasks::start_crop);
    shot(&mut k, "12_crop", None);
    with!(anim_tasks::start_text);
    shot(&mut k, "13_text", None);
    let mut d = k.ed.seq().drawing.clone();
    d.guides.kind = GuideKind::Perspective;
    k.ed.edit(Edit::SetDrawing(d));
    with!(|_: &mut Editor, p: &mut Paint| p.task = Some(anim_tasks::Task::Guide));
    shot(&mut k, "14_guide", None);
    with!(|_: &mut Editor, p: &mut Paint| {
        p.task = None;
        p.reference = Some(Default::default());
    });
    k.ed.anim_view.turn = 0.3;
    k.ed.anim_view.flip = true;
    k.ed.project.view.draw.frames_open = true;
    shot(&mut k, "15_animation", None);
    // The brush list and the layer menu.
    k.ed.anim_view = Default::default();
    with!(|_: &mut Editor, p: &mut Paint| p.reference = None);
    shot(&mut k, "16_layer_menu", Some(pos2(1337.0, 30.0)));
    // The Tray with its options out, pressure on and off, and put away.
    k.ed.project.view.draw.frames_open = false;
    k.ctx.data_mut(|d| d.insert_temp(egui::Id::unique("anim_tray_more"), true));
    shot(&mut k, "17_tray_options", None);
    let d = &k.ed.project.view.draw;
    let (key, on) = (d.pressure_key(d.tool), d.pressure_felt(d.tool, &k.ed.brushes));
    k.ed.brushes.set_pressure(&key, Some(!on));
    shot(&mut k, "18_tray_pressure", None);
    k.ed.brushes.set_pressure(&key, Some(true));
    k.ctx.data_mut(|d| d.insert_temp(super::animation::press_open_id(), true));
    shot(&mut k, "18_tray_press_settings", None);
    k.ed.project.view.draw.tool = DrawTool::Clone;
    k.ed.brushes.set_pressure("tool:clone", Some(true));
    shot(&mut k, "18_tray_press_settings_over_options", None);
    k.ed.project.view.draw.use_brush(halos_core::BrushKind::VectorPen);
    shot(&mut k, "18_tray_press_settings_vector", None);
    k.ed.project.view.draw.use_brush(halos_core::BrushKind::Ink);
    k.ctx.data_mut(|d| d.insert_temp(super::animation::press_open_id(), false));
    for b in ["hard_pen", "marker", "paint", "watercolor"] {
        k.ed.brushes.set_pressure(b, Some(true));
    }
    shot(&mut k, "18_tray_brushes", Some(pos2(504.0, 866.0)));
    k.ed.project.view.draw.tray_open = false;
    shot(&mut k, "19_tray_hidden", None);
    k.ed.project.view.draw.tool = DrawTool::Fill;
    shot(&mut k, "20_tray_hidden_fill", None);
}

/// The Image workspace with a `w` x `h` pixel canvas, drawn with black.
fn pixels(w: u32, h: u32) -> Desk {
    let mut k = Desk::new();
    let i = k.ed.project.ensure_image();
    k.ed.switch_to(i);
    k.step(vec![]);
    let e = halos_core::canvas_ops::begin(k.ed.seq(), w, h, halos_core::backdrop::Background::Clear, true, None).unwrap();
    assert!(k.ed.edit(e));
    let d = &mut k.ed.project.view.draw;
    (d.tool, d.color, d.pixel) = (DrawTool::Brush, [0, 0, 0, 255], Default::default());
    k.step(vec![]);
    k.step(vec![]);
    k
}

/// What's on the active layer: `#` where it is painted.
fn rows(k: &Desk) -> Vec<String> {
    let s = k.ed.seq();
    let r = s.drawing.frames[0].cel(k.layer()).cloned().unwrap_or_default();
    (0..s.height as i32).map(|y| (0..s.width as i32).map(|x| match r.pixel(x, y)[3] { 0 => '.', 255 => '#', _ => '?' }).collect()).collect()
}

#[test]
fn an_image_starts_from_a_page_and_becomes_a_canvas() {
    let mut k = Desk::new();
    let i = k.ed.project.ensure_image();
    k.ed.switch_to(i);
    k.step(vec![]);
    assert!(!k.ed.seq().drawing.is_started(), "nothing is made until something is chosen");
    // A pasted picture opens at its own size.
    let img = egui::ColorImage::filled([301, 77], egui::Color32::RED);
    k.step(vec![Event::PasteImage(img.into())]);
    let s = k.ed.seq();
    assert_eq!((s.width, s.height, s.drawing.pixel_art), (301, 77, false));
    assert_eq!(s.drawing.frames[0].cel(k.layer()).unwrap().pixel(300, 76), [255, 0, 0, 255]);
    k.step(vec![]);
    // Starting over keeps it until something else is chosen, and is one undo step.
    k.ed.anim_paint.start = true;
    k.step(vec![]);
    assert_eq!(k.ed.seq().width, 301);
    k.step(vec![Event::PasteImage(egui::ColorImage::filled([16, 16], egui::Color32::BLUE).into())]);
    // Pixel art goes on a canvas of its own: the picture is still there.
    let now = |k: &Desk| (k.ed.seq().width, k.ed.seq().drawing.pixel_art);
    assert_eq!(now(&k), (16, true));
    k.step(vec![]);
    let icon = |k: &mut Desk, glyph: &str| {
        press_text(k, glyph);
        k.step(vec![]);
    };
    icon(&mut k, egui_phosphor::regular::SLIDERS_HORIZONTAL);
    assert_eq!(now(&k), (301, false));
    icon(&mut k, egui_phosphor::regular::GRID_NINE);
    assert_eq!(now(&k), (16, true));
    // Another size, from the menu. What's drawn goes along, and undo brings it back.
    press_text(&mut k, "16 × 16");
    press_text(&mut k, "32 × 32   Character");
    assert_eq!(now(&k), (32, true));
    let blue = |k: &Desk, x, y| k.ed.seq().drawing.frames[0].cel(k.layer()).map_or([0; 4], |r| r.pixel(x, y));
    assert_eq!(blue(&k, 31, 31), [0, 0, 255, 255]);
    k.ed.undo();
    assert_eq!(now(&k), (16, true));
    // Or it keeps its size, in the middle.
    k.with(|ed, paint| super::image::resize(ed, paint, [32, 32], false));
    assert_eq!((blue(&k, 7, 7)[3], blue(&k, 8, 8)[3], blue(&k, 23, 23)[3], blue(&k, 24, 24)[3]), (0, 255, 255, 0));
    // The picture never changed.
    icon(&mut k, egui_phosphor::regular::SLIDERS_HORIZONTAL);
    assert_eq!((now(&k), k.ed.seq().height), ((301, false), 77));
}

#[test]
fn the_pixel_pen_paints_whole_pixels() {
    let mut k = pixels(8, 6);
    k.drag(&[(1.5, 1.5), (6.5, 1.5)]);
    assert_eq!(rows(&k), ["........", ".######.", "........", "........", "........", "........"]);
    k.ed.undo();
    // Click, then Shift+click: a straight line between them.
    k.click(0.5, 0.5);
    k.mods = Modifiers::SHIFT;
    let at = k.at(5.5, 5.5);
    let mods = Event::PointerMoved(at);
    k.time += 1.0;
    k.step(vec![Event::ModifiersChanged(Modifiers::SHIFT), mods]);
    k.step(vec![k.button(at, true)]);
    k.step(vec![k.button(at, false)]);
    k.mods = Modifiers::NONE;
    k.step(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    assert_eq!(rows(&k), ["#.......", ".#......", "..#.....", "...#....", "....#...", ".....#.."]);
    // Fill goes around the line, exactly.
    k.time += 1.0;
    k.tool(DrawTool::Fill);
    k.click(3.5, 0.5);
    let r = rows(&k);
    assert!(r[0] == "########" && r[5] == ".....###" && !r.concat().contains('?'), "{r:?}");
    // The size key steps by whole pixels.
    k.tool(DrawTool::Brush);
    let key = |key| vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
    k.step(key(Key::CloseBracket));
    assert_eq!(k.ed.project.view.draw.pixel.size, 2);
    k.step(key(Key::OpenBracket));
    k.step(key(Key::OpenBracket));
    assert_eq!(k.ed.project.view.draw.pixel.size, 1);
}

#[test]
fn shapes_and_gradients_are_dragged_out() {
    let mut k = pixels(8, 6);
    k.tool(DrawTool::Shape);
    k.ed.project.view.draw.figure = halos_core::pixel::Figure::Rectangle;
    k.drag(&[(1.5, 1.5), (5.5, 4.5)]);
    assert_eq!(rows(&k), ["........", ".#####..", ".#...#..", ".#...#..", ".#####..", "........"]);
    k.ed.undo();
    assert!(!rows(&k).concat().contains('#'), "one undo step");
    k.tool(DrawTool::Gradient);
    k.drag(&[(0.5, 3.0), (7.5, 3.0)]);
    let r = rows(&k);
    assert!(r.iter().all(|l| l.starts_with('#') && l.ends_with('.')) && !r.concat().contains('?'), "{r:?}");
}

#[test]
fn a_picture_saves_as_it_looks() {
    let mut k = pixels(4, 2);
    k.click(0.5, 0.5);
    let dir = std::env::temp_dir().join(format!("halos-image-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("a.png");
    super::image::write(&k.ed, &super::image::Save::png(4), &p).unwrap();
    let img = halos_media::decode::load_image(&p.to_string_lossy()).unwrap();
    assert_eq!((img.dimensions(), img.get_pixel(3, 3).0, img.get_pixel(4, 0).0[3]), ((16, 8), [0, 0, 0, 255], 0));
    std::fs::remove_dir_all(dir).ok();
}

/// A 400 x 300 photo in the Image workspace: a gray wall and an orange ball.
fn photo() -> Desk {
    let mut k = Desk::new();
    let i = k.ed.project.ensure_image();
    k.ed.switch_to(i);
    k.step(vec![]);
    let px = (0..400 * 300).map(|i| if ((i % 400) as f32 - 200.0).hypot((i / 400) as f32 - 150.0) < 60.0 { egui::Color32::from_rgb(220, 120, 30) } else { egui::Color32::from_rgb(90, 100, 110) }).collect();
    k.step(vec![Event::PasteImage(egui::ColorImage::new([400, 300], px).into())]);
    k.step(vec![]);
    k
}

/// The finished picture's pixel.
fn seen(k: &Desk, x: i32, y: i32) -> [u8; 4] {
    let s = k.ed.seq();
    s.drawing.flattened(0, s.width, s.height).pixel(x, y)
}

/// Clicks the first text on screen that reads `text`.
fn press_text(k: &mut Desk, text: &str) {
    let ed = &mut k.ed;
    k.time += 1.0;
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(k.time), ..Default::default() };
    let mut out = k.ctx.run_ui(input, |ui| animation::show(ui, ed));
    out.textures_delta.clear();
    fn find(s: &egui::Shape, text: &str) -> Option<Pos2> {
        match s {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos + t.galley.size() / 2.0),
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
            _ => None,
        }
    }
    let at = out.shapes.iter().find_map(|s| find(&s.shape, text)).unwrap_or_else(|| panic!("{text} isn't on screen"));
    k.step(vec![Event::PointerMoved(at)]);
    k.step(vec![k.button(at, true)]);
    k.step(vec![k.button(at, false)]);
    k.step(vec![]);
}

fn wait_for_job(k: &mut Desk) {
    for _ in 0..600 {
        k.step(vec![]);
        if k.ed.anim_paint.job.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("the job never ended");
}

#[test]
fn a_photo_opens_for_editing_and_adjusts_without_being_touched() {
    let mut k = photo();
    assert!(super::photo::editing(&k.ed) && k.ed.project.view.draw.tool == DrawTool::Hand, "a stray click paints nothing");
    press_text(&mut k, "Light");
    let l = k.ed.seq().drawing.layers[0].clone();
    assert_eq!((l.name.as_str(), l.adjust.as_ref().map(|t| t.values.clone())), ("Light", Some(vec![0.0; 6])));
    // Its settings take the place of the list, and its mask is what brushes paint on.
    let mut d = k.ed.seq().drawing.clone();
    d.layers[0].adjust.as_mut().unwrap().values[0] = 50.0;
    assert!(k.ed.edit(Edit::SetDrawing(d)));
    assert!(seen(&k, 20, 20)[0] > 120);
    k.tool(DrawTool::Brush);
    k.drag(&[(10.0, 20.0), (60.0, 20.0)]);
    assert_eq!(seen(&k, 30, 20), [90, 100, 110, 255], "kept out of it");
    press_text(&mut k, "Show");
    k.drag(&[(10.0, 20.0), (60.0, 20.0)]);
    assert!(seen(&k, 30, 20)[0] > 120, "and back in");
    // Tools for the picture say to pick it first.
    k.tool(DrawTool::Heal);
    k.click(200.0, 150.0);
    assert!(k.ed.status.contains("adjustment"), "{}", k.ed.status);
    // Painting and pixel art are a click away, and back.
    press_text(&mut k, egui_phosphor::regular::PAINT_BRUSH);
    assert!(k.ed.project.view.draw.painting && !super::photo::editing(&k.ed));
    press_text(&mut k, egui_phosphor::regular::SLIDERS_HORIZONTAL);
    assert!(super::photo::editing(&k.ed));
}

#[test]
fn healing_and_cutting_out_work_beside_the_app() {
    let mut k = photo();
    k.tool(DrawTool::Heal);
    k.ed.project.view.draw.size = 90.0;
    k.drag(&[(160.0, 120.0), (240.0, 120.0), (240.0, 180.0), (160.0, 180.0), (160.0, 120.0)]);
    wait_for_job(&mut k);
    let p = seen(&k, 200, 150);
    assert!(p[0].abs_diff(90) < 8 && p[2].abs_diff(110) < 8, "the ball is gone: {p:?}");
    k.ed.undo();
    assert_eq!(seen(&k, 200, 150), [220, 120, 30, 255], "one undo step");
    press_text(&mut k, "Remove Background");
    wait_for_job(&mut k);
    assert_eq!((seen(&k, 10, 10)[3], seen(&k, 200, 150)), (0, [220, 120, 30, 255]));
    // Moving the layer takes the mask along.
    k.tool(DrawTool::Select);
    k.drag(&[(200.0, 150.0), (260.0, 150.0)]);
    assert_eq!((seen(&k, 150, 150)[3], seen(&k, 310, 150)), (0, [220, 120, 30, 255]), "{}", k.ed.status);
    k.ed.undo();
    // Without a selection there's nothing to remove.
    k.ed.project.view.draw.selection = None;
    press_text(&mut k, "Remove What's Selected");
    assert!(k.ed.status.contains("Select"));
}

#[test]
fn the_pen_draws_paths_on_pictures() {
    let mut k = photo();
    k.run(Action::PathTool);
    assert!(k.ed.project.view.draw.tool == DrawTool::Pen);
    let shape = |k: &Desk| super::pen::shape(&k.ed.anim_paint);
    k.click(20.0, 100.0);
    k.click(120.0, 100.0);
    k.click(120.0, 200.0);
    k.click(20.0, 200.0);
    // Undo takes the last point back, and leaves the picture alone.
    k.run(Action::Undo);
    assert_eq!((shape(&k), k.ed.seq().drawing.layers.len()), ((3, false), 1));
    k.click(20.0, 200.0);
    k.click(20.0, 100.0);
    assert_eq!(shape(&k), (4, true), "the first point closes it");
    let gray = [90, 100, 110, 255];
    assert_eq!(seen(&k, 70, 150), gray, "nothing is painted yet");
    (k.ed.project.view.draw.color, k.ed.project.view.draw.opacity) = ([200, 0, 0, 255], 100.0);
    press_text(&mut k, "Fill");
    assert_eq!((seen(&k, 70, 150), seen(&k, 70, 90)), ([200, 0, 0, 255], gray));
    // Now Undo is about the picture, and the path is still there.
    let ctx = k.ctx.clone();
    if !animation::run(&ctx, &mut k.ed, Action::Undo) {
        k.ed.undo();
    }
    assert_eq!((seen(&k, 70, 150), shape(&k)), (gray, (4, true)));
    // A corner moves, and only what's inside stays.
    k.drag(&[(120.0, 200.0), (180.0, 260.0)]);
    press_text(&mut k, "Mask");
    assert_eq!((seen(&k, 150, 220)[3], seen(&k, 300, 50)[3], shape(&k)), (255, 0, (0, false)));
    k.ed.undo();
    // Dragging makes a curve; Esc closes, then lets go.
    k.drag(&[(50.0, 150.0), (50.0, 100.0)]);
    k.drag(&[(150.0, 150.0), (150.0, 200.0)]);
    k.click(100.0, 250.0);
    k.run(Action::Deselect);
    assert_eq!(shape(&k), (3, true));
    press_text(&mut k, "Select");
    assert!(k.ed.project.view.draw.selection.as_ref().is_some_and(|s| s.at(80, 125) > 0.5), "it bulges up");
    k.click(50.0, 50.0);
    k.run(Action::Deselect);
    assert_eq!(shape(&k), (0, false));
}
