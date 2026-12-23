use crate::TestSupportExt as _;
use std::cell::OnceCell;
use std::ops::Range;

use gpui::{
    AccessibleAction, Action, Along, AnyElement, App, AppContext as _, Axis, Bounds, Context, Div,
    Empty, Entity, EventEmitter, FocusHandle, Focusable, HitboxBehavior, InteractiveElement,
    IntoElement, KeyBinding, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Orientation, ParentElement, Pixels, Point, Render, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, TouchDragEvent, TouchPhase, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::{
    actions::{
        Cancel, SelectDown, SelectFirst, SelectLast, SelectLeft, SelectPageDown, SelectPageUp,
        SelectRight, SelectUp,
    },
    element_ext::ElementExt,
    enter::field_context,
    geometry::AxisExt,
    global_state::GlobalState,
};

const CONTEXT: &str = "Slider";
/// In a slider's key context while a pointer holds one of its thumbs.
const HELD: &str = "held";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("pagedown", SelectPageDown, Some(CONTEXT)),
        KeyBinding::new("pageup", SelectPageUp, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
        // Otherwise Escape is for the dialog around the slider.
        KeyBinding::new("escape", Cancel, Some(&format!("{CONTEXT} && {HELD}"))),
    ]);
}

/// Events emitted by the [`SliderState`].
pub enum SliderEvent {
    /// Emitted for each new value while the user changes it. When Escape ends a drag, this has the
    /// value from before it.
    Change(SliderValue),
    /// Emitted once when the user releases the slider after a drag or click, and
    /// after each change made with the keyboard or an assistive technology.
    /// Escape ends a drag without it.
    Release(SliderValue),
}

/// The number `value` was written as. An `f32` of 0.1 is 0.10000000149 as an
/// `f64`, and nine of those are no longer the `f32` nearest to 0.9.
fn decimal(value: f32) -> f64 {
    value.to_string().parse().unwrap_or(f64::from(value))
}

/// Clamps `value` to the range. Like a range input on the web, a range whose
/// minimum is above its maximum holds only its minimum.
fn clamp(value: f32, min: f32, max: f32) -> f32 {
    if min >= max || value.is_nan() {
        min
    } else {
        value.clamp(min, max)
    }
}

/// The value of the slider, can be a single value or a range of values.
///
/// - Can from a f32 value, which will be treated as a single value.
/// - Or from a (f32, f32) tuple, which will be treated as a range of values.
///
/// The default value is `SliderValue::Single(0.0)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderValue {
    Single(f32),
    Range(f32, f32),
}

impl std::fmt::Display for SliderValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SliderValue::Single(value) => write!(f, "{}", value),
            SliderValue::Range(start, end) => write!(f, "{}..{}", start, end),
        }
    }
}

impl From<f32> for SliderValue {
    fn from(value: f32) -> Self {
        SliderValue::Single(value)
    }
}

impl From<(f32, f32)> for SliderValue {
    fn from(value: (f32, f32)) -> Self {
        SliderValue::Range(value.0, value.1)
    }
}

impl From<Range<f32>> for SliderValue {
    fn from(value: Range<f32>) -> Self {
        SliderValue::Range(value.start, value.end)
    }
}

impl Default for SliderValue {
    fn default() -> Self {
        SliderValue::Single(0.)
    }
}

impl SliderValue {
    /// Clamp the value to the given range. A range whose minimum is above its
    /// maximum holds only its minimum.
    pub fn clamp(self, min: f32, max: f32) -> Self {
        match self {
            SliderValue::Single(value) => SliderValue::Single(clamp(value, min, max)),
            SliderValue::Range(start, end) => {
                SliderValue::Range(clamp(start, min, max), clamp(end, min, max))
            }
        }
    }

    /// Check if the value is a single value.
    #[inline]
    pub fn is_single(&self) -> bool {
        matches!(self, SliderValue::Single(_))
    }

    /// Check if the value is a range of values.
    #[inline]
    pub fn is_range(&self) -> bool {
        matches!(self, SliderValue::Range(_, _))
    }

    /// Get the start value.
    pub fn start(&self) -> f32 {
        match self {
            SliderValue::Single(value) => *value,
            SliderValue::Range(start, _) => *start,
        }
    }

