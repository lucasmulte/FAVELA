# DLSS 5 (neural rendering) — design for this engine

State on 2026-12-20: the code of the finished frame's evaluation is in
every build and idle in every run; the `dlss5` setting turns it on once
`PICTURE_PROVEN` is `true` (or, called experimental, `OFFERED_AS_EXPERIMENT`:
2026-12-22), and both are `false`. No DLL of DLSS 5 goes in a
package, and nothing of NGX's checks is worked around. "The product path"
below is what stands; the sections before it are how it got there.

## What DLSS 5 is

An image-space neural post-process on the finished frame (NGX feature
18, Streamline feature 1004). It is not an upscaler and not a denoiser:
it reads the display-referred colour after tone mapping, plus depth
and motion vectors, and writes an uplifted colour. Streamline's
contract is four buffers: uplift input colour (70), uplift output
colour (71, may be the input's own resource), motion vectors (1) and
depth (0); an optional control mask (72) exists. The NGX parameter
names inside the plugin are the `DLSSNR.*` set (`DLSSNR.Color`,
`.Depth`, `.MVec`, `.Output`, per-resource subrects, `.MVecScaleX/Y`,
`.Width/.Height`, `.DepthInverted`, `.Reset`, the tuning values
`Intensity`, `Style`, `UseAutoMask`, `LocalStructureStrength`,
`LocalToneStrength`, `SkinStructureStrength` and its own preset
namespace `DLSSNR.Hint.Render.Preset`).

## What exists (verified, not assumed)

- The plugin: `sl.dlss_nr.dll`, Streamline 2.14.16.0, NVIDIA-signed
  (signature valid). Not in the public SDK; nothing here uses it.
- The model: `nvngx_dlssnr.dll`, 310.9.16.0, NVIDIA-signed (valid),
  266,424,944 bytes. Not in the public SDK either.
- The hardware and driver: RTX 5090 Laptop, driver 621.47 — past the
  616.56 the model asks for, and the family DLSS 5 was announced for.
  A shipping game runs the pair through Streamline on current drivers,
  so the support question is asked at runtime (below), never assumed.
- The constants: `sl_core_types.h` of the local SDK
  (`X:\favela\sdk\streamline-sdk-v2.14.16`) names `kFeatureDLSS_NR =
  1004` and the uplift buffer types 70–72; the plugin's own manifest
  (embedded) agrees: id 1004, namespace `dlss_nr`, requires
  `sl.common`, D3D12/Vulkan. The plugin exports the feature function
  `slDLSSNRSetOptions` (found in the binary).
- In this engine: `slfg::abi` carries `FEATURE_DLSS_NR` and the three
  uplift buffer types, from the public headers, with a test.

## What is missing (the one piece)

`sl_dlss_nr.h`: the `DLSSNR` options structure — its GUID, its version
and its fields — and with it the exact shape of the call to
`slDLSSNRSetOptions`. It is in no public place: not in the Streamline
2.14.16 SDK zip (511 entries checked), not in the DLSS 310.9.16 demo
zip (1,826 entries), not in the Streamline GitHub repository's
`include/` (checked 2026-12-15). NVIDIA's own forum answer is that NR
SDK access goes through partnership. Guessing the structure is not an
option: Streamline identifies structures by GUID, and a wrong layout
is silent memory corruption in the title's process, not an error.

The honest way for it to arrive: NVIDIA publishes the header (a
Streamline release after 2.14.16, or the partner SDK reaching this
project). Then route A below is a small, ordinary integration. The
structure once recovered from the plugin was never called and is no
longer in the code.

## Route A — Streamline feature 1004 (the design, when the header lands)

1. `slfg::abi`: add the options structure in the mirror of
   `DlssOptions` (GUID and version from the header), with the layout
   test beside the others (`size_of`/`offset_of` against the header's
   asserts), and the `SlDlssnrSetOptions` type.
2. `slfg`: ask for the feature only when it is wanted. `slInit`'s
   feature list gains `FEATURE_DLSS_NR` when the run asks for DLSS 5
   (`LARP_DLSS5=1` or the setting), so a run that does not ask is bit
   for bit today's. After init, `supported(FEATURE_DLSS_NR)` is the
   gate, logged like DLSS-G's; `slGetFeatureRequirements(1004)` joins
   the log. Resolve `slDLSSNRSetOptions` with the existing `f!` macro.
3. Setting: `dlss5` gains the choice `on` (value 1) with
   `env: Some("LARP_DLSS5")`, taken at start (`When::Start`), and the
   about text drops the "once NVIDIA publishes" clause for the true
   gate: plugin and model present, feature supported. Until support
   is proven in the run, the status line says why not (`status.dlss5_*`).
4. The pass: after the upscaler's output and before frame generation
   and the interface — the same place the old engine's notes put it.
   Tags per frame, with the frame token DLSS-G already uses:
   uplift input colour = the finished (display-referred) colour,
   uplift output colour = the same resource (in place, as the header
   notes allow), depth (0), motion vectors (1), exposure (13) and the
   constants that already go. Then `slEvaluateFeature(1004, token,
   tags, list)` on the frame's list, counted and refusal-logged like
   `evaluate_dlss`. If the header says the input must be at display
   resolution while depth/vectors are at render resolution, the tags
   already carry per-resource extents — no resampling of ours.
5. Off and failure keep today's picture exactly: any refusal (no
   plugin, no model, not supported, options refused) logs once and
   the frame goes out as it does now.

