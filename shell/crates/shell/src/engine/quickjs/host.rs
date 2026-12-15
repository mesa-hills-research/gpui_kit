//! Host services for `fs/promises`, Web Storage, the clipboard, the system URL
//! handler, and logging (design doc §17).
//!
//! Each application keeps the policy in effect when it loads. Every host call
//! restores that policy in its scope. Changing the host default affects future
//! loads only (§19.2). A new host policy has no grants. Plugin manifests grant
//! storage by default, but `localStorage` also requires a backing file.
//!
//! # Filesystem access
//!
//! [`Capabilities::open`] checks each request and returns a directory handle
//! and relative path. Use them for file operations rather than passing script
//! paths directly to `std::fs`. Denials identify the manifest key to declare.
//! Clipboard errors distinguish read and write permissions, following
//! [`CapabilityError`].
//!
//! Check permissions on the calling thread so a denial throws at the call
//! site. Run file operations on the background executor and settle the promise
//! on the main thread. A network volume, cold disk, or large file can block a
//! system call beyond the reach of the script interrupt budget.
//!
//! # Storage
//!
//! `localStorage` reads and writes in memory and queues writes to its backing
//! file. Await `localStorage.flush()` to wait for pending writes (§17.1).
//! `sessionStorage` stays in memory.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{App, ClipboardItem};
use rquickjs::{
    Ctx, Error as JsError, Exception, FromJs, IntoJs, Object, Promise, Result as JsResult,
    TypedArray, Value,
    function::{Func, Opt, Rest},
};
use serde_json::Value as Json;

use crate::{
    capability::{Access, Capabilities, CapabilityError, Grant, is_openable_url},
    policy::Policy,
    scope,
    storage::{Storage, persist},
};

use super::{
    host_modules::{MAX_BRIDGE_ARRAY_ITEMS, bridge_array_len},
    scheduler,
};

/// Returns the grant from the active call frame. Plugins in one runtime can
/// have different grants. A continuation restores its own policy after
/// `await`.
pub fn capabilities() -> Capabilities {
    scope::policy().capabilities().clone()
}

/// Sets the backing file on the default policy for a single application. Use a
/// separate file per application to isolate settings (§17.3). Plugin hosts
/// configure each plugin's policy separately.
pub fn set_storage_path(path: PathBuf) {
    crate::policy::update_default(|policy| policy.with_storage_path(path));
}

/// Installs host functions using the module's [`Object::ctx`]. `Ctx` and
/// `Object` are invariant in their JavaScript lifetime. Although the context
/// argument refers to the same context at runtime, its inferred lifetime is
/// independent of the module's.
pub fn install(_ctx: &Ctx<'_>, module: &Object<'_>) -> JsResult<()> {
    let ctx = module.ctx();

    // GPUI exposes the clipboard and browser through `App`. The prelude uses
    // these globals to provide the corresponding methods on `cx`.
    let globals = ctx.globals();
    globals.set("__clipboard_read_text", Func::from(read_from_clipboard))?;
    globals.set("__clipboard_write_text", Func::from(write_to_clipboard))?;
    globals.set("__open_url", Func::from(open_url))?;

    // The prelude exposes both storage areas on `window` and as globals.
    install_storage(ctx)?;
    Ok(())
}

/// Opens an absolute HTTP or HTTPS URL with a host in the system handler. No
/// separate grant is required. [`is_openable_url`] applies the same rule to
/// `Link` targets and the default `TextView` link handler.
fn open_url(ctx: Ctx<'_>, url: String) -> JsResult<()> {
    if !is_openable_url(&url) {
        return Err(Exception::throw_type(
            &ctx,
            "cx.open_url(url) expects an absolute HTTP(S) URL with a host",
        ));
    }
    with_app(&ctx, "cx.open_url(url)", move |app| app.open_url(&url))
}

// -- Filesystem ------------------------------------------------------------

/// Reads a file through the granted directory. Use a named function so the
/// returned promise can borrow the context for the same lifetime.
pub(super) fn read_file<'js>(
    ctx: Ctx<'js>,
    path: String,
    encoding: Opt<Value<'js>>,
) -> JsResult<Promise<'js>> {
    let encoding = ReadEncoding::from_value(&ctx, encoding.0)?;
    let grant = grant(&ctx, &path, Access::Read)?;
    let name = grant.describe();
    let (dir, relative) = grant.into_parts();

    scheduler::blocking(&ctx, "fs.readFile(path)", move || {
        use std::io::Read as _;

        // Read the size and contents through the same handle. Resolving the
        // path twice could read two different files.
        let mut file = dir
            .open(&relative)
            .map_err(|error| message("read", &name, &error))?;
        let size = file
            .metadata()
            .map(|metadata| metadata.len())
            .map_err(|error| message("read", &name, &error))?;
        if size > MAX_READ_BYTES {
            return Err(too_large(&name, size));
        }

        // Bounded by the ceiling rather than by the size just read, so a file
        // that grows between the two is truncated at the limit instead of being
        // allowed past it.
        let mut bytes = Vec::with_capacity(size as usize);
        file.by_ref()
            .take(MAX_READ_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| message("read", &name, &error))?;
        if bytes.len() as u64 > MAX_READ_BYTES {
            return Err(too_large(&name, bytes.len() as u64));
        }
        match encoding {
            ReadEncoding::Bytes => Ok(FileContents::Bytes(bytes)),
            ReadEncoding::Utf8 => String::from_utf8(bytes)
                .map(FileContents::Text)
                .map_err(|error| format!("cannot decode `{name}` as UTF-8: {error}")),
        }
    })
}

