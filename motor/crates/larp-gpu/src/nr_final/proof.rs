//! DLSS 5's proof in one run (`LARP_DLSS5_PROVA=1`): blocks of frames with
//! and without the evaluation, and the picture before and after the pass of
//! the SAME frame, saved raw: no scene that moved on is in the difference
//! (`tools/dlss5-prova/mede.py` reads them). Only in a build with the cargo
//! feature `dlss5-experimento`, never in a release.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;

use super::{Interface, asked, held};
use crate::host::HostList;

/// `LARP_DLSS5_PROVA=1`, and its numbers.
#[derive(Clone, Debug, PartialEq)]
struct Proof {
    /// Frames of a block (`LARP_DLSS5_PROVA_BLOCO`): that many without the
    /// evaluation, that many with it. 1 alternates frame by frame, and the
    /// model then never has a history.
    block: u64,
    /// Pairs saved at most (`LARP_DLSS5_PROVA_PARES`).
    pairs: u32,
    /// Seconds between two of them at least (`LARP_DLSS5_PROVA_CADA_S`).
    every_s: u64,
    /// Where (`LARP_DLSS5_PROVA_DIR`, else `dlss5-prova` in the benchmark's
    /// own folder); without one the blocks alternate and nothing is saved.
    folder: Option<PathBuf>,
    /// Evaluated frames in a row saved each time, from the block's middle on
    /// (`LARP_DLSS5_PROVA_SEGUIDOS`, 1): with more, the two films of the same
    /// frames, in which a shimmer shows (`mede.py --filme`).
    row: u64,
}

impl Proof {
    fn of(var: impl Fn(&str) -> Option<String>) -> Option<Proof> {
        if !matches!(var("LARP_DLSS5_PROVA").as_deref().map(str::trim), Some("1" | "on" | "true")) {
            return None;
        }
        let number = |name: &str, most: u64, or: u64| {
            var(name).and_then(|v| v.trim().parse::<u64>().ok()).map_or(or, |n| n.clamp(1, most))
        };
        let full = |name: &str| var(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let block = number("LARP_DLSS5_PROVA_BLOCO", 10_000, 32);
        Some(Proof {
            block,
            row: number("LARP_DLSS5_PROVA_SEGUIDOS", 64, 1).min(block.div_ceil(2)),
            pairs: number("LARP_DLSS5_PROVA_PARES", 200, 40) as u32,
            every_s: number("LARP_DLSS5_PROVA_CADA_S", 3600, 10),
            folder: full("LARP_DLSS5_PROVA_DIR").or_else(|| full("LARP_BENCH_OUT").map(|f| f.join("dlss5-prova"))),
        })
    }
}

fn proof() -> Option<&'static Proof> {
    static PROOF: OnceLock<Option<Proof>> = OnceLock::new();
    PROOF
        .get_or_init(|| {
            let proof = Proof::of(crate::nr::variable);
            tracing::info!(target: "larp_gpu::host", "DLSS 5 proof: {proof:?}");
            proof
        })
        .as_ref()
}

/// What frame `n` (from 0) of blocks of `block` does: evaluated, the first
/// of its block (the model's history is dropped), and which of the `row` in a
/// row it is that a pair may be taken of (from the block's middle on: the
/// history is there).
fn phase(n: u64, block: u64, row: u64) -> (bool, bool, Option<u64>) {
    let on = (n / block) % 2 == 1;
    let at = n % block;
    (on, on && at == 0, at.checked_sub(block / 2).filter(|i| on && *i < row))
}

/// What frame `n` does: evaluated, its history dropped, and the number of the
/// pair to take of it.
pub(super) fn frame(n: u64) -> (bool, bool, Option<u32>) {
    let Some(proof) = proof() else { return (true, false, None) };
    let (on, first, middle) = phase(n, proof.block, proof.row);
    (on, first, middle.and_then(|i| saver().and_then(|s| s.next_pair(proof, i == 0))))
}

/// At a present of the title's; `on`: its frame was evaluated.
pub(super) fn present(n: u64, on: bool) {
    if let Some(saver) = saver() {
        saver.send(Saved::Present { n, us: saver_us(), on });
    }
}

/// Reads back the picture before and after the pass, both standing as copy
/// sources in `list`.
pub(super) fn take(
    list: &HostList,
    device: &ID3D12Device,
    [was, is]: [&ID3D12Resource; 2],
    (number, came, hdr, interface, reset): (u32, u64, bool, Interface, bool),
) -> Option<Pair> {
    let [was, is] = [was, is].map(|t| crate::capture::read_back(device, &list.list, t));
    Some(Pair { number, came, hdr, interface, reset, was: was?, is: is? })
}

