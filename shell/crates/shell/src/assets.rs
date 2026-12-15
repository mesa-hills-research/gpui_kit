//! `svg("icons/check.svg")` loads an asset relative to the application root.
//! Applications can bundle icons but cannot use `svg` to read images outside
//! their directory. A missing asset reports the path the runtime tried.
//!
//! By contrast, `import "./counter.js"` resolves relative to the importing
//! file. The runtime does not know which module called `svg`, so it cannot
//! resolve assets relative to that module.

use std::{
    borrow::Cow,
    cell::RefCell,
    collections::{HashSet, VecDeque},
    path::PathBuf,
};

use cap_std::{ambient_authority, fs::Dir};
use gpui::{AssetSource, SharedString};

const MAX_ASSET_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ASSET_LIST_ENTRIES: usize = 10_000;
const MAX_ASSET_LIST_NAME_BYTES: usize = 1024 * 1024;
const MAX_REPORTED_MISSING_ASSETS: usize = 256;

/// Serves files from one application directory.
#[derive(Clone, Debug)]
pub struct AppAssets {
    root: PathBuf,
}

impl AppAssets {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &PathBuf {
        &self.root
    }

    /// Opens the application directory and returns the path relative to it.
    /// Reject paths like `../..` before opening the asset. A lexical check
    /// alone cannot prevent a symlink from pointing outside the root or
    /// changing between validation and the read. Use a directory handle that
    /// confines access to the root, as `fs` does.
    fn resolve(&self, path: &str) -> Option<(Dir, PathBuf)> {
        let mut resolved = PathBuf::new();
        for component in std::path::Path::new(path).components() {
            match component {
                // Reject every parent component here so the error can identify
                // the application directory as the boundary.
                std::path::Component::ParentDir => return None,
                std::path::Component::CurDir | std::path::Component::RootDir => {}
                other => resolved.push(other),
            }
        }
        if resolved.as_os_str().is_empty() {
            return None;
        }

        let dir = Dir::open_ambient_dir(&self.root, ambient_authority()).ok()?;
        Some((dir, resolved))
    }
}

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let Some((dir, resolved)) = self.resolve(path) else {
            anyhow::bail!("`{path}` is outside the application directory");
        };

        match dir.open(&resolved) {
            Ok(mut file) => {
                use std::io::Read as _;

                let size = file.metadata()?.len();
                if size > MAX_ASSET_BYTES {
                    anyhow::bail!(
                        "asset `{path}` is {size} bytes, over the {MAX_ASSET_BYTES}-byte limit"
                    );
                }
                let mut bytes = Vec::with_capacity(size as usize);
                file.by_ref()
                    .take(MAX_ASSET_BYTES + 1)
                    .read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_ASSET_BYTES {
                    anyhow::bail!("asset `{path}` grew over the {MAX_ASSET_BYTES}-byte limit");
                }
                Ok(Some(Cow::Owned(bytes)))
            }
            // GPUI may request an optional asset, so a missing file shouldn't
            // fail the frame. Report each missing path once rather than on
            // every paint.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                report_missing(path, &self.root.join(&resolved));
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let Some((dir, resolved)) = self.resolve(path) else {
            return Ok(Vec::new());
        };

        let mut names = Vec::new();
        let mut name_bytes = 0;
        let listing = match dir.read_dir(&resolved) {
            Ok(listing) => listing,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        for entry in listing {
            let name = entry?.file_name().to_string_lossy().into_owned();
            name_bytes += name.len();
            check_asset_list_budget(names.len(), name_bytes)
                .map_err(|error| anyhow::anyhow!("asset list `{path}` {error}"))?;
            names.push(SharedString::from(name));
        }
        names.sort();
        Ok(names)
    }
}

fn check_asset_list_budget(entries: usize, name_bytes: usize) -> Result<(), &'static str> {
    if entries == MAX_ASSET_LIST_ENTRIES {
        return Err("exceeded its entry limit");
    }
    if name_bytes > MAX_ASSET_LIST_NAME_BYTES {
        return Err("exceeded its name-byte limit");
    }
    Ok(())
}

