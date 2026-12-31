//! The F10's mods of the world that the trainer did not have: slow motion, the speed of the game, the clock stopped, the police radio quiet, the camera
//! without its shake, no trains, and a lightning now.
//!
//! The trainer has their rows, shortcuts and switches (`crate::trainer::ACTIONS`); what they do is here, on the title's script thread, once an update.
//! None is on at the start, none writes anything the title saves, and each is put back when it is turned off.
//!
//! What each one calls, and how often, is as in the FAVELA engine's `larp-hle` `mods_engine.rs` (GPL-3.0-or-later). Its places there came from
//! ScriptHook VI's NativeDB (CC BY 4.0, by [`super::nativas`]) and, of the scale of time, from the title's code itself.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::nativas;
use crate::scripthook;

/// The function that sets the scale of time (`xmm0`), how it begins (it looks at the byte that forbids it, and writes the scale), and that byte: not
/// nought while the title itself forbids another scale.
const SCALE_SET: usize = 0x3e9_57b0;
const SCALE_CODE: [u8; 24] = [0x48, 0x83, 0xec, 0x18, 0xc5, 0xf8, 0x29, 0x34, 0x24, 0x80, 0x3d, 0xb8, 0x2a, 0xa6, 0x05, 0x00, 0x75, 0x7b, 0xc5, 0xfa, 0x11, 0x05, 0x2a, 0x31];
const SCALE_FORBIDDEN: usize = 0x98f_8278;

const SLOW: f32 = 0.3;
/// The speeds of the row, the title's own first, and what they are called.
pub(crate) const SPEEDS: [f32; 4] = [1.0, 0.75, 0.5, 0.25];
const SPEED_NAMES: [&str; 4] = ["1×", "0,75×", "0,5×", "0,25×"];

pub(crate) fn speed_name(at: usize) -> String {
    let name = SPEED_NAMES[at % SPEED_NAMES.len()];
    // (A comma where the player's language has one.)
    let comma = !matches!(larp_core::i18n::language(), "en" | "zh-CN" | "zh-TW");
    if comma { name.to_owned() } else { name.replace(',', ".") }
}

/// How often what holds is asked for again.
const AGAIN: Duration = Duration::from_secs(1);

/// What the player wants held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Quer {
    pub(crate) slow: bool,
    /// Of [`SPEEDS`].
    pub(crate) speed: usize,
    pub(crate) clock: bool,
    pub(crate) radio: bool,
    pub(crate) shake: bool,
    pub(crate) trains: bool,
}

/// The title, as far as these mods know it.
trait Jogo {
    /// Calls a script function. False: it was not called.
    fn chama(&mut self, name: &str, args: &[u64]) -> bool;
    /// Sets the scale of time. False: not now.
    fn escala(&mut self, scale: f32) -> bool;
    /// There is a player in the world.
    fn em_jogo(&mut self) -> bool;
}

/// What was done to the title and is still to be undone.
#[derive(Debug, Default)]
struct Feito {
    /// The scale of time that was set last, if it is not the title's own.
    scale: Option<f32>,
    clock: bool,
    trains: bool,
    /// When what holds was asked for last.
    last: Option<Instant>,
}

impl Feito {
    fn nothing(&self) -> bool {
        self.scale.is_none() && !self.clock && !self.trains
    }

    fn turn(&mut self, wants: Quer, game: &mut impl Jogo, now: Instant) {
        if wants == Quer::default() && self.nothing() {
            self.last = None;
            return;
        }
        // (Slow motion goes before the row of speeds.)
        let speed = SPEEDS[wants.speed % SPEEDS.len()];
        let scale = if wants.slow { Some(SLOW) } else { (speed != 1.0).then_some(speed) };
        let held = wants != Quer::default() && game.em_jogo();
        // What is turned off goes back at once, or at the next update that takes it.
        if scale.is_none() && self.scale.is_some() && game.escala(1.0) {
            self.scale = None;
        }
        if !wants.clock && self.clock && game.chama("PAUSE_CLOCK", &[0, 0]) {
            self.clock = false;
        }
        if !wants.trains && self.trains && game.chama("SET_RANDOM_TRAINS", &[1]) {
            self.trains = false;
        }
        if !held {
            return;
        }
        let again = self.last.is_none_or(|at| now.duration_since(at) >= AGAIN);
        if again {
            self.last = Some(now);
        }
        if let Some(scale) = scale
            && (self.scale != Some(scale) || again && wants.slow)
            && game.escala(scale)
        {
            self.scale = Some(scale);
        }
        if wants.clock && (again || !self.clock) {
            self.clock |= game.chama("PAUSE_CLOCK", &[1, 0]);
        }
        if wants.trains && (again || !self.trains) {
            self.trains |= game.chama("SET_RANDOM_TRAINS", &[0]);
        }
        if wants.radio && again {
            game.chama("CANCEL_ALL_POLICE_REPORTS", &[]);
        }
        if wants.shake {
            game.chama("STOP_GAMEPLAY_CAM_SHAKING", &[1]);
            game.chama("SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE", &[u64::from(0f32.to_bits())]);
        }
    }
}

