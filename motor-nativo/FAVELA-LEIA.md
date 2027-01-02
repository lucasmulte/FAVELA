# Motor FAVELA, parte nativa

Este programa roda o jogo como um programa do Windows, feito no PC de cada jogador a partir da cópia dele. Nada do jogo vem aqui dentro.

**De onde vem.** Tequila 1.1.0, commit 156812b6 (GPL-3.0-or-later), de recompdev, com o Tequila-FPS até a onda 6, commit 94215122 (GPL-3.0-or-later), de Skalle-Per. O Tequila, por sua vez, usa trabalho de muitos outros. Os créditos e avisos de todos estão em `LICENSE`, `CREDITS.md` e `ATTRIBUTION.md`; no `CREDITS.md` e no `ATTRIBUTION.md` só acertamos o que é nosso. O `D3D12Core.dll` é da Microsoft, com a licença dele em `licenses`.

**Licença.** GPL-3.0-or-later. O código completo desta versão é o do commit escrito no `VERSAO.txt`.

## O que mudamos

Em 30/12/2026, na cópia de prova:

- a tabela BCPack não está aqui: é lida do arquivo que `LARP_BCPACK_TABLES` indica;
- nenhum desbloqueador de geração de quadros é carregado, e nada é alterado dentro das bibliotecas da NVIDIA;
- a chamada que contorna a recusa da NVIDIA (DLSS 5) foi retirada;
- a lista pronta de pipelines (`more.pipelines`) foi retirada.

Em 30/12/2026, para entrar no FAVELA:

- nenhum save é apagado: a versão trocada vai para `.antigas` e o save apagado no jogo vai para `.apagadas`, dentro da pasta do save;
- com `FAVELA_PONTOS_DIR`, um ponto de restauração é feito antes da partida, durante e ao fechar;
- `LARP_SETTINGS_NAME` dá um arquivo de ajustes próprio, e `LARP_NATIVE_DIR` diz onde fica o que é feito neste PC;
- o motor comum que vem junto não é mais aberto: nem por falha, nem por escolha no menu. Quem diz isso ao lançador é a linha `RECUSA` e o código de saída, de 80 a 92 (`FAVELA_SEM_CLASSICO=0` volta ao jeito antigo, só para teste);
- tudo é preparado antes de jogar, por `prepare-shaders --native`. O arquivo `preparar.parar` pausa, e `estado` responde se está pronto;
- `LARP_ADAPTER` aceita também a placa por `VVVV:MMMM`;
- `fsr4_int8` funciona também com `LARP_FSR_PATH`;
- o programa do jogo se chama `favela-jogo.exe`, e os textos do menu usam o nome Motor FAVELA. Os mods continuam vendo `tequila.exe`.

Em 31/12/2026, ao subir a base do Tequila-FPS 0328ce9e para o 1.0:

- o AMD Anti-Lag 2 é só o nosso (opções `anti_lag` e `anti_lag_max_fps`); o interruptor `amd_anti_lag2` do Tequila 1.0 e o código dele saíram;
- o DLSS 5 continua trabalhando no tamanho inteiro (100%) por padrão. No Tequila 1.0 o padrão é 70%, e quem quiser escolhe;
- faltando memória na placa, as texturas não perdem definição sozinhas, como no Tequila 1.0; `LARP_VRAM_GUARD_MIPS=1` liga isso. O resto da proteção de memória ficou ligado;
- o botão do controle que abre o menu é só o `menu_chord`: as linhas `pad_menu` do Tequila contam apenas quando o menu da FAVELA está desligado;
- os programas que o Tequila 1.0 carrega para destravar geração de quadros (NVIDIA e Intel) e o OptiScaler não são carregados;
- as opções novas (HDR RenoDX, Dolby Vision, luz indireta estável, aviso da câmera) estão no F10 da FAVELA, em português.

Em 01/01/2027, ao subir a base para o Tequila 1.1.0 com o Tequila-FPS até a onda 6:

- a imagem de fábrica continua a da versão anterior nos pontos em que o Tequila 1.1.0 baixou ou mudou o padrão: textura no detalhe da tela com DLSS, FSR ou XeSS, textura que continua carregando ao dirigir rápido, modelos e pessoas em detalhe até 2x mais longe em 4K, água própria no Ray Reconstruction e PhotopicDRT no HDR RenoDX. O freio novo de memória do Tequila, para placa sem espaço, ficou junto. Para ter o jeito dele: `sharper_textures = off`, `LARP_MODEL_DETAIL=1`, `LARP_RR_WATER=0` e `hdr_tonemap = vanilla`;
- o mouse mais lento na luneta vem desligado; `LARP_SCOPE_LOOK=1` liga;
- o cabelo mais fino vem desligado, porque custa placa; `LARP_PC_RENDER_HAIR=1` liga;
- em placas RTX 50 o vidro quebrando não é desenhado, porque esse desenho trava a placa; `LARP_BROKEN_GLASS=1` desenha mesmo assim;
- o modelo automático do Ray Reconstruction passou a ser o D, que deixa menos rastro na pista e nas lanternas;
- `TEQUILA_FPS_ALL=0` desliga de uma vez as chaves do Tequila-FPS, para comparar. As vagas para as tarefas do jogo são as do Tequila 1.1.0 (`LARP_JOB_ROOM`), e não a `TEQUILA_JOB_ROOM_4X`;
- esta versão ainda não foi aberta no jogo por nós: passou pelos testes do código.

## Onde estão as mudanças

Quase tudo em arquivos nossos, para receber as atualizações do Tequila sem refazer: `apps/larp/src/native/favela.rs`; em `native/crates/tequila-pc/src`, `system/antigas.rs`, `system/pontos.rs`, `settings/nome.rs` e `settings/chaves.rs`; `native/crates/larp-core/src/marca.rs`; `scripts/favela-versao.py` e `scripts/favela-recursos.txt`; `docs/favela-chaves.json`.
