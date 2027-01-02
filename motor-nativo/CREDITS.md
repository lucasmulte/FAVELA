# Credits & GPL-3.0-or-Later Attribution (`CREDITS.md`)

**The native part of the FAVELA engine** is built on **Tequila** 1.1.0 by **recompdev** and **Xmarc** and on **Tequila-FPS** Waves 1 to 6 by **Skalle-Per** (`git.gtahub.st/Skalle-Per/Tequila-FPS`, `94215122`, GPL-3.0-or-later), which this document was written for. What the FAVELA took from others besides is said at the end.

**Tequila-FPS** is free and open-source software licensed under the **GNU General Public License v3.0 or later (GPL-3.0-or-later)** ([LICENSE](LICENSE)). This document credits upstream Tequila and all open-source donor projects whose code, algorithms, or designs informed Wave 1 through Wave 6 (`cc9fd6e9`). For upstream Tequila's own complete third-party and community attribution, see [ATTRIBUTION.md](ATTRIBUTION.md).

Where Tequila 1.1.0 came to have the same fix by itself, the FAVELA has that one: the room for the engine's jobs (`LARP_JOB_ROOM` in place of `TEQUILA_JOB_ROOM_4X`) and the textures Ray Reconstruction remembers that the engine let go (`Tex::still` in `render/textures.rs`). `TEQUILA_TARGETS_LIST_CACHE`, `TEQUILA_PT_SLOTS_DIRTY` and `TEQUILA_MODS_SCOPED_JOB_HOOKS` were fitted to Tequila 1.1.0's texture shards, to its table for path tracing and to the FAVELA's own hooks.

Wave 4 of this document also credited **Water** (`Champagne/Water`, `11b47cd`) for the fast render-target binding and the linear scan of small heap lists, and **Champagne** (`213b88f`, `531acde`) for the 20 FPS wait of `buffer_deadline` and the lighting split, GPL-3.0-or-later. Waves 5 and 6 no longer name them; the code is still here, so the FAVELA keeps their credit.

---

## Upstream Base

