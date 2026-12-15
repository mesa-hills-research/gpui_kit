//! Pure size arithmetic for resizing one dock (left/right/bottom), and the
//! dock's runtime state (open/collapsible/size/resizing).
//!
//! This module computes dock size limits. `crates/component` draws the resize
//! handle and the collapsed and expanded states.

use gpui::{Bounds, Pixels, Point, px};

use crate::PANEL_MIN_SIZE;

use super::state::DockPlacement;

/// Size calculations for one dock. The caller supplies the area bounds and the
/// opposite dock's size. The original `Dock::resize` read sibling sizes from
/// the application's `DockArea` entity. Base can't access them that way.
#[derive(Clone, Copy, Debug)]
pub struct DockSizing {
    placement: DockPlacement,
    area: Bounds<Pixels>,
    opposite_dock_size: Pixels,
}

impl DockSizing {
    pub fn new(placement: DockPlacement) -> Self {
        Self {
            placement,
            area: Bounds::default(),
            opposite_dock_size: px(0.),
        }
    }

    /// Set the full area bounds (origin and size). Needed whenever the
    /// dock's placement depends on the area's origin, e.g. a bottom dock
    /// measuring from the area's bottom edge.
    pub fn with_area_bounds(mut self, area: Bounds<Pixels>) -> Self {
        self.area = area;
        self
    }

    /// Set only the area's width, leaving its origin and height untouched.
    /// Convenient for left/right dock clamping, which only reads
    /// `area.size.width`.
    pub fn with_area_width(mut self, width: Pixels) -> Self {
        self.area.size.width = width;
        self
    }

    /// Set only the area's height, leaving its origin and width untouched.
    /// Convenient for bottom dock clamping, which only reads
    /// `area.size.height`.
    pub fn with_area_height(mut self, height: Pixels) -> Self {
        self.area.size.height = height;
        self
    }

    /// Sets the opposite dock's size. Left and right docks are opposites. A
    /// bottom dock has no opposite.
    pub fn with_opposite_dock_size(mut self, size: Pixels) -> Self {
        self.opposite_dock_size = size;
        self
    }

    /// Returns the dock size implied by the pointer before clamping.
    ///
    /// `DockPlacement::Center` represents the canvas. It has no dock size or
    /// edge to measure from, so this method returns zero. Both this method and
    /// [`Self::clamp`] accept a public enum that includes `Center`. They handle
    /// it without panicking, as does [`DockPlacement::axis`].
    pub fn size_from_pointer(&self, pointer: Point<Pixels>) -> Pixels {
        match self.placement {
            DockPlacement::Left => pointer.x - self.area.left(),
            DockPlacement::Right => self.area.right() - pointer.x,
            DockPlacement::Bottom => self.area.bottom() - pointer.y,
            DockPlacement::Center => px(0.),
        }
    }

    /// Clamps the size to at least `PANEL_MIN_SIZE` while reserving room for
    /// the opposite dock, if any, and at least `PANEL_MIN_SIZE` for the center.
    /// When the area is too narrow for both minimums, `.max(PANEL_MIN_SIZE)`
    /// keeps the clamp range nonempty.
    ///
    /// `DockPlacement::Center` constrains nothing, so it hands the size back
    /// unchanged. See [`Self::size_from_pointer`] for why that variant is
    /// answered rather than rejected.
    pub fn clamp(&self, size: Pixels) -> Pixels {
        let max_size = match self.placement {
            DockPlacement::Left | DockPlacement::Right => {
                (self.area.size.width - PANEL_MIN_SIZE - self.opposite_dock_size)
                    .max(PANEL_MIN_SIZE)
            }
            DockPlacement::Bottom => (self.area.size.height - PANEL_MIN_SIZE).max(PANEL_MIN_SIZE),
            DockPlacement::Center => return size,
        };
        size.clamp(PANEL_MIN_SIZE, max_size)
    }
}

/// The dock's current size and whether it's open, collapsible, or being resized.
///
/// `DockArea` stores one `Dock` per [`DockPlacement`] alongside a `PaneTree`.
/// The placement is the key and the tree holds the panel content. Neither is
/// stored in `Dock` itself.
#[derive(Clone, Copy, Debug)]
pub struct Dock {
    open: bool,
    collapsible: bool,
    size: Pixels,
    live_size: Option<Pixels>,
    resizing: bool,
}

