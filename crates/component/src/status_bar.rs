use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, StyleRefinement, Styled, Window,
    prelude::FluentBuilder as _,
};
use smallvec::SmallVec;

use crate::{ActiveTheme, StyledExt, h_flex};

/// A horizontal status bar, usually placed at the bottom of a window or pane.
///
/// The bar has `left`, `center`, and `right` regions. Like Windows
/// `StatusStrip`, WPF `StatusBar`, and macOS `NSStatusBar`, it can align items
/// at either end of a row.
///
/// Each region accepts any [`IntoElement`]. Pass a plain string for a
/// non-interactive label or supply an [`Icon`](crate::Icon), a ghost `Button`,
/// a vertical `Separator`, or a custom layout.
///
/// `left` and `right` pin items to the ends of the row. `child` and `children`
/// add items to the center region. Its alignment depends on the pinned items:
///
/// - With both ends pinned, the items are centered.
/// - With only `left` pinned, the items align to the end.
/// - With only `right` pinned or neither end pinned, the items align to the
///   start as in a plain container.
///
/// ```
/// # mod sitka_gpui { pub extern crate gpui_component as component; }
/// use sitka_gpui::component::status_bar::StatusBar;
///
/// let _ = StatusBar::new().left("Ln 1, Col 1").right("UTF-8");
/// ```
#[derive(IntoElement)]
pub struct StatusBar {
    style: StyleRefinement,
    left: SmallVec<[AnyElement; 1]>,
    right: SmallVec<[AnyElement; 1]>,
    children: SmallVec<[AnyElement; 1]>,
}

impl StatusBar {
    /// Create a new, empty [`StatusBar`].
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            left: SmallVec::new(),
            right: SmallVec::new(),
            children: SmallVec::new(),
        }
    }

    /// Append an element to the left region. Call multiple times to add more.
    pub fn left(mut self, child: impl IntoElement) -> Self {
        self.left.push(child.into_any_element());
        self
    }

    /// Append an element to the right region. Call multiple times to add more.
    pub fn right(mut self, child: impl IntoElement) -> Self {
        self.right.push(child.into_any_element());
        self
    }
}

/// `child` / `children` add to the center region, so a `StatusBar` without
/// `left`/`right` items behaves like a plain container.
impl ParentElement for StatusBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for StatusBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // Center the middle region when both ends are pinned. If only the left
        // end is pinned, align the region to the end. Otherwise align it to the
        // start so a bar of ordinary children behaves like a container.
        let has_left = !self.left.is_empty();
        let has_right = !self.right.is_empty();
        let region = || h_flex().overflow_hidden().items_center().gap_2();

        h_flex()
            .items_center()
            .gap_2()
            .py_1()
            .px_2()
            .border_t_1()
            .border_color(cx.theme().status_bar_border)
            .bg(cx.theme().tokens.status_bar)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .refine_style(&self.style)
            .when(has_left, |this| this.child(region().children(self.left)))
            .child(
                region()
                    .flex_1()
                    .when(has_left && has_right, |this| this.justify_center())
                    .when(has_left && !has_right, |this| this.justify_end())
                    .children(self.children),
            )
            .when(has_right, |this| this.child(region().children(self.right)))
    }
}
