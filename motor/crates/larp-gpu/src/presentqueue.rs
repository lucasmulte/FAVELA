//! FAVELA (10/12): the swap chain on a direct queue of its own
//! (`LARP_FG_PRESENT_QUEUE=1`; off unless set, read once).
//!
//! With the swap chain made on the host's graphics queue, every present of
//! ours (frame generation: one per picture shown, three a title frame at 3x,
//! from the pacer's thread) and the lists that put our pictures into the
//! swap chain's buffers go to the queue the title's submissions go to, from
//! another thread. Made on this queue instead, the swap chain and frame
//! generation's lists that show pictures (`crate::dlssfg`) leave the graphics
//! queue to the title: what they read is waited for on the card, by fences,
//! not by the order of one queue.
//!
//! The same pictures are shown at the same times:
//!
//! - a list of ours that shows a picture runs here behind the graphics
//!   queue's list that made it (its fence's value, [`PresentQueue::run`]);
//! - the graphics queue writes nothing this queue still reads or presents:
//!   frame generation's next list waits on the card for what was shown
//!   before it, and the present's own copy into a buffer (frame
//!   generation off, or a frame presented as it is) for every present before
//!   it ([`PresentQueue::graphics_behind`]);
//! - that copy is presented here behind it ([`PresentQueue::behind_graphics`]).
//!
//! Not with Streamline's frame generation, whose swap chain is its proxy on
//! its own queue.
//!
//! FAVELA (19/12): that one has its own form of it, `LARP_SL_PRESENT_QUEUE=1`
//! (off unless set, read once). DLSS-G on D3D12 holds the queue the swap
//! chain presents on until its frames are generated
//! (`DLSSGQueueParallelismMode::eBlockPresentingClientQueue`, the only mode
//! it has there). On the title's graphics queue that is the next frame's
//! work standing behind the present: 2.3 ms a frame at 2x and 3.7 at 3x
//! (the owner's D1 log, "after layer: the present's copy"). Presented from
//! a queue of its own, only that queue is held, and the next frame's lists
//! begin. The order on the card is kept:
//!
//! - the present's copy goes into a picture of ours ([`PresentQueue::stage`]),
//!   and this queue, behind the graphics queue, copies it into the swap
//!   chain's buffer ([`PresentQueue::carry`]) and presents: no list of the
//!   graphics queue names a buffer of the swap chain (written from another
//!   queue than its own, the device was lost: A2 of 13/12);
//! - the graphics queue's next present's copy is behind every present so far
//!   ([`PresentQueue::graphics_behind`]), and so is all that is sent after
//!   it: neither the pictures, taken in turn, nor the depth and motion
//!   vectors DLSS-G was given (kept for more presents than that,
//!   `crate::slfg`) are written while it may still read them.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE,
    D3D12_HEAP_PROPERTIES, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT,
    ID3D12CommandAllocator, ID3D12CommandList, ID3D12CommandQueue, ID3D12Device, ID3D12Fence,
    ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::core::Interface;

/// The queue the swap chain presents on, and its fences.
pub(crate) struct PresentQueue {
    pub(crate) queue: ID3D12CommandQueue,
    /// Signalled on `queue` after each present made on it.
    after: ID3D12Fence,
    /// Signalled on the graphics queue, for `queue` to wait for.
    graphics: ID3D12Fence,
    /// The values last signalled on `after` and on `graphics`; held across
    /// each wait and signal, so that the values follow the queues' order.
    sent: Mutex<[u64; 2]>,
    /// With Streamline: the pictures between the graphics queue's list and
    /// the swap chain's buffer ([`PresentQueue::stage`]).
    stages: Mutex<Stages>,
}

/// Pictures taken in turn: one being written, one being presented, one over.
const STAGES: usize = 3;

#[derive(Default)]
struct Stages {
    slots: Vec<Stage>,
    /// The slot of the present under way.
    at: usize,
}

struct Stage {
    /// At rest in `D3D12_RESOURCE_STATE_PRESENT` (common), as a back buffer.
    picture: ID3D12Resource,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    /// The value of [`PresentQueue::after`] behind the list's last run.
    done: u64,
}

// SAFETY: a queue and fences, which are free-threaded, and plain values
// under a lock.
unsafe impl Send for PresentQueue {}
// SAFETY: as above.
unsafe impl Sync for PresentQueue {}

static QUEUE: OnceLock<Option<PresentQueue>> = OnceLock::new();

