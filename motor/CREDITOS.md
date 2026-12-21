# Créditos de código de terceiros (GPL-3.0)

O motor FAVELA é GPL-3.0. Trechos portados de forks GPL-3.0 ficam listados aqui, com o commit de origem e a chave que os liga.

## skuza-oss/vodka (GPL-3.0), v0.7.7: preparo de CPU, porte de 17/12/2026

Copyright (C) os autores da vodka (skuzadev e colaboradores). Portado sob a GPL-3.0, adaptado ao nosso motor.

- `LARP_VODKA_STRIPES`: 4096 listras com hash para os registros de descritor, leitor que estaciona em `WaitOnAddress` e listras com hash para os locks de make-slot. Origem: 8a34cee8 ("hashed 4096 stripes") e o protocolo de `read_striped`/`wait_for_writer` da v0.7.7 (`crates/larp-gpu/src/descriptor.rs`, `renderopt.rs`).
- `LARP_VODKA_SAFECOPY`: cópia de memória do título em SSE sem estado AVX (<64 B) e AVX2 (≥64 B), com o handler cobrindo as faixas de instrução. Origem: 8a34cee8 B7 ("zero-vzeroupper safecopy") (`crates/larp-gpu/src/safecopy.rs`).

## Darner (TrustNo1, GPL-3.0), como publicado na skuza-oss/vodka (GPL-3.0): efeitos de câmera, 19/12/2026

Só o conhecimento de onde os efeitos estão nos programas e no código do jogo; o código é nosso. Antes do Darner, o VIda e o VI-Patch de ZiZc3.

- `vignette`, `dark_edges`, `heat_haze`, `depth_of_field` (`LARP_VIGNETTE`, `LARP_DARK_EDGES`, `LARP_HEAT_HAZE`, `LARP_DEPTH_OF_FIELD`): `crates/larp-gpu/src/camera.rs`.
- `aim_vignette` (`LARP_AIM_VIGNETTE`): `crates/larp-hle/src/mechanics/aimvignette.rs`.

## VGLALALA, vodka-rdna e skuza-oss/vodka PR #4573 (GPL-3.0), vindo de larp-more-better v0.6.3: redução do amostrador que compara, 20/12/2026

O defeito e a ideia do conserto são deles; o código é nosso.

- `LARP_COMPARE_REDUCTION`: a comparação toma o lugar do campo de redução do `D3D12_FILTER` em vez de só somar o bit 0x80. Origem: VGLALALA/vodka-rdna `bee70e6` (`crates/larp-shader/src/emit/sampler.rs`, `by_hash.rs`).
- `LARP_ALLOC16_RACE_FIX`: a trava do próprio alocador em volta do teste de tamanho. A ideia veio da descrição do VIctory-xmem (PR #466, vMohammad24); endereços conferidos nas instruções do jogo, código nosso.
- `LARP_ALLOC16_WATCH`: a ideia de vigiar os conjuntos de registros veio de descrições de outros forks; o limite e o código são nossos, lidos nas instruções do jogo. Só avisa.

## Lugares das rotas do benchmark, 20/12/2026

Só coordenadas de lugares; as rotas (`docs/bench/favela-curta.json`, `favela-completa.json`), as câmeras e o código são nossos.

- `AvixWinner/open-all-interiors` @f7cbb49 (GPL-3.0): `loja_posto`, `parada_caminhoes`, `fazenda`.
- `kylepelham/El1xr`, `docs/trainer-script.md` (GPL-3.0): `lanchonete`, `bairro`.
- gtadb.org and contributors e Open GTA 6 Map (fbritoferreira), CC BY 4.0: `centro`, `centro_noite`, `via_expressa`, `rua_densa`, `praia`, `sobrevoo`, `pantano`.

## Iluminação global em Ultra, 20/12/2026

- Cache de reflexos do GI em Ultra (`LARP_GI_ULTRA_CACHE`): o defeito e o desenho do conserto são de zeldapkmn, larpcity/larp PR #5225, como também em skuza-oss/vodka #902 (GPL-3.0); a regra no tradutor é nossa (`crates/larp-shader/src/emit/by_hash/gi_ultra_cache.rs`).
- Valores da tabela do GI em Ultra (`LARP_GI_ULTRA_FIX`) e a água em GI Ultra (`LARP_WATER_RESOLVE`): skuza-oss/vodka PR #533 (aqu1nex), porte de Nerr/larp-nerr f73e22b (GPL-3.0-or-later) (`apps/larp/src/gi_ultra.rs`, `crates/larp-shader/src/emit/by_hash/water_resolve.rs`).

## Trava de leitura da memória, 20/12/2026

- Fechar uma trava de leitura não tira mais a de escrita aberta no mesmo endereço: o defeito foi visto em larpcity/larp #5466 (GPL-3.0-or-later) (`crates/larp-gpu/src/wcheap.rs`).

## Saves de outros motores, 20/12/2026

- Conversão segura dos saves no formato antigo (um arquivo por blob): skuza-oss/vodka (GPL-3.0-or-later), `crates/larp-hle/src/modules/xgamesave.rs` e `xgamesave/layout.rs` (`crates/larp-hle/src/modules/xgamesave.rs`).
