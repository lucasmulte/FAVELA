//! Every pipeline the title creates, kept on disk as the title described
//! it with the containers of its shaders, so that the next start can make
//! the host pipeline of each before the title creates it (`make::listed`).
//!
//! The title creates its whole set while it loads, the same in every run:
//! some 60,000 in its first seconds, before its menu (54,474 vertex and
//! pixel pipelines, its 2,682 compute, 2,829 with a mesh stage), and some
//! 23,500 after the start is pressed, about 23 s before its world's first
//! frame (21,984 of them with a mesh stage: the world's materials); tens
//! more in minutes of play. It never says which of
//! them a place in the world draws with: its own are precompiled, so it
//! creates every permutation and binds what it needs. Compiled anew the
//! second batch takes minutes (3.5 of them on 32 threads) and
//! the title gives it 23 seconds; with this list they are compiled while
//! the menu shows.
//!
//! A record is one creation: its shaders by stage and container hash, then
//! the subobjects of its stream that the graphics state reads
//! (`GraphicsState::read`), as the title passed them, with an input
//! layout's elements and names written out in place of its pointers. A
//! record replayed goes through the same reading as the title's call, so
//! the list outlives a change to how those subobjects are read, and a
//! change to the translator. A subobject type the reading newly takes is
//! not in the records written before: the runs after such a change list
//! those creations again, and the files are then to be deleted for a run
//! to write anew.
//!
//! Four files beside the pipelines' blobs. [`FILE`]: [`TAG`], then each record
//! behind its length. [`SHADERS_FILE`]: the containers the records name.
//! [`QUADS_FILE`]: the keys of the pipelines a draw asked a quad mask
//! variant of, which the title says only at the draw ([`note_quad`]).
//! [`DRAWN_FILE`]: run after run, the keys of the graphics pipelines its
//! draws asked for ([`note_drawn`]), of which the next start keeps the most
//! used from their making on ([`drawn_before`]). To the others a
//! run appends what they lack; creations are told apart by the key a
//! title pipeline has across runs (`make::key_of`: the title's bytes can
//! differ in their padding). The creating thread only puts its record
//! aside ([`note`]); the files are read and written by whoever saves
//! ([`save`]: the blobs' writer, and the end). A run's first save scans the files
//! and works out every record's key, on the saving thread. A file's
//! reading ends at the first record that does not read (one a kill cut
//! short), and the next append writes over it.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::PCSTR;

use super::Shader;
use super::host::GraphicsState;

const FILE: &str = "created-pipelines.bin";
const TAG: &[u8; 8] = b"VICPSOS1";
/// The containers of the listed creations' shaders, each behind its length.
const SHADERS_FILE: &str = "created-shaders.bin";
const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";
const CATALOG_BUFFER_CAPACITY: usize = 64 * 1024;
/// The keys of the pipelines a draw asked a quad mask variant of, a line each.
const QUADS_FILE: &str = "quad-pipelines.txt";
/// The keys of the graphics pipelines the draws of each run asked for, a
/// line each in the order asked, the runs oldest first behind a [`NEW_RUN`] each.
const DRAWN_FILE: &str = "drawn-pipelines.txt";
/// The line a run begins with in [`DRAWN_FILE`].
const NEW_RUN: &str = "#";
/// `LARP_PREP_ENTRY=1`: the line in [`DRAWN_FILE`] after the keys a play's
/// draws first asked for in its world's first 90 s ([`entry_keys`]). A line
/// that begins with `@` is no key: a list without it reads as before.
const ENTRY_MARK: &str = "@mundo+90";
/// The keys of the drawn pipelines that draw to no render target (shadows,
/// depth), a line each: the first kept with `LARP_KEEP_ORDER=1`
/// ([`drawn_before`]).
const DEPTH_FILE: &str = "drawn-depth.txt";

/// The stages a record names, by their number in it.
const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];

/// The input layout's subobject type: the one whose data is pointers.
const INPUT_LAYOUT: u32 = 12;

/// One creation, taken down while the title's description is read.
pub(crate) struct Record {
    /// Per shader: its stage's number, then its container hash.
    shaders: Vec<u8>,
    count: u8,
    /// The subobjects of a stream, each as its type, its length and its
    /// data; `None` for a description that is no stream.
    state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record { shaders: Vec::new(), count: 0, state: stream.then(Vec::new) }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (STAGES.iter().position(|&n| n == s.stage), u64::from_str_radix(&s.hash, 16))
        else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    /// Takes down a subobject the graphics state read.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`, `size` bytes long.
    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let mut data = Vec::new();
        if kind == INPUT_LAYOUT {
            // SAFETY: an input layout's description lies at +8; its
            // elements and their names are the title's, alive for the call.
            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    return;
                }
                let elements = std::slice::from_raw_parts(layout.pInputElementDescs, layout.NumElements as usize);
                data.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    data.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        data.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            // SAFETY: the caller's subobject; its data begins at +4.
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(at.add(4), size.saturating_sub(4)) });
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }

    fn body(&self) -> Vec<u8> {
        let mut body = vec![self.count];
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(self.state.as_deref().unwrap_or_default());
        body
    }
}

/// This run's creations: their keys and their shaders' hashes, and what
/// of them is not looked up in the files yet (records by key, containers
/// by hash); and the pipelines a draw asked a quad mask variant of, and
/// those a draw asked for.
#[derive(Default)]
struct Noted {
    keys: HashSet<String>,
    fresh: Vec<(String, Vec<u8>)>,
    shaders: HashSet<String>,
    fresh_shaders: Vec<Arc<Shader>>,
    quads: HashSet<String>,
    fresh_quads: Vec<String>,
    /// Each is noted once, at its first ask: no set beside the list.
    fresh_drawn: Vec<String>,
    /// Of those, the ones that draw to no render target ([`DEPTH_FILE`]).
    fresh_depth: Vec<String>,
}

impl Noted {
    fn note(&mut self, key: &str, record: &Record, shaders: &[Arc<Shader>]) {
        if self.keys.insert(key.to_owned()) {
            self.fresh.push((key.to_owned(), record.body()));
            for shader in shaders {
                if self.shaders.insert(shader.hash.clone()) {
                    self.fresh_shaders.push(Arc::clone(shader));
                }
            }
        }
    }
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

/// The title created the pipeline with `key`, described by `record`, of
/// `shaders`: put aside for the next save, with the containers of its
/// shaders, if this run has not seen the key. Nothing is kept without a
/// cache folder.
pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.get_or_insert_with(Noted::default).note(key, record, shaders);
}

