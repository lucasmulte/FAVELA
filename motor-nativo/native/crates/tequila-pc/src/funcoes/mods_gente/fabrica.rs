//! Vehicles made by the title's own factory: one more in front of the player ("add vehicle"), or one beside its vehicle that it is moved into
//! while the old one is taken away ("swap the car"); and what was made, for "delete what I made".
//!
//! From the FAVELA engine's `mods_engine.rs` (GPL-3.0-or-later); the factory's call and the vehicle's description are ReVIctory's
//! `spawn_vehicle_by_hash` (GPL-3.0-or-later): the sequence of the title's own vehicle cheat, without the cheat.

use std::sync::{Mutex, MutexGuard, PoisonError};

use super::sitios::*;

const NO_MODEL: u32 = 0x3F_FFFF;
/// A model's description: its kind (three bits) and the bottom of its box.
const MODEL_KIND: usize = 153;
const KIND_VEHICLE: u64 = 5;
const MODEL_BOTTOM: usize = 0x38;
const DESC_LEN: usize = 0x800;
/// How far in front of the player, and how far beside its vehicle.
const AHEAD: f32 = 6.5;
const BESIDE: f32 = 4.5;
/// Between two vehicles; for a model to load; for the factory to answer; for the player to be put in.
const GAP_MS: u64 = 1500;
const MODEL_MS: u64 = 8000;
const FACTORY_MS: u64 = 10_000;
const ENTER_MS: u64 = 4000;
const STEP_MS: u64 = 250;
const ENTER_AFTER_MS: u64 = 300;
const CLOSEST_WITHIN: f32 = 8.0;
const DRIVER_SEAT: u64 = -1i64 as u64;
const MOST_MADE: usize = 32;

#[repr(C)]
struct Closure {
    data: *const u8,
    invoke: usize,
    manage: usize,
    finish: usize,
}

#[repr(C, align(16))]
struct Request([u8; 16]);

#[repr(C, align(32))]
struct Desc([u8; DESC_LEN]);

/// A vehicle asked for.
pub(super) struct Obra {
    model: u64,
    /// The vehicle this one replaces: the player goes from it into the new one.
    troca: Option<Coisa>,
    quem: Coisa,
    fase: Fase,
    desde: u64,
    depois: u64,
}

enum Fase {
    Carrega { request: Box<Request>, id: u32 },
    NaFabrica,
    Entra(Coisa),
}

/// What the factory answered and nobody took yet: a vehicle, or none.
static RESPOSTAS: Mutex<Vec<Option<Coisa>>> = Mutex::new(Vec::new());
/// The vehicles made, for "delete what I made".
static FEITOS: Mutex<Vec<Coisa>> = Mutex::new(Vec::new());

fn preso<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `new` kept in `list`, the oldest forgotten past [`MOST_MADE`].
pub(super) fn anota<T: PartialEq>(list: &mut Vec<T>, new: T) {
    if list.contains(&new) {
        return;
    }
    if list.len() >= MOST_MADE {
        list.remove(0);
    }
    list.push(new);
}

/// A vehicle the trainer's own "spawn" made is one of ours too.
pub(super) fn anota_veiculo(c: Coisa) {
    anota(&mut preso(&FEITOS), c);
}

/// The model of hash `hash`, if the title has it and it is a vehicle's: its description and its number.
///
/// # Safety
/// On the title's script thread; the factory's places were compared.
unsafe fn model_of(base: usize, hash: u64) -> Option<(usize, u32)> {
    let mut id = NO_MODEL;
    // SAFETY: as the caller says; the number is written where it is told to.
    let info = unsafe { at::<extern "system" fn(u64, *mut u32, u8) -> usize>(base, &MODEL_LOOKUP)(hash, &mut id, 0) };
    let id = id & NO_MODEL;
    (plausible(info) && id != NO_MODEL && peek::<1>(info + MODEL_KIND).is_some_and(|kind| kind & 7 == KIND_VEHICLE)).then_some((info, id))
}

