//! The player's wanted level, read and never written: the light bar of a
//! DualSense flashes red and blue while the police are after the player
//! (`modules::gameinput::playstation`).
//!
//! The title keeps a wanted component for a person in a pool, found from the
//! person's id. [`read_level`] walks the same tables its lookup walks, with reads
//! that cannot fault, from any thread; no function of the title is called and
//! nothing of it is changed.
//!
//! Where the local player, the lookup and the level lie in build 1.0.2.1 comes
//! from El1xr (`modmenu/wanted.rs`, GPL-3.0-or-later), which names VIper's map
//! (Ancient-Souzou/Whiplash-Contribution, LGPL-2.1) and cold-project-vi (GPL-3.0)
//! as its source. The tables were read in the user's own copy of the title. The
//! lookup's bytes are not kept here, only their hash: another build has another
//! one, and then there is no level.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, OnceLock};
use std::time::Instant;

/// The lookup (person's id in, component out): its offset in the image, its
/// length, and the FNV-1a (64 bits) of its bytes, its globals' places included.
const LOOKUP: usize = 0xD0_1E10;
const LOOKUP_LEN: usize = 0x4B;
const LOOKUP_HASH: u64 = 0x2A67_5B25_E53E_3F65;
/// The local player's person (a pointer), and a person's id in it.
const PLAYER: usize = 0xAB5_6E38;
const ID: usize = 0x9C;
/// The lookup's globals: indices a person has, the index table, the pools.
const STRIDE: usize = 0xABB_EECC;
const INDICES: usize = 0xABB_EED8;
const POOLS: usize = 0xABB_EEE8;
/// The component's column of the index table.
const COLUMN: u32 = 0x4A;
/// In the pools: the components' memory and the size of one.
const POOL_AT: usize = 0x4A0;
const POOL_SIZE: usize = 0x4A8;
/// The level in the component: 0, then the stars.
const LEVEL: usize = 0x5F2C;
/// More than the title gives: what was read is not a level.
const MOST: u32 = 6;
/// The level is read again after this long.
const EVERY_MS: u64 = 100;

/// Reads title memory; false when it is not readable.
type Read<'a> = &'a dyn Fn(usize, &mut [u8]) -> bool;

fn number<const N: usize>(read: Read, at: usize) -> Option<u64> {
    let mut bytes = [0u8; N];
    read(at, &mut bytes).then(|| bytes.iter().rev().fold(0, |all, &b| all << 8 | u64::from(b)))
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Whether the image at `base` is the build the offsets are for.
fn known(read: Read, base: usize) -> bool {
    let mut code = [0u8; LOOKUP_LEN];
    read(base + LOOKUP, &mut code) && fnv(&code) == LOOKUP_HASH
}

/// The step of [`walk`] that found no level, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Miss {
    /// The player pointer itself cannot be read.
    PlayerUnreadable,
    /// The player pointer is null (or nearly): no player yet.
    PlayerNull,
    /// The person's id cannot be read.
    IdUnreadable,
    /// What was read as the id is not a person's.
    IdNotPerson,
    /// The stride, the index table or its entry cannot be read.
    IndexUnreadable,
    /// The person has no wanted component (index 0xFFFF).
    NoComponent,
    /// The pools, or the component's place in them, cannot be read.
    PoolsUnreadable,
    /// The level in the component cannot be read.
    LevelUnreadable,
    /// What was read as the level is more than the title gives.
    Strange,
}

impl Miss {
    fn what(self) -> &'static str {
        match self {
            Miss::PlayerUnreadable => "player pointer unreadable",
            Miss::PlayerNull => "player pointer null",
            Miss::IdUnreadable => "person id unreadable",
            Miss::IdNotPerson => "person id out of the person mask",
            Miss::IndexUnreadable => "index table unreadable",
            Miss::NoComponent => "no wanted component (index 0xFFFF)",
            Miss::PoolsUnreadable => "component pools unreadable",
            Miss::LevelUnreadable => "level in the component unreadable",
            Miss::Strange => "level value out of range",
        }
    }
}

