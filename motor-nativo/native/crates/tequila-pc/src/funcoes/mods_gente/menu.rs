//! The rows of these mods in the menu of F10, in the order the FAVELA always had them. A row with a list and something to do is stepped with left
//! and right and done with Enter. What was picked (never what was on) is kept in `mods-gente.ini` beside the settings.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use larp_core::i18n;

use super::efeitos::{CAPS, DAMAGE, POWERS, SIZES};
use super::{Pedido, lista, pessoas, veiculos};
use crate::panels::f1::linhas_de_fora::{Linha, Parte};

const EXTREMOS: &str = "menu.tab.extreme";
const MODS: &str = "menu.tab.mods";
const GENTE: &str = "favela.section.people";
const CARROS: &str = "favela.section.cars";
/// How long the last result is said.
const DIZ_POR: Duration = Duration::from_secs(30);

/// Each row: what it is known by, its tab, its heading.
const LINHAS: [(&str, &str, &str); 17] = [
    ("ped_class", EXTREMOS, GENTE),
    ("become", EXTREMOS, GENTE),
    ("become_original", EXTREMOS, GENTE),
    ("spawn_ped", EXTREMOS, GENTE),
    ("player_size", EXTREMOS, GENTE),
    ("swap_class", EXTREMOS, CARROS),
    ("swap_vehicle", EXTREMOS, CARROS),
    ("add_vehicle", EXTREMOS, CARROS),
    ("vehicle_jump", EXTREMOS, CARROS),
    ("vehicle_no_gravity", EXTREMOS, CARROS),
    ("fast_run", MODS, "trainer.section.player"),
    ("enemy_damage", MODS, "trainer.section.player"),
    ("vehicle_power", MODS, "trainer.section.vehicle"),
    ("enter_last_vehicle", MODS, "trainer.section.vehicle"),
    ("delete_spawned", MODS, "trainer.section.spawn"),
    ("wanted_down", MODS, "trainer.section.police"),
    ("wanted_cap", MODS, "trainer.section.police"),
];

/// Whether a row known by `chave` is one of these.
pub(crate) fn e_mod(chave: &str) -> bool {
    LINHAS.iter().any(|l| l.0 == chave)
}

/// How many mods there are here: each can have a shortcut (`crate::trainer::HOTKEYS`).
pub(crate) const QUANTOS: usize = LINHAS.len();

/// Which of them `chave` is.
pub(crate) fn indice(chave: &str) -> Option<usize> {
    LINHAS.iter().position(|l| l.0.eq_ignore_ascii_case(chave))
}

/// What mod `n` is known by.
pub(crate) fn nome(n: usize) -> &'static str {
    LINHAS.get(n).map_or("", |l| l.0)
}

/// The choices of the rows there are, for a shortcut.
static ESCOLHAS: Mutex<Option<Arc<Mutex<Escolhas>>>> = Mutex::new(None);

/// The shortcut of mod `n`: what Enter does on its row, or its next value where Enter does nothing. What to say of it; none: it cannot be done now.
/// (On whatever thread has the keys: only asked for here, and no file is written.)
pub(crate) fn atalho(n: usize) -> Option<String> {
    let &(chave, ..) = LINHAS.get(n).filter(|_| super::pronto())?;
    let escolhas = ESCOLHAS.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
    let mut e = escolhas.lock().unwrap_or_else(PoisonError::into_inner);
    let rotulo = i18n::text(&format!("mods.{chave}.label")).to_owned();
    if let Some(pedido) = Mods::pedido(&e, chave) {
        faz(pedido);
        return Some(i18n::format("trainer.asked", &[&rotulo]));
    }
    let (valores, agora, _) = Mods::valores(&e, chave);
    let to = (agora + 1) % valores.len().max(1);
    if let Some(pedido) = Mods::poe(&mut e, chave, to) {
        super::pede(pedido);
    }
    Some(format!("{rotulo}: {}", valores.get(to)?))
}

