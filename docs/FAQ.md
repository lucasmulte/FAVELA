# Common questions

*[Versão em português](PERGUNTAS-COMUNS.md)*

Short answers to what comes up most. If your question is not here, see [How to report a problem](#how-to-report-a-problem).

- [The first time, there is a black screen or a small window that takes long](#the-first-time-there-is-a-black-screen-or-a-small-window-that-takes-long)
- ["Your BCPack table is missing"](#your-bcpack-table-is-missing)
- [I have an AMD card. Does it work?](#i-have-an-amd-card-does-it-work)
- [Series S: why does DLAA only go up to 1440p, and why is Native blocked?](#series-s-why-does-dlaa-only-go-up-to-1440p-and-why-is-native-blocked)
- [DualSense](#dualsense)
- [Frame generation: I see an outline around the character](#frame-generation-i-see-an-outline-around-the-character)
- [The game crashed with "card removed" (0x887A0005)](#the-game-crashed-with-card-removed-0x887a0005)
- [Overlay programs (RTSS, Afterburner)](#overlay-programs-rtss-afterburner)
- [The game does not close, or it froze](#the-game-does-not-close-or-it-froze)
- [Does FAVELA send the game logs?](#does-favela-send-the-game-logs)
- [How to report a problem](#how-to-report-a-problem)

---

## The first time, there is a black screen or a small window that takes long

**This is normal.** The first time, FAVELA prepares the *shaders*: the programs your graphics card uses to draw the game. A small window shows this step.

- On the reference PC it takes **about 10 minutes**. On slower processors it can take longer.
- It happens **only once**. From the second time on, the game opens in **seconds**.
- If you change your graphics card or update its driver, part of this step may run again.
- **Do not close** the game meanwhile, even if the screen goes black for a moment. If nothing changes for over an hour, see [How to report a problem](#how-to-report-a-problem).

## "Your BCPack table is missing"

**What it is:** the game keeps some of its textures in a compressed format called *BCPack*. Opening those textures needs a table file (`bcpack-tables.bin`). Without it, **some ground and map textures turn black**. The rest of the game works.

**The installer does not include this table.** Since 0.6.18 the launcher downloads it from FAVELA's releases page on GitHub (today, the v0.6.17 attachment) and installs it only if it is exactly 77,982 bytes with the known SHA-256; a different file is refused. If the download fails (for example, without internet), you can point to your own file:

**How to point the launcher to your table:**

1. On the home screen, above the **PLAY** button, you see the warning *Your BCPack table is missing*.
2. Click **Choose my BCPack file…** and pick your file. Or **drag the file** onto the warning.
3. The launcher checks the file and copies it to the right place. Your original file stays where it was.
4. You see **BCPack table installed** and the warning goes away.

If the file does not fit (empty, wrong size or wrong content), the launcher says why and copies nothing.

## I have an AMD card. Does it work?

**It should, but we have not tested it.** FAVELA includes support for AMD Radeon cards with DirectX 12; the project only has an NVIDIA card to test with.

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

## Series S: why does DLAA only go up to 1440p, and why is Native blocked?

In the launcher you choose whether the game runs as **Series X** or as **Series S**. Series S mode is lighter, good for weaker PCs.

- **Native blocked:** the game's Series S version was made to draw a smaller picture and then scale it up. When asked to draw at the full screen size, **the game itself does not accept it**. That is why the launcher does not let you pick **Native** (nor FSR Native AA) on the Series S: the picture would come out wrong.
- **DLAA up to 1440p:** on the Series S, the only mode that draws at the screen size is **DLAA** (NVIDIA cards). It works with an output **up to 1440p**: pick **720p, 936p, 1080p or 1440p** in *Resolution*.
- Want full size at 4K? Use **Series X** mode.

## DualSense

The PS5 controller works **over USB cable and over Bluetooth**, with:

- **Adaptive triggers** (the weight of the brake, the resistance of a weapon);
- The controller's **light** in the game's colours;
- **HD vibration**;
- The controller's **speaker** (the police radio and the game's phone calls);
- PlayStation button icons in the game's hints. They switch by themselves if you pick up an Xbox controller or the keyboard.

If the controller does not respond: close the game, connect the controller again and open the game once more. If it still fails, [report it](#how-to-report-a-problem).

## Frame generation: I see an outline around the character

Frame generation makes extra frames between the game's frames, so the picture looks smoother.

- **Known issue:** with NVIDIA frame generation, a **thin outline or trail around the character** (the "halo") sometimes shows up. We are working on it.
- **Recommendation:** use **fixed 2x**. It is the mode with the fewest defects. If the outline bothers you, turn frame generation off.
- Frame generation adds a little controller delay. **Reflex** (NVIDIA) or **Anti-Lag 2** (AMD) help reduce it.

## The game crashed with "card removed" (0x887A0005)

This code means the **graphics driver took the card away from the game**. Most often the cause is one of these, in this order:

1. **NVIDIA's shader memory is at the default 512 MB.** FAVELA needs more. In the launcher, open **Settings → Prepare the PC**, keep **NVIDIA shader memory at 2 GB** ticked and click **Apply**. Windows asks for administrator permission once. It applies **to FAVELA only**.
2. **Overlay programs** (RTSS, MSI Afterburner): see the question below.
3. **An overclocked or undervolted card:** go back to factory clocks.
4. **An old driver:** update the card's driver.

The **Prepare the PC** screen also offers Windows **Developer Mode**, a Windows-managed **paging file** (when memory for the game is short) and **hardware-accelerated GPU scheduling**. It shows each setting with a ticked box, says what it does and whether it changes only FAVELA or Windows. Nothing changes until you click **Apply**, and **Undo** puts everything back.

If it crashes again, send the report: on the next game, FAVELA keeps a trail of the crash that helps find the cause.

## Overlay programs (RTSS, Afterburner)

**RivaTuner Statistics Server (RTSS)**, **MSI Afterburner** and similar programs hook into the game to draw numbers on screen, or change the card's clocks. With FAVELA, they are a common cause of **the game crashing**.

- Before playing, if one is open, the launcher shows a warning with **Close and play**. The launcher only closes these programs when you click.
- **In MSI Afterburner**, before closing: click **Reset** and turn off **apply overclocking at system startup**. Closing the program does not reset the clocks if the profile was applied when Windows started.
- If the launcher cannot close one of them, close it from its icon near the clock.

## The game does not close, or it froze

- To close the game at any time, press **Alt+F4**.
- If the game does not respond to Alt+F4: press **Ctrl+Shift+Esc** to open Task Manager, find **favela-motor** and click **End task**.
- What the game had already saved stays saved. The launcher also backs up your saves when the game closes (**Saves** tab).
- The game leaves a **log** (a text file with what happened). After a freeze, use **Report a problem** in the launcher: it gathers that log for you. See below.

## Does FAVELA send the game logs?

**Only if you allow it.** The installer asks, with two choices and none preselected. At the end of each game, the launcher sends the **log** (a text file with what the game did), **already cleaned and anonymous**, to the project. This helps find and fix problems without you doing anything.

- **Sent:** graphics card, driver, Windows, FAVELA and engine version, the picture options and the game's technical log.
- **Not sent:** your name, the PC's name, your folders, IP, e-mail, saves, game files or the BCPack table. They are removed or replaced before anything leaves your PC.
- Games **with a problem** (the game crashed or failed) become a report on the project's GitHub, with nothing personal. The others only enter a daily count.
- Logs are deleted after 30 to 60 days. Without internet, they are kept on your PC and go later.
- **To turn it off:** in the launcher, **Settings → Launcher**, untick **Send logs**. The choice is also shown during installation.

## How to report a problem

If the game crashed, the game's log **has already gone** to the project (see the question above). To tell what happened, or for a problem that does not crash the game:

1. In the launcher, click **Report a problem** (at the top of the window).
2. The window shows **everything** the report carries. Write in *What happened?* what you did and what you saw.
3. Click **Send the report**. Done: the report goes straight to the project, **no GitHub account needed**. If the game had a problem, you see the report's number on GitHub (for example, "issue #123").
   - Without internet, the report is kept and goes by itself later.
   - The launcher also saves a copy, **FAVELA-relato-YYYYMMDD-HHMM.zip**, on your **Desktop**.

**What goes:** the text you wrote, the last game's log, the code the game closed with, the PC's facts (card, driver, memory, Windows) and the picture options.

**What does NOT go:** your user name, the PC's name, your folders, internet addresses and e-mails are replaced by marks like `<USER>` and `<PATH>`. Saves, game files, keys and the BCPack table never go.

Other buttons in the window:

- **Open on GitHub:** opens a public issue with your GitHub account, text filled in, for you to drag the .zip file. After sending, it shows the report that was made.
- **Copy the report text:** copies the text so you can paste it anywhere (Ctrl+V).
- **Open the report's folder:** shows the .zip file on the Desktop.

> **Do not post** game files, saves, keys or your BCPack table on GitHub.
