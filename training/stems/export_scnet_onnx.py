#!/usr/bin/env python3
"""Exports an SCNet stem model (one we trained, or a published one) to ONNX for MixIt.

    ./venv/bin/python export_scnet_onnx.py CONFIG.yaml WEIGHTS.ckpt OUT.onnx

ONNX Runtime has no complex numbers, so the model's STFT and inverse STFT stay outside
the file: MixIt does them in Rust (`mixit-ml::roformer`), exactly as `torch.stft` does
for SCNet (no window, centred, scaled as the config's `normalized` says).
What is exported is everything between them, for one piece of the length the model was
trained on:

    input   spec      [1, 4, bins, frames]    left real, left imaginary, right real, right imaginary
    output  out_spec  [1, 16, bins, frames]   for each stem in the config's order: the same four

A piece is `audio.chunk_size` samples with silence added at its end until the frame
count is even, as the model's own code does. Inside the network SCNet takes a Fourier
transform along time (`torch.fft.rfft`), which ONNX exporters handle badly; for a fixed
frame count it is just a multiplication by a fixed table, so it is exported as one.

Weights are stored as 16-bit floats and turned back into 32-bit when the file loads,
which halves the download and changes the sound by far less than can be heard
(`--full` keeps them at 32 bits). The script checks the exported file against the
original model on a piece of noise and prints how far apart they are, and writes the
numbers MixIt needs (hop, piece length, frames, stem order, SHA-256) beside the file as
OUT.json.
"""
import argparse
import hashlib
import json
import math
import sys
from collections import deque
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import yaml

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE / "toolkit"))


