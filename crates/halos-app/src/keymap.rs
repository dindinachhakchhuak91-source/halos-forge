//! Keyboard shortcuts: the list of actions, their default keys, user overrides, and
//! saving/loading them to `%APPDATA%\Halos\shortcuts.ron`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use egui::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    NewProject,
    OpenProject,
    SaveProject,
    SaveProjectAs,
    ExportVideo,
    ImportMedia,
    Undo,
    Redo,
    CopyClips,
    CutClips,
    PasteClips,
    PasteLook,
    DuplicateClips,
    FreezeFrame,
    AddTransition,
    AddAdjustment,
    CutAtPlayhead,
    Delete,
    RippleDelete,
    SelectAll,
    Deselect,
    PlayPause,
    StepBack,
    StepForward,
    StepBack10,
    StepForward10,
    GoToStart,
    GoToEnd,
    SelectionTool,
    RazorTool,
    PenTool,
    ShapeTool,
    TextTool,
    RotoTool,
    ToggleSnapping,
    ZoomIn,
    ZoomOut,
    ZoomToFit,
    GroupLayers,
    NewFrame,
    DuplicateFrame,
    BrushTool,
    EraserTool,
    SmudgeTool,
    FillTool,
    PathTool,
    PickColor,
    LassoTool,
    TransformTool,
    HandTool,
    SwapColor,
    DeselectArea,
    InvertArea,
    DuplicateLayer,
    MergeDown,
    MirrorView,
    ShowShortcuts,
}

