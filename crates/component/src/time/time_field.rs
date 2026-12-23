use std::sync::Arc;

use gpui::{
    App, ElementId, Entity, Focusable as _, FontFeatures, IntoElement, ParentElement as _,
    RenderOnce, SharedString, StyleRefinement, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::{
    ActiveTheme as _, Disableable, Sizable, Size, StyleSized as _, StyledExt as _,
    field_context::field, input::input_style, nested_radius, validity::is_invalid,
};

use gpui_base::TimeField as BaseTimeField;
pub use gpui_base::{HourCycle, TimeFieldEvent, TimeFieldState, TimePrecision, TimeSegment};

/// Digits of equal width (OpenType `tnum`), so a value that changes while it
/// is edited keeps its width instead of shifting with each digit.
pub(crate) fn tabular_figures() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// Both period labels stacked in one grid cell, the inactive one transparent,
/// so the segment is as wide as the wider label whichever is shown.
fn period_label(pm: bool) -> impl IntoElement {
    let label = |text: &'static str, active: bool| {
        div()
            .col_start(1)
            .row_start(1)
            .when(!active, |this| this.text_color(gpui::transparent_black()))
            .child(text)
    };
    div()
        .grid()
        .grid_cols(1)
        .child(label("AM", !pm))
        .child(label("PM", pm))
}

/// A segmented time editor, e.g. `09:30`, `09:30:15`, or `09:30 PM`.
///
/// [`TimeFieldState`] holds the value. See that type for the keyboard
/// controls.
#[derive(IntoElement)]
pub struct TimeField {
    id: ElementId,
    state: Entity<TimeFieldState>,
    size: Size,
    style: StyleRefinement,
    disabled: bool,
    invalid: Option<bool>,
    accessibility_label: Option<SharedString>,
}

impl TimeField {
    pub fn new(state: &Entity<TimeFieldState>) -> Self {
        Self {
            id: ("time-field", state.entity_id()).into(),
            state: state.clone(),
            size: Size::default(),
            style: StyleRefinement::default(),
            disabled: false,
            invalid: None,
            accessibility_label: None,
        }
    }

    pub(crate) fn with_id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// Display the caller's validation result. This does not reject edits. By
    /// default a [`Field`](crate::form::Field) with an error around it decides.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = Some(invalid);
        self
    }

    /// Sets the name a screen reader announces. The label of a
    /// [`Field`](crate::form::Field) around it is the default.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
}

impl Sizable for TimeField {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Disableable for TimeField {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl Styled for TimeField {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for TimeField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.read(cx).focus_handle(cx).is_focused(window);
        let (bg, fg) = input_style(self.disabled, cx);
        // Inside the field's padding and border.
        let segment_radius = nested_radius(cx.theme().radius, gpui::px(5.));
        let field = field();
        let shows_invalid = is_invalid(self.invalid);

        div()
            .flex()
            .items_center()
            .flex_none()
            .font_features(tabular_figures())
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(cx.theme().input)
            .rounded(cx.theme().radius)
            .input_text_size(self.size)
            .input_h(self.size)
            .px_1()
            .when(self.disabled, |this| this.opacity(0.5))
            .when(focused && !self.disabled, |this| {
                this.border_color(cx.theme().ring)
            })
            .when(shows_invalid, |this| this.border_color(cx.theme().danger))
            .child(
                BaseTimeField::new(self.id, &self.state)
                    .disabled(self.disabled)
                    .when_some(self.accessibility_label.or(field.label), |this, label| {
                        this.accessibility_label(label)
                    })
                    .when_some(field.description, |this, description| {
                        this.accessibility_description(description)
                    })
                    .aria_required(field.is_required)
                    .flex()
                    .h_full()
                    .items_center()
                    .render_segment(move |segment, state, _, cx| {
                        segment
                            .px_0p5()
                            .when(state.segment() == TimeSegment::Period, |this| {
                                this.ml_1()
                                    .clear_children()
                                    .child(period_label(state.value() == 1))
                            })
                            .rounded(segment_radius)
                            .when(state.is_selected(), |this| this.bg(cx.theme().selection))
                            .into_any_element()
                    }),
            )
            .refine_style(&self.style)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{AppContext as _, px};

    use super::*;

    #[gpui::test]
    fn test_time_field_builder(cx: &mut gpui::TestAppContext) {
        let window = cx.add_empty_window();
        let state = window.update(|window, cx| {
            cx.new(|cx| {
                TimeFieldState::new(window, cx)
                    .precision(TimePrecision::Second)
                    .hour_cycle(HourCycle::H12)
            })
        });
        let field = TimeField::new(&state)
            .with_id("start")
            .large()
            .disabled(true)
            .invalid(true)
            .w(px(120.));

        assert_eq!(field.id, "start".into());
        assert_eq!(field.size, Size::Large);
        assert!(field.disabled);
        assert_eq!(field.invalid, Some(true));
    }
}
