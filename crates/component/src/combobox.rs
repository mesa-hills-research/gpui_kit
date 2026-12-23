use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, DismissEvent, Edges, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement, Length,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Render, RenderOnce, ScrollStrategy,
    SharedString, StatefulInteractiveElement, StyleRefinement, Styled, WeakEntity, Window,
    deferred, div, prelude::FluentBuilder, px, rems,
};

use rust_i18n::t;

pub use crate::select::Caret;

use crate::{
    ActiveTheme, Disableable, ElementExt as _, Icon, IconName, IndexPath, Sizable, Size,
    StyleSized, StyledExt,
    field_context::field,
    h_flex,
    input::{clear_button, input_style},
    list::{List, ListBehavior, ListState},
    searchable_list::{
        SearchableListAdapter, SearchableListChange, SearchableListDelegate, SearchableListItem,
        SearchableListState,
    },
    sizing::POPUP_ITEM_INSET,
    v_flex,
};
use crate::{
    ThemeStyled as _, list::search_height, popover::dropdown_list_height, styled::is_focus_visible,
    validity::is_invalid,
};
use gpui_base::{
    Combobox as BaseCombobox, GlobalState, TestSupportExt as _,
    behavior::{ContextRows, DragToChoose, FillGaps, LoadingDelay, PointerSlack, Setting},
};

// MARK: ComboboxTriggerContext

/// Context passed to the `render_trigger` closure on [`Combobox`].
///
/// The fields are private and reached through the methods below, so that a new
/// one can be added without breaking the trigger renderers.
pub struct ComboboxTriggerContext<'a, D: SearchableListDelegate + 'static> {
    selection: &'a [(IndexPath, D::Item)],
    placeholder: Option<&'a SharedString>,
    open: bool,
    disabled: bool,
    size: Size,
}

impl<'a, D: SearchableListDelegate + 'static> ComboboxTriggerContext<'a, D> {
    /// The items currently selected, empty when the combobox has no value.
    pub fn selection(&self) -> &'a [(IndexPath, D::Item)] {
        self.selection
    }

    pub fn placeholder(&self) -> Option<&'a SharedString> {
        self.placeholder
    }

    /// Whether the dropdown list is showing.
    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn size(&self) -> Size {
        self.size
    }
}

// MARK: ComboboxChange

/// Compatibility alias. Use [`SearchableListChange`] in new code.
pub type ComboboxChange = SearchableListChange;

// MARK: ComboboxOptions

struct ComboboxOptions {
    style: StyleRefinement,
    size: Size,
    cleanable: bool,
    placeholder: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    search_placeholder: Option<SharedString>,
    menu_width: Length,
    menu_max_h: Length,
    disabled: bool,
    invalid: Option<bool>,
    behavior: ListBehavior,
    appearance: bool,
    focus_ring_enabled: bool,
    trigger_icon: Option<Icon>,
    check_icon: Option<Icon>,
}

impl Default for ComboboxOptions {
    fn default() -> Self {
        Self {
            style: StyleRefinement::default(),
            size: Size::default(),
            cleanable: false,
            placeholder: None,
            accessibility_label: None,
            search_placeholder: None,
            menu_width: Length::Auto,
            menu_max_h: rems(20.).into(),
            disabled: false,
            invalid: None,
            behavior: ListBehavior::default(),
            appearance: true,
            focus_ring_enabled: true,
            trigger_icon: None,
            check_icon: None,
        }
    }
}

// MARK: ComboboxState

/// State of the [`Combobox`] component.
pub struct ComboboxState<D: SearchableListDelegate + 'static>
where
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    pub(crate) state: SearchableListState<D>,

    // Combobox-specific fields
    multiple: bool,
    searchable: bool,
    trigger_icon: Option<Icon>,
    check_icon: Option<Icon>,
    render_trigger: Option<
        Box<dyn Fn(&ComboboxTriggerContext<D>, &mut Window, &mut App) -> AnyElement + 'static>,
    >,
    footer: Option<Box<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>>,
    /// As last drawn. Zero without a footer.
    footer_height: Pixels,
    /// Whether the last press on the control opened the list, so letting go doesn't close it.
    opened_by_press: bool,
    focus_ring_enabled: bool,
}

/// Events emitted by [`ComboboxState`].
pub enum ComboboxEvent<D: SearchableListDelegate + 'static>
where
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    /// Emitted on every toggle (item added or removed).
    Change(Vec<<D::Item as SearchableListItem>::Value>),
    /// Emitted when the popover closes.
    Confirm(Vec<<D::Item as SearchableListItem>::Value>),
}

