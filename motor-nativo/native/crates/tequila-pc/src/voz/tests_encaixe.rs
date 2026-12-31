//! How the reader sits in the native program: over another's hook, on the mixer's groups, and by the settings' file.
use std::sync::atomic::{AtomicUsize, Ordering};

use super::ajustes::prova::{Olha, idioma_escrito, tudo_guardado};
use super::som::{PASSO_ENTRADA, QUADRO, de_fala, joaat, prova::Mesa};
use super::{abaixa, ajustes, gancho, leitor, menu, textos, vale};

/// `lea rax, [rcx+1]` and four bytes of nothing in a page that runs, with the return after them: a function whose first eight bytes may be moved.
const SOMA_UM: [u8; 12] = [0x48, 0x8D, 0x41, 0x01, 0x0F, 0x1F, 0x40, 0x00, 0xC3, 0xCC, 0xCC, 0xCC];

fn funcao(codigo: &[u8]) -> usize {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    // SAFETY: a page of the test's own, which stays.
    unsafe {
        let em = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
        assert!(!em.is_null());
        em.copy_from_nonoverlapping(codigo.as_ptr(), codigo.len());
        em as usize
    }
}

fn chama(em: usize, com: usize) -> usize {
    // SAFETY: the test's own function.
    unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> usize>(em)(com) }
}

#[test]
fn a_hook_goes_over_the_one_that_was_there_and_both_run() {
    static PRIMEIRO: AtomicUsize = AtomicUsize::new(0);
    static SEGUNDO: AtomicUsize = AtomicUsize::new(0);
    extern "system" fn dez(n: usize) -> usize {
        chama(PRIMEIRO.load(Ordering::Acquire), n) * 10
    }
    extern "system" fn mais_sete(n: usize) -> usize {
        chama(SEGUNDO.load(Ordering::Acquire), n) + 7
    }
    let em = funcao(&SOMA_UM);
    assert_eq!(chama(em, 1), 2);
    // SAFETY: whole instructions of the test's own function, which nobody else runs.
    unsafe {
        gancho(em, &SOMA_UM[..8], dez as *const () as usize, &PRIMEIRO).unwrap();
        assert_eq!(chama(em, 1), 20);
        gancho(em, &SOMA_UM[..8], mais_sete as *const () as usize, &SEGUNDO).unwrap();
    }
    assert_eq!(chama(em, 1), 27, "the function, the hook that was there, ours");
}

#[test]
fn a_hook_by_an_address_beside_it_is_gone_over_too() {
    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
    extern "system" fn mais_sete(n: usize) -> usize {
        chama(ORIGINAL.load(Ordering::Acquire), n) + 7
    }
    let alvo = funcao(&SOMA_UM);
    let mut codigo = vec![0xFF, 0x25, 0, 0, 0, 0];
    codigo.extend_from_slice(&alvo.to_le_bytes());
    let em = funcao(&codigo);
    assert_eq!(chama(em, 1), 2);
    // SAFETY: as above.
    unsafe { gancho(em, &SOMA_UM[..8], mais_sete as *const () as usize, &ORIGINAL).unwrap() };
    assert_eq!(chama(em, 1), 9);
    // Other code than the function's is refused, and stays as it is.
    static NADA: AtomicUsize = AtomicUsize::new(0);
    let outra = funcao(&[0x48, 0x89, 0xC8, 0xC3]);
    // SAFETY: as above.
    assert!(unsafe { gancho(outra, &SOMA_UM[..8], mais_sete as *const () as usize, &NADA) }.is_err());
    assert_eq!((chama(outra, 5), NADA.load(Ordering::Relaxed)), (5, 0));
}

#[test]
fn a_function_is_known_by_its_bytes_or_by_what_a_hook_left_of_them() {
    let entrada: [u8; 16] = std::array::from_fn(|i| i as u8 + 0x40);
    assert!(vale(&entrada, &entrada));
    let mut com = entrada;
    com[..5].copy_from_slice(&[0xE9, 1, 2, 3, 4]);
    com[5..11].fill(0xCC);
    assert!(vale(&com, &entrada));
    com[14] ^= 1;
    assert!(!vale(&com, &entrada), "another function's jump");
    let mut com = entrada;
    com[..6].copy_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
    com[6..14].fill(7);
    assert!(vale(&com, &entrada));
    let mut com = entrada;
    com[0] ^= 1;
    assert!(!vale(&com, &entrada));
}

