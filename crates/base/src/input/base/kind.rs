//! Compile-time input modes.
//!
//! The three input states share one engine. A type parameter identifies the
//! mode of each state:
//!
//! ```ignore
//! pub type InputState    = InputBaseState<InputMode>;
//! pub type TextareaState = InputBaseState<TextareaMode>;
//! pub type EditorState   = InputBaseState<EditorMode>;
//! ```
//!
//! Each mode has its own `impl` block for methods specific to that mode. For
//! example, `InputState` has neither `auto_grow` nor `soft_wrap`,
//! `TextareaState` has no `masked` method, and only `EditorState` performs code
//! actions. Both the textarea and the editor can show line numbers.
//!
//! Methods shared by the two multi-line modes use [`MultiLineMode`]. Calling a
//! method on the wrong mode fails at compile time rather than triggering a
//! debug assertion.
//!
//! [`super::LayoutMode`] carries the same distinction at runtime, since the
//! engine branches on it while editing. The marker only decides which API is
//! reachable.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Div, Entity, InteractiveElement as _, Stateful, Window};
use ropey::Rope;

use super::decorations::DecorationCollections;
use super::lsp::{ContextMenuContent, HoverDefinition, InlineCompletion};
use crate::input::{
    HighlightStyleResolver, InputEdit, InputHighlighter, RangeDecoration, SyntaxContext,
    TextDecoration,
};
use crate::input::{HoverPopoverState, Lsp};
use gpui::Task;

use super::InputBaseState;

/// The single-line text field mode for [`crate::input::InputState`].
pub struct InputMode;

/// The plain multi-line text mode for [`crate::input::TextareaState`].
pub struct TextareaMode;

/// The source code mode for [`crate::input::EditorState`]. It supports language
/// features.
pub struct EditorMode;

mod sealed {
    pub trait Sealed {}
}

impl sealed::Sealed for InputMode {}
impl sealed::Sealed for TextareaMode {}
impl sealed::Sealed for EditorMode {}

/// A shared trait for the two multi-line modes, [`TextareaMode`] and
/// [`EditorMode`].
///
/// Use this trait as a bound on an `impl` block to define methods once for both
/// modes. Soft wrap, wrapping indent, and search sessions are available in both
/// but don't apply to [`InputMode`].
pub trait MultiLineMode: InputModeKind {}

impl MultiLineMode for TextareaMode {}
impl MultiLineMode for EditorMode {}

/// Mode-specific data for the renderer. Unlike [`InputModeKind`], this trait
/// provides access to state rather than edit callbacks.
///
/// The renderer is generic over the mode, so it can't access `EditorExtras`
/// fields directly. It uses these accessors instead. Each has an empty default
/// for plain inputs and textareas.
///
/// [`InputModeKind`] defines the callbacks the engine invokes during edits. Add
/// fields for the editor to render here rather than changing those callbacks.
pub trait InputExtras: Default + 'static {
    /// Decoration ranges to paint, innermost collection first.
    fn decoration_layers(&self) -> Vec<&[TextDecoration]> {
        Vec::new()
    }

    /// Geometric decorations intersecting visible, non-folded buffer spans.
    fn range_decorations(&self, _ranges: &[std::ops::Range<usize>]) -> Vec<&RangeDecoration> {
        Vec::new()
    }

    /// Semantic-token styles for a visible range, when an LSP supplies them.
    fn semantic_token_styles(
        &self,
        _text: &Rope,
        _range: &std::ops::Range<usize>,
        _resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
        Vec::new()
    }

    /// Document colours to paint as swatches, when an LSP supplies them.
    fn document_color_swatches(
        &self,
        _text: &Rope,
        _range: &std::ops::Range<usize>,
    ) -> Vec<(std::ops::Range<usize>, gpui::Hsla)> {
        Vec::new()
    }

    /// The symbol range the hover popover is anchored to.
    fn hover_symbol_range(&self) -> Option<std::ops::Range<usize>> {
        None
    }

    /// The inline completion to paint as ghost text.
    fn inline_completion_item(&self) -> Option<&lsp_types::InlineCompletionItem> {
        None
    }

    /// Returns the text that accepting the completion would insert at the
    /// caret. The renderer displays it as ghost text.
    ///
    /// By default the editor uses its LSP inline completion. A textarea uses
    /// its own suggestions rather than LSP items.
    fn ghost_text(&self) -> Option<&str> {
        self.inline_completion_item()
            .map(|item| item.insert_text.as_str())
    }

    /// Reports whether the context menu can offer go-to-definition and code
    /// actions.
    fn context_menu_capabilities(&self) -> (bool, bool) {
        (false, false)
    }

    /// Whether the gutter shows line numbers, for a mode that keeps the
    /// switch here rather than in its layout.
    fn line_number(&self) -> bool {
        false
    }

    /// Adds the keybinding scheme to the input's key context. The default is
    /// `keymap = cua` unless a textarea uses another scheme.
    fn key_context(&self, context: &mut gpui::KeyContext) {
        context.set("keymap", crate::input::Keymap::Cua.name());
    }

    /// How the caret is drawn.
    fn cursor_shape(&self) -> crate::input::CursorShape {
        crate::input::CursorShape::Bar
    }

    /// Whether typed text goes into the text.
    fn accepts_text_input(&self) -> bool {
        true
    }

    /// Underlines to paint within `range`, with their colours resolved
    /// against the editor style.
    fn underlines(
        &self,
        _range: &std::ops::Range<usize>,
        _style: &crate::input::InputEditorStyle,
    ) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)> {
        Vec::new()
    }

    /// Where to draw the caret instead of at the active selection's moving
    /// end, when the keybinding scheme draws one caret of its own, as Vim's
    /// visual modes do. See [`crate::input::KeymapState::caret_offset`].
    fn caret_offset(&self) -> Option<usize> {
        None
    }
}

