//! Settings live in a flat JSON object. A [`crate::policy::Policy`] owns the
//! store, and the host finds the current policy through [`crate::scope`].
//!
//! The host reads the settings file when it sets the storage path. A script
//! can read settings during `render`, so reads use an in-memory cache. Changes
//! update the cache and the host writes them to disk in the background.
//!
//! # Write order
//!
//! Each mutation increments [`Storage::revision`]. The store allows one write
//! at a time and records which revision reached disk. This lets it distinguish
//! two cases:
//!
//! - If the script changes a value during a write, the new revision still
//!   needs a write when the current one finishes.
//! - If the script calls `flush`, it waits for its revision instead of
//!   starting a competing write.

use std::path::{Path, PathBuf};

use serde_json::Value as Json;

const MAX_STORE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_STORE_KEYS: usize = 4096;
const MAX_STORE_VALUE_BYTES: usize = 1024 * 1024;
const MAX_FLUSH_WAITERS: usize = 1024;

/// Completes a `flush` with the result of its write. A boxed closure keeps the
/// store independent of script promises.
pub type Settle = Box<dyn FnOnce(Result<(), String>)>;

/// A callback with a known result. Run it after releasing the store borrow
/// because resolving `flush` can call `localStorage.setItem` again.
pub type Wake = Box<dyn FnOnce()>;

pub struct Storage {
    pub(crate) path: PathBuf,
    /// `localStorage` persists to disk. `sessionStorage` uses the same API but
    /// keeps the data in memory.
    persisted: bool,
    values: Option<serde_json::Map<String, Json>>,
    /// Cache the initial read so the first script call doesn't need file I/O.
    pub(crate) warm: Option<Result<serde_json::Map<String, Json>, String>>,
    /// The version of what is in memory. Bumped by every mutation.
    revision: u64,
    /// The highest revision known to have reached the disk.
    written: u64,
    /// The revision being written. Concurrent writes would share `<path>.tmp`,
    /// and the older revision could overwrite the newer one.
    in_flight: Option<u64>,
    /// A failed revision stays dirty. Wait for a new mutation or an explicit
    /// `flush` before retrying to avoid a tight loop.
    failed: Option<u64>,
    /// `flush` callers, each waiting for a revision.
    waiting: Vec<(u64, Settle)>,
    /// Waiters that an encode failure settled, parked for the driver to collect.
    stalled: Vec<Wake>,
}

/// A pending write and its revision. The host supplies the executor, so the
/// store returns the write for the host to schedule.
pub struct PendingWrite {
    revision: u64,
    path: PathBuf,
    body: Vec<u8>,
}

impl PendingWrite {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn into_parts(self) -> (PathBuf, Vec<u8>) {
        (self.path, self.body)
    }
}

