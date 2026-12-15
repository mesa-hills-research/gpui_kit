//! Base handles focus and keyboard input for `OtpInput`. The shell builds one
//! cell per digit from `value()`, `len()`, `is_masked()`, and
//! `cursor_visible()`.
//!
//! Cells in a `RenderSnapshot` would show only the digits and caret from the
//! last script render. `OtpState` emits `Change` for each keyboard edit, but
//! the script receives no event when the caret blinks. `BlinkCursor` notifies
//! `OtpState` twice a second. Its `render` returns `Empty` and does not mark
//! the script view dirty.
//!
//! The shell reads the state as it builds the cells. The script supplies three
//! style templates:
//!
//! ```js
//! OtpInput.new(this.code)
//!   .flex().gap(8)
//!   .cell_style((cell) => cell.size(40).border_1().border_color(`#d1d5db`).rounded("md")
//!                             .flex().items_center().justify_center())
//!   .cell_active_style((cell) => cell.border_color(`#2563eb`))
//!   .caret_style((caret) => caret.w(2).h(18).bg(`#111111`))
//! ```
//!
//! As with `range_style` on [`Component::SliderIndicator`], a script can style
//! the cells but cannot insert arbitrary elements into them.
//! `cell_active_style` overrides `cell_style` for the active cell just as
//! `hover` overrides the base style. Only the differences need to be
//! specified.
//!
//! Base stores the masking flag. The shell displays [`MASK_CHAR`] in place of
//! each masked digit.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Focusable as _, InteractiveElement as _, IntoElement as _, MouseButton,
    ParentElement as _, Refineable as _, SharedString, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_base::OtpInput;

use crate::{
    engine::ShellRuntime,
    entities::EntityHandle,
    materialize::{
        Behavior, Children, StateStyles, finish, warn_ignored_key, warn_unhonoured_a11y,
        warn_unsupported,
    },
};

/// The same centered bullet as in Base's masked text editors. The shell cannot
/// assume the script has an asterisk icon.
const MASK_CHAR: char = '\u{2022}';

/// Builds the interaction root and one cell per digit. Base uses
/// `state.entity_id()` for the root, so `id()` is ignored.
// Read the digits from the app and check focus in the window while building
// the control.
#[allow(clippy::too_many_arguments)]
pub(in crate::materialize) fn otp_input(
    runtime: &Rc<ShellRuntime>,
    handle: EntityHandle,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    window: &Window,
    cx: &App,
) -> AnyElement {
    warn_ignored_key(&behavior, "OtpInput");
    // Base tracks the `OtpState` focus handle and offers no override.
    warn_unhonoured_a11y(&behavior, "OtpInput", &[]);
    warn_unsupported(
        "OtpInput",
        &[
            ("on_click", behavior.on_click.is_some()),
            (
                "accessibility_label",
                behavior.accessibility_label.is_some(),
            ),
        ],
    );
    // Report changes through the state that holds the code.
    if behavior.on_change.is_some() {
        tracing::warn!(
            "`on_change` is not an OtpInput method: the code is reported by the state it lives \
             in. Subscribe with `state.on(\"change\", ...)` for edits or \
             `state.on(\"complete\", ...)` for a full code"
        );
    }

    let Some(state) = runtime.entities().otp(handle) else {
        tracing::error!("otp handle {handle} is no longer live");
        return div().into_any_element();
    };

    // `OtpInput` renders a plain `Div` without an interactive target for state
    // styles.
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on an OtpInput are ignored: it is not an interactive element, and \
             its cells are the shell's rather than the script's. Put a hover on the element \
             around it, and use `cell_active_style` for the cell taking the next digit"
        );
    }
    // Without `cell_style` the cells have zero size.
    if behavior.cell_style.is_none() {
        tracing::warn!(
            "this OtpInput has no `cell_style`, so its cells have no size, no border and no \
             background: it draws nothing at all. Declare one with \
             `cell_style((cell) => cell.size(40)...)`"
        );
    }

    let read = state.read(cx);
    let value = read.value().clone();
    let length = read.len();
    let masked = read.is_masked();
    let caret_visible = read.cursor_visible(cx);
    // Highlight the next cell only when the control can receive keystrokes.
    let active = (!behavior.disabled && read.focus_handle(cx).is_focused(window))
        .then(|| cursor_index(value.chars().count(), length));

    let mut all = Children::with_capacity(length + children.len());
    all.extend((0..length).map(|index| {
        let focus_target = state.clone();
        div()
            .map(|cell| refine(cell, behavior.cell_style.as_ref()))
            .when(active == Some(index), |cell| {
                refine(cell, behavior.cell_active_style.as_ref())
            })
            // Base focuses on Tab, but a code is something a pointer user
            // clicks *at* rather than tabs to, and the root's own box is the
            // gaps between the cells.
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                focus_target.update(cx, |state, cx| state.focus(window, cx));
            })
            .map(
                |cell| match cell_content(&value, index, masked, active, caret_visible) {
                    CellContent::Digit(digit) => cell.child(SharedString::from(digit.to_string())),
                    CellContent::Caret => cell
                        .when_some(behavior.caret_style.as_ref(), |cell, style| {
                            cell.child(refine(div(), Some(style)))
                        }),
                    CellContent::Empty => cell,
                },
            )
            .into_any_element()
    }));
    // After the cells, because the cells are what an `OtpInput` is. A script
    // that adds a child gets it beside them rather than instead of them.
    all.extend(children);

    let otp = OtpInput::new(&state).disabled(behavior.disabled);
    finish(otp, refinement, all)
}

