//! `NumberInput` wraps the same single-line
//! [`InputState`](gpui_base::input::InputState) as a text field. The state
//! holds the step, bounds, and numeric mask. Configure the step and bounds
//! with `set_step`, `set_min`, and `set_max` on `InputStateHandle`.
//!
//! # Step buttons
//!
//! Base calls a decorator of type `FnOnce(Button) -> Button` for each step
//! button. It needs the `Button` back to apply `focusable(false)`,
//! `disabled(...)`, and `on_click(...)`. A finished `AnyElement` would lose
//! the type.
//!
//! We turn each button slot into a [`Decoration`] with a style refinement,
//! state styles, accessibility label, and children. The decorator applies them
//! to the button Base supplies. Undecorated buttons have no content or size
//! and cannot be seen or clicked. If the script omits the `input` slot, the
//! shell supplies a bare editor for the same state.
//!
//! # Keyboard controls
//!
//! Base sets `key_context("NumberInput")` on the frame. The shell calls
//! `gpui_base::init` to register the Up and Down bindings, so keyboard
//! stepping needs no extra handlers.

use std::rc::Rc;

use gpui::{
    AnyElement, App, IntoElement as _, ParentElement as _, Refineable as _, SharedString,
    StyleRefinement, Styled as _, Window, div, prelude::FluentBuilder as _,
};
use gpui_base::{Button, NumberInput, StepAction, StyledExt as _, input::Input};

use crate::{
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{
        Behavior, Children, SlotSpecs, StateStyles, apply_motion, element_id, finish,
        materialize_node, resolve_ops, warn_ignored_key, warn_unhonoured_a11y,
        with_active_and_focus, with_hover,
    },
    snapshot::RenderSnapshot,
    spec::{Component, SpecArena, SpecId},
};

// Building the slots here requires the arena, inherited text color, window,
// and app that `materialize_node` would otherwise use.
#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn number_input(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    handle: EntityHandle,
    inherited: gpui::Hsla,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    mut slot_specs: SlotSpecs,
    children: Children,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // Use the state handle for identity. It outlives the description.
    warn_ignored_key(&behavior, "NumberInput");
    // The keyboard belongs to the `InputState`, and base announces the frame as
    // a spinbutton itself.
    warn_unhonoured_a11y(&behavior, "NumberInput", &[]);

    let Some(state) = runtime.entities().input(handle) else {
        tracing::error!("input handle {handle} is no longer live");
        return div().into_any_element();
    };

    // `NumberInput` attaches its actions to an inner `InputBase`. Its root can
    // take styles and children but can't apply state styles.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a NumberInput are ignored; put them on the step buttons, which are \
             interactive, or on the row around the control"
        );
    }

    let editor = take_slot(&mut slot_specs, "input");
    let decrement = take_slot(&mut slot_specs, "decrement_button");
    let increment = take_slot(&mut slot_specs, "increment_button");
    for (name, _) in slot_specs.iter() {
        tracing::warn!(
            "NumberInput has no `{name}` slot, so the element given to it is not rendered at \
             all: a slot element is not drawn as an ordinary child"
        );
    }

    let editor = match editor {
        Some(slot) => materialize_node(runtime, snapshot, arena, slot, inherited, window, cx),
        // Base leaves the editor slot empty. Use a bare editor on the existing
        // state so the user can type. The script's `Input.new(state)` would
        // add a second frame and border.
        None => Input::new(&state).into_any_element(),
    };
    let decrement = decrement.map(|slot| {
        Decoration::resolve(
            runtime,
            snapshot,
            arena,
            slot,
            "decrement_button",
            inherited,
            window,
            cx,
        )
    });
    let increment = increment.map(|slot| {
        Decoration::resolve(
            runtime,
            snapshot,
            arena,
            slot,
            "increment_button",
            inherited,
            window,
            cx,
        )
    });
    if decrement.is_none() || increment.is_none() {
        tracing::warn!(
            "a NumberInput whose `decrement_button` or `increment_button` slot is empty draws \
             that step button with no size and no content: base's Button is unstyled, so an \
             undecorated one cannot be seen and cannot be pressed"
        );
    }

    let element = NumberInput::new(&state)
        .disabled(behavior.disabled)
        .input(editor)
        .when(behavior.controls_right, NumberInput::controls_right)
        .when_some(decrement, |input, decoration| {
            input.decrement_button(move |button| decoration.apply(button))
        })
        .when_some(increment, |input, decoration| {
            input.increment_button(move |button| decoration.apply(button))
        })
        .when_some(behavior.on_step, |input, callback| {
            let runtime = Rc::downgrade(runtime);
            input.on_step(move |action, window, cx| {
                let Some(runtime) = runtime.upgrade() else {
                    return;
                };
                runtime.dispatch_step(
                    callback,
                    match action {
                        StepAction::Increment => "increment",
                        StepAction::Decrement => "decrement",
                    },
                    window,
                    cx,
                );
            })
        });

    finish(element, refinement, children)
}

