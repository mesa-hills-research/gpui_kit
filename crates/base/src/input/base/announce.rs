//! Which element of a text field a screen reader hears about.
//!
//! A frame with a border, icons, and buttons goes around the text. An application names the frame, but
//! the text inside has the focus, and GPUI reports the focus only on an element that is a node for
//! screen readers. So the frame hands its role, name, and value to the text and is no node itself.
//! The buttons in it are then beside the field and not inside.

use std::{cell::RefCell, rc::Rc};

use gpui::{
    A11ySubtreeBuilder, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Pixels, Role, Window, accesskit,
};

thread_local! {
    /// What the frame being prepainted says about its text. The first text inside takes it.
    static FRAME: RefCell<Option<Rc<accesskit::Node>>> = const { RefCell::new(None) };
}

/// Puts back what was in [`FRAME`] when dropped.
struct Scope(Option<Rc<accesskit::Node>>);

impl Scope {
    fn new(frame: Option<Rc<accesskit::Node>>) -> Self {
        Self(FRAME.replace(frame))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        FRAME.set(self.0.take());
    }
}

pub(super) enum Part {
    Frame {
        /// Whether the text says what the frame would.
        hands_over: bool,
        is_required: bool,
    },
    Text,
}

/// The frame of a text field, or the text in it.
pub(super) struct Announced<E> {
    pub(super) element: E,
    pub(super) part: Part,
}

impl<E: Element> IntoElement for Announced<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl<E: Element> Element for Announced<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let _scope = match self.part {
            Part::Frame {
                hands_over: false, ..
            } => None,
            Part::Frame { .. } if window.is_a11y_active() => {
                Some(Scope::new(self.element.a11y_role().map(|role| {
                    let mut node = accesskit::Node::new(role);
                    self.write_a11y_info(&mut node);
                    Rc::new(node)
                })))
            }
            // GPUI has asked for the text's role by now, and what's inside it is no part of the field.
            Part::Frame { .. } | Part::Text => Some(Scope::new(None)),
        };
        self.element
            .prepaint(id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.paint(
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
    }

    fn a11y_role(&self) -> Option<Role> {
        match self.part {
            Part::Frame { hands_over, .. } => self.element.a11y_role().filter(|_| !hands_over),
            Part::Text => FRAME.with_borrow(|frame| frame.as_ref().map(|node| node.role())),
        }
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        if matches!(self.part, Part::Text)
            && let Some(frame) = FRAME.with_borrow(Clone::clone)
        {
            let bounds = node.bounds();
            *node = accesskit::Node::clone(&frame);
            if let Some(bounds) = bounds {
                node.set_bounds(bounds);
            }
        }
        self.element.write_a11y_info(node);
        if matches!(
            self.part,
            Part::Frame {
                is_required: true,
                ..
            }
        ) {
            node.set_required();
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.element.a11y_synthetic_children(prepaint, builder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ElementExt as _,
        input::{InputBase, InputState},
    };
    use gpui::{
        AccessibleAction, AppContext as _, Context, Entity, Render,
        StatefulInteractiveElement as _, TestAppContext, div,
    };
    use std::cell::Cell;

    fn node<E: Element>(element: &E) -> Option<accesskit::Node> {
        let mut node = accesskit::Node::new(element.a11y_role()?);
        element.write_a11y_info(&mut node);
        Some(node)
    }

    /// The text says what the frame around it says, and only inside of one.
    #[gpui::test]
    fn the_text_takes_the_role_and_the_name_of_its_frame(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let checked = Rc::new(Cell::new(false));
        let (_, cx) = cx.add_window_view({
            let checked = checked.clone();
            move |window, cx| {
                let state = cx.new(|cx| InputState::new(window, cx));
                let checked = checked.clone();
                Probe { state, checked }
            }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(checked.get());

        struct Probe {
            state: Entity<InputState>,
            checked: Rc<Cell<bool>>,
        }

        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let (state, checked) = (self.state.clone(), self.checked.clone());
                div().on_prepaint(move |_, window, cx| {
                    use gpui::RenderOnce as _;
                    let frame = InputBase::new("name")
                        .describes_text()
                        .accessibility_label("Name")
                        .aria_value("Ada")
                        .render(window, cx)
                        .into_element();
                    assert!(node(&frame).is_none(), "the frame is no node of its own");

                    state.update(cx, |state, cx| {
                        let text = Render::render(state, window, cx).into_element();
                        assert!(node(&text).is_none(), "a text without a frame has no role");
                        let mut described = accesskit::Node::new(Role::TextInput);
                        described.set_label("Name");
                        let _scope = Scope::new(Some(Rc::new(described)));
                        let node = node(&text).unwrap();
                        assert_eq!(node.role(), Role::TextInput);
                        assert_eq!(node.label(), Some("Name"));
                        assert!(node.supports_action(AccessibleAction::SetValue));
                        assert!(node.supports_action(AccessibleAction::Focus));
                    });
                    checked.set(true);
                })
            }
        }
    }
}