/// A draw asked for the quad mask variant of the pipeline with `key`.
pub(crate) fn note_quad(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.quads.insert(key.to_owned()) {
        noted.fresh_quads.push(key.to_owned());
    }
}

/// A draw asked for the graphics pipeline with `key` for the first time in
/// this run.
pub(crate) fn note_drawn(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.get_or_insert_with(Noted::default).fresh_drawn.push(key.to_owned());
}

/// The pipeline with `key` a draw asked for draws to no render target
/// (shadows, depth): kept first with `LARP_KEEP_ORDER=1`.
pub(crate) fn note_drawn_depth(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.get_or_insert_with(Noted::default).fresh_depth.push(key.to_owned());
}

/// `LARP_PREP_ENTRY=1`: the world's first 90 s are over; the keys asked for
/// so far in this run are its entry set ([`ENTRY_MARK`]).
pub(crate) fn note_entry_end() {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    noted.get_or_insert_with(Noted::default).fresh_drawn.push(ENTRY_MARK.to_owned());
}

/// Whether anything waits for a save.
pub(crate) fn waiting() -> bool {
    NOTED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|n| {
        !n.fresh.is_empty() || !n.fresh_shaders.is_empty() || !n.fresh_quads.is_empty() || !n.fresh_drawn.is_empty()
    })
}

/// The files as the saves of this run know them: the keys of the list's
/// records, the hashes of the stored containers, each file's length up to
/// its last whole record, and the pipelines with a quad mask variant; of
/// those drawn with, the ones this run wrote.
struct Disk {
    keys: HashSet<String>,
    whole: u64,
    shaders: HashSet<String>,
    shaders_whole: u64,
    quads: HashSet<String>,
    drawn: HashSet<String>,
    depth: HashSet<String>,
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

impl Disk {
    fn read(dir: &Path) -> io::Result<Self> {
        let bytes = match std::fs::read(dir.join(FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let mut keys = HashSet::new();
        let whole = visit_listed(&bytes, |record| { keys.insert(record.key()); });
        drop(bytes);
        let (shaders, shaders_whole) = shader_index(&dir.join(SHADERS_FILE))?;
        Ok(Self {
            keys,
            whole,
            shaders,
            shaders_whole,
            quads: read_keys(&dir.join(QUADS_FILE)),
            drawn: HashSet::new(),
            depth: read_keys(&dir.join(DEPTH_FILE)),
        })
    }
}

fn open_at(path: &Path, whole: u64) -> io::Result<File> {
    let mut file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::Start(whole))?;
    Ok(file)
}

fn buffered_writer<W: Write>(file: W) -> BufWriter<W> {
    BufWriter::with_capacity(CATALOG_BUFFER_CAPACITY, file)
}

/// Writes `bodies`, each behind its length, at `whole` of the file at
/// `path` (behind `tag` in a new file); the file's length then.
fn append<'a>(path: &Path, whole: u64, tag: &[u8; 8], bodies: impl Iterator<Item = &'a [u8]>) -> io::Result<u64> {
    let mut out = buffered_writer(open_at(path, whole)?);
    let end = write_records(&mut out, whole, tag, bodies).and_then(|end| {
        out.flush()?;
        Ok(end)
    });
    // Discard any unwritten buffer after an error. The next append starts
    // at the last synced boundary and rewrites the batch from there.
    let (file, _) = out.into_parts();
    let end = end?;
    file.sync_data()?;
    Ok(end)
}

fn write_records<'a>(
    out: &mut impl Write,
    mut whole: u64,
    tag: &[u8; 8],
    bodies: impl Iterator<Item = &'a [u8]>,
) -> io::Result<u64> {
    if whole == 0 {
        out.write_all(tag)?;
        whole = tag.len() as u64;
    }
    for body in bodies {
        let len = u32::try_from(body.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pipeline catalog record exceeds u32 length"))?;
        out.write_all(&len.to_le_bytes())?;
        out.write_all(body)?;
        whole += 4 + u64::from(len);
    }
    Ok(whole)
}

/// Adds `keys` to the end of the list of keys at `path`, a line each.
fn append_keys(path: &Path, keys: &[String]) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).read(true).append(true).open(path)?;
    let mut batch = String::new();
    // Checked on every append: a failed write since the file was read may
    // have left the last key without its newline, and the first key here
    // would join it.
    if file.metadata()?.len() != 0 {
        file.seek(SeekFrom::End(-1))?;
        let mut last = [0];
        file.read_exact(&mut last)?;
        if last != *b"\n" {
            batch.push('\n');
        }
    }
    for key in keys {
        batch.push_str(key);
        batch.push('\n');
    }
    file.write_all(batch.as_bytes())
}

#[cfg(test)]
mod append_keys_tests {
    use super::append_keys;

