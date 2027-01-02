//! The project data model: media pool, sequences, tracks and clips.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::anim::Param;
use crate::time::{Frame, FrameRate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Id(pub Uuid);

impl Id {
    pub fn new() -> Self {
        Id(Uuid::new_v4())
    }

    /// Another id that always follows from this one and `n` (0 = itself).
    pub fn variant(self, n: i64) -> Self {
        Id(Uuid::from_u128(self.0.as_u128() ^ n as u64 as u128))
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: Id,
    pub name: String,
    pub path: String,
    pub kind: MediaKind,
    /// Folder path in the media pool, e.g. "Footage/Interviews"; "" is the project root.
    pub bin: String,
    /// Length in seconds; `None` for stills (any length) or before the file was probed.
    #[serde(default)]
    pub duration_secs: Option<f64>,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Native frame rate of video media.
    #[serde(default)]
    pub fps: f64,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub favorite: bool,
    /// Bumped whenever the item is imported or used; "Recent" sorts by it.
    #[serde(default)]
    pub last_used: u64,
    /// True once the real file information has been read.
    #[serde(default)]
    pub probed: bool,
}

impl MediaItem {
    pub fn new(name: impl Into<String>, path: impl Into<String>, kind: MediaKind, bin: impl Into<String>) -> Self {
        MediaItem {
            id: Id::new(),
            name: name.into(),
            path: path.into(),
            kind,
            bin: bin.into(),
            duration_secs: None,
            width: 0,
            height: 0,
            fps: 0.0,
            has_audio: kind == MediaKind::Audio,
            favorite: false,
            last_used: 0,
            probed: false,
        }
    }

    /// Length in frames of `rate`; `None` for stills.
    pub fn duration_frames(&self, rate: FrameRate) -> Option<Frame> {
        if self.kind == MediaKind::Image {
            return None;
        }
        self.duration_secs.map(|s| rate.seconds_to_frames(s).max(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TitleAnim {
    #[default]
    None,
    Fade,
    SlideUp,
    SlideLeft,
    Typewriter,
    Pop,
    /// Scrolls the text from below the frame to above it over the whole clip.
    Roll,
}

impl TitleAnim {
    pub const ALL: [TitleAnim; 7] =
        [TitleAnim::None, TitleAnim::Fade, TitleAnim::SlideUp, TitleAnim::SlideLeft, TitleAnim::Typewriter, TitleAnim::Pop, TitleAnim::Roll];

    pub fn label(self) -> &'static str {
        match self {
            TitleAnim::None => "None",
            TitleAnim::Fade => "Fade",
            TitleAnim::SlideUp => "Slide Up",
            TitleAnim::SlideLeft => "Slide In",
            TitleAnim::Typewriter => "Typewriter",
            TitleAnim::Pop => "Pop",
            TitleAnim::Roll => "Credits Roll",
        }
    }
}

/// Look of a title clip. Sizes are in pixels of a 1080-line frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleStyle {
    pub font: String,
    pub size: f32,
    pub color: [u8; 4],
    pub bold: bool,
    pub italic: bool,
    pub align: TextAlign,
    pub line_spacing: f32,
    pub outline: f32,
    pub outline_color: [u8; 4],
    pub shadow: bool,
    pub shadow_color: [u8; 4],
    pub shadow_distance: f32,
    pub shadow_blur: f32,
    /// A box behind the text, painted like a shape's fill (see [`TitleStyle::background_shape`]).
    pub background: bool,
    /// Box color (the gradient's start color).
    pub background_color: [u8; 4],
    pub background_padding: f32,
    /// How the box is painted: a color, a linear or radial gradient, or a picture.
    #[serde(default)]
    pub background_fill: crate::shape::FillKind,
    /// The box gradient's end color.
    #[serde(default = "box_gradient_end")]
    pub background_color2: [u8; 4],
    /// Linear gradient direction in degrees (0 = left to right, 90 = top to bottom).
    #[serde(default)]
    pub background_angle: f32,
    /// Picture or video filling the box (`background_fill` Media), cropped to cover it.
    #[serde(default)]
    pub background_media: Option<Id>,
    /// Box corner rounding in px; None = half the padding.
    #[serde(default)]
    pub background_radius: Option<f32>,
    pub anim_in: TitleAnim,
    pub anim_out: TitleAnim,
    /// Length of the in and out animations.
    pub anim_frames: Frame,
}

impl Default for TitleStyle {
    fn default() -> Self {
        TitleStyle {
            font: "Segoe UI".into(),
            size: 96.0,
            color: [255, 255, 255, 255],
            bold: true,
            italic: false,
            align: TextAlign::Center,
            line_spacing: 1.15,
            outline: 0.0,
            outline_color: [0, 0, 0, 255],
            // Shadows are the Drop Shadow effect now; this is only read from old files.
            shadow: false,
            shadow_color: [0, 0, 0, 160],
            shadow_distance: 4.0,
            shadow_blur: 6.0,
            background: false,
            background_color: [0, 0, 0, 170],
            background_padding: 24.0,
            background_fill: crate::shape::FillKind::Solid,
            background_color2: box_gradient_end(),
            background_angle: 0.0,
            background_media: None,
            background_radius: None,
            anim_in: TitleAnim::Fade,
            anim_out: TitleAnim::Fade,
            anim_frames: 15,
        }
    }
}

fn box_gradient_end() -> [u8; 4] {
    [34, 211, 238, 255]
}

impl TitleStyle {
    /// The box behind the text as a shape: a rounded rectangle `w` x `h` (px of a
    /// 1080-line frame, padding included) painted with the box settings. The app draws
    /// it with the shape renderer and edits it with the shape fill controls.
    pub fn background_shape(&self, w: f32, h: f32) -> crate::shape::ShapeStyle {
        let radius = self.background_radius.unwrap_or(self.background_padding * 0.5).max(0.0);
        crate::shape::ShapeStyle {
            width: w,
            height: h,
            fill: self.background,
            fill_kind: self.background_fill,
            fill_color: self.background_color,
            fill_color2: self.background_color2,
            gradient_angle: self.background_angle,
            fill_media: self.background_media,
            feather: 0.0,
            invert: false,
            stroke: false,
            stroke_width: 0.0,
            corner_radius: radius.min(w.abs().min(h.abs()) / 2.0),
            ..crate::shape::ShapeStyle::default()
        }
    }

    /// Takes the box's fill settings back from a shape style made by
    /// [`TitleStyle::background_shape`] (after it was edited).
    pub fn set_background_fill(&mut self, s: &crate::shape::ShapeStyle) {
        self.background = s.fill;
        self.background_fill = s.fill_kind;
        self.background_color = s.fill_color;
        self.background_color2 = s.fill_color2;
        self.background_angle = s.gradient_angle;
        self.background_media = s.fill_media;
    }
}

/// How a title looks at one moment of its in/out animation (see [`TitleStyle::anim_state`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TitleAnimState {
    /// Opacity multiplier, 0..1.
    pub alpha: f32,
    /// Offset from its place, in pixels of a 1080-line frame (+y down).
    pub offset: [f32; 2],
    /// Size multiplier.
    pub scale: f32,
    /// Share of the characters shown, 0..1 (typewriter).
    pub reveal: f32,
}

impl Default for TitleAnimState {
    fn default() -> Self {
        TitleAnimState { alpha: 1.0, offset: [0.0, 0.0], scale: 1.0, reveal: 1.0 }
    }
}

impl TitleStyle {
    /// The in/out animation at `rel` frames into a clip `duration` frames long.
    pub fn anim_state(&self, rel: f32, duration: f32) -> TitleAnimState {
        let mut st = TitleAnimState::default();
        let duration = duration.max(1.0);
        // Credits roll: from below the frame to above it over the whole clip.
        if self.anim_in == TitleAnim::Roll || self.anim_out == TitleAnim::Roll {
            st.offset[1] += 700.0 - 1400.0 * (rel / duration).clamp(0.0, 1.0);
        }
        let n = (self.anim_frames as f32).clamp(1.0, (duration / 2.0).max(1.0));
        if rel < n {
            apply_title_anim(&mut st, self.anim_in, (rel / n).clamp(0.0, 1.0), true);
        }
        let left = duration - rel;
        if left < n {
            apply_title_anim(&mut st, self.anim_out, (left / n).clamp(0.0, 1.0), false);
        }
        st
    }
}

/// `t`: 0 = fully out, 1 = fully in. Entering moves in from below/right; leaving goes up/left.
fn apply_title_anim(st: &mut TitleAnimState, anim: TitleAnim, t: f32, entering: bool) {
    let ease_out = 1.0 - (1.0 - t).powi(3);
    let dir = if entering { 1.0 } else { -1.0 };
    match anim {
        TitleAnim::None | TitleAnim::Roll => {}
        TitleAnim::Fade => st.alpha *= t * t * (3.0 - 2.0 * t),
        TitleAnim::SlideUp => {
            st.offset[1] += (1.0 - ease_out) * 90.0 * dir;
            st.alpha *= (t * 1.6).min(1.0);
        }
        TitleAnim::SlideLeft => {
            st.offset[0] += (1.0 - ease_out) * 180.0 * dir;
            st.alpha *= (t * 1.6).min(1.0);
        }
        TitleAnim::Pop => {
            // Back-out ease: grows past full size, then settles.
            let (c1, u) = (1.70158_f32, t - 1.0);
            let back = 1.0 + (c1 + 1.0) * u.powi(3) + c1 * u.powi(2);
            st.scale *= 0.4 + 0.6 * back;
            st.alpha *= (t * 3.0).min(1.0);
        }
        TitleAnim::Typewriter => st.reveal *= t,
    }
}

/// What a clip plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClipSource {
    Media(Id),
    Title {
        text: String,
        #[serde(default)]
        style: TitleStyle,
    },
    /// A solid color covering the whole frame.
    Color {
        rgba: [u8; 4],
    },
    /// A vector shape (rectangle, ellipse, star…) drawn with the shape tool.
    Shape {
        kind: crate::shape::ShapeKind,
        #[serde(default)]
        style: crate::shape::ShapeStyle,
    },
    /// Nothing of its own: its color, effects and masks change every layer below it.
    Adjustment,
}

/// 2D transform applied to a video clip. Position is the offset of the clip's center
/// from the frame center, in sequence pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub pos_x: Param,
    pub pos_y: Param,
    /// Percent.
    pub scale: Param,
    /// Degrees, clockwise.
    pub rotation: Param,
    /// Percent.
    pub opacity: Param,
}

impl Default for Transform {
    fn default() -> Self {
        Transform { pos_x: 0.0.into(), pos_y: 0.0.into(), scale: 100.0.into(), rotation: 0.0.into(), opacity: 100.0.into() }
    }
}

/// How the source picture is sized into the frame before the transform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FitMode {
    /// Whole picture visible (letterboxed).
    #[default]
    Fit,
    /// Fill the frame, cropping the overflow.
    Fill,
    /// Fill the frame, distorting the picture.
    Stretch,
    /// Native pixel size.
    Original,
}

