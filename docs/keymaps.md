# Keybinding schemes

Each textarea uses one keybinding scheme at a time. The default is CUA with the platform's
usual shortcuts. You can also choose Emacs or Vim. For example, use
`TextareaState::keymap(Keymap::Vim)` to start in Vim and `set_keymap` to switch at run time.

This guide explains how to work on the schemes themselves.

## Source files

```
crates/base/src/input/textarea/keymap/
  mod.rs        Keymap, KeymapPlatform, CursorShape, KeymapState, the textarea's API, dispatch
  common.rs     keys every scheme shares while editing: arrows, Backspace, Enter, Tab, Escape…
  commands.rs   editing commands any scheme can bind (paragraphs, lines, case, transpose)
  cua/          CUA: its tables, and the commands it binds beyond the engine's
  emacs/        Emacs: its table, EmacsState (the mark, the kill ring) and its own actions
  vim/          Vim: its table, VimState (the mode) and its own actions, one module per area
  switching.rs  tests for switching schemes while one is in use
  test.rs       KeymapTest, for driving a textarea with keystrokes in tests
```

`mod.rs` calls these functions in the active scheme's module:

| Function | What it does |
|---|---|
| `bindings(platform)` | Returns the scheme's binding table for one platform |
| `new_state()` | Returns a new `KeymapState` for one textarea or `None` |
| `register_actions(element, entity, window)` | Registers actions specific to the scheme |
| `typed_text(state, text, window, cx)` | Inspects typed text before insertion. Returns `true` to suppress it. |
| `on_render(state, cx)` | Updates state before rendering to account for external changes like a mouse selection |

