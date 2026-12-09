//! The same numbers for the title's static samplers in every run.
//!
//! The NVIDIA driver keeps the static samplers of a process in one table, in
//! the order their root signatures come, and a compiled pipeline holds the
//! place of its sampler there, not the sampler. A cached blob
//! (`super::blobs`) carries that place into the next run, where another
//! sampler may have it: the title's workers make some 88,000 pipelines at
//! once, in another order each time. Such a pipeline filters or repeats its
//! textures as another's sampler says: a colour table read without filtering
//! gives banded skies with green and magenta fringes. Seen on an RTX 5090
//! (driver 621.47) with nothing of the title's: one process kept the blobs
//! of eight pipelines, each with a sampler of its own, another loaded them,
//! and three to eight of them read through whichever sampler had come at
//! their place (`blobs/samplers_test.rs`). The driver's own cache on disk
//! hides it for the pipelines it still has.
//!
//! So the places are given in an order that is kept: the list of the
//! samplers seen, beside the blobs, only ever added to. At the start, before
//! anything else makes a root signature, stand-ins take [`PLACES`] places,
//! and each sampler of the list then takes its own from the stand-in there,
//! with a root signature that holds it to the end of the run. A sampler that
//! is not in the list is added to it, and takes its place in the same way.
//! The places of a pipeline's samplers are part of its blob's name, so a
//! blob is only ever given back to a run in which they are the same; the
//! blobs written before this have other names and their pipelines are
//! compiled once more.
//!
//! The driver gives a new sampler the lowest place that is free, and one it
//! has already, in the card's own terms, no second place. So a stand-in is
//! made again once its place was offered: a sampler that did not need the
//! place leaves it held, not free for whichever comes next, which would put
//! all that follow one lower than in the next run.
//!
//! The old engine compiled every pipeline with static samplers in each run
//! instead (540ce3eb, b631f58; the idea that the driver numbers them is
//! trustno1's), which for this one would be minutes at each start.
//!
//! `LARP_SAMPLER_NUMBERS=0`: as before. Only on an NVIDIA card under
//! Windows: AMD's compiled pipelines hold their samplers themselves.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;

/// The places held from the start. The title's 43,000 programs use 28
/// samplers; a process may have 2,032 static ones.
const PLACES: usize = 128;

/// The list's file, beside the blobs of one card and driver. (The first
/// version could leave a place free: neither its list nor its blobs are read.)
const FILE: &str = "static-samplers-v2.txt";

/// A sampler but for where its shader finds it: filter, address modes, level
/// bias, anisotropy, comparison, border, lowest and highest level.
type Words = [u32; 10];

fn words(s: &D3D12_STATIC_SAMPLER_DESC) -> Words {
    [
        s.Filter.0 as u32,
        s.AddressU.0 as u32,
        s.AddressV.0 as u32,
        s.AddressW.0 as u32,
        s.MipLODBias.to_bits(),
        s.MaxAnisotropy,
        s.ComparisonFunc.0 as u32,
        s.BorderColor.0 as u32,
        s.MinLOD.to_bits(),
        s.MaxLOD.to_bits(),
    ]
}

