//! Ready-made movements, expressions and talking, written as ordinary keys.

use super::{Channel, Character, Template};
use crate::{Frame, FrameRate, Id};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Idle,
    Walk,
    Run,
    Wave,
    Nod,
    ShakeHead,
    Jump,
    Talk,
    Blink,
    TurnAround,
}

impl Motion {
    pub const ALL: [Motion; 10] = [Motion::Idle, Motion::Walk, Motion::Run, Motion::Wave, Motion::Nod, Motion::ShakeHead, Motion::Jump, Motion::Talk, Motion::Blink, Motion::TurnAround];
    pub fn name(self) -> &'static str {
        ["idle", "walk", "run", "wave", "nod", "shake_head", "jump", "talk", "blink", "turn_around"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Idle", "Walk", "Run", "Wave", "Nod", "Shake Head", "Jump", "Talk", "Blink", "Turn Around"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Motion> {
        Self::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(s.trim()))
    }
    /// How long it takes once, seconds.
    pub fn seconds(self) -> f64 {
        [2.4, 1.0, 0.64, 1.6, 0.8, 1.0, 1.1, 1.6, 0.25, 3.0][self as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Neutral,
    Happy,
    Sad,
    Angry,
    Surprised,
    Sleepy,
}

impl Mood {
    pub const ALL: [Mood; 6] = [Mood::Neutral, Mood::Happy, Mood::Sad, Mood::Angry, Mood::Surprised, Mood::Sleepy];
    pub fn name(self) -> &'static str {
        ["neutral", "happy", "sad", "angry", "surprised", "sleepy"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Neutral", "Happy", "Sad", "Angry", "Surprised", "Sleepy"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Mood> {
        Self::ALL.into_iter().find(|m| m.name().eq_ignore_ascii_case(s.trim()))
    }
    pub fn values(self) -> [(Channel, f32); 5] {
        let v = match self {
            Mood::Neutral => [0.0, 0.0, 0.0, 0.0, 0.0],
            Mood::Happy => [80.0, 30.0, 8.0, 0.0, 25.0],
            Mood::Sad => [-70.0, 20.0, 18.0, 0.0, 0.0],
            Mood::Angry => [-45.0, -80.0, 22.0, 0.0, 0.0],
            Mood::Surprised => [0.0, 100.0, 0.0, 3.0, 30.0],
            Mood::Sleepy => [0.0, -20.0, 62.0, 0.0, 0.0],
        };
        [(Channel::Smile, v[0]), (Channel::Brows, v[1]), (Channel::Blink, v[2]), (Channel::Mouth, v[3]), (Channel::Open, v[4])]
    }
}

/// Writes keys of a movement `times` times from `at`. Returns where it ends.
pub fn apply(c: &mut Character, m: Motion, at: Frame, times: u32, strength: f32, rate: FrameRate) -> Result<Frame, String> {
    let long = (m.seconds() * rate.as_f64()).round().max(4.0);
    let k = strength.clamp(0.0, 3.0);
    let times = times.clamp(1, 200);
    let end = at + (long * times as f64).round() as Frame;
    if end > super::MAX_LENGTH {
        return Err("the animation gets longer than 36000 frames".into());
    }
    let find = |names: &[&str]| names.iter().find_map(|n| c.bone_named(n)).map(|b| b.id);
    let first = c.bones[0].id;
    let (head, chest) = (find(&["Head"]), find(&["Chest", "Body"]));
    let mut keys: Vec<(Option<Id>, Channel, f64, f32)> = Vec::new();
    // Values at even steps through the movement. A bone that isn't there has none.
    let mut put = |b: Option<Option<Id>>, ch: Channel, v: &[f32]| {
        if let Some(b) = b {
            let n = (v.len() - 1).max(1) as f64;
            keys.extend(v.iter().enumerate().map(|(i, v)| (b, ch, i as f64 / n, *v)));
        }
    };
    let one = |b: Option<Id>| b.map(Some);
    match m {
        Motion::Idle => {
            put(one(chest), Channel::Stretch, &[0.0, 1.6 * k, 0.0]);
            put(one(head), Channel::Tilt, &[0.0, -1.6 * k, 0.0]);
            for (n, s) in [("Left Upper Arm", 1.0), ("Right Upper Arm", -1.0)] {
                put(one(find(&[n])), Channel::Swing, &[0.0, 1.8 * s * k, 0.0]);
            }
            put(one(find(&["Tail"])), Channel::Swing, &[0.0, 12.0 * k, 0.0, -12.0 * k, 0.0]);
        }
        Motion::Walk | Motion::Run => {
            let run = m == Motion::Run;
            let j = if run { 1.5 } else { 1.0 } * k;
            // Heel down, passing, heel down with the other foot, passing.
            let thigh = [26.0, 4.0, -22.0, 12.0].map(|v| v * j);
            let shin = if run { [-12.0, -14.0, -40.0, -62.0] } else { [-3.0, -8.0, -16.0, -46.0] }.map(|v| v * j.min(1.6));
            let foot = [12.0, 0.0, -22.0, 6.0].map(|v| v * j.min(1.3));
            let arm = [-24.0, -2.0, 24.0, 2.0].map(|v| v * j);
            let elbow = if run { [62.0, 60.0, 78.0, 64.0] } else { [10.0, 14.0, 26.0, 16.0] }.map(|v| v * k);
            let ring = |v: [f32; 4], half: usize| -> [f32; 5] { std::array::from_fn(|i| v[(i + half) % 4]) };
            for (side, h) in [("Left", 0), ("Right", 2)] {
                let n = |s: &str| format!("{side} {s}");
                put(one(find(&[&n("Thigh")])), Channel::Tilt, &ring(thigh, h));
                put(one(find(&[&n("Shin")])), Channel::Tilt, &ring(shin, h));
                put(one(find(&[&n("Foot")])), Channel::Tilt, &ring(foot, h));
                put(one(find(&[&n("Upper Arm")])), Channel::Tilt, &ring(arm, h));
                put(one(find(&[&n("Forearm")])), Channel::Tilt, &ring(elbow, h));
                // Four legs: opposite corners together.
                put(one(find(&[&n("Front Leg")])), Channel::Swing, &ring(thigh, h));
                put(one(find(&[&n("Back Leg")])), Channel::Swing, &ring(thigh, 2 - h));
                put(one(find(&[&n("Front Foot")])), Channel::Swing, &ring(shin, h));
                put(one(find(&[&n("Back Foot")])), Channel::Swing, &ring(shin, 2 - h));
            }
            put(one(find(&["Chest"])), Channel::Turn, &[7.0 * k, 0.0, -7.0 * k, 0.0, 7.0 * k]);
            if run {
                put(one(find(&["Chest"])), Channel::Tilt, &[12.0 * k; 5]);
            }
            let up = if run { [6.0, -14.0] } else { [5.0, -5.0] };
            put(Some(None), Channel::MoveY, &[up[0] * k, up[1] * k, up[0] * k, up[1] * k, up[0] * k]);
        }
        Motion::Wave => {
            let side = if find(&["Right Upper Arm"]).is_some() { ("Right", -1.0) } else { ("Left", 1.0) };
            let n = |s: &str| format!("{} {s}", side.0);
            put(one(find(&[&n("Upper Arm")])), Channel::Swing, &[0.0, 0.0, 95.0, 98.0, 95.0, 98.0, 95.0, 0.0, 0.0].map(|v| v * side.1 * k.min(1.4)));
            put(one(find(&[&n("Forearm")])), Channel::Swing, &[0.0, 0.0, 40.0, 95.0, 40.0, 95.0, 45.0, 0.0, 0.0].map(|v| v * side.1));
            put(one(find(&[&n("Hand")])), Channel::Swing, &[0.0, 0.0, -12.0, 14.0, -12.0, 14.0, 0.0, 0.0, 0.0].map(|v| v * side.1 * k));
            put(one(head), Channel::Swing, &[0.0, 4.0 * k, 4.0 * k, 0.0]);
        }
        Motion::Nod => put(one(head), Channel::Tilt, &[0.0, 16.0 * k, -4.0 * k, 12.0 * k, 0.0]),
        Motion::ShakeHead => put(one(head), Channel::Turn, &[0.0, 24.0 * k, -24.0 * k, 18.0 * k, 0.0]),
        Motion::Jump => {
            put(Some(None), Channel::MoveY, &[0.0, 46.0 * k, -150.0 * k, -190.0 * k, -110.0 * k, 34.0 * k, 0.0]);
            for (side, s) in [("Left", 1.0), ("Right", -1.0)] {
                put(one(find(&[&format!("{side} Thigh")])), Channel::Tilt, &[0.0, 48.0 * k, 0.0, 12.0 * k, 4.0 * k, 40.0 * k, 0.0]);
                put(one(find(&[&format!("{side} Shin")])), Channel::Tilt, &[0.0, -88.0 * k, 0.0, -24.0 * k, -8.0 * k, -74.0 * k, 0.0]);
                put(one(find(&[&format!("{side} Foot")])), Channel::Tilt, &[0.0, 40.0 * k, -36.0 * k, -30.0 * k, -10.0 * k, 34.0 * k, 0.0]);
                put(one(find(&[&format!("{side} Upper Arm")])), Channel::Swing, &[0.0, 12.0 * s * k, 100.0 * s * k, 120.0 * s * k, 70.0 * s * k, 14.0 * s * k, 0.0]);
            }
        }
        Motion::Talk => {
            put(one(head), Channel::Tilt, &[0.0, 4.0 * k, -2.0 * k, 3.0 * k, 0.0]);
            put(one(head), Channel::Swing, &[0.0, 2.0 * k, -2.0 * k, 0.0]);
            put(Some(None), Channel::Mouth, &[1.0, 2.0, 4.0, 3.0, 2.0, 5.0, 1.0, 4.0, 2.0, 3.0, 1.0, 0.0]);
        }
        Motion::Blink => put(Some(None), Channel::Blink, &[0.0, 100.0, 100.0, 0.0]),
        Motion::TurnAround => put(Some(Some(first)), Channel::Turn, &[0.0, 90.0, 180.0, 270.0, 360.0]),
    }
    if keys.is_empty() {
        return Err(format!("this character has none of the bones for {}", m.label()));
    }
    // It adds to how the character stands there.
    let mut stand: Vec<((Option<Id>, Channel), f32)> = Vec::new();
    for (b, ch, ..) in &keys {
        if !stand.iter().any(|s| s.0 == (*b, *ch)) {
            let v = if ch.holds() || *ch == Channel::Blink { 0.0 } else { c.value(*b, *ch, at as f32) };
            stand.push(((*b, *ch), v));
        }
    }
    for t in &mut c.tracks {
        if stand.iter().any(|s| s.0 == (t.bone, t.channel)) && t.value.is_animated() {
            let left = t.value.at(at as f32);
            t.value.keys.retain(|k| k.at < at || k.at > end);
            if t.value.keys.is_empty() {
                t.value.value = left;
            }
        }
    }
    for i in 0..times {
        for (b, ch, u, v) in &keys {
            let from = stand.iter().find(|s| s.0 == (*b, *ch)).map_or(0.0, |s| s.1);
            // A turn goes on from where the last one ended.
            let more = if m == Motion::TurnAround { 360.0 * i as f32 } else { 0.0 };
            let f = at + ((i as f64 + u) * long).round() as Frame;
            c.set(*b, *ch, f, from + v + more, true);
        }
    }
    if m == Motion::TurnAround {
        // Even speed, or it would stop at every key.
        for t in c.tracks.iter_mut().filter(|t| t.channel == Channel::Turn && t.bone == Some(first)) {
            t.value.keys.iter_mut().filter(|k| k.at >= at && k.at <= end).for_each(|k| k.ease = crate::Ease::Linear);
        }
    }
    c.length = c.length.max(end);
    Ok(end)
}

/// Puts on an expression at `at`.
pub fn mood(c: &mut Character, m: Mood, at: Frame, key: bool) {
    for (ch, v) in m.values() {
        if v != ch.rest() || c.track(None, ch).is_some() {
            c.set(None, ch, at, v, key);
        }
    }
}

/// The mouth shapes of a word: 1 open, 2 wide, 3 round, 4 closed, 5 teeth.
pub fn shapes(word: &str) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    let w: Vec<char> = word.to_lowercase().chars().filter(|c| c.is_alphabetic()).collect();
    for (i, c) in w.iter().enumerate() {
        let s = match c {
            'm' | 'b' | 'p' => 4,
            'o' | 'u' | 'w' | 'q' => 3,
            'e' if i + 1 == w.len() && w.len() > 3 => continue,
            'e' | 'i' | 'y' => 2,
            'f' | 'v' | 's' | 'z' | 't' | 'd' | 'c' | 'j' => 5,
            'a' => 1,
            // Letters of other scripts: open and wide in turn.
            c if !c.is_ascii() => 1 + (i % 2) as u8,
            _ => continue,
        };
        if v.last() != Some(&s) {
            v.push(s);
        }
    }
    if v.is_empty() { vec![1] } else { v }
}

