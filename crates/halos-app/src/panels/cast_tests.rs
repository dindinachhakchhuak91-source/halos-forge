//! The character screens, used with a mouse the way a person would.

use egui::{Event, Pos2, Rect, pos2, vec2};
use halos_core::character::{Channel, Pose, puppet, rig, sample};
use halos_core::{DrawTool, FrameRate, Stage};

use super::anim_tests::{Desk, SCREEN, camera};
use super::{cast, cast_pose};
use crate::keymap::Action;

/// A desk with the finished sample character open.
fn desk(stage: Stage) -> Desk {
    let mut k = Desk::new();
    let s = sample::sample(FrameRate::FPS_24, 1280, 720);
    k.ed.project.sequences.push(s);
    let i = k.ed.project.sequences.len() - 1;
    k.ed.switch_to(i);
    k.ed.playhead = 0.0;
    k.with(|ed, p| cast::set_stage(ed, &mut p.cast, stage));
    k.step(vec![]);
    k
}

fn bone(k: &Desk, name: &str) -> usize {
    cast::character(&k.ed).unwrap().bones.iter().position(|b| b.name == name).unwrap()
}

fn posed(k: &Desk) -> rig::Posed {
    let c = cast::character(&k.ed).unwrap();
    let r = rig::Rig::new(c, &k.ed.seq().drawing, 1280, 720);
    r.pose(c, &Pose::at(c, puppet::held(c, k.ed.playhead_frame() as f32)))
}

/// Presses at `a` on screen, moves to `b`, lets go.
fn pull(k: &mut Desk, a: Pos2, b: Pos2) {
    k.step(vec![Event::PointerMoved(a)]);
    k.step(vec![k.button(a, true)]);
    for i in 1..=8 {
        k.step(vec![Event::PointerMoved(a.lerp(b, i as f32 / 8.0))]);
    }
    k.step(vec![k.button(b, false)]);
    k.step(vec![]);
    k.time += 1.0;
}

fn value(k: &Desk, b: Option<usize>, ch: Channel) -> f32 {
    let c = cast::character(&k.ed).unwrap();
    c.value(b.map(|b| c.bones[b].id), ch, k.ed.playhead_frame() as f32)
}

#[test]
fn the_ring_turns_one_bone_and_the_tip_swings_it() {
    let mut k = desk(Stage::Animate);
    k.ed.playhead = 10.0;
    let (arm, fore) = (bone(&k, "Left Upper Arm"), bone(&k, "Left Forearm"));
    // A click on the arm picks its bone.
    let b = posed(&k).bones[fore];
    let mid = k.at(b.from[0] * 0.4 + b.to[0] * 0.6, b.from[1] * 0.4 + b.to[1] * 0.6);
    pull(&mut k, mid, mid);
    assert_eq!(k.ed.project.view.draw.bone, Some(cast::character(&k.ed).unwrap().bones[fore].id));
    assert!(cast::character(&k.ed).unwrap().tracks.is_empty(), "a click changes nothing");
    // The ring's knob: straight at the front it is just off the middle.
    let was = k.ed.seq().drawing.clone();
    let knob = k.knob();
    pull(&mut k, knob.0, knob.0 + vec2(40.0, 0.0));
    let turn = value(&k, Some(fore), Channel::Turn);
    assert!(turn > 20.0, "{turn}");
    assert_eq!((value(&k, Some(arm), Channel::Turn), value(&k, Some(fore), Channel::Swing)), (0.0, 0.0), "only the lower arm turns");
    k.ed.undo();
    k.step(vec![]);
    assert_eq!(k.ed.seq().drawing, was, "one step");
    let knob = k.knob();
    pull(&mut k, knob.1, knob.1 + vec2(0.0, 30.0));
    assert!(value(&k, Some(fore), Channel::Tilt).abs() > 10.0);
    // Its end follows the pointer.
    let b = posed(&k).bones[fore];
    let tip = k.at(b.to[0], b.to[1]);
    pull(&mut k, tip, tip + vec2(60.0, -20.0));
    let now: Vec<f32> = Channel::BONE.iter().map(|c| value(&k, Some(fore), *c)).collect();
    let e = posed(&k).bones[fore].to;
    assert!(now[0].abs() > 10.0, "{now:?} {b:?} {e:?}");
    // Its keys go with Delete.
    k.run(Action::Delete);
    assert!(!cast::character(&k.ed).unwrap().key_times(None).contains(&10));
}

