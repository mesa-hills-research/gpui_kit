//! Dockable splits and tab groups that applications can rearrange, save, and
//! restore. The application supplies the appearance.
//!
//! # The tree is the source of truth
//!
//! The center and each optional dock (left, right, and bottom) have their own
//! [`PaneTree`]. Containers use [`NodeId`] and panels use [`PanelId`]. The tree
//! stores no GPUI entity handles, so you can edit it without an `App` and
//! compare, normalize, and serialize it like any other value.
//!
//! A container is either a `Split` or a `Tabs` node. There's no separate leaf
//! variant. Panels always belong to a `Tabs` node.
//!
//! Both kinds of id are stable:
//!
//! - A [`NodeId`] stays the same across edits and normalization as long as the
//!   container exists. After a drag, reconciliation can therefore reuse
//!   entities the drag didn't touch.
//! - A [`PanelId`] is the panel entity's `EntityId`. It identifies the panel
//!   for the lifetime of the entity across moves between groups and regions.
//!
//! All changes go through tree methods like [`PaneTree::insert_panel`],
//! [`remove_panel`](PaneTree::remove_panel),
//! [`move_panel`](PaneTree::move_panel), [`split`](PaneTree::split), and
//! [`set_active`](PaneTree::set_active). Each normalizes the tree before
//! returning an [`EditResult`], so callers always see a consistent layout.
//!
//! # The area reconciles the tree into entities
//!
//! [`DockArea`] owns the trees and caches container entities by `NodeId` (a
//! [`TabGroup`] for each `Tabs` node). It stores panel handles by `PanelId`.
//! Only the area applies tree edits to live entities. When an edit reports a
//! change, the area walks the tree and:
//!
//! - Creates entities for new ids.
//! - Drops entries for removed ids and calls [`Panel::on_removed`] on the
//!   affected panels.
//! - Updates sizes and active indices on surviving entities.
//! - Emits [`DockEvent::LayoutChanged`].
//!
//! Because node ids are stable, a steady-state pass creates and drops nothing.
//!
//! Use [`DockLayout`] to build a tree without creating entities. Install it
//! with [`DockArea::set_center`] or [`DockArea::set_dock`]. To save and restore
//! an entire area, use [`DockArea::dump`] and [`DockArea::load`] with
//! [`DockAreaState`]. The loader rebuilds panels through [`PanelRegistry`].
//!
//! # The renderer seam
//!
//! Base supplies behavior. The host sets colors, borders, and sizes through two
//! traits:
//!
//! - [`DockAreaRenderer`] draws the area frame, split frames and dividers, and
//!   each dock's controls. It can supply a placeholder for a panel this build
//!   can't construct.
//! - [`TabGroupRenderer`] draws the tab bar and drop indicator and positions
//!   the displayed panel.
//!
//! Base attaches drag sources, drop hit-testing, focus, and keyboard handling
//! directly to the elements returned by the renderer. The renderer gets
//! resolved state through [`DockContext`] and [`TabGroupContext`] instead of
//! raw drag events or mouse positions. Use their `toggle`, `select_tab`,
//! `close`, and `resize_to` callbacks rather than reimplementing the behavior.
//!
//! Without a renderer the area displays only the panels. Docking, dragging,
//! resizing, and persistence still work.
//!
//! A panel implements two traits. [`Panel`] defines behavior and
//! `gpui_component::dock::Panel` extends it with titles, toolbars, and menus.
//!
//! All hooks are optional. Base provides a minimal fallback for each. For
//! example, if [`DockAreaRenderer::render_split_handle`] returns `None`, Base
//! draws a one-pixel divider in the color from `Theme::resizable`. A renderer
//! can replace that line without changing the hit area, cursor, or drag
//! behavior.
//!
//! # Why the layout is data
//!
//! The previous implementation stored the layout in the widget tree. Each
//! container was a live view that held its children. That approach had three
//! costs:
//!
//! - When the last panel left a tab group, the group had to remove itself from
//!   its parent. This could empty the parent too. The two types called each
//!   other recursively through parent handles. GPUI required a deferred pass to
//!   install those handles after construction, leaving the tree temporarily
//!   inconsistent.
//! - Rearranging the widget tree created and dropped views. A drag could reset
//!   the state of containers it didn't touch.
//! - Even a test that a split collapsed correctly needed a window, an `App`, an
//!   entity, and a frame.
//!
//! The layout is now a value you can compare, clone, and serialize. Entities
//! reflect the tree. [`PaneTree::normalize`] collapses it in post-order passes
//! until nothing changes. It needs neither parent pointers nor deferred work. A
//! [`NodeId`] survives edits and normalization, so reconciliation applies
//! differences instead of rebuilding the tree.
//!
//! An unchanged tree needs no new entities and loses none. A drag leaves
//! unrelated panels intact. Normalization is idempotent
//! (`normalize(normalize(t)) == normalize(t)` for every tree), giving saved
//! layouts a canonical form. Plain `#[test]` functions can exercise all layout
//! operations.
//!
//! # Where this sits among docking libraries
//!
//! Editors often build layout into the application. Zed's `PaneGroup` and VS
//! Code's workbench can't be reused outside their hosts.
//!
//! Standalone libraries separate layout from rendering to different degrees.
//! `golden-layout` owns its DOM, `FlexLayout` pairs a JSON model with a React
//! renderer, and `dockview` uses thin adapters over a framework-independent
//! engine. All three draw their own controls and use CSS for customization.
//!
//! Here the engine draws nothing by itself. Renderers supply elements rather
//! than overriding a default appearance. Base attaches drag sources, drop
//! hit-testing, focus, and keyboard handling to those elements. Compare
//! `crates/component/src/dock` and
//! `crates/base/examples/showcase/components/dock.rs` for two different
//! appearances with the same behavior.
//!
//! A tab group corresponds to a `Pane` in Zed and a group in `dockview`. A
//! [`Dock`] corresponds to a dock in Zed. A [`Panel`] is the dockable content,
//! as in `dockview`. VS Code uses “panel” for the bottom region and `rc-dock`
//! uses it for the tab container.
//!
//! # A minimal area
//!
//! ```ignore
//! use std::rc::Rc;
//! use gpui::{px, Context, Window};
//! use gpui_base::dock::{DockArea, DockLayout, DockPlacement};
//!
//! let area = cx.new(|cx| {
//!     DockArea::new("workspace", Some(1), window, cx).with_renderer(Rc::new(MySkin))
//! });
//!
//! area.update(cx, |area, cx| {
//!     area.set_center(
//!         DockLayout::h_split()
//!             .child(DockLayout::tabs().panel(files.clone()), Some(px(240.)))
//!             .child(DockLayout::tabs().panel(editor.clone()), None),
//!         window,
//!         cx,
//!     );
//!     area.set_dock(
//!         DockPlacement::Bottom,
//!         DockLayout::tabs().panel(terminal.clone()),
//!         window,
//!         cx,
//!     );
//! });
//! ```
//!
//! `crates/base/examples/showcase/components/dock.rs` is that program in full,
//! renderers included — run it with `cargo run -p mhr-gpui-kit-base dock`.
//! `crates/component/src/dock` is the production skin over the same seam.