    /// Get the end value.
    pub fn end(&self) -> f32 {
        match self {
            SliderValue::Single(value) => *value,
            SliderValue::Range(_, end) => *end,
        }
    }

    fn set_start(&mut self, value: f32) {
        if let SliderValue::Range(_, end) = self {
            *self = SliderValue::Range(value.min(*end), *end);
        } else {
            *self = SliderValue::Single(value);
        }
    }

    fn set_end(&mut self, value: f32) {
        if let SliderValue::Range(start, _) = self {
            *self = SliderValue::Range(*start, value.max(*start));
        } else {
            *self = SliderValue::Single(value);
        }
    }
}

/// The scale mode of the slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliderScale {
    /// Linear scale where values change uniformly across the slider range.
    /// This is the default mode.
    #[default]
    Linear,
    /// Logarithmic scale where the distance between values increases exponentially.
    ///
    /// This is useful for parameters that have a large range of values where smaller
    /// changes are more significant at lower values. Common examples include:
    ///
    /// - Volume controls (human hearing perception is logarithmic)
    /// - Frequency controls (musical notes follow a logarithmic scale)
    /// - Zoom levels
    /// - Any parameter where you want finer control at lower values
    ///
    /// # For example
    ///
    /// ```
    /// use gpui_base::slider::{SliderScale, SliderState};
    ///
    /// let slider = SliderState::new()
    ///     .min(1.0)    // Must be > 0 for logarithmic scale
    ///     .max(1000.0)
    ///     .scale(SliderScale::Logarithmic);
    /// ```
    ///
    /// - Moving the slider 1/3 of the way will yield ~10
    /// - Moving it 2/3 of the way will yield ~100
    /// - The full range covers 3 orders of magnitude evenly
    Logarithmic,
}

impl SliderScale {
    #[inline]
    pub fn is_linear(&self) -> bool {
        matches!(self, SliderScale::Linear)
    }

    #[inline]
    pub fn is_logarithmic(&self) -> bool {
        matches!(self, SliderScale::Logarithmic)
    }
}

/// State of the [`Slider`].
pub struct SliderState {
    min: f32,
    max: f32,
    step: f32,
    value: SliderValue,
    /// When is single value mode, only `end` is used, the start is always 0.0.
    percentage: Range<f32>,
    /// The bounds of the slider after rendered.
    bounds: Bounds<Pixels>,
    scale: SliderScale,
    /// The press or finger that a thumb follows.
    drag: Option<Drag>,
    /// The focus of the range start thumb and of the end thumb. A slider with a
    /// single value uses only the latter.
    focus_handles: [OnceCell<FocusHandle>; 2],
}

/// How far the keyboard or an assistive technology moves a thumb.
#[derive(Clone, Copy)]
enum ThumbMove {
    /// By this many steps, down for a negative number.
    Steps(f32),
    /// By a tenth of the range or one step, whichever is more, times this.
    Pages(f32),
    ToStart,
    ToEnd,
}

/// What moves a thumb.
#[derive(Clone, Copy, PartialEq)]
enum Pointer {
    Mouse,
    /// The position where it started identifies all events of a finger.
    Finger(Point<Pixels>),
}

/// A press that a thumb follows.
#[derive(Clone, Copy)]
struct Drag {
    pointer: Pointer,
    /// Whether the range start thumb follows.
    is_start: bool,
    /// Whether the press was on the thumb and not on the track beside it.
    is_on_thumb: bool,
    /// Both thumbs are in one place, and the first move decides which one follows.
    is_undecided: bool,
    /// How far from the middle of the thumb the press was, as a share of the track. The thumb keeps
    /// that distance, so it doesn't jump.
    offset: f32,
    /// The value from before the press.
    before: SliderValue,
    /// Whether the end of the press is reported. A press on a thumb that goes nowhere isn't.
    is_reported: bool,
}

impl SliderState {
    /// Create a new [`SliderState`].
    pub fn new() -> Self {
        Self {
            min: 0.0,
            max: 100.0,
            step: 1.0,
            value: SliderValue::default(),
            percentage: (0.0..0.0),
            bounds: Bounds::default(),
            scale: SliderScale::default(),
            drag: None,
            focus_handles: Default::default(),
        }
    }

