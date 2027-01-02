//! Whether a mod has to do with the engine's code for its jobs and its lock, which [`super::JOB_HOOKS`] change too. Only then those are left out.
//!
//! Ours go in after the mods have loaded, and most mods never look at that code. One that does shows it in one of two ways:
//! - it has changed the code while it loaded: [`Before`] compares the program with what it was;
//! - it will look for it later, from a thread of its own: then its file holds an address of that code, or the bytes it knows it by ([`touches`]).
//!
//! VISE loads its plugins later, but where they lie is known, so they and its own files are looked through too ([`Before::vise`]).
//!
//! Where neither can be told (a file that cannot be read or that unpacks itself, a host that loads further plugins, a client of ViceHook's that loads only
//! once ours are in) the answer is yes, as it was for every mod before. It is a heuristic: a mod that makes up an address as it runs is not seen.
//! `LARP_MODS_KEEP_JOB_HOOKS=0` is for that one.

use std::path::{Path, PathBuf};

/// Where the game's program wants to be mapped; mods made from a disassembly have such addresses.
const IMAGE_BASE: u64 = 0x1_4000_0000;

/// Bitmask over [`super::JOB_HOOKS`] identifying which CPU job hooks own or depend on a clash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct HookMask(u16);

impl HookMask {
    pub(super) const NONE: Self = Self(0);
    pub(super) const JOB_FUTEX: Self = Self(1 << 0);
    pub(super) const PC_JOB_LOOK: Self = Self(1 << 1);
    pub(super) const TTAS_SPINFIX: Self = Self(1 << 2);
    pub(super) const JOIN_WAKE: Self = Self(1 << 3);
    pub(super) const JOINWAKE_5DF640: Self = Self(1 << 4);
    pub(super) const SYSDEP_LINKED_RECHECK: Self = Self(1 << 5);
    // FAVELA's own.
    pub(super) const QUEUE_PUT_YIELD: Self = Self(1 << 6);
    pub(super) const SOONER_WAITS: Self = Self(1 << 7);
    pub(super) const SOONER_STAGES: Self = Self(1 << 8);
    pub(super) const JOB_SHARE: Self = Self(1 << 9);
    pub(super) const ALL: Self = Self((1 << 10) - 1);

    pub(super) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(super) const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub(super) fn contains_name(self, name: &str) -> bool {
        let bit = match name {
            "LARP_JOB_FUTEX" => Self::JOB_FUTEX,
            "LARP_PC_JOB_LOOK" => Self::PC_JOB_LOOK,
            "LARP_TTAS_SPINFIX" => Self::TTAS_SPINFIX,
            "LARP_JOIN_WAKE" => Self::JOIN_WAKE,
            "LARP_JOINWAKE_5DF640" => Self::JOINWAKE_5DF640,
            "LARP_SYSDEP_LINKED_RECHECK" => Self::SYSDEP_LINKED_RECHECK,
            "LARP_PC_QUEUE_PUT_YIELD" => Self::QUEUE_PUT_YIELD,
            "LARP_PC_SOONER_WAITS" => Self::SOONER_WAITS,
            "LARP_PC_SOONER_STAGES" => Self::SOONER_STAGES,
            "LARP_PC_JOB_SHARE" => Self::JOB_SHARE,
            _ => return false,
        };
        self.contains(bit)
    }

    #[cfg(test)]
    pub(super) const fn from_bit(index: usize) -> Self {
        Self(1u16 << index)
    }

    #[cfg(test)]
    pub(super) const fn bits(self) -> u16 {
        self.0
    }
}

/// One detected clash between loaded mods and the engine's CPU job hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Clash {
    pub(super) why: String,
    /// Hooks that must be disabled for this clash (`HookMask::ALL` for any opaque or unknown clash).
    pub(super) hooks: HookMask,
}

impl Clash {
    pub(super) fn blanket(why: impl Into<String>) -> Self {
        Self { why: why.into(), hooks: HookMask::ALL }
    }

    pub(super) fn scoped(why: impl Into<String>, hooks: HookMask) -> Self {
        Self { why: why.into(), hooks }
    }
}

/// A piece of the engine's code that ours change or call.
struct Place {
    rva: usize,
    len: usize,
    /// Its first bytes are like no other function's: whoever has them means this one.
    known_by: bool,
    /// Exact subset of [`super::JOB_HOOKS`] that patch, verify, or depend on this site.
    hooks: HookMask,
}

const fn place(rva: usize, len: usize, known_by: bool, hooks: HookMask) -> Place {
    Place { rva, len, known_by, hooks }
}

const FUTEX_HOOKS: HookMask = HookMask::JOB_FUTEX.union(HookMask::SYSDEP_LINKED_RECHECK);
const JOIN_HOOKS: HookMask = HookMask::JOIN_WAKE.union(HookMask::JOINWAKE_5DF640);

