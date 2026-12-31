//! What the mods hold on the player and on the vehicles, and how each is put back: the faster run, the size, the car without gravity, the top
//! speed, the most stars, the enemies' damage. From the FAVELA engine's `mods_engine.rs` (GPL-3.0-or-later).

use std::sync::{Mutex, PoisonError};

use super::executor;
use super::sitios::*;

/// In the player's component 51, how many times faster it runs.
const RUN_MULTIPLIER: usize = 0x1C0;
const FAST_RUN: f32 = 1.5;
/// How fast a jumping vehicle goes up and ahead.
const JUMP_UP: f32 = 12.0;
const JUMP_AHEAD: f32 = 18.0;
const MOST_WANTED: i32 = 6;
const DRIVER_SEAT: u64 = -1i64 as u64;

pub(super) const SIZES: [f32; 7] = [1.0, 0.75, 0.5, 0.25, 0.1, 1.5, 2.0];
pub(super) const POWERS: [f32; 5] = [0.0, 25.0, 50.0, 100.0, 200.0];
pub(super) const DAMAGE: [f32; 6] = [1.0, 0.25, 0.5, 0.75, 1.5, 2.0];
/// The highest of the row's stars ("—", 0 to 6).
pub(super) const CAPS: usize = MOST_WANTED as usize + 2;

/// The vehicles a mod changed, with what the script functions know each by.
pub(super) type Tocados = Vec<(Coisa, [u64; 2])>;

/// The cap of stars the title has of its own, kept while ours is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Teto {
    title: Option<i32>,
    ours: Option<i32>,
}

impl Teto {
    fn read(&mut self, now: i32) {
        if (1..=MOST_WANTED).contains(&now) && Some(now) != self.ours {
            self.title = Some(now);
        }
    }

    /// Ours let go: the cap to set back, if ours was there.
    fn give_back(&mut self) -> Option<i32> {
        self.ours.take().map(|_| self.title.unwrap_or(MOST_WANTED))
    }
}

/// The player runs faster, or as it was; `antes` had it faster before and is another person now.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn corre(base: usize, ligada: bool, antes: &mut Option<Coisa>) -> Result<(), &'static str> {
    if !there(base, &PED_COMPONENT_51) {
        return Err("mods.result.not_matched");
    }
    let quem = jogador(base).ok_or("mods.result.no_player")?;
    let poe = |c: Coisa, vezes: f32| {
        // SAFETY: as the caller says; a live person's number, and the float is written only where one was read.
        unsafe {
            let component = at::<extern "system" fn(u32) -> usize>(base, &PED_COMPONENT_51)(c.id);
            if !plausible(component) || float(component + RUN_MULTIPLIER).is_none() {
                return false;
            }
            ((component + RUN_MULTIPLIER) as *mut f32).write_unaligned(vezes);
        }
        true
    };
    if let Some(outro) = antes.take()
        && outro != quem
        && outro.ainda()
    {
        poe(outro, 1.0);
    }
    if !poe(quem, if ligada { FAST_RUN } else { 1.0 }) {
        return Err("mods.result.no_player");
    }
    *antes = ligada.then_some(quem);
    Ok(())
}

/// The vehicle the player is in thrown up and ahead.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn pula(base: usize) -> Result<(), &'static str> {
    #[repr(C, align(16))]
    struct Float4([f32; 4]);
    let c = carro(base).ok_or("mods.result.no_vehicle")?;
    if !all_there(base, &[&PHYSICS_COMPONENT, &PHYSICS_SET_VELOCITY]) {
        return Err("mods.result.not_matched");
    }
    let (fx, fy) = frente(c.onde).ok_or("mods.result.no_vehicle")?;
    // SAFETY: as the caller says; each type is the function's, and the vector lives over the call.
    unsafe {
        let physics = at::<extern "system" fn(u32) -> usize>(base, &PHYSICS_COMPONENT)(c.id);
        if !plausible(physics) {
            return Err("mods.result.refused");
        }
        let speed = Float4([fx * JUMP_AHEAD, fy * JUMP_AHEAD, JUMP_UP, 0.0]);
        at::<extern "system" fn(usize, *const Float4)>(base, &PHYSICS_SET_VELOCITY)(physics, &speed);
    }
    Ok(())
}

/// The vehicle the player is in falls no more, noted in `tocados`.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn flutua(base: usize, tocados: &mut Tocados) -> Result<(), &'static str> {
    // SAFETY: as the caller says; the vehicle and yes or no.
    unsafe {
        let (c, r) = meu_carro(base)?;
        chama_em("SET_VEHICLE_GRAVITY", r, &[0])?;
        super::fabrica::anota(tocados, (c, r));
    }
    Ok(())
}

