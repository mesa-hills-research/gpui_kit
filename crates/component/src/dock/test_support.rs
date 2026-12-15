//! Panel doubles shared by the skin's tests.
//!
//! A tab group and a dock use different frames. Both tests need a panel that
//! measures the height its frame gives it. The same pattern appears in
//! `gpui_base::dock::test_support`.

use std::{cell::Cell, rc::Rc};

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    Pixels, Render, Styled as _, Window, div,
};
use gpui_base::dock::PanelEvent;

use crate::{ElementExt as _, dock::Panel};

/// A panel that records the height its container actually gave it.
///
/// A zero-height panel still activates, persists, and opens a window. Measuring
/// the height catches the missing content.
pub(crate) struct MeasuredProbe {
    focus_handle: FocusHandle,
    height: Rc<Cell<Pixels>>,
}

impl MeasuredProbe {
    pub(crate) fn new(height: Rc<Cell<Pixels>>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            focus_handle: cx.focus_handle(),
            height,
        })
    }
}

impl gpui_base::dock::Panel for MeasuredProbe {
    fn panel_name(&self) -> &'static str {
        "MeasuredProbe"
    }
}

impl Panel for MeasuredProbe {}
impl EventEmitter<PanelEvent> for MeasuredProbe {}

impl Focusable for MeasuredProbe {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for MeasuredProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        div()
            .size_full()
            .on_prepaint(move |bounds, _, _| height.set(bounds.size.height))
    }
}

/// A probe that records the whole box it was given, not only its height.
///
/// A dock without a specified width takes whatever space the row gives it.
/// Detecting this requires a width measurement that `MeasuredProbe` doesn't
/// record.
pub(crate) struct SizedProbe {
    focus_handle: FocusHandle,
    size: Rc<Cell<gpui::Size<Pixels>>>,
}

impl SizedProbe {
    pub(crate) fn new(size: Rc<Cell<gpui::Size<Pixels>>>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            focus_handle: cx.focus_handle(),
            size,
        })
    }
}

impl gpui_base::dock::Panel for SizedProbe {
    fn panel_name(&self) -> &'static str {
        "SizedProbe"
    }
}

impl Panel for SizedProbe {}
impl EventEmitter<PanelEvent> for SizedProbe {}

impl Focusable for SizedProbe {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for SizedProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let size = self.size.clone();
        div()
            .size_full()
            .on_prepaint(move |bounds, _, _| size.set(bounds.size))
    }
}

/// A [`MeasuredProbe`] whose `visible` can be switched off.
///
/// Hide the only panel in a slot to remove the slot from the layout without
/// changing the tree. This lets the test check whether the remaining visible
/// slots still fill the split.
pub(crate) struct HideableProbe {
    focus_handle: FocusHandle,
    visible: bool,
    height: Rc<Cell<Pixels>>,
}

impl HideableProbe {
    pub(crate) fn new(height: Rc<Cell<Pixels>>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            focus_handle: cx.focus_handle(),
            visible: true,
            height,
        })
    }

    pub(crate) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        cx.notify();
    }
}

impl gpui_base::dock::Panel for HideableProbe {
    fn panel_name(&self) -> &'static str {
        "HideableProbe"
    }

    fn visible(&self, _: &App) -> bool {
        self.visible
    }
}

impl Panel for HideableProbe {}
impl EventEmitter<PanelEvent> for HideableProbe {}

impl Focusable for HideableProbe {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for HideableProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        div()
            .size_full()
            .on_prepaint(move |bounds, _, _| height.set(bounds.size.height))
    }
}
