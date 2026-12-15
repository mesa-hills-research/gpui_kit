//! The script assembles and styles all four parts of a slider:
//!
//! * `Slider` supplies the role, announces the value, and handles releases.
//! * `SliderTrack` handles presses and drags.
//! * `SliderIndicator` records the bounds in `on_prepaint` with
//!   `SliderState::set_bounds`. Base maps pointer positions to values using
//!   these bounds.
//! * `SliderThumb` handles its own drag.
//!
//! # Positioning the thumb and fill
//!
//! GPUI drag listeners update `SliderState` without asking the script to
//! render again. A position stored in the snapshot would stay fixed while the
//! announced value changed. Instead the shell uses `SliderState::percentage()`
//! to position the thumb and the fill on each frame.
//!
//! Base has no separate component for the fill. In `gpui-component` it is a
//! `div` inside the indicator. We cannot reposition a child that has already
//! become an `AnyElement`, so the script supplies `range_style` and the shell
//! builds the fill at the current position.
//!
//! # Missing indicators
//!
//! Without an indicator the bounds stay at `Bounds::default()`.
//! `update_value_by_position` then divides by zero and produces a `NaN`
//! percentage. The slider looks usable but cannot move.
//! [`warn_without_indicator`] checks the subtree while the description is
//! still available.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Axis, IntoElement as _, Position, Refineable as _, StyleRefinement,
    Styled as _, div, relative,
};
use gpui_base::{Slider, SliderIndicator, SliderThumb, SliderTrack};

use crate::{
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{
        Behavior, Children, StateStyles, finish, warn_ignored_key, warn_unhonoured_a11y,
        with_active_and_focus, with_hover,
    },
    spec::{Component, SpecArena, SpecId, SpecNode},
};

/// Warns if the slider subtree has no indicator for this state. Call this from
/// `materialize_node` while the arena and node id are available. The
/// [`slider`] builder receives neither.
pub(in crate::materialize) fn warn_without_indicator(
    arena: &SpecArena,
    node: SpecId,
    handle: EntityHandle,
) {
    if records_bounds(arena, node, handle) {
        return;
    }
    tracing::warn!(
        "this Slider has no SliderIndicator under it, so nothing records the box pointer \
         positions are measured against: pressing or dragging it divides by a zero-sized box \
         and leaves the value stuck, with nothing on screen to say so. Nest a SliderIndicator \
         built from the same state inside the SliderTrack"
    );
}

/// Builds the root that announces the value and handles releases. It uses the
/// state's identity and ignores `id()`.
pub(in crate::materialize) fn slider(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Slider");
    // The root supplies `Role::Slider`, the current value and range, the
    // orientation, and actions to increment and decrement the value.
    // Scripts can't override the accessibility node.
    warn_unhonoured_a11y(&behavior, "Slider", &[]);
    let Some(state) = runtime.entities().slider(handle) else {
        tracing::error!("slider handle {handle} is no longer live");
        return div().into_any_element();
    };

    // The root renders a plain `Div` that can't apply state styles.
    warn_unstateful(&states, "Slider", "SliderTrack");

    let slider = Slider::new(&state)
        .axis(axis(&behavior))
        .disabled(behavior.disabled);
    finish(slider, refinement, children)
}

/// The press and drag surface. It records nothing and draws nothing.
pub(in crate::materialize) fn slider_track(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "SliderTrack");
    warn_unhonoured_a11y(&behavior, "SliderTrack", &[]);
    let Some(state) = runtime.entities().slider(handle) else {
        tracing::error!("slider handle {handle} is no longer live");
        return div().into_any_element();
    };

    // `SliderTrack` supports hover. Active and focus styles require an element
    // ID it doesn't have.
    if states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "`active` and `focus` styles on a SliderTrack are ignored: it has no stable element \
             identity of its own. Put them on the SliderIndicator inside it"
        );
    }

    let track = SliderTrack::new(&state)
        .axis(axis(&behavior))
        .disabled(behavior.disabled);
    let track = with_hover(track, &states);
    finish(track, refinement, children)
}