/// Those of `engine/{futex,jobs,joinwake,spins,queue_put,job_share}.rs`, and of `favela-sooner` those about jobs, each mapped to its exact owning hooks.
const PLACES: [Place; 26] = [
    // The engine's lock (`spins.rs::critical_lock`). (It begins like many functions.)
    place(0x4B40, 12, false, HookMask::TTAS_SPINFIX),
    // The wait for an event (`futex.rs`, `jobs.rs::SLEEPS.to`, `joinwake.rs::install_desc_wait`), and the wait for a descriptor.
    place(0x17_84D0, 12, false, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK).union(HookMask::JOINWAKE_5DF640)),
    place(0x5D_F600, 81, true, HookMask::JOINWAKE_5DF640),
    // A worker asks for a job (`jobs.rs::ASKS`), and sleeps (`futex.rs::SYSDEP_WAIT`, containing `jobs.rs::SLEEPS`).
    place(0x221_C25C, 5, false, HookMask::PC_JOB_LOOK),
    place(0x221_C3B9, 9, false, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK)),
    // The pools end (`jobs.rs::SHUTDOWN`, tearing down worker events and `pool.runs`).
    place(0x221_C3F0, 14, false, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK)),
    // The pools and their queues.
    place(0x4D9_D9F0, 33, true, HookMask::PC_JOB_LOOK.union(JOIN_HOOKS)),
    place(0x4D9_DA50, 11, false, JOIN_HOOKS),
    place(0x4D9_DA60, 15, true, HookMask::TTAS_SPINFIX.union(JOIN_HOOKS)),
    place(0x4DA_4200, 60, true, JOIN_HOOKS),
    place(0x4DA_4240, 150, true, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK).union(JOIN_HOOKS)),
    place(0x582_CAB0, 21, true, JOIN_HOOKS),
    // The wait for a graph of jobs (`joinwake.rs::WAIT_RESET`, `WAIT_END`).
    place(0x509_8940, 5, false, JOIN_HOOKS),
    place(0x509_8990, 9, false, JOIN_HOOKS),
    // (Calls in the above, by which a mod may name them.)
    place(0x5D_F640, 5, false, HookMask::JOINWAKE_5DF640),
    place(0x4DA_42B1, 5, false, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK).union(JOIN_HOOKS)),
    // Putting into a queue, and the wait for the one ahead there.
    place(0x24_25D0, 10, false, HookMask::QUEUE_PUT_YIELD),
    place(0x24_26C3, 10, false, HookMask::QUEUE_PUT_YIELD),
    // A job is done: what waited for it, and the stages with their list.
    place(0x4E5_3AD0, 5, false, HookMask::SOONER_WAITS),
    place(0x4E7_EEA0, 5, false, HookMask::SOONER_STAGES),
    place(0x4E7_F170, 5, false, HookMask::SOONER_STAGES),
    // What a job is worth.
    place(0x4DA_4155, 5, false, HookMask::JOB_SHARE),
    place(0x50F_6BDD, 5, false, HookMask::JOB_SHARE),
    place(0x527_192B, 5, false, HookMask::JOB_SHARE),
    place(0x221_C28E, 5, false, HookMask::JOB_SHARE),
    place(0x221_C2D2, 5, false, HookMask::JOB_SHARE),
];

/// So many of a place's first bytes tell it from every other.
const KNOWN: usize = 16;
/// The same written out as text; a pattern there often has gaps further on.
const KNOWN_AS_TEXT: usize = 12;
/// An address below this, without the base, is a number like any other.
const TELLING_RVA: usize = 0x100_0000;
/// Larger than any mod's own code: not read.
const TOO_LARGE: u64 = 256 << 20;

/// The program's [`PLACES`] as they were before any mod.
pub(super) struct Before {
    base: usize,
    code: Vec<Vec<u8>>,
}

impl Before {
    /// `None`: there is no such program at `base`.
    pub(super) fn read(base: usize) -> Option<Self> {
        let end = PLACES.iter().map(|place| place.rva + place.len).max()?;
        if base == 0 || super::mapped_image_size(base).is_none_or(|size| size < end as u64) {
            return None;
        }
        Some(Self { base, code: read(base) })
    }

    #[cfg(test)]
    pub(super) fn for_test() -> Self {
        Self { base: 0, code: tests::code() }
    }

    /// Every place that is not as it was.
    pub(super) fn changed(&self) -> Vec<Clash> {
        if self.base == 0 {
            return Vec::new();
        }
        changed_clashes(&self.code, &read(self.base))
    }

    /// Why ours have to go for VISE, whose files lie in `dirs`, and for what it loads; empty: they need not.
    pub(super) fn vise(&self, dirs: &[PathBuf]) -> Vec<Clash> {
        if !dirs.iter().any(|dir| dir.join("vise_core.dll").is_file()) {
            return vec![Clash::blanket("VISE loads plugins of its own, and its files were not found")];
        }
        let mut why = Vec::new();
        let mut files = Vec::new();
        for dir in dirs {
            if !plugins_are_beside(&dir.join("vise.ini")) {
                why.push(Clash::blanket("VISE loads plugins from another folder"));
            }
            files.extend(libraries(dir, 0, &mut why).into_iter().filter(|path| vises_own(path)));
            files.extend(libraries(&dir.join("plugins"), PLUGIN_FOLDERS, &mut why));
        }
        why.extend(files.iter().filter_map(|path| self.look(path)));
        why
    }

