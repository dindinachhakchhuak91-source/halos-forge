//! Following one thing from picture to picture with a small model (EfficientTAM): it is
//! shown once, and the model then keeps its own memory of how it looks.

use std::path::Path;

use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

/// The model sees every picture in this size, whatever its shape.
pub const SIDE: usize = 512;
/// Its features lie on a grid of this many cells a side.
const GRID: usize = 32;
const CHANNELS: usize = 256;
const MEMORY: usize = 64;
/// How many pictures it can tell apart by age.
const PICTURES: usize = 7;
/// How many it remembers, those it was shown included. All seven take a third longer, for
/// the same outline.
const KEPT: usize = 5;
/// The size in which it takes a mask as a hint.
const HINT: usize = 128;

fn say(e: impl std::fmt::Display) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

/// What the model makes of one picture.
pub struct Seen {
    features: Vec<f32>,
    places: Vec<f32>,
}

/// Where the thing is in a picture: above 0 inside it, per pixel of [`SIDE`] x [`SIDE`].
#[derive(Clone)]
pub struct Found {
    pub mask: Vec<f32>,
    /// How sure the model is, 0 to 1.
    pub sure: f32,
    /// Is it in the picture at all?
    pub there: bool,
    note: Vec<f32>,
}

struct Memory {
    look: Vec<f32>,
    places: Vec<f32>,
    note: Vec<f32>,
}

/// Looks at pictures; the other half of a [`Tracker`], so that the next one can be looked at
/// while the last one is still being thought about.
pub struct Eye(Session);

pub struct Tracker {
    ask: Session,
    decide: Session,
    remember: Session,
    recall: Session,
    /// How long ago a memory is from.
    ages: Vec<f32>,
    /// What the model is asked when nobody points at anything.
    nothing: (Vec<i64>, Vec<f32>, Vec<f32>),
    shown: Vec<Memory>,
    past: Vec<Memory>,
    _env: ort::environment::Environment,
}

