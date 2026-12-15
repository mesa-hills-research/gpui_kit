//! A script's policy specifies its capabilities, settings file, and host
//! modules.
//!
//! # Why a thread-local grant isn't enough
//!
//! Two runtimes can share a thread, and two plugins can share a runtime.
//! Neither the thread nor the runtime can identify the caller. If the host
//! swaps a single grant on each call, one plugin can resume with the other's
//! permissions after `await`:
//!
//! ```text
//! activate(A) ─▶ A runs ─▶ await ────────────────▶ A resumes
//!                                  activate(B)         ↑
//!                                                 under B's grant
//! ```
//!
//! The same problem arises if a second panel renders between two frames of the
//! first. A grant stored on the runtime would still apply to every plugin that
//! shares it.
//!
//! # Policies on call frames
//!
//! The shell pushes a frame on entry to script code and pops it on return. It
//! uses this frame to check whether a host call is valid and to look up the
//! current policy. A continuation restores its own frame after `await`, so it
//! resumes under the original policy.
//!
//! Each [`crate::view::ScriptView`] holds the policy for its script. Entry
//! points use the policy from the view when one exists. For operations that
//! precede the view, like module loading and view construction, the caller
//! supplies the policy explicitly.

use std::{cell::RefCell, path::PathBuf, rc::Rc};

use crate::{
    capability::Capabilities,
    host_modules::{HostModule, HostModules},
    storage::Storage,
};

/// The application name a policy carries when the host named none.
const DEFAULT_APPLICATION: &str = "app";

/// The capabilities, storage, and host modules available to an application or
/// plugin.
///
/// The host builds a policy once per application or plugin. Each view holds a
/// handle to its policy and each call frame borrows it.
pub struct Policy {
    /// Saved dock layouts use the application name to distinguish panels with
    /// the same name, such as two plugins' `inbox` panels.
    application: Rc<str>,
    capabilities: Capabilities,
    /// Copies of a policy share the host module registry. Changes through
    /// [`update_default`] reach existing views, unlike changes to capability
    /// grants. In particular, [`crate::host_modules::clear_modules`] must
    /// revoke access to closures that hold GPUI entity handles so the host can
    /// release those handles on shutdown.
    ///
    /// Each plugin has a separate registry. Clearing the host's modules leaves
    /// those registries intact.
    modules: Rc<RefCell<Rc<HostModules>>>,
    /// Copies of a policy share one cache and write queue. Separate caches
    /// could return different values and overwrite each other's changes to the
    /// settings file.
    ///
    /// `None` means the host supplied no settings file. Report that separately
    /// from an empty store.
    store: Rc<RefCell<Option<Storage>>>,
    /// Copies of a policy share `sessionStorage`. It needs no file or
    /// permission because its contents last only for the process.
    session: Rc<RefCell<Option<Storage>>>,
}

impl Default for Policy {
    fn default() -> Self {
        Self::new()
    }
}

impl Policy {
    /// Creates a policy with no grants.
    pub fn new() -> Self {
        Self {
            application: Rc::from(DEFAULT_APPLICATION),
            capabilities: Capabilities::default(),
            modules: Rc::new(RefCell::new(Rc::new(HostModules::default()))),
            store: Rc::new(RefCell::new(None)),
            session: Rc::new(RefCell::new(Some(Storage::in_memory()))),
        }
    }

    /// Sets the application name used in saved dock layouts.
    ///
    /// The default (`app`) is enough for a host that runs a single
    /// application. A plugin host should use each plugin's manifest ID so
    /// panel names stay unique across plugins.
    pub fn with_application(mut self, name: impl AsRef<str>) -> Self {
        let name = name.as_ref().trim();
        self.application = if name.is_empty() {
            Rc::from(DEFAULT_APPLICATION)
        } else {
            Rc::from(name)
        };
        self
    }

    /// Returns the application name used to save this application's panels.
    pub fn application(&self) -> &str {
        &self.application
    }

