# Tequila-FPS Changelog (`CHANGELOG-FPS.md`)

All performance changes in **Tequila-FPS v1.0.0** are strictly host-only Rust/D3D12 runtime optimizations built on upstream [**Tequila Native v1.0.0**](https://git.gtahub.st/github/recompdev--tequila) (`e5ae11a5`, GPL-3.0-or-later) with **`0` shader, `.dxil`, or `render.pack` diff lines**.

---

## v1.0.0 Wave 6 + Zero-Leakage 6-Regime Weighted LLVM 23.1.6 PGO-6 (`cc9fd6e9`)

### Highlights (10 Wave 6 Commits + Pruned Levers)

- **New Tier-0 & Tier-1 host optimizations:**
  - `TEQUILA_SUBMIT_WAIT_ELIDE` (`render/submit.rs`, `render/objects.rs`): 5-queue pre-flush wait elision, batched `go_batch`, and batched command-list return.
  - `TEQUILA_RT_SHARED_SCRATCH` (`render/rays.rs`, `render/structures.rs`, `render/rr.rs`, `render/estimate.rs`): shared 64 MiB graphics-queue RT scratch buffer.
  - `TEQUILA_VIEWS_COMING_EXACT` (`render/views.rs`): exact 2-level `is_coming` mask, PT-off dirty gate, zero-RMW `ALL=0` path, and Ray Reconstruction bind parity.
  - `TEQUILA_SL_TAG_NULL_CMD` (`render/streamline.rs`): omit `cmdBuffer` for `VALID_UNTIL_PRESENT` Streamline tags.
  - `TEQUILA_RECORDER_FAST_CELL` (`render/recorder.rs`): avoid `None` `Arc` drop glue in `bind_targets`, zero-size `Cell` generation counter, and boxed legacy fallback maps.
  - `TEQUILA_PLACES_OWN_GUARD` (`render/places.rs`): fast relaxed zero-check guard on `Places::own`.
  - `TEQUILA_JOB_ROOM_4X` (`engine/job_room.rs`): 4x job room pools.
  - `TEQUILA_ORDER_READY_FIX` (`engine/order.rs`): `ready_at` cap and `Took::taken` fix.
  - `TEQUILA_FUTEX_FAST_WAKE` (`engine/futex.rs`): fast futex wake path.
  - `TEQUILA_UPLOAD_CHUNKS_SCALE` (`render/files_card.rs`): RAM-scaled texture upload chunks.
  - `TEQUILA_STREAMED_ADAPTIVE_KEPT` (`system/streamed.rs`, Tier 1): adaptive RAM-scaled stream cache cap and waiter-gated wakeups.
  - `LARP_X3D_CCD` (`system/threads.rs`, default `auto`, `auto|ccd<N>|off`): soft CPU-set placement for dual-CCD Ryzen X3D CPUs (disabled by `TEQUILA_FPS_ALL=0`).
  - `TEQUILA_XMA_FAST_LOOP` (`larp-formats/src/xma.rs`): `#[inline(always)]` `Bits::bit`/`signed`.
  - `TEQUILA_BUFFER_DEADLINE_20FPS` (`engine/buffer_deadline.rs`): promoted to an individual Wave 6 toggle.
- **Benchmark & Visual QA harness (opt-in, never gated by `TEQUILA_FPS_ALL`):**
  - `LARP_BENCH_HDR_BEND` (`scene/route/bench.rs`): opt-in HDR highlight-bend verification hook during visual-audit captures, alongside stationary settle/post-snap burst QA, cluster/AABB/firefly checks, and `1080p CPU-bound` / `4K Non-PT Raster` profiles.
- **Cache-guard cleanup & 2-binary ZIP packaging:**
  - Removed `LARP_DXCACHE_GUARD` (`a14f7f5b`) so global NVIDIA `DXCache` is never touched.
  - Omitted 0-diff unsigned `native\tequila-native.exe` from both Wave 6 ZIPs so users keep official `v1.0.0`'s binary untouched.
- **Pruned Wave 6 candidates (did not survive ablation/soundness gates):**
  - `TEQUILA_CACHED_PIECES_PAD`, `TEQUILA_BUFFERS_SHARD_HINTS`, `TEQUILA_STORE_SLAB_SINGLE_IO`, `TEQUILA_REVERB_RADIX4_AVX2`, `TEQUILA_HOTSPOTS_SCAN64`, `TEQUILA_SEH_LOCAL_PROBE`, `TEQUILA_MAPPER_FAST_SIGNAL`, `TEQUILA_SCHED_SMT_BALANCE`, and `-EnableOrder`.
- **Zero-leakage PGO-6 (`pgo6.profdata`):**
  - Trained strictly on `pgo-diverse.route` + `pgo-cpu-stress.route` across 6 workload regimes (`3:3:1:1:1:1`), achieving **0% overlap** with `fast-screen`, `holdout-gate`, `ultra-gate`, and `visual-audit`.
  - `8,200,968` B, `23,413` functions, `339,263` blocks, `1.76T` weighted execution count, crate hash `Cs965dHdIClRr`, **`0` PGO hash-mismatch warnings** (`1` benign LLVM startup-closure no-return-path notice in `start::install`).

### Verified True 4-Way Ablation (`fast-screen`, `N=3`, 0% PGO Train Overlap)

*Rig: RTX 4090 24 GB (driver `621.47`, ReBAR ON), 4K HDR10 RenoDX.4 + DLSS Ray Reconstruction, 8C/16T AMD Zen 3 (`znver3`), Windows 11, fixed benchmark save state.*

| Arm (`N=3` unless noted) | `fast-screen` Avg (Mean ± SD) | 1% / 0.1% Low | `>=33ms` | `>=50ms` | GPU Util | `fast-drive-night` |
|---|---:|---:|---:|---:|---:|---:|
| **Stock `v1.0.0`** | `44.92 ± 0.33` (warm `N=2`: `45.09 ± 0.22`) | `24.09` / `16.57` (warm: `26.78` / `22.17`) | `167.3` (warm: `159.0`) | `2.0` (warm: `1.0`) | `86.4%` | `38.05` |
| **Fork No-PGO (`x86-64-v3`)** | `45.21 ± 0.35` (`+0.65%`) | `27.07` / `22.24` | `129.0` (`-22.9%`) | `1.3` | `87.6%` | `38.70` |
| **Stock `v1.0.0` + PGO (`znver3`)** | `45.76 ± 0.19` (`+1.87%`) | `28.22` / `24.45` | `83.7` (`-50.0%`) | `0` | `88.5%` | `39.65` |
| **Fork + PGO-6 `Universal x64`** | **`46.14 ± 0.15`** (`+2.72%`) | **`28.28` / `23.19`** | **`71.0`** (`-57.6%`) | `0.7` | `89.3%` | `40.25` |
| **Fork + PGO-6 `Ryzen Zen 3`** | **`46.27 ± 0.02`** (`+3.01%`, `+1.11%` vs Stock+PGO) | **`29.18` / `25.40`** | **`51.7`** (`-69.1%`, `-38.2%` vs Stock+PGO) | **`0`** | `89.4%` | **`40.35`** |
| *Fork `ALL=0` (`znver3` PGO-6, `N=1` sanity)* | *`45.22` (`+0.30` vs Stock, `-0.54` vs Stock+PGO)* | *`27.31` / `23.86`* | *`128`* | *`0`* | *`87.5%`* | *`38.80`* |

### Verified Multi-Suite + Visual QA + Smoke Results

*Wave 6 used the streamlined gate scope (`ultra-gate` and `4K DLAA` were omitted in Wave 6).*

| Suite / Arm | Stock `v1.0.0` | Wave 6 + PGO-6 (`cc9fd6e9`) | Delta vs Stock |
|---|---|---|---|
| **Ryzen Zen 3 (`fast-screen`, `N=3`, 4K DLSS-Q)** | `44.92 ± 0.33` (warm `N=2`: `26.78` 1% / `22.17` 0.1% / `159.0` `>=33ms`) | **`46.27 ± 0.02`** (`46.30` peak; `29.18` 1% / `25.40` 0.1% / `51.7` `>=33ms` / **`0`** `>=50ms`) | **`+1.35 FPS` (`+3.01%`)**, **`+0.51 FPS` (`+1.11%`)** vs Stock+PGO, 1% **`+8.96%`**, 0.1% **`+14.57%`** (vs warm Stock), **`-69.1%`** `>=33ms` |
| **Universal x64 (`fast-screen`, `N=3`, 4K DLSS-Q)** | `44.92 ± 0.33` (warm `N=2`: `26.78` 1% / `22.17` 0.1%) | **`46.14 ± 0.15`** (`46.31` peak; `28.28` 1% / `23.19` 0.1% / `71.0` `>=33ms`) | **`+1.22 FPS` (`+2.72%`)**, 1% **`+5.60%`**, 0.1% **`+4.60%`** (vs warm Stock), **`-57.6%`** `>=33ms` |
| **1080p CPU-Bound (`N=2`, DLSS-P, Universal x64)** | `47.19 ± 0.24` (`26.75` 1% / `23.62` 0.1% / `194.5` `>=33ms`; Stock+PGO `znver3`: `49.27 ± 0.27`, `77.5` `>=33ms`) | **`49.78 ± 0.25`** (`49.95` peak; `29.31` 1% / `24.80` 0.1% / **`47.5`** `>=33ms`; `fdn 40.80` @ `68.3%` GPU) | **`+2.59 FPS` (`+5.49%`)**, **`+0.51 FPS` (`+1.04%`)** over Stock+PGO `znver3`, 1% **`+9.57%`**, **`-75.6%`** `>=33ms` |
| **Unseen `4K holdout-gate` (`N=2` ABBA, Zen 3)** | `51.46 ± 0.00` (`37.73` 1% / `27.82` 0.1% / `4` `>=33ms` / `rec 12.21 ms` / `97.7%` GPU) | **`51.87 ± 0.06`** (`51.91` peak; `38.57` 1% / `28.95` 0.1% / `4` `>=33ms` / `rec 10.69 ms` / `98.4%` GPU) | **`+0.41 FPS` (`+0.80%`)**, 1% **`+2.23%`**, 0.1% **`+4.06%`**, `port-gellhorn-road` **`+2.47%`** |
| **`4K 2x FG` (`fast-screen`, `N=1` paired, Zen 3)** | `41.54` base (`83.08` disp; `25.98` 1% / `20.93` 0.1% / `211` `>=33ms`) | **`42.78` base (`85.56` disp)** (`27.04` 1% / `20.45` 0.1% / **`108`** `>=33ms` / `1.98–2.0` pics/f) | **`+1.24` base (`+2.48` disp / `+2.99%`)**, 1% **`+4.08%`**, **`-48.8%`** `>=33ms`, `fdn` **`+5.60%`** |
| **`4K Non-PT Raster` (`fast-screen`, `N=1` paired, Universal x64)** | `52.60` (`29.83` 1% / `24.28` 0.1% / `31` `>=33ms` / `rec 12.34 ms`) | **`54.18`** (`32.19` 1% / `27.39` 0.1% / **`9`** `>=33ms` / `rec 11.49 ms`) | **`+1.58 FPS` (`+3.00%`)**, 1% **`+7.91%`**, 0.1% **`+12.81%`**, **`-71.0%`** `>=33ms`, `fdn` **`+5.07%`** |
| **Visual QA & 4-Corner Smoke** | Stock / `ALL=0` baseline (`--shots` captures pre-DLFG native frames only) | 3 visual pairs: 13 dynamic-world diffs (passing AI cars/headlights in zones 02/03/06/08/10 + lightning bolt in zone 09), manual 13/13 inspection confirmed **0 rendering defects** (`tSSIM 0.964–0.999`, `0` flicker/firefly); `c3-fg2x-rr` & `c4-4gb-gov` 8-frame bursts **`2/2 PASS`**; 4-Corner Smoke **4/4 OK** (`c1-async-off-8w` `48.30`, `c3-fg2x-rr` `43.89`, `c4-4gb-gov` `46.67`, `c6-6c12t-16gb-emu` `47.21`) | **`0` real ERROR, `0` `guard_lock`, `0` `waitCPUFence`, `0` `out_of_order`, `0` `rsync_mismatch`, `0` rearms, `0` `1x`** |

### Verified Wave 6 PGO-6 Binary Metadata & SHA-256 Checksums

*Note: `native\tequila-native.exe` has 0 diff lines vs upstream `v1.0.0` and is intentionally omitted from Wave 6 ZIPs so users keep official `v1.0.0`'s binary untouched.*

| Binary | Target / Role | Size (Bytes) | SHA-256 |
|---|---|---:|---|
| `tequila.exe` | Host bootstrapper (`x86-64-v3`, `PARTS = &[]`, `native-pack` off) | `50,168,832` | `53C1043EDCECC409918F2EF8F3FBC0FB1E712972035AAD8B3D0F1A5574F8A6ED` |
| `native\tequila_native.dll` *(Ryzen Zen 3)* | AMD Zen 3 `znver3` (PGO-6) | `30,768,640` | `C37D291FEEE423A68DF8FBC7F670DBFE87B4D96FA3E2050D40FB2AB1CA329B5B` |
| `native\tequila_native.dll` *(Universal x64)* | Portable `x86-64-v3 +aes` (PGO-6) | `30,743,552` | `4BB23F5D5FE29A5CC35C7D474A553B23034AC1B3653B92A82B58B75CCF254E50` |

---

## v1.0.0 Wave 5 + Zero-Leakage 6-Regime Weighted LLVM 23.1.6 PGO-5 (`172f84b1`)

### Highlights (Wave 5A + 5B + Blind-Audit Hardening)

- **New Tier-0 & Tier-1 optimizations:**
  - `TEQUILA_PRESSURE_LOCKFREE_STATS` (`render/pressure.rs`): lock-free atomic memory-pressure stats fast path.
  - `TEQUILA_VIEWS_WORTH_PAGES` (`render/views.rs`): descriptor worth-page batching fast path.
  - `TEQUILA_PT_SLOTS_DIRTY` (`render/views.rs`, `render/pt/gpu.rs`): dirty-tracked path-tracing descriptor slot updates with coalesced WC uploads.
  - `TEQUILA_TARGETS_LIST_CACHE` (`render/targets.rs`): cached render-target list lookup.
  - `TEQUILA_MODS_SCOPED_JOB_HOOKS` (`mods.rs`, `mods/job_code.rs`, Tier 1): RVA-scoped `HookMask` matching so a mod referencing one engine job address does not blanket-disable unrelated CPU job hooks.
- **Blind-audit lifecycle & diff-hygiene hardening:**
  - Added explicit clean shutdown (`AtomicBool` + bounded join) and `summary_line()` telemetry to the background `D3DSCache` WAL thread (`render/journal.rs` + `ending.rs`).
  - Pruned dead/no-op code (`Views::told_word`, `LARP_PIPELINES_FAST_MADE`, `viewport_f32`/`quad_f32`), deduplicated `FastSum` and `is_fps_off`, and stripped non-crate bloat (`tests/holyroses/*.bcpack`, `examples/`, `tools/`, nested `Cargo.lock`) from `native/third-party/fast-bcpack-0.2.1/`.
  - Logged all 26 active levers at startup in `start.rs::log_fps_switches()`.
- **Zero-leakage PGO-5 (`pgo5.profdata`):**
  - `8,187,320` B, `23,376` functions, `1.95T` weighted execution count, crate hash `Cs7ybcOkgARzO`, `0` LLVM PGO warnings on both `znver3` and `x86-64-v3 +aes`.
- **Published reproducibility kit:** Added clean ASCII `.route` files, `.ini` profiles, `audit_logs.py`, `visual_mesh.py`, `test_tequila.ps1`, and `bench/PGO_REPRO.md`.

### Verified Wave 5 PGO-5 Binary Metadata & SHA-256 Checksums

| Binary | Target / Role | Size (Bytes) | SHA-256 |
|---|---|---:|---|
| `tequila.exe` | Host bootstrapper (`x86-64-v3`, `PARTS = &[]`, `native-pack` off) | `50,168,832` | `53C1043EDCECC409918F2EF8F3FBC0FB1E712972035AAD8B3D0F1A5574F8A6ED` |
| `native\tequila-native.exe` | Native PE patcher (`x86-64-v3`) | `271,360` | `18DD2D17229251721440444F07BB6DF059AD9BA072F7D1C497B15F8C5096A1DB` |
| `native\tequila_native.dll` *(Universal x64)* | Portable `x86-64-v3 +aes` (PGO-5) | `31,018,496` | `90E9D1A51017830CC7650510F45658787E354DC9463493AB17B795ABCF793CC2` |
| `native\tequila_native.dll` *(Ryzen Zen 3)* | AMD Zen 3 `znver3` (PGO-5) | `31,022,080` | `5C17DEBB2ECC63EE13DEAD45DB1E09858BD5D3EBD4E783FCBB98107BF33F3A73` |

---

## v1.0.0 Wave 4 + 6-Regime Weighted LLVM 23.1.6 PGO-4 (`9e63b205`)

- Rebased non-superseded Wave 1–3 runtime improvements onto upstream `v1.0.0` (`e5ae11a5`), pruned 15 superseded `v0.8.2` levers colliding with `v1.0.0` `_V2` subsystems and 7 regressive Wave 4A levers (`TEQUILA_LARGE_PAGES_AUTO`, `TEQUILA_CACHED_COPY_UNROLL`, `TEQUILA_FAST_MAP_SWEEP`, `TEQUILA_PIPELINES_TIERS`, `TEQUILA_ARCHIVE_RANDOM_ACCESS`, `LARP_PLACES_FAST_REMOVE`, `TEQUILA_PACE_SHORT_HOLD`).
- Added centralized `larp_core::fps` master switches (`TEQUILA_FPS_ALL`, `TEQUILA_FPS_TIER2`), `LARP_BENCH_BURST=<1..=32>`, and 3 helper `.bat` launchers.
