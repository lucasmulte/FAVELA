# Install guide

*[Versão em português](INSTALAR.md) · [Back to the start](../README.en.md)*

## Requirements

| | |
|---|---|
| **Windows** | Windows 11, 64-bit |
| **Graphics** | **NVIDIA RTX recommended** (DLSS, frame generation up to 6x on RTX 50, Reflex). **AMD Radeon:** included, but not tested by us (FSR 4 on RX 9000, FSR 3.1 on others, Anti-Lag 2) |
| **CPU** | a recent, strong CPU (the game weighs more on the CPU than on the card) |
| **Memory** | tested only with 64 GB of RAM; the minimum has not been measured yet |
| **Disk** | about 10 GB for the prepared graphics data |
| **.NET** | .NET 10 Desktop Runtime |
| **The game** | **your own copy**, obtained legally |
| **BCPack table** | it is **not in the installer**: since 0.6.18 the launcher downloads it from FAVELA's releases page (today, the v0.6.17 attachment) and installs it only if the size and SHA-256 match; you can also point to your own file. Without it some ground and map textures render black. See [BCPack table](#bcpack-table) |
| **Controller** | DualSense (USB or Bluetooth), Xbox controller, or keyboard and mouse |

## Step by step

1. **Download** `FAVELA-Setup-<version>.exe` from the [releases page](https://github.com/lucasmulte/FAVELA/releases/latest) (optionally check its SHA-256 against `SHA256SUMS.txt`). Windows may warn because the installer is not signed: *More info > Run anyway*.
2. **Install** (no administrator needed).
3. **Pick your game** (FAVELA looks for it by itself on first start).
4. **BCPack table:** the launcher downloads and checks it by itself; without internet, use the **Choose my BCPack file…** button (see [BCPack table](#bcpack-table)).
5. **DLSS / FSR:** AMD's **FSR** now comes with the installer (since 0.6.12). For **DLSS**, download NVIDIA's official libraries in the **DLSS** tab, signature-checked; the same tab updates FSR.
6. Choose a graphics **preset** (Low, Medium, High, Ultra or Maximum) or a **console profile** (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Medium, Xbox Series X High, PS5 Pro or PC), or let the **Set up for my PC** button choose, and press **PLAY**.

**Updates:** when a new version comes out, the launcher tells you and updates with **one click**.

Download the installer and run it with the launcher closed. It **has no game file, no BCPack table and no DLSS or XeSS DLLs**: the launcher downloads those DLLs from the official sources.

## BCPack table

The BCPack table is **not in the installer**. Since 0.6.18, when it is missing, the launcher downloads the `bcpack-tables.bin` file from FAVELA's releases page on GitHub (today, the v0.6.17 attachment) and installs it only if it is exactly 77,982 bytes with the known SHA-256; a different file is refused. Without internet, or if you prefer, use **your own** file:

1. When the table is missing, the launcher shows *Your BCPack table is missing* above the **PLAY** button (the first time it finds the game, it also asks).
2. Click **Choose my BCPack file…** and pick your file, or **drag the file** onto the warning.
3. The launcher checks the file (the size and format the engine reads) and **copies YOUR file** to `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin`, creating the folder. Your original file stays where it was.
4. **BCPack table installed.** appears and the warning goes away. If the file does not fit (empty, wrong size or wrong content), the launcher says why and copies nothing. If another valid table is already installed, it asks before replacing it.

To do it by hand instead: create the folder `%LOCALAPPDATA%\FAVELA\bcpack\` and copy your file into it named `bcpack-tables.bin`.

## First start

On first start a small screen **prepares the shaders** for a few minutes (about 10 on the project's reference PC the first time, covering both of the game's shader batches); later starts are much faster. **Updating from 0.6.21 or earlier repeats part of this preparation once.** To skip the wait, use **Prepare the game now** on the Play tab: the launcher prepares the shaders before the game opens. On the preparation screen, the **CPU use** button (50% to 100%) keeps the PC lighter while it works.

## Common problems

- **Some textures render black.** Your BCPack table is missing. See [BCPack table](#bcpack-table).
- **PLAY refuses, or the engine closes right after opening.** The launcher checks first and explains; make sure Visual C++ 2015-2022 x64 is up to date and the card's driver is recent.
- **"No DirectX 12".** The card or the driver does not offer what the engine needs: update the driver.
- **"The engine does not recognise this game".** The executable is not version 1.0.2.1 of the game: choose the right folder.
- **The saves "went missing".** Open the **Saves** tab, and always start FAVELA from the FAVELA shortcut.
- **The game crashed with "card removed" (0x887A0005).** Use **Settings → Prepare the PC** in the launcher (NVIDIA shader memory at 2 GB) and close overlay programs. Details in the [common questions](FAQ.md#the-game-crashed-with-card-removed-0x887a0005).
- **Something else?** See the [common questions](FAQ.md) and [How to report a problem](FAQ.md#how-to-report-a-problem).
