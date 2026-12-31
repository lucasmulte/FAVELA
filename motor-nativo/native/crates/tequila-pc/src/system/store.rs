//! Textures as they are once unpacked, kept from one run of the game to the next (docs/PC_SYSTEM.md, "Files"): reading them again is quicker than
//! unpacking them.
//!
//! Two files. `data.bin` has them one behind the other, each with a head: a mark, the length of the file's name, what was asked for ([`Key`]),
//! the name. `index.bin` has an entry of a fixed size for each: the key, where it begins, three lengths and sums, and a sum over the entry. It is
//! written behind the data, so whatever the program was doing when it ended, an entry is whole or it is none. Both begin with sixteen letters and
//! a sum over the unpacking code and its tables: with another one, they start anew.
//!
//! When there is no more room for data, by its own bound or on the disk ([`has_room`]), it goes on over what was not used for the longest time. It
//! does so by stretches of 256 MiB: what lies in one was written together, and is mostly used together. A run begins with the order in which they
//! were written.
//!
//! A store that is small, or a PC with little memory, would then write all day long: from three fifths of the room on, what is large is kept only
//! when it is unpacked a second time in a run. (That rule and the stretches are from Tequila's `crates/larp-hle/src/modules/dstorage/store.rs`,
//! GPL-3.0-or-later. `LARP_DSTORAGE_TWO_HIT`: 0 never, 1 always.)

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::OpenOptions;
use std::hash::{BuildHasherDefault, Hasher};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, RwLock};
use std::time::Duration;

use larp_formats::bcpack;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use zlib_rs::crc32::crc32;

use super::files::File;
use super::Patience;
use super::saves::{has_room, stays};

const LETTERS: &[u8; 16] = b"larp dstorage\0\0\0";
/// How the two files are laid out.
const LAYOUT: u32 = 1;
const START: usize = 48;
const KEY: usize = 48;
/// A key, where it begins, the lengths of name and texture, the texture's sum, the entry's own.
const ENTRY: usize = KEY + 8 + 4 * 4;
const MARK: u32 = u32::from_le_bytes(*b"LDSR");
/// The mark, the name's length, the key.
const HEAD: usize = 4 + 4 + KEY;
/// Stack buffer size for direct entry header reads (`TEQUILA_STORE_DIRECT_READ`).
const STACK_HEAD: usize = 512;
/// So many bytes may wait to be written. What is more is not kept.
const WAITING: usize = 64 << 20;

/// `TEQUILA_STORE_DIRECT_READ=0` disables direct stack-header + direct-to-`out` payload reads in
/// [`Store::get_with`], falling back to intermediate `Vec<u8>` reads. Default ON (Tier 0).
fn direct_read_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::fps::enabled("TEQUILA_STORE_DIRECT_READ", larp_core::fps::Tier::Tier0, true))
}

/// Multiplicative folding hasher matching `render::fast::Sum` for internal non-adversarial store keys
/// (`render::fast` is module-private to `render`).
#[derive(Clone, Copy)]
struct FastSum(u64);

impl Default for FastSum {
    #[inline]
    fn default() -> Self {
        Self(0x243f_6a88_85a3_08d3)
    }
}

impl FastSum {
    #[inline]
    fn add(&mut self, word: u64) {
        let product = u128::from(self.0 ^ word) * 0x9e37_79b9_7f4a_7c15;
        self.0 = product as u64 ^ (product >> 64) as u64;
    }
}

impl Hasher for FastSum {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !rest.is_empty() {
            let mut tail = [0u8; 8];
            tail[..rest.len()].copy_from_slice(rest);
            self.add(u64::from_le_bytes(tail));
        }
    }

    #[inline]
    fn write_u8(&mut self, n: u8) {
        self.add(u64::from(n));
    }

    #[inline]
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.add(n);
    }

    #[inline]
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastSum>>;

/// With less than this it does not go on over what it has when the disk is full: it would be gone before it is of use.
const WORTH: u64 = 1 << 30;
/// So much of the disk stays free, if the player says nothing else (`LARP_KEEP_MIN_FREE_MB`). The classic version leaves 4 GiB, but the disk may be the one
/// Windows is on, and a full one is worse than a texture that is unpacked again. (Tests write little, and to any disk.)
const LEAVES: u64 = if cfg!(test) { 4 << 30 } else { 40 << 30 };
/// How many bytes are given up together. (Of a small store a quarter.)
const STRETCH: u64 = 256 << 20;

/// What was asked for: which file as it was then, where, and what became of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Key([u8; KEY]);

