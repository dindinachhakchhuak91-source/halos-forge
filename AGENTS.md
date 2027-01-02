# Working on Halos (for AI coding agents)

Halos is a Rust desktop video editor (egui 0.38 + wgpu, egui_dock, FFmpeg run as a
separate process). Read `HANDOFF.md` for the full picture and `AI.md` for the AI tool layer.

## Rule 1: every feature must be usable by AI

The owner's goal is for Halos to be a native workplace for AI models (Claude, OpenAI,
Gemini): they should be able to use every tool and function without any training.
**A feature isn't finished until an AI can use it.** When you add or change a feature:

1. Make it reachable from `crates/halos-agent/src/tools.rs`: give it a new tool (add it
   to `list()` and `call()`), or extend an existing one. Explain it in the tool's
   description, which is the model's only manual: say what it does, its units, and give
   an example.
2. Put shared logic where both the app and the tools can use it, usually `halos-core`
   (for example, `halos_core::shape_outline` draws Shape Morph for the app and any future
   renderer). Don't write it a second time.
3. Add a test in `tools.rs` that drives the feature the way an AI would.
4. If it changes what an AI should know up front, update `INSTRUCTIONS` in `tools.rs`
   and the table in `AI.md`.

Tools run in two places: **live**, in the open app (`crates/halos-app/src/agent.rs`), and
**headless**, in `halos-mcp` (a `Session`). So never depend on the UI being open,
except in `snapshot`.

To use Halos yourself while working: `python scripts/halos.py <tool> '<json args>'`,
for example `python scripts/halos.py get_project` or `python scripts/halos.py snapshot '{}' --png out.png`.

## Owner preferences

- Performance first: keep CPU, GPU and RAM use low. Avoid repainting every frame and
  keep caches capped. Keep wgpu; don't switch to glow/OpenGL.
- UI text is short; the UI should look polished.
- Media folders are made by the user; there are no fixed bins.
- The picture-tool strip (Select, Pen, Shape, Text) is called **the Tray**.
- V1 is the top video track and the top layer.
- Disk space is short: build only in `target/` (`python scripts/build.py` for a release, also while
  Halos runs), never in a second build folder, and keep files of tests in `halos_scratch::dir()`.
- Ask before committing to git. rustfmt isn't installed.
- Every push with new features gets the next version: `python installer/version.py` (it also
  changes the number on the README's download button), then a tag and a release with it.
- Close `halos.exe` before a release build. Don't drive the app while the owner is
  using it, unless they ask you to.
