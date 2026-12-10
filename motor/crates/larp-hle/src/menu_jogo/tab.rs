//! `LARP_MENU_JOGO_TAB=1` (off unless given): a tab of ours, "Gráficos", in
//! the title's options menu, after its own eight; the rows of ours
//! (`rows`, `LARP_MENU_JOGO_ROWS`) and the choosers (`lists`,
//! `LARP_MENU_JOGO_LISTS`) go to it in the stead of the Display page. Step 7
//! of the plan (`analise-cgbj\estado-sessoes\menu-jogo-0912.md`). With
//! neither of those two switches the tab would be empty, and it is not put;
//! with either, it is registered only if what they ask for went in (looked
//! at when the options are made, after everything was installed).
//!
//! What the title does (build 1.0.2.1; the tabs' builder +0x23a5590 is in
//! the bytes the probe wrote to the log of the player's run of 10/12/2026,
//! read instruction by instruction): the builder is called once, at
//! +0x23a551c, when the options are made, with the options' object; it
//! registers each of its eight tabs with `register(owner, &key, category,
//! sub-key, group)` (+0x23a5790). The key is the title's hash of the tab's
//! name in TitleCase, the category of the same name in lower case; the
//! sub-key is the text of the tab's name (Display's 0xc399a717); the group
//! is `default` for all but Controls and Account, which the list builder
//! treats apart. A page shows a member of the settings whose group record
//! names its key; an invented key is named by none, so the tab holds only
//! what we put on it.
//!
//! From the notes of XLauncher V3 (GPL-3.0; facts only, no code of it): the
//! same call, made once more after the builder returns, registers tabs the
//! console leaves out (Graphics, and Dev with a sub-key of its own, whose
//! name was given by its own texts), seen in the game. Ours is so registered,
//! with category `graphics` (which no tab of the console's uses) and group
//! `default`; its key and sub-key are ours, answered by `text`.
//!
//! NOT PROVEN: the register's body is not in the log (what it does with a
//! key no member names, and with a ninth tab); that the tab's name is asked
//! for by its sub-key through the lookup `text` wraps. The log says
//! `menu tab: registered` each time the options are made; the player sees
//! whether a ninth tab is there.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use super::joaat;

/// A place of the title's code and the bytes it is to have.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    what: &'static str,
}

/// The call of the tabs' builder (from the notes; compared before it is
/// taken).
const BUILD_CALL: Site = Site { rva: 0x23a_551c, bytes: &[0xE8, 0x6F, 0x00, 0x00, 0x00], what: "the call of the tabs' builder" };
/// The builder's first instructions (`push rsi; push rdi; sub rsp, 58h;
/// mov rsi, rcx`), in the log.
const BUILDER: Site = Site { rva: 0x23a_5590, bytes: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE], what: "the tabs' builder" };
/// The register's first instructions (from the notes: its body is not in
/// the log).
const REGISTER: Site = Site {
    rva: 0x23a_5790,
    bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x40],
    what: "the register of a tab",
};
/// The Display tab's registration, in the log: `mov dword [rdx], Display;
/// call register` (its own key and call, as ours are made).
const DISPLAY_REGISTERED: Site = Site {
    rva: 0x23a_565f,
    bytes: &[0xC7, 0x02, 0xF1, 0x18, 0xB1, 0x8C, 0xE8, 0x26, 0x01, 0x00, 0x00],
    what: "the Display tab's registration",
};
const SITES: [&Site; 4] = [&BUILD_CALL, &BUILDER, &REGISTER, &DISPLAY_REGISTERED];

/// The Display page's key (the title's hash of `Display`): where the rows
/// go without the tab.
pub(super) const DISPLAY: u32 = joaat("Display");
/// Our tab's key, and the text key of its name (its sub-key).
pub(super) const KEY: u32 = joaat("favela_graphics_tab");
pub(super) const NAME: u32 = joaat("favela_tab");
/// The category (`graphics`, which no tab of the console's uses) and the
/// group (`default`, the Display tab's).
const CATEGORY: u32 = joaat("graphics");
const GROUP: u32 = joaat("default");
/// The keys of the title's eight tabs, and of the two it leaves out
/// (Graphics, Dev), in the log: ours is none of them.
#[cfg(test)]
const TITLE_TABS: [u32; 10] = [0x1b24_3adf, 0x8555_6c49, 0xbd09_c566, 0x8cb1_18f1, 0xe1fa_e40b, 0xb2a8_1841, 0xb866_13ff, 0x5926_d505, 0x7a62_ca2d, 0xea7b_6536];

