//! A script render produces a snapshot that GPUI can reuse across frames.
//!
//! GPUI can repaint for a cursor blink, hover, scroll, or animation without
//! rerunning the script's `render()` method. That method describes the current
//! interface in a [`RenderSnapshot`] that remains valid until script state
//! invalidates it.
//!
//! ```text
//! script state changes ──▶ build snapshot ──▶ ┌───────────┐
//!                                             │ snapshot  │
//!                                             └───────────┘
//!                                                  │  │  │
//!                          many GPUI frames ◀──────┘  │  │
//!                                       materialize ◀─┘  │
//!                                              (no VM) ◀─┘
//! ```
//!
//! The snapshot owns the root and the element descriptions needed for
//! materialization. Its generation also identifies the handlers registered
//! while building it. Dropping a snapshot retires those callbacks so one view
//! can render without invalidating buttons in another view on the same
//! runtime.
//!
//! # Virtualized lists
//!
//! GPUI knows the scroll position and visible rows only during layout. For
//! each virtualized list, layout calls the item renderer twice per frame. Both
//! calls enter the VM:
//!
//! ```text
//!                                             ┌───────────┐
//!                                             │ snapshot  │
//!                                             └───────────┘
//!                                                  │
//!                          many GPUI frames ◀──────┤
//!                                       materialize │
//!                                                  └──▶ VirtualList rows ──▶ VM
//! ```
//!
//! Only visible rows need to be described. With the same visible range, a
//! 10,000-row list costs as much to render as a 20-row list. Describing every
//! row in the snapshot would defeat virtualization. See [`crate::materialize`]
//! for the three restrictions on the item renderer.
//!
//! Dock chrome and component callbacks can also enter the VM during layout.

use std::rc::{Rc, Weak};

use crate::{
    engine::ShellRuntime,
    spec::{SpecArena, SpecId, StructureFingerprint},
};

/// An immutable description of a script view's interface.
///
/// The engine builds the snapshot and the native materializer reads it. The
/// engine builds each replacement separately and publishes it only after
/// rendering succeeds. A failed render leaves the previous snapshot intact.
#[derive(Clone)]
pub struct RenderSnapshot {
    inner: Rc<SnapshotInner>,
}

struct SnapshotInner {
    /// Identifies the callbacks registered while this snapshot was built.
    generation: u64,
    root: SpecId,
    arena: SpecArena,
    /// A snapshot mustn't keep the VM alive. If the runtime has dropped, there
    /// are no callbacks left to retire.
    runtime: Weak<ShellRuntime>,
    application: Option<Rc<crate::runtime::ApplicationGeneration>>,
    view: Option<gpui::WeakEntity<crate::ScriptView>>,
}

impl RenderSnapshot {
    pub(crate) fn new(
        runtime: &Rc<ShellRuntime>,
        generation: u64,
        root: SpecId,
        arena: SpecArena,
        application: Option<Rc<crate::runtime::ApplicationGeneration>>,
        view: Option<gpui::WeakEntity<crate::ScriptView>>,
    ) -> Self {
        Self {
            inner: Rc::new(SnapshotInner {
                generation,
                root,
                arena,
                runtime: Rc::downgrade(runtime),
                application,
                view,
            }),
        }
    }

    pub(crate) fn application_owner(
        &self,
    ) -> Option<(
        Rc<crate::runtime::ApplicationGeneration>,
        gpui::WeakEntity<crate::ScriptView>,
    )> {
        Some((self.inner.application.clone()?, self.inner.view.clone()?))
    }

    pub(crate) fn root(&self) -> SpecId {
        self.inner.root
    }

    pub(crate) fn arena(&self) -> &SpecArena {
        &self.inner.arena
    }

    /// The shape of this description, with its values left out.
    ///
    /// Compared against its predecessor's by [`crate::view::ScriptView`] to
    /// count how often a rebuild produced the structure it replaced. See
    /// [`StructureFingerprint`] for what that measurement is for and what it
    /// deliberately does not prove.
    pub(crate) fn structure(&self) -> StructureFingerprint {
        self.inner.arena.structure()
    }

    /// Returns the description as text. You can check the rendered tree
    /// without a GPU and read the published snapshot without entering the VM.
    pub fn debug_tree(&self) -> String {
        self.inner.arena.debug_tree(self.inner.root)
    }

    /// Returns the number of nodes the script described. Benchmarks use this
    /// to report cost per node rather than per view.
    pub fn len(&self) -> usize {
        self.inner.arena.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.arena.is_empty()
    }

    pub(crate) fn belongs_to(&self, runtime: &Rc<ShellRuntime>) -> bool {
        self.inner.runtime.ptr_eq(&Rc::downgrade(runtime))
    }
}

/// Retire callbacks when the last copy of the snapshot is dropped, not at the
/// end of a frame or when another view renders.
impl Drop for SnapshotInner {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.upgrade() {
            runtime.retire_callbacks(self.generation);
        }
    }
}
