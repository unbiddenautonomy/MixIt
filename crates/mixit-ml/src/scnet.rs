//! SCNet, a four-stem splitter (drums, bass, other, vocals), as
//! `training/stems/export_scnet_onnx.py` exports it: the model we train ourselves is an
//! SCNet, and so is SCNet XL IHF, the best published four-stem model with a clear
//! licence (MIT, trained only on MUSDB18-HQ). MixIt keeps its vocals, drums and bass;
//! melody is still the track minus those three.
//!
//! The ONNX graph is the network between the model's STFT and inverse STFT, so both are
//! done in [`crate::roformer`] the way SCNet's own code does them: 4096 points every
//! 1024 samples, no window, scaled. A track is read in 11 s pieces every 5.5 s, each
//! with silence added at its end until its frame count is even (the network takes a
//! Fourier transform along time, which wants that), as the model was trained.

use std::path::Path;

use crate::roformer::{self, Stft};
use crate::stems::Stems;
use crate::{MlError, Result};

/// Samples in one piece (11 s): the length the model was trained and exported at.
pub const CHUNK: usize = 485_100;
/// The piece with silence at its end up to 475 hops.
const PADDED: usize = 486_400;
const STFT: Stft = Stft { n_fft: 4096, hop: 1024, chunk: PADDED, hann: false, normalized: true };
/// Spectrogram frames in one piece.
pub const FRAMES: usize = STFT.frames();
/// Frequency bins in each frame.
pub const BINS: usize = STFT.bins();
/// The real or the imaginary part of one channel: `BINS × FRAMES`.
const PLANE: usize = BINS * FRAMES;

/// The model's output order.
const DRUMS: usize = 0;
const BASS: usize = 1;
const VOCALS: usize = 3;
pub const MODEL_STEMS: usize = 4;

/// Runs the network on one piece's spectrum.
pub trait SpecNet {
    /// `spec` is `[4, BINS, FRAMES]`: left real, left imaginary, right real, right
    /// imaginary. Gives back the same four for every stem, `[MODEL_STEMS × 4, BINS,
    /// FRAMES]`.
    fn stems(&mut self, spec: &[f32]) -> Result<Vec<f32>>;
}

/// Splits interleaved stereo `audio` at `sample_rate` with `model`. `progress` gets
/// 0..1 after each piece and returns false to stop.
pub fn split(
    model: &mut dyn SpecNet,
    sample_rate: u32,
    audio: &[f32],
    progress: impl FnMut(f32) -> bool,
) -> Result<Stems> {
    let mut padded = vec![0.0f32; PADDED];
    let parts = roformer::demix(
        CHUNK,
        sample_rate,
        audio,
        |left, right| {
            let mut spec = Vec::with_capacity(4 * PLANE);
            for x in [left, right] {
                padded[..CHUNK].copy_from_slice(x);
                let (re, im) = STFT.forward(&padded);
                spec.extend(re);
                spec.extend(im);
            }
            let out = model.stems(&spec)?;
            let want = MODEL_STEMS * 4 * PLANE;
            if out.len() != want {
                return Err(MlError::Run(format!("the model gave {} values, not {want}", out.len())));
            }
            Ok([VOCALS, DRUMS, BASS]
                .into_iter()
                .map(|stem| {
                    [0, 1].map(|c| {
                        let at = (stem * 4 + c * 2) * PLANE;
                        let mut y = STFT.inverse(&out[at..at + PLANE], &out[at + PLANE..at + 2 * PLANE]);
                        y.truncate(CHUNK);
                        y
                    })
                })
                .collect())
        },
        progress,
    )?;
    let Ok([vocals, drums, bass]) = <[Vec<f32>; 3]>::try_from(parts) else {
        return Err(MlError::Run("the model gave the wrong number of stems".into()));
    };
    Ok(Stems { vocals, drums, bass })
}

/// An exported SCNet loaded.
pub struct Scnet {
    #[cfg(feature = "onnx")]
    session: ort::session::Session,
}

