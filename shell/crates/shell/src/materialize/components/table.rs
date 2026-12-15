//! The script builds the rows, cells, and click handlers directly without a
//! delegate or item callback. Nest `TableHeader` and `TableBody` in `Table`.
//! Both contain `TableRow` elements with `TableHead` or `TableCell` children.
//!
//! The components supply accessibility roles. These constructors also require
//! one-based indices so a screen reader can announce the correct position:
//!
//! * `TableRow::new(id, row_index)`
//! * `TableHead::new(id, column_index)`
//! * `TableCell::new(id, column_index)`
//!
//! When rendering part of the table, set `row_count` and `column_count` on the
//! root to the full dimensions. A screen reader can then announce “row 5 of
//! 200” even when only a few rows are visible. Omit the counts if the script
//! renders the whole table.
//!
//! `TableCaption` is an identified container without a caption role.

use std::rc::Rc;

use gpui::{
    AnyElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, prelude::FluentBuilder as _,
};
use gpui_base::{Table, TableBody, TableCaption, TableCell, TableHead, TableHeader, TableRow};

use crate::{
    engine::ShellRuntime,
    materialize::{
        Behavior, Children, StateStyles, dispatch_click, finish, warn_ignored_key,
        warn_unhonoured_a11y, with_active_and_focus, with_hover,
    },
};

/// Builds the table with the id from `new(id)`. Ignores `id()`.
pub(in crate::materialize) fn table(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Table");
    warn_unhonoured_a11y(&behavior, "Table", &[]);
    let mut table = Table::new(SharedString::from(id))
        .when_some(behavior.row_count, |table, count| table.row_count(count))
        .when_some(behavior.column_count, |table, count| {
            table.column_count(count)
        });
    if let Some(label) = behavior.accessibility_label.clone() {
        table = table.accessibility_label(label);
    }
    part(runtime, table, refinement, behavior, states, children)
}

/// The header row group.
pub(in crate::materialize) fn table_header(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "TableHeader");
    warn_unhonoured_a11y(&behavior, "TableHeader", &[]);
    let header = TableHeader::new(SharedString::from(id));
    part(runtime, header, refinement, behavior, states, children)
}

/// The body row group.
pub(in crate::materialize) fn table_body(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "TableBody");
    warn_unhonoured_a11y(&behavior, "TableBody", &[]);
    let body = TableBody::new(SharedString::from(id));
    part(runtime, body, refinement, behavior, states, children)
}

/// One row, announced at `row_index` of the table's rows.
pub(in crate::materialize) fn table_row(
    runtime: &Rc<ShellRuntime>,
    id: String,
    row_index: usize,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "TableRow");
    warn_unhonoured_a11y(&behavior, "TableRow", &[]);
    let row = TableRow::new(SharedString::from(id), row_index);
    part(runtime, row, refinement, behavior, states, children)
}

/// One column header, announced at `column_index` of the row's cells.
pub(in crate::materialize) fn table_head(
    runtime: &Rc<ShellRuntime>,
    id: String,
    column_index: usize,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "TableHead");
    warn_unhonoured_a11y(&behavior, "TableHead", &[]);
    let head = TableHead::new(SharedString::from(id), column_index);
    part(runtime, head, refinement, behavior, states, children)
}

/// One data cell, announced at `column_index` of the row's cells.
pub(in crate::materialize) fn table_cell(
    runtime: &Rc<ShellRuntime>,
    id: String,
    column_index: usize,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "TableCell");
    warn_unhonoured_a11y(&behavior, "TableCell", &[]);
    let cell = TableCell::new(SharedString::from(id), column_index);
    part(runtime, cell, refinement, behavior, states, children)
}

/// Builds a visual caption. Base provides no accessibility relationship to the
/// table. Name the `Table` with `accessibility_label(...)`.
pub(in crate::materialize) fn table_caption(
    runtime: &Rc<ShellRuntime>,
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "TableCaption");
    warn_unhonoured_a11y(&behavior, "TableCaption", &[]);
    let caption = TableCaption::new(SharedString::from(id));
    part(runtime, caption, refinement, behavior, states, children)
}

/// Applies click handling and state styles to all seven table parts. Each
/// wraps a `Stateful<Div>`, so scripts can handle clicks directly on a row.
/// Base has no disabled state for table parts. As in `flex_element`, skip the
/// click handler when the script sets `disabled(true)`.
fn part<E>(
    runtime: &Rc<ShellRuntime>,
    element: E,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement
where
    E: Styled + ParentElement + StatefulInteractiveElement + IntoElement + 'static,
{
    let element = element.when_some(
        behavior.on_click.filter(|_| !behavior.disabled),
        |element, callback| {
            let runtime = Rc::downgrade(runtime);
            element.on_click(move |event, window, cx| {
                dispatch_click(&runtime, callback, event, window, cx);
            })
        },
    );
    let element = with_hover(element, &states);
    let element = with_active_and_focus(element, &states);
    finish(element, refinement, children)
}
