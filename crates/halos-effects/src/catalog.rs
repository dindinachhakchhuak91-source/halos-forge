//! The effect and transition catalog: names, categories and parameter definitions.

/// Where in a clip's pipeline an effect runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// On the source picture, before it is placed in the frame (crop, flip, temporal).
    Source,
    /// Changes the clip's placement (transform, camera shake, transform motion blur).
    Transform,
    /// On the placed layer, in frame coordinates.
    Canvas,
    /// Audio effects (not rendered by the video pipeline).
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Number,
    /// 0/1 checkbox.
    Toggle,
    /// Index into the option list.
    Choice(&'static [&'static str]),
    /// One channel (0 red, 1 green, 2 blue; 0-255) of a color kept in three params in a
    /// row. Shown as one color picker on the red one.
    Color(u8),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: &'static str,
    pub kind: Kind,
}

const fn num(name: &'static str, min: f32, max: f32, default: f32, unit: &'static str) -> ParamSpec {
    ParamSpec { name, min, max, default, unit, kind: Kind::Number }
}

const fn toggle(name: &'static str, default: bool) -> ParamSpec {
    ParamSpec { name, min: 0.0, max: 1.0, default: if default { 1.0 } else { 0.0 }, unit: "", kind: Kind::Toggle }
}

const fn color(name: &'static str, channel: u8) -> ParamSpec {
    ParamSpec { name, min: 0.0, max: 255.0, default: 0.0, unit: "", kind: Kind::Color(channel) }
}

const fn color_of(name: &'static str, channel: u8, default: f32) -> ParamSpec {
    ParamSpec { name, min: 0.0, max: 255.0, default, unit: "", kind: Kind::Color(channel) }
}

const fn choice(name: &'static str, options: &'static [&'static str], default: f32) -> ParamSpec {
    ParamSpec { name, min: 0.0, max: (options.len() - 1) as f32, default, unit: "", kind: Kind::Choice(options) }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub stage: Stage,
    pub params: &'static [ParamSpec],
    /// Label of the text setting (e.g. a file path), if the effect has one.
    pub text: Option<&'static str>,
    pub about: &'static str,
}

impl EffectSpec {
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.default).collect()
    }
    pub fn is_audio(&self) -> bool {
        self.stage == Stage::Audio
    }
}

pub const CATEGORIES: &[&str] = &["Shape", "Time", "Motion Blur", "Transform", "Blur & Sharpen", "Color", "Stylize", "Keying & Masks", "Distort", "Audio"];

const DIRS: &[&str] = &["Left", "Right", "Up", "Down"];
const BLEND: &[&str] = &["Normal", "Add", "Multiply", "Screen", "Overlay", "Soft Light", "Darken", "Lighten", "Difference"];

macro_rules! fx {
    ($id:literal, $name:literal, $cat:literal, $stage:ident, [$($p:expr),* $(,)?], $about:literal) => {
        EffectSpec { id: $id, name: $name, category: $cat, stage: Stage::$stage, params: &[$($p),*], text: None, about: $about }
    };
}