/// FAVELA: the one Streamline's swap chain presents on: the native queue
/// behind a queue of its device proxy (`crate::slfg::present_queue`).
static STREAMLINE: OnceLock<Option<PresentQueue>> = OnceLock::new();

/// The queue the swap chain in use was made on: none of these, [`QUEUE`] or
/// [`STREAMLINE`].
static IN_USE: AtomicU8 = AtomicU8::new(NONE);
const NONE: u8 = 0;
const OURS: u8 = 1;
const STREAMLINES: u8 = 2;

/// Whether the swap chain is to be made on a queue of its own.
pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // FAVELA (13/12): not with frame generation's own queue
        // (`LARP_FG_COMPUTE`, which says so): its first picture's show waits
        // for that queue on the graphics queue.
        let on = std::env::var("LARP_FG_PRESENT_QUEUE").is_ok_and(|v| v.trim() == "1") && !crate::dlssfg::fg_compute_asked();
        if on {
            tracing::info!("present queue: the swap chain is made on a direct queue of its own (LARP_FG_PRESENT_QUEUE=1)");
        }
        on
    })
}

/// FAVELA (19/12): whether Streamline's swap chain is to present on a queue
/// of its own (`LARP_SL_PRESENT_QUEUE`; on since 21/12, `0` turns it off).
pub(crate) fn streamline_wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_SL_PRESENT_QUEUE").unwrap_or(true))
}

/// FAVELA (19/12): [`make`] of Streamline's: around `queue`, the native one
/// behind the proxy its swap chain is made on.
pub(crate) fn make_streamline(device: &ID3D12Device, queue: &ID3D12CommandQueue) -> Option<&'static PresentQueue> {
    STREAMLINE
        .get_or_init(|| {
            PresentQueue::around(device, queue.clone())
                .map_err(|e| tracing::warn!(target: "larp_gpu::host", error = %e, "LARP_SL_PRESENT_QUEUE=1: not made; Streamline's swap chain presents on the graphics queue"))
                .ok()
        })
        .as_ref()
}

/// The queue, made at the first ask; none if it could not be made.
pub(crate) fn make(device: &ID3D12Device) -> Option<&'static PresentQueue> {
    QUEUE
        .get_or_init(|| {
            // SAFETY: plain object creation.
            let made = unsafe {
                (|| -> windows::core::Result<PresentQueue> {
                    let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                        Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                        ..Default::default()
                    })?;
                    PresentQueue::around(device, queue)
                })()
            };
            made.map_err(|e| tracing::warn!(error = %e, "present queue: not made; the swap chain presents on the graphics queue"))
                .ok()
        })
        .as_ref()
}

/// Said where the swap chain is made: whether on [`make`]'s queue.
pub(crate) fn set_in_use(on: bool) {
    IN_USE.store(if on { OURS } else { NONE }, Relaxed);
}

/// FAVELA (19/12): said where Streamline's swap chain was made on
/// [`make_streamline`]'s queue.
pub(crate) fn set_streamline_in_use() {
    IN_USE.store(STREAMLINES, Relaxed);
    tracing::info!(
        target: "larp_gpu::host",
        "LARP_SL_PRESENT_QUEUE=1: Streamline's swap chain presents on a direct queue of its own, behind the graphics \
         queue by a fence; DLSS-G holds that queue, not the title's next frame"
    );
}

/// The queue the swap chain presents on, where it is ours.
pub(crate) fn in_use() -> Option<&'static PresentQueue> {
    let queue = match IN_USE.load(Relaxed) {
        OURS => &QUEUE,
        STREAMLINES => &STREAMLINE,
        _ => return None,
    };
    queue.get().and_then(Option::as_ref)
}

/// FAVELA (19/12): the same where it is Streamline's: the present's copy goes
/// into a picture of ours first ([`PresentQueue::stage`]).
pub(crate) fn staged() -> Option<&'static PresentQueue> {
    if IN_USE.load(Relaxed) == STREAMLINES { in_use() } else { None }
}

/// Before the swap chain's buffers are made again or it goes: everything
/// sent to the queue has run (bounded: a removed device never signals).
pub(crate) fn idle_if_in_use() {
    if let Some(q) = in_use() {
        q.idle();
    }
}

/// What a picture the present's copy is put into is made as: the swap
/// chain's buffer `back`, as a texture of ours the layer may draw into.
fn stage_desc(back: &D3D12_RESOURCE_DESC) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC { Alignment: 0, Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET, ..*back }
}