/// An evaluation's list has run: its times, and its pair.
pub(super) fn landed(came: u64, ms: [f64; 3], pair: Option<Pair>) {
    if let Some(saver) = saver() {
        saver.send(Saved::Pass { came, ms });
        if let Some(pair) = pair {
            saver.send(Saved::Pair(Box::new(pair), ms));
        }
    }
}

type ReadBack = (ID3D12Resource, D3D12_PLACED_SUBRESOURCE_FOOTPRINT);

/// The same frame's picture before and after the pass.
pub(super) struct Pair {
    number: u32,
    came: u64,
    hdr: bool,
    interface: Interface,
    reset: bool,
    was: ReadBack,
    is: ReadBack,
}

enum Saved {
    Present { n: u64, us: u64, on: bool },
    Pass { came: u64, ms: [f64; 3] },
    Pair(Box<Pair>, [f64; 3]),
}

struct Saver {
    to: Mutex<mpsc::Sender<Saved>>,
    /// The pairs taken, when the last row of them began, and whether it goes on.
    pairs: Mutex<(u32, Option<Instant>, bool)>,
}

impl Saver {
    fn send(&self, what: Saved) {
        let _ = held(&self.to).send(what);
    }

    /// The number of a pair to take now, if one is due: at the first of a
    /// row, by the clock; at the others, if that one was taken.
    fn next_pair(&self, proof: &Proof, first: bool) -> Option<u32> {
        let mut pairs = held(&self.pairs);
        if first {
            pairs.2 = pairs.0 < proof.pairs && pairs.1.is_none_or(|t| t.elapsed().as_secs() >= proof.every_s);
            if pairs.2 {
                pairs.1 = Some(Instant::now());
            }
        }
        if !pairs.2 || pairs.0 >= proof.pairs {
            return None;
        }
        pairs.0 += 1;
        Some(pairs.0)
    }
}

fn saver_us() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

/// The proof's writer, a thread of its own; `None` outside the proof or
/// without a folder.
fn saver() -> Option<&'static Saver> {
    static SAVER: OnceLock<Option<Saver>> = OnceLock::new();
    SAVER
        .get_or_init(|| {
            let proof = proof()?;
            let Some(folder) = proof.folder.clone() else {
                tracing::warn!("DLSS 5 proof: LARP_DLSS5_PROVA without LARP_DLSS5_PROVA_DIR or LARP_BENCH_OUT: nothing is saved");
                return None;
            };
            let files = std::fs::create_dir_all(&folder).and_then(|()| {
                let mut presents = std::fs::File::create(folder.join("presents.csv"))?;
                let mut passes = std::fs::File::create(folder.join("passes.csv"))?;
                presents.write_all(b"n,t_us,avaliado\n")?;
                passes.write_all(b"quadro,ida_ms,rede_ms,volta_ms\n")?;
                Ok((presents, passes))
            });
            let (presents, passes) = match files {
                Ok(files) => files,
                Err(e) => {
                    tracing::warn!(error = %e, folder = %folder.display(), "DLSS 5 proof: the proof's folder cannot be written");
                    return None;
                }
            };
            let (to, from) = mpsc::channel();
            std::thread::Builder::new()
                .name("dlss 5 proof".into())
                .spawn(move || save(&folder, presents, passes, &from))
                .ok()?;
            Some(Saver { to: Mutex::new(to), pairs: Mutex::new((0, None, false)) })
        })
        .as_ref()
}

/// The writer's loop. Rows go out in lots: the run may end by its process.
fn save(folder: &std::path::Path, mut presents: std::fs::File, mut passes: std::fs::File, from: &mpsc::Receiver<Saved>) {
    let (mut present_rows, mut pass_rows) = (String::new(), String::new());
    while let Ok(what) = from.recv() {
        match what {
            Saved::Present { n, us, on } => {
                present_rows += &format!("{n},{us},{}\n", u8::from(on));
                if n % 32 == 0 {
                    let _ = presents.write_all(present_rows.as_bytes());
                    let _ = passes.write_all(pass_rows.as_bytes());
                    present_rows.clear();
                    pass_rows.clear();
                }
            }
            Saved::Pass { came, ms } => pass_rows += &format!("{came},{:.4},{:.4},{:.4}\n", ms[0], ms[1], ms[2]),
            Saved::Pair(pair, ms) => match save_pair(folder, &pair, ms) {
                Ok(()) => tracing::info!(target: "larp_gpu::host", "DLSS 5 proof: pair {} saved", pair.number),
                Err(e) => tracing::warn!(error = %e, "DLSS 5 proof: pair {} not saved", pair.number),
            },
        }
    }
}