/// What Enter does on a row is asked of the title.
fn faz(pedido: Pedido) {
    if let Pedido::Tamanho(n) = pedido {
        super::TAMANHO.store(n, Ordering::Relaxed);
    }
    super::pede(pedido);
}

/// What the last of them did, if it was after `desde`.
pub(crate) fn dito(desde: std::time::Instant) -> Option<String> {
    let dito = *super::DITO.lock().unwrap_or_else(PoisonError::into_inner);
    dito.filter(|(_, quando)| *quando >= desde).map(|(dito, _)| i18n::format("mods.last", &[&i18n::text(dito)]))
}

/// What is picked in the rows that have a list and are done with Enter, and the kinds the lists are of. A model by its key (0: the first).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Escolhas {
    ped_class: usize,
    become_: u64,
    spawn_ped: u64,
    swap_class: usize,
    swap_vehicle: u64,
    add_vehicle: u64,
    player_size: usize,
    vehicle_power: usize,
}

impl Escolhas {
    fn texto(&self) -> String {
        let pessoa = |k: u64| pessoas::PEDS.iter().find(|p| p.key == k).map_or("", |p| p.name);
        let carro = |k: u64| veiculos::VEHICLES.iter().find(|v| v.key == k).map_or("", |v| v.name);
        format!(
            "# What was last picked in the mods of people and vehicles (F10). Every mod begins off.\nped_class = {}\nbecome = {}\nspawn_ped = {}\nswap_class = {}\nswap_vehicle = {}\nadd_vehicle = {}\nplayer_size = {}\nvehicle_power = {}\n",
            self.ped_class,
            pessoa(self.become_),
            pessoa(self.spawn_ped),
            self.swap_class,
            carro(self.swap_vehicle),
            carro(self.add_vehicle),
            self.player_size,
            self.vehicle_power,
        )
    }

    /// What the file says; what it does not know of is as at the first time.
    fn de(texto: &str) -> Self {
        let mut e = Self::default();
        let ate = |v: &str, n: usize| v.parse().ok().filter(|i| *i < n).unwrap_or(0);
        let pessoa = |v: &str| pessoas::PEDS.iter().find(|p| p.name == v).map_or(0, |p| p.key);
        let carro = |v: &str| veiculos::VEHICLES.iter().find(|c| c.name == v).map_or(0, |c| c.key);
        for (k, v) in texto.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "ped_class" => e.ped_class = ate(v, pessoas::CLASSES.len()),
                "become" => e.become_ = pessoa(v),
                "spawn_ped" => e.spawn_ped = pessoa(v),
                "swap_class" => e.swap_class = ate(v, veiculos::CLASSES.len()),
                "swap_vehicle" => e.swap_vehicle = carro(v),
                "add_vehicle" => e.add_vehicle = carro(v),
                "player_size" => e.player_size = ate(v, SIZES.len()),
                "vehicle_power" => e.vehicle_power = ate(v, POWERS.len()),
                _ => {}
            }
        }
        e
    }
}

/// The people of the kind picked that this copy of the game has: names and keys.
fn gente(e: &Escolhas) -> Vec<(String, u64)> {
    lista::peds_of(pessoas::CLASSES[e.ped_class]).map(|p| (p.name.to_owned(), p.key)).collect()
}

/// The vehicles of the kind picked, by the name the game shows where it is known.
fn carros(e: &Escolhas) -> Vec<(String, u64)> {
    let nome = |key: u64| crate::trainer::VEHICLE_CLASSES.iter().flat_map(|c| c.vehicles).find(|v| v.2 == key).map(|v| v.0);
    lista::vehicles_of(veiculos::CLASSES[e.swap_class]).map(|v| (nome(v.key).unwrap_or(v.name).to_owned(), v.key)).collect()
}

/// Where the model picked is in the list (one of another kind: the first).
fn onde(lista: &[(String, u64)], key: u64) -> usize {
    lista.iter().position(|(_, k)| *k == key).unwrap_or(0)
}

