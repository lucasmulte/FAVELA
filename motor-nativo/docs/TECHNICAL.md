# Tequila-FPS v1.0.0 Wave 6 — Technical Reference

**Base:** Upstream **Tequila Native v1.0.0** (`recompdev/tequila`, tag `v1.0.0`, commit `e5ae11a5`), GPL-3.0-or-later.  
**Code/build commit:** `cc9fd6e9` (`0` shader/DXIL/`render.pack` diff lines vs `v1.0.0`).  
**Toolchain & PGO:** LLVM 23.1.6 (`rustc`), Zero-Leakage 6-Regime Weighted PGO-6 (`pgo6.profdata`, crate hash `Cs965dHdIClRr`, **`0` PGO hash-mismatch warnings** and `1` benign LLVM startup-closure no-return-path notice in `start::install` on both `znver3` and `x86-64-v3 +aes`).

---

## 1. Environment Toggle Matrix & Precedence Rules

All gated levers are evaluated centrally through `larp_core::fps` (`native/crates/larp-core/src/fps.rs`), and all **37 active levers** plus **2 master switches** are logged once on startup in `tequila-pc/src/start.rs::log_fps_switches()`.

### Precedence (Highest to Lowest)

1. **`TEQUILA_FPS_ALL` explicitly OFF** (`0`, `off`, `false`, `no`, case-insensitive, trimmed): forces every gated Tequila-FPS lever OFF unconditionally, even if an individual variable or `TEQUILA_FPS_TIER2=1` is set. Benchmark harness hooks (`LARP_BENCH_*`, `LARP_FRAME_TIMES_CSV`) are never gated here.
2. **Individual variable explicitly set** (non-empty trimmed): off-words (`0`/`off`/`false`/`no`) return `false`; on-words (`1`/`on`/`true`/`yes`) return `true`; unrecognized non-empty strings fall back to `default_on`. Overrides `TEQUILA_FPS_TIER2`, never `TEQUILA_FPS_ALL=0`.
3. **For `Tier::Tier2` levers only:** `TEQUILA_FPS_TIER2` explicitly ON returns `true` and explicitly OFF returns `false`; unset falls back to `default_on`.
4. **Fallback to `default_on`.** Setting `TEQUILA_FPS_ALL=1` never force-enables Tier 2 levers.

### What Remains Active Under `TEQUILA_FPS_ALL=0`

Setting `TEQUILA_FPS_ALL=0` disables every runtime-gated Tequila-FPS lever on the same binary, while the following compile-time and ungated soundness/lifecycle items remain active:

- **Compiler & PGO-6 code generation:** LLVM 23.1.6 profile-guided code layout (`pgo6.profdata`), `fat` LTO, `codegen-units=1`, target CPU tuning (`znver3` or `x86-64-v3 +aes`), and AVX2 C flags for `libmimalloc`/`libdeflate`.
- **Soundness & lifecycle fixes:** `views::says_all` Release/Acquire memory-ordering fix, `render/fast.rs` 4-word unrolled `Sum`, and `journal.rs` + `ending.rs` clean shutdown lifecycle (`AtomicBool` + bounded join).
- **Why `ALL=0` on a PGO-6 binary scores below `Stock+PGO`:** Because `pgo6.profdata` is trained with Wave 6 levers **ON**, setting `TEQUILA_FPS_ALL=0` routes execution through cold, un-profiled fallback branches. In our `N=1` sanity check on `fast-screen`, `Fork ALL=0` (`znver3` PGO-6) scored `45.22` avg (`-0.54 FPS` below `Stock+PGO` trained on Stock paths, while remaining `+0.30 FPS` above Stock No-PGO).

### Master Switches

| Variable | Default | Scope & Effect |
|---|---:|---|
| `TEQUILA_FPS_ALL` | unset | Set `=0` to unconditionally disable every gated Tequila-FPS lever for instant stock-parity A/B checks. Setting `=1` does not force-enable Tier 2 levers. |
| `TEQUILA_FPS_TIER2` | unset (`0`) | Set `=1` to enable all Tier 2 opt-in levers together unless individually overridden. Never overrides `TEQUILA_FPS_ALL=0`. |

