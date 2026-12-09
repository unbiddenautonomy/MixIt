#!/usr/bin/env python3
"""How long a piece of song the graphics card can fine-tune SCNet XL IHF on, and how fast.

    ./venv/bin/python probe_gpu.py

Runs a few real training steps (mixed precision, one piece at a time, as
configs/scnet_xl_ihf_finetune.yaml does) on random sound for pieces of 2 s and up, until
the card runs out of memory, and prints each length's peak memory and time per step.
Put the longest length that fits, less a second for safety, in the config's chunk_size
(seconds × 44100). Needs ./fetch_pretrained.sh scnet_xl_ihf first.
"""
import sys
import time
from pathlib import Path

import torch
import yaml

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "toolkit"))


def main() -> None:
    if not torch.cuda.is_available():
        print("PyTorch sees no NVIDIA graphics card here, so there is nothing to measure.")
        print("On Windows, run this inside WSL2 (Ubuntu) with NVIDIA's Windows driver installed.")
        sys.exit(1)
    from models.scnet import SCNet

    device = torch.device("cuda")
    props = torch.cuda.get_device_properties(device)
    print(f"{props.name}: {props.total_memory / 2**30:.1f} GB, PyTorch {torch.__version__}, CUDA {torch.version.cuda}")

    config = yaml.load(open(HERE / "configs/scnet_xl_ihf_finetune.yaml"), Loader=yaml.FullLoader)
    weights = HERE / "pretrained/model_scnet_ep_36_sdr_10.0891.ckpt"
    if not weights.exists():
        print("Run ./fetch_pretrained.sh scnet_xl_ihf first.")
        sys.exit(1)
    model = SCNet(**config["model"])
    model.load_state_dict(torch.load(weights, map_location="cpu", weights_only=True))
    model.to(device).train()
    optimizer = torch.optim.Adam(model.parameters(), lr=1e-5)
    scaler = torch.amp.GradScaler("cuda")

    fits = 0
    for seconds in (2, 3, 4, 5, 6, 8, 11):
        n = 44100 * seconds
        x = 0.1 * torch.randn(1, 2, n, device=device)
        y = 0.1 * torch.randn(1, 4, 2, n, device=device)
        torch.cuda.empty_cache()
        torch.cuda.reset_peak_memory_stats(device)
        try:
            times = []
            for _ in range(4):
                torch.cuda.synchronize()
                t = time.time()
                with torch.autocast("cuda", dtype=torch.float16):
                    loss = torch.nn.functional.mse_loss(model(x), y)
                scaler.scale(loss).backward()
                scaler.step(optimizer)
                scaler.update()
                optimizer.zero_grad(set_to_none=True)
                torch.cuda.synchronize()
                times.append(time.time() - t)
        except torch.OutOfMemoryError:
            print(f"{seconds:>2} s pieces: out of memory")
            break
        peak = torch.cuda.max_memory_allocated(device) / 2**30
        step = sum(times[1:]) / len(times[1:])
        print(f"{seconds:>2} s pieces: peak {peak:.1f} GB, {step:.2f} s a step")
        fits = seconds
        del x, y, loss
    if fits:
        print(f"Longest that fits: {fits} s. Suggested chunk_size: {44100 * max(2, fits - 1)}")


if __name__ == "__main__":
    main()
