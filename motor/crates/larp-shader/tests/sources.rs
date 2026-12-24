// Origem: larpcity/larp, `crates/larp-shader/tests/sources.rs` e
// `crates/larp-shader/tests/sources_completeness.rs` (commits 4a6c376, 6a792ee, eb51215 e
// 19f91eb), GPL-3.0-or-later. Adaptado em 2026-12-09 para FAVELA: as listas de escopo desta
// arvore (as consultas de raio tem o escopo de `emit::sites::feed`; `emit/sites/plan.rs` e os
// escopos por codigo do c1a3616 nao existem aqui), e os dois arquivos do fork num so.

//! `larp_shader::sources` (part of what identifies the translator, and so
//! of every kept translation's key), `larp_shader::scoped_sources` (the key
//! of the programs that reach them) and `larp_shader::aux_sources` (no key)
//! hold every source of the crate but the data entries of the rules by
//! hash, each in exactly one of the three.
//!
//! Here, not in `src/`: `lib.rs` is among the sources, and a test added to
//! it would change the key of every kept translation.

use std::path::{Path, PathBuf};

/// Whether `name` (relative to `src`, `/`-separated) is a file of data
/// entries (`emit/by_hash/`, and `emit/sites/table.rs`): each program's key
/// takes its own entries, not the translator's.
fn data_entries(name: &str) -> bool {
    name == "emit/sites/table.rs" || name.starts_with("emit/by_hash/")
}

/// Whether `name` (relative to `src`, `/`-separated) is a module its parent
/// declares only for tests: `#[cfg(test)]` on the line before `mod <stem>;`.
/// Such a file is never compiled into the translator, so editing it must not
/// change every kept translation's key. Nothing else is exempt: a file the
/// translator compiles, `#[cfg(test)]` blocks inside it included, stays listed.
fn test_only(src: &Path, name: &str) -> bool {
    let path = Path::new(name);
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { return false };
    let dir = path.parent().unwrap_or(Path::new(""));
    // The parent module: `dir/mod.rs`, or `dir.rs` beside the folder, or
    // `lib.rs` for a file at the top.
    let parents = if dir.as_os_str().is_empty() {
        vec![src.join("lib.rs")]
    } else {
        vec![src.join(dir).join("mod.rs"), src.join(dir.with_extension("rs"))]
    };
    let decl = format!("#[cfg(test)]\nmod {stem};");
    parents
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .any(|t| t.replace("\r\n", "\n").lines().map(str::trim).collect::<Vec<_>>().join("\n").contains(&decl))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every source of the crate but the data entries: its name relative to
/// `src` (`/`-separated) and its text, sorted by name.
fn source_files() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut out: Vec<(String, String)> = files
        .iter()
        .map(|path| {
            let name = path.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            (name, std::fs::read_to_string(path).unwrap())
        })
        .filter(|(name, _)| !data_entries(name))
        .collect();
    out.sort();
    out
}

/// In `scoped_sources`: `alike.rs` and `own_bits.rs` by tags 12 and 13 of
/// `emit::rules_for`, the ray queries' by `emit::sites::feed`.
const SCOPED: &[&str] = &[
    "emit/alike.rs",
    "emit/own_bits.rs",
    "emit/rayquery.rs",
    "emit/sites/find.rs",
    "emit/sites/run.rs",
];
/// In `aux_sources`: no translation runs them.
const AUX: &[&str] = &[
    "emit/align_bench.rs",
    "emit/bitcode/aligned/aligned_tests.rs",
    "emit/bitcode/finite/finite_tests.rs",
    "emit/bitcode/jam/jam_tests.rs",
    "emit/bitcode/listing.rs",
    "emit/bitcode/meetings/fuzz.rs",
    "emit/bitcode/once/once_tests.rs",
    "emit/bitcode/opt/opt_tests.rs",
    "emit/bitcode/rows/rows_tests.rs",
    "emit/bitcode/zero_rule/hard_tests.rs",
    "emit/bitcode/zero_rule/zero_rule_tests.rs",
    "emit/buffer_tests.rs",
    "emit/defrag_tests.rs",
    "emit/visibility_tests.rs",
    "emit/float_forms_tests.rs",
    "emit/fp16_forms_tests.rs",
    "emit/guarda_bench.rs",
    "emit/lote_tests.rs",
    "emit/meshlets.rs",
    "emit/opt_validate.rs",
    "emit/pixel_mask_tests.rs",
    "emit/rows_bench.rs",
    "resource/movrel_tests.rs",
    "emit/host.rs",
    "emit/rect.rs",
    "emit/sites/tests.rs",
    "emit/validator.rs",
    "ir/tests.rs",
];

