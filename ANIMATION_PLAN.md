# Halos Animation — Plan

A hand-drawn, frame-by-frame animation workspace. It should feel like Procreate: almost no
chrome, a big canvas, a pen that feels right, and power that only appears when you ask for
it. It replaces the "Coming in Phase 11" placeholder behind the **Animation** button.

Status: **plan only, nothing built yet.** Decisions still open are listed in §9.

---

## 1. What it should feel like

- **The canvas is the app.** Everything else is a thin edge around it and can be hidden.
- **One tap away, never a menu away.** Brushes, layers and colors open as small pop-overs
  over the canvas, and close when you start drawing again.
- **Short words, big targets.** Every control is usable with a pen, a finger or a mouse.
- **It never lags the pen.** The stroke appears under the nib on the same frame.
- **Idle costs nothing** (owner rule): no repaint unless the pen moves or the animation
  plays.

---

## 2. The screen

```
┌───────────────────────────────────────────────────────────────────────────┐
│ ◀ Halos   Animation · "Bouncing Ball"             🖌 Brushes  ◧ Layers  ● │  top bar
├──┬────────────────────────────────────────────────────────────────────────┤
│▲ │                                                                        │
│█ │                                                                        │
│█ │  size              (previous frames show in red,                       │
│▼ │                     next frames in green: onion skin)                  │
│  │                                                                        │
│▲ │                         CANVAS                                         │
│█ │  opacity                                                               │
│▼ │                                                                        │
│  │                                                                        │
│↶ │                                                                        │
│↷ │                                                                        │
├──┴────────────────────────────────────────────────────────────────────────┤
│ ▶  12 fps   ◐ Onion  ⟲ Loop   │ [1][2][3][■4][5][6][7]  [+]   │  Settings │  frame strip
└───────────────────────────────────────────────────────────────────────────┘
```

**Top bar (right side): the three things you touch most**

| Button | Opens | Inside |
|---|---|---|
| **Brushes** | Brush library pop-over | Sets (Sketch, Ink, Paint, Airbrush, Texture, Erase) → brushes with a live stroke preview. Tap a brush twice: Brush Studio. |
| **Layers** | Layers pop-over | Layers of the **current frame**: visibility, opacity, blend, alpha lock, clip, merge. |
| **●** (color dot) | Color pop-over | Disc, Classic (square + hue), Harmony, Palettes. History of recent colors. |

Tool icons sit left of these: **Brush, Smudge, Eraser, Fill, Select (lasso), Transform**.
Long-press any tool for its few options.

**Left rail (Procreate-style)**: brush **size** slider, brush **opacity** slider, a small
**eyedropper** square between them, **undo / redo** at the bottom. Can be moved to the right
for left-handed use.

**Frame strip (bottom)**: one thumbnail per frame. Tap = go to frame. Tap the current frame
again = its options: **Hold** (how many frames it lasts), **Duplicate**, **Delete**,
**Background / Foreground** (a frame that stays behind or in front of every frame).
Drag to reorder. **+** adds a frame after the current one. **▶** plays.

**Settings** (strip, right): frames per second, loop / ping-pong / once, onion skin
(how many frames, opacity, colors), canvas size, light table.

**Gestures**: two-finger tap = undo, three-finger tap = redo, pinch = zoom/rotate, touch and
hold = eyedropper, draw and hold = QuickShape (snaps to a clean line, circle, arc).
Palm rejection: touch is ignored while the pen is near the screen.

**Focus**: the Halos panels (Media, Inspector, Timeline) are hidden in this workspace;
the Halos top bar stays so you can switch back to Video Edit.

---

## 3. The drawing engine

### 3.1 What a drawing is (data model, in `halos-core`)

```
Animation (a new project item, like a sequence)
 ├─ size (w, h), fps, loop mode, background color
 ├─ onion: before, after, opacity, colors, on/off
 ├─ background frame?  foreground frame?
 └─ frames: Vec<Frame>
      Frame { id, hold: u32 (1 = on ones, 2 = on twos…), layers: Vec<Layer> }
        Layer { id, name, visible, opacity, blend, alpha_lock, clip, locked,
                tiles: TileMap }   // raster
          TileMap: 256×256 RGBA tiles, only where something is drawn (sparse)
```

- **Raster, like Procreate** (pixels, not vector strokes). This is what makes pencils,
  textures, smudging and painting feel natural.
- **Sparse tiles**: an empty canvas costs almost nothing, and save/undo only touch the
  tiles a stroke changed.
- Saved inside the `.hls` file like media (tiles compressed as PNG/QOI), and appended on
  re-save, so saving a big animation only writes what changed (fits `pack.rs`).

### 3.2 Brush engine (GPU, `halos-anim`, wgpu)

Stamp-based, the same idea as Procreate's brush engine:

- A brush = **shape** (the stamp: round, pencil grain, chalk…) + **grain** (paper texture)
  + **dynamics**.
- Dynamics: size and opacity from **pressure**, **tilt**, **speed**; spacing, jitter,
  scatter, rotation follows stroke or pen, taper at start/end, flow vs. opacity.
- **StreamLine** (smooths shaky lines) and **Stabilization** (lags the line for perfect
  curves), per brush.
- **Smudge** and **wet mixing**: the stamp picks up color under it.
- Each stroke is drawn into its own stroke texture and merged into the layer when the pen
  lifts, so opacity inside one stroke doesn't build up (real "opacity" behavior).
