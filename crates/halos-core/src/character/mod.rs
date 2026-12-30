//! Characters: 2D drawings of the same thing from several sides, turned and posed like a
//! rigged 3D figure.
//!
//! A character is a sequence of its own ([`crate::SeqKind::Character`]). Its drawing's
//! frames are the *pages*, one per side ([`View`]), and its layers are the *parts* (Head,
//! Left Arm...), so every page has the same parts and each part is drawn once per page.
//! On top of that come [`Bone`]s, placed on every page, and [`Track`]s of keyframes.
//!
//! - [`rig`]: where the bones are on each page and in space, and what a pose does to them.
//! - [`puppet`]: bends the drawings to a pose and paints them (app, export and AI alike).
//! - [`recolor`]: one color change for every page of a part.
//! - [`motion`]: ready-made movements, poses and talking.

pub mod motion;
pub mod ops;
pub mod puppet;
pub mod recolor;
pub mod rig;
pub mod sample;

use serde::{Deserialize, Serialize};

use crate::anim::Param;
use crate::drawing::{DrawFrame, DrawLayer, Drawing};
use crate::{Frame, Id};

pub use puppet::Puppet;
pub use rig::{Pose, Posed};

/// Sides a character can be drawn from.
pub const VIEW_COUNTS: [usize; 6] = [1, 2, 3, 4, 5, 8];
pub const MAX_LENGTH: Frame = 36_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Character {
    pub kind: Template,
    /// The pages, in drawing order.
    pub views: Vec<View>,
    /// The other side is the same, mirrored (left parts stand in for right ones).
    pub mirror: bool,
    /// What each layer is. A layer without an entry goes by its name.
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Parents come before their children.
    #[serde(default)]
    pub bones: Vec<Bone>,
    /// Left and right parts of the same name change color together.
    #[serde(default = "yes")]
    pub pair_colors: bool,
    /// A color changed on one page changes on all.
    #[serde(default = "yes")]
    pub link_colors: bool,
    /// Animation length, frames.
    pub length: Frame,
    /// Each pose holds this many frames (2 = "on twos").
    #[serde(default = "one")]
    pub step: u32,
    #[serde(default)]
    pub auto_blink: bool,
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Poses kept by the user.
    #[serde(default)]
    pub poses: Vec<SavedPose>,
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

/// One page: the character seen from `yaw` degrees around (0 front, 90 facing right, 180
/// back) and `pitch` (above 0: its face tilted up).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub frame: Id,
    pub yaw: f32,
    #[serde(default)]
    pub pitch: f32,
}

impl View {
    pub fn name(&self) -> String {
        view_name(self.yaw, self.pitch)
    }
}

pub fn view_name(yaw: f32, pitch: f32) -> String {
    if pitch > 1.0 {
        return "Up".into();
    }
    if pitch < -1.0 {
        return "Down".into();
    }
    match yaw.rem_euclid(360.0).round() as i32 {
        0 => "Front".into(),
        45 => "¾".into(),
        90 => "Side".into(),
        135 => "¾ Back".into(),
        180 => "Back".into(),
        225 => "¾ Back Left".into(),
        270 => "Left Side".into(),
        315 => "¾ Left".into(),
        a => format!("{a}°"),
    }
}

