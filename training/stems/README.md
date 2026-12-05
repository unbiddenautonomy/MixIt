# Training MixIt's own stem model

MixIt is a personal app, so it can use the best open stem models that other people have
trained (see `mixit-ml`). Training our own four-stem model is a longer-term project on top
of that: a model tuned to the music we play, which we control end to end. This folder is
the training side. Nothing here is part of the app or its build.

Because the app is personal and not sold, research-only and non-commercial datasets
(MUSDB18-HQ, MoisesDB) can be trained on. If MixIt is ever shared or sold, the data and the
trained weights need a licence review first.

The plan itself (which models, which data, the pass mark) is in the "MixIt stem separation
model plan" doc in the project.

## What is here

| File | What it does |
| --- | --- |
| `setup.sh` | Fetches the trainer (ZFTurbo's Music-Source-Separation-Training, MIT, at a pinned commit) into `toolkit/` and its Python packages into `venv/`. |
| `train.sh` | Runs a training: `trial`, `fast` (SCNet-large) or `quality` (BS-RoFormer). |
| `configs/scnet_trial.yaml` | A tiny model for checking the pipeline on any computer. |
| `slakh_to_stems.py` | Turns Slakh2100 into four-stem song folders. |
| `moisesdb_to_stems.py` | Turns MoisesDB into four-stem song folders. |
| `export_scnet_onnx.py` | Turns a trained SCNet into the file MixIt runs. |
| `requirements.txt` | The Python packages the trainer and the exporter need. |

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
mixit stems-dataset -o data/generated --songs 300 --seed 1
```

Random styles, tempos, keys and arrangements from `mixit-generator`; three songs in four
have a singer. The same seed and song number always make the same song, so a set can be
rebuilt or extended (`--start 5000 --songs 5000`) without keeping the audio. About 60 MB
and 6 seconds of one processor core per song: 5,000 songs is about 290 GB.

For a set to score a model on, add `--sung` so every song has a singer: a song with no
singing has nothing to score the vocals against, and drags the average far below zero.

These are synthesised sounds, so on their own they teach a model to split MixIt's practice
tracks, not real records. A few hundred are plenty: they add dance styles and a singer to
the mix of sources, and they are the quickest way to check the pipeline.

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

### 3. MUSDB18-HQ (free, research use; fine for a personal app)

150 real songs with vocals, drums, bass and other: 100 to train on and 50 to test on, the
test every published score uses. Download `musdb18hq.zip` (about 30 GB) from
<https://zenodo.org/records/3338373>. Its `train` and `test` folders are already in the
layout above (WAV files), so they need no converting:

```sh
./train.sh quality ... /data/musdb18hq/train -- /data/musdb18hq/test
```

Keep `test` out of training so our scores compare with the published ones.

### 4. MoisesDB (free, non-commercial; fine for a personal app)

240 real songs with singing, split into many instruments. Request it from
<https://music.ai/research/> (a form, then a download link), unpack it, then:

```sh
./venv/bin/python moisesdb_to_stems.py /data/moisesdb/moisesdb_v0.1 data/moisesdb
```

Vocals, drums (with percussion) and bass are kept as they are; every other instrument
goes into other.

### 5. Bought multitracks (optional: this is the part that costs money)

Real songs in the styles DJs play, with every part on its own file. For a personal app a
normal stem-pack licence is enough. Each song is grouped into the same four files, with
its source written in `song.json`.

### Your own music (testing only)

Finished MP3s or WAVs have no separate parts, so nothing can be learned from them, but they
are the best test of all: split them with our model and with the downloaded one and
listen.

## Running it

```sh
./setup.sh
./train.sh trial
./train.sh fast /data/musdb18hq/train data/moisesdb data/slakh-train data/generated -- /data/musdb18hq/test
./train.sh quality /data/musdb18hq/train data/moisesdb data/slakh-train data/generated -- /data/musdb18hq/test
```

`trial` makes 40 generated songs and trains a tiny SCNet on them for a few minutes on the
processor alone. It proves that the data loads, the model trains, a score comes out and a
checkpoint is saved. It says nothing about how good the real model will be.

The full runs need a graphics card with 24 GB or more. The plan's rough guess is one to
two weeks of rented graphics cards per model; a short run on generated songs and Slakh on
the rented machine is the way to turn that guess into a number before paying for the
long one.

## From a trained model to MixIt

```sh
./venv/bin/python export_scnet_onnx.py CONFIG.yaml WEIGHTS.ckpt scnet.onnx
MIXIT_SCNET_MODEL=$PWD/scnet.onnx MIXIT_HTDEMUCS_MODEL=/path/to/htdemucs_fp16weights.onnx \
  MIXIT_STEMS_SONG=/data/musdb18hq/test/"Al James - Schoolboy Facination" \
  cargo test -p mixit-ml --release --test scnet -- --nocapture
```

The first line writes the network without its spectrum steps (MixIt does those in Rust,
`mixit-ml::roformer`) and checks the file against the original model; `scnet.json`
beside it has its size and SHA-256. It works for the fast model's settings and for
published SCNets with the same 11 s piece, such as SCNet XL IHF. The second runs the
file through MixIt's own code (`mixit-ml::scnet`) on a generated track and half a minute
of a real song, next to HTDemucs, and prints each part's score. Nothing in the app
offers an SCNet yet.

The quality model (BS-RoFormer) has no exporter here yet; the downloaded BS-RoFormer SW
shows the shape its file needs (`mixit-ml::bs_roformer`).

## Still to do when the model is trained

- Score it on the MUSDB18-HQ test songs against the downloaded models (BS-RoFormer SW,
  SCNet XL IHF, HTDemucs), and listen to it on your own music.
- Put the exported file somewhere MixIt can download it from, add it to
  `mixit-ml::models` with its SHA-256, and offer it in Settings > Stems.
