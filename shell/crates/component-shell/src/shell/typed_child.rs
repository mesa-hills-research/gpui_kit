//! Passes a typed child value to its native parent.
//!
//! The shell materializes children as [`gpui::AnyElement`], but builders for
//! `Menu`, `Settings`, and `Table` need concrete Rust values. [`Carrier`] wraps a
//! value in an element. The parent retrieves it with [`take`]. Using the same
//! helper keeps type errors consistent across component families.

use gpui_shell::{
    anyhow, gpui,
    gpui::{
        Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement as _,
        LayoutId, Pixels, Window,
    },
};

/// An invisible element that carries a value of type `T` to its parent.
pub(super) struct Carrier<T: 'static>(Option<T>);

impl<T: 'static> Carrier<T> {
    pub(super) fn new(value: T) -> Self {
        Self(Some(value))
    }
}

impl<T: 'static> gpui::IntoElement for Carrier<T> {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl<T: 'static> Element for Carrier<T> {
    type RequestLayoutState = gpui::AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (LayoutId, gpui::AnyElement) {
        let mut element = gpui::div().into_any_element();
        let id = element.request_layout(window, cx);
        (id, element)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut gpui::AnyElement,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        element.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        element: &mut gpui::AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        element.paint(window, cx);
    }
}

/// Takes the value from a typed child exactly once. Use `name` to identify the
/// expected child in errors about a wrong type or a second attempt to take it.
pub(super) fn take<T: 'static>(element: &mut gpui::AnyElement, name: &str) -> anyhow::Result<T> {
    element
        .downcast_mut::<Carrier<T>>()
        .ok_or_else(|| anyhow::anyhow!("{name} materialized an incompatible child"))?
        .0
        .take()
        .ok_or_else(|| anyhow::anyhow!("{name} child was already consumed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_carrier_yields_its_value_once_and_rejects_the_wrong_type() {
        let mut element = Carrier::new(String::from("value")).into_any_element();
        assert_eq!(take::<String>(&mut element, "Part").unwrap(), "value");
        assert!(
            take::<String>(&mut element, "Part").is_err(),
            "a typed child belongs to exactly one parent"
        );

        let mut wrong = Carrier::new(42_u32).into_any_element();
        assert!(take::<String>(&mut wrong, "Part").is_err());
    }
}
