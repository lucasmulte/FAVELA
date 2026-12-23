//! `LARP_MENU_JOGO_TEXT=1` (off unless given): texts of ours for the title's
//! own menus, in the layer's language. Step 3 of the plan
//! (`analise-cgbj\estado-sessoes\menu-jogo-0912.md`); the rows that use them
//! come after.
//!
//! The title finds a text by a key of 32 bits (its hash of a name) in a
//! table, through one function. A row of ours in its options menu names its
//! label, its description and its values by such keys, so the function is
//! wrapped: the title's own answer always stands; only where the title has
//! no text for a key (none, or the empty one) and the key is one of ours is
//! ours given. A key of ours can therefore never replace a text of the
//! title's, whatever the hash.
//!
//! The function is `lookup(table, key, empty_if_missing)` and gives UTF-8
//! ending in a zero. Its place and its first bytes are compared before
//! anything is written (build 1.0.2.1; facts from the notes of XLauncher V3,
//! GPL-3.0, no code of it); if they differ nothing is changed and the log
//! says so. Our texts are made before the hook goes in and live as long as
//! the process: the hook only looks one up, with no lock and no allocation.
//!
//! Not known from here: whether the title's fonts have every letter of the
//! layer's language (accents). `LARP_MENU_JOGO_ASCII=1` gives the texts with
//! their accents taken off, should they show as blanks (the Latin letters
//! of Portuguese, French, Spanish and German; any other letter outside
//! ASCII becomes `?`).
//!
//! The wrapper is at the function's entry, so every caller of the lookup
//! passes through it, not the text objects alone; it answers differently
//! only for a key of ours the title has no text for. (The copy of the
//! entry's instructions the wrapper returns through has no unwind data, as
//! the other detours of this tree: past them the title's own applies.)

use std::ffi::{CString, c_char};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Where the title's image is mapped by default (for the log's addresses).
const PREFERRED: usize = 0x1_4000_0000;

/// The title's lookup of a text by its key, and its first instructions
/// (five pushes and a `sub rsp`: whole, and none names an address).
const LOOKUP: usize = 0xb8_5cf0;
const LOOKUP_ENTRY: [u8; 11] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
/// The function that calls it for a text object: only compared, to know the
/// place is the one we think (its last jump goes to [`LOOKUP`]).
const CALLER: usize = 0xb8_5690;
const CALLER_BYTES: [u8; 28] = [
    0x8B, 0x91, 0x98, 0x01, 0x00, 0x00, 0x85, 0xD2, 0x74, 0x0F, 0x48, 0x81, 0xC1, 0xA0, 0x01, 0x00, 0x00, 0x41, 0xB0, 0x01, 0xE9, 0x47, 0x06, 0x00, 0x00,
    0x31, 0xC0, 0xC3,
];

type Lookup = unsafe extern "system" fn(table: *const u64, key: u32, empty_if_missing: u8) -> *const c_char;

/// The title's function as it was (0 until the hook is in).
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Our texts by key, in the keys' order; made once, before the hook.
static TEXTS: OnceLock<Vec<(u32, CString)>> = OnceLock::new();

/// Whether the lookup is wrapped (the rows of ours wait for it).
static WRAPPED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn wrapped() -> bool {
    WRAPPED.load(Ordering::Relaxed)
}

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    // (The rows of ours are nothing without their texts.)
    // (The exit's row is on unless `LARP_MENU_JOGO_SAIR=0`: so are the texts.)
    // (The pause list's "Sair do jogo", `crate::pause_sair`, names its label
    // by a key of ours, and watches the list's texts: on unless
    // `LARP_PAUSE_SAIR=0`.)
    // (Our tab's name, `super::tab`, is a text of ours too.)
    *ON.get_or_init(|| {
        std::env::var("LARP_MENU_JOGO_TEXT").is_ok_and(|v| v.trim() == "1")
            || super::rows::active()
            || super::lists::on()
            || super::tab::on()
            || crate::pause_sair::wants_texts()
            // (The spoken lines' subtitles, `crate::voz`: off unless asked for.)
            || crate::voz::ligada()
            // (The controls page's probe, `LARP_TELA_CONTROLE=sonda`.)
            || larp_game::prompts::sonda::on()
    })
}

