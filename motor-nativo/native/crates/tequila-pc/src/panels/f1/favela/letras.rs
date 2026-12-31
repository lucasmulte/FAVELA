//! The letters a pad writes the search with: a small keyboard where the tabs were, the results beside it. (Plain letters are enough in every
//! language: accents do not count, and the English names are searched too.)
use super::super::*;
use std::sync::{Mutex, PoisonError};
use tequila_input::pad;

const LETRAS: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";
const COLUNAS: usize = 6;
/// The three wide keys under the letters.
const ESPACO: usize = LETRAS.len();
const APAGA: usize = ESPACO + 1;
const RESULTADOS: usize = APAGA + 1;
pub(super) const TOTAL: usize = RESULTADOS + 1;
/// The longest search, as with a keyboard.
const MAIS: usize = 32;

/// The key the cursor is on; none while the results have the pad.
static ONDE: Mutex<Option<usize>> = Mutex::new(None);

fn onde() -> std::sync::MutexGuard<'static, Option<usize>> {
    ONDE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The letters come from the first one on, or go.
pub(super) fn mostra(sim: bool) {
    *onde() = sim.then_some(0);
}

/// The key the cursor is on, while a pad writes.
pub(super) fn escolhida(s: &State) -> Option<usize> {
    if searching(s) && s.menu.look.pad { *onde() } else { None }
}

/// A key's row, its column there and how many the row has.
pub(super) fn lugar(n: usize) -> (usize, usize, usize) {
    if n < ESPACO { (n / COLUNAS, n % COLUNAS, COLUNAS) } else { (ESPACO / COLUNAS, n - ESPACO, TOTAL - ESPACO) }
}

pub(super) fn nome(n: usize) -> String {
    match n {
        ESPACO => t("favela.key.space").to_owned(),
        APAGA => t("favela.hint.erase").to_owned(),
        RESULTADOS => t("favela.hint.results").to_owned(),
        n => char::from(LETRAS[n]).to_ascii_uppercase().to_string(),
    }
}

/// The key next to one: round in its row, and from the last row to the first.
fn vizinha(n: usize, act: u32) -> usize {
    let (fila, coluna, colunas) = lugar(n);
    let filas = ESPACO / COLUNAS + 1;
    let em = |fila: usize| {
        let (_, _, tem) = lugar((fila * COLUNAS).min(TOTAL - 1));
        // (The same place across the row, by the middle of the key.)
        (fila * COLUNAS + (2 * coluna + 1) * tem / (2 * colunas)).min(TOTAL - 1)
    };
    match () {
        () if act & LEFT != 0 => n - coluna + (coluna + colunas - 1) % colunas,
        () if act & RIGHT != 0 => n - coluna + (coluna + 1) % colunas,
        () if act & UP != 0 => em((fila + filas - 1) % filas),
        () => em((fila + 1) % filas),
    }
}

fn escreve(s: &mut State, n: usize) {
    let Some(mut palavras) = s.menu.look.search.clone() else { return };
    match n {
        RESULTADOS => return mostra(false),
        APAGA => _ = palavras.pop(),
        _ if palavras.chars().count() >= MAIS => return,
        ESPACO => palavras.push(' '),
        n => palavras.push(char::from(LETRAS[n])),
    }
    search_words(s, palavras);
}

/// A direction or a press while the letters are there. True: it was theirs.
pub(super) fn age(s: &mut State, act: u32) -> bool {
    let Some(n) = escolhida(s) else { return false };
    if act & (UP | DOWN | LEFT | RIGHT) != 0 {
        *onde() = Some(vizinha(n, act));
    } else if act & CONFIRM != 0 {
        escreve(s, n);
    } else {
        return false;
    }
    true
}

/// The buttons that go down with the search open: X erases and Y goes to the results; there the stick has the letters again.
pub(super) fn botao(s: &mut State, botoes: u32) -> bool {
    match escolhida(s) {
        Some(_) if botoes & pad::X != 0 => escreve(s, APAGA),
        Some(_) if botoes & (pad::Y | pad::LEFT_STICK) != 0 => mostra(false),
        None if botoes & pad::LEFT_STICK != 0 => mostra(true),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn every_key_is_reached_and_the_way_back_is_the_same() {
        let mut vistas = [false; TOTAL];
        let mut fila = 0;
        for f in 0..7 {
            assert_eq!(lugar(fila).0, f);
            let mut n = fila;
            loop {
                vistas[n] = true;
                assert_eq!(vizinha(vizinha(n, RIGHT), LEFT), n);
                n = vizinha(n, RIGHT);
                if n == fila {
                    break;
                }
            }
            fila = vizinha(fila, DOWN);
        }
        assert_eq!(lugar(fila).0, 0);
        assert!(vistas.iter().all(|v| *v), "{vistas:?}");
        assert_eq!([vizinha(0, UP), vizinha(35, DOWN), vizinha(ESPACO, UP), vizinha(RESULTADOS, UP)], [ESPACO, RESULTADOS, 31, 35]);
    }
}