#[test]
fn hands_take_the_arm_along_and_the_hips_everything() {
    let mut k = desk(Stage::Animate);
    let (arm, hand) = (bone(&k, "Left Upper Arm"), bone(&k, "Left Hand"));
    let b = posed(&k).bones[hand];
    let at = k.at((b.from[0] + b.to[0]) / 2.0, (b.from[1] + b.to[1]) / 2.0);
    pull(&mut k, at, at + vec2(10.0, -80.0));
    assert!(value(&k, Some(arm), Channel::Swing).abs() > 5.0, "the upper arm bends too");
    let b = posed(&k).bones[0];
    k.ed.project.view.draw.bone = None;
    let at = k.at((b.from[0] + b.to[0]) / 2.0, (b.from[1] + b.to[1]) / 2.0);
    pull(&mut k, at, at + vec2(50.0, 0.0));
    assert!(value(&k, None, Channel::MoveX) > 40.0, "{}", value(&k, None, Channel::MoveX));
}

#[test]
fn joints_drag_on_the_page_and_test_poses_keep_nothing() {
    let mut k = desk(Stage::Rig);
    let fore = bone(&k, "Left Forearm");
    let s = k.ed.seq();
    let p = rig::placed(cast::character(&k.ed).unwrap(), &s.drawing, 0, 1280, 720)[fore].unwrap();
    let from = k.at(p.from[0], p.from[1]);
    pull(&mut k, from, from + vec2(12.0, 9.0));
    let c = cast::character(&k.ed).unwrap();
    let f = k.ed.seq().drawing.frames[0].id;
    let now = *c.bones[fore].on(f).unwrap();
    assert!(now.by_hand && now.from[0] > p.from[0] + 5.0, "{p:?} {now:?}");
    let was = k.ed.seq().drawing.clone();
    k.with(|_, p| p.cast.testing = true);
    let b = posed(&k).bones[fore];
    let at = k.at((b.from[0] + b.to[0]) / 2.0, (b.from[1] + b.to[1]) / 2.0);
    pull(&mut k, at, at + vec2(60.0, 0.0));
    assert!(k.ed.anim_paint.cast.test.is_some());
    assert_eq!(k.ed.seq().drawing, was);
}