fn sampler(w: &Words) -> D3D12_STATIC_SAMPLER_DESC {
    D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER(w[0] as i32),
        AddressU: D3D12_TEXTURE_ADDRESS_MODE(w[1] as i32),
        AddressV: D3D12_TEXTURE_ADDRESS_MODE(w[2] as i32),
        AddressW: D3D12_TEXTURE_ADDRESS_MODE(w[3] as i32),
        MipLODBias: f32::from_bits(w[4]),
        MaxAnisotropy: w[5],
        ComparisonFunc: D3D12_COMPARISON_FUNC(w[6] as i32),
        BorderColor: D3D12_STATIC_BORDER_COLOR(w[7] as i32),
        MinLOD: f32::from_bits(w[8]),
        MaxLOD: f32::from_bits(w[9]),
        ShaderRegister: 0,
        RegisterSpace: 0,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

/// The highest level of the title's static samplers, but for one of them. The
/// passes of this layer and the libraries of the process read every level.
const LAST_LEVEL: f32 = 12.0;

/// The stand-in that holds place `place`: a sampler nobody else has.
fn stand_in(place: usize) -> Words {
    [
        D3D12_FILTER_MIN_MAG_POINT_MIP_LINEAR.0 as u32,
        D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE.0 as u32,
        D3D12_TEXTURE_ADDRESS_MODE_MIRROR.0 as u32,
        D3D12_TEXTURE_ADDRESS_MODE_WRAP.0 as u32,
        (-1.0 - place as f32 / 16.0).to_bits(),
        1,
        D3D12_COMPARISON_FUNC_NEVER.0 as u32,
        D3D12_STATIC_BORDER_COLOR_TRANSPARENT_BLACK.0 as u32,
        3.0f32.to_bits(),
        11.0f32.to_bits(),
    ]
}

/// A root signature of the one sampler, which has its place in the driver's
/// table while it lives.
fn holder(device: &ID3D12Device, w: &Words) -> Option<ID3D12RootSignature> {
    let sampler = sampler(w);
    let desc = D3D12_ROOT_SIGNATURE_DESC { NumStaticSamplers: 1, pStaticSamplers: &sampler, ..Default::default() };
    // SAFETY: the description points at a live sampler; the blob's bytes are read before it goes.
    unsafe {
        let mut blob: Option<ID3DBlob> = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).ok()?;
        let blob = blob?;
        let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        device.CreateRootSignature(0, bytes).ok()
    }
}

/// What the places of a pipeline's static samplers are to its blob's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Places {
    /// Nothing: it has none, or the host's pipelines do not hold them.
    Plain,
    /// Part of it.
    At(Vec<u8>),
    /// One is not known: no blob is read or kept for the pipeline.
    Unknown,
}

pub(crate) struct Table {
    device: ID3D12Device,
    file: Option<PathBuf>,
    /// The samplers by their places, and how many of them the list had at
    /// the start.
    list: Vec<Words>,
    known: usize,
    /// The root signatures that hold the places: the list's, and the
    /// stand-ins', each at its place or, once that is taken, after them all.
    held: Vec<Option<ID3D12RootSignature>>,
    stand_ins: Vec<Option<ID3D12RootSignature>>,
}

// SAFETY: D3D12 devices and root signatures are free-threaded.
unsafe impl Send for Table {}

impl Table {
    /// Takes the places, those of the list in `dir` first.
    pub(crate) fn new(device: &ID3D12Device, dir: Option<&Path>) -> Table {
        let file = dir.map(|d| d.join(FILE));
        let mut list = file.as_deref().map(read).unwrap_or_default();
        list.truncate(PLACES);
        let stand_ins = (0..PLACES).map(|i| holder(device, &stand_in(i))).collect();
        let known = list.len();
        let mut table = Table { device: device.clone(), file, known, list, held: Vec::new(), stand_ins };
        for at in 0..known {
            table.take(at);
        }
        table
    }

    /// Gives the sampler at `at` of the list that place, all before it having
    /// theirs: the stand-in goes, and it is the lowest place free. Then the
    /// stand-in comes back, to the same place if the driver had one for the
    /// sampler already.
    fn take(&mut self, at: usize) {
        self.stand_ins[at] = None;
        self.held.push(holder(&self.device, &self.list[at]));
        self.stand_ins[at] = holder(&self.device, &stand_in(at));
    }

    /// The place of `w`; one that is new takes the next.
    fn place(&mut self, w: &Words) -> Option<usize> {
        if let Some(at) = self.list.iter().position(|l| l == w) {
            return self.sure(at).then_some(at);
        }
        let at = self.list.len();
        if at == PLACES {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(PLACES, "static samplers: more than there are places, the pipelines of the others are compiled in each run")
            });
            return None;
        }
        self.list.push(*w);
        self.take(at);
        if let Some(Err(e)) = self.file.as_deref().map(|f| append(f, w)) {
            tracing::warn!(error = %e, "static samplers: the list is not written, the next run may compile their pipelines again");
        }
        if (self.list.len() - self.known).is_power_of_two() {
            tracing::info!(
                known = self.known,
                new = self.list.len() - self.known,
                "static samplers: new ones of the title's, each with a place of its own from now on (said at 1, 2, 4, ...)"
            );
        }
        self.sure(at).then_some(at)
    }

    /// Whether the sampler at `at` of the list has the place it will have in
    /// the next run too: `at`, or that of one before it which is the same to
    /// the card. One added in this run may have had another already, if a
    /// pass of this layer or a library of the process (the upscalers, an
    /// overlay) uses the same sampler, see [`LAST_LEVEL`]. Such a one is sure
    /// from the next run on.
    fn sure(&self, at: usize) -> bool {
        self.held[at].is_some()
            && self.stand_ins.iter().all(Option::is_some)
            && (at < self.known || f32::from_bits(self.list[at][9]) == LAST_LEVEL)
    }

    pub(crate) fn places(&mut self, samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> Places {
        if samplers.is_empty() {
            return Places::Plain;
        }
        // Each is placed, whatever became of the ones before it: no root
        // signature but a holder is the first to bring a sampler.
        let places: Vec<_> = samplers.iter().map(|s| self.place(&words(s))).collect();
        let mut name = b"static samplers, second list, at".to_vec();
        for place in places {
            let Some(place) = place else { return Places::Unknown };
            name.extend((place as u16).to_le_bytes());
        }
        Places::At(name)
    }
}

