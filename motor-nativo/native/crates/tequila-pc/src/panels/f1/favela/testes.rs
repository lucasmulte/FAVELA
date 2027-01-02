use super::super::*;
use super::{Nosso, abas, textos};
use crate::panels::f1::base::core::i18n;
use crate::panels::f1::{self, TOGGLE, extra, input_with_state, load, overlay};
use std::path::PathBuf;

/// The menu of a player whose files are in a folder of the test's own.
struct Aberto {
    pasta: PathBuf,
    _so: std::sync::MutexGuard<'static, ()>,
}

impl Aberto {
    fn novo(nome: &str, lingua: &str) -> Self {
        let so = crate::settings::alone();
        super::LIGADO.set(true);
        let pasta = std::env::temp_dir().join(format!("favela-f10-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pasta);
        std::fs::create_dir_all(&pasta).unwrap();
        std::fs::write(pasta.join("menu_style.ini"), format!("language = {lingua}\n")).unwrap();
        std::fs::write(pasta.join("settings.ini"), "[picture]\nreflex = on\n\n[menu]\nmenu_chord = lb+rb+view\nmenu_chord_hold = 600\n").unwrap();
        let ajustes = pasta.join("settings-nativo.ini");
        std::fs::write(&ajustes, "[picture]\n").unwrap();
        crate::settings::load(ajustes.clone());
        load(ajustes);
        super::troca::no_teste(Some(pasta.join("bindings.ini")));
        Self { pasta, _so: so }
    }

    fn com<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
        f(f1::state().as_mut().unwrap())
    }

    fn aperta(&self, o_que: u32) {
        input_with_state(o_que, 0, &[]);
        input_with_state(0, 0, &[]);
    }

    fn tecla(&self, vk: u8) {
        input_with_state(0, 0, &[vk]);
        input_with_state(0, 0, &[]);
    }

    /// The row of the tab shown is this one.
    fn na_linha(&self, item: Item) {
        self.com(|s| {
            let abas = tabs(s);
            let tab = s.menu.look.tab;
            s.menu.look.row.resize(abas.len().max(s.menu.look.row.len()), 0);
            s.menu.look.row[tab] = rows(&abas[tab]).iter().position(|i| *i == item).unwrap();
        });
    }

    fn aba(&self) -> &'static str {
        self.com(|s| tabs(s)[s.menu.look.tab].name)
    }

    /// The menu as a picture, also as a file if somebody wants to see it.
    fn pinta(&self, nome: &str, [w, h]: [u32; 2]) -> crate::panels::Pane {
        let pane = overlay::painted((w, h)).expect("the menu can be painted");
        assert!(pane.at[0] + pane.size[0] <= w && pane.at[1] + pane.size[1] <= h, "{nome}");
        assert!(pane.texels.iter().any(|t| t >> 24 == 255), "{nome}");
        if let Some(para) = std::env::var_os("LARP_TEST_PICTURES") {
            f1::tests::png(&PathBuf::from(para).join(format!("favela-{nome}.png")), [w, h], &pane);
        }
        pane
    }
}

impl Drop for Aberto {
    fn drop(&mut self) {
        if f1::menu_open() {
            input_with_state(TOGGLE, 0, &[]);
            input_with_state(0, 0, &[]);
        }
        overlay::hide();
        i18n::set_language(Some("en"));
        super::troca::no_teste(None);
        super::LIGADO.set(false);
        let _ = std::fs::remove_dir_all(&self.pasta);
    }
}

#[test]
fn the_groups_and_tabs_are_ours_and_every_row_is_in_one() {
    let menu = Aberto::novo("abas", "pt-BR");
    menu.com(|s| {
        let tabs = abas::inteiras(s);
        // (The whole list, for whoever wants to read it.)
        if let Some(para) = std::env::var_os("LARP_TEST_PICTURES") {
            let mut texto = String::new();
            for tab in &tabs {
                for secao in &tab.sections {
                    for item in &secao.items {
                        texto.push_str(&format!("{}\t{}\t{}\t{item:?}\n", t(tab.name), t(secao.title), label_of(s, *item)));
                    }
                }
            }
            std::fs::write(PathBuf::from(para).join("favela-linhas.txt"), texto).unwrap();
        }
        let nomes: Vec<_> = tabs.iter().map(|t| t.name).collect();
        let nossas: Vec<_> = abas::GRUPOS.iter().filter(|(g, _)| *g != "menu.group.online").flat_map(|(_, a)| a.iter().copied()).collect();
        assert_eq!(nomes, nossas);
        let todos: Vec<Item> = tabs.iter().filter(|t| t.name != abas::INICIO).flat_map(rows).collect();
        // (The mods with a shortcut are also among those with one.)
        for (n, item) in todos.iter().enumerate().filter(|(_, i)| !matches!(i, Item::Trainer(_) | Item::Favela(Nosso::Padrao))) {
            assert!(!todos[..n].contains(item), "{item:?} twice: {}", label_of(s, *item));
        }
        for (o, opt) in s.opts.iter().enumerate().filter(|(_, o)| matches!(o.def.page, Page::Picture | Page::Untested)) {
            assert_eq!(todos.contains(&Item::Opt(o)), abas::serve(s, o), "{}", opt.def.key);
        }
        // Nothing here turns to another engine, and no row is one this engine never answers.
        assert!(extra::STARTS.iter().all(|r| r.key != "engine" && r.first != Some("LARP_ENGINE")));
        for (i, linha) in extra::STARTS.iter().enumerate() {
            assert_eq!(todos.contains(&Item::Start(i)), abas::vale(i), "{}", linha.key);
        }
        assert!(!abas::vale(extra::start("mfg_unlocker").unwrap()) && abas::vale(extra::start("ray_tracing").unwrap()));
        // The panel of F9 is the one these rows are about.
        for chave in ["overlay_mode", "panel_corner", "panel_scale", "panel_opacity"] {
            let linha = Nosso::Ajuste(chave);
            assert!(todos.contains(&Item::Favela(linha)));
            let (n, _) = super::acoes::valores(linha).unwrap();
            super::acoes::poe(s, linha, n - 1);
            assert_eq!(super::acoes::valores(linha), Some((n, n - 1)), "{:?}", s.menu.note);
            super::acoes::age(s, linha, RESET);
            assert_eq!(super::acoes::valores(linha), Some((n, 0)));
        }
        // Every mod there is can be reached.
        let trainer = crate::panels::f1::base::trainer::ACTIONS.len();
        for i in (0..trainer).filter(|&i| !crate::panels::f1::base::trainer::in_group(i)) {
            assert!(todos.contains(&Item::Trainer(i)), "{}", f1::trainer::label(i));
        }
        assert!(rows(&tabs[1]).len() > 60 && rows(&tabs[2]).len() > 5);
    });
}

#[test]
fn every_name_is_said_in_every_language_and_no_other_program_is_named() {
    let menu = Aberto::novo("nomes", "pt-BR");
    for lingua in textos::linguas() {
        i18n::set_language(Some(lingua));
        assert_eq!(i18n::language(), lingua);
        menu.com(|s| {
            let nomes = abas::GRUPOS.iter().flat_map(|(g, a)| std::iter::once(*g).chain(a.iter().copied()));
            let secoes: Vec<_> = tabs(s).iter().flat_map(|t| t.sections.iter().map(|s| s.title)).collect();
            for chave in nomes.chain(secoes).chain(["menu.title", "menu.tab.search", "menu.reset.label", "home.search.label", "menu.hint.close", "favela.chord.label"]) {
                assert_ne!(t(chave), chave, "{lingua}: {chave} has no words");
            }
            for item in tabs(s).iter().flat_map(rows) {
                let nome = label_of(s, item);
                assert!(!nome.is_empty() && !nome.starts_with("look.") && !nome.starts_with("favela."), "{lingua}: {item:?} is {nome}");
                assert!(!["Tequila", "tequila", "TEQUILA", "Darner"].iter().any(|n| nome.contains(n)), "{lingua}: {nome}");
            }
        });
    }
    i18n::set_language(Some("pt-BR"));
    // In Portuguese no name and no help is left in English.
    let em_ingles = |texto: &str| [" the ", " with ", " when ", " your "].iter().any(|p| texto.to_lowercase().contains(p));
    let mut faltam = Vec::new();
    menu.com(|s| {
        for tab in 0..tabs(s).len() {
            s.menu.look.tab = tab;
            s.menu.look.row.resize(tab + 1, 0);
            for linha in 0..rows(&tabs(s)[tab]).len() {
                s.menu.look.row[tab] = linha;
                let v = view(s);
                if em_ingles(&v.help_title) || em_ingles(&super::acoes::dito(&v.help_text)) {
                    faltam.push(format!("{}: {}", v.help_title, v.help_text));
                }
                assert!(!v.help_text.contains("Tequila") || v.help_text.contains("git.gtahub"), "{}", v.help_text);
            }
        }
    });
    assert!(faltam.is_empty(), "{}", faltam.join("\n"));
}