pub(super) fn write_file<'js>(
    ctx: Ctx<'js>,
    path: String,
    contents: Value<'js>,
) -> JsResult<Promise<'js>> {
    let contents = if contents.is_string() {
        String::from_js(&ctx, contents)?.into_bytes()
    } else {
        let bytes = TypedArray::<u8>::from_js(&ctx, contents).map_err(|_| {
            Exception::throw_type(
                &ctx,
                "fs.writeFile(path, contents) expects a string or Uint8Array",
            )
        })?;
        bytes
            .as_bytes()
            .ok_or_else(|| {
                Exception::throw_type(
                    &ctx,
                    "fs.writeFile(path, contents) received a detached Uint8Array",
                )
            })?
            .to_vec()
    };
    let grant = grant(&ctx, &path, Access::Write)?;
    let name = grant.describe();
    if contents.len() > MAX_WRITE_BYTES {
        return Err(Exception::throw_range(
            &ctx,
            &format!(
                "`{name}` write is {} bytes, over the {MAX_WRITE_BYTES}-byte fs.writeFile limit",
                contents.len()
            ),
        ));
    }
    let (dir, relative) = grant.into_parts();

    scheduler::blocking(&ctx, "fs.writeFile(path, contents)", move || {
        dir.write(&relative, contents)
            .map_err(|error| message("write", &name, &error))
    })
}

pub(super) fn list_dir<'js>(
    ctx: Ctx<'js>,
    path: String,
    options: Opt<Value<'js>>,
) -> JsResult<Promise<'js>> {
    let with_file_types = readdir_with_file_types(&ctx, options.0)?;
    let grant = grant(&ctx, &path, Access::Read)?;
    let name = grant.describe();
    let (dir, relative) = grant.into_parts();

    scheduler::blocking(&ctx, "fs.readdir(path)", move || {
        let entries = read_dir(&dir, &relative).map_err(|error| message("list", &name, &error))?;
        if with_file_types {
            Ok(DirectoryListing::Entries(entries))
        } else {
            Ok(DirectoryListing::Names(
                entries.into_iter().map(|entry| entry.name).collect(),
            ))
        }
    })
}

#[derive(Clone, Copy)]
enum ReadEncoding {
    Bytes,
    Utf8,
}

impl ReadEncoding {
    fn from_value<'js>(ctx: &Ctx<'js>, value: Option<Value<'js>>) -> JsResult<Self> {
        let Some(value) = value.filter(|value| !value.is_undefined() && !value.is_null()) else {
            return Ok(Self::Bytes);
        };
        let encoding = if value.is_string() {
            String::from_js(ctx, value)?
        } else if let Some(options) = value.into_object() {
            for key in options.keys::<String>() {
                let key = key?;
                if key != "encoding" {
                    return Err(Exception::throw_type(
                        ctx,
                        &format!("unknown fs.readFile option `{key}`; expected encoding"),
                    ));
                }
            }
            options.get::<_, String>("encoding")?
        } else {
            return Err(Exception::throw_type(
                ctx,
                "fs.readFile encoding must be \"utf8\" or { encoding: \"utf8\" }",
            ));
        };
        match encoding.to_ascii_lowercase().as_str() {
            "utf8" | "utf-8" => Ok(Self::Utf8),
            _ => Err(Exception::throw_type(
                ctx,
                "fs.readFile only supports UTF-8 text decoding",
            )),
        }
    }
}

enum FileContents {
    Bytes(Vec<u8>),
    Text(String),
}

impl<'js> IntoJs<'js> for FileContents {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<Value<'js>> {
        match self {
            Self::Bytes(bytes) => TypedArray::<u8>::new(ctx.clone(), bytes)?.into_js(ctx),
            Self::Text(text) => text.into_js(ctx),
        }
    }
}

fn readdir_with_file_types<'js>(ctx: &Ctx<'js>, value: Option<Value<'js>>) -> JsResult<bool> {
    let Some(value) = value.filter(|value| !value.is_undefined() && !value.is_null()) else {
        return Ok(false);
    };
    let Some(options) = value.into_object() else {
        return Err(Exception::throw_type(
            ctx,
            "fs.readdir options must be { withFileTypes: boolean }",
        ));
    };
    for key in options.keys::<String>() {
        let key = key?;
        if key != "withFileTypes" {
            return Err(Exception::throw_type(
                ctx,
                &format!("unknown fs.readdir option `{key}`; expected withFileTypes"),
            ));
        }
    }
    Ok(options
        .get::<_, Option<bool>>("withFileTypes")?
        .unwrap_or(false))
}

