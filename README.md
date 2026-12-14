<p align="center">
  <img src="docs/img/banner.png" alt="FAVELA: emulação de Xbox Series X para PC" width="100%">
</p>

<p align="center">
  <img alt="NVIDIA RTX recomendada" src="https://img.shields.io/badge/NVIDIA%20RTX-recomendada-b184f5">
  <img alt="AMD Radeon compatível" src="https://img.shields.io/badge/AMD%20Radeon-compat%C3%ADvel-e0607e">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-4fb3a9">
  <img alt="Traga o seu jogo" src="https://img.shields.io/badge/traga%20o%20seu-jogo-f0a060">
  <img alt="Licença GPL-3.0" src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-blue">
  <img alt="Versão 0.6.14" src="https://img.shields.io/badge/vers%C3%A3o-0.6.14-107c10">
</p>

<p align="center"><b>Português</b> · <a href="README.en.md">English</a> · <a href="#instalar">Instalar</a> · <a href="#recursos">Recursos</a> · <a href="#desempenho">Desempenho</a> · <a href="#problemas">Problemas comuns</a> · <a href="docs/PERGUNTAS-COMUNS.md">Perguntas comuns</a> · <a href="#privacidade">Privacidade</a> · <a href="CREDITOS.md">Créditos</a></p>

<h3 align="center">O FAVELA roda a SUA cópia de um jogo de Xbox Series X num PC com Windows 11 — com ray tracing, DLSS e geração de quadros.</h3>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Baixar o FAVELA" src="https://img.shields.io/badge/%E2%AC%87%20Baixar-FAVELA%20para%20Windows-107c10?style=for-the-badge"></a>
</p>

> **Não há nenhum arquivo de jogo aqui, nem no instalador.** Você precisa da **sua própria cópia**, obtida legalmente. O FAVELA não descriptografa nada, não burla proteção e **não tem vínculo** com nenhuma fabricante de console, estúdio ou publicadora.

---

## O que é

O FAVELA tem duas partes:

- **O motor FAVELA** (`favela-motor.exe`): traduz, enquanto o jogo roda, o que ele pede ao console para o Windows e o DirectX 12. É software livre **GPL-3.0**; o código-fonte está em [`motor/`](motor/).
- **O lançador FAVELA** (`FAVELA.exe`): acha o seu jogo, confere o PC, prepara tudo, cuida dos saves, das fotos, dos mods e das conquistas, abre o jogo com as opções certas e **se atualiza sozinho com um clique**.

<p align="center"><img src="docs/img/como-funciona.png" alt="Como funciona: o seu jogo, o FAVELA, a sua placa, a sua tela" width="100%"></p>

## Como o ray tracing chega à placa

<p align="center"><img src="docs/img/ray-tracing-favela.png" alt="Ilustração da tradução gráfica até a GPU, com raios e geometria da cena" width="100%"></p>
<p align="center"><img alt="NVIDIA RTX" src="https://img.shields.io/badge/NVIDIA-RTX-76B900?logo=nvidia&logoColor=white"> <img alt="AMD Radeon" src="https://img.shields.io/badge/AMD-Radeon-ED1C24?logo=amd&logoColor=white"> <img alt="DirectX Raytracing" src="https://img.shields.io/badge/DirectX-Raytracing-3276b1"></p>

O jogo usa CPU **e** GPU no console. No PC, o FAVELA prepara e traduz os pedidos gráficos para o DirectX 12; o driver então os executa na GPU. O processador continua responsável por parte do trabalho e da tradução.

```mermaid
flowchart LR
  J["Jogo<br/>pedidos gráficos"] --> F["FAVELA<br/>tradução de comandos e shaders"]
  F --> B["Geometria e estruturas<br/>de aceleração BVH"]
  B --> D["DirectX 12 + DXR 1.1<br/>driver da placa"]
  D --> N["NVIDIA RTX<br/>RT Cores"]
  D --> A["AMD Radeon compatível<br/>Ray Accelerators"]
  N --> I["Imagem na tela"]
  A --> I
```

