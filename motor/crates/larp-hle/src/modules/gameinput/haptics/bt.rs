//! The DualSense's haptics and speaker over Bluetooth, where Windows makes
//! no audio endpoint for the pad: the title's `PadHaptics` group and the
//! speaker's groups (the rings of [`super`], filled by the mixer hook) go to
//! the pad in its own HID output reports, the way a PS5 feeds it over
//! Bluetooth. Everything here is off by default, and a pad on USB is never
//! touched (the WASAPI player of [`super`] serves it as before):
//!
//! - `LARP_DS_BT_HAPTICS=1` (or `hd`): HD haptics, report 0x32 (142 bytes)
//!   ten and a bit milliseconds apart, 32 stereo i8 frames at 3 kHz each.
//! - `LARP_DS_BT_HAPTICS=rumble`: no audio report at all. The haptics'
//!   envelope drives the two rumble motors of the 0x31 report the pad
//!   reader already sends (it takes the larger of this and the title's own
//!   rumble): the PS5's "compatible vibration", coarse but sure to work.
//! - `LARP_DS_BT_SPEAKER=1`: the speaker's groups (`LARP_DS_SPEAKER_GROUPS`,
//!   the police scanner and phone calls by default) on the pad's speaker: one 10 ms Opus
//!   frame in report 0x35 (334 bytes; `LARP_DS_BT_REPORT=36` for 0x36, 398),
//!   with the haptics block in the same report, and the speaker route and
//!   volume set once in the 0x31 report.
//! - Knobs, for the test with the pad: `LARP_DS_BT_LEN=exact|padded` (the
//!   write's length: the report's own, or the device's longest output
//!   report, 547; exact turns padded by itself if Windows refuses it before
//!   any write went out), `LARP_DS_BT_BUFFER` (16..255, default 48, the
//!   session header's buffer byte), `LARP_DS_SPEAKER_VOLUME` (1..100 onto
//!   the pad's 0x3D..0x64, default 100; FAVELA, B33: 0 is the speaker off,
//!   no stream for it and no route; Bluetooth only, the USB speaker takes
//!   the F10 menu's volume as a gain), `LARP_DS_BT_NC=1` (the speaker
//!   route with the 0x08 bit, which one project needs against a quiet
//!   speaker and another leaves out). `LARP_HAPTICS_GAIN_DB`,
//!   `LARP_SPEAKER_GAIN_DB` and `LARP_HAPTICS_LOG` as on USB.
//!
//! The format, as facts read from three projects that do this (no code
//! taken from any): awalol/DS5Dongle (`src/audio.cpp`, `src/utils.h`;
//! MIT/MPL-2.0), hifihedgehog/PadForge (`AudioPassthroughService.cs`; on
//! Windows with plain `WriteFile`) and egormanga/SAxense, with the CRC and
//! the 0x31 audio fields as Linux's `hid-playstation` and SDL's
//! `hidapi_ps5` know them:
//!
//! - A Bluetooth output report: its id, the sequence in the high nibble of
//!   byte 1, then packets; CRC-32 of 0xA2 and the report ends it, little
//!   endian. Report 0x31 is 78 bytes and each id after it 64 more (0x32 142,
//!   0x35 334, 0x36 398), as the pad's HID descriptor declares them.
//! - Packets: `id | 0x80`, length, data. 0x11 the session header (7 bytes:
//!   0xFE, the buffer byte five times, a counter one up each report), 0x12
//!   the haptics (64 bytes), 0x13 the speaker (0x16 the headset jack): one
//!   Opus frame, 48 kHz stereo, 10 ms, CBR 160 kb/s, so 200 bytes.
//! - One report every 512 samples of 48 kHz (10.667 ms, 93.75 a second),
//!   never in a burst; one session (sequence and counter) for every audio
//!   report of a pad; never two audio reports in one cycle.
//! - The speaker's 512 samples are squeezed into the frame's 480 (the pad
//!   plays a frame over the whole cycle; 480 a cycle play 6 % low).
//!
//! Ours, not the format's: one stream a process (the rings are one; a second
//! Bluetooth DualSense takes over when the first goes), a block one frame
//! longer or shorter while its ring drifts from the level it aims at (the
//! mixer's clock against the pacer's), at most two writes in flight,
//! and nothing sent while a pad reader writes (its 0x31 and its input first).
//! The game's end ([`stop_rumble`](super::super::playstation::stop_rumble))
//! stops the stream; the reader then stops the motors and gives the jack back.
//!
//! Not known, so not done: report 0x39 (two frames a report), the shared
//! sequence with the 0x31 report, which channel the mono speaker plays (the
//! speaker gets a mono mix on both), and whether the rumble emulation bits
//! silence these haptics over Bluetooth as they do the USB ones (the reader
//! sets them only while a motor runs, as on USB).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::{Ring, on};

/// The haptics' block in a report: 32 stereo i8 frames at 3 kHz.
pub const BT_HAPTICS_LEN: usize = 64;
/// The speaker's Opus frame: 10 ms at 48 kHz stereo, CBR 160 kb/s.
pub const BT_SPEAKER_OPUS_LEN: usize = 200;
/// Stereo frames in one Opus frame.
pub const BT_SPEAKER_FRAMES: usize = 480;
/// The haptics-only report.
pub const BT_HAPTICS_REPORT: u8 = 0x32;
/// The mixer's frames a report takes (one cycle).
pub(super) const BLOCK: usize = 512;
/// 48 kHz frames per 3 kHz haptics frame.
const DECIMATION: usize = BLOCK / (BT_HAPTICS_LEN / 2);
/// The session header's buffer byte when `LARP_DS_BT_BUFFER` names none.
pub(super) const DEFAULT_BUFFER: u8 = 48;
/// The pad's speaker volume byte, lowest and highest (`LARP_DS_SPEAKER_VOLUME` 0 and 100).
const VOLUME_LOW: u8 = 0x3d;
const VOLUME_HIGH: u8 = 0x64;
/// Cycles of silence after which a stream stops sending (2 s).
pub(super) const IDLE_CYCLES: u64 = 188;
/// Below this a block is silence (-80 dBFS).
const SOUND_FLOOR: f32 = 1e-4;

/// What `LARP_DS_BT_HAPTICS` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Haptics {
    Off,
    /// The haptics in report 0x32 (or in the speaker's report).
    Hd,
    /// The haptics' envelope on the rumble motors of report 0x31.
    Rumble,
}

/// How long a write is: the report's own length or the device's longest
/// output report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WriteLen {
    Exact,
    Padded,
}

/// What the Bluetooth variables ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BtConfig {
    pub(super) haptics: Haptics,
    pub(super) speaker: bool,
    /// The speaker's report: 0x35 or 0x36.
    pub(super) report: u8,
    pub(super) len: WriteLen,
    pub(super) buffer: u8,
    /// The speaker volume byte (0x3D..=0x64).
    pub(super) volume: u8,
    /// FAVELA (B33): `LARP_DS_SPEAKER_VOLUME=0`: the speaker stays off.
    pub(super) muted: bool,
    pub(super) noise_cancel: bool,
}

impl BtConfig {
    pub(super) fn from_vars(var: impl Fn(&str) -> Option<String>) -> Self {
        let haptics = match var("LARP_DS_BT_HAPTICS").as_deref().map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("rumble") || v == "2" => Haptics::Rumble,
            Some(v) if v.eq_ignore_ascii_case("hd") || on(Some(v)) => Haptics::Hd,
            _ => Haptics::Off,
        };
        let report = match var("LARP_DS_BT_REPORT").as_deref().map(|v| v.trim().trim_start_matches("0x").trim_start_matches("0X")) {
            Some("36") => 0x36,
            _ => 0x35,
        };
        let len = match var("LARP_DS_BT_LEN").as_deref().map(str::trim) {
            Some(v) if v.eq_ignore_ascii_case("padded") || v == "547" => WriteLen::Padded,
            _ => WriteLen::Exact,
        };
        let number = |name: &str| var(name).and_then(|v| v.trim().parse::<u32>().ok());
        Self {
            haptics,
            speaker: on(var("LARP_DS_BT_SPEAKER").as_deref()),
            report,
            len,
            buffer: number("LARP_DS_BT_BUFFER").map_or(DEFAULT_BUFFER, |b| b.clamp(16, 255) as u8),
            volume: speaker_volume(number("LARP_DS_SPEAKER_VOLUME").unwrap_or(100)),
            muted: number("LARP_DS_SPEAKER_VOLUME") == Some(0),
            noise_cancel: on(var("LARP_DS_BT_NC").as_deref()),
        }
    }

    /// Whether anything over Bluetooth was asked for.
    pub(super) fn any(&self) -> bool {
        self.haptics != Haptics::Off || self.speaker
    }

    /// The speaker's volume in percent, back from its byte (C13, final
    /// review 17/12: the F10 menu says "muted" at 0). FAVELA (B33): 0 only
    /// when it is off; the byte's lowest step (1 and 2 %) says 1.
    pub(super) fn volume_percent(&self) -> u8 {
        if self.muted {
            return 0;
        }
        let step = u32::from(self.volume.clamp(VOLUME_LOW, VOLUME_HIGH) - VOLUME_LOW);
        ((step * 100 / u32::from(VOLUME_HIGH - VOLUME_LOW)) as u8).max(1)
    }
}

