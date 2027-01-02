//! Frame-by-frame drawing: the Animation workspace's frames, layers and onion skin.
//!
//! A [`Drawing`] lives in its [`Sequence`](crate::Sequence) (so undo covers it) and plays
//! on the sequence's playhead at the sequence's frame rate. Each frame lasts `hold`
//! sequence frames (1 = "on ones", 2 = "on twos"). Layers are shared by every frame,
//! like tracks: a layer holds one drawing per frame. Sound for the animation is ordinary
//! audio clips on the sequence's audio tracks.

use serde::{Deserialize, Serialize};

use crate::compose::{LayerBlend, Sheet, merge};
use crate::guides::Guides;
use crate::model::Id;
use crate::paint::Raster;
use crate::time::Frame;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Drawing {
    /// In playing order. Empty: this sequence isn't an animation (yet).
    pub frames: Vec<DrawFrame>,
    /// Top layer first. A group's layers are next to each other (see [`LayerGroup`]).
    pub layers: Vec<DrawLayer>,
    /// Folders of layers (and of other groups).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<LayerGroup>,
    #[serde(default)]
    pub onion: Onion,
    /// What the frames are drawn on: a color, a paper texture or a picture.
    #[serde(default, skip_serializing_if = "crate::backdrop::Background::is_default")]
    pub background: crate::backdrop::Background,
    /// Drawing guide and symmetry.
    #[serde(default, skip_serializing_if = "Guides::is_default")]
    pub guides: Guides,
    /// How the animation plays in the app.
    #[serde(default, skip_serializing_if = "PlayMode::is_default")]
    pub play: PlayMode,
    /// A pixel art canvas: whole pixels only (see [`crate::pixel`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pixel_art: bool,
    /// A character: its frames are pages (one per side it's drawn from) and its layers its
    /// parts (see [`crate::character`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character: Option<Box<crate::character::Character>>,
}

/// What playback does at the end of the animation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayMode {
    #[default]
    Loop,
    /// To the end, then backward to the start, and again.
    PingPong,
    Once,
}

impl PlayMode {
    pub const ALL: [PlayMode; 3] = [PlayMode::Loop, PlayMode::PingPong, PlayMode::Once];
    pub fn is_default(&self) -> bool {
        *self == PlayMode::Loop
    }
    pub fn name(self) -> &'static str {
        ["loop", "ping_pong", "once"][self as usize]
    }
    pub fn label(self) -> &'static str {
        ["Loop", "Ping-Pong", "Once"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().replace([' ', '-'], "_");
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(&s))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawFrame {
    pub id: Id,
    /// How many sequence frames it stays on screen (at least 1).
    pub hold: u32,
    /// What is drawn on each layer in this frame (layers with nothing drawn have none).
    #[serde(default)]
    pub cels: Vec<Cel>,
}

/// One layer's drawing in one frame: painted pixels, and Vector Pen lines over them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cel {
    pub layer: Id,
    pub raster: crate::paint::Raster,
    /// Vector Pen strokes, oldest first; drawn above `raster`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vectors: Vec<crate::vector::VectorStroke>,
}

impl DrawFrame {
    pub fn new() -> Self {
        DrawFrame { id: Id::new(), hold: 1, cels: Vec::new() }
    }

    /// The pixels painted on `layer` in this frame, if anything is drawn there (a layer
    /// with only vector strokes has an empty raster).
    pub fn cel(&self, layer: Id) -> Option<&crate::paint::Raster> {
        self.cels.iter().find(|c| c.layer == layer).map(|c| &c.raster)
    }

    /// The Vector Pen strokes on `layer` in this frame.
    pub fn vectors(&self, layer: Id) -> &[crate::vector::VectorStroke] {
        self.cels.iter().find(|c| c.layer == layer).map_or(&[], |c| &c.vectors)
    }

    /// Replaces the pixels on `layer`, keeping its vector strokes (nothing left removes the cel).
    pub fn set_cel(&mut self, layer: Id, raster: crate::paint::Raster) {
        let vectors = self.vectors(layer).to_vec();
        self.set_art(layer, raster, vectors);
    }

    /// Replaces everything drawn on `layer` (nothing left removes the cel).
    pub fn set_art(&mut self, layer: Id, raster: crate::paint::Raster, vectors: Vec<crate::vector::VectorStroke>) {
        self.cels.retain(|c| c.layer != layer);
        if !raster.is_empty() || !vectors.is_empty() {
            self.cels.push(Cel { layer, raster, vectors });
        }
    }

    /// `layer` as it looks in this frame (vector strokes turned into pixels), canvas `w`×`h`.
    pub fn looks(&self, layer: Id, w: u32, h: u32) -> Option<std::borrow::Cow<'_, crate::paint::Raster>> {
        let c = self.cels.iter().find(|c| c.layer == layer)?;
        Some(crate::vector::flatten(&c.raster, &c.vectors, w, h))
    }

    /// Bounding box of everything drawn on `layer` in this frame (pixels + vector strokes),
    /// in canvas pixels: `[min_x, min_y, max_x, max_y]`.
    pub fn layer_bounds(&self, layer: Id) -> Option<[f32; 4]> {
        let c = self.cels.iter().find(|c| c.layer == layer)?;
        let mut b = c.raster.bounds();
        for v in &c.vectors {
            let vb = v.bounds();
            b = Some(match b {
                Some(a) => [a[0].min(vb[0]), a[1].min(vb[1]), a[2].max(vb[2]), a[3].max(vb[3])],
                None => vb,
            });
        }
        b
    }
}

impl Default for DrawFrame {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawLayer {
    pub id: Id,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    /// Percent.
    pub opacity: f32,
    /// Alpha lock: painting only recolors what's already drawn on the layer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alpha_lock: bool,
    /// Clipped to the layer below: paint goes only over that layer's drawing (the first
    /// layer below in the same group that isn't clipped itself).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clip: bool,
    /// How it mixes with the layers below.
    #[serde(default, skip_serializing_if = "is_normal")]
    pub blend: LayerBlend,
    /// Fills on other layers stop at this layer's lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reference: bool,
    /// The same drawing on every frame (a background): drawing on it in one frame draws
    /// on it in all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still: bool,
    /// The group it's in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    /// Its mask, which hides parts of it without erasing them. The mask is a drawing of
    /// its own, kept among a frame's cels under this id: where it has paint the layer is
    /// hidden (so no paint, no change).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Id>,
    /// An adjustment layer: it has no drawing, and changes the colors of what's under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjust: Option<Tones>,
}

/// What an adjustment layer does: one of [`crate::adjust::all`] and its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tones {
    pub what: String,
    pub values: Vec<f32>,
}

impl Tones {
    pub fn new(a: &crate::adjust::Adjustment) -> Tones {
        Tones { what: a.id.into(), values: a.layer_defaults() }
    }

    pub fn adjustment(&self) -> Option<&'static crate::adjust::Adjustment> {
        crate::adjust::find(&self.what)
    }

    fn problem(&self) -> Option<&'static str> {
        match self.adjustment().filter(|a| a.is_layer()) {
            None => Some("there's no such adjustment layer"),
            Some(a) => (a.fitted(&self.values) != self.values).then_some("an adjustment layer's settings are out of range"),
        }
    }
}

fn is_normal(b: &LayerBlend) -> bool {
    *b == LayerBlend::Normal
}

impl DrawLayer {
    pub fn new(name: impl Into<String>) -> Self {
        DrawLayer { id: Id::new(), name: name.into(), visible: true, locked: false, opacity: 100.0, alpha_lock: false, clip: false, blend: LayerBlend::Normal, reference: false, still: false, group: None, mask: None, adjust: None }
    }
}

/// A folder of layers in the Layers card. Its layers (and groups) stay together in
/// [`Drawing::layers`]; hiding it hides them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerGroup {
    pub id: Id,
    pub name: String,
    pub visible: bool,
    /// The group it's in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Id>,
}

/// A row of the Layers card: a layer or a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LayerItem {
    Layer(Id),
    Group(Id),
}

impl LayerItem {
    pub fn id(self) -> Id {
        match self {
            LayerItem::Layer(id) | LayerItem::Group(id) => id,
        }
    }
}

/// Neighbouring frames shown faintly while drawing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Onion {
    pub on: bool,
    /// Frames shown before / after the current one.
    pub before: u32,
    pub after: u32,
    /// Percent, of the nearest neighbour (farther ones fade more).
    pub opacity: f32,
    /// In their own colors instead of a tint.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub faded: bool,
    /// A character's front page shows too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub front: bool,
}

fn is_zero(v: &usize) -> bool {
    *v == 0
}

/// What's being done to a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Its pages, one side each.
    #[default]
    Draw,
    /// Where its joints are.
    Rig,
    /// Moving it over time.
    Animate,
}

impl Stage {
    pub const ALL: [Stage; 3] = [Stage::Draw, Stage::Rig, Stage::Animate];
    pub fn label(self) -> &'static str {
        ["Draw", "Rig", "Animate"][self as usize]
    }
    pub fn is_default(&self) -> bool {
        *self == Stage::Draw
    }
    pub fn parse(s: &str) -> Option<Stage> {
        Self::ALL.into_iter().find(|g| g.label().eq_ignore_ascii_case(s.trim()))
    }
}

impl Default for Onion {
    fn default() -> Self {
        Onion { on: true, before: 1, after: 1, opacity: 40.0, faded: false, front: false }
    }
}

/// Most frames shown each side by the onion skin.
pub const ONION_MAX: u32 = 12;

impl Drawing {
    /// A new animation: one empty frame and one layer.
    pub fn starter() -> Self {
        Drawing { frames: vec![DrawFrame::new()], layers: vec![DrawLayer::new("Layer 1")], groups: Vec::new(), onion: Onion::default(), background: Default::default(), guides: Default::default(), play: Default::default(), pixel_art: false, character: None }
    }

    pub fn is_started(&self) -> bool {
        !self.frames.is_empty()
    }

    /// Makes it a [`starter`](Self::starter) if it has no frames. Returns true if it did.
    pub fn ensure_started(&mut self) -> bool {
        if self.is_started() {
            return false;
        }
        *self = Drawing { onion: self.onion.clone(), background: self.background.clone(), guides: self.guides.clone(), play: self.play, pixel_art: self.pixel_art, ..Drawing::starter() };
        true
    }

    /// Sequence frames the whole animation lasts.
    pub fn len(&self) -> Frame {
        self.frames.iter().map(|f| f.hold.max(1) as Frame).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Sequence frame where frame `index` starts.
    pub fn start_of(&self, index: usize) -> Frame {
        self.frames.iter().take(index).map(|f| f.hold.max(1) as Frame).sum()
    }

    /// The frame on screen at sequence time `t` (the last one past the end).
    pub fn index_at(&self, t: Frame) -> Option<usize> {
        if self.frames.is_empty() {
            return None;
        }
        let mut start = 0;
        for (i, f) in self.frames.iter().enumerate() {
            start += f.hold.max(1) as Frame;
            if t < start {
                return Some(i);
            }
        }
        Some(self.frames.len() - 1)
    }

    pub fn frame_index(&self, id: Id) -> Option<usize> {
        self.frames.iter().position(|f| f.id == id)
    }

    pub fn layer_index(&self, id: Id) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    /// A name like "Layer 3" that no layer has yet.
    pub fn next_layer_name(&self) -> String {
        (1..).map(|n| format!("Layer {n}")).find(|n| !self.layers.iter().any(|l| &l.name == n)).expect("some name is free")
    }

    /// Puts a new frame at `index` (clamped; past the end = last). Returns where it went.
    pub fn insert_frame(&mut self, index: usize, hold: u32) -> usize {
        let i = index.min(self.frames.len());
        // Layers that stay the same on every frame are on this one too.
        let cels = self.frames.first().map_or(Vec::new(), |f| f.cels.iter().filter(|c| self.layers.iter().any(|l| l.still && l.id == c.layer)).cloned().collect());
        self.frames.insert(i, DrawFrame { id: Id::new(), hold: hold.max(1), cels });
        i
    }

    /// Frame `index` as a picture `out_w` wide on `paper` (visible layers, onion skin
    /// left out): straight RGBA8, width, height. `paper` is usually
    /// `Backdrop::new(&self.background, picture)`.
    pub fn render_frame(&self, index: usize, w: u32, h: u32, out_w: u32, paper: &crate::backdrop::Backdrop) -> (Vec<u8>, u32, u32) {
        let looks = self.looks(index, w, h);
        crate::paint::render(&looks.iter().map(Look::sheet).collect::<Vec<_>>(), w, h, out_w, paper)
    }

    /// The visible layers of frame `index` with something on them (or that adjust what's
    /// under them), bottom first, as they look (vector strokes turned into pixels).
    pub fn looks(&self, index: usize, w: u32, h: u32) -> Vec<Look<'_>> {
        let Some(f) = self.frames.get(index) else { return Vec::new() };
        self.layers.iter().rev().filter(|l| self.shows(l.id)).filter_map(|l| self.look(f, l, w, h)).collect()
    }