Para o caminho de ray tracing do motor, as chamadas de construção de estruturas são adaptadas para estruturas do DirectX no PC; os shaders traduzidos podem consultar essas estruturas. Isso permite que o driver utilize a aceleração disponível na placa compatível. RT Cores e Ray Accelerators aceleram partes do trabalho de interseção; shaders, CPU e outras unidades da GPU continuam participando. O uso de DXR por si só não demonstra 100% de ocupação dessas unidades.

O caminho de NVIDIA foi testado no computador de referência do projeto. **AMD requer validação específica:** a disponibilidade de DXR depende da placa e do driver, e o desempenho e a fidelidade podem variar. Os trechos técnicos estão em [`rt.rs`](motor/crates/larp-gpu/src/rt.rs) e [`bvh.rs`](motor/crates/larp-gpu/src/bvh.rs). Para a API e o hardware, veja a [especificação DXR da Microsoft](https://microsoft.github.io/DirectX-Specs/d3d/Raytracing.html), a [descrição dos RT Cores da NVIDIA](https://developer.nvidia.com/blog/nvidia-turing-architecture-in-depth/) e a [documentação DirectX 12 Ultimate da AMD](https://gpuopen.com/directx12-ultimate/).

<p align="center">
  <a href="docs/img/lancador-inicio.png"><img src="docs/img/lancador-inicio.png" width="32%"></a>
  <a href="docs/img/lancador-jogar.png"><img src="docs/img/lancador-jogar.png" width="32%"></a>
  <a href="docs/img/lancador-saves.png"><img src="docs/img/lancador-saves.png" width="32%"></a>
</p>

## Requisitos

| | |
|---|---|
| **Windows** | Windows 11, 64 bits |
| **Placa de vídeo** | **NVIDIA RTX recomendada** (DLSS, geração de quadros até 6x nas RTX 50, Reflex). **AMD Radeon também funciona** (FSR 4 nas RX 9000, FSR 3.1 nas outras, Anti-Lag 2). O lançador tem uma tela de *Requisitos* que compara o seu PC |
| **Processador** | um processador recente e forte (o jogo pesa mais no processador do que na placa) |
| **Memória** | 64 GB de RAM recomendados |
| **Disco** | cerca de 10 GB para os dados gráficos preparados |
| **.NET** | .NET 10 Desktop Runtime (o instalador avisa e abre a página oficial da Microsoft se faltar) |
| **O jogo** | **a sua própria cópia**, obtida legalmente. O FAVELA nunca copia nem altera o jogo |
| **Tabela BCPack** | cada pessoa precisa ter a sua própria tabela BCPack. Ela **não vem** com o FAVELA e o FAVELA **nunca a baixa**; sem ela algumas texturas do chão e dos mapas ficam pretas. O lançador põe o **seu** arquivo no lugar certo: veja [Como instalar a sua tabela BCPack](#tabela-bcpack) |
| **Controle** | DualSense (USB ou Bluetooth), controle de Xbox, ou teclado e mouse |

## Instalar

<a id="instalar"></a>

<p align="center"><img src="docs/img/instalacao-favela.png" alt="Quatro passos: baixar, instalar, escolher o jogo e jogar" width="100%"></p>

1. **Baixe** `FAVELA-Setup-<versão>.exe` na [página de versões](https://github.com/lucasmulte/FAVELA/releases/latest) e, se quiser, confira o SHA-256 com o `SHA256SUMS.txt` da mesma página. O Windows pode avisar porque o instalador não é assinado digitalmente: escolha *Mais informações > Executar assim mesmo*.
2. **Instale.** Não precisa de administrador.
3. **Escolha o seu jogo.** Na primeira abertura o FAVELA procura o jogo sozinho; se não achar, use **Escolher a pasta eu mesmo**.
4. **Instale a sua tabela BCPack** com o botão **Escolher o meu arquivo BCPack…** do lançador (veja [Como instalar a sua tabela BCPack](#tabela-bcpack)).
5. **DLSS / FSR:** o **FSR** da AMD já vem no instalador (desde a 0.6.12). Para o **DLSS**, baixe na aba **DLSS** as bibliotecas oficiais da NVIDIA; elas vêm do repositório oficial, depois do seu clique, com a assinatura conferida. A mesma aba atualiza o FSR.
6. Escolha a **predefinição** (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox Series X Alto, PS5 Pro ou PC), ou deixe o botão **Configurar para o meu PC** escolher, e clique em **JOGAR**.

**Atualizações:** quando sai uma versão nova, o lançador avisa e atualiza com **um clique**.

**Versão 0.6.14:** lançador 0.6.14 e motor FAVELA-31. **Desempenho medido:** no jogo, em 4K com ray tracing, DLSS Qualidade e geração de quadros 2x, numa cópia do save, a 0.6.13 ficou em cerca de 41,4 ms por quadro e a 0.6.14 em cerca de 38,6 ms (**cerca de 2,8 ms a menos**), principalmente pela correção de dois shaders de decalque (agora padrão; imagem conferida igual). Também traz: Ray Reconstruction do DLSS **experimental e desligado por padrão** (porte do vodka e do larpcity/larp PR #930; no teste rodou sem queda e custou cerca de 3 ms, e o ganho de imagem pode ser pequeno), HDR na aba Jogar e no F10 (ligar e desligar, brilho máximo em nits, brilho da interface), aba Saves em três colunas com fotos, seção Mundo e desempenho, painel Componentes do motor com instalação oficial verificada, extras não oficiais escondidos e desligados por padrão (baixados só das páginas dos próprios projetos, por conta do jogador), o registro da partida enviado de verdade ao fim de cada partida, um `settings.ini` que não é mais sobrescrito quando não pôde ser lido, otimizações de CPU e portes de estabilidade do larpcity/larp. Virar animal nos Mods extremos **ainda não funciona** (gerar animal funciona). Depois de atualizar, os shaders são preparados de novo uma vez. Veja tudo nas [notas da versão](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.14) e no [CHANGELOG](CHANGELOG.md).

### Como instalar a sua tabela BCPack

<a id="tabela-bcpack"></a>

A tabela BCPack **não vem** com o FAVELA e o FAVELA **nunca a baixa**: cada pessoa usa o **seu próprio** arquivo `bcpack-tables.bin`.

1. Quando falta a tabela, o lançador mostra, acima do botão **JOGAR**, o aviso *Falta a sua tabela BCPack* (na primeira vez que ele acha o jogo, também pergunta).
2. Clique em **Escolher o meu arquivo BCPack…** e escolha o seu arquivo, ou **arraste o arquivo** para cima do aviso.
3. O lançador confere o arquivo (o tamanho e o formato que o motor lê) e **copia o SEU arquivo** para `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin`, criando a pasta. O seu arquivo original fica onde estava.
4. Aparece **Tabela BCPack instalada.** e o aviso some. Se o arquivo não servir (vazio, tamanho errado ou conteúdo errado), o lançador diz o motivo e não copia nada. Se já houver outra tabela válida instalada, ele pergunta antes de substituir.

Se preferir fazer à mão: crie a pasta `%LOCALAPPDATA%\FAVELA\bcpack\` e copie o seu arquivo para ela com o nome `bcpack-tables.bin`.

### Primeira abertura

Na primeira vez, uma telinha **prepara os shaders** (os programas gráficos do jogo). Isso leva **alguns minutos** (no PC de referência, cerca de 10 na primeira vez, nas duas levas de shaders do jogo, tudo na telinha); das outras vezes o jogo abre bem mais rápido. Se você trocar de placa ou de driver, uma parte pode ser refeita. **Na 0.6.14 o tradutor de shaders mudou, então quem atualiza passa por essa preparação mais uma vez.**

Para não esperar na telinha, use **Preparar o jogo agora** na aba Jogar: o lançador prepara os shaders antes, sem abrir o jogo, e você entra pronto. Na telinha, o botão **Uso da CPU** (50% a 100%) deixa o PC mais leve enquanto ela trabalha.

## Recursos

<a id="recursos"></a>

- **Ray tracing nos RT Cores** da placa: as sombras do jogo traçadas em hardware.
- **DLSS** (Qualidade, DLAA e outros modos), **Nativo** sem IA (o TAA do jogo em 100%), **Reflex 2** experimental, **geração de quadros 2x a 6x** (5x e 6x nas RTX 50), **Dinâmico (NVIDIA)** e **Dinâmico (FAVELA)** com alvo de FPS, **Reflex**.
- **AMD:** **FSR 4** (RX 9000) e **FSR 3.1**, com geração de quadros, e **Anti-Lag 2**.
- **HDR**, **tela cheia**, janela sem borda ou janela.
- **Predefinições** com nomes de console: Xbox 360 < Xbox One < Xbox Series S < Xbox Series X Médio < Xbox Series X Alto < PS5 Pro < PC (e Personalizado), com o gráfico do **Series X** ou do **Series S**; **Configurar para o meu PC** escolhe por você; densidade de pedestres e de trânsito.
- **Resoluções** 16:9, ultrawide, **16:10** (2560x1600, 1920x1200, 1680x1050, 1280x800) e 1600x900; **DLAA no Series S** até 1440 linhas.
- **Mecânicas** (F10): primeira pessoa, campo de visão, câmera do veículo ao centro e sem barras de cinema, tudo desligado por padrão.
- **Controles:** DualSense com gatilhos adaptativos, luz, vibração HD e alto-falante (USB e Bluetooth); ícones de botão que **trocam sozinhos** entre PlayStation, Xbox e teclado; teclado e mouse como no PC.
- **Menu F10** (ou **△ + ↑** no controle): opções do motor que **aplicam com as setas, sem Enter**, com a predefinição no topo e marcas brancas de quem é cada opção; **mods do modo história** (modo Deus, sem polícia, estrelas, clima, hora, qualquer veículo, teleporte e mais) e **Mods extremos** (virar outra pessoa ou um animal, tamanho, trocar de carro), com favoritos e uma **janelinha de mods** por cima do jogo.
- **Online e co-op:** tela Online simples, saves separados para Single, Multiplayer e Co-op, ping e região dos servidores, aba **Rede** no F10.
- **Lançador:** guia da primeira abertura (com **Pular**), **Preparar o PC** (memória de shaders da NVIDIA e outros ajustes, com Desfazer), **prévias** das opções feitas no seu PC, **FSR incluso**, **Voltar à versão anterior** e um idioma só para o lançador, o F10 e o jogo.
- **Saves com foto e porcentagem**, pontos para voltar e **Desfazer**; saves protegidos contra quedas no meio do salvamento.
- **Modo foto:** as fotos vão para a aba **Fotos** do lançador.
- **Conquistas**, **mods de arquivo** (aba Mods) e opções do motor dentro do próprio menu do jogo, com **Sair do jogo** seguro.

<p align="center">
  <img src="docs/img/lancador-saves.png" alt="Página Saves do lançador (dados de demonstração)" width="48%">
  <img src="docs/img/lancador-builds.png" alt="Aba Builds do lançador (dados de demonstração)" width="48%">
</p>
<p align="center"><sub>Telas do lançador com dados de demonstração.</sub></p>

## Desempenho

<a id="desempenho"></a>

No PC de teste (RTX 5090 Laptop), em 4K com DLSS:

| | Quadros do jogo | Na tela, com geração de quadros |
|---|---|---|
| Sem ray tracing | cerca de **30 fps** | **60 fps ou mais** |
| Com ray tracing | cerca de **25 fps** | **60 fps ou mais** |

O jogo pesa mais no **processador** do que na placa; cada versão nova do motor traz melhorias nesse ponto. Use o **Dinâmico (NVIDIA)** na geração de quadros: é o modo mais leve para o processador.

## Estado

| | O quê | Notas |
|:-:|---|---|
| ✅ | Lançador, instalador, atualização com um clique | Funcionando |
| ✅ | Saves, fotos, conquistas, mods | Funcionando |
| ✅ | Ray tracing nos RT Cores | Funcionando |
| ✅ | DLSS, geração de quadros (até 6x), Reflex, HDR | Funcionando |
| ✅ | AMD: FSR 4 / 3.1, Anti-Lag 2 | Funcionando |
| ✅ | DualSense, controle de Xbox, teclado e mouse | Funcionando |
| 🟡 | Velocidade | 25–30 fps do jogo; melhorias de processador em andamento |

## Problemas comuns

<a id="problemas"></a>

- **Algumas texturas ficam pretas.** Falta a sua tabela BCPack. Veja [Requisitos](#requisitos).
- **O JOGAR recusa ou o motor fecha logo ao abrir.** O lançador faz uma checagem antes e explica; confira se o Visual C++ 2015-2022 x64 está atualizado e se o driver da placa é recente.
- **"Sem DirectX 12".** A placa ou o driver não oferece o que o motor exige: atualize o driver.
- **"O motor não reconhece este jogo".** O executável não é a versão 1.0.2.1 do jogo: escolha a pasta certa.
- **Os saves "sumiram".** Abra a aba **Saves** e abra sempre o FAVELA pelo atalho FAVELA.
- **O jogo caiu com "placa removida" (0x887A0005).** Use **Configurações → Preparar o PC** no lançador (memória de shaders da NVIDIA em 2 GB) e feche programas de sobreposição. Detalhes nas [Perguntas comuns](docs/PERGUNTAS-COMUNS.md).
- **Quero perguntar ou relatar um erro.** Veja as [Perguntas comuns](docs/PERGUNTAS-COMUNS.md) e [Relatar um problema](#relatar).

### Relatar um problema

<a id="relatar"></a>

No lançador, o botão **Reportar problema** monta um relato com os dados do seu PC, tira o seu nome, as suas pastas e os seus endereços e **mostra tudo antes de enviar**. **Enviar o relato** manda direto ao projeto, **sem precisar de conta no GitHub**, e guarda uma cópia (.zip) na Área de Trabalho. Também dá para abrir uma [issue](https://github.com/lucasmulte/FAVELA/issues/new/choose) com a sua conta. Veja [Como reportar um problema](docs/PERGUNTAS-COMUNS.md#como-reportar-um-problema).

## Privacidade

<a id="privacidade"></a>

- **Contador "online agora"** (opcional): o lançador avisa um contador que há um lançador aberto. Só vai um identificador aleatório de cada abertura. Pode ser desligado em Configurações.
- **FPS da comunidade** (opcional, **desligado por padrão**): só nome da build, console, ray tracing, modo de imagem, média e 1% baixo de quadros e a **família** da placa.
- **Registros das partidas** (opcional, **com o seu consentimento**, perguntado na instalação ou na primeira abertura): ao fim de cada partida, o registro técnico vai ao projeto **já limpo**: sem o seu nome, o nome do PC, as suas pastas, IP, e-mail, saves, arquivos do jogo ou a tabela BCPack. Partidas com problema viram um relato no GitHub do projeto, sem nada pessoal; as outras entram só numa contagem por dia. Os registros são apagados em 30 a 60 dias. Desligue em **Configurações → Lançador → Enviar registros**. Detalhes nas [Perguntas comuns](docs/PERGUNTAS-COMUNS.md#o-favela-envia-o-registro-das-partidas).
- **Reportar problema** (só com o seu clique): mostra **exatamente** o que vai antes de enviar.
- **Atualizações e buscas no GitHub:** só leem informações públicas; nada é instalado sem o seu clique.
- O FAVELA **nunca** envia os seus saves.

## Créditos e licenças

- **Motor:** GPL-3.0-or-later, feito a partir de projetos livres da comunidade (os créditos de cada um estão em [CREDITOS.md](CREDITOS.md)). O código-fonte correspondente ao instalador está em [`motor/`](motor/), no commit indicado em [`motor/LEIA-ME-FAVELA.md`](motor/LEIA-ME-FAVELA.md).
- **Lançador:** distribuído em binário junto do motor; os termos estão em `licenses\` dentro da instalação.
- **NVIDIA** (Streamline, DLSS, geração de quadros, Reflex) e **AMD** (FidelityFX): componentes oficiais, de licença própria. As DLLs do DLSS são baixadas do repositório oficial da NVIDIA; o FSR da AMD vem no instalador, como a licença da AMD permite.
- **Manrope** (fonte): SIL OFL 1.1.

## Aviso legal

O FAVELA **não contém nenhum arquivo, código, arte, tabela, chave ou captura de tela de nenhum jogo**, não faz descriptografia nem contorna proteção. Nenhuma marca ou arte oficial é usada. **Não há vínculo, apoio ou aprovação** de nenhuma fabricante de console, estúdio ou publicadora. Use apenas uma cópia que você tenha obtido legalmente. As leis variam entre países; isto não é aconselhamento jurídico.