/// `files` against the three lists: each file in the one list it belongs
/// to and in no other. The first that is not is named.
fn check(files: &[(String, String)], core: &[&str], scoped: &[&str], aux: &[&str]) -> Result<(), String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (name, text) in files {
        let in_core = core.iter().any(|s| s == text);
        let in_scoped = scoped.iter().any(|s| s == text);
        let in_aux = aux.iter().any(|s| s == text);
        let count = usize::from(in_core) + usize::from(in_scoped) + usize::from(in_aux);
        if count == 0 {
            return Err(format!("{name}: not registered in sources(), scoped_sources() or aux_sources()"));
        }
        if count > 1 {
            return Err(format!("{name}: listed in more than one of the lists ({in_core}/{in_scoped}/{in_aux})"));
        }
        // A module only tests compile is never in a key, and is still listed
        // by name in `AUX`: an exemption by rule could hide a file the
        // translator compiles too.
        if test_only(&src, name) && !in_aux {
            return Err(format!("{name}: only tests compile it; it belongs in aux_sources()"));
        }
        let wanted = if SCOPED.contains(&name.as_str()) {
            in_scoped
        } else if AUX.contains(&name.as_str()) {
            in_aux
        } else {
            in_core
        };
        if !wanted {
            return Err(format!("{name}: in the wrong list ({in_core}/{in_scoped}/{in_aux})"));
        }
    }
    let listed = core.len() + scoped.len() + aux.len();
    if listed != files.len() {
        return Err(format!("{listed} entries listed for {} files: an entry twice, or one of no file", files.len()));
    }
    Ok(())
}

#[test]
fn every_source_but_the_data_entries_is_listed_once() {
    let files = source_files();
    check(
        &files,
        larp_shader::sources(),
        larp_shader::scoped_sources(),
        larp_shader::aux_sources(),
    )
    .unwrap();
}

/// The check fails on a file no list holds: the same files plus one that
/// was never registered (nothing is written to disk).
#[test]
fn the_check_catches_an_unregistered_file() {
    let mut files = source_files();
    files.push(("emit/added_later.rs".to_string(), "// a source added later\n".to_string()));
    let error = check(
        &files,
        larp_shader::sources(),
        larp_shader::scoped_sources(),
        larp_shader::aux_sources(),
    )
    .expect_err("an unregistered source file must fail");
    assert!(error.contains("emit/added_later.rs"), "{error}");
}

/// Only a module its parent declares with `#[cfg(test)]` is exempt: the
/// tests' files are; a module the translator compiles is not, even one that
/// holds `#[cfg(test)]` blocks of its own (`emit/lower.rs`).
#[test]
fn only_modules_declared_for_tests_are_left_out() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let sources = larp_shader::sources();
    for name in ["emit/buffer_tests.rs", "emit/float_forms_tests.rs", "emit/fp16_forms_tests.rs", "emit/sites/tests.rs", "ir/tests.rs"] {
        assert!(test_only(&src, name), "{name}");
        let tests = std::fs::read_to_string(src.join(name)).unwrap();
        assert!(!sources.iter().any(|s| *s == tests), "{name}: tests in the translator's key");
    }
    for name in ["emit/lower.rs", "emit/mod.rs", "lib.rs", "emit/bitcode/opt.rs", "ir.rs", "emit/sites.rs"] {
        assert!(!test_only(&src, name), "{name}");
    }
}

