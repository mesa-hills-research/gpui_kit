# Changelog

Each release publishes six crates together at one version, and they pin each other exactly:
`sitka-gpui`, `sitka-gpui-component`, `sitka-gpui-base`, `sitka-gpui-writing`,
`sitka-gpui-assets` and `sitka-gpui-macros`.

## Unreleased

- GPUI Kit is now Sitka. The package is `sitka-gpui` instead of `mhr-gpui-kit`, and its library is `sitka_gpui`
  instead of `gpui_kit`. `mhr-gpui-kit-component`, `-base`, `-assets`, and `-writing` are `sitka-gpui-component`,
  `-base`, `-assets`, and `-writing`, and `mhr-gpui-kit-component-macros` is `sitka-gpui-macros`. To keep the
  paths in your code, write `gpui-kit = { package = "sitka-gpui", version = "0.10" }`. Scripts for the GPUI
  Shell import `sitka-gpui` instead of `gpui-kit`, or `gpui` as before.
- An application can change more details of interaction, or turn them off, for one component or for all
  of them with `Behavior`. [docs/behavior.md](docs/behavior.md) lists them.
- `submenu_cone` on a menu changes how it treats a pointer on its way to an open submenu.
- When a key moves the highlight in a list, a menu, a table, or a tree, the next two rows stay in sight
  too. `context_rows` changes the number.
- A click on a row or a cell that's partly out of sight no longer scrolls a DataTable. The table moved
  under the pointer, and for a cell it put the row in the middle.
- An arrow key that's held down stops at the first or last row. A new press goes around, as before.
- A spinner shows only when the work takes longer than 200 ms, and then stays for at least 300 ms. This
  holds for `Button`, `Input`, `Spinner`, `Skeleton`, `Progress`, `List`, and `DataTable`. They ignore
  presses from the start. `loading_delay` changes the times. If your application already waits before it
  adds a `Spinner`, set `loading_delay(false)` on it. Buttons side by side need IDs of their own, or one
  ends the other's spinner.
- The space between two menu items and the padding around them belong to the nearest item, so the
  highlight doesn't go out there and a click runs the item. The same holds for `List`, `Select`,
  `Combobox`, `Command`, a segmented `TabBar`, and a `Toolbar`. `fill_gaps` turns it off.
- After a key, the pointer takes the highlight back only when it has moved more than 4 px. A menu that
  opens under the pointer waits for that too, so it no longer highlights a row by itself.
  `pointer_slack` changes the distance.
- A Select and a Combobox have one highlight. Pointing at an option moves it there, as in a menu.
- Letters find an option of a Select or an entry of a Tree by its first letters, as in a menu. In your
  own `List` they do once the delegate returns the text of its items from `ListDelegate::item_text`.
  `type_ahead` changes how long a search goes on, or turns it off. In a List or a Tree, your own
  bindings of single letters come first. An `on_key_down` around a Tree no longer hears letters. Set
  `type_ahead(false)` on the Tree if you need them. A letter also opens a closed Select.
- One press can open a menu, move to an item, and run it by letting go. A Select and a Combobox open as
  soon as they're pressed, and the same press can choose an option. `drag_to_choose` turns this off. If
  you draw a Combobox's trigger yourself and put a control in it that isn't a `Button`, call
  `window.prevent_default()` when it's pressed, or the list opens too.
- The step buttons of a `NumberInput`, a `Pagination`, a `Calendar`, and a `Carousel` step as soon as
  they're pressed and go on while they're held. `on_step` and `on_click` hear of every step.
  `hold_to_repeat` changes the times or turns it off.
- A list scrolls while something is dragged near its edges. This holds for the rows of a `List`, a `Tree`,
  and a `DataTable`, the columns of a `DataTable`, and the tabs of a `TabBar` and a `DockArea`.
  `edge_scroll` changes the zone and the speed or turns it off. If a list takes drags that begin
  elsewhere, name their type with `edge_scroll_for`.
- A press on a list item, a tab, or a table's column or row becomes a drag after 4 px instead of 2, so
  fewer clicks are lost. `drag_distance` changes the distance.
- `TreeEntryState::waits_for_pointer` says when an entry you draw yourself shouldn't show that the
  pointer is on it.
- `gpui_base::Button::busy` tells a screen reader that a button is waiting. Windows announces it.
- What's inside a rounded frame follows its corner, or has 3 px where it's farther in, as rows in a
  menu do. This changes a dialog's close button and footer, an alert's close button, a token in a text
  field, a small button in an `InputGroup`, the days of a `Calendar`, and the keys of a
  `Questionnaire`.
- Tab reaches a `RadioGroup` once, and the arrow keys choose a radio button in it. Before, each button was
  a stop of its own, and the arrows did nothing. Enter no longer chooses one. Space does, and Enter is
  left for the dialog or form around it. A long label wraps inside the group.
