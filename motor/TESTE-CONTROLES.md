# Teste dos controles (branch favela/controles)

O que conferir no jogo depois desta build. Feche o jogo entre um teste e outro
quando trocar de variável. Os logs ficam no log normal do motor (procure as
frases entre aspas).

## 1. Teclado e mouse (LARP_MNK=1)

A pé:
- Clique esquerdo atira; desarmado, dá soco. Clique direito mira.
- Roda do mouse troca a arma (um passo por "clique" da roda).
- Abra o mapa da pausa, gire a roda várias vezes para dar zoom e feche com Esc:
  a arma NÃO pode trocar sozinha ao voltar. Faça o mesmo com o F1.
- Gire a roda e logo aperte Esc: o menu de pausa não pode trocar de aba sozinho.
- Espaço pula, Shift corre, Ctrl agacha, B ou botão do meio batem, F/E entram
  no carro, Q cobertura, Tab roda de armas, C olha para trás, T celular, M/V mapa.

Dirigindo:
- Espaço puxa o FREIO DE MÃO (faça uma curva derrapando). Não pode atirar.
- Q troca o rádio (D-pad esquerda). Não pode atirar.
- E buzina. W acelera, S freia/ré.
- Clique esquerdo atira de dentro do carro (drive-by), clique direito mira.

Mouse solto (F6, ou LARP_NATIVE_MOUSE=0):
- A pé, Z mira e X atira (só com o mouse solto; com o mouse preso são os cliques).

Canhoto (só se usar): ligue no Windows "Trocar botões primário e secundário".
O botão principal (o que fica à direita) deve atirar e o outro mirar. Se sair
trocado duas vezes (o principal mirando), avise: aí o Windows já entrega os
botões trocados e a correção deve sair.

Ícones dos botões: jogando com o DualSense e com o mouse parado na mesa, os
ícones devem continuar de PlayStation mesmo com a vibração tremendo a mesa.
Mexer o mouse de verdade passa para os ícones de teclado.

LARP_BINDINGS_ONLY=1 (só quem usa o próprio bindings.ini): dirigindo, o clique
esquerdo não pode acelerar nem o direito frear.

## 2. DualSense por USB (cabo)

Rode com LARP_DS_TRIGGERS=1, LARP_DS_HAPTICS=1, LARP_DS_SPEAKER=1,
LARP_HAPTICS_LOG=1 e, numa vez, LARP_MIX_PROBE=1.
- Sem Steam Input nem DS4Windows para o DualSense (eles viram controle de Xbox e
  o motor não abre o DualSense em LARP_DUALSENSE automático).
- Gatilhos adaptativos: mirar/atirar com arma, frear e acelerar no carro.
- Light bar: cor do jogo; com estrelas de procurado, pisca vermelho e azul.
- Hápticos: o log deve dizer "haptics: playing on the controller". Atire, bata o
  carro, ande em terreno ruim: os atuadores têm que vibrar com detalhe (não só o
  "motor" comum), também com a light bar piscando e os gatilhos ativos. Era
  aqui o defeito: cada relatório de luz/gatilho desligava os hápticos de áudio.
- Alto-falante do controle: o rádio da polícia (scanner) sai no controle.
- Telefone: faça uma ligação no jogo com LARP_MIX_PROBE=1 e mande o log; é
  assim que se acha o grupo de áudio da ligação (ainda não ligado ao controle).
- Se outro programa (DSX, DAW) segurar o áudio do controle, o log deve avisar
  UMA vez e depois esperar cada vez mais (até 60 s), sem encher o log.

## 3. DualSense por Bluetooth

- Funcionam: botões, gatilhos adaptativos (LARP_DS_TRIGGERS=1), light bar e
  vibração comum.
- NÃO funcionam ainda: hápticos de áudio e alto-falante (o Windows não cria o
  dispositivo de áudio por Bluetooth; o log diz "no 4-channel DualSense audio
  endpoint"). O envio pelos relatórios HID de Bluetooth existe agora atrás de
  chaves desligadas por padrão (`LARP_DS_BT_HAPTICS`, `LARP_DS_BT_SPEAKER`):
  veja `TESTE-DUALSENSE-BT.md`.
- Com a luz piscando (polícia) não pode haver atraso nos botões. Se a luz não
  pegar, o log diz "DualSense light bar setup rejected" uma vez e o controle
  segue normal.

## 4. Variáveis que o lançador passa (padrões no código)

| Variável | Padrão | O que faz |
|---|---|---|
| LARP_MNK | desligado | `1` liga teclado+mouse (o lançador já põe com a opção do mouse) |
| LARP_NATIVE_MOUSE | ligado | `0`: o mouse não gira a câmera nem é preso (Z/X viram gatilhos) |
| LARP_MOUSE_SENS | 0.0015 | sensibilidade da câmera (`[` e `]` ajustam no jogo) |
| LARP_MOUSE_INVERT_Y | desligado | `1` inverte o eixo vertical |
| LARP_WHEEL_SENS | 0.008 | mouse na roda de armas |
| LARP_LMB_MELEE | ligado | `0`: clique esquerdo desarmado não dá soco |
| LARP_MNK_BINDINGS | vazio | arquivo de teclas; vazio = bindings.ini da pasta do pacote ou de bin\, senão o padrão de PC |
| LARP_BINDINGS_ONLY | desligado | `1`: só as teclas do arquivo |
| LARP_PROMPTS | auto | `playstation`, `keys` ou `xbox` fixam os ícones |
| LARP_DUALSENSE | automático | `0` não lê PlayStation; `1` lê junto com Xbox; vazio só sem controle Xbox |
| LARP_DS_TRIGGERS | desligado | `1` gatilhos adaptativos do jogo (`2`/`3` são testes fixos) |
| LARP_DS_LIGHTBAR | vazio | cor fixa (`#RRGGBB`, `red`, `amber`, `magenta`, `white`) |
| LARP_DS_POLICE | ligado | `0`/`off`: a luz não pisca com a polícia |
| LARP_DS_HAPTICS | desligado | `1` hápticos de áudio (só USB) |
| LARP_DS_SPEAKER | desligado | `1` alto-falante do controle (só USB) |
| LARP_DS_SPEAKER_GROUPS | ScannerPos,ScannerFE,SpchDsp_* | grupos de áudio que vão ao alto-falante (`SpchDsp_*` = os 16 grupos da chamada) |
| LARP_HAPTICS_GAIN_DB | 8 | ganho dos hápticos (±24 dB) |
| LARP_SPEAKER_GAIN_DB | 0 | ganho do alto-falante (±24 dB) |
| LARP_MIX_PROBE | desligado | `1` registra os grupos de áudio (para achar o telefone) |
| LARP_HAPTICS_LOG | desligado | `1` log dos hápticos a cada 5 s |

Para ficar "como no PS5" sem configurar nada, o lançador deveria passar
LARP_DS_TRIGGERS=1, LARP_DS_HAPTICS=1 e LARP_DS_SPEAKER=1 quando houver um
DualSense (por Bluetooth os dois últimos só tentam achar o áudio e avisam uma
vez no log).