/// Checks the read grant before testing existence so scripts cannot probe
/// paths outside their roots. A denied request throws instead of returning
/// `false` as it would for a missing file.
pub(super) fn exists<'js>(ctx: Ctx<'js>, path: String) -> JsResult<Promise<'js>> {
    let grant = grant(&ctx, &path, Access::Read)?;
    let (dir, relative) = grant.into_parts();

    scheduler::blocking(&ctx, "fs.exists(path)", move || {
        Ok(dir.try_exists(&relative).unwrap_or(false))
    })
}

/// Removes a file. Use `rmdir` for an empty directory. The API deliberately
/// omits recursive removal because a write grant covers a whole root. Scripts
/// must walk the tree themselves to remove it.
pub(super) fn remove_file<'js>(ctx: Ctx<'js>, path: String) -> JsResult<Promise<'js>> {
    let grant = grant(&ctx, &path, Access::Write)?;
    let name = grant.describe();
    let (dir, relative) = grant.into_parts();

    scheduler::blocking(&ctx, "fs.unlink(path)", move || {
        dir.remove_file(&relative)
            .map_err(|error| message("remove", &name, &error))
    })
}

/// Removes an empty directory. Fails if the directory contains entries.
pub(super) fn remove_dir<'js>(ctx: Ctx<'js>, path: String) -> JsResult<Promise<'js>> {
    let grant = grant(&ctx, &path, Access::Write)?;
    let name = grant.describe();
    let (dir, relative) = grant.into_parts();

    scheduler::blocking(&ctx, "fs.rmdir(path)", move || {
        dir.remove_dir(&relative)
            .map_err(|error| message("remove", &name, &error))
    })
}

/// Creates one directory. A missing parent causes an error unless the script
/// passes `{ recursive: true }` to create the parents too.
pub(super) fn mkdir<'js>(
    ctx: Ctx<'js>,
    path: String,
    options: Opt<MakeDirectory>,
) -> JsResult<Promise<'js>> {
    let grant = grant(&ctx, &path, Access::Write)?;
    let name = grant.describe();
    let (dir, relative) = grant.into_parts();
    let recursive = options.0.unwrap_or_default().recursive;

    scheduler::blocking(&ctx, "fs.mkdir(path, options)", move || {
        let made = if recursive {
            dir.create_dir_all(&relative)
        } else {
            dir.create_dir(&relative)
        };
        made.map_err(|error| message("create", &name, &error))
    })
}

/// The optional `recursive` setting for `mkdir`.
#[derive(Default)]
pub(super) struct MakeDirectory {
    recursive: bool,
}

impl<'js> FromJs<'js> for MakeDirectory {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        if value.is_undefined() || value.is_null() {
            return Ok(Self::default());
        }

        let Some(object) = value.into_object() else {
            return Err(Exception::throw_type(
                ctx,
                "fs.mkdir(path, options) expects an object, such as { recursive: true }",
            ));
        };

        // A misspelled `recursive` would silently change which directories get
        // created.
        for key in object.keys::<String>() {
            let key = key?;
            if key != "recursive" {
                return Err(Exception::throw_type(
                    ctx,
                    &format!(
                        "unknown option `{key}` for fs.mkdir(path, options); \
                         expected recursive"
                    ),
                ));
            }
        }

        Ok(Self {
            recursive: object.get::<_, Option<bool>>("recursive")?.unwrap_or(false),
        })
    }
}

/// The byte limit per `readFile`. Reject oversized files by name before trying
/// to fit them into the bounded JavaScript heap.
const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;
const MAX_WRITE_BYTES: usize = 8 * 1024 * 1024;
const MAX_READDIR_ENTRIES: usize = 10_000;
const MAX_READDIR_NAME_BYTES: usize = 1024 * 1024;

/// Formats an I/O error on the background thread. There is no `Ctx` there, so
/// return a string and convert it to an `Error` when rejecting the promise on
/// the main thread.
fn message(verb: &str, name: &str, error: &std::io::Error) -> String {
    format!("cannot {verb} `{name}`: {error}")
}

fn too_large(name: &str, size: u64) -> String {
    format!(
        "`{name}` is {size} bytes, over the {MAX_READ_BYTES}-byte limit for \
         fs.readFile; read it in pieces or keep it out of the script"
    )
}

/// An entry returned by `readdir` with `withFileTypes: true`. The `is_dir`
/// flag supplies `isDirectory()` without a separate `stat` API.
struct Dirent {
    name: String,
    is_dir: bool,
}

impl<'js> IntoJs<'js> for Dirent {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<Value<'js>> {
        let object = Object::new(ctx.clone())?;
        object.set("name", self.name)?;
        let is_dir = self.is_dir;
        object.set("isDirectory", Func::from(move || is_dir))?;
        Ok(object.into_value())
    }
}

enum DirectoryListing {
    Names(Vec<String>),
    Entries(Vec<Dirent>),
}

