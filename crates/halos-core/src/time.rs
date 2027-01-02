//! Frame-exact time handling.
//!
//! Positions on a sequence are stored as whole frames (`Frame`) at the sequence's frame
//! rate. Frame rates are rationals so NTSC rates such as 29.97 (30000/1001) are exact.

use num_rational::Ratio;
use serde::{Deserialize, Serialize};

/// A position or duration in frames, at the owning sequence's frame rate.
pub type Frame = i64;

/// Frames per second as an exact rational.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameRate {
    pub num: i64,
    pub den: i64,
}

impl FrameRate {
    pub const FPS_24: FrameRate = FrameRate { num: 24, den: 1 };
    pub const FPS_25: FrameRate = FrameRate { num: 25, den: 1 };
    pub const FPS_30: FrameRate = FrameRate { num: 30, den: 1 };
    pub const FPS_60: FrameRate = FrameRate { num: 60, den: 1 };
    pub const FPS_120: FrameRate = FrameRate { num: 120, den: 1 };
    pub const NTSC_2997: FrameRate = FrameRate { num: 30000, den: 1001 };

    /// Frame rates offered for animations (New Project and the Animation workspace).
    pub const ANIMATION_CHOICES: [i64; 8] = [6, 8, 12, 15, 24, 25, 30, 60];
    /// Frame rates an animation may have, custom ones included (whole frames per second).
    pub const ANIMATION_RANGE: std::ops::RangeInclusive<i64> = 1..=120;

    /// A whole-number animation frame rate, kept within [`Self::ANIMATION_RANGE`].
    pub fn animation(fps: i64) -> FrameRate {
        FrameRate { num: fps.clamp(*Self::ANIMATION_RANGE.start(), *Self::ANIMATION_RANGE.end()), den: 1 }
    }

    /// The exact rate of a video said to have `fps` frames a second (23.976 is 24000/1001).
    pub fn of_video(fps: f64) -> Option<FrameRate> {
        if !(1.0..=1000.0).contains(&fps) {
            return None;
        }
        let whole = fps.round();
        let ntsc = (fps * 1.001).round();
        Some(if (fps - whole).abs() < 0.001 {
            FrameRate { num: whole as i64, den: 1 }
        } else if (fps - ntsc / 1.001).abs() < 0.002 {
            FrameRate { num: ntsc as i64 * 1000, den: 1001 }
        } else {
            FrameRate { num: (fps * 1000.0).round() as i64, den: 1000 }
        })
    }

    pub fn ratio(self) -> Ratio<i64> {
        Ratio::new(self.num, self.den)
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Whole frames per second used for timecode display (29.97 → 30).
    pub fn timecode_base(self) -> i64 {
        (self.num + self.den - 1) / self.den
    }

    pub fn frames_to_seconds(self, frames: Frame) -> f64 {
        frames as f64 * self.den as f64 / self.num as f64
    }

    /// Nearest frame to a time in seconds.
    pub fn seconds_to_frames(self, seconds: f64) -> Frame {
        (seconds * self.as_f64()).round() as Frame
    }

    /// Formats a frame count as `HH:MM:SS:FF` (non-drop-frame).
    pub fn timecode(self, frames: Frame) -> String {
        let sign = if frames < 0 { "-" } else { "" };
        let f = frames.abs();
        let base = self.timecode_base();
        let ff = f % base;
        let total_s = f / base;
        let ss = total_s % 60;
        let mm = (total_s / 60) % 60;
        let hh = total_s / 3600;
        format!("{sign}{hh:02}:{mm:02}:{ss:02}:{ff:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timecode_formats() {
        let r = FrameRate::FPS_30;
        assert_eq!(r.timecode(0), "00:00:00:00");
        assert_eq!(r.timecode(18 * 30 + 24), "00:00:18:24");
        assert_eq!(r.timecode(3600 * 30 + 61 * 30 + 5), "01:01:01:05");
        assert_eq!(r.timecode(-31), "-00:00:01:01");
    }

    #[test]
    fn ntsc_base_and_conversion() {
        let r = FrameRate::NTSC_2997;
        assert_eq!(r.timecode_base(), 30);
        assert_eq!(r.seconds_to_frames(1001.0 / 30000.0 * 10.0), 10);
    }
}
