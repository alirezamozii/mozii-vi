# Local Windows Execution Runbook (RTX 4070 Laptop 8 GB / AD106)

This runbook lists the exact local Windows toolchain, mandatory build/test gates,
2-pass PGO workflow, offline probes, and runtime profiling checklist for `mozii-vi`
(Darner) across Batches 1–7 and Pack 1A.

## 1. Toolchain & Hardware Prerequisites

- **Rust toolchain**: `1.98.1` (`x86_64-pc-windows-msvc`, `clippy`, `rustfmt` — pinned in `rust-toolchain.toml`).
- **Build Tools**: Visual Studio 2022 Build Tools (Desktop C++ + Windows 11 SDK) and LLVM/Clang (`llvm-profdata` for 2-pass PGO).
- **Vendor SDKs (fetched locally, never committed)**:
  - `Get-NVIDIA-DLSS.cmd` (Streamline + DLSS into `nvidia-sdk\`)
  - `Get-AMD-FSR.cmd` (FidelityFX into `amd-sdk\`)
  - `darner get-d3d12` (Agility SDK into `D3D12\`)
- **Laptop BIOS / OS checks** (also audited by `darner_gpu::rig::audit_ada_8gb_prerequisites`):
  - MUX switch set to **Discrete-GPU-Only** (disables Optimus iGPU copy-through).
  - **Resizable BAR (ReBAR)** enabled in BIOS and confirmed `Yes` in NVIDIA Control Panel.
  - **Hardware-Accelerated GPU Scheduling (HAGS)** + **Windows Game Mode** enabled.
  - Dual-channel DDR5 SO-DIMM configuration.

## 2. Mandatory Verification Gates (Run on Windows)

Never run `cargo fmt` across the repository and never modify `Cargo.lock` unless
changing workspace dependencies (`Cargo.lock` is hashed into `DARNER_TRANSLATOR`).

```powershell
# Remove any stray browser-sandbox web files if present
.\scripts\clean-and-verify.ps1

# Four mandatory repository gates
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo xtask policy

# Diagnostics replay suite + standalone offline probe crate
cargo test -p darner-gpu --features diagnostics --locked
cargo test --manifest-path tools/darner-probe/Cargo.toml

# Pure-Python NTC codec self-test
python tools\darner-ntc\ntc_train.py --self-test
```

Or run everything (plus an optional timed soak test) in one script:

```powershell
.\scripts\soak-and-fuzz.ps1 -ReleaseMax
.\scripts\soak-and-fuzz.ps1 -GameExe "D:\path\to\game_scarlett_master.exe" -SoakSeconds 300
```

## 3. Release-Max & 2-Pass PGO Build

```powershell
# Maximum-optimization build (thin/fat LTO, codegen-units=1)
cargo build --profile release-max --locked -p darner

# 2-pass Profile-Guided Optimization (instrument -> play 2-3 min -> merge -> optimize)
.\scripts\pgo.ps1 -Step instrument
# Run the instrumented binary in a dense nighttime city save, then:
.\scripts\pgo.ps1 -Step optimize
```

## 4. Offline Probes (`tools/darner-probe` & `tools/darner-ntc`)

- **PE signature scanning** (keep generated `darner-offsets.toml` outside git):
  ```powershell
  cargo run --release --manifest-path tools/darner-probe/Cargo.toml -- `
      scan "D:\path\to\game_scarlett_master.exe" --patterns "D:\local\patterns.txt" --out "D:\local\darner-offsets.toml"
  ```
- **RDNA2 `SW_64KB_*_X` XOR mask recovery** from `(x, y, offset)` CSV samples:
  ```powershell
  cargo run --release --manifest-path tools/darner-probe/Cargo.toml -- `
      xor-probe "D:\local\tile_samples.csv"
  ```
- **Neural Texture Compression (NTC) offline research**:
  ```powershell
  python tools\darner-ntc\ntc_train.py --input "D:\local\albedo.npy" --out "D:\local\albedo.dntc" --steps 600
  ```

## 5. Batches 1–6 Runtime Switches Reference

Wired into `PLAY_ADA_8GB_NATIVE1080.cmd` / `scripts\play-ada-8gb.ps1` by default:
- `DARNER_VRAM_BUDGET_MB=6200` / `DARNER_RESIDENCY_HIGH=1` / `DARNER_ALIAS_KEEP_PARTIAL=1`
- `DARNER_GPU_DETILE=1` / `DARNER_E_CORE_BG=1` / `DARNER_VRS=1` / `DARNER_VRS_MASK=1`
- `DARNER_DSTORAGE_IO=ioring` / `DARNER_AUDIO_MMCSS=1` / `DARNER_AUDIO_AVX2=1`
- `DARNER_RAW_MOUSE=1` / `DARNER_NAN_FIREWALL=1` / `DARNER_LOW_JITTER_OS=1`
- `DARNER_FRAME_LATENCY_1=1` / `DARNER_DRS=1` / `DARNER_PANEL_IO=1`
- Mode 3 & 5 HWRT: `DARNER_HW_RT=1`, `DARNER_HW_RT_COMPACT=1`, `DARNER_HW_RT_BLAS_BUDGET_MB=768`, `DARNER_HW_RT_SCRATCH_MB=48`, `DARNER_HW_RT_CULL_DIST=140`, Mode 5 `DARNER_NATIVE_1080P_DLAA=1`.

Experimental opt-in switches (off by default until validated on your rig):
- `DARNER_GPU_BCPACK=1` — GPU compute BCPack BC1–BC7 unpacker
- `DARNER_DLSS_RR=1` — NVIDIA DLSS 3.5 Ray Reconstruction (`sl.dlss_d.dll` required)
- `DARNER_HW_RT_OMM=1` — Ada Opacity Micro-Maps for foliage alpha-tested triangles
- `DARNER_HW_RT_PTLAS=1` — Partitioned TLAS dirty-cell incremental updates
- `DARNER_LATE_LATCH=1` — ReBAR pre-submit camera CBV late-latching
- `DARNER_SHADER_SPECIALIZE=1` / `DARNER_SHADER_FUSE=1` — shader specialization & compute-fusion passes
- `DARNER_ENHANCED_BARRIERS=1` / `DARNER_ASYNC_COMPUTE=1` / `DARNER_DRED=1`

## 6. Nsight Graphics / PIX / PresentMon Verification

1. Capture a 60-second nighttime city drive with **Intel PresentMon** or **NVIDIA FrameView**; log Avg FPS, 1% Low, 0.1% Low, GPU Busy %, Dedicated VRAM, and Shared Memory.
2. Open one frame in **NVIDIA Nsight Graphics** to inspect barrier stalls, async compute overlap, VRS shading-rate tiers, and RT scratch/BLAS footprints.
3. Verify the **F3 HUD** (`DARNER_PANEL_IO=1`) reports live PCIe MB/s, sync wait ms/s, NVML watts/clocks/temp, and DRS scale %.