impl Key {
    pub(super) fn new(file: &File, at: u64, stored: u32, bytes: u32, format: u8) -> Key {
        let name = file.name.bytes().fold(0xCBF2_9CE4_8422_2325, |sum: u64, byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3));
        let mut key = [0; KEY];
        for (place, word) in key[..32].chunks_exact_mut(8).zip([name, file.bytes, file.time, at]) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        for (place, word) in key[32..].chunks_exact_mut(4).zip([stored, 0, bytes, u32::from(format) << 1]) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        Key(key)
    }
}

/// Where a texture lies in the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    at: u64,
    name: u32,
    bytes: u32,
    sum: u32,
}

impl Place {
    /// With its head.
    fn all(&self) -> usize {
        HEAD + self.name as usize + self.bytes as usize
    }

    fn entry(&self, key: &Key) -> [u8; ENTRY] {
        let mut entry = [0; ENTRY];
        entry[..KEY].copy_from_slice(&key.0);
        entry[KEY..KEY + 8].copy_from_slice(&self.at.to_le_bytes());
        for (place, word) in entry[KEY + 8..].chunks_exact_mut(4).zip([self.name, self.bytes, self.sum]) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        let sum = crc32(0, &entry[..ENTRY - 4]);
        entry[ENTRY - 4..].copy_from_slice(&sum.to_le_bytes());
        entry
    }

    /// Nothing: this is no whole entry.
    fn of(entry: &[u8]) -> Option<(Key, Place)> {
        let word = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap_or_default());
        let place = Place { at: u64::from(word(KEY)) | u64::from(word(KEY + 4)) << 32, name: word(KEY + 8), bytes: word(KEY + 12), sum: word(KEY + 16) };
        (crc32(0, &entry[..ENTRY - 4]) == word(ENTRY - 4)).then_some((Key(entry[..KEY].try_into().ok()?), place))
    }

    fn head(&self, key: &Key, name: &str) -> Vec<u8> {
        [&MARK.to_le_bytes(), &self.name.to_le_bytes(), &key.0[..], name.as_bytes()].concat()
    }

    fn head_matches(&self, key: &Key, name: &str, bytes: &[u8]) -> bool {
        bytes.len() == HEAD + name.len()
            && bytes[..4] == MARK.to_le_bytes()
            && bytes[4..8] == self.name.to_le_bytes()
            && bytes[8..HEAD] == key.0
            && &bytes[HEAD..] == name.as_bytes()
    }
}

/// One to be written.
struct New {
    key: Key,
    name: Box<str>,
    bytes: Vec<u8>,
}

/// The two files, and where in each the next one goes.
struct Files {
    data: std::fs::File,
    index: std::fs::File,
    ends: [u64; 2],
    /// So far the data may go on from there.
    until: u64,
    laid: Laid,
}

/// When something of each stretch of the data was used last. (Not in hours: in uses.)
struct Used {
    stretch: u64,
    last: Box<[AtomicU64]>,
    now: AtomicU64,
}

impl Used {
    fn new(most: u64) -> Used {
        let stretch = STRETCH.min(most / 4).max(1);
        Used { stretch, last: (0..most.div_ceil(stretch)).map(|_| AtomicU64::new(0)).collect(), now: AtomicU64::new(1) }
    }

    fn at(&self, at: u64) {
        if let Some(last) = self.last.get((at / self.stretch) as usize) {
            last.store(self.now.fetch_add(1, Relaxed), Relaxed);
        }
    }

    /// It may reach into the next stretch.
    fn all_of(&self, place: Place) {
        self.at(place.at);
        self.at(place.at + place.all() as u64 - 1);
    }

    /// Of those that lie before `end`, from where to where so many bytes go over what was not used for the longest time. Not where `now` is, if there is
    /// another place.
    fn oldest(&self, bytes: u64, now: u64, end: u64) -> Option<(u64, u64)> {
        let (n, all) = (bytes.div_ceil(self.stretch).max(1) as usize, end.div_ceil(self.stretch).min(self.last.len() as u64) as usize);
        let here = (now / self.stretch) as usize;
        let last = |from: usize| self.last[from..from + n].iter().map(|last| last.load(Relaxed)).max();
        let place = |from: usize| ((from as u64 * self.stretch).max(START as u64), ((from + n) as u64 * self.stretch).min(end));
        let fits = |&from: &usize| place(from).0 + bytes <= place(from).1;
        (0..(all + 1).checked_sub(n)?).filter(fits).min_by_key(|&from| ((from..from + n).contains(&here), last(from))).map(place)
    }
}

/// What lies where in the data: from its place to its end, and whose it is.
#[derive(Default)]
struct Laid(BTreeMap<u64, (u64, Key)>);

