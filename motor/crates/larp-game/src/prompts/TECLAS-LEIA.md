# Teclas desenhadas nas dicas do jogo (17/12/2026)

As dicas de teclado e mouse do jogo (`key_caps` em `prompts.rs`) desenham, no lugar das letras, os desenhos do kit do Codex: `X:\favela\launcher\assets\ui\teclas\tecla-*.svg` (entregas F10 1 e 2). Os contornos ficam embutidos no programa, em `prompts/teclas.rs`. O jogo não lê o kit e não lê PNG.

- **Quais:** a lista e o arquivo de cada uma estão em `Tecla::file` (`prompts.rs`). Esc, Ctrl e Alt usam as versões `-evenodd` da entrega 2 (um path só, com os vazios das letras). Os arquivos sem sufixo, em nonzero, têm contornos sobrepostos e não entram. A `tecla-tampa` também não entra, porque a tampa da dica é desenhada pelo motor (`cap()`).
- **Letras e números** continuam escritos com a fonte do Windows (Segoe UI). Uma dica que mistura desenho e letra (por exemplo, Espaço e 5 na mesma tampa) sai toda escrita, com o texto antigo de cada tecla (`Tecla::text`).
- **Tamanho:** sozinha, toda tecla usa a mesma escala, com a largura de 128 unidades ocupando o espaço do rótulo (`art_scale`). Por isso as teclas largas saem com a mesma altura, e as de 64 × 64 (setas e mouse) saem com essa mesma altura. Com quatro teclas (o direcional), elas ficam em duas linhas de duas.
- **Cor:** preto sobre a tampa branca, como antes. O `#FFF2E9` do SVG é ignorado.

## Como regenerar `teclas.rs`

Faça isso depois de uma entrega nova do Codex em `teclas\`. Nunca edite `teclas.rs` à mão.

```bash
LARP_F10_KIT='X:\favela\launcher\assets\ui' \
bash /d/GAME/integ/ferramentas-larp/vez.sh '<worktree>' '<alvo>' \
 "test --locked -p larp-game --lib --features larp-formats/external-tables --target x86_64-pc-windows-msvc -- --test-threads=1 --ignored prompts::svg::tests::regera_teclas"
```

Depois, rode os testes `prompts` com o mesmo `LARP_F10_KIT`. O `teclas_embutidas_batem_com_o_kit` confere a tabela contra o kit, e o `teclas_batem_com_o_png_do_kit` confere o desenho contra o PNG do kit (IoU ≥ 0,85 nas regras par-ímpar e nonzero). Sem `LARP_F10_KIT`, esses dois testes pulam.

## O que o conversor faz (`prompts/svg.rs`, só em teste)

1. Lê o `viewBox`, o `fill-rule` e o `d` de cada `path`, com os comandos `M L H V C Q A Z`, absolutos ou relativos.
2. Converte H e V em reta. Converte C e A em quadráticas, subdividindo até um erro de 0,25 unidade.
3. Fecha os contornos.
4. Reorienta cada contorno, porque o jogo preenche com um estilo só e confia na orientação (`gfx::shape`). O contorno cujo interior é cheio (dentro de um número par de outros contornos) fica no sentido horário, e o furo fica no anti-horário.
   - A contagem é votada por pontos logo dentro de cada aresta, com peso pelo comprimento. Assim, uma aresta comum com outro contorno não decide sozinha, como acontece no botão do `tecla-mouse-esq`, que encosta no furo do corpo em x = 19.
5. Grava com três casas decimais.

**Limite conhecido:** nos desenhos `tecla-mouse-esq`, `-dir`, `-4` e `-5`, o botão cheio passa por cima do anel do corpo em até cerca de 0,8 unidade, perto do canto de cima, onde a curva dele não acompanha a do furo. No par-ímpar, essa lasca fica vazia (o ponto está dentro de dois contornos). Com um estilo só, como o jogo desenha, ela fica cheia. Reorientar não desfaz sobreposição. A diferença é de 68 amostras em 14 mil (a 4 px por unidade) no esquerdo e no direito, e de 2 no 4 e no 5. Isso fica abaixo de um pixel na dica de 64 px. O teste aceita até 1% só nesses quatro. Se o Codex alinhar o botão com o furo, a diferença some.

## Testes

- **`orientacao_por_aninhamento`:** quadrados aninhados e um bloco encostado num furo.
- **`toda_tecla_cabe_na_celula`:** margem de pelo menos 8/64 da célula.
- **`capslock_tem_rotulo`.**
- **`vazios_aparecem_em_alt_del_pgup`:** as duas regras preenchem igual (menos a lasca dos botões do mouse), e cada furo deixa pixels vazios. Alt, Del e PgUp têm os seus furos.
- **`grade_de_teclas_20_e_64px`:**
  - com `LARP_F10_RENDER_DIR`, grava `teclas-20px.png` e `teclas-64px.png`;
  - confere a margem;
  - confere a tinta entre 15% e 60% da caixa do rótulo a 20 px;
  - confere a mesma escala para todas.