impl FitMode {
    pub const ALL: [FitMode; 4] = [FitMode::Fit, FitMode::Fill, FitMode::Stretch, FitMode::Original];
    pub fn label(self) -> &'static str {
        match self {
            FitMode::Fit => "Fit",
            FitMode::Fill => "Fill",
            FitMode::Stretch => "Stretch",
            FitMode::Original => "Original size",
        }
    }

    /// The size (sequence pixels) a picture of `native` pixels is drawn at in the frame.
    pub fn size(self, native: [u32; 2], seq: [u32; 2]) -> [f32; 2] {
        let (sw, sh) = (seq[0].max(1) as f32, seq[1].max(1) as f32);
        let [nw, nh] = native;
        if nw == 0 || nh == 0 {
            return [sw, sh];
        }
        let (nw, nh) = (nw as f32, nh as f32);
        match self {
            FitMode::Fit => {
                let s = (sw / nw).min(sh / nh);
                [nw * s, nh * s]
            }
            FitMode::Fill => {
                let s = (sw / nw).max(sh / nh);
                [nw * s, nh * s]
            }
            FitMode::Stretch => [sw, sh],
            FitMode::Original => [nw, nh],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Darken,
    Lighten,
    Difference,
}

impl BlendMode {
    pub const ALL: [BlendMode; 9] = [
        BlendMode::Normal,
        BlendMode::Add,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::Difference,
    ];
    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Add => "Add",
            BlendMode::Multiply => "Multiply",
            BlendMode::Screen => "Screen",
            BlendMode::Overlay => "Overlay",
            BlendMode::SoftLight => "Soft Light",
            BlendMode::Darken => "Darken",
            BlendMode::Lighten => "Lighten",
            BlendMode::Difference => "Difference",
        }
    }
}

/// Edges cut from the source picture, in percent of its size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Crop {
    pub left: Param,
    pub right: Param,
    pub top: Param,
    pub bottom: Param,
    /// Soft edge width in pixels.
    pub feather: Param,
}

impl Default for Crop {
    fn default() -> Self {
        Crop { left: 0.0.into(), right: 0.0.into(), top: 0.0.into(), bottom: 0.0.into(), feather: 0.0.into() }
    }
}

impl Crop {
    pub fn is_identity(&self) -> bool {
        [&self.left, &self.right, &self.top, &self.bottom].iter().all(|p| !p.is_animated() && p.value == 0.0)
    }
}

