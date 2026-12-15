//! `Tabs` supplies the tab list role. The script stores the selected index and
//! sets `selected(...)` on each `Tab` every render. Each tab reports
//! activation through `on_click`.
//!
//! `set_position` lets a screen reader announce a position like “tab 2 of 5”.
//! Omitting it removes the announcement without changing the appearance.

use std::rc::Rc;

use gpui::{AnyElement, SharedString, StyleRefinement};
use gpui_base::{Tab, Tabs};

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, StateStyles, dispatch_click, finish, warn_ignored_key,
        warn_unhonoured_a11y, with_active_and_focus, with_hover, with_input_handlers,
    },
};

/// Builds the list with the id from `new(id)`. Ignores `id()`.
pub(in crate::materialize) fn tab_list(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Tabs");
    warn_unhonoured_a11y(&behavior, "Tabs", &[]);
    let tabs = Tabs::new(SharedString::from(id));
    let tabs = with_hover(tabs, &states);
    let tabs = with_active_and_focus(tabs, &states);
    let tabs = with_input_handlers(tabs, &behavior, runtime);
    finish(tabs, refinement, children)
}

/// Builds a tab with the selection and click handler supplied by the script.
pub(in crate::materialize) fn tab(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Tab");
    warn_unhonoured_a11y(&behavior, "Tab", &[]);
    let mut tab = Tab::new(SharedString::from(id))
        .selected(behavior.selected)
        .disabled(behavior.disabled);

    if let Some(label) = behavior.accessibility_label.clone() {
        tab = tab.accessibility_label(label);
    }

    if let Some((position, size)) = behavior.position_in_set {
        tab = tab.set_position(position, size);
    }

    if let Some(callback) = behavior.on_click {
        let runtime = Rc::downgrade(runtime);
        tab = tab.on_click(move |event, window, cx| {
            dispatch_click(&runtime, callback, event, window, cx);
        });
    }

    let tab = with_hover(tab, &states);
    let tab = with_active_and_focus(tab, &states);
    let tab = with_input_handlers(tab, &behavior, runtime);
    finish(tab, refinement, children)
}