static FEITO: Mutex<Feito> = Mutex::new(Feito { scale: None, clock: false, trains: false, last: None });
/// The function that sets the scale of time is the one that is known.
static SCALE_KNOWN: AtomicBool = AtomicBool::new(false);

/// The title itself.
struct Este<P: FnMut() -> bool>(P);

impl<P: FnMut() -> bool> Jogo for Este<P> {
    fn chama(&mut self, name: &str, args: &[u64]) -> bool {
        // (One that is not in this copy will never be: nothing of it is to be undone either.)
        nativas::chama(name, args).is_some()
    }

    fn escala(&mut self, scale: f32) -> bool {
        let base = scripthook::base();
        // SAFETY: a byte of the title's own data, in the mapped image of the build the code was compared with.
        if base == 0 || !SCALE_KNOWN.load(Relaxed) || unsafe { ((base + SCALE_FORBIDDEN) as *const u8).read_volatile() } != 0 {
            return false;
        }
        // SAFETY: the title's function, whose beginning was compared; it takes one float and is called on the script thread, as its own command does.
        unsafe { std::mem::transmute::<usize, extern "system" fn(f32)>(base + SCALE_SET)(scale) };
        true
    }

    fn em_jogo(&mut self) -> bool {
        (self.0)()
    }
}

fn scale_is_known(code: &[u8]) -> bool {
    code == SCALE_CODE
}

/// At the start, once the script update is hooked: compares and looks for what these mods call.
pub(crate) fn instala() {
    let base = scripthook::base();
    if base == 0 {
        return;
    }
    // SAFETY: inside the mapped image, whose build `scripthook::install` has checked.
    let known = scale_is_known(unsafe { std::slice::from_raw_parts((base + SCALE_SET) as *const u8, SCALE_CODE.len()) });
    SCALE_KNOWN.store(known, Relaxed);
    if !known {
        tracing::warn!("world mods: the scale of time is other code in this copy; slow motion and the speed of the game stay off");
    }
    nativas::procura();
}

/// One update on the title's script thread: what is wanted is held, what is no longer wanted is put back. `player`: whether there is one.
pub(crate) fn segura(wants: Quer, player: impl FnMut() -> bool) {
    FEITO.lock().unwrap_or_else(PoisonError::into_inner).turn(wants, &mut Este(player), Instant::now());
}

/// A lightning, now; the locale key of what to say.
pub(crate) fn relampago() -> &'static str {
    match nativas::chama("FORCE_LIGHTNING_FLASH", &[]) {
        Some(_) => "trainer.done.lightning",
        None => "trainer.done.not_done",
    }
}

