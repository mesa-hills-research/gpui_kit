use std::{collections::HashMap, sync::Arc};

use gpui::{App, Global, WeakEntity, Window};

use super::{DockArea, PanelInfo, PanelState, PanelView};

/// Everything a panel builder needs to reconstruct a panel from persisted data.
pub struct PanelBuildContext<'a> {
    dock_area: WeakEntity<DockArea>,
    state: &'a PanelState,
    info: &'a PanelInfo,
}

impl<'a> PanelBuildContext<'a> {
    pub fn new(
        dock_area: WeakEntity<DockArea>,
        state: &'a PanelState,
        info: &'a PanelInfo,
    ) -> Self {
        Self {
            dock_area,
            state,
            info,
        }
    }

    pub fn dock_area(&self) -> WeakEntity<DockArea> {
        self.dock_area.clone()
    }

    pub fn state(&self) -> &PanelState {
        self.state
    }

    pub fn info(&self) -> &PanelInfo {
        self.info
    }
}

/// A global registry of builders by panel name. Each builder restores a panel
/// view from saved [`PanelState`] and [`PanelInfo`] data.
///
/// Builders return an [`Arc<dyn PanelView>`](PanelView). The registry used to
/// return `AnyView` to keep builders independent of the panel traits. A caller
/// could then wrap or downcast the view to recover a richer handle.
///
/// That approach failed for [`DockArea::load`](super::DockArea::load). It uses
/// the registry precisely because it doesn't know the concrete type required
/// for a downcast. Without a `PanelView`, the loader couldn't call
/// [`dump`](PanelView::dump) on restored panels. The first save after loading
/// would lose the stored data for every registered panel.
///
/// An unregistered panel returns `None`. The presentation layer decides how to
/// display an invalid panel. If it supplies no placeholder, `DockArea` uses an
/// invisible one that retains the original `PanelState` so the unknown panel
/// survives a load and save.
pub struct PanelRegistry {
    items: HashMap<
        String,
        Arc<dyn Fn(PanelBuildContext, &mut Window, &mut App) -> Arc<dyn PanelView>>,
    >,
}

impl PanelRegistry {
    /// Initialize the panel registry.
    pub(crate) fn init(cx: &mut App) {
        if cx.try_global::<PanelRegistry>().is_none() {
            cx.set_global(PanelRegistry::new());
        }
    }

    pub fn new() -> Self {
        Self {
            items: HashMap::new(),
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<PanelRegistry>()
    }

    pub fn global_mut(cx: &mut App) -> &mut Self {
        cx.global_mut::<PanelRegistry>()
    }

    /// Build a panel by name.
    ///
    /// Returns `None` if no builder is registered for `panel_name`.
    pub fn build_panel(
        panel_name: &str,
        context: PanelBuildContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn PanelView>> {
        let build = Self::global(cx).items.get(panel_name).cloned()?;
        Some(build(context, window, cx))
    }
}

impl Default for PanelRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Global for PanelRegistry {}

/// Register the Panel init by panel_name to global registry.
pub fn register_panel<F>(cx: &mut App, panel_name: &str, deserialize: F)
where
    F: Fn(PanelBuildContext, &mut Window, &mut App) -> Arc<dyn PanelView> + 'static,
{
    PanelRegistry::init(cx);
    PanelRegistry::global_mut(cx)
        .items
        .insert(panel_name.to_string(), Arc::new(deserialize));
}