/// Builds the groove and records the bounds used to interpret pointer
/// positions. The indicator must span the full travel of the slider. Only the
/// fill should scale with the value.
pub(in crate::materialize) fn slider_indicator(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    cx: &App,
) -> AnyElement {
    warn_ignored_key(&behavior, "SliderIndicator");
    warn_unhonoured_a11y(&behavior, "SliderIndicator", &[]);
    let Some(state) = runtime.entities().slider(handle) else {
        tracing::error!("slider handle {handle} is no longer live");
        return div().into_any_element();
    };

    let percentage = state.read(cx).percentage();
    let indicator = SliderIndicator::new(&state);
    let indicator = with_hover(indicator, &states);
    let indicator = with_active_and_focus(indicator, &states);

    // Insert the fill first so nested thumbs paint over it.
    let mut all: Children = Children::new();
    if let Some(fill) = behavior.range_style.clone() {
        let mut element = div();
        element.style().refine(&fill);
        span(
            element.style(),
            axis(&behavior),
            percentage.start,
            percentage.end,
        );
        all.push(element.into_any_element());
    }
    all.extend(children);
    finish(indicator, refinement, all)
}

/// Positions the thumb from the current state. Unlike the other three parts,
/// it accepts `id()`. The two thumbs of a range slider share a state handle
/// and need separate ids for motion.
pub(in crate::materialize) fn slider_thumb(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    mut refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    cx: &App,
) -> AnyElement {
    warn_unhonoured_a11y(&behavior, "SliderThumb", &[]);
    let Some(state) = runtime.entities().slider(handle) else {
        tracing::error!("slider handle {handle} is no longer live");
        return div().into_any_element();
    };

    let percentage = state.read(cx).percentage();
    let along = if behavior.start {
        percentage.start
    } else {
        percentage.end
    };
    pin(&mut refinement, axis(&behavior), along);

    let thumb = SliderThumb::new(&state)
        .axis(axis(&behavior))
        .start(behavior.start)
        .disabled(behavior.disabled);
    let thumb = with_hover(thumb, &states);
    let thumb = with_active_and_focus(thumb, &states);
    finish(thumb, refinement, children)
}

/// Returns the axis for one slider part. Each defaults to horizontal. Set the
/// axis on all four parts for a vertical slider.
fn axis(behavior: &Behavior) -> Axis {
    behavior.axis.unwrap_or(Axis::Horizontal)
}

/// Sizes and positions the fill between two percentages along the slider axis.
/// Fill the cross axis only if the script left it unspecified. This lets the
/// fill be thinner than the groove.
///
/// A vertical slider increases upward, so the range starts at the bottom
/// inset.
fn span(refinement: &mut StyleRefinement, axis: Axis, start: f32, end: f32) {
    refinement.position = Some(Position::Absolute);
    match axis {
        Axis::Horizontal => {
            refinement.inset.left = Some(relative(start).into());
            refinement.inset.right = Some(relative(1. - end).into());
            if refinement.size.height.is_none() {
                refinement.size.height = Some(relative(1.).into());
            }
        }
        Axis::Vertical => {
            refinement.inset.bottom = Some(relative(start).into());
            refinement.inset.top = Some(relative(1. - end).into());
            if refinement.size.width.is_none() {
                refinement.size.width = Some(relative(1.).into());
            }
        }
    }
}

/// Positions a thumb at a percentage of the parent's size along one axis. The
/// thumb has its own size, so set only the near inset. Clear the far inset to
/// avoid conflicting constraints from styles like `right(...)`.
fn pin(refinement: &mut StyleRefinement, axis: Axis, along: f32) {
    refinement.position = Some(Position::Absolute);
    match axis {
        Axis::Horizontal => {
            refinement.inset.left = Some(relative(along).into());
            refinement.inset.right = None;
        }
        Axis::Vertical => {
            refinement.inset.bottom = Some(relative(along).into());
            refinement.inset.top = None;
        }
    }
}

