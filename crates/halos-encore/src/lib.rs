//! **Halos Encore**: every AI model Halos has, as one. Each part of it is a model of its own,
//! made for one thing ([`Part`]); all of them follow the same rules, which are kept here:
//!
//! - Only the part that is used is awake. The others aren't loaded at all: they are files.
//! - One part at a time, in all the Halos that run ([`turn`]), so it has the whole computer.
//!   Another one that is asked for waits for its turn.
//! - A part runs as a program of its own ([`talk`], [`Held`]) and that program ends with its
//!   work, so all its memory, also the graphics card's, is free again. It ends with Halos too,
//!   even if Halos crashes.
//! - Nothing is downloaded before somebody says so ([`fetch_all`]), and every file is exactly
//!   the one that was tested.

mod get;
mod run;
mod turn;

pub use get::{DIRECTML, Download, Progress, RUNTIME, fetch_all, hex};
pub use run::{Held, PROGRAM, hear, program, say, talk};
pub use turn::{Turn, active, turn, waiting};

pub const NAME: &str = "Halos Encore";

/// The models it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Advance Lighting, High.
    Light,
    /// Advance Lighting, Detailed.
    LightDetailed,
    Rotoscope,
    /// Speech to text, small and quick.
    Words,
    /// Speech to text in many languages.
    WordsBest,
    Voice,
}

impl Part {
    pub const ALL: [Part; 6] = [Part::Voice, Part::Rotoscope, Part::Light, Part::LightDetailed, Part::Words, Part::WordsBest];

    /// What people know it as: the tool it belongs to.
    pub fn name(self) -> &'static str {
        match self {
            Part::Light => "Advance Lighting, High",
            Part::LightDetailed => "Advance Lighting, Detailed",
            Part::Rotoscope => "Rotoscope",
            Part::Words => "Speech to Text, English",
            Part::WordsBest => "Speech to Text, 99 Languages",
            Part::Voice => "Advance Voice Changer",
        }
    }

    /// What it does.
    pub fn about(self) -> &'static str {
        match self {
            Part::Light => "Finds the shapes in a picture or video, so light follows them",
            Part::LightDetailed => "The same with finer detail, for strong graphics cards",
            Part::Rotoscope => "Follows somebody or something through a video",
            Part::Words => "Writes down what is said, quickly",
            Part::WordsBest => "Writes down what is said, best",
            Part::Voice => "Gives a recording another voice and keeps the acting",
        }
    }

    /// A short word for it, as AI tools say it.
    pub fn id(self) -> &'static str {
        match self {
            Part::Light => "lighting_high",
            Part::LightDetailed => "lighting_detailed",
            Part::Rotoscope => "rotoscope",
            Part::Words => "speech_to_text",
            Part::WordsBest => "speech_to_text_best",
            Part::Voice => "voice_changer",
        }
    }

    pub fn named(id: &str) -> Option<Part> {
        Part::ALL.into_iter().find(|p| p.id().eq_ignore_ascii_case(id) || p.name().eq_ignore_ascii_case(id))
    }
}
