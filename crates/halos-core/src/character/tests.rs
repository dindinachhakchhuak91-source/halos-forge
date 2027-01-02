use super::rig::Pose;
use super::*;
use crate::backdrop::Backdrop;
use crate::{FrameRate, Sequence};

fn person() -> Sequence {
    sample::sample(FrameRate::FPS_30, 1920, 1080)
}

/// Poses side by side, for looking at: `HALOS_TEST_PNG=<dir> cargo test ... -- --ignored`.
pub(crate) fn strip(s: &Sequence, poses: &[Vec<(&str, Channel, f32)>], zoom: [f32; 3], size: (u32, u32), name: &str) {
    let Ok(dir) = std::env::var("HALOS_TEST_PNG") else { return };
    let c = s.drawing.character.as_deref().unwrap();
    let p = Puppet::new(s).unwrap();
    let (w, h) = size;
    let mut out = vec![255u8; (w * poses.len() as u32 * h * 4) as usize];
    for (i, set) in poses.iter().enumerate() {
        let px = p.paint_pose(c, &posed(c, set), size, zoom);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let a = &px[(y * w as usize + x) * 4..][..4];
                let o = &mut out[(y * w as usize * poses.len() + i * w as usize + x) * 4..][..4];
                (0..3).for_each(|k| o[k] = (a[k] as u32 + 236 * (255 - a[3] as u32) / 255).min(255) as u8);
            }
        }
    }
    std::fs::write(format!("{dir}/{name}.png"), crate::paint::png(&out, w * poses.len() as u32, h)).unwrap();
}

pub(crate) fn posed(c: &Character, set: &[(&str, Channel, f32)]) -> Pose {
    let mut p = Pose::rest(c.bones.len());
    for (b, ch, v) in set {
        match Channel::BONE.iter().position(|x| x == ch) {
            Some(j) => p.bones[c.bone_index(c.bone_named(b).unwrap().id).unwrap()][j] = *v,
            None => p.set(*ch, *v),
        }
    }
    p
}

