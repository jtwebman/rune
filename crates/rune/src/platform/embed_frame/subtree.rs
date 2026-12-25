//! GPU fulfilment of `Tx::capture_subtree` for the mobile and embedded hosts.

use std::sync::Arc;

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
    let gpu = Arc::clone(gpu);
    let spawned = std::thread::Builder::new().name("rune-capture".into()).spawn(move || {
        _ = rune_gpu::health::poll(&gpu.device, rune_gpu::PollType::wait_indefinitely());
    });
    if let Err(err) = spawned {
        let failed = queue.fail_all(&format!("could not spawn capture worker: {err}"));
        rt.resolve_subtree_captures(failed);
    }
}
