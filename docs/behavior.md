# Behavior

Components have details in how they respond to the pointer and the keyboard. You can change a detail
or turn it off for one component or for the whole application.

## Settings

| Setting | Default | What you can change |
|---|---|---|
| [`press_guard`](#press-guard) | 500 ms | The time |
| [`submenu_cone`](#submenu-cone) | On | `stop_delay` 300 ms, `reach` 50 px |
| [`context_rows`](#context-rows) | 2 | The number of rows |
| [`loading_delay`](#loading-delay) | On | `show_after` 200 ms, `stay_for` 300 ms |
| [`fill_gaps`](#filled-gaps) | On | |
| [`pointer_slack`](#pointer-slack) | 4 px | The distance |
| [`type_ahead`](#type-ahead) | 1,000 ms | The pause that starts a new search |
| [`drag_to_choose`](#drag-to-choose) | On | |
| [`hold_to_repeat`](#hold-to-repeat) | On | `delay` 400 ms, `every` 60 ms, `speed_up` |
| [`edge_scroll`](#edge-scrolling) | On | `zone` 32 px, `speed` 840 px a second |
| [`drag_distance`](#drag-distance) | 4 px | The distance |

A component takes a setting through a method with the setting's name. `Behavior` holds the settings of
the whole application.

```rust
use sitka_gpui::component::behavior::{Behavior, SubmenuCone};

// One component.
Button::new("share").label("Share").dropdown_menu(|menu, _, _| {
    menu.submenu_cone(SubmenuCone::new().stop_delay(Duration::from_millis(400)))
        .menu("Copy link", Box::new(CopyLink))
});

// The whole application, usually right after `sitka_gpui::init`.
let behavior = Behavior::global_mut(cx);
behavior.press_guard = Duration::from_millis(300).into();
behavior.submenu_cone = false.into();
```

- `false` turns a detail off. `true` turns it back on for a component when the application turned it
  off, and changes nothing otherwise.
- A number changes the detail and turns it on.
- The component's own numbers win, then the application's, and then the kit's. If a menu sets only
  `stop_delay`, its `reach` still comes from the application.
- A submenu takes the settings of the menu it opens from.
- Any number is accepted. A negative length and NaN count as 0.

`Behavior` isn't part of the theme, so switching themes doesn't change how an application responds.
`AppMenuBar` builds its own menus. Methods such as `set_submenu_cone` set the details for them.

## Press guard

A new dialog, sheet, or notification ignores presses for a moment, because the second click of a double
click can land on a button that the first one brought up. Enter counts at once if a key opened the
dialog or sheet, and Escape always works.

Used by `Dialog`, `AlertDialog`, `Sheet`, and `Notification`. A notification ignores only the presses on
itself.

## Submenu cone

The way from a menu row to its open submenu crosses other rows. While the pointer heads for the
submenu, those rows don't take the highlight, so the submenu stays open. A pointer that goes straight
down, turns away, or stops for `stop_delay` takes the highlight to the row under it. `reach` is how
far past the submenu's corners the pointer may aim.

When it's off, every row under the pointer takes the highlight at once.

Used by `PopupMenu`, and so by dropdown menus, context menus, and `AppMenuBar`.

## Context rows

When a key moves the highlight, the list scrolls just enough to show the highlighted row with the next
two rows on either side of it. They take at most a third of the list's height on each side, so a short
list shows fewer. At both ends the list scrolls all the way. The pointer never scrolls a list this way.

When it's off, the highlighted row can be the first or last one in sight.

An arrow key that's held down stops at the first or last row, whatever the setting. Pressing it again
goes around to the other end.

Used by `List`, `PopupMenu`, `Select`, `Combobox`, `Command`, `DataTable`, and `Tree`. For a list of
your own on `v_virtual_list`, call `scroll_to_item_in_context` on its scroll handle.

## Loading delay

A spinner that comes and goes at once only flickers, so a component shows that it's loading only after
`show_after`. Once a spinner shows, it stays for at least `stay_for`. The component ignores presses and
tells assistive technology that it's busy from the start, and the result is never held back.

| Component | Until the spinner shows | When the work ends |
|---|---|---|
| `Button` | Looks as it did | The spinner stays for `stay_for`, and presses count again at once |
| `Input`, and the search field of `List`, `Select`, and `Combobox` | Looks as it did | The spinner stays for `stay_for` |
| `Progress`, `ProgressCircle` | Keeps its last value, or stays out of sight if it had none | The animation stays for `stay_for` |
| `List`, `DataTable` | Keeps its rows, which ignore presses | The new rows show at once |
| `Spinner`, `Skeleton` | Takes its space and stays out of sight | Goes when the application removes it |

When it's off, the spinner shows for exactly as long as the work takes.

A `Spinner` or `Skeleton` waits by itself, except in the loading view of a `List` or `DataTable`, which
has waited already. If your application waits before it adds one, set `loading_delay(false)` on it.
Spinners without an element ID around them to tell them apart share one delay.

Only Windows announces that a control is busy.

## Filled gaps

Every place in a list belongs to a row. The space between two rows is split between them, and the
padding at the edges goes to the nearest row, so the highlight never goes out inside a menu and a click
there never misses. Below the last row of a list that doesn't fill its place, there's no row. Separators,
labels, and disabled rows take their share and choose nothing. The scrollbar belongs to no row.

When it's off, the highlight goes out in the space, and a click there does nothing.

In a segmented `TabBar` and in a `Toolbar` with its `ToolbarGroup`s, the space between two controls is
split in the same way, and the padding goes to the nearest one. A wide space, such as the one beyond the
last segment, belongs to none. The other kinds of tabs have no track, so the space between them isn't
filled. In a `TitleBar`, a press beside a toolbar's button goes to the button and no longer moves the
window. `fill_gaps(false)` on the toolbar gives the space back to the title bar.

Used by `PopupMenu`, `Select`, `Combobox`, `Command`, `List`, the segmented `TabBar`, `Toolbar`, and
`ToolbarGroup`.

## Pointer slack

When a key scrolls a list, another row comes under the pointer, which didn't move. A bump of the desk
moves the pointer a little. Neither is meant for the row, so after a key the pointer takes the highlight
back only when it has moved more than 4 px from where it lay. A list that opens under the pointer waits
for it in the same way. A press counts at once.

When it's off, any move takes the highlight, and a menu that opens under the pointer highlights the row
there.

In `PopupMenu`, `Select`, `Combobox`, and `Command` the highlight follows the pointer. In a `List` or a
`Tree` the pointer only lights up the row it's on, and that waits in the same way.

## Type-ahead

Letters find a row by its text. The ones typed within a second of each other form one search, which goes
to the next row that starts with them, in any case and with or without accents. The same letter again goes
to the next match. A space belongs to the search only when one is under way.

When it's off, letters go on to the application.

| Component | Finds rows by | A binding of the application for the same letter |
|---|---|---|
| `PopupMenu` | The label | Waits until the menu closes |
| `Select` | The title. A letter opens the closed list too | Comes first while the list is closed, and waits while it's open |
| `List` | `ListDelegate::item_text`, and only if your delegate returns it | Comes first |
| `Tree` | The label | Comes first |

`Command`, `Combobox`, and a searchable `Select` or `List` have a search field, which gets the letters.

## Drag to choose

One press can open a menu, move to an item, and run it by letting go, as people use menus on a Mac. A
`Select` and a `Combobox` open as soon as they're pressed.

- Letting go over a row chooses it, if the pointer moved more than 12 px. Otherwise the press was a click,
  and the list stays open. Only the highlighted row can be chosen, so letting go on the way to a submenu
  chooses nothing.
- Letting go outside after a drag closes the list. On the control that opened it, or on a row that can't
  be chosen, the list stays open.
- A press that begins in the open list chooses the row it's let go on, at any distance.
- A context menu does the same with the right button.

Chromium's menus take 4 px, or 200 ms without a move. Here only movement counts, because the corner of a
context menu belongs to its first row, and a right button held still for a moment would run that row. The
distance is 12 px because a right click that slips by 5 px would run it too. In recordings of 14 people,
1.0% of quick clicks moved more than 4 px and 0.4% more than 10.

When it's off, a menu takes a click to open and a click to choose, and a `Select` or `Combobox` opens when
the press is let go.

Used by `PopupMenu`, and so by dropdown menus, context menus, and `AppMenuBar`, and by `Select` and
`Combobox`. A finger opens a list by a tap, which has no drag.

## Hold to repeat

A button that steps through values does so as soon as it's pressed, and goes on while it's held. After
`delay` it steps again, and then every `every`. A button that changes a number or a page takes five steps
at once after 2 s, at half the pace, and stops at multiples of five steps. `speed_up(false)` keeps it at
one step. Months and slides always go one at a time.

It stops at the last value and when the window is no longer active. While the pointer is off the button,
it waits. A finger may be about to scroll, so its first step comes when it lifts, or after 600 ms if it
stays. An `every` below 16 ms counts as 16.

When it's off, a click takes one step when it's let go.

Used by `NumberInput`, `Pagination`'s Previous and Next, the month arrows of `Calendar`, and
`CarouselPrevious` and `CarouselNext`. `Pagination` calls `on_click` for every page on the way. If a page
takes long to load, turn this off or load it once the pages stop changing.

## Edge scrolling

Without this, a drag can't reach a place that's out of sight. Once a drag has been within `zone` of a
list's edge for 200 ms, the list scrolls. It's faster the closer the drag is, up to `speed` at the edge and
past it. The zone is never more than a quarter of the list. A place to drop that follows the drag hears of
a move after every frame, because the rows move under a pointer that may lie still.

When it's off, only the wheel scrolls during a drag.

| Component | Scrolls for |
|---|---|
| `List`, `Tree`, `TabBar`, and the rows of a `DataTable` | Drags that began in it, files of other applications, and the types you name with `edge_scroll_for` |
| The columns of a `DataTable` | A column that's dragged to another place. A fixed one stays among the fixed ones and scrolls nothing |
| The tabs of a `DockArea` | A panel or an item of your own. `DockSkin::set_edge_scroll` has the setting |

A list can't tell whether it takes a drag that began elsewhere, such as one of a splitter beside it. If it
does, name the type.

```rust
List::new(&tasks).edge_scroll_for::<DraggedTask>()
```

A slider or a resize handle of the kit in a row scrolls nothing. If you drag such a control of your own in a
row, turn this off for the list. Selecting text scrolls with speeds of its own.

## Drag distance

A hand moves the mouse a little during a click. A press becomes a drag only when the pointer has moved
more than 4 px, and letting go before that is a click. In recordings of 14 people, 2.1% of quick clicks
moved more than 2 px, and 1.0% more than 4.

When it's off, a drag begins after 2 px, and those clicks do nothing.

Used by `ListItem`, `Tab`, the columns and rows of a `DataTable`, and the tabs of a `DockArea`
(`DockSkin::set_drag_distance`). A `Tree`'s entries are `ListItem`s. Sliders and resize handles have no
click to lose and start after 2 px, whatever the setting.

For an element of your own, call GPUI's `drag_distance` after `on_drag`. Without it, the distance is 4 px
if the element can be clicked and 2 px if it can't. GPUI starts no drag by a finger.
