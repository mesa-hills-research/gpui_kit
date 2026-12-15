//! `Pagination` is a labeled navigation landmark. The script builds the page
//! buttons, arrows, and ellipses. The engine exports `pagination_items(...)`
//! to calculate which page numbers to show. It keeps the first and last pages,
//! a window around the current page, and an ellipsis at each gap.
//!
//! The script already tracks `current_page` and `total_pages`, so it can
//! handle navigation directly. The shell does not expose `on_change`,
//! `request_page`, `previous_page`, or `next_page` on `PaginationState`.

use gpui::{
    AnyElement, IntoElement as _, ParentElement as _, Refineable as _, SharedString,
    StyleRefinement, Styled as _,
};
use gpui_base::{Pagination, PaginationState};

use crate::materialize::{Behavior, Children, StateStyles, warn_unhonoured_a11y};

/// The pagination root.
pub(in crate::materialize) fn pagination(
    id: &str,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_unhonoured_a11y(&behavior, "Pagination", &["accessibility_label"]);
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a Pagination are ignored; put them on the page buttons inside it, \
             which are the interactive elements"
        );
    }

    // `Pagination::new` requires state, but the root only announces its label
    // and lays out the children. The script tracks the current page and builds
    // buttons from `pagination_items`, so a placeholder suffices here. If Base
    // starts announcing the page position, pass the actual page and total
    // instead.
    let mut element = Pagination::new(
        SharedString::from(id.to_owned()),
        PaginationState::new(1, 1),
    );
    if let Some(label) = behavior.accessibility_label.clone() {
        element = element.accessibility_label(label);
    }
    element.style().refine(&refinement);
    element.extend(children);
    element.into_any_element()
}
