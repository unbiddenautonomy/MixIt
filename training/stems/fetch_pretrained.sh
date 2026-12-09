#!/usr/bin/env bash
# Downloads a published model to start a fine-tune from, once, into ./pretrained, checks
# it is the file we tested, and prints the weights' path.
#
#   ./fetch_pretrained.sh scnet_xl_ihf     SCNet XL IHF (ZFTurbo, MIT, trained on MUSDB18-HQ)
#
# The config beside the weights is the one export_scnet_onnx.py needs afterwards.
set -euo pipefail
cd "$(dirname "$0")"

release=https://github.com/ZFTurbo/Music-Source-Separation-Training/releases/download
case "${1:?which model: scnet_xl_ihf}" in
  scnet_xl_ihf)
    files=(
      "$release/v1.0.15/config_musdb18_scnet_xl_more_wide_v5.yaml 54ddcb8aeeae85c8d0e148741e7d87b0fbd38bd21cffa5d59ba124fe1e672f40"
      "$release/v1.0.15/model_scnet_ep_36_sdr_10.0891.ckpt ac25975f0f5704f3d1a3c3c251505b7a0f417a22eafe82773440ee4f7e14b74f"
    )
    ;;
  *)
    echo "unknown model: $1 (scnet_xl_ihf)" >&2
    exit 1
    ;;
esac

sha() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

mkdir -p pretrained
for entry in "${files[@]}"; do
  url=${entry% *}
  want=${entry#* }
  file="pretrained/$(basename "$url")"
  if [ ! -f "$file" ] || [ "$(sha "$file")" != "$want" ]; then
    echo "Downloading $(basename "$url")" >&2
    curl -fsSL --retry 3 -o "$file.part" "$url"
    got=$(sha "$file.part")
    if [ "$got" != "$want" ]; then
      rm -f "$file.part"
      echo "$(basename "$url") is not the file we tested (SHA-256 $got)" >&2
      exit 1
    fi
    mv "$file.part" "$file"
  fi
done
echo "$(pwd)/$file"