    /// Set the slider minimum. Defaults to 0.0.
    pub fn min(mut self, min: f32) -> Self {
        if self.scale.is_logarithmic() {
            assert!(
                min > 0.0,
                "`min` must be greater than 0 for SliderScale::Logarithmic"
            );
            assert!(
                min < self.max,
                "`min` must be less than `max` for Logarithmic scale"
            );
        }
        self.min = min;
        self.update_thumb_pos();
        self
    }

    /// Set the slider maximum. Defaults to 100.0.
    pub fn max(mut self, max: f32) -> Self {
        if self.scale.is_logarithmic() {
            assert!(
                max > self.min,
                "`max` must be greater than `min` for Logarithmic scale"
            );
        }
        self.max = max;
        self.update_thumb_pos();
        self
    }

    /// Set the step size. Defaults to 1.0. Steps count from the minimum. With a
    /// step of 0 the slider takes any value in its range.
    pub fn step(mut self, step: f32) -> Self {
        self.step = step;
        self
    }

    /// Set the slider scale. Defaults to [`SliderScale::Linear`].
    pub fn scale(mut self, scale: SliderScale) -> Self {
        if scale.is_logarithmic() {
            assert!(
                self.min > 0.0,
                "`min` must be greater than 0 for Logarithmic scale"
            );
            assert!(
                self.max > self.min,
                "`max` must be greater than `min` for Logarithmic scale"
            );
        }
        self.scale = scale;
        self.update_thumb_pos();
        self
    }

    /// Set the initial slider value. Defaults to 0.0.
    pub fn default_value(mut self, value: impl Into<SliderValue>) -> Self {
        self.value = value.into();
        self.update_thumb_pos();
        self
    }

    /// Set the value of the slider.
    pub fn set_value(
        &mut self,
        value: impl Into<SliderValue>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.value = value.into();
        self.update_thumb_pos();
        cx.notify();
    }

    /// Set the range of a slider that is already on screen. The value stays, and
    /// one outside the range puts the thumb at the nearest end.
    pub fn set_range(&mut self, min: f32, max: f32, cx: &mut Context<Self>) {
        if self.scale.is_logarithmic() {
            assert!(
                min > 0.0 && max > min,
                "a logarithmic scale needs a `min` above 0 and below `max`"
            );
        }
        self.min = min;
        self.max = max;
        self.update_thumb_pos();
        cx.notify();
    }

    /// Set the step size of a slider that is already on screen.
    pub fn set_step(&mut self, step: f32, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
    }

    /// The focus of the range start thumb (`is_start`) or of the end thumb,
    /// which is the only one of a slider with a single value.
    pub fn thumb_focus_handle(&self, is_start: bool, cx: &App) -> FocusHandle {
        self.focus_handles[usize::from(!is_start)]
            .get_or_init(|| cx.focus_handle())
            .clone()
    }

    /// Get the value of the slider.
    pub fn value(&self) -> SliderValue {
        self.value
    }

    /// Get the minimum value.
    pub fn min_value(&self) -> f32 {
        self.min
    }

    /// Get the maximum value.
    pub fn max_value(&self) -> f32 {
        self.max
    }

    /// Get the step value.
    pub fn step_value(&self) -> f32 {
        self.step
    }

    /// Converts a value between 0.0 and 1.0 to a value between the minimum and maximum value,
    /// depending on the chosen scale.
    fn percentage_to_value(&self, percentage: f32) -> f32 {
        match self.scale {
            SliderScale::Linear => self.min + (self.max - self.min) * percentage,
            SliderScale::Logarithmic => {
                // The endpoints map to `min` at 0 and `(max / min) * min` at 1.
                // Clamp to correct floating-point error.
                let base = self.max / self.min;
                clamp(base.powf(percentage) * self.min, self.min, self.max)
            }
        }
    }

    /// Converts a value between the minimum and maximum value to a value between 0.0 and 1.0,
    /// depending on the chosen scale.
    fn value_to_percentage(&self, value: f32) -> f32 {
        match self.scale {
            SliderScale::Linear => {
                let range = self.max - self.min;
                if range <= 0.0 {
                    0.0
                } else {
                    (value - self.min) / range
                }
            }
            SliderScale::Logarithmic => {
                let base = self.max / self.min;
                (value / self.min).log(base).clamp(0.0, 1.0)
            }
        }
    }

