//! `LARP_MENU_JOGO_LISTS` (off unless given): rows of the title's own
//! options menu that choose among several values of an option of ours (the
//! DLSS mode, frame generation and its target, ray tracing, the frame-rate
//! cap, the quality profile, the window, Reflex, Anti-Lag...), on our page
//! (Display, or our tab with `LARP_MENU_JOGO_TAB=1`), under our heading.
//! Step 6 of the plan in `analise-cgbj\estado-sessoes\menu-jogo-0912.md`; the
//! study behind it is `analise-cgbj\arquitetura\menu-jogo-seletores-0912.md`.
//!
//! The switch names the choosers, in order, by comma (`1` is `dlss`; `all`
//! is every one, [`ALL`], the console and the graphics preset first):
//! `console` (Series X or Series S: the preset follows it, see
//! `larp_game::profiles::follow_console`; it takes hold at a restart, which
//! the row of ours just below it does), `dlss` (the upscaler's mode:
//! DLAA/native, quality, balanced, performance...), `fg` (frame generation:
//! off, 2x to 6x, dynamic, dynamic NVIDIA), `fgt` (dynamic frame
//! generation's target), `rt` (ray tracing: off, emulated, RT Cores),
//! `profile` (the graphics preset: low, medium, high, ultra, or custom when
//! the options are none of them, which changes nothing when picked), `fps`
//! (the title's frame-rate cap), `window` (the display mode: fullscreen,
//! borderless or framed),
//! `reflex`, `antilag`, `upscaler` (off, DLSS, FSR), `fgb` (the frame
//! generation backend), `sharp` (the upscaler's sharpening). At most
//! [`MAX`]. HDR (FAVELA 13/12) is an option of the settings (`hdr`,
//! `hdr_max_nits`, `hdr_paper_white`, as the F10 and the launcher have it),
//! so each is a chooser by its own key, at the next start as in F10.
//!
//! **One host, and copies of its row.** The first chooser takes the row of
//! a number of the title's settings that this build shows on no page and
//! that nothing of the title reads, `desiredFPS` (every one of its records
//! and its property function are in the bytes the probe wrote to the log of
//! the player's run of 09/12/2026). Each chooser after it takes a row the
//! title's factory makes **again** from the same reference, at once after
//! the host's row (while the visitor that gave the reference is still in
//! its frame, so what the reference names is what the host's row was just
//! made from); the copies wait for the list builder's count of its
//! sections, where `rows` puts them in our section after the host's row.
//!
//! What the title does (build 1.0.2.1; read instruction by instruction in
//! the bytes the probe wrote to the log of the player's run of 10/12/2026,
//! some first known from the notes of XLauncher V3, GPL-3.0, no code of
//! them). For each member of its settings the list builder's visitor
//! (+0x239deb0) asks the member's property provider for its group record
//! `{page key, page key}` and, if the page being made is one of the two,
//! gets the section its section record names with the section getter
//! (+0x239e120, as `rows` does), makes the member's row with the factory
//! (+0x23a1050, called at +0x239dfff) from the visitor's reference to the
//! member (24 bytes), calls the row's refresh (slot 7 of its table of
//! functions) and state (slot 8) and puts it in that section. The factory
//! is a function of the reference alone: it takes a row from the title's
//! one pool of rows (`[+0x75277b8]`; an empty pool ends in `int3`, which is
//! why ours looks first), and its constructor (+0x23a3230) copies the
//! reference into the row (+0x40) and has the row's label (+0x1c), its
//! description (+0x20) and its kind (+0x34) put from the provider's records.
//! Nothing else reads the reference or keeps the row. A section is emptied
//! by calling slot 0 of each row's table with 1, which gives the row back to
//! the pool (+0x22fa620, +0x239f170): copies of ours go back so too.
//!
//! A row of a number is of one class (table +0x61cad60; a second table at
//! +0x60 of the row whose slot 1 is the commit of a pick). Its fields: value
//! +0x68, least +0x6c, most +0x70, step +0x74, place +0x78, size +0x7c. Its
//! refresh and its commit take the row (the commit, its second table's
//! place) and nothing more; its commit reads the value and writes the
//! member; its publish takes the row and where the properties go, and
//! publishes through a helper `(field, value, where, the property's name)`.
//! A plain stepper (kind 2, prefab 0xe87016bd) shows the text whose key is
//! the value.
//!
//! What is changed, all before the title runs and only if every place
//! compares:
//! - in the host's records (data): the second page key becomes our page's;
//!   the section becomes our heading's (the one `rows` puts its rows in);
//!   the label and description keys become the first chooser's; the kind of
//!   row becomes the plain stepper;
//! - the one call of the factory goes to [`factory`], which calls the
//!   title's factory and, when the member is the host and the row is of the
//!   numbers' class, gives **that row alone** tables of functions of ours:
//!   copies of the title's with refresh, state, publish and commit ours. No
//!   table of the title's is changed, so its own rows of numbers work as
//!   before. There and then [`make_copies`] makes the other choosers' rows;
//!   `rows` takes them at the count ([`copies_of_this_build`]) and puts them
//!   ([`put`]), or gives them back to the pool. A host's row that is not of
//!   the numbers' class goes back to the pool at once and the visitor is
//!   given none (it tests for that: `test rax, rax; je`), so no row of the
//!   title's ever writes the member.
//!
//! Ours, for chooser `C`'s row:
//! - refresh: the title's, then least = K, most = K+n-1, step 1 and the
//!   value K+i for choice i of n (K: the chooser's block of text keys);
//! - state: the title's, then locked if the environment fixes the option;
//! - publish: the title's, then the value and the place are published
//!   through the title's own helper and written;
//! - commit: the title's is NOT called: the pick (value - K) goes to the
//!   settings and the member is never written. So the title's restart
//!   check, its settings file and its range clamp never see a change.
//!
//! NOT PROVEN until the player sees it: that the stepper shows our texts;
//! that two rows of one member in one section are no trouble to the screen
//! (nothing of the title's that was read keys a row by its member); that
//! calling the factory again from inside the visitor's call of it is no
//! trouble (it reads only the reference and the pool, as far as was read);
//! the pool's size. The pool is looked at before each copy, and after the
//! copies it is left with room for the members the visitor makes after the
//! host (the last copy goes back if not); whether that one row of room is
//! enough for them is not known (the log has `rows_out`). The reference's
//! life is not a question at the count any more: the copies are made while
//! the visitor's call of the factory is still under way. The log says what
//! it sees at each (`menu lists:`). A failure here can end the title when
//! the page opens: one step for each build (`dlss` alone, then two, then
//! `all`).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use larp_game::profiles::{self, Profile};
use larp_game::settings::{ANTI_LAG_KEY, CONSOLE_KEY, DISPLAY_MODE_KEY, FRAME_GENERATION_BACKEND_KEY, FRAME_GENERATION_TARGET_KEY, HOST_RT_KEY, SETTINGS, Setting};

/// A place of the title's image and the bytes it is to have.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    what: &'static str,
}

