//! `Progress` supplies the accessibility role and value. Base clamps `value`
//! to `0..=100`. `indeterminate(true)` removes the value from the
//! accessibility tree without changing it.
//!
//! The script builds the visible bar with `ProgressTrack` and
//! `ProgressIndicator`. Neither part adds accessibility semantics. Size and
//! style the track, then set the indicator width from the same number passed
//! to `value`. Indeterminate mode adds no animation. Use `transition` or
//! `spring` on the indicator to move it.

use gpui::{AnyElement, SharedString, StyleRefinement};
use gpui_base::{Progress, ProgressIndicator, ProgressTrack};

use crate::materialize::{
    Behavior, Children, StateStyles, finish, warn_ignored_key, warn_unhonoured_a11y,
    with_active_and_focus, with_hover,
};

/// Builds the progress bar with the id from `new(id)`. Ignores `id()`.
pub(in crate::materialize) fn progress(
    id: String,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_key(&behavior, "Progress");
    warn_unhonoured_a11y(&behavior, "Progress", &[]);
    let mut progress = Progress::new(SharedString::from(id)).indeterminate(behavior.indeterminate);

    if let Some(label) = behavior.accessibility_label.clone() {
        progress = progress.accessibility_label(label);
    }

    if let Some(value) = behavior.value {
        progress = progress.value(value);
    }

    let progress = with_hover(progress, &states);
    let progress = with_active_and_focus(progress, &states);
    finish(progress, refinement, children)
}

/// The groove the indicator moves in. Styling is the whole of it.
pub(in crate::materialize) fn progress_track(
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_ops(&behavior, &states, "ProgressTrack");
    finish(ProgressTrack::new(), refinement, children)
}

/// The filled part. The script sizes it from the same number it gave `value`.
pub(in crate::materialize) fn progress_indicator(
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
) -> AnyElement {
    warn_ignored_ops(&behavior, &states, "ProgressIndicator");
    finish(ProgressIndicator::new(), refinement, children)
}

/// Warns about unsupported operations on the track and indicator. Both are
/// plain, noninteractive divs and cannot apply state styles.
fn warn_ignored_ops(behavior: &Behavior, states: &StateStyles, component: &str) {
    if let Some(key) = &behavior.key {
        tracing::warn!(
            "id(\"{key}\") is ignored on a {component}: it is not interactive, so it has no \
             state for an identity to keep"
        );
    }
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a {component} are ignored; put them on the Progress around it"
        );
    }
}
