//! Details of behavior that an application can change or turn off.
//!
//! A component's own [`Setting`] wins, then the application's in [`Behavior`], and then the kit's.
//!
//! ```ignore
//! // For one dialog.
//! dialog.press_guard(false);
//! dialog.press_guard(Duration::from_millis(300));
//! // For the whole application.
//! Behavior::global_mut(cx).press_guard = false.into();
//! ```

mod context_rows;
mod drag_distance;
mod drag_to_choose;
mod edge_scroll;
mod fill_gaps;
mod hold_to_repeat;
mod loading_delay;
#[cfg(test)]
mod paths;
mod pointer_slack;
mod submenu_cone;
mod type_ahead;

use std::time::Duration;

use gpui::{App, Global, Pixels, px};

pub use context_rows::ContextRows;
#[doc(hidden)]
pub use context_rows::{RowSpan, RowsView};
pub use drag_distance::DragDistance;
pub use drag_to_choose::DragToChoose;
#[doc(hidden)]
pub use drag_to_choose::{ListPress, Over, Release};
#[doc(hidden)]
pub use edge_scroll::EdgePull;
pub use edge_scroll::EdgeScroll;
pub use fill_gaps::FillGaps;
#[doc(hidden)]
pub use fill_gaps::row_near;
pub use hold_to_repeat::HoldToRepeat;
#[doc(hidden)]
pub use hold_to_repeat::{HeldButton, step_by};
pub use loading_delay::LoadingDelay;
#[doc(hidden)]
pub use loading_delay::LoadingState;
#[doc(hidden)]
pub use pointer_slack::PointerRest;
pub use pointer_slack::PointerSlack;
pub use submenu_cone::SubmenuCone;
pub use type_ahead::TypeAhead;
#[doc(hidden)]
pub use type_ahead::{TypedText, typed_letter};

/// What an application or a component says about one detail of behavior.
///
/// `true` and `false` turn it on and off, and a number changes it and turns it on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Setting<T> {
    /// Leaves it to the application, and then to the kit.
    #[default]
    Inherit,
    /// Turns the detail off.
    Off,
    /// Turns the detail on, with these numbers.
    On(T),
}

/// The numbers of a detail. Each one is optional.
pub trait Numbers: Copy + Default {
    /// Takes the numbers that are missing here from `other`.
    fn or(self, other: Self) -> Self;
}

impl<T: Numbers> From<bool> for Setting<T> {
    fn from(on: bool) -> Self {
        if on {
            Self::On(T::default())
        } else {
            Self::Off
        }
    }
}

