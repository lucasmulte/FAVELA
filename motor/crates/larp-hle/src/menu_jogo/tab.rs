//! `LARP_MENU_JOGO_TAB` (off unless given): a ninth tab, "Gráficos", in the
//! title's options menu, after its own eight; the rows of ours (`rows`,
//! `LARP_MENU_JOGO_ROWS`) and the choosers (`lists`, `LARP_MENU_JOGO_LISTS`)
//! go to it in the stead of the Display page. Step 7 of the plan
//! (`analise-cgbj\estado-sessoes\menu-jogo-0912.md`).
//!
//! What the title does (build 1.0.2.1; the tabs' builder +0x23a5590 and the
//! register +0x23a5790 read instruction by instruction, 12/12/2026): the
//! builder is called once each time the options are made, at +0x23a551c,
//! with the options' object; it empties the tab bar (a list at +0xed8 of the
//! object) and registers each of its eight tabs with `register(owner, &key,
//! category, sub-key, group)`. The register makes a tab entry of 0x48 bytes
//! (key +0x30, category +0x34, sub-key +0x38, group +0x3c, and a byte saying
//! whether the tab is the one last chosen) and appends it to that list (the
//! list grows as needed and tells its watchers: no room for eight only). The
//! sub-key is the text of the tab's name. A page is made when its tab is
//! chosen (`+0x239d470`, with the tab's key): its visitor (`+0x239deb0`)
//! goes over the members of the settings and takes those whose group record
//! `{key, key}` names the page's key.
//!
//! The run of 10/12/2026 (`jogar-favela-0.6.4-larp23-061011.log`), with
//! this tab under a key of our own (`favela_graphics_tab`): the register was
//! called after the title's eight with our key (`menu tab: registered`, and
//! `pause_sair`'s watch of the register saw it, ninth), yet the player saw
//! no ninth tab and no page was ever made for it (no `menu rows: our page
//! was made` in that run; with the rows on Display it is there each time
//! Tela opens). So the entry is in the list and the screen leaves it out.
//! Which of its words the screen does not know is not proven from here; the
//! one ninth tab ever seen in this title (XLauncher V3's notes, GPL-3.0,
//! facts only, no code of it; and two choosers of an emulator's seen in game
//! on it) is the PC's own Graphics tab, registered by the same call with the
//! title's own words: key `Graphics` (0x7a62ca2d), category `graphics`,
//! sub-key 0x9a46cdb1 (the heading the title's graphics members name, with a
//! text of the title's) and group `default`. Members of that page exist in
//! the console's image (the 76 PC rows: texture, water, volumetrics...).
//!
//! So, `LARP_MENU_JOGO_TAB`:
//! * `1` (or `graficos`): the tab is registered with the PC Graphics tab's
//!   own words, and the title's own rows of that page are left out of it:
//!   the visitor is given through us ([`visit`]), and on that page a member
//!   whose group names Graphics is passed over (as a member of another page
//!   is: nothing done, 0 given back), but for the choosers' host
//!   (`lists::HOST_GROUP`). Those rows are the PC's: most do nothing on the
//!   console's engine or are unsafe under ours. What stays: our heading,
//!   the choosers, the On/Off rows and "Sair do jogo";
//! * `pc`: the same tab with the title's rows kept (to see whether a ninth
//!   tab shows at all, the reference's case; not for players);
//! * `nosso`: the key of our own of 10/12 (registered, not shown).
//!
//! With neither `LARP_MENU_JOGO_ROWS` nor `LARP_MENU_JOGO_LISTS` the tab
//! would be empty (`1`, `nosso`) and is not put; with either, it is
//! registered only if what they ask for went in (looked at when the options
//! are made, after everything was installed). `pc` needs neither.
//!
//! NOT PROVEN: that the screen shows the tab under the Graphics words on
//! this engine (the player sees); that the title has the text of 0x9a46cdb1
//! (if it has none ours is given, "Gráficos"). The log says
//! `menu tab: registered`, `menu tab: the tab's name was asked for` (by
//! which key, and whether the title had a text) and, on the page,
//! `hidden=N` (the title's rows left out) in `menu rows: our page was made`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use super::joaat;

/// A place of the title's code and the bytes it is to have.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    what: &'static str,
}

