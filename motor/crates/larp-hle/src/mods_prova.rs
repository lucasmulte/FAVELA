//! The test run of the mods (FAVELA, 2026-12-13): with `LARP_MODS_PROVA`
//! set, the mods are pressed by themselves, one after another, once the
//! player has been in the world for a while, and how the player and the
//! world stand after each is said in the log ([`crate::mods::Order::Observe`])
//! with a photo of the screen beside it. What a mod did is read from the
//! log and the photos afterwards, without anyone at the pad. For a run on
//! a copy of the saves only.
//!
//! `LARP_MODS_PROVA`: the steps, joined with `,` (or `padrao` for
//! [`DEFAULT`], `extremo` for [`EXTREME`]). A step is
//! - `key`: mod `key` pressed (a switch changes side, a deed is done);
//! - `key=on`, `key=off`: switch `key` set so;
//! - `key:N`: value `N` chosen on mod `key` (counted from 0), then pressed
//!   (a class is only chosen);
//! - `key@name`: the model `name` chosen on mod `key` (a vehicle's or a
//!   person's list: its class first), then pressed;
//! - `obs` / `obs+`: how things stand, said (`+`: with the title's script
//!   commands too); `+natives`: every later `obs` has them;
//! - `foto`: a photo; `espera:S`: S seconds more; `tudo-off`: every mod off.
//!
//! After each step that presses, [`gap`] seconds go by and then the state is
//! said and a photo taken. `LARP_MODS_PROVA_ESPERA` (seconds, default 40):
//! how long the player is in the world before the first step.
//! `LARP_MODS_PROVA_PASSO` (seconds, default 6): the gap. Photos go to
//! `LARP_MODS_PROVA_FOTOS`, else `FAVELA_FOTOS_DIR\mods-prova`, else none.

use std::path::PathBuf;
use std::time::Duration;

use crate::mods::{self, Order, Pressed};

/// The default run: from what can do least harm to what can do most, the
/// title's script commands last (they are untried in this queue).
pub const DEFAULT: &str = "obs,foto,\
clear_wanted,wanted_up,wanted_up,wanted_down,wanted_level:4,wanted_level:0,never_wanted=on,wanted_up,never_wanted=off,\
heal,infinite_health=on,infinite_health=off,\
next_time,hour_pick:12,hour_pick:21,freeze_time=on,espera:10,obs,freeze_time=off,hour_pick:13,\
next_weather,weather_pick:11,weather_pick:13,weather_pick:0,natural_weather,\
slow_motion=on,slow_motion=off,game_speed:2,game_speed:0,\
infinite_stamina=on,infinite_stamina=off,fast_run=on,fast_run=off,invincible=on,invincible=off,\
bullet_proof=on,explosion_proof=on,fire_proof=on,fall_proof=on,bullet_proof=off,explosion_proof=off,fire_proof=off,fall_proof=off,\
infinite_ammo=on,infinite_ammo=off,give_weapons,\
no_traffic=on,espera:15,obs,no_traffic=off,\
save_place:1,teleport_waypoint,skip_cutscene,\
spawn_vehicle,espera:6,obs,\
+natives,obs,\
no_ragdoll=on,no_ragdoll=off,police_ignore=on,police_ignore=off,everyone_ignore=on,everyone_ignore=off,invisible=on,invisible=off,\
vehicle_class:0,spawn_model:5,espera:8,obs,\
repair_vehicle,vehicle_fix_full,vehicle_god=on,vehicle_god=off,tyres_proof=on,tyres_proof=off,seatbelt=on,seatbelt=off,\
vehicle_power:3,engine:1,engine:0,vehicle_boost,espera:3,flip_vehicle,\
go_place:1,espera:6,obs,\
enter_last_vehicle,\
clear_area,espera:3,obs,\
wanted_cap:3,wanted_cap:0,police_radio_off=on,police_radio_off=off,no_random_cops=on,no_random_cops=off,\
health_recharge:2,health_recharge:0,no_cam_shake=on,no_cam_shake=off,advance_hours:0,\
traffic_density:1,ped_density:1,espera:10,obs,traffic_density:0,ped_density:0,no_trains=on,no_trains=off,\
rain_level:2,wind:2,lightning_now,espera:5,obs,foto,rain_level:0,wind:0,\
enter_nearest,espera:6,obs,delete_spawned,espera:3,obs,enemy_damage:1,enemy_damage:0,\
tudo-off,espera:3,obs";

