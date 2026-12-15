//! Hot reload keeps the window and the [`Entity<ScriptView>`] in place.
//! [`ShellRuntime::watch`] watches the application directory and replaces the
//! script object when the source changes (`docs/gpui-shell.md` §21.2):
//!
//! ```text
//! a source file changes → debounce 200 ms → re-evaluate the module →
//! construct a new view instance → swap the object in and notify
//! ```
//!
//! If the module or constructor throws, the caller gets an error and the
//! previous view keeps running (§21.1). A successful reload starts with the
//! new constructor's state. It doesn't restore serialized state from the old
//! instance.
//!
//! Reloading requests a repaint, so call it from an event, a task, or a host
//! timer outside any script scope. A reload during rendering or layout would
//! change the view while GPUI is building the element tree. [`crate::scope`]
//! lets the watcher reject those calls.
//!
//! # Polling for changes
//!
//! The watcher uses [`ShellRuntime`] independently of the script engine. It
//! polls every 250 ms instead of depending on `notify`. Each scan reads
//! metadata once per source file, so large trees cost more to watch. A change
//! that preserves the file count, total size, and latest modification time
//! goes undetected. A filesystem event listener could catch renames and atomic
//! replacements sooner without changing the [`ShellRuntime::watch`] API.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context as _, Result, bail};
use gpui::{AnyWindowHandle, App, Entity, Task, Window};

use crate::{
    engine::ShellRuntime,
    root::{ShellRoot, ToastLevel, ToastRequest},
    scope,
    view::ScriptView,
};

/// Wait for a pause between writes so a save that truncates, writes, and
/// renames a file doesn't trigger a reload halfway through.
const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(200);

/// Limit the depth of the scan in case the application includes a large
/// dependency tree.
const MAX_DEPTH: usize = 8;

/// Like [`MAX_DEPTH`], the source file limit bounds the work per poll.
const MAX_FILES: usize = 4096;

/// Only changes to files with these extensions trigger a reload.
const SOURCE_EXTENSIONS: [&str; 2] = ["js", "mjs"];

/// Skip these directories before reading their contents. The scanner skips
/// hidden entries separately.
const SKIPPED_DIRECTORIES: [&str; 2] = ["node_modules", "target"];

/// Reports a change once the source tree settles. The host decides whether to
/// reload and how to handle errors.
pub(crate) struct SourceWatcher {
    directory: PathBuf,
    debounce: Duration,
    /// The stamp reported by the last scan. A change is a difference from this.
    stamp: TreeStamp,
    /// Time of the most recent change in a burst. Each change restarts the
    /// debounce timer. `None` means there's nothing to report.
    changed_at: Option<Instant>,
}

impl SourceWatcher {
    /// Uses the current tree as the baseline so the first [`poll`] only
    /// reports changes since the watcher started.
    ///
    /// [`poll`]: Self::poll
    pub(crate) fn new(directory: PathBuf) -> Result<Self> {
        let stamp = scan(&directory)?;
        Ok(Self {
            directory,
            debounce: DEFAULT_DEBOUNCE,
            stamp,
            changed_at: None,
        })
    }

    /// Sets the quiet period before the watcher reports a change. Tests can
    /// use [`Duration::ZERO`] to report changes on the first [`poll`] that
    /// detects them.
    ///
    /// [`poll`]: Self::poll
    #[cfg(test)]
    pub(crate) fn with_debounce(mut self, window: Duration) -> Self {
        self.debounce = window;
        self
    }

    /// Returns `true` once per burst of changes, after a full debounce
    /// interval with no further changes.
    ///
    /// Deleting the directory leaves an empty tree. If a scan exceeds the
    /// source file limit, the watcher returns an error rather than tracking
    /// only part of the tree.
    pub(crate) fn poll(&mut self) -> Result<bool> {
        let stamp = scan(&self.directory)?;
        if stamp != self.stamp {
            self.stamp = stamp;
            self.changed_at = Some(Instant::now());
        }

        Ok(match self.changed_at {
            Some(at) if at.elapsed() >= self.debounce => {
                self.changed_at = None;
                true
            }
            _ => false,
        })
    }
}

