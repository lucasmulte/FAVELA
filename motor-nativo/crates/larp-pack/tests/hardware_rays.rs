//! Which programs of the game's walk a ray tree by themselves, and that every one of them asks the card's own units for it here (RT Cores, Ray
//! Accelerators, RTUs).
//!
//! The build gives a program a second version for cards without rays exactly where a file `.views` stands beside it, and `ours::tests`' neighbour
//! `every_tracing_replacement_has_a_version_without_ray_queries` holds the compiled programs against that: those and no others have the bit of ray
//! queries in `SFI0`. So it is enough here that the files are those of the translator's list of walks.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

include!("../../larp-gpu/src/retired_shaders.rs");

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The programs whose name in folder `of` ends so.
fn programs(of: &str, end: &str) -> BTreeSet<u64> {
    let all = std::fs::read_dir(root().join(of)).into_iter().flatten().flatten();
    all.filter_map(|e| u64::from_str_radix(e.file_name().to_str()?.strip_suffix(end)?, 16).ok()).collect()
}

fn names(all: impl IntoIterator<Item = u64>) -> Vec<String> {
    all.into_iter().map(|h| format!("{h:016x}")).collect()
}

/// A source with everything it includes.
fn whole(from: &Path, seen: &mut BTreeSet<PathBuf>) -> String {
    let mut text = std::fs::read_to_string(from).unwrap_or_default();
    let inner: Vec<_> = text.lines().filter_map(|l| Some(l.trim().strip_prefix("#include \"")?.split_once('"')?.0.to_owned())).collect();
    for name in inner {
        let beside = [from.parent().unwrap().join(&name), root().join("shaders/native-replace").join(&name), root().join("shaders/replace").join(&name)];
        if let Some(at) = beside.into_iter().find(|p| p.is_file()).filter(|p| seen.insert(p.clone())) {
            text += &whole(&at, seen);
        }
    }
    text
}

#[test]
fn every_walk_of_a_ray_tree_is_the_cards_own() {
    let walks = programs("crates/larp-shader/src/emit/sites/table", ".rs");
    assert_eq!(walks.len(), 64, "the translator's list of programs with a walk");
    let mut asking = programs("shaders/replace", ".compute.views");
    asking.extend(programs("shaders/native-replace", ".compute.views"));
    assert_eq!(names(walks.difference(&asking).copied()), Vec::<String>::new(), "these walk by themselves still");
    assert_eq!(names(asking.difference(&walks).copied()), Vec::<String>::new(), "these ask and are in no list of walks");
    // (The versions that read by address are built from sources of their own.)
    let raw = programs("shaders/replace/raw", ".compute.hlsl");
    for hash in walks.intersection(&raw) {
        let text = whole(&root().join(format!("shaders/replace/raw/{hash:016x}.compute.hlsl")), &mut BTreeSet::new());
        assert!(text.contains("RayQuery<") && text.contains("TraceRayInline("), "raw {hash:016x} asks nobody");
    }
    for hash in walks {
        let name = format!("{hash:016x}.compute");
        assert!(!RETIRED.contains(&&*name), "{name} is not built any more");
        let at = ["shaders/native-replace", "shaders/replace"].map(|of| root().join(of).join(format!("{name}.hlsl"))).into_iter().find(|p| p.is_file());
        let text = whole(&at.unwrap_or_else(|| panic!("{name}: no source")), &mut BTreeSet::new());
        assert!(text.contains("RayQuery<") && text.contains("TraceRayInline("), "{name} asks nobody");
    }
}
