<p align="center">
  <img src="docs/img/banner.png" alt="FAVELA: Xbox Series X emulation for PC" width="100%">
</p>

<p align="center">
  <img alt="NVIDIA RTX recommended" src="https://img.shields.io/badge/NVIDIA%20RTX-recommended-b184f5">
  <img alt="AMD Radeon in testing" src="https://img.shields.io/badge/AMD%20Radeon-in%20testing-e0607e">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-4fb3a9">
  <img alt="Bring your own game" src="https://img.shields.io/badge/bring%20your%20own-game-f0a060">
  <img alt="License GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue">
  <img alt="Version 0.6.26" src="https://img.shields.io/badge/version-0.6.26-107c10">
</p>

<p align="center"><a href="README.md">Português</a> · <b>English</b> · <a href="#install">Install</a> · <a href="#features">Features</a> · <a href="#performance">Performance</a> · <a href="docs/FAQ.md">Common questions</a> · <a href="#privacy">Privacy</a> · <a href="CREDITOS.md">Credits</a></p>

<h3 align="center">FAVELA runs YOUR OWN copy of an Xbox Series X game on a Windows 11 PC — with ray tracing, DLSS and frame generation.</h3>

<p align="center"><i>Free <b>Xbox Series X compatibility layer + launcher for Windows PCs</b> with an open-source engine (GPL-3.0): play your own copy of one specific Xbox Series X game on PC with DirectX 12, DXR ray tracing, DLSS, FSR and frame generation. Unofficial; no game files. <a href="#technical-overview">Technical overview</a> · <a href="https://lucasmulte.github.io/FAVELA/">Site</a></i></p>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Download FAVELA" src="https://img.shields.io/badge/%E2%AC%87%20Download-FAVELA%20for%20Windows-107c10?style=for-the-badge"></a>
</p>

> **There are no game files here, nor in the installer.** You need **your own copy**, obtained legally. FAVELA does no decryption, bypasses no protection and has **no affiliation** with any console maker, studio or publisher.

## What it is

- **The FAVELA engine** (`favela-motor.exe`) translates what the game asks of the console into Windows and DirectX 12 as it runs. Free software, **GPL-3.0**; source in [`motor/`](motor/).
- **The FAVELA launcher** (`FAVELA.exe`) finds your game, checks the PC, prepares everything, handles saves, photos, mods and achievements, starts the game with the right options and **updates itself with one click**.

## Requirements

| | |
|---|---|
| **Windows** | Windows 11, 64-bit |
| **Graphics** | **NVIDIA RTX recommended** (DLSS, frame generation up to 6x on RTX 50, Reflex). **AMD Radeon:** included, but not tested by us (FSR 4 on RX 9000, FSR 3.1 on others, Anti-Lag 2) |
| **CPU** | a recent, strong CPU (the game weighs more on the CPU than on the card) |
| **Memory** | 64 GB RAM recommended |
| **Disk** | about 10 GB for the prepared graphics data |
| **.NET** | .NET 10 Desktop Runtime |
| **The game** | **your own copy**, obtained legally |
| **BCPack table** | it is **not in the installer**: since 0.6.18 the launcher downloads it from FAVELA's releases page (today, the v0.6.17 attachment) and installs it only if the size and SHA-256 match; you can also point to your own file. Without it some ground and map textures render black. See [How to install your BCPack table](#bcpack-table) |
| **Controller** | DualSense (USB or Bluetooth), Xbox controller, or keyboard and mouse |

## Install

<a id="install"></a>

