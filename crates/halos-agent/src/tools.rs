//! Every Halos tool, as name + JSON schema + handler. The descriptions are written for
//! AI agents: they are the whole manual.

use halos_core::anim::{CURVE_POINTS, Curve};
use halos_core::drawing::SmoothingKind;
use halos_core::{ops, 
    AnimPath, BrushKind, DrawTool, Drawing, LayerItem, BezierPath, Clip, ClipSource, Ease, Edit, Effect, FillKind, Frame, FrameRate, Id, Marker, Mask, MediaItem, MediaKind, Param, PathPoint, Sequence, ShapeKind, ShapeStyle, Smooth,
    TitleStyle, Track, TrackKind, Transition,
};
use serde_json::{Map, Value, json};

use crate::Host;
use crate::time::{parse as parse_time, show as show_time};

/// Told to every agent when it connects (MCP `instructions`).
pub const INSTRUCTIONS: &str = "Halos is a video editor. These tools edit its project the way a person would in the app, each change one undo step.

Start with get_project: it lists tracks (top layer first), clips, media and the playhead. Ids are UUIDs; clips, tracks and media can also be named instead of an id when the name is unique.

Times: a number is frames; \"2.5s\" or {\"seconds\":2.5} is seconds; \"00:00:01:12\" is timecode (HH:MM:SS:FF). Clip-relative times say so; others are sequence times.

Layers: V1 is the top video track and draws over V2, V3... Audio tracks are A1, A2...

Coordinates: sequence pixels. A clip's position (transform.pos_x/pos_y) is its center's offset from the frame center, +x right, +y down. Mask points are in the clip's own layer pixels around its center, before its scale/rotation/position.

Shape morphing: add_shape, then add_effect \"shape_morph\" and keyframe its amount (effects.N.params.1) 0 -> 100 with curve \"bounce\".

Anything not covered by a dedicated tool: get_clip, then update_clip with a JSON merge patch, or apply_edits with raw edits (see describe). Animated values: set_property with keyframe:true, then set_curve for the curve between keyframes.

Look: every clip has color (color.exposure, contrast, highlights, shadows, temperature, tint, saturation, vibrance; lift/gamma/gain wheels through update_clip), crop, blend mode and effects; an adjustment layer (add_adjustment_layer) applies them to everything below. copy_look repeats a look on other clips. Join shots with set_transition.

Editing: set_speed (slow motion, reverse; smooth:true makes slow motion fluid, else frames repeat), freeze_frame, duplicate_clips; import_subtitles / export_subtitles for SRT and VTT. For vertical video, set_sequence to 1080x1920 and set clips' \"fit\" to \"Fill\", or use the blur_fill effect for a blurred background.

Sound: audio clips have volume_db, fades (audio_fade effect) and other audio_ effects. You can't listen, so check audio with audio_levels (peak/RMS dBFS over time of what playback and export hear; animation:true gives it per animation frame, to time drawings to the sound).

Audio Edit is a full audio editor of its own (voice cleaning, multitrack, effects, text editing, mixing): the sound_ tools, with get_sound_edit first. There all times are SECONDS, also plain numbers, and undo is sound_undo. To make somebody's voice sound good: sound_add the file (or from_video:true for the video's sound), sound_voice {\"fix\":true}, sound_measure to check, then sound_save (to_video:true puts it back on the video). To have another person say a recording with the same acting: sound_change_voice. Edit talking with sound_text (hear, then cut ums or phrases). You can't listen: check with sound_measure (loudness, problems) and sound_look (a picture by pitch).

Cutting somebody out of a video: rotoscope follows a subject through a clip from one rough box or outline (a small AI model, on any computer; the first time it needs the user's yes to a download). Look at several frames with snapshot afterwards; where the edge is off, correct it with edit_rotoscope and call rotoscope again from there. edit_rotoscope own_layer:true puts the subject above, so text can go behind them.

Lighting: set_light puts a movable light on any clip (Advance Lighting), shading it as if it had depth: x/y in percent across the clip, height, color, ambient, contrast. It works on every computer. For a photo or video, make_light_map has an AI model work out the true shapes in it first (needs a graphics card, and the user's yes to a download the first time). Keyframe x/y to sweep the light. Check with snapshot.

Lens flares: set_flare puts an Optical Flare on a clip, or on an adjustment layer for the whole scene: a `look` (warm_sun, blue_streak, soft_glow, starburst, old_lens, night_lamp), x/y in percent, brightness, size, color. Put it on a light that is in the picture.

Halos Encore is the name of all AI models in Halos together (light maps, rotoscope, speech to text, voice changer). Only the one in use is loaded, one at a time; encore lists them and what is still to download. Never download one without the user's yes.

Shadows: any clip (text, shape, picture) gets a shadow from the drop_shadow effect: add_effect {\"effect\":\"drop_shadow\",\"params\":[Distance px, Angle ° (135 = down-right), Radius px (softness), Intensity %, Red, Green, Blue]}, e.g. [12,135,16,60,0,0,0]. No shadow on titles unless the user asks for one; it is only for text whose color is close to what is behind it (white text over a bright sky). Text that already stands out (white on a dark background, or on a colored box like a label chip) gets none. Check with snapshot.

Animation (frame-by-frame drawing, the Animation workspace) is separate from the video edit, with its own frames, frame rate, playhead, sound and undo: get_animation, set_animation, add_frame / set_frame / delete_frame, add_layer / update_layer / remove_layer / group_layers (layers can be reordered, grouped, alpha locked or clipped to the layer below), set_background (color, paper texture or picture), set_onion, set_draw_tool, add_sound / remove_sound. Frame numbers start at 1; a frame's hold is how many animation frames it stays on screen. For a single picture (illustration, painting) use the same tools on one frame: new_project kind:\"drawing\". Draw on frames with draw (strokes: points, ellipse or rect, in canvas pixels from the top-left; brush vector_pen keeps lines as crisp vector paths), fill, move_drawing (move, resize, flip, turn, distort, warp), add_text, add_picture and clear_drawing. Work like in a painting app: line art on its own layer marked reference, color on a layer below with fill, shading on a clipped layer with blend multiply; select_area limits every change to an area; adjust_drawing changes color, blur and more; liquify pushes paint; set_guide mirrors strokes (symmetry) or keeps them on a grid or perspective; copy_drawing, duplicate_layer, merge_layers, change_canvas, pick_color, palettes (get_palettes, save_palette) and export_psd do the rest. add_frame with copy:true starts the next pose from the last one; snapshot shows a frame (no app needed). Clip and track tools always work on the video edit. The user's brush library (shared by every project): get_brushes lists built-in brushes, the user's own and their favorites; save_brush makes or changes a brush of their own (from a built-in brush, with its own settings and maybe a tip picture stamped along the line); delete_brush; set_favorite_brush. Use a brush of their own by its name, like a built-in one, in set_draw_tool and draw.

Characters (in the Animation workspace) are 2D drawings that turn and move like 3D: draw the same person, animal or object from a few sides, one page per side, and Halos makes every angle in between and bends the joints, also when only a forearm turns. new_character, then draw each page with the drawing tools (`frame` = page number, `layer` = part; keep eyes, shoulders and hips at the same height on every page; draw arms and legs as whole tubes with round ends that reach under the body), look at snapshot {\"page\":1,\"bones\":true} and fix joints with set_bone, then pose_character (swing, turn, tilt per bone; reach for hands and feet; expression) or animate_character (walk, wave, talk...) and look with snapshot {\"at\":12}. recolor_part changes a color on every page; character_talk moves the lips; use_character puts it in the video or the animation. While a character is open, the drawing tools work on its pages; get_animation goes back to the frame-by-frame animation.

Pictures (the Image workspace: photo editing, painting, pixel art) are separate too, with their own canvas and undo: new_image, open_image or get_image opens the picture, and from then on the drawing tools above (draw, fill, layers, select_area, move_drawing, adjust_drawing, add_text, change_canvas...) work on it, until an animation or clip tool is used. For photos: open_image, then adjust_layer (light, vibrance, temperature_tint, curves... or auto:true: layers that change the look without touching the picture), draw with tool heal or touch, remove_object, remove_background, layer_mask to hide parts without erasing, and save_image. Prefer adjust_layer and masks over adjust_drawing and erasing, so everything can be changed later. For pixel art: new_image {\"width\":32,\"height\":32,\"pixel_art\":true}, then draw_pixels with rows of letters (one character per pixel), get_image {\"pixels\":true} to read it back exactly, draw_shape, draw with ink lighten / darken / dither for shading, adjust_drawing outline and reduce_colors, and save_image with a scale. make_pixel_art turns a photo into pixel art. draw_shape and draw_gradient work on every canvas, and so does draw_path, the Pen: a path of corners and curves that is filled, outlined, selected or used as a mask.

See what you did: snapshot returns a picture of the frame (needs the Halos app open: launch_app). With the app open, edits appear live for the user; without it, edits apply to the project file in the background; save_project writes it (.hls holds the project and all its media).";

pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

pub(crate) fn tool(name: &'static str, description: &'static str, props: Value, required: &[&str]) -> ToolDef {
    ToolDef { name, description, schema: json!({ "type": "object", "properties": props, "required": required }) }
}

const TIME: &str = "Time: frames (number), \"1.5s\", {\"seconds\":1.5} or \"HH:MM:SS:FF\"";

pub(crate) fn t(desc: &str) -> Value {
    json!({ "description": format!("{desc}. {TIME}") })
}
pub(crate) fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}
pub(crate) fn n(desc: &str) -> Value {
    json!({ "type": "number", "description": desc })
}
pub(crate) fn b(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}
pub(crate) fn rgba(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "integer", "minimum": 0, "maximum": 255 }, "minItems": 3, "maxItems": 4, "description": format!("{desc}: [r,g,b] or [r,g,b,a], 0-255") })
}

pub fn list() -> Vec<ToolDef> {
    let mut v = base_list();
    // The rest of the drawing tools, right after the animation's.
    let at = v.iter().position(|t| t.name == "clear_drawing").map_or(v.len(), |i| i + 1);
    v.splice(at..at, crate::canvas_tools::list().into_iter().chain(crate::image_tools::list()).chain(crate::photo_tools::list()).chain(crate::character_tools::list()));
    let at = v.iter().position(|t| t.name == "set_light").map_or(v.len(), |i| i + 1);
    v.splice(at..at, crate::light_tools::list().into_iter().chain(crate::flare_tools::list()));
    let at = v.iter().position(|t| t.name == "remove_mask").map_or(v.len(), |i| i + 1);
    v.splice(at..at, crate::roto_tools::list());
    v.extend(crate::sound_tools::list());
    v.extend(crate::encore_tools::list());
    v
}

fn base_list() -> Vec<ToolDef> {
    let clip = s("Clip id, or its unique name");
    let track = s("Track id or name (V1 = top video track, A1 = first audio track)");
    let curve = json!({ "description": "\"linear\", \"ease_in_out\", \"ease_in\", \"ease_out\", \"overshoot\", \"bounce\" (springy), \"hold\", a bezier [x1,y1,x2,y2] (time across, progress up, like CSS cubic-bezier), or {\"points\":[[t,p],...]} to make the curve pass through extra anchors (t in 0..1 across, p progress)" });
    vec![
        tool("get_project", "Overview of the open project: sequence settings, tracks top layer first with their clips, media pool, folders, markers, playhead, selection, and whether it's live (app open) or headless. Call this first.", json!({}), &[]),
        tool("get_clip", "Everything about one clip as JSON (transform, crop, color, effects, masks, shape/title style, keyframes...), plus `properties`: every animatable value's path for set_property.", json!({ "clip": clip }), &["clip"]),
        tool("list_fonts", "Font families installed on this computer that titles can use (pass one as add_title's font, or set source.Title.style.font with update_clip). Each entry says which faces it has; a missing bold or italic face falls back to the nearest one.", json!({}), &[]),
        tool("describe", "Reference: example JSON for clip sources, raw edits, effects and transitions catalogs, shapes, title styles; topic lighting says which Advance Lighting qualities this computer can run.", json!({ "topic": json!({ "type": "string", "enum": ["clip", "edits", "effects", "transitions", "shapes", "title", "lighting"] }) }), &["topic"]),
        tool("new_project", "Start a new empty project (unsaved). Refused while the open project has unsaved changes: save_project first, or pass discard_changes:true only if the user said so.", json!({ "discard_changes": b("Throw away unsaved changes of the open project (only when the user asked)"), "name": s("Project name"), "width": n("Default 1920"), "height": n("Default 1080"), "fps": n("Frame rate, default 30 (23.976, 29.97, 59.94 and 120 work)"), "kind": json!({ "type": "string", "enum": ["video", "drawing", "animation", "image"], "description": "What the app opens it as: video (default), drawing (one picture in the Animation workspace: width and height are its canvas), animation, or image (the Image workspace, to paint, edit photos or make pixel art; then new_image or open_image starts the picture)" }) }), &[]),
        tool("open_project", "Open a .hls (or older .halos) project file. Refused while the open project has unsaved changes (the user may be editing it): save_project first, or pass discard_changes:true only if the user said to throw them away.", json!({ "path": s("Full path"), "discard_changes": b("Throw away unsaved changes of the open project (only when the user asked)") }), &["path"]),
        tool("save_project", "Save the project and all its media into one .hls file. Without a path, saves to the project's own file.", json!({ "path": s("Full path ending in .hls (optional once saved)") }), &[]),
        tool("import_media", "Add video, audio or picture files to the media pool (reads their length and size). Returns their media ids.", json!({ "paths": json!({ "type": "array", "items": { "type": "string" }, "description": "Full file paths" }), "folder": s("Media folder to put them in, e.g. \"Footage/Interviews\" (made if missing); default the root") }), &["paths"]),
        tool("replace_media", "Swap the file behind a media item for another of the same kind, usually its compressed copy, without changing anything edited: every clip, animation sound and background using it keeps its place, length, trims, effects, masks and keyframes (they point at the media id, which stays). A copy with the same shape keeps the old picture size, so a smaller-resolution copy fills the same space. E.g. {\"media\":\"interview.mp4\",\"path\":\"C:/Users/me/Documents/Compressed/interview_small.mp4\"}.", json!({ "media": s("Media id or name"), "path": s("Full path of the new file (same kind: video, sound or picture)") }), &["media", "path"]),
        tool("create_folder", "Make a media folder (and its parents). Use / between levels.", json!({ "path": s("e.g. \"Footage/B-roll\"") }), &["path"]),
        tool("move_media", "Put media items in a folder.", json!({ "media": json!({ "type": "array", "items": { "type": "string" }, "description": "Media ids or names" }), "folder": s("Folder path, \"\" = root") }), &["media", "folder"]),
        tool("delete_media", "Remove media items from the project, with everything made of them: their clips on the timeline (locked tracks too), their sounds in Audio Edit, and fills, backgrounds and light maps using them. The files on disk stay. If any is in use, nothing happens until confirm:true; the error says what would go, so tell the user first. undo brings the clips back with their media; an unused item has to be imported again. E.g. {\"media\":[\"old take.mp4\"],\"confirm\":true}.", json!({ "media": json!({ "type": "array", "items": { "type": "string" }, "description": "Media ids or names" }), "confirm": b("Needed when the media is in use") }), &["media"]),
        tool("delete_folder", "Remove a media folder with its subfolders and all media in them (as delete_media does; files on disk stay). If there is media inside, nothing happens until confirm:true; the error says what would go, so tell the user first. To keep the media, move_media it out before. E.g. {\"path\":\"Footage/Old\",\"confirm\":true}.", json!({ "path": s("Folder path, e.g. \"Footage/Old\""), "confirm": b("Needed when the folder has media in it") }), &["path"]),
        tool("add_media_clip", "Put a media item on the timeline. Video with sound gets a linked audio clip too. Without a track it goes on the top video track that's free there (a new top track if none is), audio on a free audio track.", json!({ "media": s("Media id or name"), "start": t("Sequence time; default the playhead"), "duration": t("Default the whole media (pictures: 5s)"), "source_in": t("Where in the media to start; default 0"), "track": track.clone(), "with_audio": b("Also place a video's sound (default true)") }), &["media"]),
        tool("add_title", "Add a text clip (sizes are px of a 1080-line frame; bold by default, no shadow). E.g. {\"text\":\"SALE\",\"size\":200,\"color\":[255,214,10],\"outline\":8,\"outline_color\":[0,0,0]}. Titles animate in and out by themselves: anim_in/anim_out = none, fade (default), slide_up, slide_left, pop (springy grow), typewriter, roll (credits); anim_seconds sets their length (default 0.5). Other style settings (line_spacing, shadow_*...) via update_clip on source.Title.style.", json!({ "anim_in": json!({ "type": "string", "enum": ["none", "fade", "slide_up", "slide_left", "pop", "typewriter", "roll"] }), "anim_out": json!({ "type": "string", "enum": ["none", "fade", "slide_up", "slide_left", "pop", "typewriter", "roll"] }), "anim_seconds": n("Length of the in and out animations, default 0.5"), "text": s("The text (\\n for new lines)"), "start": t("Default the playhead"), "duration": t("Default 5s"), "track": track.clone(), "x": n("Center offset from frame center, px"), "y": n("px, +down"), "size": n("Font size px (default 96)"), "color": rgba("Text color"), "font": s("Font family, e.g. \"Segoe UI\" (default), \"Bahnschrift\", \"Georgia\", \"Arial Black\" (list_fonts lists what is installed), or the path of a .ttf/.otf file. Families without a bold face draw bold titles in their regular face."), "bold": b("Default true"), "italic": b(""), "align": json!({ "type": "string", "enum": ["left", "center", "right"] }), "outline": n("Outline width px (0 = none)"), "outline_color": rgba("Default black"), "shadow": b("Adds a Drop Shadow effect (default false). Only when the user asks for one, or the text color is close to what is behind it (e.g. white text over bright footage) and it would be hard to read. Tune it like any effect: effects.N.params = [Distance px, Angle °, Radius px, Intensity %, Red, Green, Blue]"), "background": rgba("Box color behind the text (adds the box); the start color of a gradient box"), "background_fill": json!({ "type": "string", "enum": ["none", "solid", "linear", "radial", "media"], "description": "How the box is painted: none (no box), or (adds the box) a color, a linear gradient (background -> background_color2 at background_angle), a radial gradient (background in the middle fading to background_color2), or a picture (background_media)" }), "background_color2": rgba("Gradient end color"), "background_angle": n("Linear gradient direction, degrees (0 = left to right, 90 = top to bottom)"), "background_media": s("Media id or name of a picture or video filling the box (sets background_fill media)"), "background_radius": n("Box corner rounding px (default half the padding)"), "background_padding": n("Box padding px, default 24") }), &["text"]),
        tool("add_shape", "Add a vector shape clip: Rectangle, Ellipse, Triangle, Line, Polygon, Star or Arrow.", json!({ "kind": s("Shape kind"), "width": n("px, default 400"), "height": n("px, default 400"), "x": n("Center offset from frame center, px"), "y": n("px, +down"), "fill": rgba("Fill color"), "stroke": rgba("Outline color (adds an outline)"), "stroke_width": n("Outline width px"), "corner_radius": n("Rectangle corners, px"), "start": t("Default the playhead"), "duration": t("Default 5s"), "track": track.clone() }), &["kind"]),
        tool("add_solid", "Add a solid color clip covering the frame.", json!({ "color": rgba("Color"), "start": t("Default the playhead"), "duration": t("Default 5s"), "track": track.clone() }), &["color"]),
        tool("add_adjustment_layer", "Add an adjustment layer: an empty clip above the others whose color, crop, masks and effects change everything below it while it lasts (its opacity is how strong). Add it, then use set_property (color.exposure...) or add_effect on it. E.g. {\"start\":0,\"duration\":\"10s\"}.", json!({ "start": t("Default the playhead"), "duration": t("Default 5s"), "name": s("Default \"Adjustment\"") }), &[]),
        tool("duplicate_clips", "Copy clips (linked sound too if listed) to another time, keeping their layout. Nothing is overwritten: a copy goes to a free track if its own is taken. E.g. {\"clips\":[\"Logo\"],\"at\":\"12s\"}.", json!({ "clips": json!({ "type": "array", "items": { "type": "string" }, "description": "Clip ids or names" }), "at": t("Where the first copy starts; default right after the clips") }), &["clips"]),
        tool("copy_look", "Give clips the look of another clip: placement, fit, crop, blend, color and effects; between sound clips: volume, fades and audio effects. Length, content and transitions stay.", json!({ "from": s("Clip id or name to copy from"), "to": json!({ "type": "array", "items": { "type": "string" }, "description": "Clips that get it" }) }), &["from", "to"]),
        tool("set_speed", "Play a video or sound clip faster, slower or backwards. Its length changes to match, linked clips follow and later clips on those tracks move along. For slow motion of a video set smooth:true: it makes new pictures between the video's frames by following how things move, in playback and export, where a slowed clip otherwise repeats frames and stutters. Cuts inside the clip stay cuts. E.g. {\"clip\":\"Run\",\"speed\":25,\"smooth\":true}. Very fast or tangled movement can warp: check with snapshot between frames, and use \"blend\" or off if it does. It is the smooth_slowmo effect of the clip.", json!({ "clip": clip.clone(), "speed": n("Percent, 5-2000: 100 = normal, 200 = twice as fast; default stays as it is"), "reverse": b("Play backwards; default stays as it is"), "smooth": json!({ "type": ["boolean", "string"], "enum": [true, false, "motion", "blend", "off"], "description": "Fluid slow motion, for speeds below 100: true or \"motion\" follows the movement (best), \"blend\" only mixes neighboring frames (lighter, moving things look double), false removes it. Default stays as it is" }) }), &["clip"]),
        tool("freeze_frame", "Hold a video clip's picture still at a time: cuts there and puts in a still frame; what follows moves later.", json!({ "clip": clip.clone(), "at": t("Which moment, in sequence time; default the playhead"), "duration": t("How long it holds; default 2s") }), &["clip"]),
        tool("import_subtitles", "Put subtitles on their own new top track, one title clip per line, centered near the bottom (move or restyle them like any title). Give a file (.srt or .vtt), or the text itself in either format, e.g. {\"text\":\"1\\n00:00:01,000 --> 00:00:03,000\\nHello!\"}.", json!({ "path": s("Path of an .srt or .vtt file"), "text": s("Or SRT/VTT text"), "at": t("Sequence time of the subtitles' 0:00; default 0"), "size": n("Text size, px of a 1080-line frame"), "color": rgba("Text color") }), &[]),
        tool("export_subtitles", "Save the titles as an .srt subtitle file (replaces the file if it exists): the Subtitles track, or the given one.", json!({ "path": s("Path ending in .srt"), "track": s("Track id or name") }), &["path"]),
        tool("update_clip", "Change any clip settings with a JSON merge patch (RFC 7386) on the clip's JSON from get_clip: objects merge, arrays and values replace, null removes. E.g. {\"name\":\"Intro\",\"transform\":{\"opacity\":{\"value\":50}},\"blend\":\"Screen\"}. Resize a shape (px): {\"source\":{\"Shape\":{\"style\":{\"width\":600,\"height\":200}}}}.", json!({ "clip": clip.clone(), "patch": json!({ "type": "object", "description": "Merge patch" }) }), &["clip", "patch"]),
        tool("move_clip", "Move a clip in time and/or to another track (linked clips follow).", json!({ "clip": clip.clone(), "start": t("New sequence start"), "track": track.clone() }), &["clip"]),
        tool("trim_clip", "Change where a clip starts and/or ends on the sequence (its content stays in place, like dragging an edge).", json!({ "clip": clip.clone(), "start": t("New start edge"), "end": t("New end edge") }), &["clip"]),
        tool("split", "Cut at a time: one clip, or every clip under it.", json!({ "at": t("Where to cut"), "clip": s("Only this clip (default: all unlocked tracks)") }), &["at"]),
        tool("delete_clips", "Remove clips. ripple:true closes the gap.", json!({ "clips": json!({ "type": "array", "items": { "type": "string" } }), "ripple": b("Pull later clips left") }), &["clips"]),
        tool("set_property", "Set an animatable value (path from get_clip's properties, e.g. transform.scale, transform.opacity, crop.left, color.exposure, effects.0.params.2). keyframe:true (or a value that's already animated) sets a keyframe at `at`; otherwise sets the constant value.", json!({ "clip": clip.clone(), "property": s("Value path"), "value": n("New value"), "at": t("Sequence time of the keyframe; default the playhead"), "keyframe": b("Animate: add/update a keyframe"), "curve": curve.clone() }), &["clip", "property", "value"]),
        tool("remove_keyframe", "Delete a value's keyframe at a time (all its keyframes with all:true, keeping the value there).", json!({ "clip": clip.clone(), "property": s("Value path"), "at": t("Sequence time; default the playhead"), "all": b("Remove the animation") }), &["clip", "property"]),
        tool("move_keyframe", "Move a keyframe to another time, with its value and curve (as dragging its diamond on the timeline does). Give `property` for one value, `mask` for a mask's shape, or neither for all of the clip's values that have a keyframe at `at`. One of the same value already at `to` is replaced. `to` must be inside the clip. E.g. {\"clip\":\"Rectangle\",\"at\":\"1s\",\"to\":\"2.5s\"}.", json!({ "clip": clip.clone(), "at": t("Sequence time it is at"), "to": t("Sequence time to move it to"), "property": s("Value path; only this value's keyframe"), "mask": s("Mask id or name: its shape's keyframe") }), &["clip", "at", "to"]),
        tool("set_curve", "Shape how a value moves from the keyframe at/before `at` to the next keyframe (each stretch between keyframes has its own curve, as in the Graph tab). Give `property` for a number value, or `mask` for a mask's shape (path morph). Overshooting curves (progress above 1) make bouncy motion.", json!({ "clip": clip.clone(), "property": s("Value path"), "mask": s("Mask id or name: curve its path morph instead"), "at": t("A sequence time within the stretch; default the playhead"), "curve": curve }), &["clip", "curve"]),
        tool("add_mask", "Cut a clip to a shape: points of a closed path in the clip's layer pixels (around its center). Anything outside is hidden (inside, with invert). Points may be [x,y] or {\"pos\":[x,y],\"in\":[dx,dy],\"out\":[dx,dy]} for curves.", json!({ "clip": clip.clone(), "points": json!({ "type": "array", "description": "At least 3 points" }), "name": s("Default \"Mask N\""), "feather": n("Soft edge px"), "invert": b("Hide the inside instead") }), &["clip", "points"]),
        tool("set_mask_path", "Replace a mask's points; with keyframe:true it becomes a keyframe at `at` (same number of points in every keyframe makes it morph).", json!({ "clip": clip.clone(), "mask": s("Mask id or name"), "points": json!({ "type": "array" }), "at": t("Default the playhead"), "keyframe": b("Animate the path") }), &["clip", "mask", "points"]),
        tool("remove_mask", "Delete a mask from a clip.", json!({ "clip": clip.clone(), "mask": s("Mask id or name") }), &["clip", "mask"]),
        tool("add_effect", "Add an effect from the catalog (describe topic:effects; Glow, blurs, keying, stylize, LUT, sound...) to a clip. Picture effects go on video-track clips, sound effects (audio_...: EQ, compressor, reverb, voice, noise removal, fade) on audio-track clips. The lut effect needs `file`. Its params become effects.N.params.M properties to set or keyframe with set_property. Shape Morph (\"shape_morph\", on shape clips) turns the shape into another: params [into (0 Circle, 1 Square, 2 Rounded Square, 3 Triangle, 4 Diamond, 5 Star, 6 Hexagon), amount %]; keyframe amount 0 -> 100 with curve \"bounce\" for a springy morph.", json!({ "clip": clip.clone(), "effect": s("Effect id"), "params": json!({ "type": "array", "items": { "type": "number" }, "description": "Values in catalog order (default the catalog defaults)" }), "file": s("For lut: path of a .cube file") }), &["clip", "effect"]),
        tool("set_light", "Advance Lighting: a light you can move over a clip, as if the picture had depth (relighting). Adds the effect to the clip, or changes the one it has; only what you give changes. `x`/`y` place the light across the clip in percent (0,0 its top-left corner, 100,100 bottom-right; outside that is allowed), `height` lifts it off the surface (percent of the clip's half diagonal: low = raking light with strong shading, high = flat and even), `intensity` percent, `color` [r,g,b], `falloff` 0-100 (how fast it dims with distance), `ambient` 0-100 (how bright unlit parts stay), `contrast` 0-100 (100 = hard cel-shaded edge), `shine` 0-100 (glossy highlight). The surface: by default it is worked out from the picture itself (`roundness` px: how far in from the outline it curves; `detail` 0-100: how much brighter parts stand out; `depth` percent: how strong the relief is), which suits cut-out characters, titles and shapes best. `map` names a project picture or video that is a normal map of the clip (same framing and timing) for a true surface; \"none\" goes back. `quality`: standard (any computer), high or detailed (an AI-made map: make it with make_light_map, which also sets the quality; without one it is drawn as standard, as the reply's `lighting` says). With keyframe:true the numbers are keyframed at `at`, to move the light over time. The effect's values are also effects.N.params.M for set_property. Check with snapshot. E.g. {\"clip\":\"Hero\",\"x\":15,\"y\":20,\"height\":35,\"color\":[255,190,120],\"ambient\":25}.", json!({ "clip": clip.clone(), "x": n("Light across the clip, percent"), "y": n("Light down the clip, percent"), "height": n("Percent, 1-300"), "intensity": n("Percent, 0-400"), "color": json!({ "type": "array", "items": { "type": "number" }, "description": "[r, g, b] 0-255" }), "falloff": n("0-100"), "contrast": n("0-100"), "ambient": n("0-100"), "depth": n("Percent, 0-400"), "roundness": n("px of a 1080-line frame, 0-200"), "detail": n("0-100"), "shine": n("0-100"), "quality": json!({ "type": "string", "enum": ["standard", "high", "detailed"] }), "map": s("Media id or name of a normal map, or \"none\""), "flip_map_y": b("The map's green points down"), "on": b("Switch the effect on or off"), "at": t("Sequence time of the keyframe; default the playhead"), "keyframe": b("Keyframe the numbers given") }), &["clip"]),
        tool("set_transition", "Put a transition on a clip's start or end, or remove it (describe topic:transitions lists them: cross_dissolve, dip_black, wipe, push, zoom...). On a cut between two touching clips it joins them; on a free edge the clip comes from or goes to what's below. On audio clips any transition is a fade. To change one that is there, leave out what stays. A dissolve or wipe between the two halves of a clip that was only split can't be seen (both sides show the same picture): trim a side, or use dip, push, zoom or blur. E.g. {\"clip\":\"Shot 1\",\"edge\":\"out\",\"transition\":\"cross_dissolve\",\"duration\":\"0.5s\"}, then {\"clip\":\"Shot 1\",\"edge\":\"out\",\"speed\":\"smooth\"}.", json!({ "clip": clip.clone(), "edge": json!({ "type": "string", "enum": ["in", "out"] }), "transition": s("Transition id, or \"none\". Needed when there is none yet"), "duration": t("Default 1s"), "speed": json!({ "type": "string", "enum": ["steady", "smooth", "fast_start", "fast_end"], "description": "How it speeds up and slows down (default steady)" }), "params": json!({ "type": "array", "items": { "type": "number" }, "description": "Its settings in catalog order (default the catalog defaults)" }) }), &["clip", "edge"]),
        tool("add_track", "Add a video or audio track.", json!({ "kind": json!({ "type": "string", "enum": ["video", "audio"] }), "position": json!({ "type": "string", "enum": ["top", "bottom"], "description": "Video: top = new top layer (default). Audio: always after the others" }), "name": s("Custom name (default V#/A#)") }), &["kind"]),
        tool("update_track", "Rename, lock, hide/show (enabled), solo or recolor a track.", json!({ "track": track.clone(), "name": s(""), "locked": b(""), "enabled": b("Visible/audible"), "solo": b(""), "color": rgba("Track color, or null for default") }), &["track"]),
        tool("remove_track", "Delete a track and its clips.", json!({ "track": track }), &["track"]),
        tool("set_sequence", "Change the sequence name, size or frame rate (changing the rate re-times clips).", json!({ "name": s(""), "width": n(""), "height": n(""), "fps": n("") }), &[]),
        tool("add_marker", "Add a timeline marker.", json!({ "at": t("Default the playhead"), "name": s(""), "color": rgba("Default yellow") }), &[]),
        tool("remove_marker", "Delete the marker at a time.", json!({ "at": t("") }), &["at"]),
        tool("set_in_out", "Set or clear (null) the In and Out points.", json!({ "in": t("Or null"), "out": t("Or null") }), &[]),
        tool("set_playhead", "Move the playhead.", json!({ "at": t("") }), &["at"]),
        tool("select", "Select clips (as if clicked).", json!({ "clips": json!({ "type": "array", "items": { "type": "string" } }) }), &["clips"]),
        tool("undo", "Undo the last edit.", json!({}), &[]),
        tool("redo", "Redo.", json!({}), &[]),
        tool("apply_edits", "Low-level: apply raw edits (JSON of halos_core::Edit, see describe topic:edits) as one all-or-nothing undo step.", json!({ "edits": json!({ "type": "array" }) }), &["edits"]),
        tool("snapshot", "A PNG of the sequence picture at a time, to check your work visually. Needs the Halos app open (launch_app), except for the animation (after any animation tool) and the picture of the Image workspace (after any image tool; small pixel art is enlarged): they render without the app, on its background (set_background), without onion skin. For an open character it shows the pose at `at` (its Animate screen), or the `page` as drawn; `bones`:true draws its bones.", json!({ "at": t("Default the playhead"), "max_width": n("Default 960"), "page": n("Character: this page as drawn, from 1"), "bones": b("Character: show the bones") }), &[]),
        tool("audio_levels", "Measure how loud the sound is over time: the same mix playback and export hear (audio tracks, mute/solo, clip volume and volume keyframes). You can't listen, so use this to check that music or a sound is there, that a fade works, or that nothing clips (peak above 0 dBFS). Returns peak and average (RMS) dBFS per step; -120 means silence. E.g. {\"from\":\"0s\",\"to\":\"5s\",\"step\":0.5}. With animation:true it measures the animation's sound (what the user sees as its waveform under the frames), one step per animation frame by default, and each level says which drawing `frame` (1-based) is on screen then: use it to time poses to beats or mouth shapes to speech, e.g. {\"animation\":true} and draw open mouths on frames whose peak_db is above -20.", json!({ "from": t("Default 0"), "to": t("Default the end of the sequence; at most 10 minutes after from"), "step": n("Seconds per measurement, default 0.5, or one animation frame with animation:true (at least 0.01)"), "animation": b("Measure the animation's sound instead of the open sequence's; levels also give the drawing frame") }), &[]),
        tool("export_video", "Export the sequence: video (mp4, mp4_hevc, mov_prores, webm), animation (gif, png_sequence), one picture (png, jpg: the frame at `at`, default the playhead) or sound only (wav, mp3, m4a). The same settings as the app's Export page. Pictures are rendered by the Halos app, so every format except sound needs it open (launch_app); sound-only formats also work without it. Returns when the file is written (video: about 2-4x real time at 1080p). The format comes from `format`, else from the path's extension (.png means one frame). Unset size and frame rate follow the sequence. For an animation, `transparent`:true omits its background (png, png_sequence, gif, webm, mov_prores). Examples: {\"path\":\"C:/Videos/ad.mp4\"}; {\"path\":\"C:/Videos/ad.mp4\",\"height\":720,\"quality\":\"small\"}; {\"path\":\"C:/Videos/loop.gif\",\"height\":480,\"fps\":15,\"from\":\"2s\",\"to\":\"6s\"}; {\"path\":\"C:/Videos/sprite.png\",\"transparent\":true}; {\"path\":\"C:/Videos/music.mp3\"}.", json!({ "path": s("Absolute path to write (overwritten if it exists). A png_sequence writes name_00001.png, name_00002.png, ... next to it"), "format": json!({ "type": "string", "enum": halos_export::Format::ALL.map(|f| f.id()), "description": "Default: from the path's extension" }), "height": n("Output height px, width keeps the sequence's shape (default the sequence size), e.g. 2160, 1080, 720, 480"), "fps": n("Frames per second (default the sequence's)"), "quality": json!({ "type": "string", "enum": ["high", "medium", "small"], "description": "Default high; small = smallest file" }), "audio": b("Include the sound in a video (default true)"), "audio_kbps": n("Sound bitrate, default 192 (AAC/MP3/Opus)"), "transparent": b("Animation only: export with a transparent background instead of its background (png, png_sequence, gif, webm, mov_prores)"), "from": t("Start (default: in point, or 0)"), "to": t("End, exclusive (default: out point, or the end of the last clip)"), "at": t("png/jpg: which frame (default the playhead)") }), &["path"]),
        tool("get_animation", "The frame-by-frame animation (the Animation workspace) of the open sequence: frames in order (number from 1, hold = how many sequence frames it stays on screen, start time), the current frame (under the playhead), layers (top first) and which one is active, onion skin, the drawing tool, brush, brush_size (px) and brush_opacity (%) and color, every brush with what it looks like, and its sound clips. A sequence becomes an animation with one frame and one layer the first time a frame or layer tool is used. It is separate from the video edit: its own frames, frame rate, playhead, sound and undo history (animation tools open it, like the Animation workspace; clip and track tools go back to the video edit). Sound: import_media, then add_sound. Each frame lists the layers drawn on (`drawn`) and how many Vector Pen strokes each has (`vector_strokes`, when any). Draw with draw, fill, move_drawing and clear_drawing; look at a frame with snapshot.", json!({}), &[]),
        tool("draw", "Draw strokes on an animation frame, as one undo step: like dragging the pen. Coordinates are canvas pixels from the TOP-LEFT corner of the animation (x right, y down; the canvas is get_animation `size`), not the video edit's centered coordinates. Each stroke is `points` (a polyline: [[x,y],...] or [[x,y,pressure],...], pressure 0-1, default 1; more pressure = thicker/darker for most brushes; `pressure`:true makes any brush answer to it, false none, {sensitivity,size,opacity} says how (see set_draw_tool), default the brush's own setting), or a shape: `ellipse` [cx,cy,rx,ry] or `rect` [x,y,w,h] (outlines; use fill to color them in). `smooth`:true draws a smooth curve through the points, so a few points make a curve. Unset options follow the current drawing tool (set_draw_tool). Drawing guides count too: with symmetry on (set_guide) every stroke is mirrored, and grid or perspective lines steer it. With a selection (select_area) only what's inside it changes. Tools: brush (with a brush: pencil, soft_pencil, colored_pencil, ink, hard_pen, soft_pen, marker, paint, dry_brush, bristle, airbrush, watercolor, charcoal, grunge, vector_pen), eraser, blur, smudge, clone (paints with the picture around `from` [x,y], to repeat or cover a spot), and for photos heal (what it passes over is filled in from around it: spots, dust, wires) and touch (`touch`: lighten, darken, vivid, fade or sharpen what's there, softly; `opacity` is how much). `mask`:true paints on the layer's mask instead: it hides the layer there, `show`:true brings it back (layer_mask). vector_pen keeps the line as a vector path, not pixels: crisp at any zoom, above the layer's painted pixels; `smooth` curves stay smooth, otherwise corners stay sharp; the eraser cuts vector lines (what it touches goes) and fill stops at them and colors under them. Example, a face on frame 1: {\"frame\":1,\"strokes\":[{\"ellipse\":[960,540,200,240],\"brush\":\"ink\",\"size\":10,\"color\":[20,20,20]},{\"points\":[[880,620],[960,670],[1040,620]],\"smooth\":true}]}. Then snapshot to look at it. While the Image workspace's picture is open (get_image) it draws on that instead. On pixel art every stroke is made with the pixel pen: [x,y] is a pixel, `size` is 1-64 px, brushes don't matter, and `ink` is paint, lighten, darken (shades what's there) or dither; draw_pixels sets exact pixels.", json!({
            "strokes": json!({ "type": "array", "description": "Strokes in order; each {points | ellipse | rect, smooth, tool, brush, color, size, opacity, pressure, edge, touch, show}", "items": { "type": "object" } }),
            "mask": b("Paint on the layer's mask: hides"),
            "show": b("With mask: brings back"),
            "touch": json!({ "type": "string", "enum": halos_core::Touch::ALL.map(|t| t.name()) }),
            "points": json!({ "type": "array", "description": "One stroke, instead of `strokes`", "items": { "type": "array", "items": { "type": "number" } } }),
            "ellipse": json!({ "type": "array", "items": { "type": "number" }, "description": "One ellipse stroke [cx,cy,rx,ry]" }),
            "rect": json!({ "type": "array", "items": { "type": "number" }, "description": "One rectangle stroke [x,y,w,h]" }),
            "smooth": b("Curve through the points (default false: straight segments)"),
            "tool": json!({ "type": "string", "enum": ["brush", "eraser", "blur", "smudge", "clone"] }),
            "from": json!({ "type": "array", "items": { "type": "number" }, "description": "For the clone tool: [x, y] of the spot that is copied to the stroke's first point" }),
            "brush": s("A built-in brush (pencil, soft_pencil, colored_pencil, ink, hard_pen, soft_pen, marker, paint, dry_brush, bristle, airbrush, watercolor, charcoal, grunge, vector_pen) or the name of one of the user's own (get_brushes)"),
            "color": rgba("Default the current color"),
            "size": n("Brush diameter in canvas px at full pressure, default the current size"),
            "ink": json!({ "type": "string", "enum": ["paint", "lighten", "darken", "dither"], "description": "Pixel art only; default the current one" }),
            "opacity": n("Percent 1-100, default the current opacity"),
            "pressure": json!({ "description": "The brush answers to the points' pressure: true, false, or {sensitivity, size, opacity} 0-100; default as set for the brush" }),
            "edge": n("How sharp the brush's edge is: 0 soft, 100 sharp; default as set for the brush"),
            "frame": n("Frame number from 1, default the current frame"),
            "layer": s("Layer id or name, default the active layer"),
        }), &[]),
        tool("fill", "Bucket fill on an animation frame: the area around (x, y) in canvas pixels (from the top-left) of similar color on the layer becomes `color`, stopping at lines; it also fills under the lines' soft edges. Lines on other layers stop it when that layer is a reference (update_layer reference:true, for line art above the color layer) or with `all_layers`:true. `gap` closes breaks in the lines up to that many px, so color doesn't leak out. Draw a closed outline first (draw), then fill inside it. E.g. {\"x\":960,\"y\":540,\"color\":[250,214,10]}.", json!({ "x": n("px from the left"), "y": n("px from the top"), "color": rgba("Default the current color"), "tolerance": n("Percent 0-100 of color difference still filled, default 12 (0 on pixel art)"), "gap": n("Breaks in lines up to this many px are closed, 0-60, default 0"), "all_layers": b("Lines on every visible layer stop it"), "similar": b("Every spot of that color on the layer, not only the area at x, y"), "mask": b("Hide the area on the layer's mask instead of coloring it"), "show": b("With mask: bring it back"), "frame": n("Frame number from 1, default the current frame"), "layer": s("Layer id or name, default the active layer") }), &["x", "y"]),
        tool("clear_drawing", "Erase everything drawn on an animation frame: on one layer, or on all layers if `layer` is left out (only inside the selection, if there is one).", json!({ "frame": n("Frame number from 1, default the current frame"), "layer": s("Layer id or name; default every layer") }), &[]),
        tool("set_animation", "Frame rate and canvas size of the animation (its own, apart from the video edit). Holds stay in frames, so a higher fps plays faster. Frame rate 1-120 fps; the app offers 6, 8, 12, 15, 24, 25, 30 and 60 (12 or 24 is usual; 24 with holds of 2 is animating on twos). Sizes used for animated shows and shorts: 1920x1080 (HD, TV and streaming), 3840x2160 (4K UHD), 1998x1080 (2K Flat, 1.85:1 cinema), 2048x858 (2K Scope, 2.39:1 cinema), 2048x1080 (2K DCI), 4096x2160 (4K DCI), 1920x804 (2.39:1 widescreen HD), 1080x1920 (vertical). `play` is what the app does at the end: loop, ping_pong (back and forth) or once. E.g. {\"fps\":12} or {\"width\":1998,\"height\":1080}.", json!({ "fps": n("Frames per second, 1-120, e.g. 12 or 24"), "width": n("px"), "height": n("px"), "play": json!({ "type": "string", "enum": ["loop", "ping_pong", "once"] }), "size": json!({ "description": "[width, height] px, like get_animation's `size` (instead of width and height)" }) }), &[]),
        tool("add_sound", "Put a sound under the animation (music or a voice to animate to), on its own sound bar; import_media the file first. E.g. {\"media\":\"song.mp3\"}.", json!({ "media": s("Media id or name (audio, or a video with sound)"), "start": t("Where in the animation it starts, default 0") }), &["media"]),
        tool("remove_sound", "Take a sound away from the animation (the media stays in the pool).", json!({ "clip": s("Sound clip id or name, from get_animation") }), &["clip"]),
        tool("add_frame", "Add a frame to the animation, after `after` (default the current frame), and move the playhead to it. It starts blank, or with `copy`:true a copy of the drawing of the frame it goes after (to change it a little: the next pose). E.g. {\"hold\":2} adds a frame that stays on for 2 sequence frames (\"on twos\").", json!({ "after": n("Frame number (from 1) it goes after; 0 = first. Default the current frame"), "hold": n("Sequence frames it stays on screen, default 1 (with copy: the copied frame's)"), "copy": b("Copy the drawing of the frame it goes after") }), &[]),
        tool("set_frame", "Change an animation frame's hold (how many sequence frames it stays on screen), copy all layers from another frame into it (`copy_from`), move it to another place in the order (`to`), and/or go to it (playhead to its start). E.g. {\"frame\":3,\"hold\":2} or {\"frame\":2,\"copy_from\":1} or {\"frame\":1,\"go\":true}.", json!({ "frame": n("Frame number, from 1"), "hold": n("At least 1"), "to": n("New frame number: where it goes in the order"), "copy_from": n("Copy all layers (pixels and vector strokes) from this frame number (from 1) into `frame`"), "go": b("Move the playhead to it") }), &["frame"]),
        tool("delete_frame", "Delete an animation frame (the last one stays).", json!({ "frame": n("Frame number, from 1") }), &["frame"]),
        tool("add_layer", "Add a layer to the animation (every frame has it) and make it the active layer. Goes above `above` (default the active layer).", json!({ "name": s("Default \"Layer N\""), "above": s("Layer id or name") }), &[]),
        tool("update_layer", "Change an animation layer or layer group: rename, show/hide, lock, opacity (0-100 %), alpha lock, clip to the layer below, reorder, or make it the active layer (the one drawing goes on). Alpha lock: painting (brush, eraser, blur, smudge, fill, draw) only recolors what's already drawn on the layer, never adds or removes paint. Clip: paint goes only over the drawing of the layer below (the first layer below it in its group that isn't clipped itself), like a sub layer of it. Vector Pen lines on such a layer are kept as pixels inside the limit. `blend` is how the layer mixes with those below (multiply for shadows, screen or add for light, overlay, color...). `reference`: fills on other layers stop at this layer's lines. `still`: one drawing shared by every frame (a background), shown and changed on all of them; turning it on uses the current frame's drawing. Reorder (top = drawn over the rest): `move` one step up/down among the items of its group, `above` puts it just above another layer or group (joining that one's group), `into` puts it at the bottom of a group (\"\" = out of any group, at the very bottom). A layer takes the layers clipped to it along when it moves or is grouped. Groups take name, visible, move, above and into; hiding a group hides its layers. E.g. {\"layer\":\"Shading\",\"clip\":true} or {\"layer\":\"Sky\",\"above\":\"Ground\"}.", json!({ "layer": s("Layer or group id or name"), "name": s(""), "visible": b(""), "locked": b(""), "opacity": n("Percent 0-100"), "alpha_lock": b("Paint only over what's drawn on this layer"), "clip": b("Paint only over the layer below's drawing"), "blend": json!({ "type": "string", "enum": crate::canvas_tools::blend_names() }), "reference": b("Its lines stop fills on other layers"), "still": b("The same drawing on every frame"), "move": json!({ "type": "string", "enum": ["up", "down"], "description": "Up = toward the top" }), "above": s("Layer or group to go just above"), "into": s("Group to go into (at its bottom); \"\" = out of any group"), "active": b("Make it the active layer") }), &["layer"]),
        tool("remove_layer", "Delete an animation layer, or a group with its layers (one layer always stays).", json!({ "layer": s("Layer or group id or name") }), &["layer"]),
        tool("group_layers", "Put animation layers and/or groups into a new group (a folder in the Layers card, like Ctrl+G in the app), where the top one of them was; groups can hold groups. Give one group alone and `ungroup`:true to take it apart (its layers stay where they are). E.g. {\"layers\":[\"Eyes\",\"Mouth\"],\"name\":\"Face\"} or {\"layers\":[\"Face\"],\"ungroup\":true}.", json!({ "layers": json!({ "type": "array", "items": { "type": "string" }, "description": "Layer and group ids or names" }), "name": s("Group name (default \"Group N\")"), "ungroup": b("Take the one group given apart") }), &["layers"]),
        tool("set_background", "What the animation is drawn on (its background), as one undo step. Give one of: `color` [r,g,b] (plain color; default paper is [250,249,245]); `texture`, a preset: paper (off-white with a fine fiber grain), rough_paper (bumpy watercolor paper), kraft (brown packing paper), canvas (woven), grid (graph paper, blue squares every 32 px), lined (notebook lines every 32 px), dots (dot grid), chalkboard (dark green-gray; draw on it with light colors); or `picture`, a PNG/JPEG file path or a picture already in the project's media (name or id), which covers the whole canvas (filled and centered, cropped, never stretched). The background isn't a layer: the eraser shows it again, and fill treats it as empty. snapshot shows it. E.g. {\"texture\":\"kraft\"} or {\"picture\":\"C:/art/sky.png\"} or {\"color\":[20,24,40]}. `transparent`:true is no background at all (shown as a checkerboard), so saved pictures are see-through.", json!({ "transparent": b("No background"), "color": rgba("A plain color"), "texture": json!({ "type": "string", "enum": halos_core::backdrop::PaperTexture::ALL.map(|t| t.name()) }), "picture": s("A PNG/JPEG path (imported into the project's media) or a picture media name or id") }), &[]),
        tool("set_onion", "Onion skin of the animation: faint copies of nearby frames shown while drawing. E.g. {\"on\":true,\"before\":2,\"after\":1,\"opacity\":40}.", json!({ "on": b(""), "before": n("Frames shown before the current one, 0-12"), "after": n("Frames shown after, 0-12"), "opacity": n("Percent 0-100, of the nearest frame"), "faded": b("Show them faded in their own colors instead of tinted"), "front": b("Characters: also show the front page") }), &[]),
        tool("set_draw_tool", "Pick the drawing tool of the Animation and Image workspaces, brush and/or color. Tools: select (move and transform), hand (move the canvas), brush, eraser, fill, blur, smudge, lasso, eyedropper, liquify, clone, shape, gradient, pen (pictures: the user draws a path; you use draw_path), heal, touch (with `touch`: lighten, darken, vivid, fade, sharpen). on_mask and mask_show make the user's brush paint on the layer's mask, hiding or showing. For pixel art: pixel_size, ink, round_tip, pixel_perfect (thin lines without doubled corners), shade, density, pixel_pressure and tile (lines leaving one side come in at the other, for seamless patterns). Brushes (what the brush tool draws with): pencil, soft_pencil (dark 6B graphite, coarse grain), colored_pencil (waxy; paper grain shows through, less when pressing harder), ink, hard_pen (crisp, even width), soft_pen (soft edge), marker, paint, dry_brush (ragged ink brush whose bristles run dry along the stroke: solid at the start, streaky at the end, so long strokes look best), bristle (solid with fine streaks along it), airbrush, watercolor, charcoal, grunge (torn edges, holes, splatter dots and drips running down), vector_pen (a clean line kept as a vector path, crisp at any zoom); picking a brush also picks the brush tool; ready-made brushes with a shaped tip: Calligraphy, Chalk, Hair, Splatter, Clouds, Leaves, Grass, Stars, Sparkle, Halftone, Hatching, Stitches; a brush of the user's own (get_brushes) is picked by its name. Size is the brush diameter in canvas px (1-400), opacity a percent. Pen smoothing for strokes drawn in the app, one at a time (turning one on turns the other off): stabilizer (the line trails the pen on a string, so wobbles never reach it; lags behind the pen) or weighted (steadies the line without trailing). Each is true/false, a strength 1-100 (turns it on), or {on, amount}; `draw` uses its points as given. The other options are for the user's own pen: quick_shape (holding still at the end of a stroke makes a clean line, circle or box), textured_eraser (the eraser rubs with the brush's texture; draw uses it too), fill_tolerance, fill_gap, fill_all_layers, lasso and liquify_mode; frame_bar:false hides the frames, for plain drawing; tray:false hides the Tray, for more room; colors_card:false folds the Colors card under Layers (recent colors and palettes), true opens it. pressure:true makes the brush (or eraser, blur, smudge, clone) picked by this call, or else the one in use, answer to pen pressure: a brush of nearly even width (hard_pen, marker, paint, watercolor, Halftone...) then gets thin with a light touch; false makes every touch full pressure; \"own\" is how the brush was made. How it answers is set with pressure:{sensitivity,size,opacity}, each 0-100 (what you leave out stays): sensitivity is how light a touch is enough (50 as the pen says, higher gets strong sooner, lower needs a hard press), size is how much thinner the lightest touch is (0 same width, 100 down to nothing), opacity how much paler (0 same, 100 see-through; not for vector_pen). edge 0-100 is how sharp the brush's edge is (0 soft like an airbrush, 100 a crisp line at any size; \"own\" as it was made; not for brushes with bristles, holes or a shaped tip). They're remembered for each brush (and the eraser, blur...) in every project, and draw follows them. pixel_pressure takes the same for pixel art. E.g. {\"brush\":\"ink\",\"pressure\":{\"sensitivity\":70,\"size\":90},\"edge\":100}, {\"weighted\":60} or {\"brush\":\"ink\",\"color\":[226,85,59],\"size\":8}.", json!({ "tool": json!({ "type": "string", "enum": DrawTool::ALL.map(|t| t.name()) }), "brush": s("A built-in brush (pencil, soft_pencil, colored_pencil, ink, hard_pen, soft_pen, marker, paint, dry_brush, bristle, airbrush, watercolor, charcoal, grunge, vector_pen) or the name of one of the user's own (get_brushes)"), "color": rgba("Drawing color"), "size": n("Brush diameter px, 1-400"), "opacity": n("Percent 1-100"), "quick_shape": b(""), "textured_eraser": b(""), "fill_tolerance": n("Percent"), "fill_gap": n("px, 0-60"), "fill_all_layers": b(""), "lasso": json!({ "type": "string", "enum": ["freehand", "rectangle", "ellipse", "automatic"] }), "touch": json!({ "type": "string", "enum": halos_core::Touch::ALL.map(|t| t.name()) }), "on_mask": b("Paint on the layer's mask"), "mask_show": b("On a mask, bring back instead of hide"), "liquify_mode": json!({ "type": "string", "enum": halos_core::warp::LiquifyMode::ALL.map(|m| m.name()) }), "frame_bar": b("Show the frames (animation) or not (plain drawing)"), "tray": b("Show the Tray (the tool strip at the bottom)"), "colors_card": b("Open the Colors card under Layers"), "pixel_size": n("Pixel pen, 1-64 px"), "ink": json!({ "type": "string", "enum": ["paint", "lighten", "darken", "dither"], "description": "What the pixel pen puts down" }), "round_tip": b("Pixel pen: round instead of square"), "pixel_perfect": b("1 px lines without doubled corners"), "shade": n("Percent one lighten or darken stroke goes"), "density": n("Percent of the pattern dither covers"), "pixel_pressure": json!({ "description": "Pen pressure changes the pixel pen's size: true, false, or {sensitivity, size, opacity} 0-100" }), "tile": b("Lines go on at the other side; the app shows copies around"), "shape": json!({ "type": "string", "enum": ["line", "rectangle", "ellipse"], "description": "What the shape tool draws" }), "shape_filled": b(""), "gradient_radial": b("The gradient tool goes in a circle"), "gradient_to": json!({ "description": "[r,g,b] the gradient tool ends in, or \"nothing\" to fade away" }), "pressure": json!({ "description": "Pen pressure for this brush or tool: true, false, \"own\", or {sensitivity, size, opacity} 0-100" }), "edge": json!({ "description": "How sharp this brush's or tool's edge is: 0 soft to 100 sharp, or \"own\"" }), "stabilizer": json!({ "description": "true/false, a strength 1-100, or {on, amount}" }), "weighted": json!({ "description": "true/false, a strength 1-100, or {on, amount}" }) }), &[]),
        tool("get_brushes", "The user's brush library, shared by every project: built-in brushes (name, what they look like, favorite), brushes of their own with their settings, whether each answers to pen `pressure` (on, off, or own_on / own_off: as it was made), `set_by_hand` (pressure settings and edges changed from how the brush was made), the favorites, whether the app's brush list shows only favorites, and the brush in use.", json!({}), &[]),
        tool("save_brush", "Make a brush of the user's own, or change one (give its name, or `replace` to rename it). It starts from a built-in `base` brush (its texture: grain, bristles, grunge...; default ink, not vector_pen) and its settings; set any of the rest. Fractions are 0-1. `tip_image` is the absolute path of a PNG stamped along the line instead of a round dab (a dark mark on white, or a picture with transparency; cropped to the mark, at most 128 px); \"\" goes back to a round tip. Saved for every project and picked for drawing (unless use:false). E.g. {\"name\":\"Leaf stamp\",\"base\":\"ink\",\"tip_image\":\"C:/pics/leaf.png\",\"spacing\":0.6,\"follow\":true,\"scatter\":0.2}.", json!({
            "name": s("1-40 characters, not a built-in brush's name"),
            "replace": s("The name of the user's brush to change (to rename it)"),
            "base": s("Built-in brush it starts from; changing it resets the settings to that brush's"),
            "min_size": n("Size with no pressure, fraction of the full size"),
            "opacity": json!({ "description": "Opacity 0-1, or [no pressure, full pressure]" }),
            "hardness": n("Edge of round tips: 0 soft, 1 hard"),
            "spacing": n("Gap between dabs, fraction of the brush size, 0.02-3"),
            "scatter": n("How far dabs wander off the line, fraction of the size"),
            "grain": n("Paper texture showing through"),
            "build": b("Going over the line darkens it, like a pencil"),
            "tip_image": s("Absolute path of a PNG tip picture; \"\" for a round tip"),
            "follow": b("The tip turns with the stroke"),
            "spin": n("Random turn of each dab: 0 none, 1 any angle"),
            "favorite": b("Make it a favorite (or not)"),
            "use": b("Pick it for drawing (default true)"),
        }), &["name"]),
        tool("delete_brush", "Delete one of the user's own brushes (it can't be undone).", json!({ "name": s("The brush's name") }), &["name"]),
        tool("set_favorite_brush", "Star a brush (built-in or the user's own) as a favorite, or unstar it, and/or make the app's brush list show only favorites.", json!({ "name": s("Brush name"), "on": b("Favorite or not (default true)"), "only_favorites": b("The brush list shows only favorites") }), &[]),
        tool("launch_app", "Open the Halos app (with the current project) so edits show live and snapshot works. Saves headless changes first if the project has a file.", json!({ "path": s("Project to open (default the current one)") }), &[]),
    ]
}

// ---------------------------------------------------------------------------------
// Helpers

pub(crate) fn seq(h: &dyn Host) -> &Sequence {
    &h.project().sequences[h.seq_index()]
}

pub(crate) fn rate(h: &dyn Host) -> FrameRate {
    seq(h).rate
}

pub(crate) fn get<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    args.get(key).filter(|v| !v.is_null())
}

pub(crate) fn need<'a>(args: &'a Value, key: &str) -> Result<&'a Value, String> {
    get(args, key).ok_or_else(|| format!("missing `{key}`"))
}