pub const EFFECTS: &[EffectSpec] = &[
    // Shape.
    fx!("shape_morph", "Shape Morph", "Shape", Transform,
        [choice("Into", &["Circle", "Square", "Rounded Square", "Triangle", "Diamond", "Star", "Hexagon"], 0.0), num("Amount", 0.0, 100.0, 100.0, "%")],
        "Smoothly turns a shape into another one. Keyframe Amount from 0 to 100 % and pick the Bounce curve for a springy morph."),
    // Time.
    fx!("smooth_slowmo", "Smooth Slow-Mo", "Time", Source,
        [choice("Method", &["Motion", "Blend"], 0.0)],
        "Fluid slow motion: new pictures between the video's frames instead of repeats. For clips below 100 % speed. Blend is lighter, but moving things look double."),
    // Motion blur.
    fx!("transform_motion_blur", "Transform Motion Blur", "Motion Blur", Transform,
        [num("Shutter Angle", 0.0, 720.0, 180.0, "°"), num("Samples", 2.0, 32.0, 12.0, "")],
        "Blurs the clip along its own animated movement (position, scale, rotation keyframes)."),
    fx!("directional_blur", "Directional Blur", "Motion Blur", Canvas,
        [num("Angle", -180.0, 180.0, 0.0, "°"), num("Length", 0.0, 500.0, 30.0, "px")],
        "Streaks the picture in one direction, like fast panning."),
    fx!("radial_blur", "Radial / Zoom Blur", "Motion Blur", Canvas,
        [num("Center X", 0.0, 100.0, 50.0, "%"), num("Center Y", 0.0, 100.0, 50.0, "%"), num("Amount", 0.0, 100.0, 20.0, "")],
        "Blurs outward from a center point, like a fast zoom."),
    fx!("spin_blur", "Spin Blur", "Motion Blur", Canvas,
        [num("Center X", 0.0, 100.0, 50.0, "%"), num("Center Y", 0.0, 100.0, 50.0, "%"), num("Angle", 0.0, 90.0, 8.0, "°")],
        "Blurs around a center point, like a spinning camera."),
    fx!("frame_blend", "Frame Blend", "Motion Blur", Source,
        [num("Frames", 1.0, 8.0, 3.0, ""), num("Mix", 0.0, 100.0, 100.0, "%")],
        "Averages neighboring source frames for a smeared, dreamy motion look."),
    fx!("optical_flow_blur", "Optical-Flow Blur", "Motion Blur", Source,
        [num("Amount", 0.0, 300.0, 100.0, "%"), num("Samples", 4.0, 32.0, 12.0, "")],
        "Measures how things move between frames and blurs each part along its own motion."),
    // Transform.
    fx!("transform", "Transform", "Transform", Transform,
        [num("Offset X", -4000.0, 4000.0, 0.0, "px"), num("Offset Y", -4000.0, 4000.0, 0.0, "px"), num("Scale", 0.0, 1000.0, 100.0, "%"), num("Rotation", -3600.0, 3600.0, 0.0, "°")],
        "An extra move/scale/rotate on top of the clip's own transform."),
    fx!("crop", "Crop", "Transform", Source,
        [num("Left", 0.0, 100.0, 0.0, "%"), num("Right", 0.0, 100.0, 0.0, "%"), num("Top", 0.0, 100.0, 0.0, "%"), num("Bottom", 0.0, 100.0, 0.0, "%"), num("Feather", 0.0, 200.0, 0.0, "px")],
        "Cuts away the edges of the picture."),
    fx!("flip", "Flip", "Transform", Source,
        [toggle("Horizontal", true), toggle("Vertical", false)],
        "Mirrors the picture horizontally and/or vertically."),
    fx!("blend_mode", "Blend Mode", "Transform", Canvas,
        [choice("Mode", BLEND, 3.0)],
        "Changes how the clip mixes with the tracks below it."),
    // Blur & sharpen.
    fx!("gaussian_blur", "Gaussian Blur", "Blur & Sharpen", Canvas,
        [num("Blurriness", 0.0, 300.0, 15.0, "px"), choice("Direction", &["Both", "Horizontal", "Vertical"], 0.0), toggle("Repeat Edges", true)],
        "Smooth, soft blur."),
    fx!("box_blur", "Box Blur", "Blur & Sharpen", Canvas,
        [num("Radius", 0.0, 200.0, 10.0, "px"), toggle("Repeat Edges", true)],
        "Fast, flat blur."),
    fx!("sharpen", "Sharpen", "Blur & Sharpen", Canvas,
        [num("Amount", 0.0, 500.0, 50.0, "%")],
        "Crisps up fine detail."),
    fx!("unsharp_mask", "Unsharp Mask", "Blur & Sharpen", Canvas,
        [num("Amount", 0.0, 500.0, 100.0, "%"), num("Radius", 0.5, 50.0, 3.0, "px"), num("Threshold", 0.0, 100.0, 0.0, "")],
        "Sharpens edges with control over radius and threshold."),
    // Color.
    fx!("brightness_contrast", "Brightness & Contrast", "Color", Canvas,
        [num("Brightness", -100.0, 100.0, 0.0, ""), num("Contrast", -100.0, 100.0, 0.0, "")],
        "Simple brightness and contrast."),
    fx!("exposure", "Exposure", "Color", Canvas,
        [num("Exposure", -5.0, 5.0, 0.0, "stops"), num("Offset", -0.5, 0.5, 0.0, ""), num("Gamma", 0.1, 5.0, 1.0, "")],
        "Photographic exposure in stops, plus offset and gamma."),
    fx!("saturation_vibrance", "Saturation & Vibrance", "Color", Canvas,
        [num("Saturation", 0.0, 300.0, 100.0, "%"), num("Vibrance", -100.0, 100.0, 0.0, "")],
        "Color intensity; vibrance boosts muted colors more than strong ones."),
    fx!("hue_shift", "Hue Shift", "Color", Canvas,
        [num("Hue", -180.0, 180.0, 30.0, "°")],
        "Rotates every color around the color wheel."),
    fx!("temperature_tint", "Temperature & Tint", "Color", Canvas,
        [num("Temperature", -100.0, 100.0, 20.0, ""), num("Tint", -100.0, 100.0, 0.0, "")],
        "Warms/cools and shifts green/magenta."),
    fx!("levels", "Levels", "Color", Canvas,
        [num("Input Black", 0.0, 255.0, 0.0, ""), num("Input White", 0.0, 255.0, 255.0, ""), num("Gamma", 0.1, 10.0, 1.0, ""), num("Output Black", 0.0, 255.0, 0.0, ""), num("Output White", 0.0, 255.0, 255.0, "")],
        "Remaps the black point, white point and midtones."),
    fx!("curves", "Curves", "Color", Canvas,
        [choice("Channel", &["RGB", "Red", "Green", "Blue"], 0.0), num("Shadows (0%)", 0.0, 100.0, 0.0, "%"), num("Darks (25%)", 0.0, 100.0, 25.0, "%"), num("Mids (50%)", 0.0, 100.0, 50.0, "%"), num("Lights (75%)", 0.0, 100.0, 75.0, "%"), num("Highlights (100%)", 0.0, 100.0, 100.0, "%")],
        "A smooth tone curve through five points."),
    fx!("lift_gamma_gain", "Lift / Gamma / Gain", "Color", Canvas,
        [num("Lift R", -1.0, 1.0, 0.0, ""), num("Lift G", -1.0, 1.0, 0.0, ""), num("Lift B", -1.0, 1.0, 0.0, ""),
         num("Gamma R", -1.0, 1.0, 0.0, ""), num("Gamma G", -1.0, 1.0, 0.0, ""), num("Gamma B", -1.0, 1.0, 0.0, ""),
         num("Gain R", -1.0, 1.0, 0.0, ""), num("Gain G", -1.0, 1.0, 0.0, ""), num("Gain B", -1.0, 1.0, 0.0, "")],
        "Three-way color: shadows (lift), midtones (gamma), highlights (gain)."),
    EffectSpec { id: "lut", name: "LUT (.cube)", category: "Color", stage: Stage::Canvas, params: &[num("Intensity", 0.0, 100.0, 100.0, "%")], text: Some("LUT file"), about: "Applies a 3D look-up table from a .cube file." },
    fx!("black_white", "Black & White", "Color", Canvas,
        [num("Amount", 0.0, 100.0, 100.0, "%")],
        "Removes color."),
    fx!("invert", "Invert", "Color", Canvas,
        [num("Amount", 0.0, 100.0, 100.0, "%")],
        "Turns the picture into its negative."),
    // Stylize.
    fx!("vignette", "Vignette", "Stylize", Canvas,
        [num("Amount", -100.0, 100.0, 50.0, ""), num("Size", 0.0, 100.0, 50.0, ""), num("Softness", 0.0, 100.0, 50.0, "")],
        "Darkens (or lightens) the corners."),
    fx!("glow", "Glow / Bloom", "Stylize", Canvas,
        [num("Threshold", 0.0, 100.0, 60.0, "%"), num("Radius", 0.0, 200.0, 25.0, "px"), num("Intensity", 0.0, 400.0, 100.0, "%")],
        "Bright areas bleed soft light."),
    fx!("film_grain", "Film Grain", "Stylize", Canvas,
        [num("Amount", 0.0, 100.0, 20.0, ""), num("Size", 1.0, 6.0, 1.5, "px"), toggle("Color", false)],
        "Animated film grain noise."),
    fx!("chromatic_aberration", "Chromatic Aberration", "Stylize", Canvas,
        [num("Amount", 0.0, 50.0, 5.0, "px"), toggle("Radial", true)],
        "Splits red and blue apart like a cheap lens."),
    fx!("pixelate", "Pixelate", "Stylize", Canvas,
        [num("Block Size", 2.0, 200.0, 16.0, "px")],
        "Big square pixels."),
    fx!("posterize", "Posterize", "Stylize", Canvas,
        [num("Levels", 2.0, 32.0, 6.0, "")],
        "Reduces the number of tones."),
    fx!("edge_detect", "Edge Detect", "Stylize", Canvas,
        [num("Strength", 0.0, 500.0, 100.0, "%"), toggle("Invert", false), num("Blend", 0.0, 100.0, 0.0, "%")],
        "Shows only the outlines."),
    fx!("drop_shadow", "Drop Shadow", "Stylize", Canvas,
        [num("Distance", 0.0, 200.0, 12.0, "px"), num("Angle", -180.0, 180.0, 135.0, "°"), num("Radius", 0.0, 100.0, 12.0, "px"), num("Intensity", 0.0, 100.0, 60.0, "%"), color("Color", 0), color("Color G", 1), color("Color B", 2)],
        "A soft shadow behind the clip: text, shapes or pictures. Radius is how soft it is; Color is params 4-6 (red, green, blue 0-255)."),
    EffectSpec {
        id: crate::light::ID,
        name: "Advance Lighting",
        category: "Stylize",
        stage: Stage::Canvas,
        params: &[
            choice("Quality", crate::light::QUALITIES, 0.0),
            num("Light X", -100.0, 200.0, 30.0, "%"),
            num("Light Y", -100.0, 200.0, 25.0, "%"),
            num("Height", 1.0, 300.0, 40.0, "%"),
            num("Intensity", 0.0, 400.0, 110.0, "%"),
            color_of("Color", 0, 255.0),
            color_of("Color G", 1, 255.0),
            color_of("Color B", 2, 255.0),
            num("Falloff", 0.0, 100.0, 40.0, "%"),
            num("Contrast", 0.0, 100.0, 0.0, "%"),
            num("Ambient", 0.0, 100.0, 35.0, "%"),
            num("Depth", 0.0, 400.0, 100.0, "%"),
            num("Roundness", 0.0, 200.0, 24.0, "px"),
            num("Detail", 0.0, 100.0, 40.0, "%"),
            num("Shine", 0.0, 100.0, 0.0, "%"),
            toggle("Flip Map Y", false),
        ],
        text: Some("Normal map"),
        about: "A light you can move over the clip, as if it had depth. Light X and Y place it across the clip (0-100 %), Height lifts it off the surface. Ambient is how bright the unlit parts stay; Contrast gives a hard, cel-shaded edge.",
    },
    EffectSpec {
        id: crate::flare::ID,
        name: "Optical Flare",
        category: "Stylize",
        stage: Stage::Canvas,
        // A new one looks like the first of `flare::LOOKS`.
        params: &[
            num("Light X", -100.0, 200.0, 28.0, "%"),
            num("Light Y", -100.0, 200.0, 26.0, "%"),
            num("Brightness", 0.0, 400.0, 100.0, "%"),
            num("Size", 5.0, 400.0, 100.0, "%"),
            color_of("Color", 0, 255.0),
            color_of("Color G", 1, 196.0),
            color_of("Color B", 2, 128.0),
            num("Glow", 0.0, 300.0, 100.0, "%"),
            num("Rays", 0.0, 300.0, 70.0, "%"),
            num("Streak", 0.0, 300.0, 20.0, "%"),
            num("Halo", 0.0, 300.0, 60.0, "%"),
            num("Ghosts", 0.0, 300.0, 80.0, "%"),
            num("Rotation", -3600.0, 3600.0, 0.0, "°"),
            num("Ray Count", 2.0, 32.0, 12.0, ""),
            num("Streak Length", 10.0, 400.0, 80.0, "%"),
            num("Iris Blades", 3.0, 16.0, 7.0, ""),
            num("Fringe", 0.0, 100.0, 40.0, "%"),
            num("Flicker", 0.0, 100.0, 0.0, "%"),
            num("Flicker Speed", 0.1, 30.0, 8.0, "Hz"),
        ],
        text: None,
        about: "A bright light shining into the lens. Drag it on the picture, and keyframe Light X and Y to move it: its ghosts swing around the middle of the frame.",
    },
    // Keying and masks.
    fx!("chroma_key", "Chroma Key", "Keying & Masks", Canvas,
        [num("Key Hue", 0.0, 360.0, 120.0, "°"), num("Tolerance", 0.0, 100.0, 30.0, ""), num("Softness", 0.0, 100.0, 15.0, ""), num("Min Saturation", 0.0, 100.0, 20.0, "%"), num("Spill Suppression", 0.0, 100.0, 60.0, "%")],
        "Removes a background color (green screen = hue 120, blue screen = 220)."),
    fx!("luma_key", "Luma Key", "Keying & Masks", Canvas,
        [num("Threshold", 0.0, 100.0, 20.0, "%"), num("Softness", 0.0, 100.0, 10.0, "%"), toggle("Key Out Brights", false)],
        "Removes dark (or bright) areas."),
    fx!("rect_mask", "Rectangle Mask", "Keying & Masks", Canvas,
        [num("Center X", -50.0, 150.0, 50.0, "%"), num("Center Y", -50.0, 150.0, 50.0, "%"), num("Width", 0.0, 200.0, 60.0, "%"), num("Height", 0.0, 200.0, 60.0, "%"), num("Corner Radius", 0.0, 50.0, 0.0, "%"), num("Feather", 0.0, 300.0, 20.0, "px"), toggle("Invert", false)],
        "Keeps only a rectangle of the clip."),
    fx!("ellipse_mask", "Ellipse Mask", "Keying & Masks", Canvas,
        [num("Center X", -50.0, 150.0, 50.0, "%"), num("Center Y", -50.0, 150.0, 50.0, "%"), num("Width", 0.0, 200.0, 50.0, "%"), num("Height", 0.0, 200.0, 60.0, "%"), num("Feather", 0.0, 300.0, 30.0, "px"), toggle("Invert", false)],
        "Keeps only an ellipse of the clip."),
    fx!("bezier_mask", "Bezier Mask", "Keying & Masks", Canvas,
        [num("Point 1 X", -50.0, 150.0, 30.0, "%"), num("Point 1 Y", -50.0, 150.0, 25.0, "%"),
         num("Point 2 X", -50.0, 150.0, 70.0, "%"), num("Point 2 Y", -50.0, 150.0, 25.0, "%"),
         num("Point 3 X", -50.0, 150.0, 75.0, "%"), num("Point 3 Y", -50.0, 150.0, 75.0, "%"),
         num("Point 4 X", -50.0, 150.0, 25.0, "%"), num("Point 4 Y", -50.0, 150.0, 75.0, "%"),
         num("Smoothness", 0.0, 100.0, 50.0, "%"), num("Feather", 0.0, 300.0, 20.0, "px"), toggle("Invert", false)],
        "A smooth four-point shape mask. Drag the points in the Program monitor."),
    // Distort.
    fx!("camera_shake", "Camera Shake", "Distort", Transform,
        [num("Amplitude", 0.0, 300.0, 20.0, "px"), num("Frequency", 0.1, 30.0, 6.0, "Hz"), num("Rotation", 0.0, 20.0, 1.0, "°"), num("Seed", 0.0, 100.0, 1.0, "")],
        "Handheld-camera wobble."),
    fx!("wave", "Wave", "Distort", Canvas,
        [num("Amplitude", 0.0, 200.0, 12.0, "px"), num("Wavelength", 4.0, 2000.0, 160.0, "px"), num("Speed", -10.0, 10.0, 1.0, "Hz"), choice("Direction", &["Horizontal", "Vertical"], 0.0)],
        "Wavy, underwater distortion."),
    fx!("lens_distortion", "Lens Distortion", "Distort", Canvas,
        [num("Curvature", -100.0, 100.0, 30.0, ""), num("Zoom", 50.0, 200.0, 100.0, "%")],
        "Barrel (positive) or pincushion (negative) lens bending."),
    fx!("mirror", "Mirror", "Distort", Canvas,
        [choice("Mode", &["Left onto Right", "Right onto Left", "Top onto Bottom", "Bottom onto Top", "Four-way"], 0.0)],
        "Reflects half of the picture onto the other half."),
    fx!("blur_fill", "Blurred Background", "Stylize", Canvas,
        [num("Blur", 0.0, 300.0, 60.0, "px"), num("Brightness", 0.0, 150.0, 70.0, "%")],
        "Fills the empty space around the clip with a blurred copy of it (a wide video in a vertical frame, for example)."),
    // Audio.
    fx!("audio_gain", "Gain", "Audio", Audio, [num("Gain", -60.0, 24.0, 0.0, "dB")], "Audio level."),
    fx!("audio_fade", "Fade In / Out", "Audio", Audio, [num("Fade In", 0.0, 10.0, 1.0, "s"), num("Fade Out", 0.0, 10.0, 1.0, "s")], "Audio fades."),
    fx!("audio_eq", "Equalizer", "Audio", Audio, [num("Low", -24.0, 24.0, 0.0, "dB"), num("Mid", -24.0, 24.0, 0.0, "dB"), num("High", -24.0, 24.0, 0.0, "dB")], "Boosts or cuts bass, middle and treble."),
    fx!("audio_compressor", "Compressor", "Audio", Audio, [num("Threshold", -60.0, 0.0, -20.0, "dB"), num("Ratio", 1.0, 20.0, 3.0, ": 1"), num("Makeup", 0.0, 24.0, 3.0, "dB")], "Evens out loud and quiet parts."),
    fx!("audio_limiter", "Limiter", "Audio", Audio, [num("Ceiling", -24.0, 0.0, -1.0, "dB")], "Stops peaks from going over a level."),
    fx!("audio_gate", "Noise Gate", "Audio", Audio, [num("Threshold", -80.0, 0.0, -45.0, "dB")], "Silences the sound when it's quieter than the threshold."),
    fx!("audio_denoise", "Reduce Noise", "Audio", Audio, [num("Amount", 0.0, 97.0, 12.0, "dB")], "Removes steady background noise such as hiss and hum."),
    fx!("audio_voice", "Enhance Voice", "Audio", Audio, [num("Amount", 0.0, 100.0, 60.0, "%")], "Clearer, more even speech: cuts rumble, lifts presence, compresses."),
    fx!("audio_filter", "High / Low Pass", "Audio", Audio, [num("Low Cut", 0.0, 2000.0, 80.0, "Hz"), num("High Cut", 200.0, 20000.0, 20000.0, "Hz")], "Removes lows below one pitch and highs above another."),
    fx!("audio_delay", "Echo", "Audio", Audio, [num("Time", 10.0, 2000.0, 300.0, "ms"), num("Feedback", 0.0, 90.0, 35.0, "%")], "Repeats that fade away."),
    fx!("audio_reverb", "Reverb", "Audio", Audio, [num("Amount", 0.0, 100.0, 30.0, "%"), num("Size", 0.0, 100.0, 50.0, "%")], "Room ambience."),
];

