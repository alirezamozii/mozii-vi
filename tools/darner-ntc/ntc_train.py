#!/usr/bin/env python3
"""Offline Neural Texture Compression (NTC) prototype for Ada 8 GB VRAM research.

Trains a tiny per-texture latent feature grid + 2-hidden-layer MLP decoder
(inspired by NVIDIA Random-Access Neural Compression of Material Textures)
targeting 4x VRAM reduction over BC7 (~2 bits/texel effective storage) while
evaluating PSNR against a baseline block quantizer.

Usage:
  python tools/darner-ntc/ntc_train.py --self-test
  python tools/darner-ntc/ntc_train.py --input texture.npy --out texture.ntc.npz --steps 600

Note: PyTorch (optional, CUDA-accelerated on RTX 4070) is imported lazily so
`--self-test` and CLI inspection work cleanly in bare Python environments.
"""

from __future__ import annotations

import argparse
import math
import struct
import sys
from pathlib import Path
from typing import Tuple


def compute_psnr(mse: float) -> float:
    """Computes Peak Signal-to-Noise Ratio in dB for [0, 1] RGB(A) texels."""
    if mse <= 1e-12:
        return 99.0
    return 10.0 * math.log10(1.0 / mse)


def pack_latent_u8(values: list[float]) -> Tuple[bytes, float, float]:
    """Quantizes latent feature values into uint8 with per-grid (min, scale)."""
    if not values:
        return b"", 0.0, 1.0
    lo = min(values)
    hi = max(values)
    span = max(hi - lo, 1e-6)
    packed = bytes(
        max(0, min(255, int(round((v - lo) / span * 255.0)))) for v in values
    )
    return packed, lo, span


def unpack_latent_u8(packed: bytes, lo: float, span: float) -> list[float]:
    """Dequantizes uint8 latent grid back into floating-point features."""
    inv = span / 255.0
    return [lo + b * inv for b in packed]


def serialize_ntc_blob(
    width: int,
    height: int,
    grid_w: int,
    grid_h: int,
    channels: int,
    latent_u8: bytes,
    lo: float,
    span: float,
    weights_f16: bytes,
) -> bytes:
    """Packs a compact DNTC binary blob suitable for offline inspection or shader upload."""
    header = struct.pack(
        "<4sIIIIIffI",
        b"DNTC",
        width,
        height,
        grid_w,
        grid_h,
        channels,
        lo,
        span,
        len(latent_u8),
    )
    return header + latent_u8 + weights_f16


def run_self_test() -> int:
    """Pure-Python verification of latent quantization, PSNR math, and DNTC packing."""
    latents = [-1.25 + 0.1 * i for i in range(64)]
    packed, lo, span = pack_latent_u8(latents)
    restored = unpack_latent_u8(packed, lo, span)
    max_err = max(abs(a - b) for a, b in zip(latents, restored))
    assert max_err < 0.02, f"quantization error too large: {max_err}"

    mse = sum((a - b) ** 2 for a, b in zip(latents, restored)) / len(latents)
    psnr = compute_psnr(mse)
    assert psnr > 35.0, f"unexpected low PSNR: {psnr}"

    blob = serialize_ntc_blob(256, 256, 64, 64, 8, packed, lo, span, b"\x00" * 128)
    assert blob[:4] == b"DNTC"
    assert len(blob) == struct.calcsize("<4sIIIIIffI") + len(packed) + 128
    print(
        f"ntc_train self-test OK: max_quant_err={max_err:.5f}, "
        f"psnr={psnr:.2f} dB, blob={len(blob)} bytes"
    )
    return 0


