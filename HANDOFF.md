# Halos — Project Handoff

Everything another AI (or person) needs to continue work on **Halos** without first
scanning the project: what it is, how it's built, how to work on it, what exists, what was
done most recently and why, what is unfinished, and what the owner expects.

- Project folder: this repository (developed on Windows 11)
- Last updated: **2027-01-02**
- Read next: `AGENTS.md` (rules), `AI.md` (the AI tool layer), `PLAN.md` (original 12-phase roadmap)

---

## 0. Start here (the state right now)

- **Public on GitHub** since 2026-12-30 (`dindinachhakchhuak91-source/halos-forge`, MIT).
  The installer zip is a file on each release, always named `HalosForge-Windows.zip`: the
  README's download button links to that name. The owner wants to be **asked before any commit**.
- **GitHub builds the installer** (`.github/workflows/build.yml`): on every push to `master` it runs
  the tests, builds `setup.exe`, and installs and uninstalls it (`installer/check.ps1`). To release,
  raise the version with `python installer/version.py` (it also changes the number on the README's
  download button; the build stops if a place was forgotten), commit, and push a tag with that
  number (`v0.1.7`): it prepares a **draft** release, which the owner
  publishes. `setup.exe` is not code-signed yet, but works when it is. The plan is SignPath Foundation (free, but asks for a project with some reputation).
- **GitHub keeps the compiled libraries** for its test run (`installer/libs.ps1`): each build of
  `master` saves them when a library, a setting or the Rust version changed. `setup.exe` never uses
  them, it is compiled from nothing.
- **All tests pass**: `cargo test --workspace` (see §2 for counts).

---

## 1. What Halos is, and the owner's rules

Halos is an all-in-one desktop editor (video first; audio, image, animation, converter,
compressor workspaces later). Dark UI with docked panels:

- left: **Media / Effects / Transitions** tabs
- center: the **Sequence** monitor (the picture)
- right: **Inspector / Properties / Effects / Graph** tabs
- bottom: the multi-track **Timeline**, with **the Tray** (picture tools) in its tab bar
- top bar: menus (File, Edit, View, Project, Tools, Help) and workspace buttons on the right
  (Video Edit, Audio Edit, Image, Animate, Converter, Compressor, **Export**)

**The owner's big goal: Halos is a native workplace for AI models** (Claude, OpenAI,
Gemini). Every feature must be usable by AI with no training (Rule 1, §4).

### Owner preferences (follow these)

1. **Performance first**: low CPU/GPU/RAM. No continuous repaints (repaint only when
   something changes or animates), no per-frame clones of big data, capped caches. Idle
   must cost ~nothing (e.g. the audio stream is paused when not playing).
2. **Keep wgpu.** Don't propose glow/OpenGL again (decided; glow used less RAM but no).
3. **Media folders are user-made.** No fixed bins, no Favorites/Recent.
4. **Short UI text.** Polished UI. The owner sends screenshots and asks for visual fixes.
5. The picture-tool strip (Select, Pen, Shape, Text) is called **the Tray**.
6. **V1 is the top video track and the top layer** (V1 draws over V2, V3...).
7. **Ask before committing to git.** `rustfmt` isn't installed (no `cargo fmt`).
8. **Close `halos.exe` before a release build. Don't drive the app while the owner is
   using it**, unless they ask.
9. **Do editing tasks through the halos MCP, live.** If the app can't do something, add
   the feature (plus its tool and a test), then finish the task. **Don't relaunch the app
   or redo edits for things the app can already do**; edit live. A relaunch is fine only
   after adding a new feature, and only when nothing is unsaved (§3.3).
10. **Text style rule** (also in the MCP INSTRUCTIONS): **no shadow on text** unless the
    user asks, or the text color is close to what's behind it.
11. Motion-graphics/video deliverables: render an MP4 and check it (ffprobe, contact sheet,
    zoomed frames). Never claim a visual check you didn't do.

---

## 2. Building, running, testing

- **Rust 1.97**, edition 2024. Builds work **offline** (`--offline`): all crates are in the
  local cargo cache, including `cpal 0.15.3`.
- **FFmpeg 9.1 full** (winget, on the PATH).
  Halos runs `ffmpeg`/`ffprobe` as **separate processes through pipes** (no linking).
  Discovery: `crates/halos-media/src/ffmpeg.rs` (`command("ffmpeg")` hides the console).
  Encoders verified present: libx264, libx265, prores_ks, libvpx-vp9, gif, png, mjpeg,
  libwebp, aac, libmp3lame, libopus, pcm_s16le.
