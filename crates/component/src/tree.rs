use std::rc::Rc;

use gpui::{
    App, Context, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, StyleRefinement, Styled, Window, div,
};

use crate::{
    Selectable as _, StyledExt,
    list::{ListItem, RowHover},
    menu::{ContextMenuExt as _, PopupMenu},
    scroll::ScrollableElement,
};

use gpui_base::EdgeScrolling;
use gpui_base::behavior::{ContextRows, EdgeScroll, PointerSlack, Setting, TypeAhead};
pub use gpui_base::{TreeEntry, TreeEvent, TreeItem, TreeState};

/// Create a [`Tree`].
pub fn tree<R>(state: &Entity<TreeState>, render_item: R) -> Tree
where
    R: Fn(usize, &TreeEntry, bool, &mut Window, &mut App) -> ListItem + 'static,
{
    Tree::new(state, render_item)
}

type RenderItem = dyn Fn(usize, &TreeEntry, bool, &mut Window, &mut App) -> ListItem;
type ContextMenuBuilder =
    dyn Fn(usize, &TreeEntry, PopupMenu, &mut Window, &mut Context<TreeState>) -> PopupMenu;

/// A styled tree view that preserves the legacy `gpui-component` API while
/// delegating tree behavior and interaction state to `gpui-base`.
#[derive(IntoElement)]
pub struct Tree {
    id: ElementId,
    state: Entity<TreeState>,
    style: StyleRefinement,
    render_item: Rc<RenderItem>,
    context_menu_builder: Option<Rc<ContextMenuBuilder>>,
    context_rows: Setting<ContextRows>,
    pointer_slack: Setting<PointerSlack>,
    type_ahead: Setting<TypeAhead>,
    edge_scrolling: EdgeScrolling,
}

impl Tree {
    pub fn new<R>(state: &Entity<TreeState>, render_item: R) -> Self
    where
        R: Fn(usize, &TreeEntry, bool, &mut Window, &mut App) -> ListItem + 'static,
    {
        Self {
            id: ElementId::Name(format!("tree-{}", state.entity_id()).into()),
            state: state.clone(),
            style: StyleRefinement::default(),
            render_item: Rc::new(render_item),
            context_menu_builder: None,
            context_rows: Setting::Inherit,
            pointer_slack: Setting::Inherit,
            type_ahead: Setting::Inherit,
            edge_scrolling: EdgeScrolling::default(),
        }
    }

    /// Sets whether letters find an entry by its label. See [`gpui_base::Tree::type_ahead`].
    pub fn type_ahead(mut self, type_ahead: impl Into<Setting<TypeAhead>>) -> Self {
        self.type_ahead = type_ahead.into();
        self
    }

    /// Sets how far the pointer has to move after a key before the entry under it shows that it's
    /// there. See [`gpui_base::Tree::pointer_slack`].
    pub fn pointer_slack(mut self, pointer_slack: impl Into<Setting<PointerSlack>>) -> Self {
        self.pointer_slack = pointer_slack.into();
        self
    }

    /// Sets how many entries stay in sight on either side of the selected one when a key moves the
    /// selection. See [`gpui_base::Tree::context_rows`].
    pub fn context_rows(mut self, context_rows: impl Into<Setting<ContextRows>>) -> Self {
        self.context_rows = context_rows.into();
        self
    }

    /// Sets how the tree scrolls while something is dragged near its top or bottom. See
    /// [`gpui_base::Tree::edge_scroll`].
    pub fn edge_scroll(mut self, edge_scroll: impl Into<Setting<EdgeScroll>>) -> Self {
        self.edge_scrolling.setting = edge_scroll.into();
        self
    }

    /// Scrolls the tree for drags of a `T` too, wherever they began.
    pub fn edge_scroll_for<T: 'static>(mut self) -> Self {
        self.edge_scrolling.add::<T>();
        self
    }

    /// Add a context menu to the tree.
    pub fn context_menu<F>(mut self, f: F) -> Self
    where
        F: Fn(usize, &TreeEntry, PopupMenu, &mut Window, &mut Context<TreeState>) -> PopupMenu
            + 'static,
    {
        self.context_menu_builder = Some(Rc::new(f));
        self
    }
}

impl Styled for Tree {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Tree {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.clone();
        let render_item = self.render_item;
        let context_menu_builder = self.context_menu_builder;
        let scroll_handle = self.state.read(cx).scroll_handle().clone();

        div()
            .id(self.id)
            .size_full()
            .child(
                gpui_base::Tree::new(&self.state)
                    .context_rows(self.context_rows)
                    .pointer_slack(self.pointer_slack)
                    .type_ahead(self.type_ahead)
                    .edge_scrolling(self.edge_scrolling)
                    .item(move |ix, entry, entry_state, window, cx| {
                        // Capture just the ID. Cloning the entry would copy its
                        // whole subtree for every visible row on every frame.
                        let id = entry.item().id.clone();
                        let context_menu_builder = context_menu_builder.clone();
                        let context_menu_state = state.clone();
                        let item = render_item(ix, entry, entry_state.is_selected(), window, cx)
                            .disabled(entry.is_disabled())
                            .selected(entry_state.is_selected())
                            .secondary_selected(entry_state.is_right_clicked());

                        let hover = if entry_state.waits_for_pointer() {
                            RowHover::Off
                        } else {
                            RowHover::Auto
                        };

                        div()
                            .child(hover.around(item))
                            .context_menu(move |menu, window, cx| {
                                let Some(build) = context_menu_builder.as_ref() else {
                                    return menu;
                                };
                                context_menu_state.update(cx, |state, cx| {
                                    let Some(entry) = state
                                        .entry(ix)
                                        .filter(|entry| entry.item().id == id)
                                        .filter(|entry| !entry.is_disabled())
                                        .cloned()
                                    else {
                                        return menu;
                                    };
                                    build(ix, &entry, menu, window, cx)
                                })
                            })
                            .into_any_element()
                    })
                    .list_style(StyleRefinement::default().flex_grow_1().size_full())
                    .relative()
                    .size_full(),
            )
            .refine_style(&self.style)
            .vertical_scrollbar(&scroll_handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_tree_types_are_base_types() {
        fn accepts_base(_: gpui_base::TreeItem) {}
        accepts_base(TreeItem::new("id", "Label"));
    }
}
