---
name: sitka-gpui
description: 'Build Rust desktop applications with Sitka, published as sitka-gpui. Use this skill for setup, component choice and use, state, themes, and window overlays. Components include Button, Input, Select, Dialog, Sheet, Tabs, Sidebar, List, DataTable, Tree, and Chart. Also use it for GPUI actions, key bindings, async tasks, contexts, custom elements, entities, events, focus, global state, layout, styling, ElementId, and tests including UI integration tests. Read the Coding Guides before decisions about architecture, state ownership, public APIs, naming, or testing. Use sitka-gpui-design-guides for the Design Guides.'
---

# Sitka

Add `sitka-gpui` as your only UI dependency. In Rust, import GPUI with
`use sitka_gpui::*;`. The same crate provides styled components through
`sitka_gpui::component`, unstyled behavior through `sitka_gpui::base`, default
icons through `sitka_gpui::assets`, and platform support through
`sitka_gpui::platform`.

Start with [component-family conventions](references/conventions.md) to
choose a constructor, state owner, event, and layout. Then check that the
component supports what you need.

The [tested application recipe](references/recipes.md) shows a complete view
with retained state, subscriptions, and overlay layers.

## Read the Guides First

Read the relevant guides themselves and follow their rules. Don't rely on this
summary, a similar file in the codebase, or training data.

| Guide                                                  | Read before                                                                                                                   |
| ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| Design Guides, skill `sitka-gpui-design-guides`          | Choosing components, layout, spacing, hierarchy, color, density, interaction states, overlays, motion, interface copy          |
| [Coding Guides](references/coding-guides.md)           | Crate layering, `RenderOnce` vs `Entity<T>`, state ownership, `ElementId`, events, focus, async, public API, naming, testing |

