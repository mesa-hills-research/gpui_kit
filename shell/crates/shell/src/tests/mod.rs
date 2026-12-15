//! These tests use runtime internals including `SpecOp`, `ViewObject`, and
//! `materialize`. Keeping them in the crate lets them use the same types and
//! functions as the runtime without adding them to the public API.

mod benchmark;
mod dock;
mod fs;
mod host_api;
mod http_request;
mod network;
mod process;
mod render;
mod snapshot;
mod standard_runtime;
mod structure;
mod template;
