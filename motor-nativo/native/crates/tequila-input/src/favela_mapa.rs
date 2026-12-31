//! The pad's part of `bindings.ini` as the menu changes it: read, one button or both sticks changed at a time or a ready-made map put in its place, and
//! written back. (From FAVELA's older engine, `larp-hle` `settings/menu/desenho/mapa.rs`, GPL-3.0-or-later; what the lines mean is `favela_keys`' alone.)
//!
//! The file is the player's, and the keys are in it too. So of a file only the lines of `[pad]` that say something else now are written again: every
//! other line, and one nobody understands, stays letter by letter ([`Mapa::no_texto`]). A file that cannot be read as it stands is never written
//! ([`le`]), nor one that changed since ([`grava`]).
//!
//! On foot is `[pad]`'s own; a line for one seat has the seat's name before the control's (`Car.A = RB`). What has no line in a vehicle is as on foot.
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::favela_keys::{BACK, Map, PadLine, begins_the_pads, control, native, pad_line, pad_lines, split};
use crate::mnk::{SAVE_PAUSE, configured_path, save_first, save_over};

/// The pad's own buttons, by the file's names of them, then those on its back. The first [`CONTROLES`] are the game's controls, too.
pub const BOTOES: [&str; 20] = [
    "A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS", "Menu", "View", "DpadUp", "DpadDown", "DpadLeft", "DpadRight", "LP1", "RP1", "LP2", "RP2",
];
pub const CONTROLES: usize = 16;
/// The seats: on foot, in a car, in an aircraft.
pub const LUGARES: usize = 3;
const A_PE: usize = 0;
const PREFIXO: [&str; LUGARES] = ["", "Car.", "Aircraft."];
const MENU: usize = 10;
/// What always stays on some button on foot: to confirm, to go back, to pause. In a vehicle, to pause.
const PRECISOS: [usize; 3] = [0, 1, MENU];

/// The ready-made maps, the game's own first.
pub const PRONTOS: [&str; 3] = ["padrao", "canhoto", "tiro_cima"];

/// Which buttons (a bit for each of [`BOTOES`]) press each control in a seat.
pub type Lugar = [u32; CONTROLES];

const DO_JOGO: Lugar = {
    let mut lugar = [0; CONTROLES];
    let mut n = 0;
    while n < CONTROLES {
        lugar[n] = 1 << n;
        n += 1;
    }
    lugar
};

fn bit_do_motor(n: usize) -> u32 {
    BACK.iter().find(|b| b.0 == BOTOES[n]).map(|b| b.1).or_else(|| control(BOTOES[n])).unwrap_or(0)
}

fn do_motor(bits: u32) -> u32 {
    (0..BOTOES.len()).filter(|n| bits & bit_do_motor(*n) != 0).fold(0, |all, n| all | 1 << n)
}

fn para_o_motor(botoes: u32) -> u32 {
    (0..BOTOES.len()).filter(|n| botoes & 1 << n != 0).fold(0, |all, n| all | bit_do_motor(n))
}

/// The pad's part, as it is being changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mapa {
    /// The controls with a line, in each seat.
    linhas: [[Option<u32>; CONTROLES]; LUGARES],
    /// The sticks changed over, where a seat says something else than without a line.
    analogicos: [Option<bool>; LUGARES],
}

impl Mapa {
    /// What `texto` says of the pad, as the engine reads it.
    pub fn le(texto: &str) -> Self {
        let (motor, _) = pad_lines(texto);
        let vale = [motor[0].clone(), motor[0].with(motor[1].clone()), motor[0].with(motor[2].clone())];
        let mut mapa = Self::default();
        for (lugar, vale) in vale.iter().enumerate() {
            mapa.poe(lugar, &std::array::from_fn(|c| do_motor(vale.pressed_by(bit_do_motor(c)))));
        }
        let a_pe = motor[0].swapped.unwrap_or(false);
        mapa.analogicos = std::array::from_fn(|l| motor[l].swapped.filter(|t| *t != (l != A_PE && a_pe)));
        mapa
    }

    /// The lines of a seat as the engine keeps them.
    fn motor(&self, lugar: usize) -> Map {
        let controls = (0..CONTROLES).filter_map(|c| Some((bit_do_motor(c), para_o_motor(self.linhas[lugar][c]?)))).collect();
        Map { controls, swapped: self.analogicos[lugar] }
    }

