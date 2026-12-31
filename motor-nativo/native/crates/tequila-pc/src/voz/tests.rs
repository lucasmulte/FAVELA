//! The subtitles read aloud, with words of our own: nothing here is the title's.

use std::collections::HashMap;

use super::leitor::{self, Roteiro, Tipo, falavel, prova::*};
use super::{abaixa, legenda::prova as l, textos};

fn inicio(pares: &[(&str, &str)], ajuste: Option<&str>, existe: bool) -> (bool, u8, bool) {
    let m: HashMap<String, String> = pares.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
    Inicio::novo(|k| m.get(k).cloned(), ajuste, existe).partes()
}

const EXE: (&str, &str) = ("LARP_LEITOR_EXE", "C:/p/FAVELA.exe");

#[test]
fn leitor_is_off_unless_asked_for_and_never_without_a_program_that_speaks() {
    assert_eq!(inicio(&[], None, true), (false, 0, false));
    assert_eq!(inicio(&[EXE], None, true), (false, 0, true));
    assert_eq!(inicio(&[EXE], Some("windows"), true), (false, 1, true));
    assert_eq!(inicio(&[EXE], Some("cloud"), true).1, 2);
    // No program, one that is not there, one on another machine: nothing is placed.
    assert_eq!(inicio(&[], Some("windows"), true), (false, 0, false));
    assert_eq!(inicio(&[EXE], Some("windows"), false), (false, 0, false));
    for ruim in [r"\\servidor\x.exe", "//servidor/x.exe", r"\\?\UNC\servidor\x.exe", "x.exe"] {
        assert_eq!(inicio(&[("LARP_LEITOR_EXE", ruim)], Some("windows"), true), (false, 0, false), "{ruim}");
    }
    // The variable wins over the settings, and a word of neither is off.
    assert_eq!(inicio(&[EXE, ("LARP_LEITOR", "off")], Some("windows"), true).1, 0);
    assert_eq!(inicio(&[EXE, ("LARP_LEITOR", "Windows")], None, true).1, 1);
    assert_eq!(inicio(&[EXE], Some("default"), true).1, 0);
    assert_eq!(inicio(&[("LARP_LEGENDA_SONDA", "1")], None, true), (true, 0, false));
    // (No test sets the variables: no hook, no frame of the mixer, no line of the menu.)
    assert!(!leitor::no_inicio() && !leitor::oferecido() && !leitor::no_som() && !leitor::sonda() && !leitor::tem_local() && !leitor::tem_a_tecla(0x76));
}

#[test]
fn leitor_says_words_never_marks_nor_sounds_alone() {
    let f = |t: &str| falavel(t.as_bytes());
    assert_eq!(f("~s~Vamos <b>embora</b> agora.~n~Rápido!").as_deref(), Some("Vamos embora agora. Rápido!"));
    assert_eq!(f("~sl:0.5:2.0~Já vou.").as_deref(), Some("Já vou."));
    assert_eq!(f("Aperte ~INPUT_CONTEXT~ para abrir.").as_deref(), Some("Aperte {botao} para abrir."));
    assert_eq!(f("Aperte ~INPUT_CONTEXT").as_deref(), Some("Aperte ~INPUT_CONTEXT"), "a mark not closed is no mark");
    // A field and a line apart are the reader's: neither can come in a text.
    assert_eq!(f("um\tdois\r\ntrês\u{0}").as_deref(), Some("um dois três"));
    for nada in ["", " ", "~s~", "...", "[porta bate]", "(suspira)", "♪"] {
        assert_eq!(f(nada), None, "{nada:?}");
    }
    assert_eq!(f("[baixo] Vem cá.").as_deref(), Some("Vem cá."));
    assert_eq!(f("[sem fim Vem cá.").as_deref(), Some("[sem fim Vem cá."));
    assert_eq!(falavel(&[0xff, 0xfe]), None);
}

#[test]
fn leitor_tells_each_line_once_with_its_speaker() {
    let mut r = Roteiro::default();
    let um = r.legenda(Tipo::Fala, 7, 2_500, 0xab, Some("Ana".as_bytes()), "Olá.".as_bytes(), 1_000);
    assert_eq!(um.as_deref(), Some("le\t1\t2500\tfala\t000000ab\tAna\tOlá."));
    // The name is asked for once and kept; the same line at once again is one.
    assert_eq!(r.legenda(Tipo::Fala, 8, 2_500, 0xab, None, "Olá.".as_bytes(), 1_300), None);
    let dois = r.legenda(Tipo::Fala, 9, u32::MAX, 0xab, None, "Olá.".as_bytes(), 9_000);
    assert_eq!(dois.as_deref(), Some("le\t2\t0\tfala\t000000ab\tAna\tOlá."));
    let outro = r.legenda(Tipo::Fala, 10, 900, 0, None, "Oi.".as_bytes(), 9_010);
    assert_eq!(outro.as_deref(), Some("le\t3\t900\tfala\t00000000\t\tOi."));
}

