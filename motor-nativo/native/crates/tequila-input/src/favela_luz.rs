//! From FAVELA's own engine (`gameinput/playstation.rs`, GPL-3.0-or-later): the light bar of a PlayStation pad as the player set it (F10 >
//! Controle): the game's colour, one of the player's or none, how bright, and the flash in red and blue with the police after the player.
//! With nothing chosen the colour is the one [`crate::xbox_led`] gives.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::LazyLock;
use std::time::Instant;

use crate::playstation::LIGHTBAR_DEFAULT;

type Rgb = [u8; 3];

/// The colour of "one of mine" when none was chosen.
const FIXED_DEFAULT: Rgb = [0x00, 0x40, 0xFF];
/// Nobody after the player, and nothing asked by the game: the colour of the PS5 build at rest.
const CALM: Rgb = [0x30, 0x00, 0x60];

/// How the light bar is lit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The colour the game asks for, and the police's flash.
    Game,
    /// One colour of the player's.
    Fixed,
    Off,
}

/// The light bar as the player set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Light {
    mode: Option<Mode>,
    colour: Option<Rgb>,
    /// In percent, whatever the mode.
    brightness: u8,
}

impl Light {
    /// The one colour it shows (black: off), `None` for the game's; `configured`: the one `LARP_DS_LIGHTBAR` names.
    fn fixed(&self, configured: Option<Rgb>) -> Option<Rgb> {
        match self.mode {
            Some(Mode::Off) => Some([0; 3]),
            Some(Mode::Fixed) => Some(self.colour.or(configured).unwrap_or(FIXED_DEFAULT)),
            Some(Mode::Game) => None,
            None => configured,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(0);
/// 0: none chosen, else `0x100_0000 | rgb`.
static COLOUR: AtomicU32 = AtomicU32::new(0);
static BRIGHTNESS: AtomicU8 = AtomicU8::new(100);
static POLICE: AtomicBool = AtomicBool::new(false);
/// The player changed the light at least once in this run.
static TOUCHED: AtomicBool = AtomicBool::new(false);

fn light() -> Light {
    Light {
        mode: match MODE.load(Relaxed) {
            1 => Some(Mode::Game),
            2 => Some(Mode::Fixed),
            3 => Some(Mode::Off),
            _ => None,
        },
        colour: match COLOUR.load(Relaxed) {
            0 => None,
            packed => Some([(packed >> 16) as u8, (packed >> 8) as u8, packed as u8]),
        },
        brightness: BRIGHTNESS.load(Relaxed),
    }
}

/// `None`: as `LARP_DS_LIGHTBAR` says.
pub fn set_mode(mode: Option<Mode>) {
    let to = match mode {
        None => 0,
        Some(Mode::Game) => 1,
        Some(Mode::Fixed) => 2,
        Some(Mode::Off) => 3,
    };
    if MODE.swap(to, Relaxed) != to {
        TOUCHED.store(true, Relaxed);
    }
}

/// The colour of [`Mode::Fixed`].
pub fn set_colour([r, g, b]: Rgb) {
    COLOUR.store(0x100_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b), Relaxed);
}

/// No colour of the player's any more: the one `LARP_DS_LIGHTBAR` names, or the usual.
pub fn forget_colour() {
    COLOUR.store(0, Relaxed);
}

/// 0 to 100 percent.
pub fn set_brightness(percent: u8) {
    if BRIGHTNESS.swap(percent.min(100), Relaxed) != percent.min(100) {
        TOUCHED.store(true, Relaxed);
    }
}

/// The flash with the police after the player.
pub fn set_police(on: bool) {
    POLICE.store(on, Relaxed);
}

/// Red and blue by turns, the faster the more stars.
fn flash(level: u32, ms: u128) -> Option<Rgb> {
    let half = match level {
        0 => return None,
        1 | 2 => 450,
        3 | 4 => 280,
        _ => 160,
    };
    Some(if ms / half % 2 == 0 { [0xFF, 0, 0] } else { [0, 0, 0xFF] })
}

fn at_brightness(colour: Rgb, percent: u8) -> Rgb {
    colour.map(|c| (u32::from(c) * u32::from(percent.min(100)) / 100) as u8)
}

/// By what comes first: the player's own colour, the police, the game's, and at rest [`CALM`] while the police's flash is on.
fn pick(light: Light, configured: Option<Rgb>, police: Option<Option<Rgb>>, title: Option<Rgb>, touched: bool) -> Option<Rgb> {
    let shown = light.fixed(configured).or(police.flatten()).or(title).or(police.is_some().then_some(CALM));
    // (A light the player touched is always sent: "the game's" with nothing from the game must take a fixed colour off.)
    shown.or(touched.then_some(LIGHTBAR_DEFAULT)).map(|colour| at_brightness(colour, light.brightness))
}

/// The colour to send now; `None`: the pad keeps its own.
pub(crate) fn shown(configured: Option<Rgb>, title: Option<Rgb>) -> Option<Rgb> {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let light = light();
    let wanted = POLICE.load(Relaxed) && light.fixed(configured).is_none();
    let police = wanted.then(|| flash(crate::favela_procurado::level(), START.elapsed().as_millis()));
    pick(light, configured, police, title, TOUCHED.load(Relaxed))
}

/// The colour a pad is given back as the game ends, so that it does not stay on the police's or the game's last one.
pub(crate) fn at_exit(configured: Option<Rgb>) -> Rgb {
    of_exit(light(), configured)
}

fn of_exit(light: Light, configured: Option<Rgb>) -> Rgb {
    if light.mode != Some(Mode::Fixed) {
        return LIGHTBAR_DEFAULT;
    }
    light.fixed(configured).map_or(LIGHTBAR_DEFAULT, |colour| at_brightness(colour, light.brightness))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Light = Light { mode: None, colour: None, brightness: 100 };

    #[test]
    fn with_nothing_chosen_the_light_is_the_one_there_was() {
        assert_eq!(pick(PLAIN, None, None, None, false), None);
        assert_eq!(pick(PLAIN, Some([1, 2, 3]), None, Some([9; 3]), false), Some([1, 2, 3]));
        assert_eq!(pick(PLAIN, None, None, Some([9; 3]), false), Some([9; 3]));
        assert_eq!(of_exit(PLAIN, None), LIGHTBAR_DEFAULT);
    }

    #[test]
    fn the_players_colour_comes_first_then_the_police_then_the_games() {
        let mine = Light { mode: Some(Mode::Fixed), colour: Some([200, 100, 0]), brightness: 50 };
        let police = Some(Some([0xFF, 0, 0]));
        assert_eq!(pick(mine, None, police, Some([9; 3]), true), Some([100, 50, 0]));
        assert_eq!(of_exit(mine, None), [100, 50, 0]);
        let games = Light { mode: Some(Mode::Game), ..PLAIN };
        assert_eq!(pick(games, Some([1; 3]), police, Some([9; 3]), true), Some([0xFF, 0, 0]));
        assert_eq!(pick(games, Some([1; 3]), Some(None), Some([9; 3]), true), Some([9; 3]));
        assert_eq!(pick(games, None, Some(None), None, true), Some(CALM));
        assert_eq!(pick(games, None, None, None, true), Some(LIGHTBAR_DEFAULT));
        let off = Light { mode: Some(Mode::Off), ..PLAIN };
        assert_eq!(pick(off, None, police, Some([9; 3]), true), Some([0; 3]));
        assert_eq!(of_exit(off, None), LIGHTBAR_DEFAULT);
    }

    #[test]
    fn more_stars_flash_faster_and_none_not_at_all() {
        assert_eq!(flash(0, 100), None);
        assert_eq!((flash(1, 0), flash(1, 460)), (Some([0xFF, 0, 0]), Some([0, 0, 0xFF])));
        assert_eq!(flash(3, 300), Some([0, 0, 0xFF]));
        assert_eq!(flash(5, 170), Some([0, 0, 0xFF]));
    }
}
