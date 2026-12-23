use instant::Duration;
use std::{ops::Range, rc::Rc};

use crate::StyleSized as _;
use crate::actions::{Cancel, Confirm, SelectDown, SelectUp};
use crate::input::InputState;
use crate::list::cache::{MeasuredEntrySize, RowEntry, RowsCache};
use crate::loading::{after_loading_delay, press_barrier};
use crate::{
    ActiveTheme, IconName, Size,
    input::{Input, InputEvent},
    scroll::{NestedScroll, Scrollbar, nested_scroll},
    v_flex,
};
use crate::{
    Icon, IndexPath, Selectable, Sizable, StyledExt,
    styled::{focus_ring_inside, is_focus_visible},
};
use crate::{
    VirtualListScrollHandle,
    list::{
        ChoosesRows, Choosing, FollowsPointer, ListBehavior, ListDelegate, RowCheck, RowHover,
        RowPointer, Rows, follow_pointer, takes_modifiers,
    },
    v_virtual_list,
};
use gpui::{
    App, AvailableSpace, Axis, Bounds, ClickEvent, Context, DefiniteLength, EdgesRefinement,
    ElementId, EventEmitter, ListSizingBehavior, Modifiers, Pixels, Point, RenderOnce, Role,
    ScrollStrategy, SharedString, StatefulInteractiveElement, StyleRefinement, Subscription, px,
    size,
};
use gpui::{
    AppContext, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding,
    KeyDownEvent, Keystroke, Length, MouseButton, ParentElement, Render, Styled, Task, Window, div,
    prelude::FluentBuilder,
};
use gpui_base::TestSupportExt as _;
use gpui_base::behavior::{
    ContextRows, EdgeScroll, FillGaps, LoadingDelay, LoadingState, PointerSlack, Setting,
    TypeAhead, TypedText, typed_letter,
};
use gpui_base::{EdgeScrolling, ElementExt as _, NearItem};
use rust_i18n::t;

pub(crate) fn init(cx: &mut App) {
    let context: Option<&str> = Some("List");
    cx.bind_keys(gpui_base::enter_confirms("List"));
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, context),
        KeyBinding::new("secondary-enter", Confirm { secondary: true }, context),
        KeyBinding::new("up", SelectUp, context),
        KeyBinding::new("down", SelectDown, context),
    ]);
}

#[derive(Clone)]
pub enum ListEvent {
    /// Move to select item.
    Select(IndexPath),
    /// Click on item or pressed Enter.
    Confirm(IndexPath),
    /// Pressed ESC to deselect the item.
    Cancel,
}

/// Where a list puts the item it scrolls to.
enum ScrollTo {
    Strategy(ScrollStrategy),
    /// Where the items around it show too.
    InContext,
}

struct ListOptions {
    size: Size,
    scrollbar_visible: bool,
    search_placeholder: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    max_height: Option<Length>,
    paddings: EdgesRefinement<DefiniteLength>,
    behavior: ListBehavior,
    edge_scrolling: EdgeScrolling,
    checkboxes: bool,
    tab_stop: bool,
    /// Whether pointing at an item selects it, as in a menu.
    selects_on_hover: bool,
    /// Where the control is that opens the list with a press, if the press can go on to an item and
    /// choose it.
    dragged_from: Option<Bounds<Pixels>>,
    /// How far the popup around the list goes on below it.
    popup_goes_on_for: Pixels,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            size: Size::default(),
            scrollbar_visible: true,
            max_height: None,
            search_placeholder: None,
            accessibility_label: None,
            paddings: EdgesRefinement::default(),
            behavior: ListBehavior::default(),
            edge_scrolling: EdgeScrolling::default(),
            checkboxes: false,
            tab_stop: true,
            selects_on_hover: false,
            dragged_from: None,
            popup_goes_on_for: px(0.),
        }
    }
}

/// The state for List.
///
/// List required all items has the same height.
pub struct ListState<D: ListDelegate> {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) query_input: Entity<InputState>,
    options: ListOptions,
    delegate: D,
    last_query: Option<String>,
    scroll_handle: VirtualListScrollHandle,
    nested_scroll: NestedScroll,
    rows_cache: RowsCache,
    selected_index: Option<IndexPath>,
    item_to_measure_index: IndexPath,
    deferred_scroll_to_index: Option<(IndexPath, ScrollTo)>,
    mouse_right_clicked_index: Option<IndexPath>,
    reset_on_cancel: bool,
    searchable: bool,
    selectable: bool,
    /// The chosen items, if there can be several. The selected one is where the keys are then.
    choosing: Option<Choosing>,
    loading: LoadingState,
    pointer: RowPointer,
    /// Where a list that a press opened is, with its search field.
    bounds: Bounds<Pixels>,
    /// The item whose space the pointer is in, but not the item itself.
    beside_index: Option<IndexPath>,
    /// The letters typed to find an item.
    typed: TypedText,
    /// The letter that opened the list. It finds an item once the list knows its rows.
    opened_with: Option<Keystroke>,
    /// Hears of keys in a popup. See [`Self::follow_keys`].
    _keys: Option<Subscription>,
    _search_task: Task<()>,
    _load_more_task: Task<()>,
    _query_input_subscription: Subscription,
}

