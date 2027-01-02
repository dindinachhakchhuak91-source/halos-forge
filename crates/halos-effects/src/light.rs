//! Advance Lighting: a movable light on a clip.
//!
//! The light needs to know which way every part of the picture faces (its surface). That
//! comes from one of two places:
//!
//! - **the picture itself** (Standard): the outline is rounded like a pillow and brighter
//!   parts stand out a little. A few shader passes, so it runs on any graphics chip.
//! - **a normal map**: a second picture whose colors are directions (red = right, green =
//!   up, blue = towards the viewer). The user's own, or one an AI model makes (High and
//!   Detailed), which needs a real graphics card: see [`availability`].
//!
//! This file is the one definition of the effect: its settings, the CPU version the
//! shader is tested against, and what each quality needs from the computer.

use crate::image::{Image, Px, blur, luma};

pub const ID: &str = "advance_lighting";

/// Where each setting is in the effect's values (catalog order).
pub mod p {
    pub const QUALITY: usize = 0;
    pub const X: usize = 1;
    pub const Y: usize = 2;
    pub const HEIGHT: usize = 3;
    pub const INTENSITY: usize = 4;
    pub const COLOR: usize = 5;
    pub const FALLOFF: usize = 8;
    pub const CONTRAST: usize = 9;
    pub const AMBIENT: usize = 10;
    pub const DEPTH: usize = 11;
    pub const ROUNDNESS: usize = 12;
    pub const DETAIL: usize = 13;
    pub const SHINE: usize = 14;
    pub const FLIP: usize = 15;
    /// How many settings there are.
    pub const COUNT: usize = 16;
}

pub const QUALITIES: &[&str] = &["Standard", "High", "Detailed"];

/// How the surface is worked out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// From the picture itself, live. Any graphics chip.
    Standard,
    /// A map made by an AI model.
    High,
    /// A map made by a larger AI model: finer detail (hair, folds).
    Detailed,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::Standard, Quality::High, Quality::Detailed];

    pub fn from_value(v: f32) -> Quality {
        Quality::ALL[(v.round().max(0.0) as usize).min(2)]
    }

    pub fn name(self) -> &'static str {
        QUALITIES[self as usize]
    }

    /// Graphics memory the quality needs, in GB, on a card of its own.
    pub fn needs_gb(self) -> f32 {
        match self {
            Quality::Standard => 0.0,
            // Measured: the small model takes 0.7 GB, and the editor wants some too.
            Quality::High => 2.0,
            // 2.7 GB for the large one.
            Quality::Detailed => 4.0,
        }
    }
}

/// A graphics chip of this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// Its place in Windows' list of graphics chips (DXGI), which is how DirectML is told
    /// which one to use.
    pub adapter: i32,
    /// Memory of its own, in MB. Chips built into the processor have next to none.
    pub memory_mb: u64,
}

impl Gpu {
    fn gb(&self) -> f32 {
        self.memory_mb as f32 / 1024.0
    }
}

/// Can a quality be used here?
#[derive(Debug, Clone, PartialEq)]
pub enum Availability {
    Ready,
    /// The graphics hardware isn't enough. The note says what is needed and what is here.
    NeedsGpu(String),
    /// The hardware would do, but the AI model that makes the map has to be downloaded.
    NeedsModel(String),
}

impl Availability {
    pub fn ready(&self) -> bool {
        *self == Availability::Ready
    }

    /// Why not, for the user. Empty when ready.
    pub fn note(&self) -> &str {
        match self {
            Availability::Ready => "",
            Availability::NeedsGpu(n) | Availability::NeedsModel(n) => n,
        }
    }
}

impl Quality {
    /// Why this quality can't be picked, in a few words for a panel. Empty when it can.
    pub fn short_note(self, a: &Availability) -> String {
        match a {
            Availability::Ready => String::new(),
            Availability::NeedsGpu(_) => format!("{} needs a {:.0} GB graphics card.", self.name(), self.needs_gb()),
            Availability::NeedsModel(_) => format!("{} downloads its part of Halos Encore first.", self.name()),
        }
    }
}

/// Cards report a little less than their nominal size (a "4 GB" card says 3.9).
const SLACK: f32 = 0.9;

