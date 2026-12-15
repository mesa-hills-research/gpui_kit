//! Every [`Plot`] tracks the datum under the cursor, the progress of the hover
//! fade, and the position of the pointer as it follows the datum.
//!
//! This is behavior only. A styled layer draws the crosshair, dots, and tooltip
//! box, and projects its timing through [`PlotMotion`](crate::PlotMotion).
use gpui::{App, Pixels, Point, Window};

use crate::{
    Spring, Theme,
    motion::{TransitionId, spring, transition},
};

/// The datum the cursor resolved to, returned from
/// [`Plot::tooltip_state`](super::Plot::tooltip_state).
///
/// Positions are relative to the plot's origin.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TooltipState {
    /// The hovered datum's index in the plot's data.
    pub index: usize,
    /// Where a crosshair marking the datum sits.
    pub cross_line: Point<Pixels>,
    /// The data points to mark, one per series at the hovered datum.
    pub dots: Vec<Point<Pixels>>,
}

impl TooltipState {
    pub fn new(index: usize, cross_line: Point<Pixels>, dots: Vec<Point<Pixels>>) -> Self {
        Self {
            index,
            cross_line,
            dots,
        }
    }
}

/// The datum a plot has under the pointer this frame, handed to
/// [`Plot::hover`](super::Plot::hover).
///
/// Carries the [`TooltipState`] the cursor resolved to and how far the hover
/// has faded in. After the cursor leaves, the state lingers here while the
/// progress eases back to zero, so a hover-driven presentation can fade out
/// over the last datum instead of vanishing.
#[derive(Clone)]
pub struct PlotHover {
    state: TooltipState,
    progress: f32,
    hovered: bool,
}

impl PlotHover {
    /// The datum under the cursor, or the last hovered datum during fade-out.
    pub fn state(&self) -> &TooltipState {
        &self.state
    }

    /// How far the hover has faded in, from `0` to `1`.
    ///
    /// Rises over the active [`PlotMotion`](crate::PlotMotion)'s enter when the
    /// cursor lands on a datum and falls back over its exit after it leaves,
    /// during which [`Self::is_hovered`] is false.
    pub fn progress(&self) -> f32 {
        self.progress
    }

    #[deprecated(since = "0.7.0", note = "use `progress`")]
    pub fn focus(&self) -> f32 {
        self.progress()
    }

    /// Whether the cursor is on the datum, as opposed to the state lingering
    /// while its hover fades out.
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// Whether the cursor just entered a datum this frame, before the fade-in
    /// starts. A pointer tracking the datum takes its position immediately
    /// rather than moving from the previous hover position.
    pub fn is_entering(&self) -> bool {
        self.hovered && self.progress == 0.
    }