/// The visitor's call of the factory, and what follows it (`test rax, rax;
/// je`).
const FACTORY_CALL: Site = Site { rva: 0x239_dfff, bytes: &[0xE8, 0x4C, 0x30, 0x00, 0x00, 0x48, 0x85, 0xC0, 0x74, 0x4C], what: "the visitor's call of the rows' factory" };
const FACTORY: Site = Site { rva: 0x23a_1050, bytes: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8B, 0x01, 0x48, 0x89, 0xCE], what: "the rows' factory" };
/// The visitor's finding of a member's provider (`test rax, rax; je; mov
/// rax, [rax+8]; mov rcx, [rax]; jmp; mov rax, [rbx+8]; test; je; mov rcx,
/// [rax+10h]`), which [`provider_of`] does again.
const PROVIDER: Site = Site {
    rva: 0x239_decd,
    bytes: &[0x48, 0x85, 0xC0, 0x74, 0x09, 0x48, 0x8B, 0x40, 0x08, 0x48, 0x8B, 0x08, 0xEB, 0x0D, 0x48, 0x8B, 0x43, 0x08, 0x48, 0x85, 0xC0, 0x74, 0x1D, 0x48, 0x8B, 0x48, 0x10],
    what: "the visitor's finding of a member's provider",
};
/// The visitor's asking for the group record: `mov edx, [group selector];
/// mov rax, [rcx]; call [rax+8]`.
const GROUP_ASK: Site = Site { rva: 0x239_df58, bytes: &[0x8B, 0x15, 0x22, 0x74, 0x53, 0x07, 0x48, 0x8B, 0x01, 0xFF, 0x50, 0x08], what: "the visitor's asking for a member's group" };
/// The global the group's selector is in (from [`GROUP_ASK`]'s bytes).
const GROUP_SELECTOR: usize = 0x98d_5380;
/// After the factory: `mov rbx, rax; mov rax, [rax]; mov rcx, rbx; call
/// [rax+38h]; mov rax, [rbx]; mov rcx, rbx; call [rax+40h]`: the row's
/// table is read from the row each time, so one given by us is used.
const AFTER_FACTORY: Site = Site {
    rva: 0x239_e009,
    bytes: &[0x48, 0x89, 0xC3, 0x48, 0x8B, 0x00, 0x48, 0x89, 0xD9, 0xFF, 0x50, 0x38, 0x48, 0x8B, 0x03, 0x48, 0x89, 0xD9, 0xFF, 0x50, 0x40],
    what: "the visitor's first calls on a new row",
};
/// The first bytes of the four functions ours stand before, and of the
/// publish helper.
const REFRESH: Site = Site { rva: 0x23a_4410, bytes: &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58], what: "the number row's refresh" };
const STATE: Site = Site { rva: 0x23a_36d0, bytes: &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x41, 0x40], what: "the number row's state" };
const PUBLISH: Site = Site {
    rva: 0x23a_4590,
    bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58],
    what: "the number row's publish",
};
const COMMIT: Site = Site { rva: 0x23a_4360, bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x60], what: "the number row's commit" };
const HELPER: Site = Site {
    rva: 0x23a_38e0,
    bytes: &[0x48, 0x83, 0xEC, 0x38, 0x4C, 0x89, 0xC0, 0x4C, 0x8B, 0x05, 0xBA, 0x14, 0xA8, 0x07, 0x89, 0x54],
    what: "the rows' publish helper",
};
/// The end of the publish, in the log: `mov r9d, <Size>; cmp eax, edx;
/// cmova edx, eax; sub edx, [rdi+6Ch]; add rdi, 7Ch; mov rcx, rdi; call
/// helper`: the helper takes (field, value, .., hash), least is at +0x6c and
/// size at +0x7c.
const PUBLISH_END: Site = Site {
    rva: 0x23a_4655,
    bytes: &[
        0x41, 0xB9, 0xF2, 0xF4, 0x90, 0x37, 0x39, 0xD0, 0x0F, 0x47, 0xD0, 0x2B, 0x57, 0x6C, 0x48, 0x83, 0xC7, 0x7C, 0x48, 0x89, 0xF9, 0xE8, 0x71, 0xF2, 0xFF, 0xFF,
    ],
    what: "the end of the number row's publish",
};
/// The plain stepper among the kinds of row, and its entry in the table of
/// kinds.
const STEPPER: Site = Site { rva: 0x23a_505d, bytes: &[0xB9, 0xBD, 0x16, 0x70, 0xE8, 0xEB, 0x15], what: "the plain stepper's kind of row" };
const STEPPER_ENTRY: Site = Site { rva: 0x674_d3d8, bytes: &[0x89, 0x7C, 0xC5, 0xFB], what: "the plain stepper's entry among the kinds of row" };
/// The factory's entry for a number (to +0x23a1686) and that case's start
/// (`mov rcx, [pool]`).
const NUMBER_ENTRY: Site = Site { rva: 0x674_d3b0, bytes: &[0xDA, 0x42, 0xC5, 0xFB], what: "the factory's entry for a number" };
const NUMBER_CASE: Site = Site { rva: 0x23a_1686, bytes: &[0x48, 0x8B, 0x0D, 0x2B, 0x61, 0x18, 0x05], what: "the factory's making of a number's row" };
/// The factory's taking of a row from the pool: `mov rax, [rcx+20h]; cmp
/// eax, 1FFFEh; je int3` (the free list's head; none left), and after it
/// `mov rdi, [rcx]; test rdi, rdi; je int3` (the pool's store).
const POOL_TAKE: Site = Site { rva: 0x23a_1697, bytes: &[0x48, 0x8B, 0x41, 0x20, 0x3D, 0xFE, 0xFF, 0x01, 0x00, 0x0F, 0x84], what: "the factory's taking of a row from the pool" };
const POOL_STORE_TEST: Site = Site { rva: 0x23a_16da, bytes: &[0x48, 0x8B, 0x39, 0x48, 0x85, 0xFF, 0x0F, 0x84], what: "the factory's test of the pool's store" };
/// The member row's constructor's call of its initialiser, and the
/// initialiser's writing of the label (+0x1c) and the description (+0x20).
const ROW_INIT_CALL: Site = Site { rva: 0x23a_3284, bytes: &[0xE8, 0x87, 0x1B, 0x00, 0x00], what: "the member row's constructor's call of its initialiser" };
#[cfg(test)]
const ROW_INIT: usize = 0x23a_4e10;
const LABEL_STORE: Site = Site { rva: 0x23a_4e53, bytes: &[0x8B, 0x00, 0x89, 0x46, 0x1C], what: "the initialiser's writing of a row's label" };
const ABOUT_STORE: Site = Site { rva: 0x23a_4e8c, bytes: &[0x8B, 0x00, 0x89, 0x46, 0x20], what: "the initialiser's writing of a row's description" };
/// The row's destructor (slot 0 of its table): with 1, back to the pool.
const DROP: Site = Site { rva: 0x239_f170, bytes: &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x85, 0xD2], what: "the row's destructor" };
const SITES: [&Site; 21] = [
    &FACTORY_CALL,
    &FACTORY,
    &PROVIDER,
    &GROUP_ASK,
    &AFTER_FACTORY,
    &REFRESH,
    &STATE,
    &PUBLISH,
    &COMMIT,
    &HELPER,
    &PUBLISH_END,
    &STEPPER,
    &STEPPER_ENTRY,
    &NUMBER_ENTRY,
    &NUMBER_CASE,
    &POOL_TAKE,
    &POOL_STORE_TEST,
    &ROW_INIT_CALL,
    &LABEL_STORE,
    &ABOUT_STORE,
    &DROP,
];

/// The title's pool of rows (the global that points at it, from
/// [`NUMBER_CASE`]'s bytes) and its fields: the store, the count of rows
/// out, the free list's head (32 bits) and its value when it is empty.
const POOL: usize = 0x752_77b8;
const POOL_STORE: usize = 0x00;
const POOL_OUT: usize = 0x10;
const POOL_HEAD: usize = 0x20;
const POOL_EMPTY: u32 = 0x1_FFFE;

/// The number row's table of functions and its ten entries; the table at
/// +0x60 of the row and its two.
const VT: usize = 0x61c_ad60;
const VT_SLOTS: [usize; 10] = [0x239_f170, 0x23a_34a0, 0x238_1a80, 0x23a_34d0, 0x23a_3510, 0x23a_3530, 0x22f_bba0, 0x23a_4410, 0x23a_36d0, 0x23a_4590];
const VT_SIDE: usize = 0x61c_adb0;
const VT_SIDE_SLOTS: [usize; 2] = [0x23a_32a0, 0x23a_4360];
#[cfg(test)]
const SLOT_DROP: usize = 0;
const SLOT_REFRESH: usize = 7;
const SLOT_STATE: usize = 8;
const SLOT_PUBLISH: usize = 9;
const SIDE_COMMIT: usize = 1;

/// Places in a number's row.
const ROW_LABEL: usize = 0x1c;
const ROW_ABOUT: usize = 0x20;
const ROW_STATE: usize = 0x38;
const ROW_REFERENCE: usize = 0x40;
const ROW_SIDE: usize = 0x60;
const ROW_VALUE: usize = 0x68;
const ROW_LEAST: usize = 0x6c;
const ROW_MOST: usize = 0x70;
const ROW_STEP: usize = 0x74;
const ROW_PLACE: usize = 0x78;
const ROW_SIZE: usize = 0x7c;
/// The names of the properties the helper publishes (the title's hashes).
const PROP_VALUE: u32 = 0xf4e5_3011;
const PROP_PLACE: u32 = 0x3dbc_f2f4;

/// Our heading's section `{key, order}`: the one `rows` asks the title for.
const SECTION: u32 = super::joaat("favela_section");
/// The kind of row: the plain stepper, with no converter of its value.
const KIND_STEPPER: [u8; 8] = [0x02, 0, 0, 0, 0, 0, 0, 0];

/// A change of the host's records: where, what is there, and what for.
struct Record {
    rva: usize,
    old: &'static [u8],
    what: &'static str,
}

/// The member of the title's settings whose row is borrowed.
struct Host {
    name: &'static str,
    /// Its group record `{page, page}` (what its provider answers with).
    group: usize,
    /// The second page key of the group (zero: free).
    second: Record,
    label: Record,
    about: Record,
    section: Record,
    kind: Record,
}

const HOST: Host = Host {
    name: "desiredFPS",
    group: 0x6c5_9978,
    second: Record { rva: 0x6c5_997c, old: &[0, 0, 0, 0], what: "second page" },
    label: Record { rva: 0x6c5_9980, old: &[0xA6, 0xE5, 0x61, 0x18], what: "label" },
    about: Record { rva: 0x6c5_9988, old: &[0x9F, 0x1A, 0x33, 0xD9], what: "description" },
    section: Record { rva: 0x6c5_9990, old: &[0xB1, 0xCD, 0x46, 0x9A, 0x01, 0, 0, 0], what: "section" },
    kind: Record { rva: 0x6c5_9998, old: &[0x01, 0, 0, 0, 0, 0, 0, 0], what: "kind of row" },
};

/// The host's first group is the page this build registers no tab for
/// (`Graphics`), so the row shows once, on our page. With
/// `LARP_MENU_JOGO_TAB=1` that page is registered (`super::tab`) and is ours:
/// both keys of the group name it, and the row still shows once (the
/// visitor stops at the first that matches).
const GROUP_FIRST: [u8; 4] = [0x2D, 0xCA, 0x62, 0x7A];

/// The most choosers at once (one function of each kind is made for each):
/// room for every option of the F10 menu's graphics tabs (13/12/2026).
pub(super) const MAX: usize = 128;

/// What `all` names first, in the order they are put: the console and the
/// graphics preset at the top (10/12/2026), so that the first rows made
/// (and the last to be left out should the title's pool run short) are
/// those. Without our tab (`super::tab`, the rows on the title's Display
/// page among its own) `all` is these alone.
const ALL: [&str; 13] = ["console", "profile", "dlss", "fg", "fgt", "rt", "fps", "window", "reflex", "antilag", "upscaler", "fgb", "sharp"];

/// FAVELA (13/12/2026): options of the settings never made a chooser:
/// the language (the F10 menu's, at the next start), the title's own
/// preset (the profile's chooser is ours) and `desired_fps`, the host
/// member whose row the choosers take. (22/12: and the other two no reader
/// was found of, left out of F10 as well: `settings::menu::secoes::NO_READER`.)
const NOT_CHOSEN: [&str; 7] = ["language", "graphics_quality_preset", "desired_fps", "texture_quality", "sharpen_intensity", "screen_shape", "hud_placement"];

/// FAVELA (13/12/2026): with our tab Gráficos (`super::tab`) `all` (or
/// `todas`, with or without it) is [`ALL`] and then every other option of
/// the F10 menu's graphics tabs in that menu's order
/// (`crate::settings::graphics_keys`): the tab has every option the F10
/// menu has but the mechanics (Mecânicas, and "Primeira pessoa", a row of
/// `rows`). The title's rows of that page are left out, so its pool of rows
/// has the room; it is looked at before each copy all the same.
fn every_chooser() -> Vec<Chooser> {
    let mut every: Vec<Chooser> = ALL.iter().filter_map(|n| Chooser::named(n)).collect();
    for key in crate::settings::graphics_keys() {
        let c = Chooser::Option(key);
        if every.len() < MAX && !NOT_CHOSEN.contains(&key) && !every.iter().any(|e| e.option() == Some(key)) {
            every.push(c);
        }
    }
    every
}

/// The text key of chooser `c`'s choice `i`: a block of 256 for each
/// chooser, under 0x8000_0000 should a compare be signed.
const fn text_key(c: usize, i: u32) -> u32 {
    0x7FA5_0000 + ((c as u32) << 8) + i
}