fn line(w: &Words) -> String {
    let mut text = w.map(|w| format!("{w:08x}")).join(" ");
    text.push('\n');
    text
}

/// The samplers of the list at `file`, up to the first line that is not
/// whole (a run that ended as it was written); the file then ends there.
fn read(file: &Path) -> Vec<Words> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut list: Vec<Words> = Vec::new();
    let mut good = 0;
    for l in text.split_inclusive('\n') {
        let w: Vec<u32> = l.split_whitespace().filter_map(|w| u32::from_str_radix(w, 16).ok()).collect();
        match Words::try_from(w) {
            Ok(w) if line(&w) == l && !list.contains(&w) => list.push(w),
            _ => break,
        }
        good += l.len();
    }
    if good < text.len()
        && let Err(e) = std::fs::write(file, &text[..good])
    {
        tracing::warn!(error = %e, "static samplers: the list's damaged end is not removed");
    }
    list
}

fn append(file: &Path, w: &Words) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut to = std::fs::OpenOptions::new().append(true).create(true).open(file)?;
    to.write_all(line(w).as_bytes())
}

static TABLE: OnceLock<Mutex<Table>> = OnceLock::new();

/// Called once the device is made, before anything else makes a root
/// signature on it; `nvidia`: the card is one of NVIDIA's, under Windows.
pub(crate) fn begin(device: &ID3D12Device, nvidia: bool) {
    let off = std::env::var("LARP_SAMPLER_NUMBERS").is_ok_and(|v| v.trim() == "0");
    if !nvidia || off || super::blobs::dir().is_none() {
        return;
    }
    let dir = super::blobs::entries();
    TABLE.get_or_init(|| {
        let table = Table::new(device, dir);
        tracing::info!(
            known = table.known,
            places = PLACES,
            "static samplers: the title's keep their places in the driver's table from run to run, for the pipelines \
             loaded from their blobs (LARP_SAMPLER_NUMBERS)"
        );
        Mutex::new(table)
    });
}

/// The places of `samplers`, those of a root signature about to be made.
pub(crate) fn places(samplers: &[D3D12_STATIC_SAMPLER_DESC]) -> Places {
    match TABLE.get() {
        Some(table) if !samplers.is_empty() => table.lock().unwrap_or_else(|e| e.into_inner()).places(samplers),
        _ => Places::Plain,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read_up_to_a_line_that_is_not_whole() {
        let dir = std::env::temp_dir().join(format!("larp-sampler-list-{}", std::process::id()));
        let file = dir.join(FILE);
        assert!(read(&file).is_empty());
        let all = [stand_in(3), stand_in(1), stand_in(2)];
        for w in &all {
            append(&file, w).unwrap();
        }
        assert_eq!(read(&file), all);
        let whole = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, &whole[..whole.len() - 4]).unwrap();
        assert_eq!(read(&file), all[..2]);
        // What is added then is read: the broken line is gone.
        append(&file, &all[2]).unwrap();
        assert_eq!(read(&file), all);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_sampler_s_words_are_all_of_it() {
        let w = [0x55, 1, 2, 4, 0.5f32.to_bits(), 8, 4, 2, 1.0f32.to_bits(), 12.0f32.to_bits()];
        assert_eq!(words(&sampler(&w)), w);
        let all: std::collections::HashSet<Words> = (0..PLACES).map(stand_in).collect();
        assert_eq!(all.len(), PLACES);
    }
}
