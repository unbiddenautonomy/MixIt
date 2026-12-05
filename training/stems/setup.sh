#!/usr/bin/env bash
# Sets up the training tools in ./toolkit and ./venv (both ignored by git).
#
# The trainer is ZFTurbo's Music-Source-Separation-Training (MIT), pinned to the commit
# the trial run was checked against. We use its code only: every published set of weights
# was trained on music we have no licence to ship, so we train our own.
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
# PyTorch from PyPI runs on a graphics card when there is one and on the processor otherwise.
./venv/bin/pip install torch torchaudio
./venv/bin/pip install -r requirements.txt
echo "Ready. Next: ./train.sh trial"
