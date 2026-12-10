# Changelog / Histórico

Formato inspirado em [Keep a Changelog](https://keepachangelog.com/). O que mudou no **motor** em cada fase está também no `motor/CHANGELOG.md` (herdado dos projetos de origem).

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