/// Primary color correction built into every video clip (Inspector "Color" and the
/// Color workspace).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorCorrect {
    pub enabled: bool,
    /// Stops.
    pub exposure: Param,
    /// -100..100.
    pub contrast: Param,
    pub highlights: Param,
    pub shadows: Param,
    /// Percent, 100 = unchanged.
    pub saturation: Param,
    pub vibrance: Param,
    /// -100 (cool) .. 100 (warm).
    pub temperature: Param,
    /// -100 (green) .. 100 (magenta).
    pub tint: Param,
    /// Color wheels: per-channel offsets, each -1..1 (0 = neutral).
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
}

impl Default for ColorCorrect {
    fn default() -> Self {
        ColorCorrect {
            enabled: true,
            exposure: 0.0.into(),
            contrast: 0.0.into(),
            highlights: 0.0.into(),
            shadows: 0.0.into(),
            saturation: 100.0.into(),
            vibrance: 0.0.into(),
            temperature: 0.0.into(),
            tint: 0.0.into(),
            lift: [0.0; 3],
            gamma: [0.0; 3],
            gain: [0.0; 3],
        }
    }
}

impl ColorCorrect {
    pub fn is_identity(&self) -> bool {
        *self == ColorCorrect { enabled: self.enabled, ..Default::default() } || !self.enabled
    }
}

/// An effect instance on a clip. `kind` names an effect in the effects catalog, and
/// `params` follow that effect's parameter list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub id: Id,
    pub kind: String,
    pub enabled: bool,
    pub params: Vec<Param>,
    /// Text setting, e.g. a LUT file path.
    #[serde(default)]
    pub text: String,
}

/// A transition at the start or end of a clip. Between two touching clips it is
/// centered on the cut; at a free edge it plays inside the clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: String,
    pub duration: Frame,
    #[serde(default)]
    pub params: Vec<f32>,
    /// How its progress runs over its length.
    #[serde(default)]
    pub pace: Pace,
}

/// How a transition speeds up and slows down on its way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// The same speed throughout.
    #[default]
    Steady,
    /// Slow at both ends, fast in the middle.
    Smooth,
    FastStart,
    FastEnd,
}

impl Pace {
    pub const ALL: [Pace; 4] = [Pace::Steady, Pace::Smooth, Pace::FastStart, Pace::FastEnd];

    pub fn label(self) -> &'static str {
        match self {
            Pace::Steady => "Steady",
            Pace::Smooth => "Smooth",
            Pace::FastStart => "Fast start",
            Pace::FastEnd => "Fast end",
        }
    }

    /// How far a transition is when `t` (0..1) of its time has passed.
    pub fn at(self, t: f32) -> f32 {
        match self {
            Pace::Steady => t,
            Pace::Smooth => t * t * t * (t * (t * 6.0 - 15.0) + 10.0),
            Pace::FastStart => 1.0 - (1.0 - t).powi(3),
            Pace::FastEnd => t.powi(3),
        }
    }
}

/// Result of stabilization analysis: per source frame, how far to shift the picture
/// (in fractions of the source width/height) to cancel shake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stabilize {
    pub enabled: bool,
    /// 1..100: how much camera motion is smoothed away.
    pub smoothness: f32,
    /// Extra zoom (percent) that hides the moving edges.
    pub zoom: f32,
    /// First source frame the analysis covers (in sequence frames).
    pub from: Frame,
    /// Raw measured camera path per frame (accumulated shift), fractions of the size.
    pub path: Vec<[f32; 2]>,
}

/// A volume keyframe (gain in dB) at a frame relative to the clip start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GainKey {
    pub at: Frame,
    pub db: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

fn hundred() -> f32 {
    100.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub name: String,
    pub source: ClipSource,
    /// Where the clip begins on the sequence.
    pub start: Frame,
    /// How long the clip lasts on the sequence.
    pub duration: Frame,
    /// First frame of the source that is used (in sequence frames).
    pub source_in: Frame,
    /// How far past `source_in` it begins, in parts of a source frame: where a cut in a
    /// slowed clip falls between two frames.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub source_part: f32,
    /// Playback speed in percent.
    #[serde(default = "hundred")]
    pub speed: f32,
    #[serde(default)]
    pub reverse: bool,
    /// A still: shows the frame at `source_in` for its whole length.
    #[serde(default)]
    pub freeze: bool,
    /// A disabled clip stays on the timeline but is not rendered.
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub fit: FitMode,
    #[serde(default)]
    pub crop: Crop,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default)]
    pub color: ColorCorrect,
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub trans_in: Option<Transition>,
    #[serde(default)]
    pub trans_out: Option<Transition>,
    #[serde(default)]
    pub stabilize: Option<Stabilize>,
    /// Clip volume in dB (audio).
    #[serde(default)]
    pub volume_db: f32,
    #[serde(default)]
    pub gain_keys: Vec<GainKey>,
    /// Clips sharing a link id (a video and its audio) are selected and moved together.
    #[serde(default)]
    pub link: Option<Id>,
    /// Pen-tool masks: when there are any, only the parts inside them are shown.
    #[serde(default)]
    pub masks: Vec<crate::shape::Mask>,
}

impl Clip {
    pub fn new(name: impl Into<String>, source: ClipSource, start: Frame, duration: Frame) -> Self {
        Clip {
            id: Id::new(),
            name: name.into(),
            source,
            start,
            duration,
            source_in: 0,
            source_part: 0.0,
            speed: 100.0,
            reverse: false,
            freeze: false,
            disabled: false,
            transform: Transform::default(),
            fit: FitMode::Fit,
            crop: Crop::default(),
            blend: BlendMode::Normal,
            color: ColorCorrect::default(),
            effects: Vec::new(),
            trans_in: None,
            trans_out: None,
            stabilize: None,
            volume_db: 0.0,
            gain_keys: Vec::new(),
            link: None,
            masks: Vec::new(),
        }
    }

    pub fn end(&self) -> Frame {
        self.start + self.duration
    }

    pub fn contains(&self, frame: Frame) -> bool {
        frame >= self.start && frame < self.end()
    }

    pub fn speed_factor(&self) -> f64 {
        (self.speed as f64 / 100.0).max(0.01)
    }

    /// Source frames consumed by `frames` of timeline at this clip's speed.
    pub fn source_frames(&self, frames: Frame) -> Frame {
        if self.freeze {
            return 0;
        }
        (frames as f64 * self.speed_factor()).round() as Frame
    }

    /// The source frame (sequence-rate units, fractional) shown at timeline time `t`.
    pub fn source_time(&self, t: f64) -> f64 {
        let from = self.source_in as f64 + self.source_part as f64;
        if self.freeze {
            return from;
        }
        let offset = t - self.start as f64;
        let sp = self.speed_factor();
        if self.reverse {
            from + ((self.duration as f64 - 1.0 - offset).max(0.0)) * sp
        } else {
            from + offset * sp
        }
    }