/// The height a vehicle is put at: on the ground at its place, if that is near the player's height; else at the player's. The bottom of the
/// model's box is under its middle by `bottom` (taken only within what a vehicle's can be).
fn rest_height(ground: f32, player: f32, bottom: Option<f32>) -> f32 {
    let bottom = bottom.filter(|b| (-5.0..=0.5).contains(b)).unwrap_or(-0.75);
    if ground.is_finite() && (ground - player).abs() < 25.0 { ground - bottom + 0.12 } else { player - bottom + 0.25 }
}

/// The description of a vehicle over what the title's own constructor left in `desc`: the model, what it is (kind 5, made by 7), its axes
/// (right, forward, up) and its place, and the factory's switches.
fn describe(desc: &mut [u8; DESC_LEN], id: u32, (fx, fy): (f32, f32), [x, y, z]: [f32; 3]) {
    desc[0x730..0x732].copy_from_slice(&0x10u16.to_le_bytes());
    desc[0x630..0x634].copy_from_slice(&id.to_le_bytes());
    desc[0x634..0x63C].copy_from_slice(&0x0000_0007_0000_0005u64.to_le_bytes());
    let rows = [fy, -fx, 0.0, 0.0, fx, fy, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 0.0];
    for (n, value) in rows.iter().enumerate() {
        desc[0x650 + n * 4..][..4].copy_from_slice(&value.to_le_bytes());
    }
    for one in [0x691, 0x695, 0x696, 0x6C6] {
        desc[one] = 1;
    }
    desc[0x6E0] = 6;
}

/// The place beside vehicle `v` (on its right) and the way it faces.
fn beside(v: usize) -> Option<([f32; 3], (f32, f32))> {
    let [x, y, z] = lugar(v)?;
    let (fx, fy) = frente(v)?;
    Some(([x + fy * BESIDE, y - fx * BESIDE, z], (fx, fy)))
}

/// The factory's answer, on a thread of the title's: the vehicle is in the world. It is let move (the factory leaves it held still).
extern "system" fn made(_capture: *const u32, _asked: i32, vehicle: usize) {
    let _ = std::panic::catch_unwind(|| {
        let coisa = if plausible(vehicle) { Coisa::de(vehicle) } else { None };
        if let Some(c) = coisa
            && let Some(flags) = peek::<1>(c.onde + ENTITY_FLAGS)
        {
            // SAFETY: a vehicle the title has just made, this byte of it readable just now.
            unsafe { ((c.onde + ENTITY_FLAGS) as *mut u8).write_volatile(flags as u8 & !1) };
            anota_veiculo(c);
        }
        preso(&RESPOSTAS).push(coisa);
    });
}

/// The factory's other answer: no vehicle.
extern "system" fn refused(_capture: *const u32) {
    let _ = std::panic::catch_unwind(|| preso(&RESPOSTAS).push(None));
}