- **`recompdev/tequila`** — Upstream **Tequila Native v1.0.0** ([`https://git.gtahub.st/github/recompdev--tequila`](https://git.gtahub.st/github/recompdev--tequila), tag `v1.0.0`, commit `e5ae11a5`, GPL-3.0-or-later). All changes in Tequila-FPS are host-only CPU, memory, I/O, and D3D12 optimizations built directly on top of upstream `v1.0.0` with zero shader, `.dxil`, or `render.pack` modifications.

---

## Open-Source Donor Projects

| Donor Project | Repository / Reference | Audited Commits / Tags | Contributions Referenced in Tequila-FPS (Waves 1–6) |
|---|---|---|---|
| **Nerr / `larp-nerr`** | `https://git.gtahub.st/Nerr/larp-nerr` | `153911b`, `2ae5a4b`, `53e5a53`, `2e2e445`, `33d931a`, `larp-nerr-7.2` (`4738045d`), Pass 34A, Pass 38A, `857296de` | Barrier texture layout cache (`TEQUILA_BARRIER_TEX_CACHE`), recorder `RunCache` (`TEQUILA_RUN_CACHE`), descriptor `WorthComing` fast reuse check (`TEQUILA_VIEWS_WORTH_FAST`), Wave 6 Pass 34A 5-queue pre-flush wait elision (`TEQUILA_SUBMIT_WAIT_ELIDE`), Wave 6 Pass 38A `order.rs` `ready_at` cap & `Took::taken` (`TEQUILA_ORDER_READY_FIX`), and Wave 6 `857296de` dual-CCD Ryzen X3D soft CPU-set placement (`LARP_X3D_CCD`). |
| **Darner (`TrustNo1/Darner`)** | `https://git.gtahub.st/TrustNo1/Darner` | `v2026.12.28.01` (`738fa445`), `ef80b712`, `e2862ff6`, `284e2daf` | Upstream-aligned Native build/packaging architecture (`apps/larp/build.rs`), Wave 6 `284e2daf` 4x `job_room.rs` pools (`TEQUILA_JOB_ROOM_4X`), and `rr.rs`/RT shared scratch buffer patterns (`TEQUILA_RT_SHARED_SCRATCH`). |
| **polka (`polka-port/polka`)** | `https://git.gtahub.st/polka-port/polka` | `f4d6258c` (`f4d6258`), `18f2cd5` (`v1.2.0-native`), `2731d32b`, `d4371812` | Contiguous VA / row-stride fast path (`Taken::around` / `TEQUILA_SURE_ROW`, adapted with Wine guard and RAII `VirtualFree`), and opt-in Tier 2 4K borderless `Canvas::for_window` downscale + `pace::gameplay_length` cap rounding fix (`TEQUILA_POLKA_PRESENT_FIX`). |
| **LarpSandwich Native FPS (`LarpSandwich_Native-FPS`)** | `LarpSandwich_Native-FPS` | `1384bf0`, `44d06ce`, `c2079cc`, `df0d0da`, `1aaf7a9`, `c494090`, `4291a93`, `5fac9b1`, `8f51de5`, `4902d03`, `8adb642` | AVX2+FMA SoA `Convolver` audio reverb (`LARP_REVERB_SIMD`), passive per-game `D3DSCache` SQLite WAL checkpointer (`1384bf0` / `LARP_JOURNAL_WAL`, hardened with clean shutdown in Wave 5), and Wave 1–5 CPU/memory engineering patterns. |
| **Beer-FPS-Fixes** | `https://git.gtahub.st/Skalle-Per/Beer-FPS-Fixes` | `31e0c61`, `0661e81`, `c476ca0`, `63dad9a` | Soundness gate methodology, sound `MaybeUninit` read-buffer pattern (`TEQUILA_READ_NO_ZERO`), and `0661e81` `D3DSCache` WAL hardening (`BELOW_NORMAL` thread priority and exact mapped DB path resolution). |
| **`fast-bcpack` (`0.2.1`)** | Vendored crate (`native/third-party/fast-bcpack-0.2.1`, **MIT OR Apache-2.0**) | `0.2.1` | Vendored BC7 texture transcoder (stripped of non-crate bloat in Wave 5) patched with safe reusable thread-local scratch buffer (`TEQUILA_BCPACK_FAST_SCRATCH`) without uninitialized `Vec::set_len`. |
| **Golden Hour / `larp-frontier`** | CuddlyBlanket and contributors (GPL-3.0-or-later) | — | Opt-in deterministic flight benchmark route runner (`native/crates/tequila-pc/src/scene/route/bench.rs`), extended with `LARP_BENCH_END`, `LARP_BENCH_SHOTS`, `LARP_BENCH_BURST`, `LARP_BENCH_HDR_BEND`, and `LARP_FRAME_TIMES_CSV`. |

---

## Wave 6 Active Lever Attribution Summary (`cc9fd6e9`)

| Lever / Feature | Tier & Default | Donor / Origin | License |
|---|---|---|---|
| `TEQUILA_READ_NO_ZERO` (`system/reads.rs`) | Tier 0, ON | `Beer-FPS-Fixes` pattern + Tequila-FPS | GPL-3.0-or-later |
| `TEQUILA_STORE_DIRECT_READ`, `TEQUILA_STREAMED_FAST_MAP` (`system/store.rs`, `streamed.rs`) | Tier 0, ON | Tequila-FPS (Wave 4A) | GPL-3.0-or-later |
| `TEQUILA_COMPILED_ZERO_COPY` (`render/compiled.rs`) | Tier 0, ON | Tequila-FPS (Wave 4A) | GPL-3.0-or-later |
| `TEQUILA_FAST_TARGET_BIND` (`render/targets.rs`), `TEQUILA_HEAP_LINEAR_SCAN` (`render/files_card.rs`) | Tier 0, ON | Tequila-FPS (fast render-target bounds tracking and small-list linear heap scan) | GPL-3.0-or-later |
| `TEQUILA_BARRIER_TEX_CACHE` (`render/layouts.rs`), `TEQUILA_RUN_CACHE` (`render/recorder.rs`), `TEQUILA_VIEWS_WORTH_FAST` (`render/views.rs`) | Tier 0, ON | `Nerr/larp-nerr` (`153911b`, `2ae5a4b`, `53e5a53`, `2e2e445`) | GPL-3.0-or-later |
| `TEQUILA_SUBMIT_WAIT_ELIDE` (`render/submit.rs`, `render/objects.rs`), `TEQUILA_ORDER_READY_FIX` (`engine/order.rs`), `LARP_X3D_CCD` (`system/threads.rs`) | Tier 0, ON (`auto`) | `Nerr/larp-nerr` (Pass 34A, Pass 38A, `857296de`) + Tequila-FPS Wave 6 | GPL-3.0-or-later |
| `TEQUILA_JOB_ROOM_4X` (`engine/job_room.rs`), `TEQUILA_RT_SHARED_SCRATCH` (`render/rays.rs`, `structures.rs`, `rr.rs`, `estimate.rs`) | Tier 0, ON | `Darner` (`284e2daf`, `rr.rs`/RT scratch patterns) + Tequila-FPS Wave 6 | GPL-3.0-or-later |
| `TEQUILA_VIEWS_COMING_EXACT` (`render/views.rs`), `TEQUILA_SL_TAG_NULL_CMD` (`render/streamline.rs`), `TEQUILA_PLACES_OWN_GUARD` (`render/places.rs`), `TEQUILA_RECORDER_FAST_CELL` (`render/recorder.rs`), `TEQUILA_FUTEX_FAST_WAKE` (`engine/futex.rs`), `TEQUILA_UPLOAD_CHUNKS_SCALE` (`render/files_card.rs`) | Tier 0, ON | Tequila-FPS (Wave 6) | GPL-3.0-or-later |
| `TEQUILA_VIEWS_FAST_VACANT` (`render/views.rs`), `TEQUILA_PRESSURE_LOCKFREE_STATS` (`render/pressure.rs`), `TEQUILA_VIEWS_WORTH_PAGES` (`render/views.rs`), `TEQUILA_PT_SLOTS_DIRTY` (`render/views.rs`, `render/pt/gpu.rs`), `TEQUILA_TARGETS_LIST_CACHE` (`render/targets.rs`) | Tier 0, ON | Tequila-FPS (Waves 4A–5) | GPL-3.0-or-later |
| `TEQUILA_SURE_ROW` (`render/space.rs`) | Tier 0, ON | `polka-port/polka` (`f4d6258`) + Tequila-FPS Wine/RAII safety | GPL-3.0-or-later |
| `LARP_JOURNAL_WAL` (`render/journal.rs`, `ending.rs`) | Tier 0, ON | `LarpSandwich_Native-FPS` (`1384bf0`) + `Beer-FPS-Fixes` (`0661e81`) + Tequila-FPS Wave 5 clean shutdown | GPL-3.0-or-later |
| `TEQUILA_BCPACK_FAST_SCRATCH` (`third-party/fast-bcpack-0.2.1/src/rans.rs`) | Tier 0, ON | `fast-bcpack 0.2.1` + Tequila-FPS | MIT OR Apache-2.0 |
| `TEQUILA_XMA_FAST_LOOP`, `TEQUILA_XMA_POOL` (`larp-formats/src/xma.rs`) | Tier 0, ON | Tequila-FPS (Waves 4–6) | GPL-3.0-or-later |
| `LARP_REVERB_SIMD` (`tequila-sound/src/reverb/convolver.rs`) | Tier 0, ON | `LarpSandwich_Native-FPS` | GPL-3.0-or-later |
| `TEQUILA_BUFFER_DEADLINE_20FPS` (`engine/buffer_deadline.rs`) | Tier 0, ON | Upstream Tequila `buffer_deadline.rs` + Tequila-FPS (20 FPS timeout floor) | GPL-3.0-or-later |
| `TEQUILA_FILES_LOOK_OVER_BACKOFF` (`render/files.rs`), `TEQUILA_MODS_SCOPED_JOB_HOOKS` (`mods.rs`, `mods/job_code.rs`), `TEQUILA_STREAMED_ADAPTIVE_KEPT` (`system/streamed.rs`) | Tier 1, ON | Tequila-FPS (Waves 4–6) | GPL-3.0-or-later |
| `TEQUILA_SYNC_LIGHTING_SPLIT` (`engine/split.rs`) | Tier 2, **OFF** (opt-in) | Tequila-FPS (opt-in 4-way sync-pool lighting split) | GPL-3.0-or-later |
| `TEQUILA_POLKA_PRESENT_FIX` (`render/canvas.rs`, `render/pace.rs`) | Tier 2, **OFF** (opt-in) | `polka-port/polka` (`18f2cd5`) | GPL-3.0-or-later |

---

## Packaging & No-Proprietary-DLLs Policy

No retail game assets, patched game executables (`tequila.exe`), `render.pack`, `render.pipelines`, `.rpf` archives, or user savegames are included in this repository or any release package.

## The subtitles read aloud (FAVELA)

- `native/crates/tequila-pc/src/voz` is the FAVELA engine's `larp-hle` `voz` (GPL-3.0-or-later).
- The two functions through which the title's subtitles come were published by **VISE** by **letilav0** (`github.com/letilav0/VISE`, MIT, Copyright (c) 2026 letilav0). The places were taken from there; the code is ours.

## The mods of people and vehicles (FAVELA)

`native/crates/tequila-pc/src/funcoes/mods_gente` is the FAVELA engine's `larp-hle` (`mods_engine.rs`, `mods_script.rs`, `mods_lista.rs`, `mods_peds.rs`, `mods_vehicles.rs`, GPL-3.0-or-later). In it:

- The making of a vehicle by the title's factory comes from **ReVIctory** (`spawn_vehicle_by_hash`, GPL-3.0-or-later), and what may be taken away from **XTrainerVI** (`clear_area`, GPL-3.0-or-later).
- The turn after a script's outermost call and the making of a person by the title's own script were found by **ScriptHook VI** by **modpapi** (`github.com/modpapi/scripthook-vi`, GPL-3.0). The names of the models and the script functions' addresses and hashes are its **NativeDB**'s (CC BY 4.0).
- Becoming someone else and coming back follow **VilocityMod** (`player_ped.rs`, GPL-3.0-or-later) and the **villain-wear** mod of **PengVIn** (`model_swap.rs`, GPL-3.0-or-later): a person made for it and the title's own change of player, with the player's own person kept.

## AMD Radeon Anti-Lag 2 (FAVELA)

`native/crates/tequila-pc/src/render/antilag.rs` was ported, through the FAVELA engine, from AMD's Anti-Lag 2 SDK (`github.com/GPUOpen-LibrariesAndSDKs/AntiLag2-SDK`), under its MIT license:

> Copyright (c) 2024 Advanced Micro Devices, Inc. All rights reserved.
>
> Permission is hereby granted, free of charge, to any person obtaining a
> copy of this software and associated documentation files (the
> "Software"), to deal in the Software without restriction, including
> without limitation the rights to use, copy, modify, merge, publish,
> distribute, sublicense, and/or sell copies of the Software, and to
> permit persons to whom the Software is furnished to do so, subject to
> the following conditions:
> The above copyright notice and this permission notice shall be included
> in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
> OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
> MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
> NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
> DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
> OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
> USE OR OTHER DEALINGS IN THE SOFTWARE.

## Pad, keyboard and mouse (FAVELA)

- The light bar, the calls and the police radio on the DualSense's speaker, the wireless fine vibration, the keyboard and mouse settings, the mark in the log and the picture in the trophy notice are the FAVELA engine's own (`larp-hle`, `larp-gpu`, GPL-3.0-or-later).
- How the wanted level is read (`native/crates/tequila-input/src/favela_procurado.rs`) comes from the work of **El1xr**, **Whiplash** and **cold-project**, through the FAVELA engine; its source names each.

## AMD and Intel cards (FAVELA)

- The ray gathers on AMD cards and the exposure fix on Intel Arc come from **kelvaroq** by **fablinoo**, `0.3.1-test.46` (GPL-3.0-or-later).
- The empty triangle of a geometry with no triangles comes from **VODKA** by **skuza-oss**, `#3699` (GPL-3.0-or-later).

## Guards and fixes from Mandy and Clancy (FAVELA)

Both are native ports of the game under GPL-3.0-or-later; what was taken keeps that licence.

- A sound that is about to run dry wakes another decoder thread, and a sound frame with a wrong length cannot hold the decoder: **Mandy** `30b4d72e` (OreoFR) and `2a692a0a` (MoonEyes).
- Compiled pipelines are still read when another program is at their files, and a driver compiler that gives up counts as one that crashed: **Mandy** `f4163bf0` and `60022fb6` (OreoFR); the latter after **Xiaohu Native** 4.1.2 by way of **Suspect** 3.2.1.
- On AMD cards a photo is laid open before the processor reads it, and the lists that copy the files' textures have no global barrier: **Mandy** `a880ded7`, `bc206d05` (OreoFR) and `00899e89` (underlight3d). Not tested on an AMD card.
- A save the game is making is let end when its window is closed: **Mandy** `c8bfdef0` (OreoFR), `native/crates/tequila-pc/src/system/leaving.rs`.
- Known faults of the game's own code go on with the game's own answer for "none": **Clancy** 3.1.11 `4dd41feb` and **Mandy** `ef4e8a9e` (OreoFR), with places first found by KittenSX, larpcity/larp and WingVIn; `native/crates/larp-loader/src/title_faults.rs`.
- Rays go through structures of instances alone: **Mandy** `cc0e5787` (OreoFR); `render/rays.rs`.
- A card that is lost while pipelines are prepared does not count as pipelines that cannot be made: **Mandy** `0bea49c4` (underlight3d); `render/prepare.rs`, `render/broken.rs`, `apps/larp/src/native/prepare.rs`.
- Functions of the game's own that take much of its processor time are done sooner with the same outcome: **Mandy** `0f0b7f41`, `ec214c57` (OreoFR, `leonida-sooner`); `native/crates/favela-sooner`, without the two that change when things load or how far trees are seen.
- A buffer the engine fills on every frame is looked at only as far as it was written: **Mandy** `6ef00b43` (OreoFR) and **NEAT** `ffa39a9` (clemthohere); `render/written.rs`. Each place was read again in the game's code, and one of NEAT's is left out.
- The textures the engine draws into are made while a game loads: **Mandy** `28edffc7` (OreoFR), after **Hustler AMD**; `render/targets_ahead.rs`.
- A thread that waits for its turn in one of the engine's queues sleeps: **Clancy** 2.1, by way of **Hustler AMD** `6c78810` and **Mandy** (OreoFR); `engine/queue_put.rs`.
- A worker for each job (`engine/job_share.rs`, off) and where a job's time goes (`engine/phases.rs`, off): **Mandy** (OreoFR).

## Fixes from VODKA Continued (FAVELA)

**VODKA Continued** 1.1.6 beta 2 (`git.gtahub.st/ClemEsBot1/vodka-continued`, GPL-3.0-or-later) is another native port of the game. Its fixes were brought over by hand; what was taken keeps that licence.

- The water's reflections when they are traced at full size: **hombagay** (hombx) and **Han5uk3** (`#943`, `dfef7dab`, `0b6fcab3`), adapted there from **Nerr/larp-nerr** `f73e22b` via **aqu1nex**; `render/water_record.rs`, `render/space.rs`.
- Whose a structure for rays is, when an address goes from one to the next: **zx3467** (Eduard Suroviy; `#998`, `60cd241d`, `02f5dba5`, `01ed6c77`) and **Alexey Ivanov** (`9014952c`, `f104f689`); `render/rays.rs`, `render/structures.rs`, `render/hooks_rays.rs`.
- No piece of the engine's stretch inside another, and both ends of a smaller copy looked at again when it is recorded: **Alexey Ivanov** (`#1128`, `71f0785a`, `37ebf2c1`); the same files.
- The game starts where mods have left no long stretch of low addresses: **Sinkleberg** (`#920`, `436d603c`); `render/space.rs`.
- Copies of depth and movement for frame generation are written again only when nobody reads them: **zx3467** (Eduard Suroviy) and **Alexey Ivanov** (`#996`, `a28d6c23`, `c9c56ed0`, `2b6e0909`); `render/generate.rs`, `render/streamline.rs`.
- A word in the log when descriptors are used again too soon: **Alexey Ivanov** (`#1118`, `fa4969bd`), whose version refuses them; `render/views.rs`.

## The launcher's tools (FAVELA)

- The benchmark (`native/crates/tequila-pc/src/funcoes/bench`, `docs/bench`), the previews (`funcoes/previas.rs`, `funcoes/recorte.rs`), the limit on Reflex's wait and XeLL without frame generation (`render/sleep_limit.rs`, `render/sleep_auto.rs`, `render/xell.rs`) are the FAVELA engine's (`larp-hle`, `larp-gpu`, GPL-3.0-or-later).
- The benchmark's camera on this engine is the scene's, from **PengVIn** (GPL-3.0-or-later).
- The places of the title's weather and teleport functions were published by **XTrainerVI** (GPL-3.0-or-later); the season's weather types by **VODKA** (GPL-3.0-or-later).
- DLSS's model by the card is **VODKA** 0.9.0's Auto (`sr_preset`, GPL-3.0-or-later). The driver's profile (`apps/larp/src/nvprofile.rs`) comes from **Darner** (GPL-3.0-or-later).

## Mods of the world, the small window of mods and the third person's field of view (FAVELA)

- `native/crates/tequila-pc/src/funcoes/{nativas,mods_mundo,campo_visao}.rs`, `native/crates/tequila-pc/src/panels/janelinha.rs` and `native/crates/tequila-input/src/favela_janela.rs` were brought over from the FAVELA engine's `larp-hle` (GPL-3.0-or-later).
- The names and hashes of the script functions are from the GTA VI NativeDB of **ScriptHook VI** by **modpapi** (`github.com/modpapi/scripthook-vi`), CC BY 4.0; only the entries used are taken, unchanged.
- The field of view in third person was ported there from **larpcity/larp** (GPL-3.0): #3929 by **PsyX84**, #5804, and the fixes of #5886 by **reqlay** and **stygia**.

## What is not in here

**No proprietary redistributable DLLs** (such as Microsoft `D3D12Core.dll`, NVIDIA `nvngx_dlss*.dll` / Streamline `sl.*.dll`, or Intel `libxess*.dll` / `libxell.dll`), **no retail game files**, **no patched game executables (`native\tequila.exe`)**, **no `render.pack` / `render.pipelines`**, and **no user savegames** are included in this repository or any Tequila-FPS release ZIP. Users install the official runtime components through official Tequila Launcher.