    fn update_thumb_pos(&mut self) {
        match self.value {
            SliderValue::Single(value) => {
                let percentage = self.value_to_percentage(clamp(value, self.min, self.max));
                self.percentage = 0.0..percentage;
            }
            SliderValue::Range(start, end) => {
                let clamped_start = clamp(start, self.min, self.max);
                let clamped_end = clamp(end, self.min, self.max);
                self.percentage =
                    self.value_to_percentage(clamped_start)..self.value_to_percentage(clamped_end);
            }
        }
    }

    /// Returns the step nearest to `value`, counted from the minimum.
    fn snap(&self, value: f32) -> f32 {
        let value = clamp(value, self.min, self.max);
        let (min, max, step) = (decimal(self.min), decimal(self.max), decimal(self.step));
        if step.is_nan() || step <= 0. || step.is_infinite() {
            return value;
        }
        // (15 is the 150th step of 0.1, though dividing the two gives a little
        // less for some steps.)
        let last = ((max - min) / step + 1e-6).floor().max(0.);
        let steps = ((decimal(value) - min) / step).round().min(last);
        let snapped = min + steps * step;
        clamp(snapped as f32, self.min, self.max)
    }

    /// Moves a thumb with the keyboard or an assistive technology.
    fn move_thumb(&mut self, is_start: bool, to: ThumbMove, cx: &mut Context<Self>) {
        if self.drag.is_some() {
            return;
        }
        let before = self.value;
        let at = if is_start {
            before.start()
        } else {
            before.end()
        };
        let at = clamp(at, self.min, self.max);
        let page = ((self.max - self.min) / 10.).max(self.step);
        let value = self.snap(match to {
            ThumbMove::Steps(steps) if self.step > 0. => at + steps * self.step,
            // Without steps, by a hundredth of the range.
            ThumbMove::Steps(steps) => at + steps * (self.max - self.min) / 100.,
            ThumbMove::Pages(pages) => at + pages * page,
            ThumbMove::ToStart => self.min,
            ThumbMove::ToEnd => self.max,
        });
        if is_start {
            self.value.set_start(value);
        } else {
            self.value.set_end(value);
        }
        if self.value == before {
            return;
        }
        self.update_thumb_pos();
        cx.emit(SliderEvent::Change(self.value));
        cx.emit(SliderEvent::Release(self.value));
        cx.notify();
    }

    /// Returns where `position` is on the track, below 0 and above 1 past its ends. `None` if the
    /// slider isn't laid out yet, or is squeezed to nothing.
    fn share_at(&self, axis: Axis, position: Point<Pixels>) -> Option<f32> {
        let length = self.bounds.size.along(axis);
        let along = if axis.is_horizontal() {
            position.x - self.bounds.left()
        } else {
            self.bounds.bottom() - position.y
        };
        (length > px(0.)).then(|| along / length)
    }

    /// Starts a drag with a press on a thumb (`Some` with whether it's the range start) or on the
    /// track beside it, which brings the nearest thumb there.
    fn press(
        &mut self,
        pointer: Pointer,
        axis: Axis,
        position: Point<Pixels>,
        on_thumb: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The end of the last one never came.
        self.end_drag(cx);
        let Some(share) = self.share_at(axis, position) else {
            return;
        };
        let is_range = self.value.is_range();
        let Range { start, end } = self.percentage;
        let is_start = is_range && on_thumb.unwrap_or(share < (start + end) / 2.);
        let thumb = if is_start { start } else { end };
        self.drag = Some(Drag {
            pointer,
            is_start,
            is_on_thumb: on_thumb.is_some(),
            is_undecided: is_range && on_thumb.is_some() && start == end,
            offset: on_thumb.map_or(0., |_| share - thumb),
            before: self.value,
            is_reported: false,
        });
        self.thumb_focus_handle(is_start, cx).focus(window, cx);
        if on_thumb.is_none() {
            self.follow(pointer, axis, position, window, cx);
        }
        cx.notify();
    }