/// The vehicle the player is in goes `percent` faster at most; 0 is as it was.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn acelera(base: usize, percent: f32, tocados: &mut Tocados) -> Result<(), &'static str> {
    // SAFETY: as the caller says; the vehicle and a float.
    unsafe {
        let (c, r) = meu_carro(base)?;
        chama_em("MODIFY_VEHICLE_TOP_SPEED", r, &[f(percent)])?;
        tocados.retain(|(t, _)| *t != c);
        if percent != 0.0 {
            super::fabrica::anota(tocados, (c, r));
        }
    }
    Ok(())
}

/// Script function `name` with `value` on every vehicle of `tocados` that is still there: as the title has it.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn devolve(name: &str, value: u64, tocados: &mut Tocados) {
    for (c, r) in std::mem::take(tocados) {
        // SAFETY: as the caller says; asked first whether the reference still names something.
        unsafe {
            if c.ainda_veiculo() && sim("DOES_ENTITY_EXIST", &r) {
                let _ = chama_em(name, r, &[value]);
            }
        }
    }
}

/// The player in the driver's seat of the last vehicle it used.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn entra_no_ultimo() -> Result<(), &'static str> {
    // SAFETY: as the caller says; the person, the vehicle, the seat.
    unsafe {
        let me = eu()?;
        let v = ultimo_veiculo().ok_or("mods.result.no_last")?;
        chama("SET_PED_INTO_VEHICLE", &[me[0], me[1], v[0], v[1], DRIVER_SEAT]).map(drop)
    }
}

/// The player's wanted level set to `to`.
///
/// # Safety
/// On the title's script thread.
unsafe fn estrelas(base: usize, me: [u64; 2], to: i32) -> Result<(), &'static str> {
    match jogador(base) {
        // (The title's own, as the other engine did it: the script function is for giving stars.)
        Some(quem) if there(base, &SET_WANTED) => {
            // SAFETY: as the caller says; the live player.
            unsafe { at::<extern "system" fn(usize, i32, u8, u8, u8)>(base, &SET_WANTED)(quem.onde, to, 1, 1, 1) };
            Ok(())
        }
        // SAFETY: as the caller says; the person and the level.
        _ => unsafe { chama_em("SET_WANTED_LEVEL_FOR_PED", me, &[to as u32 as u64]) }.map(drop),
    }
}

/// The player's wanted level at `to`, from one star on.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn estrelas_exatas(base: usize, to: i32) -> Result<(), &'static str> {
    // SAFETY: as the caller says.
    unsafe { estrelas(base, eu()?, to.clamp(1, MOST_WANTED)) }
}

/// The last vehicle the player used, as the script functions know it, if it is still there.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn ultimo_veiculo() -> Option<[u64; 2]> {
    // SAFETY: as the caller says; it takes nothing.
    let v = unsafe { chama("GET_PLAYERS_LAST_VEHICLE", &[]) }.ok()?;
    // SAFETY: as the caller says; what the function gave back.
    (v[0] != 0 && unsafe { sim("DOES_ENTITY_EXIST", &[v[0], v[1]]) }).then_some([v[0], v[1]])
}

/// One star less.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn uma_a_menos(base: usize) -> Result<(), &'static str> {
    // SAFETY: as the caller says.
    unsafe {
        let me = eu()?;
        match chama_em("GET_PLAYER_WANTED_LEVEL", me, &[])?[0] as u32 as i32 {
            n if n > 0 => estrelas(base, me, n.min(MOST_WANTED) - 1),
            _ => Err("mods.result.no_stars"),
        }
    }
}

/// The most stars held at `cap`; negative: the title's own again. "Never wanted" goes before it.
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn teto(base: usize, cap: i32, nunca: bool, teto: &mut Teto) -> Result<(), &'static str> {
    // SAFETY: as the caller says; a number, or nothing.
    unsafe {
        if cap < 0 {
            // (With "never wanted" on, the title's is given back when that goes off.)
            if let Some(volta) = teto.give_back().filter(|_| !nunca) {
                chama("SET_MAX_WANTED_LEVEL", &[volta as u32 as u64])?;
            }
            return Ok(());
        }
        if nunca {
            return Ok(());
        }
        let now = chama("GET_MAX_WANTED_LEVEL", &[])?[0] as u32 as i32;
        teto.read(now);
        if now != cap {
            chama("SET_MAX_WANTED_LEVEL", &[cap as u32 as u64])?;
        }
        teto.ours = Some(cap);
        let me = eu()?;
        if chama_em("GET_PLAYER_WANTED_LEVEL", me, &[])?[0] as u32 as i32 > cap {
            estrelas(base, me, cap)?;
        }
    }
    Ok(())
}

/// What people who are not players do to the player, times `vezes` (1: as the title has it).
///
/// # Safety
/// On the title's script thread.
pub(super) unsafe fn dano(vezes: f32) -> Result<(), &'static str> {
    // SAFETY: as the caller says; the player's number and a float (read in the handler: a byte, a float, one field of the player's).
    unsafe { chama("_SET_AI_PLAYER_DEFENSE_MODIFIER_AGAINST_AI", &[numero()?, f(vezes)]) }.map(drop)
}

