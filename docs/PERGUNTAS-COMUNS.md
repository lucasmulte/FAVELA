# Perguntas comuns

*[English version](FAQ.md)*

Respostas curtas para o que mais aparece, conferidas para a versão 0.7.0 (a 0.7.1 e a 0.7.2 mudaram só o motor nativo). Se a sua dúvida não estiver aqui, veja [Como reportar um problema](#como-reportar-um-problema).

- [O meu PC roda?](#o-meu-pc-roda)
- [O jogo não abre](#o-jogo-não-abre)
- [Na primeira vez fica uma tela preta ou uma telinha demorando](#na-primeira-vez-fica-uma-tela-preta-ou-uma-telinha-demorando)
- [Aparece "Falta a sua tabela BCPack"](#aparece-falta-a-sua-tabela-bcpack)
- [O jogo está lento. O que eu mudo?](#o-jogo-está-lento-o-que-eu-mudo)
- [Tenho placa AMD. Funciona?](#tenho-placa-amd-funciona)
- [Tenho placa Intel (Arc). Funciona?](#tenho-placa-intel-arc-funciona)
- [Series S: por que o DLAA só vai até 1440p e o Nativo fica bloqueado?](#series-s-por-que-o-dlaa-só-vai-até-1440p-e-o-nativo-fica-bloqueado)
- [Sem ray tracing a imagem fica amarelada](#sem-ray-tracing-a-imagem-fica-amarelada)
- [Geração de quadros: vejo um contorno em volta do personagem](#geração-de-quadros-vejo-um-contorno-em-volta-do-personagem)
- [DualSense](#dualsense)
- [O jogo caiu com "placa removida" (0x887A0005)](#o-jogo-caiu-com-placa-removida-0x887a0005)
- [O jogo fechou por falta de memória](#o-jogo-fechou-por-falta-de-memória)
- [Programas de sobreposição (RTSS, Afterburner)](#programas-de-sobreposição-rtss-afterburner)
- [O jogo não fecha ou travou](#o-jogo-não-fecha-ou-travou)
- [Onde ficam os meus saves? Posso perder?](#onde-ficam-os-meus-saves-posso-perder)
- [Como atualizo? E se a versão nova piorar?](#como-atualizo-e-se-a-versão-nova-piorar)
- [Tem voz em português?](#tem-voz-em-português)
- [O FAVELA envia o registro das partidas?](#o-favela-envia-o-registro-das-partidas)
- [Como reportar um problema](#como-reportar-um-problema)

---

## O meu PC roda?

<!-- id: meu-pc | busca: requisitos minimo fps quadros desempenho notebook ram pc fraco -->

Só medimos **um PC**, então não dá para prometer nada para os outros.

- **O que medimos:** <!--fps-curta-->Cerca de 35 fps do jogo em 4K com ray tracing, DLSS Equilibrado, numa cena pesada, sem geração de quadros. Medido em 30/12/2026 num notebook com RTX 5090, com uma montagem do motor nativo da 0.7.0. A 0.7.1 e a 0.7.2 ainda não foram medidas.<!--/fps-curta--> Esse notebook tem a RTX 5090 Laptop de 24 GB, o Core Ultra 9 290HX Plus e 64 GB de RAM. Outros PCs não foram medidos.
- **O que é obrigatório:** Windows 11 de 64 bits e uma placa de vídeo com DirectX 12 e "barreiras avançadas" (um recurso do driver). Sem isso, o jogo não abre.
- **O que o motor nativo também usa:** Resizable BAR ligado na BIOS, mesh shaders, Windows 11 24H2 e processador com AVX2. Se faltar algo, o lançador diz o motivo e o jogo abre com o motor anterior, que vai junto como reserva.
- **PCs mais fracos, placas AMD e Intel:** não testamos. O jogo pesa muito no processador.

O botão **Requisitos** do lançador compara o seu PC com o nosso e com um mínimo que nós estimamos, ainda não medido. Para medir de verdade, use o **Benchmark**: ele roda no seu PC, com os seus ajustes.

## O jogo não abre

<!-- id: nao-abre | busca: nao inicia fecha sozinho dll visual c++ versao 1.0.2.1 directx antivirus net -->

O lançador diz o motivo quando sabe. Os mais comuns:

- **"O motor não reconhece este jogo":** a sua cópia não é a versão **1.0.2.1**, ou a pasta escolhida é outra. Confira na aba **Jogar**.
- **"Falta uma DLL":** instale o **Visual C++ 2015-2022 x64**, da página oficial da Microsoft.
- **"A placa não oferece DirectX 12" ou "barreiras avançadas":** atualize o driver da placa de vídeo. Placas muito antigas não têm esse recurso.
- **O jogo abriu com o motor de reserva:** o lançador mostra o motivo. O mais comum é o Resizable BAR desligado na BIOS ou o driver antigo. Depois de arrumar, clique em **Verificar de novo**.
- **O lançador não abre:** ele precisa do **.NET 10 Desktop Runtime**; o instalador avisa quando falta.
- **O Windows avisa que não conhece o programa:** o instalador não é assinado. Baixe só da [página de versões](https://github.com/lucasmulte/FAVELA/releases/latest), confira o SHA-256 e escolha *Mais informações → Executar assim mesmo*.

Se nada disso ajudar, use [Reportar problema](#como-reportar-um-problema).

## Na primeira vez fica uma tela preta ou uma telinha demorando

<!-- id: primeira-vez | busca: shader preparo demora carregando tela preta -->

**É normal.** Na primeira vez, o FAVELA prepara os *shaders*: os programas que a placa de vídeo usa para desenhar o jogo. A tela de preparo do lançador mostra em que ponto está.

- Leva **de meia hora a algumas horas**, conforme o seu PC, e pede uns **11 GB** livres. Processadores mais fracos levam mais. No nosso PC levou cerca de 29 minutos.
- Isso acontece **uma vez só**. Da segunda vez em diante, o jogo abre em **segundos**.
- Se você trocar de placa de vídeo ou atualizar o driver, o preparo pode ser feito de novo.
- Você pode **pausar** e **continuar** quando quiser, até em outro dia: o que ficou pronto não se perde. O preparo começa pelo botão **Preparar**, na aba **Jogar**.
- Se a contagem ficar parada por mais de uma hora, veja [Como reportar um problema](#como-reportar-um-problema).

## Aparece "Falta a sua tabela BCPack"

<!-- id: bcpack | busca: chao preto mapa preto textura -->

**O que é:** o jogo guarda parte das texturas num formato comprimido chamado *BCPack*. Para abrir essas texturas é preciso um arquivo de tabela (`bcpack-tables.bin`). Sem ele, **algumas texturas do chão e dos mapas ficam pretas**. O resto do jogo funciona.

**O instalador não traz essa tabela.** Desde a 0.6.18 o lançador a baixa da página de releases do FAVELA no GitHub (hoje, do anexo da v0.6.17) e só a instala se tiver exatamente 77.982 bytes e o SHA-256 conhecido; um arquivo diferente é recusado. Se o download falhar (por exemplo, sem internet), você pode apontar o seu próprio arquivo:

**Como apontar a sua tabela no lançador:**

1. Na tela inicial, acima do botão **JOGAR**, aparece o aviso *Falta a sua tabela BCPack*.
2. Clique em **Escolher o meu arquivo BCPack…** e escolha o seu arquivo. Ou **arraste o arquivo** para cima do aviso.
3. O lançador confere o arquivo e copia uma cópia dele para o lugar certo. O seu arquivo original fica onde estava.
4. Aparece **Tabela BCPack instalada** e o aviso some.

Se o arquivo não servir (vazio, tamanho errado ou conteúdo errado), o lançador diz o motivo e não copia nada.

## O jogo está lento. O que eu mudo?

<!-- id: lento | busca: fps baixo travando engasgo desempenho quadros -->

1. Na aba **Jogar**, escolha uma **predefinição** mais leve, ou use **Configurar para o meu PC**.
2. Ligue o **DLSS** (NVIDIA), o **FSR** (AMD) ou o **XeSS** (Intel) num modo como *Equilibrado* ou *Desempenho*.
3. Veja no lançador se o jogo abriu com o **motor de reserva**. Se abriu, ele diz o que falta no seu PC para usar o nativo.
4. Feche outros programas pesados. No notebook, jogue **na tomada**.
5. A **geração de quadros** deixa a imagem mais fluida, mas não faz o jogo responder mais rápido.

O jogo pede muito do processador e da placa: mude uma coisa de cada vez e compare. Desligar o ray tracing também pode não dar mais quadros nos perfis Series S e Xbox 360.

Aperte **F9** no jogo para ver os quadros por segundo, ou rode o **Benchmark** antes e depois de mudar algo.

## Tenho placa AMD. Funciona?

<!-- id: amd | busca: radeon fsr anti-lag rx -->

**Não sabemos ainda: não testamos.** O FAVELA inclui suporte a placas AMD Radeon com DirectX 12, mas o projeto só tem uma placa NVIDIA para testar. Se você tentar, [conte como foi](#como-reportar-um-problema).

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

## Tenho placa Intel (Arc). Funciona?

<!-- id: intel | busca: arc xess intel -->

**Não sabemos ainda: não testamos.** O **XeSS** da Intel está incluído (você instala na aba **DLSS**, em *Componentes do motor*), mas nenhuma parte do FAVELA foi testada numa placa Intel. A placa precisa ter DirectX 12 com "barreiras avançadas"; se não tiver, o jogo avisa e não abre.

Se você tentar, [conte como foi](#como-reportar-um-problema). Isso vale também para placa integrada ao processador, que costuma ser fraca para este jogo.

## Series S: por que o DLAA só vai até 1440p e o Nativo fica bloqueado?

<!-- id: series-s | busca: resolucao dlaa nativo -->

No lançador você escolhe se o jogo roda como **Series X** ou como **Series S**. O modo Series S é mais leve, bom para PCs mais fracos.

- **Nativo bloqueado:** a versão Series S do jogo foi feita para desenhar a imagem menor e depois aumentar. Quando se pede para ela desenhar no tamanho cheio da tela, **o próprio jogo não aceita**. Por isso o lançador não deixa escolher o **Nativo** (nem o FSR Native AA) no Series S: a imagem sairia errada.
- **DLAA até 1440p:** no Series S, o único modo que desenha no tamanho da tela é o **DLAA** (placas NVIDIA). Ele funciona com saída de **até 1440p**: escolha **720p, 936p, 1080p ou 1440p** em *Resolução*.
- Quer o tamanho cheio em 4K? Use o modo **Series X**.

## Sem ray tracing a imagem fica amarelada

<!-- id: sem-rt | busca: rt desligado amarelo claro telhado poca luz -->

É um **problema conhecido**: sem ray tracing, ao ar livre, a imagem pode ficar amarelada e clara demais debaixo de telhados, e as poças refletem pouco o céu. Ainda não foi corrigido.

O que fazer: jogue **com ray tracing**, se a sua placa aguentar. Nos perfis Series S e Xbox 360, desligar o ray tracing pode nem dar mais quadros.

## Geração de quadros: vejo um contorno em volta do personagem

<!-- id: contorno | busca: halo fantasma rastro fg frame generation -->

A geração de quadros cria quadros extras entre os quadros do jogo, para a imagem ficar mais fluida.

- **Problema conhecido:** com a geração de quadros da NVIDIA, às vezes aparece um **contorno fino ou um rastro em volta do personagem** (o "halo"). Estamos trabalhando nisso.
- **Se o contorno incomodar:** use **2x fixo**, o modo em que vimos menos defeitos, ou desligue a geração de quadros.
- **Se não incomodar:** o **Dinâmico (NVIDIA)** é o modo mais leve para o processador.
- A geração de quadros aumenta um pouco o atraso do controle. O **Reflex** (NVIDIA) ou o **Anti-Lag 2** (AMD) ajudam a diminuir.

## DualSense

<!-- id: dualsense | busca: ps5 controle gatilho vibracao alto-falante bluetooth -->

O controle do PS5 funciona **pelo cabo USB e pelo Bluetooth**, com:

- **Gatilhos adaptativos** (o peso no freio, a resistência da arma);
- **Luz** do controle com as cores do jogo;
- **Vibração HD**;
- **Alto-falante** do controle (o rádio da polícia e as ligações do celular do jogo);
- Ícones dos botões do PlayStation nas dicas do jogo. Eles trocam sozinhos se você pegar um controle de Xbox ou o teclado.

**O som do jogo sumiu ao ligar o cabo?** Pelo cabo, o controle vira uma saída de som do Windows. Em **Configurações do Windows → Sistema → Som**, não deixe o DualSense como saída padrão.

Botões, som, luz, gatilhos e vibração são ajustados na aba **Controle** do lançador.

Se o controle não responder: feche o jogo, conecte o controle de novo e abra o jogo outra vez. Se continuar, [reporte](#como-reportar-um-problema).

## O jogo caiu com "placa removida" (0x887A0005)

<!-- id: placa-removida | busca: crash caiu fechou device removed hung travou driver tdr 0x887A0006 -->

Esse código quer dizer que o **driver de vídeo tirou a placa do jogo**. Experimente isto, nesta ordem:

1. **A memória de shaders da NVIDIA está no padrão de 512 MB.** O FAVELA precisa de mais e, desde a 0.6.33, aumenta sozinho, com a sua permissão no Windows. Se você recusou, abra **Configurações → Preparar o PC**, deixe marcado **Memória de shaders da NVIDIA em 2 GB** e clique em **Aplicar**. O Windows pede permissão de administrador uma vez. Isso vale **só para o FAVELA**.
2. **Programas de sobreposição** (RTSS, MSI Afterburner): veja a pergunta abaixo.
3. **Placa com overclock ou undervolt:** volte aos clocks de fábrica.
4. **Driver antigo:** atualize o driver da placa.

A tela **Preparar o PC** também oferece o **modo de desenvolvedor** do Windows, o **arquivo de paginação** gerenciado pelo Windows (quando falta memória para o jogo) e o **agendamento de GPU acelerado por hardware**. Ela mostra cada ajuste com uma caixa marcada, diz o que ele faz e se mexe só no FAVELA ou no Windows. Nada muda sem você clicar em **Aplicar**, e o botão **Desfazer** volta tudo ao que era.

O código **0x887A0006** ("a placa travou") é parecido: um trabalho da placa demorou demais e o Windows a reiniciou. Valem os mesmos passos.

Se cair de novo, [mande o relato](#como-reportar-um-problema). Ainda há quedas desse tipo que não sabemos explicar, e o relato ajuda a achar a causa.

## O jogo fechou por falta de memória

<!-- id: memoria | busca: ram paginacao commit 16 gb -->

O jogo usa a RAM e o **arquivo de paginação** do Windows (um espaço no disco que ajuda a RAM). O lançador avisa quando há menos de **20 GB** livres somando os dois.

- Feche o navegador e outros programas antes de jogar.
- Em **Configurações → Preparar o PC**, marque **Arquivo de paginação gerenciado pelo Windows** e clique em **Aplicar**.
- Deixe espaço livre no disco do Windows, para esse arquivo poder crescer.

O nosso PC de teste tem 64 GB de RAM. Não medimos quanto é o mínimo.

## Programas de sobreposição (RTSS, Afterburner)

<!-- id: sobreposicao | busca: overlay msi -->

O **RivaTuner Statistics Server (RTSS)**, o **MSI Afterburner** e programas parecidos se penduram no jogo para desenhar números na tela, ou mexem nos clocks da placa. Com o FAVELA, eles são uma causa comum de **o jogo cair**.

- Antes de jogar, se algum estiver aberto, o lançador mostra um aviso com **Fechar e jogar**. O lançador só fecha esses programas quando você clica.
- **No MSI Afterburner**, antes de fechar: clique em **Reset** e desligue **aplicar overclock na inicialização**. Fechar o programa não volta os clocks se o perfil foi aplicado quando o Windows abriu.
- Se o lançador não conseguir fechar um deles, feche pelo ícone perto do relógio.

## O jogo não fecha ou travou

<!-- id: nao-fecha | busca: travou congelou alt f4 gerenciador -->

- Para fechar o jogo a qualquer hora, aperte **Alt+F4**.
- Se o jogo não responder ao Alt+F4: aperte **Ctrl+Shift+Esc** para abrir o Gerenciador de Tarefas, procure **favela-jogo** (ou **favela-motor**, se o jogo abriu com o motor de reserva) e clique em **Finalizar tarefa**.
- O que o jogo já tinha salvo continua guardado. O lançador também faz um backup dos saves quando o jogo fecha (aba **Saves**).
- O jogo deixa um **registro** (um arquivo de texto com o que aconteceu). Depois de um travamento, use **Reportar problema** no lançador: ele junta esse registro para você. Veja [Como reportar um problema](#como-reportar-um-problema).

## Onde ficam os meus saves? Posso perder?

<!-- id: saves | busca: save progresso backup perder desfazer vodka importar -->

Os saves ficam no seu PC, na pasta de dados do FAVELA. Na aba **Saves** você vê cada um, com foto e porcentagem.

- O lançador faz uma **cópia de segurança** quando o jogo fecha e antes de atualizar.
- Dá para **voltar** a um ponto anterior e **desfazer** a volta.
- **Trazer de outro programa** copia o save de outros projetos da mesma família. O original não é mexido.
- Single, Multiplayer e Co-op têm saves separados.

Mesmo assim, guarde uma cópia do que for importante em outro lugar.

## Como atualizo? E se a versão nova piorar?

<!-- id: atualizar | busca: update versao nova voltar anterior instalador -->

Quando sai uma versão nova, o lançador avisa. Clique em **Atualizar agora**: ele faz uma cópia dos saves, baixa o instalador e confere o arquivo antes de abrir. Saves, ajustes e mods ficam como estão.

Se piorar, use **Voltar à versão anterior** no lançador e [conte o que aconteceu](#como-reportar-um-problema).

Depois de atualizar, o jogo pode precisar ser preparado de novo antes de abrir. O lançador avisa. Foi assim na 0.7.0, com o motor novo, e é assim de novo na 0.7.1 e na 0.7.2: uma vez, de meia hora a algumas horas. Voltar à versão anterior também pede outro preparo.

## Tem voz em português?

<!-- id: voz | busca: dublagem audio idioma legenda ia -->

**Não.** As vozes do jogo são só em inglês; os textos e as legendas têm outros idiomas. A **voz por IA** aparece no lançador, mas está travada: nos testes, ela ainda não funcionou nas cenas.

O que já funciona é **Ler as legendas em voz alta**, na aba **Jogar**: uma voz do seu PC lê cada legenda, e um clique baixa quatro vozes por IA local, que só falam português. Cada personagem fala sempre com a mesma. A da Lucia (Dii, da TigreGotico, CC BY-NC-ND 4.0) é só para uso pessoal, sem fins comerciais.

## O FAVELA envia o registro das partidas?

<!-- id: registros | busca: privacidade log anonimo desligar -->

**Só se você deixar.** O instalador pergunta, com duas escolhas e nenhuma marcada. Se você aceitar, ao fim de cada partida o lançador manda o **registro** (um arquivo de texto com o que o jogo fez) para o projeto, depois de passar por um filtro que tira o que identifica você.

- **Vai:** placa de vídeo, driver, processador, memória, espaço livre no disco, versão do Windows e alguns ajustes dele (modo de desenvolvedor, agendamento de GPU, memória de shaders), versões do FAVELA, do motor e das bibliotecas, programas de sobreposição abertos, as opções de imagem, a hora em que a partida começou, o código com que o jogo fechou e o registro técnico da partida. Se o jogo já caiu antes, vai também o fim da lista de quedas.
- **Não vai:** o seu nome, o nome do PC, as suas pastas, IP, e-mail, saves, arquivos do jogo nem a tabela BCPack. O filtro tira ou troca isso antes de sair do seu PC. Nenhum filtro é perfeito: se quiser certeza, deixe desligado e use **Reportar problema**, que mostra o texto antes.
- **Para onde vai:** para o serviço do projeto, na Cloudflare. Como em qualquer site, a Cloudflare vê o seu endereço de internet na hora do envio; o serviço do FAVELA não o grava. Só quem cuida do projeto lê os registros. Hoje eles não são publicados.
- **Por quanto tempo:** partidas normais, 30 dias; partidas com problema e relatos seus, 60 dias. Depois o serviço apaga. O projeto pode guardar uma cópia para estudar um defeito.
- **Sem internet:** ficam guardados no seu PC por até 14 dias e vão quando der.
- **Para desligar:** no lançador, **Configurações → Lançador**, desmarque **Enviar registros**. Os que ainda esperavam no seu PC são apagados na hora.

## Como reportar um problema

<!-- id: reportar | busca: bug erro problema relato relatorio codigo -->

Se o jogo caiu e você deixou **Enviar registros** ligado, o registro da partida já vai sozinho. Para contar o que aconteceu, ou para um problema que não derruba o jogo:

1. No lançador, clique em **Reportar problema** (no alto da janela).
2. Se for um erro que o FAVELA já conhece, a janela diz o que tentar primeiro.
3. Em *O que aconteceu?*, escolha o mais parecido (o jogo caiu, não abre, está lento…) e, se quiser, conte o que você fez e o que viu. O registro da partida **já vai junto**: abra *Ver tudo o que vai junto* para ler, mudar e apagar.
4. Clique em **Enviar o relato**. Não precisa de conta no GitHub.

**Como saber se chegou:** aparece **Chegou**, com um código (por exemplo, `K7QM-4TXD`). Guarde o código se estiver falando com alguém do projeto. Se aparecer **Ficou na fila**, não havia conexão ou o limite da hora foi atingido: o relato vai sozinho quando você abrir o lançador de novo. A janela mostra os últimos envios deste PC.

**O que NÃO vai:** o seu nome de usuário, o nome do PC, as suas pastas, endereços de internet e e-mails são trocados por marcas como `<USER>` e `<PATH>`. Nunca vão saves, arquivos do jogo, chaves nem a tabela BCPack.

Outros botões da janela:

- **Juntar imagem…:** põe uma imagem que você escolher no arquivo da Área de Trabalho. Ela **não** vai no envio direto, e o filtro não lê imagem: confira se não aparece o seu nome.
- **Abrir no GitHub:** salva um arquivo **FAVELA-relato-….zip** na Área de Trabalho e abre uma issue **pública**, com a sua conta do GitHub, para você arrastar o arquivo. O .zip leva mais que o envio direto: o registro inteiro da partida, os seus ajustes do jogo e os erros do lançador, também filtrados.
- **Copiar texto do relato:** copia o texto para você colar onde quiser (Ctrl+V).
- **Abrir a pasta do relato:** mostra o arquivo .zip na Área de Trabalho.

> **Não publique** arquivos do jogo, saves, chaves ou a sua tabela BCPack no GitHub.
