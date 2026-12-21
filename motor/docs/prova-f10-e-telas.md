# Roteiro da prova com o jogo aberto: F10, marca no log e tela de carregamento (20/12/2026)

Quem roda: o orquestrador, com a placa livre e o dono avisado. Use uma cópia dos saves e o lançador com `--local-root` numa pasta temporária. Cada passo diz o que olhar e a linha do log que confirma. Sem a linha, o passo não passou.

Antes: monte a `menu-arte` da build com `menu-arte-do-kit.ps1` e copie também `teclado\{acentos,apagar,espaco,pronto}-{32,64}.png` para `menu-arte\teclado\` (o roteiro do kit ainda não copia essa pasta; sem ela, as teclas saem só com o nome).

## 1. Tela de carregamento

O progresso aparece dentro da tela de carga do próprio jogo (`LARP_SPLASH_STYLE=jogo`, o padrão). Plano pronto: `carga-1.json`, com uma abertura fria (numa cópia) e três quentes. Use foto da janela: a captura interna sai antes do nosso desenho.

1. **Nada do FAVELA** em foto nenhuma: nem ilustração, nem marca, nem contagem, nem tecla escrita o tempo todo. Antes do segundo quadro do jogo, só preto com o bloco no canto inferior esquerdo.
   - Log: `splash: the preparation's style estilo=Jogo`.
2. **Abertura fria**, a que decide:
   - `pipelines: the title has its input before its pipelines are made`, com fila;
   - `prep: phases begin part=2 of=2 screen=joined`: o jogo chegou à carga com a primeira parte ainda na fila. Se vier `counting`, a primeira parte acabou antes;
   - `splash: a loading picture the game drew is held`, uma ou duas vezes, e depois `its own pictures are over it shown=true`. Dali até soltar, nenhuma foto preta;
   - `prep: part 2 released`, e só então o mundo. Nenhuma queda e nenhum aviso do vigia do jogo;
   - a porcentagem só sobe, de uma foto para a outra; no fim, "Pronto" por um instante e o bloco some;
   - a dica desce no alto, some sozinha e não passa de três: `splash: a tip comes down and goes`.
   - Olhar ao vivo: a animação de abertura com a fila cheia. Se engasgar ou travar, repetir com `LARP_SPLASH_EARLY_INPUT=0`.
3. **Abertura quente**: a linha aparece no começo e some antes da arte. O tempo até o mundo não pode ser maior que o de antes, na mesma sessão.
4. **Sem início automático** (braço ESPERA): o jogo espera o botão na tela dele, e o bloco some quando a fila acaba, sem dizer "Pronto" se ainda falta a segunda parte.
5. **Teclas**, à mão: F10 abre por cima do bloco. Esc segurado por 2 s tira o bloco e os quadros guardados, sem nada no lugar. Esc curto minimiza só enquanto o jogo espera a fila.
6. **Geração de quadros e HDR**: olhar a troca entre o preto do jogo e o quadro guardado. Se borrar, `LARP_SPLASH_HELD=0`.
7. **Movimento reduzido** (F10 > Controle > Interface), na abertura seguinte: nada desliza, e o quadro guardado fica parado.

## 2. F10

1. Abrir com F10 e com o atalho do controle. A barra de cima tem Início, Jogo, Controles, Imagem e Desempenho (e Online, numa sessão). LT e RT, ou 1 a 6, trocam de grupo; LB e RB, ou PgUp e PgDn, passam pelas abas.
2. **Início**: mude três opções em abas diferentes e volte. Elas estão em "Mudado por você", com a aba ao lado do nome. ← → muda ali mesmo; A ou Enter abre a aba, na linha certa; X ou Del volta ao padrão.
3. **Buscar no teclado**: Ctrl+F de qualquer aba e escrever "sombra". As letras não movem o personagem. Esc volta ao campo, depois limpa, depois fecha.
4. **Buscar no controle**: clique no analógico esquerdo. O teclado aparece; escreva "fps", aceite com Pronto, mude a opção achada. X apaga, Y dá espaço, B fecha só o teclado.
5. **Mouse**: clicar num grupo, numa aba, numa tecla do teclado e no meio da barra de rolagem.
6. **Estado guardado**: feche o F10 na aba Texturas com um grupo de mods aberto, reinicie o jogo e abra o F10. Ele volta na mesma aba, e o grupo continua aberto.
7. **FPS no cabeçalho**: igual ao F9 (com FG: o da tela e, entre parênteses, o do jogo).
8. **720p, 1080p e 4K**, HDR ligado e FG ligado: nada cortado nem ilegível. Compare com as fotos do desenho.

## 3. Marca no log (L11)

1. Com o menu fechado, F11 no meio de uma cena. Aviso embaixo: "Momento 1 marcado".
   - Log: `MARCA 1 do jogador: <data e hora>, <s> s de jogo, quadro <n>, fps ...`.
2. No controle: F10 > Início > Marcar este momento no log.
3. Troque a tecla em Controle > Interface para F3: F11 deixa de marcar na hora.
4. Confira que F12 continua só pedindo o reinício e tirando a foto da Steam.

## 4. O que já existia e nunca foi visto no jogo

1. **F9** (M06): as quatro posições, 40 % de opacidade, 150 % de tamanho e o gráfico de 12 s, com FG e HDR.
2. **Aba Rede** (O8): numa sessão online, ping, perda e o ping ao lado do contador.
3. **CAS** (M23): nitidez acima de 0, a mesma cena com `exp_sharpener_cas` desligado e ligado, uma abertura para cada.
4. **Sair do jogo na pausa** (F4): rodar a sonda do `pause_sair` (braço S1). Sem o resultado dela, não dá para escrever o item na coluna esquerda.
5. **Opções no menu do próprio jogo** (M31): `LARP_MENU_JOGO_LISTS=dlss`, depois `dlss,fg`, depois `all`. Pode fechar o jogo: save copiado.
6. **Primeira pessoa** (F6), a pé e no carro; **gerar, carro e tamanho** (F5).
7. **Aviso de bateria**: controle sem fio com 25 % ou menos. Aviso "Bateria do controle" por cima do jogo.