#[test]
#[ignore]
fn pictures() {
    use Channel::*;
    let s = person();
    if let Ok(dir) = std::env::var("HALOS_TEST_PNG") {
        // The pages as drawn.
        for i in 0..5 {
            let (px, w, h) = s.drawing.render_frame(i, 1920, 1080, 640, &Backdrop::color([236; 3]));
            std::fs::write(format!("{dir}/page{i}.png"), crate::paint::png(&px, w, h)).unwrap();
        }
    }
    let body = [0.5, -960.0 * 0.5 + 140.0, -40.0];
    strip(&s, &[0.0, 22.5, 45.0, 67.0, 90.0, 112.0, 135.0, 180.0, 250.0, 320.0].map(|y| vec![("Hips", Turn, y)]), body, (280, 520), "turn");
    strip(&s, &[15.0, 22.5, 30.0].map(|y| vec![("Hips", Turn, y)]), [1.3, -760.0 * 1.3, -120.0], (520, 620), "turn_mid");
    strip(&s, &[0.0, 60.0, 100.0].map(|y| vec![("", Blink, y)]), [3.0, -850.0 * 3.0, -190.0 * 3.0], (660, 300), "blink");
    let t = sample::build(FrameRate::FPS_30, 1920, 1080, true);
    let arms = [1.4, -1000.0 * 1.4, -380.0 * 1.4];
    strip(&t, &[vec![], vec![("Right Forearm", Turn, 90.0)], vec![("Right Forearm", Swing, -50.0)], vec![("Right Forearm", Swing, -100.0), ("Right Forearm", Turn, 90.0)], vec![("Right Forearm", Swing, 60.0)], vec![("Hips", Turn, 45.0), ("Right Forearm", Tilt, 60.0)]], arms, (400, 460), "two_layers");
    let mut w = person();
    let c = w.drawing.character.as_mut().unwrap();
    motion::apply(c, motion::Motion::Walk, 0, 1, 1.0, FrameRate::FPS_30).unwrap();
    c.set(Some(c.bones[0].id), Turn, 0, 60.0, false);
    motion::apply(c, motion::Motion::Wave, 40, 1, 1.0, FrameRate::FPS_30).unwrap();
    motion::apply(c, motion::Motion::Jump, 100, 1, 1.0, FrameRate::FPS_30).unwrap();
    let c = w.drawing.character.as_deref().unwrap();
    let pose = |t: f32| c.snapshot(t).into_iter().map(|(b, ch, v)| (b.map_or("", |b| c.bone(b).unwrap().name.as_str()), ch, v)).chain([MoveX, MoveY].map(|m| ("", m, c.value(None, m, t)))).collect::<Vec<_>>();
    strip(&w, &[0.0, 4.0, 8.0, 12.0, 15.0, 19.0, 23.0, 27.0, 54.0, 60.0, 105.0, 114.0, 128.0].map(pose), [0.4, -960.0 * 0.4 + 110.0, 10.0], (220, 420), "motions");
    let arm = [1.4, -1000.0 * 1.4, -380.0 * 1.4];
    strip(&s, &[0.0, 30.0, 60.0, 90.0, 120.0, 180.0].map(|y| vec![("Right Forearm", Turn, y)]), arm, (260, 460), "forearm_turn");
    strip(&s, &[0.0, -40.0, -80.0, -120.0, -150.0].map(|y| vec![("Right Forearm", Swing, y)]), arm, (420, 460), "forearm_swing");
    strip(&s, &[-40.0, -90.0].iter().flat_map(|y| [45.0, 90.0].map(|t| vec![("Right Forearm", Swing, *y), ("Right Forearm", Turn, t)])).collect::<Vec<_>>(), arm, (420, 460), "forearm_both");
    strip(&s, &[0.0, 30.0, 60.0, 90.0, 120.0].map(|y| vec![("Right Forearm", Tilt, y)]), arm, (300, 460), "forearm_tilt");
    strip(&s, &[vec![], vec![("Head", Turn, 30.0)], vec![("Head", Turn, -60.0)], vec![("Head", Tilt, 25.0)], vec![("Head", Tilt, -25.0)], vec![("", LookX, 80.0)], vec![("", LookX, -70.0), ("", LookY, 60.0)], vec![("", Blink, 50.0)], vec![("", Blink, 100.0)], vec![("", Mouth, 1.0)], vec![("", Mouth, 3.0)], vec![("", Smile, 100.0), ("", Open, 60.0)], vec![("", Smile, -80.0)]], [0.9, -960.0 * 0.9 + 120.0, -90.0], (240, 330), "face");
    strip(&s, &[vec![("Left Upper Arm", Swing, 70.0), ("Left Forearm", Swing, 60.0), ("Right Thigh", Tilt, 60.0), ("Right Shin", Tilt, -80.0)], vec![("Hips", Turn, 90.0), ("Left Thigh", Tilt, 40.0), ("Left Shin", Tilt, -30.0), ("Right Thigh", Tilt, -30.0), ("Right Shin", Tilt, -30.0), ("Left Upper Arm", Tilt, -40.0), ("Right Upper Arm", Tilt, 40.0), ("Right Forearm", Tilt, 40.0)], vec![("Chest", Turn, 40.0), ("Chest", Swing, 15.0), ("Head", Turn, -40.0)]], body, (380, 520), "poses");
}

fn diff(a: &[u8], b: &[u8]) -> (usize, u8) {
    (a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 40).count() / 4, a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0))
}

#[test]
fn a_page_at_rest_looks_as_drawn() {
    let s = person();
    let c = s.drawing.character.as_deref().unwrap();
    let p = Puppet::new(&s).unwrap();
    let px = p.paint_pose(c, &posed(c, &[]), (960, 540), [0.5, 0.0, 0.0]);
    let (full, ..) = s.drawing.render_frame(0, 1920, 1080, 960, &Backdrop::color([255; 3]));
    let on: Vec<u8> = px.chunks_exact(4).flat_map(|p| [0, 1, 2, 3].map(|k| if k == 3 { 255 } else { p[k].saturating_add(255 - p[3]) })).collect();
    let (n, _) = diff(&on, &full);
    assert!(n < 500, "{n} of 518400 pixels differ");
}