#[test]
fn filling_a_part_colors_it_on_every_page() {
    let mut k = desk(Stage::Draw);
    let d = k.ed.seq().drawing.clone();
    let body = d.layers.iter().find(|l| l.name == "Body").unwrap().id;
    k.ed.project.view.draw.layer = Some(body);
    k.ed.project.view.draw.color = [30, 90, 210, 255];
    k.tool(DrawTool::Fill);
    let b = d.frames[0].layer_bounds(body).unwrap();
    k.click((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
    let now = &k.ed.seq().drawing;
    for (i, f) in now.frames.iter().enumerate() {
        let r = f.looks(body, 1280, 720).unwrap();
        let b = r.bounds().unwrap();
        let n = (b[1] as i32..b[3] as i32).step_by(3).flat_map(|y| (b[0] as i32..b[2] as i32).step_by(3).map(move |x| (x, y))).filter(|(x, y)| r.pixel(*x, *y)[..3] == [30, 90, 210]).count();
        assert!(n > 50, "page {}: {n}", i + 1);
    }
    k.ed.undo();
    k.step(vec![]);
    assert_eq!(k.ed.seq().drawing, d, "one step");
    // The keys for frames leave pages alone.
    k.run(Action::NewFrame);
    assert_eq!(k.ed.seq().drawing.frames.len(), d.frames.len());
}

#[test]
fn the_menu_makes_a_character_and_removing_asks() {
    let mut k = desk(Stage::Draw);
    let click = |k: &mut Desk, text: &str| {
        let at = k.text(text).unwrap_or_else(|| panic!("{text} isn't on screen"));
        pull(k, at, at);
        k.step(vec![]);
    };
    click(&mut k, egui_phosphor::regular::PERSON_ARMS_SPREAD);
    click(&mut k, "Person");
    click(&mut k, "Face");
    assert!(k.text("Animal").is_none(), "the list folds away once chosen");
    click(&mut k, "3");
    click(&mut k, "Start Drawing");
    let s = k.ed.seq();
    assert_eq!((s.name.as_str(), s.drawing.frames.len()), ("Face", 3));
    assert_eq!(k.ed.project.characters().count(), 2);
    click(&mut k, egui_phosphor::regular::PERSON_ARMS_SPREAD);
    click(&mut k, "Remove…");
    assert_eq!(k.ed.project.characters().count(), 2, "asks first");
    click(&mut k, "Remove");
    assert_eq!(k.ed.project.characters().count(), 1);
    assert_eq!(k.ed.seq().kind, halos_core::SeqKind::Animation);
}

#[test]
fn draw_page_after_page_then_rig() {
    let mut k = Desk::new();
    let i = k.ed.project.add_character("Bob", halos_core::character::Template::Person, 3, false);
    k.ed.switch_to(i);
    k.step(vec![]);
    k.step(vec![]);
    k.ed.project.view.draw.layer = Some(k.ed.seq().drawing.layers[0].id);
    k.drag(&[(400.0, 200.0), (600.0, 200.0)]);
    assert!(!k.ed.seq().drawing.frames[0].cels.is_empty());
    // Next, Next, Done: the button at the right end of the pages.
    for want in [1, 2] {
        let at = k.next();
        pull(&mut k, at, at);
        assert_eq!(super::animation::current(&k.ed), want);
    }
    let at = k.next();
    pull(&mut k, at, at);
    assert_eq!(cast::stage(&k.ed), Stage::Rig);
    k.with(|ed, p| cast::set_stage(ed, &mut p.cast, Stage::Animate));
    assert_eq!(k.ed.playhead_frame(), 0);
    k.ed.playhead = 7.0;
    k.with(|ed, p| cast::set_stage(ed, &mut p.cast, Stage::Draw));
    assert_eq!(super::animation::current(&k.ed), 2, "back on the page it was");
    k.with(|ed, p| cast::set_stage(ed, &mut p.cast, Stage::Animate));
    assert_eq!(k.ed.playhead_frame(), 7);
}

impl Desk {
    /// The middle of the text on screen that reads exactly `what`.
    fn text(&mut self, what: &str) -> Option<Pos2> {
        self.time += 0.3;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), time: Some(self.time), ..Default::default() };
        let ed = &mut self.ed;
        let mut out = self.ctx.run_ui(input, |ui| super::animation::show(ui, ed));
        out.textures_delta.clear();
        fn find(s: &egui::Shape, what: &str) -> Option<Pos2> {
            match s {
                egui::Shape::Text(t) if t.galley.text() == what => Some(t.visual_bounding_rect().center()),
                egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, what)),
                _ => None,
            }
        }
        out.shapes.iter().rev().find_map(|s| find(&s.shape, what))
    }

    /// The knobs of the ring and the arc on screen.
    fn knob(&mut self) -> (Pos2, Pos2) {
        let area = self.ctx.read_response(egui::Id::unique("anim_canvas")).unwrap().rect;
        cast_pose::knobs(&self.ed, &self.ed.anim_paint, self.page(area)).expect("a bone is picked")
    }

    /// The middle of Next.
    fn next(&self) -> Pos2 {
        let r: Rect = self.ctx.viewport_rect();
        pos2(r.right() - 60.0, r.bottom() - cast::PAGES_H / 2.0)
    }
}