impl<D> ListState<D>
where
    D: ListDelegate,
{
    pub fn new(delegate: D, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("List.search_placeholder")));

        let _query_input_subscription =
            cx.subscribe_in(&query_input, window, Self::on_query_input_event);

        Self {
            focus_handle: cx.focus_handle(),
            options: ListOptions::default(),
            delegate,
            rows_cache: RowsCache::default(),
            query_input,
            last_query: None,
            selected_index: None,
            selectable: true,
            searchable: false,
            item_to_measure_index: IndexPath::default(),
            deferred_scroll_to_index: None,
            mouse_right_clicked_index: None,
            scroll_handle: VirtualListScrollHandle::new(),
            nested_scroll: NestedScroll::default(),
            reset_on_cancel: true,
            choosing: None,
            loading: LoadingState::default(),
            pointer: RowPointer::default(),
            bounds: Bounds::default(),
            beside_index: None,
            typed: TypedText::default(),
            opened_with: None,
            _keys: None,
            _search_task: Task::ready(()),
            _load_more_task: Task::ready(()),
            _query_input_subscription,
        }
    }

    /// Sets whether the list is searchable, default is `false`.
    ///
    /// When `true`, there will be a search input at the top of the list.
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    pub fn set_searchable(&mut self, searchable: bool, cx: &mut Context<Self>) {
        self.searchable = searchable;
        cx.notify();
    }

    /// Sets whether the list is selectable, default is true.
    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Sets whether the list is selectable, default is true.
    pub fn set_selectable(&mut self, selectable: bool, cx: &mut Context<Self>) {
        self.selectable = selectable;
        cx.notify();
    }

    /// Sets whether several items can be chosen. The default is `false`. The delegate has to return the
    /// keys of its items from [`ListDelegate::item_key`], and gets the choice in
    /// [`ListDelegate::set_chosen_keys`].
    ///
    /// | Input | What it does |
    /// |---|---|
    /// | A click, an arrow, Home, End, Page Up, or Page Down | Chooses that item alone. A click confirms it too |
    /// | Ctrl (Cmd on macOS) and a click, or Space | Adds or removes the item |
    /// | Shift and a click or one of the keys | Chooses everything from the last item chosen without Shift. With Ctrl as well, it adds them |
    /// | Ctrl (Cmd on macOS) and one of the keys | Moves on and chooses nothing |
    /// | Ctrl+A (Cmd+A on macOS) | Chooses every item that's enabled |
    /// | Escape | Goes back to one chosen item. With one or none, it does what it does in any list |
    ///
    /// The keys work while the list itself has the focus, and not its search field. A click with Ctrl
    /// doesn't confirm, as it does in other lists. The application's own bindings come first.
    pub fn multiple(mut self, multiple: bool) -> Self {
        self.choosing = multiple.then(Choosing::default);
        self
    }

    /// Sets whether several items can be chosen. See [`Self::multiple`].
    pub fn set_multiple(&mut self, multiple: bool, cx: &mut Context<Self>) {
        self.choose_several(multiple, cx);
    }

    /// The keys of the chosen items, in a list where there can be several. Those of items that have left
    /// the list aren't among them, unless some items aren't loaded.
    pub fn chosen_keys(&self, cx: &App) -> Vec<SharedString> {
        self.present_keys(cx)
    }

    /// Chooses the items with these keys, in a list where there can be several. The delegate isn't told. If
    /// they're others than before and the selected item isn't one of them, the first one is selected, and the
    /// keys go on from it.
    pub fn set_chosen_keys(
        &mut self,
        keys: impl IntoIterator<Item = impl Into<SharedString>>,
        cx: &mut Context<Self>,
    ) {
        self.choose_keys(keys.into_iter().map(Into::into).collect(), cx);
    }

    /// Moves to an item in a list where several can be chosen, by a key or a press with `modifiers`.
    fn move_and_choose(
        &mut self,
        ix: IndexPath,
        modifiers: Modifiers,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self.rows(cx).position(ix) {
            self.choose_row(row, modifiers, by_key, window, cx);
        }
    }

    /// The keys that go to an item farther away, and the arrows with Shift or Ctrl. Returns whether this is
    /// one.
    fn on_move_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        // The arrows by themselves are actions.
        if matches!(keystroke.key.as_str(), "up" | "down") && !modifiers.modified()
            || !takes_modifiers(modifiers, self.choosing.is_some())
        {
            return false;
        }
        let from = self.selected_index;
        let place = |ix: IndexPath| (ix.section, ix.row);
        // A range ends at the last item, and the next press doesn't go around.
        let is_past = |next: &IndexPath, is_down: bool| {
            from.is_none_or(|from| (place(*next) > place(from)) == is_down && *next != from)
        };
        let rows = &self.rows_cache;
        let is_enabled = |ix| self.delegate.is_item_enabled(ix, cx);
        let height = self.scroll_handle.base_handle().bounds().size.height;
        let to = match keystroke.key.as_str() {
            "up" => (rows.prev(from, is_enabled)).filter(|next| is_past(next, false)),
            "down" => (rows.next(from, is_enabled)).filter(|next| is_past(next, true)),
            "home" => rows.next(None, is_enabled),
            "end" => rows.prev(None, is_enabled),
            "pageup" => rows.page(from, false, height, is_enabled),
            "pagedown" => rows.page(from, true, height, is_enabled),
            _ => return false,
        };
        if let Some(to) = to {
            if modifiers.modified() {
                self.pointer.key();
                self.move_and_choose(to, modifiers, true, window, cx);
                self.scroll_to_selected_item(window, cx);
            } else {
                self.select_item(to, window, cx);
            }
        }
        true
    }

    pub fn delegate(&self) -> &D {
        &self.delegate
    }

    pub fn delegate_mut(&mut self) -> &mut D {
        &mut self.delegate
    }

    /// Focus the list, if the list is searchable, focus the search input.
    pub fn focus(&mut self, window: &mut Window, cx: &mut App) {
        self.focus_handle(cx).focus(window, cx);
    }

    /// Set the selected index of the list,
    /// this will also scroll to the selected item.
    pub(crate) fn _set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.selectable {
            return;
        }

        self.set_selected_index(ix, window, cx);
        self.scroll_to_selected_item(window, cx);
    }

    /// Set the selected index of the list,
    /// this method will not scroll to the selected item.
    pub fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_index = ix;
        if let Some(choosing) = &mut self.choosing {
            choosing.cursor_moved();
        }
        self.delegate.set_selected_index(ix, window, cx);
    }

    pub fn selected_index(&self) -> Option<IndexPath> {
        self.selected_index
    }

    /// Set the index of the item that has been right clicked.
    pub fn set_right_clicked_index(
        &mut self,
        ix: Option<IndexPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mouse_right_clicked_index = ix;
        self.delegate.set_right_clicked_index(ix, window, cx);
    }

    /// Returns the index of the item that has been right clicked.
    pub fn right_clicked_index(&self) -> Option<IndexPath> {
        self.mouse_right_clicked_index
    }

    /// Set the query text of the search input, this will trigger a search.
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let query = query.to_string();
        self.query_input.update(cx, |input, cx| {
            input.set_value(query.clone(), window, cx);
        });

        // `set_value` does not emit `InputEvent::Change`, so start the search here.
        self.start_search(query.trim().to_string(), window, cx);
    }

    /// Set a specific list item for measurement.
    ///
    /// If the item is absent, measure the first item in the first non-empty section.
    pub fn set_item_to_measure_index(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.item_to_measure_index = ix;
        cx.notify();
    }

    /// Scroll to the item at the given index.
    pub fn scroll_to_item(
        &mut self,
        ix: IndexPath,
        strategy: ScrollStrategy,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ix.section == 0 && ix.row == 0 {
            // If the item is the first item, scroll to the top.
            let mut offset = self.scroll_handle.base_handle().offset();
            offset.y = px(0.);
            self.scroll_handle.base_handle().set_offset(offset);
            cx.notify();
            return;
        }
        self.deferred_scroll_to_index = Some((ix, ScrollTo::Strategy(strategy)));
        cx.notify();
    }

    /// Get scroll handle
    pub fn scroll_handle(&self) -> &VirtualListScrollHandle {
        &self.scroll_handle
    }

    /// Scrolls just enough to show the selected item with the items around it.
    pub fn scroll_to_selected_item(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.reveal_selected_item(cx);
    }

    pub(crate) fn reveal_selected_item(&mut self, cx: &mut Context<Self>) {
        if let Some(ix) = self.selected_index {
            self.deferred_scroll_to_index = Some((ix, ScrollTo::InContext));
            cx.notify();
        }
    }

    fn on_query_input_event(
        &mut self,
        state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                let text = state.read(cx).value();
                let text = text.trim().to_string();
                if Some(&text) == self.last_query.as_ref() {
                    return;
                }

                self.start_search(text, window, cx);
            }
            _ => {}
        }
    }

    fn start_search(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer.key();
        self.set_searching(true, window, cx);
        let search = self.delegate.perform_search(&query, window, cx);

        if self.rows_cache.len() > 0 {
            // The items of an asynchronous search arrive later.
            let first = self.first_enabled_index(cx).unwrap_or_default();
            self._set_selected_index(Some(first), window, cx);
        } else {
            self._set_selected_index(None, window, cx);
        }

        self._search_task = cx.spawn_in(window, async move |this, window| {
            search.await;

            _ = this.update_in(window, |this, window, cx| {
                // The rows it found can be fewer, or disabled where the last ones weren't.
                if this
                    .selected_index
                    .is_some_and(|ix| !this.can_confirm(ix, cx))
                {
                    let first = this.first_enabled_index(cx);
                    this._set_selected_index(first, window, cx);
                }
                this.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
                this.last_query = Some(query);
            });

            // Always wait 100ms to avoid flicker
            window
                .background_executor()
                .timer(Duration::from_millis(100))
                .await;
            _ = this.update_in(window, |this, window, cx| {
                this.set_searching(false, window, cx);
            });
        });
    }

    /// Whether the item is there already. Only a list where several can be chosen knows.
    fn is_loaded(&self, ix: IndexPath, cx: &App) -> bool {
        self.choosing.is_none() || self.delegate.item_key(ix, cx).is_some()
    }

    fn can_confirm(&self, ix: IndexPath, cx: &App) -> bool {
        ix.row < self.delegate.items_count(ix.section, cx) && self.delegate.is_item_enabled(ix, cx)
    }

    pub(crate) fn first_enabled_index(&self, cx: &App) -> Option<IndexPath> {
        (0..self.delegate.sections_count(cx))
            .flat_map(|section| {
                (0..self.delegate.items_count(section, cx))
                    .map(move |row| IndexPath::new(row).section(section))
            })
            .find(|ix| self.delegate.is_item_enabled(*ix, cx))
    }

    fn set_searching(&mut self, searching: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.query_input
            .update(cx, |input, cx| input.set_loading(searching, window, cx));
    }

    /// Dispatch delegate's `load_more` method when the
    /// visible range is near the end.
    fn load_more_if_need(
        &mut self,
        entities_count: usize,
        visible_end: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // FIXME: Here need void sections items count.

        let threshold = self.delegate.load_more_threshold();
        // Securely handle subtract logic to prevent attempt
        // to subtract with overflow
        if visible_end >= entities_count.saturating_sub(threshold) {
            if !self.delegate.has_more(cx) {
                return;
            }

            self._load_more_task = cx.spawn_in(window, async move |view, cx| {
                _ = view.update_in(cx, |view, window, cx| {
                    view.delegate.load_more(window, cx);
                });
            });
        }
    }

    pub(crate) fn reset_on_cancel(mut self, reset: bool) -> Self {
        self.reset_on_cancel = reset;
        self
    }

    fn on_action_cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        if self.choose_cursor_alone(window, cx) {
            return;
        }
        cx.propagate();
        if self.reset_on_cancel {
            self._set_selected_index(None, window, cx);
        }

        self.delegate.cancel(window, cx);
        cx.emit(ListEvent::Cancel);
        cx.notify();
    }

    fn on_action_confirm(
        &mut self,
        confirm: &Confirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rows_cache.len() == 0 {
            return;
        }

        let is_there = |ix: &IndexPath| self.can_confirm(*ix, cx) && self.is_loaded(*ix, cx);
        let Some(ix) = self.selected_index.filter(is_there) else {
            return;
        };

        gpui_base::spend_key(cx);
        self.delegate
            .set_selected_index(self.selected_index, window, cx);
        self.delegate.confirm(confirm.secondary, window, cx);
        cx.emit(ListEvent::Confirm(ix));
        cx.notify();
    }

    fn select_item(&mut self, ix: IndexPath, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selectable {
            return;
        }

        self.pointer.key();
        if self.choosing.is_some() {
            self.move_and_choose(ix, Modifiers::default(), true, window, cx);
        } else {
            self.set_selected_index(Some(ix), window, cx);
        }
        self.scroll_to_selected_item(window, cx);
        cx.emit(ListEvent::Select(ix));
        cx.notify();
    }

    pub(crate) fn on_action_select_prev(
        &mut self,
        _: &SelectUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev_ix = self.rows_cache.prev(self.selected_index, |ix| {
            self.delegate.is_item_enabled(ix, cx)
        });
        if let Some(prev_ix) = prev_ix {
            let place = |ix: IndexPath| (ix.section, ix.row);
            let goes_around = |ix| place(prev_ix) >= place(ix);
            if self.selected_index.is_some_and(goes_around) && gpui_base::is_key_repeat(cx) {
                return;
            }
            self.select_item(prev_ix, window, cx);
        }
    }

    pub(crate) fn on_action_select_next(
        &mut self,
        _: &SelectDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next_ix = self.rows_cache.next(self.selected_index, |ix| {
            self.delegate.is_item_enabled(ix, cx)
        });
        if let Some(next_ix) = next_ix {
            let place = |ix: IndexPath| (ix.section, ix.row);
            let goes_around = |ix| place(next_ix) <= place(ix);
            if self.selected_index.is_some_and(goes_around) && gpui_base::is_key_repeat(cx) {
                return;
            }
            self.select_item(next_ix, window, cx);
        }
    }

    /// The list opens because the user typed a letter.
    pub(crate) fn open_with(&mut self, keystroke: Keystroke, cx: &mut Context<Self>) {
        self.opened_with = Some(keystroke);
        cx.notify();
    }

    /// Hears of keys before the bindings of the application around the list do. A popup is all that
    /// letters are for while it's open.
    fn follow_keys(&mut self, cx: &mut Context<Self>) {
        if self._keys.is_some() {
            return;
        }
        let list = cx.weak_entity();
        self._keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            _ = list.update(cx, |list, cx| {
                if !gpui_base::is_key_spent(&event.keystroke.key, cx) {
                    list.on_key(&event.keystroke, window, cx);
                }
            });
        }));
    }

    /// Selects the next item that starts with the letters typed.
    fn on_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selectable || self.delegate.loading(cx) {
            return;
        }
        if !self.focus_handle.is_focused(window) {
            // The search field has the other keys to itself.
            let is_page = matches!(keystroke.key.as_str(), "pageup" | "pagedown");
            let is_searching = self.query_input.focus_handle(cx).is_focused(window);
            if is_page
                && is_searching
                && !keystroke.modifiers.modified()
                && self.on_move_key(keystroke, window, cx)
            {
                cx.stop_propagation();
            }
            return;
        }
        let type_ahead = self.options.behavior.type_ahead(cx);
        let is_searching = type_ahead.is_some_and(|type_ahead| {
            let now = cx.background_executor().now();
            keystroke.key == "space" && self.typed.is_searching(now, type_ahead)
        });
        if !is_searching
            && (self.on_move_key(keystroke, window, cx)
                || self.on_choice_key(keystroke, window, cx))
        {
            return cx.stop_propagation();
        }
        let (Some(type_ahead), Some(letter)) = (type_ahead, typed_letter(keystroke)) else {
            return;
        };
        let now = cx.background_executor().now();
        if letter == ' ' && !self.typed.is_searching(now, type_ahead) {
            return;
        }

        let (rows, delegate) = (&self.rows_cache, &self.delegate);
        let text = |ix: usize| match rows.get(ix)? {
            RowEntry::Entry(index) if delegate.is_item_enabled(index, cx) => {
                delegate.item_text(index, cx)
            }
            _ => None,
        };
        // Without texts, letters are for the application.
        if !(0..rows.len()).any(|ix| text(ix).is_some()) {
            return;
        }
        let current = self.selected_index.and_then(|ix| rows.position_of(&ix));
        let found = self
            .typed
            .type_letter(letter, now, type_ahead, current, rows.len(), text)
            .and_then(|ix| rows.get(ix));
        cx.stop_propagation();
        if let Some(RowEntry::Entry(index)) = found {
            self.select_item(index, window, cx);
        }
    }

    fn prepare_items_if_needed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sections_count = self.delegate.sections_count(cx).max(1);
        let mut measured_size = MeasuredEntrySize::default();

        // Measure the item_height and section header/footer height.
        let available_space = size(AvailableSpace::MinContent, AvailableSpace::MinContent);
        // Use the fallback for this measurement without overwriting the caller's configured index.
        let requested = self.item_to_measure_index;
        let item_to_measure = if requested.section < sections_count
            && requested.row < self.delegate.items_count(requested.section, cx)
        {
            Some(requested)
        } else {
            (0..sections_count)
                .find(|section| self.delegate.items_count(*section, cx) > 0)
                .map(|section| IndexPath::default().section(section))
        };
        if let Some(index) = item_to_measure {
            measured_size.item_size = self
                .render_list_item(index, window, cx)
                .into_any_element()
                .layout_as_root(available_space, window, cx);
        }

        if let Some(mut el) = self
            .delegate
            .render_section_header(0, window, cx)
            .map(|r| r.into_any_element())
        {
            measured_size.section_header_size = el.layout_as_root(available_space, window, cx);
        }
        if let Some(mut el) = self
            .delegate
            .render_section_footer(0, window, cx)
            .map(|r| r.into_any_element())
        {
            measured_size.section_footer_size = el.layout_as_root(available_space, window, cx);
        }

        self.rows_cache
            .prepare_if_needed(sections_count, measured_size, cx, |section_ix, cx| {
                self.delegate.items_count(section_ix, cx)
            });
    }

    fn render_list_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selectable = self.selectable;
        let is_cursor = self.selected_index.map(|s| s.eq_row(ix)).unwrap_or(false);
        let key = self
            .choosing
            .as_ref()
            .and_then(|_| self.delegate.item_key(ix, cx));
        let selected = match &self.choosing {
            Some(choosing) => key.as_ref().is_some_and(|key| choosing.is_chosen(key)),
            None => is_cursor,
        };
        let check =
            (self.choosing.is_some() && self.options.checkboxes && key.is_some()).then(|| {
                let list = cx.weak_entity();
                RowCheck {
                    is_chosen: selected,
                    on_click: Rc::new(move |window, cx| {
                        // The others stay, as with Ctrl.
                        let modifiers = Modifiers {
                            shift: window.modifiers().shift,
                            ..Modifiers::secondary_key()
                        };
                        _ = list.update(cx, |list, cx| {
                            if !list.delegate.is_item_enabled(ix, cx) {
                                return;
                            }
                            list.set_right_clicked_index(None, window, cx);
                            list.move_and_choose(ix, modifiers, false, window, cx);
                        });
                    }),
                }
            });
        let mouse_right_clicked = self
            .mouse_right_clicked_index
            .map(|s| s.eq_row(ix))
            .unwrap_or(false);
        // A press that begins on an item ends on the same one, also when others come above it meanwhile.
        let id = match &key {
            Some(key) => ElementId::from(SharedString::from(format!("list-item-key-{key}"))),
            None => SharedString::from(format!("list-item-{}", ix)).into(),
        };

        let total_items = self.rows_cache.items_count();

        div()
            .id(id)
            .test_support()
            .role(Role::ListItem)
            .when_some(self.delegate.item_label(ix, cx), |this, label| {
                this.aria_label(label)
            })
            .aria_position_in_set(ix.row + 1)
            .aria_size_of_set(total_items)
            .aria_selected(selected)
            .when_some(self.delegate.is_item_chosen(ix, cx), |this, is_chosen| {
                this.aria_toggled(is_chosen.into())
            })
            .when(is_cursor && self.focus_handle.is_focused(window), |this| {
                this.aria_active_descendant()
            })
            .w_full()
            .relative()
            .overflow_hidden()
            .children(self.delegate.render_item(ix, window, cx).map(|item| {
                // Where the keys are shows only when that isn't a chosen item.
                let is_marked = mouse_right_clicked || is_cursor && !selected;
                let item = item.selected(selected).secondary_selected(is_marked);
                match check {
                    Some(check) => check.around(item).into_any_element(),
                    None => item.into_any_element(),
                }
            }))
            .when(selectable, |this| {
                this.on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                    this.on_item_click(ix, e.modifiers(), window, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        this.set_right_clicked_index(Some(ix), window, cx);
                        cx.notify();
                    }),
                )
            })
    }

    fn on_item_click(
        &mut self,
        ix: IndexPath,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_right_clicked_index(None, window, cx);
        if !self.delegate.is_item_enabled(ix, cx) || !self.is_loaded(ix, cx) {
            return;
        }
        if self.choosing.is_some() {
            self.move_and_choose(ix, modifiers, false, window, cx);
            if modifiers.shift || modifiers.secondary() {
                return;
            }
        }
        self.selected_index = Some(ix);
        let secondary = modifiers.secondary();
        self.on_action_confirm(&Confirm { secondary }, window, cx);
    }

    /// `waits` is whether the list is loading and doesn't show it yet.
    fn render_items(
        &mut self,
        items_count: usize,
        entities_count: usize,
        waits: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let rows_cache = self.rows_cache.clone();
        let scrollbar_visible = self.options.scrollbar_visible;
        let scroll_handle = self.scroll_handle.clone();
        let edge_scrolling = &self.options.edge_scrolling;
        let edge_scroll = edge_scrolling.for_list(scroll_handle.clone(), Axis::Vertical, cx);
        let item_to_measure_index = rows_cache
            .position_of(&self.item_to_measure_index)
            .or_else(|| rows_cache.first_entry_position())
            .unwrap_or(0);

        // After a key only the keyboard's row is lit, until the pointer moves away from where it lay.
        let waits_for_pointer =
            self.pointer.is_waiting() && self.options.behavior.pointer_slack(cx).is_some();
        let hover = if self.options.selects_on_hover || waits_for_pointer {
            RowHover::Off
        } else {
            RowHover::Auto
        };

        v_flex()
            .flex_grow_1()
            .relative()
            .size_full()
            .when_some(self.options.max_height, |this, h| this.max_h(h))
            .overflow_hidden()
            .when(items_count == 0 && !waits, |this| {
                this.child(self.delegate.render_empty(window, cx))
            })
            .when(items_count > 0, {
                |this| {
                    // Wheel scrolling over a list inside a scrolling page
                    // moves the list, not the page, while the list can move.
                    this.child(follow_pointer(cx))
                        .child(nested_scroll(&self.nested_scroll, &scroll_handle))
                        .child(
                            hover.around(
                                v_virtual_list(
                                    cx.entity(),
                                    "virtual-list",
                                    rows_cache.entries_sizes.clone(),
                                    move |list, visible_range: Range<usize>, window, cx| {
                                        list.load_more_if_need(
                                            entities_count,
                                            visible_range.end,
                                            window,
                                            cx,
                                        );

                                        // Avoid `gap_y` on `v_virtual_list`. Section headers and
                                        // footers still occupy empty child slots when the delegate
                                        // returns `None`.

                                        visible_range
                                            .map(|ix| {
                                                let Some(entry) = rows_cache.get(ix) else {
                                                    return div();
                                                };

                                                div().children(match entry {
                                                    RowEntry::Entry(index) => {
                                                        let is_beside = !waits_for_pointer
                                                            && list.beside_index == Some(index);
                                                        let row = list
                                                            .render_list_item(index, window, cx)
                                                            .into_any_element();
                                                        Some(if is_beside {
                                                            RowHover::On
                                                                .around(row)
                                                                .into_any_element()
                                                        } else {
                                                            row
                                                        })
                                                    }
                                                    RowEntry::SectionHeader(section_ix) => list
                                                        .delegate_mut()
                                                        .render_section_header(
                                                            section_ix, window, cx,
                                                        )
                                                        .map(|r| r.into_any_element()),
                                                    RowEntry::SectionFooter(section_ix) => list
                                                        .delegate_mut()
                                                        .render_section_footer(
                                                            section_ix, window, cx,
                                                        )
                                                        .map(|r| r.into_any_element()),
                                                })
                                            })
                                            .collect::<Vec<_>>()
                                    },
                                )
                                .with_item_to_measure_index(item_to_measure_index)
                                .paddings(self.options.paddings.clone())
                                .when(self.options.max_height.is_some(), |this| {
                                    this.with_sizing_behavior(ListSizingBehavior::Infer)
                                })
                                .track_scroll(&scroll_handle),
                            ),
                        )
                        .children(edge_scroll)
                }
            })
            .when(waits, |this| this.child(press_barrier()))
            .when(scrollbar_visible, |this| {
                this.child(Scrollbar::vertical(&scroll_handle))
            })
    }
}

