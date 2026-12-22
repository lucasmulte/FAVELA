# How it works

*[Versão em português](COMO-FUNCIONA.md) · [Back to the start](../README.en.md)*

<p align="center"><img src="img/como-funciona-en.webp" alt="Your game goes through FAVELA, which translates its requests for your graphics card, and the picture reaches your screen" width="570"></p>

## Technical overview

FAVELA is an **Xbox Series compatibility layer for Windows** (sometimes searched for as an "Xbox Series X emulator for PC"), plus a launcher. Made for one specific Xbox Series X game (the title the larp family of projects targets); it is not a general emulator for other Xbox games. It does not emulate the console CPU: it loads the game's executable on Windows and replaces the console's system and graphics libraries at run time. Main parts of the engine source in [`motor/`](../motor/) (Rust workspace, GPL-3.0-or-later, built on the community *larp* family of projects; see [CREDITOS.md](../CREDITOS.md); the launcher itself is distributed as a binary):

- **PE loader** (`larp-pe`, `larp-loader`): maps the game executable, applies relocations, resolves imports to our own implementations and sets up TLS.
- **HLE of console libraries** (`larp-hle`): the GDK runtime (`XGameRuntime`), console memory (`xmem`), asset streaming (the console DirectStorage API), the audio path with an XMA2 decoder (in `larp-formats`) and hooks around the game's own Bink video player.
- **Graphics** (`larp-gpu`): implements `d3d12_xs` on top of desktop **D3D12** (command lists, descriptors, root signatures, pipeline state objects, a pipeline cache), RDNA2 texture tiling/swizzle, BCPack texture decoding (with your own table), and **DXR 1.1 ray tracing** with acceleration structures built on the GPU.
- **Shader translation** (`larp-shader`): console shader containers carry GFX10 (RDNA2) code, which is translated to **DXIL** for the PC driver; some of the engine's own helper shaders are HLSL.
- **Upscaling and frame generation:** NVIDIA DLSS / DLSS frame generation / Reflex through Streamline, AMD FSR 3.1 / FSR 4 and Anti-Lag 2, Intel XeSS (new, not yet tested on an Intel card).
- **Tests:** the engine has about 2,000 unit tests (`#[test]` functions) run with `cargo test`.

Status in one line: it runs on the project's NVIDIA RTX reference PC with ray tracing; speed (CPU side) is the main open work; AMD- and Intel-specific changes still need testers with real cards. See [CHANGELOG.md](../CHANGELOG.md) for what was tested where.

## How ray tracing reaches the card

The game uses the console's CPU **and** GPU. On the PC, FAVELA prepares and translates the graphics requests to DirectX 12, and the driver runs them on the GPU. The processor still does part of the work and of the translation.

```mermaid
flowchart LR
  J["Game<br/>graphics requests"] --> F["FAVELA<br/>command and shader translation"]
  F --> B["Geometry and BVH<br/>acceleration structures"]
  B --> D["DirectX 12 + DXR 1.1<br/>graphics driver"]
  D --> N["NVIDIA RTX<br/>RT Cores"]
  D --> A["Compatible AMD Radeon<br/>Ray Accelerators"]
  N --> I["Picture on screen"]
  A --> I
```

On the engine's ray tracing path, the calls that build structures are adapted to DirectX structures on the PC, and the translated shaders can query them. That lets the driver use the acceleration of a compatible card. RT Cores and Ray Accelerators speed up part of the intersection work; shaders, the CPU and other GPU units still take part. Using DXR does not by itself prove those units are 100% busy.

The NVIDIA path was tested on the project's reference computer. **AMD needs its own validation:** DXR depends on the card and the driver, and speed and fidelity may vary. The code is in [`rt.rs`](../motor/crates/larp-gpu/src/rt.rs) and [`bvh.rs`](../motor/crates/larp-gpu/src/bvh.rs). For the API and the hardware, see [Microsoft's DXR specification](https://microsoft.github.io/DirectX-Specs/d3d/Raytracing.html), [NVIDIA's description of RT Cores](https://developer.nvidia.com/blog/nvidia-turing-architecture-in-depth/) and [AMD's DirectX 12 Ultimate documentation](https://gpuopen.com/directx12-ultimate/).
