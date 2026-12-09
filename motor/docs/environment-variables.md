# CLI Commands & Environment Variables Reference

---

## 1. CLI Subcommands (`larp.exe`)

| Command | Description |
|---|---|
| `larp.exe run "<game_exe>" --execute [--console series-x\|series-s] [--stream-budget <MB>]` | Runs the title (normally invoked via `series-s.cmd` / `series-x.cmd`). |
| `larp.exe nv-profile` | Shows the current NVIDIA driver shader heap (`0x001ABC0F`) setting for `larp.exe` (no Admin needed). |
| `larp.exe nv-profile --mb 2048` *(or `1024`)* | Creates/updates the `"Larp (shader heap)"` NVIDIA driver profile (run from **Administrator** PowerShell/CMD). |
| `larp.exe nv-profile --remove` | Removes the `"Larp (shader heap)"` NVIDIA profile (requires Administrator). |
| `larp.exe zip-logs` | Bundles `logs/*.log`, `options.ini`, `controls.ini`, `crashes.log`, and `settings.ini` into `Larp\logs\larp-logs-<timestamp>.zip` with your Windows username stripped out. |
| `larp.exe config` | Displays active `LARP_GAME_DIR`, `LARP_CACHE_DIR`, and `LARP_DATA_DIR` paths. |

---

## 2. Environment Variables (`LARP_*`)

Set these in `Larp\bin\launch.ps1` (or in your shell before running `larp.exe run`):

### Input, Mouse & DualSense
| Variable | Values | Default | Description |
|---|---|---|---|
| `LARP_CONTROLS` | `auto`, `mnk`, `pad` | `auto` | `mnk` forces PC Mouse & Keyboard mode; `pad` disables Raw Input mouse capture; `auto` uses KB+M until a gamepad is used. |
| `LARP_MOUSE_SENS` | float (e.g. `1.0`, `1.5`) | `1.0` | Mouse look sensitivity multiplier (can also be set in `controls.ini`). |
| `LARP_MOUSE_INVERT_Y` | `0`, `1` | `0` | Inverts vertical mouse look when `1`. |
| `LARP_WHEEL_SCROLL_INVERT` | `0`, `1` | `0` | Inverts scroll-wheel weapon/radio cycling direction. |
| `LARP_VEHICLE_AUTO_CENTER` | `0`, `1` | `1` | Set `0` to disable camera auto-center nudge behavior. |
| `LARP_PROMPTS` | `auto`, `playstation`, `keys`, `xbox` | `auto` | In-game button icon style. `auto`: the pictures of what the player used last (PlayStation pad, another pad, keyboard), as each of the title's screens loads them; a screen already loaded keeps its own. Before anything is pressed: PlayStation symbols if a DualSense/DS4 is connected, else `LARP_PROMPTS_START`. `keys` = PC keyboard key caps. |
| `LARP_PROMPTS_START` | `playstation`, `keys`, `xbox` | `xbox` | With `LARP_PROMPTS=auto`, the icon style until a device is used, with no PlayStation pad connected. |
| `LARP_DS_TRIGGERS` | `0`, `1` | `0` (`1` in `launch.ps1`) | Enables DualSense adaptive triggers over USB & Bluetooth. |
| `LARP_DS_TRIGGER_RUMBLE` | `0`, `1` | `0` | Mirrors controller rumble onto DualSense triggers. |
| `LARP_DS_LIGHTBAR` | `RRGGBB` hex or `off` | blue | Custom DualSense LED lightbar color (e.g. `FF0080`) or `off`. |