    /// Does this clip carry on exactly where `before`, which it touches, stops: the two halves
    /// of a clip that was split?
    pub fn continues(&self, before: &Clip) -> bool {
        before.end() == self.start
            && matches!((&before.source, &self.source), (ClipSource::Media(a), ClipSource::Media(b)) if a == b)
            && (before.speed, before.reverse, before.freeze) == (self.speed, self.reverse, self.freeze)
            && {
                // (Reversed clips stop at their start: compared a frame earlier.)
                let step = if self.freeze { 0.0 } else { self.speed_factor() * if self.reverse { -1.0 } else { 1.0 } };
                (before.source_time(before.end() as f64 - 1.0) + step - self.source_time(self.start as f64)).abs() < 0.01
            }
    }

    /// `source_in` and `source_part` for the part of this clip covering timeline `[a, b)`.
    /// May be negative if the range reaches before the start of the source.
    pub fn source_in_for(&self, a: Frame, b: Frame) -> (Frame, f32) {
        let frames = if self.freeze { 0 } else if self.reverse { self.end() - b } else { a - self.start };
        let at = self.source_in as f64 + self.source_part as f64 + frames as f64 * self.speed_factor();
        // To the nearest 1/10000, so that whole frames stay whole. Edges are dragged in
        // whole frames: a little before the start is the start.
        let at = (at * 1e4).round() / 1e4;
        let at = if (-0.5..0.0).contains(&at) { 0.0 } else { at };
        (at.floor() as Frame, (at - at.floor()) as f32)
    }

    /// How far the clip's edges can be dragged out before its source (`len` frames; none
    /// for pictures and graphics) runs out: earliest start, latest end.
    pub fn trim_limits(&self, len: Option<Frame>) -> (Frame, Frame) {
        let Some(len) = len.filter(|_| !self.freeze) else { return (0, Frame::MAX) };
        let room = |src: Frame| (src.max(0) as f64 / self.speed_factor()).floor() as Frame;
        let (before, after) = (room(self.source_in), room(len - self.source_out()));
        let (left, right) = if self.reverse { (after, before) } else { (before, after) };
        ((self.start - left).max(0), self.end() + right)
    }

    /// Last source frame used (exclusive), for checking against the media length.
    pub fn source_out(&self) -> Frame {
        self.source_in + self.source_frames(self.duration)
    }

    /// Every keyframeable parameter of the clip, read-only.
    pub fn params(&self) -> Vec<&Param> {
        let (t, c, k) = (&self.transform, &self.crop, &self.color);
        let mut v: Vec<&Param> = vec![
            &t.pos_x, &t.pos_y, &t.scale, &t.rotation, &t.opacity, &c.left, &c.right, &c.top, &c.bottom, &c.feather, &k.exposure, &k.contrast, &k.highlights,
            &k.shadows, &k.saturation, &k.vibrance, &k.temperature, &k.tint,
        ];
        for e in &self.effects {
            v.extend(e.params.iter());
        }
        v
    }

    /// Times (relative to the clip start) that have a keyframe on any of the clip's own
    /// properties, sorted, each once. Mask path keyframes are shown on mask rows instead.
    pub fn key_times(&self) -> Vec<Frame> {
        let mut t: Vec<Frame> = self.params().iter().flat_map(|p| p.keys.iter().map(|k| k.at)).collect();
        t.sort_unstable();
        t.dedup();
        t
    }

    /// Every keyframeable parameter of the clip.
    pub fn params_mut(&mut self) -> Vec<&mut Param> {
        let t = &mut self.transform;
        let c = &mut self.crop;
        let k = &mut self.color;
        let mut v: Vec<&mut Param> = vec![
            &mut t.pos_x,
            &mut t.pos_y,
            &mut t.scale,
            &mut t.rotation,
            &mut t.opacity,
            &mut c.left,
            &mut c.right,
            &mut c.top,
            &mut c.bottom,
            &mut c.feather,
            &mut k.exposure,
            &mut k.contrast,
            &mut k.highlights,
            &mut k.shadows,
            &mut k.saturation,
            &mut k.vibrance,
            &mut k.temperature,
            &mut k.tint,
        ];
        for e in &mut self.effects {
            v.extend(e.params.iter_mut());
        }
        v
    }

    /// Moves the keyframes at `from` to `to` (relative to the clip start): those of all its
    /// values, or the one of a mask's path. False if there are none.
    pub fn move_keys(&mut self, mask: Option<Id>, from: Frame, to: Frame) -> bool {
        match mask {
            Some(id) => self.masks.iter_mut().find(|m| m.id == id).is_some_and(|m| m.path.move_key(from, to)),
            None => self.params_mut().into_iter().fold(false, |any, p| p.move_key(from, to) || any),
        }
    }

    /// Moves every keyframe by `delta` frames (keyframes are relative to the clip start).
    pub fn shift_keys(&mut self, delta: Frame) {
        if delta == 0 {
            return;
        }
        for p in self.params_mut() {
            p.shift(delta);
        }
        for k in &mut self.gain_keys {
            k.at += delta;
        }
        for m in &mut self.masks {
            m.path.shift(delta);
        }
    }

    /// Scales every keyframe time (used when the sequence frame rate changes).
    pub fn scale_keys(&mut self, f: f64) {
        for p in self.params_mut() {
            for k in &mut p.keys {
                k.at = (k.at as f64 * f).round() as Frame;
            }
        }
        for m in &mut self.masks {
            m.path.scale_keys(f);
            if let Some(r) = &mut m.roto {
                r.scale(f);
            }
        }
        for k in &mut self.gain_keys {
            k.at = (k.at as f64 * f).round() as Frame;
        }
    }