/// The delegate's items, counted through all sections.
pub(crate) struct DelegateRows<'a, D> {
    delegate: &'a D,
    cx: &'a App,
    /// Where each section begins, and then the number of items.
    starts: Vec<usize>,
}

impl<'a, D: ListDelegate> DelegateRows<'a, D> {
    fn new(delegate: &'a D, cx: &'a App) -> Self {
        let mut starts = vec![0];
        for section in 0..delegate.sections_count(cx).max(1) {
            starts.push(starts[section] + delegate.items_count(section, cx));
        }
        Self {
            delegate,
            cx,
            starts,
        }
    }

    fn position(&self, path: IndexPath) -> Option<usize> {
        let (start, end) = (
            *self.starts.get(path.section)?,
            *self.starts.get(path.section + 1)?,
        );
        Some(start + path.row).filter(|ix| *ix < end)
    }

    fn path(&self, ix: usize) -> Option<IndexPath> {
        let section = self
            .starts
            .partition_point(|start| *start <= ix)
            .checked_sub(1)?;
        (ix < self.len()).then(|| IndexPath::new(ix - self.starts[section]).section(section))
    }
}

impl<D: ListDelegate> Rows for DelegateRows<'_, D> {
    fn len(&self) -> usize {
        self.starts[self.starts.len() - 1]
    }

    fn key(&self, ix: usize) -> Option<SharedString> {
        self.delegate.item_key(self.path(ix)?, self.cx)
    }

    fn is_enabled(&self, ix: usize) -> bool {
        self.path(ix)
            .is_some_and(|path| self.delegate.is_item_enabled(path, self.cx))
    }
}

