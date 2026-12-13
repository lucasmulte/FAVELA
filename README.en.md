<p align="center">
  <img src="docs/img/banner.png" alt="FAVELA: Xbox Series X emulation for PC" width="100%">
</p>

<p align="center">
  <img alt="NVIDIA RTX recommended" src="https://img.shields.io/badge/NVIDIA%20RTX-recommended-b184f5">
  <img alt="AMD Radeon supported" src="https://img.shields.io/badge/AMD%20Radeon-supported-e0607e">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-4fb3a9">
  <img alt="Bring your own game" src="https://img.shields.io/badge/bring%20your%20own-game-f0a060">
  <img alt="License GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue">
  <img alt="Version 0.6.11" src="https://img.shields.io/badge/version-0.6.11-107c10">
</p>

<p align="center"><a href="README.md">Português</a> · <b>English</b> · <a href="#install">Install</a> · <a href="#features">Features</a> · <a href="#performance">Performance</a> · <a href="#privacy">Privacy</a> · <a href="CREDITOS.md">Credits</a></p>

<h3 align="center">FAVELA runs YOUR OWN copy of an Xbox Series X game on a Windows 11 PC — with ray tracing, DLSS and frame generation.</h3>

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
| **Graphics** | **NVIDIA RTX recommended** (DLSS, frame generation up to 6x on RTX 50, Reflex). **AMD Radeon works too** (FSR 4 on RX 9000, FSR 3.1 on others, Anti-Lag 2) |
| **CPU** | a recent, strong CPU (the game weighs more on the CPU than on the card) |
| **Memory** | 64 GB RAM recommended |
| **Disk** | about 10 GB for the prepared graphics data |
| **.NET** | .NET 10 Desktop Runtime |
| **The game** | **your own copy**, obtained legally |
| **BCPack table** | your own BCPack table. It is **not included** and FAVELA **never downloads it**; without it some ground and map textures render black. The launcher puts **your** file in the right place: see [How to install your BCPack table](#bcpack-table) |
| **Controller** | DualSense (USB or Bluetooth), Xbox controller, or keyboard and mouse |

## Install

<a id="install"></a>

1. **Download** `FAVELA-Setup-<version>.exe` from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest) (optionally check its SHA-256 against `SHA256SUMS.txt`). Windows may warn because the installer is not signed: *More info > Run anyway*.
2. **Install** (no administrator needed).
3. **Pick your game** (FAVELA looks for it by itself on first start).
4. **Install your BCPack table** with the launcher's **Choose my BCPack file…** button (see [How to install your BCPack table](#bcpack-table)).
5. **DLSS / FSR:** in the **DLSS** tab, download the official libraries (NVIDIA or AMD), signature-checked.
6. Choose a **preset** (Xbox 360, Minimum · Xbox One, Low, Medium, High or Ultra) and press **PLAY**.

**Updates:** when a new version comes out, the launcher tells you and updates with **one click**.

On first start a small screen **prepares the shaders** for a few minutes (about 10 on the project's reference PC the first time, covering both of the game's shader batches); later starts are much faster.

**Version 0.6.11:** launcher 0.6.11 and engine FAVELA-28: −1.6 ms a frame measured in game (copies on the copy queue), full opening (the screen covers both shader batches), trees fixed, phone calls on the DualSense speaker and the preset's detail distance kept. See the [release notes](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.11) and the [CHANGELOG](CHANGELOG.md).

### How to install your BCPack table

<a id="bcpack-table"></a>

The BCPack table is **not included** and FAVELA **never downloads it**: each person uses **their own** `bcpack-tables.bin` file.

1. When the table is missing, the launcher shows *Your BCPack table is missing* above the **PLAY** button (the first time it finds the game, it also asks).
2. Click **Choose my BCPack file…** and pick your file, or **drag the file** onto the warning.
3. The launcher checks the file (the size and format the engine reads) and **copies YOUR file** to `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin`, creating the folder. Your original file stays where it was.
4. **BCPack table installed.** appears and the warning goes away. If the file does not fit (empty, wrong size or wrong content), the launcher says why and copies nothing. If another valid table is already installed, it asks before replacing it.

To do it by hand instead: create the folder `%LOCALAPPDATA%\FAVELA\bcpack\` and copy your file into it named `bcpack-tables.bin`.

## Features

<a id="features"></a>

- **Ray tracing on the RT Cores**; **DLSS** (Quality, DLAA and more), **frame generation 2x–6x** (5x/6x on RTX 50), **dynamic (NVIDIA)** and **dynamic (FAVELA)** with an FPS target, **Reflex**.
- **AMD:** **FSR 4** (RX 9000) and **FSR 3.1** with frame generation, **Anti-Lag 2**.
- **HDR**, **full screen**, borderless or windowed; **presets** Xbox 360 and Minimum · Xbox One (for weak PCs), Low/Medium/High/Ultra with the **Series X** or **Series S** look; crowd and traffic density.
- **Mechanics** (F10): first person, field of view, vehicle camera auto-center and no cinema bars, all off by default; **Native** without AI (the game's TAA at 100%) apart from DLAA; **Reflex 2** experimental.
- **Controls:** DualSense with adaptive triggers, light bar, HD haptics and speaker (USB and Bluetooth); button prompts that **switch by themselves** between PlayStation, Xbox and keyboard; PC-style keyboard and mouse.
- **F10 menu** (or **△ + ↑** on the pad): engine options and **story-mode mods**, with favourites.
- **Saves with photo and percentage**, restore points and **Undo**; saves protected against crashes mid-save; **photo mode** gallery; achievements; file mods; a safe **Exit game** in the game's own menu.

## Performance

<a id="performance"></a>

On the test PC (RTX 5090 Laptop), 4K with DLSS: about **30 fps** of game frames without ray tracing and about **25 fps** with it — **60 fps or more on screen** with frame generation. The game is CPU-heavy; every engine release improves it. Use **dynamic (NVIDIA)** frame generation: it is the lightest mode for the CPU.

## Privacy

<a id="privacy"></a>

Optional "online now" counter (random id only), optional community FPS (off by default), crash report **only on your click** (shown in full first, no saves, your name replaced by `<user>`). Updates and GitHub lookups only read public data. FAVELA **never** sends your saves.

## Credits and licences

- **Engine:** GPL-3.0-or-later, built from community free-software projects (credits in [CREDITOS.md](CREDITOS.md)); the source matching the installer is in [`motor/`](motor/) (commit in [`motor/LEIA-ME-FAVELA.md`](motor/LEIA-ME-FAVELA.md)).
- **NVIDIA** (Streamline, DLSS, frame generation, Reflex) and **AMD** (FidelityFX): official components under their own licences, downloaded from the official repositories.
- **Manrope** font: SIL OFL 1.1.

## Legal notice

FAVELA **contains no file, code, art, table, key or screenshot of any game**, does no decryption and bypasses no protection. No official mark or art is used. **No affiliation, endorsement or approval** by any console maker, studio or publisher. Use only a copy you obtained legally.