#[test]
fn turning_only_the_forearm_leaves_the_upper_arm_and_joins_smoothly() {
    let s = person();
    let c = s.drawing.character.as_deref().unwrap();
    let p = Puppet::new(&s).unwrap();
    let draw = |v: f32| p.paint_pose(c, &posed(c, &[("Right Forearm", Channel::Turn, v)]), (1920, 1080), [1.0, 0.0, 0.0]);
    let (a, b) = (draw(0.0), draw(90.0));
    let elbow = p.rig.pose(c, &posed(c, &[])).bones[c.bone_index(c.bone_named("Right Forearm").unwrap().id).unwrap()].from;
    let split = (elbow[1] - 45.0) as usize * 1920 * 4;
    assert_eq!(diff(&a[..split], &b[..split]).1, 0, "nothing above the elbow moves");
    assert!(diff(&a[split..], &b[split..]).0 > 300, "the forearm shows another side");
    // The arm's outer edge has no step anywhere along it, for any turn.
    for turn in [30.0, 60.0, 90.0, 150.0] {
        let px = draw(turn);
        let edge = |y: usize| (elbow[0] as usize - 60..elbow[0] as usize + 120).rev().find(|x| px[(y * 1920 + x) * 4 + 3] > 128).unwrap() as i32;
        let ys = elbow[1] as usize - 60..elbow[1] as usize + 70;
        let worst = ys.map(|y| (edge(y + 1) - edge(y)).abs()).max().unwrap();
        assert!(worst <= 2, "a step of {worst} px at the elbow, turned {turn}");
    }
}

#[test]
fn reaching_brings_the_hand_there() {
    let s = person();
    let c = s.drawing.character.as_deref().unwrap();
    let p = Puppet::new(&s).unwrap();
    let b = c.bone_index(c.bone_named("Right Forearm").unwrap().id).unwrap();
    let mut pose = posed(c, &[]);
    let goal = [1180.0, 480.0];
    for (b, k, v) in p.rig.reach(c, &pose, b, goal, 2) {
        pose.bones[b][k] = v;
    }
    let to = p.rig.pose(c, &pose).bones[b].to;
    assert!((to[0] - goal[0]).hypot(to[1] - goal[1]) < 3.0, "{to:?}");
}

#[test]
fn a_planted_foot_stays_when_the_body_sinks() {
    let mut s = person();
    let c = s.drawing.character.as_mut().unwrap();
    c.bones.iter_mut().filter(|b| b.name.ends_with("Foot")).for_each(|b| b.planted = true);
    let c = s.drawing.character.as_deref().unwrap();
    let p = Puppet::new(&s).unwrap();
    let foot = c.bone_index(c.bone_named("Left Foot").unwrap().id).unwrap();
    let (a, b) = (p.rig.pose(c, &posed(c, &[])).bones[foot].from, p.rig.pose(c, &posed(c, &[("", Channel::MoveY, 50.0)])).bones[foot].from);
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 4.0, "{a:?} {b:?}");
}

#[test]
fn faces_go_around_the_head() {
    let s = person();
    let c = s.drawing.character.as_deref().unwrap();
    let p = Puppet::new(&s).unwrap();
    // The white of the left eye is gone from behind, and there from the front.
    let white = |yaw: f32| {
        let px = p.paint_pose(c, &posed(c, &[("Hips", Channel::Turn, yaw)]), (960, 540), [0.5, 0.0, 0.0]);
        px.chunks_exact(4).filter(|p| p[0] > 245 && p[1] > 245 && p[2] > 240).count()
    };
    assert!(white(0.0) > 150);
    assert_eq!(white(180.0), 0);
    assert!(white(90.0) < white(0.0) / 2);
}

#[test]
fn keys_poses_and_names() {
    let s = person();
    let mut c = *s.drawing.character.clone().unwrap();
    assert_eq!(c.problem(), None);
    let arm = c.bone_named("left upper arm").unwrap().id;
    c.set(Some(arm), Channel::Swing, 12, 40.0, true);
    assert_eq!(c.value(Some(arm), Channel::Swing, 0.0), 0.0, "the start stays as it was");
    assert_eq!(c.value(Some(arm), Channel::Swing, 12.0), 40.0);
    assert_eq!(c.key_times(None), [0, 12]);
    let pose = c.snapshot(12.0);
    let m = c.mirrored_pose(&pose);
    let right = c.bone_named("Right Upper Arm").unwrap().id;
    assert!(m.contains(&(Some(right), Channel::Swing, -40.0)));
    c.move_keys(12, 20, None);
    assert_eq!(c.key_times(None), [0, 20]);
    assert!(c.remove_keys(20, None));
    assert_eq!(other_side("Left Arm").as_deref(), Some("Right Arm"));
    assert_eq!(Role::guess("Left Eyebrow"), Role::Brow);
    assert_eq!(Role::guess("Pupil L"), Role::Iris);
    assert!(c.remove_bone(arm));
    assert_eq!(c.problem(), None, "what hung from it hangs from the chest");
}

