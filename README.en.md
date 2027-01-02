<p align="center"><img src="docs/img/banner-en.webp" alt="FAVELA: your own Xbox Series X game, on your Windows PC" width="100%"></p>

<p align="center"><a href="README.md">Português</a> · <b>English</b> · <a href="https://lucasmulte.github.io/FAVELA/">Site</a> · <a href="docs/FAQ.md">Common questions</a></p>

<h3 align="center">FAVELA runs your own copy of one Xbox Series X game on a PC, with ray tracing.</h3>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Download FAVELA for Windows" src="https://img.shields.io/badge/Download%20for%20Windows-free-107c10?style=for-the-badge"></a>
  <a href="https://discord.gg/cEvWbuRT9K"><img alt="Join the FAVELA Discord" src="https://img.shields.io/badge/Discord-join-5865f2?style=for-the-badge&logo=discord&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA"><img alt="Give FAVELA a star on GitHub" src="https://img.shields.io/github/stars/lucasmulte/FAVELA?style=for-the-badge&logo=github&logoColor=white&color=e8a04a&label=Star%20us"></a>
  <a href="https://ko-fi.com/favelaa"><img alt="Buy us a coffee, on Ko-fi" src="https://img.shields.io/badge/Buy%20us%20a-coffee-a34115?style=for-the-badge&logo=kofi&logoColor=white"></a>
  <a href="https://livepix.gg/playmulte"><img alt="Support with Pix (Brazil), on LivePix" src="https://img.shields.io/badge/Pix-Brazil-0f766e?style=for-the-badge&logo=pix&logoColor=white"></a>
</p>

<p align="center">
  <img alt="Version 0.7.2" src="https://img.shields.io/badge/version-0.7.2-107c10">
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
- **The native PC engine:** the game runs straight on DirectX 12, with the shaders prepared before you play. It is free software, and the source is in [`motor-nativo/`](motor-nativo/).
- **The previous engine** comes along only in reserve: the launcher uses it by itself if the new one does not open on your PC. Its source is in [`motor/`](motor/).

<p align="center"><img src="docs/img/como-funciona-en.webp" alt="Your game goes through FAVELA, which prepares it for Windows and for your graphics card, and the picture reaches your screen" width="570"></p>

<a id="technical-overview"></a>Want the technical side? See [How it works](docs/HOW-IT-WORKS.md).

<a id="requirements"></a>

## Will it run on your PC?

| Part | What you need / Tested by us? |
|---|---|
| **Windows** | 64-bit Windows 11, version 24H2 or newer<br><b>Tested by us?</b> Yes |
| **NVIDIA RTX** | Recommended. DLSS and Reflex on all of them; frame generation on RTX 40 (2x) and RTX 50 (up to 6x)<br><b>Tested by us?</b> Only the laptop RTX 5090 |
| **AMD Radeon** | FSR 4 on RX 9000, FSR 3.1 on the others<br><b>Tested by us?</b> No |
| **Intel Arc** | XeSS<br><b>Tested by us?</b> No |
| **Resizable BAR** | On, in the BIOS. Without it, the game opens with the reserve engine<br><b>Tested by us?</b> Only turned on |
| **Processor** | Recent and strong, with AVX2<br><b>Tested by us?</b> Only Intel |
| **Memory and disk** | 11 GB free for the first preparation. The minimum RAM has not been measured yet<br><b>Tested by us?</b> Only with 64 GB of RAM |

"No" means we do not have the part, not that it fails. If you try it, [tell us](https://github.com/lucasmulte/FAVELA/issues/new/choose).

<a id="install"></a>

## Install in 3 steps

1. **Download** `FAVELA-Setup` from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest) and open it. No administrator needed.
2. **Pick your game.** FAVELA looks for it by itself; if it cannot find it, you point to the folder.
3. **Press PLAY.** The first time it prepares the shaders, which takes **from half an hour to a few hours**. You can pause and go on. After that it is quick.

Windows may warn that the installer is not signed: choose *More info > Run anyway*. DLSS, the <a id="bcpack-table"></a>BCPack table and other details are in the [install guide](docs/INSTALL.md).

