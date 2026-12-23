use std::ops::Range;

use gpui::{
    App, Bounds, Edges, Hitbox, HitboxBehavior, InputEvent, IntoElement, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollHandle, Styled, Window, canvas, point, px,
};

/// Gives the space beside the controls in a row to the nearest one. The pointer acts there as it does
/// at the control's edge, so the control lights up and takes the press by itself.
///
/// `row` tracks the element with the controls, which are its children at `controls`. `room` is how much of
/// a child is beside the control in it, at the left and at the right. `reach` is how far from a control its
/// space goes.
///
/// Put this before the controls, in the row or in an element around it. It has to hear of a release
/// first, because a control forgets its press when it hears of one beside it.
pub(crate) fn fill_gaps(
    row: &ScrollHandle,
    controls: Range<usize>,
    room: Pixels,
    reach: Pixels,
) -> impl IntoElement + Styled + use<> {
    let row = row.clone();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            redirect::<MouseMoveEvent>(&row, controls.clone(), room, reach, &hitbox, window);
            redirect::<MouseDownEvent>(&row, controls.clone(), room, reach, &hitbox, window);
            redirect::<MouseUpEvent>(&row, controls.clone(), room, reach, &hitbox, window);
        },
    )
    .absolute()
    .inset_0()
}

/// The bounds of a control that has `room` at its left and at its right.
pub(crate) fn without_room(bounds: Bounds<Pixels>, room: Pixels) -> Bounds<Pixels> {
    bounds.extend(Edges {
        left: -room,
        right: -room,
        ..Default::default()
    })
}

/// A mouse event that can come from another place.
trait Placed: InputEvent + gpui::MouseEvent + Clone + 'static {
    fn position(&mut self) -> &mut Point<Pixels>;
}

impl Placed for MouseMoveEvent {
    fn position(&mut self) -> &mut Point<Pixels> {
        &mut self.position
    }
}

impl Placed for MouseDownEvent {
    fn position(&mut self) -> &mut Point<Pixels> {
        &mut self.position
    }
}

impl Placed for MouseUpEvent {
    fn position(&mut self) -> &mut Point<Pixels> {
        &mut self.position
    }
}

/// Sends an event in the space beside a control again, from the control's edge.
fn redirect<E: Placed>(
    row: &ScrollHandle,
    controls: Range<usize>,
    room: Pixels,
    reach: Pixels,
    hitbox: &Hitbox,
    window: &mut Window,
) {
    let (row, hitbox) = (row.clone(), hitbox.clone());
    window.on_mouse_event(move |event: &E, phase, window: &mut Window, cx: &mut App| {
        if !phase.capture() || !hitbox.is_hovered(window) || cx.has_active_drag() {
            return;
        }
        let mut event = event.clone();
        let offset = row.offset();
        let controls = (controls.clone())
            .filter_map(|ix| Some(without_room(row.bounds_for_item(ix)? + offset, room)));
        let Some(position) = nearest_edge(controls, *event.position(), reach) else {
            return;
        };
        *event.position() = position;
        cx.stop_propagation();
        window.defer(cx, move |window, cx| {
            window.dispatch_event(event.to_platform_input(), cx);
        });
    });
}

/// The place on the edge of the nearest control, if `position` is beside one and not farther away than
/// `reach`. A place halfway between two controls belongs to the later one.
fn nearest_edge(
    controls: impl Iterator<Item = Bounds<Pixels>>,
    position: Point<Pixels>,
    reach: Pixels,
) -> Option<Point<Pixels>> {
    let away = |from: Pixels, to: Pixels, place: Pixels| (from - place).max(place - to).max(px(0.));
    let mut nearest = None;
    // A spacer can have no height.
    let has_size = |bounds: &Bounds<Pixels>| bounds.size.width.min(bounds.size.height) > px(1.);
    for bounds in controls.filter(has_size) {
        let x = away(bounds.left(), bounds.right(), position.x);
        let y = away(bounds.top(), bounds.bottom(), position.y);
        if bounds.contains(&position) {
            return None;
        }
        let is_nearer = nearest.is_none_or(|(least, _)| x <= least);
        if is_nearer && x <= reach && y <= reach {
            nearest = Some((x, bounds));
        }
    }
    let (_, bounds) = nearest?;
    // Half a pixel in, so rounding keeps it on the control.
    let inside = px(0.5);
    Some(point(
        position
            .x
            .clamp(bounds.left() + inside, bounds.right() - inside),
        position
            .y
            .clamp(bounds.top() + inside, bounds.bottom() - inside),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn a_place_beside_a_control_goes_to_its_edge() {
        let control = |x: f32| Bounds::new(point(px(x), px(4.)), size(px(24.), px(24.)));
        let spacer = Bounds::new(point(px(60.), px(16.)), size(px(30.), px(0.)));
        let controls = [control(4.), control(32.), spacer, control(100.)];
        let edge = |x: f32, y: f32| {
            let place = nearest_edge(controls.into_iter(), point(px(x), px(y)), px(4.));
            place.map(|place| (f32::from(place.x), f32::from(place.y)))
        };
        // Between the first two, which are 4 px apart.
        assert_eq!(edge(29., 10.), Some((27.5, 10.)));
        assert_eq!(edge(30., 10.), Some((32.5, 10.)));
        // In the padding.
        assert_eq!(edge(1., 1.), Some((4.5, 4.5)));
        assert_eq!(edge(40., 30.), Some((40., 27.5)));
        // On a control, and too far from any.
        assert_eq!(edge(10., 10.), None);
        assert_eq!(edge(80., 10.), None);
        assert_eq!(edge(80., 16.), None);
        assert_eq!(edge(129., 10.), None);
    }
}
