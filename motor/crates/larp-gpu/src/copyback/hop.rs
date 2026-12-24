//! `LARP_COPY_BACK_HOP`: the copies into textures' readback buffers
//! ([`super::buffers`]) in two steps, the second on a copy queue of its own.
//!
//! By the sea the title's CPU reads the water's height maps every frame:
//! some 15 textures, 3.5 MB, copied behind the submissions that wrote them
//! into buffers in the PC's memory. Without the switch the queue that ran
//! the submission sends every byte over the bus itself, and the next
//! submission's lists stand behind that: 0.16 and 0.15 ms of the graphics
//! queue a frame in two 4K scenes by the sea (each the median of six runs,
//! 22/12, with the 0.4 MB that stay straight). With it that queue copies the
//! textures into the card's own memory (the first step: the same place of the
//! same list), and a copy queue that does nothing else takes the bytes from
//! there to the readback buffers, behind the submission's fence (the second),
//! while the graphics queue goes on.
//!
//! The title is given the same bytes, a little later: when the second step has
//! run, not when the submission has. The time between the two is on the line
//! ([`line`], timed by [`clock`]). What keeps a reader off a copy that is not
//! in yet:
//!
//! - **A submission lands behind its second step** ([`landable`]): its
//!   bottom-of-pipe values and fence signals reach the title, and what it
//!   used is free, only once the readback buffers hold the bytes, as when
//!   the copies stood in the submission itself. What the title waits for by
//!   value, it still finds done.
//! - **The water's readers wait for no value: they count.** They read a slot
//!   written two update ticks before (`super::buffers`), without a look at the
//!   card. What covers them is the title's end of a frame: its render thread
//!   waits there for the fence of the frame before (`crate::framewaits`), told
//!   once that frame has landed, second steps and all.
//! - **A texture the title Maps to read goes straight** ([`takes`]): it is
//!   read a frame after its write with nothing in between (the comment of
//!   `super`), so even a short delay could hand it the write before.
//!
//! And of the copies themselves:
//!
//! - **Which textures.** Those of [`LEAST`] bytes or more whose copy fills
//!   its buffer with no gap between the rows: the second step copies one run
//!   of bytes, and a gap would hold an earlier piece's.
//! - **The copies of one texture keep their order.** The second steps run on
//!   one queue, in the submissions' order. A copy that goes straight where the
//!   texture's last took two steps (there is no memory for the first, or the
//!   title has begun to Map it) has its submission's queue go behind the
//!   second steps sent so far ([`Plan::order`]). A submission that is waited
//!   for finds none in the air, and copies straight.
//! - **No piece is written again under a copy.** The card's memory is cut
//!   from arenas (`crate::uploadcard`) that start again only once the last
//!   submission that took a piece of them has landed.
//!
//! The readback objects ([`super::readbacks`], 0.4 MB a frame) are copied
//! straight as before.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::buffers::Kept;
use crate::host::Host;
use crate::resource::HostTexture;
use crate::uploadcard::{Arenas, Lack};

/// The least bytes of a texture whose copy takes two steps: fewer are over
/// the bus before a second queue has begun.
const LEAST: u64 = 64 << 10;
/// Bytes of an arena for the first steps: more than two frames of the copies
/// seen.
const ARENA: u64 = 8 << 20;
/// The most arenas made. One is made only where none can be started again.
const MOST: usize = 4;
/// A second step that has run later than this after its submission is counted
/// on the line: still a small part of a frame.
const LATE: Duration = Duration::from_millis(2);

/// What `LARP_COPY_BACK_HOP` says (read once): `Some(true)`, the copies in
/// two steps; `Some(false)`, straight as without the switch, counted for the
/// frame line; `None`, not set: neither.
fn asked() -> Option<bool> {
    static ASKED: OnceLock<Option<bool>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = larp_core::switch::asked("LARP_COPY_BACK_HOP");
        if let Some(on) = asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                "copies back into textures' readback buffers: through the card's memory and over the bus on a copy queue \
                 of their own (LARP_COPY_BACK_HOP; 0 counts them only)"
            );
        }
        asked
    })
}

