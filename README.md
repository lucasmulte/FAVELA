<p align="center">
  <img src="docs/img/banner.png" alt="FAVELA: emulação de Xbox Series X para PC" width="100%">
</p>

<p align="center">
  <img alt="NVIDIA RTX recomendada" src="https://img.shields.io/badge/NVIDIA%20RTX-recomendada-b184f5">
  <img alt="AMD Radeon em testes" src="https://img.shields.io/badge/AMD%20Radeon-em%20testes-e0607e">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-4fb3a9">
  <img alt="Traga o seu jogo" src="https://img.shields.io/badge/traga%20o%20seu-jogo-f0a060">
  <img alt="Licença GPL-3.0" src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-blue">
  <img alt="Versão 0.6.26" src="https://img.shields.io/badge/vers%C3%A3o-0.6.26-107c10">
</p>

<p align="center"><b>Português</b> · <a href="README.en.md">English</a> · <a href="#instalar">Instalar</a> · <a href="#recursos">Recursos</a> · <a href="#desempenho">Desempenho</a> · <a href="#problemas">Problemas comuns</a> · <a href="docs/PERGUNTAS-COMUNS.md">Perguntas comuns</a> · <a href="#privacidade">Privacidade</a> · <a href="CREDITOS.md">Créditos</a></p>

<h3 align="center">O FAVELA roda a SUA cópia de um jogo de Xbox Series X num PC com Windows 11 — com ray tracing, DLSS e geração de quadros.</h3>

<p align="center"><i>Free <b>Xbox Series X compatibility layer + launcher for Windows PCs</b>: open-source engine (GPL-3.0; Rust, D3D12, DXR ray tracing). Bring your own game; no game files; unofficial. <a href="README.en.md">English README</a> · <a href="#technical-overview">Technical overview</a> · <a href="https://lucasmulte.github.io/FAVELA/">Site</a></i></p>

