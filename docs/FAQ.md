# Common questions

*[Versão em português](PERGUNTAS-COMUNS.md)*

Short answers to what comes up most, checked for version 0.7.0 (0.7.1 and 0.7.2 changed only the native engine). If your question is not here, see [How to report a problem](#how-to-report-a-problem).

- [Will it run on my PC?](#will-it-run-on-my-pc)
- [The game does not open](#the-game-does-not-open)
- [The first time, there is a black screen or a small window that takes long](#the-first-time-there-is-a-black-screen-or-a-small-window-that-takes-long)
- ["Your BCPack table is missing"](#your-bcpack-table-is-missing)
- [The game is slow. What do I change?](#the-game-is-slow-what-do-i-change)
- [I have an AMD card. Does it work?](#i-have-an-amd-card-does-it-work)
- [I have an Intel (Arc) card. Does it work?](#i-have-an-intel-arc-card-does-it-work)
- [Series S: why does DLAA only go up to 1440p, and why is Native blocked?](#series-s-why-does-dlaa-only-go-up-to-1440p-and-why-is-native-blocked)
- [Without ray tracing the picture turns yellowish](#without-ray-tracing-the-picture-turns-yellowish)
- [Frame generation: I see an outline around the character](#frame-generation-i-see-an-outline-around-the-character)
- [DualSense](#dualsense)
- [The game crashed with "card removed" (0x887A0005)](#the-game-crashed-with-card-removed-0x887a0005)
- [The game closed because it ran out of memory](#the-game-closed-because-it-ran-out-of-memory)
- [Overlay programs (RTSS, Afterburner)](#overlay-programs-rtss-afterburner)
- [The game does not close, or it froze](#the-game-does-not-close-or-it-froze)
- [Where are my saves? Can I lose them?](#where-are-my-saves-can-i-lose-them)
- [How do I update? What if the new version is worse?](#how-do-i-update-what-if-the-new-version-is-worse)
- [Is there Portuguese voice?](#is-there-portuguese-voice)
- [Does FAVELA send the game logs?](#does-favela-send-the-game-logs)
- [How to report a problem](#how-to-report-a-problem)

---

## Will it run on my PC?

<!-- id: meu-pc | busca: requirements minimum fps performance laptop ram weak pc -->

We measured only **one PC**, so we cannot promise anything for the others.

- **What we measured:** <!--fps-curta-->About 35 fps of game frames at 4K with ray tracing, DLSS Balanced, in a heavy scene, without frame generation. Measured on 30 December 2026 on a laptop with an RTX 5090, with a build of the 0.7.0 native engine. 0.7.1 and 0.7.2 have not been measured yet.<!--/fps-curta--> That laptop has the 24 GB RTX 5090 Laptop, the Core Ultra 9 290HX Plus and 64 GB of RAM. Other PCs were not measured.
- **What is required:** 64-bit Windows 11 and a graphics card with DirectX 12 and "enhanced barriers" (a driver feature). Without them, the game does not open.
- **What the native engine also uses:** Resizable BAR turned on in the BIOS, mesh shaders, Windows 11 24H2 and a processor with AVX2. If something is missing, the launcher says why and the game opens with the previous engine, which comes along in reserve.
- **Weaker PCs, AMD and Intel cards:** not tested. The game is heavy on the processor.

The launcher's **Requirements** button compares your PC with ours and with a minimum we estimated, not measured yet. To really measure it, use the **Benchmark**: it runs on your PC, with your settings.

## The game does not open

<!-- id: nao-abre | busca: does not start closes dll visual c++ version 1.0.2.1 directx antivirus net -->

The launcher says why when it knows. The most common reasons:

- **"The engine does not recognise this game":** your copy is not version **1.0.2.1**, or the wrong folder was chosen. Check the **Play** tab.
- **"A DLL is missing":** install **Visual C++ 2015-2022 x64** from Microsoft's official page.
- **"The card offers no DirectX 12" or "enhanced barriers":** update the graphics driver. Very old cards do not have this feature.
- **The game opened with the reserve engine:** the launcher shows the reason. The most common are Resizable BAR turned off in the BIOS or an old driver. Once it is fixed, click **Check again**.
- **The launcher does not open:** it needs the **.NET 10 Desktop Runtime**; the installer tells you when it is missing.
- **Windows warns it does not know the program:** the installer is not signed. Download it only from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest), check the SHA-256 and choose *More info → Run anyway*.

If none of this helps, use [Report a problem](#how-to-report-a-problem).

## The first time, there is a black screen or a small window that takes long

<!-- id: primeira-vez | busca: shader preparing slow loading black screen -->

**This is normal.** The first time, FAVELA prepares the *shaders*: the programs your graphics card uses to draw the game. The launcher's preparation screen shows how far it is.

- It takes **from half an hour to a few hours**, depending on your PC, and needs about **11 GB** free. Slower processors take longer. On our PC it took about 29 minutes.
- It happens **only once**. From the second time on, the game opens in **seconds**.
- If you change your graphics card or update its driver, the preparation may run again.
- You can **pause** and **go on** whenever you like, even another day: what is ready is not lost. It starts from the **Prepare** button, in the **Play** tab.
- If the count does not move for over an hour, see [How to report a problem](#how-to-report-a-problem).

## "Your BCPack table is missing"

<!-- id: bcpack | busca: black ground black map texture -->

**What it is:** the game keeps some of its textures in a compressed format called *BCPack*. Opening those textures needs a table file (`bcpack-tables.bin`). Without it, **some ground and map textures turn black**. The rest of the game works.

**The installer does not include this table.** Since 0.6.18 the launcher downloads it from FAVELA's releases page on GitHub (today, the v0.6.17 attachment) and installs it only if it is exactly 77,982 bytes with the known SHA-256; a different file is refused. If the download fails (for example, without internet), you can point to your own file:

**How to point the launcher to your table:**

1. On the home screen, above the **PLAY** button, you see the warning *Your BCPack table is missing*.
2. Click **Choose my BCPack file…** and pick your file. Or **drag the file** onto the warning.
3. The launcher checks the file and copies it to the right place. Your original file stays where it was.
4. You see **BCPack table installed** and the warning goes away.

If the file does not fit (empty, wrong size or wrong content), the launcher says why and copies nothing.

## The game is slow. What do I change?

<!-- id: lento | busca: low fps stutter performance frames -->

1. In the **Play** tab, pick a lighter **preset**, or use **Set up for my PC**.
2. Turn on **DLSS** (NVIDIA), **FSR** (AMD) or **XeSS** (Intel) in a mode such as *Balanced* or *Performance*.
3. See in the launcher whether the game opened with the **reserve engine**. If it did, it says what your PC lacks to use the native one.
4. Close other heavy programs. On a laptop, play **plugged in**.
5. **Frame generation** makes the picture smoother, but does not make the game respond faster.

The game asks a lot of the processor and of the card: change one thing at a time and compare. Turning ray tracing off may also give no more frames in the Series S and Xbox 360 profiles.

Press **F9** in the game to see frames per second, or run the **Benchmark** before and after a change.

## I have an AMD card. Does it work?

<!-- id: amd | busca: radeon fsr anti-lag rx -->

**We do not know yet: we have not tested it.** FAVELA includes support for AMD Radeon cards with DirectX 12, but the project only has an NVIDIA card to test with. If you try it, [tell us how it went](#how-to-report-a-problem).

**What is included for AMD:**

- AMD's **FSR**, which **comes with the installer** (from version 0.6.12). You do not need to download anything to start. To update it, use the **DLSS** tab, on the FSR card.
- **FSR 4** on **RX 9000** cards and **FSR 3.1** on the others.
- **FSR frame generation** (one extra frame for each game frame, "2x").
- **Anti-Lag 2**, which cuts the delay between the controller and the screen.

**What is NVIDIA only (not shown on AMD):**

- DLSS and DLAA.
- NVIDIA frame generation (3x to 6x and the *Dynamic (NVIDIA)* mode).
- Reflex.

**Ray tracing on AMD:** it depends on the card and the driver. The project was tested on an NVIDIA card; on AMD, speed and picture may vary. If something goes wrong, please [report it](#how-to-report-a-problem): it helps a lot.

## I have an Intel (Arc) card. Does it work?

<!-- id: intel | busca: arc xess intel -->

**We do not know yet: we have not tested it.** Intel's **XeSS** is included (you install it in the **DLSS** tab, under *Engine components*), but no part of FAVELA was tested on an Intel card. The card needs DirectX 12 with "enhanced barriers"; without them, the game says so and does not open.

If you try it, [tell us how it went](#how-to-report-a-problem). This also applies to graphics built into the processor, which is usually weak for this game.

## Series S: why does DLAA only go up to 1440p, and why is Native blocked?

<!-- id: series-s | busca: resolution dlaa native -->

In the launcher you choose whether the game runs as **Series X** or as **Series S**. Series S mode is lighter, good for weaker PCs.

- **Native blocked:** the game's Series S version was made to draw a smaller picture and then scale it up. When asked to draw at the full screen size, **the game itself does not accept it**. That is why the launcher does not let you pick **Native** (nor FSR Native AA) on the Series S: the picture would come out wrong.
- **DLAA up to 1440p:** on the Series S, the only mode that draws at the screen size is **DLAA** (NVIDIA cards). It works with an output **up to 1440p**: pick **720p, 936p, 1080p or 1440p** in *Resolution*.
- Want full size at 4K? Use **Series X** mode.

## Without ray tracing the picture turns yellowish

<!-- id: sem-rt | busca: rt off yellow bright roof puddle light -->

It is a **known issue**: without ray tracing, outdoors, the picture can turn yellowish and too bright under roofs, and puddles reflect little sky. It is not fixed yet.

What to do: play **with ray tracing** if your card can handle it. In the Series S and Xbox 360 profiles, turning ray tracing off may not even give more frames.

## Frame generation: I see an outline around the character

<!-- id: contorno | busca: halo ghost trail fg -->

Frame generation makes extra frames between the game's frames, so the picture looks smoother.

- **Known issue:** with NVIDIA frame generation, a **thin outline or trail around the character** (the "halo") sometimes shows up. We are working on it.
- **If the outline bothers you:** use **fixed 2x**, the mode where we saw the fewest defects, or turn frame generation off.
- **If it does not:** **Dynamic (NVIDIA)** is the lightest mode for the processor.
- Frame generation adds a little controller delay. **Reflex** (NVIDIA) or **Anti-Lag 2** (AMD) help reduce it.

## DualSense

<!-- id: dualsense | busca: ps5 controller trigger rumble speaker bluetooth -->

The PS5 controller works **over USB cable and over Bluetooth**, with:

- **Adaptive triggers** (the weight of the brake, the resistance of a weapon);
- The controller's **light** in the game's colours;
- **HD vibration**;
- The controller's **speaker** (the police radio and the game's phone calls);
- PlayStation button icons in the game's hints. They switch by themselves if you pick up an Xbox controller or the keyboard.

**Did the game's sound vanish when you plugged the cable in?** Over the cable, the controller becomes a Windows sound output. In **Windows Settings → System → Sound**, do not leave the DualSense as the default output.

Buttons, sound, light, triggers and vibration are set in the launcher's **Controls** tab.

If the controller does not respond: close the game, connect the controller again and open the game once more. If it still fails, [report it](#how-to-report-a-problem).

## The game crashed with "card removed" (0x887A0005)

<!-- id: placa-removida | busca: crash closed device removed hung driver tdr 0x887A0006 -->

This code means the **graphics driver took the card away from the game**. Try this, in this order:

1. **NVIDIA's shader memory is at the default 512 MB.** FAVELA needs more and, since 0.6.33, raises it by itself, with your permission in Windows. If you refused, open **Settings → Prepare the PC**, keep **NVIDIA shader memory at 2 GB** ticked and click **Apply**. Windows asks for administrator permission once. It applies **to FAVELA only**.
2. **Overlay programs** (RTSS, MSI Afterburner): see the question below.
3. **An overclocked or undervolted card:** go back to factory clocks.
4. **An old driver:** update the card's driver.

The **Prepare the PC** screen also offers Windows **Developer Mode**, a Windows-managed **paging file** (when memory for the game is short) and **hardware-accelerated GPU scheduling**. It shows each setting with a ticked box, says what it does and whether it changes only FAVELA or Windows. Nothing changes until you click **Apply**, and **Undo** puts everything back.

The code **0x887A0006** ("the card hung") is similar: one of the card's jobs took too long and Windows restarted it. The same steps apply.

If it crashes again, [send the report](#how-to-report-a-problem). There are still crashes of this kind we cannot explain, and the report helps find the cause.

## The game closed because it ran out of memory

<!-- id: memoria | busca: ram paging file commit 16 gb -->

The game uses RAM plus Windows' **paging file** (disk space that helps the RAM). The launcher warns when less than **20 GB** is free counting both.

- Close your browser and other programs before playing.
- In **Settings → Prepare the PC**, tick **Paging file managed by Windows** and click **Apply**.
- Leave free space on the Windows disk, so that file can grow.

Our test PC has 64 GB of RAM. We have not measured the minimum.

## Overlay programs (RTSS, Afterburner)

<!-- id: sobreposicao | busca: overlay msi -->

**RivaTuner Statistics Server (RTSS)**, **MSI Afterburner** and similar programs hook into the game to draw numbers on screen, or change the card's clocks. With FAVELA, they are a common cause of **the game crashing**.

- Before playing, if one is open, the launcher shows a warning with **Close and play**. The launcher only closes these programs when you click.
- **In MSI Afterburner**, before closing: click **Reset** and turn off **apply overclocking at system startup**. Closing the program does not reset the clocks if the profile was applied when Windows started.
- If the launcher cannot close one of them, close it from its icon near the clock.

## The game does not close, or it froze

<!-- id: nao-fecha | busca: froze stuck alt f4 task manager -->

- To close the game at any time, press **Alt+F4**.
- If the game does not respond to Alt+F4: press **Ctrl+Shift+Esc** to open Task Manager, find **favela-jogo** (or **favela-motor**, if the game opened with the reserve engine) and click **End task**.
- What the game had already saved stays saved. The launcher also backs up your saves when the game closes (**Saves** tab).
- The game leaves a **log** (a text file with what happened). After a freeze, use **Report a problem** in the launcher: it gathers that log for you. See [How to report a problem](#how-to-report-a-problem).

## Where are my saves? Can I lose them?

<!-- id: saves | busca: save progress backup lose undo vodka import -->

Your saves are on your PC, in FAVELA's data folder. The **Saves** tab shows each one, with a picture and percentage.

- The launcher makes a **backup** when the game closes and before updating.
- You can **go back** to an earlier point and **undo** it.
- **Bring from another program** copies the save of other projects of the same family. The original is not touched.
- Single, Multiplayer and Co-op have separate saves.

Even so, keep a copy of anything important somewhere else.

## How do I update? What if the new version is worse?

<!-- id: atualizar | busca: update new version go back previous installer -->

When a new version comes out, the launcher tells you. Click **Update now**: it backs up your saves, downloads the installer and checks the file before opening it. Saves, settings and mods stay as they are.

If it gets worse, use **Go back to the previous version** in the launcher and [tell us what happened](#how-to-report-a-problem).

After an update, the game may have to be prepared again before it opens. The launcher says so. It was so in 0.7.0, with the new engine, and it is so again in 0.7.1 and in 0.7.2: once, from half an hour to a few hours. Going back to the previous version also asks for another preparation.

## Is there Portuguese voice?

<!-- id: voz | busca: dubbing audio language subtitles ai -->

**No.** The game's voices are in English only; text and subtitles come in other languages. **AI voice** shows in the launcher but is locked: in tests, it did not work in the cutscenes yet.

What already works is **Read the subtitles aloud**, on the **Play** tab: a voice on your PC reads each subtitle, and one click downloads four local AI voices, which speak Portuguese only. Each character always has the same one. Lucia's (Dii, by TigreGotico, CC BY-NC-ND 4.0) is for personal use only, not for commercial use.

## Does FAVELA send the game logs?

<!-- id: registros | busca: privacy log anonymous turn off -->

**Only if you allow it.** The installer asks, with two choices and none preselected. If you accept, at the end of each game the launcher sends the **log** (a text file with what the game did) to the project, after a filter takes out what identifies you.

- **Sent:** graphics card, driver, processor, memory, free disk space, the Windows version and a few of its settings (Developer Mode, GPU scheduling, shader memory), the versions of FAVELA, the engine and the libraries, overlay programs open, the picture options, the time the game started, the code it closed with and the game's technical log. If the game has crashed before, the end of the list of crashes goes too.
- **Not sent:** your name, the PC's name, your folders, IP, e-mail, saves, game files or the BCPack table. The filter removes or replaces them before anything leaves your PC. No filter is perfect: if you want to be certain, leave it off and use **Report a problem**, which shows the text first.
- **Where it goes:** to the project's service, on Cloudflare. As with any website, Cloudflare sees your internet address at the moment of sending; FAVELA's service does not store it. Only the people who run the project read the logs. Today they are not published.
- **For how long:** normal games, 30 days; games with a problem and your own reports, 60 days. Then the service deletes them. The project may keep a copy to study a defect.
- **Without internet:** they are kept on your PC for up to 14 days and go when possible.
- **To turn it off:** in the launcher, **Settings → Launcher**, untick **Send logs**. The ones still waiting on your PC are deleted right away.

## How to report a problem

<!-- id: reportar | busca: bug error problem report code -->

If the game crashed and you left **Send logs** on, the game's log already goes by itself. To tell what happened, or for a problem that does not crash the game:

1. In the launcher, click **Report a problem** (at the top of the window).
2. If it is an error FAVELA already knows, the window says what to try first.
3. In *What happened?*, pick the closest one (the game crashed, does not open, is slow…) and, if you like, tell what you did and what you saw. The game's log **goes with it already**: open *See everything that goes with it* to read, change and delete it.
4. Click **Send the report**. No GitHub account needed.

**How to know it arrived:** you see **It arrived**, with a code (for example, `K7QM-4TXD`). Keep the code if you are talking to someone from the project. If you see **It is waiting**, there was no connection or this hour's limit was reached: the report goes by itself the next time you open the launcher. The window lists this PC's latest reports.

**What does NOT go:** your user name, the PC's name, your folders, internet addresses and e-mails are replaced by marks like `<USER>` and `<PATH>`. Saves, game files, keys and the BCPack table never go.

Other buttons in the window:

- **Add a picture…:** puts a picture you choose in the file on the Desktop. It does **not** go with the direct report, and the filter cannot read pictures: check that your name is not in it.
- **Open on GitHub:** saves a **FAVELA-relato-….zip** file on the Desktop and opens a **public** issue, with your GitHub account, for you to drag the file. The .zip carries more than the direct report: the game's whole log, your game settings and the launcher's errors, filtered too.
- **Copy the report text:** copies the text so you can paste it anywhere (Ctrl+V).
- **Open the report's folder:** shows the .zip file on the Desktop.

> **Do not post** game files, saves, keys or your BCPack table on GitHub.
