use crate::theme::ActiveTheme;
use gpui::{
    AnyElement, App, Entity, FocusHandle, Focusable, InteractiveElement as _,
    StatefulInteractiveElement as _, Window, div, px,
};
use gpui::{
    IntoElement, ParentElement, RenderOnce, SharedString, StyleRefinement, Styled, TextAlign,
    prelude::FluentBuilder as _,
};

use crate::{
    Disableable, Icon, IconName, Sizable, Size, StyleSized as _, StyledExt as _, ThemeStyled as _,
    concentric_radius, field_context::field, validity::is_invalid,
};

use super::{Input, InputState, input::input_style};
use gpui_base::NumberInput as BaseNumberInput;
use gpui_base::behavior::{HoldToRepeat, Setting};
pub use gpui_base::{NumberInputEvent, NumberStep, StepAction};
use rust_i18n::t;

/// A number input element with increment and decrement buttons.
#[derive(IntoElement)]
pub struct NumberInput {
    state: Entity<InputState>,
    placeholder: SharedString,
    aria_label: Option<SharedString>,
    size: Size,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    appearance: bool,
    focus_ring_enabled: bool,
    disabled: bool,
    invalid: Option<bool>,
    hold_to_repeat: Setting<HoldToRepeat>,
    style: StyleRefinement,
}

impl NumberInput {
    /// Create a new [`NumberInput`] element bind to the [`InputState`].
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            size: Size::default(),
            placeholder: SharedString::default(),
            aria_label: None,
            prefix: None,
            suffix: None,
            appearance: true,
            focus_ring_enabled: true,
            disabled: false,
            invalid: None,
            hold_to_repeat: Setting::Inherit,
            style: StyleRefinement::default(),
        }
    }

    /// Sets how the step buttons repeat while they're held. By default they step at once when they're
    /// pressed, again after 400 ms, and then every 60 ms. After 2 s they take five steps at once.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn hold_to_repeat(mut self, hold_to_repeat: impl Into<Setting<HoldToRepeat>>) -> Self {
        self.hold_to_repeat = hold_to_repeat.into();
        self
    }

    /// Set the placeholder text of the number input.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Set the name a screen reader announces. The placeholder is the default.
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Set the prefix element of the number input.
    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.prefix = Some(prefix.into_any_element());
        self
    }

    /// Set the suffix element of the number input.
    pub fn suffix(mut self, suffix: impl IntoElement) -> Self {
        self.suffix = Some(suffix.into_any_element());
        self
    }

    /// Set the appearance of the number input, if false will no border and background.
    pub fn appearance(mut self, appearance: bool) -> Self {
        self.appearance = appearance;
        self
    }
}

impl Disableable for NumberInput {
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl crate::FocusableExt for NumberInput {
    fn focus_ring(mut self, enabled: bool) -> Self {
        self.focus_ring_enabled = enabled;
        self
    }

    fn is_focus_ring_enabled(&self) -> bool {
        self.focus_ring_enabled
    }
}

impl Focusable for NumberInput {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.focus_handle(cx)
    }
}

impl Sizable for NumberInput {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl Styled for NumberInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for NumberInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focused = self.state.read(cx).focus_handle(cx).is_focused(window) && !self.disabled;
        let (bg, _) = input_style(self.disabled, cx);
        let shows_invalid = is_invalid(self.invalid);
        let border_color = if self.disabled {
            cx.theme().input.opacity(0.5)
        } else {
            cx.theme().input
        };
        let relief = cx
            .theme()
            .control_depth()
            .filter(|_| self.appearance && !self.disabled);
        let seam = cx.theme().is_connected().then_some(border_color);
        let button_foreground = cx.theme().secondary_foreground;
        let button = cx.theme().tokens.button;
        let (hover, active) = if relief.is_some() {
            (
                cx.theme().tokens.button_hover.background,
                cx.theme().tokens.button_active.background,
            )
        } else {
            (
                cx.theme().input.opacity(0.4).into(),
                cx.theme().input.opacity(0.6).into(),
            )
        };
        let button_size = self.size;
        let step = move |this: gpui_base::Button| {
            this.flex()
                .items_center()
                .justify_center()
                .text_color(button_foreground)
                .when_some(relief, |this, relief| relief.raised(this.bg(button)))
                .hover(|style| style.bg(hover))
                .active(|style| match relief {
                    Some(relief) => relief.pressed(style.bg(active)),
                    None => style.bg(active),
                })
                // The frame owns the control height, so both buttons fill it.
                .h_full()
                .map(|this| match button_size {
                    Size::XSmall | Size::Small => this.min_w_6(),
                    Size::Medium | Size::Large => this.min_w_8(),
                    Size::Size(size) => this.min_w(size),
                })
        };
        // The buttons sit inside the 1px frame, so their corners are a pixel
        // tighter than the frame's, or they paint over its inner curve.
        let button_radius = if self.appearance {
            concentric_radius(cx.theme().radius, px(1.))
        } else {
            cx.theme().radius
        };
        let base_state = self.state.clone();
        let field = field();
        let aria_label = self
            .aria_label
            .or(field.label)
            .or_else(|| Some(self.placeholder).filter(|text| !text.is_empty()));
        let content = BaseNumberInput::new(&base_state)
            .disabled(self.disabled)
            .hold_to_repeat(self.hold_to_repeat)
            .when_some(aria_label, |this, label| this.accessibility_label(label))
            .when_some(field.description, |this, description| {
                this.accessibility_description(description)
            })
            .aria_required(field.is_required)
            .size_full()
            // Keeps the shadows of the raised buttons inside the frame.
            .when(relief.is_some(), |this| this.overflow_hidden())
            .decrement_button(move |this| {
                step(this.accessibility_label(t!("Input.Decrement")))
                    // Only the outer corners are rounded, to follow the frame.
                    .rounded_tl(button_radius)
                    .rounded_bl(button_radius)
                    .when_some(seam, |this, color| this.border_r_1().border_color(color))
                    .child(Icon::new(IconName::Minus).with_size(button_size))
            })
            .input(
                Input::new(&self.state)
                    // The number input around it has the role, and reports the focus.
                    .role(gpui_base::RoleOverride::Presentational)
                    .appearance(false)
                    .with_size(button_size)
                    .h_full()
                    .disabled(self.disabled)
                    .gap_0()
                    .rounded_none()
                    .text_align(TextAlign::Center)
                    .when_some(self.prefix, |this, prefix| this.prefix(prefix))
                    .when_some(self.suffix, |this, suffix| this.suffix(suffix)),
            )
            .increment_button(move |this| {
                step(this.accessibility_label(t!("Input.Increment")))
                    .rounded_tr(button_radius)
                    .rounded_br(button_radius)
                    .when_some(seam, |this, color| this.border_l_1().border_color(color))
                    .child(Icon::new(IconName::Plus).with_size(button_size))
            });