/// Takes the named slot description and leaves the other slots intact. Unlike
/// [`take_slot`](crate::materialize::take_slot), this returns the description
/// needed by the button decorators.
fn take_slot(slots: &mut SlotSpecs, name: &str) -> Option<SpecId> {
    slots
        .iter()
        .position(|(slot, _)| *slot == name)
        .map(|index| slots.remove(index).1)
}

/// A described element, resolved into the parts that can be moved onto a
/// `Button` somebody else constructed.
#[derive(Default)]
struct Decoration {
    /// The layout from `h_flex()` or `v_flex()`. These constructors do not
    /// record a layout operation, so apply their layout before the script's
    /// styles.
    flex: Option<gpui::Axis>,
    refinement: StyleRefinement,
    states: StateStyles,
    accessibility_label: Option<SharedString>,
    children: Children,
}

impl Decoration {
    #[allow(clippy::too_many_arguments)]
    fn resolve(
        runtime: &Rc<ShellRuntime>,
        snapshot: Option<&RenderSnapshot>,
        arena: &SpecArena,
        slot: SpecId,
        name: &str,
        inherited: gpui::Hsla,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let Some(node) = arena.node(slot) else {
            return Self::default();
        };
        let Some(component) = node.component() else {
            return Self::default();
        };

        let (mut refinement, behavior, states, motions, inner) = resolve_ops(arena, node);
        // Prefer the script's slot ID over its address so motion follows the
        // slot.
        apply_motion(
            element_id(slot, behavior.key.clone()),
            &motions,
            &mut refinement,
            window,
            cx,
        );

        let flex = match component {
            Component::Div => None,
            Component::HFlex => Some(gpui::Axis::Horizontal),
            Component::VFlex => Some(gpui::Axis::Vertical),
            Component::Button(id) => {
                tracing::warn!(
                    "the id in Button.new(\"{id}\") is dropped in a NumberInput's `{name}` slot: \
                     base builds the step button and identifies it, and only the styles and the \
                     children written here are carried onto it. An h_flex() says the same thing \
                     without an id nobody reads"
                );
                None
            }
            other => {
                tracing::warn!(
                    "a NumberInput's `{name}` slot supplies the styles and the children of the \
                     step button base builds, so a {} put there loses whatever it draws itself. \
                     Wrap it in an h_flex()",
                    other.name()
                );
                None
            }
        };

        for (method, called) in [
            ("disabled", behavior.disabled),
            ("on_click", behavior.on_click.is_some()),
        ] {
            if called {
                tracing::warn!(
                    "`{method}` on a NumberInput's `{name}` slot is overwritten: base chains its \
                     own onto the decorated button, because the control owns whether stepping is \
                     allowed and what a press does"
                );
            }
        }
        for (inner, _) in inner.iter() {
            tracing::warn!(
                "a step button has no `{inner}` slot, so the element given to it is not rendered \
                 at all"
            );
        }

        let inherited = refinement.text.color.unwrap_or(inherited);
        Self {
            flex,
            refinement,
            states,
            accessibility_label: behavior.accessibility_label,
            children: node
                .children()
                .iter()
                .map(|child| {
                    materialize_node(runtime, snapshot, arena, *child, inherited, window, cx)
                })
                .collect(),
        }
    }

    /// Replays the description onto the button base built.
    fn apply(self, button: Button) -> Button {
        let button = with_hover(button, &self.states);
        let mut button = with_active_and_focus(button, &self.states);
        if let Some(axis) = self.flex {
            button = match axis {
                gpui::Axis::Horizontal => button.h_flex(),
                gpui::Axis::Vertical => button.v_flex(),
            };
        }
        // Base leaves the step buttons unlabeled. An icon alone won't give a
        // screen reader a name to announce.
        if let Some(label) = self.accessibility_label {
            button = button.accessibility_label(label);
        }
        button.style().refine(&self.refinement);
        button.extend(self.children);
        button
    }
}
