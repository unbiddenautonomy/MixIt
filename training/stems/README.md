# Training MixIt's own stem model

MixIt splits tracks into vocals, drums, bass and other with HTDemucs for now. HTDemucs's
published weights were trained on music we have no licence to ship in a paid app, so the
plan is to train our own four-stem model on data we are allowed to use and put it behind
the same `stems-model` switch. This folder is the training side of that plan. Nothing here
is part of the app or its build.

The plan itself (which models, which data, the pass mark) is in the "MixIt stem separation
model plan" doc in the project.

## What is here

| File | What it does |
| --- | --- |
| `setup.sh` | Fetches the trainer (ZFTurbo's Music-Source-Separation-Training, MIT, at a pinned commit) into `toolkit/` and its Python packages into `venv/`. |
| `train.sh` | Runs a training: `trial`, `fast` (SCNet-large) or `quality` (BS-RoFormer). |
| `configs/scnet_trial.yaml` | A tiny model for checking the pipeline on any computer. |
| `slakh_to_stems.py` | Turns Slakh2100 into four-stem song folders. |
| `requirements.txt` | The Python packages the trainer needs for these runs. |

The full runs use the toolkit's own settings (`config_musdb18_scnet_large.yaml` and
`config_musdb18_bs_roformer.yaml`), which are the ones its published scores come from.

## The data layout

Every source ends up as a folder of song folders:

```
song-000000/
  vocals.flac  drums.flac  bass.flac  other.flac    stereo, 44.1 kHz
  mixture.flac                                      the four added together
  song.json                                         where it came from, licence, tempo, key
```

The trainer picks each stem from a different song and mixes them at random levels, so a
few hundred songs go a long way. `mixture` is only read when scoring.

### 1. Generated songs (free, unlimited, ours)

```sh
mixit stems-dataset -o data/generated --songs 5000 --seed 1
```

Random styles, tempos, keys and arrangements from `mixit-generator`; three songs in four
have a singer. The same seed and song number always make the same song, so a set can be
rebuilt or extended (`--start 5000 --songs 5000`) without keeping the audio. About 60 MB
and 6 seconds of one processor core per song: 5,000 songs is about 290 GB.

For a set to score a model on, add `--sung` so every song has a singer: a song with no
singing has nothing to score the vocals against, and drags the average far below zero.

These are synthesised sounds, so on their own they teach a model to split MixIt's practice
tracks, not real records. They are for pre-training and for checking the pipeline.

### 2. Slakh2100 (free, CC BY 4.0)

2,100 songs rendered from MIDI with sampled instruments, about 145 hours. Download
`slakh2100_flac_redux.tar.gz` (about 105 GB) from <https://zenodo.org/records/4599666>,
unpack it, then:

```sh
./venv/bin/python slakh_to_stems.py /data/slakh2100_flac_redux/train data/slakh-train
./venv/bin/python slakh_to_stems.py /data/slakh2100_flac_redux/validation data/slakh-valid
```

Slakh has no singers, so its `vocals` files are silence. Check the licence text on the
Zenodo page before training on it, and credit Slakh where the model's sources are listed.

### 3. Bought multitracks (not started: this is the part that costs money)

500 to 1,000 real songs with every part on its own file and a licence that names
machine-learning training and shipping the trained model in a paid app. Each song is
grouped into the same four files, with its source and licence written in `song.json`.
Keep 50 of them out of training as the test that decides the pass mark.

### Test sets (never trained on)

MUSDB18-HQ (research only) and MoisesDB (non-commercial) are only for scoring, so our
numbers can be compared with published ones.

## Running it

```sh
./setup.sh
./train.sh trial
./train.sh fast data/generated data/slakh-train data/bought -- data/held-out
./train.sh quality data/generated data/slakh-train data/bought -- data/held-out
```

`trial` makes 40 generated songs and trains a tiny SCNet on them for a few minutes on the
processor alone. It proves that the data loads, the model trains, a score comes out and a
checkpoint is saved. It says nothing about how good the real model will be.

The full runs need a graphics card with 24 GB or more. The plan's rough guess is one to
two weeks of rented graphics cards per model; a short run on generated songs and Slakh on
the rented machine is the way to turn that guess into a number before paying for the
long one.

## Still to do when the model is trained

- Score it on MUSDB18-HQ, MoisesDB and the held-out bought songs against HTDemucs.
- Export the network to ONNX (the spectrum steps before and after stay in Rust, in
  `mixit-ml`), add it to `mixit-ml::stems` beside HTDemucs and check the speed targets.
