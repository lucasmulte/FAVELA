<p align="center">
  <img src="docs/img/banner.png" alt="FAVELA: emulação de Xbox Series X, focada em NVIDIA" width="100%">
</p>

<p align="center">
  <img alt="NVIDIA RTX recomendada" src="https://img.shields.io/badge/NVIDIA%20RTX-recomendada-b184f5">
  <img alt="Testado numa RTX 5090 Laptop" src="https://img.shields.io/badge/testado-RTX%205090%20Laptop-e0607e">
  <img alt="Windows 11" src="https://img.shields.io/badge/Windows-11-4fb3a9">
  <img alt="Traga o seu jogo" src="https://img.shields.io/badge/traga%20o%20seu-jogo-f0a060">
  <img alt="Licença GPL-3.0" src="https://img.shields.io/badge/licen%C3%A7a-GPL--3.0-blue">
  <img alt="Experimental" src="https://img.shields.io/badge/estado-experimental-orange">
</p>

<p align="center"><b>Português</b> · <a href="README.en.md">English</a> · <a href="#instalar">Instalar</a> · <a href="#recursos">Recursos</a> · <a href="#problemas">Problemas comuns</a> · <a href="#privacidade">Privacidade</a> · <a href="CREDITOS.md">Créditos</a></p>

<h3 align="center">O FAVELA tenta rodar a SUA cópia de um jogo de Xbox Series X num PC com Windows 11 e placa NVIDIA RTX.</h3>

<p align="center">
  <a href="https://github.com/lucasmulte/FAVELA/releases/latest"><img alt="Baixar o FAVELA" src="https://img.shields.io/badge/%E2%AC%87%20Baixar-FAVELA%20para%20Windows-107c10?style=for-the-badge"></a>
</p>

> **Não há nenhum arquivo de jogo aqui, nem no instalador.** Você precisa da **sua própria cópia**, obtida legalmente. O FAVELA não descriptografa nada, não burla proteção e **não tem vínculo** com nenhuma fabricante de console, estúdio ou publicadora.

> **Experimental.** Funciona num PC de teste, mas a velocidade depende muito da cena e da placa, e a meta de 30 quadros por segundo com ray tracing na resolução nativa **ainda não está garantida**. Os números que existem vêm de **um único PC** (RTX 5090 Laptop).

---

## O que é

O FAVELA tem duas partes:

- **O motor FAVELA** (`favela-motor.exe`): a camada de compatibilidade que traduz, enquanto o jogo roda, o que ele pede ao console para o Windows e o DirectX 12. É um fork **GPL-3.0** de projetos da comunidade ([créditos](CREDITOS.md)). O código-fonte está nesta pasta: [`motor/`](motor/).
- **O lançador** (`FAVELA.exe`): escolhe o seu jogo, confere o PC, prepara tudo, cuida dos saves, das builds e das conquistas, e abre o jogo com as opções certas.

<p align="center"><img src="docs/img/como-funciona.png" alt="Como funciona: o seu jogo, o FAVELA, a placa NVIDIA, a sua tela" width="100%"></p>

<p align="center">
  <a href="docs/img/lancador-inicio.jpg"><img src="docs/img/lancador-inicio.jpg" width="32%"></a>
  <a href="docs/img/lancador-preparo.png"><img src="docs/img/lancador-preparo.png" width="32%"></a>
  <a href="docs/img/lancador-builds.jpg"><img src="docs/img/lancador-builds.jpg" width="32%"></a>
</p>

## Requisitos

| | |
|---|---|
| **Windows** | Windows 11, 64 bits |
| **Placa de vídeo** | NVIDIA **RTX** (ray tracing e DLSS). Testado **só** numa RTX 5090 Laptop de 24 GB. O lançador tem uma tela de *Requisitos* que compara o seu PC com perfis mínimo e máximo estimados |
| **Memória** | 64 GB de RAM recomendados |
| **Disco** | cerca de 10 GB para os dados gráficos preparados |
| **.NET** | .NET 10 Desktop Runtime (o instalador avisa e abre a página oficial da Microsoft se faltar) |
| **O jogo** | **a sua própria cópia**, obtida legalmente. O FAVELA nunca copia nem altera o jogo |
| **Tabela BCPack** | cada pessoa precisa ter a sua própria tabela BCPack. Ela **não vem** com o FAVELA, e sem ela algumas texturas ficam pretas. Ponha o seu arquivo em `%LOCALAPPDATA%\FAVELA\bcpack\bcpack-tables.bin` |
| **Controle** | recomendado; teclado e mouse funcionam como opção |

## Instalar

<a id="instalar"></a>

