# gpui-base Architecture

## Status and Scope

`gpui-base` implements the behavior shared by `gpui-component` and applications
that supply their own visual design. For individual methods, see the exports
in `crates/base/src/lib.rs` and the Rust API documentation.

## Behavior and Presentation

Base handles reusable behavior and the geometry it requires. The presentation
layer chooses brand colors, typography, control density, borders, radii, icons,
variants, and the final composition. That layer can be `crates/component` or
the application itself.

A headless control can be more than an empty `Div`. Keyboard navigation, text
editing, popup collision handling, virtualization, calendar grids, resizable
panels, and toast stacking all need internal structure, measurement, or retained
state. Base handles these details so each caller doesn't have to implement them
again.

## Dependency Direction

```text
                       application
                     /             \
                    ▼               ▼
       application-owned UI     gpui-component
                    \               /
                     └──────┬──────┘
                            ▼
                        gpui-base
                            ▼
                           GPUI
```

Dependencies point downward. Base must work when initialized directly and
must not import themes, assets, or façade types from `gpui-component`.
`gpui_component::init` can initialize base and apply a theme.

The workspace has no registry crate or CLI for distributing component source.
`gpui_new` only creates applications.

## Module Families

The four kinds of public modules differ in how callers use them.

### 1. Semantic elements

Examples include Button, Checkbox, Radio, Switch, Toggle, Link, Tabs, Progress,
Avatar, and the semantic Table parts.

These modules typically implement GPUI interfaces directly:

```text
IntoElement
+ Styled
+ ParentElement where composition is meaningful
+ InteractiveElement for interactive roots
```

They provide a stable element identity, event normalization, focus behavior,
keyboard activation, accessibility semantics, controlled values, and optional
semantic-state styles. The caller supplies visible children and presentation.

`Button::new("save")`, for example, receives an `ElementId`, not a label. It has
no default height, padding, background, border, or radius.

### 2. Compound behavior roots

Examples include Accordion, Dialog, AlertDialog, Sheet, Popover, HoverCard,
Select, Combobox, DatePicker, and Popup.

These modules coordinate multiple parts or children supplied by the application.
They handle interactions that are hard to implement consistently at each call
site:

- requests to open or close a control and the reason for each change
- focus transfer between trigger and content
- Escape, Confirm, and directional key actions
- dismissal order
- backdrop hit testing
- focus trapping
- trigger measurement and popup placement

Use `DialogTitle`, `DialogDescription`, and `DialogClose` to identify the parts
of a dialog. Base doesn't search the descendant tree to infer their roles.

### 3. Stateful systems

Examples include InputState, TextareaState, EditorState, CalendarState,
TreeState, SliderState, ResizableState, OtpState, ColorPickerState,
QuestionnaireState, ToastManager, ToastStackState, NavStackState, DockArea,
and TabGroup.

These modules retain data across frames for measurement, subscriptions,
history, focus, or incremental updates. They usually store it in a GPUI
`Entity`, in keyed element state, or in a model the application passes back to
the element.

Applications customize rendering without taking over the behavior. Calendar
passes a `CalendarItem` with its behavior already attached and a
`CalendarItemState` to the item renderer. Tree handles flattening, expansion,
selection, keyboard navigation, and virtualization. The caller renders each
visible `TreeEntry`.

### 4. Infrastructure and utility modules

Examples include Positioner, Scrollbar, VirtualList, FocusTrapElement,
AutoScroll, motion, History, geometry helpers, measurement, theme tokens, and
global initialization.

Many controls use the same layout algorithms, lifecycle logic, and data
structures. Each utility exposes a small interface that callers can test
without reproducing the algorithm.

## State Ownership

Who owns the state depends on how the control uses it.

### Controlled values

The application passes the current value to Checkbox, Radio, Switch, Toggle,
Select, and similar controls. The control reports a requested change to the
application rather than updating the value itself.

```text
application value
      │
      ▼
base element ── activation ──▶ on_change(next_value)
      ▲                            │
      └──── next render ───────────┘
```

When modifier keys matter, the callback for a pointer action receives the
`ClickEvent`. A request from the model, such as a pagination request, doesn't
need a synthetic pointer event.

### Handles and explicitly shared state

Use `DialogHandle` to open or close a dialog programmatically. The dialog still
reports the `DialogChangeReason`. Scrollbar adapters share a scroll handle, and
`ToastStackState` holds the shared geometry of a toast stack.

Use each handle for one behavior. Don't share it between unrelated viewports
or component instances.

### Entity-backed state