<a id="performance"></a>

## Performance

<!--fps-frase-->
**About 35 frames per second at 4K, with ray tracing, in a heavy scene.** These are the game's own frames, without frame generation, measured with 0.7.0. 0.7.1 and 0.7.2 have not been measured yet.<!--/fps-frase-->

<!--fps-tabela-->
| What we measured | Result |
|---|---|
| Game speed | **about 35 fps** (28.7 ms per frame) |
| In 0.6.33, in the same scene | about 25 fps (39.4 ms per frame) |
| Picture | 4K, ray tracing on, DLSS Balanced |
| Frame generation | off |
| PC | laptop with an RTX 5090 and a Core Ultra 9 290HX Plus |
| Version | the 0.7.0 native engine, in a build of 30 December 2026; the final one was not compared again, and 0.7.1 and 0.7.2 have not been measured yet |
<!--/fps-tabela-->

This is a single PC and a single scene; your result will differ. Frame generation puts more frames on the screen but does not make the game faster, so it is not counted here. See [how we measure](docs/PERFORMANCE.md), or use the launcher's **BENCHMARK** button to measure your own PC.

<a id="features"></a>

## What works

| Status | What |
|---|---|
| **Works** | Ray tracing on the card, DLSS, frame generation up to 6x, Reflex and HDR |
| **Works** | Saves, photos with F12 (in HDR too) and the frames per second on the screen (F9) |
| **Works** | F10 menu with a search, comparison photos and a drawing of your controller; a small window of mods over the game |
| **Still to be seen in the new engine** | DualSense and Xbox controllers, achievements, benchmark, voices for the subtitles and the new mods, one by one. They are there and passed only the automated tests |
| **By invitation only** | Online and co-op: in your own room or by invitation. One PC in its own room passed the test; co-op and two PCs, not tested yet |
| **With defects** | Playing without ray tracing: outdoor light comes out wrong in the previous engine; not checked in the new one yet |
| **Not tested by us** | AMD (FSR 4, FSR 3.1, Anti-Lag 2) and Intel (XeSS) cards: the code is there, we lack the card |
| **Not yet** | Portuguese dubbing: the game's voices are in English only. The subtitles can be read aloud |
| **Experimental** | DLSS 5, off by default: GeForce RTX 50 only, with an NVIDIA file that is not included |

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

**Version 0.7.2**, with the engine <!--motor-0.7.2-->FAVELA native (commit [`e7959c9`](motor-nativo/LEIA-ME-FAVELA.md)) and, in reserve, **FAVELA-50** (commit [`2d17f32`](motor/LEIA-ME-FAVELA.md))<!--/motor-->:

- **Tequila 2.0.0 and six fixes of Vodka Continued 1.1.6 Beta 2** in the native engine: crashes, picture, video memory and processor work.
- **New in F10:** fit to my PC, free the card's memory, a free camera for photos, the road felt in the DualSense, and VIPT path tracing, which is off by default.
- **We did not open it in the game before publishing**, and we have not measured this version yet. We do not promise more FPS.
- **The game is prepared again, once**, which takes from half an hour to a few hours. The launcher tells you, and the PLAY button becomes PREPARE until it is ready.
- **Trouble?** In Settings, click **Go back to the previous version**, or install [0.7.1](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.1) or [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) over it. Then send us a report.
- **Reserve engine:** the same as in 0.7.0.

In 0.7.1:

- **The fixes of Tequila 1.0.1 and 1.1.0 and the improvements of Tequila-FPS** in the native engine: picture, video memory, crashes and processor work.

<details>
<summary>What came in 0.7.0</summary>

- **A native PC engine:** the game runs straight on DirectX 12, with the shaders prepared before you play.
- **Faster in the busy city:** 28.7 ms per frame, against 39.4 ms in 0.6.33, and the worst 1% was halved. That was an earlier build of the native engine, on a single PC; the final one was not compared again.
- **The first preparation takes long**, from half an hour to a few hours, and needs about 11 GB free; then it is quick. The previous engine comes along, in reserve.
- **A new F10**, in FAVELA's own design: a search, comparison photos and the frames per second at the top.
- **My controller:** your controller in a large drawing, with what each button does.
- **A small window with 148 mods** over the game. The new mods passed the automated tests, but were not seen in the game one by one yet.
- **Photo notice** at the top of the screen, in HDR too.
- **Bringing saves** is safer with the other program open.
- **Online:** only in your own room and by invitation. **AMD and Intel:** not tested; we tested only on an NVIDIA.