impl<D> ComboboxState<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    /// Create a new `Combobox` state.
    pub fn new(
        delegate: D,
        selected_indices: Vec<IndexPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak = cx.entity().downgrade();
        let weak_confirm = weak.clone();
        let weak_cancel = weak.clone();
        let weak_empty = weak;

        let state = SearchableListState::new(
            delegate,
            selected_indices,
            move |selected_index, _secondary, window, cx| {
                cx.defer_in(window, {
                    let state = weak_confirm.clone();
                    move |list, window, cx| {
                        if let Some(ix) = selected_index {
                            Self::choose(&state, list, ix, window, cx);
                        }
                    }
                });
            },
            // On cancellation, close the menu and emit Confirm with the current
            // values.
            move |_final_selected_index, window, cx| {
                cx.defer_in(window, {
                    let weak_cancel = weak_cancel.clone();
                    move |list, window, cx| {
                        let closes = weak_cancel.update(cx, |this, cx| {
                            // Cancel also reaches `BaseCombobox`. It may
                            // already have confirmed and closed before this
                            // deferred callback.
                            let closes = this.state.open;
                            if closes {
                                cx.emit(ComboboxEvent::Confirm(this.selected_values()));
                                this.set_open(false, cx);
                                this.focus(window, cx);
                            }
                            closes
                        });
                        if closes.unwrap_or_default() {
                            Self::forget_search(&weak_cancel, list, window, cx);
                        }
                    }
                });
            },
            // on_render_empty
            move |window, cx| {
                if let Some(empty) = weak_empty
                    .upgrade()
                    .and_then(|e| e.read(cx).state.empty.as_ref().map(|f| f(window, cx)))
                {
                    empty
                } else {
                    h_flex()
                        .justify_center()
                        .py_6()
                        .text_color(cx.theme().muted_foreground.opacity(0.6))
                        .child(Icon::new(IconName::Inbox).size(px(28.)))
                        .into_any_element()
                }
            },
            Self::on_blur,
            window,
            cx,
        );

        Self {
            state,
            multiple: false,
            searchable: false,
            trigger_icon: None,
            check_icon: None,
            render_trigger: None,
            footer: None,
            footer_height: px(0.),
            opened_by_press: false,
            focus_ring_enabled: true,
        }
    }

    /// Enable multi-select mode.
    ///
    /// Set to `true` to toggle items without closing the dropdown. By default, clicking an item
    /// replaces the selection and closes the dropdown.
    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }

    /// Enable or disable the search input at the top of the dropdown.
    pub fn searchable(mut self, searchable: bool) -> Self {
        self.searchable = searchable;
        self
    }

    /// Return the currently selected values.
    pub fn selected_values(&self) -> Vec<<D::Item as SearchableListItem>::Value> {
        self.state.selected_values()
    }

    /// Return the first selected value, or `None` when nothing is selected.
    ///
    /// Convenience for single-select mode (`.multiple(false)`).
    pub fn selected_value(&self) -> Option<<D::Item as SearchableListItem>::Value> {
        self.state.selected_values().into_iter().next()
    }

    /// Return the currently selected `(IndexPath, Item)` pairs.
    pub fn selection(&self) -> &[(IndexPath, D::Item)] {
        self.state.selection()
    }

    /// Replace the entire selection set by item values.
    ///
    /// Values are resolved through the current delegate. Values that cannot be resolved are
    /// ignored. This updates the committed selection and snapshot without emitting a
    /// [`ComboboxEvent`].
    pub fn set_selected_values(
        &mut self,
        values: &[<D::Item as SearchableListItem>::Value],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.clear_query(window, cx);

        let selected_indices = {
            let list = self.state.list.read(cx);
            let delegate = &list.delegate().delegate;

            values
                .iter()
                .filter_map(|value| delegate.position(value))
                .collect::<Vec<_>>()
        };

        self.set_selected_indices(selected_indices, window, cx);
    }

    /// Replace the entire selection set.
    pub fn set_selected_indices(
        &mut self,
        indices: impl IntoIterator<Item = IndexPath>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.set_selected_indices(indices, cx);
        self.state.sync_snapshot(cx);
        cx.notify();
    }

    /// Add a single index to the selection, if not already present, returning whether it was added.
    pub fn add_selected_index(&mut self, index: IndexPath, cx: &mut Context<Self>) -> bool {
        let added = self.state.add_selected_index(index, cx);

        if added {
            self.state.sync_snapshot(cx);
            cx.notify();
        }

        added
    }

    /// Remove a single index from the selection, returning whether it was removed.
    pub fn remove_selected_index(&mut self, index: IndexPath, cx: &mut Context<Self>) -> bool {
        let removed = self.state.remove_selected_index(index);

        if removed {
            self.state.sync_snapshot(cx);
        }

        removed
    }

    /// Clear all selected values.
    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.state.selection.clear();
        self.state.sync_snapshot(cx);
        cx.emit(ComboboxEvent::Change(self.selected_values()));
        cx.notify();
    }

    /// Replace the underlying delegate (item data source).
    pub fn set_items(&mut self, items: D, _: &mut Window, cx: &mut Context<Self>) {
        self.state.list.update(cx, |list, _| {
            list.delegate_mut().delegate = items;
        });
    }

    /// Focus the trigger.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.state.focus_handle.focus(window, cx);
    }

    /// Returns the search query.
    pub fn query(&self, cx: &App) -> SharedString {
        self.state.list.read(cx).query_input.read(cx).value()
    }

    /// Sets the search query and updates the filtered items.
    pub fn set_query(&self, query: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let query = query.into();
        self.state.list.update(cx, |list, cx| {
            list.set_query(query.as_ref(), window, cx);
        });
    }

    fn selection_changes(
        multiple: bool,
        selection: &[(IndexPath, D::Item)],
        ix: IndexPath,
        item: &D::Item,
    ) -> Vec<SearchableListChange> {
        let is_selected = selection
            .iter()
            .any(|(_, selected_item)| selected_item.value() == item.value());

        if multiple {
            if is_selected {
                vec![SearchableListChange::Deselect { index: ix }]
            } else {
                vec![SearchableListChange::Select { index: ix }]
            }
        } else {
            let mut changes: Vec<SearchableListChange> = selection
                .iter()
                .map(|(cur_ix, _)| SearchableListChange::Deselect { index: *cur_ix })
                .collect();
            changes.push(SearchableListChange::Select { index: ix });
            changes
        }
    }

    /// Chooses the option at `ix`, or takes it away when there can be several. With one, the list closes,
    /// also when the option was chosen already.
    ///
    /// The list calls this while it's being updated, so nothing here may go through its entity.
    fn choose(
        state: &WeakEntity<Self>,
        list: &mut ListState<SearchableListAdapter<D>>,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<SearchableListAdapter<D>>>,
    ) {
        let Some(item) = list.delegate().delegate.item(ix).cloned() else {
            return;
        };
        let Some(this) = state.upgrade() else {
            return;
        };
        let (multiple, mut selection) = {
            let this = this.read(cx);
            (this.multiple, this.state.selection.clone())
        };
        let values = |selection: &[(IndexPath, D::Item)]| {
            let values = selection.iter().map(|(_, item)| item.value().clone());
            values.collect::<Vec<_>>()
        };
        let before = values(&selection);
        let changes = Self::selection_changes(multiple, &selection, ix, &item);
        let delegate = &mut list.delegate_mut().delegate;
        delegate.on_will_change(&mut selection, &changes);
        // The places say nothing, because a search puts other options there.
        let after = values(&selection);
        let has_changed = before != after;
        // A delegate that refuses the option keeps the list open.
        let closes = !multiple && (has_changed || after.contains(item.value()));

        this.update(cx, |this, cx| {
            this.state.selection = selection.clone();
            if has_changed {
                cx.emit(ComboboxEvent::Change(after));
                cx.notify();
            }
            if closes {
                cx.emit(ComboboxEvent::Confirm(this.selected_values()));
                this.set_open(false, cx);
                this.focus(window, cx);
            }
        });
        if closes {
            Self::forget_search(state, list, window, cx);
            selection = this.read(cx).state.selection.clone();
        }
        let adapter = list.delegate_mut();
        adapter.update_selection_snapshot(selection.clone());
        if closes && has_changed {
            adapter.delegate.on_confirm(&selection);
        }
    }

    /// Takes the search away from a list that has closed and is being updated. See [`Self::close`].
    fn forget_search(
        state: &WeakEntity<Self>,
        list: &mut ListState<SearchableListAdapter<D>>,
        window: &mut Window,
        cx: &mut Context<ListState<SearchableListAdapter<D>>>,
    ) {
        if list.query_input.read(cx).value().is_empty() {
            return;
        }
        list.set_query("", window, cx);
        let selection = state.update(cx, |this, _| {
            this.state.find_selection(&list.delegate().delegate);
            this.state.selection.clone()
        });
        if let Ok(selection) = selection {
            list.delegate_mut().update_selection_snapshot(selection);
        }
    }

    /// Closes the list and gives the focus back to the control.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.emit(ComboboxEvent::Confirm(self.selected_values()));
        self.close(window, cx);
        self.focus(window, cx);
    }

    fn on_blur(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.has_focus(window, cx) {
            return;
        }

        self.close(window, cx);
    }

    /// Opens the list with the press, so the same press can go on to an option.
    fn on_press(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The press may have gone to a button in the control, such as the one that clears it.
        self.opened_by_press = !self.state.open && !window.default_prevented();
        if !self.opened_by_press {
            return;
        }
        cx.stop_propagation();
        // The list keeps the focus, and the drag selects no text.
        window.prevent_default();
        GlobalState::suppress_text_selection(cx);
        self.open(window, cx);
        self.state.list.focus_handle(cx).focus(window, cx);
    }

    fn toggle_menu(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if std::mem::take(&mut self.opened_by_press) {
            return;
        }

        if self.state.open {
            self.dismiss(window, cx);
        } else {
            self.open(window, cx);
            self.state.list.focus_handle(cx).focus(window, cx);
        }
    }

    /// Close the menu when a press lands outside the popup.
    ///
    /// Let presses on the trigger propagate so the tag removal and clear buttons receive them.
    /// `toggle_menu` closes the menu on release.
    fn on_press_outside(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.state.open || self.state.bounds.contains(&event.position) {
            return;
        }

        cx.stop_propagation();
        self.dismiss(window, cx);
    }

    /// Opens the list at the first chosen option in it. With a search that the application set, that's
    /// the first one it found.
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_open(true, cx);
        // The application may have replaced the options since the list closed.
        self.find_selection(cx);
        self.state.list.clone().update(cx, |list, cx| {
            let first = if list.query_input.read(cx).value().is_empty() {
                self.state.first_chosen(&list.delegate().delegate, cx)
            } else {
                list.first_enabled_index(cx)
            };
            list.set_selected_index(first, window, cx);
            match first {
                Some(_) => list.reveal_selected_item(cx),
                None => list.scroll_to_item(IndexPath::default(), ScrollStrategy::Top, window, cx),
            }
        });
    }

    /// Closes the list and takes the search away, so every option shows when it opens again.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.open {
            return;
        }
        self.set_open(false, cx);
        self.state.clear_query(window, cx);
        self.find_selection(cx);
    }

    fn find_selection(&mut self, cx: &mut Context<Self>) {
        let list = self.state.list.clone();
        self.state
            .find_selection(&list.read(cx).delegate().delegate);
        self.state.sync_snapshot(cx);
    }

    fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        self.state.open = open;
        self.state.deferred_context = open.then(|| GlobalState::register_deferred_popover(cx));
        cx.notify();
    }

    fn clean(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.clear_selection(cx);
    }

    /// What the control shows, which is also its value for screen readers.
    fn shown_text(&self) -> SharedString {
        let titles = self.state.selection.iter().map(|(_, item)| item.title());
        let shown = titles.take(if self.multiple { usize::MAX } else { 1 });
        match shown.collect::<Vec<_>>().as_slice() {
            [] => (self.state.placeholder.clone())
                .unwrap_or_else(|| t!("ComboBox.placeholder").into()),
            [title] => title.clone(),
            titles => titles.join(", ").into(),
        }
    }

    fn default_trigger_body(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w_full()
            .overflow_hidden()
            .whitespace_nowrap()
            .truncate()
            .when(self.state.selection.is_empty(), |this| {
                this.text_color(cx.theme().muted_foreground)
            })
            .child(self.shown_text())
            .into_any_element()
    }
}

