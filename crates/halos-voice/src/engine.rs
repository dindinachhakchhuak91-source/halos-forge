//! The three models at work: words, melody and voice.

use std::path::Path;

use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

use crate::sound::{Dice, LOW, STEP, same_loudness, steady, third};

fn say(e: impl std::fmt::Display) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

/// How many speakers the model knows.
pub const SPEAKERS: usize = 109;
/// What is heard before and after each piece, so that its ends sound right: steps of 10 ms.
const AROUND: usize = 50;
/// The lowest and highest pitch the model speaks with.
const LOWEST: f32 = 50.0;
const HIGHEST: f32 = 1100.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    /// A graphics card, by its place in Windows' list.
    Card(i32),
    Processor,
}

pub struct Engine {
    ears: Session,
    voice: Session,
    pitch: Session,
    /// Pieces are filled up to whole seconds: a graphics card gets ready anew for each length.
    pub(crate) whole: usize,
    _env: ort::environment::Environment,
}

/// Place `i` of something `n` long that goes on mirrored at both ends.
fn mirror(i: isize, n: usize) -> usize {
    let n = n as isize;
    let i = i.rem_euclid(2 * n);
    (if i < n { i } else { 2 * n - 1 - i }) as usize
}

impl Engine {
    /// `libs` has the library that runs them, `dir` the models.
    pub fn new(libs: &Path, dir: &Path, on: Where) -> Result<Engine, String> {
        if let Where::Card(_) = on {
            // First, so that the runtime takes this one and not an older one of Windows.
            ort::util::preload_dylib(libs.join("DirectML.dll")).map_err(say)?;
        }
        let env = ort::init_from(libs.join("onnxruntime.dll")).map_err(say)?.with_telemetry(false).build().map_err(say)?;
        // More threads than strong cores only get in each other's way.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let open = |name: &str, on: Where| -> Result<Session, String> {
            let mut b = Session::builder(&env).map_err(say)?.with_optimization_level(GraphOptimizationLevel::All).map_err(say)?;
            b = match on {
                // Without these two, which DirectML asks for.
                Where::Card(i) => b.with_memory_pattern(false).map_err(say)?.with_parallel_execution(false).map_err(say)?.with_execution_providers([ort::ep::DirectML::default().with_device_id(i).build().error_on_failure()]).map_err(say)?,
                Where::Processor => b.with_intra_threads((cores / 2).clamp(1, 8)).map_err(say)?,
            };
            b.commit_from_file(dir.join(name)).map_err(say)
        };
        Ok(Engine {
            ears: open("ears.onnx", on)?,
            voice: open("voice.onnx", on)?,
            // So small that the way to the card and back would take longer.
            pitch: open("pitch.onnx", Where::Processor)?,
            whole: if on == Where::Processor { 1 } else { 100 },
            _env: env,
        })
    }

    /// The pitch every 10 ms in Hz, 0 where there is none. `x` is at 16 kHz.
    pub fn melody(&mut self, x: &[f32]) -> Result<Vec<f32>, String> {
        // Half a minute at a time, with a little before and after each.
        const HOP: usize = 256;
        const PART: usize = 1875;
        const EDGE: usize = 11;
        let n = (x.len() / HOP).max(1);
        let (mut hz, mut sure) = (Vec::with_capacity(n), Vec::with_capacity(n));
        for a in (0..n).step_by(PART) {
            let b = (a + PART).min(n);
            let from = a.saturating_sub(EDGE);
            let mut part = x[from * HOP..((b + EDGE) * HOP).min(x.len())].to_vec();
            part.resize(part.len().max(2048), 0.0);
            let len = part.len() as i64;
            let out = self
                .pitch
                .run(ort::inputs![
                    "audio" => Tensor::from_array(([1i64, len], part)).map_err(say)?,
                    "fmin" => Tensor::from_array(([0i64; 0], vec![LOWEST])).map_err(say)?,
                    "fmax" => Tensor::from_array(([0i64; 0], vec![HIGHEST])).map_err(say)?,
                ])
                .map_err(say)?;
            for (name, to) in [("pitch", &mut hz), ("confidence", &mut sure)] {
                let v: Vec<f32> = match out[name].try_extract_tensor::<f32>() {
                    Ok((_, v)) => v.to_vec(),
                    Err(_) => out[name].try_extract_tensor::<f64>().map_err(say)?.1.iter().map(|v| *v as f32).collect(),
                };
                to.extend((a - from..b - from).map(|i| v.get(i).copied().unwrap_or(0.0)));
            }
        }
        // Silence has no pitch, whatever the model makes of it.
        let heard = |i: usize| x[i * HOP..((i + 1) * HOP).min(x.len())].iter().any(|v| v.abs() > 1e-3);
        let on: Vec<bool> = (0..n).map(|i| sure[i] >= 0.5 && heard(i)).collect();
        let mut f: Vec<f32> = (0..x.len() / 160)
            .map(|i| {
                let t = (i * 160) as f32 / HOP as f32;
                let (k, near) = ((t as usize).min(n - 1), (t.round() as usize).min(n - 1));
                match (on[near], on[k] && k + 1 < n && on[k + 1]) {
                    (false, _) => 0.0,
                    (_, true) => hz[k] * (hz[k + 1] / hz[k]).powf(t.fract()),
                    _ => hz[near],
                }
            })
            .collect();
        steady(&mut f);
        Ok(f)
    }

    /// Steps `a` to `b` of a recording in another voice. `x` is all of it at 48 kHz, `f0` the
    /// melody it gets, `who` how much there is of each speaker.
    pub fn speak(&mut self, x: &[f32], f0: &[f32], who: &[f32; SPEAKERS], (a, b): (usize, usize), gain: f32) -> Result<Vec<f32>, String> {
        if x.is_empty() || f0.is_empty() {
            return Ok(vec![0.0; (b - a) * STEP]);
        }
        let long = (b - a + 2 * AROUND).next_multiple_of(self.whole);
        let from = a as isize - AROUND as isize;
        // Before its start and after its end a recording is mirrored: dead silence there makes
        // the model hear the quiet, breathy parts wrong.
        let part: Vec<f32> = (0..(long + 2) * STEP).map(|i| x[mirror(from * STEP as isize + i as isize, x.len())] * gain).collect();
        let low = third(&part);
        debug_assert_eq!(low.len(), (long + 2) * LOW / 100);
        let words = {
            let out = self.ears.run(ort::inputs!["sound" => Tensor::from_array(([1i64, low.len() as i64], low)).map_err(say)?]).map_err(say)?;
            let (shape, v) = out["words"].try_extract_tensor::<f32>().map_err(say)?;
            let (n, d) = (shape[1] as usize, shape[2] as usize);
            // It hears 50 times a second; the voice wants 100.
            (0..long).flat_map(|i| v[(i / 2).min(n - 1) * d..][..d].iter().copied()).collect::<Vec<f32>>()
        };
        let pitch: Vec<f32> = (0..long).map(|i| f0[mirror(from + i as isize, f0.len())]).map(|f| if f > 0.0 { f.clamp(LOWEST, HIGHEST) } else { 0.0 }).collect();
        let mel = |f: f32| 1127.0 * (1.0 + f / 700.0).ln();
        let (lo, hi) = (mel(LOWEST), mel(HIGHEST));
        let rough: Vec<i64> = pitch.iter().map(|f| if *f > 0.0 { ((mel(*f) - lo) * 254.0 / (hi - lo) + 1.0).round().clamp(1.0, 255.0) as i64 } else { 1 }).collect();
        let mut dice = Dice::new(a as u64 + 1);
        let mut phase = 0.0f64;
        let mut tone = Vec::with_capacity(long * STEP);
        for f in &pitch {
            for _ in 0..STEP {
                phase = (phase + *f as f64 / crate::sound::RATE as f64).fract();
                tone.push(if *f > 0.0 { 0.1 * (phase * std::f64::consts::TAU).sin() as f32 + 0.003 * dice.bell() } else { 0.1 / 3.0 * dice.bell() });
            }
        }
        let noise: Vec<f32> = (0..192 * long).map(|_| dice.bell() * 0.66666).collect();
        let n = long as i64;
        let out = self
            .voice
            .run(ort::inputs![
                "words" => Tensor::from_array(([1i64, n, 768], words)).map_err(say)?,
                "pitch" => Tensor::from_array(([1i64, n], rough)).map_err(say)?,
                "tone" => Tensor::from_array(([1i64, n * STEP as i64], tone)).map_err(say)?,
                "noise" => Tensor::from_array(([1i64, 192, n], noise)).map_err(say)?,
                "who" => Tensor::from_array(([1i64, SPEAKERS as i64], who.to_vec())).map_err(say)?,
            ])
            .map_err(say)?;
        let (_, v) = out["sound"].try_extract_tensor::<f32>().map_err(say)?;
        let mut y = v.get(AROUND * STEP..(AROUND + b - a) * STEP).ok_or("the voice came out too short")?.to_vec();
        if y.iter().any(|v| !v.is_finite()) {
            return Err("the voice came out broken".into());
        }
        same_loudness(&x[a * STEP..(b * STEP).min(x.len())], &mut y);
        Ok(y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_goes_on_mirrored() {
        assert_eq!((-3..9).map(|i| mirror(i, 4)).collect::<Vec<_>>(), [2, 1, 0, 0, 1, 2, 3, 3, 2, 1, 0, 0]);
        assert_eq!(mirror(7, 1), 0);
    }
}