- Python 3.13 with **numpy** (no scipy) is available (used for the ad's music scripts).

```powershell
cargo build -p halos-app
```

```powershell
python scripts/build.py
```

```powershell
cargo test --workspace
```

- Release exes: `target\release\halos.exe` and `target\release\halos-mcp.exe` (they must sit
  side by side; `launch_app` starts the app from there).
- **One build folder, `target/`, for everybody.** No `--target-dir` and no `CARGO_TARGET_DIR`: each
  copy takes up to 18 GB. For a release build use `python scripts/build.py`: it also works while
  `halos.exe` or `halos-mcp.exe` runs (plain `cargo build` then says "Access denied"). If another
  session is building, cargo waits for it.
- **Files of tests** go in `halos_scratch::dir()` (crate `halos-scratch`, tests only), never straight
  in `temp_dir()`: it is removed when the test program ends, or by the next one.
- Profiles (root `Cargo.toml`): dev = opt-level 1 for our crates, 3 for deps; release =
  thin LTO, codegen-units 1, panic=abort, strip.
- **Tests (all pass, 2026-12-28):** halos-core 137, halos-app 122, halos-audio 81, halos-agent 48,
  and the smaller crates.
  Tests that need FFmpeg skip themselves when it's missing.
- Clippy: only older warnings (collapsible ifs in timeline.rs / edit.rs / ffmpeg.rs,
  one `or_insert_with`). The new crates are clean.
- Sample media: `samples/` (Music_Loop.wav and Whoosh.wav there are **test tones/noise**,
  not real audio).

### Using Halos yourself (from a shell)

`python scripts/halos.py <tool> '<json args>'` calls any tool through `halos-mcp` (live if
the app is open, else headless). Examples:
`python scripts/halos.py get_project`,
`python scripts/halos.py snapshot '{}' --png out.png`,
`python scripts/halos.py export_video '{"path":"D:/x/ad.mp4"}'`.
Its JSON output can start with a BOM: strip `\ufeff` before parsing.
`HALOS_MCP=<path to another halos-mcp.exe>` picks a different build.

---

## 3. How to work on it safely

### 3.1 Every change goes through `Edit` + `History`

Model changes are `Edit` values applied via `History` (undo/redo = snapshots that keep
only the clips and frames that changed; the newest is whole). Use `edit_merging(edit, Some(key))` for drags/typing so they're one undo step.

### 3.2 Two places tools run

AI tools run **live** in the open app (`crates/halos-app/src/agent.rs`, on the UI thread,
same undo history) and **headless** in `halos-mcp` (a `Session` on an `.hls` file). Never
depend on the UI being open except in `snapshot` and picture exports.

### 3.3 Restarting the app (do it exactly like this)

A real incident on 2026-12-14: `launch_app` with a `path` on a **live** app calls
`open_project`, which reloaded the file and **threw away the owner's unsaved edits**. Since
then `open_project`/`new_project` refuse while there are unsaved changes (unless
`discard_changes:true`, only when the user says so). Procedure:

1. `get_project` → if `project.unsaved_changes` is **true, stop and ask the owner** to save
   (or ask permission to `save_project`). Never batch `launch_app` with this check.
2. Stop only the `halos.exe` you mean to restart (by its process id).
3. Delete `%TEMP%\halos-agent.json` (stale bridge file).
4. Build: `python scripts/build.py`.
5. Call `get_project` once (it should now say `"mode":"headless"`), then
   `launch_app {"path":"C:\\path\\to\\halos-forge\\ad\\HalosAd.hls"}`.

### 3.4 Verifying

- `snapshot` shows the picture (not the panels). Panels/UI can only be seen via a
  screenshot of the owner's screen (PowerShell + System.Drawing); computer-use couldn't
  target "halos" as an app.
- egui UI can be tested headless: `ctx.run_ui(RawInput{..}, |ui| ...)` then
  `out.textures_delta.clear()` (or epaint panics). canvas.rs and export_page.rs do this.
- Exports: `ffprobe`, contact sheets (`ffmpeg ... tile=5x4`), spectrograms
  (`showspectrumpic`) for audio, `ebur128` for loudness.

---

## 4. Rule 1: every feature must be usable by AI

From `AGENTS.md`: a feature isn't finished until an AI can use it.

1. Reach it from `crates/halos-agent/src/tools.rs`: a new tool in `list()` + `call()`, or
   an extended one. The description is the model's only manual: what it does, units, an
   example.
2. Shared logic lives where both app and tools can use it (halos-core, halos-audio,
   halos-export...). Don't write it twice.
3. Add a test in `tools.rs` that drives it the way an AI would.
4. If it changes what an AI should know up front, update `INSTRUCTIONS` in `tools.rs` and
   the table in `AI.md`.

There are **148 tools** today (list in `AI.md`).

---

## 5. Architecture

### 5.1 Tech stack

| Concern | Choice |
|---|---|
| UI | eframe / **egui 0.38**, **wgpu** backend (DX12 only on Windows) |
| Docking | egui_dock 0.23 |
| Icons | egui-phosphor 0.15 (`egui_phosphor::regular as icon`) |
| File dialogs | rfd |
| Project files | **`.hls`**: RON project + all media packed in one file (old `.halos` still opens) |
| Decode/encode | `ffmpeg`/`ffprobe` subprocesses |
| Sound output | **cpal 0.15** (WASAPI) |
| Images | `image` crate; rayon for CPU work |
| Time | rational frame rates, `Frame` = i64 |
| AI | MCP over stdio (`halos-mcp`), local TCP bridge to the app |

### 5.2 Crates

```
crates/
  halos-core/     Model, edits/undo, keyframes & curves, shapes/masks, fonts, .hls packing. No UI.
  halos-media/    ffmpeg discovery, probe, decode to RGBA, packed-media input, motion analysis, smooth slow motion (`smooth.rs`)
  halos-effects/  Effect & transition catalog + CPU reference implementations
  halos-audio/    Video edit: what is heard when (plan), block decode cache, mixer, cpal output (feature "output").
                  Audio Edit: the whole sound engine (see §6, Audio Edit)
  halos-encore/   Halos Encore: what all AI models share (whose turn it is, a process each, downloads)
  halos-normals/  Advance Lighting's AI maps (part of Encore)
  halos-roto/     The Rotoscope's engine (part of Encore)
  halos-voice/    The Advance Voice Changer's engine (part of Encore)
  halos-scratch/  Where tests keep their files; removes them (tests only)
  halos-export/   Export formats/settings/presets, FFmpeg command per format, audio-only export
  halos-agent/    AI tool layer (tools.rs), Session (headless), bridge, halos-mcp binary
  halos-app/      The egui app, binary "halos"
  halos-render/   GPU effects: color, crop, blend, effects, transitions (`fx.wgsl`), tested against the CPU reference
  halos-anim/     STUB
```

### 5.3 halos-core (`crates/halos-core/src/`)

- **`model.rs`**: `Project` (kind, media pool, user folders, sequences), `Sequence` (size,
  rate, tracks, in/out, markers), `Track` (Video/Audio, locked/enabled/solo, color),
  `Clip` (start, duration, source_in, speed, reverse, transform (keyframeable pos/scale/
  rotation/opacity), crop, color correction, blend, effects, masks, transitions, `link` for
  A/V pairs, `volume_db` + `gain_keys` for audio). `ClipSource`: `Media(id)`,
  `Title{text, style}`, `Color{rgba}`, `Shape{kind, style}`,
  `Adjustment`. `Clip.freeze` holds one source frame.
  - `TitleStyle`: font (family name or font-file path), size, color, bold, italic, align,
    outline, **background box** (`background`, `background_color`, `background_fill`
    Solid/Linear/Radial/Media, `background_color2`, `background_angle`,
    `background_media`, `background_radius`, `background_padding`), in/out animation
    (`anim_in`/`anim_out`: fade, slide, pop, typewriter, roll; `anim_frames`). The legacy
    `shadow*` fields are only read from old files: `Project::upgrade()` (run by `from_ron`)
    turns them into a Drop Shadow effect (`Clip::upgrade_title_shadow`).
  - `TitleStyle::background_shape(w,h)` / `set_background_fill()` map the title box to a
    `ShapeStyle`, so the box is drawn and edited exactly like a shape fill.
  - `DROP_SHADOW` effect id and its params: Distance px, Angle °, Radius px, Intensity %,
    Red, Green, Blue.
- **`edit.rs`**: `Edit` enum + `History`.
- **`anim.rs`**: `Param` (value + keyframes, times relative to clip start) and curves
  (linear, ease, overshoot, bounce, bezier handles, extra anchors).
- **`shape.rs`**: `BezierPath`, `AnimPath` (keyframed path morph), `Mask` (path, invert,
  feather, fill/stroke looks), `ShapeKind`, `ShapeStyle` (size, `FillKind` fill:
  solid/linear/radial/media picture, feather, invert, stroke, corners, sides),
  `shape_outline` (incl. Shape Morph effect), triangulation.
- **`ops.rs`**: clipboard copy/paste/duplicate, paste look, speed with ripple, freeze frame,
  adjustment layers, transitions (one per cut, kept on the later clip's `trans_in`; read them
  with `Track::transitions()`). Shared by the app and the AI tools.
- **`subtitles.rs`**: SRT/VTT parse, import to a title track, export SRT.
- **`fonts.rs`**: curated table of ~31 Windows font families → files (regular/bold/italic),
  `face_file`, `installed()`, `check()`.
- **`pack.rs`**: the `.hls` container (header, project RON, packed media; recovery scan).
- `folders.rs` (user folder paths), `time.rs`, `demo.rs` (unused).

### 5.4 halos-app (`crates/halos-app/src/`)

- `main.rs` window + wgpu setup; `gpu.rs` picks the GPU driving the main screen (DXGI).
- **`app.rs`**: `Editor` (state shared by panels: project, selection, playhead, history,
  status, canvas tool state, export state and Export-page settings), `HalosApp` (dock,
  workspaces, menus, shortcuts, **`advance_playback`** with the sound-card clock, audio
  `Player`), `Workspace` enum, `ExportRequest`.
- **`compositor.rs`**: draws a frame through `halos-render` when any clip on screen needs it
  (color, crop, blend, effects, transitions, adjustment layers); plain frames skip it. The
  result is cached until something changes; GPU memory is freed when idle.
- `editing.rs`: editing commands behind menus and shortcuts. `autosave.rs`: a copy of unsaved
  work every 90 s in `%APPDATA%\Halos\autosave`, offered as Recover at the next start.
- `keymap.rs` rebindable `Action`s (Ctrl+M = Export…, Space play, V/G/Q/T Tray tools...).
- `timeline.rs`: tracks, clips, drag/trim/cut, linked A/V, drops of media **and effects**.
  A clip's keyframe diamonds, and those in its mask rows, are dragged in time (`Drag::Key`,
  `Clip::move_keys`; AI: `move_keyframe`): all values keyed at that time go together.
