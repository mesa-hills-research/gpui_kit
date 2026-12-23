# Presses on a new dialog

A dialog can appear under the pointer while the user is still clicking, or while they type. These
files say which presses then count. `crates/kit/tests/dialog_presses.rs` plays them on a real dialog,
and any other implementation of the rule can play them too. They are plain JSON with no GPUI types.

## The rule

1. A dialog ignores every press on it and on its backdrop until the first one that comes at least
   `guard` ms after the dialog was first drawn and belongs to a run of clicks that started after it
   was drawn. From that press on, all of them count.
2. Enter that's down when the dialog is first drawn counts for nothing until it's released.
3. If a key opened the dialog, a new press of Enter counts at once. If a press opened it, or it
   appeared by itself, Enter counts once `guard` ms have passed. One that went down earlier counts for
   nothing until it's released.
4. An application may ask a server before it opens the dialog that a key asked for. So a dialog that
   appears by itself counts as opened by a key if the last thing the user pressed, less than `late` ms
   before, was a key that gives a command. Those are Delete, Backspace, the F keys, and any key with
   Ctrl, Cmd, or Alt. Someone who types, or moves through a list, asks for no dialog.
5. Escape always counts.

A press that is ignored does nothing anywhere else either.

`guard` is 500. That's the time in which Windows and GTK count two presses as a double click, and in
recordings of 14 people, 88% of second presses in one place came within it. The run of clicks is the
system's own count, so it follows the user's double-click setting where that is longer.

`late` is 1000. It isn't measured.

An application can change `guard`, or turn off rules 1 and 3 with `false`. Rule 2 always holds.

## The files

```json
{
  "version": 1,
  "name": "The second click of a double click",
  "drawn": 96,
  "steps": [
    {"at": 0, "press": 1},
    {"at": 80, "release": true, "opens": true},
    {"at": 200, "press": 2, "counts": false}
  ]
}
```

Times are in milliseconds. `drawn` is when the dialog is first drawn. The steps before it happen on
the page behind it, and the one with `opens` opens it. If there is none, the dialog appears by itself.
With `"typing": true` in the file, a text field on the page has the focus.

| Step | What happens |
|---|---|
| `"press": 2` | A mouse button goes down on a control in the dialog, with the system's click count |
| `"release": true` | The button goes up |
| `"key": "enter"` | A key goes down. While it's held, more of these follow |
| `"key_up": "enter"` | The key goes up |

Each press and key after `drawn` says in `counts` whether the control, or the dialog for a key, gets
it. The dialog stays open whatever it gets.
