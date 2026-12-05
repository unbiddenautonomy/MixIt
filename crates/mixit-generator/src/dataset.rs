//! Random songs for training a stem splitter.
//!
//! [`song_spec`] picks a style, tempo, key, arrangement and singer for song number
//! `index` of a dataset, from a dataset seed. The same seed and index always give the
//! same song, so a dataset can be rebuilt, extended or split across machines without
//! storing the audio. Each song's stems come from [`crate::generate`] and add up to the
//! mix exactly, which is the ground truth a separation model learns from.

use mixit_core::{Key, Mode};

use crate::{Rng, Section, SectionKind, Style, TrackSpec};

/// The stem names a separation model is trained on, in [`crate::STEM_PARTS`] order.
/// The generator's "melody" (chords and lead) is the "other" stem in the standard
/// four-stem layout.
pub const TRAINING_STEMS: [&str; 4] = ["vocals", "drums", "bass", "other"];

const STYLES: [Style; 5] = [Style::House, Style::Techno, Style::Trance, Style::DrumAndBass, Style::HipHop];

/// The tempo range each style is usually played at (BPM).
fn tempo_range(style: Style) -> (f64, f64) {
    match style {
        Style::House => (118.0, 128.0),
        Style::Techno => (125.0, 140.0),
        Style::Trance => (132.0, 142.0),
        Style::DrumAndBass => (165.0, 176.0),
        Style::HipHop => (80.0, 100.0),
    }
}

/// Song `index` of the dataset made from `seed`. Songs run 32 to 64 bars (about a
/// minute at house tempo), long enough for the 6 to 12 second pieces training reads,
/// short enough that thousands fit on one disk.
pub fn song_spec(seed: u64, index: u64) -> TrackSpec {
    let mut rng = Rng::new(seed ^ index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let style = STYLES[rng.below(STYLES.len() as u32) as usize];
    let (lo, hi) = tempo_range(style);
    let bpm = (lo + (hi - lo) * rng.next_f32() as f64).round();
    let mode = if rng.below(3) == 0 { Mode::Major } else { Mode::Minor };
    let key = Key::new(rng.below(12) as u8, mode);

    // An intro, then build/drop/breakdown phrases in a random order, then an outro.
    use SectionKind::*;
    let phrase = |rng: &mut Rng| if rng.below(2) == 0 { 8 } else { 16 };
    let mut sections = vec![Section { kind: Intro, bars: if rng.below(2) == 0 { 4 } else { 8 } }];
    let mut bars: u32 = sections[0].bars;
    while bars < 32 + rng.below(25) {
        let kind = [Build, Drop, Drop, Breakdown][rng.below(4) as usize];
        let b = phrase(&mut rng);
        sections.push(Section { kind, bars: b });
        bars += b;
    }
    sections.push(Section { kind: Outro, bars: 4 });

    TrackSpec {
        style,
        bpm,
        end_bpm: None,
        key,
        sample_rate: 44_100,
        sections,
        lead_in: 0.0,
        swing: if style == Style::HipHop { 0.1 + 0.3 * rng.next_f32() as f64 } else { 0.15 * rng.next_f32() as f64 },
        seed: rng.next_u32() as u64 | (rng.next_u32() as u64) << 32,
        // Three songs in four have a singer; the rest teach the model that silence in
        // the vocal stem is a valid answer.
        vocals: rng.below(4) != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate;

    #[test]
    fn same_seed_and_index_give_the_same_song() {
        assert_eq!(song_spec(7, 3), song_spec(7, 3));
        assert_ne!(song_spec(7, 3), song_spec(7, 4));
        assert_ne!(song_spec(7, 3), song_spec(8, 3));
    }

    #[test]
    fn songs_vary_and_stay_in_range() {
        let specs: Vec<TrackSpec> = (0..200).map(|i| song_spec(1, i)).collect();
        for s in &specs {
            let (lo, hi) = tempo_range(s.style);
            assert!(s.bpm >= lo && s.bpm <= hi, "{:?} at {}", s.style, s.bpm);
            let bars: u32 = s.sections.iter().map(|x| x.bars).sum();
            assert!((36..=80).contains(&bars), "{bars} bars");
        }
        for style in STYLES {
            assert!(specs.iter().any(|s| s.style == style), "no {style:?}");
        }
        let sung = specs.iter().filter(|s| s.vocals).count();
        assert!((120..=180).contains(&sung), "{sung} of 200 sung");
    }

    #[test]
    fn a_dataset_song_has_stems_that_add_up() {
        let g = generate(&song_spec(1, 0));
        let worst = (0..g.audio.len())
            .map(|i| (g.audio[i] - g.stems.iter().map(|s| s[i]).sum::<f32>()).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
    }
}