/// What a chooser chooses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Chooser {
    /// An option of the settings by its key: its choices and, last, its
    /// default when that is none of them.
    Option(&'static str),
    /// The quality profile: the ones shown in this run (extreme only when
    /// `profiles::extreme_shown`), and `custom` (which changes nothing).
    Profile,
    /// The console (an option of the settings, [`CONSOLE_KEY`]), with
    /// label and description of its own: the preset follows it, and it
    /// takes hold at a restart (the same as the On/Off row of `rows`).
    Console,
}

/// Whether option `d` has a choice `default` of its own: when what its
/// default stands for is none of its choices (the title's own value, or
/// the card's best). Else `default` is one of them, and shows as it.
fn has_default(d: &Setting) -> bool {
    d.target.layer_default().is_none_or(|word| !d.choices.iter().any(|c| c.text.eq_ignore_ascii_case(word)))
}

impl Chooser {
    fn named(name: &str) -> Option<Chooser> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "1" | "dlss" => Chooser::Option("upscaler_mode"),
            "console" => Chooser::Console,
            "fg" => Chooser::Option("frame_generation"),
            "fg_target" | "fgt" => Chooser::Option(FRAME_GENERATION_TARGET_KEY),
            "rt" => Chooser::Option(HOST_RT_KEY),
            "profile" => Chooser::Profile,
            "fps" => Chooser::Option("frame_rate"),
            "window" => Chooser::Option(DISPLAY_MODE_KEY),
            "reflex" => Chooser::Option("reflex"),
            "antilag" => Chooser::Option(ANTI_LAG_KEY),
            "upscaler" => Chooser::Option("upscaler"),
            "fg_backend" | "fgb" => Chooser::Option(FRAME_GENERATION_BACKEND_KEY),
            "sharp" => Chooser::Option("upscaler_sharpening"),
            // FAVELA (13/12): any option of the settings by its own key
            // (not a mechanic, none of [`NOT_CHOSEN`]).
            other => {
                let d = SETTINGS.iter().find(|d| d.key == other)?;
                if NOT_CHOSEN.contains(&d.key) || larp_game::settings::is_mechanic(d.key) || d.key == CONSOLE_KEY {
                    return None;
                }
                Chooser::Option(d.key)
            }
        })
    }

    /// The name its label and description go by in the texts (the
    /// console's are `text`'s, shared with the On/Off row of `rows`).
    fn name(self) -> &'static str {
        match self {
            Chooser::Option(key) => key,
            Chooser::Profile => "profile",
            Chooser::Console => super::rows::CONSOLE_NAME,
        }
    }

    /// The option of the settings it chooses, if it is one.
    fn option(self) -> Option<&'static str> {
        match self {
            Chooser::Option(key) => Some(key),
            Chooser::Console => Some(CONSOLE_KEY),
            Chooser::Profile => None,
        }
    }

    /// The keys of its label and its description.
    fn keys(self) -> (u32, u32) {
        let key = |part: &str| super::joaat(&format!("favela_{}_{part}", self.name()));
        (key("label"), key("about"))
    }

    /// The file's words for its choices, in order (`default` last for an
    /// option that has one of its own; `custom` last for the profile).
    fn words(self) -> Vec<&'static str> {
        match self.option() {
            Some(key) => SETTINGS.iter().find(|d| d.key == key).map_or_else(Vec::new, |d| {
                let mut words: Vec<&'static str> = d.choices.iter().map(|c| c.text).collect();
                if has_default(d) {
                    words.push("default");
                }
                words
            }),
            None => profiles::shown().iter().map(|p| p.name()).chain(["custom"]).collect(),
        }
    }
}

/// The choosers the switch names, [`MAX`] at most, and the names left out
/// (unknown, twice, or past the most). `all` names [`ALL`]; one of them
/// named twice that way is no fault.
fn choosers_of(text: Option<&str>) -> (Vec<Chooser>, Vec<String>) {
    choosers_with(text, false)
}

/// [`choosers_of`], with `all` every option when `tab` (our tab is put:
/// [`every_chooser`]); `todas` is every option either way.
fn choosers_with(text: Option<&str>, tab: bool) -> (Vec<Chooser>, Vec<String>) {
    let (mut taken, mut left) = (Vec::new(), Vec::new());
    let every = || every_chooser().into_iter().map(|c| (Some(c), String::new(), true)).collect::<Vec<_>>();
    let names = text.unwrap_or("").split(',').map(str::trim).filter(|n| !n.is_empty() && *n != "0");
    let names = names.flat_map(|n| {
        if n.eq_ignore_ascii_case("todas") || (tab && n.eq_ignore_ascii_case("all")) {
            every()
        } else if n.eq_ignore_ascii_case("all") {
            ALL.iter().map(|a| (Chooser::named(a), (*a).to_owned(), true)).collect()
        } else {
            vec![(Chooser::named(n), n.to_owned(), false)]
        }
    });
    for (chooser, name, of_all) in names {
        match chooser {
            Some(c) if !taken.contains(&c) && taken.len() < MAX => taken.push(c),
            Some(c) if of_all && taken.contains(&c) => {}
            _ => left.push(name),
        }
    }
    (taken, left)
}

fn asked() -> &'static (Vec<Chooser>, Vec<String>) {
    static ASKED: OnceLock<(Vec<Chooser>, Vec<String>)> = OnceLock::new();
    ASKED.get_or_init(|| choosers_with(std::env::var("LARP_MENU_JOGO_LISTS").ok().as_deref(), super::tab::kind().is_some()))
}

/// Whether the switch names a chooser (the texts are then needed).
pub(super) fn on() -> bool {
    !asked().0.is_empty()
}

/// Whether it names more than one (copies of the host's row are then made
/// with it, and put at the list builder's count, which `rows` takes).
pub(super) fn copies_asked() -> bool {
    asked().0.len() > 1
}

/// The choice a chooser is at, by its place among `words` (the last, its
/// default or `custom`, when it is none of the others).
fn place_of(words: &[&str], now: Option<&str>) -> u32 {
    let last = words.len().saturating_sub(1);
    now.and_then(|n| words.iter().position(|w| w.eq_ignore_ascii_case(n))).unwrap_or(last) as u32
}

/// Where chooser `c` is now.
fn current(c: Chooser) -> u32 {
    let words = c.words();
    match c.option() {
        Some(key) => place_of(&words, crate::settings::chosen(key).as_deref()),
        None => place_of(&words, crate::settings::profile().map(Profile::name)),
    }
}

/// Whether the environment fixes what chooser `c` chooses in this run.
fn fixed_by_env(c: Chooser) -> bool {
    match c.option() {
        Some(key) => crate::settings::row_of(key).is_some_and(|r| r.fixed_by.is_some()),
        None => false,
    }
}

/// The player picked choice `i` of chooser `c`.
fn pick(c: Chooser, i: u32) {
    let words = c.words();
    let Some(word) = words.get(i as usize).copied() else { return };
    match c.option() {
        // (The console's change takes the preset along: `settings::set`.)
        Some(key) => match crate::settings::set_text(key, word) {
            Ok(how) => tracing::info!(key, to = word, how = ?how, "menu lists: changed in the title's menu"),
            Err(why) => tracing::warn!(key, to = word, why = ?why, "menu lists: the change was refused"),
        },
        None => match profiles::shown().get(i as usize) {
            Some(p) => match crate::settings::apply_profile(*p) {
                Ok((changed, left)) => tracing::info!(profile = word, changed, left, "menu lists: the quality profile was applied from the title's menu"),
                Err(why) => tracing::warn!(profile = word, why = ?why, "menu lists: the profile was refused"),
            },
            // (`custom` is what the profile is when it is none: nothing to do.)
            None => {}
        },
    }
}

/// The texts the title's lookup is to answer with for the choosers asked
/// for: by raw key each choice's, and by name the profile's label and
/// description (an option's are the settings' own, in `text`).
pub(super) fn texts() -> (Vec<(u32, String)>, Vec<(String, String)>) {
    let say = |key: &str| larp_core::i18n::text(key).to_owned();
    let (mut raw, mut named) = (Vec::new(), Vec::new());
    for (c, chooser) in asked().0.iter().enumerate() {
        let words = chooser.words();
        let shown: Vec<String> = match chooser.option() {
            Some(key) => match crate::settings::row_of(key) {
                Some(row) => {
                    let mut shown = row.choices;
                    // (Its own `default`, as the F10 menu says it.)
                    if shown.len() < words.len() {
                        shown.push(row.default_text);
                    }
                    shown
                }
                None => words.iter().map(|w| (*w).to_owned()).collect(),
            },
            None => {
                named.push(("favela_profile_label".to_owned(), say("game_menu.profile.label")));
                named.push(("favela_profile_about".to_owned(), say(profile_about(profiles::extreme_shown()))));
                profiles::shown().iter().map(|p| say(&format!("game_menu.profile.{}", p.name()))).chain([say("game_menu.profile.custom")]).collect()
            }
        };
        raw.extend(shown.into_iter().enumerate().map(|(i, text)| (text_key(c, i as u32), text)));
    }
    (raw, named)
}

/// The text key of the profile chooser's description: with extreme shown,
/// one that names it and says it is experimental, heavy on the CPU and may
/// show artefacts.
const fn profile_about(extreme: bool) -> &'static str {
    if extreme { "game_menu.profile.about_extreme" } else { "game_menu.profile.about" }
}

/// The title's image (0 until everything is in).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Our tables for each chooser's row: the title's, with four entries ours.
static OUR_VT: [[AtomicUsize; 10]; MAX] = [const { [const { AtomicUsize::new(0) }; 10] }; MAX];
static OUR_SIDE: [[AtomicUsize; 2]; MAX] = [const { [const { AtomicUsize::new(0) }; 2] }; MAX];
/// Whether the choosers are in (the factory's call is ours and the host's
/// records put its row on our page).
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// The rows made for the choosers after the first in this list build (the
/// title's, from its pool, with our tables), waiting for its count.
static MADE: Mutex<Vec<usize>> = Mutex::new(Vec::new());
/// For the log: host's rows taken, copies put, and calls of each of ours.
static TAKEN: AtomicU32 = AtomicU32::new(0);
static COPIED: AtomicU32 = AtomicU32::new(0);
static SEEN: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];

/// Whether the choosers are in: something of ours shows on our page (the
/// tab is registered only then).
pub(super) fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}

/// Where the console's chooser and the preset's are among the choosers
/// asked for (their rows' places in our section, the host's first, when
/// that many were put), if the choosers are in.
pub(super) fn places() -> (Option<usize>, Option<usize>) {
    if !installed() {
        return (None, None);
    }
    places_in(&asked().0)
}

