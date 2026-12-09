//! The spectrum steps and piece-by-piece reading that the spectrum-in, spectrum-out
//! models share (the RoFormers and SCNet).
//!
//! These models are exported to ONNX without their STFT and inverse STFT (the ONNX
//! runtime has no complex numbers), so both are done here exactly as the models'
//! training code does them: `torch.stft`, centred with reflect padding, at the model's
//! size and hop, with a periodic Hann window as long as the transform or none, and
//! scaled or not, as the model was trained. A track is read in pieces of the model's fixed length, a
//! new piece every half piece, each faded in and out over a tenth of its length, with
//! the ends of the track mirrored out first, as ZFTurbo's `demix()` does.
//!
//! [`crate::vocal_split`] (Kim's Mel-Band RoFormer, vocals only), [`crate::bs_roformer`]
//! (BS-RoFormer SW, six stems) and [`crate::scnet`] (SCNet XL IHF, four stems) all go
//! through here.

use crate::{MlError, Result};

/// The rate every model here works at.
pub const RATE: u32 = 44_100;
/// The transform size the RoFormers use, and its bins.
pub const N_FFT: usize = 2048;
pub const BINS: usize = N_FFT / 2 + 1;

/// The model's STFT: its size, its hop and the fixed piece length it was exported at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stft {
    /// Points in each transform (and in its window).
    pub n_fft: usize,
    pub hop: usize,
    /// Samples in one piece.
    pub chunk: usize,
    /// A periodic Hann window, or none at all (what `torch.stft` does when it is given
    /// no window, which is how SCNet was trained).
    pub hann: bool,
    /// Whether the spectrum is scaled by `1 / sqrt(n_fft)`, as `torch.stft` does with
    /// `normalized=True`.
    pub normalized: bool,
}

/// Mirrors `x` at its ends (without repeating the end sample), for index `i` from
/// `-len` to `2 len`.
pub(crate) fn reflect(x: &[f32], i: isize) -> f32 {
    let n = x.len() as isize;
    if n < 2 {
        return x.first().copied().unwrap_or(0.0);
    }
    let mut i = i;
    while i < 0 || i >= n {
        if i < 0 {
            i = -i;
        }
        if i >= n {
            i = 2 * (n - 1) - i;
        }
    }
    x[i as usize]
}

/// Opens a model file for running on the processor with `threads` threads, without the
/// runtime's memory arena and planned buffers: for models this size they hold several
/// GB more than a piece needs at its peak, at no gain in speed.
#[cfg(feature = "onnx")]
pub(crate) fn session(path: &std::path::Path, threads: usize) -> Result<ort::session::Session> {
    use ort::execution_providers::CPUExecutionProvider;
    use ort::session::{Session, builder::GraphOptimizationLevel};
    if !path.is_file() {
        return Err(MlError::Missing);
    }
    let e = |e: ort::Error| MlError::Run(e.to_string());
    Session::builder()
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
        .map_err(e)
}

/// All but one of the processor's cores, so the audio thread always has one to itself.
#[cfg(feature = "onnx")]
pub(crate) fn spare_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1))
}

impl Stft {
    /// Spectrogram frames in one piece.
    pub const fn frames(&self) -> usize {
        self.chunk / self.hop + 1
    }

    /// Frequency bins in each frame.
    pub const fn bins(&self) -> usize {
        self.n_fft / 2 + 1
    }

