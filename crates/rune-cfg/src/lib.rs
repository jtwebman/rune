//! Names the platform families Rune's crates branch on, for their build scripts.
//!
//! | cfg | Targets |
//! | --- | --- |
//! | `apple` | every Apple system |
//! | `desktop_unix` | Unix outside Apple and Android: X11 or Wayland, D-Bus |
//!
//! `[target.'cfg(..)'.dependencies]` can't use these names; Cargo resolves it before build scripts
//! run.
#![forbid(unsafe_code)]

use std::env;

/// Turns the families of the target being built into cfgs. Call it from `build.rs`.
pub fn emit() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(apple, desktop_unix)");
    let var = |name| env::var(name).unwrap_or_default();
    let unix = env::var_os("CARGO_CFG_UNIX").is_some();
    for family in families(unix, &var("CARGO_CFG_TARGET_VENDOR"), &var("CARGO_CFG_TARGET_OS")) {
        println!("cargo::rustc-cfg={family}");
    }
}

fn families(unix: bool, vendor: &str, os: &str) -> Option<&'static str> {
    match (vendor, os) {
        ("apple", _) => Some("apple"),
        (_, "android") => None,
        _ => unix.then_some("desktop_unix"),
    }
}

#[cfg(test)]
mod tests;
