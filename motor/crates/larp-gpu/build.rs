//! Compiles D3D12 Memory Allocator and the layer's two C functions over it (`d3d12ma/`), for
//! `src/texheap.rs`. Only a Windows target has D3D12.

fn main() {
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
