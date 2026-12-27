//! A hook for putting frames on screen some other way than [`CpuPainter`](crate::CpuPainter).
//!
//! A device without a GPU backend Rune supports draws with the CPU. An app that has a renderer for
//! such a device (an OpenGL ES 2.0 one, say) installs it here before its window opens, and the host
//! gives it each frame instead of painting it. With none installed, or when one fails, the host
//! paints with the CPU as usual.

use std::ffi::c_void;
use std::sync::OnceLock;

use rune_image::pixels::ImageAtlas;
use rune_paint::{Instance, SpatialNode};
use rune_text::Atlas;

use crate::Scene;

/// One frame to draw, borrowed from the runtime that built it.
pub struct PresentFrame<'a> {
    /// The same frame for a [`CpuPainter`](crate::CpuPainter), for what the presenter can't draw.
    pub scene: &'a Scene<'a>,
    /// What to draw, in order, in device pixels.
    pub instances: &'a [Instance],
    /// Scroll offsets, clips and opacities that instances refer to by `Instance::spatial_id`.
    pub spatial_nodes: &'a [SpatialNode],
    pub atlas: &'a Atlas,
    /// `ImagePage::dirty` has the rows that changed since the last frame the presenter took.
    pub images: &'a ImageAtlas,
    /// Device pixels.
    pub size: (u32, u32),
    /// Premultiplied, and sRGB encoded if `srgb_blend`.
    pub clear: [f32; 4],
    pub fade_stops: [f32; 2],
    /// Whether to blend in sRGB encoding, as windows do by default.
    pub srgb_blend: bool,
}

/// Draws frames into a native window.
#[allow(unsafe_code)]
pub trait FramePresenter {
    /// Takes over `window` (an `ANativeWindow*` on Android).
    ///
    /// # Safety
    /// `window` must be live, with nothing else connected to it, until [`detach`](Self::detach)
    /// returns or the presenter is dropped.
    unsafe fn attach(&mut self, window: *mut c_void, size: (u32, u32), transparent: bool) -> Result<(), String>;

    fn resize(&mut self, size: (u32, u32));

    /// Lets go of the window, so something else may connect to it. Textures may be kept.
    fn detach(&mut self);

    /// Draws and shows a frame. `Ok(false)` if it is the same as the one on screen. After an error
    /// the host detaches the presenter and paints with the CPU from then on.
    fn present(&mut self, frame: &PresentFrame<'_>) -> Result<bool, String>;

    /// Frees what can be made again. Called when the system is short of memory.
    fn trim(&mut self) {}
}

pub type PresenterFactory = fn() -> Box<dyn FramePresenter>;

static FACTORY: OnceLock<PresenterFactory> = OnceLock::new();

/// Sets what draws frames when the CPU otherwise would. The first call wins; returns whether this
/// was it.
pub fn install_presenter(factory: PresenterFactory) -> bool {
    FACTORY.set(factory).is_ok()
}

/// A new presenter, if one is installed.
pub fn new_presenter() -> Option<Box<dyn FramePresenter>> {
    FACTORY.get().map(|make| make())
}
