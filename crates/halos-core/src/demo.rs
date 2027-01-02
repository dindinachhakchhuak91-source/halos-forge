//! A small project built only from generated clips (titles and color mattes), used by
//! tests and as a fallback demo when no sample media is available.

use crate::model::*;
use crate::time::FrameRate;

pub fn demo_project() -> Project {
    let rate = FrameRate::FPS_30;
    let s = |secs: f64| rate.seconds_to_frames(secs);
    let mut p = Project::new("Demo Project");
    let seq = &mut p.sequences[0];

    let mut bg = Clip::new("Purple Matte", ClipSource::Color { rgba: [44, 26, 92, 255] }, 0, s(6.0));
    bg.trans_out = Some(Transition { kind: "cross_dissolve".into(), duration: s(1.0), params: vec![], pace: Default::default() });
    let mut bg2 = Clip::new("Teal Matte", ClipSource::Color { rgba: [16, 92, 96, 255] }, s(6.0), s(6.0));
    bg2.trans_in = Some(Transition { kind: "wipe".into(), duration: s(1.0), params: vec![], pace: Default::default() });
    seq.tracks[0].clips = vec![bg, bg2];

    let mut title = Clip::new("Title – Halos", ClipSource::Title { text: "Halos".into(), style: TitleStyle::default() }, s(0.5), s(5.0));
    title.transform.scale.toggle_animation(0);
    title.transform.scale.set_at(s(5.0), 120.0);
    let lower = Clip::new(
        "Lower third",
        ClipSource::Title {
            text: "All-in-one editor".into(),
            style: TitleStyle { size: 48.0, background: true, align: TextAlign::Left, anim_in: TitleAnim::SlideLeft, ..TitleStyle::default() },
        },
        s(6.5),
        s(5.0),
    );
    let mut lower = lower;
    lower.transform.pos_x.value = -520.0;
    lower.transform.pos_y.value = 360.0;
    seq.tracks[1].clips = vec![title, lower];
    p
}

#[cfg(test)]
mod tests {
    #[test]
    fn demo_round_trips_through_ron() {
        let p = super::demo_project();
        let text = p.to_ron().unwrap();
        assert_eq!(crate::model::Project::from_ron(&text).unwrap(), p);
    }
}
