<div align="center">

<img src="crates/halos-app/assets/logo.png" width="96" alt="Halos Forge logo">

# Halos Forge

A fast desktop editor for video, sound, pictures and animation, written in Rust.

<a href="https://github.com/dindinachhakchhuak91-source/halos-forge/releases/latest/download/HalosForge-Windows.zip"><img src="docs/download.svg" width="300" alt="Download for Windows"></a>

Windows 10 or 11, 64-bit · 143 MB · FFmpeg included · [All versions](https://github.com/dindinachhakchhuak91-source/halos-forge/releases)

</div>

![Video editing in Halos Forge](docs/video.png)

## Install

1. Click **Download for Windows** above and unzip the file.
2. Run `setup.exe`.

The installer isn't code-signed, so Windows may say "Windows protected your PC". If you
downloaded it from this page, choose **More info**, then **Run anyway**.

## What it does

- **Video:** multi-track timeline, keyframes and curves, masks, color, effects, transitions,
  titles, subtitles, and export to MP4, MOV, WebM, GIF and more.
- **Lighting:** put a movable light on any clip. With a graphics card, AI finds the real
  shapes in a picture or video so the light follows them.
- **Optical Flare:** a lens flare on any clip, with ready-made looks. Drag the light on the picture.
- **Slow motion:** new in-between pictures are made, so slowed clips move smoothly.
- **Rotoscope:** draw roughly around somebody, and AI follows them through the clip.
  It runs on any processor, and you can correct the outline by hand in every frame.
- **Sound:** a multitrack audio editor with voice cleaning, repair, effects and mixing.
- **Advance Voice Changer:** another person says your recording, with the same words, timing and
  emotion. Ten voices, none of them a real person.
- **Halos Encore:** all the AI models in Halos under one name. They run on your computer, one at a
  time: only the one in use is loaded, and it closes when it is done. Each is downloaded only when
  you ask for it.
- **Animation:** frame-by-frame drawing with layers, brushes and onion skin.
- **Characters:** draw a character from a few sides, and it turns, bends and moves like 3D.
- **Pictures:** photo editing, painting and pixel art.
- **AI:** Claude, Codex, Gemini and other MCP clients can use every tool, live in the open app.
  Use the **MCP** button in the top menu to connect one. See [AI.md](AI.md).

![Animating a character](docs/character.png)

This is an early version. What's missing is listed in [HANDOFF.md](HANDOFF.md#8-known-limits--not-done-yet).

## Build it yourself

You need [Rust](https://rustup.rs) 1.97 or newer, and `ffmpeg` and `ffprobe` on your PATH.

```powershell
git clone https://github.com/dindinachhakchhuak91-source/halos-forge
cd halos-forge
cargo build --release -p halos-app -p halos-agent
.\target\release\halos.exe
```

Run the tests with `cargo test --workspace`. To make the installer, see
[installer/build.py](installer/build.py). [HANDOFF.md](HANDOFF.md) explains how the code is laid
out, and [AGENTS.md](AGENTS.md) has the rules for contributing.

## License

The code is under the [MIT License](LICENSE).

The download also contains [FFmpeg](https://ffmpeg.org), a separate program under the GPL v3. It is
the unmodified "full" build from [gyan.dev](https://www.gyan.dev/ffmpeg/builds/); its source is at
[github.com/FFmpeg/FFmpeg](https://github.com/FFmpeg/FFmpeg), and its license is installed with it.
The licenses of the Rust libraries and fonts built into the app are installed as
`Third-party licenses.txt`.