impl Laid {
    /// Something is written there: what had a part of it is gone.
    fn over(&mut self, from: u64, to: u64) -> Vec<(u64, Key)> {
        // (None lies over another, so those that reach into it are the last ones that begin before its end.)
        let gone: Vec<_> = self.0.range(..to).rev().take_while(|(_, of)| of.0 > from).map(|(&at, of)| (at, of.1)).collect();
        for (at, _) in &gone {
            self.0.remove(at);
        }
        gone
    }

    fn end(&self) -> u64 {
        self.0.last_key_value().map_or(START as u64, |(_, of)| of.0)
    }
}

/// What has been unpacked once in this run, as far as it is remembered. And whether that counts in any store, or only when the disk is full.
struct Once(Box<[AtomicU64]>, bool);

impl Once {
    const PLACES: usize = 1 << 16;
    /// Less than this is always kept.
    const SMALL: usize = 64 << 10;

    fn new(on: bool) -> Once {
        Once((0..Self::PLACES).map(|_| AtomicU64::new(0)).collect(), on)
    }

    fn never() -> Once {
        Once(Box::default(), false)
    }

    fn asked(most: u64) -> Once {
        let little = || {
            let mut all = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            // SAFETY: a place of the right size.
            let known = unsafe { GlobalMemoryStatusEx(&mut all) } != 0;
            known && all.ullTotalPhys.div_ceil(1 << 30) <= 24
        };
        match std::env::var("LARP_DSTORAGE_TWO_HIT").unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" | "yes" => Once::new(true),
            "0" | "off" | "false" | "no" => Once::never(),
            _ => Once::new(most <= 32 << 30 || little()),
        }
    }

    /// Whether it was before. From now on it was.
    fn again(&self, key: &Key) -> bool {
        let sum = key.0.iter().fold(0xCBF2_9CE4_8422_2325, |sum: u64, &byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)) | 1;
        self.0[(sum >> 32) as usize % self.0.len()].swap(sum, Relaxed) == sum
    }
}

/// Those that wait, and how many bytes they have.
#[derive(Default)]
struct Queue {
    new: VecDeque<New>,
    bytes: usize,
}

