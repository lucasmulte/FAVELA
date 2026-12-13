# Changelog / Histórico

Formato inspirado em [Keep a Changelog](https://keepachangelog.com/). O que mudou no **motor** em cada fase está também no `motor/CHANGELOG.md` (herdado dos projetos de origem).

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
