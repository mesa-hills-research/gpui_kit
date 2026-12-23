//! Hands the focus on in a group when the attachment that has it goes away.

use std::cell::RefCell;

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, Entity, FocusHandle, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Window,
};

/// The remove controls of a group, in the order of its attachments.
#[derive(Default)]
pub(super) struct RemoveControls(Vec<FocusHandle>);

thread_local! {
    /// The controls of the group that's being laid out.
    static CURRENT: RefCell<Option<Entity<RemoveControls>>> = const { RefCell::new(None) };
}

/// Adds the remove control of an attachment to the group around it, if there's one.
pub(super) fn join_group(control: &FocusHandle, cx: &mut App) {
    if let Some(controls) = CURRENT.with_borrow(Clone::clone) {
        controls.update(cx, |controls, _| controls.0.push(control.clone()));
    }
}

/// The row of a group. Its attachments are laid out inside it, which is when they join the group.
pub(super) struct GroupFocus {
    controls: Entity<RemoveControls>,
    row: AnyElement,
}

impl GroupFocus {
    pub(super) fn new(controls: Entity<RemoveControls>, row: impl IntoElement) -> Self {
        Self {
            controls,
            row: row.into_any_element(),
        }
    }
}

impl IntoElement for GroupFocus {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for GroupFocus {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let before = self
            .controls
            .update(cx, |controls, _| std::mem::take(&mut controls.0));
        let outer = CURRENT.replace(Some(self.controls.clone()));
        let layout = self.row.request_layout(window, cx);
        CURRENT.set(outer);

        let controls = &self.controls.read(cx).0;
        if let Some(ix) = before.iter().position(|control| control.is_focused(window))
            && !controls.contains(&before[ix])
            && let Some(next) = controls.get(ix).or(controls.last()).cloned()
        {
            window.defer(cx, move |window, cx| next.focus(window, cx));
        }
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.row.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.row.paint(window, cx);
    }
}