#[test]
fn only_the_groups_of_speech_go_down_and_the_hook_rests_afterwards() {
    assert_eq!((de_fala(joaat("Speech")), de_fala(joaat("SpchDsp_0")), de_fala(joaat("spchdsp_15"))), (Some(0), Some(1), Some(16)));
    assert_eq!((de_fala(joaat("SpchDsp_16")), de_fala(joaat("PadHaptics")), de_fala(0)), (None, None, None));
    // (The mixer's step begins with three pushes; nothing in what is moved is relative.)
    assert_eq!(PASSO_ENTRADA.len(), 17);
    let (mut fala, mut musica) = (Mesa::nova("Speech"), Mesa::nova("Music"));
    assert!(!fala.estranho());
    assert!(!abaixa::mexe());
    abaixa::sobra(40);
    abaixa::lendo(super::agora() + 60_000);
    assert!(abaixa::mexe());
    // Fifteen milliseconds are 720 samples: three steps.
    (0..4).for_each(|_| fala.passa());
    musica.passa();
    assert!((fala.sons[0][QUADRO - 1] - 0.4 * fala_antes(3)).abs() < 1e-3, "{}", fala.sons[0][QUADRO - 1]);
    assert!(musica.sons[0].iter().all(|&s| s == 1.0) && musica.sons[1].iter().all(|&s| s == 0.5));
    abaixa::lendo(0);
    // Three hundred back: 14400 samples at the most.
    (0..60).for_each(|_| fala.passa());
    assert!(!abaixa::mexe(), "all are back at their level");
    fala.sons = [vec![1.0; QUADRO], vec![0.5; QUADRO]];
}

/// What three steps' gains left of the last sample (each step multiplies the same samples again here).
fn fala_antes(passos: usize) -> f32 {
    let (mut ganho, mut produto) = (1.0f32, 1.0f32);
    for _ in 0..passos {
        for _ in 0..QUADRO {
            ganho = (ganho - 1.0 / 720.0).max(0.4);
        }
        produto *= ganho;
    }
    produto
}

#[test]
fn the_file_is_read_as_the_launcher_writes_it_and_again_when_it_changes() {
    let pasta = std::env::temp_dir().join(format!("favela-voz-ajustes-{}", std::process::id()));
    std::fs::create_dir_all(&pasta).unwrap();
    let arquivo = pasta.join("settings.ini");
    std::fs::write(&arquivo, "\u{feff}; subtitle_reader = cloud\r\n[menu]\r\nsubtitle_reader = local ; a voz\r\nsubtitle_reader_duck = 0\r\nsubtitle_reader_speed = default\r\n").unwrap();
    let mut olha = Olha::novo(arquivo.clone());
    assert_eq!(olha.mudou(), [("subtitle_reader", Some("local".into())), ("subtitle_reader_duck", Some("0".into()))]);
    assert!(olha.mudou().is_empty(), "nothing new in it");
    std::fs::write(&arquivo, "[menu]\r\nsubtitle_reader = off\r\n").unwrap();
    assert_eq!(olha.mudou(), [("subtitle_reader", Some("off".into())), ("subtitle_reader_duck", None)]);
    // What the player just chose stays, whatever the file still says of it; the rest of the file counts.
    olha.escolhido("subtitle_reader", "windows");
    std::fs::write(&arquivo, "[menu]\r\nsubtitle_reader = cloud\r\nsubtitle_reader_duck = 20\r\n").unwrap();
    assert_eq!(olha.mudou(), [("subtitle_reader_duck", Some("20".into()))]);
    std::fs::remove_file(&arquivo).unwrap();
    assert!(olha.mudou().is_empty(), "one that is not there changes nothing");
    let _ = std::fs::remove_dir(&pasta);
}

#[test]
fn every_option_has_its_words_and_its_default_among_its_values() {
    for o in &ajustes::OPCOES {
        assert!(o.valores.contains(&o.padrao), "{}", o.chave);
        assert!(textos::tem(&format!("own.{}.label", o.chave)) && textos::tem(&format!("own.{}.about", o.chave)), "{}", o.chave);
        for v in o.valores.iter().filter(|v| !v.bytes().all(|b| b.is_ascii_digit())) {
            assert!(textos::tem(&format!("own.{}.{v}", o.chave)), "{} {v}", o.chave);
        }
    }
    for chave in ["label", "about", "sample.label", "sample.about", "sample.value", "sample.off"] {
        assert!(textos::tem(&format!("controle.reader.{chave}")), "{chave}");
    }
    assert!(!ajustes::escolhe("subtitle_reader", "ator") && !ajustes::escolhe("outra", "off") && !ajustes::escolhe("subtitle_reader_volume", "999"));
}