impl<'js> IntoJs<'js> for DirectoryListing {
    fn into_js(self, ctx: &Ctx<'js>) -> JsResult<Value<'js>> {
        match self {
            Self::Names(names) => names.into_js(ctx),
            Self::Entries(entries) => entries.into_js(ctx),
        }
    }
}

/// Lists entries in name order regardless of the order on disk.
fn read_dir(dir: &cap_std::fs::Dir, path: &Path) -> std::io::Result<Vec<Dirent>> {
    let mut entries = Vec::new();
    let mut name_bytes = 0;
    for entry in dir.read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        name_bytes += name.len();
        check_readdir_budget(entries.len(), name_bytes)?;
        entries.push(Dirent {
            name,
            is_dir: entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false),
        });
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}

fn check_readdir_budget(entries: usize, name_bytes: usize) -> std::io::Result<()> {
    if entries == MAX_READDIR_ENTRIES || name_bytes > MAX_READDIR_NAME_BYTES {
        return Err(std::io::Error::other(format!(
            "directory exceeded the {MAX_READDIR_ENTRIES}-entry or \
             {MAX_READDIR_NAME_BYTES}-name-byte fs.readdir limit"
        )));
    }
    Ok(())
}

/// The single path gate. Nothing in this module touches the filesystem except
/// through a [`Grant`] it got back from here.
fn grant(ctx: &Ctx<'_>, path: &str, access: Access) -> JsResult<Grant> {
    capabilities()
        .open(Path::new(path), access)
        .map_err(|error| Exception::throw_type(ctx, &denial(&error)))
}

/// Formats a [`CapabilityError`]. For `OutsideRoots`, include the manifest key
/// for the missing read or write grant.
fn denial(error: &CapabilityError) -> String {
    match error {
        CapabilityError::OutsideRoots { access, .. } => format!(
            "{error}; add its directory to capabilities.fs.{} in the manifest",
            access_key(*access)
        ),
        other => other.to_string(),
    }
}

fn access_key(access: Access) -> &'static str {
    match access {
        Access::Read => "read",
        Access::Write => "write",
    }
}

/// Starts one write at a time. On completion, check the queue again to pick up
/// changes made while the write was in progress. Without this check those
/// changes could stay in memory indefinitely.
fn drive_store(host: &scheduler::Host, policy: &Rc<Policy>) {
    // Settle promises outside `with_local_storage`. Resolving `flush` can call
    // back into `localStorage.setItem`.
    let stalled = policy
        .with_local_storage(Storage::take_stalled)
        .unwrap_or_default();
    for wake in stalled {
        wake();
    }

    let Some(pending) = policy.with_local_storage(Storage::begin_write).flatten() else {
        return;
    };

    let revision = pending.revision();
    let (path, body) = pending.into_parts();
    let abandoned = policy.clone();
    let policy = policy.clone();
    let next = host.clone();

    // Log automatic write failures because there's no caller to receive them.
    // A script awaiting `flush` gets a rejection for the same failure.
    let started = scheduler::detached_on(
        host,
        move || persist(&path, body),
        move |result| {
            // Use the policy that started the write. This callback runs
            // outside a host call, so a lookup would find the default store
            // and leave the original write marked as pending.
            let woken = policy
                .with_local_storage(|store| store.finish_write(revision, result))
                .unwrap_or_default();
            for wake in woken {
                wake();
            }
            drive_store(&next, &policy);
        },
    );

    if !started {
        // The executor is gone. Leaving the revision in flight would stop every
        // later write, so it is released rather than trusted.
        abandoned.with_local_storage(|store| store.abort_write(revision));
    }
}

/// Kicks the queue from inside a host call.
fn schedule_persist(ctx: &Ctx<'_>) {
    let Ok(host) = scheduler::host_for(ctx, "localStorage") else {
        return;
    };
    drive_store(&host, &scope::policy());
}

/// Resolves when all earlier changes reach disk. Wait on the existing write
/// queue. Starting a second writer could let an older revision overwrite a
/// newer one through the shared temporary file.
fn flush<'js>(ctx: Ctx<'js>) -> JsResult<Promise<'js>> {
    with_local_storage(&ctx, |store| {
        store
            .ensure_waiter_capacity()
            .map_err(|error| fail(&ctx, &error))
    })?;
    let (promise, resolve, reject) = ctx.promise()?;
    let settle = scheduler::deferred(&ctx, "localStorage.flush()", resolve, reject)?;

    // `with_local_storage` also enforces the capability, so a denied flush throws here
    // rather than resolving quietly.
    if let Some(settle) = with_local_storage(&ctx, |store| {
        store.wait(settle).map_err(|error| fail(&ctx, &error))
    })? {
        settle(Ok(()));
        return Ok(promise);
    }

    schedule_persist(&ctx);
    Ok(promise)
}