impl Scnet {
    /// Loads the model file. It uses all but one of the processor's cores, so the audio
    /// thread always has one to itself.
    #[cfg(feature = "onnx")]
    pub fn load(path: &Path) -> Result<Scnet> {
        Ok(Scnet { session: roformer::session(path, roformer::spare_threads())? })
    }

    #[cfg(not(feature = "onnx"))]
    pub fn load(_path: &Path) -> Result<Scnet> {
        Err(MlError::NoRuntime)
    }
}

impl SpecNet for Scnet {
    #[cfg(feature = "onnx")]
    fn stems(&mut self, spec: &[f32]) -> Result<Vec<f32>> {
        use ort::value::Tensor;
        let e = |e: ort::Error| MlError::Run(e.to_string());
        let input = Tensor::from_array(([1usize, 4, BINS, FRAMES], spec.to_vec())).map_err(e)?;
        let out = self.session.run(ort::inputs!["spec" => input]).map_err(e)?;
        let (_, y) = out["out_spec"].try_extract_tensor::<f32>().map_err(e)?;
        Ok(y.to_vec())
    }

    #[cfg(not(feature = "onnx"))]
    fn stems(&mut self, _spec: &[f32]) -> Result<Vec<f32>> {
        Err(MlError::NoRuntime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for the model: the left channel alone is the drums, the right alone
    /// the vocals, and the bass is half the track.
    struct Fake {
        calls: usize,
    }

    impl SpecNet for Fake {
        fn stems(&mut self, spec: &[f32]) -> Result<Vec<f32>> {
            self.calls += 1;
            let mut out = vec![0.0f32; MODEL_STEMS * 4 * PLANE];
            let (left, right) = spec.split_at(2 * PLANE);
            out[DRUMS * 4 * PLANE..][..2 * PLANE].copy_from_slice(left);
            out[(VOCALS * 4 + 2) * PLANE..][..2 * PLANE].copy_from_slice(right);
            for (o, v) in out[BASS * 4 * PLANE..][..4 * PLANE].iter_mut().zip(spec) {
                *o = 0.5 * v;
            }
            Ok(out)
        }
    }

    #[test]
    fn the_piece_is_the_length_the_model_was_exported_at() {
        assert_eq!((FRAMES, BINS), (476, 2049));
    }

    #[test]
    fn each_stem_comes_back_from_its_own_place_in_the_output() {
        // 30 s at 48 kHz: resampled, read in several pieces and put back.
        let sr = 48_000;
        let frames = sr as usize * 30;
        let audio: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let t = i as f32 / sr as f32;
                [(t * 220.0 * std::f32::consts::TAU).sin() * 0.5, (t * 330.0 * std::f32::consts::TAU).sin() * 0.25]
            })
            .collect();
        let mut fake = Fake { calls: 0 };
        let mut seen = Vec::new();
        let s = split(&mut fake, sr, &audio, |p| {
            seen.push(p);
            true
        })
        .unwrap();
        assert!(fake.calls >= 5, "{}", fake.calls);
        assert_eq!(seen.last(), Some(&1.0));
        assert_eq!(s.drums.len(), audio.len());
        let mut worst = 0.0f32;
        for i in 2_000..frames - 2_000 {
            let (l, r) = (audio[2 * i], audio[2 * i + 1]);
            // Drums: the left channel only. Vocals: the right only. Bass: half of both.
            worst = worst.max((s.drums[2 * i] - l).abs()).max(s.drums[2 * i + 1].abs());
            worst = worst.max(s.vocals[2 * i].abs()).max((s.vocals[2 * i + 1] - r).abs());
            worst = worst.max((s.bass[2 * i] - 0.5 * l).abs()).max((s.bass[2 * i + 1] - 0.5 * r).abs());
        }
        assert!(worst < 5e-3, "{worst}");
    }

    #[test]
    fn stops_when_asked() {
        let audio = vec![0.1f32; 2 * roformer::RATE as usize * 40];
        let mut fake = Fake { calls: 0 };
        assert!(matches!(split(&mut fake, roformer::RATE, &audio, |_| false), Err(MlError::Cancelled)));
        assert_eq!(fake.calls, 1);
    }
}