/// The call of the tabs' builder (compared before it is taken).
const BUILD_CALL: Site = Site { rva: 0x23a_551c, bytes: &[0xE8, 0x6F, 0x00, 0x00, 0x00], what: "the call of the tabs' builder" };
/// The builder's first instructions (`push rsi; push rdi; sub rsp, 58h;
/// mov rsi, rcx`).
const BUILDER: Site = Site { rva: 0x23a_5590, bytes: &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCE], what: "the tabs' builder" };
/// The register's first instructions.
const REGISTER: Site = Site {
    rva: 0x23a_5790,
    bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x40],
    what: "the register of a tab",
};
/// The Display tab's registration: `mov dword [rdx], Display; call
/// register` (its own key and call, as ours are made).
const DISPLAY_REGISTERED: Site = Site {
    rva: 0x23a_565f,
    bytes: &[0xC7, 0x02, 0xF1, 0x18, 0xB1, 0x8C, 0xE8, 0x26, 0x01, 0x00, 0x00],
    what: "the Display tab's registration",
};
const SITES: [&Site; 4] = [&BUILD_CALL, &BUILDER, &REGISTER, &DISPLAY_REGISTERED];

/// The list builder's taking of its visitor: `lea r9, [visitor]` (the
/// function the members are given to), seven bytes that become a call of a
/// stub of ours that puts [`visit`] in `r9`.
const VISIT_TAKEN: Site = Site { rva: 0x239_d5f1, bytes: &[0x4C, 0x8D, 0x0D, 0xB8, 0x08, 0x00, 0x00], what: "the list builder's taking of its visitor" };
/// The visitor's first instructions (eight pushes and `sub rsp, 38h`).
const VISITOR: Site = Site {
    rva: 0x239_deb0,
    bytes: &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38],
    what: "the list builder's visitor",
};
/// The builder's putting of the page's key in what the visitor is given
/// (`mov [r11+10h], edx`), and the visitor's compare of a group with it
/// (`mov ecx, [rsi+10h]; cmp [rax], ecx`): the key is at +0x10 of the
/// visitor's first argument.
const KEY_GIVEN: Site = Site { rva: 0x239_d5ff, bytes: &[0x41, 0x89, 0x53, 0x10], what: "the builder's giving of the page's key to the visitor" };
const KEY_COMPARED: Site = Site { rva: 0x239_df69, bytes: &[0x8B, 0x4E, 0x10, 0x39, 0x08], what: "the visitor's compare of a group with the page's key" };
const FILTER_SITES: [&Site; 4] = [&VISIT_TAKEN, &VISITOR, &KEY_GIVEN, &KEY_COMPARED];
/// Where the page's key is in the visitor's first argument.
const CLOSURE_KEY: usize = 0x10;

/// The Display page's key (the title's hash of `Display`): where the rows
/// go without the tab.
pub(super) const DISPLAY: u32 = joaat("Display");
/// Our own tab's key, and the text key of its name (its sub-key): `nosso`.
pub(super) const KEY: u32 = joaat("favela_graphics_tab");
pub(super) const NAME: u32 = joaat("favela_tab");
/// The PC Graphics tab's key and its name's text key (the heading its
/// members name), the title's.
pub(super) const GRAPHICS: u32 = joaat("Graphics");
pub(super) const GRAPHICS_NAME: u32 = 0x9a46_cdb1;
/// The category (`graphics`, which no tab of the console's uses) and the
/// group (`default`, the Display tab's).
const CATEGORY: u32 = joaat("graphics");
const GROUP: u32 = joaat("default");
/// The keys of the title's eight tabs, and of the two it leaves out
/// (Graphics, Dev): ours (`nosso`) is none of them.
#[cfg(test)]
const TITLE_TABS: [u32; 10] = [0x1b24_3adf, 0x8555_6c49, 0xbd09_c566, 0x8cb1_18f1, 0xe1fa_e40b, 0xb2a8_1841, 0xb866_13ff, 0x5926_d505, 0x7a62_ca2d, 0xea7b_6536];

/// What `LARP_MENU_JOGO_TAB` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Our own key (10/12: registered, not shown).
    Ours,
    /// The PC Graphics tab's words; the title's rows of it kept or not.
    Graphics { title_rows: bool },
}

impl Kind {
    fn of(value: Option<&str>) -> Option<Kind> {
        match value.map(|v| v.trim().to_lowercase()).as_deref() {
            Some("1" | "graficos" | "gráficos" | "graphics") => Some(Kind::Graphics { title_rows: false }),
            Some("pc" | "graficos-pc" | "graphics-pc") => Some(Kind::Graphics { title_rows: true }),
            Some("nosso" | "ours") => Some(Kind::Ours),
            _ => None,
        }
    }

