#!/usr/bin/env bash
# Runs a training.
#
#   ./train.sh trial                     a few minutes on any computer: checks the pipeline
#   ./train.sh fast  DATA... -- VALID    SCNet-large, the fast model
#   ./train.sh quality DATA... -- VALID  BS-RoFormer, the quality model
#   ./train.sh finetune DATA... -- VALID SCNet XL IHF (published, MIT) taught our songs,
#                                        sized for a graphics card with 8 GB
#
# DATA and VALID are folders of song folders (vocals, drums, bass, other, mixture), as
# written by `mixit stems-dataset`, slakh_to_stems.py and moisesdb_to_stems.py (MUSDB18-HQ
# already is one). Results go to ./results/<name>; downloaded weights to ./pretrained.
set -euo pipefail
cd "$(dirname "$0")"
here=$(pwd)
start=
loss=()
kind=${1:?trial, fast or quality}
shift || true

case "$kind" in
  trial)
    data=("$here/data/trial-train")
    valid=("$here/data/trial-valid")
    if [ ! -d "${data[0]}" ]; then
      mixit=${MIXIT:-cargo run --release -q -p mixit-cli --}
      (cd ../.. && $mixit -q stems-dataset -o "${data[0]}" --songs 40 --seed 1)
      (cd ../.. && $mixit -q stems-dataset -o "${valid[0]}" --songs 4 --seed 2 --sung)
    fi
    model=scnet
    config="$here/configs/scnet_trial.yaml"
    workers=2
    ;;
  fast | quality | finetune)
    data=()
    while [ $# -gt 0 ] && [ "$1" != "--" ]; do data+=("$1"); shift; done
    shift || true
    valid=("$@")
    if [ ${#data[@]} -eq 0 ] || [ ${#valid[@]} -eq 0 ]; then
      echo "usage: ./train.sh $kind DATA... -- VALID..." >&2
      exit 1
    fi
    if [ "$kind" = fast ]; then
      model=scnet
      config="$here/toolkit/configs/config_musdb18_scnet_large.yaml"
    elif [ "$kind" = finetune ]; then
      model=scnet
      config="$here/configs/scnet_xl_ihf_finetune.yaml"
      start=$(./fetch_pretrained.sh scnet_xl_ihf)
      # The trainer's default loss drops the worst piece of each batch, so with one
      # piece a batch it is always zero and nothing is learned: plain squared error.
      loss=(--loss mse_loss)
    else
      model=bs_roformer
      config="$here/toolkit/configs/config_musdb18_bs_roformer.yaml"
    fi
    workers=8
    ;;
  *)
    echo "unknown run: $kind (trial, fast, quality or finetune)" >&2
    exit 1
    ;;
esac

mkdir -p "results/$kind"
cd toolkit
exec "$here/venv/bin/python" train.py \
  --model_type "$model" --config_path "$config" \
  --results_path "$here/results/$kind" \
  --data_path "${data[@]}" --valid_path "${valid[@]}" \
  --dataset_type 1 --num_workers "$workers" --device_ids 0 --metrics sdr \
  ${start:+--start_check_point "$start"} "${loss[@]}"
