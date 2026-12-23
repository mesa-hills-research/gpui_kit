use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Length, Pixels,
    StyleRefinement, Subscription, Window,
};

use gpui_base::{DeferredPopover, TabStep};

use crate::{
    IndexPath, Size,
    list::{ListBehavior, ListState},
    popover::tab_in_popup,
    searchable_list::adapter::SearchableListAdapter,
};

use super::delegate::{SearchableListDelegate, SearchableListItem};

/// Shared state for searchable lists in `SelectState` and `ComboboxState`.
///
/// This value lives inside a GPUI entity and has no entity context of its own. After calling a
/// mutable method, the caller must handle `cx.notify()` and `cx.emit()`.
pub struct SearchableListState<D: SearchableListDelegate + 'static>
where
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    pub focus_handle: FocusHandle,
    /// Around everything in the popup.
    pub(crate) popup_focus: FocusHandle,
    pub(crate) list: Entity<ListState<SearchableListAdapter<D>>>,
    pub(crate) selection: Vec<(IndexPath, D::Item)>,
    pub(crate) open: bool,
    /// Held while the popup is open, so that a component dropped without
    /// closing it first takes its registration with it.
    pub(crate) deferred_context: Option<DeferredPopover>,
    pub(crate) bounds: Bounds<Pixels>,

    // Shared options
    pub(crate) size: Size,
    pub(crate) style: StyleRefinement,
    pub(crate) cleanable: bool,
    pub(crate) placeholder: Option<gpui::SharedString>,
    pub(crate) search_placeholder: Option<gpui::SharedString>,
    pub(crate) accessibility_label: Option<gpui::SharedString>,
    pub(crate) menu_width: Length,
    pub(crate) menu_max_h: Length,
    pub(crate) disabled: bool,
    pub(crate) invalid: Option<bool>,
    pub(crate) behavior: ListBehavior,
    pub(crate) appearance: bool,
    pub(crate) empty: Option<Box<dyn Fn(&mut Window, &App) -> AnyElement + 'static>>,

    pub(crate) _subscriptions: Vec<Subscription>,
}

