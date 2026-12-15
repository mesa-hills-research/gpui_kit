//! A script's permissions come from the host or a plugin manifest (§18.1).
//!
//! `Capabilities::default()` grants no file, process, network, persistent
//! storage, clipboard, or exit access. A plugin manifest has different
//! defaults. For example, a plugin can use its own storage unless the manifest
//! disables it.

use std::path::{Path, PathBuf};

use cap_std::{ambient_authority, fs::Dir};

/// Allows `Link.href`, `cx.open_url`, and links in `TextView` content to open
/// HTTP or HTTPS URLs with a host. Restrict the scheme so scripts can't invoke
/// arbitrary URI handlers registered on the desktop.
pub(crate) fn is_openable_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some()
    })
}

/// A capability grant. Private fields let the shell add capabilities without
/// breaking host code.
#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    read_roots: Vec<PathBuf>,
    write_roots: Vec<PathBuf>,
    execute: ExecuteGrant,
    network_hosts: Vec<String>,
    http_requests: Vec<HttpRequestGrant>,
    storage: bool,
    clipboard_read: bool,
    clipboard_write: bool,
    exit: bool,
}

/// HTTP access to one host restricted by scheme, effective port, method, and
/// path.
///
/// This grant is independent of [`Capabilities::network_hosts`]. A plugin can
/// read one REST resource without gaining TCP or WebSocket access to the same
/// host or permission to POST to another path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpRequestGrant {
    scheme: String,
    host: String,
    port: Option<u16>,
    methods: Vec<String>,
    paths: Vec<String>,
    path_prefixes: Vec<String>,
}

impl HttpRequestGrant {
    pub fn new<H, M, P, Q>(host: impl Into<String>, methods: H, paths: M, path_prefixes: P) -> Self
    where
        H: IntoIterator<Item = Q>,
        M: IntoIterator,
        M::Item: Into<String>,
        P: IntoIterator,
        P::Item: Into<String>,
        Q: Into<String>,
    {
        Self {
            scheme: "https".to_owned(),
            host: host.into().to_ascii_lowercase(),
            port: None,
            methods: methods
                .into_iter()
                .map(|method| method.into().to_ascii_uppercase())
                .collect(),
            paths: paths.into_iter().map(Into::into).collect(),
            path_prefixes: path_prefixes.into_iter().map(Into::into).collect(),
        }
    }

    /// Overrides the default HTTPS scheme for this grant.
    pub fn scheme(mut self, scheme: impl Into<String>) -> Self {
        self.scheme = scheme.into().to_ascii_lowercase();
        self
    }

    /// Restricts this grant to a non-default effective port.
    pub fn port(mut self, port: u16) -> Self {
        self.port = Some(port);
        self
    }

    fn allows(
        &self,
        scheme: &str,
        host: &str,
        port: Option<u16>,
        method: &str,
        path: &str,
    ) -> bool {
        self.scheme.eq_ignore_ascii_case(scheme)
            && self.host.eq_ignore_ascii_case(host)
            && effective_port(&self.scheme, self.port) == effective_port(scheme, port)
            && self
                .methods
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(method))
            && (self.paths.iter().any(|allowed| allowed == path)
                || self.path_prefixes.iter().any(|allowed| {
                    path == allowed
                        || path
                            .strip_prefix(allowed)
                            .is_some_and(|suffix| allowed.ends_with('/') || suffix.starts_with('/'))
                }))
    }
}

fn effective_port(scheme: &str, port: Option<u16>) -> Option<u16> {
    port.or_else(|| match scheme {
        "http" => Some(80),
        "https" => Some(443),
        _ => None,
    })
}

/// Which external commands a script may run.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ExecuteGrant {
    /// `os.execute` is unavailable.
    #[default]
    Denied,
    /// Only these command names may run.
    Allowed(Vec<String>),
    /// Any command may run. Shown to the user at the highest severity.
    Unrestricted,
}

