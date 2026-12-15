use std::{any::Any, collections::HashMap, sync::Arc};

use gpui::{
    AnyView, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Render, WeakEntity, Window,
};

use super::layout::PanelId;
use super::state::PanelState;
use super::state_convert::PanelSource;
use super::tab_group::TabGroup;

pub enum PanelEvent {
    ZoomIn,
    ZoomOut,
    LayoutChanged,
}

/// Behavior of a dockable panel. `gpui_component::dock::Panel` extends this
/// trait with titles, toolbars, and menus.
#[allow(unused_variables)]
pub trait Panel: EventEmitter<PanelEvent> + Render + Focusable {
    /// Identifies the panel in persisted layouts. Once chosen, never change it.
    fn panel_name(&self) -> &'static str;

    /// Whether to draw the panel. A hidden panel keeps its tab and place in the
    /// tree so it can reappear. The container gives up its slot if all its
    /// panels are hidden.
    fn visible(&self, cx: &App) -> bool {
        true
    }

    /// Whether the panel may be closed. A container can still refuse — the
    /// last group of a dock does — so this is permission, not a guarantee.
    fn closable(&self, cx: &App) -> bool {
        true
    }

    /// Whether the panel can zoom at all. Where the zoom control appears is a
    /// presentation decision and belongs to the layer above.
    fn zoomable(&self, cx: &App) -> bool {
        true
    }

    /// When the displayed tab changes, `set_active` reports the final state at
    /// frame end. Each change gets one notification on the next tick. Repeated
    /// values and a switch away and back in the same frame produce none.
    ///
    /// Removal calls [`Panel::on_removed`] instead of `set_active(false)`. A
    /// hidden panel in the active slot still receives `true` even if the group
    /// displays the first visible panel instead.
    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {}

    /// Called when the group displaying this panel zooms in or out.
    ///
    /// The group shares one zoom state. Only the panel displayed when zoom
    /// changes gets notified because it fills the dock. Switching to a
    /// different tab later doesn't replay the notification.
    fn set_zoomed(&mut self, zoomed: bool, window: &mut Window, cx: &mut Context<Self>) {}

    /// Called when the panel joins a tab group, with a weak handle on it.
    ///
    /// This runs before any `set_active` call so the panel can use the handle
    /// on first activation. Moving to another group sends the new handle
    /// without a removal notification in between.
    fn on_added_to(
        &mut self,
        group: WeakEntity<TabGroup>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
    }

    /// Called when the panel leaves the dock for good — closed, or displaced
    /// by a wholesale `set_center`, `set_dock`, `remove_dock`, or `load`.
    ///
    /// Removal also signals deactivation. A displayed panel won't receive
    /// `set_active(false)` on removal. Dragging a panel between groups keeps it
    /// in the dock and doesn't trigger this callback.
    fn on_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {}

    /// The panel's own persisted state, written into the layout under its
    /// [`panel_name`](Panel::panel_name) and handed back to the
    /// [`PanelRegistry`](crate::dock::PanelRegistry) builder on the next load.
    ///
    /// The default records the name and nothing else, which is enough for a
    /// panel whose builder can reconstruct it from the name alone.
    fn dump(&self, cx: &App) -> PanelState {
        PanelState::new(self.panel_name())
    }
}

/// Object-safe counterpart of [`Panel`], used to hold heterogeneous panel
/// entities behind a single handle.
#[allow(unused_variables)]
pub trait PanelView: 'static + Send + Sync {
    fn panel_name(&self, cx: &App) -> &'static str;
    fn panel_id(&self, cx: &App) -> PanelId;
    fn closable(&self, cx: &App) -> bool;
    fn zoomable(&self, cx: &App) -> bool;
    fn visible(&self, cx: &App) -> bool;
    fn set_active(&self, active: bool, window: &mut Window, cx: &mut App);
    fn set_zoomed(&self, zoomed: bool, window: &mut Window, cx: &mut App);
    fn on_added_to(&self, group: WeakEntity<TabGroup>, window: &mut Window, cx: &mut App);
    fn on_removed(&self, window: &mut Window, cx: &mut App);
    fn view(&self) -> AnyView;
    fn focus_handle(&self, cx: &App) -> FocusHandle;
    fn dump(&self, cx: &App) -> PanelState;

    /// Returns the concrete value behind the handle.
    ///
    /// Rust can coerce `Arc<dyn some_skin::PanelView>` to `Arc<dyn PanelView>`
    /// but can't recover a subtrait object from a supertrait object. The
    /// registry has the same limitation.
    ///
    /// If a presentation layer needs more than this trait provides, define a
    /// concrete handle type and implement this trait by delegation. Pass the
    /// handle to Base and recover it with
    /// `panel.as_any().downcast_ref::<ItsOwnHandle>()`. The downcast works
    /// because the target type is concrete.
    ///
    /// The blanket implementation for `Entity<T>` returns the entity. A caller
    /// that knows the panel type can downcast to `Entity<T>` instead. Either
    /// kind of handle may be present. Always handle a failed `downcast_ref`
    /// because another caller may have built the handle.
    fn as_any(&self) -> &dyn Any;
}

