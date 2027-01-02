//! The voices there are.

use crate::engine::SPEAKERS;

/// One voice: a mix of speakers, and where it speaks when it is calm.
pub struct Voice {
    pub name: &'static str,
    pub about: &'static str,
    /// Which speakers of the model, in equal parts.
    pub of: &'static [usize],
    /// Hz.
    pub pitch: f32,
}

/// Chosen by measuring all 108 (`examples/survey.rs`): how big the speaker sounds, and how
/// many words a speech recognizer still understands (90 % and more, like the recordings
/// themselves). The smallest voices of the model are mumbled: not used.
pub const VOICES: &[Voice] = &[
    Voice { name: "Atlas", about: "Man, very deep", of: &[2, 17, 45], pitch: 92.0 },
    Voice { name: "Marcus", about: "Man, deep and steady", of: &[53, 80], pitch: 106.0 },
    Voice { name: "Leo", about: "Man, in the middle", of: &[3, 65], pitch: 118.0 },
    Voice { name: "Owen", about: "Man, lighter", of: &[72, 74], pitch: 132.0 },
    Voice { name: "Theo", about: "Young man", of: &[25, 34], pitch: 150.0 },
    Voice { name: "Robin", about: "Neither man nor woman", of: &[66, 84], pitch: 168.0 },
    Voice { name: "Clara", about: "Woman, low and calm", of: &[64, 91], pitch: 186.0 },
    Voice { name: "Maya", about: "Woman, in the middle", of: &[20, 41], pitch: 202.0 },
    Voice { name: "Nora", about: "Woman, clear", of: &[94, 100], pitch: 212.0 },
    Voice { name: "Ivy", about: "Young woman, bright", of: &[68, 94], pitch: 232.0 },
];

pub fn named(name: &str) -> Option<usize> {
    VOICES.iter().position(|v| v.name.eq_ignore_ascii_case(name.trim()))
}

impl Voice {
    pub(crate) fn mix(&self) -> [f32; SPEAKERS] {
        mix(self.of)
    }
}

pub(crate) fn mix(of: &[usize]) -> [f32; SPEAKERS] {
    let mut m = [0.0; SPEAKERS];
    // Speakers stand at nearly right angles to each other, so a mix of n is shorter by the
    // root of n than any of them: made as long again, or it sounds like nobody.
    of.iter().for_each(|i| m[*i] = 1.0 / (of.len() as f32).sqrt());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_is_a_mix_and_has_its_own_name() {
        for (i, v) in VOICES.iter().enumerate() {
            assert!(v.of.len() > 1, "{} would be one real speaker", v.name);
            assert!(v.of.iter().all(|s| (1..SPEAKERS).contains(s)) && (60.0..400.0).contains(&v.pitch));
            assert_eq!(named(&v.name.to_uppercase()), Some(i));
            assert!((v.mix().iter().map(|m| m * m).sum::<f32>() - 1.0).abs() < 1e-5);
        }
        assert_eq!(named("nobody"), None);
    }
}
