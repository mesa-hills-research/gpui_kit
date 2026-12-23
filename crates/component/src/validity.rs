//! Whether the value of a control is wrong.

use crate::field_context::field;

/// Whether the control being rendered shows that its value is wrong. `own` is what it says itself, and
/// otherwise a [`Field`](crate::form::Field) with an error around it says so.
pub(crate) fn is_invalid(own: Option<bool>) -> bool {
    own.unwrap_or_else(|| field().is_invalid)
}