impl Storage {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            persisted: true,
            values: None,
            warm: None,
            revision: 0,
            written: 0,
            in_flight: None,
            failed: None,
            waiting: Vec::new(),
            stalled: Vec::new(),
        }
    }

    /// Creates an empty `sessionStorage` store that lasts at most until the
    /// process exits.
    pub fn in_memory() -> Self {
        Self {
            values: Some(serde_json::Map::new()),
            persisted: false,
            ..Self::new(PathBuf::new())
        }
    }

    /// Uses the startup read on first access, or loads the file if needed. A
    /// missing file means the store is empty. Report malformed data rather
    /// than silently discarding the user's settings.
    pub fn values(&mut self) -> Result<&mut serde_json::Map<String, Json>, String> {
        if self.values.is_none() {
            // Use the read from [`set_storage_path`] if available. A store
            // created directly can load on first access.
            let loaded = match self.warm.take() {
                Some(loaded) => loaded,
                None => self.load(),
            };
            self.values = Some(loaded?);
        }
        Ok(self.values.as_mut().expect("just populated"))
    }

    /// Records a change. The host calls [`Storage::begin_write`] afterward to
    /// start writing the new revision to disk.
    pub fn touch(&mut self) {
        self.revision += 1;
    }

    pub fn set(&mut self, key: String, value: Json) -> Result<(), String> {
        let value_size = serde_json::to_vec(&value)
            .map_err(|error| format!("cannot encode store value `{key}`: {error}"))?
            .len();
        if value_size > MAX_STORE_VALUE_BYTES {
            return Err(format!(
                "store value `{key}` is {value_size} bytes, over the \
                 {MAX_STORE_VALUE_BYTES}-byte per-value limit"
            ));
        }

        let mut candidate = self.values()?.clone();
        candidate.insert(key, value);
        validate_values(&candidate)?;
        self.values = Some(candidate);
        self.touch();
        Ok(())
    }

    /// Returns whether the store has changes to write to disk.
    pub fn is_dirty(&self) -> bool {
        // An in-memory store has nothing to flush.
        self.persisted && self.revision > self.written
    }

    /// Reads the settings file. A missing file means an empty store, but
    /// malformed data returns an error.
    pub fn load(&self) -> Result<serde_json::Map<String, Json>, String> {
        match std::fs::File::open(&self.path) {
            Ok(mut file) => {
                use std::io::Read as _;
                let size = file
                    .metadata()
                    .map_err(|error| format!("cannot read `{}`: {error}", self.path.display()))?
                    .len();
                if size > MAX_STORE_BYTES {
                    return Err(store_too_large(&self.path, size));
                }
                let mut bytes = Vec::with_capacity(size as usize);
                file.by_ref()
                    .take(MAX_STORE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|error| format!("cannot read `{}`: {error}", self.path.display()))?;
                if bytes.len() as u64 > MAX_STORE_BYTES {
                    return Err(store_too_large(&self.path, bytes.len() as u64));
                }
                let values = serde_json::from_slice(&bytes).map_err(|error| {
                    format!(
                        "`{}` is not a valid store file: {error}",
                        self.path.display()
                    )
                })?;
                validate_values(&values)?;
                Ok(values)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(serde_json::Map::new())
            }
            Err(error) => Err(format!("cannot read `{}`: {error}", self.path.display())),
        }
    }

    /// Prepares a write if one is due and none is in progress. Encode on this
    /// thread so only the bytes and file path need to leave it.
    pub fn begin_write(&mut self) -> Option<PendingWrite> {
        if self.in_flight.is_some() || !self.is_dirty() || self.failed == Some(self.revision) {
            return None;
        }

        let revision = self.revision;
        match self.encode() {
            Ok(Some(body)) => {
                self.in_flight = Some(revision);
                Some(PendingWrite {
                    revision,
                    path: self.path.clone(),
                    body,
                })
            }
            // No values have been loaded, so there's nothing to write. Mark
            // this revision as written so `flush` needn't wait.
            Ok(None) => {
                self.written = revision;
                None
            }
            Err(error) => {
                tracing::error!("{error}");
                // Fail the waiters instead of retrying the same encoding.
                self.written = revision;
                self.stalled = self.settle_up_to(revision, &Err(error));
                None
            }
        }
    }

    /// Collects the waiters left by an encoding error.
    /// [`Storage::begin_write`] can return only a pending write, so the driver
    /// collects these waiters separately.
    #[must_use = "the waiters have to be settled once the store is no longer borrowed"]
    pub fn take_stalled(&mut self) -> Vec<Wake> {
        std::mem::take(&mut self.stalled)
    }

    /// Records the result of the write from [`Storage::begin_write`] and
    /// returns the `flush` callbacks to settle. Run them after releasing this
    /// borrow because they can call back into `localStorage.setItem`.
    #[must_use = "the waiters have to be settled once the store is no longer borrowed"]
    pub fn finish_write(&mut self, revision: u64, result: Result<(), String>) -> Vec<Wake> {
        if self.in_flight == Some(revision) {
            self.in_flight = None;
        }

        if let Err(error) = &result {
            // Report the error to anyone waiting for this revision or an
            // earlier one. A later write might include further changes.
            tracing::error!("the store could not be written: {error}");
            self.failed = Some(revision);
        } else {
            self.written = self.written.max(revision);
            if self.failed.is_some_and(|failed| failed <= revision) {
                self.failed = None;
            }
        }

        self.settle_up_to(revision, &result)
    }

    /// Releases a write that was never started, so the queue does not stall.
    pub fn abort_write(&mut self, revision: u64) {
        if self.in_flight == Some(revision) {
            self.in_flight = None;
        }
    }

    /// Queues a callback for the current revision. If the store is already up
    /// to date, return the callback for the caller to run after releasing this
    /// borrow, as in [`Storage::finish_write`].
    #[must_use = "an already-satisfied waiter still has to be settled"]
    pub fn wait(&mut self, settle: Settle) -> Result<Option<Settle>, String> {
        if !self.is_dirty() && self.in_flight.is_none() {
            return Ok(Some(settle));
        }
        if self.waiting.len() == MAX_FLUSH_WAITERS {
            return Err(format!(
                "localStorage.flush() exceeded the {MAX_FLUSH_WAITERS} pending-waiter limit"
            ));
        }
        if self.in_flight.is_none() && self.failed == Some(self.revision) {
            self.failed = None;
        }
        self.waiting.push((self.revision, settle));
        Ok(None)
    }

    pub fn ensure_waiter_capacity(&self) -> Result<(), String> {
        if self.is_dirty() && self.waiting.len() == MAX_FLUSH_WAITERS {
            return Err(format!(
                "localStorage.flush() exceeded the {MAX_FLUSH_WAITERS} pending-waiter limit"
            ));
        }
        Ok(())
    }

    fn settle_up_to(&mut self, revision: u64, outcome: &Result<(), String>) -> Vec<Wake> {
        let mut ready = Vec::new();
        let mut still_waiting = Vec::new();
        for (wanted, settle) in self.waiting.drain(..) {
            if wanted <= revision {
                let outcome = outcome.clone();
                ready.push(Box::new(move || settle(outcome)) as Wake);
            } else {
                still_waiting.push((wanted, settle));
            }
        }
        self.waiting = still_waiting;
        ready
    }

    fn encode(&self) -> Result<Option<Vec<u8>>, String> {
        let Some(values) = &self.values else {
            return Ok(None);
        };
        validate_values(values)?;
        serde_json::to_vec_pretty(values)
            .map(Some)
            .map_err(|error| format!("cannot encode the store: {error}"))
    }
}

