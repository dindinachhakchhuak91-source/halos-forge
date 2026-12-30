# Halos — Build Plan (Rust)

An all-in-one desktop editor for **video, audio, images and 2D animation**, matching the
mockup: dark UI, Media/Effects/Transitions/Titles browser (left), Program monitor (center),
Inspector/Properties/Effects (right), multi-track timeline (bottom), and top-level workspaces
**Video Edit · Audio Edit · Color · Export** (plus **Image** and **Animate** added later).

---

## 1. Technology choices

| Concern | Choice | Why |
|---|---|---|
| Language / build | Rust (installed: 1.97.1), Cargo workspace | Requested; workspace keeps engine separate from UI |
| UI | **egui + eframe** (wgpu backend), **egui_dock** for panels | Immediate-mode is a good fit for timelines and custom widgets; draws on the same GPU device as the renderer, so the preview needs no copy |
| GPU rendering / effects | **wgpu** + WGSL shaders | Every effect is a shader pass; cross-platform (DX12/Vulkan/Metal) |
| Video/audio decode & encode | **FFmpeg** via `ffmpeg-next` (dynamic link, LGPL build) | Only realistic way to support MP4/MOV/MKV/H.264/H.265/ProRes etc. **Not installed yet** — see §8 |
| Audio playback | `cpal` | Low-latency output on WASAPI/CoreAudio/ALSA |
| Audio resampling / DSP | `rubato`, hand-written DSP (biquad EQ, compressor) | Small, dependency-light |
| Images | `image` crate (PNG/JPG/WebP/TIFF) | Stills and image sequences |
| Text / titles | `cosmic-text` (shaping) + `glyphon` (GPU text) | Proper font shaping, works with wgpu |
| 2D vector shapes | `lyon` (tessellation) → wgpu | Shapes, paths, strokes for titles and animation |
| Project files | `serde` + RON (`.halos` file) | Human-readable, versioned |
| Threads / channels | `crossbeam-channel`, `rayon` | Decode workers, thumbnail/waveform jobs |
| Time | Rational time (`num-rational`), frame-exact | Avoids float drift in cuts |

---

## 2. Workspace layout

```
Editorz/
├─ Cargo.toml                 (workspace)
├─ crates/
│  ├─ halos-core/       project model: Project, Sequence, Track, Clip, Keyframe,
│  │                    Timecode/RationalTime, edit commands + undo/redo
│  ├─ halos-media/      FFmpeg decode, frame cache (LRU), thumbnails, waveforms,
│  │                    proxy generation, media probe (duration/fps/codec)
│  ├─ halos-render/     wgpu compositor: layer stack, blend modes, transform,
│  │                    effect graph execution, transitions, text, shapes
│  ├─ halos-effects/    effect registry: parameter schemas + WGSL shaders
│  │                    (video) and DSP processors (audio)
│  ├─ halos-audio/      mixer, track gain/pan/mute/solo, volume keyframes,
│  │                    cpal output, A/V clock master
│  ├─ halos-anim/       2D animation: shape layers, paths, keyframe curves
│  │                    (bezier easing), parenting, onion skin
│  ├─ halos-export/     render queue, FFmpeg encode (H.264/H.265/ProRes/PNG seq/WAV)
│  └─ halos-app/        egui UI: panels, timeline widget, inspector, workspaces
└─ assets/              icons, fonts, LUTs, default presets
```

Rule: `halos-core` has **no** UI or GPU dependencies, so the model and editing logic are
unit-testable without a window.

---

## 3. Core data model (halos-core)

```
Project
 ├─ media_pool: Vec<MediaItem>        (path, kind, probe info, bins)
 └─ sequences: Vec<Sequence>
      Sequence { fps, resolution, sample_rate, video_tracks, audio_tracks, markers }
        Track { id, kind, name, locked, visible/muted, solo, clips: Vec<Clip> (sorted) }
          Clip {
            media_ref | generator (Title, Shape, Color, Animation),
            timeline_start, source_in, source_out, speed,
            transform: Transform (position, scale, rotation, anchor, opacity),
            effects: Vec<EffectInstance>,
            transition_in / transition_out,
            linked_clip (A/V link)
          }
          EffectInstance { effect_id, enabled, params: Map<name, AnimatableValue> }
          AnimatableValue = Constant(v) | Keyframed(Vec<Keyframe{time, value, easing}>)
```

**Editing = commands.** Every change (add clip, razor, trim, move, change param) is an
`EditCommand` with `apply`/`revert` → unlimited undo/redo and later autosave/crash recovery.