/// The key the register reads (a place that lives as long as the process).
static KEY_CELL: AtomicU32 = AtomicU32::new(KEY);
/// The title's image (0 until the call is ours).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Whether the tab is put (then the rows go to it).
static PUT: AtomicBool = AtomicBool::new(false);
/// For the log: times the options were made.
static MADE: AtomicU32 = AtomicU32::new(0);

fn asked() -> bool {
    std::env::var("LARP_MENU_JOGO_TAB").is_ok_and(|v| v.trim() == "1")
}

/// Whether the switch asks for the tab (its name is then needed).
pub(super) fn on() -> bool {
    asked()
}

/// The page the rows of ours and the choosers go to: our tab if it is put,
/// else Display.
pub(super) fn page() -> u32 {
    if PUT.load(Ordering::Relaxed) { KEY } else { DISPLAY }
}

/// The texts of ours the tab needs, by name: its name (by its key, its
/// sub-key and the category, whichever the title asks for: answered only
/// where the title has no text, as every text of ours).
pub(super) fn named() -> Vec<(String, String)> {
    if !asked() {
        return Vec::new();
    }
    let name = larp_core::i18n::text("game_menu.tab").to_owned();
    vec![("favela_graphics_tab".to_owned(), name.clone()), ("favela_tab".to_owned(), name)]
}

/// The same by raw key: the category's.
pub(super) fn raw() -> Vec<(u32, String)> {
    if !asked() {
        return Vec::new();
    }
    vec![(CATEGORY, larp_core::i18n::text("game_menu.tab").to_owned())]
}

/// Whether anything of ours goes on the tab: the On/Off rows or the
/// choosers, installed (not only asked for).
fn something_on_it() -> bool {
    super::rows::puts_rows() || super::lists::installed()
}

/// In the stead of the tabs' builder at its one call (`owner`: the options'
/// object): the builder, then our tab.
unsafe extern "system" fn built(owner: usize) {
    type Builder = unsafe extern "system" fn(usize);
    type Register = unsafe extern "system" fn(usize, *const u32, u32, u32, u32);
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title's own builder, compared at the start, with its own
    // argument.
    unsafe {
        let builder: Builder = std::mem::transmute(base + BUILDER.rva);
        builder(owner);
    }
    let made = MADE.fetch_add(1, Ordering::Relaxed) + 1;
    // (Asked when the options are made, after everything was put in: the
    // switches may ask for rows that then failed to go in.)
    if !something_on_it() {
        if made == 1 {
            tracing::warn!("menu tab: neither the rows of ours nor the choosers went in (see the menu rows and menu lists lines): the tab would be empty and is not registered");
        }
        return;
    }
    // SAFETY: the title's register, compared at the start, with the
    // arguments its builder gives it (the fifth on the stack, as the
    // builder puts it at [rsp+20h]).
    unsafe {
        let register: Register = std::mem::transmute(base + REGISTER.rva);
        register(owner, KEY_CELL.as_ptr().cast_const(), CATEGORY, NAME, GROUP);
    }
    if made <= 4 || made.is_power_of_two() {
        tracing::info!(made, key = format_args!("{KEY:#010x}"), name = format_args!("{NAME:#010x}"), "menu tab: registered after the title's eight tabs (LARP_MENU_JOGO_TAB=1)");
    }
}

/// The mapped image's size, from its headers.
///
/// # Safety
/// `base` is a mapped image.
unsafe fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// Which place differs from build 1.0.2.1, by `read` (an RVA and how many
/// bytes; `None` if not in the image).
fn differing(read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<&'static str> {
    SITES.iter().find(|site| read(site.rva, site.bytes.len()).as_deref() != Some(site.bytes)).map(|site| site.what)
}