/// Reports state styles on a part that cannot carry any.
fn warn_unstateful(states: &StateStyles, component: &str, instead: &str) {
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a {component} are ignored: it is not an interactive element. Put \
             them on the {instead} inside it"
        );
    }
}

/// Returns whether an ordinary descendant is a `SliderIndicator` for this
/// state. An indicator for another state records bounds for a different
/// slider. Ignore slots because the receiving component chooses where to draw
/// them and no supported slot holds slider parts.
fn records_bounds(arena: &SpecArena, node: SpecId, handle: EntityHandle) -> bool {
    let Some(node) = arena.node(node) else {
        return false;
    };
    node.children().iter().any(|child| {
        matches!(
            arena.node(*child).and_then(SpecNode::component),
            Some(Component::SliderIndicator(found)) if *found == handle
        ) || records_bounds(arena, *child, handle)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Look inside the track for an indicator bound to this slider's state.
    /// Another slider's indicator can't record its bounds.
    #[test]
    fn a_slider_without_its_own_indicator_is_detected() {
        // Build from the leaves up. After a node is attached it can't take
        // more children.
        let slider = |indicator: Option<EntityHandle>| {
            let mut arena = SpecArena::new();
            let track = arena.push(Component::SliderTrack(7));
            if let Some(handle) = indicator {
                let indicator = arena.push(Component::SliderIndicator(handle));
                arena.attach(track, indicator).unwrap();
            }
            let root = arena.push(Component::Slider(7));
            arena.attach(root, track).unwrap();
            records_bounds(&arena, root, 7)
        };

        assert!(!slider(None), "a track alone records nothing");
        assert!(
            !slider(Some(9)),
            "another slider's indicator records another slider's bounds, which \
             leaves this one exactly as stuck"
        );
        assert!(slider(Some(7)));
    }

    /// The thumb sits at one end of the fill.
    #[test]
    fn geometry_is_written_along_the_axis_the_part_was_given() {
        let mut horizontal = StyleRefinement::default();
        span(&mut horizontal, Axis::Horizontal, 0.25, 0.75);
        assert_eq!(horizontal.position, Some(Position::Absolute));
        assert_eq!(horizontal.inset.left, Some(relative(0.25).into()));
        assert_eq!(horizontal.inset.right, Some(relative(0.25).into()));
        assert_eq!(horizontal.size.height, Some(relative(1.).into()));
        assert_eq!(horizontal.inset.top, None);

        // Keep the specified thickness but replace both insets along the axis.
        let mut declared = StyleRefinement::default();
        declared.size.height = Some(gpui::px(4.).into());
        declared.inset.left = Some(relative(0.9).into());
        span(&mut declared, Axis::Horizontal, 0.0, 0.5);
        assert_eq!(declared.size.height, Some(gpui::px(4.).into()));
        assert_eq!(declared.inset.left, Some(relative(0.0).into()));

        // A vertical slider fills from the bottom.
        let mut vertical = StyleRefinement::default();
        span(&mut vertical, Axis::Vertical, 0.25, 0.75);
        assert_eq!(vertical.inset.bottom, Some(relative(0.25).into()));
        assert_eq!(vertical.inset.top, Some(relative(0.25).into()));
        assert_eq!(vertical.size.width, Some(relative(1.).into()));

        // The thumb has its own width. Setting both insets would overconstrain
        // it, so clear the far inset.
        let mut thumb = StyleRefinement::default();
        thumb.inset.right = Some(relative(0.1).into());
        pin(&mut thumb, Axis::Horizontal, 0.4);
        assert_eq!(thumb.position, Some(Position::Absolute));
        assert_eq!(thumb.inset.left, Some(relative(0.4).into()));
        assert_eq!(thumb.inset.right, None);
    }
}