| | | | |
|:-:|:-:|:-:|:-:|
| <img src="docs/img/passo1-baixar.png" alt="1. Baixe o instalador"> | <img src="docs/img/passo2-instalar.png" alt="2. Instale o FAVELA"> | <img src="docs/img/passo3-jogo.png" alt="3. Escolha o SEU jogo"> | <img src="docs/img/passo4-jogar.png" alt="4. Prepare uma vez e jogue"> |

1. **Baixe** `FAVELA-Setup-<versão>.exe` na [página de versões](https://github.com/lucasmulte/FAVELA/releases/latest) e confira o SHA-256 com o `SHA256SUMS.txt` da mesma página. O Windows pode avisar porque o instalador não é assinado digitalmente: escolha *Mais informações > Executar assim mesmo*.
2. **Instale.** Não precisa de administrador. Se o Windows pedir o .NET 10 Desktop Runtime, baixe-o da Microsoft.
3. **Escolha o seu jogo.** Na primeira abertura o FAVELA procura sozinho o jogo no PC (mostrando uma tela de busca); se não achar, ou se você preferir, use **Escolher a pasta eu mesmo** e aponte o jogo da **sua** cópia.
4. **Ponha a sua tabela BCPack** em `%LOCALAPPDATA%\FAVELA\bcpack\` (veja [Requisitos](#requisitos)).
5. **DLSS e geração de quadros:** na aba Jogar, use **Atualizar DLSS**. O instalador não traz as DLLs da NVIDIA; o botão consulta só os repositórios oficiais da NVIDIA no GitHub, baixa depois do seu clique e confere a assinatura de cada arquivo.
6. Clique em **JOGAR**.

### Primeira abertura

Na primeira vez, uma telinha **prepara os shaders** (os programas gráficos do jogo), e isso leva **de 25 a 30 minutos** num PC como o de teste. Deixe o PC em paz: a janela do jogo abre sozinha quando termina. Das outras vezes, o JOGAR abre direto. Se você trocar de motor, de placa ou de driver, uma parte pode ser refeita.

## Recursos

<a id="recursos"></a>

- **Motor novo (família LARP).** Traduz o jogo em tempo real para o DirectX 12 e prepara os shaders uma vez, guardando para as próximas.
- **Ray tracing nos RT Cores** da placa, ligável e desligável, com perfis **Series X** e **Series S**.
- **DLSS, DLAA, geração de quadros e Reflex** da NVIDIA, pelas bibliotecas oficiais. O botão **Atualizar DLSS** baixa direto da NVIDIA, confere a assinatura e mostra de qual repositório e versão veio. A linha "DLSS 5" só passa a dizer *disponível* quando a NVIDIA publicar algo oficial.
- **Menu do jogo (F10)** com as mesmas opções da aba Jogar, e **menu de mods**.
- **Conquistas:** aba própria, com progresso parcial e aviso dentro do jogo.
- **Saves com foto e porcentagem.** A página Saves mostra *Seu jogo agora* (missão, % concluído, quando foi salvo) e uma linha do tempo de **pontos para voltar**, sem números de versão e sem cópias repetidas. Antes de voltar a qualquer ponto o FAVELA guarda o seu jogo de agora, e dá para **Desfazer**. O que é técnico fica escondido em *Avançado*.
- **Builds:** uma lista só, com filtros (Todas, Recomendadas, Novas, Baixadas, NVIDIA, AMD), busca automática no GitHub, selo **NOVA** e botões claros (Baixar, Ativar, Voltar ao FAVELA, Remover). O SHA-256 aparece antes do primeiro uso e **nada é baixado nem roda sem o seu clique**. Cada build tem a sua própria pasta de save.

<p align="center">
  <img src="docs/img/lancador-saves.png" alt="Página Saves do lançador (dados de demonstração)" width="48%">
  <img src="docs/img/lancador-builds.png" alt="Aba Builds do lançador (dados de demonstração)" width="48%">
</p>
<p align="center"><sub>Telas do lançador com dados de demonstração.</sub></p>

## Estado

| | O quê | Notas |
|:-:|---|---|
| ✅ | Lançador, instalador, saves, builds, conquistas | Em uso no PC de teste |
| ✅ | Preparo de shaders em paralelo | 25 a 30 minutos na primeira vez |
| 🟡 | DLSS, DLAA, geração de quadros, Reflex | Integrados; qualidade de imagem em jogo nem sempre conferida |
| 🔴 | Velocidade | A meta é 30 fps com ray tracing nativo e **ainda não está garantida** |
| 🔴 | Imagem | Problemas conhecidos de imagem em algumas cenas |
| 🟡 | AMD e Intel | Sem teste. O foco é NVIDIA |

Todos os números vêm de **um** PC. O motor mostra os seus próprios avisos e o que mudou no `CHANGELOG.md`.

## Problemas comuns

<a id="problemas"></a>

- **Algumas texturas ficam pretas.** Falta a sua tabela BCPack. Veja [Requisitos](#requisitos).
- **O JOGAR recusa ou o motor fecha logo ao abrir.** O lançador faz uma checagem antes e explica; confira se o Visual C++ 2015-2022 x64 está atualizado (versão 14.40 ou mais nova) e se o driver da placa é recente.
- **"Sem DirectX 12" / "sem barreiras avançadas".** A placa ou o driver não oferece o que o motor exige: atualize o driver da NVIDIA.
- **"O motor não reconhece este jogo".** O executável não é a versão 1.0.2.1 do jogo: escolha a pasta certa.
- **Os saves "sumiram".** Abra a aba **Saves**: ela mostra o jogo de agora, os pontos para voltar e avisa quando o FAVELA foi aberto de dentro de outro programa (o Windows guarda os dados numa pasta separada nesse caso). Abra sempre pelo atalho FAVELA.
- **Quero perguntar ou relatar um erro.** Veja [Relatar um problema](#relatar).

### Relatar um problema

<a id="relatar"></a>

No lançador, o botão **Reportar problema** monta um relatório com os dados do seu PC e as linhas de aviso do registro, troca o seu nome de usuário nos caminhos por `<usuario>` e **mostra tudo antes de qualquer envio**. Você pode **Juntar relatório** (um .zip em Documentos) ou, se quiser, **Enviar relatório** (veja [Privacidade](#privacidade)). Depois, abra uma [issue](https://github.com/lucasmulte/FAVELA/issues/new/choose) e cole o texto ou o código de recibo.

## Privacidade

<a id="privacidade"></a>

- **Contador "online agora"** (opcional): o lançador pode avisar um contador público que há um lançador aberto. Só vai um identificador aleatório de cada abertura, nunca gravado no PC. Pode ser desligado em Configurações.
- **FPS da comunidade** (opcional, **desligado por padrão**): se você ligar *Compartilhar meu fps*, o lançador envia, ao fim de uma partida, só: nome da build, console (X ou S), ray tracing ligado ou não, modo de imagem, média e 1% baixo de quadros e a **família** da placa (por exemplo "RTX 50"). Nada de nome, IP, modelo exato nem dados do PC.
- **Relatório de queda** (opcional, **só com o seu clique**): depois de uma queda, **Enviar relatório** mostra **exatamente** o que iria (últimas linhas do registro do jogo, `crashes.log`, a linha de erro do motor, versões e um resumo de placa, driver, RAM e Windows), com o seu nome de usuário trocado por `<usuario>`, sem nenhum save e sem arquivo de configurações, em no máximo 512 KB. Nada é enviado sem o clique, e você recebe um **código de recibo**. O servidor não guarda o seu IP e apaga o relatório em 60 dias.
- **Buscas no GitHub** (Builds e Atualizar DLSS): só leem informações públicas; nada é baixado sem o seu clique.
- O FAVELA **nunca** envia os seus saves.

## Créditos e licenças

O motor é um fork **GPL-3.0** que vem de uma cadeia de projetos da comunidade, e o crédito de cada um está em [CREDITOS.md](CREDITOS.md): **VIctory** (Marvisak e colaboradores), **larpcity/larp**, **iceboerg00/larp-amd**, **benni2250/ReLarpory**, **tyr0nsur/Darner**, **ReTerryDavis/ReVIctory**, entre outros.

- **Motor:** GPL-3.0-or-later. O código-fonte correspondente ao binário do instalador está em [`motor/`](motor/), no commit indicado em [`motor/LEIA-ME-FAVELA.md`](motor/LEIA-ME-FAVELA.md).
- **Lançador:** distribuído em binário junto do motor; os termos estão em `licenses\` dentro da instalação.
- **NVIDIA** (Streamline, DLSS, geração de quadros, Reflex): componentes da NVIDIA, de licença própria. O instalador leva só as DLLs `sl.*` (Streamline); as `nvngx_*` são baixadas por você, da NVIDIA, no botão *Atualizar DLSS*.
- **Manrope** (fonte): SIL OFL 1.1.

## Aviso legal

O FAVELA **não contém nenhum arquivo, código, arte, tabela, chave ou captura de tela de nenhum jogo**, não faz descriptografia nem contorna proteção. Nenhuma marca ou arte oficial é usada. **Não há vínculo, apoio ou aprovação** de nenhuma fabricante de console, estúdio ou publicadora. Use apenas uma cópia que você tenha obtido legalmente. As leis variam entre países; isto não é aconselhamento jurídico.
