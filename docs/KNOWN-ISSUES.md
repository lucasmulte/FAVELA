# Known issues

*[Versão em português](PROBLEMAS-CONHECIDOS.md) · [Back to the start](../README.en.md)*

<!--conhecidos-->
List for version **0.7.2**. If you see another defect, use **Report a problem** in the launcher.

The picture and sound defects below were seen with the previous engine. We have not checked them one by one in the native engine yet.

- **We did not open 0.7.1 or 0.7.2 in the game before publishing.** We only ran the automated tests of the code, and part of the picture tests was left out. If something goes wrong, use **Go back to the previous version**, in Settings, or install [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) over it, and send us a report.
- **A car that turns black for a moment:** in one of our tests on December 20, with an earlier version, two cars lost their texture, turned almost black and came back right away. It was seen once, we do not know the cause yet and there is no fix in this version. If you see it, tell us through **Report a problem**.
- **Noisy reflections in the rain:** on wet ground, reflections can come out as broken patches and loose dots. Seen with Ray Reconstruction off.
- **Dark face with some make-up:** in the salon, some make-up leaves the face and ears dark and shiny, and a character can show up like that.
- **Light that shakes at night**, near lamps and headlights. The reserve engine has a possible fix, off and with no proof yet: **Steadier headlight and street-lamp shadows**, in F10 > Experiments.
- **Saving causes a short hitch**, of one frame.
- **The first preparation is long:** the native engine prepares the shaders and pipelines of your card before the first session, which takes from half an hour to a few hours. Another card or driver, or a FAVELA update with a new engine, asks for a new one.
- **Native engine on AMD and Intel:** not tested on those cards yet. If it does not open, the launcher uses the previous engine; tell us with **Report a problem**.
- **The Benchmark may close the game right at the start**, when it changes place. If that happens, open the game again from the launcher and tell us with **Report a problem**.
- The other known issues remain: without ray tracing, outdoors, a yellowish picture under roofs; turning ray tracing off may not lower the frame time in the Series S and Xbox 360 profiles; blocky shadows in some scenes; sound stutters; an echo of the voice with the DualSense as controller only; the game's voices only in English; some F10 texts in English in the other languages.
<!--/conhecidos-->

What was already fixed is in the [changelog](../CHANGELOG.md).