#[test]
fn a_part_changes_color_on_every_page_with_its_shading() {
    let s = person();
    let d = &s.drawing;
    let layer = d.layers.iter().find(|l| l.name == "Left Arm").unwrap().id;
    let jobs = recolor::colors(d, 0, layer, 1920, 1080);
    assert_eq!(jobs[0].0, recolor::Job::Base);
    assert!(jobs.iter().any(|j| j.0 == recolor::Job::Line), "{jobs:?}");
    let edit = recolor::change(d, layer, None, jobs[0].1, [200, 60, 50], recolor::RANGE).unwrap();
    let crate::Edit::Batch(v) = &edit else { panic!() };
    assert_eq!(v.len(), 10, "both arms on five pages");
    let one = recolor::change(d, layer, Some(2), jobs[0].1, [200, 60, 50], recolor::RANGE).unwrap();
    assert!(matches!(&one, crate::Edit::Batch(v) if v.len() == 1), "this page only");
    // A shadow of the color stays a shadow, the line stays.
    let shade = recolor::color([52, 92, 125], [74, 132, 178], [200, 60, 50], recolor::RANGE);
    assert!(shade[0] > 120 && shade[0] < 160 && shade[1] < 60, "{shade:?}");
    assert_eq!(recolor::color([38, 34, 44], [74, 132, 178], [200, 60, 50], recolor::RANGE), [38, 34, 44]);
}

#[test]
fn a_fill_goes_to_the_same_place_on_other_pages() {
    use crate::paint::{BrushSpec, PaintOp, Point, paint_stroke};
    let mut d = Character::starter(Template::Object, 3, false);
    let layer = d.layers[0].id;
    // An outline on each page, nothing in it.
    for (i, f) in d.frames.iter_mut().enumerate() {
        let mut r = crate::paint::Raster::default();
        let pts: Vec<Point> = (0..=60).map(|k| k as f32 / 60.0 * std::f32::consts::TAU).map(|a| Point { x: 200.0 + i as f32 * 40.0 + a.cos() * 80.0, y: 200.0 + a.sin() * 100.0, pressure: 1.0 }).collect();
        paint_stroke(&mut r, BrushSpec { kind: crate::BrushKind::Ink, op: PaintOp::Paint, color: [0, 0, 0, 255], size: 8.0, opacity: 1.0 }, 640, 480, &pts);
        f.set_cel(layer, r);
    }
    let v = recolor::spread_fill(&d, 0, layer, [200, 200], [10, 200, 90], 640, 480);
    assert_eq!(v.len(), 2);
    for e in v {
        let crate::Edit::SetCel { raster, frame, .. } = e else { panic!() };
        let i = d.frame_index(frame).unwrap() as i32;
        assert_eq!(raster.pixel(200 + i * 40, 200), [10, 200, 90, 255]);
        assert_eq!(raster.pixel(10, 10)[3], 0, "it stays inside the line");
    }
}

#[test]
fn motions_and_talking_write_keys() {
    let s = person();
    let mut c = *s.drawing.character.clone().unwrap();
    for m in motion::Motion::ALL {
        let mut c = c.clone();
        let end = motion::apply(&mut c, m, 10, 2, 1.0, FrameRate::FPS_30).unwrap();
        assert!(end > 10 && c.length >= end, "{}", m.name());
        assert_eq!(c.problem(), None, "{}", m.name());
    }
    assert_eq!(motion::shapes("mama"), [4, 1, 4, 1]);
    let n = motion::talk(&mut c, &[(0.0, 0.4, "hello".into()), (1.0, 1.3, "bob".into())], 0, FrameRate::FPS_30);
    assert_eq!(n, 2);
    assert_eq!(c.value(None, Channel::Mouth, 20.0), 0.0, "closed between words");
    assert_eq!(c.value(None, Channel::Mouth, 30.0), 4.0, "b is closed lips");
    let loud: Vec<f32> = (0..60).map(|i| if i / 10 % 2 == 0 { -12.0 } else { -70.0 }).collect();
    assert!(motion::talk_loudness(&mut c, &loud, 100) >= 28);
    assert!(c.value(None, Channel::Mouth, 104.0) > 0.0);
    assert_eq!(c.value(None, Channel::Mouth, 115.0), 0.0);
    assert_eq!(c.problem(), None);
}