### Helper Batch Launchers (`scripts/launchers/`)

All three plain-text batch wrappers live in `scripts/launchers/` and are **included in every release archive** beside `tequila.exe`. Each wrapper checks via `tasklist` that no existing `tequila-launcher.exe` window is already running so single-instance handoff never drops environment overrides:

| Launcher | Environment | Purpose |
|---|---|---|
| `Launch-Tequila-FPS.bat` | Clears `TEQUILA_FPS_ALL` & `TEQUILA_FPS_TIER2` | Clean default start (Tier-0/1 + PGO-6 ON, Tier-2 OFF). |
| `Launch-Tequila-FPS-OFF.bat` | `TEQUILA_FPS_ALL=0` | Instant same-binary stock-behavior comparison & bug bisection without reinstalling. |
| `Launch-Tequila-FPS-Tier2.bat` | `TEQUILA_FPS_TIER2=1` | Opt-in testing of Tier-2 trade-off levers (`TEQUILA_SYNC_LIGHTING_SPLIT`, `TEQUILA_POLKA_PRESENT_FIX`) alongside Tier-0/1. |

### Complete 37-Lever Startup Matrix (`start.rs::log_fps_switches()`)

#### Tier 0 — Default ON (32 Levers: 31 Boolean + `LARP_X3D_CCD=auto`)