- `preview.rs`: real video/image frames for the monitor (one background decoder, sized to
  display, capped textures). `thumbs.rs`: media thumbnails + hover previews.
- **`export.rs`**: renders each frame offscreen with the same `canvas::paint_frame`,
  reads it back, pipes to FFmpeg (args from halos-export); audio-only formats skip
  rendering. A frame is captured only when settled (`ed.frames.settled()` and
  `theme::fonts_settled`).
- `theme.rs`: colors, logo, and **lazy title fonts** (`title_family`: loads a face on first
  use via `ctx.set_fonts`, usable from the next frame).
- `agent.rs`: live AI tools (snapshot and export_video are handled here specially).
- `panels/`: `media.rs`, `browser.rs` (Effects/Transitions lists; **drag an effect**),
  `monitor.rs`, **`canvas.rs`** (draws the picture: clips, masks, shapes, titles + box,
  drop shadow; Tray tools; effect drop target), `inspector.rs`, `look.rs` (Inspector: color,
  crop, blend, speed, transitions, volume), `graph.rs` (curve editor),
  **`export_page.rs`**, `shortcuts.rs`, `mod.rs` (placeholder workspaces).

### 5.5 What the picture actually draws today

Drawn: video/image frames, transform (position, scale, rotation, opacity, keyframed),
masks (cut every layer type, feather, invert), shapes (fills incl. gradients and picture
fills, stroke, feather, invert), titles (fonts, bold/italic, outline, box with any fill,
in/out animations), **Drop Shadow** and **Shape Morph** effects.

Through the compositor: color correction, crop, blend modes, adjustment layers, transitions
and every catalog effect except `optical_flow_blur`. Export draws the same picture.

Stored but **not drawn**: stabilization, `optical_flow_blur`.

### 5.6 halos-audio and halos-export

- `halos_audio::audio_parts(seq, media, from, to)` → `AudioPart`s (path, source offset,
  length, delay, volume dB, gain keys, speed): **the one definition of what is heard**,
  used by playback, export and `audio_levels`. `AudioPart::gain_db` matches the FFmpeg
  `volume_filter` curve.
- `cache.rs`: FFmpeg decodes 4-second stereo f32 blocks on one sleeping worker thread;
  LRU-capped at 32 MB; `shared()` cache for app + tools.
- `mix.rs`: `render` (mix into a buffer, collects missing blocks), `needed`, `levels`.
- `output.rs` (feature `output`, app only): `Player` on the default device. The device is
  the clock: `advance_playback` sets the playhead from `Player::time()`; moving the
  playhead while playing seeks. Waits up to 0.5 s for blocks at play/seek so picture and
  sound start together. Stream paused when stopped.
- `halos-export`: `Format` (mp4, mp4_hevc, mov_prores, webm, gif, png_sequence, png, jpg,
  wav, mp3, m4a), `Kind`, `Quality`, `Settings` (format, height, fps, quality, audio,
  audio_kbps), `presets()`, `ffmpeg_args(out, settings, pictures, audio, secs)`,
  `export_audio` (headless), `sequence_pattern`, `failure`.

---

## 6. Work done on 2026-12-14 (this session), in order

### 6.1 Motion-graphics ad for Halos

- Deliverable: **`ad/halos_ad.mp4`** (20 s, 1920×1080, 30 fps, H.264 + AAC), project
  **`ad/HalosAd.hls`** (11 tracks, V1–V9 and A1–A2: titles, logo shapes with Shape Morph, app-screenshot
  card, glows, rings, music on A1, whooshes on A2, fade-out solid). `ad/contact.jpg` is the
  latest contact sheet.