    /// Why ours have to go for the mod at `path`; `None`: it has nothing to do with them.
    pub(super) fn clash(&self, path: &Path) -> Option<Clash> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if super::ASI_HOSTS.iter().any(|host| name.eq_ignore_ascii_case(host)) {
            return Some(Clash::blanket(format!("{name} loads plugins of its own")));
        }
        if super::vicehook::legacy_scanner(path) {
            return Some(Clash::blanket(format!("{name} loads what is in the mods folder itself")));
        }
        if name.eq_ignore_ascii_case("sixm_host.dll") && path.with_file_name("sixm-mods").exists() {
            return Some(Clash::blanket(format!("{name} loads what is in sixm-mods")));
        }
        self.look(path)
    }

    /// As [`Self::clash`], by what is in the file alone.
    fn look(&self, path: &Path) -> Option<Clash> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = match std::fs::metadata(path) {
            Ok(data) if data.len() > TOO_LARGE => return Some(Clash::blanket(format!("{name} is too large to look through"))),
            Ok(_) => std::fs::read(path),
            Err(why) => Err(why),
        };
        match file {
            Ok(file) => touches(&file, &self.code).map(|clash| Clash { why: format!("{name} {}", clash.why), hooks: clash.hooks }),
            Err(why) => Some(Clash::blanket(format!("{name} could not be read ({why})"))),
        }
    }
}

/// The DLL that Windows loads for the game and that starts VISE.
pub(super) const VISE_PROXY: &str = "xinput1_4.dll";
/// A plugin may bring libraries along, in folders of its own: so deep they are looked for.
const PLUGIN_FOLDERS: usize = 8;

/// Whether every [`VISE_PROXY`] in `dirs` is VISE's, and there is one.
pub(super) fn vise_starts_from(dirs: &[PathBuf]) -> bool {
    let mut proxies = dirs.iter().map(|dir| dir.join(VISE_PROXY)).filter(|path| path.is_file()).peekable();
    proxies.peek().is_some()
        && proxies.all(|path| {
            std::fs::metadata(&path).is_ok_and(|data| data.len() <= TOO_LARGE)
                && std::fs::read(&path).is_ok_and(|file| memchr::memmem::find(&file, b"vise_core_bootstrap\0").is_some())
        })
}

/// Whether `path` is a library that comes with VISE and lies beside its core.
fn vises_own(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    ["vise_core.dll", "vicehook.dll", VISE_PROXY].contains(&name.as_str()) || (name.starts_with("vise_") && name.ends_with("_hook.dll"))
}

/// Whether VISE with these settings loads its plugins from `plugins` beside it, as it does without any.
fn plugins_are_beside(settings: &Path) -> bool {
    let text = match std::fs::read(settings) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(why) => return why.kind() == std::io::ErrorKind::NotFound,
    };
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim().eq_ignore_ascii_case("plugins_dir"))
        .all(|(_, dir)| dir.trim().trim_matches(['"', '\'']).trim_end_matches(['/', '\\']).eq_ignore_ascii_case("plugins"))
}

/// The DLLs and ASIs in `dir` and so many `folders` deep in it, but for disabled ones. What cannot be listed is added to `why`.
fn libraries(dir: &Path, folders: usize, why: &mut Vec<Clash>) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir).and_then(Iterator::collect::<Result<Vec<_>, _>>) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                why.push(Clash::blanket(format!("{} could not be listed ({error})", dir.display())));
            }
            return Vec::new();
        }
    };
    let mut found = Vec::new();
    for path in entries.into_iter().map(|entry| entry.path()) {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| larp_modman::is_disabled_dir(&name.to_string_lossy())) {
                continue;
            }
            if folders > 1 {
                found.extend(libraries(&path, folders - 1, why));
            } else if folders == 1 {
                why.push(Clash::blanket(format!("{} is too deep to look through", path.display())));
            }
        } else if super::has_ext(&path, "dll") || super::has_ext(&path, "asi") {
            found.push(path);
        }
    }
    found
}

fn read(base: usize) -> Vec<Vec<u8>> {
    // SAFETY: inside the mapped program's code, as `Before::read` has checked.
    PLACES.iter().map(|place| unsafe { std::slice::from_raw_parts((base + place.rva) as *const u8, place.len) }.to_vec()).collect()
}

fn changed_places(before: &[Vec<u8>], now: &[Vec<u8>]) -> Vec<usize> {
    PLACES
        .iter()
        .enumerate()
        .zip(before.iter().zip(now))
        .filter(|(_, (before, now))| before != now)
        .map(|((idx, _), _)| idx)
        .collect()
}

pub(super) fn changed_clashes(before: &[Vec<u8>], now: &[Vec<u8>]) -> Vec<Clash> {
    changed_places(before, now)
        .into_iter()
        .map(|idx| {
            let place = &PLACES[idx];
            Clash::scoped(format!("the engine's code for its jobs was changed (+{:#x})", place.rva), place.hooks)
        })
        .collect()
}