/// The extreme tab's run: last, as becoming someone else may end the title.
pub const EXTREME: &str = "obs,+natives,obs,\
spawn_ped@crm_cattle_holstein_f_00,espera:8,obs,foto,\
spawn_ped@crb_gull_herringamerican_m_00,espera:8,foto,\
tamanho:osso,player_size:4,espera:3,obs,foto,player_size:6,espera:3,obs,foto,player_size:0,espera:3,obs,\
tamanho:eixos,player_size:4,espera:3,obs,foto,player_size:6,espera:3,obs,foto,player_size:0,espera:3,obs,tamanho:ambos,\
become@crm_cattle_holstein_f_00,espera:12,obs,foto,become_original,espera:12,obs,\
become@crb_gull_herringamerican_m_00,espera:12,obs,foto,become_original,espera:12,obs,\
ped_class:0,become:0,espera:12,obs,foto,become_original,espera:12,obs,\
ghost=on,foto,ghost=off,\
swap_class:0,add_vehicle@banshee,espera:6,obs,\
spawn_model@dominator,espera:8,obs,\
swap_vehicle@rhino,espera:8,obs,foto,\
vehicle_jump,espera:3,obs,vehicle_no_gravity=on,espera:3,obs,vehicle_no_gravity=off,\
enter_last_vehicle,espera:3,\
tudo-off,espera:10,obs";

/// A step of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Press(usize),
    Set(usize, bool),
    Pick(usize, usize),
    /// A model by its name, on a mod that lists vehicles or persons.
    PickNamed(usize, String),
    Observe(bool),
    NativesFromNow,
    Photo,
    Wait(u64),
    AllOff,
    /// How the player's size is made from now on (`tamanho:eixos` / `osso` / `ambos`).
    SizeWay(String),
    /// The F10 menu open on a mod's line (`menu-em:<mod>`), as the player
    /// would have moved there.
    MenuOn(usize),
    /// The F10 menu's buttons pressed and let go (`menu:<what>`: `f10`,
    /// `cima`, `baixo`, `esq`, `dir`, `confirma`, `volta`; `dir*3`
    /// three times), through the menu's own input, as the pads and keys
    /// give it.
    Menu(u32, u32),
}

/// The menu's action of `menu:<what>`.
fn menu_action(what: &str) -> Option<u32> {
    use crate::settings as menu;
    Some(match what {
        "f10" => menu::TOGGLE,
        "cima" => menu::UP,
        "baixo" => menu::DOWN,
        "esq" => menu::LEFT,
        "dir" => menu::RIGHT,
        "confirma" => menu::CONFIRM,
        "volta" => menu::BACK,
        _ => return None,
    })
}

/// The steps of `text`, each with its text; a step that names no mod, or
/// is not understood, is said and left out.
pub fn parse(text: &str) -> (Vec<(String, Step)>, Vec<String>) {
    let text = match text.trim() {
        t if t.eq_ignore_ascii_case("padrao") => DEFAULT,
        t if t.eq_ignore_ascii_case("extremo") => EXTREME,
        _ => text,
    };
    let mut steps = Vec::new();
    let mut bad = Vec::new();
    for raw in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let step = match raw {
            "obs" => Some(Step::Observe(false)),
            "obs+" => Some(Step::Observe(true)),
            "+natives" => Some(Step::NativesFromNow),
            "foto" => Some(Step::Photo),
            "tudo-off" => Some(Step::AllOff),
            _ if raw.starts_with("espera:") => raw[7..].parse().ok().map(Step::Wait),
            _ if raw.starts_with("menu-em:") => mods::index_of(&raw[8..]).map(Step::MenuOn),
            _ if raw.starts_with("menu:") => {
                let (what, times) = raw[5..].split_once('*').unwrap_or((&raw[5..], "1"));
                menu_action(what).zip(times.parse().ok().filter(|&n| (1..=50).contains(&n))).map(|(a, n)| Step::Menu(a, n))
            }
            _ if raw.starts_with("tamanho:") => {
                matches!(&raw[8..], "eixos" | "osso" | "ambos").then(|| Step::SizeWay(raw[8..].to_owned()))
            }
            _ => {
                if let Some((key, state)) = raw.split_once('=') {
                    mods::index_of(key).and_then(|i| match state {
                        "on" => Some(Step::Set(i, true)),
                        "off" => Some(Step::Set(i, false)),
                        _ => None,
                    })
                } else if let Some((key, name)) = raw.split_once('@') {
                    mods::index_of(key).filter(|&i| place_of(i, name).is_some()).map(|i| Step::PickNamed(i, name.to_owned()))
                } else if let Some((key, n)) = raw.split_once(':') {
                    mods::index_of(key).zip(n.parse().ok()).map(|(i, n)| Step::Pick(i, n))
                } else {
                    mods::index_of(raw).map(Step::Press)
                }
            }
        };
        match step {
            Some(s) => steps.push((raw.to_owned(), s)),
            None => bad.push(raw.to_owned()),
        }
    }
    (steps, bad)
}