/// Summarizes the source tree without storing a list of files on each poll.
///
/// - `newest` can detect an edit in place.
/// - `files` detects additions and deletions that change the count.
/// - `bytes` catches size changes even on filesystems with coarse timestamps
///   or when tests write twice in quick succession.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct TreeStamp {
    newest: Option<SystemTime>,
    files: usize,
    bytes: u64,
}

/// Treat a missing or unreadable directory as empty. A checkout or move may
/// temporarily remove it while the watcher is running.
fn scan(directory: &Path) -> Result<TreeStamp> {
    scan_with_limit(directory, MAX_FILES)
}

fn scan_with_limit(directory: &Path, max_files: usize) -> Result<TreeStamp> {
    let mut stamp = TreeStamp::default();
    let mut pending = vec![(directory.to_path_buf(), 0usize)];

    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };

        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                continue;
            }

            // `DirEntry::file_type` identifies symlinks without following
            // them. Skip them so a cycle cannot hang the poll.
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_dir() {
                if depth < MAX_DEPTH && !SKIPPED_DIRECTORIES.contains(&name.as_ref()) {
                    pending.push((entry.path(), depth + 1));
                }
                continue;
            }

            if !file_type.is_file() || !is_source(&name) {
                continue;
            }

            let Ok(metadata) = entry.metadata() else {
                continue;
            };

            if stamp.files >= max_files {
                bail!(
                    "source watch for `{}` exceeds the {max_files}-file limit",
                    directory.display()
                );
            }

            stamp.files += 1;
            stamp.bytes = stamp.bytes.saturating_add(metadata.len());
            if let Ok(modified) = metadata.modified() {
                stamp.newest = Some(match stamp.newest {
                    Some(newest) => newest.max(modified),
                    None => modified,
                });
            }
        }
    }

    Ok(stamp)
}

/// Whether a file name is script source the runtime would evaluate.
fn is_source(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| SOURCE_EXTENSIONS.contains(&extension))
}

/// Time between scans of the application directory.
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(250);

/// A running source watcher.
///
/// Drop the handle to stop watching, for example when unmounting a panel. The
/// watcher also stops if it loses the runtime or view, or if it can't reach
/// the window to reload.
#[must_use = "dropping the handle stops the watcher; use `.forget()` to keep it running"]
pub struct Watcher {
    task: Option<Task<()>>,
}

