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

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE, ID3D12CommandList,
    ID3D12CommandQueue, ID3D12Device, ID3D12Fence,
};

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
}

// SAFETY: a queue and fences, which are free-threaded, and plain values
// under a lock.
unsafe impl Send for PresentQueue {}
// SAFETY: as above.
unsafe impl Sync for PresentQueue {}

static QUEUE: OnceLock<Option<PresentQueue>> = OnceLock::new();

/// Whether the swap chain in use was made on [`QUEUE`].
static IN_USE: AtomicBool = AtomicBool::new(false);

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
                    Ok(PresentQueue {
                        queue,
                        after: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                        graphics: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                        sent: Mutex::new([0; 2]),
                    })
                })()
            };
            made.map_err(|e| tracing::warn!(error = %e, "present queue: not made; the swap chain presents on the graphics queue"))
                .ok()
        })
        .as_ref()
}

/// Said where the swap chain is made: whether on [`make`]'s queue.
pub(crate) fn set_in_use(on: bool) {
    IN_USE.store(on, Relaxed);
}

/// The queue the swap chain presents on, where it is ours.
pub(crate) fn in_use() -> Option<&'static PresentQueue> {
    if IN_USE.load(Relaxed) { QUEUE.get().and_then(Option::as_ref) } else { None }
}

/// Before the swap chain's buffers are made again or it goes: everything
/// sent to the queue has run (bounded: a removed device never signals).
pub(crate) fn idle_if_in_use() {
    if let Some(q) = in_use() {
        q.idle();
    }
}

impl PresentQueue {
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
