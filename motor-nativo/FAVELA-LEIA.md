# Motor FAVELA, parte nativa

Este programa roda o jogo como um programa do Windows, feito no PC de cada jogador a partir da cópia dele. Nada do jogo vem aqui dentro.

**De onde vem.** Tequila-FPS 1.0, commit 582d2f7 (GPL-3.0-or-later), de Skalle-Per, sobre o Tequila 1.0, de recompdev, que por sua vez usa trabalho de muitos outros. Os créditos e avisos de todos estão em `LICENSE`, `CREDITS.md` e `ATTRIBUTION.md`; no `CREDITS.md` e no `ATTRIBUTION.md` só acertamos o que é nosso. O `D3D12Core.dll` é da Microsoft, com a licença dele em `licenses`.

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

## Onde estão as mudanças

Quase tudo em arquivos nossos, para receber as atualizações do Tequila sem refazer: `apps/larp/src/native/favela.rs`; em `native/crates/tequila-pc/src`, `system/antigas.rs`, `system/pontos.rs`, `settings/nome.rs` e `settings/chaves.rs`; `native/crates/larp-core/src/marca.rs`; `scripts/favela-versao.py` e `scripts/favela-recursos.txt`; `docs/favela-chaves.json`.