impl Watcher {
    /// Watches `view` for changes to the application's source.
    ///
    /// The host decides when to start watching. The CLI supports `--watch`,
    /// and an embedded host can guard the call with
    /// `#[cfg(debug_assertions)]`. The watcher holds weak references to the
    /// runtime and view.
    ///
    /// If a reload fails, the watcher keeps the last working view, logs the
    /// error through tracing, and shows a toast if the host mounted a
    /// [`ShellRoot`].
    pub(crate) fn start(
        runtime: &Rc<ShellRuntime>,
        view: &Entity<ScriptView>,
        directory: PathBuf,
        entry: impl Into<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self> {
        if !Rc::ptr_eq(&view.read(cx).runtime(), runtime) {
            bail!("this ScriptView belongs to a different gpui-shell runtime");
        }
        let entry = entry.into();
        let handle = window.window_handle();
        let mut watcher = SourceWatcher::new(directory.clone())?;
        let runtime = Rc::downgrade(runtime);
        let view = view.downgrade();

        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;

                // Even with a depth limit of 8 and a 4,096-file limit, reading
                // metadata every 250 ms can stall the UI on a slow filesystem.
                // Run the scan in the background.
                let (changed, scanned) = cx
                    .background_executor()
                    .spawn(async move {
                        let changed = watcher.poll();
                        (changed, watcher)
                    })
                    .await;
                watcher = scanned;

                let (Some(runtime), Some(view)) = (runtime.upgrade(), view.upgrade()) else {
                    break;
                };

                let changed = match changed {
                    Ok(changed) => changed,
                    Err(error) => {
                        let message = format!("source watch stopped: {error:#}");
                        tracing::error!("{message}");
                        let _ = handle.update(cx, |_, window, cx| {
                            report_failure(handle, &message, window, cx);
                        });
                        break;
                    }
                };

                if !changed {
                    continue;
                }

                let reached = handle.update(cx, |_, window, cx| {
                    match reload(&runtime, &view, &directory, &entry, window, cx) {
                        Ok(()) => {
                            tracing::info!("reloaded {}", directory.display());
                            retract_failure(handle, window, cx);
                        }
                        // `{error:#}` includes the file and stage from the
                        // `anyhow` context chain.
                        Err(error) => {
                            let message = format!("{error:#}");
                            tracing::error!("reload failed: {message}");
                            report_failure(handle, &message, window, cx);
                        }
                    }
                });

                if reached.is_err() {
                    break;
                }
            }
        });

        Ok(Self { task: Some(task) })
    }

    /// Lets the watcher run for as long as the view does.
    pub fn forget(mut self) {
        if let Some(task) = self.task.take() {
            task.detach();
        }
    }
}

