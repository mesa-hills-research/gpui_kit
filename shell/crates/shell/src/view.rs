//! A `ScriptView` connects a script to GPUI's render loop.
//!
//! Each script-defined view, panel, or dialog body has a `ScriptView` entity.
//! [`ShellRoot`](crate::root::ShellRoot) mounts it through GPUI's view cache.
//! A clean frame reuses the rendered subtree without calling `render`. Even if
//! the entity or a retained descendant is dirty, the script may not need to
//! run:
//!
//! ```text
//! dirty view render ─▶ snapshot still valid? ──yes──▶ materialize   (no VM)
//!                          │
//!                          no
//!                          ▼
//!                  script render() ──▶ publish snapshot ──▶ materialize
//! ```
//!
//! The script's `render` runs only when something invalidates its snapshot.
//! This happens on a hot reload, a palette change, or a script call to
//! `cx.notify()` from an event or task. Other dirty frames reuse the existing
//! description. Clean frames skip both script rendering and materialization,
//! so these costs follow application activity rather than frame rate.

use std::rc::Rc;

use gpui::{Context, EntityId, IntoElement, ParentElement as _, Render, Styled as _, Window, div};

use crate::{
    engine::{ShellRuntime, ViewObject},
    materialize::materialize,
    policy::Policy,
    runtime::{error_banner, error_overlay},
    snapshot::RenderSnapshot,
};

pub struct ScriptView {
    /// Rust drops fields in declaration order. Keep the object and both
    /// snapshots before `runtime`, since dropping them releases script values,
    /// including callbacks. If this view holds the last reference to the VM,
    /// releasing any of those values after the VM shuts down aborts the
    /// process.
    object: ViewObject,
    /// The most recent successful build, if any.
    current: Option<RenderSnapshot>,
    /// A click between a rebuild and the next repaint can still target the old
    /// elements. Keep their callbacks available for one generation. Older
    /// callbacks no longer resolve.
    previous: Option<RenderSnapshot>,
    /// Set when script-visible state may have changed, cleared by the rebuild.
    dirty: bool,
    /// Set when the script-visible handle has been released. GPUI may retain
    /// the entity for an older frame, but it must never rebuild after release.
    retired: bool,
    /// The tokens and appearance the current snapshot resolved against.
    theme: Option<crate::theme_tokens::ThemeSnapshotKey>,
    /// Cache the last build error so a failing script doesn't run again on
    /// every frame.
    error: Option<String>,
    /// Keep the policy the script loaded with so later callbacks run with the
    /// same permissions.
    policy: Rc<Policy>,
    ownership: ViewOwnership,
    runtime: Rc<ShellRuntime>,
}

/// Which cleanup boundary this view owns.
#[derive(Clone, Copy)]
enum ViewOwnership {
    /// The application root owns application-wide retained state and tasks.
    Root,
    /// A nested view owns only work keyed to its exact GPUI entity identity.
    Nested(EntityId),
}

impl ScriptView {
    /// Under the policy in force where the view was constructed.
    #[cfg(test)]
    pub(crate) fn new(runtime: Rc<ShellRuntime>, object: ViewObject) -> Self {
        Self::with_policy(runtime, object, crate::scope::policy())
    }

    pub(crate) fn with_policy(
        runtime: Rc<ShellRuntime>,
        object: ViewObject,
        policy: Rc<Policy>,
    ) -> Self {
        Self::with_ownership(runtime, object, policy, ViewOwnership::Root)
    }

    pub(crate) fn nested(
        runtime: Rc<ShellRuntime>,
        object: ViewObject,
        policy: Rc<Policy>,
        entity_id: EntityId,
    ) -> Self {
        Self::with_ownership(runtime, object, policy, ViewOwnership::Nested(entity_id))
    }

    fn with_ownership(
        runtime: Rc<ShellRuntime>,
        object: ViewObject,
        policy: Rc<Policy>,
        ownership: ViewOwnership,
    ) -> Self {
        Self {
            object,
            current: None,
            previous: None,
            dirty: true,
            retired: false,
            policy,
            theme: None,
            error: None,
            ownership,
            runtime,
        }
    }

    /// Marks the script description as potentially stale.
    ///
    /// The script calls `cx.notify()` when its description may have changed.
    /// GPUI schedules and coalesces repaints. Three notifications before the
    /// next frame trigger one snapshot rebuild.
    pub fn invalidate(&mut self) {
        self.dirty = true;
    }

