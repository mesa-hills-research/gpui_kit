//! `Textarea` wraps retained multiline text state. As with
//! [`Component::Input`](crate::spec::Component), the state supplies the
//! identity and `InputBase` provides input semantics. Clicking anywhere in the
//! frame focuses the editor.
//!
//! Align text at the top so the first line stays put as the paragraph grows.
//! Multiline mode still defaults to one row. Set `rows` at construction, call
//! `set_rows(...)` on the state, or set `.h(...)` on the frame to make the
//! editor taller.

use std::rc::Rc;

use gpui::{
    AnyElement, InteractiveElement as _, IntoElement as _, MouseButton, ParentElement as _,
    Refineable as _, StyleRefinement, Styled as _, div,
};
use gpui_base::input::{InputBase, Textarea};

use crate::{
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{
        Behavior, Children, StateStyles, warn_unhonoured_a11y, with_active_and_focus, with_hover,
    },
};

pub(in crate::materialize) fn textarea(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    // Focus `TextareaState` on mouse down. A second handle on the frame could
    // take focus without moving the caret.
    warn_unhonoured_a11y(&behavior, "Textarea", &[]);
    let Some(state) = runtime.entities().textarea(handle) else {
        tracing::error!("textarea handle {handle} is no longer live");
        return div().into_any_element();
    };

    let focus_target = state.clone();
    let mut frame = InputBase::new(("gpui-shell-textarea", handle))
        .describes_text()
        .flex()
        .items_start()
        .w_full()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            focus_target.update(cx, |state, cx| state.focus(window, cx));
        });

    frame.style().refine(&refinement);
    frame.extend(children);
    let frame = with_hover(frame, &states);
    let frame = with_active_and_focus(frame, &states);
    let callbacks = crate::InlineTokenCallbacks::new(
        &state,
        behavior
            .token
            .map(|id| crate::ComponentElementCallback::from_runtime(runtime, id)),
        behavior
            .on_token_click
            .map(|id| crate::ComponentCallback::from_runtime(runtime, id)),
    )
    .with_hover(
        &state,
        behavior
            .on_token_hover
            .map(|id| crate::ComponentCallback::from_runtime(runtime, id)),
    );
    let textarea = callbacks.apply_hover(
        callbacks.apply(
            Textarea::new(&state),
            |input, render| input.token(move |token, window, cx| render(token, window, cx)),
            |input, listen| {
                input.on_token_click(move |event, window, cx| listen(event, window, cx))
            },
        ),
        |input, listen| input.on_token_hover(move |event, window, cx| listen(event, window, cx)),
    );
    frame.child(textarea).into_any_element()
}