/// What in the DLL `file` has to do with the [`PLACES`], whose bytes are `code`.
fn touches(file: &[u8], code: &[Vec<u8>]) -> Option<Clash> {
    match unpacks_itself(file) {
        None => return Some(Clash::blanket("is no DLL that can be looked through")),
        Some(true) => return Some(Clash::blanket("unpacks itself, so nobody can tell what it changes")),
        Some(false) => {}
    }
    let mut wanted: Vec<(Vec<u8>, usize)> = Vec::new();
    for (idx, (place, code)) in PLACES.iter().zip(code).enumerate() {
        wanted.push(((IMAGE_BASE + place.rva as u64).to_le_bytes().to_vec(), idx));
        if place.rva >= TELLING_RVA {
            wanted.push(((place.rva as u32).to_le_bytes().to_vec(), idx));
        }
        if place.known_by {
            wanted.push((code[..KNOWN.min(code.len())].to_vec(), idx));
            let text = |upper: bool| {
                let bytes: Vec<String> = code[..KNOWN_AS_TEXT].iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect();
                bytes.join(" ").into_bytes()
            };
            wanted.extend([(text(true), idx), (text(false), idx)]);
        }
    }
    let matched = find_all(file, &wanted);
    if matched.is_empty() {
        return None;
    }
    let mut hooks = HookMask::NONE;
    let mut rvas = Vec::with_capacity(matched.len());
    for idx in matched {
        let place = &PLACES[idx];
        hooks = hooks.union(place.hooks);
        rvas.push(format!("+{:#x}", place.rva));
    }
    Some(Clash::scoped(format!("knows the engine's code for its jobs ({})", rvas.join(", ")), hooks))
}

/// Every distinct [`PLACES`] index whose pattern in `wanted` (two bytes or more each) appears in `data`, in one pass.
fn find_all(data: &[u8], wanted: &[(Vec<u8>, usize)]) -> Vec<usize> {
    let mut begins = vec![false; 1 << 16];
    let mut all_mask = 0u32;
    for (bytes, idx) in wanted {
        debug_assert!(bytes.len() >= 2);
        debug_assert!(*idx < 32);
        begins[usize::from(u16::from_le_bytes([bytes[0], bytes[1]]))] = true;
        all_mask |= 1u32 << *idx;
    }
    let mut found = 0u32;
    for (at, two) in data.windows(2).enumerate() {
        if !begins[usize::from(u16::from_le_bytes([two[0], two[1]]))] {
            continue;
        }
        let rest = &data[at..];
        for (bytes, idx) in wanted {
            let bit = 1u32 << *idx;
            if found & bit == 0 && rest.starts_with(bytes) {
                found |= bit;
                if found == all_mask {
                    return (0..32).filter(|&i| found & (1u32 << i) != 0).collect();
                }
            }
        }
    }
    (0..32).filter(|&i| found & (1u32 << i) != 0).collect()
}