impl Action {
    pub const ALL: &'static [Action] = &[
        Action::NewProject,
        Action::OpenProject,
        Action::SaveProject,
        Action::SaveProjectAs,
        Action::ExportVideo,
        Action::ImportMedia,
        Action::Undo,
        Action::Redo,
        Action::CopyClips,
        Action::CutClips,
        Action::PasteClips,
        Action::PasteLook,
        Action::DuplicateClips,
        Action::FreezeFrame,
        Action::AddTransition,
        Action::AddAdjustment,
        Action::CutAtPlayhead,
        Action::Delete,
        Action::RippleDelete,
        Action::SelectAll,
        Action::Deselect,
        Action::PlayPause,
        Action::StepBack,
        Action::StepForward,
        Action::StepBack10,
        Action::StepForward10,
        Action::GoToStart,
        Action::GoToEnd,
        Action::SelectionTool,
        Action::RazorTool,
        Action::PenTool,
        Action::ShapeTool,
        Action::TextTool,
        Action::RotoTool,
        Action::ToggleSnapping,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomToFit,
        Action::GroupLayers,
        Action::NewFrame,
        Action::DuplicateFrame,
        Action::BrushTool,
        Action::EraserTool,
        Action::SmudgeTool,
        Action::FillTool,
        Action::PathTool,
        Action::PickColor,
        Action::LassoTool,
        Action::TransformTool,
        Action::HandTool,
        Action::SwapColor,
        Action::DeselectArea,
        Action::InvertArea,
        Action::DuplicateLayer,
        Action::MergeDown,
        Action::MirrorView,
        Action::ShowShortcuts,
    ];

    /// Stable name used in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Action::NewProject => "new_project",
            Action::OpenProject => "open_project",
            Action::SaveProject => "save_project",
            Action::SaveProjectAs => "save_project_as",
            Action::ExportVideo => "export_video",
            Action::ImportMedia => "import_media",
            Action::Undo => "undo",
            Action::Redo => "redo",
            Action::CopyClips => "copy_clips",
            Action::CutClips => "cut_clips",
            Action::PasteClips => "paste_clips",
            Action::PasteLook => "paste_look",
            Action::DuplicateClips => "duplicate_clips",
            Action::FreezeFrame => "freeze_frame",
            Action::AddTransition => "add_transition",
            Action::AddAdjustment => "add_adjustment",
            Action::CutAtPlayhead => "cut_at_playhead",
            Action::Delete => "delete",
            Action::RippleDelete => "ripple_delete",
            Action::SelectAll => "select_all",
            Action::Deselect => "deselect",
            Action::PlayPause => "play_pause",
            Action::StepBack => "step_back",
            Action::StepForward => "step_forward",
            Action::StepBack10 => "step_back_10",
            Action::StepForward10 => "step_forward_10",
            Action::GoToStart => "go_to_start",
            Action::GoToEnd => "go_to_end",
            Action::SelectionTool => "selection_tool",
            Action::RazorTool => "razor_tool",
            Action::PenTool => "pen_tool",
            Action::ShapeTool => "shape_tool",
            Action::TextTool => "text_tool",
            Action::RotoTool => "roto_tool",
            Action::ToggleSnapping => "toggle_snapping",
            Action::ZoomIn => "zoom_in",
            Action::ZoomOut => "zoom_out",
            Action::ZoomToFit => "zoom_to_fit",
            Action::GroupLayers => "group_layers",
            Action::NewFrame => "new_frame",
            Action::DuplicateFrame => "duplicate_frame",
            Action::BrushTool => "brush_tool",
            Action::EraserTool => "eraser_tool",
            Action::SmudgeTool => "smudge_tool",
            Action::FillTool => "fill_tool",
            Action::PathTool => "path_tool",
            Action::PickColor => "pick_color",
            Action::LassoTool => "lasso_tool",
            Action::TransformTool => "transform_tool",
            Action::HandTool => "hand_tool",
            Action::SwapColor => "swap_color",
            Action::DeselectArea => "deselect_area",
            Action::InvertArea => "invert_area",
            Action::DuplicateLayer => "duplicate_layer",
            Action::MergeDown => "merge_down",
            Action::MirrorView => "mirror_view",
            Action::ShowShortcuts => "show_shortcuts",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::NewProject => "New Project",
            Action::OpenProject => "Open Project…",
            Action::SaveProject => "Save Project",
            Action::SaveProjectAs => "Save Project As…",
            Action::ExportVideo => "Export…",
            Action::ImportMedia => "Import Media…",
            Action::Undo => "Undo",
            Action::Redo => "Redo",
            Action::CopyClips => "Copy",
            Action::CutClips => "Cut",
            Action::PasteClips => "Paste",
            Action::PasteLook => "Paste Look",
            Action::DuplicateClips => "Duplicate",
            Action::FreezeFrame => "Freeze Frame",
            Action::AddTransition => "Add Transition",
            Action::AddAdjustment => "Add Adjustment Layer",
            Action::CutAtPlayhead => "Cut at Playhead",
            Action::Delete => "Delete",
            Action::RippleDelete => "Ripple Delete",
            Action::SelectAll => "Select All",
            Action::Deselect => "Deselect All",
            Action::PlayPause => "Play / Pause",
            Action::StepBack => "Step Back 1 Frame",
            Action::StepForward => "Step Forward 1 Frame",
            Action::StepBack10 => "Step Back 10 Frames",
            Action::StepForward10 => "Step Forward 10 Frames",
            Action::GoToStart => "Go to Start",
            Action::GoToEnd => "Go to End",
            Action::SelectionTool => "Selection Tool",
            Action::RazorTool => "Razor Tool",
            Action::PenTool => "Pen Tool (Masks)",
            Action::ShapeTool => "Shape Tool",
            Action::TextTool => "Text Tool",
            Action::RotoTool => "Rotoscope Tool",
            Action::ToggleSnapping => "Toggle Snapping",
            Action::ZoomIn => "Zoom In",
            Action::ZoomOut => "Zoom Out",
            Action::ZoomToFit => "Zoom to Fit",
            Action::GroupLayers => "Group / Ungroup Layers",
            Action::NewFrame => "New Blank Frame",
            Action::DuplicateFrame => "New Duplicate Frame",
            Action::BrushTool => "Brush",
            Action::EraserTool => "Eraser",
            Action::SmudgeTool => "Smudge",
            Action::FillTool => "Fill",
            Action::PathTool => "Pen (Pictures)",
            Action::PickColor => "Pick a Color",
            Action::LassoTool => "Select Area (Lasso)",
            Action::TransformTool => "Transform",
            Action::HandTool => "Hand (Move the Canvas)",
            Action::SwapColor => "Swap with the Color Before",
            Action::DeselectArea => "Deselect Area",
            Action::InvertArea => "Invert Selected Area",
            Action::DuplicateLayer => "Duplicate Layer",
            Action::MergeDown => "Merge Layer Down",
            Action::MirrorView => "Mirror the View",
            Action::ShowShortcuts => "Keyboard Shortcuts",
        }
    }

    pub fn category(self) -> &'static str {
        use Action::*;
        match self {
            NewProject | OpenProject | SaveProject | SaveProjectAs | ExportVideo | ImportMedia => "File",
            Undo | Redo | CopyClips | CutClips | PasteClips | PasteLook | DuplicateClips | FreezeFrame | AddTransition | AddAdjustment | CutAtPlayhead | Delete | RippleDelete | SelectAll | Deselect => "Edit",
            PlayPause | StepBack | StepForward | StepBack10 | StepForward10 | GoToStart | GoToEnd => "Playback",
            SelectionTool | RazorTool | ToggleSnapping | ZoomIn | ZoomOut | ZoomToFit => "Timeline",
            PenTool | ShapeTool | TextTool | RotoTool => "Tools",
            GroupLayers | NewFrame | DuplicateFrame | BrushTool | EraserTool | SmudgeTool | FillTool | PathTool | PickColor | LassoTool | TransformTool | HandTool | SwapColor | DeselectArea | InvertArea | DuplicateLayer | MergeDown | MirrorView => "Animation",
            ShowShortcuts => "Help",
        }
    }

    /// Where the shortcut works. The same key can do one thing in the Animation workspace
    /// and another in the video edit.
    pub fn place(self) -> Place {
        use Action::*;
        match self {
            CutAtPlayhead | PasteLook | DuplicateClips | FreezeFrame | AddTransition | AddAdjustment | RippleDelete | SelectionTool | RazorTool | PenTool | ShapeTool | TextTool | RotoTool | ToggleSnapping => Place::Video,
            a if a.category() == "Animation" => Place::Animation,
            _ => Place::Everywhere,
        }
    }

    pub fn default_binding(self) -> Option<Binding> {
        use Action::*;
        let b = Binding::new;
        Some(match self {
            NewProject => b(Key::N).ctrl(),
            OpenProject => b(Key::O).ctrl(),
            SaveProject => b(Key::S).ctrl(),
            SaveProjectAs => b(Key::S).ctrl().shift(),
            ExportVideo => b(Key::M).ctrl(),
            ImportMedia => b(Key::I).ctrl(),
            Undo => b(Key::Z).ctrl(),
            Redo => b(Key::Y).ctrl(),
            CopyClips => b(Key::C).ctrl(),
            CutClips => b(Key::X).ctrl(),
            PasteClips => b(Key::V).ctrl(),
            PasteLook => b(Key::V).ctrl().shift(),
            DuplicateClips => b(Key::D).ctrl(),
            FreezeFrame => b(Key::F).shift(),
            AddTransition => b(Key::T).ctrl(),
            AddAdjustment => b(Key::A).ctrl().shift(),
            CutAtPlayhead => b(Key::C),
            Delete => b(Key::Delete),
            RippleDelete => b(Key::Delete).shift(),
            SelectAll => b(Key::A).ctrl(),
            Deselect => b(Key::Escape),
            PlayPause => b(Key::Space),
            StepBack => b(Key::ArrowLeft),
            StepForward => b(Key::ArrowRight),
            StepBack10 => b(Key::ArrowLeft).shift(),
            StepForward10 => b(Key::ArrowRight).shift(),
            GoToStart => b(Key::Home),
            GoToEnd => b(Key::End),
            SelectionTool => b(Key::V),
            RazorTool => b(Key::B),
            PenTool => b(Key::G),
            ShapeTool => b(Key::Q),
            TextTool => b(Key::T),
            RotoTool => b(Key::R),
            ToggleSnapping => b(Key::S),
            ZoomIn => b(Key::Equals),
            ZoomOut => b(Key::Minus),
            ZoomToFit => b(Key::Backslash),
            GroupLayers => b(Key::G).ctrl(),
            NewFrame => b(Key::N),
            DuplicateFrame => b(Key::N).shift(),
            BrushTool => b(Key::B),
            EraserTool => b(Key::E),
            SmudgeTool => b(Key::S),
            FillTool => b(Key::G),
            PathTool => b(Key::P),
            PickColor => b(Key::I),
            LassoTool => b(Key::L),
            TransformTool => b(Key::V),
            HandTool => b(Key::H),
            SwapColor => b(Key::X),
            DeselectArea => b(Key::D).ctrl(),
            InvertArea => b(Key::I).ctrl().shift(),
            DuplicateLayer => b(Key::J).ctrl(),
            MergeDown => b(Key::E).ctrl(),
            MirrorView => b(Key::H).shift(),
            ShowShortcuts => b(Key::F1),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Everywhere,
    Video,
    Animation,
}

impl Place {
    /// Two actions here can't share a key.
    fn meets(self, other: Place) -> bool {
        self == other || self == Place::Everywhere || other == Place::Everywhere
    }
}

/// A key plus exact modifiers. "Ctrl" means Cmd on macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Binding {
    pub fn new(key: Key) -> Self {
        Binding { key, ctrl: false, shift: false, alt: false }
    }
    pub fn ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }
    pub fn shift(mut self) -> Self {
        self.shift = true;
        self
    }

    pub fn from_event(key: Key, m: Modifiers) -> Self {
        Binding { key, ctrl: m.command || m.ctrl, shift: m.shift, alt: m.alt }
    }

    /// Exact match: Delete does not fire for Shift+Delete.
    pub fn matches(&self, key: Key, m: Modifiers) -> bool {
        *self == Binding::from_event(key, m)
    }

    fn join(&self, key_name: &str) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str(if cfg!(target_os = "macos") { "Cmd+" } else { "Ctrl+" });
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(key_name);
        s
    }

    /// For display, e.g. "Ctrl+Shift+S", "Shift+←".
    pub fn text(&self) -> String {
        let name = match self.key {
            Key::Space => "Space",
            Key::Delete => "Del",
            Key::Escape => "Esc",
            k => k.symbol_or_name(),
        };
        self.join(name)
    }

    /// For the settings file, e.g. "Ctrl+Shift+S", "Shift+ArrowLeft".
    fn to_config(self) -> String {
        self.join(self.key.name())
    }

    fn parse(s: &str) -> Option<Self> {
        let mut b = Binding::new(Key::A);
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part {
                "Ctrl" | "Cmd" => b.ctrl = true,
                "Shift" => b.shift = true,
                "Alt" => b.alt = true,
                // "Ctrl++" splits into an empty part; egui calls that key "Plus".
                "" => key = Some(Key::Plus),
                name => key = Some(Key::from_name(name)?),
            }
        }
        b.key = key?;
        Some(b)
    }
}

