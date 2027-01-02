# Tequila-FPS Reproducibility & PGO-6 Training Guide

This directory contains the public benchmark routes, graphics/settings profiles, and verification scripts used to evaluate Tequila-FPS builds and reproduce the zero-leakage PGO-6 profile-guided optimization pipeline.

No game assets, save files, proprietary DLLs, or raw `.profraw`/`.profdata` binaries are distributed in this repository. All routes are plain ASCII coordinate/input replay files, and all profiles are plain `.ini` configuration files (including `bench/profiles/4090-1080p-dlssp-cpu.ini` for 1080p CPU-bound testing and `bench/profiles/4090-4k-dlssq-raster.ini` for 4K Non-PT Raster testing).

---

## 1. Zero-Leakage 6-Regime PGO-6 Training Table

PGO-6 is trained exclusively on `pgo-diverse.route` and `pgo-cpu-stress.route` across six distinct rendering/load regimes (all four weight-1 specialist regimes run on `pgo-cpu-stress.route` for zero-leakage capture speed). It has **0% route overlap** with any evaluation or holdout gate (`fast-screen.route`, `holdout-gate.route`, `visual-audit.route`, `ultra-gate.route`, or the `1080p CPU-bound` / `2x FG` / `Non-PT Raster` evaluation passes).

| Regime | Raw Profile Output | Weight | Training Route | Settings Profile | Purpose |
| :--- | :--- | :---: | :--- | :--- | :--- |
| 1. Diverse Balanced | `pgo6-diverse.profraw` | `3` | `bench/routes/pgo-diverse.route` | `bench/profiles/4090-4k-dlssp-pgo.ini` | Broad gameplay, traversal, and mixed draw/submit paths |
| 2. CPU Stress | `pgo6-cpu-stress.profraw` | `3` | `bench/routes/pgo-cpu-stress.route` | `bench/profiles/4090-pgo-cpu-stress.ini` | High CPU/draw-call pressure and command-list recording |
| 3. Native 4K DLAA | `pgo6-dlaa.profraw` | `1` | `bench/routes/pgo-cpu-stress.route` | `bench/profiles/4090-4k-dlaa-prefg.ini` | Native-resolution pixel/DLAA pacing |
| 4. Frame Gen 2x | `pgo6-fg2x.profraw` | `1` | `bench/routes/pgo-cpu-stress.route` | `bench/profiles/4090-4k-dlssq-fg2x.ini` | DLSS-Q + 2x Frame Generation pacing and present path |
| 5. Ultra Path Tracing | `pgo6-ultra-pt.profraw` | `1` | `bench/routes/pgo-cpu-stress.route` | `bench/profiles/4090-visual-ultra-pt.ini` | Heavy RT/PT acceleration-structure and shader-table paths |
| 6. Corner / Smoke | `pgo6-corner.profraw` | `1` | `bench/routes/pgo-cpu-stress.route` | `bench/profiles/4090-4k-dlssq-prefg.ini` | Edge-case state transitions and fallback branches (`LARP_ASYNC_COMPUTE=0` + `LARP_STREAM_BUDGET_MB=4096`) |

---

## 2. Merging Raw PGO Profiles (`llvm-profdata`)

Use `llvm-profdata` from **LLVM 23.1.6** (matching `rustc`'s bundled LLVM 23 major version). Set `$env:LLVM_PROFDATA` if `llvm-profdata.exe` is not on `PATH`.

```powershell
llvm-profdata merge `
  --weighted-input=3,pgo6-diverse.profraw `
  --weighted-input=3,pgo6-cpu-stress.profraw `
  --weighted-input=1,pgo6-dlaa.profraw `
  --weighted-input=1,pgo6-fg2x.profraw `
  --weighted-input=1,pgo6-ultra-pt.profraw `
  --weighted-input=1,pgo6-corner.profraw `
  -o pgo6.profdata
```

---

## 3. PGO-Use Builds & Verification

`native/apps/game/Cargo.toml` defines package `tequila-game` with `[lib] name = "tequila_native"`, so building `-p tequila-game --lib` produces `tequila_native.dll` (and `-p larp --bin tequila` produces `tequila.exe`).

### Instrumented Build (`pgo-gen`)
```powershell
pwsh -NoProfile -File scripts/build_tequila.ps1 -Mode pgo-gen -Tag pgo6-gen
```

### Zen 3 Optimized Build (`pgo-use-znver3`)
Compiles `tequila_native.dll` (`-p tequila-game --lib`) with `-C target-cpu=znver3` and `-C profile-use=<path-to-pgo6.profdata>`:
```powershell
pwsh -NoProfile -File scripts/build_tequila.ps1 `
  -Mode pgo-use-znver3 `
  -Tag pgo6-znver3 `
  -ProfdataPath pgo/pgo6.profdata
```

### Portable x86-64-v3 Build (`pgo-use-v3`)
Compiles `tequila_native.dll` (`-p tequila-game --lib`) with `-C target-cpu=x86-64-v3 -C target-feature=+aes` and `-C profile-use=<path-to-pgo6.profdata>`:
```powershell
pwsh -NoProfile -File scripts/build_tequila.ps1 `
  -Mode pgo-use-v3 `
  -Tag pgo6-v3 `
  -ProfdataPath pgo/pgo6.profdata
```

### Crate-Hash & Zero-Warning Check
Every `pgo-use-*` build must be verified against the exact source tree used for `pgo-gen` so that crate hashes match (`Cs965dHdIClRr` in Wave 6):
1. Confirm `rustc --version --verbose` LLVM major matches `llvm-profdata --version` (both LLVM 23).
2. Confirm the build log contains **`0` PGO hash-mismatch warnings** (`warning: Function control flow change detected` / `profdata` hash mismatch). Note: Wave 6 emits `1` benign LLVM startup-closure no-return-path notice in `start::install`, which is expected and harmless.
3. Confirm the SHA-256 of the built `tequila_native.dll` (and `tequila.exe` when `-BuildExe` is passed) is recorded alongside the build log.

---

## 4. Verification & Audit Commands

### Unit & Hardware-Adapter Test Suite (`test_tequila.ps1`)
Runs CPU crates in parallel and serializes D3D12 hardware-adapter tests (`--test-threads=1`):
```powershell
pwsh -NoProfile -File scripts/test_tequila.ps1 -Suite all
# Or split by suite:
pwsh -NoProfile -File scripts/test_tequila.ps1 -Suite cpu
pwsh -NoProfile -File scripts/test_tequila.ps1 -Suite gpu
```

### Benchmark Log Audit (`audit_logs.py`)
Audits flight logs for crashes, D3D12 device-removed/validation errors, and frame-time anomalies:
```powershell
python bench/audit_logs.py <path-to-flight-log-or-dir>
```

### Visual Parity Audit (`visual_mesh.py`)
Computes SSIM / PSNR / per-pixel delta across captured `visual-audit.route` frames against the stock baseline (note: `--shots` captures pre-DLFG native frames only):
```powershell
python bench/visual_mesh.py --baseline <stock-frames-dir> --candidate <candidate-frames-dir>
```