    pub fn with_capabilities(mut self, capabilities: Capabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    /// Sets the `localStorage` path and reads the file.
    ///
    /// Call this at startup before opening a window. Reading the file here
    /// avoids doing I/O the first time the script accesses the store, possibly
    /// during `render`.
    pub fn with_storage_path(self, path: PathBuf) -> Self {
        let mut store = Storage::new(path);
        store.warm = Some(store.load());
        *self.store.borrow_mut() = Some(store);
        self
    }

    /// Adds a host module this application can import.
    ///
    /// Like access to directories, access to host functions depends on the
    /// policy. You can grant one plugin access to a module without granting it
    /// to another.
    ///
    /// Returns an error if the runtime reserves the module name or the
    /// TypeScript declarations disagree with the registered exports. See
    /// [`crate::HostModule::validate`]. The builder checks at registration so
    /// the host can propagate the error with `?`.
    pub fn with_host_module(self, module: HostModule) -> Result<Self, crate::HostError> {
        module.validate()?;
        Ok(self.with_module_unchecked(module))
    }

    /// Adds a module whose name and declarations have already been checked.
    pub(crate) fn with_module_unchecked(self, module: HostModule) -> Self {
        // Replace the registry so calls in progress keep their original `Rc`
        // and set of modules.
        let mut modules = (**self.modules.borrow()).clone();
        modules.insert(module);
        *self.modules.borrow_mut() = Rc::new(modules);
        self
    }

    /// Withdraws all host modules without changing the rest of the policy.
    pub(crate) fn without_host_modules(self) -> Self {
        *self.modules.borrow_mut() = Rc::new(HostModules::new());
        self
    }

    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    pub(crate) fn modules(&self) -> Rc<HostModules> {
        // Release the borrow before dispatch. A module can register other
        // modules during the call.
        self.modules.borrow().clone()
    }

    /// Runs `body` against the settings file, if the host named one.
    pub(crate) fn with_local_storage<R>(&self, body: impl FnOnce(&mut Storage) -> R) -> Option<R> {
        self.store.borrow_mut().as_mut().map(body)
    }

    /// Always `Some`. The `Option` lets both stores use the same type.
    pub(crate) fn with_session_storage<R>(
        &self,
        body: impl FnOnce(&mut Storage) -> R,
    ) -> Option<R> {
        self.session.borrow_mut().as_mut().map(body)
    }
}

thread_local! {
    /// A single-application host can set a default for new views. A plugin
    /// host supplies a policy to each view instead. Once created, a view uses
    /// its own policy.
    static DEFAULT: RefCell<Rc<Policy>> = RefCell::new(Rc::new(Policy::new()));
}

/// Replaces the default policy for new views.
pub fn set_default(policy: Policy) {
    DEFAULT.with(|current| *current.borrow_mut() = Rc::new(policy));
}

/// Updates the default policy when the host changes a single grant.
pub fn update_default(edit: impl FnOnce(Policy) -> Policy) {
    DEFAULT.with(|current| {
        let existing = current.borrow().clone();
        let policy = Rc::try_unwrap(existing).unwrap_or_else(|shared| shared.duplicate());
        *current.borrow_mut() = Rc::new(edit(policy));
    });
}

/// Returns the default policy for new views.
pub fn default() -> Rc<Policy> {
    DEFAULT.with(|current| current.borrow().clone())
}

impl Policy {
    /// Copies the policy so the host can change the default grant without
    /// changing permissions for existing views. The copies share both stores
    /// and the module registry so a revocation still reaches those views.
    pub(crate) fn duplicate(&self) -> Self {
        Self {
            // Keep the name used in saved panel layouts.
            application: self.application.clone(),
            capabilities: self.capabilities.clone(),
            modules: self.modules.clone(),
            store: self.store.clone(),
            session: self.session.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability::Capabilities;
    use gpui::IntoElement as _;

    fn reading(root: &str) -> Policy {
        Policy::new().with_capabilities(Capabilities::new().read_roots([PathBuf::from(root)]))
    }

    #[test]
    fn two_policies_do_not_share_a_grant() {
        let plugin = Rc::new(reading("/tmp/plugin"));
        let application = Rc::new(Policy::new());

        assert!(plugin.capabilities().has_read_access());
        assert!(!application.capabilities().has_read_access());
    }

    /// Granting access to a second application must not change the first
    /// application's permissions.
    #[test]
    fn editing_the_default_does_not_widen_a_grant_already_handed_out() {
        set_default(Policy::new());
        let held = default();
        assert!(!held.capabilities().has_read_access());

        update_default(|policy| {
            policy.with_capabilities(Capabilities::new().read_roots([PathBuf::from("/tmp")]))
        });

        assert!(
            !held.capabilities().has_read_access(),
            "the grant a view is holding is frozen"
        );
        assert!(default().capabilities().has_read_access());
    }

    /// Unlike capability grants, a module registry must reflect revocations
    /// even in existing policies. Otherwise a module closure can retain GPUI
    /// entity handles and GPUI reports a leak at shutdown.
    #[test]
    fn revoking_a_module_reaches_a_policy_already_handed_out() {
        set_default(Policy::new());
        let held = default();

        update_default(|policy| policy.with_module_unchecked(crate::HostModule::new("market")));

        assert!(
            Rc::ptr_eq(&held.modules(), &default().modules()),
            "the registry is one live handle, not a copy per holder"
        );
    }

    #[test]
    fn two_policies_do_not_share_components() {
        let first = Policy::new()
            .with_host_module(
                crate::HostModule::new("cards")
                    .component("Quote", |_, _, _| gpui::div().into_any_element()),
            )
            .expect("first policy");
        let second = Policy::new();

        assert!(first.modules().get("cards").is_ok());
        assert!(second.modules().get("cards").is_err());
    }

    #[test]
    fn a_copy_of_a_policy_shares_its_store() {
        let path = std::env::temp_dir().join("gpui-shell-policy-test.json");
        set_default(Policy::new().with_storage_path(path));
        let held = default();

        update_default(|policy| policy.with_capabilities(Capabilities::new()));

        held.with_local_storage(|store| store.touch());
        assert!(
            default()
                .with_local_storage(|store| store.is_dirty())
                .expect("the copy has the same store"),
            "the two handles are one store"
        );
    }
}
