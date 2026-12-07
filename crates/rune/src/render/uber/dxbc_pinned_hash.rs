// Written by `cargo run -p rune --example regen_dxbc` on Windows with uber.fs-k0/k1/k2.dxbc; nothing else writes them.
/// BLAKE3 of the WGSL each pinned fragment was compiled from (render/variant.rs `pinned_wgsl`, `PINNED` order).
pub(super) const UBER_DXBC_PINNED_WGSL_BLAKE3: [&str; 3] = ["c60129186dad648f5945548cf6073bb02f6f339ca5bf55830b38542d8b20cf6a", "bfeffaac29588ff08f7ccd37f2465ed9ade8c669ea981ca573af7f3a2da0c116", "3d7e621535f4754dce535d74bb6171f99ffc19d2cf9cffe646007abe986a6f95"];
/// BLAKE3 of each pinned fragment's file, and of the `uber.vs.dxbc` it was compiled beside.
pub(super) const UBER_DXBC_PINNED_FS_BLAKE3: [&str; 3] = ["36570ec235d41cb7802656b07e8b54a3614c31a58a5ed966ce5665bf964e2203", "f8efc3d11697bedece935c0389534783ac353625e667fa50fad7e8f1674514ce", "1eecee963c14193f986adbc81296c1bfa4b472e527bc7d8abea3b9366f164a00"];
pub(super) const UBER_DXBC_PINNED_VS_BLAKE3: &str = "c8630dc27868bba1f5e29c34dac652cc345c5ea66409c8d9c9e7e53445bc188b";