/// A mode with nothing extra to render.
impl InputExtras for () {}

/// Hooks the shared engine calls back into for mode-specific work.
///
/// The engine's rendering code is generic over the mode. Each implementation of
/// this trait handles one concrete mode, so `Entity<InputBaseState<Self>>`
/// refers to that mode's own state.
///
/// The engine handles exactly three modes at runtime. This trait is sealed to
/// restrict the markers to those same three modes.
pub trait InputModeKind: sealed::Sealed + Sized + 'static {
    /// Whether this kind of input spans more than one line.
    ///
    /// The input mode determines whether this is a single-line field or a
    /// document. [`super::LayoutMode`] controls how many rows to show and how
    /// the input grows. Using the layout to decide the input type used to
    /// misclassify an auto-growing textarea capped at one row as a single-line
    /// field.
    const MULTI_LINE: bool;

    /// Whether this kind of input is a source-code editor.
    const CODE_EDITOR: bool = false;

    /// State only this mode needs.
    ///
    /// `Extras` holds the editor's LSP client only in code editor mode, so a
    /// form full of single-line fields allocates no space for those clients.
    /// The shared state still holds the search session and number step even
    /// though a single-line field doesn't need search and an editor doesn't
    /// need number stepping.
    type Extras: InputExtras;

    /// Drives the syntax highlighter after the text changed.
    ///
    /// Only a code editor has one. The engine's edit path is generic over the
    /// mode, so it dispatches here, where `Self` is concrete and the highlighter
    /// can be handed this mode's own context.
    fn drive_highlighter(
        _highlighter: &Rc<RefCell<Option<Box<dyn InputHighlighter>>>>,
        _edit: InputEdit,
        _text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Drives the syntax highlighter once for several edits applied as one
    /// change, each paired with the text right after it.
    fn drive_highlighter_batch(
        _highlighter: &Rc<RefCell<Option<Box<dyn InputHighlighter>>>>,
        _edits: &[(InputEdit, Rope)],
        _folding: bool,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// The range highlighted while Cmd-hovering a symbol, with its style.
    fn hover_definition_style(
        _state: &InputBaseState<Self>,
        _cx: &gpui::App,
    ) -> Option<(std::ops::Range<usize>, gpui::HighlightStyle)> {
        None
    }

    /// The hitbox for Cmd-hover, when the mode supports go-to-definition.
    fn hover_definition_hitbox(
        _state: &InputBaseState<Self>,
        _window: &mut Window,
        _cx: &gpui::App,
    ) -> Option<gpui::Hitbox> {
        None
    }

    /// Drops cached language-server results, e.g. after the text is replaced.
    fn reset_language_features(_state: &mut InputBaseState<Self>) {}

    /// Drops decorations and hover state when the text is replaced wholesale.
    fn reset_annotations(_state: &mut InputBaseState<Self>) {}

    /// Syntax context at `offset` for editing decisions.
    ///
    /// Only code editors support a provider. The default `Code` preserves the
    /// character-based heuristics.
    fn editing_syntax_context(_state: &InputBaseState<Self>, _offset: usize) -> SyntaxContext {
        SyntaxContext::Code
    }

    /// Slides decoration ranges along with an edit.
    fn adjust_annotations(
        _state: &mut InputBaseState<Self>,
        _range: &std::ops::Range<usize>,
        _new_len: usize,
    ) {
    }

    /// Observes one edit right after it was applied.
    ///
    /// `range` refers to the text before the edit. The replacement occupies
    /// `new_len` bytes starting at `range.start`.
    ///
    /// Every text change calls this once per replacement in the order applied.
    /// This includes typing, deletion, pasting, IME composition, undo, redo,
    /// and replacing the entire value.
    fn did_edit(
        _state: &mut InputBaseState<Self>,
        _range: &std::ops::Range<usize>,
        _new_len: usize,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Refreshes language-server state after the text changed.
    fn refresh_language_features(
        _state: &mut InputBaseState<Self>,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Takes the pending inline completion, when Tab should accept it.
    fn accept_inline_completion(
        _state: &mut InputBaseState<Self>,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) -> bool {
        false
    }

    /// Whether an inline completion is waiting to be accepted.
    fn has_inline_completion(_state: &InputBaseState<Self>) -> bool {
        false
    }

    /// Reacts to a click, for Cmd-click go-to-definition.
    fn on_click(
        _state: &mut InputBaseState<Self>,
        _event: &gpui::MouseDownEvent,
        _offset: usize,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) -> bool {
        false
    }

    /// Drops hover state when the pointer leaves or focus moves.
    fn clear_hover_state(
        _state: &mut InputBaseState<Self>,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Offers freshly typed text to the completion engine.
    fn on_text_typed(
        _state: &mut InputBaseState<Self>,
        _range: &std::ops::Range<usize>,
        _text: &str,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Hears that Enter broke a line at the caret, which typing doesn't
    /// report, as the line break isn't text the input method typed.
    fn on_line_break(
        _state: &mut InputBaseState<Self>,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Drops any inline completion after the text or cursor moved.
    fn clear_inline_completion(
        _state: &mut InputBaseState<Self>,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Closes any open completion or code-action menu.
    fn hide_context_menu(
        _state: &mut InputBaseState<Self>,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Whether a completion or code-action menu is currently open.
    fn is_context_menu_open(_state: &InputBaseState<Self>, _cx: &gpui::App) -> bool {
        false
    }

    /// Lets an open menu consume the action first. Returns true when it did.
    fn handle_context_menu_action(
        _state: &mut InputBaseState<Self>,
        _action: Box<dyn gpui::Action>,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) -> bool {
        false
    }

    /// Highlights the symbol under the pointer for go-to-definition.
    ///
    /// Unlike [`Self::on_mouse_move`], this can run without a mouse event, for
    /// example when the context menu opens.
    fn on_hover_definition(
        _state: &mut InputBaseState<Self>,
        _offset: usize,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Reacts to the pointer moving, for the hover popover.
    fn on_mouse_move(
        _state: &mut InputBaseState<Self>,
        _offset: usize,
        _event: &gpui::MouseMoveEvent,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Runs at the start of every render of the state, before the element
    /// reads it.
    fn on_render(
        _state: &mut InputBaseState<Self>,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) {
    }

    /// Offers text the user typed to the mode before it is inserted. Returns
    /// whether the mode took it, in which case it is not inserted.
    fn takes_typed_text(
        _state: &mut InputBaseState<Self>,
        _text: &str,
        _window: &mut Window,
        _cx: &mut gpui::Context<InputBaseState<Self>>,
    ) -> bool {
        false
    }

    /// Registers the actions that only this mode handles.
    fn register_actions(
        element: Stateful<Div>,
        _entity: &Entity<InputBaseState<Self>>,
        _window: &mut Window,
    ) -> Stateful<Div> {
        element
    }
}

impl InputModeKind for InputMode {
    const MULTI_LINE: bool = false;

    /// Single-line fields use only the shared engine. Masking, validation, and
    /// number stepping together take about 120 bytes. The shared edit path uses
    /// them directly, so moving them out would cost more in dispatch than it
    /// saves.
    type Extras = ();

    fn register_actions(
        element: Stateful<Div>,
        entity: &Entity<InputBaseState<Self>>,
        window: &mut Window,
    ) -> Stateful<Div> {
        // Tab into a field of one line selects its text, as in browsers and native applications.
        element.on_action(window.listener_for(
            entity,
            |state, _: &crate::root::ReachedByTab, window, cx| state.select_all(window, cx),
        ))
    }
}
// `TextareaMode`'s and `EditorMode`'s implementations live with the textarea
// and editor code, next to the features they dispatch to.

/// Textarea state for suggestions from the application's provider, marks, spell
/// checking, a keybinding scheme, and an optional line-number gutter.
///
/// The textarea keeps its own font and doesn't parse the text. Language
/// features belong to [`EditorExtras`].
#[derive(Default)]
pub struct TextareaExtras {
    pub(crate) suggestions: super::suggestions::Suggestions,
    pub(crate) marks: super::marks::Marks,
    pub(crate) spelling: super::spelling::Spelling,
    pub(crate) line_number: bool,
    pub(crate) keymap: super::keymap::KeymapSettings,
}

/// State for language features specific to the code editor.
pub struct EditorExtras {
    pub(crate) lsp: Lsp,
    pub(crate) decorations: DecorationCollections,
    pub(crate) range_decorations: DecorationCollections<RangeDecoration>,
    pub(crate) inline_completion: InlineCompletion,
    pub(crate) context_menu_content: ContextMenuContent,
    pub(crate) hover_popover: Option<HoverPopoverState>,
    pub(crate) hover_definition: HoverDefinition,
    pub(crate) context_menu_task: Task<anyhow::Result<()>>,
}

impl Default for EditorExtras {
    fn default() -> Self {
        Self {
            lsp: Lsp::default(),
            decorations: DecorationCollections::default(),
            range_decorations: DecorationCollections::default(),
            inline_completion: InlineCompletion::default(),
            context_menu_content: ContextMenuContent::default(),
            hover_popover: None,
            hover_definition: HoverDefinition::default(),
            context_menu_task: Task::ready(Ok(())),
        }
    }
}