    /// Invalidates the snapshot and requests a repaint.
    ///
    /// Call this when the host changes state the script reads. A GPUI
    /// `cx.notify()` alone only requests a repaint:
    ///
    /// ```text
    /// cx.notify()  ── draw this view again          (no script runs)
    /// refresh()    ── and the description is stale  (the script runs)
    /// ```
    ///
    /// Use `notify` alone when nothing visible to the script has changed. If
    /// you use it after changing script-visible state, the interface stays out
    /// of date just as it would if you forgot to call `cx.notify()` in GPUI.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.invalidate();
        cx.notify();
    }

    /// Hot reload replaces the script object and invalidates the snapshot.
    /// Keeping the entity preserves the window, focus, and element identities.
    pub(crate) fn replace_object(&mut self, object: ViewObject) {
        self.object = object;
        self.dirty = true;
    }

    /// The script state behind this view, for host code that needs to read it.
    pub(crate) fn object(&self) -> &ViewObject {
        &self.object
    }

    /// Returns the error from the latest snapshot build, if it failed.
    ///
    /// A missing snapshot after a render can mean the script threw an
    /// exception, not that there was nothing to draw. If a test finds
    /// `snapshot()` empty, report this error to explain why.
    pub fn build_error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Returns the published description, if the view has one.
    pub fn snapshot(&self) -> Option<&RenderSnapshot> {
        self.current.as_ref()
    }

    /// Returns the policy that governs this view's script.
    pub fn policy(&self) -> Rc<Policy> {
        self.policy.clone()
    }

    pub(crate) fn runtime(&self) -> Rc<ShellRuntime> {
        self.runtime.clone()
    }

    pub(crate) fn application_generation(
        &self,
    ) -> Option<Rc<crate::runtime::ApplicationGeneration>> {
        self.object.application_generation()
    }

    /// Returns whether the view currently needs to run the script on its
    /// next GPUI render.
    pub fn is_dirty(&self) -> bool {
        !self.retired && self.dirty
    }

    /// Makes a retained entity inert before its store handle is removed.
    /// A rendered GPUI frame may still retain the entity after script release.
    pub(crate) fn retire(&mut self) {
        self.retired = true;
        self.dirty = false;
        self.error = None;
        self.previous = None;
        self.current = None;
    }

    /// Builds a snapshot alongside the current one. If the script throws, the
    /// existing snapshot and its callbacks stay in place.
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Clear the flag before rendering. Tasks drained at the end of the
        // build can notify this view again for the next frame.
        self.dirty = false;

        let runtime = self.runtime.clone();
        let object = self.object.clone();
        let policy = self.policy.clone();
        let entity = cx.entity();

        match runtime.build_snapshot(&object, Some(entity), policy, window, cx) {
            Ok(snapshot) => {
                // While both snapshots are available, count how often a
                // rebuild preserves the previous structure (§20.7 of
                // `docs/gpui-shell.md`). The first build has nothing to
                // compare against. This measurement doesn't affect rendering.
                if let Some(current) = self.current.as_ref() {
                    runtime
                        .metrics()
                        .record_structure(current.structure() == snapshot.structure());
                }

                // Dropping the older snapshot releases its callbacks.
                self.previous = self.current.replace(snapshot);
                self.error = None;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}

impl Drop for ScriptView {
    fn drop(&mut self) {
        match self.ownership {
            ViewOwnership::Root => {
                if let Some(application) = self.object.application_generation() {
                    self.runtime
                        .release_application_generation_without_context(&application);
                }
            }
            ViewOwnership::Nested(entity_id) => {
                // Child-owned retained records are removed by EntityStore in
                // the same operation that removes the child handle. Reaching
                // back into that RefCell here would re-enter its mutable borrow.
                crate::engine::quickjs::cancel_view_tasks(&self.runtime, entity_id);
            }
        }
    }
}

impl Render for ScriptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.retired {
            return div().into_any_element();
        }
        let theme = crate::theme_tokens::sync(cx);
        if self.theme.as_ref() != Some(&theme) {
            self.theme = Some(theme);
            self.dirty = true;
        }
        if self.is_dirty() {
            self.rebuild(window, cx);
        }

        match (self.error.as_deref(), self.current.as_ref()) {
            (None, Some(snapshot)) => materialize(&self.runtime, snapshot, window, cx),
            // Show the error over the last good snapshot so the user keeps
            // focus and scroll position.
            (Some(message), Some(snapshot)) => div()
                .relative()
                .size_full()
                .child(materialize(&self.runtime, snapshot, window, cx))
                .child(error_banner(message, window, cx))
                .into_any_element(),
            // The view has no successful render to fall back on.
            (Some(message), None) => error_overlay(message, window, cx),
            // A build should produce a snapshot or an error. Leave the view
            // empty rather than panic if both are missing.
            (None, None) => div().into_any_element(),
        }
    }
}
