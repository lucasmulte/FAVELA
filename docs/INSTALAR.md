# Guia de instalação

*[English version](INSTALL.md) · [Voltar ao início](../README.md)*

## Requisitos

| | |
|---|---|
| **Windows** | Windows 11, 64 bits |
| **Placa de vídeo** | **NVIDIA RTX recomendada** (DLSS, geração de quadros até 6x nas RTX 50, Reflex). **AMD Radeon:** incluída, mas não testada por nós (FSR 4 nas RX 9000, FSR 3.1 nas outras, Anti-Lag 2). O lançador tem uma tela de *Requisitos* que compara o seu PC |
| **Processador** | um processador recente e forte (o jogo pesa mais no processador do que na placa) |
| **Memória** | testado só com 64 GB de RAM; o mínimo ainda não foi medido |
| **Disco** | cerca de 10 GB para os dados gráficos preparados |
| **.NET** | .NET 10 Desktop Runtime (o instalador avisa e abre a página oficial da Microsoft se faltar) |
| **O jogo** | **a sua própria cópia**, obtida legalmente. O FAVELA nunca copia nem altera o jogo |
| **Tabela BCPack** | ela **não vem** no instalador: desde a 0.6.18 o lançador a baixa da página de releases do FAVELA (hoje, do anexo da v0.6.17) e só a instala se o tamanho e o SHA-256 conferirem; você também pode apontar o seu próprio arquivo. Sem ela algumas texturas do chão e dos mapas ficam pretas. Veja [Tabela BCPack](#tabela-bcpack) |
| **Controle** | DualSense (USB ou Bluetooth), controle de Xbox, ou teclado e mouse |

## Passo a passo

1. **Baixe** `FAVELA-Setup-<versão>.exe` na [página de versões](https://github.com/lucasmulte/FAVELA/releases/latest) e, se quiser, confira o SHA-256 com o `SHA256SUMS.txt` da mesma página. O Windows pode avisar porque o instalador não é assinado digitalmente: escolha *Mais informações > Executar assim mesmo*.
2. **Instale.** Não precisa de administrador.
3. **Escolha o seu jogo.** Na primeira abertura o FAVELA procura o jogo sozinho; se não achar, use **Escolher a pasta eu mesmo**.
4. **Tabela BCPack:** o lançador a baixa e confere sozinho; sem internet, use o botão **Escolher o meu arquivo BCPack…** (veja [Tabela BCPack](#tabela-bcpack)).
5. **DLSS / FSR:** o **FSR** da AMD já vem no instalador (desde a 0.6.12). Para o **DLSS**, baixe na aba **DLSS** as bibliotecas oficiais da NVIDIA; elas vêm do repositório oficial, depois do seu clique, com a assinatura conferida. A mesma aba atualiza o FSR.
6. Escolha a **pré-definição** de gráficos (Low, Médio, High, Ultra ou Máximo) ou o **perfil de console** (Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox Series X Alto, PS5 Pro ou PC), ou deixe o botão **Configurar para o meu PC** escolher, e clique em **JOGAR**.

**Atualizações:** quando sai uma versão nova, o lançador avisa e atualiza com **um clique**.

Baixe e abra o instalador com o lançador fechado. Ele **não traz arquivo do jogo, tabela BCPack nem as DLLs do DLSS e do XeSS**: o lançador baixa essas DLLs das fontes oficiais.

## Tabela BCPack

A tabela BCPack **não vem** no instalador. Desde a 0.6.18, quando ela falta, o lançador baixa o arquivo `bcpack-tables.bin` da página de releases do FAVELA no GitHub (hoje, do anexo da v0.6.17) e só o instala se tiver exatamente 77.982 bytes e o SHA-256 conhecido; um arquivo diferente é recusado. Sem internet, ou se preferir, use o **seu próprio** arquivo:

1. Quando falta a tabela, o lançador mostra, acima do botão **JOGAR**, o aviso *Falta a sua tabela BCPack* (na primeira vez que ele acha o jogo, também pergunta).
2. Clique em **Escolher o meu arquivo BCPack…** e escolha o seu arquivo, ou **arraste o arquivo** para cima do aviso.
3. O lançador confere o arquivo (o tamanho e o formato que o motor lê) e **copia o SEU arquivo** para `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin`, criando a pasta. O seu arquivo original fica onde estava.
4. Aparece **Tabela BCPack instalada.** e o aviso some. Se o arquivo não servir (vazio, tamanho errado ou conteúdo errado), o lançador diz o motivo e não copia nada. Se já houver outra tabela válida instalada, ele pergunta antes de substituir.

Se preferir fazer à mão: crie a pasta `%LOCALAPPDATA%\FAVELA\bcpack\` e copie o seu arquivo para ela com o nome `bcpack-tables.bin`.

## Primeira abertura

Na primeira vez, uma telinha **prepara os shaders** (os programas gráficos do jogo). Isso leva **alguns minutos** (no PC de referência, cerca de 10 na primeira vez, nas duas levas de shaders do jogo, tudo na telinha); das outras vezes o jogo abre bem mais rápido. Se você trocar de placa ou de driver, uma parte pode ser refeita. **Quem atualiza da 0.6.21 ou de antes passa por parte dessa preparação mais uma vez.**

Para não esperar na telinha, use **Preparar o jogo agora** na aba Jogar: o lançador prepara os shaders antes, sem abrir o jogo, e você entra pronto. Na telinha, o botão **Uso da CPU** (50% a 100%) deixa o PC mais leve enquanto ela trabalha.

## Problemas comuns

- **Algumas texturas ficam pretas.** Falta a sua tabela BCPack. Veja [Tabela BCPack](#tabela-bcpack).
- **O JOGAR recusa ou o motor fecha logo ao abrir.** O lançador faz uma checagem antes e explica; confira se o Visual C++ 2015-2022 x64 está atualizado e se o driver da placa é recente.
- **"Sem DirectX 12".** A placa ou o driver não oferece o que o motor exige: atualize o driver.
- **"O motor não reconhece este jogo".** O executável não é a versão 1.0.2.1 do jogo: escolha a pasta certa.
- **Os saves "sumiram".** Abra a aba **Saves** e abra sempre o FAVELA pelo atalho FAVELA.
- **O jogo caiu com "placa removida" (0x887A0005).** Use **Configurações → Preparar o PC** no lançador (memória de shaders da NVIDIA em 2 GB) e feche programas de sobreposição. Detalhes nas [Perguntas comuns](PERGUNTAS-COMUNS.md).
- **Outra coisa?** Veja as [Perguntas comuns](PERGUNTAS-COMUNS.md) e [Como reportar um problema](PERGUNTAS-COMUNS.md#como-reportar-um-problema).
