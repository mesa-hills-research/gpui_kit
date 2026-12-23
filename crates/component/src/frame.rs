//! The corners of a frame, for what fills it up to its edges. GPUI clips to a rectangle, so the square corner
//! of a fill would stick out of a round one.

use std::cell::Cell;

use gpui::{Corners, IntoElement, Pixels, px};

use crate::scoped::scoped;

thread_local! {
    static CORNERS: Cell<Corners<Pixels>> = Cell::default();
}

/// The corners that the element being rendered has to follow if it fills its place. They're 0 where it
/// isn't at a round corner.
pub(crate) fn frame_corners() -> Corners<Pixels> {
    CORNERS.get()
}

/// Lays `element` out as something that fills a frame with these corners on the inside.
pub(crate) fn fills_frame(element: impl IntoElement, corners: Corners<Pixels>) -> impl IntoElement {
    scoped(element, move |layout| {
        let outer = CORNERS.replace(corners);
        layout();
        CORNERS.set(outer);
    })
}

/// The corners of a part of a frame, whose parts stand below each other.
pub(crate) fn corners_of_part(
    frame: Corners<Pixels>,
    is_first: bool,
    is_last: bool,
) -> Corners<Pixels> {
    let square = px(0.);
    let (top_left, top_right) = match is_first {
        true => (frame.top_left, frame.top_right),
        false => (square, square),
    };
    let (bottom_left, bottom_right) = match is_last {
        true => (frame.bottom_left, frame.bottom_right),
        false => (square, square),
    };
    Corners {
        top_left,
        top_right,
        bottom_right,
        bottom_left,
    }
}
