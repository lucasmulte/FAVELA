# Tequila-FPS v1.0.0 Wave 4 — Technical Reference

**Base:** Upstream **Tequila Native v1.0.0** (`recompdev/tequila`, tag `v1.0.0`, commit `e5ae11a5`), GPL-3.0-or-later.  
**Fork tip:** `custom/tequila-fps-v100` @ `9e63b205` (`0` shader/DXIL/`render.pack` diff lines vs `v1.0.0`).  
**Toolchain & PGO:** LLVM 23.1.6 (`rustc`), 6-Regime Weighted PGO-4 (`pgo4.profdata`, crate hash `Cs7ybcOkgARzO` verified on both `znver3` and `x86-64-v3 +aes`).

---

## 1. Environment Toggle Matrix & Precedence Rules

All gated levers are evaluated centrally through `larp_core::fps` (`native/crates/larp-core/src/fps.rs`), and their effective state is logged once on startup in `tequila-pc/src/start.rs`.

### Precedence (Highest to Lowest)

1. **`TEQUILA_FPS_ALL` explicitly OFF** (`0`, `off`, `false`, `no`, case-insensitive, trimmed): forces every gated Tequila-FPS lever OFF unconditionally, even if an individual variable or `TEQUILA_FPS_TIER2=1` is set. Benchmark harness hooks (`LARP_BENCH_*`, `LARP_FRAME_TIMES_CSV`) are never gated here.
2. **Individual variable explicitly set** (non-empty trimmed): off-words (`0`/`off`/`false`/`no`) return `false`; on-words (`1`/`on`/`true`/`yes`) return `true`; unrecognized non-empty strings fall back to `default_on`. Overrides `TEQUILA_FPS_TIER2`, never `TEQUILA_FPS_ALL=0`.
3. **For `Tier::Tier2` levers only:** `TEQUILA_FPS_TIER2` explicitly ON returns `true` and explicitly OFF returns `false`; unset falls back to `default_on`.
4. **Fallback to `default_on`.** Setting `TEQUILA_FPS_ALL=1` never force-enables opt-in guards (`LARP_DXCACHE_GUARD`) or Tier 2 levers.

### Master Switches

| Variable | Default | Scope & Effect |
|---|---:|---|
| `TEQUILA_FPS_ALL` | unset | Set `=0` to unconditionally disable every gated Tequila-FPS lever for instant stock-parity A/B checks. Setting `=1` does not force-enable opt-in or Tier 2 levers. |
| `TEQUILA_FPS_TIER2` | unset (`0`) | Set `=1` to enable all Tier 2 opt-in levers together unless individually overridden. Never overrides `TEQUILA_FPS_ALL=0`. |

### Helper Batch Launchers (`scripts/launchers/`)

All three plain-text batch wrappers live in `scripts/launchers/` and are packaged beside `tequila.exe` in future release archives. Each wrapper checks via `tasklist` that no existing `tequila-launcher.exe` window is already running so single-instance handoff never drops environment overrides:

| Launcher | Environment | Purpose |
|---|---|---|
| `Launch-Tequila-FPS.bat` | Clears `TEQUILA_FPS_ALL` & `TEQUILA_FPS_TIER2` | Clean default start (Tier-0 + PGO ON, Tier-2 OFF). |
| `Launch-Tequila-FPS-OFF.bat` | `TEQUILA_FPS_ALL=0` | Instant same-binary stock-behavior comparison & bug bisection without reinstalling. |
| `Launch-Tequila-FPS-Tier2.bat` | `TEQUILA_FPS_TIER2=1` | Opt-in testing of Tier-2 trade-off levers (`TEQUILA_SYNC_LIGHTING_SPLIT`, `TEQUILA_POLKA_PRESENT_FIX`) alongside Tier-0. |

### Tier 0 — Default ON (Strictly Semantics-Preserving CPU / Memory / I/O / WAL)