impl<D> Render for ComboboxState<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let searchable = self.searchable;
        let is_focused = is_focus_visible(&self.state.focus_handle, window, cx);
        let show_clean = self.state.cleanable && !self.state.selection.is_empty();
        let bounds = self.state.bounds;
        let allow_open = !self.state.disabled;
        let outline_visible = self.state.open || (is_focused && !self.state.disabled);
        let disabled = self.state.disabled;

        let (bg, fg) = input_style(disabled, cx);

        self.state.list.update(cx, |list, cx| {
            list.set_searchable(searchable, cx);
            list.delegate_mut().size = self.state.size;
            list.delegate_mut().check_icon = self.check_icon.clone();
        });

        let selection = &self.state.selection;
        let placeholder = self.state.placeholder.as_ref();
        let open = self.state.open;
        let size = self.state.size;
        let has_custom_trigger = self.render_trigger.is_some();

        let trigger_body = if let Some(render_trigger) = &self.render_trigger {
            let trigger = ComboboxTriggerContext {
                selection,
                placeholder,
                open,
                disabled,
                size,
            };

            render_trigger(&trigger, window, cx)
        } else {
            self.default_trigger_body(cx)
        };

        let trailing: AnyElement = if has_custom_trigger {
            div().into_any_element()
        } else if show_clean {
            clear_button(cx)
                .map(|this| {
                    if disabled {
                        this.disabled(true)
                    } else {
                        this.on_click(cx.listener(Self::clean))
                    }
                })
                .into_any_element()
        } else if let Some(icon) = self.trigger_icon.clone() {
            icon.xsmall()
                .text_color(cx.theme().muted_foreground)
                .into_any_element()
        } else {
            Caret::new(size)
                .text_color(cx.theme().muted_foreground)
                .into_any_element()
        };

        let drags_to_choose = self.state.behavior.drags_to_choose(cx);
        let toggle_handler: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>> =
            if allow_open {
                Some(Box::new(cx.listener(Self::toggle_menu)))
            } else {
                None
            };
        let press_handler = (allow_open && drags_to_choose).then(|| cx.listener(Self::on_press));

        let footer_el = self.footer.as_ref().map(|footer| {
            let state = cx.entity();
            div()
                .flex_none()
                .border_t_1()
                .border_color(cx.theme().border)
                .p_1()
                .child(footer(window, cx))
                .on_prepaint(move |bounds, window, cx| {
                    let height = bounds.size.height + px(1.);
                    if state.read(cx).footer_height == height {
                        return;
                    }
                    state.update(cx, |state, _| state.footer_height = height);
                    // The list has the wrong height until the next frame.
                    window.on_next_frame(|window, _| window.refresh());
                })
                .into_any_element()
        });
        if footer_el.is_none() {
            self.footer_height = px(0.);
        }
        let search_height = if searchable {
            search_height(size, window)
        } else {
            px(0.)
        };
        let list_height = dropdown_list_height(
            self.state.menu_max_h,
            bounds,
            search_height + self.footer_height,
            size,
            window,
            cx,
        );

        let dismiss_handler: Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static> =
            Box::new(cx.listener(Self::on_press_outside));

        let state = cx.weak_entity();
        let wrapper = div().size_full().relative().when(self.state.open, |this| {
            // Past the last control in the popup, Tab goes on from this one. The popup is drawn behind
            // everything else, so it would go around to the first control of the window.
            gpui_base::before_tab(this, move |step, window, cx| {
                let stays = state.update(cx, |this, cx| {
                    let stays = this.state.tab_in_popup(step, window, cx);
                    if !stays {
                        this.dismiss(window, cx);
                    }
                    stays
                });
                stays.unwrap_or_default()
            })
        });
        wrapper.child(
            div()
                .relative()
                .child(render_trigger_container(
                    disabled,
                    is_invalid(self.state.invalid),
                    self.state.appearance,
                    self.focus_ring_enabled,
                    self.state.size,
                    &self.state.style,
                    bg,
                    fg,
                    outline_visible,
                    open,
                    trigger_body,
                    trailing,
                    toggle_handler,
                    press_handler,
                    {
                        let state = cx.entity();
                        move |bounds, _, cx| {
                            // The list is as wide as the control with its border.
                            let bounds = bounds.dilate(px(1.));
                            state.update(cx, |this, _| this.state.bounds = bounds)
                        }
                    },
                    window,
                    cx,
                ))
                .when(self.state.open, |this| {
                    this.child(
                        deferred(render_popup_shell(
                            ("combobox-popup", cx.entity_id()),
                            &self.state.list,
                            &self.state.popup_focus,
                            self.state.menu_width,
                            self.state.search_placeholder.clone(),
                            self.state.accessibility_label.clone(),
                            self.state.size,
                            list_height,
                            self.state.behavior,
                            bounds,
                            drags_to_choose,
                            self.footer_height,
                            footer_el,
                            dismiss_handler,
                            cx,
                        ))
                        .with_priority(gpui_base::POPUP_PRIORITY),
                    )
                }),
        )
    }
}