/// The numbers in a NumPy file of 32-bit floats.
fn npy(file: &Path) -> Result<Vec<f32>, String> {
    let b = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let n = b.get(8..10).map(|l| 10 + u16::from_le_bytes([l[0], l[1]]) as usize).filter(|n| *n <= b.len()).ok_or("a file of the model is damaged")?;
    Ok(b[n..].chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
}

fn floats(shape: &[i64], v: Vec<f32>) -> Result<ort::value::DynTensor, String> {
    Ok(Tensor::from_array((shape.to_vec(), v)).map_err(say)?.upcast())
}

fn take(out: &ort::session::SessionOutputs, n: usize) -> Result<(Vec<i64>, Vec<f32>), String> {
    let (shape, v) = out[n].try_extract_tensor::<f32>().map_err(say)?;
    Ok((shape.to_vec(), v.to_vec()))
}

/// Channels first to one row per cell.
fn rows(v: &[f32]) -> Vec<f32> {
    let cells = v.len() / MEMORY;
    (0..cells).flat_map(|i| (0..MEMORY).map(move |c| v[c * cells + i])).collect()
}

/// How much two masks have in common, 0 to 1.
fn alike(a: &[f32], b: &[f32]) -> f32 {
    let (both, any) = a.iter().zip(b).fold((0u32, 1u32), |(s, n), (a, b)| (s + (*a > 0.0 && *b > 0.0) as u32, n + (*a > 0.0 || *b > 0.0) as u32));
    both as f32 / any as f32
}

impl Eye {
    /// The model's look at a picture: RGB, [`SIDE`] x [`SIDE`].
    pub fn look(&mut self, rgb: &[u8]) -> Result<Seen, String> {
        const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
        const SPREAD: [f32; 3] = [0.229, 0.224, 0.225];
        let n = SIDE * SIDE;
        if rgb.len() != n * 3 {
            return Err("the picture has the wrong size".into());
        }
        let v = (0..3).flat_map(|c| (0..n).map(move |i| (rgb[i * 3 + c] as f32 / 255.0 - MEAN[c]) / SPREAD[c])).collect();
        let out = self.0.run(ort::inputs![floats(&[1, 3, SIDE as i64, SIDE as i64], v)?]).map_err(say)?;
        Ok(Seen { features: take(&out, 0)?.1, places: take(&out, 1)?.1 })
    }
}

impl Tracker {
    /// Loads the model in `dir`, run by the library `runtime` on `threads` cores.
    pub fn new(runtime: &Path, dir: &Path, threads: usize) -> Result<(Eye, Self), String> {
        let env = ort::init_from(runtime).map_err(say)?.with_telemetry(false).build().map_err(say)?;
        let open = |name: &str| -> Result<Session, String> {
            let mut b = Session::builder(&env)
                .map_err(say)?
                .with_optimization_level(GraphOptimizationLevel::All)
                .map_err(say)?
                .with_intra_threads(threads)
                .map_err(say)?;
            b.commit_from_file(dir.join(name)).map_err(say)
        };
        let eye = Eye(open("image_encoder.onnx")?);
        let mut t = Self {
            ask: open("prompt_encoder.onnx")?,
            decide: open("mask_decoder.onnx")?,
            remember: open("memory_encoder.onnx")?,
            recall: open("memory_attention.onnx")?,
            ages: npy(&dir.join("maskmem_tpos_enc.npy"))?,
            nothing: Default::default(),
            shown: Vec::new(),
            past: Vec::new(),
            _env: env,
        };
        if t.ages.len() != PICTURES * MEMORY {
            return Err("a file of the model is damaged".into());
        }
        let (shape, sparse, dense) = t.question([0.0; 4], None)?;
        // Nobody points at anything: no points, but the model's own "no mask".
        t.nothing = (shape, vec![0.0; sparse.len()], dense);
        Ok((eye, t))
    }

    fn question(&mut self, around: [f32; 4], hint: Option<Vec<f32>>) -> Result<(Vec<i64>, Vec<f32>, Vec<f32>), String> {
        let has = hint.is_some() as u8 as f32;
        let out = self
            .ask
            .run(ort::inputs![
                "point_coords" => floats(&[1, 2, 2], around.to_vec())?,
                "point_labels" => Tensor::from_array(([1i64, 2], vec![2i32, 3])).map_err(say)?,
                "mask_input" => floats(&[1, 1, HINT as i64, HINT as i64], hint.unwrap_or_else(|| vec![0.0; HINT * HINT]))?,
                "has_mask" => floats(&[1], vec![has])?,
            ])
            .map_err(say)?;
        let (shape, sparse) = take(&out, 0)?;
        Ok((shape, sparse, take(&out, 1)?.1))
    }

    fn answers(&mut self, features: Vec<f32>, ask: (Vec<i64>, Vec<f32>, Vec<f32>)) -> Result<Vec<Found>, String> {
        let grid = [1, CHANNELS as i64, GRID as i64, GRID as i64];
        let out = self
            .decide
            .run(ort::inputs![
                "image_embeddings" => floats(&grid, features)?,
                "sparse_prompt_embeddings" => floats(&ask.0, ask.1)?,
                "dense_prompt_embeddings" => floats(&grid, ask.2)?,
            ])
            .map_err(say)?;
        let (shape, masks) = take(&out, 0)?;
        let n = SIDE * SIDE;
        if masks.len() != n * shape[1] as usize {
            return Err("the model answered in the wrong size".into());
        }
        let sure = take(&out, 1)?.1;
        let there = take(&out, 3)?.1.first().is_some_and(|v| *v > 0.0);
        let notes = take(&out, 4)?.1;
        Ok(masks.chunks_exact(n).zip(notes.chunks_exact(CHANNELS)).zip(sure).map(|((m, note), sure)| Found { mask: m.to_vec(), sure, there, note: note.to_vec() }).collect())
    }

    /// The box around what is inside a mask.
    fn around(mask: &[f32]) -> Result<[f32; 4], String> {
        let mut b = [SIDE, SIDE, 0, 0];
        for (i, _) in mask.iter().enumerate().filter(|(_, v)| **v > 0.0) {
            let (x, y) = (i % SIDE, i / SIDE);
            b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
        if b[2] <= b[0] { Err("The outline is empty".into()) } else { Ok(b.map(|v| v as f32)) }
    }

    fn hint(mask: &[f32]) -> Vec<f32> {
        let k = SIDE / HINT;
        (0..HINT * HINT).map(|i| mask[(i / HINT * k + k / 2) * SIDE + i % HINT * k + k / 2].clamp(-16.0, 16.0)).collect()
    }

    /// The thing exactly as somebody outlined it: above 0 inside.
    pub fn given(&mut self, seen: &Seen, mask: Vec<f32>) -> Result<Found, String> {
        let ask = self.question(Self::around(&mask)?, Some(Self::hint(&mask)))?;
        let all = self.answers(seen.features.clone(), ask)?;
        let best = all.into_iter().max_by(|a, b| alike(&a.mask, &mask).total_cmp(&alike(&b.mask, &mask))).ok_or("no answer")?;
        Ok(Found { mask, sure: 1.0, there: true, note: best.note })
    }

    /// The thing inside a roughly drawn outline (`rough`: above 0 inside).
    pub fn pick(&mut self, seen: &Seen, rough: &[f32]) -> Result<Found, String> {
        let around = Self::around(rough)?;
        let same = |f: &Found| alike(&f.mask, rough);
        let best = |v: Vec<Found>| v.into_iter().max_by(|a, b| (same(a) + a.sure * 0.3).total_cmp(&(same(b) + b.sure * 0.3))).ok_or_else(|| "no answer".to_string());
        let ask = self.question(around, None)?;
        let first = best(self.answers(seen.features.clone(), ask)?)?;
        // Once more with its own answer at hand, which settles the details.
        let ask = self.question(around, Some(Self::hint(&first.mask)))?;
        let found = best(self.answers(seen.features.clone(), ask)?)?;
        // It saw something else there: what was drawn counts.
        if same(&found) < 0.3 { self.given(seen, rough.to_vec()) } else { Ok(found) }
    }

    fn memory(&mut self, seen: &Seen, mask: Vec<f32>, note: Vec<f32>) -> Result<Memory, String> {
        let out = self.remember.run(ort::inputs!["pix_feat" => floats(&[1, CHANNELS as i64, GRID as i64, GRID as i64], seen.features.clone())?, "masks" => floats(&[1, 1, SIDE as i64, SIDE as i64], mask)?]).map_err(say)?;
        Ok(Memory { look: rows(&take(&out, 0)?.1), places: rows(&take(&out, 1)?.1), note })
    }

    /// Forgets everything but what it was shown.
    pub fn rewind(&mut self) {
        self.past.clear();
    }

    /// Shows it the thing in a picture, which it never forgets.
    pub fn show(&mut self, seen: &Seen, f: &Found) -> Result<(), String> {
        // As sure as can be: this is what somebody said.
        let mask = f.mask.iter().map(|v| (v * 4.0).clamp(-10.0, 10.0)).collect();
        let m = self.memory(seen, mask, f.note.clone())?;
        self.shown.push(m);
        Ok(())
    }

    /// Finds it in the next picture.
    pub fn next(&mut self, seen: &Seen) -> Result<Found, String> {
        let (mut look, mut places, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        let mut add = |m: &Memory, age: usize| {
            look.extend_from_slice(&m.look);
            let age = &self.ages[age * MEMORY..][..MEMORY];
            places.extend(m.places.iter().enumerate().map(|(i, v)| v + age[i % MEMORY]));
        };
        for m in &self.shown {
            add(m, PICTURES - 1);
            notes.extend_from_slice(&m.note);
        }
        let room = KEPT.saturating_sub(self.shown.len()).max(1);
        let from = self.past.len().saturating_sub(room);
        for (i, m) in self.past[from..].iter().enumerate() {
            add(m, self.past.len() - from - 1 - i);
        }
        for m in self.past.iter().rev().take(room) {
            notes.extend_from_slice(&m.note);
        }
        let grid = [1, CHANNELS as i64, GRID as i64, GRID as i64];
        let out = self
            .recall
            .run(ort::inputs![
                "curr" => floats(&grid, seen.features.clone())?,
                "curr_pos" => floats(&grid, seen.places.clone())?,
                "spatial_memory" => floats(&[(look.len() / MEMORY) as i64, 1, MEMORY as i64], look)?,
                "spatial_memory_pos" => floats(&[(places.len() / MEMORY) as i64, 1, MEMORY as i64], places)?,
                "obj_ptr" => floats(&[(notes.len() / MEMORY) as i64, 1, MEMORY as i64], notes)?,
            ])
            .map_err(say)?;
        let features = take(&out, 0)?.1;
        drop(out);
        let all = self.answers(features, self.nothing.clone())?;
        let best = all.into_iter().max_by(|a, b| a.sure.total_cmp(&b.sure)).ok_or("no answer")?;
        // What it isn't sure of would only confuse it later.
        if best.there && best.sure > 0.5 {
            let m = self.memory(seen, best.mask.clone(), best.note.clone())?;
            self.past.push(m);
            if self.past.len() > KEPT {
                self.past.remove(0);
            }
        }
        Ok(best)
    }
}
