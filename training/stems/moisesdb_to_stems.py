#!/usr/bin/env python3
"""Turn MoisesDB into four-stem song folders for training.

MoisesDB (non-commercial) is 240 songs, each split into instruments, each instrument
into one or more recorded tracks:

    <song id>/data.json
    <song id>/vocals/<track id>.wav
    <song id>/drums/<track id>.wav
    <song id>/guitar/<track id>.wav
    ...

This writes, for each song, the layout the trainer reads (the same one
`mixit stems-dataset` and slakh_to_stems.py write):

    <song id>/vocals.flac drums.flac bass.flac other.flac mixture.flac

Vocals and bass keep their own folders, drums takes "drums" and "percussion", and every
other instrument goes into "other".

Usage:
    python moisesdb_to_stems.py /data/moisesdb/moisesdb_v0.1 /data/stems/moisesdb
"""

import argparse
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
import soundfile as sf

STEMS = ["vocals", "drums", "bass", "other"]
SAMPLE_RATE = 44100


def stem_for(folder: str) -> str:
    """Which of our stems one MoisesDB instrument folder belongs to."""
    name = folder.lower()
    if name == "vocals":
        return "vocals"
    if name in ("drums", "percussion"):
        return "drums"
    if name == "bass":
        return "bass"
    return "other"


def read_stereo(path: Path) -> np.ndarray | str:
    audio, rate = sf.read(path, dtype="float32", always_2d=True)
    if rate != SAMPLE_RATE:
        return f"{path.name} is {rate} Hz"
    if audio.shape[1] == 1:
        audio = np.repeat(audio, 2, axis=1)
    return audio[:, :2]


def convert(song: Path, out: Path) -> str:
    """Converts one song. Returns a line saying what happened."""
    dest = out / song.name
    if (dest / "mixture.flac").exists():
        return f"{song.name}: already done"
    parts: dict[str, list[np.ndarray]] = {s: [] for s in STEMS}
    for folder in sorted(p for p in song.iterdir() if p.is_dir()):
        for track in sorted(folder.glob("*.wav")):
            audio = read_stereo(track)
            if isinstance(audio, str):
                return f"{song.name}: skipped, {audio}"
            parts[stem_for(folder.name)].append(audio)
    length = max((len(a) for group in parts.values() for a in group), default=0)
    if length == 0:
        return f"{song.name}: skipped, no audio"

    summed = {}
    for stem, group in parts.items():
        total = np.zeros((length, 2), dtype=np.float32)
        for a in group:
            total[: len(a)] += a
        summed[stem] = total
    mixture = sum(summed.values())
    # One gain for every stem keeps them adding up to the mixture.
    peak = float(np.abs(mixture).max())
    gain = min(1.0, 0.89 / peak) if peak > 0 else 1.0

    dest.mkdir(parents=True, exist_ok=True)
    for stem, audio in summed.items():
        sf.write(dest / f"{stem}.flac", audio * gain, SAMPLE_RATE, subtype="PCM_24")
    # Written last: its presence marks the song as finished.
    sf.write(dest / "mixture.flac", mixture * gain, SAMPLE_RATE, subtype="PCM_24")
    return f"{song.name}: {length / SAMPLE_RATE:.0f} s"


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("moisesdb", type=Path, help="the folder holding one folder per song")
    ap.add_argument("out", type=Path, help="where to write the song folders")
    ap.add_argument("--workers", type=int, default=4)
    args = ap.parse_args()

    songs = sorted(p for p in args.moisesdb.iterdir() if p.is_dir() and any(c.is_dir() for c in p.iterdir()))
    if not songs:
        print(f"No song folders with instrument folders in {args.moisesdb}", file=sys.stderr)
        return 1
    args.out.mkdir(parents=True, exist_ok=True)
    with ProcessPoolExecutor(args.workers) as pool:
        for line in pool.map(convert, songs, [args.out] * len(songs)):
            print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
