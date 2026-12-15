//! Touch selection geometry shared by the input engine and window text
//! selection.
//!
//! A long press selects text. A finger can't hover an I-beam or right-click, so
//! the user needs a handle at each end to adjust the selection and an edit menu
//! alongside it.
//!
//! Base handles the gesture, handle drags, and menu lifecycle. This module
//! supplies the geometry the styled layer needs to draw the handles and menu
//! and choose the size of each handle's touch target.

use gpui::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};

/// One end of a selection, as a touch handle grabs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SelectionEdge {
    /// The end before the first selected character.
    Start,
    /// The end after the last selected character.
    End,
}

impl SelectionEdge {
    /// The end that stays put while this one is dragged.
    pub const fn opposite(self) -> Self {
        match self {
            Self::Start => Self::End,
            Self::End => Self::Start,
        }
    }
}

/// Where a touch selection's ends are laid out this frame, and what the
/// gesture is doing to them.
///
/// Each end is a caret box at a character boundary in window coordinates. It
/// has zero width and spans one line. For an empty selection both ends coincide
/// at the caret. Only Base builds these boxes. The presentation layer uses them
/// to draw handles and position the edit menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchSelectionSnapshot {
    start: Bounds<Pixels>,
    end: Bounds<Pixels>,
    /// Whether each end is inside its owner's viewport. An end scrolled out
    /// of view keeps its geometry, for the drag that holds the other end,
    /// but gets no handle.
    start_visible: bool,
    end_visible: bool,
    menu_open: bool,
    dragging: Option<SelectionEdge>,
}

impl TouchSelectionSnapshot {
    pub(crate) const fn new(start: Bounds<Pixels>, end: Bounds<Pixels>) -> Self {
        Self {
            start,
            end,
            start_visible: true,
            end_visible: true,
            menu_open: false,
            dragging: None,
        }
    }

    pub(crate) const fn with_edge_visible(mut self, edge: SelectionEdge, visible: bool) -> Self {
        match edge {
            SelectionEdge::Start => self.start_visible = visible,
            SelectionEdge::End => self.end_visible = visible,
        }
        self
    }

    pub(crate) const fn with_menu_open(mut self, menu_open: bool) -> Self {
        self.menu_open = menu_open;
        self
    }

    pub(crate) const fn with_dragging(mut self, dragging: Option<SelectionEdge>) -> Self {
        self.dragging = dragging;
        self
    }

    /// The caret line box before the first selected character.
    pub const fn start(&self) -> Bounds<Pixels> {
        self.start
    }

    /// The caret line box after the last selected character.
    pub const fn end(&self) -> Bounds<Pixels> {
        self.end
    }

    /// The caret line box at the given end.
    pub const fn edge(&self, edge: SelectionEdge) -> Bounds<Pixels> {
        match edge {
            SelectionEdge::Start => self.start,
            SelectionEdge::End => self.end,
        }
    }

    /// Whether this end is visible. Only visible ends get handles and serve as
    /// anchors for the menu.
    pub const fn is_edge_visible(&self, edge: SelectionEdge) -> bool {
        match edge {
            SelectionEdge::Start => self.start_visible,
            SelectionEdge::End => self.end_visible,
        }
    }

    /// Whether the selection is a bare caret, which gets a menu but no handles.
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// The smallest box holding the ends in view, for anchoring the edit
    /// menu. `None` when the whole selection is scrolled away.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        match (self.start_visible, self.end_visible) {
            (true, true) => Some(self.start.union(&self.end)),
            (true, false) => Some(self.start),
            (false, true) => Some(self.end),
            (false, false) => None,
        }
    }

    /// Whether the edit menu is open. It closes while a handle is dragged and
    /// reopens when the drag ends.
    pub const fn is_menu_open(&self) -> bool {
        self.menu_open
    }

    /// The end currently being dragged by its handle.
    pub const fn dragging(&self) -> Option<SelectionEdge> {
        self.dragging
    }
}

/// A handle at one end of a touch selection. A bar follows the caret line with
/// a knob above it at the start and below it at the end.
///
/// Base paints the handle with the selected text so anything covering the text
/// covers the handle too. Its shape is the same on every platform. It uses only
/// the selection color from the styled layer.
pub struct TouchHandle;

impl TouchHandle {
    /// How wide the finger may miss the knob and still take it.
    pub const HIT_SIZE: Pixels = px(44.);
    /// The knob's diameter.
    pub const KNOB_SIZE: Pixels = px(10.);
    /// The bar down the caret line.
    pub const BAR_WIDTH: Pixels = px(2.);
    /// Room the knob takes beyond the line, which an edit menu keeps clear.
    pub const EXTENT: Pixels = px(12.);

    /// The touch target, centered on the caret and reaching out past the knob.
    pub fn hit_bounds(edge: SelectionEdge, caret: Bounds<Pixels>) -> Bounds<Pixels> {
        let top = match edge {
            SelectionEdge::Start => caret.top() - Self::EXTENT,
            SelectionEdge::End => caret.top(),
        };
        Bounds::new(
            point(caret.left() - Self::HIT_SIZE / 2., top),
            size(Self::HIT_SIZE, caret.size.height + Self::EXTENT),
        )
    }