/// FAVELA (B33, M-S1): the speaker's volume byte over Bluetooth, `None`
/// when the speaker is off: by the player's `route` (none chosen: its
/// variable) or at 0 %. The player's `volume` wins over
/// `LARP_DS_SPEAKER_VOLUME`.
pub(super) fn speaker_byte(b: &BtConfig, route: Option<super::live::Route>, volume: Option<u8>) -> Option<u8> {
    if !super::live::pad_plays(route, b.speaker) || volume.map_or(b.muted, |v| v == 0) {
        return None;
    }
    Some(volume.map_or(b.volume, |v| speaker_volume(u32::from(v))))
}

impl BtConfig {
    /// FAVELA: the speaker as the stream finds it now ([`speaker_byte`]).
    pub(super) fn speaker_now(&self) -> Option<u8> {
        speaker_byte(self, super::live::route(), super::live::volume_set())
    }
}

/// `LARP_DS_SPEAKER_VOLUME` (0..100, more is 100) as the pad's volume byte.
pub(super) fn speaker_volume(percent: u32) -> u8 {
    let p = percent.min(100);
    (u32::from(VOLUME_LOW) + u32::from(VOLUME_HIGH - VOLUME_LOW) * p / 100) as u8
}

pub(super) fn bt_config() -> &'static BtConfig {
    static CONFIG: OnceLock<BtConfig> = OnceLock::new();
    CONFIG.get_or_init(|| BtConfig::from_vars(|k| std::env::var(k).ok()))
}

/// FAVELA: whether a Bluetooth variable asks for anything: then a DualSense
/// SDL owns on Bluetooth gets a stream too (`super::super::sdl`).
/// FAVELA (M-S1): or the player chose a route (any: it changes while the
/// game runs, and the stream starts only as the pad connects).
pub(in super::super) fn wanted() -> bool {
    bt_config().any() || super::live::route().is_some()
}

/// `LARP_DS_BT_HAPTICS=1`: a DualSense on Bluetooth gets the title's
/// haptics as HD haptics, so its reader sets the rumble emulation bits only
/// while a motor runs (as with `LARP_DS_HAPTICS` on USB).
pub(in super::super) fn hd_haptics() -> bool {
    bt_config().haptics == Haptics::Hd
}

/// No pad owns the stream.
const NO_OWNER: u64 = u64::MAX;

/// The connection whose Bluetooth stream runs: one a process, since every
/// stream would take from the same rings (two would get every other block
/// each). While one runs, the WASAPI player neither looks for an endpoint
/// nor empties the rings.
static OWNER: AtomicU64 = AtomicU64::new(NO_OWNER);

pub(super) fn streaming() -> bool {
    OWNER.load(Ordering::Acquire) != NO_OWNER
}

/// Makes pad `id` the stream's owner if none is; whether it is now.
pub(super) fn claim(owner: &AtomicU64, id: u64) -> bool {
    match owner.compare_exchange(NO_OWNER, id, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => true,
        Err(current) => current == id,
    }
}

/// Pad `id` lets the stream go (another pad's waiting thread takes it).
pub(super) fn release(owner: &AtomicU64, id: u64) {
    let _ = owner.compare_exchange(id, NO_OWNER, Ordering::AcqRel, Ordering::Acquire);
}

/// CRC-32 (IEEE) as Sony's Bluetooth output reports carry it.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// A Bluetooth output report's length, for the ids sent here.
pub fn report_len(id: u8) -> Option<usize> {
    match id {
        0x32 => Some(142),
        0x35 => Some(334),
        0x36 => Some(398),
        _ => None,
    }
}

/// The report's id, sequence and session header (bytes 0..11).
fn head(r: &mut [u8], id: u8, sequence: u8, counter: u8, buffer: u8) {
    r[0] = id;
    r[1] = (sequence & 0x0f) << 4;
    r[2] = 0x11 | 0x80;
    r[3] = 7;
    r[4] = 0xfe;
    r[5..10].fill(buffer);
    r[10] = counter;
}

/// The haptics packet (bytes 11..77).
fn haptics_packet(r: &mut [u8], haptics: &[u8; BT_HAPTICS_LEN]) {
    r[11] = 0x12 | 0x80;
    r[12] = BT_HAPTICS_LEN as u8;
    r[13..77].copy_from_slice(haptics);
}

/// The CRC of 0xA2 and the report in its last four bytes.
fn seal(r: &mut [u8]) {
    let n = r.len();
    let crc = crc32(&[&[0xa2], &r[..n - 4]]);
    r[n - 4..].copy_from_slice(&crc.to_le_bytes());
}

/// Report 0x32: the session header and a haptics block, 142 bytes.
///
/// ```text
/// 0       0x32
/// 1       sequence << 4
/// 2..11   0x91, 7, 0xFE, the buffer byte five times, the counter
/// 11..77  0x92, 64, 32 stereo i8 frames at 3 kHz
/// 77..138 zero
/// 138..   CRC-32 of 0xA2 and bytes 0..138, little endian
/// ```
pub fn bt_haptics_report(sequence: u8, counter: u8, buffer: u8, haptics: &[u8; BT_HAPTICS_LEN]) -> Vec<u8> {
    let mut r = vec![0u8; 142];
    head(&mut r, BT_HAPTICS_REPORT, sequence, counter, buffer);
    haptics_packet(&mut r, haptics);
    seal(&mut r);
    r
}

/// Report 0x35 (334 bytes) or 0x36 (398): the session header, a haptics
/// block and one Opus frame (at most 200 bytes, zero padded) for the speaker,
/// or for the headset jack with `jack`. `None` for another id or a longer
/// frame.
///
/// ```text
/// 2..11    the session header, as in report 0x32
/// 11..77   the haptics packet
/// 77..279  0x93 (0x96 the jack), 200, the Opus frame
/// ..len-4  zero
/// len-4..  CRC-32 of 0xA2 and the rest, little endian
/// ```
pub fn bt_audio_report(
    id: u8,
    sequence: u8,
    counter: u8,
    buffer: u8,
    opus: &[u8],
    haptics: &[u8; BT_HAPTICS_LEN],
    jack: bool,
) -> Option<Vec<u8>> {
    if !matches!(id, 0x35 | 0x36) || opus.len() > BT_SPEAKER_OPUS_LEN {
        return None;
    }
    let mut r = vec![0u8; report_len(id)?];
    head(&mut r, id, sequence, counter, buffer);
    haptics_packet(&mut r, haptics);
    r[77] = if jack { 0x16 } else { 0x13 } | 0x80;
    r[78] = BT_SPEAKER_OPUS_LEN as u8;
    r[79..79 + opus.len()].copy_from_slice(opus);
    seal(&mut r);
    Some(r)
}

/// Report 0x36 with the default buffer byte, for the speaker.
pub fn bt_speaker_report(sequence: u8, counter: u8, opus: &[u8], haptics: &[u8; BT_HAPTICS_LEN]) -> Option<Vec<u8>> {
    bt_audio_report(0x36, sequence, counter, DEFAULT_BUFFER, opus, haptics, false)
}

/// A pad's one audio session: the sequence nibble and the counter every
/// audio report carries, one up each report, whatever its id.
#[derive(Debug, Default)]
pub(super) struct Session {
    sequence: u8,
    counter: u8,
}

impl Session {
    /// The next report's sequence and counter.
    pub(super) fn next(&mut self) -> (u8, u8) {
        let now = (self.sequence, self.counter);
        self.sequence = (self.sequence + 1) & 0x0f;
        self.counter = self.counter.wrapping_add(1);
        now
    }
}

/// The speaker's Opus encoder: 48 kHz stereo, CELT only, CBR 160 kb/s.
pub struct BtSpeaker {
    encoder: opus_pure::OpusEncoder,
}

