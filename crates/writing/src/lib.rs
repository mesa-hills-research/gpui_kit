//! Spell checking and word suggestions for GPUI Kit's textareas.
//!
//! GPUI Kit's `TextareaState` asks a `SpellChecker` to find misspellings and a
//! `SuggestionProvider` to complete the text at the caret. The textarea draws
//! the underlines, corrections, and ghost text. This crate supplies both
//! services:
//!
//! - [`DictionaryChecker`] checks prose against a [`Dictionary`] and ranks
//!   corrections for typing mistakes. It skips code, identifiers, and paths. The
//!   dictionary combines the bundled English list (feature `english`, on by
//!   default) with any other [`WordList`] and words the user adds.
//! - [`WordSuggestions`] completes the current word and predicts the next one
//!   after a space. It learns a vocabulary on the user's computer from typed
//!   text, excluding pasted text and text inserted by the program. It offers a
//!   suggestion only when it's more likely right than wrong. [`SuggestionMode`]
//!   controls the timing, and words the user types past appear less often.
//!
//! Textareas share the dictionary, vocabulary, and suggestion pacing through
//! [`Writing`]. Use [`WritingOptions`] to set the file locations.
//!
//! The crate is designed for English. The spell checker skips words with
//! non-ASCII letters, and the classifier counts English function words to
//! distinguish prose from code.

mod classify;
mod completion;
mod options;
#[cfg(any(test, feature = "replay"))]
#[doc(hidden)]
pub mod replay;
mod spelling;
mod text;
#[cfg(test)]
mod timings;
mod writing;

pub use completion::{SuggestionMode, WordSuggestions, accept_word_bindings};
pub use options::{WordList, WritingOptions};
pub use spelling::{Dictionary, DictionaryChecker};
pub use writing::Writing;
