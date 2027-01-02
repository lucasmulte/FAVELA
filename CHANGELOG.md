# Changelog / Histórico

Formato inspirado em [Keep a Changelog](https://keepachangelog.com/). O que mudou no **motor** em cada fase está também no `motor/CHANGELOG.md` (herdado dos projetos de origem).

## 0.7.2
Lançador 0.7.2 + motor <!--motor-0.7.2-->FAVELA nativo (commit [`e7959c9`](motor-nativo/LEIA-ME-FAVELA.md)) e, de reserva, o **FAVELA-50** (commit [`2d17f32`](motor/LEIA-ME-FAVELA.md))<!--/motor-->, GPL-3.0 (código-fonte: [nativo](https://github.com/lucasmulte/FAVELA/tree/v0.7.2/motor-nativo) e [reserva](https://github.com/lucasmulte/FAVELA/tree/v0.7.2/motor)).

Quem está na 0.6.25 ou mais nova atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Motor nativo de PC: o jogo roda direto em DirectX 12, com os shaders preparados antes de jogar.** Esta versão traz para ele o Tequila 2.0.0 e seis consertos do Vodka Continued 1.1.6 Beta 2.

### Leia antes de atualizar

- **Esta versão não foi aberta por nós no jogo antes de publicar.** Só rodamos os testes automáticos do código, e parte dos testes de imagem ficou de fora porque precisa da placa de vídeo livre. Se algo der errado, volte para a versão anterior e mande um relato pelo **Reportar problema**.
- **Ainda não medimos esta versão no jogo.** Não prometemos mais FPS.
- **O jogo é preparado de novo, uma vez.** O lançador percebe o motor novo sozinho, e o botão JOGAR vira PREPARAR. Clique nele: o jogo é preparado e abre no fim. Leva de meia hora a algumas horas e pode pedir até 11 GB livres. Dá para pausar e continuar.
- **O path tracing antigo saiu.** No lugar dele entrou o VIPT, que vem desligado. Quem usava o antigo precisa ligar o novo no F10.

### Como voltar

- No lançador, abra **Configurações** e clique em **Voltar à versão anterior**. O FAVELA guarda a versão que você tinha quando você atualiza pelo botão dele, e copia os seus saves antes de trocar.
- Ou instale a [0.7.1](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.1) por cima. A última que nós abrimos no jogo antes de publicar é a [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0). Saves, ajustes e mods ficam.
- Nos dois casos, o jogo é preparado mais uma vez.

### Menos quedas e travadas

- **Placa de vídeo presa em 100% na abertura**, com o jogo parado: corrigido.
- **Ray tracing mais seguro:** o motor confere de quem é cada pedaço de memória antes de usar ou soltar.
- **Quedas do próprio jogo:** entraram mais proteções, para objetos que somem no meio de um trabalho e para FPS alto.
- **Com muitos mods:** o jogo abre mesmo quando eles ocupam a parte da memória de que ele precisa.
- **Save cortado** quando o jogo saía da frente: corrigido.

### Imagem

- **O reflexo na água volta a aparecer** com a iluminação global no Ultra ou com o reflexo em detalhe total.
- **Água, cordas e chuva na velocidade certa** com FPS alto.
- **A sombra de portão aberto não pisca mais**, e as árvores não somem antes de a versão de longe aparecer.
- **Cabos de energia** na espessura certa, **chuva** sem pontinhos quebrados e **vidro debaixo da água** mais limpo.
- **Folhas finas e cordões de luz** mais nítidos com DLSS, e janelas de prédios distantes piscando menos.

### Memória e processador

- **Menos memória de vídeo:** um modo econômico liga sozinho em placas NVIDIA de até 12 GB, e o ray tracing e o cabelo ocupam menos.
- **Liberar memória da placa agora:** opção nova no F10, sem carregar o save de novo.
- **Menos trabalho para o processador** em animação, lâmpadas e ray tracing. Não medimos quanto isso rende.

### Novidades no F10

Quase tudo aqui vem desligado ou igual a antes. Você liga se quiser.

- **Ajustar ao meu PC:** testa o jogo na sua máquina e procura os ajustes mais bonitos para os quadros por segundo que você escolher. Uma linha desfaz tudo.
- **Câmera livre para fotos**, na tecla End: pare o mundo, voe, mude a hora e o clima.
- **Path tracing VIPT**, com quatro níveis e comparação lado a lado. Pede muito da placa.
- **DualSense:** sentir o asfalto, as pancadas e a porta do carro, e gatilho diferente para cada arma.
- **Qualquer controle:** gatilho gasto pode contar como apertado até o fim, e a vibração vai até 200%.
- **Lâmpadas calmas na água**, para quem usa o ray tracing máximo.
- **Geração de quadros 5x e 6x** na RTX 50. Se falhar, o jogo volta para 4x.
- **Posição do contador nos quatro cantos**, e escolha da tecla que abre o menu.

### Mudou de jeito

- As teclas a pé, ligadas no F5 dentro do carro, agora terminam quando você sai dele.

### Ainda não foi provado

- **Tudo desta lista, no jogo.** As melhorias vêm dos autores do Tequila e do Vodka Continued. Nós só rodamos os testes do código. O Vodka Continued 1.1.6 Beta 2 é versão de teste, e os autores avisam isso.
- **O path tracing VIPT** não passou no nosso teste sem placa de vídeo: o tempo acabou antes do fim.
- **Placas AMD e Intel, e processadores AMD:** sem teste nosso.
- **Online e co-op:** jogue pela sua própria sala ou por convite. Nesta versão, nada disso foi testado.
- O que já faltava provar na [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) e na 0.7.1 continua faltando.

Se o motor novo não abrir no seu PC, o lançador diz o motivo e usa o motor de reserva, que é o mesmo da 0.7.0.

### Obrigado a quem fez

Esta versão existe por causa do **Tequila**, de recompdev, do **Vodka Continued**, de ClemEsBot1, do **VIPT**, de noasden, e do **Tequila-FPS**, de Skalle-Per (GPL-3.0), e de todos que mandaram consertos para eles. Quem trouxe o quê está em [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

### Instalar

Baixe o `FAVELA-Setup-0.7.2.exe`. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor nativo, commit `e7959c9`. Motor de reserva **FAVELA-50**, commit `2d17f32`, sem mudança.

### ☕ Apoie o FAVELA

O FAVELA é grátis e continua grátis. Se ele fez seu jogo rodar melhor e você quiser ajudar a manter o trabalho, pode me pagar um café: https://ko-fi.com/favelaa. Obrigado!

### English

From 0.6.25 or newer, update with one click in the launcher. Saves, settings and mods stay as they are.

**A native PC engine: the game runs straight on DirectX 12, with the shaders prepared before you play.** This version brings it Tequila 2.0.0 and six fixes of Vodka Continued 1.1.6 Beta 2.

**Read before you update**

- **We did not open it in the game before publishing.** We only ran the automated tests of the code, and part of the picture tests was left out because they need a free graphics card. If something goes wrong, go back to the previous version and send us a report with **Report a problem**.
- **We have not measured this version in the game yet.** We do not promise more FPS.
- **The game is prepared again, once.** The launcher notices the new engine by itself, and the PLAY button becomes PREPARE. Click it: the game is prepared and opens when it is done. It takes from half an hour to a few hours and may need up to 11 GB free. You can pause and go on later.
- **The old path tracing is gone.** VIPT takes its place, and it is off by default. If you used the old one, turn the new one on in F10.

**How to go back**

- In the launcher, open **Settings** and click **Go back to the previous version**. FAVELA keeps the version you had when you update with its button, and copies your saves before it changes anything.
- Or install [0.7.1](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.1) over it. The last one we opened in the game before publishing is [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0). Saves, settings and mods stay.
- Either way, the game is prepared once more.

**Fewer crashes and hangs**

- **Graphics card stuck at 100% at the start**, with the game standing still: fixed.
- **Safer ray tracing:** the engine checks who owns each piece of memory before it uses it or lets it go.
- **Crashes of the game itself:** more guards, for objects that vanish while work is waiting for them and for high frame rates.
- **With many mods:** the game opens even when they take the part of memory it needs.
- **A save cut off** when the game was put aside: fixed.

**Picture**

- **Reflections in water are back** with global illumination on Ultra or reflections in full detail.
- **Water, ropes and rain at the right speed** at high frame rates.
- **The shadow of an open gate no longer flickers**, and trees no longer vanish before their distant version appears.
- **Power cables** have the right thickness, **rain** has no broken dots, and **glass under water** is clearer.
- **Thin leaves and light ropes** are sharper with DLSS, and windows in far buildings flicker less.

**Memory and processor**

- **Less video memory:** a saving mode turns itself on with NVIDIA cards of up to 12 GB, and ray tracing and hair take less.
- **Free the card's memory now:** a new choice in F10, without loading the save again.
- **Less work for the processor** in animation, lamps and ray tracing. We have not measured what it gives.

**New in F10**

Almost everything here is off, or the same as before, until you change it.

- **Fit to my PC:** tests the game on your machine and looks for the best-looking settings for the frame rate you choose. One row undoes it all.
- **Free camera for photos**, on the End key: stop the world, fly, change the hour and the weather.
- **VIPT path tracing**, with four levels and a side-by-side comparison. It asks a lot of the card.
- **DualSense:** feel the road, the hits and the car's door, and a different trigger for each weapon.
- **Any controller:** a worn trigger can count as fully pressed, and vibration goes up to 200%.
- **Calmer lamps in water**, for those who use maximum ray tracing.
- **Frame generation at 5x and 6x** on RTX 50. If it fails, the game goes back to 4x.
- **The counter in any of the four corners**, and a choice of the key that opens the menu.

**Works differently now**

- The on-foot keys, turned on with F5 inside a car, now end when you leave it.

**Not proven yet**

- **Everything on this list, in the game.** The improvements come from the authors of Tequila and Vodka Continued. We only ran the tests of the code. Vodka Continued 1.1.6 Beta 2 is a test version, and its authors say so.
- **VIPT path tracing** did not pass our test without a graphics card: time ran out before it ended.
- **AMD and Intel graphics cards, and AMD processors:** not tested by us.
- **Online and co-op:** play in your own room or by invitation. None of it was tested in this version.
- What was still to be proven in [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) and in 0.7.1 still is.

If the new engine does not open on your PC, the launcher says why and uses the reserve engine, which is the same as in 0.7.0.

**Thanks to those who made it**

This version exists because of **Tequila**, by recompdev, **Vodka Continued**, by ClemEsBot1, **VIPT**, by noasden, and **Tequila-FPS**, by Skalle-Per (GPL-3.0), and of everyone who sent them fixes. Who brought what is in [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

**Install**

Download `FAVELA-Setup-0.7.2.exe`. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Native engine, commit `e7959c9`. Reserve engine **FAVELA-50**, commit `2d17f32`, unchanged.

**☕ Support FAVELA**

FAVELA is free and stays free. If it made your game run better and you want to help keep the work going, you can buy me a coffee: https://ko-fi.com/favelaa. Thank you!

## 0.7.1
Lançador 0.7.1 + motor FAVELA nativo (commit [`32e435d`](https://github.com/lucasmulte/FAVELA/tree/v0.7.1/motor-nativo)) e, de reserva, o **FAVELA-50** (commit [`2d17f32`](https://github.com/lucasmulte/FAVELA/tree/v0.7.1/motor)), GPL-3.0 (código-fonte: [nativo](https://github.com/lucasmulte/FAVELA/tree/v0.7.1/motor-nativo) e [reserva](https://github.com/lucasmulte/FAVELA/tree/v0.7.1/motor)).

Quem está na 0.6.25 ou mais nova atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Motor nativo de PC: o jogo roda direto em DirectX 12, com os shaders preparados antes de jogar.** Esta versão traz para ele os consertos do Tequila 1.0.1 e 1.1.0 e as melhorias novas do Tequila-FPS.

### Leia antes de atualizar

- **Esta versão não foi aberta por nós no jogo antes de publicar.** Só rodamos os testes automáticos do código, e parte dos testes de imagem ficou de fora porque precisa da placa de vídeo livre. Se algo der errado, volte para a 0.7.0 e mande um relato pelo **Reportar problema**.
- **Ainda não medimos esta versão no jogo.** Não prometemos mais FPS.
- **O jogo é preparado de novo, uma vez.** O lançador percebe o motor novo sozinho, e o botão JOGAR vira PREPARAR. Clique nele: o jogo é preparado e abre no fim. Leva de meia hora a algumas horas e pode pedir até 11 GB livres. Dá para pausar e continuar.

### Como voltar para a 0.7.0

- No lançador, abra **Configurações** e clique em **Voltar à versão anterior**. O FAVELA guarda a 0.7.0 quando você atualiza pelo botão dele, e copia os seus saves antes de trocar.
- Ou instale a [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) por cima. Saves, ajustes e mods ficam.
- Nos dois casos, o jogo é preparado mais uma vez.

### Imagem

- **Brilhos fortes** não estouram mais em volta das luzes.
- **Postes iluminam a rua de longe** à noite.
- **Menos rastro em carros e na pista** com o Ray Reconstruction no automático.
- **Menos pontinhos** em folhas, cabelo e sombras com DLSS.
- **Luz mais firme nas lojas:** os produtos nas prateleiras não fazem mais a luz em volta piscar.
- **Plantas piscam menos à noite**, com a luz indireta estável ligada.
- **Ondas na água rasa** na velocidade certa acima de 30 FPS.
- **A chuva não começa mais** com o céu ainda limpo, se você usa o conserto da chuva.

### Menos quedas e travadas

- Duas quedas com veículos e uma ao se teleportar foram corrigidas.
- **RTX 50:** o efeito de vidro quebrando que podia travar a placa fica desligado.
- **Placas AMD:** as sombras das lâmpadas por ray tracing ficam no nível baixo, porque acima dele a placa podia travar.
- **Dirigir rápido:** as texturas novas entram aos poucos, e as que você está vendo entram primeiro.
- **Pouca memória de vídeo:** ajuste próprio para placas de 4 GB, e placas de 12 GB guardam mais texturas prontas.
- **Preparo dos shaders:** se o driver recusar tudo, ele para e diz o que fazer, em vez de recomeçar sem fim.

### Processador

- Entraram as melhorias novas do **Tequila-FPS**, que tiram trabalho do processador. Segundo o autor, elas não mudam a imagem. Ele mediu, numa RTX 4090 com Ryzen, menos quadros lentos que no Tequila 1.0.0. É a medida dele, na versão dele, não a nossa.

### Menus

- **Profundidade de campo só nas cenas:** opção nova no F10.
- **Modo foto:** os painéis do FAVELA somem da tela e da foto, e a imagem mantém a qualidade do jogo.
- **Sair do jogo**, no menu de pausa, abre a pergunta do próprio jogo.
- **Exportar ajustes:** o arquivo leva a data e a hora, e um não apaga o outro.

### Ainda não foi provado

- **Tudo desta lista, no jogo.** Os consertos vêm dos autores do Tequila e do Tequila-FPS. Nós só rodamos os testes do código.
- **Placas AMD e Intel, e processadores AMD:** sem teste nosso.
- **Online e co-op:** jogue pela sua própria sala ou por convite. Nesta versão, nada disso foi testado.
- O que já faltava provar na [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) continua faltando.

Se o motor novo não abrir no seu PC, o lançador diz o motivo e usa o motor de reserva, que é o mesmo da 0.7.0.

### Obrigado a quem fez

Esta versão existe por causa do **Tequila**, de recompdev, e do **Tequila-FPS**, de Skalle-Per (GPL-3.0), e de todos que mandaram consertos para eles. Quem trouxe o quê está em [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

### Instalar

Baixe o `FAVELA-Setup-0.7.1.exe`. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor nativo, commit `32e435d`. Motor de reserva **FAVELA-50**, commit `2d17f32`, sem mudança.

### ☕ Apoie o FAVELA

O FAVELA é grátis e continua grátis. Se ele fez seu jogo rodar melhor e você quiser ajudar a manter o trabalho, pode me pagar um café: https://ko-fi.com/favelaa. Obrigado!

### English

From 0.6.25 or newer, update with one click in the launcher. Saves, settings and mods stay as they are.

**A native PC engine: the game runs straight on DirectX 12, with the shaders prepared before you play.** This version brings it the fixes of Tequila 1.0.1 and 1.1.0 and the new improvements of Tequila-FPS.

**Read before you update**

- **We did not open it in the game before publishing.** We only ran the automated tests of the code, and part of the picture tests was left out because they need a free graphics card. If something goes wrong, go back to 0.7.0 and send us a report with **Report a problem**.
- **We have not measured this version in the game yet.** We do not promise more FPS.
- **The game is prepared again, once.** The launcher notices the new engine by itself, and the PLAY button becomes PREPARE. Click it: the game is prepared and opens when it is done. It takes from half an hour to a few hours and may need up to 11 GB free. You can pause and go on later.

**How to go back to 0.7.0**

- In the launcher, open **Settings** and click **Go back to the previous version**. FAVELA keeps 0.7.0 when you update with its button, and copies your saves before it changes anything.
- Or install [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) over it. Saves, settings and mods stay.
- Either way, the game is prepared once more.

**Picture**

- **Bright highlights** no longer blow out around lights.
- **Street lamps light the road from afar** at night.
- **Less ghosting on cars and on the road** with Ray Reconstruction on automatic.
- **Fewer dots** in leaves, hair and shadows with DLSS.
- **Steadier light in shops:** goods on the shelves no longer make the light around them flicker.
- **Plants flicker less at night**, with steady indirect light on.
- **Waves in shallow water** move at the right speed above 30 FPS.
- **Rain no longer starts** under a sky that is still clear, if you use the rain fix.

**Fewer crashes and stutters**

- Two crashes with vehicles and one when teleporting are fixed.
- **RTX 50:** the breaking glass effect that could hang the card is off.
- **AMD cards:** ray-traced lamp shadows stay at the low level, because above it the card could hang.
- **Driving fast:** new textures come in little by little, and the ones you are looking at come first.
- **Little video memory:** a setting of its own for 4 GB cards, and 12 GB cards keep more textures ready.
- **Shader preparation:** if the driver refuses everything, it stops and says what to do, instead of starting over without end.

**Processor**

- The new improvements of **Tequila-FPS** are in. They take work off the processor and, according to its author, do not change the picture. The author measured fewer slow frames than in Tequila 1.0.0, on an RTX 4090 with a Ryzen. That is their measurement, in their version, not ours.

**Menus**

- **Depth of field in cutscenes only:** a new choice in F10.
- **Photo mode:** FAVELA's panels leave the screen and the photo, and the picture keeps the quality of play.
- **Exit game**, in the pause menu, opens the game's own question.
- **Exporting settings:** the file carries the date and time, and one does not overwrite another.

**Not proven yet**

- **Everything on this list, in the game.** The fixes come from the authors of Tequila and Tequila-FPS. We only ran the tests of the code.
- **AMD and Intel graphics cards, and AMD processors:** not tested by us.
- **Online and co-op:** play in your own room or by invitation. None of it was tested in this version.
- What was still to be proven in [0.7.0](https://github.com/lucasmulte/FAVELA/releases/tag/v0.7.0) still is.

If the new engine does not open on your PC, the launcher says why and uses the reserve engine, which is the same as in 0.7.0.

**Thanks to those who made it**

This version exists because of **Tequila**, by recompdev, and **Tequila-FPS**, by Skalle-Per (GPL-3.0), and of everyone who sent them fixes. Who brought what is in [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

**Install**

Download `FAVELA-Setup-0.7.1.exe`. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Native engine, commit `32e435d`. Reserve engine **FAVELA-50**, commit `2d17f32`, unchanged.

**☕ Support FAVELA**

FAVELA is free and stays free. If it made your game run better and you want to help keep the work going, you can buy me a coffee: https://ko-fi.com/favelaa. Thank you!

## 0.7.0
Lançador 0.7.0 + motor FAVELA nativo (commit [`2362a1c`](https://github.com/lucasmulte/FAVELA/tree/v0.7.0/motor-nativo)) e, de reserva, o **FAVELA-50** (commit [`2d17f32`](https://github.com/lucasmulte/FAVELA/tree/v0.7.0/motor)), GPL-3.0 (código-fonte: [nativo](https://github.com/lucasmulte/FAVELA/tree/v0.7.0/motor-nativo) e [reserva](https://github.com/lucasmulte/FAVELA/tree/v0.7.0/motor)).

Quem está na 0.6.25 ou mais nova atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Motor nativo de PC: o jogo roda direto em DirectX 12, com os shaders preparados antes de jogar.** Os programas que desenham o jogo, inclusive os do ray tracing, são preparados antes, e não no meio da partida. Nas partidas de prova desta versão, todos os pipelines vieram prontos do disco: nenhum foi feito com o jogo andando.

**Quanto melhorou:** numa varanda com a rua cheia, em 4K, Ultra com ray tracing, DLSS Equilibrado e sem geração de quadros, o motor nativo fez **28,7 ms por quadro (cerca de 35 fps)**, contra 39,4 ms (cerca de 25 fps) da 0.6.33. O 1% pior caiu de 65,2 para 33,0 ms.

- Medimos em 30/12, com duas partidas de cada, num notebook com RTX 5090 e com outros programas abertos. Por isso a diferença no seu PC pode ser menor.
- Foi com uma montagem anterior do motor nativo. Em 31/12, outra mais nova fez 29,3 ms na mesma varanda. A montagem final não foi comparada de novo com a 0.6.33.

### A primeira vez demora

- Antes da primeira partida, o FAVELA prepara os shaders e os pipelines para a sua placa. **Isso leva de meia hora a algumas horas**, conforme o processador e a placa. Aparece uma barra com o que falta. Você pode parar e continuar depois. Precisa de **uns 11 GB livres** no disco. No nosso PC, levou 29 minutos do zero.
- Da segunda vez em diante é rápido. Trocar de placa ou atualizar o driver pede uma nova preparação.
- **O cache de texturas cresce enquanto você joga**, como no motor anterior. Ele pode chegar a 256 GB, e para de crescer quando o disco fica com menos de 40 GB livres.
- Se o motor novo não servir no seu PC, o lançador diz o motivo e abre com o motor anterior, que vem junto como reserva.

### F10 e F9

- **F10 do FAVELA:** no desenho do FAVELA, com busca e os quadros por segundo no topo. Mostra os ajustes que o motor novo usa.
- **Foto de comparação:** ao lado de muitas opções aparece uma foto do que muda, e ela troca com o valor. Algumas são imagens feitas para explicar, e a própria foto avisa.
- **Meu controle:** o seu controle em desenho grande, com o que cada botão faz a pé, no carro e voando.
- **Aviso de foto:** um aviso no alto da tela confirma cada foto, também em HDR.
- **F9 do FAVELA:** três tamanhos, com um gráfico no maior.

### Mods

**A janelinha de mods** abre por cima do jogo, com busca, recentes e favoritos. São 148: os do motor anterior e outros novos, como número exato de estrelas, cinco lugares guardados, hora do relógio, chuva em %, vida e fantasma. A janelinha foi vista no jogo; os mods novos, um por um, ainda não.

### O resto

- **Fotos** com F12, também em HDR.
- **DLSS, geração de quadros até 6x e Reflex** nas placas NVIDIA. FSR e XeSS estão incluídos, sem teste nosso.

### Saves mais protegidos

- Cada partida guarda um ponto de volta antes de abrir.
- Um salvamento em andamento termina antes de a janela fechar. Na prova, o save ficou inteiro depois de jogar, fechar e abrir de novo.
- **Trazer saves com o outro programa aberto:** o lançador podia trazer só uma parte, ou um save misturado. Agora ele espera o save ficar parado e confere a cópia. Se o save não parar, ele não traz nada e avisa. Para garantir, feche o outro programa antes.

### Ainda não foi provado

- **Placas AMD e Intel, e processadores AMD: sem teste.** O motor novo escolhe o que usar pelo que a placa sabe fazer, não pela marca. Só testamos numa NVIDIA RTX 50 de notebook. Se não funcionar na sua, conte pelo **Reportar problema**.
- **Online e co-op:** jogue pela sua própria sala ou por convite. Não prometemos entrada em servidor público: os que pedem outra versão recusam a nossa. Na prova, um PC entrou na própria sala e jogou uns 10 minutos, com um segundo jogador de mentira. O co-op e uma partida entre dois PCs ainda não foram testados.
- **Partida longa:** a maior sessão de prova com esta versão durou cerca de 10 minutos.
- **Novidades que passaram só nos testes automáticos**, e ninguém viu no jogo ainda: os mods novos; trocar um botão em Meu controle; tamanho e opacidade do menu; exportar e importar os ajustes; a lista dos mods instalados; mudar ajustes no lançador com o jogo aberto; força do gatilho de 0 a 100%; troca de rótulos dos botões; aviso de controle desconectado (vem desligado); campo de visão separado a pé e no veículo; e a trava que impede dois jogos com os mesmos saves.
- **Controles:** os testes do motor novo foram feitos sem ninguém no controle. DualSense e Xbox passaram só nos testes automáticos.
- **Vozes das legendas, conquistas, benchmark e prévias dos gráficos:** estão no motor novo, mas não foram conferidos do começo ao fim nele.

### O que ficou de fora

Não vieram: perfis de jogador, as nossas linhas dentro do menu do próprio jogo, a luz ambiente do FAVELA e o mod "limpar a área uma vez" (há o que mantém a área limpa).

Se esta versão for pior no seu PC, instale a [0.6.33](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.33) por cima.

### Obrigado a quem fez

O motor novo parte do **Tequila-FPS** (GPL-3.0), com partes de Mandy (Leonida), PengVIn, Darner, VODKA, NEAT, Clancy, Hustler AMD, LarpCity, WingVIn e XTrainerVI, cada uma com a sua licença e o seu nome. O Codex e o Muse ajudaram no código e nas medidas. Quem trouxe o quê está em [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

### Instalar

Baixe o `FAVELA-Setup-0.7.0.exe`. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor nativo, commit `2362a1c`. Motor de reserva **FAVELA-50**, commit `2d17f32`.

### ☕ Apoie o FAVELA

O FAVELA é grátis e continua grátis. Se ele fez seu jogo rodar melhor e você quiser ajudar a manter o trabalho, pode me pagar um café: https://ko-fi.com/favelaa — obrigado!

### English

From 0.6.25 or newer, update with one click in the launcher. Saves, settings and mods stay as they are.

**A native PC engine: the game runs straight on DirectX 12, with the shaders prepared before you play.** The programs that draw the game, ray tracing included, are prepared beforehand, not in the middle of a session. In the test sessions of this version every pipeline came ready from the disk: none was made with the game running.

**How much better:** on a balcony over a crowded street, at 4K, Ultra with ray tracing, DLSS Balanced and no frame generation, the native engine took **28.7 ms per frame (about 35 fps)**, against 39.4 ms (about 25 fps) in 0.6.33. The worst 1% went from 65.2 to 33.0 ms.

- Measured on 30 December, two runs of each, on a laptop with an RTX 5090 and with other programs open. So the difference on your PC may be smaller.
- That was an earlier build of the native engine. On 31 December, a newer one took 29.3 ms on the same balcony. The final build was not compared with 0.6.33 again.

**The first time takes long**

- Before the first session, FAVELA prepares the shaders and pipelines for your card. **This takes from half an hour to a few hours**, depending on the processor and the card. A bar shows what is left. You can stop and go on later. It needs **about 11 GB free** on the disk. On our PC it took 29 minutes from zero.
- From the second time on it is quick. Another card or a new driver asks for a new preparation.
- **The texture cache grows while you play**, as in the previous engine. It can reach 256 GB, and stops growing when the disk has less than 40 GB free.
- If the new engine does not work on your PC, the launcher says why and opens the game with the previous engine, which comes along in reserve.

**F10 and F9**

- **FAVELA's F10:** in FAVELA's own design, with a search and the frames per second at the top. It shows the settings the new engine uses.
- **Comparison photo:** beside many options there is a photo of what changes, and it follows the value. Some are pictures made to explain, and the photo itself says so.
- **My controller:** your controller in a large drawing, with what each button does on foot, in the car and flying.
- **Photo notice:** a notice at the top of the screen confirms each photo, in HDR too.
- **FAVELA's F9:** three sizes, with a graph in the largest.

**Mods**

**The small window of mods** opens over the game, with a search, recent ones and favourites. There are 148: the previous engine's and new ones, such as the exact number of stars, five saved places, time on the clock, rain in %, health and ghost. The window was seen in the game; the new mods, one by one, not yet.

**The rest**

- **Photos** with F12, in HDR too.
- **DLSS, frame generation up to 6x and Reflex** on NVIDIA cards. FSR and XeSS are included, not tested by us.

**Better protected saves**

- Each session keeps a restore point before it opens.
- A save in progress ends before the window closes. In the test, the save was whole after playing, closing and opening again.
- **Bringing saves with the other program open:** the launcher could bring only a part, or a mixed save. Now it waits for the save to settle and checks the copy. If the save does not settle, it brings nothing and tells you. To be sure, close the other program first.

**Not proven yet**

- **AMD and Intel graphics cards, and AMD processors: not tested.** The new engine chooses what to use by what the card can do, not by its brand. We tested only on a notebook NVIDIA RTX 50. If it does not work on yours, tell us with **Report a problem**.
- **Online and co-op:** play in your own room or by invitation. We do not promise public servers: those that ask for another version refuse ours. In the test, one PC joined its own room and played for about 10 minutes, with a pretend second player. Co-op and a session between two PCs have not been tested yet.
- **Long session:** the longest test session of this version lasted about 10 minutes.
- **New things that passed only the automated tests**, and nobody has seen in the game yet: the new mods; changing a button in My controller; menu size and opacity; exporting and importing the settings; the list of installed mods; changing settings in the launcher with the game open; trigger strength from 0 to 100%; swapped button labels; the controller disconnected notice (it comes turned off); separate field of view on foot and in the vehicle; and the lock against two games with the same saves.
- **Controllers:** the tests of the new engine were made with nobody at the controller. DualSense and Xbox passed only the automated tests.
- **Voices for the subtitles, achievements, benchmark and previews of the graphics:** they are in the new engine, but were not checked in it from start to end.

**What was left out**

Not here: player profiles, our own lines inside the game's menu, FAVELA's ambient light, and the mod that "clears the area once" (there is one that keeps the area clear).

If this version is worse on your PC, install [0.6.33](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.33) over it.

**Thanks to those who made it**

The new engine starts from **Tequila-FPS** (GPL-3.0), with parts by Mandy (Leonida), PengVIn, Darner, VODKA, NEAT, Clancy, Hustler AMD, LarpCity, WingVIn and XTrainerVI, each with its licence and its name. Codex and Muse helped with the code and the measurements. Who brought what is in [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

**Install**

Download `FAVELA-Setup-0.7.0.exe`. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Native engine, commit `2362a1c`. Reserve engine **FAVELA-50**, commit `2d17f32`.

**☕ Support FAVELA**

FAVELA is free and stays free. If it made your game run better and you want to help keep the work going, you can buy me a coffee: https://ko-fi.com/favelaa — thank you!

## 0.6.33
Lançador 0.6.33 + motor **FAVELA-49** (commit [`83f45e1`](https://github.com/lucasmulte/FAVELA/tree/v0.6.33/motor)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.33/motor)).

Quem está na 0.6.32, na 0.6.31, na 0.6.30, na 0.6.29, na 0.6.28, na 0.6.26 ou na 0.6.25 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Esta versão não promete mais FPS.** Ela traz vozes para as legendas, proteções contra quedas, mods e online atualizados. As proteções do motor passaram nos nossos testes automáticos. O que falta provar no jogo está na seção "Ainda não foi provado".

### Novo: cada personagem com a mesma voz, sempre

- **Sempre a mesma voz:** com **Ler as legendas em voz alta** ligado (aba Jogar), cada personagem fala sempre com a mesma voz. Jason tem a dele e Lucia tem a dela. Os outros dividem as que sobram, mais graves ou mais agudas, e você pode trocar a de qualquer um.
- **Um clique baixa tudo:** são quatro vozes por IA que rodam no seu PC, três de homem e uma de mulher, perto de 280 MB. Elas vêm direto da página de quem as fez, não estão no instalador e só falam português. Como só há uma voz de mulher, a da Lucia, as outras mulheres falam com uma voz de homem mais aguda.
- **A voz da Lucia é só para uso pessoal, sem fins comerciais.** Ela se chama Dii, é da TigreGotico e tem licença própria (CC BY-NC-ND 4.0). Não venda nada feito com ela, nem crie outra voz a partir dela. Se você ganha dinheiro com vídeos ou transmissões, troque a voz da Lucia ou use a do Windows.
- **Velocidade de leitura corrigida:** quem pedia 200% ouvia perto de 147%. Agora fica bem perto da velocidade escolhida. Até 110%, nada muda.
- Isso é uma leitura das legendas. As vozes originais do jogo continuam só em inglês.

### Novo: memória de shaders da NVIDIA automática

- O padrão da NVIDIA é pequeno para este jogo. Com ela cheia, o jogo pode fechar sozinho. Na primeira abertura desta versão, ou quando você aperta JOGAR, o FAVELA passa a aumentar essa memória: **2 GB**, ou **1 GB** em placa com menos de 12 GB. Vale só para o FAVELA.
- O Windows pede a sua permissão. Aceita uma vez, ele só pede de novo se uma atualização apagar o ajuste. Se você recusar, o jogo abre do mesmo jeito; depois de dois "não", o FAVELA para de pedir nesta versão.
- Dá para desfazer em **Configurações > Preparar o PC**. Em placas AMD e Intel nada é pedido.

### Conserta

- **O jogo fechando com a cidade cheia:** o jogo separa um número fixo de lugares para o que desenha e para o que guarda. Quando a rua enchia, faltava lugar e ele fechava. Agora há mais lugares nos dois casos que vimos acontecer, e uma proteção para quando faltar. Nas duas sessões de prova o jogo não fechou, mas elas foram curtas: ainda não dá para garantir que a queda acabou.
- **Outras proteções:** cerca de vinte pontos em que o jogo podia parar ou fechar agora são contornados: buscas que não terminavam, áreas com 256 portas ou mais, efeitos de som que já tinham saído e outros. A maioria foi achada por outros projetos e nós conferimos uma por uma; quase nenhuma nós vimos acontecer.
- **Saves:** se o Windows desligar, ou se a placa de vídeo cair, um salvamento em andamento ganha alguns segundos para terminar.
- **F10:** ligar a nitidez não congela mais o jogo (congelava cerca de 5 segundos), e passar pelos modos do DLSS faz uma pausa só, no fim da escolha.
- **Luz depois de mudar os gráficos:** o jogo refaz a luz guardada, em vez de seguir com a antiga.
- **Cabelo, em placas NVIDIA:** um dos programas que desenham o cabelo era recusado desde a 0.6.30. Ele volta a rodar como o jogo o fez.

### Ray tracing médio mais completo

- Nas duas qualidades do meio do ray tracing, no modo Series X e em placas com **mais de 10 GB**, os reflexos e as sombras passam a ter lugar para tantos objetos em movimento quanto na qualidade mais alta. Antes, com a rua cheia, parte deles ficava de fora.
- Isso usa mais memória de vídeo: perto de 200 MB, pela conta do próprio jogo. O ajuste já vem ligado, e nós ainda não medimos nem a memória nem o tempo por quadro: com a rua cheia, pode ficar um pouco mais pesado.

### Mods, online e lançador

- **Mods:** a base que carrega os mods foi atualizada, com volta para a anterior num clique. O lançador avisa quando um mod saiu do ar ou mudou de dono.
- **Online:** jogar com amigos vem primeiro, e o lançador aprende com os próprios servidores qual versão eles pedem. O mod online é o mesmo da 0.6.32: a página do autor saiu do ar e não há versão nova. Um servidor público que peça outra versão pode recusar a sua entrada.
- **Google Drive:** se o acesso venceu, o lançador avisa em vez de parar de copiar calado.
- **JOGAR** não fica mais preso sem dizer nada: o lançador mostra que está terminando a cópia dos saves e, se ela passar de 2 minutos, avisa e deixa você tentar de novo.

### Ainda não foi provado

- **As proteções e os consertos do motor:** passaram nos testes automáticos, mas a maioria nunca foi vista agindo no jogo. Isso inclui os consertos dos saves, do F10, da luz e do cabelo. Fizemos duas sessões de prova, de 6 e de 14 minutos, sem queda nem travamento.
- **Cidade cheia:** não anunciamos ganho de desempenho. Na sessão de prova, em 4K com DLSS Equilibrado e ray tracing no Ultra, cada quadro do jogo levou cerca de 39 ms na rua cheia: uns 25 por segundo, sem contar a geração de quadros.
- **Opção experimental de trabalho em paralelo na placa:** o motor traz uma, desligada de fábrica. Na nossa comparação, na rua cheia, ela deixou cada quadro cerca de 4 ms mais lento. Não recomendamos ligar.
- **Partida longa:** sessões de horas ainda não passaram pelo mesmo teste.
- **Vozes:** baixar todas e ouvir com o jogo aberto ainda não foi testado de ponta a ponta. A velocidade foi medida em uma das quatro.
- **Benchmark:** o jogo pode fechar logo no começo, quando o benchmark muda de lugar. Já acontecia antes desta versão.
- **Memória de shaders:** foi testada com um driver simulado. O pedido do Windows e a gravação numa placa de verdade ainda não.
- **Mods e online com o jogo aberto:** a base nova e uma partida entre dois PCs ainda não foram testadas de ponta a ponta.
- **Placas AMD e Intel e processadores AMD:** nada foi testado neles.

Se esta versão for pior no seu PC, instale a [0.6.32](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.32) por cima.

### Obrigado a quem fez

Muito desta versão veio de projetos livres da comunidade: PengVIn, Darner, VODKA e vodka-continued, Tequila, Leonida, QFV, LarpCity, LarpSandwich e champagne, larp-more-better, NEAT e Clancy, no motor; ViceHook, FasterMP, AVIator e PortWatch, nos mods e no online. Quem lê as legendas é o Piper, de Michael Hansen e do projeto Rhasspy, com o eSpeak NG. As vozes Faber, Cadu e Jeff são do mesmo projeto, com gravações livres (CC0); a Dii é da TigreGotico, publicada pela OpenVoiceOS (CC BY-NC-ND 4.0, sem fins comerciais). O que cada um trouxe está em [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

### Instalar

Baixe o `FAVELA-Setup-0.6.33.exe`. A primeira abertura demora mais, porque o motor novo prepara os shaders outra vez. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor **FAVELA-49**, commit `83f45e1`.

### ☕ Apoie o FAVELA

O FAVELA é grátis e continua grátis. Se ele fez seu jogo rodar melhor e você quiser ajudar a manter o trabalho, pode me pagar um café: https://ko-fi.com/favelaa — obrigado!

### English

If you are on 0.6.32, 0.6.31, 0.6.30, 0.6.29, 0.6.28, 0.6.26 or 0.6.25, update with one click in the launcher. Saves, settings and mods stay as they are.

**This version does not promise more FPS.** It brings voices for the subtitles, protections against crashes, and updated mods and online. The engine's protections passed our automated tests. What is still to be proven in the game is under "Not proven yet".

**New: each character always in the same voice**

- **Always the same voice:** with **Read the subtitles aloud** on (Play tab), each character always speaks with the same voice. Jason has his and Lucia has hers. The others share the rest, lower or higher, and you can change anyone's.
- **One click downloads them all:** there are four AI voices that run on your PC, three men's and one woman's, about 280 MB. They come straight from their makers' page, are not in the installer, and speak Portuguese only. As there is only one woman's voice, Lucia's, the other women speak in a man's voice made higher.
- **Lucia's voice is for personal use only, not for commercial use.** It is called Dii, it is by TigreGotico, and it has its own licence (CC BY-NC-ND 4.0). Do not sell anything made with it, nor make another voice from it. If you earn money from videos or streams, change Lucia's voice or use the Windows one.
- **Reading speed fixed:** asking for 200% gave about 147%. The voice now comes very close to the speed you chose. Up to 110%, nothing changes.
- This reads the subtitles. The game's own voices are still in English only.

**New: automatic NVIDIA shader memory**

- NVIDIA's default is small for this game. When it is full, the game may close by itself. The first time you open this version, or when you press PLAY, FAVELA now raises that memory: **2 GB**, or **1 GB** on a card with less than 12 GB. It applies to FAVELA only.
- Windows asks for your permission. Once you accept, it only asks again if an update wipes the setting. If you refuse, the game opens all the same; after two refusals, FAVELA stops asking in this version.
- You can undo it in **Settings > Prepare the PC**. On AMD and Intel cards nothing is asked.

**Fixes**

- **The game closing in a crowded city:** the game sets aside a fixed number of places for what it draws and for what it keeps. When the street filled up, it ran out of places and closed. There are now more places in the two cases we saw happen, and a protection for when they run out. The game did not close in our two test sessions, but they were short: we cannot promise yet that the crash is gone.
- **Other protections:** about twenty places where the game could stop or close are now worked around: searches that never ended, areas with 256 doors or more, sound effects that were already gone, and others. Most were found by other projects, and we checked them one by one; we have seen almost none of them happen.
- **Saves:** if Windows shuts down, or the graphics card fails, a save in progress gets a few seconds to finish.
- **F10:** turning sharpening on no longer freezes the game (it froze for about 5 seconds), and going through the DLSS modes makes a single pause, once you have chosen.
- **Light after changing the graphics:** the game makes its stored light again instead of going on with the old one.
- **Hair, on NVIDIA cards:** one of the programs that draw hair had been refused since 0.6.30. It runs again as the game made it.

**Fuller medium ray tracing**

- On the two middle ray tracing qualities, in Series X mode and on cards with **more than 10 GB**, reflections and shadows now have room for as many moving objects as on the highest quality. Before, in a crowded street, some of them were left out.
- This uses more video memory: about 200 MB, by the game's own numbers. The setting is on by default, and we have not measured the memory or the frame time yet: in a crowded street it may be a little heavier.

**Mods, online and launcher**

- **Mods:** the base that loads the mods was updated, with one click to go back to the previous one. The launcher tells you when a mod was taken down or changed hands.
- **Online:** playing with friends comes first, and the launcher learns from the servers themselves which version they ask for. The online mod is the same as in 0.6.32: its author's page went off the air and there is no new version. A public server that asks for another version may refuse you.
- **Google Drive:** if the access expired, the launcher tells you instead of silently no longer copying.
- **PLAY** no longer gets stuck without a word: the launcher shows that it is finishing the copy of the saves and, if that takes more than 2 minutes, tells you and lets you try again.

**Not proven yet**

- **The engine's protections and fixes:** they passed the automated tests, but most of them have never been seen at work in the game. That includes the fixes for saves, F10, light and hair. We ran two test sessions, of 6 and 14 minutes, with no crash or freeze.
- **Crowded city:** we announce no performance gain. In the test session, at 4K with DLSS Balanced and ray tracing on Ultra, each game frame took about 39 ms in the crowded street: around 25 per second, not counting frame generation.
- **Experimental option for parallel work on the card:** the engine has one, off by default. In our comparison, in the crowded street, it made each frame about 4 ms slower. We do not recommend turning it on.
- **Long session:** sessions of hours have not been through the same test yet.
- **Voices:** downloading them all and hearing them with the game open has not been tested end to end. The speed was measured on one of the four.
- **Benchmark:** the game may close right at the start, when the benchmark changes place. It already happened before this version.
- **Shader memory:** it was tested with a simulated driver. The Windows prompt and the write on a real card have not been.
- **Mods and online with the game open:** the new base and a session between two PCs have not been tested end to end.
- **AMD and Intel graphics cards, and AMD processors:** nothing was tested on them.

If this version is worse on your PC, install [0.6.32](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.32) over it.

**Thanks to those who made it**

Much of this version came from the community's free projects: PengVIn, Darner, VODKA and vodka-continued, Tequila, Leonida, QFV, LarpCity, LarpSandwich and champagne, larp-more-better, NEAT and Clancy, in the engine; ViceHook, FasterMP, AVIator and PortWatch, in mods and online. The subtitles are read by Piper, by Michael Hansen and the Rhasspy project, with eSpeak NG. The voices Faber, Cadu and Jeff are from the same project, with free recordings (CC0); Dii is by TigreGotico, published by OpenVoiceOS (CC BY-NC-ND 4.0, not for commercial use). What each one brought is in [CREDITOS.md](https://github.com/lucasmulte/FAVELA/blob/main/CREDITOS.md).

**Install**

Download `FAVELA-Setup-0.6.33.exe`. The first start takes longer, because the new engine prepares the shaders again. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Engine **FAVELA-49**, commit `83f45e1`.

**☕ Support FAVELA**

FAVELA is free and stays free. If it made your game run better and you want to help keep the work going, you can buy me a coffee: https://ko-fi.com/favelaa — thank you!

## 0.6.32
Lançador 0.6.32 + motor **FAVELA-48** (commit [`2b54490`](https://github.com/lucasmulte/FAVELA/tree/v0.6.32/motor)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.32/motor)).

Quem está na 0.6.31, na 0.6.30, na 0.6.29, na 0.6.28, na 0.6.26 ou na 0.6.25 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Esta versão não promete velocidade nova.** Quem vem da 0.6.31 ganha só uma opção experimental, desligada. Quem vem da 0.6.30 ou de antes recebe também os dois consertos que entraram na 0.6.31, sem mudar a imagem nem as opções gráficas.

### Conserta (entraram na 0.6.31 e estão aqui)

- **O jogo fechando sozinho, e os congelamentos curtos antes dele:** a conclusão de cada trabalho esperava numa fila única, em ordem estrita. Quando um trabalho travava, nada atrás dele concluía: o jogo congelava por um instante e, com a fila seca por tempo demais, fechava de repente. Agora cada conclusão anda quando o seu próprio trabalho termina, sem esperar o travado da outra fila. No nosso teste, uma sessão de 480 segundos no posto, em 4K com tudo no Ultra, passou sem nenhum congelamento e sem fechar; a mesma sessão, sem a correção, teve um congelamento de 0,7 segundo. Foi uma sessão de cada configuração: é uma prova de comportamento, não uma garantia.
- **Prédios pretos com o ray tracing no Baixo:** com o ray tracing no Baixo, prédios ao fundo podiam aparecer pretos, só a silhueta. A correção desse defeito entrou na 0.6.31, está nesta versão e passa nos testes automáticos. A verificação em jogo está em andamento: na sessão de teste de 480 segundos no Baixo, os prédios saíram normais — mas, com a correção desligada de propósito na mesma cena, o defeito também não apareceu, porque a cena de teste não reproduz a condição que aparece jogando. Quem confirmou o defeito foi o dono, jogando; a confirmação do conserto é jogando também.

### Novo: compute assíncrono do jogo (experimental, desligado)

- O motor sempre desligou o compute assíncrono do próprio jogo, por um limite interno de contextos de gravação. Esta versão traz uma opção que mantém esse compute ligado, com as cinco threads de gravação do jogo. **Ela vem desligada**: sem mexer nela, o jogo roda exatamente como na 0.6.31.
- No nosso teste, com a opção ligada (480 segundos no posto, 4K, tudo no Ultra): o tempo por quadro não mudou (+0,36 ms, dentro do ruído), o trabalho da placa caiu 1,83 ms por quadro, mas a variação entre quadros piorou (o p95 subiu 7,24 ms). **Não conte com ganho de desempenho**: é uma opção para quem gosta de testar e comparar no próprio PC. O nome da opção está nos destaques desta versão, na página do projeto.

### Ainda não foi provado

- **A confirmação dos prédios no Baixo:** a correção entrou (item acima), mas a prova final em jogo ainda não aconteceu.
- **Partida longa:** a sessão de teste mais longa desta versão é a de 480 segundos no posto. Sessões de horas, e as outras cenas, ainda não passaram pelo mesmo teste.
- **Ritmo no deque:** no deque, o tempo entre um quadro e outro variou mais do que o ideal nas nossas medidas da 0.6.30. Nada nesta versão mexe nisso.
- **Benchmark:** o jogo pode fechar logo no começo, quando o benchmark muda de lugar. Já acontecia antes desta versão.
- **A opção experimental de compute assíncrono:** só foi medida numa placa e numa cena (posto, Ultra). Em outras placas e cenas, o efeito é desconhecido.
- **Placas AMD e Intel e processadores AMD:** nada foi testado neles.
- **Online entre dois PCs:** ainda não fizemos uma partida real de ponta a ponta.

Se esta versão for pior no seu PC, instale a [0.6.31](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.31) por cima.

### Instalar

Baixe o `FAVELA-Setup-0.6.32.exe`. A primeira abertura demora mais, porque o motor novo prepara os shaders outra vez. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor **FAVELA-48**, commit `2b54490`.

### ☕ Apoie o FAVELA

O FAVELA é grátis e continua grátis. Se ele fez seu jogo rodar melhor e você quiser ajudar a manter o trabalho, pode me pagar um café: https://ko-fi.com/favelaa — obrigado!

### English

If you are on 0.6.31, 0.6.30, 0.6.29, 0.6.28, 0.6.26 or 0.6.25, update with one click in the launcher. Saves, settings and mods stay as they are.

**This version does not promise new speed.** If you are coming from 0.6.31, you only get one new experimental option, turned off. If you are coming from 0.6.30 or earlier, you also get the two fixes that landed in 0.6.31, with no change to the picture or the graphics options.

**Fixes (landed in 0.6.31 and included here)**

- **The game closing by itself, and the short freezes before it:** the completion of each job waited in a single line, in strict order. When one job stalled, nothing behind it completed: the game froze for a moment and, with the line dry for too long, closed all of a sudden. Now each completion moves when its own job ends, without waiting for the stalled one in the other queue. In our test, a 480-second session at the gas station, in 4K with everything on Ultra, ran with no freeze and no closing; the same session, without the fix, had a 0.7-second freeze. It was one session of each configuration: a behaviour proof, not a guarantee.
- **Black buildings with ray tracing on Low:** with ray tracing on Low, distant buildings could show up black, silhouette only. The fix for this defect landed in 0.6.31, is in this version and passes the automated tests. In-game verification is still in progress: in the 480-second test session on Low, the buildings came out normal — but with the fix deliberately turned off in the same scene, the defect did not show up either, because the test scene does not reproduce the condition that appears while playing. The owner confirmed the defect while playing; the fix will be confirmed the same way.

**New: the game's async compute (experimental, off)**

- The engine has always turned off the game's own async compute, because of an internal recording-context limit. This version adds an option that keeps that compute on, with the game's five recording threads. **It ships turned off**: if you do not touch it, the game runs exactly as in 0.6.31.
- In our test, with the option on (480 seconds at the gas station, 4K, everything on Ultra): the frame time did not change (+0.36 ms, within noise), the graphics card's work dropped by 1.83 ms per frame, but frame pacing got worse (the p95 rose by 7.24 ms). **Do not expect a performance gain**: it is an option for those who like to test and compare on their own PC. The option's name is in this version's highlights, on the project page.

**Not proven yet**

- **Confirming the buildings on Low:** the fix is in (item above), but the final in-game proof has not happened yet.
- **Long session:** the longest test session of this version is the 480-second one at the gas station. Sessions of hours, and the other scenes, have not been through the same test yet.
- **Pacing on the deck:** on the deck, the time from one frame to the next varied more than ideal in our 0.6.30 measurements. Nothing in this version touches that.
- **Benchmark:** the game may close at the very start, when the benchmark changes place. It already happened before this version.
- **The experimental async compute option:** it was only measured on one graphics card and one scene (gas station, Ultra). On other cards and scenes, the effect is unknown.
- **AMD and Intel graphics cards, and AMD processors:** nothing was tested on them.
- **Online between two PCs:** we have not yet played a real session from end to end.

If this version is worse on your PC, install [0.6.31](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.31) over it.

**Install**

Download `FAVELA-Setup-0.6.32.exe`. The first start takes longer, because the new engine prepares the shaders again. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Engine **FAVELA-48**, commit `2b54490`.

**☕ Support FAVELA**

FAVELA is free and stays free. If it made your game run better and you want to help keep the work going, you can buy me a coffee: https://ko-fi.com/favelaa — thank you!

## 0.6.31
Lançador 0.6.31 + motor **FAVELA-47** (commit [`519084c`](motor/LEIA-ME-FAVELA.md)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.31/motor)).

Quem está na 0.6.30, na 0.6.29, na 0.6.28, na 0.6.26 ou na 0.6.25 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Esta versão é de correções.** Ela não promete velocidade nova: conserta dois defeitos que apareceram na 0.6.30, sem mudar a imagem nem as opções gráficas.

### Conserta

- **O jogo fechando sozinho, e os congelamentos curtos antes dele:** a conclusão de cada trabalho esperava numa fila única, em ordem estrita. Quando um trabalho travava, nada atrás dele concluía: o jogo congelava por um instante e, com a fila seca por tempo demais, fechava de repente. Agora cada conclusão anda quando o seu próprio trabalho termina, sem esperar o travado da outra fila. No nosso teste, uma sessão de 480 segundos no posto, em 4K com tudo no Ultra, passou sem nenhum congelamento e sem fechar; a mesma sessão, sem a correção, teve um congelamento de 0,7 segundo. Foi uma sessão de cada configuração: é uma prova de comportamento, não uma garantia.
- **Prédios pretos com o ray tracing no Baixo:** com o ray tracing no Baixo, prédios ao fundo podiam aparecer pretos, só a silhueta. A correção desse defeito entrou nesta versão e passa nos testes automáticos. A verificação em jogo está em andamento: na sessão de teste de 480 segundos no Baixo, os prédios saíram normais — mas, com a correção desligada de propósito na mesma cena, o defeito também não apareceu, porque a cena de teste não reproduz a condição que aparece jogando. Quem confirmou o defeito foi o dono, jogando; a confirmação do conserto é jogando também.

### Ainda não foi provado

- **A confirmação dos prédios no Baixo:** a correção entrou (item acima), mas a prova final em jogo ainda não aconteceu.
- **Partida longa:** a sessão de teste mais longa desta versão é a de 480 segundos no posto. Sessões de horas, e as outras cenas, ainda não passaram pelo mesmo teste.
- **Ritmo no deque:** no deque, o tempo entre um quadro e outro variou mais do que o ideal nas nossas medidas da 0.6.30. Nada nesta versão mexe nisso.
- **Benchmark:** o jogo pode fechar logo no começo, quando o benchmark muda de lugar. Já acontecia antes desta versão.
- **Placas AMD e Intel e processadores AMD:** nada foi testado neles.
- **Online entre dois PCs:** ainda não fizemos uma partida real de ponta a ponta.

Se esta versão for pior no seu PC, instale a [0.6.30](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.30) por cima.

### Instalar

Baixe o `FAVELA-Setup-0.6.31.exe`. A primeira abertura demora mais, porque o motor novo prepara os shaders outra vez. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor **FAVELA-47**, commit `519084c`.

### ☕ Apoie o FAVELA

O FAVELA é grátis e continua grátis. Se ele fez seu jogo rodar melhor e você quiser ajudar a manter o trabalho, pode me pagar um café: https://ko-fi.com/favelaa — obrigado!

### English

If you are on 0.6.30, 0.6.29, 0.6.28, 0.6.26 or 0.6.25, update with one click in the launcher. Saves, settings and mods stay as they are.

**This is a fixes release.** It does not promise new speed: it fixes two defects that showed up in 0.6.30, without changing the picture or any graphics option.

**Fixes**

- **The game closing by itself, and the short freezes before it:** the completion of each job waited in a single line, in strict order. When one job got stuck, nothing behind it completed: the game froze for a moment and, with the line starved for too long, closed suddenly. Now each completion moves as soon as its own job is done, without waiting for the stuck one in the other queue. In our test, a 480-second session at the gas station, at 4K with everything on Ultra, ran with no freeze and no closing; the same session, without the fix, had one freeze of 0.7 seconds. It was one session of each configuration: a behaviour proof, not a guarantee.
- **Black buildings with ray tracing on Low:** with ray tracing on Low, distant buildings could show up black, silhouette only. The fix for this defect is in this version and passes the automated tests. In-game verification is still in progress: in the 480-second test session on Low, the buildings came out normal — but with the fix deliberately turned off in the same scene, the defect did not show up either, because the test scene does not reproduce the condition that appears while playing. The owner confirmed the defect while playing; the fix will be confirmed the same way.

**Not proven yet**

- **Confirming the buildings on Low:** the fix is in (item above), but the final in-game proof has not happened yet.
- **Long session:** the longest test session of this version is the 480-second one at the gas station. Sessions of hours, and the other scenes, have not been through the same test yet.
- **Pacing on the deck:** on the deck, the time from one frame to the next varied more than ideal in our 0.6.30 measurements. Nothing in this version touches that.
- **Benchmark:** the game may close at the very start, when the benchmark changes place. It already happened before this version.
- **AMD and Intel graphics cards, and AMD processors:** nothing was tested on them.
- **Online between two PCs:** we have not yet played a real session from end to end.

If this version is worse on your PC, install [0.6.30](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.30) over it.

**Install**

Download `FAVELA-Setup-0.6.31.exe`. The first start takes longer, because the new engine prepares the shaders again. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Engine **FAVELA-47**, commit `519084c`.

**☕ Support FAVELA**

FAVELA is free and stays free. If it made your game run better and you want to help keep the work going, you can buy me a coffee: https://ko-fi.com/favelaa — thank you!

## 0.6.30
Lançador 0.6.30 + motor **FAVELA-46** (commit [`3be5951`](motor/LEIA-ME-FAVELA.md)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.30/motor)).

Quem está na 0.6.29, na 0.6.28, na 0.6.26 ou na 0.6.25 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**O motor ficou mais rápido.** São 44 cortes de trabalho repetido, ligados de fábrica, sem baixar nenhuma opção gráfica.

Medido em **um só PC** (processador Intel, NVIDIA RTX 5090 de notebook), em 4K, tudo no Ultra com ray tracing no Ultra, DLSS Equilibrado, sem geração de quadros:

| Cena parada | Antes | Agora |
|---|---|---|
| Posto | 35,4 ms (28 FPS) | 30,9 ms (32 FPS) |
| Varanda | 39,8 ms (25 FPS) | 35,2 ms (28 FPS) |
| Deque | 42,9 ms (23 FPS) | 37,7 ms (26 a 27 FPS) |

**Com a cidade cheia de trânsito e pessoas, o mesmo PC ainda fica entre 20 e 25 FPS com tudo no Ultra em 4K.** Não medimos quanto a 0.6.30 melhora nesse caso. É o próximo alvo.

### Conserta

- **Controle no Início:** um DualSense, um controle de Xbox ou qualquer outro aparecia como um controle genérico. Agora aparece com o nome e o desenho certos.

### Ainda não foi provado

- **Imagem:** os cortes foram feitos para não mudar a imagem, mas a comparação de fotos desta versão ainda não terminou. Se você vir algo diferente da 0.6.29, use **Reportar problema** no lançador.
- **Partida longa:** esta versão ainda não passou pelo nosso teste de partida longa.
- **Ritmo:** no deque, o tempo entre um quadro e outro variou mais do que antes nas nossas medidas.
- **Benchmark:** o jogo pode fechar logo no começo, quando o benchmark muda de lugar. Já acontecia antes desta versão.
- **Placas AMD e Intel e processadores AMD:** nada foi testado neles. Nas placas que não são NVIDIA, só entram os cortes do processador.
- **Online entre dois PCs:** ainda não fizemos uma partida real de ponta a ponta.

Se esta versão for pior no seu PC, instale a [0.6.29](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.29) por cima.

### Instalar

Baixe o `FAVELA-Setup-0.6.30.exe`. A primeira abertura demora mais, porque o motor novo prepara os shaders outra vez. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor **FAVELA-46**, commit `3be5951`.

### English

If you are on 0.6.29, 0.6.28, 0.6.26 or 0.6.25, update with one click in the launcher. Saves, settings and mods stay as they are.

**The engine is faster.** 44 cuts of repeated work, on from the start, without lowering any graphics option.

Measured on **one PC only** (Intel processor, NVIDIA RTX 5090 Laptop), at 4K, everything on Ultra with ray tracing on Ultra, DLSS Balanced, no frame generation:

| Still scene | Before | Now |
|---|---|---|
| Gas station | 35.4 ms (28 FPS) | 30.9 ms (32 FPS) |
| Balcony | 39.8 ms (25 FPS) | 35.2 ms (28 FPS) |
| Deck | 42.9 ms (23 FPS) | 37.7 ms (26 to 27 FPS) |

**With the city full of traffic and people, the same PC still runs at 20 to 25 FPS with everything on Ultra at 4K.** We have not measured how much 0.6.30 helps there. It is the next target.

**Fixes**

- **Controller on Home:** a DualSense, an Xbox controller or any other showed as a generic controller. It now shows with the right name and drawing.

**Not proven yet**

- **Picture:** the cuts were made not to change the picture, but the photo comparison of this version is not finished. If you see anything different from 0.6.29, use **Report a problem** in the launcher.
- **Long session:** this version has not been through our long session test yet.
- **Pacing:** on the deck, the time from one frame to the next varied more than before in our measurements.
- **Benchmark:** the game may close at the very start, when the benchmark changes place. It already happened before this version.
- **AMD and Intel graphics cards, and AMD processors:** nothing was tested on them. On cards other than NVIDIA only the processor's cuts are on.
- **Online between two PCs:** we have not yet played a real session from end to end.

If this version is worse on your PC, install [0.6.29](https://github.com/lucasmulte/FAVELA/releases/tag/v0.6.29) over it.

**Install**

Download `FAVELA-Setup-0.6.30.exe`. The first start takes longer, because the new engine prepares the shaders again. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Engine **FAVELA-46**, commit `3be5951`.

## 0.6.29
Lançador 0.6.29 + motor **FAVELA-45** (commit [`9ff13c6`](https://github.com/lucasmulte/FAVELA/tree/v0.6.29/motor)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.29/motor)).

Quem está na 0.6.28, na 0.6.26 ou na 0.6.25 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

**Esta versão conserta uma falha nossa.** A 0.6.28 anunciou os controles desenhados na aba Controle, mas o instalador não levou os desenhos, e a tela aparecia sem eles. Agora eles vão no instalador, e o nosso teste compara cada arquivo do lançador com o que foi instalado.

O motor traz mudanças só no menu F10. **Não promete mais quadros por segundo.** Testada pela equipe em **um só PC, com processador Intel e NVIDIA RTX 50**. Nada foi testado em placa AMD ou Intel, nem em processador AMD.

### Novo

- **Fotos de comparação ao lado das opções** (abas Jogar e DLSS, e no F10): aponte uma opção e veja o que muda. No lançador, a divisória no meio da imagem compara duas versões, e **Ampliar** abre a imagem grande. São imagens criadas para explicar, com a diferença exagerada, não fotos do jogo. Nem todas as opções têm imagem ainda.
- **Seu controle desenhado** (aba Controle e F10 > Controles): DualSense, DualSense Edge, DualShock 4, Xbox, Xbox Elite, outras marcas e teclado com mouse. Clique num botão do desenho para trocar o que ele faz, a pé, no carro ou no avião.
- **Requisitos:** mostra a sua placa, o seu processador, a memória e o Windows, e diz se o seu PC está no nível do que medimos. Cada peça do mínimo e do máximo vem marcada como medida ou estimada.
- **Conquistas:** coleção com as 11 artes do FAVELA, platina com barra de progresso e lista com busca.
- **Estrela, café e Pix à vista:** a estrela do GitHub com a contagem no topo, e **Me pague um café** e **Pix** no menu. É opcional, e quem apoia usa o mesmo FAVELA que todo mundo.

### Melhorou

- **Início:** o menu cabe inteiro na janela. Aparecem os mods ligados e o controle conectado e, se você quiser, quantas pessoas estão online.
- **Desempenho:** gráfico da partida, números grandes e comparação entre partidas. O **Benchmark** ganhou lugar próprio no menu.
- **Saves:** três colunas (single player, multiplayer e co-op) com foto grande. Trazer saves de uma pasta, de um .zip ou de outro programa ficou no topo.
- **Fotos:** página inteira, com fotos grandes.
- **Mods:** duas abas, **Procurar mods** e **Meus mods**, com foto, versão à escolha e atualização automática. Mod que muda código continua pedindo a sua confirmação.
- **Online:** a lista de servidores vem na frente e o convite tem botão de colar.
- **Builds e DLSS:** FPS da comunidade em destaque, aviso de build nova e o botão de instalar o recomendado à vista.
- **Sobre, Perguntas comuns e Reportar problema:** refeitos, com desenhos e assuntos separados. O relatório mostra o que vai junto antes de enviar.
- **Configurações:** divididas em blocos, com um desenho em cada seção.

### Conserta

- **Os desenhos do controle que faltavam na 0.6.28.**
- **A contagem de estrelas**, que não aparecia quando o GitHub recusava a consulta.
- **Importar um save** enquanto outro programa ainda gravava podia deixar o save do jogo de fora.

### Ainda não funciona ou não foi provado

- **Online entre dois PCs:** ainda não fizemos uma partida real de ponta a ponta. A maioria dos servidores da lista pede uma versão do mod mais nova que a nossa.
- **Outros controles:** os desenhos e a detecção foram conferidos em simulação, não com cada controle na mão.
- **Nomes das conquistas do jogo:** só aparecem depois de entrar com a conta Xbox.
- **Opções do FAVELA dentro dos ajustes do próprio jogo:** ainda não existem. Use o F10.

### Instalar

Baixe o `FAVELA-Setup-0.6.29.exe`. O instalador não tem assinatura digital, então o Windows pode mostrar um aviso. O SHA-256 está nesta página, para você conferir o arquivo. Você precisa da sua própria cópia do jogo, obtida legalmente: não há arquivo do jogo aqui nem no instalador.

Motor **FAVELA-45**, commit `9ff13c6`.

### English

If you are on 0.6.28, 0.6.26 or 0.6.25, update with one click in the launcher. Saves, settings and mods stay as they are.

**This version fixes a mistake of ours.** 0.6.28 announced the drawn controllers on the Controls tab, but the installer left the drawings out and the screen showed without them. They are now in the installer, and our test compares every launcher file with what was installed.

The engine changes only in the F10 menu. **It does not promise more frames per second.** Tested by the team on **one PC only, with an Intel processor and an NVIDIA RTX 50**. Nothing was tested on an AMD or Intel graphics card, or on an AMD processor.

**New**

- **Comparison pictures beside the options** (Play and DLSS tabs, and F10): point at an option to see what changes. In the launcher, the divider in the middle compares two versions, and **Enlarge** opens the picture in full. They are pictures made to explain, with the difference exaggerated, not photos of the game. Not every option has one yet.
- **Your controller, drawn** (Controls tab and F10 > Controls): DualSense, DualSense Edge, DualShock 4, Xbox, Xbox Elite, other brands, and keyboard with mouse. Click a button on the drawing to change what it does, on foot, in a car or in a plane.
- **Requirements:** shows your graphics card, processor, memory and Windows, and says whether your PC is at the level of the one we measured. Each part of the minimum and maximum is marked as measured or estimated.
- **Achievements:** a collection with FAVELA's 11 artworks, a platinum with a progress bar, and a list with search.
- **Star, coffee and Pix in sight:** the GitHub star with its count at the top, and **Buy us a coffee** and **Pix** in the menu. It is optional, and supporters use the same FAVELA as everyone else.

**Better**

- **Home:** the whole menu fits in the window. It shows the mods that are on, the controller connected and, if you want, how many people are online.
- **Performance:** a graph of the session, large numbers and a comparison between sessions. **Benchmark** has its own place in the menu.
- **Saves:** three columns (single player, multiplayer and co-op) with a large photo. Bringing saves from a folder, a .zip or another program is now at the top.
- **Photos:** a full page with large photos.
- **Mods:** two tabs, **Find mods** and **My mods**, with a photo, a choice of version and automatic updates. A mod that changes code still asks you first.
- **Online:** the server list comes first and the invite has a paste button.
- **Builds and DLSS:** the community's FPS stands out, new builds are announced, and the button that installs what we recommend is in sight.
- **About, Common questions and Report a problem:** redone, with drawings and separate topics. The report shows what goes with it before you send.
- **Settings:** split into blocks, with a drawing for each section.

**Fixed**

- **The controller drawings missing from 0.6.28.**
- **The star count**, which did not show when GitHub refused the request.
- **Importing a save** while another program was still writing could leave the game's own save out.

**Not working or not proven yet**

- **Online between two PCs:** we have not played a real session from start to end. Most servers in the list ask for a newer version of the mod than ours.
- **Other controllers:** the drawings and the detection were checked in simulation, not with each controller in hand.
- **Names of the game's achievements:** they only show after you sign in with an Xbox account.
- **FAVELA options inside the game's own settings:** not there yet. Use F10.

**Install**

Download `FAVELA-Setup-0.6.29.exe`. The installer is not digitally signed, so Windows may show a warning. Its SHA-256 is on this page, so you can check the file. You need your own copy of the game, obtained legally: there are no game files here or in the installer.

Engine **FAVELA-45**, commit `9ff13c6`.

## 0.6.28
Lançador 0.6.28 + motor **FAVELA-44** (commit [`3b22a16`](https://github.com/lucasmulte/FAVELA/tree/v0.6.28/motor)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.28/motor)). 

Quem está na 0.6.26, na 0.6.25 ou na 0.6.21 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão. A 0.6.27 não foi publicada: tudo o que ela teria está aqui.

É uma versão grande, no motor e no lançador. Testada pela equipe em **um só PC, com processador Intel e NVIDIA RTX 50, em 4K**. Nada foi testado em placa AMD ou Intel, nem em processador AMD. Esta versão **não promete mais quadros por segundo**.

**A primeira abertura demora mais que o normal.** O tradutor de shaders mudou, então todos são preparados de novo, uma vez só. No nosso PC levou cerca de 12 minutos. O botão **Preparar o jogo agora**, na aba Jogar, faz isso antes de abrir o jogo.

### Novo

- **Som do jogo** (aba Controle do lançador e F10 > Controle): escolha em que saída o jogo toca e quantas caixas usar (automático, estéreo, 2.1, 5.1 ou 7.1). Só dá para escolher as caixas que o Windows diz que a saída tem. **Usa fone ligado no controle?** Escolha o controle nessa lista.
- **Menu F10 refeito:** cada aba agora tem títulos por assunto, a opção que não faz efeito fica apagada e diz o motivo, e a que só vale ao reabrir o jogo avisa na própria linha. Voltar uma aba ao padrão pode ser desfeito. Há opções novas, todas desligadas: chuva do passeio livre, texturas mais nítidas com DLSS, FSR ou XeSS, chão e paredes mais nítidos de lado (16x), reflexos por raios em resolução cheia e quadros em intervalos iguais. As duas últimas podem deixar o jogo mais lento, e ainda não medimos nenhuma.
- **Formato da tela** (aba Jogar e F10 > Tela e FPS): escolha entre 16:9, 16:10, 21:9, 32:9, 3:2 e 4:3, com dez tamanhos novos, como 5120x2160, 3840x1080 e 2880x1920. Em telas largas, o radar e os avisos podem ficar nas bordas ou no centro. **Ainda não vimos nenhum formato fora do 16:9 num monitor desses:** se algo sair do lugar, conte para a gente.
- **Voz que lê as legendas** (aba Jogar e F10 > Controle), desligada de fábrica: uma voz lê cada legenda assim que ela aparece, no idioma dos textos do jogo. Pode ser a voz do Windows, uma voz por IA que roda no seu PC (só em português; o lançador baixa quando você pede) ou a ElevenLabs, com a sua conta: nesse caso o texto das legendas sai do PC e pode ter custo. Ainda não foi ouvida por nós dentro do jogo.
- **Aba Mods:** o lançador agora sabe instalar com um clique 180 dos 291 mods do catálogo; antes eram 99. Isso quer dizer pôr cada arquivo no lugar certo: não testamos cada mod dentro do jogo. Há também ajustes por mod, instalação de um arquivo do seu PC e o botão **Jogar sem mods**, na tela inicial, que vale só para aquela vez. Mods com código continuam desligados até você permitir.
- **Mods com DLL no online:** os mods com DLL que você deixou ligados agora entram também no Multiplayer e no Co-op; antes ficavam sempre de fora. Se você já tinha permitido algum, o lançador pergunta uma vez, antes da primeira partida online. Dá para desligar em **Mods com DLL no online**, na aba Mods. Um servidor ou amigo pode recusar mods diferentes dos dele. Ainda não jogamos uma partida online assim.
- **Aba Online:** quando o servidor pede outra versão do mod, o lançador avisa antes de abrir o jogo, com as duas versões. O mod de online continua o mesmo da 0.6.26 (versão 185); o autor já está na 198, e muitos servidores podem recusar o nosso.
- **Aba Builds:** a busca agora olha outros sites de código além do GitHub, e dá para desligar isso. A atualização baixa só o que mudou, quando o site permite, e pode ser pausada. Antes de trocar de build, a tela mostra o que vai junto e o que não vai, e dá para voltar com um clique.
- **Ajuda das opções com imagens:** cada opção diz o que faz, o que melhora, o que custa e quando vale, e há 48 comparações em imagens. As imagens foram feitas para explicar, com a diferença exagerada: não são fotos do jogo.
- **Controle desenhado** (aba Controle > Meu controle): o lançador mostra o desenho do seu DualSense, DualShock 4 ou controle de Xbox, ou do teclado e mouse, e você clica no botão para mudar o que ele faz. Dá para ter botões diferentes a pé, no carro e no avião. Ainda não conferido no jogo com um controle de verdade.
- **Conquistas e perfil:** quem desbloquear todas as conquistas do jogo ganha a platina do FAVELA, "Lenda do morro". Ela é nossa: não dá pontos nem aparece na conta Xbox. O perfil só diz 100% com as 54 do jogo, e "Trinta firmes" agora conta também com o jogo travado em 30. Dez conquistas do FAVELA também ganharam um desenho novo.
- **Benchmark:** dá para fazer uma série de corridas, com margem de erro, e comparar até 3 configurações com a sua. O resultado diz se foi a placa ou o processador que segurou o seu PC em cada lugar. O botão de gravar o resultado na internet já aparece, mas apagado: o serviço ainda não está no ar. As rotas curta e completa ficam nos mesmos lugares: os resultados da 0.6.26 continuam comparáveis.
- **Relatórios e requisitos:** **Reportar problema** mostra tudo o que vai junto antes de você enviar e depois diz se chegou, se ficou na fila ou se não foi aceito. As 20 perguntas comuns abrem dentro do lançador, com busca e sem internet. Os requisitos só trazem o que foi medido.
- **PC com duas placas de vídeo** (Configurações > Lançador): dá para escolher em qual delas o jogo roda. De fábrica fica na mais forte. A troca ainda não foi testada.
- **Sair do jogo pelo F10** (aba Início): a primeira vez só pergunta, e escolher de novo em até 3 segundos fecha. Se um salvamento já começou, o jogo espera ele terminar. O que você fez desde o último salvamento se perde, e a tela avisa antes. Ainda não conferido por uma pessoa.
- **Mais no lançador:** botões do que tentar depois de uma falha, fechar o jogo pelo lançador, guardar os seus ajustes com nome, ver o registro do jogo com busca e, se você ligar, usar o lançador com o controle.
- **DLSS 5 (experimental, vem desligado):** para GeForce RTX 50, com o DLSS ligado. Precisa do arquivo `nvngx_dlssnr.dll`, da NVIDIA, que não vem com o FAVELA: você aponta o seu na linha DLSS 5 do lançador. Pesa bastante: 9,4 ms por quadro em 4K numa RTX 5090 de notebook. A imagem ainda não foi aprovada e a cor pode mudar.

### Corrigido

- **O som não vai mais para o DualSense quando você liga o cabo.** Pelo cabo, o controle vira uma saída de som do Windows, e o jogo ia atrás dela: o som sumia. Agora o jogo fica na saída em que estava, desde que haja outra ligada. Provado em teste automático; ainda não conferido por uma pessoa.
- **Voltar do mapa com geração de quadros da NVIDIA:** a geração agora espera 0,3 segundo antes de religar depois do mapa, da pausa e do carregamento. Antes ela ligava, desligava e ligava de novo, e dava um tranco. Ainda não conferido por uma pessoa.
- **Objetos que podiam sumir:** corrigido um erro que podia deixar de desenhar tudo o que usasse certos materiais. Achado no código e provado em teste; não sabemos em que lugares do jogo aparecia.
- **O lançador oferece a volta** se a versão nova não abrir: depois de duas tentativas seguidas sem a janela do jogo aparecer, ele pergunta se você quer usar o motor da versão anterior. Nada muda sem o seu sim, os saves ficam onde estão, e dá para desfazer.
- **Iluminação global em Ultra agora é Ultra de verdade.** Até a 0.6.26, quem escolhia Ultra recebia Alta, por uma trava nossa. Agora a luz que rebate e os reflexos usam todos os raios do Ultra. Pesa mais: de 4 a 7 ms por quadro nas nossas primeiras medidas, num só PC, em 4K. A predefinição Ultra também passou a pedir isso; se a sua tela mostrar **Personalizado**, escolha **Ultra** de novo. Quer mais fps? É a primeira opção a baixar para Alta.
- **"Começar sozinho" não espera mais 40 segundos à toa:** ele segue assim que a tela inicial aparece. Conferido por nós num só PC.
- **Iluminação global baixa volta a valer:** nos perfis Series S, Xbox One e Xbox 360, o jogo rodava em Alta mesmo pedindo menos. Agora roda no que o perfil pede, e a imagem desses perfis muda. Ainda não comparado por nós.
- **Relatos mais limpos:** o caminho das suas pastas podia sair nos registros enviados. Agora é apagado antes do envio.
- **Ajustes que não se perdem:** um valor que o lançador não conhece não apaga mais todas as suas opções, e um arquivo de ajustes cortado por queda de energia é recuperado.
- **Internet que para no meio** não prende mais o lançador.

### Para outros PCs

O motor reconhece a placa e o processador e liga sozinho alguns ajustes feitos para eles. **Nada disto foi testado nessas máquinas, porque não as temos**, e não prometemos ganho. Se ajudou ou atrapalhou, conte para a gente.

- **Placas AMD e Intel:** menos shaders preparados ao mesmo tempo, cuidados próprios no ray tracing, um relógio mais preciso para a geração de quadros e uma abertura mais cuidadosa depois de a placa cair duas vezes seguidas.
- **Processadores AMD:** o motor pula uma limpeza de memória que só faz falta no console. Nos **Intel** diferentes do nosso, ele troca de uma vez as instruções do console que esses processadores não têm.
- **PCs de poucos núcleos** (até 12 threads, como os de 6 núcleos): o motor faz menos tarefas ao mesmo tempo, no preparo dos quadros e na leitura do disco, para sobrar processador para o jogo.
- **Placas de pouca memória** (até uns 12 GB): o motor guarda espaço para a geração de quadros e, até 10 GB, usa blocos menores de memória. Nas NVIDIA com menos de 20 GB, um aviso de memória cheia não prende mais a geração de quadros em 2x. A placa integrada ao processador passa a contar também com a memória do PC.
- **Alguns processadores com dois blocos de núcleos (como o Ryzen 9 7950X3D) ou com núcleos de baixo consumo (como os Core Ultra 100H):** o FAVELA escolhe os núcleos que o jogo usa. Para desligar: Configurações > Lançador > **Deixar o FAVELA escolher os núcleos**.

**O jogo piorou?** Em F10 > Experimentos, ligue **Desligar as regras automáticas deste PC** e abra o jogo de novo. Isso não desliga tudo: continuam os cuidados contra defeitos das placas AMD e Intel e o que faz o jogo caber na memória da placa.

### Experimental, desligado

Está no código, mas não muda nada enquanto estiver desligado. Só vai ser ligado depois de provado, e com a imagem igual. As exceções são os ajustes por marca, explicados em **Para outros PCs**, e sete cortes de processador, no primeiro item.

- **Cortes de tempo do processador e da placa:** mais de vinte mudanças novas no preparo e no envio dos quadros, na geometria, nos shaders e no ray tracing; **sete delas, todas do processador, já saem ligadas**. Elas fazem o mesmo trabalho em menos tempo: na nossa primeira medida, num só PC, a varanda do motel foi de 33,5 para cerca de 30 ms por quadro. Falta repetir essa medida, então não é promessa de ganho. As outras saem desligadas, fora as poucas que ligam sozinhas em outros PCs.
- **Ajustes por marca de placa e de processador (AMD, Intel e NVIDIA):** estes ligam sozinhos, só nas peças a que servem, e não foram testados nelas. O que cada um faz está em **Para outros PCs**.
- **Consertos em teste:** rosto escuro com maquiagem, pontos soltos nos reflexos da água e no asfalto, clarões no cabelo, janelas distantes piscando e engasgo ao salvar. Estão escritos, mas ainda não foram conferidos no jogo, e nesta versão não há botão para eles. O da luz tremendo à noite já pode ser ligado por você, também sem prova: **Sombra de faróis e postes mais firme**, em F10 > Experimentos.
- **Limite de espera do Reflex** e **F9 em níveis** continuam como opção, desligados de fábrica. Zona morta, sensibilidade e curva dos analógicos continuam na aba Controle.

### Problemas conhecidos

- **Carro preto por um instante:** num teste nosso em 20/12, com uma versão anterior, dois carros perderam a textura, ficaram quase pretos e voltaram ao normal na hora. Aconteceu uma vez, ainda não sabemos a causa e não há conserto nesta versão. Se você vir, conte pelo **Reportar problema**.
- **Reflexos com ruído na chuva:** em piso molhado, os reflexos podem sair em manchas quebradas e pontos soltos. Visto com a Reconstrução de Raios desligada.
- **Rosto escuro com algumas maquiagens:** no salão, certas maquiagens deixam o rosto e as orelhas escuros e brilhantes, e uma personagem pode aparecer assim.
- **Luz tremendo à noite**, perto de lâmpadas e faróis. Um possível conserto vem desligado e ainda sem prova: **Sombra de faróis e postes mais firme**, em F10 > Experimentos.
- **Salvar causa um engasgo curto**, de um quadro.
- Os outros problemas conhecidos continuam: sem ray tracing, ao ar livre, a imagem fica amarelada debaixo de telhados; desligar o ray tracing pode não baixar o tempo de quadro nos perfis Series S e Xbox 360; sombras quadriculadas em algumas cenas; engasgos no som; eco da voz com o DualSense só no controle; voz do jogo só em inglês; parte dos textos do F10 em inglês nos outros idiomas.

### Instalar

Baixe `FAVELA-Setup-0.6.28.exe` e abra com o lançador fechado. Precisa da **sua própria cópia** do jogo, do Windows 11 e do .NET Desktop Runtime 10 x64. O instalador **não traz arquivo do jogo, tabela BCPack nem as DLLs do DLSS e do XeSS**: o lançador baixa essas DLLs das fontes oficiais. O SHA-256 está em `SHA256SUMS.txt`. O instalador não tem assinatura digital, então o Windows pode avisar.

Motor FAVELA-44, commit `3b22a16`, GPL-3.0: https://github.com/lucasmulte/FAVELA/tree/v0.6.28/motor

### Apoio e Discord

O FAVELA é grátis e continua assim. Apoiar é opcional, de qualquer valor, e ajuda a pagar as ferramentas de IA usadas para corrigir erros, melhorar o desempenho e lançar atualizações.

- **Pix, no Brasil:** [LivePix do PlayMULTe](https://livepix.gg/playmulte).
- **Ko-fi, de qualquer país:** [página do FAVELA no Ko-fi](https://ko-fi.com/favelaa). É novo no lançador: fica ao lado do Pix, em Configurações > Aparência, no cartão **Apoie o FAVELA**.
- **Discord:** para tirar dúvida, dar ideia ou ajudar a testar, entre no [Discord do FAVELA](https://discord.gg/cEvWbuRT9K). O botão também está na barra da esquerda do lançador.

### English

If you are on 0.6.26, 0.6.25 or 0.6.21, the launcher updates with one click. Saves, settings and mods stay as they are. 0.6.27 was not published: everything it would have is here.

This is a big version, in the engine and in the launcher. Tested by the team on **a single PC, with an Intel processor and an NVIDIA RTX 50 card, at 4K**. Nothing was tested on an AMD or Intel card, nor on an AMD processor. This version **does not promise more frames per second**.

**The first start takes longer than usual.** The shader translator changed, so all of them are prepared again, once. On our PC it took about 12 minutes. **Prepare the game now**, on the Play tab, does it before the game opens.

**New**

- **Game sound** (the launcher's Controls tab and F10 > Controller; "Som do jogo" in Portuguese): choose which output the game plays on and how many speakers it uses (automatic, stereo, 2.1, 5.1 or 7.1). You can only choose the speakers Windows says the output has. **Headphones plugged into the controller?** Choose the controller in that list.
- **F10 menu redone:** each tab now has headings by subject, an option that does nothing is greyed out and says why, and one that only counts after reopening the game says so on its own line. Putting a tab back to default can be undone. There are new options, all off: free roam rain, sharper textures with DLSS, FSR or XeSS, sharper floors and walls at an angle (16x), ray-traced reflections at full resolution, and even frame intervals. The last two may make the game slower, and we have not measured any of them yet.
- **Screen shape** (Play tab and F10 > Screen and FPS): choose between 16:9, 16:10, 21:9, 32:9, 3:2 and 4:3, with ten new sizes, such as 5120x2160, 3840x1080 and 2880x1920. On wide screens, the radar and the messages can go at the edges or in the middle. **We have not seen any shape other than 16:9 on such a monitor yet:** if something is out of place, tell us.
- **A voice that reads the subtitles** (Play tab and F10 > Controller), off by default: a voice reads each subtitle as it appears, in the language of the game's texts. It can be the Windows voice, an AI voice that runs on your PC (Portuguese only; the launcher downloads it when you ask) or ElevenLabs, on your own account: then the subtitles' text leaves the PC and may cost money. We have not heard it inside the game yet.
- **Mods tab:** the launcher can now install 180 of the catalogue's 291 mods with one click; it was 99. That means putting each file in the right place: we did not test each mod inside the game. There are also settings for each mod, installing from a file on your PC, and the **Play without mods** button on the Home tab, which counts for that one time only. Mods with code stay off until you allow them.
- **Mods with a DLL online:** the mods with a DLL that you left on now go into Multiplayer and Co-op too; before, they always stayed out. If you had already allowed some, the launcher asks once, before your first online game. You can turn it off in **Mods with a DLL online**, on the Mods tab. A server or a friend may refuse mods that differ from theirs. We have not played an online game this way yet.
- **Online tab:** when a server asks for another version of the mod, the launcher says so before the game opens, with both versions. The online mod is still the one of 0.6.26 (version 185); its author is already on 198, and many servers may refuse ours.
- **Builds tab:** the search now looks at other code sites besides GitHub, and you can turn that off. An update downloads only what changed, when the site allows it, and can be paused. Before you change builds, the screen shows what goes along and what does not, and you can go back with one click.
- **Help with pictures for the options:** each option says what it does, what it improves, what it costs and when it counts, and there are 48 comparisons in pictures. The pictures were made to explain, with the difference exaggerated: they are not pictures of the game.
- **Drawn controller** (Controls tab > My controls): the launcher shows a drawing of your DualSense, DualShock 4 or Xbox controller, or of the keyboard and mouse, and you click a button to change what it does. You can have different buttons on foot, driving and flying. Not checked in the game with a real controller yet.
- **Achievements and profile:** unlocking every achievement in the game gives you FAVELA's platinum, "Legend of the hill". It is ours: it gives no points and does not show on the Xbox account. The profile only says 100% with all 54 of the game's, and "Steady thirty" now also counts with the game locked at 30. Ten of FAVELA's achievements also have a new picture.
- **Benchmark:** you can make a series of runs, with a margin of error, and compare up to 3 configurations with yours. The result says whether the card or the processor held your PC back in each place. The button that records the result on the internet is there, but greyed out: the service is not up yet. The short and full routes stay in the same places: results from 0.6.26 can still be compared.
- **Reports and requirements:** **Report a problem** shows everything that goes along before you send it, and then says whether it arrived, is waiting or was not accepted. The 20 common questions open inside the launcher, with a search and without internet. The requirements only have what was measured.
- **PCs with two graphics cards** (Settings > Launcher): you can choose which one the game runs on. By default it is the fastest. Changing it has not been tested yet.
- **Quit the game from F10** (Home tab): the first time it only asks, and choosing it again within 3 seconds closes the game. If a save has already started, the game waits for it to finish. What you did since the last save is lost, and the screen says so first. Not checked by a person yet.
- **More in the launcher:** buttons for what to try after a failure, closing the game from the launcher, keeping your settings under a name, seeing the game's log with a search and, if you turn it on, using the launcher with a controller.
- **DLSS 5 (experimental, off by default):** for GeForce RTX 50, with DLSS on. It needs NVIDIA's file `nvngx_dlssnr.dll`, which does not come with FAVELA: you point to yours in the launcher's DLSS 5 line. It is heavy: 9.4 ms per frame at 4K on a laptop RTX 5090. Its picture is not approved yet, and the colour may change.

**Fixed**

- **The sound no longer goes to the DualSense when you plug in the cable.** Over the cable the controller becomes a Windows sound output, and the game followed it: the sound went away. The game now stays on the output it was using, as long as another one is connected. Proved in an automatic test; not checked by a person yet.
- **Coming back from the map with NVIDIA frame generation:** generation now waits 0.3 seconds before it turns back on after the map, a pause or a loading screen. It used to turn on, off and on again, which gave a jolt. Not checked by a person yet.
- **Objects that could go missing:** fixed an error that could leave out everything drawn with certain materials. Found in the code and proved in a test; we do not know where in the game it showed.
- **The launcher offers the way back** if the new version does not open: after two starts in a row in which the game's window does not show up, it asks whether you want to use the previous version's engine. Nothing changes without your yes, the saves stay where they are, and it can be undone.
- **Global illumination at Ultra is now real Ultra.** Up to 0.6.26, choosing Ultra gave you High, because of a lock of ours. The light that bounces and the reflections now use all of Ultra's rays. It is heavier: 4 to 7 ms per frame in our first measurements, on one PC, at 4K. The Ultra preset now asks for it too; if your screen says **Custom**, choose **Ultra** again. Want more fps? It is the first option to lower to High.
- **"Start on its own" no longer waits 40 seconds for nothing:** it goes on as soon as the title screen shows. Checked by us on one PC.
- **Low global illumination works again:** in the Series S, Xbox One and Xbox 360 profiles, the game ran it at High even when asked for less. Now it runs at what the profile asks for, and the picture of those profiles changes. Not compared by us yet.
- **Cleaner reports:** the path of your folders could go out in the logs that were sent. It is now removed before sending.
- **Settings that do not get lost:** a value the launcher does not know no longer resets all your options, and a settings file cut short by a power failure is recovered.
- **A connection that stops half way** no longer hangs the launcher.

### For other PCs

The engine recognises the card and the processor and turns on by itself some settings made for them. **None of this was tested on those machines, because we do not have them**, and we promise no gain. If it helped or made things worse, tell us.

- **AMD and Intel cards:** fewer shaders prepared at once, care of their own in ray tracing, a more precise clock for frame generation, and a more careful start after the card fails twice in a row.
- **AMD processors:** the engine skips a memory clean-up that only the console needs. On **Intel** processors other than ours, it replaces, once and for all, the console's instructions that those processors do not have.
- **PCs with few cores** (up to 12 threads, such as those with 6 cores): the engine does fewer things at once, when preparing frames and when reading from the disk, to leave more of the processor to the game.
- **Cards with little memory** (up to about 12 GB): the engine keeps room for frame generation and, up to 10 GB, uses smaller blocks of memory. On NVIDIA cards with less than 20 GB, a warning that the memory is full no longer holds frame generation at 2x. Graphics built into the processor now also count the PC's memory.
- **Some processors with two blocks of cores (such as the Ryzen 9 7950X3D) or with low-power cores (such as the Core Ultra 100H):** FAVELA picks the cores the game uses. To turn it off: Settings > Launcher > **Let FAVELA pick the cores**.

**Did the game get worse?** In F10 > Experiments, turn on **Turn off this PC's automatic rules** and open the game again. This does not turn everything off: what guards AMD and Intel cards against faults, and what makes the game fit the card's memory, stays on.

**Experimental, off**

It is in the code, but changes nothing while it is off. It will only be turned on once proved, and with the same picture. The exceptions are the settings by brand, explained in **For other PCs**, and seven processor cuts, in the first item.

- **Processor and graphics card time cuts:** more than twenty new changes in how frames are prepared and sent, in geometry, shaders and ray tracing; **seven of them, all in the processor, already ship on**. They do the same work in less time: in our first measurement, on one PC, the motel walkway went from 33.5 to about 30 ms per frame. That measurement still has to be repeated, so it is not a promise of a gain. The others ship off, except for the few that turn on by themselves on other PCs.
- **Settings by brand of card and processor (AMD, Intel and NVIDIA):** these turn on by themselves, only on the parts they are for, and were not tested on them. What each one does is in **For other PCs**.
- **Fixes being tested:** dark face with make-up, loose dots in the reflections on water and on the road, flashes in the hair, distant windows that flicker, and the hitch when saving. They are written, but not checked in the game yet, and this version has no switch for them. The one for the light that shakes at night can already be turned on by you, also with no proof: **Steadier headlight and street-lamp shadows**, in F10 > Experiments.
- **Reflex wait limit** and **F9 in levels** remain as options, off by default. Dead zone, sensitivity and curve of the sticks remain in the Controls tab.

**Known issues**

- **A car that turns black for a moment:** in one of our tests on December 20, with an earlier version, two cars lost their texture, turned almost black and came back right away. It was seen once, we do not know the cause yet and there is no fix in this version. If you see it, tell us through **Report a problem**.
- **Noisy reflections in the rain:** on wet ground, reflections can come out as broken patches and loose dots. Seen with Ray Reconstruction off.
- **Dark face with some make-up:** in the salon, some make-up leaves the face and ears dark and shiny, and a character can show up like that.
- **Light that shakes at night**, near lamps and headlights. A possible fix ships off, with no proof yet: **Steadier headlight and street-lamp shadows**, in F10 > Experiments.
- **Saving causes a short hitch**, of one frame.
- The other known issues remain: without ray tracing, outdoors, a yellowish picture under roofs; turning ray tracing off may not lower the frame time in the Series S and Xbox 360 profiles; blocky shadows in some scenes; sound stutters; an echo of the voice with the DualSense as controller only; the game's voices only in English; some F10 texts in English in the other languages.

## 0.6.26
Lançador 0.6.26 (o mesmo da 0.6.25) + motor **FAVELA-42** (commit [`c3c112a`](https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor)).

Quem está na 0.6.25 ou na 0.6.21 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

É a 0.6.25 com três mudanças no motor; o lançador é o mesmo. Testado em **um só PC, com processador Intel e NVIDIA RTX, em 4K**. Nada foi testado em placa AMD ou Intel. Esta versão **não promete mais quadros por segundo**: o que mudou foi a regularidade dos quadros.

### O que mudou

- **Menos travadinhas** (processadores sem a instrução `clzero`, como os Intel): cerca de uma vez por segundo, o jogo parava de 15 a 21 ms esperando uma consulta ao Windows. Agora o motor renova essa resposta antes, fora das tarefas do jogo. Medido em duas cenas, alternando com e sem a mudança: os quadros longos (acima de 1,3 vez a mediana) caíram de **49 em 3.620 para 5 em 3.716**, e o tempo dos piores quadros (p99) de **41 a 48 ms para 34 a 36 ms**. A média ficou na mesma faixa: uma cena cerca de 2 ms mais rápida, a outra 0,5 ms mais lenta. Em processador que tem `clzero`, nada muda.
- **Geração de quadros dinâmica da NVIDIA com fila própria:** a entrega da imagem saiu da fila em que o jogo desenha, que ficava parada cerca de 4 ms por quadro. Medido com um par de passadas por cena: essa espera foi de 4,0 a 4,2 ms para 0, o atraso ficou de 3 a 5 ms menor e a mediana baixou de 0 a 1,6 ms, conforme a cena. Uma das passadas saiu inválida, então a medida está incompleta. Usa cerca de 100 MB a mais de memória de vídeo em 4K. Sem essa geração de quadros, nada muda.
- **Benchmark:** a faixa mostrada durante a medida agora traz os milissegundos por quadro ao lado do FPS real, uma linha com a imagem (saída, upscaler e resolução interna, geração de quadros) e o relógio de verdade: tempo decorrido e total estimado. O tempo restante não sobe mais nem para enquanto o mundo abre.

**Uma partida de verdade, que não é medida controlada:** em cerca de 4 h 20 de jogo livre nesse PC, com esta versão, a mediana dos trechos de 5 segundos ficou perto de 30 ms por quadro, o p99 mediano perto de 36 ms (era perto de 49 numa partida da 0.6.25) e cerca de 10% dos trechos tiveram algum quadro acima de 50 ms (eram de 91% a 97%). Na maior parte da partida a geração de quadros estava em 2x fixo, não na dinâmica. Os lugares, a duração e parte dos ajustes eram diferentes; serve de indício, não de prova. Os números medidos são os dos itens acima. Nessa partida houve 1 congelamento e o som foi reaberto 4 vezes.

### Continua igual à 0.6.25

- **Benchmark** curto e completo, aba Controle, F10 novo, pré-definições de gráficos e saves de outros programas.
- **F9 em níveis**, desligado de fábrica. Zona morta, sensibilidade e curva dos analógicos.
- **Limite de espera do Reflex:** desligado de fábrica. **DLSS 5:** a opção aparece, mas ainda não pode ser ligada.
- Quem vem da 0.6.21 passa por parte do preparo dos shaders mais uma vez. O botão **Preparar o jogo agora**, na aba Jogar, faz isso antes de abrir o jogo.

### Problemas conhecidos

- **Iluminação global em Ultra segue rodando como Alta**, por uma trava nossa: em Ultra apareciam manchas azuis. Sua escolha continua salva, e o F10 avisa.
- **Reflexos com ruído na chuva:** em piso molhado, os reflexos podem sair em manchas quebradas e pontos soltos. Visto com a Reconstrução de Raios desligada. Causa ainda não encontrada.
- **Rosto escuro com algumas maquiagens:** no salão, certas maquiagens deixam o rosto e as orelhas escuros e brilhantes, e uma personagem pode aparecer assim. Causa ainda não confirmada.
- **Som some ao ligar o DualSense no cabo:** pelo cabo, o controle vira uma saída de som do Windows, e o som do jogo pode ir para ela. No Windows, em Configurações > Sistema > Som, não deixe o DualSense como saída padrão.
- **Voltar do mapa com geração de quadros:** a geração desliga no mapa e, na volta, engasga por um instante. Correção prevista para a próxima versão.
- Os problemas conhecidos da 0.6.25 continuam: sem ray tracing, ao ar livre, a imagem fica amarelada debaixo de telhados; desligar o ray tracing pode não baixar o tempo de quadro nos perfis Series S e Xbox 360; sombras quadriculadas em algumas cenas; engasgos no som; eco da voz com o DualSense só no controle; voz só em inglês; parte dos textos do F10 em inglês nos outros idiomas.

### Instalar

Baixe `FAVELA-Setup-0.6.26.exe` e abra com o lançador fechado. Precisa da **sua própria cópia** do jogo, do Windows 11 e do .NET Desktop Runtime 10 x64. O instalador **não traz arquivo do jogo, tabela BCPack nem as DLLs do DLSS e do XeSS**: o lançador baixa essas DLLs das fontes oficiais. O SHA-256 está em `SHA256SUMS.txt`.

Motor FAVELA-42, commit `c3c112ad266a0d3c048040407cd026b852a89112`, GPL-3.0: https://github.com/lucasmulte/FAVELA/tree/v0.6.26/motor

### English

If you are on 0.6.25 or 0.6.21, the launcher updates with one click. Saves, settings and mods stay as they are.

This is 0.6.25 with three changes in the engine; the launcher is the same. Tested on **a single PC, with an Intel processor and an NVIDIA RTX card, at 4K**. Nothing was tested on an AMD or Intel card. This version **does not promise more frames per second**: what changed is how even the frames are.

**What changed**

- **Fewer small hitches** (processors without the `clzero` instruction, such as Intel's): about once a second the game stopped for 15 to 21 ms waiting for a question to Windows. The engine now renews that answer ahead of time, off the game's own tasks. Measured in two scenes, alternating with and without the change: long frames (over 1.3 times the median) fell from **49 in 3,620 to 5 in 3,716**, and the time of the worst frames (p99) from **41 to 48 ms to 34 to 36 ms**. The average stayed in the same range: one scene about 2 ms faster, the other 0.5 ms slower. On a processor that has `clzero`, nothing changes.
- **NVIDIA's dynamic frame generation on a queue of its own:** presenting the picture left the queue the game draws on, which stood still for about 4 ms a frame. Measured with one pair of runs per scene: that wait went from 4.0 to 4.2 ms to 0, the delay became 3 to 5 ms shorter, and the median dropped by 0 to 1.6 ms, depending on the scene. One of the runs was invalid, so the measurement is incomplete. It uses about 100 MB more video memory at 4K. Without this frame generation, nothing changes.
- **Benchmark:** the strip shown while it measures now has the milliseconds per frame beside the real FPS, a line about the picture (output, upscaler and render size, frame generation) and the real clock: time elapsed and estimated total. The time left no longer goes up, and no longer stops while the world opens.

**One real game, which is not a controlled measurement:** in about 4 h 20 of free play on that PC, with this version, the median of the 5-second stretches stayed near 30 ms a frame, the median p99 near 36 ms (it was near 49 in a game of 0.6.25), and about 10% of the stretches had a frame over 50 ms (it was 91% to 97%). For most of that game frame generation was at fixed 2x, not dynamic. The places, the length and some of the settings were different; it is a hint, not proof. The measured numbers are the ones in the items above. That game had 1 freeze, and the sound was reopened 4 times.

**Known issues**

- **Global illumination at Ultra still runs as High**, because of a lock of ours: at Ultra there were blue blotches. Your choice stays saved, and F10 says so.
- **Noisy reflections in the rain:** on wet ground, reflections can come out as broken patches and loose dots. Seen with Ray Reconstruction off. Cause not found yet.
- **Dark face with some make-up:** in the salon, some make-up leaves the face and ears dark and shiny, and a character can show up like that. Cause not confirmed yet.
- **Sound goes away when the DualSense is plugged in by cable:** over the cable the controller becomes a Windows sound output, and the game's sound can go to it. In Windows, under Settings > System > Sound, do not leave the DualSense as the default output.
- **Coming back from the map with frame generation:** generation turns off on the map and hitches for a moment on the way back. A fix is planned for the next version.
- The known issues of 0.6.25 remain: without ray tracing, outdoors, a yellowish picture under roofs; turning ray tracing off may not lower the frame time in the Series S and Xbox 360 profiles; blocky shadows in some scenes; sound stutters; an echo of the voice with the DualSense as controller only; English voices only; some F10 texts in English in the other languages.

## 0.6.25
Lançador 0.6.25 + motor **FAVELA-40** (commit [`783df3d`](https://github.com/lucasmulte/FAVELA/tree/v0.6.25/motor)), GPL-3.0 ([código-fonte](https://github.com/lucasmulte/FAVELA/tree/v0.6.25/motor)). As versões 0.6.22 a 0.6.24 foram só testes internos e não saíram.

Quem está na 0.6.21 atualiza com um clique no lançador. Saves, ajustes e mods ficam como estão.

Testado em **um só PC, com NVIDIA RTX, em 4K**. Nada foi testado em placa AMD ou Intel. Esta versão **não promete mais quadros por segundo** com as opções de fábrica.

**Depois de atualizar, parte dos shaders é preparada de novo, uma vez.** O botão **Preparar o jogo agora**, na aba Jogar, faz isso antes de abrir o jogo.

### Novidades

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

### Correções

- **Som cortando:** quando o Windows atrasava o áudio por um instante, o jogo fechava e reabria a saída de som, cortando quase 1 segundo, às vezes dezenas de vezes por partida (também no DualSense). Agora esses atrasos curtos são esperados sem reabrir. Se a saída sumir de verdade, o som volta quando ela voltar.
- **Sem ray tracing:** interiores que ficavam pretos agora têm luz. Medido em um quarto do jogo.
- **Perfil Xbox 360:** fios e folhas não aparecem mais pontilhados.
- **Iluminação global em Ultra roda como Alta** por enquanto. Sua escolha continua salva, e o F10 avisa.

### Vem desligado

- **Limite de espera do Reflex** (aba DLSS e F10, só NVIDIA): em cenas pesadas tirou de 5 a 10 ms por quadro, mas **aumentou o atraso do controle de 6 a 17 ms**. Medido em um só PC, com poucas repetições.
- **DLSS 5:** a opção aparece, mas ainda não pode ser ligada, porque a imagem não foi aprovada.
- **Limpeza da memória de vídeo** quando ela passa do limite do Windows.
- **Voz por IA:** aparece no lançador, mas travada (veja os problemas conhecidos).

### Problemas conhecidos

- **Sem ray tracing, ao ar livre:** imagem amarelada e clara demais debaixo de telhados, e poças que refletem pouco céu.
- **Desligar o ray tracing pode não baixar o tempo de quadro** nos perfis Series S e Xbox 360.
- **Sombras quadriculadas** em algumas cenas externas e **engasgos no som**: causas ainda não encontradas. Se acontecer, use **Reportar problema**.
- **DualSense só no controle:** pode sobrar eco da voz no PC.
- **Voz em português:** só há voz em inglês. A voz por IA aparece no lançador, mas travada: no teste, o motor ainda não reconheceu as falas das cenas.
- **Mais rápido sem perder muito:** num PC com RTX 5090 de notebook em 4K, trocar quase tudo de Ultra para as opções de um perfil no estilo PS5 Pro tirou de 4 a 6 ms por quadro.
- Parte dos textos do F10 ainda aparece em inglês nos outros idiomas.

### Instalar

Baixe `FAVELA-Setup-0.6.25.exe` e abra com o lançador fechado. Precisa da **sua própria cópia** do jogo, do Windows 11 e do .NET Desktop Runtime 10 x64. O instalador **não traz arquivo do jogo, tabela BCPack nem as DLLs do DLSS e do XeSS**: o lançador baixa essas DLLs das fontes oficiais. O SHA-256 está em `SHA256SUMS.txt`.

Motor FAVELA-40, commit `783df3deb7b6d63df5da46a447ad73379cc08014`, GPL-3.0: https://github.com/lucasmulte/FAVELA/tree/v0.6.25/motor

### Outras mudanças

- Mods com código continuam bloqueados no online, e a tela agora diz isso.
- Esta versão publica também o código dos motores da 0.6.19 à 0.6.21, que tinham saído sem ele.

### Créditos (GPL-3.0)

zeldapkmn (reflexos em Ultra), Darner, VIda e VI-Patch de ZiZc3 (efeitos de câmera), VGLALALA (amostradores), aqu1nex e larp-nerr (iluminação em Ultra), larpcity e skuza-oss/vodka; lugares do benchmark: AvixWinner, kylepelham, gtadb.org e Open GTA 6 Map (CC BY 4.0). Detalhes em [CREDITOS.md](CREDITOS.md).

## 0.6.21
Lançador 0.6.21 + o mesmo motor da 0.6.20 (**FAVELA-37**, commit 3067ab3). [Código-fonte do motor](https://github.com/lucasmulte/FAVELA/tree/c8f4514deb8d11b83c229ad1473f741c20ab7fdc/motor), publicado depois, com a 0.6.25.
- O instalador passa a levar o lançador completo em arquivo único: corrige a falha ao reabrir depois de instalar a 0.6.20.
- A janela guarda o resultado da atualização mesmo quando uma mensagem de progresso chega atrasada.

## 0.6.20
Lançador da 0.6.19 + motor **FAVELA-37** (commit 3067ab3). Trocada no mesmo dia pela 0.6.21; a página de download não está mais no ar. [Código-fonte do motor](https://github.com/lucasmulte/FAVELA/tree/c8f4514deb8d11b83c229ad1473f741c20ab7fdc/motor), publicado depois, com a 0.6.25.
- Entrada e F10 novos, preparo dos shaders dentro da janela do jogo e o resultado dos mods por partida.
- Corte de uma espera do processador (K5), desligado por padrão.

## 0.6.19
Lançador 0.6.19 + motor **FAVELA-36** (commit 4c303ee). [Código-fonte do motor](https://github.com/lucasmulte/FAVELA/tree/161629a626aef92f149d124ee7f6c5486695fde5/motor), publicado depois, com a 0.6.25.
- **Builds da comunidade:** downloads que continuam de onde pararam, SHA-256 do projeto conferido quando publicado, e gestão de versões.
- **Adicionar à Steam**, em Configurações > Lançador.
- **Mods** em cartões com foto e atualização; revisão das abas Online, Saves, DLSS/FSR/XeSS, Conquistas, Fotos e Benchmark.
- **Motor:** portes de preparo de CPU do vodka e FP16 nativo em dois programas ligado por padrão. A nota original dizia "sem mudança de motor"; o motor era outro, o FAVELA-36, no lugar do FAVELA-34 da 0.6.18.

## 0.6.18
Lançador 0.6.18 + motor **FAVELA-34** (commit b66399b).
- **A tabela BCPack é baixada pelo lançador** da página de releases do FAVELA (hoje, do anexo da v0.6.17; a 0.6.18 não anexa a tabela) e instalada só se tiver 77.982 bytes e o SHA-256 conhecido. O instalador não traz a tabela.
- **FP16 nativo por programa** (experimental, desligado por padrão; NVIDIA, AMD e Intel): caixa em Configurações > Tela; dois programas em meia precisão nativa (`LARP_NATIVE_FP16_PROGRAMS=padrao`). Medido só em NVIDIA (−1,27 ms no ABBA leve, tela inicial igual byte a byte); em AMD/Intel, não testado.
- **Degrau PC (Extremo)** na linha Qualidade, acima do PS5 Pro, marcado pelo lançador como experimental e não recomendado (o motor declara `perfil_extremo=1`).
- Seis correções portadas do larpcity/larp: #6856, #6855, #6862 (`LARP_LIST_GUARDS`, ligado), #6859 (`LARP_FENCE_THRESHOLDS`, ligado), #6803 e #4950.
- O motor já entende `LARP_PRESENT_SYNC` e `LARP_REFLEX_LIMIT_US`, mas o lançador ainda não as manda; DLSS 5 só preparado, travado e invisível.
- **Medido no jogo** (4K, RT, DLSS Qualidade, sem geração de quadros, cópia do save, ABBA de 300 s no mundo): 0.6.17 com 35,1 ms de mediana e 0.6.18 com 35,2 ms (+0,1 ms, dentro do ruído; p95 igual, 36,0 ms), TDR 0. Com o FP16 por programa ligado, 34,25 ms (−0,95 ms).
- Fora desta versão: o preparo dos shaders dentro da janela do jogo.
- Depois de atualizar, os shaders são preparados de novo uma vez.

## 0.6.17
Lançador 0.6.17 (o mesmo da 0.6.16) + motor **FAVELA-33** (commit 0a4e615).
- **Ligações promovidas ligadas por padrão** (porte do vodka v0.7.2): as visões constantes estáticas das tabelas viram visões de raiz, no tamanho exato de cada uma. Medido no jogo (4K, RT, DLSS Qualidade, FG 2x, cópia do save), ABBA na mesma sessão: 40,2/40,5 → 38,7/38,8 ms por quadro (**−1,5/−1,7 ms**); na prova original do mecanismo, **−2,0 ms** (39,3 → 37,3). `LARP_PROMOTE_TABLE_CBV=0` volta ao jeito antigo.
- Guarda exata da assinatura de raiz (nada é promovido se não couber; nenhum desenho some); os dois programas de computação do bloco do sol rodam sem as visões promovidas; correção das leituras constantes sobre bytes escritos por um programa da mesma lista (cópia na placa; leitura no lugar limitada a 256 B).
- Limite de quadros **120** e **Ilimitado** (até 144) aparecem no lançador: o motor declara `fps_ilimitado=1`.
- Geração de quadros da Intel (XeSS FG) com a chave do XeLL (`frame_generator = xess`); não testado em placa Intel.
- Portes do larpcity/larp #6576 (cadeia de eliminação protegida) e #6706 (janelas de sombra recusam faixas tomadas; desligado por padrão).
- Depois de atualizar, os shaders são preparados de novo uma vez.

## 0.6.16

Lançador 0.6.16 com o **mesmo motor da 0.6.15** (FAVELA-32, commit 724bac8, já testado no jogo). O motor novo vem numa próxima versão, depois de testado no jogo.

- Página **Desempenho** funcionando: lê as suas partidas do FAVELA nos registros do motor e atualiza durante o jogo.
- **Mods com um clique:** "Instalar e ativar", interruptor Ativado/Desativado e uma única confirmação para mods com código.
- **Reconstrução de raios:** usa a DLL oficial já baixada, com os botões "Instalar" e "Ligar o ray tracing" no cartão.
- **Intel:** XeSS em "Quem gera os quadros" liga a geração da Intel de verdade, com o ícone da Intel.
- **Online:** lista de servidores em cartões, com grupos, busca, ordem e filtro de região.
- **Início:** etiquetas de estado no topo e o botão JOGAR/CONTINUAR sempre na barra de baixo.
- Sem o aviso falso "a última atualização não foi aplicada".

## 0.6.15

Lançador 0.6.15 + motor **FAVELA-32** (commit 724bac8, código em [`motor/`](motor/)). Quem está na 0.6.14 atualiza com um clique no próprio lançador.

Medido no jogo (4K, RT, DLSS Qualidade, geração de quadros 2x, cópia do save): mesmo tempo da 0.6.14 na mesma sessão (~40,4 ms por quadro; 0.6.14 40,5/40,3, 0.6.15 40,4/40,6). Sem quedas nem erros da placa. O motor final (724bac8) foi testado de novo do mesmo jeito: 40,3/40,6 ms, sem travar nem perder a placa.

> **O que foi testado onde:** tudo o que roda no jogo foi visto **só no PC de referência do projeto, com uma NVIDIA RTX**. Os portes para **AMD** e o **XeSS da Intel** **não foram testados em nenhuma placa AMD ou Intel de verdade** (não temos nenhuma): passaram só nos testes automáticos, e na NVIDIA eles ficam desligados ou não mudam nada. O XeSS também ainda não rodou no jogo na nossa RTX. Se você tem Radeon ou Arc, mande o registro pelo **Reportar problema**.

### Primeira abertura depois de atualizar
- O tradutor de shaders mudou de novo, então **a preparação dos shaders roda mais uma vez**, como na primeira vez. **Preparar o jogo agora**, na aba Jogar, faz isso antes de abrir o jogo.

### Imagem
- **Fumaça e partículas piscando na NVIDIA** (porte da correção de partículas do vodka v0.7.1, 0585b408, que vem do LarpCity #6131 de lysergia25, depois do #4326 de brunofgmag, e do #6509 de Yahiake): numa placa de 32 lanes, alguns programas do console rodavam partidos em duas metades que se atrapalhavam (cartões de partícula com a textura ou a posição de outro emissor, fumaça piscando; num laço com barreira, risco de travar a placa). Esses programas agora rodam em pares de lanes. No teste no jogo na nossa RTX, o motor aplicou a correção em 13 programas; **se a fumaça piscando sumiu de vez na tela ainda precisa de mais gente conferindo**. `LARP_SPLIT_PAIRS=0` volta ao jeito antigo.
- **Água:** duas correções no resolve da água (VODKA #1285 de PoolBoyVI e as gravações em resolução cheia, como no vodka v0.7.1) e o registro desse resolve conferido dentro do buffer que o jogo executa (de Nerr/larp-nerr f73e22b, via #533 de aqu1nex, como no vodka v0.7.1). Sob `LARP_WATER_RESOLVE` (ligado).
- **Telas com mais de 4096 pixels de largura** (por exemplo 5120x1440 nativo): a faixa escura à direita some, porque o tamanho de render fica dentro do que a iluminação do jogo consegue listar (porte do larpcity/larp #6127, de jfm1894). Saídas de até 4096 de lado (4K incluso) não mudam.
- **Geração de quadros sem entradas velhas** depois de um upscale que falhou ou de uma lista descartada (VODKA #1143, de ilovetoscam).
- **Texturas com "apelido" atualizadas depois de uma escrita** (porte do larpcity/larp #6697, de vanya890, 98b6413d): uma visão que lê a memória de outra textura em outro formato é copiada de novo quando a textura de origem foi escrita desde a última cópia; antes, ela podia ficar com texels velhos. Correção de imagem, ligada; `LARP_ALIAS_REFRESH=0` volta ao jeito antigo.

### Mods
- **Catálogo da comunidade (PortWatch)** na aba Mods do lançador: busca, categorias e cartões lidos do catálogo público do [PortWatch](https://portwatch-vi.xyz) (só leitura, com cópia guardada para usar sem internet). Cada mod tem um tipo: **dados** (instala só depois de o arquivo ser conferido como dados), **código** (DLL/ASI: só com a chave "Permitir mods com código", desligada por padrão, e uma confirmação por mod que lista cada arquivo) ou **app externo** (só abre a página no GitHub). O download vem **só do lançamento no GitHub do próprio mod** e é conferido pelo SHA-256 que o GitHub publica; sem ele, ou se não bater, o arquivo é recusado e apagado. O lançador nunca executa um arquivo baixado, e **uma sessão online nunca recebe mods com código**.
- **Carregador de mods nativos sem carregar duas vezes com o ViceHook** (porte do larpcity/larp #2741, de VicO, 95974ea7): numa pasta de mods com `ViceHook.dll`, os `.asi` ao lado ficam para o ViceHook, em vez de rodarem duas vezes (ou falharem com o erro 126). Se o ViceHook não carregar, o motor carrega os `.asi` como antes. **Cada arquivo de mod ganha uma linha no registro** (carregado, falhou com o erro do Windows, deixado para o ViceHook ou pulado por já existir com o mesmo nome numa pasta anterior).

### Intel XeSS (novo; não testado em placa Intel)
- **XeSS Super Resolution** como terceiro upscaler (`upscaler = xess`), nunca o padrão.
- **XeSS Frame Generation com XeLL** como terceiro jeito de gerar quadros (`frame_generation_backend = xess`): **2x fora da Intel** (3x e 4x só numa placa Intel, como a licença da Intel exige; nada é destravado). Enquanto ele gera, Reflex, Anti-Lag 2 e o nosso ritmador ficam desligados.
- Porte do vodka (0585b408, `xess.rs` e `xefg.rs`; o `xefg.rs` do vodka credita MrEikka/jaxe). As DLLs da Intel **não vêm no instalador**: o lançador baixa do lançamento oficial (intel/xess v3.0.2), confere tamanho, SHA-256 e a assinatura da Intel, e não modifica nada.
- **Teste:** só testes automáticos (os do lançador com um GitHub falso). **Ainda não rodou no jogo em nenhuma placa**, nem na nossa RTX. Se faltar a DLL ou a placa recusar, o motor volta ao upscaler e à geração de quadros de antes.

### AMD (portes de estabilidade; não testados em placa AMD)
Portes do larp-amd (iceboerg00 e colaboradores) e do vodka-rdna (VGLALALA), cada regra presa ao fabricante da placa: a NVIDIA continua como estava, a não ser que uma chave seja ligada.
- **Geração da placa AMD pelo id do dispositivo** (`LARP_AMD_GEN`): uma RX 9070 XT com driver novo não é mais tomada por uma RX 6000.
- **Shaders sem quads vivos** (`LARP_NO_LIVE_QUADS`): na AMD, os cinco shaders dos relatos de "device removed"; na Intel, todos; na NVIDIA, nenhum.
- **Visões coerentes** (`LARP_COHERENT_VIEWS`) nos shaders de computação que passam dados entre barreiras: ligado na AMD.
- **Proteção do compilador da AMD** (`LARP_COMPILER_GUARD`): uma falha dentro do `amdxc64.dll` ao criar um pipeline é pega em vez de derrubar o jogo. Só na AMD.
- **No máximo 8 tarefas de pipeline na AMD** quando ninguém escolhe (`LARP_PIPELINE_WORKERS`), e um mesh deixado de fora nas RX 9000 (`LARP_AMD_LEAVE_OUT`).
- **Barreira da fila de cópia** desligada na AMD nativa, onde travava a cópia (larpcity/larp #2593, de mynzjerko). `LARP_COPY_ENHANCED_BARRIER` escolhe à mão.
- **Opcionais, desligados por padrão:** geração de quadros do FSR pela swap chain da própria AMD, com a correção do piscar (`LARP_FSR_FG_PROXY`), e manter o layout de leitura das texturas do jogo (`LARP_KEEP_SRV_LAYOUT`, do vodka-rdna 098203d).
- **Teste:** só testes automáticos; nada disto rodou numa placa AMD. As correções do FSR3 para o rastro dos carros, a sombra e as bordas, do larp-amd, ficaram para outra rodada.

### Motor e estabilidade (larpcity/larp)
- **Esperas pela placa com limite** (#3372, de larping-clanker): uma placa removida ou travada não congela mais o jogo para sempre sem nada no registro; a cada segundo o motor confere se a placa caiu.
- **Vistas de buffer liberadas continuam válidas enquanto estão seguradas** (#6652, de aptenstudio; `LARP_SLOTFREE_BUFFER_HOLD`, ligado).
- **Escritas de arquivo e do DirectStorage chegam à cópia da placa** (#6653, de aptenstudio; `LARP_WATCH_TOLD_FEED`, ligado).
- **Vistas antigas depois de um reset do renderizador** não copiam mais por cima de bytes que já são da placa (#5071, de larping-clanker; `LARP_HEAP_TAKEN_DEFER`, ligado).
- **Limite das construções de ray tracing** na revisão que entrou no larpcity/larp (#6369, correção de DixonEurAnoos, PR de gamingwithhomie): o tamanho que o jogo deu é lido uma vez, na chamada.
- **Carregador:** menos memória ao mapear as DLLs do jogo (#3078, de vanya890). Só na abertura.
- **Opcionais, desligados até um A/B no jogo:** heaps próprios para os render targets (#4573, de Rohan03x; `LARP_COMMITTED_RT_PLACED_TEST=1`) e envios grandes partidos em grupos (#3326, de larping-clanker; `LARP_SEND_PREP=1`).
- Para diagnóstico: esperas da fila de cópia por tipo de cópia (#6532, de ExzoTikStyle, com `LARP_CARD_TIMES`) e capturas em tamanho cheio (#6507, de ExzoTikStyle, `LARP_CAPTURE_FULL=1`).

### Motor e estabilidade (vodka v0.7.1 e outros)
- O tradutor **restaura os seus modos quando uma tradução falha** (VODKA #1505, de hodenbaer): antes, um shader que falhava podia deixar o próximo traduzido errado.
- **Se o disco não deixa guardar um shader traduzido**, ele é usado da memória em vez de o pipeline falhar (Whiskey v0.1.1, de frizzynero, como citado no vodka v0.7.1).
- **Fechar o F10 com um analógico com drift** devolve o controle ao jogo em no máximo 2 s (VODKA #1078, de chooranBaba, e #1118, de oVolkra).
- Toques antigos não contam numa pressão nova depois de uma pausa na leitura do controle (vodka v0.7.1).
- Uma faixa de tags invertida ou fora dos limites é recusada (VODKA #1397, de pLexiiCoGrapher); testes de endereços de texturas 3D grossas (#991 de oVolkra, larpcity/larp #3845 e #4123, caso de Altroo).
- Opcional: manter a textura completa quando uma troca parcial falha (`LARP_MIPS_KEEP_WHOLE=1`, desligado).

### Preparação dos shaders e abertura automática
- A abertura automática do save (`LARP_AUTO_START`) **nunca aperta nada sem um save para continuar**: num perfil vazio, nenhuma tela de primeira vez ou de termos é respondida no lugar do jogador.
- Na preparação pelo lançador, a segunda parte que não pode começar (a cópia de dados do lançador não tem save) **termina na hora**, em vez de esperar 180 s; ela fica para o primeiro jogo.

### Lançador e instalador
- **Idioma na primeira abertura:** o instalador e o lançador perguntam o idioma, com **English primeiro (o padrão)** e **Português (Brasil)** em segundo. A escolha do instalador vale para o lançador, e o jogo e o F10 seguem a mesma escolha. Quem já tem um idioma escolhido não é perguntado de novo.
- **Servidor do Discord:** botões **Discord** e **GitHub** na barra lateral, logo acima de Configurações (convite [discord.gg/cEvWbuRT9K](https://discord.gg/cEvWbuRT9K)). Só abrem com o seu clique; se o navegador não abrir, o link aparece para copiar.
- **Passe de design 042 do Codex:** marcas novas e próprias (NVIDIA, AMD, Intel, DirectX 12, Discord, GitHub e outras, todas na mesma grade quadrada, desenhadas por nós e não os logotipos das empresas; também nas marcas do F10), janela de idioma nova, **no lançador, o consentimento dos registros com duas escolhas de peso igual** (nada vem marcado e **nada é enviado antes de você escolher**; no instalador também: duas escolhas, nenhuma marcada)" já marcada, que você pode desmarcar, e a escolha muda a qualquer hora em Configurações), janelas de confirmação próprias no lugar das do Windows, imagens novas no instalador e o catálogo de mods no mesmo desenho.
- A janela de consentimento dos registros não aparece mais por cima dos testes automáticos do lançador.
- **Passe visual do Codex:** espaçamentos, botões principais, animações e foco do teclado revistos. Em janelas estreitas, Reportar, Perguntas comuns, Requisitos e Sobre vão para um menu **Mais** no topo.
- **Telas novas:** Início com o cartão do save (Continuar, foto, porcentagem, tempo jogado), aba **Desempenho** com o histórico das partidas, **Atualizações** com canais (Estável, Beta e Experimental) e histórico, **Diagnóstico** que só lê e pergunta antes de corrigir, **Aparência** com seis temas e cor própria sempre legível, **Perfil e conquistas**, e uma seção de nuvem na aba Saves (Google Drive opcional; sem conta, tudo fica no PC).
- **Apoie o FAVELA:** um cartão fechado em Configurações, acima de Aparência, com o QR do LivePix (feito pelo Codex). Só abre com o seu clique; nada é registrado nem enviado.
- **Aba DLSS:** as seções da NVIDIA (Imagem, Geração de quadros, Ray Reconstruction) dobráveis, o **FSR da AMD acima dos componentes**, a marca do fabricante em cada linha e o botão **Instalar recomendados** (ideia do lançador do vodka): instala, um por vez e pela instalação oficial de cada linha, só o que falta para a sua placa; nunca Agility, Streamline nem extras não oficiais.
- **Intel XeSS** na aba Jogar e nos Componentes do motor, baixado só do lançamento oficial da Intel.
- **Extras não oficiais em qualquer NVIDIA:** o DLSS INT8 Accelerator e o Universal MFG-Unlocker podem ser instalados em qualquer placa NVIDIA. Fora do suporte dos autores (por exemplo numa RTX 50), a linha avisa e **pede confirmação**; só depois do sim o motor aceita (`LARP_EXTRAS_ANY_GPU=1`). Continuam escondidos, desligados por padrão e por conta do jogador; numa placa que não é NVIDIA ficam desligados. Desinstalar nunca é bloqueado.
- **Desempenho: o "1% low" agora é honesto.** O motor registra só cinco pontos por janela de cerca de 5 s, e o lançador mostrava a mediana dos P99 das janelas, que escondia quadros lentos. Agora ele **estima** o P99 com os quadros de todas as janelas e diz isso ("P99 estimado por janelas"). Partidas medidas do jeito antigo não são comparadas com as novas. O modo da geração de quadros lido do registro do motor aparece em palavras.

Os autores de cada porte estão em [CREDITOS.md](CREDITOS.md).

### Pendentes conhecidos
- **Mods extremos:** gerar pessoa/animal funciona (testado no jogo); virar personagem ainda não funciona e aparece indisponível.
- **Halo da geração de quadros** da NVIDIA continua.
- **AMD e Intel:** os portes desta versão não foram testados em placas AMD e Intel de verdade.

### Testes
- **No jogo, nesta versão, na nossa RTX:** o tempo do quadro está em **Desempenho**, acima; no aquecimento, o motor aplicou a correção das partículas em 13 programas e preparou os shaders sem nenhuma falha.
- O motor final (724bac8, com a correção #6697 e o carregador de mods novo) foi testado de novo no jogo: 40,3/40,6 ms, sem travar nem perder a placa.
- Cada porte e correção do motor veio com testes automáticos das partes que muda (o carregador de mods com um carregador de mentira no lugar do Windows, a #6697 com os testes do larpcity/larp); o lançador passou em todos os seus autotestes, inclusive os do catálogo de mods, do idioma e dos botões da comunidade.
- **Não testado:** nada em placa AMD ou Intel; o XeSS em nenhuma placa no jogo.

## 0.6.14

Lançador 0.6.14 + motor **FAVELA-31** (commit e9e8a21, código em [`motor/`](motor/)). Quem está na 0.6.13 atualiza com um clique no próprio lançador.

> **Desempenho medido:** no jogo, em 4K com ray tracing, DLSS Qualidade e geração de quadros 2x, numa cópia do save, a 0.6.13 ficou em **cerca de 41,4 ms por quadro** e a 0.6.14 em **cerca de 38,6 ms** (**cerca de 2,8 ms a menos**). O ganho vem principalmente da correção de dois shaders de decalque (abaixo). As outras otimizações de CPU desta versão não foram medidas uma a uma no jogo.

### Primeira abertura depois de atualizar
- O tradutor de shaders mudou, então **a preparação dos shaders roda de novo uma vez**, como na primeira vez. **Preparar o jogo agora**, na aba Jogar, faz isso antes de abrir o jogo.

### Desempenho
- **Dois shaders de decalque corrigidos** (`LARP_DECAL_CB`, agora ligado por padrão): os dois programas que projetam decalques seguem os desvios do próprio console em vez de uma forma que colocava duas barreiras a cada troca do laço. É daqui que vem a maior parte dos ms a menos medidos acima, e a imagem foi conferida igual. `LARP_DECAL_CB=0` volta ao jeito antigo.
- **Otimizações de CPU por desenho** no motor: menos travas, cópias e alocações em cada desenho (nomes de pipelines guardados por número, texturas emprestadas em vez de copiadas, a lista de passos de cada envio reaproveitada, o contador de desenhos descartados por lista; este último é porte do larpcity/larp #6453, de aptenstudio). Algumas outras ficaram atrás de chaves desligadas até serem medidas.

### Imagem
- **Ray Reconstruction (DLSS), experimental e desligado por padrão:** a opção fica no F10 > NVIDIA e DLSS (ou `LARP_DLSS_RR=1`). Porte do vodka (779af6e4, 08aa0a43 e ad61e457), que por sua vez é o porte do larpcity/larp PR #930 de wh1te-rgb (commits de Swaizhd). No teste no jogo, ele rodou no lugar do DLSS Super Resolution **sem queda** e custou **cerca de 3 ms**. Os limpadores de ruído do próprio jogo continuam ligados, então **o ganho de imagem pode ser pequeno**. Nossas proteções a mais: só liga com memória de vídeo sobrando, desiste sozinho se a placa ficar sem memória ou se o NGX recusar, e volta ao DLSS normal em qualquer falha.
- **Preset K do DLSS nas RTX 20 e 30** quando nenhum preset é escolhido (porte do larpcity/larp #6611, de aptenstudio e Dr.Jumbled): segundo o PR de origem, numa RTX 3080 o K rodou cerca de 15% mais rápido que o M (medição do autor, não nossa). As RTX 40 e 50 continuam no M. O lançador sempre manda o preset escolhido, então isso vale só para partidas sem ele.
- **Samplers saneados:** valores do console fora das faixas do Direct3D 12 são corrigidos antes de criar o sampler, e o filtro anisotrópico com mips pontuais é usado onde a placa suporta (porte do larpcity/larp #6531, de ExzoTikStyle). `LARP_ANISO_POINT_MIP=0` mantém os mips lineares.

### HDR
- **HDR na aba Jogar e no F10 > Tela e FPS:** ligar e desligar, brilho máximo em nits (automático ou de 400 a 4000) e brilho da interface (80 a 500, 150 de fábrica). Vale ao abrir o jogo. O Windows também precisa estar com o HDR ligado (Configurações > Sistema > Tela > Usar HDR).

### Lançador
- **Aba Saves em três colunas** (Single, Multiplayer e Co-op), com fotos.
- **Seção Mundo e desempenho:** distância de renderização, multidão e trânsito.
- **Painel Componentes do motor:** DLSS, Ray Reconstruction, FSR, SDL3 e Streamline, com instalação oficial e verificada.
- **Extras não oficiais**, escondidos e desligados por padrão: o **DLSS INT8 Accelerator** de sdli1995 (só RTX 20 e 30) e o **Universal MFG-Unlocker** de dashdogy (só RTX 20, 30 e 40). Eles são baixados só das páginas dos próprios projetos, não vêm com o FAVELA, não são da NVIDIA nem do FAVELA, e o uso é **por conta do jogador**. O motor confere cada arquivo pelo SHA-256 antes de carregar; se algo não bater, fica o DLSS oficial.
- **O registro da partida agora é enviado de verdade** ao fim de cada partida; antes esse envio estava quebrado.
- O arquivo de configuração do lançador (`launcher.json`) ficou protegido.
- Várias correções de saves, favoritos e backups.
- A janela **não trava mais** durante tarefas pesadas.

### F10 e opções
- **Uma escala só para a distância de visão** no F10 > Geometria (20% a 150%), que mexe junto na distância de objetos, da grama e no corte de objetos pequenos (porte do larpcity/larp #6574, de vanya890). Um valor próprio de qualquer um dos três continua valendo para ele.
- **O `settings.ini` mais robusto:** um arquivo que não pôde ser lido (salvo em ANSI, preso por outro programa, OneDrive fora do ar) **não é mais sobrescrito** por um arquivo de uma linha só; e uma mudança do F10 que não pôde ser gravada é tentada de novo e gravada ao fechar o jogo.

### Motor e estabilidade
- **Proteções em comandos do Direct3D 12:** cópias de um recurso para ele mesmo, limpezas de profundidade sem nada para limpar, leituras de consultas e desenhos indiretos fora dos limites são barrados (porte do larpcity/larp #6533, de ExzoTikStyle). `LARP_LIST_GUARDS=0` volta ao jeito antigo.
- **Tela de controle desconectado do próprio jogo** quando o controle em uso cai (porte do larpcity/larp #6582, de tasoby, com o trabalho de LloydNicholson). `LARP_PAD_DROP_SCREEN=0` desliga.
- **Paginador:** uma página pequena nova só é aceita se couber no orçamento junto com os blocos do mapa que ainda não foram contados (porte do larpcity/larp #6584, de mihalij). `LARP_PAGER_PAGE_CHARGE=0` volta ao jeito antigo.
- **Pipelines do mundo:** o limite de pipelines guardados no carregamento passa a depender da memória livre e é contado sem passar do limite (porte do larpcity/larp #6458, de aptenstudio). Guardá-los continua **opcional** (`LARP_KEEP_WORLD_LOAD=1`), desligado por padrão.

Os autores de cada porte estão em [CREDITOS.md](CREDITOS.md).

### Pendentes conhecidos
- **Virar animal nos Mods extremos ainda não funciona:** nesta versão do jogo, a fila que o jogo usa para trocar o modelo do personagem não tem quem a atenda. **Gerar animal funciona.**
- **Halo da geração de quadros:** o contorno fino em volta do personagem com a geração de quadros da NVIDIA continua.
- **Ray Reconstruction:** experimental; o ganho de imagem pode ser pequeno enquanto os limpadores de ruído do jogo continuam.

### Testes
- **No jogo, nesta versão:** o tempo do quadro (0.6.13 cerca de 41,4 ms, 0.6.14 cerca de 38,6 ms, numa cópia do save, em 4K com ray tracing, DLSS Qualidade e geração de quadros 2x), a imagem dos shaders de decalque (igual) e o Ray Reconstruction (rodou sem queda, cerca de 3 ms a mais).
- Cada porte e correção do motor veio com testes automáticos das partes que muda.

## 0.6.13

Lançador 0.6.13 + motor **FAVELA-30** (commit 8b8a694, código em [`motor/`](motor/)). Quem está na 0.6.12 atualiza com um clique no próprio lançador.

> **Desempenho:** esta versão **não promete ms a menos**. No teste no jogo desta versão, em 4K com ray tracing, DLSS Qualidade e geração de quadros 2x, com as opções do testador quase todas no Ultra, o jogo ficou em **cerca de 40 ms por quadro**. A leitura de mips com AVX2 (abaixo) só foi medida fora do jogo.

### Imagem
- **Sombra do sol em degraus e piscando:** parte das caixas que o jogo usa para decidir onde há sombra (vistas de 12 bytes no heap gráfico) ficava vazia, e o shader lia zeros ali. Agora essas vistas são feitas (porte do larpcity/larp a582c51, de smacket-dev, PR #827; a mesma ideia está no vodka #1615, de hodenbaer). No teste no jogo, **0 vistas vazias por minuto**. Se a escada e as piscadas sumiram de vez na tela ainda precisa de mais gente conferindo: se você ainda vê, conte para nós pelo **Reportar problema**. `LARP_LOOSE_RGB32=0` volta ao jeito antigo.

### Controle
- **Voz das ligações no alto-falante do DualSense** em qualquer canal de voz do jogo (os 16, `SpchDsp_0` a `SpchDsp_15`). O jogo escolhe um canal diferente para cada ligação, e antes só alguns iam para o controle: a ligação que caía em outro tocava só no som do PC. Conferido nos testes automáticos. `LARP_DS_SPEAKER_GROUPS` ainda deixa escolher a lista.

### Mods extremos
- **Virar personagem ou animal** e **gerar pessoa ou animal:** na 0.6.12 o executor de scripts dos mods nunca rodava, então o pedido dizia "feito", nada mudava, e todo pedido seguinte era recusado com "já tem um modelo carregando". A 0.6.13 mexe nesse executor, mas **virar e gerar ainda não funcionam no jogo**: no teste no jogo com este mesmo código, o executor não rodou nenhum pedido e a troca não aconteceu. O que já se viu funcionando: o pedido **não trava mais** em "carregando"; ele se solta sozinho (cerca de 16 a 20 segundos no teste), avisa, e o próximo pedido é aceito.
- As teclas da janelinha de mods e o ping do Online agora são chaves do próprio menu (a 0.6.12 gravava essas chaves e, na abertura seguinte, avisava que não as conhecia).

### Lançador
- **Opções iguais no lançador e no F10** em todos os modos (Single, Multiplayer e Co-op): o que você muda num aparece no outro. Os saves continuam separados.
- As opções da aba Jogar **não ficam mais cinza** depois de fechar o jogo.
- **Configurar para o meu PC > Desfazer** não volta mais uma cópia antiga por cima de opções que você mudou depois (no lançador ou no F10): nesse caso ele recusa e não grava nada.
- **Convite pela internet ligado de fábrica** (o serviço de convites foi publicado).
- **Arte do jogo no painel "Preparando os shaders":** a imagem é lida da pasta do seu próprio jogo, no seu PC. O FAVELA não distribui nenhuma arte do jogo.

### Motor e estabilidade
- **Paginador de memória mais seguro:** limites e contas conferidos para nunca passar do fim nem dar a volta (porte do larpcity/larp #6541, de ExzoTikStyle).
- **Texturas pretas e verdes ou falha da placa depois de muitas trocas de textura:** vistas que ainda apontavam para uma textura já liberada agora são aposentadas na hora (porte do larpcity/larp #6491, de ExzoTikStyle; substitui o #4831, de ZorionTen, com a correção de ordem das travas de Altroo; issue #4810).
- **Leitura de mips com AVX2** quando o jogo lê de volta um nível de textura que ainda não foi enviado à placa (porte do larpcity/larp #6555, de vanya890, com a otimização original de ows, #4969). Fora do jogo, na memória de envio (write-combined), essa leitura ficou cerca de 20 a 35 vezes mais rápida; **no jogo não foi medido**. Os bytes são os mesmos (testado). `LARP_MIP_AVX2=0` desliga.
- **`LARP_COPY_SLAB=0`** (para diagnóstico): cada cópia do jogo é reservada sozinha na placa, sem as "lajes" de cópias (porte do vodka #1634, de VGLALALA). Sem a chave, nada muda.

Os autores de cada porte estão em [CREDITOS.md](CREDITOS.md).

### Pendentes conhecidos
- **Halo da geração de quadros:** o contorno fino em volta do personagem com a geração de quadros da NVIDIA continua.
- **Virar e gerar nos Mods extremos:** ainda não funcionam no jogo (no teste, nenhum pedido rodou); a correção continua.
- **Sombra em degraus:** a causa achada no registro foi corrigida (0 vistas vazias no teste), mas ainda precisa de mais gente conferindo na tela.

### Testes
- **No jogo, nesta versão:** a correção da sombra (0 vistas vazias por minuto), o teste dos Mods extremos (acima) e o tempo do quadro (cerca de 40 ms em 4K com ray tracing, DLSS Qualidade e geração de quadros 2x).
- Cada porte e correção do motor veio com testes automáticos das partes que muda; a sincronia das opções do lançador tem um autoteste novo.

## 0.6.12

Lançador 0.6.12 + motor **FAVELA-29** (commit d8c7313, código em [`motor/`](motor/)). Quem está na 0.6.11 atualiza com um clique no próprio lançador.

> **Aviso honesto:** muita coisa desta versão é nova e ainda foi pouco testada no jogo, por nós e por outros jogadores. Quando o motor desta versão foi fechado, ele ainda não tinha sido jogado do começo ao fim. Se algo der errado, o botão **Reportar problema** do lançador ajuda muito, e **Voltar à versão anterior** devolve a 0.6.11.
>
> **Desempenho:** esta versão **não promete ms a menos**. O único ganho medido no jogo nesta semana é o −1,6 ms das cópias, que já veio na 0.6.11. Os portes desta versão mexem em imagem e estabilidade; o tempo do quadro deles ainda não foi medido.

### Primeira abertura depois de atualizar
- O tradutor de shaders mudou, então **a preparação dos shaders roda de novo**, como na primeira vez (no PC de referência, cerca de 10 minutos). Isso acontece uma vez só.
- **Preparar o jogo agora** (lançador): prepara os shaders antes de abrir o jogo, sem som e sem janela, e você entra pronto, em vez de esperar na telinha. O **JOGAR** também confere sozinho se falta preparar.
- **Uso da CPU** na telinha de preparação: um botão discreto escolhe 50%, 80%, 90% ou 100% do processador enquanto os shaders são preparados (também no F10 > Desempenho). Menos CPU = o PC fica mais leve, mas a preparação demora mais.

### Imagem
- **Lote do tradutor de shaders** (portes do larpcity/larp e do vodka): correções para a **sombra do sol em degraus**, sombras que somem ou piscam com a câmera, quadradinhos nos reflexos da pintura e do vidro dos carros e retângulos de céu velho na neblina. As correções vieram de outros projetos e passaram nos testes automáticos; **ainda não foram conferidas no jogo por nós**.
- **Água preta com a luz indireta (GI) no Ultra:** corrigida (porte do vodka #533). `LARP_WATER_RESOLVE=0` e `LARP_GI_ULTRA_FIX=0` voltam ao jeito antigo.
- **Nuvens em degraus:** as texturas 3D "grossas" (nuvens e volumes) agora são lidas do lugar certo (porte do larpcity/larp #4123).
- **Geração de quadros com barras de cinema:** a linha fina que tremia na borda das barras nas cenas de cinema tem uma correção nova, **desligada por padrão** (`LARP_FG_BARS=1` para testar). Também entrou a correção do larpcity/larp #5190, que avisa o Streamline das barras da janela quando a tela tem outro formato (ligada).
- **DLAA no Series S:** o gráfico do Series S agora aceita o DLAA (NVIDIA) em saídas de até 1440 linhas (porte do vodka bc10254c).
- **Resoluções novas:** 16:10 (2560x1600, 1920x1200, 1680x1050, 1280x800) e 1600x900. Ainda não foram vistas no jogo.

### Predefinições
- A escada agora tem os nomes dos consoles: **Xbox 360 < Xbox One < Xbox Series S < Xbox Series X Médio < Xbox Series X Alto < PS5 Pro < PC**, e **Personalizado** quando você mexe nas opções. São os mesmos nomes no lançador, no menu do jogo e no F10.
- **PS5 Pro** é provisório: o Alto do Series X com só as melhorias que já se provaram limpas. **PC** põe tudo no máximo, custe o que custar.
- **Configurar para o meu PC** (aba Jogar): o lançador olha a sua placa, o processador e a memória e escolhe uma predefinição e opções para você.

### Menu F10
- **Setas aplicam sem Enter:** ← e → já mudam a opção. As que refazem a imagem aplicam sozinhas um instante depois; as que precisam reiniciar dizem isso na linha e o **Reiniciar agora** (F12 ou Y) reinicia de uma vez.
- A **predefinição** fica no topo da aba Imagem.
- **Marcas brancas** pequenas mostram de quem é cada opção (NVIDIA, AMD, Xbox, PlayStation, PC).
- Opções **ao vivo** para teste, **desligadas por padrão**: trocar o modo da geração de quadros sem reiniciar (`LARP_FG_BACKEND_LIVE=1`) e a qualidade dos reflexos sem reiniciar (`LARP_REFLECTION_LIVE=1`).
- **Mods extremos** (nova aba, experimental): virar outra pessoa ou um animal, mudar de tamanho, trocar de carro, carro que pula e mais. **Mods do jogo** ganharam seletores (estrelas de procurado, clima, hora exata, velocidade do jogo), proteções por tipo de dano e qualquer veículo do jogo. Parte desses mods (estrelas, clima, hora) foi provada no jogo numa versão de teste; o resto ainda não.
- **Janelinha de mods:** uma janela pequena e transparente num canto, com todos os mods e busca, por cima do jogo enquanto você joga. Atalhos de teclado e de controle (todos desligados até você escolher).

### Online e co-op
- Nova tela **Online** no lançador, mais simples: três escolhas grandes, passos numerados e o modo avançado recolhido. **Single, Multiplayer e Co-op têm saves separados.**
- **Ping e região** dos servidores antes de entrar; no F10, a aba **Rede** mostra o ping (agora, mínimo, médio e máximo), a perda de pacotes e o servidor. Dá para pôr o ping embaixo do contador de fps.
- A aba **Online** do F10 mostra as funções da sessão e os comandos do servidor.

### Lançador
- **Guia da primeira abertura:** algumas telas curtas, uma escolha em cada, com **Pular** em todas.
- **Preparar o PC:** num clique (o Windows pede permissão uma vez), ajusta a memória de shaders da NVIDIA em 2 GB só para o FAVELA, o modo de desenvolvedor, o arquivo de paginação e o agendamento de GPU. Mostra cada ajuste antes, e **Desfazer** volta tudo.
- **Relatos automáticos, com o seu consentimento:** o registro de cada partida vai ao projeto já limpo (sem nome, pastas, saves nem arquivos do jogo). Você escolhe na instalação ou na primeira abertura, e pode desligar em Configurações. **Reportar problema** agora envia direto, sem precisar de conta no GitHub, e guarda uma cópia na Área de Trabalho. Veja as [Perguntas comuns](docs/PERGUNTAS-COMUNS.md).
- **Voltar à versão anterior:** se uma atualização der errado, um botão devolve a versão de antes.
- **FSR (AMD) incluso** no instalador, e o botão **Baixar o FSR** foi consertado (ele recusava os arquivos da AMD).
- **Prévias das opções:** um quadrado ao lado de cada opção mostra a diferença na imagem, com fotos feitas no seu PC, com o seu próprio jogo (botão **Gerar prévias**; as fotos ficam só no seu PC).
- **Um idioma só:** o jogo segue o idioma do lançador e do F10 (pt-BR ou inglês), em vez do idioma do Windows.
- **Ícones de marca brancos** no lançador e no F10.

### Estabilidade
- **Queda 0x80000003** no meio do jogo (o jogo ficava sem "contexto" livre num engasgo): agora ele espera até 5 s por um livre (porte do vodka #1428). `LARP_BATCH_TAKE_WAIT=0` desliga.
- **Ray tracing:** geometrias defeituosas (sem triângulos ou com números inválidos) viram vazias antes de chegar à placa, o que evita comportamento indefinido no driver (porte do larpcity/larp #6551). `LARP_RT_GEOMETRY_SANITIZE=0` desliga.
- **Vídeos e cenas:** a thread do vídeo não fica mais presa num só núcleo com `LARP_CORES=free` (porte do larpcity/larp #6542).
- **Memória:** quando o jogo junta duas áreas de memória e isso falha, as áreas vizinhas voltam ao lugar (porte do vodka #1393).
- **Mensagem de "placa removida" mais clara:** o registro diz o motivo exato (removida, travada, reiniciada, erro do driver, falta de memória), a memória de shaders da NVIDIA e quantos pipelines estavam vivos.
- Chaves novas, todas **desligadas** por padrão, para testes A/B: piso de prioridade para as threads do jogo (`LARP_TITLE_PRIORITY_MIN`, vodka #1588), prioridade alta para quem grava as listas da placa (larpcity/larp #6004), DPI por monitor (`LARP_DPI_AWARE`), plano de interface em 4K com geração de quadros (`LARP_UI_PLANE_4K`), estruturas de topo do ray tracing para traçar mais rápido (`LARP_TLAS_FAST_TRACE`), instruções do console trocadas no lugar em processadores Intel (`LARP_PATCH_WAITS`, `LARP_PATCH_INSERTQ`) e limites de texturas e de armazenamento do vodka (#1296, #1276, #1294). Desligadas, o motor faz o mesmo de antes.

Os autores de cada porte estão em [CREDITOS.md](CREDITOS.md).

### Pendentes conhecidos
- **Halo da geração de quadros:** o contorno fino em volta do personagem com a geração de quadros da NVIDIA continua.
- A **sombra em degraus** tem correções novas (acima), mas ainda não conferidas no jogo.
- **Sair do jogo** na coluna da esquerda do menu de pausa ainda não está pronto.

### Testes
- O motor passou nos testes automáticos (1.541 na montagem da 0.6.12; depois os portes finais passaram nos testes das partes que eles mudam). O lançador passou nos autotestes.
- **Ainda não vistos no jogo:** o lote do tradutor (sombras, água, nuvens), DLAA no Series S, resoluções 16:10 e 1600x900, barras de cinema, Preparar o jogo agora, uso da CPU na preparação, prévias, janelinha e mods extremos, tela Online nova, Configurar para o meu PC e Voltar à versão anterior.

## 0.6.11

Lançador 0.6.11 + motor **FAVELA-28** (commit 0549472, código em [`motor/`](motor/)). Quem está na 0.6.9 ou na 0.6.10 atualiza com um clique no próprio lançador.

### Desempenho
- **Cópias pela fila de cópia da placa:** as cópias que antes iam no meio da fila de desenho agora vão todas pela fila de cópia. Medido no jogo com ray tracing ligado, DLSS Qualidade e geração de quadros 2x, no mesmo lugar e com a mesma cópia do save: **40,0 ms por quadro contra 41,6 ms (−1,6 ms)**, repetido, sem mudar nenhuma opção de imagem. Quem quiser o jeito antigo: `LARP_INLINE_COPY_KB=2048`.

### Abertura (preparação dos shaders)
- **Abertura completa:** na primeira vez, a telinha de preparação cobre as **duas levas** de shaders do jogo e só entrega o jogo quando não sobra nada para preparar; antes, a segunda leva aparecia como uns 14 s de tela preta. Provado no jogo com o cache vazio: parte 1 e parte 2 inteiras na telinha e entrega sem tela preta; com o cache pronto, uma parte só, de poucos segundos.
- Tempo restante mais honesto (só desce, salvo um atraso real), avisos na telinha (shader grande, pouca memória, bateria), progresso no botão da barra de tarefas e o PC não dorme enquanto prepara. Esc curto minimiza a telinha.
- Um erro ao preparar um shader não trava mais a abertura: o shader é dado como perdido e a preparação segue.

### Imagem
- **Árvores e arbustos corrigidos:** na troca de nível de detalhe o jogo mistura dois modelos; enquanto a variante certa era preparada, os dois apareciam inteiros e as árvores pareciam ganhar e perder folhas. Agora aparece um de cada vez (`LARP_QUAD_CUT`, ligado). Confirmado no jogo pelo usuário.
- Com a memória de shaders da NVIDIA maior que a padrão, o motor guarda mais shaders já desenhados, e objetos não aparecem tarde a cada início.
- **Trava da distância de detalhe:** o jogo regravava a distância de detalhe do mundo para 1,0 algum tempo depois de começar, então o Ultra (4) e o Baixo (0,25) só valiam no começo. Agora o valor da predefinição é mantido. Acima de 1,0 ele é limitado pela memória da placa (menos de 10 GB: 1,0; menos de 15 GB: 2,0), porque 4 passava do orçamento de uma placa de 8 GB. `LARP_LOD_HOLD=0` desliga a trava.
- **Nativo de verdade, separado do DLAA:** "Nativo" agora é a imagem em 100% com o TAA do próprio jogo, sem IA (antes, com o upscaler desligado, o jogo desenhava em 2/3 da tela). **DLAA** (NVIDIA, 100%) e **FSR Native AA** (AMD, 100%) são escolhas à parte. No gráfico do Series S o nativo vira Qualidade, porque o jogo não aceita desenhar no tamanho da tela ali.
- **Reflex 2 (Frame Warp), experimental e desligado por padrão:** o motor pede o componente da NVIDIA ao próprio driver (nada dele vem no instalador) e confere a assinatura da NVIDIA antes de usar. Não funciona junto com a geração de quadros.
- **Predefinições para PC fraco:** **Mínimo · Xbox One** (abaixo do Baixo · Series S) e **Xbox 360** (o mínimo do mínimo: saída 1280x720, upscaler em Ultra Desempenho, sem geração de quadros, 30 fps). A linha **Console** ganhou Xbox One e Xbox 360 e anda junto com a predefinição. Em placa de pouca memória, o motor usa blocos de memória menores.
- **Densidade de pedestres e de trânsito** (F10 > Geometria, de 0% a 150%; 100% é o do jogo).
- Reflexos: trocar a qualidade avisa que vale na próxima partida (trocar no meio podia derrubar o jogo).
- Ultrawide, nativo e 4K: a luz indireta não deixa mais um pedaço da tela com imagem velha.

### Mecânicas (nova aba no F10)
- **Primeira pessoa** (também em Configurações > Tela > Motor FAVELA, no menu do jogo), desligada por padrão.
- **Campo de visão** em quatro linhas: terceira e primeira pessoa, a pé e no veículo.
- **Câmera do veículo volta ao centro:** ligada, desligada ou automática.
- **Sem barras de cinema** (vale a partir do próximo início).
- Tudo desligado (o do jogo) por padrão, e só age na versão do jogo que o motor conhece: se algo não confere, a opção diz e não mexe em nada.

### Controles
- **DualSense:** as dicas do jogo mostram os botões do PlayStation (antes podiam mostrar teclas do teclado), e o **alto-falante** do controle volta a tocar pelo Bluetooth (o rádio da polícia).
- **Ligações no alto-falante do DualSense:** as ligações do celular do jogo também tocam no controle, como no PS5 (a TV continua com o som). O canal foi achado no jogo, durante uma ligação.
- Teclado e mouse: toques rápidos não se perdem mais quando o jogo engasga.

### Lançador
- Backup na nuvem mais confiável: restaurar pode ser cancelado, desfaz por partes se falhar e mostra mensagens claras.
- **Códigos de convite** na aba Online (o serviço ainda não está no ar: por enquanto a aba avisa que ele não está configurado).
- Conquistas sem nome no catálogo aparecem como "Conquista do jogo nº N"; textos do HDR atualizados.
- Menu do jogo: a aba **Gráficos** própria existe no motor, mas fica **desligada** nesta versão (experimental).

### Estabilidade
- Cerca de 30 portes do larpcity/larp (estabilidade do ray tracing, memória da placa, cópias de texturas, Streamline e espera dos compiladores). No teste parado eles não mudam o tempo do quadro; servem para menos travadas e quedas. Créditos em [CREDITOS.md](CREDITOS.md).
- Mais portes do larpcity/larp e do vodka: limite de cada construção de estrutura de ray tracing pelo espaço que o jogo deu (evita perder a placa), amostradores de reserva que não são mais apagados, cache de pipelines no disco sem cópia extra e com fila limitada. Créditos em [CREDITOS.md](CREDITOS.md).
- Chaves novas, todas **desligadas** por padrão, para testes A/B: agrupar barreiras, juntar escritas pequenas no heap, testes do halo da geração de quadros e outras. Desligadas, o motor faz o mesmo de antes.

### Pendentes conhecidos
- **Halo da geração de quadros:** um contorno/rastro fino em volta do personagem com a geração de quadros da NVIDIA. As chaves de teste já estão no motor, mas ainda não resolveram.
- **Sombra em degraus:** a borda da sombra do sol aparece em degraus. É um defeito antigo, ainda sem correção.

### Testes
- O motor passou nos testes automáticos (1.189 testes). O motor desta versão foi aberto no jogo fora do instalador: a abertura completa foi provada numa rodada com o cache vazio, e o usuário jogou com ele (árvores corrigidas, controle funcionando; foi nesse teste que se achou o canal da ligação, e a ligação no controle com o padrão novo ainda não foi ouvida por ele). **O instalador em si não foi aberto no jogo.** Continuam sem ser vistos em jogo: Reflex 2, Nativo de verdade, Xbox 360 / Mínimo, aba Mecânicas, densidade e os códigos de convite.

## 0.6.10

Lançador 0.6.10 + motor FAVELA-26 (versão de teste). Botões "?" com explicações nas opções (FSR, geração de quadros, qualidade, modo de tela), ajuda das opções avançadas e traduções.

## 0.6.9

Lançador 0.6.9 + motor FAVELA-26. Quem está na 0.6.8 atualiza com um clique no próprio lançador.

### Correção
- **Tela de carregamento sem a arte:** em PCs onde nenhuma imagem tinha sido escolhida, a tela que prepara os shaders aparecia só com um fundo cinza. Agora ela usa a imagem de abertura do **seu próprio jogo** (a mesma que o console mostra, lida da pasta do jogo) e, se não houver, a arte do FAVELA.

### Lembrete
- Na **primeira** abertura num PC novo, a preparação dos shaders pode levar bastante tempo, dependendo do processador (de alguns minutos a perto de uma hora). Ela acontece só uma vez; das outras vezes o jogo abre rápido. Dá para apertar **Esc** e jogar enquanto ela termina.

## 0.6.8

Lançador 0.6.8 + motor FAVELA-26. Quem está na 0.6.7 atualiza com um clique no próprio lançador.

### Correção
- **Tela de carregamento sem a arte:** em PCs onde nenhuma imagem tinha sido escolhida, a tela que prepara os shaders aparecia só com um fundo cinza. Agora ela usa a arte do próprio FAVELA.

### Lembrete
- Na **primeira** abertura num PC novo, a preparação dos shaders pode levar bastante tempo, dependendo do processador (de alguns minutos a perto de uma hora). Ela acontece só uma vez; das outras vezes o jogo abre rápido. Dá para apertar **Esc** e jogar enquanto ela termina.

## 0.6.7

Lançador 0.6.7 + motor FAVELA-26. Quem está na 0.6.6 atualiza com um clique no próprio lançador.

### Correção
- **Travadas no centro da cidade:** a memória da placa enchia (o cache de texturas do motor crescia sem limite) e o jogo caía para menos de 10 fps. Agora o cache é liberado antes de a placa transbordar. A imagem não muda: é só a reserva do motor.
- O registro do jogo mostra, a cada minuto, quanto cada parte do motor ocupa na placa (ajuda a investigar travadas).

## 0.6.6

Lançador 0.6.6 + motor FAVELA-25. Quem está na 0.6.5 atualiza com um clique no próprio lançador.

### Tabela BCPack mais fácil
O FAVELA precisa da **sua própria tabela BCPack** (`bcpack-tables.bin`). Ela **não vem com o FAVELA** e o FAVELA nunca a baixa. Sem ela o jogo roda, mas algumas texturas do chão e dos mapas ficam pretas.
- O lançador **procura sozinho** o seu arquivo: primeiro em Downloads, Área de Trabalho, Documentos e na pasta do jogo, depois em todos os discos, na mesma busca que acha o jogo. Se achar, instala e avisa.
- Se não achar, o aviso mostra o botão **Escolher o meu arquivo BCPack…**, ou você pode **arrastar o arquivo** para cima do aviso. O lançador confere o arquivo e o coloca no lugar certo.
- Basta fazer isso **uma vez**: as atualizações não mexem na tabela.

### Outras melhorias
- Predefinições com o nome do console: **Baixo · Series S**, **Médio · Series X**, **Alto · Xbox Series X**.
- Texto da primeira abertura corrigido (a preparação leva alguns minutos).

## 0.6.5

Lançador 0.6.5 + motor FAVELA-25. Quem está na 0.6.4 atualiza com um clique no próprio lançador.

### Correções e melhorias
- **DualSense:** os gatilhos adaptativos (o peso no freio, a resistência da arma) e a cor da luz do jogo voltam a chegar ao controle, pelo USB e pelo Bluetooth. A vibração continua funcionando junto. Ao fechar o jogo, os gatilhos são soltos.
- **Contador de FPS:** com geração de quadros, o número grande é o FPS da tela, e os quadros reais do jogo aparecem entre parênteses, em verde.
- **Painel de desempenho:** nunca abre grande sozinho; ao iniciar aparece só o contador pequeno. O painel completo abre com **F9** durante o jogo.
- **DLAA:** o modo de imagem "Nativo" agora se chama **DLAA / Nativo**, que é o que ele é com DLSS.

### Conhecido
- No **Ultra** ainda pode aparecer um pontilhado em objetos finos (postes) em algumas luzes; o **Alto** está limpo. A correção vem na próxima versão.

## 0.6.4

Lançador 0.6.4 + motor FAVELA-24. Você precisa da sua própria cópia do jogo e da sua própria tabela BCPack; nada de nenhum jogo vem junto.

**Quem tem a 0.6.3:** baixe e rode este instalador **uma vez**. A partir da 0.6.4 o lançador procura as atualizações aqui e atualiza com um clique, sem login.

### Imagem e desempenho
- **Ray tracing nos RT Cores**: todos os programas de raio do jogo rodam nos núcleos de RT da placa.
- **Geração de quadros**: 2x a 6x (6x e 5x nas RTX 50), **Dinâmico (FAVELA)** e **Dinâmico (NVIDIA)**, com alvo de FPS. O Dinâmico (NVIDIA) é o mais leve para o processador.
- **Predefinições**: Baixo, Médio, Alto e Ultra, para Series X e Series S. O Ultra não tem mais as listras em superfícies que refletem.
- **FSR 4 / 3.1** (AMD), **Anti-Lag 2** (AMD), **Reflex** (NVIDIA) e **HDR**.
- Telinha de carregamento mais leve: o mouse não fica mais lento com ela na frente.

### Tela e controles
- **Tela cheia** por padrão, **Janela sem borda** ou **Janela**.
- **DualSense** (USB e Bluetooth): gatilhos adaptativos, luz, vibração HD e alto-falante.
- Ícones de botões que **trocam sozinhos** entre PlayStation, Xbox e teclado conforme o que você usa.
- **Teclado e mouse** como no PC.
- **Menu F10** pelo controle (△ + ↑, configurável), com **mods** do modo história (favoritos no topo) e opções.

### Jogo
- Entra direto na introdução, sem a tela "aperte X".
- Fotos do modo foto salvas e na aba **Fotos** do lançador; aba **Mods**.
- Opções do Motor FAVELA no menu do jogo (Configurações → Tela) e **Sair do jogo** com segurança (espera o save).
- Saves mais resistentes: novas tentativas quando o Windows segura o arquivo e o último save completo nunca é trocado por um pela metade.

## 0.6.3 (primeira publicação / first public release)

Lançador 0.6.3 + motor FAVELA-12. Você precisa da sua própria cópia do jogo e da sua própria tabela BCPack; nada de nenhum jogo vem junto.

### Lançador
- **Busca do jogo na primeira abertura**: procura o jogo nos lugares prováveis e depois no resto dos discos, valida o que acha (versão 1.0.2.1), lista se houver mais de um e deixa escolher a pasta à mão a qualquer hora.
- **Atualizar DLSS**: consulta só os repositórios oficiais da NVIDIA, baixa depois do seu clique, confere a assinatura de cada DLL e guarda fora do motor. O instalador público **não** leva as DLLs `nvngx_*`.
- **Aba Builds 2.0**: uma lista só com filtros, busca automática no GitHub, selo NOVA, cartões com SHA-256 e botões claros; cada build tem a sua pasta de save e, ao ativar, o lançador oferece levar o seu progresso (com backup antes).
- **Página Saves nova**: Seu jogo agora (foto, missão, %), pontos para voltar sem duplicados nem números de versão, voltar com confirmação e Desfazer, avisos (jogo aberto, pasta escondida do Windows, dois jogos no mesmo lugar, progresso que voltou). O técnico fica em Avançado.
- **Conquistas**: arquivo corrompido não trava mais, progresso parcial, aviso dentro do jogo.
- **Erros do motor em palavras** (sem DirectX 12, sem barreiras avançadas, jogo desconhecido, watchdog) e **Enviar relatório** opcional, só com o clique, mostrando tudo antes.
- Telinha de preparo com cópia própria da imagem; novo visual.

### Motor
- Motor FAVELA-12 sobre a família LARP: pontos de restauração e fotos dos saves, conquistas, menu F10, e as mudanças listadas em `motor/CHANGELOG.md`.
- O código-fonte correspondente está em `motor/`.