/// Whether the copy of a texture of `len` bytes takes two steps; `whole`:
/// it writes every one of them; `mapped`: the title Maps the texture to read
/// it.
fn takes(len: u64, whole: bool, mapped: bool) -> bool {
    whole && !mapped && len >= LEAST
}

/// The queue of the second steps, and its fence.
struct Second {
    queue: ID3D12CommandQueue,
    /// Signalled behind each second step.
    fence: ID3D12Fence,
    /// The last value signalled on it. A step is sent under the submission
    /// lock.
    sent: AtomicU64,
    /// To the thread that times the steps ([`clock`]), if there is one.
    clock: Option<Sender<Sent>>,
}
// SAFETY: a D3D12 queue and a fence, free-threaded.
unsafe impl Send for Second {}
// SAFETY: as above.
unsafe impl Sync for Second {}

impl Second {
    fn make(host: &Host) -> windows::core::Result<Second> {
        let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COPY, ..Default::default() };
        // SAFETY: plain creations.
        let queue: ID3D12CommandQueue = unsafe { host.device.CreateCommandQueue(&desc) }?;
        // SAFETY: as above.
        let fence: ID3D12Fence = unsafe { host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }?;
        crate::host::name(&queue, || "copies back over the bus".into());
        let (told, steps) = channel();
        let clock = std::thread::Builder::new().name("larp-copy-clock".into()).spawn(move || clock(steps));
        Ok(Second { queue, fence, sent: AtomicU64::new(0), clock: clock.ok().map(|_| told) })
    }

    /// The value every second step sent so far lies before, if the card has
    /// not run them all.
    fn in_air(&self) -> Option<u64> {
        let sent = self.sent.load(Ordering::Acquire);
        // SAFETY: a plain query.
        (sent > unsafe { self.fence.GetCompletedValue() }).then_some(sent)
    }

    /// Sends the second step of `places`, recorded into `list` (open, of the
    /// copy queues' type), behind `value` of `behind`: the value of
    /// [`Second::fence`] that stands behind it. Under the submission lock.
    fn send(
        &self,
        places: &[Option<Place>],
        list: &ID3D12GraphicsCommandList,
        behind: &ID3D12Fence,
        value: u64,
    ) -> windows::core::Result<u64> {
        let mine = self.sent.load(Ordering::Relaxed) + 1;
        let at = Instant::now();
        // SAFETY: an open list of ours; live buffers (the arenas', kept for
        // the run, and readback buffers, retired past this submission's
        // landing), each copy inside both; our queue and live fences, the
        // first at a value whose signal is on its queue already.
        unsafe {
            for p in places.iter().flatten() {
                list.CopyBufferRegion(&p.to, 0, &p.from, p.at, p.len);
            }
            list.Close()?;
            crate::submitzones::queue_call!(Wait, self.queue.Wait(behind, value))?;
            crate::submitzones::queue_call!(Execute, self.queue.ExecuteCommandLists(&[Some(list.cast()?)]));
            crate::submitzones::queue_call!(Signal, self.queue.Signal(&self.fence, mine))?;
        }
        self.sent.store(mine, Ordering::Release);
        if let Some(clock) = &self.clock {
            let _ = clock.send(Sent { behind: behind.clone(), value, step: self.fence.clone(), mine, at });
        }
        Ok(mine)
    }
}

/// A second step sent, for the thread that times it ([`clock`]).
struct Sent {
    /// The fence of the submission it stands behind, and its value there.
    behind: ID3D12Fence,
    value: u64,
    /// [`Second::fence`], and its value behind the step.
    step: ID3D12Fence,
    mine: u64,
    /// When it was sent.
    at: Instant,
}

/// The thread that times the second steps, in their order: how long after the
/// card has run a submission its second step has, which is how much later
/// than without the switch the bytes are where the title reads them. A thread
/// of its own, as the relay may be landing something at either moment. It
/// ends with its [`Second`].
fn clock(steps: Receiver<Sent>) {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
    // It does nothing but sleep and look at the time, and a late look is a
    // wrong time: over the title's recording threads, which are at HIGHEST.
    // SAFETY: a plain setting of the calling thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) };
    // The submission before: its queue's fence, and when it had run.
    let mut before: Option<(ID3D12Fence, Instant)> = None;
    for Sent { behind, value, step, mine, at } in steps {
        // SAFETY: a query of and waits for live fences (with no event the
        // call returns once the value is reached; a removed device's fences
        // have reached every value).
        let seen = unsafe {
            (behind.GetCompletedValue() < value).then(|| {
                let _ = behind.SetEventOnCompletion(value, Default::default());
                Instant::now()
            })
        };
        let last = before.take().filter(|(queue, _)| *queue == behind).map(|(_, ran)| ran);
        let ran = ran_at(seen, last, at);
        // SAFETY: as above.
        let _ = unsafe { step.SetEventOnCompletion(mine, Default::default()) };
        timed(ran.elapsed());
        before = Some((behind, ran));
    }
}