    /// One layer in `f`, ready to blend. `None` when it adds nothing.
    pub fn look<'a>(&'a self, f: &'a DrawFrame, l: &'a DrawLayer, w: u32, h: u32) -> Option<Look<'a>> {
        let raster = f.looks(l.id, w, h).unwrap_or_default();
        let mask = l.mask.and_then(|m| f.cel(m));
        if l.adjust.is_none() {
            return (!raster.is_empty()).then_some(Look { raster, mask, within: None, layer: l });
        }
        let base = self.clip_base(l.id).and_then(|b| self.layers.iter().find(|x| x.id == b));
        let within = base.map(|b| (f.looks(b.id, w, h).unwrap_or_default(), b.mask.and_then(|m| f.cel(m))));
        Some(Look { raster, mask, within, layer: l })
    }

    /// Frame `index` as one drawing, with nothing behind it.
    pub fn flattened(&self, index: usize, w: u32, h: u32) -> Raster {
        merge(&self.looks(index, w, h).iter().map(Look::sheet).collect::<Vec<_>>())
    }

    /// The color seen at (x, y) in frame `index` on `paper`.
    pub fn color_at(&self, index: usize, x: i32, y: i32, w: u32, h: u32, paper: &crate::backdrop::Backdrop) -> Option<[u8; 3]> {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
            return None;
        }
        let looks = self.looks(index, w, h);
        Some(crate::compose::color_at(paper, &looks.iter().map(Look::sheet).collect::<Vec<_>>(), x, y, w, h))
    }

    /// Moves frame `from` so that it's frame `to` (both counted from 0).
    pub fn move_frame(&mut self, from: usize, to: usize) -> bool {
        if from >= self.frames.len() || to >= self.frames.len() || from == to {
            return false;
        }
        let f = self.frames.remove(from);
        self.frames.insert(to, f);
        true
    }

    /// Makes a layer the same on every frame (showing what frame `index` has), or lets
    /// each frame have its own again (starting from that same drawing).
    pub fn set_still(&mut self, layer: Id, on: bool, index: usize) -> bool {
        let Some(i) = self.layer_index(layer) else { return false };
        if self.layers[i].still == on {
            return false;
        }
        self.layers[i].still = on;
        if on {
            let cel = self.frames.get(index).and_then(|f| f.cels.iter().find(|c| c.layer == layer)).cloned();
            for f in &mut self.frames {
                f.cels.retain(|c| c.layer != layer);
                f.cels.extend(cel.clone());
            }
        }
        true
    }

    /// A new layer just above `above`, with something drawn on it in frame `index`.
    pub fn add_art_layer(&mut self, above: Option<Id>, name: Option<String>, index: usize, raster: Raster, vectors: Vec<crate::VectorStroke>) -> Id {
        let at = above.and_then(|a| self.layer_index(a)).unwrap_or(0);
        let id = self.insert_layer(at, name);
        if let Some(f) = self.frames.get_mut(index) {
            f.set_art(id, raster, vectors);
        }
        id
    }

    /// Puts what frame `index` has on its still layers on every other frame.
    pub fn sync_still(&mut self, index: usize) {
        for l in self.layers.iter().filter(|l| l.still).map(|l| l.id).collect::<Vec<_>>() {
            let cel = self.frames.get(index).and_then(|f| f.cels.iter().find(|c| c.layer == l)).cloned();
            for f in &mut self.frames {
                f.cels.retain(|c| c.layer != l);
                f.cels.extend(cel.clone());
            }
        }
    }

    /// Copies a layer (its drawing in every frame) just above it. Returns the copy.
    pub fn duplicate_layer(&mut self, id: Id) -> Option<Id> {
        let i = self.layer_index(id)?;
        let new = Id::new();
        let name = (1..).map(|n| if n == 1 { format!("{} copy", self.layers[i].name) } else { format!("{} copy {n}", self.layers[i].name) }).find(|n| !self.layers.iter().any(|l| &l.name == n)).expect("some name is free");
        let old = self.layers[i].mask;
        let mask = old.map(|_| Id::new());
        self.layers.insert(i, DrawLayer { id: new, name, mask, ..self.layers[i].clone() });
        for f in &mut self.frames {
            for (from, to) in [(Some(id), Some(new)), (old, mask)] {
                if let Some(c) = f.cels.iter().find(|c| Some(c.layer) == from).cloned() {
                    f.cels.push(Cel { layer: to.expect("copied"), ..c });
                }
            }
        }
        Some(new)
    }

    /// Why a layer can't be merged into the one below, if it can't.
    pub fn merge_problem(&self, id: Id) -> Option<&'static str> {
        let i = self.layer_index(id)?;
        let Some(below) = self.layers.get(i + 1).filter(|b| b.group == self.layers[i].group) else { return Some("there's no layer below it in its group") };
        if below.locked || self.layers[i].locked {
            return Some("a locked layer can't be merged");
        }
        if below.adjust.is_some() {
            return Some("the layer below is an adjustment: it has no drawing to merge into");
        }
        None
    }

    /// Merges a layer into the one below it, in every frame, looking the same. Returns
    /// the layer that's left.
    pub fn merge_down(&mut self, id: Id, w: u32, h: u32) -> Option<Id> {
        if self.merge_problem(id).is_some() {
            return None;
        }
        let i = self.layer_index(id)?;
        let (top, low) = (self.layers[i].clone(), self.layers[i + 1].clone());
        for f in &mut self.frames {
            // A hidden layer adds nothing.
            let art = |f: &DrawFrame, l: &DrawLayer| f.looks(l.id, w, h).filter(|_| l.visible || l.id == low.id).map(|c| c.into_owned());
            let (a, b) = (art(f, &low), art(f, &top));
            let masks = [low.mask, top.mask].map(|m| m.and_then(|m| f.cel(m)));
            let tones = top.adjust.as_ref().filter(|_| top.visible).and_then(|t| Some((t.adjustment()?, t.values.as_slice())));
            // The lower layer's opacity and mask go into its pixels, so both keep their look.
            if b.is_some() || (a.is_some() && (low.opacity < 100.0 || masks[0].is_some() || tones.is_some())) {
                let (a, b) = (a.unwrap_or_default(), b.unwrap_or_default());
                let low = Sheet { mask: masks[0], ..Sheet::new(&a, low.opacity / 100.0, LayerBlend::Normal) };
                let both = merge(&[low, Sheet { mask: masks[1], tones, ..Sheet::new(&b, top.opacity / 100.0, top.blend) }]);
                f.set_art(self.layers[i + 1].id, both, Vec::new());
            }
            f.cels.retain(|c| c.layer != id && Some(c.layer) != top.mask && Some(c.layer) != low.mask);
        }
        let l = &mut self.layers[i + 1];
        l.still &= top.still;
        l.opacity = 100.0;
        l.mask = None;
        self.layers.remove(i);
        Some(low.id)
    }

    /// Every visible layer made one (hidden ones go), in every frame. Returns it.
    pub fn flatten(&mut self, w: u32, h: u32) -> Id {
        let still = self.layers.iter().filter(|l| self.shows(l.id)).all(|l| l.still);
        let one = DrawLayer { still, ..DrawLayer::new("Layer 1") };
        let id = one.id;
        let art: Vec<Raster> = (0..self.frames.len()).map(|i| self.flattened(i, w, h)).collect();
        for (f, r) in self.frames.iter_mut().zip(art) {
            f.cels.clear();
            f.set_cel(id, r);
        }
        self.layers = vec![one];
        self.groups.clear();
        id
    }

    /// Every drawing passed through `f` (its pixels and vector strokes).
    fn each_cel(&mut self, f: impl Fn(&Raster) -> Raster, v: impl Fn(&crate::VectorStroke) -> crate::VectorStroke) {
        for fr in &mut self.frames {
            for c in &mut fr.cels {
                c.raster = f(&c.raster);
                c.vectors = c.vectors.iter().map(&v).collect();
            }
            fr.cels.retain(|c| !c.raster.is_empty() || !c.vectors.is_empty());
        }
    }

    /// The canvas mirrored: left to right (`across`) or top to bottom.
    pub fn flip_canvas(&mut self, across: bool, w: u32, h: u32) {
        let (sx, sy) = if across { (-1.0, 1.0) } else { (1.0, -1.0) };
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        self.each_cel(|r| r.mirrored(across, if across { w } else { h }), |v| v.scaled(cx, cy, sx, sy));
        self.move_bones(|p| [cx + (p[0] - cx) * sx, cy + (p[1] - cy) * sy]);
    }

    /// The canvas turned a quarter clockwise (it was `h` px high).
    pub fn turn_canvas(&mut self, h: u32) {
        self.each_cel(
            |r| r.quarter_turned(h),
            |v| crate::VectorStroke { points: v.points.iter().map(|p| [h as f32 - p[1], p[0], p[2]]).collect(), ..v.clone() },
        );
        self.move_bones(|p| [h as f32 - p[1], p[0]]);
    }

    /// The canvas cut (or extended) to the box (x, y, w, h) of the old one.
    pub fn crop_canvas(&mut self, x: i32, y: i32, w: u32, h: u32) {
        self.each_cel(|r| r.translated(-x, -y).cropped(w, h), |v| v.translated(-x as f32, -y as f32));
        self.move_bones(|p| [p[0] - x as f32, p[1] - y as f32]);
    }

    /// The canvas and every drawing resized from `from` to `to` px.
    pub fn scale_canvas(&mut self, from: (u32, u32), to: (u32, u32)) {
        let (sx, sy) = (to.0 as f32 / from.0.max(1) as f32, to.1 as f32 / from.1.max(1) as f32);
        let hard = self.pixel_art;
        let how = crate::transform::Reshape::Affine { center: [0.0; 2], scale: [sx, sy], turn: 0.0, by: [0.0; 2] };
        self.each_cel(|r| if hard { how.raster_hard(r) } else { r.scaled(0.0, 0.0, sx, sy) }.cropped(to.0, to.1), |v| v.scaled(0.0, 0.0, sx, sy));
        self.move_bones(|p| [p[0] * sx, p[1] * sy]);
    }

    fn move_bones(&mut self, f: impl Fn([f32; 2]) -> [f32; 2]) {
        if let Some(c) = &mut self.character {
            c.map_points(f);
        }
    }

    /// Copies frame `index` (its drawing too) right after it. Returns the copy's index.
    pub fn duplicate_frame(&mut self, index: usize) -> Option<usize> {
        let f = self.frames.get(index)?.clone();
        self.frames.insert(index + 1, DrawFrame { id: Id::new(), ..f });
        Some(index + 1)
    }

    /// Copies all layers' drawings (pixels and vector strokes) from frame `from` into
    /// frame `to`, keeping `to`'s id and hold. Returns whether anything changed.
    pub fn copy_frame(&mut self, from: usize, to: usize) -> bool {
        if from == to || from >= self.frames.len() || to >= self.frames.len() {
            return false;
        }
        let cels = self.frames[from].cels.clone();
        if self.frames[to].cels == cels {
            return false;
        }
        self.frames[to].cels = cels;
        true
    }

    /// Removes frame `index`; the last frame can't be removed.
    pub fn remove_frame(&mut self, index: usize) -> bool {
        if self.frames.len() <= 1 || index >= self.frames.len() {
            return false;
        }
        let gone = self.frames.remove(index);
        if let Some(c) = &mut self.character {
            c.forget_page(gone.id);
        }
        true
    }

    /// Adds a layer at `index` in the top-first list (0 = new top layer), in the group of
    /// the layer it goes above. Returns its id.
    pub fn insert_layer(&mut self, index: usize, name: Option<String>) -> Id {
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| self.next_layer_name());
        let mut l = DrawLayer::new(name);
        l.group = self.layers.get(index).and_then(|o| o.group);
        let id = l.id;
        self.layers.insert(index.min(self.layers.len()), l);
        id
    }

    /// Removes a layer; the last one can't be removed.
    pub fn remove_layer(&mut self, id: Id) -> bool {
        match self.layer_index(id) {
            Some(i) if self.layers.len() > 1 => {
                let gone = self.layers.remove(i);
                for f in &mut self.frames {
                    f.cels.retain(|c| c.layer != id && Some(c.layer) != gone.mask);
                }
                self.prune_groups();
                true
            }
            _ => false,
        }
    }

    /// Whether something can be drawn under `id`: it's a layer's, or a layer's mask.
    pub fn has_cels(&self, id: Id) -> bool {
        self.layers.iter().any(|l| l.id == id || l.mask == Some(id))
    }

    /// Gives a layer a mask that hides what `hidden` covers (in every frame), in place of
    /// the one it had. Returns the mask's id.
    pub fn add_mask(&mut self, layer: Id, hidden: Raster) -> Option<Id> {
        let i = self.layer_index(layer)?;
        self.drop_mask(layer);
        let id = Id::new();
        self.layers[i].mask = Some(id);
        for f in &mut self.frames {
            f.set_cel(id, hidden.clone());
        }
        Some(id)
    }

    /// Takes a layer's mask off: everything shows again. False when it has none.
    pub fn drop_mask(&mut self, layer: Id) -> bool {
        let Some(m) = self.layer_index(layer).and_then(|i| self.layers[i].mask.take()) else { return false };
        for f in &mut self.frames {
            f.cels.retain(|c| c.layer != m);
        }
        true
    }

    /// Erases what a layer's mask hides, and takes the mask off.
    pub fn bake_mask(&mut self, layer: Id, w: u32, h: u32) -> bool {
        let Some(m) = self.layers.iter().find(|l| l.id == layer && l.adjust.is_none()).and_then(|l| l.mask) else { return false };
        for f in &mut self.frames {
            let (Some(art), Some(mask)) = (f.looks(layer, w, h).map(|r| r.into_owned()), f.cel(m)) else { continue };
            let r = merge(&[Sheet { mask: Some(mask), ..Sheet::new(&art, 1.0, LayerBlend::Normal) }]);
            f.set_art(layer, r, Vec::new());
        }
        self.drop_mask(layer)
    }

    /// A new adjustment layer just above `above`, with a mask to paint on that hides
    /// what `hidden` covers. Returns the layer's id.
    pub fn add_adjust_layer(&mut self, above: Option<Id>, tones: Tones, hidden: Raster) -> Id {
        let at = above.and_then(|a| self.layer_index(a)).unwrap_or(0);
        let base = tones.adjustment().map_or("Adjustment", |a| a.name);
        let name = (1..).map(|n| if n == 1 { base.to_string() } else { format!("{base} {n}") }).find(|n| !self.layers.iter().any(|l| &l.name == n)).expect("some name is free");
        let id = self.insert_layer(at, Some(name));
        self.layers[at].adjust = Some(tones);
        self.add_mask(id, hidden);
        id
    }

    /// Moves a layer one step up (toward the top) or down, past the layer or group next
    /// to it in its group. False if it can't go further.
    pub fn move_layer(&mut self, id: Id, up: bool) -> bool {
        self.step_item(LayerItem::Layer(id), up)
    }

    /// Moves a layer or group one step up or down among the items of its group.
    pub fn step_item(&mut self, item: LayerItem, up: bool) -> bool {
        if !self.has_item(item) {
            return false;
        }
        let parent = self.parent(item);
        let sibs: Vec<LayerItem> = self.rows().into_iter().map(|(i, _)| i).filter(|i| self.parent(*i) == parent).collect();
        let Some(k) = sibs.iter().position(|i| *i == item) else { return false };
        if up {
            k > 0 && self.move_item(item, parent, Some(sibs[k - 1]))
        } else {
            k + 1 < sibs.len() && self.move_item(item, parent, sibs.get(k + 2).copied())
        }
    }

    pub fn group(&self, id: Id) -> Option<&LayerGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn group_mut(&mut self, id: Id) -> Option<&mut LayerGroup> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    fn has_item(&self, item: LayerItem) -> bool {
        match item {
            LayerItem::Layer(id) => self.layer_index(id).is_some(),
            LayerItem::Group(id) => self.group(id).is_some(),
        }
    }

    /// The group a layer or group is in.
    pub fn parent(&self, item: LayerItem) -> Option<Id> {
        match item {
            LayerItem::Layer(id) => self.layers.iter().find(|l| l.id == id)?.group,
            LayerItem::Group(id) => self.group(id)?.parent,
        }
    }

    /// The groups around `item`, innermost first.
    pub fn ancestors(&self, item: LayerItem) -> Vec<Id> {
        let mut out = Vec::new();
        let mut at = self.parent(item);
        while let Some(g) = at {
            if out.contains(&g) {
                break; // a loop (refused by `problem`)
            }
            out.push(g);
            at = self.group(g).and_then(|g| g.parent);
        }
        out
    }

    /// `item` is the group `group` or inside it.
    pub fn is_within(&self, item: LayerItem, group: Id) -> bool {
        item == LayerItem::Group(group) || self.ancestors(item).contains(&group)
    }

    /// The layer shows: it and every group around it are visible.
    pub fn shows(&self, layer: Id) -> bool {
        self.layers.iter().find(|l| l.id == layer).is_some_and(|l| l.visible) && self.ancestors(LayerItem::Layer(layer)).iter().all(|g| self.group(*g).is_none_or(|g| g.visible))
    }

    /// Where an item's layers are in [`Drawing::layers`] (a group's: all of its layers).
    pub fn block(&self, item: LayerItem) -> Option<std::ops::Range<usize>> {
        match item {
            LayerItem::Layer(id) => self.layer_index(id).map(|i| i..i + 1),
            LayerItem::Group(g) => {
                let inside: Vec<usize> = (0..self.layers.len()).filter(|&i| self.is_within(LayerItem::Layer(self.layers[i].id), g)).collect();
                Some(*inside.first()?..*inside.last()? + 1)
            }
        }
    }

    /// The layers that move with `item`: a group's layers, or a layer with the clipped
    /// layers resting on it (they paint over it, so they go where it goes).
    pub fn carried(&self, item: LayerItem) -> Option<std::ops::Range<usize>> {
        let r = self.block(item)?;
        if let LayerItem::Layer(_) = item {
            let l = &self.layers[r.start];
            if !l.clip {
                let mut s = r.start;
                while s > 0 && self.layers[s - 1].clip && self.layers[s - 1].group == l.group {
                    s -= 1;
                }
                return Some(s..r.end);
            }
        }
        Some(r)
    }

    /// The Layers card's rows, top first: each group, then what's in it, with how deep
    /// it is (0 = not in a group).
    pub fn rows(&self) -> Vec<(LayerItem, usize)> {
        let mut out = Vec::new();
        let mut open: Vec<Id> = Vec::new();
        for l in &self.layers {
            let mut chain = self.ancestors(LayerItem::Layer(l.id));
            chain.reverse(); // outermost first
            let keep = open.iter().zip(&chain).take_while(|(a, b)| a == b).count();
            open.truncate(keep);
            for &g in &chain[keep..] {
                out.push((LayerItem::Group(g), open.len()));
                open.push(g);
            }
            out.push((LayerItem::Layer(l.id), chain.len()));
        }
        out
    }

    /// Moves `item` (a layer, or a group with all it holds) into group `parent` (`None`:
    /// not in a group), just above `above` (`None`: at the bottom of `parent`). False if
    /// it can't go there (a group into itself, or `above` isn't in `parent`).
    /// A layer takes the clipped layers resting on it along (see [`Drawing::carried`]).
    pub fn move_item(&mut self, item: LayerItem, parent: Option<Id>, above: Option<LayerItem>) -> bool {
        let Some(range) = self.carried(item) else { return false };
        if let Some(LayerItem::Layer(a)) = above
            && self.layer_index(a).is_some_and(|i| range.contains(&i))
        {
            return false;
        }
        if let Some(p) = parent
            && (self.group(p).is_none() || self.is_within(LayerItem::Group(p), item.id()) && matches!(item, LayerItem::Group(_)))
        {
            return false;
        }
        if let Some(a) = above
            && (a == item || self.parent(a) != parent || matches!(item, LayerItem::Group(g) if self.is_within(a, g)) || !self.has_item(a))
        {
            return false;
        }
        let before = self.layers.clone();
        let groups_before = self.groups.clone();
        let moved: Vec<DrawLayer> = self.layers.drain(range).collect();
        match item {
            LayerItem::Layer(_) => {}
            LayerItem::Group(g) => self.group_mut(g).expect("has it").parent = parent,
        }
        let mut moved = moved;
        if let LayerItem::Layer(_) = item {
            for l in &mut moved {
                l.group = parent;
            }
        }
        let at = match (above, parent) {
            (Some(a), _) => self.block(a).map(|r| r.start),
            (None, Some(p)) => self.block(LayerItem::Group(p)).map(|r| r.end),
            (None, None) => Some(self.layers.len()),
        };
        let Some(at) = at else {
            (self.layers, self.groups) = (before, groups_before);
            return false;
        };
        self.layers.splice(at..at, moved);
        self.prune_groups();
        self.layers != before || self.groups != groups_before
    }

    /// Puts `items` (layers and groups, any order) in a new group, where the top one of
    /// them was. Items inside another picked group go along with it. Returns the group.
    pub fn group_items(&mut self, items: &[LayerItem], name: Option<String>) -> Option<Id> {
        let rows: Vec<LayerItem> = self.rows().into_iter().map(|(i, _)| i).collect();
        // Top first, without items already inside a picked group.
        let picked: Vec<LayerItem> = rows.iter().copied().filter(|i| items.contains(i)).filter(|i| !self.ancestors(*i).iter().any(|g| items.contains(&LayerItem::Group(*g)))).collect();
        let top = *picked.first()?;
        let parent = self.parent(top);
        let name = name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| self.next_group_name());
        let g = LayerGroup { id: Id::new(), name, visible: true, parent };
        let id = g.id;
        // Where the top item starts (with the layers clipped to it), counted in layers
        // that stay put.
        let start = self.carried(top)?.start;
        let moving: Vec<usize> = picked.iter().flat_map(|i| self.carried(*i).into_iter().flatten()).collect();
        let at = (0..start).filter(|i| !moving.contains(i)).count();
        for item in &picked {
            match item {
                LayerItem::Layer(_) => {
                    for i in self.carried(*item).expect("listed") {
                        self.layers[i].group = Some(id);
                    }
                }
                LayerItem::Group(c) => self.group_mut(*c).expect("listed").parent = Some(id),
            }
        }
        let mut taken = Vec::new();
        let mut kept = Vec::new();
        for (i, l) in std::mem::take(&mut self.layers).into_iter().enumerate() {
            if moving.contains(&i) { taken.push(l) } else { kept.push(l) }
        }
        kept.splice(at..at, taken);
        self.layers = kept;
        self.groups.push(g);
        self.prune_groups();
        Some(id)
    }

    /// Takes a group apart: what it held goes where it was. False if there's no such group.
    pub fn ungroup(&mut self, id: Id) -> bool {
        let Some(g) = self.group(id).cloned() else { return false };
        for l in &mut self.layers {
            if l.group == Some(id) {
                l.group = g.parent;
            }
        }
        for c in &mut self.groups {
            if c.parent == Some(id) {
                c.parent = g.parent;
            }
        }
        self.groups.retain(|x| x.id != id);
        true
    }

    /// Removes a group and every layer in it (at least one layer stays in the drawing).
    pub fn remove_group(&mut self, id: Id) -> bool {
        let Some(range) = self.block(LayerItem::Group(id)) else { return false };
        if range.len() >= self.layers.len() {
            return false;
        }
        let gone: Vec<Id> = self.layers.drain(range).map(|l| l.id).collect();
        for f in &mut self.frames {
            f.cels.retain(|c| !gone.contains(&c.layer));
        }
        self.prune_groups();
        true
    }

    /// A free group name: `Group 1`, `Group 2`...
    pub fn next_group_name(&self) -> String {
        (1..).map(|n| format!("Group {n}")).find(|n| !self.groups.iter().any(|g| &g.name == n)).expect("some name is free")
    }

    /// Drops groups that hold no layers.
    fn prune_groups(&mut self) {
        loop {
            let empty: Vec<Id> = self.groups.iter().map(|g| g.id).filter(|&g| self.block(LayerItem::Group(g)).is_none()).collect();
            if empty.is_empty() {
                return;
            }
            self.groups.retain(|g| !empty.contains(&g.id));
        }
    }

    /// The layer a clipped layer paints over: the first layer below it in the same group
    /// that isn't clipped itself. `None` when `layer` isn't clipped or has nothing below.
    pub fn clip_base(&self, layer: Id) -> Option<Id> {
        let i = self.layer_index(layer)?;
        let l = &self.layers[i];
        if !l.clip {
            return None;
        }
        self.layers[i + 1..].iter().take_while(|b| b.group == l.group).find(|b| !b.clip && b.adjust.is_none()).map(|b| b.id)
    }

    /// Where paint may go on `layer` in frame `frame` (canvas `w`×`h`): `None` when
    /// anywhere (no alpha lock, not clipped).
    pub fn paint_limit(&self, frame: usize, layer: Id, w: u32, h: u32) -> Option<crate::paint::PaintLimit> {
        let l = self.layers.get(self.layer_index(layer)?)?;
        let within = self.clip_base(layer).map(|b| {
            let looks = self.frames.get(frame).and_then(|f| f.looks(b, w, h)).map(|c| c.into_owned()).unwrap_or_default();
            std::sync::Arc::new(looks)
        });
        (l.alpha_lock || within.is_some()).then(|| crate::paint::PaintLimit { keep_alpha: l.alpha_lock, within, select: None })
    }

    /// Why this drawing can't be stored, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if self.frames.iter().any(|f| f.hold == 0) {
            return Some("a frame must hold for at least 1 frame");
        }
        if !self.frames.is_empty() && self.layers.is_empty() {
            return Some("an animation needs at least one layer");
        }
        let mut ids: Vec<Id> = self.frames.iter().map(|f| f.id).chain(self.layers.iter().map(|l| l.id)).chain(self.layers.iter().filter_map(|l| l.mask)).collect();
        let n = ids.len();
        ids.sort_by_key(|i| i.0);
        ids.dedup();
        if ids.len() != n {
            return Some("frame and layer ids must be unique");
        }
        if self.onion.before > ONION_MAX || self.onion.after > ONION_MAX || !(0.0..=100.0).contains(&self.onion.opacity) {
            return Some("onion skin is out of range");
        }
        if self.layers.iter().any(|l| !(0.0..=100.0).contains(&l.opacity)) {
            return Some("layer opacity is 0-100");
        }
        if self.frames.iter().flat_map(|f| &f.cels).any(|c| !self.has_cels(c.layer)) {
            return Some("a drawing is on a layer that doesn't exist");
        }
        if let Some(p) = self.layers.iter().filter_map(|l| l.adjust.as_ref()).find_map(Tones::problem) {
            return Some(p);
        }
        if let Some(p) = self.guides.problem() {
            return Some(p);
        }
        if let Some(c) = &self.character {
            if let Some(p) = c.problem() {
                return Some(p);
            }
            if c.views.iter().any(|v| self.frame_index(v.frame).is_none()) {
                return Some("a character's side has no page");
            }
        }
        if let Some(p) = self.group_problem() {
            return Some(p);
        }
        if let Some(p) = self.frames.iter().flat_map(|f| &f.cels).flat_map(|c| &c.vectors).find_map(|v| v.problem()) {
            return Some(p);
        }
        None
    }
}