#[derive(Default)]
struct MissingAssetReports {
    paths: HashSet<String>,
    order: VecDeque<String>,
}

impl MissingAssetReports {
    fn insert(&mut self, path: String) -> bool {
        if self.paths.contains(&path) {
            return false;
        }
        if self.paths.len() == MAX_REPORTED_MISSING_ASSETS
            && let Some(oldest) = self.order.pop_front()
        {
            self.paths.remove(&oldest);
        }
        self.order.push_back(path.clone());
        self.paths.insert(path)
    }

    #[cfg(test)]
    fn clear(&mut self) {
        self.paths.clear();
        self.order.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.paths.len()
    }
}

thread_local! {
    static REPORTED: RefCell<MissingAssetReports> = RefCell::new(MissingAssetReports::default());
}

fn report_missing(requested: &str, resolved: &std::path::Path) {
    let first_time = REPORTED.with(|reported| reported.borrow_mut().insert(requested.to_owned()));
    if first_time {
        tracing::warn!(
            "asset `{requested}` was not found at {}; asset paths resolve against the \
             application directory, not against the file that asked for them",
            resolved.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("gpui-shell-assets-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("app")).expect("an application");
        base
    }

    #[test]
    fn traversal_is_refused() {
        let base = sandbox("traversal");
        let assets = AppAssets::new(base.join("app"));

        assert!(assets.resolve("../secret.svg").is_none());
        let (_, path) = assets.resolve("icons/check.svg").expect("a path inside");
        assert_eq!(path, PathBuf::from("icons/check.svg"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_missing_asset_is_not_an_error() {
        let assets = AppAssets::new(std::env::temp_dir());
        assert!(assets.load("definitely-not-here.svg").unwrap().is_none());
    }

    #[test]
    fn missing_asset_report_history_is_bounded() {
        REPORTED.with(|reported| {
            let mut reported = reported.borrow_mut();
            reported.clear();
            for index in 0..257 {
                reported.insert(format!("missing-{index}.svg"));
            }
            assert!(!reported.insert("missing-256.svg".to_owned()));
            assert!(reported.insert("missing-0.svg".to_owned()));
            assert!(
                reported.len() <= MAX_REPORTED_MISSING_ASSETS,
                "kept {} paths",
                reported.len()
            );
        });
    }

    #[test]
    fn an_oversized_asset_is_refused_before_it_is_buffered() {
        let base = sandbox("oversized");
        let path = base.join("app/huge.svg");
        let file = std::fs::File::create(&path).expect("asset");
        file.set_len(MAX_ASSET_BYTES + 1).expect("sparse asset");

        let error = AppAssets::new(base.join("app"))
            .load("huge.svg")
            .expect_err("oversized asset must fail");
        assert!(error.to_string().contains("asset") && error.to_string().contains("limit"));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn asset_lists_bound_entries_and_aggregate_name_bytes() {
        assert!(check_asset_list_budget(MAX_ASSET_LIST_ENTRIES, 1).is_err());
        assert!(check_asset_list_budget(0, MAX_ASSET_LIST_NAME_BYTES + 1).is_err());
    }

    /// An asset path may be inside the application directory but point outside
    /// it through a symlink. The directory handle enforces the restriction
    /// when the shell reads the asset.
    #[test]
    #[cfg(unix)]
    fn an_asset_behind_a_symlink_is_refused() {
        let base = sandbox("symlink");
        let root = base.join("app");
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).expect("somewhere outside");
        std::fs::write(outside.join("secret.svg"), b"secret").expect("a secret");
        std::fs::write(root.join("real.svg"), b"real").expect("an asset");
        std::os::unix::fs::symlink(&outside, root.join("icons")).expect("a symlink");

        let assets = AppAssets::new(root);

        assert!(
            assets.load("icons/secret.svg").is_err(),
            "an asset was read through a symlink out of the application directory"
        );
        assert_eq!(
            assets
                .load("real.svg")
                .expect("an ordinary asset")
                .expect("its bytes")
                .as_ref(),
            b"real"
        );
        assert!(assets.resolve("../outside/secret.svg").is_none());

        let _ = std::fs::remove_dir_all(&base);
    }
}
