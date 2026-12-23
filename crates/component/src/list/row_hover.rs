use std::cell::Cell;

use gpui::IntoElement;

use crate::scoped::scoped;

/// Whether a row shows that the pointer is on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum RowHover {
    /// The row finds out by itself.
    #[default]
    Auto,
    /// It doesn't, because the keyboard has the highlight, or because the highlight follows the
    /// pointer.
    Off,
    /// It does, because the pointer is in the space that belongs to it.
    On,
}

thread_local! {
    static ROW_HOVER: Cell<RowHover> = const { Cell::new(RowHover::Auto) };
}

impl RowHover {
    /// What the list around the row being rendered says.
    pub(crate) fn current() -> Self {
        ROW_HOVER.get()
    }

    /// Passes this on to the rows in `element`.
    pub(crate) fn around(self, element: impl IntoElement) -> impl IntoElement {
        scoped(element, move |layout| self.within(layout))
    }

    fn within(self, layout: &mut dyn FnMut()) {
        let outer = ROW_HOVER.replace(self);
        layout();
        ROW_HOVER.set(outer);
    }
}