    pub fn is_title(&self) -> bool {
        matches!(self.source, ClipSource::Title { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    pub kind: TrackKind,
    pub name: String,
    pub locked: bool,
    /// Visible for video tracks, not muted for audio tracks.
    pub enabled: bool,
    pub solo: bool,
    /// Label color of the track (header, lane and clips); `None` uses the default for
    /// its kind (see [`Track::color_rgb`]).
    #[serde(default)]
    pub color: Option<[u8; 3]>,
    /// Kept sorted by `start`, never overlapping.
    pub clips: Vec<Clip>,
}

impl Track {
    pub fn new(kind: TrackKind, name: impl Into<String>) -> Self {
        Track { id: Id::new(), kind, name: name.into(), locked: false, enabled: true, solo: false, color: None, clips: vec![] }
    }

    /// Default track colors: blue for video, pink for audio.
    pub const DEFAULT_VIDEO_COLOR: [u8; 3] = [59, 130, 246];
    pub const DEFAULT_AUDIO_COLOR: [u8; 3] = [236, 72, 153];

    /// The track's color, or the default for its kind.
    pub fn color_rgb(&self) -> [u8; 3] {
        self.color.unwrap_or(match self.kind {
            TrackKind::Video => Self::DEFAULT_VIDEO_COLOR,
            TrackKind::Audio => Self::DEFAULT_AUDIO_COLOR,
        })
    }

    pub fn clip_at(&self, frame: Frame) -> Option<&Clip> {
        self.clips.iter().find(|c| c.contains(frame))
    }

    /// The track's transitions and when they play. Between two touching clips a
    /// transition is centered on the cut (each clip runs on past it); at a free edge it
    /// plays inside the clip, from or to nothing.
    pub fn transitions(&self) -> impl Iterator<Item = TransitionSpan<'_>> {
        self.clips.iter().enumerate().flat_map(|(i, c)| {
            let prev = i.checked_sub(1).map(|i| &self.clips[i]).filter(|p| p.end() == c.start);
            let next = self.clips.get(i + 1).filter(|n| n.start == c.end());
            let first = c.trans_in.as_ref().or(prev.and_then(|p| p.trans_out.as_ref())).map(|transition| {
                let d = match prev {
                    Some(p) => transition.duration.min(2 * p.duration.min(c.duration)),
                    None => transition.duration.min(c.duration),
                }
                .max(1);
                let start = if prev.is_some() { c.start - d / 2 } else { c.start };
                TransitionSpan { start, end: start + d, from: prev, to: Some(c), transition }
            });
            let last = c.trans_out.as_ref().filter(|_| next.is_none()).map(|transition| {
                let d = transition.duration.clamp(1, c.duration.max(1));
                TransitionSpan { start: c.end() - d, end: c.end(), from: Some(c), to: None, transition }
            });
            [first, last].into_iter().flatten()
        })
    }

    /// The clip before `clip`, if they touch.
    pub fn before(&self, clip: Id) -> Option<&Clip> {
        let i = self.clips.iter().position(|c| c.id == clip)?;
        self.clips[..i].last().filter(|p| p.end() == self.clips[i].start)
    }

    /// What the track shows at `frame`: a clip, or a transition.
    pub fn shown_at(&self, frame: Frame) -> Option<Shown<'_>> {
        if let Some(s) = self.transitions().find(|s| (s.start..s.end).contains(&frame)) {
            let t = (frame - s.start + 1) as f32 / (s.end - s.start + 1) as f32;
            return Some(Shown::Transition { from: s.from, to: s.to, transition: s.transition, t: s.transition.pace.at(t) });
        }
        self.clip_at(frame).map(Shown::Clip)
    }

    /// True if `[start, start+duration)` is free, ignoring the clip `except`.
    pub fn is_free(&self, start: Frame, duration: Frame, except: Option<Id>) -> bool {
        self.clips
            .iter()
            .filter(|c| Some(c.id) != except)
            .all(|c| start + duration <= c.start || start >= c.end())
    }

    pub(crate) fn sort(&mut self) {
        self.clips.sort_by_key(|c| c.start);
    }
}

/// When a transition plays, and between what (`None` = nothing: a fade in or out).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionSpan<'a> {
    pub start: Frame,
    pub end: Frame,
    pub from: Option<&'a Clip>,
    pub to: Option<&'a Clip>,
    pub transition: &'a Transition,
}

/// What a track shows at one moment (see [`Track::shown_at`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shown<'a> {
    Clip(&'a Clip),
    /// Part way (`t`, 0..1) from one clip to the next, or from or to nothing.
    Transition { from: Option<&'a Clip>, to: Option<&'a Clip>, transition: &'a Transition, t: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub at: Frame,
    pub name: String,
    pub color: [u8; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: Id,
    pub name: String,
    pub rate: FrameRate,
    pub width: u32,
    pub height: u32,
    pub sample_rate: u32,
    /// Video tracks first (V1 at index 0), then audio tracks.
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub in_point: Option<Frame>,
    #[serde(default)]
    pub out_point: Option<Frame>,
    /// Editing sequence (Video Edit) or frame-by-frame animation (Animation workspace).
    #[serde(default)]
    pub kind: SeqKind,
    /// Frame-by-frame drawing (or picture); empty for an edit.
    #[serde(default)]
    pub drawing: crate::drawing::Drawing,
}

/// What a sequence is for. Each workspace works on its own sequence, so an animation runs
/// on its own playhead, frame rate, sound and undo history, apart from the video edit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeqKind {
    #[default]
    Edit,
    Animation,
    /// One picture (the Image workspace): drawn like an animation with a single frame.
    Image,
    /// A character drawn from several sides, with bones ([`crate::character`]). It opens in
    /// the Animation workspace. A project can have any number.
    Character,
}

impl SeqKind {
    /// Made of drawings on layers rather than clips on tracks.
    pub fn is_drawing(self) -> bool {
        self != SeqKind::Edit
    }
}

impl Sequence {
    pub fn new(name: impl Into<String>, rate: FrameRate) -> Self {
        Sequence {
            id: Id::new(),
            name: name.into(),
            rate,
            width: 1920,
            height: 1080,
            sample_rate: 48_000,
            tracks: vec![],
            markers: vec![],
            in_point: None,
            out_point: None,
            kind: SeqKind::Edit,
            drawing: Default::default(),
        }
    }

    /// A new editing sequence: three video tracks and no audio tracks (audio tracks are
    /// added when audio is put on the timeline).
    pub fn with_video_tracks(name: impl Into<String>, rate: FrameRate) -> Self {
        let mut s = Sequence::new(name, rate);
        for n in ["V1", "V2", "V3"] {
            s.tracks.push(Track::new(TrackKind::Video, n));
        }
        s.renumber_tracks();
        s
    }

    /// A frame-by-frame animation: one empty frame and one layer, no tracks (an audio
    /// track is added when sound is).
    pub fn animation(name: impl Into<String>, rate: FrameRate, width: u32, height: u32) -> Self {
        let mut s = Sequence::new(name, rate);
        s.kind = SeqKind::Animation;
        s.width = width;
        s.height = height;
        s.drawing = crate::drawing::Drawing::starter();
        s
    }

    /// A character: an empty page for each of `views` sides (and looking up and down).
    pub fn character(name: impl Into<String>, rate: FrameRate, width: u32, height: u32, kind: crate::character::Template, views: usize, up_down: bool) -> Self {
        Sequence { kind: SeqKind::Character, width, height, drawing: crate::character::Character::starter(kind, views, up_down), ..Sequence::new(name, rate) }
    }

    /// A picture of the Image workspace. Nothing is on it until one is opened or begun
    /// (see [`crate::Drawing::is_started`]).
    pub fn image(name: impl Into<String>, width: u32, height: u32) -> Self {
        Sequence { kind: SeqKind::Image, width, height, ..Sequence::new(name, FrameRate::FPS_30) }
    }

    /// A sequence with three video and three audio tracks (handy in tests).
    pub fn with_default_tracks(name: impl Into<String>, rate: FrameRate) -> Self {
        let mut s = Sequence::new(name, rate);
        for n in ["V1", "V2", "V3"] {
            s.tracks.push(Track::new(TrackKind::Video, n));
        }
        for n in ["A1", "A2", "A3"] {
            s.tracks.push(Track::new(TrackKind::Audio, n));
        }
        s.renumber_tracks();
        s
    }

    /// Last frame covered by any clip, or by the frame-by-frame drawing.
    pub fn duration(&self) -> Frame {
        self.tracks.iter().flat_map(|t| t.clips.iter()).map(Clip::end).max().unwrap_or(0).max(self.drawing.character.as_ref().map_or_else(|| self.drawing.len(), |c| c.length))
    }

    pub fn track(&self, id: Id) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: Id) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    /// Finds a clip and the track holding it.
    pub fn find_clip(&self, clip: Id) -> Option<(&Track, &Clip)> {
        self.tracks.iter().find_map(|t| t.clips.iter().find(|c| c.id == clip).map(|c| (t, c)))
    }

    pub fn tracks_of(&self, kind: TrackKind) -> impl Iterator<Item = &Track> {
        self.tracks.iter().filter(move |t| t.kind == kind)
    }

    /// Clips sharing `clip`'s link group, including itself.
    pub fn linked(&self, clip: Id) -> Vec<Id> {
        let Some((_, c)) = self.find_clip(clip) else { return vec![] };
        match c.link {
            None => vec![clip],
            Some(l) => self.tracks.iter().flat_map(|t| &t.clips).filter(|o| o.link == Some(l)).map(|o| o.id).collect(),
        }
    }

    /// Range to play/export: In/Out points if set, otherwise the whole sequence.
    pub fn work_range(&self) -> (Frame, Frame) {
        let end = self.duration();
        let a = self.in_point.unwrap_or(0).clamp(0, end);
        let b = self.out_point.map(|o| o + 1).unwrap_or(end).clamp(a, end.max(a));
        (a, b)
    }

    /// Gives tracks with default names ("V3", "A1") the name of their position. Video
    /// tracks count from the top row, which is the top layer (V1 covers V2), so from the
    /// last stored video track; audio tracks count downwards from A1. Custom names stay.
    pub fn renumber_tracks(&mut self) {
        for (kind, letter) in [(TrackKind::Video, 'V'), (TrackKind::Audio, 'A')] {
            let mut tracks: Vec<&mut Track> = self.tracks.iter_mut().filter(|t| t.kind == kind).collect();
            if kind == TrackKind::Video {
                tracks.reverse();
            }
            for (n, t) in tracks.into_iter().enumerate() {
                let default_name = t.name.strip_prefix(letter).is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()));
                if default_name {
                    t.name = format!("{letter}{}", n + 1);
                }
            }
        }
    }

    /// Next name for a new track of `kind`, e.g. "V4".
    pub fn next_track_name(&self, kind: TrackKind) -> String {
        let p = if kind == TrackKind::Video { 'V' } else { 'A' };
        let mut n = self.tracks_of(kind).count() + 1;
        while self.tracks.iter().any(|t| t.name == format!("{p}{n}")) {
            n += 1;
        }
        format!("{p}{n}")
    }
}

