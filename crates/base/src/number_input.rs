use crate::input::InputState;
use std::rc::Rc;

use gpui::Focusable;
use gpui::{
    AccessibleAction, AnyElement, App, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled, Window, actions, div, prelude::FluentBuilder as _,
};

use crate::{
    Button, InputBase, StyledExt as _,
    behavior::{Behavior, HoldToRepeat, Setting, step_by},
    repeat_while_held,
};

actions!(number_input, [Increment, Decrement]);

const CONTEXT: &str = "NumberInput";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Increment, Some(CONTEXT)),
        KeyBinding::new("down", Decrement, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepAction {
    Decrement,
    Increment,
}

/// Strategy used by numeric editors when stepping their value.
#[derive(Clone)]
pub enum NumberStep {
    Fixed(f64),
    ByValue(Rc<dyn Fn(f64, StepAction, &mut gpui::App) -> f64>),
}

impl NumberStep {
    pub fn by_value(f: impl Fn(f64, StepAction, &mut gpui::App) -> f64 + 'static) -> Self {
        Self::ByValue(Rc::new(f))
    }

    pub(crate) fn value(&self, current: f64, action: StepAction, cx: &mut gpui::App) -> f64 {
        match self {
            Self::Fixed(step) => *step,
            Self::ByValue(f) => f(current, action, cx),
        }
    }
}

impl From<f64> for NumberStep {
    fn from(step: f64) -> Self {
        Self::Fixed(step)
    }
}

#[derive(Clone)]
pub enum NumberInputEvent {
    Step(StepAction),
}
impl EventEmitter<NumberInputEvent> for InputState {}

impl InputState {
    /// Applies steps of a number input, or emits an event for each if the caller steps the value.
    fn apply_number_steps(
        &mut self,
        action: StepAction,
        steps: u32,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.disabled {
            return;
        }
        if steps > 1
            && let Some(NumberStep::Fixed(step)) = self.number_step
            && let Some(step) = big_step(&self.unmask_value(), action, step, steps, self.number_min)
        {
            self.apply_number_step(action, Some(NumberStep::Fixed(step)), window, cx);
            return;
        }
        for _ in 0..steps {
            self.apply_number_step(action, self.number_step.clone(), window, cx);
        }
    }

    fn apply_number_step(
        &mut self,
        action: StepAction,
        step: Option<NumberStep>,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        if let Some(step) = step {
            let value = self.unmask_value();
            let current = value.trim().parse::<f64>().unwrap_or(0.);
            let step = step.value(current, action, cx);
            if let Some(new_value) =
                step_value(&value, action, step, self.number_min, self.number_max)
            {
                if self.is_valid_input(&new_value, cx) {
                    let range = self.range_to_utf16(&(0..self.value().len()));
                    self.replace_text_in_range_silent(Some(range), &new_value, window, cx);
                    return;
                }
            } else {
                return;
            }
        }
        cx.emit(NumberInputEvent::Step(action));
    }
}

type StepHandler = Rc<dyn Fn(StepAction, &mut Window, &mut App)>;
type ButtonDecorator = Box<dyn FnOnce(Button) -> Button>;

/// An unstyled spinbutton root composed from the foundational [`InputBase`] frame.
#[derive(IntoElement)]
pub struct NumberInput {
    style: StyleRefinement,
    children: Vec<AnyElement>,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    accessibility_description: Option<SharedString>,
    is_required: bool,
    state: Entity<InputState>,
    on_step: Option<StepHandler>,
    decrement_button: Option<ButtonDecorator>,
    increment_button: Option<ButtonDecorator>,
    input: Option<AnyElement>,
    controls_right: bool,
    hold_to_repeat: Setting<HoldToRepeat>,
}

/// The built-in text region of a [`NumberInput`].
///
/// Applications provide the editor itself as a child and can style this region
/// without having to recreate the number input's fixed three-part structure.
#[derive(IntoElement)]
pub struct NumberInputText {
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl NumberInputText {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Default for NumberInputText {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for NumberInputText {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for NumberInputText {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NumberInputText {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        gpui::div()
            .min_w_0()
            .flex_1()
            .children(self.children)
            .refine_style(&self.style)
    }
}

impl NumberInput {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
            disabled: false,
            accessibility_label: None,
            accessibility_description: None,
            is_required: false,
            state: state.clone(),
            on_step: None,
            decrement_button: None,
            increment_button: None,
            input: None,
            controls_right: false,
            hold_to_repeat: Setting::Inherit,
        }
    }

    /// Sets how the step buttons repeat while they're held. By default they step at once when they're
    /// pressed, again after 400 ms, and then every 60 ms. After 2 s they take five steps at once.
    /// [`Behavior`] has the default for the whole application.
    ///
    /// With [`Self::on_step`], five steps are five calls.
    pub fn hold_to_repeat(mut self, hold_to_repeat: impl Into<Setting<HoldToRepeat>>) -> Self {
        self.hold_to_repeat = hold_to_repeat.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets the name a screen reader announces.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Sets what a screen reader says after the name and the value, such as a hint.
    pub fn accessibility_description(mut self, description: impl Into<SharedString>) -> Self {
        self.accessibility_description = Some(description.into());
        self
    }

    /// Tells screen readers whether the field has to have a value.
    pub fn aria_required(mut self, required: bool) -> Self {
        self.is_required = required;
        self
    }

    pub fn on_step(
        mut self,
        handler: impl Fn(StepAction, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_step = Some(Rc::new(handler));
        self
    }

    /// Decorate the built-in decrement button with application-owned content and styles.
    pub fn decrement_button(mut self, decorate: impl FnOnce(Button) -> Button + 'static) -> Self {
        self.decrement_button = Some(Box::new(decorate));
        self
    }

    /// Decorate the built-in increment button with application-owned content and styles.
    pub fn increment_button(mut self, decorate: impl FnOnce(Button) -> Button + 'static) -> Self {
        self.increment_button = Some(Box::new(decorate));
        self
    }

    /// Decorate the built-in text region with an editor, adornments, and styles.
    pub fn input(mut self, input: impl IntoElement) -> Self {
        self.input = Some(input.into_any_element());
        self
    }

    /// Stack both step buttons on the right side of the text region.
    pub fn controls_right(mut self) -> Self {
        self.controls_right = true;
        self
    }
}

impl Styled for NumberInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for NumberInput {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for NumberInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let disabled = self.disabled;
        let controls_right = self.controls_right;
        let on_step: Rc<dyn Fn(StepAction, u32, &mut Window, &mut App)> = match self.on_step {
            Some(on_step) => Rc::new(move |action, steps, window, cx| {
                for _ in 0..steps {
                    on_step(action, window, cx);
                }
            }),
            None => {
                let state = self.state.clone();
                Rc::new(move |action, steps, window, cx| {
                    state.update(cx, |state, cx| {
                        state.focus(window, cx);
                        state.apply_number_steps(action, steps, window, cx);
                    });
                })
            }
        };
        let repeats = (self.hold_to_repeat)
            .resolve(Behavior::global(cx).hold_to_repeat)
            .filter(|_| !disabled);
        // Keep focus on the editor that handles stepping. Taking focus on each
        // button press would make the frame's focus ring flicker.
        let step_button = |button: Button, action| {
            let on_click = on_step.clone();
            let on_hold = on_step.clone();
            button
                .when(controls_right, |this| this.flex_1().min_h_0())
                .when(!controls_right, |this| this.flex_none())
                .relative()
                .focusable(false)
                .disabled(disabled)
                .on_click(move |event, window, cx| {
                    // The press has stepped already.
                    if repeats.is_none() || event.is_keyboard() {
                        on_click(action, 1, window, cx);
                    }
                })
                .when_some(repeats, |this, numbers| {
                    let on_step = Rc::new(move |steps, window: &mut Window, cx: &mut App| {
                        on_hold(action, steps, window, cx)
                    });
                    this.child(repeat_while_held(numbers, on_step))
                })
        };
        self.state.update(cx, |state, _| state.ensure_number_mask());
        let state = self.state.read(cx);
        let value = state.unmask_value().parse::<f64>().ok();
        let (min, max) = (state.number_min, state.number_max);
        let decrement_button = self.decrement_button.map_or_else(
            || Button::new("decrement"),
            |decorate| decorate(Button::new("decrement")),
        );
        let increment_button = self.increment_button.map_or_else(
            || Button::new("increment"),
            |decorate| decorate(Button::new("increment")),
        );
        let text = NumberInputText::new().children(self.input);

        let decrement_button = step_button(decrement_button, StepAction::Decrement);
        let increment_button = step_button(increment_button, StepAction::Increment);

        let content = if controls_right {
            div()
                .flex()
                .items_center()
                .size_full()
                .child(text.children(self.children))
                .child(
                    div()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(increment_button)
                        .child(decrement_button),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .size_full()
                .child(decrement_button)
                .child(text.children(self.children))
                .child(increment_button)
                .into_any_element()
        };

        InputBase::new(("number-input", self.state.entity_id()))
            .track_focus(&self.state.focus_handle(cx))
            .flex()
            .items_center()
            .disabled(disabled)
            .role(Role::SpinButton)
            .when_some(self.accessibility_label, |this, label| {
                this.accessibility_label(label)
            })
            .when_some(self.accessibility_description, |this, description| {
                this.aria_description(description)
            })
            .aria_required(self.is_required)
            .when_some(value, |this, value| this.aria_numeric_value(value))
            .when_some(min, |this, min| this.aria_min_numeric_value(min))
            .when_some(max, |this, max| this.aria_max_numeric_value(max))
            .when(!disabled, |this| {
                let (state, up, down) = (self.state.clone(), on_step.clone(), on_step.clone());
                this.on_a11y_action(AccessibleAction::SetValue, move |data, window, cx| {
                    state.update(cx, |state, cx| state.set_value_by_request(data, window, cx))
                })
                .on_a11y_action(AccessibleAction::Increment, move |_, window, cx| {
                    up(StepAction::Increment, 1, window, cx)
                })
                .on_a11y_action(AccessibleAction::Decrement, move |_, window, cx| {
                    down(StepAction::Decrement, 1, window, cx)
                })
            })
            .key_context(CONTEXT)
            .on_action({
                let on_step = on_step.clone();
                move |_: &Increment, window, cx| {
                    if disabled {
                        cx.propagate();
                    } else {
                        on_step(StepAction::Increment, 1, window, cx);
                    }
                }
            })
            .on_action(move |_: &Decrement, window, cx| {
                if disabled {
                    cx.propagate();
                } else {
                    on_step(StepAction::Decrement, 1, window, cx);
                }
            })
            .child(content)
            .refine_style(&self.style)
            .render(window, cx)
    }
}

/// The distance to the next multiple of `steps` steps. `None` if the step has no multiples.
///
/// If the steps from `min` don't meet the multiples, it goes to the values that they do meet. From 1 by 2,
/// these are 11, 21, and so on.
fn big_step(
    value: &str,
    action: StepAction,
    step: f64,
    steps: u32,
    min: Option<f64>,
) -> Option<f64> {
    if !(step.is_finite() && step > 0.) {
        return None;
    }
    let current = value.trim().parse::<f64>().unwrap_or(0.);
    // A decimal such as 0.3 isn't an exact number of steps of 0.1.
    let in_steps = |value: f64| (value / step * 1e6).round() / 1e6;
    let min = min.filter(|min| min.is_finite()).unwrap_or(0.);
    let beside = in_steps(min).rem_euclid(1.);
    let next = step_by(
        in_steps(current) - beside,
        steps,
        action == StepAction::Increment,
    );
    let next = (next + beside) * step;
    let digits = fraction_digits(value)
        .max(fraction_digits(&step.to_string()))
        .max(fraction_digits(&min.to_string()));
    format!("{:.digits$}", (next - current).abs()).parse().ok()
}

fn fraction_digits(value: &str) -> usize {
    value.split('.').nth(1).map_or(0, |fraction| fraction.len())
}

/// Step a numeric string while preserving decimal precision and range direction.
pub fn step_value(
    value: &str,
    action: StepAction,
    step: f64,
    min: Option<f64>,
    max: Option<f64>,
) -> Option<String> {
    let current = value.trim().parse::<f64>().ok();
    let mut new_value = match action {
        StepAction::Increment => current.unwrap_or(0.) + step,
        StepAction::Decrement => current.unwrap_or(0.) - step,
    };
    let mut digits = fraction_digits(value).max(fraction_digits(&step.to_string()));
    if let Some(min) = min
        && new_value < min
    {
        new_value = min;
        digits = digits.max(fraction_digits(&min.to_string()));
    }
    if let Some(max) = max
        && new_value > max
    {
        new_value = max;
        digits = digits.max(fraction_digits(&max.to_string()));
    }

    if let Some(current) = current {
        let moved = match action {
            StepAction::Increment => new_value > current,
            StepAction::Decrement => new_value < current,
        };
        if !moved {
            return None;
        }
    }

    Some(format!("{new_value:.digits$}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::theme::Theme;
    use gpui::{
        AppContext as _, Context, Entity, Modifiers, MouseButton, Render, TestAppContext,
        VisualTestContext, point, px,
    };

    struct StepperHarness {
        state: Entity<InputState>,
    }

    impl Render for StepperHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            NumberInput::new(&self.state)
                .w(px(120.))
                .h(px(20.))
                .decrement_button(|button| button.w(px(20.)).h_full())
                .input(div().size_full())
                .increment_button(|button| button.w(px(20.)).h_full())
        }
    }

    #[test]
    fn a_big_step_keeps_to_the_values_of_single_steps() {
        let up = |value: &str, step, min| {
            let by = big_step(value, StepAction::Increment, step, 5, min);
            by.map(|by| value.parse::<f64>().unwrap() + by)
        };
        assert_eq!(up("7", 1., None), Some(10.));
        assert_eq!(up("7", 1., Some(1.)), Some(10.));
        assert_eq!(up("57", 2., Some(1.)), Some(61.));
        assert_eq!(up("61", 2., Some(1.)), Some(71.));
        assert_eq!(up("0.5", 1., Some(0.5)), Some(5.5));
        assert_eq!(up("0.3", 0.1, Some(0.1)), Some(0.5));
        assert_eq!(up("3", 1., Some(f64::NEG_INFINITY)), Some(5.));
        let down = big_step("57", StepAction::Decrement, 2., 5, Some(1.));
        assert_eq!(down, Some(6.));
        assert_eq!(up("3", f64::NAN, None), None);
    }

    #[gpui::test]
    fn a_screen_reader_can_step_it_and_set_it(cx: &mut TestAppContext) {
        use gpui::{Element as _, accesskit};

        cx.update(crate::init);
        let (view, cx) = cx.add_window_view(|window, cx| StepperHarness {
            state: cx.new(|cx| InputState::new(window, cx).default_value("7")),
        });
        let state = view.read_with(cx, |view, _| view.state.clone());
        for (disabled, expected) in [(false, true), (true, false)] {
            cx.update(|window, cx| {
                let input = NumberInput::new(&state).disabled(disabled);
                let input = input.render(window, cx).into_element();
                let mut node = accesskit::Node::new(input.a11y_role().unwrap());
                input.write_a11y_info(&mut node);
                assert_eq!(node.role(), Role::SpinButton);
                for action in [
                    AccessibleAction::SetValue,
                    AccessibleAction::Increment,
                    AccessibleAction::Decrement,
                ] {
                    assert_eq!(node.supports_action(action), expected, "{action:?}");
                }
            });
        }
        let value = accesskit::ActionData::NumericValue(12.5);
        cx.update(|window, cx| {
            state.update(cx, |state, cx| {
                state.set_value_by_request(Some(&value), window, cx)
            })
        });
        assert_eq!(state.read_with(cx, |state, _| state.value()), "12.5");
    }

    /// Checks that pressing a step button leaves focus on the editor throughout
    /// the press so the focus ring stays visible.
    #[gpui::test]
    fn pressing_a_step_button_never_takes_focus_off_the_editor(cx: &mut TestAppContext) {
        cx.update(crate::init);

        let mut created: Option<Entity<InputState>> = None;
        let window = cx.update(|cx| {
            cx.open_window(Default::default(), |window, cx| {
                cx.set_global(Theme::default());
                let state = cx.new(|cx| InputState::new(window, cx).step(1.));
                created = Some(state.clone());
                cx.new(|_| StepperHarness { state })
            })
            .unwrap()
        });
        let state = created.unwrap();
        let cx = &mut VisualTestContext::from_window(window.into(), cx);

        cx.update(|window, cx| {
            state.update(cx, |state, cx| state.focus(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| {
            assert!(
                state.read(cx).focus_handle(cx).is_focused(window),
                "the editor should start focused"
            );
        });

        // The decrement button sits at the left edge of the control.
        cx.simulate_mouse_move(
            point(px(10.), px(10.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(10.), px(10.)),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        });

        cx.update(|window, cx| {
            assert!(
                state.read(cx).focus_handle(cx).is_focused(window),
                "pressing the step button pulled focus off the editor"
            );
        });

        cx.simulate_event(gpui::MouseUpEvent {
            button: MouseButton::Left,
            position: point(px(10.), px(10.)),
            modifiers: Modifiers::default(),
            click_count: 1,
        });

        cx.update(|window, cx| {
            assert!(
                state.read(cx).focus_handle(cx).is_focused(window),
                "releasing the step button left focus off the editor"
            );
        });
    }

    #[test]
    fn stepping_preserves_precision_and_directional_bounds() {
        assert_eq!(
            step_value("0.1", StepAction::Increment, 0.2, None, None).as_deref(),
            Some("0.3")
        );
        assert_eq!(
            step_value("10", StepAction::Decrement, 1., Some(10.), None),
            None
        );
        assert_eq!(
            step_value("99.5", StepAction::Increment, 1., None, Some(100.)).as_deref(),
            Some("100.0")
        );
        assert_eq!(
            step_value("10", StepAction::Increment, 1., None, Some(10.)),
            None
        );
        assert_eq!(
            step_value("5", StepAction::Decrement, 10., Some(0.), None).as_deref(),
            Some("0")
        );
    }
}
