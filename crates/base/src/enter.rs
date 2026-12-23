//! Who gets Enter, the control that has the focus or the dialog or list around it.
//!
//! GPUI runs key bindings before the focused element sees the key, so a container that binds Enter
//! takes it from every control inside. It's meant to have the key when the focus is on the container
//! itself, or on a control with no use for Enter. Anywhere else the key belongs to the control, and
//! that includes an application's own controls, which the kit knows nothing about.

use gpui::{
    A11ySubtreeBuilder, App, Bounds, ClickEvent, Element, ElementId, FocusHandle, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, KeyBinding, KeyContext, KeyboardButton,
    Keystroke, LayoutId, NoAction, Pixels, Role, Window, accesskit,
};

use crate::actions::Confirm;

/// The key context of a control that has no use for Enter, such as a text field or a checkbox.
///
/// Enter on one of these confirms the dialog around it. On any other control in a dialog, Enter goes
/// to that control. Give this context to a field of your own so that Enter in it confirms too. Do it
/// only while the field itself has the focus, or a button inside the field won't get the key.
pub const FORM_FIELD_CONTEXT: &str = "FormField";

/// In a container's key context while the container itself has the focus.
const FOCUSED: &str = "focused";

/// Binds Enter to [`Confirm`] in the container whose key context is `context`, except while the
/// focus is on a control in it that may use the key. The container builds its key context with
/// [`container_context`].
///
/// Either way Enter stops at the container. An application's own binding further out doesn't get it.
#[doc(hidden)]
pub fn enter_confirms(context: &str) -> [KeyBinding; 2] {
    // A predicate looks at one context, except that `!` looks at all of them. Negating it twice
    // asks whether any of them is a form field.
    let confirms = format!("{context} && ({FOCUSED} || !(!{FORM_FIELD_CONTEXT}))");
    [
        // Where both match, the later one wins.
        KeyBinding::new("enter", NoAction, Some(context)),
        KeyBinding::new("enter", Confirm { secondary: false }, Some(&confirms)),
    ]
}

/// The key context of a container that uses [`enter_confirms`]. `is_focused` is whether the
/// container itself has the focus, and not a control in it.
#[doc(hidden)]
pub fn container_context(context: &'static str, is_focused: bool) -> KeyContext {
    let mut key_context = KeyContext::default();
    key_context.add(context);
    if is_focused {
        key_context.add(FOCUSED);
    }
    key_context
}

/// The key context of a form field that has a `context` of its own. `is_focused` is whether the
/// field itself has the focus, and not a control in it.
#[doc(hidden)]
pub fn field_context(context: &'static str, is_focused: bool) -> KeyContext {
    let mut key_context = KeyContext::default();
    key_context.add(context);
    if is_focused {
        key_context.add(FORM_FIELD_CONTEXT);
    }
    key_context
}

/// Whether `event` is a press of Enter. A checkbox and a radio button leave that key to the form around
/// them.
pub(crate) fn is_enter(event: &ClickEvent) -> bool {
    matches!(event, ClickEvent::Keyboard(event) if event.button == KeyboardButton::Enter)
}

/// A form field that leaves its key context to the application. The application's replaces
/// [`FORM_FIELD_CONTEXT`], which is there while `is_focused`.
pub(crate) struct FormField<E> {
    pub(crate) field: E,
    pub(crate) is_focused: bool,
}

impl<E: Element> IntoElement for FormField<E> {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl<E: Element> Element for FormField<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.field.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.field.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.field.request_layout(id, inspector_id, window, cx)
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
        self.field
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
        if self.is_focused {
            let mut key_context = KeyContext::default();
            key_context.add(FORM_FIELD_CONTEXT);
            window.set_key_context(key_context);
        }
        self.field.paint(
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
        self.field.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        self.field.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.field.a11y_synthetic_children(prepaint, builder);
    }
}

/// Whether the focus is on a control with [`FORM_FIELD_CONTEXT`].
pub(crate) fn is_form_field_focused(window: &Window) -> bool {
    window
        .context_stack()
        .last()
        .is_some_and(|context| context.contains(FORM_FIELD_CONTEXT))
}

/// Whether a button is pressed by `keystroke`.
pub(crate) fn presses(keystroke: &Keystroke) -> bool {
    matches!(keystroke.key.as_str(), "enter" | "space") && !keystroke.modifiers.modified()
}