/// The angles of `n` pages.
pub fn view_angles(n: usize) -> Vec<f32> {
    match n {
        0 | 1 => vec![0.0],
        2 => vec![0.0, 90.0],
        3 => vec![0.0, 45.0, 90.0],
        4 => vec![0.0, 90.0, 180.0, 270.0],
        5 => vec![0.0, 45.0, 90.0, 135.0, 180.0],
        _ => (0..8).map(|i| i as f32 * 45.0).collect(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    #[default]
    Person,
    Face,
    Animal,
    Object,
    Blank,
}

impl Template {
    pub const ALL: [Template; 5] = [Template::Person, Template::Face, Template::Animal, Template::Object, Template::Blank];
    pub fn name(self) -> &'static str {
        ["person", "face", "animal", "object", "blank"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Person", "Face", "Animal", "Object", "Blank"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Template> {
        Self::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }

    /// Its parts, top first.
    pub fn layers(self) -> &'static [&'static str] {
        match self {
            Template::Person => &["Hair", "Left Brow", "Right Brow", "Left Iris", "Right Iris", "Left Eye", "Right Eye", "Mouth", "Head", "Left Hand", "Left Arm", "Right Hand", "Right Arm", "Body", "Left Foot", "Left Leg", "Right Foot", "Right Leg", "Back Hair"],
            Template::Face => &["Hair", "Left Brow", "Right Brow", "Left Iris", "Right Iris", "Left Eye", "Right Eye", "Nose", "Mouth", "Head", "Left Ear", "Right Ear", "Back Hair"],
            Template::Animal => &["Left Iris", "Right Iris", "Left Eye", "Right Eye", "Mouth", "Head", "Right Front Leg", "Right Back Leg", "Body", "Left Front Leg", "Left Back Leg", "Tail"],
            Template::Object | Template::Blank => &["Body"],
        }
    }

    /// Its bones: name, parent, and the part that shows where it is with the stretch of
    /// that part it covers.
    fn bones(self) -> &'static [(&'static str, &'static str, &'static str, f32, f32)] {
        match self {
            Template::Person => &[
                ("Hips", "", "Body", 0.92, 0.5),
                ("Chest", "Hips", "Body", 0.5, 0.04),
                ("Head", "Chest", "Head", 0.96, 0.0),
                ("Left Upper Arm", "Chest", "Left Arm", 0.0, 0.5),
                ("Left Forearm", "Left Upper Arm", "Left Arm", 0.5, 1.0),
                ("Left Hand", "Left Forearm", "Left Hand", 0.0, 1.0),
                ("Right Upper Arm", "Chest", "Right Arm", 0.0, 0.5),
                ("Right Forearm", "Right Upper Arm", "Right Arm", 0.5, 1.0),
                ("Right Hand", "Right Forearm", "Right Hand", 0.0, 1.0),
                ("Left Thigh", "Hips", "Left Leg", 0.0, 0.5),
                ("Left Shin", "Left Thigh", "Left Leg", 0.5, 1.0),
                ("Left Foot", "Left Shin", "Left Foot", 0.0, 1.0),
                ("Right Thigh", "Hips", "Right Leg", 0.0, 0.5),
                ("Right Shin", "Right Thigh", "Right Leg", 0.5, 1.0),
                ("Right Foot", "Right Shin", "Right Foot", 0.0, 1.0),
            ],
            Template::Face => &[("Head", "", "Head", 0.96, 0.0)],
            Template::Animal => &[
                ("Body", "", "Body", 0.9, 0.1),
                ("Head", "Body", "Head", 0.9, 0.0),
                ("Left Front Leg", "Body", "Left Front Leg", 0.0, 0.5),
                ("Left Front Foot", "Left Front Leg", "Left Front Leg", 0.5, 1.0),
                ("Right Front Leg", "Body", "Right Front Leg", 0.0, 0.5),
                ("Right Front Foot", "Right Front Leg", "Right Front Leg", 0.5, 1.0),
                ("Left Back Leg", "Body", "Left Back Leg", 0.0, 0.5),
                ("Left Back Foot", "Left Back Leg", "Left Back Leg", 0.5, 1.0),
                ("Right Back Leg", "Body", "Right Back Leg", 0.0, 0.5),
                ("Right Back Foot", "Right Back Leg", "Right Back Leg", 0.5, 1.0),
                ("Tail", "Body", "Tail", 0.0, 1.0),
            ],
            Template::Object | Template::Blank => &[("Body", "", "Body", 1.0, 0.0)],
        }
    }
}

/// What a layer is on the character.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub layer: Id,
    /// The bones it bends with, from the body outward (one: it moves as a whole).
    pub bones: Vec<Id>,
    pub role: Role,
    /// Swings after the movement: 0 stiff, 100 very loose.
    #[serde(default)]
    pub loose: f32,
    /// Pages where it goes over or under the rest whatever its depth: above 0 over.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<(Id, i8)>,
    /// Its own color on these pages: linked color changes skip them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own_color: Vec<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The head or the body: a round thing seen whole.
    #[default]
    Solid,
    /// An arm or a leg: a tube along its bones.
    Limb,
    /// Something on the face: goes around with the head and is gone on pages without it.
    Face,
    /// The white of an eye. Blinks, and holds the iris.
    Eye,
    /// Slides around in the eye of its side.
    Iris,
    Brow,
    Mouth,
    /// A mouth shape used in place of Mouth while talking.
    MouthOpen,
    MouthWide,
    MouthRound,
    MouthClosed,
    MouthTeeth,
    /// Hair behind the head: in front of it when seen from the back.
    Behind,
}

