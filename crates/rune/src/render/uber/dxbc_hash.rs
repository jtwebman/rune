// Written by `cargo run -p rune --example regen_dxbc` on Windows, the one way to regenerate the uber bytecode:
// it also writes the pinned fragments and their hashes (dxbc_pinned_hash.rs), which nothing else updates.
pub(super) const UBER_DXBC_WGSL_BLAKE3: &str = "c0f29ab2d38ac2d985cb4d71c204dcc7c6e4e25079150a288e010475ed0bbfb5";
pub(super) const UBER_DXBC_ABI_FNV64: u64 = 0x6b9932e7795ec011;
#[cfg(test)]
pub(super) const UBER_DXBC_HLSL_BLAKE3: &str = "17c5ee18c85abde9ecd02368acbb0f22cb683fff55b98f68e9627baadeb1d7d1";
#[cfg(test)]
pub(super) const UBER_DXBC_DUAL_HLSL_BLAKE3: &str = "dea0e548094e7b1d5d1c31b0f2d1a81212b08ff4abbd8b9cb2805438b8e1c998";