/// Runs `press` when Enter or Space presses the control inside `element`, as a click on it would.
///
/// GPUI turns those keys into a click only on the element that has the focus. A part that wraps
/// a button gets the button's mouse clicks and none of its keys. As on a button, the key acts
/// when it's released, and only if the focus hasn't moved since it went down.
#[doc(hidden)]
pub fn press_by_key<E: InteractiveElement>(
    element: E,
    state_key: &'static str,
    window: &mut Window,
    cx: &mut App,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> E {
    let pressed = window.use_keyed_state(state_key, cx, |_, _| None::<FocusHandle>);
    element
        .on_key_down({
            let pressed = pressed.clone();
            move |event, window, cx| {
                let focused = (presses(&event.keystroke) && !window.default_prevented())
                    .then(|| window.focused(cx))
                    .flatten();
                pressed.write(cx, focused);
            }
        })
        .on_key_up(move |event, window, cx| {
            let before = pressed.update(cx, |pressed, _| pressed.take());
            if presses(&event.keystroke)
                && !window.default_prevented()
                && before.is_some()
                && before == window.focused(cx)
            {
                press(window, cx);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AccordionTrigger, Button, Checkbox, ColorSwatch, Dialog, Link, Radio, Switch, Tab, Toggle,
    };
    use gpui::{
        AnyElement, Context, IntoElement, KeyDownEvent, KeyUpEvent, Render,
        StatefulInteractiveElement as _, TestAppContext, div, red,
    };
    use std::{cell::RefCell, rc::Rc};

    type Log = Rc<RefCell<Vec<&'static str>>>;
    type Control = fn(Log, &FocusHandle) -> AnyElement;

    struct Harness {
        focus: FocusHandle,
        control_focus: FocusHandle,
        control: Control,
        log: Log,
    }

    impl Render for Harness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let log = self.log.clone();
            Dialog::new(cx)
                .focus_handle(self.focus.clone())
                .press_guard(false)
                .on_ok(move |_, _, _| {
                    log.borrow_mut().push("confirm");
                    true
                })
                .popup((self.control)(self.log.clone(), &self.control_focus))
        }
    }

    fn enter_on(cx: &mut TestAppContext, name: &str, control: Control) -> Vec<&'static str> {
        cx.update(crate::init);
        let log = Log::default();
        let (view, cx) = cx.add_window_view({
            let log = log.clone();
            move |_, cx| Harness {
                focus: cx.focus_handle(),
                control_focus: cx.focus_handle().tab_stop(true),
                control,
                log,
            }
        });
        cx.update(|window, cx| {
            let dialog = view.read(cx).focus.clone();
            dialog.focus(window, cx);
            window.draw(cx).clear(cx);
            window.focus_next(cx);
            window.draw(cx).clear(cx);
            assert!(!dialog.is_focused(window), "{name}");
        });
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
        log.take()
    }

    #[gpui::test]
    fn enter_on_a_control_in_a_dialog_presses_the_control(cx: &mut TestAppContext) {
        let controls: [(&str, Control); 9] = [
            ("button", |log, _| {
                Button::new("button")
                    .on_click(move |_, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            ("button with a key context of its own", |log, _| {
                Button::new("button")
                    .key_context("MyButton")
                    .on_click(move |_, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            ("toggle", |log, _| {
                Toggle::new("toggle")
                    .on_change(move |_, _, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            ("link", |log, _| {
                Link::new("link")
                    .on_activate(move |_, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            ("accordion trigger", |log, focus| {
                AccordionTrigger::new("trigger")
                    .track_focus(focus)
                    .on_change(move |_, _, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            ("tab", |log, focus| {
                Tab::new("tab")
                    .track_focus(focus)
                    .on_click(move |_, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            ("color swatch", |log, _| {
                ColorSwatch::new("swatch", red())
                    .on_click(move |_, _, _, _| log.borrow_mut().push("pressed"))
                    .into_any_element()
            }),
            (
                "an application's element with a click handler",
                |log, focus| {
                    div()
                        .id("own")
                        .track_focus(focus)
                        .on_click(move |_, _, _| log.borrow_mut().push("pressed"))
                        .into_any_element()
                },
            ),
            (
                "an application's element with a key handler",
                |log, focus| {
                    div()
                        .track_focus(focus)
                        .on_key_down(move |event, _, cx| {
                            if event.keystroke.key == "enter" {
                                log.borrow_mut().push("pressed");
                                cx.stop_propagation();
                            }
                        })
                        .into_any_element()
                },
            ),
        ];
        for (name, control) in controls {
            assert_eq!(enter_on(cx, name, control), ["pressed"], "{name}");
        }
    }

    #[gpui::test]
    fn enter_on_a_form_field_confirms_the_dialog(cx: &mut TestAppContext) {
        let fields: [(&str, Control); 4] = [
            ("checkbox", |_, _| {
                Checkbox::new("checkbox").into_any_element()
            }),
            ("radio", |_, _| Radio::new("radio").into_any_element()),
            ("switch", |_, _| Switch::new("switch").into_any_element()),
            ("an application's field", |_, focus| {
                div()
                    .key_context(FORM_FIELD_CONTEXT)
                    .track_focus(focus)
                    .into_any_element()
            }),
        ];
        for (name, control) in fields {
            assert_eq!(enter_on(cx, name, control), ["confirm"], "{name}");
        }
    }
}
