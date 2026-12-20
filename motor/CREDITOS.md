# Créditos de código de terceiros (GPL-3.0)

O motor FAVELA é GPL-3.0. Trechos portados de forks GPL-3.0 ficam listados aqui, com o commit de origem e a chave que os liga.

## skuza-oss/vodka (GPL-3.0), v0.7.7: preparo de CPU, porte de 17/12/2026

Copyright (C) os autores da vodka (skuzadev e colaboradores). Portado sob a GPL-3.0, adaptado ao nosso motor.

- `LARP_VODKA_STRIPES`: 4096 listras com hash para os registros de descritor, leitor que estaciona em `WaitOnAddress` e listras com hash para os locks de make-slot. Origem: 8a34cee8 ("hashed 4096 stripes") e o protocolo de `read_striped`/`wait_for_writer` da v0.7.7 (`crates/larp-gpu/src/descriptor.rs`, `renderopt.rs`).
- `LARP_VODKA_SAFECOPY`: cópia de memória do título em SSE sem estado AVX (<64 B) e AVX2 (≥64 B), com o handler cobrindo as faixas de instrução. Origem: 8a34cee8 B7 ("zero-vzeroupper safecopy") (`crates/larp-gpu/src/safecopy.rs`).