pub(crate) fn need_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    need(args, key)?.as_str().ok_or_else(|| format!("`{key}` must be a string"))
}

pub(crate) fn time_arg(h: &dyn Host, args: &Value, key: &str) -> Result<Option<Frame>, String> {
    get(args, key).map(|v| parse_time(v, rate(h)).map_err(|e| format!("`{key}`: {e}"))).transpose()
}

pub(crate) fn f32_arg(args: &Value, key: &str) -> Option<f32> {
    get(args, key).and_then(Value::as_f64).map(|v| v as f32)
}

pub(crate) fn color_arg(args: &Value, key: &str) -> Result<Option<[u8; 4]>, String> {
    let Some(v) = get(args, key) else { return Ok(None) };
    let a: Vec<u8> = serde_json::from_value(v.clone()).map_err(|_| format!("`{key}` must be [r,g,b] or [r,g,b,a] (0-255)"))?;
    match a.as_slice() {
        [r, g, b] => Ok(Some([*r, *g, *b, 255])),
        [r, g, b, a] => Ok(Some([*r, *g, *b, *a])),
        _ => Err(format!("`{key}` must be [r,g,b] or [r,g,b,a]")),
    }
}

fn parse_id(s: &str) -> Option<Id> {
    uuid::Uuid::parse_str(s.trim()).ok().map(Id)
}

/// Finds one thing by id or unique (case-insensitive) name.
fn pick<T>(what: &str, key: &str, items: impl Iterator<Item = (Id, String, T)>) -> Result<(Id, T), String> {
    let items: Vec<(Id, String, T)> = items.collect();
    if let Some(id) = parse_id(key) {
        return items.into_iter().find(|(i, ..)| *i == id).map(|(i, _, t)| (i, t)).ok_or_else(|| format!("no {what} with id {key}"));
    }
    let mut hits: Vec<(Id, String, T)> = items.into_iter().filter(|(_, n, _)| n.eq_ignore_ascii_case(key)).collect();
    match hits.len() {
        1 => hits.pop().map(|(i, _, t)| (i, t)).ok_or_default(),
        0 => Err(format!("no {what} named \"{key}\" (get_project lists them)")),
        _ => Err(format!("{} {what}s are named \"{key}\": use an id ({})", hits.len(), hits.iter().map(|h| h.0.0.to_string()).collect::<Vec<_>>().join(", "))),
    }
}

trait OkOrDefault<T> {
    fn ok_or_default(self) -> Result<T, String>;
}
impl<T> OkOrDefault<T> for Option<T> {
    fn ok_or_default(self) -> Result<T, String> {
        self.ok_or_else(|| "not found".to_string())
    }
}

/// The mask of a clip with this id or name.
pub(crate) fn mask_of(c: &Clip, key: &str) -> Result<Id, String> {
    pick("mask", key, c.masks.iter().map(|m| (m.id, m.name.clone(), ()))).map(|(id, _)| id)
}

fn clip_id(h: &dyn Host, key: &str) -> Result<Id, String> {
    pick("clip", key, seq(h).tracks.iter().flat_map(|t| t.clips.iter().map(|c| (c.id, c.name.clone(), ())))).map(|(i, _)| i)
}

pub(crate) fn clip_of(h: &dyn Host, args: &Value, key: &str) -> Result<Clip, String> {
    let id = clip_id(h, need_str(args, key)?)?;
    Ok(seq(h).find_clip(id).map(|(_, c)| c.clone()).expect("found above"))
}

fn clip_ids(h: &dyn Host, args: &Value, key: &str) -> Result<Vec<Id>, String> {
    let ids: Vec<Id> = need(args, key)?.as_array().ok_or_else(|| format!("`{key}` must be a list"))?.iter().map(|v| clip_id(h, v.as_str().unwrap_or_default())).collect::<Result<_, _>>()?;
    if ids.is_empty() { Err(format!("`{key}` is empty")) } else { Ok(ids) }
}

fn track_id(h: &dyn Host, key: &str) -> Result<Id, String> {
    pick("track", key, seq(h).tracks.iter().map(|t| (t.id, t.name.clone(), ()))).map(|(i, _)| i)
}

pub(crate) fn media_id(h: &dyn Host, key: &str) -> Result<Id, String> {
    pick("media item", key, h.project().media.iter().map(|m| (m.id, m.name.clone(), ()))).map(|(i, _)| i)
}

pub(crate) fn apply(h: &mut dyn Host, edit: Edit) -> Result<(), String> {
    h.apply(edit).map_err(|e| format!("can't do that: {e}"))
}

/// Tracks in the order the timeline shows them: video top layer first, then audio.
fn shown_tracks(seq: &Sequence) -> Vec<&Track> {
    let mut v: Vec<&Track> = seq.tracks.iter().filter(|t| t.kind == TrackKind::Video).rev().collect();
    v.extend(seq.tracks.iter().filter(|t| t.kind == TrackKind::Audio));
    v
}

fn source_label(h: &dyn Host, c: &Clip) -> Value {
    match &c.source {
        ClipSource::Media(id) => json!({ "type": "media", "media": id, "media_name": h.project().media(*id).map(|m| m.name.clone()) }),
        ClipSource::Title { text, .. } => json!({ "type": "title", "text": text }),
        ClipSource::Color { rgba } => json!({ "type": "solid", "color": rgba }),
        ClipSource::Shape { kind, .. } => json!({ "type": "shape", "shape": kind }),
        ClipSource::Adjustment => json!({ "type": "adjustment" }),
    }
}

fn clip_summary(h: &dyn Host, c: &Clip) -> Value {
    let r = rate(h);
    let mut v = json!({
        "id": c.id, "name": c.name, "source": source_label(h, c),
        "start": show_time(c.start, r), "end": show_time(c.end(), r), "duration": show_time(c.duration, r),
    });
    let o = v.as_object_mut().expect("object");
    if let Some(l) = c.link {
        o.insert("linked_with".into(), json!(seq(h).tracks.iter().flat_map(|t| &t.clips).filter(|x| x.link == Some(l) && x.id != c.id).map(|x| x.id).collect::<Vec<_>>()));
    }
    if c.speed != 100.0 || c.reverse {
        o.insert("speed".into(), json!(c.speed));
        o.insert("reverse".into(), json!(c.reverse));
    }
    if let Some(how) = c.smooth() {
        o.insert("smooth".into(), json!(how.name().to_lowercase()));
    }
    if c.freeze {
        o.insert("frozen_frame".into(), json!(true));
    }
    if let Some((track, _)) = seq(h).find_clip(c.id) {
        for (key, start) in [("transition_in", true), ("transition_out", false)] {
            if let Some(tr) = halos_core::ops::transition_of(track, c.id, start) {
                o.insert(key.into(), json!({ "transition": tr.kind, "duration": show_time(tr.duration, r), "speed": tr.pace }));
            }
        }
    }
    if c.disabled {
        o.insert("disabled".into(), json!(true));
    }
    if !c.masks.is_empty() {
        o.insert("masks".into(), json!(c.masks.iter().map(|m| if m.roto.is_some() { json!({ "id": m.id, "name": m.name, "rotoscope": true }) } else { json!({ "id": m.id, "name": m.name }) }).collect::<Vec<_>>()));
    }
    let animated: Vec<String> = param_paths(c).into_iter().filter(|(_, p)| p.is_animated()).map(|(k, _)| k).collect();
    if !animated.is_empty() {
        o.insert("animated".into(), json!(animated));
    }
    if !c.effects.is_empty() {
        o.insert("effects".into(), json!(c.effects.iter().map(|e| e.kind.clone()).collect::<Vec<_>>()));
    }
    v
}

/// Every keyframeable value of the clip: (path, value).
fn param_paths(c: &Clip) -> Vec<(String, Param)> {
    let mut out = Vec::new();
    let v = serde_json::to_value(c).unwrap_or_default();
    walk_params(&v, String::new(), &mut out);
    out
}

fn walk_params(v: &Value, path: String, out: &mut Vec<(String, Param)>) {
    match v {
        Value::Object(o) => {
            if o.len() == 2 && o.contains_key("value") && o.contains_key("keys")
                && let Ok(p) = serde_json::from_value::<Param>(v.clone())
            {
                out.push((path, p));
                return;
            }
            for (k, x) in o {
                walk_params(x, if path.is_empty() { k.clone() } else { format!("{path}.{k}") }, out);
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                walk_params(x, format!("{path}.{i}"), out);
            }
        }
        _ => {}
    }
}

fn value_at_path<'a>(v: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    path.split('.').try_fold(v, |v, k| match v {
        Value::Object(o) => o.get_mut(k),
        Value::Array(a) => k.parse::<usize>().ok().and_then(|i| a.get_mut(i)),
        _ => None,
    })
}