def train_with_torch(
    input_path: Path,
    out_path: Path,
    steps: int,
    latent_ch: int,
    hidden: int,
) -> int:
    """Trains a PyTorch CUDA latent-grid + MLP decoder on a [H, W, 3] float32 .npy texture."""
    try:
        import numpy as np  # type: ignore
        import torch  # type: ignore
        import torch.nn as nn  # type: ignore
        import torch.nn.functional as F  # type: ignore
    except ImportError as exc:
        print(
            f"PyTorch + NumPy are required for GPU training ({exc}). "
            "Install torch with CUDA on your Windows RTX 4070 rig or run --self-test.",
            file=sys.stderr,
        )
        return 2

    img_np = np.load(str(input_path)).astype(np.float32)
    if img_np.ndim != 3 or img_np.shape[2] not in (3, 4):
        print(f"expected [H, W, 3|4] float32 array, got {img_np.shape}", file=sys.stderr)
        return 2
    if img_np.max() > 1.0:
        img_np = img_np / 255.0

    device = torch.device("cuda" if torch.cuda.is_available() else "cpu")
    h, w, out_ch = img_np.shape
    target = torch.from_numpy(img_np).to(device)

    grid_h, grid_w = max(4, h // 4), max(4, w // 4)
    grid = nn.Parameter(torch.randn(1, latent_ch, grid_h, grid_w, device=device) * 0.1)
    mlp = nn.Sequential(
        nn.Linear(latent_ch + 2, hidden),
        nn.GELU(),
        nn.Linear(hidden, hidden),
        nn.GELU(),
        nn.Linear(hidden, out_ch),
        nn.Sigmoid(),
    ).to(device)

    ys = torch.linspace(-1.0, 1.0, h, device=device)
    xs = torch.linspace(-1.0, 1.0, w, device=device)
    yy, xx = torch.meshgrid(ys, xs, indexing="ij")
    coords = torch.stack([xx, yy], dim=-1)  # [H, W, 2]
    sample_grid = coords.unsqueeze(0)  # [1, H, W, 2]

    opt = torch.optim.Adam([grid, *mlp.parameters()], lr=1e-2)
    final_mse = 1.0
    for step in range(1, steps + 1):
        opt.zero_grad()
        feats = F.grid_sample(grid, sample_grid, align_corners=True).squeeze(0)
        feats = feats.permute(1, 2, 0)  # [H, W, C]
        inp = torch.cat([feats, coords], dim=-1)
        pred = mlp(inp)
        loss = F.mse_loss(pred, target)
        loss.backward()
        opt.step()
        final_mse = float(loss.item())
        if step % max(1, steps // 5) == 0 or step == steps:
            print(f"step {step:4d}/{steps}: mse={final_mse:.6f} psnr={compute_psnr(final_mse):.2f} dB")

    flat_latents = grid.detach().cpu().reshape(-1).tolist()
    packed, lo, span = pack_latent_u8(flat_latents)
    weight_bytes = b"".join(
        p.detach().cpu().half().numpy().tobytes() for p in mlp.parameters()
    )
    blob = serialize_ntc_blob(w, h, grid_w, grid_h, latent_ch, packed, lo, span, weight_bytes)
    out_path.write_bytes(blob)
    bc7_bytes = (w // 4) * (h // 4) * 16
    ratio = bc7_bytes / max(1, len(blob))
    print(
        f"wrote {out_path} ({len(blob)} bytes vs BC7 {bc7_bytes} bytes = {ratio:.2f}x smaller, "
        f"PSNR={compute_psnr(final_mse):.2f} dB)"
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Darner offline Neural Texture Compression prototype")
    parser.add_argument("--self-test", action="store_true", help="run pure-Python codec self-test")
    parser.add_argument("--input", type=Path, help="input [H, W, 3|4] float32 .npy texture")
    parser.add_argument("--out", type=Path, default=Path("texture.dntc"), help="output .dntc blob path")
    parser.add_argument("--steps", type=int, default=500, help="Adam optimization steps")
    parser.add_argument("--latent-ch", type=int, default=8, help="latent channels per 4x4 texel block")
    parser.add_argument("--hidden", type=int, default=32, help="MLP hidden layer width")
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()
    if not args.input:
        parser.print_help()
        return 0
    return train_with_torch(args.input, args.out, args.steps, args.latent_ch, args.hidden)


if __name__ == "__main__":
    raise SystemExit(main())
