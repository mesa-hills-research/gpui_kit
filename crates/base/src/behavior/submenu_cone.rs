use std::time::Duration;

use gpui::{Pixels, px};

use super::at_least_zero;

super::numbers! {
    /// How a menu treats a pointer on its way to an open submenu.
    ///
    /// The way to a submenu crosses other rows. While the pointer heads for the submenu, those rows
    /// don't take the highlight, so the submenu stays open. When it's off, every row the pointer
    /// crosses takes the highlight at once.
    pub struct SubmenuCone {
        /// How long the pointer has to stay in one place before the row under it takes the
        /// highlight. The default is 300 ms.
        stop_delay: Duration,
        /// How far past the submenu's top and bottom corners the pointer may aim. The default is
        /// 50 px.
        reach: Pixels,
    }
}

impl SubmenuCone {
    /// Radix UI, jQuery-menu-aim, and Firefox wait as long before they change submenus.
    const STOP_DELAY: Duration = Duration::from_millis(300);

    /// GTK 3 allows the same.
    const REACH: Pixels = px(50.);

    /// The stop delay and the reach.
    #[doc(hidden)]
    pub fn numbers(self) -> (Duration, Pixels) {
        (
            self.stop_delay.unwrap_or(Self::STOP_DELAY),
            at_least_zero(self.reach.unwrap_or(Self::REACH)),
        )
    }
}
