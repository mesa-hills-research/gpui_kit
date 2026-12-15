//! A compatibility layer for LLRT dependencies that use `rquickjs`.
//!
//! The workspace patches the crates.io package `rquickjs` to use this local
//! crate. The `upstream` dependency must match the source and revision of the
//! shell's `quickjs-jit` and `quickjs-jit-runtime` dependencies so LLRT and
//! the shell share Rust types and one VM.
//!
//! This application-specific crate re-exports every API without runtime
//! conversion. It is not published.

#![no_std]

pub use upstream::*;