        // The frame surrounds the complete spinbutton, including its step buttons.
        div()
            .flex_1()
            .input_h(self.size)
            .rounded(cx.theme().radius)
            .when(self.appearance, |this| {
                this.bg(bg)
                    .border_1()
                    .when_some(relief, |this, depth| depth.field(this, cx.theme()))
                    .border_color(border_color)
                    .when(focused && self.focus_ring_enabled, |this| {
                        if relief.is_some() {
                            this.focus_ring_style(window, cx)
                        } else {
                            this.border_color(cx.theme().ring)
                        }
                    })
                    .when(shows_invalid, |this| this.border_color(cx.theme().danger))
            })
            .refine_style(&self.style)
            .when(self.disabled, |this| this.opacity(0.5))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::StepAction;
    use gpui_base::step_value;

    // `test_number_step` lives in `state::tests` because `NumberStep::value`
    // now needs a `Context<InputState>` to invoke the `by_value` closure.

    #[test]
    fn test_step_value() {
        fn some(value: &str) -> Option<String> {
            Some(value.to_string())
        }

        // Step from empty value
        assert_eq!(
            step_value("", StepAction::Increment, 1., None, None),
            some("1")
        );
        assert_eq!(
            step_value("", StepAction::Decrement, 1., None, None),
            some("-1")
        );
        // Invalid intermediate values are treated as 0
        assert_eq!(
            step_value("-", StepAction::Increment, 1., None, None),
            some("1")
        );
        assert_eq!(
            step_value("1", StepAction::Increment, 1., None, None),
            some("2")
        );
        assert_eq!(
            step_value("-2", StepAction::Increment, 1., None, None),
            some("-1")
        );

        // Avoid float precision issue, e.g. 0.1 + 0.2 != 0.30000000000000004
        assert_eq!(
            step_value("0.1", StepAction::Increment, 0.2, None, None),
            some("0.3")
        );
        assert_eq!(
            step_value("0.3", StepAction::Decrement, 0.1, None, None),
            some("0.2")
        );
        // Keep the fraction digits of the current value
        assert_eq!(
            step_value("1.25", StepAction::Increment, 1., None, None),
            some("2.25")
        );

        // Step from empty value always steps into the range
        assert_eq!(
            step_value("", StepAction::Increment, 1., Some(10.), None),
            some("10")
        );
        assert_eq!(
            step_value("", StepAction::Decrement, 1., Some(10.), None),
            some("10")
        );
        // Clamp to min/max
        assert_eq!(
            step_value("99.5", StepAction::Increment, 1., None, Some(100.)),
            some("100.0")
        );
        assert_eq!(
            step_value("1000", StepAction::Decrement, 1., None, Some(100.)),
            some("100")
        );
        // Keep the fraction digits of the clamped bound
        assert_eq!(
            step_value("1", StepAction::Decrement, 1., Some(0.25), None),
            some("0.25")
        );

        // Stepping past a bound should do nothing. A step must never move the
        // value in the opposite direction.
        assert_eq!(
            step_value("10", StepAction::Decrement, 1., Some(10.), None),
            None
        );
        assert_eq!(
            step_value("100", StepAction::Increment, 1., None, Some(100.)),
            None
        );
        // Decrement on a below-min value (or Increment on an above-max value)
        // does nothing, instead of moving the value in the opposite direction
        assert_eq!(
            step_value("5", StepAction::Decrement, 1., Some(10.), None),
            None
        );
        assert_eq!(
            step_value("1000", StepAction::Increment, 1., None, Some(100.)),
            None
        );
    }
}
