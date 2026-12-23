//! With sounds and phrases of our own: nothing here is the title's.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use super::mesa::{Mesa, Pede, Voz};
use super::lista::Arquivo;
use super::pacote::{Audio, Pacote, entrada, recusa, sha256};
use super::vigia::{Pedido, Vigia, limpa};
use super::{Ajustes, FalaVista, Falante, MORTO, NOME, Nomes, TOCA, chaves};

const BLOCO: usize = 256;

fn ajustes(pares: &[(&str, &str)]) -> Ajustes {
    let m: HashMap<String, String> = pares.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
    Ajustes::de(|k| m.get(k).cloned(), None)
}

#[test]
fn voz_is_off_unless_asked_for() {
    let a = ajustes(&[]);
    assert!(!a.sonda && !a.ia);
    assert!(!ajustes(&[("LARP_VOZ_IA", "0"), ("LARP_VOZ_SONDA", "")]).ia);
    let a = ajustes(&[("LARP_VOZ_IA", "1"), ("LARP_VOZ_TOCANDO", "6"), ("LOCALAPPDATA", "C:/p")]);
    // (The dead state is no playing one: the state read in the title's code stays.)
    assert!(a.ia && a.tocando == Some(TOCA));
    assert_eq!(ajustes(&[]).tocando, Some(4));
    assert_eq!(ajustes(&[("LARP_VOZ_TOCANDO", "3")]).tocando, Some(3));
    assert_eq!(ajustes(&[("LARP_VOZ_TOCANDO", "0")]).tocando, None, "any living state");
    assert_eq!(a.pasta, Some(PathBuf::from("C:/p").join("FAVELA").join("voz-ia")));
    // Never a folder of another machine, where the texts would go.
    for ruim in [r"\\servidor\x", "//servidor/x", r"\\?\UNC\servidor\x", "x"] {
        assert_eq!(ajustes(&[("LARP_VOZ_PASTA", ruim)]).pasta, None, "{ruim}");
    }
    assert!(a.fundo < 0.07 && a.ganho == 1.0);
    // (No test sets the variables: the module is off here, and its hooks with it.)
    assert!(!super::ligada());
}

#[test]
fn voz_is_turned_on_by_the_launchers_setting_and_kept_off_by_the_variable() {
    let com = |pares: &[(&str, &str)], ajuste: Option<&str>| {
        let m: HashMap<String, String> = pares.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect();
        Ajustes::de(|k| m.get(k).cloned(), ajuste).ia
    };
    assert!(com(&[], Some("pt-BR-ia")) && com(&[], Some(" PT-br-IA ")));
    for outro in [None, Some("en"), Some("pt-BR"), Some("")] {
        assert!(!com(&[], outro), "{outro:?}");
    }
    assert!(!com(&[("LARP_VOZ_IA", "0")], Some("pt-BR-ia")));
    assert!(com(&[("LARP_VOZ_IA", "1")], Some("en")));
}

// ---- Who speaks ----

