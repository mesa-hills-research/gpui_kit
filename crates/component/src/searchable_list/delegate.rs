use gpui::{AnyElement, App, IntoElement, SharedString, Task, Window};

use gpui_base::text_matches;

use crate::IndexPath;

use super::change::SearchableListChange;

/// An item in a searchable list (`Select` or `Combobox`).
pub trait SearchableListItem: Clone {
    type Value: Clone + PartialEq;

    /// Returns the short label shown by default in the dropdown row and
    /// trigger.
    ///
    /// Assistive technology announces this label as the committed value. It
    /// must make sense on its own even if [`Self::display_title`] renders more
    /// than text.
    fn title(&self) -> SharedString;

    /// Overrides the trigger display (for example, "Country (US)" instead of "United States").
    ///
    /// Returns `None` to fall back to `title()`.
    ///
    /// This only changes the display. The accessible value still comes from
    /// [`Self::title`]. If the two differ, include the information a listener
    /// needs in `title()`.
    fn display_title(&self) -> Option<AnyElement> {
        None
    }

    /// Render this item's row content inside the dropdown.
    ///
    /// Override to add icons, avatars, secondary text, etc.
    /// The default renders `title()`.
    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.title()
    }

    /// The value that identifies this item.
    fn value(&self) -> &Self::Value;

    /// Whether this item matches the search query.
    ///
    /// By default the query has to be in `title()`, in any case and with or without accents. Use
    /// [`text_matches`](gpui_base::text_matches) to search other texts the same way.
    fn matches(&self, query: &str) -> bool {
        text_matches(&self.title(), query)
    }

    /// Whether this item should be shown as non-interactive (grayed-out, unclickable).
    fn disabled(&self) -> bool {
        false
    }
}

/// Provides data and search behaviour to a searchable list component.
pub trait SearchableListDelegate: Sized + 'static {
    type Item: SearchableListItem;

    /// Number of sections (groups) in the list.  Defaults to 1.
    fn sections_count(&self, _: &App) -> usize {
        1
    }

    /// Optional header element for the given section index.
    ///
    /// Deprecated. Override [`render_section_header`] instead for access to `Window` and `App`.
    #[deprecated]
    fn section(&self, _section: usize) -> Option<AnyElement> {
        None
    }

    /// Number of items in the given section.
    fn items_count(&self, section: usize) -> usize;

    /// Return a reference to the item at the given index path.
    fn item(&self, ix: IndexPath) -> Option<&Self::Item>;

    /// Find the index path of the item whose value equals `value`.
    fn position<V>(&self, _value: &V) -> Option<IndexPath>
    where
        Self::Item: SearchableListItem<Value = V>,
        V: PartialEq;

    /// Called when the search query changes.
    ///
    /// Implementations should filter or fetch items and may return an async `Task`.
    /// The `App` context allows spawning background work.
    fn perform_search(&mut self, _query: &str, _window: &mut Window, _cx: &mut App) -> Task<()> {
        Task::ready(())
    }

    // MARK: Rendering hooks

    /// Override the row content for the item at `ix`.
    ///
    /// Return `Some(element)` to render the element as is, without the default
    /// `SearchableListItemElement` layout or its trailing check icon. Return `None` for the
    /// standard rendering.
    ///
    /// `checked` is `true` if `is_item_checked` reports the item as selected. Use it to draw a
    /// custom selection indicator.
    ///
    /// Replaces the `item_renderer` closure that was previously set on `SearchableListAdapter`.
    fn render_item(
        &self,
        _ix: IndexPath,
        _item: &Self::Item,
        _checked: bool,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    /// Render the header element for the given section (full render access).
    ///
    /// Return `Some(element)` to render the header without the default div's padding and muted
    /// colour. Return `None` to keep the existing appearance. The adapter then wraps the result of
    /// the deprecated `section()` in the standard div.
    fn render_section_header(
        &self,
        _section: usize,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    // MARK: Item state hooks

    /// Returns whether the item at `ix` is interactive.
    ///
    /// Defaults to `!item.disabled()`.
    fn is_item_enabled(&self, _ix: IndexPath, item: &Self::Item, _cx: &App) -> bool {
        !item.disabled()
    }

    /// Returns whether the item at `ix` should show a checkmark.
    ///
    /// `current_selection` is the slice of currently selected `(IndexPath, Item)` pairs.
    ///
    /// By default, checks whether `current_selection` contains the item's
    /// value.
    fn is_item_checked(
        &self,
        _ix: IndexPath,
        item: &Self::Item,
        current_selection: &[(IndexPath, Self::Item)],
        _cx: &App,
    ) -> bool {
        current_selection
            .iter()
            .any(|(_, selected_item)| selected_item.value() == item.value())
    }

    // MARK: Lifecycle / selection hooks

    /// Runs before the list commits a selection change requested by the user.
    ///
    /// Edit `selection` to add, remove, or reorder items. Leave it unchanged to veto the selection
    /// change.
    ///
    /// `changes` lists the individual changes proposed by the selection mode. Single selection
    /// deselects all items before selecting one. Multiple selection toggles the clicked item. The
    /// default implementation applies every change in order, but a delegate can ignore any of them.
    ///
    /// This hook runs synchronously while the item handler holds a mutable borrow of the list
    /// entity. Neither this hook nor `on_confirm` receives `cx`. For side effects that need `cx`,
    /// subscribe to `SelectEvent::Confirm` or `ComboboxEvent::Confirm`.
    fn on_will_change(
        &mut self,
        selection: &mut Vec<(IndexPath, Self::Item)>,
        changes: &[SearchableListChange],
    ) {
        for change in changes {
            match change {
                SearchableListChange::Select { index } => {
                    let Some(item) = self.item(*index) else {
                        continue;
                    };

                    if !selection
                        .iter()
                        .any(|(_, selected_item)| selected_item.value() == item.value())
                    {
                        selection.push((*index, item.clone()));
                    }
                }
                SearchableListChange::Deselect { index } => {
                    if let Some(item) = self.item(*index) {
                        let has_value = selection
                            .iter()
                            .any(|(_, selected_item)| selected_item.value() == item.value());

                        if has_value {
                            selection
                                .retain(|(_, selected_item)| selected_item.value() != item.value());
                            continue;
                        }
                    }

                    selection.retain(|(selected_ix, _)| selected_ix != index);
                }
            }
        }
    }

    /// Runs after `Select` commits a selection or a single-select `Combobox` closes on a changed
    /// selection. `final_selection` contains the items selected after the last committed change.
    /// Closing with Escape does not call this hook.
    fn on_confirm(&mut self, _final_selection: &[(IndexPath, Self::Item)]) {}
}
