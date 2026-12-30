//! The effects, voice controls and lists of the sound editor ([`crate::sound`]): what
//! there is to set, its range and where it starts. `halos-audio` makes them heard; the
//! Audio Edit page and the AI tools show them.

use serde::{Deserialize, Serialize};

/// The easy voice controls: less noise, better quality, another sound. Everything is a
/// percentage but the pitch and body (semitones).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    /// Hear it with the changes (or as it was recorded).
    pub after: bool,
    pub noise: f32,
    /// Which noises, as in [`NOISES`].
    pub remove: [bool; NOISES.len()],
    /// Its place in [`QUALITIES`].
    pub quality: usize,
    pub clarity: f32,
    pub warmth: f32,
    pub close: f32,
    pub even: f32,
    /// Its place in [`STYLES`].
    pub style: usize,
    pub amount: f32,
    pub pitch: f32,
    pub body: f32,
}

impl Default for Voice {
    fn default() -> Self {
        let mut v = Voice { after: true, noise: 0.0, remove: [false; NOISES.len()], quality: 0, clarity: 0.0, warmth: 0.0, close: 0.0, even: 0.0, style: 0, amount: 100.0, pitch: 0.0, body: 0.0 };
        for on in &mut v.remove[..3] {
            *on = true;
        }
        v
    }
}

impl Voice {
    pub fn set_quality(&mut self, q: usize) {
        self.quality = q;
        [self.clarity, self.warmth, self.close, self.even] = QUALITIES[q].2;
    }

    pub fn set_style(&mut self, s: usize) {
        self.style = s;
        (self.pitch, self.body) = STYLES[s].2;
    }

    /// The one-button fix: clean, clear and even, and still the same person.
    pub fn fix(&mut self) {
        *self = Voice { style: self.style, amount: self.amount, pitch: self.pitch, body: self.body, noise: 70.0, ..Voice::default() };
        self.set_quality(2);
    }

    pub fn changed(&self) -> bool {
        self.noise > 0.0 || self.style > 0 || [self.clarity, self.warmth, self.close, self.even, self.pitch, self.body].iter().any(|v| *v != 0.0)
    }
}

/// How much noise goes, by name.
pub const LEVELS: [(&str, f32); 4] = [("Off", 0.0), ("Light", 35.0), ("Strong", 70.0), ("Voice Only", 100.0)];

/// What can be taken out of a voice recording.
pub const NOISES: [(&str, &str); 12] = [
    ("Hiss", "Steady noise of the microphone or the air"),
    ("Hum", "Low buzz from the power"),
    ("Echo", "The sound of the room"),
    ("Wind", "Rumble from wind or breath on the microphone"),
    ("Fan", "Fans, fridges, air conditioning"),
    ("Traffic", "Cars and streets"),
    ("Typing", "Keyboards and mice"),
    ("Crowd", "Other people talking"),
    ("Clicks", "Clicks and mouth noises"),
    ("Pops", "Bursts of air on P and B"),
    ("Harsh S", "Sharp S sounds"),
    ("Breaths", "Breathing between words"),
];

/// How good a voice should sound: name, what it is, and its clarity, warmth, closeness and
/// evenness.
pub const QUALITIES: [(&str, &str, [f32; 4]); 4] = [
    ("As Is", "As it was recorded", [0.0, 0.0, 0.0, 0.0]),
    ("Clear", "Easy to understand", [55.0, 15.0, 25.0, 40.0]),
    ("Studio", "Like a good microphone in a quiet room", [60.0, 40.0, 60.0, 60.0]),
    ("Radio", "Deep, close and always at one level", [50.0, 70.0, 85.0, 85.0]),
];

