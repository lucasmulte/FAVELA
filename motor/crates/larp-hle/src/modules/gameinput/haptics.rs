//! DualSense audio from the title's mixer, all of it opt-in (nothing runs
//! without its variable, and any failure leaves the game as it was):
//!
//! - `LARP_DS_HAPTICS=1`: the `PadHaptics` mix group, the PS5 build's
//!   haptic sounds, played on the controller's actuators (channels 3 and 4
//!   of its 4-channel USB audio endpoint). `LARP_HAPTICS_GAIN_DB` (default
//!   +8) and `LARP_HAPTICS_LOG=1` as in the forks.
//! - `LARP_DS_SPEAKER=1`: chosen mix groups copied to the controller's
//!   built-in speaker (channels 1 and 2 of the same endpoint), the way the
//!   PS5 plays the police radio and phone calls on the pad. The TV keeps
//!   playing them as before: this is a copy, the title's buffers are only
//!   read. `LARP_DS_SPEAKER_GROUPS=name,name,0xhash` picks the groups
//!   (`SpchDsp_*` stands for all sixteen `SpchDsp_0`..`SpchDsp_15`; default
//!   `ScannerPos,ScannerFE,SpchDsp_*`, the police scanner and the phone
//!   call, whichever `SpchDsp` slot the title gives the call);
//!   `LARP_SPEAKER_GAIN_DB` (default 0).
//! - `LARP_MIX_PROBE=1` (read only): once a second, one log line per mix
//!   group that sounded, with its index, name hash, resolved name and RMS
//!   and peak, to find which group a phone call lights up.
//! - FAVELA, the speaker's finder (off by default since 18/12, B31:
//!   `LARP_DS_SPEAKER_FIND=1` turns it on with a speaker, USB or
//!   Bluetooth; read only; it stops looking once its lines are spent): a line
//!   when a mix group outside the speaker's list starts sounding after
//!   [`FIND_QUIET_S`] of silence, at most [`FIND_LINES_PER_GROUP`] a group,
//!   so that a player's log tells which group a phone call lights up (the
//!   call's time against the lines) without the probe's line a second.
//!
//! FAVELA (F10 input plan, P2, 18/12): the F10 menu sets the speaker live
//! ([`live`]): off, the calls, or the calls and the police radio; its
//! volume (0 is silent, USB and Bluetooth) and gain; and where a call is
//! heard ([`live::Route`], `ds_audio_route`): in the pad and the PC (a copy),
//! in the pad alone (the groups the pad plays are then silenced in the
//! title's mix while the pad takes sound, [`only_pad_silences`]), in the PC
//! alone, or with the speaker off. The player's choice wins over the
//! variables, which say what its default is. Over USB the speaker plays a mono mix (L+R)/2, as over
//! Bluetooth. The probe's lines carry each group's channel count.
//!
//! Ported (GPL-3.0) from larpcity-larp's
//! `crates/larp-hle/src/modules/gameinput/haptics.rs` (076ed5d, with
//! bb3ce1d, b563284 and c2549c2; Mert Bak and contributors), itself a port
//! of lobomfz/VIctory-xmem#273 (`crates/victory-loader/src/haptics.rs`,
//! f9b5585; the same file in ReVIctory b45d17f), and Darner's
//! `crates/darner-hle/src/modules/gameinput/haptics.rs`. Changed here: the
//! detour is the loader's, placed from the build's hook table
//! (`larp_game::hooks::MixOutput`, `apps/larp` `hooks.rs`
//! `dualsense_audio`); everything is opt-in; groups are also chosen by
//! their name's hash (+0x810, read from memory on build b99f876b, not used
//! by the forks); the speaker channels, the probe, and WASAPI through raw
//! COM calls (`windows-sys`) in place of the `windows` crate.
//!
//! Sounds meant for the pad's actuators carry effect route 7, which the
//! mixer sends to the `PadHaptics` mix group. A mix group is one of the
//! title's software submixes: per channel, a buffer of 256 floats each
//! mixer frame (pointers at group+0x670, channel count at group+0x7d0, the
//! joaat of its lowercase name at group+0x810). The Xbox build makes
//! `PadHaptics` but gives it no output, so it reaches no speaker. The
//! detour sits in front of the mixer's per-group output step (title
//! +0x4e59960, run on the title's mixer thread once per frame for each live
//! group, after the frame's mix and effects): it copies the groups we want
//! into rings, and a thread of ours plays the rings through WASAPI in
//! shared mode. A group with nothing to play is skipped by the title, and
//! the endpoint then plays silence.
//!
//! The phone call: FAVELA 13/12, one of the sixteen `SpchDsp` groups,
//! whichever the title gives it (see [`DEFAULT_SPEAKER_GROUPS`]); what
//! follows was written before the probe found it. The forks say the
//! world's speakers, TVs and phone calls, go through the convolution DSP
//! (`modules::dsp`, `XDspSubmitCommand`), which our HLE runs, before
//! coming back into the mixer. If the probe shows the call in a group
//! shared with other voices (`Speech`), the other capture point is the
//! DSP's own output: the stream whose impulse response is the phone's,
//! copied in `ConvolutionState::process` into [`speaker_push`]. Not wired
//! (`dsp.rs` is not touched here); a call over a known group goes by name.
//!
//! Bluetooth (the user's pad): Windows makes no audio endpoint for a
//! DualSense over Bluetooth, so the player finds nothing and logs so once.
//! The pad takes its haptics and speaker sound in HID output reports
//! instead, which [`bt`] sends with switches of its own, all off by default
//! (`LARP_DS_BT_HAPTICS`, `LARP_DS_BT_SPEAKER`; see there). They read the
//! same rings, so the mixer is hooked for them too.
//! FAVELA: [`bt::start`] runs for a Bluetooth DualSense a pad reader of
//! `playstation` opens, and for one SDL owns (`super::sdl`, the pads'
//! source since 10/12): before, only the former, so with SDL the stream
//! never started and the speaker stayed silent over Bluetooth.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

mod bt;
pub(super) use bt::{hd_haptics as bt_hd_haptics, start as bt_start, wanted as bt_wanted};
pub use bt::{
    BT_HAPTICS_LEN, BT_HAPTICS_REPORT, BT_SPEAKER_FRAMES, BT_SPEAKER_OPUS_LEN, BtSpeaker, bt_audio_report,
    bt_haptics_report, bt_speaker_report, report_len,
};

/// In the mix group manager: group count (u32) and the groups (pointer).
const GROUP_COUNT: usize = 0x14;
const GROUPS: usize = 0x18;
const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count, the joaat of its
/// lowercase name.
const GROUP_BUFFERS: usize = 0x670;
const GROUP_CHANNELS: usize = 0x7d0;
const GROUP_HASH: usize = 0x810;
/// Output object and send count, for the haptics log.
const GROUP_OUTPUT: usize = 0x7b0;
const GROUP_SENDS: usize = 0x7cc;
/// Most groups and channels believed; beyond them the manager is not read.
const MOST_GROUPS: u32 = 1024;
const MOST_CHANNELS: usize = 16;

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
/// Most frames kept waiting for the player (~43 ms).
const BACKLOG: usize = 2048;
const DEFAULT_HAPTICS_GAIN_DB: f32 = 8.0;
const DEFAULT_SPEAKER_GAIN_DB: f32 = 0.0;
/// Most groups sent to the speaker: one bit each in [`SpeakerMix`]'s
/// `seen`, so at most 32. (It was 8 while the default list had three
/// names; the list is now the scanner's two groups and the sixteen
/// `SpchDsp` slots.) The list's length costs nothing per frame: a frame
/// never waits for a listed group that does not come (see [`SpeakerMix`]).
const MOST_SPEAKER_GROUPS: usize = 32;
const _: () = assert!(MOST_SPEAKER_GROUPS <= u32::BITS as usize);
/// A frame that no later group closes (the speaker's groups all went
/// quiet) goes out once it is this old: a little over one mixer frame
/// (256 samples at 48 kHz, 5.3 ms). It is not a wait for the list's other
/// groups: a group the title does not run that frame is never waited for.
const SPEAKER_HOLD: Duration = Duration::from_millis(6);

/// The mix groups' names in build b99f876b (the functions that create them
/// lie between title+0x5cb1ab0 and +0x5cb3108), for the probe's lines and
/// the speaker's list. `SpchDsp_%d` is [`SPEECH_DSP_GROUPS`].
const KNOWN_GROUPS: &[&str] = &["PadHaptics", "ScannerPos", "ScannerFE", "Speech", "Filtered Bandpass", "HdSt"];
/// The title's sixteen speech-DSP groups, `SpchDsp_0`..`SpchDsp_15`
/// (`SpchDsp_3` was mix group 120 and `SpchDsp_6` 123 on 13/12). `SpchDsp_*` in
/// `LARP_DS_SPEAKER_GROUPS` stands for all of them.
const SPEECH_DSP_GROUPS: usize = 16;
const SPEECH_DSP_PREFIX: &str = "SpchDsp_";
/// The speaker's groups when `LARP_DS_SPEAKER_GROUPS` names none: the
/// police scanner and the phone call. The call has no fixed group: it gets
/// one of the `SpchDsp` slots. On 13/12 the probe (`LARP_MIX_PROBE=1`) saw
/// the story's 45 s call sound in `SpchDsp_3` (index 120) and nowhere else
/// in the run, while `Speech` carried the rest of the dialogue; the same
/// call in the evening's 0.6.12 run sounded in `SpchDsp_6` (index 123, the
/// finder's line at the call's time, same +2.8 dB peak) and so missed the
/// speaker, whose list then had `SpchDsp_3` alone. In both runs that log
/// the groups (that probe's and that finder's) a `SpchDsp` group sounded
/// only during the call, one slot at a time, so all sixteen are listed:
/// the slots that are not in use are not run by the title and cost
/// nothing (see [`SpeakerMix`]).
const DEFAULT_SPEAKER_GROUPS: &[&str] = &["ScannerPos", "ScannerFE", "SpchDsp_*"];

/// `SpchDsp_N`'s name.
fn speech_dsp_name(n: usize) -> String {
    format!("{SPEECH_DSP_PREFIX}{n}")
}

/// The finder: the silence after which a group sounding again is a line,
/// and the most lines a group and a run get.
const FIND_QUIET_S: u64 = 4;
const FIND_LINES_PER_GROUP: u32 = 60;
const FIND_MOST_LINES: u32 = 1500;