/// Installs the functions the prelude uses to provide `window.localStorage`
/// and `window.sessionStorage`. Neither requires an import. As in a browser,
/// `setItem` converts values to strings. Use `JSON.stringify` to store
/// structured data.
fn install_storage(ctx: &Ctx<'_>) -> JsResult<()> {
    let globals = ctx.globals();

    globals.set(
        "__storage_get",
        Func::from(
            |ctx: Ctx<'_>, session: bool, key: String| -> JsResult<Option<String>> {
                with_storage(&ctx, session, |store| {
                    let values = store.values().map_err(|error| fail(&ctx, &error))?;
                    Ok(values.get(&key).map(text_of))
                })
            },
        ),
    )?;

    // `setItem` and `removeItem` update the cache synchronously to match Web
    // Storage. A background thread handles any file writes.
    globals.set(
        "__storage_set",
        Func::from(
            |ctx: Ctx<'_>, session: bool, key: String, value: String| -> JsResult<()> {
                with_storage(&ctx, session, |store| {
                    store
                        .set(key, Json::String(value))
                        .map_err(|error| fail(&ctx, &error))
                })?;
                schedule_persist(&ctx);
                Ok(())
            },
        ),
    )?;

    globals.set(
        "__storage_remove",
        Func::from(|ctx: Ctx<'_>, session: bool, key: String| -> JsResult<()> {
            with_storage(&ctx, session, |store| {
                store
                    .values()
                    .map_err(|error| fail(&ctx, &error))?
                    .remove(&key);
                store.touch();
                Ok(())
            })?;
            schedule_persist(&ctx);
            Ok(())
        }),
    )?;

    globals.set(
        "__storage_clear",
        Func::from(|ctx: Ctx<'_>, session: bool| -> JsResult<()> {
            with_storage(&ctx, session, |store| {
                let values = store.values().map_err(|error| fail(&ctx, &error))?;
                if values.is_empty() {
                    return Ok(());
                }
                values.clear();
                store.touch();
                Ok(())
            })?;
            schedule_persist(&ctx);
            Ok(())
        }),
    )?;

    globals.set(
        "__storage_length",
        Func::from(|ctx: Ctx<'_>, session: bool| -> JsResult<usize> {
            with_storage(&ctx, session, |store| {
                Ok(store.values().map_err(|error| fail(&ctx, &error))?.len())
            })
        }),
    )?;

    // Use the map's iteration order. Web Storage requires a consistent order
    // while the set of keys stays the same.
    globals.set(
        "__storage_key",
        Func::from(
            |ctx: Ctx<'_>, session: bool, index: usize| -> JsResult<Option<String>> {
                with_storage(&ctx, session, |store| {
                    let values = store.values().map_err(|error| fail(&ctx, &error))?;
                    Ok(values.keys().nth(index).cloned())
                })
            },
        ),
    )?;

    // Await `localStorage.flush()` to wait for background writes. Both storage
    // objects expose this binding, but `flush` targets only the local store.
    // The session store has no file.
    globals.set("__storage_flush", Func::from(flush))?;

    Ok(())
}

