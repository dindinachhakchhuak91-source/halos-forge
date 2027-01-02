# Halos for AI

Halos is built so AI models can edit with it out of the box, without any training.
Every editing tool is available to them through **MCP** (Model Context Protocol), the open
standard that Claude, OpenAI and Gemini clients all speak. The tool list and its
descriptions are the model's manual.

## How it works

```
AI client (Claude / ChatGPT-Codex / Gemini)
        │  MCP over stdio
        ▼
  halos-mcp.exe ──── Halos app open? ──yes──► the open app (live: the user sees every
        │                                     edit, with undo, and AI can take snapshots)
        └────────────── no ─────────────────► a project in the background (headless:
                                              open, edit and save .hls files)
```

- **One tool layer** (`crates/halos-agent/src/tools.rs`) runs in both places, so live
  and headless work the same.
- **Live link:** the app listens on `127.0.0.1` only, on a random port. It writes the
  port and a random token to `%TEMP%\halos-agent.json`, and calls without that token are
  ignored. Nothing runs while no AI is connected.
- **Seeing the work:** `snapshot` returns a PNG of the picture, without the selection
  outlines, after video frames have finished decoding.

## The tools (148)

| Area | Tools |
|---|---|
| Overview | `get_project`, `get_clip`, `describe` |
| Projects | `new_project` (`kind`: video, drawing or animation), `open_project` (both refuse to drop unsaved changes unless `discard_changes:true`), `save_project`, `launch_app` |
| Media | `import_media`, `replace_media` (swap in a compressed copy, edits kept), `create_folder`, `move_media`, `delete_media`, `delete_folder` (both take the clips made of it along, and ask for `confirm:true` first) |
| Adding clips | `add_media_clip`, `add_title`, `add_shape`, `add_solid`, `add_adjustment_layer` (color and effects for everything below it) |
| Editing | `move_clip`, `trim_clip`, `split`, `delete_clips`, `duplicate_clips`, `set_speed` (percent, reverse; later clips move along; `smooth: true` makes slow motion fluid by drawing new pictures between the video's frames), `freeze_frame`, `update_clip` (JSON merge patch on any setting: crop, blend, fit, color...) |
| Subtitles | `import_subtitles` (.srt/.vtt file or text → title clips on their own track), `export_subtitles` (.srt) |
| Animation | `set_property`, `remove_keyframe`, `move_keyframe`, `set_curve` (curves per stretch: linear, ease, overshoot, bounce, bezier, or extra anchor points; also for mask shape keyframes) |
| Masks | `add_mask`, `set_mask_path`, `remove_mask` |
| Rotoscope | `rotoscope` (outline a subject roughly in one frame, as a `box` or `points`; a small AI model fits the outline and follows it through the clip, on any processor; without the model it answers how big the download is, and gets it with `download`:true after the user agreed), `edit_rotoscope` (lists and corrects the circles of one frame: `move`, `soften`, `add`, `remove`, `outline`, `gone`; corrections fade over `reach` frames; `own_layer`:true for text behind a person). Correct, then `rotoscope` again from that frame |
| Frame-by-frame (Animation workspace) | Its own sequence, apart from the video edit (own frames, fps, size, playhead, sound, undo); these tools open it, clip and track tools go back to the video edit. `get_animation`, `set_animation` (fps 1-120, size; the description lists the sizes used for animated shows and shorts), `add_frame` (`copy`: start from the last pose), `set_frame` (hold, `copy_from`: copy all layers from another frame, go to), `delete_frame`, `add_layer`, `update_layer` (rename, show/hide, lock, opacity, `alpha_lock`, `clip` (paint only over the layer below's drawing), reorder with `move` / `above` / `into`, active; also takes a group), `remove_layer` (a layer, or a group with its layers), `group_layers` (layers and groups into a new, possibly nested group; `ungroup`:true takes one apart), `set_background` (plain `color`, preset `texture` such as paper/kraft/canvas/grid/lined/dots/chalkboard, or `picture` from a file or media covering the page), `set_onion`, `set_draw_tool` (select, hand, brush, eraser, fill, blur, smudge; brush: pencil, soft_pencil, colored_pencil, ink, hard_pen, soft_pen, marker, paint, dry_brush, bristle, airbrush, watercolor, charcoal, grunge, vector_pen; color, size, opacity; pen smoothing, one at a time: `stabilizer` or `weighted`), `add_sound`, `remove_sound`. Drawing: `draw` (strokes as `points` with optional pressure, `ellipse` or `rect`, in canvas px from the top-left; `smooth` curves; any brush, eraser, blur or smudge), `fill` (bucket), `move_drawing` (move by `dx`/`dy` px, `scale` or `scale_x`/`scale_y` resize factors, and/or `rotate` in degrees around the drawing's center or `center`), `clear_drawing`. `snapshot` renders an animation frame without the app. Pixels live in `halos_core::paint` (the same brush engine the app's pen uses) and are saved in the `.hls` as compressed 128 px tiles, each distinct tile once. `vector_pen` strokes live in `halos_core::vector` as paths on the cel (`Cel::vectors`, above its pixels; `get_animation` counts them per layer as `vector_strokes`): the app draws them as meshes (crisp at any zoom), snapshots and fills turn them into pixels with the same engine, the eraser cuts them, `move_drawing` and `clear_drawing` include them |
| Drawing like in a painting app (Animation workspace) | `new_project` `kind`:"drawing" is one picture with no frame bar. `set_draw_tool` `tray`:false hides the Tray, `colors_card`:false folds the Colors card. `select_area` (rect, ellipse, outline, similar color or what's drawn; add, remove, intersect, invert, feather): every drawing tool then stays inside. `move_drawing` also flips, distorts (4 corners) and warps. `copy_drawing` (to a layer or frame, `cut`), `adjust_drawing` (24 adjustments, with `outline` and `reduce_colors`; call it with none to list them), `liquify`, `duplicate_layer`, `merge_layers` (down or `all`), `add_picture`, `add_text`, `pick_color`, `set_guide` (grid, isometric, perspective, symmetry, with assist), `change_canvas` (flip, turn, crop, resize), `export_psd`, `get_palettes` (with the recent colors of every project), `save_palette` (`add`:true puts colors after the ones it has), `delete_palette`. `update_layer` sets `blend` (26 modes), `reference` (fill goes by its lines) and `still` (the same on every frame); `fill` closes gaps; `set_animation` sets `play` (loop, ping_pong, once); `set_frame` `to` reorders. Shared code: `halos_core::{compose, selection, transform, warp, guides, canvas_ops, psd}` and `halos_agent::{adjust, text}`, used by the app and the tools alike |
| Characters (Animation workspace, the Character button) | A 2D drawing from 1, 3, 5 or 8 sides, one page each, that turns, bends and moves like 3D; its own sequence (`SeqKind::Character`), undo and playhead. `get_character` (pages and what isn't drawn there, parts with bones and colors, bones, keys, poses), `new_character` (person, face, animal, object, blank; `sample`), `open_character` (screen draw, rig or animate), `set_page` (copy, mirror, angle, add one at any angle, delete), `set_part` (role, bones, loose, in front or behind on a page), `recolor_part` (every page and the other side at once; shadows shift along), `set_bone`, `pose_character` (swing, turn, tilt and stretch per bone, `reach` for hands and feet, face, expressions, mirror, keep), `set_pose_keys`, `animate_character` (idle, walk, run, wave, nod, shake_head, jump, talk, blink, turn_around), `character_talk` (text, timed words or the sound), `set_character`, `use_character` (see-through video, file, or a layer of the animation), `character_library`. Pages are drawn with the usual drawing tools (`frame` = page); `fill` on one page colors the others too. `snapshot` shows a `page` or the pose `at` a time, with `bones`:true. All work headless, videos too. Shared code: `halos_core::character` (`rig`, `puppet`, `recolor`, `motion`, `ops`), `halos_export::character` |
| Photo editing (Image workspace) | `open_image`, then: `adjust_layer` (adjustment layers: light, vibrance, temperature_tint, curves, levels... or `auto`:true; made, changed and removed without touching the picture), `layer_mask` (add, hide, show, invert, apply, remove), `remove_object` (what's selected is filled in from around it), `remove_background` (hides it with a mask). `draw` has tools `heal` and `touch` (lighten, darken, vivid, fade, sharpen); `draw`, `fill`, `draw_shape` and `draw_gradient` paint on a layer's mask with `mask`:true (`show`:true brings back). `select_area` `subject`:true. Shared code: `halos_core::{adjust, photo, heal, cutout}` |
| Pictures and pixel art (Image workspace) | Its own canvas and undo; pixel art has another, so neither changes the other. `new_image` (`pixel_art`:true for pixel art), `open_image`, `get_image` (`pixels`:true spells the pixels out as rows of letters), `set_image` (`mode`: edit, paint or pixel_art), `make_pixel_art` (width, colors, dither), `save_image` (png, webp, jpg, bmp, psd; `scale` enlarges with sharp pixels). While a picture is open, every drawing tool above works on it; frame tools (`get_animation`, `add_frame`...) go back to the animation. On every canvas: `draw_pixels` (rows of letters, or a list), `draw_shape` (line, rectangle, ellipse), `draw_gradient`, and `draw_path` (the Pen: corners and curves, `as` fill, outline, select or mask; not on pixel art). On pixel art `draw` uses the pixel pen (`size` 1-64, `ink`: paint, lighten, darken, dither), `fill` is exact (`similar`:true recolors everywhere), and selections, moves, text and pictures keep hard edges. `set_draw_tool`: `pixel_size`, `ink`, `pixel_perfect`, `tile`... `set_background` `transparent`:true. Shared code: `halos_core::pixel`, `halos_media::save` |
| Brush library (favorites and the user's own brushes) | Shared by every project, saved to `%APPDATA%\Halos\brushes.ron` (`halos_core::BrushLibrary`). `get_brushes` (built-in brushes with `favorite`, the user's own with their settings, `favorites`, `only_favorites`, `in_use`, and for each brush `pressure`: on, off, own_on or own_off), `save_brush` (make or change one: `base` built-in brush, `min_size`, `opacity` (0-1 or [low, high]), `hardness`, `spacing`, `scatter`, `grain`, `build`, `tip_image` (PNG path, "" for round), `follow`, `spin`, `favorite`, `use`; `replace` renames), `delete_brush`, `set_favorite_brush` (`name`, `on`, `only_favorites`). A brush of the user's own is used by its name in `set_draw_tool` and `draw` (`custom_brush` in the reply); the engine is `paint::paint_stroke_with`. Pen pressure is switched per brush (and for eraser, blur, smudge, clone) with `set_draw_tool` `pressure` (true, false, "own", or how it answers: `{sensitivity, size, opacity}` 0-100), and `edge` (0 soft to 100 sharp, or "own") sets how sharp its edge is; both are kept in the library (`set_by_hand` in `get_brushes`), and `draw` follows them, or takes its own `pressure` and `edge`; code: `paint::Pressure`, `paint::Press`, `paint::edge_made`. Pixel art has its own: `pixel_pressure`. Tests use `Session::with_brushes(BrushLibrary::default())`, never the user's file |
| Look and effects | `set_property` on `color.*` and `crop.*`, `add_effect` (every catalog effect except `optical_flow_blur` is drawn; `audio_*` ones go on audio clips; `lut` takes a `.cube` `file`; Drop Shadow is the only way to give any clip a shadow: params Distance, Angle, Radius, Intensity, Red, Green, Blue), `copy_look` (one clip's look, or sound settings, onto others), `set_transition` (one per cut, with `duration`, `speed` and `params`; a fade on audio clips; what is left out of one that is there stays) |
| Lighting | `make_light_map` (an AI model makes the normal map of a picture or video clip, on a graphics card with 2 GB (high) or 4 GB (detailed); without the model it answers how big the download is, and only gets it with `download`:true after the user agreed), `set_light` (Advance Lighting: a movable light on a clip, shaded as if the picture had depth; `x`/`y` percent across the clip, `height`, `intensity`, `color`, `falloff`, `ambient`, `contrast`, `shine`, keyframed with `keyframe`:true). The surface comes from the picture itself (`roundness`, `detail`, `depth`: runs on any graphics chip) or from a normal map in the project (`map`). `quality` high and detailed are drawn with the map `make_light_map` made, and as standard while there is none; the reply's `lighting`, and `describe` topic `lighting`, say what this computer runs and why not. Shared code: `halos_effects::light` (settings, the CPU reference, `availability`), `halos-normals` (the engine), `Fx::light` and operation 60 in `fx.wgsl` |
| Lens flares | `set_flare` (Optical Flare on any clip, or on an adjustment layer for the whole scene: `look` warm_sun, blue_streak, soft_glow, starburst, old_lens or night_lamp; x/y in percent, brightness, size, color, and each part's strength; `keyframe`:true with `at` makes the light travel) |
| Titles | `add_title` (with `anim_in`/`anim_out`: fade, slide_up, slide_left, pop, typewriter, roll; `font`: an installed family or a .ttf/.otf path; no shadow unless asked, and `shadow:true` adds a Drop Shadow effect; a box behind the text with `background`, filled with a color, `background_fill` none/solid/linear/radial gradient or a `background_media` picture), `list_fonts` |
| Output | `export_video`: video (mp4, mp4_hevc, mov_prores, webm), animation (gif, png_sequence), one frame (png, jpg) or sound (wav, mp3, m4a), with height, fps, quality, audio, `transparent` (for animations on png, png_sequence, gif, webm, mov_prores) and range; the same settings as the Export page. Pictures need the app open; sound works headless |
| Sound | `audio_levels`: peak and RMS dBFS over time of the mix that playback and export hear (works headless); `animation`:true measures the animation's sound one step per frame and gives the drawing `frame` of each level (the user sees this as the waveform under the frames) |
| Audio Edit (the audio editor; times in **seconds**, its own undo) | `crates/halos-agent/src/sound_tools.rs`. `get_sound_edit`, `sound_undo` (also redo, or to any step). Adding: `sound_add` (files, project media, built-in library, a sound described in words, text to voice, or the video edit's sound). The easy voice part: `sound_voice` (`fix`:true, noise, quality, sounds_like, learn_noise, match another voice, keep settings by name). Somebody else says it: `sound_change_voice` (Advance Voice Changer, speech to speech: `voice`, `pitch`, `keep_pitch` for singing; words, timing and emotion stay; each sound gets it as a new take; without the model it answers how big the download is, and gets it with `download`:true after the user agreed). Editing: `sound_edit` (cut, delete, move, copy, join, parts of time), `sound_set` (volume, pitch, speed, fades, trim...), `sound_track` (also groups, sends, quick fixes), `sound_line` (automation), `sound_mark`. Sound: `sound_effect` (45 effects, plug-ins, on tracks, shared effects and the master), `sound_mix` (target, tempo, key, mixes A/B/C, shared effects), `sound_repair` (one spot by time and pitch), `sound_takes`, `sound_notes` (tuning). Jobs: `sound_do` (match loudness, finish, duck, normalize, remove silence, cut pauses, line up, split, make one, chapters, tempo, to beat, key, keep). `sound_text` (write down, cut, restore, replace and caption words). Hearing without ears: `sound_measure` (loudness, peaks, problems, and fixing them), `sound_look` (picture by pitch). Out: `sound_save` (any format and loudness, tracks, chapters, or back onto the video), `sound_batch`. `sound_library` lists sounds, effects, speakers, voices and plug-ins; `sound_play` shows and plays it to the user. Long work runs beside the open app |
| Halos Encore (all AI models) | `encore`: lists the models, the tool that uses each, which are on this computer and which one works now; `part` with `download`:true gets one after the user agreed; a download under way shows as `downloading_percent`. One works at a time, the others aren't loaded, and it closes when its work is done. Shared code: `halos-encore` (turns, processes, downloads), `crates/halos-agent/src/encore_tools.rs` (the list) |
| Tracks | `add_track`, `update_track`, `remove_track` |
| Sequence | `set_sequence`, `add_marker`, `remove_marker`, `set_in_out`, `set_playhead`, `select` |
| History | `undo`, `redo`, `apply_edits` (raw edits, all-or-nothing) |
| Seeing | `snapshot` |

Times can be given as frames (`48`), seconds (`"1.5s"`) or timecode (`"00:00:01:12"`); the sound
tools take seconds (`12.5`, `"1:02.5"`).
Clips, tracks and media can be named instead of using their id.

## Connecting a client

**In the app:** the **MCP** button in the top menu (`crates/halos-app/src/connect.rs`)
connects Claude, Cursor and Gemini CLI with a click, and gives the command for Claude Code and
Codex. The installer puts `halos-mcp.exe` beside `halos.exe` for this.

By hand, or while developing: first build it: `cargo build --release -p halos-agent -p halos-app`. Both
`halos-mcp.exe` and `halos.exe` end up in `target\release\` and must stay side by side,
because `launch_app` starts the app from there.

**Claude Code:** run:
```
claude mcp add halos -- C:\path\to\halos-forge\target\release\halos-mcp.exe
```

**Claude Desktop:** in `%APPDATA%\Claude\claude_desktop_config.json`:
```json
{ "mcpServers": { "halos": { "command": "C:\\path\\to\\halos-forge\\target\\release\\halos-mcp.exe" } } }
```

**OpenAI Codex CLI:** in `~/.codex/config.toml`:
```toml
[mcp_servers.halos]
command = 'C:\path\to\halos-forge\target\release\halos-mcp.exe'
```
**OpenAI Agents SDK:** `MCPServerStdio(params={"command": r"C:\path\to\halos-forge\target\release\halos-mcp.exe"})`

**Gemini CLI:** in `~/.gemini/settings.json`:
```json
{ "mcpServers": { "halos": { "command": "C:\\path\\to\\halos-forge\\target\\release\\halos-mcp.exe" } } }
```

You can also pass a project to work on headless:
`halos-mcp.exe D:\path\Project.hls`.

## Adding a new tool

Every new Halos feature must come with its AI tool (see AGENTS.md, rule 1). Add it to `list()` and `call()` in `crates/halos-agent/src/tools.rs`, then add a test
there (drawing: `canvas_tools.rs`, pictures: `image_tools.rs`, sound: `sound_tools.rs`). It works live and headless with no other changes.