#[test]
fn leitor_knows_when_a_line_left_the_screen() {
    let mut r = Roteiro::default();
    r.legenda(Tipo::Fala, 7, 2_000, 1, None, b"um", 1_000);
    r.legenda(Tipo::Fala, 8, 2_000, 1, None, b"dois", 1_100);
    // Not drawn yet: waited for, then let go.
    assert!(r.olha(Some([0, 0, 0]), 1_050).is_empty());
    assert!(r.olha(Some([7, 0, 0]), 1_200).is_empty());
    assert_eq!(r.olha(Some([8, 0, 0]), 3_000), [(1, 2_000)]);
    assert_eq!(r.olha(Some([0, 0, 0]), 3_500), [(2, 2_400)]);
    r.legenda(Tipo::Fala, 9, 2_000, 1, None, "três".as_bytes(), 4_000);
    assert!(r.olha(None, 6_900).is_empty());
    assert_eq!(r.olha(None, 7_100), [(3, 3_100)]);
    // Put again at once under another handle: it leaves the screen with that one.
    r.legenda(Tipo::Fala, 20, 2_000, 1, None, b"quatro", 10_000);
    assert!(r.olha(Some([20, 0, 0]), 10_100).is_empty());
    assert_eq!(r.legenda(Tipo::Fala, 21, 2_000, 1, None, b"quatro", 10_200), None);
    assert!(r.olha(Some([21, 0, 0]), 10_300).is_empty());
    assert_eq!(r.olha(Some([0, 0, 0]), 12_000), [(4, 2_000)]);
}

#[test]
fn leitor_tells_a_touch_of_its_key_from_one_held() {
    use leitor::{Aperto, aperto};
    let mut d = 0;
    // A touch is told when it is let go, once.
    assert_eq!([(true, 0), (true, 100), (false, 200), (false, 210)].map(|(b, ms)| aperto(&mut d, b, ms)), [None, None, Some(Aperto::Toque), None]);
    // One held is told while down, once, and is no touch after.
    assert_eq!(
        [(true, 1_000), (true, 1_499), (true, 1_500), (true, 9_000), (false, 9_010), (true, 9_020)].map(|(b, ms)| aperto(&mut d, b, ms)),
        [None, None, Some(Aperto::Segurou), None, None, None]
    );
}

#[test]
fn leitor_hears_its_key_from_the_window_and_sees_it_held_from_its_own_thread() {
    use leitor::{Aperto, Tecla};
    let (t, baixa, solta) = (Tecla::nova(), || true, || false);
    // A quick touch: nobody has to look while it is down.
    t.desce(1_000);
    assert_eq!((t.segura(1_040, baixa), t.sobe(1_045), t.sobe(1_050)), (None, Some(Aperto::Toque), None));
    // Held: told once, and its end is no touch.
    t.desce(2_000);
    assert_eq!((t.segura(2_499, baixa), t.segura(2_510, baixa), t.segura(2_550, baixa), t.sobe(3_000)), (None, Some(Aperto::Segurou), None, None));
    // Let go just now, and the window tells of it a little later: still a touch.
    t.desce(4_000);
    assert_eq!((t.segura(4_600, solta), t.sobe(4_620)), (None, Some(Aperto::Toque)));
    // Its end went to another window: forgotten, and not held when the key is down again elsewhere.
    t.desce(5_000);
    assert_eq!((t.segura(7_100, solta), t.segura(9_000, baixa), t.sobe(9_010)), (None, None, None));
    // An end alone, of a press that a menu had.
    assert_eq!(t.sobe(10_000), None);
}

#[test]
fn leitor_says_an_objective_when_it_changes() {
    let mut r = Roteiro::default();
    let o = r.objetivo(Some("Vá até o ~y~carro~s~.".as_bytes()), 10_000);
    assert_eq!(o.as_deref(), Some("le\t1\t0\tobjetivo\t00000000\t\tVá até o carro."));
    assert_eq!(r.objetivo(Some("Vá até o ~y~carro~s~.".as_bytes()), 10_100), None);
    assert_eq!(r.objetivo(None, 10_200), None);
    assert!(r.objetivo(Some("Vá até o ~y~carro~s~.".as_bytes()), 20_000).is_some(), "shown again later: said again");
}