impl BtSpeaker {
    pub fn new() -> Option<Self> {
        let mut encoder = opus_pure::OpusEncoder::new(48_000, 2, opus_pure::Application::RestrictedLowDelay).ok()?;
        encoder.bitrate_bps = (BT_SPEAKER_OPUS_LEN * 8 * 100) as i32;
        encoder.rate_control = opus_pure::RateControl::Cbr;
        Some(Self { encoder })
    }

    /// One frame of 480 stereo frames (clamped); `None` if the encoder fails.
    pub fn encode(&mut self, frames: &[[f32; 2]; BT_SPEAKER_FRAMES]) -> Option<Vec<u8>> {
        let pcm: Vec<f32> = frames.iter().flat_map(|f| [f[0].clamp(-1.0, 1.0), f[1].clamp(-1.0, 1.0)]).collect();
        let mut packet = [0u8; opus_pure::MAX_PACKET_BYTES];
        let n = self.encoder.encode(&pcm, BT_SPEAKER_FRAMES, &mut packet).ok()?;
        (n <= BT_SPEAKER_OPUS_LEN).then(|| packet[..n].to_vec())
    }
}

/// A sample as the pad's i8, after gain.
fn to_i8(s: f32) -> u8 {
    ((s.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8
}

/// A cycle's haptics, 512 stereo frames at 48 kHz, as the report's 32
/// stereo i8 frames at 3 kHz: the mean of each 16 frames, per channel,
/// after gain (left then right in each frame).
pub(super) fn decimate_haptics(block: &[[f32; 2]; BLOCK], gain: f32) -> [u8; BT_HAPTICS_LEN] {
    let mut out = [0u8; BT_HAPTICS_LEN];
    for (i, chunk) in block.chunks_exact(DECIMATION).enumerate() {
        let (l, r) = chunk.iter().fold((0.0f32, 0.0f32), |(l, r), f| (l + f[0], r + f[1]));
        out[2 * i] = to_i8(l / DECIMATION as f32 * gain);
        out[2 * i + 1] = to_i8(r / DECIMATION as f32 * gain);
    }
    out
}

/// A cycle's speaker sound, 512 stereo frames (511 or 513 while the drift
/// is corrected, see [`Feed::drift_len`]), as the Opus frame's 480: mixed to
/// mono on both channels (which one the pad's speaker plays is not known),
/// squeezed with linear steps, after gain.
pub(super) fn speaker_frames(block: &[[f32; 2]], gain: f32) -> [[f32; 2]; BT_SPEAKER_FRAMES] {
    let n = block.len();
    let mono = |k: usize| block.get(k.min(n.saturating_sub(1))).map_or(0.0, |f| (f[0] + f[1]) * 0.5);
    std::array::from_fn(|i| {
        // Position i * n / 480 (for 512: i * 16 / 15).
        let k = i * n / BT_SPEAKER_FRAMES;
        let t = (i * n % BT_SPEAKER_FRAMES) as f32 / BT_SPEAKER_FRAMES as f32;
        let (a, b) = (mono(k), mono(k + 1));
        let s = ((a + (b - a) * t) * gain).clamp(-1.0, 1.0);
        [s, s]
    })
}

/// Whether frames carry sound.
pub(super) fn sounded(frames: &[[f32; 2]]) -> bool {
    frames.iter().any(|f| f[0].abs() > SOUND_FLOOR || f[1].abs() > SOUND_FLOOR)
}

/// Frames kept in a ring before a stream starts taking from it (16 ms), and
/// the most it keeps (43 ms; older frames are dropped beyond it: room for a
/// cycle given to a pad reader above the drift correction's level).
pub(super) const PRIME: usize = BLOCK + BLOCK / 2;
pub(super) const MOST_QUEUED: usize = 4 * BLOCK;

/// The drift correction's aim: the ring's smoothed level before a take
/// (21 ms, the plan's 20 ms rounded to blocks), give or take half a mixer
/// frame. Its low edge less a mixer frame is still more than a block, so
/// the 256-frame steps of a ring that comes in a little slow never make a
/// short block.
const DRIFT_TARGET: f32 = (2 * BLOCK) as f32;
const DRIFT_BAND: f32 = 128.0;
/// The level's smoothing: each reading counts a sixteenth.
const DRIFT_SMOOTH: f32 = 1.0 / 16.0;

/// Takes a block a cycle from a ring the mixer fills a frame (256) at a
/// time, with a little kept back so the two clocks' jitter does not leave
/// holes: it starts once [`PRIME`] frames wait (or some have waited two
/// cycles: the tail of a sound), and starts over after a short block.
#[derive(Debug, Default)]
pub(super) struct Feed {
    primed: bool,
    waited: u8,
    /// The ring's smoothed level before a take, while playing.
    level: Option<f32>,
    /// Blocks that came up short while playing, for the log.
    pub(super) short: u64,
}

impl Feed {
    /// The next block's length: [`BLOCK`] or a frame more or less (the
    /// speaker squeezes whatever it takes into 480 frames, the haptics fit
    /// it to 512 with [`fit_block`]). The mixer's clock (the PC's sound card)
    /// and the pacer's drift apart a little; left alone the ring runs dry (a
    /// short block, then silence while it primes again) or overfills (a
    /// cut). So: a frame more while its smoothed level is above
    /// [`DRIFT_TARGET`] by more than [`DRIFT_BAND`], a frame less while
    /// below, else [`BLOCK`]. Short blocks stay for a real lack of sound.
    /// [`BLOCK`] while not playing.
    pub(super) fn drift_len(&mut self, ring: &Ring) -> usize {
        if !self.primed {
            self.level = None;
            return BLOCK;
        }
        let now = ring.len.min(MOST_QUEUED) as f32;
        let level = self.level.map_or(now, |l| l + (now - l) * DRIFT_SMOOTH);
        self.level = Some(level);
        if level > DRIFT_TARGET + DRIFT_BAND {
            BLOCK + 1
        } else if level < DRIFT_TARGET - DRIFT_BAND {
            BLOCK - 1
        } else {
            BLOCK
        }
    }

    /// The next block, `out.len()` frames, into `out` (zero past what there
    /// was); returns the frames of sound taken.
    pub(super) fn take(&mut self, ring: &mut Ring, out: &mut [[f32; 2]]) -> usize {
        ring.trim(MOST_QUEUED);
        if !self.primed {
            if ring.len >= PRIME || ring.len > 0 && self.waited >= 2 {
                self.primed = true;
                self.waited = 0;
            } else {
                if ring.len > 0 {
                    self.waited += 1;
                }
                out.fill([0.0; 2]);
                return 0;
            }
        }
        let n = ring.pop_into(out);
        out[n..].fill([0.0; 2]);
        if n < out.len() {
            self.primed = false;
            if n > 0 && ring.len == 0 {
                self.short += 1;
            }
        }
        n
    }
}

/// A haptics block of 511..=513 frames (see [`Feed::drift_len`]) as the
/// 512 the report's 3 kHz frames are made of: a 513th frame is dropped, a
/// 511-frame block repeats its last. One 48 kHz frame in a 16-frame mean is
/// not felt.
pub(super) fn fit_block(taken: &[[f32; 2]]) -> [[f32; 2]; BLOCK] {
    let last = taken.last().copied().unwrap_or([0.0; 2]);
    std::array::from_fn(|i| taken.get(i).copied().unwrap_or(last))
}

/// When a stream last had sound, in cycles.
#[derive(Debug, Default)]
pub(super) struct Activity {
    last: Option<u64>,
}

impl Activity {
    pub(super) fn note(&mut self, cycle: u64, sound: bool) {
        if sound {
            self.last = Some(cycle);
        }
    }

    /// Sound within the last two seconds.
    pub(super) fn active(&self, cycle: u64) -> bool {
        self.last.is_some_and(|last| cycle.saturating_sub(last) < IDLE_CYCLES)
    }
}

/// What a cycle sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Out {
    Nothing,
    /// Report 0x32.
    Haptics,
    /// The speaker's report, with the haptics block.
    Audio,
}

/// One report a cycle at most: the speaker's while it sounded lately (it
/// carries the haptics too), else 0x32 while the haptics did, else none.
pub(super) fn pick(hd: bool, haptics_active: bool, speaker: bool, speaker_active: bool) -> Out {
    if speaker && speaker_active {
        Out::Audio
    } else if hd && haptics_active {
        Out::Haptics
    } else {
        Out::Nothing
    }
}

/// How fast the motors let go of a haptic sound, per cycle (about 30 ms).
const RELEASE: f32 = 0.7;
/// Below this the motor is still (-34 dBFS after gain).
const RUMBLE_FLOOR: f32 = 0.02;
/// Motor speeds are rounded to this many steps, so the reader writes only
/// when the vibration really changes.
const RUMBLE_STEPS: f32 = 32.0;
/// New speeds go to the reader at most every this many cycles (19 Hz)...
const RUMBLE_EVERY: u64 = 5;
/// ...and only when a motor moved this many steps (a stop goes at once).
const RUMBLE_MOVE: i32 = 2;

/// Whether the haptics' motor speeds `now` go to the reader, which last got
/// `sent`: each new speed is a blocking write of its own on the reader's
/// thread, between its input reads, so they are kept few. A motor stopping
/// goes at once; else at most every [`RUMBLE_EVERY`] cycles, and only when a
/// motor moved [`RUMBLE_MOVE`] steps or more.
pub(super) fn publish_rumble(sent: (u16, u16), now: (u16, u16), cycle: u64) -> bool {
    if now == sent {
        return false;
    }
    if (now.0 == 0 && sent.0 != 0) || (now.1 == 0 && sent.1 != 0) {
        return true;
    }
    let steps = |v: u16| (f32::from(v) / 65535.0 * RUMBLE_STEPS).round() as i32;
    let moved = (steps(now.0) - steps(sent.0)).abs().max((steps(now.1) - steps(sent.1)).abs());
    cycle % RUMBLE_EVERY == 0 && moved >= RUMBLE_MOVE
}

/// The haptics as motor speeds (`LARP_DS_BT_HAPTICS=rumble`): per channel the
/// block's RMS as a sine's peak, after gain; it rises at once and falls
/// back over a few cycles. The left actuator drives the left (heavy) motor,
/// the right one the right (light) motor.
#[derive(Debug, Default)]
pub(super) struct Envelope {
    level: [f32; 2],
}

impl Envelope {
    /// The motor speeds (low, high) after this block.
    pub(super) fn update(&mut self, block: &[[f32; 2]], gain: f32) -> (u16, u16) {
        for ch in 0..2 {
            let sum: f32 = block.iter().map(|f| f[ch] * f[ch]).sum();
            let rms = (sum / block.len().max(1) as f32).sqrt();
            let amp = rms * std::f32::consts::SQRT_2 * gain;
            let amp = if amp.is_finite() { amp.min(1.0) } else { 0.0 };
            let level = amp.max(self.level[ch] * RELEASE);
            self.level[ch] = if level < RUMBLE_FLOOR { 0.0 } else { level };
        }
        let speed = |x: f32| ((x * RUMBLE_STEPS).round() / RUMBLE_STEPS * 65535.0) as u16;
        (speed(self.level[0]), speed(self.level[1]))
    }
}

/// The cycle's clock: one report every 512 samples at 48 kHz (32/3 ms),
/// counted from the start so it does not drift. A late cycle sends once and
/// skips the slots it missed: never a burst, which overruns the pad.
#[derive(Debug)]
pub(super) struct Pacer {
    start: Instant,
    slot: u64,
}

impl Pacer {
    pub(super) fn new(start: Instant) -> Self {
        Self { start, slot: 0 }
    }

    /// Slot `n`'s time: n × 32/3 ms, rounded up to the nanosecond.
    fn at(&self, n: u64) -> Instant {
        self.start + Duration::from_nanos((n * 32_000_000).div_ceil(3))
    }

    /// `Ok(skipped)` when a report is due now (the slots missed since the
    /// last one are skipped), `Err(wait)` until the next.
    pub(super) fn poll(&mut self, now: Instant) -> Result<u64, Duration> {
        let due = self.at(self.slot);
        if now < due {
            return Err(due - now);
        }
        let elapsed = (now - self.start).as_nanos() as u64;
        let latest = (elapsed * 3 / 32_000_000).max(self.slot);
        let skipped = latest - self.slot;
        self.slot = latest + 1;
        Ok(skipped)
    }
}

/// Starts the Bluetooth stream of the DualSense just opened at `path`
/// (connection `id`, longest output report `output`), if a Bluetooth
/// variable asks for one. It ends when the pad goes away or the game ends.
/// With another pad's stream running it waits, and takes over when that
/// one ends.
pub(in super::super) fn start(path: Vec<u16>, id: u64, output: usize) {
    if !wanted() {
        return;
    }
    if let Err(e) = std::thread::Builder::new().name("larp-ds-bt-audio".into()).spawn(move || stream::run(path, id, output)) {
        tracing::warn!(error = %e, "DualSense Bluetooth audio: the thread did not start");
    }
}

/// The stream's thread: reads the rings each cycle and writes the pad.
mod stream {
    use super::super::super::playstation::{
        SpeakerRoute, ending, pad_alive, reader_writing, set_haptic_rumble, set_speaker_route,
    };
    use super::super::{STOPPING, config, rings};
    use super::{
        Activity, BLOCK, BT_HAPTICS_LEN, BtSpeaker, Envelope, Feed, Haptics, OWNER, Out, Pacer, Session, WriteLen,
        bt_audio_report, bt_config, bt_haptics_report, claim, decimate_haptics, fit_block, pick, publish_rumble, release,
        sounded, speaker_frames,
    };
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, WriteFile,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

    /// Writes in flight at most (21 ms of reports): a cycle that finds them
    /// all busy drops its report rather than queue it, so a pad reader's
    /// write waits behind two of ours at most.
    const QUEUE: usize = 2;
    /// Writes that fail in a row (2 s of them) end the stream.
    const MOST_FAILURES: u32 = 188;

    /// One write in flight: its `OVERLAPPED` (boxed: it must not move while
    /// the write runs), its event and its bytes.
    struct Slot {
        overlapped: Box<OVERLAPPED>,
        event: HANDLE,
        buffer: Vec<u8>,
        busy: bool,
    }

    /// A handle of our own on the pad, for overlapped writes.
    struct Writer {
        handle: HANDLE,
        slots: Vec<Slot>,
        len: WriteLen,
        output: usize,
        /// A write went out once: the length is right.
        ever_ok: bool,
    }

    impl Writer {
        fn open(path: &[u16], output: usize, len: WriteLen) -> Option<Self> {
            let mut name = path.to_vec();
            name.push(0);
            // SAFETY: a terminated path; no security attributes or template.
            let handle = unsafe {
                CreateFileW(
                    name.as_ptr(),
                    GENERIC_WRITE,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut slots = Vec::with_capacity(QUEUE);
            for _ in 0..QUEUE {
                // SAFETY: an unnamed manual-reset event; no security attributes.
                let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
                if event.is_null() {
                    break;
                }
                // SAFETY: plain data.
                let overlapped = Box::new(unsafe { std::mem::zeroed::<OVERLAPPED>() });
                slots.push(Slot { overlapped, event, buffer: Vec::with_capacity(output.max(512)), busy: false });
            }
            let writer = Self { handle, slots, len, output, ever_ok: false };
            (!writer.slots.is_empty()).then_some(writer)
        }

        /// Ends the writes that finished: how many went out and how many failed.
        fn reap(&mut self) -> (u32, u32) {
            let (mut ok, mut failed) = (0, 0);
            for slot in self.slots.iter_mut().filter(|s| s.busy) {
                let mut put = 0;
                // SAFETY: the write of this slot started; no wait.
                if unsafe { GetOverlappedResult(self.handle, &*slot.overlapped, &mut put, 0) } != 0 {
                    ok += 1;
                } else if unsafe { GetLastError() } == ERROR_IO_INCOMPLETE {
                    continue;
                } else {
                    failed += 1;
                }
                slot.busy = false;
            }
            if ok > 0 {
                self.ever_ok = true;
            }
            (ok, failed)
        }

        fn room(&self) -> bool {
            self.slots.iter().any(|s| !s.busy)
        }

        /// Starts writing `report` (padded to the longest output report
        /// when so asked); the Windows error if it did not start.
        fn send(&mut self, report: &[u8]) -> Result<(), u32> {
            let (len, output, handle) = (self.len, self.output, self.handle);
            let Some(slot) = self.slots.iter_mut().find(|s| !s.busy) else {
                return Err(0);
            };
            slot.buffer.clear();
            slot.buffer.extend_from_slice(report);
            if len == WriteLen::Padded && output > report.len() {
                slot.buffer.resize(output, 0);
            }
            // SAFETY: plain data; only the event is set.
            *slot.overlapped = unsafe { std::mem::zeroed() };
            slot.overlapped.hEvent = slot.event;
            // SAFETY: the buffer and `OVERLAPPED` stay put and untouched
            // while the slot is busy, and the drop waits for every write.
            let started = unsafe {
                WriteFile(handle, slot.buffer.as_ptr(), slot.buffer.len() as u32, std::ptr::null_mut(), &mut *slot.overlapped)
            };
            // SAFETY: plain query.
            if started != 0 || unsafe { GetLastError() } == ERROR_IO_PENDING {
                slot.busy = true;
                Ok(())
            } else {
                // SAFETY: plain query.
                Err(unsafe { GetLastError() })
            }
        }
    }

    impl Drop for Writer {
        fn drop(&mut self) {
            // SAFETY: cancel our writes and wait for each to end before its
            // buffer goes; then close what is ours.
            unsafe {
                CancelIoEx(self.handle, std::ptr::null());
                for slot in &self.slots {
                    if slot.busy {
                        let mut put = 0;
                        GetOverlappedResult(self.handle, &*slot.overlapped, &mut put, 1);
                    }
                    CloseHandle(slot.event);
                }
                CloseHandle(self.handle);
            }
        }
    }

    /// For the log, over each five seconds.
    #[derive(Default)]
    struct Stats {
        sent: u64,
        /// Reports dropped because every write was still in flight.
        full: u64,
        /// Cycles skipped because the thread woke late.
        skipped: u64,
        failed: u64,
        encode_failed: u64,
        /// Cycles that sent nothing because a pad reader was writing.
        reader_yield: u64,
    }

    pub(super) fn run(path: Vec<u16>, id: u64, output: usize) {
        // One stream a process: another pad's waits for it to end.
        let mut waiting = false;
        while !claim(&OWNER, id) {
            if STOPPING.load(Ordering::Acquire) || ending() || !pad_alive(id) {
                return;
            }
            if !waiting {
                waiting = true;
                tracing::info!("DualSense Bluetooth audio: another DualSense has the stream; this one takes over when it ends");
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        // SAFETY: plain calls on this thread of ours; the period is given
        // back below.
        unsafe {
            timeBeginPeriod(1);
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        }
        let why = stream(&path, id, output);
        set_haptic_rumble(id, 0, 0);
        release(&OWNER, id);
        // SAFETY: as above.
        unsafe { timeEndPeriod(1) };
        tracing::info!(why, "DualSense Bluetooth audio: stopped");
    }

    fn stream(path: &[u16], id: u64, output: usize) -> &'static str {
        let bt = bt_config();
        let c = config();
        let rumble = bt.haptics == Haptics::Rumble;
        let mut writer = None;
        // FAVELA (B33, M-S1): the speaker's byte, `None` while it is off.
        let mut speaker_volume_now = bt.speaker_now();
        let speaker_asked = bt.speaker || super::super::live::route().is_some();
        if bt.haptics == Haptics::Hd || speaker_asked {
            writer = Writer::open(path, output, bt.len);
            if writer.is_none() {
                tracing::warn!("DualSense Bluetooth audio: could not open the pad for writing; no HD haptics or speaker");
                if !rumble {
                    return "the pad did not open for writing";
                }
            }
        }
        let hd = bt.haptics == Haptics::Hd && writer.is_some();
        let mut speaker = None;
        if speaker_asked && writer.is_some() {
            speaker = BtSpeaker::new();
            if speaker.is_none() {
                tracing::warn!("DualSense Bluetooth audio: no Opus encoder; no speaker");
            }
        }
        if speaker.is_some()
            && let Some(volume) = speaker_volume_now
        {
            set_speaker_route(id, SpeakerRoute::Speaker { volume, noise_cancel: bt.noise_cancel });
        }
        tracing::info!(
            hd_haptics = hd,
            rumble_haptics = rumble,
            speaker = speaker.is_some(),
            report = format_args!("{:#04x}", bt.report),
            length = ?bt.len,
            output,
            buffer = bt.buffer,
            volume = ?speaker_volume_now.map(|v| format!("{v:#04x}")),
            noise_cancel = bt.noise_cancel,
            "DualSense Bluetooth audio: streaming (LARP_DS_BT_HAPTICS, LARP_DS_BT_SPEAKER)"
        );
        let mut pacer = Pacer::new(Instant::now());
        let (mut haptics_feed, mut speaker_feed) = (Feed::default(), Feed::default());
        let (mut haptics_activity, mut speaker_activity) = (Activity::default(), Activity::default());
        let mut envelope = Envelope::default();
        let mut motors = (0u16, 0u16);
        let mut session = Session::default();
        // One frame more than a block: the drift correction takes 511..=513.
        let mut haptics_taken = [[0f32; 2]; BLOCK + 1];
        let mut speaker_block = [[0f32; 2]; BLOCK + 1];
        let mut speaker_len = BLOCK;
        let (mut stats, mut logged) = (Stats::default(), Instant::now());
        let mut failures = 0u32;
        let mut warned_failure = false;
        let mut cycle = 0u64;
        let why = loop {
            if STOPPING.load(Ordering::Acquire) || ending() {
                break "the game is stopping";
            }
            match pacer.poll(Instant::now()) {
                Err(wait) => {
                    std::thread::sleep(wait);
                    continue;
                }
                Ok(skipped) => stats.skipped += skipped,
            }
            if !pad_alive(id) {
                break "the pad went away";
            }
            cycle += 1;
            // FAVELA (M-S1): the F10 menu's volume, or the speaker off, now.
            if speaker.is_some() {
                let now = bt.speaker_now();
                if now != speaker_volume_now {
                    speaker_volume_now = now;
                    set_speaker_route(id, match now {
                        Some(volume) => SpeakerRoute::Speaker { volume, noise_cancel: bt.noise_cancel },
                        None => SpeakerRoute::Headphones,
                    });
                }
            }
            // A pad reader is writing (motors, light, triggers): it goes
            // first. This cycle takes nothing, so no sound is lost; the
            // drift correction takes the backlog in again.
            if writer.is_some() && reader_writing() {
                stats.reader_yield += 1;
                continue;
            }
            // (M-S3: the pad is there for the speaker's sound.)
            if speaker.is_some() && speaker_volume_now.is_some() && failures == 0 {
                super::super::speaker_ready();
            }
            let mut haptics_len = BLOCK;
            let (got_h, got_s) = match rings().as_mut() {
                Some(r) => {
                    let got_h = if hd || rumble {
                        haptics_len = haptics_feed.drift_len(&r.haptics);
                        haptics_feed.take(&mut r.haptics, &mut haptics_taken[..haptics_len])
                    } else {
                        0
                    };
                    let got_s = if speaker.is_some() && speaker_volume_now.is_some() {
                        speaker_len = speaker_feed.drift_len(&r.speaker);
                        speaker_feed.take(&mut r.speaker, &mut speaker_block[..speaker_len])
                    } else {
                        0
                    };
                    (got_h, got_s)
                }
                None => (0, 0),
            };
            // `take` zeroed what a short block lacked: fitted, it stays zero.
            let haptics_block = if got_h == 0 { [[0.0; 2]; BLOCK] } else { fit_block(&haptics_taken[..haptics_len]) };
            if got_s == 0 {
                speaker_block.fill([0.0; 2]);
            }
            haptics_activity.note(cycle, sounded(&haptics_block[..got_h.min(BLOCK)]));
            speaker_activity.note(cycle, sounded(&speaker_block[..got_s]));
            if rumble {
                let now = envelope.update(&haptics_block, c.haptics_gain);
                if publish_rumble(motors, now, cycle) {
                    motors = now;
                    set_haptic_rumble(id, now.0, now.1);
                }
            }
            if let Some(w) = writer.as_mut() {
                let (ok, failed) = w.reap();
                if ok > 0 {
                    failures = 0;
                }
                if failed > 0 {
                    stats.failed += u64::from(failed);
                    failures += failed;
                    if w.len == WriteLen::Exact && !w.ever_ok {
                        w.len = WriteLen::Padded;
                        tracing::warn!(output, "DualSense Bluetooth audio: writes of the report's own length failed; writing them padded from now on");
                    }
                }
                let out = pick(
                    hd,
                    haptics_activity.active(cycle),
                    speaker.is_some() && speaker_volume_now.is_some(),
                    speaker_activity.active(cycle),
                );
                if out != Out::Nothing && !w.room() {
                    stats.full += 1;
                } else if out != Out::Nothing {
                    let haptics = if hd { decimate_haptics(&haptics_block, c.haptics_gain) } else { [0; BT_HAPTICS_LEN] };
                    let report = match out {
                        Out::Haptics => {
                            let (sequence, counter) = session.next();
                            Some(bt_haptics_report(sequence, counter, bt.buffer, &haptics))
                        }
                        _ => {
                            let frames = speaker_frames(&speaker_block[..speaker_len], super::super::speaker_gain_now(c));
                            speaker.as_mut().and_then(|e| e.encode(&frames)).and_then(|opus| {
                                let (sequence, counter) = session.next();
                                bt_audio_report(bt.report, sequence, counter, bt.buffer, &opus, &haptics, false)
                            })
                        }
                    };
                    match report.map(|r| w.send(&r)) {
                        None => stats.encode_failed += 1,
                        Some(Ok(())) => {
                            stats.sent += 1;
                            if out == Out::Audio {
                                // (C13, final review 17/12: the F10 menu's speaker line shows it playing.)
                                super::super::speaker_sounded(true);
                            }
                        }
                        Some(Err(error)) => {
                            stats.failed += 1;
                            failures += 1;
                            if w.len == WriteLen::Exact && !w.ever_ok {
                                w.len = WriteLen::Padded;
                                tracing::warn!(error, output, "DualSense Bluetooth audio: the report's own length was refused; writing it padded from now on");
                            } else if !warned_failure {
                                warned_failure = true;
                                tracing::warn!(error, "DualSense Bluetooth audio: a write did not start");
                            }
                        }
                    }
                }
                if failures >= MOST_FAILURES {
                    break "every write failed for 2 s";
                }
            }
            if c.log && logged.elapsed() >= Duration::from_secs(5) {
                tracing::info!(
                    sent = stats.sent,
                    queue_full = stats.full,
                    late_skipped = stats.skipped,
                    failed = stats.failed,
                    encode_failed = stats.encode_failed,
                    reader_yield = stats.reader_yield,
                    haptics_short = haptics_feed.short,
                    speaker_short = speaker_feed.short,
                    motors = ?motors,
                    padded = writer.as_ref().is_some_and(|w| w.len == WriteLen::Padded),
                    "DualSense Bluetooth audio: levels"
                );
                stats = Stats::default();
                logged = Instant::now();
            }
        };
        // At the game's end `stop_rumble` already asked for the jack, in the
        // report that stops the motors.
        if speaker.is_some() && pad_alive(id) {
            set_speaker_route(id, SpeakerRoute::Headphones);
        }
        why
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn haptics_bt_switches_are_off_by_default() {
        let none = BtConfig::from_vars(|_| None);
        assert_eq!(
            none,
            BtConfig {
                haptics: Haptics::Off,
                speaker: false,
                report: 0x35,
                len: WriteLen::Exact,
                buffer: 48,
                volume: 0x64,
                muted: false,
                noise_cancel: false,
            }
        );
        assert!(!none.any());
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            BtConfig::from_vars(move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned()))
        };
        assert_eq!(vars(&[("LARP_DS_BT_HAPTICS", "1")]).haptics, Haptics::Hd);
        assert_eq!(vars(&[("LARP_DS_BT_HAPTICS", " HD ")]).haptics, Haptics::Hd);
        assert_eq!(vars(&[("LARP_DS_BT_HAPTICS", "rumble")]).haptics, Haptics::Rumble);
        assert_eq!(vars(&[("LARP_DS_BT_HAPTICS", "0")]).haptics, Haptics::Off);
        assert_eq!(vars(&[("LARP_DS_BT_HAPTICS", "what")]).haptics, Haptics::Off);
        assert!(vars(&[("LARP_DS_BT_SPEAKER", "on")]).any());
        // USB's switches do not start anything over Bluetooth.
        assert!(!vars(&[("LARP_DS_HAPTICS", "1"), ("LARP_DS_SPEAKER", "1")]).any());
        let c = vars(&[
            ("LARP_DS_BT_REPORT", "0x36"),
            ("LARP_DS_BT_LEN", "padded"),
            ("LARP_DS_BT_BUFFER", "4"),
            ("LARP_DS_SPEAKER_VOLUME", "50"),
            ("LARP_DS_BT_NC", "1"),
        ]);
        assert_eq!((c.report, c.len, c.buffer, c.volume, c.noise_cancel), (0x36, WriteLen::Padded, 16, 0x50, true));
        // 0x39 is not built here: the default stays.
        assert_eq!(vars(&[("LARP_DS_BT_REPORT", "39")]).report, 0x35);
        assert_eq!(vars(&[("LARP_DS_BT_BUFFER", "999")]).buffer, 255);
        assert_eq!(vars(&[("LARP_DS_BT_BUFFER", "x")]).buffer, 48);
        assert_eq!((speaker_volume(0), speaker_volume(100), speaker_volume(500)), (0x3d, 0x64, 0x64));
        // C13 (final review, 17/12): the volume back in percent, for the F10 menu's speaker line.
        assert_eq!(none.volume_percent(), 100);
        assert_eq!(c.volume_percent(), 48, "50 % is byte 0x50, 19 of 39 steps");
        assert_eq!(vars(&[("LARP_DS_SPEAKER_VOLUME", "0")]).volume_percent(), 0);
        assert_eq!(vars(&[("LARP_DS_SPEAKER_VOLUME", "2")]).volume_percent(), 1, "the byte's lowest step, not off (B33)");
    }

    #[test]
    fn haptics_bt_crc_seed_is_the_crc_of_0xa2() {
        assert_eq!(crc32(&[b"1234", b"56789"]), 0xcbf4_3926);
        // SAXense seeds its CRC with 0xEADA2D49: the CRC of the 0xA2 header.
        assert_eq!(crc32(&[&[0xa2]]), 0xeada_2d49);
    }

    #[test]
    fn haptics_bt_haptics_report_bytes() {
        let haptics: [u8; BT_HAPTICS_LEN] = std::array::from_fn(|i| i as u8 + 1);
        let r = bt_haptics_report(0x15, 0xab, 48, &haptics);
        assert_eq!(r.len(), 142);
        assert_eq!(report_len(BT_HAPTICS_REPORT), Some(142));
        assert_eq!(r[..13], [0x32, 0x50, 0x91, 7, 0xfe, 48, 48, 48, 48, 48, 0xab, 0x92, 64]);
        assert_eq!(r[13..77], haptics);
        assert!(r[77..138].iter().all(|&b| b == 0));
        assert_eq!(r[138..], crc32(&[&[0xa2], &r[..138]]).to_le_bytes());
        // Another buffer byte goes in all five places.
        let r = bt_haptics_report(0, 0, 32, &haptics);
        assert_eq!(r[5..10], [32; 5]);
    }

    #[test]
    fn haptics_bt_audio_report_bytes() {
        let haptics: [u8; BT_HAPTICS_LEN] = std::array::from_fn(|i| i as u8);
        for (id, len) in [(0x35, 334), (0x36, 398)] {
            let r = bt_audio_report(id, 3, 9, 48, &[1, 2, 3], &haptics, false).unwrap();
            assert_eq!(r.len(), len);
            assert_eq!(r[..13], [id, 0x30, 0x91, 7, 0xfe, 48, 48, 48, 48, 48, 9, 0x92, 64]);
            assert_eq!(r[13..77], haptics);
            assert_eq!(r[77..82], [0x93, 200, 1, 2, 3]);
            assert!(r[82..len - 4].iter().all(|&b| b == 0));
            assert_eq!(r[len - 4..], crc32(&[&[0xa2], &r[..len - 4]]).to_le_bytes());
            let jack = bt_audio_report(id, 3, 9, 48, &[1], &haptics, true).unwrap();
            assert_eq!(jack[77], 0x96);
        }
        assert!(bt_audio_report(0x35, 0, 0, 48, &[0; 201], &haptics, false).is_none());
        assert!(bt_audio_report(0x39, 0, 0, 48, &[], &haptics, false).is_none());
        assert!(bt_audio_report(0x32, 0, 0, 48, &[], &haptics, false).is_none());
        assert_eq!(bt_speaker_report(3, 9, &[1, 2, 3], &haptics), bt_audio_report(0x36, 3, 9, 48, &[1, 2, 3], &haptics, false));
    }

    #[test]
    fn haptics_bt_one_session_for_every_audio_report() {
        let mut s = Session::default();
        let got: Vec<(u8, u8)> = (0..18).map(|_| s.next()).collect();
        assert_eq!(got[0], (0, 0));
        assert_eq!(got[15], (15, 15));
        assert_eq!(got[16], (0, 16), "the sequence wraps at 16, the counter goes on");
        for _ in 18..256 {
            s.next();
        }
        assert_eq!(s.next(), (0, 0), "the counter wraps at 256");
    }

    #[test]
    fn haptics_bt_decimate_to_3_khz_i8() {
        let mut block = [[0.5f32, -0.25]; BLOCK];
        let out = decimate_haptics(&block, 1.0);
        assert!(out.chunks_exact(2).all(|f| f == [64, (-32i8) as u8]), "{out:?}");
        // Gain, and clamping.
        let out = decimate_haptics(&block, 4.0);
        assert!(out.chunks_exact(2).all(|f| f == [127, (-127i8) as u8]));
        // The mean of each 16 frames: a 3 kHz block of +1 then -1 per frame.
        for (i, f) in block.iter_mut().enumerate() {
            *f = if (i / 16) % 2 == 0 { [1.0, 0.0] } else { [-1.0, 0.0] };
        }
        let out = decimate_haptics(&block, 1.0);
        assert_eq!(out[..6], [127, 0, (-127i8) as u8, 0, 127, 0]);
        // Above the 3 kHz rate (alternating samples) averages out.
        for (i, f) in block.iter_mut().enumerate() {
            *f = [if i % 2 == 0 { 1.0 } else { -1.0 }; 2];
        }
        assert_eq!(decimate_haptics(&block, 1.0), [0; BT_HAPTICS_LEN]);
    }

    #[test]
    fn haptics_bt_speaker_squeezes_512_into_480_in_mono() {
        // 1 kHz at 48 kHz (48 samples a period) becomes 45 samples a period.
        let block: [[f32; 2]; BLOCK] = std::array::from_fn(|i| {
            let s = (i as f32 / 48.0 * std::f32::consts::TAU).sin() * 0.5;
            [s, s]
        });
        let out = speaker_frames(&block, 1.0);
        for (i, f) in out.iter().enumerate() {
            let want = (i as f32 / 45.0 * std::f32::consts::TAU).sin() * 0.5;
            assert!((f[0] - want).abs() < 0.01, "frame {i}: {} vs {want}", f[0]);
            assert_eq!(f[0], f[1]);
        }
        // Left and right become their mean on both; gain then clamping.
        let block = [[1.0f32, 0.0]; BLOCK];
        assert!(speaker_frames(&block, 1.0).iter().all(|f| *f == [0.5, 0.5]));
        assert!(speaker_frames(&block, 4.0).iter().all(|f| *f == [1.0, 1.0]));
        assert!(sounded(&[[0.0, 0.001]]));
        assert!(!sounded(&[[0.0, 0.00001]; 4]));
        assert!(!sounded(&[]));
    }

    #[test]
    fn haptics_bt_speaker_frames_survive_opus() {
        let mut bt = BtSpeaker::new().unwrap();
        let mut decoder = opus_pure::OpusDecoder::new(48_000, 2).unwrap();
        let haptics = [0u8; BT_HAPTICS_LEN];
        let mut session = Session::default();
        let mut heard = 0f32;
        for n in 0..20u8 {
            let frames: [[f32; 2]; BT_SPEAKER_FRAMES] = std::array::from_fn(|i| {
                let t = (usize::from(n) * BT_SPEAKER_FRAMES + i) as f32 / 48_000.0;
                let s = (t * 440.0 * std::f32::consts::TAU).sin() * 0.5;
                [s, s]
            });
            let opus = bt.encode(&frames).unwrap();
            // CBR: every frame is the full 200 bytes.
            assert_eq!(opus.len(), BT_SPEAKER_OPUS_LEN);
            let (sequence, counter) = session.next();
            let r = bt_audio_report(0x35, sequence, counter, 48, &opus, &haptics, false).unwrap();
            assert_eq!(r[1], (n & 0x0f) << 4);
            assert_eq!(r[10], n);
            let mut pcm = vec![0f32; BT_SPEAKER_FRAMES * 2];
            let got = decoder.decode(&r[79..279], BT_SPEAKER_FRAMES, &mut pcm).unwrap();
            assert_eq!(got, BT_SPEAKER_FRAMES);
            if n > 4 {
                heard = heard.max(pcm.iter().fold(0f32, |m, s| m.max(s.abs())));
            }
        }
        assert!(heard > 0.3, "the tone survives the codec: peak {heard}");
    }

    #[test]
    fn haptics_bt_pacer_never_bursts() {
        let t0 = Instant::now();
        let ms = |x: f64| t0 + Duration::from_secs_f64(x / 1000.0);
        let mut p = Pacer::new(t0);
        assert_eq!(p.poll(t0), Ok(0));
        let Err(wait) = p.poll(ms(1.0)) else { panic!("not due yet") };
        assert!((wait.as_secs_f64() * 1000.0 - 9.6667).abs() < 0.001, "{wait:?}");
        assert_eq!(p.poll(ms(10.667)), Ok(0));
        // 50 ms in: slots 2 and 3 (21.3 and 32 ms) were missed, slot 4 (42.7)
        // goes now, and the next is slot 5 at 53.3 ms: no catching up.
        assert_eq!(p.poll(ms(50.0)), Ok(2));
        assert!(p.poll(ms(50.0)).is_err());
        assert!(p.poll(ms(53.0)).is_err());
        assert_eq!(p.poll(ms(53.34)), Ok(0));
        // Over a long run: 93.75 reports a second, exactly.
        let mut p = Pacer::new(t0);
        let mut sent = 0;
        let mut t = t0;
        while t < t0 + Duration::from_secs(8) {
            match p.poll(t) {
                Ok(skipped) => {
                    assert_eq!(skipped, 0);
                    sent += 1;
                }
                Err(wait) => t += wait,
            }
        }
        assert_eq!(sent, 750);
    }

    #[test]
    fn haptics_bt_feed_keeps_a_little_back_and_lets_the_tail_out() {
        let mut ring = Ring::new(4096);
        let mut feed = Feed::default();
        let mut out = [[9.0f32; 2]; BLOCK];
        // One mixer frame: not enough to start.
        ring.push(&[0.5; 256], &[0.5; 256]);
        assert_eq!(feed.take(&mut ring, &mut out), 0);
        assert!(out.iter().all(|f| *f == [0.0; 2]));
        // Three: it starts, a block at a time.
        ring.push(&[0.5; 256], &[0.5; 256]);
        ring.push(&[0.5; 256], &[0.5; 256]);
        assert_eq!(feed.take(&mut ring, &mut out), BLOCK);
        assert!(out.iter().all(|f| *f == [0.5; 2]));
        // 256 left: a short block (zero after it), then it primes again.
        assert_eq!(feed.take(&mut ring, &mut out), 256);
        assert_eq!(out[255], [0.5; 2]);
        assert_eq!(out[256], [0.0; 2]);
        assert_eq!(feed.short, 1);
        // A short sound's tail waits two cycles at most.
        ring.push(&[0.25; 256], &[0.25; 256]);
        assert_eq!(feed.take(&mut ring, &mut out), 0);
        assert_eq!(feed.take(&mut ring, &mut out), 0);
        assert_eq!(feed.take(&mut ring, &mut out), 256);
        // Too much waiting: the oldest goes, latency stays bounded.
        for _ in 0..12 {
            ring.push(&[0.1; 256], &[0.1; 256]);
        }
        feed.take(&mut ring, &mut out);
        assert_eq!(ring.len, MOST_QUEUED - BLOCK);
    }

    /// Pushes `rate` frames a cycle (in the mixer's 256s) and takes a block
    /// a cycle, `drift` or not; the ring and the feed after `cycles`.
    fn run_feed(rate: f64, cycles: usize, drift: bool) -> (Ring, Feed) {
        let mut ring = Ring::new(8192);
        let mut feed = Feed::default();
        let mut out = [[0f32; 2]; BLOCK + 1];
        let mut pending = 0.0f64;
        let mut started = false;
        for _ in 0..cycles {
            pending += rate;
            while pending >= 256.0 {
                ring.push(&[0.5; 256], &[0.5; 256]);
                pending -= 256.0;
            }
            let n = if drift { feed.drift_len(&ring) } else { BLOCK };
            let got = feed.take(&mut ring, &mut out[..n]);
            if got > 0 && !started {
                // Count only what happens once it played.
                started = true;
                (ring.dropped, feed.short) = (0, 0);
            }
        }
        (ring, feed)
    }

    #[test]
    fn haptics_bt_speaker_drift_is_corrected_without_holes_or_cuts() {
        // The mixer 0.1 % fast and 0.1 % slow, over a minute: left alone the
        // ring overfills (frames cut) or runs dry (short blocks).
        let minute = 5625;
        let (ring, _) = run_feed(512.5, minute, false);
        assert!(ring.dropped > 0, "uncorrected, a fast mixer is cut");
        let (_, feed) = run_feed(511.5, minute, false);
        assert!(feed.short > 0, "uncorrected, a slow mixer runs dry");
        // Corrected: neither, and the level stays near its aim.
        for rate in [512.5, 511.5, 512.0, 512.05, 511.95] {
            let (ring, feed) = run_feed(rate, minute, true);
            assert_eq!((ring.dropped, feed.short), (0, 0), "rate {rate}");
            let level = feed.level.unwrap();
            assert!((level - DRIFT_TARGET).abs() < 2.0 * DRIFT_BAND, "rate {rate}: level {level}");
        }
        // The length: a frame more above the band, a frame less below, a
        // block while not playing.
        let mut feed = Feed::default();
        let mut ring = Ring::new(4096);
        assert_eq!(feed.drift_len(&ring), BLOCK);
        feed.primed = true;
        ring.len = 2 * BLOCK;
        assert_eq!(feed.drift_len(&ring), BLOCK);
        let mut feed = Feed { primed: true, ..Feed::default() };
        ring.len = 2 * BLOCK + 200;
        assert_eq!(feed.drift_len(&ring), BLOCK + 1);
        let mut feed = Feed { primed: true, ..Feed::default() };
        ring.len = 2 * BLOCK - 200;
        assert_eq!(feed.drift_len(&ring), BLOCK - 1);
        // The haptics fit theirs to 512: the 513th goes, the 511th repeats.
        let taken: Vec<[f32; 2]> = (0..BLOCK + 1).map(|i| [i as f32, 0.0]).collect();
        let fit = fit_block(&taken);
        assert_eq!((fit[0][0], fit[BLOCK - 1][0]), (0.0, (BLOCK - 1) as f32));
        let fit = fit_block(&taken[..BLOCK - 1]);
        assert_eq!((fit[BLOCK - 2][0], fit[BLOCK - 1][0]), ((BLOCK - 2) as f32, (BLOCK - 2) as f32));
        assert_eq!(fit_block(&[]), [[0.0; 2]; BLOCK]);
        // 513 and 511 frames squeeze into 480 as smoothly as 512: a 1 kHz
        // tone (48 samples a period) keeps its shape.
        for n in [BLOCK - 1, BLOCK + 1] {
            let block: Vec<[f32; 2]> =
                (0..n).map(|i| [(i as f32 / 48.0 * std::f32::consts::TAU).sin() * 0.5; 2]).collect();
            let out = speaker_frames(&block, 1.0);
            let step = n as f32 / BT_SPEAKER_FRAMES as f32;
            for (i, f) in out.iter().enumerate() {
                let want = (i as f32 * step / 48.0 * std::f32::consts::TAU).sin() * 0.5;
                assert!((f[0] - want).abs() < 0.01, "{n}: frame {i}: {} vs {want}", f[0]);
            }
        }
    }

    #[test]
    fn haptics_bt_one_stream_a_process() {
        let owner = AtomicU64::new(NO_OWNER);
        assert!(claim(&owner, 3));
        assert!(claim(&owner, 3), "the owner keeps it");
        assert!(!claim(&owner, 7), "a second pad waits");
        release(&owner, 7);
        assert!(!claim(&owner, 7), "only the owner lets it go");
        release(&owner, 3);
        assert!(claim(&owner, 7), "then the next pad takes over");
    }

    #[test]
    fn haptics_bt_rumble_goes_to_the_reader_seldom_but_stops_at_once() {
        let step = |k: u16| (u32::from(k) * 65535 / 32) as u16;
        // No change: nothing.
        assert!(!publish_rumble((step(8), 0), (step(8), 0), 5));
        // A stop goes at once, on any cycle, on either motor.
        assert!(publish_rumble((step(1), 0), (0, 0), 1));
        assert!(publish_rumble((step(8), step(8)), (step(8), 0), 3));
        // A move of two steps waits for every fifth cycle.
        assert!(!publish_rumble((0, 0), (step(2), 0), 4));
        assert!(publish_rumble((0, 0), (step(2), 0), 5));
        assert!(publish_rumble((step(10), step(4)), (step(10), step(6)), 10));
        // One step is not worth a write.
        assert!(!publish_rumble((step(10), 0), (step(11), 0), 5));
        assert!(!publish_rumble((0, 0), (step(1), 0), 5));
        // A haptic sound held for a second: at most 19 writes, not 47.
        let mut e = Envelope::default();
        let mut sent = (0, 0);
        let mut writes = 0;
        for cycle in 1..=94u64 {
            let amp = 0.3 + 0.2 * ((cycle as f32) * 0.9).sin();
            let block: Vec<[f32; 2]> =
                (0..BLOCK).map(|i| [(i as f32 / 48.0 * std::f32::consts::TAU).sin() * amp, 0.0]).collect();
            let now = e.update(&block, 1.0);
            if publish_rumble(sent, now, cycle) {
                sent = now;
                writes += 1;
            }
        }
        assert!(writes <= 19, "{writes}");
        assert!(writes > 0);
    }

    #[test]
    fn haptics_bt_streams_idle_after_two_seconds_and_send_one_report_a_cycle() {
        let mut a = Activity::default();
        assert!(!a.active(0));
        a.note(10, true);
        a.note(11, false);
        assert!(a.active(11));
        assert!(a.active(10 + IDLE_CYCLES - 1));
        assert!(!a.active(10 + IDLE_CYCLES));
        // The speaker's report carries the haptics too: never two a cycle.
        assert_eq!(pick(true, true, true, true), Out::Audio);
        assert_eq!(pick(false, false, true, true), Out::Audio);
        assert_eq!(pick(true, true, true, false), Out::Haptics);
        assert_eq!(pick(true, false, true, false), Out::Nothing);
        assert_eq!(pick(false, true, false, false), Out::Nothing);
        assert_eq!(pick(true, true, false, true), Out::Haptics);
    }

    #[test]
    fn haptics_bt_rumble_follows_the_envelope() {
        let mut e = Envelope::default();
        assert_eq!(e.update(&[[0.0; 2]; BLOCK], 1.0), (0, 0));
        // A sine of peak 0.5 on the left: half speed on the left motor.
        let block: Vec<[f32; 2]> =
            (0..BLOCK).map(|i| [(i as f32 / 48.0 * std::f32::consts::TAU).sin() * 0.5, 0.0]).collect();
        let (low, high) = e.update(&block, 1.0);
        assert!((i32::from(low) - 32768).abs() < 1100, "{low}");
        assert_eq!(high, 0);
        // It lets go over a few cycles, then is still.
        let quiet = [[0.0f32; 2]; BLOCK];
        let mut falls = vec![low];
        for _ in 0..12 {
            falls.push(e.update(&quiet, 1.0).0);
        }
        assert!(falls.windows(2).all(|w| w[1] <= w[0]), "{falls:?}");
        assert!(falls[1] > 0 && *falls.last().unwrap() == 0, "{falls:?}");
        // Gain, clamped to full speed; nonsense is still.
        assert_eq!(e.update(&[[1.0, 1.0]; BLOCK], 4.0), (65535, 65535));
        let mut e = Envelope::default();
        assert_eq!(e.update(&[[f32::NAN, f32::INFINITY]; 4], 1.0), (0, 0));
    }

    /// B33: 0 % is the speaker off (no stream speaker, no route), not the
    /// pad's lowest volume; the F10 menu's volume lowers the byte, 0 turns
    /// it off too.
    #[test]
    fn volume_zero_desliga() {
        use super::super::live::Route;
        let vars = |pairs: &'static [(&'static str, &'static str)]| {
            BtConfig::from_vars(move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned()))
        };
        let zero = vars(&[("LARP_DS_BT_SPEAKER", "1"), ("LARP_DS_SPEAKER_VOLUME", "0")]);
        assert!(zero.muted);
        assert_eq!(zero.volume_percent(), 0);
        assert_eq!(speaker_byte(&zero, None, None), None);
        assert_eq!(speaker_byte(&zero, None, Some(100)), Some(0x64), "the player's volume wins over the variable");
        let on = vars(&[("LARP_DS_BT_SPEAKER", "1")]);
        assert!(!on.muted);
        assert_eq!(speaker_byte(&on, None, None), Some(0x64));
        assert_eq!(speaker_byte(&on, None, Some(0)), None, "the player's 0");
        assert_eq!(speaker_byte(&on, None, Some(50)), Some(speaker_volume(50)));
        assert_eq!(speaker_byte(&on, Some(Route::Pc), Some(50)), None, "the PC alone");
        let one = vars(&[("LARP_DS_BT_SPEAKER", "1"), ("LARP_DS_SPEAKER_VOLUME", "1")]);
        assert_eq!(speaker_byte(&one, None, None), Some(0x3d), "1 % is the lowest step, still on");
        // No switch: only the player's route turns it on.
        let none = BtConfig::from_vars(|_| None);
        assert_eq!(speaker_byte(&none, None, None), None);
        assert_eq!(speaker_byte(&none, Some(Route::Pad), None), Some(0x64));
        assert_eq!(speaker_byte(&none, Some(Route::Both), Some(25)), Some(speaker_volume(25)));
    }
}