/// Applies a declared template, if the script declared one.
fn refine<E: Styled>(mut element: E, style: Option<&StyleRefinement>) -> E {
    if let Some(style) = style {
        element.style().refine(style);
    }
    element
}

/// Returns the index of the next digit. Keep the cursor on the last cell of a
/// complete code to show where Backspace takes effect. `set_value` accepts
/// unfiltered input, so `filled` can exceed `length`.
fn cursor_index(filled: usize, length: usize) -> usize {
    filled.min(length.saturating_sub(1))
}

/// What one cell shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CellContent {
    /// A digit, or [`MASK_CHAR`] standing in for one.
    Digit(char),
    /// The blinking mark on the cell taking the next digit.
    Caret,
    Empty,
}

/// Chooses the digit, mask, caret, or empty content for this frame.
fn cell_content(
    value: &str,
    index: usize,
    masked: bool,
    active: Option<usize>,
    caret_visible: bool,
) -> CellContent {
    match value.chars().nth(index) {
        Some(_) if masked => CellContent::Digit(MASK_CHAR),
        Some(digit) => CellContent::Digit(digit),
        None if active == Some(index) && caret_visible => CellContent::Caret,
        None => CellContent::Empty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_stops_at_the_last_cell() {
        assert_eq!(cursor_index(0, 6), 0);
        assert_eq!(cursor_index(3, 6), 3);
        assert_eq!(cursor_index(6, 6), 5);
        assert_eq!(cursor_index(9, 6), 5);
        assert_eq!(cursor_index(0, 0), 0);
    }

    /// Masking hides the digit on screen but leaves it available through
    /// `value()`.
    #[test]
    fn a_cell_shows_its_digit_masked_or_the_caret() {
        let active = Some(2);
        assert_eq!(
            cell_content("12", 0, false, active, true),
            CellContent::Digit('1')
        );
        assert_eq!(
            cell_content("12", 0, true, active, true),
            CellContent::Digit(MASK_CHAR)
        );
        assert_eq!(
            cell_content("12", 2, false, active, true),
            CellContent::Caret
        );
        // A cell without a digit shows the caret only if it's active and the
        // caret is visible.
        assert_eq!(
            cell_content("12", 2, false, active, false),
            CellContent::Empty
        );
        assert_eq!(
            cell_content("12", 3, false, active, true),
            CellContent::Empty
        );
        assert_eq!(cell_content("12", 2, false, None, true), CellContent::Empty);
    }
}