#[test]
fn leitor_numbers_of_the_settings_stay_in_their_range() {
    assert_eq!(numero(None, 110, 50, 250), 110);
    assert_eq!(numero(Some("135"), 110, 50, 250), 135);
    assert_eq!(numero(Some("9999"), 110, 50, 250), 250);
    assert_eq!(numero(Some("-3"), 110, 50, 250), 50);
    assert_eq!(numero(Some("NaN"), 110, 50, 250), 110);
    assert_eq!(numero(Some("115 %"), 110, 50, 250), 115);
    // Every word of the reader's notices has its text in the menu.
    for (_, _, palavra) in SITUACOES {
        let chave = format!("own.subtitle_reader.status.{palavra}");
        assert!(textos::tem(&chave), "{chave}");
    }
    for palavra in ["next_start", "quiet", "unavailable"] {
        let chave = format!("own.subtitle_reader.status.{palavra}");
        assert!(textos::tem(&chave), "{chave}");
    }
}

#[test]
fn leitor_turns_the_voices_down_and_back_without_a_click() {
    let (mut a, mut b) = (vec![1f32; 1_440], vec![0.5f32; 1_440]);
    let ganho = abaixa::aplica(1.0, 0.4, &mut [&mut a, &mut b]);
    assert!((ganho - 0.4).abs() < 1e-6 && (a[1_439] - 0.4).abs() < 1e-6 && (b[1_439] - 0.2).abs() < 1e-6);
    assert!(a.windows(2).all(|w| (w[0] - w[1]).abs() < 0.002), "a ramp");
    let mut c = vec![1f32; 48_000];
    assert_eq!(abaixa::aplica(ganho, 1.0, &mut [&mut c]), 1.0);
    assert!(c.windows(2).all(|w| w[1] >= w[0] && w[1] - w[0] < 1e-3));
    assert_eq!(abaixa::aplica(0.7, 1.0, &mut []), 0.7);
}

#[test]
fn leitor_moves_whole_instructions_with_no_address_in_them() {
    // push r14/rsi/rdi/rbp/rbx, sub rsp,20h; push r15/r14/r12/rsi/rdi/rbp/rbx;
    // push rsi/rdi/rbp/rbx, sub rsp,38h, mov rsi,r8.
    assert_eq!(l::SEM_QUEM_ENTRADA[..l::MOVIDOS], [0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20]);
    assert_eq!(l::COM_QUEM_ENTRADA[..l::MOVIDOS], [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]);
    assert_eq!(l::RECADO_ENTRADA[..l::MOVIDOS_RECADO], [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x4C, 0x89, 0xC6]);
}

#[test]
fn leitor_copies_only_a_whole_text() {
    let t = b"Oi.\0resto";
    // SAFETY: texts of ours, each ending in a zero.
    unsafe {
        assert_eq!(l::copia(t.as_ptr()).as_deref(), Some(&b"Oi."[..]));
        assert_eq!(l::copia(b"\0".as_ptr()), None);
        assert_eq!(l::copia(std::ptr::null()), None);
        let mut longo = vec![b'a'; super::TEXTO + 5];
        longo.push(0);
        assert_eq!(l::copia(longo.as_ptr()), None, "one cut would be said by halves");
    }
    assert_eq!(l::texto_em(t.as_ptr() as usize).as_deref(), Some(&b"Oi."[..]));
    assert_eq!((l::texto_em(0), l::texto_em(16)), (None, None));
}

/// What the log counts: with a name, with a code alone, with neither; a line
/// put again, a goal and a help text are none.
#[test]
fn leitor_counts_the_lines_of_speech_by_what_is_known_of_the_speaker() {
    let mut r = Roteiro::default();
    r.legenda(Tipo::Fala, 1, 900, 0xab, Some(b"Ana"), b"um", 1_000);
    r.legenda(Tipo::Fala, 2, 900, 0xab, None, b"dois", 2_000);
    r.legenda(Tipo::Fala, 3, 900, 0xab, None, b"dois", 2_100);
    r.legenda(Tipo::Fala, 4, 900, 0xcd, None, b"tres", 3_000);
    r.legenda(Tipo::Fala, 5, 900, 0, None, b"quatro", 4_000);
    r.legenda(Tipo::Ajuda, 6, 900, 0, None, b"cinco", 5_000);
    r.objetivo(Some(b"seis"), 6_000);
    assert_eq!(r.falas, [2, 1, 1]);
}