    /// The words the tab is registered with: key, category, sub-key, group.
    fn words(self) -> (u32, u32, u32, u32) {
        match self {
            Kind::Ours => (KEY, CATEGORY, NAME, GROUP),
            Kind::Graphics { .. } => (GRAPHICS, CATEGORY, GRAPHICS_NAME, GROUP),
        }
    }

    /// Whether the title's own rows of the page are left out.
    fn hides(self) -> bool {
        self == Kind::Graphics { title_rows: false }
    }
}

/// The kind this run asks for (`None`: no tab).
pub(super) fn kind() -> Option<Kind> {
    static KIND: OnceLock<Option<Kind>> = OnceLock::new();
    *KIND.get_or_init(|| Kind::of(std::env::var("LARP_MENU_JOGO_TAB").ok().as_deref()))
}

/// The key the register reads (a place that lives as long as the process):
/// the kind's, set at the install.
static KEY_CELL: AtomicU32 = AtomicU32::new(KEY);
/// The title's image (0 until the call is ours).
static BASE: AtomicUsize = AtomicUsize::new(0);
/// Whether the tab is put (then the rows go to it).
static PUT: AtomicBool = AtomicBool::new(false);
/// Whether the visitor is ours and leaves the title's rows of the page out.
static HIDES: AtomicBool = AtomicBool::new(false);
/// For the log: times the options were made; the title's rows left out.
static MADE: AtomicU32 = AtomicU32::new(0);
static HIDDEN: AtomicU32 = AtomicU32::new(0);

fn asked() -> bool {
    kind().is_some()
}

/// Whether the switch asks for the tab (its name is then needed).
pub(super) fn on() -> bool {
    asked()
}

/// The page the rows of ours and the choosers go to: our tab if it is put,
/// else Display.
pub(super) fn page() -> u32 {
    if PUT.load(Ordering::Relaxed) { KEY_CELL.load(Ordering::Relaxed) } else { DISPLAY }
}

/// The title's rows the visitor has left out of the page so far.
pub(super) fn hidden() -> u32 {
    HIDDEN.load(Ordering::Relaxed)
}

/// The texts of ours the tab needs, by name: its name (by its key and its
/// sub-key; answered only where the title has no text, as every text of
/// ours).
pub(super) fn named() -> Vec<(String, String)> {
    if kind() != Some(Kind::Ours) {
        return Vec::new();
    }
    let name = larp_core::i18n::text("game_menu.tab").to_owned();
    vec![("favela_graphics_tab".to_owned(), name.clone()), ("favela_tab".to_owned(), name)]
}

/// The same by raw key: the category's, and with the Graphics words the
/// tab's key and sub-key (the title's own text, if it has one, stands).
pub(super) fn raw() -> Vec<(u32, String)> {
    let Some(kind) = kind() else { return Vec::new() };
    let name = larp_core::i18n::text("game_menu.tab").to_owned();
    match kind {
        Kind::Ours => vec![(CATEGORY, name)],
        Kind::Graphics { .. } => vec![(CATEGORY, name.clone()), (GRAPHICS, name.clone()), (GRAPHICS_NAME, name)],
    }
}

/// Whether `key` is one by which the put tab's name may be asked for (for
/// the log, from `text`'s wrapper: lock free).
pub(super) fn names(key: u32) -> bool {
    if !PUT.load(Ordering::Relaxed) {
        return false;
    }
    let (tab, category, name, _) = kind().map_or((0, 0, 0, 0), Kind::words);
    key == tab || key == name || key == category
}

/// The tab's name was asked for by `key` (one [`names`] took); `title`:
/// whether the title had a text for it (else ours was given). Logged once
/// for each key and answer.
pub(super) fn name_asked(key: u32, title: bool) {
    // (Three keys can name it, each answered by the title or by us.)
    static SAID: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
    let said = &SAID[if title { 3 } else { 0 }..][..3];
    if key == 0 || said.iter().any(|k| k.load(Ordering::Relaxed) == key) {
        return;
    }
    if said.iter().any(|k| k.compare_exchange(0, key, Ordering::Relaxed, Ordering::Relaxed).is_ok()) {
        tracing::info!(
            key = format_args!("{key:#010x}"),
            title,
            "menu tab: the tab's name was asked for (title: the title had a text for this key; else ours was given)"
        );
    }
}

