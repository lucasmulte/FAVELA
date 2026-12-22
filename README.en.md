<p align="center"><img src="docs/img/banner-en.webp" alt="FAVELA: your own Xbox Series X game, on your Windows PC" width="100%"></p>

<p align="center"><a href="README.md">Português</a> · <b>English</b> · <a href="https://lucasmulte.github.io/FAVELA/">Site</a> · <a href="docs/FAQ.md">Common questions</a></p>

<h3 align="center">FAVELA runs your own copy of one Xbox Series X game on a PC, with ray tracing.</h3>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Download FAVELA for Windows" src="https://img.shields.io/badge/Download%20for%20Windows-free-107c10?style=for-the-badge"></a>
  <a href="https://discord.gg/cEvWbuRT9K"><img alt="Join the FAVELA Discord" src="https://img.shields.io/badge/Discord-join-5865f2?style=for-the-badge&logo=discord&logoColor=white"></a>
</p>

<p align="center">
  <img alt="Version 0.6.26" src="https://img.shields.io/badge/version-0.6.26-107c10">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-2d7d9a">
  <img alt="Engine licensed under GPL-3.0" src="https://img.shields.io/badge/engine-GPL--3.0-2f6fb5">
</p>

<p align="center"><a href="#requirements">Requirements</a> · <a href="#install">Install</a> · <a href="#performance">Performance</a> · <a href="#features">Features</a></p>

> [!IMPORTANT]
> **Bring your own game.** There are no game files here or in the installer: you need your own copy, obtained legally. FAVELA works with **one** specific game, decrypts nothing and has **no affiliation** with any console maker, studio or publisher.

<p align="center"><img src="docs/img/tela-inicio-en.webp" alt="The launcher's home screen, with the current save, the picture settings and the Continue button" width="100%"></p>
<p align="center"><sub>The launcher, with demo data.</sub></p>

## What it is

- **The launcher** finds your game, checks the PC, looks after saves, photos, mods and achievements, and updates itself with one click.
- **The engine** translates what the game asks of the console into Windows and DirectX 12 while it runs. It is free software, and the source is in [`motor/`](motor/).

<p align="center"><img src="docs/img/como-funciona-en.webp" alt="Your game goes through FAVELA, which translates its requests for your graphics card, and the picture reaches your screen" width="570"></p>

<a id="technical-overview"></a>Want the technical side? See [How it works](docs/HOW-IT-WORKS.md).

<a id="requirements"></a>

## Will it run on your PC?

| Part | What you need / Tested by us? |
|---|---|
| **Windows** | 64-bit Windows 11<br><b>Tested by us?</b> Yes |
| **NVIDIA RTX** | Recommended. DLSS and Reflex on all of them; frame generation on RTX 40 (2x) and RTX 50 (up to 6x)<br><b>Tested by us?</b> Only the laptop RTX 5090 |
| **AMD Radeon** | FSR 4 on RX 9000, FSR 3.1 on the others<br><b>Tested by us?</b> No |
| **Intel Arc** | XeSS<br><b>Tested by us?</b> No |
| **Processor** | Recent and strong: the game is heavier on it than on the card<br><b>Tested by us?</b> Only Intel |
| **Memory and disk** | About 10 GB free. The minimum RAM has not been measured yet<br><b>Tested by us?</b> Only with 64 GB of RAM |

"No" means we do not have the part, not that it fails. If you try it, [tell us](https://github.com/lucasmulte/FAVELA/issues/new/choose).

<a id="install"></a>

## Install in 3 steps

1. **Download** `FAVELA-Setup` from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest) and open it. No administrator needed.
2. **Pick your game.** FAVELA looks for it by itself; if it cannot find it, you point to the folder.
3. **Press PLAY.** The first time it prepares the shaders, about 10 minutes on our PC. After that the game opens much faster.

Windows may warn that the installer is not signed: choose *More info > Run anyway*. DLSS, the <a id="bcpack-table"></a>BCPack table and other details are in the [install guide](docs/INSTALL.md).

<a id="performance"></a>

## Performance

<!--fps-frase-->
**About 29 frames per second at 4K, with ray tracing, in a heavy scene.** These are the game's own frames, without frame generation.<!--/fps-frase-->

<!--fps-tabela-->
| What we measured | Result |
|---|---|
| Game speed | **about 29 fps** (34.6 ms per frame) |
| Picture | 4K, ray tracing on, DLSS Balanced |
| Frame generation | off |
| PC | laptop with an RTX 5090 and a Core Ultra 9 290HX Plus |
| Version | 0.6.26 |
<!--/fps-tabela-->

This is a single PC and a single scene; your result will differ. Frame generation puts more frames on the screen but does not make the game faster, so it is not counted here. See [how we measure](docs/PERFORMANCE.md), or use the launcher's **BENCHMARK** button to measure your own PC.

<a id="features"></a>

## What works

| Status | What |
|---|---|
| **Works** | Ray tracing on the card, DLSS, frame generation up to 6x, Reflex and HDR |
| **Works** | Saves with photo and undo, achievements, mods, photo mode and benchmark |
| **Works** | DualSense with triggers, vibration and speaker; Xbox controller; keyboard and mouse |
| **With defects** | Playing without ray tracing: outdoor light comes out wrong |
| **Not tested by us** | AMD (FSR 4, FSR 3.1, Anti-Lag 2) and Intel (XeSS) cards: the code is there, we lack the card |
| **Not yet** | Portuguese voices: only English is available |
| **Not yet** | DLSS 5: the option shows, but cannot be turned on |

