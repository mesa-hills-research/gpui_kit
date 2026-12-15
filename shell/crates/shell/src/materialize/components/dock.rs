//! `dock_area` mounts a retained `gpui_base::dock::DockArea`. A user can drag
//! or resize a panel, close a tab, or collapse a dock between script renders.
//! Rebuilding the layout from the last snapshot would undo those changes.
//!
//! # Chrome handlers
//!
//! Base delegates the tab bars, dock frames, and drag bars to a renderer
//! installed when the area is created. Callback ids are valid only for the
//! snapshot that registered them. Each time the shell builds the area from a
//! snapshot, it writes the current handlers to [`DockChromeSlots`]. The skin
//! reads them when Base asks it to draw.
//!
//! # Dock content
//!
//! Base passes the dock content to the chrome renderer as an `AnyElement` and
//! displays only what the renderer returns. A script cannot receive the
//! element directly. Instead it calls `dock_content()` where the content
//! belongs.
//!
//! The engine puts the element in a slot in [`crate::dock`] for the duration
//! of one chrome callback. The placeholder consumes the element. A second
//! `dock_content()` in the same description produces a warning instead of
//! drawing the content twice.
//!
//! # Commands
//!
//! Chrome renderers cannot register callbacks. Repeated calls would accumulate
//! handlers for the lifetime of the dock. Instead, each element can specify a
//! [`DockCommand`] to identify the container and the action. [`with_commands`]
//! installs GPUI listeners that use the contexts recorded in the last frame.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Div, DragMoveEvent, Empty, InteractiveElement as _,
    IntoElement, ParentElement as _, Refineable as _, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};
use gpui_base::dock::{DragPanel, PanelId};

use crate::{
    dock::{DockChromeHooks, DockCommand, DockContexts, ResizingDock},
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{Behavior, Children, StateStyles, warn_ignored_key, warn_unhonoured_a11y},
};

/// Mounts the retained dock area as an ordinary child.
#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn dock_area(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    hooks: DockChromeHooks,
    refinement: gpui::StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    warn_ignored_key(&behavior, "dock_area");
    // Base tracks focus and bounds on the dock area. This wrapper only
    // positions it.
    warn_unhonoured_a11y(&behavior, "dock_area", &[]);
    if !children.is_empty() {
        tracing::warn!(
            "children are dropped on a dock_area: what it draws is the panels in its layout, \
             which are added with add_panel(...) rather than described"
        );
    }
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles are ignored on a dock_area: it has no interactive state of its own. \
             Put them on the chrome you draw for it, or on an element around the area"
        );
    }

    // Release the store borrow before mounting or drawing the area. Both
    // operations call back into the runtime.
    let (area, contexts, slots) = {
        let entities = runtime.entities();
        (
            entities.dock(handle),
            entities.dock_contexts(handle),
            entities.dock_slots(handle),
        )
    };
    let Some(area) = area else {
        tracing::error!("dock area handle {handle} is no longer live");
        return div().into_any_element();
    };

    // Clear old contexts before Base records the current ones during layout.
    if let Some(contexts) = contexts {
        contexts.clear();
    }
    if let Some(slots) = slots {
        slots.set(hooks);
    }

    // Give the dock a visible size by default. Apply script styles last so
    // they can override it.
    let mut frame = div().size_full();
    frame.style().refine(&refinement);
    frame.child(area).into_any_element()
}

/// Where the dock's own content goes inside the chrome drawn around it.
pub(in crate::materialize) fn dock_content(
    refinement: gpui::StyleRefinement,
    behavior: Behavior,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "dock_content");
    if !children.is_empty() {
        tracing::warn!(
            "children are dropped on a dock_content(): it stands in for the dock's own content, \
             which base supplies"
        );
    }

    let Some(content) = crate::dock::take_dock_content() else {
        tracing::warn!(
            "dock_content() was used outside a dock's chrome handler, or twice inside one; the \
             dock's content is a single element and can only be placed once"
        );
        return Empty.into_any_element();
    };

    let mut frame = div();
    frame.style().refine(&refinement);
    frame.child(content).into_any_element()
}

/// Installs dock commands on `div`, `h_flex`, or `v_flex`. Commands use
/// `on_click`, `on_drag`, and `on_drop` on a `StatefulInteractiveElement`.
/// Controls like `Button` and `Checkbox` build their own inner elements and do
/// not expose those methods.
pub(in crate::materialize) fn with_commands(
    element: Stateful<Div>,
    behavior: &Behavior,
    runtime: &Rc<ShellRuntime>,
    cx: &mut App,
) -> Stateful<Div> {
    let mut element = element;
    for action in behavior.dock_commands.iter() {
        let contexts = { runtime.entities().dock_contexts(action.dock()) };
        let Some(contexts) = contexts else {
            tracing::error!(
                "a dock command names dock area {}, which is no longer live",
                action.dock()
            );
            continue;
        };
        element = wire(element, contexts, action.command(), cx);
    }
    element
}

fn wire(
    element: Stateful<Div>,
    contexts: Rc<DockContexts>,
    command: DockCommand,
    cx: &mut App,
) -> Stateful<Div> {
    match command {
        DockCommand::SelectTab { node, index } => element.on_click(move |_, window, cx| {
            if let Some(group) = contexts.tab_group(node) {
                group.select_tab(index, window, cx);
            }
        }),
        DockCommand::ClosePanel { node, panel } => element.on_click(move |_, window, cx| {
            if let Some(group) = contexts.tab_group(node) {
                group.close(PanelId::from_u64(panel), window, cx);
            }
        }),
        DockCommand::ToggleGroupZoom { node } => element.on_click(move |_, window, cx| {
            if let Some(group) = contexts.tab_group(node) {
                group.toggle_zoom(window, cx);
            }
        }),
        // Use Base's drag payload so drops work on both the content frame and
        // other tab bars. `drag_panel` returns `None` if the tab position is
        // stale.
        DockCommand::DragTab { node, index } => {
            // `on_drag` takes a value, so construct the `DragPanel` now using
            // the same group that supplied this frame's chrome.
            let Some(drag) = contexts
                .tab_group(node)
                .and_then(|group| group.drag_panel(index, cx))
            else {
                tracing::warn!(
                    "drag_tab(group, {index}) names no panel in group {node}; the tab bar is \
                     being drawn from a layout that has already changed"
                );
                return element;
            };
            element.on_drag(drag, |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| drag.clone())
            })
        }
        DockCommand::DropTab { node, index } => {
            element.on_drop(move |drag: &DragPanel, window, cx| {
                if let Some(group) = contexts.tab_group(node) {
                    group.drop_panel(drag.clone(), index, true, window, cx);
                }
            })
        }
        DockCommand::ToggleDock { placement } => element.on_click(move |_, window, cx| {
            if let Some(dock) = contexts.dock(placement) {
                dock.toggle(window, cx);
            }
        }),
        // Base clamps every position it is given against the area and the
        // opposite dock, so the drag is only a stream of pointer positions.
        DockCommand::ResizeDock { placement } => element
            .on_drag(ResizingDock(placement), |drag, _, _, cx| {
                cx.stop_propagation();
                cx.new(|_| *drag)
            })
            .on_drag_move(move |event: &DragMoveEvent<ResizingDock>, window, cx| {
                if event.drag(cx).0 != placement {
                    return;
                }
                if let Some(dock) = contexts.dock(placement) {
                    dock.resize_to(event.event.position, window, cx);
                }
            }),
    }
}
