//! `LARP_FEED_SCATTER=1` (off unless asked for, read once): the fed graphics
//! heap's small copies of a graphics submission are laid by one compute pass
//! of ours, at the head of that submission on the graphics queue, where the
//! submitting thread recorded a `CopyBufferRegion` for each on the copy queue
//! (about 15 thousand a frame at 12 thousand draws, 3.5 ms of that thread).
//!
//! The bytes are the ones already taken from the title and lying in upload
//! memory (`crate::heapfeed::Queued`): no title memory is read here, no gap
//! is filled. [`plan`] works out what the send's copies leave, laid in their
//! order, as pieces that share no byte; the kernel gets those of whole dwords
//! and at most [`span_most`] bytes as packets of 16 bytes; the others stay
//! copies of the copy queue, beside the pass: they share no byte with it.
//!
//! [`order`] says who waits for whom; [`Host::scatter_send`] says why that is
//! enough. A send whose order cannot be shown, or that is not worth a pass,
//! goes whole the way it went before ([`Old`]); nothing of it was sent by
//! then.
//!
//! The upload memory a pass reads (the bytes, and the packets, which lie in
//! arenas of our own) is taken by the submission's number, so it is not cut
//! again before that submission has finished (`crate::staging`); the pass is
//! ahead of the submission's lists on the same queue, so it has run by then.
//!
//! Not with `LARP_HEAP_DIRECT` (no copies), `LARP_INLINE_COPY_KB` (its copies
//! are on the graphics queue already) or without the copy batching
//! (`LARP_OPT_COPY_BATCH=0`). `LARP_FEED_AHEAD_RECORD` gives way: it does away
//! with the same recording. With `LARP_FEED_AHEAD` it goes well: that packs
//! the bytes, this lays them.
//!
//! The idea of one pass for a frame's small copies was seen measured in
//! PengVIn (GPL-3.0, patch `2f54413d`); the exact design is Codex's
//! (`CODEX-SCATTER-FEED-15MS-2026-12-22`). The code is ours.

use std::sync::atomic::AtomicU64;

use super::*;
use crate::heapfeed::Queued;
use crate::staging::{Made, Piece, Staging};
use order::Order;
use plan::{DISPATCH_MOST, Packet, Plan, Span};

mod order;
mod plan;

/// The pass: a group lays one packet (byte offsets of its bytes and of where
/// they go, and dwords). Written with structured buffers of dwords, which
/// both compilers `D3DCompile` may be take (`crate::indirect`). Bytes that lie
/// off a dword are shifted into place: the two dwords read hold only bytes
/// around them, no other packet's destination is touched, and a store is
/// always a whole dword of the packet's own.
const KERNEL: &str = r#"
StructuredBuffer<uint> bytes : register(t0);
StructuredBuffer<uint4> packets : register(t1);
RWStructuredBuffer<uint> heap : register(u0);
[numthreads(32, 1, 1)]
void main(uint3 group : SV_GroupID, uint lane : SV_GroupIndex) {
    uint4 p = packets[group.x];
    uint from = p.x >> 2;
    uint to = p.y >> 2;
    uint shift = (p.x & 3u) * 8u;
    [loop]
    for (uint word = lane; word < p.z; word += 32u) {
        uint value = bytes[from + word];
        if (shift != 0u) {
            value = (value >> shift) | (bytes[from + word + 1u] << (32u - shift));
        }
        heap[to + word] = value;
    }
}
"#;

/// The longest piece given to the kernel ([`span_most`]). To record a copy
/// takes the submitting thread some 0.23 microseconds whatever its bytes; the
/// pass reads them over the bus in the graphics queue's time, about as long
/// for 8 KiB. Longer pieces are better off on the copy queue, beside the lists.
const SPAN_MOST: u64 = 4 << 10;
/// The fewest pieces worth a pass and its barrier ([`pieces_least`]).
const PIECES_LEAST: u64 = 64;

/// Why a send went the way it went before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
enum Old {
    /// It is the compute queue's: its copies go ahead of its own lists on the
    /// copy queue, which the graphics queue would have to be joined to.
    Compute = 0,
    /// Another copy of the send goes into the fed heap's buffer: which of the
    /// two is the later is not known here.
    Shared = 1,
    /// Too few pieces for the kernel.
    Few = 2,
    /// A copy past its buffers, or past what the plan counts.
    Bounds = 3,
    /// The host gave no pass, no memory for the packets or no list.
    Host = 4,
}
const OLDS: usize = 5;