- Several items of a `List` can be chosen with `ListState::multiple`, by Ctrl or Shift and a click, by
  Shift and an arrow, by Space, and by Ctrl+A. `List::checkboxes` draws a checkbox in each item, so a
  finger can do it too. The choice goes by the keys that `ListDelegate::item_key` returns, and stays with
  the items when others come or go. `ListDelegate::set_chosen_keys` gets it, and `load_keys` is asked for
  the keys of items that aren't loaded.
- `CommandItem::id` tells commands with the same label apart when the list changes, so the highlight stays
  with the right one.
- `Field::error` says what's wrong with a value. It takes the place of the description, and the control in
  the field gets a border in `danger`. `invalid` does that for one `Input`, `Textarea`, `NumberInput`,
  `Select`, or `Combobox`, as it did for an `InputGroup`.
- A slider's thumb goes to the step it's on while it's dragged. Before, it stayed with the pointer between
  two steps. `SliderEvent::Change` comes only when the value changes.
- A screen reader reads the plain text of an application, such as `div().child("Hello")`. Before, only text
  in a control with a name was read. Set `aria_reads_text(false)` on an element whose text it shouldn't get.
- A `Progress` with segments and a `UsageBar` have round ends, as other bars do.
- On macOS, a dialog that Cmd-Enter opened takes Enter at once, and one that's held does nothing more.
- The days between the first and the last day of a range in a `Calendar` are one straight band. Each had
  corners of its own, which left dips between them. An item you draw yourself finds its place in the range
  with `CalendarItemState::part_of_range`, and `CalendarItem::backdrop` draws behind its label.
- A `Calendar` has room for six weeks in every month and in its lists of months and years, so what's below
  it doesn't move. It's 2 px wider, so its days are in the middle, and its width grows with the font, as
  they do.
- A link in a `TextView` shows where it leads while the pointer rests on it, unless its text already says
  so. The text of a link can name one address and open another. `link_target` changes what it says or turns
  it off. An application that uses `gpui_base` without `gpui_component` draws the tooltip with
  `TextViewDefaults::with_link_tooltip`.
- A list item after an item with an open code block, such as "2. b" after "- ```", is read as Markdown reads
  it. A reply that's still written can have that for a moment.
- A long Markdown document with many open marks shows sooner. After 2,000 marks in a paragraph, and in a
  comment that isn't closed, they're text. A `>` in a line of code stays when a hundred others come before it.
- Remote images load when the application allows it. Set `remote_images(true)` on a `TextView`, or
  `TextViewDefaults::with_remote_images` for the application. Without it, a link with the image's description
  is in its place. Images in `data:` URLs show as before, and an
  `image_source` decides about all of them itself. `gpui_component`'s `TextView` has `image_source` too now.
- A screen reader reads the documents of a `TextView`, with their headings, lists, tables, links, and the
  descriptions of images. It tells where a link leads when the text of the link doesn't, and it can open the
  link. Before, it got nothing of them. An application that already tells the text of a `TextView` in a label
  around it can drop that.
- A link to a definition, such as `[notes][1]` with `[1]: https://example.com`, opens it. Before, a click
  did nothing.
- A tooltip with a `max_w` wraps its text.
- An SVG icon of a native menu on Windows draws without reading files.
- A new sheet or notification ignores presses for 500 ms, as a dialog does. `press_guard` on each, and
  `Behavior` for the whole application, change the time or turn it off. A test that opens a sheet and
  presses a button in it has to let the time pass first.
- Tab into a field with one line of text selects the text, so what's typed takes its place, as in browsers
  and native applications. A click, and focus that code gives, leave the caret where it was. A `Textarea`
  and an `Editor` keep their caret too.
- A press on the prefix, the suffix, or the padding of an `Input` puts the caret in its text. Before, the
  field lit up, and the keys went nowhere.
- The buttons that clear an `Input` and that show its password have names for screen readers. So does the
  one that clears a `Select`, a `Combobox`, or a `DatePicker`.
- The spinner of an `Input` that loads takes the clear button's place, so nothing beside it moves.
- Tab reaches the button that shows a password, so the keyboard can use it. In a disabled `Input` it no
  longer lights up under the mouse.
- Escape ends a drag of a slider's thumb and puts back the value from before it. A thumb that's pressed
  beside its middle no longer jumps to the pointer, and a press on the track of a range goes on as a drag.
  When both thumbs of a range are in one place, the first move decides which of them follows.
- A number field takes the number out of what's pasted, such as `" 42 "`, `$1,234.50`, and `42` with the
  end of its line. A text with several numbers, such as two cells of a spreadsheet, is left out. This holds
  for a `NumberInput` and any `Input` with `MaskPattern::Number`. The application's language decides whether
  `1,234` has a fraction.
