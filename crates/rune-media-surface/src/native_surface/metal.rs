//! Crate-local precompiled native Metal shader library (`video_native*.metallib`) for
//! `rune-media-surface`'s `SurfaceRenderer` (`video.wgsl`).
//!
//! Registered lazily on `SurfaceRenderer` video pipeline creation so binaries that never draw
//! video or native surfaces dead-strip its `.metallib` bitcode completely under Thin LTO.

#[cfg(any(target_vendor = "apple", test))]
#[path = "metal_table.rs"]
pub(crate) mod table;

#[cfg(target_os = "macos")]
static LIBRARY: &[u8] = include_bytes!("../../shaders/metal/video_native.metallib");
#[cfg(all(any(target_os = "ios", target_os = "tvos"), not(target_abi = "sim")))]
static LIBRARY: &[u8] = include_bytes!("../../shaders/metal/video_native_ios.metallib");
#[cfg(all(any(target_os = "ios", target_os = "tvos"), target_abi = "sim"))]
static LIBRARY: &[u8] = include_bytes!("../../shaders/metal/video_native_ios_sim.metallib");

#[cfg(all(test, target_vendor = "apple"))]
pub(super) fn active_library() -> &'static [u8] {
    LIBRARY
}

#[cfg(test)]
pub(super) fn library_for_target(target_os: &str, target_abi: &str) -> Option<&'static str> {
    match (target_os, target_abi) {
        ("macos", _) => Some("video_native.metallib"),
        ("ios" | "tvos", "sim") => Some("video_native_ios_sim.metallib"),
        ("ios" | "tvos", _) => Some("video_native_ios.metallib"),
        _ => None,
    }
}

/// Registers `rune-media-surface`'s precompiled native Metal shader library (`video.wgsl`) with
/// `rune-gpu`.
///
/// Idempotent and zero-cost after the first call; no-op on non-Apple targets or when
/// `rune-gpu/metal-backend` is disabled.
#[inline]
pub(crate) fn register_builtin_library() {
    #[cfg(target_vendor = "apple")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            rune_gpu::register_builtin_metal_library(LIBRARY, table::SOURCES, table::FUNCTIONS);
        });
    }
}