The full list is in [Features](docs/FEATURES.md). <a id="known-issues"></a>Today's defects are in [Known issues](docs/KNOWN-ISSUES.md).

<p align="center"><a href="docs/img/tela-jogar-en.webp"><img src="docs/img/tela-jogar-en.webp" alt="Play tab, with the picture options" width="100%"></a><br><sub>Graphics settings</sub></p>

<details>
<summary><b>View controls, saved games and achievements</b></summary>

<p align="center"><a href="docs/img/tela-controle-en.webp"><img src="docs/img/tela-controle-en.webp" alt="Controls tab, with the DualSense sound and light" width="100%"></a><br><sub>Controls</sub></p>

<p align="center"><a href="docs/img/tela-saves-en.webp"><img src="docs/img/tela-saves-en.webp" alt="Saves tab, with the copies and restore points" width="100%"></a><br><sub>Saved games</sub></p>

<p align="center"><a href="docs/img/tela-conquistas-en.webp"><img src="docs/img/tela-conquistas-en.webp" alt="Launcher achievements page" width="100%"></a><br><sub>Achievements</sub></p>

</details>

<a id="news"></a>

## What's new

**Version 0.6.26**, with the engine <!--motor-0.6.26-->**FAVELA-42** (commit [`c3c112a`](motor/LEIA-ME-FAVELA.md))<!--/motor-->:

- **Fewer small hitches** on Intel processors: long frames fell from 49 in 3,620 to 5 in 3,716 in our test.
- **NVIDIA's dynamic frame generation** with less delay, 3 to 5 ms shorter in a test that is still incomplete.
- **Clearer benchmark**, with milliseconds per frame and a correct time left.

Everything that changed is in the [release notes](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.26) and the [changelog](CHANGELOG.md).

<a id="problems"></a>

## Something wrong?

See the [common questions](docs/FAQ.md) first. If that does not help, press **Report a problem** in the launcher: it gathers the game's log and needs no GitHub account. You can also [open a report here](https://github.com/lucasmulte/FAVELA/issues/new/choose).

Questions? [Join the Discord](https://discord.gg/cEvWbuRT9K).

<a id="privacy"></a>

## Privacy

- **Your saves are never sent** to the project.
- **Game logs** only go if you allow it, already without your name, IP or e-mail. You choose during installation and can turn it off later.
- **Report a problem** only sends when you click: what you wrote, the PC's details, the end of the game's log and the list of crashes, already filtered.
- The **"online now"** counter sends only a random number and can be turned off. **Community FPS** is off by default.

What goes and what does not, item by item: [common questions](docs/FAQ.md#does-favela-send-the-game-logs).

<a id="support"></a>

## Support the project

FAVELA is free for everyone and stays that way. If you want to help, it is optional and any amount is welcome. Support helps pay for the AI tools we use to fix bugs, improve performance and release updates. Supporters use the same FAVELA as everyone else.

<p>
  <a href="https://ko-fi.com/favelaa"><img alt="Support on Ko-fi, from any country" src="https://img.shields.io/badge/Support%20from%20any%20country-Ko--fi-a34115?style=for-the-badge&logo=kofi&logoColor=white"></a>
  <a href="https://livepix.gg/playmulte"><img alt="Support with Pix through LivePix, in Brazil" src="https://img.shields.io/badge/Pix%20(Brazil)-LivePix-0f766e?style=for-the-badge&logo=pix&logoColor=white"></a>
</p>

## Credits and licences

The engine is **GPL-3.0-or-later** and exists thanks to the community's free projects: VIctory, larp, ReLarpory, Darner, VODKA and many others. **Every name, with what each one brought, is in [CREDITOS.md](CREDITOS.md) and, for the benchmark places, in [motor/CREDITOS.md](motor/CREDITOS.md).**

<!--creditos-versao-->
In 0.6.26: zeldapkmn, Darner, VIda, VI-Patch by ZiZc3, VGLALALA, aqu1nex, larp-nerr, larpcity and skuza-oss/vodka; for the benchmark places, AvixWinner, kylepelham, gtadb.org and Open GTA 6 Map (CC BY 4.0).<!--/creditos-versao-->

The source that matches the installer is in [`motor/`](motor/), at the commit named in [`LEIA-ME-FAVELA.md`](motor/LEIA-ME-FAVELA.md). The launcher is distributed as a binary, with its terms in the installation's `licenses` folder. The NVIDIA (DLSS, Reflex, Streamline) and AMD (FidelityFX) components are official and follow their own licences. The Manrope font uses the SIL OFL 1.1.

## Legal notice

This repository and the installer **contain no file, code, art, key or screenshot of any game**. FAVELA decrypts nothing and bypasses no protection. The BCPack table, used to open some of the textures, is not in the installer: the launcher downloads it from the releases page. We use no official mark or art, and there is **no affiliation, endorsement or approval** by any console maker, studio or publisher. Use only a copy you obtained legally. Laws vary between countries; this is not legal advice.