    /// Moves the thumb that follows `pointer`.
    fn follow(
        &mut self,
        pointer: Pointer,
        axis: Axis,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(share) = self.share_at(axis, position) else {
            return;
        };
        let percentage = self.percentage.clone();
        let Some(drag) = self.drag.as_mut().filter(|drag| drag.pointer == pointer) else {
            return;
        };
        drag.is_reported = true;
        let share = (share - drag.offset).clamp(0., 1.);
        let mut drag = *drag;
        let to = self.snap(self.percentage_to_value(share));
        if drag.is_undecided {
            if self.snap(self.percentage_to_value(percentage.end)) == to {
                return;
            }
            drag.is_undecided = false;
            drag.is_start = share < percentage.end;
            self.drag = Some(drag);
            self.thumb_focus_handle(drag.is_start, cx).focus(window, cx);
            cx.notify();
        }
        let mut value = self.value;
        if drag.is_start {
            value.set_start(to);
        } else {
            value.set_end(to);
        }
        self.change(value, cx);
    }

    /// Puts the thumb at the step and not at the pointer beside it, and reports a new value.
    fn change(&mut self, value: SliderValue, cx: &mut Context<Self>) {
        if self.value != value {
            self.value = value;
            self.update_thumb_pos();
            cx.emit(SliderEvent::Change(value));
            cx.notify();
        }
    }

    fn end_mouse_drag(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_some_and(|drag| drag.pointer == Pointer::Mouse) {
            self.end_drag(cx);
        }
    }

    /// The pointer let go.
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.take() {
            if drag.is_reported {
                cx.emit(SliderEvent::Release(self.value));
            }
            cx.notify();
        }
    }

    /// Puts back the value from before the drag.
    fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.drag.take() {
            self.change(drag.before, cx);
            cx.notify();
        }
    }

    /// Whether a pointer moves the range start thumb (`is_start`) or the end thumb.
    #[doc(hidden)]
    pub fn is_thumb_held(&self, is_start: bool) -> bool {
        self.drag.is_some_and(|drag| drag.is_start == is_start)
    }

    /// The same, but only if the press was on the thumb.
    #[doc(hidden)]
    pub fn is_thumb_pressed(&self, is_start: bool) -> bool {
        self.is_thumb_held(is_start) && self.drag.is_some_and(|drag| drag.is_on_thumb)
    }
}

impl Focusable for SliderState {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.thumb_focus_handle(false, cx)
    }
}

/// Gives `element` the role, value, focus, and keys of the range start thumb
/// (`is_start`) or of the end thumb of `state`. A thumb has no use for Enter,
/// so it's left for the dialog around the slider.
fn thumb_control<E: StatefulInteractiveElement + IntoElement>(
    element: E,
    state: &Entity<SliderState>,
    is_start: bool,
    axis: Axis,
    disabled: bool,
    window: &Window,
    cx: &App,
) -> E {
    let slider = state.read(cx);
    let value = slider.value();
    // The other thumb of a range is as far as this one goes.
    let (min, max) = match value {
        SliderValue::Range(start, _) if !is_start => (start, slider.max_value()),
        SliderValue::Range(_, end) => (slider.min_value(), end),
        SliderValue::Single(_) => (slider.min_value(), slider.max_value()),
    };
    let value = if is_start { value.start() } else { value.end() };
    let focus_handle = slider.thumb_focus_handle(is_start, cx);
    let element = element
        .role(Role::Slider)
        .aria_numeric_value(value as f64)
        .aria_min_numeric_value(min as f64)
        .aria_max_numeric_value(max as f64)
        .aria_numeric_value_step(slider.step_value() as f64)
        .aria_orientation(if axis.is_vertical() {
            Orientation::Vertical
        } else {
            Orientation::Horizontal
        });
    if disabled {
        return element;
    }
    let is_held = slider.drag.is_some();
    let mut key_context = field_context(CONTEXT, focus_handle.is_focused(window));
    if is_held {
        key_context.add(HELD);
    }
    let (less, more) = (ThumbMove::Steps(-1.), ThumbMove::Steps(1.));
    let to = |to: ThumbMove| {
        let state = state.clone();
        move |cx: &mut App| state.update(cx, |state, cx| state.move_thumb(is_start, to, cx))
    };
    element
        .key_context(key_context)
        .track_focus(&focus_handle.tab_stop(true))
        .when(is_held, |this| {
            let state = state.clone();
            this.on_action(move |_: &Cancel, _, cx| {
                state.update(cx, |state, cx| state.cancel_drag(cx));
            })
        })
        .map(|this| on_key::<SelectLeft, _>(this, to(less)))
        .map(|this| on_key::<SelectRight, _>(this, to(more)))
        .map(|this| on_key::<SelectDown, _>(this, to(less)))
        .map(|this| on_key::<SelectUp, _>(this, to(more)))
        .map(|this| on_key::<SelectPageDown, _>(this, to(ThumbMove::Pages(-1.))))
        .map(|this| on_key::<SelectPageUp, _>(this, to(ThumbMove::Pages(1.))))
        .map(|this| on_key::<SelectFirst, _>(this, to(ThumbMove::ToStart)))
        .map(|this| on_key::<SelectLast, _>(this, to(ThumbMove::ToEnd)))
        .map(|this| {
            let (less, more) = (to(less), to(more));
            this.on_a11y_action(AccessibleAction::Decrement, move |_, _, cx| less(cx))
                .on_a11y_action(AccessibleAction::Increment, move |_, _, cx| more(cx))
        })
}