    #[test]
    fn keys_after_a_torn_one_start_on_their_own_line() {
        let path = std::env::temp_dir().join(format!("larp-append-keys-{}.txt", std::process::id()));
        std::fs::write(&path, "a\nb").unwrap();
        append_keys(&path, &["c".to_owned(), "d".to_owned()]).unwrap();
        append_keys(&path, &["e".to_owned()]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\nb\nc\nd\ne\n");
        let _ = std::fs::remove_file(&path);
    }
}

fn append_shaders(path: &Path, whole: u64, shaders: &[Arc<Shader>]) -> io::Result<u64> {
    append(path, whole, SHADERS_TAG, shaders.iter().map(|shader| shader.container.as_slice()))
}

/// Appends what was put aside and the files lack: the containers first,
/// so that the list names no shader the store has not. How many creations
/// it wrote and how many the list holds then; `None` with no cache folder
/// or nothing put aside. What a failed write leaves unwritten is put aside
/// again.
pub(crate) fn save() -> Option<io::Result<(usize, usize)>> {
    let dir = super::blobs::dir()?;
    // Held over the writes: one save at a time.
    let mut disk = DISK.lock().unwrap_or_else(|e| e.into_inner());
    save_to(dir, &mut disk, &NOTED, append_shaders)
}

fn save_to(
    dir: &Path,
    disk: &mut Option<Disk>,
    noted: &Mutex<Option<Noted>>,
    append_shaders: impl FnOnce(&Path, u64, &[Arc<Shader>]) -> io::Result<u64>,
) -> Option<io::Result<(usize, usize)>> {
    let (fresh, fresh_shaders, fresh_quads, fresh_drawn, fresh_depth) = {
        let mut noted = noted.lock().unwrap_or_else(|e| e.into_inner());
        let noted = noted.as_mut()?;
        (
            std::mem::take(&mut noted.fresh),
            std::mem::take(&mut noted.fresh_shaders),
            std::mem::take(&mut noted.fresh_quads),
            std::mem::take(&mut noted.fresh_drawn),
            std::mem::take(&mut noted.fresh_depth),
        )
    };
    // (the keys that draw to no target are small and written apart, after the
    // rest; one not written is put back for the next save)
    let depth_back = |depth: Vec<String>| {
        if !depth.is_empty()
            && let Some(noted) = noted.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        {
            noted.fresh_depth.extend(depth);
        }
    };
    if fresh.is_empty() && fresh_shaders.is_empty() && fresh_quads.is_empty() && fresh_drawn.is_empty() {
        depth_back(fresh_depth);
        return None;
    }
    let put_back = |new_shaders, new, new_quads: Vec<String>, new_drawn: Vec<String>| {
        if let Some(noted) = noted.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            noted.fresh_shaders.extend::<Vec<_>>(new_shaders);
            noted.fresh.extend::<Vec<_>>(new);
            noted.fresh_quads.extend(new_quads);
            noted.fresh_drawn.extend(new_drawn);
        }
    };
    let disk = match disk {
        Some(disk) => disk,
        slot => match Disk::read(dir) {
            Ok(index) => slot.insert(index),
            Err(error) => {
                put_back(fresh_shaders, fresh, fresh_quads, fresh_drawn);
                depth_back(fresh_depth);
                return Some(Err(error));
            }
        },
    };
    let new_shaders: Vec<_> = fresh_shaders.into_iter().filter(|s| !disk.shaders.contains(&s.hash)).collect();
    let new: Vec<_> = fresh.into_iter().filter(|(key, _)| !disk.keys.contains(key)).collect();
    let new_quads: Vec<_> = fresh_quads.into_iter().filter(|key| !disk.quads.contains(key)).collect();
    let new_drawn: Vec<_> = fresh_drawn.into_iter().filter(|key| !disk.drawn.contains(key)).collect();
    if !new_shaders.is_empty() {
        match append_shaders(&dir.join(SHADERS_FILE), disk.shaders_whole, &new_shaders) {
            Ok(whole) => {
                disk.shaders_whole = whole;
                disk.shaders.extend(new_shaders.iter().map(|s| s.hash.clone()));
            }
            Err(e) => {
                put_back(new_shaders, new, new_quads, new_drawn);
                depth_back(fresh_depth);
                return Some(Err(e));
            }
        }
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, new.iter().map(|(_, body)| body.as_slice())) {
            Ok(whole) => disk.whole = whole,
            Err(e) => {
                put_back(Vec::new(), new, new_quads, new_drawn);
                depth_back(fresh_depth);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    disk.keys.extend(new.into_iter().map(|(key, _)| key));
    if !new_quads.is_empty() {
        match append_keys(&dir.join(QUADS_FILE), &new_quads) {
            Ok(()) => disk.quads.extend(new_quads),
            Err(e) => {
                put_back(Vec::new(), Vec::new(), new_quads, new_drawn);
                depth_back(fresh_depth);
                return Some(Err(e));
            }
        }
    }
    if !new_drawn.is_empty() {
        let path = dir.join(DRAWN_FILE);
        let written = if disk.drawn.is_empty() {
            forget_old_runs(&path).and_then(|()| append_keys(&path, &[NEW_RUN.to_owned()]))
        } else {
            Ok(())
        };
        match written.and_then(|()| append_keys(&path, &new_drawn)) {
            Ok(()) => disk.drawn.extend(new_drawn),
            Err(e) => {
                put_back(Vec::new(), Vec::new(), Vec::new(), new_drawn);
                depth_back(fresh_depth);
                return Some(Err(e));
            }
        }
    }
    let mut new_depth: Vec<String> = fresh_depth.into_iter().filter(|key| !disk.depth.contains(key)).collect();
    new_depth.sort_unstable();
    new_depth.dedup();
    if !new_depth.is_empty() {
        match append_keys(&dir.join(DEPTH_FILE), &new_depth) {
            Ok(()) => disk.depth.extend(new_depth),
            Err(_) => depth_back(new_depth),
        }
    }
    Some(Ok((count, disk.keys.len())))
}

fn read_complete(input: &mut impl Read, bytes: &mut [u8]) -> io::Result<bool> {
    match input.read_exact(bytes) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// Hash the saved containers in place in the read buffer. Only complete
/// records advance the append boundary, even when a length was torn.
fn shader_index(path: &Path) -> io::Result<(HashSet<String>, u64)> {
    let mut shaders = HashSet::new();
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((shaders, 0)),
        Err(error) => return Err(error),
    };
    let mut reader = BufReader::with_capacity(CATALOG_BUFFER_CAPACITY, file);
    let mut tag = [0; SHADERS_TAG.len()];
    if !read_complete(&mut reader, &mut tag)? || &tag != SHADERS_TAG {
        return Ok((shaders, 0));
    }
    let mut whole = SHADERS_TAG.len() as u64;
    let mut length = [0; 4];
    while read_complete(&mut reader, &mut length)? {
        let len = u32::from_le_bytes(length);
        let mut left = len as usize;
        let mut hash = blake3::Hasher::new();
        while left > 0 {
            let bytes = reader.fill_buf()?;
            let count = left.min(bytes.len());
            if count == 0 {
                return Ok((shaders, whole));
            }
            hash.update(&bytes[..count]);
            reader.consume(count);
            left -= count;
        }
        shaders.insert(hash.finalize().to_hex()[..16].to_owned());
        whole += 4 + u64::from(len);
    }
    Ok((shaders, whole))
}

/// Visit only complete records, hashing each container once from its actual bytes.
fn visit_shaders<'a>(bytes: &'a [u8], mut visit: impl FnMut(blake3::Hash, &'a [u8])) -> u64 {
    if !bytes.starts_with(SHADERS_TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[SHADERS_TAG.len()..]);
    let mut whole = SHADERS_TAG.len();
    while let Some(container) = at.u32().and_then(|len| at.bytes(len as usize)) {
        whole += 4 + container.len();
        visit(blake3::hash(container), container);
    }
    whole as u64
}

pub(crate) fn container_bytes() -> Vec<u8> {
    super::blobs::dir().and_then(|dir| std::fs::read(dir.join(SHADERS_FILE)).ok()).unwrap_or_default()
}

/// The listed thread owns this index. Many recipes name the same shader: a
/// repeat should neither hash its bytes again nor contend with live creations.
pub(crate) struct ListedShaders<'a>(HashMap<String, (blake3::Hash, &'a [u8], Option<Arc<Shader>>)>);