/// Every row as the player sees it: no name shouts, and nothing speaks of what only whoever starts it from a console could set.
#[test]
fn no_name_is_in_capitals_and_no_help_names_a_variable() {
    let menu = Aberto::novo("maiusculas", "pt-BR");
    let grita = |nome: &str| {
        let letras: Vec<char> = nome.chars().filter(|c| c.is_alphabetic()).collect();
        letras.len() > 9 && letras.iter().all(|c| c.is_uppercase())
    };
    let de_console = |texto: &str| ["TEQUILA_", "FAVELA_", "LARP_", "the title"].iter().any(|n| texto.contains(n));
    let mut ruins = Vec::new();
    for lingua in ["pt-BR", "en"] {
        i18n::set_language(Some(lingua));
        menu.com(|s| {
            for tab in 0..tabs(s).len() {
                s.menu.look.tab = tab;
                s.menu.look.row.resize(tab + 1, 0);
                for (linha, item) in rows(&tabs(s)[tab]).into_iter().enumerate() {
                    s.menu.look.row[tab] = linha;
                    let v = view(s);
                    let sobre = super::acoes::dito(&v.help_text);
                    let valores = match v.lines.get(v.picked) {
                        Some(Line::Row { values, .. }) => values.clone(),
                        _ => Vec::new(),
                    };
                    if grita(&label_of(s, item)) || valores.iter().any(|v| grita(v)) || de_console(&sobre) {
                        ruins.push(format!("{lingua}: {} {valores:?}: {sobre}", label_of(s, item)));
                    }
                }
            }
        });
    }
    i18n::set_language(Some("pt-BR"));
    assert!(ruins.is_empty(), "{}", ruins.join("\n"));
}

#[test]
fn the_texts_of_other_menus_name_this_one() {
    super::LIGADO.set(true);
    assert_eq!(textos::extra("en", "setting.x.about", Some("The title's own; the titles of the title.")), Some("The game's own; the titles of the game."));
    assert_eq!((textos::valor("f7"), textos::valor("full")), ("F7".to_owned(), "full".to_owned()));
    assert_eq!(textos::extra("en", "look.start.x.about", Some("Press F1 or F10: Tequila and tequila.exe do it.")), Some("Press F10 or F10: FAVELA and FAVELA.exe do it."));
    assert_eq!(textos::extra("en", "credits.line", Some("Tequila")), Some("Tequila"));
    super::LIGADO.set(false);
    assert_eq!(textos::extra("en", "menu.group.home", None), None);
}

#[test]
fn the_search_finds_mods_and_options_in_both_languages() {
    let menu = Aberto::novo("busca", "pt-BR");
    menu.aperta(TOGGLE);
    let acha = |palavras: &str| {
        menu.com(|s| {
            s.menu.look.search = Some(palavras.to_owned());
            let tabs = tabs(s);
            let ultima = tabs.last().unwrap();
            assert_eq!(ultima.name, SEARCH);
            let nomes: Vec<String> = rows(ultima).into_iter().map(|i| label_of(s, i)).collect();
            s.menu.look.search = None;
            nomes
        })
    };
    assert!(acha("invenc").contains(&"Invencível".to_owned()), "{:?}", acha("invenc"));
    assert!(acha("invincible").contains(&"Invencível".to_owned()));
    assert!(!acha("reflex").is_empty() && acha("xyzzy").is_empty() && acha("").is_empty());
    // With and without the accents.
    for (sem, com, nome) in [("agua", "água", "Água"), ("iluminacao", "iluminação", "Iluminação"), ("municao", "munição", "Munição infinita"), ("geracao", "geração", "Geração de quadros")] {
        assert!(acha(sem).contains(&nome.to_owned()), "{sem}: {:?}", acha(sem));
        assert_eq!(acha(sem), acha(com));
    }
    // '/' opens it from any tab, Esc goes back to that tab.
    menu.tecla(b'4');
    let antes = menu.aba();
    assert_eq!(antes, "menu.tab.nvidia");
    menu.tecla(super::busca::TECLA);
    for vk in b"DLSS" {
        menu.tecla(*vk);
    }
    assert_eq!(menu.aba(), SEARCH);
    menu.pinta("busca", [1920, 1080]);
    menu.tecla(0x1B);
    assert_eq!(menu.aba(), antes);
}

#[test]
fn the_menu_opens_goes_round_keeps_and_puts_back() {
    let menu = Aberto::novo("anda", "pt-BR");
    use tequila_input::{favela_chord as combinacao, pad};
    // The buttons the launcher wrote open it.
    assert_eq!((combinacao::chord(), combinacao::hold_ms()), (pad::LEFT_SHOULDER | pad::RIGHT_SHOULDER | pad::VIEW, 600));
    menu.aperta(TOGGLE);
    assert!(f1::menu_open());
    assert_eq!(menu.aba(), abas::INICIO);
    // The triggers go from group to group, and round.
    menu.aperta(super::acoes::GRUPO_DEPOIS);
    assert_eq!(menu.aba(), abas::MODS);
    menu.aperta(super::acoes::GRUPO_ANTES);
    menu.aperta(super::acoes::GRUPO_ANTES);
    assert_eq!(menu.aba(), "menu.tab.speed");
    menu.aperta(NEXT_PAGE);
    assert_eq!(menu.aba(), "menu.tab.screen");
    // Up from the first row is the last one.
    menu.aperta(UP);
    menu.com(|s| {
        let tab = s.menu.look.tab;
        assert_eq!(s.menu.look.row[tab], rows(&tabs(s)[tab]).len() - 1);
    });
    // The buttons that open it are chosen here and written where the launcher has them.
    menu.tecla(b'3');
    assert_eq!(menu.aba(), "menu.tab.my_pad");
    menu.na_linha(Item::Favela(Nosso::Combinacao));
    menu.aperta(LEFT);
    assert_eq!(combinacao::chord(), pad::Y | pad::UP);
    let escrito = std::fs::read_to_string(menu.pasta.join("settings.ini")).unwrap();
    assert!(escrito.contains("menu_chord = y+up") && escrito.contains("reflex = on") && escrito.contains("menu_chord_hold = 600"), "{escrito}");
    menu.aperta(RESET);
    assert_eq!(combinacao::chord(), combinacao::DEFAULT);
    // A favourite is on the home tab.
    menu.tecla(b'4');
    menu.com(|s| {
        let tab = s.menu.look.tab;
        let onde = rows(&tabs(s)[tab]).iter().position(|i| matches!(i, Item::Opt(o) if s.opts[*o].def.key == "upscaler_sharpening")).unwrap();
        s.menu.look.row[tab] = onde;
    });
    menu.tecla(b'F');
    menu.aperta(RESET_ALL);
    menu.com(|s| {
        let favorito: Vec<Item> = super::acoes::favoritos(s).into_iter().filter(|i| !super::acoes::e_mod(*i)).collect();
        assert_eq!(favorito.len(), 1, "{:?}", s.menu.note);
        let o = s.opts.iter().position(|o| o.def.key == "upscaler_sharpening").unwrap();
        menu_muda(s, o);
        assert!(s.opts[o].wanted.is_some());
        let casa = tabs(s);
        assert!(casa[0].sections.iter().any(|sec| sec.title == "favela.section.favorites" && sec.items == [Item::Opt(o)]));
    });
    // The tab goes back to its defaults on a yes.
    menu.com(|s| {
        let tab = s.menu.look.tab;
        s.menu.look.row[tab] = rows(&tabs(s)[tab]).len() - 1;
        assert_eq!(rows(&tabs(s)[tab]).last(), Some(&Item::Favela(Nosso::Padrao)));
    });
    menu.aperta(CONFIRM);
    menu.pinta("pergunta", [1920, 1080]);
    menu.aperta(CONFIRM);
    menu.com(|s| {
        let o = s.opts.iter().position(|o| o.def.key == "upscaler_sharpening").unwrap();
        assert_eq!(s.opts[o].wanted, None);
        assert!(!s.menu.look.ask_reset && s.menu.note.is_some());
    });
    menu.aperta(BACK);
    assert!(!f1::menu_open());
}

