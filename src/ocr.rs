//! OCR (TRUTH.md §15): the inference runtime, its embedded models and text
//! detection.

#[cfg(test)]
pub(crate) mod acceptance;
mod detect;
mod merge;
mod recognize;

pub use merge::Line;

use opencv::{core::Mat, prelude::*};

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

/// Reads the text of pages: the work of TRUTH.md §15.4 on one page after
/// another, the models loaded when the first one is read.
pub struct Engine {
    languages: Vec<Model>,
    runtime: Runtime,
    recognizers: Vec<recognize::Recognizer>,
}

impl Engine {
    /// Reads as each of `languages` (French or Arabic), in order of preference.
    pub fn new(languages: Vec<Model>) -> Self {
        Self {
            languages,
            runtime: Runtime::default(),
            recognizers: Vec::new(),
        }
    }

    /// The lines of an 8-bit BGR page scanned at `dpi`, ready for the text
    /// layer: boxes in the pixels of `page`, Arabic in visual order.
    pub fn read(&mut self, page: &Mat, dpi: u32) -> Result<Vec<Line>> {
        if self.recognizers.is_empty() {
            self.recognizers = self
                .languages
                .iter()
                .map(|&language| recognize::Recognizer::new(language))
                .collect::<Result<_>>()?;
        }
        let small = detect::downscale(page, dpi)?;
        let boxes = detect::detect(&mut self.runtime, &small)?;
        // Each side by its own factor: the downscaled page is rounded.
        let scale_x = f64::from(page.cols()) / f64::from(small.cols());
        let scale_y = f64::from(page.rows()) / f64::from(small.rows());

        let mut per_language = Vec::new();
        for recognizer in &self.recognizers {
            let texts = recognizer.read(&mut self.runtime, &small, &boxes)?;
            let lines = boxes
                .iter()
                .zip(texts)
                .filter(|(_, text)| !text.is_empty())
                .map(|(quad, text)| {
                    let xs = quad.map(|corner| f64::from(corner.x));
                    let ys = quad.map(|corner| f64::from(corner.y));
                    let (min, max) = (f64::min, f64::max);
                    Line {
                        text,
                        bbox: [
                            xs.into_iter().fold(f64::MAX, min) * scale_x,
                            ys.into_iter().fold(f64::MAX, min) * scale_y,
                            xs.into_iter().fold(f64::MIN, max) * scale_x,
                            ys.into_iter().fold(f64::MIN, max) * scale_y,
                        ],
                    }
                })
                .collect();
            per_language.push((recognizer.model(), lines));
        }
        let mut lines = merge::merge_lines(&per_language);
        for line in &mut lines {
            line.text = merge::visual_order(&line.text);
        }
        Ok(lines)
    }
}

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

    /// The engine on a real page: lines come back in the pixels of the page it
    /// was handed, whatever resolution that was scanned at.
    #[test]
    fn lines_are_in_the_pixels_of_the_page_handed_over() {
        use opencv::{core::Size, imgproc};

        let dirs = crate::fixtures::holding(&["det_input.png"]);
        let Some(dir) = dirs.first() else {
            eprintln!(
                "skipped: no fixtures in {}",
                crate::fixtures::dir().display()
            );
            return;
        };
        let _cores = crate::fixtures::cores();
        // The fixture is read at 200 dpi: scanned at 300 it is 1.5 times larger.
        let small = crate::fixtures::read(dir.join("det_input.png"));
        let mut big = Mat::default();
        imgproc::resize(
            &small,
            &mut big,
            Size::default(),
            1.5,
            1.5,
            imgproc::INTER_CUBIC,
        )
        .unwrap();
        let mut engine = Engine::new(vec![Model::French, Model::Arabic]);

        let at_200 = engine.read(&small, 200).unwrap();
        let at_300 = engine.read(&big, 300).unwrap();

        assert!(!at_200.is_empty() && !at_300.is_empty());
        let bottom = |lines: &[Line]| lines.iter().map(|l| l.bbox[3]).fold(0.0, f64::max);
        let ratio = bottom(&at_300) / bottom(&at_200);
        assert!((1.4..1.6).contains(&ratio), "{ratio}");
        for line in &at_300 {
            assert!(line.bbox[2] <= f64::from(big.cols()) && line.bbox[3] <= f64::from(big.rows()));
        }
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
