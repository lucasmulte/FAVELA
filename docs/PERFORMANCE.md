# Performance

*[Versão em português](DESEMPENHO.md) · [Back to the start](../README.en.md)*

Every number below is from our PC: a laptop with an **NVIDIA RTX 5090** and an **Intel Core Ultra 9 290HX Plus**, at **4K**. We have no measurement on another PC.

## The main measurement

<!--fps-detalhe-->
| Version | Scene | Picture | Frame generation | Result | Worst 1% |
|---|---|---|---|---|---|
| 0.7.0, native engine | heavy, always the same one | 4K, ray tracing, DLSS Balanced | off | **28.7 ms per frame, about 35 fps** | 33.0 ms |
| 0.6.33 | the same | the same | off | 39.4 ms per frame, about 25 fps | 65.2 ms |

Measured on 30 December 2026, on a balcony over a crowded street, by day. It is the average of 2 runs of each version, with other programs open on the PC. The native engine was a build older than the one published; on 31 December a newer one took 29.3 ms on the same balcony. The final one was not compared with 0.6.33 again. 0.7.1 and 0.7.2 have not been measured yet. **Worst 1%** means that one frame in a hundred took longer than this.
<!--/fps-detalhe-->

- **Game frames** are the ones the game draws. They are what counts here.
- **Frame generation** makes extra pictures between the game's frames. The screen shows more frames, but the game does not run faster and the controller answers a little later. When we quote a number with it, we will say so.
- **Heavy scene** means a place where the game runs worse than average. It runs better in light places.

## In an ordinary game

*With the previous engine, now the reserve one. We do not have this number for the native engine yet.*

**One real game, which is not a controlled measurement:** in about 4 h 20 of free play on that PC, with 0.6.26, the median of the 5-second stretches stayed near 30 ms a frame, the median p99 near 36 ms (it was near 49 in a game of 0.6.25), and about 10% of the stretches had a frame over 50 ms (it was 91% to 97%). For most of that game frame generation was at fixed 2x, not dynamic. The places, the length and some of the settings were different; it is a hint, not proof. The measured numbers are the ones in the items above. That game had 1 freeze, and the sound was reopened 4 times.

## What 0.6.26 changed

*In the previous engine, now the reserve one.*

**Fewer small hitches** (processors without the `clzero` instruction, such as Intel's): about once a second the game stopped for 15 to 21 ms waiting for a question to Windows. The engine now renews that answer ahead of time, off the game's own tasks. Measured in two scenes, alternating with and without the change: long frames (over 1.3 times the median) fell from **49 in 3,620 to 5 in 3,716**, and the time of the worst frames (p99) from **41 to 48 ms to 34 to 36 ms**. The average stayed in the same range: one scene about 2 ms faster, the other 0.5 ms slower. On a processor that has `clzero`, nothing changes.

**NVIDIA's dynamic frame generation on a queue of its own:** presenting the picture left the queue the game draws on, which stood still for about 4 ms a frame. Measured with one pair of runs per scene: that wait went from 4.0 to 4.2 ms to 0, the delay became 3 to 5 ms shorter, and the median dropped by 0 to 1.6 ms, depending on the scene. One of the runs was invalid, so the measurement is incomplete. It uses about 100 MB more video memory at 4K. Without this frame generation, nothing changes.

## How to gain speed

*The numbers in this part were measured with the previous engine.*

- **Faster without losing much:** on a PC with a laptop RTX 5090 at 4K, changing nearly everything from Ultra to the options of a PS5 Pro style profile took 4 to 6 ms off each frame.
- **Reflex wait limit** (DLSS tab and F10, NVIDIA only): in heavy scenes it took 5 to 10 ms off each frame, but **added 6 to 17 ms of controller delay**. Measured on a single PC, with few repetitions.
- The game asks a lot of the **processor** and of the **card**. If you use frame generation, **dynamic (NVIDIA)** is the lightest mode for the processor. If an outline shows around the character, use fixed 2x.
- Without ray tracing the game may run faster, but outdoor light comes out wrong, and we have no recent measurement to show.

## Measure your own PC

The launcher's **BENCHMARK** button always measures in the same places, with your settings: **short** (6 places, about 7 minutes) or **full** (30 places, about 28 minutes). The result stays on your PC.