/// Whether `q` can be used with these graphics chips, and if not, a short note saying
/// what it needs. `model` says whether the AI model for `q` is installed.
pub fn availability_with(q: Quality, gpus: &[Gpu], model: bool) -> Availability {
    if q == Quality::Standard {
        return Availability::Ready;
    }
    let need = q.needs_gb();
    let best = gpus.iter().max_by_key(|g| g.memory_mb);
    if best.is_none_or(|g| g.gb() < need * SLACK) {
        let here = match best {
            Some(g) => format!("This PC has {} ({:.1} GB).", g.name, g.gb()),
            None => "No graphics card was found.".into(),
        };
        return Availability::NeedsGpu(format!("{} needs a graphics card with at least {need:.0} GB of its own memory (NVIDIA GTX 16 or RTX, Radeon RX 6000 or newer). {here}", q.name()));
    }
    if !model {
        return Availability::NeedsModel(format!("{} needs its part of Halos Encore, which is downloaded once.", q.name()));
    }
    Availability::Ready
}

/// [`availability_with`] for this computer.
pub fn availability(q: Quality) -> Availability {
    availability_with(q, gpus(), model_installed(q))
}

/// The quality that is really used when `q` is asked for: Standard when `q` can't run.
pub fn usable(q: Quality) -> Quality {
    if availability(q).ready() { q } else { Quality::Standard }
}

/// Where the AI models, the library that runs them and the maps they made are kept.
pub fn folder() -> std::path::PathBuf {
    if let Some(d) = std::env::var_os("HALOS_LIGHTING") {
        return d.into();
    }
    std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Halos").join("Lighting")
}

/// What runs the models: ONNX Runtime, and DirectML for any DirectX 12 card.
pub const LIBRARIES: [&str; 2] = ["DirectML.dll", "onnxruntime.dll"];

/// The file of a quality's AI model, in [`folder`].
pub fn model_file(q: Quality) -> Option<&'static str> {
    match q {
        Quality::Standard => None,
        Quality::High => Some("metric3d-small.onnx"),
        Quality::Detailed => Some("metric3d-large.onnx"),
    }
}

/// Is everything there that makes maps of quality `q`? A file only gets its name once it
/// has arrived whole.
pub fn model_installed(q: Quality) -> bool {
    let dir = folder();
    model_file(q).is_some_and(|m| LIBRARIES.iter().chain([&m]).all(|f| dir.join(f).is_file()))
}

/// The graphics card maps are made on: the one with the most memory of its own. Chips
/// built into the processor are left alone; the models make their drivers give up.
pub fn best_gpu() -> Option<&'static Gpu> {
    gpus().iter().max_by_key(|g| g.memory_mb)
}

/// The graphics chips of this computer, looked up once. Software renderers are left out.
pub fn gpus() -> &'static [Gpu] {
    static ALL: std::sync::OnceLock<Vec<Gpu>> = std::sync::OnceLock::new();
    ALL.get_or_init(find_gpus)
}

#[cfg(windows)]
fn find_gpus() -> Vec<Gpu> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
    let mut out: Vec<Gpu> = Vec::new();
    // SAFETY: plain DXGI queries; every COM object is reference-counted by the crate.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let Ok(d) = adapter.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let end = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            let gpu = Gpu { adapter: i as i32, name: String::from_utf16_lossy(&d.Description[..end]).trim().to_string(), memory_mb: (d.DedicatedVideoMemory / (1024 * 1024)) as u64 };
            // The same chip is listed once per screen connection on some drivers.
            if !out.iter().any(|g| g.name == gpu.name && g.memory_mb == gpu.memory_mb) {
                out.push(gpu);
            }
        }
    }
    out
}

#[cfg(not(windows))]
fn find_gpus() -> Vec<Gpu> {
    Vec::new()
}

/// Where a layer sits in the picture, in pixels: its center, and half its width and
/// height as vectors (they turn with it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub center: [f32; 2],
    pub half_w: [f32; 2],
    pub half_h: [f32; 2],
}

impl Layer {
    /// A layer that fills a picture of `w`×`h`.
    pub fn full(w: f32, h: f32) -> Layer {
        Layer { center: [w / 2.0, h / 2.0], half_w: [w / 2.0, 0.0], half_h: [0.0, h / 2.0] }
    }
}

fn val(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().unwrap_or(0.0)
}

fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far a pillow rises where its outline, blurred, is `a` opaque: nothing at the
/// outline, all the way once well inside, round in between. Outside the outline it drops
/// away steeply, so the soft fringe of an edge faces outwards instead of lying flat
/// (which showed as a bright rim).
fn pillow(a: f32) -> f32 {
    let t = 2.0 * a - 1.0;
    if t < 0.0 { t * 8.0 } else { (t.min(1.0) * (2.0 - t.min(1.0))).sqrt() }
}

fn straight_luma(q: Px) -> f32 {
    if q[3] <= 1e-6 { 0.0 } else { luma([q[0] / q[3], q[1] / q[3], q[2] / q[3]]) }
}

