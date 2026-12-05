#!/usr/bin/env python3
"""Turn Slakh2100 into four-stem song folders for training.

Slakh2100 (CC BY 4.0) is 2,100 songs rendered from MIDI, one file per instrument:

    Track00001/metadata.yaml   which instrument each stem is
    Track00001/stems/S00.flac  mono, 44.1 kHz

This writes, for each song, the layout the trainer reads (the same one
`mixit stems-dataset` writes):

    Track00001/drums.flac bass.flac other.flac vocals.flac mixture.flac

Drums are the stems Slakh marks as drums, bass the ones in its "Bass" class, and
everything else is "other". Slakh has no singers, so vocals.flac is silence: the
trainer needs the file, and silence is the right answer for these songs.

Usage:
    python slakh_to_stems.py /data/slakh2100_flac_redux/train /data/stems/slakh-train
"""

import argparse
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
import soundfile as sf
import yaml

STEMS = ["vocals", "drums", "bass", "other"]
SAMPLE_RATE = 44100


def stem_for(info: dict) -> str:
    """Which of our stems one Slakh instrument belongs to."""
    if info.get("is_drum") or info.get("inst_class") == "Drums":
        return "drums"
    if info.get("inst_class") == "Bass":
        return "bass"
    return "other"


def convert(track: Path, out: Path) -> str:
    """Converts one song. Returns a line saying what happened."""
    dest = out / track.name
    if (dest / "mixture.flac").exists():
        return f"{track.name}: already done"
    meta = yaml.safe_load((track / "metadata.yaml").read_text())
    parts: dict[str, list[np.ndarray]] = {s: [] for s in STEMS}
    for name, info in (meta.get("stems") or {}).items():
        path = track / "stems" / f"{name}.flac"
        # Slakh lists stems it never rendered; those have no file.
        if not info.get("audio_rendered", True) or not path.exists():
            continue
        audio, rate = sf.read(path, dtype="float32", always_2d=True)
        if rate != SAMPLE_RATE:
            return f"{track.name}: skipped, {path.name} is {rate} Hz"
        parts[stem_for(info)].append(audio.mean(axis=1))
    length = max((len(a) for group in parts.values() for a in group), default=0)
    if length == 0:
        return f"{track.name}: skipped, no audio"

    summed = {}
    for stem, group in parts.items():
        total = np.zeros(length, dtype=np.float32)
        for a in group:
            total[: len(a)] += a
        summed[stem] = total
    mixture = sum(summed.values())
    # One gain for every stem keeps them adding up to the mixture.
    peak = float(np.abs(mixture).max())
    gain = min(1.0, 0.89 / peak) if peak > 0 else 1.0

    dest.mkdir(parents=True, exist_ok=True)
    for stem, audio in summed.items():
        stereo = np.stack([audio, audio], axis=1) * gain
        sf.write(dest / f"{stem}.flac", stereo, SAMPLE_RATE, subtype="PCM_16")
    # Written last: its presence marks the song as finished.
    sf.write(dest / "mixture.flac", np.stack([mixture, mixture], axis=1) * gain, SAMPLE_RATE, subtype="PCM_16")
    return f"{track.name}: {length / SAMPLE_RATE:.0f} s"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("slakh", type=Path, help="a Slakh split folder holding Track* folders")
    ap.add_argument("out", type=Path, help="where to write the song folders")
    ap.add_argument("--workers", type=int, default=4)
    args = ap.parse_args()

    tracks = sorted(p for p in args.slakh.iterdir() if (p / "metadata.yaml").exists())
    if not tracks:
        print(f"No Track folders with metadata.yaml in {args.slakh}", file=sys.stderr)
        return 1
    args.out.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(args.workers) as pool:
        for line in pool.map(convert, tracks, [args.out] * len(tracks)):
            print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