/// Puts our tab after the title's, if the switch asks for it, something is
/// to go on it, and the image is build 1.0.2.1 at every place used; else
/// changes nothing (and the rows stay on Display).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    if !asked() {
        return;
    }
    if super::rows::mode().is_none() && !super::lists::on() {
        tracing::warn!("menu tab: LARP_MENU_JOGO_TAB=1 with neither LARP_MENU_JOGO_ROWS nor LARP_MENU_JOGO_LISTS: the tab would be empty and is not put");
        return;
    }
    if !super::text::wrapped() {
        tracing::warn!("menu tab: the texts of ours are not in (see the line above): no tab is put, it would show with no name");
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n).is_some_and(|end| end <= size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some(what) = differing(&read) {
        tracing::warn!("menu tab: {what} differs (another build?): no tab is put; the rows of ours stay on the Display page");
        return;
    }
    BASE.store(base, Ordering::Release);
    let call: &[u8; 5] = BUILD_CALL.bytes.try_into().expect("5 bytes");
    // SAFETY: the caller's promise; the five bytes are the call compared
    // above; `built` has the builder's signature at this one site.
    match unsafe { larp_loader::call_site(base + BUILD_CALL.rva, call, built as *const () as usize) } {
        Ok(()) => {
            PUT.store(true, Ordering::Relaxed);
            tracing::info!(
                key = format_args!("{KEY:#010x}"),
                "menu tab: a tab of ours follows the title's eight, and the rows of ours and the choosers go to it in the stead of Display (LARP_MENU_JOGO_TAB=1)"
            );
        }
        Err(e) => tracing::warn!(error = %e, "menu tab: the builder's call was not taken: no tab is put; the rows of ours stay on the Display page"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_agree_with_each_other() {
        // The call goes to the builder; the Display tab's call to the register.
        let rel = i32::from_le_bytes(BUILD_CALL.bytes[1..5].try_into().unwrap());
        assert_eq!((BUILD_CALL.rva + 5).wrapping_add_signed(rel as isize), BUILDER.rva);
        let rel = i32::from_le_bytes(DISPLAY_REGISTERED.bytes[7..11].try_into().unwrap());
        assert_eq!((DISPLAY_REGISTERED.rva + 11).wrapping_add_signed(rel as isize), REGISTER.rva);
        assert_eq!(u32::from_le_bytes(DISPLAY_REGISTERED.bytes[2..6].try_into().unwrap()), DISPLAY);
    }

    #[test]
    fn our_keys_are_none_of_the_title_s() {
        assert_eq!((CATEGORY, GROUP, DISPLAY), (0xbc09_8ed9, 0xe4df_46d5, 0x8cb1_18f1));
        for key in [KEY, NAME] {
            assert!(!TITLE_TABS.contains(&key), "{key:#x}");
            assert!(![CATEGORY, GROUP, 0xc399_a717, 0x9a46_cdb1].contains(&key), "{key:#x}");
        }
        assert_ne!(KEY, NAME);
        assert_eq!(KEY_CELL.load(Ordering::Relaxed), KEY);
    }

    #[test]
    fn any_place_off_is_refused() {
        let image = |but: Option<usize>| {
            move |rva: usize, n: usize| -> Option<Vec<u8>> {
                let mut bytes = SITES.iter().find(|s| s.rva == rva)?.bytes.to_vec();
                if but == Some(rva) {
                    bytes[0] ^= 1;
                }
                bytes.get(..n).map(<[u8]>::to_vec)
            }
        };
        assert_eq!(differing(&image(None)), None);
        for site in SITES {
            assert_eq!(differing(&image(Some(site.rva))), Some(site.what));
        }
    }

    #[test]
    fn without_the_switch_the_page_is_display_and_no_text_is_asked() {
        // (The tests' environment has no LARP_MENU_JOGO_TAB.)
        assert_eq!(page(), DISPLAY);
        assert!(named().is_empty() && raw().is_empty());
        // (Nothing installed: the tab would not be registered.)
        assert!(!something_on_it());
    }
}