fn places_in(choosers: &[Chooser]) -> (Option<usize>, Option<usize>) {
    (choosers.iter().position(|c| *c == Chooser::Console), choosers.iter().position(|c| *c == Chooser::Profile))
}

/// Whether this call is among the first of its kind (the log is not to be
/// filled).
fn first(kind: usize) -> bool {
    SEEN[kind].fetch_add(1, Ordering::Relaxed) < 12
}

type Three = unsafe extern "system" fn(*mut u8, usize, usize, usize) -> usize;
type Helper = unsafe extern "system" fn(*mut u32, u32, usize, u32) -> usize;
type Factory = unsafe extern "system" fn(*const [usize; 3]) -> *mut u8;
type Get = unsafe extern "system" fn(usize, u32) -> *const u8;
type GiveBack = unsafe extern "system" fn(*mut u8, u32) -> *mut u8;

/// A row's field of 32 bits.
///
/// # Safety
/// `row` is a number's row of the title's.
unsafe fn field(row: *mut u8, at: usize) -> *mut u32 {
    // SAFETY: inside the row.
    unsafe { row.add(at).cast() }
}

/// What a chooser's row is to hold for choice `i` of `n`, with keys from
/// `k`: (least, most, step, value, place, size).
fn shown(k: u32, n: u32, i: u32) -> [u32; 6] {
    let i = i.min(n.saturating_sub(1));
    [k, k + n.saturating_sub(1), 1, k + i, i, n.saturating_sub(1)]
}

/// The choice a value of the row is, if it is one of the chooser's keys.
fn picked(k: u32, n: u32, value: u32) -> Option<u32> {
    value.checked_sub(k).filter(|i| *i < n)
}

/// Chooser `c` and how many choices it has.
fn chooser(c: usize) -> Option<(Chooser, u32)> {
    let ch = *asked().0.get(c)?;
    Some((ch, ch.words().len() as u32))
}

/// The row's refresh, for chooser `C`'s row: the title's, then our range
/// and value.
unsafe extern "system" fn refresh<const C: usize>(row: *mut u8, a: usize, b: usize, c: usize) -> usize {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title's own function for this row, with its arguments.
    let r = unsafe {
        let title: Three = std::mem::transmute(base + REFRESH.rva);
        title(row, a, b, c)
    };
    let Some((ch, n)) = chooser(C) else { return r };
    let now = std::panic::catch_unwind(|| current(ch)).unwrap_or(0);
    // SAFETY: a number's row; its fields as the title's functions have them.
    unsafe {
        let member = field(row, ROW_VALUE).read_unaligned();
        let [least, most, step, value, place, _] = shown(text_key(C, 0), n, now);
        field(row, ROW_LEAST).write_unaligned(least);
        field(row, ROW_MOST).write_unaligned(most);
        field(row, ROW_STEP).write_unaligned(step);
        field(row, ROW_VALUE).write_unaligned(value);
        field(row, ROW_PLACE).write_unaligned(place);
        // (The size is left for the title's publish to tell of: it tells
        // only of a value that differs from the field's.)
        if first(0) {
            tracing::info!(chooser = ch.name(), at = C, member, now, n, state = *row.add(ROW_STATE), "menu lists: a chooser's row was refreshed (member: the value the title had put)");
        }
    }
    r
}

/// The row's state, for chooser `C`'s row: the title's, then locked (1) if
/// the environment fixes the option, where the title said it shows (0).
unsafe extern "system" fn state<const C: usize>(row: *mut u8, a: usize, b: usize, c: usize) -> usize {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title's own function for this row, with its arguments.
    let r = unsafe {
        let title: Three = std::mem::transmute(base + STATE.rva);
        title(row, a, b, c)
    };
    let fixed = chooser(C).is_some_and(|(ch, _)| std::panic::catch_unwind(|| fixed_by_env(ch)).unwrap_or(false));
    // SAFETY: a number's row; the state's byte as the title's state writes
    // it (0 shows, 1 locked, 2 hidden).
    unsafe {
        let was = *row.add(ROW_STATE);
        if fixed && was == 0 {
            row.add(ROW_STATE).write(1);
        }
        if first(4) {
            tracing::info!(at = C, was, fixed, "menu lists: a chooser's row was asked its state (title's byte: 0 shows, 1 locked, 2 hidden)");
        }
    }
    r
}

/// The row's publish (`ctx`: where the properties go), for chooser `C`'s
/// row: the title's, then our value and place through the title's helper.
unsafe extern "system" fn publish<const C: usize>(row: *mut u8, ctx: usize, b: usize, c: usize) -> usize {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title's own functions, with its arguments.
    let (r, helper): (usize, Helper) = unsafe {
        let title: Three = std::mem::transmute(base + PUBLISH.rva);
        (title(row, ctx, b, c), std::mem::transmute(base + HELPER.rva))
    };
    let Some((ch, n)) = chooser(C) else { return r };
    let now = std::panic::catch_unwind(|| current(ch)).unwrap_or(0);
    let [least, most, step, value, place, size] = shown(text_key(C, 0), n, now);
    // SAFETY: a number's row; the helper as the title's publish calls it
    // (field, value, where to, the property's name): it tells only of a
    // value that differs from the field's, so the fields are written after.
    unsafe {
        let member = field(row, ROW_VALUE).read_unaligned();
        field(row, ROW_LEAST).write_unaligned(least);
        field(row, ROW_MOST).write_unaligned(most);
        field(row, ROW_STEP).write_unaligned(step);
        helper(field(row, ROW_VALUE), value, ctx, PROP_VALUE);
        helper(field(row, ROW_PLACE), place, ctx, PROP_PLACE);
        field(row, ROW_VALUE).write_unaligned(value);
        field(row, ROW_PLACE).write_unaligned(place);
        field(row, ROW_SIZE).write_unaligned(size);
        if first(1) {
            tracing::info!(chooser = ch.name(), at = C, member, now, state = *row.add(ROW_STATE), "menu lists: a chooser's row was published");
        }
    }
    r
}

/// The commit of a pick (`this`: the row's second table's place), for
/// chooser `C`'s row: the title's is not called; the pick goes to the
/// settings.
unsafe extern "system" fn commit<const C: usize>(this: *mut u8, a: usize, b: usize, c: usize) -> usize {
    let row = this.wrapping_sub(ROW_SIDE);
    let Some((ch, n)) = chooser(C) else { return 0 };
    let k = text_key(C, 0);
    // SAFETY: a number's row.
    let value = unsafe { field(row, ROW_VALUE).read_unaligned() };
    let done = std::panic::catch_unwind(|| {
        let was = current(ch);
        let to = picked(k, n, value);
        if let Some(i) = to.filter(|i| *i != was) {
            pick(ch, i);
        }
        (was, to, current(ch))
    });
    let Ok((was, to, now)) = done else {
        tracing::error!(chooser = ch.name(), "menu lists: a pick panicked; nothing more is done with it");
        return 0;
    };
    // SAFETY: as above.
    unsafe {
        let [_, _, _, value, place, _] = shown(k, n, now);
        field(row, ROW_VALUE).write_unaligned(value);
        field(row, ROW_PLACE).write_unaligned(place);
    }
    if to.is_some_and(|i| i != now) {
        tracing::warn!(chooser = ch.name(), to = ?to, was, now, "menu lists: the pick is not what the option is now (fixed, or custom): the row's fields say where it is; the screen may not until the page is made again");
    }
    if first(2) {
        tracing::info!(
            chooser = ch.name(),
            at = C,
            value = format_args!("{value:#x}"),
            to = ?to,
            was,
            now,
            args = format_args!("{a:#x} {b:#x} {c:#x} (row {:#x})", row as usize),
            "menu lists: a chooser's row committed a pick (the title's commit is not called: the member stays as it was)"
        );
    }
    0
}

/// `[f::<0>, .., f::<127>]` as addresses: chooser `c`'s function of the kind.
macro_rules! each_chooser {
    ($f:ident) => {
        [
            $f::<0> as *const () as usize,
            $f::<1> as *const () as usize,
            $f::<2> as *const () as usize,
            $f::<3> as *const () as usize,
            $f::<4> as *const () as usize,
            $f::<5> as *const () as usize,
            $f::<6> as *const () as usize,
            $f::<7> as *const () as usize,
            $f::<8> as *const () as usize,
            $f::<9> as *const () as usize,
            $f::<10> as *const () as usize,
            $f::<11> as *const () as usize,
            $f::<12> as *const () as usize,
            $f::<13> as *const () as usize,
            $f::<14> as *const () as usize,
            $f::<15> as *const () as usize,
            $f::<16> as *const () as usize,
            $f::<17> as *const () as usize,
            $f::<18> as *const () as usize,
            $f::<19> as *const () as usize,
            $f::<20> as *const () as usize,
            $f::<21> as *const () as usize,
            $f::<22> as *const () as usize,
            $f::<23> as *const () as usize,
            $f::<24> as *const () as usize,
            $f::<25> as *const () as usize,
            $f::<26> as *const () as usize,
            $f::<27> as *const () as usize,
            $f::<28> as *const () as usize,
            $f::<29> as *const () as usize,
            $f::<30> as *const () as usize,
            $f::<31> as *const () as usize,
            $f::<32> as *const () as usize,
            $f::<33> as *const () as usize,
            $f::<34> as *const () as usize,
            $f::<35> as *const () as usize,
            $f::<36> as *const () as usize,
            $f::<37> as *const () as usize,
            $f::<38> as *const () as usize,
            $f::<39> as *const () as usize,
            $f::<40> as *const () as usize,
            $f::<41> as *const () as usize,
            $f::<42> as *const () as usize,
            $f::<43> as *const () as usize,
            $f::<44> as *const () as usize,
            $f::<45> as *const () as usize,
            $f::<46> as *const () as usize,
            $f::<47> as *const () as usize,
            $f::<48> as *const () as usize,
            $f::<49> as *const () as usize,
            $f::<50> as *const () as usize,
            $f::<51> as *const () as usize,
            $f::<52> as *const () as usize,
            $f::<53> as *const () as usize,
            $f::<54> as *const () as usize,
            $f::<55> as *const () as usize,
            $f::<56> as *const () as usize,
            $f::<57> as *const () as usize,
            $f::<58> as *const () as usize,
            $f::<59> as *const () as usize,
            $f::<60> as *const () as usize,
            $f::<61> as *const () as usize,
            $f::<62> as *const () as usize,
            $f::<63> as *const () as usize,
            $f::<64> as *const () as usize,
            $f::<65> as *const () as usize,
            $f::<66> as *const () as usize,
            $f::<67> as *const () as usize,
            $f::<68> as *const () as usize,
            $f::<69> as *const () as usize,
            $f::<70> as *const () as usize,
            $f::<71> as *const () as usize,
            $f::<72> as *const () as usize,
            $f::<73> as *const () as usize,
            $f::<74> as *const () as usize,
            $f::<75> as *const () as usize,
            $f::<76> as *const () as usize,
            $f::<77> as *const () as usize,
            $f::<78> as *const () as usize,
            $f::<79> as *const () as usize,
            $f::<80> as *const () as usize,
            $f::<81> as *const () as usize,
            $f::<82> as *const () as usize,
            $f::<83> as *const () as usize,
            $f::<84> as *const () as usize,
            $f::<85> as *const () as usize,
            $f::<86> as *const () as usize,
            $f::<87> as *const () as usize,
            $f::<88> as *const () as usize,
            $f::<89> as *const () as usize,
            $f::<90> as *const () as usize,
            $f::<91> as *const () as usize,
            $f::<92> as *const () as usize,
            $f::<93> as *const () as usize,
            $f::<94> as *const () as usize,
            $f::<95> as *const () as usize,
            $f::<96> as *const () as usize,
            $f::<97> as *const () as usize,
            $f::<98> as *const () as usize,
            $f::<99> as *const () as usize,
            $f::<100> as *const () as usize,
            $f::<101> as *const () as usize,
            $f::<102> as *const () as usize,
            $f::<103> as *const () as usize,
            $f::<104> as *const () as usize,
            $f::<105> as *const () as usize,
            $f::<106> as *const () as usize,
            $f::<107> as *const () as usize,
            $f::<108> as *const () as usize,
            $f::<109> as *const () as usize,
            $f::<110> as *const () as usize,
            $f::<111> as *const () as usize,
            $f::<112> as *const () as usize,
            $f::<113> as *const () as usize,
            $f::<114> as *const () as usize,
            $f::<115> as *const () as usize,
            $f::<116> as *const () as usize,
            $f::<117> as *const () as usize,
            $f::<118> as *const () as usize,
            $f::<119> as *const () as usize,
            $f::<120> as *const () as usize,
            $f::<121> as *const () as usize,
            $f::<122> as *const () as usize,
            $f::<123> as *const () as usize,
            $f::<124> as *const () as usize,
            $f::<125> as *const () as usize,
            $f::<126> as *const () as usize,
            $f::<127> as *const () as usize,
        ]
    };
}

