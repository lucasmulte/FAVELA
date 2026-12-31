# Tequila-FPS Changelog (`CHANGELOG-FPS.md`)

All performance changes in **Tequila-FPS v1.0.0 Wave 4** are strictly host-only Rust/D3D12 runtime optimizations built on upstream [**Tequila Native v1.0.0**](https://git.gtahub.st/github/recompdev--tequila) (`e5ae11a5`, GPL-3.0-or-later) with **`0` shader, `.dxil`, or `render.pack` diff lines**.

---

## v1.0.0 Wave 4 + 6-Regime Weighted LLVM 23.1.6 PGO-4 (`9e63b205`)

### Commit Stack (`custom/tequila-fps-v100` on `v1.0.0` @ `e5ae11a5`)

1. **`9cae38a2`** — `bench: port opt-in LARP_BENCH_ROUTE and frame-times CSV hooks to v1.0.0`
   - Ported zero-overhead opt-in route benchmarking (`LARP_BENCH_ROUTE`, `LARP_BENCH_END`, `LARP_BENCH_SHOTS`, `LARP_FRAME_TIMES_CSV`).
2. **`a503999e`** — `perf(v1.0.0): rebase non-superseded Wave 1-3 FPS stack onto Tequila Native v1.0.0`
   - Clean rebase of non-superseded Wave 1–3 runtime improvements onto `v1.0.0` while preserving upstream `v1.0.0` `_V2` subsystems (`ORDER_V2`, `RECORDER_V2`, `VIEWS_V2`, `BUFFERS_V2`, `BARRIER_V2`, `RT_V2`, `DMA_FILES_V2`, `HAND_OVER`, `LARP_MEMORY_GOVERNOR`, `Flow::rides_cut`).
   - Vendored `fast-bcpack 0.2.1` under `native/third-party/fast-bcpack-0.2.1` with safe high-water TLS scratch (`TEQUILA_BCPACK_FAST_SCRATCH`).
3. **`45886fd9`** — `perf: prune 15 superseded v0.8.2 levers colliding with v1.0.0 _V2`
   - Removed 15 legacy `v0.8.2` levers that overlapped or conflicted with upstream `v1.0.0`'s `_V2` subsystems across 15 renderer/engine modules (`order.rs`, `buffers.rs`, `cached.rs`, `commands.rs`, `layouts.rs`, `objects.rs`, `overlap.rs`, `rays.rs`, `recorder.rs`, `reflex.rs`, `space.rs`, `submit.rs`, `targets.rs`, `tickhold.rs`, `views.rs`), including `LARP_PC_READABLE_CACHE`, `LARP_BUFFERS_RANGE_INVALIDATE`, `LARP_CACHED_FAST_COPY`, `LARP_PC_RENDER_OVERLAP`, `LARP_REFLEX_WITHIN`, `LARP_RT_PREFER_STATIC_TRACE`, `LARP_SPACE_FAST_WRITE`, `LARP_SUBMIT_ELIDE`, `LARP_SUBMIT_DIAG`, `TEQUILA_ADAPTIVE_OVERLAP`, `TEQUILA_OVERLAP_CACHE`, `TEQUILA_FAST_LOOKS_UP`, `TEQUILA_INLINE_TARGET_BOUNDS`, `TEQUILA_KNOWN_PROGRAM_FILTER`, `TEQUILA_POOL_TOUCH`, `TEQUILA_SHORT_JOB_PRIO`, and `TEQUILA_V082_MICRO_OPT`.
4. **`5c8cb2dc`** — `Wave 4A-Pre: master bisect switches (TEQUILA_FPS_ALL/TIER2) and strict Tier-0 default-ON compliance`
   - Added centralized precedence evaluator in `larp-core/src/fps.rs` (`TEQUILA_FPS_ALL`, `TEQUILA_FPS_TIER2`, `Tier::{Tier0, Tier1, Tier2}`) with startup toggle summary in `start.rs`.
   - Enforced strict Tier-0 default-ON compliance: moved trade-off/environment-sensitive levers (`TEQUILA_SYNC_LIGHTING_SPLIT`, `TEQUILA_POLKA_PRESENT_FIX`) to Tier 2 default OFF and kept `LARP_DXCACHE_GUARD` strictly opt-in OFF.
5. **`93b01ac5`** — `Wave 4A: strict Tier-0 v1.0.0-native CPU, target-bind, views, copy, mmap, and I/O optimizations`
   - Implemented 6 disjoint Tier-0 performance lanes tailored directly for `v1.0.0`:
     - Target bind, barrier texture cache, and recorder run cache (`TEQUILA_FAST_TARGET_BIND`, `TEQUILA_BARRIER_TEX_CACHE`, `TEQUILA_RUN_CACHE`).
     - Descriptor vacant-slot finder and worth/reuse fast path (`TEQUILA_VIEWS_FAST_VACANT`, `TEQUILA_VIEWS_WORTH_FAST`, preserving `says_all` Release/Acquire ordering).
     - Contiguous VA / row-stride fast path (`TEQUILA_SURE_ROW`, Wine-safe with RAII `VirtualFree`), copy unroll, and map sweep candidates.
     - Zero-copy compiled pipeline slices (`TEQUILA_COMPILED_ZERO_COPY`) and pipeline tier candidates.
     - Direct unbuffered store reads, fast memory-mapped streamed archives, heap linear scan (`TEQUILA_STORE_DIRECT_READ`, `TEQUILA_STREAMED_FAST_MAP`, `TEQUILA_HEAP_LINEAR_SCAN`), and archive hint candidates.
     - Auto large-pages candidate.
6. **`9e63b205`** — `Wave 4: prune 7 regressive levers to proven Tier-0 winners and add opt-in LARP_BENCH_BURST`
   - Pruned 7 levers that measured neutral or regressive on `v1.0.0`:
     1. `TEQUILA_LARGE_PAGES_AUTO` / `LARP_LARGE_PAGES_MIB` (`larp-core/src/large_pages.rs`)
     2. `TEQUILA_CACHED_COPY_UNROLL` (`render/cached.rs`)
     3. `TEQUILA_FAST_MAP_SWEEP` (`render/space.rs`, `render/buffers.rs`, `render/pictures.rs`)
     4. `TEQUILA_PIPELINES_TIERS` (`render/pipelines.rs`, `render/preload.rs`, `render/programs.rs`)
     5. `TEQUILA_ARCHIVE_RANDOM_ACCESS` (`system/files.rs`)
     6. `LARP_PLACES_FAST_REMOVE` (`render/places.rs`)
     7. `TEQUILA_PACE_SHORT_HOLD` (`render/pace.rs`)
   - Added opt-in `LARP_BENCH_BURST=<1..=32>` consecutive native swapchain PNG capture hook for automated temporal-flicker ABA testing.

---

## Verified 7-Arm + Visual + Smoke Results

*Rig: RTX 4090 24 GB (driver `621.47`, ReBAR ON), 4K HDR10 RenoDX.4 + DLSS Ray Reconstruction, 8C/16T AMD Zen 3 (`znver3`), Windows 11, fixed benchmark save state.*

| Suite / Arm | Stock `v1.0.0` | Wave 4 PGO-4 (`9e63b205`) | Delta vs Stock |
|---|---|---|---|
| **ABBA `fast-screen` (`Ryzen Zen 3`, 4K DLSS-Q)** | `42.24` mean (`R1=42.75`, `R2=41.72`, `25.70` 1% / `22.15` 0.1% / `375.5` `>=33ms` / `82.5%` GPU; `downtown 49.56`, `fast-drive-night 35.10`) | **`44.70` mean** (peak **`44.95`**, `27.34` mean / `27.73` peak 1% / `22.86` mean / `23.77` peak 0.1% / **`121.5`** `>=33ms` / `0` `>=50ms` on C2 / `86.7%` GPU; `downtown 52.85`, `fast-drive-night 38.14`) | **`+2.46 FPS` (`+5.82%`)**, **`-67.6%`** `>=33ms`, `fast-drive-night` **`+8.66%`** |
| **Portable `Universal x64` (`x86-64-v3 +aes`, `fast-screen`)** | `42.24` ABBA mean (`42.92` solo) | **`44.72` avg** (`27.55` 1% / **`24.58`** 0.1% / **`149`** `>=33ms` / **`0`** `>=50ms` / `86.7%` GPU; `abismo 53.59`, `downtown 53.58`, `fast-drive-night 37.83`) | **`+2.48 FPS` (`+5.87%`)** vs ABBA (`+1.80` / `+4.20%` vs solo), **`-60.3%`** `>=33ms` vs ABBA |
| **`ultra-gate` (338 s 4-zone, `Ryzen Zen 3`)** | `46.36` (`27.94` 1% / `25.05` 0.1% / `269` `>=33ms` / `87.3%` GPU; `fast-drive 40.21`) | **`47.17`** (`28.51` 1% / `24.92` 0.1% / **`144`** `>=33ms` / **`0`** `>=50ms` / `89.4%` GPU; `fast-drive 41.74`) | **`+0.81 FPS` (`+1.75%`)**, **`-46.5%`** `>=33ms`, `fast-drive` **`+3.80%`** |
| **Unseen `holdout-gate` (0% PGO overlap: `atlantic-coast`, `emerald-spring`, `port-gellhorn-road`)** | `51.05` (`37.27` 1% / `26.48` 0.1% / `39` `>=25ms` / `1` `>=50ms` / `96.2%` GPU; `port-gellhorn-road 49.83`) | **`52.23`** (`39.31` 1% / **`32.18`** 0.1% / **`26`** `>=25ms` / **`0`** `>=50ms` / `98.1%` GPU; `port-gellhorn-road 53.44`) | **`+1.18 FPS` (`+2.31%`)**, 1% **`+2.04`**, 0.1% **`+5.70` (`+21.5%`)**, **`-33.3%`** `>=25ms`, `port-gellhorn-road` **`+7.24%`** |
| **`4K DLAA` (`fast-screen`, GPU-bound)** | `32.89` (`23.68` 1% / `18.16` 0.1% / `4` `>=50ms` / `98.2%` GPU) | **`32.95`** (`24.31` 1% / **`22.22`** 0.1% / **`0`** `>=50ms` / `98.8%` GPU) | 0.1% **`+4.06` (`+22.4%`)**, **`0`** `>=50ms` |
| **`2x FG` (`4090-4k-dlssq-fg2x`, `fast-screen`)** | `40.95` base (`81.90` disp, `26.07` 1% / `22.14` 0.1% / `267` `>=33ms`) | **`42.16` base (`84.32` disp)** (`27.81` 1% / **`24.00`** 0.1% / **`96`** `>=33ms` / **`0`** `>=50ms` / `89.8%` GPU; `1.99–2.00` pics/f, `0` rearms, `0` `1x` warns) | **`+1.21` base (`+2.42` disp / `+2.95%`)**, **`+8.4%`** 0.1% low, **`-64.0%`** `>=33ms`, `0` rearms |
| **Visual & 4-Corner Smoke QA** | `visual-audit` DLSS-Q `49.43`; `c3-fg2x-rr` Stock `41.83` base | `visual-audit` DLSS-Q `49.44`; Full PT + Ultra 16-frame ABA Burst (`160` frames): **`10/10 PASS`** (`SSIM 0.923–0.995`, `luma_drift < 0.004`, `aba_ratio 0.88–1.24`, `0` real black tiles); 4-Corner Smoke `c1-async-off-8w` `44.89`, `c2-sharp-rtlow` `45.84`, `c3-fg2x-rr` `43.45` base / `86.90` disp (`+3.87%`) | **`0` errors, `0` `guard_lock`, `0` `waitCPUFence`, `0` `Out of order`, `0` rearms, `0` detected temporal flicker** |

*Note: All changes are host-only CPU/memory/I/O/D3D12 optimizations with zero shader or `render.pack` edits. No regressions were detected on our test rig, though untested hardware/driver/settings combinations may still differ; set `TEQUILA_FPS_ALL=0` at any time to compare directly against stock `v1.0.0`.*

---

## Verified Wave 4 PGO-4 Binary Metadata & SHA-256 Checksums

Crate hash **`Cs7ybcOkgARzO`** verified on both `znver3` and `x86-64-v3 +aes` (LLVM 23.1.6, 6-Regime Weighted `pgo4.profdata`: `8,169,584` B, `1.96T` weighted total count across `23,333` functions).

| Binary | Target / Role | Size (Bytes) | SHA-256 |
|---|---|---:|---|
| `tequila.exe` | Host bootstrapper (`x86-64-v3`, `PARTS = &[]`, `native-pack` off) | `51,007,488` | `27439E1D0449BAFA0956787305EB7D20781FAF6DDB7BAA9F3E193E41E35FBF94` |
| `native\tequila-native.exe` | Native PE patcher (`x86-64-v3`, exact `v1.0.0` match) | `271,360` | `839806F48EF562027A7C4E45C9E412D8611CFE575C0FE68B1CDD6300961E7628` |
| `native\tequila_native.dll` *(Universal x64)* | Portable `x86-64-v3 +aes` (PGO-4) | `31,039,488` | `170321826091744B45E201F4ABBD26EDFB4052E92334260CAF9BB97CAB829AB7` |
| `native\tequila_native.dll` *(Ryzen Zen 3)* | AMD Zen 3 `znver3` (PGO-4) | `31,047,168` | `283463A8AAF530ECDF9460C60F14A3344F0D449CA0A7AB5294D67BF943DF2FC9` |

---

## Complete Active Toggle Reference (`9e63b205`)

- **Master switches:** `TEQUILA_FPS_ALL=0` (unconditional kill switch for all gated levers), `TEQUILA_FPS_TIER2=0|1` (Tier 2 master switch, default OFF).
- **Tier 0 Default-ON:** `TEQUILA_READ_NO_ZERO`, `TEQUILA_STORE_DIRECT_READ`, `TEQUILA_STREAMED_FAST_MAP`, `LARP_PIPELINES_FAST_MADE`, `TEQUILA_COMPILED_ZERO_COPY`, `TEQUILA_FAST_TARGET_BIND`, `TEQUILA_BARRIER_TEX_CACHE`, `TEQUILA_RUN_CACHE`, `TEQUILA_VIEWS_FAST_VACANT`, `TEQUILA_VIEWS_WORTH_FAST`, `TEQUILA_HEAP_LINEAR_SCAN`, `TEQUILA_SURE_ROW`, `LARP_JOURNAL_WAL`, `TEQUILA_BCPACK_FAST_SCRATCH`, `TEQUILA_XMA_FAST_LOOP`, `TEQUILA_XMA_POOL`, `LARP_REVERB_SIMD`, and 20 FPS `buffer_deadline` (gated only by `TEQUILA_FPS_ALL=0`).
- **Tier 0 Opt-In (Default OFF):** `LARP_DXCACHE_GUARD`.
- **Tier 1 Default-ON:** `TEQUILA_FILES_LOOK_OVER_BACKOFF`.
- **Tier 2 Opt-In (Default OFF):** `TEQUILA_SYNC_LIGHTING_SPLIT`, `TEQUILA_POLKA_PRESENT_FIX`.
- **Benchmark Harness Hooks (Opt-In, never gated by `TEQUILA_FPS_ALL`):** `LARP_BENCH_ROUTE`, `LARP_BENCH_END`, `LARP_BENCH_SHOTS`, `LARP_BENCH_BURST` (`1..=32`), `LARP_FRAME_TIMES_CSV`.

See [docs/TECHNICAL.md](docs/TECHNICAL.md) for full descriptions and precedence rules.
