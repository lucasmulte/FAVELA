# Tequila-FPS (v1.0.0 Wave 4)

**Tequila-FPS** is an independent community performance fork of official [**Tequila Native v1.0.0**](https://git.gtahub.st/github/recompdev--tequila) (`recompdev/tequila`, tag `v1.0.0`, commit `e5ae11a5`). It focuses strictly on host-side CPU, memory, I/O, and D3D12 command-submission efficiency — reducing frame-time spikes and raising average, 1% low, and 0.1% low FPS without modifying a single game shader or `render.pack`.

> **License & Distribution Notice:** Free and open-source under **GPL-3.0-or-later** ([LICENSE](LICENSE)). No retail game files, copyrighted assets, patched game executables, `render.pack`, or proprietary NVIDIA/AMD/Intel runtime DLLs are distributed in this repository or its release packages.

---

## Quick Install (3 Steps)

1. **Launch official Tequila v1.0.0 once first** with **Experimental: Native PC renderer** enabled in Tequila Launcher. This generates your local `native\render.pack` and binds Tequila Launcher to your install folder.
2. **Download the matching Wave 4 ZIP** from [**Releases**](https://git.gtahub.st/Skalle-Per/Tequila-FPS/releases):
   - **`Tequila-FPS-v1.0.0-Wave4-Universal-x64.zip`** — Intel & AMD x64 CPUs with AVX2 + AES-NI (`x86-64-v3 +aes`). **Recommended default for most PCs.**
   - **`Tequila-FPS-v1.0.0-Wave4-Ryzen-Zen3.zip`** — Tuned for AMD Ryzen 5000+ / Zen 3+ (`znver3`).
3. **Extract into your `Tequila v1.0.0` folder**, overwriting these 3 files:
   - `tequila.exe`
   - `native\tequila_native.dll`
   - `native\tequila-native.exe`

   Launch the game normally via `tequila-launcher.exe`, or use the included helper launchers (close any open launcher window first):
   - **`Launch-Tequila-FPS.bat`** — Default start (Tier-0 + PGO ON, Tier-2 OFF, clears leftover `TEQUILA_FPS_*` env vars).
   - **`Launch-Tequila-FPS-OFF.bat`** — Sets `TEQUILA_FPS_ALL=0` to disable every gated Tequila-FPS optimization on the exact same binary for instant stock-behavior comparison and debugging.
   - **`Launch-Tequila-FPS-Tier2.bat`** — Sets `TEQUILA_FPS_TIER2=1` to test opt-in Tier-2 trade-off levers alongside Tier-0.

> [!CAUTION]
> - **Back up before extracting:** Copy your 3 stock `v1.0.0` files (`tequila.exe`, `native\tequila_native.dll`, `native\tequila-native.exe`) or duplicate your `Tequila v1.0.0` folder after first launch.
> - **Do NOT click Update in `tequila-launcher.exe`**, or upstream's updater will overwrite these 3 files back to stock `v1.0.0`.
> - **Do NOT delete or manually edit `native\render.pack.from`**, or official `v1.0.0` will rebuild `render.pack`. Because Tequila-FPS never alters `render.pack` or `render.pack.from`, restoring your 3 stock files (or setting `TEQUILA_FPS_ALL=0`) switches back to stock `v1.0.0` with zero shader recompilation.

---

## Performance Overview

![Tequila-FPS v1.0.0 Wave 4 Performance Overview](docs/assets/tequila-fps-v100-w4-hero.png)

*Measured on RTX 4090 24 GB (driver `621.47`, ReBAR ON), 4K HDR10 RenoDX.4 + DLSS Ray Reconstruction, 8C/16T AMD Zen 3 (`znver3`), Windows 11, using a fixed benchmark save state.*

| Suite | Stock `v1.0.0` | Wave 4 PGO-4 | Delta vs Stock |
|---|---:|---:|---|
| **Universal x64 (`fast-screen`, 4K DLSS-Q)** | 42.24 avg (ABBA) | **44.72 avg** · 27.55 1% · **24.58 0.1%** | **+2.48 FPS (+5.87%)**, **-60.3%** >=33 ms hitches, **0** >=50 ms |
| **Ryzen Zen 3 (`fast-screen`, ABBA 4K DLSS-Q)** | 42.24 avg | **44.70 avg** (44.95 peak) · 27.34 1% | **+2.46 FPS (+5.82%)**, **-67.6%** >=33 ms hitches, `fast-drive-night` **+8.66%** |
| **`ultra-gate` (338 s 4-zone, Zen 3)** | 46.36 avg | **47.17 avg** · 28.51 1% · **0** >=50 ms | **+0.81 FPS (+1.75%)**, **-46.5%** >=33 ms hitches, `fast-drive` **+3.80%** |
| **Unseen `holdout-gate` (0% PGO overlap)** | 51.05 avg | **52.23 avg** · **39.31 1%** · **32.18 0.1%** | **+1.18 FPS (+2.31%)**, **+21.5%** 0.1% lows, `port-gellhorn-road` **+7.24%** |
| **`4K DLAA` (`fast-screen`, GPU-bound)** | 32.89 avg | **32.95 avg** · 24.31 1% · **22.22 0.1%** | **+22.4%** 0.1% lows (+4.06 FPS), **0** >=50 ms (was 4) |
| **`2x Frame Generation` (`fast-screen`)** | 40.95 base (81.90 disp) | **42.16 base (84.32 disp)** · 27.81 1% · 24.00 0.1% | **+2.42 displayed FPS (+2.95%)**, **+8.4%** 0.1% low, **-64.0%** >=33 ms, 0 >=50 ms, 0 rearms |

---

## What's Changed

- **Strict Tier-0 host optimizations only:** Every default-ON optimization in Wave 4 targets pure CPU, memory, file I/O, descriptor/layout lookup, audio SIMD, and background shader-cache WAL maintenance — leaving the GPU command stream, shader binaries, and visual math intact.
- **Zero shader, DXIL, or `render.pack` changes:** `git diff v1.0.0..HEAD` has `0` shader/DXIL/`render.pack` diff lines. Your existing official `v1.0.0` `native\render.pack` works out of the box with no shader rebuild.
- **Zero Tier-2 risk levers enabled by default:** Unlike Tier-0 optimizations (which keep the GPU command stream, swapchain, and frame pacer identical to stock `v1.0.0`), Tier-2 tweaks change command-list splitting or swapchain/pacer behavior and can have hardware- or config-specific trade-offs — so both stay **OFF** by default (see [Opt-In Tier-2 Levers](#opt-in-tier-2-levers-off-by-default) below).
- **Lean rebase onto upstream `v1.0.0`:** 15 superseded `v0.8.2` levers that overlapped upstream `v1.0.0`'s `_V2` subsystems and 7 regressive Wave 4A candidates were pruned after A/B profiling so only proven winners remain.
- **6-Regime Weighted Profile-Guided Optimization (PGO-4):** Compiled with LLVM 23.1.6 using weighted execution profiles across six distinct workloads (city traffic, dense CPU stress, 4K DLAA, 2x FG, Ultra Path Tracing, and constrained-memory/async-off play), with zero overlap against our holdout benchmark zones.

> **What is PGO (Profile-Guided Optimization)?** PGO is a compiler technique where the program is first run under realistic gameplay workloads to record which code paths and branches execute most often. The compiler then rebuilds the final binary using those measurements to place hot functions closer together in CPU instruction cache and make smarter inlining and branch decisions — improving speed without changing what the program does.

---

## Visuals & Testing Note

All changes in Tequila-FPS are host-only CPU, memory, I/O, and D3D12 runtime optimizations with **zero shader, DXIL, or `render.pack` edits**. Automated 10-zone Full Path Tracing 16-frame ABA temporal-flicker checks (`10/10 PASS`, `SSIM 0.923–0.995`, `luma_drift < 0.004`, `0` real black tiles) and 4-Corner Config Smoke tests (async-off 8-worker, sharp/low RT, 2x FG + RR) were run against stock `v1.0.0` with no detected regressions on our test rig. Because untested GPU, driver, or settings combinations may still behave differently, you can set `TEQUILA_FPS_ALL=0` at any time to immediately compare against stock `v1.0.0` behavior.

---

## Detailed Benchmarks

![Tequila-FPS v1.0.0 Wave 4 Detailed Dashboard](docs/assets/tequila-fps-v100-w4-details.png)

---

## Opt-In Tier-2 Levers (OFF by Default)

Tier-2 levers change GPU command-list splitting, swapchain sizing, or frame-pacer timing rather than pure CPU overhead, so they are **OFF by default**. Enable both at once via `Launch-Tequila-FPS-Tier2.bat` (`TEQUILA_FPS_TIER2=1`), or enable one individually in Launcher → Debug → Environment Variables:

| Variable | What It Does | Trade-Off / Why It Is OFF by Default |
|---|---|---|
| `TEQUILA_SYNC_LIGHTING_SPLIT=1` | Splits the heavy lighting recording job across 4 CPU threads when **Async Compute is OFF** and `>= 6` recording workers are active (and bumps 6C/12T sync default from 5 to 6 workers). *No effect when Async Compute is ON.* | Bypasses upstream command-page lending on sync pools and adds +3 graphics command lists/frame into the fixed 216-entry pool. Under heavy sync-pool + 8 workers + 2x FG (V-Sync OFF), it can exhaust the pool (causing Streamline `waitCPUFence` stalls) or risk dynamic shadow flicker (`sharpShadows`). |
| `TEQUILA_POLKA_PRESENT_FIX=1` | Adjusts borderless 4K downscale canvas sizing (`Canvas::for_window`) and fixes console 30/40 FPS cap tick rounding (`50 ms → 33.3 ms` at 30 FPS, `33.3 ms → 25 ms` at 40 FPS). | Modifies borderless swapchain dimensions and frame-pacer intervals, which can interact differently with custom display scaling, VRR/FG, or specific frame caps. Only try if you hit borderless 4K scaling quirks or broken 30/40 FPS caps. |

---

## Troubleshooting

- **Compare against stock `v1.0.0` instantly:** Run `Launch-Tequila-FPS-OFF.bat` (or set `TEQUILA_FPS_ALL=0` in Tequila Launcher's environment variables / Windows env) to disable every gated Tequila-FPS optimization unconditionally without reinstalling.
- **Test opt-in Tier-2 levers:** `TEQUILA_FPS_TIER2=0` is the default state; run `Launch-Tequila-FPS-Tier2.bat` (or set `TEQUILA_FPS_TIER2=1`, or set `TEQUILA_SYNC_LIGHTING_SPLIT=1` / `TEQUILA_POLKA_PRESENT_FIX=1` individually) only if you want to test the two trade-off levers above.
- **Clean default launch:** Run `Launch-Tequila-FPS.bat` (or `tequila-launcher.exe` directly) to launch with default Tier-0 + PGO optimizations and all Tier-2 levers off.
- **Disable background `D3DSCache` WAL checkpointing:** Set `LARP_JOURNAL_WAL=0` if you want to turn off passive `BELOW_NORMAL` SQLite WAL checkpointing on your per-game `D3DSCache` database.

---

## Documentation & Links

- **[CHANGELOG-FPS.md](CHANGELOG-FPS.md)** — Full Wave 4 commit history, pruned levers, verified results, and binary SHA-256 checksums.
- **[docs/TECHNICAL.md](docs/TECHNICAL.md)** — Full Tier 0 / Tier 1 / Tier 2 toggle matrix, 6-Regime PGO-4 methodology, launcher compatibility notes, and building from source.
- **[CREDITS.md](CREDITS.md)** — Complete GPL-3.0-or-later attribution for upstream Tequila and all open-source donor projects.
- **[ATTRIBUTION.md](ATTRIBUTION.md)** — Upstream Tequila third-party and community attribution.
- **[LICENSE](LICENSE)** — GNU General Public License v3.0 or later.
- **Upstream Repository:** [recompdev/tequila](https://git.gtahub.st/github/recompdev--tequila)
