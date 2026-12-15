# Accessibility-driven UI testing

Check the automated UI tests first. Only check behavior manually if it needs
a real window system and the tests don't cover it. Use the macOS accessibility
tree by default for focus, keyboard input, selection, menus, and other behavior
that depends on window state.

## Start the application

Run the Story gallery as a signed macOS application bundle:

```sh
./script/run-story-macos
```

Don't use `cargo run` directly for accessibility testing. macOS can't reliably
identify an unbundled executable as an application. The script builds
`/tmp/GPUIComponentStory.app`, assigns the stable bundle identifier
`com.longbridge.gpui-component-story`, signs it locally, and starts its binary.

## Drive the accessibility tree

1. Read the complete accessibility tree for
   `com.longbridge.gpui-component-story`.
2. Locate controls by role, accessible label, placeholder, and current value.
3. Prefer actions on accessibility element indexes over screen coordinates.
4. After every state-changing action, fetch the tree again. Element indexes
   can change. Check the current tree before reusing an index.
5. Assert behavior from semantic properties such as role, enabled/settable
   state, value, label, focus, selection, and exposed secondary actions.
6. Use screenshots only when the accessibility tree cannot express a visual
   requirement. Coordinate input is a fallback, not the default.

The gallery search field can navigate directly to a story. For example, set
the `Search…` text field to `Input` to expose the Input story controls in the
tree.

## Keyboard interaction tests

Use real key events after focusing the target through the accessibility tree.
For editable components, check the following interactions as they apply to
the change:

- Typing and editing values
- Focus and keyboard navigation
- Moving and replacing selections
- Undo and redo
- Backspace versus Forward Delete
- Paste, cut, Enter, Escape, and other command boundaries
- Accessibility behavior for disabled, read-only, and secret values

Read the tree after each checkpoint and assert the control's exposed value.
For undo history, a representative sequence is:

```text
type "ab" -> Left -> type "x" -> value "axb"
Undo                                -> value "ab"
Undo                                -> empty
Redo                                -> value "ab"
```

Check that a no-op edit leaves the redo branch intact. For example, press
Backspace at offset zero.

## Manual verification evidence

When manual accessibility verification is needed, report:

- The app and story you tested
- The accessibility roles and labels you used to find controls
- The input sequence and values you observed at each checkpoint
- Any checks that required screenshots or screen coordinates

Report automated test, formatting, and lint results separately from manual
checks. Keep Rust unit and integration tests for the same state transitions.
Before requesting a manual check in review, identify the specific behavior the
automated tests miss.
