# Known issues

*[Versão em português](PROBLEMAS-CONHECIDOS.md) · [Back to the start](../README.en.md)*

<!--conhecidos-->
List for version **0.6.26**. If you see another defect, use **Report a problem** in the launcher.

## Picture

- **Global illumination at Ultra still runs as High**, because of a lock of ours: at Ultra there were blue blotches. Your choice stays saved, and F10 says so.
- **Noisy reflections in the rain:** on wet ground, reflections can come out as broken patches and loose dots. Seen with Ray Reconstruction off. Cause not found yet.
- **Dark face with some make-up:** in the salon, some make-up leaves the face and ears dark and shiny, and a character can show up like that. Cause not confirmed yet.
- **Without ray tracing, outdoors:** a yellowish picture, too bright under roofs, and puddles that reflect little sky. In the Series S and Xbox 360 profiles, turning ray tracing off may not give more frames.
- **Blocky shadows** in some outdoor scenes: cause not found yet. If it happens, use **Report a problem**.
- **An outline around the character** with NVIDIA frame generation: use fixed 2x.
- **Coming back from the map with frame generation:** generation turns off on the map and hitches for a moment on the way back. A fix is planned for the next version.

## Sound and controller

- **Sound stutters** in some scenes: cause not found yet. If it happens, use **Report a problem**.
- **Sound goes away when the DualSense is plugged in by cable:** over the cable the controller becomes a Windows sound output, and the game's sound can go to it. In Windows, under Settings > System > Sound, do not leave the DualSense as the default output.
- **DualSense, controller only:** an echo of the voice may remain on the PC.
- **Voices in Portuguese:** there is only English. AI voice shows in the launcher, but locked: in our test the engine did not recognise the lines of the scenes yet.

## Cards, installer and languages

- **AMD and Intel:** nothing in this version was tested on a card from either maker.
- **The installer is not signed:** Windows may warn you. Check the SHA-256.
- In German, French, Polish, Turkish and Chinese, part of the F10 text shows in English.
<!--/conhecidos-->

What was already fixed is in the [changelog](../CHANGELOG.md).
