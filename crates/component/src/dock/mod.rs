//! The dock renderer for GPUI Component.
//!
//! [`gpui_base::dock`] manages the layout tree and the schema for saving it. It
//! also handles drag geometry, the active-panel state machine, and the container
//! entities.
//!
//! This module draws the dock. It re-exports the types you need, extends the
//! panel traits to control appearance (see [`panel`]), and implements both
//! renderer traits from `gpui_base`.
//!
//! ```ignore
//! let area = cx.new(|cx| {
//!     DockArea::new("main", Some(1), window, cx).with_renderer(DockSkin::new(cx))
//! });
//! ```
//!
//! Without [`DockSkin`], a [`DockArea`] still supports docking, dragging, and
//! saving the layout but draws no chrome.

mod dock;
mod invalid_panel;
mod panel;
mod tab_panel;
#[cfg(test)]
mod test_support;

use std::{cell::Cell, rc::Rc};

use gpui::{App, AppContext as _, Context, Entity, SharedString, WeakEntity, Window, actions};
use gpui_base::behavior::{DragDistance, EdgeScroll, Setting};

/// Every panel implements this behavior trait and [`Panel`]. We re-export the
/// behavior trait as `BasePanel` because `Panel` extends it to define how the
/// panel looks.
pub use gpui_base::dock::Panel as BasePanel;
/// The object-safe counterpart of [`BasePanel`].
pub use gpui_base::dock::PanelView as BasePanelView;
/// Use these re-exports to write a skin or read a container's state without
/// depending directly on [`gpui_base::dock`]. The
/// `every_base_dock_export_is_reachable_from_here` test checks the list against
/// the exports in `gpui_base`.
///
/// We re-export `Panel` and `PanelView` as [`BasePanel`] and [`BasePanelView`].
/// This module uses the original names for the traits that extend them to
/// control appearance.
///
/// We omit `Dock` because that name referred to a panel container in every
/// release of this crate. In `gpui_base` it means the state of one dock. It
/// records the size and whether the dock is open, collapsible, or being resized.
/// A skin reads this state through [`DockContext`].
pub use gpui_base::dock::{
    AnyDrag, DockArea, DockAreaRenderer, DockAreaState, DockContext, DockEvent, DockLayout,
    DockPlacement, DockSizing, DockState, DragPanel, DropIndicator, DropPlaceholderBounds,
    DropTarget, EditResult, InsertTarget, NodeId, PaneNode, PaneRef, PaneTree, PanelBuildContext,
    PanelBuilder, PanelEvent, PanelId, PanelInfo, PanelRegistry, PanelSource, PanelState, RootKind,
    TabGroup, TabGroupConstraints, TabGroupContext, TabGroupEvent, TabGroupRenderer,
    register_panel,
};
pub use panel::*;
pub use tab_panel::DragPanelPreview;

actions!(dock, [ToggleZoom, ClosePanel]);

pub(crate) fn init(cx: &mut App) {
    // Only `gpui_base` can call `gpui_base::dock::PanelRegistry::init`, but the
    // global registry is public. `DockArea::new` and `register_panel` create it
    // on demand. Install it here too so callers can use it as soon as
    // `gpui_component::init` returns.
    if cx.try_global::<PanelRegistry>().is_none() {
        cx.set_global(PanelRegistry::new());
    }
}

/// What every part of the skin reads, and the dock area it belongs to.
///
/// Only the renderer belongs to the skin, so it stores the panel style and
/// whether to show dock collapse controls. Each container gets a renderer once.
/// Those renderers share the settings by reference across frames.
pub(crate) struct SkinShared {
    area: WeakEntity<DockArea>,
    panel_style: Cell<PanelStyle>,
    toggle_button_visible: Cell<bool>,
    close_button_visible: Cell<bool>,
    edge_scroll: Cell<Setting<EdgeScroll>>,
    drag_distance: Cell<Setting<DragDistance>>,
    /// The dock being resized, if any. Only one resize handle can be dragged at
    /// a time.
    resizing_dock: Cell<Option<DockPlacement>>,
}

impl SkinShared {
    pub(crate) fn area(&self) -> &WeakEntity<DockArea> {
        &self.area
    }

    pub(crate) fn panel_style(&self) -> PanelStyle {
        self.panel_style.get()
    }

    pub(crate) fn is_toggle_button_visible(&self) -> bool {
        self.toggle_button_visible.get()
    }

    pub(crate) fn resizing_dock(&self) -> &Cell<Option<DockPlacement>> {
        &self.resizing_dock
    }

    /// Redraw the area after a setting changed. The skin is not an entity, so
    /// nothing else would notice.
    fn notify(&self, cx: &mut App) {
        _ = self.area.update(cx, |_, cx| cx.notify());
    }
}

/// Controls how GPUI Component draws a [`DockArea`]. Use the handle to change
/// its settings.
///
/// Install the skin when you create the area so it can get a weak handle to the
/// area:
///
/// ```ignore
/// let skin = DockSkin::new(cx);
/// DockArea::new("main", None, window, cx).with_renderer(skin)
/// ```
///
/// Keep a clone of the returned handle to change settings later. It's an `Rc`,
/// so the clone refers to the same skin as the installed renderer.
pub struct DockSkin {
    shared: Rc<SkinShared>,
}