/// Since the last frame line. Sends laid here, copies they held, pieces and
/// bytes the kernel laid, packets, dispatches; pieces and bytes left to the
/// copy queue for their length and for a dword cut; nanoseconds planning, and
/// writing the packets and the list; waits put on the copy queue and on the
/// compute queue.
const SENDS: usize = 0;
const COPIES: usize = 1;
const LAID: usize = 2;
const LAID_BYTES: usize = 3;
const PACKETS: usize = 4;
const DISPATCHES: usize = 5;
const LONG: usize = 6;
const LONG_BYTES: usize = 7;
const LOOSE: usize = 8;
const LOOSE_BYTES: usize = 9;
const PLAN_NS: usize = 10;
const RECORD_NS: usize = 11;
const COPIES_WAITED: usize = 12;
const COMPUTE_WAITED: usize = 13;
/// Copies into other buffers, and their bytes, sent behind a wait of the copy
/// queue's with those it was for: the queue holds them too.
const HELD: usize = 14;
const HELD_BYTES: usize = 15;
static COUNTS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
/// Since the last frame line: sends that went the old way, by [`Old`], and
/// the copies in them.
static OLD: [[AtomicU64; 2]; OLDS] = [const { [const { AtomicU64::new(0) }; 2] }; OLDS];

fn count(at: usize, n: u64) {
    COUNTS[at].fetch_add(n, Ordering::Relaxed);
}

/// What a test has the host refuse a send's pass, to see it go the old way
/// ([`Old::Host`]); nothing outside the tests.
static REFUSED: AtomicU64 = AtomicU64::new(0);
const REFUSED_PASS: u64 = 1;
const REFUSED_MEMORY: u64 = 2;
const REFUSED_LIST: u64 = 3;
const REFUSED_CLOSE: u64 = 4;

/// What `given` gives, unless a test has `what` refused.
fn unless<T>(what: u64, given: impl FnOnce() -> Option<T>) -> Option<T> {
    if cfg!(test) && REFUSED.load(Ordering::Relaxed) == what { None } else { given() }
}

/// Whether the switch is asked for and nothing holds it off (module's
/// comment): the feed's recording ahead gives way to it.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let asked = crate::alternate::wanted(crate::alternate::Switch::FeedScatter, larp_core::switch::on("LARP_FEED_SCATTER"));
        let on = asked
            && crate::perf_flags::opt_copy_batch()
            && !crate::perf_flags::heap_direct()
            && inline_copy_limit() == 0;
        if asked {
            tracing::info!(
                target: "larp_gpu::host",
                on,
                span_most = span_most(),
                pieces_least = pieces_least(),
                "the fed graphics heap: a graphics submission's small copies are laid by one pass on the graphics queue (LARP_FEED_SCATTER)"
            );
        }
        on
    })
}

/// [`on`], for a send now: a route may alternate it (`crate::alternate`).
/// What waits for a scatter does so on both sides.
fn now() -> bool {
    on() && crate::alternate::now(crate::alternate::Switch::FeedScatter)
}

/// `LARP_FEED_SCATTER_SPAN` (bytes, read once) or [`SPAN_MOST`].
fn span_most() -> u64 {
    static MOST: OnceLock<u64> = OnceLock::new();
    *MOST.get_or_init(|| number(std::env::var("LARP_FEED_SCATTER_SPAN").ok().as_deref(), SPAN_MOST))
}

/// `LARP_FEED_SCATTER_LEAST` (pieces, read once) or [`PIECES_LEAST`].
fn pieces_least() -> u64 {
    static LEAST: OnceLock<u64> = OnceLock::new();
    *LEAST.get_or_init(|| number(std::env::var("LARP_FEED_SCATTER_LEAST").ok().as_deref(), PIECES_LEAST).max(1))
}

/// What a variable says; `else_` where it says no number.
fn number(said: Option<&str>, else_: u64) -> u64 {
    said.and_then(|v| v.trim().parse().ok()).unwrap_or(else_)
}

/// The pass on the host.
struct Pass {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
}