/// What a project is mainly for. Every kind can do everything; the kind only picks the
/// workspace the project opens in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProjectKind {
    /// Files saved while there was a "General" kind open as Video.
    #[default]
    #[serde(alias = "General")]
    Video,
    Audio,
    Image,
    /// One picture: the Animation workspace without its frame bar.
    Drawing,
    Animation,
    Converter,
    Compressor,
}

impl ProjectKind {
    pub const ALL: [ProjectKind; 7] = [
        ProjectKind::Video,
        ProjectKind::Audio,
        ProjectKind::Image,
        ProjectKind::Drawing,
        ProjectKind::Animation,
        ProjectKind::Converter,
        ProjectKind::Compressor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ProjectKind::Video => "Video",
            ProjectKind::Audio => "Audio",
            ProjectKind::Image => "Image",
            ProjectKind::Drawing => "Drawing",
            ProjectKind::Animation => "Animation",
            ProjectKind::Converter => "Converter",
            ProjectKind::Compressor => "Compressor",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    /// Picks the workspace the project opens in. Older project files without it are Video.
    #[serde(default)]
    pub kind: ProjectKind,
    /// Every media folder, as a path ("Footage", "Footage/Interviews"). See `folders`.
    pub bins: Vec<String>,
    pub media: Vec<MediaItem>,
    pub sequences: Vec<Sequence>,
    /// The Audio Edit workspace's tracks.
    #[serde(default, skip_serializing_if = "crate::sound::SoundEdit::untouched")]
    pub sound: crate::sound::SoundEdit,
    /// How the Media panel was left, so the project opens the same way for anyone.
    #[serde(default)]
    pub view: ProjectView,
    /// Media deleted since the project was opened, for undo (see [`crate::media_use`]).
    #[serde(skip)]
    pub deleted_media: Vec<MediaItem>,
}

/// The Media panel as it was when the project was saved.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectView {
    /// Folder that was open ("" = project root).
    pub open_folder: String,
    /// Folders expanded in the folder tree.
    pub expanded_folders: Vec<String>,
    /// The Animation workspace's tool, color and layer.
    #[serde(default)]
    pub draw: crate::drawing::DrawState,
}

impl Project {
    /// The frame-by-frame animation's sequence, if the project has one.
    pub fn animation_index(&self) -> Option<usize> {
        self.sequences.iter().position(|s| s.kind == SeqKind::Animation)
    }