/// What a voice can sound like: name, what it is, and its (pitch, body).
pub const STYLES: [(&str, &str, (f32, f32)); 16] = [
    ("Me", "Your own voice", (0.0, 0.0)),
    ("Deeper", "Lower and fuller", (-3.0, -2.0)),
    ("Higher", "Higher and lighter", (3.0, 2.0)),
    ("Soft", "Gentle and calm", (0.0, 0.5)),
    ("Narrator", "Slow, warm and close", (-1.0, -1.0)),
    ("Host", "A radio presenter", (-1.0, -0.5)),
    ("Trailer", "The voice of film trailers", (-6.0, -4.0)),
    ("Announcer", "Loud, through speakers", (0.0, 1.0)),
    ("Phone", "Heard on a call", (0.0, 0.0)),
    ("Old Radio", "Thin and crackling", (0.0, 1.0)),
    ("Hall", "In a big room", (0.0, 0.0)),
    ("Underwater", "Dull and far away", (-1.0, -2.0)),
    ("Robot", "A machine", (0.0, 0.0)),
    ("Giant", "Huge and slow", (-10.0, -7.0)),
    ("Tiny", "Small and fast", (9.0, 7.0)),
    ("Ghost", "Whispering, with a long echo", (-2.0, 3.0)),
];

/// The quick fixes: name, what it does.
pub const FIXES: [(&str, &str); 4] = [
    ("Clean Up", "Takes away hiss, hum and room noise"),
    ("Enhance Voice", "Makes speech clear and close"),
    ("Even Out", "Keeps quiet and loud parts at one level"),
    ("Duck", "Goes quiet while someone talks"),
];

/// One control: name, lowest, highest, where it starts, unit.
pub type Control = (&'static str, f32, f32, f32, &'static str);

pub struct EffectInfo {
    pub group: &'static str,
    pub name: &'static str,
    pub controls: &'static [Control],
}

const fn fx(group: &'static str, name: &'static str, controls: &'static [Control]) -> EffectInfo {
    EffectInfo { group, name, controls }
}

/// The equalizer's bands: where each starts, in Hz.
pub const BANDS: [f32; 5] = [80.0, 250.0, 1000.0, 3500.0, 10000.0];
pub const EQ: usize = 0;
pub const COMPRESSOR: usize = 1;
pub const LIMITER: usize = 2;
pub const REVERB: usize = 13;
pub const ECHO: usize = 14;
/// An effect made by others (`SoundEffect::plugin` says which).
pub const PLUGIN: usize = 45;