impl Pass {
    fn make(device: &ID3D12Device) -> windows::core::Result<Pass> {
        let _noted = crate::stall::own_pipeline();
        let root = root_signature_from_params(
            device,
            &[
                root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
                root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
                root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            ],
        )?;
        let code = compile(KERNEL, windows::core::s!("main"), windows::core::s!("cs_5_1"))?;
        // SAFETY: the code and the root signature live through the call.
        let pipeline = unsafe {
            device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            })?
        };
        Ok(Pass { root, pipeline })
    }

    /// Records `plan` on `list`: `sources` are the addresses of the upload
    /// buffers by their ordinals, `packets` where [`write_packets`] laid the
    /// packets and `to` the card buffer. No barrier. The dispatches.
    ///
    /// # Safety
    /// The buffers live until the list has run, and hold what the plan reads
    /// and writes.
    unsafe fn record(&self, list: &ID3D12GraphicsCommandList, plan: &Plan, sources: &[u64], packets: u64, to: u64) -> u64 {
        let mut dispatches = 0;
        let mut at = packets;
        // SAFETY: the caller's.
        unsafe {
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            for group in plan.groups() {
                list.SetComputeRootShaderResourceView(0, sources[group.source as usize] + group.src_window);
                list.SetComputeRootUnorderedAccessView(2, to + group.dst_window);
                for part in group.packets.chunks(DISPATCH_MOST) {
                    list.SetComputeRootShaderResourceView(1, at);
                    list.Dispatch(part.len() as u32, 1, 1);
                    at += size_of_val(part) as u64;
                    dispatches += 1;
                }
            }
        }
        dispatches
    }
}

/// Lays the plan's packets one group behind the other from `into` on.
///
/// # Safety
/// `into` has room for [`Plan::packets`] packets.
unsafe fn write_packets(plan: &Plan, into: *mut u8) {
    let mut into = into.cast::<Packet>();
    for group in plan.groups() {
        // SAFETY: the caller's; the groups' packets are the plan's.
        unsafe {
            std::ptr::copy_nonoverlapping(group.packets.as_ptr(), into, group.packets.len());
            into = into.add(group.packets.len());
        }
    }
}

/// An upload buffer the copies of a send read.
struct Source {
    /// Its address as an object, and the first copy that reads it.
    raw: usize,
    first: usize,
    gpu: u64,
    bytes: u64,
}

/// What the sends keep between them, used under the submission lock.
struct State {
    order: Order,
    plan: Plan,
    copies: Vec<Span>,
    sources: Vec<Source>,
    /// The packets' upload memory.
    staging: Staging,
}

static STATE: Mutex<State> = Mutex::new(State {
    order: Order::new(),
    plan: Plan::new(),
    copies: Vec::new(),
    sources: Vec::new(),
    staging: Staging::new("packets of the fed graphics heap's scatter", |_, _| {}),
});

/// The fence behind each scatter on the graphics queue, once one was made.
static FENCE: OnceLock<ID3D12Fence> = OnceLock::new();

/// A send's scatter, recorded and closed, and what the copy queue still has
/// to copy of it, by the place of the copy whose buffer it reads.
pub(super) struct Ready {
    small: Small,
    to: usize,
    native: Vec<Span>,
    bytes: u64,
}

impl Ready {
    /// The copies left to the copy queue, out of `queued`, the send's.
    pub(super) fn native<'a>(&self, queued: &'a [Queued], to: &'a ID3D12Resource) -> impl Iterator<Item = CopyRef<'a>> {
        self.native.iter().map(move |s| CopyRef {
            class: CopyClass::Heap,
            to,
            // (`source` is that copy's place here, no ordinal any more.)
            from: &queued[s.source as usize].buffer,
            offset: s.src,
            at: s.dst,
            len: s.len,
        })
    }

    /// The bytes the pass lays.
    pub(super) fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// `copies` as spans by the ordinal of the upload buffer each reads, and the
/// buffers with the first copy of each. (A send's copies read few, one after
/// the other.)
fn told<'a>(copies: impl Iterator<Item = (usize, u64, u64, u64)> + 'a, spans: &mut Vec<Span>, sources: &mut Vec<Source>) {
    spans.clear();
    sources.clear();
    let mut last = 0;
    for (i, (raw, src, dst, len)) in copies.enumerate() {
        if sources.get(last).is_none_or(|s: &Source| s.raw != raw) {
            last = sources.iter().position(|s| s.raw == raw).unwrap_or_else(|| {
                sources.push(Source { raw, first: i, gpu: 0, bytes: 0 });
                sources.len() - 1
            });
        }
        spans.push(Span { source: last as u32, src, dst, len });
    }
}