/// Returns the string exposed by Web Storage. For compatibility with older
/// files, return the JSON text of any non-string value.
fn text_of(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Selects the storage area. In-memory `sessionStorage` requires no
/// capability. File-backed `localStorage` needs both the grant and a path set
/// by the host.
fn with_storage<R>(
    ctx: &Ctx<'_>,
    session: bool,
    body: impl FnOnce(&mut Storage) -> JsResult<R>,
) -> JsResult<R> {
    if session {
        return scope::policy()
            .with_session_storage(body)
            .expect("a policy always has its session storage");
    }
    with_local_storage(ctx, body)
}

/// Gates every `localStorage` entry point on the capability and on the host
/// having said where the file lives.
fn with_local_storage<R>(
    ctx: &Ctx<'_>,
    body: impl FnOnce(&mut Storage) -> JsResult<R>,
) -> JsResult<R> {
    if !capabilities().has_storage() {
        return Err(Exception::throw_type(
            ctx,
            &CapabilityError::StorageDenied.to_string(),
        ));
    }

    match scope::policy().with_local_storage(body) {
        Some(result) => result,
        // The grant exists, but the host hasn't supplied a storage path.
        None => Err(Exception::throw_message(
            ctx,
            "localStorage has no backing file; the host must call \
             set_storage_path before the application runs",
        )),
    }
}

fn fail(ctx: &Ctx<'_>, message: &str) -> JsError {
    Exception::throw_message(ctx, message)
}

/// The recursion limit for JSON conversion. It also stops cycles.
const MAX_JSON_DEPTH: usize = 64;

/// The largest magnitude up to which every integer is exactly representable as
/// a JavaScript number.
const MAX_EXACT_INTEGER: f64 = 9_007_199_254_740_992.0;

/// Converts script data for storage and persisted dock layouts. Accepts null,
/// booleans, finite numbers, strings, arrays, and objects. Skip function and
/// `undefined` properties as `JSON.stringify` does. In arrays, `undefined`
/// becomes `null` and functions cause an error.
pub(super) fn to_json(ctx: &Ctx<'_>, value: &Value<'_>, depth: usize) -> JsResult<Json> {
    if depth > MAX_JSON_DEPTH {
        return Err(Exception::throw_type(
            ctx,
            "value nests more than 64 levels deep; the store holds plain data and \
             cannot hold a reference cycle",
        ));
    }

    if value.is_null() || value.is_undefined() {
        return Ok(Json::Null);
    }
    if let Some(flag) = value.as_bool() {
        return Ok(Json::Bool(flag));
    }
    if let Some(number) = value.as_int() {
        return Ok(Json::Number(number.into()));
    }
    if let Some(number) = value.as_number() {
        // QuickJS can represent an integer such as `JSON.parse("0")` as a
        // float. Preserve integral values in the exact range as JSON integers
        // so Rust fields such as `usize` can deserialize a saved layout.
        if number.fract() == 0.0 && number.abs() <= MAX_EXACT_INTEGER {
            return Ok(Json::Number((number as i64).into()));
        }
        return serde_json::Number::from_f64(number)
            .map(Json::Number)
            .ok_or_else(|| {
                Exception::throw_type(
                    ctx,
                    "NaN and Infinity have no JSON form and cannot be stored",
                )
            });
    }
    if let Some(text) = value.as_string() {
        return Ok(Json::String(text.to_string()?));
    }
    if let Some(array) = value.as_array() {
        let length = bridge_array_len(ctx, &array)?;
        let mut items = Vec::new();
        items.try_reserve_exact(length).map_err(|_| {
            Exception::throw_range(
                ctx,
                &format!(
                    "array could not be reserved within the {MAX_BRIDGE_ARRAY_ITEMS}-item bridge limit"
                ),
            )
        })?;
        for index in 0..length {
            items.push(to_json(ctx, &array.get(index)?, depth + 1)?);
        }
        return Ok(Json::Array(items));
    }
    if value.is_function() {
        return Err(Exception::throw_type(
            ctx,
            "a function cannot be stored; the store holds data, not behaviour",
        ));
    }
    if let Some(object) = value.as_object() {
        let mut map = serde_json::Map::new();
        for property in object.props::<String, Value>() {
            let (key, entry) = property?;
            if entry.is_undefined() || entry.is_function() {
                continue;
            }
            map.insert(key, to_json(ctx, &entry, depth + 1)?);
        }
        return Ok(Json::Object(map));
    }

    Err(Exception::throw_type(
        ctx,
        "unsupported value; the store holds null, booleans, numbers, strings, \
         arrays and plain objects",
    ))
}

// -- Clipboard -------------------------------------------------------------

fn read_from_clipboard(ctx: Ctx<'_>) -> JsResult<Option<String>> {
    if !capabilities().is_clipboard_readable() {
        return Err(Exception::throw_type(&ctx, CLIPBOARD_READ_DENIED));
    }
    with_app(&ctx, "cx.read_from_clipboard()", |app| {
        app.read_from_clipboard().and_then(|item| item.text())
    })
}

fn write_to_clipboard(ctx: Ctx<'_>, text: String) -> JsResult<()> {
    if !capabilities().is_clipboard_writable() {
        return Err(Exception::throw_type(&ctx, CLIPBOARD_WRITE_DENIED));
    }
    with_app(&ctx, "cx.write_to_clipboard(text)", move |app| {
        app.write_to_clipboard(ClipboardItem::new_string(text))
    })
}

/// Separate read and write errors identify the missing clipboard grant. The
/// wording follows [`CapabilityError`].
const CLIPBOARD_READ_DENIED: &str =
    "reading the clipboard is not granted; declare capabilities.clipboard.read in the manifest";
const CLIPBOARD_WRITE_DENIED: &str =
    "writing the clipboard is not granted; declare capabilities.clipboard.write in the manifest";

/// Runs `body` with the `App` borrowed for the current host call (see
/// [`scope`]). A clipboard call outside a live scope, for example at module
/// level, raises a script error instead of panicking (§5.8).
fn with_app<R>(ctx: &Ctx<'_>, what: &str, body: impl FnOnce(&mut App) -> R) -> JsResult<R> {
    scope::with_current_app(body).ok_or_else(|| {
        Exception::throw_type(
            ctx,
            &format!(
                "{what} needs a live host call; call it from render, an event handler or a task"
            ),
        )
    })
}

// -- Log -------------------------------------------------------------------

pub(super) fn log_object<'js>(ctx: &Ctx<'js>) -> JsResult<Object<'js>> {
    let log = Object::new(ctx.clone())?;

    // Logging needs no grant. Scripts can always report diagnostics.
    log.set(
        "debug",
        Func::from(|message: Printable, rest: Rest<Printable>| {
            tracing::debug!(target: SCRIPT_TARGET, "{}", line(message, rest));
        }),
    )?;
    log.set(
        "info",
        Func::from(|message: Printable, rest: Rest<Printable>| {
            tracing::info!(target: SCRIPT_TARGET, "{}", line(message, rest));
        }),
    )?;
    log.set(
        "log",
        Func::from(|message: Printable, rest: Rest<Printable>| {
            tracing::info!(target: SCRIPT_TARGET, "{}", line(message, rest));
        }),
    )?;
    log.set(
        "warn",
        Func::from(|message: Printable, rest: Rest<Printable>| {
            tracing::warn!(target: SCRIPT_TARGET, "{}", line(message, rest));
        }),
    )?;
    log.set(
        "error",
        Func::from(|message: Printable, rest: Rest<Printable>| {
            tracing::error!(target: SCRIPT_TARGET, "{}", line(message, rest));
        }),
    )?;

    Ok(log)
}