    /// What presses each control in `lugar`, as the engine works it out.
    pub fn lugar(&self, lugar: usize) -> Lugar {
        let a_pe = self.motor(A_PE);
        let vale = if lugar == A_PE { a_pe } else { a_pe.with(self.motor(lugar)) };
        std::array::from_fn(|c| do_motor(vale.pressed_by(bit_do_motor(c))))
    }

    /// The whole of a seat put in place, with the lines it takes for the engine to come to the same. The vehicles keep the lines of their own.
    pub fn poe(&mut self, lugar: usize, para: &Lugar) {
        let sem_linha = if lugar == A_PE { DO_JOGO } else { self.lugar(A_PE) };
        let mut com: [bool; CONTROLES] = std::array::from_fn(|c| para[c] != sem_linha[c]);
        // (A button on two controls, one of them as without a line: that one is said too, or the other's line would take the button from it.)
        loop {
            let tomados = (0..CONTROLES).filter(|c| com[*c]).fold(0, |all, c| all | para[c]);
            let Some(falta) = (0..CONTROLES).find(|c| !com[*c] && para[*c] & tomados != 0) else { break };
            com[falta] = true;
        }
        self.linhas[lugar] = std::array::from_fn(|c| com[c].then_some(para[c]));
        if lugar == A_PE {
            // (Lines of a vehicle that now say the same as on foot are not needed.)
            for veiculo in 1..LUGARES {
                if self.linhas[veiculo].iter().any(Option::is_some) {
                    let agora = self.lugar(veiculo);
                    self.poe(veiculo, &agora);
                }
            }
        }
    }

    pub fn trocados(&self, lugar: usize) -> bool {
        self.analogicos[lugar].or(self.analogicos[A_PE]).unwrap_or(false)
    }

    /// The two sticks change places in `lugar`, or no longer.
    pub fn troca_analogicos(&mut self, lugar: usize, sim: bool) {
        self.analogicos[lugar] = Some(sim);
        for l in 0..LUGARES {
            let sem_linha = l != A_PE && self.analogicos[A_PE].unwrap_or(false);
            if self.analogicos[l] == Some(sem_linha) {
                self.analogicos[l] = None;
            }
        }
    }

    /// The controls `botao` presses in `lugar`.
    pub fn faz(&self, lugar: usize, botao: usize) -> Vec<usize> {
        os_de(&self.lugar(lugar), botao)
    }

    /// What `botao` does before the player changes it: on foot its own; in a vehicle, what it does on foot.
    fn fazia(&self, lugar: usize, botao: usize) -> Vec<usize> {
        if lugar == A_PE { (0..CONTROLES).filter(|c| *c == botao).collect() } else { self.faz(A_PE, botao) }
    }

    pub fn mudou_o_botao(&self, lugar: usize, botao: usize) -> bool {
        self.faz(lugar, botao) != self.fazia(lugar, botao)
    }

    /// One button back, changing over with whatever has what it did.
    pub fn volta_o_botao(&mut self, lugar: usize, botao: usize) {
        let agora = self.lugar(lugar);
        let para = match self.fazia(lugar, botao).first() {
            Some(&antigo) => da(&agora, botao, antigo, botao < CONTROLES),
            None => agora.map(|botoes| botoes & !(1 << botao)),
        };
        self.poe(lugar, &para);
    }

    pub fn mudou_o_lugar(&self, lugar: usize) -> bool {
        self.analogicos[lugar].is_some() || self.linhas[lugar].iter().any(Option::is_some)
    }

    /// One seat back: on foot to the game's buttons, in a vehicle to what they are on foot.
    pub fn volta_o_lugar(&mut self, lugar: usize) {
        if lugar == A_PE {
            self.poe(A_PE, &DO_JOGO);
        } else {
            self.linhas[lugar] = Default::default();
        }
        self.analogicos[lugar] = None;
    }

    /// The ready-made map of that name, in every seat.
    pub fn pronto(nome: &str) -> Self {
        let mut mapa = Self::default();
        let trocados = |pares: &[(&str, &str)]| -> Lugar {
            let n = |nome: &str| BOTOES.iter().position(|b| *b == nome).unwrap_or(0);
            let mut lugar = DO_JOGO;
            pares.iter().for_each(|(a, b)| lugar.swap(n(a), n(b)));
            lugar
        };
        match nome {
            "canhoto" => {
                mapa.poe(A_PE, &trocados(&[("LT", "RT"), ("LB", "RB"), ("LS", "RS")]));
                mapa.troca_analogicos(A_PE, true);
            }
            "tiro_cima" => {
                mapa.poe(A_PE, &trocados(&[("LT", "LB"), ("RT", "RB")]));
                // (The throttle and the brake stay on the triggers, which know how far they are pulled.)
                (1..LUGARES).for_each(|veiculo| mapa.poe(veiculo, &DO_JOGO));
            }
            _ => {}
        }
        mapa
    }