/// Jenkins' one-at-a-time hash of the lowercase name, as the title hashes
/// its names.
pub fn joaat(name: &str) -> u32 {
    let mut h = 0u32;
    for b in name.bytes() {
        h = h.wrapping_add(u32::from(b.to_ascii_lowercase()));
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

/// The known name with this hash, if any.
fn group_name(hash: u32) -> Option<String> {
    KNOWN_GROUPS
        .iter()
        .map(|n| (*n).to_owned())
        .chain((0..SPEECH_DSP_GROUPS).map(speech_dsp_name))
        .find(|n| joaat(n) == hash)
}

/// A switch's value: off for `0`, `off`, `false`, `no` (a default-on switch).
fn off(raw: Option<&str>) -> bool {
    raw.map(str::trim)
        .is_some_and(|v| v == "0" || ["off", "false", "no"].iter().any(|w| v.eq_ignore_ascii_case(w)))
}

/// A switch's value: on for `1`, `on`, `true`, `yes`.
fn on(raw: Option<&str>) -> bool {
    raw.map(str::trim)
        .is_some_and(|v| v == "1" || ["on", "true", "yes"].iter().any(|w| v.eq_ignore_ascii_case(w)))
}

/// A gain in dB to linear, clamped to ±24 dB; `default_db` when absent or
/// not a number.
fn gain(raw: Option<&str>, default_db: f32) -> f32 {
    let db = raw
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite())
        .unwrap_or(default_db)
        .clamp(-24.0, 24.0);
    10f32.powf(db / 20.0)
}

/// The speaker's groups: names (hashed, any case) or `0x` hashes, comma
/// separated, `SpchDsp_*` (any case) for the sixteen `SpchDsp` groups; the
/// defaults ([`DEFAULT_SPEAKER_GROUPS`]) when none is given. At most
/// [`MOST_SPEAKER_GROUPS`], without repeats.
fn speaker_groups(raw: Option<&str>) -> Vec<u32> {
    let mut hashes = Vec::new();
    let given: Vec<&str> = raw.unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    let items = if given.is_empty() { DEFAULT_SPEAKER_GROUPS } else { &given[..] };
    let mut add = |h: u32| {
        if !hashes.contains(&h) && hashes.len() < MOST_SPEAKER_GROUPS {
            hashes.push(h);
        }
    };
    for &item in items {
        let hex = item.strip_prefix("0x").or_else(|| item.strip_prefix("0X"));
        let all_speech_dsp = item.len() == SPEECH_DSP_PREFIX.len() + 1
            && item.ends_with('*')
            && item.get(..SPEECH_DSP_PREFIX.len()).is_some_and(|p| p.eq_ignore_ascii_case(SPEECH_DSP_PREFIX));
        match hex.map(|h| u32::from_str_radix(h, 16)) {
            Some(Ok(h)) => add(h),
            Some(Err(_)) => tracing::warn!(item, "LARP_DS_SPEAKER_GROUPS: not a hash; left out"),
            None if all_speech_dsp => (0..SPEECH_DSP_GROUPS).for_each(|n| add(joaat(&speech_dsp_name(n)))),
            None => add(joaat(item)),
        }
    }
    hashes
}

/// What the variables ask for.
#[derive(Debug, Clone, PartialEq)]
struct Config {
    haptics: bool,
    speaker: bool,
    probe: bool,
    /// The speaker's finder, when `LARP_DS_SPEAKER_FIND` turns it on (B31:
    /// off by default; it runs only with a speaker on: [`finding`]).
    find: bool,
    /// `LARP_SPEAKER_GAIN_DB` is set: it wins over the menu's gain.
    speaker_gain_set: bool,
    log: bool,
    haptics_gain: f32,
    speaker_gain: f32,
    speaker_groups: Vec<u32>,
}

impl Config {
    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            haptics: on(var("LARP_DS_HAPTICS").as_deref()),
            speaker: on(var("LARP_DS_SPEAKER").as_deref()),
            probe: on(var("LARP_MIX_PROBE").as_deref()),
            find: on(var("LARP_DS_SPEAKER_FIND").as_deref()),
            speaker_gain_set: var("LARP_SPEAKER_GAIN_DB").is_some_and(|v| !v.trim().is_empty()),
            log: on(var("LARP_HAPTICS_LOG").as_deref()),
            haptics_gain: gain(var("LARP_HAPTICS_GAIN_DB").as_deref(), DEFAULT_HAPTICS_GAIN_DB),
            speaker_gain: gain(var("LARP_SPEAKER_GAIN_DB").as_deref(), DEFAULT_SPEAKER_GAIN_DB),
            speaker_groups: speaker_groups(var("LARP_DS_SPEAKER_GROUPS").as_deref()),
        }
    }

    fn plays(&self) -> bool {
        self.haptics || self.speaker
    }
}

fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| Config::from_vars(|k| std::env::var(k).ok()))
}

/// `LARP_DS_HAPTICS`: the actuators play the title's haptics by USB audio
/// (the pad's reader then sets the rumble emulation bits only while a motor
/// runs, which would silence them).
pub(super) fn haptics_on() -> bool {
    config().haptics
}

/// Whether anything here was asked for: without it the mixer is not hooked.
/// FAVELA: a route chosen by the player counts, the PC's too (the mixer can
/// only be hooked at the start, and the route changes while the game runs).
pub fn wanted() -> bool {
    wants(config(), bt::bt_config()) || live::route().is_some() || crate::voz::quer_som()
}

/// FAVELA (M-S1): what the speaker plays now: the player's choice of sounds
/// when the route (or, with none chosen, a variable) has the pad play.
fn speaker_mode(c: &Config, b: &bt::BtConfig) -> live::Speaker {
    if capture_speaker(c, b) { live::content() } else { live::Speaker::Off }
}

/// FAVELA (M-S1): whether `hash` is a group the speaker takes in `mode`:
/// any of its list with the radio, only the calls' (`SpchDsp_*`) without.
fn speaker_takes(mode: live::Speaker, hash: u32) -> bool {
    match mode {
        live::Speaker::Off => false,
        live::Speaker::CallsRadio => true,
        live::Speaker::Calls => is_call_group(hash),
    }
}

/// The sixteen `SpchDsp` groups' hashes: a phone call's.
fn is_call_group(hash: u32) -> bool {
    static CALLS: OnceLock<Vec<u32>> = OnceLock::new();
    CALLS.get_or_init(|| (0..SPEECH_DSP_GROUPS).map(|n| joaat(&speech_dsp_name(n))).collect()).contains(&hash)
}

/// FAVELA (20/12): which speech group `hash` is, for `crate::voz`: 0 is
/// `Speech`, 1 to 16 the calls' `SpchDsp` groups.
pub(crate) fn speech_group(hash: u32) -> Option<usize> {
    static GROUPS: OnceLock<Vec<u32>> = OnceLock::new();
    let names = || std::iter::once(joaat("Speech")).chain((0..SPEECH_DSP_GROUPS).map(|n| joaat(&speech_dsp_name(n)))).collect();
    GROUPS.get_or_init(names).iter().position(|&h| h == hash)
}

/// FAVELA (20/12): the frame of `group` to the voice by AI and its probe
/// (`crate::voz`), before the pad's copy is taken.
///
/// # Safety
/// As [`read_group`].
unsafe fn voice_frame(group: usize) {
    // SAFETY: by contract; only these fields leave it, not its slices.
    let Some((hash, channels, buffers)) = (unsafe { read_group(group) }).map(|g| (g.hash, g.channels, g.buffers)) else {
        return;
    };
    // (The reader's probe looks at every group: which one a cutscene's voices are in is not known.)
    if speech_group(hash).is_none() && !crate::voz::leitor::sonda() {
        return;
    }
    // SAFETY: the group's channel pointers, as many as it says.
    let at: [*mut f32; MOST_CHANNELS] =
        std::array::from_fn(|ch| if ch < channels { unsafe { std::ptr::read_volatile(buffers.add(ch)) } } else { std::ptr::null_mut() });
    // (Channels that share a buffer, or lack one, are not two to write to: left alone.)
    if (0..channels).any(|a| at[a].is_null() || (0..a).any(|b| (at[a] as usize).abs_diff(at[b] as usize) < FRAME * size_of::<f32>())) {
        return;
    }
    // SAFETY: distinct buffers of FRAME floats each for this step, which
    // the title reads only after it.
    let mut frames: [&mut [f32]; MOST_CHANNELS] =
        std::array::from_fn(|ch| if ch < channels { unsafe { std::slice::from_raw_parts_mut(at[ch], FRAME) } } else { &mut [][..] });
    crate::voz::bloco(hash, &mut frames[..channels]);
}

/// FAVELA (M-S1): the speaker's gain now: `LARP_SPEAKER_GAIN_DB`'s when
/// set, else the F10 menu's (0 dB by default).
fn speaker_gain_now(c: &Config) -> f32 {
    if c.speaker_gain_set {
        c.speaker_gain
    } else {
        10f32.powf(live::gain_db().clamp(-24.0, 24.0) / 20.0)
    }
}

/// FAVELA (M-S1, B33): the USB speaker's gain with the menu's volume (0 is
/// silent; Bluetooth's volume goes in the pad's route instead).
fn usb_speaker_gain(c: &Config) -> f32 {
    speaker_gain_now(c) * f32::from(live::volume_set().unwrap_or(100).min(100)) / 100.0
}

/// FAVELA (M-S1): the USB player plays the speaker (the player's route, else
/// its variable).
fn usb_speaker_on(c: &Config) -> bool {
    live::pad_plays(live::route(), c.speaker)
}

/// Contract C9 (F10 input plan, 16/12; M-S1, M-S3), and the owner's order of
/// 19/12: the pad's speaker set live by the F10 menu and by the settings
/// file (`ds_audio_route`, `ds_audio_content`, `ds_speaker_volume`).
pub mod live {
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

    /// What the pad's speaker plays.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Speaker {
        Off,
        /// The phone's calls.
        Calls,
        /// The calls and the police radio.
        CallsRadio,
    }

    /// Where the calls (and the radio, if chosen) are heard.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Route {
        /// In the pad alone.
        Pad,
        /// In the PC alone: the pad's speaker plays nothing.
        Pc,
        /// In both, as a PS5 does.
        Both,
        /// The pad's speaker off. To the ear as [`Route::Pc`]: a call is
        /// never taken out of the game.
        Off,
    }

    /// For the tests that set or read what is chosen here: one at a time.
    #[cfg(test)]
    pub(crate) fn test_alone() -> std::sync::MutexGuard<'static, ()> {
        static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        ALONE.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 0 none chosen (the variables say), else [`Route`]'s place plus one.
    static ROUTE: AtomicU8 = AtomicU8::new(0);
    static CALLS_ALONE: AtomicBool = AtomicBool::new(false);
    /// In percent; [`NO_VOLUME`]: none chosen.
    static VOLUME: AtomicU8 = AtomicU8::new(NO_VOLUME);
    const NO_VOLUME: u8 = u8::MAX;
    /// The gain in dB, as `f32` bits.
    static GAIN_DB: AtomicU32 = AtomicU32::new(0);

    /// Where the calls are heard from now on; `None`: as the variables say
    /// (`LARP_DS_SPEAKER`, `LARP_DS_BT_SPEAKER`: both places). The USB player
    /// starts now if it was not running.
    pub fn set_route(route: Option<Route>) {
        let to = route.map_or(0, |r| r as u8 + 1);
        if ROUTE.swap(to, Ordering::Relaxed) != to {
            tracing::info!(target: "larp_gpu::host", ?route, "DualSense audio: where the calls are heard (ds_audio_route)");
        }
        if matches!(route, Some(Route::Pad | Route::Both)) {
            super::start_player();
        }
    }

    /// The route the player chose, if any.
    pub fn route() -> Option<Route> {
        let at = usize::from(ROUTE.load(Ordering::Relaxed)).checked_sub(1)?;
        [Route::Pad, Route::Pc, Route::Both, Route::Off].get(at).copied()
    }

    /// Whether the pad's speaker plays with `route`, `var` its variable's word.
    pub(in super::super) fn pad_plays(route: Option<Route>, var: bool) -> bool {
        route.map_or(var, |r| matches!(r, Route::Pad | Route::Both))
    }

    /// What the speaker plays while it is on: the police radio too, or not.
    pub fn set_radio(on: bool) {
        CALLS_ALONE.store(!on, Ordering::Relaxed);
    }

    pub fn content() -> Speaker {
        if CALLS_ALONE.load(Ordering::Relaxed) { Speaker::Calls } else { Speaker::CallsRadio }
    }

    /// The gain in dB, as last set.
    pub fn gain_db() -> f32 {
        f32::from_bits(GAIN_DB.load(Ordering::Relaxed))
    }

    pub fn set_gain_db(db: f32) {
        GAIN_DB.store(db.to_bits(), Ordering::Relaxed);
    }

    /// The speaker's volume, in percent (0 is silent); `None`: as
    /// `LARP_DS_SPEAKER_VOLUME` says over Bluetooth, whole over USB.
    pub fn set_volume(pct: Option<u8>) {
        VOLUME.store(pct.map_or(NO_VOLUME, |p| p.min(100)), Ordering::Relaxed);
    }

    /// The volume the player chose, if any.
    pub fn volume_set() -> Option<u8> {
        Some(VOLUME.load(Ordering::Relaxed)).filter(|&v| v != NO_VOLUME)
    }
}