For visible changes, read the Design Guides first. Structure the code to
preserve the design. If the design skill isn't installed, read
[its guide in the repository](https://github.com/mesa-hills-research/gpui_kit/blob/main/skills/sitka-gpui-design-guides/references/design-guides.md).
The coding guide's links to the Design Guides go to that skill, and its links
to GPUI concepts go to this skill's references and to GPUI's API on docs.rs.

### Coding Guides section map

Read the whole guide for a new crate, module, or feature. For a narrow change,
read "Architecture at a glance" and "Rules for coding agents" first, then the
section for the change (`grep -n '^## ' references/coding-guides.md`).

| Section                              | Read when                                                              |
| ------------------------------------ | ---------------------------------------------------------------------- |
| Make the common path inexpensive     | Choosing framework types and ownership before adding a cache           |
| Architecture at a glance             | Always. Check crate layers and ownership.                              |
| Bootstrap and root ownership         | `main`, `init`, `Root`, window creation, app-level state               |
| Understand GPUI's phases and contexts | Anything touching `App`, `Window`, `Context<T>`, render vs update      |
| Choose the right unit                | Deciding `RenderOnce` vs `Entity<T>` vs custom `Element`               |
| State ownership                      | Where a piece of state lives, who mutates it, `Entity<State>` handles  |
| Stable identity                      | `ElementId`, lists, repeated elements, keyed state                     |
| Rendering and composition            | `render`, builder chains, `when`/`map`, child composition              |
| Behavior and presentation boundary   | `gpui-base` vs `gpui-component` vs application code                    |
| Theme and styling                    | `cx.theme()`, tokens, `Styled`, sizes, variants                        |
| Events, actions, and focus           | `cx.emit`, `subscribe`, `actions!`, keybindings, `FocusHandle`         |
| Async work and side effects          | `cx.spawn`, `background_spawn`, `Task`, I/O, timers                    |
| Layout, measurement, and scrolling   | Flex layout, sizing, `overflow`, scroll handles, measuring             |
| Lists, tables, and large data        | `VirtualList`, `List`, `DataTable`, delegates, large collections       |
| Public API design                    | Public builders, private fields, and setter and reader names           |
| Platform and capability boundaries   | macOS/Windows/Linux/wasm differences, feature gates                    |
| File and naming conventions          | New files, modules, type and method names, `Kind` suffix, `Context`    |
| Testing strategy                     | What to test, `#[sitka_gpui::test]`, `TestAppContext`                    |
| Performance rules                    | Render cost, allocation, re-render triggers                            |
| Common failure modes                 | Before finishing. Check for invented APIs, state in render, and index IDs. |
| Rules for coding agents              | Always when an agent writes code                                       |
| Implementation checklist             | Before finishing. Check every item.                                    |

### Required practices

These rules supplement the guides:

- Check each API signature in the current source. Never invent a method or
  infer one from React, CSS, or an older version of GPUI.
- Put behavior in the framework and presentation in the application. Keep
  colors, sizing, and layout out of `gpui-base`. Keep interaction behavior out
  of application styling code.
- Give repeated elements stable `ElementId` values based on domain data rather
  than list indexes.
- Use builders and reader methods instead of `pub` fields on public data types.
- Spell `Context` in full. Reserve `cx` for GPUI and name other contexts after
  what they hold.

## Documentation

| Crate | Reached as | Docs |
| ----- | ---------- | ---- |
| `sitka-gpui` | `sitka_gpui` | <https://docs.rs/sitka-gpui> |
| `sitka-gpui-component` | `sitka_gpui::component` | <https://docs.rs/sitka-gpui-component> |
| `sitka-gpui-base` | `sitka_gpui::base` | <https://docs.rs/sitka-gpui-base> |
| `sitka-gpui-assets` | `sitka_gpui::assets` | <https://docs.rs/sitka-gpui-assets> |
| `sitka-gpui-writing` | `sitka_gpui::writing` | <https://docs.rs/sitka-gpui-writing> |
| `mhr-gpui` | `sitka_gpui::*` | <https://docs.rs/mhr-gpui> |

Check signatures against the version the application builds with. Cargo keeps
its source in directories such as
`~/.cargo/registry/src/*/sitka-gpui-component-<version>/src`.

The [repository](https://github.com/mesa-hills-research/gpui_kit) has the
source under `crates/`, a gallery page for each component under
`crates/story/src/stories/`, and small applications under `examples/`. Run
`cargo run` to open the gallery.

## Quick Reference

See the [usage guide](references/usage.md) for setup and examples.

```rust
use sitka_gpui::*;

sitka_gpui::application()
    .with_assets(sitka_gpui::assets::Assets)
    .run(|cx| {
        sitka_gpui::init(cx); // Call this first.
        sitka_gpui::open_window(options, cx, |window, cx| {
            cx.new(|cx| AppView::new(window, cx))
        })
        .expect("failed to open window");
    });
```

- Construct stateless `RenderOnce` components in `render`, as in
  `Button::new("save").primary().label("Save").on_click(|_, _, _| {})`.
- For a stateful component, keep an `Entity<State>` in the view. For example,
  initialize `let input = cx.new(|cx| InputState::new(window, cx));` and use
  `Input::new(&self.input)` in `render`.
- Choose `.xsmall()`, `.small()`, `.medium()` (default), or `.large()`.
- Read colors from `cx.theme()`. Examples include `primary`, `background`,
  `foreground`, `border`, and `muted`.
- Import `sitka_gpui::component::WindowExt` to use `window.open_dialog(...)`,
  `open_sheet(...)`, and `push_notification(...)`.

## Component Catalog

Unless a path starts with `sitka_gpui::`, add `sitka_gpui::component::` before it.
For example, `input::{Input, InputState}` means
`use sitka_gpui::component::input::{Input, InputState};`. For the full API, read
the component's module on docs.rs or its source.

### Input & Form

| Component     | Import                                          | Notes                                        |
| ------------- | ----------------------------------------------- | -------------------------------------------- |
| `Input`       | `input::{Input, InputState}`                    | Stateful. Text, password, mask, validation   |
| `Textarea`    | `input::{Textarea, TextareaState}`              | Stateful. Multi-line text                    |
| `Editor`      | `input::{Editor, EditorState}`                  | Stateful. Code editor, `tree-sitter` feature |
| `NumberInput` | `input::{NumberInput, NumberInputEvent}`        | Stateful. Numeric with step                  |
| `OtpInput`    | `input::OtpInput`                               | Stateful. One-time password                  |
| `SpeechButton` | `speech::{SpeechButton, SpeechState}`          | Stateful. Dictation, `speech` feature        |
| `Select`      | `select::{Select, SelectState}`                 | Stateful. Dropdown picker                    |
| `Combobox`    | `combobox::{Combobox, ComboboxState}`           | Stateful. Searchable select                  |
| `Checkbox`    | `checkbox::Checkbox`                            | Stateless. `on_click` receives `&bool`       |
| `Switch`      | `switch::Switch`                                | Stateless. Toggle                            |
| `Radio`       | `radio::{Radio, RadioGroup}`                    | Stateless.                                   |
| `Slider`      | `slider::{Slider, SliderState}`                 | Stateful.                                    |
| `Toggle`      | `button::Toggle`                                | Stateless.                                   |
| `Rating`      | `rating::Rating`                                | Stateless.                                   |
| `Stepper`     | `stepper::Stepper`                              | Stateless. Multi-step progress               |
| `ColorPicker` | `color_picker::{ColorPicker, ColorPickerState}` | Stateful.                                    |
| `DatePicker`  | `date_picker::{DatePicker, DatePickerState}`    | Stateful.                                    |
| `TimeField`   | `time_field::{TimeField, TimeFieldState}`       | Stateful. Time of day, 24/12-hour            |
| `Calendar`    | `calendar::{Calendar, CalendarState}`           | Stateful. Inline month view                  |
| `Form`        | `form::{v_form, h_form, field}`                 | Layout container for form fields             |

### Display & Feedback

| Component   | Import                                    | Notes                                 |
| ----------- | ----------------------------------------- | ------------------------------------- |
| `Button`    | `button::{Button, ButtonGroup}`           | Stateless. Primary UI action          |
| `Icon`      | `{Icon, IconName}`                        | Stateless. Lucide icons               |
| `Badge`     | `badge::Badge`                            | Stateless.                            |
| `Tag`       | `tag::Tag`                                | Stateless. Closable tags              |
| `Avatar`    | `avatar::Avatar`                          | Stateless.                            |
| `Label`     | `label::Label`                            | Stateless. Form label                 |
| `Kbd`       | `kbd::Kbd`                                | Stateless. Keyboard key display       |
| `Alert`     | `alert::Alert`                            | Stateless. Info/success/warning/error |
| `Spinner`   | `spinner::Spinner`                        | Stateless. Loading indicator          |
| `Skeleton`  | `skeleton::Skeleton`                      | Stateless. Loading placeholder        |
| `Shimmer`   | `shimmer::{ShimmerText, ShimmerStyle}`    | Stateless. Streaming-text shimmer     |
| `Marker`    | `marker::{Marker, MarkerVariant}`         | Stateless. Inline status marker       |
| `Progress`  | `progress::{Progress, ProgressCircle}`    | Stateless.                            |
| `Tooltip`   | `tooltip::Tooltip`                        | Via `.tooltip()` on elements          |
| `HoverCard` | `hover_card::{HoverCard, HoverCardState}` | Stateful.                             |
| `Clipboard` | `clipboard::Clipboard`                    | Stateless. Copy button                |
| `TextView`  | `text::TextView`                          | `TextView::markdown(id, text)`, HTML too |
| Image       | `sitka_gpui::{img, ImageSource, ObjectFit}` | GPUI's `img()` element                |

### Overlay & Popups

| Component        | Import                                            | Notes                                    |
| ---------------- | ------------------------------------------------- | ---------------------------------------- |
| `Dialog`         | `dialog::Dialog` + `WindowExt`                    | Via `window.open_dialog(...)`            |
| `AlertDialog`    | `WindowExt`                                       | Via `window.open_alert_dialog(...)`      |
| `Sheet`          | `sheet::Sheet` + `WindowExt`                      | Side panel, via `window.open_sheet(...)` |
| `Notification`   | `notification::Notification` + `WindowExt`        | Via `window.push_notification(...)`      |
| `Popover`        | `popover::Popover`                                | Floating overlay                         |
| `Menu`           | `menu::{PopupMenu, DropdownMenu}`                 | Context menus                            |
| `DropdownButton` | `button::DropdownButton`                          | Button with dropdown menu                |
| `Command`        | `command::{Command, CommandState, CommandGroup}`  | Stateful. Command palette                |
| Focus trap       | `FocusTrapElement`                                | Use `.focus_trap(id, &handle)` on a container. `Dialog` and `Sheet` have it built in. |

### Navigation & Layout

| Component         | Import                                                                   | Notes                     |
| ----------------- | ------------------------------------------------------------------------ | ------------------------- |
| `Tabs` / `TabBar` | `tab::{Tab, TabBar}`                                                     | Tabbed interface          |
| `Sidebar`         | `sidebar::{Sidebar, SidebarMenu, ...}`                                   | App navigation panel      |
| `TitleBar`        | `TitleBar`                                                               | Window title bar          |
| `StatusBar`       | `status_bar::StatusBar`                                                  | Window status bar         |
| `Breadcrumb`      | `breadcrumb::Breadcrumb`                                                 | Navigation breadcrumb     |
| `Pagination`      | `pagination::Pagination`                                                 | Page navigation           |
| `Accordion`       | `accordion::Accordion`                                                   | Collapsible sections      |
| `Collapsible`     | `collapsible::Collapsible`                                               | Single collapsible        |
| `GroupBox`        | `group_box::GroupBox`                                                    | Labeled container         |
| `Resizable`       | `resizable::{h_resizable, v_resizable, resizable_panel, ResizableState}` | Draggable split panes     |
| `Scrollbar`       | `scroll::Scrollbar`                                                      | Custom scrollbar          |

### Data Display

| Component         | Import                                          | Notes                         |
| ----------------- | ----------------------------------------------- | ----------------------------- |
| `DataTable`       | `table::{DataTable, TableState, TableDelegate}` | Stateful. Full-featured table |
| `Table`           | `table::{Table, ...}`                           | Simpler table                 |
| `VirtualList`     | `{v_virtual_list, h_virtual_list}`              | Efficient large lists         |
| `List`            | `list::{List, ListState, ListDelegate}`         | Stateful. Searchable list     |
| `Tree`            | `tree::{Tree, TreeState, TreeItem, TreeEntry}`  | Stateful. Hierarchy           |
| `DescriptionList` | `description_list::DescriptionList`             | Key-value pairs               |
| `Settings`        | `setting::Settings`                             | Settings panel                |

### Chat & Messaging

| Component         | Import                                                   | Notes                                 |
| ----------------- | -------------------------------------------------------- | ------------------------------------- |
| `Message`         | `message::{Message, MessageContent, MessageAlignment}`   | Stateless. Chat message row           |
| `Bubble`          | `bubble::{Bubble, BubbleContent, BubbleVariant}`         | Stateless. Message bubble             |
| `Attachment`      | `attachment::{Attachment, AttachmentContent, ...}`       | Stateless. File/media attachment card |
| `MessageScroller` | `message_scroller::{MessageScroller, MessageScrollerState}` | Stateful. Auto-scrolling message list |

### Charts

| Component | Import                                                          | Notes                          |
| --------- | --------------------------------------------------------------- | ------------------------------ |
| `Chart`   | `chart::{AreaChart, BarChart, LineChart, PieChart, RadarChart}` | Area, bar, line, pie, and radar charts |
| `Plot`    | `plot::Plot`                                                    | `#[derive(IntoPlot)]` for data |

## Testing

Call component interaction coverage **UI integration testing**. These tests
render real components in headless windows, simulate input, and check state,
focus, layout, and owner callbacks. Use `#[sitka_gpui::test]` to run tests and
`sitka_gpui::test` to operate and inspect the UI. Test the production view and
check the result with ordinary Rust assertions.

For unit tests, GPUI context tests, or UI integration tests, read
[Testing](references/gpui/test.md). It covers dependencies, a complete runnable
UI example, scoped native interactions, frames, asynchronous work, and the
limits of accessibility and geometry assertions.

## GPUI References

Read the reference for each GPUI feature the task uses. Start with the contents
at the top of the file.

| Topic                       | File                                                   | Load when                                                       |
| --------------------------- | ------------------------------------------------------ | --------------------------------------------------------------- |
| Actions & keybindings       | [action.md](references/gpui/action.md)                 | `actions!`, `bind_keys`, `on_action`, `key_context`             |
| Async & background tasks    | [async.md](references/gpui/async.md)                   | `cx.spawn`, `background_spawn`, `Task`, async I/O               |
| Context management          | [context.md](references/gpui/context.md)               | `App`, `Window`, `Context<T>`, `AsyncApp`                       |
| Custom elements (low-level) | [element.md](references/gpui/element.md)               | `Element` trait, `request_layout`, `prepaint`, `paint`          |
| Entity state                | [entity.md](references/gpui/entity.md)                 | `Entity<T>`, `WeakEntity`, state management                     |
| Events & subscriptions      | [event.md](references/gpui/event.md)                   | `cx.emit`, `cx.subscribe`, `cx.observe`                         |
| Focus & keyboard nav        | [focus-handle.md](references/gpui/focus-handle.md)     | `FocusHandle`, `track_focus`, Tab navigation                    |
| Global state                | [global.md](references/gpui/global.md)                 | `Global` trait, `cx.set_global`, app-wide config                |
| Layout & styling            | [layout-style.md](references/gpui/layout-style.md)     | `div()`, `h_flex()`, `v_flex()`, flexbox, overflow, positioning |
| ElementId                   | [element-id.md](references/gpui/element-id.md)         | `ElementId`, `.id()`, uniqueness rules, stateful elements       |
| Testing                     | [test.md](references/gpui/test.md)                     | `#[sitka_gpui::test]`, `TestAppContext`, `VisualTestContext`      |

For more detail, use these references:

| Topic | Reference |
| --- | --- |
| Elements | [API, hitboxes, and events](references/gpui/element-api.md) |
| | [Text, interactive, container, and composite patterns](references/gpui/element-patterns.md) |
| | [Complete examples](references/gpui/element-examples.md) |
| | [Performance, state, and pitfalls](references/gpui/element-best-practices.md) |
| | [Custom layouts, async updates, and virtual lists](references/gpui/element-advanced.md) |
| Entities | [API and lifecycle](references/gpui/entity-api.md) |
| | [Model-view, cross-entity, and observer patterns](references/gpui/entity-patterns.md) |
| | [Memory and performance](references/gpui/entity-best-practices.md) |
| | [Collections, registries, debouncing, and state machines](references/gpui/entity-advanced.md) |
| Testing | [Organization, setup, assertions, and running tests](references/gpui/test-examples.md) |
| | [Reentrancy, property tests, and mocking](references/gpui/test-reference.md) |