- In a theme with raised controls, the step buttons of a `NumberInput` keep their shadows inside its
  frame, and the selected segment of a `TabBar` has its whole shadow at the ends of the track too.
- The label of a `Field` names the control in it for screen readers, unless the control has a name of its
  own. They also say the description or the error with the control and whether it's required, and they say
  an error once when it comes up.
- `RadioGroup`, `DatePicker`, and `TimeField` take an `accessibility_label`. A `TimeField`, a
  `DatePicker`, and an `OtpInput` in a `Field` with an error have a border in `danger` too.
- A `UsageBar` is a meter for screen readers and no longer the progress of a task. `Progress::role` and
  `ProgressCircle::role` do that for your own.
- With reduced motion, a `ProgressCircle` that loads shows a still part of its ring, as a `Progress` shows
  of its bar. It looked as empty as at 0%.
- The close buttons of a `Sheet`, a `Dialog`, and a `Notification` have a name. The one of a notification
  showed only under the mouse and was missing otherwise. It's always there now for Tab and for screen
  readers. When a notification with the focus closes, the focus goes back to where it was.
- The buttons of the find panel of an `Editor` have names for screen readers, and Tab selects the text of
  the field it goes to. The panel follows the corners of the frame around it.
- Choosing the option of a `Combobox` that's chosen already closes the list, as in a `Select`. An option
  found by a search closes it too. Before, one that stood where the chosen option had stood before the
  search left the list open and sent no event.
- A `Combobox` opens without the last search, so every option shows again. The search goes as the list
  closes, and `ComboboxState::query` is empty then. A search that you set while the list is closed stays.
  The list opens at the first chosen option in it.
- A `Combobox` without a placeholder says "Please select" in the user's language, and no longer
  "Combobox.placeholder". The name that screen readers get for a `Clipboard` button is translated too.
- Tab and Shift+Tab close the open list of a `Select` or `Combobox` and go on from the control. Before,
  they went to the first or last control of the window. Tab goes through the controls in a Combobox's
  `footer` first, and Enter presses them. A click on an option leaves the focus in the search field.
- `Combobox`, `Command`, and `List` have an `accessibility_label`, which names the control or its list for
  screen readers. A `Combobox` tells them its value, and a `Command` says whether a command is checked and
  how many commands there are. `Combobox::id` sets its ID, as `Select::id` does.
- A search in a `Select`, `Combobox`, `Command`, or `Settings` finds texts with or without their accents,
  so "sao" finds "São Paulo" and "strasse" finds "Straße". Letters typed to find a row in a menu, a
  `Select`, a `List`, or a `Tree` do too. `gpui_base::text_matches` does this for a search of your own.
- A `Command` with `bordered(false)` in a dialog without padding has the dialog's corners, and its rows follow
  them. Before, its square corners stuck out.
- Home, End, Page Up, and Page Down choose an item of a `List`, and with `multiple` they take Shift and Ctrl
  as the arrows do. Page Up and Page Down also work from a list's search field. Shift+Space chooses
  everything up to the item that the keys are at. With `multiple`, a click on an item that isn't loaded does
  nothing, and after `set_chosen_keys` the keys go on from one of the chosen items.
- A chosen item of a `List` that's disabled looks chosen.
- Tab reaches a `List`, and a list without a selected item shows a ring inside its edge while it has the focus.
  `tab_stop(false)` leaves it out of the Tab order. A list with a search field has its stop there, as before.
- The rows of a `Command` are measured again when its window moves to a screen of another scale. They lay over
  each other by a part of a pixel, or stood apart.
- Page Up and Page Down move the highlight of a `Command`, and Home and End do in one without a search field.
- The line beside the fixed columns of a `DataTable` is 1 px wide on every screen. At 2x it was half as wide.
- The rows and the header of a `DataTable` grow with the theme's font size. `Size::table_row_height` is the
  height at 16 px.
- One row of the last page stays in sight after Page Up and Page Down in a `DataTable`. They counted its header
  as a row.
- Several rows of a `DataTable` can be chosen with `TableState::multiple`, by the rules and names of a `List`.
  `DataTable::checkboxes` puts a checkbox in each row. The delegate returns the keys of its rows from
  `TableDelegate::row_key`, gets the choice in `set_chosen_keys`, and is asked for keys of rows that aren't
  loaded in `load_keys`. While several can be chosen, Home and End go to the first and last row. A delegate can
  disable a row with `is_row_enabled`, and then the keys pass over it and a click leaves it alone.