impl Drawing {
    /// Why the groups don't fit together, if they don't.
    fn group_problem(&self) -> Option<&'static str> {
        let mut ids: Vec<Id> = self.groups.iter().map(|g| g.id).chain(self.layers.iter().map(|l| l.id)).collect();
        let n = ids.len();
        ids.sort_by_key(|i| i.0);
        ids.dedup();
        if ids.len() != n {
            return Some("group ids must be unique");
        }
        let known = |g: &Option<Id>| g.is_none_or(|g| self.group(g).is_some());
        if !self.layers.iter().all(|l| known(&l.group)) || !self.groups.iter().all(|g| known(&g.parent)) {
            return Some("a layer or group is in a group that doesn't exist");
        }
        for g in &self.groups {
            if self.ancestors(LayerItem::Group(g.id)).contains(&g.id) {
                return Some("a group can't be inside itself");
            }
            // Its layers are next to each other.
            let inside: Vec<usize> = (0..self.layers.len()).filter(|&i| self.is_within(LayerItem::Layer(self.layers[i].id), g.id)).collect();
            if inside.windows(2).any(|w| w[1] != w[0] + 1) {
                return Some("a group's layers must be next to each other");
            }
        }
        None
    }
}

/// A layer as it looks in a frame (see [`Drawing::looks`]).
pub struct Look<'a> {
    pub raster: std::borrow::Cow<'a, Raster>,
    pub mask: Option<&'a Raster>,
    /// What a clipped adjustment keeps to: a layer's drawing and its mask.
    pub within: Option<(std::borrow::Cow<'a, Raster>, Option<&'a Raster>)>,
    pub layer: &'a DrawLayer,
}