- Built through the MCP (the owner's chosen workflow). Features added along the way:
  `export_video` (Ctrl+M), title in/out animations, real fonts, Drop Shadow rendering.
- Fix: export failed on saved `.hls` projects ("Invalid argument") because packed media
  paths (`hlspack|offset|len|pack|name`) went to FFmpeg raw; now always via
  `halos_media::packed::ffmpeg_input`.

### 6.2 Fonts

Headline changed to **Bahnschrift**, shadow removed. Real font support: `fonts.rs` table,
lazy loading in `theme.rs`, Inspector **Font** dropdown (+ "Font file…") and **B / I**
toggles; tool `list_fonts`; `add_title {font}` validated.

### 6.3 No-shadow rule + live-edit workflow

Owner: text gets no shadow unless asked or low contrast; and don't relaunch/redo for
existing features. Rule added to the MCP INSTRUCTIONS and to memory.

### 6.4 Titles panel removed

The left **Titles** tab was removed (the Tray's Text tool does it). `Tab::Titles` gone.

### 6.5 Shadow became an effect (Drop Shadow)

The Inspector's Shadow checkbox is gone. **Drop Shadow** (Effects list) works on any clip:
**drag it onto a timeline clip or onto the picture** (the target highlights; locked or
audio tracks refuse), or click it to add to the selection. Controls: Distance, Angle,
Radius (softness), Intensity, and one **Color** picker (params 4–6 as R,G,B; catalog
`Kind::Color(channel)`). Old title shadows convert automatically.
Tools: `add_effect {"effect":"drop_shadow","params":[12,135,16,60,0,0,0]}`;
`add_title {shadow:true}` adds that effect.

### 6.6 Unsaved-work guard (after a mistake)

See §3.3. `open_project`/`new_project` refuse over unsaved changes unless
`discard_changes:true`; tested; noted in AI.md and in memory.

### 6.7 Title background box + no text box in the Inspector

- The Inspector Text section no longer has a text field (text is typed on the picture:
  Tray Text tool, or double-click with Select).
- **Background** dropdown: **None / Solid / Linear / Radial / Picture** (no tick box),
  plus Padding and Corners. Drawn by the shape renderer, so it matches shape fills. A
  shape's **Fill** row got the same None-in-dropdown control.
- Tools: `add_title` `background`, `background_fill` (none/solid/linear/radial/media),
  `background_color2`, `background_angle`, `background_media`, `background_radius`.

### 6.8 Audio playback (Halos had no sound before)

Built `halos-audio` (see §5.6). Tool **`audio_levels`** (peak/RMS dBFS over time, works
headless). Tested with a generated tone through FFmpeg, mute, fades, block seams, and the
real sound card's clock (ignored test).

### 6.8b Real music for the ad

`samples/Music_Loop.wav` / `Whoosh.wav` were a test tone and 2 s of static. Composed
replacements in code (free to use): **`ad/Halos_Music.wav`** (`ad/make_music.py`: 120 BPM,
C major Am–F–C–G, drums/bass/pads/arp/melody, hits synced to the ad's moments, mastered
with FFmpeg to about −13 LUFS) and **`ad/Halos_Whoosh.wav`** (`ad/make_whoosh.py`).
In the project: music clip `volume_db -3` with a short fade-in and the end fade; the four
whooshes at −4 dB, moved so their peak (0.45 s in) hits the visual moment (clip starts
f86, f246, f438, f504). Re-exported `ad/halos_ad.mp4` (−16 LUFS, peak −4.4 dBFS). The old
two media items are still in the pool, unused.

### 6.9 The Export page (latest feature)

- **File → Export…** (Ctrl+M) and the top-right **Export** button open the page
  (`panels/export_page.rs`; it replaced the "Coming in Phase 8" placeholder).
- Left: live preview at the playhead with a slider; range Whole sequence / In to Out; for
  pictures, the frame being saved.
- Right card: **Preset** (YouTube 1080p, YouTube 4K, Small file 720p, Master · ProRes,
  Web · WebM, GIF 480p, PNG sequence, Frame · PNG, Audio · MP3, Audio · WAV; "Custom" when
  edited), **Format** (grouped Video / Animation / Picture / Audio), **Picture** (resolution
  keeps the sequence shape, frame rate, quality), **Sound** (include + bitrate), **File**
  (path + folder button, "Replaces the existing file" warning, PNG sequence naming hint),
  a one-line summary, Export button, progress + Cancel, "Saved … / Show in folder" or the
  error.
- AI: `export_video` takes `format` (or from the extension), `height`, `fps`, `quality`,
  `audio`, `audio_kbps`, `from`/`to`, `at` (picture frame). Shared parsing:
  `tools::export_ask` (used by the live app too). Sound-only formats work headless.
- Verified: all 11 formats encode for real in a test; 8 formats exported from the live app
  and checked (ffprobe + looking at frames); the page is drawn in a test for every format.

### 6.10 Brush favorites and brushes of the user's own (2026-12-15)

- `halos-core/src/brushes.rs`: `BrushLibrary` (favorites, `only_favorites`, the user's
  `CustomBrush`es, at most 200), saved to `%APPDATA%\Halos\brushes.ron`, shared by every
  project. A `CustomBrush` starts from a built-in brush (its texture) with its own
  settings, and can have a `BrushTip` (a picture, at most 128 px, stamped along the line;
  `follow`, `spin`). Tip pixels are base64 in the file.
- Engine: `paint::paint_stroke_with` / `Stroke::with_brush` paint with a custom brush;
  `DrawState::custom` names the one in use (`use_custom` / `use_brush`).
- App: the Brush button's list (`panels/brush_list.rs`): All / Favorites chips, a star on
  every brush, a pencil on the user's own, New brush tile at the end. The editor
  (`panels/brush_editor.rs`, a modal): name, base brush, tip picture (PNG), hardness or
  turn/spin, min size, opacity low/high, spacing, scatter, grain, builds up, with a live
  sample stroke; Create/Save picks the brush, Delete asks twice.
- AI: `get_brushes`, `save_brush`, `delete_brush`, `set_favorite_brush`; own brushes by
  name in `set_draw_tool` and `draw` (see AI.md). Test:
  `an_agent_can_make_use_and_delete_its_own_brush`.

### 6.11 Animation layers: reorder, alpha lock, clip, groups (2026-12-15)

- Core (`drawing.rs`): `DrawLayer.alpha_lock`, `.clip`, `.group`; `Drawing.groups`
  (`LayerGroup`: name, visible, parent; nested). A group's layers stay next to each other
  in `layers` (checked by `problem`). `rows()` is the card's tree; `move_item` (drag),
  `step_item` (one step), `group_items`, `ungroup`, `remove_group`, `shows` (group-aware
  visibility, used by the app picture, thumbs and `render_frame`), `clip_base`,
  `paint_limit`. A layer carries the clipped layers resting on it when it moves or is
  grouped (`carried`), so a clip never breaks by accident.
- Engine (`paint.rs`): `PaintLimit`. Strokes take it with `Stroke::with_limit` /
  `paint_stroke_in` (each dab's coverage is scaled by where paint may go; alpha lock then
  restores the old alpha), and one-shot changes (fill, a Vector Pen line on a limited
  layer, which is kept as pixels) use `limit_change`. The eraser doesn't cut vector lines
  on a limited layer. Limits are enforced while painting, not when drawing the picture.
- App: Layers card (`panels/animation.rs`) rows drag up/down (an accent line shows where
  it lands; dropping joins the group of the row below), checkerboard = alpha lock, down
  arrow = clip (the clipped layer is indented with an elbow arrow, like a sub layer),
  Ctrl+click picks several rows, Ctrl+G (`Action::GroupLayers`, editable in shortcuts)
  groups them, or ungroups one picked group. Group rows fold (UI state only), hide and
  have Rename / Ungroup / Delete Group.
- AI: `update_layer` (`alpha_lock`, `clip`, `above`, `into`, groups too), `remove_layer`
  (groups too), `group_layers`; `get_animation` lists `groups` and per layer
  `alpha_lock`, `clip`/`clips_to`, `group`. Tests: `layers_group_nest_ungroup_and_move`,
  `a_clipped_layer_paints_only_over_the_layer_below_and_alpha_lock_over_itself`,
  `an_agent_can_reorder_group_and_clip_layers`,
  `ctrl_g_groups_ungroups_and_regroups_and_the_card_draws`.
- Not done: no group opacity, and a layer can't be dropped as the last item of a group
  by dragging (drop it above that group's last layer, or use `into`).

### 6.12 Real sound waveforms (2026-12-15)

- `halos_media::decode::waveform` streams FFmpeg's output (only the peaks are kept)
  and reads the channels as they are, taking the loudest: FFmpeg's `-ac 1`/`-ac 2`
  remix moves the level by 3 dB.
- App: `waves.rs` (`Editor.waves`) reads a media file's peaks (100/s) on one worker
  thread the first time a clip of it is drawn, keeps the last 64 files, and repaints
  once when done. `timeline::draw_waveform` draws them (speed, reverse and trims
  followed via `Clip::source_time`), for the Animation sound bar and the timeline's
  audio clips alike; until the peaks arrive it draws a flat middle line. The old
  made-up placeholder wave is gone.
- AI: `audio_levels` `animation:true` (one level per animation frame, with the drawing
  `frame`). Test: `an_agent_reads_the_animation_sound_per_frame`.

### 6.13 Animation as a drawing app, Procreate style (2026-12-24)

- **What's new**: selections (automatic, freehand, rectangle, ellipse; add, remove,
  intersect, invert, feather), Transform (freeform, uniform, distort, warp, flip, fit,
  snap), 22 adjustments with live preview, Liquify, Clone, 26 layer blend modes, reference
  and still layers, merge / flatten / duplicate, ColorDrop with gap closing, QuickShape
  (hold at the end of a stroke), drawing guides with assist and symmetry, crop / resize /
  flip / turn the canvas, text and pictures as paint, copy and paste (also with other
  programs), Reference window, color panel (disc, classic, harmony, value, palettes) and a folding Colors card under
  Layers (recent colors kept across projects, palettes), 12
  ready-made brushes, PNG and PSD of a frame, turned and mirrored view, finger gestures,
  Loop / Ping-Pong / Once, frames reordered by dragging, `ProjectKind::Drawing`.
- **Core**: `compose.rs` (blending per tile), `selection.rs`, `warp.rs`, `transform.rs`,
  `quickshape.rs`, `guides.rs`, `psd.rs`, `canvas_ops.rs`. **Agent**: `adjust.rs` and
  `text.rs` (shared with the app), `canvas_tools.rs` (16 tools, see AI.md).
- **App**, in `panels/`: `animation.rs` (layout, Layers card, frame bar, `run` for
  shortcuts), `anim_paint.rs` (drawing the canvas; `Page` maps canvas and screen for a
  turned view), `anim_input.rs` (pointer and touch, one `Drag` at a time), `anim_tasks.rs`
  (top-left bar, options over the Tray, `Task`: adjusting, crop, text, guide),
  `anim_color.rs`, `anim_tests.rs` (drives the whole workspace with pointer and keys).
- **Shortcuts** have a `Place` (`keymap.rs`): V is Transform here and Selection in the
  video edit; only shortcuts that work in the same place conflict.
- **Pen pressure** is on or off per brush (`paint::Pressure`, saved in `BrushLibrary::pressure`
  under `DrawState::pressure_key`; a button in the Tray's options). On: a brush that hardly
  reacts gets down to 20% size (`Feel::reacts`, `PRESSED_SIZE`). Off: every point counts as
  full pressure. Not set: as the brush was made. The brush list's samples follow it.
- **Pressure settings** (`paint::Press`, kept per brush in `BrushLibrary::press`): turning
  pressure on opens three sliders over the button (`animation::press_panel`): Sensitivity (the
  curve, `Press::curve`), Size and Opacity (how much thinner and paler a light touch is). The
  button beside it has three lines whose knobs stand where the sliders do. The panel stays open
  while drawing, to try it out. Pixel art keeps its own (`PixelPen::press`). A Vector Pen line
  keeps only its points, so `Pressure::force` puts its thinnest into their pressure. The pen's
  own pressure is evened out first (`paint::EvenPressure`).
- **Edges**: a round dab fades over at least one pixel, across its true outline, so a sharp
  brush is sharp at any size (ink, hard pen, marker, eraser); under a pixel wide a line gets
  paler. The third slider on the left is Edge (`BrushLibrary::edges`, `Stroke::with_edge`;
  only for brushes with a plain round edge, `paint::edge_made`). Tip pictures are shrunk in
  halves for small brushes (`paint::shrunk`).
- **Audio Edit** is a complete audio editor with its own project part (`Project::sound`, a
  `SoundEdit`; times in seconds), its own undo steps and its own player. Every control works
  and every one has an AI tool. Shortcuts there stop at `audio::run`, so they never touch the
  video edit.
  - **Model**: `halos-core/src/sound.rs` (tracks, sounds, takes, lines, groups, words, marks and
    every edit on them), `sound_fx.rs` (the 45 effects, their controls and presets),
    `sound_text.rs`.
  - **Engine**: `halos-audio`. `pcm.rs` keeps each file as 48 kHz samples in
    `%LOCALAPPDATA%\Halos\Sound` (16 GB at most, oldest go first; safe with several Halos
    running). `derive.rs` works out what is slow once and keeps it (voice cleaning, stretching,
    frozen tracks); `studio.rs` is what plays and saves; `player.rs` the device (closed when
    nothing plays); `repair.rs` and `voice.rs` the voice; `fx.rs` effects; `pitch.rs`,
    `spectrum.rs`, `measure.rs`, `split.rs`, `synth.rs` (sounds from words), `speech.rs`
    (Windows voices and recognizer, or Whisper through FFmpeg once the user downloads a model),
    `plugins.rs` (VST3 and CLAP, each looked at in its own process first: `--check-plugin`),
    `record.rs`, `save.rs`.
  - **Jobs** (`deeds.rs`, `Deed`): everything that listens first and changes the edit after
    (match loudness, remove silence, split, takes, line up, to the beat...). The app and the AI
    tools call the same ones, on a thread; the change is one undo step.
  - **AI tools**: `halos-agent/src/sound_tools.rs`. Slow ones answer `Answer::Later`; the live
    app runs them on a thread (`agent.rs`, `Working`), so it never stops. Recording from the
    microphone is left to the user on purpose.
  - Gotcha: Windows speech is reached through `os::ready` only. It holds COM open for as long
    as Halos runs; without that a thread ending elsewhere unloads it and the next use crashes.
  - Known limits: a voice taken out of music isn't perfectly clean (no model; the window says
    so), and "Another Language" speaks lines the user (or an AI) translates.
  - Tests: `cargo test -p halos-audio` makes its own sounds; `HALOS_SPEECH=file.wav` runs the
    voice tests on a real recording. Page: `audio_tests.rs`. Long use: `soak_sound`.
  In `panels/`:
  - `audio_voice.rs`: **the Voice card, the page's main feature** (owner's wish: noise,
    quality and the sound of a voice must be very easy). "Fix My Voice", Before / After,
    then three dropdowns (Remove Noise, Quality, Sounds Like), each with its finer controls
    folded under it, one at a time (`Page::voice_part`). State: `sound::Voice` per track. It is the first thing open, and the Voice button at the top goes to it.
  - `audio_panels.rs`: the bottom panel's tabs (`Panel`): Mixer, Text (cut words), Takes
    (comping), Pitch, Markers (markers, chapters, regions), Measure, Library, History.
  - `audio_windows.rs`: Save Sound, Many Files at Once, Text to Voice, Remove Silence, Split,
    Recording, Script, Plug-ins (`Window`), and the video's Picture.
  - `audio.rs`: the page, ruler, Tray and each tool's options over it (`Over`);
    `audio_lanes.rs`: tracks and sounds; `audio_look.rs`: waves and pictures by pitch;
    `audio_side.rs`: the card, menus, mixer and effect editors; `audio_act.rs`: what each menu
    item does; `audio_desk.rs`: `Page` with the engine, jobs, playing, recording and steps.
  - **Keep it calm** (owner's wish: tidy, not intimidating, no tool cut): plain text
    dropdowns (`audio_voice::list`), not grids of boxes or tags; what few people need goes in a
    submenu (`audio_side::group`), a `More` fold (`audio_voice::more`) or the eye menu.
  - Left out on purpose: MIDI, instruments and surround sound.
  - See every screen: the `audio_pictures` test in `app_pictures.rs`.
- **Dropping on the timeline**: while a transition is dragged, `draw_transition_spots`
  (`timeline.rs`) shows a + at every free start, cut and free end; it is hidden otherwise. An
  AI does the same with `set_transition` (`edge` in or out). Read drops with
  `browser::dropped::<T>`, never `dnd_release_payload` twice in a row: egui throws the payload
  away when asked for the wrong type (effects, transitions and folders couldn't be dropped).
- **Look** (`theme.rs`, the only place for colors): neutral grays (no tint, to judge
  pictures by), `ON` (warm white with `ON_INK` on it) for a tool or switch that is on,
  `ACCENT_SOFT` for a picked row, and the logo's red `ACCENT` only for the playhead, the
  main button, keyframes and handles on the picture. No purple: the owner doesn't want an
  "AI look". The font is the system's Segoe UI. See every workspace without opening a
  window: `app_pictures.rs` (its top comment says how).
- Graphics memory is reserved in small blocks (`MemoryHints::MemoryUsage` in `main.rs`).
- The Tray hides with a button at the top left (`DrawState::tray_open`).
- Transform keeps the lifted original and one `Reshape`, so repeated changes don't blur.
  Adjustment previews run on a worker thread. Nothing repaints while idle.
- Undo steps of a drawing together hold at most 256 MB of pixels (`History::MAX_BYTES`),
  so big canvases keep fewer steps (never under 10).
- `Edit::Batch` skips parts that change nothing, and fails only if none does anything.
- To look at the workspace without a window: `HALOS_TEST_PNG=folder HALOS_TEST_HLS=file.hls
  cargo test -p halos-app pictures -- --ignored` draws every menu and panel to PNGs.
- Left out: layer masks, time-lapse replay, color dynamics and taper in brushes, PSD import.

---

### 6.14 Characters: 2D drawings that move like 3D (2026-12-30)

The Character button (top left, Animation workspace). A character is its own sequence
(`SeqKind::Character`) whose `Drawing` has a `character` (`halos_core::character::Character`):
frames are pages (one per side), layers are parts, plus bones, keys and poses.

- **Core**, `halos-core/src/character/`: `mod.rs` (the data), `rig.rs` (bones from the pages,
  poses, `reach`, `placed` / `move_joint`), `puppet.rs` (paints a pose on the CPU: turns each
  bone by blending the two nearest drawn sides, and turns a limb gradually along its length,
  so an elbow stays joined when only the forearm turns), `recolor.rs` (one color on every
  page), `motion.rs` (ready-made movements, expressions, lips), `ops.rs` (pages, guide lines,
  `bake` into an animation, the library in `%APPDATA%\Halos\characters`), `sample.rs`.
- **App**, `panels/cast.rs` (menu, Draw | Rig | Animate switch, pages bar, parts, part colors)
  and `panels/cast_pose.rs` (Rig and Animate: ring, arc, joints, cards, timeline). State is
  `Paint::cast`; the screen is `DrawState::stage`. On Draw and Rig the playhead is the page, on
  Animate it is time: use `DrawState::frame_shown`, never `index_at(playhead)`.
- A pose is painted only when it changes, at its size on screen (half size while playing if
  the computer is slow).
- **Use in Video** writes ProRes 4444 with `halos_export::character::film` beside the project.
- **AI**: `halos-agent/src/character_tools.rs`, 14 tools.
- Tests: `character/tests.rs`, `character_tools.rs`, `panels/cast_tests.rs` (`cast_pictures`,
  ignored, saves the screens with `HALOS_TEST_PNG=folder`).
- egui keeps one popup open at a time: no dropdown inside a popup menu.
- Not done: automatic in-between frames for ordinary drawings, camera depth, lighting.

### 6.15 Advance Lighting (2027-01-01)

An effect (`advance_lighting`, Effects list, Stylize) that puts a movable light on a clip,
after the Relight feature of the EzFrames After Effects plug-in.

- **One definition**: `halos-effects/src/light.rs`: the settings' places (`light::p`), the
  CPU version (`relight`) that the shader is tested against, and what each quality needs
  (`Quality`, `gpus()` through DXGI, `availability`).
- **The surface** (which way each pixel faces) comes from the picture itself: the outline,
  blurred by Roundness, swells like a pillow, and brighter parts stand out (Detail). That is
  **Standard**: two blurs and one pass (`Fx::light`, operation 60 in `fx.wgsl`), so it runs on
  integrated graphics. Best on cut-out characters, titles and shapes; on a full-frame video it
  is a spotlight with a little relief, not true shape.
- **Normal map**: the effect's text is the id of a project picture or video
  (`halos_core::light_map`). The compositor draws it with a twin of the clip (`Job::light_map`),
  so it is placed, timed and masked like the clip. Inspector: the Normal map list.
- **High and Detailed** use a normal map made by an AI model, **Metric3D v2** (small / large, half
  precision, ONNX). Crate `halos-normals`:
  - `install.rs` downloads the model (76 / 825 MB, huggingface.co/onnx-community) and what runs it
    (ONNX Runtime 1.24.4 and DirectML 1.15.4, 15 MB: only the two DLLs are taken out of their NuGet
    packages, by byte range) to `%LOCALAPPDATA%/Halos/Lighting`. Every file is pinned by SHA-256.
    Only when the user says so: the Inspector's button names the size, the AI tool needs
    `download:true`.
  - `make.rs` starts Halos once more with `--make-normals <job>` (both `halos` and `halos-mcp`
    answer it), so a driver that gives up or a full card never takes the editor along. Keep it at
    **normal priority**: below normal it was several times slower the one time it was tried. Maps are kept in `Lighting/Maps`, named
    after the source, part and quality; a video's map is only as long as the clip's part of it and
    has at most 30 pictures a second. What stands still is calmed between frames (`Steady`).
  - `run.rs` runs the model. Sizes are multiples of 28. Pictures 1064 px on the long side; videos
    560 (High) and 644 (Detailed).
  - Measured on an RTX 2050 (4 GB): 0.7 GB and 0.4 s per video frame for High, 2.7 GB and
    2.7 s (at 784 px; 644 is used and not timed yet) for Detailed; hence 2 / 4 GB of its own memory in `Quality::needs_gb`. On Intel UHD the
    driver resets (device removed), so chips without their own memory must stay excluded, and the
    engine always picks `light::best_gpu()`.
  - The effect's text is then `<media id> <quality> <start seconds>` (`halos_core::LightMap`): the map
    is used only while the effect has that quality, and begins where the clip did in its source, so
    splitting and trimming keep it right. `light_tools::has_map` says when a clip outgrew its map.
  - Licences: MoGe-2 (what EzFrames uses) turned non-commercial, so it was ruled out. Metric3D's code is
    BSD-2 and the ONNX files are marked CC0, but its authors ask commercial users to get in touch:
    **clear that up before any commercial use.** The model isn't in the installer; each user downloads it.
- **AI**: `set_light` (see AI.md). Tests: `light::tests`, the render crate's
  `advance_lighting_matches_the_reference_and_follows_the_light`, the compositor's
  `advance_lighting_lights_a_clip_from_the_picture_or_a_normal_map` (also draws the Inspector),
  `an_agent_can_light_a_clip_and_learns_what_this_computer_runs`, `light_tools::tests` and
  `halos-normals`' own. With the model there, by hand: `cargo run -p halos-normals --example map`.
- Not done: dragging the light on the picture (it is set with Light X / Light Y), more than one
  light per effect (add the effect again for another).

### 6.16 Smooth slow motion (2027-01-02)

A slowed clip repeated frames (`canvas.rs` took `source_time(..).floor()`), so it stuttered. The
**Smooth Slow-Mo** effect (`smooth_slowmo`, Effects list, Time) makes the pictures in between.

- **Setting**: one effect with one param (Motion / Blend), read and written through
  `Clip::smooth` / `Clip::set_smooth`. Inspector, Speed: the Smooth list; a clip's menu, Speed:
  Smooth Slow-Mo; or the Effects list. AI: `set_speed` with `smooth`.
- **How** (`halos-media/src/smooth.rs`, on the processor, no AI model or download): dense inverse
  search optical flow both ways on a copy at most 512 px wide, smoothed along edges; carried to
  the moment wanted; both frames are pulled there and mixed, and what only one frame shows comes
  from that one. Detail that stands still (logos, captions) is pinned. Where neither frame can be
  followed (`DOUBT`) it eases into a fade there.
- **Live, nothing prepared**: the preview worker and the export ask `Smoother` for a frame and a
  part (`Want::between`). One pair's motion serves all its in-between pictures; the last 2 pairs
  are kept (1 above 16 MB a frame) and dropped when idle. So there is no progress bar or cache file.
- **Frames are the video's own** (`Clip::between_frames`, `FrameRate::of_video`): 60 fps video at
  50 % in a 30 fps sequence shows its real frames. Repeated frames (24 stored as 30) are skipped.
- **Cuts inside a clip**: when the motion fits badly *and* the picture jumps 2.4 times more than
  just before, the nearer frame shows. Tuned on a fast game trailer; fast action isn't a cut.
- **Cuts of the clip**: `Clip::source_part` keeps the part of a source frame where a slowed clip
  was split or trimmed, so the movement runs on (playback, sound and export).
- **Decoder fix**: after a jump, files with times rounded to 1/1000 s (MKV, WebM) came one frame
  late; `decode.rs` now starts a quarter of a frame early.
- **Measured** (every other frame left out, made again, compared): see `cargo run --release -p
  halos-media --example smooth -- <video> <start s> <frames>`. Higher is
  better. Walking, 1080p, 12 to 24 fps: repeated frame 27.8 dB, fade 30.8, this 38.7. A very fast
  game trailer: 21.6, 23.7, 25.3 (480 px wide). Cost at 1080p on the development PC: about 36 ms
  for each pair of frames and 34 ms for each new picture.
- Limits: very fast or tangled movement (limbs crossing, sprays, big flashes) can warp or fade;
  slower than about 10 % shows it more. Sound isn't touched.

### 6.17 Cuts, transitions and resizing on the picture (2027-01-02)

- **No blink at cuts** (`preview.rs`): each clip has its own picture slot, which was empty when the
  playhead reached it. A clip that carries on from the one before (`Clip::continues`: a split)
  now begins with that one's picture (`Start::from`); any other clip's first picture is made up to
  two seconds ahead on a thread of its own (`Frames::prepare`, only while playing), and if that
  is late the picture before it stays on.
- **Transitions within one file**: both sides shared one FFmpeg and restarted it in turns, every
  frame. Readers now belong to a `stream` (`Decoder::stream_frame`); halves of a split share one.
- **Sound**: clip times are exact (they were rounded to 1/1000 s, up to half a millisecond off at
  each cut), and a transition between two halves of one sound no longer swells.
- **Transitions are things on the timeline**: click one (upper part of the clips) for its Inspector
  panel (type, length, speed, settings), pull its ends, right-click, or Del.
  `Editor::picked_transition`. `Transition::pace` is its speed: steady, smooth, fast start / end.
  The panel says so when a dissolve or wipe can't be seen (both sides show the same moment).
  AI: `set_transition` with `speed`; what is left out stays.
- **Resize on the picture** (`canvas.rs`, `Handle`, `resized`): pull a selected shape's outline or
  corners (Shift keeps proportions); corners scale video, pictures and text. Not for a shape with
  Shape Morph on. AI: `update_clip` with the shape's `style.width` / `height`.

### 6.18 Rotoscope (2027-01-02)

A tool in the Tray (R): draw roughly around somebody, press Track, and the outline fits itself to
them and follows them through the clip. It stays adjustable by hand in every frame.

- **The outline** is `halos_core::roto` and hangs on a mask (`Mask.roto`), so blending, effects,
  export and "Invert" work as for any mask. It is kept **by source frame** (at the sequence's
  rate): cuts, trims, speed and reverse stay in step. `Roto::at(source time)` blends between
  frames by circle.
- **Circles** (`Dot`: id, place, softness). `follow` puts more of them where the shape has detail
  and keeps a circle's id on the same part of the body from frame to frame; `steady` calms what
  shimmers. A correction (`shift`, `soften`, `insert`, `remove`, `redraw`) reaches neighboring
  frames, less and less, and marks the frame `hand`: following again never overwrites those.
- **The engine** is the crate `halos-roto`: EfficientTAM-Ti at 512 px (Apache 2.0, five ONNX
  graphs, 77 MB from huggingface.co/egordm) on ONNX Runtime, **processor only** with 4 threads
  (more were slower; DirectML gave empty masks). `edge.rs` moves the coarse mask to the true edge
  in the picture; `track.rs` holds the memory (5 pictures); `install.rs` has the pinned files
  (`%LOCALAPPDATA%/Halos/Rotoscope`; the runtime is shared with Advance Lighting). It downloads
  only when the user says so: with the download line (6.19), the AI tool needs `download:true`.
- It runs as a **program of its own** (`--follow-outline <job>`, answered by `halos` and
  `halos-mcp`), one line per picture, so memory is given back and a crash can't take the editor.
- **In the app**: `panels/roto.rs` (drawing, circles, bar, progress window, Inspector section).
  While the tool is in hand the whole picture is shown, dimmed outside. The work goes through
  `roto_tools::begin`, the same as the AI tool.
- Limits: softness is per circle, not hair by hair; about half a second to a second per frame (0.64 s measured on an i5-12450H).
- By hand: `cargo run -p halos-roto --example try <job json> <folder>` draws what it finds.

### 6.19 Halos Encore and the Advance Voice Changer (2027-01-02)

**Halos Encore** is the name of all AI models in Halos together (the **Encore** button in the top
menu). Each stays a model of its own (`halos_encore::Part`): voice changer, rotoscope, lighting
high and detailed, speech to text (English, 99 languages). The rules are in `halos-encore`:

- **One awake, one at a time**, also over several Halos windows and `halos-mcp`: `turn()` holds a
  locked file in `%LOCALAPPDATA%\Halos\Encore`; Windows lets go of it even after a crash.
  Another model waits for its turn and says so (`waiting()`). `active()`: which one works.
- **Each is a process of its own** (`talk`, or FFmpeg for speech to text) in a Windows job
  (`Held`): it ends with its work, when it is stopped, and when Halos ends. Then all its memory,
  also the card's, is free.
- **Nobody should think a tool works before its model is there**: until then the tool shows
  `encore::offer(ui, part, "Download …")` in the place of its controls: the name, the size and a
  round download button, which turns into progress. The tool's own buttons never download.
  `encore::left(part)` looks at the disk once a second. The downloads themselves are in
  `encore_tools::Getting` / `state()`, so every panel, the window and the AI tool `encore` show the
  same one; `fetch_all` gets one at a time, as models share files. In tests the button does
  nothing (one of them clicks everywhere) unless `HALOS_GET_HERE` is set.
- **A new model**: show `offer` in its tool, add a `Part`, go through `talk` (or `turn` + `Held`), and add it to
  `halos-agent/src/encore_tools.rs`, which the window and the AI tool `encore` both use.
- Not part of it: the small noise remover (`nnnoiseless`), a live effect inside the mixer.

**Advance Voice Changer** (Voice card in Audio Edit; AI: `sound_change_voice`): speech to speech.

- **Engine** (`halos-voice`): ContentVec hears what is said, SwiftF0 the melody, RVC v2 (the
  pretrained `f0G48k`, 48 kHz) says it as somebody else, and the loudness of the original goes back
  on top. All MIT; 281 MB to download. ONNX graphs without weights (`models/*.onnx`, built in) point
  into the original `.pth` and `.bin` by offset: nothing is unpickled, converted or hosted again.
  They are made by `scripts/encore/voice_graphs.py`, which also checks them against PyTorch.
- **Voices** (`voices.rs`): ten, each a mixture of two or three of the model's 108 speakers, so
  none is a real person. Picked by measuring (`examples/survey.rs`), not by ear: a speech
  recognizer understands 88-97 % of the words, as of the recordings (the smallest speakers of the
  model mumble: 40-60 %). Every recording of
  a track counts as one person and moves to where the voice speaks; "Keep the Melody" for singing.
- **In the edit** (`deeds::change_voice`): only what is heard is worked on. The new file keeps the
  times of the recording, so trims, words and repairs fit, and becomes a take ("As Maya"). Another
  voice is always made from the recording. Files are in `Music\Halos\Voices`; the same wish again
  uses the same file.
- **Measured** (RTX 2050): awake in 3 s, then about 6x as fast as the speech; about as long as the
  speech on the processor, which is also used when a card has under 1.9 GB or fails. Pitch is
  within 20 cents. A recording is mirrored at its ends: silence there made quiet parts unclear.
- **Limits**: one speaker per recording, without music or much noise. The voice of a particular
  person can't be copied, on purpose.

### 6.20 Optical Flare (2027-01-02)

An effect (`optical_flare`, Effects list, Stylize): a light in front of the lens, with glow, rays,
streak, halo ring and ghosts. Works on any clip and on an adjustment layer.

- **One definition**: `halos-effects/src/flare.rs`: the settings' places (`flare::p`), the looks
  (`LOOKS`, our own designs), `setup` (the numbers worked out once per picture) and the CPU version
  (`add`) that the shader is tested against. The shader is operation 61 in `fx.wgsl`, one pass, no
  picture files.
- **Looks are not stored**: `look_of` recognises one from the settings, else it is "Custom". A look
  leaves the place, brightness, rotation and flicker alone.
- **Sizes** are parts of half the frame's diagonal, so every preview quality shows the same flare.
  Lines never get thinner than a pixel, they get fainter. X/Y are percent across the clip's box;
  the ghosts lie on the line through the middle of the frame.
- **It only adds light** (like Screen) and leaves alpha alone, so it also shines past a clip's
  outline onto what is below. Flicker comes from the clip's time, so export repeats it exactly.
- **App**: `panels/flare.rs` (controls; Parts and More are folded), `panels/canvas.rs`
  (`CanvasDrag::MoveFlare`: drag the ring on the picture with the Select tool).
- **AI**: `set_flare` (`halos-agent/src/flare_tools.rs`).
- To look at every look: `flare_pictures` in `app_pictures.rs` (ignored test).

## 7. Earlier history (before 2026-12-14), short

Foundations: workspace + crates per PLAN.md; dark docked shell; core editing (add, move,
trim, razor, delete, ripple, snapping, zoom, undo/redo, save/load); effects catalog; ffmpeg
probe/decode; rebindable shortcuts.

Owner requests, in order: user-made media folders; keep wgpu; hand cursor while dragging;
real thumbnails + hover video previews; no demo project; workspace buttons on the right;
track header menu (rename, add above/below, delete); no default audio tracks; **video with
sound → linked audio clip** (Alt+click picks one side, Link/Unlink); track colors; folder
tree tweaks; fullscreen monitor (auto-hiding controls); Color workspace removed;
icon-only workspace buttons with a 10% bounce; **New Project dialog** (kind, size incl.
custom, rate); opens maximized; Converter and Compressor placeholders; floating panels can
be put back; **GPU fix** (render on the GPU driving the screen, Intel UHD vs RTX 2050);
**DX12 only** (Intel Vulkan driver crashed); tabs renamed (Timeline, Sequence);
**picture tools** (Tray: Select, Pen masks with keyframed paths, Shapes, Text, Solid color);
`.hls` single-file projects; the AI tool layer and `halos-mcp`; graph editor for curves;
real video frames in the monitor.

Dock notes: `egui_dock` with highlighted drop areas; `TAB_GROUPS`, `put_back`,
`put_back_all` in app.rs; the Timeline tab draws the Tray in its own tab-bar row.

### 5.7 Image workspace (photo editing, painting, pixel art)

The Animation workspace's canvas with one picture (`SeqKind::Image`, own undo). Brushes,
pen pressure, layers, selections, transform, adjustments and text are the same code.
- **Start page** (`panels/image.rs`): Open a Picture (or drop/paste one), New Canvas, Pixel
  Art. New... in the wrench menu shows it again. `canvas_ops::begin` is one undo step.
- **Edit | Paint | Pixel Art** switch at the top, icons only (`DrawState.painting`,
  `Drawing.pixel_art`). Pixel art is a canvas (sequence) of its own, with its own size and
  undo (`Project::ensure_canvas`); its size menu is beside the switch.
  The owner wants photo editing first, like Photoshop: an opened picture starts in Edit.
- **Edit** (`panels/photo.rs`): a docked column on the right (adjustments, quick fixes,
  layers) and its own Tray. An **adjustment layer** is a `DrawLayer` with `adjust`
  (`Tones`), over everything below it or, clipped, only its base. A **mask** is a cel under
  `DrawLayer.mask`: its alpha is how much is hidden, so every brush works on it.
  `compose_tile` puts it all together, tile by tile, in parallel. Healing (`heal.rs`,
  PatchMatch) and finding the subject (`cutout.rs`, color and shape, no AI model) run on a
  thread. Pictures: `cargo test -p halos-app photo_pictures -- --ignored` with `HALOS_PHOTO`.
- **Pen** (`panels/pen.rs`, `halos_core::pen`, key P) in Edit and Paint, like the video
  edit's: the path lives in `Paint` until it's filled, outlined, selected or made a mask.
- Make Pixel Art (`pixel::from_picture`) puts a picture on the pixel art canvas. Each mode has its own Tray.
- **Pixel art** (`halos_core::pixel`): the pixel pen is a mode of `paint::Stroke`
  (`with_pixels`), so symmetry, limits, pressure and undo work. Pixel-perfect lines,
  Shift+click lines, shading, dither, tile mode, exact fill, sharp zoom, pixel lines from
  8x, outline, fewer colors.
- **Shapes and Gradient** also work when painting. **Save Picture** (`halos_media::save`):
  PNG, JPEG, WebP, PSD; pixel art up to 16x.
- Pictures of the UI: `cargo test -p halos-app image_pictures -- --ignored` with
  `HALOS_TEST_PNG` and its own TEMP and APPDATA.
- Run test programs through `cargo test`. Started directly, the audio plug-in test makes
  rustup try to update the toolchain; set `RUSTUP_AUTO_INSTALL=0` and `RUSTC` then.

---

## 8. Known limits / not done yet

- Stabilization and optical-flow blur are stored but **not drawn** (§5.5). No voice-over
  recording, auto-captions, scopes, nested sequences or proxies.
- Playback: clips at other speeds change pitch (export keeps pitch); no sound while
  scrubbing.
- Export renders at the sequence size, then FFmpeg scales; no 9:16 reframed presets
  (TikTok/Reels) and no render queue. Export settings aren't saved with the project.
- Workspace Converter is a placeholder.
- Image: blurs and other effects aren't adjustment layers (they change the picture itself);
  PSD files get adjustment layers baked into the layers below; removing a background needs
  a subject that stands out; no RAW files; 8 bits per color. A picture can't be dropped on the timeline yet (save it, then
  import it).

## 9. Suggested next steps

1. Auto-captions (FFmpeg `whisper`, needs a model download: ask first), stabilization,
   voice-over recording.
2. Export: reframed vertical presets, remember settings per project, render queue.
3. Converter and Compressor pages on top of halos-export.

## 10. egui 0.38 tips

- `TextEdit::align(Align2)`; `TextEdit::show().response.response`.
- Select all text: `state.cursor.set_char_range(CCursorRange::two(..))` then `state.store`.
- `egui::Id::new` is deprecated: use `Id::unique` / `IdSalt::new`.
- Drag and drop between panels uses payloads: `MediaDrag`, `FolderDrag`, `EffectDrag`
  (`dnd_set_drag_payload` / `dnd_release_payload`).
- **Staying light** (`app_soak.rs`, the whole app off screen on the real GPU): `soak_reopen`,
  `soak_session`, `soak_sound`, `soak_resources`, `soak_undo` count RAM, GPU memory, textures, threads and
  FFmpeg processes, and fail when they grow. Run them after changing decoding, caches, undo or
  project opening, each in its own process with its own TEMP and APPDATA:
  `cargo test -p halos-app soak_reopen -- --ignored --nocapture`.
  Rules they hold: a background thread ends with the project that started it (`impl Drop for
  Frames`); an unused FFmpeg closes after 8 s (each is 100 to 250 MB); full-size pictures stay
  under 96 MB; don't limit FFmpeg's threads (4K decoding gets twice as slow).
- Normal memory for the release build on the owner's laptop: about 300–360 MB; idle CPU
  near zero.