impl Role {
    pub const ALL: [Role; 13] = [Role::Solid, Role::Limb, Role::Face, Role::Eye, Role::Iris, Role::Brow, Role::Mouth, Role::MouthOpen, Role::MouthWide, Role::MouthRound, Role::MouthClosed, Role::MouthTeeth, Role::Behind];
    pub fn name(self) -> &'static str {
        ["solid", "limb", "face", "eye", "iris", "brow", "mouth", "mouth_open", "mouth_wide", "mouth_round", "mouth_closed", "mouth_teeth", "behind"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Solid", "Arm or Leg", "On the Face", "Eye", "Iris", "Brow", "Mouth", "Mouth: Open", "Mouth: Wide", "Mouth: Round", "Mouth: Closed", "Mouth: Teeth", "Behind the Head"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Role> {
        Self::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }

    /// Gone on pages where it isn't drawn (others show their nearest page).
    pub fn is_face(self) -> bool {
        !matches!(self, Role::Solid | Role::Limb | Role::Behind)
    }

    pub fn mouth_shape(self) -> Option<usize> {
        [Role::Mouth, Role::MouthOpen, Role::MouthWide, Role::MouthRound, Role::MouthClosed, Role::MouthTeeth].iter().position(|r| *r == self)
    }

    /// What a layer called `name` is.
    pub fn guess(name: &str) -> Role {
        let n = name.to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
        if has(&["mouth", "lips"]) {
            return if has(&["open"]) {
                Role::MouthOpen
            } else if has(&["wide", "smile"]) {
                Role::MouthWide
            } else if has(&["round"]) {
                Role::MouthRound
            } else if has(&["closed"]) {
                Role::MouthClosed
            } else if has(&["teeth"]) {
                Role::MouthTeeth
            } else {
                Role::Mouth
            };
        }
        if has(&["brow"]) {
            Role::Brow
        } else if has(&["iris", "pupil"]) {
            Role::Iris
        } else if has(&["back hair", "hair back", "hair behind"]) {
            Role::Behind
        } else if has(&["eye"]) && !has(&["eyelash"]) {
            Role::Eye
        } else if has(&["nose", "cheek", "beard", "glasses", "eyelash", "freckle"]) || n.split_whitespace().any(|w| matches!(w, "ear" | "ears" | "earring" | "earrings")) {
            Role::Face
        } else if has(&["arm", "leg", "tail", "thigh", "shin", "hand", "foot", "finger", "sleeve", "tentacle"]) {
            Role::Limb
        } else {
            Role::Solid
        }
    }
}

/// A side in a name: "Left Arm".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The side `name` is on, if it says so.
pub fn side_of(name: &str) -> Option<Side> {
    name.split_whitespace().find_map(|w| match w.to_lowercase().as_str() {
        "left" | "l" => Some(Side::Left),
        "right" | "r" => Some(Side::Right),
        _ => None,
    })
}

/// "Left Arm" as "Right Arm" and back (`None` for a name without a side).
pub fn other_side(name: &str) -> Option<String> {
    side_of(name)?;
    let swap = |w: &str| match w {
        "Left" => "Right",
        "Right" => "Left",
        "left" => "right",
        "right" => "left",
        "L" => "R",
        "R" => "L",
        "l" => "r",
        "r" => "l",
        "LEFT" => "RIGHT",
        "RIGHT" => "LEFT",
        w => w,
    }
    .to_string();
    Some(name.split_whitespace().map(swap).collect::<Vec<_>>().join(" "))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub id: Id,
    pub name: String,
    pub parent: Option<Id>,
    /// Where it starts and ends on the pages it was placed on, canvas px. Halos works out
    /// the other pages.
    pub at: Vec<Placed>,
    /// Bends as one tube with its parent (an elbow), rather than turning on top of it.
    pub smooth: bool,
    /// How far along the bone the bend reaches, percent.
    pub softness: f32,
    /// Swing limits, degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<[f32; 2]>,
    /// Its end stays where it is when the body moves (a foot on the ground).
    #[serde(default)]
    pub planted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    pub frame: Id,
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Placed by the user: suggestions leave it alone.
    #[serde(default)]
    pub by_hand: bool,
}

