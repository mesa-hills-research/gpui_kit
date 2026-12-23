use gpui::{AnyElement, IntoElement, SharedString};

pub use gpui_base::ElementExt;

use crate::{Sizable, Size};

#[derive(Default)]
struct ChildElementOptions {
    ix: usize,
    size: Size,
}

#[allow(patterns_in_fns_without_body)]
pub trait ChildElement: Sizable + IntoElement {
    fn with_ix(mut self, ix: usize) -> Self;
}

/// The element that was made into an `AnyElement`, which `ParentElement::child` can do more than once. Never
/// one of its children.
pub(crate) fn unwrapped_element(mut element: &mut AnyElement) -> &mut AnyElement {
    while element.downcast_mut::<AnyElement>().is_some() {
        element = element.downcast_mut::<AnyElement>().unwrap();
    }
    element
}

/// The text of an element that's nothing more than that.
pub(crate) fn plain_text(element: &mut AnyElement) -> Option<SharedString> {
    let element = unwrapped_element(element);
    if let Some(text) = element.downcast_mut::<SharedString>() {
        return Some(text.clone());
    }
    element
        .downcast_mut::<&'static str>()
        .map(|text| SharedString::new_static(text))
}

/// A type-erased element that can accept a [`AnyChildElementOptions`] before being rendered.
pub struct AnyChildElement(Box<dyn FnOnce(ChildElementOptions) -> AnyElement>);

impl AnyChildElement {
    pub fn new(element: impl ChildElement + 'static) -> Self {
        Self(Box::new(|options| {
            element
                .with_ix(options.ix)
                .with_size(options.size)
                .into_any_element()
        }))
    }

    pub fn into_any(self, ix: usize, size: Size) -> AnyElement {
        (self.0)(ChildElementOptions { ix, size })
    }
}