Use `Entity<State>` for GPUI observation, subscriptions, focus handles, or
incremental notifications. The entity stores the data the control needs to
operate. The presentation layer decides how to display it.

### Keyed element state

`window.use_keyed_state` stores small amounts of temporary state by element
ID. Keep the `ElementId` stable across renders. A new ID can reset focus,
measurements, animations, or the record of whether a control is open.

## Styling Model

Base supports three ways to style a control:

1. Use GPUI `Styled` methods to style an instance.
2. Use typed style builders for semantic states like checked, selected, or
   disabled.
3. Use GPUI's native runtime modifiers for hover, active, and focus-visible.

Controls share `state_style::resolve_style` so semantic styles take precedence
in a consistent order. See [Styling and Motion](STYLING-AND-MOTION.md).

For compound and stateful controls, applications can also use:

- GPUI `Styled` on the root or a part
- custom children
- typed part elements
- item renderer callbacks
- style refinements for internal virtualized containers
- presentation snapshots such as `InputPresentation`

## Public Data Types Across the Seam

Keep the fields of public structs private when passing data between base and
an application. Controls often need new state flags as they gain features.
Adding a field breaks callers that construct a struct literal. Removing or
renaming a public field breaks callers that read it.

Provide a getter for each field. For types that callers construct, provide
`new` and a chainable setter for each field. Use distinct names for setters
and getters:

- For a type with only boolean fields, name each setter after its field. Use
  `is_<adjective>` or `has_<noun>` for getters, not `can_`. This matches the
  naming convention for elements.
- For types with non-boolean fields, prefix all setters with `with_` and use
  the field names for getters. For example, `RenderOptions::with_item_ix`
  pairs with `RenderOptions::item_ix`. This follows `Sizable::with_size`.

A setter that takes `self` by value also replaces Rust's struct update syntax
when private fields rule it out:

```rust
// Replaces RenderOptions { item_ix, ..*options }.
item.render_item(&options.with_item_ix(item_ix), window, cx)
```

For a type constructed only inside its own module, private fields and getters
are enough to preserve compatibility. A public builder would let callers
construct values that only the module should create. For example, only
`InputBaseState::presentation` constructs `InputPresentation`. Its non-boolean
getters use the field names, so setters couldn't also use those names.

Two existing types use the boolean naming convention for flags alongside
other fields. `CalendarItemState::new` takes a `CalendarItemKind`.
In `InputContextMenuCapabilities`, `offset` sets the optional byte offset
and `opened_at` returns it. Here's how to set and read the flags:

```rust
let capabilities = InputContextMenuCapabilities::new()
    .code_editor(true)
    .selection(true);

if capabilities.is_editable() && capabilities.has_selection() { /* ... */ }
```

If several callers combine fields the same way, put that calculation on the
type. For example, `is_editable` tests `!disabled && !readonly`. The rule can
then change or take more inputs without changes at each call site.

Spell out `ComboboxTriggerContext` rather than abbreviating `Context` to `Ctx`.
GPUI reserves `cx` for `App`, `Context<T>`, and `AsyncApp`. In a callback that
receives both contexts, use `cx` for GPUI and give the other parameter a
descriptive name instead of `ctx`.

The private-field rule applies to state snapshots (`InputPresentation`,
`CalendarItemState`), capability sets (`InputContextMenuCapabilities`), render
contexts (`ComboboxTriggerContext`), and options (`RenderOptions`). There are
two exceptions:

- Fixed sets of fields that define a value, as in `Point`, `Selection`,
  `Edges`, `IndexPath`, and `FoldRange`
- Types that mirror an external schema, such as the LSP `Diagnostic`

`ColorTokens`, `RadiusTokens`, and other records in `theme_tokens` still have
public fields. Adding a field can break callers because every `gpui-component`
theme constructs these records.

## Input, Textarea, and Editor Architecture

Text editing requires more machinery than a semantic element. All three
controls share an editing engine, but callers can use a text field without
learning the full editor API.

### Public forms

Both `gpui-base` and `gpui-component` expose three purpose-specific forms:

| Form       | State           | Intended interface                                                                                        |
| ---------- | --------------- | --------------------------------------------------------------------------------------------------------- |
| `Input`    | `InputState`    | Single-line values, placeholders, masks, validation, and submission                                       |
| `Textarea` | `TextareaState` | Ordinary multi-line text, fixed rows, soft wrapping, and optional auto-grow limits                        |
| `Editor`   | `EditorState`   | Source text, language-aware highlighting, line numbers, folding, search, diagnostics, and LSP integration |