/// The key press behind an event. The system's clipboard keys arrive as events of their
/// own (on Windows that includes Shift+Del, which means "cut" there).
fn key_of(e: &egui::Event, now: Modifiers) -> Option<(Key, Modifiers)> {
    match e {
        egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
        egui::Event::Cut if now.shift && !now.command => Some((Key::Delete, Modifiers::SHIFT)),
        egui::Event::Copy => Some((Key::C, Modifiers::COMMAND)),
        egui::Event::Cut => Some((Key::X, Modifiers::COMMAND)),
        egui::Event::Paste(_) | egui::Event::PasteImage(_) => Some((Key::V, Modifiers::COMMAND)),
        _ => None,
    }
}

/// The user's shortcut assignments. `None` means the action has no shortcut.
pub struct Keymap {
    map: BTreeMap<Action, Option<Binding>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap { map: Action::ALL.iter().map(|a| (*a, a.default_binding())).collect() }
    }
}

impl Keymap {
    pub fn get(&self, a: Action) -> Option<Binding> {
        self.map.get(&a).copied().flatten()
    }

    /// Text for menus; empty when unassigned.
    pub fn text(&self, a: Action) -> String {
        self.get(a).map(|b| b.text()).unwrap_or_default()
    }

    pub fn is_default(&self, a: Action) -> bool {
        self.get(a) == a.default_binding()
    }

