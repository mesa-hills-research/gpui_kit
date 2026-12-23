use gpui_base::DragKind;
use gpui_base::TestSupportExt as _;
use gpui_base::behavior::{Behavior, ContextRows, LoadingState};
use std::{ops::Range, rc::Rc, time::Duration};

use crate::{
    ActiveTheme, Disableable as _, ElementExt, Icon, IconName, StyleSized as _, StyledExt,
    VirtualListScrollHandle,
    actions::{
        Cancel, SelectDown, SelectFirst, SelectLast, SelectNextColumn, SelectPageDown,
        SelectPageUp, SelectPrevColumn, SelectUp,
    },
    checkbox::Checkbox,
    concentric_radius, h_flex,
    list::{ChoosesRows, Choosing, Rows, nearest, takes_modifiers},
    loading::{after_loading_delay, press_barrier},
    menu::{ContextMenuExt, PopupMenu},
    scroll::{ScrollableMask, Scrollbar},
    v_flex,
};
use gpui::{
    App, AppContext, Axis, Bounds, ClickEvent, Context, Div, DragMoveEvent, ElementId,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent,
    ListSizingBehavior, Modifiers, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    Render, ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement as _, Styled, Task,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder, px, uniform_list,
};

use super::*;

/// How far behind the pointer a resize drag trails the column edge.
const HANDLE_SIZE: Pixels = px(2.);

/// Grab room on each side of a resize handle's hairline, so the divider can be
/// caught without pixel-hunting. Both halves of the band are this wide, so
/// widening the grab area stays symmetric about the boundary. `resizable`'s
/// handle pads a hairline the same way, and by the same amount, see
/// `crates/base/src/resizable/resize_handle.rs`.
const HANDLE_PADDING: Pixels = px(4.);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SelectionMode {
    Column,
    Row,
    Cell,
}

impl SelectionMode {
    #[inline(always)]
    fn is_row(&self) -> bool {
        matches!(self, SelectionMode::Row)
    }

    #[inline(always)]
    fn is_column(&self) -> bool {
        matches!(self, SelectionMode::Column)
    }

    #[inline(always)]
    fn is_cell(&self) -> bool {
        matches!(self, SelectionMode::Cell)
    }
}

/// The current selection of a table, as one value.
///
/// Mirrors [`TableEvent::SelectRow`], [`TableEvent::SelectColumn`], and
/// [`TableEvent::SelectCell`]. Match on it instead of combining
/// [`TableState::selected_row`], [`TableState::selected_col`], and
/// [`TableState::selected_cell`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum TableSelection {
    /// Nothing is selected.
    #[default]
    None,
    /// A row is selected.
    Row(usize),
    /// A column is selected.
    Column(usize),
    /// A cell is selected, as `(row_ix, col_ix)`.
    Cell(usize, usize),
}

/// The Table event.
#[derive(Clone)]
pub enum TableEvent {
    /// Single click or move to selected row.
    SelectRow(usize),
    /// Double click on the row.
    DoubleClickedRow(usize),
    /// Selected column.
    SelectColumn(usize),
    /// A cell has been selected (clicked or navigated to via keyboard).
    ///
    /// Emitted when a cell is selected in cell selection mode.
    /// The first `usize` is the row index, and the second `usize` is the column index.
    ///
    /// This event is also emitted when navigating between cells using keyboard shortcuts.
    SelectCell(usize, usize),
    /// A cell has been double-clicked.
    ///
    /// Emitted when a cell is double-clicked in cell selection mode.
    /// The first `usize` is the row index, and the second `usize` is the column index.
    ///
    /// Use this event to trigger actions like opening a detail view or editing the cell content.
    DoubleClickedCell(usize, usize),
    /// The column widths have changed.
    ///
    /// The `Vec<Pixels>` contains the new widths of all columns.
    ColumnWidthsChanged(Vec<Pixels>),
    /// A column has been moved.
    ///
    /// The first `usize` is the original index of the column,
    /// and the second `usize` is the new index of the column.
    MoveColumn(usize, usize),
    /// A row has been right-clicked.
    ///
    /// Contains the row index, or `None` if right-clicked on an empty area.
    /// Use this event to show context menus for rows.
    RightClickedRow(Option<usize>),
    /// A cell has been right-clicked.
    ///
    /// Emitted when a cell is right-clicked in cell selection mode.
    /// The first `usize` is the row index, and the second `usize` is the column index.
    ///
    /// Use this event to show context menus specific to the cell content.
    /// The right-clicked cell is highlighted with a subtle border until another cell is clicked.
    RightClickedCell(usize, usize),
    /// The selection has been cleared.
    ///
    /// This event is emitted when the selection is cleared.
    ClearSelection,
}

/// The visible range of the rows and columns.
#[derive(Debug, Default)]
pub struct TableVisibleRange {
    /// The visible range of the rows.
    rows: Range<usize>,
    /// The visible range of the columns.
    cols: Range<usize>,
}

impl TableVisibleRange {
    /// Returns the visible range of the rows.
    pub fn rows(&self) -> &Range<usize> {
        &self.rows
    }

    /// Returns the visible range of the columns.
    pub fn cols(&self) -> &Range<usize> {
        &self.cols
    }
}

/// The state for [`DataTable`].
///
/// # Selection Modes
///
/// Choose one of three selection modes:
/// - Select entire rows by default.
/// - Select entire columns.
/// - Select individual cells.
///
/// ## Cell Selection
///
/// Enable `cell_selectable` to use these controls:
/// - Click a cell to select it.
/// - Right-click a cell to mark it for a context menu.
/// - Double-click a cell to trigger an action.
/// - Move between cells with the arrow keys or Tab. Home, End, Page Up, and Page Down also work.
///
/// In cell selection mode, click the row header on the left to select an entire
/// row.
///
/// # Events
///
/// Cell selection emits these events:
/// - [`TableEvent::SelectCell`] when the user selects a cell.
/// - [`TableEvent::DoubleClickedCell`] when the user double-clicks a cell.
/// - [`TableEvent::RightClickedCell`] when the user right-clicks a cell.
///
/// # Example
///
/// ```rust,ignore
/// let table_state = cx.new(|cx| {
///     TableState::new(delegate, window, cx)
///         .cell_selectable(true)
///         .row_selectable(true)
/// });
///
/// cx.subscribe(&table_state, |this, table, event, cx| {
///     match event {
///         TableEvent::SelectCell(row_ix, col_ix) => {
///             println!("Selected cell: ({}, {})", row_ix, col_ix);
///         }
///         TableEvent::DoubleClickedCell(row_ix, col_ix) => {
///             println!("Double-clicked cell: ({}, {})", row_ix, col_ix);
///         }
///         _ => {}
///     }
/// });
/// ```
#[derive(Clone)]
pub(crate) struct HeaderCell {
    pub label: SharedString,
    pub width: Pixels,
    col_span: usize,
    is_leaf: bool,
    leaf_col_ix: Option<usize>,
    start_leaf_col_ix: usize,
}

pub struct TableState<D: TableDelegate> {
    focus_handle: FocusHandle,
    delegate: D,
    pub(super) options: TableOptions,
    /// The bounds of the table container.
    bounds: Bounds<Pixels>,
    /// The bounds of the fixed head cols.
    fixed_head_cols_bounds: Bounds<Pixels>,

    col_groups: Vec<ColGroup>,
    header_layout: Vec<Vec<HeaderCell>>,

    /// Whether the table can loop selection, default is true.
    ///
    /// When the prev/next selection is out of the table bounds, the selection will loop to the other side.
    pub loop_selection: bool,
    /// Whether the table can select column.
    pub col_selectable: bool,
    /// Whether the table can select row.
    pub row_selectable: bool,
    /// Whether the table can select cell, default is false.
    ///
    /// When enabled:
    /// - Users can click on individual cells to select them
    /// - A row header column appears on the left for selecting entire rows
    ///   (can be hidden via [`Self::row_header`])
    /// - Keyboard navigation works at the cell level (arrow keys move between cells)
    /// - Right-click and double-click events are supported for cells
    pub cell_selectable: bool,
    /// Whether the row header column is visible when `cell_selectable` is enabled,
    /// default is `true`.
    ///
    /// Set to `false` to keep cell selection but hide the narrow row header.
    /// This leaves the leftmost column free for content like a row index. When
    /// `row_selectable` is enabled, clicking the selected cell again selects
    /// the entire row.
    pub row_header: bool,
    /// Whether the table can sort.
    pub sortable: bool,
    /// Whether the table can resize columns.
    pub col_resizable: bool,
    /// Whether the table can move columns.
    pub col_movable: bool,
    /// Enable/disable fixed columns feature.
    pub col_fixed: bool,

    pub vertical_scroll_handle: UniformListScrollHandle,
    pub horizontal_scroll_handle: VirtualListScrollHandle,

    selected_row: Option<usize>,
    /// The chosen rows, if there can be several. The selected one is where the keys are then.
    choosing: Option<Choosing>,
    selection_mode: SelectionMode,
    right_clicked_row: Option<usize>,
    right_clicked_cell: Option<(usize, usize)>,
    selected_col: Option<usize>,
    selected_cell: Option<(usize, usize)>,

    /// The column index that is being resized.
    resizing_col: Option<usize>,

    /// The insertion gap (`0..=cols_count`) while dragging a column header.
    /// Dropping the column inserts it between columns `gap - 1` and `gap`.
    col_drag_gap: Option<usize>,

    /// The visible range of the rows and columns.
    visible_range: TableVisibleRange,
    /// How many rows the table had when it was last drawn, the empty ones that fill it included.
    drawn_rows: usize,
    loading: LoadingState,

    _measure: Vec<Duration>,
    _load_more_task: Task<()>,
}