impl<D: ListDelegate> ChoosesRows for ListState<D> {
    type Rows<'a> = DelegateRows<'a, D>;

    fn rows<'a>(&'a self, cx: &'a App) -> DelegateRows<'a, D> {
        DelegateRows::new(&self.delegate, cx)
    }

    fn choosing(&self) -> Option<&Choosing> {
        self.choosing.as_ref()
    }

    fn choosing_mut(&mut self) -> &mut Option<Choosing> {
        &mut self.choosing
    }

    fn cursor(&self, cx: &App) -> Option<usize> {
        self.rows(cx).position(self.selected_index?)
    }

    fn move_cursor(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.rows(cx).path(row);
        self.set_selected_index(ix, window, cx);
    }

    fn follow_cursor(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_index = self.rows(cx).path(row);
        self.delegate
            .set_selected_index(self.selected_index, window, cx);
    }

    fn reveal_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_selected_item(window, cx);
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

impl<D: ListDelegate> FollowsPointer for ListState<D> {
    fn row_pointer(&mut self) -> &mut RowPointer {
        &mut self.pointer
    }

    fn list_behavior(&self) -> ListBehavior {
        self.options.behavior
    }

    fn list_handle(&self) -> &VirtualListScrollHandle {
        &self.scroll_handle
    }