pub const EFFECTS: [EffectInfo; 46] = [
    fx("Tone and level", "Equalizer", &[("Low", 20.0, 20000.0, 80.0, " Hz"), ("", -18.0, 18.0, 0.0, " dB"), ("Low Mid", 20.0, 20000.0, 250.0, " Hz"), ("", -18.0, 18.0, 0.0, " dB"), ("Mid", 20.0, 20000.0, 1000.0, " Hz"), ("", -18.0, 18.0, 0.0, " dB"), ("High Mid", 20.0, 20000.0, 3500.0, " Hz"), ("", -18.0, 18.0, 0.0, " dB"), ("High", 20.0, 20000.0, 10000.0, " Hz"), ("", -18.0, 18.0, 0.0, " dB")]),
    fx("Tone and level", "Compressor", &[("Threshold", -60.0, 0.0, -20.0, " dB"), ("Ratio", 1.0, 20.0, 3.0, ":1"), ("Attack", 0.1, 200.0, 10.0, " ms"), ("Release", 10.0, 2000.0, 150.0, " ms"), ("Knee", 0.0, 24.0, 6.0, " dB"), ("Gain", 0.0, 24.0, 3.0, " dB")]),
    fx("Tone and level", "Limiter", &[("Ceiling", -12.0, 0.0, -1.0, " dB"), ("Gain", 0.0, 24.0, 3.0, " dB"), ("Release", 1.0, 1000.0, 80.0, " ms")]),
    fx("Tone and level", "Gate", &[("Threshold", -80.0, 0.0, -45.0, " dB"), ("Hold", 0.0, 500.0, 60.0, " ms"), ("Release", 5.0, 1000.0, 120.0, " ms")]),
    fx("Tone and level", "Multiband", &[("Low", -24.0, 24.0, 0.0, " dB"), ("Mid", -24.0, 24.0, 0.0, " dB"), ("High", -24.0, 24.0, 0.0, " dB"), ("Amount", 0.0, 100.0, 50.0, "%")]),
    fx("Tone and level", "Filter", &[("Low Cut", 20.0, 2000.0, 80.0, " Hz"), ("High Cut", 1000.0, 20000.0, 16000.0, " Hz"), ("Edge", 0.0, 100.0, 20.0, "%")]),
    fx("Tone and level", "Warmth", &[("Drive", 0.0, 100.0, 25.0, "%"), ("Tone", -100.0, 100.0, 0.0, ""), ("Mix", 0.0, 100.0, 100.0, "%")]),
    fx("Tone and level", "Graphic Equalizer", &[("60 Hz", -12.0, 12.0, 0.0, " dB"), ("150 Hz", -12.0, 12.0, 0.0, " dB"), ("400 Hz", -12.0, 12.0, 0.0, " dB"), ("1 kHz", -12.0, 12.0, 0.0, " dB"), ("2.4 kHz", -12.0, 12.0, 0.0, " dB"), ("6 kHz", -12.0, 12.0, 0.0, " dB"), ("15 kHz", -12.0, 12.0, 0.0, " dB")]),
    fx("Tone and level", "Moving Equalizer", &[("Where", 20.0, 20000.0, 3000.0, " Hz"), ("Threshold", -60.0, 0.0, -24.0, " dB"), ("Most", -18.0, 18.0, -6.0, " dB")]),
    fx("Tone and level", "Expander", &[("Threshold", -80.0, 0.0, -40.0, " dB"), ("Ratio", 1.0, 10.0, 2.0, ":1"), ("Release", 5.0, 1000.0, 150.0, " ms")]),
    fx("Tone and level", "Punch", &[("Attack", -100.0, 100.0, 20.0, "%"), ("Sustain", -100.0, 100.0, 0.0, "%")]),
    fx("Tone and level", "Air", &[("Amount", 0.0, 100.0, 30.0, "%"), ("Above", 2000.0, 16000.0, 8000.0, " Hz")]),
    fx("Tone and level", "Match Tone", &[("Amount", 0.0, 100.0, 70.0, "%"), ("Smooth", 0.0, 100.0, 40.0, "%")]),
    fx("Space", "Reverb", &[("Size", 0.0, 100.0, 45.0, "%"), ("Length", 0.1, 12.0, 1.8, " s"), ("Delay", 0.0, 200.0, 20.0, " ms"), ("Damping", 0.0, 100.0, 40.0, "%"), ("Width", 0.0, 100.0, 100.0, "%"), ("Mix", 0.0, 100.0, 20.0, "%")]),
    fx("Space", "Echo", &[("Time", 1.0, 2000.0, 350.0, " ms"), ("Repeat", 0.0, 95.0, 35.0, "%"), ("Tone", -100.0, 100.0, 0.0, ""), ("Mix", 0.0, 100.0, 25.0, "%")]),
    fx("Space", "Stereo Width", &[("Width", 0.0, 200.0, 100.0, "%"), ("Bass Mono", 0.0, 300.0, 120.0, " Hz")]),
    fx("Space", "3D Position", &[("Angle", -180.0, 180.0, 0.0, "°"), ("Height", -90.0, 90.0, 0.0, "°"), ("Distance", 0.0, 100.0, 20.0, "%")]),
    fx("Space", "Real Room", &[("Length", 10.0, 100.0, 100.0, "%"), ("Delay", 0.0, 200.0, 0.0, " ms"), ("Mix", 0.0, 100.0, 25.0, "%")]),
    fx("Space", "Match Room", &[("Amount", 0.0, 100.0, 60.0, "%"), ("Noise", 0.0, 100.0, 30.0, "%")]),
    fx("Movement", "Chorus", &[("Rate", 0.1, 10.0, 1.2, " Hz"), ("Depth", 0.0, 100.0, 40.0, "%"), ("Mix", 0.0, 100.0, 50.0, "%")]),
    fx("Movement", "Flanger", &[("Rate", 0.1, 10.0, 0.4, " Hz"), ("Depth", 0.0, 100.0, 60.0, "%"), ("Feedback", 0.0, 95.0, 30.0, "%")]),
    fx("Movement", "Phaser", &[("Rate", 0.1, 10.0, 0.6, " Hz"), ("Depth", 0.0, 100.0, 50.0, "%"), ("Mix", 0.0, 100.0, 50.0, "%")]),
    fx("Movement", "Tremolo", &[("Rate", 0.1, 20.0, 5.0, " Hz"), ("Depth", 0.0, 100.0, 50.0, "%")]),
    fx("Movement", "Auto Pan", &[("Rate", 0.1, 10.0, 0.5, " Hz"), ("Width", 0.0, 100.0, 60.0, "%")]),
    fx("Movement", "Vibrato", &[("Rate", 0.1, 12.0, 5.0, " Hz"), ("Depth", 0.0, 100.0, 25.0, "%")]),
    fx("Movement", "Ring", &[("Tone", 20.0, 5000.0, 440.0, " Hz"), ("Mix", 0.0, 100.0, 50.0, "%")]),
    fx("Voice", "Voice Changer", &[("Pitch", -24.0, 24.0, 0.0, " st"), ("Body", -12.0, 12.0, 0.0, " st"), ("Robot", 0.0, 100.0, 0.0, "%")]),
    fx("Voice", "Doubler", &[("Voices", 1.0, 8.0, 2.0, ""), ("Spread", 0.0, 100.0, 60.0, "%"), ("Mix", 0.0, 100.0, 40.0, "%")]),
    fx("Voice", "Harmony", &[("First", -12.0, 12.0, 4.0, " st"), ("Second", -12.0, 12.0, 7.0, " st"), ("Mix", 0.0, 100.0, 40.0, "%")]),
    fx("Voice", "Vocoder", &[("Bands", 4.0, 40.0, 16.0, ""), ("Tone", 40.0, 1000.0, 110.0, " Hz"), ("Mix", 0.0, 100.0, 100.0, "%")]),
    fx("Voice", "Pitch Correct", &[("Amount", 0.0, 100.0, 60.0, "%"), ("Speed", 0.0, 200.0, 40.0, " ms")]),
    fx("Voice", "Phone and Radio", &[("Amount", 0.0, 100.0, 70.0, "%"), ("Noise", 0.0, 100.0, 15.0, "%")]),
    fx("Voice", "Lo-fi", &[("Bits", 2.0, 16.0, 10.0, ""), ("Rate", 1000.0, 48000.0, 16000.0, " Hz"), ("Mix", 0.0, 100.0, 60.0, "%")]),
    fx("Repair", "Reduce Noise", &[("Amount", 0.0, 40.0, 12.0, " dB"), ("Sensitivity", 0.0, 100.0, 50.0, "%")]),
    fx("Repair", "Remove Hum", &[("Hum", 40.0, 70.0, 50.0, " Hz"), ("Amount", 0.0, 60.0, 30.0, " dB")]),
    fx("Repair", "Remove Echo", &[("Amount", 0.0, 100.0, 50.0, "%"), ("Tail", 0.0, 100.0, 40.0, "%")]),
    fx("Repair", "Soften S", &[("Amount", 0.0, 24.0, 6.0, " dB"), ("Where", 2000.0, 12000.0, 6500.0, " Hz")]),
    fx("Repair", "Remove Clicks", &[("Sensitivity", 0.0, 100.0, 40.0, "%"), ("Longest", 0.1, 20.0, 3.0, " ms")]),
    fx("Repair", "Remove Wind", &[("Amount", 0.0, 100.0, 50.0, "%")]),
    fx("Repair", "Fix Distortion", &[("Threshold", -12.0, 0.0, -1.0, " dB"), ("Amount", 0.0, 100.0, 80.0, "%")]),
    fx("Repair", "Remove Breaths", &[("Sensitivity", 0.0, 100.0, 50.0, "%"), ("Amount", 0.0, 40.0, 18.0, " dB")]),
    fx("Repair", "Remove Pops", &[("Sensitivity", 0.0, 100.0, 50.0, "%"), ("Below", 60.0, 400.0, 180.0, " Hz")]),
    fx("Repair", "Remove Bleed", &[("Amount", 0.0, 100.0, 50.0, "%")]),
    fx("Repair", "Remove Crackle", &[("Amount", 0.0, 100.0, 40.0, "%"), ("Quality", 1.0, 10.0, 5.0, "")]),
    fx("Repair", "Fill Gaps", &[("Longest", 1.0, 500.0, 60.0, " ms")]),
    fx("Plug-ins", "Plug-in", &[]),
];

