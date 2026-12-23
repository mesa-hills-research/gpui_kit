mod band;
mod linear;
mod ordinal;
mod point;
mod sealed;

pub use band::ScaleBand;
pub use linear::ScaleLinear;
pub use ordinal::ScaleOrdinal;
pub use point::ScalePoint;

use num_traits::{Num, ToPrimitive};

/// Numbers supported by [`ScaleLinear`] and charts that use it. These include
/// `f32`, `f64`, and `rust_decimal::Decimal` with the `decimal` feature.
///
/// This trait is sealed and excludes integers. A linear scale divides values
/// to determine positions, so integer division would truncate the results.
pub trait PlotValue: sealed::Sealed + Copy + PartialOrd + Num + ToPrimitive + 'static {}

impl PlotValue for f32 {}
impl PlotValue for f64 {}
#[cfg(feature = "decimal")]
impl PlotValue for rust_decimal::Decimal {}

pub trait Scale<T> {
    /// Returns the tick position for a domain value, or `None` if it has none, such as a value that isn't a
    /// number.
    fn tick(&self, value: &T) -> Option<f32>;

    /// Returns the index of the domain value nearest `tick`. Returns `0` for an
    /// empty domain or a scale without discrete positions.
    fn nearest_index(&self, _tick: f32) -> usize {
        0
    }
}