/// Pictures of the screens to look at: `HALOS_TEST_PNG=folder`.
#[test]
#[ignore]
fn cast_pictures() {
    let mut frame = camera();
    let bottom = SCREEN.y;
    let mut k = desk(Stage::Draw);
    // Nothing from the plain desk's textures.
    (k.ctx, k.ed.anim_paint) = (egui::Context::default(), Default::default());
    crate::theme::apply(&k.ctx);
    crate::theme::install_fonts(&k.ctx);
    k.ed.project.view.draw.tray_open = true;
    let mut snap = |k: &mut Desk, name: &str, click: Option<Pos2>| {
        for _ in 0..3 {
            frame(k, vec![], None);
        }
        if let Some(at) = click {
            frame(k, vec![Event::PointerMoved(at)], None);
            frame(k, vec![k.button(at, true)], None);
            frame(k, vec![k.button(at, false)], None);
            for _ in 0..12 {
                frame(k, vec![], None);
            }
            if name == "cast_menu_kinds" {
                let at = pos2(420.0, 333.0);
                frame(k, vec![Event::PointerMoved(at)], None);
                frame(k, vec![k.button(at, true)], None);
                frame(k, vec![k.button(at, false)], None);
                for _ in 0..12 {
                    frame(k, vec![], None);
                }
            }
        }
        frame(k, vec![], Some(name));
        k.time += 1.0;
        if click.is_some() {
            // Closes what opened.
            let key = |pressed| Event::Key { key: egui::Key::Escape, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
            frame(k, vec![key(true)], None);
            frame(k, vec![key(false)], None);
        }
    };
    let body = k.ed.seq().drawing.layers.iter().find(|l| l.name == "Body").unwrap().id;
    k.ed.project.view.draw.layer = Some(body);
    let mut d = k.ed.seq().drawing.clone();
    (d.onion.on, d.onion.faded) = (true, true);
    k.ed.edit(halos_core::Edit::SetDrawing(d));
    cast::go_to_page(&mut k.ed, 1);
    snap(&mut k, "cast_draw", None);
    snap(&mut k, "cast_menu", Some(pos2(305.0, 34.0)));
    // The same menu, with its dropdown open.
    snap(&mut k, "cast_menu_kinds", Some(pos2(305.0, 34.0)));
    snap(&mut k, "cast_under", Some(pos2(108.0, bottom - 48.0)));
    cast::go_to_page(&mut k.ed, 0);
    let mut paint = std::mem::take(&mut k.ed.anim_paint);
    cast::set_stage(&mut k.ed, &mut paint.cast, Stage::Rig);
    k.ed.anim_paint = paint;
    let fore = bone(&k, "Left Forearm");
    let id = cast::character(&k.ed).unwrap().bones[fore].id;
    k.ed.project.view.draw.bone = Some(id);
    snap(&mut k, "cast_rig", None);
    let mut paint = std::mem::take(&mut k.ed.anim_paint);
    cast::set_stage(&mut k.ed, &mut paint.cast, Stage::Animate);
    k.ed.anim_paint = paint;
    cast::change(&mut k.ed, None, |c| {
        halos_core::character::motion::apply(c, halos_core::character::motion::Motion::Walk, 0, 2, 1.0, FrameRate::FPS_24).unwrap();
        c.set(Some(id), Channel::Turn, 6, 70.0, true);
        c.set(Some(id), Channel::Swing, 6, -70.0, true);
        c.poses = ["Hello", "Arms Crossed"].map(|n| halos_core::character::SavedPose { name: n.into(), values: Vec::new() }).to_vec();
    });
    k.ed.playhead = 6.0;
    snap(&mut k, "cast_animate", None);
    for (i, x) in [392.0, 466.0, 516.0].into_iter().enumerate() {
        snap(&mut k, &format!("cast_menu_{i}"), Some(pos2(x, bottom - 140.0)));
    }
}
