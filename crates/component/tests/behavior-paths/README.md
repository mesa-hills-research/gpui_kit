# Recorded input for the details of behavior

Each folder has the cases of one detail in [docs/behavior.md](../../../../docs/behavior.md). A file is a
short recording of input, with what the rule should decide after each step. The rules are in
`crates/base/src/behavior`, and their tests play these files. The files are plain JSON with no GPUI types,
so any other implementation of a rule can play them too.

## The files

```json
{
  "version": 1,
  "name": "The next two rows stay in sight, and the list moves only when they would leave it",
  "contextRows": 2,
  "list": {"height": 200, "content": 308, "rows": [{"y": 4, "height": 30}, {"y": 34, "height": 30}]},
  "steps": [
    {"at": 0, "select": 1, "expect": {"top": 0}}
  ]
}
```

- `name` says what the file shows. `source` says which recording a path came from, if it came from one.
- A file can set the numbers of its detail under the detail's name, such as `contextRows`. Numbers it
  leaves out are the kit's.
- `steps` are in order. `at` is the time in milliseconds from any fixed start. Lengths are in logical
  pixels.
- `expect` describes the state after the step. A step without it still runs, and a key that's missing
  isn't checked.

Use doubles, and stay with `+`, `-`, `*`, `/`, and comparison. The results are then the same in every
language.

## context-rows

A list scrolls just enough to show a row that a key chose, with the next `contextRows` rows on either
side of it.

1. The rows on one side may take at most a third of the list's height. Rows that don't fit in it don't
   count.
2. If there are no rows beyond these at one end, the list scrolls all the way there.
3. The chosen row itself always shows whole if it fits. Beside a tall row there may be no space for the
   others.

`list` has the list's `height`, the height of its `content` with the padding, the `rows` by their place in
the content, and where the list is scrolled to at first (`top`, 0 if it's missing). Labels and disabled
rows are rows. Separators aren't. Each step has `select`, the index of the row that a key chose. It
expects `top`.

## loading-delay

An indicator shows only when the work takes longer than `showAfter` ms, and then it stays for at least
`stayFor` ms. Work that starts again while the indicator stays keeps it. Both numbers are in
`loadingDelay`.

Each step has one of these, with the value `true`.

| Key | Meaning |
|---|---|
| `start` | Work started. |
| `stop` | Work ended. |
| `tick` | Time passed. |

It expects `visible`, whether the indicator shows, and `wakeAt`, when to look again if nothing else
happens. Timers can be late, so a step may come after `wakeAt` without a `tick` before it.

## fill-gaps

Every place in a list belongs to a row. The space between two rows is split between them, and a place
halfway belongs to the later one. The padding at the edges goes to the nearest row. Separators, labels,
and disabled rows take their share and choose nothing.

`menu` is the list's rectangle and `rows` are the rows' in window coordinates. Rectangles include their
left and top edges but not their right and bottom ones. Each step has `move`, where the pointer is. It
expects `row`, the index of the row it belongs to, or `null` outside the list. A scrollbar belongs to no
row either, but no file has one.

## pointer-slack

After a key, the pointer takes the highlight back only when it has moved more than `pointerSlack` px from
where it lay. A list that comes up under the pointer starts as after a key. A move that reports the same
place never counts, and a press counts at once. The rule hears of moves outside the list too.

`pointer` is where the pointer lay when the list came up, if that matters. Each step has one of these.

| Key | Value | Meaning |
|---|---|---|
| `move` | `{"x", "y"}` | The mouse moved here. |
| `press` | `{"x", "y"}` | A mouse button or a finger went down here. |
| `key` | the key's name | A key moved the highlight or changed the rows. |

It expects `takes`, whether the pointer takes the highlight.

## type-ahead

Letters typed within `typeAhead` ms of each other form one search, which goes to the next row that starts
with them, from the current row on and around the end. Upper and lower case are the same, and so are a
letter with an accent and one without. If all letters are the same one, the search is that letter, and it
goes on from the row after the current one. A letter that no row matches stays in the search. Only time
ends one.

`rows` are the texts of the rows that can be chosen, and `current` is the index of the highlighted one or
`null`. Each step has `type`, a letter or a space. It expects `row`, the highlighted row after it.

A space that comes when no search is under way presses the row, and never gets to the rule.

## drag-to-choose

What letting go of a mouse button does to a list, such as a menu.

1. The press that opened the list has to move more than 12 px. Otherwise it was a click, and the list
   stays open.
2. After that, letting go over a row chooses it, and letting go outside closes the list. Anywhere else the
   list stays open.
3. A press that begins in the list chooses the row it's let go on, at any distance. Let go anywhere else,
   it leaves the list open.

Each step has one of these.

| Key | Value | Meaning |
|---|---|---|
| `press` | `{"x", "y"}` | The button went down here. With `"in": "list"` it did so in the open list, and otherwise it opened the list. |
| `release` | `{"x", "y"}` | The button was let go here, over what `over` says. |

`over` is `row` for the highlighted row if it can be chosen, `menu` for anything else in the list,
`trigger` for what opened it, or `outside`. On the way to an open submenu, the pointer crosses rows that
aren't highlighted. They count as `menu`, so letting go there chooses nothing. A release expects `answer`,
which is `stay`, `choose`, or `close`.

A press on the list's scrollbar isn't a press in the list, and neither is one of another button than the
left. A context menu goes by the button that opened it.

## hold-to-repeat

A button that steps a value while it's held.

1. It steps when it's pressed, again after `delay` ms, and then every `every` ms, but no more than once
   in 16 ms.
2. From 2 s after the press it takes five steps at once and waits twice as long between them. It stops at
   multiples of five steps, so 7 goes to 10. With `speedUp` set to `false`, it keeps to one step.
3. A finger's first step comes when it lifts, or after 600 ms if it stays, or after `delay` if that's
   longer.
4. A late timer doesn't make up for the time. The next step is due one interval after it.

`holdToRepeat` has `delay`, `every`, and `speedUp`. `value` is the number at first, and `down` says that
the button makes it smaller. Each step has one of these, with the value `true`.

| Key | Meaning |
|---|---|
| `press` | The button went down. With `touch`, a finger did it. |
| `tick` | Time passed. |
| `release` | The button was let go. |

It expects `value`, and `wakeAt`, when to look again, or `null` once nothing is held.

## edge-scroll

How fast a list scrolls while something is dragged near its edges.

1. The drag is near an edge within `zone` px of it, or past it. The zone is at most a quarter of the list.
2. The list scrolls once the drag has been near the same edge for 200 ms. One that leaves the zone or goes
   to the other edge waits again.
3. The speed grows evenly from 0 at the start of the zone to `speed` px a second at the edge. Past it, it
   stays the same.

`edgeScroll` has `zone` and `speed`. `list` has where the list begins (`y`) and its `height`. Each step has
`drag`, where the drag is. It expects `speed`, which is below zero toward the start of the list. For tabs
and columns, the same goes from left to right.

## drag-distance

A press becomes a drag once the pointer has moved more than `dragDistance` px from where it went down, in a
straight line. It stays a drag if the pointer comes back.

Each step has `move`, where the pointer is. The first one is where the button went down. It expects
`kind`, `press` or `drag`. `touch` says whether it's a finger. No file has one yet, because GPUI starts no
drag by a finger.