impl<D> EventEmitter<ComboboxEvent<D>> for ComboboxState<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
}
impl<D> EventEmitter<DismissEvent> for ComboboxState<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
}

impl<D> Focusable for ComboboxState<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.state.open {
            self.state.list.focus_handle(cx)
        } else {
            self.state.focus_handle.clone()
        }
    }
}

// MARK: Combobox element

/// A combo box with support for single and multi-select.
///
/// In single-select mode, the dropdown closes when an item is chosen. In multi-select mode, clicking
/// an item toggles it and the dropdown stays open until the user presses Escape or clicks outside.
#[derive(IntoElement)]
pub struct Combobox<D: SearchableListDelegate + 'static>
where
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    id: ElementId,
    state: Entity<ComboboxState<D>>,
    options: ComboboxOptions,
    render_trigger: Option<
        Box<dyn Fn(&ComboboxTriggerContext<D>, &mut Window, &mut App) -> AnyElement + 'static>,
    >,
    footer: Option<Box<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>>,
    empty: Option<Box<dyn Fn(&mut Window, &App) -> AnyElement + 'static>>,
}

impl<D> Combobox<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    pub fn new(state: &Entity<ComboboxState<D>>) -> Self {
        Self {
            id: ("multi-combo-box", state.entity_id()).into(),
            state: state.clone(),
            options: ComboboxOptions::default(),
            render_trigger: None,
            footer: None,
            empty: None,
        }
    }

    /// Sets an explicit identity for the root of the control.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// Set the width of the dropdown menu.
    pub fn menu_width(mut self, width: impl Into<Length>) -> Self {
        self.options.menu_width = width.into();
        self
    }

    /// Set the maximum height of the dropdown menu.
    pub fn menu_max_h(mut self, max_h: impl Into<Length>) -> Self {
        self.options.menu_max_h = max_h.into();
        self
    }

    /// Set the placeholder text shown when no items are selected.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.options.placeholder = Some(placeholder.into());
        self
    }

    /// Sets the name that screen readers announce for the control and its list. The chosen options and the
    /// placeholder are its value, and not its name.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.options.accessibility_label = Some(label.into());
        self
    }

    /// Override the trigger chevron icon.
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.options.trigger_icon = Some(icon.into());
        self
    }

    /// Override the trailing check icon shown next to selected items.
    pub fn check_icon(mut self, icon: impl Into<Icon>) -> Self {
        self.options.check_icon = Some(icon.into());
        self
    }

    /// Set the placeholder text for the search input.
    pub fn search_placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.options.search_placeholder = Some(placeholder.into());
        self
    }

    /// Show a clear button when at least one item is selected.
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.options.cleanable = cleanable;
        self
    }

    /// Sets how many options stay in sight on either side of the highlighted one when a key moves
    /// the highlight. The default is 2. [`Behavior`](gpui_base::behavior::Behavior) has the default
    /// for the whole application.
    pub fn context_rows(mut self, context_rows: impl Into<Setting<ContextRows>>) -> Self {
        self.options.behavior.context_rows = context_rows.into();
        self
    }

    /// Sets whether the padding around the options belongs to the nearest one. By default it does, so
    /// a click there chooses the option. [`Behavior`](gpui_base::behavior::Behavior) has the default
    /// for the whole application.
    pub fn fill_gaps(mut self, fill_gaps: impl Into<Setting<FillGaps>>) -> Self {
        self.options.behavior.fill_gaps = fill_gaps.into();
        self
    }

    /// Sets how far the pointer has to move after a key, or after the list opened under it, before it
    /// takes the highlight. The default is 4 px. [`Behavior`](gpui_base::behavior::Behavior) has the
    /// default for the whole application.
    pub fn pointer_slack(mut self, pointer_slack: impl Into<Setting<PointerSlack>>) -> Self {
        self.options.behavior.pointer_slack = pointer_slack.into();
        self
    }

    /// Sets whether a press can open the list, move to an option, and choose it by letting go. By
    /// default it can, and the list opens as soon as the control is pressed. Otherwise the list opens
    /// when the press is let go. [`Behavior`](gpui_base::behavior::Behavior) has the default for the
    /// whole application.
    pub fn drag_to_choose(mut self, drag_to_choose: impl Into<Setting<DragToChoose>>) -> Self {
        self.options.behavior.drag_to_choose = drag_to_choose.into();
        self
    }

    /// Sets when the spinner of the search field shows during a search. By default that's after
    /// 200 ms, and then it stays for at least 300 ms. [`Behavior`](gpui_base::behavior::Behavior) has
    /// the default for the whole application.
    pub fn loading_delay(mut self, loading_delay: impl Into<Setting<LoadingDelay>>) -> Self {
        self.options.behavior.loading_delay = loading_delay.into();
        self
    }

    /// Sets whether the value is wrong, which gives the control a border in `danger`. By default a
    /// [`Field`](crate::form::Field) with an error around it says so.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.options.invalid = Some(invalid);
        self
    }

    /// Set the disabled state.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.options.disabled = disabled;
        self
    }

    /// Set a custom closure that renders the empty-state element.
    pub fn empty<E: IntoElement + 'static>(
        mut self,
        builder: impl Fn(&mut Window, &App) -> E + 'static,
    ) -> Self {
        self.empty = Some(Box::new(move |window, cx| {
            builder(window, cx).into_any_element()
        }));
        self
    }

    /// Control whether the trigger shows a border and background.
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.options.appearance = appearance;
        self
    }

    /// Override the entire trigger element.
    ///
    /// The list opens as soon as the trigger is pressed. If you put a control of your own in it that isn't
    /// a [`Button`](crate::button::Button), call `window.prevent_default()` when it's pressed, or the
    /// list opens too.
    pub fn render_trigger<E: IntoElement + 'static>(
        mut self,
        f: impl Fn(&ComboboxTriggerContext<D>, &mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.render_trigger = Some(Box::new(move |trigger, window, cx| {
            f(trigger, window, cx).into_any_element()
        }));
        self
    }

    /// Render an element below a separator at the bottom of the dropdown.
    pub fn footer<E: IntoElement + 'static>(
        mut self,
        f: impl Fn(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        self.footer = Some(Box::new(move |window, cx| f(window, cx).into_any_element()));
        self
    }
}