struct Mods {
    arquivo: PathBuf,
    escolhas: Arc<Mutex<Escolhas>>,
}

/// The mods' rows are in the menu from now on; `ajustes` is the settings' file.
#[cfg(not(test))]
pub(crate) fn registra(ajustes: &std::path::Path) {
    crate::panels::f1::linhas_de_fora::registra(Box::new(Mods::abre(ajustes)));
}

impl Mods {
    fn abre(ajustes: &std::path::Path) -> Self {
        let arquivo = ajustes.with_file_name("mods-gente.ini");
        let escolhas = std::fs::read_to_string(&arquivo).map(|t| Escolhas::de(&t)).unwrap_or_default();
        let escolhas = Arc::new(Mutex::new(escolhas));
        *ESCOLHAS.lock().unwrap_or_else(PoisonError::into_inner) = Some(escolhas.clone());
        Self { arquivo, escolhas }
    }

    fn guarda(&self, e: &Escolhas) {
        if let Err(why) = std::fs::write(&self.arquivo, e.texto()) {
            tracing::warn!("mods: what was picked was not kept: {why}");
        }
    }

    /// Row `chave` as it is now: its values, the one it has, whether Enter does it.
    fn valores(e: &Escolhas, chave: &str) -> (Vec<String>, usize, bool) {
        let t = |k: &str| i18n::text(k).to_owned();
        let liga = |on: bool| (vec![t("menu.choice.off"), t("menu.choice.on")], usize::from(on), false);
        let modelos = |l: Vec<(String, u64)>, key: u64| {
            let at = onde(&l, key);
            (l.into_iter().map(|(n, _)| n).collect(), at, true)
        };
        let por_cento = |v: f32| format!("{:.0}%", v * 100.0);
        match chave {
            "ped_class" => (pessoas::CLASSES.iter().map(|c| t(c.key())).collect(), e.ped_class, false),
            "become" => modelos(gente(e), e.become_),
            "spawn_ped" => modelos(gente(e), e.spawn_ped),
            "swap_class" => (veiculos::CLASSES.iter().map(|c| t(c.key())).collect(), e.swap_class, false),
            "swap_vehicle" => modelos(carros(e), e.swap_vehicle),
            "add_vehicle" => modelos(carros(e), e.add_vehicle),
            "player_size" => (SIZES.iter().map(|s| por_cento(*s)).collect(), e.player_size, true),
            "vehicle_power" => (POWERS.iter().map(|p| format!("{p:.0}%")).collect(), e.vehicle_power, true),
            "vehicle_no_gravity" => liga(super::SEM_GRAVIDADE.load(Ordering::Relaxed)),
            "fast_run" => liga(super::CORRIDA.load(Ordering::Relaxed)),
            "wanted_cap" => {
                let todos = std::iter::once("\u{2014}".to_owned()).chain((0..CAPS - 1).map(|n| n.to_string())).collect();
                (todos, (super::TETO.load(Ordering::Relaxed) + 1) as usize, false)
            }
            "enemy_damage" => (DAMAGE.iter().map(|d| por_cento(*d)).collect(), super::DANO.load(Ordering::Relaxed), false),
            _ => (vec![t("trainer.run")], 0, true),
        }
    }

    /// Row `chave` is done (Enter): what is asked of the title.
    fn pedido(e: &Escolhas, chave: &str) -> Option<Pedido> {
        let modelo = |l: Vec<(String, u64)>, key: u64| l.get(onde(&l, key)).map(|(_, k)| *k);
        Some(match chave {
            "become" => Pedido::Vira(modelo(gente(e), e.become_)?),
            "become_original" => Pedido::Volta,
            "spawn_ped" => Pedido::Gera(modelo(gente(e), e.spawn_ped)?),
            "player_size" => Pedido::Tamanho(e.player_size),
            "swap_vehicle" => Pedido::Troca(modelo(carros(e), e.swap_vehicle)?),
            "add_vehicle" => Pedido::Adiciona(modelo(carros(e), e.add_vehicle)?),
            "vehicle_jump" => Pedido::Pula,
            "vehicle_power" => Pedido::Potencia(e.vehicle_power),
            "enter_last_vehicle" => Pedido::Ultimo,
            "delete_spawned" => Pedido::Apaga,
            "wanted_down" => Pedido::MenosUma,
            _ => return None,
        })
    }

