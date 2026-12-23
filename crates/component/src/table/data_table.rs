use crate::styled::is_focus_visible;
use crate::{
    ActiveTheme, Sizable, Size, ThemeStyled as _,
    actions::{
        Cancel, SelectDown, SelectFirst, SelectLast, SelectNextColumn, SelectPageDown,
        SelectPageUp, SelectPrevColumn, SelectUp,
    },
    table::{TableDelegate, TableState},
};
use gpui::{
    App, Edges, Entity, Focusable, InteractiveElement, IntoElement, KeyBinding, ParentElement,
    RenderOnce, Styled, Window, div, prelude::FluentBuilder,
};
use gpui_base::EdgeScrolling;
use gpui_base::TestSupportExt as _;
use gpui_base::behavior::{ContextRows, DragDistance, EdgeScroll, LoadingDelay, Setting};

const CONTEXT: &'static str = "DataTable";
pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectPrevColumn, Some(CONTEXT)),
        KeyBinding::new("right", SelectNextColumn, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
        KeyBinding::new("pageup", SelectPageUp, Some(CONTEXT)),
        KeyBinding::new("pagedown", SelectPageDown, Some(CONTEXT)),
        KeyBinding::new("tab", SelectNextColumn, Some(CONTEXT)),
        KeyBinding::new("shift-tab", SelectPrevColumn, Some(CONTEXT)),
    ]);
}

pub(super) struct TableOptions {
    pub(super) scrollbar_visible: Edges<bool>,
    /// Set stripe style of the table.
    pub(super) stripe: bool,
    /// Set to use border style of the table.
    pub(super) bordered: bool,
    /// The cell size of the table.
    pub(super) size: Size,
    pub(super) context_rows: Setting<ContextRows>,
    pub(super) loading_delay: Setting<LoadingDelay>,
    pub(super) edge_scrolling: EdgeScrolling,
    pub(super) drag_distance: Setting<DragDistance>,
    pub(super) checkboxes: bool,
}

impl Default for TableOptions {
    fn default() -> Self {
        Self {
            scrollbar_visible: Edges::all(true),
            stripe: false,
            bordered: true,
            size: Size::default(),
            context_rows: Setting::Inherit,
            loading_delay: Setting::Inherit,
            edge_scrolling: EdgeScrolling::default(),
            drag_distance: Setting::Inherit,
            checkboxes: false,
        }
    }
}

/// A table element with support for row, column, and cell selection.
///
/// # Features
///
/// - Use virtual scrolling to render large datasets efficiently.
/// - Drag a column border to resize the column.
/// - Drag a column header to move the column.
/// - Pin columns to the left.
/// - Click a column header to sort.
/// - Right-click a row or cell to open a context menu.
///
/// # Cell Selection Mode
///
/// When you enable cell selection with [`TableState::cell_selectable()`]:
/// - Click a cell to select it.
/// - Select entire rows from the header column on the left. Use
///   [`TableState::row_header()`] to hide it.
/// - Move between cells with the arrow keys or Tab. Home, End, Page Up, and Page Down also work at
///   the cell level.
/// - Cells support right-click and double-click events.
///
/// See [`TableState`] for more details on cell selection.
///
/// # Example
///
/// ```rust,ignore
/// let table_state = cx.new(|cx| {
///     TableState::new(delegate, cx)
///         .cell_selectable(true)
///         .row_selectable(true)
/// });
///
/// DataTable::new(&table_state)
///     .stripe(true)
///     .bordered(true)
/// ```
#[derive(IntoElement)]
pub struct DataTable<D: TableDelegate> {
    state: Entity<TableState<D>>,
    options: TableOptions,
}