fn menu_muda(s: &mut State, o: usize) {
    menu::change(s, o, Some(1));
}

#[test]
fn a_pad_writes_the_search_with_letters_of_its_own() {
    use tequila_input::pad;
    let menu = Aberto::novo("letras", "pt-BR");
    menu.aperta(TOGGLE);
    menu.tecla(b'4');
    let antes = menu.aba();
    crate::panels::f1::from_pad(true);
    let botao = |bits: u32| {
        input_with_state(0, bits, &[]);
        input_with_state(0, 0, &[]);
    };
    let palavras = || menu.com(|s| s.menu.look.search.clone());
    botao(pad::LEFT_STICK);
    assert_eq!(menu.aba(), SEARCH);
    // "gua", from A: G is under it, U two rows on and two to the right, A by the first row.
    for act in [DOWN, CONFIRM, DOWN, DOWN, RIGHT, RIGHT, CONFIRM, UP, UP, UP, LEFT, LEFT, CONFIRM] {
        menu.aperta(act);
    }
    assert_eq!(palavras().as_deref(), Some("gua"));
    menu.com(|s| {
        let tabs = tabs(s);
        assert!(rows(&tabs[s.menu.look.tab]).iter().any(|i| label_of(s, *i) == "Água"));
        assert!(super::letras::escolhida(s) == Some(0));
    });
    menu.pinta("letras", [1920, 1080]);
    botao(pad::X);
    assert_eq!(palavras().as_deref(), Some("gu"));
    // Y goes to the results, where the arrows are the list's; the stick has the letters again and B is the way out.
    botao(pad::Y);
    menu.aperta(DOWN);
    menu.com(|s| assert_eq!((super::letras::escolhida(s), s.menu.look.row[s.menu.look.tab]), (None, 1)));
    botao(pad::LEFT_STICK);
    menu.com(|s| assert_eq!(super::letras::escolhida(s), Some(0)));
    botao(pad::B);
    assert_eq!((palavras(), menu.aba()), (None, antes));
    crate::panels::f1::from_pad(false);
}

#[test]
fn nothing_is_offered_that_nobody_answers_for() {
    let menu = Aberto::novo("promessas", "pt-BR");
    menu.com(|s| {
        let todos: Vec<Item> = tabs(s).iter().flat_map(rows).collect();
        assert!(!todos.iter().any(|i| matches!(i, Item::AddPlayer | Item::SwitchPlayer | Item::Folder(_))));
        assert!(todos.contains(&Item::ExportSave) && todos.contains(&Item::ImportSave) && todos.contains(&Item::ZipLogs));
    });
    // Without the launcher's file only our own section is begun, with what was chosen.
    let arquivo = menu.pasta.join("settings.ini");
    std::fs::remove_file(&arquivo).unwrap();
    assert_eq!(super::acoes::escreve(&menu.pasta.join("settings-nativo.ini"), "menu_chord", "ls+rs"), None);
    let texto = std::fs::read_to_string(&arquivo).unwrap();
    let linhas: Vec<&str> = texto.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    assert_eq!(linhas, ["[menu]", "menu_chord = ls+rs"]);
}

struct DaSessao(std::sync::Arc<std::sync::Mutex<Vec<(String, Option<usize>)>>>);

impl super::fora::Parte for DaSessao {
    fn linhas(&self) -> Vec<super::fora::Linha> {
        use super::fora::Linha;
        let sim_nao = || vec!["sim".to_owned(), "não".to_owned()];
        vec![
            Linha { chave: "voz".into(), aba: "menu.tab.controle", secao: "favela.section.sound", rotulo: "Voz".into(), sobre: "Lê.".into(), valores: sim_nao(), padrao: Some(0), ..Linha::default() },
            Linha { chave: "sair".into(), aba: "menu.tab.online", secao: "menu.tab.online", rotulo: "Sair".into(), valores: vec!["ir".into()], faz: true, ..Linha::default() },
        ]
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        self.0.lock().unwrap().push((chave.to_owned(), valor));
        Some("feito".to_owned())
    }
}

#[test]
fn another_part_of_the_program_has_its_rows_here() {
    let menu = Aberto::novo("fora", "pt-BR");
    let ditos = std::sync::Arc::default();
    super::fora::registra(Box::new(DaSessao(std::sync::Arc::clone(&ditos))));
    menu.aperta(TOGGLE);
    // (The online group is there with the session's rows, one before the first.)
    menu.aperta(super::acoes::GRUPO_ANTES);
    assert_eq!(menu.aba(), "menu.tab.online");
    menu.aperta(CONFIRM);
    menu.com(|s| assert_eq!(s.menu.note.as_deref(), Some("feito")));
    menu.pinta("online", [1920, 1080]);
    menu.com(|s| {
        let tab = tabs(s).iter().position(|t| t.name == "menu.tab.controle").unwrap();
        let onde = rows(&tabs(s)[tab]).iter().position(|i| *i == Item::Favela(Nosso::Fora(0))).unwrap();
        s.menu.look.tab = tab;
        s.menu.look.row.resize(tab + 1, 0);
        s.menu.look.row[tab] = onde;
    });
    menu.aperta(RIGHT);
    menu.aperta(RESET);
    assert_eq!(*ditos.lock().unwrap(), [("sair".to_owned(), None), ("voz".to_owned(), Some(1)), ("voz".to_owned(), Some(0))]);
    super::fora::esvazia();
}

#[test]
fn the_players_own_chord_is_recorded_from_the_pad() {
    use tequila_input::{favela_chord as combinacao, pad};
    let menu = Aberto::novo("grava", "pt-BR");
    menu.aperta(TOGGLE);
    menu.tecla(b'3');
    menu.na_linha(Item::Favela(Nosso::Gravar));
    menu.aperta(CONFIRM);
    let ouve = |botoes: u32, ms: u64| menu.com(|s| super::grava::ouve(s, botoes, &[], ms));
    // (Begun again, for a time of the test's own.)
    assert!(ouve(0, 0).is_some());
    menu.com(super::grava::comeca);
    // The A of the row, let go; then two buttons held together.
    assert_eq!(ouve(pad::A, 0), Some(false));
    ouve(0, 50);
    ouve(pad::LEFT_SHOULDER, 100);
    ouve(pad::LEFT_SHOULDER | pad::DOWN, 150);
    assert_eq!(ouve(pad::LEFT_SHOULDER | pad::DOWN, 900), Some(true));
    assert_eq!(combinacao::chord(), pad::LEFT_SHOULDER | pad::DOWN);
    assert!(std::fs::read_to_string(menu.pasta.join("settings.ini")).unwrap().contains("menu_chord = down+lb"));
    menu.com(|s| assert!(s.menu.note.as_deref().unwrap().contains("LB"), "{:?}", s.menu.note));
    assert_eq!(ouve(0, 1000), None);
    // Esc leaves it as it was, and so does closing the menu.
    menu.aperta(CONFIRM);
    menu.tecla(0x1B);
    assert!(f1::menu_open());
    assert_eq!((ouve(pad::A, 0), combinacao::chord()), (None, pad::LEFT_SHOULDER | pad::DOWN));
    menu.pinta("gravada", [1920, 1080]);
    combinacao::set(combinacao::DEFAULT, combinacao::DEFAULT_HOLD_MS);
}