class TimeFourier(nn.Module):
    """`torch.fft.rfft(x, dim=3, norm="ortho")` (or its inverse) for `n` frames, as a
    multiplication by a fixed table, laid out as SCNet's FeatureConversion does."""

    def __init__(self, channels: int, inverse: bool, n: int):
        super().__init__()
        self.channels, self.inverse = channels, inverse
        t = torch.arange(n, dtype=torch.float64)
        k = torch.arange(n // 2 + 1, dtype=torch.float64)
        angle = 2 * math.pi * t[:, None] * k[None, :] / n  # [n, bins]
        scale = 1 / math.sqrt(n)
        if inverse:
            # Every bin but 0 Hz and the highest stands for two mirrored ones.
            twice = torch.full((n // 2 + 1,), 2.0, dtype=torch.float64)
            twice[0] = 1.0
            twice[-1] = 1.0
            self.register_buffer("a", (torch.cos(angle) * twice * scale).T.float().contiguous())
            self.register_buffer("b", (-torch.sin(angle) * twice * scale).T.float().contiguous())
        else:
            self.register_buffer("a", (torch.cos(angle) * scale).float())
            self.register_buffer("b", (-torch.sin(angle) * scale).float())

    def forward(self, x):
        x = x.float()
        if self.inverse:
            half = self.channels // 2
            return x[:, :half] @ self.a + x[:, half:] @ self.b
        return torch.cat([x @ self.a, x @ self.b], dim=1)


class Core(nn.Module):
    """SCNet between its STFT and inverse STFT."""

    def __init__(self, model):
        super().__init__()
        self.m = model

    def forward(self, x):
        m = self.m
        skips, lengths, originals = deque(), deque(), deque()
        for sd in m.encoder:
            x, skip, length, original = sd(x)
            skips.append(skip)
            lengths.append(length)
            originals.append(original)
        x = m.separation_net(x)
        for fusion, su in m.decoder:
            x = fusion(x, skips.pop())
            x = su(x, lengths.pop(), originals.pop())
        return x


def padded_length(chunk: int, hop: int) -> int:
    """The piece with SCNet's own padding: up to a whole hop, and one more if the frame
    count would be odd."""
    pad = hop - chunk % hop
    if (chunk + pad) // hop % 2 == 0:
        pad += hop
    return chunk + pad


def half_weights(path_in: str, path_out: str, smallest: int = 256) -> None:
    """Stores every large 32-bit table in the file as 16-bit, with a step that turns it
    back into 32-bit when the file loads."""
    import onnx
    from onnx import TensorProto, helper, numpy_helper

    model = onnx.load(path_in)
    graph = model.graph
    casts = []
    for init in graph.initializer:
        if init.data_type != TensorProto.FLOAT:
            continue
        values = numpy_helper.to_array(init)
        if values.size < smallest:
            continue
        name = init.name
        stored = name + "_f16"
        init.CopyFrom(numpy_helper.from_array(values.astype(np.float16), stored))
        casts.append(helper.make_node("Cast", [stored], [name], to=TensorProto.FLOAT, name=name + "_to_f32"))
    for i, node in enumerate(casts):
        graph.node.insert(i, node)
    onnx.save(model, path_out)


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("config")
    ap.add_argument("weights")
    ap.add_argument("out")
    ap.add_argument("--full", action="store_true", help="keep the weights as 32-bit floats")
    args = ap.parse_args()

    from models.scnet import SCNet
    from models.scnet.separation import FeatureConversion

    with open(args.config) as f:
        config = yaml.load(f, Loader=yaml.FullLoader)
    settings = config["model"]
    model = SCNet(**settings)
    state = torch.load(args.weights, map_location="cpu", weights_only=True)
    for key in ("state", "state_dict", "model_state_dict"):
        if isinstance(state, dict) and key in state:
            state = state[key]
    model.load_state_dict(state)
    model.eval()

    hop, n_fft = settings["hop_size"], settings["nfft"]
    chunk = config["audio"]["chunk_size"]
    padded = padded_length(chunk, hop)
    frames, bins = padded // hop + 1, n_fft // 2 + 1
    stems = list(settings["sources"])

    # The original model's answer for one piece, before anything is changed.
    torch.manual_seed(0)
    piece = 0.1 * torch.randn(1, 2, chunk)
    with torch.no_grad():
        want = model(piece)

    # The time transforms as tables. Every one inside the separation network sees the
    # full frame count: forward ones take `frames` in, inverse ones give `frames` back.
    def swap(module):
        for name, child in module.named_children():
            if isinstance(child, FeatureConversion):
                setattr(module, name, TimeFourier(child.channels, child.inverse, frames))
            else:
                swap(child)

    swap(model)
    core = Core(model).eval()

    stft = dict(n_fft=n_fft, hop_length=hop, win_length=settings["win_size"], center=True,
                normalized=settings["normalized"])
    x = torch.nn.functional.pad(piece, (0, padded - chunk)).reshape(2, padded)
    z = torch.view_as_real(torch.stft(x, **stft, return_complex=True))  # [2, bins, frames, 2]
    spec = z.permute(0, 3, 1, 2).reshape(1, 4, bins, frames).contiguous()

    def to_audio(out_spec: torch.Tensor) -> torch.Tensor:
        y = out_spec.reshape(len(stems) * 2, 2, bins, frames).permute(0, 2, 3, 1).contiguous()
        y = torch.istft(torch.view_as_complex(y), **stft)
        return y.reshape(1, len(stems), 2, -1)[..., :chunk]

    def apart(a: torch.Tensor, b: torch.Tensor) -> float:
        return float(10 * torch.log10((a - b).pow(2).sum() / a.pow(2).sum()))

    with torch.no_grad():
        got = core(spec)
    print(f"tables instead of the time transform: {apart(want, to_audio(got)):.1f} dB from the original")

    full = args.out if args.full else args.out + ".f32"
    # The newer exporter follows the model with stand-in tensors, so it needs little
    # memory; the older one runs it for real and keeps every step (over 15 GB here).
    exported = torch.onnx.export(core, (spec,), input_names=["spec"], output_names=["out_spec"], dynamo=True)
    exported.save(full)
    if not args.full:
        half_weights(full, args.out)
        Path(full).unlink()

    import onnxruntime as ort

    options = ort.SessionOptions()
    options.enable_cpu_mem_arena = False
    options.enable_mem_pattern = False
    session = ort.InferenceSession(args.out, options, providers=["CPUExecutionProvider"])
    out = torch.from_numpy(session.run(None, {"spec": spec.numpy()})[0])
    print(f"the exported file: {apart(want, to_audio(out)):.1f} dB from the original")

    data = Path(args.out).read_bytes()
    facts = {
        "file": Path(args.out).name,
        "bytes": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "stems": stems,
        "n_fft": n_fft,
        "hop": hop,
        "normalized": bool(settings["normalized"]),
        "chunk": chunk,
        "padded": padded,
        "frames": frames,
        "bins": bins,
    }
    Path(args.out).with_suffix(".json").write_text(json.dumps(facts, indent=2) + "\n")
    print(json.dumps(facts, indent=2))


if __name__ == "__main__":
    main()
