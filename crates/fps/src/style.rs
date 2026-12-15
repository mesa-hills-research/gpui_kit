use gpui::{Hsla, hsla};

/// Colors used to paint the performance HUD.
///
/// The HUD uses a fixed palette to keep every foreground legible on any window
/// background. Overriding the backdrop alpha could make the HUD unreadable. See
/// [`FpsStyle::dark`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FpsStyle {
    /// Backdrop behind the HUD.
    pub background: Hsla,
    /// Primary readouts (the FPS number).
    pub foreground: Hsla,
    /// Secondary readouts (units, labels, resource row).
    pub muted: Hsla,
    /// Frames that finished within the frame budget.
    pub good: Hsla,
    /// Frames that overran the budget but stayed within twice of it.
    pub warn: Hsla,
    /// Frames that overran twice the budget.
    pub bad: Hsla,
}

impl Default for FpsStyle {
    fn default() -> Self {
        Self::dark()
    }
}

impl FpsStyle {
    /// Dark HUD, legible on top of any window background.
    ///
    /// GPUI can't read the pixels under an element, so the HUD can't adapt its
    /// colors to the window. A nearly opaque backdrop keeps the window from
    /// affecting contrast too much. At this alpha every foreground below clears
    /// 4.5:1 even over pure white. Contrast varies by less than 25% between a
    /// white window and a black one. At 0.55, `bad` would be nearly invisible
    /// at 1.24:1 over white.
    ///
    /// The trace colors lean bright and saturated so the chart reads like a
    /// vitals monitor against the dark backdrop.
    pub(crate) fn dark() -> Self {
        Self {
            background: hsla(0., 0., 0.04, 0.92),
            foreground: hsla(0., 0., 0.98, 1.),
            muted: hsla(0., 0., 0.62, 1.),
            good: hsla(0.41, 0.95, 0.56, 1.),
            warn: hsla(0.11, 0.95, 0.6, 1.),
            bad: hsla(0.99, 0.9, 0.62, 1.),
        }
    }

    /// The color for a frame that took `frame_secs` against `budget_secs`.
    pub(crate) fn level_color(&self, frame_secs: f32, budget_secs: f32) -> Hsla {
        if frame_secs <= budget_secs {
            self.good
        } else if frame_secs <= budget_secs * 2. {
            self.warn
        } else {
            self.bad
        }
    }
}
