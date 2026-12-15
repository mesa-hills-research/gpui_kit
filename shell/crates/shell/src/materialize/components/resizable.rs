//! `h_resizable` and `v_resizable` group panels that the user can resize by
//! dragging.
//!
//! `ResizablePanelGroup::child` takes a `ResizablePanel`. Base can wrap an
//! `AnyElement` in a panel, but the wrapper loses `size`, `size_range`, and
//! `visible`. The group builds panels from their descriptions instead. See
//! [`ChildSpecs`](crate::materialize::ChildSpecs).
//!
//! The group implements neither `Styled` nor `InteractiveElement`. It renders
//! at `size_full()`, so its parent must provide the dimensions. We apply the
//! script's styles to a surrounding frame as in
//! `div().w(400).h(100).child(h_resizable(…))`.
//!
//! Base retains the sizes in window element state under the group id with
//! `use_keyed_state` in `panel.rs`. A drag survives repaints without entering
//! the VM. The optional `on_resize` handler only reports the sizes.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Refineable as _, SharedString, StyleRefinement, Styled as _, Window, div,
};
use gpui_base::{ResizablePanel, h_resizable, resizable_panel, v_resizable};

use crate::{
    materialize::{
        Behavior, ChildSpecs, Children, NodeParts, StateStyles, dispatch_resize, finish,
        warn_ignored_key, warn_unhonoured_a11y, warn_unsupported, with_active_and_focus,
        with_hover,
    },
    spec::Component,
};

/// Builds the group. Use a stable constructor id to preserve the panel sizes
/// when the tree changes. The group ignores `id()`.
#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn panel_group(
    specs: ChildSpecs<'_>,
    id: String,
    axis: Axis,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let component = match axis {
        Axis::Horizontal => "h_resizable",
        Axis::Vertical => "v_resizable",
    };
    warn_ignored_key(&behavior, component);
    warn_unhonoured_a11y(&behavior, component, &[]);
    // The constructor sets the group's orientation, so an `axis` call has no
    // effect.
    warn_unsupported(component, &[("axis", behavior.axis.is_some())]);

    let name = SharedString::from(id);
    let mut group = match axis {
        Axis::Horizontal => h_resizable(ElementId::Name(name.clone())),
        Axis::Vertical => v_resizable(ElementId::Name(name.clone())),
    };

    for child in specs.ids() {
        group = match specs.component(*child) {
            // Preserve explicit panels so Base can read their constraints.
            // Base wraps other children, including plain `div()` elements, in
            // panels with default constraints.
            Some(Component::ResizablePanel) => match specs.parts(*child, window, cx) {
                Some(parts) => group.child(panel(parts)),
                None => group,
            },
            _ => group.child(specs.element(*child, window, cx)),
        };
    }

    if let Some(callback) = behavior.on_resize {
        let runtime = Rc::downgrade(specs.runtime());
        group = group.on_resize(move |state, window, cx| {
            // Scripts have no `ResizableState` handle. Pass sizes in pixels in
            // the group's child order.
            let sizes = state
                .read(cx)
                .sizes()
                .iter()
                .map(|size| size.as_f32())
                .collect::<Vec<_>>();
            dispatch_resize(&runtime, callback, sizes, window, cx);
        });
    }

    // The frame the group has no way to be. Named apart from the group's own
    // id so the two never share an element-state slot.
    let frame = div().id(ElementId::Name(SharedString::from(format!(
        "gpui-shell-resizable:{name}"
    ))));
    let frame = with_hover(frame, &states);
    let frame = with_active_and_focus(frame, &states);
    let mut children = Children::new();
    children.push(group.into_any_element());
    finish(frame, refinement, children)
}

/// Builds a `ResizablePanel` directly to preserve the panel constraints.
fn panel(parts: NodeParts) -> ResizablePanel {
    let NodeParts {
        refinement,
        behavior,
        states,
        children,
    } = parts;
    warn_ignored_key(&behavior, "resizable_panel");
    warn_unhonoured_a11y(&behavior, "resizable_panel", &[]);
    // The panel sizes its child but isn't interactive, so it can't apply state
    // styles.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a resizable_panel are ignored; style an element inside it instead"
        );
    }

    let mut panel = resizable_panel().visible(behavior.visible.unwrap_or(true));
    if let Some(size) = behavior.panel_size {
        panel = panel.size(size);
    }
    if let Some(range) = behavior.size_range.clone() {
        panel = panel.size_range(range);
    }

    // Return a concrete panel to the group. `finish` would erase its type.
    panel.style().refine(&refinement);
    panel.extend(children);
    panel
}

/// Warns about a `resizable_panel()` outside a group and keeps its content.
/// Building a panel here would panic when its `render` tried to read the
/// missing `ResizableState`.
pub(in crate::materialize) fn orphan_panel(
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_unhonoured_a11y(&behavior, "resizable_panel", &[]);
    tracing::error!(
        "a resizable_panel() outside an h_resizable()/v_resizable() cannot resize: its size and \
         its drag handle both belong to the group. Rendered as a plain element instead"
    );
    let element = with_hover(div(), &states);
    finish(element, refinement, children)
}