- Everything runs on the GPU in wgpu (keeps the owner's wgpu rule). The canvas is shown
  through an `egui_wgpu` callback, so no copies between CPU and GPU while drawing.
- **One engine for the app and for AI**: headless (`halos-mcp`) uses the same wgpu code on
  an off-screen device (WARP software GPU if no real one), so there's no second copy of
  the brush code.

### 3.3 Drawing tablets and pens

| Level | What | Works with |
|---|---|---|
| 1 (works today) | **Windows Ink pressure.** winit 0.30 already turns pen input into touch events with pressure (checked in its source), and egui passes them on. | Surface Pen, Wacom, Huion, XP-Pen, Galaxy Book, any Windows Ink pen |
| 2 | **Full pen data**: hook the window's `WM_POINTER` messages (Windows API, `GetPointerPenInfoHistory`) for every sample the pen sends (not just one per screen refresh), **tilt**, **rotation**, **eraser end**, **barrel button**, **hover** (brush outline before touching). | Same pens, much smoother fast strokes |
| 3 | **Wintab** fallback (`wintab32.dll`, loaded only if present) for tablets used with Windows Ink switched off. | Older Wacom setups, some pro drivers |
| — | Mouse and touch always work. | Everything |

**Pen settings** (in Settings): pressure curve you can bend, with a test pad; pressure
sensitivity; minimum size/opacity; tablet mode (Auto / Windows Ink / Wintab).

### 3.4 Onion skin, playback, speed

- Onion skin: up to 12 frames each side, fading out; red before / green after (changeable);
  or "true colors". Drawn on the GPU from cached frame pictures, so it's nearly free.
- Each frame's finished picture is cached as a GPU texture (cache capped, owner rule), so
  playback is just showing textures.
- Undo: before a stroke, only its touched tiles are saved. History has a memory cap;
  older steps spill to a temp file instead of growing RAM.

---

## 4. More power (later phases, still simple to use)

- **Lasso select** + **Transform** (move, scale, rotate, flip, warp) on a frame or many frames.
- **Fill** (bucket) with gap closing, so slightly open line art still fills; reference layer.
- **Light table / reference**: a picture or video under the canvas, not part of the drawing.
- **Rotoscope**: import a video; its frames sit under the canvas (FFmpeg, already in Halos).
- **Sound**: an audio track under the frame strip for lip sync (`halos-audio`, already there).
- **Copy / paste frames**, insert in-betweens, reverse a range.
- **Brush import**: `.abr` (Photoshop) brushes; own brush export.
- **Symmetry and perspective guides.**

---

## 5. Getting it out

- **Export**: MP4, GIF, PNG sequence, WebP, transparent MOV/WebM (reuses `halos-export`
  and the Export page).
- **Use in a video**: drag an animation from the Media panel onto the timeline; it plays as
  a clip (new `ClipSource::Animation`), with all the normal transform and effects.

---

## 6. AI can use all of it (Rule 1)

New tools in `crates/halos-agent/src/tools.rs`, each with a test:

| Tool | Does |
|---|---|
| `new_animation` / `get_animation` | create one (size, fps) / list frames, layers, settings |
| `add_frame`, `delete_frame`, `move_frame`, `set_frame` | frame list and holds |
| `draw_stroke` | points `[x, y, pressure]` in canvas pixels, brush name, color, size, layer |
| `erase_stroke`, `fill` | eraser stroke; bucket fill at a point |
| `add_layer`, `update_layer` | layers of a frame |
| `set_onion`, `set_playback` | onion skin and fps/loop |
| `list_brushes` | brush names and what they look like |
| `snapshot` | already exists; gains `frame` and `onion` options |

These run live and headless, like every other Halos tool.

---

## 7. Build order

Each phase ends usable, tested, and with its AI tools.

| # | Phase | You can… |
|---|---|---|
| A1 | **Canvas and frames** — data model, save/load in `.hls`, the workspace screen (rail, frame strip, top bar), GPU canvas, round brush + eraser with pressure (level 1), undo, play, onion skin | draw a simple flipbook with your tablet and play it |
| A2 | **Pen like a pro** — `WM_POINTER` hook (all samples, tilt, eraser end, hover), pressure curve, StreamLine/Stabilization, touch gestures, palm rejection | draw smooth, fast lines; flip the pen to erase |
| A3 | **Brushes** — shape + grain engine, Brush Studio, ~20 built-in brushes, smudge, wet mix, QuickShape | sketch, ink and paint with real textures |
| A4 | **Layers and color** — frame layers, background/foreground frames, blend modes, alpha lock, clipping, color pop-over, eyedropper, fill | color and shade the animation |
| A5 | **Animator tools** — holds, loop modes, lasso + transform, copy/paste frames, light table, rotoscope video, sound track | do real production work |
| A6 | **Out** — export formats, animation as a timeline clip, Wintab fallback, `.abr` import | finish and share, or put it in a video |

---

## 8. Performance budget

- Idle: 0 repaints. Drawing: repaint only the canvas, only while the pen moves.
- Stroke latency: drawn on the same frame the sample arrives.
- Memory: sparse tiles; frame-picture cache and undo history both capped (spill to disk).
- A 1920×1080 animation of 120 frames with 3 layers of line art should stay well under
  1 GB RAM.

---

## 9. Decisions for the owner

1. **Raster (Procreate-like) vs vector (Toon Boom / Animate-like) drawing.** Recommended:
   raster. Vector lines scale without blur but feel less natural and can't do textures
   or smudging well.
2. **Layers inside each frame (Procreate Dreams) vs one layer per frame (Procreate's
   Animation Assist).** Recommended: layers inside each frame, but the UI starts with one
   layer, so beginners never see the difference.
3. **Where to start.** Recommended: A1, then A2 right away, since the pen feel matters
   most.