    /// Follow `target` on the [pointer spring](pointer_spring), adopting the
    /// target on the entering frame instead of travelling from where the last
    /// hover ended.
    ///
    /// For a position a plot paints with, such as the center of a highlighted
    /// band or the crosshair a styled tooltip draws.
    pub fn glide(
        &self,
        id: impl Into<TransitionId>,
        target: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Pixels {
        let policy = pointer_spring(cx).with_travel(!self.is_entering());
        spring(id, target, policy, window, cx)
    }
}

/// The spring that moves a crosshair, highlight band, or dot toward the hovered
/// datum. The pointer in the active [`PlotMotion`](crate::PlotMotion) snaps to
/// the datum unless a styled layer supplies a spring.
pub fn pointer_spring(cx: &App) -> Spring {
    Theme::global(cx).plot.motion().pointer()
}

/// Last hovered datum, cursor position, and fade progress. Keeping them in
/// element state lets the hover fade out over the last datum after the cursor
/// leaves. Overlays can read the progress through [`hover_progress`].
struct HoverMemory {
    state: Option<TooltipState>,
    cursor: Point<Pixels>,
    progress: f32,
    /// Whether this is the first frame over a datum. See
    /// [`PlotHover::is_entering`].
    entering: bool,
}

impl Default for HoverMemory {
    fn default() -> Self {
        Self {
            state: None,
            cursor: Point::default(),
            // An overlay rendered outside a plot's tracking is fully opaque.
            progress: 1.,
            entering: false,
        }
    }
}

/// The element-state key of a plot's [`HoverMemory`], within the plot's scope.
const HOVER_MEMORY: &str = "__plot-hover";

/// Returns the datum and cursor position to show this frame.
///
/// Use `live` and the current cursor while hovering. When the cursor leaves,
/// retain the last state and position until progress reaches zero over the
/// active [`PlotMotion`](crate::PlotMotion) exit transition.
/// [`PlotElement`](super::PlotElement) calls this in the plot's element scope.
pub(super) fn track_hover(
    live: Option<TooltipState>,
    cursor: Option<Point<Pixels>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<(PlotHover, Point<Pixels>)> {
    let hovered = live.is_some();
    let memory = window.use_keyed_state(HOVER_MEMORY, cx, |_, _| HoverMemory::default());

    let theme = Theme::global(cx);
    let motion = theme.plot.motion();
    let policy = if hovered {
        motion.enter().clone()
    } else {
        motion.exit().clone()
    };
    let progress = transition(
        (HOVER_MEMORY, "progress"),
        if hovered { 1. } else { 0. },
        policy,
        window,
        cx,
    );

    memory.update(cx, |memory, _| {
        if let (Some(live), Some(cursor)) = (live, cursor) {
            memory.state = Some(live);
            memory.cursor = cursor;
        }
        memory.progress = progress;
        memory.entering = hovered && progress == 0.;
        if !hovered && progress <= 0. {
            memory.state = None;
        }
    });

    let memory = memory.read(cx);
    let state = memory.state.clone()?;
    Some((
        PlotHover {
            state,
            progress,
            hovered,
        },
        memory.cursor,
    ))
}

/// Hover progress for the enclosing plot this frame, from `0` to `1`. See
/// [`PlotHover::progress`].
///
/// For an overlay a plot returns from [`Plot::tooltip`](super::Plot::tooltip),
/// which renders within the plot's element scope and fades with its hover
/// without being handed the progress.
///
/// This reads the hover the enclosing [`PlotElement`](super::PlotElement)
/// tracked in its element scope, so it is only meaningful while that plot is
/// rendering its overlay. Anywhere else it reads no tracked hover and returns
/// `1`.
pub fn hover_progress(window: &mut Window, cx: &mut App) -> f32 {
    window
        .use_keyed_state(HOVER_MEMORY, cx, |_, _| HoverMemory::default())
        .read(cx)
        .progress
}

/// Whether the cursor in the enclosing plot just entered a datum this frame.
/// See [`PlotHover::is_entering`].
///
/// Like [`hover_progress`], this reads the enclosing plot's element scope and
/// is only meaningful while that plot is rendering its overlay. Anywhere else
/// it returns `false`.
pub fn is_hover_entering(window: &mut Window, cx: &mut App) -> bool {
    window
        .use_keyed_state(HOVER_MEMORY, cx, |_, _| HoverMemory::default())
        .read(cx)
        .entering
}

#[cfg(test)]
mod tests {
    use gpui::{point, px};

    use super::*;

    #[test]
    fn test_plot_hover_readers() {
        let state = TooltipState::new(2, point(px(10.), px(20.)), vec![]);
        let hover = PlotHover {
            state,
            progress: 1.,
            hovered: true,
        };
        assert_eq!(hover.state().index, 2);
        assert!(hover.is_hovered());
        // Fully faded in: a pointer keeps travelling rather than snapping.
        assert!(!hover.is_entering());

        // The first hovered frame, before the fade has started.
        let entering = PlotHover {
            progress: 0.,
            ..hover.clone()
        };
        assert!(entering.is_entering());

        // Fading out after the cursor left: neither hovered nor entering.
        let lingering = PlotHover {
            progress: 0.4,
            hovered: false,
            ..hover
        };
        assert!(!lingering.is_hovered());
        assert!(!lingering.is_entering());
    }
}