/// A vehicle of model `model` (number `id`, loaded) asked of the factory at `place`, facing `facing`.
///
/// # Safety
/// As [`model_of`]; the model's request is still held.
unsafe fn create(base: usize, quem: Coisa, model: u64, id: u32, place: [f32; 2], facing: (f32, f32)) -> Result<(), &'static str> {
    // SAFETY: as the caller says; every block given to the title lives over the call it is given to, and the title copies the capture.
    unsafe {
        let (info, _) = model_of(base, model).filter(|&(_, again)| again == id).ok_or("mods.result.no_model")?;
        if !cabe_veiculo(base) {
            return Err("mods.result.no_room");
        }
        let player = lugar(quem.onde).ok_or("mods.result.no_player")?;
        let ground = at::<extern "system" fn(f32, f32) -> f32>(base, &GROUND_Z)(place[0], place[1]);
        let z = rest_height(ground, player[2], float(info + MODEL_BOTTOM));

        let mut desc = Box::new(Desc([0; DESC_LEN]));
        at::<extern "system" fn(*mut u8)>(base, &VEH_PARAMS_CTOR)(desc.0.as_mut_ptr());
        describe(&mut desc.0, id, facing, [place[0], place[1], z]);
        let d = desc.0.as_mut_ptr();

        let (capture, zero) = (0u32, [0u64; 4]);
        let closure = |invoke: usize| Closure { data: (&raw const capture).cast(), invoke, manage: base + COPY_U32.rva, finish: base + NOTHING.rva };
        let (yes, no) = (closure(made as *const () as usize), closure(refused as *const () as usize));
        let asked = at::<extern "system" fn(*const Closure, *const Closure, *mut u8, *const [u64; 4]) -> i32>(base, &VEH_FACTORY_QUEUE)(&yes, &no, d, &zero);

        // The description is taken apart at once, as the title's cheat does.
        d.add(0x350).cast::<u64>().write_unaligned(0x16);
        at::<extern "system" fn(*mut u8)>(base, &VEH_PARAMS_SUB_DTOR)(d.add(0x280));
        d.add(0x158).cast::<u64>().write_unaligned(0x10);
        at::<extern "system" fn(usize)>(base, &VEH_PARAMS_RELEASE)(d.add(0x130).cast::<usize>().read_unaligned());
        if asked == -1 { Err("mods.result.refused") } else { Ok(()) }
    }
}

/// Asks for a vehicle of model `model`: beside the player's and in its place with `troca`, else in front of the player on foot.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn comeca(base: usize, model: u64, troca: bool, obra: &mut Option<Obra>, ultima: u64, agora: u64) -> Result<(), &'static str> {
    if obra.is_some() || ultima != 0 && agora < ultima + GAP_MS {
        return Err("mods.result.busy");
    }
    static ACHADOS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let entra = ["PLAYER_PED_ID", "SET_PED_INTO_VEHICLE"];
    if !*ACHADOS.get_or_init(|| all_there(base, &DA_FABRICA)) || troca && !(tem(&entra) && all_there(base, &DE_TIRAR)) {
        return Err("mods.result.not_matched");
    }
    let quem = jogador(base).ok_or("mods.result.no_player")?;
    let velho = if troca { Some(carro(base).ok_or("mods.result.no_vehicle")?) } else { None };
    if !troca && !a_pe(base) {
        return Err("mods.result.on_foot");
    }
    if !cabe_veiculo(base) {
        return Err("mods.result.no_room");
    }
    // SAFETY: as the caller says; the factory's places were compared above.
    unsafe {
        let (_, id) = model_of(base, model).ok_or("mods.result.no_model")?;
        let mut request = Box::new(Request([0; 16]));
        at::<extern "system" fn(*mut u8, u32)>(base, &MODEL_REQUEST)(request.0.as_mut_ptr(), id);
        *obra = Some(Obra { model, troca: velho, quem, fase: Fase::Carrega { request, id }, desde: agora, depois: agora });
    }
    Ok(())
}