    /// Row `chave` gets its value `to`: what is asked of the title at once, if anything.
    fn poe(e: &mut Escolhas, chave: &str, to: usize) -> Option<Pedido> {
        let modelo = |l: Vec<(String, u64)>| l.get(to).map_or(0, |(_, k)| *k);
        match chave {
            "ped_class" => e.ped_class = to.min(pessoas::CLASSES.len() - 1),
            "become" => e.become_ = modelo(gente(e)),
            "spawn_ped" => e.spawn_ped = modelo(gente(e)),
            "swap_class" => e.swap_class = to.min(veiculos::CLASSES.len() - 1),
            "swap_vehicle" => e.swap_vehicle = modelo(carros(e)),
            "add_vehicle" => e.add_vehicle = modelo(carros(e)),
            "player_size" => e.player_size = to.min(SIZES.len() - 1),
            "vehicle_power" => e.vehicle_power = to.min(POWERS.len() - 1),
            "vehicle_no_gravity" => {
                super::SEM_GRAVIDADE.store(to == 1, Ordering::Relaxed);
                return Some(Pedido::Gravidade(to == 1));
            }
            "fast_run" => {
                super::CORRIDA.store(to == 1, Ordering::Relaxed);
                return Some(Pedido::Corrida(to == 1));
            }
            "wanted_cap" => {
                let cap = to.min(CAPS - 1) as i32 - 1;
                super::TETO.store(cap, Ordering::Relaxed);
                return Some(Pedido::Teto(cap));
            }
            "enemy_damage" => {
                let to = to.min(DAMAGE.len() - 1);
                super::DANO.store(to, Ordering::Relaxed);
                return Some(Pedido::Dano(to));
            }
            _ => {}
        }
        None
    }
}

impl Parte for Mods {
    fn linhas(&self) -> Vec<Linha> {
        if !super::pronto() {
            return Vec::new();
        }
        let e = *self.escolhas.lock().unwrap_or_else(PoisonError::into_inner);
        let ultimo = super::DITO.lock().unwrap_or_else(PoisonError::into_inner).filter(|(_, quando)| quando.elapsed() < DIZ_POR);
        LINHAS
            .iter()
            .map(|&(chave, aba, secao)| {
                let (valores, agora, faz) = Self::valores(&e, chave);
                let mut sobre = i18n::text(&format!("mods.{chave}.about")).to_owned();
                if let Some((dito, _)) = ultimo {
                    sobre = format!("{sobre} {}", i18n::format("mods.last", &[&i18n::text(dito)]));
                }
                Linha { chave: chave.to_owned(), aba, secao, rotulo: i18n::text(&format!("mods.{chave}.label")).to_owned(), sobre, valores, agora, padrao: None, faz }
            })
            .collect()
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        if !super::pronto() || !e_mod(chave) {
            return None;
        }
        let mut e = self.escolhas.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(to) = valor else {
            let pedido = Self::pedido(&e, chave)?;
            let agora = e.clone();
            // (Who reads the keyboard may want the choices for a shortcut: nobody waits for the disk.)
            drop(e);
            self.guarda(&agora);
            faz(pedido);
            return Some(i18n::format("trainer.asked", &[&i18n::text(&format!("mods.{chave}.label"))]));
        };
        if let Some(pedido) = Self::poe(&mut e, chave, to) {
            super::pede(pedido);
        } else if matches!(chave, "ped_class" | "swap_class") {
            let agora = e.clone();
            drop(e);
            self.guarda(&agora);
        }
        None
    }
}

#[cfg(test)]
pub(super) mod testes {
    use super::*;