impl Look<'_> {
    /// Ready to blend.
    pub fn sheet(&self) -> Sheet<'_> {
        let l = self.layer;
        Sheet {
            mask: self.mask,
            tones: l.adjust.as_ref().and_then(|t| Some((t.adjustment()?, t.values.as_slice()))),
            within: self.within.as_ref().map(|(r, m)| (r.as_ref(), *m)),
            ..Sheet::new(self.raster.as_ref(), l.opacity / 100.0, l.blend)
        }
    }
}

/// The tools of the Animation workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawTool {
    Select,
    Hand,
    #[default]
    Brush,
    Eraser,
    Fill,
    Blur,
    Smudge,
    /// Picks the part of the canvas to work on.
    Lasso,
    /// Picks up a color.
    Eyedropper,
    /// Pushes paint around.
    Liquify,
    /// Paints with the picture from another spot.
    Clone,
    /// Draws lines, rectangles and ellipses.
    Shape,
    /// Fades one color into another.
    Gradient,
    /// Paints a spot away: it's filled in from what's around it.
    Heal,
    /// Brushes light, color or sharpness into a photo (see [`Touch`]).
    Touch,
    /// Draws a path point by point, to fill, outline, select or mask (see [`crate::pen`]).
    Pen,
}

/// What the Touch Up brush does where it paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Touch {
    #[default]
    Lighten,
    Darken,
    Vivid,
    Fade,
    Sharpen,
}

impl Touch {
    pub const ALL: [Touch; 5] = [Touch::Lighten, Touch::Darken, Touch::Vivid, Touch::Fade, Touch::Sharpen];

    pub fn is_default(&self) -> bool {
        *self == Touch::default()
    }