</details>

<details>
<summary>What came in 0.6.33</summary>

- **Each character always in the same voice:** when the subtitles are read aloud, Jason has his, Lucia has hers, and the others share the rest. One click in the launcher downloads the four voices (about 280 MB), which speak Portuguese only. Lucia's (Dii, by TigreGotico, CC BY-NC-ND 4.0) is for personal use only, not for commercial use.
- **Reading speed fixed:** above 110%, the reading now comes very close to the speed you chose.
- **Protections against crashes and freezes:** more room and more care in the places where the game closed in a crowded city. They passed our automated tests; they have not been proven in a long session yet.
- **Automatic NVIDIA shader memory:** 2 GB, or 1 GB on a card with less than 12 GB, with your permission in Windows. It can be undone.
- **Fuller medium ray tracing:** more moving objects in reflections and shadows, in Series X mode and on cards with more than 10 GB. It uses more video memory and has not been measured yet.
- **Mods and online updated**, and fewer pauses in the F10 menu.

</details>

<details>
<summary>What came in 0.6.32</summary>

- **The game's async compute (experimental, off):** a new option for those who want to test it — environment variable `LARP_TITLE_ASYNC_COMPUTE=1`. In our test, the frame time did not change and pacing got worse: it is not a performance gain.
- **The 0.6.31 fixes are included:** the game closing by itself and the black buildings with ray tracing on Low, for those coming from 0.6.30 or earlier.

</details>

<details>
<summary>What came in 0.6.31</summary>

- **No more closing by itself mid-game:** the internal completion line was unstuck; in the 480-second test at the gas station, no freeze and no closing.
- **Black buildings with ray tracing on Low:** the fix is in this version; in-game verification is still in progress.
- **Fixes only:** nothing changes in the picture or the graphics options; the measured performance is 0.6.30's.

</details>

<details>
<summary>What came in 0.6.30</summary>

- **Faster engine:** 4.5 to 5 ms less per frame in still scenes, at 4K with everything on Ultra, measured on one PC only. With the city full, that PC still runs at 20 to 25 FPS.
- **The right controller on Home:** yours shows with its own name and drawing.

</details>

<details>
<summary>What came in 0.6.29</summary>

- **Comparison pictures** beside the options, in the launcher and in F10.
- **Your controller, drawn**, with every button clickable: DualSense, Xbox, keyboard and mouse, and others.
- **Redone screens:** Home, Performance, Saves, Achievements, Mods, Online, Builds, Requirements and Common questions.

</details>

<details>
<summary>What came in 0.6.28</summary>

**New**