`gpui-base` provides unstyled controls. `gpui-component` applies its theme and
sizing rules. `InputBase` is the frame that provides input semantics, state
styles, accessibility, and a place for application content. It isn't a fourth
editing control. Call `describes_text` on a frame around text, or a screen reader
won't hear that the field has the focus.

Existing single-line callers can keep using `Input::new(&Entity<InputState>)`
in `gpui-component`. `InputState` wraps the engine rather than aliasing it.
Its API excludes multiline editing, auto-grow, gutters, folding, diagnostics,
and LSP configuration. For multiline text, use `TextareaState` or
`EditorState`.

### Shared engine

`InputBaseState` handles the work all three controls share:

- Rope-backed text and edit history
- cursor, selection, IME, clipboard, and focus
- shaping, layout, hit testing, and painting the selection and caret
- auto-scroll, viewport scrolling, and cursor visibility
- native text-content integration on supported platforms

The public API is `gpui_base::input`. The re-exports in `mod.rs` keep the
API independent of the directory layout under `crates/base/src/input`:

| Directory | Responsibilities |
| --- | --- |
| `base/` | Shared editing engine and input mechanics |
| `input/` | Single-line control and state interface |
| `textarea/` | Multiline control and state interface, marks, spelling, and suggestions |
| `editor/` | Editor control and state interface, display mapping, highlighting, search, diagnostics, decorations, indentation, and LSP |

`InputState`, `TextareaState`, and `EditorState` are distinct GPUI entity types.
Each configures the shared engine and forwards `InputEvent`. The controls use
a private interface to `InputBaseState` for composition.

Only Input supports masking, validation, and number stepping. Textarea controls
rows, soft wrapping, Enter submission, and auto-grow policy. Editor alone
handles indentation, folding, decorations, diagnostics, search, LSP providers,
overlays, line number and gutter painting, and syntax highlighting.

### Presentation and geometry

Use `InputEditorStyle`, highlighter interfaces, fold-icon renderers, context
menu adapters, and the higher-level controls to customize the presentation.
`gpui-component` supplies editor insets from its sizing system. The editing
engine uses the insets to keep text, the fixed gutter, and scrollbars in one
coordinate system:

- Text stays inset from the frame.
- Vertical and horizontal scrollbars end at the frame edge.
- The gutter background covers the entire fixed column, including the top,
  bottom, and leading insets.
- Focusing the editor doesn't add the focus border used for single-line input.

The presentation layer chooses the inset values. Base uses them only for
geometry, so the editing engine can keep text, gutter, and scrollbars aligned.

### Input groups

`gpui_component::input::InputGroup` places one `Input` or `Textarea` in a
shared frame with typed addons and buttons. The caller keeps the editing
state. The control uses the ordinary styled `Input` without its own border,
background, or focus ring. This lets a group support paste hooks, touch
selection, native menus, and accessibility without duplicating the input API.

`InputGroup` supplies the outer border, radius, focus and error styles, and
four logical regions for addons. `InputGroupButton` wraps a `Button` and uses
`Sizable` for compact sizing. The editing engine still handles textarea
viewport geometry. The caller can style validation errors independently of
whether the control accepts an edit.

Platform adapters disable folding on WebAssembly, use `web_time` where needed,
and compile native text-content support only on supported targets.

## Overlay and Positioning Architecture

Overlay modules separate lifecycle from placement and presentation.

### Positioner

`Positioner` clamps both kinds of placement to the viewport:

- For side placement, choose the preferred side, alignment, and offset. The
  popup can flip to the opposite side.
- For corner placement, anchor the popup to the trigger. It won't flip sides.

Popup measures its trigger during prepaint and saves the bounds in keyed
state. On the next frame a deferred element renders the positioned content.
Tooltip uses the same collision handling in `Positioner`.

### Modal hosts

Dialog and Sheet create hosts the size of the viewport. They trap focus,
handle keyboard actions and dismissal through the backdrop or overlay, and
control callback order. The application positions the popup or panel by
styling the supplied popup or surface. It can center it, align it to the
right or bottom, or use a custom layout.

The overlay and its hit target occupy separate layers. The surface paints
above the dismissal target so clicks inside the content don't dismiss the
modal.

## Scrolling and Virtualization

Scrollbar uses `ScrollbarHandle` to read the viewport bounds, current offset,
and content size. The handle also supports offset updates and optional drag
notifications. Adapters are available for GPUI's `ScrollHandle`,
`UniformListScrollHandle`, and `ListState`, and for `VirtualListScrollHandle`
in base.

Scrollbar normally overlays the viewport reported by the handle. Two methods
let a control specify a different viewport:

- Use `viewport_bounds` for custom-painted bounds, as the editor does.
- Use `viewport_from_layout` for bounds from the current frame's layout.
  DataTable uses this to exclude fixed headers and columns.

VirtualList lays out variable-size items, calculates the visible range, masks
content, defers scroll-to-item requests, and clamps offsets. The caller
supplies item sizes and renders only the requested range. Tree uses GPUI's
uniform list because its visible entries all have the same height.

`ScrollableMask` handles wheel events separately from scrolling. GPUI's
overflow listener runs during bubbling and doesn't stop propagation. In a
`gpui::list`, the list registers its listener after its items paint. Bubbling
runs listeners in reverse registration order, so the list handles the event
before a nested scroll area can.

The mask sits beside the scrolled element in the tree. It consumes wheel
events during capture when its axis dominates the gesture and ignores events
while occluded. It locks to the initial axis to filter out small changes in
direction. At the edge, a vertical mask passes events to the ancestor while a
horizontal mask keeps consuming them. This matches platform scrollers.

Markdown tables use `horizontal_scroll_area` to pair a viewport with a mask.
When a Markdown code block sets `overflow.y` to `Overflow::Scroll`, its
viewport gets a vertical mask and a `Scrollbar`.

Use one handle per logical viewport. Sharing a handle between nested or
unrelated scroll areas causes their offsets, hitboxes, and scrollbar geometry
to interfere.

## Dock Layout Architecture

`crates/base/src/dock` handles the layout tree, persistence, drag hit testing,
resize calculations, active-panel state machine, zoom, focus, and panel
registry. In `crates/component/src/dock`, `DockSkin` implements the renderer
traits for the tab bar, toolbar, drop indicators, and dock toggles. Without a
renderer, `DockArea` still supports docking, dragging, and persistence but
draws no chrome.

### The layout tree

Each region has a single `PaneTree` that defines its layout. The regions are
the center and the left, bottom, and right docks. The tree stores IDs rather
than GPUI entity handles. A `NodeId` identifies a container and a `PanelId`
holds a panel's `EntityId`.

The private `NodeKind` has two variants, `Split` and `Tabs`. Only `Tabs` can
hold a panel.
Callers borrow a `PaneRef` to read a node rather than constructing one.
All mutations go through `insert_panel`, `remove_panel`, `move_panel`, `split`,
`set_active`, or `set_sizes`. Each method normalizes the tree before returning.

Base gets a panel's name, visibility, and dump from a `PanelSource` instead of
querying the entity directly. Tests can exercise the layout operations as
pure functions without a `TestAppContext`.

Use `DockLayout::h_split`, `v_split`, and `tabs` with `.child(...)`,
`.panel_view(...)`, and `.active_index(...)` to describe a tree without
creating container entities. `DockArea::set_center` and `set_dock` reconcile
the layout with live entities when you install it.

Wrap each panel with `gpui_component::dock::panel_handle(panel)` so the
renderer has access to its presentation. Pass the handle to
`DockLayout::panel_view` for a new layout or `DockArea::add_panel_view` for a
live one. Return the wrapped handle from the builder closure passed to
`register_panel`.

```rust,ignore
let center = DockLayout::h_split()
    .child(DockLayout::tabs().panel_view(panel_handle(files), cx), Some(px(240.)))
    .child(DockLayout::tabs().panel_view(panel_handle(editor), cx), None);
dock_area.update(cx, |area, cx| area.set_center(center, window, cx));
```

Use `DockLayout::panel` and `DockArea::add_panel` only for docks without a
skin. Both take a bare `Entity<P>`. Docking, dragging, and persistence still
work, but a skin can't recover the presentation from a bare entity. It draws
`panel_name` instead of the title and emits a `tracing::warn!` once per panel.

### Normalization

`normalize` walks the tree in post-order until a pass makes no changes. This
replaces the mutually recursive calls between `StackPanel` and `TabPanel`
that used parent pointers to collapse the tree.

1. Remove empty `Tabs` and `Split` nodes except at the root.
2. Replace a single-child `Split` with its child. The child keeps its `NodeId`
   and inherits the split's slot size.
3. If two nested splits have the same axis, move the inner split's children
   into the outer split in place of the inner one.
4. Clamp `active_ix` to the range of panel indices.
5. Apply `RootKind`. The center always keeps a `Split` root, so even an empty
   center serializes as a stack. A dock allows either kind of root.

Normalization is idempotent and needs neither parent pointers nor deferred
work. The tree is consistent as soon as the edit returns. If 64 passes don't
suffice, base logs a warning that the tree may still need normalization.