- Screen readers get more of a menu. The highlighted item has the focus, instead of being "selected". An item
  with `checked(false)` is announced as unchecked. Each item says its place and how many there are. A context
  menu is named "Context" unless you give it an `accessibility_label`, and an `AppMenuBar` "Application"
  unless you call `set_accessibility_label`.
- **Breaking:** `checked` in `PopupMenuItem::Item` and `PopupMenuItem::ElementItem` is an `Option<bool>`, and
  `None` is an item that can't be checked. The methods that set it are as before. If your code matches these
  variants, compare with `Some(true)`.
- The items of a `Sidebar` are as far from its outer edge as from the inner one, with the line there counted.
  They were 1 px closer to the outer edge.
- The label of a horizontal `Separator` is in the middle of the line, and no longer at its end. The line
  stops at each side of a label, so there's no patch in the page's color behind it on a card or a popover.
- The lines of a large `Label` no longer lie on each other. `Label::highlights` finds texts with or
  without their accents, as a search does, so "sao" highlights "São". `gpui_base::text_match_ranges` and
  `text_prefix_range` return the parts of a text that a search finds.
- Tab reaches a `Link`, Enter opens it, and screen readers say that it's a link. One that's disabled looks
  disabled, and a click on it does nothing. A `Link` opens web and mail addresses. For any other `href`,
  open it in `on_click`, which hears of every click as before. `gpui_base::open_link` opens the same
  addresses for links of your own.
- The text of a `Tag` wraps when there's too little room for it, and there's a space between an icon and
  the text. A `Tag::color` is easier to read in light themes, and one in white or black has a text that
  shows.
- `Kbd::inline` fits a key cap into a sentence. Its letters are nearly as large as the sentence's and
  stand on the same line. On a Mac, Delete has a symbol of its own, `⌦`, and no longer the one of
  Backspace.
- In the two default themes, the text of a filled `Tag` in `danger`, `success`, `warning`, or `info` is
  dark and easy to read. `danger` is a darker red in the light one, which also holds for an error in a
  form.
- An `Avatar` with a name shows the initials until its picture has loaded, and keeps them if it can't be
  loaded. Before, it was an empty circle. `gpui_base::Avatar` shows its fallback in the same way. A picture
  that isn't square fills the circle.
- The color of a person's initials is the same on every platform and stays the same from now on. It changes
  once with this version. A single word gives two initials in any script with capitals, so Élodie is "ÉL".
  The initials of an avatar with a size of its own grow with it.
- The ellipsis of an `AvatarGroup` is muted. Before, it looked like a person.
- Screen readers find an `Avatar` and an `AvatarGroup` with an `id` by their names. `accessibility_label`
  changes what they read.
- Each control of an `Attachment` is a button of its own for the mouse, the keyboard, and screen readers. That
  goes for the card with `on_click`, "Retry", and "Remove". A click on "Retry" no longer opens the attachment
  too. The keyboard reaches the card and "Remove", which shows while the focus is on the attachment. When the
  control with the focus goes away, the next one gets it, also from one attachment of a group to another.
- Screen readers get the title of an `Attachment` with an `id` for the card and for its progress. Set
  `accessibility_label` on one without a title. `Button::accessibility_description` tells what a button is
  about when its name doesn't.
- The title of an `Attachment` stays on one line and in its order. A character that would change either shows
  as "�".
- When a button in a dialog, a sheet, or an `ImageViewer` goes away or is disabled while it has the keyboard
  focus, the keys go on in the dialog. Before, Escape didn't close it anymore.
- Screen readers say "Copied" after a click on a `Clipboard` button.
- A `Marker` with the role `Status` or `Alert` is said by screen readers when it comes and when its text
  changes, as its documentation promised. `gpui_base::Announce` does the same for your own elements.
- A screen reader says which image an `ImageViewer` shows when another one comes.
- Tab reaches a `MessageScroller`, and the arrow keys, Page Up, Page Down, Space, Home, and End scroll it.
  `tab_stop(false)` leaves it out of the Tab order. After the button to the latest message was pressed with the
  keyboard, the keys go on in the conversation.
- A screen reader can read a whole conversation in a `MessageScroller`, although only the messages near the view
  are drawn. Give it their texts with `item_text`. Its arrow keys then go from message to message, and new
  messages are said once their text stands still. `accessibility_label` names the conversation.
- The rows of a `MessageScroller` have IDs, which stay with them when others come before them. So two rows can
  use the same element IDs.
- The handles of `h_resizable` and `v_resizable` can be moved with the keyboard. Tab reaches them, and the
  arrows, Home, and End move them. Screen readers get a splitter that says how large the panel in front of it
  is. Name the panels with `ResizablePanel::accessibility_label`, or all handles of a group with
  `ResizablePanelGroup::handle_label`.
- Escape puts a dragged handle back. A drag gives the panels that it pushed together their sizes back when it
  comes back, and a handle that's pressed beside its line keeps that distance from the pointer.
