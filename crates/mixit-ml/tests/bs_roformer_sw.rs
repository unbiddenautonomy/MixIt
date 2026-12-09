//! Runs the real best-quality stem splitter (BS-RoFormer SW) next to HTDemucs when that
//! model is there too. The model file is large, so this runs only when
//! `MIXIT_BS_ROFORMER_SW_MODEL` names it:
//!
//! ```sh
//! MIXIT_BS_ROFORMER_SW_MODEL=/path/to/bs_roformer_sw_6stem_fp16.onnx [MIXIT_HTDEMUCS_MODEL=…] [MIXIT_STEMS_SONG=/path/to/song-folder] cargo test -p mixit-ml --release --test bs_roformer_sw -- --nocapture
//! ```
//!
//! On a generated track, whose parts are known exactly, the drums and bass must come out
//! clean. The generated singer is a synthesiser, not a voice, and this model (trained on
//! real singers) leaves part of it with the melody, so its vocals are only reported
//! there. `MIXIT_STEMS_SONG` names a real song as a folder of `vocals`, `drums`, `bass`
//! and `other` files (the training layout, any format MixIt reads): 30 seconds of it,
//! from `MIXIT_STEMS_FROM` seconds in (60 if not given), are split and every part
//! scored, and there the vocals must be clean (pick a stretch with singing).

use mixit_core::{Key, Mode};
use mixit_generator::{STEM_PARTS, Style, TrackSpec, generate};
use mixit_ml::bs_roformer::{BsRoformerSw, split};
use mixit_ml::stems::HtDemucs;

/// Signal-to-distortion ratio of an estimate against the true part, in dB.
fn sdr(est: &[f32], truth: &[f32]) -> f64 {
    let e: f64 = truth.iter().map(|&v| (v as f64).powi(2)).sum();
    let err: f64 = est.iter().zip(truth).map(|(&a, &b)| ((a - b) as f64).powi(2)).sum();
    10.0 * (e.max(1e-12) / err.max(1e-12)).log10()
}

/// Splits `audio` (the sum of `truth`'s vocals, drums and bass and whatever else) with
/// the model, and HTDemucs when it is there, prints each part's score and gives the
/// model's scores back.
fn scores(model: &mut BsRoformerSw, sample_rate: u32, audio: &[f32], truth: [&[f32]; 3]) -> [f64; 3] {
    let t = std::time::Instant::now();
    let s = split(model, sample_rate, audio, |_| true).expect("splits");
    let secs = audio.len() as f64 / 2.0 / sample_rate as f64;
    eprintln!("{secs:.1} s of audio split in {:.1} s", t.elapsed().as_secs_f64());
    let other = std::env::var("MIXIT_HTDEMUCS_MODEL").ok().map(|h| {
        let mut demucs = HtDemucs::load(h.as_ref()).expect("loads");
        let d = mixit_ml::stems::split(&mut demucs, sample_rate, audio, |_| true).expect("splits");
        [d.vocals, d.drums, d.bass]
    });
    let mut out = [0.0; 3];
    for (i, est) in [&s.vocals, &s.drums, &s.bass].into_iter().enumerate() {
        out[i] = sdr(est, truth[i]);
        match &other {
            Some(d) => eprintln!("{}: {:.1} dB, HTDemucs {:.1} dB", STEM_PARTS[i], out[i], sdr(&d[i], truth[i])),
            None => eprintln!("{}: {:.1} dB", STEM_PARTS[i], out[i]),
        }
    }
    out
}

fn model() -> Option<BsRoformerSw> {
    let Ok(path) = std::env::var("MIXIT_BS_ROFORMER_SW_MODEL") else {
        eprintln!("MIXIT_BS_ROFORMER_SW_MODEL not set: skipping");
        return None;
    };
    Some(BsRoformerSw::load(path.as_ref()).expect("model loads"))
}

#[test]
fn splits_a_generated_track_cleanly() {
    let Some(mut model) = model() else { return };
    let mut spec = TrackSpec::short(Style::House, 124.0, Key::new(9, Mode::Minor));
    spec.vocals = true;
    let g = generate(&spec);
    // 20 s from where the singer is in keeps the run short on a small machine.
    let from = (g.truth.vocals.first().map_or(0.0, |v| v.0) * g.sample_rate as f64) as usize * 2;
    let to = (from + 20 * g.sample_rate as usize * 2).min(g.audio.len());
    let truth = [0, 1, 2].map(|i| &g.stems[i][from..to]);
    let [_, drums, bass] = scores(&mut model, g.sample_rate, &g.audio[from..to], truth);
    assert!(drums > 10.0, "drums {drums:.1} dB");
    assert!(bass > 10.0, "bass {bass:.1} dB");
}

#[test]
fn splits_a_real_song_cleanly() {
    let Ok(folder) = std::env::var("MIXIT_STEMS_SONG") else {
        eprintln!("MIXIT_STEMS_SONG not set: skipping");
        return;
    };
    let Some(mut model) = model() else { return };
    let from: f64 = std::env::var("MIXIT_STEMS_FROM").ok().and_then(|s| s.parse().ok()).unwrap_or(60.0);
    let mut rate = 0;
    let parts: Vec<Vec<f32>> = ["vocals", "drums", "bass", "other"]
        .iter()
        .map(|name| {
            let file = std::fs::read_dir(&folder)
                .expect("the song folder opens")
                .flatten()
                .map(|e| e.path())
                .find(|p| p.file_stem().is_some_and(|s| s == *name))
                .unwrap_or_else(|| panic!("no {name} file in {folder}"));
            let d = mixit_io::decode_file(&file).expect("the part reads");
            rate = d.sample_rate;
            let a = ((from * rate as f64) as usize * 2).min(d.data.len());
            let b = (a + 30 * rate as usize * 2).min(d.data.len());
            d.data[a..b].to_vec()
        })
        .collect();
    let n = parts.iter().map(Vec::len).min().unwrap_or(0);
    assert!(n > rate as usize * 2 * 5, "less than 5 s of the song from {from} s in");
    let mix: Vec<f32> = (0..n).map(|i| parts.iter().map(|p| p[i]).sum()).collect();
    // Half a minute of a real song can have next to no bass or drums in it, which no
    // score can be asked of, so only the voice is.
    let [vocals, _, _] = scores(&mut model, rate, &mix, [&parts[0][..n], &parts[1][..n], &parts[2][..n]]);
    assert!(vocals > 6.0, "vocals {vocals:.1} dB");
}
