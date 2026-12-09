# Changelog / Histórico

Formato inspirado em [Keep a Changelog](https://keepachangelog.com/). O que mudou no **motor** em cada fase está também no `motor/CHANGELOG.md` (herdado dos projetos de origem).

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