## Validation, whichever route

On a copy of the data, one game at a time, through the cargo queue:
first the log line (plugin, model, supported, options accepted), then
a still frame with the pass on and off (the uplift is a picture
change by design — compare structure, not identity), then the usual
ABBA discipline for its frame cost, which is real (the model is
large; it is measured in milliseconds, and it
belongs in the frame-time ledger like everything else).


## NGX direct, as proved on 2026-12-15 (behind `LARP_DLSS5`)

The NGX call was proved in game on a copy of the data, in two stages,
behind `LARP_DLSS5` alone. What the proof established, in order:

- The core's plain `CreateFeature` for feature 18 is refused with
  0xBAD0000B (`FAIL_UnableToInitializeFeature`) while the model is in
  no folder NGX searches, and **succeeds** with `nvngx_dlssnr.dll`
  beside the host executable -- the ordinary
  call, nothing else: on this driver (621.47) the core maps feature 18
  itself once the library is findable.
- Stage 2 (create + evaluate per frame, in place on the upscaler's
  output, the `DLSSNR.*` set of the plugin's own evaluate at neutral
  values) ran a full measurement arm and a capture arm with no failed
  evaluation, no device loss and no TDR. Its frame cost at 3840x2160
  is real: a median of 46.3 ms against 36.9 ms without it in the same
  session (the making alone costs nothing measurable).
- The picture is **not yet the uplift**: the evaluated frame keeps the
  scene's structure whole, but comes out with a strong warm cast and
  blown highlights -- the look of a model fed a picture in a state it
  does not expect. The open suspects, in the order they should be
  tried, one at a time: the control mask (the plugin reads one from
  the title, buffer 72; this path passes none), the input's state
  (the plugin's colour comes off the uplift tags with the frame's
  exposure at hand; this path hands the upscaler's output alone), and
  the tuning's scale (the strengths at 1.0 are a guess at neutral,
  not a measured one). Until one of them lands, the experiment stays
  behind the variable, and nothing about the setting changes.

## Next front: NR on the final frame, at present (opened 2026-12-15, closing run)

Why this front, and why the cheap knobs are done:

- The product run of 2026-12-15 (motor `97fb0e4`, fila
  `medir-dlss5-1215`, arms `I-N0N/I-N2N/I-N2M/I-N2T`, 150 s in the
  world each, TDR 0 throughout) repeated that picture on the
  product build and priced the two cheap suspects in the same
  session. Against the session's own base (`N0N`): the plain
  evaluation `N2N` sits at 20.18 dB (the first run measured 19.58 dB
  against its base; the noise floor of the house is ~28.8 dB), the
  automatic mask (`LARP_DLSS5_AUTO_MASK=1`, suspect 1) at 20.58 dB,
  and half tuning (`LARP_DLSS5_TUNE=0.5`, suspect 3) at 21.83 dB
  with the MAE falling only as the strength itself falls. The visual
  reading agrees: a strong red/magenta cast over the whole frame,
  lifted shadows, at every setting. Neither knob converges, and
  halving the strength mostly halves the deviation -- the model is
  not being mis-tuned, it is being fed a state it was not designed
  for. `PICTURE_PROVEN` stays `false`.
