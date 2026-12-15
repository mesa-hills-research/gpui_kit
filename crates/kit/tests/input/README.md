# Input UI regression tests

The [`input.rs`](../input.rs) target mounts the production `Input`, `Textarea`, and
`Editor` components under the usual window `Root`. It tests pointer hit detection,
keyboard bindings, focus routing, and rendered state together. Each module groups
related user workflows.

After changing Input, run the full regression suite from the repository root in
Bash (Git Bash on Windows):

```sh
script/test-input
```

The script runs Base tests for editing, IME, and tokens, Component tests for
InputGroup and overlays, and Kit tests for input, focus, touch selection, and
keyboard helpers. CI runs these targets on Linux, macOS, and Windows.

For a quicker check of editing and focus:

```sh
cargo test -p mhr-gpui-kit --features test-support --test input --test input_focus --locked
```

To investigate one area, add its module name after `--`, for example:

```sh
cargo test -p mhr-gpui-kit --features test-support --test input --locked -- history::
```

To list the selected cases without executing them, append `-- --list` to the
combined command above. To rerun one workflow with an exact name:

```sh
cargo test -p mhr-gpui-kit --features test-support --test input --locked -- history::paste_is_atomic_and_separate_from_surrounding_typing --exact
cargo test -p mhr-gpui-kit --features test-support --test input_focus --locked -- reverse_tab_cycles_three_inputs_with_passive_addons --exact
```

Report the revision, platform, command, and actual outcome of each run.

Keyboard tests use the platform's own command bindings. A local Linux pass
doesn't replace the macOS and Windows CI jobs. If keys or results differ by
platform (for example, Home on macOS or Ctrl-Right on Windows), the test uses
`platform::each` in [`platform.rs`](platform.rs) to run once per platform.
It binds that platform's keymap, sends keystrokes through `Keys`, and checks the
expected results. A run on any system checks all three keymaps and names the
keymap in any failure.

## Regressions found by this suite

- `constraints::disabled_single_and_double_click_do_not_focus_the_editor` checks
  that single and double clicks on a disabled input don't focus its editor.
  `constraints::enabling_a_disabled_input_allows_mouse_focus_and_replacement`
  covers enabling the input separately.
- `textarea::selection_across_soft_wraps_copies_and_replaces_buffer_text` checks
  that Shift-Down keeps the selection anchor and reaches the same visual row as
  Down even when a logical line spans multiple wrapped rows.

Run either case from the repository root:

```sh
cargo test -p mhr-gpui-kit --features test-support --test input --locked -- constraints::disabled_single_and_double_click_do_not_focus_the_editor --exact
cargo test -p mhr-gpui-kit --features test-support --test input --locked -- textarea::selection_across_soft_wraps_copies_and_replaces_buffer_text --exact
```

The full `input` target runs these cases without ignoring any. It also checks:

- Selection at document edges, the first vertical move after Alt-click,
  horizontal-to-vertical selection, and End affinity at soft wraps
- Drag autoscroll into newly visible text without jumping to the end of the file
- Suppression of pending completion and inline results after cancellation, edits,
  blur, protection changes, or accepting a popup suggestion
- IME selection direction and undo boundaries for canceled preedit on all controls
- Focus in the replacement field through the next frame after toggling replace mode
- Keyboard definition requests without prior hover and after pointer exit. Results
  are rejected after a newer request or a change in text, caret, or focus.

## Recorded workflows

| Module | Interactions |
| --- | --- |
| [`editing.rs`](editing.rs) | Selection direction and replacement, Home/End, deletion boundaries, clipboard normalization, double-click and drag, Enter events, Tab through decorated inputs |
| [`history.rs`](history.rs) | Typing groups, cursor and blur boundaries, atomic paste, restored selections, no-op edits preserving redo, redo branch invalidation, emoji and combining-mark boundaries |
| [`constraints.rs`](constraints.rs) | Read-only/disabled transitions, rejected edits and event counts, owner updates, masking and password privacy, validation, mask formatting, clear button |
| [`textarea.rs`](textarea.rs) | Enter versus submit, multiline clipboard and CRLF, wrapped-row navigation, caret reveal after scrolling, bounded auto-grow, resize reflow |
| [`editor.rs`](editor.rs) | Generated pairs and closers, Unicode inside quotes, language differences, paired deletion and undo, indentation, multi-cursor replacement, search and replace overlays |
| [`completions.rs`](completions.rs) | Provider requests through typed input, popup acceptance/cancellation, keyboard selection, filtered suggestions, completion undo boundaries |
| [`composition.rs`](composition.rs) | IME bridge preedit, commit/cancel, UTF-16 selection direction, and history boundaries |
| [`lifecycle.rs`](lifecycle.rs) | Focus routing across all three controls, selection across parent renders, read-only transitions, unmount/remount with retained state |