impl Bone {
    pub fn new(name: impl Into<String>, parent: Option<Id>) -> Bone {
        Bone { id: Id::new(), name: name.into(), parent, at: Vec::new(), smooth: true, softness: 25.0, limit: None, planted: false }
    }

    pub fn on(&self, frame: Id) -> Option<&Placed> {
        self.at.iter().find(|p| p.frame == frame)
    }

    pub fn place(&mut self, p: Placed) {
        self.at.retain(|q| q.frame != p.frame);
        self.at.push(p);
    }
}

/// What a track moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// Degrees in the plane of the front page.
    Swing,
    /// Degrees toward (above 0) or away from the character's front.
    Tilt,
    /// Degrees around the bone itself.
    Turn,
    /// Percent longer.
    Stretch,
    MoveX,
    MoveY,
    /// Percent, 100 = as drawn.
    Size,
    /// -100..100 across and down.
    LookX,
    LookY,
    /// Percent closed.
    Blink,
    WinkLeft,
    WinkRight,
    /// -100..100
    Brows,
    /// 0 the drawn mouth, 1 open, 2 wide, 3 round, 4 closed, 5 teeth.
    Mouth,
    /// Percent opened further.
    Open,
    /// -100 sad to 100 happy.
    Smile,
}

impl Channel {
    pub const BONE: [Channel; 4] = [Channel::Swing, Channel::Tilt, Channel::Turn, Channel::Stretch];
    pub const WHOLE: [Channel; 12] = [Channel::MoveX, Channel::MoveY, Channel::Size, Channel::LookX, Channel::LookY, Channel::Blink, Channel::WinkLeft, Channel::WinkRight, Channel::Brows, Channel::Mouth, Channel::Open, Channel::Smile];

