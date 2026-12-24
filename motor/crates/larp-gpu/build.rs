//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`, and our own compute programs (`src/gi_own/`), for `src/gi_own.rs`. Only a
//! Windows target has D3D12.

use std::path::{Path, PathBuf};

fn main() {
    own_programs();
    println!("cargo:rerun-if-changed=d3d12ma");
    // (Porte de larpcity/larp eb51215, GPL-3.0-or-later, adaptado em 2026-12-09 para FAVELA.)
    // The directory line covers files added or removed; these name the files
    // compiled below and the header both of them include, so an edit of one
    // reruns the build even where a directory timestamp would not.
    println!("cargo:rerun-if-changed=d3d12ma/D3D12MemAlloc.cpp");
    println!("cargo:rerun-if-changed=d3d12ma/D3D12MemAlloc.h");
    println!("cargo:rerun-if-changed=d3d12ma/shim.cpp");
    println!("cargo:rerun-if-changed=d3d12ma/test_shim.cpp");
    println!("cargo:rerun-if-changed=d3d12ma/seh_guard.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // FAVELA: the STL of Visual Studio 17.10 and later makes `std::mutex`'s constructor
    // constexpr, and its `_Mtx_lock` then needs the msvcp140.dll of 14.40 or later: with an
    // older one in System32 (a PC whose Visual C++ redistributable is not current) the first
    // lock of the allocator's mutexes faults inside msvcp140. The define keeps the old
    // constructor (`_Mtx_init_in_situ`), which every msvcp140 of VS 2015-2022 takes.
    // A static CRT (`static_crt(true)`, /MT) is not used: Rust's own objects are built
    // against the DLL CRT (/MD), and mixing both in one link is refused or duplicates it.
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .define("_DISABLE_CONSTEXPR_MUTEX_CONSTRUCTOR", None)
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp");
    // The tests' helpers (`test-shim`: on for this crate's tests only, see Cargo.toml).
    // Port of larpcity/larp#3700 (popgirl993), GPL-3.0.
    if std::env::var_os("CARGO_FEATURE_TEST_SHIM").is_some() {
        build.file("d3d12ma/test_shim.cpp");
    }
    build.warnings(false).compile("larp_d3d12ma");
    // The SEH guard around the host's pipeline creations (`LARP_COMPILER_GUARD`,
    // `src/pipeline/blobs.rs`): plain C, so MSVC's `__try`/`__except` works without C++
    // exceptions in the way. Port of iceboerg00/larp-amd fdfe2bd8 (GPL-3.0-or-later).
    cc::Build::new().file("d3d12ma/seh_guard.c").warnings(false).compile("larp_seh_guard");
}

/// FAVELA (s28-gipreco, 23/12): our own programs, `src/gi_own/<name>.hlsl`, into
/// `$OUT_DIR/gi_own/<name>.dxil` and, for the words that hold their view's start
/// (`LARP_INLINE_SHIFTS`), `<name>.inline.dxil`. By the dxc `DXC` names, else the newest of the
/// Windows Kits, else the one on the path, as `apps/larp/build.rs` compiles the replacements
/// (validated: the runtime takes no other). They are off unless asked for (`LARP_GI_ULTRA_OWN`),
/// so a build without dxc, or whose dxc does not take one, is made with all of them empty and a
/// warning: the layer keeps the title's programs then.
fn own_programs() {
    const NAMES: [&str; 5] = ["probe_filter", "probe_inject", "probe_levels", "hits_by_material", "rays_by_kind"];
    let from = Path::new("src").join("gi_own");
    println!("cargo:rerun-if-changed={}", from.display());
    println!("cargo:rerun-if-changed={}", from.join("words.hlsl").display());
    println!("cargo:rerun-if-env-changed=DXC");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("gi_own");
    std::fs::create_dir_all(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    let dxc = dxc();
    let mut failed = None;
    for name in NAMES {
        let source = from.join(format!("{name}.hlsl"));
        println!("cargo:rerun-if-changed={}", source.display());
        for (suffix, define) in [("", None), (".inline", Some("INLINE_SHIFTS"))] {
            if failed.is_some() {
                break;
            }
            let mut run = std::process::Command::new(&dxc);
            run.args(["-nologo", "-T", "cs_6_6", "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect"]);
            run.args(define.into_iter().flat_map(|d| ["-D", d]));
            run.arg(&source).arg("-Fo").arg(out.join(format!("{name}{suffix}.dxil")));
            failed = match run.output() {
                Ok(o) if o.status.success() => None,
                Ok(o) => Some(format!("{}: {}", source.display(), String::from_utf8_lossy(&o.stderr))),
                Err(e) => Some(format!("dxc ({}) did not start: {e}", dxc.display())),
            };
        }
    }
    if let Some(why) = failed {
        // (one line: cargo shows no more of a warning)
        println!("cargo:warning=no program of LARP_GI_ULTRA_OWN in this build: {}", why.replace(['\r', '\n'], " "));
        for name in NAMES {
            for suffix in ["", ".inline"] {
                let to = out.join(format!("{name}{suffix}.dxil"));
                std::fs::write(&to, b"").unwrap_or_else(|e| panic!("{}: {e}", to.display()));
            }
        }
    }
}

fn dxc() -> PathBuf {
    if let Some(named) = std::env::var_os("DXC").filter(|d| !d.is_empty()) {
        return named.into();
    }
    #[cfg(windows)]
    {
        let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
        let found = std::fs::read_dir(kits).into_iter().flatten().flatten();
        let newest = found.map(|kit| kit.path().join("x64").join("dxc.exe")).filter(|exe| exe.is_file()).max();
        if let Some(newest) = newest {
            return newest;
        }
    }
    "dxc".into()
}
