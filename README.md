<p align="center"><img src="docs/img/banner-pt.webp" alt="FAVELA: o seu jogo de Xbox Series X, no seu PC com Windows" width="100%"></p>

<p align="center"><b>Português</b> · <a href="README.en.md">English</a> · <a href="https://lucasmulte.github.io/FAVELA/pt.html">Site</a> · <a href="docs/PERGUNTAS-COMUNS.md">Perguntas comuns</a></p>

<h3 align="center">O FAVELA roda no PC a sua própria cópia de um jogo de Xbox Series X, com ray tracing.</h3>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Baixar o FAVELA para Windows" src="https://img.shields.io/badge/Baixar%20para%20Windows-gr%C3%A1tis-107c10?style=for-the-badge"></a>
  <a href="https://discord.gg/cEvWbuRT9K"><img alt="Entrar no Discord do FAVELA" src="https://img.shields.io/badge/Discord-entrar-5865f2?style=for-the-badge&logo=discord&logoColor=white"></a>
</p>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA"><img alt="Dê uma estrela ao FAVELA no GitHub" src="https://img.shields.io/github/stars/lucasmulte/FAVELA?style=for-the-badge&logo=github&logoColor=white&color=e8a04a&label=D%C3%AA%20uma%20estrela"></a>
  <a href="https://ko-fi.com/favelaa"><img alt="Me pague um café, pelo Ko-fi" src="https://img.shields.io/badge/Me%20pague%20um-caf%C3%A9-a34115?style=for-the-badge&logo=kofi&logoColor=white"></a>
  <a href="https://livepix.gg/playmulte"><img alt="Apoiar com Pix, pelo LivePix" src="https://img.shields.io/badge/Apoiar%20com-Pix-0f766e?style=for-the-badge&logo=pix&logoColor=white"></a>
</p>

<p align="center">
  <img alt="Versão 0.7.2" src="https://img.shields.io/badge/vers%C3%A3o-0.7.2-107c10">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-2d7d9a">
  <img alt="Motor com licença GPL-3.0" src="https://img.shields.io/badge/motor-GPL--3.0-2f6fb5">
</p>

<p align="center"><a href="#requisitos">Requisitos</a> · <a href="#instalar">Instalar</a> · <a href="#desempenho">Desempenho</a> · <a href="#recursos">Recursos</a></p>

> [!IMPORTANT]
> **Traga o seu jogo.** Não há arquivo de jogo aqui nem no instalador: você precisa da sua própria cópia, obtida legalmente. O FAVELA funciona com **um** jogo específico, não descriptografa nada e **não tem vínculo** com fabricante de console, estúdio ou publicadora.

<p align="center"><img src="docs/img/tela-inicio-pt.webp" alt="Tela inicial do lançador, com o save atual, os ajustes de imagem e o botão Continuar" width="100%"></p>
<p align="center"><sub>O lançador, com dados de demonstração.</sub></p>

## O que é

- **O lançador** acha o seu jogo, confere o PC, cuida de saves, fotos, mods e conquistas, e se atualiza com um clique.
- **O motor nativo de PC:** o jogo roda direto em DirectX 12, com os shaders preparados antes de jogar. É software livre, e o código está em [`motor-nativo/`](motor-nativo/).
- **O motor anterior** vai junto só como reserva: o lançador o usa sozinho se o novo não abrir no seu PC. O código dele está em [`motor/`](motor/).

<p align="center"><img src="docs/img/como-funciona-pt.webp" alt="O seu jogo passa pelo FAVELA, que o prepara para o Windows e para a sua placa de vídeo, e a imagem chega à sua tela" width="570"></p>

Quer o detalhe técnico? Veja [Como funciona](docs/COMO-FUNCIONA.md).

<a id="requisitos"></a>

## O seu PC serve?