/// Whether every copy lies in its buffers, which hold `sources[..].bytes` and
/// `to` bytes: a shader's store past a buffer is not refused as a copy's is.
fn inside(copies: &[Span], sources: &[Source], to: u64) -> bool {
    copies.iter().all(|c| {
        let ends = |at: u64, most: u64| at.checked_add(c.len).is_some_and(|end| end <= most);
        ends(c.src, sources[c.source as usize].bytes) && ends(c.dst, to)
    })
}

/// The plan of the send's copies if a pass is worth it: they lie in their
/// buffers, and there are [`pieces_least`] pieces for it at least.
fn planned(plan: &mut Plan, copies: &[Span], sources: &[Source], to: u64, most: u64, least: u64) -> Result<(), Old> {
    if !inside(copies, sources, to) || !plan.make(copies, most) {
        return Err(Old::Bounds);
    }
    if plan.laid[0] < least { Err(Old::Few) } else { Ok(()) }
}

/// Whether a send may be laid here at all: `graphics`, it is the graphics
/// queue's; `apart`, no other copy of it goes into the fed heap's buffer.
fn allowed(graphics: bool, apart: bool) -> Result<(), Old> {
    match (graphics, apart) {
        (false, _) => Err(Old::Compute),
        (_, false) => Err(Old::Shared),
        _ => Ok(()),
    }
}

impl Host {
    /// Under the submission lock, before anything of submission `number`'s
    /// send has gone: the pass that lays the fed heap's copies `queued` into
    /// `to`, recorded and closed, and the copies it leaves. `None`: the send
    /// goes the old way, whole, and why is counted ([`Old`]). `graphics`: the
    /// submission is the graphics queue's. `apart`: no other copy of the send
    /// goes into `to` (asked only if it matters).
    pub(super) fn scatter_ready(
        &self,
        number: u64,
        to: &ID3D12Resource,
        queued: &[Queued],
        graphics: bool,
        apart: impl FnOnce() -> bool,
    ) -> Option<Ready> {
        if queued.is_empty() || !now() {
            return None;
        }
        self.scatter_asked(number, to, queued, graphics, apart)
    }

    /// [`Host::scatter_ready`] with the switch on.
    fn scatter_asked(
        &self,
        number: u64,
        to: &ID3D12Resource,
        queued: &[Queued],
        graphics: bool,
        apart: impl FnOnce() -> bool,
    ) -> Option<Ready> {
        let ready = allowed(graphics, !graphics || apart()).and_then(|()| self.scatter_record(number, to, queued));
        match ready {
            Ok(ready) => Some(ready),
            Err(why) => {
                OLD[why as usize][0].fetch_add(1, Ordering::Relaxed);
                OLD[why as usize][1].fetch_add(queued.len() as u64, Ordering::Relaxed);
                None
            }
        }
    }