/// The level of the player in the image at `base`, as the title finds it;
/// otherwise the step that failed and the value it read there.
fn walk(read: Read, base: usize) -> Result<u32, (Miss, u64)> {
    let player = number::<8>(read, base + PLAYER).ok_or((Miss::PlayerUnreadable, 0))? as usize;
    if player < 0x1_0000 {
        return Err((Miss::PlayerNull, player as u64));
    }
    let id = number::<4>(read, player + ID).ok_or((Miss::IdUnreadable, player as u64))? as u32;
    if id & 0x3E_0000 != 0x6_0000 {
        return Err((Miss::IdNotPerson, u64::from(id)));
    }
    let unreadable = (Miss::IndexUnreadable, u64::from(id));
    let stride = number::<4>(read, base + STRIDE).ok_or(unreadable)? as u32;
    let row = (id & 0x1_FFFF).wrapping_mul(stride).wrapping_add(COLUMN);
    let indices = number::<8>(read, base + INDICES).ok_or(unreadable)? as usize;
    let index = number::<2>(read, indices + row as usize * 2).ok_or(unreadable)?;
    if index == 0xFFFF {
        return Err((Miss::NoComponent, u64::from(id)));
    }
    let pools = number::<8>(read, base + POOLS).ok_or((Miss::PoolsUnreadable, 0))? as usize;
    let size = number::<8>(read, pools + POOL_SIZE).ok_or((Miss::PoolsUnreadable, pools as u64))?;
    let at = number::<8>(read, pools + POOL_AT).ok_or((Miss::PoolsUnreadable, pools as u64))?;
    let component = index.wrapping_mul(size).wrapping_add(at);
    let level = number::<4>(read, (component as usize).wrapping_add(LEVEL))
        .ok_or((Miss::LevelUnreadable, component))? as u32;
    if level > MOST {
        return Err((Miss::Strange, u64::from(level)));
    }
    Ok(level)
}

/// The level of the player in the image at `base`, as the title finds it;
/// `None` without a player or a component.
#[cfg(test)]
fn read_level(read: Read, base: usize) -> Option<u32> {
    walk(read, base).ok()
}

/// Logs, once each, every step where the walk stops, and the first level
/// that was read: a run where the light bar never flashes then tells whether
/// the chain does not reach the level or the player was never wanted.
fn note(result: Result<u32, (Miss, u64)>) {
    use std::sync::atomic::AtomicU32;
    /// One bit a [`Miss`], and the top bit for the first level read.
    static SEEN: AtomicU32 = AtomicU32::new(0);
    let bit = match result {
        Ok(_) => 1 << 31,
        Err((miss, _)) => 1 << miss as u32,
    };
    if SEEN.fetch_or(bit, Ordering::Relaxed) & bit != 0 {
        return;
    }
    match result {
        Ok(level) => tracing::info!(level, "wanted level: first read through the whole chain"),
        Err((miss, value)) => tracing::info!(
            step = miss.what(),
            value = format_args!("{value:#x}"),
            "wanted level: the read stops here (logged once a step)"
        ),
    }
}

/// The player's wanted level, at most [`EVERY_MS`] old; 0 when it cannot be read.
pub fn level() -> u32 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    static KNOWN: OnceLock<bool> = OnceLock::new();
    /// When the level is read next, in ms, above the level in the low byte.
    static LAST: AtomicU64 = AtomicU64::new(0);
    let Some(base) = crate::runtime::main_image() else { return 0 };
    let now = START.elapsed().as_millis() as u64;
    let last = LAST.load(Ordering::Relaxed);
    if now < last >> 8 {
        return (last & 0xFF) as u32;
    }
    let here: Read = &here;
    let known = *KNOWN.get_or_init(|| {
        let known = known(here, base);
        tracing::info!(known, "wanted level: whether this build's is read (the light bar's police flash)");
        known
    });
    let level = if known {
        let result = walk(here, base);
        note(result);
        result.unwrap_or(0)
    } else {
        0
    };
    let before = (last & 0xFF) as u32;
    if level != before {
        tracing::info!(before, level, "wanted level");
    }
    LAST.store((now + EVERY_MS) << 8 | u64::from(level), Ordering::Relaxed);
    level
}

/// The player's wanted level read now, not the one kept for the light bar
/// (the mods' "one star more" and "one star less", from the title's own
/// thread); `None` where this build's is not read, or there is no player.
pub fn level_now() -> Option<u32> {
    let base = crate::runtime::main_image()?;
    let here: Read = &here;
    if !known(here, base) {
        return None;
    }
    walk(here, base).ok()
}

/// Our own memory, read without faulting.
#[cfg(windows)]
fn here(at: usize, into: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0;
    // SAFETY: our own process; the call answers an unreadable address with
    // false, and `into` has room for what is asked.
    let ok = unsafe {
        ReadProcessMemory(GetCurrentProcess(), at as *const _, into.as_mut_ptr().cast(), into.len(), &mut got)
    };
    ok != 0 && got == into.len()
}