/// Where model `name` is on mod `i`'s list: its class's mod, the class,
/// and its place among that class's models.
fn place_of(i: usize, name: &str) -> Option<(usize, usize, usize)> {
    use mods::Choices;
    match mods::MODS.get(i)?.choices {
        Choices::VehicleModels(by) => {
            let v = crate::mods_vehicles::VEHICLES.iter().find(|v| v.name == name)?;
            let class = crate::mods_vehicles::CLASSES.iter().position(|c| *c == v.class)?;
            let at = crate::mods_lista::vehicles_of(v.class).position(|w| w.name == name)?;
            Some((mods::index_of(by)?, class, at))
        }
        Choices::PedModels(by) => {
            let p = crate::mods_peds::PEDS.iter().find(|p| p.name == name)?;
            let class = crate::mods_peds::CLASSES.iter().position(|c| *c == p.class)?;
            let at = crate::mods_lista::peds_of(p.class).position(|q| q.name == name)?;
            Some((mods::index_of(by)?, class, at))
        }
        _ => None,
    }
}

fn seconds(var: &str, default: u64) -> u64 {
    std::env::var(var).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// The gap after a step that presses.
fn gap() -> Duration {
    Duration::from_secs(seconds("LARP_MODS_PROVA_PASSO", 6).max(1))
}

fn photos() -> Option<PathBuf> {
    std::env::var_os("LARP_MODS_PROVA_FOTOS")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("FAVELA_FOTOS_DIR").map(|d| PathBuf::from(d).join("mods-prova")))
}