/// The scoped sources are out of every translation's key because only the
/// programs whose key takes them reach them. That holds while the core
/// reaches them at these places only, each behind the condition
/// `emit::rules_for` keys on: a line added, moved or changed here means the
/// conditions are to be read again (`by_hash::rules_digest`, `sites::feed`).
#[test]
fn core_reaches_scoped_only_at_known_sites() {
    let mut actual: Vec<(String, String)> = Vec::new();
    for (name, text) in source_files() {
        if SCOPED.contains(&name.as_str()) || AUX.contains(&name.as_str()) {
            continue;
        }
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.contains("own_bits::")
                || trimmed.contains("alike::")
                || trimmed.contains("rayquery::")
                || trimmed.contains("self.synthetic(")
                || trimmed.contains("self.heap_structure_view(")
                || trimmed.contains("find::")
                || trimmed.contains("run::")
                || trimmed.contains("mod find;")
                || trimmed.contains("mod run;")
            {
                actual.push((name.clone(), trimmed.to_owned()));
            }
        }
    }
    let expected: Vec<(String, String)> = [
        ("emit/lower.rs", "pub(super) use rayquery::{PROBE_DWORDS, probe as ray_probe};"),
        ("emit/lower.rs", "alike: Option<super::alike::Alike>,"),
        ("emit/lower.rs", "own_bits: super::own_bits::OwnBits,"),
        ("emit/lower.rs", "ray_queries: HashMap<u32, rayquery::OpenQuery>,"),
        ("emit/lower.rs", "return super::alike::find(p, st, &res.waterfall.reads)?.branches_around(p, st, needs);"),
        ("emit/lower.rs", "let mut alike: Option<super::alike::Alike> = None;"),
        ("emit/lower.rs", "alike = super::alike::find(p, x.st, &x.res.waterfall.reads);"),
        ("emit/lower.rs", "let own_bits: super::own_bits::OwnBits = match &exchange {"),
        ("emit/lower.rs", "super::own_bits::find(p, x.st)"),
        ("emit/lower.rs", "return self.synthetic(inst, b, i, s).map_err(|why| unsupported(offset, why));"),
        // (true only for a load a site's synthetic names: only programs `sites::feed` keys have
        // them, and only with `LARP_RT_HEAP`, which `feed` keys on too)
        ("emit/lower.rs", "if self.heap_structure_view(inst.machine.offset) && !self.read_as_numbers(site, inst) {"),
        ("emit/sites.rs", "mod find;"),
        ("emit/sites.rs", "mod run;"),
        ("emit/sites.rs", "let sites = match find::find(p) {"),
    ]
    .into_iter()
    .map(|(f, s)| (f.to_owned(), s.to_owned()))
    .collect();
    assert_eq!(actual, expected, "the core's references to the scoped sources changed: read the cache keys again");

    let exports = |rel: &str| -> Vec<String> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let text = std::fs::read_to_string(src.join(rel)).unwrap();
        let mut items = Vec::new();
        let mut for_tests = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed == "#[cfg(test)]" {
                for_tests = true;
                continue;
            }
            if trimmed.starts_with("mod tests") {
                break;
            }
            let exported = trimmed
                .strip_prefix("pub(super) ")
                .or_else(|| trimmed.strip_prefix("pub(crate) "))
                .or_else(|| trimmed.strip_prefix("pub "));
            if let Some(rest) = exported {
                let item = ["fn ", "struct ", "enum ", "static ", "const ", "type "].iter().any(|k| rest.starts_with(k));
                if item && !for_tests {
                    items.push(rest.split(['{', '(']).next().unwrap().trim().to_owned());
                }
                for_tests = false;
            } else if !trimmed.starts_with("//") && !trimmed.is_empty() {
                for_tests = false;
            }
        }
        items
    };
    assert_eq!(exports("emit/alike.rs"), ["struct Alike", "fn holds", "fn branches_around", "fn find"]);
    assert_eq!(exports("emit/own_bits.rs"), ["struct OwnBits", "fn find"]);
    assert_eq!(exports("emit/rayquery.rs"), ["struct OpenQuery", "fn synthetic", "fn heap_structure_view"]);
}