Emacs implements the first four functions. Vim implements all five. CUA doesn't store state or
intercept typed text, so it implements only `bindings` and `register_actions`. The engine
registers [CUA](#cua) actions on every input.

Keep changes specific to a scheme in its module. Append commands shared by two schemes to
`commands.rs` and list them in the module documentation in `mod.rs`.

## Key contexts

Every input element has the key context `Input` and a `keymap` entry. The entry is `cua` for
single-line inputs and editors. For a textarea it's the active scheme.

The engine registers all schemes' actions on textareas and CUA actions on every input. Only the
key context determines which scheme handles a key. Each scheme binds keys in the context
returned by `Keymap::context()`, for example `Input && keymap == emacs`.

Use `KeymapState::key_context` to add entries for the scheme's state. Extend the scheme's
context for bindings that depend on those entries:

```rust
let normal = format!("{} && vim_mode == normal", Keymap::Vim.context());
bind("d d", DeleteLine, &normal)
```

At the same depth, the last binding wins. The engine adds the complete tables for CUA, Emacs,
and Vim in that order. To override a key from `common::bindings`, bind it again later in the
scheme's table. App bindings in plain `Input` apply to every scheme.

## Binding per platform

Pass the platform to the function that builds the table instead of using `#[cfg]`. This lets
tests on Linux check the macOS and Windows tables too:

```rust
pub(super) fn bindings(platform: KeymapPlatform) -> Vec<KeyBinding> {
    let cx = Keymap::Emacs.context();
    let mut bindings = common::bindings(platform, cx);
    bindings.push(bind("alt-f", MoveToNextWord, cx));
    if platform.is_macos() {
        bindings.push(bind("cmd-c", Copy, cx));
    }
    bindings
}
```

Follow these conventions:

- For CUA system shortcuts use `platform.primary()`. It returns Cmd on macOS and Ctrl elsewhere.
  Don't use GPUI's `secondary-` in the tables. It depends on the platform running the code.
- In Emacs, Meta is Alt on Windows and Linux and Option on macOS. Write it as `alt-` on all
  platforms. On macOS, Cmd shortcuts still handle the clipboard, history, and Select All.
  Cmd-Left and Cmd-Right move to the start and end of the line.
- Vim uses the same keys on every platform.

## State for modal schemes

For a scheme with per-textarea state, implement `KeymapState` and return a new instance from
`new_state`. The textarea creates one each time it switches to the scheme.

- `key_context` adds entries like `vim_mode = normal` to the key context.
- `cursor_shape` returns `Bar`, `Block`, or `Underline`.
- `mode_label` returns a short name the app can display, for example `NORMAL`.
- `accepts_text_input` determines whether typed text is inserted. The platform uses it to
  decide when to try bindings first for printable keys.
- `caret_offset` sets the caret position when a scheme supplies its own. Vim's visual modes
  put the caret on the last selected character. Other selections then have no caret.

The state receives every edit through `adjust_for_edit`. Use it to keep stored offsets like the
Emacs mark on the same text.

`set_keymap` discards the old scheme's state. Vim starts in normal mode and Emacs starts with
no mark or prefix argument. The default caret reverts to a bar. The selection and undo history
belong to the text and survive a switch. Keep anything that should reset in the scheme's state.

Actions access the state with `state.keymap_state_mut::<VimState>()`. After changing it, call
`cx.notify()` to update the key context, caret, and label. Commands that take the next character
can read it in `typed_text` before insertion. Examples include Vim's `f{char}` and `r{char}`.

## The smooth caret

The caret glides only for movements recorded with `caret_motion`. Use it for typing, Backspace,
and moves by character or word. Wrap the move in `caret_motion` as Vim does for `h`, `l`, `w`,
`b`, and `e`:

```rust
state.caret_motion(CaretMotion::Word, |state| state.move_to(offset, None, cx))
```

Every other movement puts the caret in place at once.

## Testing

`KeymapTest` opens a focused textarea with one scheme and one platform's tables. It checks the
text, selection, and caret against a string with markers. Use `ˇ` for the caret and `«` and `»`
to enclose a selection. The caret defaults to `»`. Write `«ˇ` to put it at `«` instead.

```rust
#[gpui::test]
fn ctrl_k_kills_to_the_end_of_the_line(cx: &mut TestAppContext) {
    let mut test = KeymapTest::new(cx, Keymap::Emacs, KeymapPlatform::Linux, "heˇllo\nworld");
    test.keys("ctrl-k");
    test.assert("heˇ\nworld");
    test.keys("ctrl-y");
    test.assert("helloˇ\nworld");
}
```

`keys` sends space-separated keystrokes and `type_text` simulates typing through an input
method. Use `dispatch` to send an action and `mode_label` and `cursor_shape` to read the
scheme's state. To run a scheme's tests, specify its module:

```sh
cargo test -p mhr-gpui-kit-base --lib --locked -- input::keymap::emacs
```

## CUA

Single-line inputs and editors always use CUA, regardless of the textarea's scheme. The engine
registers the `cua` actions from `cua/commands.rs` on every input. It registers commands from
`commands.rs` only on textareas. For example, Ctrl-T on macOS is bound to `TransposeCharacters`
and transposes characters only in textareas.

Each table follows the platform's own text views:

| | macOS (Cocoa) | Windows (Word, Notepad) | Linux (GTK) |
|---|---|---|---|
| By word | Option-Left moves to the start of a word and Option-Right to its end | Ctrl-arrows move to word starts and stop at line starts and ends | Ctrl-arrows work like Option-arrows on macOS |
| By paragraph (a line) | Option-Up moves to the line's start, then to the previous line's start. Option-Down moves to the end, then to the next line's end. | Ctrl-Up works like Option-Up on macOS. Ctrl-Down moves to the next line's start. | Ctrl-Up and Ctrl-Down work like Option-Up and Option-Down on macOS. |
| Home, End, Page Up, Page Down | Scroll without moving the caret. Shift-Home and Shift-End select to the start and end of the text. | Move the caret along the line or by a page | As on Windows |
| Redo | Cmd-Shift-Z | Ctrl-Y, Ctrl-Shift-Z | Ctrl-Shift-Z, Ctrl-Y |
| Clipboard | Cmd-X, Cmd-C, and Cmd-V | Ctrl-X, Ctrl-C, Ctrl-V, Shift-Delete, Ctrl-Insert, and Shift-Insert | As on Windows |

Word commands use the engine's Unicode word boundaries. `snake_case` and `café` each count as
one word. A run of punctuation also counts as a word. Windows stops at every word start,
including punctuation, and at both ends of each line. Ctrl-Backspace at the start of a line
therefore joins it to the line above.

Menus show the last binding for an action, so put the platform's usual shortcut last:

- Bind Ctrl-X, Ctrl-C, and Ctrl-V after Shift-Delete, Ctrl-Insert, and Shift-Insert.
- Bind Ctrl-Z after Alt-Backspace. Windows edit controls and Office still support Alt-Backspace
  as the original CUA shortcut for Undo. Leave it unbound on Linux.
- Both Windows and Linux accept Ctrl-Y and Ctrl-Shift-Z for Redo. Put Ctrl-Y last on Windows
  and Ctrl-Shift-Z last on Linux. GNOME and KDE use Ctrl-Shift-Z. GTK text widgets and many
  Linux apps also accept Ctrl-Y.

Leave Insert unbound because the editor has no overwrite mode.

On macOS the Fn keys scroll as in NSTextView. Option-Page Up, Option-Page Down, and Ctrl-V move
the caret by a page. Ctrl-K cuts to the end of the line. As in Cocoa, consecutive kills append
to an app-wide kill buffer separate from the clipboard. Ctrl-Y inserts its contents.

Cmd-F and Ctrl-F search. Cmd-Option-F, Cmd-Shift-F, and Ctrl-H replace. Inputs without search
support pass the shortcut to the app so it can handle its own search. Shift-F10 and the Menu
key open the context menu.

`cua/tests.rs` sends every binding in each platform's table to a textarea and checks the text,
selection, and caret. A separate table lists each platform's actions for keys that differ.
Add a test case for each new binding or the coverage check will fail.

## Emacs

Each textarea has its own `EmacsState`. It stores the mark, a 16-entry mark ring, a 120-entry
kill ring, and the prefix argument being typed. Every key runs an Emacs action like
`emacs::KillLine`. Each action starts by taking the prefix argument and the state left by the
previous command. The module separates motion, kill, and edit commands into `motion.rs`,
`kill.rs`, and `edit.rs`. The binding table, state, mark, and prefix argument are in `mod.rs`.

### Regions and selections

The region is the selection. `C-Space` sets the mark at the caret and activates it. Motions
then extend the selection from the mark. The mark stays active as long as it anchors the
selection. A click, Shift selection, or edit deactivates it.

A Shift selection is also a region. `C-w` kills it and a motion collapses it before moving
from the caret. Typing or yanking replaces the selection as in Emacs's `delete-selection-mode`.
Without a selection, `C-w` and `M-w` use the text between the caret and the mark even if the
mark is inactive.

### Consecutive commands

Consecutive kills form one kill ring entry. `M-y` must follow `C-y`. Each command records what
it did along with a fingerprint of the text revision and selections. The next command compares
that fingerprint with the current one. An intervening edit or caret move breaks the sequence,
whether caused by an engine action or a click.

Prefix arguments pass to the next command the same way. They repeat motions, kills, deletions,
transpositions, case changes, and typed text. The mode label shows the argument as you type it,
for example `C-u 4`.

Each textarea has its own kill ring, but every kill also goes to the clipboard so other
textareas can use the latest kill. Before yanking with `C-y`, Emacs adds any new clipboard text
to the ring. This includes text copied in another app or with Cmd-C on macOS.

### Platform shortcuts

The tables differ only in the Cmd shortcuts on macOS.

- Meta is Alt on Windows and Linux and Option on macOS. Cmd-A, Cmd-C, Cmd-X, Cmd-V, Cmd-Z, and
  Cmd-Shift-Z keep their system meanings on macOS. Cmd-Left and Cmd-Right run `C-a` and `C-e`
  and extend an active region. Cmd-Shift-Left and Cmd-Shift-Right select as Shift-Home and
  Shift-End do.
- Escape followed by a key is equivalent to Meta with that key. GPUI waits up to a second for
  the next key. A lone Escape reaches the textarea and app after that second.
- Ctrl-Space switches input sources by default on macOS. Some Linux input methods also use it.
  You can set the mark with `C-@` instead.
- On Windows, GPUI handles Alt keys itself. You can open `AppMenuBar` menus with the pointer or
  an Alt shortcut. While the textarea has focus, Emacs Meta bindings take precedence over menu
  shortcuts and app bindings outside the textarea's context like Alt-F for File.

### Application actions

`C-x C-s` dispatches `SaveBuffer` and `C-x C-w` dispatches `WriteFile`. Handle these actions in
the app with `on_action`. Alternatively, bind the app's own save actions to those keys in
`Keymap::Emacs.context()`. Those bindings take precedence.

In a `searchable` textarea, `C-s` and `C-r` open the search panel and move to the next or
previous match. Without the panel they dispatch `Search` for the app's own search interface.

### Unsupported Emacs commands

Inside the search panel the field uses CUA. Enter and Shift-Enter move between matches.
`C-s` and `C-r` don't work there yet. The remaining incremental search commands are also
unsupported, along with `C-l`, `M-q`, `M-z`, `M-SPC`, `C-x C-t`, `C-M-` keys, registers,
rectangles, keyboard macros, and counts for undo and Enter.

## Vim

Vim lives in `keymap/vim/`:

```
vim/
  mod.rs        VimMode, VimState, the actions, and running them
  bindings.rs   the binding table
  text.rs       lines, character classes, and a cursor that steps the way Vim's does
  motion.rs     motions
  object.rs     text objects
  operator.rs   operators and the regions they act on
  normal.rs     counts, normal mode's commands, undo and `.`
  insert.rs     insert and replace modes
  visual.rs     the visual modes
  register.rs   registers
  search.rs     searching, and Vim's patterns
  ex.rs         the command line and Ex commands
  tests/        tests by area
```

### Key dispatch

Each key binds to an action in the current mode's context. The state adds the following entries
to the key context:

| Entry | Values |
|---|---|
| `vim_mode` | `normal`, `insert`, `replace`, `visual`, `operator`, `waiting`, or `command`. Use `waiting` while a key like `f` waits for a character and `command` while the command line is open. |
| `vim_visual` | `char`, `line`, or `block` in visual mode |
| `vim_operator` | The operator waiting for a motion, for example `delete` |
| `vim_count` | Present while a count is being typed so `0` continues the count |

A multikey command can use a single binding like `g g` or `i w`. An operator can instead change
the context for subsequent keys. For example, `d` sets `vim_mode == operator` so another `d`
runs the doubled form. Neither approach relies on a timeout. In a mode that doesn't insert
text, a prefix with no binding of its own waits indefinitely for the next key.

Every action runs through `update`. It removes `VimState` from the textarea so the command can
borrow both. Before running the command, `update` accounts for changes made outside Vim. A
mouse selection starts visual mode. A caret past the end of a line moves back to the last
character.

A motion returns a `Target` with its destination and the range an operator should use. The
range can exclude the destination, include it, or cover whole lines. `Region::for_motion`
applies Vim's rules for exclusive motions ending at the start of a line. Operators act on a
`Region` of characters, lines, or a block. Word motions follow Vim's `fwd_word`, `bck_word`,
`end_word`, and `bckend_word`. On the last word of a line, `dw` keeps the line break. `cw` changes
to the end of the word.

Every text change is a `Command`. Pressing `.` repeats the command with its count, register, and
subsequent inserted text. When insertion ends, Vim reads the inserted text from the undo
history. Repeating the command inserts exactly that text whether it came from typing, an input
method, an accepted suggestion, or a closing bracket. `UndoManager::group_since` combines all
edits since the command started into one undo step.

Visual mode stores the anchor and head in the state and selects the text between them,
including the character under the caret. The textarea uses `caret_offset` to draw the caret on
that character. A block has one selection per row, so `I`, `A`, and `c` use the textarea's
multiple cursors to type into every row.

Vim shares registers across buffers. The kit stores them in an app global so you can yank in
one textarea and paste in another.

### Extending Vim

- For a motion, add a `Motion` variant, a case in `Motion::evaluate`, and a key in the `motions`
  list in `bindings.rs`. The motion then works after every operator, in visual mode, and with
  counts.
- For a text object, add an `Object` variant, a range in `object.rs`, and a key in `objects`.
- For an operator, add an `Operator` variant, a `vim_operator` name, a case in `apply_operator`,
  and a key in `operators`.
- For a command that changes text, add a `Command` variant and a case in `VimState::execute`
  so `.` can repeat it.
- For an Ex command, add a name in `run_ex`. Unknown commands are dispatched to the app as
  `VimCommand`.

### What it covers

- Modes include normal, insert, replace (`R`), visual, visual line, visual block, and
  operator-pending. The labels are `NORMAL`, `INSERT`, `REPLACE`, `VISUAL`, `VISUAL LINE`,
  `VISUAL BLOCK`, and `O-PENDING`. While you type a command the label shows the command line.
  The caret is a block in normal and visual modes and a bar in insert mode. It becomes an
  underline in replace mode and while an operator or a key like `r` waits for input.
- Counts apply to motions, operators (`2d3w`), inserts (`3ix`), puts, `r`, `~`, `J`, Ctrl-A, and `.`.
- Motions: `h` `j` `k` `l` and the arrows, Backspace and Space across lines, `gj` `gk`, `w` `b`
  `e` `ge` and `W` `B` `E` `gE`, `0` `^` `$` `g_` Home End, `+` `-` `_` Enter, `gg` `G`
  `{count}G` `{count}%`, `f` `F` `t` `T` `;` `,`, `%`, `{` `}`, `H` `M` `L`, Ctrl-D Ctrl-U
  Ctrl-F Ctrl-B, and `/` `?` `n` `N` `*` `#`.
- Operators: `d` `c` `y` `>` `<` `g~` `gu` `gU`, doubled for lines, and `D` `C` `Y` `x` `X` `s` `S`
  `r` `~` `J` `gJ`, Ctrl-A, and Ctrl-X.
- Text objects: `iw` `aw` `iW` `aW`, `i"` `a"` `i'` `a'` `` i` `` `` a` ``, `i(` `a(` `ib` `ab`,
  `i[` `a[`, `i{` `a{` `iB` `aB`, `i<` `a<`, `it` `at`, and `ip` `ap`. Brackets nest across lines,
  and repeating the object in visual mode extends the selection to the next enclosing pair.
- Registers include the unnamed register and `a`–`z` (use `A`–`Z` to append). Use `0` for the last
  yank, `1`–`9` for deleted lines, `-` for smaller deletions, `_` for the black hole, and `+` or `*`
  for the system clipboard. You can also read `.`, `/`, and `:`. The put commands `p`, `P`, `gp`, and
  `gP` support characters, lines, and blocks with counts.
- Use `u` to undo and Ctrl-R to redo. Each insert is one step. The `.` command repeats the
  change with the typed text.
- In visual modes, motions and text objects extend the selection. Operators act on the
  selection. Use `o` or `O` to swap ends and `gv` to reselect the last selection. Use `p` to
  replace it, `r` to fill it, and `I` or `A` to type before or after a block.
- Enter insert mode with `i`, `a`, `I`, `A`, `gI`, `o`, or `O`. Escape, Ctrl-[, and Ctrl-C return to
  normal mode. Insert mode supports Ctrl-W, Ctrl-U, Ctrl-H, Ctrl-T, and Ctrl-D. Use Ctrl-R with
  a register, Ctrl-V with a key, and Ctrl-N or Ctrl-P in the suggestion menu. In replace mode,
  Backspace restores the original text.
- The command line supports `:{n}`, `:$`, `:d` and `:y` with a register, `:noh`, `:u`, and `:red`.
  Use `:s/pattern/replacement/[gIi]` on a line, a range, or the visual selection. Ranges support
  `%`, `n,m`, `.`, `$`, and `'<,'>` with offsets `+n` and `-n`. The commands `:w`, `:q`, `:wq`, `:x`,
  `ZZ`, and `ZQ` dispatch `VimWrite` and `VimQuit` for the app to handle. Other unrecognized
  commands dispatch `VimCommand`.
- Patterns: Vim's magic syntax, `\v` for very magic, `\c` and `\C` for case, and `\<` `\>`
  for word edges. Plain patterns are highlighted with the textarea's search.

### Around Vim

- Escape in insert mode closes an open suggestion first, then leaves insert mode.
- Shift-F10 and the Menu key open the context menu in normal and visual mode, as in the others.
- Vim follows Unix conventions on all platforms. Ctrl-V starts visual block mode. In insert
  mode it inserts the next key literally. Platform clipboard and history shortcuts still work
  if they don't conflict with Vim. On macOS these include Cmd-C, Cmd-X, Cmd-V, Cmd-A, Cmd-Z,
  Cmd-Shift-Z, and Cmd-F. On Windows and Linux use Ctrl-Shift-C and Ctrl-Shift-V. As in MacVim,
  Cmd-Left and Cmd-Right on macOS act as `0` and `$` for motions and Home and End while typing.
- In modes that use them, Vim takes precedence over app bindings for Ctrl-A, Ctrl-B, Ctrl-C,
  Ctrl-D, Ctrl-F, Ctrl-H, Ctrl-R, Ctrl-T, Ctrl-U, Ctrl-V, Ctrl-W, Ctrl-X, and Ctrl-[. Vim also
  handles Ctrl-N and Ctrl-P while the suggestion menu is open. Other Ctrl and Cmd shortcuts
  like Ctrl-S, Ctrl-Z, and Cmd-S reach the app.

### Not yet

The following features aren't supported yet:

- Macros (`q`, `@`), marks (`m`, `'`, `` ` ``), and the jump list
- Ctrl-O in insert mode and scrolling with Ctrl-E, Ctrl-Y, `zz`, `zt`, and `zb`
- Sentence objects (`is`, `as`), `gq`, `=`, `.` after a block insert, and `U`
- `:g`, `:normal`, `:set`, `ignorecase`, `smartcase`, and command-line history
- Case changes (`\u`, `\U`) in `:s` replacements and multiline patterns in `:s`

Run Vim's tests with:

```sh
cargo test -p mhr-gpui-kit-base --lib --locked -- input::keymap::vim
```