fn ascii_only() -> bool {
    std::env::var("LARP_MENU_JOGO_ASCII").is_ok_and(|v| v.trim() == "1")
}

/// The key of a name of ours: the title's hash of it. Names of ours begin
/// with `favela_`, which no name of the title's does.
pub(super) fn key(name: &str) -> u32 {
    super::joaat(name)
}

/// `text` with the accents of the Latin letters taken off and anything else
/// outside ASCII made `?`.
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'ç' => 'c',
            'Ç' => 'C',
            'ñ' => 'n',
            'Ñ' => 'N',
            c if c.is_ascii() => c,
            _ => '?',
        })
        .collect()
}

/// The table of our texts from `named` (a name and its text): by key, in
/// the keys' order. A text with a zero in it is cut there; of two names of
/// one key the first stays (and the log says so).
fn table(named: &[(String, String)], ascii: bool) -> Vec<(u32, CString)> {
    let mut texts: Vec<(u32, CString)> = Vec::with_capacity(named.len());
    for (name, text) in named {
        let k = key(name);
        if texts.iter().any(|(have, _)| *have == k) {
            tracing::warn!("menu text: {name} has the key of another name of ours ({k:#010x}): left out");
            continue;
        }
        let text = if ascii { plain(text) } else { text.clone() };
        let bytes: Vec<u8> = text.bytes().take_while(|b| *b != 0).collect();
        // (No zero is left in it.)
        texts.push((k, CString::new(bytes).unwrap_or_default()));
    }
    texts.sort_by_key(|(k, _)| *k);
    texts
}

/// `texts` and those of `raw` (a key and its text), in the keys' order; a
/// key that is there already keeps its first text.
fn with_raw(mut texts: Vec<(u32, CString)>, raw: &[(u32, String)], ascii: bool) -> Vec<(u32, CString)> {
    for (k, text) in raw {
        if texts.iter().any(|(have, _)| have == k) {
            tracing::warn!("menu text: the key {k:#010x} is there already: left out");
            continue;
        }
        let text = if ascii { plain(text) } else { text.clone() };
        texts.push((*k, CString::new(text.bytes().take_while(|b| *b != 0).collect::<Vec<u8>>()).unwrap_or_default()));
    }
    texts.sort_by_key(|(k, _)| *k);
    texts
}

/// Our text of `key`, if we have one.
fn ours(texts: &[(u32, CString)], key: u32) -> Option<*const c_char> {
    texts.binary_search_by_key(&key, |(k, _)| *k).ok().map(|i| texts[i].1.as_ptr())
}

/// Whether the title's answer is no text: none, or the empty one.
///
/// # Safety
/// `found` is null or a text of the title's ending in a zero.
unsafe fn missing(found: *const c_char) -> bool {
    // SAFETY: the caller's.
    found.is_null() || unsafe { *found } == 0
}

/// In the stead of the title's lookup: its own answer, and ours where it
/// has none and the key is ours.
unsafe extern "system" fn lookup(table: *const u64, key: u32, empty_if_missing: u8) -> *const c_char {
    // SAFETY: the title's function as it was, with its own arguments; set
    // before the hook could be reached.
    let original: Lookup = unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Relaxed)) };
    // SAFETY: as the title called it.
    let found = unsafe { original(table, key, empty_if_missing) };
    // SAFETY: the title's answer.
    let title = !unsafe { missing(found) };
    if super::tab::names(key) {
        super::tab::name_asked(key, title);
    }
    if title {
        if larp_game::prompts::sonda::on() {
            // SAFETY: the title's text, ending in a zero (not empty).
            unsafe { larp_game::prompts::sonda::text(key, found) };
        }
        if crate::voz::ligada() {
            // SAFETY: the title's text, ending in a zero (not empty).
            unsafe { crate::voz::texto_visto(key, found.cast()) };
        }
        if crate::pause_sair::texts_watched() {
            // SAFETY: the title's text, ending in a zero (not empty).
            unsafe { crate::pause_sair::text_seen(table as usize, key, empty_if_missing, found.cast()) };
        }
        return found;
    }
    TEXTS.get().and_then(|texts| ours(texts, key)).unwrap_or(found)
}