    pub fn name(self) -> &'static str {
        ["lighten", "darken", "vivid", "fade", "sharpen"][self as usize]
    }

    pub fn label(self) -> &'static str {
        ["Lighten", "Darken", "Vivid", "Fade", "Sharpen"][self as usize]
    }

    pub fn parse(s: &str) -> Option<Touch> {
        Touch::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }

    /// The adjustment it paints with, at full strength.
    pub fn adjustment(self) -> (&'static str, &'static [f32]) {
        match self {
            Touch::Lighten => ("light", &[38.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            Touch::Darken => ("light", &[-38.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
            Touch::Vivid => ("vibrance", &[40.0, 45.0]),
            Touch::Fade => ("vibrance", &[0.0, -70.0]),
            Touch::Sharpen => ("sharpen", &[130.0]),
        }
    }
}

impl DrawTool {
    pub const ALL: [DrawTool; 16] =
        [DrawTool::Select, DrawTool::Hand, DrawTool::Brush, DrawTool::Eraser, DrawTool::Fill, DrawTool::Blur, DrawTool::Smudge, DrawTool::Lasso, DrawTool::Eyedropper, DrawTool::Liquify, DrawTool::Clone, DrawTool::Shape, DrawTool::Gradient, DrawTool::Heal, DrawTool::Touch, DrawTool::Pen];

    pub fn name(self) -> &'static str {
        match self {
            DrawTool::Select => "select",
            DrawTool::Hand => "hand",
            DrawTool::Brush => "brush",
            DrawTool::Eraser => "eraser",
            DrawTool::Fill => "fill",
            DrawTool::Blur => "blur",
            DrawTool::Smudge => "smudge",
            DrawTool::Lasso => "lasso",
            DrawTool::Eyedropper => "eyedropper",
            DrawTool::Liquify => "liquify",
            DrawTool::Clone => "clone",
            DrawTool::Shape => "shape",
            DrawTool::Gradient => "gradient",
            DrawTool::Heal => "heal",
            DrawTool::Touch => "touch",
            DrawTool::Pen => "pen",
        }
    }

    pub fn parse(s: &str) -> Option<DrawTool> {
        DrawTool::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }
}

/// The kinds of brush the Brush tool can draw with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrushKind {
    /// Thin, grainy, pressure changes how dark it is.
    #[default]
    Pencil,
    /// Soft dark graphite (like a 6B) with coarse paper grain.
    SoftPencil,
    /// Waxy color: only the paper's raised grain takes it; builds up stroke over stroke.
    ColoredPencil,
    /// Clean line, pressure changes how thick it is.
    Ink,
    /// Flat, see-through strokes that build up where they cross.
    Marker,
    /// Thick, opaque, painterly.
    Paint,
    /// Ragged edges; the bristles run dry as the stroke goes on.
    DryBrush,
    /// Fine streaks along the stroke, mostly solid.
    Bristle,
    /// Soft spray.
    Airbrush,
    /// Wet, soft-edged, see-through.
    Watercolor,
    /// Crisp, hard-edged pen line of nearly even width.
    HardPen,
    /// Pen line with a soft, feathered edge that thins a little with light pressure.
    SoftPen,
    /// Rough and textured.
    Charcoal,
    /// Distressed: holes, torn edges, splatter and drips.
    Grunge,
    /// A clean line kept as a path, not pixels: crisp at any zoom.
    VectorPen,
}

impl BrushKind {
    pub const ALL: [BrushKind; 15] = [
        BrushKind::Pencil,
        BrushKind::SoftPencil,
        BrushKind::ColoredPencil,
        BrushKind::Ink,
        BrushKind::HardPen,
        BrushKind::SoftPen,
        BrushKind::Marker,
        BrushKind::Paint,
        BrushKind::DryBrush,
        BrushKind::Bristle,
        BrushKind::Airbrush,
        BrushKind::Watercolor,
        BrushKind::Charcoal,
        BrushKind::Grunge,
        BrushKind::VectorPen,
    ];

    /// Lower-case name (for AI tools and files).
    pub fn name(self) -> &'static str {
        match self {
            BrushKind::Pencil => "pencil",
            BrushKind::SoftPencil => "soft_pencil",
            BrushKind::ColoredPencil => "colored_pencil",
            BrushKind::DryBrush => "dry_brush",
            BrushKind::Bristle => "bristle",
            BrushKind::Grunge => "grunge",
            BrushKind::Ink => "ink",
            BrushKind::HardPen => "hard_pen",
            BrushKind::SoftPen => "soft_pen",
            BrushKind::Marker => "marker",
            BrushKind::Paint => "paint",
            BrushKind::Airbrush => "airbrush",
            BrushKind::Watercolor => "watercolor",
            BrushKind::Charcoal => "charcoal",
            BrushKind::VectorPen => "vector_pen",
        }
    }

    /// Name shown in the UI.
    pub fn label(self) -> &'static str {
        match self {
            BrushKind::Pencil => "Pencil",
            BrushKind::SoftPencil => "Soft Pencil",
            BrushKind::ColoredPencil => "Colored Pencil",
            BrushKind::DryBrush => "Dry Brush",
            BrushKind::Bristle => "Bristle",
            BrushKind::Grunge => "Grunge",
            BrushKind::Ink => "Ink",
            BrushKind::HardPen => "Hard Pen",
            BrushKind::SoftPen => "Soft Pen",
            BrushKind::Marker => "Marker",
            BrushKind::Paint => "Paint",
            BrushKind::Airbrush => "Airbrush",
            BrushKind::Watercolor => "Watercolor",
            BrushKind::Charcoal => "Charcoal",
            BrushKind::VectorPen => "Vector Pen",
        }
    }

    /// What its strokes look like (for AI agents, who can't see the samples).
    pub fn about(self) -> &'static str {
        match self {
            BrushKind::Pencil => "thin, grainy line; pressing harder makes it darker",
            BrushKind::SoftPencil => "soft, dark graphite (like a 6B) with a coarse paper grain; builds up darker",
            BrushKind::ColoredPencil => "waxy color pencil: the paper grain shows through, less with more pressure; layers build up",
            BrushKind::DryBrush => "ink brush with ragged edges whose bristles run dry along the stroke, breaking into streaks and specks near the end",
            BrushKind::Bristle => "mostly solid brush stroke with fine bristle streaks along it and slightly rough edges",
            BrushKind::Grunge => "distressed grunge stroke: torn edges, blotchy holes, scratches, splatter dots around it and drips running down",
            BrushKind::Ink => "smooth solid line that swells with pressure and tapers to points",
            BrushKind::HardPen => "crisp, hard-edged solid line of nearly even width (like a fineliner); pressure barely changes it",
            BrushKind::SoftPen => "solid line with a soft, slightly blurred edge that thins a little with light pressure",
            BrushKind::Marker => "flat, see-through stroke that gets darker where strokes cross",
            BrushKind::Paint => "thick, opaque stroke with bristle streaks",
            BrushKind::Airbrush => "soft, faint spray that builds up",
            BrushKind::Watercolor => "wide see-through wash with darker edges",
            BrushKind::Charcoal => "rough, broken, textured marks",
            BrushKind::VectorPen => "clean solid line kept as a vector path, crisp at any zoom; thinner with light pressure; sits above the layer's painted pixels; the eraser cuts it, fill stops at it and colors under it",
        }
    }

    pub fn parse(s: &str) -> Option<BrushKind> {
        let s = s.trim().replace([' ', '-'], "_");
        BrushKind::ALL.into_iter().find(|b| b.name().eq_ignore_ascii_case(&s))
    }

    /// Draws vector strokes (kept as paths) rather than pixels.
    pub fn is_vector(self) -> bool {
        self == BrushKind::VectorPen
    }
}

/// How the Lasso picks an area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LassoKind {
    #[default]
    Freehand,
    Rectangle,
    Ellipse,
    /// Everything of similar color around the point.
    Automatic,
}

impl LassoKind {
    pub const ALL: [LassoKind; 4] = [LassoKind::Automatic, LassoKind::Freehand, LassoKind::Rectangle, LassoKind::Ellipse];
    pub fn label(self) -> &'static str {
        match self {
            LassoKind::Freehand => "Freehand",
            LassoKind::Rectangle => "Rectangle",
            LassoKind::Ellipse => "Ellipse",
            LassoKind::Automatic => "Automatic",
        }
    }
}

/// How the Fill tool finds the area to color.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FillOptions {
    /// Percent of color difference still filled.
    pub tolerance: f32,
    /// Breaks in lines up to this many px wide don't let the color out.
    pub gap: u32,
    /// Look at every visible layer, not only the one filled.
    pub all_layers: bool,
    /// Every pixel of that color, not only the ones that touch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub similar: bool,
}

/// Widest gap a fill can close, px.
pub const GAP_MAX: u32 = 60;

impl Default for FillOptions {
    fn default() -> Self {
        FillOptions { tolerance: 12.0, gap: 0, all_layers: false, similar: false }
    }
}

impl FillOptions {
    /// Fills from (x, y) on `layer` in frame `frame` within `limit`. The area is found on
    /// the layer itself, or on the reference layers (or all of them) if there are any.
    /// Returns the layer's new pixels, or `None` if nothing changed.
    #[allow(clippy::too_many_arguments)]
    pub fn fill(&self, d: &Drawing, frame: usize, layer: Id, w: u32, h: u32, x: i32, y: i32, color: [u8; 4], limit: Option<&crate::paint::PaintLimit>) -> Option<Raster> {
        let f = d.frames.get(frame)?;
        let base = f.cel(layer).cloned().unwrap_or_default();
        let guides: Vec<_> = d.looks(frame, w, h).into_iter().filter(|l| l.layer.adjust.is_none() && (self.all_layers || l.layer.id == layer || l.layer.reference)).collect();
        // Vector lines stop the fill too, and the color goes under them.
        let alone = guides.iter().all(|l| l.layer.id == layer) && f.vectors(layer).is_empty();
        let guide = (!alone).then(|| merge(&guides.iter().map(|l| Sheet { opacity: 1.0, blend: LayerBlend::Normal, ..l.sheet() }).collect::<Vec<_>>()));
        let mut r = base.clone();
        if d.pixel_art || self.similar {
            r = crate::pixel::fill(&base, guide.as_ref().unwrap_or(&base), w, h, x, y, color, self)?;
        } else if !crate::paint::fill_guided(&mut r, guide.as_ref(), w, h, x, y, color, (self.tolerance / 100.0).clamp(0.0, 1.0), self.gap.min(GAP_MAX) as i32) {
            return None;
        }
        if let Some(l) = limit {
            crate::paint::limit_change(&base, &mut r, l);
        }
        (r != base).then_some(r)
    }
}

/// Which tool, color and layer the Animation workspace is using. Saved with the project
/// (not an undo step).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawState {
    pub tool: DrawTool,
    /// What's being done to the open character.
    #[serde(default, skip_serializing_if = "Stage::is_default")]
    pub stage: Stage,
    /// The page last drawn on, while a character is being animated.
    #[serde(default, skip_serializing_if = "crate::drawing::is_zero")]
    pub page: usize,
    /// The bone in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bone: Option<Id>,
    /// What the Brush tool draws with.
    #[serde(default)]
    pub brush: BrushKind,
    /// A brush of the user's own (by name, from their [`crate::BrushLibrary`]) the Brush
    /// tool draws with instead; `brush` is the one it starts from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
    pub color: [u8; 4],
    /// Brush diameter in canvas pixels (at full pressure).
    #[serde(default = "default_size")]
    pub size: f32,
    /// Percent.
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    /// Layer new strokes go on (`None` = the top layer).
    pub layer: Option<Id>,
    /// The Layers card is open.
    pub layers_open: bool,
    /// The Colors card under it is open.
    #[serde(default = "yes")]
    pub colors_open: bool,
    /// Stabilizer: the line trails the pen on a string, so wobbles never reach it.
    #[serde(default)]
    pub stabilizer: Smoothing,
    /// Weighted paint: steadies the line without making it trail behind the pen.
    #[serde(default)]
    pub weighted: Smoothing,
    /// The smoothing last picked: the one the Tray's smoothing button shows, even when
    /// it's off. Only one of the two is on at a time (see [`DrawState::use_smoothing`]).
    #[serde(default)]
    pub smoothing: SmoothingKind,
    /// The frame bar shows. Off: one picture, a plain drawing app.
    #[serde(default = "yes")]
    pub frames_open: bool,
    /// The Tray shows. Off: more room to draw (the bar at the top left brings it back).
    #[serde(default = "yes")]
    pub tray_open: bool,
    /// Holding still at the end of a stroke makes it a clean shape.
    #[serde(default = "yes")]
    pub quick_shape: bool,
    /// The eraser rubs with the brush's texture.
    #[serde(default)]
    pub textured_eraser: bool,
    #[serde(default)]
    pub fill: FillOptions,
    #[serde(default)]
    pub lasso: LassoKind,
    #[serde(default)]
    pub liquify: crate::warp::LiquifyMode,
    /// Where the Clone tool copies from (canvas px).
    #[serde(default)]
    pub clone_from: Option<[f32; 2]>,
    /// Colors drawn with lately, newest first.
    #[serde(default)]
    pub recent: Vec<[u8; 3]>,
    /// The pen used on a pixel art canvas.
    #[serde(default, skip_serializing_if = "crate::pixel::PixelPen::is_default")]
    pub pixel: crate::pixel::PixelPen,
    /// What the Shape tool draws, and whether it's filled.
    #[serde(default, skip_serializing_if = "crate::pixel::Figure::is_default")]
    pub figure: crate::pixel::Figure,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub figure_filled: bool,
    /// The Gradient tool goes out in a circle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub radial: bool,
    /// The Gradient tool's other color (`None` fades to nothing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gradient_to: Option<[u8; 3]>,
    /// What the Touch Up brush does.
    #[serde(default, skip_serializing_if = "Touch::is_default")]
    pub touch: Touch,
    /// Brushes, fills and gradients work on the layer's mask instead of its picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_mask: bool,
    /// On a mask the brush brings back what's hidden, instead of hiding more.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mask_show: bool,
    /// The Image workspace shows the tools for painting instead of the ones for photos.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub painting: bool,
    /// The Image workspace is on its pixel art canvas instead of the picture's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pixels: bool,
    /// The Lasso's selection (not saved).
    #[serde(skip)]
    pub selection: Option<std::sync::Arc<crate::selection::Selection>>,
}

fn yes() -> bool {
    true
}

/// Recent colors kept.
pub const RECENT_COLORS: usize = 10;