| Variable | Default | Source File | Purpose |
|---|---:|---|---|
| `TEQUILA_READ_NO_ZERO` | `1` | `tequila-pc/src/system/reads.rs` | Sound `MaybeUninit` file-read buffers avoiding redundant zero-fill before OS reads. |
| `TEQUILA_STORE_DIRECT_READ` | `1` | `tequila-pc/src/system/store.rs` | Direct unbuffered store read path avoiding intermediate copies. |
| `TEQUILA_STREAMED_FAST_MAP` | `1` | `tequila-pc/src/system/streamed.rs` | Fast memory-mapped streamed archive path. |
| `LARP_PIPELINES_FAST_MADE` | `1` | `tequila-pc/src/render/pipelines.rs` | Lock-free `Acquire` hot-hit pipeline `Made` cache lookup. |
| `TEQUILA_COMPILED_ZERO_COPY` | `1` | `tequila-pc/src/render/compiled.rs` | Zero-copy compiled pipeline slice handling. |
| `TEQUILA_FAST_TARGET_BIND` | `1` | `tequila-pc/src/render/targets.rs` | Fast render-target bind path (`TargetBounds` layout & bind fast path). |
| `TEQUILA_BARRIER_TEX_CACHE` | `1` | `tequila-pc/src/render/layouts.rs` | Barrier texture layout lookup cache (`tex_cache`). |
| `TEQUILA_RUN_CACHE` | `1` | `tequila-pc/src/render/recorder.rs` | Command-list recorder run cache (`RunCache`). |
| `TEQUILA_VIEWS_FAST_VACANT` | `1` | `tequila-pc/src/render/views.rs` | Fast vacant descriptor slot finder. |
| `TEQUILA_VIEWS_WORTH_FAST` | `1` | `tequila-pc/src/render/views.rs` | Fast descriptor worth/reuse check (`WorthComing`/`told_word`, preserving `says_all` Release/Acquire ordering). |
| `TEQUILA_HEAP_LINEAR_SCAN` | `1` | `tequila-pc/src/render/files_card.rs` | Linear scan on small file-texture heap lists (`Heap::places`). |
| `TEQUILA_SURE_ROW` | `1` | `tequila-pc/src/render/space.rs` | Contiguous VA / row-stride fast path (automatically skipped under Wine; RAII `VirtualFree` on `Drop`). |
| `LARP_JOURNAL_WAL` | `1` | `tequila-pc/src/render/journal.rs` | Passive per-game `D3DSCache` SQLite WAL checkpointer running at `BELOW_NORMAL` priority; deletes 0 files. |
| `TEQUILA_BCPACK_FAST_SCRATCH` | `1` | `third-party/fast-bcpack-0.2.1/src/rans.rs` | Vendored `fast-bcpack 0.2.1` safe high-water thread-local scratch reuse (no uninitialized `Vec::set_len`). |
| `TEQUILA_XMA_FAST_LOOP` | `1` | `larp-formats/src/xma.rs` | XMA2 AVX2 pointer-loop IMDCT. |
| `TEQUILA_XMA_POOL` | `1` | `larp-formats/src/xma.rs` | XMA2 static `BandLayout` and thread-local IMDCT scratch reuse. |
| `LARP_REVERB_SIMD` | `1` | `tequila-sound/src/reverb/convolver.rs` | AVX2+FMA SoA `Convolver` audio reverb path. |
| *(20 FPS `buffer_deadline`)* | `1` | `tequila-pc/src/engine/buffer_deadline.rs` | 20 FPS buffer save deadline; gated only by `TEQUILA_FPS_ALL=0`. |

### Tier 0 — Opt-In (Default OFF)

| Variable | Default | Source File | Purpose |
|---|---:|---|---|
| `LARP_DXCACHE_GUARD` | `0` | `tequila-pc/src/render/journal.rs` | 4 GiB NVIDIA `DXCache` paired `.bin`/`.toc` overflow guard. Global `%LOCALAPPDATA%\NVIDIA\DXCache` is never pruned by default; set `=1` explicitly to opt in. |

### Tier 1 — Default ON (Bounded CPU Timing)

