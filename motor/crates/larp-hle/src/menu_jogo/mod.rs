//! The emulator's options inside the title's own options menu (Motor
//! FAVELA, 09/12/2026; plan in
//! `analise-cgbj\estado-sessoes\menu-jogo-0912.md`).
//!
//! Step 0, here: a probe that only reads ([`probe`], `LARP_MENU_JOGO_PROBE=1`).
//! The steps that change the menu come after a run of it with the player.

pub(crate) mod probe;
mod probe_table;

/// The title's hash of a name: Jenkins one-at-a-time over its bytes as they
/// are (the title lowers the case itself where it wants to: `Dev` and `dev`
/// are two keys).
pub fn joaat(name: &str) -> u32 {
    let mut hash: u32 = 0;
    for byte in name.bytes() {
        hash = hash.wrapping_add(u32::from(byte));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

/// What the title's options menu needs of the image, before the title runs:
/// with `LARP_MENU_JOGO_PROBE=1` the probe compares and logs; else nothing.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    // SAFETY: the caller's.
    unsafe { probe::install(base) };
}

#[cfg(test)]
mod tests {
    use super::joaat;

    #[test]
    fn the_hash_of_a_name_is_the_title_s() {
        for (name, hash) in super::probe_table::HASHES {
            assert_eq!(joaat(name), *hash, "{name}");
        }
        assert!(super::probe_table::HASHES.len() >= 10);
        assert_ne!(joaat("Dev"), joaat("dev"));
        assert_eq!(joaat(""), 0);
    }
}
