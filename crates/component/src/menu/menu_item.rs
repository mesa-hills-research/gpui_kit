use crate::{ActiveTheme, Disableable, StyledExt, h_flex};
use gpui::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, prelude::FluentBuilder as _,
};
use gpui_base::TestSupportExt as _;
use smallvec::SmallVec;

#[derive(IntoElement)]
pub(crate) struct MenuItemElement {
    id: ElementId,
    aria_label: Option<SharedString>,
    role: Option<Role>,
    checked: Option<bool>,
    /// The place among the items, from 1, and how many there are.
    place: Option<(usize, usize)>,
    expanded: Option<bool>,
    /// The highlighted item of the menu that has the focus.
    is_active: bool,
    style: StyleRefinement,
    disabled: bool,
    selected: bool,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    children: SmallVec<[AnyElement; 2]>,
}

impl MenuItemElement {
    /// Create a new MenuItem with the given ID.
    pub(crate) fn new(id: impl Into<ElementId>) -> Self {
        let id: ElementId = id.into();
        Self {
            id: id.clone(),
            aria_label: None,
            role: Some(Role::MenuItem),
            checked: None,
            place: None,
            expanded: None,
            is_active: false,
            style: StyleRefinement::default(),
            disabled: false,
            selected: false,
            on_click: None,
            children: SmallVec::new(),
        }
    }

    /// Set ListItem as the selected item style.
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Set the accessible label for the menu item.
    pub(crate) fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// `None` leaves the item out for screen readers.
    pub(crate) fn role(mut self, role: Option<Role>) -> Self {
        self.role = role;
        self
    }

    /// `None` for an item that isn't one of a choice.
    pub(crate) fn checked(mut self, checked: Option<bool>) -> Self {
        self.checked = checked;
        self
    }

    pub(crate) fn place(mut self, place: Option<(usize, usize)>) -> Self {
        self.place = place;
        self
    }

    /// Whether the item's submenu is open.
    pub(crate) fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Has screen readers announce the item, though the focus is on its menu.
    pub(crate) fn active(mut self, is_active: bool) -> Self {
        self.is_active = is_active;
        self
    }

    /// Set the disabled state of the MenuItem.
    pub(crate) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set a handler for when the MenuItem is clicked.
    pub(crate) fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Disableable for MenuItemElement {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for MenuItemElement {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuItemElement {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuItemElement {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .id(self.id)
            .test_support()
            .when_some(self.role, |this, role| this.role(role))
            .when_some(self.aria_label, |this, label| {
                // The text of a label is its value.
                if self.role == Some(Role::Label) {
                    this.aria_value(label)
                } else {
                    this.aria_label(label)
                }
            })
            .when_some(self.checked, |this, checked| {
                this.role(Role::MenuItemCheckBox)
                    .aria_toggled(checked.into())
            })
            .when_some(self.place, |this, (position, count)| {
                this.aria_position_in_set(position).aria_size_of_set(count)
            })
            .when_some(self.expanded, |this, expanded| this.aria_expanded(expanded))
            .when(self.is_active, |this| this.aria_active_descendant())
            // A menu that scrolls would shrink its rows to fit otherwise.
            .flex_shrink_0()
            .gap_x_1()
            .py_1()
            .px_2()
            .text_base()
            .text_color(cx.theme().foreground)
            .relative()
            .items_center()
            .justify_between()
            .refine_style(&self.style)
            .when(!self.disabled, |this| {
                // The item under the pointer isn't always the highlighted one, so
                // it has no hover style.
                this.when(self.selected, |this| {
                    this.bg(cx.theme().tokens.accent)
                        .text_color(cx.theme().accent_foreground)
                })
                .when_some(self.on_click, |this, on_click| {
                    this.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(on_click)
                })
            })
            .when(self.disabled, |this| {
                this.text_color(cx.theme().muted_foreground)
            })
            .children(self.children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn aria_label_sets_accessible_name(_cx: &mut gpui::TestAppContext) {
        let item = MenuItemElement::new("open").aria_label("Open");

        assert_eq!(item.aria_label, Some("Open".into()));
    }
}