- `ResizablePanelGroup::children` adds to the panels that the group has, as its documentation said.
- `ResizablePanelGroup::on_resize` and `ResizablePanelEvent::Resized` come once, when the drag is over. A drag
  that Escape ends doesn't send them.
- A `Calendar` can be used with the keyboard. Tab reaches its days once, and the arrows, Home, End, Page Up,
  and Page Down go from day to day, with Shift for a year. Enter and Space choose. The lists of months and
  years work the same way. Screen readers get grids whose days have names such as "Tuesday, September 15,
  2026". `Calendar::accessibility_label` names the calendar. `CalendarState::focus_handle` is now on the day
  that the keys start from.
- A `Calendar` turns to another month only when it has to. A day chosen in the second of two months leaves the
  first one where it is, and the second click of a double click no longer chooses the day that has moved
  under the pointer.
- `CalendarEvent::Selected` comes only for another day or range than the chosen one. `Calendar::on_pick`
  hears of every choice.
- Escape gives up a range that has only its first day, and so does the focus when it leaves the `Calendar`.
- The list of years in a `Calendar` opens at the year that shows, and today is right after midnight too.
- Several months in a `Calendar` have their names on one line above their days, are 1 rem apart, and start at
  the same height. In a larger font the frame grows with the days.
- In the base `Calendar`, `item_name`, `day_name`, and `month_title` set what screen readers announce, and
  `focus_ring` draws the ring of a day.
- A `DatePicker` that opens moves the focus to its calendar. Space and the down arrow open it too, and Tab
  past the last control closes it and goes on from the picker. The buttons of its presets are tab stops.
- `DatePickerEvent::Change` no longer comes when the chosen date is chosen again.
- Delete and Backspace clear a `DatePicker` only if it's `cleanable`, and only on the picker itself.
- A range is written with an en dash, as in "2026/09/15 – 2026/09/18", by a `DatePicker`, `DateTime::format`,
  and `Date::format`.
- The second click of a double click on a day in a `DatePicker` no longer goes to what's behind the popup. A
  picker that was disabled while it was open stays closed, and a disabled one without `appearance` looks
  disabled.
- Screen readers say a `Notification` when it comes up, its title and its message as one text. One with an
  error interrupts what they're saying.
- The hex code of a color is rounded, not cut off, so #EA580C no longer shows as #E9570C in a `ColorPicker` or
  comes from `to_hex` that way.
- A chart leaves a gap where a value isn't a finite number, such as `f64::NAN`, and its tooltip has a dash
  there. The axis goes by the other values. `Line`, `Area`, `Bar`, `Pie`, `RadialLine`, and `ScaleLinear`
  do the same for charts of your own.
- The blue of buttons and checked controls in macOS Classic Dark is darker and its text is white, so a
  button's label has a contrast of 6:1. Links and focus rings keep their lighter blue.
- Enter on a dialog's Cancel button cancels. Before, it ran `on_ok`, so in a "Delete this folder?"
  dialog it deleted the folder. Enter confirms only when the focus is on the dialog itself or on a
  form field in it. On anything else, your own controls included, the control gets the key. Tables,
  diffs, and carousels have no use for Enter, so it confirms from them too. In a tree, Enter opens
  and closes a folder, and the dialog stays open.
- Enter and Space press a button inside `DialogClose` or `DialogAction`.
- Enter and Space reach the focused control inside an open popover. Before, they closed the popover.
  They still open and close it from its trigger. Enter in a text field in a popover closed it too,
  and now it stays open. If yours should close, close it when the field reports the key.
- A disabled option of a Select or Combobox can't be chosen. The arrow keys pass over it, a click
  and Enter leave it alone, and a search starts at the first match that can be chosen.
  `ListDelegate::is_item_enabled` does the same for your own lists.
- Enter on a closed Select or Combobox in a dialog only opens the list. Before, it also confirmed
  the dialog. Space opens it too.
- Enter and Space on a dialog's trigger open the dialog. Before, only the mouse did.
- Enter on a button inside a list, a color or date picker, a Select, or a command palette presses
  the button. Before, it chose the highlighted row or closed the picker.
- Answering a dialog gives the focus back at once. Before, it took 250 ms, and what the user typed
  in that time was lost.
- A new dialog ignores presses that were meant for something else. It ignores the second click of a
  double click that opened it, any press in its first 500 ms, and Enter in that time unless a key
  opened it. Escape always works. `press_guard` on a dialog, and `Behavior` for the whole
  application, change the time or turn this off.
- Enter in a Command runs the highlighted command when others have arrived above it. Before, it ran
  the one that had taken its place. `on_select` hears of the command's new place.
