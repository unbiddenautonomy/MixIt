//! Cleaner vocals: Kimberley Jensen's Mel-Band RoFormer vocals model (MIT), a large
//! trained model that takes only the singing out of a track, much more cleanly than
//! HTDemucs's vocal stem. It runs after HTDemucs, and its vocals take the place of
//! HTDemucs's; drums and bass stay HTDemucs's, and melody is still the track minus the
//! other three.
//!
//! The ONNX graph is the network between the model's STFT and inverse STFT, so both are
//! done in [`crate::roformer`] exactly as its training code does them (hop 441). A track
//! is read in 8 s pieces every 4 s, each faded in and out over 0.8 s, and the ends of the
//! track are mirrored out first, as the authors' `demix()` does.

use std::path::Path;

use crate::roformer::{self, BINS, Stft};
use crate::{MlError, Result};

/// The model's sample rate.
pub const RATE: u32 = roformer::RATE;
/// Samples in one piece (8 s).
pub const CHUNK: usize = 352_800;
const STFT: Stft = Stft { n_fft: roformer::N_FFT, hop: 441, chunk: CHUNK, hann: true, normalized: false };
/// Spectrogram frames in one piece.
pub const FRAMES: usize = STFT.frames();

/// The model's input for one piece of planar stereo (`left`, `right`, `CHUNK` each):
/// `[4, BINS, FRAMES]` (left real, left imaginary, right real, right imaginary).
pub fn spectrum(left: &[f32], right: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(4 * BINS * FRAMES);
    for x in [left, right] {
        let (re, im) = STFT.forward(x);
        out.extend_from_slice(&re);
        out.extend_from_slice(&im);
    }
    out
}

/// Back from the model's output (`[4, BINS, FRAMES]`) to planar stereo, `CHUNK` samples
/// a side: the inverse of [`spectrum`].
pub fn waveform(spec: &[f32]) -> [Vec<f32>; 2] {
    let plane = BINS * FRAMES;
    [0, 1].map(|c| {
        STFT.inverse(&spec[2 * c * plane..(2 * c + 1) * plane], &spec[(2 * c + 1) * plane..(2 * c + 2) * plane])
    })
}

/// Takes the vocals out of one piece's spectrum.
pub trait VocalNet {
    /// `[4, BINS, FRAMES]` in and out.
    fn vocals(&mut self, spec: &[f32]) -> Result<Vec<f32>>;
}

/// The vocals of interleaved stereo `audio` at `sample_rate`, interleaved at the same
/// rate and length. `progress` gets 0..1 after each piece and returns false to stop.
pub fn vocals(
    model: &mut dyn VocalNet,
    sample_rate: u32,
    audio: &[f32],
    progress: impl FnMut(f32) -> bool,
) -> Result<Vec<f32>> {
    let mut stems = roformer::demix(
        CHUNK,
        sample_rate,
        audio,
        |left, right| {
            let out = model.vocals(&spectrum(left, right))?;
            if out.len() != 4 * BINS * FRAMES {
                return Err(MlError::Run(format!(
                    "the vocal model gave {} values, not {}",
                    out.len(),
                    4 * BINS * FRAMES
                )));
            }
            Ok(vec![waveform(&out)])
        },
        progress,
    )?;
    Ok(stems.pop().unwrap_or_default())
}

/// Mel-Band RoFormer loaded.
pub struct MelRoformer {
    #[cfg(feature = "onnx")]
    session: ort::session::Session,
}

impl MelRoformer {
    #[cfg(feature = "onnx")]
    pub fn load(path: &Path) -> Result<MelRoformer> {
        use ort::session::{Session, builder::GraphOptimizationLevel};
        if !path.is_file() {
            return Err(MlError::Missing);
        }
        use ort::execution_providers::CPUExecutionProvider;
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let e = |e: ort::Error| MlError::Run(e.to_string());
        // Without the runtime's memory arena and planned buffers a piece needs about 3 GB
        // at its peak instead of 5.4, at no cost in speed: this model is big enough that
        // it matters on an 8 GB computer.
        let session = Session::builder()
            .map_err(e)?
            .with_execution_providers([CPUExecutionProvider::default().with_arena_allocator(false).build()])
            .map_err(e)?
            .with_memory_pattern(false)
            .map_err(e)?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(e)?
            .with_intra_threads(threads)
            .map_err(e)?
            .commit_from_file(path)
            .map_err(e)?;
        Ok(MelRoformer { session })
    }

    #[cfg(not(feature = "onnx"))]
    pub fn load(_path: &Path) -> Result<MelRoformer> {
        Err(MlError::NoRuntime)
    }
}

impl VocalNet for MelRoformer {
    #[cfg(feature = "onnx")]
    fn vocals(&mut self, spec: &[f32]) -> Result<Vec<f32>> {
        use ort::value::Tensor;
        let e = |e: ort::Error| MlError::Run(e.to_string());
        let input = Tensor::from_array(([1usize, 4, BINS, FRAMES], spec.to_vec())).map_err(e)?;
        let out = self.session.run(ort::inputs!["mix_spec" => input]).map_err(e)?;
        let (_, y) = out["stems_spec"].try_extract_tensor::<f32>().map_err(e)?;
        Ok(y.to_vec())
    }

    #[cfg(not(feature = "onnx"))]
    fn vocals(&mut self, _spec: &[f32]) -> Result<Vec<f32>> {
        Err(MlError::NoRuntime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, hz: f64, phase: f64) -> Vec<f32> {
        (0..n).map(|i| (0.3 * (std::f64::consts::TAU * hz * i as f64 / RATE as f64 + phase).sin()) as f32).collect()
    }

    #[test]
    fn the_spectrum_turns_back_into_the_same_sound() {
        let (l, r) = (tone(CHUNK, 440.0, 0.0), tone(CHUNK, 1_234.5, 1.0));
        let [l2, r2] = waveform(&spectrum(&l, &r));
        let err = l.iter().zip(&l2).chain(r.iter().zip(&r2)).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(err < 1e-4, "{err}");
    }

    /// Stands in for the model: gives the input back, so the "vocals" are the track.
    struct Same;

    impl VocalNet for Same {
        fn vocals(&mut self, spec: &[f32]) -> Result<Vec<f32>> {
            Ok(spec.to_vec())
        }
    }

    #[test]
    fn pieces_join_without_a_seam() {
        // 21 s at 48 kHz: resampled, padded, read in six pieces and put back.
        let n = 21 * 48_000;
        let audio: Vec<f32> = (0..n)
            .flat_map(|i| {
                let t = i as f64 / 48_000.0;
                [
                    (0.3 * (std::f64::consts::TAU * 220.0 * t).sin()) as f32,
                    (0.2 * (std::f64::consts::TAU * 330.0 * t).cos()) as f32,
                ]
            })
            .collect();
        let mut calls = 0;
        let out = vocals(&mut Same, 48_000, &audio, |_| {
            calls += 1;
            true
        })
        .unwrap();
        assert_eq!(out.len(), audio.len());
        assert!(calls >= 6, "{calls}");
        // Away from the very ends (where resampling filters ring), the same sound.
        let err = (2_000..n - 2_000)
            .flat_map(|i| [(out[2 * i] - audio[2 * i]).abs(), (out[2 * i + 1] - audio[2 * i + 1]).abs()])
            .fold(0.0f32, f32::max);
        assert!(err < 2e-3, "{err}");
    }
}
