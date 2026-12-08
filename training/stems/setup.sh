#!/usr/bin/env bash
# Sets up the training tools in ./toolkit and ./venv (both ignored by git).
#
# The trainer is ZFTurbo's Music-Source-Separation-Training (MIT), pinned to the commit
# the trial run was checked against. Runs on Linux, and on Windows inside WSL2 (PyTorch
# from PyPI has no graphics-card support on Windows itself).
set -euo pipefail
cd "$(dirname "$0")"

COMMIT=a939b38dcf606c6e444aadacd133ef741e4df507

if [ ! -d toolkit ]; then
  git clone https://github.com/ZFTurbo/Music-Source-Separation-Training.git toolkit
fi
git -C toolkit fetch -q origin "$COMMIT" 2>/dev/null || true
git -C toolkit checkout -q "$COMMIT"

python3 -m venv venv
./venv/bin/pip install --upgrade pip
# PyTorch from PyPI on Linux runs on an NVIDIA card when there is one (it needs a recent
# driver: ./check_machine.sh says whether it sees the card) and on the processor otherwise.
./venv/bin/pip install torch torchaudio
./venv/bin/pip install -r requirements.txt
echo "Ready. Next: ./check_machine.sh, then ./train.sh trial"
