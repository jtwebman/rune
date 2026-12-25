//! GPU fulfilment of `Tx::capture_subtree` for the mobile and embedded hosts.

use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, OnceLock};

use crate::frame::capture::ReplySink;
use crate::render::subtree_readback::SubtreeReadbackQueue;
use crate::render::{Gpu, Renderer};
use crate::runtime::RuntimeCore;

/// Hands finished readbacks to `rt` before it steps, so their callbacks run in this frame.
pub(crate) fn receive_subtree_captures(
    rt: &mut RuntimeCore,
    queue: &mut SubtreeReadbackQueue,
    gpu: &Gpu,
) -> bool {
    !queue.is_empty() && {
        let done = queue.poll(Some(&gpu.device), gpu.is_lost());
        rt.resolve_subtree_captures(done)
    }
}

/// Draws the captures requested in the frame just submitted. A worker waits for the GPU and wakes
/// the host: Vulkan runs readback callbacks only while its device is polled, and an idle page polls
/// nothing.
pub(crate) fn submit_subtree_captures(
    rt: &mut RuntimeCore,
    queue: &mut SubtreeReadbackQueue,
    gpu: &Arc<Gpu>,
    renderer: &mut Renderer,
    sink: &ReplySink,
) {
    if !rt.has_pending_subtree_captures() {
        return;
    }
    let wake = Arc::clone(&sink.wake);
    crate::render::runtime_hooks::submit_gpu_subtree_captures(rt, queue, gpu, renderer, move || wake());
    if queue.is_empty() || gpu.is_lost() {
        return;
    }
    if waiter().send(Arc::clone(gpu)).is_err() {
        let failed = queue.fail_all("the capture worker stopped");
        rt.resolve_subtree_captures(failed);
    }
}

/// One thread for the process: a driver may keep state for every thread that calls it (the Android
/// emulator's Vulkan keeps 4.7 MB, also after the thread ends).
fn waiter() -> &'static Sender<Arc<Gpu>> {
    static WAITER: OnceLock<Sender<Arc<Gpu>>> = OnceLock::new();
    WAITER.get_or_init(|| {
        let (sender, waits) = channel::<Arc<Gpu>>();
        let spawned = std::thread::Builder::new().name("rune-capture".into()).spawn(move || {
            for gpu in waits {
                _ = rune_gpu::health::poll(&gpu.device, rune_gpu::PollType::wait_indefinitely());
            }
        });
        if let Err(err) = spawned {
            eprintln!("rune: could not spawn the capture worker: {err}");
        }
        sender
    })
}