/// Contract C13 (F10 art, 17/12): what the pad's speaker does now, for its
/// picture on the Controle tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpeakerNow {
    #[default]
    Off,
    Playing,
    Muted,
    /// Headphones in the pad: they play instead.
    Headset,
}

/// C13 (B5): the speaker sounded this recently: it is playing.
const PLAYING_WITHIN_MS: u64 = 300;

/// C13 (B5): when frames last went to the pad's speaker (ms of
/// [`super::chord::now_ms`], plus one: 0 is never), by USB or (final
/// review, 17/12) by Bluetooth's Opus frames.
static SPEAKER_WRITTEN: AtomicU64 = AtomicU64::new(0);
/// Whether the speaker's last frames went by Bluetooth (its own volume,
/// `LARP_DS_SPEAKER_VOLUME`, counts then).
static SPEAKER_BY_BT: AtomicBool = AtomicBool::new(false);

/// C13 (B5): frames went to the pad's speaker now, by Bluetooth (`bt`) or USB.
fn speaker_sounded(bt: bool) {
    SPEAKER_BY_BT.store(bt, Ordering::Relaxed);
    SPEAKER_WRITTEN.store(super::chord::now_ms() + 1, Ordering::Relaxed);
}

/// Contract C13: what the pad's speaker does now: playing when it is on
/// (`LARP_DS_SPEAKER`, Bluetooth's, or the menu's choice) and sounded in
/// the last 300 ms; muted when it is on at volume 0 (the menu's, else over
/// Bluetooth `LARP_DS_SPEAKER_VOLUME`'s) or off; the headset is phase 2
/// (never yet).
pub fn speaker_now() -> SpeakerNow {
    let (c, b) = (config(), bt::bt_config());
    let on = capture_speaker(c, b);
    let written = SPEAKER_WRITTEN.load(Ordering::Relaxed).checked_sub(1);
    // (Bluetooth's volume where it sounded last, or where it is the only way on.)
    let by_bt = b.speaker && (SPEAKER_BY_BT.load(Ordering::Relaxed) || !c.speaker);
    let volume = live::volume_set().unwrap_or(if by_bt { b.volume_percent() } else { 100 });
    speaker_state(on, volume, written.map(|at| super::chord::now_ms().saturating_sub(at)))
}

/// C13 (B5): [`speaker_now`] from whether the speaker is `on`, its
/// `volume` and how long ago it last sounded (`None`: never).
fn speaker_state(on: bool, volume: u8, since_ms: Option<u64>) -> SpeakerNow {
    if !on || volume == 0 {
        SpeakerNow::Muted
    } else if since_ms.is_some_and(|ms| ms <= PLAYING_WITHIN_MS) {
        SpeakerNow::Playing
    } else {
        SpeakerNow::Off
    }
}

fn wants(c: &Config, b: &bt::BtConfig) -> bool {
    c.plays() || c.probe || b.any()
}

/// Whether the mixer hook copies `PadHaptics` (for USB or Bluetooth).
fn capture_haptics(c: &Config, b: &bt::BtConfig) -> bool {
    c.haptics || b.haptics != bt::Haptics::Off
}

/// Whether the mixer hook copies the speaker's groups (for USB or Bluetooth;
/// FAVELA: the player's route first).
fn capture_speaker(c: &Config, b: &bt::BtConfig) -> bool {
    live::pad_plays(live::route(), c.speaker || b.speaker)
}

/// Whether the speaker's finder runs: a speaker is on (USB or Bluetooth),
/// the finder is not turned off, and the probe (which says more) is not on.
fn finding(c: &Config, b: &bt::BtConfig) -> bool {
    capture_speaker(c, b) && c.find && !c.probe
}

/// Whether the hook tallies each group for the probe or the finder: the
/// probe always; the finder while it runs and its lines are not `spent`
/// (B31: then it costs the mixer nothing more).
fn tallies(c: &Config, b: &bt::BtConfig, spent: bool) -> bool {
    c.probe || (finding(c, b) && !spent)
}

/// The finder's memory: per group index, the last second it sounded and
/// the lines it got; the lines of the run.
#[derive(Debug, Default)]
struct Finder {
    groups: Vec<(Option<u64>, u32)>,
    lines: u32,
}

/// A line of the finder: group index and hash, its peak, and the seconds
/// of silence before (`None`: its first sound of the run).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Found {
    index: usize,
    hash: u32,
    peak: f32,
    quiet_s: Option<u64>,
}

impl Finder {
    /// Second `now`'s sounding groups (index, hash, peak; silent ones are
    /// left out by the caller): those to log, the groups in `known` (the
    /// speaker's, `PadHaptics`) never.
    fn second(&mut self, now: u64, live: &[(usize, u32, f32)], known: &[u32]) -> Vec<Found> {
        let mut found = Vec::new();
        for &(index, hash, peak) in live {
            if known.contains(&hash) {
                continue;
            }
            if self.groups.len() <= index {
                self.groups.resize(index + 1, (None, 0));
            }
            let (last, lines) = &mut self.groups[index];
            let quiet_s = last.map(|t| now.saturating_sub(t));
            *last = Some(now);
            let started = quiet_s.is_none_or(|q| q > FIND_QUIET_S);
            if started && *lines < FIND_LINES_PER_GROUP && self.lines < FIND_MOST_LINES {
                *lines += 1;
                self.lines += 1;
                found.push(Found { index, hash, peak, quiet_s });
            }
        }
        found
    }
}

/// Stereo frames from the mixer to the player.
struct Ring {
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    /// For the log: mixer frames seen, frames dropped, peak before gain.
    frames: u64,
    dropped: u64,
    peak: f32,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self { data: vec![[0.0; 2]; capacity].into_boxed_slice(), start: 0, len: 0, frames: 0, dropped: 0, peak: 0.0 }
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
                self.dropped += 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
        self.frames += 1;
    }

    /// Takes up to `out.len()` frames; returns how many.
    fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    /// Drops the oldest frames beyond `max`, so latency stays bounded when
    /// the mixer runs a little faster than the controller.
    fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
            self.dropped += extra as u64;
        }
    }

    fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
}

/// One mixer frame of the speaker's groups, summed. The groups come one
/// call each, and only the groups the title runs that frame: a group with
/// nothing to play is skipped by the title, so a listed group that is
/// silent (a `SpchDsp` slot no call uses) never comes at all. A frame is
/// therefore never held for the list's other groups: nothing counts them.
/// It closes when a group already in it comes again (the next mixer
/// frame's first speaker group, one frame later), or, when no speaker
/// group comes any more, once it is [`SPEAKER_HOLD`] old (checked at any
/// group's output step). One frame out per mixer frame, whatever the
/// list's length; a group that starts sounding in the middle of the
/// title's order may land one mixer frame early (5.3 ms), never twice.
struct SpeakerMix {
    left: [f32; FRAME],
    right: [f32; FRAME],
    /// Bit per index in the group list: the groups already in.
    seen: u32,
    since: Option<Instant>,
}

impl SpeakerMix {
    fn new() -> Self {
        Self { left: [0.0; FRAME], right: [0.0; FRAME], seen: 0, since: None }
    }

    fn flush(&mut self, ring: &mut Ring) {
        if self.seen != 0 {
            ring.push(&self.left, &self.right);
        }
        self.left = [0.0; FRAME];
        self.right = [0.0; FRAME];
        self.seen = 0;
        self.since = None;
    }

    /// Group `slot` of the list's frame.
    fn add(&mut self, slot: usize, left: &[f32], right: &[f32], now: Instant, ring: &mut Ring) {
        if self.seen & (1 << slot) != 0 {
            self.flush(ring);
        }
        for (o, s) in self.left.iter_mut().zip(left) {
            *o += s;
        }
        for (o, s) in self.right.iter_mut().zip(right) {
            *o += s;
        }
        self.seen |= 1 << slot;
        self.since.get_or_insert(now);
    }

    fn flush_if_old(&mut self, now: Instant, ring: &mut Ring) {
        if self.since.is_some_and(|t| now.duration_since(t) >= SPEAKER_HOLD) {
            self.flush(ring);
        }
    }
}

struct Rings {
    haptics: Ring,
    speaker: Ring,
    mix: SpeakerMix,
}

static RINGS: Mutex<Option<Rings>> = Mutex::new(None);

fn rings() -> std::sync::MutexGuard<'static, Option<Rings>> {
    RINGS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Frames for the speaker from elsewhere than a mix group (48 kHz stereo,
/// before gain): the place for the DSP's phone stream, should the call
/// turn out not to have a group of its own. Nothing calls it yet.
pub fn speaker_push(left: &[f32], right: &[f32]) {
    if ACTIVE.load(Ordering::Relaxed)
        && capture_speaker(config(), bt::bt_config())
        && let Some(r) = rings().as_mut()
    {
        r.speaker.push(left, right);
    }
}

/// Writes `n` frames into `out`, an interleaved buffer of `channels`
/// channels: the speaker's frames on channels 1 and 2 (FAVELA, B32: a mono
/// mix (L+R)/2 on both, as over Bluetooth: the pad has one speaker, and a
/// sound panned to one side stays heard), the haptics' on 3 and 4, each
/// with its gain; a ring shorter than `n` is silence past its end, and
/// every other channel is zero. Nothing with fewer than 4 channels.
fn interleave(speaker: &[[f32; 2]], speaker_gain: f32, haptics: &[[f32; 2]], haptics_gain: f32, channels: usize, out: &mut [f32]) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (i, o) in out.chunks_exact_mut(channels).enumerate() {
        if let Some(s) = speaker.get(i) {
            let mono = ((s[0] + s[1]) * 0.5 * speaker_gain).clamp(-1.0, 1.0);
            o[0] = mono;
            o[1] = mono;
        }
        if let Some(h) = haptics.get(i) {
            o[2] = (h[0] * haptics_gain).clamp(-1.0, 1.0);
            o[3] = (h[1] * haptics_gain).clamp(-1.0, 1.0);
        }
    }
}

/// What the USB player takes for its next `haptics.len()` (as many as
/// `speaker.len()`) frames: only the rings its own switches ask for. The
/// mixer hook may fill the other for Bluetooth (`LARP_DS_BT_*`); that one is
/// emptied, so the USB pad never plays what only Bluetooth asked for.
/// Returns the frames taken (haptics, speaker).
fn player_take(r: &mut Rings, c: &Config, haptics: &mut [[f32; 2]], speaker: &mut [[f32; 2]]) -> (usize, usize) {
    r.haptics.trim(BACKLOG);
    r.speaker.trim(BACKLOG);
    let got_h = if c.haptics {
        r.haptics.pop_into(haptics)
    } else {
        r.haptics.clear();
        0
    };
    let got_s = if usb_speaker_on(c) {
        r.speaker.pop_into(speaker)
    } else {
        r.speaker.clear();
        0
    };
    if got_s > 0 {
        // (C13: the F10 menu's speaker line shows it playing.)
        speaker_sounded(false);
    }
    (got_h, got_s)
}