impl Dock {
    pub fn new(size: Pixels) -> Self {
        Self {
            open: true,
            collapsible: true,
            size,
            live_size: None,
            resizing: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    pub fn is_collapsible(&self) -> bool {
        self.collapsible
    }

    pub fn set_collapsible(&mut self, collapsible: bool) {
        self.collapsible = collapsible;
    }

    pub fn size(&self) -> Pixels {
        self.size
    }

    /// Set the dock's size, never below [`PANEL_MIN_SIZE`].
    ///
    /// `set_size` enforces the minimum because the public
    /// `DockArea::set_dock_size` doesn't clamp the size. A smaller size could
    /// collapse the dock entirely. The skin would clip the resize handle needed
    /// to reopen it and the collapsed size would persist.
    pub fn set_size(&mut self, size: Pixels) {
        self.size = size.max(PANEL_MIN_SIZE);
    }

    /// Temporary size below [`PANEL_MIN_SIZE`] during a drag. This value isn't
    /// saved. Releasing the pointer either closes the dock or sets it to the
    /// minimum.
    pub(crate) fn live_size(&self) -> Option<Pixels> {
        self.live_size
    }

    pub(crate) fn set_live_size(&mut self, size: Option<Pixels>) {
        self.live_size = size;
    }

    pub fn is_resizing(&self) -> bool {
        self.resizing
    }

    pub fn set_resizing(&mut self, resizing: bool) {
        self.resizing = resizing;
    }
}

#[cfg(test)]
mod dock_tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn a_left_dock_cannot_squeeze_past_the_right_dock() {
        let sizing = DockSizing::new(DockPlacement::Left)
            .with_area_width(px(1000.))
            .with_opposite_dock_size(px(300.));

        assert_eq!(
            sizing.clamp(px(900.)),
            px(1000.) - PANEL_MIN_SIZE - px(300.)
        );
    }

    #[test]
    fn a_dock_never_clamps_below_the_minimum() {
        let sizing = DockSizing::new(DockPlacement::Bottom).with_area_height(px(120.));
        assert_eq!(sizing.clamp(px(1.)), PANEL_MIN_SIZE);
    }

    #[test]
    fn a_bottom_dock_measures_from_the_area_bottom() {
        let sizing = DockSizing::new(DockPlacement::Bottom).with_area_bounds(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(800.), px(600.)),
        });

        assert_eq!(
            sizing.size_from_pointer(point(px(400.), px(400.))),
            px(200.)
        );
    }

    #[test]
    fn a_right_dock_measures_from_the_area_right_edge() {
        let sizing = DockSizing::new(DockPlacement::Right).with_area_bounds(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(800.), px(600.)),
        });

        assert_eq!(sizing.size_from_pointer(point(px(500.), px(0.))), px(300.));
    }

    /// `DockArea::set_dock_size` is public and hands its argument straight
    /// here, so without this floor a caller could collapse a dock to nothing
    /// and persist it that way.
    #[test]
    fn a_dock_never_shrinks_below_the_minimum() {
        let mut dock = Dock::new(px(240.));
        dock.set_size(px(1.));
        assert_eq!(dock.size(), PANEL_MIN_SIZE);

        dock.set_size(px(400.));
        assert_eq!(dock.size(), px(400.), "a size above the floor is kept");
    }

    /// Both are `pub` and take a `pub` enum, so a caller can name the center.
    /// Answering it is what keeps a base arithmetic helper from panicking a
    /// desktop application over a value its own type permits.
    #[test]
    fn the_center_placement_is_answered_rather_than_panicking() {
        let sizing = DockSizing::new(DockPlacement::Center).with_area_bounds(Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(800.), px(600.)),
        });

        assert_eq!(sizing.clamp(px(7.)), px(7.), "the center clamps nothing");
        assert_eq!(sizing.size_from_pointer(point(px(400.), px(300.))), px(0.));
    }

    #[test]
    fn dock_state_defaults_to_open_and_collapsible() {
        let dock = Dock::new(px(240.));
        assert!(dock.is_open());
        assert!(dock.is_collapsible());
        assert_eq!(dock.size(), px(240.));
        assert!(!dock.is_resizing());
    }
}