### Display, HDR, Upscaling & Frame Generation
| Variable | Values | Default | Description |
|---|---|---|---|
| `LARP_DISPLAY_MODE` | `windowed`, `borderless`, `fullscreen` | `windowed` | Automatically enters Borderless or Exclusive Fullscreen at startup. |
| `LARP_DISPLAY_REFRESH` | `<Hz>` (`24..500`) | desktop | Target refresh rate when `LARP_DISPLAY_MODE=fullscreen`. |
| `LARP_DARK_TITLE` | `auto`, `1`, `0` | `auto` | Applies Windows 10/11 dark title bar (`auto` follows system theme). |
| `LARP_SKIP_INTRO` | `0`, `1` | `0` | Skips the intro movie at start (the 3840x2160, 450-frame first movie), straight to the menu. No later movie is skipped. |
| `LARP_SKIP_BINK` | `0`, `1`, `all` | `0` | Skips Bink movies: `1` those that play once (logos, intros), `all` the looping ones too (menu backgrounds, which then stay dark). Movies looked up by `GetProcAddress` are not wrapped. |
| `LARP_EXPOSURE` | `-2.0` .. `+2.0` | `0.0` | Live brightness offset in EV (also adjustable live in the `F10` menu). |
| `LARP_AMBIENT` | `off`, `0` .. `4` | `1.3` | FAVELA's ambient light: the share of an estimate, worked out from the frame, the indirect light is raised to where the title's rays meet nothing. Fixes the `F10` menu's **FAVELA ambient light** option (live there). A strength set with host ray tracing on runs the form of `LARP_AMBIENT_RT`. |
| `LARP_AMBIENT_SHADE` | `<strength>[,<radius in metres>]` | `1,1.5` | The ambient light's shade in creases. `0`: none. |
| `LARP_AMBIENT_FILL` | `<share>[,<open>]`, `0` | `0.25,0.4` | The ambient light is never under that share of the room's light; creases take this floor down to `open` of it at most (unset: `0.5`). |
| `LARP_AMBIENT_MISS` | `<k>[,<floor>]`, `0` | `2` | Holds the sky of the rays that missed to `k` (1 to 64) times the visible light's mean, never under `floor`; from twice that on it turns into the mean itself. With host ray tracing on, only while the reflections' program runs without it. |
| `LARP_AMBIENT_RT` | `<least>,<most>`, `0` | `found,1.5` | With host ray tracing on and a strength set: the traced light is held between these multiples of the estimate (`found`: the estimate itself). `0`: left as traced. |
| `LARP_AMBIENT_EVERY` | `1` .. `8` | `1` | Every how many frames a point of the estimate is worked out. |
| `LARP_AMBIENT_MOST` | `0` .. `64` | `4` | What the title's own light counts for at most, as a multiple of the estimate. |
| `LARP_AMBIENT_SIDES` | `<most>[,<least>]`, `0` | `1,0` | Bounds of the light through leaves, skin and glass, as multiples of the first light. `0`: left as the title has it. |
| `LARP_HDR` | `0`, `1` | `0` | Enables native HDR10 (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`) when Windows HDR is on. |
| `LARP_HDR_MAX_NITS` | `200..10000` | EDID | Overrides display peak luminance reported to the title in HDR10 mode. |
| `LARP_HDR_PAPER_WHITE` | `80..500` | `150` | SDR HUD / UI brightness in nits when `LARP_HDR=1`. |
| `LARP_MFG_UNLOCKER` | `0`, `1` | `0` | Loads `winmm.dll` from `mfg\` before D3D12/NGX init to unlock DLSS Frame Gen on RTX 30-series GPUs. |
| `LARP_MFG_UNLOCKER_DLL` | `<path>` | unset | Explicit path to MFGUnlocker `winmm.dll`. |

### Mods, AMD Workarounds, Performance & Diagnostics
| Variable | Values | Default | Description |
|---|---|---|---|
| `LARP_NO_MODS` | `0`, `1` | `0` | Skips loading `.dll`/`.asi` files from `mods\` when `1`. |
| `LARP_TRAINER` | `0`, `1` | `0` | Maps Z-ROX shared controller-hold page at `0x5A52_4F58_0000`. |
| `LARP_AMD_GLASS_PREPASS` | `0`, `1` | `0` | Keeps breakable-glass shader `cad3ecfdcdcf2a7d` on AMD GPUs when `1` (skipped by default on AMD to prevent `amdxc64` crash). |
| `LARP_WAVE32_RELAX` | `0`, `1` | `1` (RDNA 3+) | Allows RDNA 3+ shaders without wave-size-sensitive cross-lane ops to run in Wave32 instead of forcing Wave64 (`0` forces Wave64 everywhere). |
| `LARP_HEAP_FIRST_LANE` | `0`, `1` | `1` (AMD) | Reads non-constant pixel-shader heap indices via `WaveReadLaneFirst` on AMD GPUs (`0` disables). |
| `LARP_HEAP_NONUNIFORM` | `default`, `on`, `off`, `<hashes>` | `3e28ebd6128bd351` (RDNA 2) | Marks non-constant heap indices `NonUniformResourceIndex` for listed 16-hex-char compute shader hashes (defaults to `3e28ebd6128bd351` on RDNA 2). |
| `LARP_INLINE_COPY_KB` | `<KiB>` (e.g. `2048`, `0`) | `2048` | Max per-submission buffer upload batch (KiB) executed inline on the graphics queue to avoid copy-queue semaphore stalls (`0` disables inline copies). |
| `LARP_LOW_WINDOW_MB` | `<MiB>`, `0` | `256` | Address space below 4 GiB kept from the start of a run for the title's 32-bit graphics heap (about 185 MB in one piece). Without it, what the process loads before the title asks can leave no stretch that big and the title stops at boot (`0x80000003` at `+0x19f4f58`, #385). `0` = none kept. |
| `LARP_LEAVE_OUT` | `<hash1>,<hash2>` | unset | Comma-separated 16-hex-char shader hashes whose pipelines should be skipped. |
| `LARP_PRELOAD_THREADS` | `low`, `medium`, `high`, `max`, `<1..32>` | `high` (75%) | Worker thread count for background shader/pipeline compilation. |
| `LARP_PIPELINE_WAIT_MS` | `<ms>` (e.g. `8`) | `0` (off) | Opt-in per-frame wait budget (ms) for non-lasting graphics pipelines to eliminate shader-compilation hitches while driving. |
| `LARP_PIPELINE_WAIT_REPEAT` | `0`, `1` | `0` (off) | Only with `LARP_PIPELINE_WAIT_MS`. `1`: a non-lasting graphics pipeline keeps the per-frame wait budget at every ask until the workers have made it, so its draws are left out of each frame meanwhile; off, it waits in full from its second ask on (after ReLarpory 6d7e99a, GPL-3). |
| `LARP_QUAD_VARIANT_WAIT` | `0`, `1` | `0` (off) | `1`: a draw whose quad mask variant (the title fades objects in and out with it) is not made yet waits for its compile, as before 07/12. Off, it is drawn whole with its own pipeline until a worker has made the variant, so first uses do not freeze the frame. |
| `LARP_QUAD_PREWARM` | `0`, `1` | `0` | Also prewarms the quad sample mask variant (the dithered fade-in) of every pipeline that can take it, not only those an earlier run's draw asked a variant of; an unseen variant is otherwise not ready at its first fade-in draw, which is then drawn whole with its base pipeline until the workers have made it (by default) or waits for it to be compiled on the draw thread (0.3-1.8 s each, `LARP_QUAD_VARIANT_WAIT=1`). The prewarmed variants are kept resident like every quad mask variant made (paused below 4 GiB of Windows commit headroom), so they cost RAM. Opt-in because guessing variants caused real creations on warm starts (#109). |
| `LARP_CARD_MARKS` | `0` to leave out | on | The card marks the pipeline it is in, so that the report of a freeze names it (FAVELA; `the card at` lines of the log). |
| `LARP_CARD_TIMES` | `0`, `1` | `0` (off) | Measuring only (slows the frame): every five seconds the log says the card's time by program, the time between lists, and, since 07/12, what the long frames have more of than the short ones by the title's render phase (`long frames` lines). |
| `LARP_KEEP_DRAWN` | `<n>` | `2500` | How many of the graphics pipelines earlier runs drew with (`pipelines\drawn-pipelines.txt` in the cache folder, the most used of the last 8 plays) are made at the start and kept, instead of being loaded from disk by the first draw with them (80 ms on average on an NVIDIA card). `0`: none, as before 07/12. Each stays in the driver's shader memory (512 MiB by default, shared with the compute pipelines): a much higher number needs a bigger one (`nv-profile`), or the device can be removed. |
| `LARP_KEEP_WORLD_LOAD` | `0`, `1` | `0` (off) | Opt-in. `1` keeps the graphics pipelines the title creates during its world's load (after the menu's hold, before its render phases are built); otherwise they are made, let go and made again at their first draws (139 in the first second of one run, a 1.6 s frame). Only while the render-phase detour is placed; the window also closes 10 minutes after the hold. At most 256, none once the Windows commit headroom is below 4 GiB, the floor that also pauses the retention of the drawn pipelines and of the quad mask variants (after larpcity e18ef2a and d241fd1, GPL-3). |
| `LARP_UNORDERED_NOW_KB` | `<n>` | `1024` | A texture written through unordered access alone, of at most this many KiB, is made on the card when its view is written, not at its first use by name: the terrain's page table (ground next to water). `0`: as before 07/12. |
| `LARP_MESH_LATE` | `0`, `1` | `1` | A mesh draw into the view's targets whose pipeline is not made is left out while a worker makes it: the object shows some frames later, the first time only, and the frame does not freeze. `0`: the draw waits, as before 07/12. |
| `LARP_DLSS_RESET_GAP` | `0`, `1` | `1` | DLSS drops its history at the first frame it upscales after more than two it did not (a menu, a load), and a reset the title asks is kept until a frame has had it: no trail of an old picture. `0`: only the title's own resets. |
| `LARP_OCCLUSION_FAR` | `0`, `1` | `1` | While the title's CPU occlusion image (128x72) has no texture on the card, its view reads a far depth: read as zeros it hides most of the scene for a frame (trees and buildings gone for a blink). `0`: zeros. |
| `LARP_NEUTRAL` | `0`, `1` | `1` | A slot of a colour texture that has no texture on the card (no memory for it, released, not there yet) reads mid-gray, and a light's cube white, where it read zeros: black houses, lime green trees. Masks, depth, data and 3D textures keep the zeros. `0`: zeros for all. |
| `LARP_SAMPLER_NUMBERS` | `0`, `1` | `1` | NVIDIA cards: the title's static samplers keep their places in the driver's table from run to run (`static-samplers-v2.txt` beside the pipeline blobs). Without it a pipeline loaded from its blob may read its textures through another pipeline's sampler (banded skies with green and magenta fringes). The pipelines with static samplers are compiled once more at the first start with it. `0`: as before. |
| `LARP_KEEP_GRAPHICS_PIPELINES` | `0`, `1` | `0` (off) | Keeps warmed graphics pipelines in system RAM to reduce first-use hitches. Enable only with **64 GB or more of installed system RAM** and sufficient Windows commit headroom. The page file and memory committed by other processes affect that headroom. The log reports current commit and the limit at startup, warns below 64 GiB of startup headroom, and checks every 30 seconds for headroom below 8 GiB during play. Set `keep_graphics_pipelines = on` under `[layer]` in `data\<title id>\settings.ini` for a persistent setting. The environment variable takes precedence when set. Restart to apply. |
| `LARP_LANGUAGE` | `auto`, `en`, `de`, `fr`, `pl`, `pt-BR`, `tr`, `zh-CN`, `zh-TW` | `auto` (OS UI) | UI/overlay/CLI language (also switchable live in the `F10` menu or via `--lang`). |
| `LARP_HOST_RT` | `0`/`off`, `2`/`emulated`, `1`/`on`/`rt-cores` | the menu's choice, else off | How the title's rays are traced (FAVELA). `rt-cores`: by the card's ray-tracing cores, wherever a program's walks become queries; each program with rays is logged once as `ray tracing: RT Cores` or `ray tracing: EMULADO: <why>`, with the running total `N de M programas de raio nos RT Cores`. `emulated`: the console's own walks, which in this base find no structure (nothing builds the console's), so it traces as `off` for now. Fixes the `F10` menu's **Ray Tracing** option (the menu writes RT Cores as `host_rt = on`, the word the launcher and earlier builds read; `rt-cores` there is read as the same). Read once, at start; the programs that trace rays are translated again the first time it is on, and both forms stay in the shader cache. Off, the title's ray-traced shadow options are held at their least; `rt_local_shadows` is held there with it on too, because programs of it do not translate yet. |
| `LARP_CONSOLE` | `series-x`, `series-s` | the menu's choice, else `series-x` | The console the title runs as (FAVELA). Fixes the `F10` menu's **Console** option; `--console` wins over both. Read once, at start. |
| `LARP_SPLASH` | `0` to leave out | on | The splash screen while the shaders load (FAVELA): the game's window opens when they are ready. Esc opens it at once. |
| `LARP_SPLASH_IMAGE` | PNG file | none | The splash screen's picture. None comes with the program; without it the bar alone is shown. |
| `LARP_MENU_HINT` | `1` to show | off | The notice that `F10` opens the menu, for a few seconds when the game is first seen (FAVELA). Off since the menu is the mods' and a pad opens it. |
| `LARP_MODS` | `0` for none | on | The mods of the story mode, the first tab of the `F10` menu (FAVELA): each is off until switched on, and only where this copy of the title is build 1.0.2.1 (its functions' bytes are compared). |
| `LARP_MENU_ART` | folder | `menu-arte` beside the executable | The `F10` menu's panel, icons and type (FAVELA). Without the folder the plain panel is drawn. |
| `LARP_D3D12_BACKGROUND` | `0`, `1` | `0` | `1` leaves the driver's background shader work on (FAVELA: switched off at start, it held the driver's lock and a crash was seen while it ran). Switching it off needs Windows' Developer Mode. |
| `LARP_FREEZE_MS` | milliseconds | `700` | A frame that takes longer is written to the log as `freeze N` with what each thread waits for; the first 10 also leave a minidump in `freezes` under the data folder (FAVELA). `0`: off. |
| `LARP_BCPACK_TABLES` | `<file>` | built in | FAVELA: the BCPack table file to read in place of the tables built in. A build made with `--features external-tables` has none inside and needs it: without it the textures packed with BCPack stay black. |
| `LARP_DSTORAGE_WORKERS` | `<1..64>` (clamped) | logical processors (`available_parallelism()`, 4 if undetermined), capped by installed memory (`4` up to 16 GiB, `6` up to 24 GiB, `12` up to 32 GiB, `16` up to 64 GiB, `24` above, `8` if unknown) | Worker thread count for DirectStorage decompression (unset default shares RAM safely alongside concurrent pipeline compilation and staging buffers; explicit values are not RAM-capped). |
| `LARP_DSTORAGE_STAGING_MB` | `<16..512>` | `32` | DirectStorage staging buffer size in MiB for fast NVMe drives. |
| `LARP_HOST_RAM_FLOOR_MB` | `<MiB>`, `0` | `768` | Least free physical RAM (MiB) for making a new card-side shadow copy; below it copies stay on the host instead. `0` = off. Uploads that return host memory are never gated. |
| `LARP_NO_ADVISOR` | `0`, `1` | `0` | Silences startup NVIDIA shader heap and XMP/EXPO RAM speed warnings. |
| `LARP_D3D12_DEBUG` | `0`, `1` | `0` | Enables the Windows D3D12 debug layer (requires Graphics Tools optional feature). |
| `LARP_D3D12_DRED` | set / unset | unset | Device-removed data: on a device removal the log names the command each list stopped at and the faulting GPU address. Small CPU cost. |
| `LARP_BYTE_VIEWS` | `0` | unset (on where supported) | `0` makes every buffer view by element instead of `ID3D12Device15::TryCreateShaderResourceView` byte-offset views. For bisecting `0x887A0005`. |
| `LARP_SHADER_REPLACE` | `<folder>`, `0` | `shader-replace` beside the executable, if it is there | Folder of replacement shaders; without one, or with `0`, every shader runs as translated. The translator makes the corrected sun shadow and sky light programs itself (FAVELA, `emit/by_hash/loop_skips.rs` and `limited_stores.rs`). For bisecting `0x887A0005`. |
| `LARP_KEPT_MIPS_MB` | `<MiB>` | unset (as much as the card's budget leaves) | The most memory of the card the store of kept texture mip levels may hold. Unset, kept levels are only dropped when the texture heaps have less free space than the budget asks for, and that free space counts holes a texture may not fit (#889: growth to the ceiling on 8-12 GB cards). `512` is a reasonable value to try on such a card; too low and textures are read again when an area is revisited. |
| `LARP_FAST_HEAP_TABLES` | `0`/`off` to disable (takes effect on restart) | on | Fast-path `(list.id(), heaps)` cache check in `draw::State::heap_buffers` and `view_shifts`. |
| `LARP_OPT_COPY_BATCH` | `0`/`off` to disable (takes effect on restart) | on | Unifies disjoint `pieces_send` + `small_send` + `heapfeed` copies into one batch, sorts/coalesces contiguous copies, and orders overlapping runs on one `ID3D12GraphicsCommandList7` with a `COPY_DEST` global enhanced barrier. |
| `LARP_OPT_VIEW_MIRROR` | `0`/`off` to disable (takes effect on restart) | on | Skips redundant `null_for` D3D12 calls via per-slot `null_kind`, shadows `strides` to avoid no-op WC GPU memory flushes, and uses a lock-free `is_buffer` bitset in `HostHeap::note_buffer` (on top of 64-stripe `HostHeap::made`). |
| `LARP_OPT_LIST_REUSE` | `0`/`off` to disable (takes effect on restart) | on | Skips redundant `HostList::clear()` in `HostList::reset()` on already-released lists, guards empty `own_back()`, and batches `SPARE_STATES`/`IDLE` locks in `list::recycle()`. |
| `LARP_OPT_RELEASE_HELD` | `0`/`off` to disable (takes effect on restart) | on | Skips contending on `RELEASING` during speculative `queue::release_held` calls (`try_lock` + `RECHECK` handoff), and drops completed release-only COM uploads/shadows on a bounded low-priority `larp-reaper` thread. |
| `LARP_LOOP_EXIT` | `0`, `1` | `1` on Windows, `0` under Wine | Shader translation: a loop that reaches its iteration limit leaves through its own exit instead of returning from inside the loop. The AMD compiler kept the whole program's values live through such loops (for example 256 VGPRs with spills down to 144). A lane stopped by the limit then goes on after the loop (a pixel is no longer discarded there). Measured on an RX 7900 XT under Windows only, never under vkd3d-proton. Part of the shader cache key. |
| `LARP_SHADOW_PAIRS` | `1` | off | Shader translation (FAVELA): the six tiled shadow programs that run as approximate local waves on a host of 32-lane waves since larpcity/larp's #432 take lane pairs again, to compare the two by picture. Retranslates those six programs only. |
| `LARP_JOIN_EDGES` | `0`, `1` | `1` on Windows, `0` under Wine | Shader translation: empty edge blocks are left out, so a loop whose exits all lead to one place has one exit block as DXC writes it. Fewer registers on AMD (for example 144 to 72 VGPRs). Exact: no instruction moves. Measured on an RX 7900 XT under Windows only, never under vkd3d-proton. Part of the shader cache key. |
| `LARP_PIPELINE_CACHE_DIR` | `<folder>` | `cache\pipelines` | Moves the compiled pipeline cache folder (`pipeline_cache_dir` in `settings.ini` also supported; env var wins). |
| `LARP_PIPELINE_HOLD_PRIORITY` | `normal` | below-normal | Opt-in: raises pipeline compiler workers to normal priority while held at the startup menu. |
| `LARP_MEMORY_ORPHANS` | `0`, `1` | `0` | Experimental opt-in: releases orphaned numbered host copies earlier when only their table holds them (`#468`). |
| `LARP_AUDIO_LOCK` | `1` to enable, `0`/`off` to disable | off | Locks APU heap pages (XMA input and rings) in the process's working set, up to 1 GiB, so a long session that has paged most of larp's committed memory out does not make a burst of new voices wait on those pages and miss the mixer's deadline. |
| `LARP_AUDIO_MMCSS` | `0` to disable | on | Registers the XMA decoder thread in Windows' `"Pro Audio"` MMCSS class (`avrt.dll`) so audio stays smooth when all CPU cores are busy. |
| `LARP_OWNERLESS_VIEWS` | `<n>`, `0` | `1048576` (`1 << 20`) | Caps table entries kept for ownerless placed/constant views (`0` = uncapped) to prevent long-session view-table heap growth and slowdown. |
| `LARP_EVEN_PACING` | `0`, `1` | `0` | Frame pacing: a frame begins at least one frame interval after the last one began, and is never begun early to catch up after a late one (otherwise a 45 ms frame at a 33 ms cap is followed by one 14 ms later, which frame generation shows as judder). From Zelbrad/VIda-LARP; not yet measured here. |
| `LARP_KEEP_GAME_TAA` | `1` / `true` / `on` / `yes` | off | Keeps the title's built-in TAA pass enabled when DLSS, FSR, or DittoSR is active instead of bypassing it (`taa=0`) to prevent double temporal filtering. |