    fn on_point(&mut self, on: Option<NearItem>, window: &mut Window, cx: &mut Context<Self>) {
        let index = on.and_then(|on| match self.rows_cache.get(on.ix)? {
            RowEntry::Entry(index) => Some(index),
            _ => None,
        });
        if !self.options.selects_on_hover {
            let is_beside = on.is_some_and(|on| !on.is_on_item);
            let beside_index = index.filter(|_| is_beside && self.selectable);
            if self.beside_index != beside_index {
                self.beside_index = beside_index;
                cx.notify();
            }
        } else if let Some(index) = index.filter(|index| self.can_confirm(*index, cx))
            && self.selected_index != Some(index)
        {
            self.selected_index = Some(index);
            self.delegate.set_selected_index(Some(index), window, cx);
            cx.notify();
        }
    }

    fn on_choose(
        &mut self,
        ix: usize,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.selectable
            && let Some(RowEntry::Entry(index)) = self.rows_cache.get(ix)
        {
            self.on_item_click(index, modifiers, window, cx);
        }
    }

    fn drags_to_choose(&self) -> bool {
        self.options.dragged_from.is_some()
    }

    fn is_highlighted(&self, ix: usize) -> bool {
        let index = self.rows_cache.get(ix).filter(RowEntry::is_entry);
        index.is_some_and(|entry| self.selected_index == Some(entry.index()))
    }

