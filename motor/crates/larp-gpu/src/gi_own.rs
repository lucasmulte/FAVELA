//! FAVELA (s28-gipreco, 23/12): our own code for five programs of the title's global
//! illumination, in place of their translation (`LARP_GI_ULTRA_OWN`, off by default).
//!
//! At global illumination ultra the title lays a screen probe for each 8 x 8 pixels, sixteen
//! times the cells of high, and these passes run over 43,368 probes where high has 10,920 places
//! (four layers a cell, many of them empty): four times the groups, with more of them at work.
//! In the translated programs every thread of a group works out again what all of its threads
//! need. The sources (`gi_own/*.hlsl`) take the same inputs to the same outputs with that work
//! done once a group; what each one does another way is said at its top. They are ours, no code
//! of the title is in them. Their proofs need the title's programs, so they are kept outside the
//! repository: the translation and ours on the same random probes, on the software device and on
//! the card.
//!
//! The build compiles them (`build.rs`) with dxc; a build that finds no dxc has none of them, and
//! says so where they are asked for.
//!
//! Only the code is swapped, once the translation is there (made or from the shader cache, which
//! never holds ours): every place, count and note of the translation stays. So a source is
//! written against what the translation binds, word by word ([`Own`]). A program whose
//! translation binds anything else (another set of the translator's switches, a host with
//! another view heap) keeps its translation, with one line in the log.

use std::sync::OnceLock;

use larp_shader::emit::{HostShader, PROMOTED_CBV_BASE, SLOT_SHIFTS, USER_GROUP_BASE, USER_LIST_WORD};
use larp_shader::RootType;