    /// Whether both do the same in every seat, whatever lines they take for it.
    pub fn igual(&self, outro: &Self) -> bool {
        (0..LUGARES).all(|l| self.lugar(l) == outro.lugar(l) && self.trocados(l) == outro.trocados(l))
    }

    /// The ready-made map in use, by its place in [`PRONTOS`]; none: the player's own.
    pub fn qual_pronto(&self) -> Option<usize> {
        // (The menu asks this for every picture of the row.)
        static FEITOS: LazyLock<[Mapa; PRONTOS.len()]> = LazyLock::new(|| PRONTOS.map(Mapa::pronto));
        FEITOS.iter().position(|pronto| self.igual(pronto))
    }

    /// `texto` with this in its `[pad]` part. Only lines of that part that say something else now are changed, taken away or added; the rest of the file
    /// is as it was, and so is a line there that nobody understands. An error: it cannot be said without changing something else, and nothing is.
    pub fn no_texto(&self, texto: &str) -> Result<String, String> {
        if self.igual(&Self::le(texto)) {
            return Ok(texto.to_owned());
        }
        let novo = self.com_as_linhas(texto);
        let letras = |t: &str| native(t).lines().map(|l| l.trim_start_matches('\u{FEFF}').trim().to_owned()).filter(|l| !l.is_empty()).collect::<Vec<_>>();
        if !self.igual(&Self::le(&novo)) || letras(&novo) != letras(texto) {
            return Err("bindings.ini".to_owned());
        }
        Ok(novo)
    }

    fn com_as_linhas(&self, texto: &str) -> String {
        let fim = if texto.contains("\r\n") { "\r\n" } else { "\n" };
        // What each line of the file's comes to, those of one control together.
        let (antes, _) = pad_lines(texto);
        let mut dita = [[false; CONTROLES]; LUGARES];
        let mut ditos = [false; LUGARES];
        let mut saida: Vec<String> = Vec::new();
        // (Where the lines that are not there yet go: after the last of the part.)
        let mut depois = None;
        let mut aqui = false;
        for (n, linha) in texto.split_inclusive('\n').enumerate() {
            let limpa = if n == 0 { linha.trim_start_matches('\u{FEFF}') } else { linha };
            if let Some(pad) = begins_the_pads(limpa) {
                aqui = pad;
                saida.push(linha.to_owned());
                if pad {
                    depois = Some(saida.len());
                }
                continue;
            }
            let dela = if aqui { split(limpa).and_then(pad_line) } else { None };
            // (What it is to say, if not what it does.)
            let nova = match dela {
                None => None,
                Some(PadLine::Sticks(lugar, trocados)) => {
                    let quer = self.analogicos[lugar];
                    let de_novo = std::mem::replace(&mut ditos[lugar], true);
                    let fica = !de_novo && antes[lugar].swapped == Some(trocados) && (quer == Some(trocados) || quer.is_none() && lugar == A_PE && !trocados);
                    (!fica).then(|| quer.filter(|_| !de_novo).map(analogicos))
                }
                Some(PadLine::Button(lugar, para, de)) => {
                    let c = (0..CONTROLES).find(|c| bit_do_motor(*c) == para).unwrap_or(0);
                    let quer = self.linhas[lugar][c];
                    let eram = antes[lugar].controls.iter().find(|(of, _)| *of == para).map_or(de, |(_, de)| *de);
                    let de_novo = std::mem::replace(&mut dita[lugar][c], true);
                    let fica = quer.is_some_and(|q| para_o_motor(q) == eram) || quer.is_none() && lugar == A_PE && eram == para;
                    (!fica).then(|| quer.filter(|_| !de_novo).map(botoes))
                }
            };
            match nova {
                None => saida.push(linha.to_owned()),
                Some(valor) => {
                    let corpo = linha.trim_end_matches(['\r', '\n']);
                    let quebra = &linha[corpo.len()..];
                    let nota = corpo.find('#').map(|at| &corpo[at..]);
                    match (valor, nota) {
                        (Some(valor), nota) => {
                            let nome = corpo.split_once('=').map_or(corpo, |(nome, _)| nome).trim_end();
                            let nota = nota.map_or_else(String::new, |n| format!(" {n}"));
                            saida.push(format!("{nome} = {valor}{nota}{quebra}"));
                        }
                        (None, Some(nota)) => saida.push(format!("{nota}{quebra}")),
                        (None, None) => {}
                    }
                }
            }
            if aqui && !limpa.trim().is_empty() {
                depois = Some(saida.len());
            }
        }
        let mut faltam = Vec::new();
        for lugar in 0..LUGARES {
            if let Some(trocados) = self.analogicos[lugar].filter(|_| !ditos[lugar]) {
                faltam.push(format!("{}Sticks = {}{fim}", PREFIXO[lugar], analogicos(trocados)));
            }
            let linhas = (0..CONTROLES).filter(|c| !dita[lugar][*c]).filter_map(|c| Some((c, self.linhas[lugar][c]?)));
            faltam.extend(linhas.map(|(c, de)| format!("{}{} = {}{fim}", PREFIXO[lugar], BOTOES[c], botoes(de))));
        }
        if faltam.is_empty() {
            return saida.concat();
        }
        let em = depois.unwrap_or_else(|| {
            if saida.last().is_some_and(|l| !l.ends_with('\n')) {
                saida.push(fim.to_owned());
            }
            if saida.iter().any(|l| !l.trim_start_matches('\u{FEFF}').trim().is_empty()) {
                saida.push(fim.to_owned());
            }
            saida.push(format!("[pad]{fim}"));
            saida.len()
        });
        if em > 0 && !saida[em - 1].ends_with('\n') {
            saida[em - 1].push_str(fim);
        }
        saida.splice(em..em, faltam);
        saida.concat()
    }
}