1. **Download** `FAVELA-Setup-<version>.exe` from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest) (optionally check its SHA-256 against `SHA256SUMS.txt`). Windows may warn because the installer is not signed: *More info > Run anyway*.
2. **Install** (no administrator needed).
3. **Pick your game** (FAVELA looks for it by itself on first start).
4. **BCPack table:** the launcher downloads and checks it by itself; without internet, use the **Choose my BCPack file…** button (see [How to install your BCPack table](#bcpack-table)).
5. **DLSS / FSR:** AMD's **FSR** now comes with the installer (since 0.6.12). For **DLSS**, download NVIDIA's official libraries in the **DLSS** tab, signature-checked; the same tab updates FSR.
6. Choose a **preset** (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Medium, Xbox Series X High, PS5 Pro or PC), or let the **Set up for my PC** button choose, and press **PLAY**.

**Updates:** when a new version comes out, the launcher tells you and updates with **one click**.

On first start a small screen **prepares the shaders** for a few minutes (about 10 on the project's reference PC the first time, covering both of the game's shader batches); later starts are much faster. **Updating from 0.6.21 or earlier repeats part of this preparation once.** To skip the wait, use **Prepare the game now** on the Play tab: the launcher prepares the shaders before the game opens. On the preparation screen, the **CPU use** button (50% to 100%) keeps the PC lighter while it works.

**Version 0.6.26:** launcher 0.6.26 with the engine <!--motor-0.6.26-->**FAVELA-42** (commit [`c3c112a`](motor/LEIA-ME-FAVELA.md))<!--/motor-->, GPL-3.0 ([source](https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor)). See also the [release notes](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.26).

## FAVELA 0.6.26 (English)

If you are on 0.6.25 or 0.6.21, the launcher updates with one click. Saves, settings and mods stay as they are.

This is 0.6.25 with three changes in the engine; the launcher is the same. Tested on **a single PC, with an Intel processor and an NVIDIA RTX card, at 4K**. Nothing was tested on an AMD or Intel card. This version **does not promise more frames per second**: what changed is how even the frames are.

### What changed in 0.6.26

- **Fewer small hitches** (processors without the `clzero` instruction, such as Intel's): about once a second the game stopped for 15 to 21 ms waiting for a question to Windows. The engine now renews that answer ahead of time, off the game's own tasks. Measured in two scenes, alternating with and without the change: long frames (over 1.3 times the median) fell from **49 in 3,620 to 5 in 3,716**, and the time of the worst frames (p99) from **41 to 48 ms to 34 to 36 ms**. The average stayed in the same range: one scene about 2 ms faster, the other 0.5 ms slower. On a processor that has `clzero`, nothing changes.
- **NVIDIA's dynamic frame generation on a queue of its own:** presenting the picture left the queue the game draws on, which stood still for about 4 ms a frame. Measured with one pair of runs per scene: that wait went from 4.0 to 4.2 ms to 0, the delay became 3 to 5 ms shorter, and the median dropped by 0 to 1.6 ms, depending on the scene. One of the runs was invalid, so the measurement is incomplete. It uses about 100 MB more video memory at 4K. Without this frame generation, nothing changes.
- **Benchmark:** the strip shown while it measures now has the milliseconds per frame beside the real FPS, a line about the picture (output, upscaler and render size, frame generation) and the real clock: time elapsed and estimated total. The time left no longer goes up, and no longer stops while the world opens.

**One real game, which is not a controlled measurement:** in about 4 h 20 of free play on that PC, with this version, the median of the 5-second stretches stayed near 30 ms a frame, the median p99 near 36 ms (it was near 49 in a game of 0.6.25), and about 10% of the stretches had a frame over 50 ms (it was 91% to 97%). For most of that game frame generation was at fixed 2x, not dynamic. The places, the length and some of the settings were different; it is a hint, not proof. The measured numbers are the ones in the items above. That game had 1 freeze, and the sound was reopened 4 times.

### Known issues in 0.6.26

- **Global illumination at Ultra still runs as High**, because of a lock of ours: at Ultra there were blue blotches. Your choice stays saved, and F10 says so.
- **Noisy reflections in the rain:** on wet ground, reflections can come out as broken patches and loose dots. Seen with Ray Reconstruction off. Cause not found yet.
- **Dark face with some make-up:** in the salon, some make-up leaves the face and ears dark and shiny, and a character can show up like that. Cause not confirmed yet.
- **Sound goes away when the DualSense is plugged in by cable:** over the cable the controller becomes a Windows sound output, and the game's sound can go to it. In Windows, under Settings > System > Sound, do not leave the DualSense as the default output.
- **Coming back from the map with frame generation:** generation turns off on the map and hitches for a moment on the way back. A fix is planned for the next version.
- The known issues of 0.6.25 remain: without ray tracing, outdoors, a yellowish picture under roofs; turning ray tracing off may not lower the frame time in the Series S and Xbox 360 profiles; blocky shadows in some scenes; sound stutters; an echo of the voice with the DualSense as controller only; English voices only; some F10 texts in English in the other languages.

0.6.26 has everything that came with 0.6.25, listed below.

### New in 0.6.25

**Benchmark**
- One button measures your PC, with your settings, always in the same places: **short** (6 places, about 7 minutes) or **full** (30 places, about 28 minutes).
- While it measures, keyboard, mouse and controller are locked; Alt+F4 cancels. The result stays on your PC, and your saves are not touched.

**Controller, keyboard and mouse**
- **New Controls tab:** change keys, mouse and buttons, on foot, in cars and in aircraft.
- **DualSense:** choose where calls and the police radio play, the volume, the light, the triggers and the rumble, even with the game open.
- Dead zone, sensitivity and curve of the sticks, and running without holding the key.
- **On by default:** separate keys for aircraft, left Alt walks slowly, and the mouse in the game's menus. Alt+Tab and Alt+Enter no longer reach the game as commands.

**In the game**
- **New F10:** a first page with what you changed, a search for any option or mod, and every value in a list.
- **Loading:** it is now the game's own screen, with a small progress line in the corner and a slowly moving background. The time left stays steady and rounded, and the world only opens when everything is ready.
- **F9 in FAVELA's look:** FAVELA's colours, rounded corners, your choice of corner, size and opacity, and a graph of the last 12 seconds. The full level shows the preset, ray tracing, the stutters of the last 12 s and the shaders left.
- **F9 in levels:** each press goes from off to simple, detailed and super detailed, and the game remembers your choice. With frame generation, the real FPS shows in green. Off by default.
- **Achievements:** the notice shows on the right, with the picture, the name and the points. With frame generation on it fades in place, so the letters do not warp; without it, it slides.
- **Camera:** vignette, dark edges, heat haze and depth of field can be turned off.

**Launcher and F10**
- **Graphics preset:** Low, Medium, High, Ultra or Maximum, with or without ray tracing, sets everything at once. It is at the top of the Play tab and on F10's Image tab. Change one option and it becomes Custom, and you can go back to yours.
- **Level indicator:** a row of segments shows where each option is on its scale.

**Saves from other programs**
- **Bring from another program** (Saves tab): finds and copies the save of VODKA and other projects of the family, with a backup first and an undo button. The original save is not touched. Tested with saves of VODKA 0.8.1, Darner and VIctory; the others only with test saves.
- The achievements the game keeps in the save come back when it opens, in a single notice.
- **Take to another program** prepares the way back. It was not tested inside VODKA yet.

**Launcher**
- The options' sections no longer close by themselves.
- **Mods:** a badge says what happened to each one in the last game.
- **Add to Steam**, undo the last preset, an estimate of video memory, and a code to copy your settings.

### Fixed in 0.6.25

- **Sound cutting out:** when Windows delayed the audio for a moment, the game closed and reopened its sound output, losing almost a second, sometimes dozens of times a game (on the DualSense too). Short delays are now waited out. If the output really goes away, the sound comes back when it does.
- **Without ray tracing:** interiors that came out black now have light. Measured in one room of the game.
- **Xbox 360 profile:** wires and leaves no longer look dotted.
- **Global illumination at Ultra runs as High** for now. Your choice stays saved, and F10 says so.

### Installing 0.6.26

Download `FAVELA-Setup-0.6.26.exe` and run it with the launcher closed. You need **your own copy** of the game, Windows 11 and the .NET Desktop Runtime 10 x64. The installer **has no game file, no BCPack table and no DLSS or XeSS DLLs**: the launcher downloads those DLLs from the official sources. The SHA-256 is in `SHA256SUMS.txt`.

Engine FAVELA-42, commit `c3c112ad266a0d3c048040407cd026b852a89112`, GPL-3.0: https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor

### Off by default

- **Reflex wait limit** (DLSS tab and F10, NVIDIA only): in heavy scenes it took 5 to 10 ms off each frame, but **added 6 to 17 ms of controller delay**. Measured on a single PC, with few repetitions.
- **DLSS 5:** the option shows, but cannot be turned on yet, because the picture has not been approved.
- **AI voice:** shows in the launcher, but locked.
- **Video memory clean-up** when it passes Windows' limit.
- **Reflex 2**, the mechanics (first person, field of view and others) and community FPS.
- **Comparing benchmarks online** is not open yet.

### Known issues

<a id="known-issues"></a>

- **Global illumination at Ultra runs as High:** the game's Ultra still shows defects. Your choice stays saved, and F10 says so.
- **Without ray tracing, outdoors:** a yellowish picture, too bright under roofs, and puddles that reflect little sky. In the Series S and Xbox 360 profiles, turning ray tracing off may not give more frames.
- **Blocky shadows** in some outdoor scenes and **sound stutters**: causes not found yet. If it happens, use **Report a problem**.
- **An outline around the character** with NVIDIA frame generation: use fixed 2x.
- **DualSense, controller only:** an echo of the voice may remain on the PC.
- **Voices in Portuguese:** there is only English. AI voice shows in the launcher, but locked: in our test the engine did not recognise the lines of the scenes yet.
- **Faster without losing much:** on a PC with a laptop RTX 5090 at 4K, changing nearly everything from Ultra to the options of a PS5 Pro style profile took 4 to 6 ms off each frame.
- **AMD and Intel:** nothing in this version was tested on a card from either maker.
- **The installer is not signed:** Windows may warn you. Check the SHA-256.
- In German, French, Polish, Turkish and Chinese, part of the F10 text shows in English.

Earlier versions: see the [CHANGELOG](CHANGELOG.md).

### How to install your BCPack table

<a id="bcpack-table"></a>

The BCPack table is **not in the installer**. Since 0.6.18, when it is missing, the launcher downloads the `bcpack-tables.bin` file from FAVELA's releases page on GitHub (today, the v0.6.17 attachment) and installs it only if it is exactly 77,982 bytes with the known SHA-256; a different file is refused. Without internet, or if you prefer, use **your own** file:

1. When the table is missing, the launcher shows *Your BCPack table is missing* above the **PLAY** button (the first time it finds the game, it also asks).
2. Click **Choose my BCPack file…** and pick your file, or **drag the file** onto the warning.
3. The launcher checks the file (the size and format the engine reads) and **copies YOUR file** to `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin`, creating the folder. Your original file stays where it was.
4. **BCPack table installed.** appears and the warning goes away. If the file does not fit (empty, wrong size or wrong content), the launcher says why and copies nothing. If another valid table is already installed, it asks before replacing it.

To do it by hand instead: create the folder `%LOCALAPPDATA%\FAVELA\bcpack\` and copy your file into it named `bcpack-tables.bin`.

## Features

<a id="features"></a>

- **Ray tracing on the RT Cores**; **DLSS** (Quality, DLAA and more), **frame generation 2x–6x** (5x/6x on RTX 50), **dynamic (NVIDIA)** and **dynamic (FAVELA)** with an FPS target, **Reflex**.
- **AMD:** **FSR 4** (RX 9000) and **FSR 3.1** with frame generation, **Anti-Lag 2**.
- **HDR**, **full screen**, borderless or windowed; console-named **presets** Xbox 360 < Xbox One < Xbox Series S < Xbox Series X Medium < Xbox Series X High < PS5 Pro < PC (and Custom) with the **Series X** or **Series S** look; **Set up for my PC** chooses for you; crowd and traffic density.
- **Outputs** 16:9, ultrawide, **16:10** (2560x1600, 1920x1200, 1680x1050, 1280x800) and 1600x900; **DLAA on the Series S** up to 1440 lines.
- **Mechanics** (F10): first person, field of view, vehicle camera auto-center and no cinema bars, all off by default; **Native** without AI (the game's TAA at 100%) apart from DLAA; **Reflex 2** experimental.
- **Controls tab:** change keys, mouse and buttons, on foot, in cars and in aircraft; on the DualSense, choose where the sound plays, its volume, the light, the triggers and the rumble.
- **Benchmark:** short (6 places, about 7 minutes) or full (30 places, about 28 minutes), always in the same places, with your settings; keyboard, mouse and controller are locked while it measures (Alt+F4 cancels); the result stays on your PC and your saves are not touched.
- **F9:** in FAVELA's look, in levels (off, simple, detailed and super detailed), a graph of the last 12 seconds, and your choice of corner, size and opacity; off by default.
- **Camera effects:** vignette, dark edges, heat haze and depth of field can be turned off.
- **Add to Steam:** puts FAVELA in your library, with cover and icon.
- **Controls:** DualSense with adaptive triggers, light bar, HD haptics and speaker (USB and Bluetooth); button prompts that **switch by themselves** between PlayStation, Xbox and keyboard; PC-style keyboard and mouse.
- **F10 menu** (or **△ + ↑** on the pad): engine options that **apply with the arrows, no Enter**, the preset at the top and small white marks of whose each option is; **story-mode mods** (wanted level, weather, hour, any vehicle and more) and **extreme mods** (size, swap the car and more), with favourites and a **small mods window** over the game. In extreme mods, spawning a person/animal works (tested in game); becoming a character still does not work and is shown as unavailable.
- **Online and co-op:** a simple Online screen, separate saves for Single, Multiplayer and Co-op, servers' ping and region, a **Network** tab in the F10 menu.
- **Launcher:** first-run guide (with **Skip**), **Prepare the PC** (NVIDIA shader memory and other settings, with Undo), option **previews** made on your PC, **FSR included**, **Go back to the previous version**, and one language for the launcher, the F10 menu and the game.
- **Saves with photo and percentage**, restore points and **Undo**; saves protected against crashes mid-save; **photo mode** gallery; achievements; file mods; a safe **Exit game** in the game's own menu.

## Performance

<a id="performance"></a>

On the test PC (RTX 5090 Laptop), 4K with DLSS: about **30 fps** of game frames without ray tracing and about **25 fps** with it — **60 fps or more on screen** with frame generation. The game is CPU-heavy; every engine release improves it. Use **dynamic (NVIDIA)** frame generation: it is the lightest mode for the CPU.

## Technical overview

<a id="technical-overview"></a>

FAVELA is an **Xbox Series compatibility layer for Windows** (sometimes searched for as an "Xbox Series X emulator for PC"), plus a launcher. Made for one specific Xbox Series X game (the title the larp family of projects targets); it is not a general emulator for other Xbox games. It does not emulate the console CPU: it loads the game's executable on Windows and replaces the console's system and graphics libraries at run time. Main parts of the engine source in [`motor/`](motor/) (Rust workspace, GPL-3.0-or-later, built on the community *larp* family of projects; see [CREDITOS.md](CREDITOS.md); the launcher itself is distributed as a binary):

- **PE loader** (`larp-pe`, `larp-loader`): maps the game executable, applies relocations, resolves imports to our own implementations and sets up TLS.
- **HLE of console libraries** (`larp-hle`): the GDK runtime (`XGameRuntime`), console memory (`xmem`), asset streaming (the console DirectStorage API), the audio path with an XMA2 decoder (in `larp-formats`) and hooks around the game's own Bink video player.
- **Graphics** (`larp-gpu`): implements `d3d12_xs` on top of desktop **D3D12** (command lists, descriptors, root signatures, pipeline state objects, a pipeline cache), RDNA2 texture tiling/swizzle, BCPack texture decoding (with your own table), and **DXR 1.1 ray tracing** with acceleration structures built on the GPU.
- **Shader translation** (`larp-shader`): console shader containers carry GFX10 (RDNA2) code, which is translated to **DXIL** for the PC driver; some of the engine's own helper shaders are HLSL.
- **Upscaling and frame generation:** NVIDIA DLSS / DLSS frame generation / Reflex through Streamline, AMD FSR 3.1 / FSR 4 and Anti-Lag 2, Intel XeSS (new, not yet tested on an Intel card).
- **Tests:** the engine has about 2,000 unit tests (`#[test]` functions) run with `cargo test`.

Status in one line: it runs on the project's NVIDIA RTX reference PC with ray tracing; speed (CPU side) is the main open work; AMD- and Intel-specific changes still need testers with real cards. See [CHANGELOG.md](CHANGELOG.md) for what was tested where.

## Privacy

<a id="privacy"></a>

Optional "online now" counter (random id only), optional community FPS (off by default). **Game logs, with your consent** (asked at install or on first start): at the end of each game the technical log goes to the project **already cleaned**, with no user name, PC name, folders, IP, e-mail, saves, game files or BCPack table; games with a problem become a report on the project's GitHub with nothing personal, the rest only count per day; logs are deleted after 30 to 60 days; turn it off in **Settings → Launcher → Send logs**. **Report a problem** shows exactly what goes before sending, needs no GitHub account and keeps a copy on your Desktop. Updates and GitHub lookups only read public data. FAVELA **never** sends your saves. More in the [common questions](docs/FAQ.md).

## Credits and licences

- **Engine:** GPL-3.0-or-later, built from community free-software projects (credits in [CREDITOS.md](CREDITOS.md)); the source matching the installer is in [`motor/`](motor/) (commit in [`motor/LEIA-ME-FAVELA.md`](motor/LEIA-ME-FAVELA.md)).
- **NVIDIA** (Streamline, DLSS, frame generation, Reflex) and **AMD** (FidelityFX): official components under their own licences. The DLSS DLLs are downloaded from NVIDIA's official repository; AMD's FSR ships with the installer, as AMD's licence allows.
- **Manrope** font: SIL OFL 1.1.
- **0.6.26 credits (GPL-3.0), the same as 0.6.25:** zeldapkmn (reflections at Ultra), Darner, VIda and VI-Patch by ZiZc3 (camera effects), VGLALALA (samplers), aqu1nex and larp-nerr (lighting at Ultra), larpcity and skuza-oss/vodka; benchmark places: AvixWinner, kylepelham, gtadb.org and Open GTA 6 Map (CC BY 4.0). Details in [CREDITOS.md](CREDITOS.md).

## Legal notice

FAVELA **contains no file, code, art, table, key or screenshot of any game**, does no decryption and bypasses no protection. No official mark or art is used. **No affiliation, endorsement or approval** by any console maker, studio or publisher. Use only a copy you obtained legally.
