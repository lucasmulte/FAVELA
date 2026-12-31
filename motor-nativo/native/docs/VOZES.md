# The subtitles read aloud

`crates/tequila-pc/src/voz`, from the FAVELA engine's `larp-hle` `voz` (GPL-3.0-or-later). Each subtitle, as it comes on the screen, goes to a
program of the launcher's that speaks it, while the game's own voices go down. Off from the factory: then no hook is placed and no thread begins.

The program (`LARP_LEITOR_EXE`, opened with `--leitor`) makes, queues and plays the voice, and decides which character has which. Nothing of a voice
is in this one: no model, no speech library, no key, no network. The two talk by lines of text through the program's own input and output, which end
with the game; `leitor.rs` has the lines.

| Name | Values | Default | |
|---|---|---|---|
| `LARP_LEITOR_EXE` | a file on a drive of this PC | none | the program that speaks; without it there is no reader |
| `LARP_LEITOR_LOCAL` | `1` | none | the launcher found a local voice: a menu may offer it |
| `LARP_LEITOR` | `off`, `windows`, `cloud`, `local` | `subtitle_reader` | the voice; wins over the settings |
| `LARP_LEGENDA_SONDA` | `1` | off | logs each subtitle (its length, never its text) and the mix groups heard with it |

In the settings' file: `subtitle_reader`, `subtitle_reader_speed` (110), `_volume` (100), `_duck` (40: what is left of the game's voices, in percent; 0
silences them), `_voices` (`each`, `one`), `_what` (`speech`, `objectives`, `all`), `_key` (`f7`; held, the last line again). The file is looked at
again every second and a half; what the player chose in the menu and is not written yet stays. While the reader is on, its key is not the camera's.
The key comes with the window's messages, after the panels had theirs: one that the figures' overlay, the screenshots or a mod has is not the reader's.

`menu.rs` has the reader's rows for whichever menu. `favela_f10.rs` gives them to the F10 menu by `panels::f1::fora`, under its "Controle" tab.

The game speaks the language of `LARP_GAME_LANGUAGE`, else `LARP_LANGUAGE` or `language` in the settings' file, else Windows'; the reader is told the same.

Hooks, all of build 1.0.2.1 and compared first: the two functions that give the title's drawer of subtitles a line, the one that posts the screen's
messages (help boxes), and the mixer's output step for each group, over the pads' own. They go in last of all, after the late plugins' window
(`mods::late_plugins`): a mod finds the functions as they were, and what it hooked before is hooked over. One that hooks only once the game runs
finds our jump there while the reader is on.
The game's threads copy a text and leave it in a queue; the mixer's reads one byte while nobody reads aloud.