impl<D> DataTable<D>
where
    D: TableDelegate,
{
    /// Create a new DataTable element with the given [`TableState`].
    pub fn new(state: &Entity<TableState<D>>) -> Self {
        Self {
            state: state.clone(),
            options: TableOptions::default(),
        }
    }

    /// Set to use stripe style of the table, default to false.
    pub fn stripe(mut self, stripe: bool) -> Self {
        self.options.stripe = stripe;
        self
    }

    /// Set to use border style of the table, default to true.
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.options.bordered = bordered;
        self
    }

    /// Sets how many rows stay in sight above and below the selected one when a key moves the
    /// selection. The default is 2. [`Behavior`](gpui_base::behavior::Behavior) has the default for
    /// the whole application.
    pub fn context_rows(mut self, context_rows: impl Into<Setting<ContextRows>>) -> Self {
        self.options.context_rows = context_rows.into();
        self
    }

    /// Sets how long the table waits before it shows that it's loading. The default is 200 ms.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    ///
    /// Until then the table keeps its rows, and they ignore presses. New rows show as soon as
    /// they're there, so `stay_for` does nothing here.
    pub fn loading_delay(mut self, loading_delay: impl Into<Setting<LoadingDelay>>) -> Self {
        self.options.loading_delay = loading_delay.into();
        self
    }

    /// Sets how the table scrolls while something is dragged near its edges. By default it
    /// scrolls once the drag has been within 32 px of the edge for 200 ms, at up to 840 px a second.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    ///
    /// It scrolls sideways for a column that's dragged to another place. It scrolls up and down for
    /// drags that began in its rows and for files of other applications. Add the other ones with
    /// [`Self::edge_scroll_for`].
    pub fn edge_scroll(mut self, edge_scroll: impl Into<Setting<EdgeScroll>>) -> Self {
        self.options.edge_scrolling.setting = edge_scroll.into();
        self
    }

    /// Scrolls the rows for drags of a `T` too, wherever they began.
    pub fn edge_scroll_for<T: 'static>(mut self) -> Self {
        self.options.edge_scrolling.add::<T>();
        self
    }

    /// Sets how far the pointer has to move before a press on a column or a row becomes a drag. The default is
    /// 4 px, and letting go before that is a click. [`Behavior`](gpui_base::behavior::Behavior) has the
    /// default for the whole application.
    pub fn drag_distance(mut self, drag_distance: impl Into<Setting<DragDistance>>) -> Self {
        self.options.drag_distance = drag_distance.into();
        self
    }

    /// Sets whether each row has a checkbox, in a table where several can be chosen. It adds or removes the
    /// row, so a finger can choose several too. See [`TableState::multiple`].
    pub fn checkboxes(mut self, checkboxes: bool) -> Self {
        self.options.checkboxes = checkboxes;
        self
    }

    /// Set scrollbar visibility.
    pub fn scrollbar_visible(mut self, vertical: bool, horizontal: bool) -> Self {
        self.options.scrollbar_visible = Edges {
            right: vertical,
            bottom: horizontal,
            ..Default::default()
        };
        self
    }
}

impl<D> Sizable for DataTable<D>
where
    D: TableDelegate,
{
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.options.size = size.into();
        self
    }
}

impl<D> RenderOnce for DataTable<D>
where
    D: TableDelegate,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let bordered = self.options.bordered;
        let focus_handle = self.state.focus_handle(cx);
        self.state.update(cx, |state, _| {
            state.options = self.options;
        });

        div()
            .id("table")
            .test_support()
            .size_full()
            .key_context(gpui_base::field_context(
                CONTEXT,
                focus_handle.is_focused(window),
            ))
            .track_focus(&focus_handle)
            .on_action(window.listener_for(&self.state, TableState::action_cancel))
            .on_action(window.listener_for(&self.state, TableState::action_select_next))
            .on_action(window.listener_for(&self.state, TableState::action_select_prev))
            .on_action(window.listener_for(&self.state, TableState::action_select_next_col))
            .on_action(window.listener_for(&self.state, TableState::action_select_prev_col))
            .on_action(window.listener_for(&self.state, TableState::action_select_first_column))
            .on_action(window.listener_for(&self.state, TableState::action_select_last_column))
            .on_action(window.listener_for(&self.state, TableState::action_select_page_up))
            .on_action(window.listener_for(&self.state, TableState::action_select_page_down))
            // The application's own bindings come first.
            .on_key_down(window.listener_for(&self.state, TableState::on_key_down))
            .bg(cx.theme().tokens.table)
            .when(bordered, |this| {
                this.rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
            })
            .child(self.state)
            // Clicking a row focuses the table too, so only keyboard focus
            // shows it, as CSS `:focus-visible` does.
            .when(is_focus_visible(&focus_handle, window, cx), |this| {
                this.focus_ring_style(window, cx)
            })
    }
}
