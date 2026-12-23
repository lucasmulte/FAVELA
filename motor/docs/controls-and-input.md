# Controls, Mouse & Keyboard, DualSense & Trainer Guide

---

## 1. Mouse & Keyboard (`LARP_CONTROLS=auto|mnk|pad`)

Stock `larp` only supported keyboard-as-gamepad buttons with no mouse input. Our **Enhanced Fork (v2+)** adds Raw Input (`WM_INPUT`) mouse camera look, mouse triggers, scroll-wheel cycling, PC keyboard key-cap prompts, and customizable `controls.ini` keybinds.

### Capturing & Releasing the Mouse
- Every key or mouse-button press that drives the pad reaches the game, also through a hitch: a press and release between two of the game's reads arrives as one press, several as that many (down, up, down, ...), and a press waits up to 1 s for the game to read it, at most 8 per button (from larpcity/larp, commits 7b047157 and a5be5808). Without `LARP_MNK=1`, each mouse wheel notch is a press of its own and a click whose down and up messages arrive together still counts. This does not change key bindings or extend mouse movement.
- **Capture mouse:** Wait for startup shader compilation to finish, then **left-click inside the game window** (when no controller is active, or anytime when `LARP_CONTROLS=mnk`).
- **Release mouse:** Press **`F10`** (opens the settings overlay) or **`Alt+Tab`** out of the window.

### Default PC Keyboard & Mouse Bindings

| Action | Default Key / Mouse Button | Xbox Equivalent |
|---|---|---|
| **Move / Steer** | `W` `A` `S` `D` | Left Stick |
| **Camera Look / Aim** | **Mouse Movement** *(or `I` `J` `K` `L`)* | Right Stick |
| **Shoot / Accelerate (Gas)** | **Left Mouse Button** *(or `X`)* | Right Trigger (`RT`) |
| **Aim / Brake / Reverse** | **Right Mouse Button** *(or `Z`)* | Left Trigger (`LT`) |
| **Sprint** | `Left Shift` | `A` |
| **Confirm / Accept** | `Enter` | `A` |
| **Jump / Handbrake** | `Space` | `X` |
| **Reload / Cancel / Back** | `R` / `Backspace` | `B` |
| **Enter / Exit Vehicle** | `F` | `Y` |
| **Interact / Context** | `E` | D-Pad Right |
| **Weapon Wheel** | `Tab` / **Mouse Side Button 4** | Left Bumper (`LB`) |
| **Take Cover** | `Q` / **Mouse Side Button 5** | Right Bumper (`RB`) |
| **Cycle Weapons / D-Pad Left-Right** | **Mouse Scroll Wheel** | D-Pad Left / Right |
| **Crouch / Stealth** | `Left Ctrl` | Left Stick Click (`L3`) |
| **Look Behind** | `C` / **Middle Mouse Click** | Right Stick Click (`R3`) |
| **Phone / D-Pad** | `1` `2` `3` `4` *(or Arrow Keys)* | D-Pad Up / Down / Left / Right |
| **Camera Mode / View** | `V` | View / Select |
| **Pause / Map** | `Esc` / `P` / `M` | Menu / Start |
| **Larp Settings Menu** | **`F10`** | — |
| **Larp Performance Overlay** (each press: off, simple, detailed, full; kept in settings.ini as `fps_counter`, off from the factory) | **`F9`** | — |
| **Borderless Window Toggle** | **`Alt + Enter`** | — |