#[allow(private_bounds)]
impl<D: SearchableListDelegate + 'static> SearchableListState<D>
where
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    /// Create a new `SearchableListState`, creating the list entity in the given parent context.
    ///
    /// `on_confirm`, `on_cancel`, and `on_render_empty` are forwarded to the underlying adapter.
    /// `on_blur` is a function pointer invoked on the parent entity when the focus leaves the control
    /// or the popup.
    #[allow(clippy::too_many_arguments)]
    pub fn new<P: 'static>(
        delegate: D,
        selected_indices: Vec<IndexPath>,
        on_confirm: impl Fn(
            Option<IndexPath>,
            bool,
            &mut Window,
            &mut Context<ListState<SearchableListAdapter<D>>>,
        ) + 'static,
        on_cancel: impl Fn(
            Option<IndexPath>,
            &mut Window,
            &mut Context<ListState<SearchableListAdapter<D>>>,
        ) + 'static,
        on_render_empty: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
        on_blur: fn(&mut P, &mut Window, &mut Context<P>),
        window: &mut Window,
        cx: &mut Context<P>,
    ) -> Self {
        let focus_handle = cx.focus_handle();

        let adapter = SearchableListAdapter::new(delegate, on_confirm, on_cancel, on_render_empty);
        let list = cx.new(|cx| ListState::new(adapter, window, cx).reset_on_cancel(false));

        let popup_focus = cx.focus_handle();

        let selection = {
            let delegate = &list.read(cx).delegate().delegate;

            selected_indices
                .iter()
                .copied()
                .filter_map(|ix| delegate.item(ix).map(|i| (ix, i.clone())))
                .collect::<Vec<_>>()
        };

        if let Some(cursor) = selected_indices.first().copied() {
            list.update(cx, |l, cx| {
                l.set_selected_index(Some(cursor), window, cx);
            });
        }

        // Prime the adapter's snapshot so the very first render pass sees correct check state.
        let initial_snapshot = selection.clone();
        list.update(cx, |l, _| {
            l.delegate_mut().update_selection_snapshot(initial_snapshot);
        });

        let _subscriptions = vec![
            cx.on_focus_out(&popup_focus, window, move |parent, _, window, cx| {
                on_blur(parent, window, cx)
            }),
            cx.on_blur(&focus_handle, window, on_blur),
        ];

        Self {
            focus_handle,
            popup_focus,
            list,
            selection,
            open: false,
            deferred_context: None,
            bounds: Bounds::default(),
            size: Size::default(),
            style: StyleRefinement::default(),
            cleanable: false,
            placeholder: None,
            search_placeholder: None,
            accessibility_label: None,
            menu_width: Length::Auto,
            menu_max_h: gpui::rems(20.).into(),
            disabled: false,
            invalid: None,
            behavior: ListBehavior::default(),
            appearance: true,
            empty: None,
            _subscriptions,
        }
    }

    // MARK: Read-only accessors

    pub fn selection(&self) -> &[(IndexPath, D::Item)] {
        &self.selection
    }

    pub fn selected_values(&self) -> Vec<<D::Item as SearchableListItem>::Value> {
        self.selection
            .iter()
            .map(|(_ix, i)| i.value().clone())
            .collect()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether the focus is on the control or on anything in its popup.
    pub(crate) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle.is_focused(window) || self.popup_focus.contains_focused(window, cx)
    }

    /// Moves the focus with Tab as long as it stays in the popup. Returns whether it did.
    pub(crate) fn tab_in_popup(&self, step: TabStep, window: &mut Window, cx: &mut App) -> bool {
        tab_in_popup(&self.popup_focus, step, window, cx)
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// Drop the search query, if there is one, so that a value lookup resolves
    /// against every item rather than the filtered view.
    ///
    /// The delegate's `position` looks up an item in the visible list. That
    /// works for clicks and keyboard navigation. An externally supplied value
    /// may be hidden by the current filter. Looking it up in the filtered list
    /// would let the last search decide which values the caller could select.
    ///
    /// Delegates with local items run searches synchronously, so the next
    /// lookup sees all items. Clearing the query cannot make a remote delegate
    /// resolve a value it hasn't fetched.
    pub(crate) fn clear_query(&mut self, window: &mut Window, cx: &mut App) {
        self.list.update(cx, |list, cx| {
            if !list.query_input.read(cx).value().is_empty() {
                list.set_query("", window, cx);
            }
        });
    }

    /// The first of the chosen items in the list that can be chosen, in whatever order they were chosen.
    pub(crate) fn first_chosen(&self, delegate: &D, cx: &App) -> Option<IndexPath> {
        let is_usable = |(place, chosen): &&(IndexPath, D::Item)| {
            delegate.item(*place).is_some_and(|item| {
                item.value() == chosen.value() && delegate.is_item_enabled(*place, item, cx)
            })
        };
        let places = self.selection.iter().filter(is_usable);
        places
            .map(|(place, _)| *place)
            .min_by_key(|place| (place.section, place.row))
    }

    // MARK: Mutation (no cx — callers emit events and notify)

    /// Notes where the chosen items are in `delegate` now, after a search or when the application
    /// replaced the items. One that isn't there keeps its last place.
    pub(crate) fn find_selection(&mut self, delegate: &D) {
        for (place, chosen) in &mut self.selection {
            let is_there = |item: &D::Item| item.value() == chosen.value();
            if !delegate.item(*place).is_some_and(is_there)
                && let Some(found) = delegate.position(chosen.value())
            {
                *place = found;
            }
        }
    }

    /// Add the index and item to the selection unless already present.
    pub(crate) fn add_by_item(&mut self, index: IndexPath, item: D::Item) {
        if self.selection.iter().any(|(ix, _)| ix == &index) {
            return;
        }

        self.selection.push((index, item));
    }

    /// Remove an index from the selection by index path.
    pub(crate) fn remove_by_index(&mut self, index: &IndexPath) -> bool {
        if let Some(pos) = self.selection.iter().position(|(ix, _)| ix == index) {
            self.selection.remove(pos);

            return true;
        }

        false
    }

    /// Add a single index to the selection by looking up the item in the list.
    ///
    /// Uses `cx` only to read the list entity. Does not notify.
    pub fn add_selected_index(&mut self, index: IndexPath, cx: &App) -> bool {
        if self.selection.iter().any(|(ix, _)| ix == &index) {
            return false;
        }

        let Some(item) = self.list.read(cx).delegate().delegate.item(index) else {
            return false;
        };

        self.add_by_item(index, item.clone());

        true
    }

    /// Remove a single index from the selection.
    pub fn remove_selected_index(&mut self, index: IndexPath) -> bool {
        self.remove_by_index(&index)
    }

    /// Replace the entire selection, looking up items from the list.
    pub fn set_selected_indices(&mut self, indices: impl IntoIterator<Item = IndexPath>, cx: &App) {
        let indices: Vec<IndexPath> = indices.into_iter().collect();

        self.selection = indices
            .into_iter()
            .filter_map(|ix| {
                self.list
                    .read(cx)
                    .delegate()
                    .delegate
                    .item(ix)
                    .map(|i| (ix, i.clone()))
            })
            .collect();
    }

    /// Push the current selection into the adapter's snapshot so the next render pass sees
    /// up-to-date check state. Call after every mutation that changes `self.selection`.
    pub(crate) fn sync_snapshot<P: 'static>(&self, cx: &mut Context<P>) {
        let snapshot = self.selection.clone();
        self.list.update(cx, |l, _| {
            l.delegate_mut().update_selection_snapshot(snapshot);
        });
    }
}