#[test]
fn arms_in_two_layers_join_at_the_elbow() {
    let s = sample::build(FrameRate::FPS_30, 1920, 1080, true);
    let c = s.drawing.character.as_deref().unwrap();
    for i in 0..5 {
        let at = rig::placed(c, &s.drawing, i, 1920, 1080);
        let get = |n: &str| at[c.bones.iter().position(|b| b.name == n).unwrap()].unwrap();
        for side in ["Left", "Right"] {
            let (u, f, h) = (get(&format!("{side} Upper Arm")), get(&format!("{side} Forearm")), get(&format!("{side} Hand")));
            assert!(u.from[1] < u.to[1] && f.from[1] < f.to[1] && h.from[1] < h.to[1], "page {i} {side}: {u:?} {f:?} {h:?}");
            assert_eq!((u.to, f.to), (f.from, h.from), "page {i} {side}: one point at each joint");
        }
    }
}

#[test]
fn pages_are_added_copied_and_mirrored() {
    let mut s = person();
    let d = &mut s.drawing;
    let n = d.frames.len();
    let at = Character::add_page(d, 20.0, 0.0).unwrap();
    assert_eq!((at, d.frames.len()), (1, n + 1));
    assert_eq!(Character::add_page(d, 21.0, 0.0), Some(1), "the same side twice is one page");
    let left = d.layers.iter().find(|l| l.name == "Left Hand").unwrap().id;
    let right = d.layers.iter().find(|l| l.name == "Right Hand").unwrap().id;
    assert!(Character::copy_page(d, 0, 1, true, 1920));
    let (a, b) = (d.frames[0].layer_bounds(left).unwrap(), d.frames[1].layer_bounds(right).unwrap());
    assert!((a[0] - (1920.0 - b[2])).abs() < 2.0, "{a:?} {b:?}");
    let lines = Character::guide_lines(d, 0);
    assert!(lines.windows(2).all(|w| w[0].1 <= w[1].1 + 60.0) && lines.len() == 6, "{lines:?}");
    assert_eq!(d.problem(), None);
}

#[test]
fn a_character_goes_into_an_animation_and_the_library() {
    let mut s = person();
    let c = s.drawing.character.as_mut().unwrap();
    (c.length, c.step) = (12, 3);
    motion::apply(c, motion::Motion::Nod, 0, 1, 1.0, FrameRate { num: 15, den: 1 }).unwrap();
    let mut p = crate::Project::new("P");
    let i = p.ensure_animation();
    (p.sequences[i].width, p.sequences[i].height) = (480, 270);
    p.sequences[i].rate = s.rate;
    p.sequences[i].drawing.frames[0].hold = 5;
    let (d, layer) = ops::bake(&s, &p.sequences[i], "Sam", 3, [1.0, 40.0, 0.0]).unwrap();
    assert_eq!((d.problem(), d.len()), (None, 3 + 12));
    assert_eq!(d.frames[0].hold, 3, "it starts where asked");
    assert!(d.frames[0].cel(layer).is_none() && d.frames[1].cel(layer).is_some());
    assert!(d.frames.len() <= 6, "poses held on threes: {}", d.frames.len());
    p.sequences[i].drawing = d;
    // Again: the same layer.
    let (d, again) = ops::bake(&s, &p.sequences[i], "Sam", 0, [1.0, 0.0, 0.0]).unwrap();
    assert_eq!((again, d.layers.len()), (layer, 2));

    let dir = halos_scratch::dir().join(format!("halos-characters-{}", std::process::id()));
    s.name = "Sam?".into();
    ops::keep(&dir, &s).unwrap();
    assert_eq!(ops::kept(&dir), ["Sam_"]);
    let back = ops::fetch(&dir, "Sam?").unwrap();
    assert_eq!(back.drawing, s.drawing);
    std::fs::remove_dir_all(&dir).unwrap();
}
