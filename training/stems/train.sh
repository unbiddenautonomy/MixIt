#!/usr/bin/env bash
# Runs a training.
#
#   ./train.sh trial                     a few minutes on any computer: checks the pipeline
#   ./train.sh fast  DATA... -- VALID    SCNet-large, the fast model
#   ./train.sh quality DATA... -- VALID  BS-RoFormer, the quality model
#
# DATA and VALID are folders of song folders (vocals, drums, bass, other, mixture), as
# written by `mixit stems-dataset` and slakh_to_stems.py. Results go to ./results/<name>.
set -euo pipefail
cd "$(dirname "$0")"
here=$(pwd)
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
  fast | quality)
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
    else
      model=bs_roformer
      config="$here/toolkit/configs/config_musdb18_bs_roformer.yaml"
    fi
    workers=8
    ;;
  *)
    echo "unknown run: $kind (trial, fast or quality)" >&2
    exit 1
    ;;
esac

mkdir -p "results/$kind"
cd toolkit
exec "$here/venv/bin/python" train.py \
  --model_type "$model" --config_path "$config" \
  --results_path "$here/results/$kind" \
  --data_path "${data[@]}" --valid_path "${valid[@]}" \
  --dataset_type 1 --num_workers "$workers" --device_ids 0 --metrics sdr
