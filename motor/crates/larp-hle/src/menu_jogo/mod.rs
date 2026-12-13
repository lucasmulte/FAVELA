//! The emulator's options inside the title's own options menu (Motor
//! FAVELA, 09/12/2026; plan in
//! `analise-cgbj\estado-sessoes\menu-jogo-0912.md`).
//!
//! Step 0: a probe that only reads ([`probe`], `LARP_MENU_JOGO_PROBE=1`).
//! Step 3: texts of ours where the title has none (`text`,
//! `LARP_MENU_JOGO_TEXT=1`). Steps 4 and 5: rows of ours on the Display
//! page (`rows`, `LARP_MENU_JOGO_ROWS=1` for the one of the FPS counter,
//! `all` for every one). Step 6: rows that choose among several values
//! (`lists`, `LARP_MENU_JOGO_LISTS=dlss,fg,...` or `all`: one on a member of
//! the title's whose row is borrowed, the others on copies of that row).
//! Step 7: a ninth tab, "Gráficos", that takes all of these rows in the
//! stead of the Display page (`tab`, `LARP_MENU_JOGO_TAB=1`: since 12/12
//! with the words of the PC's own Graphics tab and without its PC rows;
//! `pc` keeps them, `nosso` is the key of our own of 10/12, registered and
//! not shown). The row "Sair
//! do jogo" (`rows`, 10/12): on unless `LARP_MENU_JOGO_SAIR=0`, so with no
//! switch given the texts and the rows' hook go in for it alone; it is last
//! on whichever page the rows of ours go to.

mod lists;
pub(crate) mod probe;
mod probe_more;
mod probe_table;
mod rows;
mod tab;
mod text;

/// The title's hash of a name: Jenkins one-at-a-time over its bytes as they
/// are (the title lowers the case itself where it wants to: `Dev` and `dev`
/// are two keys).
pub const fn joaat(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut hash: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        hash = hash.wrapping_add(bytes[i] as u32);
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
        i += 1;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash.wrapping_add(hash << 15)
}

/// What the title's options menu needs of the image, before the title runs
/// and after the settings were read: with `LARP_MENU_JOGO_PROBE=1` the
/// probe compares and logs (first: it sees the image as it was); with
/// `LARP_MENU_JOGO_TEXT=1` the title's lookup of texts is wrapped; with
/// `LARP_MENU_JOGO_ROWS` the Display page gets rows of ours, and with
/// `LARP_MENU_JOGO_LISTS` choosers; with `LARP_MENU_JOGO_TAB=1` these go to
/// a tab of ours instead (so the tab goes in before them); and unless
/// `LARP_MENU_JOGO_SAIR=0` the same page gets the row "Sair do jogo" (with
/// the texts it needs).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    // SAFETY: the caller's.
    unsafe {
        probe::install(base);
        text::install(base);
        tab::install(base);
        rows::install(base);
        lists::install(base);
    }
}

/// The bytes the probe compares at the place it calls `name`, if it
/// compares code there (for the tests of `crate::pause_sair`).
#[cfg(test)]
pub(crate) fn probe_bytes(name: &str) -> Option<&'static [u8]> {
    probe_table::ITEMS.iter().find(|item| item.name == name).and_then(|item| match item.kind {
        probe::Kind::Code(bytes) => Some(bytes),
        _ => None,
    })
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
        // (A const fn: a key can be a constant.)
        const DISPLAY: u32 = joaat("Display");
        assert_eq!(DISPLAY, 0x8cb1_18f1);
    }
}
