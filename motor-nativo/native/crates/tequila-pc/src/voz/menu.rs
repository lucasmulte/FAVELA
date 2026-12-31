//! The reader's rows as a menu shows them, whatever menu it is: what each says now, and what the player did with one. The F10 menu takes them by
//! `favela_f10.rs`. As in the FAVELA engine's own menu: the voice first, with how it is under it, the six options, and the sample.
use super::ajustes::{self, OPCOES, Opcao};
use super::leitor;
use super::textos::texto;

/// "Ouvir exemplo", which has nothing to choose.
pub(crate) const EXEMPLO: &str = "subtitle_reader_sample";

pub(crate) struct Linha {
    pub chave: &'static str,
    pub rotulo: String,
    pub sobre: String,
    /// Its values and the one it has; one alone is only shown.
    pub valores: Vec<String>,
    pub agora: usize,
    /// The value of a new player; none: there is no way back, for it is held from outside or is no choice.
    pub padrao: Option<usize>,
    /// It does something, there is nothing to choose.
    pub faz: bool,
}

fn de_numeros(o: &Opcao) -> bool {
    o.valores[0].bytes().all(|b| b.is_ascii_digit())
}

/// The values of `o` a menu offers now, as the file has them, and which it has. One of the file's that is between two of them is there too; the
/// local voice only with one on this PC, and a key only while nobody else has it.
fn escolhas(o: &Opcao) -> (Vec<String>, usize) {
    let agora = ajustes::valor(o.chave).unwrap_or_default();
    // (Whoever writes the file by hand: `Windows`, `115 %`; another word is none.)
    let agora = if de_numeros(o) {
        let (de, ate) = if o.chave == "subtitle_reader_speed" { (50, 250) } else { (0, 100) };
        leitor::numero(Some(&agora), o.padrao.parse().unwrap_or(ate), de, ate).to_string()
    } else {
        o.valores.iter().find(|v| v.eq_ignore_ascii_case(agora.trim())).map_or(o.padrao, |v| *v).to_owned()
    };
    escolhas_com(o, &agora, |v| match o.chave {
        leitor::CHAVE => v != "local" || leitor::tem_local(),
        "subtitle_reader_key" => v.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_none_or(|n| !leitor::ocupada(0x6F + n)),
        _ => true,
    })
}

fn escolhas_com(o: &Opcao, agora: &str, ha: impl Fn(&str) -> bool) -> (Vec<String>, usize) {
    let mut todas: Vec<String> = o.valores.iter().filter(|v| **v == agora || ha(v)).map(|v| (*v).to_owned()).collect();
    if let Some(at) = todas.iter().position(|v| v == agora) {
        return (todas, at);
    }
    let numero = |v: &str| v.parse::<u32>().unwrap_or(0);
    let sobe = todas.first().map_or(0, |v| numero(v)) < todas.last().map_or(0, |v| numero(v));
    let at = todas.iter().position(|v| (numero(v) > numero(agora)) == sobe).unwrap_or(todas.len());
    todas.insert(at, agora.to_owned());
    (todas, at)
}

/// A value's word in the menu.
fn palavra(o: &Opcao, valor: &str) -> String {
    if de_numeros(o) { format!("{valor} %") } else { texto(&format!("own.{}.{valor}", o.chave)).to_owned() }
}

fn da_opcao(o: &Opcao) -> Linha {
    let (todas, agora) = escolhas(o);
    let mut linha = Linha {
        chave: o.chave,
        rotulo: texto(&format!("own.{}.label", o.chave)).to_owned(),
        sobre: texto(&format!("own.{}.about", o.chave)).to_owned(),
        valores: todas.iter().map(|v| palavra(o, v)).collect(),
        agora,
        padrao: todas.iter().position(|v| v == o.padrao),
        faz: false,
    };
    if o.chave == leitor::CHAVE {
        // (`LARP_LEITOR` holds it: shown, and not to be chosen.)
        if let Some(presa) = leitor::presa() {
            (linha.valores, linha.agora, linha.padrao) = (vec![palavra(o, leitor::VOZES[usize::from(presa)])], 0, None);
        }
        let como = estado().map(|e| format!("{e} ")).unwrap_or_default();
        linha.sobre = format!("{como}{} {}", texto("controle.reader.about"), linha.sobre);
    }
    linha
}

/// How the reader is, in the menu's words.
fn estado() -> Option<String> {
    leitor::situacao().map(|s| texto(&format!("own.subtitle_reader.status.{s}")).to_owned())
}

/// The rows there are now, in order; none if the launcher gave no program that speaks. No disk.
pub(crate) fn linhas() -> Vec<Linha> {
    if leitor::oferecido() { todas() } else { Vec::new() }
}

pub(super) fn todas() -> Vec<Linha> {
    let mut linhas: Vec<Linha> = OPCOES.iter().map(da_opcao).collect();
    linhas.push(Linha {
        chave: EXEMPLO,
        rotulo: texto("controle.reader.sample.label").to_owned(),
        sobre: texto("controle.reader.sample.about").to_owned(),
        valores: vec![texto("controle.reader.sample.value").to_owned()],
        agora: 0,
        padrao: None,
        faz: true,
    });
    linhas
}

/// The player chose the value `valor` of the row `chave`, by its place in [`Linha::valores`], or did the row (none). What there is to say of it.
pub(crate) fn escolhe(chave: &str, valor: Option<usize>) -> Option<String> {
    if chave == EXEMPLO {
        if leitor::desligado() {
            return Some(texto("controle.reader.sample.off").to_owned());
        }
        leitor::exemplo();
        return None;
    }
    let o = OPCOES.iter().find(|o| o.chave == chave)?;
    if chave == leitor::CHAVE && leitor::presa().is_some() {
        return None;
    }
    let (todas, _) = escolhas(o);
    ajustes::escolhe(chave, todas.get(valor?)?);
    // (That it begins with the next start, above all.)
    if chave == leitor::CHAVE { estado() } else { None }
}

#[cfg(test)]
pub(super) mod prova {
    //! For [`super::super::tests_encaixe`].
    use super::*;
    pub fn com(chave: &str, agora: &str, ha: impl Fn(&str) -> bool) -> (Vec<String>, usize) {
        escolhas_com(OPCOES.iter().find(|o| o.chave == chave).unwrap(), agora, ha)
    }
}