impl<T: Panel> PanelView for Entity<T> {
    fn panel_name(&self, cx: &App) -> &'static str {
        self.read(cx).panel_name()
    }

    fn panel_id(&self, _: &App) -> PanelId {
        PanelId::from(self.entity_id())
    }

    fn closable(&self, cx: &App) -> bool {
        self.read(cx).closable(cx)
    }

    fn zoomable(&self, cx: &App) -> bool {
        self.read(cx).zoomable(cx)
    }

    fn visible(&self, cx: &App) -> bool {
        self.read(cx).visible(cx)
    }

    fn set_active(&self, active: bool, window: &mut Window, cx: &mut App) {
        self.update(cx, |this, cx| {
            this.set_active(active, window, cx);
        })
    }

    fn set_zoomed(&self, zoomed: bool, window: &mut Window, cx: &mut App) {
        self.update(cx, |this, cx| {
            this.set_zoomed(zoomed, window, cx);
        })
    }

    fn on_added_to(&self, group: WeakEntity<TabGroup>, window: &mut Window, cx: &mut App) {
        self.update(cx, |this, cx| this.on_added_to(group, window, cx));
    }

    fn on_removed(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |this, cx| this.on_removed(window, cx));
    }

    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.read(cx).focus_handle(cx)
    }

    fn dump(&self, cx: &App) -> PanelState {
        self.read(cx).dump(cx)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl From<&dyn PanelView> for AnyView {
    fn from(handle: &dyn PanelView) -> Self {
        handle.view()
    }
}

impl<T: Panel> From<&dyn PanelView> for Entity<T> {
    fn from(value: &dyn PanelView) -> Self {
        value.view().downcast::<T>().unwrap()
    }
}

impl PartialEq for dyn PanelView {
    fn eq(&self, other: &Self) -> bool {
        self.view() == other.view()
    }
}

/// Reads panel properties out of the live entity map that `DockArea` keeps.
///
/// This is the `PanelSource` implementation `PaneTree::to_state` runs
/// against when `DockArea::dump` writes a live layout out.
pub(crate) struct LivePanels<'a> {
    panels: &'a HashMap<PanelId, Arc<dyn PanelView>>,
    cx: &'a App,
}

impl<'a> LivePanels<'a> {
    pub(crate) fn new(panels: &'a HashMap<PanelId, Arc<dyn PanelView>>, cx: &'a App) -> Self {
        Self { panels, cx }
    }
}

impl PanelSource for LivePanels<'_> {
    fn panel_name(&self, id: PanelId) -> &'static str {
        self.panels
            .get(&id)
            .map(|panel| panel.panel_name(self.cx))
            .unwrap_or("")
    }

    fn is_visible(&self, id: PanelId) -> bool {
        self.panels
            .get(&id)
            .is_some_and(|panel| panel.visible(self.cx))
    }

    fn dump(&self, id: PanelId) -> PanelState {
        self.panels
            .get(&id)
            .map(|panel| panel.dump(self.cx))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::state::PanelInfo;
    use super::*;
    use gpui::{
        AppContext as _, Context, Empty, EventEmitter, FocusHandle, Focusable, IntoElement, Render,
        TestAppContext, Window,
    };

    struct Probe {
        focus_handle: FocusHandle,
        visible: bool,
    }

    impl Panel for Probe {
        fn panel_name(&self) -> &'static str {
            "Probe"
        }

        fn visible(&self, _: &App) -> bool {
            self.visible
        }
    }

    impl EventEmitter<PanelEvent> for Probe {}
    impl Focusable for Probe {
        fn focus_handle(&self, _: &App) -> FocusHandle {
            self.focus_handle.clone()
        }
    }
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Empty
        }
    }

    #[gpui::test]
    fn a_panel_entity_answers_through_the_object_safe_view(cx: &mut TestAppContext) {
        let panel = cx.new(|cx| Probe {
            focus_handle: cx.focus_handle(),
            visible: false,
        });
        let view: Arc<dyn PanelView> = Arc::new(panel.clone());

        cx.read(|cx| {
            assert_eq!(view.panel_name(cx), "Probe");
            assert_eq!(view.visible(cx), false);
            assert_eq!(view.panel_id(cx), PanelId::from(panel.entity_id()));
        });
    }

    #[gpui::test]
    fn the_default_dump_records_only_the_panel_name(cx: &mut TestAppContext) {
        let panel = cx.new(|cx| Probe {
            focus_handle: cx.focus_handle(),
            visible: true,
        });
        let state = cx.read(|cx| panel.read(cx).dump(cx));

        assert_eq!(state.panel_name, "Probe");
        assert!(state.children.is_empty());
        assert_eq!(state.info, PanelInfo::panel(serde_json::Value::Null));
    }
}