    /// The characters' sequences.
    pub fn characters(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.sequences.len()).filter(|i| self.sequences[*i].kind == SeqKind::Character)
    }

    /// Adds a character with the animation's size and frame rate, under a name of its own.
    pub fn add_character(&mut self, name: &str, kind: crate::character::Template, views: usize, up_down: bool) -> usize {
        let from = self.animation_index().or(self.edit_index()).or((!self.sequences.is_empty()).then_some(0));
        let (rate, w, h) = from.map(|i| &self.sequences[i]).map_or((FrameRate::FPS_30, 1920, 1080), |s| (s.rate, s.width, s.height));
        let base = if name.trim().is_empty() { "Character" } else { name.trim() };
        let taken = |n: &str| self.sequences.iter().any(|s| s.name.eq_ignore_ascii_case(n));
        let name = if taken(base) { (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap() } else { base.to_string() };
        self.sequences.push(Sequence::character(name, rate, w, h, kind, views, up_down));
        self.sequences.len() - 1
    }

    /// The Image workspace's picture, if the project has one.
    ///
    /// Pictures and pixel art have a canvas each ([`Project::ensure_canvas`]): this is the
    /// one used last.
    pub fn image_index(&self) -> Option<usize> {
        self.canvas_index(self.view.draw.pixels).or_else(|| self.canvas_index(!self.view.draw.pixels))
    }

    fn canvas_index(&self, pixels: bool) -> Option<usize> {
        self.sequences.iter().position(|s| s.kind == SeqKind::Image && s.drawing.pixel_art == pixels)
    }

    /// The canvas for pictures or, with `pixels`, the one for pixel art, made if missing.
    /// They are apart so that going from one to the other leaves both as they are. A new
    /// one for pixel art is 64 × 64 and blank; one for pictures isn't begun yet.
    pub fn ensure_canvas(&mut self, pixels: bool) -> usize {
        self.view.draw.pixels = pixels;
        self.canvas_index(pixels).unwrap_or_else(|| {
            let mut s = if pixels { Sequence::image("Pixel Art", 64, 64) } else { Sequence::image("Image", 1920, 1080) };
            if pixels {
                s.drawing = crate::Drawing { background: crate::backdrop::Background::Clear, pixel_art: true, ..crate::Drawing::starter() };
                s.drawing.onion.on = false;
            }
            self.sequences.push(s);
            self.sequences.len() - 1
        })
    }

    /// The Image workspace's picture, made (not begun yet) if missing.
    pub fn ensure_image(&mut self) -> usize {
        self.image_index().unwrap_or_else(|| {
            self.sequences.push(Sequence::image("Image", 1920, 1080));
            self.sequences.len() - 1
        })
    }

    /// The video edit's sequence, if the project has one.
    pub fn edit_index(&self) -> Option<usize> {
        self.sequences.iter().position(|s| s.kind == SeqKind::Edit)
    }

    /// The animation's sequence, made (same size and frame rate as the edit) if missing.
    pub fn ensure_animation(&mut self) -> usize {
        if let Some(i) = self.animation_index() {
            return i;
        }
        let (rate, w, h) = self.sequences.first().map(|s| (s.rate, s.width, s.height)).unwrap_or((FrameRate::FPS_30, 1920, 1080));
        self.sequences.push(Sequence::animation("Animation", rate, w, h));
        self.sequences.len() - 1
    }

    /// The edit's sequence, made (same size and frame rate as the animation) if missing.
    pub fn ensure_edit(&mut self) -> usize {
        if let Some(i) = self.edit_index() {
            return i;
        }
        let (rate, w, h) = self.sequences.first().map(|s| (s.rate, s.width, s.height)).unwrap_or((FrameRate::FPS_30, 1920, 1080));
        let mut s = Sequence::with_video_tracks("Sequence 01", rate);
        (s.width, s.height) = (w, h);
        self.sequences.push(s);
        self.sequences.len() - 1
    }

    pub fn new(name: impl Into<String>) -> Self {
        Project {
            name: name.into(),
            kind: ProjectKind::Video,
            // Folders are made by the user; a new project starts with none.
            bins: vec![],
            media: vec![],
            sequences: vec![Sequence::with_video_tracks("Sequence 01", FrameRate::FPS_30)],
            sound: Default::default(),
            view: ProjectView::default(),
            deleted_media: vec![],
        }
    }

    pub fn media(&self, id: Id) -> Option<&MediaItem> {
        self.media.iter().find(|m| m.id == id)
    }

    pub fn media_mut(&mut self, id: Id) -> Option<&mut MediaItem> {
        self.media.iter_mut().find(|m| m.id == id)
    }

    pub fn touch(&mut self, media: Id) {
        let next = self.media.iter().map(|m| m.last_used).max().unwrap_or(0) + 1;
        if let Some(m) = self.media_mut(media) {
            m.last_used = next;
        }
    }

    pub fn to_ron(&self) -> Result<String, ron::Error> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
    }

    pub fn from_ron(s: &str) -> Result<Self, ron::error::SpannedError> {
        let mut p: Project = ron::from_str(s)?;
        p.upgrade();
        Ok(p)
    }

    /// Brings settings saved by older versions up to date (see [`Clip::upgrade_title_shadow`]).
    pub fn upgrade(&mut self) {
        for c in self.sequences.iter_mut().flat_map(|s| s.tracks.iter_mut()).flat_map(|t| t.clips.iter_mut()) {
            c.upgrade_title_shadow();
        }
    }
}

/// Id of the Drop Shadow effect: the one way to give any clip a shadow. Its params are
/// [Distance px, Angle °, Radius px, Intensity %, Red, Green, Blue] (sizes in px of a
/// 1080-line frame; angle 135 = down-right).
pub const DROP_SHADOW: &str = "drop_shadow";

/// Id of the Smooth Slow-Mo effect: a clip slower than 100 % shows new pictures between its
/// source frames instead of repeating them. Its one param is how: see [`Smooth`].
pub const SMOOTH_SLOWMO: &str = "smooth_slowmo";

/// How Smooth Slow-Mo makes the pictures between two source frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Smooth {
    /// Follows how things move.
    Motion,
    /// Mixes both frames: lighter, but moving things look double.
    Blend,
}

impl Smooth {
    pub const ALL: [Smooth; 2] = [Smooth::Motion, Smooth::Blend];

    pub fn name(self) -> &'static str {
        match self {
            Smooth::Motion => "Motion",
            Smooth::Blend => "Blend",
        }
    }
}

impl Clip {
    /// The Smooth Slow-Mo effect's setting, if it is there and on.
    pub fn smooth(&self) -> Option<Smooth> {
        let e = self.effects.iter().find(|e| e.enabled && e.kind == SMOOTH_SLOWMO)?;
        Some(if e.params.first().is_some_and(|p| p.value >= 0.5) { Smooth::Blend } else { Smooth::Motion })
    }

    /// Adds, changes or removes the Smooth Slow-Mo effect.
    pub fn set_smooth(&mut self, how: Option<Smooth>) {
        let at = self.effects.iter().position(|e| e.kind == SMOOTH_SLOWMO);
        let Some(how) = how else {
            self.effects.retain(|e| e.kind != SMOOTH_SLOWMO);
            return;
        };
        let params = vec![Param::new(how as u8 as f32)];
        match at {
            Some(i) => (self.effects[i].enabled, self.effects[i].params) = (true, params),
            None => self.effects.push(Effect { id: Id::new(), kind: SMOOTH_SLOWMO.into(), enabled: true, params, text: String::new() }),
        }
    }

    /// For a clip with Smooth Slow-Mo that plays slowly: what its picture is made from
    /// `at` source time (see [`Clip::source_time`]): the rate of a video of `fps` frames a
    /// second, the frame counted at it, and the part (0..1) of the way to the next.
    /// Counted in the video's own frames, as it may have more (60) than the sequence.
    pub fn between_frames(&self, at: f64, seq: FrameRate, fps: f64) -> Option<(Smooth, FrameRate, i64, f32)> {
        let how = self.smooth().filter(|_| self.speed < 100.0 || (self.freeze && self.source_part > 0.0))?;
        let own = FrameRate::of_video(fps).unwrap_or(seq);
        let at = (at.max(0.0) * own.as_f64() / seq.as_f64() * 1e4).round() / 1e4;
        Some((how, own, at.floor() as i64, (at - at.floor()) as f32))
    }
}

