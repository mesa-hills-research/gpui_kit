//! What a [`Field`](crate::form::Field) says about the control in it.

use std::cell::RefCell;

use gpui::{IntoElement, SharedString, StatefulInteractiveElement, prelude::FluentBuilder as _};

use crate::scoped::scoped;

/// What a field says about its control. Outside of a field, nothing.
#[derive(Clone, Default)]
pub(crate) struct FieldContext {
    /// The text of the label. It names the control for screen readers.
    pub(crate) label: Option<SharedString>,
    /// What's wrong with the value, or else the description.
    pub(crate) description: Option<SharedString>,
    pub(crate) is_invalid: bool,
    pub(crate) is_required: bool,
}

thread_local! {
    static FIELD: RefCell<FieldContext> = RefCell::default();
}

/// The field around the control that's being rendered.
pub(crate) fn field() -> FieldContext {
    FIELD.with_borrow(Clone::clone)
}

/// Puts `element` in a field that says `context`.
pub(crate) fn within_field(element: impl IntoElement, context: FieldContext) -> impl IntoElement {
    scoped(element, move |layout| {
        let outer = FIELD.replace(context.clone());
        layout();
        FIELD.set(outer);
    })
}

/// For what's inside a control and isn't the control, such as a Select before the text of an Input.
pub(crate) fn outside_field(element: impl IntoElement) -> impl IntoElement {
    within_field(element, FieldContext::default())
}

impl FieldContext {
    /// Gives `control` the description of its field, and says whether it's required. The control takes the
    /// label itself, since it may have a name of its own.
    pub(crate) fn describe<E: StatefulInteractiveElement + IntoElement>(&self, control: E) -> E {
        control
            .when_some(self.description.clone(), |this, description| {
                this.aria_description(description)
            })
            .map(|this| gpui_base::require(this, self.is_required))
    }
}