    /// Paints the handle for `edge` on the caret line box `caret`.
    pub fn paint(edge: SelectionEdge, caret: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        let bar = Bounds::new(
            point(caret.left() - Self::BAR_WIDTH / 2., caret.top()),
            size(Self::BAR_WIDTH, caret.size.height),
        );
        let knob_top = match edge {
            SelectionEdge::Start => caret.top() - Self::KNOB_SIZE,
            SelectionEdge::End => caret.bottom(),
        };
        let knob = Bounds::new(
            point(caret.left() - Self::KNOB_SIZE / 2., knob_top),
            size(Self::KNOB_SIZE, Self::KNOB_SIZE),
        );
        window.paint_quad(fill(bar, color));
        window.paint_quad(fill(knob, color).corner_radii(Self::KNOB_SIZE / 2.));
    }
}

/// The caret line box at `position`, for reporting a selection end.
pub(crate) fn caret_line_box(position: Point<Pixels>, line_height: Pixels) -> Bounds<Pixels> {
    Bounds::new(position, size(px(0.), line_height))
}

/// Returns whether the caret line overlaps `viewport` vertically and its x
/// coordinate falls inside the viewport. `Bounds::intersects` would always
/// return false for a zero-width box.
pub(crate) fn caret_in_view(caret: Bounds<Pixels>, viewport: Bounds<Pixels>) -> bool {
    caret.bottom() > viewport.top()
        && caret.top() < viewport.bottom()
        && caret.left() >= viewport.left()
        && caret.left() <= viewport.right()
}

/// Maps a finger to the text position a handle drag selects.
///
/// The user drags a knob above or below the text. Keep the initial offset from
/// the finger to the caret box throughout the drag. The mapped point then moves
/// between lines at their edges just as a pointer does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeDrag {
    edge: SelectionEdge,
    offset: Point<Pixels>,
}

impl EdgeDrag {
    pub(crate) fn begin(edge: SelectionEdge, caret: Bounds<Pixels>, finger: Point<Pixels>) -> Self {
        Self {
            edge,
            offset: caret.center() - finger,
        }
    }

    pub(crate) const fn edge(&self) -> SelectionEdge {
        self.edge
    }

    /// Switches ends when the finger drags one end past the other.
    pub(crate) fn set_edge(&mut self, edge: SelectionEdge) {
        self.edge = edge;
    }

    /// The text position the finger points at.
    pub(crate) fn text_position(&self, finger: Point<Pixels>) -> Point<Pixels> {
        point(finger.x + self.offset.x, finger.y + self.offset.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reports_bounds_and_edges() {
        let start = caret_line_box(point(px(10.), px(20.)), px(16.));
        let end = caret_line_box(point(px(80.), px(52.)), px(16.));
        let snapshot = TouchSelectionSnapshot::new(start, end)
            .with_menu_open(true)
            .with_dragging(Some(SelectionEdge::End));

        assert_eq!(snapshot.edge(SelectionEdge::Start), start);
        assert_eq!(snapshot.edge(SelectionEdge::End), end);
        assert!(!snapshot.is_empty());
        assert!(snapshot.is_menu_open());
        assert_eq!(snapshot.dragging(), Some(SelectionEdge::End));
        assert_eq!(
            snapshot.bounds(),
            Some(Bounds::from_corners(
                point(px(10.), px(20.)),
                point(px(80.), px(68.))
            ))
        );

        let caret = TouchSelectionSnapshot::new(start, start);
        assert!(caret.is_empty());
    }

    #[test]
    fn a_scrolled_away_end_keeps_its_geometry_but_no_handle() {
        let start = caret_line_box(point(px(10.), px(-30.)), px(16.));
        let end = caret_line_box(point(px(80.), px(52.)), px(16.));
        let viewport = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
        assert!(!caret_in_view(start, viewport));
        assert!(caret_in_view(end, viewport));

        let snapshot =
            TouchSelectionSnapshot::new(start, end).with_edge_visible(SelectionEdge::Start, false);
        assert!(!snapshot.is_edge_visible(SelectionEdge::Start));
        assert_eq!(snapshot.edge(SelectionEdge::Start), start);
        assert_eq!(snapshot.bounds(), Some(end));

        let gone = snapshot.with_edge_visible(SelectionEdge::End, false);
        assert_eq!(gone.bounds(), None);
    }

    #[test]
    fn edge_drag_keeps_the_finger_offset() {
        let caret = caret_line_box(point(px(100.), px(40.)), px(20.));
        let drag = EdgeDrag::begin(SelectionEdge::End, caret, point(px(102.), px(72.)));
        assert_eq!(drag.edge(), SelectionEdge::End);
        // The finger started 22px below the caret's center; it stays there.
        assert_eq!(
            drag.text_position(point(px(150.), px(90.))),
            point(px(148.), px(68.))
        );
    }
}
