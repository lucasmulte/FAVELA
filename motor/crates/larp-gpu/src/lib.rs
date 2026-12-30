//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

mod submitzones;
pub mod cpustages;
pub mod framewaits;
#[cfg(feature = "aftermath")]
mod aftermath;
mod allocators;
// FAVELA (22/12): switches alternated inside one opening, to measure them (`LARP_BENCH_ALTERNA`).
pub mod alternate;
mod amdgen;
mod intelgen;
mod cardpick;
mod cardcaps;
/// FAVELA (23/12): the lists' copies of constants on the card (`LARP_CARD_CONSTANTS_KEPT`).
mod cardconstants;
mod vendor_profile;
pub mod achievements;
pub mod photo;
pub mod preview;
pub mod ambient;
/// FAVELA (19/12): the camera's screen effects the player may leave out.
pub mod camera;
pub mod antilag;
/// FAVELA (14/12): the benchmark's per-frame recorder (`LARP_BENCH_ROUTE`, `larp_hle::bench`).
pub mod bench;
/// FAVELA (20/12): the benchmark's panel and its last screen, drawn over the game.
pub mod bench_panel;
mod aside;
mod askwhy;
mod texheap;
mod barriers;
mod byteviews;
mod pix;
mod made;
mod marks;
mod heaps;
mod sparse;
pub mod cardmem;
mod memtrail;
pub mod safestart;
pub mod speedset;
mod hostmem;
mod hairtables;
mod poolheap;
mod placedrt;
mod present;
mod driverwork;
mod dxcachewarm;
mod outputrate;
mod ownedslab;
pub mod heapfeed;
mod feedahead;
mod feedaside;
mod feedrepeats;
mod passrepeats;
mod uploadaside;
mod uploadcard;
mod twinhold;
/// What ends the host's render passes, counted.
#[cfg(feature = "diagnostics")]
mod passes;
pub mod pager;
/// The title's meshlets drawn in pieces of 32 (`LARP_MESHLET_CUT`).
mod meshcuts;
pub mod pieces;
/// Streamed mip levels on the card, under handles (in the title's memory's place).
pub mod mips;
mod bufobj;
/// The title's freed view slots, held back from its pool while lists in flight can name them.
pub mod slotfree;
/// Diagnostics: what each host descriptor shows, and those that show a destroyed object.
mod shows;
/// Diagnostics: the slots a material's texture-index table names, by what each names.
#[cfg(feature = "diagnostics")]
pub mod tableslots;
pub mod bvh;
pub mod dlss;
pub mod dlssfg;
/// FAVELA (13/12): the unofficial extras the launcher installs on request (DLSS INT8 Accelerator, MFG-Unlocker),
/// loaded before the host device on the cards they are for; from skuza-oss/vodka.
mod extras;
/// FAVELA (22/12), measuring only: what the one-time draws of a decorated skin read (`LARP_FACE_WATCH`).
mod facewatch;
pub mod rr;
/// FAVELA: DLSS 5's neural rendering: who asks for it and how it stands (the `dlss5` setting).
pub mod nr;
/// FAVELA: DLSS 5 on the finished frame; idle unless [`nr`] says it runs.
mod nr_final;
/// FAVELA (13/12): the title's cinema bars and the window's told to DLSS frame generation (`LARP_FG_BARS`).
mod bars;
/// FAVELA (10/12): the swap chain on a queue of its own (`LARP_FG_PRESENT_QUEUE=1`).
mod presentqueue;
/// FAVELA (23/12), measuring only: the way of the presented frames to the screen (`LARP_PRESENT_PATH`).
mod presentpath;
/// FAVELA: which DLSS models and presets the run takes (the launcher's DLSS manager).
mod ngxfiles;
pub mod ffx;
pub mod fsr;
mod fsrfg;
/// FAVELA (14/12): Intel XeSS Super Resolution, the third answer of `dlss`.
pub mod xess;
/// FAVELA (14/12): Intel XeSS Frame Generation and Xe Low Latency, a swap
/// chain proxy backend (`frame_generation_backend = xess`).
pub mod xefg;
pub mod capture;
pub mod console;
pub mod copyback;
#[cfg(feature = "diagnostics")]
mod constcheck;
#[cfg(feature = "diagnostics")]
pub mod passrec;
#[cfg(feature = "diagnostics")]
mod copystat;
mod cullfirst;
pub mod descriptor;
pub mod device;
mod draw;
mod perf_flags;
pub use perf_flags::opt_fence_wait;
/// FAVELA 22/12: the draw-only parts of a title list (`LARP_PREP_PARTS`) and their census
/// (`LARP_PREP_PARTS_CENSUS`).
mod prepparts;
pub mod dxgi;
pub mod fence;
pub mod frame;
/// FAVELA (19/12): the title's frame from its tick to its present (`LARP_FRAME_CHAIN`).
mod framechain;
/// FAVELA (22/12): whose a long frame is (`LARP_HITCH_LEDGER`).
mod hitch;
/// FAVELA (22/12): low threads hold the streaming locks at normal priority (`LARP_STREAM_LOCK_BOOST`).
pub mod lockboost;
mod finals;
pub mod cardzones;
mod fillclose;
mod formatviews;
/// FAVELA (23/12): our own code for programs of the global illumination (`LARP_GI_ULTRA_OWN`).
mod gi_own;
mod halves;
pub mod display_mode;
pub mod hdr;
pub(crate) mod hudless;
pub(crate) mod uilayer;
pub mod icon;
mod host;
mod indirect;
pub mod list;
#[cfg(feature = "diagnostics")]
mod loopreport;
pub mod menu;
pub mod object;
pub mod overlay;
pub mod pipeline;
mod primitive;
pub mod query;
pub mod queue;
mod queues;
/// FAVELA (23/12): the threads that record the title's lists on the performance cores (`LARP_RECORD_CORES`).
pub mod recordcores;
pub mod reflex;
mod reflexauto;
/// FAVELA (23/12): promoted views read both ways on the card (`LARP_READ_CHECK`), to find a fault.
mod readcheck;
/// FAVELA (30/12): the title's async compute beside the added threads and our own wait, one key.
pub mod parallelpair;
mod reflexlead;
mod reflexpace;
mod reflexroom;
/// FAVELA: NVIDIA Reflex 2 Frame Warp, experimental, off by default.
pub mod framewarp;
pub mod regions;
mod residency;
pub mod resource;
pub mod root;
pub mod rootsize;
mod rt;
mod sampler;
pub mod shader_cache;
pub mod shader_replace;
pub mod sharpen;
/// FAVELA: DLSS frame generation through NVIDIA Streamline, opt-in
/// (`frame_generation_backend = streamline`); ported from larpcity/larp.
pub mod slfg;
mod memory;
mod shadow;
mod safecopy;
mod staging;
#[cfg(feature = "diagnostics")]
mod nullviews;
#[cfg(feature = "diagnostics")]
mod skinstat;
pub mod signature;
pub mod texevents;
pub mod texjobs;
#[cfg(feature = "diagnostics")]
mod pickwatch;
#[cfg(feature = "diagnostics")]
mod texlevels;
mod texture;
mod titleviews;
pub mod planes;
pub mod prep;
pub mod prep_only;
pub mod splash;
mod stall;
pub use stall::write_dump;
pub mod streamed;
pub mod tablefill;
// FAVELA (23/12): what each thread does in a benchmark scene's last frames (`LARP_FRAME_TIMELINE`).
pub mod timeline;
mod vmcalls;
mod watch;
pub mod wcheap;
pub mod wcdemand;
#[cfg(feature = "diagnostics")]
mod writers;