/// A turn of the vehicle asked for: `None` while it goes on; what became of it once it is over (then `obra` is empty).
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn anda(base: usize, obra: &mut Option<Obra>, agora: u64) -> Option<Result<&'static str, &'static str>> {
    let o = obra.as_mut()?;
    if agora < o.depois {
        return None;
    }
    o.depois = agora + STEP_MS;
    let passou = agora.saturating_sub(o.desde);
    // SAFETY: as the caller says; the request is the one the title was given, and goes back to it once.
    let fim = unsafe {
        match &mut o.fase {
            Fase::Carrega { request, id } => {
                let mesmo = jogador(base) == Some(o.quem) && if o.troca.is_some() { carro(base) == o.troca } else { a_pe(base) };
                let loaded = mesmo && at::<extern "system" fn(*const u8) -> u8>(base, &MODEL_LOADED)(request.0.as_ptr()) != 0;
                if mesmo && !loaded && passou < MODEL_MS {
                    return None;
                }
                let feito = if !mesmo {
                    Err("mods.result.moved")
                } else if !loaded {
                    Err("mods.result.no_load")
                } else {
                    let onde = match o.troca {
                        Some(velho) => beside(velho.onde),
                        None => lugar(o.quem.onde).zip(frente(o.quem.onde)).map(|([x, y, z], (fx, fy))| ([x + fx * AHEAD, y + fy * AHEAD, z], (fx, fy))),
                    };
                    preso(&RESPOSTAS).clear();
                    match onde {
                        Some(([x, y, _], facing)) => create(base, o.quem, o.model, *id, [x, y], facing),
                        None => Err("mods.result.no_player"),
                    }
                };
                at::<extern "system" fn(*mut u8)>(base, &MODEL_RELEASE)(request.0.as_mut_ptr());
                match feito {
                    Ok(()) => {
                        (o.fase, o.desde) = (Fase::NaFabrica, agora);
                        return None;
                    }
                    Err(why) => Err(why),
                }
            }
            Fase::NaFabrica => match preso(&RESPOSTAS).pop() {
                None if passou < FACTORY_MS => return None,
                None | Some(None) => Err("mods.result.refused"),
                Some(Some(_)) if o.troca.is_none() => Ok("mods.result.vehicle_made"),
                Some(Some(novo)) => {
                    (o.fase, o.desde, o.depois) = (Fase::Entra(novo), agora, agora + ENTER_AFTER_MS);
                    return None;
                }
            },
            Fase::Entra(novo) => {
                if carro(base) == Some(*novo) {
                    if let Some(velho) = o.troca {
                        take_away_replaced(base, velho);
                    }
                    Ok("mods.result.vehicle_swapped")
                } else if !novo.ainda_veiculo() {
                    Err("mods.result.refused")
                } else if passou >= ENTER_MS {
                    Err("mods.result.not_entered")
                } else {
                    enter(novo, o.model);
                    return None;
                }
            }
        }
    };
    *obra = None;
    Some(fim)
}

/// The player seated at the wheel of `novo`: its reference is looked for where it is, by its model.
///
/// # Safety
/// On the title's script thread.
unsafe fn enter(novo: &Coisa, model: u64) {
    let Some(onde) = lugar(novo.onde) else { return };
    let Some(v) = crate::trainer::closest_of(vector_cells(onde), CLOSEST_WITHIN, model) else { return };
    // SAFETY: as the caller says; both references are the title's own, just given.
    unsafe {
        if let Ok(me) = eu() {
            let _ = chama("SET_PED_INTO_VEHICLE", &[me[0], me[1], v[0], v[1], DRIVER_SEAT]);
        }
    }
}

/// Whether an entity whose population word is `population` is the street's own (not a mission's, not the player's).
fn is_ambient(population: u32) -> bool {
    (1..=5).contains(&((population >> 18) & 0xF))
}

/// Whether the vehicle left for a swapped one is taken away: only the street's own or one of ours, no script's, nobody of a story in it.
fn may_take(ambient: bool, ours: bool, owned: bool, occupied: bool) -> bool {
    (ambient || ours) && !owned && !occupied
}

/// The vehicle the player left for one swapped for it taken away, unless it is a mission's.
///
/// # Safety
/// On the title's script thread; [`DE_TIRAR`] was compared.
unsafe fn take_away_replaced(base: usize, velho: Coisa) {
    if !velho.ainda_veiculo() || carro(base) == Some(velho) {
        return;
    }
    let ours = preso(&FEITOS).contains(&velho);
    // SAFETY: as the caller says; the vehicle is the one the player left (its number).
    unsafe {
        let owned = at::<extern "system" fn(usize) -> usize>(base, &ENTITY_SCRIPT_OWNER)(velho.onde) != 0;
        let ambient = peek::<4>(velho.onde + ENTITY_FLAGS).is_some_and(|p| is_ambient(p as u32));
        let occupied = at::<extern "system" fn(u32) -> u8>(base, &VEHICLE_NONRANDOM_OCCUPANT)(velho.id) != 0;
        if !may_take(ambient, ours, owned, occupied) {
            tracing::info!("mods: swap: the old vehicle is left where it is (the street's: {ambient}, a script's: {owned}, someone of a story in it: {occupied})");
            return;
        }
        at::<extern "system" fn(usize, u32)>(base, &VEHICLE_DELETE)(velho.onde, 0);
    }
    preso(&FEITOS).retain(|c| *c != velho);
}