    fn is_in_popup(&self, position: Point<Pixels>) -> bool {
        let trigger = self.options.dragged_from.unwrap_or_default();
        let mut popup = self.bounds;
        popup.size.height += self.options.popup_goes_on_for;
        popup.contains(&position) || trigger.contains(&position)
    }

    fn on_drag_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_action_cancel(&Cancel, window, cx);
    }
}

impl<D> Focusable for ListState<D>
where
    D: ListDelegate,
{
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.searchable {
            self.query_input.focus_handle(cx)
        } else {
            self.focus_handle.clone()
        }
    }
}
impl<D> EventEmitter<ListEvent> for ListState<D> where D: ListDelegate {}
impl<D> Render for ListState<D>
where
    D: ListDelegate,
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_rows(window, cx);
        self.prepare_items_if_needed(window, cx);
        let is_popup = self.options.selects_on_hover;
        if is_popup {
            self.follow_keys(cx);
        }
        if let Some(keystroke) = self.opened_with.take() {
            self.on_key(&keystroke, window, cx);
        }

        // Scroll to the selected item if it is set.
        if let Some((ix, scroll_to)) = self.deferred_scroll_to_index.take()
            && let Some(item_ix) = self.rows_cache.position_of(&ix)
        {
            match (scroll_to, self.options.behavior.context_rows(cx)) {
                (ScrollTo::InContext, Some(context_rows)) => self
                    .scroll_handle
                    .scroll_to_item_in_context(item_ix, context_rows, |_| true),
                (ScrollTo::InContext, None) => self
                    .scroll_handle
                    .scroll_to_item(item_ix, ScrollStrategy::Top),
                (ScrollTo::Strategy(strategy), _) => {
                    self.scroll_handle.scroll_to_item(item_ix, strategy)
                }
            }
        }

        let loading = self.delegate().loading(cx);
        // The rows show as soon as they're there, so the loading view doesn't stay for them.
        let shows_loading = loading && {
            let delay = self.options.behavior.loading_delay(cx);
            self.loading.shows(loading, delay, cx)
        };
        if !loading && self.loading.is_active() {
            self.loading = LoadingState::default();
        }
        let query_input = if self.searchable {
            // sync placeholder
            if let Some(placeholder) = &self.options.search_placeholder {
                self.query_input.update(cx, |input, cx| {
                    input.set_placeholder(placeholder.clone(), window, cx);
                });
            }
            Some(self.query_input.clone())
        } else {
            None
        };

        let loading_view = if shows_loading {
            Some(after_loading_delay(self.delegate.render_loading(window, cx)).into_any_element())
        } else {
            None
        };
        let initial_view = if let Some(input) = &query_input {
            if input.read(cx).value().is_empty() {
                self.delegate.render_initial(window, cx)
            } else {
                None
            }
        } else {
            None
        };
        let items_count = self.rows_cache.items_count();
        let entities_count = self.rows_cache.len();
        let mouse_right_clicked_index = self.mouse_right_clicked_index;

        let list = v_flex()
            .when(self.options.dragged_from.is_some(), |this| {
                let list = cx.weak_entity();
                this.on_prepaint(move |bounds, _, cx| {
                    _ = list.update(cx, |list, _| list.bounds = bounds);
                })
            })
            .key_context(gpui_base::container_context(
                "List",
                self.focus_handle.is_focused(window),
            ))
            .id("list-state")
            .test_support()
            .track_focus(&{
                // A list with a search field has its stop there.
                let is_stop = self.selectable && !self.searchable;
                let handle = self.focus_handle.clone();
                handle.tab_stop(is_stop && self.options.tab_stop)
            })
            .role(Role::List)
            .when_some(self.options.accessibility_label.clone(), |this, label| {
                this.aria_label(label)
            })
            .size_full()
            .relative()
            .overflow_hidden()
            .when_some(query_input, |this, input| {
                this.child(
                    div()
                        .map(|this| match self.options.size {
                            Size::Small => this.px_1p5(),
                            _ => this.px_2(),
                        })
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            Input::new(&input)
                                .with_size(self.options.size)
                                .loading_delay(self.options.behavior.loading_delay)
                                .prefix(
                                    Icon::new(IconName::Search)
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .cleanable(true)
                                .p_0()
                                .appearance(false),
                        ),
                )
            })
            .when(is_popup, |this| {
                // A click on an item leaves the focus where it is, such as in the search field.
                this.on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            })
            .when(!loading, |this| {
                this.on_action(cx.listener(Self::on_action_cancel))
                    .on_action(cx.listener(Self::on_action_confirm))
                    .on_action(cx.listener(Self::on_action_select_next))
                    .on_action(cx.listener(Self::on_action_select_prev))
                    .when(!is_popup, |this| {
                        // The application's own bindings come first.
                        this.on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                            this.on_key(&event.keystroke, window, cx)
                        }))
                    })
                    // Click out to cancel right clicked row
                    .when(mouse_right_clicked_index.is_some(), |this| {
                        this.on_mouse_down_out(cx.listener(|this, _, window, cx| {
                            this.set_right_clicked_index(None, window, cx);
                            cx.notify();
                        }))
                    })
            })
            .when(!shows_loading, |this| {
                if let Some(view) = initial_view {
                    this.child(view)
                } else {
                    this.child(self.render_items(items_count, entities_count, loading, window, cx))
                }
            })
            .children(loading_view);
        gpui_base::busy(list, loading)
    }
}