/// The effect called `name` (case, spaces and dashes don't matter).
pub fn effect_named(name: &str) -> Option<usize> {
    let key = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    EFFECTS.iter().position(|e| key(e.name) == key(name))
}

/// Ready-made settings: effect, name, its values.
pub const PRESETS: &[(&str, &str, &[f32])] = &[
    ("Equalizer", "Clear Voice", &[80.0, -8.0, 250.0, -3.0, 1000.0, 0.0, 3500.0, 4.0, 10000.0, 2.5]),
    ("Equalizer", "Warm Voice", &[110.0, 2.5, 220.0, 2.0, 1000.0, -1.0, 3500.0, 1.5, 9000.0, -1.5]),
    ("Equalizer", "Less Boom", &[90.0, -10.0, 200.0, -4.5, 800.0, 0.0, 3000.0, 1.0, 10000.0, 0.0]),
    ("Equalizer", "More Air", &[80.0, -2.0, 300.0, -1.0, 1000.0, 0.0, 5000.0, 1.5, 11000.0, 6.0]),
    ("Equalizer", "Telephone", &[350.0, -18.0, 500.0, -4.0, 1600.0, 6.0, 2800.0, 3.0, 4200.0, -18.0]),
    ("Compressor", "Soft Voice", &[-24.0, 2.0, 15.0, 200.0, 10.0, 3.0]),
    ("Compressor", "Podcast", &[-22.0, 3.5, 8.0, 160.0, 6.0, 6.0]),
    ("Compressor", "Tight Drums", &[-18.0, 5.0, 12.0, 80.0, 3.0, 4.0]),
    ("Compressor", "Glue the Mix", &[-14.0, 2.0, 30.0, 300.0, 8.0, 1.5]),
    ("Reverb", "Small Room", &[18.0, 0.5, 4.0, 45.0, 80.0, 18.0]),
    ("Reverb", "Studio", &[30.0, 0.9, 12.0, 40.0, 100.0, 15.0]),
    ("Reverb", "Hall", &[75.0, 2.6, 28.0, 35.0, 100.0, 26.0]),
    ("Reverb", "Church", &[100.0, 5.5, 45.0, 45.0, 100.0, 34.0]),
    ("Reverb", "Plate", &[40.0, 1.7, 2.0, 12.0, 100.0, 24.0]),
];