impl ShellRuntime {
    /// Starts watching an application mounted by [`Self::load`] or
    /// [`Self::try_load`].
    ///
    /// The root holds the resolved directory, manifest entry, and typed script
    /// view. The host doesn't need to repeat the metadata or downcast the
    /// content.
    ///
    /// This method reads the root, so call it through
    /// `AnyWindowHandle::update` or `App::update_window`. Avoid
    /// `WindowHandle::<ShellRoot>::update` because it borrows the root for the
    /// entire closure.
    pub fn watch(
        self: &Rc<Self>,
        root: &Entity<ShellRoot>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Watcher> {
        let (view, application_root, entry) = {
            let root = root.read(cx);
            let application = root
                .application()
                .context("this ShellRoot does not contain a loaded script application")?;
            (
                application.view.clone(),
                application.root.clone(),
                application.entry.clone(),
            )
        };
        if !Rc::ptr_eq(&view.read(cx).runtime(), self) {
            bail!("this ShellRoot belongs to a different gpui-shell runtime");
        }
        Watcher::start(self, &view, application_root, entry, window, cx)
    }

    /// Requests a snapshot rebuild after host state changes. Use this for
    /// applications mounted by [`Self::load`] or [`Self::try_load`].
    pub fn refresh(&self, root: &Entity<ShellRoot>, cx: &mut App) -> Result<()> {
        let view = root
            .read(cx)
            .application()
            .context("this ShellRoot does not contain a loaded script application")?
            .view
            .clone();
        if !std::ptr::eq(view.read(cx).runtime().as_ref(), self) {
            bail!("this ShellRoot belongs to a different gpui-shell runtime");
        }
        view.update(cx, |view, cx| view.refresh(cx));
        Ok(())
    }
}

/// The toast id, fixed so a repeated failure replaces the standing message
/// rather than stacking a column of them.
const RELOAD_TOAST: &str = "shell-reload";

/// Shows a reload error in the window if the host mounted a [`ShellRoot`]. The
/// caller logs the error in either case.
fn report_failure(handle: AnyWindowHandle, message: &str, window: &mut Window, cx: &mut App) {
    let Some(root) = handle.downcast::<ShellRoot>() else {
        return;
    };
    let _ = root.update(cx, |root, _, cx| {
        root.push_toast(
            ToastRequest::new("Reload failed")
                .with_description(message.to_owned())
                .with_level(ToastLevel::Error)
                .with_timeout(None)
                .with_id(RELOAD_TOAST),
            window,
            cx,
        );
    });
}

fn retract_failure(handle: AnyWindowHandle, window: &mut Window, cx: &mut App) {
    let Some(root) = handle.downcast::<ShellRoot>() else {
        return;
    };
    let _ = root.update(cx, |root, _, cx| {
        root.remove_toast(RELOAD_TOAST, cx);
    });
    let _ = window;
}

pub(crate) fn reload(
    runtime: &Rc<ShellRuntime>,
    view: &Entity<ScriptView>,
    directory: &Path,
    entry: &str,
    window: &mut Window,
    cx: &mut App,
) -> Result<()> {
    if let Some(phase) = scope::current_phase()
        && !phase.allows_notify()
    {
        bail!(
            "a reload was requested during the {} phase; reload from an event, \
             a task, or a host timer instead",
            phase.as_str()
        );
    }

    let policy = view.read(cx).policy();

    // Evaluate the module and construct the replacement before swapping views.
    // QuickJS reuses the context, so code that captured old definitions can
    // still reach them. ES modules can't be unloaded individually (§21.2).
    let loaded = {
        let (_scope, _) = scope::enter_with_runtime(
            runtime,
            window,
            cx,
            scope::ScopePhase::Task,
            Some(view.clone()),
            policy.clone(),
        );
        runtime
            .load_app(directory, entry)
            .with_context(|| format!("reloading {}", directory.display()))
            .and_then(|view_type| {
                runtime
                    .instantiate_for_view(&view_type, view.clone(), window, cx)
                    .with_context(|| format!("rebuilding the view from {}", directory.display()))
            })
    };

    let object = match loaded {
        Ok(object) => object,
        Err(error) => return Err(error),
    };

    let previous = view.read(cx).object().application_generation();
    let replacement = object.application_generation();
    if let Some(previous) = previous
        && replacement
            .as_ref()
            .is_none_or(|replacement| !Rc::ptr_eq(&previous, replacement))
    {
        runtime.release_application_generation(&previous, cx);
    }

    view.update(cx, |view, cx| {
        view.replace_object(object);
        cx.notify();
    });
    window.refresh();

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A unique directory under the system temporary directory. Dropping the
    /// tree removes it.
    struct TempTree(PathBuf);

    impl TempTree {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);

            let unique = format!(
                "gpui-shell-watch-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let path = std::env::temp_dir().join(unique);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("creating the temporary tree");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn write(&self, name: &str, contents: &str) {
            std::fs::write(self.0.join(name), contents).expect("writing a source file");
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn quiet_directory_reports_no_change() {
        let tree = TempTree::new("quiet");
        tree.write("main.js", "export default class {}\n");

        let mut watcher = SourceWatcher::new(tree.path().to_path_buf())
            .unwrap()
            .with_debounce(Duration::ZERO);

        assert!(!watcher.poll().unwrap());
        assert!(!watcher.poll().unwrap());
    }

    #[test]
    fn touched_file_reports_a_change_once() {
        let tree = TempTree::new("touched");
        tree.write("main.js", "export default class {}\n");

        let mut watcher = SourceWatcher::new(tree.path().to_path_buf())
            .unwrap()
            .with_debounce(Duration::ZERO);
        assert!(!watcher.poll().unwrap());

        tree.write("main.js", "export default class { render() {} }\n");
        assert!(watcher.poll().unwrap(), "an edited source file is a change");
        assert!(
            !watcher.poll().unwrap(),
            "the change is reported once, not per poll"
        );
    }

    #[test]
    fn non_source_file_is_ignored() {
        let tree = TempTree::new("non-source");
        tree.write("main.js", "export default class {}\n");

        let mut watcher = SourceWatcher::new(tree.path().to_path_buf())
            .unwrap()
            .with_debounce(Duration::ZERO);

        tree.write("README.md", "notes\n");
        assert!(!watcher.poll().unwrap());
    }

    #[test]
    fn debounce_window_suppresses_a_burst() {
        let tree = TempTree::new("burst");
        tree.write("main.js", "export default class {}\n");

        let window = Duration::from_millis(300);
        let mut watcher = SourceWatcher::new(tree.path().to_path_buf())
            .unwrap()
            .with_debounce(window);

        // An editor may save a module in several writes. Wait for the last one
        // before reloading.
        tree.write("main.js", "");
        assert!(!watcher.poll().unwrap());
        tree.write("main.js", "export default class { render() {} }\n");
        assert!(!watcher.poll().unwrap());
        tree.write("helper.js", "export const helper = 1;\n");
        assert!(!watcher.poll().unwrap());

        std::thread::sleep(window + Duration::from_millis(120));
        assert!(
            watcher.poll().unwrap(),
            "the settled burst reloads exactly once"
        );
        assert!(!watcher.poll().unwrap());
    }

    #[test]
    fn missing_directory_does_not_panic() {
        let tree = TempTree::new("missing");
        tree.write("main.js", "export default class {}\n");

        let mut watcher = SourceWatcher::new(tree.path().to_path_buf())
            .unwrap()
            .with_debounce(Duration::ZERO);
        assert!(!watcher.poll().unwrap());

        std::fs::remove_dir_all(tree.path()).expect("removing the tree");

        // Report the deletion once, not on every poll.
        assert!(watcher.poll().unwrap());
        assert!(!watcher.poll().unwrap());
    }

    #[test]
    fn never_existing_directory_is_quiet() {
        let path = std::env::temp_dir().join("gpui-shell-watch-does-not-exist");
        let mut watcher = SourceWatcher::new(path)
            .unwrap()
            .with_debounce(Duration::ZERO);

        assert!(!watcher.poll().unwrap());
        assert!(!watcher.poll().unwrap());
    }

    #[test]
    fn nested_sources_are_watched_and_hidden_entries_are_not() {
        let tree = TempTree::new("nested");
        tree.write("main.js", "export default class {}\n");
        std::fs::create_dir_all(tree.path().join("lib")).expect("creating a nested directory");
        std::fs::create_dir_all(tree.path().join(".cache")).expect("creating a hidden directory");

        let mut watcher = SourceWatcher::new(tree.path().to_path_buf())
            .unwrap()
            .with_debounce(Duration::ZERO);

        std::fs::write(tree.path().join(".cache/main.js"), "ignored\n").expect("writing");
        assert!(
            !watcher.poll().unwrap(),
            "hidden directories are not application source"
        );

        std::fs::write(tree.path().join("lib/helper.js"), "export const a = 1;\n")
            .expect("writing");
        assert!(watcher.poll().unwrap(), "a nested source file is watched");
    }

    #[test]
    fn an_oversized_source_tree_is_refused_instead_of_partially_watched() {
        let tree = TempTree::new("oversized");
        tree.write("a.js", "export const a = 1;\n");
        tree.write("b.js", "export const b = 2;\n");

        let error = scan_with_limit(tree.path(), 1).unwrap_err();
        assert!(
            error.to_string().contains("exceeds the 1-file limit"),
            "the refusal should tell the host why hot reload cannot start: {error:#}"
        );
    }

    #[test]
    fn non_source_files_do_not_count_toward_the_source_limit() {
        let tree = TempTree::new("source-limit-ignores-readme");
        tree.write("main.js", "export default class {}\n");
        tree.write("README.md", "application notes\n");

        let stamp = scan_with_limit(tree.path(), 1)
            .expect("one source plus a README should fit a one-source limit");
        assert_eq!(stamp.files, 1);
    }

    #[test]
    fn a_non_source_tree_fits_a_zero_source_limit() {
        let tree = TempTree::new("zero-source-limit");
        tree.write("README.md", "application notes\n");

        let stamp = scan_with_limit(tree.path(), 0)
            .expect("non-source files should not consume the source-file budget");
        assert_eq!(stamp.files, 0);
    }
}