| # | Variable | Default | Source File | Purpose |
|---:|---|---:|---|---|
| 1 | `TEQUILA_READ_NO_ZERO` | `1` | `tequila-pc/src/system/reads.rs` | Sound `MaybeUninit` file-read buffers avoiding redundant zero-fill before OS reads. |
| 2 | `TEQUILA_STORE_DIRECT_READ` | `1` | `tequila-pc/src/system/store.rs` | Direct unbuffered store read path avoiding intermediate copies. |
| 3 | `TEQUILA_STREAMED_FAST_MAP` | `1` | `tequila-pc/src/system/streamed.rs` | Fast memory-mapped streamed archive path. |
| 4 | `TEQUILA_COMPILED_ZERO_COPY` | `1` | `tequila-pc/src/render/compiled.rs` | Zero-copy compiled pipeline slice handling. |
| 5 | `TEQUILA_FAST_TARGET_BIND` | `1` | `tequila-pc/src/render/targets.rs` | Fast render-target bind path (`TargetBounds` layout & bind fast path). |
| 6 | `TEQUILA_BARRIER_TEX_CACHE` | `1` | `tequila-pc/src/render/layouts.rs` | Barrier texture layout lookup cache (`tex_cache`). |
| 7 | `TEQUILA_RUN_CACHE` | `1` | `tequila-pc/src/render/recorder.rs` | Command-list recorder run cache (`RunCache`). |
| 8 | `TEQUILA_VIEWS_FAST_VACANT` | `1` | `tequila-pc/src/render/views.rs` | Fast vacant descriptor slot finder. |
| 9 | `TEQUILA_VIEWS_WORTH_FAST` | `1` | `tequila-pc/src/render/views.rs` | Fast descriptor worth/reuse check (`WorthComing`, preserving `says_all` Release/Acquire ordering). |
| 10 | `TEQUILA_HEAP_LINEAR_SCAN` | `1` | `tequila-pc/src/render/files_card.rs` | Linear scan on small file-texture heap lists (`Heap::places`). |
| 11 | `TEQUILA_SURE_ROW` | `1` | `tequila-pc/src/render/space.rs` | Contiguous VA / row-stride fast path (automatically skipped under Wine; RAII `VirtualFree` on `Drop`). |
| 12 | `LARP_JOURNAL_WAL` | `1` | `tequila-pc/src/render/journal.rs`, `ending.rs` | Passive per-game `D3DSCache` SQLite WAL checkpointer at `BELOW_NORMAL` priority with explicit clean shutdown (`AtomicBool` + bounded join) and `summary_line()` telemetry; deletes 0 files. |
| 13 | `TEQUILA_BUFFER_DEADLINE_20FPS` | `1` | `tequila-pc/src/engine/buffer_deadline.rs` | 20 FPS buffer save deadline (promoted to individual Wave 6 toggle). |
| 14 | `TEQUILA_PRESSURE_LOCKFREE_STATS` | `1` | `tequila-pc/src/render/pressure.rs` | Lock-free atomic memory-pressure stats fast path. |
| 15 | `TEQUILA_VIEWS_WORTH_PAGES` | `1` | `tequila-pc/src/render/views.rs` | Descriptor worth-page batching fast path. |
| 16 | `TEQUILA_VIEWS_COMING_EXACT` | `1` | `tequila-pc/src/render/views.rs` | Exact 2-level `is_coming` mask, PT-off dirty gate, zero-RMW `ALL=0` path, and RR bind parity (Wave 6). |
| 17 | `TEQUILA_PT_SLOTS_DIRTY` | `1` | `tequila-pc/src/render/views.rs`, `render/pt/gpu.rs` | Dirty-tracked path-tracing descriptor slot bitmap + coalesced WC upload. |
| 18 | `TEQUILA_TARGETS_LIST_CACHE` | `1` | `tequila-pc/src/render/targets.rs` | Cached render-target list lookup. |
| 19 | `TEQUILA_SUBMIT_WAIT_ELIDE` | `1` | `tequila-pc/src/render/submit.rs`, `render/objects.rs` | 5-queue pre-flush wait elision, batched `go_batch`, and batched list return (Wave 6). |
| 20 | `TEQUILA_SL_TAG_NULL_CMD` | `1` | `tequila-pc/src/render/streamline.rs` | Omit `cmdBuffer` for `VALID_UNTIL_PRESENT` Streamline tags (Wave 6). |
| 21 | `TEQUILA_XMA_FAST_LOOP` | `1` | `larp-formats/src/xma.rs` | XMA2 AVX2 pointer-loop IMDCT + `#[inline(always)]` `Bits::bit`/`signed` (Wave 6). |
| 22 | `TEQUILA_XMA_POOL` | `1` | `larp-formats/src/xma.rs` | XMA2 static `BandLayout` and thread-local IMDCT scratch reuse. |
| 23 | `LARP_REVERB_SIMD` | `1` | `tequila-sound/src/reverb/convolver.rs` | AVX2+FMA SoA `Convolver` audio reverb path (runtime-gated on AVX2+FMA). |
| 24 | `TEQUILA_BCPACK_FAST_SCRATCH` | `1` | `third-party/fast-bcpack-0.2.1/src/rans.rs` | Vendored `fast-bcpack 0.2.1` safe reusable thread-local scratch buffer (no uninitialized `Vec::set_len`). |
| 25 | `TEQUILA_PLACES_OWN_GUARD` | `1` | `tequila-pc/src/render/places.rs` | Fast relaxed zero-check guard on `Places::own` (Wave 6). |
| 26 | `TEQUILA_RECORDER_FAST_CELL` | `1` | `tequila-pc/src/render/recorder.rs` | Avoid `None` `Arc` drop glue in `bind_targets`, zero-size `Cell` gen counter, and boxed legacy fallback maps (Wave 6). |
| 27 | `LARP_JOB_ROOM` | `1` | `tequila-pc/src/engine/job_room.rs` | 4x job room pools. In the FAVELA this is the fix of Tequila 1.1.0, in place of `TEQUILA_JOB_ROOM_4X`: `TEQUILA_FPS_ALL=0` does not turn it off, `LARP_JOB_ROOM=0` does. |
| 28 | `TEQUILA_ORDER_READY_FIX` | `1` | `tequila-pc/src/engine/order.rs` | `ready_at` cap & `Took::taken` fix (Wave 6). |
| 29 | `TEQUILA_FUTEX_FAST_WAKE` | `1` | `tequila-pc/src/engine/futex.rs` | Fast futex wake path (Wave 6). |
| 30 | `TEQUILA_RT_SHARED_SCRATCH` | `1` | `tequila-pc/src/render/rays.rs`, `render/structures.rs`, `render/rr.rs`, `render/estimate.rs` | Shared 64 MiB graphics-queue RT scratch buffer (Wave 6). |
| 31 | `TEQUILA_UPLOAD_CHUNKS_SCALE` | `1` | `tequila-pc/src/render/files_card.rs` | RAM-scaled texture upload chunks (Wave 6). |
| 32 | `LARP_X3D_CCD` | `auto` | `tequila-pc/src/system/threads.rs` | Soft CPU-set placement for dual-CCD Ryzen X3D CPUs (`auto|ccd<N>|off`, disabled by `TEQUILA_FPS_ALL=0`, Wave 6). |

