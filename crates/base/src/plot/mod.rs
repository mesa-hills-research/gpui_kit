//! Unstyled scales, shapes, axes, grids, labels, and the element and hover
//! tracking shared by all [`Plot`] implementations.
//!
//! Colors are always handed in by the caller. A styled layer supplies chart
//! defaults, the tooltip overlay, and hover and appear timing through
//! [`PlotMotion`].
mod appear;
mod axis;
mod element;
mod grid;
mod hover;
pub mod label;
mod path_cache;
pub mod scale;
pub mod shape;

use std::{fmt::Debug, ops::Add, time::Duration};

use gpui::{
    AnyElement, App, Bounds, ElementId, IntoElement, Path, PathBuilder, Pixels, Point, Window,
    point, px,
};

use crate::{Spring, motion::Transition};

pub use appear::{PlotAppear, PlotAppearScope};
#[allow(deprecated)]
pub use axis::AXIS_GAP;
pub use axis::{AxisLabelPlacement, AxisLabelSide, AxisText, PlotAxis, axis_gutter};
pub use element::PlotElement;
pub use grid::Grid;
pub use hover::{PlotHover, TooltipState, hover_progress, is_hover_entering, pointer_spring};
pub use label::PlotLabel;
pub use path_cache::{PathCache, PathCaches, ShapeKey};
pub use scale::PlotValue;

/// Controls how a plot's marks appear on first paint, how the hover effect
/// fades in and out, and which spring moves the pointer toward the hovered
/// datum.
///
/// In Base, all durations default to zero. Marks appear immediately and the
/// hover effect and pointer change instantly. The styled layer supplies the
/// timing through [`crate::PlotTheme`].
#[derive(Clone)]
pub struct PlotMotion {
    pointer: Spring,
    enter: Transition,
    exit: Transition,
    appear: Transition,
}

impl Default for PlotMotion {
    fn default() -> Self {
        Self {
            pointer: Spring::new(Duration::ZERO),
            enter: Transition::new(Duration::ZERO),
            exit: Transition::new(Duration::ZERO),
            appear: Transition::new(Duration::ZERO),
        }
    }
}

impl PlotMotion {
    /// The spring that moves the crosshair, highlight band, or hover dot toward
    /// the hovered datum.
    pub fn with_pointer(mut self, pointer: Spring) -> Self {
        self.pointer = pointer;
        self
    }

    /// How the hover fades in when the cursor lands on a datum.
    pub fn with_enter(mut self, enter: Transition) -> Self {
        self.enter = enter;
        self
    }

    /// How the hover fades out after the cursor leaves.
    pub fn with_exit(mut self, exit: Transition) -> Self {
        self.exit = exit;
        self
    }

    /// How the plot draws its marks on first paint. See [`PlotAppear`].
    pub fn with_appear(mut self, appear: Transition) -> Self {
        self.appear = appear;
        self
    }

    pub fn pointer(&self) -> Spring {
        self.pointer
    }

    pub fn enter(&self) -> &Transition {
        &self.enter
    }

    pub fn exit(&self) -> &Transition {
        &self.exit
    }

    pub fn appear(&self) -> &Transition {
        &self.appear
    }
}