/// Listed, but not working yet.
pub const NOT_READY: &[&str] = &["optical_flow_blur"];

pub fn is_ready(id: &str) -> bool {
    !NOT_READY.contains(&id)
}

pub fn effect(id: &str) -> Option<&'static EffectSpec> {
    EFFECTS.iter().find(|e| e.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub params: &'static [ParamSpec],
    pub about: &'static str,
}

impl TransitionSpec {
    pub fn defaults(&self) -> Vec<f32> {
        self.params.iter().map(|p| p.default).collect()
    }
}

pub const TRANSITIONS: &[TransitionSpec] = &[
    TransitionSpec { id: "cross_dissolve", name: "Cross Dissolve", params: &[], about: "Fades one clip into the next." },
    TransitionSpec { id: "dip_black", name: "Dip to Black", params: &[], about: "Fades out to black, then in." },
    TransitionSpec { id: "dip_white", name: "Dip to White", params: &[], about: "Fades out to white, then in." },
    TransitionSpec { id: "wipe", name: "Wipe", params: &[choice("Direction", DIRS, 1.0), num("Softness", 0.0, 50.0, 5.0, "%")], about: "A moving edge reveals the next clip." },
    TransitionSpec { id: "clock_wipe", name: "Clock Wipe", params: &[num("Softness", 0.0, 30.0, 2.0, "°")], about: "Reveals the next clip like a clock hand." },
    TransitionSpec { id: "slide", name: "Slide", params: &[choice("Direction", DIRS, 0.0)], about: "The next clip slides in over the first." },
    TransitionSpec { id: "push", name: "Push", params: &[choice("Direction", DIRS, 0.0)], about: "The next clip pushes the first one out." },
    TransitionSpec { id: "zoom", name: "Zoom", params: &[num("Strength", 10.0, 400.0, 100.0, "%")], about: "Zooms through into the next clip." },
    TransitionSpec { id: "blur_dissolve", name: "Blur Dissolve", params: &[num("Blur", 0.0, 200.0, 40.0, "px")], about: "Blurs out, dissolves, blurs back in." },
    TransitionSpec { id: "glitch", name: "Glitch", params: &[num("Intensity", 0.0, 100.0, 60.0, "%")], about: "Digital tearing and color splitting." },
];

pub fn transition(id: &str) -> Option<&'static TransitionSpec> {
    TRANSITIONS.iter().find(|t| t.id == id)
}
