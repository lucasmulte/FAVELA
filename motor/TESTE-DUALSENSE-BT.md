# Teste do DualSense por Bluetooth (branch favela/dualsense-bt)

## O que muda nesta build

Por Bluetooth o Windows não cria um dispositivo de áudio para o DualSense, então
o caminho do USB (canais 3/4 para os hápticos e 1/2 para o alto-falante) não
existe. Esta build manda o som direto ao controle, dentro dos relatórios HID de
saída, do jeito que o PS5 faz por Bluetooth. Tudo fica **desligado por padrão**:
sem as variáveis abaixo, nada muda, e o USB continua igual com ou sem elas.

Ninguém testou isto num controle ainda. O formato saiu de três projetos que já
fazem isso (DS5Dongle, PadForge e SAxense) e foi conferido só em testes de
lógica. É possível que algum modo não funcione no seu controle; a ordem de
tentativas está mais abaixo.

## Antes de testar

- O DualSense tem que estar pareado por Bluetooth, sem cabo.
- Um DualSense por vez. Com dois por Bluetooth, só o primeiro recebe o som; o
  segundo assume quando o primeiro desconectar.
- Feche o Steam Input, o DS4Windows e o **DSX**. O DSX também manda áudio ao
  controle por Bluetooth, e os dois brigariam.
- Rode um jogo por vez e feche o jogo sempre que trocar de variável.
- Ligue também `LARP_HAPTICS_LOG=1`. A cada 5 s o log mostra uma linha
  "DualSense Bluetooth audio: levels".

## Modo 1: vibração compatível (o mais seguro)

Ligue `LARP_DS_BT_HAPTICS=rumble`.

**O que você vai sentir:** os sons hápticos do jogo (tiros, batidas, terreno,
passos) viram vibração nos dois motores comuns, somada à vibração normal do
jogo. É o "modo de vibração compatível" do PS5: funciona com o mesmo relatório
que já faz o controle vibrar hoje, mas é grosseiro, sem o detalhe dos
atuadores. O atuador esquerdo move o motor esquerdo (pesado) e o direito move o
motor direito (leve).

**O que você não vai sentir:** a textura fina dos hápticos de verdade.

No log, procure "DualSense Bluetooth audio: streaming" com
`rumble_haptics=true`. Na linha "levels", o campo `motors` mostra a força.
Se a vibração ficar forte ou fraca demais, ajuste `LARP_HAPTICS_GAIN_DB`
(padrão 8; tente 0 ou 14).

## Modo 2: hápticos HD (como no PS5)

Ligue `LARP_DS_BT_HAPTICS=1`, sem o `rumble`.

**O que você deve sentir:** os atuadores tocam o som háptico do jogo com
detalhe, como no PS5 e como já acontece por USB com `LARP_DS_HAPTICS=1`. A
vibração comum do jogo continua por cima.

O motor manda o relatório 0x32 a cada 10,7 ms e para depois de 2 s de silêncio.
Na linha "levels", `sent` deve ficar perto de 470 a cada 5 s enquanto houver
háptico tocando, e `failed` deve ficar em 0.

## Modo 3: alto-falante do controle

Some `LARP_DS_BT_SPEAKER=1` ao modo 2, ou use só ele.

**O que você deve ouvir:** o rádio da polícia (scanner) sai no alto-falante do
controle, e a TV continua tocando normalmente. Para escolher outros grupos de
áudio vale o mesmo `LARP_DS_SPEAKER_GROUPS` do USB.

Ao conectar, o log diz "DualSense audio route sent" uma vez. É o comando que
manda o som para o alto-falante.

Ajustes:
- `LARP_DS_SPEAKER_VOLUME` vai de 1 a 100 (padrão 100), no volume do próprio
  controle (1 a 100 vira 0x3D a 0x64). **0 desliga o alto-falante** (desde
  18/12): o motor não liga o som nem manda a rota. Só vale no Bluetooth; no
  USB quem manda é o volume do menu F10.
- `LARP_SPEAKER_GAIN_DB` vai de -24 a +24 (padrão 0), no som antes de sair.

**Confira o atraso dos botões numa perseguição.** Com o alto-falante e os
hápticos ligados, pegue estrelas de procurado até a luz da polícia piscar
(`LARP_DS_POLICE` vem ligado por padrão) com o scanner tocando, e dirija e
atire por um minuto. Os botões e os analógicos não podem atrasar nem
"engasgar". O áudio cede a vez: enquanto o controle recebe a luz, a vibração ou
os gatilhos, o motor não manda som naquele ciclo. Na linha "levels", o campo
`reader_yield` conta esses ciclos. Mande o log dessa perseguição e diga se os
botões atrasaram.

**Ao fechar o jogo**, a vibração tem que parar na hora e o som tem que voltar
para o fone do controle. Se o controle seguir vibrando ou o alto-falante
continuar ligado depois de fechar, anote.

**A ligação do celular sai no controle** (grupos `SpchDsp_*`, achados pela
sonda em 13/12). No PS5 é assim: o controle toca a voz de quem está do outro
lado da linha; a voz do seu personagem sai no fone ou na TV.