    #[test]
    fn what_was_picked_is_kept_and_what_is_not_known_is_the_first() {
        let e = Escolhas {
            ped_class: 2,
            become_: pessoas::PEDS[3].key,
            spawn_ped: pessoas::PEDS[500].key,
            swap_class: 4,
            swap_vehicle: veiculos::VEHICLES[9].key,
            add_vehicle: 0,
            player_size: 6,
            vehicle_power: 4,
        };
        assert_eq!(Escolhas::de(&e.texto()), e);
        assert_eq!(Escolhas::de("ped_class = 99\nbecome = nobody\nplayer_size = -1\nx\n"), Escolhas::default());
    }

    /// Every row of the list asks for something: by itself, or by its value.
    #[test]
    fn every_row_does_something() {
        let _so = crate::settings::alone();
        let mut e = Escolhas::default();
        for (chave, ..) in LINHAS {
            let (valores, agora, faz) = Mods::valores(&e, chave);
            assert!(agora < valores.len(), "{chave}");
            assert_eq!(faz, Mods::pedido(&e, chave).is_some(), "{chave}");
            if !faz && !matches!(chave, "ped_class" | "swap_class") {
                assert!(Mods::poe(&mut e, chave, 0).is_some(), "{chave}");
            }
        }
        // The model done is the one shown, of the kind picked.
        assert_eq!(Mods::poe(&mut e, "ped_class", 2), None);
        assert_eq!(Mods::poe(&mut e, "spawn_ped", 1), None);
        let (valores, agora, _) = Mods::valores(&e, "spawn_ped");
        let Some(Pedido::Gera(key)) = Mods::pedido(&e, "spawn_ped") else { panic!() };
        let p = pessoas::PEDS.iter().find(|p| p.key == key).unwrap();
        assert_eq!((agora, p.class, p.name), (1, pessoas::CLASSES[2], valores[1].as_str()));
        // The one picked before, of another kind: the first of this one.
        e.become_ = pessoas::PEDS[0].key;
        assert_eq!(Mods::valores(&e, "become").1, 0);
    }

    /// A shortcut does what Enter does, or goes to the next value.
    #[test]
    fn a_shortcut_does_the_row_or_steps_it() {
        let _so = crate::settings::alone();
        let pasta = std::env::temp_dir().join(format!("favela-atalho-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let _parte = para_o_menu(&pasta);
        let _ = super::super::pedidos_do_teste();
        let dito = |chave: &str| atalho(indice(chave).unwrap()).unwrap();
        assert!(!dito("vehicle_jump").is_empty());
        assert_eq!(super::super::pedidos_do_teste(), ["Pula"]);
        let correndo = super::super::CORRIDA.load(Ordering::Relaxed);
        assert!(dito("fast_run").ends_with(i18n::text(if correndo { "menu.choice.off" } else { "menu.choice.on" })));
        assert_eq!((super::super::pedidos_do_teste(), super::super::CORRIDA.load(Ordering::Relaxed)), (vec![format!("Corrida({})", !correndo)], !correndo));
        super::super::CORRIDA.store(correndo, Ordering::Relaxed);
        // The kind only changes the list: nothing is asked, and nothing is written.
        dito("ped_class");
        assert!(super::super::pedidos_do_teste().is_empty() && !pasta.join("mods-gente.ini").exists());
        assert_eq!((atalho(QUANTOS), indice("nothing"), nome(QUANTOS)), (None, None, ""));
        assert!((0..QUANTOS).all(|n| indice(nome(n)) == Some(n)));
        std::fs::remove_dir_all(pasta).unwrap();
    }

    /// For the menu's own tests: the rows as if the game were there, over a file in `pasta`.
    pub(crate) fn para_o_menu(pasta: &std::path::Path) -> Box<dyn Parte> {
        super::super::PRONTO.store(true, Ordering::Release);
        Box::new(Mods::abre(&pasta.join(crate::settings::file_name())))
    }
}