/// The height of a list's search field, with the line under it.
pub(crate) fn search_height(size: Size, window: &Window) -> gpui::Pixels {
    let height = match div().input_h(size).style().size.height {
        Some(Length::Definite(height)) => height.to_pixels(px(0.).into(), window.rem_size()),
        _ => px(0.),
    };
    height + px(1.)
}

/// The List element.
#[derive(IntoElement)]
pub struct List<D: ListDelegate + 'static> {
    state: Entity<ListState<D>>,
    style: StyleRefinement,
    options: ListOptions,
}

impl<D> List<D>
where
    D: ListDelegate + 'static,
{
    /// Create a new List element with the given ListState entity.
    pub fn new(state: &Entity<ListState<D>>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
            options: ListOptions::default(),
        }
    }

    /// Set whether the scrollbar is visible, default is `true`.
    pub fn scrollbar_visible(mut self, visible: bool) -> Self {
        self.options.scrollbar_visible = visible;
        self
    }

    /// Sets how many items stay in sight on either side of the selected one when a key moves the
    /// selection. The default is 2. [`Behavior`](gpui_base::behavior::Behavior) has the default for
    /// the whole application.
    pub fn context_rows(mut self, context_rows: impl Into<Setting<ContextRows>>) -> Self {
        self.options.behavior.context_rows = context_rows.into();
        self
    }

    /// Sets how long the list waits before it shows that it's loading. The default is 200 ms.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    ///
    /// Until then the list keeps its rows, and they ignore presses. New rows show as soon as they're
    /// there, so `stay_for` holds only for the spinner of the search field.
    pub fn loading_delay(mut self, loading_delay: impl Into<Setting<LoadingDelay>>) -> Self {
        self.options.behavior.loading_delay = loading_delay.into();
        self
    }

    /// Sets how the list scrolls while something is dragged near its top or bottom. By default it
    /// scrolls once the drag has been within 32 px of the edge for 200 ms, at up to 840 px a second.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    ///
    /// It does so for drags that began in the list and for files of other applications. Add the other
    /// ones with [`Self::edge_scroll_for`].
    pub fn edge_scroll(mut self, edge_scroll: impl Into<Setting<EdgeScroll>>) -> Self {
        self.options.edge_scrolling.setting = edge_scroll.into();
        self
    }

    /// Scrolls the list for drags of a `T` too, wherever they began.
    pub fn edge_scroll_for<T: 'static>(mut self) -> Self {
        self.options.edge_scrolling.add::<T>();
        self
    }

    /// Sets whether each item has a checkbox, in a list where several can be chosen. It adds or removes the
    /// item, so a finger can choose several too. The items have to be drawn with a
    /// [`ListItem`](crate::list::ListItem). See [`ListState::multiple`].
    pub fn checkboxes(mut self, checkboxes: bool) -> Self {
        self.options.checkboxes = checkboxes;
        self
    }

    /// Sets whether the list's padding belongs to the nearest item. By default it does, so a click
    /// there chooses the item. [`Behavior`](gpui_base::behavior::Behavior) has the default for the
    /// whole application.
    pub fn fill_gaps(mut self, fill_gaps: impl Into<Setting<FillGaps>>) -> Self {
        self.options.behavior.fill_gaps = fill_gaps.into();
        self
    }

    /// Sets how far the pointer has to move after a key before the item under it shows that it's
    /// there. The default is 4 px. [`Behavior`](gpui_base::behavior::Behavior) has the default for
    /// the whole application.
    pub fn pointer_slack(mut self, pointer_slack: impl Into<Setting<PointerSlack>>) -> Self {
        self.options.behavior.pointer_slack = pointer_slack.into();
        self
    }

    /// Sets whether letters find an item by its text, and how long after a letter the next one adds to
    /// it. The default is 1,000 ms. [`Behavior`](gpui_base::behavior::Behavior) has the default for
    /// the whole application.
    ///
    /// This needs [`ListDelegate::item_text`]. The application's own bindings of single letters come
    /// first.
    pub fn type_ahead(mut self, type_ahead: impl Into<Setting<TypeAhead>>) -> Self {
        self.options.behavior.type_ahead = type_ahead.into();
        self
    }

    /// Sets whether Tab reaches the list. By default it does, and then the keys choose an item.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.options.tab_stop = tab_stop;
        self
    }

    pub(crate) fn behavior(mut self, behavior: ListBehavior) -> Self {
        self.options.behavior = behavior;
        self
    }

    /// Makes the selection follow the pointer, for a list with one highlight.
    pub(crate) fn selects_on_hover(mut self) -> Self {
        self.options.selects_on_hover = true;
        self
    }

    /// Lets the press that opened the list go on to an item and choose it. `trigger` is where the
    /// control is that opens the list.
    pub(crate) fn dragged_from(mut self, trigger: Option<Bounds<Pixels>>) -> Self {
        self.options.dragged_from = trigger;
        self
    }

    /// Sets the name that screen readers announce for the list, such as "Inbox".
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.options.accessibility_label = Some(label.into());
        self
    }

    /// Says how much there is below the list in its popup, so letting go there isn't outside.
    pub(crate) fn popup_goes_on_for(mut self, height: Pixels) -> Self {
        self.options.popup_goes_on_for = height;
        self
    }

    /// Sets the placeholder text for the search input.
    pub fn search_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.options.search_placeholder = Some(placeholder.into());
        self
    }
}