/// Whether the code of the DLL `file` is made only as it runs: a section to be run that is empty in the file, or that may be written.
/// `None`: it is no DLL.
fn unpacks_itself(file: &[u8]) -> Option<bool> {
    const RUN: u32 = 0x2000_0000;
    const WRITE: u32 = 0x8000_0000;
    let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let half = |at: usize| Some(usize::from(u16::from_le_bytes(file.get(at..at.checked_add(2)?)?.try_into().ok()?)));
    let header = word(0x3C)? as usize;
    if !file.starts_with(b"MZ") || file.get(header..header.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let first = header + 24 + half(header + 20)?;
    for section in 0..half(header + 6)? {
        let at = first + section * 40;
        let (size, in_file, flags) = (word(at + 8)?, word(at + 16)?, word(at + 36)?);
        if flags & RUN != 0 && (flags & WRITE != 0 || (size != 0 && in_file == 0)) {
            return Some(true);
        }
    }
    Some(false)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A DLL with one section of these flags, `text` in it.
    pub(in crate::mods) fn dll(flags: u32, in_file: u32, text: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 0x200];
        file[..2].copy_from_slice(b"MZ");
        file[0x3C] = 0x80;
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        file[0x86] = 1;
        file[0x94] = 0xF0;
        let section = 0x80 + 24 + 0xF0;
        file[section + 8..section + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        file[section + 16..section + 20].copy_from_slice(&in_file.to_le_bytes());
        file[section + 36..section + 40].copy_from_slice(&flags.to_le_bytes());
        file.extend(text);
        file
    }

    pub(in crate::mods) const CODE: u32 = 0x6000_0020;
    pub(in crate::mods) const TEST_IMAGE_BASE: u64 = IMAGE_BASE;

    /// Bytes for each place, no two alike.
    pub(in crate::mods) fn code() -> Vec<Vec<u8>> {
        PLACES.iter().enumerate().map(|(n, place)| (0..place.len).map(|i| (0x41 + n * 7 + i * 13) as u8).collect()).collect()
    }

    pub(in crate::mods) fn place_rvas() -> Vec<usize> {
        PLACES.iter().map(|place| place.rva).collect()
    }

    fn in_a_mod(text: &[u8]) -> Option<Clash> {
        touches(&dll(CODE, 0x200, text), &code())
    }

    #[test]
    fn a_mod_that_knows_nothing_of_the_jobs_is_harmless() {
        assert_eq!(in_a_mod(b"a phone, its pictures and GetModuleHandleW"), None);
        // An address of something else, and small numbers that only look like one of ours.
        assert_eq!(in_a_mod(&(IMAGE_BASE + 0x1A3_0100).to_le_bytes()), None);
        assert_eq!(in_a_mod(&0x4B40u32.to_le_bytes()), None);
        // The lock begins as many functions do.
        assert_eq!(in_a_mod(&code()[0]), None);
    }

    #[test]
    fn a_mod_that_names_the_jobs_code_is_told() {
        let code = code();
        for (place, code) in PLACES.iter().zip(&code) {
            let said = format!("{:#x}", place.rva);
            let by_address = in_a_mod(&(IMAGE_BASE + place.rva as u64).to_le_bytes()).unwrap();
            assert!(by_address.why.contains(&said), "{}", by_address.why);
            assert_eq!(by_address.hooks, place.hooks, "{said}");
            if place.rva >= TELLING_RVA {
                let by_rva = in_a_mod(&(place.rva as u32).to_le_bytes()).unwrap();
                assert_eq!(by_rva.hooks, place.hooks, "{said}");
            }
            if place.known_by {
                let by_bytes = in_a_mod(&code[..KNOWN.min(code.len())]).unwrap();
                assert_eq!(by_bytes.hooks, place.hooks, "{said}");
                let text: Vec<String> = code.iter().take(KNOWN_AS_TEXT).map(|b| format!("{b:02X}")).collect();
                let text = format!("{} ? ? E8", text.join(" "));
                let upper = in_a_mod(text.as_bytes()).unwrap();
                let lower = in_a_mod(text.to_lowercase().as_bytes()).unwrap();
                assert_eq!(upper.hooks, place.hooks, "{said}");
                assert_eq!(lower.hooks, place.hooks, "{said}");
            }
        }
    }

    #[test]
    fn touches_finds_all_matched_places_and_unions_their_hooks() {
        // Two sites with disjoint masks: lock (0x4B40 -> TTAS_SPINFIX) and ASKS (0x221_C25C -> PC_JOB_LOOK) and SIGNAL_PENDING (0x4DA_4200 -> JOIN_HOOKS).
        let mut payload = Vec::new();
        payload.extend_from_slice(&(IMAGE_BASE + 0x4B40).to_le_bytes());
        payload.extend_from_slice(b"----");
        payload.extend_from_slice(&0x221_C25Cu32.to_le_bytes());
        payload.extend_from_slice(b"----");
        payload.extend_from_slice(&0x4DA_4200u32.to_le_bytes());
        let clash = in_a_mod(&payload).unwrap();
        assert!(clash.why.contains("+0x4b40") && clash.why.contains("+0x221c25c") && clash.why.contains("+0x4da4200"), "{}", clash.why);
        assert_eq!(clash.hooks, HookMask::TTAS_SPINFIX.union(HookMask::PC_JOB_LOOK).union(JOIN_HOOKS));

        // Two sites in reverse order (+0x5098940 and +0x4da4200): both RVAs reported.
        let mut pair = Vec::new();
        pair.extend_from_slice(&0x509_8940u32.to_le_bytes());
        pair.extend_from_slice(b"....");
        pair.extend_from_slice(&0x4DA_4200u32.to_le_bytes());
        let clash = in_a_mod(&pair).unwrap();
        assert!(clash.why.contains("+0x4da4200") && clash.why.contains("+0x5098940"), "{}", clash.why);
        assert_eq!(clash.hooks, JOIN_HOOKS);

        // Every single place in one DLL: all 16 RVAs found, union covers all 6 hooks.
        let mut all = Vec::new();
        for place in &PLACES {
            all.extend_from_slice(&(IMAGE_BASE + place.rva as u64).to_le_bytes());
        }
        let clash = in_a_mod(&all).unwrap();
        for place in &PLACES {
            assert!(clash.why.contains(&format!("+{:#x}", place.rva)), "missing +{:#x} in {}", place.rva, clash.why);
        }
        assert_eq!(clash.hooks, HookMask::ALL);
    }

    #[test]
    fn what_cannot_be_looked_through_counts_as_a_blanket_clash() {
        for opaque in [
            touches(b"", &code()).unwrap(),
            touches(b"MZ, but no program", &code()).unwrap(),
            touches(&dll(CODE, 0, b""), &code()).unwrap(),
            touches(&dll(CODE | 0x8000_0000, 0x200, b""), &code()).unwrap(),
        ] {
            assert_eq!(opaque.hooks, HookMask::ALL, "{}", opaque.why);
        }
        assert!(touches(&dll(CODE, 0, b""), &code()).unwrap().why.contains("unpacks"));
        assert!(touches(&dll(CODE | 0x8000_0000, 0x200, b""), &code()).unwrap().why.contains("unpacks"));
        // Data may be empty in the file and written.
        assert_eq!(touches(&dll(0xC000_0080, 0, b""), &code()), None);
    }

    #[test]
    fn the_files_of_mods_are_read() {
        let folder = std::env::temp_dir().join(format!("tequila-job-code-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let clash = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            before.clash(&path)
        };
        let phone = clash("phonemod-v5.2.1.dll", &dll(CODE, 0x200, b"phone"));
        let jobs = clash("jobs.asi", &dll(CODE, 0x200, &0x4DA_4240u32.to_le_bytes()));
        let host = clash("ViceHook.dll", &dll(CODE, 0x200, b"plugins"));
        let gone = before.clash(&folder.join("gone.dll"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(phone, None);
        let jobs = jobs.unwrap();
        assert!(jobs.why.starts_with("jobs.asi knows"));
        assert_eq!(jobs.hooks, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK).union(JOIN_HOOKS));
        let host = host.unwrap();
        assert!(host.why.contains("plugins") && host.hooks == HookMask::ALL);
        let gone = gone.unwrap();
        assert!(gone.why.contains("could not be read") && gone.hooks == HookMask::ALL);
    }

    #[test]
    fn what_loads_others_is_a_clash_and_an_input_mod_is_none() {
        let folder = std::env::temp_dir().join(format!("tequila-job-hosts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let clash = |name: &str, text: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, dll(CODE, 0x200, text)).unwrap();
            before.clash(&path)
        };
        let wide: Vec<u8> = "LARP_MODS_DISABLE".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let scanner = [&wide[..], b"\0FindFirstFileW\0LoadLibraryW\0"].concat();
        let (scans, renamed) = (clash("xinput1_4.dll", &scanner), clash("other.dll", &scanner));
        let (pad, controls) = (clash("XInput1_4.dll", b"XInputGetState"), clash("PC Controls.asi", b"GetRawInputData\0LoadLibraryW\0"));
        let alone = clash("sixm_host.dll", b"host");
        std::fs::create_dir(folder.join("sixm-mods")).unwrap();
        let with_mods = clash("sixm_host.dll", b"host");
        std::fs::remove_dir_all(&folder).unwrap();
        let scans = scans.unwrap();
        assert!(scans.why.contains("mods folder") && scans.hooks == HookMask::ALL);
        assert_eq!([renamed, pad, controls, alone], [None, None, None, None]);
        let with_mods = with_mods.unwrap();
        assert!(with_mods.why.contains("sixm-mods") && with_mods.hooks == HookMask::ALL);
    }

    /// What is said of a VISE with these files; its core is there too.
    fn vise_with(test: &str, files: &[(&str, &[u8])]) -> Vec<Clash> {
        let folder = std::env::temp_dir().join(format!("tequila-job-vise-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let core = dll(CODE, 0x200, b"core");
        for (name, bytes) in [("vise_core.dll", &core[..])].iter().chain(files) {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let why = Before { base: 0, code: code() }.vise(std::slice::from_ref(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        why
    }

    fn harmless() -> Vec<u8> {
        dll(CODE, 0x200, b"menu")
    }

    fn jobs() -> Vec<u8> {
        dll(CODE, 0x200, &0x4DA_4240u32.to_le_bytes())
    }

    #[test]
    fn vise_with_harmless_plugins_is_no_clash() {
        let plain = harmless();
        let why = vise_with("plain", &[("ViceHook.dll", &plain), ("xinput1_4.dll", &plain), ("plugins/vise-menu.asi", &plain), ("vise.ini", b"[vise]\nplugins_dir = plugins\n")]);
        assert_eq!(why, Vec::<Clash>::new());
    }

    #[test]
    fn a_plugin_of_vise_that_knows_the_jobs_is_a_clash() {
        let why = vise_with("plugin", &[("plugins/Jobs.ASI", &jobs())]);
        assert!(why.len() == 1 && why[0].why.starts_with("Jobs.ASI knows"), "{why:?}");
        assert_eq!(why[0].hooks, FUTEX_HOOKS.union(HookMask::PC_JOB_LOOK).union(JOIN_HOOKS));
    }

    #[test]
    fn a_library_a_plugin_of_vise_brings_along_is_looked_through() {
        let why = vise_with("deep", &[("plugins/modmee.asi", &harmless()), ("plugins/modmee_core/core.dll", &jobs())]);
        assert!(why.len() == 1 && why[0].why.starts_with("core.dll knows"), "{why:?}");
    }

    #[test]
    fn vises_own_libraries_are_looked_through() {
        for name in ["ViceHook.dll", "vise_kelvaroq_hook.dll"] {
            let why = vise_with("own", &[(name, &jobs())]);
            assert!(why.len() == 1 && why[0].why.starts_with(&format!("{name} knows")), "{why:?}");
        }
    }

    #[test]
    fn vicehook_under_vise_matching_4da4200_scopes_to_join_wake_only() {
        let vicehook = dll(CODE, 0x200, &0x4DA_4200u32.to_le_bytes());
        let why = vise_with("vicehook-4da4200", &[("ViceHook.dll", &vicehook)]);
        assert_eq!(why.len(), 1, "{why:?}");
        assert!(why[0].why.starts_with("ViceHook.dll knows") && why[0].why.contains("+0x4da4200"), "{why:?}");
        assert_eq!(why[0].hooks, JOIN_HOOKS);
        assert!(!why[0].hooks.contains(HookMask::JOB_FUTEX));
        assert!(!why[0].hooks.contains(HookMask::PC_JOB_LOOK));
        assert!(!why[0].hooks.contains(HookMask::TTAS_SPINFIX));
        assert!(!why[0].hooks.contains(HookMask::SYSDEP_LINKED_RECHECK));
    }

    #[test]
    fn a_disabled_plugin_of_vise_is_no_clash() {
        assert_eq!(vise_with("disabled", &[("plugins/.disabled/jobs.asi", &jobs())]), Vec::<Clash>::new());
    }

    #[test]
    fn vise_with_plugins_elsewhere_is_a_clash() {
        let why = vise_with("elsewhere", &[("vise.ini", b"[vise]\r\nPlugins_Dir = 'D:/other'\r\n")]);
        assert!(why.len() == 1 && why[0].why.contains("another folder") && why[0].hooks == HookMask::ALL, "{why:?}");
    }

    #[test]
    fn vise_whose_files_are_not_found_is_a_clash() {
        let why = Before { base: 0, code: code() }.vise(&[]);
        assert!(why.len() == 1 && why[0].why.contains("not found") && why[0].hooks == HookMask::ALL, "{why:?}");
    }

    #[test]
    fn all_changed_places_are_found_with_their_hook_masks() {
        let (before, mut now) = (code(), code());
        assert!(changed_clashes(&before, &now).is_empty());
        let at_lock = PLACES.iter().position(|place| place.rva == 0x4B40).unwrap();
        let at_wait = PLACES.iter().position(|place| place.rva == 0x509_8940).unwrap();
        now[at_lock][0] ^= 1;
        now[at_wait][2] ^= 1;
        let clashes = changed_clashes(&before, &now);
        assert_eq!(clashes.len(), 2, "{clashes:?}");
        assert!(clashes[0].why.contains("+0x4b40") && clashes[0].hooks == HookMask::TTAS_SPINFIX);
        assert!(clashes[1].why.contains("+0x5098940") && clashes[1].hooks == JOIN_HOOKS);
        // Too small for the game's program, as this one is, or none at all.
        assert!(Before::read(0).is_none());
    }

    /// Whoever adds a hook there names it below, and so has it watched.
    #[test]
    fn every_hook_in_the_jobs_code_is_one_of_the_places() {
        let sources = [
            include_str!("../engine/futex.rs"),
            include_str!("../engine/joinwake.rs"),
            include_str!("../engine/jobs.rs"),
            include_str!("../engine/spins.rs"),
        ];
        let mut hooked: Vec<&str> = Vec::new();
        for source in sources {
            for call in ["larp_loader::detour(", "larp_loader::replace(", "larp_loader::call_site(", "larp_loader::call_stub(", "callhook::hook_entry("] {
                for (at, _) in source.match_indices(call) {
                    let place = source[at + call.len()..].trim_start().strip_prefix("base + ").unwrap();
                    hooked.push(&place[..place.find(',').unwrap()]);
                }
            }
        }
        hooked.sort_unstable();
        let known = ["DESC_WAIT_CALL", "SHUTDOWN", "SYSDEP_WAIT", "SYSDEP_WAKE", "WAIT_END", "WAIT_RESET", "call.at", "fixes.critical_lock.rva", "fixes.mpmc_pop.rva"];
        assert_eq!(hooked, known);
    }

    /// Every place ours change is watched, and its `HookMask` matches the exact sites patched, verified, or called in
    /// `engine/{futex,jobs,joinwake,spins,queue_put,job_share}.rs` and, of `favela-sooner`, in the two groups about jobs.
    #[test]
    fn the_places_and_their_hook_owners_match_the_engine() {
        let norm = |src: &str| src.replace('_', "").to_lowercase();
        let futex_src = norm(include_str!("../engine/futex.rs"));
        let joinwake_src = norm(include_str!("../engine/joinwake.rs"));
        let jobs_src = norm(include_str!("../engine/jobs.rs"));

        let parse_hex = |tail: &str| -> usize {
            let digits = &tail[..tail.find(|c: char| !c.is_ascii_hexdigit()).unwrap()];
            usize::from_str_radix(digits, 16).unwrap()
        };
        let rva_of = |src: &str, name: &str| -> usize {
            let pat = format!("const {name}: usize = 0x");
            parse_hex(src.split_once(pat.as_str()).unwrap_or_else(|| panic!("{name} is gone")).1)
        };
        let call_of = |src: &str, name: &str| -> (usize, usize) {
            let pat = format!("const {name}: call = call {{ at: 0x");
            let rest = src.split_once(pat.as_str()).unwrap_or_else(|| panic!("{name} is gone")).1;
            let at = parse_hex(rest);
            let to = parse_hex(rest.split_once("to: 0x").unwrap_or_else(|| panic!("{name}.to is gone")).1);
            (at, to)
        };
        let overlaps = |a: (usize, usize), b: (usize, usize)| a.0 < b.0 + b.1 && b.0 < a.0 + a.1;

        // Guard against new entries added to joinwake::verify_pools without updating PLACES ownership.
        assert!(joinwake_src.contains("let checks: [(&str, usize, &[u8]); 8] = ["), "joinwake::verify_pools check count changed");

        let fixes = larp_game::hooks::hooks(crate::title::BUILD).unwrap().spin_fixes.unwrap();
        let spin_spans = [
            (fixes.critical_lock.rva, fixes.critical_lock.entry.len()),
            (fixes.mpmc_pop.rva, fixes.mpmc_pop.entry.len()),
        ];
        let shutdown = rva_of(&jobs_src, "shutdown");
        let futex_spans = [
            (rva_of(&futex_src, "sysdepwake"), 150),
            (rva_of(&futex_src, "sysdepwait"), 9),
            (rva_of(&futex_src, "sysdepwaitthunk"), 12),
            (shutdown, 14),
        ];
        let (asks_at, asks_to) = call_of(&jobs_src, "asks");
        let (sleeps_at, sleeps_to) = call_of(&jobs_src, "sleeps");
        let (wakes_at, _wakes_to) = call_of(&jobs_src, "wakes");
        let jobs_spans = [
            (asks_at, 5),
            (asks_to, 33),
            (sleeps_at, 5),
            (sleeps_to, 12),
            (wakes_at, 5),
            (shutdown, 14),
        ];
        let joinwake_pool_spans = [
            (rva_of(&joinwake_src, "waitreset"), 5),
            (rva_of(&joinwake_src, "waitend"), 9),
            (rva_of(&joinwake_src, "createpool"), 21),
            (rva_of(&joinwake_src, "poolpop"), 33),
            (rva_of(&joinwake_src, "queueempty"), 11),
            (rva_of(&joinwake_src, "queuepop"), 15),
            (rva_of(&joinwake_src, "signalpending"), 60),
            (rva_of(&joinwake_src, "wakeworkers"), 150),
        ];
        let joinwake_desc_spans = [
            (rva_of(&joinwake_src, "descwaitfn"), 81),
            (rva_of(&joinwake_src, "descwaitcall"), 5),
            (rva_of(&joinwake_src, "waitthunk"), 12),
        ];

        // FAVELA's own, from their sources too.
        let queue_src = norm(include_str!("../engine/queue_put.rs"));
        let queue_spans = [(rva_of(&queue_src, "put"), 10), (rva_of(&queue_src, "wait"), 10)];
        let share_src = norm(include_str!("../engine/job_share.rs"));
        let share_spans: Vec<(usize, usize)> = share_src.split("place { at: 0x").skip(1).map(|rest| (parse_hex(rest), 5)).collect();
        assert_eq!(share_spans.len(), 5);
        let sooner_src = norm(include_str!("../../../favela-sooner/src/lib.rs"));
        let sooner_of = |switch: &str| -> Vec<(usize, usize)> {
            let group = sooner_src.split_once(format!("switch: \"{switch}\"").as_str()).unwrap_or_else(|| panic!("{switch} is gone")).1;
            let group = group.split_once("calls:").unwrap().0;
            group.split("function!(").skip(1).map(|rest| (parse_hex(rest.trim_start().strip_prefix("0x").unwrap()), 5)).collect()
        };
        let (waits_spans, stages_spans) = (sooner_of("soonerwaits"), sooner_of("soonerstages"));
        assert_eq!((waits_spans.len(), stages_spans.len()), (1, 2));
        let own: [(&[(usize, usize)], HookMask); 4] = [
            (&queue_spans, HookMask::QUEUE_PUT_YIELD),
            (&share_spans, HookMask::JOB_SHARE),
            (&waits_spans, HookMask::SOONER_WAITS),
            (&stages_spans, HookMask::SOONER_STAGES),
        ];

        // Every engine site must be covered by PLACES.
        let watched = |rva: usize| PLACES.iter().any(|place| (place.rva..place.rva + place.len).contains(&rva));
        for &(rva, _) in spin_spans
            .iter()
            .chain(&futex_spans)
            .chain(&jobs_spans)
            .chain(&joinwake_pool_spans)
            .chain(&joinwake_desc_spans)
            .chain(own.iter().flat_map(|(spans, _)| spans.iter()))
        {
            assert!(watched(rva), "+{rva:#x} is not watched by PLACES");
        }

        // Every Place's HookMask must equal the exact union of engine hook families overlapping it.
        let mut union_all = HookMask::NONE;
        for place in &PLACES {
            let span = (place.rva, place.len);
            let mut expected = HookMask::NONE;
            if spin_spans.iter().any(|&s| overlaps(span, s)) {
                expected = expected.union(HookMask::TTAS_SPINFIX);
            }
            if futex_spans.iter().any(|&s| overlaps(span, s)) {
                expected = expected.union(FUTEX_HOOKS);
            }
            if jobs_spans.iter().any(|&s| overlaps(span, s)) {
                expected = expected.union(HookMask::PC_JOB_LOOK);
            }
            if joinwake_pool_spans.iter().any(|&s| overlaps(span, s)) {
                expected = expected.union(JOIN_HOOKS);
            }
            if joinwake_desc_spans.iter().any(|&s| overlaps(span, s)) {
                expected = expected.union(HookMask::JOINWAKE_5DF640);
            }
            for (_, hook) in own.iter().filter(|(spans, _)| spans.iter().any(|&s| overlaps(span, s))) {
                expected = expected.union(*hook);
            }
            assert!(!place.hooks.is_empty(), "place +{:#x} has empty HookMask", place.rva);
            assert_eq!(place.hooks, expected, "HookMask mismatch for place +{:#x}", place.rva);
            union_all = union_all.union(place.hooks);
        }
        assert_eq!(union_all, HookMask::ALL);

        // Explicit verification of +0x4DA_4200 (Job_PoolSignalPending): only joinwake::verify_pools reads it.
        let sig = PLACES.iter().find(|p| p.rva == 0x4DA_4200).unwrap();
        assert_eq!(sig.hooks, JOIN_HOOKS);
    }
}
