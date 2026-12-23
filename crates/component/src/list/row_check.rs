use std::{cell::RefCell, rc::Rc};

use gpui::{App, IntoElement, Window};

use crate::scoped::scoped;

/// The checkbox that a list puts in a row, if several rows can be chosen by it.
#[derive(Clone)]
pub(crate) struct RowCheck {
    pub(crate) is_chosen: bool,
    pub(crate) on_click: Rc<dyn Fn(&mut Window, &mut App)>,
}

thread_local! {
    static ROW_CHECK: RefCell<Option<RowCheck>> = const { RefCell::new(None) };
}

impl RowCheck {
    /// What the list around the row being rendered says. A list inside the row has rows of its own, so the
    /// first row to ask gets it.
    pub(crate) fn take() -> Option<Self> {
        ROW_CHECK.take()
    }

    /// Passes this on to the row in `element`.
    pub(crate) fn around(self, element: impl IntoElement) -> impl IntoElement {
        scoped(element, move |layout| {
            let outer = ROW_CHECK.replace(Some(self.clone()));
            layout();
            ROW_CHECK.replace(outer);
        })
    }
}