impl<'a> ListedShaders<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        let mut entries = HashMap::new();
        visit_shaders(bytes, |full, container| {
            entries.insert(full.to_hex()[..16].to_owned(), (full, container, None));
        });
        Self(entries)
    }

    pub(crate) fn resolve(&mut self, stage: &'static str, short: &str) -> Option<Arc<Shader>> {
        let (full, bytes, held) = self.0.get_mut(short)?;
        Some(held.get_or_insert_with(|| super::shader_hashed(stage, bytes, *full)).clone())
    }
}

/// The keys of the pipelines a draw of some run asked a quad mask variant
/// of.
pub(crate) fn quads() -> HashSet<String> {
    super::blobs::dir().map_or_else(HashSet::new, |dir| read_keys(&dir.join(QUADS_FILE)))
}

fn read_keys(path: &Path) -> HashSet<String> {
    let listed = std::fs::read_to_string(path).unwrap_or_default();
    listed.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// How many of the pipelines earlier runs drew with are kept from their
/// making on ([`drawn_before`]) unless `LARP_KEEP_DRAWN` says another
/// number (0: none). Their programs stay in the driver's shader memory,
/// 512 MiB by its default, beside the title's 2,670 compute pipelines (395
/// MiB of blobs, which hold more than the programs), and a full one ends in
/// a removed device. A play that ended with 2,757 graphics ones made beside
/// them (07/12) is what is known to fit.
const KEEP_DRAWN: usize = 2500;

/// The driver's shader memory for this program, in MiB, as its NVIDIA
/// profile sets it (`larp nv-profile`); unset: not known, or the driver's
/// default of 512 MiB ([`configure_shader_heap`]).
static SHADER_HEAP_MB: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();

/// Says the driver's shader memory for this program, before any pipeline
/// is made: with 1 GiB or more, more of the pipelines earlier runs drew
/// with are kept ([`keep_drawn`]).
pub fn configure_shader_heap(mb: Option<u32>) {
    if SHADER_HEAP_MB.set(mb).is_ok() {
        tracing::info!(shader_heap_mb = mb, "pipelines: the driver's shader memory for this program");
    }
}

/// [`SHADER_HEAP_MB`] as said by [`configure_shader_heap`]: `None` if it was never said (no
/// query of the NVIDIA profile in this process), `Some(None)` if the profile does not set it.
pub(crate) fn shader_heap_mb() -> Option<Option<u32>> {
    SHADER_HEAP_MB.get().copied()
}

/// How many of the pipelines earlier runs drew with are kept: what
/// `LARP_KEEP_DRAWN` (`value`) says; else [`KEEP_DRAWN`] for each 512 MiB
/// of the driver's shader memory (`heap_mb`, set by `larp nv-profile`: 5,000
/// with 1 GiB, 10,000 with 2 GiB, which is every one the last eight plays
/// drew with: 4,219 on 11/12), unless `LARP_KEEP_DRAWN_HEAP=0` (`by_heap`
/// false). At the driver's default it stays [`KEEP_DRAWN`]. Each one past
/// it that a mesh draw of the view asks for is left out of the frames
/// until a worker has loaded it (`crate::draw`, `LARP_MESH_LATE`), 80 ms on
/// average and up to 1.1 s: in a long play on 11/12 (`kept=2500`), 1,393 of
/// the 2,649 pipelines drawn with and not kept were known from earlier runs,
/// and the objects with them (trees, bushes, a new level of detail) showed
/// some frames late, every start anew. Ported in spirit from larpcity's
/// `drawn_before` (GPL-3.0-or-later), which keeps every one drawn with:
/// there the commit guard is the only bound, as here beside this one.
fn keep_drawn(value: Option<&str>, heap_mb: Option<u32>, by_heap: bool) -> usize {
    if let Some(most) = value.and_then(|v| v.trim().parse().ok()) {
        return most;
    }
    match heap_mb {
        Some(mb) if by_heap && mb >= 1024 => KEEP_DRAWN.saturating_mul((mb / 512) as usize),
        _ => KEEP_DRAWN,
    }
}

/// The value of `LARP_KEEP_DRAWN_HEAP`: on unless `0`.
fn parse_keep_drawn_heap(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

/// How many plays [`last_runs`] goes back.
const PLAYS: usize = 8;
/// A run that drew with fewer pipelines did not get far past the menu: it
/// is no play, and does not push one out of [`last_runs`].
const PLAY: usize = 500;

/// The runs of a [`DRAWN_FILE`], the newest first, back to the last
/// [`PLAYS`] plays: the keys of each, with how many plays came after it.
fn last_runs(listed: &str) -> Vec<(usize, Vec<&str>)> {
    last_runs_with(listed, false)
}

/// [`last_runs`], with the lines that are no key (`@`, [`ENTRY_MARK`]) in
/// their place when `marks` (to write the runs anew, [`forget_old_runs`]).
fn last_runs_with(listed: &str, marks: bool) -> Vec<(usize, Vec<&str>)> {
    let mut runs = vec![Vec::new()];
    for line in listed.lines().map(str::trim).filter(|l| !l.is_empty() && (marks || !l.starts_with('@'))) {
        match runs.last_mut() {
            Some(run) if line != NEW_RUN => run.push(line),
            _ => runs.push(Vec::new()),
        }
    }
    let keys = |run: &Vec<&str>| run.iter().filter(|l| !l.starts_with('@')).count();
    let mut plays = 0;
    let newest_first = runs.into_iter().rev().filter(|run| keys(run) > 0);
    let aged = newest_first.map(|run| {
        let age = plays;
        plays += usize::from(keys(&run) >= PLAY);
        (age, run)
    });
    aged.take_while(|(age, _)| *age < PLAYS).collect()
}

/// The `most` keys of a [`DRAWN_FILE`] a start is likeliest to need: each
/// run that drew with a key counts for it, the last play most (the next one
/// goes on from there), the one before half as much, and so on; between
/// equals, the one asked for earlier in its last run.
#[cfg(test)]
fn most_used(listed: &str, most: usize) -> HashSet<String> {
    ranked(listed).into_iter().take(most).collect()
}

/// Every key of a [`DRAWN_FILE`]'s last runs, likeliest first ([`most_used`]).
fn ranked(listed: &str) -> Vec<String> {
    let mut counted: HashMap<&str, (f32, (usize, usize))> = HashMap::new();
    for (nth, (age, run)) in last_runs(listed).into_iter().enumerate() {
        let in_run: HashSet<&str> = run.iter().copied().collect();
        for key in in_run {
            counted.entry(key).or_insert((0.0, (nth, usize::MAX))).0 += 1.0 / (age + 1) as f32;
        }
        for (at, key) in run.into_iter().enumerate() {
            if let Some((_, place)) = counted.get_mut(key) {
                *place = (*place).min((nth, at));
            }
        }
    }
    let mut keys: Vec<_> = counted.into_iter().collect();
    keys.sort_by(|(_, a), (_, b)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    keys.into_iter().map(|(key, _)| key.to_owned()).collect()
}

/// `LARP_KEEP_ORDER=1` ([`drawn_before`]): of `ranked` (likeliest first),
/// the `most` kept are taken in this order: those that draw to no render
/// target (`depth`: shadows and depth, whose late load leaves a shadow out),
/// then those the last play loaded from their blob past the budget
/// (`late`, `tardios.txt`: proved needed, and late), then the likeliest.
/// (In the plan's order, the late ones after the likeliest, they would be
/// cut where they were cut before: they are the next ones of `ranked`.)
fn ordered(ranked: &[String], depth: &HashSet<String>, late: &HashSet<String>, most: usize) -> Vec<String> {
    let mut taken = HashSet::new();
    let tiers = [
        ranked.iter().filter(|k| depth.contains(*k)).collect::<Vec<_>>(),
        ranked.iter().filter(|k| late.contains(*k)).collect(),
        ranked.iter().collect(),
    ];
    let mut out = Vec::new();
    for key in tiers.into_iter().flatten() {
        if out.len() >= most {
            break;
        }
        if taken.insert(key.as_str()) {
            out.push(key.clone());
        }
    }
    out
}

/// The entry set of `listed` ([`ENTRY_MARK`]): the keys before the mark in
/// the newest two runs that have one.
fn entry_of(listed: &str) -> HashSet<String> {
    let mut runs: Vec<(Vec<&str>, bool)> = Vec::new();
    for line in listed.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if line == NEW_RUN {
            runs.push((Vec::new(), false));
        } else if let Some((run, marked)) = runs.last_mut() {
            if line == ENTRY_MARK {
                *marked = true;
            } else if !*marked && !line.starts_with('@') {
                run.push(line);
            }
        }
    }
    runs.iter().rev().filter(|(_, marked)| *marked).take(2).flat_map(|(run, _)| run.iter().map(|k| (*k).to_owned())).collect()
}

/// `LARP_PREP_ENTRY=1`: the keys the last plays' draws first asked for in
/// their world's first 90 s ([`entry_of`]).
pub(crate) fn entry_keys() -> HashSet<String> {
    super::blobs::dir()
        .map(|dir| entry_of(&std::fs::read_to_string(dir.join(DRAWN_FILE)).unwrap_or_default()))
        .unwrap_or_default()
}

/// Writes the [`DRAWN_FILE`] at `path` anew without the runs
/// [`last_runs`] leaves out, once they are most of it.
fn forget_old_runs(path: &Path) -> io::Result<()> {
    let listed = match std::fs::read_to_string(path) {
        Ok(listed) => listed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    // (the marks of the entry sets, `LARP_PREP_ENTRY=1`, stay where they were)
    let kept = last_runs_with(&listed, true);
    let lines: usize = kept.iter().map(|(_, run)| run.len()).sum();
    if listed.lines().count() <= 2 * (lines + kept.len()) {
        // A line a kill cut short is not to run into the next one.
        return if listed.is_empty() || listed.ends_with('\n') { Ok(()) } else { append_keys(path, &[]) };
    }
    let mut anew = String::new();
    for line in kept.iter().rev().flat_map(|(_, run)| std::iter::once(&NEW_RUN).chain(run)) {
        anew.push_str(line);
        anew.push('\n');
    }
    let beside = path.with_extension("tmp");
    std::fs::write(&beside, anew)?;
    std::fs::rename(&beside, path)
}

/// Whether the graphics pipeline with `key` is one of those the draws of
/// earlier runs asked for most ([`most_used`]): such a one is kept from its making on, before the title's world
/// shows, instead of being loaded from its blob by the first draw with it.
/// That load was taken for milliseconds; on an NVIDIA card (07/12, a 5090
/// Laptop, 1,028 mesh pipelines in fifteen minutes of play) it takes 80 ms
/// on average and up to 1.1 s, on the title's recording thread, and every
/// start paid it anew for the same pipelines.
pub(crate) fn drawn_before(key: &str) -> bool {
    drawn().kept.contains(key)
}

/// Whether the graphics pipeline with `key` is one earlier runs drew with
/// that is not kept ([`drawn_before`]): past the budget of those kept.
pub(crate) fn drawn_beyond_budget(key: &str) -> bool {
    let d = drawn();
    d.all.contains(key) && !d.kept.contains(key)
}

/// The drawn ones kept, and every one the last runs drew with.
struct Drawn {
    kept: HashSet<String>,
    all: HashSet<String>,
}

fn drawn() -> &'static Drawn {
    static DRAWN: std::sync::OnceLock<Drawn> = std::sync::OnceLock::new();
    DRAWN.get_or_init(|| {
        let heap_mb = SHADER_HEAP_MB.get().copied().flatten();
        let by_heap = parse_keep_drawn_heap(std::env::var("LARP_KEEP_DRAWN_HEAP").ok().as_deref());
        let most = keep_drawn(std::env::var("LARP_KEEP_DRAWN").ok().as_deref(), heap_mb, by_heap);
        let dir = super::blobs::dir();
        let listed = dir.map(|dir| std::fs::read_to_string(dir.join(DRAWN_FILE)).unwrap_or_default()).unwrap_or_default();
        let ranked = ranked(&listed);
        let order = std::env::var("LARP_KEEP_ORDER").is_ok_and(|v| v.trim() == "1");
        let (kept, depth_n, late_n): (HashSet<String>, usize, usize) = if order {
            let depth = dir.map(|d| read_keys(&d.join(DEPTH_FILE))).unwrap_or_default();
            let late = dir
                .map(|d| {
                    let text = std::fs::read_to_string(d.join(crate::prep::TARDIOS_FILE)).unwrap_or_default();
                    crate::prep::tardios_keys(&text, crate::prep::Tardio::DoBlobForaDoOrcamento, 1)
                })
                .unwrap_or_default();
            let kept = ordered(&ranked, &depth, &late, most);
            let depth_n = kept.iter().filter(|k| depth.contains(*k)).count();
            let late_n = kept.iter().filter(|k| late.contains(*k)).count();
            (kept.into_iter().collect(), depth_n, late_n)
        } else {
            (ranked.iter().take(most).cloned().collect(), 0, 0)
        };
        tracing::info!(
            kept = kept.len(),
            most,
            shader_heap_mb = heap_mb,
            by_heap,
            order,
            kept_depth = depth_n,
            kept_late = late_n,
            "pipelines: those earlier runs drew with are kept from the start (LARP_KEEP_DRAWN, LARP_KEEP_DRAWN_HEAP, LARP_KEEP_ORDER)"
        );
        Drawn { kept, all: ranked.into_iter().collect() }
    })
}

/// One creation read back from the file.
pub(crate) struct Listed {
    /// Stage and container hash, as `Shader` has them.
    pub(crate) shaders: Vec<(&'static str, String)>,
    /// A stream's subobjects, type and data; `None` if it was no stream.
    state: Option<Vec<(u32, Vec<u8>)>>,
}

impl Listed {
    /// The graphics state the title's call made of these subobjects.
    pub(crate) fn graphics(&self) -> Option<Box<GraphicsState>> {
        let mut graphics = Box::new(GraphicsState::default());
        for (kind, data) in self.state.as_ref()? {
            if *kind == INPUT_LAYOUT {
                let Some((names, elements)) = input_layout(data) else { continue };
                let layout =
                    D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: elements.as_ptr(), NumElements: elements.len() as u32 };
                let mut subobject = [0u64; 3];
                subobject[0] = u64::from(*kind);
                // SAFETY: the layout fits at +8 of the 24 bytes; the state
                // copies the elements and their names (`names` and
                // `elements` live until after the call).
                unsafe {
                    subobject.as_mut_ptr().cast::<u8>().add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().write_unaligned(layout);
                    graphics.read(*kind, subobject.as_ptr().cast());
                }
                drop(names);
            } else {
                // The type, then the data as the title had it at +4; the
                // room of the largest subobject, so a short record reads
                // zeros.
                let mut subobject = [0u8; 4 + 336];
                subobject[..4].copy_from_slice(&kind.to_le_bytes());
                let len = data.len().min(336);
                subobject[4..4 + len].copy_from_slice(&data[..len]);
                // SAFETY: a whole subobject of any type the state reads.
                unsafe { graphics.read(*kind, subobject.as_ptr()) };
            }
        }
        Some(graphics)
    }

    /// The key the title pipeline has across runs (`make::key_of`).
    pub(crate) fn key(&self) -> String {
        super::make::key_of(self.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), self.graphics().as_deref())
    }
}

/// An input layout's names and elements from a record's data.
fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }
}