- Links in a `TextView` open web and mail addresses by themselves (`http`, `https`, and `mailto`). For other
  links, set `TextView::on_link_click` and check the address in it.
- Very deep Markdown and HTML stop nesting. Below 24 levels of quotes, lists, and marks, or 32 of HTML
  elements, the text shows without the levels around it.
- An SVG in a `data:` URL draws in a `TextView` without reading files. One that names a file isn't drawn.
- One press of Enter answers one dialog. While the key is held, its repeats no longer answer the
  next dialog, or press the button that opened the first one again. An Enter that a new dialog
  ignored doesn't answer it later either.
- Menus take Home, End, and Space, and letters find an item by its name. Left closes a submenu and
  Right or Enter enters one, whichever side it's on. A key never lands on a disabled item, a label,
  or a separator, and Enter doesn't run a disabled item that the pointer is on. A disabled item with
  a submenu no longer opens it.
- The rows of a menu that scrolls keep their height. They shrank from 26 px to 22.5 px.
- Choosing an item in a submenu gives the focus back to what had it before the menu.
- In a menu bar, Enter, Space, and Down open the menu of a title that Tab reached, and Left and
  Right move on from it.
- Holding Enter or Space opens a popover, a menu, or a Select once, enters a submenu, or chooses one
  row, and then does nothing until the key is released.
- `opened_by_key` on a dialog says that a key asked for it, so Enter answers it at once. The kit
  knows by itself if the dialog opens within a second of Delete, Backspace, an F key, or a shortcut.
- Popups, dialogs, and tooltips are drawn on whole device pixels. They could sit up to a pixel from
  their place, and their text and borders were blurred then. A tooltip keeps its distance from a
  control's border, not from the inside of it, so most tooltips are 1 to 2 px further away.
- A menu, popover, or hover card with no room on its side of the trigger opens on the other side, as
  a Select and a tooltip do. Before, it covered the trigger. It stays on that side while it fits.
- A submenu opens to the right if it fits there. Before, it opened to the left unless 500 px fit.
- A control shows its focus ring once the user presses a key. Before, a click on a switch, a Select,
  a Combobox, or a date picker drew one too. Clicking a switch or a toggle leaves the focus where it
  was, as clicking a button does. A toggle that Tab reaches has a ring now. Moving the mouse no
  longer hides a ring, and pressing it does.
- A right or middle press on a button does nothing to it. Before, it took the focus and drew the
  button pressed.
- With `relief` or `connected` controls, a switch is shaded while it's pressed.
- Enter no longer changes a checkbox, inside a dialog or outside one. Space does, and Enter is left
  for the dialog or form around it. A switch still changes with both keys.
- A click on a disabled checkbox stays with it, as on a disabled button or switch. Before, its
  parent got the click.
- Tab goes to the first control and Shift-Tab to the last when nothing in the window has the focus,
  such as after a click on an empty place. Before, neither key did anything. A binding of your own
  for Tab comes first.
- An open Select shows the chosen option in its control until another one is chosen. Before, it
  showed the one the arrow keys had reached.
- The list of a Select or a Combobox is as wide as the control. In a wider container, it was as wide
  as the container.
- Long text in a popover wraps inside the window. Before, it ran out of it on one line.
- A checked menu item with an icon shows the check in place of the icon, as the docs say. Before, it
  looked unchecked.
- `Checkbox::indeterminate` draws a dash in place of the check, for a group where only some of it is
  checked. A click or Space asks to check it.
- A button, checkbox, radio, switch, or toggle that Tab or an arrow key reaches shows its tooltip at
  once. It doesn't when a dialog or a menu gives the focus back. Escape hides a tooltip, however it
  was shown, and still does what else it does. In your own controls,
  `TooltipTrigger::is_reached_by_key` and `TooltipOverlay::show_for_focus` do the same.
- Screen readers get more of dialogs, popovers, menus, and lists. A dialog has the name of its title
  and an alert dialog reads its description too, if they're strings. For anything else, set
  `accessibility_label`. The button of a popover or a menu says whether it's open. A menu has the
  name of what opened it, its checked items and open submenus say so, and its labels and separators
  are no longer items. The highlighted item of a menu, or of a list without a search field, is
  announced as the keys move through it. A Select's list says which option is chosen, and the
  options of a Select, a Combobox, and a command palette have names. For your own lists,
  `ListDelegate::is_item_chosen` and `ListDelegate::item_label` do that. A button with only an icon
  takes its name from its tooltip, and a toggle takes its own from its label.
- A button whose menu or popover closes goes back to its own text color. It kept the hover color
  until the mouse moved.
- A Select and a Combobox open with the chosen option in sight. Before, a long list opened at its
  top.
- The list of a Select or a Combobox is only as high as the room beside it, and always shows a row.
  In a short window, it covered its control and ran out of the window.