impl Capabilities {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn read_roots(mut self, roots: impl IntoIterator<Item = PathBuf>) -> Self {
        self.read_roots = roots.into_iter().collect();
        self
    }

    pub fn write_roots(mut self, roots: impl IntoIterator<Item = PathBuf>) -> Self {
        self.write_roots = roots.into_iter().collect();
        self
    }

    pub fn execute(mut self, grant: ExecuteGrant) -> Self {
        self.execute = grant;
        self
    }

    pub fn network_hosts(mut self, hosts: impl IntoIterator<Item = String>) -> Self {
        self.network_hosts = hosts
            .into_iter()
            .map(|host| host.to_ascii_lowercase())
            .collect();
        self
    }

    pub fn http_requests(mut self, requests: impl IntoIterator<Item = HttpRequestGrant>) -> Self {
        self.http_requests = requests.into_iter().collect();
        self
    }

    pub fn storage(mut self, allowed: bool) -> Self {
        self.storage = allowed;
        self
    }

    pub fn clipboard_read(mut self, allowed: bool) -> Self {
        self.clipboard_read = allowed;
        self
    }

    pub fn clipboard_write(mut self, allowed: bool) -> Self {
        self.clipboard_write = allowed;
        self
    }

    /// Sets whether the script can ask its host to exit.
    pub fn exit(mut self, allowed: bool) -> Self {
        self.exit = allowed;
        self
    }

    pub fn may_exit(&self) -> bool {
        self.exit
    }

    pub fn has_storage(&self) -> bool {
        self.storage
    }

    pub fn is_clipboard_readable(&self) -> bool {
        self.clipboard_read
    }

    pub fn is_clipboard_writable(&self) -> bool {
        self.clipboard_write
    }

    pub fn execute_grant(&self) -> &ExecuteGrant {
        &self.execute
    }

    /// Returns whether the script has any filesystem write access. Operations
    /// like `os.remove` check this before resolving the path.
    pub fn has_write_access(&self) -> bool {
        !self.write_roots.is_empty()
    }

    pub fn has_read_access(&self) -> bool {
        !self.read_roots.is_empty()
    }

    pub fn may_run(&self, command: &str) -> bool {
        match &self.execute {
            ExecuteGrant::Denied => false,
            ExecuteGrant::Unrestricted => true,
            ExecuteGrant::Allowed(names) => names.iter().any(|name| name == command),
        }
    }

    pub fn may_reach(&self, host: &str) -> bool {
        self.network_hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
    }

    /// Returns whether a legacy unrestricted host grant or a scoped HTTP grant
    /// permits this request.
    pub fn may_request(
        &self,
        scheme: &str,
        host: &str,
        port: Option<u16>,
        method: &str,
        path: &str,
    ) -> bool {
        self.may_reach(host)
            || self
                .http_requests
                .iter()
                .any(|grant| grant.allows(scheme, host, port, method, path))
    }

    /// Returns an open directory and a path relative to it for a permitted
    /// file operation.
    ///
    /// The `fs` modules perform the operation through the `cap-std` directory
    /// handle. Checking a path and then opening it separately would let a
    /// symlink change the destination between the two steps. `Dir` enforces
    /// the directory boundary during the operation.
    pub(crate) fn open(&self, path: &Path, access: Access) -> Result<Grant, CapabilityError> {
        let roots = match access {
            Access::Read => &self.read_roots,
            Access::Write => &self.write_roots,
        };
        if roots.is_empty() {
            return Err(CapabilityError::NotGranted(access));
        }

        for root in roots {
            // Resolve any existing prefix even if the granted directory is
            // missing.
            let Some(resolved) = resolved_root(root) else {
                continue;
            };

            // `Dir` requires a relative path. Accept absolute paths only
            // within a granted root.
            let relative = if path.is_absolute() {
                // Resolve both paths the same way. For example, `/var` on
                // macOS links to `/private/var`.
                let normalized = resolved_root(path).unwrap_or_else(|| normalize(path));
                match normalized.strip_prefix(&resolved) {
                    Ok(relative) => relative.to_path_buf(),
                    Err(_) => continue,
                }
            } else {
                // Check traversal here so the error names the grant.
                let normalized = normalize(&resolved.join(path));
                match normalized.strip_prefix(&resolved) {
                    Ok(relative) => relative.to_path_buf(),
                    Err(_) => continue,
                }
            };

            // A write grant allows creating a missing directory, such as the
            // application's data directory on first use. A read grant doesn't.
            if access == Access::Write && !resolved.exists() {
                let _ = std::fs::create_dir_all(&resolved);
            }

            let Ok(dir) = Dir::open_ambient_dir(&resolved, ambient_authority()) else {
                continue;
            };

            // Use `.` instead of an empty relative path for operations on the
            // root itself, such as listing its contents.
            let relative = if relative.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                relative
            };

            return Ok(Grant { dir, relative });
        }