    /// The action already using `b` in the same place, other than `except`.
    pub fn conflict(&self, b: Binding, except: Action) -> Option<Action> {
        self.map.iter().find(|(a, v)| **a != except && **v == Some(b) && a.place().meets(except.place())).map(|(a, _)| *a)
    }

    /// Assigns `b` to `a`. Any other action that used `b` is unassigned and returned.
    pub fn set(&mut self, a: Action, b: Option<Binding>) -> Option<Action> {
        let stolen = b.and_then(|b| self.conflict(b, a));
        if let Some(other) = stolen {
            self.map.insert(other, None);
        }
        self.map.insert(a, b);
        stolen
    }

    pub fn reset(&mut self, a: Action) -> Option<Action> {
        self.set(a, a.default_binding())
    }

    pub fn reset_all(&mut self) {
        *self = Keymap::default();
    }

    /// Actions whose shortcut was pressed this frame, in order. `here`: the Animation
    /// workspace or the video edit.
    pub fn pressed(&self, ctx: &egui::Context, here: Place) -> Vec<Action> {
        ctx.input(|i| i.events.iter().filter_map(|e| key_of(e, i.modifiers)).filter_map(|(k, m)| self.action(k, m, here)).collect())
    }

    fn action(&self, key: Key, m: Modifiers, here: Place) -> Option<Action> {
        self.map.iter().find(|(a, b)| b.is_some_and(|b| b.matches(key, m)) && a.place().meets(here)).map(|(a, _)| *a)
    }