**Ligação "só no controle" (menu F10, opção desligada por padrão).** Por
padrão a voz da ligação é uma cópia: sai no controle e também no fone. Com
"só no controle", o motor cala no PC o que o controle toca (a ligação e, se
escolhido, o rádio da polícia) enquanto o controle está recebendo o som. Se o
controle sair no meio da ligação, ou parar de tocar, a voz volta ao fone em
até 0,15 s.

## Roteiro da sonda (T-S1)

Serve para confirmar quais grupos de áudio cada voz usa. Rode uma vez com
`LARP_MIX_PROBE=1` (ela só lê, não muda o som) e mande o log inteiro.

1. Abra o jogo com `LARP_MIX_PROBE=1`. A primeira linha "mix probe: the live
   mix groups" lista os grupos vivos no formato `#índice=nome:hash:Nch` (N é o
   número de canais).
2. Faça cada cena abaixo e anote a hora do relógio do Windows em que começou:
   - uma ligação Lucia ↔ Jason (anote quem você controla e quem está do
     outro lado);
   - o megafone da polícia numa perseguição;
   - o rádio de um carro tocando;
   - uma TV ligada dentro de casa;
   - o telefone de uma missão (uma ligação com o nome de quem liga na tela).
3. A cada segundo sai uma linha "mix probe" por grupo que soou, com `index`,
   `name`, `rms_db`, `peak_db`, `frames` e `channels`. Pela hora de cada
   cena dá para ver qual grupo acendeu.
4. Se alguma voz aparecer num grupo com mais de 2 canais (`channels` acima de
   2), avise: hoje o motor lê só os 2 primeiros.

Sem a sonda, o "achador" (`LARP_DS_SPEAKER_FIND=1`, desligado por padrão
desde 18/12) escreve uma linha quando um grupo fora da lista começa a soar,
com menos linhas que a sonda.

## Se não sentir ou não ouvir nada

Tente nesta ordem, fechando o jogo entre uma tentativa e outra, e anote o que
mudou:

1. `LARP_DS_BT_LEN=padded`: manda cada relatório no tamanho máximo do
   controle, 547 bytes. O motor já troca sozinho se o Windows recusar o tamanho
   exato logo de início; nesse caso o log diz "padded from now on".
2. `LARP_DS_BT_REPORT=36`: o alto-falante vai pelo relatório 0x36 em vez do
   0x35.
3. `LARP_DS_BT_NC=1`: só para o alto-falante, se ele estiver muito baixo.
4. `LARP_DS_BT_BUFFER=32`: menos atraso no alto-falante; o padrão é 48.
5. Se nada disso adiantar, volte para o modo 1 (`rumble`), que usa só o
   relatório que já funciona hoje.

Mande o log junto. Os campos da linha "levels" que mais ajudam são:
- `sent`, `failed` e `queue_full` (relatórios perdidos com duas escritas
  ainda no ar);
- `reader_yield`, os ciclos cedidos ao controle (luz, vibração, gatilhos);
- `late_skipped`, os ciclos atrasados;
- `haptics_short` e `speaker_short`, quando faltou som no meio;
- `padded`.

Se aparecer "DualSense Bluetooth audio: stopped" com "every write failed for 2
s", o controle recusou todos os relatórios.

## Variáveis novas

| Variável | Padrão | O que faz |
|---|---|---|
| LARP_DS_BT_HAPTICS | desligado | `1` (ou `hd`): hápticos HD por Bluetooth. `rumble`: hápticos como vibração comum |
| LARP_DS_BT_SPEAKER | desligado | `1`: alto-falante do controle por Bluetooth |
| LARP_DS_BT_REPORT | 35 | `36` usa o relatório 0x36 para o alto-falante (o 0x39 não foi feito) |
| LARP_DS_BT_LEN | exact | `padded` grava 547 bytes; troca sozinho se o exato falhar |
| LARP_DS_BT_BUFFER | 48 | byte de buffer da sessão de áudio (16 a 255) |
| LARP_DS_SPEAKER_VOLUME | 100 | volume do alto-falante, de 1 a 100; 0 desliga o alto-falante |
| LARP_DS_SPEAKER_FIND | desligado | `1`: o achador de grupos de áudio escreve no log |
| LARP_DS_BT_NC | desligado | `1` liga o bit 0x08 na rota do alto-falante |

`LARP_HAPTICS_GAIN_DB`, `LARP_SPEAKER_GAIN_DB`, `LARP_DS_SPEAKER_GROUPS` e
`LARP_HAPTICS_LOG` valem para o Bluetooth do mesmo jeito que para o USB.
`LARP_DS_HAPTICS` e `LARP_DS_SPEAKER` continuam sendo só do USB.

## O que ainda não se sabe (por isso está atrás de chave)

- Se o controle aceita o tamanho exato do relatório no Windows ou só os 547
  bytes.
- Se o alto-falante precisa do bit 0x08 (`LARP_DS_BT_NC`). Um projeto diz que
  sim e outro manda sem ele.
- Em qual canal o alto-falante toca. O motor manda o mesmo som, em mono, nos
  dois.
- Se a vibração comum corta os hápticos HD por Bluetooth, como acontece por
  USB. O motor faz como no USB: só liga a vibração emulada enquanto um motor
  gira.
- O relatório 0x39, que leva dois quadros por vez, não foi feito.
