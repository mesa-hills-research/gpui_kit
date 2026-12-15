//! A picker for installed fonts and font files added by the user. Choose a
//! family, then set the weight, style, size, line height, and OpenType features.
//!
//! - [`FontCatalog`] lists families read from font files.
//! - [`FontSettings`] stores the selection for saving and drawing.
//! - [`FontPickerState`] and [`FontPicker`] implement the control.

mod catalog;
mod features;
mod picker;
mod settings;
mod state;

pub use catalog::{FontCatalog, FontFace, FontFamily};
pub use features::FontFeature;
pub use picker::FontPicker;
pub use settings::{FONT_SIZE_RANGE, FontSettings, LINE_HEIGHT_RANGE};
pub use state::{FontPickerEvent, FontPickerState};
