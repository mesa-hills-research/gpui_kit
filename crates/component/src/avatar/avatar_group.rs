use gpui::{
    Div, ElementId, InteractiveElement, Interactivity, IntoElement, ParentElement as _, RenderOnce,
    Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled, div,
    prelude::FluentBuilder as _,
};
use rust_i18n::t;

use crate::{
    ActiveTheme, Sizable, Size, StyledExt as _,
    avatar::{Avatar, avatar_size},
};

/// A compact group of avatars.
#[derive(IntoElement)]
pub struct AvatarGroup {
    base: Div,
    style: StyleRefinement,
    avatars: Vec<Avatar>,
    size: Size,
    limit: usize,
    ellipsis: bool,
    accessibility_label: Option<SharedString>,
}

impl AvatarGroup {
    /// Create a new AvatarGroup.
    pub fn new() -> Self {
        Self {
            base: div(),
            style: StyleRefinement::default(),
            avatars: Vec::new(),
            size: Size::default(),
            limit: 3,
            ellipsis: false,
            accessibility_label: None,
        }
    }

    /// Set a stable ID, with which assistive technology finds the avatars by their names.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.base.interactivity().element_id = Some(id.into());
        self
    }

    /// Set the name that assistive technology reads for the group. It takes effect only on a group
    /// with an ID.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Add a child avatar to the group.
    pub fn child(mut self, avatar: Avatar) -> Self {
        self.avatars.push(avatar);
        self
    }

    /// Add multiple child avatars to the group.
    pub fn children(mut self, avatars: impl IntoIterator<Item = Avatar>) -> Self {
        self.avatars.extend(avatars);
        self
    }

    /// Set the maximum number of avatars to show before the optional "more"
    /// avatar.
    pub fn limit(mut self, limit: usize) -> Self {
        self.limit = limit;
        self
    }

    /// Show an ellipsis when the number of avatars exceeds the limit. Hidden by
    /// default.
    pub fn ellipsis(mut self) -> Self {
        self.ellipsis = true;
        self
    }
}

impl Sizable for AvatarGroup {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Styled for AvatarGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl InteractiveElement for AvatarGroup {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl RenderOnce for AvatarGroup {
    fn render(mut self, _: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let item_ml = -avatar_size(self.size) * 0.3;
        let hidden = self.avatars.len().saturating_sub(self.limit);
        let id = self.base.interactivity().element_id.clone();
        let has_id = id.is_some();
        let size = self.size;

        let group = self
            .base
            .h_flex()
            .flex_row_reverse()
            .refine_style(&self.style)
            .when(self.ellipsis && hidden > 0, |this| {
                this.child(
                    Avatar::more(t!("AvatarGroup.more", count = hidden))
                        .when(has_id, |this| this.id("more"))
                        .text_color(cx.theme().muted_foreground)
                        .with_size(size)
                        .ml_1(),
                )
            })
            .children(
                self.avatars
                    .into_iter()
                    .take(self.limit)
                    .enumerate()
                    .rev()
                    .map(|(ix, item)| {
                        item.with_size(size)
                            .when(has_id, |this| this.or_id(ix))
                            .when(ix > 0, |this| {
                                // It keeps its width, but it has to be one that can shrink. Taffy counts
                                // the negative margin of any other several times, and a group in a row
                                // would have no width.
                                this.ml(item_ml).flex_shrink(1.).min_w(avatar_size(size))
                            })
                    }),
            );
        match id {
            Some(id) => group
                .id(id)
                .role(Role::Group)
                .when_some(self.accessibility_label, |this, label| {
                    this.aria_label(label)
                })
                .a11y_synthetic_children(|builder| {
                    // The first avatar is drawn last to be on top, and it's read first.
                    let mut avatars = builder.parent_node().children().to_vec();
                    avatars.reverse();
                    builder.parent_node().set_children(avatars);
                })
                .into_any_element(),
            None => group.into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn test_avatar_group_builder(_cx: &mut gpui::TestAppContext) {
        let group = AvatarGroup::new()
            .child(Avatar::new().name("Alice"))
            .child(Avatar::new().name("Bob"))
            .child(Avatar::new().name("Charlie"))
            .child(Avatar::new().name("David"))
            .large()
            .limit(3)
            .ellipsis();

        assert_eq!(group.avatars.len(), 4);
        assert_eq!(group.size, Size::Large);
        assert_eq!(group.limit, 3);
        assert!(group.ellipsis);
    }

    #[gpui::test]
    fn a_group_in_a_row_is_as_wide_as_its_avatars(cx: &mut gpui::TestAppContext) {
        struct Row;
        impl gpui::Render for Row {
            fn render(
                &mut self,
                _: &mut gpui::Window,
                _: &mut gpui::Context<Self>,
            ) -> impl IntoElement {
                let group = AvatarGroup::new()
                    .children(["Ada", "Bo", "Cy"].map(|name| Avatar::new().name(name)))
                    .debug_selector(|| "group".into());
                div()
                    .flex()
                    .child(group)
                    .child(div().size(gpui::px(10.)).debug_selector(|| "beside".into()))
            }
        }

        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|_, _| Row);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // Each avatar is 48 px wide, and 30% of it lies on the one before.
        let width = 48. + 2. * 0.7 * 48.;
        let group = cx.debug_bounds("group").unwrap();
        assert!((group.size.width.as_f32() - width).abs() < 1., "{group:?}");
        let beside = cx.debug_bounds("beside").unwrap();
        assert!((beside.left().as_f32() - width).abs() < 1., "{beside:?}");
    }
}