#[cfg(not(windows))]
fn here(_: usize, _: &mut [u8]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A title with the player's id 0x60003, 100 indices a person, component 2
    /// of 0x6000 bytes, and `level` in it.
    fn title(level: u32) -> HashMap<usize, u8> {
        let mut memory = HashMap::new();
        let mut put = |at: usize, bytes: &[u8]| {
            for (i, &b) in bytes.iter().enumerate() {
                memory.insert(at + i, b);
            }
        };
        let base = 0x1_4000_0000;
        put(base + PLAYER, &0x50_0000u64.to_le_bytes());
        put(0x50_0000 + ID, &0x6_0003u32.to_le_bytes());
        put(base + STRIDE, &100u32.to_le_bytes());
        put(base + INDICES, &0x60_0000u64.to_le_bytes());
        put(0x60_0000 + (300 + COLUMN as usize) * 2, &2u16.to_le_bytes());
        put(base + POOLS, &0x70_0000u64.to_le_bytes());
        put(0x70_0000 + POOL_AT, &0x80_0000u64.to_le_bytes());
        put(0x70_0000 + POOL_SIZE, &0x6000u64.to_le_bytes());
        put(0x80_0000 + 2 * 0x6000 + LEVEL, &level.to_le_bytes());
        memory
    }

    fn level_in(memory: &HashMap<usize, u8>) -> Option<u32> {
        read_level(
            &|at, into| {
                into.iter_mut().enumerate().all(|(i, b)| memory.get(&(at + i)).map(|&v| *b = v).is_some())
            },
            0x1_4000_0000,
        )
    }

    #[test]
    fn the_level_is_found_as_the_title_finds_it() {
        assert_eq!(level_in(&title(0)), Some(0));
        assert_eq!(level_in(&title(3)), Some(3));
    }

    #[test]
    fn nothing_readable_or_no_level_is_none() {
        assert_eq!(level_in(&HashMap::new()), None);
        assert_eq!(level_in(&title(1000)), None);
        let mut gone = title(3);
        for i in 0..2 {
            gone.insert(0x60_0000 + (300 + COLUMN as usize) * 2 + i, 0xFF);
        }
        assert_eq!(level_in(&gone), None);
    }

    #[test]
    fn the_walk_names_the_step_that_failed() {
        let walk_in = |memory: &HashMap<usize, u8>| {
            walk(
                &|at, into| {
                    into.iter_mut().enumerate().all(|(i, b)| memory.get(&(at + i)).map(|&v| *b = v).is_some())
                },
                0x1_4000_0000,
            )
        };
        let base = 0x1_4000_0000;
        let set = |memory: &mut HashMap<usize, u8>, at: usize, bytes: &[u8]| {
            for (i, &b) in bytes.iter().enumerate() {
                memory.insert(at + i, b);
            }
        };
        assert_eq!(walk_in(&title(2)), Ok(2));
        assert_eq!(walk_in(&HashMap::new()), Err((Miss::PlayerUnreadable, 0)));
        let mut memory = title(2);
        set(&mut memory, base + PLAYER, &0u64.to_le_bytes());
        assert_eq!(walk_in(&memory), Err((Miss::PlayerNull, 0)));
        let mut memory = title(2);
        set(&mut memory, 0x50_0000 + ID, &0x1234u32.to_le_bytes());
        assert_eq!(walk_in(&memory), Err((Miss::IdNotPerson, 0x1234)));
        let mut memory = title(2);
        set(&mut memory, 0x60_0000 + (300 + COLUMN as usize) * 2, &0xFFFFu16.to_le_bytes());
        assert_eq!(walk_in(&memory), Err((Miss::NoComponent, 0x6_0003)));
        assert_eq!(walk_in(&title(1000)), Err((Miss::Strange, 1000)));
        let mut memory = title(2);
        memory.remove(&(0x80_0000 + 2 * 0x6000 + LEVEL));
        assert_eq!(walk_in(&memory).map_err(|(miss, _)| miss), Err(Miss::LevelUnreadable));
    }

    #[test]
    fn another_build_is_not_known() {
        assert!(!known(&|_, into| { into.fill(0); true }, 0x1_4000_0000));
        assert!(!known(&|_, _| false, 0x1_4000_0000));
    }
}