pub(super) struct Store {
    /// The data once more, for reading.
    data: File,
    known: RwLock<FastMap<Key, Place>>,
    queue: Mutex<Queue>,
    more: Condvar,
    files: Mutex<Files>,
    /// So many bytes of data, and no more.
    most: u64,
    /// So many bytes of the disk stay free of it.
    stays: u64,
    /// So many it has.
    has: AtomicU64,
    /// The disk has no room for more.
    full: AtomicBool,
    used: Used,
    once: Once,
    folder: PathBuf,
    new: AtomicU64,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

/// How both files begin.
fn start() -> [u8; START] {
    let mut sum = blake3::Hasher::new();
    sum.update(&LAYOUT.to_le_bytes());
    for part in *bcpack::IDENTITY {
        sum.update(&(part.len() as u64).to_le_bytes());
        sum.update(part);
    }
    sum.update(&[u8::from(bcpack::old_bc7_reading())]);
    let mut start = [0; START];
    start[..16].copy_from_slice(LETTERS);
    start[16..].copy_from_slice(sum.finalize().as_bytes());
    start
}

fn write_at(file: &std::fs::File, mut bytes: &[u8], mut at: u64) -> io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at)? {
            0 => return Err(io::ErrorKind::WriteZero.into()),
            n => {
                bytes = &bytes[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

/// These are written over. (Unless one has another place by now.)
fn forget(known: &mut FastMap<Key, Place>, gone: Vec<(u64, Key)>) {
    for (at, key) in gone {
        if known.get(&key).is_some_and(|place| place.at == at) {
            known.remove(&key);
        }
    }
}

impl Store {
    /// The one in this folder, with at most so many bytes of data.
    pub(super) fn open(folder: &Path, most: u64) -> io::Result<Store> {
        std::fs::create_dir_all(folder)?;
        const SHARE_READ: u32 = 1;
        // (No second program writes to it. Who only looks at it is soon through.)
        let patience = Patience::of(Duration::from_secs(2));
        let file = |name: &str| OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(SHARE_READ).open(folder.join(name));
        let open = |name: &str| patience.with(|| file(name));
        let (data, index) = (open("data.bin")?, open("index.bin")?);
        let path: Vec<u16> = folder.join("data.bin").as_os_str().encode_wide().chain([0]).collect();
        let begin = |file: &std::fs::File| {
            let mut found = [0; START];
            matches!(file.seek_read(&mut found, 0), Ok(START)) && found == start()
        };
        let (mut known, mut laid, used) = (FastMap::default(), Laid::default(), Used::new(most));
        let mut ends = [START as u64; 2];
        if begin(&data) && begin(&index) {
            let (there, entries) = (data.metadata()?.len(), std::fs::read(folder.join("index.bin"))?);
            let whole = (entries.len() - START) / ENTRY;
            for (key, place) in entries[START..].chunks_exact(ENTRY).filter_map(Place::of) {
                let end = place.at.saturating_add(place.all() as u64);
                if place.at < START as u64 || end > there {
                    continue;
                }
                // (A later one lies over what was there before. One of the same key was written because there was something wrong with the first.)
                forget(&mut known, laid.over(place.at, end));
                if end <= most.max(START as u64) {
                    known.insert(key, place);
                    laid.0.insert(place.at, (end, key));
                    used.all_of(place);
                    ends[0] = end;
                }
            }
            ends[1] = (START + whole * ENTRY) as u64;
            if whole > 2 * laid.0.len() + 1000 {
                // Most entries are of what is gone. Those that count, in the same order: the last one is where it goes on.
                let mut left = known.clone();
                let whole = entries[START..].chunks_exact(ENTRY).rev().filter(|entry| Place::of(entry).is_some_and(|(key, place)| left.get(&key) == Some(&place) && left.remove(&key).is_some()));
                let mut whole: Vec<&[u8]> = whole.collect();
                whole.reverse();
                let entries = whole.concat();
                write_at(&index, &entries, START as u64)?;
                ends[1] = (START + entries.len()) as u64;
            }
        } else {
            for file in [&data, &index] {
                file.set_len(0)?;
                write_at(file, &start(), 0)?;
            }
        }
        // (What the last run did not finish goes, and what is more than it may have now.)
        let has = laid.end();
        for (file, end) in [(&data, has), (&index, ends[1])] {
            if file.metadata()?.len() > end {
                file.set_len(end)?;
            }
        }
        // (Behind the last one if that is the end of all, else as far as its stretch goes.)
        let until = if ends[0] >= has { most } else { ends[0].next_multiple_of(used.stretch).min(most) };
        tracing::info!("files: {} textures of earlier runs, {} MiB of {} at the most, in {}", known.len(), has >> 20, most >> 20, folder.display());
        Ok(Store {
            data: File::open(&path, "")?,
            known: RwLock::new(known),
            queue: Mutex::default(),
            more: Condvar::new(),
            files: Mutex::new(Files { data, index, ends, until, laid }),
            most,
            stays: stays(LEAVES),
            has: AtomicU64::new(has),
            full: AtomicBool::new(false),
            used,
            once: Once::asked(most),
            folder: folder.to_owned(),
            new: AtomicU64::new(0),
        })
    }

    /// Puts what was kept for `key` into `out`, and says how many bytes it has.
    pub(super) fn get(&self, key: &Key, name: &str, out: &mut [u8], room: &mut Vec<u8>) -> Option<usize> {
        self.get_with(key, name, out, room, super::reads::read_no_zero(), direct_read_enabled())
    }

    fn get_with(&self, key: &Key, name: &str, out: &mut [u8], room: &mut Vec<u8>, no_zero: bool, direct_read: bool) -> Option<usize> {
        let place = *self.known.read().unwrap_or_else(|e| e.into_inner()).get(key)?;
        self.used.all_of(place);
        let (all, bytes) = (place.all(), place.bytes as usize);
        if direct_read {
            if bytes <= out.len() && place.name as usize == name.len() {
                let head_len = HEAD + place.name as usize;
                let mut stack_head = [0u8; STACK_HEAD];
                let header_ok = if head_len <= STACK_HEAD {
                    let head = &mut stack_head[..head_len];
                    self.data.read(place.at, head).is_ok() && place.head_matches(key, name, head)
                } else {
                    match read_entry(&self.data, place.at, head_len, room, no_zero) {
                        ReadEntry::NoMemory => return None,
                        ReadEntry::ReadFailed => false,
                        ReadEntry::Ok(head) => place.head_matches(key, name, head),
                    }
                };
                if header_ok {
                    let payload = &mut out[..bytes];
                    let payload_ok = if bytes == 0 {
                        true
                    } else {
                        place.at.checked_add(head_len as u64).is_some_and(|at| self.data.read(at, payload).is_ok())
                    };
                    if payload_ok && crc32(0, payload) == place.sum {
                        return Some(bytes);
                    }
                }
                // Strictly clear any bytes in `out[..bytes]` on header, read, or CRC32 mismatch.
                out[..bytes].fill(0);
            } else if bytes <= out.len() {
                out[..bytes].fill(0);
            }
            self.known.write().unwrap_or_else(|e| e.into_inner()).remove(key);
            return None;
        }
        let right = if bytes <= out.len() && place.name as usize == name.len() {
            match read_entry(&self.data, place.at, all, room, no_zero) {
                // (No memory for it: then it is read as the file has it.)
                ReadEntry::NoMemory => return None,
                ReadEntry::ReadFailed => false,
                ReadEntry::Ok(there) => there[..all - bytes] == place.head(key, name) && crc32(0, &there[all - bytes..]) == place.sum,
            }
        } else {
            false
        };
        if !right {
            self.known.write().unwrap_or_else(|e| e.into_inner()).remove(key);
            return None;
        }
        out[..bytes].copy_from_slice(&room[all - bytes..all]);
        Some(bytes)
    }

    /// Whether there is something for it.
    pub(super) fn has(&self, key: &Key) -> bool {
        self.known.read().unwrap_or_else(|e| e.into_inner()).contains_key(key)
    }

    /// Whether what is large has to come twice by now.
    fn choosy(&self) -> bool {
        let Once(places, always) = &self.once;
        !places.is_empty() && (self.full.load(Relaxed) || *always && self.has.load(Relaxed) / 3 >= self.most / 5)
    }

    /// Keeps these for the next time, if there is time to write them.
    pub(super) fn keep(&self, key: Key, name: &str, bytes: &[u8]) {
        if bytes.len() > Once::SMALL && self.choosy() && !self.once.again(&key) {
            return;
        }
        {
            let mut queue = lock(&self.queue);
            if queue.bytes + bytes.len() > WAITING {
                return;
            }
            queue.bytes += bytes.len();
        }
        // (With no memory to be had it is not kept.)
        let mut copy = Vec::new();
        if copy.try_reserve_exact(bytes.len()).is_err() {
            let mut queue = lock(&self.queue);
            queue.bytes = queue.bytes.saturating_sub(bytes.len());
            return;
        }
        copy.extend_from_slice(bytes);
        lock(&self.queue).new.push_back(New { key, name: name.into(), bytes: copy });
        self.more.notify_one();
    }

    /// The PC is short of memory: what waits to be written is not kept. (What is being written just now is.)
    pub(super) fn let_go(&self) {
        let gone = {
            let mut queue = lock(&self.queue);
            let gone = std::mem::take(&mut queue.new);
            queue.bytes = queue.bytes.saturating_sub(gone.iter().map(|new| new.bytes.len()).sum());
            gone
        };
        drop(gone);
    }

    /// Writes what is to be kept: what one thread does.
    pub(super) fn work(&self) {
        loop {
            let new: Vec<New> = {
                let mut queue = lock(&self.queue);
                while queue.new.is_empty() {
                    queue = self.more.wait(queue).unwrap_or_else(|e| e.into_inner());
                }
                queue.new.drain(..).collect()
            };
            let bytes: usize = new.iter().map(|new| new.bytes.len()).sum();
            let written = self.write(&new);
            drop(new);
            if let Err(why) = written {
                // (Nothing is taken any more: the bytes that wait stay counted.)
                tracing::warn!("files: nothing more is kept for the next run: {why}");
                lock(&self.queue).bytes = WAITING;
                return;
            }
            lock(&self.queue).bytes -= bytes;
        }
    }

    /// Where the next so many bytes go: behind the last ones, else behind all of them, else over what was not used for the longest time. Nothing: there
    /// is no place for so many.
    fn place(&self, files: &mut Files, all: u64) -> io::Result<Option<u64>> {
        let (at, last) = (files.ends[0], files.laid.end());
        // (What the file has already the disk has room for. Behind it, it has to have it now.)
        let fits = |at: u64, until: u64| at + all <= until && (at + all <= last || has_room(&self.folder, at + all - last, self.stays));
        if fits(at, files.until) {
            return Ok(Some(at));
        }
        if last != at && fits(last, self.most) {
            files.until = self.most;
            return Ok(Some(last));
        }
        if last + all <= self.most && !self.full.swap(true, Relaxed) {
            tracing::info!("files: the disk has no more room for unpacked textures; from now on new ones take the place of old ones, of {} MiB", last >> 20);
        }
        if self.full.load(Relaxed) && last < WORTH {
            return Err(io::Error::other("there is little room left on the disk"));
        }
        // (With its own bound reached it may go to that bound; with a full disk to where it ends now.)
        let end = if self.full.load(Relaxed) { last } else { self.most };
        let Some((from, until)) = self.used.oldest(all, at, end) else { return Ok(None) };
        files.until = until;
        // (What reaches into that from before may be of use yet.)
        let before = files.laid.0.range(..from).next_back().map_or(from, |(_, of)| of.0).max(from);
        Ok(Some(if before + all <= until { before } else { from }))
    }

    fn write(&self, new: &[New]) -> io::Result<()> {
        let mut files = lock(&self.files);
        let files = &mut *files;
        let (mut entries, mut places, mut keys) = (Vec::new(), Vec::new(), HashSet::new());
        for New { key, name, bytes } in new {
            let place = Place { at: 0, name: name.len() as u32, bytes: bytes.len() as u32, sum: crc32(0, bytes) };
            let there = self.has(key) || !keys.insert(*key);
            let all = place.all() as u64;
            if there || START as u64 + all > self.most {
                continue;
            }
            let Some(at) = self.place(files, all)? else { continue };
            let place = Place { at, ..place };
            // (Whoever reads one of these right now sees by its sum that it is not whole.)
            forget(&mut self.known.write().unwrap_or_else(|e| e.into_inner()), files.laid.over(at, at + all));
            write_at(&files.data, &[&place.head(key, name)[..], bytes].concat(), at)?;
            files.laid.0.insert(at, (at + all, *key));
            files.ends[0] = at + all;
            self.used.all_of(place);
            entries.extend_from_slice(&place.entry(key));
            places.push((*key, place));
        }
        write_at(&files.index, &entries, files.ends[1])?;
        files.ends[1] += entries.len() as u64;
        self.has.store(files.laid.end(), Relaxed);
        self.new.fetch_add(places.len() as u64, Relaxed);
        self.known.write().unwrap_or_else(|e| e.into_inner()).extend(places);
        Ok(())
    }

    pub(super) fn line(&self) -> String {
        let known = self.known.read().unwrap_or_else(|e| e.into_inner()).len();
        format!("{known} textures kept, {} new ones, {} MiB", self.new.load(Relaxed), self.has.load(Relaxed) >> 20)
    }
}

enum ReadEntry<'a> {
    Ok(&'a [u8]),
    NoMemory,
    ReadFailed,
}

/// Reads an `all`-byte store entry from `data` at `at` into `room`.
/// When `no_zero` is enabled (`TEQUILA_READ_NO_ZERO`), reads directly into `spare_capacity_mut()`
/// via [`File::read_uninit`] and advances `len` strictly after all `all` bytes are verified read.
fn read_entry<'a>(data: &File, at: u64, all: usize, room: &'a mut Vec<u8>, no_zero: bool) -> ReadEntry<'a> {
    if no_zero {
        room.clear();
        if room.capacity() < all && room.try_reserve(all).is_err() {
            return ReadEntry::NoMemory;
        }
        let dst = &mut room.spare_capacity_mut()[..all];
        if data.read_uninit(at, dst).is_err() {
            return ReadEntry::ReadFailed;
        }
        // SAFETY: `room.len() == 0`, `room.capacity() >= all`, and `File::read_uninit`
        // returned `Ok(())`, guaranteeing all `all` elements of `spare_capacity_mut()[..all]`
        // were initialized by `File::read_uninit`.
        unsafe { room.set_len(all) };
        ReadEntry::Ok(&room[..all])
    } else {
        if room.len() < all {
            if room.try_reserve(all - room.len()).is_err() {
                return ReadEntry::NoMemory;
            }
            room.resize(all, 0);
        }
        let there = &mut room[..all];
        if data.read(at, there).is_err() {
            return ReadEntry::ReadFailed;
        }
        ReadEntry::Ok(&room[..all])
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[cfg(test)]
mod no_zero_tests {
    use super::super::files::tests::{Folder, bytes};
    use super::*;

    fn test_key(i: u32) -> Key {
        let mut raw = [0x33u8; KEY];
        raw[..4].copy_from_slice(&i.to_le_bytes());
        Key(raw)
    }

    /// Sound `MaybeUninit` (`TEQUILA_READ_NO_ZERO`) reads in `store.rs`: byte-exact differential
    /// ON vs OFF across poisoned/reused buffers, and short-read/truncation error never advances `len`.
    #[test]
    fn store_read_entry_no_zero_byte_exact_and_short_read_error() {
        let folder = Folder::new("store-no-zero");
        let store = Store::open(&folder.0, 2 << 20).unwrap();

        let p1 = bytes(0, 1);
        let p2 = bytes(4097, 2);
        let p3 = bytes(131_072, 3);
        let p4 = bytes(512, 4);
        store
            .write(&[
                New { key: test_key(1), name: "g:\\one.tex".into(), bytes: p1.clone() },
                New { key: test_key(2), name: "g:\\two.tex".into(), bytes: p2.clone() },
                New { key: test_key(3), name: "g:\\three.tex".into(), bytes: p3.clone() },
                New { key: test_key(4), name: "g:\\four.tex".into(), bytes: p4.clone() },
            ])
            .unwrap();

        let mut room_on = vec![0xCCu8; 8192];
        let mut room_off = vec![0xCCu8; 8192];
        for (id, name, expected) in [
            (1u32, "g:\\one.tex", &p1),
            (2, "g:\\two.tex", &p2),
            (3, "g:\\three.tex", &p3),
            (4, "g:\\four.tex", &p4),
        ] {
            let mut out_on = vec![0xAAu8; expected.len() + 16];
            let mut out_off = vec![0xAAu8; expected.len() + 16];
            let got_on = store.get_with(&test_key(id), name, &mut out_on, &mut room_on, true, false);
            let got_off = store.get_with(&test_key(id), name, &mut out_off, &mut room_off, false, false);
            assert_eq!(got_on, Some(expected.len()), "entry {id} ON");
            assert_eq!(got_off, Some(expected.len()), "entry {id} OFF");
            assert_eq!(out_on, out_off, "entry {id} ON vs OFF mismatch");
            assert_eq!(&out_on[..expected.len()], expected.as_slice());
            assert!(out_on[expected.len()..].iter().all(|&b| b == 0xAA));
        }

        // Direct short-read / past-EOF error on `read_entry` with `no_zero = true` leaves `room.len() == 0`.
        let file_len = lock(&store.files).data.metadata().unwrap().len();
        let mut short_room = vec![0xDDu8; 1024];
        assert!(matches!(read_entry(&store.data, file_len.saturating_sub(16), 256, &mut short_room, true), ReadEntry::ReadFailed));
        assert_eq!(short_room.len(), 0, "short read must not advance Vec len over uninitialized bytes");

        // Truncate `data.bin` mid-entry: `get_with(..., true, false)` must fail cleanly, evict key,
        // leave `out` untouched, and keep `room.len() == 0`.
        let place4 = *store.known.read().unwrap().get(&test_key(4)).unwrap();
        lock(&store.files).data.set_len(place4.at + 20).unwrap();
        let mut out_trunc = vec![0xEEu8; p4.len()];
        let mut trunc_room = vec![0xBBu8; 1024];
        assert_eq!(store.get_with(&test_key(4), "g:\\four.tex", &mut out_trunc, &mut trunc_room, true, false), None);
        assert_eq!(trunc_room.len(), 0);
        assert!(out_trunc.iter().all(|&b| b == 0xEE));
        assert!(!store.has(&test_key(4)));
    }

    /// Differential ON-vs-OFF test for `TEQUILA_STORE_DIRECT_READ` in `Store::get_with`,
    /// covering normal stack headers, long-name fallback headers, zero-length payloads,
    /// and strict `out` clearing on header mismatch, CRC32 mismatch, and truncated payload reads.
    #[test]
    fn store_direct_read_matches_buffered_and_clears_out_on_mismatch() {
        let folder = Folder::new("store-direct-read");
        let store = Store::open(&folder.0, 2 << 20).unwrap();

        let long_name = format!("g:\\{}\\{}.tex", "sub/".repeat(140), "long");
        assert!(HEAD + long_name.len() > STACK_HEAD);

        let p_empty = bytes(0, 10);
        let p_small = bytes(1, 11);
        let p_mid = bytes(4097, 12);
        let p_large = bytes(131_072, 13);
        let p_long = bytes(2048, 14);
        let p_bad_hdr = bytes(512, 15);
        let p_bad_crc = bytes(1024, 16);
        let p_bad_name = bytes(256, 17);
        let p_trunc = bytes(4096, 18);

        store
            .write(&[
                New { key: test_key(10), name: "g:\\empty.tex".into(), bytes: p_empty.clone() },
                New { key: test_key(11), name: "g:\\small.tex".into(), bytes: p_small.clone() },
                New { key: test_key(12), name: "g:\\mid.tex".into(), bytes: p_mid.clone() },
                New { key: test_key(13), name: "g:\\large.tex".into(), bytes: p_large.clone() },
                New { key: test_key(14), name: long_name.clone().into(), bytes: p_long.clone() },
                New { key: test_key(15), name: "g:\\bad_hdr.tex".into(), bytes: p_bad_hdr.clone() },
                New { key: test_key(16), name: "g:\\bad_crc.tex".into(), bytes: p_bad_crc.clone() },
                New { key: test_key(17), name: "g:\\bad_name.tex".into(), bytes: p_bad_name.clone() },
                New { key: test_key(18), name: "g:\\trunc.tex".into(), bytes: p_trunc.clone() },
            ])
            .unwrap();

        // Differential ON vs OFF across valid entries (including zero-byte and long-header fallback).
        for (id, name, expected, stack_only) in [
            (10u32, "g:\\empty.tex", &p_empty, true),
            (11, "g:\\small.tex", &p_small, true),
            (12, "g:\\mid.tex", &p_mid, true),
            (13, "g:\\large.tex", &p_large, true),
            (14, long_name.as_str(), &p_long, false),
        ] {
            for no_zero in [false, true] {
                let mut room_on = Vec::new();
                let mut room_off = Vec::new();
                let mut out_on = vec![0xAAu8; expected.len() + 16];
                let mut out_off = vec![0xAAu8; expected.len() + 16];

                let got_on = store.get_with(&test_key(id), name, &mut out_on, &mut room_on, no_zero, true);
                let got_off = store.get_with(&test_key(id), name, &mut out_off, &mut room_off, no_zero, false);

                assert_eq!(got_on, Some(expected.len()), "id={id} no_zero={no_zero} direct ON");
                assert_eq!(got_off, Some(expected.len()), "id={id} no_zero={no_zero} direct OFF");
                assert_eq!(out_on, out_off, "id={id} no_zero={no_zero} ON vs OFF mismatch");
                assert_eq!(&out_on[..expected.len()], expected.as_slice());
                assert!(out_on[expected.len()..].iter().all(|&b| b == 0xAA));
                if stack_only {
                    assert_eq!(room_on.capacity(), 0, "id={id}: direct read must not allocate room");
                }
            }
        }

        // 1. Header corruption on disk: direct read must return None, strictly clear out[..bytes], and evict key.
        let place_hdr = *store.known.read().unwrap().get(&test_key(15)).unwrap();
        write_at(&lock(&store.files).data, &[0xFF], place_hdr.at).unwrap();
        let mut out_hdr = vec![0xCCu8; p_bad_hdr.len() + 8];
        out_hdr[p_bad_hdr.len()..].fill(0xAA);
        let mut room = Vec::new();
        assert_eq!(store.get_with(&test_key(15), "g:\\bad_hdr.tex", &mut out_hdr, &mut room, true, true), None);
        assert!(out_hdr[..p_bad_hdr.len()].iter().all(|&b| b == 0), "header mismatch must clear out[..bytes]");
        assert!(out_hdr[p_bad_hdr.len()..].iter().all(|&b| b == 0xAA), "sentinel tail must stay intact");
        assert!(!store.has(&test_key(15)));

        // 2. CRC32 payload corruption on disk: direct read reads into out then strictly clears out[..bytes].
        let place_crc = *store.known.read().unwrap().get(&test_key(16)).unwrap();
        let payload_at = place_crc.at + (HEAD + place_crc.name as usize) as u64;
        write_at(&lock(&store.files).data, &[!p_bad_crc[123]], payload_at + 123).unwrap();
        let mut out_crc = vec![0xDDu8; p_bad_crc.len() + 8];
        out_crc[p_bad_crc.len()..].fill(0xAA);
        assert_eq!(store.get_with(&test_key(16), "g:\\bad_crc.tex", &mut out_crc, &mut room, true, true), None);
        assert!(out_crc[..p_bad_crc.len()].iter().all(|&b| b == 0), "CRC32 mismatch must clear out[..bytes]");
        assert!(out_crc[p_bad_crc.len()..].iter().all(|&b| b == 0xAA), "sentinel tail must stay intact");
        assert!(!store.has(&test_key(16)));

        // 3. Name-length mismatch: direct read must return None, clear out[..bytes], and evict key.
        let mut out_name = vec![0xEEu8; p_bad_name.len() + 8];
        out_name[p_bad_name.len()..].fill(0xAA);
        assert_eq!(store.get_with(&test_key(17), "g:\\other_len.tex", &mut out_name, &mut room, true, true), None);
        assert!(out_name[..p_bad_name.len()].iter().all(|&b| b == 0), "name mismatch must clear out[..bytes]");
        assert!(out_name[p_bad_name.len()..].iter().all(|&b| b == 0xAA));
        assert!(!store.has(&test_key(17)));

        // 4. Truncated payload mid-read: direct read must return None, clear partial bytes in out[..bytes], and evict key.
        let place_trunc = *store.known.read().unwrap().get(&test_key(18)).unwrap();
        let trunc_payload_at = place_trunc.at + (HEAD + place_trunc.name as usize) as u64;
        lock(&store.files).data.set_len(trunc_payload_at + 100).unwrap();
        let mut out_trunc = vec![0xBBu8; p_trunc.len() + 8];
        out_trunc[p_trunc.len()..].fill(0xAA);
        assert_eq!(store.get_with(&test_key(18), "g:\\trunc.tex", &mut out_trunc, &mut room, true, true), None);
        assert!(out_trunc[..p_trunc.len()].iter().all(|&b| b == 0), "truncated payload must clear out[..bytes]");
        assert!(out_trunc[p_trunc.len()..].iter().all(|&b| b == 0xAA));
        assert!(!store.has(&test_key(18)));
    }
}