/// One record's body.
fn listed(body: &[u8]) -> Option<Listed> {
    let mut at = Reader(body);
    let mut shaders = Vec::new();
    for _ in 0..at.u8()? {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    let state = match at.u8()? {
        0 => None,
        _ => {
            let mut state = Vec::new();
            while !at.0.is_empty() {
                let kind = at.u32()?;
                let len = at.u32()? as usize;
                state.push((kind, at.bytes(len)?.to_vec()));
            }
            Some(state)
        }
    };
    Some(Listed { shaders, state })
}

// Ported from larpcity 2d63411 (GPL-3.0-or-later, nvdw1).
/// Visits each valid recipe in file order, returning the append boundary.
/// Process one at a time so the decoded graphics state of every earlier
/// recipe does not accumulate while the pending pipelines are made.
fn visit_listed(bytes: &[u8], mut visit: impl FnMut(Listed)) -> u64 {
    if !bytes.starts_with(TAG) {
        return 0;
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some(record) = at.u32().and_then(|len| Some((len, at.bytes(len as usize)?))).and_then(|(len, body)| {
        listed(body).map(|l| (len, l))
    }) {
        whole += 4 + record.0 as usize;
        visit(record.1);
    }
    whole as u64
}

#[cfg(test)]
fn parse(bytes: &[u8]) -> (Vec<Listed>, u64) {
    let mut records = Vec::new();
    let whole = visit_listed(bytes, |record| records.push(record));
    (records, whole)
}

/// Visits every saved creation, or nothing without a catalog file.
pub(crate) fn visit_list(visit: impl FnMut(Listed)) {
    if let Some(bytes) = super::blobs::dir().and_then(|dir| std::fs::read(dir.join(FILE)).ok()) {
        visit_listed(&bytes, visit);
    }
}

#[cfg(test)]
#[path = "created/tests.rs"]
mod registration_tests;

#[cfg(test)]
#[path = "created/retry_tests.rs"]
mod retry_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visiting_recipes_stops_at_the_start_of_a_bad_record() {
        let recipe = [0, 0];
        let mut file = TAG.to_vec();
        file.extend_from_slice(&2u32.to_le_bytes());
        file.extend_from_slice(&recipe);
        let whole = file.len() as u64;
        for body in [&[1, 255][..], &recipe] {
            file.extend_from_slice(&(body.len() as u32).to_le_bytes());
            file.extend_from_slice(body);
        }
        let mut visited = 0;
        assert_eq!(visit_listed(&file, |_| visited += 1), whole);
        assert_eq!(visited, 1);
        assert_eq!(visit_listed(b"wrong tag", |_| panic!("unexpected recipe")), 0);
    }

    #[test]
    #[ignore = "offline timing: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_catalog_peak() {
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let bytes = std::fs::read(dir.join(FILE)).unwrap();
        let capacity = |record: &Listed| {
            record.shaders.capacity() * std::mem::size_of::<(&str, String)>()
                + record.shaders.iter().map(|(_, hash)| hash.capacity()).sum::<usize>()
                + record.state.as_ref().map_or(0, |state| {
                    state.capacity() * std::mem::size_of::<(u32, Vec<u8>)>()
                        + state.iter().map(|(_, data)| data.capacity()).sum::<usize>()
                })
        };
        let mut expected = None;
        for visit in [false, true, true, false] {
            let start = std::time::Instant::now();
            let mut count = 0;
            let mut hash = blake3::Hasher::new();
            let mut largest = 0;
            let mut total = 0;
            let mut consume = |record: &Listed| {
                count += 1;
                hash.update(record.key().as_bytes());
                let bytes = capacity(record);
                total += bytes;
                largest = largest.max(bytes);
            };
            let (whole, slots) = if visit {
                (visit_listed(&bytes, |record| consume(&record)), 1)
            } else {
                let (records, whole) = parse(&bytes);
                records.iter().for_each(consume);
                (whole, records.capacity())
            };
            let peak = slots * std::mem::size_of::<Listed>() + if visit { largest } else { total };
            assert!(count > 0);
            let result = (count, whole, hash.finalize());
            assert_eq!(*expected.get_or_insert(result), result);
            println!("catalog visit={visit}: {count} recipes, {peak} recipe bytes live, {} ms", start.elapsed().as_millis());
        }
    }

    #[test]
    fn more_drawn_keys_are_kept_with_a_larger_shader_heap() {
        // The driver's default (or no NVIDIA driver): the limit stays.
        assert_eq!(keep_drawn(None, None, true), KEEP_DRAWN);
        assert_eq!(keep_drawn(None, Some(512), true), KEEP_DRAWN);
        assert_eq!(keep_drawn(None, Some(768), true), KEEP_DRAWN);
        // `larp nv-profile`: one limit for each 512 MiB.
        assert_eq!(keep_drawn(None, Some(1024), true), 2 * KEEP_DRAWN);
        assert_eq!(keep_drawn(None, Some(2048), true), 4 * KEEP_DRAWN);
        assert_eq!(keep_drawn(None, Some(4096), true), 8 * KEEP_DRAWN);
        // `LARP_KEEP_DRAWN_HEAP=0`, and `LARP_KEEP_DRAWN` over both.
        assert_eq!(keep_drawn(None, Some(2048), false), KEEP_DRAWN);
        assert_eq!(keep_drawn(Some("3000"), Some(2048), true), 3000);
        assert_eq!(keep_drawn(Some("all"), Some(2048), true), 4 * KEEP_DRAWN);
        assert!(parse_keep_drawn_heap(None));
        assert!(parse_keep_drawn_heap(Some("1")));
        assert!(!parse_keep_drawn_heap(Some(" 0")));
    }

    #[test]
    fn the_most_used_drawn_keys_are_kept_up_to_the_limit() {
        let set = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<HashSet<_>>();
        // One run, with a line twice and one of another editor's: all of them, or the first.
        assert_eq!(most_used("a\nb\n\nc\r\nb\n", 10), set(&["a", "b", "c"]));
        assert_eq!(most_used("a\nb\nc\n", 2), set(&["a", "b"]));
        assert_eq!(most_used("a\nb\n", 0), set(&[]));
        assert_eq!(most_used("", 5), set(&[]));
        // What every run draws with stays, however old; of the rest, the last run's.
        assert_eq!(most_used("menu\nold\n#\nnew\nmenu\n", 2), set(&["menu", "new"]));
        assert_eq!(keep_drawn(None, None, true), KEEP_DRAWN);
        assert_eq!(keep_drawn(Some("0"), None, true), 0);
        assert_eq!(keep_drawn(Some(" 900 "), None, true), 900);
        assert_eq!(keep_drawn(Some("all"), None, true), KEEP_DRAWN);
    }

    /// A run of `keys` keys named after `name`.
    fn run(name: &str, keys: usize) -> String {
        (0..keys).fold(format!("{NEW_RUN}\n"), |run, key| format!("{run}{name}-{key}\n"))
    }

    #[test]
    fn plays_age_and_visits_to_the_menu_do_not() {
        let play = run("world", PLAY);
        let menus: String = (0..40).map(|_| run("menu", 3)).collect();
        let kept = most_used(&format!("{play}{menus}"), usize::MAX);
        assert_eq!(kept.len(), PLAY + 3);
        // Its place among the plays decides what a key counts.
        let plays: String = (0..PLAYS).map(|n| run(&format!("play{n}"), PLAY)).collect();
        let kept = most_used(&format!("{play}{plays}"), PLAY);
        assert!(kept.iter().all(|key| key.starts_with(&format!("play{}-", PLAYS - 1))), "{kept:?}");
        assert!(!most_used(&format!("{play}{plays}"), usize::MAX).contains("world-0"));
    }

    #[test]
    fn a_drawn_key_is_saved_once_in_every_run() {
        let scratch = registration_tests::TestDir::new();
        let dir = scratch.0.as_path();
        let drawn = |keys: &[&str]| {
            Mutex::new(Some(Noted { fresh_drawn: keys.iter().map(|k| (*k).to_owned()).collect(), ..Noted::default() }))
        };
        let file = || std::fs::read_to_string(dir.join(DRAWN_FILE)).unwrap();
        let mut disk = None;
        assert_eq!(save_to(dir, &mut disk, &drawn(&["k1", "k2"]), append_shaders).unwrap().unwrap(), (0, 0));
        assert_eq!(save_to(dir, &mut disk, &drawn(&["k2", "k3"]), append_shaders).unwrap().unwrap(), (0, 0));
        assert_eq!(file(), "#\nk1\nk2\nk3\n");
        // The next run: a new index of the files.
        let mut disk = None;
        assert_eq!(save_to(dir, &mut disk, &drawn(&["k2", "k4"]), append_shaders).unwrap().unwrap(), (0, 0));
        assert_eq!(file(), "#\nk1\nk2\nk3\n#\nk2\nk4\n");
        assert!(save_to(dir, &mut disk, &drawn(&[]), append_shaders).is_none());
    }

    #[test]
    fn old_runs_are_forgotten_once_they_are_most_of_the_file() {
        let scratch = registration_tests::TestDir::new();
        let path = scratch.0.join(DRAWN_FILE);
        forget_old_runs(&path).unwrap();
        assert!(!path.exists());
        let plays = |from: usize, to: usize| (from..to).map(|n| run(&format!("play{n}"), PLAY)).collect::<String>();
        // A line cut short is ended, and nothing else changes.
        std::fs::write(&path, plays(0, 2 * PLAYS) + "cut").unwrap();
        forget_old_runs(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), plays(0, 2 * PLAYS) + "cut\n");
        std::fs::write(&path, plays(0, 2 * PLAYS + 1)).unwrap();
        forget_old_runs(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), plays(PLAYS + 1, 2 * PLAYS + 1));
    }

    #[test]
    fn old_runs_forgotten_keep_the_entry_marks() {
        let scratch = registration_tests::TestDir::new();
        let path = scratch.0.join(DRAWN_FILE);
        // A play whose first 90 s end after its tenth key ([`ENTRY_MARK`]).
        let marked = |n: usize| {
            let play = run(&format!("play{n}"), PLAY);
            let (head, tail) = play.split_at(play.match_indices('\n').nth(10).map_or(play.len(), |(i, _)| i + 1));
            format!("{head}{ENTRY_MARK}\n{tail}")
        };
        let plays: String = (0..2 * PLAYS + 1).map(marked).collect();
        let entry = entry_of(&plays);
        assert_eq!(entry.len(), 20, "the newest two marked runs, ten keys each");
        std::fs::write(&path, &plays).unwrap();
        forget_old_runs(&path).unwrap();
        let anew = std::fs::read_to_string(&path).unwrap();
        // The old runs are gone, the kept ones as they were, with their marks.
        assert_eq!(anew, (PLAYS + 1..2 * PLAYS + 1).map(marked).collect::<String>());
        assert_eq!(entry_of(&anew), entry);
        assert_eq!(ranked(&anew), ranked(&plays));
    }

    #[test]
    fn listed_shaders_share_live_creations_and_ignore_a_torn_last_record() {
        let data = b"synthetic listed shader";
        let mut file = SHADERS_TAG.to_vec();
        file.extend_from_slice(&(data.len() as u32).to_le_bytes());
        file.extend_from_slice(data);
        let whole = file.len();
        file.extend_from_slice(&12u32.to_le_bytes());
        file.push(9);
        let mut count = 0;
        assert_eq!(visit_shaders(&file, |_, _| count += 1), whole as u64);
        assert_eq!(count, 1);
        let live = super::super::shader("pixel", data);
        let mut stored = ListedShaders::new(&file);
        assert!(stored.resolve("pixel", "not in the file").is_none());
        for _ in 0..2 { assert!(Arc::ptr_eq(&live, &stored.resolve("pixel", &live.hash).unwrap())); }
    }

    #[test]
    #[ignore = "offline timing: LARP_LIST_BENCH_DIR is a private, populated pipeline cache"]
    fn compare_listed_shader_resolution() {
        use std::time::Instant;
        let Some(dir) = std::env::var_os("LARP_LIST_BENCH_DIR").map(std::path::PathBuf::from) else { return };
        let recipes = parse(&std::fs::read(dir.join(FILE)).unwrap()).0;
        let bytes = std::fs::read(dir.join(SHADERS_FILE)).unwrap();
        let mut expected = None;
        for fast in [false, true, true, false] {
            let began = Instant::now();
            let mut stored = ListedShaders::new(&bytes);
            let mut used = 0;
            let mut fingerprint = blake3::Hasher::new();
            for r in &recipes {
                for (stage, short) in &r.shaders {
                    let s = if fast { stored.resolve(stage, short).unwrap() }
                        else { super::super::shader(stage, stored.0.get(short).unwrap().1) };
                    fingerprint.update(s.stage.as_bytes());
                    fingerprint.update(s.hash.as_bytes());
                    used += 1;
                }
            }
            let digest = fingerprint.finalize();
            assert_eq!(expected.get_or_insert(digest), &digest);
            println!("listed resolver cached={fast} records={} references={used} containers={} ms={:.2}", recipes.len(), stored.0.len(), began.elapsed().as_secs_f64() * 1000.0);
        }
    }

    #[test]
    fn old_list_without_marker_reads_same() {
        let set = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<HashSet<_>>();
        let old = "#\nmenu\nold\n#\nnew\nmenu\n";
        let marked = "#\nmenu\nold\n#\nnew\n@mundo+90\nmenu\n";
        // The mark is no key, and a list with it keeps what one without keeps.
        assert_eq!(most_used(old, 10), most_used(marked, 10));
        assert_eq!(ranked(old), ranked(marked));
        assert!(!most_used(marked, 10).contains(ENTRY_MARK));
        assert_eq!(last_runs(marked), last_runs(old));
        // A list without a mark has no entry set.
        assert!(entry_of(old).is_empty());
        assert_eq!(entry_of(marked), set(&["new"]));
    }

    #[test]
    fn the_entry_set_is_the_newest_two_marked_runs_before_their_mark() {
        let set = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<HashSet<_>>();
        let list = "#\na\n@mundo+90\nz\n#\nb\n@mundo+90\ny\n#\nmenu\n#\nc\nd\n@mundo+90\nx\n";
        assert_eq!(entry_of(list), set(&["b", "c", "d"]));
    }

    #[test]
    fn keep_order_takes_depth_then_late_then_the_likeliest() {
        let s = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        let set = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<HashSet<_>>();
        let ranked = s(&["a", "b", "c", "d", "e", "f"]);
        assert_eq!(ordered(&ranked, &set(&[]), &set(&[]), 3), s(&["a", "b", "c"]));
        assert_eq!(ordered(&ranked, &set(&["e"]), &set(&["f"]), 3), s(&["e", "f", "a"]));
        // A key in both tiers is taken once; one not in the runs is not taken.
        assert_eq!(ordered(&ranked, &set(&["d", "zz"]), &set(&["d", "c"]), 4), s(&["d", "c", "a", "b"]));
        assert_eq!(ordered(&ranked, &set(&["a"]), &set(&[]), 0), s(&[]));
        assert_eq!(ordered(&ranked, &set(&[]), &set(&[]), 99).len(), 6);
    }

    #[test]
    fn depth_keys_are_saved_once_beside_the_drawn() {
        let scratch = registration_tests::TestDir::new();
        let dir = scratch.0.as_path();
        let noted = |drawn: &[&str], depth: &[&str]| {
            Mutex::new(Some(Noted {
                fresh_drawn: drawn.iter().map(|k| (*k).to_owned()).collect(),
                fresh_depth: depth.iter().map(|k| (*k).to_owned()).collect(),
                ..Noted::default()
            }))
        };
        let mut disk = None;
        save_to(dir, &mut disk, &noted(&["k1", "k2"], &["k2"]), append_shaders).unwrap().unwrap();
        save_to(dir, &mut disk, &noted(&["k3"], &["k2", "k3"]), append_shaders).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(DEPTH_FILE)).unwrap(), "k2\nk3\n");
        let mut disk = None;
        save_to(dir, &mut disk, &noted(&["k4"], &["k3"]), append_shaders).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(dir.join(DEPTH_FILE)).unwrap(), "k2\nk3\n");
        // The mark is saved in the drawn list as a line of its own.
        save_to(dir, &mut disk, &noted(&[ENTRY_MARK], &[]), append_shaders).unwrap().unwrap();
        assert!(std::fs::read_to_string(dir.join(DRAWN_FILE)).unwrap().ends_with("k4\n@mundo+90\n"));
    }
}