fn validate_values(values: &serde_json::Map<String, Json>) -> Result<(), String> {
    if values.len() > MAX_STORE_KEYS {
        return Err(format!("store exceeded the {MAX_STORE_KEYS}-key limit"));
    }
    for (key, value) in values {
        let size = serde_json::to_vec(value)
            .map_err(|error| format!("cannot encode store value `{key}`: {error}"))?
            .len();
        if size > MAX_STORE_VALUE_BYTES {
            return Err(format!(
                "store value `{key}` is {size} bytes, over the \
                 {MAX_STORE_VALUE_BYTES}-byte per-value limit"
            ));
        }
    }
    // Persistence uses pretty JSON, so enforce the limit against the bytes
    // that will actually be written rather than a smaller compact estimate.
    let size = serde_json::to_vec_pretty(values)
        .map_err(|error| format!("cannot encode the store: {error}"))?
        .len() as u64;
    if size > MAX_STORE_BYTES {
        return Err(format!(
            "store is {size} bytes, over the {MAX_STORE_BYTES}-byte limit"
        ));
    }
    Ok(())
}

fn store_too_large(path: &Path, size: u64) -> String {
    format!(
        "store `{}` is {size} bytes, over the {MAX_STORE_BYTES}-byte limit",
        path.display()
    )
}