| Peça | O que é preciso / Testamos? |
|---|---|
| **Windows** | Windows 11 de 64 bits, versão 24H2 ou mais nova<br><b>Testamos?</b> Sim |
| **NVIDIA RTX** | A recomendada. DLSS e Reflex em todas; geração de quadros nas RTX 40 (2x) e RTX 50 (até 6x)<br><b>Testamos?</b> Só a RTX 5090 de notebook |
| **AMD Radeon** | FSR 4 nas RX 9000, FSR 3.1 nas outras<br><b>Testamos?</b> Não |
| **Intel Arc** | XeSS<br><b>Testamos?</b> Não |
| **Resizable BAR** | Ligado na BIOS. Sem ele, o jogo abre com o motor de reserva<br><b>Testamos?</b> Só ligado |
| **Processador** | Recente e forte, com AVX2<br><b>Testamos?</b> Só Intel |
| **Memória e disco** | 11 GB livres para a primeira preparação. O mínimo de RAM ainda não foi medido<br><b>Testamos?</b> Só com 64 GB de RAM |

"Não" quer dizer que não temos a peça, não que ela não funcione. Se você testar, [conte para nós](https://github.com/lucasmulte/FAVELA/issues/new/choose).

<a id="instalar"></a>

## Instalar em 3 passos

1. **Baixe** o `FAVELA-Setup` na [página de versões](https://github.com/lucasmulte/FAVELA/releases/latest) e abra. Não precisa de administrador.
2. **Escolha o seu jogo.** O FAVELA procura sozinho; se não achar, você aponta a pasta.
3. **Clique em JOGAR.** Na primeira vez ele prepara os shaders, o que leva **de meia hora a algumas horas**. Dá para pausar e continuar. Depois é rápido.

O Windows pode avisar que o instalador não é assinado: escolha *Mais informações > Executar assim mesmo*. DLSS, <a id="tabela-bcpack"></a>tabela BCPack e outros detalhes estão no [guia de instalação](docs/INSTALAR.md).

<a id="desempenho"></a>

## Desempenho

<!--fps-frase-->
**Cerca de 35 quadros por segundo em 4K, com ray tracing, numa cena pesada.** São quadros do jogo, sem geração de quadros, medidos com a 0.7.0. A 0.7.1 e a 0.7.2 ainda não foram medidas.<!--/fps-frase-->

<!--fps-tabela-->
| O que medimos | Resultado |
|---|---|
| Velocidade do jogo | **cerca de 35 fps** (28,7 ms por quadro) |
| Na 0.6.33, na mesma cena | cerca de 25 fps (39,4 ms por quadro) |
| Imagem | 4K, ray tracing ligado, DLSS Equilibrado |
| Geração de quadros | desligada |
| PC | notebook com RTX 5090 e Core Ultra 9 290HX Plus |
| Versão | motor nativo da 0.7.0, numa montagem de 30/12/2026; a final não foi comparada de novo, e a 0.7.1 e a 0.7.2 ainda não foram medidas |
<!--/fps-tabela-->

É um só PC e uma só cena; o seu resultado vai ser outro. A geração de quadros põe mais quadros na tela, mas não deixa o jogo mais rápido, por isso não entra nessa conta. Veja [como medimos](docs/DESEMPENHO.md), ou use o botão **BENCHMARK** do lançador para medir o seu PC.

<a id="recursos"></a>

## O que funciona

| Situação | O quê |
|---|---|
| **Funciona** | Ray tracing na placa, DLSS, geração de quadros até 6x, Reflex e HDR |
| **Funciona** | Saves, fotos com F12 (também em HDR) e os quadros por segundo na tela (F9) |
| **Funciona** | Menu F10 com busca, fotos de comparação e o seu controle desenhado; janelinha de mods por cima do jogo |
| **Falta ver no motor novo** | DualSense e controle de Xbox, conquistas, benchmark, vozes das legendas e os mods novos, um por um. Estão lá e passaram só nos testes automáticos |
| **Só com convite** | Online e co-op: pela sua própria sala ou por convite. Um PC na própria sala passou na prova; co-op e dois PCs, ainda sem teste |
| **Com defeitos** | Jogar sem ray tracing: a luz ao ar livre sai errada no motor anterior; no novo ainda não conferimos |
| **Não testamos** | Placas AMD (FSR 4, FSR 3.1, Anti-Lag 2) e Intel (XeSS): o código está lá, falta a placa |
| **Ainda não** | Dublagem em português: as vozes do jogo são só em inglês. Há leitura das legendas em voz alta |
| **Experimental** | DLSS 5, desligado de fábrica: só em GeForce RTX 50, com um arquivo da NVIDIA que não vem junto |

A lista completa está em [Recursos](docs/RECURSOS.md). <a id="conhecidos"></a>Os defeitos de hoje estão em [Problemas conhecidos](docs/PROBLEMAS-CONHECIDOS.md).

<p align="center"><a href="docs/img/tela-jogar-pt.webp"><img src="docs/img/tela-jogar-pt.webp" alt="Aba Jogar, com as opções de imagem" width="100%"></a><br><sub>Opções gráficas</sub></p>

<details>
<summary><b>Ver controles, saves e conquistas</b></summary>

<p align="center"><a href="docs/img/tela-controle-pt.webp"><img src="docs/img/tela-controle-pt.webp" alt="Aba Controle, com o som e a luz do DualSense" width="100%"></a><br><sub>Controles</sub></p>

<p align="center"><a href="docs/img/tela-saves-pt.webp"><img src="docs/img/tela-saves-pt.webp" alt="Aba Saves, com as cópias e os pontos para voltar" width="100%"></a><br><sub>Saves</sub></p>

<p align="center"><a href="docs/img/tela-conquistas-pt.webp"><img src="docs/img/tela-conquistas-pt.webp" alt="Página de conquistas do lançador" width="100%"></a><br><sub>Conquistas</sub></p>

</details>

<a id="novidades"></a>

## Novidades

**Versão 0.7.2**, com o motor <!--motor-0.7.2-->FAVELA nativo (commit [`e7959c9`](motor-nativo/LEIA-ME-FAVELA.md)) e, de reserva, o **FAVELA-50** (commit [`2d17f32`](motor/LEIA-ME-FAVELA.md))<!--/motor-->:

- **Tequila 2.0.0 e seis consertos do Vodka Continued 1.1.6 Beta 2** no motor nativo: quedas, imagem, memória de vídeo e trabalho do processador.
- **Novo no F10:** ajustar ao meu PC, liberar memória da placa, câmera livre para fotos, sentir o asfalto no DualSense e o path tracing VIPT, que vem desligado.
- **Não foi aberta por nós no jogo antes de publicar**, e ainda não medimos esta versão. Não prometemos mais FPS.
- **O jogo é preparado de novo, uma vez**, de meia hora a algumas horas. O lançador avisa, e o botão JOGAR vira PREPARAR até ficar pronto.
- **Deu problema?** Em Configurações, clique em **Voltar à versão anterior**, ou instale a [0.7.1](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.1) ou a [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) por cima. Depois mande um relato.
- **Motor de reserva:** o mesmo da 0.7.0.

Na 0.7.1:

- **Consertos do Tequila 1.0.1 e 1.1.0 e melhorias do Tequila-FPS** no motor nativo: imagem, memória de vídeo, quedas e trabalho do processador.

<details>
<summary>O que veio na 0.7.0</summary>

- **Motor nativo de PC:** o jogo roda direto em DirectX 12, com os shaders preparados antes de jogar.
- **Mais rápido na cidade cheia:** 28,7 ms por quadro, contra 39,4 ms da 0.6.33, e o 1% pior caiu pela metade. Foi com uma montagem anterior do motor nativo, num só PC; a final não foi comparada de novo.
- **A primeira preparação demora**, de meia hora a algumas horas, e pede uns 11 GB livres; depois é rápido. O motor anterior vem junto, como reserva.
- **F10 novo**, no desenho do FAVELA: busca, fotos de comparação e os quadros por segundo no topo.
- **Meu controle:** o seu controle em desenho grande, com o que cada botão faz.
- **Janelinha com 148 mods** por cima do jogo. Os mods novos passaram nos testes automáticos, mas ainda não foram vistos no jogo um por um.
- **Aviso de foto** no alto da tela, também em HDR.
- **Trazer saves** ficou mais seguro com o outro programa aberto.
- **Online:** só por sala própria e convite. **AMD e Intel:** sem teste; só testamos numa NVIDIA.

</details>

<details>
<summary>O que veio na 0.6.33</summary>

- **Cada personagem com a mesma voz, sempre:** ao ler as legendas em voz alta, Jason tem a dele, Lucia tem a dela, e os outros dividem as que sobram. Um clique no lançador baixa as quatro vozes (perto de 280 MB), que só falam português. A da Lucia (Dii, da TigreGotico, CC BY-NC-ND 4.0) é só para uso pessoal, sem fins comerciais.
- **Velocidade de leitura corrigida:** acima de 110%, a leitura agora fica bem perto da velocidade escolhida.
- **Proteções contra quedas e travamentos:** mais espaço e mais cuidado nos pontos em que o jogo fechava com a cidade cheia. Passaram nos nossos testes automáticos; ainda não foram provadas numa partida longa.
- **Memória de shaders da NVIDIA automática:** 2 GB, ou 1 GB em placa com menos de 12 GB, com a sua permissão no Windows. Dá para desfazer.
- **Ray tracing médio mais completo:** mais objetos em movimento nos reflexos e nas sombras, no modo Series X e em placas com mais de 10 GB. Usa mais memória de vídeo e ainda não foi medido.
- **Mods e online atualizados**, e menos pausas no menu F10.

</details>

<details>
<summary>O que veio na 0.6.32</summary>

- **Compute assíncrono do jogo (experimental, desligado):** opção nova para quem quiser testar — variável de ambiente `LARP_TITLE_ASYNC_COMPUTE=1`. No nosso teste, o tempo por quadro não mudou e a variação piorou: não é ganho de desempenho.
- **Correções da 0.6.31 incluídas:** o jogo fechando sozinho e os prédios pretos no ray tracing Baixo, para quem vem da 0.6.30 ou de antes.

</details>

<details>
<summary>O que veio na 0.6.31</summary>

- **Sem fechar sozinho no meio da partida:** a fila interna de conclusão foi destravada; no teste de 480 segundos no posto, nenhum congelamento e nenhuma queda.
- **Prédios pretos no ray tracing Baixo:** a correção entrou nesta versão; a verificação em jogo segue em andamento.
- **Só correções:** nada muda na imagem nem nas opções gráficas; o desempenho medido é o da 0.6.30.

</details>

<details>
<summary>O que veio na 0.6.30</summary>

- **Motor mais rápido:** 4,5 a 5 ms a menos por quadro em cenas paradas, em 4K com tudo no Ultra, medido em um só PC. Com a cidade cheia, esse PC ainda fica entre 20 e 25 FPS.
- **Controle certo no Início:** o seu controle aparece com o nome e o desenho dele.

</details>

<details>
<summary>O que veio na 0.6.29</summary>

- **Fotos de comparação** ao lado das opções, no lançador e no F10.
- **Seu controle desenhado**, com cada botão clicável: DualSense, Xbox, teclado e mouse e outros.
- **Telas refeitas:** Início, Desempenho, Saves, Conquistas, Mods, Online, Builds, Requisitos e Perguntas comuns.

</details>

<details>
<summary>O que veio na 0.6.28</summary>

**Novo**

- **Som do jogo** (aba Controle do lançador e F10 > Controle): escolha em que saída o jogo toca e quantas caixas usar (automático, estéreo, 2.1, 5.1 ou 7.1).
- **Menu F10 refeito:** cada aba agora tem títulos por assunto, a opção que não faz efeito fica apagada e diz o motivo, e a que só vale ao reabrir o jogo avisa na própria linha.
- **Formato da tela** (aba Jogar e F10 > Tela e FPS): escolha entre 16:9, 16:10, 21:9, 32:9, 3:2 e 4:3, com dez tamanhos novos, como 5120x2160, 3840x1080 e 2880x1920.
- **Voz que lê as legendas** (aba Jogar e F10 > Controle), desligada de fábrica: uma voz lê cada legenda assim que ela aparece, no idioma dos textos do jogo.
- **Aba Mods:** o lançador agora sabe instalar com um clique 180 dos 291 mods do catálogo; antes eram 99.

**Corrigido**

- **O som não vai mais para o DualSense quando você liga o cabo.**
- **Voltar do mapa com geração de quadros da NVIDIA:** a geração agora espera 0,3 segundo antes de religar depois do mapa, da pausa e do carregamento.
- **Objetos que podiam sumir:** corrigido um erro que podia deixar de desenhar tudo o que usasse certos materiais.
- **O lançador oferece a volta** se a versão nova não abrir: depois de duas tentativas seguidas sem a janela do jogo aparecer, ele pergunta se você quer usar o motor da versão anterior.
- **Iluminação global em Ultra agora é Ultra de verdade.**

**Experimental, desligado de fábrica**

- **Cortes de tempo do processador e da placa:** mais de vinte mudanças novas no preparo e no envio dos quadros, na geometria, nos shaders e no ray tracing; **sete delas, todas do processador, já saem ligadas**.
- **Ajustes por marca de placa e de processador (AMD, Intel e NVIDIA):** estes ligam sozinhos, só nas peças a que servem, e não foram testados nelas.
- **Consertos em teste:** rosto escuro com maquiagem, pontos soltos nos reflexos da água e no asfalto, clarões no cabelo, janelas distantes piscando e engasgo ao salvar.
- **Limite de espera do Reflex** e **F9 em níveis** continuam como opção, desligados de fábrica.

</details>

**A primeira preparação desta versão é longa:** de meia hora a algumas horas, uma vez só.

Tudo o que mudou está nas [notas da versão](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.2) e no [histórico](CHANGELOG.md).

<a id="problemas"></a>
<a id="relatar"></a>

## Deu problema?

Veja primeiro as [Perguntas comuns](docs/PERGUNTAS-COMUNS.md). Se não resolver, clique em **Reportar problema** no lançador: ele mostra tudo o que vai antes de enviar, e não pede conta no GitHub. Você também pode [abrir um relato aqui](https://github.com/lucasmulte/FAVELA/issues/new/choose).

Dúvidas? [Entre no Discord](https://discord.gg/cEvWbuRT9K).

<a id="privacidade"></a>

## Privacidade

- **Os seus saves nunca são enviados** ao projeto.
- **Registros das partidas** só vão se você deixar, já sem o seu nome, as suas pastas, IP ou e-mail. Você escolhe na instalação e pode desligar depois.
- **Reportar problema** só envia com o seu clique, depois de mostrar o conteúdo.
- O contador **"online agora"** manda só um número aleatório e pode ser desligado. O **FPS da comunidade** vem desligado.

O que vai e o que não vai, item por item: [Perguntas comuns](docs/PERGUNTAS-COMUNS.md#o-favela-envia-o-registro-das-partidas).

<a id="apoie"></a>

## Apoie o projeto

O FAVELA é grátis para todos e continua assim. Se quiser ajudar, é opcional e vale qualquer valor. O apoio ajuda a pagar as ferramentas de IA que usamos para corrigir erros, melhorar o desempenho e lançar atualizações. Quem apoia usa o mesmo FAVELA que todo mundo.

<p>
  <a href="https://livepix.gg/playmulte"><img alt="Apoiar com Pix, pelo LivePix" src="https://img.shields.io/badge/Apoiar%20com%20Pix-LivePix-0f766e?style=for-the-badge&logo=pix&logoColor=white"></a>
  <a href="https://ko-fi.com/favelaa"><img alt="Apoiar pelo Ko-fi, de qualquer país" src="https://img.shields.io/badge/De%20qualquer%20pa%C3%ADs-Ko--fi-a34115?style=for-the-badge&logo=kofi&logoColor=white"></a>
</p>

## Créditos e licenças

O motor é **GPL-3.0-or-later** e existe graças a projetos livres da comunidade: VIctory, larp, ReLarpory, Darner, VODKA e muitos outros. **Todos os nomes, com o que cada um trouxe, estão em [CREDITOS.md](CREDITOS.md) e, para os lugares do benchmark, em [motor/CREDITOS.md](motor/CREDITOS.md).**

<!--creditos-versao-->
Da 0.6.28 à 0.6.30: zeldapkmn, Darner, VIda, VI-Patch de ZiZc3, VGLALALA, aqu1nex, larp-nerr, larpcity e skuza-oss/vodka; nos lugares do benchmark, AvixWinner, kylepelham, gtadb.org e Open GTA 6 Map (CC BY 4.0). Novos: larp-more-better e Beer; o VODKA 0.9.0 e quem fez cada conserto trazido dele; VI-Ultrawide de outcome (formato da tela); Larp Universal Rain Fix de KetcappDev, com Enlil, kGierek e CUWF (chuva); VISE de letilav0 (legendas); VIctory Bogdy (ajustes por marca); PengVIn; Kelvaroq; e VIrage. Na 0.6.33: PengVIn, Darner, VODKA e vodka-continued, Tequila, Leonida, QFV, LarpCity, LarpSandwich e champagne, larp-more-better, NEAT e Clancy; vozes do Piper (Rhasspy) e da TigreGotico, publicada pela OpenVoiceOS; ViceHook, FasterMP, AVIator e PortWatch. Desde a 0.7.0, o motor nativo: Tequila (recompdev), Tequila-FPS (Skalle-Per), Vodka Continued (ClemEsBot1), Mandy (Leonida), PengVIn, Darner, VODKA, NEAT, Clancy, Hustler AMD, kelvaroq, Suspect, Xiaohu Native, larpcity, WingVIn, XTrainerVI, ReVIctory, VilocityMod, ScriptHook VI (modpapi) e VISE (letilav0).<!--/creditos-versao-->

O código que corresponde ao instalador está em [`motor-nativo/`](motor-nativo/) e, o do motor de reserva, em [`motor/`](motor/), cada um no commit indicado no seu `LEIA-ME-FAVELA.md` ([nativo](motor-nativo/LEIA-ME-FAVELA.md), [reserva](motor/LEIA-ME-FAVELA.md)). O lançador é distribuído em binário, com os termos na pasta `licenses` da instalação. Os componentes da NVIDIA (DLSS, Reflex, Streamline) e da AMD (FidelityFX) são oficiais e seguem as licenças deles. A fonte Manrope usa a SIL OFL 1.1.

## Aviso legal

Este repositório e o instalador **não contêm arquivo, código, arte, chave ou captura de tela de nenhum jogo**. O FAVELA não descriptografa nada nem contorna proteção. A tabela BCPack, usada para abrir parte das texturas, não vem no instalador: o lançador a baixa da página de versões. Não usamos marca ou arte oficial, e **não há vínculo, apoio ou aprovação** de fabricante de console, estúdio ou publicadora. Use apenas uma cópia obtida legalmente. As leis variam entre países; isto não é aconselhamento jurídico.