/// The tracing target for filtering script output separately from host output.
const SCRIPT_TARGET: &str = "gpui_shell::script";

/// Appends extra arguments to the message with spaces between them, as
/// `console.log` does.
fn line(message: Printable, rest: Rest<Printable>) -> String {
    let mut line = message.0;
    for argument in rest.0 {
        line.push(' ');
        line.push_str(&argument.0);
    }
    line
}

/// A JavaScript value formatted for logging. Unlike `String`, this wrapper
/// accepts numbers, objects, and `undefined`.
struct Printable(String);

impl<'js> FromJs<'js> for Printable {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        if let Some(text) = value.as_string() {
            return Ok(Self(text.to_string()?));
        }
        if value.is_undefined() {
            return Ok(Self("undefined".into()));
        }
        if value.is_function() {
            return Ok(Self("[function]".into()));
        }
        // Print structured values as JSON. Use a placeholder for values that
        // can't be converted so logging doesn't interrupt the call.
        Ok(match to_json(ctx, &value, 0) {
            Ok(json) => Self(json.to_string()),
            Err(_) => {
                ctx.catch();
                Self("[unprintable]".into())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use rquickjs::{Context as JsContext, Runtime as JsRuntime};

    use super::*;

    /// A temporary directory for one test. Dropping it removes the directory.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "gpui-shell-host-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).expect("creating the test directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Runs `body` in a fresh VM with the host bindings and a `gpui` object.
    /// Capability checks use the test thread's grant.
    fn with_host<R>(body: impl FnOnce(&Ctx<'_>) -> R) -> R {
        let runtime = JsRuntime::new().expect("starting the JS runtime");
        let context = JsContext::full(&runtime).expect("creating the JS context");
        context.with(|ctx| {
            let module = Object::new(ctx.clone()).expect("creating the module object");
            install(&ctx, &module).expect("installing the host surface");
            ctx.globals().set("gpui", module).expect("binding `gpui`");
            ctx.globals()
                .set("readFile", Func::from(read_file))
                .expect("binding the FS test adapter");
            // Install the same `console` object without loading the rest of
            // the Standard Runtime.
            ctx.globals()
                .set("console", log_object(&ctx).expect("log object"))
                .expect("binding `console`");
            body(&ctx)
        })
    }

    /// Returns the exception message so tests can check that a denial names
    /// the required grant.
    fn error_of(ctx: &Ctx<'_>, source: &str) -> String {
        match ctx.eval::<Value, _>(source) {
            Ok(_) => panic!("`{source}` was expected to throw"),
            Err(JsError::Exception) => {
                let thrown = ctx.catch();
                thrown
                    .as_exception()
                    .and_then(|exception| exception.message())
                    .unwrap_or_else(|| format!("{thrown:?}"))
            }
            Err(error) => panic!("`{source}` failed without an exception: {error}"),
        }
    }

    #[test]
    fn a_read_outside_the_granted_root_names_the_manifest_key() {
        let directory = TempDir::new();
        crate::capability::install(
            Capabilities::new().read_roots([directory.path().to_path_buf()]),
        );

        let message = with_host(|ctx| error_of(ctx, "readFile('../../etc/passwd')"));
        assert!(
            message.contains("outside every granted read root"),
            "unexpected message: {message}"
        );
        assert!(
            message.contains("capabilities.fs.read"),
            "the denial must name the manifest key: {message}"
        );
    }

    #[test]
    fn a_read_without_a_grant_reports_the_missing_capability() {
        let message = with_host(|ctx| error_of(ctx, "readFile('items.json')"));
        assert!(
            message.contains("is not granted") && message.contains("capabilities.fs.read"),
            "unexpected message: {message}"
        );
    }

    #[test]
    fn local_storage_is_denied_without_the_capability() {
        let directory = TempDir::new();
        set_storage_path(directory.path().join("storage.json"));

        let message = with_host(|ctx| error_of(ctx, "__storage_get(false, 'theme')"));
        assert!(
            message.contains("capabilities.storage"),
            "unexpected message: {message}"
        );
    }

    /// `sessionStorage` never leaves memory, so there is nothing to grant.
    #[test]
    fn session_storage_needs_no_capability() {
        with_host(|ctx| {
            ctx.eval::<(), _>("__storage_set(true, 'theme', 'dark')")
                .expect("session storage is ungated");
            let value: String = ctx
                .eval("__storage_get(true, 'theme')")
                .expect("reading it back");
            assert_eq!(value, "dark");
        });
    }

    #[test]
    fn local_storage_round_trips_a_string() {
        let directory = TempDir::new();
        let file = directory.path().join("storage.json");
        crate::capability::install(Capabilities::new().storage(true));
        set_storage_path(file.clone());

        with_host(|ctx| {
            // `setItem` converts values to strings. Use `JSON.stringify` to
            // preserve the object's structure.
            ctx.eval::<(), _>(
                "__storage_set(false, 'window', JSON.stringify({ title: 'Notes', size: [640, 480] }))",
            )
            .expect("storing a serialized object");

            let title: String = ctx
                .eval("JSON.parse(__storage_get(false, 'window')).title")
                .expect("reading it back");
            assert_eq!(title, "Notes");

            assert!(
                ctx.eval::<Option<String>, _>("__storage_get(false, 'missing')")
                    .expect("an unset key")
                    .is_none(),
                "an unset key is null, which is what getItem promises"
            );

            let length: usize = ctx
                .eval("__storage_length(false)")
                .expect("reading the length");
            assert_eq!(length, 1);
        });

        // `setItem` and `getItem` use the cache synchronously. Writing to disk
        // requires an executor, so `tests/fs.rs` covers persistence.
        let _ = file;
    }

    #[test]
    fn local_storage_forgets_a_removed_key() {
        let directory = TempDir::new();
        crate::capability::install(Capabilities::new().storage(true));
        set_storage_path(directory.path().join("storage.json"));

        with_host(|ctx| {
            ctx.eval::<(), _>(
                "__storage_set(false, 'theme', 'dark'); __storage_remove(false, 'theme')",
            )
            .expect("setting then removing");
            let length: usize = ctx
                .eval("__storage_length(false)")
                .expect("reading the length");
            assert_eq!(length, 0);
        });
    }

    #[test]
    fn local_storage_clears_and_walks_its_keys() {
        let directory = TempDir::new();
        crate::capability::install(Capabilities::new().storage(true));
        set_storage_path(directory.path().join("storage.json"));

        with_host(|ctx| {
            ctx.eval::<(), _>("__storage_set(false, 'b', '2'); __storage_set(false, 'a', '1')")
                .expect("two keys");
            // Check insertion order with keys that would sort differently.
            let first: String = ctx.eval("__storage_key(false, 0)").expect("first key");
            let second: String = ctx.eval("__storage_key(false, 1)").expect("second key");
            assert_eq!((first.as_str(), second.as_str()), ("b", "a"));
            assert!(
                ctx.eval::<Option<String>, _>("__storage_key(false, 2)")
                    .expect("past the end")
                    .is_none(),
                "an index past the end is null, not an error"
            );

            ctx.eval::<(), _>("__storage_clear(false)").expect("clear");
            let length: usize = ctx.eval("__storage_length(false)").expect("length");
            assert_eq!(length, 0);
        });
    }

    #[test]
    fn the_clipboard_fails_cleanly_outside_a_host_call() {
        crate::capability::install(
            Capabilities::new()
                .clipboard_read(true)
                .clipboard_write(true),
        );

        let message = with_host(|ctx| error_of(ctx, "__clipboard_read_text()"));
        assert!(
            message.contains("needs a live host call"),
            "unexpected message: {message}"
        );
    }

    #[test]
    fn the_clipboard_denial_names_the_half_that_is_missing() {
        let message = with_host(|ctx| error_of(ctx, "__clipboard_write_text('x')"));
        assert!(
            message.contains("capabilities.clipboard.write"),
            "unexpected message: {message}"
        );
    }

    /// The clipboard and `open_url` belong to `cx`. Storage is available on
    /// `window` and through globals. Scripts log through `console`. None of
    /// these operations should appear as named exports of the GPUI modules.
    #[test]
    fn nothing_this_module_installs_is_a_named_export() {
        for name in [
            "store",
            "log",
            "clipboard",
            "open_url",
            "read_from_clipboard",
            "write_to_clipboard",
            "localStorage",
            "sessionStorage",
        ] {
            assert_eq!(
                super::super::module_exporting(name),
                None,
                "`{name}` no longer lives on a module; an export of it resolves to nothing"
            );
        }
    }

    #[test]
    fn open_url_takes_no_capability_and_fails_cleanly_outside_a_host_call() {
        // Like `Link`, `cx.open_url` needs no grant for an HTTP or HTTPS URL
        // with a host. It still needs a live host call.
        crate::capability::install(Capabilities::new());

        let message = with_host(|ctx| error_of(ctx, "__open_url('https://example.com/x')"));
        assert!(
            message.contains("needs a live host call"),
            "unexpected message: {message}"
        );
        assert!(
            !message.contains("capabilities"),
            "open_url must not ask for a grant: {message}"
        );
    }

    #[test]
    fn logging_needs_no_capability_and_takes_extra_arguments() {
        with_host(|ctx| {
            ctx.eval::<(), _>("console.info('loaded', 3, { ok: true })")
                .expect("logging is always available");
        });
    }

    #[test]
    fn logging_a_sparse_huge_array_is_safely_unprintable() {
        with_host(|ctx| {
            ctx.eval::<(), _>(
                "const values = []; values.length = 0xffffffff; console.info(values)",
            )
            .expect("logging an oversized value must not panic or require a capability");
        });
    }

    #[test]
    fn readdir_budget_rejects_entry_and_name_aggregate_overflow() {
        let entry_error =
            check_readdir_budget(MAX_READDIR_ENTRIES, 1).expect_err("entry limit must reject");
        assert!(entry_error.to_string().contains("entry"));

        let name_error = check_readdir_budget(0, MAX_READDIR_NAME_BYTES + 1)
            .expect_err("name-byte limit must reject");
        assert!(name_error.to_string().contains("name-byte"));
    }
}