/// Runs `f` on the clip's value at `path` and stores the result as one edit.
fn edit_param(h: &mut dyn Host, mut c: Clip, path: &str, f: impl FnOnce(&mut Param, &Clip) -> Result<(), String>) -> Result<Clip, String> {
    let mut v = serde_json::to_value(&c).map_err(|e| e.to_string())?;
    let slot = value_at_path(&mut v, path).ok_or_else(|| format!("no value `{path}` on this clip (get_clip lists `properties`)"))?;
    let mut p: Param = serde_json::from_value(slot.clone()).map_err(|_| format!("`{path}` isn't an animatable value (get_clip lists `properties`)"))?;
    f(&mut p, &c)?;
    *slot = serde_json::to_value(&p).map_err(|e| e.to_string())?;
    c = serde_json::from_value(v).map_err(|e| e.to_string())?;
    apply(h, Edit::ReplaceClip { clip: c.clone() })?;
    Ok(c)
}

fn parse_curve(v: &Value) -> Result<Ease, String> {
    let bad = || format!("bad curve {v}: use linear, ease_in_out, ease_in, ease_out, overshoot, bounce, hold, [x1,y1,x2,y2] or {{\"points\":[[t,p],...]}}");
    match v {
        Value::String(s) => match s.to_lowercase().replace(['-', ' '], "_").as_str() {
            "linear" => Ok(Ease::Linear),
            "ease_in_out" | "ease" | "smooth" => Ok(Ease::EaseInOut),
            "ease_in" => Ok(Ease::EASE_IN),
            "ease_out" => Ok(Ease::EASE_OUT),
            "overshoot" | "back" => Ok(Ease::OVERSHOOT),
            "bounce" | "bouncy" | "spring" | "elastic" => Ok(Ease::bounce()),
            "hold" | "step" => Ok(Ease::Hold),
            _ => Err(bad()),
        },
        Value::Array(_) => {
            let h: [f32; 4] = serde_json::from_value(v.clone()).map_err(|_| bad())?;
            Ok(Ease::Bezier([h[0].clamp(0.0, 1.0), h[1], h[2].clamp(0.0, 1.0), h[3]]))
        }
        Value::Object(o) => {
            let pts: Vec<[f32; 2]> = serde_json::from_value(o.get("points").cloned().ok_or_else(bad)?).map_err(|_| bad())?;
            if pts.len() > CURVE_POINTS {
                return Err(format!("a curve has at most {CURVE_POINTS} points"));
            }
            Curve::through(&pts).map(Curve::to_ease).ok_or_else(|| "curve points must be at least 0.02 apart".to_string())
        }
        _ => Err(bad()),
    }
}

fn parse_points(v: &Value) -> Result<Vec<PathPoint>, String> {
    let arr = v.as_array().ok_or("`points` must be an array")?;
    arr.iter()
        .map(|p| {
            if let Ok([x, y]) = serde_json::from_value::<[f32; 2]>(p.clone()) {
                return Ok(PathPoint::corner(x, y));
            }
            let pos: [f32; 2] = serde_json::from_value(p.get("pos").cloned().unwrap_or_default()).map_err(|_| format!("bad point {p}: use [x,y] or {{\"pos\":[x,y],\"in\":[dx,dy],\"out\":[dx,dy]}}"))?;
            let h = |k: &str| serde_json::from_value::<[f32; 2]>(p.get(k).cloned().unwrap_or(json!([0, 0]))).unwrap_or([0.0; 2]);
            Ok(PathPoint { pos, handle_in: h("in"), handle_out: h("out") })
        })
        .collect()
}

/// Where a new clip goes: the given track, else the top free video track (a new top
/// track if none is free). Returns the edits that make room and the track.
fn place(h: &dyn Host, track: Option<&str>, kind: TrackKind, start: Frame, dur: Frame, extra: &mut Vec<Edit>) -> Result<Id, String> {
    if let Some(t) = track {
        let id = track_id(h, t)?;
        let tr = seq(h).track(id).expect("found");
        if tr.kind != kind {
            return Err(format!("{} is a{} track", tr.name, if tr.kind == TrackKind::Video { " video" } else { "n audio" }));
        }
        return Ok(id);
    }
    let free = |t: &&Track| t.kind == kind && !t.locked && t.is_free(start, dur, None);
    let found = if kind == TrackKind::Video { seq(h).tracks.iter().rev().find(free) } else { seq(h).tracks.iter().find(free) };
    if let Some(t) = found {
        return Ok(t.id);
    }
    let t = Track::new(kind, if kind == TrackKind::Video { "V0" } else { "A0" });
    let id = t.id;
    extra.push(Edit::AddTrack { track: t });
    Ok(id)
}

/// What `export_video` was asked for, checked: the file, the settings and the range
/// (None = in..out, or the whole sequence). Shared by the app and the headless server.
#[derive(Debug)]
pub struct ExportAsk {
    pub path: std::path::PathBuf,
    pub settings: halos_export::Settings,
    pub range: Option<(Frame, Frame)>,
}

pub fn export_ask(h: &dyn Host, args: &Value) -> Result<ExportAsk, String> {
    use halos_export::{Format, Kind, Quality, Settings};
    let path = need_str(args, "path")?;
    let path = std::path::PathBuf::from(path);
    if !path.is_absolute() {
        return Err("path must be absolute, e.g. C:/Users/me/Videos/ad.mp4".into());
    }
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let format = match get(args, "format").and_then(Value::as_str) {
        Some(f) => Format::from_id(f).ok_or_else(|| format!("unknown format {f:?}: use one of {}", Format::ALL.map(|f| f.id()).join(", ")))?,
        None => match ext.as_str() {
            "jpeg" => Format::Jpg,
            "mov" => Format::MovProres,
            "aac" => Format::M4a,
            e => Format::ALL.into_iter().find(|f| f.ext() == e && *f != Format::Mp4Hevc && *f != Format::PngSequence).ok_or_else(|| format!("can't tell the format from {:?}: pass format (one of {})", path.display().to_string(), Format::ALL.map(|f| f.id()).join(", ")))?,
        },
    };
    if !ext.is_empty() && ext != format.ext() && !(format == Format::Jpg && ext == "jpeg") {
        return Err(format!("the path ends in .{ext} but {} files end in .{}", format.id(), format.ext()));
    }
    let d = Settings::default();
    let settings = Settings {
        format,
        height: get(args, "height").and_then(Value::as_u64).map(|v| v as u32),
        fps: get(args, "fps").and_then(Value::as_f64),
        quality: match get(args, "quality").and_then(Value::as_str) {
            None => d.quality,
            Some("high") => Quality::High,
            Some("medium") => Quality::Medium,
            Some("small") => Quality::Small,
            Some(q) => return Err(format!("quality {q:?}: use high, medium or small")),
        },
        audio: get(args, "audio").and_then(Value::as_bool).unwrap_or(d.audio),
        audio_kbps: get(args, "audio_kbps").and_then(Value::as_u64).map_or(d.audio_kbps, |v| v as u32),
        transparent: get(args, "transparent").and_then(Value::as_bool).unwrap_or(false),
    };
    if settings.transparent && !seq(h).kind.is_drawing() {
        return Err("transparent background is only for animations and pictures".into());
    }
    settings.check()?;
    let range = if format.kind() == Kind::Picture {
        let at = time_arg(h, args, "at")?.or(time_arg(h, args, "from")?).unwrap_or(h.playhead());
        Some((at, at + 1))
    } else {
        match (time_arg(h, args, "from")?, time_arg(h, args, "to")?) {
            (None, None) => None,
            (f, t) => Some((f.unwrap_or(0), t.unwrap_or_else(|| seq(h).duration()))),
        }
    };
    Ok(ExportAsk { path, settings, range })
}

/// Opening or starting a project replaces the open one: never lose unsaved work (the
/// user may be editing in the app) unless the caller says the user wants that.
fn keep_unsaved_work(h: &dyn Host, args: &Value) -> Result<(), String> {
    if h.dirty() && !get(args, "discard_changes").and_then(Value::as_bool).unwrap_or(false) {
        return Err(format!(
            "{} has unsaved changes (the user may be editing it): call save_project first, or pass discard_changes:true only if the user said to throw them away",
            h.project().name
        ));
    }
    Ok(())
}

/// Adds a generated clip (title, shape, solid) and reports it.
fn add_graphic(h: &mut dyn Host, args: &Value, mut clip: Clip) -> Result<Value, String> {
    let r = rate(h);
    clip.start = time_arg(h, args, "start")?.unwrap_or(h.playhead()).max(0);
    clip.duration = time_arg(h, args, "duration")?.unwrap_or(r.seconds_to_frames(5.0)).max(1);
    if let Some(x) = f32_arg(args, "x") {
        clip.transform.pos_x = Param::new(x);
    }
    if let Some(y) = f32_arg(args, "y") {
        clip.transform.pos_y = Param::new(y);
    }
    let mut edits = Vec::new();
    let track = place(h, get(args, "track").and_then(Value::as_str), TrackKind::Video, clip.start, clip.duration, &mut edits)?;
    let id = clip.id;
    edits.push(Edit::AddClip { track, clip });
    apply(h, Edit::Batch(edits))?;
    h.select(vec![id]);
    added(h, id)
}

fn added(h: &dyn Host, id: Id) -> Result<Value, String> {
    let (t, c) = seq(h).find_clip(id).ok_or("clip vanished")?;
    let mut v = clip_summary(h, c);
    v["track"] = json!(t.name);
    Ok(v)
}

fn kind_of_path(path: &std::path::Path) -> Option<MediaKind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    Some(match ext.as_str() {
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "m4v" | "mxf" | "wmv" | "flv" | "mpg" | "mpeg" | "ts" | "m2ts" => MediaKind::Video,
        "wav" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "opus" => MediaKind::Audio,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "gif" => MediaKind::Image,
        _ => return None,
    })
}

/// Takes media out of every sequence (one undo step in each that used it) and Audio Edit.
fn clear_media(h: &mut dyn Host, media: &[Id]) -> Result<(), String> {
    let open = h.seq_index();
    for i in 0..h.project().sequences.len() {
        if let Some(edit) = h.project().sequences[i].without_media(media) {
            h.use_sequence(i);
            let done = apply(h, edit);
            h.use_sequence(open);
            done?;
        }
    }
    if h.project().media_use(media).sounds > 0 {
        h.sound_step("");
        h.project_mut().sound.drop_media(media);
        h.sound_step("Delete media");
    }
    Ok(())
}

fn ensure_folder(p: &mut halos_core::Project, folder: &str) -> String {
    let folder = folder.trim().trim_matches('/').to_string();
    if !folder.is_empty() && !p.bins.contains(&folder) {
        p.bins.push(folder.clone());
        p.repair_folders();
    }
    folder
}

fn fps_rate(fps: f64) -> FrameRate {
    match fps {
        f if (f - 23.976).abs() < 0.01 => FrameRate { num: 24000, den: 1001 },
        f if (f - 29.97).abs() < 0.01 => FrameRate::NTSC_2997,
        f if (f - 59.94).abs() < 0.01 => FrameRate { num: 60000, den: 1001 },
        f => FrameRate { num: f.round().max(1.0) as i64, den: 1 },
    }
}

/// A new effect from the catalog, with its default values (or `params` where given).
/// Shared with the app's Effects list.
pub fn new_effect(id: &str, params: Option<&[f32]>) -> Option<Effect> {
    let spec = halos_effects::catalog::effect(id)?;
    let mut vals = spec.defaults();
    for (v, g) in vals.iter_mut().zip(params.unwrap_or_default()) {
        *v = *g;
    }
    Some(Effect { id: Id::new(), kind: spec.id.to_string(), enabled: true, params: vals.into_iter().map(Param::new).collect(), text: String::new() })
}

/// What Advance Lighting can do on this computer: each quality with whether it runs here
/// and, if not, what it needs. `asked`: the quality an effect is set to, and `mapped`
/// whether it has a map to draw it with.
fn lighting_report(asked: Option<halos_effects::light::Quality>, mapped: bool) -> Value {
    use halos_effects::light::{self, Quality};
    let mut v = json!({
        "qualities": Quality::ALL.iter().map(|q| {
            let a = light::availability(*q);
            json!({ "quality": q.name().to_lowercase(), "available": a.ready(), "download_mb": halos_normals::to_download(*q) / 1_000_000, "needs": if a.ready() { Value::Null } else { json!(a.note()) } })
        }).collect::<Vec<_>>(),
        "graphics": light::gpus().iter().map(|g| json!({ "name": g.name, "memory_gb": (g.memory_mb as f64 / 102.4).round() / 10.0 })).collect::<Vec<_>>(),
    });
    if let Some(q) = asked {
        let used = if mapped { q } else { Quality::Standard };
        v["quality"] = json!(q.name().to_lowercase());
        v["drawn_as"] = json!(used.name().to_lowercase());
        if used != q {
            let a = light::availability(q);
            v["note"] = json!(if matches!(a, light::Availability::NeedsGpu(_)) { a.note().to_string() } else { format!("There is no {} map of this clip yet: make_light_map makes it", q.name()) });
        }
    }
    v
}

/// The set_light tool: adds Advance Lighting to a clip or changes the one it has.
fn set_light(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    use halos_effects::light::{self, Quality, p};
    let mut c = clip_of(h, args, "clip")?;
    if seq(h).find_clip(c.id).is_some_and(|(t, _)| t.kind == TrackKind::Audio) {
        return Err("a light goes on a clip on a video track".into());
    }
    let added = !c.effects.iter().any(|e| e.kind == light::ID);
    if added {
        c.effects.push(new_effect(light::ID, None).expect("in the catalog"));
    }
    let n = c.effects.iter().position(|e| e.kind == light::ID).expect("just made sure");
    let rel = time_arg(h, args, "at")?.unwrap_or(h.playhead()) - c.start;
    let key = get(args, "keyframe").and_then(Value::as_bool).unwrap_or(false);
    let spec = halos_effects::catalog::effect(light::ID).expect("in the catalog");
    let mut values: Vec<(usize, f32)> = Vec::new();
    for (name, i) in [("x", p::X), ("y", p::Y), ("height", p::HEIGHT), ("intensity", p::INTENSITY), ("falloff", p::FALLOFF), ("contrast", p::CONTRAST), ("ambient", p::AMBIENT), ("depth", p::DEPTH), ("roundness", p::ROUNDNESS), ("detail", p::DETAIL), ("shine", p::SHINE)] {
        if let Some(v) = f32_arg(args, name) {
            let s = &spec.params[i];
            if !(s.min..=s.max).contains(&v) {
                return Err(format!("`{name}` goes from {} to {}", s.min, s.max));
            }
            values.push((i, v));
        }
    }
    if let Some(rgba) = color_arg(args, "color")? {
        values.extend((0..3).map(|k| (p::COLOR + k, rgba[k] as f32)));
    }
    let fx = &mut c.effects[n];
    for (i, v) in values {
        let param = &mut fx.params[i];
        if key && !param.is_animated() {
            param.toggle_animation(rel);
        }
        param.set_at(rel, v);
    }
    if let Some(q) = get(args, "quality").and_then(Value::as_str) {
        let i = light::QUALITIES.iter().position(|n| n.eq_ignore_ascii_case(q)).ok_or("`quality` is standard, high or detailed")?;
        fx.params[p::QUALITY] = Param::new(i as f32);
    }
    if let Some(f) = get(args, "flip_map_y").and_then(Value::as_bool) {
        fx.params[p::FLIP] = Param::new(f as u8 as f32);
    }
    if let Some(on) = get(args, "on").and_then(Value::as_bool) {
        fx.enabled = on;
    }
    if let Some(m) = get(args, "map").and_then(Value::as_str) {
        if m.is_empty() || m.eq_ignore_ascii_case("none") {
            c.effects[n].text.clear();
        } else {
            let id = media_id(h, m)?;
            if h.project().media(id).is_some_and(|m| m.kind == MediaKind::Audio) {
                return Err("a normal map is a picture or a video".into());
            }
            c.effects[n].text = id.0.to_string();
        }
    }
    let fx = c.effects[n].clone();
    let quality = fx.params[p::QUALITY].at(rel as f32);
    let map = halos_core::light_map(h.project(), &fx.text).filter(|m| m.suits(quality)).and_then(|m| h.project().media(m.media)).map(|m| m.name.clone());
    apply(h, Edit::ReplaceClip { clip: c })?;
    let at = rel as f32;
    let color = [0, 1, 2].map(|k| fx.params[p::COLOR + k].at(at));
    Ok(json!({
        "effect": n,
        "added": added,
        "on": fx.enabled,
        "light": { "x": fx.params[p::X].at(at), "y": fx.params[p::Y].at(at), "height": fx.params[p::HEIGHT].at(at), "intensity": fx.params[p::INTENSITY].at(at), "color": color },
        "surface": if map.is_some() { "normal map" } else { "from the picture" },
        "map": map,
        "lighting": lighting_report(Some(Quality::from_value(quality)), map.is_some()),
        "params": spec.params.iter().enumerate().map(|(i, s)| json!({ "property": format!("effects.{n}.params.{i}"), "name": s.name })).collect::<Vec<_>>(),
    }))
}

// ---------------------------------------------------------------------------------
// The tools

/// Runs one tool. `snapshot` and `launch_app` are handled by the app and `halos-mcp`.
/// Tools that work on the frame-by-frame animation's own sequence.
const ANIMATION_TOOLS: [&str; 33] = [
    "get_animation", "set_animation", "set_background", "add_frame", "set_frame", "delete_frame", "add_layer", "update_layer", "remove_layer", "group_layers", "set_onion", "set_draw_tool", "add_sound", "remove_sound", "draw", "fill", "move_drawing", "clear_drawing",
    "select_area", "copy_drawing", "adjust_drawing", "liquify", "duplicate_layer", "merge_layers", "add_picture", "add_text", "pick_color", "set_guide", "change_canvas", "export_psd", "get_palettes", "save_palette", "delete_palette",
];
/// Those of them that are about frames and time, which a single picture doesn't have.
const FRAME_TOOLS: [&str; 8] = ["get_animation", "set_animation", "add_frame", "set_frame", "delete_frame", "set_onion", "add_sound", "remove_sound"];
/// Tools that work on the video edit's sequence. The rest (projects, media, undo,
/// playhead, snapshot, export...) work on whichever sequence is open.
const EDIT_TOOLS: [&str; 39] = [
    "set_light", "set_flare", "make_light_map", "get_clip", "add_media_clip", "add_title", "add_shape", "add_solid", "update_clip", "move_clip", "trim_clip", "split", "delete_clips", "set_property", "remove_keyframe", "move_keyframe", "set_curve", "add_mask",
    "set_mask_path", "remove_mask", "rotoscope", "edit_rotoscope", "add_effect", "set_transition", "add_track", "update_track", "remove_track", "set_sequence", "add_marker", "remove_marker", "set_in_out", "select",
    "add_adjustment_layer", "duplicate_clips", "copy_look", "set_speed", "freeze_frame", "import_subtitles", "export_subtitles",
];

/// Opens the sequence a tool works on: the animation's for animation tools, the video
/// edit's for clip and track tools (each made if missing).
pub fn open_sequence_for(h: &mut dyn Host, name: &str) {
    let p = h.project();
    // So do characters, whose pages are frames; their own tools open them.
    if crate::character_tools::NAMES.contains(&name) {
        return;
    }
    let kind = seq(h).kind;
    let image = kind == halos_core::SeqKind::Image;
    let drawing = ANIMATION_TOOLS.contains(&name) || matches!(name, "draw_pixels" | "draw_shape" | "draw_gradient" | "draw_path") || crate::photo_tools::NAMES.contains(&name);
    // The picture that is open is what drawing tools work on, except the tools for frames.
    if image && drawing && !FRAME_TOOLS.contains(&name) {
        return;
    }
    if kind == halos_core::SeqKind::Character && (matches!(name, "set_onion" | "add_sound" | "remove_sound") || drawing && !FRAME_TOOLS.contains(&name)) {
        return;
    }
    let want = if crate::image_tools::PICTURE_TOOLS.contains(&name) {
        match p.image_index() {
            Some(i) => i,
            None if name == "get_image" => return,
            None => h.project_mut().ensure_image(),
        }
    } else if drawing && !matches!(name, "get_palettes" | "delete_palette") {
        match p.animation_index() {
            Some(i) => i,
            // Reading doesn't make an animation.
            None if name == "get_animation" => return,
            None => h.project_mut().ensure_animation(),
        }
    } else if EDIT_TOOLS.contains(&name) {
        match p.edit_index() {
            Some(i) => i,
            None => h.project_mut().ensure_edit(),
        }
    } else {
        return;
    };
    h.use_sequence(want);
}