/// The texts of the exit's row (the one row of ours that is no option of
/// the settings and has no line in the locales yet; the restart's are the
/// locales' `game_menu.restart.*`), in Portuguese (`pt`) or else in English.
fn own_rows(pt: bool) -> [(&'static str, &'static str); 2] {
    if pt {
        [
            ("favela_exit_label", "Sair do jogo"),
            (
                "favela_exit_about",
                "Ligue, desligue e ligue de novo em até 5 s para fechar o jogo com segurança (um salvamento em andamento termina antes). Ligar uma vez só não fecha. Salve antes no menu Jogo: o que o jogo não salvou se perde.",
            ),
        ]
    } else {
        [
            ("favela_exit_label", "Quit the game"),
            (
                "favela_exit_about",
                "Turn on, off and on again within 5 s to close the game safely (a save being written is finished first). Turning it on once does not close it. Save first in the Game menu: what the game has not saved is lost.",
            ),
        ]
    }
}

/// The names and texts of ours the title's menus are to find: for each
/// option of the settings its label, its description and each of its
/// choices as shown; the word for `default`; and the headings. In the
/// layer's language as it is now (a change of language shows at the next
/// start). Made once, before the title runs: nothing here follows the
/// run's state, so an option's default is the one word (what it stands for
/// changes while the title runs, and the F10 menu says it).
fn named() -> Vec<(String, String)> {
    let say = |key: &str| larp_core::i18n::text(key).to_owned();
    let mut named = vec![
        ("favela_section".to_owned(), say("game_menu.section")),
        ("favela_default".to_owned(), say("menu.value.default")),
        // (The one row that is no option of the settings.)
        ("favela_restart_label".to_owned(), say("game_menu.restart.label")),
        ("favela_restart_about".to_owned(), say("game_menu.restart.about")),
        // (The console's, for its On/Off row and its chooser: the graphics
        // preset follows it, and it takes hold at a restart.)
        (format!("favela_{}_label", super::rows::CONSOLE_NAME), say("game_menu.console.label")),
        (format!("favela_{}_about", super::rows::CONSOLE_NAME), say("game_menu.console.about")),
    ];
    // (The exit's row, which the locales have no line for yet.)
    named.extend(own_rows(larp_core::i18n::language().starts_with("pt")).iter().map(|(name, text)| ((*name).to_owned(), (*text).to_owned())));
    // (The pause list's entry of ours, `crate::pause_sair`.)
    named.push((crate::pause_sair::LABEL_NAME.to_owned(), larp_core::i18n::text("pause_exit.label").to_owned()));
    named.extend(super::tab::named());
    for row in crate::settings::rows() {
        // FAVELA (13/12): an option that takes hold at the next start says so
        // in its label (by what the option is, not by this moment: these texts
        // are made before the title runs); the row "Reiniciar o jogo agora"
        // of ours restarts with every such change at once.
        let label = if needs_restart(row.key) { format!("{} ({})", row.label, say("menu.when.start")) } else { row.label };
        named.push((format!("favela_{}_label", row.key), label));
        named.push((format!("favela_{}_about", row.key), row.about));
        for (i, choice) in row.choices.into_iter().enumerate() {
            named.push((format!("favela_{}_choice_{i}", row.key), choice));
        }
    }
    named
}

/// FAVELA (13/12): whether option `key` takes hold only at the next start
/// (`docs/f10-inventario.md`, "reinício"; with a switch of
/// `crate::settings::LIVE_SWITCHES` on, not).
fn needs_restart(key: &str) -> bool {
    crate::settings::at_start(key)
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

/// Which of the two places differs from build 1.0.2.1, by `read` (an RVA and
/// how many bytes; `None` if not in the image).
fn differing(read: &dyn Fn(usize, usize) -> Option<Vec<u8>>) -> Option<&'static str> {
    if read(CALLER, CALLER_BYTES.len()).as_deref() != Some(&CALLER_BYTES[..]) {
        return Some("the text objects' lookup");
    }
    if read(LOOKUP, LOOKUP_ENTRY.len()).as_deref() != Some(&LOOKUP_ENTRY[..]) {
        return Some("the lookup of a text by its key");
    }
    None
}