#### Tier 1 — Default ON (3 Levers: Bounded CPU Timing / Scoped Hooks / Adaptive Cache)

| # | Variable | Default | Source File | Purpose |
|---:|---|---:|---|---|
| 33 | `TEQUILA_FILES_LOOK_OVER_BACKOFF` | `1` | `tequila-pc/src/render/files.rs` | Adaptive `look_over` scan backoff reducing redundant idle/busy file-texture sweeps. |
| 34 | `TEQUILA_MODS_SCOPED_JOB_HOOKS` | `1` | `tequila-pc/src/mods.rs`, `mods/job_code.rs` | RVA-scoped `HookMask` matching so a mod touching one job RVA does not blanket-disable unrelated CPU job hooks. |
| 35 | `TEQUILA_STREAMED_ADAPTIVE_KEPT` | `1` | `tequila-pc/src/system/streamed.rs` | Adaptive RAM-scaled stream cache cap & waiter-gated wakeups (Wave 6). |

#### Tier 2 — Opt-In (2 Levers, Default OFF)

| # | Variable | Default | Source File | What It Does | Trade-Off / Why OFF by Default |
|---:|---|---:|---|---|---|
| 36 | `TEQUILA_SYNC_LIGHTING_SPLIT` | `0` | `tequila-pc/src/engine/split.rs`, `engine/threads.rs` | Enables 4-way CPU lighting recording split on discrete sync pools when Async Compute is disabled (`LARP_PC_BESIDE=off` / `LARP_ASYNC_COMPUTE=0`) with `>= 6` workers, and bumps 6C/12T sync default from 5 to 6 workers. No-op when Async Compute is ON. | Bypasses `order.rs` command-page lending on sync pools and adds +3 graphics command lists/frame into the fixed 216-entry graphics pool. Under heavy sync-pool + 8-worker + 2x FG (V-Sync OFF) workloads it can exhaust the command-list pool (causing Streamline `waitCPUFence` stalls) or race dynamic shadow state (`sharpShadows`). |
| 37 | `TEQUILA_POLKA_PRESENT_FIX` | `0` | `tequila-pc/src/render/canvas.rs`, `render/pace.rs` | Applies borderless 4K downscale canvas sizing (`Canvas::for_window`) and fixes console 30/40 FPS cap tick rounding (`50,000 us -> 33,333 us` at 30 FPS; `33,333 us -> 25,000 us` at 40 FPS). | Alters borderless swapchain resolve dimensions and gameplay frame-pacer intervals compared to stock `v1.0.0`, which can interact differently with custom display scaling, VRR/FG, or specific frame-rate caps. |

*(Note: `LARP_DXCACHE_GUARD` was removed in Wave 6 commit `a14f7f5b` as part of cache-guard cleanup so global NVIDIA `DXCache` is never touched.)*

### Benchmark Harness Hooks (Opt-In, Zero Overhead When Unset)

Never gated by `TEQUILA_FPS_ALL`:

| Variable | Source File | Purpose |
|---|---|---|
| `LARP_BENCH_ROUTE=<path>` | `tequila-pc/src/scene/route.rs`, `route/bench.rs` | Runs a deterministic flight route timed frame by frame. |
| `LARP_BENCH_END=quit\|stay` | `tequila-pc/src/scene/route.rs` | Exits cleanly (exit code `0`) and flushes logs/CSV after the route completes. |
| `LARP_BENCH_SHOTS=1` | `tequila-pc/src/scene/route/bench.rs` | Captures per-zone swapchain PNGs (pre-DLFG native frames only) to `LARP_SCREENSHOTS`. |
| `LARP_BENCH_BURST=<1..=32>` | `tequila-pc/src/scene/route/bench.rs` | Combined with `LARP_BENCH_SHOTS=1`, saves `N` consecutive native swapchain PNGs per zone for temporal-flicker ABA checks. |
| `LARP_BENCH_HDR_BEND=1` | `tequila-pc/src/scene/route/bench.rs` | Opt-in HDR bend verification hook during visual-audit captures (Wave 6). |
| `LARP_FRAME_TIMES_CSV=<path>` | `tequila-pc/src/render/frame_times.rs` | Writes per-present frame-time intervals with route zone/phase annotations. |

---

## 2. Zero-Leakage 6-Regime Weighted LLVM 23.1.6 PGO-6 Methodology

### Training Regimes & Weights (`3:3:1:1:1:1`, Strictly Out-of-Sample)

To eliminate PGO-in-sample leakage completely, **every PGO-6 training flight runs exclusively on `pgo-diverse.route` and `pgo-cpu-stress.route`**. None of `fast-screen`, `holdout-gate`, `ultra-gate`, or `visual-audit` is ever used during PGO-6 training. All 4 weight-1 specialist regimes run on `pgo-cpu-stress.route` for zero-leakage capture speed while covering DLAA, 2x FG, Ultra PT, and sync/streaming corner paths (see [bench/PGO_REPRO.md](../bench/PGO_REPRO.md)):

| Weight | Profile File | Route | Workload / Settings |
|---:|---|---|---|
| **3** | `pgo6-diverse.profraw` | `pgo-diverse.route` | `4090-4k-dlssp-pgo.ini` (broad daytime/night/coastal/urban traversal) |
| **3** | `pgo6-cpu-stress.profraw` | `pgo-cpu-stress.route` | `4090-pgo-cpu-stress.ini` (5-zone 170 s dense crowd/traffic/portal CPU stress) |
| **1** | `pgo6-dlaa.profraw` | `pgo-cpu-stress.route` | 4K DLAA (GPU-bound pacing & low-latency submission) |
| **1** | `pgo6-fg2x.profraw` | `pgo-cpu-stress.route` | 2x Frame Generation (Streamline DLSS-G hot path) |
| **1** | `pgo6-ultra-pt.profraw` | `pgo-cpu-stress.route` | Ultra + Full Path Tracing (heavy RTAS/BLAS & descriptor paths) |
| **1** | `pgo6-corner.profraw` | `pgo-cpu-stress.route` | `LARP_ASYNC_COMPUTE=0` + `LARP_STREAM_BUDGET_MB=4096` (sync-pool & streaming pressure) |

- **Merged Profile Stats:** `pgo6.profdata` = `8,200,968` bytes, **`1.76T`** weighted total execution count across **`23,413`** functions and **`339,263`** blocks.
- **`x86-64-v3 +aes` CFG Parity:** Both `znver3` and `x86-64-v3 +aes` `pgo-use` builds pass matching target features so `files::use_aes` / `files::sum` share an identical control-flow graph with the `znver3` instrumentation build. Crate hash **`Cs965dHdIClRr`** and **`0` PGO hash-mismatch warnings** (`1` benign LLVM startup-closure no-return-path notice in `start::install`) are verified on both targets.

---

## 3. Verification Methodology, 4-Way Ablation & Full Results

**Test Rig:** RTX 4090 24 GB (NVIDIA driver `621.47`, ReBAR ON), 4K HDR10 RenoDX.4 + DLSS Ray Reconstruction, 8C/16T AMD Zen 3 (`znver3`), Windows 11, fixed benchmark save state. Wave 6 used the streamlined gate scope (`ultra-gate` and `4K DLAA` were omitted).

### True 4-Way Ablation (`fast-screen`, `N=3`, 0% PGO Train Overlap)