impl<D> Sizable for Combobox<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.options.size = size.into();
        self
    }
}

impl<D> crate::FocusableExt for Combobox<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.options.focus_ring_enabled = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.options.focus_ring_enabled
    }
}

impl<D> Styled for Combobox<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.options.style
    }
}

impl<D> RenderOnce for Combobox<D>
where
    D: SearchableListDelegate + 'static,
    <D::Item as SearchableListItem>::Value: PartialEq + Clone,
{
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let disabled = self.options.disabled;
        let focus_handle = self.state.read(cx).state.focus_handle.clone();
        let render_trigger = self.render_trigger;
        let footer = self.footer;
        let empty = self.empty;
        let mut opts = self.options;
        let field = field();
        opts.accessibility_label = opts.accessibility_label.or(field.label);

        self.state.update(cx, |this, _| {
            this.state.style = opts.style;
            this.state.size = opts.size;
            this.state.cleanable = opts.cleanable;
            this.state.placeholder = opts.placeholder;
            this.state.search_placeholder = opts.search_placeholder;
            this.state.accessibility_label = opts.accessibility_label.clone();
            this.state.menu_width = opts.menu_width;
            this.state.menu_max_h = opts.menu_max_h;
            this.state.disabled = opts.disabled;
            this.state.invalid = opts.invalid;
            this.state.behavior = opts.behavior;
            this.state.appearance = opts.appearance;
            this.focus_ring_enabled = opts.focus_ring_enabled;
            this.trigger_icon = opts.trigger_icon;
            this.check_icon = opts.check_icon;
            this.render_trigger = render_trigger;
            this.footer = footer;

            if let Some(empty) = empty {
                this.state.empty = Some(empty);
            }
        });

        let is_open = self.state.read(cx).state.open;
        let shown_text = self.state.read(cx).shown_text();
        let content_focus_handle = self.state.read(cx).state.list.focus_handle(cx);
        let open_state = self.state.clone();
        let confirm_state = self.state.clone();

        BaseCombobox::new(self.id)
            .when_some(opts.accessibility_label, |this, label| {
                this.accessibility_label(label)
            })
            .accessibility_value(shown_text)
            .when_some(field.description, |this, description| {
                this.accessibility_description(description)
            })
            .aria_required(field.is_required)
            .open(is_open)
            .disabled(disabled)
            .focus_handle(&focus_handle)
            .content_focus_handle(&content_focus_handle)
            .on_open_change(move |open, window, cx| {
                open_state.update(cx, |state, cx| match open {
                    true => state.open(window, cx),
                    false => state.close(window, cx),
                });
            })
            // This combobox commits its pending selection when the popup
            // closes, so it listens for dismissal rather than Confirm.
            .on_dismiss(move |_, cx| {
                confirm_state.update(cx, |state, cx| {
                    cx.emit(ComboboxEvent::Confirm(state.selected_values()));
                });
            })
            .size_full()
            .child(self.state)
    }
}