/// When the card had run a submission whose second step was sent at `at`:
/// `seen`, where the clock's thread waited for it. Where it had run before the
/// thread looked (it was still waiting for the step before), the earliest it
/// can have: no sooner than the submission before it on its queue (`last`) and
/// than the sending. So steps close together are timed too long, not too
/// short.
fn ran_at(seen: Option<Instant>, last: Option<Instant>, at: Instant) -> Instant {
    seen.unwrap_or_else(|| last.map_or(at, |last| last.max(at)))
}

/// A second step had run so long after its submission.
fn timed(behind: Duration) {
    let ns = behind.as_nanos() as u64;
    let [steps, sum, most, late] = &BEHIND;
    steps.fetch_add(1, Ordering::Relaxed);
    sum.fetch_add(ns, Ordering::Relaxed);
    most.fetch_max(ns, Ordering::Relaxed);
    late.fetch_add(u64::from(behind > LATE), Ordering::Relaxed);
}

/// The second steps' queue, made at the first ask with the switch on
/// ([`frame`]); none without it, or where the host makes none: every copy is
/// then straight.
fn second() -> Option<&'static Second> {
    static SECOND: OnceLock<Option<Second>> = OnceLock::new();
    SECOND
        .get_or_init(|| {
            if asked() != Some(true) {
                return None;
            }
            Second::make(crate::host::host()?)
                .inspect_err(|e| tracing::warn!(error = %e, "copies back: no copy queue of their own; they go straight"))
                .ok()
        })
        .as_ref()
}

/// An arena's buffer, in the card's memory.
struct Memory(ID3D12Resource);
// SAFETY: a D3D12 resource, free-threaded.
unsafe impl Send for Memory {}

static ARENAS: Mutex<Arenas<Memory>> = Mutex::new(Arenas::new(ARENA, MOST));

fn arenas() -> MutexGuard<'static, Arenas<Memory>> {
    ARENAS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The memory of an arena.
fn make() -> Option<Memory> {
    let buffer = crate::host::host()?.uav_buffer(crate::hostmem::Pool::Copies, ARENA)?;
    crate::host::name(&buffer, || "copies back, between their two steps".into());
    Some(Memory(buffer))
}

/// With each frame the title begins (`crate::frame`): the queue and the first
/// arena, once, as soon as the host's device is there. The first submission by
/// the sea would else make them under the submission lock.
pub(crate) fn frame() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::Relaxed) || asked() != Some(true) || crate::host::host_if_made().is_none() {
        return;
    }
    DONE.store(true, Ordering::Relaxed);
    if second().is_none() {
        return;
    }
    // (Made with the arenas' lock free. If a submission made one meanwhile
    // there are two, of the most there may be.)
    let none = arenas().made() == 0;
    if none && let Some(memory) = make() {
        arenas().add(memory);
    }
}

/// `len` bytes of the card's memory for submission `number`, its own until
/// it has landed: the buffer, and where they begin in it.
fn cut(len: u64, number: u64) -> Option<(ID3D12Resource, u64)> {
    let mut arenas = arenas();
    loop {
        match arenas.cut(len, crate::host::finished()) {
            Ok((arena, at)) => {
                // Cut by the submission that takes it.
                arenas.taken(arena, number);
                return Some((arenas.memory(arena).0.clone(), at));
            }
            Err(Lack::Room) => return None,
            Err(Lack::Arena) => {
                let Some(memory) = make() else {
                    arenas.refuse();
                    return None;
                };
                arenas.add(memory);
            }
        }
    }
}