| Arm (`N=3` unless noted) | Avg FPS (Mean ± SD) | 1% / 0.1% Low | `>=33ms` | `>=50ms` | GPU Util | `fast-drive-night` |
|---|---:|---:|---:|---:|---:|---:|
| **Stock `v1.0.0`** | 44.92 ± 0.33 (warm `N=2`: 45.09 ± 0.22) | 24.09 / 16.57 (warm: 26.78 / 22.17) | 167.3 (warm: 159.0) | 2.0 (warm: 1.0) | 86.4% | 38.05 |
| **Fork No-PGO (`x86-64-v3`)** | 45.21 ± 0.35 (+0.65%) | 27.07 / 22.24 | 129.0 (-22.9%) | 1.3 | 87.6% | 38.70 |
| **Stock `v1.0.0` + PGO (`znver3`)** | 45.76 ± 0.19 (+1.87%) | 28.22 / 24.45 | 83.7 (-50.0%) | 0 | 88.5% | 39.65 |
| **Fork + PGO-6 `Universal x64`** | **46.14 ± 0.15 (+2.72%)** | **28.28 / 23.19** | **71.0 (-57.6%)** | 0.7 | 89.3% | 40.25 |
| **Fork + PGO-6 `Ryzen Zen 3`** | **46.27 ± 0.02 (+3.01%)** | **29.18 / 25.40** | **51.7 (-69.1%)** | **0** | 89.4% | **40.35** |
| *Fork `ALL=0` (`znver3` PGO-6, `N=1` sanity)* | *45.22 (+0.30 vs Stock, -0.54 vs Stock+PGO)* | *27.31 / 23.86* | *128* | *0* | *87.5%* | *38.80* |

### Multi-Suite Gate

| Suite / Arm | Stock `v1.0.0` | Wave 6 + PGO-6 (`cc9fd6e9`) | Delta vs Stock |
|---|---|---|---|
| **1080p CPU-Bound (`N=2`, DLSS-P, Universal x64)** | `47.19 ± 0.24` (`26.75` 1% / `23.62` 0.1% / `194.5` `>=33ms` / `75.3%` GPU; Stock+PGO `znver3`: `49.27 ± 0.27`, `77.5` `>=33ms`) | **`49.78 ± 0.25`** (`49.95` peak; `29.31` 1% / `24.80` 0.1% / `47.5` `>=33ms` / `78.7%` GPU; `fdn 40.80` @ `68.3%` GPU) | **`+2.59 FPS` (`+5.49%`)**, **`+0.51 FPS` (`+1.04%`)** over Stock+PGO `znver3`, 1% **`+9.57%`**, **`-75.6%`** `>=33ms` |
| **Unseen `4K holdout-gate` (`N=2` ABBA, Zen 3)** | `51.46 ± 0.00` (`37.73` 1% / `27.82` 0.1% / `4` `>=33ms` / `rec 12.21 ms` / `97.7%` GPU; `port-gellhorn-road 51.76`) | **`51.87 ± 0.06`** (`51.91` peak; `38.57` 1% / `28.95` 0.1% / `4` `>=33ms` / `rec 10.69 ms` / `98.4%` GPU; `port-gellhorn-road 53.04`) | **`+0.41 FPS` (`+0.80%`)**, 1% **`+2.23%`**, 0.1% **`+4.06%`**, `port-gellhorn-road` **`+2.47%`** |
| **`4K 2x FG` (`fast-screen`, `N=1` paired, Zen 3)** | `41.54` base (`83.08` disp; `25.98` 1% / `20.93` 0.1% / `211` `>=33ms` / `88.6%` GPU; `fdn 36.58`) | **`42.78` base (`85.56` disp)** (`27.04` 1% / `20.45` 0.1% / `108` `>=33ms` / `90.5%` GPU; `fdn 38.63`; `1.98–2.0` pics/f) | **`+1.24` base (`+2.48` disp / `+2.99%`)**, 1% **`+4.08%`**, **`-48.8%`** `>=33ms`, `fdn` **`+5.60%`** |
| **`4K Non-PT Raster` (`fast-screen`, `N=1` paired, Universal x64)** | `52.60` (`29.83` 1% / `24.28` 0.1% / `31` `>=33ms` / `rec 12.34 ms` / `80.8%` GPU; `fdn 43.35`) | **`54.18`** (`32.19` 1% / `27.39` 0.1% / `9` `>=33ms` / `rec 11.49 ms` / `83.1%` GPU; `fdn 45.55`) | **`+1.58 FPS` (`+3.00%`)**, 1% **`+7.91%`**, 0.1% **`+12.81%`**, **`-71.0%`** `>=33ms`, `fdn` **`+5.07%`** |