- A screen reader hears that a text field has the focus, with its name and value. Before, it heard
  nothing from an input, a textarea, an editor, an OTP input, or the search field of a list. The
  buttons in a field are beside it for screen readers and not inside. `NumberInput` and `OtpInput`
  take an `aria_label`. In a frame of your own around `gpui_base` text, call
  `InputBase::describes_text`.
- A popover with `track_focus` leaves it to what's inside to tell a screen reader about the focus. A
  list or a field does. Something of your own has to track the handle and have a role.
- A window with many selectable texts draws in time that grows with their number. It grew with the
  square of it, selected or not, so 1,600 `SelectableText`s took over a second a frame.
- A slider works from the keyboard. Tab reaches it, or each thumb of a range, and the arrow keys,
  Page Up, Page Down, Home, and End move it. A focused thumb shows the focus ring.
  `Slider::accessibility_label` names it for screen readers, and the changes they make now emit
  `SliderEvent`s as other changes do.
- A slider's steps count from its minimum, so 1 to 10 in steps of 2 gives 1, 3, 5, 7, and 9. A step
  of 0 allows any value.
- `SliderState` no longer panics when `min` is set above the current maximum or `max` below the
  current minimum. `set_range` and `set_step` change a slider that is on screen.
- A slider's thumb stays centred on its track and its value at every font size. It sat 2.5 px off at
  24 px.

### What an app may have to change

- The package in `Cargo.toml` is `sitka-gpui`, as the first entry says.
- Images that a document names by an address need `remote_images(true)` on the `TextView`, or
  `TextViewDefaults::with_remote_images` for the application.
- Links that aren't web or mail addresses need `on_link_click` on a `TextView` and `on_click` on a `Link`.
- `checked` in `PopupMenuItem` is an `Option<bool>`. Compare it with `Some(true)`.
- A form field of your own in a dialog needs `FORM_FIELD_CONTEXT` as its key context while it has
  the focus. Without it, Enter goes to the field and no longer confirms the dialog.
- If your app opens a dialog more than a second after the key that asked for it, set `opened_by_key`
  on the dialog. Otherwise Enter does nothing in its first 500 ms.
- Show a focus ring of your own while `last_press_was_key` is true. `Window::last_input_was_keyboard`
  and `focus_visible` also turn false when the mouse moves, so your ring would go out before the
  kit's.
- If your rows in a kit list call `aria_active_descendant`, take that out. GPUI panics in a debug
  build when two elements do.
- A test that opens a dialog and presses a button in it has to let 500 ms pass first, or turn the
  press guard off through `Behavior`.
- A test that presses Enter or Space twice in a row with `simulate_keystrokes` has to send a
  `KeyUpEvent` between them, because GPUI never releases those keys.

## 0.9.0

The six crates move to 0.9.0 together and pin mhr-gpui 0.2.1.

- Themes can set `control.style` in `colors` to `relief` for raised buttons and inset
  fields or `connected` for flat buttons with shared edges. In both styles a press
  pushes the button in without moving its label. Existing themes keep their usual controls.