fn os_de(lugar: &Lugar, botao: usize) -> Vec<usize> {
    (0..CONTROLES).filter(|c| lugar[*c] & 1 << botao != 0).collect()
}

fn analogicos(trocados: bool) -> String {
    if trocados { "swapped" } else { "normal" }.to_owned()
}

fn botoes(de: u32) -> String {
    let nomes: Vec<&str> = (0..BOTOES.len()).filter(|n| de & 1 << n != 0).map(|n| BOTOES[n]).collect();
    if nomes.is_empty() { "none".to_owned() } else { nomes.join(", ") }
}

/// `lugar` with `botao` doing `controle`. `troca`: what did it before does what the button did, so that nothing is left without a button; else both do it,
/// and what the button did stays only on the others it had.
pub fn da(lugar: &Lugar, botao: usize, controle: usize, troca: bool) -> Lugar {
    let (mut novo, bit) = (*lugar, 1 << botao);
    let antes = os_de(lugar, botao);
    if antes == [controle] {
        return novo;
    }
    let quem = lugar[controle] & !bit;
    // (A button that did nothing joins: nobody loses anything.)
    let junta = !troca || antes.is_empty();
    for c in antes.into_iter().filter(|c| *c != controle) {
        novo[c] = lugar[c] & !bit | if junta { 0 } else { quem };
    }
    novo[controle] = if junta { quem | bit } else { bit };
    novo
}

/// The first control that cannot be left without a button and is, from one map to the other: on foot to confirm, go back and pause; in a vehicle to pause.
pub fn perde(lugar: usize, antes: &Lugar, depois: &Lugar) -> Option<usize> {
    (0..CONTROLES).find(|c| antes[*c] != 0 && depois[*c] == 0 && (*c == MENU || lugar == A_PE && PRECISOS.contains(c)))
}

/// The same in every seat: which one, and the control.
pub fn perde_em_algum(antes: &Mapa, depois: &Mapa) -> Option<(usize, usize)> {
    (0..LUGARES).find_map(|l| Some((l, perde(l, &antes.lugar(l), &depois.lugar(l))?)))
}

// ---------------------------------------------------------------- the file

/// The file where there is none yet: every key as it comes. (One with the pad's part alone would leave the game without keys.)
pub const NOVO: &str = crate::mnk::DEFAULT_BINDINGS_INI;

/// The file the pad's part is read from: the launcher's, or the one the keys are in.
pub fn arquivo() -> PathBuf {
    match std::env::var_os("LARP_MNK_BINDINGS").filter(|p| !p.is_empty()) {
        Some(path) => PathBuf::from(path),
        None => configured_path().0,
    }
}

