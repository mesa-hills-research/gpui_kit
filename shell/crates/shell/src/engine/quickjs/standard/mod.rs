//! Standard runtime modules for QuickJS. LLRT supplies `buffer`, `crypto`,
//! `path`, `url`, and `zlib`. The shell provides adapters for `fs/promises`,
//! `net`, `os`, `process`, `websocket`, `console`, and `fetch`.
//!
//! Registering implementations with unrestricted filesystem, process, or
//! network access would bypass the [`crate::Capabilities`] in the active
//! [`crate::Policy`].

use rquickjs::{Ctx, Result, loader::BuiltinResolver, loader::ModuleLoader};

mod connect;
mod console;
mod fetch;
mod fs;
mod net;
mod os;
mod process;
mod websocket;

#[cfg(test)]
pub(super) fn direct_test_http_client()
-> std::result::Result<reqwest::blocking::Client, reqwest::Error> {
    fetch::direct_test_client()
}

pub(super) const NAMES: &[&str] = &[
    "buffer",
    "console",
    "crypto",
    "fs/promises",
    "net",
    "os",
    "path",
    "process",
    "url",
    "websocket",
    "zlib",
];

pub(super) fn resolver() -> BuiltinResolver {
    NAMES
        .iter()
        .fold(BuiltinResolver::default(), |resolver, name| {
            resolver.with_module(*name)
        })
}

pub(super) fn loader() -> ModuleLoader {
    ModuleLoader::default()
        .with_module("buffer", quickjs_jit_stdlib::buffer::BufferModule)
        .with_module("console", console::ConsoleModule)
        .with_module("crypto", quickjs_jit_stdlib::crypto::CryptoModule)
        .with_module("fs/promises", fs::FsModule)
        .with_module("net", net::NetModule)
        .with_module("os", os::OsModule)
        .with_module("path", quickjs_jit_stdlib::path::PathModule)
        .with_module("process", process::ProcessModule)
        .with_module("url", quickjs_jit_stdlib::url::UrlModule)
        .with_module("websocket", websocket::WebSocketModule)
        .with_module("zlib", quickjs_jit_stdlib::zlib::ZlibModule)
}

pub(super) fn install(ctx: &Ctx<'_>) -> Result<()> {
    // Initialize the standard library first. URL and Crypto depend on its
    // Buffer-compatible byte classes.
    quickjs_jit_stdlib::init(ctx)?;
    console::install(ctx)?;
    super::sandbox::install_process(ctx)?;
    fetch::install(ctx)?;
    Ok(())
}