/// Writes a temporary file and renames it over the target. A crash during the
/// write leaves the previous settings intact.
///
/// This function runs on the background executor while the store stays on the
/// main thread.
pub fn persist(path: &Path, body: Vec<u8>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create `{}`: {error}", parent.display()))?;
    }

    let temporary = temporary_path(path);

    let result = write_private(&temporary, &body)
        .map_err(|error| format!("cannot write `{}`: {error}", temporary.display()))
        .and_then(|()| {
            replace_file(&temporary, path)
                .map_err(|error| format!("cannot write `{}`: {error}", path.display()))
        })
        .and_then(|()| sync_parent(path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn temporary_path(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut temporary = path.as_os_str().to_os_string();
    temporary.push(format!(
        ".tmp.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(temporary)
}

#[cfg(unix)]
fn sync_parent(path: &Path) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::File::open(parent)
        .and_then(|directory| directory.sync_all())
        .map_err(|error| format!("cannot sync `{}`: {error}", parent.display()))
}

#[cfg(not(unix))]
fn sync_parent(_: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn replace_file(temporary: &Path, path: &Path) -> std::io::Result<()> {
    std::fs::rename(temporary, path)
}

#[cfg(target_os = "windows")]
fn replace_file(temporary: &Path, path: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows::{
        Win32::Storage::FileSystem::{
            MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
        },
        core::PCWSTR,
    };

    let temporary = temporary
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    let path = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();

    unsafe {
        MoveFileExW(
            PCWSTR(temporary.as_ptr()),
            PCWSTR(path.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
        .map_err(std::io::Error::other)
    }
}

#[cfg(unix)]
fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::{
        fs::OpenOptions,
        io::Write as _,
        os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _},
    };

    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(body)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, body: &[u8]) -> std::io::Result<()> {
    use std::{fs::OpenOptions, io::Write as _};

    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(body)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use super::*;

    fn store() -> Storage {
        let mut store = Storage::new(std::env::temp_dir().join("gpui-shell-store-test.json"));
        store.warm = Some(Ok(serde_json::Map::new()));
        // Populate the cache so `encode` has a value to write.
        store.values().expect("the warm read succeeds");
        store
    }

    #[cfg(unix)]
    #[test]
    fn persisted_store_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory =
            std::env::temp_dir().join(format!("gpui-shell-private-store-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("test directory");
        let path = directory.join("store.json");
        persist(&path, br#"{"token":"secret"}"#.to_vec()).expect("persist private store");

        let mode = std::fs::metadata(&path)
            .expect("store metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "store files may contain OAuth tokens");

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn persist_replaces_an_existing_store() {
        let directory =
            std::env::temp_dir().join(format!("gpui-shell-replace-store-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("test directory");
        let path = directory.join("store.json");

        persist(&path, br#"{"revision":1}"#.to_vec()).expect("first persist");
        persist(&path, br#"{"revision":2}"#.to_vec()).expect("replacement persist");

        assert_eq!(
            std::fs::read(&path).expect("persisted store"),
            br#"{"revision":2}"#
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn concurrent_persists_use_distinct_temporary_paths() {
        let path = Path::new("settings.json");
        let first = temporary_path(path);
        let second = temporary_path(path);

        assert_ne!(first, second);
        assert_eq!(first.parent(), path.parent());
        assert_eq!(second.parent(), path.parent());
    }

    /// A dirty flag alone can't distinguish a pending change from the revision
    /// being written.
    #[test]
    fn a_mutation_during_a_write_is_written_by_the_next_one() {
        let mut store = store();

        store.touch();
        let first = store.begin_write().expect("the first write");
        assert_eq!(first.revision(), 1);

        // Make another change before the first write finishes.
        store.touch();
        assert!(
            store.begin_write().is_none(),
            "a second write must not run beside the first"
        );

        assert!(store.finish_write(1, Ok(())).is_empty());
        let second = store
            .begin_write()
            .expect("the change made during the write");
        assert_eq!(second.revision(), 2);
    }

    #[test]
    fn a_store_with_nothing_left_to_write_starts_no_write() {
        let mut store = store();
        assert!(store.begin_write().is_none());

        store.touch();
        let pending = store.begin_write().expect("the write");
        assert!(store.finish_write(pending.revision(), Ok(())).is_empty());
        assert!(!store.is_dirty());
        assert!(store.begin_write().is_none());
    }

    /// `flush` waits for the current revision to reach disk instead of
    /// starting a second write.
    #[test]
    fn flush_waits_for_the_write_in_flight_rather_than_racing_it() {
        let mut store = store();
        store.touch();
        let pending = store.begin_write().expect("the write");

        let settled = Rc::new(Cell::new(None));
        let record = settled.clone();
        assert!(
            store
                .wait(Box::new(move |outcome| record.set(Some(outcome))))
                .expect("within waiter limit")
                .is_none(),
            "a flush with a write in flight has to wait"
        );
        assert!(settled.take().is_none(), "nothing has reached the disk yet");

        let woken = store.finish_write(pending.revision(), Ok(()));
        assert_eq!(woken.len(), 1);
        for wake in woken {
            wake();
        }
        assert_eq!(settled.take(), Some(Ok(())));
    }

    #[test]
    fn flush_resolves_at_once_when_the_disk_is_already_current() {
        let mut store = store();
        let settle = store.wait(Box::new(|_| {})).expect("within waiter limit");
        assert!(settle.is_some(), "nothing to wait for");
    }

    #[test]
    fn a_failed_write_rejects_the_flush_that_was_waiting_for_it() {
        let mut store = store();
        store.touch();
        let pending = store.begin_write().expect("the write");

        let settled = Rc::new(Cell::new(None));
        let record = settled.clone();
        assert!(
            store
                .wait(Box::new(move |outcome| record.set(Some(outcome))))
                .expect("within waiter limit")
                .is_none()
        );

        for wake in store.finish_write(pending.revision(), Err("disk is full".to_owned())) {
            wake();
        }
        assert_eq!(settled.take(), Some(Err("disk is full".to_owned())));

        // The failed revision stays dirty. Don't retry automatically.
        assert!(store.is_dirty());
        assert!(
            store.begin_write().is_none(),
            "the failed revision should park until new intent retries it"
        );

        // Another change allows a new write.
        store.touch();
        assert_eq!(
            store
                .begin_write()
                .expect("the later mutation retries")
                .revision(),
            2
        );
    }

    /// Abandoning a write must not block later writes.
    #[test]
    fn an_abandoned_write_releases_the_queue() {
        let mut store = store();
        store.touch();
        let pending = store.begin_write().expect("the write");
        store.abort_write(pending.revision());

        assert!(store.begin_write().is_some(), "the queue has to move again");
    }

    #[test]
    fn warm_load_refuses_an_oversized_store() {
        let directory =
            std::env::temp_dir().join(format!("gpui-shell-oversized-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("directory");
        let path = directory.join("store.json");
        let file = std::fs::File::create(&path).expect("store");
        file.set_len(MAX_STORE_BYTES + 1).expect("sparse store");

        let error = Storage::new(path)
            .load()
            .expect_err("oversized store must fail");
        assert!(
            error.contains("store") && error.contains("limit"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn warm_load_validates_key_count_and_value_size() {
        let directory = std::env::temp_dir().join(format!(
            "gpui-shell-invalid-store-shape-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("directory");
        let path = directory.join("store.json");

        let too_many: serde_json::Map<String, Json> = (0..=MAX_STORE_KEYS)
            .map(|index| (index.to_string(), Json::Bool(true)))
            .collect();
        std::fs::write(
            &path,
            serde_json::to_vec(&too_many).expect("encode fixture"),
        )
        .expect("write fixture");
        let error = Storage::new(path.clone()).load().expect_err("key limit");
        assert!(error.contains("key limit"), "{error}");

        let oversized = serde_json::json!({
            "huge": "x".repeat(MAX_STORE_VALUE_BYTES + 1)
        });
        std::fs::write(
            &path,
            serde_json::to_vec(&oversized).expect("encode fixture"),
        )
        .expect("write fixture");
        let error = Storage::new(path).load().expect_err("value limit");
        assert!(error.contains("per-value limit"), "{error}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn store_rejects_too_many_keys_and_an_oversized_value() {
        let mut many_keys = store();
        for index in 0..MAX_STORE_KEYS {
            many_keys
                .set(index.to_string(), Json::Bool(true))
                .expect("within key limit");
        }
        let error = many_keys
            .set("one-too-many".into(), Json::Bool(true))
            .expect_err("key limit");
        assert!(error.contains("key limit"), "{error}");

        let mut store = store();
        let error = store
            .set(
                "huge".into(),
                Json::String("x".repeat(MAX_STORE_VALUE_BYTES + 1)),
            )
            .expect_err("value limit");
        assert!(error.contains("per-value limit"), "{error}");
    }

    #[test]
    fn encoded_store_aggregate_is_bounded() {
        let values = (0..MAX_STORE_KEYS)
            .map(|index| (index.to_string(), Json::String("x".repeat(2048))))
            .collect();
        let error = validate_values(&values).expect_err("aggregate limit must reject");
        assert!(
            error.contains("store is") && error.contains("byte limit"),
            "{error}"
        );
    }

    #[test]
    fn flush_waiters_are_bounded() {
        let mut store = store();
        store.touch();
        for _ in 0..MAX_FLUSH_WAITERS {
            assert!(
                store
                    .wait(Box::new(|_| {}))
                    .expect("within limit")
                    .is_none()
            );
        }
        let error = match store.wait(Box::new(|_| {})) {
            Err(error) => error,
            Ok(_) => panic!("waiter limit must reject"),
        };
        assert!(error.contains("pending-waiter limit"), "{error}");
    }
}