impl<D> TableState<D>
where
    D: TableDelegate,
{
    /// Create a new TableState with the given delegate.
    pub fn new(delegate: D, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            options: TableOptions::default(),
            delegate,
            col_groups: Vec::new(),
            header_layout: Vec::new(),
            horizontal_scroll_handle: VirtualListScrollHandle::new(),
            vertical_scroll_handle: UniformListScrollHandle::new(),
            selection_mode: SelectionMode::Row,
            selected_row: None,
            choosing: None,
            right_clicked_row: None,
            right_clicked_cell: None,
            selected_col: None,
            selected_cell: None,
            resizing_col: None,
            col_drag_gap: None,
            bounds: Bounds::default(),
            fixed_head_cols_bounds: Bounds::default(),
            visible_range: TableVisibleRange::default(),
            drawn_rows: 0,
            loading: LoadingState::default(),
            loop_selection: true,
            col_selectable: true,
            row_selectable: true,
            cell_selectable: false,
            row_header: true,
            sortable: true,
            col_movable: true,
            col_resizable: true,
            col_fixed: true,
            _load_more_task: Task::ready(()),
            _measure: Vec::new(),
        };

        this.prepare_col_groups(cx);
        this
    }

    /// Returns a reference to the delegate.
    pub fn delegate(&self) -> &D {
        &self.delegate
    }

    /// Returns a mutable reference to the delegate.
    pub fn delegate_mut(&mut self) -> &mut D {
        &mut self.delegate
    }

    /// Set to loop selection, default to true.
    pub fn loop_selection(mut self, loop_selection: bool) -> Self {
        self.loop_selection = loop_selection;
        self
    }

    /// Set to enable/disable column movable, default to true.
    pub fn col_movable(mut self, col_movable: bool) -> Self {
        self.col_movable = col_movable;
        self
    }

    /// Set to enable/disable column resizable, default to true.
    pub fn col_resizable(mut self, col_resizable: bool) -> Self {
        self.col_resizable = col_resizable;
        self
    }

    /// Set to enable/disable column sortable, default true
    pub fn sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }

    /// Set to enable/disable row selectable, default true
    pub fn row_selectable(mut self, row_selectable: bool) -> Self {
        self.row_selectable = row_selectable;
        self
    }

    /// Sets whether several rows can be chosen. The default is `false`. The delegate has to return the keys
    /// of its rows from [`TableDelegate::row_key`], and gets the choice in
    /// [`TableDelegate::set_chosen_keys`]. [`DataTable::checkboxes`] puts a checkbox in each row.
    ///
    /// | Input | What it does |
    /// |---|---|
    /// | A click, Up, Down, Home, End, Page Up, or Page Down | Chooses that row alone |
    /// | Ctrl (Cmd on macOS) and a click, or Space | Adds or removes the row |
    /// | Shift and a click or one of the keys | Chooses everything from the last row chosen without Shift. With Ctrl as well, it adds them |
    /// | Ctrl (Cmd on macOS) and one of the keys | Moves on and chooses nothing |
    /// | Ctrl+A (Cmd+A on macOS) | Chooses every row that's enabled |
    /// | Escape | Goes back to one chosen row, and then to none |
    ///
    /// These are the rules of [`ListState::multiple`](crate::list::ListState::multiple). The row that the keys
    /// are at is [`Self::selected_row`]. While a cell or a column is selected, the keys go through those, and
    /// the chosen rows stay chosen. The application's own bindings come first.
    pub fn multiple(mut self, multiple: bool) -> Self {
        self.choosing = multiple.then(Choosing::default);
        self
    }

    /// Sets whether several rows can be chosen. See [`Self::multiple`].
    pub fn set_multiple(&mut self, multiple: bool, cx: &mut Context<Self>) {
        self.choose_several(multiple, cx);
    }

    /// The keys of the chosen rows, in a table where there can be several. Those of rows that have left the
    /// table aren't among them, unless some rows aren't loaded.
    pub fn chosen_keys(&self, cx: &App) -> Vec<SharedString> {
        self.present_keys(cx)
    }

    /// Chooses the rows with these keys, in a table where there can be several. The delegate isn't told. If
    /// they're others than before and the selected row isn't one of them, the first one is selected, and the
    /// keys go on from it.
    pub fn set_chosen_keys(
        &mut self,
        keys: impl IntoIterator<Item = impl Into<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        self.choose_keys(keys.into_iter().map(Into::into).collect(), cx);
    }

    /// Set to enable/disable column selectable, default true
    pub fn col_selectable(mut self, col_selectable: bool) -> Self {
        self.col_selectable = col_selectable;
        self
    }

    /// Set to enable/disable cell selection, default is false.
    ///
    /// When enabled:
    /// - Individual cells become selectable by clicking
    /// - A row header column appears on the left side (can be hidden via [`Self::row_header`])
    /// - Keyboard navigation operates at the cell level
    /// - Cell-specific events (SelectCell, DoubleClickedCell, RightClickedCell) are emitted
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// let table_state = cx.new(|cx| {
    ///     TableState::new(delegate, window, cx)
    ///         .cell_selectable(true)  // Enable cell selection
    ///         .row_selectable(true)   // Also allow row selection via row header
    /// });
    /// ```
    pub fn cell_selectable(mut self, cell_selectable: bool) -> Self {
        self.cell_selectable = cell_selectable;
        self
    }

    /// Set whether the row header column is shown, default is `true`.
    ///
    /// The table draws row headers only when `cell_selectable` is `true`. Hide
    /// them to use the leftmost column for your own content (for example, a row
    /// index).
    ///
    /// With row headers hidden, the first click selects the cell. Clicking the
    /// same cell again selects the entire row if `row_selectable` is enabled.
    pub fn row_header(mut self, row_header: bool) -> Self {
        self.row_header = row_header;
        self
    }

    /// When we update columns or rows, we need to refresh the table.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.prepare_col_groups(cx);
    }

    /// Scroll to the row at the given index.
    pub fn scroll_to_row(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        self.vertical_scroll_handle
            .scroll_to_item(row_ix, ScrollStrategy::Top);
        cx.notify();
    }

    // Scroll to the column at the given index.
    pub fn scroll_to_col(&mut self, col_ix: usize, cx: &mut Context<Self>) {
        let col_ix = col_ix.saturating_sub(self.fixed_left_cols_count());

        // Resolve the offset here instead of deferring it to the virtual list.
        //
        // The header and rows share `horizontal_scroll_handle`, but only the
        // rows use a `VirtualList`. That list applies a deferred
        // `scroll_to_item` during prepaint. By then the header has rendered and
        // prepainted at the old offset, leaving it a frame behind.
        match self.horizontal_offset_for_col(col_ix) {
            Some(offset_x) => {
                let mut offset = self.horizontal_scroll_handle.offset();
                offset.x = offset_x;
                self.horizontal_scroll_handle.set_offset(offset);
            }
            // Before the first layout the viewport size is unknown, let the
            // virtual list resolve the offset once it has been laid out.
            None => self
                .horizontal_scroll_handle
                .scroll_to_item(col_ix, ScrollStrategy::Top),
        }

        cx.notify();
    }

    /// The horizontal scroll offset that brings the scrollable (non-fixed)
    /// column at `col_ix` fully into view.
    ///
    /// Match the nearest-edge behavior of [`VirtualListScrollHandle::scroll_to_item`] with
    /// [`ScrollStrategy::Top`]. Leave the offset alone for a visible column. Otherwise, align the
    /// column to the edge it extends beyond. The offset only moves toward an existing column, so it
    /// needs no extra clamping.
    ///
    /// Returns `None` when the viewport size is not known yet, or when `col_ix`
    /// is out of range.
    fn horizontal_offset_for_col(&self, col_ix: usize) -> Option<Pixels> {
        let viewport_width = self.horizontal_scroll_handle.bounds().size.width;
        if viewport_width <= px(0.) {
            return None;
        }

        let cols = self.col_groups.get(self.fixed_left_cols_count()..)?;
        let col_left: Pixels = cols.get(..col_ix)?.iter().map(|col| col.width).sum();
        let col_right = col_left + cols.get(col_ix)?.width;
        let offset_x = self.horizontal_scroll_handle.offset().x;

        Some(if col_left + offset_x < px(0.) {
            -col_left
        } else if col_right + offset_x > viewport_width {
            viewport_width - col_right
        } else {
            offset_x
        })
    }

    /// Returns the current selection as one value.
    ///
    /// Selecting a cell returns only [`TableSelection::Cell`]. Use
    /// `selected_cell().map(|(row_ix, _)| row_ix)` to get its row.
    pub fn selection(&self) -> TableSelection {
        if let Some(row_ix) = self.selected_row() {
            TableSelection::Row(row_ix)
        } else if let Some(col_ix) = self.selected_col() {
            TableSelection::Column(col_ix)
        } else if let Some((row_ix, col_ix)) = self.selected_cell() {
            TableSelection::Cell(row_ix, col_ix)
        } else {
            TableSelection::None
        }
    }

    /// Returns the selected row index.
    ///
    /// Returns `Some` only for a whole row, not a selected cell. See
    /// [`TableState::selection`].
    pub fn selected_row(&self) -> Option<usize> {
        self.selected_row.filter(|_| self.selection_mode.is_row())
    }

    /// Sets the selected row to the given index.
    pub fn set_selected_row(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        let from = self.selected_row;
        self.select_row(row_ix, cx);
        self.scroll_to_row_from(from, row_ix);
    }

    fn scroll_to_row_from(&mut self, from: Option<usize>, row_ix: usize) {
        let is_down = from.is_none_or(|from| row_ix > from);
        self.vertical_scroll_handle.scroll_to_item(
            row_ix,
            if is_down {
                ScrollStrategy::Bottom
            } else {
                ScrollStrategy::Top
            },
        );
    }

    /// Selects a row and leaves the table where it is. A click does this, so what's under the
    /// pointer doesn't move away.
    fn select_row(&mut self, row_ix: usize, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.selection_mode = SelectionMode::Row;
        self.right_clicked_row = None;
        self.selected_row = Some(row_ix);
        if let Some(choosing) = &mut self.choosing {
            choosing.cursor_moved();
        }
        cx.emit(TableEvent::SelectRow(row_ix));
        cx.emit(TableEvent::RightClickedRow(None));
        cx.notify();
    }

    /// Returns the row that has been right clicked.
    pub fn right_clicked_row(&self) -> Option<usize> {
        self.right_clicked_row
    }

    /// Set or clear the right-clicked row state.
    ///
    /// Pass `None` to clear the row. This prevents the row menu from opening
    /// alongside a header context menu.
    pub fn set_right_clicked_row(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        self.right_clicked_row = row;
        cx.notify();
    }

    /// Returns the selected column index.
    ///
    /// Returns `Some` only for a whole column, not a selected cell. See
    /// [`TableState::selection`].
    pub fn selected_col(&self) -> Option<usize> {
        self.selected_col
            .filter(|_| self.selection_mode.is_column())
    }

    /// Sets the selected col to the given index.
    pub fn set_selected_col(&mut self, col_ix: usize, cx: &mut Context<Self>) {
        self.selection_mode = SelectionMode::Column;
        self.selected_col = Some(col_ix);
        if let Some(col_ix) = self.selected_col {
            self.scroll_to_col(col_ix, cx);
        }
        cx.emit(TableEvent::SelectColumn(col_ix));
        cx.notify();
    }

    /// Returns the selected cell as `(row_ix, col_ix)`.
    ///
    /// Returns `Some` only for a selected cell. See [`TableState::selection`].
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// if let Some((row_ix, col_ix)) = table_state.read(cx).selected_cell() {
    ///     println!("Selected cell: ({}, {})", row_ix, col_ix);
    /// }
    /// ```
    pub fn selected_cell(&self) -> Option<(usize, usize)> {
        self.selected_cell.filter(|_| self.selection_mode.is_cell())
    }

    /// Sets the selected cell to the given row and column indices.
    ///
    /// This method:
    /// - Switches the table to cell selection mode
    /// - Scrolls to make the cell visible (centered vertically)
    /// - Emits a [`TableEvent::SelectCell`] event
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// // Select the cell at row 5, column 3
    /// table_state.update(cx, |state, cx| {
    ///     state.set_selected_cell(5, 3, cx);
    /// });
    /// ```
    pub fn set_selected_cell(&mut self, row_ix: usize, col_ix: usize, cx: &mut Context<Self>) {
        self.select_cell(row_ix, col_ix, cx);
        self.vertical_scroll_handle
            .scroll_to_item(row_ix, ScrollStrategy::Center);
        self.scroll_to_col(col_ix, cx);
    }

    /// Selects a cell and leaves the table where it is, as [`Self::select_row`] does.
    fn select_cell(&mut self, row_ix: usize, col_ix: usize, cx: &mut Context<Self>) {
        self.selection_mode = SelectionMode::Cell;
        self.selected_cell = Some((row_ix, col_ix));
        cx.emit(TableEvent::SelectCell(row_ix, col_ix));
        cx.notify();
    }

    /// Sets the selection with a single value. Pass [`TableSelection::None`] to
    /// clear it.
    ///
    /// Scrolls and emits exactly as the matching `set_selected_*` or
    /// [`TableState::clear_selection`] call would.
    pub fn set_selection(&mut self, selection: TableSelection, cx: &mut Context<Self>) {
        match selection {
            TableSelection::None => self.clear_selection(cx),
            TableSelection::Row(row_ix) => self.set_selected_row(row_ix, cx),
            TableSelection::Column(col_ix) => self.set_selected_col(col_ix, cx),
            TableSelection::Cell(row_ix, col_ix) => self.set_selected_cell(row_ix, col_ix, cx),
        }
    }

    /// Clear the selection of the table. In a table where several rows can be chosen, none is chosen
    /// afterwards.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.choose_keys(Vec::new(), cx);
        self.selection_mode = SelectionMode::Row;
        self.selected_row = None;
        self.selected_col = None;
        self.selected_cell = None;
        cx.emit(TableEvent::ClearSelection);
        cx.notify();
    }

    /// Returns the visible range of the rows and columns.
    ///
    /// See [`TableVisibleRange`].
    pub fn visible_range(&self) -> &TableVisibleRange {
        &self.visible_range
    }

    /// Dump the header row of the table.
    ///
    /// Batched exporters can read the headers once with this, then stream the
    /// rows with [`Self::dump_range`].
    pub fn headers(&self, cx: &App) -> Vec<String> {
        let columns_count = self.delegate.columns_count(cx);
        let mut headers = Vec::with_capacity(columns_count);
        for col_ix in 0..columns_count {
            let column = self.delegate.column(col_ix, cx);
            headers.push(column.name.to_string());
        }

        headers
    }

    /// Dump table data.
    ///
    /// Returns a tuple of (headers, rows) where each row is a vector of cell values.
    ///
    /// This materializes the complete table in memory. For large tables, prefer
    /// [`Self::dump_range`] and process rows in batches.
    pub fn dump(&self, cx: &App) -> (Vec<String>, Vec<Vec<String>>) {
        self.dump_range(0..self.delegate.rows_count(cx), cx)
    }

    /// Dump table data for the specified row range.
    ///
    /// Returns the same `(headers, rows)` shape as [`Self::dump`], with only
    /// the rows inside the clamped range.
    ///
    /// The requested range is clamped to the table's current row count. For
    /// large tables, callers can invoke this repeatedly with bounded ranges.
    pub fn dump_range(&self, range: Range<usize>, cx: &App) -> (Vec<String>, Vec<Vec<String>>) {
        let columns_count = self.delegate.columns_count(cx);
        let rows_count = self.delegate.rows_count(cx);
        let start = range.start.min(rows_count);
        let end = range.end.min(rows_count).max(start);

        let mut rows = Vec::with_capacity(end - start);
        for row_ix in start..end {
            let mut row = Vec::with_capacity(columns_count);
            for col_ix in 0..columns_count {
                row.push(self.delegate.cell_text(row_ix, col_ix, cx));
            }
            rows.push(row);
        }

        (self.headers(cx), rows)
    }

    /// Re-compute the header layout from the current delegate.
    ///
    /// Call this after changing delegate state that affects `group_headers`.
    pub fn refresh_header_layout(&mut self, cx: &mut Context<Self>) {
        self.update_header_layout(cx);
        cx.notify();
    }

    fn prepare_col_groups(&mut self, cx: &mut Context<Self>) {
        self.col_groups = (0..self.delegate.columns_count(cx))
            .map(|col_ix| {
                let column = self.delegate().column(col_ix, cx);
                ColGroup {
                    width: column.width,
                    bounds: Bounds::default(),
                    column,
                }
            })
            .collect();

        self.update_header_layout(cx);
    }

    fn update_header_layout(&mut self, cx: &mut Context<Self>) {
        let group_rows = self.delegate.group_headers(cx);

        let mut layout = match group_rows.as_ref() {
            Some(rows) => Vec::with_capacity(rows.len() + 1),
            None => Vec::with_capacity(1),
        };

        if let Some(group_rows) = group_rows {
            for row in group_rows {
                let mut cell_row = Vec::with_capacity(row.len());
                let mut current_leaf_ix = 0;
                for group in row {
                    let mut width = px(0.);
                    let start_leaf_col_ix = current_leaf_ix;
                    for i in 0..group.span {
                        if current_leaf_ix + i < self.col_groups.len() {
                            width += self.col_groups[current_leaf_ix + i].width;
                        }
                    }
                    current_leaf_ix += group.span;
                    cell_row.push(HeaderCell {
                        label: group.label.clone(),
                        width,
                        col_span: group.span,
                        is_leaf: false,
                        leaf_col_ix: None,
                        start_leaf_col_ix,
                    });
                }
                layout.push(cell_row);
            }
        }

        let mut leaf_row = Vec::with_capacity(self.col_groups.len());
        for (ix, group) in self.col_groups.iter().enumerate() {
            leaf_row.push(HeaderCell {
                label: group.column.name.clone(),
                width: group.width,
                col_span: 1,
                is_leaf: true,
                leaf_col_ix: Some(ix),
                start_leaf_col_ix: ix,
            });
        }
        layout.push(leaf_row);

        self.header_layout = layout;
    }

    fn fixed_left_cols_count(&self) -> usize {
        if !self.col_fixed {
            return 0;
        }

        self.col_groups
            .iter()
            .filter(|col| col.column.fixed == Some(ColumnFixed::Left))
            .count()
    }

    fn has_checks(&self) -> bool {
        self.options.checkboxes && self.choosing.is_some()
    }

    fn row_height(&self, window: &Window) -> Pixels {
        self.options.size.table_row_height_at(window.rem_size())
    }

    /// How far Page Up and Page Down go, so one row of the last page stays in sight.
    fn page_item_count(&self, window: &Window) -> usize {
        let rows = self.vertical_scroll_handle.0.borrow();
        let height = rows.base_handle.bounds().size.height;
        // The application can give its rows another height.
        let drawn = rows.last_item_size;
        let drawn = drawn.map(|size| size.contents.height / self.drawn_rows as f32);
        let row_height = drawn.filter(|height| *height > px(0.));
        let count = (height / row_height.unwrap_or(self.row_height(window))).floor() as usize;
        count.saturating_sub(1).max(1)
    }

    fn on_row_right_click(
        &mut self,
        _: &MouseDownEvent,
        row_ix: Option<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.right_clicked_row = row_ix;
        self.right_clicked_cell = None;
        cx.emit(TableEvent::RightClickedRow(row_ix));
    }

    fn on_cell_right_click(
        &mut self,
        _: &MouseDownEvent,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.cell_selectable {
            return;
        }

        cx.stop_propagation();
        self.right_clicked_cell = Some((row_ix, col_ix));
        self.right_clicked_row = None;
        cx.emit(TableEvent::RightClickedCell(row_ix, col_ix));
    }

    fn on_row_left_click(
        &mut self,
        e: &ClickEvent,
        row_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.row_selectable || !self.delegate.is_row_enabled(row_ix, cx) {
            return;
        }

        if self.choosing.is_some() {
            // Nobody can see which row it would be.
            if self.delegate.row_key(row_ix, cx).is_none() {
                return;
            }
            self.choose_row(row_ix, e.modifiers(), false, window, cx);
            if e.modifiers().shift || e.modifiers().secondary() {
                return;
            }
        } else {
            self.select_row(row_ix, cx);
        }

        if e.click_count() == 2 {
            cx.emit(TableEvent::DoubleClickedRow(row_ix));
        }
    }

    /// The checkbox leaves the other rows chosen, as Ctrl does.
    fn on_check(&mut self, row_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let modifiers = Modifiers {
            shift: window.modifiers().shift,
            ..Modifiers::secondary_key()
        };
        if self.delegate.is_row_enabled(row_ix, cx) {
            self.choose_row(row_ix, modifiers, false, window, cx);
        }
    }

    fn on_col_head_click(&mut self, col_ix: usize, _: &mut Window, cx: &mut Context<Self>) {
        if !self.col_selectable {
            return;
        }

        let Some(col_group) = self.col_groups.get(col_ix) else {
            return;
        };

        if !col_group.column.selectable {
            return;
        }

        self.set_selected_col(col_ix, cx)
    }

    fn on_cell_click(
        &mut self,
        e: &ClickEvent,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.cell_selectable {
            return;
        }

        cx.stop_propagation();

        let is_double_click = e.click_count() == 2;

        // With the row header hidden, a single click on the selected cell
        // selects the entire row. Double-clicks go to `DoubleClickedCell`
        // without selecting the row.
        let is_reselect = self.selected_cell() == Some((row_ix, col_ix));
        let should_escalate_to_row =
            !self.row_header && self.row_selectable && is_reselect && !is_double_click;
        if should_escalate_to_row {
            self.on_row_left_click(e, row_ix, window, cx);
            return;
        }

        self.select_cell(row_ix, col_ix, cx);

        if is_double_click {
            cx.emit(TableEvent::DoubleClickedCell(row_ix, col_ix));
        }
    }

    fn has_selection(&self) -> bool {
        self.selection() != TableSelection::None
    }

    pub(super) fn action_cancel(
        &mut self,
        _: &Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.choose_cursor_alone(window, cx) {
            return;
        }
        let has_chosen = !self.present_keys(cx).is_empty();
        self.choose_none(window, cx);
        if self.has_selection() || has_chosen {
            self.clear_selection(cx);
            return;
        }
        cx.propagate();
    }

    /// Whether the selection goes on at the other end. A key that's held down stops there.
    fn goes_around(&self, cx: &App) -> bool {
        self.loop_selection && !gpui_base::is_key_repeat(cx)
    }

    /// Selects a row for the keyboard, with the rows around it in sight.
    fn select_row_by_key(
        &mut self,
        row_ix: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.selected_row;
        if self.choosing.is_some() {
            self.choose_row(row_ix, modifiers, true, window, cx);
        } else {
            self.select_row(row_ix, cx);
        }
        self.scroll_to_row_from(from, row_ix);
        self.scroll_in_context(row_ix, cx);
    }

    /// The row that a key goes to. `goes_around` is whether an arrow goes on at the other end.
    fn row_for_key(
        &self,
        key: &str,
        goes_around: bool,
        window: &Window,
        cx: &App,
    ) -> Option<usize> {
        let count = self.delegate.rows_count(cx);
        let last = count.checked_sub(1)?;
        let is_enabled = |row: &usize| self.delegate.is_row_enabled(*row, cx);
        let first_enabled = || (0..count).find(is_enabled);
        let last_enabled = || (0..count).rfind(is_enabled);
        let near = |row, is_down| nearest(row, is_down, count, |row| is_enabled(&row));
        let from = self.selected_row.map(|row| row.min(last));
        match key {
            "down" => {
                let next = (from.map_or(0, |from| from + 1)..count).find(is_enabled);
                next.or_else(|| goes_around.then(first_enabled)?).or(from)
            }
            "up" => {
                let next = (0..from.unwrap_or(0)).rfind(is_enabled);
                let next = next.or_else(|| goes_around.then(last_enabled)?);
                next.or(from).or_else(first_enabled)
            }
            "home" => first_enabled(),
            "end" => last_enabled(),
            "pageup" => {
                let page = self.page_item_count(window);
                near(from.unwrap_or(0).saturating_sub(page), false)
            }
            "pagedown" => {
                let page = self.page_item_count(window);
                near((from.unwrap_or(0) + page).min(last), true)
            }
            _ => None,
        }
    }

    /// Goes to a row with a key that has no modifiers.
    fn go_to_row(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.row_selectable {
            return;
        }
        let goes_around = self.goes_around(cx);
        if let Some(row) = self.row_for_key(key, goes_around, window, cx) {
            self.select_row_by_key(row, Modifiers::default(), window, cx);
        }
    }

    /// The keys that are there only when several rows can be chosen.
    pub(super) fn on_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.choosing.is_none()
            || !self.row_selectable
            || !self.selection_mode.is_row()
            || !self.focus_handle.is_focused(window)
            || self.delegate.loading(cx)
        {
            return;
        }
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if self.on_choice_key(keystroke, window, cx) {
            return cx.stop_propagation();
        }
        // The same keys without Shift and Ctrl are actions.
        if !modifiers.modified() || !takes_modifiers(modifiers, true) {
            return;
        }
        // A range ends at the last row, and the next press doesn't go around.
        let is_arrow = matches!(keystroke.key.as_str(), "up" | "down");
        if let Some(row) = self.row_for_key(&keystroke.key, false, window, cx) {
            if !is_arrow || self.selected_row != Some(row) {
                self.select_row_by_key(row, modifiers, window, cx);
            }
            cx.stop_propagation();
        }
    }

    /// Selects a cell for the keyboard, with the rows around it in sight. A key that goes to
    /// another column scrolls up or down only for the cell itself.
    fn select_cell_by_key(&mut self, row_ix: usize, col_ix: usize, cx: &mut Context<Self>) {
        let is_same_row = self.selected_cell().is_some_and(|(row, _)| row == row_ix);
        self.set_selected_cell(row_ix, col_ix, cx);
        if !is_same_row {
            self.scroll_in_context(row_ix, cx);
        } else if self.context_rows(cx).is_some() {
            self.vertical_scroll_handle
                .scroll_to_item(row_ix, ScrollStrategy::Nearest);
        }
    }

    fn context_rows(&self, cx: &App) -> Option<ContextRows> {
        let context_rows = self.options.context_rows;
        context_rows.resolve(Behavior::global(cx).context_rows)
    }

    fn scroll_in_context(&mut self, row_ix: usize, cx: &App) {
        if let Some(context_rows) = self.context_rows(cx) {
            context_rows.scroll_uniform_list(
                &self.vertical_scroll_handle,
                self.drawn_rows,
                row_ix,
                self.delegate.rows_count(cx),
            );
        }
    }

    pub(super) fn action_select_prev(
        &mut self,
        _: &SelectUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_count = self.delegate.rows_count(cx);
        if rows_count < 1 {
            return;
        }

        if self.selection_mode.is_cell() {
            if let Some((row_ix, col_ix)) = self.selected_cell {
                let new_row = if row_ix > 0 {
                    row_ix.saturating_sub(1)
                } else if self.goes_around(cx) {
                    rows_count.saturating_sub(1)
                } else {
                    row_ix
                };
                self.select_cell_by_key(new_row, col_ix, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        self.go_to_row("up", window, cx);
    }

    pub(super) fn action_select_next(
        &mut self,
        _: &SelectDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_count = self.delegate.rows_count(cx);
        if rows_count < 1 {
            return;
        }

        if self.selection_mode.is_cell() {
            if let Some((row_ix, col_ix)) = self.selected_cell {
                let new_row = if row_ix < rows_count.saturating_sub(1) {
                    row_ix + 1
                } else if self.goes_around(cx) {
                    0
                } else {
                    row_ix
                };
                self.select_cell_by_key(new_row, col_ix, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        self.go_to_row("down", window, cx);
    }

    pub(super) fn action_select_first_column(
        &mut self,
        _: &SelectFirst,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection_mode.is_cell() {
            if let Some((row_ix, _)) = self.selected_cell {
                self.select_cell_by_key(row_ix, 0, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        if self.choosing.is_some() && self.selection_mode.is_row() {
            return self.go_to_row("home", window, cx);
        }
        self.set_selected_col(0, cx);
    }

    pub(super) fn action_select_last_column(
        &mut self,
        _: &SelectLast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let columns_count = self.delegate.columns_count(cx);

        if self.selection_mode.is_cell() {
            if let Some((row_ix, _)) = self.selected_cell {
                self.select_cell_by_key(row_ix, columns_count.saturating_sub(1), cx);
            } else {
                self.select_cell_by_key(0, columns_count.saturating_sub(1), cx);
            }
            return;
        }

        if self.choosing.is_some() && self.selection_mode.is_row() {
            return self.go_to_row("end", window, cx);
        }
        self.set_selected_col(columns_count.saturating_sub(1), cx);
    }

    pub(super) fn action_select_page_up(
        &mut self,
        _: &SelectPageUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selection_mode.is_cell() {
            let step = self.page_item_count(window);
            if let Some((row_ix, col_ix)) = self.selected_cell {
                let target = row_ix.saturating_sub(step);
                self.select_cell_by_key(target, col_ix, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        self.go_to_row("pageup", window, cx);
    }

    pub(super) fn action_select_page_down(
        &mut self,
        _: &SelectPageDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows_count = self.delegate.rows_count(cx);
        if rows_count == 0 {
            return;
        }

        if self.selection_mode.is_cell() {
            let step = self.page_item_count(window);
            if let Some((row_ix, col_ix)) = self.selected_cell {
                let max_row = rows_count.saturating_sub(1);
                let target = (row_ix + step).min(max_row);
                self.select_cell_by_key(target, col_ix, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        self.go_to_row("pagedown", window, cx);
    }

    pub(super) fn action_select_prev_col(
        &mut self,
        _: &SelectPrevColumn,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let columns_count = self.delegate.columns_count(cx);

        if self.selection_mode.is_cell() {
            if let Some((row_ix, col_ix)) = self.selected_cell {
                let new_col = if col_ix > 0 {
                    col_ix.saturating_sub(1)
                } else if self.goes_around(cx) {
                    columns_count.saturating_sub(1)
                } else {
                    col_ix
                };
                self.select_cell_by_key(row_ix, new_col, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        let mut selected_col = self.selected_col.unwrap_or(0);
        if selected_col > 0 {
            selected_col = selected_col.saturating_sub(1);
        } else {
            if self.goes_around(cx) {
                selected_col = columns_count.saturating_sub(1);
            }
        }
        self.set_selected_col(selected_col, cx);
    }

    pub(super) fn action_select_next_col(
        &mut self,
        _: &SelectNextColumn,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let columns_count = self.delegate.columns_count(cx);

        if self.selection_mode.is_cell() {
            if let Some((row_ix, col_ix)) = self.selected_cell {
                let new_col = if col_ix < columns_count.saturating_sub(1) {
                    col_ix + 1
                } else if self.goes_around(cx) {
                    0
                } else {
                    col_ix
                };
                self.select_cell_by_key(row_ix, new_col, cx);
            } else {
                self.select_cell_by_key(0, 0, cx);
            }
            return;
        }

        let mut selected_col = self.selected_col.unwrap_or(0);
        if selected_col < columns_count.saturating_sub(1) {
            selected_col += 1;
        } else {
            if self.goes_around(cx) {
                selected_col = 0;
            }
        }

        self.set_selected_col(selected_col, cx);
    }

    /// Scroll table when mouse position is near the edge of the table bounds.
    fn scroll_table_by_col_resizing(
        &mut self,
        mouse_position: Point<Pixels>,
        col_group: &ColGroup,
    ) {
        // Do nothing if pos out of the table bounds right for avoid scroll to the right.
        if mouse_position.x > self.bounds.right() {
            return;
        }

        let mut offset = self.horizontal_scroll_handle.offset();
        let col_bounds = col_group.bounds;

        if mouse_position.x < self.bounds.left()
            && col_bounds.right() < self.bounds.left() + px(20.)
        {
            offset.x += px(1.);
        } else if mouse_position.x > self.bounds.right()
            && col_bounds.right() > self.bounds.right() - px(20.)
        {
            offset.x -= px(1.);
        }

        self.horizontal_scroll_handle.set_offset(offset);
    }

    /// The `ix`` is the index of the col to resize,
    /// and the `size` is the new size for the col.
    fn resize_cols(&mut self, ix: usize, size: Pixels, _: &mut Window, cx: &mut Context<Self>) {
        if !self.col_resizable {
            return;
        }

        let mut changed = false;
        if let Some(col_group) = self.col_groups.get_mut(ix) {
            if col_group.is_resizable() {
                let new_width = size.clamp(col_group.column.min_width, col_group.column.max_width);
                if col_group.width != new_width {
                    col_group.width = new_width;
                    changed = true;
                }
            }
        }

        if changed {
            self.update_header_layout(cx);
            cx.notify();
        }
    }

    fn perform_sort(&mut self, col_ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sortable {
            return;
        }

        let sort = self.col_groups.get(col_ix).and_then(|g| g.column.sort);
        if sort.is_none() {
            return;
        }

        let sort = sort.unwrap();
        let sort = match sort {
            ColumnSort::Ascending => ColumnSort::Default,
            ColumnSort::Descending => ColumnSort::Ascending,
            ColumnSort::Default => ColumnSort::Descending,
        };

        for (ix, col_group) in self.col_groups.iter_mut().enumerate() {
            if ix == col_ix {
                col_group.column.sort = Some(sort);
            } else {
                if col_group.column.sort.is_some() {
                    col_group.column.sort = Some(ColumnSort::Default);
                }
            }
        }

        self.delegate_mut().perform_sort(col_ix, sort, window, cx);

        cx.notify();
    }

    fn move_column(
        &mut self,
        col_ix: usize,
        to_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if col_ix == to_ix {
            return;
        }

        self.delegate.move_column(col_ix, to_ix, window, cx);
        let col_group = self.col_groups.remove(col_ix);
        self.col_groups.insert(to_ix, col_group);

        cx.emit(TableEvent::MoveColumn(col_ix, to_ix));
        cx.notify();
    }

    /// Resolve the insertion gap for a column-header drag at the window
    /// coordinate `x`, or `None` when dropping there would not move the
    /// dragged column at `drag_col_ix`.
    fn drag_gap_at(&self, x: Pixels, drag_col_ix: usize) -> Option<usize> {
        let fixed_count = self.fixed_left_cols_count();

        // Only reorder columns within a region. Rendering pins the first
        // `fixed_count` columns, so moving one across regions would change the
        // pinned set without updating the `fixed` flags.
        let drag_in_fixed = drag_col_ix < fixed_count;
        let pointer_in_fixed = fixed_count > 0 && x < self.fixed_head_cols_bounds.right();
        if drag_in_fixed != pointer_in_fixed {
            return None;
        }

        // Columns scrolled beneath the fixed region keep stale bounds, so
        // resolve `x` against the fixed columns alone when it falls in that
        // region, and against the visible scrollable columns otherwise.
        let candidates = if pointer_in_fixed {
            0..fixed_count
        } else {
            self.calculate_visible_leaf_col_range(fixed_count).0
        };

        // The gap sits after the last candidate column whose center is left of `x`.
        let mut gap = candidates.start;
        for ix in candidates {
            if x < self.col_groups[ix].bounds.center().x {
                break;
            }
            gap = ix + 1;
        }

        // No gap if dropping there would put the dragged column back to
        // where it already is.
        if gap == drag_col_ix || gap == drag_col_ix + 1 {
            None
        } else {
            Some(gap)
        }
    }

    /// Dispatch delegate's `load_more` method when the visible range is near the end.
    fn load_more_if_need(
        &mut self,
        rows_count: usize,
        visible_end: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let threshold = self.delegate.load_more_threshold();
        // Securely handle subtract logic to prevent attempt to subtract with overflow
        if visible_end >= rows_count.saturating_sub(threshold) {
            if !self.delegate.has_more(cx) {
                return;
            }

            self._load_more_task = cx.spawn_in(window, async move |view, window| {
                _ = view.update_in(window, |view, window, cx| {
                    view.delegate.load_more(window, cx);
                });
            });
        }
    }

    fn update_visible_range_if_need(
        &mut self,
        visible_range: Range<usize>,
        axis: Axis,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Skip when visible range is only 1 item.
        // The visual_list will use first item to measure.
        if visible_range.len() <= 1 {
            return;
        }

        if axis == Axis::Vertical {
            if self.visible_range.rows == visible_range {
                return;
            }
            self.delegate_mut()
                .visible_rows_changed(visible_range.clone(), window, cx);
            self.visible_range.rows = visible_range;
        } else {
            if self.visible_range.cols == visible_range {
                return;
            }
            self.delegate_mut()
                .visible_columns_changed(visible_range.clone(), window, cx);
            self.visible_range.cols = visible_range;
        }
    }

    fn render_cell(
        &self,
        _row_ix: Option<usize>,
        col_ix: usize,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Div {
        let Some(col_group) = self.col_groups.get(col_ix) else {
            return div();
        };

        let col_width = col_group.width;
        let col_padding = col_group.column.paddings;

        div()
            .w(col_width)
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .table_cell_size(self.options.size)
            .map(|this| match col_padding {
                Some(padding) => this
                    .pl(padding.left)
                    .pr(padding.right)
                    .pt(padding.top)
                    .pb(padding.bottom),
                None => this,
            })
    }

    /// Show the selected column style only for a column selection. Selecting an individual cell
    /// must not highlight the column.
    fn render_col_wrap(
        &self,
        _row_ix: Option<usize>,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let el = h_flex().h_full();
        let selectable = self.col_selectable
            && self
                .col_groups
                .get(col_ix)
                .map(|col_group| col_group.column.selectable)
                .unwrap_or(false);

        // `selected_col()` is `None` outside column mode, so a selected cell
        // never leaves its column highlighted.
        if selectable && self.selected_col() == Some(col_ix) {
            el.bg(cx.theme().tokens.table_active)
        } else {
            el
        }
    }

    /// Draw the other half of the resize band on the left edge of column `ix`.
    /// Column `ix - 1` owns this boundary.
    ///
    /// Position the band absolutely so it takes no space in the header row.
    /// Paint it after this column's cell so a drag starts a resize rather than
    /// a reorder.
    fn render_leading_resize_handle(
        &self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(prev) = ix.checked_sub(1).filter(|ix| self.is_col_resizable(*ix)) else {
            return div().into_any_element();
        };

        self.resize_handle_band(prev, ("resizable-handle-leading", ix).into(), cx)
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(HANDLE_PADDING)
            .into_any_element()
    }

    /// The half of column `ix`'s resize handle that lies inside column `ix`,
    /// along with the hairline that marks the boundary.
    ///
    /// It is [`HANDLE_PADDING`] wide, like the half on the far side, so the
    /// grab area is symmetric about the boundary. The negative margin keeps
    /// the band's net contribution to the header row zero, and `justify_end`
    /// pins the hairline to the column edge.
    fn render_resize_handle(
        &self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if !self.is_col_resizable(ix) {
            return div().into_any_element();
        }

        let group_id = SharedString::from(format!("resizable-handle:{}", ix));

        self.resize_handle_band(ix, ("resizable-handle", ix).into(), cx)
            .group(group_id.clone())
            .h_full()
            .w(HANDLE_PADDING)
            .ml(-HANDLE_PADDING)
            .justify_end()
            .items_center()
            .child(
                div()
                    .h_full()
                    .justify_center()
                    .bg(cx.theme().table_row_border)
                    .group_hover(&group_id, |this| this.bg(cx.theme().border).h_full())
                    .w(px(1.)),
            )
            .into_any_element()
    }

    fn is_col_resizable(&self, ix: usize) -> bool {
        self.col_resizable
            && self
                .col_groups
                .get(ix)
                .map(|col| col.is_resizable())
                .unwrap_or(false)
    }

    /// The interactive band that drags the boundary on the right of column
    /// `ix`, carrying no styling that places or paints it.
    ///
    /// Later siblings get the first chance to handle a drag. A single band
    /// across the boundary would lose its outer half to the next header cell
    /// and start a column reorder instead. Draw one band in each adjacent `th`
    /// after its own cell so both halves sit above the cells they overlap.
    fn resize_handle_band(
        &self,
        ix: usize,
        id: ElementId,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        h_flex()
            .id(id)
            .occlude()
            .cursor_col_resize()
            .on_drag_move(
                cx.listener(move |view, e: &DragMoveEvent<ResizeColumn>, window, cx| {
                    match e.drag(cx) {
                        ResizeColumn((entity_id, ix)) => {
                            if cx.entity_id() != *entity_id {
                                return;
                            }

                            // sync col widths into real widths
                            // TODO: Consider to remove this, this may not need now.
                            // for (_, col_group) in view.col_groups.iter_mut().enumerate() {
                            //     col_group.width = col_group.bounds.size.width;
                            // }

                            let ix = *ix;
                            view.resizing_col = Some(ix);

                            let col_group = view
                                .col_groups
                                .get(ix)
                                .expect("BUG: invalid col index")
                                .clone();

                            view.resize_cols(
                                ix,
                                e.event.position.x - HANDLE_SIZE - col_group.bounds.left(),
                                window,
                                cx,
                            );

                            // scroll the table if the drag is near the edge
                            view.scroll_table_by_col_resizing(e.event.position, &col_group);
                        }
                    };
                }),
            )
            .on_drag(ResizeColumn((cx.entity_id(), ix)), |drag, _, _, cx| {
                cx.stop_propagation();
                gpui_base::drag_adjusts(cx);
                cx.new(|_| drag.clone())
            })
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _, _, cx| {
                    if view.resizing_col.is_none() {
                        return;
                    }

                    view.resizing_col = None;

                    let new_widths = view.col_groups.iter().map(|g| g.width).collect();
                    cx.emit(TableEvent::ColumnWidthsChanged(new_widths));
                    cx.notify();
                }),
            )
    }

    /// Inset the header fill's corner radius inside the 1px table border. GPUI
    /// clips to rectangles, so square corners would extend past the border's
    /// arc.
    fn header_corner_radius(&self, cx: &App) -> Pixels {
        if self.options.bordered {
            concentric_radius(cx.theme().radius, px(1.))
        } else {
            px(0.)
        }
    }

    /// Render the row header cell (when cell_selectable is enabled)
    fn render_row_header_cell(
        &self,
        row_ix: usize,
        is_head: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(("row-header", row_ix))
            .w_3()
            .h_full()
            .border_r_1()
            .border_color(cx.theme().table_row_border)
            .bg(cx.theme().tokens.table_head)
            .when(is_head, |this| {
                this.rounded_tl(self.header_corner_radius(cx))
            })
            .flex_shrink_0()
            .table_cell_size(self.options.size)
            .when(!is_head, |this| {
                this.when(self.row_selectable, |this| {
                    this.on_click(cx.listener(move |table, e, window, cx| {
                        table.on_row_left_click(e, row_ix, window, cx);
                        // The row would hear it too.
                        cx.stop_propagation();
                    }))
                })
            })
    }

    fn render_sort_icon(
        &self,
        col_ix: usize,
        col_group: &ColGroup,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.sortable {
            return None;
        }

        let Some(sort) = col_group.column.sort else {
            return None;
        };

        let (icon, is_on) = match sort {
            ColumnSort::Ascending => (IconName::SortAscending, true),
            ColumnSort::Descending => (IconName::SortDescending, true),
            ColumnSort::Default => (IconName::ChevronsUpDown, false),
        };

        Some(
            div()
                .id(("icon-sort", col_ix))
                .p(px(2.))
                .rounded(cx.theme().radius / 2.)
                .map(|this| match is_on {
                    true => this,
                    false => this.opacity(0.5),
                })
                .hover(|this| this.bg(cx.theme().tokens.secondary).opacity(7.))
                .active(|this| this.bg(cx.theme().tokens.secondary_active).opacity(1.))
                .on_click(
                    cx.listener(move |table, _, window, cx| table.perform_sort(col_ix, window, cx)),
                )
                .child(
                    Icon::new(icon)
                        .size_3()
                        .text_color(cx.theme().secondary_foreground),
                ),
        )
    }

    /// Render the column header.
    /// The children must be one by one items.
    /// Because the horizontal scroll handle will use the child_item_bounds to
    /// calculate the item position for itself's `scroll_to_item` method.
    fn render_th(&mut self, col_ix: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let entity_id = cx.entity_id();
        let col_group = self.col_groups.get(col_ix).expect("BUG: invalid col index");

        let movable = self.col_movable && col_group.column.movable;
        let paddings = col_group.column.paddings;
        let name = col_group.column.name.clone();

        h_flex()
            .h_full()
            .child(
                self.render_cell(None, col_ix, window, cx)
                    .id(("col-header", col_ix))
                    .test_support()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.on_col_head_click(col_ix, window, cx);
                    }))
                    .child(
                        h_flex()
                            .size_full()
                            .justify_between()
                            .items_center()
                            .child(self.delegate.render_th(col_ix, window, cx))
                            .when_some(paddings, |this, paddings| {
                                // Leave right space for the sort icon, if this column have custom padding
                                let offset_pr =
                                    self.options.size.table_cell_padding().right - paddings.right;
                                this.pr(offset_pr.max(px(0.)))
                            })
                            .children(self.render_sort_icon(col_ix, &col_group, window, cx)),
                    )
                    .when(movable, |this| {
                        this.on_drag(
                            DragColumn {
                                entity_id,
                                col_ix,
                                name,
                                width: col_group.width,
                            },
                            |drag, _, _, cx| {
                                cx.stop_propagation();
                                cx.new(|_| drag.clone())
                            },
                        )
                        .map(|mut this| {
                            self.options.drag_distance.give_to(&mut this, cx);
                            this
                        })
                    })
                    .map(|this| {
                        // Draw the insertion indicator on the left edge of the gap
                        // column, or on the right edge of the last column for the
                        // trailing gap. Use an absolutely positioned overlay instead
                        // of a border, to avoid shifting the cell content.
                        let last_gap = col_ix + 1 == self.col_groups.len();
                        match self.col_drag_gap {
                            Some(gap)
                                if cx.has_active_drag()
                                    && (gap == col_ix || (last_gap && gap == col_ix + 1)) =>
                            {
                                let right_side = gap == col_ix + 1;
                                this.relative().child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .bottom_0()
                                        .w(px(2.))
                                        .map(|d| if right_side { d.right_0() } else { d.left_0() })
                                        .bg(cx.theme().drag_border),
                                )
                            }
                            _ => this,
                        }
                    }),
            )
            // resize handle cell right side
            .child(self.render_resize_handle(col_ix, window, cx))
            // resize handle cell left side
            .child(self.render_leading_resize_handle(col_ix, window, cx))
            // to save the bounds of this col.
            .on_prepaint({
                let view = cx.entity().clone();
                move |bounds, _, cx| view.update(cx, |r, _| r.col_groups[col_ix].bounds = bounds)
            })
    }

    /// Compute the visible non-fixed leaf-column range for header rendering.
    ///
    /// Returns `(visible_range, left_spacer_width)` where:
    /// - `visible_range` is the column-index range that should be rendered.
    /// - `left_spacer_width` totals the widths of off-screen columns on the
    ///   left. A spacer div of that width keeps visible columns in position.
    ///
    /// On the first frame `self.bounds` is zero, so a fallback that covers all
    /// columns is returned to avoid a blank header on initial paint.
    fn calculate_visible_leaf_col_range(
        &self,
        left_columns_count: usize,
    ) -> (Range<usize>, Pixels) {
        let total_cols = self.col_groups.len();

        if self.bounds.size.width == px(0.) {
            return (left_columns_count..total_cols, px(0.));
        }

        let fixed_width = self.fixed_head_cols_bounds.size.width;
        let available_width = (self.bounds.size.width - fixed_width).max(px(0.));
        // Scrolling right makes the offset negative. Negate it to get the
        // distance from the left edge.
        let scroll_x = (-self.horizontal_scroll_handle.offset().x).max(px(0.));

        // Walk left-to-right through non-fixed columns to find the first one
        // whose right edge enters the viewport. The accumulated width of the
        // skipped columns becomes the left spacer width.
        let mut range_start = left_columns_count;
        let mut left_spacer = px(0.);
        let mut cumulative = px(0.);
        for i in left_columns_count..total_cols {
            let right_edge = cumulative + self.col_groups[i].width;
            if right_edge > scroll_x {
                range_start = i;
                left_spacer = cumulative;
                break;
            }
            cumulative = right_edge;
        }

        // Continue from `range_start` (skipping already-scanned columns) to
        // find the last column still within the viewport. The 200 px overdraw
        // buffer prevents a visible flash when the user scrolls quickly.
        let right_bound = scroll_x + available_width + px(200.);
        let mut range_end = total_cols;
        let mut cumulative = left_spacer; // already summed widths before `range_start`
        for i in range_start..total_cols {
            cumulative += self.col_groups[i].width;
            if cumulative > right_bound {
                range_end = (i + 1).min(total_cols);
                break;
            }
        }

        (range_start..range_end, left_spacer)
    }

    fn render_table_header(
        &mut self,
        left_columns_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let view = cx.entity().clone();
        let horizontal_scroll_handle = self.horizontal_scroll_handle.clone();

        // Header leaf-column virtualization.
        //
        // `render_th` builds interactive elements with resize listeners.
        // Calling it for every column every frame takes linear time. At 1,000
        // or more columns that alone drops the frame rate below 60 fps even in
        // release mode.
        //
        // We restrict rendering to the columns currently visible inside the
        // overflow-scroll viewport, surrounding them with inert spacer divs:
        //
        //   [left_spacer] [visible columns…] [right_spacer] [last_empty_col]
        //
        // The spacers preserve the flex container's total content width so that
        // the scrollbar range stays correct.
        let total_cols = self.col_groups.len();
        let (visible_col_range, left_spacer) =
            self.calculate_visible_leaf_col_range(left_columns_count);

        let layout_len = self.header_layout.len();

        // Reset fixed head columns bounds, if no fixed columns are present
        if left_columns_count == 0 && !self.has_checks() {
            self.fixed_head_cols_bounds = Bounds::default();
        }

        // A fixed column stays among the fixed ones, which don't scroll.
        let table = cx.entity_id();
        let is_scrolled = move |drag: &DragColumn, _: &App| {
            drag.entity_id == table && drag.col_ix >= left_columns_count
        };
        let edge_scroll = self.options.edge_scrolling.only_for(
            DragKind::matching(is_scrolled),
            horizontal_scroll_handle.clone(),
            Axis::Horizontal,
            cx,
        );

        let row_height = self.row_height(window);
        let has_checks = self.has_checks();
        let corner = self.header_corner_radius(cx);
        // The leftmost fill takes the top-left corner.
        let row_header = self.cell_selectable && self.row_header;
        let mut header = self.delegate_mut().render_header(window, cx);
        let style = header.style().clone();
        let layout = self.header_layout.clone();

        header
            .h_flex()
            .w_full()
            .flex_shrink_0()
            .rounded_t(corner)
            .bg(cx.theme().tokens.table_head)
            .text_color(cx.theme().table_head_foreground)
            .refine_style(&style)
            .on_drag_move(cx.listener(|table, e: &DragMoveEvent<DragColumn>, _, cx| {
                let drag = e.drag(cx);
                let (drag_entity_id, drag_col_ix) = (drag.entity_id, drag.col_ix);

                let gap =
                    if drag_entity_id == cx.entity_id() && e.bounds.contains(&e.event.position) {
                        table.drag_gap_at(e.event.position.x, drag_col_ix)
                    } else {
                        None
                    };

                if table.col_drag_gap != gap {
                    table.col_drag_gap = gap;
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(|table, drag: &DragColumn, window, cx| {
                if drag.entity_id != cx.entity_id() {
                    return;
                }

                // Insert the dragged column into the indicated gap.
                let Some(gap) = table.col_drag_gap.take() else {
                    return;
                };
                let to_ix = if drag.col_ix < gap { gap - 1 } else { gap };
                table.move_column(drag.col_ix, to_ix, window, cx);
            }))
            .when(row_header, |this| {
                this.child(self.render_row_header_cell(0, true, cx))
            })
            .when(left_columns_count > 0 || has_checks, |this| {
                let view = view.clone();
                // Render the place above the checkboxes, and left fixed columns
                this.child(
                    h_flex()
                        .relative()
                        .h_full()
                        .when(!row_header, |this| this.rounded_tl(corner))
                        .bg(cx.theme().tokens.table_head)
                        .child(v_flex().min_w_full().flex_shrink_0().children(
                            layout.iter().enumerate().map(|(_row_ix, row_cells)| {
                                h_flex()
                                    .min_w_full()
                                    .h(row_height)
                                    .border_b_1()
                                    .border_color(cx.theme().border)
                                    .when(has_checks, |this| this.child(check_place()))
                                    .children(row_cells.iter().filter_map(|cell| {
                                        if cell.start_leaf_col_ix < left_columns_count {
                                            if cell.is_leaf {
                                                if let Some(ix) = cell.leaf_col_ix {
                                                    return Some(
                                                        self.render_th(ix, window, cx)
                                                            .into_any_element(),
                                                    );
                                                }
                                            } else {
                                                return Some(
                                                    self.delegate_mut()
                                                        .render_group_th(
                                                            &cell.label,
                                                            cell.col_span,
                                                            cell.width,
                                                            window,
                                                            cx,
                                                        )
                                                        .into_any_element(),
                                                );
                                            }
                                        }
                                        None
                                    }))
                            }),
                        ))
                        .when(left_columns_count > 0, |this| this.child(fixed_line(cx)))
                        .on_prepaint(move |bounds, _, cx| {
                            view.update(cx, |r, _| r.fixed_head_cols_bounds = bounds)
                        }),
                )
            })
            .child(
                // Columns
                h_flex()
                    .id("table-head")
                    .size_full()
                    .overflow_scroll()
                    .relative()
                    .track_scroll(&horizontal_scroll_handle)
                    .rounded_tr(corner)
                    .when(
                        left_columns_count == 0 && !row_header && !has_checks,
                        |this| this.rounded_tl(corner),
                    )
                    .bg(cx.theme().tokens.table_head)
                    .child(v_flex().min_w_full().flex_shrink_0().children(
                        layout.iter().enumerate().map(|(row_ix, row_cells)| {
                            let is_leaf_row = row_ix + 1 == layout_len;
                            h_flex()
                                .min_w_full()
                                .h(row_height)
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .map(|this| {
                                    if is_leaf_row {
                                        // Render only leaf columns in `visible_range`. Two spacer
                                        // divs preserve the full content width and scrollbar range.
                                        this.when(left_spacer > px(0.), |r| {
                                            r.child(div().w(left_spacer).h_full().flex_shrink_0())
                                        })
                                        .children(row_cells.iter().filter_map(|cell| {
                                            if cell.is_leaf {
                                                let ix = cell.leaf_col_ix?;
                                                if !visible_col_range.contains(&ix) {
                                                    return None;
                                                }
                                                Some(
                                                    self.render_th(ix, window, cx)
                                                        .into_any_element(),
                                                )
                                            } else {
                                                None
                                            }
                                        }))
                                        .when(visible_col_range.end < total_cols, |r| {
                                            let right_spacer: Pixels = self.col_groups
                                                [visible_col_range.end..total_cols]
                                                .iter()
                                                .map(|g| g.width)
                                                .sum();
                                            r.child(div().w(right_spacer).h_full().flex_shrink_0())
                                        })
                                        .child(self.delegate.render_last_empty_col(window, cx))
                                    } else {
                                        // Group header rows have far fewer cells (one per group),
                                        // so the cost of rendering all of them is negligible.
                                        this.children(row_cells.iter().filter_map(|cell| {
                                            if cell.start_leaf_col_ix >= left_columns_count {
                                                if cell.is_leaf {
                                                    if let Some(ix) = cell.leaf_col_ix {
                                                        return Some(
                                                            self.render_th(ix, window, cx)
                                                                .into_any_element(),
                                                        );
                                                    }
                                                } else {
                                                    return Some(
                                                        self.delegate_mut()
                                                            .render_group_th(
                                                                &cell.label,
                                                                cell.col_span,
                                                                cell.width,
                                                                window,
                                                                cx,
                                                            )
                                                            .into_any_element(),
                                                    );
                                                }
                                            }
                                            None
                                        }))
                                        .child(self.delegate.render_last_empty_col(window, cx))
                                    }
                                })
                        }),
                    )),
            )
            .children(edge_scroll)
    }

    #[allow(clippy::too_many_arguments)]
    fn render_table_row(
        &mut self,
        row_ix: usize,
        rows_count: usize,
        left_columns_count: usize,
        col_sizes: Rc<Vec<gpui::Size<Pixels>>>,
        columns_count: usize,
        is_filled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let is_stripe_row = self.options.stripe && row_ix % 2 != 0;
        // `selected_row()` is `None` outside row mode, so a selected cell or
        // column never highlights its row.
        let is_cursor = self.selected_row() == Some(row_ix);
        let key = self
            .choosing
            .as_ref()
            .and_then(|_| self.delegate.row_key(row_ix, cx));
        let is_selected = match &self.choosing {
            Some(choosing) => key.as_ref().is_some_and(|key| choosing.is_chosen(key)),
            None => is_cursor,
        };
        // Where the keys are shows only when that isn't a chosen row.
        let is_marked = is_cursor && !is_selected && self.focus_handle.is_focused(window);
        let has_checks = self.has_checks();
        let view = cx.entity().clone();
        let row_height = self.row_height(window);

        if row_ix < rows_count {
            let is_last_row = row_ix + 1 == rows_count;
            let is_enabled = self.delegate.is_row_enabled(row_ix, cx);
            let need_render_border = is_selected || !is_last_row || !is_filled;

            let mut tr = self.delegate.render_tr(row_ix, window, cx);
            self.options.drag_distance.give_to(&mut tr, cx);
            let style = tr.style().clone();

            tr.test_support()
                .role(gpui::Role::Row)
                .aria_selected(is_selected)
                .h_flex()
                .w_full()
                .h(row_height)
                .when(need_render_border, |this| {
                    this.border_b_1().border_color(cx.theme().table_row_border)
                })
                .when(is_stripe_row, |this| this.bg(cx.theme().tokens.table_even))
                .when(!is_enabled, |this| {
                    this.text_color(cx.theme().muted_foreground)
                })
                .refine_style(&style)
                .hover(|this| {
                    if is_selected || !is_enabled || self.right_clicked_row == Some(row_ix) {
                        this
                    } else {
                        this.bg(cx.theme().tokens.table_hover)
                    }
                })
                .when(self.cell_selectable && self.row_header, |this| {
                    this.child(self.render_row_header_cell(row_ix, false, cx))
                })
                .when(left_columns_count > 0 || has_checks, |this| {
                    // The checkbox, and left fixed columns
                    this.child(
                        h_flex()
                            .relative()
                            .h_full()
                            .when(has_checks, |this| {
                                let check = key.is_some().then(|| {
                                    let on_check = cx.listener(move |table, _, window, cx| {
                                        cx.stop_propagation();
                                        table.on_check(row_ix, window, cx);
                                    });
                                    Checkbox::new("choose")
                                        .checked(is_selected)
                                        .disabled(!is_enabled)
                                        // The table has the focus, and its keys choose too.
                                        .tab_stop(false)
                                        .on_click(on_check)
                                });
                                let place = check_place()
                                    .id(("check", row_ix))
                                    .children(check)
                                    // A press beside the box is for the box too.
                                    .on_click(cx.listener(move |table, _, window, cx| {
                                        cx.stop_propagation();
                                        if table.delegate.row_key(row_ix, cx).is_some() {
                                            table.on_check(row_ix, window, cx);
                                        }
                                    }));
                                this.child(place)
                            })
                            .children({
                                let mut items = Vec::with_capacity(left_columns_count);

                                (0..left_columns_count).for_each(|col_ix| {
                                    let is_cell_selected =
                                        self.selected_cell() == Some((row_ix, col_ix));
                                    let is_cell_right_clicked =
                                        self.right_clicked_cell == Some((row_ix, col_ix));

                                    items.push(
                                        self.render_col_wrap(Some(row_ix), col_ix, window, cx)
                                            .child(
                                                self.render_cell(Some(row_ix), col_ix, window, cx)
                                                    .id(format!("table-cell:{}:{}", row_ix, col_ix))
                                                    .relative()
                                                    .child(self.measure_render_td(
                                                        row_ix, col_ix, window, cx,
                                                    ))
                                                    .when(is_cell_selected, |this| {
                                                        this.child(
                                                            div()
                                                                .absolute()
                                                                .inset_0()
                                                                .bg(cx.theme().tokens.table_active),
                                                        )
                                                    })
                                                    .when(
                                                        is_cell_right_clicked && !is_cell_selected,
                                                        |this| {
                                                            this.child(
                                                                div()
                                                                    .absolute()
                                                                    .inset_0()
                                                                    .border_1()
                                                                    .border_color(
                                                                        cx.theme()
                                                                            .table_active_border
                                                                            .opacity(0.5),
                                                                    ),
                                                            )
                                                        },
                                                    )
                                                    .when(self.cell_selectable, |this| {
                                                        this.on_click(cx.listener(
                                                            move |table, e, window, cx| {
                                                                table.on_cell_click(
                                                                    e, row_ix, col_ix, window, cx,
                                                                );
                                                            },
                                                        ))
                                                        .on_mouse_down(
                                                            MouseButton::Right,
                                                            cx.listener(
                                                                move |table, e, window, cx| {
                                                                    table.on_cell_right_click(
                                                                        e, row_ix, col_ix, window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ),
                                                        )
                                                    }),
                                            ),
                                    );
                                });

                                items
                            })
                            .when(left_columns_count > 0, |this| this.child(fixed_line(cx))),
                    )
                })
                .child(
                    h_flex()
                        .flex_1()
                        .h_full()
                        .overflow_hidden()
                        .relative()
                        .child(
                            crate::virtual_list::virtual_list(
                                view,
                                row_ix,
                                Axis::Horizontal,
                                col_sizes,
                                {
                                    move |table, visible_range: Range<usize>, window, cx| {
                                        table.update_visible_range_if_need(
                                            visible_range.clone(),
                                            Axis::Horizontal,
                                            window,
                                            cx,
                                        );

                                        let mut items = Vec::with_capacity(
                                            visible_range.end - visible_range.start,
                                        );

                                        visible_range.for_each(|col_ix| {
                                            let col_ix = col_ix + left_columns_count;
                                            let is_cell_selected =
                                                table.selected_cell() == Some((row_ix, col_ix));
                                            let is_cell_right_clicked =
                                                table.right_clicked_cell == Some((row_ix, col_ix));

                                            let el = table
                                                .render_col_wrap(Some(row_ix), col_ix, window, cx)
                                                .child(
                                                    table
                                                        .render_cell(
                                                            Some(row_ix),
                                                            col_ix,
                                                            window,
                                                            cx,
                                                        )
                                                        .id(format!(
                                                            "table-cell-{}:{}",
                                                            row_ix, col_ix
                                                        ))
                                                        .relative()
                                                        .child(table.measure_render_td(
                                                            row_ix, col_ix, window, cx,
                                                        ))
                                                        .when(is_cell_selected, |this| {
                                                            this.child(
                                                                div().absolute().inset_0().bg(cx
                                                                    .theme()
                                                                    .tokens
                                                                    .table_active),
                                                            )
                                                        })
                                                        .when(
                                                            is_cell_right_clicked
                                                                && !is_cell_selected,
                                                            |this| {
                                                                this.child(
                                                                    div()
                                                                        .absolute()
                                                                        .inset_0()
                                                                        .border_1()
                                                                        .border_color(
                                                                            cx.theme()
                                                                                .table_active_border
                                                                                .opacity(0.5),
                                                                        ),
                                                                )
                                                            },
                                                        )
                                                        .when(table.cell_selectable, |this| {
                                                            this.on_click(cx.listener(
                                                                move |table, e, window, cx| {
                                                                    cx.stop_propagation();
                                                                    table.on_cell_click(
                                                                        e, row_ix, col_ix, window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .on_mouse_down(
                                                                MouseButton::Right,
                                                                cx.listener(
                                                                    move |table, e, window, cx| {
                                                                        table.on_cell_right_click(
                                                                            e, row_ix, col_ix,
                                                                            window, cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                        }),
                                                );

                                            items.push(el);
                                        });

                                        items
                                    }
                                },
                            )
                            .with_scroll_handle(&self.horizontal_scroll_handle),
                        )
                        .child(self.delegate.render_last_empty_col(window, cx)),
                )
                // Row selected style
                .when(is_selected, |this| {
                    let bg = if cx.theme().list.active_highlight {
                        cx.theme().tokens.table_active
                    } else {
                        cx.theme().tokens.accent
                    };
                    this.bg(bg)
                })
                .when(is_marked, |this| {
                    this.relative().child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_1()
                            .border_color(cx.theme().table_active_border),
                    )
                })
                // Row right click row style
                .when(self.right_clicked_row == Some(row_ix), |this| {
                    this.border_color(gpui::transparent_white()).child(
                        div()
                            .top(if row_ix == 0 { px(0.) } else { px(-1.) })
                            .left(px(0.))
                            .right(px(0.))
                            .bottom(px(-1.))
                            .absolute()
                            .border_1()
                            .border_color(cx.theme().selection),
                    )
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e, window, cx| {
                        this.on_row_right_click(e, Some(row_ix), window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, e, window, cx| {
                    this.on_row_left_click(e, row_ix, window, cx);
                }))
                .into_any_element()
        } else {
            let cols_width: Pixels = self
                .col_groups
                .iter()
                .take(columns_count)
                .map(|col_group| col_group.width)
                .sum();

            // Render fake rows to fill the rest table space
            self.delegate
                .render_tr(row_ix, window, cx)
                .h_flex()
                .w_full()
                .h(row_height)
                .border_b_1()
                .border_color(cx.theme().table_row_border)
                .when(is_stripe_row, |this| this.bg(cx.theme().tokens.table_even))
                .when(self.cell_selectable && self.row_header, |this| {
                    // Render empty row header cell for fake rows
                    this.child(
                        div()
                            .w(px(40.))
                            .h_full()
                            .flex_shrink_0()
                            .table_cell_size(self.options.size),
                    )
                })
                .when(has_checks, |this| this.child(check_place()))
                // The fake cells paint nothing, so a single spacer as wide as all
                // the columns keeps the last empty column in place without laying
                // out one element per column.
                .child(div().flex_shrink_0().h_full().w(cols_width))
                .child(self.delegate.render_last_empty_col(window, cx))
                .into_any_element()
        }
    }

    /// Calculate the extra rows needed to fill the table empty space when `stripe` is true.
    fn calculate_extra_rows_needed(
        &self,
        total_height: Pixels,
        actual_height: Pixels,
        row_height: Pixels,
    ) -> usize {
        let mut extra_rows_needed = 0;

        let remaining_height = total_height - actual_height;
        if remaining_height > px(0.) {
            extra_rows_needed = (remaining_height / row_height).floor() as usize;
        }

        extra_rows_needed
    }

    #[inline]
    fn measure_render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        if !crate::measure_enable() {
            return self
                .delegate
                .render_td(row_ix, col_ix, window, cx)
                .into_any_element();
        }

        let start = std::time::Instant::now();
        let el = self.delegate.render_td(row_ix, col_ix, window, cx);
        self._measure.push(start.elapsed());
        el.into_any_element()
    }

    fn measure(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        if !crate::measure_enable() {
            return;
        }

        // Print avg measure time of each td
        if self._measure.len() > 0 {
            let total = self
                ._measure
                .iter()
                .fold(Duration::default(), |acc, d| acc + *d);
            let avg = total / self._measure.len() as u32;
            eprintln!(
                "last render {} cells total: {:?}, avg: {:?}",
                self._measure.len(),
                total,
                avg,
            );
        }
        self._measure.clear();
    }

    fn render_vertical_scrollbar(
        &mut self,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        Some(
            div()
                .absolute()
                .top(self.row_height(window) * self.header_layout.len().max(1) as f32)
                .right_0()
                .bottom_0()
                .w(Scrollbar::width())
                .child(
                    Scrollbar::vertical(&self.vertical_scroll_handle)
                        .viewport_from_layout()
                        .max_fps(60),
                ),
        )
    }

    fn render_horizontal_scrollbar(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .left(self.fixed_head_cols_bounds.size.width)
            .right_0()
            .bottom_0()
            .h(Scrollbar::width())
            .child(Scrollbar::horizontal(&self.horizontal_scroll_handle).viewport_from_layout())
    }
}

/// The place of a row's checkbox, and the one above it in the header.
fn check_place() -> Div {
    h_flex().w_8().h_full().flex_shrink_0().justify_center()
}

/// The line between the fixed columns and those that scroll.
fn fixed_line(cx: &App) -> Div {
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(1.))
        .bg(cx.theme().border)
}

/// The delegate's rows.
pub(crate) struct TableRows<'a, D> {
    delegate: &'a D,
    cx: &'a App,
}

impl<D: TableDelegate> Rows for TableRows<'_, D> {
    fn len(&self) -> usize {
        self.delegate.rows_count(self.cx)
    }

    fn key(&self, ix: usize) -> Option<SharedString> {
        self.delegate.row_key(ix, self.cx)
    }

    fn is_enabled(&self, ix: usize) -> bool {
        ix < self.len() && self.delegate.is_row_enabled(ix, self.cx)
    }
}

impl<D: TableDelegate> ChoosesRows for TableState<D> {
    type Rows<'a> = TableRows<'a, D>;

    fn rows<'a>(&'a self, cx: &'a App) -> TableRows<'a, D> {
        TableRows {
            delegate: &self.delegate,
            cx,
        }
    }

    fn choosing(&self) -> Option<&Choosing> {
        self.choosing.as_ref()
    }

    fn choosing_mut(&mut self) -> &mut Option<Choosing> {
        &mut self.choosing
    }

    fn cursor(&self, cx: &App) -> Option<usize> {
        let count = self.delegate.rows_count(cx);
        self.selected_row().filter(|row| *row < count)
    }

    fn move_cursor(&mut self, row: usize, _: &mut Window, cx: &mut Context<Self>) {
        self.select_row(row, cx);
    }

    fn follow_cursor(&mut self, row: usize, _: &mut Window, _: &mut Context<Self>) {
        // A selected cell or column stays, and nobody went to the row, so there's no event.
        self.selected_row = Some(row);
    }

    fn reveal_cursor(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self.selected_row() {
            self.vertical_scroll_handle
                .scroll_to_item(row, ScrollStrategy::Nearest);
            self.scroll_in_context(row, cx);
        }
    }

    fn tell_chosen(&mut self, keys: &[SharedString], window: &mut Window, cx: &mut Context<Self>) {
        self.delegate.set_chosen_keys(keys, window, cx);
    }

    fn ask_keys(
        &mut self,
        rows: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<Vec<SharedString>>> {
        self.delegate.load_keys(rows, window, cx)
    }
}

impl<D> Focusable for TableState<D>
where
    D: TableDelegate,
{
    fn focus_handle(&self, _cx: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}
impl<D> EventEmitter<TableEvent> for TableState<D> where D: TableDelegate {}

impl<D> Render for TableState<D>
where
    D: TableDelegate,
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.measure(window, cx);
        self.follow_rows(window, cx);

        let columns_count = self.delegate.columns_count(cx);
        let left_columns_count = self
            .col_groups
            .iter()
            .filter(|col| self.col_fixed && col.column.fixed == Some(ColumnFixed::Left))
            .count();
        let rows_count = self.delegate.rows_count(cx);
        let loading = self.delegate.loading(cx);

        let row_height = self.row_height(window);
        let total_height = self
            .vertical_scroll_handle
            .0
            .borrow()
            .base_handle
            .bounds()
            .size
            .height;
        let actual_height = row_height * rows_count as f32;
        let extra_rows_count =
            self.calculate_extra_rows_needed(total_height, actual_height, row_height);
        let render_rows_count = if self.options.stripe {
            rows_count + extra_rows_count
        } else {
            rows_count
        };
        let right_clicked_row = self.right_clicked_row;
        let is_filled = total_height > Pixels::ZERO && total_height <= actual_height;

        // The rows show as soon as they're there, so the loading view doesn't stay for them.
        let shows_loading = loading && {
            let delay = self.options.loading_delay;
            let delay = delay.resolve(Behavior::global(cx).loading_delay);
            self.loading.shows(loading, delay, cx)
        };
        if !loading && self.loading.is_active() {
            self.loading = LoadingState::default();
        }
        let loading_view = if shows_loading {
            let view = self.delegate.render_loading(self.options.size, window, cx);
            Some(after_loading_delay(view).into_any_element())
        } else {
            None
        };

        let empty_view = if rows_count == 0 && !loading {
            Some(
                div()
                    .size_full()
                    .child(self.delegate.render_empty(window, cx))
                    .into_any_element(),
            )
        } else {
            None
        };

        let edge_scrolling = &self.options.edge_scrolling;
        let handle = self.vertical_scroll_handle.clone();
        let edge_scroll = edge_scrolling.for_list(handle, Axis::Vertical, cx);

        let inner_table = v_flex()
            .id("table-inner")
            .size_full()
            .overflow_hidden()
            .child(self.render_table_header(left_columns_count, window, cx))
            .context_menu({
                let view = cx.entity().clone();
                move |this, window: &mut Window, cx: &mut Context<PopupMenu>| {
                    if let Some(row_ix) = view.read(cx).right_clicked_row {
                        view.update(cx, |menu, cx| {
                            menu.delegate_mut().context_menu(row_ix, this, window, cx)
                        })
                    } else {
                        this
                    }
                }
            })
            .map(|this| {
                if rows_count == 0 {
                    this.children(empty_view)
                } else {
                    this.child(
                        h_flex()
                            .id("table-body")
                            .flex_grow_1()
                            .size_full()
                            .children(edge_scroll)
                            .child(
                                uniform_list(
                                    "table-uniform-list",
                                    render_rows_count,
                                    cx.processor(
                                        move |table, visible_range: Range<usize>, window, cx| {
                                            table.drawn_rows = render_rows_count;
                                            // Use `col.width` for the current width.
                                            // `col.bounds.size.width` stays zero on the first frame
                                            // until prepaint.
                                            let col_sizes: Rc<Vec<gpui::Size<Pixels>>> = Rc::new(
                                                table
                                                    .col_groups
                                                    .iter()
                                                    .skip(left_columns_count)
                                                    .map(|col| gpui::Size {
                                                        width: col.width,
                                                        height: px(0.),
                                                    })
                                                    .collect(),
                                            );

                                            table.load_more_if_need(
                                                rows_count,
                                                visible_range.end,
                                                window,
                                                cx,
                                            );
                                            table.update_visible_range_if_need(
                                                visible_range.clone(),
                                                Axis::Vertical,
                                                window,
                                                cx,
                                            );

                                            if visible_range.end > rows_count {
                                                table.scroll_to_row(
                                                    std::cmp::min(
                                                        visible_range.start,
                                                        rows_count.saturating_sub(1),
                                                    ),
                                                    cx,
                                                );
                                            }

                                            let mut items = Vec::with_capacity(
                                                visible_range
                                                    .end
                                                    .saturating_sub(visible_range.start),
                                            );

                                            // Render fake rows to fill the table
                                            visible_range.for_each(|row_ix| {
                                                // Render real rows for available data
                                                items.push(table.render_table_row(
                                                    row_ix,
                                                    rows_count,
                                                    left_columns_count,
                                                    col_sizes.clone(),
                                                    columns_count,
                                                    is_filled,
                                                    window,
                                                    cx,
                                                ));
                                            });

                                            items
                                        },
                                    ),
                                )
                                .flex_grow_1()
                                .size_full()
                                .with_sizing_behavior(ListSizingBehavior::Auto)
                                .track_scroll(&self.vertical_scroll_handle)
                                .into_any_element(),
                            ),
                    )
                }
            });

        div()
            .size_full()
            .children(loading_view)
            .when(!shows_loading, |this| {
                this.child(inner_table)
                    .when(loading, |this| this.child(press_barrier()))
                    .child(ScrollableMask::new(
                        Axis::Horizontal,
                        &self.horizontal_scroll_handle,
                    ))
                    // Keep vertical scrolling inside the table. Skip empty
                    // tables because they don't render `uniform_list`, leaving
                    // the handle's offset and `max_offset` stale.
                    .when(rows_count > 0, |this| {
                        this.child(ScrollableMask::new(
                            Axis::Vertical,
                            &self.vertical_scroll_handle.0.borrow().base_handle,
                        ))
                    })
                    .when(right_clicked_row.is_some(), |this| {
                        this.on_mouse_down_out(cx.listener(|this, e, window, cx| {
                            this.on_row_right_click(e, None, window, cx);
                            cx.notify();
                        }))
                    })
            })
            .on_prepaint({
                let state = cx.entity();
                move |bounds, _, cx| state.update(cx, |state, _| state.bounds = bounds)
            })
            .when(!window.is_inspector_picking(cx), |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .size_full()
                        .when(self.options.scrollbar_visible.bottom, |this| {
                            this.child(self.render_horizontal_scrollbar(window, cx))
                        })
                        .when(
                            self.options.scrollbar_visible.right && rows_count > 0,
                            |this| this.children(self.render_vertical_scrollbar(window, cx)),
                        ),
                )
            })
    }
}