---

## 4. Feature scope

### 4.1 Timeline editing (Video Edit workspace)
- Import (button + drag-drop), bins (Footage/Audio/Images/SFX as in mockup), grid/list view, search
- Drag media onto tracks; V1–Vn video tracks, A1–An audio tracks; add/remove tracks
- Tools (toolbar in mockup): **Select, Ripple, Razor (cut), Slip, Slide**, snapping toggle, link toggle
- Cut at playhead (`C` / `Ctrl+K`), split, delete, **ripple delete**, trim edges, move between tracks
- Lock / hide / mute / solo per track; A/V linked clips
- Playhead scrubbing, zoom slider, J/K/L shuttle, markers, in/out points
- Clip speed (constant), reverse, freeze frame
- Copy/paste clips and attributes (effects)

### 4.2 Video effects (Effects tab — drag onto clip, edit in Inspector, all keyframeable)

**Motion blur (several types):**
1. **Transform motion blur** — samples the clip's own animated transform at N sub-frames
   across a shutter angle (e.g. 180°) and averages them. Real "camera" blur for keyframed motion.
2. **Directional / linear blur** — angle + length, for fake speed streaks.
3. **Radial / zoom blur** — center + strength, blur toward/away from a point.
4. **Rotational / spin blur** — blur around a center by an angle.
5. **Frame-blend / echo blur** — blends neighbouring source frames (good for speed-changed footage).
6. *(Later)* **Optical-flow (pixel motion) blur** — estimates per-pixel motion vectors; most
   expensive, scheduled after the core is stable.

**Basic effects:**
- Transform (position/scale/rotation/anchor/opacity), Crop, Flip, Blend modes
- Blur: Gaussian, Box, Sharpen / Unsharp mask
- Color: Brightness/Contrast, Exposure, Saturation/Vibrance, Hue shift, Temperature/Tint,
  Levels, Curves, Lift/Gamma/Gain wheels, **LUT (.cube)**, Black & White, Invert
- Stylize: Vignette, Glow/Bloom, Film grain/noise, Chromatic aberration, Pixelate/Mosaic,
  Posterize, Edge detect, Drop shadow
- Keying: Chroma key (green/blue), Luma key, Mask (rectangle/ellipse/bezier, feather)
- Distort: Camera shake, Wave/ripple, Lens distortion, Mirror
- Stabilization (later: feature tracking → smoothing → transform)

### 4.3 Transitions (Transitions tab)
Cross dissolve, Dip to black/white, Wipe (directional/clock), Slide/Push, Zoom,
Blur dissolve, Glitch. Implemented as shaders taking two layers + progress.

### 4.4 Titles (Titles tab)
Text layer generator: font, size, color, stroke, shadow, background box, alignment,
per-character animation presets (fade/slide/typewriter). "Title – Episode 1" on V3 in the mockup.

### 4.5 Audio (Audio Edit workspace)
- Waveforms on clips, volume line with keyframes (shown on A2 in the mockup), fades
- Track mixer: gain, pan, mute/solo, meters (peak/RMS)
- Effects: Gain, Fade in/out, Parametric EQ, Compressor, Limiter, Noise gate,
  High/Low-pass, Delay, Reverb, Pitch shift *(later)*, Normalize
- Voice-over recording to a track (cpal input)

### 4.6 Color workspace
Full-size viewer + scopes (Waveform, Vectorscope, Histogram), color wheels, curves, LUTs,
before/after split. Reuses the color effects above.

### 4.7 Image workspace
Open single images as a canvas: crop/rotate/resize, the same color & stylize effects,
layers with blend modes, brush/eraser *(basic)*, export PNG/JPG/WebP. Image docs can be
dropped onto the timeline as clips.
**Built** (see HANDOFF.md, Image workspace): photo editing first (adjustment layers, masks,
healing, background removal), then painting, with pixel art as a main feature; dropping image docs on
the timeline is still to do.

### 4.8 2D animation workspace
- Shape layers (rectangle, ellipse, polygon, star, pen/bezier path), fill/stroke/gradient
- Image/sprite layers, text layers, **parenting** (layer hierarchy), anchor points
- Keyframe every property, **graph editor** with bezier easing, easing presets
- Onion skinning, frame-by-frame drawing layer *(later)*, path-follow animation
- An animation is a **composition** that can be placed on the video timeline as a clip
  (nested sequence), so video and animation share one renderer.