pub use host::{HostCheck, adapter_memory_mb, check_host_device};
pub use display_mode::{DisplayFrom, DisplayMode, ask_display_mode, display_mode_status};
/// FAVELA: `LARP_UI_PLANE_4K` (`apps/larp` hooks): whether the title's 4K interface plane is on.
pub use hudless::ui_plane_4k;
pub use host::{alt_enter, on_close, on_every_report, on_failure, on_frame_thread, on_report};
pub use hostmem::title_wc_heap;
pub use rt::{RtMode, ask as ask_host_ray_tracing, asked as host_ray_tracing, mode as host_ray_tracing_mode};
pub use titleviews::title_memory_view;
/// For the runtime's changes of mapping (`larp-hle` xmem): `f`, a call
/// that maps (`unmap` false) or takes away (true) a view of title memory,
/// timed with our own memory-map calls in diagnostics builds.
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        larp_tracy::zone!("title memory: unmap a view")
    } else {
        larp_tracy::zone!("title memory: map a view")
    };
    vmcalls::timed(f, |_| if unmap { vmcalls::Vm::Unmap } else { vmcalls::Vm::Map })
}
/// The runtime's memory-map calls other than mapping a view into a
/// placeholder and taking one away ([`mapping_call`]).
#[derive(Clone, Copy)]
pub enum MappingCall {
    /// Splitting a placeholder around a range before mapping a view there,
    /// or joining the placeholders a range lies over.
    Split,
}
/// For the runtime's other memory-map calls: `f`, a call of kind `kind`,
/// timed with our own memory-map calls in diagnostics builds; `ok` says
/// whether it did what it was asked (a split that failed is counted apart).
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => larp_tracy::zone!("title memory: split a placeholder"),
    };
    vmcalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => vmcalls::Vm::Split,
        MappingCall::Split => vmcalls::Vm::SplitFailed,
    })
}
/// Diagnostics, for the runtime's changes of mapping: counts `n` under
/// `what` (0 scattered mappings, 1 their pages, 2 their runs of addresses
/// that follow one another, 3 pages mapped where they are shown already,
/// 4 placeholder splits not made as the range was known to be one
/// placeholder, 5 of those mappings failing all the same).
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
/// Where a change of title memory's mapping comes from ([`mapping_change`]).
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    /// `XMemMapPhysicalPages` called by `XMemMapPhysicalPagesScatter`, page
    /// by page.
    Scatter,
    /// `XMemMapPhysicalPages` called by the title, returning to `at`; the
    /// title's image is at `image` (0 unknown).
    Title { at: usize, image: usize },
}
/// Diagnostics: one change of title memory's mapping from `origin`, mapping
/// (`map`) or clearing `pages` pages.
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};
