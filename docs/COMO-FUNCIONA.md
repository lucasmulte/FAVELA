# Como funciona

*[English version](HOW-IT-WORKS.md) · [Voltar ao início](../README.md)*

<p align="center"><img src="img/como-funciona-pt.webp" alt="O seu jogo passa pelo FAVELA, que o prepara para o Windows e para a sua placa de vídeo, e a imagem chega à sua tela" width="570"></p>

O FAVELA é uma **camada de compatibilidade** para um jogo só. Não imita o processador do console, e não serve para outros jogos.

Desde a 0.7.0 são dois motores, os dois em Rust e com licença GPL-3.0-or-later. O principal é o nativo; o anterior vai junto só como reserva. Quem fez cada parte está em [CREDITOS.md](../CREDITOS.md). O lançador é distribuído em binário.

## O motor nativo

**Motor nativo de PC: o jogo roda direto em DirectX 12, com os shaders preparados antes de jogar.** O código está em [`motor-nativo/`](../motor-nativo/).

1. **Preparo, uma vez só:** a partir da sua cópia do jogo, o motor monta no seu PC um programa de Windows e converte os shaders, inclusive os do ray tracing, para o formato do DirectX 12.
2. **Pipelines da sua placa:** ainda antes da partida, o driver deixa pronto o que a sua placa vai usar para desenhar. É a parte mais longa: o preparo todo leva de meia hora a algumas horas.
3. **Na partida:** as funções gráficas do jogo falam direto com o DirectX 12 do PC, sem traduzir os comandos do console a cada quadro.

O que o preparo cria fica no seu PC e vem da sua cópia do jogo: não compartilhe esses arquivos. Outra placa, outro driver ou outra versão do FAVELA podem pedir um preparo novo.

**O motor de reserva abre sozinho** quando falta ao PC algo que o nativo usa: Resizable BAR ligado, mesh shaders, modelo de shader 6.6, Windows 11 24H2 ou um processador com AVX2. O lançador diz o motivo.

## As partes do motor de reserva

O código está em [`motor/`](../motor/) e nasceu da família de projetos livres *larp*. Ele abre o executável do seu jogo no Windows e troca as bibliotecas do console pelas nossas, enquanto o jogo roda.

- **Carregador** (`larp-pe`, `larp-loader`): abre o executável do jogo na memória e liga cada função que ele pede a uma nossa.
- **Bibliotecas do console** (`larp-hle`): o GDK (`XGameRuntime`), a memória do console (`xmem`), a leitura rápida de arquivos (DirectStorage do console), o som com decodificador XMA2 (em `larp-formats`) e os vídeos do jogo.
- **Gráficos** (`larp-gpu`): faz o `d3d12_xs` do console funcionar sobre o **DirectX 12** do PC, com o formato de texturas do RDNA2, as texturas BCPack (com a sua tabela) e **ray tracing com DXR 1.1**.
- **Tradução de shaders** (`larp-shader`): os programas gráficos do console, em código GFX10 (RDNA2), viram **DXIL** para o driver do PC.
- **Ampliação e geração de quadros:** DLSS, geração de quadros e Reflex da NVIDIA (pelo Streamline); FSR 3.1, FSR 4 e Anti-Lag 2 da AMD; XeSS da Intel, ainda sem teste em placa Intel.
- **Testes:** cerca de 2.000 testes automáticos, que rodam com `cargo test`.

## Como o ray tracing chega à placa

O jogo usa CPU **e** GPU no console. No PC, os pedidos gráficos chegam ao DirectX 12, e o driver os executa na GPU. O processador continua responsável por parte do trabalho. No motor nativo os shaders já estão convertidos quando a partida começa; no de reserva, os comandos são traduzidos durante o jogo.

```mermaid
flowchart LR
  J["Jogo<br/>pedidos gráficos"] --> F["FAVELA<br/>DirectX 12 e shaders convertidos"]
  F --> B["Geometria e estruturas<br/>de aceleração BVH"]
  B --> D["DirectX 12 + DXR 1.1<br/>driver da placa"]
  D --> N["NVIDIA RTX<br/>RT Cores"]
  D --> A["AMD Radeon compatível<br/>Ray Accelerators"]
  N --> I["Imagem na tela"]
  A --> I
```

Nos dois motores, as chamadas de construção de estruturas são adaptadas para estruturas do DirectX no PC; os shaders traduzidos podem consultar essas estruturas. Isso permite que o driver utilize a aceleração disponível na placa compatível. RT Cores e Ray Accelerators aceleram partes do trabalho de interseção; shaders, CPU e outras unidades da GPU continuam participando. O uso de DXR por si só não demonstra 100% de ocupação dessas unidades.

O caminho de NVIDIA foi testado no computador de referência do projeto. **AMD requer validação específica:** a disponibilidade de DXR depende da placa e do driver, e o desempenho e a fidelidade podem variar. Os trechos técnicos do motor de reserva estão em [`rt.rs`](../motor/crates/larp-gpu/src/rt.rs) e [`bvh.rs`](../motor/crates/larp-gpu/src/bvh.rs). Para a API e o hardware, veja a [especificação DXR da Microsoft](https://microsoft.github.io/DirectX-Specs/d3d/Raytracing.html), a [descrição dos RT Cores da NVIDIA](https://developer.nvidia.com/blog/nvidia-turing-architecture-in-depth/) e a [documentação DirectX 12 Ultimate da AMD](https://gpuopen.com/directx12-ultimate/).