pub fn call(h: &mut dyn Host, name: &str, args: &Value) -> Result<Value, String> {
    let args = if args.is_null() { &json!({}) } else { args };
    if crate::sound_tools::is(name) {
        return crate::sound_tools::call(h, name, args);
    }
    open_sequence_for(h, name);
    match name {
        "get_project" => Ok(project_overview(h)),
        "list_fonts" => {
            use halos_core::fonts::has_face;
            Ok(Value::Array(
                halos_core::fonts::installed()
                    .into_iter()
                    .map(|f| json!({ "font": f, "bold": has_face(f, true, false), "italic": has_face(f, false, true) }))
                    .collect(),
            ))
        }
        "get_clip" => {
            let c = clip_of(h, args, "clip")?;
            let t = seq(h).find_clip(c.id).map(|(t, _)| t.name.clone());
            let mut v = serde_json::to_value(&c).map_err(|e| e.to_string())?;
            crate::roto_tools::sum_up(&mut v, &c);
            let r = rate(h);
            v["track"] = json!(t);
            v["properties"] = json!(param_paths(&c).into_iter().map(|(k, p)| (k, json!({ "value": p.value, "keyframes": p.keys.iter().map(|k| json!({ "at": show_time(c.start + k.at, r), "value": k.value, "curve": k.ease })).collect::<Vec<_>>() }))).collect::<Map<_, _>>());
            v["note"] = json!("start/duration/source_in are frames; keyframe `at` inside `keys` is frames from the clip start");
            Ok(v)
        }
        "describe" => describe(need_str(args, "topic")?),
        "new_project" => {
            keep_unsaved_work(h, args)?;
            let mut p = halos_core::Project::new(get(args, "name").and_then(Value::as_str).unwrap_or("Untitled Project"));
            let s = &mut p.sequences[0];
            if let Some(fps) = get(args, "fps").and_then(Value::as_f64) {
                s.rate = fps_rate(fps);
            }
            s.width = get(args, "width").and_then(Value::as_u64).unwrap_or(s.width as u64) as u32;
            s.height = get(args, "height").and_then(Value::as_u64).unwrap_or(s.height as u64) as u32;
            match get(args, "kind").and_then(Value::as_str).unwrap_or("video") {
                "video" => {}
                k @ ("drawing" | "animation") => {
                    let (w, ht, rate) = (s.width, s.height, s.rate);
                    let i = p.ensure_animation();
                    let a = &mut p.sequences[i];
                    (a.width, a.height) = ((w + 1) & !1, (ht + 1) & !1);
                    if get(args, "fps").is_some() {
                        a.rate = rate;
                    }
                    p.kind = if k == "drawing" { halos_core::ProjectKind::Drawing } else { halos_core::ProjectKind::Animation };
                    p.view.draw.frames_open = k != "drawing";
                }
                "image" => {
                    let (w, ht) = (s.width, s.height);
                    let i = p.ensure_image();
                    let a = &mut p.sequences[i];
                    (a.width, a.height) = (w, ht);
                    a.drawing = Drawing { background: halos_core::backdrop::Background::Color([255; 3]), ..Drawing::starter() };
                    p.kind = halos_core::ProjectKind::Image;
                }
                k => return Err(format!("no project kind {k}: video, drawing, animation or image")),
            }
            h.new_project(p);
            Ok(project_overview(h))
        }
        "open_project" => {
            keep_unsaved_work(h, args)?;
            h.open(need_str(args, "path")?.into())?;
            Ok(project_overview(h))
        }
        "save_project" => h.save(get(args, "path").and_then(Value::as_str).map(Into::into)).map(|m| json!({ "saved": m })),
        "import_media" => import_media(h, args),
        "replace_media" => {
            let id = media_id(h, need_str(args, "media")?)?;
            let path = std::path::PathBuf::from(need_str(args, "path")?);
            let old = halos_export::compress::replace_media(h.project_mut(), id, &path)?;
            Ok(json!({ "media": media_json(h.project().media(id).expect("found")), "was": old }))
        }
        "create_folder" => {
            let f = ensure_folder(h.project_mut(), need_str(args, "path")?);
            Ok(json!({ "folders": h.project().bins, "made": f }))
        }
        "move_media" => {
            let ids: Vec<Id> = need(args, "media")?.as_array().ok_or("`media` must be a list")?.iter().map(|v| media_id(h, v.as_str().unwrap_or_default())).collect::<Result<_, _>>()?;
            let folder = need_str(args, "folder")?.to_string();
            let p = h.project_mut();
            let folder = ensure_folder(p, &folder);
            for id in &ids {
                if let Some(m) = p.media_mut(*id) {
                    m.bin = folder.clone();
                }
            }
            Ok(json!({ "moved": ids.len(), "folder": folder }))
        }
        "delete_media" => {
            let ids: Vec<Id> = need(args, "media")?.as_array().ok_or("`media` must be a list")?.iter().map(|v| media_id(h, v.as_str().unwrap_or_default())).collect::<Result<_, _>>()?;
            if ids.is_empty() {
                return Err("`media` is empty".into());
            }
            let used = h.project().media_use(&ids);
            if used.any() && get(args, "confirm").and_then(Value::as_bool) != Some(true) {
                return Err(format!("in use: {} would go too. Call again with confirm:true to delete anyway", used.text()));
            }
            clear_media(h, &ids)?;
            let n = h.project_mut().delete_media(&ids);
            Ok(json!({ "deleted": n, "also_removed": used.text() }))
        }
        "delete_folder" => {
            let path = need_str(args, "path")?.trim().trim_matches('/').to_string();
            if path.is_empty() || !h.project().has_folder(&path) {
                return Err(format!("no folder \"{path}\"; folders: {}", h.project().bins.join(", ")));
            }
            let ids = h.project().media_within(&path);
            let used = h.project().media_use(&ids);
            if !ids.is_empty() && get(args, "confirm").and_then(Value::as_bool) != Some(true) {
                let also = if used.any() { format!(", used by {}, which would go too", used.text()) } else { String::new() };
                return Err(format!("\"{path}\" has {} media item(s) in it{also}. Call again with confirm:true to delete it all", ids.len()));
            }
            clear_media(h, &ids)?;
            let n = h.project_mut().delete_folder(&path).map_err(|e| e.to_string())?;
            Ok(json!({ "deleted_folder": path, "deleted_media": n, "also_removed": used.text() }))
        }
        "add_media_clip" => add_media_clip(h, args),
        "add_title" => {
            let text = need_str(args, "text")?.to_string();
            let mut style = TitleStyle::default();
            if let Some(sz) = f32_arg(args, "size") {
                style.size = sz;
            }
            if let Some(c) = color_arg(args, "color")? {
                style.color = c;
            }
            if let Some(f) = get(args, "font").and_then(Value::as_str) {
                style.font = halos_core::fonts::check(f)?;
            }
            if let Some(b) = get(args, "bold").and_then(Value::as_bool) {
                style.bold = b;
            }
            if let Some(b) = get(args, "italic").and_then(Value::as_bool) {
                style.italic = b;
            }
            // No shadow unless asked for: text that stands out from what's behind it
            // looks cleaner without one (see INSTRUCTIONS, Text).
            style.shadow = get(args, "shadow").and_then(Value::as_bool).unwrap_or(false);
            if let Some(a) = get(args, "align").and_then(Value::as_str) {
                style.align = serde_json::from_value(json!(capitalize(a))).map_err(|_| "align must be left, center or right".to_string())?;
            }
            if let Some(o) = f32_arg(args, "outline") {
                style.outline = o.max(0.0);
            }
            if let Some(c) = color_arg(args, "outline_color")? {
                style.outline_color = c;
            }
            if let Some(c) = color_arg(args, "background")? {
                style.background = true;
                style.background_color = c;
            }
            if let Some(p) = f32_arg(args, "background_padding") {
                style.background_padding = p.max(0.0);
            }
            // The box can be a gradient or a picture, like a shape's fill.
            if get(args, "background_fill").and_then(Value::as_str).is_some_and(|f| f.eq_ignore_ascii_case("none")) {
                style.background = false;
            } else if let Some(f) = get(args, "background_fill").and_then(Value::as_str) {
                style.background_fill = match f.to_ascii_lowercase().as_str() {
                    "solid" => FillKind::Solid,
                    "linear" => FillKind::Linear,
                    "radial" => FillKind::Radial,
                    "media" | "picture" | "image" => FillKind::Media,
                    _ => return Err("background_fill must be none, solid, linear, radial or media".into()),
                };
                style.background = true;
            }
            if let Some(c) = color_arg(args, "background_color2")? {
                style.background_color2 = c;
            }
            if let Some(a) = f32_arg(args, "background_angle") {
                style.background_angle = a;
            }
            if let Some(r) = f32_arg(args, "background_radius") {
                style.background_radius = Some(r.max(0.0));
            }
            if let Some(m) = get(args, "background_media").and_then(Value::as_str) {
                style.background_media = Some(media_id(h, m)?);
                style.background_fill = FillKind::Media;
                style.background = true;
            }
            for (key, slot) in [("anim_in", &mut style.anim_in), ("anim_out", &mut style.anim_out)] {
                if let Some(a) = get(args, key).and_then(Value::as_str) {
                    *slot = title_anim(a).ok_or_else(|| format!("{key} must be none, fade, slide_up, slide_left, pop, typewriter or roll"))?;
                }
            }
            if let Some(secs) = f32_arg(args, "anim_seconds") {
                style.anim_frames = seq(h).rate.seconds_to_frames(secs.max(0.0) as f64).max(1);
            }
            let mut clip = Clip::new(text.clone(), ClipSource::Title { text, style }, 0, 1);
            // A shadow asked for is the Drop Shadow effect.
            clip.upgrade_title_shadow();
            add_graphic(h, args, clip)
        }
        "add_shape" => {
            let kind: ShapeKind = serde_json::from_value(json!(capitalize(need_str(args, "kind")?))).map_err(|_| "kind must be Rectangle, Ellipse, Triangle, Line, Polygon, Star or Arrow".to_string())?;
            let mut style = ShapeStyle::new(kind, f32_arg(args, "width").unwrap_or(400.0), f32_arg(args, "height").unwrap_or(400.0));
            if let Some(c) = color_arg(args, "fill")? {
                style.fill = true;
                style.fill_color = c;
            }
            if let Some(c) = color_arg(args, "stroke")? {
                style.stroke = true;
                style.stroke_color = c;
                if style.stroke_width <= 0.0 {
                    style.stroke_width = 4.0;
                }
            }
            if let Some(r) = f32_arg(args, "corner_radius") {
                style.corner_radius = r;
            }
            if let Some(w) = f32_arg(args, "stroke_width") {
                style.stroke_width = w;
                style.stroke = w > 0.0;
            }
            add_graphic(h, args, Clip::new(kind.label(), ClipSource::Shape { kind, style }, 0, 1))
        }
        "add_solid" => {
            let rgba = color_arg(args, "color")?.ok_or("missing `color`")?;
            add_graphic(h, args, Clip::new("Solid", ClipSource::Color { rgba }, 0, 1))
        }
        "add_adjustment_layer" => {
            let start = time_arg(h, args, "start")?.unwrap_or(h.playhead());
            let duration = time_arg(h, args, "duration")?.unwrap_or(rate(h).seconds_to_frames(5.0));
            if start < 0 || duration < 1 {
                return Err("start can't be negative, and duration must be above 0".into());
            }
            let (edit, id) = ops::adjustment_layer(seq(h), start, duration);
            apply(h, edit)?;
            if let Some(name) = get(args, "name").and_then(Value::as_str) {
                let c = seq(h).find_clip(id).map(|(_, c)| Clip { name: name.into(), ..c.clone() }).expect("just added");
                apply(h, Edit::ReplaceClip { clip: c })?;
            }
            added(h, id)
        }
        "duplicate_clips" => {
            let ids = clip_ids(h, args, "clips")?;
            let made = match time_arg(h, args, "at")? {
                Some(at) => ops::paste(seq(h), &ops::copy(seq(h), &ids), at),
                None => ops::duplicate(seq(h), &ids),
            };
            let (edit, new) = made.map_err(|e| format!("can't do that: {e}"))?;
            apply(h, edit)?;
            Ok(json!({ "clips": new.iter().map(|&id| added(h, id)).collect::<Result<Vec<_>, _>>()? }))
        }
        "copy_look" => {
            let from = clip_of(h, args, "from")?;
            let to = clip_ids(h, args, "to")?;
            let from = ops::copy(seq(h), &[from.id]).pop().ok_or("nothing to copy")?;
            let edit = ops::paste_look(seq(h), &from, &to).map_err(|_| "`to` needs clips of the same kind (video or audio track) as `from`")?;
            apply(h, edit)?;
            Ok(json!({ "clips": to.iter().map(|&id| added(h, id)).collect::<Result<Vec<_>, _>>()? }))
        }
        "set_speed" => {
            let c = clip_of(h, args, "clip")?;
            let smooth = match get(args, "smooth") {
                None => None,
                Some(Value::Bool(on)) => Some(on.then_some(Smooth::Motion)),
                Some(v) => match v.as_str().map(str::to_lowercase).as_deref() {
                    Some("motion" | "true" | "on") => Some(Some(Smooth::Motion)),
                    Some("blend") => Some(Some(Smooth::Blend)),
                    Some("off" | "false" | "none") => Some(None),
                    _ => return Err("smooth is true (or \"motion\"), \"blend\" or false".into()),
                },
            };
            let speed = match get(args, "speed") {
                None if smooth.is_some() || get(args, "reverse").is_some() => c.speed,
                _ => f32_arg(args, "speed").ok_or("`speed` must be a number (percent)")?,
            };
            if !(5.0..=2000.0).contains(&speed) {
                return Err("speed must be 5-2000 percent (100 = normal)".into());
            }
            let reverse = get(args, "reverse").and_then(Value::as_bool).unwrap_or(c.reverse);
            if smooth.flatten().is_some() {
                let shows = matches!(c.source, ClipSource::Media(m) if h.project().media(m).is_some_and(|m| m.kind == MediaKind::Video));
                if !shows || seq(h).find_clip(c.id).is_none_or(|(t, _)| t.kind != TrackKind::Video) {
                    return Err("smooth is for video clips: give the video's clip, not its sound or a picture".into());
                }
            }
            let edit = ops::retime(seq(h), c.id, speed, reverse, smooth).map_err(|e| format!("can't do that: {e}"))?;
            apply(h, edit)?;
            let mut v = added(h, c.id)?;
            if smooth.flatten().is_some() && speed >= 100.0 {
                v["note"] = json!("smooth shows only below 100 % speed");
            }
            Ok(v)
        }
        "freeze_frame" => {
            let c = clip_of(h, args, "clip")?;
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
            let hold = time_arg(h, args, "duration")?.unwrap_or(rate(h).seconds_to_frames(2.0));
            if hold < 1 {
                return Err("duration must be above 0".into());
            }
            let (edit, id) = ops::freeze_frame(seq(h), c.id, at, hold).map_err(|e| format!("can't do that: {e}"))?;
            apply(h, edit)?;
            added(h, id)
        }
        "import_subtitles" => {
            let text = match (get(args, "path").and_then(Value::as_str), get(args, "text").and_then(Value::as_str)) {
                (Some(p), _) => String::from_utf8_lossy(&std::fs::read(p).map_err(|e| format!("can't read {p}: {e}"))?).into_owned(),
                (None, Some(t)) => t.to_string(),
                _ => return Err("give `path` or `text`".into()),
            };
            let cues = halos_core::subtitles::parse(&text)?;
            let mut style = halos_core::subtitles::style();
            if let Some(size) = f32_arg(args, "size") {
                style.size = size.clamp(4.0, 1000.0);
            }
            if let Some(c) = color_arg(args, "color")? {
                style.color = c;
            }
            let at = time_arg(h, args, "at")?.unwrap_or(0).max(0);
            let (edit, track, n) = halos_core::subtitles::import(seq(h), &cues, at, &style);
            apply(h, edit)?;
            Ok(json!({ "track": track, "name": seq(h).track(track).map(|t| t.name.clone()), "subtitles": n }))
        }
        "export_subtitles" => {
            let path = need_str(args, "path")?.to_string();
            if !path.to_lowercase().ends_with(".srt") {
                return Err("`path` must end in .srt".into());
            }
            let track = get(args, "track").and_then(Value::as_str).map(|t| track_id(h, t)).transpose()?;
            let text = halos_core::subtitles::to_srt(seq(h), track)?;
            std::fs::write(&path, &text).map_err(|e| format!("can't write {path}: {e}"))?;
            Ok(json!({ "path": path, "subtitles": text.matches(" --> ").count() }))
        }
        "update_clip" => {
            let c = clip_of(h, args, "clip")?;
            let mut v = serde_json::to_value(&c).map_err(|e| e.to_string())?;
            merge_patch(&mut v, need(args, "patch")?);
            crate::roto_tools::leave_out(&mut v);
            let mut new: Clip = serde_json::from_value(v).map_err(|e| format!("the patched clip isn't valid: {e}"))?;
            crate::roto_tools::put_back(&mut new, &c);
            new.id = c.id;
            // A title style shadow switched on becomes the Drop Shadow effect.
            new.upgrade_title_shadow();
            apply(h, Edit::ReplaceClip { clip: new })?;
            added(h, c.id)
        }
        "move_clip" => {
            let c = clip_of(h, args, "clip")?;
            let start = time_arg(h, args, "start")?.unwrap_or(c.start);
            let track = match get(args, "track").and_then(Value::as_str) {
                Some(t) => track_id(h, t)?,
                None => seq(h).find_clip(c.id).map(|(t, _)| t.id).expect("found"),
            };
            // Linked clips move by the same amount on their own tracks.
            let d = start - c.start;
            let mut moves = vec![halos_core::ClipMove { clip: c.id, track, start }];
            if let Some(l) = c.link {
                for t in &seq(h).tracks {
                    for x in t.clips.iter().filter(|x| x.link == Some(l) && x.id != c.id) {
                        moves.push(halos_core::ClipMove { clip: x.id, track: t.id, start: x.start + d });
                    }
                }
            }
            apply(h, Edit::MoveMany { moves })?;
            added(h, c.id)
        }
        "trim_clip" => {
            let c = clip_of(h, args, "clip")?;
            let new_start = time_arg(h, args, "start")?.unwrap_or(c.start);
            let new_end = time_arg(h, args, "end")?.unwrap_or(c.end());
            apply(h, Edit::Trim { clip: c.id, new_start, new_end })?;
            added(h, c.id)
        }
        "split" => {
            let at = time_arg(h, args, "at")?.ok_or("missing `at`")?;
            match get(args, "clip").and_then(Value::as_str) {
                Some(k) => {
                    let clip = clip_id(h, k)?;
                    apply(h, Edit::Split { clip, at })?
                }
                None => apply(h, Edit::SplitAll { at })?,
            }
            Ok(json!({ "cut_at": show_time(at, rate(h)) }))
        }
        "delete_clips" => {
            let ids: Vec<Id> = need(args, "clips")?.as_array().ok_or("`clips` must be a list")?.iter().map(|v| clip_id(h, v.as_str().unwrap_or_default())).collect::<Result<_, _>>()?;
            let ripple = get(args, "ripple").and_then(Value::as_bool).unwrap_or(false);
            let edits = ids.iter().map(|&clip| if ripple { Edit::RippleDelete { clip } } else { Edit::RemoveClip { clip } }).collect();
            apply(h, Edit::Batch(edits))?;
            Ok(json!({ "deleted": ids.len() }))
        }
        "set_property" => {
            let c = clip_of(h, args, "clip")?;
            let path = need_str(args, "property")?.to_string();
            let value = f32_arg(args, "value").ok_or("`value` must be a number")?;
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
            let key = get(args, "keyframe").and_then(Value::as_bool).unwrap_or(false);
            let curve = get(args, "curve").map(parse_curve).transpose()?;
            let c = edit_param(h, c, &path, |p, c| {
                let rel = at - c.start;
                if key && !p.is_animated() {
                    p.toggle_animation(rel);
                }
                p.set_at(rel, value);
                if let (Some(e), Some(i)) = (curve, p.key_index(rel)) {
                    p.keys[i].ease = e;
                }
                Ok(())
            })?;
            Ok(json!({ "clip": c.id, "property": path, "animated": param_paths(&c).iter().find(|(k, _)| *k == path).map(|(_, p)| p.is_animated()) }))
        }
        "remove_keyframe" => {
            let c = clip_of(h, args, "clip")?;
            let path = need_str(args, "property")?.to_string();
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
            let all = get(args, "all").and_then(Value::as_bool).unwrap_or(false);
            edit_param(h, c, &path, |p, c| {
                let rel = at - c.start;
                if all {
                    if p.is_animated() {
                        p.toggle_animation(rel);
                    }
                    return Ok(());
                }
                match p.key_index(rel) {
                    Some(_) => {
                        p.toggle_key(rel);
                        Ok(())
                    }
                    None => Err(format!("no keyframe at frame {at} (get_clip lists them)")),
                }
            })?;
            Ok(json!({ "removed": true }))
        }
        "move_keyframe" => {
            let mut c = clip_of(h, args, "clip")?;
            let at = time_arg(h, args, "at")?.ok_or("`at` is missing")?;
            let to = time_arg(h, args, "to")?.ok_or("`to` is missing")?;
            if to < c.start || to >= c.end() {
                return Err(format!("`to` is outside the clip, which runs from frame {} to {}", c.start, c.end() - 1));
            }
            let (from, rel) = (at - c.start, to - c.start);
            let none = || format!("no keyframe at frame {at} (get_clip lists them)");
            if let Some(path) = get(args, "property").and_then(Value::as_str).map(str::to_string) {
                edit_param(h, c, &path, |p, _| p.move_key(from, rel).then_some(()).ok_or_else(none))?;
            } else {
                let mask = get(args, "mask").and_then(Value::as_str).map(|k| mask_of(&c, k)).transpose()?;
                if !c.move_keys(mask, from, rel) {
                    return Err(none());
                }
                apply(h, Edit::ReplaceClip { clip: c })?;
            }
            Ok(json!({ "moved_to": to }))
        }
        "set_curve" => {
            let mut c = clip_of(h, args, "clip")?;
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
            let e = parse_curve(need(args, "curve")?)?;
            if let Some(key) = get(args, "mask").and_then(Value::as_str) {
                let (mid, _) = pick("mask", key, c.masks.iter().map(|m| (m.id, m.name.clone(), ())))?;
                let rel = at - c.start;
                let keys = &mut c.masks.iter_mut().find(|m| m.id == mid).expect("found").path.keys;
                let i = keys.iter().rposition(|k| k.at <= rel).ok_or("`at` is before the mask's first path keyframe")?;
                if i + 1 >= keys.len() {
                    return Err("`at` is after the mask's last path keyframe: a curve runs from one keyframe to the next".into());
                }
                keys[i].ease = e;
                apply(h, Edit::ReplaceClip { clip: c })?;
                return Ok(json!({ "curve": e }));
            }
            let path = need_str(args, "property")?.to_string();
            edit_param(h, c, &path, |p, c| {
                let rel = at - c.start;
                let i = p.keys.iter().rposition(|k| k.at <= rel).ok_or("`at` is before the first keyframe")?;
                if i + 1 >= p.keys.len() {
                    return Err("`at` is after the last keyframe: a curve runs from one keyframe to the next".into());
                }
                p.keys[i].ease = e;
                Ok(())
            })?;
            Ok(json!({ "curve": e }))
        }
        "add_mask" => {
            let mut c = clip_of(h, args, "clip")?;
            let points = parse_points(need(args, "points")?)?;
            if points.len() < 3 {
                return Err("a mask needs at least 3 points".into());
            }
            let mut m = Mask::new(get(args, "name").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("Mask {}", c.masks.len() + 1)));
            m.path = AnimPath::new(BezierPath { points, closed: true });
            m.feather = f32_arg(args, "feather").unwrap_or(0.0);
            m.invert = get(args, "invert").and_then(Value::as_bool).unwrap_or(false);
            let mid = m.id;
            c.masks.push(m);
            apply(h, Edit::ReplaceClip { clip: c })?;
            Ok(json!({ "mask": mid }))
        }
        "set_mask_path" => {
            let mut c = clip_of(h, args, "clip")?;
            let key = need_str(args, "mask")?;
            let mid = mask_of(&c, key)?;
            if c.masks.iter().any(|m| m.id == mid && m.roto.is_some()) {
                return Err("that is a rotoscope: change its outline with edit_rotoscope".into());
            }
            let points = parse_points(need(args, "points")?)?;
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead()) - c.start;
            let keyframe = get(args, "keyframe").and_then(Value::as_bool).unwrap_or(false);
            let m = c.masks.iter_mut().find(|m| m.id == mid).expect("found");
            let closed = m.path.at(at as f32).closed || points.len() >= 3;
            let path = BezierPath { points, closed };
            if keyframe && !m.path.is_animated() {
                m.path.toggle_animation(at);
            }
            m.path.set_at(at, path);
            apply(h, Edit::ReplaceClip { clip: c })?;
            Ok(json!({ "mask": mid }))
        }
        "remove_mask" => {
            let mut c = clip_of(h, args, "clip")?;
            let (mid, _) = pick("mask", need_str(args, "mask")?, c.masks.iter().map(|m| (m.id, m.name.clone(), ())))?;
            c.masks.retain(|m| m.id != mid);
            apply(h, Edit::ReplaceClip { clip: c })?;
            Ok(json!({ "removed": mid }))
        }
        "add_effect" => {
            let mut c = clip_of(h, args, "clip")?;
            let id = need_str(args, "effect")?;
            let given: Option<Vec<f32>> = get(args, "params").and_then(Value::as_array).map(|a| a.iter().map(|v| v.as_f64().unwrap_or_default() as f32).collect());
            let mut fx = new_effect(id, given.as_deref()).ok_or_else(|| format!("no effect \"{id}\" (describe topic:effects)"))?;
            let spec = halos_effects::catalog::effect(id).expect("made above");
            let on_audio = seq(h).find_clip(c.id).is_some_and(|(t, _)| t.kind == TrackKind::Audio);
            if spec.is_audio() != on_audio {
                return Err(if on_audio { format!("{id} changes the picture: add it to a clip on a video track") } else { format!("{id} changes sound: add it to a clip on an audio track (a video's sound is its linked clip)") });
            }
            if id == "lut" {
                let file = get(args, "file").and_then(Value::as_str).ok_or("lut needs `file`: the path of a .cube file")?;
                halos_effects::color::load_lut(file)?;
                fx.text = file.into();
            }
            c.effects.push(fx);
            let n = c.effects.len() - 1;
            apply(h, Edit::ReplaceClip { clip: c })?;
            Ok(json!({
                "effect": n,
                "drawn": halos_effects::catalog::is_ready(id),
                "params": spec.params.iter().enumerate().map(|(i, p)| json!({ "property": format!("effects.{n}.params.{i}"), "name": p.name, "min": p.min, "max": p.max, "unit": p.unit, "options": match p.kind { halos_effects::catalog::Kind::Choice(o) => json!(o), _ => Value::Null }, "color_channel": match p.kind { halos_effects::catalog::Kind::Color(c) => json!(["red", "green", "blue"][c as usize % 3]), _ => Value::Null } })).collect::<Vec<_>>(),
            }))
        }
        "set_light" => set_light(h, args),
        crate::flare_tools::NAME => crate::flare_tools::call(h, args),
        crate::light_tools::NAME => crate::light_tools::call(h, args),
        crate::encore_tools::NAME => crate::encore_tools::call(h, args),
        _ if crate::roto_tools::is(name) => crate::roto_tools::call(h, name, args),
        "set_transition" => {
            let c = clip_of(h, args, "clip")?;
            let at_start = match need_str(args, "edge")? {
                "in" => true,
                "out" => false,
                e => return Err(format!("edge must be in or out, not {e}")),
            };
            // Without a name: the transition that is there, changed.
            let old = seq(h).find_clip(c.id).and_then(|(t, c)| ops::transition_of(t, c.id, at_start)).cloned();
            let kind = match get(args, "transition").and_then(Value::as_str) {
                Some(k) => k.to_string(),
                None => old.as_ref().map(|t| t.kind.clone()).ok_or("there is no transition here yet: give `transition`")?,
            };
            let kind = kind.as_str();
            let old = old.filter(|t| t.kind.eq_ignore_ascii_case(kind));
            let tr = if kind.eq_ignore_ascii_case("none") {
                None
            } else {
                let spec = halos_effects::catalog::transition(kind).ok_or_else(|| format!("no transition \"{kind}\" (describe topic:transitions)"))?;
                let duration = time_arg(h, args, "duration")?.or(old.as_ref().map(|t| t.duration)).unwrap_or(rate(h).seconds_to_frames(1.0)).max(1);
                let mut params = spec.defaults();
                for (p, v) in params.iter_mut().zip(old.iter().flat_map(|t| &t.params)) {
                    *p = *v;
                }
                for (p, v) in params.iter_mut().zip(get(args, "params").and_then(Value::as_array).into_iter().flatten()) {
                    *p = v.as_f64().ok_or("`params` must be numbers")? as f32;
                }
                let pace = match get(args, "speed").and_then(Value::as_str) {
                    None => old.as_ref().map(|t| t.pace).unwrap_or_default(),
                    Some(s) => serde_json::from_value(json!(s)).map_err(|_| format!("speed must be steady, smooth, fast_start or fast_end, not {s}"))?,
                };
                Some(Transition { kind: spec.id.to_string(), duration, params, pace })
            };
            let edit = ops::set_transition(seq(h), c.id, at_start, tr).map_err(|e| format!("can't do that: {e}"))?;
            apply(h, edit)?;
            added(h, c.id)
        }
        "add_track" => {
            let kind = match need_str(args, "kind")?.to_lowercase().as_str() {
                "video" | "v" => TrackKind::Video,
                "audio" | "a" => TrackKind::Audio,
                k => return Err(format!("kind must be video or audio, not {k}")),
            };
            let custom = get(args, "name").and_then(Value::as_str);
            let track = Track::new(kind, custom.unwrap_or(if kind == TrackKind::Video { "V0" } else { "A0" }));
            let id = track.id;
            let bottom = kind == TrackKind::Video && get(args, "position").and_then(Value::as_str) == Some("bottom");
            apply(h, if bottom { Edit::InsertTrack { track, index: 0 } } else { Edit::AddTrack { track } })?;
            Ok(json!({ "track": id, "name": seq(h).track(id).map(|t| t.name.clone()) }))
        }
        "update_track" => {
            let id = track_id(h, need_str(args, "track")?)?;
            let t = seq(h).track(id).expect("found").clone();
            let flag = |k: &str, d: bool| get(args, k).and_then(Value::as_bool).unwrap_or(d);
            let name = get(args, "name").and_then(Value::as_str).unwrap_or(&t.name).to_string();
            let mut edits = vec![Edit::SetTrack { track: id, name, locked: flag("locked", t.locked), enabled: flag("enabled", t.enabled), solo: flag("solo", t.solo) }];
            if args.get("color").is_some() {
                let color = color_arg(args, "color")?.map(|c| [c[0], c[1], c[2]]);
                edits.push(Edit::SetTrackColor { track: id, color });
            }
            apply(h, Edit::Batch(edits))?;
            Ok(json!({ "track": id }))
        }
        "remove_track" => {
            let id = track_id(h, need_str(args, "track")?)?;
            apply(h, Edit::RemoveTrack { track: id })?;
            Ok(json!({ "removed": id }))
        }
        "set_sequence" => {
            let s = seq(h);
            let rate = get(args, "fps").and_then(Value::as_f64).map(fps_rate).unwrap_or(s.rate);
            let name = get(args, "name").and_then(Value::as_str).unwrap_or(&s.name).to_string();
            let width = get(args, "width").and_then(Value::as_u64).map(|v| v as u32).unwrap_or(s.width);
            let height = get(args, "height").and_then(Value::as_u64).map(|v| v as u32).unwrap_or(s.height);
            apply(h, Edit::SetSequenceSettings { name, width, height, rate })?;
            Ok(project_overview(h)["sequence"].clone())
        }
        "add_marker" => {
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
            let c = color_arg(args, "color")?.unwrap_or([250, 204, 21, 255]);
            let mut m = seq(h).markers.clone();
            m.retain(|x| x.at != at);
            m.push(Marker { at, name: get(args, "name").and_then(Value::as_str).unwrap_or_default().to_string(), color: [c[0], c[1], c[2]] });
            m.sort_by_key(|x| x.at);
            apply(h, Edit::SetMarkers(m))?;
            Ok(json!({ "marker": show_time(at, rate(h)) }))
        }
        "remove_marker" => {
            let at = time_arg(h, args, "at")?.ok_or("missing `at`")?;
            let mut m = seq(h).markers.clone();
            let before = m.len();
            m.retain(|x| x.at != at);
            if m.len() == before {
                return Err("no marker there".into());
            }
            apply(h, Edit::SetMarkers(m))?;
            Ok(json!({ "removed": true }))
        }
        "set_in_out" => {
            let s = seq(h);
            let (mut i, mut o) = (s.in_point, s.out_point);
            if args.get("in").is_some() {
                i = time_arg(h, args, "in")?;
            }
            if args.get("out").is_some() {
                o = time_arg(h, args, "out")?;
            }
            apply(h, Edit::SetInOut { in_point: i, out_point: o })?;
            Ok(json!({ "in": i, "out": o }))
        }
        "set_playhead" => {
            let at = time_arg(h, args, "at")?.ok_or("missing `at`")?;
            h.set_playhead(at);
            Ok(json!({ "playhead": show_time(h.playhead(), rate(h)) }))
        }
        "select" => {
            let ids: Vec<Id> = need(args, "clips")?.as_array().ok_or("`clips` must be a list")?.iter().map(|v| clip_id(h, v.as_str().unwrap_or_default())).collect::<Result<_, _>>()?;
            h.select(ids.clone());
            Ok(json!({ "selected": ids }))
        }
        "undo" => Ok(json!({ "undone": h.undo() })),
        "redo" => Ok(json!({ "redone": h.redo() })),
        "apply_edits" => {
            let edits: Vec<Edit> = serde_json::from_value(need(args, "edits")?.clone()).map_err(|e| format!("bad edits: {e} (describe topic:edits shows the format)"))?;
            apply(h, Edit::Batch(edits))?;
            Ok(json!({ "applied": true }))
        }
        "snapshot" if seq(h).kind.is_drawing() => {
            let at = time_arg(h, args, "at")?.unwrap_or(h.playhead());
            let max_w = get(args, "max_width").and_then(Value::as_u64).unwrap_or(960).clamp(64, 4096) as u32;
            let s = seq(h);
            let d = &s.drawing;
            let i = d.index_at(at).unwrap_or(0);
            let picture = match d.background {
                halos_core::backdrop::Background::Picture(m) => background_picture(h, m),
                _ => None,
            };
            if d.character.is_some() {
                let (px, w, ht, what) = crate::character_tools::picture(h, args, &halos_core::backdrop::Backdrop::new(&d.background, picture))?;
                return Ok(json!({ "png": crate::base64(&halos_core::paint::png(&px, w, ht)), "width": w, "height": ht, "shows": what }));
            }
            let (px, w, ht) = d.render_frame(i, s.width, s.height, max_w, &halos_core::backdrop::Backdrop::new(&d.background, picture));
            // Small pixel art is enlarged, or there would be nothing to see.
            let k = if d.pixel_art { max_w / w.max(ht).max(1) } else { 1 };
            let (px, w, ht) = halos_core::pixel::enlarged(&px, w, ht, k);
            let png = halos_core::paint::png(&px, w, ht);
            Ok(json!({ "png": crate::base64(&png), "width": w, "height": ht, "frame": i + 1, "at": show_time(at, s.rate) }))
        }
        "snapshot" | "launch_app" => Err("snapshot needs the Halos app open: call launch_app first".into()),
        "audio_levels" => {
            let anim = get(args, "animation").and_then(Value::as_bool).unwrap_or(false);
            if anim {
                let Some(i) = h.project().animation_index() else { return Err("there is no animation yet: add_sound starts one with its sound".into()) };
                h.use_sequence(i);
            }
            let s = seq(h);
            let r = s.rate;
            let end = s.duration();
            let from = time_arg(h, args, "from")?.unwrap_or(0).clamp(0, end);
            let to = time_arg(h, args, "to")?.unwrap_or(end).clamp(from, end);
            let step = get(args, "step").and_then(Value::as_f64).unwrap_or(if anim { r.frames_to_seconds(1) } else { 0.5 });
            if !(0.01..=60.0).contains(&step) {
                return Err("step must be 0.01 to 60 seconds".into());
            }
            let (a, b) = (r.frames_to_seconds(from), r.frames_to_seconds(to));
            if b - a > 600.0 {
                return Err("measure at most 10 minutes at a time".into());
            }
            let parts = halos_audio::audio_parts(s, &h.project().media, 0, end);
            let levels = halos_audio::levels(&parts, a, b, step);
            let round = |x: f64, k: f64| (x * k).round() / k;
            Ok(json!({
                "clips_heard": parts.len(),
                "silent": levels.iter().all(|l| l.peak_db <= -120.0),
                "levels": levels.iter().map(|l| {
                    let mut v = json!({ "at": round(l.at, 1000.0), "peak_db": round(l.peak_db as f64, 10.0), "rms_db": round(l.rms_db as f64, 10.0) });
                    if anim && let Some(f) = s.drawing.index_at((l.at * r.as_f64() + 1e-6).floor() as i64) {
                        v["frame"] = json!(f + 1);
                    }
                    v
                }).collect::<Vec<_>>(),
            }))
        }
        "export_video" => {
            // Sound needs no pictures, so it's written here; the rest needs the app's GPU.
            let ask = export_ask(h, args)?;
            if ask.settings.format.kind() != halos_export::Kind::Audio {
                return Err("export_video renders pictures on the GPU of the Halos app: call launch_app first, then export_video (sound-only formats wav/mp3/m4a work without it)".into());
            }
            let s = seq(h);
            let (from, to) = ask.range.unwrap_or((s.in_point.unwrap_or(0), s.out_point.unwrap_or_else(|| s.duration())));
            if to <= from {
                return Err("nothing to export: the range is empty".into());
            }
            let parts = halos_audio::audio_parts(s, &h.project().media, from, to);
            let secs = s.rate.frames_to_seconds(to - from);
            halos_export::export_audio(&ask.path, &ask.settings, &parts, secs)?;
            Ok(json!({ "path": ask.path.to_string_lossy(), "format": ask.settings.format.id(), "seconds": secs }))
        }
        "get_animation" => {
            if h.project().animation_index().is_none() {
                return Ok(json!({ "started": false, "note": "No animation yet: any other animation tool makes one (one frame, one layer)." }));
            }
            Ok(animation_overview(h))
        }
        "set_animation" => {
            let s = seq(h);
            let fps = get(args, "fps").and_then(Value::as_f64);
            let rate = match fps {
                Some(f) if (1.0..=120.0).contains(&f) => fps_rate(f),
                Some(_) => return Err("`fps` is 1-120 for an animation".into()),
                None => s.rate,
            };
            let size: Option<[u32; 2]> = match get(args, "size") {
                Some(v) => Some(serde_json::from_value(v.clone()).map_err(|_| "`size` must be [width, height] in px")?),
                None => None,
            };
            let w = get(args, "width").and_then(Value::as_u64).map(|v| v as u32).or(size.map(|s| s[0])).unwrap_or(s.width);
            let ht = get(args, "height").and_then(Value::as_u64).map(|v| v as u32).or(size.map(|s| s[1])).unwrap_or(s.height);
            let e = Edit::SetSequenceSettings { name: s.name.clone(), width: (w + 1) & !1, height: (ht + 1) & !1, rate };
            let play = match get(args, "play").and_then(Value::as_str) {
                Some(p) => Some(halos_core::PlayMode::parse(p).ok_or("`play` is loop, ping_pong or once")?),
                None => None,
            };
            if (rate, w, ht) != (s.rate, s.width, s.height) || play.is_none() {
                apply(h, e)?;
            }
            if let Some(p) = play {
                let mut d = drawing(h);
                d.play = p;
                if d != seq(h).drawing {
                    apply(h, Edit::SetDrawing(d))?;
                }
            }
            Ok(animation_overview(h))
        }
        "add_sound" => {
            let mid = media_id(h, need_str(args, "media")?)?;
            let m = h.project().media(mid).expect("found").clone();
            if m.kind == MediaKind::Image {
                return Err(format!("{} is a picture, not a sound", m.name));
            }
            if m.kind == MediaKind::Video && !m.has_audio {
                return Err(format!("{} has no sound", m.name));
            }
            let r = rate(h);
            let start = time_arg(h, args, "start")?.unwrap_or(0).max(0);
            let dur = m.duration_frames(r).unwrap_or(r.seconds_to_frames(10.0)).max(1);
            let clip = Clip::new(m.name.clone(), ClipSource::Media(mid), start, dur);
            let id = clip.id;
            let e = halos_core::add_audio(seq(h), clip);
            apply(h, e)?;
            Ok(json!({ "clip": id, "name": m.name, "start": show_time(start, r), "duration": show_time(dur, r) }))
        }
        "remove_sound" => {
            let key = need_str(args, "clip")?;
            let s = seq(h);
            let (id, ()) = pick("sound", key, s.tracks.iter().filter(|t| t.kind == TrackKind::Audio).flat_map(|t| &t.clips).map(|c| (c.id, c.name.clone(), ())))?;
            apply(h, Edit::RemoveClip { clip: id })?;
            Ok(json!({ "removed": id }))
        }
        "add_frame" => {
            let mut d = drawing(h);
            let cur = h.project().view.draw.frame_shown(&d, h.playhead());
            let at = match get(args, "after") {
                Some(v) => frame_number(&d, v, true)?,
                None => cur + 1,
            };
            let copy = get(args, "copy").and_then(Value::as_bool).unwrap_or(false);
            let i = match (copy, at) {
                (true, 0) => return Err("copy copies the frame it goes after: `after` must be 1 or more".into()),
                (true, _) => {
                    let i = d.duplicate_frame(at - 1).ok_or("no frame to copy")?;
                    if let Some(hold) = hold_arg(args)? {
                        d.frames[i].hold = hold;
                    }
                    i
                }
                (false, _) => d.insert_frame(at, hold_arg(args)?.unwrap_or(1)),
            };
            apply(h, Edit::SetDrawing(d.clone()))?;
            h.set_playhead(d.start_of(i));
            Ok(json!({ "frame": i + 1, "frames": d.frames.len() }))
        }
        "set_frame" => {
            let mut d = drawing(h);
            let mut i = frame_number(&d, need(args, "frame")?, false)?;
            if let Some(v) = get(args, "to") {
                let to = frame_number(&d, v, false)?;
                d.move_frame(i, to);
                i = to;
            }
            if let Some(v) = get(args, "copy_from") {
                let from = frame_number(&d, v, false)?;
                d.copy_frame(from, i);
            }
            if let Some(hold) = hold_arg(args)? {
                d.frames[i].hold = hold;
            }
            if d != seq(h).drawing {
                apply(h, Edit::SetDrawing(d.clone()))?;
            }
            if get(args, "go").and_then(Value::as_bool).unwrap_or(false) {
                h.set_playhead(d.start_of(i));
            }
            Ok(json!({ "frame": i + 1, "hold": d.frames[i].hold, "start": show_time(d.start_of(i), rate(h)) }))
        }
        "delete_frame" => {
            let mut d = drawing(h);
            let i = frame_number(&d, need(args, "frame")?, false)?;
            if !d.remove_frame(i) {
                return Err("an animation keeps at least one frame".into());
            }
            apply(h, Edit::SetDrawing(d.clone()))?;
            Ok(json!({ "frames": d.frames.len() }))
        }
        "add_layer" => {
            let mut d = drawing(h);
            let at = match get(args, "above").and_then(Value::as_str) {
                Some(k) => d.layer_index(layer_id(&d, k)?).expect("found"),
                None => h.project().view.draw.active_layer(&d).and_then(|id| d.layer_index(id)).unwrap_or(0),
            };
            let id = d.insert_layer(at, get(args, "name").and_then(Value::as_str).map(str::to_string));
            apply(h, Edit::SetDrawing(d.clone()))?;
            h.project_mut().view.draw.layer = Some(id);
            let l = &d.layers[d.layer_index(id).expect("added")];
            Ok(json!({ "id": id, "name": l.name, "layers": d.layers.len() }))
        }
        "update_layer" => {
            let mut d = drawing(h);
            let item = layer_item(&d, need_str(args, "layer")?)?;
            if let LayerItem::Group(g) = item {
                if let Some(k) = ["locked", "opacity", "alpha_lock", "clip", "blend", "reference", "still", "active"].into_iter().find(|k| get(args, k).is_some()) {
                    return Err(format!("`{k}` is for layers; a group takes name, visible, move, above and into"));
                }
                let gr = d.group_mut(g).expect("found");
                if let Some(v) = get(args, "name").and_then(Value::as_str).filter(|v| !v.trim().is_empty()) {
                    gr.name = v.trim().to_string();
                }
                if let Some(v) = get(args, "visible").and_then(Value::as_bool) {
                    gr.visible = v;
                }
            }
            if let LayerItem::Layer(id) = item {
                let i = d.layer_index(id).expect("found");
                if let Some(v) = get(args, "name").and_then(Value::as_str).filter(|v| !v.trim().is_empty()) {
                    d.layers[i].name = v.trim().to_string();
                }
                let l = &mut d.layers[i];
                for (key, slot) in [("visible", &mut l.visible), ("locked", &mut l.locked), ("alpha_lock", &mut l.alpha_lock), ("clip", &mut l.clip), ("reference", &mut l.reference)] {
                    if let Some(v) = get(args, key) {
                        *slot = v.as_bool().ok_or(format!("`{key}` is true or false"))?;
                    }
                }
                if let Some(v) = get(args, "opacity") {
                    let v = v.as_f64().ok_or("`opacity` must be a number")? as f32;
                    d.layers[i].opacity = v.clamp(0.0, 100.0);
                }
                if let Some(v) = get(args, "blend").and_then(Value::as_str) {
                    d.layers[i].blend = halos_core::LayerBlend::parse(v).ok_or_else(|| format!("no blend mode {v}: {}", halos_core::LayerBlend::ALL.map(|b| b.name()).join(", ")))?;
                }
                if let Some(v) = get(args, "still") {
                    let now = h.project().view.draw.frame_shown(&d, h.playhead());
                    d.set_still(id, v.as_bool().ok_or("`still` is true or false")?, now);
                }
            }
            if let Some(m) = get(args, "move").and_then(Value::as_str) {
                let up = match m {
                    "up" => true,
                    "down" => false,
                    _ => return Err("`move` is \"up\" or \"down\"".into()),
                };
                if !d.step_item(item, up) {
                    return Err(format!("it is already at the {} of its group (use `above` or `into` to leave the group)", if up { "top" } else { "bottom" }));
                }
            }
            if let Some(k) = get(args, "above").and_then(Value::as_str) {
                let target = layer_item(&d, k)?;
                if target == item || matches!(item, LayerItem::Group(g) if d.is_within(target, g)) {
                    return Err(format!("it can't go above \"{k}\" (a group can't go inside itself)"));
                }
                // False when it's already there: nothing to do.
                d.move_item(item, d.parent(target), Some(target));
            }
            if let Some(k) = get(args, "into").and_then(Value::as_str) {
                let parent = match k.trim() {
                    "" => None,
                    k => match layer_item(&d, k)? {
                        LayerItem::Group(g) => Some(g),
                        LayerItem::Layer(_) => return Err(format!("\"{k}\" is a layer, not a group")),
                    },
                };
                if let (LayerItem::Group(g), Some(p)) = (item, parent)
                    && d.is_within(LayerItem::Group(p), g)
                {
                    return Err("a group can't go inside itself".into());
                }
                d.move_item(item, parent, None);
            }
            if let Some(p) = d.problem() {
                return Err(p.into());
            }
            if d != seq(h).drawing {
                apply(h, Edit::SetDrawing(d.clone()))?;
            }
            if get(args, "active").and_then(Value::as_bool).unwrap_or(false)
                && let LayerItem::Layer(id) = item
            {
                h.project_mut().view.draw.layer = Some(id);
            }
            let o = animation_overview(h);
            Ok(json!({ "layers": o["layers"], "groups": o["groups"] }))
        }
        "remove_layer" => {
            let mut d = drawing(h);
            let ok = match layer_item(&d, need_str(args, "layer")?)? {
                LayerItem::Layer(id) => d.remove_layer(id),
                LayerItem::Group(g) => d.remove_group(g),
            };
            if !ok {
                return Err("an animation keeps at least one layer".into());
            }
            apply(h, Edit::SetDrawing(d.clone()))?;
            Ok(json!({ "layers": d.layers.len(), "groups": d.groups.len() }))
        }
        "group_layers" => {
            let mut d = drawing(h);
            let keys: Vec<&str> = match get(args, "layers") {
                Some(Value::Array(a)) => a.iter().map(|v| v.as_str().ok_or("`layers` holds layer or group names")).collect::<Result<_, _>>()?,
                _ => return Err("`layers` is a list of layer or group names".into()),
            };
            let items: Vec<LayerItem> = keys.iter().map(|k| layer_item(&d, k)).collect::<Result<_, _>>()?;
            if get(args, "ungroup").and_then(Value::as_bool).unwrap_or(false) {
                let [LayerItem::Group(g)] = items.as_slice() else { return Err("to ungroup, give one group".into()) };
                let name = d.group(*g).map(|g| g.name.clone()).unwrap_or_default();
                d.ungroup(*g);
                apply(h, Edit::SetDrawing(d.clone()))?;
                return Ok(json!({ "ungrouped": name, "groups": animation_overview(h)["groups"] }));
            }
            let g = d.group_items(&items, get(args, "name").and_then(Value::as_str).map(str::to_string)).ok_or("give at least one layer or group")?;
            apply(h, Edit::SetDrawing(d.clone()))?;
            let name = d.group(g).map(|g| g.name.clone()).unwrap_or_default();
            Ok(json!({ "group": g, "name": name, "groups": animation_overview(h)["groups"] }))
        }
        "set_background" => {
            use halos_core::backdrop::{Background, PaperTexture};
            let clear = get(args, "transparent").and_then(Value::as_bool).unwrap_or(false);
            let given = usize::from(clear) + ["color", "texture", "picture"].iter().filter(|k| get(args, k).is_some()).count();
            if given != 1 {
                return Err("give one of `color`, `texture`, `picture` or `transparent`:true".into());
            }
            let bg = if clear {
                Background::Clear
            } else if let Some(c) = color_arg(args, "color")? {
                Background::Color([c[0], c[1], c[2]])
            } else if let Some(t) = get(args, "texture").and_then(Value::as_str) {
                Background::Texture(PaperTexture::parse(t).ok_or_else(|| format!("no texture \"{t}\"; textures: {}", PaperTexture::ALL.map(|t| t.name()).join(", ")))?)
            } else {
                let key = need_str(args, "picture")?.to_string();
                // A file is imported first; otherwise it's media of the project.
                if std::path::Path::new(&key).is_file() {
                    let r = import_media(h, &json!({ "paths": [key.clone()] }))?;
                    if let Some(p) = r["problems"].as_array().and_then(|p| p.first()) {
                        return Err(p.as_str().unwrap_or("couldn't import it").to_string());
                    }
                }
                let mid = h.project().media.iter().find(|m| m.path == key).map(|m| m.id).map_or_else(|| media_id(h, &key), Ok)?;
                let m = h.project().media(mid).expect("found");
                if m.kind != MediaKind::Image {
                    return Err(format!("{} isn't a picture", m.name));
                }
                if background_picture(h, mid).is_none() {
                    return Err(format!("couldn't read {} as a picture", m.name));
                }
                Background::Picture(mid)
            };
            let mut d = drawing(h);
            if d.background != bg {
                d.background = bg;
                apply(h, Edit::SetDrawing(d))?;
            }
            Ok(json!({ "background": background_json(h) }))
        }
        "set_onion" => {
            let mut d = drawing(h);
            let o = &mut d.onion;
            if let Some(v) = get(args, "on").and_then(Value::as_bool) {
                o.on = v;
            }
            let max = halos_core::drawing::ONION_MAX as f64;
            if let Some(v) = get(args, "before").and_then(Value::as_f64) {
                o.before = v.clamp(0.0, max) as u32;
            }
            if let Some(v) = get(args, "after").and_then(Value::as_f64) {
                o.after = v.clamp(0.0, max) as u32;
            }
            if let Some(v) = get(args, "opacity").and_then(Value::as_f64) {
                o.opacity = v.clamp(0.0, 100.0).round() as f32;
            }
            for (k, v) in [("faded", &mut d.onion.faded), ("front", &mut d.onion.front)] {
                if let Some(on) = get(args, k).and_then(Value::as_bool) {
                    *v = on;
                }
            }
            let o = d.onion.clone();
            if d != seq(h).drawing {
                apply(h, Edit::SetDrawing(d))?;
            }
            serde_json::to_value(o).map_err(|e| e.to_string())
        }
        "set_draw_tool" => {
            let tool = match get(args, "tool").and_then(Value::as_str) {
                Some(t) => Some(DrawTool::parse(t).ok_or_else(|| format!("no tool {t}: {}", DrawTool::ALL.map(|t| t.name()).join(", ")))?),
                None => None,
            };
            let brush = match get(args, "brush").and_then(Value::as_str) {
                Some(b) => Some(brush_named(h, b)?),
                None => None,
            };
            let color = color_arg(args, "color")?;
            let size = size_arg(args)?;
            let opacity = opacity_arg(args)?;
            let pressure = pressure_arg(get(args, "pressure"))?;
            let edge = edge_arg(get(args, "edge"))?;
            let old = h.project().view.draw.clone();
            if let Some(Some(_)) = edge {
                // Said before anything changes.
                let mut d = old.clone();
                match &brush {
                    Some(Ok(b)) => d.use_brush(*b),
                    Some(Err(c)) => d.use_custom(c),
                    None => {}
                }
                d.tool = tool.unwrap_or(d.tool);
                if d.edge_made(d.tool, h.brushes()).is_none() {
                    return Err(format!("{} has no plain edge to change", d.pressure_key(d.tool).trim_start_matches("tool:")));
                }
            }
            crate::canvas_tools::tool_options(h, args)?;
            let stabilizer = smoothing_arg(args, "stabilizer", old.stabilizer)?;
            let weighted = smoothing_arg(args, "weighted", old.weighted)?;
            // One smoothing at a time: the one this call turns on wins.
            let wants = |key: &str, new: halos_core::drawing::Smoothing| get(args, key).is_some() && new.on;
            let on = match (wants("stabilizer", stabilizer), wants("weighted", weighted)) {
                (true, true) => return Err("only one pen smoothing at a time: turn on `stabilizer` or `weighted`, not both".into()),
                (true, false) => Some(SmoothingKind::Stabilizer),
                (false, true) => Some(SmoothingKind::Weighted),
                _ if stabilizer.on => Some(SmoothingKind::Stabilizer),
                _ if weighted.on => Some(SmoothingKind::Weighted),
                _ => None,
            };
            let st = &mut h.project_mut().view.draw;
            (st.stabilizer.amount, st.weighted.amount) = (stabilizer.amount, weighted.amount);
            st.use_smoothing(on);
            if let Some(v) = size {
                st.size = v;
            }
            if let Some(v) = opacity {
                st.opacity = v;
            }
            match &brush {
                Some(Ok(b)) => st.use_brush(*b),
                Some(Err(c)) => st.use_custom(c),
                None => {}
            }
            if let Some(t) = tool {
                st.tool = t;
            }
            if let Some(c) = color {
                st.color = c;
            }
            let mut out = json!({ "tool": st.tool.name(), "brush": st.brush.name(), "color": st.color, "size": st.size, "opacity": st.opacity, "stabilizer": st.stabilizer, "weighted": st.weighted, "smoothing": st.smoothing, "options": crate::canvas_tools::options_json(st) });
            if let Some(c) = &st.custom {
                // One of the user's own brushes, painting with `brush`'s texture.
                out["custom_brush"] = json!(c);
            }
            let st = st.clone();
            let (lib, key) = (h.brushes(), st.pressure_key(st.tool));
            let made = st.edge_made(st.tool, lib);
            match pressure {
                Some(PressureArg::Switch(on)) => lib.set_pressure(&key, on),
                Some(PressureArg::Set(v)) => lib.set_press(&key, press_arg(v, st.press(st.tool, lib)).map_err(|e| format!("`pressure` {e}"))?),
                None => {}
            }
            if let Some(e) = edge {
                lib.set_edge(&key, e.filter(|e| Some(*e) != made));
            }
            if pressure.is_some() || edge.is_some() {
                lib.save()?;
            }
            out["pressure"] = pressure_json(&st, st.tool, lib);
            out["pressure_settings"] = json!(st.press(st.tool, lib));
            out["edge"] = json!(made.map(|m| lib.edge(&key).unwrap_or(m)));
            Ok(out)
        }
        "get_brushes" => {
            let current = h.project().view.draw.clone();
            let lib = h.brushes();
            Ok(json!({
                "built_in": BrushKind::ALL.map(|b| json!({ "name": b.name(), "looks": b.about(), "favorite": lib.is_favorite(b.name()), "pressure": brush_pressure(lib, b, None) })),
                "ready_made": halos_core::brushes::extras().iter().map(|c| json!({ "name": c.name, "favorite": lib.is_favorite(&c.name), "pressure": brush_pressure(lib, c.base, Some(c)) })).collect::<Vec<_>>(),
                "yours": lib.custom.iter().map(|c| brush_json(lib, c)).collect::<Vec<_>>(),
                "set_by_hand": { "pressure": lib.press, "edge": lib.edges },
                "favorites": lib.favorites,
                "only_favorites": lib.only_favorites,
                "in_use": current.custom.clone().unwrap_or_else(|| current.brush.name().to_string()),
            }))
        }
        "save_brush" => {
            let name = get(args, "name").and_then(Value::as_str).ok_or("`name` is the brush's name")?.trim().to_string();
            let replace = get(args, "replace").and_then(Value::as_str).map(str::to_string);
            let base = match get(args, "base").and_then(Value::as_str) {
                Some(b) => Some(BrushKind::parse(b).filter(|b| !b.is_vector()).ok_or_else(|| format!("no base brush {b}: {}", BrushKind::ALL.iter().filter(|b| !b.is_vector()).map(|b| b.name()).collect::<Vec<_>>().join(", ")))?),
                None => None,
            };
            let tip = match get(args, "tip_image").and_then(Value::as_str).map(str::trim) {
                None => None,
                Some("") => Some(None),
                Some(path) => Some(Some(std::sync::Arc::new(tip_from_file(std::path::Path::new(path))?))),
            };
            let lib = h.brushes();
            // Changing: the brush named `replace`, else the one already called `name`.
            let old_name = match &replace {
                Some(r) => Some(lib.get(r).filter(|c| lib.is_own(&c.name)).map(|c| c.name.clone()).ok_or_else(|| format!("you have no brush called \"{r}\""))?),
                None => lib.get(&name).filter(|c| lib.is_own(&c.name)).map(|c| c.name.clone()),
            };
            let mut c = match &old_name {
                Some(o) => lib.get(o).cloned().expect("found"),
                None => halos_core::CustomBrush::from_base(&name, base.unwrap_or(BrushKind::Ink)),
            };
            if let Some(b) = base.filter(|b| *b != c.base) {
                let fresh = halos_core::CustomBrush::from_base(&name, b);
                c = halos_core::CustomBrush { tip: c.tip, follow: c.follow, spin: c.spin, ..fresh };
            }
            // Found by its name (case doesn't matter): it keeps its name as it was.
            if replace.is_some() || old_name.is_none() {
                c.name = name;
            }
            let num = |key: &str| -> Result<Option<f32>, String> {
                match get(args, key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(v) => v.as_f64().map(|v| Some(v as f32)).ok_or_else(|| format!("`{key}` is a number")),
                }
            };
            let flag = |key: &str| -> Result<Option<bool>, String> {
                match get(args, key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(v) => v.as_bool().map(Some).ok_or_else(|| format!("`{key}` is true or false")),
                }
            };
            for (key, slot) in [("min_size", &mut c.min_size), ("hardness", &mut c.hardness), ("spacing", &mut c.spacing), ("scatter", &mut c.scatter), ("grain", &mut c.grain), ("spin", &mut c.spin)] {
                if let Some(v) = num(key)? {
                    *slot = v;
                }
            }
            match get(args, "opacity") {
                None | Some(Value::Null) => {}
                Some(Value::Array(a)) if a.len() == 2 && a.iter().all(Value::is_number) => c.opacity = (a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32),
                Some(v) => {
                    let o = v.as_f64().ok_or("`opacity` is 0-1 or [no pressure, full pressure]")? as f32;
                    c.opacity = (o, o);
                }
            }
            if let Some(v) = flag("build")? {
                c.build = v;
            }
            if let Some(v) = flag("follow")? {
                c.follow = v;
            }
            if let Some(t) = tip {
                c.tip = t;
            }
            let favorite = flag("favorite")?;
            let pick = flag("use")?.unwrap_or(true);
            let lib = h.brushes();
            lib.put(c.clone(), old_name.as_deref())?;
            if let Some(f) = favorite {
                lib.set_favorite(&c.name, f);
            }
            lib.save()?;
            let out = brush_json(lib, &c);
            if pick {
                h.project_mut().view.draw.use_custom(&c);
            }
            Ok(json!({ "saved": out, "in_use": pick }))
        }
        "delete_brush" => {
            let name = get(args, "name").and_then(Value::as_str).ok_or("`name` is the brush's name")?.to_string();
            let lib = h.brushes();
            if !lib.remove(&name) {
                return Err(format!("you have no brush called \"{name}\""));
            }
            lib.save()?;
            let draw = &mut h.project_mut().view.draw;
            if draw.custom.as_deref().is_some_and(|c| c.trim().eq_ignore_ascii_case(name.trim())) {
                let base = draw.brush;
                draw.use_brush(base);
            }
            Ok(json!({ "deleted": name }))
        }
        "set_favorite_brush" => {
            let name = get(args, "name").and_then(Value::as_str).map(str::to_string);
            let only = get(args, "only_favorites").map(|v| v.as_bool().ok_or("`only_favorites` is true or false")).transpose()?;
            let on = get(args, "on").map(|v| v.as_bool().ok_or("`on` is true or false")).transpose()?.unwrap_or(true);
            if name.is_none() && only.is_none() {
                return Err("give a brush `name` (and `on`), or `only_favorites`".into());
            }
            if let Some(n) = &name {
                // Built-in brushes are kept under their id (ink), the user's under their name.
                let key = match brush_named(h, n)? {
                    Ok(b) => b.name().to_string(),
                    Err(c) => c.name,
                };
                h.brushes().set_favorite(&key, on);
            }
            let lib = h.brushes();
            if let Some(o) = only {
                lib.only_favorites = o;
            }
            lib.save()?;
            Ok(json!({ "favorites": lib.favorites, "only_favorites": lib.only_favorites }))
        }
        "draw" => {
            let (fi, layer, masked) = paint_target(h, args)?;
            let s = seq(h);
            let (w, ht) = (s.width, s.height);
            let fid = s.drawing.frames[fi].id;
            let mut r = s.drawing.frames[fi].cel(layer).cloned().unwrap_or_default();
            let mut vectors = s.drawing.frames[fi].vectors(layer).to_vec();
            let mut vectors_changed = false;
            let list: Vec<&Value> = match get(args, "strokes") {
                Some(Value::Array(a)) => a.iter().collect(),
                Some(_) => return Err("`strokes` is a list of strokes".into()),
                None => vec![args],
            };
            if list.is_empty() {
                return Err("no strokes: give `points`, `ellipse`, `rect` or `strokes`".into());
            }
            let mut dabs = 0;
            // Alpha lock / clipped to the layer below: where paint may go on this layer.
            let limit = h.project().view.draw.limit(&seq(h).drawing, fi, layer, w, ht);
            let guides = seq(h).drawing.guides.clone();
            let pixels = seq(h).drawing.pixel_art;
            for (k, st) in list.iter().enumerate() {
                // Options not set on the stroke come from the call, then the current tool.
                let opt = |key: &str| get(st, key).or_else(|| get(args, key));
                let mut ds = h.project().view.draw.clone();
                let tool = match opt("tool").and_then(Value::as_str) {
                    Some(t) => match DrawTool::parse(t) {
                        Some(t @ (DrawTool::Brush | DrawTool::Eraser | DrawTool::Blur | DrawTool::Smudge | DrawTool::Clone | DrawTool::Heal | DrawTool::Touch)) => t,
                        _ => return Err(format!("stroke {}: tool is brush, eraser, blur, smudge, clone, heal or touch", k + 1)),
                    },
                    None if matches!(ds.tool, DrawTool::Eraser | DrawTool::Blur | DrawTool::Smudge) => ds.tool,
                    None => DrawTool::Brush,
                };
                // On pixel art everything is painted with the pixel pen.
                let tool = match tool {
                    DrawTool::Blur | DrawTool::Smudge | DrawTool::Clone | DrawTool::Heal | DrawTool::Touch if pixels && opt("tool").is_some() => return Err(format!("stroke {}: {} would leave half-covered pixels on pixel art: use brush (ink lighten, darken or dither) or eraser", k + 1, tool.name())),
                    DrawTool::Blur | DrawTool::Smudge if pixels => DrawTool::Brush,
                    t => t,
                };
                if let Some(b) = opt("brush").and_then(Value::as_str) {
                    match brush_named(h, b).map_err(|e| format!("stroke {}: {e}", k + 1))? {
                        Ok(b) => (ds.brush, ds.custom) = (b, None),
                        Err(c) => (ds.brush, ds.custom) = (c.base, Some(c.name)),
                    }
                }
                // One of the user's own brushes (looked up only when one is in use).
                let custom = if ds.custom.is_some() { ds.custom_brush(tool, h.brushes()).cloned() } else { None };
                let one = |key: &str| -> Value { opt(key).map(|v| json!({ key: v })).unwrap_or(json!({})) };
                if let Some(c) = color_arg(&one("color"), "color")? {
                    ds.color = c;
                }
                stroke_size(&mut ds, &seq(h).drawing, &one("size"))?;
                if let Some(v) = opt("ink").and_then(Value::as_str) {
                    ds.pixel.ink = crate::canvas_tools::ink_named(v)?;
                }
                if let Some(v) = opt("touch").and_then(Value::as_str) {
                    ds.touch = crate::canvas_tools::touch_named(v)?;
                }
                let tool = if masked.is_some() {
                    if matches!(tool, DrawTool::Clone | DrawTool::Heal | DrawTool::Touch) {
                        return Err(format!("stroke {}: {} works on a picture, not on a mask", k + 1, tool.name()));
                    }
                    ds.mask_show = opt("show").and_then(Value::as_bool).unwrap_or(false);
                    let (s, t) = ds.for_mask(tool);
                    ds = s;
                    t
                } else {
                    tool
                };
                let pen = ds.pixel_pen(&seq(h).drawing, tool);
                if let Some(v) = opacity_arg(&one("opacity"))? {
                    ds.opacity = v;
                }
                let at = |e: String| format!("stroke {}: {e}", k + 1);
                let spec = ds.brush_spec(tool).expect("a painting tool");
                use halos_core::paint::Pressure;
                let pressure = match pressure_arg(opt("pressure")).map_err(at)? {
                    Some(PressureArg::Switch(Some(true))) => h.brushes().pressure_on(&ds.pressure_key(tool)),
                    Some(PressureArg::Switch(on)) => Pressure::from_switch(on),
                    Some(PressureArg::Set(v)) => Pressure::Set(press_arg(v, ds.press(tool, h.brushes())).map_err(|e| at(format!("`pressure` {e}")))?),
                    None => ds.pressure(tool, h.brushes()),
                };
                let edge = match edge_arg(opt("edge")).map_err(at)? {
                    Some(e) => e,
                    None => ds.edge(tool, h.brushes()),
                };
                let mut pts = stroke_points(st).map_err(|e| format!("stroke {}: {e}", k + 1))?;
                for p in &mut pts {
                    if pixels {
                        // The pixel pen has pressure settings of its own. [x, y] is that
                        // pixel, not its corner.
                        *p = halos_core::paint::Point { x: p.x + 0.5, y: p.y + 0.5, pressure: if pressure == Pressure::Off { 1.0 } else { p.pressure } };
                    } else {
                        p.pressure = pressure.force(&spec, p.pressure);
                    }
                }
                let smooth = get(st, "smooth").or_else(|| get(args, "smooth")).and_then(Value::as_bool).unwrap_or(false);
                dabs += pts.len();
                // Drawing assist: strokes keep to the guide's lines.
                let pts = match halos_core::guides::Assist::new(&guides, w, ht) {
                    Some(a) => a.steer(&pts),
                    None => pts,
                };
                if tool == DrawTool::Brush && spec.kind.is_vector() && !pixels {
                    let line = halos_core::VectorStroke::new(&pts, spec.color, spec.size, spec.opacity, smooth);
                    match (&limit, line) {
                        // A limited layer keeps the line as pixels, inside the limit.
                        (Some(l), Some(v)) => {
                            let mut t = r.clone();
                            for v in guides.copy_line(v, w, ht) {
                                v.paint(&mut t, w, ht);
                            }
                            halos_core::paint::limit_change(&r, &mut t, l);
                            r = t;
                        }
                        // Kept as a path: the curve is drawn from the points themselves.
                        (None, line) => {
                            vectors.extend(line.into_iter().flat_map(|v| guides.copy_line(v, w, ht)));
                            vectors_changed = true;
                        }
                        _ => {}
                    }
                    continue;
                }
                let pts = if smooth { halos_core::paint::smooth(&pts) } else { pts };
                let mut stroke = halos_core::paint::Stroke::new(spec.clone(), &r, w, ht).with_brush(custom.as_ref()).with_limit(limit.clone()).with_pixels(pen);
                if ds.textured_eraser && !pixels && tool == DrawTool::Eraser {
                    let own = if ds.custom.is_some() { ds.custom_brush(DrawTool::Brush, h.brushes()).cloned() } else { None };
                    stroke = stroke.textured(own.as_ref());
                }
                stroke = stroke.with_pressure(pressure).with_edge(edge);
                let wide: Vec<f32> = pts.iter().map(|p| stroke.radius(p.pressure)).collect();
                stroke = if tool == DrawTool::Clone {
                    let from: [f32; 2] = match opt("from") {
                        Some(v) => serde_json::from_value(v.clone()).map_err(|_| "`from` is [x, y] in canvas px")?,
                        None => return Err(format!("stroke {}: the clone tool needs `from` [x, y], the spot to copy", k + 1)),
                    };
                    let by = [0, 1].map(|i| (from[i] - [pts[0].x, pts[0].y][i]).round() as i32);
                    stroke.cloning(std::sync::Arc::new(halos_core::vector::flatten(&r, &vectors, w, ht).into_owned()), by)
                } else {
                    stroke.with_copies(guides.copies(w, ht))
                };
                let before = (tool == DrawTool::Heal).then(|| r.clone());
                halos_core::paint::run_stroke(&mut r, stroke, &pts);
                if let Some(b) = before {
                    r = halos_core::photo::healed(&b, &r, w, ht, limit.as_ref()).ok_or_else(|| format!("stroke {}: there's nothing to heal there, or nothing around it to heal it with", k + 1))?;
                }
                if tool == DrawTool::Eraser && limit.is_none() {
                    // The eraser cuts vector lines too.
                    for m in guides.copies(w, ht) {
                        let tip = |i: usize| {
                            let (x, y) = halos_core::guides::place(&m, pts[i].x, pts[i].y);
                            [x, y, wide[i]]
                        };
                        for i in 0..pts.len() {
                            vectors_changed |= halos_core::vector::erase(&mut vectors, tip(i.saturating_sub(1)), tip(i));
                        }
                    }
                }
            }
            let changed = set_cel(h, fid, layer, r, vectors_changed.then_some(vectors))?;
            Ok(json!({ "frame": fi + 1, "layer": layer_name(h, layer), "strokes": list.len(), "points": dabs, "changed": changed }))
        }
        "fill" => {
            let (fi, layer, masked) = paint_target(h, args)?;
            let num = |k: &str| get(args, k).and_then(Value::as_f64).ok_or(format!("`{k}` must be a number (canvas px)"));
            let (x, y) = (num("x")?, num("y")?);
            let s = seq(h);
            let (w, ht) = (s.width, s.height);
            if x < 0.0 || y < 0.0 || x >= w as f64 || y >= ht as f64 {
                return Err(format!("({x}, {y}) is off the canvas: it is {w}x{ht} px, from the top-left"));
            }
            let fid = s.drawing.frames[fi].id;
            let st = &h.project().view.draw;
            let color = color_arg(args, "color")?.unwrap_or(st.color);
            // A call's own settings; the user's are for their clicks.
            let o = halos_core::drawing::FillOptions {
                tolerance: f32_arg(args, "tolerance").unwrap_or(if s.drawing.pixel_art { 0.0 } else { 12.0 }),
                similar: get(args, "similar").and_then(Value::as_bool).unwrap_or(false),
                gap: f32_arg(args, "gap").unwrap_or(0.0).clamp(0.0, halos_core::drawing::GAP_MAX as f32) as u32,
                all_layers: get(args, "all_layers").and_then(Value::as_bool).unwrap_or(false),
            };
            let limit = st.limit(&s.drawing, fi, layer, w, ht);
            let filled = match masked {
                Some(l) => halos_core::photo::fill_mask(&s.drawing, fi, l, (x as i32, y as i32), o.tolerance, get(args, "show").and_then(Value::as_bool).unwrap_or(false), w, ht, limit.as_ref()),
                None => o.fill(&s.drawing, fi, layer, w, ht, x as i32, y as i32, color, limit.as_ref()),
            };
            let changed = match filled {
                Some(r) => set_cel(h, fid, layer, r, None)?,
                None => false,
            };
            Ok(json!({ "frame": fi + 1, "layer": layer_name(h, layer), "changed": changed }))
        }
        "clear_drawing" => {
            let d = drawing(h);
            let fi = match get(args, "frame") {
                Some(v) => frame_number(&d, v, false)?,
                None => h.project().view.draw.frame_shown(&d, h.playhead()),
            };
            let f = &d.frames[fi];
            let layers: Vec<Id> = match get(args, "layer").and_then(Value::as_str) {
                Some(k) => vec![layer_id(&d, k)?],
                None => f.cels.iter().map(|c| c.layer).collect(),
            };
            let edits: Vec<Edit> = layers.iter().filter(|l| f.cel(**l).is_some()).map(|&layer| Edit::SetCel { frame: f.id, layer, raster: Default::default(), vectors: Some(Vec::new()) }).collect();
            if edits.is_empty() {
                return Err(format!("nothing to clear: frame {} has no drawing there", fi + 1));
            }
            // With a selection, only what's in it goes.
            let s = seq(h);
            let (w, ht) = (s.width, s.height);
            let edits: Vec<Edit> = match h.project().view.draw.selected(w, ht) {
                Some(sel) => layers.iter().filter_map(|&layer| Some((layer, f.cel(layer)?))).map(|(layer, r)| Edit::SetCel { frame: f.id, layer, raster: halos_core::transform::lift(r, f.vectors(layer), Some(sel), w, ht).rest, vectors: Some(Vec::new()) }).collect(),
                None => edits,
            };
            if d != seq(h).drawing {
                apply(h, Edit::SetDrawing(d.clone()))?;
            }
            let n = edits.len();
            apply(h, if n == 1 { edits.into_iter().next().expect("one") } else { Edit::Batch(edits) })?;
            Ok(json!({ "frame": fi + 1, "cleared_layers": n }))
        }
        _ => crate::canvas_tools::call(h, name, args).or_else(|| crate::image_tools::call(h, name, args)).or_else(|| crate::photo_tools::call(h, name, args)).or_else(|| crate::character_tools::call(h, name, args)).unwrap_or_else(|| Err(format!("unknown tool {name}"))),
    }
}