- **Game sound** (the launcher's Controls tab and F10 > Controller; "Som do jogo" in Portuguese): choose which output the game plays on and how many speakers it uses (automatic, stereo, 2.1, 5.1 or 7.1).
- **F10 menu redone:** each tab now has headings by subject, an option that does nothing is greyed out and says why, and one that only counts after reopening the game says so on its own line.
- **Screen shape** (Play tab and F10 > Screen and FPS): choose between 16:9, 16:10, 21:9, 32:9, 3:2 and 4:3, with ten new sizes, such as 5120x2160, 3840x1080 and 2880x1920.
- **A voice that reads the subtitles** (Play tab and F10 > Controller), off by default: a voice reads each subtitle as it appears, in the language of the game's texts.
- **Mods tab:** the launcher can now install 180 of the catalogue's 291 mods with one click; it was 99.

**Fixed**

- **The sound no longer goes to the DualSense when you plug in the cable.**
- **Coming back from the map with NVIDIA frame generation:** generation now waits 0.3 seconds before it turns back on after the map, a pause or a loading screen.
- **Objects that could go missing:** fixed an error that could leave out everything drawn with certain materials.
- **The launcher offers the way back** if the new version does not open: after two starts in a row in which the game's window does not show up, it asks whether you want to use the previous version's engine.
- **Global illumination at Ultra is now real Ultra.**

**Experimental, off by default**

- **Processor and graphics card time cuts:** more than twenty new changes in how frames are prepared and sent, in geometry, shaders and ray tracing; **seven of them, all in the processor, already ship on**.
- **Settings by brand of card and processor (AMD, Intel and NVIDIA):** these turn on by themselves, only on the parts they are for, and were not tested on them.
- **Fixes being tested:** dark face with make-up, loose dots in the reflections on water and on the road, flashes in the hair, distant windows that flicker, and the hitch when saving.
- **Reflex wait limit** and **F9 in levels** remain as options, off by default.

</details>

**The first preparation of this version is long:** from half an hour to a few hours, once.

Everything that changed is in the [release notes](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.2) and the [changelog](CHANGELOG.md).

<a id="problems"></a>

## Something wrong?

See the [common questions](docs/FAQ.md) first. If that does not help, press **Report a problem** in the launcher: it shows everything before sending and needs no GitHub account. You can also [open a report here](https://github.com/lucasmulte/FAVELA/issues/new/choose).

Questions? [Join the Discord](https://discord.gg/cEvWbuRT9K).

<a id="privacy"></a>

## Privacy

- **Your saves are never sent** to the project.
- **Game logs** only go if you allow it, already without your name, folders, IP or e-mail. You choose during installation and can turn it off later.
- **Report a problem** only sends when you click, after showing you the content.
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
From 0.6.28 to 0.6.30: zeldapkmn, Darner, VIda, VI-Patch by ZiZc3, VGLALALA, aqu1nex, larp-nerr, larpcity and skuza-oss/vodka; for the benchmark places, AvixWinner, kylepelham, gtadb.org and Open GTA 6 Map (CC BY 4.0). New: larp-more-better and Beer; VODKA 0.9.0 and whoever made each fix brought from it; VI-Ultrawide by outcome (screen shape); Larp Universal Rain Fix by KetcappDev, with Enlil, kGierek and CUWF (rain); VISE by letilav0 (subtitles); VIctory Bogdy (settings by brand); PengVIn; Kelvaroq; and VIrage. In 0.6.33: PengVIn, Darner, VODKA and vodka-continued, Tequila, Leonida, QFV, LarpCity, LarpSandwich and champagne, larp-more-better, NEAT and Clancy; voices from Piper (Rhasspy) and from TigreGotico, published by OpenVoiceOS; ViceHook, FasterMP, AVIator and PortWatch. Since 0.7.0, the native engine: Tequila (recompdev), Tequila-FPS (Skalle-Per), Vodka Continued (ClemEsBot1), Mandy (Leonida), PengVIn, Darner, VODKA, NEAT, Clancy, Hustler AMD, kelvaroq, Suspect, Xiaohu Native, larpcity, WingVIn, XTrainerVI, ReVIctory, VilocityMod, ScriptHook VI (modpapi) and VISE (letilav0).<!--/creditos-versao-->

The source matching the installer is in [`motor-nativo/`](motor-nativo/) and, for the reserve engine, in [`motor/`](motor/), each at the commit given in its `LEIA-ME-FAVELA.md` ([native](motor-nativo/LEIA-ME-FAVELA.md), [reserve](motor/LEIA-ME-FAVELA.md)). The launcher is distributed as a binary, with its terms in the installation's `licenses` folder. The NVIDIA (DLSS, Reflex, Streamline) and AMD (FidelityFX) components are official and follow their own licences. The Manrope font uses the SIL OFL 1.1.

## Legal notice

This repository and the installer **contain no file, code, art, key or screenshot of any game**. FAVELA decrypts nothing and bypasses no protection. The BCPack table, used to open some of the textures, is not in the installer: the launcher downloads it from the releases page. We use no official mark or art, and there is **no affiliation, endorsement or approval** by any console maker, studio or publisher. Use only a copy you obtained legally. Laws vary between countries; this is not legal advice.