    fn scatter_record(&self, number: u64, to: &ID3D12Resource, queued: &[Queued]) -> Result<Ready, Old> {
        let (Some(pass), Some(_)) = (unless(REFUSED_PASS, || self.scatter_pass()), self.scatter_fence()) else {
            return Err(Old::Host);
        };
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let State { plan, copies, sources, staging, .. } = &mut *state;
        let started = std::time::Instant::now();
        {
            // (The place of `copy_runs`, which a scatter does without.)
            let _cs = crate::cpustages::scope(crate::cpustages::Stage::SRuns);
            told(queued.iter().map(|q| (q.buffer.as_raw() as usize, q.offset, q.at, q.len)), copies, sources);
            for source in sources.iter_mut() {
                let buffer = &queued[source.first].buffer;
                // SAFETY: plain queries of a live buffer.
                (source.gpu, source.bytes) = unsafe { (buffer.GetGPUVirtualAddress(), buffer.GetDesc().Width) };
            }
            // SAFETY: as above.
            let room = unsafe { to.GetDesc() }.Width;
            planned(plan, copies, sources, room, span_most(), pieces_least())?;
        }
        count(PLAN_NS, started.elapsed().as_nanos() as u64);
        let started = std::time::Instant::now();
        let _cs = crate::cpustages::scope(crate::cpustages::Stage::SRecord);
        let bytes = (plan.packets() * size_of::<Packet>()) as u64;
        let packets = unless(REFUSED_MEMORY, || cut(staging, bytes, number)).ok_or(Old::Host)?;
        // SAFETY: the piece has room for the packets.
        unsafe { write_packets(plan, packets.data) };
        let (lease, list) = unless(REFUSED_LIST, || self.small_list()).ok_or(Old::Host)?;
        crate::cardzones::layer(&list, true, "layer: the fed heap's small copies laid by one pass");
        let addresses: Vec<u64> = sources.iter().map(|s| s.gpu).collect();
        // SAFETY: the list's last submission finished. The upload buffers live
        // until this submission has finished (the caller keeps them, `cut`
        // the packets'), the fed heap for the run; `inside` held.
        let (dispatches, closed) = unsafe {
            let packets = packets.buffer.GetGPUVirtualAddress() + packets.offset;
            let dispatches = pass.record(&list, plan, &addresses, packets, to.GetGPUVirtualAddress());
            crate::barriers::scatter_to_all(&list);
            crate::cardzones::layer_close(&list);
            let closed = list.Close();
            (dispatches, unless(REFUSED_CLOSE, || Some(closed)).unwrap_or_else(|| Err(windows::core::Error::empty())))
        };
        if packets.arena.is_none() {
            retire_submitted(packets.buffer);
        }
        if let Err(e) = closed {
            tracing::warn!(target: "larp_gpu::host", error = %e, "the fed graphics heap: a scatter's list did not close; the send records its copies (LARP_FEED_SCATTER)");
            keep_small(0, (lease, list), Vec::new());
            return Err(Old::Host);
        }
        count(RECORD_NS, started.elapsed().as_nanos() as u64);
        count(SENDS, 1);
        count(COPIES, queued.len() as u64);
        count(LAID, plan.laid[0]);
        count(LAID_BYTES, plan.laid[1]);
        count(PACKETS, plan.packets() as u64);
        count(DISPATCHES, dispatches);
        count(LONG, plan.long[0]);
        count(LONG_BYTES, plan.long[1]);
        count(LOOSE, plan.loose[0]);
        count(LOOSE_BYTES, plan.loose[1]);
        let mut native = std::mem::take(&mut plan.native);
        for span in &mut native {
            span.source = sources[span.source as usize].first as u32;
        }
        Ok(Ready { small: (lease, list), to: to.as_raw() as usize, native, bytes: plan.laid[1] })
    }