fn title_anim(s: &str) -> Option<halos_core::TitleAnim> {
    use halos_core::TitleAnim::*;
    Some(match s.to_ascii_lowercase().replace([' ', '-'], "_").as_str() {
        "none" => None,
        "fade" => Fade,
        "slide_up" | "slideup" => SlideUp,
        "slide_left" | "slideleft" | "slide_in" => SlideLeft,
        "pop" => Pop,
        "typewriter" => Typewriter,
        "roll" | "credits" => Roll,
        _ => return Option::None,
    })
}

fn capitalize(s: &str) -> String {
    let mut c = s.trim().chars();
    c.next().map(|f| f.to_uppercase().chain(c.flat_map(|x| x.to_lowercase())).collect()).unwrap_or_default()
}

fn merge_patch(target: &mut Value, patch: &Value) {
    if let Value::Object(p) = patch {
        if !target.is_object() {
            *target = json!({});
        }
        let t = target.as_object_mut().expect("object");
        for (k, v) in p {
            if v.is_null() {
                t.remove(k);
            } else {
                merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    } else {
        *target = patch.clone();
    }
}

fn project_overview(h: &dyn Host) -> Value {
    let s = seq(h);
    let r = s.rate;
    let p = h.project();
    json!({
        "mode": h.mode(),
        "project": { "name": p.name, "file": h.project_path().map(|p| p.display().to_string()), "unsaved_changes": h.dirty() },
        "sequence": {
            "name": s.name, "width": s.width, "height": s.height, "fps": (r.as_f64() * 1000.0).round() / 1000.0,
            "duration": show_time(s.duration(), r),
            "in": s.in_point.map(|f| show_time(f, r)), "out": s.out_point.map(|f| show_time(f, r)),
            "markers": s.markers.iter().map(|m| json!({ "at": show_time(m.at, r), "name": m.name })).collect::<Vec<_>>(),
        },
        "playhead": show_time(h.playhead(), r),
        "selection": h.selection(),
        "tracks": shown_tracks(s).iter().map(|t| json!({
            "id": t.id, "name": t.name, "kind": if t.kind == TrackKind::Video { "video" } else { "audio" },
            "locked": t.locked, "enabled": t.enabled, "solo": t.solo,
            "clips": t.clips.iter().map(|c| clip_summary(h, c)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "media": p.media.iter().map(media_json).collect::<Vec<_>>(),
        "folders": p.bins,
        "characters": p.characters().map(|i| p.sequences[i].name.clone()).collect::<Vec<_>>(),
    })
}

fn media_json(m: &MediaItem) -> Value {
    json!({
        "id": m.id, "name": m.name, "kind": format!("{:?}", m.kind).to_lowercase(), "folder": m.bin,
        "seconds": m.duration_secs, "width": m.width, "height": m.height, "fps": m.fps, "has_audio": m.has_audio,
    })
}

pub(crate) fn import_media(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let paths: Vec<String> = serde_json::from_value(need(args, "paths")?.clone()).map_err(|_| "`paths` must be a list of strings")?;
    let folder = get(args, "folder").and_then(Value::as_str).unwrap_or_default().to_string();
    let folder = ensure_folder(h.project_mut(), &folder);
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for path in paths {
        let pb = std::path::PathBuf::from(&path);
        if let Some(m) = h.project().media.iter().find(|m| m.path == path) {
            out.push(media_json(m));
            continue;
        }
        if !pb.is_file() {
            problems.push(format!("{path}: no such file"));
            continue;
        }
        let Some(kind) = kind_of_path(&pb) else {
            problems.push(format!("{path}: not a video, audio or picture file Halos reads"));
            continue;
        };
        let name = pb.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut item = MediaItem::new(name, path.clone(), kind, folder.clone());
        match halos_media::probe(&path) {
            Ok(pr) => {
                item.duration_secs = if pr.is_still { None } else { pr.duration };
                item.width = pr.width;
                item.height = pr.height;
                item.fps = pr.fps;
                item.has_audio = pr.has_audio;
                item.probed = true;
            }
            Err(e) => {
                if kind != MediaKind::Image {
                    item.duration_secs = Some(10.0);
                }
                problems.push(format!("{path}: couldn't read its details ({e})"));
            }
        }
        out.push(media_json(&item));
        h.project_mut().media.push(item);
    }
    Ok(json!({ "media": out, "problems": problems }))
}

fn add_media_clip(h: &mut dyn Host, args: &Value) -> Result<Value, String> {
    let mid = media_id(h, need_str(args, "media")?)?;
    let m = h.project().media(mid).expect("found").clone();
    let r = rate(h);
    let start = time_arg(h, args, "start")?.unwrap_or(h.playhead()).max(0);
    let source_in = time_arg(h, args, "source_in")?.unwrap_or(0).max(0);
    let full = m.duration_frames(r).map(|d| d - source_in).unwrap_or(r.seconds_to_frames(5.0));
    let duration = time_arg(h, args, "duration")?.unwrap_or(full).max(1);
    let mut clip = Clip::new(m.name.clone(), ClipSource::Media(mid), start, duration);
    clip.source_in = source_in;
    let kind = if m.kind == MediaKind::Audio { TrackKind::Audio } else { TrackKind::Video };
    let mut edits = Vec::new();
    let track = place(h, get(args, "track").and_then(Value::as_str), kind, start, duration, &mut edits)?;
    let id = clip.id;
    let with_audio = get(args, "with_audio").and_then(Value::as_bool).unwrap_or(true);
    if m.kind == MediaKind::Video && m.has_audio && with_audio {
        // Picture and sound, linked so they move, trim and cut together.
        let link = Id::new();
        clip.link = Some(link);
        let mut a = clip.clone();
        a.id = Id::new();
        let atrack = place(h, None, TrackKind::Audio, start, duration, &mut edits)?;
        edits.push(Edit::AddClip { track, clip });
        edits.push(Edit::AddClip { track: atrack, clip: a });
    } else {
        edits.push(Edit::AddClip { track, clip });
    }
    apply(h, Edit::Batch(edits))?;
    h.select(vec![id]);
    added(h, id)
}

// ---------------------------------------------------------------------------------
// Animation (frame-by-frame drawing)

/// The sequence's drawing, started (one frame, one layer) if it wasn't an animation yet.
pub(crate) fn drawing(h: &dyn Host) -> Drawing {
    let mut d = seq(h).drawing.clone();
    d.ensure_started();
    d
}

/// A 1-based frame number as an index. `after`: 0 (before the first) and one past the
/// last are allowed too.
pub(crate) fn frame_number(d: &Drawing, v: &Value, after: bool) -> Result<usize, String> {
    let n = v.as_f64().ok_or("frame numbers are numbers, from 1")?.round() as i64;
    let (lo, hi) = if after { (0, d.frames.len() as i64) } else { (1, d.frames.len() as i64) };
    if n < lo || n > hi {
        return Err(format!("frame {n} doesn't exist: the animation has frames 1-{}", d.frames.len()));
    }
    Ok(n as usize - usize::from(!after))
}

fn hold_arg(args: &Value) -> Result<Option<u32>, String> {
    match get(args, "hold") {
        None => Ok(None),
        Some(v) => {
            let n = v.as_f64().ok_or("`hold` must be a number")?.round();
            if !(1.0..=10_000.0).contains(&n) {
                return Err("`hold` is at least 1".into());
            }
            Ok(Some(n as u32))
        }
    }
}

/// Brush size argument (px).
pub(crate) fn size_arg(args: &Value) -> Result<Option<f32>, String> {
    match get(args, "size") {
        None => Ok(None),
        Some(v) => {
            let n = v.as_f64().ok_or("`size` must be a number of px")? as f32;
            let r = halos_core::drawing::SIZE_RANGE;
            if !r.contains(&n) {
                return Err(format!("`size` is {}-{} px", r.start(), r.end()));
            }
            Ok(Some(n))
        }
    }
}

/// Sets the size a stroke on `d` asks for: the pixel pen's on pixel art, else the brush's.
pub(crate) fn stroke_size(st: &mut halos_core::DrawState, d: &Drawing, args: &Value) -> Result<(), String> {
    if d.pixel_art {
        if let Some(v) = f32_arg(args, "size") {
            st.pixel.size = crate::canvas_tools::pixel_size(v, "size")?;
        }
    } else if let Some(v) = size_arg(args)? {
        st.size = v;
    }
    Ok(())
}

/// Brush opacity argument (percent).
fn opacity_arg(args: &Value) -> Result<Option<f32>, String> {
    match get(args, "opacity") {
        None => Ok(None),
        Some(v) => {
            let n = v.as_f64().ok_or("`opacity` must be a percent")? as f32;
            if !(1.0..=100.0).contains(&n) {
                return Err("`opacity` is 1-100 (%)".into());
            }
            Ok(Some(n))
        }
    }
}

/// The frame (index) and layer a drawing tool works on: `frame` (default the current
/// one) and `layer` (default the active one). The animation is started if needed, and
/// locked layers are refused.
pub(crate) fn cel_target(h: &mut dyn Host, args: &Value) -> Result<(usize, Id), String> {
    let (fi, layer) = any_target(h, args)?;
    if let Some(l) = seq(h).drawing.layers.iter().find(|l| l.id == layer && l.adjust.is_some()) {
        return Err(format!("{} is an adjustment layer, with no picture of its own: give the picture's `layer`, or change it with adjust_layer", l.name));
    }
    Ok((fi, layer))
}

/// What painting tools work on: the frame, what to paint on (a layer, or its mask with
/// `mask`:true and always on an adjustment layer), and the layer when it's its mask.
pub(crate) fn paint_target(h: &mut dyn Host, args: &Value) -> Result<(usize, Id, Option<Id>), String> {
    let (fi, layer) = any_target(h, args)?;
    let l = seq(h).drawing.layers.iter().find(|l| l.id == layer).expect("found");
    if l.adjust.is_none() && get(args, "mask").and_then(Value::as_bool) != Some(true) {
        return Ok((fi, layer, None));
    }
    let m = l.mask.ok_or_else(|| format!("{} has no mask: layer_mask {{\"action\":\"add\"}} first", l.name))?;
    Ok((fi, m, Some(layer)))
}

fn any_target(h: &mut dyn Host, args: &Value) -> Result<(usize, Id), String> {
    let d = drawing(h);
    if d != seq(h).drawing {
        apply(h, Edit::SetDrawing(d.clone()))?;
    }
    let fi = match get(args, "frame") {
        Some(v) => frame_number(&d, v, false)?,
        None => h.project().view.draw.frame_shown(&d, h.playhead()),
    };
    let layer = match get(args, "layer").and_then(Value::as_str) {
        Some(k) => layer_id(&d, k)?,
        None => h.project().view.draw.active_layer(&d).ok_or("the animation has no layers")?,
    };
    let l = d.layers.iter().find(|l| l.id == layer).expect("found");
    if l.locked {
        return Err(format!("{} is locked: update_layer {{\"layer\":\"{}\",\"locked\":false}} first", l.name, l.name));
    }
    Ok((fi, layer))
}

/// Stores a layer's new drawing in a frame: its pixels, and its vector strokes if given
/// (else they stay). False if it didn't change.
pub(crate) fn set_cel(h: &mut dyn Host, frame: Id, layer: Id, mut raster: halos_core::paint::Raster, vectors: Option<Vec<halos_core::VectorStroke>>) -> Result<bool, String> {
    raster.prune();
    match h.apply(Edit::SetCel { frame, layer, raster, vectors }) {
        Ok(()) => Ok(true),
        Err(halos_core::EditError::NothingToDo) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) fn layer_name(h: &dyn Host, id: Id) -> String {
    seq(h).drawing.layers.iter().find(|l| l.id == id || l.mask == Some(id)).map(|l| l.name.clone()).unwrap_or_default()
}

/// A stroke's path: `points`, `ellipse` or `rect`, in canvas px.
pub(crate) fn stroke_points(st: &Value) -> Result<Vec<halos_core::paint::Point>, String> {
    use halos_core::paint::Point;
    let nums = |key: &str, n: usize| -> Result<Option<Vec<f32>>, String> {
        match get(st, key) {
            None => Ok(None),
            Some(v) => {
                let a: Vec<f32> = serde_json::from_value(v.clone()).map_err(|_| format!("`{key}` must be {n} numbers"))?;
                if a.len() != n {
                    return Err(format!("`{key}` must be {n} numbers"));
                }
                Ok(Some(a))
            }
        }
    };
    if let Some(e) = nums("ellipse", 4)? {
        let (cx, cy, rx, ry) = (e[0], e[1], e[2].abs(), e[3].abs());
        let n = ((rx.max(ry) * 0.6) as usize).clamp(24, 720);
        return Ok((0..=n).map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            Point { x: cx + rx * a.cos(), y: cy + ry * a.sin(), pressure: 1.0 }
        }).collect());
    }
    if let Some(r) = nums("rect", 4)? {
        let (x, y, w, ht) = (r[0], r[1], r[2], r[3]);
        let p = |x: f32, y: f32| Point { x, y, pressure: 1.0 };
        return Ok(vec![p(x, y), p(x + w, y), p(x + w, y + ht), p(x, y + ht), p(x, y)]);
    }
    let Some(v) = get(st, "points") else { return Err("give `points`, `ellipse` or `rect`".into()) };
    let list = v.as_array().ok_or("`points` is a list of [x,y] or [x,y,pressure]")?;
    if list.is_empty() {
        return Err("`points` is empty".into());
    }
    list.iter()
        .map(|p| {
            let get_n = |i: usize, k: &str| p.get(i).or_else(|| p.get(k)).and_then(Value::as_f64);
            let (x, y) = (get_n(0, "x").ok_or("each point is [x,y] or [x,y,pressure]")?, get_n(1, "y").ok_or("each point is [x,y] or [x,y,pressure]")?);
            let pressure = get_n(2, "pressure").unwrap_or(1.0).clamp(0.0, 1.0);
            Ok(Point { x: x as f32, y: y as f32, pressure: pressure as f32 })
        })
        .collect()
}

/// A layer or a group of the animation, by id or name.
fn layer_item(d: &Drawing, key: &str) -> Result<LayerItem, String> {
    let all = d.layers.iter().map(|l| (l.id, l.name.clone(), false)).chain(d.groups.iter().map(|g| (g.id, g.name.clone(), true)));
    let (id, group) = pick("layer or group", key, all)?;
    Ok(if group { LayerItem::Group(id) } else { LayerItem::Layer(id) })
}

pub(crate) fn layer_id(d: &Drawing, key: &str) -> Result<Id, String> {
    pick("layer", key, d.layers.iter().map(|l| (l.id, l.name.clone(), ()))).map(|(i, _)| i)
}

/// A pen smoothing setting: true/false, a strength 1-100 (turns it on), or {on, amount}.
fn smoothing_arg(args: &Value, key: &str, mut s: halos_core::drawing::Smoothing) -> Result<halos_core::drawing::Smoothing, String> {
    let amount = |v: &Value| match v.as_f64() {
        Some(a) if (1.0..=100.0).contains(&a) => Ok(a as f32),
        _ => Err(format!("`{key}` strength is 1-100")),
    };
    match get(args, key) {
        None | Some(Value::Null) => {}
        Some(Value::Bool(on)) => s.on = *on,
        Some(v @ Value::Number(_)) => {
            s.amount = amount(v)?;
            s.on = true;
        }
        Some(Value::Object(o)) => {
            if let Some(on) = o.get("on") {
                s.on = on.as_bool().ok_or_else(|| format!("`{key}.on` is true or false"))?;
            }
            if let Some(a) = o.get("amount") {
                s.amount = amount(a)?;
            }
        }
        Some(_) => return Err(format!("`{key}` is true/false, a strength 1-100, or {{on, amount}}")),
    }
    Ok(s)
}

/// The brush called `name`: a built-in one (`Ok`) or one of the user's own (`Err`, a copy).
fn brush_named(h: &mut dyn Host, name: &str) -> Result<Result<BrushKind, halos_core::CustomBrush>, String> {
    if let Some(b) = BrushKind::parse(name) {
        return Ok(Ok(b));
    }
    let lib = h.brushes();
    lib.get(name).cloned().map(Err).ok_or_else(|| {
        let yours: Vec<&str> = lib.custom.iter().map(|c| c.name.as_str()).collect();
        format!("no brush {name}: built in: {}; ready-made: {}; yours: {}", BrushKind::ALL.map(|b| b.name()).join(", "), halos_core::brushes::extras().iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", "), if yours.is_empty() { "none yet (save_brush)".to_string() } else { yours.join(", ") })
    })
}

/// `pressure` as given.
#[derive(Clone, Copy)]
enum PressureArg<'a> {
    /// true, false or "own" (`None`).
    Switch(Option<bool>),
    /// Its settings, already looked over (see [`press_arg`]).
    Set(&'a Value),
}

fn pressure_arg(v: Option<&Value>) -> Result<Option<PressureArg<'_>>, String> {
    Ok(Some(match v {
        None => return Ok(None),
        Some(Value::Bool(on)) => PressureArg::Switch(Some(*on)),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("own") => PressureArg::Switch(None),
        Some(v) => {
            press_arg(v, Default::default()).map_err(|e| format!("`pressure` {e}"))?;
            PressureArg::Set(v)
        }
    }))
}

/// Pen pressure settings as given ({sensitivity, size, opacity}, percent); what's left out
/// stays as `now`.
pub(crate) fn press_arg(v: &Value, now: halos_core::paint::Press) -> Result<halos_core::paint::Press, String> {
    const HOW: &str = "is true, false, \"own\" (as the brush was made) or {sensitivity, size, opacity}, each 0-100";
    let o = v.as_object().filter(|o| !o.is_empty()).ok_or(HOW)?;
    let mut s = now;
    for (key, v) in o {
        let slot = match key.as_str() {
            "sensitivity" => &mut s.sensitivity,
            "size" => &mut s.size,
            "opacity" => &mut s.opacity,
            _ => return Err(HOW.into()),
        };
        *slot = v.as_f64().filter(|v| (0.0..=100.0).contains(v)).ok_or(HOW)?.round() as u8;
    }
    Ok(s)
}

/// `edge` as given: percent, or "own" (`Some(None)`); `None` when left out.
fn edge_arg(v: Option<&Value>) -> Result<Option<Option<u8>>, String> {
    match v {
        None => Ok(None),
        Some(Value::String(s)) if s.eq_ignore_ascii_case("own") => Ok(Some(None)),
        Some(v) => v.as_f64().filter(|v| (0.0..=100.0).contains(v)).map(|v| Some(Some(v.round() as u8))).ok_or("`edge` is 0 (soft) to 100 (sharp), or \"own\" (as the brush was made)".into()),
    }
}

fn pressure_name(p: halos_core::paint::Pressure, felt: bool) -> Value {
    use halos_core::paint::Pressure;
    json!(match (p, felt) {
        (Pressure::On | Pressure::Set(_), _) => "on",
        (Pressure::Off, _) => "off",
        (Pressure::Own, true) => "own_on",
        (Pressure::Own, false) => "own_off",
    })
}

/// Whether `tool`, with the brush in use, answers to pen pressure.
fn pressure_json(st: &halos_core::DrawState, tool: DrawTool, lib: &halos_core::BrushLibrary) -> Value {
    pressure_name(st.pressure(tool, lib), st.pressure_felt(tool, lib))
}

fn brush_pressure(lib: &halos_core::BrushLibrary, kind: BrushKind, c: Option<&halos_core::CustomBrush>) -> Value {
    let p = lib.pressure(c.map_or(kind.name(), |c| &c.name));
    pressure_name(p, p.felt(kind, halos_core::paint::PaintOp::Paint, c))
}

/// One of the user's brushes, for an agent (the tip picture as its size only).
fn brush_json(lib: &halos_core::BrushLibrary, c: &halos_core::CustomBrush) -> Value {
    json!({
        "name": c.name,
        "pressure": brush_pressure(lib, c.base, Some(c)),
        "base": c.base.name(),
        "min_size": c.min_size,
        "opacity": [c.opacity.0, c.opacity.1],
        "hardness": c.hardness,
        "spacing": c.spacing,
        "scatter": c.scatter,
        "grain": c.grain,
        "build": c.build,
        "tip": c.tip.as_ref().map(|t| json!({ "size": t.size })),
        "follow": c.follow,
        "spin": c.spin,
        "favorite": lib.is_favorite(&c.name),
    })
}

/// A brush tip from a PNG file.
fn tip_from_file(path: &std::path::Path) -> Result<halos_core::BrushTip, String> {
    let img = image::open(path).map_err(|e| format!("can't read {}: {e}", path.display()))?.to_rgba8();
    halos_core::BrushTip::from_rgba(img.width(), img.height(), img.as_raw()).map_err(|e| format!("{}: {e}", path.display()))
}

/// The animation's background, for get_animation and set_background.
fn background_json(h: &dyn Host) -> Value {
    use halos_core::backdrop::Background;
    match &seq(h).drawing.background {
        Background::Clear => json!({ "transparent": true }),
        Background::Color(c) => json!({ "color": c }),
        Background::Texture(t) => json!({ "texture": t.name() }),
        Background::Picture(m) => json!({ "picture": h.project().media(*m).map(|m| m.name.clone()), "media": m }),
    }
}

/// A picture background's picture, read like the app does (at most 2048 px).
pub(crate) fn background_picture(h: &dyn Host, media: Id) -> Option<halos_core::backdrop::Picture> {
    let path = &h.project().media(media)?.path;
    let (f, _, _) = halos_media::decode::image_thumbnail(path, 2048, 2048)?;
    Some(halos_core::backdrop::Picture { width: f.width, height: f.height, rgba: std::sync::Arc::new(f.data) })
}

pub(crate) fn animation_overview(h: &dyn Host) -> Value {
    let s = seq(h);
    let d = &s.drawing;
    let r = s.rate;
    let st = &h.project().view.draw;
    let active = st.active_layer(d);
    let sound: Vec<Value> = s.tracks.iter().filter(|t| t.kind == TrackKind::Audio).flat_map(|t| &t.clips).map(|c| json!({ "clip": c.id, "name": c.name, "start": show_time(c.start, r), "duration": show_time(c.duration, r) })).collect();
    json!({
        "started": d.is_started(),
        "fps": r.as_f64(),
        "size": [s.width, s.height],
        "length": show_time(d.len(), r),
        "current_frame": d.index_at(h.playhead()).map(|i| i + 1),
        "frames": d.frames.iter().enumerate().map(|(i, f)| (json!({ "frame": i + 1, "id": f.id, "hold": f.hold, "start": show_time(d.start_of(i), r), "drawn": d.layers.iter().filter(|l| f.cel(l.id).is_some()).map(|l| l.name.clone()).collect::<Vec<_>>() }), f)).map(|(mut j, f)| {
            let counts: serde_json::Map<String, Value> = d.layers.iter().filter(|l| !f.vectors(l.id).is_empty()).map(|l| (l.name.clone(), json!(f.vectors(l.id).len()))).collect();
            if !counts.is_empty() {
                j["vector_strokes"] = Value::Object(counts);
            }
            j
        }).collect::<Vec<_>>(),
        "layers": d.layers.iter().map(|l| {
            let mut j = json!({ "id": l.id, "name": l.name, "visible": l.visible, "locked": l.locked, "opacity": l.opacity, "active": Some(l.id) == active });
            for (key, on) in [("alpha_lock", l.alpha_lock), ("reference", l.reference), ("still", l.still)] {
                if on {
                    j[key] = json!(true);
                }
            }
            if l.blend != Default::default() {
                j["blend"] = json!(l.blend.name());
            }
            if l.mask.is_some() {
                j["mask"] = json!(true);
            }
            if let Some(t) = &l.adjust {
                (j["adjustment"], j["settings"]) = (json!(t.what), crate::canvas_tools::settings_json(t));
            }
            if l.clip {
                // The layer it paints over (null: nothing below it in its group).
                j["clip"] = json!(true);
                j["clips_to"] = json!(d.clip_base(l.id).and_then(|b| d.layers.iter().find(|x| x.id == b)).map(|x| x.name.clone()));
            }
            if let Some(g) = l.group.and_then(|g| d.group(g)) {
                j["group"] = json!(g.name);
            }
            j
        }).collect::<Vec<_>>(),
        "groups": d.groups.iter().map(|g| json!({ "id": g.id, "name": g.name, "visible": g.visible, "in": g.parent.and_then(|p| d.group(p)).map(|p| p.name.clone()), "layers": d.layers.iter().filter(|l| d.is_within(LayerItem::Layer(l.id), g.id)).map(|l| l.name.clone()).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "onion": d.onion,
        "background": background_json(h),
        "tool": st.tool.name(),
        "brush": st.brush.name(),
        "brush_size": st.size,
        "brush_opacity": st.opacity,
        "stabilizer": st.stabilizer,
        "weighted": st.weighted,
        "smoothing": st.smoothing,
        "options": crate::canvas_tools::options_json(st),
        "guide": crate::canvas_tools::guide_json(d),
        "play": d.play.name(),
        "selection": st.selected(s.width, s.height).and_then(|s| s.bounds()),
        "ready_made_brushes": halos_core::brushes::extras().iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        "brushes": BrushKind::ALL.map(|b| json!({ "name": b.name(), "looks": b.about() })),
        "color": st.color,
        "sound": sound,
    })
}

fn describe(topic: &str) -> Result<Value, String> {
    Ok(match topic {
        "clip" => {
            let mut shape = Clip::new("Star", ClipSource::Shape { kind: ShapeKind::Star, style: ShapeStyle::new(ShapeKind::Star, 300.0, 300.0) }, 0, 150);
            shape.transform.scale = Param { value: 100.0, keys: vec![halos_core::Keyframe { at: 0, value: 50.0, ease: Ease::EaseInOut }, halos_core::Keyframe { at: 30, value: 100.0, ease: Ease::Linear }] };
            json!({
                "about": "A clip as JSON (what get_clip returns and update_clip patches). Values that can animate are {value, keys:[{at,value,ease}]}: `at` is frames from the clip start; `ease` is the curve to the next key.",
                "shape_example": shape,
                "sources": {
                    "media": ClipSource::Media(Id::new()),
                    "title": ClipSource::Title { text: "Hello".into(), style: TitleStyle::default() },
                    "solid": ClipSource::Color { rgba: [20, 20, 20, 255] },
                    "adjustment": ClipSource::Adjustment,
                },
            })
        }
        "edits" => {
            let c = Clip::new("Solid", ClipSource::Color { rgba: [0, 0, 0, 255] }, 0, 60);
            let (t, k) = (Id::new(), c.id);
            json!({
                "about": "apply_edits takes a list of these (serde JSON of halos_core::Edit). Ids come from get_project / get_clip.",
                "examples": [
                    Edit::AddClip { track: t, clip: c.clone() },
                    Edit::MoveClip { clip: k, track: t, start: 90 },
                    Edit::Trim { clip: k, new_start: 10, new_end: 50 },
                    Edit::Split { clip: k, at: 30 },
                    Edit::SplitAll { at: 30 },
                    Edit::RemoveClip { clip: k },
                    Edit::RippleDelete { clip: k },
                    Edit::ReplaceClip { clip: c },
                    Edit::AddTrack { track: Track::new(TrackKind::Video, "V0") },
                    Edit::SetTrack { track: t, name: "B-roll".into(), locked: false, enabled: true, solo: false },
                    Edit::SetInOut { in_point: Some(0), out_point: Some(300) },
                ],
            })
        }
        "effects" => json!(halos_effects::catalog::EFFECTS.iter().map(|e| json!({
            "id": e.id, "name": e.name, "category": e.category, "about": e.about, "drawn": halos_effects::catalog::is_ready(e.id),
            "params": e.params.iter().map(|p| json!({ "name": p.name, "min": p.min, "max": p.max, "default": p.default, "unit": p.unit, "options": match p.kind { halos_effects::catalog::Kind::Choice(o) => json!(o), _ => Value::Null }, "color_channel": match p.kind { halos_effects::catalog::Kind::Color(c) => json!(["red", "green", "blue"][c as usize % 3]), _ => Value::Null } })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>()),
        "transitions" => json!(halos_effects::catalog::TRANSITIONS.iter().map(|t| json!({ "id": t.id, "name": t.name, "about": t.about, "params": t.params.iter().map(|p| json!({ "name": p.name, "min": p.min, "max": p.max, "default": p.default, "unit": p.unit, "options": match p.kind { halos_effects::catalog::Kind::Choice(o) => json!(o), _ => Value::Null } })).collect::<Vec<_>>() })).collect::<Vec<_>>()),
        "shapes" => json!({ "kinds": ShapeKind::ALL, "style_example": ShapeStyle::new(ShapeKind::Rectangle, 400.0, 300.0), "about": "Patch clip.source.Shape.style with update_clip: fill_kind Solid/Linear/Radial/Media, feather, invert, stroke..." }),
        "title" => json!({ "style_example": TitleStyle::default(), "about": "Patch clip.source.Title with update_clip, e.g. {\"source\":{\"Title\":{\"text\":\"New\",\"style\":{\"size\":120}}}}" }),
        "lighting" => lighting_report(None, false),
        t => return Err(format!("no topic {t}: clip, edits, effects, transitions, shapes, title, lighting")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;

    fn call_ok(h: &mut Session, name: &str, args: Value) -> Value {
        call(h, name, &args).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    #[test]
    fn an_agent_can_draw_a_bouncing_ball() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "width": 640, "height": 360, "fps": 12 }));
        call_ok(&mut h, "set_draw_tool", json!({ "brush": "ink", "size": 6, "color": [20, 20, 20] }));
        // Frame 1: a ball outline, filled yellow, and a ground line.
        let r = call_ok(&mut h, "draw", json!({ "strokes": [{ "ellipse": [320, 100, 40, 40] }, { "points": [[40, 300], [600, 300]], "brush": "pencil", "size": 4 }] }));
        assert_eq!((r["frame"].as_u64(), r["strokes"].as_u64(), r["changed"].as_bool()), (Some(1), Some(2), Some(true)));
        assert_eq!(call_ok(&mut h, "fill", json!({ "x": 320, "y": 100, "color": [250, 214, 10] }))["changed"], true);
        let pix = |h: &Session, f: usize, x: i32, y: i32| h.project().sequences[h.project().animation_index().unwrap()].drawing.frames[f].cels[0].raster.pixel(x, y);
        assert_eq!(pix(&h, 0, 320, 100), [250, 214, 10, 255], "filled inside");
        assert_eq!(pix(&h, 0, 360, 100)[..3], [20, 20, 20], "the outline");
        assert_eq!(pix(&h, 0, 320, 300)[3] > 0, true, "the ground");
        // Frame 2: copy, then move the ball down (on its own layer it would be cleaner,
        // but this moves the whole layer: the ground too).
        assert_eq!(call_ok(&mut h, "add_frame", json!({ "copy": true }))["frame"], 2);
        call_ok(&mut h, "move_drawing", json!({ "dy": 150 }));
        assert_eq!(pix(&h, 1, 320, 250), [250, 214, 10, 255]);
        assert_eq!(pix(&h, 0, 320, 250)[3], 0, "frame 1 is unchanged");
        // Erase part of frame 2 with the eraser.
        call_ok(&mut h, "draw", json!({ "tool": "eraser", "size": 30, "points": [[300, 250], [340, 250]] }));
        assert_eq!(pix(&h, 1, 320, 250)[3], 0);
        // The overview says what's drawn where; a snapshot renders it without the app.
        let a = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(a["frames"][1]["drawn"], json!(["Layer 1"]));
        assert_eq!((a["size"].clone(), a["brush_size"].clone()), (json!([640, 360]), json!(6.0)));
        let snap = call_ok(&mut h, "snapshot", json!({ "at": 0, "max_width": 320 }));
        assert_eq!((snap["width"].as_u64(), snap["height"].as_u64(), snap["frame"].as_u64()), (Some(320), Some(180), Some(1)));
        assert!(snap["png"].as_str().unwrap().starts_with("iVBORw0KGgo"), "a PNG, base64");
        // Locked layers are refused; clear and undo.
        call_ok(&mut h, "update_layer", json!({ "layer": "Layer 1", "locked": true }));
        assert!(call(&mut h, "draw", &json!({ "points": [[1, 1], [5, 5]] })).unwrap_err().contains("locked"));
        call_ok(&mut h, "update_layer", json!({ "layer": "Layer 1", "locked": false }));
        assert_eq!(call_ok(&mut h, "clear_drawing", json!({ "frame": 2 }))["cleared_layers"], 1);
        assert!(call(&mut h, "clear_drawing", &json!({ "frame": 2 })).is_err(), "nothing left to clear");
        call_ok(&mut h, "undo", json!({}));
        assert_eq!(pix(&h, 1, 320, 222), [250, 214, 10, 255], "undo brings the drawing back");
        // Bad input explains itself.
        assert!(call(&mut h, "draw", &json!({})).unwrap_err().contains("points"));
        assert!(call(&mut h, "draw", &json!({ "points": [[1, 2]], "size": 9000 })).unwrap_err().contains("size"));
        assert!(call(&mut h, "fill", &json!({ "x": 9000, "y": 1 })).unwrap_err().contains("off the canvas"));
        assert!(call(&mut h, "draw", &json!({ "frame": 9, "points": [[1, 2]] })).unwrap_err().contains("doesn't exist"));
        // A smooth curve through 3 points touches more pixels than the two straight lines.
        call_ok(&mut h, "add_frame", json!({}));
        call_ok(&mut h, "draw", json!({ "points": [[100, 200], [200, 100], [300, 200]], "smooth": true }));
        assert!(call_ok(&mut h, "get_animation", json!({}))["frames"][2]["drawn"].as_array().unwrap().len() == 1);
    }

    #[test]
    fn an_agent_can_draw_with_the_vector_pen() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "width": 640, "height": 360, "fps": 12 }));
        assert_eq!(call_ok(&mut h, "set_draw_tool", json!({ "brush": "vector_pen", "size": 6, "color": [20, 20, 20] }))["brush"], "vector_pen");
        // A closed box kept as a vector path (sharp corners), and a smooth curve.
        call_ok(&mut h, "draw", json!({ "strokes": [{ "rect": [200, 100, 240, 160] }, { "points": [[40, 320], [320, 260], [600, 320]], "smooth": true }] }));
        let cel = |h: &Session| h.project().sequences[h.project().animation_index().unwrap()].drawing.frames[0].cels[0].clone();
        let c = cel(&h);
        assert_eq!((c.vectors.len(), c.raster.is_empty()), (2, true), "vector strokes, no pixels");
        assert_eq!((c.vectors[0].smooth, c.vectors[1].smooth), (false, true));
        let a = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!((a["frames"][0]["drawn"].clone(), a["frames"][0]["vector_strokes"].clone()), (json!(["Layer 1"]), json!({ "Layer 1": 2 })));
        // Fill stops at the vector box and paints under it, into the pixels.
        assert_eq!(call_ok(&mut h, "fill", json!({ "x": 320, "y": 180, "color": [250, 214, 10] }))["changed"], true);
        let c = cel(&h);
        assert_eq!(c.raster.pixel(320, 180), [250, 214, 10, 255], "filled inside");
        assert_eq!(c.raster.pixel(100, 180)[3], 0, "not outside the box");
        assert_eq!(c.vectors.len(), 2, "the lines stay vectors");
        // The snapshot shows the vector lines over the fill.
        let snap = call_ok(&mut h, "snapshot", json!({ "at": 0 }));
        assert_eq!(snap["width"].as_u64(), Some(640));
        let looks = h.project().sequences[h.project().animation_index().unwrap()].drawing.frames[0].looks(c.layer, 640, 360).unwrap().into_owned();
        assert_eq!(looks.pixel(200, 180)[..3], [20, 20, 20], "the box's left side, drawn on top");
        // The eraser cuts the box's top side in two: 3 strokes now.
        call_ok(&mut h, "draw", json!({ "tool": "eraser", "size": 20, "points": [[320, 90], [320, 110]] }));
        let c = cel(&h);
        assert_eq!(c.vectors.len(), 3);
        assert!(c.vectors.iter().all(|v| v.points.iter().all(|q| (q[0] - 320.0).abs() > 10.0 || q[1] > 110.0)), "nothing left under the eraser");
        // Moving the drawing moves the vector lines with it; clearing removes them; undo brings them back.
        call_ok(&mut h, "move_drawing", json!({ "dx": 10, "dy": 0 }));
        let curve = cel(&h).vectors.into_iter().find(|v| v.smooth).expect("the curve");
        assert_eq!(curve.points[0][..2], [50.0, 320.0]);
        call_ok(&mut h, "clear_drawing", json!({}));
        assert!(h.project().sequences[h.project().animation_index().unwrap()].drawing.frames[0].cels.is_empty());
        call_ok(&mut h, "undo", json!({}));
        assert_eq!(cel(&h).vectors.len(), 3);
    }

    #[test]
    fn an_agent_can_make_a_flipbook() {
        let mut h = Session::default();
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["started"], false);
        // A new animation starts with one frame and one layer.
        assert_eq!(call_ok(&mut h, "add_frame", json!({})), json!({ "frame": 2, "frames": 2 }));
        assert_eq!(call_ok(&mut h, "add_frame", json!({ "hold": 2 }))["frame"], 3);
        assert_eq!(call_ok(&mut h, "add_frame", json!({ "after": 0 }))["frame"], 1, "after 0 = new first frame");
        call_ok(&mut h, "set_frame", json!({ "frame": 1, "hold": 3, "go": true }));
        let a = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(a["frames"].as_array().unwrap().iter().map(|f| f["hold"].as_u64().unwrap()).collect::<Vec<_>>(), [3, 1, 1, 2]);
        assert_eq!(a["current_frame"], 1);
        assert_eq!(a["length"]["frame"], 7);
        assert!(call(&mut h, "set_frame", &json!({ "frame": 9 })).is_err());
        call_ok(&mut h, "delete_frame", json!({ "frame": 2 }));
        // Layers: a new one goes on top of the active layer and becomes active.
        let ink = call_ok(&mut h, "add_layer", json!({ "name": "Ink" }));
        assert_eq!(ink["layers"], 2);
        let layers = call_ok(&mut h, "update_layer", json!({ "layer": "Layer 1", "opacity": 50, "visible": false, "move": "up", "active": true }))["layers"].clone();
        assert_eq!((layers[0]["name"].clone(), layers[0]["opacity"].clone(), layers[0]["visible"].clone(), layers[0]["active"].clone()), (json!("Layer 1"), json!(50.0), json!(false), json!(true)));
        call_ok(&mut h, "remove_layer", json!({ "layer": "Ink" }));
        assert!(call(&mut h, "remove_layer", &json!({ "layer": "Layer 1" })).is_err(), "one layer stays");
        // Onion skin, tool and color.
        assert_eq!(call_ok(&mut h, "set_onion", json!({ "before": 3, "opacity": 25 }))["before"], 3);
        let mut tool = call_ok(&mut h, "set_draw_tool", json!({ "tool": "Smudge", "color": [226, 85, 59] }));
        assert!(tool.as_object_mut().unwrap().remove("options").is_some(), "the tools' options come along");
        assert_eq!(tool, json!({ "tool": "smudge", "brush": "pencil", "color": [226, 85, 59, 255], "size": 12.0, "opacity": 100.0, "stabilizer": { "on": false, "amount": 50.0 }, "weighted": { "on": false, "amount": 50.0 }, "smoothing": "stabilizer", "pressure": "own_on", "pressure_settings": { "sensitivity": 50, "size": 40, "opacity": 50 }, "edge": 40 }));
        // Picking a brush picks the brush tool.
        assert_eq!(call_ok(&mut h, "set_draw_tool", json!({ "brush": "Watercolor" }))["tool"], "brush");
        let a = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(a["brush"], "watercolor");
        let ink = a["brushes"].as_array().unwrap().iter().find(|b| b["name"] == "ink").cloned();
        assert_eq!(ink, Some(json!({ "name": "ink", "looks": "smooth solid line that swells with pressure and tapers to points" })));
        assert_eq!(a["brushes"].as_array().unwrap().len(), BrushKind::ALL.len());
        assert!(call(&mut h, "set_draw_tool", &json!({ "brush": "crayon" })).is_err());
        assert!(call(&mut h, "set_draw_tool", &json!({ "tool": "spray" })).is_err());
        // Pen smoothing: a number turns it on at that strength, false turns it off.
        // Pen smoothing goes one at a time: turning one on turns the other off.
        let r = call_ok(&mut h, "set_draw_tool", json!({ "stabilizer": { "on": true, "amount": 20 } }));
        assert_eq!((r["stabilizer"].clone(), r["smoothing"].clone()), (json!({ "on": true, "amount": 20.0 }), json!("stabilizer")));
        let r = call_ok(&mut h, "set_draw_tool", json!({ "weighted": 70 }));
        assert_eq!((r["weighted"].clone(), r["stabilizer"].clone(), r["smoothing"].clone()), (json!({ "on": true, "amount": 70.0 }), json!({ "on": false, "amount": 20.0 }), json!("weighted")));
        assert!(call(&mut h, "set_draw_tool", &json!({ "weighted": 40, "stabilizer": true })).is_err(), "not both");
        assert_eq!(call_ok(&mut h, "set_draw_tool", json!({ "stabilizer": 30, "weighted": false }))["stabilizer"], json!({ "on": true, "amount": 30.0 }));
        let r = call_ok(&mut h, "set_draw_tool", json!({ "stabilizer": false }));
        assert_eq!((r["stabilizer"]["on"].clone(), r["weighted"]["on"].clone(), r["smoothing"].clone()), (json!(false), json!(false), json!("stabilizer")), "both off; the last pick stays");
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["smoothing"], "stabilizer");
        assert!(call(&mut h, "set_draw_tool", &json!({ "weighted": 0 })).is_err());
        assert!(call(&mut h, "set_draw_tool", &json!({ "stabilizer": "lots" })).is_err());
        // Each change is one undo step.
        assert!(call_ok(&mut h, "undo", json!({}))["undone"].as_bool().unwrap());
        let a = h.project.animation_index().unwrap();
        assert_eq!(h.project.sequences[a].drawing.onion.before, 1);
        // The animation is its own sequence: the video edit is untouched.
        assert_eq!(a, 1);
        assert!(h.project.sequences[0].drawing.frames.is_empty());
        call_ok(&mut h, "set_animation", json!({ "fps": 12 }));
        // Custom rates within 1-120 fps, as in the app.
        assert_eq!(call_ok(&mut h, "set_animation", json!({ "fps": 120 }))["fps"], 120.0);
        assert!(call(&mut h, "set_animation", &json!({ "fps": 121 })).unwrap_err().contains("1-120"));
        assert!(call(&mut h, "set_animation", &json!({ "fps": 0.5 })).is_err());
        call_ok(&mut h, "set_animation", json!({ "fps": 12 }));
        assert_eq!(h.project.sequences[a].rate, FrameRate { num: 12, den: 1 });
        assert_eq!(h.project.sequences[0].rate, FrameRate::FPS_30);
        // Clip tools go back to the video edit, with its own undo history.
        call_ok(&mut h, "add_solid", json!({ "color": [0, 0, 0], "duration": "10s" }));
        assert_eq!(h.seq_index(), 0);
        assert!(h.project.sequences[a].tracks.iter().all(|t| t.clips.is_empty()));
        call_ok(&mut h, "undo", json!({}));
        assert!(call(&mut h, "undo", &json!({})).unwrap()["undone"] == false, "nothing else to undo in the edit");
        // Sound goes on the animation's own sound bar.
        h.project.media.push(MediaItem::new("beat.wav", "beat.wav", MediaKind::Audio, ""));
        h.project.media.last_mut().unwrap().duration_secs = Some(2.0);
        let snd = call_ok(&mut h, "add_sound", json!({ "media": "beat.wav" }));
        assert_eq!(snd["duration"]["frame"], 24);
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["sound"].as_array().unwrap().len(), 1);
        assert!(h.project.sequences[0].tracks.iter().all(|t| t.clips.is_empty()), "not on the video edit");
        call_ok(&mut h, "remove_sound", json!({ "clip": "beat.wav" }));
        // Undo in the animation still has the animation's own steps.
        assert!(call_ok(&mut h, "undo", json!({}))["undone"].as_bool().unwrap());
        assert_eq!(h.seq_index(), a, "undo works on the open sequence");
    }

    #[test]
    fn an_agent_can_build_and_animate_a_scene() {
        let mut h = Session::default();
        let v = call_ok(&mut h, "get_project", json!({}));
        assert_eq!(v["mode"], "headless");
        let shape = call_ok(&mut h, "add_shape", json!({ "kind": "star", "width": 200, "fill": [255, 0, 0], "start": "1s", "duration": "2s", "x": 100 }));
        assert_eq!(shape["start"]["frame"], 30);
        assert_eq!(shape["duration"]["frame"], 60);
        let id = shape["id"].as_str().unwrap().to_string();
        // Animate the scale with a curve between the keys.
        call_ok(&mut h, "set_property", json!({ "clip": id, "property": "transform.scale", "value": 50, "at": 30, "keyframe": true }));
        call_ok(&mut h, "set_property", json!({ "clip": "Star", "property": "transform.scale", "value": 150, "at": "00:00:02:00" }));
        call_ok(&mut h, "set_curve", json!({ "clip": id, "property": "transform.scale", "at": 40, "curve": { "points": [[0.5, 0.9]] } }));
        let c = call_ok(&mut h, "get_clip", json!({ "clip": id }));
        let keys = &c["properties"]["transform.scale"]["keyframes"];
        assert_eq!(keys.as_array().unwrap().len(), 2);
        let clip = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).next().unwrap().clone();
        assert!((clip.transform.scale.at(15.0) - 140.0).abs() < 0.5, "the curve passes 90% at the middle: {}", clip.transform.scale.at(15.0));
        // Patch anything; masks; titles go on top.
        call_ok(&mut h, "update_clip", json!({ "clip": id, "patch": { "name": "Hero", "blend": "Screen" } }));
        call_ok(&mut h, "add_mask", json!({ "clip": "Hero", "points": [[-50, -50], [50, -50], [0, 60]], "feather": 4 }));
        let title = call_ok(&mut h, "add_title", json!({ "text": "Hi", "start": 30, "duration": 30, "italic": true, "outline": 6, "outline_color": [0, 0, 0], "background": [255, 214, 10], "align": "left" }));
        let style = &call_ok(&mut h, "get_clip", json!({ "clip": title["id"] }))["source"]["Title"]["style"];
        assert_eq!((style["bold"].clone(), style["italic"].clone(), style["outline"].clone(), style["background"].clone(), style["align"].clone()), (json!(true), json!(true), json!(6.0), json!(true), json!("Left")));
        assert_eq!(title["track"], "V2", "the top track that is free there (V1 has the star)");
        let v = call_ok(&mut h, "get_project", json!({}));
        assert_eq!(v["tracks"][0]["name"], "V1");
        // A mask's path morphs between keyframes, with its own curve.
        call_ok(&mut h, "set_mask_path", json!({ "clip": "Hero", "mask": "Mask 1", "points": [[-60, -60], [60, -60], [0, 70]], "at": 30, "keyframe": true }));
        call_ok(&mut h, "set_mask_path", json!({ "clip": "Hero", "mask": "Mask 1", "points": [[-90, -90], [90, -90], [0, 100]], "at": 60 }));
        call_ok(&mut h, "set_curve", json!({ "clip": "Hero", "mask": "Mask 1", "at": 40, "curve": [0.3, 1.6, 0.6, 1.0] }));
        let hero = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.name == "Hero").unwrap().clone();
        assert!(matches!(hero.masks[0].path.keys[0].ease, Ease::Bezier(_)));
        // Keyframes go to another time: one value's, a mask's, or all at that time.
        let times = |h: &Session| {
            let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.name == "Hero").unwrap();
            (c.transform.scale.keys.iter().map(|k| k.at).collect::<Vec<_>>(), c.masks[0].path.keys.iter().map(|k| k.at).collect::<Vec<_>>())
        };
        assert_eq!(times(&h), (vec![0, 30], vec![0, 30]));
        call_ok(&mut h, "move_keyframe", json!({ "clip": "Hero", "mask": "Mask 1", "at": "2s", "to": 80 }));
        call_ok(&mut h, "move_keyframe", json!({ "clip": "Hero", "property": "transform.scale", "at": "2s", "to": "1.5s" }));
        assert_eq!(times(&h), (vec![0, 15], vec![0, 50]));
        call_ok(&mut h, "move_keyframe", json!({ "clip": "Hero", "at": 45, "to": "2s" }));
        assert_eq!(times(&h), (vec![0, 30], vec![0, 50]));
        assert!(call(&mut h, "move_keyframe", &json!({ "clip": "Hero", "at": 41, "to": 50 })).unwrap_err().contains("no keyframe"));
        assert!(call(&mut h, "move_keyframe", &json!({ "clip": "Hero", "at": 60, "to": 90 })).unwrap_err().contains("outside"));
        // Shape Morph: a square that bounces into a circle.
        let sq = call_ok(&mut h, "add_shape", json!({ "kind": "rectangle", "width": 300, "height": 300, "start": 0, "duration": 60, "track": "V3" }));
        let sq = sq["id"].as_str().unwrap().to_string();
        call_ok(&mut h, "update_clip", json!({ "clip": sq, "patch": { "source": { "Shape": { "style": { "width": 360 } } } } }));
        let v = call_ok(&mut h, "get_clip", json!({ "clip": sq })).to_string();
        assert!(v.contains("\"width\":360") && v.contains("\"height\":300"), "{v}");
        call_ok(&mut h, "undo", json!({}));
        let fx = call_ok(&mut h, "add_effect", json!({ "clip": sq, "effect": "shape_morph", "params": [0, 0] }));
        assert_eq!(fx["drawn"], true);
        call_ok(&mut h, "set_property", json!({ "clip": sq, "property": "effects.0.params.1", "value": 0, "at": 0, "keyframe": true, "curve": "bounce" }));
        call_ok(&mut h, "set_property", json!({ "clip": sq, "property": "effects.0.params.1", "value": 100, "at": 30 }));
        let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == sq).unwrap().clone();
        let amount = &c.effects[0].params[1];
        assert!(amount.at(13.0) > 100.0, "bounce overshoots: {}", amount.at(13.0));
        assert_eq!(amount.at(30.0), 100.0);
        // Raw edits and undo.
        call_ok(&mut h, "split", json!({ "at": 45 }));
        call_ok(&mut h, "undo", json!({}));
        assert!(call(&mut h, "move_clip", &json!({ "clip": "Nope" })).is_err());
        assert!(call(&mut h, "snapshot", &json!({})).unwrap_err().contains("launch_app"));
        // Animated titles and a drawn drop shadow.
        let tt = call_ok(&mut h, "add_title", json!({ "text": "Hello", "anim_in": "typewriter", "anim_out": "slide_up", "anim_seconds": 1, "start": 0 }));
        let tid = tt["id"].as_str().unwrap().to_string();
        let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == tid).unwrap().clone();
        let ClipSource::Title { style, .. } = &c.source else { panic!("title") };
        assert_eq!((style.anim_in, style.anim_out, style.anim_frames), (halos_core::TitleAnim::Typewriter, halos_core::TitleAnim::SlideUp, 30));
        assert_eq!(style.anim_state(15.0, c.duration as f32).reveal, 0.5);
        assert!(call(&mut h, "add_title", &json!({ "text": "x", "anim_in": "wobble" })).unwrap_err().contains("anim_in"));
        call_ok(&mut h, "add_effect", json!({ "clip": tid, "effect": "drop_shadow", "params": [20, 135, 30, 70] }));
        let fx = call_ok(&mut h, "describe", json!({ "topic": "effects" }));
        assert!(fx.as_array().unwrap().iter().any(|e| e["id"] == "drop_shadow" && e["drawn"] == true));
        // Titles have no shadow unless asked for.
        let plain = call_ok(&mut h, "add_title", json!({ "text": "Plain", "background": [124, 58, 237], "start": 0 }));
        let shadowed = call_ok(&mut h, "add_title", json!({ "text": "Lit", "shadow": true, "start": 0 }));
        let shadow_of = |h: &Session, v: &Value| {
            let id = v["id"].as_str().unwrap();
            let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == id).unwrap();
            let ClipSource::Title { style, .. } = &c.source else { panic!("title") };
            style.shadow
        };
        assert!(!shadow_of(&h, &plain));
        assert!(!shadow_of(&h, &shadowed), "the style flag is not used");
        let fx_of = |h: &Session, v: &Value| {
            let id = v["id"].as_str().unwrap();
            h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == id).unwrap().effects.iter().map(|e| (e.kind.clone(), e.params.len())).collect::<Vec<_>>()
        };
        assert!(fx_of(&h, &plain).is_empty());
        assert_eq!(fx_of(&h, &shadowed), [("drop_shadow".to_string(), 7)]);
        // Switching a style shadow on with update_clip gives the effect too.
        call_ok(&mut h, "update_clip", json!({ "clip": plain["id"], "patch": { "source": { "Title": { "style": { "shadow": true } } } } }));
        assert_eq!(fx_of(&h, &plain).len(), 1);
        assert!(!shadow_of(&h, &plain));
        // Drop Shadow's color is three params, described as a color.
        let ds = call_ok(&mut h, "describe", json!({ "topic": "effects" }));
        let ds = ds.as_array().unwrap().iter().find(|e| e["id"] == "drop_shadow").unwrap().clone();
        assert_eq!(ds["params"][4]["color_channel"], "red");
        assert!(INSTRUCTIONS.contains("No shadow on titles"));
        // Unsaved work is never thrown away by opening or starting a project.
        assert!(h.dirty());
        let e = call(&mut h, "new_project", &json!({ "name": "Other" })).unwrap_err();
        assert!(e.contains("unsaved changes"), "{e}");
        assert!(call(&mut h, "open_project", &json!({ "path": "C:/nowhere.hls" })).unwrap_err().contains("unsaved changes"));
        // A gradient box behind the text, its corners set.
        let gb = call_ok(&mut h, "add_title", json!({ "text": "Chip", "background": [124, 58, 237], "background_fill": "linear", "background_color2": [34, 211, 238], "background_angle": 90, "background_radius": 12, "start": 0 }));
        let id = gb["id"].as_str().unwrap();
        let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == id).unwrap();
        let ClipSource::Title { style, .. } = &c.source else { panic!("title") };
        assert!(style.background);
        assert_eq!((style.background_fill, style.background_color2, style.background_angle, style.background_radius), (FillKind::Linear, [34, 211, 238, 255], 90.0, Some(12.0)));
        assert!(call(&mut h, "add_title", &json!({ "text": "x", "background_fill": "plaid" })).unwrap_err().contains("background_fill"));
        let nb = call_ok(&mut h, "add_title", json!({ "text": "Bare", "background_fill": "none", "start": 0 }));
        let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == nb["id"].as_str().unwrap()).unwrap();
        assert!(matches!(&c.source, ClipSource::Title { style, .. } if !style.background), "none means no box");
        // Fonts: what's installed, set by name (any case), unknown ones refused.
        let fonts = call_ok(&mut h, "list_fonts", json!({}));
        if let Some(first) = fonts.as_array().unwrap().first() {
            let name = first["font"].as_str().unwrap();
            let ft = call_ok(&mut h, "add_title", json!({ "text": "Font", "font": name.to_lowercase(), "start": 0 }));
            let id = ft["id"].as_str().unwrap();
            let c = h.project.sequences[0].tracks.iter().flat_map(|t| &t.clips).find(|c| c.id.0.to_string() == id).unwrap();
            let ClipSource::Title { style, .. } = &c.source else { panic!("title") };
            assert_eq!(style.font, name);
        }
        assert!(call(&mut h, "add_title", &json!({ "text": "x", "font": "Nope Sans" })).is_err());
        // Exporting renders in the app; headless says how to get there.
        assert!(call(&mut h, "export_video", &json!({ "path": "C:/x.mp4" })).unwrap_err().contains("launch_app"));
        let ex = list().into_iter().find(|t| t.name == "export_video").expect("export_video is listed");
        assert_eq!(ex.schema["required"], json!(["path"]));
        // Every tool has a schema.
        for t in list() {
            assert_eq!(t.schema["type"], "object", "{}", t.name);
        }
    }

    #[test]
    fn audio_levels_measure_the_mix() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = halos_scratch::dir().join(format!("halos-agent-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        halos_audio::tone_wav(&wav, 2.0, 0.5);
        let mut h = Session::default();
        call_ok(&mut h, "import_media", json!({ "paths": [wav.to_string_lossy()] }));
        call_ok(&mut h, "add_media_clip", json!({ "media": "tone.wav", "start": "1s" }));
        let v = call_ok(&mut h, "audio_levels", json!({ "from": 0, "to": "3s", "step": 1 }));
        assert_eq!(v["clips_heard"], 1);
        let peaks: Vec<f64> = v["levels"].as_array().unwrap().iter().map(|l| l["peak_db"].as_f64().unwrap()).collect();
        assert_eq!(peaks.len(), 3);
        assert_eq!(peaks[0], -120.0, "nothing before the clip: {v}");
        assert!((peaks[1] + 6.0).abs() < 0.5 && (peaks[2] + 6.0).abs() < 0.5, "a 0.5 tone is -6 dBFS: {v}");
        // Muting the track silences it.
        let track = h.project.sequences[0].tracks.iter().find(|t| t.kind == TrackKind::Audio && !t.clips.is_empty()).unwrap().name.clone();
        call_ok(&mut h, "update_track", json!({ "track": track, "enabled": false }));
        assert_eq!(call_ok(&mut h, "audio_levels", json!({}))["silent"], true);
        assert!(call(&mut h, "audio_levels", &json!({ "step": 0 })).unwrap_err().contains("step"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_options_are_read_and_sound_exports_headless() {
        let mut h = Session::default();
        call_ok(&mut h, "add_solid", json!({ "color": [10, 20, 30], "start": 0, "duration": "4s" }));
        let ask = |h: &Session, v: Value| export_ask(h, &v);
        // The format comes from the extension, or is named.
        let a = ask(&h, json!({ "path": "C:/out/loop.gif", "height": 480, "fps": 15, "from": "1s", "to": "3s" })).unwrap();
        assert_eq!((a.settings.format, a.settings.height, a.settings.fps, a.range), (halos_export::Format::Gif, Some(480), Some(15.0), Some((30, 90))));
        let a = ask(&h, json!({ "path": "C:/out/ad.mp4", "format": "mp4_hevc", "quality": "small", "audio": false })).unwrap();
        assert_eq!((a.settings.format, a.settings.quality, a.settings.audio, a.range), (halos_export::Format::Mp4Hevc, halos_export::Quality::Small, false, None));
        // A picture is one frame: `at`, else the playhead.
        assert_eq!(ask(&h, json!({ "path": "C:/out/t.png", "at": "2s" })).unwrap().range, Some((60, 61)));
        assert_eq!(ask(&h, json!({ "path": "C:/out/t.jpg" })).unwrap().settings.format, halos_export::Format::Jpg);
        // Mistakes are explained.
        assert!(ask(&h, json!({ "path": "C:/out/a.mp4", "format": "gif" })).unwrap_err().contains(".gif"));
        assert!(ask(&h, json!({ "path": "C:/out/a.xyz" })).unwrap_err().contains("format"));
        assert!(ask(&h, json!({ "path": "out.mp4" })).unwrap_err().contains("absolute"));
        assert!(ask(&h, json!({ "path": "C:/o/a.mp4", "fps": 0 })).is_err());
        // Pictures need the app; sound doesn't.
        assert!(call(&mut h, "export_video", &json!({ "path": "C:/out/ad.mp4" })).unwrap_err().contains("launch_app"));
        assert!(export_ask(&h, &json!({ "path": "C:/out/a.png", "transparent": true })).unwrap_err().contains("animations"));
        // On an animation sequence, transparent works with alpha formats and rejects MP4.
        call_ok(&mut h, "set_animation", json!({ "size": [200, 100] }));
        assert!(export_ask(&h, &json!({ "path": "C:/out/a.png", "transparent": true })).unwrap().settings.transparent);
        assert!(export_ask(&h, &json!({ "path": "C:/out/a.mp4", "transparent": true })).is_err());
        h.use_sequence(0);
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = halos_scratch::dir().join(format!("halos-agent-export-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        halos_audio::tone_wav(&wav, 2.0, 0.5);
        call_ok(&mut h, "import_media", json!({ "paths": [wav.to_string_lossy()] }));
        call_ok(&mut h, "add_media_clip", json!({ "media": "tone.wav", "start": "1s" }));
        let mp3 = dir.join("mix.mp3");
        let v = call_ok(&mut h, "export_video", json!({ "path": mp3.to_string_lossy(), "audio_kbps": 128 }));
        assert_eq!(v["format"], "mp3");
        assert!((v["seconds"].as_f64().unwrap() - 4.0).abs() < 0.01, "{v}");
        assert!(std::fs::metadata(&mp3).unwrap().len() > 10_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn headless_projects_save_and_open() {
        let dir = halos_scratch::dir().join(format!("halos-agent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = dir.join("pic.png");
        image::RgbaImage::from_pixel(8, 6, image::Rgba([1, 2, 3, 255])).save(&png).unwrap();
        let mut h = Session::default();
        let r = call_ok(&mut h, "import_media", json!({ "paths": [png.to_string_lossy()], "folder": "Stills/Logos" }));
        assert_eq!(r["media"][0]["folder"], "Stills/Logos");
        call_ok(&mut h, "add_media_clip", json!({ "media": "pic.png" }));
        let file = dir.join("Agent.hls");
        call_ok(&mut h, "save_project", json!({ "path": file.to_string_lossy() }));
        let mut back = Session::default();
        call_ok(&mut back, "open_project", json!({ "path": file.to_string_lossy() }));
        let v = call_ok(&mut back, "get_project", json!({}));
        assert_eq!(v["tracks"][0]["clips"][0]["name"], "pic.png");
        assert!(v["folders"].as_array().unwrap().contains(&json!("Stills")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_media_and_folders_takes_their_clips_after_a_yes() {
        let mut h = Session::default();
        for (name, folder) in [("a.png", "Old/Stills"), ("b.png", "Old"), ("c.png", "")] {
            let mut m = MediaItem::new(name, name, MediaKind::Image, folder);
            (m.width, m.height) = (8, 8);
            h.project.media.push(m);
        }
        h.project.repair_folders();
        for name in ["a.png", "c.png"] {
            call_ok(&mut h, "add_media_clip", json!({ "media": name, "start": 0, "duration": 30 }));
        }
        let a = h.project.media[0].id;
        h.project.sound.tracks.push(halos_core::sound::SoundTrack { sounds: vec![halos_core::sound::Sound::new("s", a, 0.0, 1.0)], ..Default::default() });
        // Also from another sequence, which doesn't stay open.
        let anim = h.project.ensure_animation();
        h.project.sequences[anim].drawing.background = halos_core::backdrop::Background::Picture(a);
        let before = h.project.clone();

        // In use, or a folder with media in it: only after a yes.
        let e = call(&mut h, "delete_media", &json!({ "media": ["c.png"] })).unwrap_err();
        assert!(e.contains("1 clip"), "{e}");
        let e = call(&mut h, "delete_folder", &json!({ "path": "Old" })).unwrap_err();
        assert!(e.contains("2 media item(s)") && e.contains("1 sound in Audio Edit"), "{e}");
        assert_eq!(h.project, before);
        assert!(call(&mut h, "delete_folder", &json!({ "path": "Nope", "confirm": true })).is_err());

        let v = call_ok(&mut h, "delete_folder", json!({ "path": "Old", "confirm": true }));
        assert_eq!(v["deleted_media"], 2);
        let p = call_ok(&mut h, "get_project", json!({}));
        assert_eq!((p["folders"].as_array().unwrap().len(), p["media"].as_array().unwrap().len()), (0, 1));
        assert_eq!(h.seq_index(), 0);
        assert!(h.project.sound.tracks[0].sounds.is_empty() && h.project.sequences[anim].drawing.background.is_default());

        // Undo brings the clip and its media back; sound_undo the sound.
        call_ok(&mut h, "undo", json!({}));
        assert_eq!(h.project.media(a).unwrap().bin, "Old/Stills");
        assert_eq!(h.project.sequences[0].tracks, before.sequences[0].tracks);
        call_ok(&mut h, "sound_undo", json!({}));
        assert_eq!(h.project.sound.tracks[0].sounds.len(), 1);

        // What nothing uses, and an empty folder, just go.
        call_ok(&mut h, "create_folder", json!({ "path": "Empty" }));
        call_ok(&mut h, "delete_folder", json!({ "path": "Empty" }));
        h.project.media.push(MediaItem::new("d.png", "d.png", MediaKind::Image, ""));
        call_ok(&mut h, "delete_media", json!({ "media": ["d.png"] }));
        assert!(!h.project.media.iter().any(|m| m.name == "d.png"));
    }

    #[test]
    fn replace_media_swaps_the_file_and_keeps_the_edit() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = halos_scratch::dir().join(format!("halos-agent-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, w, h| {
            let p = dir.join(name);
            image::RgbaImage::from_pixel(w, h, image::Rgba([9, 9, 9, 255])).save(&p).unwrap();
            p
        };
        let (big, small, square) = (save("logo.png", 80, 60), save("logo_small.png", 40, 30), save("square.png", 50, 50));
        let mut h = Session::default();
        call_ok(&mut h, "import_media", json!({ "paths": [big.to_string_lossy()] }));
        let clip = call_ok(&mut h, "add_media_clip", json!({ "media": "logo.png", "start": 10, "duration": 40 }))["id"].as_str().unwrap().to_string();
        call_ok(&mut h, "set_property", json!({ "clip": clip, "property": "transform.scale", "value": 50 }));
        let before = call_ok(&mut h, "get_clip", json!({ "clip": clip }));

        // The smaller copy, same shape: the item keeps its size and the clip is untouched.
        let v = call_ok(&mut h, "replace_media", json!({ "media": "logo.png", "path": small.to_string_lossy() }));
        assert_eq!(v["was"], big.to_string_lossy().as_ref());
        let m = &h.project.media[0];
        assert_eq!((m.path.as_str(), m.width, m.height), (small.to_string_lossy().as_ref(), 80, 60));
        assert_eq!(call_ok(&mut h, "get_clip", json!({ "clip": clip })), before);

        // Another shape takes the new size; the wrong kind or a missing file is refused.
        call_ok(&mut h, "replace_media", json!({ "media": "logo.png", "path": square.to_string_lossy() }));
        assert_eq!((h.project.media[0].width, h.project.media[0].height), (50, 50));
        let wav = dir.join("tone.wav");
        halos_audio::tone_wav(&wav, 0.5, 0.5);
        assert!(call(&mut h, "replace_media", &json!({ "media": "logo.png", "path": wav.to_string_lossy() })).unwrap_err().contains("a sound"));
        assert!(call(&mut h, "replace_media", &json!({ "media": "logo.png", "path": dir.join("gone.png").to_string_lossy() })).unwrap_err().contains("no such file"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The textured brushes (pencils, dry brush, bristle, grunge) paint like the others,
    /// and the dry brush runs out of paint along a long stroke.
    #[test]
    fn an_agent_can_paint_with_the_textured_brushes() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "width": 640, "height": 480, "fps": 12 }));
        // Average ink in a 100 px long band of the stroke, from `x`.
        let ink = |h: &Session, x: i32, y: i32| -> f32 {
            let r = h.project().sequences[h.project().animation_index().unwrap()].drawing.frames[0].cels[0].raster.clone();
            let px: Vec<f32> = (x..x + 100).flat_map(|x| (y - 10..=y + 10).map(move |y| (x, y))).map(|(x, y)| r.pixel(x, y)[3] as f32 / 255.0).collect();
            px.iter().sum::<f32>() / px.len() as f32
        };
        for (k, brush) in ["soft_pencil", "colored_pencil", "dry_brush", "bristle", "grunge"].into_iter().enumerate() {
            let y = 40 + k as i64 * 90;
            call_ok(&mut h, "draw", json!({ "brush": brush, "size": 30, "color": [16, 16, 16], "points": [[20, y], [620, y]] }));
            let (start, end) = (ink(&h, 40, y as i32), ink(&h, 500, y as i32));
            assert!(start > 0.2, "{brush} paints: {start}");
            if brush == "dry_brush" {
                assert!(end < start * 0.85, "the dry brush runs dry: {start} -> {end}");
            }
        }
        assert_eq!(call_ok(&mut h, "set_draw_tool", json!({ "brush": "Colored Pencil" }))["brush"], "colored_pencil");
    }

    /// The hard pen draws a crisp edge, the soft pen a feathered one.
    #[test]
    fn hard_and_soft_pens_draw_crisp_and_soft_edges() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "width": 400, "height": 200 }));
        call_ok(&mut h, "draw", json!({ "brush": "hard_pen", "size": 20, "color": [0, 0, 0], "points": [[20, 50], [380, 50]] }));
        assert_eq!(call_ok(&mut h, "set_draw_tool", json!({ "brush": "Soft Pen" }))["brush"], "soft_pen");
        call_ok(&mut h, "draw", json!({ "size": 20, "color": [0, 0, 0], "points": [[20, 150], [380, 150]] }));
        let d = &seq(&h).drawing;
        let r = &d.frames[0].cels[0].raster;
        // Pixels between half and nearly full ink across the edge: the softer the edge, the more.
        let blur = |y: i32| (y - 14..=y + 14).filter(|&y| (20..235).contains(&r.pixel(200, y)[3])).count();
        assert_eq!(r.pixel(200, 50)[3], 255);
        assert!(r.pixel(200, 150)[3] > 200, "the soft pen is solid in the middle");
        assert!(blur(50) <= 2, "hard edge: {}", blur(50));
        assert!(blur(150) >= 6, "soft edge: {}", blur(150));
    }

    /// An agent makes a brush of the user's own with a tip picture, draws with it by its
    /// name, stars it and deletes it. The library is in memory (not the user's file).
    /// Pen pressure is switched per brush, kept for it, and followed by draw.
    #[test]
    fn an_agent_can_switch_pen_pressure_per_brush() {
        let mut h = Session::default();
        call(&mut h, "new_project", &json!({ "kind": "drawing", "width": 400, "height": 300 })).unwrap();
        // How many pixels tall a light stroke is.
        let light = |h: &mut Session, extra: Value| {
            let mut a = json!({ "points": [[50, 100, 0.1], [350, 100, 0.1]] });
            a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            call(h, "draw", &a).unwrap();
            let s = &h.project().sequences[h.project().animation_index().unwrap()];
            let r = s.drawing.frames[0].cel(s.drawing.layers[0].id).unwrap();
            let n = (0..300).filter(|&y| r.pixel(200, y)[3] > 60).count();
            call(h, "undo", &json!({ "animation": true })).unwrap();
            n
        };
        let set = |h: &mut Session, a: Value| call(h, "set_draw_tool", &a).unwrap()["pressure"].clone();
        assert_eq!(set(&mut h, json!({ "brush": "hard_pen", "size": 40, "opacity": 100 })), "own_off");
        let made = light(&mut h, json!({}));
        assert!(made > 30, "a hard pen hardly reacts: {made}");
        assert_eq!(set(&mut h, json!({ "pressure": true })), "on");
        assert!(light(&mut h, json!({})) < 16);
        assert!(light(&mut h, json!({ "pressure": false })) >= made, "one stroke can say otherwise");
        // Another brush has its own setting, and the first keeps its.
        assert_eq!(set(&mut h, json!({ "brush": "ink", "pressure": false })), "off");
        assert!(light(&mut h, json!({})) > 36);
        assert!(light(&mut h, json!({ "pressure": "own" })) < 12);
        assert_eq!(set(&mut h, json!({ "brush": "hard_pen" })), "on");
        // The eraser has its own too, and a brush is told by name in the library.
        assert_eq!(set(&mut h, json!({ "tool": "eraser", "pressure": false })), "off");
        let b = call(&mut h, "get_brushes", &json!({})).unwrap();
        let of = |list: &str, name: &str| b[list].as_array().unwrap().iter().find(|x| x["name"] == name).unwrap()["pressure"].clone();
        assert_eq!([of("built_in", "ink"), of("built_in", "hard_pen"), of("built_in", "marker"), of("ready_made", "Halftone")], ["off", "on", "own_off", "own_off"]);
        assert_eq!(set(&mut h, json!({ "brush": "ink", "pressure": "own" })), "own_on");
        assert!(call(&mut h, "set_draw_tool", &json!({ "pressure": "loud" })).unwrap_err().contains("true, false"));
        // How it answers: what's left out stays, and it's kept for the brush.
        let r = call(&mut h, "set_draw_tool", &json!({ "brush": "hard_pen", "pressure": { "size": 50 } })).unwrap();
        assert_eq!((&r["pressure"], &r["pressure_settings"]), (&json!("on"), &json!({ "sensitivity": 50, "size": 50, "opacity": 0 })));
        let half = light(&mut h, json!({}));
        assert!((20..=24).contains(&half), "about half as thick with a light touch: {half}");
        let r = call(&mut h, "set_draw_tool", &json!({ "pressure": { "sensitivity": 95 } })).unwrap();
        assert_eq!(r["pressure_settings"], json!({ "sensitivity": 95, "size": 50, "opacity": 0 }));
        assert!(light(&mut h, json!({})) > half + 6, "a lighter touch is enough");
        assert!(light(&mut h, json!({ "pressure": { "sensitivity": 50, "size": 90 } })) < 10, "one stroke can say otherwise");
        assert_eq!(light(&mut h, json!({ "pressure": { "size": 0, "opacity": 100, "sensitivity": 50 } })), 0, "too pale to count");
        // Switched off and on again, the settings are still there; "own" forgets them.
        assert_eq!(set(&mut h, json!({ "pressure": false })), "off");
        assert_eq!(call(&mut h, "set_draw_tool", &json!({ "pressure": true })).unwrap()["pressure_settings"]["sensitivity"], 95);
        assert_eq!(call(&mut h, "get_brushes", &json!({})).unwrap()["set_by_hand"]["pressure"]["hard_pen"]["size"], 50);
        assert_eq!(call(&mut h, "set_draw_tool", &json!({ "pressure": "own" })).unwrap()["pressure_settings"]["size"], 15);
        for bad in [json!({ "pressure": { "size": 101 } }), json!({ "pressure": { "weight": 5 } }), json!({ "edge": 120 }), json!({ "brush": "bristle", "edge": 50 })] {
            assert!(call(&mut h, "set_draw_tool", &bad).is_err(), "{bad}");
        }
        // The edge: soft or sharp, for the brush or for one stroke.
        assert_eq!(call(&mut h, "set_draw_tool", &json!({ "brush": "ink", "edge": 0 })).unwrap()["edge"], 0);
        let soft = light(&mut h, json!({ "pressure": false }));
        assert!(soft + 6 < light(&mut h, json!({ "pressure": false, "edge": 100 })), "{soft}");
        assert_eq!(call(&mut h, "set_draw_tool", &json!({ "edge": "own" })).unwrap()["edge"], 100);
        let px = call(&mut h, "set_draw_tool", &json!({ "pixel_pressure": { "opacity": 30 } })).unwrap();
        assert_eq!(px["options"]["pixel"]["pressure_settings"], json!({ "sensitivity": 50, "size": 100, "opacity": 30 }));
        // The Tray can be put away.
        assert_eq!(call(&mut h, "set_draw_tool", &json!({ "tray": false })).unwrap()["options"]["tray"], json!(false));
        assert!(!h.project().view.draw.tray_open);
        assert_eq!(call(&mut h, "set_draw_tool", &json!({ "colors_card": false })).unwrap()["options"]["colors_card"], json!(false));
        assert!(!h.project().view.draw.colors_open);
    }

    #[test]
    fn an_agent_can_make_use_and_delete_its_own_brush() {
        let mut h = Session::default().with_brushes(halos_core::BrushLibrary::default());
        call_ok(&mut h, "set_animation", json!({ "size": [640, 360] }));
        // A black bar on white as the tip.
        let png = halos_scratch::dir().join(format!("halos-tip-{}.png", std::process::id()));
        let mut img = image::RgbaImage::from_pixel(40, 40, image::Rgba([255, 255, 255, 255]));
        for y in 16..24 {
            for x in 4..36 {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
        img.save(&png).unwrap();
        let saved = call_ok(&mut h, "save_brush", json!({ "name": "Bar", "base": "ink", "tip_image": png.to_string_lossy(), "spacing": 0.5, "favorite": true }));
        assert_eq!(saved["saved"]["tip"]["size"], 32, "cropped to the bar");
        assert_eq!(saved["saved"]["favorite"], true);
        assert_eq!(h.project().view.draw.custom.as_deref(), Some("Bar"), "picked for drawing");
        assert!(call(&mut h, "save_brush", &json!({ "name": "Ink" })).is_err(), "not a built-in name");
        assert!(call(&mut h, "save_brush", &json!({ "name": "X", "base": "vector_pen" })).is_err());

        // Changing it keeps the tip; set_draw_tool picks it by name.
        call_ok(&mut h, "save_brush", json!({ "name": "bar", "scatter": 0.1, "use": false }));
        let list = call_ok(&mut h, "get_brushes", json!({}));
        assert_eq!(list["yours"].as_array().unwrap().len(), 1);
        assert_eq!(list["yours"][0]["scatter"].as_f64().unwrap() as f32, 0.1);
        assert!(list["yours"][0]["tip"].is_object());
        call_ok(&mut h, "set_draw_tool", json!({ "brush": "ink" }));
        assert_eq!(h.project().view.draw.custom, None, "a built-in brush clears it");
        assert_eq!(call_ok(&mut h, "set_draw_tool", json!({ "brush": "BAR", "color": [0, 0, 0] }))["custom_brush"], "Bar");

        // It paints, and differently from a plain ink line.
        let line = json!([[60, 100], [580, 100]]);
        call_ok(&mut h, "draw", json!({ "points": line, "size": 40 }));
        call_ok(&mut h, "draw", json!({ "points": [[60, 260], [580, 260]], "brush": "ink", "size": 40 }));
        assert!(call(&mut h, "draw", &json!({ "points": line, "brush": "nope" })).is_err());
        let s = seq(&h);
        let cel = s.drawing.frames[0].cel(s.drawing.layers[0].id).expect("drawn");
        let alpha = |x: i32, y: i32| cel.pixel(x, y)[3];
        assert!(alpha(320, 100) > 0, "the bar brush paints");
        assert!(alpha(320, 260) > 0, "the ink line paints");
        // The bar is 8 px tall in a 32 px tip: at size 40 it's ~10 px, thinner than ink.
        assert_eq!(alpha(320, 116), 0, "the bar tip is thin");
        assert!(alpha(320, 276) > 0, "ink is round and full");

        // Favorites and deleting.
        let fav = call_ok(&mut h, "set_favorite_brush", json!({ "name": "Charcoal", "only_favorites": true }));
        assert_eq!(fav["favorites"], json!(["Bar", "charcoal"]));
        call_ok(&mut h, "delete_brush", json!({ "name": "bar" }));
        assert_eq!(h.project().view.draw.custom, None, "the deleted brush isn't in use");
        assert_eq!(call_ok(&mut h, "get_brushes", json!({}))["favorites"], json!(["charcoal"]));
        assert!(call(&mut h, "delete_brush", &json!({ "name": "bar" })).is_err());
        let _ = std::fs::remove_file(&png);
    }

    /// Layers reorder, group (nested), ungroup, and alpha lock / clip limit where paint
    /// goes, the way an AI would use them.
    #[test]
    fn an_agent_can_reorder_group_and_clip_layers() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "size": [200, 100] }));
        call_ok(&mut h, "update_layer", json!({ "layer": "Layer 1", "name": "Base" }));
        for n in ["Shade", "Line", "Sky"] {
            call_ok(&mut h, "add_layer", json!({ "name": n }));
        }
        let order = |h: &mut Session| call_ok(h, "get_animation", json!({}))["layers"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(order(&mut h), ["Sky", "Line", "Shade", "Base"]);
        // Reorder: Sky to just above Base, then one step back up.
        call_ok(&mut h, "update_layer", json!({ "layer": "Sky", "above": "Base" }));
        assert_eq!(order(&mut h), ["Line", "Shade", "Sky", "Base"]);
        call_ok(&mut h, "update_layer", json!({ "layer": "Sky", "move": "up" }));
        assert_eq!(order(&mut h), ["Line", "Sky", "Shade", "Base"]);

        // Group Line and Shade (Sky stays out), nest the group with Sky, then ungroup.
        let g = call_ok(&mut h, "group_layers", json!({ "layers": ["Shade", "Line"], "name": "Ink" }));
        assert_eq!(g["name"], "Ink");
        assert_eq!(order(&mut h), ["Line", "Shade", "Sky", "Base"]);
        let outer = call_ok(&mut h, "group_layers", json!({ "layers": ["Ink", "Sky"] }));
        let a = call_ok(&mut h, "get_animation", json!({}));
        let ink = a["groups"].as_array().unwrap().iter().find(|x| x["name"] == "Ink").unwrap().clone();
        assert_eq!((ink["in"].clone(), ink["layers"].clone()), (outer["name"].clone(), json!(["Line", "Shade"])));
        // Hiding a group hides its layers in the picture.
        call_ok(&mut h, "update_layer", json!({ "layer": outer["name"], "visible": false }));
        assert!(call(&mut h, "update_layer", &json!({ "layer": "Ink", "opacity": 50 })).is_err(), "opacity is for layers");
        assert!(call(&mut h, "update_layer", &json!({ "layer": outer["name"], "into": "Ink" })).is_err(), "not into itself");
        call_ok(&mut h, "group_layers", json!({ "layers": [outer["name"]], "ungroup": true }));
        call_ok(&mut h, "update_layer", json!({ "layer": "Line", "into": "" }));
        let a = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(a["groups"].as_array().unwrap().len(), 1, "only Ink is left");
        assert_eq!(order(&mut h), ["Shade", "Sky", "Base", "Line"], "Line went out of the group, to the bottom");

        // Clip Shade to the layer below and paint across the whole canvas.
        call_ok(&mut h, "update_layer", json!({ "layer": "Line", "above": "Base" }));
        call_ok(&mut h, "update_layer", json!({ "layer": "Sky", "into": "" }));
        call_ok(&mut h, "update_layer", json!({ "layer": "Shade", "into": "" }));
        call_ok(&mut h, "update_layer", json!({ "layer": "Shade", "above": "Base" }));
        assert_eq!(order(&mut h), ["Line", "Shade", "Base", "Sky"]);
        call_ok(&mut h, "draw", json!({ "layer": "Base", "points": [[20, 50], [80, 50]], "brush": "ink", "size": 20, "color": [0, 0, 0] }));
        let l = call_ok(&mut h, "update_layer", json!({ "layer": "Shade", "clip": true }));
        let shade = l["layers"].as_array().unwrap().iter().find(|x| x["name"] == "Shade").unwrap().clone();
        assert_eq!(shade["clips_to"], "Base");
        call_ok(&mut h, "draw", json!({ "layer": "Shade", "points": [[5, 50], [195, 50]], "brush": "ink", "size": 30, "color": [255, 0, 0] }));
        call_ok(&mut h, "fill", json!({ "layer": "Shade", "x": 150, "y": 10, "color": [0, 0, 255] }));
        let px = |h: &Session, layer: &str, x: i32, y: i32| {
            let d = &seq(h).drawing;
            let id = d.layers.iter().find(|l| l.name == layer).unwrap().id;
            d.frames[0].cel(id).map_or([0; 4], |r| r.pixel(x, y))
        };
        assert_eq!(px(&h, "Shade", 50, 50), [255, 0, 0, 255], "over Base's line");
        assert_eq!(px(&h, "Shade", 150, 50)[3], 0, "nothing beside it, from the stroke or the fill");
        // A Vector Pen line on a clipped layer stays inside too, as pixels.
        call_ok(&mut h, "draw", json!({ "layer": "Shade", "points": [[5, 45], [195, 45]], "brush": "vector_pen", "size": 6, "color": [0, 255, 0] }));
        assert!(seq(&h).drawing.frames[0].vectors(seq(&h).drawing.layers[1].id).is_empty());
        assert_eq!(px(&h, "Shade", 150, 45)[3], 0);
        assert!(px(&h, "Shade", 50, 45)[1] > 200);

        // Alpha lock on Base: recolors its line, never grows it.
        call_ok(&mut h, "update_layer", json!({ "layer": "Base", "alpha_lock": true }));
        call_ok(&mut h, "draw", json!({ "layer": "Base", "points": [[5, 50], [195, 50]], "brush": "ink", "size": 40, "color": [255, 255, 255] }));
        assert_eq!(px(&h, "Base", 50, 50), [255, 255, 255, 255]);
        assert_eq!(px(&h, "Base", 150, 50)[3], 0);
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["layers"][2]["alpha_lock"], true);
    }

    /// An AI reads the animation's sound frame by frame (what the user sees as the
    /// waveform under the frames), and the waveform's peaks are read from the file.
    #[test]
    fn an_agent_reads_the_animation_sound_per_frame() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        let dir = halos_scratch::dir().join(format!("halos-agent-anim-audio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("beat.wav");
        halos_audio::tone_wav(&wav, 1.0, 0.5);
        // The peaks the waveform is drawn from: 100 a second, a 0.5 tone all the way.
        let peaks = halos_media::decode::waveform(&wav.to_string_lossy(), 100).unwrap();
        assert!((99..=101).contains(&peaks.len()), "{}", peaks.len());
        assert!(peaks.iter().all(|p| (p - 0.5).abs() < 0.02), "{peaks:?}");
        // A mono file reads the same.
        let mono = dir.join("mono.wav");
        let ok = halos_media::ffmpeg::command("ffmpeg").args(["-v", "error", "-y", "-i", &wav.to_string_lossy(), "-af", "pan=mono|c0=c0", &mono.to_string_lossy()]).status().unwrap();
        assert!(ok.success());
        let peaks = halos_media::decode::waveform(&mono.to_string_lossy(), 100).unwrap();
        assert!(peaks.iter().all(|p| (p - 0.5).abs() < 0.02), "mono: {peaks:?}");

        let mut h = Session::default();
        assert!(call(&mut h, "audio_levels", &json!({ "animation": true })).unwrap_err().contains("no animation"));
        call_ok(&mut h, "set_animation", json!({ "fps": 10 }));
        call_ok(&mut h, "import_media", json!({ "paths": [wav.to_string_lossy()] }));
        // Sound from frame 6 (0.5 s), two drawings of 5 frames each.
        call_ok(&mut h, "add_sound", json!({ "media": "beat.wav", "start": 5 }));
        call_ok(&mut h, "set_frame", json!({ "frame": 1, "hold": 5 }));
        call_ok(&mut h, "add_frame", json!({ "hold": 5 }));
        let v = call_ok(&mut h, "audio_levels", json!({ "animation": true, "to": 10 }));
        let levels = v["levels"].as_array().unwrap();
        assert_eq!(levels.len(), 10, "one per animation frame: {v}");
        assert_eq!((levels[0]["frame"].clone(), levels[9]["frame"].clone()), (json!(1), json!(2)));
        assert_eq!(levels[4]["peak_db"], -120.0, "quiet before the sound: {v}");
        assert!((levels[5]["peak_db"].as_f64().unwrap() + 6.0).abs() < 0.5, "the sound starts on drawing 2: {v}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Standard base64 back to bytes (snapshots come as base64 PNGs).
    fn base64_decode(s: &str) -> Vec<u8> {
        let val = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        } as u32;
        let bytes: Vec<u8> = s.bytes().filter(|b| *b != b'=').collect();
        let mut out = Vec::new();
        for chunk in bytes.chunks(4) {
            let n = chunk.iter().enumerate().fold(0u32, |n, (i, c)| n | val(*c) << (18 - 6 * i));
            out.extend(&n.to_be_bytes()[1..chunk.len()]);
        }
        out
    }

    /// An AI changes what the animation is drawn on: a color, a paper texture, its own
    /// picture; snapshots show it behind the drawing.
    #[test]
    fn an_agent_sets_the_animation_background() {
        let mut h = Session::default();
        // `size` like get_animation gives it.
        call_ok(&mut h, "set_animation", json!({ "size": [200, 100] }));
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["size"], json!([200, 100]));
        let snap = |h: &mut Session| {
            let v = call_ok(h, "snapshot", json!({ "max_width": 200 }));
            let png = base64_decode(v["png"].as_str().unwrap());
            image::load_from_memory(&png).unwrap().to_rgb8()
        };
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["background"]["color"], json!([250, 249, 245]), "paper by default");
        call_ok(&mut h, "draw", json!({ "points": [[100, 10], [100, 90]], "brush": "ink", "size": 8, "color": [0, 0, 0] }));

        call_ok(&mut h, "set_background", json!({ "color": [20, 24, 40] }));
        let img = snap(&mut h);
        assert_eq!(img.get_pixel(20, 50).0, [20, 24, 40]);
        assert!(img.get_pixel(100, 50).0[0] < 10, "the drawing stays on top: {:?} {:?}", img.get_pixel(100, 50), img.dimensions());

        let v = call_ok(&mut h, "set_background", json!({ "texture": "kraft" }));
        assert_eq!(v["background"]["texture"], "kraft");
        let img = snap(&mut h);
        let p = img.get_pixel(20, 50).0;
        assert!(p[0] > p[2] + 40, "kraft is brown: {p:?}");
        assert!((0..60).map(|x| img.get_pixel(x, 50).0).collect::<std::collections::HashSet<_>>().len() > 3, "and textured");
        assert!(call(&mut h, "set_background", &json!({ "texture": "velvet" })).unwrap_err().contains("chalkboard"));
        assert!(call(&mut h, "set_background", &json!({ "texture": "kraft", "color": [1, 2, 3] })).is_err(), "one at a time");

        // A picture of its own: red left half, green right half.
        let dir = halos_scratch::dir().join(format!("halos-agent-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("halves.png");
        image::RgbImage::from_fn(40, 20, |x, _| if x < 20 { image::Rgb([220, 30, 30]) } else { image::Rgb([30, 200, 60]) }).save(&file).unwrap();
        let v = call_ok(&mut h, "set_background", json!({ "picture": file.to_string_lossy() }));
        assert_eq!(v["background"]["picture"], "halves.png");
        let img = snap(&mut h);
        assert_eq!(img.get_pixel(20, 50).0, [220, 30, 30]);
        assert_eq!(img.get_pixel(180, 50).0, [30, 200, 60]);
        // Again by its media name; a sound isn't a picture.
        call_ok(&mut h, "set_background", json!({ "picture": "halves.png" }));
        assert_eq!(h.project().media.len(), 1, "imported once");
        // Undo goes back to kraft.
        call_ok(&mut h, "undo", json!({}));
        assert_eq!(call_ok(&mut h, "get_animation", json!({}))["background"]["texture"], "kraft");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_agent_copies_previous_or_next_frame_layers() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "size": [200, 100] }));
        call_ok(&mut h, "add_layer", json!({ "name": "Ink" }));
        call_ok(&mut h, "add_frame", json!({}));
        call_ok(&mut h, "add_frame", json!({}));
        // Draw pixels on Layer 1 and a vector stroke on Ink on frame 1, and a different mark on frame 3.
        call_ok(&mut h, "draw", json!({ "frame": 1, "layer": "Layer 1", "points": [[20, 20], [40, 20]], "brush": "ink", "size": 6, "color": [220, 40, 40] }));
        call_ok(&mut h, "draw", json!({ "frame": 1, "layer": "Ink", "points": [[50, 50], [80, 50]], "brush": "vector_pen", "size": 4, "color": [10, 10, 10] }));
        call_ok(&mut h, "draw", json!({ "frame": 3, "layer": "Layer 1", "points": [[120, 70], [150, 70]], "brush": "ink", "size": 8, "color": [30, 160, 80] }));

        // Copy frame 1 (previous) into frame 2: both layers come along.
        call_ok(&mut h, "set_frame", json!({ "frame": 2, "copy_from": 1, "hold": 2 }));
        let ov = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(ov["frames"][1]["hold"], 2);
        assert_eq!(ov["frames"][1]["drawn"], json!(["Ink", "Layer 1"]));
        assert_eq!(ov["frames"][1]["vector_strokes"]["Ink"], 1);

        // Copy frame 3 (next) into frame 2: replaces frame 2's layers with frame 3's.
        call_ok(&mut h, "set_frame", json!({ "frame": 2, "copy_from": 3 }));
        let ov = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(ov["frames"][1]["drawn"], json!(["Layer 1"]));
        assert!(ov["frames"][1]["vector_strokes"].is_null());

        // Undo brings back frame 1's copy on frame 2.
        call_ok(&mut h, "undo", json!({}));
        let ov = call_ok(&mut h, "get_animation", json!({}));
        assert_eq!(ov["frames"][1]["vector_strokes"]["Ink"], 1);
    }

    #[test]
    fn an_agent_rotates_and_moves_a_drawing() {
        let mut h = Session::default();
        call_ok(&mut h, "set_animation", json!({ "size": [200, 200] }));
        // Draw a horizontal bar centered at (100, 100): from (60, 100) to (140, 100).
        call_ok(&mut h, "draw", json!({ "points": [[60, 100], [140, 100]], "brush": "ink", "size": 10, "color": [20, 20, 20] }));
        let pix = |h: &Session, x: i32, y: i32| seq(h).drawing.frames[0].cel(seq(h).drawing.layers[0].id).unwrap().pixel(x, y)[3];
        assert!(pix(&h, 130, 100) > 100);
        assert_eq!(pix(&h, 100, 130), 0);

        // Rotate 90° clockwise around its center (100, 100): now vertical.
        call_ok(&mut h, "move_drawing", json!({ "rotate": 90 }));
        assert!(pix(&h, 100, 130) > 100, "rotated vertically");
        assert_eq!(pix(&h, 130, 100), 0);

        // Uniform scale 1.5x stretches height while preserving center, and non-uniform scales one axis.
        let before = seq(&h).drawing.frames[0].layer_bounds(seq(&h).drawing.layers[0].id).unwrap();
        call_ok(&mut h, "move_drawing", json!({ "scale": 1.5 }));
        let after = seq(&h).drawing.frames[0].layer_bounds(seq(&h).drawing.layers[0].id).unwrap();
        assert!((after[3] - after[1]) > (before[3] - before[1]) * 1.35, "uniform scale grew height: {before:?} -> {after:?}");
        call_ok(&mut h, "move_drawing", json!({ "scale_x": 2.0, "scale_y": 1.0 }));
        let wide = seq(&h).drawing.frames[0].layer_bounds(seq(&h).drawing.layers[0].id).unwrap();
        assert!((wide[2] - wide[0]) > (after[2] - after[0]) * 1.6, "scale_x stretched width: {after:?} -> {wide:?}");
        assert!(call(&mut h, "move_drawing", &json!({ "scale": 0 })).is_err());
    }

    #[test]
    fn an_agent_can_light_a_clip_and_learns_what_this_computer_runs() {
        use halos_effects::light::{self, p};
        let mut h = Session::default();
        for (name, kind) in [("hero.mp4", MediaKind::Video), ("hero_normals.mp4", MediaKind::Video), ("song.wav", MediaKind::Audio)] {
            let mut m = MediaItem::new(name, name, kind, "");
            m.duration_secs = Some(10.0);
            h.project.media.push(m);
        }
        let a = call_ok(&mut h, "add_media_clip", json!({ "media": "hero.mp4", "start": 0, "duration": "4s", "with_audio": false }))["id"].as_str().unwrap().to_string();
        let fx = |h: &Session| h.project.sequences[0].find_clip(parse_id(&a).unwrap()).unwrap().1.effects.clone();
        // One call lights the clip; the reply says how it is drawn here.
        let r = call_ok(&mut h, "set_light", json!({ "clip": a, "x": 15, "y": 20, "height": 35, "color": [255, 190, 120], "ambient": 25 }));
        assert_eq!((r["added"].clone(), r["surface"].clone(), r["lighting"]["drawn_as"].clone()), (json!(true), json!("from the picture"), json!("standard")));
        let e = &fx(&h)[0];
        assert_eq!((e.kind.as_str(), e.params[p::X].value, e.params[p::COLOR + 1].value, e.params[p::AMBIENT].value), (light::ID, 15.0, 190.0, 25.0));
        assert_eq!(e.params[p::INTENSITY].value, 110.0, "what wasn't given keeps its default");
        // Standard always runs; the others say what they need, or are ready.
        let q = r["lighting"]["qualities"].as_array().unwrap();
        assert_eq!((q.len(), q[0]["available"].clone()), (3, json!(true)));
        for x in &q[1..] {
            assert!(x["available"] == true || x["needs"].as_str().is_some_and(|n| n.contains("graphics card") || n.contains("Halos Encore")), "{x}");
        }
        assert_eq!(call_ok(&mut h, "describe", json!({ "topic": "lighting" }))["qualities"][0]["quality"], "standard");
        // A quality this computer can't run is kept, and drawn as Standard.
        let r = call_ok(&mut h, "set_light", json!({ "clip": a, "quality": "detailed" }));
        assert_eq!((r["added"].clone(), fx(&h).len(), r["lighting"]["quality"].clone()), (json!(false), 1, json!("detailed")));
        if r["lighting"]["drawn_as"] != "detailed" {
            assert!(r["lighting"]["note"].is_string());
        }
        // A normal map by name; sound can't be one; "none" goes back.
        let r = call_ok(&mut h, "set_light", json!({ "clip": a, "map": "hero_normals.mp4" }));
        assert_eq!((r["surface"].clone(), r["map"].clone()), (json!("normal map"), json!("hero_normals.mp4")));
        assert!(halos_core::light_map(&h.project, &fx(&h)[0].text).is_some());
        assert!(call(&mut h, "set_light", &json!({ "clip": a, "map": "song.wav" })).unwrap_err().contains("picture or a video"));
        assert_eq!(call_ok(&mut h, "set_light", json!({ "clip": a, "map": "none" }))["surface"], "from the picture");
        // The light sweeps across with keyframes; bad values are refused.
        call_ok(&mut h, "set_light", json!({ "clip": a, "x": 0, "at": 0, "keyframe": true }));
        call_ok(&mut h, "set_light", json!({ "clip": a, "x": 100, "at": "2s", "keyframe": true }));
        let x = &fx(&h)[0].params[p::X];
        assert!(x.is_animated() && (x.at(30.0) - 50.0).abs() < 15.0, "{}", x.at(30.0));
        assert!(call(&mut h, "set_light", &json!({ "clip": a, "ambient": 500 })).unwrap_err().contains("0 to 100"));
        // It is an ordinary effect too: in the catalog, added with its defaults.
        let b = call_ok(&mut h, "add_solid", json!({ "color": [200, 40, 40], "start": "5s", "duration": "1s" }))["id"].as_str().unwrap().to_string();
        assert_eq!(call_ok(&mut h, "add_effect", json!({ "clip": b, "effect": "advance_lighting" }))["drawn"], true);
        call_ok(&mut h, "undo", json!({}));
    }

    #[test]
    fn an_agent_can_put_an_optical_flare_on_a_clip() {
        use halos_effects::flare::{self, p};
        let mut h = Session::default();
        // For the whole scene, as the description says: on an adjustment layer.
        call_ok(&mut h, "add_solid", json!({ "color": [10, 12, 30], "start": 0, "duration": "4s" }));
        let a = call_ok(&mut h, "add_adjustment_layer", json!({ "start": 0, "duration": "4s" }))["id"].as_str().unwrap().to_string();
        let fx = |h: &Session| h.project.sequences[0].find_clip(parse_id(&a).unwrap()).unwrap().1.effects.clone();
        let r = call_ok(&mut h, "set_flare", json!({ "clip": a, "x": 22, "y": 18 }));
        assert_eq!((r["added"].clone(), r["look"].clone(), r["light"]["x"].clone()), (json!(true), json!("warm_sun"), json!(22.0)));
        // A look with a change of its own; where and how bright it is stays.
        let r = call_ok(&mut h, "set_flare", json!({ "clip": a, "look": "blue_streak", "ghosts": 0, "brightness": 140 }));
        assert_eq!((r["added"].clone(), r["look"].clone(), r["light"]["ghosts"].clone(), fx(&h).len()), (json!(false), json!("custom"), json!(0.0), 1));
        let e = &fx(&h)[0];
        assert_eq!((e.kind.as_str(), e.params[p::X].value, e.params[p::BRIGHTNESS].value, e.params[p::COLOR + 2].value), (flare::ID, 22.0, 140.0, 255.0));
        assert_eq!(call_ok(&mut h, "set_flare", json!({ "clip": a, "look": "Old Lens" }))["look"], "old_lens");
        // It sweeps across with keyframes, one undo step each.
        call_ok(&mut h, "set_flare", json!({ "clip": a, "x": -10, "at": 0, "keyframe": true }));
        let r = call_ok(&mut h, "set_flare", json!({ "clip": a, "x": 70, "at": "2s", "keyframe": true }));
        assert_eq!((r["params"][p::X]["keyframed"].clone(), r["params"][p::Y]["keyframed"].clone()), (json!(true), json!(false)));
        let x = &fx(&h)[0].params[p::X];
        assert!(x.at(0.0) == -10.0 && (x.at(30.0) - 30.0).abs() < 15.0, "{}", x.at(30.0));
        call_ok(&mut h, "undo", json!({}));
        assert_eq!(fx(&h)[0].params[p::X].at(60.0), -10.0);
        // What can't be is said clearly.
        assert!(call(&mut h, "set_flare", &json!({ "clip": a, "size": 900 })).unwrap_err().contains("5 to 400"));
        assert!(call(&mut h, "set_flare", &json!({ "clip": a, "look": "disco" })).unwrap_err().contains("starburst"));
        assert_eq!(call_ok(&mut h, "set_flare", json!({ "clip": a, "on": false }))["on"], false);
        call_ok(&mut h, "set_flare", json!({ "clip": a, "remove": true }));
        assert!(fx(&h).is_empty() && call(&mut h, "set_flare", &json!({ "clip": a, "remove": true })).is_err());
        // It is an ordinary effect too.
        assert_eq!(call_ok(&mut h, "add_effect", json!({ "clip": a, "effect": "optical_flare" }))["drawn"], true);
    }

    #[test]
    fn an_agent_can_cut_retime_and_grade() {
        let mut h = Session::default();
        let mut m = MediaItem::new("run.mp4", "run.mp4", MediaKind::Video, "");
        m.duration_secs = Some(10.0);
        h.project.media.push(m);
        let mut m = MediaItem::new("song.wav", "song.wav", MediaKind::Audio, "");
        m.duration_secs = Some(10.0);
        h.project.media.push(m);
        let clip = |v: &Value| v["id"].as_str().unwrap().to_string();
        let find = |h: &Session, id: &str| h.project.sequences[0].find_clip(parse_id(id).unwrap()).unwrap().1.clone();
        let a = clip(&call_ok(&mut h, "add_media_clip", json!({ "media": "run.mp4", "start": 0, "duration": "4s" })));
        // Slow motion makes it longer; a freeze frame goes in at 1 s.
        assert_eq!(call_ok(&mut h, "set_speed", json!({ "clip": a, "speed": 50 }))["duration"]["frame"], 240);
        assert!(call(&mut h, "set_speed", &json!({ "clip": a, "speed": 0 })).unwrap_err().contains("5-2000"));
        // Smooth slow motion: with the speed or later, without changing the length again.
        let slow = call_ok(&mut h, "set_speed", json!({ "clip": a, "smooth": true }));
        assert_eq!((slow["duration"]["frame"].clone(), slow["speed"].clone(), slow["smooth"].clone()), (json!(240), json!(50.0), json!("motion")));
        assert_eq!(call_ok(&mut h, "set_speed", json!({ "clip": a, "smooth": "blend" }))["smooth"], "blend");
        assert_eq!(find(&h, &a).effects.len(), 1, "changed, not added again");
        assert!(call_ok(&mut h, "set_speed", json!({ "clip": a, "smooth": false }))["smooth"].is_null());
        assert_eq!(call_ok(&mut h, "add_effect", json!({ "clip": a, "effect": "smooth_slowmo" }))["drawn"], true);
        assert_eq!(find(&h, &a).smooth(), Some(Smooth::Motion), "the effect is the same thing");
        call_ok(&mut h, "set_speed", json!({ "clip": a, "speed": 50, "smooth": "off" }));
        assert!(call(&mut h, "set_speed", &json!({ "clip": a, "smooth": "very" })).unwrap_err().contains("blend"));
        assert!(call(&mut h, "set_speed", &json!({ "clip": a })).unwrap_err().contains("speed"));
        let song = clip(&call_ok(&mut h, "add_media_clip", json!({ "media": "song.wav", "start": "30s" })));
        assert!(call(&mut h, "set_speed", &json!({ "clip": song, "speed": 50, "smooth": true })).unwrap_err().contains("video clips"));
        call_ok(&mut h, "delete_clips", json!({ "clips": [song] }));
        let still = call_ok(&mut h, "freeze_frame", json!({ "clip": a, "at": "1s", "duration": "1s" }));
        assert_eq!((still["frozen_frame"].clone(), still["start"]["frame"].clone(), still["duration"]["frame"].clone()), (json!(true), json!(30), json!(30)));
        // A copy much later, joined to nothing; then the look of one on the other.
        let copy = clip(&call_ok(&mut h, "duplicate_clips", json!({ "clips": [a], "at": "20s" }))["clips"][0]);
        call_ok(&mut h, "set_property", json!({ "clip": a, "property": "color.exposure", "value": 1.5 }));
        call_ok(&mut h, "add_effect", json!({ "clip": a, "effect": "vignette" }));
        call_ok(&mut h, "copy_look", json!({ "from": a, "to": [copy] }));
        let c = find(&h, &copy);
        assert_eq!((c.color.exposure.value, c.effects[0].kind.as_str(), c.start), (1.5, "vignette", 600));
        // A transition at the cut shows on both clips, with its own settings.
        let v = call_ok(&mut h, "set_transition", json!({ "clip": a, "edge": "out", "transition": "cross_dissolve", "duration": 10 }));
        assert_eq!(v["transition_out"]["transition"], "cross_dissolve");
        assert_eq!(call_ok(&mut h, "get_project", json!({}))["tracks"].to_string().matches("transition_in").count(), 1);
        // Changed without naming it again.
        let v = call_ok(&mut h, "set_transition", json!({ "clip": a, "edge": "out", "speed": "smooth" }));
        assert_eq!((v["transition_out"]["transition"].as_str(), v["transition_out"]["speed"].as_str(), v["transition_out"]["duration"]["frame"].as_i64()), (Some("cross_dissolve"), Some("smooth"), Some(10)), "{v}");
        let wipe = call_ok(&mut h, "describe", json!({ "topic": "transitions" })).as_array().unwrap().iter().find(|t| t["id"] == "wipe").unwrap().clone();
        assert!(wipe["params"][0]["name"].is_string());
        call_ok(&mut h, "set_transition", json!({ "clip": still["id"], "edge": "in", "transition": "none" }));
        assert!(!call_ok(&mut h, "get_project", json!({}))["tracks"].to_string().contains("transition_in"));
        // An adjustment layer grades everything under it.
        let adj = call_ok(&mut h, "add_adjustment_layer", json!({ "start": 0, "duration": "8s", "name": "Grade" }));
        assert_eq!((adj["source"]["type"].clone(), adj["name"].clone()), (json!("adjustment"), json!("Grade")));
        call_ok(&mut h, "set_property", json!({ "clip": "Grade", "property": "color.saturation", "value": 0 }));
        // Sound effects belong on sound, picture effects on pictures; LUTs need a file.
        let song = clip(&call_ok(&mut h, "add_media_clip", json!({ "media": "song.wav", "start": 0 })));
        call_ok(&mut h, "add_effect", json!({ "clip": song, "effect": "audio_fade", "params": [1, 2] }));
        assert!(call(&mut h, "add_effect", &json!({ "clip": song, "effect": "glow" })).unwrap_err().contains("video track"));
        assert!(call(&mut h, "add_effect", &json!({ "clip": a, "effect": "audio_eq" })).unwrap_err().contains("audio track"));
        assert!(call(&mut h, "add_effect", &json!({ "clip": a, "effect": "lut" })).unwrap_err().contains(".cube"));
    }

    #[test]
    fn an_agent_can_caption_a_video() {
        let mut h = Session::default();
        let srt = "1\n00:00:01,000 --> 00:00:03,000\nHello!\n\n2\n00:00:04,000 --> 00:00:05,500\nTwo\nlines\n";
        let v = call_ok(&mut h, "import_subtitles", json!({ "text": srt, "size": 60 }));
        assert_eq!((v["subtitles"].clone(), v["name"].clone()), (json!(2), json!("Subtitles")));
        let t = h.project.sequences[0].tracks.last().unwrap().clone();
        assert_eq!(t.clips.iter().map(|c| (c.start, c.end())).collect::<Vec<_>>(), [(30, 90), (120, 165)]);
        assert!(matches!(&t.clips[0].source, ClipSource::Title { text, style } if text == "Hello!" && style.size == 60.0));
        let path = halos_scratch::dir().join(format!("halos-test-{}.srt", std::process::id()));
        assert_eq!(call_ok(&mut h, "export_subtitles", json!({ "path": path }))["subtitles"], 2);
        let back = std::fs::read_to_string(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(halos_core::subtitles::parse(&back).unwrap(), halos_core::subtitles::parse(srt).unwrap());
        assert!(call(&mut h, "import_subtitles", &json!({})).unwrap_err().contains("path"));
        assert!(call(&mut h, "export_subtitles", &json!({ "path": "x.txt" })).unwrap_err().contains(".srt"));
    }

    #[test]
    fn ffmpeg_accepts_every_sound_effect() {
        if !halos_media::ffmpeg::available() {
            return;
        }
        // Each effect at its lowest, default and highest settings.
        let mut filters = Vec::new();
        for e in halos_effects::catalog::EFFECTS.iter().filter(|e| e.is_audio()) {
            for pick in 0..3 {
                let v: Vec<f32> = e.params.iter().map(|p| [p.min, p.default, p.max][pick]).collect();
                let mut c = Clip::new("s", ClipSource::Adjustment, 0, 30);
                c.effects.push(new_effect(e.id, Some(&v)).unwrap());
                let f = halos_audio::plan::effect_filter(&c);
                if !f.is_empty() {
                    filters.push((e.id, f));
                }
            }
        }
        assert!(filters.len() >= 20, "{}", filters.len());
        std::thread::scope(|s| {
            for part in filters.chunks(filters.len().div_ceil(4)) {
                s.spawn(move || {
                    for (id, f) in part {
                        let out = halos_media::ffmpeg::command("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "sine=440:duration=0.3", "-ac", "2", "-af", f, "-f", "null", "-"]).output().unwrap();
                        assert!(out.status.success() && out.stderr.is_empty(), "{id}: {f}\n{}", String::from_utf8_lossy(&out.stderr));
                    }
                });
            }
        });
    }
}