/// Whether anything of ours goes on the tab: the On/Off rows or the
/// choosers, installed (not only asked for); with `pc` the title's own rows
/// are there.
fn something_on_it() -> bool {
    kind() == Some(Kind::Graphics { title_rows: true }) || super::rows::puts_rows() || super::lists::installed()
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
    let Some(kind) = kind() else { return };
    let (key, category, name, group) = kind.words();
    // SAFETY: the title's register, compared at the start, with the
    // arguments its builder gives it (the fifth on the stack, as the
    // builder puts it at [rsp+20h]); the key from a place that lives as
    // long as the process (the register copies it).
    unsafe {
        let register: Register = std::mem::transmute(base + REGISTER.rva);
        register(owner, KEY_CELL.as_ptr().cast_const(), category, name, group);
    }
    if made <= 4 || made.is_power_of_two() {
        tracing::info!(
            made,
            ?kind,
            key = format_args!("{key:#010x}"),
            name = format_args!("{name:#010x}"),
            hidden = hidden(),
            "menu tab: registered after the title's eight tabs (LARP_MENU_JOGO_TAB; hidden: the title's rows left out of its page so far)"
        );
    }
}

type Visit = unsafe extern "system" fn(*const u8, *const [usize; 3]) -> u8;

/// Whether a member whose group record is `group` (its two keys) is to be
/// left out of page `page`: one of the title's on the Graphics page, but for
/// the choosers' host (`host`: its record's address; `at`: this one's).
fn leaves_out(page: u32, group: [u32; 2], at: usize, host: usize) -> bool {
    page == GRAPHICS && at != host && group.contains(&GRAPHICS)
}

/// In the stead of the list builder's visitor (`closure`: what the builder
/// gives it, the page's key at +0x10; `member`: its reference to a member):
/// on the Graphics page a member of the title's that names that page is
/// passed over as one of another page is (nothing done, 0); everything else
/// goes to the title's visitor.
unsafe extern "system" fn visit(closure: *const u8, member: *const [usize; 3]) -> u8 {
    let base = BASE.load(Ordering::Acquire);
    if HIDES.load(Ordering::Relaxed) && !closure.is_null() && !member.is_null() {
        // SAFETY: the builder's own argument to its visitor, whose key is at
        // +0x10 (compared at the start).
        let page = unsafe { closure.add(CLOSURE_KEY).cast::<u32>().read_unaligned() };
        if page == GRAPHICS {
            // SAFETY: the visitor's reference to a member, as the visitor
            // reads it; the places compared at the start.
            let group = unsafe { super::lists::group_of(base, member) };
            if group != 0 {
                // SAFETY: the record the member's provider answered with,
                // `{key, key}`, as the visitor reads it.
                let keys = unsafe { [(group as *const u32).read_unaligned(), ((group + 4) as *const u32).read_unaligned()] };
                if leaves_out(page, keys, group, base + super::lists::HOST_GROUP) {
                    let n = HIDDEN.fetch_add(1, Ordering::Relaxed) + 1;
                    if n <= 3 {
                        tracing::info!(
                            record = format_args!("+{:#x}", group.wrapping_sub(base)),
                            n,
                            "menu tab: a row of the title's left out of the Graphics page (LARP_MENU_JOGO_TAB=1; =pc keeps them)"
                        );
                    }
                    return 0;
                }
            }
        }
    }
    // SAFETY: the title's visitor, compared at the start, with its own
    // arguments.
    unsafe {
        let title: Visit = std::mem::transmute(base + VISITOR.rva);
        title(closure, member)
    }
}