| Variable | Default | Source File | Purpose |
|---|---:|---|---|
| `TEQUILA_FILES_LOOK_OVER_BACKOFF` | `1` | `tequila-pc/src/render/files.rs` | Adaptive `look_over` scan backoff reducing redundant idle/busy file-texture sweeps. |

### Tier 2 — Opt-In (Default OFF)

Tier-2 levers modify GPU command-list splitting, swapchain resolve sizing, or frame-pacer timing rather than pure CPU overhead, so they remain **OFF by default**. Enable individually (`=1`) or together with `TEQUILA_FPS_TIER2=1` / `Launch-Tequila-FPS-Tier2.bat` (always overridden by `TEQUILA_FPS_ALL=0`):

| Variable | Default | Source File | What It Does | Trade-Off / Why OFF by Default |
|---|---:|---|---|---|
| `TEQUILA_SYNC_LIGHTING_SPLIT` | `0` | `tequila-pc/src/engine/split.rs`, `engine/threads.rs` | Enables 4-way CPU lighting recording split on discrete sync pools when Async Compute is disabled (`LARP_PC_BESIDE=off` / `LARP_ASYNC_COMPUTE=0`) with `>= 6` workers, and bumps 6C/12T sync default from 5 to 6 workers. No-op when Async Compute is ON. | Bypasses `order.rs` command-page lending on sync pools and adds +3 graphics command lists/frame into the fixed 216-entry graphics pool. Under heavy sync-pool + 8-worker + 2x FG (V-Sync OFF) workloads it can exhaust the command-list pool (causing Streamline `waitCPUFence` stalls) or race dynamic shadow state (`sharpShadows` / moving-car shadow flicker); also flips AMD 6C/12T sync defaults. |
| `TEQUILA_POLKA_PRESENT_FIX` | `0` | `tequila-pc/src/render/canvas.rs`, `render/pace.rs` | Applies borderless 4K downscale canvas sizing (`Canvas::for_window`) and fixes console 30/40 FPS cap tick rounding (`50,000 us -> 33,333 us` at 30 FPS; `33,333 us -> 25,000 us` at 40 FPS). | Alters borderless swapchain resolve dimensions and gameplay frame-pacer intervals compared to stock `v1.0.0`, which can interact differently with custom display scaling, VRR/FG, or specific frame-rate caps. Only opt in if hitting borderless 4K scaling mismatches or broken 30/40 FPS caps. |

### Benchmark Harness Hooks (Opt-In, Zero Overhead When Unset)

Never gated by `TEQUILA_FPS_ALL`:

| Variable | Source File | Purpose |
|---|---|---|
| `LARP_BENCH_ROUTE=<path>` | `tequila-pc/src/scene/route.rs`, `route/bench.rs` | Runs a deterministic flight route timed frame by frame. |
| `LARP_BENCH_END=quit\|stay` | `tequila-pc/src/scene/route.rs` | Exits cleanly (exit code `0`) and flushes logs/CSV after the route completes. |
| `LARP_BENCH_SHOTS=1` | `tequila-pc/src/scene/route/bench.rs` | Captures per-zone swapchain PNGs to `LARP_SCREENSHOTS`. |
| `LARP_BENCH_BURST=<1..=32>` | `tequila-pc/src/scene/route/bench.rs` | Combined with `LARP_BENCH_SHOTS=1`, saves `N` consecutive native swapchain PNGs per zone for temporal-flicker ABA checks. |
| `LARP_FRAME_TIMES_CSV=<path>` | `tequila-pc/src/render/frame_times.rs` | Writes per-present frame-time intervals with route zone/phase annotations. |

---

## 2. 6-Regime Weighted LLVM 23.1.6 PGO-4 Methodology

### Training Regimes & Weights (`3:3:1:1:1:1`)

Because LLVM `-C profile-generate=<dir>` overwrites `default_<m>_0.profraw` on subsequent launches, each training flight's `.profraw` is immediately moved out of `pgo\raw\` into `pgo\raw-pgo4\` before starting the next flight, then merged with `llvm-profdata merge`:

| Weight | Profile File | Workload / Settings |
|---:|---|---|
| **3** | `pgo4-diverse.profraw` | `pgo-diverse.route` at `4090-4k-dlssp-pgo.ini` (broad daytime/night/coastal/urban traversal) |
| **3** | `pgo4-cpu-stress.profraw` | `bench/routes/pgo-cpu-stress.route` (5-zone 170 s Vice City CPU-stress: `city-crowd-day`, `city-strip-night-rain`, `downtown-gridlock-snaps`, `city-trees-lod-fog`, `interior-portal-swap`) at `pgo/4090-pgo-cpu-stress.ini` (`crowd_density=100%`, `traffic_density=100%`, `upscaler_mode=ultra performance`) |
| **1** | `pgo4-dlaa.profraw` | `fast-screen` at 4K DLAA (GPU-bound pacing & low-latency submission) |
| **1** | `pgo4-fg2x.profraw` | `fast-screen` at 2x Frame Generation (Streamline DLSS-G hot path) |
| **1** | `pgo4-ultra-pt.profraw` | `fast-screen` at Ultra + Full Path Tracing (heavy RTAS/BLAS & descriptor paths) |
| **1** | `pgo4-corner.profraw` | `fast-screen` with `LARP_ASYNC_COMPUTE=0` + `LARP_STREAM_BUDGET_MB=4096` (sync-pool & streaming pressure) |

### Leakage Guard & CFG Parity

- **0% Holdout & Visual-Audit Overlap:** Neither `holdout-gate` (`atlantic-coast`, `emerald-spring`, `port-gellhorn-road`) nor `visual-audit` is ever used during PGO training.
- **Merged Profile Stats:** `pgo4.profdata` = `8,169,584` bytes, **`1.96T`** weighted total execution count across **`23,333`** functions.
- **`x86-64-v3 +aes` CFG Parity:** Both the `znver3` and portable `x86-64-v3` `pgo-use` builds pass matching target features (`-C target-cpu=x86-64-v3 -C target-feature=+aes` for Universal x64) so `files::use_aes` / `files::sum` share an identical control-flow graph with the `znver3` instrumentation build. Crate hash **`Cs7ybcOkgARzO`** is verified on both `znver3` and `x86-64-v3 +aes` builds.

---

## 3. Verification Methodology & Full Results

**Test Rig:** RTX 4090 24 GB (NVIDIA driver `621.47`, ReBAR ON), 4K HDR10 RenoDX.4 + DLSS Ray Reconstruction, 8C/16T AMD Zen 3 (`znver3`), Windows 11, fixed benchmark save state.

### 7-Arm Performance Gate

