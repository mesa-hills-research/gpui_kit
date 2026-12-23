# Submenu pointer paths

The way from a menu row to its open submenu crosses other rows. These files describe pointer paths
through menus and the row that should be highlighted at each point. `MenuHighlight` in
[`menu_highlight.rs`](../../src/menu/menu_highlight.rs) runs them all, and so can any other
implementation of the rule. They are plain JSON with no GPUI types.

## The rule

A highlighted row's submenu is open. When the pointer moves onto another row of the same menu:

1. If no submenu is open, or this is the first row the pointer reaches since it came into the menu,
   that row takes the highlight at once.
2. Otherwise the pointer's direction decides. It runs to the current position from the latest place
   the pointer was at in the last `stopDelay` ms that is at least `travel` px away. If there is no
   such place, the highlight stays for now.
3. The highlight stays while the direction points between the corners of the submenu's near edge,
   each moved out by `reach` px, and goes at most `steepest` px up or down for each px across. In any
   other direction, the row under the pointer takes the highlight at once.
4. When the pointer has stayed within `travel` px of one place for `stopDelay` ms, the row under it
   takes the highlight.

A press, or rows that scroll under a still pointer, highlight the row under the pointer at once. A
row chosen with the keyboard keeps the highlight until the pointer moves onto a row.

When the pointer goes from the highlighted row to a place without a row, a row with a submenu keeps
the highlight and any other row loses it. Such places are the gaps between rows, the edge of the
menu, and everything outside it. Separators, labels, and disabled items count as rows.

Each open menu applies the rule by itself. When the pointer goes into a submenu, it leaves the menu
the submenu was opened from. In a space between the two, it hasn't left the menu yet. The space is
everything between the menu's edge and the submenu's near edge, at any height.

## The numbers

[`constants.json`](constants.json) holds the numbers, and a test compares it with the Rust code.
Lengths are in logical pixels and times in milliseconds. An application can change `stopDelay` and
`reach`. The other two were chosen together and stay fixed.

| Name | Value | Where it comes from |
|---|---|---|
| `travel` | 12 | Whole-pixel positions and a trembling hand make a steady diagonal look like steps. Of 1684 generated moves that went 1 to 2 px down for each px across and trembled by 1 px, 47 lost the submenu at 10 px and 4 at 12 px. Recorded moves don't tell values from 8 to 16 apart. |
| `stopDelay` | 300 | Radix UI, jQuery-menu-aim, and Firefox wait 300 ms. Chromium's own menus wait 400 ms, and GTK 3, Qt, and React Aria 1000 ms. |
| `reach` | 50 | GTK 3 allows 50 px past the submenu's corners, and jQuery-menu-aim 75 px past the menu's. |
| `steepest` | 3 | About 18° from vertical. Of the recorded moves within 20° of vertical, 97% changed rows. With the rules of jQuery-menu-aim, Radix UI, and React Aria, 72 to 88% did. Of the moves that ended in a submenu, 70% reached it, and 71 to 80% with those rules. |

## The files

Each file is one path.

```json
{
  "version": 1,
  "name": "A diagonal move reaches the submenu on the right",
  "menus": [
    {
      "id": "file",
      "rect": {"x": 8, "y": 32, "width": 200, "height": 62},
      "rows": [
        {"id": "recent", "rect": {"x": 12, "y": 36, "width": 192, "height": 26}, "submenu": "recent-files"},
        {"id": "save", "rect": {"x": 12, "y": 64, "width": 192, "height": 26}}
      ]
    },
    {
      "id": "recent-files",
      "rect": {"x": 200, "y": 32, "width": 180, "height": 62},
      "rows": [
        {"id": "notes", "rect": {"x": 204, "y": 36, "width": 172, "height": 26}},
        {"id": "budget", "rect": {"x": 204, "y": 64, "width": 172, "height": 26}}
      ]
    }
  ],
  "steps": [
    {"at": 0, "move": {"x": 160, "y": 50}, "expect": {"highlight": ["recent"], "wakeAt": null}},
    {"at": 16, "move": {"x": 184, "y": 66}, "expect": {"highlight": ["recent"], "wakeAt": 316}},
    {"at": 32, "move": {"x": 210, "y": 78}, "expect": {"highlight": ["recent", "budget"], "wakeAt": null}}
  ]
}
```

- `menus` lists every menu in the file, and the first one is open from the start. A row with
  `submenu` opens the menu with that id. All rectangles are in window coordinates and include their
  left and top edges but not their right and bottom ones. Rows can reach past their menu's `rect` when
  it scrolls. The pointer isn't on them there.
- `submenuCone` is the setting, as an application gives it. `false` turns the rule off, and then every
  row under the pointer takes the highlight at once. `{"stopDelay": 400, "reach": 80}` changes the
  numbers. A number that's missing, and a file without the setting, use the kit's.
- `fillGaps` with the value `true` gives the space beside a row to the row, as
  [`fill-gaps`](../behavior-paths/README.md#fill-gaps) describes. Without it, the pointer can be in a
  menu and on no row.
- `source` is only in recorded paths and says which recording the path came from.
- `steps` are in order. `at` is the time from the start of the path, and two steps can share one.

Each step has exactly one of these.

| Key | Value | Meaning |
|---|---|---|
| `move` | `{"x", "y"}` | The mouse moved here. |
| `press` | `{"x", "y"}` | A mouse button, a finger, or a pen went down here. |
| `leave` | `true` | The pointer left all the menus. |
| `select` | list of row ids | The keyboard put the highlight on these rows, from the outermost menu inwards. Menus further in have no highlight. |
| `layout` | list of menus | These menus were laid out again, for example by scrolling. Each replaces the menu with its id. |
| `tick` | `true` | Time passed. |

`expect` describes the state after the step. A step without it still runs, and a key that's missing
isn't checked.

- `highlight` lists the ids of the highlighted rows from the outermost menu inwards. The submenus of
  these rows are the open ones.
- `wakeAt` is the time when a pointer that stays still will count as stopped, or `null`. An
  implementation sets its timer for then.

## Running them

Keep one state per open menu, outermost first. For each step:

1. Find the innermost open menu whose `rect` contains the pointer. A `move` or `press` is inside that
   menu and outside the others, and every open menu hears of it. A `layout` goes only to that menu,
   with the pointer's last position, or to none after a `leave`. `leave` and `tick` go to every open
   menu.
2. When a menu's highlight changes, drop the menus opened from it. If the new row has a submenu, add
   that menu with fresh state.
3. Compare `expect` with the highlighted rows and the earliest `wakeAt` of the open menus.

Timers can be late, so a step may come after `wakeAt` without a `tick` before it.

Use doubles, and stay with `+`, `-`, `*`, `/`, and comparison. The results are then the same in
every language.

## Recorded paths

The `recorded-*` files contain moves people made in everyday use of a computer. The menus were added
around them. They come from the
[Boğaziçi University Mouse Dynamics Dataset](https://doi.org/10.17632/w6cxr8yc7p.2), version 2,
licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Each was cut to one move,
shifted to start in a menu, and rounded to whole milliseconds, with repeated positions dropped.

The shares of recorded moves in the table come from the same dataset. They are averages over eight
samples, each with at most 700 moves from each of 19 people.