#[test]
fn voz_names_a_speaker_by_its_voice() {
    let de = |vozes: [u32; 2], usada: u32| Falante { entidade: 5, vozes, usada };
    // The voice the play took, when it is the speaker's second name.
    assert_eq!(de([0x11, 0x22], 0x22).personagem(), "voz_00000022");
    // A line that asked for the first name: still the same character.
    assert_eq!(de([0x11, 0x22], 0x11).voz(), Some(0x22));
    // A voice that stands for the entity's own: the one taken from the entity.
    assert_eq!(de([0x11, 0x22], 0xabcd_ef01).personagem(), "voz_abcdef01");
    // The parameters not read: the speaker's own.
    assert_eq!(de([0x11, 0x22], 0).voz(), Some(0x22));
    assert_eq!(de([0x11, 0], 0x11).voz(), Some(0x11));
    // Nothing read: no character, never a made-up one.
    for nada in [Falante::default(), de([0, 0], u32::MAX), de([0, u32::MAX], 0)] {
        assert_eq!((nada.voz(), nada.personagem()), (None, String::new()), "{nada:?}");
    }
    // The name is one the list and the launcher take.
    assert!(de([1, 2], 3).personagem().bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
}

#[test]
fn voz_notes_who_says_each_line_and_plays_the_one_of_a_queue_that_sounds() {
    let mesa = Falsa::default();
    // (The state the title's code plays in: the lines of a conversation are prepared together.)
    let mut v = Vigia::novo(Some(TOCA), false);
    for (som, id, usada) in [(1, "A", 0xaa), (2, "B", 0xbb)] {
        let mut f = vista(som, 0);
        f.falante = Falante { entidade: som as u32, vozes: [0, usada], usada };
        v.fala(&f, id.into(), id.into(), None);
        v.texto(chaves([id, id])[0], 2, Some(b"Oi"), 1);
    }
    let mut pedidos = Vec::new();
    // A plays while B waits prepared, then B plays.
    for ms in (0..1200).step_by(10) {
        let par: [u32; 2] = if ms < 500 { [TOCA, 3] } else { [MORTO, TOCA] };
        let estados = move |som: usize| Some((par[som - 1], 7usize));
        let soa = (100..400).contains(&ms) || (600..1000).contains(&ms);
        pedidos.extend(v.tique(ms, soa.then_some(ms), &estados, &mesa));
    }
    pedidos.extend(v.tique(1200, None, &|_| None, &mesa));
    let quem: Vec<_> = pedidos.iter().map(|p| (p.id.as_str(), p.personagem.as_str(), p.original_ms)).collect();
    assert_eq!(quem, [("A", "voz_000000aa", 290), ("B", "voz_000000bb", 390)]);
    assert!(pedidos[0].json().contains(r#""personagem":"voz_000000aa""#));
}

// ---- The mixer ----

fn passa(m: &mut Mesa, grupo: usize, ms: u64, pare: u32, nivel: f32, voz: Option<Voz>) -> (Vec<f32>, bool, Option<u32>) {
    let (mut l, mut r) = (vec![nivel; BLOCO], vec![nivel; BLOCO]);
    let (alto, comecou) = m.bloco(grupo, ms, pare, &mut [&mut l, &mut r], || voz);
    assert_eq!(l, r);
    (l, alto, comecou)
}

#[test]
fn voz_leaves_the_mix_alone_without_a_voice() {
    let mut m = Mesa::nova(0.1, 1.0);
    let (l, alto, comecou) = passa(&mut m, 0, 0, 0, 0.5, None);
    assert!(l.iter().all(|&s| s == 0.5) && alto && comecou.is_none());
}

#[test]
fn voz_plays_over_the_line_and_gives_the_mix_back() {
    let mut m = Mesa::nova(0.1, 1.0);
    let audio: Arc<[f32]> = vec![0.25; BLOCO * 8].into();
    // Waiting in silence: nothing changes.
    let (l, _, comecou) = passa(&mut m, 0, 0, 0, 0.0, Some(Voz::nova(1, audio)));
    assert!(l.iter().all(|&s| s == 0.0) && comecou.is_none());
    let (l, alto, comecou) = passa(&mut m, 0, 5, 0, 0.5, None);
    assert!(alto && comecou == Some(1));
    // No step: the ramp moves the title's voice by a 720th at most.
    assert!((l[0] - (0.5 + 0.25 * std::f32::consts::FRAC_1_SQRT_2)).abs() < 0.002);
    assert!(l.windows(2).all(|w| (w[0] - w[1]).abs() < 0.002));
    // Another group is not touched.
    assert!(passa(&mut m, 3, 6, 0, 0.5, None).0.iter().all(|&s| s == 0.5));
    for i in 2..6 {
        passa(&mut m, 0, 5 * i, 0, 0.5, None);
    }
    let (l, ..) = passa(&mut m, 0, 30, 0, 0.5, None);
    let esperado = 0.05 + 0.25 * std::f32::consts::FRAC_1_SQRT_2;
    assert!(l.iter().all(|&s| (s - esperado).abs() < 1e-4), "{}", l[0]);
    // Ours ended, the line did not: English stays down.
    for i in 7..12 {
        passa(&mut m, 0, 5 * i, 0, 0.5, None);
    }
    assert!((passa(&mut m, 0, 60, 0, 0.5, None).0[0] - 0.05).abs() < 1e-4);
    // The line ended: back within 15 ms, then untouched.
    for i in 0..3 {
        passa(&mut m, 0, 65 + 5 * i, 1, 0.5, None);
    }
    assert!(passa(&mut m, 0, 80, 1, 0.5, None).0.iter().all(|&s| s == 0.5));
}

#[test]
fn voz_never_starts_in_the_middle_of_a_sound() {
    let mut m = Mesa::nova(0.1, 1.0);
    let audio: Arc<[f32]> = vec![0.25; 4096].into();
    for i in 0..20 {
        passa(&mut m, 0, 5 * i, 0, 0.5, None);
    }
    let (l, _, comecou) = passa(&mut m, 0, 100, 0, 0.5, Some(Voz::nova(1, audio.clone())));
    assert!(comecou.is_none() && l.iter().all(|&s| s == 0.5));
    // One already told to stop never starts, nor one put after its stop.
    let (_, _, comecou) = passa(&mut m, 0, 500, 1, 0.5, None);
    assert!(comecou.is_none());
    let (l, _, comecou) = passa(&mut m, 0, 900, 1, 0.5, Some(Voz::nova(1, audio)));
    assert!(comecou.is_none() && l.iter().all(|&s| s == 0.5));
}

#[test]
fn voz_lets_go_if_the_end_of_the_line_is_never_seen() {
    let mut m = Mesa::nova(0.1, 1.0);
    passa(&mut m, 0, 0, 0, 0.5, Some(Voz::nova(1, vec![0.25; 100].into())));
    let mut fim = 0.0;
    for i in 1..500u64 {
        fim = passa(&mut m, 0, i * 5, 0, 0.5, None).0[0];
    }
    assert_eq!(fim, 0.5);
}

// ---- The watcher ----

#[derive(Default)]
struct Falsa {
    preparadas: RefCell<Vec<u32>>,
    paradas: RefCell<Vec<u32>>,
    comecou: Cell<u32>,
}

impl Pede for Falsa {
    fn prepara(&self, ordem: u32, _: Arc<[f32]>) {
        self.preparadas.borrow_mut().push(ordem);
    }
    fn para(&self, ordem: u32) {
        self.paradas.borrow_mut().push(ordem);
    }
    fn comecou(&self) -> u32 {
        self.comecou.get()
    }
}

/// A voice made from the text "Oi".
fn audio() -> Audio {
    Audio { som: vec![0.1; 480].into(), texto: sha256(b"Oi").unwrap() }
}

fn vista(som: usize, ms: u64) -> FalaVista {
    FalaVista {
        nomes: Nomes { linha: 0, descricao: 0, nomes: [[0; NOME]; 2], falante: Falante::default() },
        som,
        dono: 7,
        rota: 0,
        falante: Falante::default(),
        campos: [0; 24],
        ms,
        texto_antes: None,
    }
}

#[test]
fn voz_asks_for_a_line_heard_alone_once_and_only_then() {
    let mesa = Falsa::default();
    let mut v = Vigia::novo(None, false);
    for volta in 0..2u64 {
        let t = volta * 10_000;
        v.fala(&vista(100, t), "ID_1".into(), "ROTULO_1".into(), None);
        v.texto(chaves(["ID_1", "ROTULO_1"])[2], 12, Some("~z~Ola, <b>tudo</b>\nbem?".as_bytes()), t + 5);
        let mut pedidos = Vec::new();
        for ms in (t..t + 1000).step_by(10) {
            let soa = (t + 200..=t + 800).contains(&ms);
            pedidos.extend(v.tique(ms, soa.then_some(ms), &|_| Some((3, 7)), &mesa));
        }
        assert!(pedidos.is_empty(), "before its end");
        pedidos.extend(v.tique(t + 1000, None, &|_| Some((MORTO, 7)), &mesa));
        let certo = Pedido { id: "ID_1".into(), rotulo: "ROTULO_1".into(), texto: "Ola, tudo bem?".into(), personagem: String::new(), original_ms: 600 };
        assert_eq!(pedidos, if volta == 0 { vec![certo] } else { vec![] });
        v.tique(t + 7000, None, &|_| None, &mesa);
        assert!(v.vazia());
    }
    assert!(mesa.preparadas.borrow().is_empty());
}

#[test]
fn voz_takes_a_text_looked_up_inside_the_play_of_its_line() {
    let mesa = Falsa::default();
    let mut v = Vigia::novo(None, false);
    for (t, atraso, pede) in [(10_000, 3, true), (30_000, 6000, false)] {
        let id = format!("ID_{t}");
        v.texto(chaves([&id, ""])[0], 2, Some(b"Oi"), t - atraso);
        v.fala(&vista(1, t), id.clone(), "R".into(), None);
        for ms in (t..t + 300).step_by(10) {
            v.tique(ms, Some(ms), &|_| Some((3, 7)), &mesa);
        }
        let pedidos = v.tique(t + 300, None, &|_| None, &mesa);
        assert_eq!(pedidos.len(), usize::from(pede), "{id}");
        v.tique(t + 9000, None, &|_| None, &mesa);
    }
}

#[test]
fn voz_asks_nothing_of_lines_heard_together() {
    let mesa = Falsa::default();
    let mut v = Vigia::novo(None, false);
    for (som, id) in [(1, "A"), (2, "B")] {
        v.fala(&vista(som, 0), id.into(), id.into(), None);
        v.texto(chaves([id, id])[0], 2, Some(b"Oi"), 1);
    }
    for ms in (0..500).step_by(10) {
        assert!(v.tique(ms, Some(ms), &|_| Some((3, 7)), &mesa).is_empty());
    }
    assert!(v.tique(500, None, &|_| None, &mesa).is_empty());
}

#[test]
fn voz_plays_a_single_line_and_stops_with_it() {
    let mesa = Falsa::default();
    let som = audio();
    let mut v = Vigia::novo(None, true);
    v.fala(&vista(1, 0), "A".into(), "A".into(), Some(som.clone()));
    // (Played again by the title while it waits: one line still.)
    v.fala(&vista(1, 5), "A".into(), "A".into(), Some(som.clone()));
    v.tique(0, None, &|_| Some((2, 7)), &mesa);
    assert_eq!(*mesa.preparadas.borrow(), [1]);
    mesa.comecou.set(1);
    v.tique(100, Some(100), &|_| Some((3, 7)), &mesa);
    assert!(mesa.paradas.borrow().is_empty());
    // Another line begins: back to English, and no voice for it either.
    v.fala(&vista(2, 110), "B".into(), "B".into(), Some(som));
    v.tique(110, Some(110), &|_| Some((3, 7)), &mesa);
    assert_eq!(*mesa.paradas.borrow(), [1]);
    // The sound given to another owner is the line's end.
    v.tique(120, Some(120), &|s| Some((3, if s == 1 { 9 } else { 7 })), &mesa);
    assert_eq!(*mesa.preparadas.borrow(), [1]);
    assert_eq!(*mesa.paradas.borrow(), [1]);
}

#[test]
fn voz_follows_a_queued_conversation_once_the_state_is_known() {
    let mesa = Falsa::default();
    let som = audio();
    let mut v = Vigia::novo(Some(3), false);
    for s in [1, 2] {
        v.fala(&vista(s, 0), format!("F{s}"), "R".into(), Some(som.clone()));
    }
    // Both queued: none plays. Then each in its turn.
    v.tique(0, None, &|_| Some((1, 7)), &mesa);
    assert!(mesa.preparadas.borrow().is_empty());
    v.tique(10, Some(10), &|s| Some((if s == 1 { 3 } else { 1 }, 7)), &mesa);
    assert_eq!(*mesa.preparadas.borrow(), [1]);
    v.tique(500, None, &|s| Some((if s == 1 { MORTO } else { 1 }, 7)), &mesa);
    assert_eq!(*mesa.paradas.borrow(), [1]);
    v.tique(510, Some(510), &|s| Some((if s == 1 { MORTO } else { 3 }, 7)), &mesa);
    assert_eq!(*mesa.preparadas.borrow(), [1, 2]);
}

#[test]
fn voz_cleans_a_subtitle_of_its_marks() {
    for (de, para) in [
        ("~s~Bom dia.~n~Volte  logo", "Bom dia. Volte logo"),
        ("<font color='x'>Oi</font>", "Oi"),
        ("2 < 3 ~ mais", "2 < 3 ~ mais"),
        ("ação ~é", "ação ~é"),
        ("~z~", ""),
    ] {
        assert_eq!(limpa(de), para);
    }
}

// ---- The folder ----

struct Pasta(PathBuf);

impl Pasta {
    fn nova(nome: &str) -> Self {
        let p = std::env::temp_dir().join(format!("favela-voz-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn poe(&self, bytes: &[u8], ext: &str) -> String {
        let sha = sha256(bytes).unwrap();
        let em = self.0.join("falas").join(&sha[..2]);
        std::fs::create_dir_all(&em).unwrap();
        std::fs::write(em.join(format!("{sha}.{ext}")), bytes).unwrap();
        sha
    }
}

impl Drop for Pasta {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wav(n: usize, taxa: u32) -> Vec<u8> {
    let mut b = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    b.extend(taxa.to_le_bytes());
    b.extend((taxa * 2).to_le_bytes());
    b.extend([2, 0, 16, 0]);
    b.extend(b"LIST\x03\0\0\0abc\0data");
    b.extend((n as u32 * 2).to_le_bytes());
    b.extend((0..n).flat_map(|i| (((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes()));
    b
}

fn ogg(quadros: usize) -> Vec<u8> {
    let mut e = opus_pure::OpusEncoder::new(48_000, 1, opus_pure::Application::Audio).unwrap();
    let mut w = opus_pure::OggOpusWriter::new(Vec::new(), opus_pure::OpusHead::for_encoder(&e, 48_000)).unwrap();
    let mut p = [0u8; opus_pure::MAX_PACKET_BYTES];
    for q in 0..quadros {
        let pcm: Vec<f32> = (0..960).map(|i| ((q * 960 + i) as f32 * 0.05).sin() * 0.4).collect();
        let n = e.encode(&pcm, 960, &mut p).unwrap();
        w.write_packet(&p[..n]).unwrap();
    }
    w.finish().unwrap()
}

const CABECA: &str = r#"{"formato":1,"tipo":"voz-ia-local","idioma":"pt-BR","voz_sintetica":true,"voz_clonada":false,"jogo":"abc"}"#;

/// A line as the launcher writes it.
fn linha(id: &str, sha: &str, ext: &str, ms: u32) -> String {
    let texto = sha256(b"Oi").unwrap();
    format!(
        r#"{{"id":"{id}","rotulo":"R","arquivo":"falas/{}/{sha}.{ext}","codec":"{ext}","sha256":"{sha}","duracao_ms":1,"duracao_original_ms":{ms},"texto_sha256":"{texto}","receita":"windows||x|0|0"}}"#,
        &sha[..2]
    )
}

#[test]
fn voz_reads_a_folder_and_refuses_each_bad_line_alone() {
    let p = Pasta::nova("pacote");
    let (w, o) = (p.poe(&wav(4800, 48_000), "wav"), p.poe(&ogg(10), "opus"));
    let (taxa, lixo) = (p.poe(&wav(4800, 24_000), "wav"), p.poe(b"OggS nada", "opus"));
    let mudou = p.poe(&wav(960, 48_000), "wav");
    std::fs::write(p.0.join("falas").join(&mudou[..2]).join(format!("{mudou}.wav")), wav(961, 48_000)).unwrap();
    let falta = "0".repeat(64);
    let mut lista: Vec<String> = [
        ("WAV", &*w, "wav", 100),
        ("OPUS", &*o, "opus", 200),
        ("LONGA", &*w, "wav", 99),
        ("SEM_TEMPO", &*w, "wav", 0),
        ("TAXA", &*taxa, "wav", 5000),
        ("LIXO", &*lixo, "opus", 5000),
        ("MUDOU", &*mudou, "wav", 5000),
        ("FALTA", &*falta, "opus", 5000),
    ]
    .iter()
    .map(|(id, sha, ext, ms)| linha(id, sha, ext, *ms))
    .collect();
    lista.insert(0, CABECA.into());
    lista.insert(2, format!("lixo {}", "x".repeat(40_000)));
    let mut pacote = Pacote::novo(p.0.clone(), "abc".into());
    pacote.rele();
    assert!(pacote.fala("WAV", "R").is_none(), "no list yet");
    let em = p.0.join("voz-ia.jsonl");
    std::fs::write(&em, lista.join("\n") + "\n").unwrap();
    pacote.rele();
    assert_eq!(pacote.fala("WAV", "R").unwrap().som.len(), 4800);
    let voz = pacote.fala("OPUS", "R").unwrap().som;
    assert!((9000..=9600).contains(&voz.len()), "{}", voz.len());
    let rms = (voz[2000..8000].iter().map(|s| s * s).sum::<f32>() / 6000.0).sqrt();
    assert!((0.2..0.36).contains(&rms), "{rms}");
    for id in ["LONGA", "SEM_TEMPO", "TAXA", "LIXO", "MUDOU", "FALTA", "OUTRA"] {
        assert!(pacote.fala(id, "R").is_none(), "{id}");
    }
    assert!(pacote.fala("WAV", "OUTRO").is_none());
    // The launcher goes on, with its own hold on the file: a line cut in the
    // middle waits for its end, and the last of a line wins.
    let mut f = std::fs::OpenOptions::new().append(true).open(&em).unwrap();
    let nova = linha("NOVA", &w, "wav", 100);
    f.write_all(nova[..50].as_bytes()).unwrap();
    pacote.rele();
    assert!(pacote.fala("NOVA", "R").is_none());
    f.write_all(format!("{}\n{}\n", &nova[50..], linha("WAV", &w, "wav", 99)).as_bytes()).unwrap();
    drop(f);
    pacote.rele();
    assert!(pacote.fala("NOVA", "R").is_some() && pacote.fala("OPUS", "R").is_some());
    assert!(pacote.fala("WAV", "R").is_none());
    // Another version's list in its place, then none: all in English.
    let outra = lista.join("\n").replace(r#""jogo":"abc""#, r#""jogo":"outro""#);
    std::fs::write(&em, outra + &"\n".repeat(2000)).unwrap();
    pacote.rele();
    assert!(pacote.fala("OPUS", "R").is_none());
    std::fs::write(&em, lista.join("\n") + "\n").unwrap();
    pacote.rele();
    assert!(pacote.fala("OPUS", "R").is_some());
    std::fs::remove_file(&em).unwrap();
    pacote.rele();
    assert!(pacote.fala("OPUS", "R").is_none());
}

#[test]
fn voz_refuses_a_list_that_is_not_its_own() {
    assert_eq!(recusa(CABECA, "abc"), None);
    assert!(recusa(CABECA, "outro").is_some());
    for (de, para) in [
        ("voz-ia-local", "voz"),
        ("\"voz_sintetica\":true", "\"voz_sintetica\":false"),
        ("\"voz_clonada\":false", "\"voz_clonada\":true"),
        ("\"voz_clonada\":false,", ""),
        ("pt-BR", "en"),
        ("\"formato\":1", "\"formato\":2"),
    ] {
        assert!(recusa(&CABECA.replace(de, para), "abc").is_some(), "{de}");
    }
    let boa = linha("A", &"ab".repeat(32), "opus", 10);
    assert!(entrada(&boa).is_some());
    // A path that is not the hash's own is no line, nor one without its text's sum.
    for (de, para) in [("falas/ab/", "falas/../../"), (".opus", ".exe"), ("\"codec\":\"opus\"", "\"codec\":\"wav\""), ("texto_sha256", "nada")] {
        assert!(entrada(&boa.replace(de, para)).is_none(), "{de}");
    }
}

// ---- The list for the launcher ----

fn pedido(id: &str, texto: &str) -> Pedido {
    Pedido { id: id.into(), rotulo: "R_1".into(), texto: texto.into(), personagem: String::new(), original_ms: 700 }
}

#[test]
fn voz_notes_each_missing_line_once_for_the_launcher() {
    let p = Pasta::nova("lista");
    let em = p.0.join("falas.jsonl");
    let linhas = || std::fs::read_to_string(&em).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
    let mut a = Arquivo::abre(&p.0, "abc").unwrap();
    assert!(a.poe(&pedido("A", "Olá, \"você\"")).unwrap());
    assert!(!a.poe(&pedido("A", "Outra")).unwrap(), "once");
    // What the launcher would refuse is not written.
    for (id, texto) in [("a b", "Oi"), ("", "Oi"), ("B", "..."), ("B", &*"x".repeat(1001))] {
        assert!(!a.poe(&pedido(id, texto)).unwrap(), "{id}");
    }
    assert!(!a.poe(&Pedido { personagem: "Nome \"de\" fora".into(), ..pedido("B", "Oi") }).unwrap(), "a character that is not ours");
    assert!(a.poe(&Pedido { personagem: "voz_0000beef".into(), ..pedido("D", "Oi") }).unwrap());
    drop(a);
    assert_eq!(linhas()[0], r#"{"formato":1,"tipo":"voz-ia-falas","idioma":"pt-BR","jogo":"abc"}"#);
    assert_eq!(linhas()[1], r#"{"id":"A","rotulo":"R_1","texto":"Olá, \"você\"","personagem":"","duracao_original_ms":700}"#);
    // Another run goes on with it, a line cut by a stop included.
    std::fs::OpenOptions::new().append(true).open(&em).unwrap().write_all(b"{\"id\":\"C").unwrap();
    let mut a = Arquivo::abre(&p.0, "abc").unwrap();
    assert!(!a.poe(&pedido("A", "Oi")).unwrap() && a.poe(&pedido("C", "Oi")).unwrap());
    drop(a);
    assert_eq!(linhas()[2], r#"{"id":"D","rotulo":"R_1","texto":"Oi","personagem":"voz_0000beef","duracao_original_ms":700}"#);
    assert_eq!(linhas().len(), 5);
    assert!(linhas()[4].starts_with(r#"{"id":"C","#));
    // Another version of the title: a new list.
    drop(Arquivo::abre(&p.0, "outro").unwrap());
    assert_eq!(linhas().len(), 1);
}

#[test]
fn voz_made_from_another_text_stays_in_english() {
    let mesa = Falsa::default();
    let mut v = Vigia::novo(None, false);
    for (t, chegou, depois) in [(0, "Oi", false), (10_000, "Tchau", false), (20_000, "Tchau", true)] {
        let (preparadas, paradas) = (mesa.preparadas.borrow().len(), mesa.paradas.borrow().len());
        v.fala(&vista(1, t), "A".into(), "A".into(), Some(audio()));
        let texto = |v: &mut Vigia| v.texto(chaves(["A", "A"])[0], 2, Some(chegou.as_bytes()), t);
        if !depois {
            texto(&mut v);
        }
        v.tique(t, None, &|_| Some((2, 7)), &mesa);
        assert_eq!(mesa.preparadas.borrow().len() - preparadas, usize::from(depois || chegou == "Oi"));
        if depois {
            texto(&mut v);
            v.tique(t + 10, None, &|_| Some((2, 7)), &mesa);
            assert_eq!(mesa.paradas.borrow().len() - paradas, 1);
        }
        v.tique(t + 20, None, &|_| None, &mesa);
        v.tique(t + 9000, None, &|_| None, &mesa);
    }
}
