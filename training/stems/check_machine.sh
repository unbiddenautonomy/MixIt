#!/usr/bin/env bash
# Says whether this computer is ready to train: system, memory, disk, graphics card,
# Python and PyTorch. Reads only; installs and changes nothing.
#
#   ./check_machine.sh
cd "$(dirname "$0")"

line() { printf '%-16s %s\n' "$1" "$2"; }

line "System" "$(uname -sr)$(grep -qi microsoft /proc/version 2>/dev/null && echo ' (WSL2 on Windows)')"
if [ -r /etc/os-release ]; then line "" "$(. /etc/os-release && echo "$PRETTY_NAME")"; fi
if [ -r /proc/meminfo ]; then
  line "Memory" "$(awk '/MemTotal/ {printf "%.0f GB", $2 / 1048576}' /proc/meminfo)"
else
  line "Memory" "$(sysctl -n hw.memsize 2>/dev/null | awk '{printf "%.0f GB", $1 / 1073741824}')"
fi
line "Free disk here" "$(df -h . | awk 'NR == 2 {print $4}') (training data and results need 150 to 250 GB)"
line "Processor cores" "$(getconf _NPROCESSORS_ONLN)"

if command -v nvidia-smi >/dev/null; then
  nvidia-smi --query-gpu=name,memory.total,driver_version --format=csv,noheader | while IFS= read -r g; do
    line "Graphics card" "$g"
  done
else
  line "Graphics card" "no NVIDIA driver found (nvidia-smi missing)"
fi

line "Python" "$(python3 --version 2>&1)"
if [ -x venv/bin/python ]; then
  line "PyTorch" "$(venv/bin/python -c 'import torch; c = torch.cuda.is_available(); print(torch.__version__, "sees the card" if c else "does NOT see the card")' 2>&1 | tail -1)"
else
  line "PyTorch" "not set up yet (./setup.sh)"
fi
line "Trainer" "$([ -d toolkit ] && git -C toolkit rev-parse --short HEAD || echo 'not fetched yet (./setup.sh)')"