/// What [`PRESETS`] has for an effect; the others get Soft, Medium and Strong, which turn
/// their first amount down or up.
pub fn presets(kind: usize) -> Vec<(&'static str, Vec<f32>)> {
    let info = &EFFECTS[kind];
    let own: Vec<_> = PRESETS.iter().filter(|p| p.0 == info.name).map(|p| (p.1, p.2.to_vec())).collect();
    if !own.is_empty() || info.controls.is_empty() {
        return own;
    }
    // The control that says how much: named so, else the first in percent or decibels.
    let how = info.controls.iter().position(|c| matches!(c.0, "Amount" | "Mix" | "Depth" | "Drive")).or_else(|| info.controls.iter().position(|c| c.4 == "%" || c.4 == " dB")).unwrap_or(0);
    let start: Vec<f32> = info.controls.iter().map(|c| c.3).collect();
    let (_, lo, hi, mid, _) = info.controls[how];
    let at = |k: f32| {
        let mut v = start.clone();
        v[how] = if k < 0.0 { mid + (if lo < 0.0 && hi > 0.0 { 0.0 } else { lo } - mid) * -k } else { mid + (hi - mid) * k };
        v
    };
    vec![("Soft", at(-0.5)), ("Medium", at(0.0)), ("Strong", at(0.55))]
}