    pub fn name(self) -> &'static str {
        ["swing", "tilt", "turn", "stretch", "move_x", "move_y", "size", "look_x", "look_y", "blink", "wink_left", "wink_right", "brows", "mouth", "open", "smile"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Swing", "Tilt", "Turn", "Stretch", "Move X", "Move Y", "Size", "Look X", "Look Y", "Blink", "Wink Left", "Wink Right", "Brows", "Mouth", "Open", "Smile"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Channel> {
        Self::BONE.into_iter().chain(Self::WHOLE).find(|c| c.name().eq_ignore_ascii_case(s.trim()))
    }
    pub fn range(self) -> [f32; 2] {
        match self {
            Channel::Swing | Channel::Tilt | Channel::Turn => [-3600.0, 3600.0],
            Channel::Stretch => [-50.0, 100.0],
            Channel::MoveX | Channel::MoveY => [-20_000.0, 20_000.0],
            Channel::Size => [5.0, 1000.0],
            Channel::LookX | Channel::LookY | Channel::Brows | Channel::Smile => [-100.0, 100.0],
            Channel::Blink | Channel::WinkLeft | Channel::WinkRight | Channel::Open => [0.0, 100.0],
            Channel::Mouth => [0.0, 5.0],
        }
    }
    pub fn rest(self) -> f32 {
        if self == Channel::Size { 100.0 } else { 0.0 }
    }
    /// Jumps from key to key.
    pub fn holds(self) -> bool {
        self == Channel::Mouth
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// `None` for what moves the whole character or its face.
    pub bone: Option<Id>,
    pub channel: Channel,
    pub value: Param,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedPose {
    pub name: String,
    pub values: Vec<(Option<Id>, Channel, f32)>,
}

impl Character {
    /// A new character's drawing: an empty page per view, with the template's parts on it.
    pub fn starter(kind: Template, views: usize, up_down: bool) -> Drawing {
        let mut angles: Vec<(f32, f32)> = view_angles(views).into_iter().map(|y| (y, 0.0)).collect();
        if up_down {
            angles.extend([(0.0, 30.0), (0.0, -30.0)]);
        }
        let frames: Vec<DrawFrame> = angles.iter().map(|_| DrawFrame::new()).collect();
        let layers: Vec<DrawLayer> = kind.layers().iter().map(|n| DrawLayer::new(*n)).collect();
        let mut bones: Vec<Bone> = Vec::new();
        for (name, parent, ..) in kind.bones() {
            let parent = bones.iter().find(|b| b.name == *parent).map(|b| b.id);
            bones.push(Bone::new(*name, parent));
        }
        let mut c = Character {
            kind,
            views: frames.iter().zip(&angles).map(|(f, a)| View { frame: f.id, yaw: a.0, pitch: a.1 }).collect(),
            mirror: angles.iter().all(|a| a.0 <= 180.0),
            parts: Vec::new(),
            bones,
            pair_colors: true,
            link_colors: true,
            length: 48,
            step: 1,
            auto_blink: false,
            tracks: Vec::new(),
            poses: Vec::new(),
        };
        c.parts = layers.iter().map(|l| c.guess_part(l)).collect();
        let mut d = Drawing { frames, layers, ..Drawing::starter() };
        (d.onion.before, d.onion.after, d.onion.opacity) = (1, 0, 35.0);
        d.character = Some(Box::new(c));
        d
    }

    pub fn bone(&self, id: Id) -> Option<&Bone> {
        self.bones.iter().find(|b| b.id == id)
    }

    pub fn bone_mut(&mut self, id: Id) -> Option<&mut Bone> {
        self.bones.iter_mut().find(|b| b.id == id)
    }

    pub fn bone_named(&self, name: &str) -> Option<&Bone> {
        self.bones.iter().find(|b| b.name.eq_ignore_ascii_case(name.trim()))
    }

    pub fn bone_index(&self, id: Id) -> Option<usize> {
        self.bones.iter().position(|b| b.id == id)
    }

    pub fn view_of(&self, frame: Id) -> Option<&View> {
        self.views.iter().find(|v| v.frame == frame)
    }

    /// What `l` is: as set, or by its name.
    pub fn part(&self, l: &DrawLayer) -> Part {
        self.parts.iter().find(|p| p.layer == l.id).cloned().unwrap_or_else(|| self.guess_part(l))
    }

    /// The entry for `l`, made if missing.
    pub fn part_mut(&mut self, l: &DrawLayer) -> &mut Part {
        let i = self.parts.iter().position(|p| p.layer == l.id).unwrap_or_else(|| {
            self.parts.push(self.guess_part(l));
            self.parts.len() - 1
        });
        &mut self.parts[i]
    }

    /// What a layer is and which bones it goes with, by its name.
    pub fn guess_part(&self, l: &DrawLayer) -> Part {
        let role = Role::guess(&l.name);
        let named = |n: &str| self.bone_named(n).map(|b| b.id);
        // The template says which bones run through its parts.
        let mut bones: Vec<Id> = self.kind.bones().iter().filter(|b| b.2.eq_ignore_ascii_case(&l.name)).filter_map(|b| named(b.0)).collect();
        if bones.is_empty() {
            bones.extend(named(&l.name));
        }
        if bones.is_empty() {
            let n = l.name.to_lowercase();
            let side = match side_of(&l.name) {
                Some(Side::Left) => "Left ",
                Some(Side::Right) => "Right ",
                None => "",
            };
            let guess: &[&str] = if role.is_face() || n.contains("hair") || n.contains("hat") {
                &["Head"]
            } else if n.contains("forearm") || n.contains("lower arm") {
                &["Forearm"]
            } else if n.contains("arm") || n.contains("sleeve") {
                &["Upper Arm"]
            } else if n.contains("shin") || n.contains("lower leg") {
                &["Shin"]
            } else if n.contains("leg") || n.contains("thigh") {
                &["Thigh"]
            } else {
                &[]
            };
            bones.extend(guess.iter().find_map(|g| named(&format!("{side}{g}")).or_else(|| named(g))));
        }
        if bones.is_empty() {
            bones.extend(named("Chest").or_else(|| self.bones.first().map(|b| b.id)));
        }
        let loose = if role == Role::Behind { 35.0 } else { 0.0 };
        Part { layer: l.id, bones, role, loose, order: Vec::new(), own_color: Vec::new() }
    }

    pub fn track(&self, bone: Option<Id>, channel: Channel) -> Option<&Track> {
        self.tracks.iter().find(|t| t.bone == bone && t.channel == channel)
    }

    pub fn value(&self, bone: Option<Id>, channel: Channel, t: f32) -> f32 {
        self.track(bone, channel).map_or(channel.rest(), |k| k.value.at(t))
    }

    /// Sets a value at `at`. With `key` it becomes a keyframe there (and one that held
    /// still until now gets a key at the start, so the past stays as it was).
    pub fn set(&mut self, bone: Option<Id>, channel: Channel, at: Frame, value: f32, key: bool) {
        let r = channel.range();
        let value = value.clamp(r[0], r[1]);
        let i = self.tracks.iter().position(|t| t.bone == bone && t.channel == channel).unwrap_or_else(|| {
            self.tracks.push(Track { bone, channel, value: Param::new(channel.rest()) });
            self.tracks.len() - 1
        });
        let p = &mut self.tracks[i].value;
        if !key && !p.is_animated() {
            p.value = value;
            return;
        }
        if !p.is_animated() && at > 0 {
            p.keys.push(crate::anim::Keyframe { at: 0, value: p.value, ease: crate::anim::Ease::EaseInOut });
        }
        match p.key_index(at) {
            Some(i) => p.keys[i].value = value,
            None => {
                let i = p.keys.partition_point(|k| k.at < at);
                let ease = if channel.holds() { crate::anim::Ease::Hold } else { crate::anim::Ease::EaseInOut };
                if channel.holds() {
                    p.keys.iter_mut().for_each(|k| k.ease = ease);
                }
                p.keys.insert(i, crate::anim::Keyframe { at, value, ease });
            }
        }
    }

    /// Times with a key on any track (of `bone`, when given), in order.
    pub fn key_times(&self, only: Option<&dyn Fn(&Track) -> bool>) -> Vec<Frame> {
        let mut v: Vec<Frame> = self.tracks.iter().filter(|t| only.is_none_or(|f| f(t))).flat_map(|t| t.value.keys.iter().map(|k| k.at)).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Takes the keys at `at` away.
    pub fn remove_keys(&mut self, at: Frame, only: Option<&dyn Fn(&Track) -> bool>) -> bool {
        let mut any = false;
        for t in &mut self.tracks {
            if only.is_none_or(|f| f(t))
                && let Some(i) = t.value.key_index(at)
            {
                let k = t.value.keys.remove(i);
                if t.value.keys.is_empty() {
                    t.value.value = k.value;
                }
                any = true;
            }
        }
        any
    }

    /// Moves the keys at `from` to `to`, over the ones there.
    pub fn move_keys(&mut self, from: Frame, to: Frame, only: Option<&dyn Fn(&Track) -> bool>) {
        if from == to {
            return;
        }
        for t in &mut self.tracks {
            if only.is_none_or(|f| f(t))
                && let Some(i) = t.value.key_index(from)
            {
                let mut k = t.value.keys.remove(i);
                k.at = to;
                t.value.keys.retain(|o| o.at != to);
                let i = t.value.keys.partition_point(|o| o.at < to);
                t.value.keys.insert(i, k);
            }
        }
    }

    /// Everything as it is at `t`, to keep or put somewhere else.
    pub fn snapshot(&self, t: f32) -> Vec<(Option<Id>, Channel, f32)> {
        let bones = self.bones.iter().flat_map(|b| Channel::BONE.map(|c| (Some(b.id), c)));
        bones.chain(Channel::WHOLE.into_iter().filter(|c| !matches!(c, Channel::MoveX | Channel::MoveY | Channel::Size)).map(|c| (None, c))).map(|(b, c)| (b, c, self.value(b, c, t))).collect()
    }

    pub fn put_pose(&mut self, values: &[(Option<Id>, Channel, f32)], at: Frame, key: bool) {
        for (b, c, v) in values {
            if b.is_some_and(|b| self.bone(b).is_none()) {
                continue;
            }
            // What rests and isn't moving needs no key.
            if *v == c.rest() && self.track(*b, *c).is_none() {
                continue;
            }
            self.set(*b, *c, at, *v, key);
        }
    }

    /// A pose with left and right swapped.
    pub fn mirrored_pose(&self, values: &[(Option<Id>, Channel, f32)]) -> Vec<(Option<Id>, Channel, f32)> {
        values
            .iter()
            .map(|(b, c, v)| {
                let b = b.map(|b| self.bone(b).and_then(|x| other_side(&x.name)).and_then(|n| self.bone_named(&n)).map_or(b, |x| x.id));
                let (c, v) = match c {
                    Channel::Swing | Channel::Turn | Channel::LookX => (*c, -v),
                    Channel::WinkLeft => (Channel::WinkRight, *v),
                    Channel::WinkRight => (Channel::WinkLeft, *v),
                    c => (*c, *v),
                };
                (b, c, v)
            })
            .collect()
    }

    /// Parts without a drawing on a page where most have one: (page, part name).
    pub fn missing(&self, d: &Drawing) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        for (i, v) in self.views.iter().enumerate() {
            let Some(f) = d.frame_index(v.frame).map(|i| &d.frames[i]) else { continue };
            if f.cels.is_empty() {
                continue;
            }
            for l in &d.layers {
                let p = self.part(l);
                let elsewhere = d.frames.iter().any(|g| g.cels.iter().any(|c| c.layer == l.id));
                if !p.role.is_face() && elsewhere && !f.cels.iter().any(|c| c.layer == l.id) {
                    out.push((i, l.name.clone()));
                }
            }
        }
        out
    }

    /// Adds a bone from a point to another on page `frame`.
    pub fn add_bone(&mut self, name: &str, parent: Option<Id>, frame: Id, from: [f32; 2], to: [f32; 2]) -> Result<Id, String> {
        if name.trim().is_empty() || self.bone_named(name).is_some() {
            return Err(format!("a bone needs a name of its own (\"{}\")", name.trim()));
        }
        if self.bones.len() >= 200 {
            return Err("at most 200 bones".into());
        }
        let mut b = Bone::new(name.trim(), parent.or_else(|| self.bones.first().map(|b| b.id)));
        b.place(Placed { frame, from, to, by_hand: true });
        let id = b.id;
        self.bones.push(b);
        Ok(id)
    }

    /// Removes a bone; what hung from it hangs from its parent (the first one stays).
    pub fn remove_bone(&mut self, id: Id) -> bool {
        let Some(i) = self.bone_index(id) else { return false };
        let up = self.bones[i].parent;
        if up.is_none() {
            return false;
        }
        self.bones.remove(i);
        for b in self.bones.iter_mut().filter(|b| b.parent == Some(id)) {
            b.parent = up;
        }
        for p in &mut self.parts {
            p.bones.retain(|b| *b != id);
            if p.bones.is_empty() {
                p.bones.extend(up);
            }
        }
        self.tracks.retain(|t| t.bone != Some(id));
        self.poses.iter_mut().for_each(|p| p.values.retain(|v| v.0 != Some(id)));
        true
    }

    /// Moves everything placed on the pages along with a change of the canvas.
    pub fn map_points(&mut self, f: impl Fn([f32; 2]) -> [f32; 2]) {
        for p in self.bones.iter_mut().flat_map(|b| &mut b.at) {
            (p.from, p.to) = (f(p.from), f(p.to));
        }
    }

    /// A page was removed.
    pub fn forget_page(&mut self, frame: Id) {
        self.views.retain(|v| v.frame != frame);
        self.bones.iter_mut().for_each(|b| b.at.retain(|p| p.frame != frame));
        for p in &mut self.parts {
            p.order.retain(|o| o.0 != frame);
            p.own_color.retain(|o| *o != frame);
        }
    }

    pub fn problem(&self) -> Option<&'static str> {
        if self.views.is_empty() {
            return Some("a character needs at least one page");
        }
        if self.bones.is_empty() || self.bones[0].parent.is_some() {
            return Some("a character needs a first bone that hangs from nothing");
        }
        for (i, b) in self.bones.iter().enumerate() {
            if i > 0 && !b.parent.is_some_and(|p| self.bones[..i].iter().any(|q| q.id == p)) {
                return Some("a bone must come after the one it hangs from");
            }
            if !b.at.iter().all(|p| p.from.iter().chain(&p.to).all(|v| v.is_finite())) || !(0.0..=100.0).contains(&b.softness) {
                return Some("a bone is out of range");
            }
        }
        if !(1..=MAX_LENGTH).contains(&self.length) || !(1..=24).contains(&self.step) {
            return Some("a character's animation is 1-36000 frames, each pose held 1-24");
        }
        let fits = |t: &Track| {
            let r = t.channel.range();
            std::iter::once(t.value.value).chain(t.value.keys.iter().map(|k| k.value)).all(|v| v.is_finite() && (r[0]..=r[1]).contains(&v)) && t.value.keys.windows(2).all(|w| w[0].at < w[1].at)
        };
        if !self.tracks.iter().all(fits) {
            return Some("an animated value is out of range");
        }
        if self.parts.iter().any(|p| p.bones.is_empty() || !(0.0..=100.0).contains(&p.loose)) {
            return Some("a part must hang from a bone");
        }
        None
    }
}

#[cfg(test)]
pub(crate) mod tests;