/// `par-NNNN-antes.bin` and `-depois.bin` (rows with no padding, four bytes
/// a pixel, as the swap chain has them), then `par-NNNN.json`, last: a pair
/// with no json is not whole.
fn save_pair(folder: &std::path::Path, pair: &Pair, ms: [f64; 3]) -> std::io::Result<()> {
    let name = format!("par-{:04}", pair.number);
    for (end, (buffer, footprint)) in [("antes", &pair.was), ("depois", &pair.is)] {
        let f = footprint.Footprint;
        let (row, pitch) = (f.Width as usize * 4, f.RowPitch as usize);
        let mut file = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(folder.join(format!("{name}-{end}.bin")))?);
        let mut data = std::ptr::null_mut();
        // SAFETY: the list that wrote the buffer has run ([`Landed`]); the
        // mapping spans the footprint's rows, the last with no padding.
        unsafe { buffer.Map(0, None, Some(&mut data)) }.map_err(std::io::Error::other)?;
        let mut wrote = Ok(());
        for y in 0..f.Height as usize {
            // SAFETY: as above.
            let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>().add(footprint.Offset as usize + y * pitch), row) };
            wrote = wrote.and_then(|()| file.write_all(bytes));
        }
        // SAFETY: mapped above.
        unsafe { buffer.Unmap(0, None) };
        wrote.and_then(|()| file.flush())?;
    }
    let f = pair.was.1.Footprint;
    let (asked, k, i) = (asked(), crate::nr::knobs(), pair.interface);
    let c = asked.curve;
    std::fs::write(
        folder.join(format!("{name}.json")),
        format!(
            "{{\n \"par\": {}, \"quadro\": {}, \"largura\": {}, \"altura\": {}, \"formato\": {},\n \"hdr10\": {}, \"interface\": {}, \
             \"planos\": {}, \"interface_em_plano\": {}, \"reinicio\": {},\n \"cor\": \"{}\", \"branco\": {}, \"pico\": {}, \"joelho\": {}, \"altas_luzes\": [{}, {}], \"ancora\": {},\n \
             \"intensidade\": {}, \"tom\": {}, \"estrutura\": {}, \"pele\": {}, \"preset\": {}, \"estilo\": {}, \
             \"mascara_automatica\": {}, \"mascara_modo\": {},\n \
             \"ida_ms\": {:.4}, \"rede_ms\": {:.4}, \"volta_ms\": {:.4}\n}}\n",
            pair.number, pair.came, f.Width, f.Height, f.Format.0, pair.hdr, i.inside, i.planes, i.plane, pair.reset,
            asked.encoding.name(), c.white, c.peak, c.knee, c.spare[0], c.spare[1], asked.anchor,
            k.intensity, k.tone, k.structure, k.skin, k.preset, k.style, k.auto_mask, k.mask_blend, ms[0], ms[1], ms[2],
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::{Proof, phase};

    #[test]
    fn blocks_go_without_then_with_and_pairs_are_taken_with_a_history() {
        let all: Vec<_> = (0..8).map(|n| phase(n, 4, 1)).collect();
        assert!(all[..4].iter().all(|p| *p == (false, false, None)));
        assert_eq!(all[4], (true, true, None), "the first drops the history");
        assert_eq!(all[6], (true, false, Some(0)), "the middle may be saved");
        assert_eq!(all[7], (true, false, None), "and it alone");
        assert_eq!(phase(8, 4, 1).0, false);
        // Frame by frame: every evaluated frame starts anew and may be saved.
        assert_eq!([0, 1, 2, 3].map(|n| phase(n, 1, 1)), [
            (false, false, None),
            (true, true, Some(0)),
            (false, false, None),
            (true, true, Some(0))
        ]);
        // A row of them, all evaluated, the history whole.
        assert_eq!((0..16).filter_map(|n| phase(n, 8, 4).2).collect::<Vec<_>>(), [0, 1, 2, 3]);
    }

    #[test]
    fn the_proof_is_off_unless_asked() {
        assert_eq!(Proof::of(|_| None), None);
        assert_eq!(Proof::of(|n| (n == "LARP_DLSS5_PROVA").then(|| "0".into())), None);
        let on = Proof::of(|n| match n {
            "LARP_DLSS5_PROVA" => Some("1".into()),
            "LARP_DLSS5_PROVA_BLOCO" => Some("0".into()),
            "LARP_BENCH_OUT" => Some("saida".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!((on.block, on.pairs, on.every_s, on.row), (1, 40, 10, 1));
        assert!(on.folder.unwrap().ends_with("saida/dlss5-prova"));
    }
}