    fn window(&self) -> Vec<f64> {
        let n = self.n_fft;
        if !self.hann {
            return vec![1.0; n];
        }
        (0..n).map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos()).collect()
    }

    fn scale(&self) -> f64 {
        if self.normalized { 1.0 / (self.n_fft as f64).sqrt() } else { 1.0 }
    }

    /// One channel of one piece (`chunk` samples) to its spectrum: real and imaginary
    /// parts, each `bins × frames`, bin-major (`f * frames + t`).
    pub fn forward(&self, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (frames, bins, scale) = (self.frames(), self.bins(), self.scale());
        let window = self.window();
        let mut planner = realfft::RealFftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(self.n_fft);
        let mut buf = fft.make_input_vec();
        let mut spec = fft.make_output_vec();
        let mut re = vec![0.0f32; bins * frames];
        let mut im = vec![0.0f32; bins * frames];
        for t in 0..frames {
            let start = (t * self.hop) as isize - (self.n_fft / 2) as isize;
            for (k, v) in buf.iter_mut().enumerate() {
                *v = reflect(x, start + k as isize) as f64 * window[k];
            }
            fft.process(&mut buf, &mut spec).expect("sizes match the plan");
            for (f, z) in spec.iter().enumerate() {
                re[f * frames + t] = (z.re * scale) as f32;
                im[f * frames + t] = (z.im * scale) as f32;
            }
        }
        (re, im)
    }

    /// Back from one channel's spectrum (as [`Stft::forward`] lays it out) to `chunk`
    /// samples: overlap-added with the window and divided by the sum of its squares, as
    /// `torch.istft` does.
    pub fn inverse(&self, re: &[f32], im: &[f32]) -> Vec<f32> {
        let (frames, bins, n_fft) = (self.frames(), self.bins(), self.n_fft);
        // Undoes the forward scaling and the transform's own gain in one.
        let gain = 1.0 / (self.scale() * n_fft as f64);
        let window = self.window();
        let mut planner = realfft::RealFftPlanner::<f64>::new();
        let ifft = planner.plan_fft_inverse(n_fft);
        let mut z = ifft.make_input_vec();
        let mut buf = ifft.make_output_vec();
        let padded = self.chunk + n_fft;
        let mut wsum = vec![0.0f64; padded];
        let mut acc = vec![0.0f64; padded];
        for t in 0..frames {
            for (f, v) in z.iter_mut().enumerate() {
                v.re = re[f * frames + t] as f64;
                v.im = im[f * frames + t] as f64;
            }
            // A real signal's spectrum has no imaginary part at 0 Hz and at Nyquist.
            z[0].im = 0.0;
            z[bins - 1].im = 0.0;
            ifft.process(&mut z, &mut buf).expect("sizes match the plan");
            for (k, (v, w)) in buf.iter().zip(&window).enumerate() {
                acc[t * self.hop + k] += v * gain * w;
                wsum[t * self.hop + k] += w * w;
            }
        }
        (0..self.chunk)
            .map(|i| {
                let j = i + n_fft / 2;
                if wsum[j] > 1e-11 { (acc[j] / wsum[j]) as f32 } else { 0.0 }
            })
            .collect()
    }
}

/// The weight of sample `i` of a piece of `chunk` samples: a linear fade in and out over
/// a tenth of the piece, except at the very start of the first piece and the end of the
/// last.
fn weight(i: usize, chunk: usize, first: bool, last: bool) -> f32 {
    let fade = chunk / 10;
    if !first && i < fade {
        return i as f32 / (fade - 1) as f32;
    }
    if !last && i >= chunk - fade {
        return (chunk - 1 - i) as f32 / (fade - 1) as f32;
    }
    1.0
}