// MARK: Rendering helpers

/// Renders the styled trigger container.
#[allow(clippy::too_many_arguments)]
fn render_trigger_container(
    disabled: bool,
    is_invalid: bool,
    appearance: bool,
    focus_ring_enabled: bool,
    size: Size,
    style: &StyleRefinement,
    bg: Hsla,
    fg: Hsla,
    outline_visible: bool,
    open: bool,
    trigger_body: AnyElement,
    trailing: AnyElement,
    toggle_handler: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    press_handler: Option<impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>,
    on_prepaint: impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static,
    window: &Window,
    cx: &mut App,
) -> impl IntoElement {
    let relief = cx
        .theme()
        .control_depth()
        .filter(|_| appearance && !disabled);
    div()
        .id("input")
        .test_support()
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .border_1()
        .border_color(cx.theme().transparent)
        .when(appearance, |this| {
            this.bg(bg)
                .text_color(fg)
                .when(disabled, |this| this.opacity(0.5))
                .border_color(cx.theme().input)
                .rounded(cx.theme().radius)
        })
        .when_some(relief, |this, relief| {
            relief.trigger(this, open, cx.theme())
        })
        .input_size(size)
        .input_text_size(size)
        .refine_style(style)
        .when(
            outline_visible && appearance && (relief.is_none() || !focus_ring_enabled),
            |this| this.border_1().border_color(cx.theme().ring),
        )
        .when(appearance && is_invalid, |this| {
            this.border_color(cx.theme().danger)
        })
        .when(
            outline_visible && appearance && focus_ring_enabled,
            |this| this.focus_ring_style(window, cx),
        )
        .when_some(toggle_handler, |this, handler| this.on_click(handler))
        .when_some(press_handler, |this, handler| {
            this.on_mouse_down(MouseButton::Left, handler)
        })
        .on_prepaint(on_prepaint)
        .child(
            h_flex()
                .id("inner")
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(trigger_body),
                )
                .child(trailing),
        )
}

/// Renders the deferred anchored popup shell containing the searchable list and optional footer.
#[allow(clippy::too_many_arguments)]
fn render_popup_shell<D: SearchableListDelegate + 'static>(
    id: impl Into<ElementId>,
    list: &Entity<ListState<SearchableListAdapter<D>>>,
    popup_focus: &FocusHandle,
    menu_width: Length,
    search_placeholder: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    size: Size,
    menu_max_h: Length,
    behavior: ListBehavior,
    bounds: Bounds<Pixels>,
    drags_to_choose: bool,
    footer_height: Pixels,
    footer_el: Option<AnyElement>,
    dismiss_handler: Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>,
    cx: &mut App,
) -> AnyElement {
    crate::popover::dropdown_popup(
        id,
        bounds,
        v_flex()
            .occlude()
            .track_focus(popup_focus)
            // A press on something without a use for the focus, such as a text in the footer, leaves it
            // where it is.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .map(|this| match menu_width {
                Length::Auto => this.w(bounds.size.width),
                Length::Definite(w) => this.w(w),
            })
            .popover_style(cx)
            .child(
                List::new(list)
                    .behavior(behavior)
                    .selects_on_hover()
                    .dragged_from(drags_to_choose.then_some(bounds))
                    .popup_goes_on_for(footer_height)
                    .when_some(search_placeholder, |this, placeholder| {
                        this.search_placeholder(placeholder)
                    })
                    .when_some(accessibility_label, |this, label| {
                        this.accessibility_label(label)
                    })
                    .with_size(size)
                    .max_h(menu_max_h)
                    .paddings(Edges::all(POPUP_ITEM_INSET)),
            )
            .children(footer_el)
            .on_mouse_down_out(dismiss_handler),
        cx,
    )
    .into_any_element()
}