/// Moves the mouth to words: (start, end) in seconds from `at`, and the word. Returns how
/// many it spoke.
pub fn talk(c: &mut Character, words: &[(f64, f64, String)], at: Frame, rate: FrameRate) -> usize {
    let fps = rate.as_f64();
    clear_mouth(c, at, words.last().map_or(at, |w| at + (w.1 * fps).ceil() as Frame + 1));
    let mut n = 0;
    for (i, (a, b, w)) in words.iter().enumerate() {
        if w.trim().is_empty() || b <= a {
            continue;
        }
        let (fa, fb) = ((a * fps).round(), (b * fps).round().max((a * fps).round() + 1.0));
        let mut s = shapes(w);
        // Nobody reads a shape shorter than 2 frames.
        let room = ((fb - fa) / 2.0).ceil().max(1.0) as usize;
        if s.len() > room {
            let all = s.clone();
            s = (0..room).map(|k| all[k * all.len() / room]).collect();
        }
        for (k, x) in s.iter().enumerate() {
            c.set(None, Channel::Mouth, at + (fa + (fb - fa) * k as f64 / s.len() as f64).round() as Frame, *x as f32, true);
        }
        // Closed again, unless the next word follows at once.
        if words.get(i + 1).is_none_or(|n| (n.0 - b) * fps > 2.0) {
            c.set(None, Channel::Mouth, at + fb as Frame, 0.0, true);
        }
        c.length = c.length.max((at + fb as Frame).min(super::MAX_LENGTH));
        n += 1;
    }
    n
}