impl PresentQueue {
    /// Around a direct queue: its fences, nothing sent yet.
    fn around(device: &ID3D12Device, queue: ID3D12CommandQueue) -> windows::core::Result<Self> {
        // SAFETY: plain object creation.
        unsafe {
            Ok(PresentQueue {
                queue,
                after: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                graphics: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                sent: Mutex::new([0; 2]),
                stages: Mutex::new(Stages::default()),
            })
        }
    }

    /// FAVELA (19/12): the picture this present's copy is recorded into in
    /// place of `back`, the swap chain's buffer, and at rest in its state
    /// (`PRESENT`). Taken in turn; the caller's list is behind every present
    /// so far ([`Self::graphics_behind`]). One present at a time (the
    /// presenter's lock).
    pub(crate) fn stage(&self, device: &ID3D12Device, back: &ID3D12Resource) -> Option<ID3D12Resource> {
        let mut stages = self.stages.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a plain query of a live buffer.
        let wanted = stage_desc(&unsafe { back.GetDesc() });
        // SAFETY: as above.
        let same = stages.slots.first().is_some_and(|s| {
            let have = unsafe { s.picture.GetDesc() };
            (have.Width, have.Height, have.Format) == (wanted.Width, wanted.Height, wanted.Format)
        });
        if !same {
            if !stages.slots.is_empty() {
                // (Another size or format: the swap chain's buffers were made
                // again behind an idle queue; lists of the graphics queue that
                // wrote these may still run.)
                for old in std::mem::take(&mut stages.slots) {
                    crate::host::retire_submitted(old.picture.clone());
                }
            }
            let made = (0..STAGES).map(|_| Stage::make(device, &wanted)).collect::<windows::core::Result<Vec<_>>>();
            match made {
                Ok(slots) => stages.slots = slots,
                Err(e) => {
                    tracing::warn!(target: "larp_gpu::host", error = %e, "LARP_SL_PRESENT_QUEUE=1: no picture to present from");
                    return None;
                }
            }
            stages.at = 0;
        }
        stages.at = (stages.at + 1) % stages.slots.len();
        let slot = &stages.slots[stages.at];
        // Its list's memory is used again: three presents on, it has run but
        // where the queue stands far behind (bounded: a removed device).
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: our fence.
        while unsafe { self.after.GetCompletedValue() } < slot.done && Instant::now() < until {
            std::thread::sleep(Duration::from_micros(200));
        }
        Some(slot.picture.clone())
    }

