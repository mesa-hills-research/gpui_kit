use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, Div, ElementId, InteractiveElement, Interactivity, IntoElement,
    KeyBinding, ParentElement, RenderOnce, Role, Stateful, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, accesskit, div, prelude::FluentBuilder as _,
};
use smallvec::SmallVec;

use crate::{
    RovingFocus, RovingStep, StyledExt as _, TestSupportExt as _,
    actions::{SelectDown, SelectLeft, SelectRight, SelectUp},
    is_key_repeat,
};

const CONTEXT: &str = "RadioGroup";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
    ]);
}

type ChooseHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// An unstyled container for a set of radio elements.
///
/// The group is one Tab stop once it has [`RadioGroup::roving_focus`], and the arrow keys then choose
/// the next or previous radio.
#[derive(IntoElement)]
pub struct RadioGroup {
    base: crate::ObservedElement<Stateful<Div>>,
    style: StyleRefinement,
    axis: Axis,
    children: SmallVec<[AnyElement; 4]>,
    roving_focus: Option<(RovingFocus, ChooseHandler)>,
}

impl RadioGroup {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            base: div().id(id.into()).test_support(),
            style: StyleRefinement::default(),
            axis: Axis::Vertical,
            children: SmallVec::new(),
            roving_focus: None,
        }
    }

    /// Lets the arrow keys move `focus` among the radios. `on_choose` gets the index of the radio that
    /// has it then, which the application should check. Give each radio its handle from `focus` with
    /// [`Radio::track_focus`](crate::Radio::track_focus), and make only the one at
    /// [`RovingFocus::tab_stop_index`] a Tab stop.
    pub fn roving_focus(
        mut self,
        focus: &RovingFocus,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.roving_focus = Some((focus.clone(), Rc::new(on_choose)));
        self
    }

    /// Sets the semantic axis of the group.
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }
}

fn on_step(
    focus: &RovingFocus,
    step: RovingStep,
    on_choose: &ChooseHandler,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let (focus, on_choose) = (focus.clone(), on_choose.clone());
    move |window, cx| {
        // A radio's label can have a field in it, whose keys are its own.
        let Some(from) = focus.focused_index(window) else {
            return cx.propagate();
        };
        let Some(to) = focus.step_from(from, step).filter(|to| *to != from) else {
            return;
        };
        // A held arrow stops at the end, as in a list.
        let goes_around = (step == RovingStep::Next) != (to > from);
        if !(goes_around && is_key_repeat(cx)) && focus.focus(to, window, cx) {
            on_choose(to, window, cx);
        }
    }
}

impl Styled for RadioGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for RadioGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for RadioGroup {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for RadioGroup {}

impl RenderOnce for RadioGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base
            .role(Role::RadioGroup)
            .aria_orientation(match self.axis {
                Axis::Horizontal => accesskit::Orientation::Horizontal,
                Axis::Vertical => accesskit::Orientation::Vertical,
            })
            .when_some(self.roving_focus, |this, (focus, on_choose)| {
                let previous = Rc::new(on_step(&focus, RovingStep::Previous, &on_choose));
                let next = Rc::new(on_step(&focus, RovingStep::Next, &on_choose));
                let (up, down) = (previous.clone(), next.clone());
                this.key_context(CONTEXT)
                    .on_action(move |_: &SelectUp, window, cx| up(window, cx))
                    .on_action(move |_: &SelectLeft, window, cx| previous(window, cx))
                    .on_action(move |_: &SelectDown, window, cx| down(window, cx))
                    .on_action(move |_: &SelectRight, window, cx| next(window, cx))
            })
            .children(self.children)
            .refine_style(&self.style)
    }
}