- Custom controls can use `Theme::control_style()` and `Theme::control_depth()`.
  See [Control depth](docs/themes.md#control-depth) for the available styles and tokens.

### Breaking change

`ThemeConfigColors` gains two fields. If you construct it with a struct literal, add
`control_style` and `control_shadow` or use `..Default::default()`.

## 0.8.5

- Speech records through Capta, the same way Arko does. Linux builds no longer need ALSA
  or `libasound2-dev`. Recording on Linux uses PulseAudio or PipeWire with `pipewire-pulse`.
- Opening the microphone no longer blocks the UI.

The six crates move to 0.8.5 together and pin mhr-gpui 0.2.1.

## 0.8.4

- A scrollbar acts on a press, a finger on its thumb and the pointer's hover only where its track
  is the topmost hitbox under the pointer. A press on an element over the track, such as a sheet's
  close button, no longer jumps the scrollbar beneath it.

The six crates move to 0.8.4 together and pin mhr-gpui 0.2.1.

## 0.8.3

Text, icons and buttons can lay out by their ink.

- `gpui_kit::component::ink`, from `gpui-base`, makes an element's layout box its ink box, as CSS's
  `text-box-trim` does with `text-box-edge: cap alphabetic`. In a row of trimmed elements,
  `items_center` aligns ink centres, `items_end` puts baselines and ink bottoms on one line, and
  gaps and padding measure between inks. The elements still paint and take clicks over their
  whole boxes.
  - `ink_text` is text whose box runs from the cap top of its first line to the baseline of its
    last, and for text that doesn't wrap, from its first glyph's ink to its last's. The box is
    measured from the lines as shaped, wrapped and truncated. A line in fallback fonts alone,
    such as Chinese or an emoji, runs from the top to the bottom of its glyphs' ink. Hidden
    overflow clips the glyphs that reach past the box, so truncate it with
    `whitespace_nowrap().text_ellipsis().min_w_0()` rather than `truncate()`.
  - `between(leading, center, trailing)` centres an element between the inks of two others, such
    as a title between a back button and a close button.
  - `svg_ink` and `svg_data_ink` measure where an SVG's drawing lands as GPUI paints it, and
    `ink_box` lays an element of known size out by its ink. `TextMetrics` gives a text style's
    cap height, x-height, ascent, descent and baseline.
  - Ink boxes are an even number of device pixels tall and wide, so their centres land on the
    same pixel boundaries as other even boxes, with their ink within half a device pixel.
- `Icon::trim_to_ink`, `Label::trim_to_ink` and `Button::trim_to_ink` lay those out by their ink.
  A padded button centres its label's capitals and its icon's drawing and pads them from their
  ink, with 6 px between icon and label at the extra small and small sizes. An icon button's
  layout box becomes its glyph's drawing, for a close button whose glyph meets a header's
  padding. A turning icon, such as a disclosure chevron, lays out by the square around its
  drawing, so nothing beside it moves. Buttons that don't ask keep their layout.

The six crates move to 0.8.3 together and pin mhr-gpui 0.2.1, which measures glyph ink and trims
text to it.

## 0.8.2

A text field looks focused while its drawn context menu is open.

- A right-click on selected text in a field that shows GPUI's drawn menu hid the selection's
  highlight until the menu closed, and the caret and an input's focus border with it. The drawn
  menu takes the keyboard focus, and the field drew those only while it had the focus itself. It
  now draws as focused while the focus stays in its menu, as under an operating system's menu.
- A field emits no `InputEvent::Blur` as its drawn menu opens, and no `InputEvent::Focus` as it
  closes. It emits `InputEvent::Blur` when the focus moves from the menu somewhere else.
- A menu drawn in the window calls `gpui_base::input::drawn_menu_took_focus` to tell a text field
  it took the field's focus, and the field holds it the same way. `is_focused` on a field's state
  says whether the field has the focus or its menu holds it.

The six crates move to 0.8.2 together and still pin mhr-gpui 0.2.0.

## 0.8.1

The kit's crates compile together with any mix of their test features.

- `mhr-gpui-kit-component` failed to compile when another crate in the build turned on
  `test-support` in `mhr-gpui-kit-base` but not in the component crate. An app's tests did that
  when they depended on `mhr-gpui-kit-base` or `mhr-gpui-kit-writing` with `test-support`. The
  component crate now compiles with the feature on in either crate, in both or in neither.
- The `gpui-kit` and `gpui-kit-design-guides` skills send agents to docs.rs and to this
  repository's source, gallery and examples. They used to fetch pages from upstream GPUI Kit's
  site, which describe upstream's releases.
- The repository no longer carries upstream's web gallery, its WebAssembly example or upstream's
  agent files.

The six crates move to 0.8.1 together and still pin mhr-gpui 0.2.0.

## Earlier releases

- [0.8.0](https://github.com/mesa-hills-research/gpui_kit/releases/tag/v0.8.0)
- [0.7.17](https://github.com/mesa-hills-research/gpui_kit/releases/tag/v0.7.17)
- [0.7.16](https://github.com/mesa-hills-research/gpui_kit/releases/tag/v0.7.16)
- [0.7.15](https://crates.io/crates/mhr-gpui-kit/0.7.15)
- [0.7.14](https://crates.io/crates/mhr-gpui-kit/0.7.14)
- [0.7.13](https://crates.io/crates/mhr-gpui-kit/0.7.13)
- [0.7.12](https://crates.io/crates/mhr-gpui-kit/0.7.12)
- [0.7.11](https://crates.io/crates/mhr-gpui-kit/0.7.11)
- [0.7.10](https://crates.io/crates/mhr-gpui-kit/0.7.10)
- [0.7.9](https://crates.io/crates/mhr-gpui-kit/0.7.9)
- [0.7.8](https://crates.io/crates/mhr-gpui-kit/0.7.8)
- [0.7.7](https://crates.io/crates/mhr-gpui-kit/0.7.7)
- [0.7.6](https://crates.io/crates/mhr-gpui-kit/0.7.6)
- [0.7.5](https://crates.io/crates/mhr-gpui-kit/0.7.5)
- [0.7.4](https://crates.io/crates/mhr-gpui-kit/0.7.4)
- [0.7.3](https://crates.io/crates/mhr-gpui-kit/0.7.3)
- [0.7.2](https://crates.io/crates/mhr-gpui-kit/0.7.2)