/// Wraps the title's lookup of texts, if the switch is given and the image
/// is build 1.0.2.1 at the two places; else changes nothing.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(base: usize) {
    if !on() {
        return;
    }
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n).is_some_and(|end| end <= size).then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some(what) = differing(&read) {
        tracing::warn!("menu text: {what} differs (another build?): the title's texts are left as they are");
        return;
    }
    let texts = TEXTS.get_or_init(|| {
        // (The choosers' texts: their choices by key, the rest by name.)
        let (mut raw, more) = super::lists::texts();
        raw.extend(super::tab::raw());
        let mut names = named();
        names.extend(more);
        with_raw(table(&names, ascii_only()), &raw, ascii_only())
    });
    // SAFETY: the caller's promise; the entry's bytes are whole instructions
    // (five pushes and a `sub rsp, 20h`) that name no address and that no
    // branch targets, compared again by `detour`; `lookup` has the
    // function's signature and lives as long as the process.
    match unsafe { larp_loader::detour(base + LOOKUP, &LOOKUP_ENTRY, &[], lookup as *const () as usize, &ORIGINAL) } {
        Ok(()) => {
            WRAPPED.store(true, Ordering::Relaxed);
            tracing::info!(
            at = format_args!("{:#x}", PREFERRED + LOOKUP),
            texts = texts.len(),
            "menu text: the title's lookup of texts answers for keys of ours where the title has no text (LARP_MENU_JOGO_TEXT=1)"
            );
        }
        Err(e) => tracing::warn!(error = %e, "menu text: the lookup was not wrapped: the title's texts are left as they are"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    fn pair(name: &str, text: &str) -> (String, String) {
        (name.to_owned(), text.to_owned())
    }

    fn text_of(texts: &[(u32, CString)], name: &str) -> Option<String> {
        // SAFETY: a text of the table, ending in a zero, alive with it.
        ours(texts, key(name)).map(|p| unsafe { CStr::from_ptr(p) }.to_str().expect("UTF-8").to_owned())
    }

    #[test]
    fn the_options_that_wait_for_a_restart_say_so() {
        assert!(super::needs_restart("console") && super::needs_restart("host_rt") && super::needs_restart("resolution"));
        assert!(!super::needs_restart("upscaler_mode") && !super::needs_restart("lod_scale") && !super::needs_restart("no such key"));
    }

    #[test]
    fn a_text_of_ours_is_found_by_its_name_s_key_and_no_other() {
        let texts = table(&[pair("favela_fps_counter_label", "Contador de FPS"), pair("favela_section", "Motor FAVELA"), pair("favela_x_about", "Não é ação")], false);
        assert_eq!(text_of(&texts, "favela_fps_counter_label").as_deref(), Some("Contador de FPS"));
        assert_eq!(text_of(&texts, "favela_section").as_deref(), Some("Motor FAVELA"));
        assert_eq!(text_of(&texts, "favela_x_about").as_deref(), Some("Não é ação"), "UTF-8 as it is");
        assert_eq!(text_of(&texts, "favela_other"), None);
        assert_eq!(ours(&texts, 0), None);
        assert!(texts.windows(2).all(|w| w[0].0 < w[1].0), "in the keys' order");
    }

    #[test]
    fn accents_come_off_when_asked_and_a_zero_ends_a_text() {
        let texts = table(&[pair("favela_a", "Geração de quadros: É ótimo — ação"), pair("favela_b", "cut\0here")], true);
        assert_eq!(text_of(&texts, "favela_a").as_deref(), Some("Geracao de quadros: E otimo ? acao"));
        assert_eq!(text_of(&texts, "favela_b").as_deref(), Some("cut"));
        assert_eq!(plain("São Paulo"), "Sao Paulo");
    }

    #[test]
    fn the_title_s_answer_stands_unless_it_is_none_or_empty() {
        let (text, empty) = (c"Display", c"");
        // SAFETY: texts ending in a zero, or null.
        unsafe {
            assert!(!missing(text.as_ptr()));
            assert!(missing(empty.as_ptr()));
            assert!(missing(std::ptr::null()));
        }
    }

    #[test]
    fn the_two_places_of_the_expected_build_are_taken_and_a_byte_off_is_refused() {
        let read = |caller: Vec<u8>, entry: Vec<u8>| {
            move |rva: usize, n: usize| -> Option<Vec<u8>> {
                let bytes = if rva == CALLER { &caller } else if rva == LOOKUP { &entry } else { return None };
                bytes.get(..n).map(<[u8]>::to_vec)
            }
        };
        assert_eq!(differing(&read(CALLER_BYTES.to_vec(), LOOKUP_ENTRY.to_vec())), None);
        let mut caller = CALLER_BYTES.to_vec();
        caller[27] ^= 1;
        assert_eq!(differing(&read(caller, LOOKUP_ENTRY.to_vec())), Some("the text objects' lookup"));
        let mut entry = LOOKUP_ENTRY.to_vec();
        entry[0] ^= 1;
        assert_eq!(differing(&read(CALLER_BYTES.to_vec(), entry)), Some("the lookup of a text by its key"));
        assert_eq!(differing(&read(CALLER_BYTES.to_vec(), LOOKUP_ENTRY[..5].to_vec())), Some("the lookup of a text by its key"), "cut short");
    }

    #[test]
    fn the_caller_s_last_jump_goes_to_the_lookup_and_the_bytes_are_the_probe_s() {
        // `jmp rel32` at +20 of the caller.
        assert_eq!(CALLER_BYTES[20], 0xE9);
        let rel = i32::from_le_bytes([CALLER_BYTES[21], CALLER_BYTES[22], CALLER_BYTES[23], CALLER_BYTES[24]]);
        assert_eq!((CALLER + 25).wrapping_add_signed(rel as isize), LOOKUP);
        // The same bytes the probe compares.
        let probe = |name: &str| super::super::probe_table::ITEMS.iter().find(|i| i.name == name).expect("in the probe's table");
        assert!(matches!(probe("text_lookup_prologue").kind, crate::menu_jogo::probe::Kind::Code(bytes) if bytes == LOOKUP_ENTRY));
        assert!(matches!(probe("uitext_get_localized_text").kind, crate::menu_jogo::probe::Kind::Code(bytes) if bytes == CALLER_BYTES));
        assert_eq!(probe("text_lookup_prologue").rva, LOOKUP);
    }

    #[test]
    fn texts_by_key_join_the_named_ones_in_order() {
        let texts = with_raw(table(&[pair("favela_a", "one")], false), &[(0x7FA5_0001, "Qualidade".to_owned()), (0x7FA5_0000, "Nativo".to_owned()), (key("favela_a"), "other".to_owned())], true);
        assert_eq!(texts.len(), 3);
        assert!(texts.windows(2).all(|w| w[0].0 < w[1].0));
        // SAFETY: texts of the table.
        let of = |k: u32| ours(&texts, k).map(|p| unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_owned());
        assert_eq!(of(0x7FA5_0000).as_deref(), Some("Nativo"));
        assert_eq!(of(0x7FA5_0001).as_deref(), Some("Qualidade"));
        assert_eq!(of(key("favela_a")).as_deref(), Some("one"), "the first stays");
    }

    #[test]
    fn the_exit_row_has_its_words_in_both_languages_and_its_keys_are_free() {
        for pt in [true, false] {
            let rows = own_rows(pt);
            let named: Vec<(String, String)> = rows.iter().map(|(n, t)| pair(n, t)).collect();
            let texts = table(&named, false);
            assert_eq!(texts.len(), rows.len(), "no two names of one key");
            for name in ["favela_exit_label", "favela_exit_about"] {
                assert!(text_of(&texts, name).is_some_and(|t| !t.is_empty()), "{name}");
            }
        }
        assert_eq!(text_of(&table(&own_rows(true).map(|(n, t)| pair(n, t)), false), "favela_exit_label").as_deref(), Some("Sair do jogo"));
        assert_eq!(text_of(&table(&own_rows(true).map(|(n, t)| pair(n, t)), true), "favela_exit_about").map(|t| t.is_ascii()), Some(true));
        // The exit's text gives the rows' window as it is.
        let window = format!("{} s", super::super::rows::EXIT_WINDOW_MS / 1000);
        for pt in [true, false] {
            let about = own_rows(pt).iter().find(|(n, _)| *n == "favela_exit_about").map(|(_, t)| *t).unwrap_or_default();
            assert!(about.contains(&window), "{about}");
        }
    }

    #[test]
    fn two_names_of_one_key_keep_the_first() {
        let texts = table(&[pair("favela_same", "one"), pair("favela_same", "two")], false);
        assert_eq!(texts.len(), 1);
        assert_eq!(text_of(&texts, "favela_same").as_deref(), Some("one"));
    }
}