/// Lights `img` (premultiplied) in place. `map`: a normal map of the same size, or none
/// to work the surface out from the picture. `v`: the effect's values; `scale`: pixels per
/// pixel of a 1080-line frame. This is the reference the shader (`fx.wgsl`, operation 60)
/// is tested against, so change both together.
pub fn relight(img: &mut Image, map: Option<&Image>, v: &[f32], scale: f32, layer: Layer) {
    if img.is_empty() {
        return;
    }
    let k = scale.max(0.01);
    let round = val(v, p::ROUNDNESS) * k;
    let mut shape = img.clone();
    blur(&mut shape, round, round, true);
    let mut detail = img.clone();
    blur(&mut detail, 2.0 * k, 2.0 * k, true);
    let depth = val(v, p::DEPTH) / 100.0;
    let bump = val(v, p::DETAIL) / 100.0 * 8.0 * k;
    let e = k.max(1.0);
    let height = |x: f32, y: f32| pillow(shape.sample_clamped(x, y)[3]) * round + straight_luma(detail.sample_clamped(x, y)) * bump;

    let (qx, qy) = (val(v, p::X) / 50.0 - 1.0, val(v, p::Y) / 50.0 - 1.0);
    let light = [layer.center[0] + layer.half_w[0] * qx + layer.half_h[0] * qy, layer.center[1] + layer.half_w[1] * qx + layer.half_h[1] * qy];
    let len = |a: [f32; 2]| (a[0] * a[0] + a[1] * a[1]).sqrt();
    let reach = (len(layer.half_w).powi(2) + len(layer.half_h).powi(2)).sqrt().max(1.0);
    let lz = val(v, p::HEIGHT) / 100.0 * reach;
    let fall = (val(v, p::FALLOFF) / 100.0).powi(2) * 6.0;
    let power = val(v, p::INTENSITY) / 100.0;
    let color = [0, 1, 2].map(|i| val(v, p::COLOR + i) / 255.0);
    let (contrast, ambient, shine) = (val(v, p::CONTRAST) / 100.0, val(v, p::AMBIENT) / 100.0, val(v, p::SHINE) / 100.0);
    let flip = val(v, p::FLIP) > 0.5;

    let src = img.clone();
    img.for_each_mut(|x, y, px| {
        let a = px[3];
        if a <= 1e-6 {
            return;
        }
        let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
        let mut n = [0.0, 0.0, 1.0];
        match map {
            Some(m) => {
                let q = m.get_clamped(x as isize, y as isize);
                if q[3] > 1e-3 {
                    let d = [q[0] / q[3] * 2.0 - 1.0, q[1] / q[3] * 2.0 - 1.0, q[2] / q[3] * 2.0 - 1.0];
                    // Green points up in a normal map; down the picture is +y here.
                    n = [d[0] * depth, if flip { d[1] } else { -d[1] } * depth, d[2].max(0.05)];
                }
            }
            None => {
                let gx = (height(cx + e, cy) - height(cx - e, cy)) / (2.0 * e);
                let gy = (height(cx, cy + e) - height(cx, cy - e)) / (2.0 * e);
                n = [-gx * depth, -gy * depth, 1.0];
            }
        }
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = n.map(|c| c / nl);
        let d = [light[0] - cx, light[1] - cy, lz];
        let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-3);
        let l = d.map(|c| c / dist);
        let att = power / (1.0 + fall * (dist / reach).powi(2));
        let mut diff = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
        // Contrast: a hard edge between lit and shadow, like cel shading.
        let w = 0.5 * (1.0 - contrast) + 0.02;
        diff += (sstep(0.45 - w, 0.45 + w, diff) - diff) * contrast;
        let h = [l[0], l[1], l[2] + 1.0];
        let hl = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
        let spec = ((n[0] * h[0] + n[1] * h[1] + n[2] * h[2]) / hl).max(0.0).powf(32.0) * shine;
        let s = src.px[y * src.w + x];
        for c in 0..3 {
            px[c] = (s[c] * (ambient + color[c] * att * diff) + a * color[c] * att * spec).clamp(0.0, a);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> Vec<f32> {
        crate::catalog::effect(ID).unwrap().defaults()
    }

    fn gpu(name: &str, mb: u64) -> Gpu {
        Gpu { name: name.into(), adapter: 0, memory_mb: mb }
    }

    #[test]
    fn the_catalog_and_the_indexes_agree() {
        let spec = crate::catalog::effect(ID).unwrap();
        assert_eq!(spec.params.len(), p::COUNT);
        for (i, name) in [(p::QUALITY, "Quality"), (p::X, "Light X"), (p::HEIGHT, "Height"), (p::COLOR, "Color"), (p::FALLOFF, "Falloff"), (p::AMBIENT, "Ambient"), (p::ROUNDNESS, "Roundness"), (p::SHINE, "Shine"), (p::FLIP, "Flip Map Y")] {
            assert_eq!(spec.params[i].name, name);
        }
    }

    #[test]
    fn standard_runs_anywhere_and_the_others_say_what_they_need() {
        let laptop = [gpu("Intel(R) UHD Graphics", 128)];
        assert!(availability_with(Quality::Standard, &[], false).ready());
        assert!(availability_with(Quality::Standard, &laptop, false).ready());
        let a = availability_with(Quality::High, &laptop, true);
        assert!(matches!(a, Availability::NeedsGpu(_)) && a.note().contains("2 GB") && a.note().contains("Intel(R) UHD Graphics"), "{a:?}");
        assert!(availability_with(Quality::Detailed, &[], true).note().contains("4 GB"));
        // A 2 GB card (it reports a little less) runs High, not Detailed; a 4 GB one both.
        let four = [gpu("Intel(R) UHD Graphics", 128), gpu("NVIDIA GeForce RTX 2050", 3965)];
        assert!(availability_with(Quality::High, &four, true).ready() && availability_with(Quality::Detailed, &four, true).ready());
        let card = [gpu("Intel(R) UHD Graphics", 128), gpu("NVIDIA GeForce GTX 1050", 1985)];
        assert!(availability_with(Quality::High, &card, true).ready());
        assert!(matches!(availability_with(Quality::Detailed, &card, true), Availability::NeedsGpu(_)));
        // Good hardware without the model: a different note.
        let big = [gpu("NVIDIA GeForce RTX 4070", 12282)];
        assert!(availability_with(Quality::Detailed, &big, true).ready());
        assert!(matches!(availability_with(Quality::High, &big, false), Availability::NeedsModel(_)));
    }

    #[test]
    fn this_computer_lists_its_graphics_chips() {
        // May be none at all: a build machine has only a software renderer, which is left out.
        println!("{:?}", gpus());
        assert!(availability(Quality::Standard).ready());
        assert_eq!(usable(Quality::Standard), Quality::Standard);
    }

    /// A white disc on nothing.
    fn disc() -> Image {
        Image::generate(96, 96, |x, y| {
            let d = ((x as f32 - 47.5).powi(2) + (y as f32 - 47.5).powi(2)).sqrt();
            let a = (30.5 - d).clamp(0.0, 1.0);
            [0.6 * a, 0.6 * a, 0.6 * a, a]
        })
    }

    #[test]
    fn the_side_facing_the_light_is_brighter() {
        let mut v = values();
        (v[p::X], v[p::Y], v[p::DETAIL]) = (0.0, 50.0, 0.0);
        let mut img = disc();
        relight(&mut img, None, &v, 1.0, Layer::full(96.0, 96.0));
        let at = |x: usize, y: usize| img.px[y * 96 + x];
        let (left, right) = (at(22, 48)[0], at(73, 48)[0]);
        assert!(left > right + 0.15, "left {left}, right {right}");
        assert_eq!(at(2, 2), [0.0; 4], "nothing is added outside the layer");
        assert!((at(48, 48)[3] - 1.0).abs() < 1e-6, "alpha stays");
        // Moving the light to the other side swaps them.
        v[p::X] = 100.0;
        let mut img = disc();
        relight(&mut img, None, &v, 1.0, Layer::full(96.0, 96.0));
        assert!(img.px[48 * 96 + 73][0] > img.px[48 * 96 + 22][0] + 0.15);
    }

    #[test]
    fn a_normal_map_decides_the_surface_and_contrast_hardens_it() {
        // Left half faces left, right half faces right.
        let map = Image::generate(96, 96, |x, _| if x < 48 { [0.1, 0.5, 0.8, 1.0] } else { [0.9, 0.5, 0.8, 1.0] });
        let mut v = values();
        (v[p::X], v[p::Y], v[p::FALLOFF]) = (-100.0, 50.0, 0.0);
        let mut img = Image::filled(96, 96, [0.5, 0.5, 0.5, 1.0]);
        relight(&mut img, Some(&map), &v, 1.0, Layer::full(96.0, 96.0));
        let (l, r) = (img.px[48 * 96 + 40][0], img.px[48 * 96 + 56][0]);
        assert!(l > r + 0.1, "{l} {r}");
        // Full contrast: only two tones are left across a smooth disc.
        v[p::CONTRAST] = 100.0;
        let mut img = disc();
        relight(&mut img, None, &v, 1.0, Layer::full(96.0, 96.0));
        let mid: Vec<f32> = (20..76).map(|x| img.px[48 * 96 + x][0]).collect();
        let between = mid.iter().filter(|c| **c > 0.3 && **c < 0.5).count();
        assert!(between <= 6, "a hard edge: {between} pixels in between");
    }
}