/// Of copies of textures: each one's bytes, whether it may take two steps
/// ([`takes`]), and whether the texture's copy before did, which is told of
/// this one from here on. The memory `cut` gives those that take two steps
/// now, and whether one goes straight whose copy before did not.
fn first_steps<'a, T>(
    copies: impl Iterator<Item = (u64, bool, &'a AtomicBool)>,
    mut cut: impl FnMut(u64) -> Option<T>,
) -> (Vec<Option<T>>, bool) {
    let mut turned = false;
    let steps = copies
        .map(|(len, may, before)| {
            let memory = if may { cut(len) } else { None };
            turned |= before.swap(memory.is_some(), Ordering::Relaxed) && memory.is_none();
            memory
        })
        .collect();
    (steps, turned)
}

/// Where one texture's bytes lie between its two steps, and where they go.
struct Place {
    from: ID3D12Resource,
    at: u64,
    to: ID3D12Resource,
    len: u64,
}

/// The way the copies behind one submission go. The default: all straight.
#[derive(Default)]
pub(crate) struct Plan {
    /// Of each copy of the submission's work, in its order: the place of one
    /// that takes two steps.
    places: Vec<Option<Place>>,
    /// The value of the second steps' fence the submission's queue goes
    /// behind first ([`Plan::order`]).
    after: Option<u64>,
}

impl Plan {
    /// The way of the copies of `work`, behind submission `number`, which is
    /// sent ahead (`crate::host::late`). Under the submission lock.
    pub(super) fn of(work: &[(Arc<Kept>, Arc<HostTexture>)], number: u64) -> Plan {
        let mut plan = Plan::default();
        if asked().is_none() || work.is_empty() {
            return plan;
        }
        if let Some(second) = second() {
            let copies = work.iter().map(|(k, _)| {
                let (len, whole, mapped) = k.run();
                (len, takes(len, whole, mapped), k.stepped())
            });
            let (steps, turned) = first_steps(copies, |len| cut(len, number));
            plan.places = steps
                .into_iter()
                .zip(work)
                .map(|(memory, (k, _))| {
                    let (from, at) = memory?;
                    Some(Place { from, at, to: k.buffer().clone(), len: k.run().0 })
                })
                .collect();
            if turned {
                plan.after = second.in_air();
            }
        }
        for (i, (k, _)) in work.iter().enumerate() {
            let [copies, bytes] = &COPIES[usize::from(plan.place(i).is_none())];
            copies.fetch_add(1, Ordering::Relaxed);
            bytes.fetch_add(k.run().0, Ordering::Relaxed);
        }
        plan
    }

    /// Where copy `i` of the work writes: the memory between its two steps,
    /// with the place there, or none (straight into its readback buffer).
    pub(super) fn place(&self, i: usize) -> Option<(&ID3D12Resource, u64)> {
        let place = self.places.get(i)?.as_ref()?;
        Some((&place.from, place.at))
    }

    /// Whether a copy of the submission takes a second step.
    pub(crate) fn steps(&self) -> bool {
        self.places.iter().any(Option::is_some)
    }

    /// Ahead of the submission's lists on `queue`: behind the second steps
    /// sent so far, where a texture whose copy before took two steps is copied
    /// straight, so that the earlier copy does not come last.
    pub(crate) fn order(&self, queue: &ID3D12CommandQueue) -> windows::core::Result<()> {
        let (Some(value), Some(second)) = (self.after, second()) else {
            return Ok(());
        };
        // SAFETY: a live queue and our fence, at a value whose signal is on
        // the second steps' queue already.
        unsafe { crate::submitzones::queue_call!(Wait, queue.Wait(&second.fence, value)) }
    }

    /// The second step ([`Second::send`]), recorded into `list`.
    pub(crate) fn send(
        &self,
        list: &ID3D12GraphicsCommandList,
        behind: &ID3D12Fence,
        value: u64,
    ) -> windows::core::Result<u64> {
        let second = second().ok_or_else(windows::core::Error::empty)?;
        STEPS.fetch_add(1, Ordering::Relaxed);
        second.send(&self.places, list, behind, value)
    }
}

