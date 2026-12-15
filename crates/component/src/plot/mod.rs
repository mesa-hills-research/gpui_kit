//! Plotting for GPUI Component's charts.
//!
//! This module re-exports the unstyled primitives from [`gpui_base::plot`].
//! They include [`Plot`] and [`PlotElement`] as well as scales, shapes, axes,
//! grids, and labels. This module adds the styled [`tooltip`] overlay and the
//! `IntoPlot` derive.
pub use gpui_base::plot::*;
pub use gpui_component_macros::IntoPlot;

pub mod tooltip;