The cases in [`input.rs`](../input.rs) also cover duplicate IDs in separate scopes,
rejection of cross-scope keyboard input, and masked values. The table indexes tests
rather than listing every possible interaction. The Base and Component tests in
`script/test-input` cover inline tokens, touch selection, and InputGroup composition.
Kit also has a separate `touch_selection` target.

Completion, code action, inline suggestion, and definition fixtures return fixed
responses through the public provider interfaces without a language server.
The composition fixture calls the public `ElementInputHandler` bridge for the
mounted state. It tests IME protocol methods and the resulting rendered state,
not the platform-installed handler or a real input method.

The disposal test for an in-flight completion uses an inactive window. GPUI's
TestPlatform retains the active window's input handler after removal, so check
active-window disposal separately on the platform.

The vertical selection test with multiple cursors starts immediately after
Alt-click. It checks both replacement ranges and their restoration by Undo.
Moving horizontally first could hide a missing preferred column.

## Operation coverage and review gate

| Operation | Tests | Assertions |
| --- | --- | --- |
| Typing, replacement, direction, empty boundaries | `editing`, `history`, `lifecycle` | text and selection endpoints |
| Character/word/line/document movement and deletion | `editing`, `textarea`, `editor` | platform bindings, Unicode scalar and CRLF boundaries |
| Visual-row and page movement | `textarea` | soft wrap, document edges, preferred columns, short rows, and reversal |
| Pointer selection | `editing`, `textarea`, `editor` | clicks, Shift-click, word/paragraph selection, drag direction, autoscroll, and multi-cursor placement |
| Clipboard and history | `history`, `constraints`, `editor`, `lifecycle` | sentinels, normalization, undo/redo branches, restored ranges |
| Protection, validation, and masking | `constraints`, `lifecycle` | rejected edits, selection/history, callbacks, re-enabling, and password privacy |
| Focus and lifecycle | `input_focus`, `lifecycle` | traversal, addons, Focus/Blur events, parent renders, unmount, and release |
| Multiline layout | `textarea` | caret reveal, scrolling, resize, fixed rows, and bounded auto-grow |
| Code editing | `editor` | pairs, language-specific indentation, block selection, folding, multiple cursors, literal search and replacement |
| Language providers | `completions` | providers, acceptance/cancellation, stale results, failure, focus/protection transitions, inline suggestions, and definition navigation |
| IME protocol | `composition` and Base tests | UTF-16 ranges, preedit replacement, commit/cancel, selection direction, and undo boundaries on all three controls |
| Inline tokens and grouped inputs | Base `input::state::tests::test_inline_token_*` and Component `input::group::tests` | atomic edits, clipboard, IME geometry, addons, and paste hooks |
| Touch selection | Kit `touch_selection` and Base touch tests | long press, handles, copying, and scrolling |

For an ordinary editing change, require the platform CI jobs to pass and add a
regression case for the changed interaction. Check that the case fails before the
fix. Passing the existing suite alone doesn't establish the new behavior. Check
assertions for text and, as appropriate, caret position, selection, focus, or owner
callbacks. You don't need to repeat every input operation manually.

Don't hide a bug by clicking to cancel a pending request, reusing another
control's clipboard contents, or resetting the caret before checking its
direction. Focus cancellation tests activate the window, observe Blur, and use
Tab to restore focus. They release provider responses explicitly.

Movement follows Unicode scalar boundaries and treats CRLF as one newline.
The tests preserve that behavior. They don't guarantee grapheme-cluster movement
for combining marks or ZWJ emoji. Duplicate-line and move-line commands, regex
search, and Shift-Page selection aren't implemented.