/// Declares the numbers of a detail, with a builder method for each.
macro_rules! numbers {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            $($(#[$field_meta:meta])* $field:ident: $type:ty,)+
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name {
            $($field: Option<$type>,)+
        }

        impl $name {
            /// The application's numbers, and then the kit's.
            pub fn new() -> Self {
                Self::default()
            }

            $(
                $(#[$field_meta])*
                #[must_use]
                pub fn $field(mut self, $field: $type) -> Self {
                    self.$field = Some($field);
                    self
                }
            )+
        }

        impl $crate::behavior::Numbers for $name {
            fn or(self, other: Self) -> Self {
                Self { $($field: self.$field.or(other.$field),)+ }
            }
        }

        impl From<$name> for $crate::behavior::Setting<$name> {
            fn from(numbers: $name) -> Self {
                Self::On(numbers)
            }
        }
    };
}
use numbers;

/// Declares a detail with a single number, which stands for the detail in a setting.
macro_rules! number {
    ($(#[$meta:meta])* pub struct $name:ident($type:ty);) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub struct $name(Option<$type>);

        impl $crate::behavior::Numbers for $name {
            fn or(self, other: Self) -> Self {
                Self(self.0.or(other.0))
            }
        }

        impl From<$type> for $name {
            fn from(number: $type) -> Self {
                Self(Some(number))
            }
        }

        impl From<$type> for $crate::behavior::Setting<$name> {
            fn from(number: $type) -> Self {
                Self::On(number.into())
            }
        }
    };
}
use number;

/// Declares a detail that has no numbers and is on or off.
macro_rules! switch {
    ($(#[$meta:meta])* pub struct $name:ident;) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        #[non_exhaustive]
        pub struct $name {}

        impl $crate::behavior::Numbers for $name {
            fn or(self, _: Self) -> Self {
                self
            }
        }
    };
}
use switch;

impl<T: Numbers> Setting<T> {
    /// This setting, with `other` for what it leaves open. `other` is the setting of something
    /// around the component, such as the menu that a submenu opens from.
    #[must_use]
    pub fn or(self, other: Self) -> Self {
        match (self, other) {
            (Self::Inherit, other) => other,
            (Self::On(own), Self::On(other)) => Self::On(own.or(other)),
            (own, _) => own,
        }
    }

    /// The component's numbers, with the application's for those it doesn't name. `None` when the
    /// detail is off.
    pub fn resolve(self, application: Self) -> Option<T> {
        match self.or(application) {
            Self::Inherit => Some(T::default()),
            Self::Off => None,
            Self::On(numbers) => Some(numbers),
        }
    }
}

/// How long a new dialog, sheet, or notification ignores presses. The default is 500 ms.
///
/// The second click of a double click can land on a button of a dialog that the first one opened,
/// and Enter can come from someone still typing when a dialog appears. A dialog ignores both.
/// Escape always works at once.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PressGuard(Option<Duration>);

impl PressGuard {
    /// Windows and GTK count two presses within 500 ms as a double click unless the user changes
    /// it.
    const DEFAULT: Duration = Duration::from_millis(500);

    /// The time after the dialog is first drawn.
    pub fn duration(self) -> Duration {
        self.0.unwrap_or(Self::DEFAULT)
    }
}

impl Numbers for PressGuard {
    fn or(self, other: Self) -> Self {
        Self(self.0.or(other.0))
    }
}

impl From<Duration> for Setting<PressGuard> {
    fn from(duration: Duration) -> Self {
        Self::On(PressGuard(Some(duration)))
    }
}

/// The application's own defaults.
#[derive(Clone, Copy, Debug, Default)]
#[non_exhaustive]
pub struct Behavior {
    /// How long a new dialog, sheet, or notification ignores presses.
    pub press_guard: Setting<PressGuard>,
    /// How a menu treats a pointer on its way to an open submenu.
    pub submenu_cone: Setting<SubmenuCone>,
    /// How many rows stay in sight on either side of the highlighted one when a key moves it.
    pub context_rows: Setting<ContextRows>,
    /// When a component shows that it's loading.
    pub loading_delay: Setting<LoadingDelay>,
    /// Whether every place in a list belongs to a row.
    pub fill_gaps: Setting<FillGaps>,
    /// How far the pointer has to move after a key before it takes the highlight back.
    pub pointer_slack: Setting<PointerSlack>,
    /// Whether letters find a row by its text, and how long after a letter the next one adds to it.
    pub type_ahead: Setting<TypeAhead>,
    /// Whether a press can open a menu, move to a row, and choose it by letting go.
    pub drag_to_choose: Setting<DragToChoose>,
    /// How a step button repeats while it's held.
    pub hold_to_repeat: Setting<HoldToRepeat>,
    /// How a list scrolls while something is dragged near its edges.
    pub edge_scroll: Setting<EdgeScroll>,
    /// How far the pointer has to move before a press becomes a drag.
    pub drag_distance: Setting<DragDistance>,
}

impl Global for Behavior {}

impl Behavior {
    /// The application's defaults, or the kit's if it set none.
    pub fn global(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    /// The application's defaults, to change them.
    pub fn global_mut(cx: &mut App) -> &mut Self {
        cx.default_global::<Self>()
    }
}

/// A length that an application chose. A negative one and NaN count as 0.
fn at_least_zero(length: Pixels) -> Pixels {
    px(f32::from(length).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_wins_over_the_application_and_that_over_the_kit() {
        let ms = Duration::from_millis;
        let resolve = |own: Setting<PressGuard>, application: Setting<PressGuard>| {
            own.resolve(application).map(PressGuard::duration)
        };
        let inherit = Setting::Inherit;
        assert_eq!(resolve(inherit, inherit), Some(ms(500)));
        assert_eq!(resolve(inherit, false.into()), None);
        assert_eq!(resolve(inherit, ms(300).into()), Some(ms(300)));
        assert_eq!(resolve(ms(200).into(), ms(300).into()), Some(ms(200)));
        assert_eq!(resolve(false.into(), ms(300).into()), None);
        // `true` turns a detail back on where the application turned it off, and changes no number.
        assert_eq!(resolve(true.into(), false.into()), Some(ms(500)));
        assert_eq!(resolve(true.into(), ms(300).into()), Some(ms(300)));
    }

    #[test]
    fn numbers_merge_one_by_one() {
        let ms = Duration::from_millis;
        let application: Setting<SubmenuCone> = SubmenuCone::new().reach(px(80.)).into();
        let own: Setting<SubmenuCone> = SubmenuCone::new().stop_delay(ms(400)).into();
        let numbers = |own: Setting<SubmenuCone>, application: Setting<SubmenuCone>| {
            own.resolve(application).map(SubmenuCone::numbers)
        };
        assert_eq!(numbers(own, application), Some((ms(400), px(80.))));
        assert_eq!(numbers(own, Setting::Inherit), Some((ms(400), px(50.))));
        assert_eq!(numbers(own, false.into()), Some((ms(400), px(50.))));
        assert_eq!(numbers(true.into(), application), Some((ms(300), px(80.))));
        assert_eq!(numbers(false.into(), application), None);
        assert_eq!(
            numbers(Setting::Inherit.or(own), application),
            Some((ms(400), px(80.)))
        );
        assert_eq!(numbers(Setting::Off.or(own), application), None);
    }
}
