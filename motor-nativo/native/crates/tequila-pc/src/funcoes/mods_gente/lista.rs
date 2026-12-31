//! FAVELA (13/12): the models of the menu's lists ([`super::pessoas`],
//! [`super::veiculos`]) that this copy of the title has. The lists are
//! build 1.0.2.1's names; some are not in every copy (`a_c_bat_01`, the
//! first mammal, is not in the user's), and a press on one could only be
//! refused. Once the player is in the world each model is asked of the
//! title (`IS_MODEL_VALID`), a few hundred a tick so that nothing waits,
//! and the ones it does not have leave the lists; the log says how many.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::pessoas::{self as mods_peds, PEDS, Ped};
use super::veiculos::{self as mods_vehicles, VEHICLES, Vehicle};

/// The models looked at a tick.
pub(super) const AT_ONCE: usize = 200;

static PED_GONE: [AtomicBool; PEDS.len()] = [const { AtomicBool::new(false) }; PEDS.len()];
static VEHICLE_GONE: [AtomicBool; VEHICLES.len()] = [const { AtomicBool::new(false) }; VEHICLES.len()];
/// The next model to look at: the persons, then the vehicles.
static NEXT: AtomicUsize = AtomicUsize::new(0);
static DONE: AtomicBool = AtomicBool::new(false);
static GONE_PEDS: AtomicUsize = AtomicUsize::new(0);
static GONE_VEHICLES: AtomicUsize = AtomicUsize::new(0);
static UNANSWERED: AtomicUsize = AtomicUsize::new(0);

/// `LARP_MODS_LISTA=0`: every model stays listed.
pub(super) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_MODS_LISTA").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no")))
}

/// The persons of class `class` this copy has (all, until looked at).
pub(super) fn peds_of(class: mods_peds::Class) -> impl Iterator<Item = &'static Ped> {
    PEDS.iter().enumerate().filter(move |(n, p)| p.class == class && !PED_GONE[*n].load(Ordering::Relaxed)).map(|(_, p)| p)
}

/// The vehicles of class `class` this copy has (all, until looked at).
pub(super) fn vehicles_of(class: mods_vehicles::Class) -> impl Iterator<Item = &'static Vehicle> {
    VEHICLES.iter().enumerate().filter(move |(n, v)| v.class == class && !VEHICLE_GONE[*n].load(Ordering::Relaxed)).map(|(_, v)| v)
}

/// Whether models are still to be looked at.
pub(super) fn pending() -> bool {
    enabled() && !DONE.load(Ordering::Relaxed)
}

/// Up to `most` more models looked at with `has` (the title's answer for a
/// key: `Some(false)` when it has no such model, `None` when it gave none:
/// kept). Said in the log once all were.
pub(super) fn look(most: usize, has: impl Fn(u64) -> Option<bool>) {
    if !pending() {
        return;
    }
    let total = PEDS.len() + VEHICLES.len();
    let from = NEXT.load(Ordering::Relaxed);
    let to = (from + most).min(total);
    for n in from..to {
        let (key, gone, count) = if n < PEDS.len() {
            (PEDS[n].key, &PED_GONE[n], &GONE_PEDS)
        } else {
            (VEHICLES[n - PEDS.len()].key, &VEHICLE_GONE[n - PEDS.len()], &GONE_VEHICLES)
        };
        match has(key) {
            Some(false) => {
                gone.store(true, Ordering::Relaxed);
                count.fetch_add(1, Ordering::Relaxed);
            }
            Some(true) => {}
            None => {
                UNANSWERED.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    NEXT.store(to, Ordering::Relaxed);
    if to == total {
        DONE.store(true, Ordering::Relaxed);
        tracing::info!("{}", said());
    }
}

/// What the log says once every model was looked at.
pub(super) fn said() -> String {
    let (peds, vehicles) = (GONE_PEDS.load(Ordering::Relaxed), GONE_VEHICLES.load(Ordering::Relaxed));
    let mut first: Vec<&str> = PEDS.iter().zip(&PED_GONE).filter(|(_, g)| g.load(Ordering::Relaxed)).map(|(p, _)| p.name).take(8).collect();
    first.extend(VEHICLES.iter().zip(&VEHICLE_GONE).filter(|(_, g)| g.load(Ordering::Relaxed)).map(|(v, _)| v.name).take(4));
    format!(
        "mods: lists: {peds} of {} persons and {vehicles} of {} vehicles are not in this copy of the title and left the menu's lists ({} unanswered, kept; LARP_MODS_LISTA=0 keeps all){}{}",
        PEDS.len(),
        VEHICLES.len(),
        UNANSWERED.load(Ordering::Relaxed),
        if first.is_empty() { "" } else { ": " },
        first.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (Global state: the one test that changes it.)
    #[test]
    fn the_models_the_title_does_not_have_leave_the_lists_a_few_at_a_time() {
        let _so = crate::settings::alone();
        let bat = PEDS.iter().position(|p| p.name == "a_c_bat_01").expect("in the list");
        let class = PEDS[bat].class;
        let before = peds_of(class).count();
        let first_vehicle = VEHICLES[0];
        let vehicles_before = vehicles_of(first_vehicle.class).count();
        let has = |key: u64| {
            if key == PEDS[bat].key || key == first_vehicle.key {
                Some(false)
            } else if key == PEDS[0].key {
                None
            } else {
                Some(true)
            }
        };
        let mut ticks = 0;
        while pending() {
            look(AT_ONCE, has);
            ticks += 1;
            assert!(ticks <= (PEDS.len() + VEHICLES.len()).div_ceil(AT_ONCE));
        }
        assert!(ticks > 1, "a few hundred a tick, not all at once");
        assert_eq!(peds_of(class).count(), before - 1);
        assert!(peds_of(class).all(|p| p.name != "a_c_bat_01"));
        assert_eq!(vehicles_of(first_vehicle.class).count(), vehicles_before - 1);
        assert!(peds_of(PEDS[0].class).any(|p| p.key == PEDS[0].key), "no answer: kept");
        let line = said();
        assert!(line.contains("1 of") && line.contains("a_c_bat_01") && line.contains("1 unanswered"), "{line}");
        // Done: nothing more is asked.
        look(AT_ONCE, |_| panic!("asked again"));
    }
}
