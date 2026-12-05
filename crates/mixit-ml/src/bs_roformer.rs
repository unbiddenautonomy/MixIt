//! The best-quality stem splitter: BS-RoFormer SW, a large band-split RoFormer that
//! splits a track into six parts (bass, drums, other, vocals, guitar, piano). On the
//! public Multisong test it scores about 3 dB above HTDemucs on every stem, and it is
//! several times slower: minutes a track, not seconds. MixIt keeps its vocals, drums and
//! bass; melody is still the track minus those three, so guitar and piano stay in it.
//!
//! The ONNX graph is the network between the model's STFT and inverse STFT, so both are
//! done in [`crate::roformer`] (hop 512). A track is read in 4 s pieces every 2 s, each
//! faded in and out over 0.4 s, with the ends of the track mirrored out first.
//!
//! Nobody has said who trained these weights or on what, and they carry no licence (see
//! [`crate::models::BS_ROFORMER_SW`]). That is acceptable for a personal app and nothing
//! depends on them: the setting is off by default and HTDemucs is the fallback.

use std::path::Path;

use crate::roformer::{self, BINS, Stft};
use crate::stems::Stems;
use crate::{MlError, Result};

/// Samples in one piece (4 s): the length the graph was exported at.
pub const CHUNK: usize = 176_400;
const STFT: Stft = Stft { hop: 512, chunk: CHUNK };
/// Spectrogram frames in one piece.
pub const FRAMES: usize = STFT.frames();
/// One channel of one stem: `BINS × FRAMES`.
const PLANE: usize = BINS * FRAMES;

/// The model's output order.
const BASS: usize = 0;
const DRUMS: usize = 1;
const VOCALS: usize = 3;
pub const MODEL_STEMS: usize = 6;

/// Runs the network on one piece's spectrum.
pub trait StemNet {
    /// `re` and `im` are `[2, BINS, FRAMES]` (left, right). Gives back the real and the
    /// imaginary parts of every stem's spectrum, each `[MODEL_STEMS, 2, BINS, FRAMES]`.
    fn stems(&mut self, re: &[f32], im: &[f32]) -> Result<(Vec<f32>, Vec<f32>)>;
}

/// Splits interleaved stereo `audio` at `sample_rate` with `model`. `progress` gets
/// 0..1 after each piece and returns false to stop.
pub fn split(
    model: &mut dyn StemNet,
    sample_rate: u32,
    audio: &[f32],
    progress: impl FnMut(f32) -> bool,
) -> Result<Stems> {
    let parts = roformer::demix(
        CHUNK,
        sample_rate,
        audio,
        |left, right| {
            let (lr, li) = STFT.forward(left);
            let (rr, ri) = STFT.forward(right);
            let (re, im) = model.stems(&[lr, rr].concat(), &[li, ri].concat())?;
            let want = MODEL_STEMS * 2 * PLANE;
            if re.len() != want || im.len() != want {
                return Err(MlError::Run(format!("the model gave {} and {} values, not {want}", re.len(), im.len())));
            }
            Ok([VOCALS, DRUMS, BASS]
                .into_iter()
                .map(|stem| {
                    [0, 1].map(|c| {
                        let at = (stem * 2 + c) * PLANE;
                        STFT.inverse(&re[at..at + PLANE], &im[at..at + PLANE])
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

/// BS-RoFormer SW loaded.
pub struct BsRoformerSw {
    #[cfg(feature = "onnx")]
    session: ort::session::Session,
}

impl BsRoformerSw {
    /// Loads the model file. It uses all but one of the processor's cores, so the audio
    /// thread always has one to itself.
    #[cfg(feature = "onnx")]
    pub fn load(path: &Path) -> Result<BsRoformerSw> {
        use ort::execution_providers::CPUExecutionProvider;
        use ort::session::{Session, builder::GraphOptimizationLevel};
        if !path.is_file() {
            return Err(MlError::Missing);
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1));
        let e = |e: ort::Error| MlError::Run(e.to_string());
        // Without the runtime's memory arena and planned buffers a piece peaks at about
        // 3.4 GB; with them this model does not fit in a 16 GB computer's free memory.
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
        Ok(BsRoformerSw { session })
    }

    #[cfg(not(feature = "onnx"))]
    pub fn load(_path: &Path) -> Result<BsRoformerSw> {
        Err(MlError::NoRuntime)
    }
}

impl StemNet for BsRoformerSw {
    #[cfg(feature = "onnx")]
    fn stems(&mut self, re: &[f32], im: &[f32]) -> Result<(Vec<f32>, Vec<f32>)> {
        use ort::value::Tensor;
        let e = |e: ort::Error| MlError::Run(e.to_string());
        let shape = [1usize, 2, BINS, FRAMES];
        let re = Tensor::from_array((shape, re.to_vec())).map_err(e)?;
        let im = Tensor::from_array((shape, im.to_vec())).map_err(e)?;
        let out = self.session.run(ort::inputs!["spec_real" => re, "spec_imag" => im]).map_err(e)?;
        let (_, r) = out["out_spec_real"].try_extract_tensor::<f32>().map_err(e)?;
        let (_, i) = out["out_spec_imag"].try_extract_tensor::<f32>().map_err(e)?;
        Ok((r.to_vec(), i.to_vec()))
    }

    #[cfg(not(feature = "onnx"))]
    fn stems(&mut self, _re: &[f32], _im: &[f32]) -> Result<(Vec<f32>, Vec<f32>)> {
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

    impl StemNet for Fake {
        fn stems(&mut self, re: &[f32], im: &[f32]) -> Result<(Vec<f32>, Vec<f32>)> {
            self.calls += 1;
            let build = |x: &[f32]| {
                let mut out = vec![0.0f32; MODEL_STEMS * 2 * PLANE];
                let (left, right) = x.split_at(PLANE);
                out[DRUMS * 2 * PLANE..][..PLANE].copy_from_slice(left);
                out[(VOCALS * 2 + 1) * PLANE..][..PLANE].copy_from_slice(right);
                for (o, v) in out[BASS * 2 * PLANE..][..2 * PLANE].iter_mut().zip(x) {
                    *o = 0.5 * v;
                }
                out
            };
            Ok((build(re), build(im)))
        }
    }

    #[test]
    fn each_stem_comes_back_from_its_own_place_in_the_output() {
        // 11 s at 48 kHz: resampled, read in several pieces and put back.
        let sr = 48_000;
        let frames = sr as usize * 11;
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
        let audio = vec![0.1f32; 2 * roformer::RATE as usize * 30];
        let mut fake = Fake { calls: 0 };
        assert!(matches!(split(&mut fake, roformer::RATE, &audio, |_| false), Err(MlError::Cancelled)));
        assert_eq!(fake.calls, 1);
    }
}