pub trait Plot: IntoElement {
    /// Lay out and place the child elements this plot hosts (e.g. element labels).
    ///
    /// Called during the element's prepaint phase, so implementations may use
    /// [`AnyElement::layout_as_root`] / [`AnyElement::prepaint_at`] to measure and
    /// position children — neither is legal from [`Plot::paint`]. The returned
    /// elements are painted right after `paint`, below the tooltip overlay.
    ///
    /// Runs before [`Plot::tooltip_state`] and [`Plot::tooltip`], so anything
    /// resolved here can be reused by them.
    ///
    /// The default returns no children.
    fn prepaint(
        &mut self,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Vec<AnyElement> {
        vec![]
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App);

    /// Returns a stable element ID to retain state across frames.
    ///
    /// Return `Some(id)` to enable appear motion, tooltips, and hover motion.
    /// The ID must be unique among siblings. [`Plot::interactive`] can disable
    /// tooltips and hover motion. The default `None` leaves a custom plot
    /// stateless without appear or hover effects.
    ///
    /// GPUI Component charts always return `Some`. Their default ID is the
    /// source location of the constructor call. Override it with `id`.
    fn id(&self) -> Option<ElementId> {
        None
    }

    /// Returns whether a plot with a [`Plot::id`] tracks hover and shows a
    /// tooltip.
    ///
    /// The default is `true`. Returning `false` keeps appear motion and path
    /// caches but skips the hitbox, hover tracking, and overlay.
    fn interactive(&self) -> bool {
        true
    }

    /// Receives this frame's progress for the data marks before [`Plot::hover`]
    /// and [`Plot::paint`] run.
    ///
    /// Plots with a [`Plot::id`] receive this call every frame. See
    /// [`PlotAppear`]. Progress is always complete without a
    /// [`Plot::appear_generation`]. The default implementation ignores it.
    fn appear(&mut self, _appear: PlotAppear, _window: &mut Window, _cx: &mut App) {}

    /// Returns a generation number to animate the plot on first paint and again
    /// whenever the number changes. For example, change it when switching
    /// symbols or periods.
    ///
    /// The default `None` disables appear motion without storing animation
    /// state or requesting frames.
    fn appear_generation(&self) -> Option<u64> {
        None
    }

    /// Maps the cursor position to the tooltip state.
    ///
    /// `position` is relative to the plot's top-left corner. The plot calls
    /// this method only while the cursor is inside the painted `bounds`. Return
    /// a [`TooltipState`] with the highlighted index, crosshair point, and dots
    /// or `None` to hide the tooltip. The default returns `None`.
    fn tooltip_state(
        &self,
        _position: Point<Pixels>,
        _bounds: Bounds<Pixels>,
        _cx: &App,
    ) -> Option<TooltipState> {
        None
    }

    /// Receives this frame's hovered datum before [`Plot::tooltip`] and
    /// [`Plot::paint`] run.
    ///
    /// `hover` retains the last [`TooltipState`] after the cursor leaves. As
    /// [`PlotHover::progress`] falls to zero, the hover can fade out over that
    /// datum. `None` means nothing is hovered or fading.
    ///
    /// Plots with a [`Plot::id`] receive this call every frame. Sample hover
    /// motion here with [`crate::motion::transition`] or [`PlotHover::glide`]
    /// and save the result for the other two methods. The default
    /// implementation ignores the hover.
    fn hover(&mut self, _hover: Option<&PlotHover>, _window: &mut Window, _cx: &mut App) {}

    /// Renders the overlay for the active [`TooltipState`].
    ///
    /// `cursor` is relative to the plot origin and `bounds` is the painted
    /// area. Pass `cursor` and `bounds.size` to the styled tooltip to make it
    /// follow the cursor. The returned element uses absolute positioning above
    /// the plot graphics but below siblings painted later. Wrap it in
    /// `deferred` if it can overflow the plot. The default returns `None`.
    ///
    /// During fade-out the overlay receives the last `state` and `cursor`. It
    /// renders in the plot's element scope and can use [`hover_progress`] to
    /// fade with the hover.
    fn tooltip(
        &self,
        _state: &TooltipState,
        _cursor: Point<Pixels>,
        _bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }
}

/// How a [`Line`](shape::Line) or [`Area`](shape::Area) connects its points,
/// like d3's curve factories.
#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub enum Curve {
    /// A smooth curve through every point (`d3.curveNatural`).
    #[default]
    Natural,
    /// Straight segments between points (`d3.curveLinear`).
    Linear,
    /// A step that holds each value until the next point (`d3.curveStepAfter`).
    StepAfter,
}

pub fn origin_point<T>(x: T, y: T, origin: Point<T>) -> Point<T>
where
    T: Default + Clone + Debug + PartialEq + Add<Output = T>,
{
    point(x, y) + origin
}

pub fn polygon<T>(points: &[Point<T>], bounds: &Bounds<Pixels>) -> Option<Path<Pixels>>
where
    T: Default + Clone + Copy + Debug + Into<f32> + PartialEq,
{
    let mut path = PathBuilder::stroke(px(1.));
    let points = &points
        .iter()
        .map(|p| {
            point(
                px(p.x.into() + bounds.origin.x.as_f32()),
                px(p.y.into() + bounds.origin.y.as_f32()),
            )
        })
        .collect::<Vec<_>>();
    let is_number = |p: &Point<Pixels>| p.x.as_f32().is_finite() && p.y.as_f32().is_finite();
    if !points.iter().all(is_number) {
        return None;
    }
    path.add_polygon(points, false);
    path.build().ok()
}
