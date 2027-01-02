//! Halos effects: the effect/transition catalog and CPU implementations working on
//! premultiplied floating-point images (parallelized with rayon).

pub mod apply;
pub mod catalog;
pub mod color;
pub mod flare;
pub mod image;
pub mod light;
pub mod transition;

pub use apply::{Ctx, Motion, apply, motion};
pub use catalog::{EFFECTS, EffectSpec, Kind, ParamSpec, Stage, TRANSITIONS, TransitionSpec, effect};
pub use color::{ColorValues, color_correct};
pub use image::{Blend, Image, blur, composite};
pub use transition::transition;