### Reconciliation

`DockArea` stores the tree and caches container and panel entities by
`NodeId` and `PanelId`. After an edit reports a change, `DockArea` walks the
tree and updates the cache:

1. Create entities for container IDs missing from the cache.
2. Drop entries for IDs no longer in the tree and call `on_removed` on panels
   that left.
3. Update sizes and `active_ix` in the remaining entities.
4. Emit `DockEvent::LayoutChanged`.

Surviving nodes keep their IDs through edits and normalization. If the set of
containers stays the same, reconciliation creates and drops no container
entities. Dragging a panel preserves the state of unrelated panels.

### Rendering seam

`TabGroup` mirrors the tree's panel list and stores the active index, focus
handle, drag-and-drop hit state, and zoom flag. It renders the structure and
leaves its appearance to `TabGroupRenderer`. `DockArea` delegates the
appearance of the area frame and docks to `DockAreaRenderer`.

Base sets up the drag source and handles drop-target hit testing, keyboard
actions, and focus. Renderers receive the resulting state through
`TabGroupContext` and `DockContext` instead of receiving drag events.

A styled panel implements both traits:

- `gpui_base::dock::Panel` defines behavior through `panel_name`, `visible`,
  `closable`, `zoomable`, `set_active`, `set_zoomed`, `on_added_to`,
  `on_removed`, and `dump`.
- `gpui_component::dock::Panel` adds `title`, `tab_name`, `toolbar_buttons`,
  `dropdown_menu`, and `zoom_control` for presentation.

## Theme Projection

The base `Theme` contains:

- the light or dark appearance
- `SemanticThemeTokens` for colors, radius, spacing, typography, and shadows
- global Scrollbar defaults
- colors for Resizable handles
- plot motion defaults

Semantic tokens describe roles and scales rather than individual components.
The presentation layer reads and applies them. Setting a token alone doesn't
style a base control.

`gpui-component` copies the relevant settings from the active theme into base
at initialization and on theme changes. Applications that use base directly
can edit `gpui_base::Theme::global_mut(cx)`.

## Motion and Lifecycle

The presentation layer chooses which properties to animate and how to
coordinate the animations. Ordinary semantic controls don't add animations
of their own. The generic `motion::transition` function handles keyed
interpolation, timing, reversal, animation frames, and reduced motion.

A module can manage motion that's inseparable from its layout. Callers must
be able to configure that motion. For example, `ToastStack` uses `ToastMotion`
to coordinate expansion, collapse, measurement, and overlap. Each `Toast` is
still an unstyled semantic root. The application supplies its content and styles.

## Initialization

Call `gpui_base::init(cx)` before constructing base controls.
`gpui_component::init(cx)` already calls `gpui_base::init(cx)`, so don't
call both.

Base initialization does the following:

- Installs the global base theme if absent and initializes shared global state.
- Applies the operating system's reduced-motion preference through
  `App::set_reduce_motion`. The application's own setting takes precedence.
  See `reduce_motion.rs` for the sources on each platform.
- Registers key bindings and infrastructure for dialog, focus traps, popover,
  sheet, combobox, color picker, select, number input, time field, input,
  tree, tabs, text, and root.

## Relationship to `gpui-component`

`gpui-component` handles presentation and compatibility above base. It can:

- Map its theme to base tokens and infrastructure defaults.
- Wrap base elements with labels, icons, sizes, variants, and product layout.
- Supply application-specific popup menus, LSP views, and native integrations.
- Keep existing public interfaces while delegating behavior to base.

When moving a control to base, check more than the type name and whether the
adapter compiles. Preserve behavior, focus, keyboard interaction, accessibility,
overlay geometry, and visual output.

## Design Invariants

Changes to `gpui-base` should preserve these invariants:

1. Base remains independent of `gpui-component` presentation and assets.
2. Reusable behavior is implemented once behind the lowest useful interface.
3. Applications can replace the visual language without reimplementing the
   behavior module.
4. Behavioral geometry stays with the module that must keep it correct.
5. Controlled elements report intent and do not own application values.
6. Stable element identity is documented wherever keyed state is used.
7. Pointer and keyboard paths converge on the same semantic action.
8. Accessibility is behavior, not optional decoration.
9. Overlay coordinates, paint order, and hitboxes use one viewport model.
10. One scroll handle represents one logical viewport.
11. Isolate platform differences behind adapters or conditional implementations.
12. Public types that pass between base and the application use private
    fields and getters. Provide a builder when callers need to construct a
    value. Adding a field should not break callers.