/// The axes of the entity at `entity`, if they are a frame: three of one length (within what a size can be), at right angles.
fn axes_of(entity: usize) -> Option<[[f32; 3]; 3]> {
    let mut b = [0u8; 48];
    if !here(entity + AXES, &mut b) {
        return None;
    }
    let row = |r: usize| -> [f32; 3] { std::array::from_fn(|k| f32::from_le_bytes(std::array::from_fn(|n| b[r * 16 + k * 4 + n]))) };
    let rows = [row(0), row(1), row(2)];
    let dot = |a: [f32; 3], c: [f32; 3]| a[0] * c[0] + a[1] * c[1] + a[2] * c[2];
    let l = dot(rows[0], rows[0]).sqrt();
    let frame = l.is_finite()
        && (0.02..=10.0).contains(&l)
        && rows.iter().all(|r| (dot(*r, *r).sqrt() - l).abs() <= 0.03 * l)
        && [(0, 1), (0, 2), (1, 2)].iter().all(|&(a, c)| dot(rows[a], rows[c]).abs() <= 0.03 * l * l);
    frame.then_some(rows)
}

/// The entity at `entity` at size `size`: its axes made that long, the way it faces kept. False where they are no frame (nothing is written).
///
/// # Safety
/// `entity` is a live entity of the title's.
pub(super) unsafe fn tamanho(entity: usize, size: f32) -> bool {
    let Some(rows) = axes_of(entity) else { return false };
    for (r, v) in rows.iter().enumerate() {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        for (k, c) in v.iter().enumerate() {
            // SAFETY: as the caller says; these floats were readable just now.
            unsafe { ((entity + AXES + r * 16 + k * 4) as *mut f32).write_volatile(c / l * size) };
        }
    }
    true
}

/// The people whose root bone has another size.
static OSSOS: Mutex<Vec<[u64; 2]>> = Mutex::new(Vec::new());

/// The player's root bone made `size` times as big by the title's own function, on the executor; with 1, everybody's it was done to.
pub(super) fn osso(size: f32) {
    if size == 1.0 && OSSOS.lock().unwrap_or_else(PoisonError::into_inner).is_empty() {
        return;
    }
    let feito = executor::post(
        "player_size",
        Box::new(move |_| {
            let v = vector_cells([size; 3]);
            let mut ossos = OSSOS.lock().unwrap_or_else(PoisonError::into_inner);
            // SAFETY: a job of the executor, on its thread; the person, the bone, a vector.
            unsafe {
                if size == 1.0 {
                    for r in std::mem::take(&mut *ossos) {
                        if sim("DOES_ENTITY_EXIST", &r) {
                            let _ = chama_em("_SET_PED_RAGDOLL_BONE_SCALE", r, &[0, v[0], v[1]]);
                        }
                    }
                } else if let Ok(me) = eu()
                    && chama_em("_SET_PED_RAGDOLL_BONE_SCALE", me, &[0, v[0], v[1]]).is_ok()
                {
                    super::fabrica::anota(&mut ossos, me);
                }
            }
            true
        }),
    );
    if let Err(why) = feito {
        tracing::info!("mods: size: the root bone is left alone: {why}");
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_size_keeps_the_way_the_person_faces() {
        let mut e = vec![0f32; 64];
        let rows = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        for (r, v) in rows.iter().enumerate() {
            e[16 + r * 4..][..3].copy_from_slice(v);
        }
        let onde = e.as_mut_ptr() as usize;
        // SAFETY: the buffer is the entity.
        unsafe {
            assert!(tamanho(onde, 0.5) && tamanho(onde, 0.5), "again and again: the same size");
            assert_eq!(axes_of(onde).unwrap(), rows.map(|r| r.map(|c| c * 0.5)));
            assert!(tamanho(onde, 1.0));
        }
        assert_eq!(axes_of(onde).unwrap(), rows);
        // What is no frame is left alone.
        e[16] = 9.0;
        // SAFETY: as above.
        assert!(!unsafe { tamanho(e.as_mut_ptr() as usize, 2.0) });
        assert_eq!(e[16], 9.0);
    }

    #[test]
    fn the_titles_cap_of_stars_comes_back() {
        let mut t = Teto::default();
        assert_eq!(t.give_back(), None, "never ours: nothing is set");
        t.read(5);
        t.ours = Some(2);
        // (Ours read back is not the title's, nor is the 0 of "never wanted".)
        t.read(2);
        t.read(0);
        assert_eq!((t.give_back(), t.give_back()), (Some(5), None));
        t = Teto { title: None, ours: Some(1) };
        assert_eq!(t.give_back(), Some(MOST_WANTED));
    }
}