/// The normal map an Advance Lighting effect uses, kept as the effect's text: the id of a
/// picture or video of the project, and for a map Halos made also which quality it is and
/// where in the clip's source it begins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightMap {
    pub media: Id,
    /// The quality (1 High, 2 Detailed) it was made for; none for one the user picked.
    pub made: Option<u8>,
    /// Seconds into the clip's source where the map's first frame belongs.
    pub start: f64,
}

impl LightMap {
    pub fn text(&self) -> String {
        match self.made {
            Some(q) => format!("{} {q} {}", self.media.0, self.start),
            None => self.media.0.to_string(),
        }
    }

    /// Is it used when the effect's quality is `quality`? One the user picked always is.
    pub fn suits(&self, quality: f32) -> bool {
        self.made.is_none_or(|q| q as f32 == quality.round())
    }
}

/// Reads an Advance Lighting effect's text. Nothing (the surface then comes from the
/// picture itself) when it names no media, or one that is gone or is only sound.
pub fn light_map(project: &Project, text: &str) -> Option<LightMap> {
    let mut parts = text.split_whitespace();
    let id = Id(Uuid::parse_str(parts.next()?).ok()?);
    let made = parts.next().and_then(|q| q.parse().ok());
    let start = parts.next().and_then(|s| s.parse().ok()).filter(|s: &f64| s.is_finite()).unwrap_or(0.0);
    project.media(id).filter(|m| m.kind != MediaKind::Audio).map(|m| LightMap { media: m.id, made, start })
}

impl Clip {
    /// Titles once kept their shadow in the title style; it is now the Drop Shadow
    /// effect. Turns a style shadow that is on into an effect that draws the same, and
    /// switches the style's off. True if the clip changed.
    pub fn upgrade_title_shadow(&mut self) -> bool {
        let ClipSource::Title { style, .. } = &mut self.source else { return false };
        if !style.shadow {
            return false;
        }
        style.shadow = false;
        if !self.effects.iter().any(|e| e.kind == DROP_SHADOW) {
            let c = style.shadow_color;
            let vals = [style.shadow_distance * std::f32::consts::SQRT_2, 135.0, style.shadow_blur * 0.5, c[3] as f32 / 2.55, c[0] as f32, c[1] as f32, c[2] as f32];
            self.effects.push(Effect { id: Id::new(), kind: DROP_SHADOW.into(), enabled: true, params: vals.map(Param::new).to_vec(), text: String::new() });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_box_is_a_shape_fill() {
        let mut t = TitleStyle { background: true, background_padding: 20.0, ..Default::default() };
        let s = t.background_shape(300.0, 80.0);
        assert!(s.fill && !s.stroke);
        assert_eq!((s.width, s.height, s.corner_radius), (300.0, 80.0, 10.0));
        // Rounding never exceeds half the box; set rounding is used.
        t.background_radius = Some(500.0);
        assert_eq!(t.background_shape(300.0, 80.0).corner_radius, 40.0);
        // Edits to the shape's fill come back to the title.
        let mut s = t.background_shape(300.0, 80.0);
        s.fill_kind = crate::shape::FillKind::Linear;
        s.fill_color2 = [1, 2, 3, 255];
        s.gradient_angle = 90.0;
        t.set_background_fill(&s);
        assert_eq!((t.background_fill, t.background_color2, t.background_angle), (crate::shape::FillKind::Linear, [1, 2, 3, 255], 90.0));
        // Old files without the new settings still load.
        let old = r#"(font:"Segoe UI",size:96.0,color:(255,255,255,255),bold:true,italic:false,align:Center,line_spacing:1.15,outline:0.0,outline_color:(0,0,0,255),shadow:false,shadow_color:(0,0,0,160),shadow_distance:4.0,shadow_blur:6.0,background:true,background_color:(0,0,0,170),background_padding:24.0,anim_in:Fade,anim_out:Fade,anim_frames:15)"#;
        let back: TitleStyle = ron::from_str(old).unwrap();
        assert_eq!(back.background_fill, crate::shape::FillKind::Solid);
        assert_eq!(back.background_radius, None);
    }

    #[test]
    fn old_title_shadows_become_drop_shadow_effects() {
        let style = TitleStyle { shadow: true, shadow_distance: 4.0, shadow_blur: 6.0, shadow_color: [10, 20, 30, 153], ..Default::default() };
        let mut c = Clip::new("T", ClipSource::Title { text: "Hi".into(), style }, 0, 30);
        assert!(c.upgrade_title_shadow());
        let ClipSource::Title { style, .. } = &c.source else { unreachable!() };
        assert!(!style.shadow);
        let fx = &c.effects[0];
        assert_eq!(fx.kind, DROP_SHADOW);
        let v: Vec<f32> = fx.params.iter().map(|p| p.value).collect();
        assert!((v[0] - 4.0 * std::f32::consts::SQRT_2).abs() < 1e-4);
        assert_eq!(&v[1..], &[135.0, 3.0, 60.0, 10.0, 20.0, 30.0]);
        // Once is enough; a shadowless title is left alone.
        assert!(!c.upgrade_title_shadow());
        assert_eq!(c.effects.len(), 1);
        assert!(!TitleStyle::default().shadow);
    }

    #[test]
    fn title_animations_start_hidden_and_settle() {
        let mut st = TitleStyle { anim_frames: 10, ..Default::default() };
        let f = |st: &TitleStyle, rel: f32| st.anim_state(rel, 100.0);
        // Fade: transparent at the ends, opaque in the middle.
        assert_eq!(f(&st, 0.0).alpha, 0.0);
        assert_eq!(f(&st, 50.0), TitleAnimState::default());
        assert!(f(&st, 99.0).alpha < 0.2);
        // Slide up: starts below and moves up into place; leaves upward.
        st.anim_in = TitleAnim::SlideUp;
        st.anim_out = TitleAnim::SlideUp;
        assert!(f(&st, 0.0).offset[1] > 80.0);
        assert!(f(&st, 99.0).offset[1] < -40.0);
        // Pop overshoots past full size before settling.
        st.anim_in = TitleAnim::Pop;
        assert!((1..10).any(|r| f(&st, r as f32).scale > 1.01));
        assert!(f(&st, 0.0).scale < 0.5);
        // Typewriter reveals the characters.
        st.anim_in = TitleAnim::Typewriter;
        assert_eq!(f(&st, 0.0).reveal, 0.0);
        assert!((f(&st, 5.0).reveal - 0.5).abs() < 1e-6);
        // A short clip splits its time between in and out.
        st.anim_in = TitleAnim::Fade;
        assert!(st.anim_state(5.0, 10.0).alpha > 0.99);
    }
}