    /// FAVELA (19/12): [`Self::stage`]'s picture into `back` on this queue,
    /// behind what it was told to wait for ([`Self::behind_graphics`]); a
    /// present and [`Self::presented`] follow.
    pub(crate) fn carry(&self, back: &ID3D12Resource) {
        use crate::host::transition;
        let sent = self.sent();
        let mut stages = self.stages.lock().unwrap_or_else(|e| e.into_inner());
        let at = stages.at;
        let Some(slot) = stages.slots.get_mut(at) else { return };
        // SAFETY: the slot's list has run ([`Self::stage`]); live resources
        // of one size and format, each in its state of rest.
        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                slot.allocator.Reset()?;
                slot.list.Reset(&slot.allocator, None)?;
                slot.list.ResourceBarrier(&[
                    transition(&slot.picture, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_SOURCE),
                    transition(back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST),
                ]);
                slot.list.CopyResource(back, &slot.picture);
                slot.list.ResourceBarrier(&[
                    transition(&slot.picture, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT),
                    transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT),
                ]);
                slot.list.Close()?;
                let list: ID3D12CommandList = slot.list.cast()?;
                crate::submitzones::queue_call!(Execute, self.queue.ExecuteCommandLists(&[Some(list)]));
                Ok(())
            })()
        };
        // What [`Self::presented`] signals next.
        slot.done = sent[0] + 1;
        if let Err(e) = ran {
            tracing::warn!(target: "larp_gpu::host", error = %e, "LARP_SL_PRESENT_QUEUE=1: a picture was not copied into the swap chain's buffer");
        }
    }

    fn sent(&self) -> std::sync::MutexGuard<'_, [u64; 2]> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `graphics` (the host's graphics queue) runs nothing sent to it from
    /// here on before everything presented on this queue so far, and what
    /// ran before those presents, has run.
    pub(crate) fn graphics_behind(&self, graphics: &ID3D12CommandQueue) {
        let sent = self.sent();
        if sent[0] != 0 {
            // SAFETY: a queue and a fence of ours, at a value signalled on
            // this queue.
            if let Err(e) = unsafe { crate::submitzones::queue_call!(Wait, graphics.Wait(&self.after, sent[0])) } {
                tracing::warn!(error = %e, "present queue: the graphics queue could not be told to wait for it");
            }
        }
    }

    /// This queue runs nothing sent to it from here on before everything
    /// sent to `graphics` so far has run.
    pub(crate) fn behind_graphics(&self, graphics: &ID3D12CommandQueue) {
        let mut sent = self.sent();
        sent[1] += 1;
        // SAFETY: our queues and fence.
        let ordered = unsafe { crate::submitzones::queue_call!(Signal, graphics.Signal(&self.graphics, sent[1])).and_then(|()| crate::submitzones::queue_call!(Wait, self.queue.Wait(&self.graphics, sent[1]))) };
        if let Err(e) = ordered {
            tracing::warn!(error = %e, "present queue: it could not be told to wait for the graphics queue");
        }
    }

    /// After a present on the swap chain made on this queue.
    pub(crate) fn presented(&self) {
        let mut sent = self.sent();
        sent[0] += 1;
        // SAFETY: our queue and fence.
        if let Err(e) = unsafe { crate::submitzones::queue_call!(Signal, self.queue.Signal(&self.after, sent[0])) } {
            tracing::warn!(error = %e, "present queue: no signal after a present");
        }
    }

    /// Runs `list`, closed, on this queue once `behind` (a fence signalled
    /// on another queue) has reached its value, and signals `fence` with
    /// `value` behind it.
    pub(crate) fn run(
        &self,
        list: &ID3D12CommandList,
        behind: Option<(&ID3D12Fence, u64)>,
        fence: &ID3D12Fence,
        value: u64,
    ) -> windows::core::Result<()> {
        let _sent = self.sent();
        // SAFETY: our queue, a closed list and fences whose values are
        // signalled on queues of ours.
        unsafe {
            if let Some((other, at)) = behind
                && at != 0
            {
                crate::submitzones::queue_call!(Wait, self.queue.Wait(other, at))?;
            }
            crate::submitzones::queue_call!(Execute, self.queue.ExecuteCommandLists(&[Some(list.clone())]));
            crate::submitzones::queue_call!(Signal, self.queue.Signal(fence, value))
        }
    }

    /// Waits until everything sent to this queue has run (at most 2 s).
    pub(crate) fn idle(&self) {
        let value = {
            let mut sent = self.sent();
            sent[0] += 1;
            // SAFETY: our queue and fence.
            if unsafe { crate::submitzones::queue_call!(Signal, self.queue.Signal(&self.after, sent[0])) }.is_err() {
                return;
            }
            sent[0]
        };
        let until = Instant::now() + Duration::from_secs(2);
        // SAFETY: our fence.
        while unsafe { self.after.GetCompletedValue() } < value && Instant::now() < until {
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

impl Stage {
    fn make(device: &ID3D12Device, desc: &D3D12_RESOURCE_DESC) -> windows::core::Result<Self> {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut picture: Option<ID3D12Resource> = None;
        // SAFETY: plain object creation; the list is made open, so closed.
        unsafe {
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, D3D12_RESOURCE_STATE_PRESENT, None, &mut picture)?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
            list.Close()?;
            Ok(Stage { picture: picture.ok_or(windows::Win32::Foundation::E_FAIL)?, allocator, list, done: 0 })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_SAMPLE_DESC};

    /// The picture is the buffer's size and format, and one the layer's
    /// panel and planes can be drawn into.
    #[test]
    fn a_stage_is_the_buffer_as_a_render_target() {
        let back = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Alignment: 65536,
            Width: 3840,
            Height: 2160,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R10G10B10A2_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
            ..Default::default()
        };
        let stage = stage_desc(&back);
        assert_eq!((stage.Width, stage.Height, stage.Format), (3840, 2160, DXGI_FORMAT_R10G10B10A2_UNORM));
        assert_eq!((stage.MipLevels, stage.DepthOrArraySize, stage.SampleDesc.Count), (1, 1, 1));
        assert_eq!(stage.Flags, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
    }

    /// Unset, no swap chain of Streamline's is said to be on a queue of its own.
    #[test]
    fn nothing_is_staged_unless_said() {
        assert!(staged().is_none());
        assert!(in_use().is_none());
    }
}