/// A file name of `text` (a step's): letters, digits, `-` and `_` only.
fn file_part(text: &str) -> String {
    text.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// The run, started on a thread of its own if `LARP_MODS_PROVA` is set:
/// called once what carries the orders out is there.
pub fn start() {
    let Some(text) = std::env::var("LARP_MODS_PROVA").ok().filter(|t| !t.trim().is_empty()) else { return };
    let (steps, bad) = parse(&text);
    println!("mods           prova: {} step(s){}", steps.len(), if bad.is_empty() { String::new() } else { format!("; not understood: {}", bad.join(", ")) });
    let _ = std::thread::Builder::new().name("larp-mods-prova".into()).spawn(move || run(steps));
}

fn run(steps: Vec<(String, Step)>) {
    let settle = seconds("LARP_MODS_PROVA_ESPERA", 40);
    // The player in the world, without a break, for `settle` seconds.
    let mut since = None;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if crate::mods_engine::player_present() {
            let at = *since.get_or_insert_with(std::time::Instant::now);
            if at.elapsed().as_secs() >= settle {
                break;
            }
        } else {
            since = None;
        }
    }
    let folder = photos();
    let mut natives = false;
    let total = steps.len();
    println!("mods           prova: the player has been in the world for {settle} s; {total} step(s) begin");
    for (n, (text, step)) in steps.into_iter().enumerate() {
        println!("mods           prova {}/{total}: {text}", n + 1);
        let pressed = match step {
            Step::Observe(with) => {
                mods::give(Order::Observe(with || natives));
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            Step::NativesFromNow => {
                natives = true;
                continue;
            }
            Step::Photo => {
                photo(folder.as_ref(), n + 1, &text);
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            Step::Wait(s) => {
                std::thread::sleep(Duration::from_secs(s));
                continue;
            }
            Step::SizeWay(way) => {
                crate::mods_engine::set_size_way(&way);
                continue;
            }
            Step::MenuOn(i) => {
                let on = crate::settings::point_at_mod(i);
                println!("mods           prova: menu on {}: {on}; the line chosen: {}", mods::MODS[i].key, said_line());
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Step::Menu(action, times) => {
                for _ in 0..times {
                    // (Pressed, then let go: what a pad gives over two polls.)
                    crate::settings::input(action, true, 0);
                    std::thread::sleep(Duration::from_millis(40));
                    crate::settings::input(0, false, 0);
                    std::thread::sleep(Duration::from_millis(120));
                }
                println!("mods           prova: menu {text}: the line chosen now: {}", said_line());
                if action != crate::settings::CONFIRM {
                    continue;
                }
                std::thread::sleep(gap());
                mods::give(Order::Observe(natives));
                photo(folder.as_ref(), n + 1, &text);
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            Step::AllOff => Ok(Pressed::Chosen).inspect(|_| {
                let off = mods::all_off();
                println!("mods           prova: all off ({off} switch(es))");
            }),
            Step::Press(i) => mods::press(i),
            Step::Set(i, on) => mods::set(i, on),
            Step::Pick(i, c) => {
                mods::choose(i, c);
                // (A class is only chosen: a press would take the next.)
                if mods::MODS[i].choices.only_chooses() { Ok(Pressed::Chosen) } else { mods::press(i) }
            }
            Step::PickNamed(i, name) => match place_of(i, &name) {
                Some((by, class, at)) => {
                    mods::choose(by, class);
                    mods::choose(i, at);
                    mods::press(i)
                }
                None => Err(mods::State::OtherBuild),
            },
        };
        match pressed {
            Ok(Pressed::Order(order)) => println!("mods           prova: {text} -> {order:?}"),
            Ok(Pressed::Chosen) => println!("mods           prova: {text} -> chosen"),
            Err(state) => println!("mods           prova: {text} refused ({state:?})"),
        }
        std::thread::sleep(gap());
        mods::give(Order::Observe(natives));
        photo(folder.as_ref(), n + 1, &text);
        std::thread::sleep(Duration::from_millis(500));
    }
    println!("mods           prova: done");
}

/// The F10 menu's chosen line as the log says it: its label, its value as
/// drawn, and what a press of it asks for.
fn said_line() -> String {
    match crate::settings::chosen_line() {
        None => "none (the menu is closed)".to_owned(),
        Some((label, value, Some(i))) if mods::MODS[i].kind == mods::Kind::Pick => {
            format!("{label} {value} (a press asks for {:#x})", mods::chosen_value(i))
        }
        Some((label, value, _)) => format!("{label} {value}"),
    }
}

fn photo(folder: Option<&PathBuf>, n: usize, text: &str) {
    if let Some(folder) = folder {
        larp_gpu::photo::request(folder.join(format!("{n:03}-{}.jpg", file_part(text))), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_s_steps_are_read() {
        use crate::settings as menu;
        let (steps, bad) = parse("menu-em:become,menu:dir*3,menu:confirma,menu:f10,menu:nada,menu:dir*0");
        assert_eq!(bad, ["menu:nada", "menu:dir*0"]);
        let become_at = mods::index_of("become").unwrap();
        assert_eq!(
            steps.into_iter().map(|(_, s)| s).collect::<Vec<_>>(),
            [Step::MenuOn(become_at), Step::Menu(menu::RIGHT, 3), Step::Menu(menu::CONFIRM, 1), Step::Menu(menu::TOGGLE, 1)]
        );
    }

    #[test]
    fn the_default_run_names_only_mods_there_are() {
        let (steps, bad) = parse("padrao");
        let (extreme, bad_extreme) = parse("extremo");
        assert!(bad.is_empty() && bad_extreme.is_empty(), "{bad:?} {bad_extreme:?}");
        assert!(steps.len() > 60);
        // Every mod is in its tab's run at least once.
        for (i, m) in mods::MODS.iter().enumerate().filter(|(_, m)| !mods::MENU_ONLY.contains(&m.key)) {
            let run = if m.group.extreme() { &extreme } else { &steps };
            let named = run.iter().any(|(_, s)| matches!(s, Step::Press(j) | Step::Set(j, _) | Step::Pick(j, _) | Step::PickNamed(j, _) if *j == i));
            assert!(named, "{} is not tried", m.key);
        }
        assert!(extreme.iter().any(|(_, s)| *s == Step::AllOff));
        // Each switch switched on is switched off again, or all are.
        assert!(steps.iter().any(|(_, s)| *s == Step::AllOff));
    }

    #[test]
    fn a_step_is_read_as_written() {
        let heal = mods::index_of("heal").unwrap();
        let god = mods::index_of("invincible").unwrap();
        let hour = mods::index_of("hour_pick").unwrap();
        let turn_into = mods::index_of("become").unwrap();
        let (named, nobody) = parse("become@crb_gull_herringamerican_m_00, become@nobody, heal@x");
        assert_eq!(named.into_iter().map(|(_, s)| s).collect::<Vec<_>>(), [Step::PickNamed(turn_into, "crb_gull_herringamerican_m_00".into())]);
        assert_eq!(nobody, ["become@nobody", "heal@x"]);
        let (by, class, at) = place_of(turn_into, "crb_gull_herringamerican_m_00").unwrap();
        assert_eq!(by, mods::index_of("ped_class").unwrap());
        assert_eq!(crate::mods_peds::CLASSES[class], crate::mods_peds::Class::Bird);
        assert_eq!(crate::mods_lista::peds_of(crate::mods_peds::Class::Bird).nth(at).unwrap().name, "crb_gull_herringamerican_m_00");
        let (steps, bad) = parse(" heal , invincible=on,invincible=off, hour_pick:7, obs+, espera:3, foto, jetpack, heal=maybe, +natives ");
        let steps: Vec<Step> = steps.into_iter().map(|(_, s)| s).collect();
        assert_eq!(
            steps,
            [
                Step::Press(heal),
                Step::Set(god, true),
                Step::Set(god, false),
                Step::Pick(hour, 7),
                Step::Observe(true),
                Step::Wait(3),
                Step::Photo,
                Step::NativesFromNow
            ]
        );
        assert_eq!(bad, ["jetpack", "heal=maybe"]);
        assert_eq!(file_part("hour_pick:7"), "hour_pick_7");
    }
}
