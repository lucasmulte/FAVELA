# Perguntas comuns

*[English version](FAQ.md)*

Respostas curtas para o que mais aparece. Se a sua dúvida não estiver aqui, veja [Como reportar um problema](#como-reportar-um-problema).

- [Na primeira vez fica uma tela preta ou uma telinha demorando](#na-primeira-vez-fica-uma-tela-preta-ou-uma-telinha-demorando)
- [Aparece "Falta a sua tabela BCPack"](#aparece-falta-a-sua-tabela-bcpack)
- [Tenho placa AMD. Funciona?](#tenho-placa-amd-funciona)
- [Series S: por que o DLAA só vai até 1440p e o Nativo fica bloqueado?](#series-s-por-que-o-dlaa-só-vai-até-1440p-e-o-nativo-fica-bloqueado)
- [DualSense](#dualsense)
- [Geração de quadros: vejo um contorno em volta do personagem](#geração-de-quadros-vejo-um-contorno-em-volta-do-personagem)
- [O jogo caiu com "placa removida" (0x887A0005)](#o-jogo-caiu-com-placa-removida-0x887a0005)
- [Programas de sobreposição (RTSS, Afterburner)](#programas-de-sobreposição-rtss-afterburner)
- [O jogo não fecha ou travou](#o-jogo-não-fecha-ou-travou)
- [O FAVELA envia o registro das partidas?](#o-favela-envia-o-registro-das-partidas)
- [Como reportar um problema](#como-reportar-um-problema)

---

## Na primeira vez fica uma tela preta ou uma telinha demorando

**É normal.** Na primeira vez, o FAVELA prepara os *shaders*: os programas que a placa de vídeo usa para desenhar o jogo. Uma telinha mostra esse preparo.

- No PC de referência leva **cerca de 10 minutos**. Em processadores mais fracos pode levar mais.
- Isso acontece **uma vez só**. Da segunda vez em diante, o jogo abre em **segundos**.
- Se você trocar de placa de vídeo ou atualizar o driver, uma parte do preparo pode ser feita de novo.
- **Não feche** o jogo nesse meio tempo, mesmo se a tela ficar preta por alguns instantes. Se passar de uma hora sem mudar nada, veja [Como reportar um problema](#como-reportar-um-problema).

## Aparece "Falta a sua tabela BCPack"

**O que é:** o jogo guarda parte das texturas num formato comprimido chamado *BCPack*. Para abrir essas texturas é preciso um arquivo de tabela (`bcpack-tables.bin`). Sem ele, **algumas texturas do chão e dos mapas ficam pretas**. O resto do jogo funciona.

**O instalador não traz essa tabela.** Desde a 0.6.18 o lançador a baixa da página de releases do FAVELA no GitHub (hoje, do anexo da v0.6.17) e só a instala se tiver exatamente 77.982 bytes e o SHA-256 conhecido; um arquivo diferente é recusado. Se o download falhar (por exemplo, sem internet), você pode apontar o seu próprio arquivo:

**Como apontar a sua tabela no lançador:**

1. Na tela inicial, acima do botão **JOGAR**, aparece o aviso *Falta a sua tabela BCPack*.
2. Clique em **Escolher o meu arquivo BCPack…** e escolha o seu arquivo. Ou **arraste o arquivo** para cima do aviso.
3. O lançador confere o arquivo e copia uma cópia dele para o lugar certo. O seu arquivo original fica onde estava.
4. Aparece **Tabela BCPack instalada** e o aviso some.

Se o arquivo não servir (vazio, tamanho errado ou conteúdo errado), o lançador diz o motivo e não copia nada.

## Tenho placa AMD. Funciona?

**Deve funcionar, mas não testamos.** O FAVELA inclui suporte a placas AMD Radeon com DirectX 12; o projeto só tem uma placa NVIDIA para testar.

**O que está incluído para AMD:**

- **FSR** da AMD, que já **vem no instalador** (a partir da versão 0.6.12). Não precisa baixar nada para começar. Para atualizar, use a aba **DLSS**, no cartão do FSR.
- **FSR 4** nas placas **RX 9000** e **FSR 3.1** nas outras.
- **Geração de quadros do FSR** (um quadro extra para cada quadro do jogo, o "2x").
- **Anti-Lag 2**, que diminui o atraso entre o controle e a tela.

**O que é só da NVIDIA (não aparece na AMD):**

- DLSS e DLAA.
- Geração de quadros da NVIDIA (3x a 6x e o modo *Dinâmico (NVIDIA)*).
- Reflex.

**Ray tracing na AMD:** depende da placa e do driver. O projeto foi testado numa placa NVIDIA; na AMD o desempenho e a imagem podem variar. Se algo der errado, [reporte](#como-reportar-um-problema): isso ajuda muito.

## Series S: por que o DLAA só vai até 1440p e o Nativo fica bloqueado?

No lançador você escolhe se o jogo roda como **Series X** ou como **Series S**. O modo Series S é mais leve, bom para PCs mais fracos.

- **Nativo bloqueado:** a versão Series S do jogo foi feita para desenhar a imagem menor e depois aumentar. Quando se pede para ela desenhar no tamanho cheio da tela, **o próprio jogo não aceita**. Por isso o lançador não deixa escolher o **Nativo** (nem o FSR Native AA) no Series S: a imagem sairia errada.
- **DLAA até 1440p:** no Series S, o único modo que desenha no tamanho da tela é o **DLAA** (placas NVIDIA). Ele funciona com saída de **até 1440p**: escolha **720p, 936p, 1080p ou 1440p** em *Resolução*.
- Quer o tamanho cheio em 4K? Use o modo **Series X**.

## DualSense

O controle do PS5 funciona **pelo cabo USB e pelo Bluetooth**, com:

- **Gatilhos adaptativos** (o peso no freio, a resistência da arma);
- **Luz** do controle com as cores do jogo;
- **Vibração HD**;
- **Alto-falante** do controle (o rádio da polícia e as ligações do celular do jogo);
- Ícones dos botões do PlayStation nas dicas do jogo. Eles trocam sozinhos se você pegar um controle de Xbox ou o teclado.

Se o controle não responder: feche o jogo, conecte o controle de novo e abra o jogo outra vez. Se continuar, [reporte](#como-reportar-um-problema).

## Geração de quadros: vejo um contorno em volta do personagem

A geração de quadros cria quadros extras entre os quadros do jogo, para a imagem ficar mais fluida.

- **Problema conhecido:** com a geração de quadros da NVIDIA, às vezes aparece um **contorno fino ou um rastro em volta do personagem** (o "halo"). Estamos trabalhando nisso.
- **Recomendação:** use **2x fixo**. É o modo com menos defeitos. Se o contorno incomodar, desligue a geração de quadros.
- A geração de quadros aumenta um pouco o atraso do controle. O **Reflex** (NVIDIA) ou o **Anti-Lag 2** (AMD) ajudam a diminuir.

## O jogo caiu com "placa removida" (0x887A0005)

Esse código quer dizer que o **driver de vídeo tirou a placa do jogo**. Na maioria das vezes, a causa é uma destas, nesta ordem:

1. **A memória de shaders da NVIDIA está no padrão de 512 MB.** O FAVELA precisa de mais. No lançador, abra **Configurações → Preparar o PC**, deixe marcado **Memória de shaders da NVIDIA em 2 GB** e clique em **Aplicar**. O Windows pede permissão de administrador uma vez. Isso vale **só para o FAVELA**.
2. **Programas de sobreposição** (RTSS, MSI Afterburner): veja a pergunta abaixo.
3. **Placa com overclock ou undervolt:** volte aos clocks de fábrica.
4. **Driver antigo:** atualize o driver da placa.

A tela **Preparar o PC** também oferece o **modo de desenvolvedor** do Windows, o **arquivo de paginação** gerenciado pelo Windows (quando falta memória para o jogo) e o **agendamento de GPU acelerado por hardware**. Ela mostra cada ajuste com uma caixa marcada, diz o que ele faz e se mexe só no FAVELA ou no Windows. Nada muda sem você clicar em **Aplicar**, e o botão **Desfazer** volta tudo ao que era.

Se cair de novo, mande o relato: na partida seguinte, o FAVELA guarda um rastro da queda que ajuda a achar a causa.

## Programas de sobreposição (RTSS, Afterburner)

O **RivaTuner Statistics Server (RTSS)**, o **MSI Afterburner** e programas parecidos se penduram no jogo para desenhar números na tela, ou mexem nos clocks da placa. Com o FAVELA, eles são uma causa comum de **o jogo cair**.

- Antes de jogar, se algum estiver aberto, o lançador mostra um aviso com **Fechar e jogar**. O lançador só fecha esses programas quando você clica.
- **No MSI Afterburner**, antes de fechar: clique em **Reset** e desligue **aplicar overclock na inicialização**. Fechar o programa não volta os clocks se o perfil foi aplicado quando o Windows abriu.
- Se o lançador não conseguir fechar um deles, feche pelo ícone perto do relógio.

## O jogo não fecha ou travou

- Para fechar o jogo a qualquer hora, aperte **Alt+F4**.
- Se o jogo não responder ao Alt+F4: aperte **Ctrl+Shift+Esc** para abrir o Gerenciador de Tarefas, procure **favela-motor** e clique em **Finalizar tarefa**.
- O que o jogo já tinha salvo continua guardado. O lançador também faz um backup dos saves quando o jogo fecha (aba **Saves**).
- O jogo deixa um **registro** (um arquivo de texto com o que aconteceu). Depois de um travamento, use **Reportar problema** no lançador: ele junta esse registro para você. Veja abaixo.

## O FAVELA envia o registro das partidas?

**Só se você deixar.** O instalador pergunta, com duas escolhas e nenhuma marcada. Ao fim de cada partida, o lançador manda o **registro** (um arquivo de texto com o que o jogo fez), **já limpo e anônimo**, para o projeto. Isso ajuda a achar e corrigir problemas sem você precisar fazer nada.

- **Vai:** placa de vídeo, driver, Windows, versão do FAVELA e do motor, as opções de imagem e o registro técnico da partida.
- **Não vai:** o seu nome, o nome do PC, as suas pastas, IP, e-mail, saves, arquivos do jogo nem a tabela BCPack. Isso é tirado ou trocado antes de sair do seu PC.
- Partidas **com problema** (o jogo caiu ou deu erro) viram um relato no GitHub do projeto, sem nada pessoal. As outras entram só numa contagem por dia.
- Os registros são apagados depois de 30 a 60 dias. Sem internet, ficam guardados no seu PC e vão depois.
- **Para desligar:** no lançador, **Configurações → Lançador**, desmarque **Enviar registros**. A escolha também aparece na instalação.

## Como reportar um problema

Se o jogo caiu, o registro da partida **já foi** para o projeto (veja a pergunta acima). Para contar o que aconteceu, ou para um problema que não derruba o jogo:

1. No lançador, clique em **Reportar problema** (no alto da janela).
2. A janela mostra **tudo** o que vai no relato. Escreva em *O que aconteceu?* o que você fez e o que viu.
3. Clique em **Enviar o relato**. Pronto: o relato chega direto ao projeto, **sem precisar de conta no GitHub**. Se o jogo tinha um problema, aparece o número do relato no GitHub (por exemplo, "issue nº 123").
   - Sem internet, o relato fica guardado e vai sozinho depois.
   - O lançador também salva uma cópia, **FAVELA-relato-AAAAMMDD-HHMM.zip**, na sua **Área de Trabalho**.

**O que vai:** o texto que você escreveu, o registro da última partida, o código com que o jogo fechou, os dados do PC (placa, driver, memória, Windows) e as opções de imagem.

**O que NÃO vai:** o seu nome de usuário, o nome do PC, as suas pastas, endereços de internet e e-mails são trocados por marcas como `<USER>` e `<PATH>`. Nunca vão saves, arquivos do jogo, chaves nem a tabela BCPack.

Outros botões da janela:

- **Abrir no GitHub:** abre uma issue pública com a sua conta do GitHub, com o texto preenchido, para você arrastar o arquivo .zip. Depois de enviar, mostra o relato que foi criado.
- **Copiar texto do relato:** copia o texto para você colar onde quiser (Ctrl+V).
- **Abrir a pasta do relato:** mostra o arquivo .zip na Área de Trabalho.

> **Não publique** arquivos do jogo, saves, chaves ou a sua tabela BCPack no GitHub.