/// The manager's address and the `PadHaptics` index's, once hooked.
static MANAGER_AT: AtomicUsize = AtomicUsize::new(0);
static PAD_HAPTICS_ID_AT: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static DESCRIBED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
/// FAVELA (B31): the finder's lines are spent: the hook stops tallying.
static FINDER_SPENT: AtomicBool = AtomicBool::new(false);
/// FAVELA (B31): a speaker frame is open in [`SpeakerMix`] (to close it at
/// any group's step); otherwise a group outside the list takes no lock.
static MIX_PENDING: AtomicBool = AtomicBool::new(false);
/// FAVELA: the USB player's thread was started.
static PLAYER_STARTED: AtomicBool = AtomicBool::new(false);
/// FAVELA (M-S3): when the pad was last there to take the speaker's sound
/// (ms of `chord::now_ms` plus one; 0 never): stamped every few ms by the
/// USB player with its endpoint open, and by the Bluetooth stream while its
/// writes go out, whether a sound plays or not, only with the speaker on
/// above volume 0.
static SPEAKER_READY: AtomicU64 = AtomicU64::new(0);

/// The pad is there to take the speaker's sound now.
fn speaker_ready() {
    SPEAKER_READY.store(super::chord::now_ms() + 1, Ordering::Relaxed);
}

/// FAVELA (M-S3): how long after the last of those stamps a sound is still
/// left to the pad alone.
const ONLY_PAD_READY_MS: u64 = 150;

/// FAVELA (M-S3): whether a group's frame, just copied for the pad
/// (`copied`), is silenced in the title's mix: only "in the pad alone", and
/// only while the pad takes sound (a pad that went, is muted or failed gives
/// the sound back to the PC within [`ONLY_PAD_READY_MS`]).
fn only_pad_silences(route: Option<live::Route>, copied: bool, ready_ago_ms: Option<u64>) -> bool {
    route == Some(live::Route::Pad) && copied && ready_ago_ms.is_some_and(|ms| ms <= ONLY_PAD_READY_MS)
}

/// Milliseconds since a stamp of [`speaker_sounded`]'s kind (`None`: never).
fn ago(stamp: &AtomicU64) -> Option<u64> {
    stamp.load(Ordering::Relaxed).checked_sub(1).map(|at| super::chord::now_ms().saturating_sub(at))
}

/// FAVELA: starts the USB player once, if the mixer is hooked.
fn start_player() {
    if !ACTIVE.load(Ordering::Acquire) || PLAYER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Err(e) = std::thread::Builder::new().name("larp-haptics".into()).spawn(player::run) {
        PLAYER_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "haptics: the player thread did not start");
    }
}

/// What the hook reads of a live group.
struct Group {
    index: usize,
    hash: u32,
    /// FAVELA (B34): its channel count (only the first two are read).
    channels: usize,
    /// FAVELA (M-S3): its channel buffers, for silencing a call.
    buffers: *const *mut f32,
    left: &'static [f32],
    right: &'static [f32],
}

/// The group at `group` if it is one of the manager's, with its frame.
///
/// # Safety
/// The mixer runs, and this is its output step for `group`.
unsafe fn read_group(group: usize) -> Option<Group> {
    // SAFETY: globals of the mapped image and the title's manager and
    // groups, alive while its mixer runs; `group` is checked to be one of
    // the manager's before its fields are read.
    unsafe {
        let manager = std::ptr::read_volatile(MANAGER_AT.load(Ordering::Relaxed) as *const usize);
        if manager == 0 {
            return None;
        }
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32).min(MOST_GROUPS) as usize;
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        if groups == 0 || group < groups || (group - groups) % GROUP_SIZE != 0 || (group - groups) / GROUP_SIZE >= count {
            return None;
        }
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        if channels == 0 || channels > MOST_CHANNELS {
            return None;
        }
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        let left = std::ptr::read_volatile(buffers);
        let right = if channels >= 2 { std::ptr::read_volatile(buffers.add(1)) } else { left };
        if left.is_null() || right.is_null() {
            return None;
        }
        Some(Group {
            index: (group - groups) / GROUP_SIZE,
            hash: std::ptr::read_volatile((group + GROUP_HASH) as *const u32),
            channels,
            buffers: buffers.cast(),
            left: std::slice::from_raw_parts(left, FRAME),
            right: std::slice::from_raw_parts(right, FRAME),
        })
    }
}

/// Whether `index` is the `PadHaptics` group's (the title's own index).
///
/// # Safety
/// As [`read_group`].
unsafe fn is_pad_haptics(index: usize) -> bool {
    // SAFETY: a field of the title's audio engine object, in the mapped image.
    let id = unsafe { std::ptr::read_volatile(PAD_HAPTICS_ID_AT.load(Ordering::Relaxed) as *const u16) };
    id != 0xffff && usize::from(id) == index
}

/// The hook's work, in front of the mixer's output step for `group`
/// (`apps/larp` `hooks.rs` calls it, then the step).
///
/// # Safety
/// Called on the title's mixer thread with the group its output step was
/// given, after [`hooked`].
pub unsafe fn output_step(group: usize) {
    if !ACTIVE.load(Ordering::Relaxed) {
        return;
    }
    if crate::voz::quer_som() {
        // SAFETY: by contract.
        unsafe { voice_frame(group) };
    }
    let c = config();
    // SAFETY: by contract.
    let Some(g) = (unsafe { read_group(group) }) else {
        return;
    };
    let b = bt::bt_config();
    if tallies(c, b, FINDER_SPENT.load(Ordering::Relaxed)) {
        probe_note(&g);
    }
    let speaker = capture_speaker(c, b);
    // SAFETY: by contract.
    let haptics = capture_haptics(c, b) && unsafe { is_pad_haptics(g.index) };
    if haptics && c.log && !DESCRIBED.swap(true, Ordering::Relaxed) {
        // SAFETY: fields of the title's group, which `read_group` vouched for.
        let (output, sends) = unsafe {
            (
                std::ptr::read_volatile((group + GROUP_OUTPUT) as *const usize),
                std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
            )
        };
        tracing::info!(
            group = format_args!("{group:#x}"),
            index = g.index,
            hash = format_args!("{:#010x}", g.hash),
            output = format_args!("{output:#x}"),
            sends,
            "haptics: first PadHaptics frame"
        );
    }
    let mode = speaker_mode(c, b);
    let slot = if speaker && speaker_takes(mode, g.hash) { c.speaker_groups.iter().position(|&h| h == g.hash) } else { None };
    // (B31: a group that is neither, with no speaker frame open, takes no lock.)
    if !haptics && slot.is_none() && !(speaker && MIX_PENDING.load(Ordering::Relaxed)) {
        return;
    }
    let mut guard = rings();
    let Some(r) = guard.as_mut() else {
        return;
    };
    if haptics {
        r.haptics.push(g.left, g.right);
    }
    if speaker {
        let now = Instant::now();
        r.mix.flush_if_old(now, &mut r.speaker);
        if let Some(slot) = slot {
            r.mix.add(slot, g.left, g.right, now, &mut r.speaker);
        }
        MIX_PENDING.store(r.mix.seen != 0, Ordering::Relaxed);
    }
    drop(guard);
    // (Done with the frame's slices: the buffers are written by pointer only.)
    let Group { hash, channels, buffers, .. } = g;
    // M-S3: "in the pad alone": the sound copied, then silenced in the mix.
    if only_pad_silences(live::route(), slot.is_some(), ago(&SPEAKER_READY)) {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(target: "larp_gpu::host", group = %probe_label(hash), "DualSense audio: in the pad alone, silenced on the PC (ds_audio_route = pad)");
        });
        // SAFETY: by contract; the group's buffers (`read_group` read their
        // pointers and count) hold FRAME floats each for this step, and the
        // title reads them only after it.
        unsafe {
            for ch in 0..channels {
                let buffer = std::ptr::read_volatile(buffers.add(ch));
                if !buffer.is_null() {
                    std::ptr::write_bytes(buffer, 0, FRAME);
                }
            }
        }
    }
}

/// The mixer is hooked (`apps/larp` `hooks.rs` `dualsense_audio`): the
/// manager is at title `base + manager`, the `PadHaptics` index (u16) at
/// `base + pad_haptics_id`. Starts what was asked for.
pub fn hooked(base: usize, manager: usize, pad_haptics_id: usize) {
    let c = config();
    MANAGER_AT.store(base + manager, Ordering::Relaxed);
    PAD_HAPTICS_ID_AT.store(base + pad_haptics_id, Ordering::Relaxed);
    *rings() = Some(Rings { haptics: Ring::new(RING), speaker: Ring::new(RING), mix: SpeakerMix::new() });
    ACTIVE.store(true, Ordering::Release);
    if c.probe {
        match std::thread::Builder::new().name("larp-mix-probe".into()).spawn(probe_run) {
            Ok(_) => tracing::info!("mix probe: one line a second per sounding mix group (LARP_MIX_PROBE)"),
            Err(e) => tracing::warn!(error = %e, "mix probe: the thread did not start"),
        }
    } else if finding(c, bt::bt_config()) {
        match std::thread::Builder::new().name("larp-speaker-finder".into()).spawn(finder_run) {
            Ok(_) => tracing::info!(
                quiet_s = FIND_QUIET_S,
                "speaker finder: a line when a mix group outside the speaker's list starts sounding (a phone call's group shows at the call's time; LARP_DS_SPEAKER_FIND=1 turned it on)"
            ),
            Err(e) => tracing::warn!(error = %e, "speaker finder: the thread did not start"),
        }
    }
    if c.plays() || usb_speaker_on(c) {
        start_player();
        if !PLAYER_STARTED.load(Ordering::Acquire) {
            return;
        }
        let names: Vec<String> =
            c.speaker_groups.iter().map(|&h| group_name(h).unwrap_or_else(|| format!("{h:#010x}"))).collect();
        tracing::info!(
            haptics = c.haptics,
            haptics_gain_db = format_args!("{:.1}", 20.0 * c.haptics_gain.log10()),
            speaker = usb_speaker_on(c),
            speaker_mode = ?speaker_mode(c, bt::bt_config()),
            speaker_gain_db = format_args!("{:.1}", 20.0 * speaker_gain_now(c).log10()),
            speaker_groups = %names.join(","),
            "DualSense audio: PadHaptics to the actuators, the chosen groups to the speaker, over USB (LARP_DS_HAPTICS, LARP_DS_SPEAKER, LARP_DS_SPEAKER_GROUPS)"
        );
    }
    let b = bt::bt_config();
    if b.any() {
        tracing::info!(
            haptics = ?b.haptics,
            speaker = b.speaker,
            "DualSense audio over Bluetooth: captured for a Bluetooth DualSense, sent once one connects (LARP_DS_BT_HAPTICS, LARP_DS_BT_SPEAKER)"
        );
    }
}

