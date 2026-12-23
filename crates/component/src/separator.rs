use crate::{ActiveTheme, AxisExt as _, StyledExt};
use gpui::{
    App, Axis, Div, Hsla, IntoElement, ParentElement, PathBuilder, RenderOnce, SharedString,
    StyleRefinement, Styled, Window, canvas, div, point, prelude::FluentBuilder as _, px,
};

/// The style of the separator line.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum SeparatorStyle {
    #[default]
    Solid,
    Dashed,
}

/// A separator that can be either vertical or horizontal.
#[derive(IntoElement)]
pub struct Separator {
    base: Div,
    style: StyleRefinement,
    label: Option<SharedString>,
    axis: Axis,
    color: Option<Hsla>,
    line_style: SeparatorStyle,
}

impl Separator {
    /// Creates a vertical separator.
    pub fn vertical() -> Self {
        Self {
            base: div().h_full(),
            axis: Axis::Vertical,
            label: None,
            color: None,
            style: StyleRefinement::default(),
            line_style: SeparatorStyle::Solid,
        }
    }

    /// Creates a horizontal separator.
    pub fn horizontal() -> Self {
        Self {
            base: div(),
            axis: Axis::Horizontal,
            label: None,
            color: None,
            style: StyleRefinement::default(),
            line_style: SeparatorStyle::Solid,
        }
    }

    /// Creates a vertical dashed separator.
    pub fn vertical_dashed() -> Self {
        Self::vertical().dashed()
    }

    /// Creates a horizontal dashed separator.
    pub fn horizontal_dashed() -> Self {
        Self::horizontal().dashed()
    }

    /// Sets the label for the separator.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets the color for the separator line.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Sets the style of the separator to dashed.
    pub fn dashed(mut self) -> Self {
        self.line_style = SeparatorStyle::Dashed;
        self
    }

    /// Draws the line in `space`, which is 1 px thick.
    fn draw_line(space: Div, axis: Axis, style: SeparatorStyle, color: Hsla) -> Div {
        if style == SeparatorStyle::Solid {
            return space.bg(color);
        }
        space.child(
            canvas(
                move |_, _, _| {},
                move |bounds, _, window, _| {
                    let mut builder = PathBuilder::stroke(px(1.)).dash_array(&[px(4.), px(2.)]);
                    let (start, end) = match axis {
                        Axis::Horizontal => {
                            let x = bounds.origin.x;
                            let y = bounds.origin.y + px(0.5);
                            (point(x, y), point(x + bounds.size.width, y))
                        }
                        Axis::Vertical => {
                            let x = bounds.origin.x + px(0.5);
                            let y = bounds.origin.y;
                            (point(x, y), point(x, y + bounds.size.height))
                        }
                    };
                    builder.move_to(start);
                    builder.line_to(end);
                    if let Ok(line) = builder.build() {
                        window.paint_path(line, color);
                    }
                },
            )
            .size_full(),
        )
    }
}

impl Styled for Separator {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Separator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or(cx.theme().border);
        let axis = self.axis;
        let line = |space: Div| {
            let space = match axis {
                Axis::Vertical => space.w(px(1.)),
                Axis::Horizontal => space.h(px(1.)),
            };
            Self::draw_line(space, axis, self.line_style, color)
        };
        let base = self
            .base
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .when(axis.is_vertical(), |this| this.flex_col())
            .refine_style(&self.style);

        let Some(label) = self.label else {
            // It takes no space of its own, so what's around it decides.
            return base.child(line(match axis {
                Axis::Vertical => div().absolute().h_full(),
                Axis::Horizontal => div().absolute().w_full(),
            }));
        };
        // A piece of line at each side leaves the label on any surface as it is.
        let piece = || {
            line(match axis {
                Axis::Vertical => div().flex_1().min_h_2(),
                Axis::Horizontal => div().flex_1().min_w_2(),
            })
        };
        base.child(piece())
            .child(
                div()
                    .min_w_0()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(piece())
    }
}
