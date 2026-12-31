# How it works

*[Versão em português](COMO-FUNCIONA.md) · [Back to the start](../README.en.md)*

<p align="center"><img src="img/como-funciona-en.webp" alt="Your game goes through FAVELA, which prepares it for Windows and for your graphics card, and the picture reaches your screen" width="570"></p>

## Technical overview

FAVELA is an **Xbox Series compatibility layer for Windows** (sometimes searched for as an "Xbox Series X emulator for PC"), plus a launcher. Made for one specific Xbox Series X game (the title the larp family of projects targets); it is not a general emulator for other Xbox games. It does not emulate the console CPU.

Since 0.7.0 there are two engines, both in Rust under GPL-3.0-or-later. The main one is native; the previous one comes along only in reserve. Who made each part is in [CREDITOS.md](../CREDITOS.md). The launcher itself is distributed as a binary.

## The native engine

**A native PC engine: the game runs straight on DirectX 12, with the shaders prepared before you play.** The source is in [`motor-nativo/`](../motor-nativo/).

1. **Preparation, only once:** from your own copy of the game, the engine builds a Windows program on your PC and converts the shaders, ray tracing included, to DirectX 12's format.
2. **Your card's pipelines:** still before the session, the driver gets ready what your card will draw with. This is the longest part: the whole preparation takes from half an hour to a few hours.
3. **In the session:** the game's graphics functions talk straight to the PC's DirectX 12, without translating the console's commands at every frame.

What the preparation makes stays on your PC and comes from your copy of the game: do not share those files. Another card, another driver or another version of FAVELA may ask for a new preparation.

**The reserve engine opens by itself** when the PC lacks something the native one uses: Resizable BAR turned on, mesh shaders, shader model 6.6, Windows 11 24H2 or a processor with AVX2. The launcher says why.

## The parts of the reserve engine

It loads the game's executable on Windows and replaces the console's system and graphics libraries at run time. The source is in [`motor/`](../motor/), a Rust workspace built on the community *larp* family of projects:

- **PE loader** (`larp-pe`, `larp-loader`): maps the game executable, applies relocations, resolves imports to our own implementations and sets up TLS.
- **HLE of console libraries** (`larp-hle`): the GDK runtime (`XGameRuntime`), console memory (`xmem`), asset streaming (the console DirectStorage API), the audio path with an XMA2 decoder (in `larp-formats`) and hooks around the game's own Bink video player.
- **Graphics** (`larp-gpu`): implements `d3d12_xs` on top of desktop **D3D12** (command lists, descriptors, root signatures, pipeline state objects, a pipeline cache), RDNA2 texture tiling/swizzle, BCPack texture decoding (with your own table), and **DXR 1.1 ray tracing** with acceleration structures built on the GPU.
- **Shader translation** (`larp-shader`): console shader containers carry GFX10 (RDNA2) code, which is translated to **DXIL** for the PC driver; some of the engine's own helper shaders are HLSL.
- **Upscaling and frame generation:** NVIDIA DLSS / DLSS frame generation / Reflex through Streamline, AMD FSR 3.1 / FSR 4 and Anti-Lag 2, Intel XeSS (new, not yet tested on an Intel card).
- **Tests:** the engine has about 2,000 unit tests (`#[test]` functions) run with `cargo test`.

Status in one line: it runs on the project's NVIDIA RTX reference PC with ray tracing; speed is the main open work; AMD- and Intel-specific changes still need testers with real cards. See [CHANGELOG.md](../CHANGELOG.md) for what was tested where.

## How ray tracing reaches the card

The game uses the console's CPU **and** GPU. On the PC, the graphics requests reach DirectX 12, and the driver runs them on the GPU. The processor still does part of the work. In the native engine the shaders are already converted when the session starts; in the reserve one, the commands are translated during the game.

```mermaid
flowchart LR
  J["Game<br/>graphics requests"] --> F["FAVELA<br/>DirectX 12 and converted shaders"]
  F --> B["Geometry and BVH<br/>acceleration structures"]
  B --> D["DirectX 12 + DXR 1.1<br/>graphics driver"]
  D --> N["NVIDIA RTX<br/>RT Cores"]
  D --> A["Compatible AMD Radeon<br/>Ray Accelerators"]
  N --> I["Picture on screen"]
  A --> I
```

In both engines, the calls that build structures are adapted to DirectX structures on the PC, and the translated shaders can query them. That lets the driver use the acceleration of a compatible card. RT Cores and Ray Accelerators speed up part of the intersection work; shaders, the CPU and other GPU units still take part. Using DXR does not by itself prove those units are 100% busy.

The NVIDIA path was tested on the project's reference computer. **AMD needs its own validation:** DXR depends on the card and the driver, and speed and fidelity may vary. The reserve engine's code is in [`rt.rs`](../motor/crates/larp-gpu/src/rt.rs) and [`bvh.rs`](../motor/crates/larp-gpu/src/bvh.rs). For the API and the hardware, see [Microsoft's DXR specification](https://microsoft.github.io/DirectX-Specs/d3d/Raytracing.html), [NVIDIA's description of RT Cores](https://developer.nvidia.com/blog/nvidia-turing-architecture-in-depth/) and [AMD's DirectX 12 Ultimate documentation](https://gpuopen.com/directx12-ultimate/).