### 4.9 Export
Presets (YouTube 1080p/4K, TikTok vertical, Instagram square), custom codec/bitrate/fps,
H.264/H.265 (MP4), ProRes (MOV), WebM/VP9, GIF, PNG sequence, audio-only WAV/MP3/AAC.
Background render queue with progress; hardware encoders (NVENC/QSV/AMF) when available.

---

## 5. Engine design

### Playback pipeline
```
 Clock (audio-driven) ──► Sequence evaluator (what's at time t?)
                              │
         ┌────────────────────┼────────────────────┐
 Decode workers (FFmpeg)   Generators (text/shape)  Audio mixer (cpal callback)
         │                    │
   Frame cache (GPU textures, LRU, look-ahead)
         │
 Compositor (wgpu): per clip → effects chain → transform → blend into frame
         │
 Program monitor texture ──► egui (same wgpu device, zero copy)
```
- **Audio is the master clock**; video drops/holds frames to stay in sync.
- Decoding runs ahead of the playhead on worker threads; scrubbing seeks to the nearest
  keyframe and decodes forward.
- Preview resolution (Full / ½ / ¼, "50%" dropdown in mockup) controls render size.
- **Proxies**: optional low-res transcodes for 4K/HEVC footage.
- Export uses the **same compositor** at full quality, offline (no frame drops).

### Effect system
Each effect = metadata (name, category, params with type/range/default) + a WGSL shader
(or DSP processor for audio). The Inspector UI is **generated from the param schema**, so
adding an effect never needs new UI code. Multi-pass effects (Gaussian blur, glow, motion
blur sub-frames) declare their passes; the renderer manages intermediate textures.

---

## 6. Phased roadmap

Each phase ends with something runnable.

| # | Phase | Deliverable |
|---|---|---|
| 0 | **Setup** | Workspace, crates, FFmpeg linked, CI-style `cargo test`, dark theme |
| 1 | **UI shell** | Window matching the mockup: menus, workspace tabs, docked panels, empty timeline, inspector — no engine yet |
| 2 | **Media import & preview** | Import video/audio/images, thumbnails, durations, play a single clip in the monitor |
| 3 | **Timeline editing** | Drag clips to tracks, move, trim, **razor cut**, ripple delete, snapping, zoom, undo/redo, save/load project |
| 4 | **Playback engine** | Multi-track compositing, A/V sync, audio playback, scrubbing, J/K/L |
| 5 | **Effects v1** | Effect registry, Inspector with keyframes, Transform/Crop/Opacity, color basics, Gaussian blur, **all motion blur types except optical flow** |
| 6 | **Transitions & titles** | Transitions tab, text layers, title presets |
| 7 | **Audio editing** | Waveforms, volume keyframes, mixer, audio effects, Audio Edit workspace |
| 8 | **Export** | Render queue, presets, FFmpeg encode |
| 9 | **Color workspace** | Scopes, wheels, curves, LUTs |
| 10 | **Image workspace** (done) | Painting, photo editing, pixel art, export |
| 11 | **2D animation** | Shape/text/image layers, parenting, graph editor, compositions on timeline |
| 12 | **Polish & performance** | Proxies, HW decode/encode, optical-flow blur, stabilization, autosave, crash recovery |

Realistic expectation: phases 0–4 give a usable cutter; 5–8 make it a real editor;
9–12 turn it into the all-in-one suite.

---

## 7. Testing strategy
- `halos-core`: unit tests for every edit command (razor, ripple, trim, undo/redo round-trip)
- `halos-render`: golden-image tests (render a frame, compare against reference PNG with tolerance)
- `halos-audio`: DSP tests on synthetic signals (sine in → expected gain/frequency response)
- Manual test project with sample clips checked by running the app

---

## 8. Open decisions / prerequisites
1. **FFmpeg is not installed.** Plan: download the shared LGPL FFmpeg dev build for Windows
   (headers + .lib + .dll), set `FFMPEG_DIR`, ship the DLLs next to the exe. Alternative:
   vcpkg (`vcpkg install ffmpeg:x64-windows`), slower but reproducible.
2. **License**: dynamic-linked LGPL FFmpeg keeps the app closable-source; using GPL parts
   (x264/x265 encoders) would make the distributed app GPL. Hardware encoders avoid this.
3. **UI toolkit**: egui recommended (above). Alternatives — Slint (more "designed" look,
   less flexible custom widgets) or iced. Changing later is expensive, so decide now.
4. **App name**: mockup says *Halos*, folder is *Editorz* — plan uses `halos-*` crates.