    /// Under the submission lock: `copies`, submission `number`'s, go to the
    /// copy queue, and the send's pass to the graphics queue where it has one:
    /// behind every copy sent before this send, and beside this send's own,
    /// which share no byte with it. The one place that keeps the two in order
    /// ([`Host::scatter_send`] says why it is enough); run on three queues by
    /// the tests (`tests::queues`).
    pub(super) fn copies_and_scatter(&self, number: u64, copies: &[CopyRef<'_>], ready: Option<Ready>) {
        if ready.is_some() {
            self.behind_copies(crate::queues::GRAPHICS);
        }
        self.copy_send_refs(number, copies);
        if let Some(ready) = ready {
            self.scatter_send(number, ready);
        }
    }

    /// Under the submission lock: the pass of [`Host::scatter_ready`] goes to
    /// the graphics queue, behind the copies it left (`ready.native`), which
    /// the caller sent to the copy queue, and ahead of everything the caller
    /// sends the graphics queue for submission `number` from here on.
    ///
    /// Why every list reads the bytes it read before:
    /// - **The submission's own lists** are behind the pass on the same queue,
    ///   and its barrier makes the pass' stores visible to every read; the
    ///   copies left are waited for as before ([`Host::behind_copies`]).
    /// - **Older copies of the same bytes** land first: those of the copy
    ///   queue because the caller put the graphics queue behind it before it
    ///   sent this send's; those of an earlier pass by that pass' barrier.
    /// - **Later copies of the same bytes** land last: a later pass is behind
    ///   this one's barrier; a copy of the copy queue waits for the fence
    ///   signalled here where it may touch the same bytes
    ///   ([`Host::copies_behind_scatter`]).
    /// - **Later lists of the compute queue** wait for that fence
    ///   ([`Host::behind_copies`]), as they wait for the copy queue.
    /// - **Lists sent before** may still run while the pass stores, on either
    ///   queue, as they may while the copy queue copies: the title does not
    ///   write what a list it has sent still reads. So there is no barrier
    ///   ahead of the pass. What shaders write is no copy's place either (the
    ///   feed leaves the card's own ranges out), and the pass stores only
    ///   whole dwords of announced bytes.
    /// - **No two queues wait for each other**: every wait is for a signal
    ///   already on its queue, all under the submission lock.
    fn scatter_send(&self, number: u64, ready: Ready) {
        let Ready { small: (lease, list), to, native, .. } = ready;
        let _zone = larp_tracy::zone!("scatter_send");
        let Some(fence) = self.scatter_fence() else {
            fail(format_args!("the fed heap's scatter has no fence"));
        };
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let State { order, plan, .. } = &mut *state;
        let ranges = plan.groups().iter().flat_map(|g| {
            g.packets.iter().map(|p| (g.dst_window + u64::from(p.dst), 4 * u64::from(p.words)))
        });
        let value = order.scattered(to, ranges);
        plan.native = native;
        // SAFETY: a closed list of ours, sent once; our queue and fence.
        let sent = unsafe {
            crate::submitzones::host(|| -> windows::core::Result<()> {
                let _cs = crate::cpustages::scope(crate::cpustages::Stage::SExecute);
                let queue = &self.queues[crate::queues::GRAPHICS];
                crate::submitzones::queue_call!(Execute, queue.ExecuteCommandLists(&[Some(list.cast()?)]));
                crate::submitzones::queue_call!(Signal, queue.Signal(fence, value))
            })
        };
        if let Err(e) = sent {
            fail(format_args!("the fed heap's scatter could not be sent ({e})"));
        }
        keep_small(number, (lease, list), Vec::new());
        self.card_sent(crate::queues::GRAPHICS);
    }

    /// Before `copies` go to the copy queue: it waits for the last scatter
    /// that wrote where one of them goes ([`order`]). All of them wait, those
    /// into other buffers too, which need not: they are counted ([`HELD`]).
    /// (Sent ahead of the wait, on a list of their own, they would be done by
    /// the time it ends. That is a list and a call more of the submitting
    /// thread's each time: worth it only if the counts say many bytes wait.)
    pub(super) fn copies_behind_scatter(&self, copies: &[CopyRef<'_>]) {
        let Some(fence) = FENCE.get() else { return };
        let (value, into) = {
            let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let value = state.order.copies_wait(copies.iter().map(|c| (c.to.as_raw() as usize, c.at, c.len)));
            (value, state.order.buffer())
        };
        if let Some(value) = value {
            // SAFETY: our queue and fence.
            let waited = || unsafe { crate::submitzones::queue_call!(Wait, self.copy_queue.Wait(fence, value)) };
            if behind_scatter(fence, value, COPIES_WAITED, waited) {
                for other in copies.iter().filter(|c| c.to.as_raw() as usize != into) {
                    count(HELD, 1);
                    count(HELD_BYTES, other.len);
                }
            }
        }
    }

    /// Before lists go to the compute queue: it waits for the last scatter.
    pub(super) fn compute_behind_scatter(&self) {
        let Some(fence) = FENCE.get() else { return };
        let value = STATE.lock().unwrap_or_else(|e| e.into_inner()).order.compute_waits();
        if let Some(value) = value {
            let queue = &self.queues[crate::queues::COMPUTE];
            // SAFETY: our queue and fence.
            let waited = || unsafe { crate::submitzones::queue_call!(Wait, queue.Wait(fence, value)) };
            if behind_scatter(fence, value, COMPUTE_WAITED, waited) {
                crate::cardzones::behind(crate::queues::COMPUTE, crate::cardzones::WAIT_COPY);
            }
        }
    }

    /// As the host is made: the pass, where the switch may ask for one, so
    /// that no send of the title's waits for its program to be compiled.
    pub(super) fn scatter_made_ahead(&self) {
        if on() {
            let started = std::time::Instant::now();
            let made = self.scatter_pass().is_some();
            tracing::info!(
                target: "larp_gpu::host",
                made,
                ms = started.elapsed().as_millis() as u64,
                "the fed graphics heap: the scatter's pass made ahead of the first send (LARP_FEED_SCATTER)"
            );
        }
    }

    /// The pass, made at the first ask; `None` where the host does not take
    /// it (said once).
    fn scatter_pass(&self) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| {
            Pass::make(&self.device)
                .inspect_err(|e| {
                    tracing::warn!(target: "larp_gpu::host", error = %e, "the fed graphics heap: no scatter pass; every send records its copies (LARP_FEED_SCATTER)");
                })
                .ok()
        })
        .as_ref()
    }

