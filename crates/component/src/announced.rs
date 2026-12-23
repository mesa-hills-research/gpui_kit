use gpui::{
    Div, Element, ElementId, InteractiveElement as _, Role, SharedString,
    StatefulInteractiveElement as _, accesskit, prelude::FluentBuilder as _,
};
use gpui_base::{Annotated, TestSupportExt as _};

/// Has screen readers say what's in `element` once it comes up, and again when it changes. `text` is what
/// they say. Without one, the elements in it have to have names or values of their own.
///
/// They say what comes with a new window in its turn, as everything else in it.
pub(crate) fn announced(
    id: impl Into<ElementId>,
    element: Div,
    text: Option<SharedString>,
    live: accesskit::Live,
) -> impl Element {
    let element = element.id(id).test_support().map(|this| match text {
        Some(text) => this.role(Role::Label).aria_value(text),
        None => this.role(Role::Group),
    });
    Annotated::new(element, move |node| node.set_live(live))
}

/// The lines of a message as one text, or `None` without one.
pub(crate) fn lines(parts: [Option<&SharedString>; 2]) -> Option<SharedString> {
    let parts: Vec<_> = parts
        .into_iter()
        .flatten()
        .map(|part| part.as_ref())
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::div;

    #[test]
    fn a_title_goes_before_its_message() {
        let (title, message) = ("Error".into(), "Couldn't save the file.".into());
        let both = lines([Some(&title), Some(&message)]);
        assert_eq!(both.as_deref(), Some("Error\nCouldn't save the file."));
        assert_eq!(lines([None, Some(&message)]), Some(message));
        assert_eq!(lines([None, None]), None);
    }

    #[test]
    fn a_text_is_said_when_it_comes_up() {
        let text = Some("Enter an address with an @.".into());
        let error = announced("error", div(), text, accesskit::Live::Polite);
        let mut node = accesskit::Node::new(error.a11y_role().unwrap());
        error.write_a11y_info(&mut node);
        assert_eq!(node.role(), Role::Label);
        assert_eq!(node.value(), Some("Enter an address with an @."));
        assert_eq!(node.live(), Some(accesskit::Live::Polite));
    }
}
