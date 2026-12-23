//! The shared text editing engine and its three input states.
//!
//! Reserve `pub` for items reachable from outside the crate. Otherwise the
//! visibility conflicts with the private module path and makes it hard to
//! tell which items are part of the public API.
#![warn(unreachable_pub)]

use gpui::App;

/// Character used by masked editor modes.
pub(crate) const MASK_CHAR: char = '•';

#[path = "base/announce.rs"]
mod announce;
#[path = "editor/auto_close.rs"]
mod auto_close;
mod base;
#[path = "base/blink_cursor.rs"]
pub(crate) mod blink_cursor;
#[path = "base/change.rs"]
mod change;
#[path = "base/cursor.rs"]
mod cursor;
#[path = "editor/decorations.rs"]
mod decorations;
#[path = "editor/diagnostics.rs"]
mod diagnostics;
#[path = "editor/display_map/mod.rs"]
mod display_map;
mod editor;
#[path = "base/element.rs"]
mod element;
#[path = "editor/highlighting.rs"]
mod highlighting;
#[path = "editor/indent.rs"]
mod indent;
#[path = "base/inline_tokens.rs"]
mod inline_tokens;
mod input;
#[path = "base/token_presentation.rs"]
mod token_presentation;
pub use inline_tokens::{InlineToken, InlineTokenError, InlineTokenSpan, InputContent};
pub(crate) use token_presentation::InlineTokenPresentation;
pub use token_presentation::{
    InlineTokenClickEvent, InlineTokenClickListener, InlineTokenContext, InlineTokenHoverEvent,
    InlineTokenHoverListener, InlineTokenRenderer,
};
#[path = "textarea/keymap/mod.rs"]
mod keymap;
#[path = "base/kind.rs"]
mod kind;
#[path = "editor/language.rs"]
mod language;
#[path = "editor/language_config.rs"]
pub mod language_config;
#[path = "base/layout.rs"]
mod layout;
#[path = "editor/lsp/mod.rs"]
mod lsp;
#[path = "textarea/marks.rs"]
mod marks;
#[path = "base/mask_pattern.rs"]
mod mask_pattern;
#[path = "base/mode.rs"]
mod mode;
#[path = "base/movement.rs"]
mod movement;
#[path = "base/native.rs"]
mod native;
#[path = "base/pasted_number.rs"]
mod pasted_number;
#[path = "base/rope_ext.rs"]
mod rope_ext;
#[path = "editor/search.rs"]
mod search;
#[path = "base/selection.rs"]
mod selection;
#[path = "base/smooth_caret.rs"]
mod smooth_caret;
#[path = "textarea/spelling.rs"]
mod spelling;
#[path = "base/state.rs"]
mod state;
#[path = "textarea/suggestion_menu.rs"]
mod suggestion_menu;
#[path = "textarea/suggestions.rs"]
mod suggestions;
#[path = "textarea/tentative.rs"]
mod tentative;
mod textarea;
#[path = "base/touch.rs"]
mod touch;
#[path = "base/undo_manager.rs"]
mod undo_manager;

pub(crate) fn init(cx: &mut App) {
    state::init(cx);
}

pub use crate::number_input::{NumberInputEvent, NumberStep};
pub use base::{InputBase, InputContextMenuCapabilities, InputStyles};
pub use cursor::Selection;
pub use decorations::{
    RangeDecoration, RangeDecorationCollection, RangeDecorationStyle, TextDecoration,
    TextDecorationCollection,
};
pub use diagnostics::{
    Diagnostic, DiagnosticEntry, DiagnosticRelatedInformation, DiagnosticSet, DiagnosticSeverity,
    DiagnosticSummary, DiagnosticTag, RelatedInformation,
};
pub use display_map::{BufferPoint, DisplayMap, DisplayPoint, FoldRange, WrappingIndent};
pub use editor::{Editor, EditorState};
pub use highlighting::{
    DiagnosticColors, FoldIconRenderer, HighlightStyleResolver, InputEditorStyle, InputHighlighter,
    InputHighlighterFactory, SharedHighlightStyleResolver, SyntaxContext, SyntaxContextProvider,
};
pub use indent::TabSize;
pub use input::{Input, InputState};
pub use keymap::cua;
pub use keymap::{
    ConvertToLowerCase, ConvertToTitleCase, ConvertToUpperCase, CursorShape, DeleteLine, JoinLines,
    Keymap, KeymapPlatform, KeymapState, MoveToNextWordStart, MoveToParagraphEnd,
    MoveToParagraphStart, Newline, NewlineAbove, NewlineBelow, SelectToNextWordStart,
    SelectToParagraphEnd, SelectToParagraphStart, TransposeCharacters, VimMode, VimState,
};
pub use keymap::{EmacsState, SaveBuffer, VimCommand, VimQuit, VimWrite, WriteFile};
pub use kind::{
    EditorExtras, EditorMode, InputExtras, InputMode, InputModeKind, MultiLineMode, TextareaExtras,
    TextareaMode,
};
pub(crate) use language::EditorLanguage;
pub use language::{LanguageProvider, set_language_config, set_language_provider};
pub(crate) use language_config::LanguageConfig;
pub use language_config::{AutoClosingPair, BracketPair, IndentationRules};
pub use lsp::{
    CodeActionItem, CodeActionMenuState, CodeActionProvider, CompletionMenuOptions,
    CompletionMenuState, CompletionProvider, DefinitionProvider, DocumentColorProvider,
    DocumentRangeSemanticTokensProvider, HoverPopoverState, HoverProvider, InputOverlayKind, Lsp,
    ShowDocumentHandler,
};
pub use lsp_types::Position;
pub use marks::{Mark, MarkCollection, MarkStyle};
pub use mask_pattern::MaskPattern;
#[cfg(target_os = "macos")]
#[doc(hidden)]
pub use native::set_text_content_type;
pub use native::{NativeMenu, NativeMenuItem, drawn_menu_took_focus};
pub use rope_ext::{InputEdit, Point, RopeExt, RopeLines};
pub use ropey::Rope;
pub use search::{SearchMatcher, SearchSession};
pub use smooth_caret::{SmoothCaretOptions, app_smooth_caret, set_app_smooth_caret};
pub use spelling::{
    AddToDictionary, IgnoreMisspelling, Misspelling, ReplaceMisspelling, SpellCheck,
    SpellCheckRequest, SpellChecker, SpellEvent, refresh_spelling,
};
pub use state::*;
pub use suggestion_menu::{SuggestionItemContext, SuggestionItemRenderer, SuggestionMenu};
pub use suggestions::{
    AcceptSuggestion, AcceptSuggestionWord, DismissSuggestions, EditOrigin, SelectNextSuggestion,
    SelectPreviousSuggestion, ShowSuggestions, Suggestion, SuggestionEvent, SuggestionOptions,
    SuggestionProvider, SuggestionRequest, SuggestionTrigger, TextChange, TextEdit,
};
pub use textarea::{Textarea, TextareaState};