/// How a fade gets louder.
pub const SHAPES: [&str; 5] = ["Straight", "Smooth", "Fast", "Slow", "Sharp"];

/// Where a fade of this shape is, `u` (0 to 1) of the way.
pub fn bend(shape: usize, u: f32) -> f32 {
    match shape {
        1 => u * u * (3.0 - 2.0 * u),
        2 => (u * std::f32::consts::FRAC_PI_2).sin(),
        3 => u * u,
        4 => u.powi(4),
        _ => u,
    }
}

/// How loud a finished sound should be: name, LUFS.
pub const TARGETS: [(&str, f32); 5] = [("Online video", -14.0), ("Podcast", -16.0), ("TV", -23.0), ("Cinema", -27.0), ("Loud", -9.0)];

pub const KEYS: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
pub const SCALES: [(&str, &[i32]); 4] = [("Every Note", &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]), ("Major", &[0, 2, 4, 5, 7, 9, 11]), ("Minor", &[0, 2, 3, 5, 7, 8, 10]), ("Five Notes", &[0, 2, 4, 7, 9])];

/// Where a pitch lands when pulled all the way to the nearest note of the key.
pub fn nearest_note(pitch: f32, key: usize, scale: usize) -> f32 {
    let notes = SCALES[scale.min(3)].1;
    (0..128).filter(|n| notes.contains(&(n - key as i32).rem_euclid(12))).map(|n| n as f32).min_by(|a, b| (a - pitch).abs().total_cmp(&(b - pitch).abs())).unwrap_or(pitch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_fit_their_effect() {
        for (name, preset, values) in PRESETS {
            let e = &EFFECTS[effect_named(name).unwrap()];
            assert_eq!(values.len(), e.controls.len(), "{name} {preset}");
        }
        for (k, e) in EFFECTS.iter().enumerate() {
            for (name, v) in presets(k) {
                assert!(v.iter().zip(e.controls).all(|(v, c)| (c.1..=c.2).contains(v)), "{} {name}: {v:?}", e.name);
            }
        }
        assert_eq!(effect_named("soften s"), Some(36));
    }

    #[test]
    fn a_note_lands_in_the_key() {
        assert_eq!(nearest_note(61.3, 0, 1), 62.0, "C sharp is not in C major");
        assert_eq!(nearest_note(61.3, 0, 0), 61.0);
        assert_eq!(nearest_note(65.4, 7, 1), 66.0, "G major has F sharp, not F");
    }

    #[test]
    fn one_button_fixes_a_voice_and_keeps_who_it_is() {
        let mut v = Voice::default();
        assert!(!v.changed());
        v.set_style(1);
        v.fix();
        assert!(v.changed() && v.after && v.noise > 0.0);
        assert_eq!((v.style, v.pitch), (1, STYLES[1].2.0), "the picked sound stays");
        assert_eq!([v.clarity, v.warmth, v.close, v.even], QUALITIES[v.quality].2);
        assert!(LEVELS.iter().any(|l| l.1 == v.noise), "the fix is one of the named levels");
    }
}
