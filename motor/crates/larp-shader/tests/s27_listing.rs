//! FAVELA s27-shader (22/12): what the translator emits for given programs, next to the
//! console's code, for reading (diagnosis; ignored, run by hand):
//!
//! `S27_IN=<folder of HASH.compute.cdxil> S27_LIST=<file, one hash a line> S27_OUT=<folder>
//!  cargo test -p larp-shader --test s27_listing -- --ignored --nocapture`
//!
//! Translates as the game does on an NVIDIA card (waves of 32 lanes, native 16-bit floats,
//! rays on the RT cores) and writes `HASH.ll` (our listing), `HASH.native.txt` (the
//! console's instructions by name) and `resumo.csv`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use larp_shader::{Container, FourCC, gfx10, native_programs};

#[test]
#[ignore = "diagnosis: needs S27_IN, S27_LIST and S27_OUT"]
fn s27_listing() {
    let (Some(input), Some(list), Some(out)) =
        (std::env::var_os("S27_IN"), std::env::var_os("S27_LIST"), std::env::var_os("S27_OUT"))
    else {
        panic!("S27_IN, S27_LIST and S27_OUT");
    };
    let (input, out) = (PathBuf::from(input), PathBuf::from(out));
    std::fs::create_dir_all(&out).unwrap();
    larp_shader::emit::set_host_max_wave(32);
    larp_shader::emit::set_host_native_fp16(true);
    larp_shader::emit::sites::trace_on_host(true);
    let mut csv = String::from("hash;native;nativo_valu;nativo_smem;nativo_vmem;emitido;blocos;chamadas_dx;select;cmp;phi;barreiras;forma\n");
    let mut seen = std::collections::HashSet::new();
    for hash in std::fs::read_to_string(list).unwrap().lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !seen.insert(hash.to_owned()) {
            continue;
        }
        let Some(file) = ["compute", "pixel", "vertex", "mesh"]
            .iter()
            .map(|s| input.join(format!("{hash}.{s}.cdxil")))
            .find(|p| p.exists())
        else {
            eprintln!("{hash}: no container");
            continue;
        };
        let bytes = std::fs::read(&file).unwrap();
        // The console's code, by instruction name.
        let mut native = BTreeMap::<String, usize>::new();
        let mut n_total = 0;
        let (mut valu, mut smem, mut vmem) = (0, 0, 0);
        if let Ok(c) = Container::parse(&bytes)
            && let Some(part) = c.part(FourCC::DXIL)
            && let Ok(programs) = native_programs(part.data)
        {
            for p in &programs {
                if let Ok(insts) = gfx10::decode(&p.code) {
                    for i in &insts {
                        let name = i.name().unwrap_or("?").to_owned();
                        n_total += 1;
                        if name.starts_with("v_") {
                            valu += 1;
                        } else if name.starts_with("s_load") || name.starts_with("s_buffer_load") {
                            smem += 1;
                        } else if name.starts_with("buffer_")
                            || name.starts_with("image_")
                            || name.starts_with("global_")
                            || name.starts_with("tbuffer_")
                            || name.starts_with("ds_")
                        {
                            vmem += 1;
                        }
                        *native.entry(name).or_default() += 1;
                    }
                }
            }
        }
        let mut nat = String::new();
        let mut by_count: Vec<_> = native.iter().collect();
        by_count.sort_by(|a, b| b.1.cmp(a.1));
        for (k, v) in by_count {
            let _ = writeln!(nat, "{v:6} {k}");
        }
        std::fs::write(out.join(format!("{hash}.native.txt")), nat).unwrap();
        let (r, got) = larp_shader::emit::with_listing(|| larp_shader::emit::translate(&bytes));
        let shader = match r {
            Ok(shader) => shader,
            Err(e) => {
                eprintln!("{hash}: {e}");
                continue;
            }
        };
        let Some((text, counts, blocks)) = got else {
            eprintln!("{hash}: no listing");
            continue;
        };
        let mut head = String::new();
        let mut by_count: Vec<_> = counts.iter().collect();
        by_count.sort_by(|a, b| b.1.cmp(a.1));
        let total: usize = counts.values().sum();
        let _ = writeln!(head, "; {hash}: {total} instructions, {blocks} blocks; console {n_total}");
        for (k, v) in &by_count {
            let _ = writeln!(head, "; {v:6} {k}");
        }
        std::fs::write(out.join(format!("{hash}.ll")), head + &text).unwrap();
        std::fs::write(out.join(format!("{hash}.dxil")), &shader.dxil).unwrap();
        let sum = |f: &dyn Fn(&str) -> bool| counts.iter().filter(|(k, _)| f(k)).map(|(_, v)| v).sum::<usize>();
        let _ = writeln!(
            csv,
            "{hash};{n_total};{valu};{smem};{vmem};{total};{blocks};{};{};{};{};{};{}",
            sum(&|k| k.starts_with("dx.")),
            sum(&|k| k.starts_with("select")),
            sum(&|k| k.starts_with("cmp")),
            sum(&|k| k.starts_with("phi")),
            sum(&|k| k.starts_with("dx.Barrier")),
            larp_shader::emit::split_pairs_taken().map_or(larp_shader::emit::form_taken().to_owned(), |(a, b)| format!("{} [{a}: {b}]", larp_shader::emit::form_taken())),
        );
    }
    std::fs::write(out.join("resumo.csv"), csv).unwrap();
}

/// Every compute container of `S27_IN`: the form it takes and what was said of lane pairs, in
/// `S27_OUT/censo.csv`. What a change to the forms does to the programs there, with no card:
/// `S27_IN=<folder> S27_OUT=<folder> cargo test -p larp-shader --test s27_listing censo -- --ignored`
#[test]
#[ignore = "diagnosis: needs S27_IN and S27_OUT"]
fn s27_censo() {
    let (Some(input), Some(out)) = (std::env::var_os("S27_IN"), std::env::var_os("S27_OUT")) else {
        panic!("S27_IN and S27_OUT");
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    larp_shader::emit::set_host_max_wave(32);
    larp_shader::emit::set_host_native_fp16(true);
    larp_shader::emit::sites::trace_on_host(true);
    let mut files: Vec<PathBuf> = std::fs::read_dir(input)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with(".compute.cdxil"))
        .collect();
    files.sort();
    let (next, lines) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                while let Some(file) = files.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let hash = file.file_name().unwrap().to_string_lossy()[..16].to_owned();
                    let bytes = std::fs::read(file).unwrap();
                    let _ = larp_shader::emit::split_pairs_taken();
                    let (r, got) = larp_shader::emit::with_listing(|| larp_shader::emit::translate(&bytes));
                    let said = larp_shader::emit::split_pairs_taken().map_or(String::new(), |(a, b)| format!("{a}: {b}"));
                    let waits = got.map_or(0, |(_, counts, _)| {
                        counts.iter().filter(|(k, _)| k.starts_with("dx.Barrier")).map(|(_, v)| v).sum::<usize>()
                    });
                    let form = match r {
                        Ok(_) => larp_shader::emit::form_taken().to_owned(),
                        Err(e) => format!("ERRO {e}"),
                    };
                    lines.lock().unwrap().push(format!("{hash};{waits};{};{}", form.replace(';', ","), said.replace(';', ",")));
                }
            });
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    std::fs::write(out.join("censo.csv"), format!("hash;barreiras;forma;dito\n{}\n", lines.join("\n"))).unwrap();
}