/// A session whose players come and go.
struct Gente(std::sync::Arc<std::sync::Mutex<(Vec<&'static str>, Vec<String>)>>);

impl super::fora::Parte for Gente {
    fn linhas(&self) -> Vec<super::fora::Linha> {
        let linha = |nome: &&str| super::fora::Linha { chave: (*nome).into(), aba: "menu.tab.online", secao: "menu.tab.online", rotulo: (*nome).into(), valores: vec!["ir".into()], faz: true, ..Default::default() };
        self.0.lock().unwrap().0.iter().map(linha).collect()
    }

    fn escolhe(&self, chave: &str, _: Option<usize>) -> Option<String> {
        self.0.lock().unwrap().1.push(chave.to_owned());
        None
    }
}

#[test]
fn a_press_is_for_the_row_that_was_seen() {
    let menu = Aberto::novo("gente", "pt-BR");
    let gente = std::sync::Arc::new(std::sync::Mutex::new((vec!["ana", "bia", "caio", "sair"], Vec::new())));
    super::fora::registra(Box::new(Gente(std::sync::Arc::clone(&gente))));
    let agora = |quem: &[&'static str]| {
        gente.lock().unwrap().0 = quem.to_vec();
        super::fora::de_novo();
    };
    menu.aperta(TOGGLE);
    menu.aperta(super::acoes::GRUPO_ANTES);
    assert_eq!(menu.aba(), "menu.tab.online");
    menu.aperta(DOWN);
    menu.aperta(DOWN);
    // (The third of four.) The first leaves before the press: it is still the third one's.
    agora(&["bia", "caio", "sair"]);
    menu.aperta(CONFIRM);
    assert_eq!(gente.lock().unwrap().1, ["caio"]);
    // The one the cursor is on leaves: the press is nobody's, the next one is for what is seen then.
    agora(&["bia", "sair"]);
    menu.aperta(CONFIRM);
    assert_eq!(gente.lock().unwrap().1, ["caio"]);
    menu.aperta(CONFIRM);
    assert_eq!(gente.lock().unwrap().1, ["caio", "sair"]);
    // A click on a place whose row is another by now does nothing.
    agora(&["sair"]);
    menu.com(|s| click(s, dmenu::Hit::Row { row: 1, back: false, tag: false }));
    assert_eq!(gente.lock().unwrap().1.len(), 2);
    super::fora::esvazia();
}

#[test]
fn the_pads_own_rows_have_words_in_every_language() {
    use super::fora::Parte;
    let menu = Aberto::novo("sticks", "pt-BR");
    let parte = || super::controle::DoControle { ajustes: menu.pasta.join("settings-nativo.ini") };
    for lingua in textos::linguas() {
        i18n::set_language(Some(lingua));
        for l in parte().linhas() {
            assert!(l.rotulo != l.chave && l.sobre != l.chave, "{lingua}: {}", l.chave);
            assert!(!l.valores.iter().any(|v| v == "game" || v == "precise" && lingua != "en"), "{lingua}: {:?}", l.valores);
            assert_ne!(t(l.secao), l.secao, "{lingua}");
        }
    }
    i18n::set_language(Some("pt-BR"));
    super::fora::registra(Box::new(parte()));
    menu.aperta(TOGGLE);
    menu.com(|s| {
        let tab = tabs(s).iter().position(|t| t.name == "menu.tab.controle").unwrap();
        let onde = rows(&tabs(s)[tab]).iter().position(|i| *i == Item::Favela(Nosso::Fora(0))).unwrap();
        s.menu.look.tab = tab;
        s.menu.look.row.resize(tab + 1, 0);
        s.menu.look.row[tab] = onde;
    });
    menu.aperta(DOWN);
    menu.aperta(UP);
    menu.pinta("analogicos", [1920, 1080]);
    super::fora::esvazia();
}

#[test]
fn the_small_windows_rows_have_words_in_every_language_and_open_it_once() {
    use super::fora::Parte;
    let menu = Aberto::novo("janelinha", "pt-BR");
    let parte = || super::janela::DaJanela { ajustes: menu.pasta.join("settings-nativo.ini") };
    for lingua in textos::linguas() {
        i18n::set_language(Some(lingua));
        for l in parte().linhas() {
            assert!(l.rotulo != l.chave && l.sobre != l.chave && !l.sobre.contains("mods.window"), "{lingua}: {}", l.chave);
            assert!(!l.valores.iter().any(|v| v.contains("rb+") || v.contains("hold-") || v.contains("mods.") || v == "side"), "{lingua}: {:?}", l.valores);
            assert_ne!(t(l.secao), l.secao, "{lingua}");
        }
        for chave in ["mods.group.recent", "mods.group.favorites", "mods.window.title", "mods.window.search", "mods.window.none", "mods.window.all_off_again"] {
            assert_ne!(t(chave), chave, "{lingua}");
        }
        for fim in ["closes", "back", "clear", "use", "groups", "pin"] {
            let chave = format!("mods.window.hint.{fim}");
            assert_ne!(t(&chave), chave, "{lingua}");
        }
    }
    i18n::set_language(Some("pt-BR"));
    super::fora::registra(Box::new(parte()));
    menu.aperta(TOGGLE);
    menu.com(|s| {
        let tab = abas::inteiras(s).into_iter().find(|t| t.name == abas::MODS).unwrap();
        let da_janela = tab.sections.iter().find(|s| s.title == "mods.group.window").unwrap();
        assert!(da_janela.items.iter().filter(|i| matches!(i, Item::Favela(Nosso::Fora(_)))).count() == 8);
    });
    super::fora::esvazia();
    // The favourites are the menu's own.
    let i = crate::trainer::action_index("slow_motion").unwrap();
    use super::acoes::UmMod;
    assert_eq!(super::acoes::fixa_mod(UmMod::Lista(i)), Some(true));
    let de_inicio = super::acoes::mods_favoritos().len() - 1;
    assert!(de_inicio >= 8 && super::acoes::mods_favoritos().last() == Some(&UmMod::Lista(i)), "after those there at first");
    menu.com(|s| assert!(super::acoes::favoritos(s).contains(&Item::Trainer(i))));
    assert_eq!((super::acoes::fixa_mod(UmMod::Lista(i)), super::acoes::mods_favoritos().len()), (Some(false), de_inicio));
    // All of them taken away: none is one, and one kept is the only one.
    for um in super::acoes::mods_favoritos() {
        assert_eq!(super::acoes::fixa_mod(um), Some(false));
    }
    assert!(super::acoes::mods_favoritos().is_empty());
    assert_eq!((super::acoes::fixa_mod(UmMod::Lista(i)), super::acoes::mods_favoritos()), (Some(true), vec![UmMod::Lista(i)]));
    assert_eq!(super::acoes::fixa_mod(UmMod::Lista(i)), Some(false));
    crate::panels::janelinha::abre_depois_do_menu();
    assert!(crate::panels::janelinha::fecha_o_menu() && !crate::panels::janelinha::fecha_o_menu());
    assert!(crate::panels::janelinha::foi_pedida());
}

#[test]
fn the_groups_of_mods_open_and_close_by_their_names() {
    let menu = Aberto::novo("grupos", "pt-BR");
    menu.aperta(TOGGLE);
    menu.tecla(b'2');
    assert_eq!(menu.aba(), abas::MODS);
    let conta = || menu.com(|s| rows(&tabs(s)[s.menu.look.tab]).len());
    let titulo = |n: usize| {
        menu.com(|s| {
            let tab = s.menu.look.tab;
            let abas = tabs(s);
            let lista = rows(&abas[tab]);
            let onde = lista.iter().enumerate().filter(|(_, i)| matches!(i, Item::Favela(Nosso::Grupo(_)))).nth(n).unwrap().0;
            s.menu.look.row[tab] = onde;
            label_of(s, lista[onde])
        })
    };
    // The favourites are open and first, the others are their names alone.
    let nomes: Vec<String> = (0..5).map(titulo).collect();
    assert_eq!((nomes[0].as_str(), nomes[1].as_str()), ("Favoritos", "Jogador"));
    let fechados = conta();
    assert!(fechados < 30, "{fechados}");
    for (abre, fecha) in [(CONFIRM, CONFIRM), (RIGHT, LEFT)] {
        titulo(1);
        menu.aperta(abre);
        assert!(conta() > fechados + 10);
        menu.pinta("grupo-aberto", [1920, 1080]);
        menu.aperta(fecha);
        assert_eq!(conta(), fechados);
    }
    // A click does the same, and a mod of a closed group is found by the search.
    titulo(1);
    menu.com(|s| {
        let tab = s.menu.look.tab;
        let linha = view(s).picked;
        assert!(super::acoes::clique(s, dmenu::Hit::Row { row: linha, back: false, tag: false }));
        assert!(rows(&tabs(s)[tab]).len() > fechados);
        super::abas::abre_ou_fecha(s, "trainer.section.player");
        s.menu.look.search = Some("superforça".to_owned());
        assert_eq!(rows(tabs(s).last().unwrap()).len(), 1);
        s.menu.look.search = None;
    });
}

/// The rows only this menu has: "everything back" is for them too, they can be kept among the favourites, and are among those changed.
#[test]
fn the_rows_of_other_parts_go_back_and_are_kept_like_the_others() {
    use tequila_input::favela_chord as combinacao;
    let menu = Aberto::novo("tudo", "pt-BR");
    super::fora::registra(Box::new(super::controle::DoControle { ajustes: menu.pasta.join("settings-nativo.ini") }));
    let zona = Nosso::Fora(super::fora::a_opcao("pad_dead_left").unwrap());
    let contador = Nosso::Ajuste("overlay_mode");
    assert_ne!(combinacao::chord(), combinacao::DEFAULT);
    menu.com(|s| {
        for linha in [zona, contador] {
            let (n, _) = super::acoes::valores(linha).unwrap();
            super::acoes::poe(s, linha, n - 1);
            assert_eq!(super::acoes::valores(linha), Some((n, n - 1)), "{:?}", s.menu.note);
        }
        super::acoes::tudo_ao_padrao(s);
        assert_eq!([zona, contador].map(|l| super::acoes::valores(l).unwrap().1), [0, 0]);
    });
    assert_eq!((combinacao::chord(), combinacao::hold_ms()), (combinacao::DEFAULT, combinacao::DEFAULT_HOLD_MS));
    let todas = [zona, contador, Nosso::Combinacao].map(Item::Favela);
    menu.com(|s| {
        todas.into_iter().for_each(|i| super::acoes::fixa(s, i));
        assert!(todas.iter().all(|i| super::acoes::favoritos(s).contains(i) && !super::acoes::e_mod(*i)), "none of them is a mod");
    });
    menu.com(|s| {
        todas.into_iter().for_each(|i| super::acoes::fixa(s, i));
        assert!(super::acoes::favoritos(s).into_iter().all(super::acoes::e_mod));
        todas.into_iter().for_each(note_recent);
        let casa = tabs(s);
        let mudados = casa[0].sections.iter().find(|s| s.title == "favela.section.changed").unwrap();
        assert!(todas.iter().all(|i| mudados.items.contains(i)));
    });
    super::fora::esvazia();
}

#[test]
fn it_is_painted_at_every_size_and_its_parts_answer_a_click() {
    let menu = Aberto::novo("pinta", "pt-BR");
    menu.aperta(TOGGLE);
    for tamanho in [[1280, 720], [1280, 800], [1920, 1080], [2560, 1440], [3440, 1440], [3840, 2160]] {
        menu.pinta(&format!("inicio-{}x{}", tamanho[0], tamanho[1]), tamanho);
    }
    for n in 1..menu.com(|s| tabs(s).len()) {
        menu.aperta(NEXT_PAGE);
        let aba = menu.aba();
        menu.pinta(&format!("{n:02}-{}", aba.trim_start_matches("menu.tab.")), [1920, 1080]);
    }
    // In the middle of the picked row of the list there is a row, and in the column a tab.
    // (Where they are on a picture of 1920x1080: the menu stands in its middle.)
    menu.pinta("fim", [1920, 1080]);
    let em = |x: u32, y: u32| dmenu::hit_at((x, y));
    assert!(matches!(em(620, 242), Some(dmenu::Hit::Row { back: false, tag: false, .. })), "{:?}", em(620, 242));
    assert!(matches!(em(350, 209), Some(dmenu::Hit::Tab(_))));
    // Under the home tab is the way into the search.
    menu.tecla(b'1');
    menu.pinta("fim-inicio", [1920, 1080]);
    assert!(matches!(em(350, 259), Some(dmenu::Hit::Search)), "{:?}", em(350, 259));
    // A value list over the rows takes the clicks.
    menu.tecla(b'4');
    menu.aperta(CONFIRM);
    menu.com(|s| assert!(s.menu.look.choosing.is_some()));
    menu.pinta("escolha", [1920, 1080]);
    menu.com(|s| {
        click(s, dmenu::Hit::Entry(1));
        assert!(s.menu.look.choosing.is_none());
        let o = s.opts.iter().position(|o| o.def.key == "upscaler").unwrap();
        assert_eq!(s.opts[o].wanted, Some(0));
        click(s, dmenu::Hit::Tab(0));
    });
    // With a pad in hand its buttons are at the foot.
    crate::panels::f1::from_pad(true);
    menu.aperta(DOWN);
    menu.aperta(super::acoes::GRUPO_DEPOIS);
    menu.pinta("controle", [1920, 1080]);
    crate::panels::f1::from_pad(false);
}

/// The mods of people and vehicles: words for every row, value and result, their place in the menu, and a row that has a list is stepped with
/// the arrows and done with Enter.
#[test]
fn the_people_and_the_cars_are_picked_and_asked_for() {
    let menu = Aberto::novo("gente-e-carros", "pt-BR");
    for lingua in textos::linguas() {
        i18n::set_language(Some(lingua));
        for l in crate::funcoes::mods_gente::para_o_menu(&menu.pasta).linhas() {
            assert!(!l.rotulo.starts_with("mods.") && !l.sobre.starts_with("mods.") && t(l.secao) != l.secao, "{lingua}: {}", l.chave);
            assert!(!l.valores.iter().any(|v| v.starts_with("mods.") || v.is_empty()), "{lingua}: {:?}", l.valores);
        }
    }
    i18n::set_language(Some("pt-BR"));
    // Everything it may say of a deed has words.
    for fonte in [
        include_str!("../../../funcoes/mods_gente/mod.rs"),
        include_str!("../../../funcoes/mods_gente/sitios.rs"),
        include_str!("../../../funcoes/mods_gente/fabrica.rs"),
        include_str!("../../../funcoes/mods_gente/gerar.rs"),
        include_str!("../../../funcoes/mods_gente/virar.rs"),
        include_str!("../../../funcoes/mods_gente/efeitos.rs"),
    ] {
        for chave in fonte.split('"').filter(|p| p.starts_with("mods.result.")) {
            assert_ne!(t(chave), chave);
        }
    }
    super::fora::registra(crate::funcoes::mods_gente::para_o_menu(&menu.pasta));
    menu.aperta(TOGGLE);
    menu.com(abas::abre_tudo);
    let vai = |rotulo: &str| {
        menu.com(|s| {
            let abas = tabs(s);
            let (tab, onde) = abas.iter().enumerate().find_map(|(n, aba)| rows(aba).iter().position(|i| matches!(i, Item::Favela(q @ Nosso::Fora(_)) if super::acoes::rotulo(*q) == rotulo)).map(|r| (n, r))).unwrap();
            s.menu.look.tab = tab;
            s.menu.look.row.resize(abas.len().max(tab + 1), 0);
            s.menu.look.row[tab] = onde;
            abas[tab].name
        })
    };
    let valor = || {
        menu.com(|s| {
            let abas = tabs(s);
            let Item::Favela(q) = rows(&abas[s.menu.look.tab])[s.menu.look.row[s.menu.look.tab]] else { panic!() };
            match super::acoes::linha(q) {
                Line::Row { value, .. } => value,
                _ => panic!(),
            }
        })
    };
    assert_eq!(vai("Gerar pessoa ou animal"), abas::EXTREMOS);
    let primeiro = valor();
    menu.aperta(RIGHT);
    assert_ne!(valor(), primeiro);
    menu.aperta(LEFT);
    assert_eq!(valor(), primeiro);
    assert!(crate::funcoes::mods_gente::pedidos_do_teste().is_empty(), "only picked");
    menu.aperta(CONFIRM);
    assert_eq!(crate::funcoes::mods_gente::pedidos_do_teste().len(), 1);
    menu.com(|s| assert!(s.menu.note.as_deref().is_some_and(|n| n.contains("Gerar pessoa ou animal")) && s.menu.look.choosing.is_none()));
    menu.pinta("mods-gente", [1920, 1080]);
    // The kind above changes the list under it.
    vai("Tipo");
    menu.aperta(RIGHT);
    vai("Gerar pessoa ou animal");
    assert_ne!(valor(), primeiro);
    assert_eq!(vai("Corrida rápida"), abas::MODS);
    menu.aperta(CONFIRM);
    assert_eq!(valor(), t("menu.choice.on"));
    assert_eq!(crate::funcoes::mods_gente::pedidos_do_teste().len(), 1);
    // H on the keyboard and Y on the pad ask for a shortcut there, as on the trainer's rows: nothing is said of starting the game again.
    let atalho = crate::trainer::hotkey_index("fast_run");
    let ouve = |s: &mut State| {
        assert_eq!(s.menu.look.capture.as_ref().map(|c| c.option), atalho);
        assert!(s.menu.note.as_deref().is_some_and(|n| n.contains("Corrida rápida")), "{:?}", s.menu.note);
        stop_capture(s, String::new());
    };
    assert!(atalho.is_some());
    menu.tecla(b'H');
    menu.com(ouve);
    menu.com(|s| {
        s.menu.look.pad = true;
        assert!(super::acoes::antes(s, RESET_ALL));
    });
    menu.com(ouve);
    menu.com(|s| s.menu.look.pad = false);
    // One of them is kept among the favourites, also while the game is not there to have it.
    use super::acoes::{UmMod, fixa_mod, mods_favoritos};
    let corrida = super::fora::o_mod("fast_run").unwrap();
    assert_eq!((fixa_mod(UmMod::Fora(corrida)), mods_favoritos().last()), (Some(true), Some(&UmMod::Fora(corrida))));
    assert!(std::fs::read_to_string(menu.pasta.join("menu_style.ini")).unwrap().contains("gente.fast_run"));
    assert!(fixa_mod(UmMod::Fora(corrida)) == Some(false) && !mods_favoritos().contains(&UmMod::Fora(corrida)));
    // The trainer's own row turns these off too.
    crate::funcoes::mods_gente::desliga_tudo();
    super::fora::de_novo();
    assert_eq!(valor(), t("menu.choice.off"));
    let _ = crate::funcoes::mods_gente::pedidos_do_teste();
    assert!(menu.pasta.join("mods-gente.ini").is_file());
    super::fora::esvazia();
}

/// Pictures of the menu in every tab, with a picture beside a row, a list of values, the search, a question, and with a pad's buttons.
#[test]
fn retrato_do_menu() {
    use crate::panels::retratos::{TELAS, grava};
    for lingua in ["pt-BR", "en"] {
        let menu = Aberto::novo(&format!("retrato-{lingua}"), lingua);
        super::arte::prepara();
        let ajustes = menu.pasta.join("settings-nativo.ini");
        super::fora::registra(Box::new(super::desenho::DoDesenho));
        super::fora::registra(Box::new(super::controle::DoControle { ajustes: ajustes.clone() }));
        super::fora::registra(Box::new(super::leitura::DaLeitura { ajustes: ajustes.clone() }));
        super::fora::registra(crate::funcoes::mods_gente::para_o_menu(&ajustes));
        super::fora::registra(Box::new(super::entradas::Entradas { ajustes: ajustes.clone() }));
        super::fora::registra(Box::new(super::janela::DaJanela { ajustes: ajustes.clone() }));
        super::fora::registra(Box::new(super::aparencia::DaAparencia { ajustes }));
        let pinta = |nome: &str, tamanho: [u32; 2]| {
            let (w, h) = (tamanho[0], tamanho[1]);
            overlay::painted((w, h)).expect("the menu can be painted");
            if crate::panels::retratos::pasta().is_some() {
                // (Its pictures are read on a thread of their own.)
                std::thread::sleep(std::time::Duration::from_millis(500));
                overlay::de_novo();
            }
            grava(&format!("f10-{nome}-{lingua}"), tamanho, &[&overlay::painted((w, h)).unwrap()]);
        };
        let vai = |aba: &str, qual: &dyn Fn(&State, Item) -> bool| {
            menu.com(|s| {
                let abas = tabs(s);
                let tab = abas.iter().position(|t| t.name == aba).unwrap();
                s.menu.look.tab = tab;
                s.menu.look.row.resize(abas.len().max(tab + 1), 0);
                let onde = rows(&abas[tab]).iter().position(|i| qual(s, *i)).unwrap_or(0);
                s.menu.look.row[tab] = onde;
            });
            // (Seen where the keys would have left it.)
            menu.aperta(DOWN);
            menu.aperta(UP);
        };
        let opcao = |chave: &'static str| move |s: &State, i: Item| matches!(i, Item::Opt(o) if s.opts[o].def.key == chave);
        menu.aperta(TOGGLE);
        TELAS.into_iter().for_each(|t| pinta("inicio", t));
        for n in 1..menu.com(|s| tabs(s).len()) {
            menu.aperta(NEXT_PAGE);
            pinta(&format!("aba-{n:02}-{}", menu.aba().trim_start_matches("menu.tab.").replace('_', "-")), TELAS[0]);
        }
        vai("menu.tab.nvidia", &opcao("upscaler_mode"));
        TELAS.into_iter().for_each(|t| pinta("foto", t));
        menu.aperta(CONFIRM);
        TELAS.into_iter().for_each(|t| pinta("escolha", t));
        menu.aperta(BACK);
        vai("menu.tab.light", &opcao("global_illumination"));
        pinta("foto-luz", TELAS[0]);
        vai("menu.tab.my_pad", &|_, i| i == Item::PadBind(0));
        TELAS.into_iter().for_each(|t| pinta("meu-controle", t));
        vai("menu.tab.my_pad", &|_, _| true);
        for nome in ["carro", "aviao"] {
            menu.aperta(DOWN);
            menu.aperta(RIGHT);
            menu.aperta(UP);
            pinta(&format!("meu-controle-{nome}"), TELAS[0]);
        }
        for modelo in ["elite", "dualsense", "edge", "ds4", "outro"] {
            menu.aperta(RIGHT);
            pinta(&format!("meu-controle-{modelo}"), TELAS[0]);
        }
        [RESET, DOWN, RESET, UP].into_iter().for_each(|o| menu.aperta(o));
        vai("menu.tab.shortcuts", &|_, i| matches!(i, Item::Bind(_)));
        pinta("tecla", TELAS[0]);
        menu.tecla(b'4');
        menu.tecla(super::busca::TECLA);
        pinta("busca-vazia", TELAS[0]);
        for vk in b"DLSS" {
            menu.tecla(*vk);
        }
        pinta("busca", TELAS[0]);
        menu.tecla(0x1B);
        vai("menu.tab.nvidia", &opcao("upscaler_sharpening"));
        menu.aperta(RIGHT);
        pinta("mudou", TELAS[0]);
        vai("menu.tab.nvidia", &|_, i| i == Item::Favela(Nosso::Padrao));
        menu.aperta(CONFIRM);
        TELAS.into_iter().for_each(|t| pinta("pergunta", t));
        menu.aperta(BACK);
        crate::panels::f1::from_pad(true);
        vai("menu.tab.mods", &|_, _| true);
        menu.aperta(DOWN);
        TELAS.into_iter().for_each(|t| pinta("com-controle", t));
        crate::panels::f1::from_pad(false);
        super::fora::esvazia();
    }
}

// ---------------------------------------------------------------- "Meu controle", the rows that change the buttons

use super::troca::{self, Linha};
use tequila_input::favela_mapa::{self as mapa, Mapa};

const TECLAS: &str = "\u{FEFF}# As minhas teclas\r\n\r\nMoveUp = W\r\nNaoSei = Q\r\n\r\n[pad]\r\n# do meu jeito\r\nX = Y   # troquei\r\nY = X\r\nBarco.A = B\r\n";

fn botao(nome: &str) -> usize {
    mapa::BOTOES.iter().position(|b| *b == nome).unwrap()
}

impl Aberto {
    /// Open at the pad's tab, on foot, with this in the file of the keys.
    fn no_controle(nome: &str, lingua: &str, texto: Option<&[u8]>) -> Self {
        let menu = Self::novo(nome, lingua);
        if let Some(texto) = texto {
            std::fs::write(menu.das_teclas(), texto).unwrap();
        }
        menu.lugar(0);
        menu.aperta(TOGGLE);
        menu.tecla(b'3');
        assert_eq!(menu.aba(), "menu.tab.my_pad");
        menu
    }

    fn das_teclas(&self) -> PathBuf {
        self.pasta.join("bindings.ini")
    }

    fn escrito(&self) -> Vec<u8> {
        std::fs::read(self.das_teclas()).unwrap_or_default()
    }

    fn mapa(&self) -> Mapa {
        Mapa::le(std::str::from_utf8(&self.escrito()).unwrap())
    }

    fn lugar(&self, n: usize) {
        super::fora::Parte::escolhe(&super::desenho::DoDesenho, "my_pad.seat", Some(n));
    }

    fn linha_da_troca(&self, linha: Linha) {
        self.na_linha(Item::Favela(Nosso::Troca(linha)));
    }

    /// The row's list opened and the `n`th of it taken.
    fn escolhe_da_lista(&self, linha: Linha, n: usize) {
        self.linha_da_troca(linha);
        self.aperta(CONFIRM);
        self.da_lista(n);
    }

    fn da_lista(&self, n: usize) {
        self.com(|s| *s.menu.look.choosing.as_mut().expect("the list is open") = n);
        self.aperta(CONFIRM);
    }

    fn nota(&self) -> String {
        self.com(|s| s.menu.note.clone().unwrap_or_default())
    }

    fn faz(&self, linha: Linha) {
        self.linha_da_troca(linha);
        self.aperta(CONFIRM);
    }
}

#[test]
fn a_ready_made_map_is_written_and_undone_to_the_same_bytes() {
    let menu = Aberto::no_controle("pronto", "pt-BR", Some(TECLAS.as_bytes()));
    for (n, nome) in mapa::PRONTOS.iter().enumerate() {
        menu.escolhe_da_lista(Linha::Pronto, n);
        assert_eq!(menu.mapa().qual_pronto(), Some(n), "{nome}: {}", menu.nota());
        assert_eq!(menu.nota(), t(&format!("my_pad.ready.{nome}.about")));
        let escrito = String::from_utf8(menu.escrito()).unwrap();
        for fica in ["\u{FEFF}# As minhas teclas\r\n", "NaoSei = Q\r\n", "# do meu jeito\r\n", "Barco.A = B\r\n", "# troquei"] {
            assert!(escrito.contains(fica), "{fica}: {escrito}");
        }
    }
    // One by one, back to what there was, and no further.
    for _ in mapa::PRONTOS {
        menu.faz(Linha::Desfaz);
        assert_eq!(menu.nota(), t("my_pad.undone"));
    }
    assert_eq!(menu.escrito(), TECLAS.as_bytes());
    menu.faz(Linha::Desfaz);
    assert_eq!((menu.nota().as_str(), menu.escrito()), (t("my_pad.undo.nothing"), TECLAS.as_bytes().to_vec()));
    // Back out of the list changes nothing.
    menu.linha_da_troca(Linha::Pronto);
    menu.aperta(RIGHT);
    menu.aperta(DOWN);
    menu.aperta(BACK);
    assert_eq!(menu.escrito(), TECLAS.as_bytes());
    assert!(f1::menu_open());
    // The tab's own "back to default" has them too, and that is undone as well.
    menu.na_linha(Item::Favela(Nosso::Padrao));
    menu.aperta(CONFIRM);
    menu.aperta(CONFIRM);
    assert_eq!(menu.mapa().qual_pronto(), Some(0));
    menu.faz(Linha::Desfaz);
    assert_eq!(menu.escrito(), TECLAS.as_bytes());
}

#[test]
fn without_a_file_one_is_begun_with_every_key_and_undoing_takes_it_away() {
    let menu = Aberto::no_controle("sem-arquivo", "pt-BR", None);
    menu.escolhe_da_lista(Linha::Pronto, 1);
    let escrito = String::from_utf8(menu.escrito()).unwrap();
    assert!(escrito.starts_with(mapa::NOVO) && menu.mapa().qual_pronto() == Some(1));
    menu.faz(Linha::Desfaz);
    assert!(!menu.das_teclas().exists(), "{}", menu.nota());
}

#[test]
fn two_buttons_change_over_in_the_seat_shown_alone() {
    let menu = Aberto::no_controle("dois", "pt-BR", None);
    let (a, b, rt, menu_) = (botao("A"), botao("B"), botao("RT"), botao("Menu"));
    // From the list, a button that does something already: it is asked first.
    menu.lugar(1);
    menu.linha_da_troca(Linha::Botao);
    menu.aperta(RIGHT);
    menu.escolhe_da_lista(Linha::Faz, rt);
    assert!(menu.nota().contains(t("my_pad.a.car.rt")) && menu.escrito().is_empty(), "{}", menu.nota());
    // Left without an answer nothing is done, and nothing is asked any more.
    menu.aperta(BACK);
    assert_eq!((menu.escrito().len(), menu.nota().as_str()), (0, ""));
    menu.escolhe_da_lista(Linha::Faz, rt);
    menu.da_lista(2);
    assert!(menu.escrito().is_empty());
    menu.escolhe_da_lista(Linha::Faz, rt);
    menu.da_lista(0);
    let agora = menu.mapa();
    assert_eq!((agora.faz(1, b), agora.faz(1, rt), agora.faz(0, b), agora.faz(2, rt)), (vec![rt], vec![b], vec![b], vec![rt]));
    // Both do it.
    menu.lugar(0);
    menu.com(|s| troca::escolhe(s, botao("X")));
    menu.da_lista(botao("Y"));
    menu.da_lista(1);
    let agora = menu.mapa();
    assert_eq!((agora.faz(0, botao("X")), agora.faz(0, botao("Y")), agora.faz(0, a)), (vec![botao("Y")], vec![botao("Y")], vec![a]));
    // What pauses is not given away.
    let era = menu.escrito();
    menu.com(|s| troca::escolhe(s, menu_));
    menu.da_lista(a);
    menu.da_lista(1);
    assert!(menu.nota().contains(t("my_pad.a.foot.menu")) && menu.escrito() == era, "{}", menu.nota());
    // One button back, then the seats.
    menu.com(|s| troca::escolhe(s, botao("X")));
    menu.aperta(BACK);
    menu.faz(Linha::VoltaBotao);
    assert_eq!(menu.mapa().faz(0, botao("X")), [botao("X")]);
    menu.lugar(1);
    menu.faz(Linha::VoltaLugar);
    assert_eq!((menu.mapa().qual_pronto(), menu.nota().as_str()), (Some(0), t("my_pad.restored")));
    menu.faz(Linha::VoltaLugar);
    assert_eq!(menu.nota(), t("my_pad.already"));
    menu.lugar(0);
}

#[test]
fn a_button_is_named_by_the_setting_the_game_has() {
    use tequila_input::OnFoot;
    let menu = Aberto::no_controle("nomes-dos-botoes", "pt-BR", None);
    let nomes = |lugar: usize| ["A", "B", "X", "LS"].map(|b| troca::no_jogo(lugar, botao(b)));
    let no_carro = nomes(1);
    for (qual, quer) in [
        (OnFoot::Unread, [Some("Confirmar"), Some("Cancelar"), None, None]),
        (OnFoot::Other, [Some("Confirmar"), Some("Cancelar"), None, None]),
        (OnFoot::Standard, [Some("Pular e confirmar"), Some("Agachar e cancelar"), Some("Bater e recarregar"), Some("Correr")]),
        (OnFoot::Classic, [Some("Correr e confirmar"), Some("Recarregar e cancelar"), Some("Pular"), Some("Agachar")]),
    ] {
        troca::A_PE_NO_TESTE.set(qual);
        assert_eq!((nomes(0), nomes(1)), (quer, no_carro), "{qual:?}");
        // The drawing says the same, and never nothing.
        let mapa = troca::do_desenho();
        assert_eq!(troca::da_peca(mapa.as_ref(), "X").unwrap(), quer[2].map_or_else(|| i18n::format("my_pad.original", &[&super::desenho::nome_da_peca("X").unwrap()]), str::to_owned));
    }
    drop(menu);
    // The keys' own rows, in every language: by what they do while the engine finds the button, else by the button.
    let _menu = Aberto::novo("nomes-das-teclas", "pt-BR");
    for lingua in textos::linguas() {
        i18n::set_language(Some(lingua));
        for linha in ["sprint", "reload", "jump", "crouch"] {
            let chave = format!("look.bind.{linha}");
            let diz = |acao: bool| {
                textos::PELA_ACAO.set(Some(acao));
                t(&chave)
            };
            let (acao, tecla) = (diz(true), diz(false));
            assert!(tecla.contains('(') && !acao.contains('(') && acao != chave, "{lingua}: {acao}, {tecla}");
        }
    }
    textos::PELA_ACAO.set(None);
}

#[test]
fn the_sticks_change_over_in_the_seat_shown() {
    let menu = Aberto::no_controle("analogicos", "pt-BR", Some(TECLAS.as_bytes()));
    menu.lugar(2);
    menu.faz(Linha::Analogicos);
    let agora = menu.mapa();
    assert_eq!([0, 1, 2].map(|l| agora.trocados(l)), [false, false, true]);
    menu.lugar(0);
    menu.faz(Linha::Analogicos);
    assert!([0, 1, 2].iter().all(|l| menu.mapa().trocados(*l)));
    menu.aperta(RESET);
    assert!(!menu.mapa().trocados(0));
    for _ in 0..3 {
        menu.faz(Linha::Desfaz);
    }
    assert_eq!(menu.escrito(), TECLAS.as_bytes());
}

#[test]
fn a_file_that_cannot_be_read_or_written_is_left_and_that_is_said() {
    // (Not UTF-8: written back it would be another file.)
    let ruim = b"MoveUp = W\r\n# n\xE3o\r\n[pad]\r\nA = B\r\n";
    let menu = Aberto::no_controle("ilegivel", "pt-BR", Some(ruim));
    for linha in troca::DO_CONTROLE.into_iter().filter(|l| *l != Linha::Botao && *l != Linha::Aperta) {
        menu.faz(linha);
        assert_eq!(menu.nota(), t("my_pad.unread"), "{linha:?}");
        assert!(menu.com(|s| s.menu.look.choosing.is_none()));
        menu.aperta(RESET);
        assert_eq!(menu.escrito(), ruim);
    }
    menu.na_linha(Item::Favela(Nosso::Padrao));
    menu.aperta(CONFIRM);
    menu.aperta(CONFIRM);
    assert_eq!((menu.nota().as_str(), menu.escrito()), (t("my_pad.unread"), ruim.to_vec()));
    // One that is not to be written.
    std::fs::write(menu.das_teclas(), TECLAS).unwrap();
    let so_leitura = |sim: bool| {
        let mut permissoes = std::fs::metadata(menu.das_teclas()).unwrap().permissions();
        permissoes.set_readonly(sim);
        std::fs::set_permissions(menu.das_teclas(), permissoes).unwrap();
    };
    so_leitura(true);
    menu.escolhe_da_lista(Linha::Pronto, 1);
    let (nota, escrito) = (menu.nota(), menu.escrito());
    so_leitura(false);
    assert!(nota.starts_with(t("my_pad.unsaved").trim_end_matches("{0}")) && escrito == TECLAS.as_bytes(), "{nota}");
    assert_eq!(std::fs::read_dir(&menu.pasta).unwrap().filter(|f| f.as_ref().unwrap().file_name().to_string_lossy().starts_with("bindings")).count(), 1);
}

#[test]
fn what_another_program_wrote_is_not_undone_and_the_keys_are() {
    let menu = Aberto::no_controle("outro", "pt-BR", Some(TECLAS.as_bytes()));
    menu.escolhe_da_lista(Linha::Pronto, 1);
    let outro = format!("{}\r\nLB = RB\r\n", TECLAS);
    std::fs::write(menu.das_teclas(), &outro).unwrap();
    menu.faz(Linha::Desfaz);
    assert_eq!((menu.nota().as_str(), menu.escrito()), (t("my_pad.undo.nothing"), outro.clone().into_bytes()));
    // A change of the keys, in the same file, is undone from the keys' tab.
    let teclas = outro.replace("MoveUp = W", "MoveUp = Up");
    troca::com_as_teclas(|| std::fs::write(menu.das_teclas(), &teclas)).unwrap();
    menu.com(|s| s.menu.look.tab = tabs(s).iter().position(|t| t.name == "menu.tab.shortcuts").unwrap());
    menu.faz(Linha::DesfazTeclas);
    assert_eq!((menu.nota().as_str(), menu.escrito()), (t("my_pad.undone"), outro.into_bytes()));
}

#[test]
fn a_button_is_chosen_by_pressing_it_or_on_the_drawing() {
    use std::time::Duration;
    let menu = Aberto::no_controle("aperta", "pt-BR", None);
    let bit = |chave: &str| bindings::BUTTONS.iter().find(|b| b.key == chave).unwrap().bit;
    let ouve = |botoes: u32, ms: u64| menu.com(|s| troca::ouve(s, botoes, &[], Duration::from_millis(ms)));
    let escolhido = || troca::acesa(Linha::Faz).unwrap();
    assert_eq!(ouve(0, 0), None);
    menu.faz(Linha::Aperta);
    assert_eq!(menu.nota(), t("my_pad.press_button.now"));
    // (Begun again, with the A still held.) The A that began it does not count; the next one does, let go.
    menu.com(troca::comeca);
    assert_eq!((ouve(bit("a"), 10), ouve(0, 20), ouve(bit("lt"), 30), escolhido()), (Some(false), Some(false), Some(false), "A"));
    assert_eq!((ouve(0, 40), escolhido()), (Some(true), "LT"));
    // What it may do is open, on what it does; nothing was written.
    assert_eq!(menu.com(|s| s.menu.look.choosing), Some(botao("LT")));
    assert!(menu.escrito().is_empty());
    menu.aperta(BACK);
    // Two together, one that cannot be changed, Esc, and nothing at all.
    let depois = |passos: &[(u32, u64)]| {
        menu.faz(Linha::Aperta);
        passos.iter().for_each(|(botoes, ms)| _ = ouve(*botoes, *ms));
        (menu.nota(), ouve(0, 9000).is_none(), escolhido())
    };
    assert_eq!(depois(&[(0, 1), (bit("a") | bit("b"), 2)]), (t("my_pad.cancelled").to_owned(), true, "LT"));
    assert_eq!(depois(&[(0, 1), (bit("guide"), 2), (0, 3)]), (t("my_pad.not_one").to_owned(), true, "LT"));
    assert_eq!(depois(&[(0, 1), (0, 8000)]), (t("my_pad.not_heard").to_owned(), true, "LT"));
    menu.faz(Linha::Aperta);
    menu.tecla(0x1B);
    assert!(f1::menu_open());
    assert_eq!((menu.nota().as_str(), ouve(0, 1)), (t("my_pad.cancelled"), None));
    // The menu closed: nothing is waited for.
    menu.faz(Linha::Aperta);
    troca::para();
    assert_eq!(ouve(0, 1), None);
    // A click on the drawing.
    menu.com(|s| assert!(super::acoes::clique(s, dmenu::Hit::Row { row: troca::DO_DESENHO + botao("RB"), back: false, tag: false })));
    assert_eq!((escolhido(), menu.com(|s| s.menu.look.choosing)), ("RB", Some(botao("RB"))));
    // Beside the list it only closes.
    menu.com(|s| super::acoes::clique(s, dmenu::Hit::OffMenu));
    assert_eq!(menu.com(|s| s.menu.look.choosing), None);
}

/// "Meu controle" with its rows, their lists, the question, a press waited for and what is said after.
#[test]
fn retrato_da_troca_dos_botoes() {
    use crate::panels::retratos::{TELAS, grava};
    for lingua in ["pt-BR", "en"] {
        let menu = Aberto::no_controle(&format!("troca-{lingua}"), lingua, Some(mapa::NOVO.as_bytes()));
        super::arte::prepara();
        super::fora::registra(Box::new(super::desenho::DoDesenho));
        // (The rows that came with it are seen before one is picked.)
        menu.aperta(DOWN);
        let pinta = |nome: &str| {
            // (Seen where the keys would have left it.)
            if menu.com(|s| s.menu.look.choosing.is_none()) {
                let nota = menu.nota();
                menu.aperta(DOWN);
                menu.aperta(UP);
                menu.com(|s| s.menu.note = Some(nota).filter(|n| !n.is_empty()));
            }
            menu.com(|s| {
                let v = view(s);
                super::pintura::mostra(s, v);
            });
            for tamanho in TELAS {
                overlay::painted((tamanho[0], tamanho[1])).expect("the menu can be painted");
                grava(&format!("troca-{nome}-{lingua}"), tamanho, &[&overlay::painted((tamanho[0], tamanho[1])).unwrap()]);
            }
        };
        menu.linha_da_troca(Linha::Pronto);
        pinta("1-prontos");
        menu.aperta(CONFIRM);
        pinta("2-prontos-lista");
        menu.da_lista(1);
        pinta("3-canhoto");
        menu.faz(Linha::Desfaz);
        pinta("4-desfeito");
        menu.com(|s| troca::escolhe(s, botao("LT")));
        pinta("5-o-que-faz");
        menu.da_lista(botao("RT"));
        pinta("6-pergunta");
        menu.da_lista(0);
        pinta("7-trocado");
        menu.linha_da_troca(Linha::Aperta);
        menu.aperta(CONFIRM);
        pinta("8-esperando");
        troca::para();
        for (n, nome) in [(1, "9-carro"), (2, "10-aviao")] {
            menu.lugar(n);
            menu.com(|s| troca::escolhe(s, botao("A")));
            menu.aperta(BACK);
            pinta(nome);
        }
        menu.linha_da_troca(Linha::VoltaLugar);
        pinta("11-voltar");
        std::fs::write(menu.das_teclas(), b"A = \xE7").unwrap();
        menu.faz(Linha::Pronto);
        pinta("12-ilegivel");
        menu.com(|s| s.menu.look.tab = tabs(s).iter().position(|t| t.name == "menu.tab.shortcuts").unwrap());
        std::fs::write(menu.das_teclas(), mapa::NOVO).unwrap();
        menu.na_linha(Item::Profile);
        menu.aperta(CONFIRM);
        pinta("13-teclas-lista");
        menu.aperta(BACK);
        menu.linha_da_troca(Linha::DesfazTeclas);
        pinta("14-teclas-desfazer");
        menu.lugar(0);
        super::fora::esvazia();
    }
}
