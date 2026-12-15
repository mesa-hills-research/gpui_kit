# Input module layout

The public module is `gpui_base::input`. Its implementation uses four directories:

- `base/` contains the shared text editing engine. It handles state, layout,
  cursor movement, selection, touch selection, masking, native integration,
  and painting.
- `input/` contains the single-line `Input` element and `InputState` facade.
- `textarea/` contains the multiline `Textarea` element and `TextareaState` facade.
- `editor/` contains the `Editor` element and `EditorState` facade. It also
  handles display mapping, highlighting, search, diagnostics, decorations,
  indentation, and LSP integration.

Keep public re-exports in `mod.rs` so moving files doesn't change callers'
imports. Explicit `#[path]` declarations in the root preserve internal module
relationships without adding the directories to public paths.