// MARK: Tests

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        App, AppContext as _, Bounds, Context, Entity, Modifiers, MouseButton, MouseDownEvent,
        Pixels, Point, Subscription, TestAppContext, Window, point, px, size,
    };

    use crate::{
        IndexPath,
        combobox::{Combobox, ComboboxEvent, ComboboxState},
        searchable_list::{
            SearchableListChange, SearchableListDelegate, SearchableListItem, SearchableListState,
            SearchableVec,
        },
    };

    struct TestComboboxEventCollector {
        event_count: Rc<Cell<usize>>,
        _subscription: Subscription,
    }

    impl TestComboboxEventCollector {
        fn new(
            state: &Entity<ComboboxState<SearchableVec<&'static str>>>,
            cx: &mut Context<Self>,
        ) -> Self {
            let event_count = Rc::new(Cell::new(0));
            let event_count_for_subscription = event_count.clone();
            let _subscription = cx.subscribe(
                state,
                move |_, _, _: &ComboboxEvent<SearchableVec<&'static str>>, _| {
                    event_count_for_subscription.set(event_count_for_subscription.get() + 1);
                },
            );

            Self {
                event_count,
                _subscription,
            }
        }
    }

    /// Chooses the option at `ix`, as a click on it does.
    fn choose<D: SearchableListDelegate>(
        state: &Entity<ComboboxState<D>>,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut App,
    ) where
        <D::Item as SearchableListItem>::Value: PartialEq + Clone,
    {
        let list = state.read(cx).state.list.clone();
        list.update(cx, |list, cx| {
            ComboboxState::choose(&state.downgrade(), list, ix, window, cx);
        });
    }

    #[gpui::test]
    fn test_combo_box_builder(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["Rust", "Go", "C++"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).searchable(true));

            let _cb = Combobox::new(&state)
                .placeholder("Select language")
                .search_placeholder("Search...")
                .menu_width(gpui::px(300.))
                .menu_max_h(gpui::rems(15.))
                .cleanable(true)
                .disabled(false)
                .appearance(true);
        });
    }

    #[gpui::test]
    fn test_combo_box_search_filters_items(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["Rust", "Go", "C++"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).searchable(true));

            let count_before = state
                .read(cx)
                .state
                .list
                .read(cx)
                .delegate()
                .delegate
                .items_count(0);
            assert_eq!(count_before, 3);

            state.update(cx, |s, cx| {
                s.state.list.update(cx, |list, cx| {
                    let _ = list
                        .delegate_mut()
                        .delegate
                        .perform_search("Rust", window, cx);
                });
            });

            let count_after = state
                .read(cx)
                .state
                .list
                .read(cx)
                .delegate()
                .delegate
                .items_count(0);
            assert_eq!(count_after, 1);
        });
    }

    #[gpui::test]
    fn test_combo_box_set_query_updates_text_and_filters_items(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["Rust", "Go", "C++"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).searchable(true));

            state.update(cx, |state, cx| state.set_query(" Rust ", window, cx));

            assert_eq!(state.read(cx).query(cx).as_ref(), " Rust ");
            assert_eq!(
                state
                    .read(cx)
                    .state
                    .list
                    .read(cx)
                    .delegate()
                    .delegate
                    .items_count(0),
                1,
            );
        });
    }

    #[gpui::test]
    fn test_multi_combo_box_builder(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| {
                ComboboxState::new(items, vec![IndexPath::new(0)], window, cx)
                    .multiple(true)
                    .searchable(true)
            });

            let _cb = Combobox::new(&state)
                .placeholder("Select frameworks")
                .search_placeholder("Search...")
                .menu_width(gpui::px(300.))
                .cleanable(true)
                .disabled(false);

            assert_eq!(state.read(cx).selected_values(), vec!["React"]);
        });
    }

    #[gpui::test]
    fn test_combo_box_set_selected_values_uses_current_delegate(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true));

            state.update(cx, |state, cx| {
                state.set_selected_values(&["Vue", "Missing"], window, cx);

                assert_eq!(state.selected_values(), vec!["Vue"]);
                assert_eq!(
                    state
                        .selection()
                        .iter()
                        .map(|(index, _)| *index)
                        .collect::<Vec<_>>(),
                    vec![IndexPath::new(1)],
                );
                assert_eq!(
                    state
                        .state
                        .list
                        .read(cx)
                        .delegate()
                        .selection_snapshot
                        .as_slice(),
                    state.selection(),
                );

                state.set_items(SearchableVec::new(vec!["Vue", "Rust", "Go"]), window, cx);
                state.set_selected_values(&["Go", "Vue"], window, cx);

                assert_eq!(state.selected_values(), vec!["Go", "Vue"]);
                assert_eq!(
                    state
                        .selection()
                        .iter()
                        .map(|(index, _)| *index)
                        .collect::<Vec<_>>(),
                    vec![IndexPath::new(2), IndexPath::new(0)],
                );
                assert_eq!(
                    state
                        .state
                        .list
                        .read(cx)
                        .delegate()
                        .selection_snapshot
                        .as_slice(),
                    state.selection(),
                );

                state.set_selected_values(&[], window, cx);

                assert!(state.selection().is_empty());
                assert!(
                    state
                        .state
                        .list
                        .read(cx)
                        .delegate()
                        .selection_snapshot
                        .is_empty()
                );
            });
        });
    }

    /// A value projected in from outside is not a position in the filtered view,
    /// so an active search must not decide which values can be selected.
    #[gpui::test]
    fn test_combo_box_set_selected_values_keeps_values_hidden_by_the_search(
        cx: &mut TestAppContext,
    ) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true));

            state.update(cx, |state, cx| {
                state.set_selected_values(&["React", "Vue"], window, cx);
                state.state.list.update(cx, |list, cx| {
                    list.set_query("Angular", window, cx);
                });

                state.set_selected_values(&["React", "Vue", "Angular"], window, cx);

                assert_eq!(
                    state.selected_values(),
                    vec!["React", "Vue", "Angular"],
                    "a value the search had hidden must survive being reapplied"
                );
                assert_eq!(
                    state
                        .selection()
                        .iter()
                        .map(|(index, _)| *index)
                        .collect::<Vec<_>>(),
                    vec![IndexPath::new(0), IndexPath::new(1), IndexPath::new(2)],
                    "clearing the query puts every selected item back in view"
                );
            });
        });
    }

    #[gpui::test]
    fn test_combo_box_set_selected_values_does_not_emit_events(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        let state = cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true))
        });
        let collector = cx.update(|_, cx| cx.new(|cx| TestComboboxEventCollector::new(&state, cx)));

        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.set_selected_values(&["React", "Vue"], window, cx);
            });
        });

        cx.update(|_, cx| {
            assert_eq!(collector.read(cx).event_count.get(), 0);
        });
    }

    #[gpui::test]
    fn test_combo_box_initial_selection_seeds_cursor(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| {
                ComboboxState::new(items, vec![IndexPath::new(1)], window, cx).multiple(true)
            });

            let state_ref = state.read(cx);
            assert_eq!(
                state_ref.state.list.read(cx).selected_index(),
                Some(IndexPath::new(1)),
                "initial selected_indices should seed ListState.selected_index, not just the snapshot",
            );
            assert_eq!(state_ref.selected_values(), vec!["Vue"]);
        });
    }

    #[gpui::test]
    fn test_multi_combo_box_toggle(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true));

            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(0), cx));
            assert_eq!(state.read(cx).selected_values(), &["React"]);

            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(1), cx));
            assert_eq!(state.read(cx).selected_values(), &["React", "Vue"]);

            state.update(cx, |s, cx| s.remove_selected_index(IndexPath::new(0), cx));
            assert_eq!(state.read(cx).selected_values(), &["Vue"]);
        });
    }

    #[gpui::test]
    fn test_multi_combo_box_search_selection_uses_value_identity(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true));

            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(0), cx));
            assert_eq!(state.read(cx).selected_values(), &["React"]);

            state.update(cx, |s, cx| {
                s.state.list.update(cx, |list, cx| {
                    let _ = list
                        .delegate_mut()
                        .delegate
                        .perform_search("Vue", window, cx);
                });
            });

            state.read_with(cx, |s, cx| {
                let selection = s.state.selection.clone();
                let list = s.state.list.read(cx);
                let delegate = &list.delegate().delegate;
                let ix = IndexPath::new(0);
                let item = delegate.item(ix).expect("filtered item exists");

                assert_eq!(item.value(), &"Vue");
                assert!(
                    !delegate.is_item_checked(ix, item, &selection, cx),
                    "filtered row 0 should not inherit React's checked state",
                );
            });

            choose(&state, IndexPath::new(0), window, cx);
            assert_eq!(state.read(cx).selected_values(), &["React", "Vue"]);
        });
    }

    #[gpui::test]
    fn test_multi_combo_box_search_deselects_by_value(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true));

            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(0), cx));

            state.update(cx, |s, cx| {
                s.state.list.update(cx, |list, cx| {
                    let _ = list
                        .delegate_mut()
                        .delegate
                        .perform_search("React", window, cx);
                });
            });

            choose(&state, IndexPath::new(0), window, cx);
            assert!(state.read(cx).selected_values().is_empty());
        });
    }

    #[gpui::test]
    fn test_searchable_list_default_change_uses_value_identity(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let mut delegate = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let mut selection = vec![(IndexPath::new(1), "Vue")];

            let _ = delegate.perform_search("Vue", window, cx);
            delegate.on_will_change(
                &mut selection,
                &[SearchableListChange::Deselect {
                    index: IndexPath::new(0),
                }],
            );
            assert!(selection.is_empty());

            delegate.on_will_change(
                &mut selection,
                &[SearchableListChange::Select {
                    index: IndexPath::new(0),
                }],
            );
            assert_eq!(selection, vec![(IndexPath::new(0), "Vue")]);
        });
    }

    #[gpui::test]
    fn test_multi_combo_box_clear(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            let state = cx.new(|cx| {
                ComboboxState::new(
                    items,
                    vec![IndexPath::new(0), IndexPath::new(1)],
                    window,
                    cx,
                )
                .multiple(true)
            });

            assert_eq!(state.read(cx).selected_values().len(), 2);
            state.update(cx, |s, cx| s.clear_selection(cx));
            assert!(state.read(cx).selected_values().is_empty());
        });
    }

    #[gpui::test]
    fn test_single_combo_box_mode(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["Rust", "Go", "C++"]);
            let state = cx.new(|cx| ComboboxState::new(items, vec![], window, cx));

            // Default mode is Single.
            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(0), cx));
            assert_eq!(state.read(cx).selected_values(), &["Rust"]);

            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(1), cx));
            assert_eq!(state.read(cx).selected_values(), &["Rust", "Go"]);
        });
    }

    // Delegate that vetoes all selections via on_will_change by ignoring the changes.
    struct VetoDelegate(SearchableVec<&'static str>);

    impl SearchableListDelegate for VetoDelegate {
        type Item = &'static str;

        fn items_count(&self, section: usize) -> usize {
            self.0.items_count(section)
        }

        fn item(&self, ix: IndexPath) -> Option<&&'static str> {
            self.0.item(ix)
        }

        fn position<V>(&self, value: &V) -> Option<IndexPath>
        where
            &'static str: SearchableListItem<Value = V>,
            V: PartialEq,
        {
            self.0.position(value)
        }

        fn on_will_change(
            &mut self,
            _selection: &mut Vec<(IndexPath, &'static str)>,
            _changes: &[SearchableListChange],
        ) {
            // Veto the change by leaving the selection alone.
        }
    }

    #[gpui::test]
    fn test_on_will_change_veto(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        cx.update(|window, cx| {
            let delegate = VetoDelegate(SearchableVec::new(vec!["Rust", "Go", "C++"]));
            let state = cx.new(|cx| ComboboxState::new(delegate, vec![], window, cx));

            // Pre-select an item directly so we can verify veto prevents changes.
            state.update(cx, |s, cx| s.add_selected_index(IndexPath::new(0), cx));
            assert_eq!(state.read(cx).selected_values(), &["Rust"]);

            choose(&state, IndexPath::new(1), window, cx);

            // Selection must remain unchanged because on_will_change left it unmodified.
            assert_eq!(state.read(cx).selected_values(), &["Rust"]);
        });
    }

    fn left_press(position: Point<Pixels>) -> MouseDownEvent {
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }
    }

    #[gpui::test]
    fn test_combo_box_dismiss_ignores_press_on_trigger(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let cx = cx.add_empty_window();
        let state = cx.update(|window, cx| {
            let items = SearchableVec::new(vec!["React", "Vue", "Angular"]);
            cx.new(|cx| ComboboxState::new(items, vec![], window, cx).multiple(true))
        });
        let collector = cx.update(|_, cx| cx.new(|cx| TestComboboxEventCollector::new(&state, cx)));

        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.state.bounds = Bounds {
                    origin: point(px(10.), px(10.)),
                    size: size(px(200.), px(32.)),
                };
                state.set_open(true, cx);
                state.on_press_outside(&left_press(point(px(20.), px(20.))), window, cx);
            });
        });

        cx.update(|_, cx| {
            assert!(
                state.read(cx).state.open,
                "a press on the trigger must reach nested controls, so the menu stays open \
                 and `toggle_menu` closes it on release instead",
            );
            assert_eq!(collector.read(cx).event_count.get(), 0);
        });

        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.on_press_outside(&left_press(point(px(20.), px(200.))), window, cx);
            });
        });

        cx.update(|_, cx| {
            assert!(!state.read(cx).state.open);
            assert_eq!(
                collector.read(cx).event_count.get(),
                1,
                "dismissing from outside the trigger emits Confirm",
            );
        });
    }

    // Keep the test module's `SearchableListState` import in use.
    #[allow(unused)]
    fn _uses_state<D: SearchableListDelegate + 'static>(_: &SearchableListState<D>)
    where
        <D::Item as SearchableListItem>::Value: PartialEq + Clone,
    {
    }
}