/// The provider of a member's properties, from the visitor's reference to
/// it `{m0, m8, m10}`, as the visitor finds it.
///
/// # Safety
/// `reference` is what the visitor gives the factory.
unsafe fn provider_of(reference: *const [usize; 3]) -> usize {
    // SAFETY: the visitor's own reads, in its order, with its null checks.
    unsafe {
        let [m0, m8, _] = reference.read_unaligned();
        if m0 != 0 {
            let inner = ((m0 + 8) as *const usize).read_unaligned();
            (inner as *const usize).read_unaligned()
        } else if m8 != 0 {
            ((m8 + 0x10) as *const usize).read_unaligned()
        } else {
            0
        }
    }
}

/// The group record a member's provider answers with (`{page key, page
/// key}`; 0: none), asked as the visitor asks for it: the provider found as
/// [`provider_of`] finds it, then its second function with the group's
/// selector.
///
/// # Safety
/// `reference` is the visitor's reference to a member (what it gives the
/// factory, or its own second argument); `base` is the image whose
/// [`PROVIDER`] and [`GROUP_ASK`] compared ([`visitor_differs`]).
pub(super) unsafe fn group_of(base: usize, reference: *const [usize; 3]) -> usize {
    // SAFETY: the caller's; the provider's second function with the group's
    // selector, as the visitor calls it on this same provider.
    unsafe {
        let provider = provider_of(reference);
        if provider == 0 {
            return 0;
        }
        let table = (provider as *const usize).read_unaligned();
        let get: Get = std::mem::transmute(((table + 8) as *const usize).read_unaligned());
        get(provider, ((base + GROUP_SELECTOR) as *const u32).read_unaligned()) as usize
    }
}

/// The host's group record (`desiredFPS`'s, whose row is the first
/// chooser's), as an RVA.
pub(super) const HOST_GROUP: usize = HOST.group;

/// Which of the places [`group_of`] relies on differs from build 1.0.2.1,
/// by `read` (an RVA and how many bytes).
pub(super) fn visitor_differs(read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<&'static str> {
    [&PROVIDER, &GROUP_ASK].into_iter().find(|site| read(site.rva, site.bytes.len()).as_deref() != Some(site.bytes)).map(|site| site.what)
}

/// Gives a row the factory made for the host's member chooser `c`'s tables
/// and words, if it is of the numbers' class (else changes nothing).
///
/// # Safety
/// `row` is a row the title's factory has just made, on the list builder's
/// thread; the tables are filled.
unsafe fn take(base: usize, row: *mut u8, c: usize) -> bool {
    let Some((ch, _)) = chooser(c).filter(|_| c < MAX) else { return false };
    // SAFETY: the caller's row: its two tables, then the label's and the
    // description's keys its initialiser put.
    unsafe {
        let (table, side) = (row.cast::<usize>().read_unaligned(), row.add(ROW_SIDE).cast::<usize>().read_unaligned());
        if table != base + VT || side != base + VT_SIDE {
            return false;
        }
        row.cast::<usize>().write_unaligned(OUR_VT[c].as_ptr() as usize);
        row.add(ROW_SIDE).cast::<usize>().write_unaligned(OUR_SIDE[c].as_ptr() as usize);
        let (label, about) = ch.keys();
        field(row, ROW_LABEL).write_unaligned(label);
        field(row, ROW_ABOUT).write_unaligned(about);
    }
    true
}

/// Gives a row of the title's pool back as the title's section clear does:
/// slot 0 of the row's **own** table of functions, with 1 (the title's
/// destructor of the row's class; for a row with our tables, the title's
/// destructor of the numbers' class, which our tables keep in slot 0).
///
/// # Safety
/// `row` is a row the title's factory made that nothing of the title's
/// holds, on the list builder's thread.
unsafe fn give_back(row: *mut u8) {
    // SAFETY: the caller's row: its table, then that table's first entry.
    unsafe {
        let table = row.cast::<usize>().read_unaligned();
        let drop: GiveBack = std::mem::transmute((table as *const usize).read_unaligned());
        drop(row, 1);
    }
}

/// In the stead of the title's factory at the visitor's call: the title's,
/// and for the host's member whose row is of the numbers' class, our tables
/// in that row (the first chooser's) and, there and then, the copies for the
/// choosers after the first ([`make_copies`]).
unsafe extern "system" fn factory(reference: *const [usize; 3]) -> *mut u8 {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the title's factory with its own argument.
    let row = unsafe {
        let title: Factory = std::mem::transmute(base + FACTORY.rva);
        title(reference)
    };
    if row.is_null() || reference.is_null() {
        return row;
    }
    // SAFETY: the reference the visitor made; the places compared at the
    // start (all of `SITES`, these among them).
    let group = unsafe { group_of(base, reference) };
    if group == 0 || group != base + HOST.group {
        return row;
    }
    // SAFETY: a row the factory has just made, on the builder's thread.
    if !unsafe { take(base, row, 0) } {
        // SAFETY: as above.
        let table = unsafe { row.cast::<usize>().read_unaligned() };
        tracing::warn!(
            host = HOST.name,
            table = format_args!("+{:#x}", table.wrapping_sub(base)),
            "menu lists: the host's row is not of the numbers' class: it goes back to the title's pool and is not shown (the title's own row would write the member); it is taken off the page"
        );
        // SAFETY: the row the factory has just made, that nothing of the
        // title's holds yet; the visitor is given none, which it tests for
        // (`test rax, rax; je`, compared with the call).
        unsafe { give_back(row) };
        // (So that it is not made again.)
        let second = &HOST.second;
        // SAFETY: data of the image, as written at the start.
        if let Err(e) = unsafe { larp_loader::patch(base + second.rva, &super::tab::page().to_le_bytes(), second.old) } {
            tracing::warn!(error = %e, "menu lists: the host was not taken off the page");
        }
        return std::ptr::null_mut();
    }
    let taken = TAKEN.fetch_add(1, Ordering::Relaxed) + 1;
    if taken <= 6 || taken.is_power_of_two() {
        tracing::info!(host = HOST.name, taken, "menu lists: the host's row was made and is the first chooser's");
    }
    // (Only where the count is ours: else they would never be put, nor given
    // back.)
    if copies_asked() && super::rows::hooked() {
        // SAFETY: in the factory's call, on the builder's thread, right
        // after the host's row was made from `reference` and taken.
        let made = unsafe { make_copies(base, reference) };
        let stale = MADE.lock().map(|mut kept| std::mem::replace(&mut *kept, made)).unwrap_or_default();
        if !stale.is_empty() {
            tracing::warn!(rows = stale.len(), "menu lists: copies of an earlier build were never put (its count was not seen): back to the title's pool");
            // SAFETY: rows of the title's pool that nothing of the title's
            // holds, on the builder's thread.
            unsafe { give_back_all(stale) };
        }
    }
    row
}

/// The rows [`factory`] made for the choosers after the first in this list
/// build, if it made any: taken (`rows` asks at each count, of any page,
/// and either puts them or gives them back).
pub(super) fn copies_of_this_build() -> Vec<usize> {
    MADE.lock().map(|mut kept| std::mem::take(&mut *kept)).unwrap_or_default()
}

/// Whether the title's pool of rows at `pool` can give a row, by the
/// factory's own tests before it takes one: a store, and a free list that is
/// not empty (else the factory ends in `int3`).
///
/// # Safety
/// `pool` is null or the title's pool.
unsafe fn room(pool: usize) -> bool {
    // SAFETY: the caller's pool's fields.
    pool != 0 && unsafe { ((pool + POOL_STORE) as *const usize).read_unaligned() != 0 && ((pool + POOL_HEAD) as *const u32).read_unaligned() != POOL_EMPTY }
}

/// The title's pool of rows, as the factory reads it.
///
/// # Safety
/// `base` is the title's image.
unsafe fn pool_of(base: usize) -> usize {
    // SAFETY: the global the factory reads its pool from.
    unsafe { ((base + POOL) as *const usize).read_unaligned() }
}

