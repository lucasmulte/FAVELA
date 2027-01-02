# Desempenho

*[English version](PERFORMANCE.md) · [Voltar ao início](../README.md)*

Todos os números abaixo são do nosso PC: notebook com **NVIDIA RTX 5090** e **Intel Core Ultra 9 290HX Plus**, em **4K**. Não temos medida em outro PC.

## A medida principal

<!--fps-detalhe-->
| Versão | Cena | Imagem | Geração de quadros | Resultado | 1% pior |
|---|---|---|---|---|---|
| 0.7.0, motor nativo | pesada, sempre a mesma | 4K, ray tracing, DLSS Equilibrado | desligada | **28,7 ms por quadro, cerca de 35 fps** | 33,0 ms |
| 0.6.33 | a mesma | a mesma | desligada | 39,4 ms por quadro, cerca de 25 fps | 65,2 ms |

Medido em 30/12/2026, numa varanda com a rua cheia, de dia. É a média de 2 partidas de cada versão, com outros programas abertos no PC. O motor nativo era uma montagem anterior à publicada; em 31/12, outra mais nova fez 29,3 ms na mesma varanda. A final não foi comparada de novo com a 0.6.33. A 0.7.1 e a 0.7.2 ainda não foram medidas. **1% pior** quer dizer que um quadro em cada cem demorou mais que isso.
<!--/fps-detalhe-->

- **Quadros do jogo** são os que o jogo desenha. São eles que contam aqui.
- **Geração de quadros** cria imagens extras entre os quadros do jogo. A tela mostra mais quadros, mas o jogo não fica mais rápido e o controle responde um pouco mais tarde. Quando citarmos um número com ela, vamos avisar.
- **Cena pesada** quer dizer um lugar em que o jogo roda pior que a média. Em lugares leves ele roda melhor.

## Numa partida comum

*Com o motor anterior, que hoje é a reserva. Ainda não temos esse número para o motor nativo.*

**Uma partida de verdade, que não é medida controlada:** em cerca de 4 h 20 de jogo livre nesse PC, com a 0.6.26, a mediana dos trechos de 5 segundos ficou perto de 30 ms por quadro, o p99 mediano perto de 36 ms (era perto de 49 numa partida da 0.6.25) e cerca de 10% dos trechos tiveram algum quadro acima de 50 ms (eram de 91% a 97%). Na maior parte da partida a geração de quadros estava em 2x fixo, não na dinâmica. Os lugares, a duração e parte dos ajustes eram diferentes; serve de indício, não de prova. Os números medidos são os dos itens acima. Nessa partida houve 1 congelamento e o som foi reaberto 4 vezes.

## O que a 0.6.26 mudou

*No motor anterior, que hoje é a reserva.*

**Menos travadinhas** (processadores sem a instrução `clzero`, como os Intel): cerca de uma vez por segundo, o jogo parava de 15 a 21 ms esperando uma consulta ao Windows. Agora o motor renova essa resposta antes, fora das tarefas do jogo. Medido em duas cenas, alternando com e sem a mudança: os quadros longos (acima de 1,3 vez a mediana) caíram de **49 em 3.620 para 5 em 3.716**, e o tempo dos piores quadros (p99) de **41 a 48 ms para 34 a 36 ms**. A média ficou na mesma faixa: uma cena cerca de 2 ms mais rápida, a outra 0,5 ms mais lenta. Em processador que tem `clzero`, nada muda.

**Geração de quadros dinâmica da NVIDIA com fila própria:** a entrega da imagem saiu da fila em que o jogo desenha, que ficava parada cerca de 4 ms por quadro. Medido com um par de passadas por cena: essa espera foi de 4,0 a 4,2 ms para 0, o atraso ficou de 3 a 5 ms menor e a mediana baixou de 0 a 1,6 ms, conforme a cena. Uma das passadas saiu inválida, então a medida está incompleta. Usa cerca de 100 MB a mais de memória de vídeo em 4K. Sem essa geração de quadros, nada muda.

## Como ganhar velocidade

*Os números desta parte foram medidos com o motor anterior.*

- **Mais rápido sem perder muito:** num PC com RTX 5090 de notebook em 4K, trocar quase tudo de Ultra para as opções de um perfil no estilo PS5 Pro tirou de 4 a 6 ms por quadro.
- **Limite de espera do Reflex** (aba DLSS e F10, só NVIDIA): em cenas pesadas tirou de 5 a 10 ms por quadro, mas **aumentou o atraso do controle de 6 a 17 ms**. Medido em um só PC, com poucas repetições.
- O jogo pede muito do **processador** e da **placa**. Se usar geração de quadros, o **Dinâmico (NVIDIA)** é o modo mais leve para o processador. Se aparecer um contorno em volta do personagem, use 2x fixo.
- Sem ray tracing o jogo pode ficar mais rápido, mas a luz ao ar livre sai errada, e não temos uma medida recente para mostrar.

## Meça o seu PC

O botão **BENCHMARK** do lançador mede sempre nos mesmos lugares, com os seus ajustes: **curto** (6 lugares, cerca de 7 minutos) ou **completo** (30 lugares, cerca de 28 minutos). O resultado fica só no seu PC.