impl DockSkin {
    /// Create a [`DockArea`] with this skin and return both the area and a
    /// handle to the skin's settings.
    ///
    /// The skin needs a weak handle to the area, so this method creates the
    /// skin while constructing the area.
    pub fn dock_area(
        id: impl Into<SharedString>,
        version: Option<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> (Entity<DockArea>, Rc<Self>) {
        let mut skin = None;
        let area = cx.new(|cx| {
            let this = Self::new(cx);
            skin = Some(this.clone());
            DockArea::new(id, version, window, cx).with_renderer(this)
        });
        // The closure above runs before `cx.new` returns.
        (
            area,
            skin.expect("DockSkin::new ran inside the constructor"),
        )
    }

    pub fn new(cx: &mut Context<DockArea>) -> Rc<Self> {
        Rc::new(Self {
            shared: Rc::new(SkinShared {
                area: cx.weak_entity(),
                panel_style: Cell::new(PanelStyle::default()),
                toggle_button_visible: Cell::new(true),
                close_button_visible: Cell::new(false),
                edge_scroll: Cell::new(Setting::Inherit),
                drag_distance: Cell::new(Setting::Inherit),
                resizing_dock: Cell::new(None),
            }),
        })
    }

    pub(crate) fn shared(&self) -> &Rc<SkinShared> {
        &self.shared
    }

    /// Return the style for a single-panel group (plain title or full tab bar).
    pub fn panel_style(&self) -> PanelStyle {
        self.shared.panel_style()
    }

    pub fn set_panel_style(&self, style: PanelStyle, cx: &mut App) {
        self.shared.panel_style.set(style);
        self.shared.notify(cx);
    }

    /// Return whether tab bars show a button to collapse a neighbouring dock.
    pub fn is_toggle_button_visible(&self) -> bool {
        self.shared.is_toggle_button_visible()
    }

    pub fn set_toggle_button_visible(&self, visible: bool, cx: &mut App) {
        self.shared.toggle_button_visible.set(visible);
        self.shared.notify(cx);
    }

    /// Show close buttons on closable tabs. The buttons are hidden by default.
    /// Each panel's own rules still determine whether it can show a close
    /// button.
    pub fn set_close_button_visible(&self, visible: bool, cx: &mut App) {
        self.shared.close_button_visible.set(visible);
        self.shared.notify(cx);
    }

    /// Sets how a tab bar scrolls while a panel is dragged near one of its ends. By default it scrolls
    /// once the drag has been within 32 px of the end for 200 ms, at up to 840 px a second.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn set_edge_scroll(&self, edge_scroll: impl Into<Setting<EdgeScroll>>, cx: &mut App) {
        self.shared.edge_scroll.set(edge_scroll.into());
        self.shared.notify(cx);
    }

    /// Sets how far the pointer has to move before a press on a tab becomes a drag. The default is
    /// 4 px, and letting go before that is a click. [`Behavior`](gpui_base::behavior::Behavior) has the
    /// default for the whole application.
    pub fn set_drag_distance(&self, drag_distance: impl Into<Setting<DragDistance>>, cx: &mut App) {
        self.shared.drag_distance.set(drag_distance.into());
        self.shared.notify(cx);
    }
}

#[cfg(test)]
mod tests {
    /// Collects re-exported names matching `prefix`. Applications should be
    /// able to write a skin using `gpui_component::dock` without depending
    /// directly on `gpui_base`.
    ///
    /// Read both export lists from source. A handwritten list can't catch new
    /// exports from `gpui_base::dock`.
    ///
    /// The parser takes the names in braces for `pub use ...::{..}` and the
    /// last path segment for `pub use a::b;`. Reformatting either file may
    /// break it. If the test fails, compare the two export lists.
    fn exported_names(source: &str, prefix: &str) -> Vec<String> {
        let mut names = Vec::new();
        let mut rest = source;
        while let Some(at) = rest.find(prefix) {
            rest = &rest[at + prefix.len()..];
            let Some(end) = rest.find(';') else { break };
            let (item, tail) = rest.split_at(end);
            rest = tail;
            let item = item.trim();
            let list = match (item.find('{'), item.rfind('}')) {
                (Some(open), Some(close)) if open < close => &item[open + 1..close],
                // For a single name like `pub use a::b;`, keep the last path
                // segment.
                _ => item.rsplit("::").next().unwrap_or(""),
            };
            names.extend(
                list.split(',')
                    .map(|name| name.split(" as ").next().unwrap_or("").trim().to_string())
                    .filter(|name| !name.is_empty()),
            );
        }
        names.sort();
        names.dedup();
        names
    }

    #[test]
    fn every_base_dock_export_is_reachable_from_here() {
        let base = include_str!("../../../base/src/dock/mod.rs");
        let skin = include_str!("mod.rs");

        let exported = exported_names(base, "pub use ");
        assert!(
            exported.len() > 30,
            "the parse found only {} names in base's dock module, so it is \
             reading the wrong thing rather than reporting the truth",
            exported.len()
        );

        let reachable = exported_names(skin, "pub use gpui_base::dock::");
        // This module extends `Panel` and `PanelView`, so it re-exports the
        // base traits under different names. The re-export block explains why
        // it omits `Dock`.
        let renamed = ["Panel", "PanelView"];
        let omitted = ["Dock"];

        let missing: Vec<&String> = exported
            .iter()
            .filter(|name| {
                !reachable.contains(name)
                    && !renamed.contains(&name.as_str())
                    && !omitted.contains(&name.as_str())
            })
            .collect();

        assert!(
            missing.is_empty(),
            "gpui_base::dock exports these, and gpui_component::dock does not \
             re-export them: {missing:?}. Add them to the list, or add the \
             name to `omitted` with the reason on the re-export block."
        );
    }
}