### Visual QA & 4-Corner Smoke

- **Visual QA (3 pairs, `--shots` captures pre-DLFG native frames only):** Across `Full-PT 10-zone 16-frame ABA Burst + HDR bend`, `Stock vs Fork single-shot Full-PT`, and `Stock vs Fork single-shot Non-PT Raster`, the hardened cluster detector flagged 13 dynamic-world diffs (passing AI cars/headlights in zones 02/03/06/08/10 and a live thunderstorm lightning bolt in zone 09). Manual inspection of all 13/13 3-panel diff PNGs confirmed **0 rendering defects** (pixel-identical static geometry, lighting, RT shadows, reflections, surfaces, and foliage; `tSSIM 0.964–0.999`, `0` flicker/firefly regressions).
- **FG2x & 4GB Gov 8-frame Bursts:** `c3-fg2x-rr` and `c4-4gb-gov` both passed `2/2 PASS (defects=none)`.
- **4-Corner Smoke (4/4 OK):** `c1-async-off-8w` `48.30`, `c3-fg2x-rr` `43.89` (`1.98–2.0` pics/f), `c4-4gb-gov` `46.67`, `c6-6c12t-16gb-emu` `47.21`; **`0` real ERROR, `0` `guard_lock`, `0` `waitCPUFence`, `0` `out_of_order`, `0` `rsync_mismatch`, `0` rearms, `0` `1x`**.

---

## 4. Tequila Launcher `v1.0.0` Compatibility & 2-Binary ZIPs

