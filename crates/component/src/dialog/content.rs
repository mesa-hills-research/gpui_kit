use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, StyleRefinement, Styled, Window,
};

use crate::{
    ActiveTheme as _, StyledExt as _,
    frame::{corners_of_part, fills_frame, frame_corners},
    v_flex,
};

/// Content container for a dialog.
#[derive(IntoElement)]
pub struct DialogContent {
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DialogContent {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl ParentElement for DialogContent {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for DialogContent {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for DialogContent {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let frame = frame_corners();
        let last = self.children.len().saturating_sub(1);
        let children = self.children.into_iter().enumerate();
        v_flex()
            .w_full()
            .flex_1()
            .rounded(cx.theme().radius_lg)
            .refine_style(&self.style)
            .children(
                children.map(|(ix, child)| {
                    fills_frame(child, corners_of_part(frame, ix == 0, ix == last))
                }),
            )
    }
}