<p align="center">Emulação de Xbox Series X no PC, em português: camada de compatibilidade (motor livre, GPL-3.0) que roda a sua cópia de um jogo específico de Xbox Series X no Windows. Não é um emulador geral para outros jogos.</p>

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
| **Placa de vídeo** | **NVIDIA RTX recomendada** (DLSS, geração de quadros até 6x nas RTX 50, Reflex). **AMD Radeon:** incluída, mas não testada por nós (FSR 4 nas RX 9000, FSR 3.1 nas outras, Anti-Lag 2). O lançador tem uma tela de *Requisitos* que compara o seu PC |
| **Processador** | um processador recente e forte (o jogo pesa mais no processador do que na placa) |
| **Memória** | 64 GB de RAM recomendados |
| **Disco** | cerca de 10 GB para os dados gráficos preparados |
| **.NET** | .NET 10 Desktop Runtime (o instalador avisa e abre a página oficial da Microsoft se faltar) |
| **O jogo** | **a sua própria cópia**, obtida legalmente. O FAVELA nunca copia nem altera o jogo |
| **Tabela BCPack** | ela **não vem** no instalador: desde a 0.6.18 o lançador a baixa da página de releases do FAVELA (hoje, do anexo da v0.6.17) e só a instala se o tamanho e o SHA-256 conferirem; você também pode apontar o seu próprio arquivo. Sem ela algumas texturas do chão e dos mapas ficam pretas. Veja [Como instalar a sua tabela BCPack](#tabela-bcpack) |
| **Controle** | DualSense (USB ou Bluetooth), controle de Xbox, ou teclado e mouse |

## Instalar

<a id="instalar"></a>

<p align="center"><img src="docs/img/instalacao-favela.png" alt="Quatro passos: baixar, instalar, escolher o jogo e jogar" width="100%"></p>

1. **Baixe** `FAVELA-Setup-<versão>.exe` na [página de versões](https://github.com/lucasmulte/FAVELA/releases/latest) e, se quiser, confira o SHA-256 com o `SHA256SUMS.txt` da mesma página. O Windows pode avisar porque o instalador não é assinado digitalmente: escolha *Mais informações > Executar assim mesmo*.
2. **Instale.** Não precisa de administrador.
3. **Escolha o seu jogo.** Na primeira abertura o FAVELA procura o jogo sozinho; se não achar, use **Escolher a pasta eu mesmo**.
4. **Tabela BCPack:** o lançador a baixa e confere sozinho; sem internet, use o botão **Escolher o meu arquivo BCPack…** (veja [Como instalar a sua tabela BCPack](#tabela-bcpack)).
5. **DLSS / FSR:** o **FSR** da AMD já vem no instalador (desde a 0.6.12). Para o **DLSS**, baixe na aba **DLSS** as bibliotecas oficiais da NVIDIA; elas vêm do repositório oficial, depois do seu clique, com a assinatura conferida. A mesma aba atualiza o FSR.
6. Escolha a **predefinição** (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox Series X Alto, PS5 Pro ou PC), ou deixe o botão **Configurar para o meu PC** escolher, e clique em **JOGAR**.

**Atualizações:** quando sai uma versão nova, o lançador avisa e atualiza com **um clique**.

**Versão 0.6.26:** lançador 0.6.26 com o motor <!--motor-0.6.26-->**FAVELA-42** (commit [`c3c112a`](motor/LEIA-ME-FAVELA.md))<!--/motor-->, GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor)). Veja também as [notas da versão](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.26).

Quem está na 0.6.25 ou na 0.6.21 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

É a 0.6.25 com três mudanças no motor; o lançador é o mesmo. Testado em **um só PC, com processador Intel e NVIDIA RTX, em 4K**. Nada foi testado em placa AMD ou Intel. Esta versão **não promete mais quadros por segundo**: o que mudou foi a regularidade dos quadros.

### O que mudou na 0.6.26

- **Menos travadinhas** (processadores sem a instrução `clzero`, como os Intel): cerca de uma vez por segundo, o jogo parava de 15 a 21 ms esperando uma consulta ao Windows. Agora o motor renova essa resposta antes, fora das tarefas do jogo. Medido em duas cenas, alternando com e sem a mudança: os quadros longos (acima de 1,3 vez a mediana) caíram de **49 em 3.620 para 5 em 3.716**, e o tempo dos piores quadros (p99) de **41 a 48 ms para 34 a 36 ms**. A média ficou na mesma faixa: uma cena cerca de 2 ms mais rápida, a outra 0,5 ms mais lenta. Em processador que tem `clzero`, nada muda.
- **Geração de quadros dinâmica da NVIDIA com fila própria:** a entrega da imagem saiu da fila em que o jogo desenha, que ficava parada cerca de 4 ms por quadro. Medido com um par de passadas por cena: essa espera foi de 4,0 a 4,2 ms para 0, o atraso ficou de 3 a 5 ms menor e a mediana baixou de 0 a 1,6 ms, conforme a cena. Uma das passadas saiu inválida, então a medida está incompleta. Usa cerca de 100 MB a mais de memória de vídeo em 4K. Sem essa geração de quadros, nada muda.
- **Benchmark:** a faixa mostrada durante a medida agora traz os milissegundos por quadro ao lado do FPS real, uma linha com a imagem (saída, upscaler e resolução interna, geração de quadros) e o relógio de verdade: tempo decorrido e total estimado. O tempo restante não sobe mais nem para enquanto o mundo abre.

**Uma partida de verdade, que não é medida controlada:** em cerca de 4 h 20 de jogo livre nesse PC, com esta versão, a mediana dos trechos de 5 segundos ficou perto de 30 ms por quadro, o p99 mediano perto de 36 ms (era perto de 49 numa partida da 0.6.25) e cerca de 10% dos trechos tiveram algum quadro acima de 50 ms (eram de 91% a 97%). Na maior parte da partida a geração de quadros estava em 2x fixo, não na dinâmica. Os lugares, a duração e parte dos ajustes eram diferentes; serve de indício, não de prova. Os números medidos são os dos itens acima. Nessa partida houve 1 congelamento e o som foi reaberto 4 vezes.

### Problemas conhecidos da 0.6.26

- **Iluminação global em Ultra segue rodando como Alta**, por uma trava nossa: em Ultra apareciam manchas azuis. Sua escolha continua salva, e o F10 avisa.
- **Reflexos com ruído na chuva:** em piso molhado, os reflexos podem sair em manchas quebradas e pontos soltos. Visto com a Reconstrução de Raios desligada. Causa ainda não encontrada.
- **Rosto escuro com algumas maquiagens:** no salão, certas maquiagens deixam o rosto e as orelhas escuros e brilhantes, e uma personagem pode aparecer assim. Causa ainda não confirmada.
- **Som some ao ligar o DualSense no cabo:** pelo cabo, o controle vira uma saída de som do Windows, e o som do jogo pode ir para ela. No Windows, em Configurações > Sistema > Som, não deixe o DualSense como saída padrão.
- **Voltar do mapa com geração de quadros:** a geração desliga no mapa e, na volta, engasga por um instante. Correção prevista para a próxima versão.
- Os problemas conhecidos da 0.6.25 continuam: sem ray tracing, ao ar livre, a imagem fica amarelada debaixo de telhados; desligar o ray tracing pode não baixar o tempo de quadro nos perfis Series S e Xbox 360; sombras quadriculadas em algumas cenas; engasgos no som; eco da voz com o DualSense só no controle; voz só em inglês; parte dos textos do F10 em inglês nos outros idiomas.

A 0.6.26 traz tudo o que veio na 0.6.25, listado abaixo.

### Novidades da 0.6.25

**Benchmark**
- Um botão mede o seu PC, com os seus ajustes, sempre nos mesmos lugares: **curto** (6 lugares, cerca de 7 minutos) ou **completo** (30 lugares, cerca de 28 minutos).
- Enquanto mede, teclado, mouse e controle ficam travados; Alt+F4 cancela. O resultado fica só no seu PC, e os saves não são tocados.

**Controle, teclado e mouse**
- **Aba Controle, nova:** troque teclas, mouse e botões, a pé, no carro e em aeronaves.
- **DualSense:** escolha onde tocam a ligação e o rádio da polícia, o volume, a luz, os gatilhos e a vibração, mesmo com o jogo aberto.
- Zona morta, sensibilidade e curva dos analógicos, e correr sem segurar a tecla.
- **Já vem ligado:** teclas próprias para aeronaves, Alt esquerdo anda devagar e mouse nos menus do jogo. Alt+Tab e Alt+Enter não chegam mais ao jogo como comando.

**No jogo**
- **F10 novo:** página inicial com o que você mudou, busca por opção ou mod, e os valores todos numa lista.
- **Carregamento:** agora é a tela do próprio jogo, com o progresso pequeno no canto e um fundo que se move devagar. O tempo restante fica estável e arredondado, e o mundo só abre quando tudo termina.
- **F9 com a cara do FAVELA:** cores do FAVELA, cantos arredondados, canto, tamanho e opacidade à escolha, e gráfico dos últimos 12 segundos. O nível completo mostra a pré-definição, o ray tracing, os engasgos dos últimos 12 s e os shaders que faltam.
- **F9 em níveis:** cada toque passa de desligado a simples, detalhado e super detalhado, e o jogo lembra a escolha. Com geração de quadros, o FPS real aparece em verde. De fábrica, desligado.
- **Conquistas:** o aviso aparece à direita, com a imagem, o nome e os pontos. Com geração de quadros ligada, ele esmaece no lugar, para as letras não entortarem; sem ela, desliza.
- **Câmera:** vinheta, bordas escuras, ondas de calor e desfoque podem ser desligados.

**Lançador e F10**
- **Pré-definição de gráficos:** Low, Médio, High, Ultra ou Máximo, com ou sem ray tracing, e tudo é ajustado de uma vez. Fica no alto da aba Jogar e na aba Imagem do F10. Mudou uma opção, vira Personalizado, e dá para voltar ao seu.
- **Indicador de nível:** uma fileira de segmentos mostra em que ponto da escala cada opção está.

**Saves de outros programas**
- **Trazer de outro programa** (aba Saves): encontra e copia o save do VODKA e de outros projetos da família, com cópia de segurança antes e botão de desfazer. O save original não é mexido. Testado com saves do VODKA 0.8.1, Darner e VIctory; nos outros, só com saves de teste.
- As conquistas que o jogo guarda no save voltam ao abrir, num aviso só.
- **Levar para outro programa** prepara o caminho de volta. Ainda não foi testado dentro do VODKA.

**Lançador**
- As seções das opções não fecham mais sozinhas.
- **Mods:** um selo diz o que houve com cada um na última partida.
- **Adicionar à Steam**, desfazer a última predefinição, estimativa da memória de vídeo e código para copiar os seus ajustes.

### Correções da 0.6.25

- **Som cortando:** quando o Windows atrasava o áudio por um instante, o jogo fechava e reabria a saída de som, cortando quase 1 segundo, às vezes dezenas de vezes por partida (também no DualSense). Agora esses atrasos curtos são esperados sem reabrir. Se a saída sumir de verdade, o som volta quando ela voltar.
- **Sem ray tracing:** interiores que ficavam pretos agora têm luz. Medido em um quarto do jogo.
- **Perfil Xbox 360:** fios e folhas não aparecem mais pontilhados.
- **Iluminação global em Ultra roda como Alta** por enquanto. Sua escolha continua salva, e o F10 avisa.

### Instalar a 0.6.26

Baixe `FAVELA-Setup-0.6.26.exe` e abra com o lançador fechado. Precisa da **sua própria cópia** do jogo, do Windows 11 e do .NET Desktop Runtime 10 x64. O instalador **não traz arquivo do jogo, tabela BCPack nem as DLLs do DLSS e do XeSS**: o lançador baixa essas DLLs das fontes oficiais. O SHA-256 está em `SHA256SUMS.txt`.

Motor FAVELA-42, commit `c3c112ad266a0d3c048040407cd026b852a89112`, GPL-3.0: https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor

### O que vem desligado

- **Limite de espera do Reflex** (aba DLSS e F10, só NVIDIA): em cenas pesadas tirou de 5 a 10 ms por quadro, mas **aumentou o atraso do controle de 6 a 17 ms**. Medido em um só PC, com poucas repetições.
- **DLSS 5:** a opção aparece, mas ainda não pode ser ligada, porque a imagem não foi aprovada.
- **Voz por IA:** aparece no lançador, mas travada.
- **Limpeza da memória de vídeo** quando ela passa do limite do Windows.
- **Reflex 2**, mecânicas (primeira pessoa, campo de visão e outras) e o FPS da comunidade.
- A **comparação do benchmark pela internet** ainda não está aberta.

### Problemas conhecidos

<a id="conhecidos"></a>

- **Iluminação global em Ultra roda como Alta:** o Ultra do jogo ainda mostra defeitos. A sua escolha fica salva, e o F10 avisa.
- **Sem ray tracing, ao ar livre:** imagem amarelada e clara demais debaixo de telhados, e poças que refletem pouco céu. Nos perfis Series S e Xbox 360, desligar o ray tracing pode não dar mais quadros.
- **Sombras quadriculadas** em algumas cenas externas e **engasgos no som**: causas ainda não encontradas. Se acontecer, use **Reportar problema**.
- **Contorno em volta do personagem** com a geração de quadros da NVIDIA: use 2x fixo.
- **DualSense só no controle:** pode sobrar eco da voz no PC.
- **Voz em português:** só há voz em inglês. A voz por IA aparece no lançador, mas travada: no teste, o motor ainda não reconheceu as falas das cenas.
- **Mais rápido sem perder muito:** num PC com RTX 5090 de notebook em 4K, trocar quase tudo de Ultra para as opções de um perfil no estilo PS5 Pro tirou de 4 a 6 ms por quadro.
- **AMD e Intel:** nada desta versão foi testado numa placa dessas marcas.
- **O instalador não é assinado:** o Windows pode avisar. Confira o SHA-256.
- Em alemão, francês, polonês, turco e chinês, parte dos textos do F10 aparece em inglês.

Versões anteriores: veja o [CHANGELOG](CHANGELOG.md).

### Como instalar a sua tabela BCPack

<a id="tabela-bcpack"></a>

A tabela BCPack **não vem** no instalador. Desde a 0.6.18, quando ela falta, o lançador baixa o arquivo `bcpack-tables.bin` da página de releases do FAVELA no GitHub (hoje, do anexo da v0.6.17) e só o instala se tiver exatamente 77.982 bytes e o SHA-256 conhecido; um arquivo diferente é recusado. Sem internet, ou se preferir, use o **seu próprio** arquivo:

1. Quando falta a tabela, o lançador mostra, acima do botão **JOGAR**, o aviso *Falta a sua tabela BCPack* (na primeira vez que ele acha o jogo, também pergunta).
2. Clique em **Escolher o meu arquivo BCPack…** e escolha o seu arquivo, ou **arraste o arquivo** para cima do aviso.
3. O lançador confere o arquivo (o tamanho e o formato que o motor lê) e **copia o SEU arquivo** para `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin`, criando a pasta. O seu arquivo original fica onde estava.
4. Aparece **Tabela BCPack instalada.** e o aviso some. Se o arquivo não servir (vazio, tamanho errado ou conteúdo errado), o lançador diz o motivo e não copia nada. Se já houver outra tabela válida instalada, ele pergunta antes de substituir.

Se preferir fazer à mão: crie a pasta `%LOCALAPPDATA%\FAVELA\bcpack\` e copie o seu arquivo para ela com o nome `bcpack-tables.bin`.

### Primeira abertura

Na primeira vez, uma telinha **prepara os shaders** (os programas gráficos do jogo). Isso leva **alguns minutos** (no PC de referência, cerca de 10 na primeira vez, nas duas levas de shaders do jogo, tudo na telinha); das outras vezes o jogo abre bem mais rápido. Se você trocar de placa ou de driver, uma parte pode ser refeita. **Quem atualiza da 0.6.21 ou de antes passa por parte dessa preparação mais uma vez.**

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
- **Aba Controle:** troque teclas, mouse e botões, a pé, no carro e em aeronaves; no DualSense, escolha onde sai o som, o volume, a luz, os gatilhos e a vibração.
- **Controles:** DualSense com gatilhos adaptativos, luz, vibração HD e alto-falante (USB e Bluetooth); ícones de botão que **trocam sozinhos** entre PlayStation, Xbox e teclado; teclado e mouse como no PC.
- **Menu F10** (ou **△ + ↑** no controle): opções do motor que **aplicam com as setas, sem Enter**, com a predefinição no topo e marcas brancas de quem é cada opção; **mods do modo história** (modo Deus, sem polícia, estrelas, clima, hora, qualquer veículo, teleporte e mais) e **Mods extremos** (tamanho, trocar de carro e mais), com favoritos e uma **janelinha de mods** por cima do jogo. Nos Mods extremos, gerar pessoa/animal funciona (testado no jogo); virar personagem ainda não funciona e aparece indisponível.
- **Online e co-op:** tela Online simples, saves separados para Single, Multiplayer e Co-op, ping e região dos servidores, aba **Rede** no F10.
- **Lançador:** guia da primeira abertura (com **Pular**), **Preparar o PC** (memória de shaders da NVIDIA e outros ajustes, com Desfazer), **prévias** das opções feitas no seu PC, **FSR incluso**, **Voltar à versão anterior** e um idioma só para o lançador, o F10 e o jogo.
- **Saves com foto e porcentagem**, pontos para voltar e **Desfazer**; saves protegidos contra quedas no meio do salvamento.
- **Benchmark:** curto (6 lugares, cerca de 7 minutos) ou completo (30 lugares, cerca de 28 minutos), sempre nos mesmos lugares, com os seus ajustes; teclado, mouse e controle ficam travados enquanto mede (Alt+F4 cancela); o resultado fica só no seu PC e os saves não são tocados.
- **F9:** com a cara do FAVELA, em níveis (desligado, simples, detalhado e super detalhado), gráfico dos últimos 12 segundos, canto, tamanho e opacidade à sua escolha; de fábrica, desligado.
- **Efeitos de câmera:** vinheta, bordas escuras, ondas de calor e desfoque podem ser desligados.
- **Adicionar à Steam:** põe o FAVELA na sua biblioteca, com capa e ícone.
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
| 🟡 | AMD: FSR 4 / 3.1, Anti-Lag 2 | Incluído; não testado por nós em placa AMD |
| 🟡 | Intel: XeSS | Incluído; não testado por nós em placa Intel |
| ✅ | DualSense, controle de Xbox, teclado e mouse | Funcionando; a aba Controle é nova e foi pouco testada |
| 🟡 | Jogar sem ray tracing | Funciona, com defeitos de luz ao ar livre |
| 🟡 | Velocidade | 25–30 fps do jogo; melhorias de processador em andamento |

## Technical overview (English)

<a id="technical-overview"></a>

FAVELA is an **Xbox Series compatibility layer for Windows** (sometimes searched for as an "Xbox Series X emulator for PC"), plus a launcher. Made for one specific Xbox Series X game (the title the larp family of projects targets); it is not a general emulator for other Xbox games. It does not emulate the console CPU: it loads the game's executable on Windows and replaces the console's system and graphics libraries at run time. Main parts of the engine source in [`motor/`](motor/) (Rust workspace, GPL-3.0-or-later, built on the community *larp* family of projects; see [CREDITOS.md](CREDITOS.md); the launcher itself is distributed as a binary):

- **PE loader** (`larp-pe`, `larp-loader`): maps the game executable, applies relocations, resolves imports to our own implementations and sets up TLS.
- **HLE of console libraries** (`larp-hle`): the GDK runtime (`XGameRuntime`), console memory (`xmem`), asset streaming (the console DirectStorage API), the audio path with an XMA2 decoder (in `larp-formats`) and hooks around the game's own Bink video player.
- **Graphics** (`larp-gpu`): implements `d3d12_xs` on top of desktop **D3D12** (command lists, descriptors, root signatures, pipeline state objects, a pipeline cache), RDNA2 texture tiling/swizzle, BCPack texture decoding (with your own table), and **DXR 1.1 ray tracing** with acceleration structures built on the GPU.
- **Shader translation** (`larp-shader`): console shader containers carry GFX10 (RDNA2) code, which is translated to **DXIL** for the PC driver; some of the engine's own helper shaders are HLSL.
- **Upscaling and frame generation:** NVIDIA DLSS / DLSS frame generation / Reflex through Streamline, AMD FSR 3.1 / FSR 4 and Anti-Lag 2, Intel XeSS (new, not yet tested on an Intel card).
- **Tests:** the engine has about 2,000 unit tests (`#[test]` functions) run with `cargo test`.

Status in one line: it runs on the project's NVIDIA RTX reference PC with ray tracing; speed (CPU side) is the main open work; AMD- and Intel-specific changes still need testers with real cards. See [CHANGELOG.md](CHANGELOG.md) for what was tested where.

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
- **Créditos da 0.6.26 (GPL-3.0), os mesmos da 0.6.25:** zeldapkmn (reflexos em Ultra), Darner, VIda e VI-Patch de ZiZc3 (efeitos de câmera), VGLALALA (amostradores), aqu1nex e larp-nerr (iluminação em Ultra), larpcity e skuza-oss/vodka; lugares do benchmark: AvixWinner, kylepelham, gtadb.org e Open GTA 6 Map (CC BY 4.0). Detalhes em [CREDITOS.md](CREDITOS.md).

## Aviso legal

O FAVELA **não contém nenhum arquivo, código, arte, tabela, chave ou captura de tela de nenhum jogo**, não faz descriptografia nem contorna proteção. Nenhuma marca ou arte oficial é usada. **Não há vínculo, apoio ou aprovação** de nenhuma fabricante de console, estúdio ou publicadora. Use apenas uma cópia que você tenha obtido legalmente. As leis variam entre países; isto não é aconselhamento jurídico.