- **Why official `v1.0.0` must be launched once first:** Official Tequila Launcher prepares `native\render.pack` + `native\render.pack.from` (stamped with upstream's maker hash) from the user's game files and records its engine path in `launcher-config.json`. Because Tequila-FPS ships `tequila.exe` with `native-pack` OFF (`source.by = ""`), `making.rs` accepts upstream's `render.pack` + `render.pack.from` as `There::New` without modifying either file.
- **Non-overwriting `tequila.exe` (`apps/larp/build.rs`):** When `TEQUILA_NATIVE_DIR` is unset and `--features native-pack` is NOT enabled, `apps/larp/build.rs` emits `pub(super) static PARTS: &[Part] = &[];`, so `tequila.exe` never overwrites `native\tequila_native.dll` on launch.
- **2-Binary + 3-Launcher Release Bundle:** Because `native\tequila-native.exe` has `0` diff lines vs upstream `v1.0.0`, Wave 6 omits it from both release ZIPs so users keep official `v1.0.0`'s binary untouched. Both ZIPs overwrite ONLY `tequila.exe` and `native\tequila_native.dll`, and include the 3 plain-text helper `.bat` launchers, `README-FPS.txt`, `CHANGELOG-FPS.md`, `CREDITS.md`, and `LICENSE`, with zero proprietary NVIDIA/AMD/Intel DLLs and zero patched game executables (`native\tequila.exe`).

---

## 5. Building from Source & Testing Rules

### Prerequisites (Windows x64)

- Rust toolchain (`x86_64-pc-windows-msvc`, LLVM 23.1.6 for matching PGO-6 builds)
- Visual Studio C++ Build Tools + Windows SDK (`dxc.exe`)
- `llvm-profdata` from the matching Rust/LLVM toolchain (for PGO builds)

### Building Release Binaries

Note that `native/apps/game/Cargo.toml` defines package `tequila-game` with `[lib] name = "tequila_native"`, so building `-p tequila-game --lib` produces `tequila_native.dll`.

```powershell
# 1. Host bootstrapper (PARTS = &[], native-pack OFF; ensure TEQUILA_NATIVE_DIR is unset)
Remove-Item Env:TEQUILA_NATIVE_DIR -ErrorAction SilentlyContinue
$env:TEQUILA_NATIVE_LIST = "<path-to-v1.0.0-render.pipelines>"
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C target-feature=+aes"
cargo build --release --locked --target x86_64-pc-windows-msvc -p larp --bin tequila

# 2a. Ryzen Zen 3 tequila_native.dll (package tequila-game --lib with PGO-6 profile)
$env:CARGO_PROFILE_RELEASE_LTO = "fat"
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1"
$env:RUSTFLAGS = "-C target-cpu=znver3 -C profile-use=<path-to-pgo6.profdata>"
cargo build --manifest-path native/Cargo.toml --release --locked --target x86_64-pc-windows-msvc -p tequila-game --lib

# 2b. Portable Universal x64 tequila_native.dll (package tequila-game --lib with PGO-6 +aes CFG parity)
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C target-feature=+aes -C profile-use=<path-to-pgo6.profdata>"
cargo build --manifest-path native/Cargo.toml --release --locked --target x86_64-pc-windows-msvc -p tequila-game --lib
```

### Safe Test Execution (`scripts\test_tequila.ps1`)

- Always use `scripts\test_tequila.ps1` (`CpuThreads=4`, `BuildTimeoutSeconds=300`, `TimeoutSeconds=90`, process-tree kill watchdog) — never raw unbounded `cargo test` on D3D12 hardware tests.
- `test_tequila.ps1` automatically isolates `render::recorder::tests::hooks::the_engines_calls_reach_the_recorder_and_its_own_functions_as_they_should` and skips the 5 upstream `v1.0.0` env-sensitive tests by default (`-IncludeStockEnvSensitive` to unskip).

---

## 6. Do-Not-Repeat List

- Never edit game shaders, `.dxil`, or `render.pack`.
- Never touch or prune global `%LOCALAPPDATA%\NVIDIA\DXCache`.
- Never use uninitialized `Vec::set_len` before writing buffers.
- Never train PGO on `fast-screen`, `holdout-gate`, `ultra-gate`, or `visual-audit` routes.
- Never omit `-C target-feature=+aes` on `x86-64-v3` `pgo-use` builds when reusing `znver3` `pgo-gen` profiles.
- Never ship DLL-only ZIPs without matching non-overwriting `tequila.exe` (`PARTS = &[]`, `native-pack` off), and never bundle proprietary NVIDIA/AMD/Intel runtime DLLs or patched `native\tequila.exe`.
- Never re-introduce pruned Wave 4A/5A/6 levers:
  - **Wave 4A/5A pruned:** `TEQUILA_LARGE_PAGES_AUTO`, `TEQUILA_CACHED_COPY_UNROLL`, `TEQUILA_FAST_MAP_SWEEP`, `TEQUILA_PIPELINES_TIERS`, `TEQUILA_ARCHIVE_RANDOM_ACCESS`, `LARP_PLACES_FAST_REMOVE`, `TEQUILA_PACE_SHORT_HOLD`, `LARP_PIPELINES_FAST_MADE`, `Views::told_word`, `TEQUILA_THIN_LIGHTING`.
  - **Wave 6 pruned:** `TEQUILA_CACHED_PIECES_PAD`, `TEQUILA_BUFFERS_SHARD_HINTS`, `TEQUILA_STORE_SLAB_SINGLE_IO`, `TEQUILA_REVERB_RADIX4_AVX2`, `TEQUILA_HOTSPOTS_SCAN64`, `TEQUILA_SEH_LOCAL_PROBE`, `TEQUILA_MAPPER_FAST_SIGNAL`, `TEQUILA_SCHED_SMT_BALANCE`, `-EnableOrder`.
- Never link `tequila-game` with `rust-lld`, and avoid hot struct layout churn, EcoQoS, `DIFF_UAV`, `LARP_JOB_IDLE_CUTOFF`, `LARP_JOB_LOOK_BACKOFF`, `LARP_PC_CUTS_JOIN`, `LARP_MAPPER_NOWAIT`, `LARP_SM_6_10`, and Nerr Pass 33A scoped barriers (`+2.88 ms`).