| Arm / Suite | Stock `v1.0.0` | Wave 4 PGO-4 (`9e63b205`) | Delta vs Stock |
|---|---|---|---|
| **1. ABBA `fast-screen` (`Ryzen Zen 3`, 4K DLSS-Q)** | `42.24` mean (`R1=42.75`, `R2=41.72`, `25.70` 1% / `22.15` 0.1% / `375.5` `>=33ms` / `82.5%` GPU; `downtown 49.56`, `fast-drive-night 35.10`) | **`44.70` mean** (peak **`44.95`**, `27.34` mean / `27.73` peak 1% / `22.86` mean / `23.77` peak 0.1% / **`121.5`** `>=33ms` / `0` `>=50ms` on C2 / `86.7%` GPU; `downtown 52.85`, `fast-drive-night 38.14`) | **`+2.46 FPS` (`+5.82%`)**, **`-67.6%`** `>=33ms`, `fast-drive-night` **`+8.66%`** |
| **2. Portable `Universal x64` (`x86-64-v3 +aes`, `fast-screen`, 4K DLSS-Q)** | `42.24` ABBA mean (`42.92` solo) | **`44.72` avg** (`27.55` 1% / **`24.58`** 0.1% / **`149`** `>=33ms` / **`0`** `>=50ms` / `86.7%` GPU; `abismo 53.59`, `downtown 53.58`, `fast-drive-night 37.83`) | **`+2.48 FPS` (`+5.87%`)** vs ABBA (`+1.80` / `+4.20%` vs solo), **`-60.3%`** `>=33ms` vs ABBA |
| **3. `ultra-gate` (338 s 4-zone, `Ryzen Zen 3`)** | `46.36` (`27.94` 1% / `25.05` 0.1% / `269` `>=33ms` / `87.3%` GPU; `fast-drive 40.21`) | **`47.17`** (`28.51` 1% / `24.92` 0.1% / **`144`** `>=33ms` / **`0`** `>=50ms` / `89.4%` GPU; `fast-drive 41.74`) | **`+0.81 FPS` (`+1.75%`)**, **`-46.5%`** `>=33ms`, `fast-drive` **`+3.80%`** |
| **4. Unseen `holdout-gate` (0% PGO overlap: `atlantic-coast`, `emerald-spring`, `port-gellhorn-road`)** | `51.05` (`37.27` 1% / `26.48` 0.1% / `39` `>=25ms` / `1` `>=50ms` / `96.2%` GPU; `port-gellhorn-road 49.83`) | **`52.23`** (`39.31` 1% / **`32.18`** 0.1% / **`26`** `>=25ms` / **`0`** `>=50ms` / `98.1%` GPU; `port-gellhorn-road 53.44`) | **`+1.18 FPS` (`+2.31%`)**, 1% **`+2.04`**, 0.1% **`+5.70` (`+21.5%`)**, **`-33.3%`** `>=25ms`, `port-gellhorn-road` **`+7.24%`** |
| **5. `4K DLAA` (`fast-screen`, GPU-bound)** | `32.89` (`23.68` 1% / `18.16` 0.1% / `4` `>=50ms` / `98.2%` GPU) | **`32.95`** (`24.31` 1% / **`22.22`** 0.1% / **`0`** `>=50ms` / `98.8%` GPU) | 0.1% **`+4.06` (`+22.4%`)**, **`0`** `>=50ms` |
| **6. `2x FG` (`4090-4k-dlssq-fg2x`, `fast-screen`)** | `40.95` base (`81.90` disp, `26.07` 1% / `22.14` 0.1% / `267` `>=33ms`) | **`42.16` base (`84.32` disp)** (`27.81` 1% / **`24.00`** 0.1% / **`96`** `>=33ms` / **`0`** `>=50ms` / `89.8%` GPU; `1.99–2.00` pics/f, `0` rearms, `0` `1x` warns) | **`+1.21` base (`+2.42` disp / `+2.95%`)**, **`+8.4%`** 0.1% low, **`-64.0%`** `>=33ms`, `0` rearms |

### 10-Zone Ultra+PT 16-Frame ABA Pixelmesh, 4-Corner Smoke & Log Audit

- **Extended 10-zone `visual-audit`:** Covers day/night glass RT reflections, road lamps, ocean, interior GI, `dawn-fog-rays`, `sunset-rays-trees`, `downtown-rain-rt`, `night-thunder-fog`, and `traffic-lookback-snap` (180° flip).
  - DLSS-Q performance: `49.44` FPS vs Stock `49.43` FPS.
  - Full Path Tracing + Ultra 16-frame ABA Burst (`TEQUILA_FPS_ALL=0` vs ON, 160 captured native swapchain PNGs via `LARP_BENCH_BURST=16`): **`10/10 PASS`** (`SSIM 0.923–0.995`, `luma_drift < 0.004`, `aba_ratio 0.88–1.24`, `0` real black tiles).
- **4-Corner Config Smoke (`corner-smoke` — moving traffic + 2× 180° look-back + night rain):**
  - `c1-async-off-8w`: `44.89` FPS
  - `c2-sharp-rtlow`: `45.84` FPS
  - `c3-fg2x-rr`: `43.45` base / `86.90` disp vs Stock `41.83` (`+3.87%`)
  - Log audit (`audit_logs.py`): **`0` errors, `0` `guard_lock`, `0` `waitCPUFence`, `0` `Out of order`, `0` rearms, `0` detected temporal flicker**.
