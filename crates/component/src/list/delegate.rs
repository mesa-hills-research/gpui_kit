use std::ops::Range;

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Task,
    Window,
};

use crate::{
    ActiveTheme as _, Icon, IconName, IndexPath, Selectable, h_flex,
    list::{ListState, loading::Loading},
};

/// A delegate for the List.
#[allow(unused)]
pub trait ListDelegate: Sized + 'static {
    type Item: Selectable + IntoElement;

    /// Run a search when the query changes.
    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        Task::ready(())
    }

    /// Return the number of sections in the list. Defaults to 1.
    ///
    /// The minimum is 1.
    fn sections_count(&self, cx: &App) -> usize {
        1
    }

    /// Return the number of items in the section at the given index.
    ///
    /// The list skips empty sections, including their headers and footers.
    fn items_count(&self, section: usize, cx: &App) -> usize;

    /// Render the item at the given index.
    ///
    /// Return `None` to skip the item.
    ///
    /// All items should have the same height.
    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item>;

    /// Render the header for the given section. Defaults to `None`.
    ///
    /// All headers should have the same height.
    fn render_section_header(
        &mut self,
        section: usize,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        None::<AnyElement>
    }

    /// Render the footer for the given section. Defaults to `None`.
    ///
    /// All footers should have the same height.
    fn render_section_footer(
        &mut self,
        section: usize,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        None::<AnyElement>
    }

    /// Return an element to show when the list is empty.
    fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground.opacity(0.6))
            .child(Icon::new(IconName::Inbox).size_12())
            .into_any_element()
    }

    /// Return `Some(AnyElement)` to show an initial view of the list.
    ///
    /// The list can show this view before the user interacts with it.
    ///
    /// For example, you can show the last search results or the last selected
    /// item.
    ///
    /// The default (`None`) skips the initial view.
    fn render_initial(
        &mut self,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<AnyElement> {
        None
    }

    /// Return whether to show the loading view.
    fn loading(&self, cx: &App) -> bool {
        false
    }

    /// Return an element to show while loading. Defaults to the built-in
    /// `Skeleton` view.
    ///
    /// The list waits before it shows this, so a `Skeleton` or `Spinner` in it
    /// shows at once.
    fn render_loading(
        &mut self,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        Loading
    }

    /// Store the selected index without confirming the selection.
    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    );

    /// Store the index of the item the user right-clicked.
    fn set_right_clicked_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
    }

    /// Return the text of the item at the given index, for finding it by its
    /// first letters. Defaults to `None`.
    ///
    /// With text, letters typed while the list itself has the focus go to the
    /// next item that starts with them. See [`List::type_ahead`](crate::list::List::type_ahead).
    fn item_text(&self, ix: IndexPath, cx: &App) -> Option<SharedString> {
        None
    }

    /// Return whether the item at the given index can be chosen. Defaults to `true`.
    ///
    /// The arrow keys pass over a disabled item, and neither a click nor Enter confirms it.
    /// `render_item` decides how it looks.
    fn is_item_enabled(&self, ix: IndexPath, cx: &App) -> bool {
        true
    }

    /// Return whether the item at the given index is one the user has chosen, for a list that keeps a
    /// choice, as a Select does. A screen reader announces it as checked. Defaults to `None`.
    fn is_item_chosen(&self, ix: IndexPath, cx: &App) -> Option<bool> {
        None
    }

    /// Return the name of the item at the given index for screen readers, usually its text. Without it,
    /// they say only which row it is and whether it's selected. Defaults to `None`.
    fn item_label(&self, ix: IndexPath, cx: &App) -> Option<SharedString> {
        None
    }

    /// Return what tells the item at the given index from the others, such as its ID. A list where several
    /// items can be chosen needs it, because the choice stays with an item when others come or go. Return
    /// `None` for one that isn't loaded. Defaults to `None`.
    ///
    /// See [`ListState::multiple`].
    fn item_key(&self, ix: IndexPath, cx: &App) -> Option<SharedString> {
        None
    }

    /// Store the keys of the items the user has chosen, in a list where they can choose several.
    ///
    /// Items chosen as a range are in the list's order. Keys of items that have left the list are gone.
    fn set_chosen_keys(
        &mut self,
        keys: &[SharedString],
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
    }

    /// Return the keys of the items in `rows`, counted through all sections. The list asks when a range or
    /// Ctrl+A reaches items that aren't loaded. Without an answer, the range stops in front of them.
    /// Defaults to `None`.
    fn load_keys(
        &mut self,
        rows: Range<usize>,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Task<Vec<SharedString>>> {
        None
    }

    /// Confirm the selection when the user clicks an item or presses Enter.
    ///
    /// The list always calls `set_selected_index` before `confirm`.
    fn confirm(&mut self, secondary: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
    }

    /// Cancel the selection, for example when the user presses Esc.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {}

    /// Return `true` to load more data as the user scrolls toward the bottom.
    ///
    /// Defaults to `false`.
    fn has_more(&self, cx: &App) -> bool {
        false
    }

    /// Return the number of entries that can remain below the visible range
    /// before the list calls `load_more`.
    ///
    /// Use a threshold smaller than the number of rows in the first batch.
    ///
    /// The default is 20 entries. Section headers, footers, and rows all count.
    fn load_more_threshold(&self) -> usize {
        20
    }

    /// Load more data as the list scrolls toward the bottom.
    ///
    /// The list calls this method from an async task.
    ///
    /// The list can call this method repeatedly near the bottom. Check for more
    /// data or guard against overlapping loads.
    fn load_more(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {}
}
