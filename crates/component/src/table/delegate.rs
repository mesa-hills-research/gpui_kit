use std::ops::Range;

use gpui::{
    App, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    SharedString, Stateful, Styled as _, Task, Window, div,
};

use crate::{
    ActiveTheme as _, Icon, IconName, Size, h_flex,
    menu::PopupMenu,
    table::{Column, ColumnGroup, ColumnSort, TableState, loading::Loading},
};

/// A delegate trait for providing data and rendering for a table.
#[allow(unused)]
pub trait TableDelegate: Sized + 'static {
    /// Return the number of columns in the table.
    fn columns_count(&self, cx: &App) -> usize;

    /// Return the number of rows in the table.
    fn rows_count(&self, cx: &App) -> usize;

    /// Returns the table column at the given index.
    ///
    /// This only call on Table prepare or refresh.
    fn column(&self, col_ix: usize, cx: &App) -> Column;

    /// Perform sort on the column at the given index.
    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
    }

    /// Render the table head row.
    fn render_header(
        &mut self,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div().id("header")
    }

    /// Return the group headers definitions (can be multi-level).
    ///
    /// By default, it returns None, meaning no group headers.
    fn group_headers(&self, cx: &App) -> Option<Vec<Vec<ColumnGroup>>> {
        None
    }

    /// Custom render for a group header cell.
    /// Receives the group label, the logical col_span, and the pixel width.
    fn render_group_th(
        &mut self,
        label: &SharedString,
        _col_span: usize,
        width: Pixels,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .w(width)
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .border_r_1()
            .border_color(cx.theme().border)
            .child(label.clone())
    }

    /// Render the header cell at the given column index, default to the column name.
    fn render_th(
        &mut self,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .child(self.column(col_ix, cx).name.clone())
    }

    /// Render the row at the given row and column.
    ///
    /// Not include the table head row.
    fn render_tr(
        &mut self,
        row_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        div().id(("row", row_ix))
    }

    /// Render the context menu for the row at the given row index.
    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        menu
    }

    /// Render the cell at the given row and column.
    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement;

    /// Move the column from `col_ix` to `to_ix`.
    ///
    /// For example,
    /// `let col = self.columns.remove(col_ix); self.columns.insert(to_ix, col);`.
    fn move_column(
        &mut self,
        col_ix: usize,
        to_ix: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
    }

    /// Return an element to show when the table is empty.
    fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground.opacity(0.6))
            .child(Icon::new(IconName::Inbox).size_12())
            .into_any_element()
    }

    /// Return `true` to show the loading view.
    fn loading(&self, cx: &App) -> bool {
        false
    }

    /// Return an element to show while the table loads. Defaults to the built-in skeleton view.
    ///
    /// `size` is the table size.
    fn render_loading(
        &mut self,
        size: Size,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        Loading::new().size(size)
    }

    /// Return `true` to load more data as the user scrolls toward the bottom.
    ///
    /// Defaults to `false`.
    fn has_more(&self, cx: &App) -> bool {
        false
    }

    /// Return the number of rows that can remain below the visible range before
    /// the table calls `load_more`. Use a threshold smaller than the number of
    /// rows in the first batch.
    ///
    /// Defaults to 20 rows.
    fn load_more_threshold(&self) -> usize {
        20
    }

    /// Load more data as the table scrolls toward the bottom.
    ///
    /// The table calls this method from an async task.
    ///
    /// The table can call this method repeatedly near the bottom. Check for
    /// more data or guard against overlapping loads.
    fn load_more(&mut self, window: &mut Window, cx: &mut Context<TableState<Self>>) {}

    /// Render the extra column after the last data column. By default, it's a
    /// narrow spacer.
    fn render_last_empty_col(
        &mut self,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        h_flex().w_3().h_full().flex_shrink_0()
    }

    /// Handle changes to the range of visible rows.
    ///
    /// Keep this method fast. The table calls it frequently.
    ///
    /// Use the range to limit updates to visible rows. Run data updates in a
    /// background task.
    fn visible_rows_changed(
        &mut self,
        visible_range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
    }

    /// Handle changes to the range of visible columns.
    ///
    /// Keep this method fast. The table calls it frequently.
    ///
    /// Use the range to limit updates to visible columns. Run data updates in
    /// a background task.
    fn visible_columns_changed(
        &mut self,
        visible_range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
    }

    /// Return whether the row at the given index can be selected. Defaults to `true`.
    ///
    /// The keys pass over a disabled row, a click leaves it alone, and its text is muted.
    fn is_row_enabled(&self, row_ix: usize, cx: &App) -> bool {
        true
    }

    /// Return what tells the row at the given index from the others, such as its ID. A table where several
    /// rows can be chosen needs it, because the choice stays with a row when others come or go. Return
    /// `None` for one that isn't loaded. Defaults to `None`.
    ///
    /// See [`TableState::multiple`].
    fn row_key(&self, row_ix: usize, cx: &App) -> Option<SharedString> {
        None
    }

    /// Store the keys of the rows the user has chosen, in a table where they can choose several.
    ///
    /// Rows chosen as a range are in the table's order. Keys of rows that have left the table are gone.
    fn set_chosen_keys(
        &mut self,
        keys: &[SharedString],
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
    }

    /// Return the keys of the rows in `rows`. The table asks when a range or Ctrl+A reaches rows that aren't
    /// loaded. Without an answer, the range stops in front of them. Defaults to `None`.
    fn load_keys(
        &mut self,
        rows: Range<usize>,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<Task<Vec<SharedString>>> {
        None
    }

    /// Get the text representation of a cell for export purposes (e.g., CSV export).
    ///
    /// Returns an empty string by default. Implement this method to support export.
    /// The text should be formatted as it should appear in the exported data.
    fn cell_text(&self, row_ix: usize, col_ix: usize, cx: &App) -> String {
        String::new()
    }
}
