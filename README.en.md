<p align="center">
  <img src="docs/img/banner.png" alt="FAVELA: Xbox Series X emulation, NVIDIA-focused" width="100%">
</p>

<p align="center">
  <img alt="NVIDIA RTX recommended" src="https://img.shields.io/badge/NVIDIA%20RTX-recommended-b184f5">
  <img alt="Tested on RTX 5090 Laptop" src="https://img.shields.io/badge/tested-RTX%205090%20Laptop-e0607e">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-4fb3a9">
  <img alt="Bring your own game" src="https://img.shields.io/badge/bring%20your%20own-game-f0a060">
  <img alt="License GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue">
  <img alt="Experimental" src="https://img.shields.io/badge/status-experimental-orange">
</p>

<p align="center"><a href="README.md">Português</a> · <b>English</b> · <a href="#install">Install</a> · <a href="#features">Features</a> · <a href="#problems">Common problems</a> · <a href="#privacy">Privacy</a> · <a href="CREDITOS.md">Credits</a></p>

<h3 align="center">FAVELA tries to run YOUR OWN copy of an Xbox Series X game on a Windows 11 PC with an NVIDIA RTX card.</h3>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Download FAVELA" src="https://img.shields.io/badge/%E2%AC%87%20Download-FAVELA%20for%20Windows-107c10?style=for-the-badge"></a>
</p>

> **There are no game files here, nor in the installer.** You need **your own copy**, obtained legally. FAVELA does no decryption, bypasses no protection, and is **not affiliated** with any console maker, studio or publisher.

> **Experimental.** It runs on the test PC, but speed depends a lot on the scene and the card, and the goal of 30 frames per second with ray tracing at native resolution is **not guaranteed yet**. The numbers that exist come from **one PC** (RTX 5090 Laptop).

---

## What it is

FAVELA has two parts:

- **The FAVELA engine** (`favela-motor.exe`): the compatibility layer that translates, while the game runs, what it asks of the console into Windows and DirectX 12. It is a **GPL-3.0** fork of community projects ([credits](CREDITOS.md)). Its source code is in this repository: [`motor/`](motor/).
- **The launcher** (`FAVELA.exe`): picks your game, checks your PC, prepares everything, looks after saves, builds and achievements, and starts the game with the right options.

<p align="center"><img src="docs/img/how-it-works.png" alt="How it works: your game, FAVELA, the NVIDIA GPU, your screen" width="100%"></p>

<p align="center">
  <a href="docs/img/lancador-inicio.jpg"><img src="docs/img/lancador-inicio.jpg" width="32%"></a>
  <a href="docs/img/lancador-preparo.png"><img src="docs/img/lancador-preparo.png" width="32%"></a>
  <a href="docs/img/lancador-builds.jpg"><img src="docs/img/lancador-builds.jpg" width="32%"></a>
</p>

## Requirements