/// Stops capture and the player. Safe to call more than once.
pub fn stop() {
    STOPPING.store(true, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    if let Some(r) = rings().as_mut() {
        r.haptics.clear();
        r.speaker.clear();
    }
}

/// One group's sound over the probe's second.
#[derive(Debug, Clone, Copy, Default)]
struct ProbeStat {
    hash: u32,
    /// FAVELA (B34): the group's channel count (only two are read).
    channels: usize,
    frames: u32,
    sum_sq: f64,
    peak: f32,
}

impl ProbeStat {
    fn note(&mut self, hash: u32, left: &[f32], right: &[f32]) {
        self.hash = hash;
        self.frames += 1;
        for &s in left.iter().chain(right) {
            self.sum_sq += f64::from(s) * f64::from(s);
            self.peak = self.peak.max(s.abs());
        }
    }

    /// RMS and peak in dBFS, over the frames seen (each 2 × [`FRAME`]
    /// samples).
    fn levels_db(&self) -> (f32, f32) {
        let n = f64::from(self.frames.max(1)) * (2 * FRAME) as f64;
        let rms = (self.sum_sq / n).sqrt() as f32;
        (20.0 * rms.max(1e-9).log10(), 20.0 * self.peak.max(1e-9).log10())
    }
}

/// By group index.
static PROBE: Mutex<Vec<ProbeStat>> = Mutex::new(Vec::new());

fn probe_note(g: &Group) {
    let mut stats = PROBE.lock().unwrap_or_else(|e| e.into_inner());
    if stats.len() <= g.index {
        stats.resize(g.index + 1, ProbeStat::default());
    }
    stats[g.index].note(g.hash, g.left, g.right);
    stats[g.index].channels = g.channels;
}

fn probe_label(hash: u32) -> String {
    group_name(hash).unwrap_or_else(|| "?".into())
}

/// Below this peak a group is silent for the probe (-90 dBFS).
const PROBE_FLOOR: f32 = 3.2e-5;

fn probe_run() {
    let mut inventory = false;
    while !STOPPING.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_secs(1));
        let stats = std::mem::take(&mut *PROBE.lock().unwrap_or_else(|e| e.into_inner()));
        let live: Vec<(usize, &ProbeStat)> = stats.iter().enumerate().filter(|(_, s)| s.frames > 0).collect();
        if !inventory && !live.is_empty() {
            inventory = true;
            let list: Vec<String> = live
                .iter()
                .map(|(i, s)| format!("#{i}={}:{:#010x}:{}ch", probe_label(s.hash), s.hash, s.channels))
                .collect();
            tracing::info!(groups = live.len(), list = %list.join(" "), "mix probe: the live mix groups");
        }
        for (index, s) in live.into_iter().filter(|(_, s)| s.peak > PROBE_FLOOR) {
            let (rms_db, peak_db) = s.levels_db();
            tracing::info!(
                index,
                hash = format_args!("{:#010x}", s.hash),
                name = %probe_label(s.hash),
                rms_db = format_args!("{rms_db:.1}"),
                peak_db = format_args!("{peak_db:.1}"),
                frames = s.frames,
                channels = s.channels,
                "mix probe"
            );
        }
    }
}

/// The finder's thread: each second the groups that sounded (from the
/// probe's tallies), and a line for each that starts sounding.
fn finder_run() {
    let started = Instant::now();
    let mut finder = Finder::default();
    let mut known = config().speaker_groups.clone();
    known.push(joaat("PadHaptics"));
    while !STOPPING.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_secs(1));
        let stats = std::mem::take(&mut *PROBE.lock().unwrap_or_else(|e| e.into_inner()));
        let live: Vec<(usize, u32, f32)> = stats
            .iter()
            .enumerate()
            .filter(|(_, s)| s.frames > 0 && s.peak > PROBE_FLOOR)
            .map(|(i, s)| (i, s.hash, s.peak))
            .collect();
        for f in finder.second(started.elapsed().as_secs(), &live, &known) {
            tracing::info!(
                index = f.index,
                channels = stats.get(f.index).map_or(0, |s| s.channels),
                hash = format_args!("{:#010x}", f.hash),
                name = %probe_label(f.hash),
                peak_db = format_args!("{:.1}", 20.0 * f.peak.max(1e-9).log10()),
                quiet_s = %f.quiet_s.map_or_else(|| "first".to_owned(), |q| q.to_string()),
                "speaker finder: a mix group starts sounding (LARP_DS_SPEAKER_GROUPS takes its name or hash)"
            );
        }
        if finder.lines >= FIND_MOST_LINES {
            // (B31: the hook stops tallying; this thread is done.)
            FINDER_SPENT.store(true, Ordering::Relaxed);
            tracing::info!("speaker finder: its lines for this run are spent");
            break;
        }
    }
}

/// Plays the rings on the controller's 4-channel audio endpoint, through
/// WASAPI by raw COM calls.
mod player {
    use super::{RATE, STOPPING, config, interleave, player_take, rings, usb_speaker_gain};
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
    use windows_sys::core::GUID;

    const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
    const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
    const IID_IAUDIO_CLIENT: GUID = GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
    const IID_IAUDIO_RENDER_CLIENT: GUID = GUID::from_u128(0xf294acfc_3146_4483_a7bf_addca7c260e2);
    /// `PKEY_Device_FriendlyName`.
    const FRIENDLY_NAME: PropertyKey =
        PropertyKey { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
    const E_RENDER: i32 = 0;
    const DEVICE_STATE_ACTIVE: u32 = 1;
    const STGM_READ: u32 = 0;
    const SHAREMODE_SHARED: i32 = 0;
    const VT_LPWSTR: u16 = 31;
    /// Buffer asked of WASAPI and how full we keep it (100 ns units / frames).
    const BUFFER_HNS: i64 = 400_000;
    const TARGET_FRAMES: u32 = RATE / 1000 * 25;
    /// `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    /// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` (00000003-0000-0010-8000-00aa00389b71) as it lies in memory.
    const FLOAT_SUBTYPE: [u8; 16] = [3, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71];

    #[repr(C)]
    struct PropertyKey {
        fmtid: GUID,
        pid: u32,
    }

    /// `PROPVARIANT`: the type, three reserved words, 16 bytes of value.
    #[repr(C)]
    struct PropVariant {
        vt: u16,
        reserved: [u16; 3],
        value: [usize; 2],
    }

    /// A COM interface pointer we own one reference of.
    struct Com(*mut c_void);

    impl Com {
        /// Entry `index` of the object's vtable, as `F`.
        ///
        /// # Safety
        /// `F` is that entry's signature.
        unsafe fn method<F: Copy>(&self, index: usize) -> F {
            // SAFETY: a live interface pointer: its first field is the vtable.
            unsafe {
                let table = *(self.0 as *const *const usize);
                std::mem::transmute_copy(&*table.add(index))
            }
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: IUnknown::Release.
                unsafe { self.method::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
            }
        }
    }

    type Result<T> = std::result::Result<T, String>;

    fn check(hr: i32, what: &str) -> Result<()> {
        if hr < 0 { Err(format!("{what}: {:#010x}", hr as u32)) } else { Ok(()) }
    }

    /// Calls a method that returns a new interface in its last argument.
    fn out(what: &str, call: impl FnOnce(*mut *mut c_void) -> i32) -> Result<Com> {
        let mut p = std::ptr::null_mut();
        check(call(&mut p), what)?;
        if p.is_null() { Err(format!("{what}: null")) } else { Ok(Com(p)) }
    }

    pub fn run() {
        // SAFETY: COM on this thread of ours.
        if unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) } < 0 {
            tracing::warn!("haptics: no COM; not played");
            return;
        }
        let mut announced = false;
        // The last failure (endpoint, error) and the wait before the next try:
        // an endpoint that keeps failing the same way (held in exclusive mode
        // by another program, a mix format we cannot play) is warned of once.
        let mut last_fail = None;
        let mut wait = FIRST_WAIT_S;
        while !STOPPING.load(Ordering::Acquire) {
            // A Bluetooth stream reads the rings: no endpoint to look for
            // (Windows makes none over Bluetooth), and the rings are its.
            if super::bt::streaming() {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            // SAFETY: COM calls with parameters built here.
            match unsafe { find() } {
                Ok(Some((device, name))) => {
                    announced = false;
                    let mut started = false;
                    // SAFETY: as above.
                    let outcome = unsafe { play(&device, &name, &mut started) };
                    if started {
                        // It played: a failure after that is news again.
                        (last_fail, wait) = (None, FIRST_WAIT_S);
                    }
                    match outcome {
                        Err(e) if !STOPPING.load(Ordering::Acquire) => {
                            let (warn, next) = next_try(&mut last_fail, wait, &name, &e);
                            wait = next;
                            if warn {
                                tracing::warn!(error = %e, name = %name, "haptics: playback stopped; looking for the controller again");
                            } else {
                                tracing::debug!(error = %e, name = %name, wait, "haptics: the same failure again");
                            }
                        }
                        _ => (last_fail, wait) = (None, FIRST_WAIT_S),
                    }
                }
                Ok(None) => {
                    (last_fail, wait) = (None, FIRST_WAIT_S);
                    if !announced {
                        tracing::warn!(
                            "haptics: no 4-channel DualSense audio endpoint (connect it by USB; over Bluetooth Windows makes none); looking again every few seconds"
                        );
                        announced = true;
                    }
                }
                Err(e) => {
                    (last_fail, wait) = (None, FIRST_WAIT_S);
                    tracing::warn!(error = %e, "haptics: could not list audio endpoints");
                }
            }
            if let Some(r) = rings().as_mut() {
                r.haptics.clear();
                r.speaker.clear();
            }
            // In steps of a second, so a shutdown does not wait a minute.
            for _ in 0..wait {
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }

    /// Seconds between tries, and the most a failure repeated is waited.
    pub(super) const FIRST_WAIT_S: u64 = 3;
    pub(super) const MOST_WAIT_S: u64 = 60;

    /// After `name` failed with `error`: whether to warn, and the seconds to
    /// wait before the next try. A new failure is warned of and waited the
    /// first wait; the same failure again is not, and waits twice as long
    /// each time, up to a minute. Pure.
    pub(super) fn next_try(last: &mut Option<(String, String)>, wait: u64, name: &str, error: &str) -> (bool, u64) {
        if last.as_ref().is_some_and(|(n, e)| n == name && e == error) {
            (false, (wait * 2).min(MOST_WAIT_S))
        } else {
            *last = Some((name.to_owned(), error.to_owned()));
            (true, FIRST_WAIT_S)
        }
    }

    /// Whether an endpoint name is the controller's.
    pub(super) fn is_dualsense(name: &str) -> bool {
        name.contains("DualSense") || name.contains("Wireless Controller")
    }

    /// Picks the first DualSense candidate whose probed channel count is 4,
    /// skipping other endpoints and any candidate whose probe fails (a
    /// stale or asleep Bluetooth "Wireless Controller" endpoint).
    pub(super) fn select_endpoint<D, E, I, F>(candidates: I, mut probe_channels: F) -> Option<(D, String)>
    where
        I: IntoIterator<Item = (D, String)>,
        F: FnMut(&D, &str) -> std::result::Result<u16, E>,
        E: std::fmt::Display,
    {
        for (device, name) in candidates {
            if !is_dualsense(&name) {
                continue;
            }
            match probe_channels(&device, &name) {
                Ok(4) => return Some((device, name)),
                Ok(channels) => tracing::debug!(name, channels, "haptics: skipping non-4-channel controller endpoint"),
                Err(error) => tracing::debug!(name, %error, "haptics: skipping unavailable controller endpoint"),
            }
        }
        None
    }

    /// `IAudioClient` of a device.
    unsafe fn activate(device: &Com) -> Result<Com> {
        // SAFETY: IMMDevice::Activate.
        let f: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32 =
            unsafe { device.method(3) };
        out("Activate", |p| unsafe { f(device.0, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null(), p) })
    }

    /// The mix format (freed by the caller with `CoTaskMemFree`).
    unsafe fn mix_format(client: &Com) -> Result<*mut u8> {
        // SAFETY: IAudioClient::GetMixFormat.
        let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8) -> i32 = unsafe { client.method(8) };
        let mut format = std::ptr::null_mut();
        check(unsafe { f(client.0, &mut format) }, "GetMixFormat")?;
        if format.is_null() { Err("GetMixFormat: null".into()) } else { Ok(format) }
    }

    unsafe fn friendly_name(device: &Com) -> Option<String> {
        // SAFETY: IMMDevice::OpenPropertyStore, IPropertyStore::GetValue;
        // the value is read, then its string freed.
        unsafe {
            let open: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 = device.method(4);
            let store = out("OpenPropertyStore", |p| open(device.0, STGM_READ, p)).ok()?;
            let get: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut PropVariant) -> i32 = store.method(5);
            let mut value = PropVariant { vt: 0, reserved: [0; 3], value: [0; 2] };
            if get(store.0, &FRIENDLY_NAME, &mut value) < 0 || value.vt != VT_LPWSTR || value.value[0] == 0 {
                return None;
            }
            let text = value.value[0] as *const u16;
            let len = (0..512).take_while(|&i| *text.add(i) != 0).count();
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            CoTaskMemFree(text.cast());
            Some(name)
        }
    }