fn on_key<A: Action, E: InteractiveElement>(element: E, then: impl Fn(&mut App) + 'static) -> E {
    element.on_action(move |_: &A, _, cx| then(cx))
}

/// Tells GPUI that a drag is under way, so nothing else lights up or is dragged along with the thumb.
/// The thumb follows the pointer from the first move, which is before GPUI's drag begins.
#[derive(Clone)]
struct ThumbDrag;

impl Render for ThumbDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn holds_drags<E: StatefulInteractiveElement>(element: E) -> E {
    element.on_drag(ThumbDrag, |drag, _, _, cx| {
        cx.stop_propagation();
        crate::drag_adjusts(cx);
        cx.new(|_| drag.clone())
    })
}

/// Takes the presses of the track, or of a thumb (`Some` with whether it's the range start).
fn press_area<E: InteractiveElement>(
    element: E,
    state: &Entity<SliderState>,
    axis: Axis,
    on_thumb: Option<bool>,
) -> E {
    let state = state.clone();
    element.on_mouse_down(
        MouseButton::Left,
        move |event: &MouseDownEvent, window, cx| {
            state.update(cx, |state, cx| {
                let position = event.position;
                state.press(Pointer::Mouse, axis, position, on_thumb, window, cx);
            });
            // What's around the slider doesn't take the focus from it.
            window.prevent_default();
            GlobalState::suppress_text_selection(cx);
            if on_thumb.is_some() {
                cx.stop_propagation();
            }
        },
    )
}

/// The same for a finger. GPUI sends its moves as [`TouchDragEvent`]s or scrolls. Like the scrollbar's
/// thumb, this claims those that start here with `prevent_default`.
fn finger_area(
    state: &Entity<SliderState>,
    axis: Axis,
    on_thumb: Option<bool>,
) -> impl IntoElement {
    let state = state.clone();
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                // The hitbox, not the bounds, so a layer covering the slider keeps its own drags.
                if phase.bubble()
                    && event.phase == TouchPhase::Started
                    && !window.default_prevented()
                    && hitbox.is_hovered(window)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                    let (from, to) = (event.start_position, event.position);
                    state.update(cx, |state, cx| {
                        state.press(Pointer::Finger(from), axis, from, on_thumb, window, cx);
                        state.follow(Pointer::Finger(from), axis, to, window, cx);
                    });
                }
            });
        },
    )
    .absolute()
    .size_full()
}

/// Follows the pointer that holds a thumb, wherever it goes.
fn follow_pointer(state: &Entity<SliderState>, axis: Axis, window: &mut Window) {
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.capture() || state.read(cx).drag.is_none() {
                return;
            }
            state.update(cx, |state, cx| match event.pressed_button {
                Some(MouseButton::Left) => {
                    state.follow(Pointer::Mouse, axis, event.position, window, cx);
                }
                // The release went to another window.
                _ => state.end_mouse_drag(cx),
            });
        }
    });
    window.on_mouse_event({
        let state = state.clone();
        move |event: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && event.button == MouseButton::Left {
                state.update(cx, |state, cx| state.end_mouse_drag(cx));
            }
        }
    });
    window.on_mouse_event({
        let state = state.clone();
        move |event: &TouchDragEvent, phase, window, cx| {
            let pointer = Pointer::Finger(event.start_position);
            let holds_thumb = (state.read(cx).drag).is_some_and(|drag| drag.pointer == pointer);
            if !phase.capture() || !holds_thumb {
                return;
            }
            cx.stop_propagation();
            state.update(cx, |state, cx| match event.phase {
                TouchPhase::Started | TouchPhase::Moved => {
                    state.follow(pointer, axis, event.position, window, cx);
                }
                TouchPhase::Ended => state.end_drag(cx),
                // The system took the finger for something else.
                TouchPhase::Cancelled => state.cancel_drag(cx),
            });
        }
    });
}