    fn scatter_fence(&self) -> Option<&'static ID3D12Fence> {
        if FENCE.get().is_none() {
            // SAFETY: a plain fence on our device.
            let fence = unsafe { self.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
            let _ = FENCE.set(fence);
        }
        FENCE.get()
    }
}

/// Puts a queue behind `value` of the scatters' fence by `wait`, unless the
/// fence has reached it. Whether it was put there.
fn behind_scatter(fence: &ID3D12Fence, value: u64, counted: usize, wait: impl FnOnce() -> windows::core::Result<()>) -> bool {
    // SAFETY: a plain query.
    if unsafe { fence.GetCompletedValue() } >= value {
        return false;
    }
    if let Err(e) = wait() {
        fail(format_args!("a queue could not be told to wait for the fed heap's scatter ({e})"));
    }
    count(counted, 1);
    true
}

/// Upload memory for `bytes` of packets, taken by submission `number`. (Only
/// the submitting thread uses `staging`: what it lacks is made under the lock.)
fn cut(staging: &mut Staging, bytes: u64, number: u64) -> Option<Piece> {
    let mut made: Option<Made> = None;
    loop {
        match staging.cut_from(bytes, &mut made) {
            Ok(piece) => {
                staging.taken(piece.arena, number);
                return Some(piece);
            }
            Err(want) => made = Some(want.make()?),
        }
    }
}

/// The line of the scatters, with each frame line.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let c = COUNTS.each_ref().map(|c| c.swap(0, Ordering::Relaxed));
    let o = OLD.each_ref().map(|by| by.each_ref().map(|c| c.swap(0, Ordering::Relaxed)));
    let n = |i: usize| c[i] as f64 / frames;
    let kb = |i: usize| c[i] as f64 / 1e3 / frames;
    let us = |i: usize| c[i] as f64 / 1e3 / frames;
    let old = |why: Old| format!("{:.1} of {:.0}", o[why as usize][0] as f64 / frames, o[why as usize][1] as f64 / frames);
    tracing::info!(
        target: "larp_gpu::host",
        "the fed heap's scatter per frame (LARP_FEED_SCATTER): {:.1} sends of {:.0} copies: the pass laid {:.0} pieces ({:.1} KB) \
         as {:.0} packets in {:.1} dispatches; left to the copy queue {:.0} long ones ({:.1} KB) and {:.0} off a dword ({:.1} KB); \
         planned in {:.1} microseconds, packets and list in {:.1}; waits for a scatter put on the copy queue {:.1} (with \
         {:.0} copies into other buffers held behind them, {:.1} KB), on the compute queue {:.1}; sends the old way, of \
         copies: the compute queue's {}, bytes shared with other copies {}, too few {}, out of bounds {}, no pass, memory or list {}",
        n(SENDS),
        n(COPIES),
        n(LAID),
        kb(LAID_BYTES),
        n(PACKETS),
        n(DISPATCHES),
        n(LONG),
        kb(LONG_BYTES),
        n(LOOSE),
        kb(LOOSE_BYTES),
        us(PLAN_NS),
        us(RECORD_NS),
        n(COPIES_WAITED),
        n(HELD),
        kb(HELD_BYTES),
        n(COMPUTE_WAITED),
        old(Old::Compute),
        old(Old::Shared),
        old(Old::Few),
        old(Old::Bounds),
        old(Old::Host),
    );
}

#[cfg(test)]
mod tests;