impl Default for DrawState {
    fn default() -> Self {
        DrawState {
            tool: DrawTool::Brush,
            stage: Stage::Draw,
            page: 0,
            bone: None,
            brush: BrushKind::Pencil,
            custom: None,
            color: [24, 24, 28, 255],
            size: default_size(),
            opacity: default_opacity(),
            layer: None,
            layers_open: true,
            colors_open: true,
            stabilizer: Smoothing::default(),
            weighted: Smoothing::default(),
            smoothing: SmoothingKind::default(),
            frames_open: true,
            tray_open: true,
            quick_shape: true,
            textured_eraser: false,
            fill: FillOptions::default(),
            lasso: LassoKind::default(),
            liquify: Default::default(),
            clone_from: None,
            recent: Vec::new(),
            pixel: Default::default(),
            figure: Default::default(),
            figure_filled: false,
            radial: false,
            gradient_to: None,
            touch: Touch::default(),
            on_mask: false,
            mask_show: false,
            painting: false,
            pixels: false,
            selection: None,
        }
    }
}

/// Which pen smoothing is in use: the stabilizer and weighted paint go one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmoothingKind {
    /// The line trails the pen on a string, so wobbles never reach it.
    #[default]
    Stabilizer,
    /// Steadies the line without trailing behind the pen.
    Weighted,
}

impl SmoothingKind {
    pub const ALL: [SmoothingKind; 2] = [SmoothingKind::Stabilizer, SmoothingKind::Weighted];

    pub fn label(self) -> &'static str {
        match self {
            SmoothingKind::Stabilizer => "Stabilizer",
            SmoothingKind::Weighted => "Weighted",
        }
    }

    /// What it does, in a few words.
    pub fn about(self) -> &'static str {
        match self {
            SmoothingKind::Stabilizer => "Line trails the pen",
            SmoothingKind::Weighted => "Steady, no trailing",
        }
    }
}

/// A pen smoothing option: on or off, and how strong (1-100).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Smoothing {
    pub on: bool,
    pub amount: f32,
}

impl Default for Smoothing {
    fn default() -> Self {
        Smoothing { on: false, amount: 50.0 }
    }
}

impl Smoothing {
    /// Strength 0-1, 0 when off.
    pub fn strength(self) -> f32 {
        if self.on { (self.amount / 100.0).clamp(0.0, 1.0) } else { 0.0 }
    }
}

/// Stabilizer string at amount 100, canvas px.
pub const STABILIZER_MAX: f32 = 60.0;
/// Weighted paint's reach at amount 100, canvas px.
pub const WEIGHTED_MAX: f32 = 20.0;

fn default_size() -> f32 {
    12.0
}

fn default_opacity() -> f32 {
    100.0
}

/// Brush sizes offered, px.
pub const SIZE_RANGE: std::ops::RangeInclusive<f32> = 1.0..=400.0;

