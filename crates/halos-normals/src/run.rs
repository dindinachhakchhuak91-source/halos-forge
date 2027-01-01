//! Running the model: one picture in, the direction of the surface at every pixel out.

use std::path::Path;

use half::f16;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::{Tensor, TensorElementType, ValueType};

/// A model loaded on one graphics card, for pictures of one size.
pub struct Runner {
    session: Session,
    input: String,
    output: String,
    half: bool,
    pub w: u32,
    pub h: u32,
    _env: ort::environment::Environment,
}

fn say(e: impl std::fmt::Display) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

impl Runner {
    /// Loads `model` with the libraries in `libs`. `adapter` is the card's place in the list
    /// of graphics chips (DXGI), and `w` x `h` (multiples of 28) what it will be given.
    pub fn new(libs: &Path, model: &Path, adapter: i32, w: u32, h: u32) -> Result<Self, String> {
        // First, so that the runtime takes this one and not an older one of Windows.
        ort::util::preload_dylib(libs.join("DirectML.dll")).map_err(say)?;
        let env = ort::init_from(libs.join("onnxruntime.dll")).map_err(say)?.with_telemetry(false).build().map_err(say)?;
        let session = Session::builder(&env)
            .map_err(say)?
            .with_optimization_level(GraphOptimizationLevel::All)
            .map_err(say)?
            // Both are asked for by DirectML.
            .with_memory_pattern(false)
            .map_err(say)?
            .with_parallel_execution(false)
            .map_err(say)?
            .with_dimension_override("batch_size", 1)
            .map_err(say)?
            .with_dimension_override("height", h as i64)
            .map_err(say)?
            .with_dimension_override("width", w as i64)
            .map_err(say)?
            .with_execution_providers([ort::ep::DirectML::default().with_device_id(adapter).build().error_on_failure()])
            .map_err(say)?
            .commit_from_file(model)
            .map_err(say)?;
        let input = session.inputs().first().ok_or("the model has no input")?;
        let half = matches!(input.dtype(), ValueType::Tensor { ty: TensorElementType::Float16, .. });
        let input = input.name().to_string();
        let output = session.outputs().iter().map(|o| o.name()).find(|n| *n == "predicted_normal").ok_or("the model makes no normals")?.to_string();
        Ok(Self { session, input, output, half, w, h, _env: env })
    }

    /// The surface of a picture (RGBA, `w` x `h`): x to the right, y down and z away from
    /// the camera, as the model says it.
    pub fn run(&mut self, rgba: &[u8]) -> Result<Vec<[f32; 3]>, String> {
        let n = (self.w * self.h) as usize;
        if rgba.len() != n * 4 {
            return Err("the picture has the wrong size".into());
        }
        let shape = [1i64, 3, self.h as i64, self.w as i64];
        // One color after the other, 0 to 255: the model scales them itself.
        let planes = (0..3).flat_map(|c| (0..n).map(move |i| rgba[i * 4 + c] as f32));
        let input = if self.half { Tensor::from_array((shape, planes.map(f16::from_f32).collect::<Vec<_>>())).map_err(say)?.into_dyn() } else { Tensor::from_array((shape, planes.collect::<Vec<_>>())).map_err(say)?.into_dyn() };
        let out = self.session.run(ort::inputs![self.input.as_str() => input]).map_err(say)?;
        let v = &out[self.output.as_str()];
        let flat: Vec<f32> = match v.try_extract_tensor::<f32>() {
            Ok((_, d)) => d.to_vec(),
            Err(_) => v.try_extract_tensor::<f16>().map_err(say)?.1.iter().map(|x| x.to_f32()).collect(),
        };
        if flat.len() != n * 3 {
            return Err("the model answered in the wrong size".into());
        }
        Ok((0..n).map(|i| [flat[i], flat[n + i], flat[2 * n + i]]).collect())
    }
}