/// The rows of the choosers after the first, for this build of the page:
/// made by the title's factory from the host's reference while the visitor
/// that gave it is still in its call of the factory (so what the reference
/// names is what the host's row was made from a moment before), each given
/// its chooser's tables and words, then refreshed and asked its state as
/// the visitor does with a new row. They wait for the count ([`put`]).
///
/// # Safety
/// In [`factory`], on the list builder's thread, right after the host's row
/// was made from `reference` and taken.
unsafe fn make_copies(base: usize, reference: *const [usize; 3]) -> Vec<usize> {
    let n = asked().0.len().min(MAX);
    // SAFETY: the title's factory, compared at the start.
    let make: Factory = unsafe { std::mem::transmute(base + FACTORY.rva) };
    let mut made: Vec<usize> = Vec::with_capacity(n.saturating_sub(1));
    let mut stopped = None;
    for c in 1..n {
        // SAFETY: the title's image; its pool, or null.
        let pool = unsafe { pool_of(base) };
        if !unsafe { room(pool) } {
            stopped = Some("the title's pool of rows has no room");
            break;
        }
        // SAFETY: the factory with the reference it was given a moment ago
        // in this same call of the visitor's.
        let row = unsafe { make(reference) };
        if row.is_null() {
            stopped = Some("the factory made no row");
            break;
        }
        // SAFETY: a row the factory has just made.
        if !unsafe { take(base, row, c) } {
            // SAFETY: back to the pool by its own table's destructor (it is
            // of another class than ours), as the title's section clear does.
            unsafe { give_back(row) };
            stopped = Some("the copy is not of the numbers' class");
            break;
        }
        // SAFETY: as the visitor does with a new row: its refresh, then its
        // state (ours, which call the title's), by the row's own table.
        unsafe {
            let table = row.cast::<usize>().read_unaligned();
            for slot in [SLOT_REFRESH, SLOT_STATE] {
                let f: Three = std::mem::transmute(((table + 8 * slot) as *const usize).read_unaligned());
                f(row, 0, 0, 0);
            }
        }
        if first(3) {
            // SAFETY: the row's copy of the reference, and the pool's count.
            let (same, out) = unsafe { (row.add(ROW_REFERENCE).cast::<[usize; 3]>().read_unaligned() == reference.read_unaligned(), ((pool + POOL_OUT) as *const u32).read_unaligned()) };
            tracing::info!(at = c, same_reference = same, rows_out = out, "menu lists: a copy of the host's row was made for a chooser");
        }
        made.push(row as usize);
    }
    // (The members the visitor makes after the host take their rows from
    // the same pool, and an empty one ends the title: one copy fewer rather.)
    // SAFETY: as above.
    if !unsafe { room(pool_of(base)) } {
        if let Some(last) = made.pop() {
            // SAFETY: a copy of ours that nothing of the title's holds.
            unsafe { give_back(last as *mut u8) };
            stopped = Some("the copies left the title's pool with no room for the members after the host: the last went back");
        }
    }
    if let Some(why) = stopped {
        if first(5) {
            tracing::warn!(made = made.len(), asked = n - 1, why, "menu lists: not every chooser after the first was made");
        }
    }
    made
}

/// Gives every row of `rows` back to the title's pool.
///
/// # Safety
/// Rows the title's factory made that nothing of the title's holds, on the
/// list builder's thread.
pub(super) unsafe fn give_back_all(rows: Vec<usize>) {
    for row in rows {
        // SAFETY: the caller's.
        unsafe { give_back(row as *mut u8) };
    }
}

/// Puts the choosers' copies of this build ([`copies_of_this_build`]) in
/// `section` (our heading's, where the host's row is), in order; those that
/// do not go in (no section, or it did not grow) go back to the title's
/// pool. How many were put.
///
/// # Safety
/// On the list builder's thread, at its count of the build they were made
/// in; `section` is null or the title's section of our heading; `grow`
/// makes room as the title's own does.
pub(super) unsafe fn put(rows: Vec<usize>, section: *mut u8, grow: &dyn Fn(*mut u8, u32)) -> u32 {
    let asked = rows.len() as u32;
    if asked == 0 {
        return 0;
    }
    let mut put = 0u32;
    let mut open = !section.is_null();
    for row in rows {
        // SAFETY: the caller's section and growth.
        if open && unsafe { super::rows::push(section, row as *mut u8, grow) } {
            put += 1;
        } else {
            open = false;
            // SAFETY: not in the section: back to the pool.
            unsafe { give_back(row as *mut u8) };
        }
    }
    let copied = COPIED.fetch_add(put, Ordering::Relaxed) + put;
    if put < asked {
        tracing::warn!(put, made = asked, "menu lists: not every chooser after the first was put (the section did not grow): the rest went back to the title's pool");
    } else if copied <= 4 * asked || copied.is_power_of_two() {
        tracing::info!(put, copied, "menu lists: the choosers after the first were put after the host's row");
    }
    put
}