mod active;
mod dock_area;
mod dock_placement;
mod drag;
pub mod layout;
mod panel;
mod registry;
mod state;
mod state_convert;
mod tab_group;
#[cfg(test)]
pub(crate) mod test_support;

pub use dock_area::{DockArea, DockAreaRenderer, DockContext, DockEvent};
pub use dock_placement::{Dock, DockSizing};
pub use drag::{AnyDrag, DragPanel, DropIndicator, DropPlaceholderBounds, DropTarget};
// `split_placement_at` stays internal for the same reason: where a drop lands
// is base's decision, and a renderer is told the result through
// `TabGroupContext::drop_indicator`.
pub use layout::{
    DockLayout, EditResult, InsertTarget, NodeId, PaneNode, PaneRef, PaneTree, PanelId, RootKind,
};
pub use panel::{Panel, PanelEvent, PanelView};
pub use registry::{PanelBuildContext, PanelRegistry, register_panel};
pub use state::{DockAreaState, DockPlacement, DockState, PanelInfo, PanelState};
/// The two interfaces for saving and restoring layouts. `PaneTree::to_state`
/// reads panel properties through `PanelSource`. `PaneTree::from_state` uses
/// `PanelBuilder` to turn saved leaves back into panels. Both traits must be
/// public. Exporting only `PanelSource` left external callers unable to name
/// the parameter type for `from_state`.
pub use state_convert::{PanelBuilder, PanelSource};
pub use tab_group::{
    TabGroup, TabGroupConstraints, TabGroupContext, TabGroupEvent, TabGroupRenderer,
};