    pub fn path() -> Option<PathBuf> {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(base.join("Halos").join("shortcuts.ron"))
    }

    /// Defaults, overridden by whatever the settings file contains. Unknown or
    /// unparsable entries are ignored, so an old or hand-edited file can't break startup.
    pub fn load() -> Self {
        let mut km = Keymap::default();
        let Some(text) = Keymap::path().and_then(|p| std::fs::read_to_string(p).ok()) else { return km };
        let Ok(saved) = ron::from_str::<BTreeMap<String, String>>(&text) else { return km };
        for a in Action::ALL {
            if let Some(v) = saved.get(a.id()) {
                let b = if v.is_empty() { None } else { Binding::parse(v) };
                if v.is_empty() || b.is_some() {
                    km.map.insert(*a, b);
                }
            }
        }
        km
    }

    pub fn save(&self) -> Result<PathBuf, String> {
        let path = Keymap::path().ok_or("no settings folder found")?;
        let out: BTreeMap<&str, String> = self.map.iter().map(|(a, b)| (a.id(), b.map(|b| b.to_config()).unwrap_or_default())).collect();
        let text = ron::ser::to_string_pretty(&out, ron::ser::PrettyConfig::default()).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, text).map_err(|e| e.to_string())?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_no_duplicates() {
        let km = Keymap::default();
        for a in Action::ALL {
            if let Some(b) = km.get(*a) {
                assert_eq!(km.conflict(b, *a), None, "{a:?} shares {} with another action", b.text());
            }
        }
    }

    #[test]
    fn exact_modifier_match() {
        let del = Binding::new(Key::Delete);
        assert!(del.matches(Key::Delete, Modifiers::NONE));
        assert!(!del.matches(Key::Delete, Modifiers::SHIFT));
        assert!(Binding::new(Key::Delete).shift().matches(Key::Delete, Modifiers::SHIFT));
    }

    #[test]
    fn config_text_round_trips() {
        for a in Action::ALL {
            let b = a.default_binding().unwrap();
            assert_eq!(Binding::parse(&b.to_config()), Some(b), "{}", b.to_config());
        }
        assert_eq!(Binding::parse("Ctrl+Alt+Shift+K"), Some(Binding { key: Key::K, ctrl: true, shift: true, alt: true }));
        assert_eq!(Binding::parse("Ctrl+NotAKey"), None);
    }

    #[test]
    fn rebinding_steals_from_other_action() {
        let mut km = Keymap::default();
        let stolen = km.set(Action::Undo, Some(Binding::new(Key::C)));
        assert_eq!(stolen, Some(Action::CutAtPlayhead));
        assert_eq!(km.get(Action::CutAtPlayhead), None);
        assert_eq!(km.action(Key::C, Modifiers::NONE, Place::Video), Some(Action::Undo));
        km.reset_all();
        assert_eq!(km.get(Action::CutAtPlayhead), Action::CutAtPlayhead.default_binding());
    }

    #[test]
    fn a_key_can_do_one_thing_in_each_place() {
        let km = Keymap::default();
        let press = |k, m, here| km.action(k, m, here);
        assert_eq!(press(Key::B, Modifiers::NONE, Place::Animation), Some(Action::BrushTool));
        assert_eq!(press(Key::V, Modifiers::NONE, Place::Animation), Some(Action::TransformTool));
        assert_eq!(press(Key::V, Modifiers::NONE, Place::Video), Some(Action::SelectionTool));
        assert_eq!(press(Key::Z, Modifiers::COMMAND, Place::Animation), Some(Action::Undo));
        // No two defaults share a key in the same place.
        for a in Action::ALL {
            if let Some(b) = a.default_binding() {
                assert_eq!(km.conflict(b, *a), None, "{}", a.label());
            }
        }
    }

    #[test]
    fn clipboard_events_are_shortcuts() {
        let km = Keymap::default();
        let act = |e, m| key_of(&e, m).and_then(|(k, m)| km.action(k, m, Place::Video));
        assert_eq!(act(egui::Event::Copy, Modifiers::COMMAND), Some(Action::CopyClips));
        assert_eq!(act(egui::Event::Cut, Modifiers::COMMAND), Some(Action::CutClips));
        assert_eq!(act(egui::Event::Cut, Modifiers::SHIFT), Some(Action::RippleDelete));
        assert_eq!(act(egui::Event::Paste("x".into()), Modifiers::COMMAND), Some(Action::PasteClips));
    }
}