/// One of the programs, and what its source takes the translation to bind.
struct Own {
    hash: &'static str,
    /// What it does, for the log.
    name: &'static str,
    /// Its container, and the one for words that hold their view's start
    /// (`LARP_INLINE_SHIFTS`); empty in a build without dxc.
    code: [&'static [u8]; 2],
    /// The dword of the user data with the number of the first thread group.
    group: u32,
    /// The words of the title's tables in the user data, from the dword after that one on: the
    /// root parameter of the table and the view's dword in it.
    words: &'static [(u8, u32)],
    /// The tables' constant views bound at the root, from `b128 space1` on: the same.
    views: &'static [(u8, u32)],
    /// The static samplers' filters as D3D12 numbers them, from `s0` on. All of them clamp.
    samplers: &'static [u32],
}

/// The containers `build.rs` made of `gi_own/<name>.hlsl`.
macro_rules! code {
    ($name:literal) => {
        [
            include_bytes!(concat!(env!("OUT_DIR"), "/gi_own/", $name, ".dxil")),
            include_bytes!(concat!(env!("OUT_DIR"), "/gi_own/", $name, ".inline.dxil")),
        ]
    };
}

static PROGRAMS: [Own; 5] = [
    Own {
        hash: "8cb27ccf2d50c606",
        name: "screen probes: spatial filter",
        code: code!("probe_filter"),
        group: 6,
        words: &[
            (0, 280), (1, 24), (0, 224), (0, 520), (1, 48), (0, 640), (1, 32), (1, 16), (1, 0), (1, 8), (1, 72),
            (1, 56), (0, 304), (0, 184), (1, 64), (1, 40), (1, 112), (1, 104), (1, 80), (1, 88), (1, 96),
        ],
        views: &[(1, 128)],
        samplers: &[0x14],
    },
    Own {
        hash: "6bb493a39685ddcc",
        name: "screen probes: rays into directions",
        code: code!("probe_inject"),
        group: 8,
        words: &[
            (1, 72), (1, 64), (1, 48), (1, 56), (0, 248), (0, 712), (0, 744), (0, 456), (0, 480), (1, 16), (1, 8),
            (0, 152), (0, 168), (1, 32), (1, 40), (0, 56), (1, 24), (0, 224), (0, 400), (1, 0), (0, 184), (0, 640),
            (1, 120), (1, 112), (1, 104), (1, 88), (1, 96), (1, 80),
        ],
        views: &[(1, 128), (0, 984), (1, 136), (1, 144)],
        samplers: &[0x15, 0x14, 0x95],
    },
    Own {
        hash: "17e736204a05a105",
        name: "screen probes: smaller levels and harmonics",
        code: code!("probe_levels"),
        group: 6,
        words: &[
            (0, 224), (0, 280), (1, 8), (0, 184), (0, 640), (1, 56), (1, 48), (1, 40), (1, 24), (1, 64), (1, 32),
            (1, 16),
        ],
        views: &[(1, 80)],
        samplers: &[0x0],
    },
    Own {
        hash: "ffdb43445541c981",
        name: "screen probes: hits by material",
        code: code!("hits_by_material"),
        group: 6,
        words: &[(0, 224), (1, 8), (1, 24), (1, 0), (1, 16)],
        views: &[(1, 32)],
        samplers: &[],
    },
    Own {
        hash: "66d8f8f6a74feddb",
        name: "screen probes: rays by kind",
        code: code!("rays_by_kind"),
        group: 6,
        words: &[(1, 16), (0, 56), (1, 32), (1, 0), (1, 24)],
        views: &[(1, 48)],
        samplers: &[],
    },
];

/// The last view of the host's heap and the slot of the raw view a word of the bytes' place is
/// read through ([`larp_shader::emit::view_heap_limit`], [`larp_shader::emit::heap_view_slot`]):
/// numbers in the sources, as in the translation.
const HEAP: [u32; 2] = [999_999, 606_783];

/// What `LARP_GI_ULTRA_OWN` names: `1`, `on` or `all` for every program here, or their hashes
/// (16 hex digits), separated by commas, semicolons or spaces. Nothing else is taken.
fn named(value: Option<&str>, hash: &str) -> bool {
    value.unwrap_or("").split([',', ';', ' ', '\t']).any(|item| {
        ["1", "on", "all"].iter().any(|w| item.eq_ignore_ascii_case(w))
            || item.trim_start_matches('#').trim_start_matches("0x").eq_ignore_ascii_case(hash)
    })
}

/// Our code for `own`'s program, where `host`, its translation, binds what the code reads and no
/// more; why not otherwise. `heap`: this host's [`HEAP`]. `inline`: the words hold their view's
/// start (`LARP_INLINE_SHIFTS`).
fn fits(own: &Own, host: &HostShader, heap: [u32; 2], inline: bool) -> Result<&'static [u8], String> {
    let code = own.code[usize::from(inline)];
    if code.is_empty() {
        return Err("this build has none (no dxc where it was made)".to_owned());
    }
    if heap != HEAP {
        return Err(format!("this host's view heap is {heap:?}, the code is for {HEAP:?}"));
    }
    // (the word of a table's own list is the translation's alone, and unused where every word it
    // reads is a root constant)
    let mut user = host.user_data.iter().filter(|u| u.root != RootType::Table).collect::<Vec<_>>();
    user.sort_by_key(|u| u.index);
    let same = user.len() == own.words.len() + 1
        && user[0].root == RootType::Other(USER_GROUP_BASE)
        && user[0].index == own.group
        && user[1..].iter().zip(own.words).zip(own.group + 1..).all(|((u, word), at)| {
            u.root == RootType::Other(USER_LIST_WORD) && u.index == at && (u.slot, u.dword) == *word
        });
    if !same {
        return Err("the translation has other user data".to_owned());
    }
    let mut views = host.promoted_cbvs.clone();
    views.sort_unstable();
    let same = views.len() == own.views.len()
        && views.iter().zip(own.views).zip(PROMOTED_CBV_BASE..).all(|((v, view), at)| v.0 == at && (v.1, v.2) == *view);
    if !same {
        return Err("the translation has other constant views at the root".to_owned());
    }
    let starts: &[u8] = if inline { &[] } else { &[SLOT_SHIFTS] };
    if host.root_srvs != starts || !host.root_uavs.is_empty() || !host.list_block.is_empty() {
        return Err("the translation has other views at the root".to_owned());
    }
    // (D3D12's clamp is address mode 3)
    let same = host.static_samplers.len() == own.samplers.len()
        && host.static_samplers.iter().zip(own.samplers).all(|(s, filter)| s.filter == *filter && s.address == [3; 3]);
    if !same {
        return Err("the translation has other samplers".to_owned());
    }
    crate::shader_replace::binds_declared(code, host).map(|()| code)
}