- **Scope caveat:** Automated checks cover our RTX 4090 / Zen 3 test rig and the configurations above; untested hardware, driver, or mod combinations may still differ. Users can set `TEQUILA_FPS_ALL=0` at any time to compare directly against stock `v1.0.0` behavior.

---

## 4. Tequila Launcher `v1.0.0` Compatibility

- **Why official `v1.0.0` must be launched once first:** Official Tequila Launcher prepares `native\render.pack` + `native\render.pack.from` (stamped with upstream's maker hash) from the user's game files and records its engine path in `launcher-config.json`. Because Tequila-FPS ships `tequila.exe` with `native-pack` OFF (`source.by = ""`), `making.rs` accepts upstream's `render.pack` + `render.pack.from` as `There::New` without modifying either file — so users can restore the 3 stock `v1.0.0` binaries later with zero shader recompilation (do not delete or manually alter `native\render.pack.from`, or official `v1.0.0` will see `There::Older` and rebuild `render.pack`).
- **Non-overwriting `tequila.exe` (`apps/larp/build.rs`):** When `TEQUILA_NATIVE_DIR` is unset and `--features native-pack` is NOT enabled, `apps/larp/build.rs` emits `pub(super) static PARTS: &[Part] = &[];` (and optional `GIVEN` pipeline list). As a result, the shipped `tequila.exe` host bootstrapper never unpacks or overwrites `native\tequila_native.dll` or `native\tequila-native.exe` on launch.
- **`follow_matching_engine` (`launcher/src-tauri/src/config.rs`):** On startup, `tequila-launcher.exe` checks whether the `tequila.exe` beside the launcher shares its `TEQUILA_BUILD_ID`. Keeping `tequila.exe` in the same `Tequila v1.0.0` folder alongside the official launcher ensures clean launch behavior without reverting to an older release folder. Do not click the launcher's built-in **Update** button, which will overwrite our 3 binaries with stock upstream files.
- **3-Binary Release Bundle:** Every release ZIP ships strictly the 3 matched open-source binaries (`tequila.exe`, `native\tequila_native.dll`, `native\tequila-native.exe`) plus the 3 plain-text helper batch launchers from `scripts/launchers/` (`Launch-Tequila-FPS.bat`, `Launch-Tequila-FPS-OFF.bat`, `Launch-Tequila-FPS-Tier2.bat`), with zero proprietary NVIDIA/AMD/Intel DLLs and zero patched game executables (`native\tequila.exe`).
- **Fresh Launcher Folder E2E Verification:** Verified end-to-end by extracting `Tequila-FPS-v1.0.0-Wave4-Universal-x64.zip` into a brand-new isolated folder containing official `v1.0.0` `D3D12\`, `dlss\`, `streamline\`, `xess\`, and `native\render.pack` + matching `render.pack.from`, then launching via `tequila.exe run --execute <game_scarlett_master.exe> -- -skipToIIS` (`LARP_ENGINE=native`). Confirmed `tequila.exe` auto-generated `native\tequila.exe` (`120,202,240` B), wrote `native\render.pipelines` (`65,449,728` B), staged `native\D3D12\D3D12Core.dll`, skipped `render.pack` rebuild, preserved `native\tequila_native.dll` SHA-256 unchanged, loaded RenoDX.4 + Streamline + Tier-0 toggles, and exited cleanly (`0`).

---

## 5. Building from Source & Testing Rules

### Prerequisites (Windows x64)

- Rust toolchain (`x86_64-pc-windows-msvc`, LLVM 23.1.6 for matching PGO-4 builds)
- Visual Studio C++ Build Tools + Windows SDK (`dxc.exe`)
- `llvm-profdata` from the matching Rust/LLVM toolchain (for PGO builds)

### Building Release Binaries

```powershell
# 1. Host bootstrapper (PARTS = &[], native-pack OFF; ensure TEQUILA_NATIVE_DIR is unset)
Remove-Item Env:TEQUILA_NATIVE_DIR -ErrorAction SilentlyContinue
$env:TEQUILA_NATIVE_LIST = "<path-to-v1.0.0-render.pipelines>"
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C target-feature=+aes"
cargo build --release --locked -p larp --bin tequila --target x86_64-pc-windows-msvc

# 2. Native PE patcher
$env:CARGO_PROFILE_RELEASE_LTO = "fat"
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1"
cargo build --release --locked --manifest-path native\Cargo.toml -p tequila-game --bin tequila-native --target x86_64-pc-windows-msvc

# 3a. Portable Universal x64 tequila_native.dll (with PGO-4 profile +aes CFG parity)
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C target-feature=+aes -C profile-use=<path-to-pgo4.profdata>"
cargo build --release --locked --manifest-path native\Cargo.toml -p tequila-game --lib --target x86_64-pc-windows-msvc

# 3b. Ryzen Zen 3 tequila_native.dll (with PGO-4 profile)
$env:RUSTFLAGS = "-C target-cpu=znver3 -C profile-use=<path-to-pgo4.profdata>"
cargo build --release --locked --manifest-path native\Cargo.toml -p tequila-game --lib --target x86_64-pc-windows-msvc
```

### Safe Test Execution (`scripts\test_tequila.ps1`)

- **Never run raw unbounded `cargo test` on D3D12 hardware tests:** Always use `scripts\test_tequila.ps1` (`CpuThreads=4`, `TimeoutSeconds=180`, process-tree kill watchdog) so a hung GPU test cannot stall indefinitely.
- **Isolated `recorder::hooks` GPU test:** `render::recorder::tests::hooks::the_engines_calls_reach_the_recorder_and_its_own_functions_as_they_should` reserves `<4 GiB` VA into process-global `HOOKS`, which starves subsequent `Desk::new` tests if run in the same process; `test_tequila.ps1` isolates it automatically.
- **Upstream `v1.0.0` env-sensitive tests:** 5 stock `v1.0.0` tests fail on unmodified `e5ae11a5` under debug overflow-checks or newer Windows SDK `dxc.exe` and are skipped by default in `test_tequila.ps1` (`-IncludeStockEnvSensitive` to unskip).

---

## 6. Do-Not-Repeat List

- Never edit game shaders, `.dxil`, or `render.pack`.
- Never prune global `%LOCALAPPDATA%\NVIDIA\DXCache` by default (`LARP_DXCACHE_GUARD` must remain opt-in `=1` only).
- Never use uninitialized `Vec::set_len` before writing buffers.
- Never train PGO on `holdout-gate` (`atlantic-coast`, `emerald-spring`, `port-gellhorn-road`) or `visual-audit` routes.
- Never omit `-C target-feature=+aes` on `x86-64-v3` `pgo-use` builds when reusing `znver3` `pgo-gen` profiles.
- Never ship DLL-only ZIPs without matching non-overwriting `tequila.exe` (`PARTS = &[]`, `native-pack` off) and `native\tequila-native.exe`, and never bundle proprietary NVIDIA/AMD/Intel runtime DLLs or patched `native\tequila.exe`.
- Never re-introduce pruned regressive Wave 4A levers (`TEQUILA_LARGE_PAGES_AUTO`, `TEQUILA_CACHED_COPY_UNROLL`, `TEQUILA_FAST_MAP_SWEEP`, `TEQUILA_PIPELINES_TIERS`, `TEQUILA_ARCHIVE_RANDOM_ACCESS`, `LARP_PLACES_FAST_REMOVE`, `TEQUILA_PACE_SHORT_HOLD`) or superseded `v0.8.2` levers colliding with `v1.0.0` `_V2` systems.
- Never link `tequila-game` with `rust-lld`, and avoid hot struct layout churn, EcoQoS, `DIFF_UAV`, `LARP_JOB_IDLE_CUTOFF`, `LARP_JOB_LOOK_BACKOFF`, `LARP_PC_CUTS_JOIN`, `LARP_MAPPER_NOWAIT`, `LARP_SM_6_10`, and Nerr Pass 33A scoped barriers (`+2.88 ms`).