The [`input_focus.rs`](../input_focus.rs) target tests repeated Tab and Shift-Tab
cycles with passive prefixes and suffixes, addon button focus and activation,
and clicks in the body of a Textarea or Editor before editing. Run it alongside
`input` when changing focus routing. A module filter on `input` won't select it.

## Example workflows

- History: type a prefix, paste from the test clipboard, then type a suffix.
  Check that Undo and Redo preserve the expected edit boundaries. See
  `history::paste_is_atomic_and_separate_from_surrounding_typing`.
- Textarea: set submit keys, press each Enter chord on each platform's keys,
  and check the emitted Enter event and the resulting text separately. See
  `textarea::submit_keys_submit_and_the_other_enters_break_lines`.
- Editor: type a completion trigger, inspect the popup, accept with Enter,
  then verify text and Undo boundaries. See `completions.rs`.
- Focus: repeatedly traverse decorated inputs in both directions, allow queued
  focus callbacks to settle, then type into the destination. See `input_focus.rs`.

## Writing a regression case

Start with the shortest sequence of user actions that reproduces the bug.
Call `gpui_kit::init` and mount the real component with `gpui_kit::open_window`.
Retain its state and give it a stable ID. Click the component, send keyboard or
pointer events, and check the result after each meaningful step. See
[`lifecycle.rs`](lifecycle.rs) for an example covering all three controls.

Use `window.input` for typing and `window.press` for commands like Enter, Backspace,
and Undo. If the binding varies by platform, use `platform::each` and the `Keys`
methods like `keys.line_start()` or `keys.word("backspace")`. A command sends
native key-down and key-up events. Don't simulate Enter with an IME newline.
Typing Unicode with `window.input` doesn't test the OS input method.

Put data on the test app's clipboard and send the Paste shortcut. Calling
`set_value`, `replace_all`, `undo`, or a private event handler to perform the
interaction would bypass routing. Use public setters for initial fixtures and
explicit updates from an external owner.

Check important interactions two ways:

- Take a fresh `window.find(...)` snapshot for the exposed value or focus.
  Snapshots are immutable. Don't reuse one to check a later frame.
- Check public state or an owner event for selection, cursor, text, or callback
  behavior. Password snapshots omit text. Read retained state only to confirm
  the edit without exposing the password through accessibility.

Leave `update_window` before checking deferred owner callbacks. Use
`cx.run_until_parked()` for queued work or `wait_for` for a bounded asynchronous
wait. Don't add wall-clock sleeps.

History tests that rely on focus or blur callbacks must first call
`window.activate_window()` inside `cx.update_window` and let queued work finish.
Assigning a focus handle alone doesn't trigger active-window callbacks. See
`history::blur_splits_typing_without_moving_the_caret`.

For geometry, check relationships like caret containment, scroll direction, or
relative height instead of pixel constants that depend on the font.

For a bug fix, confirm the test fails before the fix and passes afterward. Name
it after the behavior the user sees. Include the boundary that caused the failure,
for example Unicode, selection direction, a read-only transition, a no-op edit,
or a focus change.

## What a passing run establishes

A passing run covers the recorded interactions in the configurations you tested.
Base tests also cover editing algorithms, IME composition state transitions, and
language-specific parsing. Neither suite covers every document, language,
configuration, or event order.

Changes to native input-method integration, accessibility adapters, or drawing
still need the corresponding platform checks:

- Full OS IME composition, candidate windows, and keyboard layouts need a real
  platform input method. Typing Unicode into the test window does not exercise
  those facilities.
- An exposed value/focus snapshot does not dispatch an OS accessibility action.
  Test packaged-app Focus/SetValue and screen-reader behavior using the
  [accessibility testing guide](../../../../docs/ACCESSIBILITY-UI-TESTING.md).
- Layout/state assertions do not compare pixels. The separate macOS Metal
  `rendering` target checks selected drawing contracts.
- Real clipboard integration and system context menus also need platform
  coverage when those adapters change.

For ordinary editing changes, run the suite and existing Base regressions and
review the case for the changed behavior. For platform changes, include the
results of the relevant platform checks in the pull request.