/// The whole of a file (none: there is no file). An error, also where a letter of it is no letter: written back it would be another file.
pub fn le(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Puts `texto` in the place of what [`le`] found there (`antes`), by a file beside it; the game has it at once. Nothing is written if the file changed
/// since. (No text: there was no file, and there is none again.)
pub fn grava(path: &Path, antes: Option<&str>, texto: Option<&str>) -> Result<(), String> {
    if antes == texto {
        return Ok(());
    }
    let feito = match (antes, texto) {
        (None, Some(texto)) => save_first(path, texto),
        (Some(_), Some(texto)) => save_over(path, antes, texto, || std::thread::sleep(SAVE_PAUSE)),
        (_, None) => {
            if le(path)?.as_deref() != antes {
                return Err("bindings.ini was changed by another program meanwhile".to_owned());
            }
            std::fs::remove_file(path)
        }
    };
    feito.map_err(|e| e.to_string())?;
    crate::favela_keys::wrote(path, texto.unwrap_or_default());
    Ok(())
}

/// `texto`, another file's whole text, with the pad's part that `antes` has, letter by letter.
pub(crate) fn com_a_parte_de(texto: &str, antes: &str) -> String {
    let mut aqui = false;
    let parte: String = antes
        .trim_start_matches('\u{FEFF}')
        .split_inclusive('\n')
        .filter(|linha| {
            aqui = begins_the_pads(linha).unwrap_or(aqui);
            aqui
        })
        .collect();
    if parte.is_empty() { texto.to_owned() } else { format!("{texto}\n{parte}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(nome: &str) -> usize {
        BOTOES.iter().position(|b| *b == nome).unwrap()
    }

    /// The lines of the part, without comments.
    fn linhas(texto: &str) -> Vec<&str> {
        texto.split("[pad]").nth(1).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
    }

    const DO_LANCADOR: &str = "\u{FEFF}# Teclas do FAVELA.\r\n\r\n[foot]\r\nMoveUp = W\r\nA = Space, Enter\r\nFoo = Q\r\n\r\n[pad]\r\n; do meu jeito\r\nA = B   # troquei\r\nB = A\r\nBoat.A = B\r\nX = Banana\r\n\r\n[car]\r\nA = Alt\r\n";

    #[test]
    fn a_button_given_to_every_control_in_every_seat_is_what_the_engine_reads() {
        for texto in ["", crate::mnk::DEFAULT_BINDINGS_INI, DO_LANCADOR] {
            for lugar in 0..LUGARES {
                for botao in 0..BOTOES.len() {
                    for controle in 0..CONTROLES {
                        for troca in [true, false] {
                            let mut mapa = Mapa::le(texto);
                            let para = da(&mapa.lugar(lugar), botao, controle, troca);
                            mapa.poe(lugar, &para);
                            assert_eq!(mapa.lugar(lugar), para, "{lugar} {} {} {troca}", BOTOES[botao], BOTOES[controle]);
                            let novo = mapa.no_texto(texto).unwrap();
                            assert!(Mapa::le(&novo).igual(&mapa), "{novo}");
                            if troca && texto.is_empty() {
                                assert!(!para.contains(&0), "nothing is left without a button");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn many_changes_one_after_the_other_are_read_back() {
        // (Always the same ones: a small generator of its own.)
        let mut semente = 0x2545_F491u32;
        let mut sorte = |ate: usize| {
            semente ^= semente << 13;
            semente ^= semente >> 17;
            semente ^= semente << 5;
            semente as usize % ate
        };
        for texto in [crate::mnk::DEFAULT_BINDINGS_INI, DO_LANCADOR] {
            let mut agora = texto.to_owned();
            for _ in 0..400 {
                let mut mapa = Mapa::le(&agora);
                let lugar = sorte(LUGARES);
                match sorte(8) {
                    0 => mapa.troca_analogicos(lugar, sorte(2) == 0),
                    1 => mapa.volta_o_botao(lugar, sorte(BOTOES.len())),
                    2 => mapa.volta_o_lugar(lugar),
                    _ => mapa.poe(lugar, &da(&mapa.lugar(lugar), sorte(BOTOES.len()), sorte(CONTROLES), sorte(2) == 0)),
                }
                agora = mapa.no_texto(&agora).unwrap();
                assert!(Mapa::le(&agora).igual(&mapa), "{agora}");
            }
            let volta = Mapa::default().no_texto(&agora).unwrap();
            assert!(Mapa::le(&volta).igual(&Mapa::default()));
            // Whatever was changed, the rest of the file is there, line by line.
            let mut resto = volta.lines();
            for linha in texto.lines().filter(|l| split(l).and_then(pad_line).is_none()) {
                assert!(resto.any(|l| l == linha), "{linha}: {volta}");
            }
        }
    }

    #[test]
    fn only_the_lines_that_change_are_written() {
        let mut mapa = Mapa::le(DO_LANCADOR);
        assert_eq!(mapa.no_texto(DO_LANCADOR).unwrap(), DO_LANCADOR);
        mapa.poe(0, &da(&mapa.lugar(0), n("X"), n("Y"), true));
        let novo = mapa.no_texto(DO_LANCADOR).unwrap();
        assert_eq!(novo, DO_LANCADOR.replace("X = Banana\r\n", "X = Banana\r\nX = Y\r\nY = X\r\n"));
        // A line taken away leaves its comment; one that is not understood stays.
        let padrao = Mapa::default().no_texto(&novo).unwrap();
        assert_eq!(padrao, DO_LANCADOR.replace("A = B   # troquei\r\nB = A\r\n", "# troquei\r\n"));
        mapa.volta_o_lugar(0);
        mapa.poe(1, &da(&mapa.lugar(1), n("A"), n("RB"), true));
        mapa.troca_analogicos(2, true);
        let novo = mapa.no_texto(DO_LANCADOR).unwrap();
        assert!(novo.contains("Boat.A = B\r\nX = Banana\r\nCar.A = RB\r\nCar.RB = A\r\nAircraft.Sticks = swapped\r\n\r\n[car]"), "{novo}");
        assert!(!novo.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn a_file_of_the_keys_alone_keeps_them_and_gets_the_part_at_its_end() {
        let teclas = crate::mnk::DEFAULT_BINDINGS_INI;
        let novo = Mapa::pronto("canhoto").no_texto(teclas).unwrap();
        assert!(novo.starts_with(teclas));
        assert_eq!(linhas(&novo), ["Sticks = swapped", "LB = RB", "RB = LB", "LT = RT", "RT = LT", "LS = RS", "RS = LS"]);
        // Without a last line break, and without anything.
        assert_eq!(Mapa::pronto("tiro_cima").no_texto("A = Shift").unwrap().lines().take(3).collect::<Vec<_>>(), ["A = Shift", "", "[pad]"]);
        assert!(Mapa::pronto("canhoto").no_texto("").unwrap().starts_with("[pad]\nSticks = swapped\n"));
        // The keys put back leave the pad's part.
        assert_eq!(com_a_parte_de(teclas, &novo), format!("{teclas}\n{}", &novo[novo.find("[pad]").unwrap()..]));
        assert_eq!(com_a_parte_de(teclas, teclas), teclas);
    }

    #[test]
    fn every_ready_made_map_is_known_again() {
        for texto in ["", DO_LANCADOR] {
            for (at, nome) in PRONTOS.iter().enumerate() {
                let novo = Mapa::pronto(nome).no_texto(texto).unwrap();
                assert_eq!(Mapa::le(&novo).qual_pronto(), Some(at), "{nome}: {novo}");
            }
        }
        let canhoto = Mapa::pronto("canhoto");
        assert!((0..LUGARES).all(|l| canhoto.trocados(l) && canhoto.faz(l, n("LT")) == [n("RT")]));
        let cima = Mapa::pronto("tiro_cima");
        assert_eq!((cima.faz(0, n("RB")), cima.faz(1, n("RB")), cima.faz(2, n("RT"))), (vec![n("RT")], vec![n("RB")], vec![n("RT")]));
        assert_eq!(Mapa::le(DO_LANCADOR).qual_pronto(), None);
    }

    #[test]
    fn the_vehicles_follow_what_is_changed_on_foot_but_for_their_own() {
        let mut mapa = Mapa::default();
        mapa.poe(1, &da(&mapa.lugar(1), n("X"), n("Y"), true));
        mapa.poe(0, &da(&mapa.lugar(0), n("A"), n("B"), true));
        assert_eq!((mapa.faz(1, n("A")), mapa.faz(1, n("X")), mapa.faz(2, n("A"))), (vec![n("B")], vec![n("Y")], vec![n("B")]));
        assert_eq!(mapa.faz(2, n("X")), [n("X")]);
    }

    #[test]
    fn the_needed_ones_keep_a_button() {
        let antes = Mapa::default().lugar(0);
        assert_eq!(perde(0, &antes, &da(&antes, n("Menu"), n("X"), false)), Some(n("Menu")));
        assert_eq!(perde(0, &antes, &da(&antes, n("Menu"), n("X"), true)), None);
        assert_eq!(perde(1, &antes, &da(&antes, n("A"), n("X"), false)), None, "in a car A may go");
        assert_eq!(perde(1, &antes, &da(&antes, n("Menu"), n("X"), false)), Some(n("Menu")));
        // By a change on foot: the car had given the pause's new button to something else.
        let mut mapa = Mapa::le("[pad]\nCar.A = X\nCar.X = A\n");
        let era = mapa.clone();
        mapa.poe(0, &da(&mapa.lugar(0), n("X"), n("Menu"), true));
        assert_eq!(perde_em_algum(&era, &mapa), Some((1, n("Menu"))));
        assert_eq!(perde_em_algum(&era, &era), None);
    }

    #[test]
    fn a_seats_button_and_sticks_go_back() {
        let mut mapa = Mapa::default();
        mapa.poe(1, &da(&mapa.lugar(1), n("A"), n("RB"), true));
        mapa.troca_analogicos(1, true);
        assert!(mapa.mudou_o_botao(1, n("A")) && mapa.mudou_o_botao(1, n("RB")) && !mapa.mudou_o_botao(0, n("A")) && mapa.mudou_o_lugar(1));
        mapa.volta_o_botao(1, n("A"));
        assert!(!mapa.mudou_o_botao(1, n("A")) && !mapa.mudou_o_botao(1, n("RB")));
        mapa.volta_o_lugar(1);
        assert_eq!(mapa, Mapa::default());
        mapa.troca_analogicos(0, true);
        assert!(mapa.trocados(2));
        mapa.troca_analogicos(2, false);
        assert!(!mapa.trocados(2) && mapa.trocados(0));
        assert!(mapa.no_texto("").unwrap().contains("Aircraft.Sticks = normal"));
        // One on the back does nothing again.
        mapa.poe(0, &da(&mapa.lugar(0), n("LP1"), n("A"), false));
        assert_eq!(mapa.lugar(0)[n("A")], 1 << n("A") | 1 << n("LP1"));
        mapa.volta_o_botao(0, n("LP1"));
        assert_eq!(mapa.faz(0, n("LP1")), Vec::<usize>::new());
    }

    #[test]
    fn a_file_is_read_whole_or_not_written() {
        let pasta = std::env::temp_dir().join(format!("favela-mapa-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("bindings.ini");
        assert_eq!(le(&arquivo), Ok(None));
        // The first one is made and taken away again.
        grava(&arquivo, None, Some("[pad]\nA = B\n")).unwrap();
        assert!(grava(&arquivo, None, Some("x")).is_err(), "there is one by now");
        grava(&arquivo, Some("[pad]\nA = B\n"), None).unwrap();
        assert_eq!(le(&arquivo), Ok(None));
        // Whatever stands in it comes back byte by byte; what another program wrote meanwhile is not written over.
        std::fs::write(&arquivo, DO_LANCADOR).unwrap();
        let novo = Mapa::pronto("canhoto").no_texto(DO_LANCADOR).unwrap();
        grava(&arquivo, Some(DO_LANCADOR), Some(&novo)).unwrap();
        assert!(grava(&arquivo, Some(DO_LANCADOR), Some("")).is_err() && grava(&arquivo, Some(DO_LANCADOR), None).is_err());
        assert_eq!(std::fs::read(&arquivo).unwrap(), novo.as_bytes());
        grava(&arquivo, Some(&novo), Some(DO_LANCADOR)).unwrap();
        assert_eq!(std::fs::read(&arquivo).unwrap(), DO_LANCADOR.as_bytes());
        assert_eq!(std::fs::read_dir(&pasta).unwrap().count(), 1, "nothing is left beside it");
        // One with a letter that is none, and one that is no file.
        std::fs::write(&arquivo, b"A = \xE7\n").unwrap();
        assert!(le(&arquivo).is_err());
        assert!(le(&pasta).is_err());
        std::fs::remove_dir_all(&pasta).unwrap();
    }
}