/// The vehicles made that are still those vehicles taken away, but the player's own, a script's and one with somebody of a story in it: how
/// many. The ones left stay noted.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn apaga(base: usize) -> usize {
    if preso(&FEITOS).is_empty() || !all_there(base, &DE_TIRAR) {
        return 0;
    }
    let (mut tirados, mut ficam) = (0, Vec::new());
    // (Taken out first: the list is free while the title is at it.)
    let todos = std::mem::take(&mut *preso(&FEITOS));
    for c in todos {
        if !c.ainda_veiculo() {
            continue;
        }
        // SAFETY: as the caller says; a live vehicle of the title's (its number and kind read just now).
        unsafe {
            let occupied = at::<extern "system" fn(u32) -> u8>(base, &VEHICLE_NONRANDOM_OCCUPANT)(c.id) != 0;
            let owned = at::<extern "system" fn(usize) -> usize>(base, &ENTITY_SCRIPT_OWNER)(c.onde) != 0;
            if carro(base) == Some(c) || occupied || owned {
                ficam.push(c);
            } else {
                at::<extern "system" fn(usize, u32)>(base, &VEHICLE_DELETE)(c.onde, 0);
                tirados += 1;
            }
        }
    }
    preso(&FEITOS).extend(ficam);
    tirados
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_vehicle_rests_on_the_ground_near_the_player() {
        assert!((rest_height(10.0, 11.0, Some(-0.6)) - 10.72).abs() < 1e-4);
        // (On a bridge the title may give the river's bed: then the player's own height.)
        assert!((rest_height(-60.0, 11.0, Some(-0.6)) - 11.85).abs() < 1e-4);
        assert!((rest_height(f32::NAN, 11.0, Some(90.0)) - 12.0).abs() < 1e-4);
    }

    #[test]
    fn the_description_has_a_right_handed_frame() {
        let mut d = Box::new([0u8; DESC_LEN]);
        describe(&mut d, 77, (0.0, 1.0), [1.0, 2.0, 3.0]);
        let at = |o: usize| f32::from_le_bytes(d[o..o + 4].try_into().unwrap());
        assert_eq!((at(0x650), at(0x654)), (1.0, 0.0), "facing north its right is east");
        assert_eq!((at(0x660), at(0x664)), (0.0, 1.0));
        assert_eq!((at(0x680), at(0x684), at(0x688)), (1.0, 2.0, 3.0));
        assert_eq!(u32::from_le_bytes(d[0x630..0x634].try_into().unwrap()), 77);
    }

    #[test]
    fn a_missions_vehicle_is_never_taken_away() {
        assert!(may_take(true, false, false, false) && may_take(false, true, false, false));
        assert!(!may_take(true, true, true, false) && !may_take(true, true, false, true) && !may_take(false, false, false, false));
        assert!(is_ambient(1 << 18) && is_ambient(5 << 18) && !is_ambient(0) && !is_ambient(7 << 18));
    }

    #[test]
    fn what_was_made_is_noted_once_and_the_oldest_is_forgotten() {
        let mut list = Vec::new();
        for n in 0..MOST_MADE + 1 {
            anota(&mut list, n);
            anota(&mut list, n);
        }
        assert_eq!((list.len(), list[0]), (MOST_MADE, 1));
    }
}