/// Which place differs from build 1.0.2.1, by `read` (an RVA and how many
/// bytes; `None` if not in the image) for an image at `base`.
fn differing(base: usize, read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<String> {
    for site in SITES {
        if read(site.rva, site.bytes.len()).as_deref() != Some(site.bytes) {
            return Some(site.what.to_owned());
        }
    }
    let word = |rva: usize| read(rva, 8).map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")) as usize);
    for (table, slots) in [(VT, &VT_SLOTS[..]), (VT_SIDE, &VT_SIDE_SLOTS[..])] {
        for (i, slot) in slots.iter().enumerate() {
            if word(table + 8 * i) != Some(base.wrapping_add(*slot)) {
                return Some(format!("entry {i} of the number row's table of functions at +{table:#x}"));
            }
        }
    }
    if read(HOST.group, 4).as_deref() != Some(&GROUP_FIRST[..]) {
        return Some(format!("{}'s group", HOST.name));
    }
    for record in [&HOST.second, &HOST.label, &HOST.about, &HOST.section, &HOST.kind] {
        if read(record.rva, record.old.len()).as_deref() != Some(record.old) {
            return Some(format!("{}'s {}", HOST.name, record.what));
        }
    }
    None
}

/// The changes of the host's records for chooser `c` on page `page`: where,
/// the old bytes and the new.
fn changes(c: Chooser, page: u32) -> Vec<(usize, &'static [u8], Vec<u8>)> {
    let (label, about) = c.keys();
    let mut section = SECTION.to_le_bytes().to_vec();
    section.extend([0u8; 4]);
    vec![
        (HOST.label.rva, HOST.label.old, label.to_le_bytes().to_vec()),
        (HOST.about.rva, HOST.about.old, about.to_le_bytes().to_vec()),
        (HOST.section.rva, HOST.section.old, section),
        (HOST.kind.rva, HOST.kind.old, KIND_STEPPER.to_vec()),
        // (Last: with it the row shows.)
        (HOST.second.rva, HOST.second.old, page.to_le_bytes().to_vec()),
    ]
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

/// Puts the choosers asked for on our page, if the switch names any and the
/// image is build 1.0.2.1 at every place used; else changes nothing.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    let (choosers, left) = asked();
    if !left.is_empty() {
        tracing::warn!("menu lists: LARP_MENU_JOGO_LISTS names {left:?}, which are left out (known: all, todas, {}, or an option's own key; {MAX} at most, each once)", ALL.join(", "));
    }
    if choosers.is_empty() {
        return;
    }
    if !super::text::wrapped() {
        tracing::warn!("menu lists: the texts of ours are not in (see the line above): no chooser is added, it would show with no words");
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n).is_some_and(|end| end <= size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some(what) = differing(base, &read) {
        tracing::warn!("menu lists: {what} differs (another build?): the title's menu is left as it is");
        return;
    }
    let ours: [[usize; MAX]; 4] = [each_chooser!(refresh), each_chooser!(state), each_chooser!(publish), each_chooser!(commit)];
    for (c, (vt, side)) in OUR_VT.iter().zip(&OUR_SIDE).enumerate() {
        for (slot, rva) in vt.iter().zip(VT_SLOTS) {
            slot.store(base + rva, Ordering::Relaxed);
        }
        for (slot, rva) in side.iter().zip(VT_SIDE_SLOTS) {
            slot.store(base + rva, Ordering::Relaxed);
        }
        vt[SLOT_REFRESH].store(ours[0][c], Ordering::Relaxed);
        vt[SLOT_STATE].store(ours[1][c], Ordering::Relaxed);
        vt[SLOT_PUBLISH].store(ours[2][c], Ordering::Relaxed);
        side[SIDE_COMMIT].store(ours[3][c], Ordering::Relaxed);
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; the five bytes are the call compared
    // above; `factory` has the factory's signature at this one site.
    let call: &[u8; 5] = FACTORY_CALL.bytes[..5].try_into().expect("5 bytes");
    if let Err(e) = unsafe { larp_loader::call_site(base + FACTORY_CALL.rva, call, factory as *const () as usize) } {
        tracing::warn!(error = %e, "menu lists: the factory's call was not taken: the title's menu is left as it is");
        return;
    }
    // (From here the host's row is ours if it is ever made; it is made only
    // once its records put it on a page, below. A record that fails leaves
    // the host's row off every page, as it was.)
    let page = super::tab::page();
    let done = changes(choosers[0], page).into_iter().try_for_each(|(rva, old, new)| {
        // SAFETY: data of the mapped image, compared above, written before
        // the title runs.
        unsafe { larp_loader::patch(base + rva, old, &new) }
    });
    if let Err(e) = done {
        tracing::warn!(error = %e, host = HOST.name, "menu lists: a record of the host was not changed: no chooser shows");
        return;
    }
    INSTALLED.store(true, Ordering::Release);
    let names: Vec<&str> = choosers.iter().map(|c| c.name()).collect();
    tracing::info!(
        host = HOST.name,
        copies = choosers.len() - 1,
        page = format_args!("{page:#010x}"),
        "menu lists: our page gets choosers of ours: {names:?} (the first on the host's row, the others on copies of it made at the count; LARP_MENU_JOGO_LISTS)"
    );
    if choosers.len() > 1 && !super::rows::hooked() {
        tracing::warn!("menu lists: the list builder's count is not ours (see the menu rows line): only the first chooser shows");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE_AT: usize = 0x7ff6_0000_0000;

    /// An image's reader with every place as build 1.0.2.1 has it, but for
    /// `but` (an RVA whose first byte is another).
    fn image(but: Option<usize>) -> impl Fn(usize, usize) -> Option<Vec<u8>> {
        move |rva, n| {
            let records = [&HOST.second, &HOST.label, &HOST.about, &HOST.section, &HOST.kind];
            let mut bytes = SITES
                .iter()
                .find(|s| s.rva == rva)
                .map(|s| s.bytes.to_vec())
                .or_else(|| records.iter().find(|r| r.rva == rva).map(|r| r.old.to_vec()))
                .or_else(|| (HOST.group == rva).then(|| GROUP_FIRST.to_vec()))
                .or_else(|| {
                    let entry = |table: usize, slots: &[usize]| {
                        let i = rva.checked_sub(table)? / 8;
                        (rva >= table && (rva - table) % 8 == 0 && i < slots.len()).then(|| ((BASE_AT + slots[i]) as u64).to_le_bytes().to_vec())
                    };
                    entry(VT, &VT_SLOTS).or_else(|| entry(VT_SIDE, &VT_SIDE_SLOTS))
                })?;
            if but == Some(rva) {
                bytes[0] ^= 1;
            }
            bytes.get(..n).map(<[u8]>::to_vec)
        }
    }

    #[test]
    fn the_expected_build_is_taken_and_any_place_off_is_refused() {
        assert_eq!(differing(BASE_AT, &image(None)), None);
        for site in SITES {
            assert_eq!(differing(BASE_AT, &image(Some(site.rva))).as_deref(), Some(site.what));
        }
        for at in [VT, VT + 7 * 8, VT + 8 * 8, VT + 9 * 8, VT_SIDE, VT_SIDE + 8] {
            assert!(differing(BASE_AT, &image(Some(at))).is_some_and(|w| w.contains("table of functions")), "{at:#x}");
        }
        for at in [HOST.group, HOST.second.rva, HOST.label.rva, HOST.about.rva, HOST.section.rva, HOST.kind.rva] {
            assert!(differing(BASE_AT, &image(Some(at))).is_some_and(|w| w.starts_with(HOST.name)), "{at:#x}");
        }
        // (An image at another address has other entries.)
        assert!(differing(BASE_AT + 0x1000, &image(None)).is_some());
    }

    #[test]
    fn the_places_agree_with_each_other_and_with_the_log() {
        let target = |site: &Site, at: usize, len: usize| (site.rva + len).wrapping_add_signed(i32::from_le_bytes(site.bytes[at..at + 4].try_into().unwrap()) as isize);
        // The call goes to the factory, and the bytes after it are where
        // the factory's row is first used.
        assert_eq!(target(&FACTORY_CALL, 1, 5), FACTORY.rva);
        assert_eq!(FACTORY_CALL.rva + 10, AFTER_FACTORY.rva);
        // The visitor calls slots 7 and 8 (+0x38, +0x40) of the row's table.
        assert_eq!((usize::from(AFTER_FACTORY.bytes[11]), usize::from(AFTER_FACTORY.bytes[20])), (SLOT_REFRESH * 8, SLOT_STATE * 8));
        // The group selector's global, from the instruction's displacement.
        assert_eq!(target(&GROUP_ASK, 2, 6), GROUP_SELECTOR);
        // The publish's end calls the helper, on the size's field, less the least.
        assert_eq!(target(&PUBLISH_END, 22, 26), HELPER.rva);
        assert_eq!((usize::from(PUBLISH_END.bytes[13]), usize::from(PUBLISH_END.bytes[17])), (ROW_LEAST, ROW_SIZE));
        // The tables' entries ours take the place of, and the destructor.
        assert_eq!(
            (VT_SLOTS[SLOT_REFRESH], VT_SLOTS[SLOT_STATE], VT_SLOTS[SLOT_PUBLISH], VT_SIDE_SLOTS[SIDE_COMMIT], VT_SLOTS[SLOT_DROP]),
            (REFRESH.rva, STATE.rva, PUBLISH.rva, COMMIT.rva, DROP.rva)
        );
        assert_eq!(VT + 10 * 8, VT_SIDE, "the second table follows the first");
        // The factory's entries are distances from their tables' starts.
        let entry = |site: &Site, table: usize| table.wrapping_add_signed(i32::from_le_bytes(site.bytes.try_into().unwrap()) as isize);
        assert_eq!(entry(&NUMBER_ENTRY, 0x674_d3ac), NUMBER_CASE.rva);
        assert_eq!(entry(&STEPPER_ENTRY, 0x674_d3d4), STEPPER.rva);
        // The number's case reads the pool's global, then takes a row.
        assert_eq!(target(&NUMBER_CASE, 3, 7), POOL);
        assert_eq!(NUMBER_CASE.rva + 7 + 10, POOL_TAKE.rva, "after `mov rbx, imm64`");
        assert_eq!((usize::from(POOL_TAKE.bytes[3]), u32::from_le_bytes(POOL_TAKE.bytes[5..9].try_into().unwrap())), (POOL_HEAD, POOL_EMPTY));
        // The constructor's initialiser writes the label and the description.
        assert_eq!(target(&ROW_INIT_CALL, 1, 5), ROW_INIT);
        assert!(LABEL_STORE.rva > ROW_INIT && ABOUT_STORE.rva > LABEL_STORE.rva);
        assert_eq!((usize::from(LABEL_STORE.bytes[4]), usize::from(ABOUT_STORE.bytes[4])), (ROW_LABEL, ROW_ABOUT));
        assert_eq!(super::super::joaat("Display"), super::super::tab::DISPLAY);
        assert_eq!(u32::from_le_bytes(GROUP_FIRST), super::super::joaat("Graphics"));
    }

    #[test]
    fn the_host_s_records_do_not_overlap_and_its_second_page_is_in_its_group() {
        assert_eq!(HOST.second.rva, HOST.group + 4);
        let mut spans: Vec<(usize, usize)> = [&HOST.second, &HOST.label, &HOST.about, &HOST.section, &HOST.kind].iter().map(|r| (r.rva, r.rva + r.old.len())).collect();
        spans.sort_unstable();
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0));
        assert!(spans[0].0 >= HOST.group && spans[4].1 <= HOST.group + 0x28);
    }

    #[test]
    fn the_switch_names_choosers_each_once_and_all_names_every_one() {
        assert_eq!(choosers_of(None), (vec![], vec![]));
        assert_eq!(choosers_of(Some("0")), (vec![], vec![]));
        assert_eq!(choosers_of(Some("1")).0, vec![Chooser::Option("upscaler_mode")]);
        assert_eq!(choosers_of(Some(" FG , profile ")).0, vec![Chooser::Option("frame_generation"), Chooser::Profile]);
        // (FAVELA 13/12: HDR is an option of the settings now, a chooser by its own key)
        let (taken, left) = choosers_of(Some("rt,rt,what,fps,dlss,hdr"));
        assert_eq!(taken, vec![Chooser::Option(HOST_RT_KEY), Chooser::Option("frame_rate"), Chooser::Option("upscaler_mode"), Chooser::Option("hdr")]);
        assert_eq!(left, vec!["rt", "what"]);
        let (every, left) = choosers_of(Some("dlss,all"));
        assert_eq!(every.len(), ALL.len());
        assert!(left.is_empty(), "named again by all: no fault");
        assert_eq!(every[0], Chooser::Option("upscaler_mode"));
        // `all` alone: the console, then the preset, at the top.
        let (every, _) = choosers_of(Some("all"));
        assert_eq!(&every[..3], &[Chooser::Console, Chooser::Profile, Chooser::Option("upscaler_mode")]);
        assert_eq!(places_in(&every), (Some(0), Some(1)));
        assert_eq!(places_in(&choosers_of(Some("dlss,profile")).0), (None, Some(1)));
        assert_eq!(places_in(&[]), (None, None));
        assert_eq!(places(), (None, None), "nothing installed in the tests");
        let (_, left) = choosers_of(Some("all,dlss"));
        assert_eq!(left, vec!["dlss"], "named again by hand: told");
        // Every name of `all` is a chooser, each another.
        let named: Vec<Chooser> = ALL.iter().map(|n| Chooser::named(n).expect(n)).collect();
        assert!(named.iter().enumerate().all(|(i, c)| !named[..i].contains(c)));
    }

    #[test]
    fn every_chooser_has_its_choices_and_its_own_default_only_where_it_is_none_of_them() {
        for name in ALL {
            let chooser = Chooser::named(name).expect(name);
            let words = chooser.words();
            assert!(words.len() >= 2 && words.len() < 256, "{name}");
            if let Some(key) = chooser.option() {
                let def = SETTINGS.iter().find(|d| d.key == key).expect(key);
                assert_eq!(words.len(), def.choices.len() + usize::from(has_default(def)), "{name}");
            }
        }
        // The upscaler's mode, the rays, frame generation and Reflex default
        // to one of their choices: no `default` of their own.
        let fg = Chooser::Option("frame_generation").words();
        assert_eq!(fg, vec!["off", "2x", "3x", "4x", "5x", "6x", "dynamic", "dynamic_nvidia"]);
        assert_eq!(Chooser::Option(HOST_RT_KEY).words(), vec!["off", "emulated", "on"]);
        let dlss = Chooser::named("dlss").expect("dlss").words();
        assert!(dlss.contains(&"native") && dlss.contains(&"quality") && dlss.contains(&"balanced") && dlss.contains(&"performance"));
        assert_ne!(dlss.last(), Some(&"default"));
        // The title's frame-rate cap and the window keep theirs.
        assert_eq!(Chooser::named("fps").expect("fps").words().last(), Some(&"default"));
        assert_eq!(Chooser::named("window").expect("window").words(), vec!["fullscreen", "borderless", "windowed", "default"]);
        let mut profiles_shown = vec!["xbox360", "minimo", "low", "medium", "high", "ultra"];
        if profiles::extreme_shown() {
            profiles_shown.push("extreme");
        }
        profiles_shown.push("custom");
        assert_eq!(Chooser::Profile.words(), profiles_shown, "extreme only with LARP_PROFILE_EXTREMO=1");
        assert_eq!(profile_about(false), "game_menu.profile.about");
        assert_eq!(profile_about(true), "game_menu.profile.about_extreme");
        // (each profile's name in the title's menu is a text of its own, the hidden one's too)
        for word in Chooser::Profile.words().into_iter().chain(["extreme"]) {
            assert!(larp_core::i18n::lookup(&format!("game_menu.profile.{word}")).is_some(), "{word}");
        }
        assert_eq!(Chooser::Console.words(), vec!["series-x", "series-s"], "no `default` of its own: it is the Series X");
        assert_eq!(Chooser::Console.option(), Some(CONSOLE_KEY));
        assert_eq!(Chooser::Profile.option(), None);
        let target = Chooser::named("fgt").expect("fgt").words();
        assert_eq!(target.first(), Some(&"monitor"));
        assert!(target.contains(&"144") && target.contains(&"165") && target.contains(&"240"));
    }

    #[test]
    fn a_chooser_is_at_its_choice_or_at_the_last() {
        let words = ["off", "2x", "3x", "4x", "default"];
        assert_eq!(place_of(&words, Some("off")), 0);
        assert_eq!(place_of(&words, Some("3X")), 2);
        assert_eq!(place_of(&words, Some("default")), 4);
        assert_eq!(place_of(&words, Some("else")), 4);
        assert_eq!(place_of(&words, None), 4);
        // The profile that is none of the four is `custom`.
        assert_eq!(place_of(&["low", "medium", "high", "ultra", "custom"], None), 4);
    }

    #[test]
    fn a_row_holds_its_keys_range_and_a_value_gives_its_choice_back() {
        let k = text_key(1, 0);
        assert_eq!(k, 0x7FA5_0100);
        assert_eq!(shown(k, 5, 2), [k, k + 4, 1, k + 2, 2, 4]);
        assert_eq!(shown(k, 5, 9), [k, k + 4, 1, k + 4, 4, 4], "past the end: the last");
        assert_eq!(picked(k, 5, k + 3), Some(3));
        assert_eq!(picked(k, 5, k + 5), None);
        assert_eq!(picked(k, 5, 60), None, "the member's own number is no pick");
        assert_eq!(picked(k, 5, k - 1), None);
        // The choosers' blocks do not meet, and stay under the sign bit.
        for c in 1..MAX {
            assert!(text_key(c - 1, 255) < text_key(c, 0));
        }
        assert!(text_key(MAX - 1, 255) < 0x8000_0000);
    }

    #[test]
    fn the_host_s_changes_put_it_on_our_page_last_under_our_heading_with_our_words() {
        let page = 0x1234_5678;
        let made = changes(Chooser::Option("upscaler_mode"), page);
        assert_eq!(made.len(), 5);
        for (_, old, new) in &made {
            assert_eq!(old.len(), new.len());
        }
        let (rva, _, new) = made.last().unwrap();
        assert_eq!((*rva, &new[..]), (HOST.second.rva, &page.to_le_bytes()[..]));
        assert_eq!(made[0].2, super::super::joaat("favela_upscaler_mode_label").to_le_bytes());
        assert_eq!(made[2].2[..4], super::super::joaat("favela_section").to_le_bytes(), "the section rows asks for");
        assert_eq!(made[2].2[4..], [0, 0, 0, 0], "of order 0, as rows asks");
        assert_eq!(made[3].2, KIND_STEPPER);
        assert_eq!(changes(Chooser::Profile, page)[1].2, super::super::joaat("favela_profile_about").to_le_bytes());
        assert_eq!(Chooser::Profile.keys(), (super::super::joaat("favela_profile_label"), super::super::joaat("favela_profile_about")));
        // The console's chooser has the texts of the console's On/Off row:
        // its own, not the settings' (which say nothing of the preset).
        assert_eq!(Chooser::Console.keys(), (super::super::joaat("favela_console_menu_label"), super::super::joaat("favela_console_menu_about")));
        assert_ne!(Chooser::Console.keys().1, super::super::joaat("favela_console_about"));
    }

    #[test]
    fn a_member_s_provider_is_found_as_the_visitor_finds_it() {
        // m0: [[m0+8]]; else m8: [m8+0x10]; else none.
        let provider = 0x1234usize;
        let inner = [provider];
        let m0 = [0usize, inner.as_ptr() as usize];
        let m8 = [0usize, 0, 0x5678];
        // SAFETY: references of the test's.
        unsafe {
            assert_eq!(provider_of(&[m0.as_ptr() as usize, m8.as_ptr() as usize, 0]), provider);
            assert_eq!(provider_of(&[0, m8.as_ptr() as usize, 0]), 0x5678);
            assert_eq!(provider_of(&[0, 0, 7]), 0);
        }
    }

    #[test]
    fn a_pool_gives_a_row_only_with_a_store_and_a_free_one() {
        // {store, size, .., out @0x10, .., head @0x20 (low 32 bits), ..}
        let mut pool = [0u64; 8];
        let at = |p: &[u64; 8]| p.as_ptr() as usize;
        // SAFETY: the test's pool.
        unsafe {
            assert!(!room(0));
            pool[POOL_STORE / 8] = 0x1000;
            pool[POOL_HEAD / 8] = 0xFFFF_FFFF_0000_0005;
            assert!(room(at(&pool)));
            pool[POOL_HEAD / 8] = 0x0000_0003_0001_FFFE;
            assert!(!room(at(&pool)), "an empty free list");
            pool[POOL_HEAD / 8] = 7;
            pool[POOL_STORE / 8] = 0;
            assert!(!room(at(&pool)), "no store");
        }
    }

    #[test]
    fn with_the_tab_all_is_every_graphics_option_of_the_f10_menu() {
        let (every, left) = choosers_with(Some("all"), true);
        assert!(left.is_empty());
        assert!(every.len() > 50 && every.len() <= MAX, "{}", every.len());
        assert_eq!(&every[..ALL.len()], &choosers_of(Some("all")).0[..]);
        assert!(every.contains(&Chooser::Option("rt_local_shadows")) && every.contains(&Chooser::Option("resolution")));
        for key in NOT_CHOSEN.iter().chain(&["first_person", "fov_third_on_foot", "no_letterbox"]) {
            assert!(!every.contains(&Chooser::Option(key)), "{key}");
        }
        let mut options: Vec<&str> = every.iter().filter_map(|c| c.option()).collect();
        let n = options.len();
        options.sort_unstable();
        options.dedup();
        assert_eq!(options.len(), n, "each option once");
        assert_eq!(choosers_with(Some("todas"), false).0, every, "todas without the tab too");
        // Without the tab, `all` is the thirteen of before; an option's own key names it.
        assert_eq!(choosers_with(Some("all"), false).0.len(), ALL.len());
        assert_eq!(choosers_of(Some("lod_scale")).0, vec![Chooser::Option("lod_scale")]);
        assert_eq!(choosers_of(Some("first_person,language")).1, vec!["first_person", "language"]);
        assert!(every.iter().all(|c| c.words().len() <= 256), "a block of 256 text keys each");
        assert!(text_key(every.len() - 1, 255) < 0x8000_0000);
    }

    #[test]
    fn each_chooser_has_functions_of_its_own() {
        let ours: [[usize; MAX]; 4] = [each_chooser!(refresh), each_chooser!(state), each_chooser!(publish), each_chooser!(commit)];
        let all: Vec<usize> = ours.iter().flatten().copied().collect();
        assert!(all.iter().enumerate().all(|(i, f)| *f != 0 && !all[..i].contains(f)));
        assert_eq!(OUR_VT.len(), MAX);
        assert!(ALL.len() <= MAX);
    }

    #[test]
    fn with_no_chooser_asked_nothing_reaches_the_title() {
        // A row of the numbers' fields, as the title's refresh would leave
        // it for the member (60 in 30..=500 by 10): what ours write over it.
        let mut row = [0u8; 0x80];
        let at = row.as_mut_ptr();
        // SAFETY: the test's row.
        unsafe {
            field(at, ROW_VALUE).write_unaligned(60);
            let [least, most, step, value, place, size] = shown(text_key(0, 0), 9, 4);
            for (to, v) in [(ROW_LEAST, least), (ROW_MOST, most), (ROW_STEP, step), (ROW_VALUE, value), (ROW_PLACE, place), (ROW_SIZE, size)] {
                field(at, to).write_unaligned(v);
            }
            assert_eq!(picked(text_key(0, 0), 9, field(at, ROW_VALUE).read_unaligned()), Some(4));
        }
        // With no chooser asked for (the test's environment), commit does
        // nothing and calls nothing of the title's (BASE is 0: a call
        // would fault), take refuses, and no copy is made.
        // SAFETY: the second table's place of the test's row.
        assert_eq!(unsafe { commit::<1>(at.wrapping_add(ROW_SIDE), 0, 0, 0) }, 0);
        // SAFETY: as above; nothing is read past the asking.
        assert!(!unsafe { take(BASE_AT, at, 0) });
        // SAFETY: no row: nothing is put, nothing given back.
        assert_eq!(unsafe { put(Vec::new(), at, &|_, _| {}) }, 0);
        assert!(copies_of_this_build().is_empty());
        assert!(!copies_asked());
        assert!(!installed());
    }

    /// The calls of a test's destructor: (row, its argument).
    static DROPPED: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());

    extern "system" fn test_drop(row: *mut u8, delete: u32) -> *mut u8 {
        DROPPED.lock().unwrap().push((row as usize, delete));
        row
    }

    #[test]
    fn a_row_goes_back_by_its_own_table_s_destructor_and_what_is_not_put_goes_back() {
        // Two rows whose own table's slot 0 is the test's destructor (as a
        // row of another class than the numbers' would have its own).
        let table: [usize; 1] = [test_drop as *const () as usize];
        let mut rows = [[0usize; 2]; 3];
        for row in &mut rows {
            row[0] = table.as_ptr() as usize;
        }
        let at = |i: usize| rows[i].as_ptr() as usize;
        // SAFETY: the test's rows and table.
        unsafe { give_back(at(0) as *mut u8) };
        assert_eq!(DROPPED.lock().unwrap().as_slice(), &[(at(0), 1)]);
        DROPPED.lock().unwrap().clear();
        // A section with room for one: the first is put, the others go back.
        #[repr(C)]
        struct Section {
            cap: u32,
            len: u32,
            rows: *mut usize,
        }
        let mut store = [0usize; 1];
        let mut section = Section { cap: 1, len: 0, rows: store.as_mut_ptr() };
        // SAFETY: the test's section (it does not grow) and rows.
        let put_in = unsafe { put(vec![at(0), at(1), at(2)], (&raw mut section).cast(), &|_, _| {}) };
        assert_eq!((put_in, section.len, store[0]), (1, 1, at(0)));
        assert_eq!(DROPPED.lock().unwrap().as_slice(), &[(at(1), 1), (at(2), 1)]);
        DROPPED.lock().unwrap().clear();
        // No section: every one goes back.
        // SAFETY: as above.
        assert_eq!(unsafe { put(vec![at(1), at(2)], std::ptr::null_mut(), &|_, _| {}) }, 0);
        assert_eq!(DROPPED.lock().unwrap().as_slice(), &[(at(1), 1), (at(2), 1)]);
    }
}