| | |
|---|---|
| **Windows** | Windows 11, 64-bit |
| **Graphics card** | NVIDIA **RTX** (ray tracing and DLSS). Tested **only** on an RTX 5090 Laptop (24 GB). The launcher has a *Requirements* screen that compares your PC with estimated minimum and maximum profiles |
| **Memory** | 64 GB of RAM recommended |
| **Disk** | about 10 GB for the prepared graphics data |
| **.NET** | .NET 10 Desktop Runtime (the installer warns you and opens Microsoft's official page if it is missing) |
| **The game** | **your own copy**, obtained legally. FAVELA never copies or changes it |
| **BCPack table** | every person needs their own BCPack table. It is **not** shipped with FAVELA, and without it some textures render black. Put your file at `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin` |
| **Controller** | recommended; keyboard and mouse work as an option |

## Install

<a id="install"></a>

| | | | |
|:-:|:-:|:-:|:-:|
| <img src="docs/img/passo1-baixar-en.png" alt="1. Download the installer"> | <img src="docs/img/passo2-instalar-en.png" alt="2. Install FAVELA"> | <img src="docs/img/passo3-jogo-en.png" alt="3. Choose YOUR game"> | <img src="docs/img/passo4-jogar-en.png" alt="4. Prepare once, then play"> |

1. **Download** `FAVELA-Setup-<version>.exe` from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest) and check its SHA-256 against the `SHA256SUMS.txt` on the same page. Windows may warn because the installer is not code-signed: choose *More info > Run anyway*.
2. **Install.** No administrator rights needed. If Windows asks for the .NET 10 Desktop Runtime, get it from Microsoft.
3. **Choose your game.** On first start FAVELA searches the PC for the game by itself (with a search screen); if it finds nothing, or you prefer, use **Choose the folder myself** and point to the game of **your** copy.
4. **Put your BCPack table** in `%LOCALAPPDATA%\FAVELA\bcpack\` (see [Requirements](#requirements)).
5. **DLSS and frame generation:** in the Play tab, use **Update DLSS**. The installer does not carry NVIDIA's DLLs; the button queries only NVIDIA's official GitHub repositories, downloads after your click and checks each file's signature.
6. Click **PLAY**.

### First start

The first time, a small screen **prepares the shaders** (the game's graphics programs), and it takes **25 to 30 minutes** on a PC like the test one. Leave the PC alone: the game window opens by itself when it ends. Next times, PLAY opens right away. If you change engine, card or driver, part of it may be redone.

## Features

<a id="features"></a>

- **New engine (LARP family).** Translates the game in real time to DirectX 12 and prepares shaders once, keeping them for next time.
- **Ray tracing on the card's RT Cores**, on or off, with **Series X** and **Series S** profiles.
- **NVIDIA DLSS, DLAA, frame generation and Reflex**, through the official libraries. **Update DLSS** downloads straight from NVIDIA, checks the signature and shows which repository and version it came from. The "DLSS 5" line only says *available* when NVIDIA publishes something official.
- **In-game menu (F10)** with the same options as the Play tab, and a **mods menu**.
- **Achievements:** their own tab, with partial progress and an in-game notice.
- **Saves with picture and percentage.** The Saves page shows *Your game now* (mission, % completed, when it was saved) and a timeline of **points to go back to**, with no version numbers and no repeated copies. Before going back to any point FAVELA keeps your current game, and you can **Undo**. Anything technical is folded into *Advanced*.
- **Builds:** one list with filters (All, Recommended, New, Downloaded, NVIDIA, AMD), automatic GitHub search, a **NEW** badge and clear buttons (Download, Activate, Back to FAVELA, Remove). The SHA-256 is shown before the first use and **nothing is downloaded or run without your click**. Each build has its own save folder.

<p align="center">
  <img src="docs/img/lancador-saves.png" alt="The launcher's Saves page (demonstration data, in Portuguese)" width="48%">
  <img src="docs/img/lancador-builds.png" alt="The launcher's Builds tab (demonstration data, in Portuguese)" width="48%">
</p>
<p align="center"><sub>Launcher screens with demonstration data (the launcher is also available in English).</sub></p>

## Status

| | What | Notes |
|:-:|---|---|
| ✅ | Launcher, installer, saves, builds, achievements | In use on the test PC |
| ✅ | Parallel shader preparation | 25 to 30 minutes the first time |
| 🟡 | DLSS, DLAA, frame generation, Reflex | Integrated; picture quality in play not always checked |
| 🔴 | Speed | The goal is 30 fps with native ray tracing and it is **not guaranteed yet** |
| 🔴 | Picture | Known picture problems in some scenes |
| 🟡 | AMD and Intel | Untested. The focus is NVIDIA |

All numbers come from **one** PC. See `CHANGELOG.md` for what changed.

## Common problems

<a id="problems"></a>

- **Some textures are black.** Your BCPack table is missing. See [Requirements](#requirements).
- **PLAY refuses, or the engine closes right away.** The launcher runs a check first and explains; make sure Visual C++ 2015-2022 x64 is current (version 14.40 or newer) and the graphics driver is recent.
- **"No DirectX 12" / "no enhanced barriers".** The card or driver does not offer what the engine needs: update the NVIDIA driver.
- **"The engine does not recognise this game".** The executable is not version 1.0.2.1 of the game: pick the right folder.
- **Saves "disappeared".** Open the **Saves** tab: it shows your game now, the points to go back to, and warns when FAVELA was opened from inside another program (Windows then keeps the data in a separate folder). Always open it from the FAVELA shortcut.
- **I want to ask or report an error.** See [Report a problem](#report).

### Report a problem

<a id="report"></a>

In the launcher, **Report a problem** builds a report with your PC's details and the warning lines from the log, replaces your user name in paths with `<usuario>` and **shows you everything before anything is sent**. You can **Collect report** (a .zip in Documents) or, if you want, **Send report** (see [Privacy](#privacy)). Then open an [issue](https://github.com/lucasmulte/FAVELA/issues/new/choose) and paste the text or the receipt code.

## Privacy

<a id="privacy"></a>

- **"Online now" counter** (optional): the launcher can tell a public counter that a launcher is open. Only a random identifier of each opening goes, never stored on the PC. It can be turned off in Settings.
- **Community fps** (optional, **off by default**): if you turn on *Share my fps*, after a game the launcher sends only: the build name, console (X or S), ray tracing on or off, picture mode, average and 1% low frame rate and the card's **family** (for example "RTX 50"). No name, IP, exact model or PC data.
- **Crash report** (optional, **only with your click**): after a crash, **Send report** shows **exactly** what would go (the last lines of the game's log, `crashes.log`, the engine's error line, versions and a summary of card, driver, RAM and Windows), with your user name replaced by `<usuario>`, no save and no settings file, at most 512 KB. Nothing is sent without the click, and you get a **receipt code**. The server does not keep your IP and deletes the report after 60 days.
- **GitHub lookups** (Builds and Update DLSS): they only read public information; nothing is downloaded without your click.
- FAVELA **never** sends your saves.

## Credits and licenses

The engine is a **GPL-3.0** fork that comes from a chain of community projects, each credited in [CREDITOS.md](CREDITOS.md): **VIctory** (Marvisak and contributors), **larpcity/larp**, **iceboerg00/larp-amd**, **benni2250/ReLarpory**, **tyr0nsur/Darner**, **ReTerryDavis/ReVIctory**, among others.

- **Engine:** GPL-3.0-or-later. The source matching the installer's binary is in [`motor/`](motor/), at the commit given in [`motor/LEIA-ME-FAVELA.md`](motor/LEIA-ME-FAVELA.md).
- **Launcher:** shipped as a binary with the engine; its terms are in `licenses\` inside the installation.
- **NVIDIA** (Streamline, DLSS, frame generation, Reflex): NVIDIA components under their own license. The installer carries only the `sl.*` DLLs (Streamline); the `nvngx_*` ones are downloaded by you, from NVIDIA, with the *Update DLSS* button.
- **Manrope** (font): SIL OFL 1.1.

## Legal notice

FAVELA **contains no file, code, art, table, key or screenshot of any game**, does no decryption and circumvents no protection. No official brand or art is used. There is **no affiliation, support or approval** from any console maker, studio or publisher. Use only a copy you obtained legally. Laws differ between countries; this is not legal advice.