impl<D> Styled for List<D>
where
    D: ListDelegate + 'static,
{
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<D> Sizable for List<D>
where
    D: ListDelegate + 'static,
{
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.options.size = size.into();
        self
    }
}

impl<D> RenderOnce for List<D>
where
    D: ListDelegate + 'static,
{
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Take paddings, max_height to options, and clear them from style,
        // because they would be applied to the inner virtual list.
        self.options.paddings = self.style.padding.clone();
        self.options.max_height = self.style.max_size.height;
        self.style.padding = EdgesRefinement::default();
        self.style.max_size.height = None;

        self.state.update(cx, |state, _| {
            state.options = self.options;
        });

        let state = self.state.read(cx);
        // The selected item shows where the keys are, if there is one. A popup belongs to a control that
        // shows it.
        let shows_focus = state.selected_index.is_none()
            && !state.options.selects_on_hover
            && is_focus_visible(&state.focus_handle, window, cx);
        div()
            .id("list")
            .relative()
            .size_full()
            .refine_style(&self.style)
            .child(self.state.clone())
            .when(shows_focus, |this| focus_ring_inside(this, window, cx))
    }
}

#[cfg(test)]
mod measurement_tests {
    use super::*;
    use crate::list::ListItem;
    use gpui::{Element, TestAppContext};

    struct Delegate {
        counts: Vec<usize>,
    }

    impl ListDelegate for Delegate {
        type Item = ListItem;
        fn sections_count(&self, _: &App) -> usize {
            self.counts.len()
        }
        fn items_count(&self, section: usize, _: &App) -> usize {
            self.counts[section]
        }
        fn set_selected_index(
            &mut self,
            _: Option<IndexPath>,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) {
        }
        fn render_item(
            &mut self,
            index: IndexPath,
            _: &mut Window,
            _: &mut Context<ListState<Self>>,
        ) -> Option<ListItem> {
            (index.row < *self.counts.get(index.section)?)
                .then(|| ListItem::new(index.row).h(px(if index.row == 0 { 36. } else { 48. })))
        }
    }

    #[gpui::test]
    fn measures_an_existing_row_when_the_requested_item_is_absent(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                let list = cx.new(|cx| ListState::new(Delegate { counts: vec![0, 2] }, window, cx));
                list.update(cx, |list, cx| {
                    for (requested, expected_height) in [
                        (IndexPath::default(), 36.),
                        (IndexPath::new(1).section(1), 48.),
                        (IndexPath::new(99).section(1), 36.),
                        (IndexPath::new(0).section(99), 36.),
                    ] {
                        list.set_item_to_measure_index(requested, window, cx);
                        list.prepare_items_if_needed(window, cx);
                        let position = list
                            .rows_cache
                            .position_of(&IndexPath::new(0).section(1))
                            .unwrap();
                        assert_eq!(
                            list.rows_cache.entries_sizes[position].height,
                            px(expected_height)
                        );
                        assert_eq!(list.item_to_measure_index, requested);
                    }
                    let requested = IndexPath::new(1).section(1);
                    list.set_item_to_measure_index(requested, window, cx);
                    // Filtering removes the requested row, then all rows, before restoring it.
                    for (counts, expected_height) in [
                        (vec![0, 2], Some(48.)),
                        (vec![0, 1], Some(36.)),
                        (vec![0, 0], None),
                        (vec![0, 2], Some(48.)),
                    ] {
                        list.delegate.counts = counts;
                        list.prepare_items_if_needed(window, cx);
                        if let Some(height) = expected_height {
                            let position = list
                                .rows_cache
                                .position_of(&IndexPath::new(0).section(1))
                                .unwrap();
                            assert_eq!(list.rows_cache.entries_sizes[position].height, px(height));
                        } else {
                            assert_eq!(list.rows_cache.items_count(), 0);
                            assert!(list.rows_cache.entries_sizes.is_empty());
                        }
                        assert_eq!(list.item_to_measure_index, requested);
                    }
                });
                div()
            },
        );
    }

    #[gpui::test]
    fn list_state_has_list_role(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        window.draw(
            gpui::point(px(0.), px(0.)),
            size(px(300.), px(300.)),
            |window, cx| {
                let list = cx.new(|cx| ListState::new(Delegate { counts: vec![2] }, window, cx));
                list.update(cx, |list, cx| {
                    let element = list.render(window, cx).into_element();
                    assert_eq!(element.a11y_role(), Some(Role::List));
                });
                div()
            },
        );
    }

    /// A list 120 px tall with 30 rows, inside a page that scrolls.
    struct NestedListTest {
        list: Entity<ListState<Delegate>>,
    }

    impl Render for NestedListTest {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            use crate::scroll::ScrollableElement as _;
            div().w(px(200.)).h(px(200.)).overflow_y_scrollbar().child(
                v_flex()
                    .child(
                        div()
                            .h(px(40.))
                            .flex_shrink_0()
                            .debug_selector(|| "page-first-row".into()),
                    )
                    .child(
                        div()
                            .h(px(120.))
                            .flex_shrink_0()
                            .child(List::new(&self.list)),
                    )
                    .child(div().h(px(400.)).flex_shrink_0()),
            )
        }
    }

    #[gpui::test]
    fn the_wheel_over_a_list_in_a_scrolling_page_moves_only_the_list(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|window, cx| NestedListTest {
            list: cx.new(|cx| ListState::new(Delegate { counts: vec![30] }, window, cx)),
        });
        let cx: &mut gpui::VisualTestContext = cx;
        let draw = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
        };
        let wheel = |cx: &mut gpui::VisualTestContext, y: f32, dy: f32| {
            cx.simulate_event(gpui::ScrollWheelEvent {
                position: gpui::point(px(10.), px(y)),
                delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(dy))),
                ..Default::default()
            });
        };
        draw(cx);
        let list = cx.update(|_, cx| view.read(cx).list.clone());
        let list_offset = |cx: &mut gpui::VisualTestContext| {
            cx.update(|_, cx| list.read(cx).scroll_handle().offset().y)
        };
        let page = cx.debug_bounds("page-first-row").unwrap().top();

        wheel(cx, 100., -50.);
        draw(cx);
        assert_eq!(list_offset(cx), px(-50.));
        assert_eq!(cx.debug_bounds("page-first-row").unwrap().top(), page);

        // The page itself, above the list, still scrolls.
        wheel(cx, 20., -30.);
        draw(cx);
        assert_eq!(
            cx.debug_bounds("page-first-row").unwrap().top(),
            page - px(30.)
        );
        assert_eq!(list_offset(cx), px(-50.));
    }
}
