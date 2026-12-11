//! OCR (TRUTH.md §15): the inference runtime, its embedded models and text
//! detection.

#[cfg_attr(not(test), allow(dead_code))] // Until ticket 21 (see `LINKED_RUN`).
mod detect;
#[cfg_attr(not(test), allow(dead_code))] // Until ticket 21 (see `LINKED_RUN`).
mod merge;
#[cfg_attr(not(test), allow(dead_code))] // Until ticket 21 (see `LINKED_RUN`).
mod recognize;

pub use merge::Line;

use std::sync::{Mutex, PoisonError};

use anyhow::{Context, Result};
use ort::{
    environment::{Environment, GlobalThreadPoolOptions},
    session::Session,
    value::Tensor,
};
use serde::Deserialize;

/// Threads inference runs on, shared by all the models (TRUTH.md §15.7).
const THREADS: usize = 6;

/// The models of TRUTH.md §15.3, embedded in the binary (`models/README.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))] // Until ticket 21 (see `LINKED_RUN`).
pub enum Model {
    /// Where the lines of text are.
    Detection,
    /// What a line says, read as French.
    French,
    /// What a line says, read as Arabic.
    Arabic,
}

impl Model {
    fn onnx(self) -> &'static [u8] {
        match self {
            Model::Detection => include_bytes!("../models/PP-OCRv6_medium_det.onnx"),
            Model::French => include_bytes!("../models/PP-OCRv6_medium_rec.onnx"),
            Model::Arabic => include_bytes!("../models/arabic_PP-OCRv5_mobile_rec.onnx"),
        }
    }

    /// The characters a recognition model reads, in class order. Its classes
    /// are the CTC blank, then these, then the space. Detection has none.
    pub fn dictionary(self) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Inference {
            #[serde(rename = "PostProcess")]
            post_process: PostProcess,
        }
        #[derive(Deserialize)]
        struct PostProcess {
            character_dict: Vec<String>,
        }

        let yml = match self {
            Model::Detection => return Ok(Vec::new()),
            Model::French => include_str!("../models/PP-OCRv6_medium_rec.yml"),
            Model::Arabic => include_str!("../models/arabic_PP-OCRv5_mobile_rec.yml"),
        };
        let inference: Inference = serde_yaml::from_str(yml)
            .with_context(|| format!("cannot read the {self:?} dictionary"))?;
        Ok(inference.post_process.character_dict)
    }
}

/// What a model gave: a tensor and its shape.
#[cfg_attr(not(test), allow(dead_code))] // Until ticket 21 (see `LINKED_RUN`).
pub struct Output {
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

/// Runs the models on the CPU. Each is loaded when first run and kept.
#[derive(Default)]
pub struct Runtime {
    sessions: [Option<Session>; 3],
}

impl Runtime {
    /// Runs `model` on one tensor of the given batch, channel, height and
    /// width.
    pub fn run(&mut self, model: Model, shape: [usize; 4], input: Vec<f32>) -> Result<Output> {
        let slot = &mut self.sessions[model as usize];
        let session = match slot {
            Some(session) => session,
            None => slot
                .insert(load(model).with_context(|| format!("cannot load the {model:?} model"))?),
        };
        let run = || -> Result<Output> {
            let outputs = session.run(ort::inputs![Tensor::from_array((shape, input))?])?;
            let (shape, data) = outputs[0].try_extract_tensor::<f32>()?;
            Ok(Output {
                shape: shape.iter().map(|&side| side as usize).collect(),
                data: data.to_vec(),
            })
        };
        run().with_context(|| format!("cannot run the {model:?} model"))
    }
}

type Run = fn(&mut Runtime, Model, [usize; 4], Vec<f32>) -> Result<Output>;

/// Nothing in the app runs OCR until ticket 21. Until then these keep the
/// models, dictionaries and ONNX Runtime in the binary, so that releases are
/// built, start-checked and measured with them.
#[used]
static LINKED_RUN: Run = Runtime::run;
#[used]
static LINKED_DICTIONARY: fn(Model) -> Result<Vec<String>> = Model::dictionary;

fn load(model: Model) -> Result<Session> {
    // Without it the prebuilt ONNX Runtime dies on an illegal instruction,
    // which nothing can catch, and a scan must not be lost to OCR (§15.6).
    anyhow::ensure!(
        std::arch::is_x86_feature_detected!("avx2"),
        "this CPU has no AVX2, which ONNX Runtime needs"
    );
    Ok(Session::builder(&environment()?)?.commit_from_memory(model.onnx())?)
}

/// ONNX Runtime allows one environment per process, so it is made once and
/// never dropped. It holds the one thread pool.
fn environment() -> Result<Environment> {
    static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

    let mut slot = ENVIRONMENT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(environment) = &*slot {
        return Ok(environment.clone());
    }
    let threads = GlobalThreadPoolOptions::default()
        .with_intra_threads(THREADS)?
        .with_inter_threads(1)?;
    let environment = ort::init()
        // No network access of any kind (TRUTH.md D4).
        .with_telemetry(false)
        .with_global_thread_pool(threads)
        .build()?;
    Ok(slot.insert(environment).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `model` on a blank input of the given size and returns the shape
    /// of what comes out.
    fn blank_run(runtime: &mut Runtime, model: Model, height: usize, width: usize) -> Vec<usize> {
        let input = vec![0.0; 3 * height * width];
        let output = runtime.run(model, [1, 3, height, width], input).unwrap();
        assert_eq!(output.data.len(), output.shape.iter().product::<usize>());
        output.shape
    }

    #[test]
    fn detection_gives_one_probability_per_pixel() {
        let mut runtime = Runtime::default();

        let shape = blank_run(&mut runtime, Model::Detection, 960, 704);

        assert_eq!(shape, [1, 1, 960, 704]);
    }

    #[test]
    fn recognition_gives_a_class_per_character_the_blank_and_the_space() {
        let mut runtime = Runtime::default();

        // The class counts of TRUTH.md §15.4 step 5.
        for (model, classes) in [(Model::French, 18710), (Model::Arabic, 749)] {
            // The second run is on the session the first one left.
            for _ in 0..2 {
                let shape = blank_run(&mut runtime, model, 48, 320);

                assert_eq!(shape, [1, 40, classes], "{model:?}");
            }
            assert_eq!(model.dictionary().unwrap().len() + 2, classes, "{model:?}");
        }
    }
}