- The remaining explanation is suspect 2, now with the evidence of
  section "What exists" plus the FidelityFX context line in the
  proof logs (`hdr=true`, `auto_exposure=true`, HDR10 output): the
  evaluation in `dlss.rs` (`neural_render`, in place on the
  upscaler's output `e.out`) hands the NR **HDR linear colour
  before the title's tone mapping**, while the NR's contract (the
  uplift buffers 70/71) is **display-referred colour after tone
  mapping, with the frame's exposure**.

The design, in the order it has to be answered:

1. **Where the finished frame is.** The present path is in
   `host.rs`: the composed frame is copied to the back buffer as a
   flight of its own (`Host::execute_own`; see the notes at
   `host.rs` ~1635 `shown_after_let_go` and ~2172). The NR belongs
   on that composed, post-tonemap frame -- on the copy the present
   path already makes, or on a hudless copy taken at the same point
   (the preview capture's `host_rt` source is the lead for where a
   hudless final frame can be read). Never on the swapchain
   back buffer itself: its format is the display's (HDR10), and the
   flight's own list is the only safe place to record.
2. **What the NR is fed there.** Colour and output in place on the
   final frame at display resolution; the open questions, to be
   answered from the plugin's own behaviour one at a time, as the
   options struct was: does this mode still want depth and motion
   vectors (and at display resolution, upscaled from `e.render`?),
   and which exposure does it take -- the FidelityFX context finds
   its own exposure today (`auto_exposure` in `dlss.rs`, a context
   flag or a dispatch's exposure texture), and the NR parameters
   recovered so far carry no explicit exposure field, so the
   exposure may ride in the colour's own state once the colour is
   display-referred.
3. **Order against frame generation.** Before FG, once per real
   frame (the generated frames inherit the uplift, and the +9.4 ms
   measured in 4K is paid once), not per shown frame. The present
   flight is where the real frame is finished; that is the hook.
4. **The experiment's shape.** A third stage behind the same word:
   `LARP_DLSS5=3` asks for the present-path evaluation (stages 1
   and 2 unchanged; the setting's word stays gated by
   `PICTURE_PROVEN` exactly as now). One variable per arm, the
   fila's own save copy, the stop rules of every run before it
   (a refusal or a device loss ends the experiment for the run).
5. **Proof.** The house pattern, in `medir-dlss5-1215`: a fresh
   base photo and the present-path photo in one session; the
   criterion is the noise floor (~28.8 dB) **and** a visual reading
   with no cast and no blown highlights; a winner is repeated
   before it is believed. Only the commit that brings that photo
   turns `PICTURE_PROVEN`.

Risks named now so they are not discovered later: the present
flight's list has its own fences and holds (the NR feature and its
resources must be held by that flight, as `neural_render` holds
them by its list today); a second full-residency copy of the final
frame costs memory bandwidth at 4K; and if the NR refuses the
display-referred state too, the fallback is the exposure question
of item 2, not more tuning.

## The product path (2026-12-20)

The owner's decision of 2026-12-20, 12:01: DLSS 5 goes to the final build
as an option for everyone, off until proven. No DLL of it in a package
(the copies at hand are another game's), no download or hint to another
game's file, and a solution that needs NGX's checks fooled (a module's
name, a signature, another's identity) is dropped.

| Piece | Where | State |
|---|---|---|
| The evaluation on the finished frame | `nr_final.rs`, every build | idle unless `nr::on_final_frame()` |
| The setting `dlss5` | `nr.rs` | asks for the finished frame's evaluation (stage 3), never the upscaler's output's (2) |
| The hold | `nr::PICTURE_PROVEN` | `false`: `on` is answered with why not |
| Stages 1 and 2, the proof's pairs, every `LARP_DLSS5*` variable | cargo feature `dlss5-experimento` | not compiled, or not read, in a product build |
| Offered before the proof | `nr::OFFERED_AS_EXPERIMENT` | `false`; the owner's word of 2026-12-22: once NVIDIA takes it in the game, off by default and called experimental in F10 and in the launcher. It says nothing of the picture |
| `VERSAO.txt` | `tools/dlss5-pacote.py` | `dlss5=1`; `dlss5_imagem=1` only with `PICTURE_PROVEN = true`; `dlss5_experimental=1` only with the other and the picture not proven |

**Where it is evaluated** (never with the interface):

1. Two planes at the present (HDR10 below 4K, and at 4K with the
   interface's plane on): at the present, over the scene's texture alone;
   the interface's plane is laid over the result.
2. One plane and the interface composited by a triangle: in front of that
   triangle, in the title's own list.
3. One plane and no triangle (4K without the interface's plane): nothing is
   evaluated; the log and the menu say so. So that this is not the case of
   every 4K run, DLSS 5 asks for the interface's plane as
   `LARP_UI_PLANE_4K=1` does, frame generation or not. (That plane without
   frame generation has not been run in game.)

**What it is fed.** A picture in [0, 1], apart from the output. SDR as it
is; HDR10 through an SDR proxy (paper white, BT.709, a reversible shoulder,
sRGB), and only the model's CHANGE is carried back, in light. The depth and
the motion vectors are the upscaler's, at render size. The strengths are
NVIDIA's own defaults in RTX Remix (tone 0.3, structure 0.7, skin 0.5,
intensity 1.0): a candidate, to be confirmed by the arms.

**The colour (2026-12-22).** The pairs of 2026-12-20 (every strength at 1.0)
have two thirds of the change in one colour curve of the whole frame: the
shadows lifted, the highlights pressed, everything darker (-14/-11/-10 % in
light): the tone strength, not detail. Two ways to take it off, both in the
arms of plan 2: a smaller tone strength, and the ANCHOR
(`LARP_DLSS5_ANCORA`, 0 to 1, off): the model's mean change at each of 64
brightnesses, per channel, over the frame, smoothed over the frames, is taken
off its answer; what it does to one place and not to another of the same
brightness stays. (NVIDIA's own words for the first, news of 2026-11-05: the
tone intensity is the broad light and colour, and at zero the rendered frame's
colours are kept: the arm `C2-tom0`.) On three of those pairs, worked out outside the game
(`tools/dlss5-prova/ancora.py`), at 1 it brings the light of the bands under
203 nits to within 4 % (they were off by up to 101 %) and the frame's colour to
within 4 %, and keeps 94, 56 and 30 % of the change inside 64-pixel blocks. Not
yet run in game, nor chosen.

**How the model is found.** `nvngx_dlssnr.dll` in the folder
`LARP_DLSS_NR_PATH` names, else in the DLSS models' folders, else beside the
program; taken only with NVIDIA's valid signature on every `nvngx*.dll` and
`sl.*.dll` of that folder, and never version 310.8 (a leak). The folder is an ordinary
entry of NGX's path list, and it must be in the list of whoever starts NGX
first: with `frame_generation_backend = streamline` that is taken to be
Streamline (`slInit`'s `pathsToPlugins`), our own init coming second and
changing nothing. That is a deduction: on 2026-12-20 the model was refused with
0xBAD0000B in every run with Streamline and made in both without it; the
folder now goes in both lists, last. Not yet run in game.

**What is said when it is not there**, the first that fails, the same in F10
and in the launcher: not an NVIDIA card; not an RTX 50; the picture not
proven; no file; a file not taken; not DLSS; off; from the next start;
refused by NGX, with its code. In the log, one line of fixed words under
`larp_gpu::host`: `DLSS 5 state: <word> code=<code> model=<version>`.

**Off is as before.** Not asked for, no folder, file, texture, shader, list
or NGX call of it is made: each entry returns on one value read at the start
(`nr::tests::a_run_that_does_not_ask_touches_nothing`). The proof in game (the
same scenes against a build of before, pictures and ABBA times) is still to
be run.

## The gate of the picture

`PICTURE_PROVEN` turns `true` only in the commit that brings all of this:

- colour: tone by channel and global colour within the noise of base against
  base, no blown highlight, and no lifted shadow;
- dB in full and without the global colour; under 28.8 does not fail it by
  itself (the model changes the picture on purpose), it asks for a photo;
- scenes: day, night, interior, rain, a face; SDR and HDR10; 1440p and 4K;
- movement: video with no shimmer and no trail;
- the interface outside the model, with the HUD and subtitles on screen;
- Ray Reconstruction, frame generation (Streamline too) and a change of
  resolution, with no device lost;
- the model coming from the approved route, not the experiment's folder;
- the result repeated in another session, and the owner's word on the photos.

What HDR10 loses: the model does not see colours outside BT.709 or above
the peak (they keep their own value, plus the change of their clipped
twin), and near the peak a small change of the model's is a large one in
nits (`LARP_DLSS5_ALTAS_LUZES` tries giving the original back there).