/// Opens the mouth as loud as it is: one loudness (dB, RMS) per frame from `at`. Returns
/// how many frames it speaks.
pub fn talk_loudness(c: &mut Character, db: &[f32], at: Frame) -> usize {
    clear_mouth(c, at, at + db.len() as Frame);
    let peak = db.iter().copied().fold(-120.0f32, f32::max);
    if peak < -60.0 {
        return 0;
    }
    let (mut last, mut said) = (0u8, 0);
    let mut turn = 0usize;
    for (i, pair) in db.chunks(2).enumerate() {
        let v = pair.iter().sum::<f32>() / pair.len() as f32 - peak;
        let s = if v > -9.0 {
            turn += (last != 1) as usize;
            if turn % 3 == 2 { 3 } else { 1 }
        } else if v > -18.0 {
            2
        } else if v > -26.0 {
            5
        } else {
            0
        };
        said += if s > 0 { pair.len() } else { 0 };
        if s != last {
            c.set(None, Channel::Mouth, at + i as Frame * 2, s as f32, true);
            last = s;
        }
    }
    if last != 0 {
        c.set(None, Channel::Mouth, at + db.len() as Frame, 0.0, true);
    }
    said
}

fn clear_mouth(c: &mut Character, from: Frame, to: Frame) {
    for t in c.tracks.iter_mut().filter(|t| t.bone.is_none() && t.channel == Channel::Mouth) {
        t.value.keys.retain(|k| k.at < from || k.at > to);
    }
    if from > 0 {
        let v = c.value(None, Channel::Mouth, (from - 1) as f32);
        c.set(None, Channel::Mouth, from, v, true);
    }
}

