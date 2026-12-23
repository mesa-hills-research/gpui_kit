use gpui::{Action, App, FocusHandle, InteractiveElement as _, IntoElement, Styled, Window, div};

/// A focus node of a dialog control's own, so the control can dispatch its
/// action on the dialog it sits in rather than on whatever holds focus when
/// it is clicked.
///
/// [`Window::dispatch_action`] follows the focused element's path. A native web
/// view or an always-on-top window can keep reclaiming focus. Button clicks
/// then dispatch actions along a path that misses the dialog.
///
/// Dispatch from a node inside the control instead. Its ancestors lead to the
/// correct dialog even when several dialogs are stacked.
///
/// Create it where the control renders, so the keyed state lives in that
/// control's scope, and place [`Self::element`] inside the control.
#[derive(Clone)]
pub(crate) struct DialogDispatchAnchor {
    handle: FocusHandle,
}

impl DialogDispatchAnchor {
    pub(crate) fn new(key: &'static str, window: &mut Window, cx: &mut App) -> Self {
        let handle = window
            .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        Self { handle }
    }

    /// A zero-size node outside the layout tracks the handle so it has a place
    /// in the dispatch tree. The node never receives hover or focus and stays
    /// out of the Tab order.
    pub(crate) fn element(&self) -> impl IntoElement + use<> {
        div().absolute().size_0().track_focus(&self.handle)
    }

    /// Dispatches `action` from the anchor, falling back to the focused
    /// element only if the anchor was never rendered.
    pub(crate) fn dispatch(&self, action: &dyn Action, window: &mut Window, cx: &mut App) {
        if self.handle.is_focused(window) || self.is_rendered(window) {
            self.handle.dispatch_action(action, window, cx);
        } else {
            window.dispatch_action(action.boxed_clone(), cx);
        }
    }

    fn is_rendered(&self, window: &Window) -> bool {
        // `FocusHandle::dispatch_action` ignores handles outside the rendered
        // frame. `contains` checks that same frame.
        self.handle.contains(&self.handle, window)
    }
}