/// Of the first things of the line of what waits for the card, each with
/// the value behind its second step (`None`: it has none): how many can be
/// landed, from the front, as far as those steps go. A flight does not land
/// before its own has run, and nothing lands before what stands ahead of it.
pub(crate) fn landable(seconds: impl Iterator<Item = Option<u64>>) -> usize {
    // SAFETY: a plain query.
    run_so_far(seconds, || second().map_or(u64::MAX, |s| unsafe { s.fence.GetCompletedValue() }))
}

/// [`landable`]; `reached` is asked at most once, and not where nothing has a
/// second step.
fn run_so_far(seconds: impl Iterator<Item = Option<u64>>, reached: impl FnOnce() -> u64) -> usize {
    let reached = std::cell::LazyCell::new(reached);
    seconds.take_while(|value| value.is_none_or(|value| value <= *reached)).count()
}

/// The fence and the value to wait for until the second step at `value` has
/// run, and with it all the submission it stands behind.
pub(crate) fn behind(value: u64) -> Option<(ID3D12Fence, u64)> {
    Some((second()?.fence.clone(), value))
}

/// Since the last frame line: the copies that took two steps and those that
/// went straight, with their bytes; and the second steps sent.
static COPIES: [[AtomicU64; 2]; 2] = [const { [const { AtomicU64::new(0) }; 2] }; 2];
static STEPS: AtomicU64 = AtomicU64::new(0);
/// Of the second steps timed since then ([`timed`]): how many; how long after
/// its submission each had run, in nanoseconds, all together and the most; and
/// how many of them were later than [`LATE`].
static BEHIND: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The copies' line, with each frame line.
pub(crate) fn line(frames: f64) {
    let Some(on) = asked() else { return };
    let [two, straight] = COPIES.each_ref().map(|c| c.each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64 / frames));
    let steps = STEPS.swap(0, Ordering::Relaxed) as f64 / frames;
    let made = arenas().made();
    let [timed, sum, most, late] = BEHIND.each_ref().map(|n| n.swap(0, Ordering::Relaxed) as f64);
    tracing::info!(
        target: "larp_gpu::host",
        "copies back into textures' readback buffers per frame (LARP_COPY_BACK_HOP={}): through the card's memory {:.1} \
         ({:.2} MB, over the bus in {steps:.1} lists of a copy queue; {made} arenas of {} MB), straight {:.1} \
         ({:.2} MB); a second step had run {:.3} ms after its submission, {:.3} at most ({timed} timed, {late} over \
         {} ms)",
        u8::from(on),
        two[0],
        two[1] / 1e6,
        ARENA >> 20,
        straight[0],
        straight[1] / 1e6,
        sum / timed.max(1.0) / 1e6,
        most / 1e6,
        LATE.as_millis(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_copies_with_no_gap_take_two_steps() {
        assert!(takes(LEAST, true, false) && takes(524_288, true, false));
        // A gap between the rows would bring an earlier piece's bytes.
        assert!(!takes(524_288, false, false));
        assert!(!takes(LEAST - 1, true, false));
    }

    #[test]
    fn a_texture_the_title_maps_to_read_goes_straight_whatever_its_size() {
        assert!(!takes(LEAST, true, true) && !takes(524_288, true, true));
    }

    #[test]
    fn each_copy_keeps_its_place_and_one_that_turns_straight_is_told() {
        const LENGTHS: [u64; 5] = [262_144, 256, 524_288, 16_384, 65_536];
        let before: [AtomicBool; 5] = Default::default();
        let copies = |may: [bool; 5]| {
            LENGTHS.into_iter().zip(may).zip(&before).map(|((len, may), before)| (len, may, before))
        };
        let often = [true, false, true, false, true];
        let mut at = 0;
        let (steps, turned) = first_steps(copies(often), |len| {
            at += len;
            Some(at - len)
        });
        assert_eq!(steps, [Some(0), None, Some(262_144), None, Some(786_432)]);
        assert!(!turned, "none had a copy before");
        // The second that takes two steps is given no memory: it goes straight,
        // behind its copy before.
        let mut asked = 0;
        let (steps, turned) = first_steps(copies(often), |_| {
            asked += 1;
            (asked != 2).then_some(asked)
        });
        assert_eq!(steps, [Some(1), None, None, None, Some(3)]);
        assert!(turned);
        // Again: its copy before went straight too.
        let (steps, turned) = first_steps(copies(often), |len| (len != 524_288).then_some(len));
        assert_eq!(steps, [Some(262_144), None, None, None, Some(65_536)]);
        assert!(!turned);
        // The title begins to Map the first: straight from now on, and told once.
        let mapped = [false, false, true, false, true];
        assert!(first_steps(copies(mapped), Some).1);
        assert!(!first_steps(copies(mapped), Some).1);
    }

    #[test]
    fn a_step_close_behind_another_is_not_timed_too_short() {
        let ms = Duration::from_millis;
        let sent = Instant::now();
        // The thread waited for the submission: when it saw it run.
        assert_eq!(ran_at(Some(sent + ms(9)), Some(sent + ms(3)), sent), sent + ms(9));
        // It had run while the step before was waited for: after the
        // submission before it, or after it was sent if that is later.
        assert_eq!(ran_at(None, Some(sent + ms(3)), sent), sent + ms(3));
        assert_eq!(ran_at(None, Some(sent - ms(30)), sent), sent);
        assert_eq!(ran_at(None, None, sent), sent);
    }

    #[test]
    fn a_submission_lands_behind_its_own_second_step() {
        let line = [None, Some(4), None, Some(5), None];
        assert_eq!(run_so_far(line.into_iter(), || 3), 1);
        assert_eq!(run_so_far(line.into_iter(), || 4), 3);
        assert_eq!(run_so_far(line.into_iter(), || 5), 5);
        // A removed device's fences read as reached.
        assert_eq!(run_so_far(line.into_iter(), || u64::MAX), 5);
        assert_eq!(run_so_far([Some(1)].into_iter(), || 0), 0);
    }

    #[test]
    fn the_fence_is_not_asked_where_nothing_has_a_second_step() {
        assert_eq!(run_so_far([None, None].into_iter(), || panic!("asked")), 2);
        assert_eq!(run_so_far(std::iter::empty(), || panic!("asked")), 0);
    }

    /// On the card: nothing goes over before the submission's fence, then
    /// every byte is where it belongs.
    #[test]
    #[ignore = "requires a D3D12 card; no title"]
    fn the_second_step_runs_behind_the_submission() {
        const LEN: usize = 256 << 10;
        let host = crate::host::host().expect("the host's device");
        let second = Second::make(host).unwrap();
        let bytes: Vec<u8> = (0..2 * LEN).map(|i| (i.wrapping_mul(31) >> 3) as u8).collect();
        let (from, data) = host.upload_buffer(crate::hostmem::Pool::Upload, bytes.len() as u64).unwrap();
        // SAFETY: a mapped buffer of so many bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len()) };
        let back = |_: usize| host.read_back_buffer(crate::hostmem::Pool::ReadBack, LEN as u64).unwrap();
        let to: [ID3D12Resource; 2] = std::array::from_fn(back);
        // The pieces crossed, and a copy that went straight between them.
        let places = [
            Some(Place { from: from.clone(), at: LEN as u64, to: to[0].clone(), len: LEN as u64 }),
            None,
            Some(Place { from: from.clone(), at: 0, to: to[1].clone(), len: LEN as u64 }),
        ];
        // SAFETY: plain creations; what is sent is kept to the end of the
        // test, which waits for it.
        unsafe {
            let gate: ID3D12Fence = host.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            let (_lease, list) = crate::allocators::create(crate::allocators::COPY, &host.device).unwrap();
            let value = second.send(&places, &list, &gate, 1).unwrap();
            std::thread::sleep(Duration::from_millis(50));
            assert_eq!(second.fence.GetCompletedValue(), 0, "it ran before the submission");
            assert_eq!(second.in_air(), Some(value));
            gate.Signal(1).unwrap();
            second.fence.SetEventOnCompletion(value, Default::default()).unwrap();
            assert_eq!(second.in_air(), None);
            for (buffer, want) in to.iter().zip([&bytes[LEN..], &bytes[..LEN]]) {
                let mut data = std::ptr::null_mut();
                buffer.Map(0, None, Some(&mut data)).unwrap();
                assert!(std::slice::from_raw_parts(data.cast::<u8>(), LEN) == want, "other bytes than were sent");
                buffer.Unmap(0, None);
            }
        }
    }
}