/// The movements that make sense for a kind of character.
pub fn for_kind(k: Template) -> Vec<Motion> {
    Motion::ALL
        .into_iter()
        .filter(|m| match k {
            Template::Person => true,
            Template::Face => matches!(m, Motion::Nod | Motion::ShakeHead | Motion::Talk | Motion::Blink | Motion::Idle),
            Template::Animal => !matches!(m, Motion::Wave | Motion::Jump),
            _ => matches!(m, Motion::TurnAround),
        })
        .collect()
}

/// Gives each word of a text its time: over `secs`, or as fast as people talk.
pub fn spread(text: &str, secs: Option<f64>) -> Vec<(f64, f64, String)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    // Long words take longer, and a stop is a pause.
    let long = |w: &str| 0.12 + 0.055 * w.chars().filter(|c| c.is_alphanumeric()).count() as f64;
    let rest = |w: &str| if w.ends_with(['.', '!', '?']) { 0.35 } else if w.ends_with([',', ';', ':']) { 0.18 } else { 0.03 };
    let all: f64 = words.iter().map(|w| long(w) + rest(w)).sum();
    let k = secs.filter(|s| *s > 0.0 && all > 0.0).map_or(1.0, |s| s / all);
    let mut t = 0.0;
    words
        .into_iter()
        .map(|w| {
            let a = t;
            t += (long(w) + rest(w)) * k;
            (a, a + long(w) * k, w.to_string())
        })
        .collect()
}