    /// The controller's endpoint: a render endpoint by its name, with 4 channels.
    unsafe fn find() -> Result<Option<(Com, String)>> {
        // SAFETY: COM calls with parameters built here.
        unsafe {
            let devices = out("CoCreateInstance", |p| {
                CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, p)
            })?;
            let enumerate: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32 = devices.method(3);
            let list = out("EnumAudioEndpoints", |p| enumerate(devices.0, E_RENDER, DEVICE_STATE_ACTIVE, p))?;
            let get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 = list.method(3);
            let item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 = list.method(4);
            let mut count = 0;
            check(get_count(list.0, &mut count), "GetCount")?;
            let mut candidates = Vec::new();
            for i in 0..count {
                let Ok(device) = out("Item", |p| item(list.0, i, p)) else { continue };
                let name = friendly_name(&device).unwrap_or_default();
                candidates.push((device, name));
            }
            Ok(select_endpoint(candidates, |device, _| {
                let client = activate(device)?;
                let format = mix_format(&client)?;
                let channels = format.add(2).cast::<u16>().read_unaligned();
                CoTaskMemFree(format.cast());
                Ok::<u16, String>(channels)
            }))
        }
    }

    /// Plays until stopped or failing; `started` is set once playback began.
    unsafe fn play(device: &Com, name: &str, started: &mut bool) -> Result<()> {
        // SAFETY: COM calls with parameters built here; the render buffer is
        // written only between `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            let client = activate(device)?;
            let format = mix_format(&client)?;
            let tag = format.cast::<u16>().read_unaligned();
            let channels = usize::from(format.add(2).cast::<u16>().read_unaligned());
            let rate = format.add(4).cast::<u32>().read_unaligned();
            let bits = format.add(14).cast::<u16>().read_unaligned();
            let extra = format.add(16).cast::<u16>().read_unaligned();
            // WAVEFORMATEXTENSIBLE: SubFormat after the 18-byte header and 6 more bytes.
            let float = tag == FLOAT_TAG
                || (tag == EXTENSIBLE_TAG && extra >= 22 && format.add(24).cast::<[u8; 16]>().read_unaligned() == FLOAT_SUBTYPE);
            let initialize: unsafe extern "system" fn(*mut c_void, i32, u32, i64, i64, *const u8, *const GUID) -> i32 =
                client.method(3);
            let result = initialize(client.0, SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, std::ptr::null());
            CoTaskMemFree(format.cast());
            check(result, "Initialize")?;
            // `find` gives only 4-channel endpoints.
            if !(float && bits == 32 || !float && bits == 16) || channels < 4 {
                return Err(format!(
                    "the controller's mix format is not 32-bit float or 16-bit with 4 channels (bits={bits} float={float} channels={channels}); not played"
                ));
            }
            if rate != RATE {
                tracing::warn!(rate, "haptics: the controller's rate is not 48 kHz; its sound will play off pitch");
            }
            let get_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 = client.method(4);
            let get_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 = client.method(6);
            let start: unsafe extern "system" fn(*mut c_void) -> i32 = client.method(10);
            let stop: unsafe extern "system" fn(*mut c_void) -> i32 = client.method(11);
            let service: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = client.method(14);
            let mut size = 0;
            check(get_size(client.0, &mut size), "GetBufferSize")?;
            let render = out("GetService", |p| service(client.0, &IID_IAUDIO_RENDER_CLIENT, p))?;
            let get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32 = render.method(3);
            let release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32 = render.method(4);
            check(start(client.0), "Start")?;
            *started = true;
            let c = config();
            tracing::info!(name, channels, rate, bits, buffer = size, haptics = c.haptics, speaker = super::usb_speaker_on(c), "haptics: playing on the controller (speaker on channels 1 and 2, actuators on 3 and 4)");
            let target = TARGET_FRAMES.min(size);
            let mut haptics = vec![[0f32; 2]; size as usize];
            let mut speaker = vec![[0f32; 2]; size as usize];
            let mut mixed = vec![0f32; size as usize * channels];
            let mut logged = Instant::now();
            let (mut played, mut starved) = (0u64, 0u64);
            let outcome = loop {
                std::thread::sleep(Duration::from_millis(3));
                if STOPPING.load(Ordering::Acquire) {
                    break Ok(());
                }
                let mut padding = 0;
                if let Err(e) = check(get_padding(client.0, &mut padding), "GetCurrentPadding") {
                    break Err(e);
                }
                // (M-S3: the endpoint is there for the speaker's sound.)
                if super::usb_speaker_on(c) && usb_speaker_gain(c) > 0.0 {
                    super::speaker_ready();
                }
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                let log_now = c.log && logged.elapsed() >= Duration::from_secs(5);
                let (got_h, got_s, stats) = {
                    let mut guard = rings();
                    let Some(r) = guard.as_mut() else {
                        break Ok(());
                    };
                    let (got_h, got_s) = player_take(r, c, &mut haptics[..want], &mut speaker[..want]);
                    let stats = (r.haptics.frames, r.haptics.dropped, r.haptics.peak, r.speaker.peak);
                    if log_now {
                        r.haptics.frames = 0;
                        r.haptics.dropped = 0;
                        r.haptics.peak = 0.0;
                        r.speaker.peak = 0.0;
                    }
                    (got_h, got_s, stats)
                };
                // Nothing to play: let the endpoint run dry (it plays silence)
                // rather than add latency ahead of the next sound.
                let got = got_h.max(got_s);
                if got > 0 {
                    let mut data = std::ptr::null_mut();
                    if let Err(e) = check(get_buffer(render.0, got as u32, &mut data), "GetBuffer") {
                        break Err(e);
                    }
                    let samples = &mut mixed[..got * channels];
                    interleave(&speaker[..got_s], usb_speaker_gain(c), &haptics[..got_h], c.haptics_gain, channels, samples);
                    if float {
                        std::ptr::copy_nonoverlapping(samples.as_ptr(), data.cast::<f32>(), samples.len());
                    } else {
                        let data = std::slice::from_raw_parts_mut(data.cast::<i16>(), samples.len());
                        for (d, &s) in data.iter_mut().zip(samples.iter()) {
                            *d = (s * 32767.0) as i16;
                        }
                    }
                    if let Err(e) = check(release_buffer(render.0, got as u32, 0), "ReleaseBuffer") {
                        break Err(e);
                    }
                    played += got as u64;
                } else if padding == 0 {
                    starved += 1;
                }
                if log_now {
                    let secs = logged.elapsed().as_secs_f32();
                    tracing::info!(
                        mixer_frames_per_s = stats.0 as f32 / secs,
                        dropped = stats.1,
                        peak_db = 20.0 * stats.2.max(1e-9).log10(),
                        speaker_peak_db = 20.0 * stats.3.max(1e-9).log10(),
                        played_per_s = played as f32 / secs,
                        starved,
                        "haptics: levels"
                    );
                    logged = Instant::now();
                    played = 0;
                    starved = 0;
                }
            };
            stop(client.0);
            outcome
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C13 (F10 art, B5): the speaker's picture on the Controle tab.
    #[test]
    fn alto_falante_tocando_mudo_ou_parado() {
        assert_eq!(speaker_state(true, 80, Some(120)), SpeakerNow::Playing);
        assert_eq!(speaker_state(true, 80, Some(300)), SpeakerNow::Playing);
        assert_eq!(speaker_state(true, 80, Some(301)), SpeakerNow::Off, "quiet for a while");
        assert_eq!(speaker_state(true, 80, None), SpeakerNow::Off, "never sounded");
        assert_eq!(speaker_state(true, 0, Some(10)), SpeakerNow::Muted, "volume 0");
        assert_eq!(speaker_state(false, 80, Some(10)), SpeakerNow::Muted, "the speaker off");
    }

    #[test]
    fn haptics_joaat_of_names() {
        assert_eq!(joaat(""), 0);
        // The title's own hash of "adder", a vehicle model.
        assert_eq!(joaat("adder"), 0xb779_a091);
        assert_eq!(joaat("ScannerPos"), joaat("scannerpos"));
        assert_ne!(joaat("ScannerPos"), joaat("ScannerFE"));
        assert_eq!(group_name(joaat("scannerfe")).as_deref(), Some("ScannerFE"));
        assert_eq!(group_name(joaat("spchdsp_3")).as_deref(), Some("SpchDsp_3"));
        assert_eq!(group_name(joaat("filtered bandpass")).as_deref(), Some("Filtered Bandpass"));
        assert_eq!(group_name(0x1234_5678), None);
    }

    #[test]
    fn speaker_finder_says_a_group_once_it_sounds_after_silence() {
        let mut f = Finder::default();
        let scanner = joaat("ScannerPos");
        let speech = joaat("Speech");
        let phone = 0x1234_5678;
        // First sounds: each group outside the known list once.
        let first = f.second(0, &[(1, scanner, 0.5), (2, speech, 0.2)], &[scanner]);
        assert_eq!(first, vec![Found { index: 2, hash: speech, peak: 0.2, quiet_s: None }]);
        // Sounding on: nothing new.
        assert!(f.second(1, &[(2, speech, 0.2)], &[scanner]).is_empty());
        assert!(f.second(1 + FIND_QUIET_S, &[(2, speech, 0.2)], &[scanner]).is_empty());
        // A call's group lights up later: said at once.
        let call = f.second(30, &[(7, phone, 0.1)], &[scanner]);
        assert_eq!(call, vec![Found { index: 7, hash: phone, peak: 0.1, quiet_s: None }]);
        // Speech back after a silence longer than the quiet: said with it.
        let back = f.second(40, &[(2, speech, 0.3)], &[scanner]);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].quiet_s, Some(40 - 1 - FIND_QUIET_S));
    }

    #[test]
    fn speaker_finder_keeps_to_its_line_budget() {
        let mut f = Finder::default();
        let quiet = FIND_QUIET_S + 1;
        let mut said = 0;
        for n in 0..u64::from(FIND_LINES_PER_GROUP) + 10 {
            said += f.second(n * quiet, &[(3, 0xabcd, 0.5)], &[]).len();
        }
        assert_eq!(said, FIND_LINES_PER_GROUP as usize);
        // Another group still has its own.
        assert_eq!(f.second(10_000, &[(4, 0xbeef, 0.5)], &[]).len(), 1);
    }

    #[test]
    fn speaker_finder_runs_with_a_speaker_unless_turned_off_or_probing() {
        let _alone = live::test_alone();
        let bt_off = bt::BtConfig::from_vars(|_| None);
        let bt_speaker = bt::BtConfig::from_vars(|k| (k == "LARP_DS_BT_SPEAKER").then(|| "1".into()));
        // (B31, 18/12: off by default; LARP_DS_SPEAKER_FIND=1 turns it on.)
        let find = |k: &str| (k == "LARP_DS_SPEAKER_FIND").then(|| "1".to_owned());
        let none = Config::from_vars(find);
        assert!(none.find);
        assert!(!finding(&none, &bt_off), "no speaker, no finder");
        assert!(finding(&none, &bt_speaker), "the Bluetooth speaker alone");
        let usb = Config::from_vars(|k| match k {
            "LARP_DS_SPEAKER" | "LARP_DS_SPEAKER_FIND" => Some("1".into()),
            _ => None,
        });
        assert!(finding(&usb, &bt_off), "the USB speaker alone");
        let turned_off = Config::from_vars(|k| match k {
            "LARP_DS_SPEAKER" => Some("1".into()),
            "LARP_DS_SPEAKER_FIND" => Some(" off".into()),
            _ => None,
        });
        assert!(!finding(&turned_off, &bt_speaker));
        let probing = Config::from_vars(|k| match k {
            "LARP_DS_SPEAKER" | "LARP_MIX_PROBE" | "LARP_DS_SPEAKER_FIND" => Some("1".into()),
            _ => None,
        });
        assert!(!finding(&probing, &bt_off), "the probe says more");
    }

    #[test]
    fn haptics_variables() {
        let none = Config::from_vars(|_| None);
        assert!(!none.haptics && !none.speaker && !none.probe && !none.log && !none.plays());
        assert_eq!(none.speaker_groups, speaker_groups(Some("ScannerPos,ScannerFE,SpchDsp_*")));
        assert!((none.haptics_gain - 10f32.powf(0.4)).abs() < 1e-5);
        assert_eq!(none.speaker_gain, 1.0);
        let c = Config::from_vars(|k| {
            match k {
                "LARP_DS_HAPTICS" => Some("1 ".into()),
                "LARP_DS_SPEAKER" => Some("on".into()),
                "LARP_MIX_PROBE" => Some("0".into()),
                "LARP_SPEAKER_GAIN_DB" => Some("99".into()),
                "LARP_HAPTICS_GAIN_DB" => Some("nan".into()),
                "LARP_DS_SPEAKER_GROUPS" => Some(" Speech, 0xDEADBEEF ,bad?,speech,0xzz ".into()),
                _ => None,
            }
        });
        assert!(c.haptics && c.speaker && !c.probe && c.plays());
        assert!((c.speaker_gain - 10f32.powf(24.0 / 20.0)).abs() < 1e-3);
        assert!((c.haptics_gain - 10f32.powf(0.4)).abs() < 1e-5);
        assert_eq!(c.speaker_groups, vec![joaat("speech"), 0xdead_beef, joaat("bad?")]);
        // Over the cap: the first ones kept, in order.
        let names: Vec<String> = (0..MOST_SPEAKER_GROUPS + 8).map(|i| format!("group{i}")).collect();
        let many = speaker_groups(Some(&names.join(",")));
        assert_eq!(many.len(), MOST_SPEAKER_GROUPS);
        assert_eq!(many[0], joaat("group0"));
        assert_eq!(many[MOST_SPEAKER_GROUPS - 1], joaat(&format!("group{}", MOST_SPEAKER_GROUPS - 1)));
        // The variable still overrides the defaults.
        let one = Config::from_vars(|k| (k == "LARP_DS_SPEAKER_GROUPS").then(|| "SpchDsp_6".into()));
        assert_eq!(one.speaker_groups, vec![joaat("spchdsp_6")]);
    }

    #[test]
    fn haptics_default_speaker_groups_hold_every_speech_dsp_slot() {
        let groups = speaker_groups(None);
        assert_eq!(groups, speaker_groups(Some("  ")), "an empty variable is the defaults");
        assert_eq!(&groups[..2], &[joaat("ScannerPos"), joaat("ScannerFE")]);
        for n in 0..SPEECH_DSP_GROUPS {
            let name = format!("SpchDsp_{n}");
            assert!(groups.contains(&joaat(&name)), "{name} is not in the defaults");
            assert_eq!(group_name(joaat(&name)).as_deref(), Some(name.as_str()));
        }
        // The two slots the call was seen in on 13/12, by their hashes in
        // the logs.
        assert!(groups.contains(&0x7fce_43ef) && groups.contains(&0xda69_f925));
        assert_eq!(groups.len(), 2 + SPEECH_DSP_GROUPS);
        assert!(groups.len() <= MOST_SPEAKER_GROUPS);
        // `SpchDsp_*` in any case, with other names, without repeats.
        let mixed = speaker_groups(Some("spchdsp_3, SPCHDSP_*,Speech"));
        assert_eq!(mixed.len(), 1 + SPEECH_DSP_GROUPS);
        assert_eq!(mixed[0], joaat("SpchDsp_3"));
        assert_eq!(mixed[SPEECH_DSP_GROUPS], joaat("Speech"));
        // Not the wildcard: hashed as a name (no panic on other text).
        assert_eq!(speaker_groups(Some("SpchDsp_**,Spch\u{e9}sp_*")), vec![joaat("SpchDsp_**"), joaat("Spch\u{e9}sp_*")]);
    }

    #[test]
    fn haptics_a_silent_listed_group_never_holds_a_speaker_frame() {
        // The default list (18 groups); the title runs only the scanner
        // (silent but live) and the call's slot (SpchDsp_6, as on 13/12):
        // the other sixteen never come.
        let groups = speaker_groups(None);
        let scanner = groups.iter().position(|&h| h == joaat("ScannerPos")).unwrap();
        let call = groups.iter().position(|&h| h == joaat("SpchDsp_6")).unwrap();
        let mut ring = Ring::new(RING);
        let mut mix = SpeakerMix::new();
        let t = Instant::now();
        let quiet = [0f32; FRAME];
        let voice = [0.5f32; FRAME];
        // Every mixer frame comes at the same instant: the hold never
        // fires, so only the frames' own groups can close them.
        for frame in 0..10 {
            mix.add(scanner, &quiet, &quiet, t, &mut ring);
            mix.add(call, &voice, &voice, t, &mut ring);
            assert_eq!(ring.len, frame * FRAME, "frame {frame}: one frame out per mixer frame, none held");
        }
        let mut out = [[0.0; 2]; FRAME];
        while ring.pop_into(&mut out) > 0 {
            assert!(out.iter().all(|f| *f == [0.5, 0.5]));
        }
        // The call ends: the scanner alone, still one frame per mixer
        // frame, the call's last frame not lost.
        for _ in 0..3 {
            mix.add(scanner, &quiet, &quiet, t, &mut ring);
        }
        assert_eq!(ring.len, 3 * FRAME);
        ring.pop_into(&mut out);
        assert!(out.iter().all(|f| *f == [0.5, 0.5]), "the call's last frame");
        ring.clear();
        // Everything quiet: the last frame goes out with the hold, not
        // later.
        mix.flush_if_old(t + SPEAKER_HOLD, &mut ring);
        assert_eq!(ring.len, FRAME);
        // The list's last slot (bit 31) works as the first.
        let mut mix = SpeakerMix::new();
        ring.clear();
        for _ in 0..3 {
            mix.add(MOST_SPEAKER_GROUPS - 1, &voice, &voice, t, &mut ring);
            mix.add(0, &voice, &voice, t, &mut ring);
        }
        assert_eq!(ring.len, 2 * FRAME);
        ring.pop_into(&mut out);
        assert!(out.iter().all(|f| *f == [1.0, 1.0]));
    }

    #[test]
    fn haptics_bt_switches_hook_the_mixer_without_the_usb_player() {
        let _alone = live::test_alone();
        let usb_off = Config::from_vars(|_| None);
        let bt_off = bt::BtConfig::from_vars(|_| None);
        // Nothing asked: the mixer is not hooked, nothing is copied.
        assert!(!wants(&usb_off, &bt_off));
        assert!(!capture_haptics(&usb_off, &bt_off) && !capture_speaker(&usb_off, &bt_off));
        // Bluetooth alone hooks the mixer and copies what it sends, but the
        // USB player (`plays`) stays off.
        let hd = bt::BtConfig::from_vars(|k| (k == "LARP_DS_BT_HAPTICS").then(|| "1".into()));
        assert!(wants(&usb_off, &hd) && !usb_off.plays());
        assert!(capture_haptics(&usb_off, &hd) && !capture_speaker(&usb_off, &hd));
        let rumble = bt::BtConfig::from_vars(|k| (k == "LARP_DS_BT_HAPTICS").then(|| "rumble".into()));
        assert!(capture_haptics(&usb_off, &rumble));
        let speaker = bt::BtConfig::from_vars(|k| (k == "LARP_DS_BT_SPEAKER").then(|| "1".into()));
        assert!(wants(&usb_off, &speaker) && capture_speaker(&usb_off, &speaker) && !capture_haptics(&usb_off, &speaker));
        // USB as before.
        let usb = Config::from_vars(|k| (k == "LARP_DS_HAPTICS").then(|| "1".into()));
        assert!(wants(&usb, &bt_off) && capture_haptics(&usb, &bt_off) && usb.plays());
    }

    #[test]
    fn haptics_bt_switches_leave_the_usb_player_as_it_was() {
        let _alone = live::test_alone();
        // USB haptics on, and the Bluetooth speaker: the hook fills both
        // rings, but the USB pad plays only its haptics (channels 3 and 4),
        // never the speaker Bluetooth asked for (channels 1 and 2).
        let usb = Config::from_vars(|k| (k == "LARP_DS_HAPTICS").then(|| "1".into()));
        let bt_speaker = bt::BtConfig::from_vars(|k| (k == "LARP_DS_BT_SPEAKER").then(|| "1".into()));
        assert!(capture_speaker(&usb, &bt_speaker));
        let mut r = Rings { haptics: Ring::new(RING), speaker: Ring::new(RING), mix: SpeakerMix::new() };
        r.haptics.push(&[0.5; FRAME], &[0.25; FRAME]);
        r.speaker.push(&[0.75; FRAME], &[0.75; FRAME]);
        let (mut haptics, mut speaker) = ([[0f32; 2]; FRAME], [[0f32; 2]; FRAME]);
        let (got_h, got_s) = player_take(&mut r, &usb, &mut haptics, &mut speaker);
        assert_eq!((got_h, got_s), (FRAME, 0));
        assert_eq!(r.speaker.len, 0, "the speaker's frames are dropped, not kept");
        let mut out = vec![9f32; FRAME * 4];
        interleave(&speaker[..got_s], 1.0, &haptics[..got_h], 1.0, 4, &mut out);
        assert!(out.chunks_exact(4).all(|f| f == [0.0, 0.0, 0.5, 0.25]), "{:?}", &out[..4]);
        // And the other way round: USB speaker, Bluetooth haptics.
        let usb = Config::from_vars(|k| (k == "LARP_DS_SPEAKER").then(|| "1".into()));
        r.haptics.push(&[0.5; FRAME], &[0.25; FRAME]);
        r.speaker.push(&[0.75; FRAME], &[0.75; FRAME]);
        let (got_h, got_s) = player_take(&mut r, &usb, &mut haptics, &mut speaker);
        assert_eq!((got_h, got_s), (0, FRAME));
        assert_eq!(r.haptics.len, 0);
        interleave(&speaker[..got_s], 1.0, &haptics[..got_h], 1.0, 4, &mut out);
        assert!(out.chunks_exact(4).all(|f| f == [0.75, 0.75, 0.0, 0.0]));
        // Both on USB: both, as before.
        let both = Config::from_vars(|k| matches!(k, "LARP_DS_HAPTICS" | "LARP_DS_SPEAKER").then(|| "1".into()));
        r.haptics.push(&[0.5; FRAME], &[0.25; FRAME]);
        r.speaker.push(&[0.75; FRAME], &[0.75; FRAME]);
        assert_eq!(player_take(&mut r, &both, &mut haptics, &mut speaker), (FRAME, FRAME));
    }

    #[test]
    fn haptics_ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        assert_eq!(r.dropped, 1);
        assert_eq!(r.frames, 2);
        assert_eq!(r.peak, 5.0);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(out[..4], [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]);
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn haptics_interleave_speaker_on_1_2_and_actuators_on_3_4() {
        // (B32: the speaker's two channels carry the mono mix.)
        let mut out = [9.0f32; 12];
        interleave(&[[0.25, 0.75]], 1.0, &[[0.1, -0.2], [0.5, 0.9], [0.0, 0.25]], 2.0, 4, &mut out);
        assert_eq!(out, [0.5, 0.5, 0.2, -0.4, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.5]);
        // More channels: the rest stay zero.
        let mut out = [9.0f32; 6];
        interleave(&[[0.5, -2.5]], 1.0, &[], 1.0, 6, &mut out);
        assert_eq!(out, [-1.0, -1.0, 0.0, 0.0, 0.0, 0.0]);
        // Fewer than 4 channels: nothing is played.
        let mut out = [9.0f32; 4];
        interleave(&[[0.1, 0.2]; 2], 1.0, &[[0.3, 0.4]; 2], 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn haptics_speaker_groups_sum_per_frame() {
        let mut ring = Ring::new(RING);
        let mut mix = SpeakerMix::new();
        let t = Instant::now();
        let a = [0.25f32; FRAME];
        let b = [0.5f32; FRAME];
        // Two groups of one frame are summed into one.
        mix.add(0, &a, &b, t, &mut ring);
        mix.add(1, &b, &a, t, &mut ring);
        assert_eq!(ring.len, 0);
        // The first group again: the frame before goes out.
        mix.add(0, &a, &a, t, &mut ring);
        assert_eq!(ring.len, FRAME);
        let mut out = [[0.0; 2]; FRAME];
        ring.pop_into(&mut out);
        assert!(out.iter().all(|f| *f == [0.75, 0.75]));
        // A frame alone goes out once it is old.
        mix.flush_if_old(t + Duration::from_millis(1), &mut ring);
        assert_eq!(ring.len, 0);
        mix.flush_if_old(t + SPEAKER_HOLD, &mut ring);
        assert_eq!(ring.len, FRAME);
        ring.pop_into(&mut out);
        assert!(out.iter().all(|f| *f == [0.25, 0.25]));
        // Nothing seen: nothing goes out.
        mix.flush_if_old(t + Duration::from_secs(1), &mut ring);
        assert_eq!(ring.len, 0);
    }

    #[test]
    fn haptics_probe_levels() {
        let mut s = ProbeStat::default();
        s.note(7, &[0.5; FRAME], &[-0.5; FRAME]);
        s.note(7, &[0.5; FRAME], &[-0.5; FRAME]);
        assert_eq!((s.hash, s.frames), (7, 2));
        let (rms, peak) = s.levels_db();
        assert!((rms - -6.0206).abs() < 0.01 && (peak - -6.0206).abs() < 0.01);
        assert!(ProbeStat::default().levels_db().0 < -170.0);
    }

    #[test]
    fn haptics_endpoint_names_and_selection() {
        assert!(player::is_dualsense("Speakers (DualSense Wireless Controller)"));
        assert!(player::is_dualsense("Speakers (Wireless Controller)"));
        assert!(!player::is_dualsense("Speakers (Realtek(R) Audio)"));
        let candidates = vec![
            (0u32, "Speakers (Realtek(R) Audio)".to_owned()),
            (1u32, "Speakers (Wireless Controller)".to_owned()),
            (2u32, "Headset (Wireless Controller)".to_owned()),
            (3u32, "Speakers (DualSense Wireless Controller)".to_owned()),
        ];
        let picked = player::select_endpoint(candidates, |&id, _| match id {
            1 => Err("AUDCLNT_E_DEVICE_INVALIDATED"),
            2 => Ok(2),
            3 => Ok(4),
            other => panic!("non-DualSense endpoint {other} should not be probed"),
        });
        assert_eq!(picked, Some((3u32, "Speakers (DualSense Wireless Controller)".to_owned())));
        let none = player::select_endpoint(
            vec![(10u32, "Speakers (Wireless Controller)".to_owned()), (11u32, "Headset (DualSense Wireless Controller)".to_owned())],
            |&id, _| if id == 10 { Err("unavailable") } else { Ok(2) },
        );
        assert_eq!(none, None);
    }

    #[test]
    fn haptics_the_same_failure_is_warned_once_and_waited_longer() {
        let mut last = None;
        let busy = "Initialize: 0x8889000a";
        let pad = "Speakers (DualSense Wireless Controller)";
        let (warn, wait) = player::next_try(&mut last, player::FIRST_WAIT_S, pad, busy);
        assert!(warn);
        assert_eq!(wait, 3);
        let waits: Vec<_> = (0..6)
            .scan(wait, |wait, _| {
                let (warn, next) = player::next_try(&mut last, *wait, pad, busy);
                assert!(!warn, "the same failure: not warned again");
                *wait = next;
                Some(next)
            })
            .collect();
        assert_eq!(waits, [6, 12, 24, 48, 60, 60]);
        // Another failure is news.
        assert_eq!(player::next_try(&mut last, 60, pad, "Start: 0x88890004"), (true, 3));
        assert_eq!(player::next_try(&mut last, 3, "Headset (DualSense Wireless Controller)", "Start: 0x88890004"), (true, 3));
    }

    /// B32: over USB the speaker plays (L+R)/2 on both of its channels: the
    /// police radio panned to one side is still heard.
    #[test]
    fn alto_falante_usb_mono() {
        let _alone = live::test_alone();
        let mut out = [9.0f32; 8];
        interleave(&[[0.8, 0.0], [0.0, -0.4]], 1.0, &[], 1.0, 4, &mut out);
        assert_eq!(out, [0.4, 0.4, 0.0, 0.0, -0.2, -0.2, 0.0, 0.0]);
        // With the gain, clamped.
        interleave(&[[1.0, 1.0], [0.5, 0.5]], 4.0, &[], 1.0, 4, &mut out);
        assert_eq!(out, [1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]);
        // The menu's volume 0 is silence on USB too (its gain, B33/M-S1).
        let usb = Config::from_vars(|k| (k == "LARP_DS_SPEAKER").then(|| "1".into()));
        live::set_volume(Some(0));
        assert_eq!(usb_speaker_gain(&usb), 0.0);
        live::set_volume(Some(50));
        assert!((usb_speaker_gain(&usb) - 0.5).abs() < 1e-6);
        live::set_volume(None);
        assert!((usb_speaker_gain(&usb) - 1.0).abs() < 1e-6);
        // The variable's gain wins over the menu's.
        live::set_gain_db(6.0);
        assert!((speaker_gain_now(&usb) - 10f32.powf(0.3)).abs() < 1e-4);
        let gained = Config::from_vars(|k| (k == "LARP_SPEAKER_GAIN_DB").then(|| "0".into()));
        assert_eq!(speaker_gain_now(&gained), 1.0);
        live::set_gain_db(0.0);
    }

    /// B31: the finder is off unless its variable turns it on.
    #[test]
    fn finder_desligado_por_padrao() {
        let _alone = live::test_alone();
        let speaker = Config::from_vars(|k| (k == "LARP_DS_SPEAKER").then(|| "1".into()));
        let bt_off = bt::BtConfig::from_vars(|_| None);
        assert!(!speaker.find);
        assert!(!finding(&speaker, &bt_off));
        assert!(!tallies(&speaker, &bt_off, false), "the mixer's groups are not tallied");
    }

    /// B31: once its lines are spent the finder stops the tallying; the
    /// probe never does.
    #[test]
    fn sonda_para_quando_esgota() {
        let _alone = live::test_alone();
        let find = Config::from_vars(|k| matches!(k, "LARP_DS_SPEAKER" | "LARP_DS_SPEAKER_FIND").then(|| "1".into()));
        let bt_off = bt::BtConfig::from_vars(|_| None);
        assert!(tallies(&find, &bt_off, false));
        assert!(!tallies(&find, &bt_off, true));
        let probe = Config::from_vars(|k| (k == "LARP_MIX_PROBE").then(|| "1".into()));
        assert!(tallies(&probe, &bt_off, true));
        // The finder's budget runs out.
        let mut f = Finder::default();
        let mut t = 0;
        while f.lines < FIND_MOST_LINES && t < 1_000_000 {
            let groups: Vec<(usize, u32, f32)> = (0..40).map(|i| (i, i as u32 + 1, 0.5)).collect();
            f.second(t, &groups, &[]);
            t += FIND_QUIET_S + 1;
        }
        assert_eq!(f.lines, FIND_MOST_LINES);
    }

    /// M-S3: "in the pad alone" silences what the pad plays, only while the
    /// pad takes sound; the other routes silence nothing.
    #[test]
    fn so_no_controle_zera_o_que_o_controle_toca() {
        use live::Route::{Both, Off, Pad, Pc};
        assert!(only_pad_silences(Some(Pad), true, Some(10)));
        assert!(only_pad_silences(Some(Pad), true, Some(ONLY_PAD_READY_MS)));
        assert!(!only_pad_silences(Some(Pad), false, Some(10)), "a group the pad does not play stays");
        for route in [None, Some(Both), Some(Pc), Some(Off)] {
            assert!(!only_pad_silences(route, true, Some(10)), "{route:?}");
        }
        // The call's groups are the sixteen SpchDsp ones, not the scanner's.
        assert!(is_call_group(joaat("SpchDsp_3")) && is_call_group(joaat("SpchDsp_15")));
        assert!(!is_call_group(joaat("ScannerPos")) && !is_call_group(joaat("Speech")));
        // "Calls" alone takes no radio; with the radio it takes both.
        assert!(speaker_takes(live::Speaker::Calls, joaat("SpchDsp_6")));
        assert!(!speaker_takes(live::Speaker::Calls, joaat("ScannerFE")));
        assert!(speaker_takes(live::Speaker::CallsRadio, joaat("ScannerFE")));
        assert!(!speaker_takes(live::Speaker::Off, joaat("SpchDsp_6")));
    }

    /// M-S3: with no pad taking sound (it went, is muted, or never was) a
    /// call is never taken out of the mix: it stays on the PC.
    #[test]
    fn so_no_controle_nunca_zera_sem_controle() {
        use live::Route::Pad;
        assert!(!only_pad_silences(Some(Pad), true, None), "never there");
        assert!(!only_pad_silences(Some(Pad), true, Some(ONLY_PAD_READY_MS + 1)), "the pad went");
    }

    /// The player's route wins over the variables; without one they say.
    #[test]
    fn o_roteamento_vence_a_variavel() {
        use live::Route::{Both, Off, Pad, Pc};
        for var in [false, true] {
            assert!(live::pad_plays(Some(Pad), var) && live::pad_plays(Some(Both), var));
            assert!(!live::pad_plays(Some(Pc), var) && !live::pad_plays(Some(Off), var));
            assert_eq!(live::pad_plays(None, var), var);
        }
    }
}