#[test]
fn of_quick_choices_the_last_is_the_one_the_file_keeps() {
    let _so = crate::settings::alone();
    let pasta = std::env::temp_dir().join(format!("favela-voz-guarda-{}", std::process::id()));
    std::fs::create_dir_all(&pasta).unwrap();
    let arquivo = pasta.join("settings-nativo.ini");
    std::fs::write(&arquivo, "[picture]\n").unwrap();
    crate::settings::load(arquivo.clone());
    // (The speed: nothing in another test reads it.)
    let chave = "subtitle_reader_speed";
    for (volta, ultima) in ["150", "90", "135", "200", "110", "120"].into_iter().cycle().take(30).enumerate() {
        for v in ["100", "175", ultima] {
            assert!(ajustes::escolhe(chave, v));
        }
        assert_eq!(ajustes::valor(chave).as_deref(), Some(ultima), "at once");
        let ate = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !tudo_guardado() {
            assert!(std::time::Instant::now() < ate, "{volta}: not kept");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let texto = std::fs::read_to_string(&arquivo).unwrap();
        assert_eq!(ajustes::no_texto(&texto, chave), Some(ultima), "{volta}");
        assert_eq!(texto.matches(chave).count(), 1, "one line of it");
    }
    let _ = std::fs::remove_dir_all(&pasta);
}

#[test]
fn a_menu_has_the_readers_rows_and_offers_only_what_there_is() {
    // Without the launcher's program there is none.
    assert!(menu::linhas().is_empty());
    let linhas = menu::todas();
    assert_eq!(linhas.len(), ajustes::OPCOES.len() + 1);
    for l in &linhas {
        assert!(!l.rotulo.is_empty() && !l.sobre.is_empty() && !l.rotulo.contains("own.subtitle") && !l.sobre.contains("own.subtitle"), "{}", l.chave);
        assert!(l.agora < l.valores.len() && l.valores.iter().all(|v| !v.contains("own.subtitle")), "{} {:?}", l.chave, l.valores);
        assert_eq!((l.faz, l.padrao.is_none()), (l.chave == menu::EXEMPLO, l.chave == menu::EXEMPLO), "{}", l.chave);
    }
    // The voice is off, and there is no local one on this PC.
    assert_eq!((linhas[0].chave, linhas[0].agora, linhas[0].valores.len()), (leitor::CHAVE, 0, leitor::VOZES.len() - 1));
    assert!(menu::escolhe(menu::EXEMPLO, None).is_some(), "it says that a voice is needed first");
    assert!(menu::escolhe("outra", Some(0)).is_none() && menu::escolhe("subtitle_reader_volume", Some(99)).is_none());
    // A number of the file's between two of the menu's has its place, up or down; a word that is offered no more stays while it is the one.
    let com = |chave, agora, ha: fn(&str) -> bool| menu::prova::com(chave, agora, ha);
    assert_eq!(com("subtitle_reader_volume", "60", |_| true), (["25", "50", "60", "75", "100"].map(String::from).to_vec(), 2));
    assert_eq!(com("subtitle_reader_volume", "0", |_| true).1, 0);
    assert_eq!(com("subtitle_reader_duck", "50", |_| true), (["100", "80", "60", "50", "40", "20", "0"].map(String::from).to_vec(), 3));
    assert_eq!(com("subtitle_reader_speed", "250", |_| true).1, leitor::VELOCIDADES.len());
    assert!(com("subtitle_reader", "local", |_| false).0.contains(&"local".to_owned()));
    assert_eq!(com("subtitle_reader_key", "f7", |v| v != "f5").0, ["f7", "f1", "f2", "f3", "f4", "off"]);
}

#[test]
fn the_language_is_the_settings_word_or_windows() {
    assert_eq!(["pt-BR", "PT_br", "en", "en-US", "zh-TW"].map(idioma_escrito), [Some("pt-BR"), Some("pt-BR"), Some("en-US"), Some("en-US"), Some("zh-TW")]);
    assert_eq!(["", "auto", "ru"].map(idioma_escrito), [None; 3]);
}