/// An unstyled slider behavior root.
///
/// Applications provide the track, range, and thumb presentation as children.
/// The arrow keys, Home, End, Page Up, and Page Down move the focused thumb.
/// With a single value, the root itself takes the focus. With a range, each
/// [`SliderThumb`] does.
#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    axis: Axis,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    accessibility_description: Option<SharedString>,
    base: Div,
    children: Vec<AnyElement>,
}

impl Slider {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            disabled: false,
            accessibility_label: None,
            accessibility_description: None,
            base: div(),
            children: Vec::new(),
        }
    }

    /// Sets what a screen reader says after the name and the value, such as a hint.
    pub fn accessibility_description(mut self, description: impl Into<SharedString>) -> Self {
        self.accessibility_description = Some(description.into());
        self
    }

    /// Sets the name exposed to accessibility clients.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn horizontal(mut self) -> Self {
        self.axis = Axis::Horizontal;
        self
    }

    pub fn vertical(mut self) -> Self {
        self.axis = Axis::Vertical;
        self
    }

    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl ParentElement for Slider {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.disabled && self.state.read(cx).drag.is_some() {
            // It hears no more of the pointer. The value stays as it is.
            self.state.update(cx, |state, cx| state.end_drag(cx));
        }
        let entity_id = self.state.entity_id();
        let base = self.base.id(("slider", entity_id)).test_support();
        let base = if self.state.read(cx).value().is_range() {
            base.role(Role::Group)
                .when_some(self.accessibility_label, |this, label| {
                    this.aria_label(label)
                })
        } else {
            thumb_control(
                base,
                &self.state,
                false,
                self.axis,
                self.disabled,
                window,
                cx,
            )
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
        };
        base.when_some(self.accessibility_description, |this, description| {
            this.aria_description(description)
        })
        .children(self.children)
    }
}

/// An unstyled track that records the geometry used to map pointer positions.
#[derive(IntoElement)]
pub struct SliderTrack {
    state: Entity<SliderState>,
    axis: Axis,
    disabled: bool,
    base: Div,
    children: Vec<AnyElement>,
}

impl SliderTrack {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            disabled: false,
            base: div(),
            children: Vec::new(),
        }
    }

    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl ParentElement for SliderTrack {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for SliderTrack {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SliderTrack {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }
}

impl RenderOnce for SliderTrack {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (state, axis) = (self.state, self.axis);
        let base = self.base.id("slider-bar-container").test_support();
        if self.disabled {
            return base.children(self.children);
        }
        // Behind the thumbs, which take their own fingers.
        let finger = finger_area(&state, axis, None);
        let follow = gpui::canvas(|_, _, _| {}, {
            let state = state.clone();
            move |_, _, window, _| follow_pointer(&state, axis, window)
        })
        .absolute()
        .size_0();
        press_area(holds_drags(base), &state, axis, None)
            .child(finger)
            .child(follow)
            .children(self.children)
    }
}

/// An unstyled slider indicator that records the value-mapping bounds.
#[derive(IntoElement)]
pub struct SliderIndicator {
    state: Entity<SliderState>,
    base: Div,
    children: Vec<AnyElement>,
}

impl SliderIndicator {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            base: div(),
            children: Vec::new(),
        }
    }
}

