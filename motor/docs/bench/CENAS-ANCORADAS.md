# Régua por cenas (`LARP_BENCH_ROUTE` com `ancora`)

O mesmo save pode cair em estados diferentes (6400 desenhos por quadro numa corrida, 2000 na
outra), e aí o A/B não mede nada. Uma cena ancorada põe o personagem num ponto, segura-o ali,
para a câmera, trava hora e clima, lê tudo de volta e só então mede. Se algo não está como a
rota pede, a cena não vale e o motivo fica escrito.

**Estado (19/12/2026): testado só em testes unitários. Nenhuma corrida no jogo ainda.** Nunca
foram provados no jogo: a câmera de script, os comandos de interior, o rumo e as densidades. O
motor já teve provas do resto: executor de scripts, clima, relógio e leitura de posição.

## Rodar

```
LARP_BENCH_ROUTE=<repo>\docs\bench\cenas-ancoradas-v1.json
LARP_DATA_DIR=<cópia nova dos dados do jogador>      obrigatório
LARP_BENCH_OUT=<pasta do braço>                      uma por braço
LARP_AUTO_START=1
```

- Não desligue os mods (`LARP_MODS=0`) nem o executor (`LARP_MODS_SCRIPT=0`): clima, relógio e
  câmera passam por eles. Não ligue `LARP_PREVIEW_CAPTURE` nem `LARP_MODS_PROVA`.
- O save tem de começar a pé. Num veículo, a âncora recusa e a corrida acaba com 45.
- A janela fica na frente o tempo todo. Foco perdido ou pausa invalida a cena.
- Copie os dados de novo a cada braço: o save automático pode gravar o personagem na âncora.
- Não use `LARP_CAPTURE` junto: as capturas são da rota e saem depois dos segundos medidos.
- O motor encerra sozinho. Para interromper, crie o arquivo `cancel` na pasta de saída.
- Cada cena leva `assentar_s` + `duracao_s` (45 + 30 s nas rotas de exemplo), com cache quente.

Primeira prova: rode `cenas-ancoradas-v1.json` uma vez e olhe as capturas. Se sair com 41 e
"camera: reserva" ou com 44, a câmera de script não funcionou: use
`cenas-ancoradas-vista-jogo-v1.json`, que só depende de mover o personagem (a câmera de jogo
fica atrás dele e o resultado registra onde ela parou).

## Código de saída

| Código | Estado | O que fazer |
|---|---|---|
| 40 | todas as cenas valem | comparar |
| 41 | alguma não vale, ou a câmera foi a reserva | ler `motivo`; não comparar a cena ruim |
| 42 | interrompida (foco, pausa, cena mudou, `cancel`) | repetir o braço |
| 43 | não pôde rodar (rota errada, sem cópia dos dados, sem mundo) | corrigir |
| 44 | nenhuma câmera | usar a rota `vista-jogo` |
| 45 | **cena não alcançada**: lugar, interior, hora ou clima | ler `ancora.motivo` da cena |

Com 45 a corrida para na primeira cena não alcançada. `LARP_BENCH_CONTINUAR=1` segue para as
outras cenas e ainda sai com 45.

## O que sai

- `resultado.json`, por cena em `cenas[]`:
  - `estado` (`valida`, `nao_medida`, `invalida`) e `motivo`;
  - `estatisticas.tempo_quadro_ms`: `mediana`, `p90`, `p99` (o P99 pede 100 quadros);
  - `estatisticas.desenhos_por_quadro`: `mediana`, `p90`, `media`, `min`, `max`;
  - `ancora.pedida`, `ancora.alcancada`, `ancora.inicio` e `ancora.fim`: posição e rumo reais do
    personagem, chão, interior, sala, câmera que renderizou e a rotação dela;
  - `relogio_lido`, `clima_lido`, `populacao_inicio`, `populacao_fim`, `capturas`.
- `quadros.csv`: um quadro por linha, com `desenhos` na última coluna.
- `capturas\<cena>-NN.png`; `<cena>-nao-alcancada-01.png` quando a cena falhou.
- Log (`larp_gpu::host`): `bench: route ... asked` prova que a variável pegou, `bench: anchor of
  <cena> reached` que a cena foi alcançada.

## Comparar

```
python -I scripts/bench-compara.py saida\A1\resultado.json saida\B1\resultado.json saida\B2\resultado.json saida\A2\resultado.json
```

O primeiro é a base. Antes de mostrar uma diferença como boa, ele confere validade, posição,
câmera, hora, clima e desenhos por quadro (até 3% de diferença, `--desenhos-pct`). Sai com 1 e
diz "NÃO COMPARÁVEL" quando os braços não são a mesma cena. Uma chave que muda o número de
desenhos de propósito precisa de `--desenhos-pct` maior.

Antes do primeiro A/B, rode A contra A: se as medianas diferem mais que o efeito procurado, a
régua ainda não serve para ele.

## Escrever uma cena

Uma cena ancorada é a cena da rota v1 (formato em `crates/larp-hle/src/bench/route.rs`) com:

| Campo | Padrão | |
|---|---|---|
| `ancora.jogador` | obrigatório | `[x, y, z]` do personagem, como no `pos=` da linha `observe` dos mods (o passo `obs` de `LARP_MODS_PROVA` a escreve) |
| `ancora.rumo` | livre | graus: 0 norte, 90 oeste |
| `ancora.tolerancia_m` | 0,5 | |
| `ancora.local` | não confere | `interior` ou `exterior` |
| `ancora.mostrar_jogador` | `false` | |
| `camera.fixa` | dos olhos do personagem | `pos`, `rumo`, `inclinacao`; `camera.chaves` faz um trajeto |
| `assentar_s` | 20 | aquecimento, contado desde que a cena foi alcançada |
| `assentar_max_s` | 4 × o aquecimento (mínimo 80) | depois disso a cena falha |
| `capturas` | 0 | até 20, depois da medida |
| `desenhos_esperados` | não confere | `[mínimo, máximo]` da mediana; preencha depois da primeira corrida boa |

`"vista": "jogo"` na rota dispensa a câmera de script; todas as cenas precisam de `ancora`.

As rotas de exemplo pedem densidade 0 de carros e pessoas, porque a população é sorteada a cada
corrida. Isso tira da medida o custo da rua cheia. Para medir esse custo, troque por `null` e
espere mais variação de desenhos.
