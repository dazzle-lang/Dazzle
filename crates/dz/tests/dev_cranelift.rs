//! `dev.rs` again, with the program's code from Cranelift (T-1065).
#![cfg(all(feature = "cranelift", windows))]

#[path = "dev.rs"]
mod cranelift;