impl ParentElement for SliderIndicator {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for SliderIndicator {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SliderIndicator {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for SliderIndicator {}

impl RenderOnce for SliderIndicator {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base
            .id("slider-bar")
            .children(self.children)
            .on_prepaint({
                let state = self.state;
                move |bounds, _, cx| state.update(cx, |state, _| state.set_bounds(bounds))
            })
    }
}

/// An unstyled draggable slider thumb.
#[derive(IntoElement)]
pub struct SliderThumb {
    state: Entity<SliderState>,
    axis: Axis,
    start: bool,
    disabled: bool,
    accessibility_label: Option<SharedString>,
    base: Div,
    children: Vec<AnyElement>,
}

impl SliderThumb {
    pub fn new(state: &Entity<SliderState>) -> Self {
        Self {
            state: state.clone(),
            axis: Axis::Horizontal,
            start: false,
            disabled: false,
            accessibility_label: None,
            base: div(),
            children: Vec::new(),
        }
    }

    /// Sets the name a range's thumb exposes to accessibility clients. With a
    /// single value, the [`Slider`] has the name.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }
    pub fn start(mut self, start: bool) -> Self {
        self.start = start;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl ParentElement for SliderThumb {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for SliderThumb {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for SliderThumb {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for SliderThumb {}

impl RenderOnce for SliderThumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (state, axis, start) = (self.state, self.axis, self.start);
        let base = self.base.id(("slider-thumb", start as u32)).test_support();
        let base = if state.read(cx).value().is_range() {
            thumb_control(base, &state, start, axis, self.disabled, window, cx)
                .when_some(self.accessibility_label, |this, label| {
                    this.aria_label(label)
                })
        } else {
            base
        };
        base.children(self.children).when(!self.disabled, |this| {
            press_area(holds_drags(this), &state, axis, Some(start)).child(finger_area(
                &state,
                axis,
                Some(start),
            ))
        })
    }
}

impl EventEmitter<SliderEvent> for SliderState {}

impl SliderState {
    #[doc(hidden)]
    pub fn percentage(&self) -> Range<f32> {
        self.percentage.clone()
    }

    #[doc(hidden)]
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    #[doc(hidden)]
    pub fn set_bounds(&mut self, bounds: Bounds<Pixels>) {
        self.bounds = bounds;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_value_conversions_and_clamping_are_preserved() {
        assert_eq!(SliderValue::from(5.), SliderValue::Single(5.));
        assert_eq!(SliderValue::from((2., 8.)), SliderValue::Range(2., 8.));
        assert_eq!(SliderValue::from(2.0..8.0), SliderValue::Range(2., 8.));
        assert_eq!(
            SliderValue::Range(-1., 12.).clamp(0., 10.),
            SliderValue::Range(0., 10.)
        );
    }

    #[test]
    fn legacy_linear_state_keeps_percentage_and_range_ordering() {
        let state = SliderState::new()
            .min(0.)
            .max(200.)
            .default_value((50., 150.));
        assert_eq!(state.value(), SliderValue::Range(50., 150.));
        assert_eq!(state.percentage(), 0.25..0.75);
    }

    #[test]
    fn a_range_is_set_in_any_order() {
        for state in [
            SliderState::new().min(500.).max(2250.).default_value(1375.),
            SliderState::new().default_value(1375.).max(2250.).min(500.),
            SliderState::new().max(-5.).min(-20.).default_value(-12.5),
            SliderState::new().min(-20.).max(-5.).default_value(-12.5),
        ] {
            assert_eq!(state.percentage(), 0.0..0.5);
        }
    }

    #[test]
    fn a_minimum_above_the_maximum_holds_only_the_minimum() {
        for (min, max) in [(10., 5.), (5., 5.)] {
            let state = SliderState::new().min(min).max(max).default_value(7.);
            assert_eq!(state.percentage(), 0.0..0.0);
            assert_eq!(state.snap(7.), min);
            assert_eq!(
                SliderValue::Single(7.).clamp(min, max),
                SliderValue::Single(min)
            );
        }
    }

    #[test]
    fn legacy_logarithmic_state_keeps_mapping() {
        let state = SliderState::new()
            .min(1.)
            .max(1000.)
            .scale(SliderScale::Logarithmic)
            .default_value(10.);
        let percentage = state.percentage().end;
        assert!((percentage - (1. / 3.)).abs() < 0.0001);
    }

    #[test]
    #[should_panic(expected = "`min` must be greater than 0")]
    fn legacy_logarithmic_validation_is_preserved() {
        let _ = SliderState::new().scale(SliderScale::Logarithmic);
    }
}
