// Written by `cargo run -p rune --example regen_dxbc` on Windows, the one way to regenerate the uber bytecode:
// it also writes the pinned fragments and their hashes (dxbc_pinned_hash.rs), which nothing else updates.
pub(super) const UBER_DXBC_WGSL_BLAKE3: &str = "ff483515c18f86edbdf8de7a805fb5eee33a86a8a60a001fd5ff928d6d9c321c";
pub(super) const UBER_DXBC_ABI_FNV64: u64 = 0x6b9932e7795ec011;
#[cfg(test)]
pub(super) const UBER_DXBC_HLSL_BLAKE3: &str = "d65ee0affc2e160319c47049b0bbd6ab9964f9343bc6ea764e7baf65d222e5ad";
#[cfg(test)]
pub(super) const UBER_DXBC_DUAL_HLSL_BLAKE3: &str = "83051e99d4d95b5552f55f129ece70377824752e6fdc39697aaeb68d118385e3";