        Err(CapabilityError::OutsideRoots {
            path: path.to_path_buf(),
            access,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

impl Access {
    fn as_str(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum CapabilityError {
    NotGranted(Access),
    OutsideRoots { path: PathBuf, access: Access },
    ExecuteDenied(String),
    StorageDenied,
}

impl std::fmt::Display for CapabilityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CapabilityError::NotGranted(access) => write!(
                f,
                "filesystem {} is not granted; declare capabilities.fs.{} in the manifest",
                access.as_str(),
                access.as_str()
            ),
            CapabilityError::OutsideRoots { path, access } => write!(
                f,
                "`{}` is outside every granted {} root",
                path.display(),
                access.as_str()
            ),
            CapabilityError::ExecuteDenied(command) => write!(
                f,
                "running `{command}` is not granted; add it to capabilities.fs.execute in the manifest"
            ),
            CapabilityError::StorageDenied => {
                f.write_str("storage is not granted; set capabilities.storage to true")
            }
        }
    }
}

impl std::error::Error for CapabilityError {}

// ---------------------------------------------------------------------------
// The installed grant
// ---------------------------------------------------------------------------

/// Sets the grant on the default [`Policy`](crate::policy) for the next
/// application. Calls without a more specific policy use that default.
///
/// Grants belong to applications, not engines. A host running several plugins
/// on one runtime builds a separate policy for each. [`Capabilities::default`]
/// grants nothing.
pub(crate) fn install(capabilities: Capabilities) {
    crate::policy::update_default(|policy| policy.with_capabilities(capabilities));
}

/// A directory handle and a path relative to it. Operations use the open
/// handle so paths stay within the grant even if the filesystem changes.
#[derive(Debug)]
pub(crate) struct Grant {
    dir: Dir,
    relative: PathBuf,
}

impl Grant {
    /// The directory every operation goes through.
    // Only the Unix symlink tests use the handle by itself.
    #[cfg(all(test, unix))]
    pub(crate) fn dir(&self) -> &Dir {
        &self.dir
    }

    /// The path within it. Never absolute, never `..`.
    #[cfg(test)]
    pub(crate) fn path(&self) -> &Path {
        &self.relative
    }

    /// The relative path for diagnostics. File operations use the handle.
    pub fn describe(&self) -> String {
        self.relative.display().to_string()
    }

    /// Returns the directory handle and relative path for use on another
    /// thread.
    pub fn into_parts(self) -> (Dir, PathBuf) {
        (self.dir, self.relative)
    }
}

/// Canonicalizes the longest prefix the filesystem can resolve and appends the
/// rest unchanged. A granted directory may not exist yet.
fn resolved_root(root: &Path) -> Option<PathBuf> {
    let (resolved, tail) = deepest_resolvable(root)?;
    let mut out = resolved;
    out.extend(tail.iter());
    Some(out)
}

/// Returns the canonical path to the deepest resolvable ancestor and the
/// remaining components in order. If `canonicalize` fails, including on a
/// dangling symlink, try the parent.
fn deepest_resolvable(path: &Path) -> Option<(PathBuf, Vec<std::ffi::OsString>)> {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut current = path.to_path_buf();

    let resolved = loop {
        if let Ok(real) = current.canonicalize() {
            break real;
        }
        let name = current.file_name()?.to_os_string();
        if !current.pop() {
            return None;
        }
        tail.push(name);
    };

    tail.reverse();
    Some((resolved, tail))
}

/// Normalizes the path lexically. The open `Dir` enforces containment when a
/// component is a symlink.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A temporary root for grants. The shell needs a real directory to open a
    /// handle.
    struct Root(PathBuf);

    impl Root {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("gpui-shell-grant-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("a root");
            Self(path.canonicalize().expect("a canonical root"))
        }

        fn granted(&self) -> Capabilities {
            Capabilities::new()
                .read_roots([self.0.clone()])
                .write_roots([self.0.clone()])
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn network_host_grants_are_dns_case_insensitive() {
        let capabilities = Capabilities::new().network_hosts(["API.Example.COM".to_owned()]);
        assert!(capabilities.may_reach("api.example.com"));
        assert!(capabilities.may_reach("Api.Example.Com"));
    }

    #[test]
    fn traversal_out_of_a_root_is_rejected() {
        let root = Root::new("traversal");
        let error = root
            .granted()
            .open(Path::new("../../etc/passwd"), Access::Read)
            .unwrap_err();
        assert!(matches!(error, CapabilityError::OutsideRoots { .. }));
    }

    #[test]
    fn a_relative_path_resolves_inside_its_root() {
        let root = Root::new("relative");
        let grant = root
            .granted()
            .open(Path::new("items.json"), Access::Write)
            .expect("a path inside the root");
        assert_eq!(grant.path(), Path::new("items.json"));
    }

    #[test]
    fn an_absolute_path_inside_a_root_becomes_relative_to_it() {
        let root = Root::new("absolute");
        let grant = root
            .granted()
            .open(&root.0.join("nested/items.json"), Access::Write)
            .expect("a path inside the root");
        assert_eq!(grant.path(), Path::new("nested/items.json"));
    }

    /// On the first run, the shell may need to create the application's data
    /// directory before it can write to it.
    #[test]
    fn a_write_grant_materializes_a_root_that_is_not_there_yet() {
        let root = Root::new("missing");
        let inner = root.0.join("not-yet");
        let capabilities = Capabilities::new().write_roots([inner.clone()]);

        let grant = capabilities
            .open(Path::new("settings.json"), Access::Write)
            .expect("a write grant should make its own root");
        assert_eq!(grant.path(), Path::new("settings.json"));
        assert!(inner.is_dir());

        // A read grant can't create the directory.
        let reading = Capabilities::new().read_roots([root.0.join("still-not-there")]);
        assert!(reading.open(Path::new("x"), Access::Read).is_err());
    }

    #[test]
    fn nothing_resolves_without_a_grant() {
        let error = Capabilities::new()
            .open(Path::new("items.json"), Access::Read)
            .unwrap_err();
        assert_eq!(error, CapabilityError::NotGranted(Access::Read));
    }

    #[test]
    fn execute_is_denied_by_default_and_allowlisted_when_granted() {
        assert!(!Capabilities::new().may_run("git"));
        let capabilities = Capabilities::new().execute(ExecuteGrant::Allowed(vec!["git".into()]));
        assert!(capabilities.may_run("git"));
        assert!(!capabilities.may_run("curl"));
    }
}

/// Creating symlinks on Windows requires Developer Mode or elevated
/// privileges. CI has neither, so run these tests only on Unix.
#[cfg(all(test, unix))]
mod symlink_tests {
    use super::*;

    /// A test directory with files inside and outside the granted root. A path
    /// can appear to stay under that root even when a symlink points
    /// elsewhere.
    struct Sandbox {
        root: PathBuf,
    }

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("gpui-shell-escape-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("inside")).expect("a sandbox");
            std::fs::write(root.join("inside/ours.txt"), "ours").expect("a file");
            Self {
                root: root.canonicalize().expect("a canonical sandbox"),
            }
        }

        /// Creates a directory outside the grant.
        fn outside(&self) -> PathBuf {
            let outside = self.root.join("outside");
            std::fs::create_dir_all(&outside).expect("somewhere outside");
            std::fs::write(outside.join("secret.txt"), "secret").expect("a secret");
            outside
        }

        fn granted(&self) -> Capabilities {
            Capabilities::new()
                .read_roots([self.root.join("inside")])
                .write_roots([self.root.join("inside")])
        }

        fn link(&self, name: &str, target: &Path) {
            std::os::unix::fs::symlink(target, self.root.join("inside").join(name))
                .expect("a symlink");
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_symlink_out_of_a_root_cannot_be_read_through() {
        let sandbox = Sandbox::new("read");
        let outside = sandbox.outside();
        sandbox.link("escape", &outside);
        let capabilities = sandbox.granted();

        // The path passes validation. The directory handle must reject the
        // read.
        let grant = capabilities
            .open(Path::new("escape/secret.txt"), Access::Read)
            .expect("lexically inside the root");
        assert!(
            grant.dir().read_to_string(grant.path()).is_err(),
            "reading through a symlink left the granted root"
        );

        let ours = capabilities
            .open(Path::new("ours.txt"), Access::Read)
            .expect("a path inside the root");
        assert_eq!(
            ours.dir()
                .read_to_string(ours.path())
                .expect("our own file"),
            "ours"
        );
    }

    #[test]
    fn a_symlink_out_of_a_root_cannot_be_written_through() {
        let sandbox = Sandbox::new("write");
        let outside = sandbox.outside();
        sandbox.link("escape", &outside);
        let capabilities = sandbox.granted();

        let planted = capabilities
            .open(Path::new("escape/planted.txt"), Access::Write)
            .expect("lexically inside the root");
        assert!(
            planted.dir().write(planted.path(), b"x").is_err(),
            "writing through a symlink left the granted root"
        );
        assert!(!outside.join("planted.txt").exists());

        let made = capabilities
            .open(Path::new("escape/planted"), Access::Write)
            .expect("lexically inside the root");
        assert!(made.dir().create_dir_all(made.path()).is_err());
        assert!(!outside.join("planted").exists());

        let ours = capabilities
            .open(Path::new("new.txt"), Access::Write)
            .expect("a path inside the root");
        ours.dir()
            .write(ours.path(), b"ours")
            .expect("our own file");
    }

    /// Checks that the directory handle still enforces the grant when a
    /// symlink appears after path validation.
    #[test]
    fn a_symlink_planted_after_the_check_is_still_refused() {
        let sandbox = Sandbox::new("toctou");
        let outside = sandbox.outside();
        let capabilities = sandbox.granted();

        // The name `escape` doesn't exist yet.
        let grant = capabilities
            .open(Path::new("escape/secret.txt"), Access::Read)
            .expect("lexically inside the root");

        // Create the symlink between validation and the read.
        sandbox.link("escape", &outside);

        assert!(
            grant.dir().read_to_string(grant.path()).is_err(),
            "a link planted after the check was followed out of the root"
        );
    }

    #[test]
    fn a_dangling_symlink_is_not_followed() {
        let sandbox = Sandbox::new("dangling");
        let outside = sandbox.outside();
        sandbox.link("dangling", &outside.join("not-there.txt"));
        let capabilities = sandbox.granted();

        let grant = capabilities
            .open(Path::new("dangling"), Access::Write)
            .expect("lexically inside the root");
        assert!(
            grant.dir().write(grant.path(), b"x").is_err(),
            "a write followed a dangling symlink out of the root"
        );
        assert!(!outside.join("not-there.txt").exists());
    }
}