/// Runs a model over interleaved stereo `audio` at `sample_rate` a piece at a time and
/// joins its pieces. `run` gets one piece as planar stereo (`chunk` samples a side) and
/// gives back the stems wanted, each planar stereo of the same length; the result is
/// those stems, interleaved at the track's rate and length. `progress` gets 0..1 after
/// each piece and returns false to stop.
pub fn demix(
    chunk: usize,
    sample_rate: u32,
    audio: &[f32],
    mut run: impl FnMut(&[f32], &[f32]) -> Result<Vec<[Vec<f32>; 2]>>,
    mut progress: impl FnMut(f32) -> bool,
) -> Result<Vec<Vec<f32>>> {
    let frames = audio.len() / 2;
    let step = chunk / 2;
    let resampled;
    let at_rate: &[f32] = if sample_rate == RATE {
        audio
    } else {
        resampled =
            mixit_io::resample_interleaved(audio, 2, sample_rate, RATE).map_err(|e| MlError::Run(e.to_string()))?;
        &resampled
    };
    let n0 = at_rate.len() / 2;
    let planar: [Vec<f32>; 2] = [0, 1].map(|c| (0..n0).map(|i| at_rate[2 * i + c]).collect());
    // The ends mirrored out by the part of a piece that isn't the next one's, so every
    // sample of the track is heard in the middle of some piece.
    let border = chunk - step;
    let padded = n0 > 2 * border;
    let mix: [Vec<f32>; 2] = if padded {
        planar.map(|x| (0..n0 + 2 * border).map(|i| reflect(&x, i as isize - border as isize)).collect())
    } else {
        planar
    };
    let n = mix[0].len();
    let starts: Vec<usize> = (0..n).step_by(step).collect();
    let mut sums: Vec<[Vec<f32>; 2]> = Vec::new();
    let mut count = vec![0.0f32; n];
    let mut piece = [vec![0.0f32; chunk], vec![0.0f32; chunk]];
    for (k, &start) in starts.iter().enumerate() {
        let len = chunk.min(n - start);
        for c in 0..2 {
            let part = &mix[c][start..start + len];
            for i in 0..chunk {
                piece[c][i] = if i < len {
                    part[i]
                } else if len > chunk / 2 + 1 {
                    // A short last piece is mirrored out to length, else filled with silence.
                    reflect(part, i as isize)
                } else {
                    0.0
                };
            }
        }
        let out = run(&piece[0], &piece[1])?;
        if sums.is_empty() {
            sums = out.iter().map(|_| [vec![0.0f32; n], vec![0.0f32; n]]).collect();
        }
        if out.len() != sums.len() || out.iter().any(|s| s[0].len() != chunk || s[1].len() != chunk) {
            return Err(MlError::Run("the model gave pieces of the wrong size".into()));
        }
        let (first, last) = (k == 0, start + chunk >= n);
        for i in 0..len {
            let w = weight(i, chunk, first, last);
            for (sum, y) in sums.iter_mut().zip(&out) {
                for c in 0..2 {
                    sum[c][start + i] += y[c][i] * w;
                }
            }
            count[start + i] += w;
        }
        if !progress((k + 1) as f32 / starts.len() as f32) {
            return Err(MlError::Cancelled);
        }
    }
    let off = if padded { border } else { 0 };
    sums.into_iter()
        .map(|sum| {
            let mut out = vec![0.0f32; 2 * n0];
            for i in 0..n0 {
                let w = count[off + i].max(1e-8);
                out[2 * i] = sum[0][off + i] / w;
                out[2 * i + 1] = sum[1][off + i] / w;
            }
            if sample_rate != RATE {
                out = mixit_io::resample_interleaved(&out, 2, RATE, sample_rate)
                    .map_err(|e| MlError::Run(e.to_string()))?;
            }
            out.resize(2 * frames, 0.0);
            Ok(out)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize, hz: f64, phase: f64) -> Vec<f32> {
        (0..n).map(|i| (0.3 * (std::f64::consts::TAU * hz * i as f64 / RATE as f64 + phase).sin()) as f32).collect()
    }

    #[test]
    fn the_spectrum_turns_back_into_the_same_sound_at_any_size_and_hop() {
        for stft in [
            Stft { n_fft: N_FFT, hop: 441, chunk: 352_800, hann: true, normalized: false },
            Stft { n_fft: N_FFT, hop: 512, chunk: 176_400, hann: true, normalized: false },
            Stft { n_fft: 4096, hop: 1024, chunk: 486_400, hann: false, normalized: true },
        ] {
            let x = tone(stft.chunk, 1_234.5, 1.0);
            let (re, im) = stft.forward(&x);
            assert_eq!(re.len(), stft.bins() * stft.frames());
            let y = stft.inverse(&re, &im);
            let err = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
            assert!(err < 1e-4, "hop {}: {err}", stft.hop);
        }
    }

    #[test]
    fn a_scaled_spectrum_is_the_plain_one_over_the_root_of_its_size() {
        let plain = Stft { n_fft: 4096, hop: 1024, chunk: 20_480, hann: false, normalized: false };
        let scaled = Stft { normalized: true, ..plain };
        let x = tone(plain.chunk, 440.0, 0.3);
        let (a, _) = plain.forward(&x);
        let (b, _) = scaled.forward(&x);
        let worst = a.iter().zip(&b).map(|(a, b)| (a / 64.0 - b).abs()).fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
    }

    #[test]
    fn pieces_join_without_a_seam_for_every_stem() {
        // 21 s at 48 kHz: resampled, padded, read in pieces and put back. The "model"
        // gives the piece back as one stem and its negative as another.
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
        let out = demix(
            176_400,
            48_000,
            &audio,
            |l, r| Ok(vec![[l.to_vec(), r.to_vec()], [l.iter().map(|v| -v).collect(), r.iter().map(|v| -v).collect()]]),
            |_| {
                calls += 1;
                true
            },
        )
        .unwrap();
        assert_eq!(out.len(), 2);
        assert!(calls >= 10, "{calls}");
        for (s, sign) in out.iter().zip([1.0f32, -1.0]) {
            assert_eq!(s.len(), audio.len());
            // Away from the very ends (where resampling filters ring), the same sound.
            let err = (4_000..2 * n - 4_000).map(|i| (s[i] - sign * audio[i]).abs()).fold(0.0f32, f32::max);
            assert!(err < 2e-3, "{err}");
        }
    }
}