### Customizing Keybinds & Sensitivity (`controls.ini`)
`controls.ini` is **optional** (defaults work automatically without creating it). To customize bindings or sensitivity:
1. Copy [`docs/controls.example.ini`](controls.example.ini) into your main **`Larp\`** folder and rename it to **`controls.ini`** (next to `options.ini`).
2. Edit any key or sensitivity value and restart the game.

### Mouse & Keyboard with `LARP_MNK=1` (`darner_mouse = on`)
- **Keys:** `bindings.ini` beside `options.ini` (the package ships it, commented, equal to the defaults). A wrong line is skipped alone, with a warning in the log and on screen. Names: letters and digits, `F1`-`F12`, `Numpad0`-`Numpad9`, `LShift`/`RShift`/`LCtrl`/`RCtrl`/`LAlt`/`RAlt`, `Home`, `End`, `PgUp`, `PgDn`, `Insert`, `Delete`, `Minus`, `Comma`, `Period`, `Ç`, `ABNT_C1`, `ABNT_C2`, `Mouse1`-`Mouse5`, `WheelUp`, `WheelDown`, `0x..`. `F6`, `F9`, `F10` and `F12` are the layer's and are refused. Letters go by their place on the keyboard (AZERTY's Z is `W`). `MoveUp`/`MoveDown`/`MoveLeft`/`MoveRight` and `Look*` move the sticks (a key bound to one no longer presses its old button); `LeanForward`/`LeanBack` lean while driving (default: either Shift, either Ctrl); `LTHalf`/`RTHalf` hold a trigger half way on foot (default: no key).
- **Driving:** W/S throttle and brake, Shift/Ctrl lean, Space handbrake, E horn, Q radio, left click drive-by (RB), right click LB.
- **Flying (plane, helicopter):** W/S throttle (RT/LT), A/D rudder, Num8/Num5 or I/K pitch, Num4/Num6 or J/L roll, Space weapon (RB); clicks RB/LB.
- **Walk slowly:** left Alt (held, or toggled from the F10 menu), unless `bindings.ini` uses Alt.
- **Sensitivity:** `[` and `]` by the character they print (ABNT2: the keys right of `P`; the acute is no step), shown on screen, kept by the F10 menu. Not while the F10 menu or the small window of mods has the input. `LARP_MOUSE_SENS`: 0.05 and up a multiplier (1.0 = 0.0015 rad/count), below that radians per count. What the F10 menu or the launcher sets wins over the variable.
- **Our menus:** with the F10 menu open or the small window taking the input the mouse is let go, the pointer shows, and clicks and the wheel go to the menu (also without `LARP_MNK`). A click there does not take the mouse back after F6.
- **The game's menus and map:** left click A, right click B, the wheel up/down, Mouse4/Mouse5 LB/RB (short presses).
- **System shortcuts:** a key pressed with Windows held, or Enter/Tab/Esc/Space/F-keys with Alt held (Alt+Enter, Alt+Tab), reaches neither the game nor our menus until let go.
- **Notices** (an achievement unlocked, a moment marked, a pad's low battery): they slide in from the right edge of the screen, in the upper part, stay and slide out, one after another. They keep clear of F9's panel and of the small window of mods. With `menu_reduce_motion = on` (F10 > Controle > Interface) they appear and go without sliding. `LARP_ACHIEVEMENT_NOTICE=0` leaves the achievements' out. FAVELA's platinum (every achievement of the title's unlocked) has a notice of its own, in its own colour, that stays 9 seconds. `FAVELA_ACHIEVEMENT_NOTICE_TEST=favela.platina` shows it as an example when the game starts, and unlocks nothing.
- **F10 menu keys:** Home/End first/last line, Backspace back, 1-9 jump to a tab, F favourite, Shift+Tab previous tab.

### Remapping Every Key and Button (`bindings.ini`)
With mouse and keyboard on (`LARP_MNK=1`), the keys come from `bindings.ini` (the file `LARP_MNK_BINDINGS` names, once it is there, else in the package's folder). Each line is `control = key, key`; a change is in force about a second after the file is saved, without a restart. The sections:
- `[foot]` (or before any section): the whole scheme on foot. With the header, only what it says presses something (walking and looking not named keep `WASD` and `IJKL`, and `Esc` the pause if it has no key).
- `[car]` and `[aircraft]`: only the controls named change in that seat; a key named there presses nothing else in it.
- `[pad]`: the pad's own buttons, with or without mouse and keyboard: `A = B` has the pad's B press the game's A. A button named on the right gives up what it pressed before. PlayStation names work too (`Cross`, `L2`...). F10 and the small window of mods keep the buttons as they are on the pad.
  - In one seat alone: `Car.A = RB`, `Aircraft.LT = RT`. Over the lines without a seat; a button named there presses nothing else in that seat. The title's menus always use the lines without a seat. What is held while the player gets in or out goes on as it was until let go.
  - `Sticks = swapped` changes the two sticks over (also `Car.Sticks`, `Aircraft.Sticks`; `normal` undoes it for a seat). Their clicks are `LS` and `RS`, with lines of their own.
  - The back buttons, on the right side only: `LP1`, `RP1` (the DualSense Edge's back buttons, the Elite's first paddles), `LP2`, `RP2` (the Edge's function buttons, the Elite's second paddles), as in `A = A, LP1`. Without a line they press nothing. Read through SDL alone, for the pads it lists with them.

`control = none` leaves a control without a key. `F6`, `F9`, `F10` and `F12` cannot be bound.

### Showing PC Key-Cap Button Prompts In-Game
With `LARP_PROMPTS=auto` (the default) the prompts follow the device you touch last, the ones already on screen included: key caps after a key, a mouse click or a deliberate move of a physical mouse (in menus too; motion a remapper or Steam Input injects does not count); PlayStation symbols after a DualSense/DS4 (USB or Bluetooth); Xbox pictures after another pad. System shortcuts (Alt+Tab, Win+G) and F6, `[` and `]` do not switch, nor does mouse motion alone while a pad is connected, nor anything the mouse does under the loading screen. Before anything is pressed the prompts show the connected pad (PlayStation or Xbox), or key caps with no pad; the HUD's hints keep the pictures they got when the HUD loaded. With `LARP_MNK=1` the key caps follow the seat too: driving they show W on the throttle and the clicks on the shoulders, flying the pilot's keys. The F10 menu can fix the style (automatic, Xbox, PlayStation, keyboard) over `LARP_PROMPTS`.
To always show PC Keyboard key caps instead, set in `Larp\bin\launch.ps1`:
```powershell
$env:LARP_PROMPTS = 'keys'
```

---

## 2. PlayStation DualSense / DualSense Edge / DualShock 4

Enhanced `larp.exe` includes **native HID support** over **both USB and Bluetooth** — no third-party remappers needed!

1. **Close DS4Windows and Steam completely** before launching! Both tools intercept or create virtual Xbox controllers that conflict with native HID polling.
2. Connect your DualSense or DualShock 4 via USB or Bluetooth and launch `series-s.cmd` or `series-x.cmd`.
3. **PlayStation Prompts** (`Cross`, `Circle`, `Square`, `Triangle`, `L1`–`R2`, `Touchpad`) activate **automatically** when `LARP_PROMPTS=auto` detects a PlayStation controller.
4. **Adaptive Triggers** (`LARP_DS_TRIGGERS=1`) are enabled by default in `launch.ps1`.
5. **Optional Customization** (in `Larp\bin\launch.ps1`):
   - `$env:LARP_DS_LIGHTBAR = 'FF0080'` (hex RGB color, or `'off'` to turn off the LED bar)
   - `$env:LARP_DS_TRIGGER_RUMBLE = '1'` (mirrors game rumble motors onto adaptive triggers)
   - `$env:LARP_PROMPTS = 'xbox'` (if you prefer Xbox ABXY icons on a PlayStation pad)

---

## 3. Native `mods\` Loader & Trainers (WorldSmith / Z-ROX / Kerosene)

Enhanced `larp.exe` loads `.dll` and `.asi` mods natively at startup — no `xinput1_4.dll` proxy needed:

1. Create a **`mods`** folder inside your `Larp\` folder (`Larp\mods\`).
2. Drop your trainer `.dll` or `.asi` (e.g., `worldsmith.dll`) into `Larp\mods\`.
   - **ViceHook plugins:** a mods folder with `ViceHook.dll` in it is a ViceHook plugin folder. ViceHook loads **every** `.asi` beside it itself (its plugins, such as ViceMenu or Kerosene), from a copy in `%TEMP%` so that Insert can reload them. ViceHook hooks `GetModuleFileName` so that each copy still reports its path in the mods folder, and a plugin finds the files beside its `.asi` there. If that hook cannot be enabled, ViceHook loads the plugins in place instead. So once ViceHook has loaded, larp leaves those `.asi` files to it instead of loading them a second time. If `ViceHook.dll` fails to load, larp loads them itself, as without ViceHook. To have a standalone `.asi` trainer loaded by larp alone, put it in another mods folder, such as `%LOCALAPPDATA%\larp\mods`. (larpcity/larp 95974ea7, #2741.)
   - The log says, for each file, whether it was loaded, failed (with the Windows error), left to ViceHook, or skipped because a file of the same name was already taken from an earlier mods folder.
3. **Z-ROX Controller Hold (`LARP_TRAINER=1`):** When `LARP_TRAINER=1` is set, `larp.exe` maps the shared Z-ROX memory page (`0x5A52_4F58_0000`) so navigating the Z-ROX menu on a gamepad pauses D-Pad / A / B / LB / RB inputs in-game automatically.
4. Set `$env:LARP_NO_MODS = '1'` if you want to temporarily boot with all mods disabled.
5. The FAVELA launcher keeps the mods out of this folder: it points the engine at a folder of its own with `LARP_MODS_DIR` (and `LARP_MODS_DIR_ONLY=1`, so that only that one is read). `ordem-mods.txt` in it, one file name a line, gives the load order. With `LARP_MODS_MARK=1` the result file (`FAVELA_MODS_RESULT`) names the file being loaded, so that a mod that closes the game while loading is known by name. All off without the launcher.