/// (For the test against the game's program.)
#[cfg(test)]
pub(super) fn the_program_is_the_known_one(base: usize) {
    // SAFETY: the image was laid out for good, and this function lies in it.
    let code = unsafe { std::slice::from_raw_parts((base + SCALE_SET) as *const u8, SCALE_CODE.len()) };
    assert!(scale_is_known(code), "{code:02x?}");
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Falso {
        ditos: Vec<String>,
        proibido: bool,
        falta: &'static str,
        gente: bool,
    }

    impl Jogo for Falso {
        fn chama(&mut self, name: &str, args: &[u64]) -> bool {
            if name == self.falta {
                return false;
            }
            self.ditos.push(format!("{name} {args:?}"));
            true
        }

        fn escala(&mut self, scale: f32) -> bool {
            if !self.proibido {
                self.ditos.push(format!("{scale}"));
            }
            !self.proibido
        }

        fn em_jogo(&mut self) -> bool {
            self.gente
        }
    }

    fn falso() -> Falso {
        Falso { ditos: Vec::new(), proibido: false, falta: "", gente: true }
    }

    fn ditos(game: &mut Falso) -> Vec<String> {
        std::mem::take(&mut game.ditos)
    }

    #[test]
    fn nothing_wanted_is_nothing_done() {
        let (mut done, mut game) = (Feito::default(), falso());
        done.turn(Quer::default(), &mut game, Instant::now());
        assert!(game.ditos.is_empty() && done.nothing());
    }

    #[test]
    fn slow_motion_goes_before_the_speed_and_both_go_back_to_one() {
        let (mut done, mut game, t) = (Feito::default(), falso(), Instant::now());
        done.turn(Quer { speed: 2, ..Quer::default() }, &mut game, t);
        done.turn(Quer { speed: 2, ..Quer::default() }, &mut game, t + AGAIN * 2);
        assert_eq!(ditos(&mut game), ["0.5"], "a speed is set once");
        let both = Quer { slow: true, speed: 2, ..Quer::default() };
        done.turn(both, &mut game, t + AGAIN * 3);
        done.turn(both, &mut game, t + AGAIN * 3 + AGAIN / 2);
        done.turn(both, &mut game, t + AGAIN * 4);
        assert_eq!(ditos(&mut game), ["0.3", "0.3"]);
        done.turn(Quer { speed: 2, ..Quer::default() }, &mut game, t + AGAIN * 5);
        done.turn(Quer::default(), &mut game, t + AGAIN * 5);
        done.turn(Quer::default(), &mut game, t + AGAIN * 9);
        assert_eq!(ditos(&mut game), ["0.5", "1"]);
        assert!(done.nothing());
    }

    #[test]
    fn what_the_title_forbids_is_tried_again_and_the_way_back_too() {
        let (mut done, mut game, t) = (Feito::default(), falso(), Instant::now());
        let slow = Quer { slow: true, ..Quer::default() };
        game.proibido = true;
        done.turn(slow, &mut game, t);
        assert!(done.nothing());
        game.proibido = false;
        done.turn(slow, &mut game, t);
        game.proibido = true;
        done.turn(Quer::default(), &mut game, t);
        assert!(!done.nothing());
        game.proibido = false;
        done.turn(Quer::default(), &mut game, t);
        assert_eq!((ditos(&mut game), done.nothing()), (vec!["0.3".to_owned(), "1".to_owned()], true));
    }

    #[test]
    fn the_clock_and_the_trains_are_held_and_put_back() {
        let (mut done, mut game, t) = (Feito::default(), falso(), Instant::now());
        let wants = Quer { clock: true, trains: true, radio: true, ..Quer::default() };
        done.turn(wants, &mut game, t);
        done.turn(wants, &mut game, t + AGAIN / 3);
        assert_eq!(ditos(&mut game), ["PAUSE_CLOCK [1, 0]", "SET_RANDOM_TRAINS [0]", "CANCEL_ALL_POLICE_REPORTS []"]);
        done.turn(wants, &mut game, t + AGAIN);
        assert_eq!(ditos(&mut game).len(), 3);
        // (Without a player what was done is still undone.)
        game.gente = false;
        done.turn(Quer::default(), &mut game, t + AGAIN);
        assert_eq!(ditos(&mut game), ["PAUSE_CLOCK [0, 0]", "SET_RANDOM_TRAINS [1]"]);
        done.turn(wants, &mut game, t + AGAIN * 5);
        assert!(game.ditos.is_empty() && done.nothing(), "nothing before there is a player");
    }

    #[test]
    fn the_shake_is_taken_out_every_update_and_a_missing_function_is_only_left_out() {
        let (mut done, mut game, t) = (Feito::default(), falso(), Instant::now());
        let wants = Quer { shake: true, trains: true, ..Quer::default() };
        game.falta = "SET_RANDOM_TRAINS";
        done.turn(wants, &mut game, t);
        done.turn(wants, &mut game, t);
        assert_eq!(ditos(&mut game), ["STOP_GAMEPLAY_CAM_SHAKING [1]", "SET_GAMEPLAY_CAM_SHAKE_AMPLITUDE [0]"].repeat(2));
        assert!(done.nothing());
    }

    #[test]
    fn the_speeds_have_names_and_the_code_names_the_byte_it_looks_at() {
        assert_eq!(SPEEDS.len(), SPEED_NAMES.len());
        assert_eq!((SPEEDS[0], speed_name(0).as_str()), (1.0, "1×"));
        assert!(scale_is_known(&SCALE_CODE) && !scale_is_known(&SCALE_CODE[1..]));
        // `cmp byte [rip+x], 0` nine bytes in, seven bytes long.
        let far = i32::from_le_bytes(SCALE_CODE[11..15].try_into().unwrap()) as usize;
        assert_eq!(SCALE_SET + 9 + 7 + far, SCALE_FORBIDDEN);
    }
}
