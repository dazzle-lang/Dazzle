//! The TCC shipped with `dz`, beside the `dz` under test.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub fn tcc() -> Option<PathBuf> {
    let dir = Path::new(env!("CARGO_BIN_EXE_dz")).parent().unwrap();
    let name = if cfg!(windows) { "tcc.exe" } else { "tcc" };
    // Where `dz` looks for it (`toolchain::bundled_tcc`).
    let found = [dir.join("lib/tcc"), dir.join("../lib/tcc")];
    let found = found.into_iter().map(|d| d.join(name)).find(|t| t.is_file());
    if found.is_none() {
        eprintln!("no TCC beside dz (tools/release.py tcc builds one)");
    }
    found
}

/// Whether nothing here links what Cranelift makes: on Windows only that TCC does, and elsewhere the
/// system's compiler too (T-1064).
pub fn no_linker() -> bool {
    let none = cfg!(windows) && tcc().is_none();
    if none {
        eprintln!("skipping: nothing links it");
    }
    none
}