/// The stub the builder calls in the stead of `lea r9, [visitor]`: `mov
/// r9, visit; ret` (it changes `r9` alone, as the `lea` did, and no flag).
fn visit_stub(to: usize) -> [u8; 11] {
    let mut stub = [0u8; 11];
    stub[..2].copy_from_slice(&[0x49, 0xB9]);
    stub[2..10].copy_from_slice(&(to as u64).to_le_bytes());
    stub[10] = 0xC3;
    stub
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

/// Which place of `sites` differs from build 1.0.2.1, by `read` (an RVA and
/// how many bytes; `None` if not in the image).
fn differing(sites: &[&Site], read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<&'static str> {
    sites.iter().find(|site| read(site.rva, site.bytes.len()).as_deref() != Some(site.bytes)).map(|site| site.what)
}

/// Puts our visitor in the list builder (`1`): whether it is in. Nothing is
/// changed if a place differs.
///
/// # Safety
/// As [`install`]'s; `BASE` is set.
unsafe fn filter(base: usize, read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> bool {
    if let Some(what) = differing(&FILTER_SITES, read).or_else(|| super::lists::visitor_differs(read)) {
        tracing::warn!("menu tab: {what} differs (another build?): the title's rows of the Graphics page could not be left out, so no tab is put");
        return false;
    }
    let stub = visit_stub(visit as *const () as usize);
    // SAFETY: the caller's promise; the seven bytes are the `lea` compared
    // above, whole, which no branch enters but at its start (the builder's
    // straight run from +0x239d566 to its call at +0x239d622); the stub
    // changes `r9` alone, as the `lea` did.
    match unsafe { larp_loader::call_stub(base + VISIT_TAKEN.rva, VISIT_TAKEN.bytes, &stub) } {
        Ok(()) => {
            HIDES.store(true, Ordering::Relaxed);
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "menu tab: the visitor was not taken: the title's rows of the Graphics page could not be left out, so no tab is put");
            false
        }
    }
}

/// Puts our tab after the title's, if the switch asks for it, something is
/// to go on it, and the image is build 1.0.2.1 at every place used; else
/// changes nothing (and the rows stay on Display).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    let Some(kind) = kind() else {
        if std::env::var("LARP_MENU_JOGO_TAB").is_ok_and(|v| !v.trim().is_empty() && v.trim() != "0") {
            tracing::warn!("menu tab: LARP_MENU_JOGO_TAB is none of 1 (graficos), pc, nosso: no tab is put");
        }
        return;
    };
    if kind != (Kind::Graphics { title_rows: true }) && super::rows::mode().is_none() && !super::lists::on() {
        tracing::warn!("menu tab: LARP_MENU_JOGO_TAB with neither LARP_MENU_JOGO_ROWS nor LARP_MENU_JOGO_LISTS: the tab would be empty and is not put");
        return;
    }
    if !super::text::wrapped() {
        tracing::warn!("menu tab: the texts of ours are not in (see the line above): no tab is put, it could show with no name");
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n).is_some_and(|end| end <= size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some(what) = differing(&SITES, &read) {
        tracing::warn!("menu tab: {what} differs (another build?): no tab is put; the rows of ours stay on the Display page");
        return;
    }
    BASE.store(base, Ordering::Release);
    let (key, _, name, _) = kind.words();
    KEY_CELL.store(key, Ordering::Relaxed);
    // (The visitor first: without it the Graphics words would bring the
    // title's PC rows.)
    // SAFETY: the caller's promise; `BASE` is set.
    if kind.hides() && !unsafe { filter(base, &read) } {
        return;
    }
    let call: &[u8; 5] = BUILD_CALL.bytes.try_into().expect("5 bytes");
    // SAFETY: the caller's promise; the five bytes are the call compared
    // above; `built` has the builder's signature at this one site.
    match unsafe { larp_loader::call_site(base + BUILD_CALL.rva, call, built as *const () as usize) } {
        Ok(()) => {
            PUT.store(true, Ordering::Relaxed);
            tracing::info!(
                ?kind,
                key = format_args!("{key:#010x}"),
                name = format_args!("{name:#010x}"),
                hides_title_rows = HIDES.load(Ordering::Relaxed),
                "menu tab: a tab follows the title's eight, and the rows of ours and the choosers go to it in the stead of Display (LARP_MENU_JOGO_TAB: 1 the PC Graphics tab's words without its PC rows, pc with them, nosso our own key)"
            );
        }
        // (The visitor, if ours, only leaves rows out of the Graphics page,
        // which no tab opens without ours.)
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
        // The `lea` names the visitor; the key is at +0x10 where it is given
        // and where it is compared.
        let rel = i32::from_le_bytes(VISIT_TAKEN.bytes[3..7].try_into().unwrap());
        assert_eq!((VISIT_TAKEN.rva + 7).wrapping_add_signed(rel as isize), VISITOR.rva);
        assert_eq!((usize::from(KEY_GIVEN.bytes[3]), usize::from(KEY_COMPARED.bytes[2])), (CLOSURE_KEY, CLOSURE_KEY));
    }

    #[test]
    fn our_keys_are_none_of_the_title_s_and_the_graphics_words_are_its() {
        assert_eq!((CATEGORY, GROUP, DISPLAY, GRAPHICS), (0xbc09_8ed9, 0xe4df_46d5, 0x8cb1_18f1, 0x7a62_ca2d));
        assert!(TITLE_TABS.contains(&GRAPHICS));
        for key in [KEY, NAME] {
            assert!(!TITLE_TABS.contains(&key), "{key:#x}");
            assert!(![CATEGORY, GROUP, 0xc399_a717, GRAPHICS_NAME].contains(&key), "{key:#x}");
        }
        assert_ne!(KEY, NAME);
        assert_eq!(Kind::Ours.words(), (KEY, CATEGORY, NAME, GROUP));
        assert_eq!((Kind::Graphics { title_rows: false }).words(), (GRAPHICS, CATEGORY, GRAPHICS_NAME, GROUP));
    }

    #[test]
    fn the_switch_s_words() {
        for v in ["1", "graficos", "Gráficos", " graphics "] {
            assert_eq!(Kind::of(Some(v)), Some(Kind::Graphics { title_rows: false }), "{v}");
        }
        assert_eq!(Kind::of(Some("pc")), Some(Kind::Graphics { title_rows: true }));
        assert_eq!(Kind::of(Some("nosso")), Some(Kind::Ours));
        for v in [None, Some(""), Some("0"), Some("2"), Some("sim")] {
            assert_eq!(Kind::of(v), None, "{v:?}");
        }
        assert!((Kind::Graphics { title_rows: false }).hides());
        assert!(!(Kind::Graphics { title_rows: true }).hides() && !Kind::Ours.hides());
    }

    #[test]
    fn only_the_title_s_rows_of_the_graphics_page_are_left_out() {
        let host = 0x7ff6_06c5_9978;
        // A PC row (either key naming Graphics) on the Graphics page: out.
        assert!(leaves_out(GRAPHICS, [GRAPHICS, 0], host + 0x28, host));
        assert!(leaves_out(GRAPHICS, [0x8ad5_8210, GRAPHICS], host - 0x38, host));
        // The host, whatever its keys: in.
        assert!(!leaves_out(GRAPHICS, [GRAPHICS, GRAPHICS], host, host));
        // Another page's member, or another page: untouched.
        assert!(!leaves_out(GRAPHICS, [DISPLAY, 0], host + 8, host));
        assert!(!leaves_out(DISPLAY, [GRAPHICS, 0], host + 8, host));
        assert!(!leaves_out(KEY, [GRAPHICS, KEY], host + 8, host));
    }

    #[test]
    fn the_stub_puts_visit_in_r9_and_returns() {
        let stub = visit_stub(0x1122_3344_5566_7788);
        assert_eq!(stub, [0x49, 0xB9, 0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0xC3]);
    }

    #[test]
    fn any_place_off_is_refused() {
        let all: Vec<&Site> = SITES.iter().chain(FILTER_SITES.iter()).copied().collect();
        let image = |but: Option<usize>| {
            let all = all.clone();
            move |rva: usize, n: usize| -> Option<Vec<u8>> {
                let mut bytes = all.iter().find(|s| s.rva == rva)?.bytes.to_vec();
                if but == Some(rva) {
                    bytes[0] ^= 1;
                }
                bytes.get(..n).map(<[u8]>::to_vec)
            }
        };
        assert_eq!(differing(&SITES, &image(None)), None);
        assert_eq!(differing(&FILTER_SITES, &image(None)), None);
        for site in SITES {
            assert_eq!(differing(&SITES, &image(Some(site.rva))), Some(site.what));
        }
        for site in FILTER_SITES {
            assert_eq!(differing(&FILTER_SITES, &image(Some(site.rva))), Some(site.what));
        }
    }

    #[test]
    fn without_the_switch_the_page_is_display_and_no_text_is_asked() {
        // (The tests' environment has no LARP_MENU_JOGO_TAB.)
        assert_eq!(kind(), None);
        assert_eq!(page(), DISPLAY);
        assert!(named().is_empty() && raw().is_empty());
        assert!(!names(GRAPHICS_NAME) && !names(NAME));
        // (Nothing installed: the tab would not be registered.)
        assert!(!something_on_it());
        assert_eq!(hidden(), 0);
    }
}