impl DrawState {
    /// The user's brush the Brush tool paints with `tool`, if it's one of theirs (and
    /// still in `library`).
    pub fn custom_brush<'a>(&self, tool: DrawTool, library: &'a crate::BrushLibrary) -> Option<&'a crate::CustomBrush> {
        matches!(tool, DrawTool::Brush | DrawTool::Shape).then_some(())?;
        library.get(self.custom.as_deref()?)
    }

    /// The selection, if there is one and it fits a `w`×`h` canvas.
    pub fn selected(&self, w: u32, h: u32) -> Option<&std::sync::Arc<crate::selection::Selection>> {
        self.selection.as_ref().filter(|s| (s.w, s.h) == (w, h))
    }

    /// Where paint may go on `layer`: its own limits and the selection.
    pub fn limit(&self, d: &Drawing, frame: usize, layer: Id, w: u32, h: u32) -> Option<crate::paint::PaintLimit> {
        let l = d.paint_limit(frame, layer, w, h);
        match self.selected(w, h) {
            Some(s) => Some(crate::paint::PaintLimit { select: Some(s.clone()), ..l.unwrap_or_default() }),
            None => l,
        }
    }

    /// The Fill tool's options: pixel art has its own.
    pub fn fill_options(&self, d: &Drawing) -> &FillOptions {
        if d.pixel_art { &self.pixel.fill } else { &self.fill }
    }

    pub fn fill_options_mut(&mut self, pixel_art: bool) -> &mut FillOptions {
        if pixel_art { &mut self.pixel.fill } else { &mut self.fill }
    }

    /// The pixel pen `tool` paints with on `d` (none on a canvas that isn't pixel art).
    /// The eraser and shapes don't shade or dither.
    pub fn pixel_pen(&self, d: &Drawing, tool: DrawTool) -> Option<crate::pixel::PixelPen> {
        d.pixel_art.then(|| {
            let ink = if tool == DrawTool::Brush { self.pixel.ink } else { Default::default() };
            crate::pixel::PixelPen { ink, ..self.pixel.clone() }
        })
    }

    /// What the Gradient tool puts between two points of `d`.
    pub fn gradient(&self, d: &Drawing, from: [f32; 2], to: [f32; 2]) -> crate::pixel::Gradient {
        let c = self.color;
        let a = (c[3] as f32 * (self.opacity / 100.0).clamp(0.0, 1.0)).round() as u8;
        let end = self.gradient_to.map_or([c[0], c[1], c[2], 0], |e| [e[0], e[1], e[2], a]);
        crate::pixel::Gradient { from, to, start: [c[0], c[1], c[2], a], end, radial: self.radial, dither: d.pixel_art }
    }

    /// Remembers the color as just used.
    pub fn used_color(&mut self) {
        let c = [self.color[0], self.color[1], self.color[2]];
        if self.recent.first() != Some(&c) {
            self.recent.retain(|r| *r != c);
            self.recent.insert(0, c);
            self.recent.truncate(RECENT_COLORS);
        }
    }

    /// Fills the recent colors up with ones used before, in other projects.
    pub fn recall_colors(&mut self, before: &[[u8; 3]]) {
        for c in before {
            if self.recent.len() >= RECENT_COLORS {
                break;
            }
            if !self.recent.contains(c) {
                self.recent.push(*c);
            }
        }
    }

    /// What `tool`'s pen pressure setting is kept under (see [`crate::BrushLibrary::pressure`]):
    /// the brush's name, or the tool itself for the ones with a tip of their own. Tools
    /// that don't paint go by the brush.
    pub fn pressure_key(&self, tool: DrawTool) -> String {
        match tool {
            DrawTool::Eraser | DrawTool::Blur | DrawTool::Smudge | DrawTool::Clone | DrawTool::Heal | DrawTool::Touch => format!("tool:{}", tool.name()),
            _ => self.custom.clone().unwrap_or_else(|| self.brush.name().to_string()),
        }
    }

    /// Whether `tool` answers to pen pressure, as set in `library`.
    pub fn pressure(&self, tool: DrawTool, library: &crate::BrushLibrary) -> crate::paint::Pressure {
        library.pressure(&self.pressure_key(tool))
    }

    /// `tool` changes clearly with pen pressure, by itself or because it was switched on.
    pub fn pressure_felt(&self, tool: DrawTool, library: &crate::BrushLibrary) -> bool {
        let tool = if self.brush_spec(tool).is_some() { tool } else { DrawTool::Brush };
        let op = self.brush_spec(tool).expect("a painting tool").op;
        self.pressure(tool, library).felt(self.brush, op, self.custom_brush(tool, library))
    }

    /// Where `tool`'s three pressure sliders stand.
    pub fn press(&self, tool: DrawTool, library: &crate::BrushLibrary) -> crate::paint::Press {
        let tool = if self.brush_spec(tool).is_some() { tool } else { DrawTool::Brush };
        let op = self.brush_spec(tool).expect("a painting tool").op;
        self.pressure(tool, library).press(self.brush, op, self.custom_brush(tool, library))
    }

    /// How sharp `tool`'s edge was set to, percent (`None`: as it was made).
    pub fn edge(&self, tool: DrawTool, library: &crate::BrushLibrary) -> Option<u8> {
        library.edge(&self.pressure_key(tool))
    }

    /// How sharp `tool`'s edge was made, percent; `None` when it has no edge to change.
    pub fn edge_made(&self, tool: DrawTool, library: &crate::BrushLibrary) -> Option<u8> {
        if tool == DrawTool::Heal {
            return None;
        }
        if tool == DrawTool::Eraser && self.textured_eraser && !self.brush.is_vector() {
            return crate::paint::edge_made(self.brush, crate::paint::PaintOp::Paint, self.custom_brush(DrawTool::Brush, library));
        }
        crate::paint::edge_made(self.brush, self.brush_spec(tool)?.op, self.custom_brush(tool, library))
    }

    /// Picks the built-in brush `b`.
    pub fn use_brush(&mut self, b: BrushKind) {
        self.brush = b;
        self.custom = None;
        self.tool = DrawTool::Brush;
    }

    /// Picks the user's brush `c`.
    pub fn use_custom(&mut self, c: &crate::CustomBrush) {
        self.brush = c.base;
        self.custom = Some(c.name.clone());
        self.tool = DrawTool::Brush;
    }

    /// The pen smoothing that's on, if any.
    pub fn smoothing_on(&self) -> Option<SmoothingKind> {
        if self.stabilizer.on {
            Some(SmoothingKind::Stabilizer)
        } else if self.weighted.on {
            Some(SmoothingKind::Weighted)
        } else {
            None
        }
    }

    pub fn smoothing_mut(&mut self, kind: SmoothingKind) -> &mut Smoothing {
        match kind {
            SmoothingKind::Stabilizer => &mut self.stabilizer,
            SmoothingKind::Weighted => &mut self.weighted,
        }
    }

    /// Turns `kind`'s smoothing on (keeping its strength) and the other one off; `None`
    /// turns both off.
    pub fn use_smoothing(&mut self, kind: Option<SmoothingKind>) {
        self.stabilizer.on = kind == Some(SmoothingKind::Stabilizer);
        self.weighted.on = kind == Some(SmoothingKind::Weighted);
        if let Some(k) = kind {
            self.smoothing = k;
        }
    }

    /// Pen smoothing for a new stroke, from the Stabilizer and Weighted settings.
    pub fn steady(&self) -> crate::paint::Steady {
        crate::paint::Steady::new(self.stabilizer.strength() * STABILIZER_MAX, self.weighted.strength() * WEIGHTED_MAX)
    }

    /// The brush a stroke with `tool` uses (`None` for tools that don't paint strokes).
    pub fn brush_spec(&self, tool: DrawTool) -> Option<crate::paint::BrushSpec> {
        use crate::paint::PaintOp;
        let op = match tool {
            DrawTool::Brush | DrawTool::Shape | DrawTool::Pen => PaintOp::Paint,
            DrawTool::Eraser => PaintOp::Erase,
            DrawTool::Blur => PaintOp::Blur,
            DrawTool::Smudge => PaintOp::Smudge,
            DrawTool::Clone => PaintOp::Clone,
            DrawTool::Touch => PaintOp::Touch(self.touch),
            // Marks the spot; it's filled in once the pen lifts.
            DrawTool::Heal => return Some(crate::paint::BrushSpec { kind: BrushKind::HardPen, op: PaintOp::Paint, color: [255, 70, 90, 130], size: self.size.clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end()), opacity: 1.0 }),
            DrawTool::Select | DrawTool::Hand | DrawTool::Fill | DrawTool::Lasso | DrawTool::Eyedropper | DrawTool::Liquify | DrawTool::Gradient => return None,
        };
        Some(crate::paint::BrushSpec { kind: self.brush, op, color: self.color, size: self.size.clamp(*SIZE_RANGE.start(), *SIZE_RANGE.end()), opacity: (self.opacity / 100.0).clamp(0.0, 1.0) })
    }

    /// The mask `tool` works on, when it isn't the layer's own picture: chosen with
    /// `on_mask`, and always on an adjustment layer (it has nothing else to paint on).
    pub fn mask_target(&self, d: &Drawing, tool: DrawTool) -> Option<Id> {
        let paints = matches!(tool, DrawTool::Brush | DrawTool::Eraser | DrawTool::Fill | DrawTool::Blur | DrawTool::Smudge | DrawTool::Shape | DrawTool::Gradient | DrawTool::Pen);
        let l = self.active_layer(d).and_then(|id| d.layers.iter().find(|l| l.id == id))?;
        l.mask.filter(|_| paints && (self.on_mask || l.adjust.is_some()))
    }

    /// These settings for work on a mask, and the tool that does what `tool` would: paint
    /// hides, and the brush set to show (or the eraser) takes it off again. Set to show,
    /// fills, shapes and gradients paint white: see [`crate::photo::shown_by_white`].
    pub fn for_mask(&self, tool: DrawTool) -> (DrawState, DrawTool) {
        let mut s = DrawState { color: [0, 0, 0, 255], gradient_to: None, ..self.clone() };
        if s.brush.is_vector() {
            s.brush = BrushKind::HardPen;
        }
        if tool == DrawTool::Brush && self.mask_show {
            s.textured_eraser = true;
            return (s, DrawTool::Eraser);
        }
        if self.mask_show && matches!(tool, DrawTool::Shape | DrawTool::Gradient | DrawTool::Pen) {
            s.color = [255; 4];
        }
        (s, tool)
    }

    /// The frame drawing goes on.
    pub fn frame_shown(&self, d: &Drawing, playhead: crate::Frame) -> usize {
        // While a character is animated the playhead is a time, not a page.
        if d.character.is_some() && self.stage == Stage::Animate { self.page.min(d.frames.len().saturating_sub(1)) } else { d.index_at(playhead).unwrap_or(0) }
    }

    /// The layer in use: the chosen one if it still exists, else the top layer.
    pub fn active_layer(&self, d: &Drawing) -> Option<Id> {
        self.layer.filter(|id| d.layer_index(*id).is_some()).or(d.layers.first().map(|l| l.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_map_to_sequence_time() {
        let mut d = Drawing::starter();
        d.frames.push(DrawFrame { hold: 2, ..DrawFrame::new() });
        d.frames.push(DrawFrame::new());
        assert_eq!(d.len(), 4);
        assert_eq!(d.start_of(2), 3);
        assert_eq!([0, 1, 2, 3, 9].map(|t| d.index_at(t)), [Some(0), Some(1), Some(1), Some(2), Some(2)]);
        assert!(d.problem().is_none());
        d.frames[0].hold = 0;
        assert!(d.problem().is_some());
    }

    #[test]
    fn an_empty_drawing_starts_with_one_frame_and_layer() {
        let mut d = Drawing::default();
        assert_eq!((d.len(), d.index_at(0)), (0, None));
        assert!(d.ensure_started());
        assert!(!d.ensure_started());
        assert_eq!((d.frames.len(), d.layers.len()), (1, 1));
        assert_eq!(d.next_layer_name(), "Layer 2");
        assert_eq!(DrawState::default().active_layer(&d), Some(d.layers[0].id));
        assert_eq!(DrawTool::parse("Smudge"), Some(DrawTool::Smudge));
        assert_eq!(BrushKind::parse(" Watercolor"), Some(BrushKind::Watercolor));
        assert_eq!(BrushKind::parse("Vector Pen"), Some(BrushKind::VectorPen));
        assert_eq!(DrawState::default().brush, BrushKind::Pencil);
    }

    #[test]
    fn the_animation_is_its_own_sequence() {
        use crate::{Edit, History, Parked, Project, SeqKind};
        let mut p = Project::new("P");
        assert_eq!(p.animation_index(), None);
        let a = p.ensure_animation();
        assert_eq!((a, p.ensure_animation(), p.ensure_edit()), (1, 1, 0), "made once, next to the edit");
        let anim = &p.sequences[a];
        assert_eq!((anim.kind, anim.tracks.len(), anim.drawing.frames.len(), anim.width), (SeqKind::Animation, 0, 1, 1920));
        // Each sequence keeps its own undo history and playhead.
        let (mut hist, mut ph, mut parked) = (History::default(), 12.0, Parked::default());
        let (e, an) = (p.sequences[0].id, p.sequences[a].id);
        parked.switch(e, &mut hist, &mut ph, an);
        assert_eq!(ph, 0.0);
        let mut d = p.sequences[a].drawing.clone();
        d.insert_frame(1, 1);
        hist.apply(&mut p.sequences[a], &Edit::SetDrawing(d)).unwrap();
        ph = 1.0;
        parked.switch(an, &mut hist, &mut ph, e);
        assert_eq!((ph, hist.can_undo()), (12.0, false), "back to the edit's own history");
        parked.switch(e, &mut hist, &mut ph, an);
        assert_eq!((ph, hist.can_undo()), (1.0, true));
        // An edit project made from an animation project gets an edit sequence.
        let mut q = Project::new("Q");
        q.sequences = vec![crate::Sequence::animation("A", crate::FrameRate::FPS_24, 1280, 720)];
        let i = q.ensure_edit();
        assert_eq!((q.sequences[i].kind, q.sequences[i].width, q.sequences[i].rate), (SeqKind::Edit, 1280, crate::FrameRate::FPS_24));
    }

    #[test]
    fn frames_and_layers_can_be_added_moved_and_removed() {
        let mut d = Drawing::starter();
        assert_eq!(d.insert_frame(9, 0), 1, "past the end goes last, hold at least 1");
        assert_eq!(d.frames[1].hold, 1);
        assert!(d.remove_frame(0));
        assert!(!d.remove_frame(0), "the last frame stays");
        let top = d.insert_layer(0, None);
        assert_eq!((d.layers[0].id, d.layers[0].name.as_str()), (top, "Layer 2"));
        assert!(!d.move_layer(top, true));
        assert!(d.move_layer(top, false));
        assert_eq!(d.layers[1].id, top);
        assert!(d.remove_layer(top));
        assert!(!d.remove_layer(d.layers[0].id), "the last layer stays");

        // copy_frame replaces a frame's cels across all layers while keeping its id and hold.
        use crate::paint::{BrushSpec, PaintOp, Point, Raster, paint_stroke};
        let mut d = Drawing::starter();
        let l1 = d.layers[0].id;
        let l2 = d.insert_layer(0, None);
        d.insert_frame(1, 3);
        let mut r = Raster::default();
        paint_stroke(&mut r, BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: [255, 0, 0, 255], size: 8.0, opacity: 1.0 }, 64, 64, &[Point { x: 10.0, y: 10.0, pressure: 1.0 }]);
        d.frames[0].set_cel(l1, r);
        d.frames[0].set_art(l2, Raster::default(), vec![crate::vector::VectorStroke { color: [0, 0, 0, 255], size: 4.0, smooth: false, points: vec![[0.0, 0.0, 1.0], [5.0, 5.0, 1.0]] }]);
        let f1_id = d.frames[1].id;
        assert!(d.copy_frame(0, 1));
        assert_eq!((d.frames[1].id, d.frames[1].hold), (f1_id, 3));
        assert_eq!(d.frames[1].cel(l1).unwrap().pixel(10, 10), [255, 0, 0, 255]);
        assert_eq!(d.frames[1].vectors(l2).len(), 1);
        assert!(!d.copy_frame(0, 1), "identical cels are a no-op");
    }

    /// Five layers, top first: A B C D E.
    fn five() -> (Drawing, Vec<Id>) {
        let mut d = Drawing::starter();
        d.layers.clear();
        for n in ["A", "B", "C", "D", "E"] {
            d.layers.push(DrawLayer::new(n));
        }
        let ids = d.layers.iter().map(|l| l.id).collect();
        (d, ids)
    }

    fn names(d: &Drawing) -> String {
        d.rows().iter().map(|(i, depth)| {
            let n = match i {
                LayerItem::Layer(id) => d.layers[d.layer_index(*id).unwrap()].name.clone(),
                LayerItem::Group(id) => format!("[{}]", d.group(*id).unwrap().name),
            };
            format!("{}{n}", ".".repeat(*depth))
        }).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn layers_group_nest_ungroup_and_move() {
        let (mut d, id) = five();
        let l = LayerItem::Layer;
        // Group B and D (not next to each other): they go together where B was.
        let g1 = d.group_items(&[l(id[3]), l(id[1])], None).unwrap();
        assert_eq!(names(&d), "A [Group 1] .B .D C E");
        assert!(d.problem().is_none());
        // A group with a layer: a nested group.
        let g2 = d.group_items(&[LayerItem::Group(g1), l(id[4])], None).unwrap();
        assert_eq!(names(&d), "A [Group 2] .[Group 1] ..B ..D .E C");
        assert!(d.problem().is_none());
        // Hiding a group hides its layers.
        d.group_mut(g2).unwrap().visible = false;
        assert!(!d.shows(id[1]) && d.shows(id[0]));
        d.group_mut(g2).unwrap().visible = true;
        // Dragging: C into Group 1, above D; a group can't go into itself.
        assert!(d.move_item(l(id[2]), Some(g1), Some(l(id[3]))));
        assert_eq!(names(&d), "A [Group 2] .[Group 1] ..B ..C ..D .E");
        assert!(!d.move_item(LayerItem::Group(g2), Some(g1), None));
        // A to the bottom (no change moving it there again), then steps up past the group.
        assert!(d.move_item(l(id[0]), None, None));
        assert!(!d.move_item(l(id[0]), None, None));
        assert_eq!(names(&d), "[Group 2] .[Group 1] ..B ..C ..D .E A");
        assert!(!d.move_layer(id[0], false), "already at the bottom");
        assert!(d.move_layer(id[0], true));
        assert!(!d.move_layer(id[0], true), "already on top");
        // Ungrouping puts the layers back where the group was; empty groups go away.
        assert!(d.ungroup(g1));
        assert_eq!(names(&d), "A [Group 2] .B .C .D .E");
        for x in [1, 2, 3] {
            assert!(d.move_item(l(id[x]), None, Some(LayerItem::Group(g2))));
        }
        assert_eq!(names(&d), "A B C D [Group 2] .E");
        assert!(d.move_item(l(id[4]), None, None));
        assert!(d.groups.is_empty(), "an empty group is dropped");
        assert!(d.problem().is_none());
        // A layer's clipped layers go along when it moves or is grouped.
        let (mut c, cid) = five();
        c.layers[1].clip = true; // B rests on C
        assert!(c.move_item(l(cid[2]), None, None));
        assert_eq!(names(&c), "A D E B C");
        assert_eq!(c.clip_base(cid[1]), Some(cid[2]), "still clipped to C");
        let g = c.group_items(&[l(cid[4])], None).unwrap();
        c.group_items(&[l(cid[2])], Some("Shapes".into()));
        assert_eq!(names(&c), "A D [Group 1] .E [Shapes] .B .C");
        assert_eq!(c.clip_base(cid[1]), Some(cid[2]));
        assert!(!c.move_item(l(cid[2]), c.parent(l(cid[1])), Some(l(cid[1]))), "not above its own clipped layer");
        let _ = g;
        // A new layer above one in a group joins the group.
        let g = d.group_items(&[l(id[4])], None).unwrap();
        let new = d.insert_layer(d.layer_index(id[4]).unwrap(), None);
        assert_eq!(d.parent(l(new)), Some(g));
    }

    #[test]
    fn a_clipped_layer_paints_only_over_the_layer_below_and_alpha_lock_over_itself() {
        use crate::paint::{BrushSpec, PaintOp, Point, Raster, paint_stroke, paint_stroke_in};
        let (mut d, id) = five();
        let (w, h) = (200u32, 100u32);
        let spec = |c: [u8; 4]| BrushSpec { kind: BrushKind::Ink, op: PaintOp::Paint, color: c, size: 20.0, opacity: 1.0 };
        let line = |y: f32, x0: f32, x1: f32| vec![Point { x: x0, y, pressure: 1.0 }, Point { x: x1, y, pressure: 1.0 }];
        // D: a short bar on the left.
        let mut base = Raster::default();
        paint_stroke(&mut base, spec([0, 0, 0, 255]), w, h, &line(50.0, 20.0, 80.0));
        d.frames[0].set_cel(id[3], base);
        // C clipped to D (through B clipped too: B's base is D as well).
        d.layers[2].clip = true;
        d.layers[1].clip = true;
        assert_eq!((d.clip_base(id[2]), d.clip_base(id[1])), (Some(id[3]), Some(id[3])));
        assert_eq!(d.clip_base(id[0]), None, "not clipped");
        let limit = d.paint_limit(0, id[2], w, h);
        assert!(limit.is_some());
        let mut c = Raster::default();
        paint_stroke_in(&mut c, spec([255, 0, 0, 255]), None, limit, w, h, &line(50.0, 10.0, 190.0));
        assert!(c.pixel(50, 50)[3] > 200, "paints over D's bar");
        assert_eq!(c.pixel(150, 50)[3], 0, "nothing beside it");
        // Alpha lock: recolors the bar, never grows it; the eraser leaves it alone.
        d.layers[3].alpha_lock = true;
        let mut bar = d.frames[0].cel(id[3]).unwrap().clone();
        let before = bar.clone();
        paint_stroke_in(&mut bar, spec([0, 0, 255, 255]), None, d.paint_limit(0, id[3], w, h), w, h, &line(50.0, 10.0, 190.0));
        assert_eq!(bar.pixel(50, 50), [0, 0, 255, 255], "recolored");
        assert_eq!(bar.pixel(150, 50)[3], 0, "not grown");
        for (x, y) in [(20, 41), (50, 44), (79, 50)] {
            assert_eq!(bar.pixel(x, y)[3], before.pixel(x, y)[3], "same alpha at the edge ({x},{y})");
        }
        let mut erased = bar.clone();
        let rub = BrushSpec { op: PaintOp::Erase, ..spec([0, 0, 0, 255]) };
        paint_stroke_in(&mut erased, rub, None, d.paint_limit(0, id[3], w, h), w, h, &line(50.0, 10.0, 190.0));
        assert_eq!(erased.pixel(50, 50)[3], 255, "the eraser can't take paint away");
        // A whole change (a fill) limited at once.
        let mut filled = Raster::default();
        crate::paint::fill(&mut filled, w, h, 5, 5, [0, 200, 0, 255], 0.1);
        crate::paint::limit_change(&Raster::default(), &mut filled, &d.paint_limit(0, id[2], w, h).unwrap());
        assert!(filled.pixel(50, 50)[3] > 200 && filled.pixel(150, 50)[3] == 0, "the fill stays on the bar");
    }

    /// Two layers and `n` empty frames.
    fn with_frames(n: usize) -> Drawing {
        Drawing { frames: (0..n).map(|_| DrawFrame::new()).collect(), layers: vec![DrawLayer::new("Top"), DrawLayer::new("Low")], ..Drawing::starter() }
    }

    fn dot(x: i32, y: i32, c: [u8; 4]) -> Raster {
        let mut r = Raster::default();
        for dy in 0..10 {
            for dx in 0..10 {
                r.put_pixel(x + dx, y + dy, c);
            }
        }
        r
    }

    #[test]
    fn merging_duplicating_and_still_layers_keep_the_look() {
        let mut d = with_frames(3);
        let (top, low) = (d.layers[0].id, d.layers[1].id);
        d.layers[0].blend = LayerBlend::Multiply;
        d.layers[0].opacity = 80.0;
        d.layers[1].opacity = 60.0;
        d.frames[0].set_cel(top, dot(5, 5, [200, 100, 50, 255]));
        d.frames[0].set_cel(low, dot(0, 0, [40, 200, 120, 255]));
        d.frames[1].set_cel(low, dot(20, 20, [40, 200, 120, 255]));
        let paper = crate::backdrop::Backdrop::color([255, 255, 255]);
        let before: Vec<_> = (0..2).map(|i| d.render_frame(i, 64, 64, 64, &paper).0).collect();

        let copy = d.duplicate_layer(top).unwrap();
        assert_eq!((d.layers[0].id, d.layers[0].name.ends_with("copy"), d.frames[0].cel(copy).is_some()), (copy, true, true));
        d.remove_layer(copy);

        assert_eq!(d.merge_down(top, 64, 64), Some(low));
        assert_eq!((d.layers.iter().any(|l| l.id == top), d.problem()), (false, None));
        for (i, was) in before.iter().enumerate() {
            let now = d.render_frame(i, 64, 64, 64, &paper).0;
            // Only where the two overlap does a see-through lower layer change a multiply a little.
            let off = now.iter().zip(was).filter(|(a, b)| a.abs_diff(**b) > 40).count();
            assert_eq!(off, 0, "frame {i} looks the same");
        }
        assert!(d.merge_problem(d.layers.last().unwrap().id).is_some(), "nothing below the last");

        assert!(d.set_still(low, true, 1));
        assert!((0..3).all(|i| d.frames[i].cel(low).unwrap().pixel(22, 22)[3] > 0), "one drawing on every frame");
        let n = d.insert_frame(3, 1);
        assert!(d.frames[n].cel(low).is_some(), "and on new ones");
        assert!(d.move_frame(0, 2) && !d.move_frame(0, 9));
    }

    #[test]
    fn canvas_changes_move_every_drawing() {
        let mut d = with_frames(1);
        let l = d.layers[0].id;
        d.frames[0].set_cel(l, dot(5, 8, [9, 9, 9, 255]));
        let at = |d: &Drawing| d.frames[0].cel(l).unwrap().bounds().unwrap();
        d.flip_canvas(true, 100, 60);
        assert_eq!(at(&d), [85.0, 8.0, 95.0, 18.0]);
        d.flip_canvas(false, 100, 60);
        assert_eq!(at(&d), [85.0, 42.0, 95.0, 52.0]);
        let mut t = d.clone();
        t.turn_canvas(60);
        assert_eq!(at(&t), [8.0, 85.0, 18.0, 95.0]);
        (0..3).for_each(|i| t.turn_canvas([100, 60, 100][i]));
        assert_eq!(t, d, "four turns are as it was");
        d.crop_canvas(80, 40, 10, 10);
        assert_eq!(at(&d), [5.0, 2.0, 10.0, 10.0]);
        d.scale_canvas((10, 10), (40, 40));
        let b = at(&d);
        assert!((19.0..=20.0).contains(&b[0]) && (7.0..=8.0).contains(&b[1]) && b[2..] == [40.0, 40.0], "{b:?}");
    }

    #[test]
    fn fills_stop_at_reference_lines_and_gaps() {
        let mut d = with_frames(1);
        let (ink, paint) = (d.layers[0].id, d.layers[1].id);
        // A box with a 6 px break in its top line.
        let mut r = Raster::default();
        for i in 20..80 {
            for t in 0..2 {
                if !(45..51).contains(&i) {
                    r.put_pixel(i, 20 + t, [0, 0, 0, 255]);
                }
                r.put_pixel(i, 80 + t, [0, 0, 0, 255]);
                r.put_pixel(20 + t, i, [0, 0, 0, 255]);
                r.put_pixel(80 + t, i, [0, 0, 0, 255]);
            }
        }
        d.frames[0].set_cel(ink, r);
        let red = [255, 0, 0, 255];
        let go = |d: &Drawing, o: FillOptions| o.fill(d, 0, paint, 100, 100, 50, 50, red, None).unwrap();
        assert_eq!(go(&d, FillOptions::default()).pixel(5, 5), red, "nothing to stop it on its own layer");
        d.layers[0].reference = true;
        assert_eq!(go(&d, FillOptions::default()).pixel(5, 5), red, "out through the break");
        let shut = go(&d, FillOptions { gap: 10, ..Default::default() });
        assert_eq!((shut.pixel(50, 50), shut.pixel(24, 24), shut.pixel(5, 5)[3], shut.pixel(50, 5)[3]), (red, red, 0, 0), "the break is closed");
        // Only inside a selection.
        let sel = std::sync::Arc::new(crate::Selection::rect(100, 100, [40.0, 40.0, 20.0, 20.0]));
        let s = DrawState { selection: Some(sel), ..Default::default() };
        let f = s.fill.fill(&d, 0, paint, 100, 100, 50, 50, red, s.limit(&d, 0, paint, 100, 100).as_ref()).unwrap();
        assert_eq!((f.pixel(45, 45), f.pixel(30, 30)[3]), (red, 0));
    }

    #[test]
    fn masks_and_adjustment_layers_follow_their_layer() {
        let (w, h) = (64u32, 64u32);
        let paper = crate::backdrop::Backdrop::color([100; 3]);
        let mut d = Drawing::starter();
        let l = d.layers[0].id;
        d.frames[0].set_cel(l, Raster::from_rgba(w, h, &[200, 0, 0, 255].repeat(64 * 64), 0, 0));
        let left = crate::Selection::rect(w, h, [0.0, 0.0, 32.0, 64.0]).as_drawing();
        let m = d.add_mask(l, left.clone()).unwrap();
        let tones = Tones { values: vec![100.0], ..Tones::new(crate::adjust::find("invert").unwrap()) };
        let a = d.add_adjust_layer(Some(l), tones, Raster::default());
        assert_eq!((d.problem(), d.layers[0].name.as_str(), d.layers[0].id), (None, "Invert", a));
        let at = |d: &Drawing, x: i32| d.color_at(0, x, 9, w, h, &paper).unwrap();
        assert_eq!((at(&d, 5), at(&d, 50)), ([155; 3], [55, 255, 255]));
        // Clipped, it leaves the background alone.
        d.layers[0].clip = true;
        assert_eq!((at(&d, 5), at(&d, 50)), ([100; 3], [55, 255, 255]));
        // Thumbnails, copies and turning the canvas keep the mask with it.
        assert_eq!(d.render_frame(0, w, h, 32, &paper).0[..3], [100; 3]);
        let mut t = d.clone();
        t.flip_canvas(true, w, h);
        assert_eq!((at(&t, 5), at(&t, 50)), ([55, 255, 255], [100; 3]));
        let mut t = d.clone();
        let copy = t.duplicate_layer(l).unwrap();
        assert!(t.problem().is_none() && t.layers.iter().any(|x| x.id == copy && x.mask.is_some_and(|c| c != m)));
        assert!(t.remove_layer(copy) && t.frames[0].cels.len() == 2 && t.problem().is_none());
        // Merged down it's drawn in, and looks the same.
        let mut t = d.clone();
        assert_eq!(t.merge_down(a, w, h), Some(l));
        assert!(t.problem().is_none() && t.layers[0].mask.is_none() && t.frames[0].cels.len() == 1);
        assert_eq!((at(&t, 5), at(&t, 50)), ([100; 3], [55, 255, 255]));
        let mut t = d.clone();
        assert!(t.bake_mask(l, w, h) && t.layers[1].mask.is_none());
        assert_eq!((at(&t, 5), at(&t, 50)), ([100; 3], [55, 255, 255]));
        d.layers[0].adjust.as_mut().unwrap().values = vec![900.0];
        assert!(d.problem().is_some());
    }
}