/// Puts our code for the compute program `hash` in its translation `host`, where
/// `LARP_GI_ULTRA_OWN` names it and the translation binds what the code reads.
pub(crate) fn apply(hash: &str, host: &mut HostShader) {
    static ASKED: OnceLock<Option<String>> = OnceLock::new();
    let asked = ASKED.get_or_init(|| std::env::var("LARP_GI_ULTRA_OWN").ok());
    let Some(own) = PROGRAMS.iter().find(|p| p.hash == hash) else {
        return;
    };
    if !named(asked.as_deref(), hash) {
        return;
    }
    let heap = [larp_shader::emit::view_heap_limit(), larp_shader::emit::heap_view_slot()];
    match fits(own, host, heap, crate::draw::inline_shifts()) {
        Ok(code) => {
            tracing::info!(
                target: "larp_gpu::host",
                hash,
                bytes = code.len(),
                translation = host.dxil.len(),
                "gi ultra: LARP_GI_ULTRA_OWN: our own code for {}",
                own.name
            );
            host.dxil = code.to_vec();
        }
        Err(why) => tracing::warn!(
            target: "larp_gpu::host",
            hash,
            "gi ultra: LARP_GI_ULTRA_OWN: the translation stays for {}: {why}",
            own.name
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_shader::emit::{StaticSampler, UserData};

    /// The translation `own` is written against: only what it binds, with no code of its own.
    fn translation(own: &Own, inline: bool) -> HostShader {
        let user = |index, slot, root, dword| UserData { index, slot, root, dword };
        let mut user_data = vec![user(5, 1, RootType::Table, 0), user(own.group, 0, RootType::Other(USER_GROUP_BASE), 0)];
        user_data.extend(
            own.words.iter().zip(own.group + 1..).map(|(w, at)| user(at, w.0, RootType::Other(USER_LIST_WORD), w.1)),
        );
        let promoted_cbvs: Vec<_> = own.views.iter().zip(PROMOTED_CBV_BASE..).map(|(v, at)| (at, v.0, v.1)).collect();
        HostShader {
            stage: larp_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data,
            samplers: vec![[0; 4]; own.samplers.len()],
            static_samplers: own
                .samplers
                .iter()
                .map(|&filter| {
                    let mut s = StaticSampler::immediate([0; 4], false);
                    (s.filter, s.address) = (filter, [3; 3]);
                    s
                })
                .collect(),
            // (in no order: the translation gives them as it meets them)
            root_cbvs: promoted_cbvs.iter().rev().map(|p| p.0).collect(),
            root_srvs: if inline { Vec::new() } else { vec![SLOT_SHIFTS] },
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: promoted_cbvs.into_iter().rev().collect(),
            list_block: Vec::new(),
        }
    }

    #[test]
    fn the_switch_names_all_or_whole_hashes() {
        let hash = "8cb27ccf2d50c606";
        for none in [None, Some(""), Some("0"), Some("off"), Some("8cb27ccf"), Some("6bb493a39685ddcc"), Some("lixo")] {
            assert!(!named(none, hash), "{none:?}");
        }
        for some in ["1", "on", "ALL", "8cb27ccf2d50c606", "6bb493a39685ddcc, #8CB27CCF2D50C606", "0;0x8cb27ccf2d50c606"] {
            assert!(named(Some(some), hash), "{some}");
        }
    }

    #[test]
    fn a_build_has_all_of_them_or_none() {
        let made = PROGRAMS.iter().flat_map(|p| p.code).filter(|c| !c.is_empty()).count();
        assert!(made == 0 || made == 2 * PROGRAMS.len(), "{made} of {}", 2 * PROGRAMS.len());
        let mut hashes: Vec<_> = PROGRAMS.iter().map(|p| p.hash).collect();
        hashes.sort_unstable();
        hashes.dedup();
        assert_eq!(hashes.len(), PROGRAMS.len());
        assert!(hashes.iter().all(|h| h.len() == 16 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))));
    }

    /// The programs of this build, each with its two containers.
    fn made() -> impl Iterator<Item = (&'static Own, bool)> {
        PROGRAMS.iter().flat_map(|p| [(p, false), (p, true)]).filter(|(p, _)| !p.code[0].is_empty())
    }

    #[test]
    fn code_goes_in_where_the_translation_binds_what_it_reads() {
        for (own, inline) in made() {
            let host = translation(own, inline);
            assert_eq!(fits(own, &host, HEAP, inline), Ok(own.code[usize::from(inline)]), "{}", own.hash);
            assert!(fits(own, &host, HEAP, !inline).is_err(), "{}: words of the other kind", own.hash);
            assert!(fits(own, &host, [HEAP[0], HEAP[1] + 1], inline).is_err(), "{}: another heap", own.hash);
            assert!(fits(own, &host, [HEAP[0] - 1, HEAP[1]], inline).is_err(), "{}: a smaller heap", own.hash);
        }
    }

    #[test]
    fn another_translation_keeps_its_own() {
        for (own, inline) in made() {
            let refused = |what: &str, change: &dyn Fn(&mut HostShader)| {
                let mut host = translation(own, inline);
                change(&mut host);
                assert!(fits(own, &host, HEAP, inline).is_err(), "{}: {what}", own.hash);
            };
            refused("a word of another view", &|h| h.user_data[2].dword += 8);
            refused("a word of another table", &|h| h.user_data[2].slot ^= 1);
            refused("the group's number elsewhere", &|h| h.user_data[1].index -= 1);
            refused("words read from the lists", &|h| h.user_data.truncate(2));
            refused("another constant view", &|h| h.promoted_cbvs[0].2 += 8);
            refused("no constant view at the root", &|h| h.promoted_cbvs.clear());
            refused("the lists", &|h| h.root_srvs.push(larp_shader::emit::SLOT_TABLES));
            refused("a block of words", &|h| h.list_block.push((0, 0)));
            refused("one more sampler", &|h| h.static_samplers.push(StaticSampler::immediate([0; 4], false)));
        }
    }
}
