---
title: Coding Guides
description: Architecture and coding conventions for maintainable Sitka applications
---

# Coding Guides

Read the [Design Guides](../../sitka-gpui-design-guides/references/design-guides.md)
first. Use the architecture and coding rules below to preserve the design in
Sitka applications.

**Must** marks a lifecycle, correctness, or compatibility requirement. Follow
**should** unless you have a specific reason to depart from the default.
Check the current source and API documentation for exact signatures.

## Make the common path inexpensive

Choose types and owners that keep routine work cheap. Callers shouldn't need a cache every time they reuse a component. Use [SharedString](https://docs.rs/mhr-gpui/latest/gpui/struct.SharedString.html) for text that outlives a render and [RenderOnce](https://docs.rs/mhr-gpui/latest/gpui/trait.RenderOnce.html) for lightweight component values.

Neither type is free. Small costs add up across many elements and renders. Measure hot paths before adding caches. See the [text ownership rule](#own-persistent-ui-text-with-sharedstring) and the rendering sections below.

## Architecture at a glance

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/application-layers-dark.svg">
  <img src="images/application-layers-light.svg" alt="GPUI application architecture layers">
</picture>

Dependencies point down. Higher layers coordinate work and define what the
application does. Lower layers supply reusable behavior and presentation.
Don't make a reusable component depend on an application screen or `gpui-base`
depend on a GPUI Component theme.

| Layer | Responsibility |
| --- | --- |
| Application shell | Compose windows and feature crates. Keep feature logic out of the shell. |
| Feature crate | Expose one capability through a public API. Keep its model, services, views, commands, dialogs, and workflow together. |
| Application component | Reuse a pattern specific to the application. |
| `gpui-component` | Provide themed, general-purpose UI. |
| `gpui-base` | Provide reusable behavior and geometry without application styling. |

### Organize large applications by capability

Give a feature its own crate when you need to maintain its state, lifecycle,
and public API independently. Keep a small feature in a module until splitting
it out has a clear benefit.

The feature owns its model [entities](gpui/entity.md) and the views that
[render](https://docs.rs/mhr-gpui/latest/gpui/trait.Render.html) them. A
dialog that edits a workspace belongs to the workspace feature. Only the
reusable dialog belongs in the UI library.

```text
crates/
├── app/
│   └── src/main.rs             # Compose windows and features
├── workspace/
│   └── src/
│       ├── lib.rs              # The feature's public boundary
│       ├── model.rs
│       ├── commands.rs
│       ├── workspace_view.rs
│       └── rename_dialog.rs
├── search/
│   └── src/
│       ├── lib.rs
│       ├── model.rs
│       ├── commands.rs
│       ├── search_view.rs
│       └── filters.rs
├── settings/
│   └── src/
│       ├── lib.rs
│       ├── model.rs
│       ├── settings_view.rs
│       └── account_dialog.rs
└── shared/
    └── src/
        ├── lib.rs
        └── recent_items.rs     # A stable capability with multiple owners
```

Avoid application-wide `models/`, `views/`, `modals/`, and `commands/`
directories. They group files by implementation role but scatter each feature
across the application.

Reserve [`Global`](gpui/global.md) for application-wide services or registries
and keep each feature's globals private. A model used by one feature doesn't
necessarily need a global. Within a feature, pass cloned `Entity<T>` handles
instead of copying a large `Vec` or other collection.

Between features, share only an explicitly public entity type, small handle,
domain ID, command, event, or interface. Keep model fields and implementation
modules private.

For example, the workspace crate can export a cloneable handle while retaining
the mutable model behind its public API:

```rust
// Condensed workspace/src/lib.rs. Move the private model to model.rs as it grows.
use sitka_gpui::{App, Entity, SharedString};

struct WorkspaceModel {
    name: SharedString,
}

#[derive(Clone)]
pub struct WorkspaceHandle {
    model: Entity<WorkspaceModel>,
}

impl WorkspaceHandle {
    pub fn rename(&self, name: SharedString, cx: &mut App) {
        self.model.update(cx, |model, cx| {
            model.name = name;
            cx.notify();
        });
    }
}
```

The application can keep this handle and pass just a workspace ID to search.
Search doesn't need the workspace's collection or private view. Here's one way
to keep dependencies acyclic:

```text
app ──▶ workspace ──▶ shared contracts
 └────▶ search ─────▶ shared contracts
workspace, search ──▶ sitka-gpui
```

Features may depend on shared capabilities and UI foundations, but not on the
shell or another feature's private modules. Keep dependencies between features
explicit and one-way. If both need the same interface, move it below them.
Give a shared crate a specific purpose and real owners. Avoid cycles and a
catch-all `shared` crate.

Separate features let people and coding agents work in parallel with fewer
file conflicts and less shared state. Changes to shared interfaces still need
coordination. Split crates where ownership and collaboration justify it, not
for every screen or helper.

Cargo may reuse cached dependencies and rebuild less after a local change.
More crates also add overhead. Incremental build times depend on the dependency
graph, public API changes, enabled features, and build configuration.

## Bootstrap and root ownership

Initialize GPUI Component once, before creating component-backed views, and put
`Root` at the first level of each window:

```rust
app.run(move |cx| {
    sitka_gpui::init(cx);

    sitka_gpui::open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| Workspace::new(window, cx))
    })
    .expect("failed to open window");
});
```

Use one `Root` per window, not one per page. It manages overlays, notifications,
modal focus restoration, focus traps, tooltips, menus, and window-wide text
selection. Bypassing `Root` can cause problems that appear only when overlays
nest or focus changes quickly.

## Understand GPUI's phases and contexts

An [entity](gpui/entity.md) retains state across frames. Each call to `render`
returns a new [element](gpui/element.md) tree that describes the current frame.
See [Context](gpui/context.md) for the scope of each context type.

- `Context<Self>` mutates the current entity, creates listeners tied to it,
  emits its events, and notifies its observers.
- `App` gives access to application globals and entity reads/updates without
  implying ownership by the rendered element.
- `Window` owns focus, actions, input dispatch, element-keyed state,
  measurement, and animation-frame requests for that window.
- Use layout, prepaint, and paint hooks only when you need resolved geometry.
  These phases run after `render`.

Never keep `&mut Window`, `&mut App`, or `&mut Context<_>` beyond the call that
receives it. Store a typed handle or domain ID instead. Examples include
`Entity`, `WeakEntity`, `FocusHandle`, and scroll handles.

## Choose the right unit

### Use `RenderOnce` for value-like elements

Prefer [`RenderOnce`](https://docs.rs/mhr-gpui/latest/gpui/trait.RenderOnce.html)
for lightweight, reusable components. The caller supplies the current properties
and handlers. GPUI consumes the value to produce elements. For example, the
caller gives a `Button` or `Checkbox` its label, selected or checked value, and
callbacks.

A `RenderOnce` component can use a little keyed state such as a focus handle.
It doesn't have its own view lifecycle. GPUI can display a frame without
rebuilding that component's element tree, so don't assume its `render` method
runs on every frame.

```rust
#[derive(IntoElement)]
struct EmptyState {
    title: SharedString,
}

impl RenderOnce for EmptyState {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .v_flex()
            .gap_2()
            .items_center()
            .text_color(cx.theme().muted_foreground)
            .child(self.title)
    }
}
```

### Use `Entity<T>` for retained behavior

Use a [`Render`](https://docs.rs/mhr-gpui/latest/gpui/trait.Render.html) view
backed by an entity for complex persistent state or an independent lifecycle.
Examples include subscriptions, async work, history, child entities, and
incremental updates. Store entities in the owning view rather than recreating
them in `render`.

```rust
struct SearchView {
    query: Entity<InputState>,
}

impl SearchView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        Self { query }
    }
}
```

An entity needs lifecycle management and coordination. Use one when identity
must survive a render, not for every visual fragment.

### Elements, views, and behavior systems are different

Choose the public API for the behavior rather than the number of `div` elements
in the renderer. A complex element can still behave like a value for its caller.
A stateful component can accept render callbacks so applications control its
appearance without reimplementing its behavior.

| Kind | Examples |
| --- | --- |
| Semantic elements | Button, Checkbox, Link, and Tabs |
| Compound behavior roots | Dialog, Popover, Select, and Combobox |
| Entity-backed systems | Input, Table, Tree, Dock, and notifications |
| Infrastructure | Positioning, virtualization, scrolling, focus traps, motion, history, and measurement |

## State ownership

### Own persistent UI text with `SharedString`

You must prefer [`SharedString`](https://docs.rs/mhr-gpui/latest/gpui/struct.SharedString.html) for UI text retained across frames or captured in callbacks. This includes labels, titles, and placeholders. Store the value in the owning view or entity. Clone the handle when building elements rather than cloning a `String` on every render.

Use `String` for a mutable editing buffer or text you're still formatting. Convert the result when it's ready. For temporary read-only access during one call, use `&str`.

When deserializing immutable API or JSON text that the UI will keep, make the response field a `SharedString`. Preserve the received value. Put derived or formatted text in a separate domain or view model instead of rewriting the response or repeatedly copying a `String` for the UI. A narrow parsing step outside the UI doesn't need `SharedString`.

Short values can fit inline. Long dynamic values use shared storage, so a clone updates a reference count instead of copying the bytes. Construction can still allocate. See [SharedString](https://docs.rs/mhr-gpui/latest/gpui/struct.SharedString.html) for storage details.

### Choose the narrowest owner that can keep state correct

| State | Owner |
| --- | --- |
| Domain data | Model or feature view |
| Transient view state | View that renders it |
| Reusable component behavior | Component's state type |
| Small local values | GPUI keyed element state if appropriate |
| Shared application services | GPUI globals if appropriate |

Prefer controlled values for ordinary selection and toggles. Pass in the
current value, handle the requested change, update the owner, and render
again. The callback reports intent. Don't keep a second copy of the state.

```rust
Checkbox::new("show-hidden")
    .checked(self.show_hidden)
    .label("Show hidden files")
    .on_click(cx.listener(|this, checked, _, cx| {
        this.show_hidden = *checked;
        cx.notify();
    }))
```

Call `cx.notify()` after a change that affects rendering. Use `cx.emit(...)`
for a semantic event that the owner should handle. Use `cx.subscribe(...)` or
`cx.observe(...)` for callbacks whose lifetime follows an entity.

### Keep ownership links and subscriptions bounded

If a parent owns a child `Entity<T>`, the child must use a `WeakEntity<T>` to
refer back to the parent. A strong reference would create a cycle.
`WeakEntity::upgrade()` returns `Option`, and `update` returns `Result`. A missing
parent is normal. See [Entity](gpui/entity.md) for examples.

Store `Subscription` handles on the view or entity that needs the callbacks,
usually in `_subscriptions: Vec<Subscription>`. Dropping the owner drops the
handles and unsubscribes. A local handle dropped at the end of setup stops the
subscription too soon.

`Subscription::detach()` discards the unsubscribe handle. The callback can
continue until the subscribed entity goes away. Don't detach recurring view
subscriptions by default. Repeated detaches on a long-lived emitter can leave
many callbacks registered. GPUI's `observe` and `subscribe` hold weak subscriber
handles, but a callback that captures a strong handle to its own view can
still create a cycle.

If a view stays alive unexpectedly, check for strong reference cycles between
entities and callbacks that capture strong view handles. Also look for detached
subscriptions or [tasks](gpui/async.md) that outlive their intended owner.
Dropping a task handle cancels unfinished work. The dropped handle doesn't
keep the view alive. These are starting points, not all possible causes.

Don't notify observers just because you read or derived a value. Notifying
unconditionally in `render` schedules another render and can cause an endless
redraw loop. Update related fields together and notify once. If a reusable
state type can't receive a context, document that its owner must emit events
or notify observers.

### Avoid state feedback loops

In text inputs, selections, filters, and controlled popups, an external owner
can set a value and the user can request a change. Don't send an owner-supplied
value back through the user callback during synchronization. Track the source
or compare consistent snapshots to report each change once. Make callbacks safe
to reenter if they can synchronously close, replace, or update the component
that called them.

## Stable identity

An [`ElementId`](gpui/element-id.md) gives an element a stable identity and
keys its local or component state. A component can also use it to identify a
focus target, measurement, or animation. Focus and scrolling otherwise belong
to their dedicated handles.

- Use stable domain IDs for rows, tabs, tree nodes, and repeated controls.
- Namespace child IDs with their owning object when the same control repeats.
- Never derive identity from a translated label or a mutable list index when
  items can be inserted or reordered.
- Do not generate a fresh random ID during `render`.

```rust
Button::new(("delete-project", project.id))
    .danger()
    .label("Delete")
```

Changing an ID resets identity. Do it only when you intend that reset.
The same rule applies to transition channels, overlay tokens, scroll handles,
and persistence IDs. Two independent behaviors that share a key can overwrite
each other's state. A behavior that changes keys every frame can't retain state.

## Rendering and composition

In `render`, read the current state, derive presentation values, and compose
elements. Put domain operations, parsing, and complex mutations in named
methods or services.

```rust
impl Render for ProjectView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .size_full()
            .child(self.render_toolbar(cx))
            .child(self.render_content(cx))
    }
}
```

Extract a render helper if it names a meaningful region and makes the state
easier to follow. Extract a component if the region has its own reusable API
or lifecycle. A long builder chain alone isn't a reason to do so.

Use GPUI Component's fluent traits consistently (`Sizable`, `Disableable`,
`Selectable`, and component-specific builders). Prefer `.when(...)` and
`.when_some(...)` for small adjustments. Use ordinary Rust control flow for
branches that produce substantially different interfaces.

Compose from the standard semantic component before building a custom surface.
Do not reproduce a menu, select, dropdown, or command palette from generic
`div`s merely to match one screenshot. Reusing the component preserves its
item geometry, focus transfer, keyboard navigation, selection, disabled state,
dismissal, and accessibility contract. If the standard component cannot
express a recurring valid pattern, improve its explicit API instead of styling
arbitrary descendants at each call site.

Render callbacks supplied by application code should be side-effect-free. A
list item renderer, menu builder, or dock panel renderer may run whenever its
owner needs to measure or redraw. It must not perform a business operation,
append data, or register an unbounded subscription.

## Behavior and presentation boundary

Base owns reusable behavior and the geometry it requires. The presentation
layer decides how the product looks.

A headless component can need more than an empty `div`. Popup collision
handling, keyboard navigation, editing, virtualization, resizing, focus
traps, and dock reconciliation all require internal structure and state.
Don't make each caller duplicate that work.

Base must not choose brand colors, typography, density, final icons, component
variants, or application composition. Expose styling through `Styled`, typed
state styles, explicit parts, child slots, and item renderers. Define parts
such as titles, descriptions, and close buttons explicitly rather than looking
for them among arbitrary descendants.

## Theme and styling

Read semantic values from the active theme and apply layout with GPUI's
[`Styled` methods](gpui/layout-style.md):

```rust
div()
    .bg(cx.theme().background)
    .text_color(cx.theme().foreground)
    .border_1()
    .border_color(cx.theme().border)
    .rounded(cx.theme().radius)
```

- Don't hard-code product colors, corner radii, spacing, or control geometry.
- Keep raw hex, `rgb`, `rgba`, and `hsla` colors out of application code. Use
  `cx.theme()` or add a missing role to the product theme.
- Prefer rem-based helpers such as `p_2()`, `gap_3()`, `w_64()`, and `text_sm()`
  to direct `px(...)` values in application layout.
- Choose tokens by meaning rather than palette position.
- Keep geometry that doesn't depend on state in the ordinary builder chain.
- Use GPUI's `hover`, `active`, `focus`, and `focus_visible` modifiers for
  interaction states.
- Use component state styles for checked, selected, pressed, or disabled
  controls.
- Track which popup is open so its trigger can stay visibly open or pressed
  until dismissal.
- Guard hover and active styles when a disabled control must not react.
- Keep variants few and meaningful. Don't add a variant for every call site.
- Reserve primary styling for the default action Enter invokes to commit a
  decision. Don't choose it by action count, frequency, or toolbar position.
- Use Badge and Alert variants sparingly and by meaning. Keep ordinary metadata
  neutral rather than giving each enum case or section its own color.

Styles apply in order, starting with the instance style, followed by active
semantic value states, disabled state, and GPUI interaction styles. Each layer
replaces only the fields it sets.

Prefer `Theme::semantic_tokens()` for new application styling. It supplies
color roles and scales for radius, spacing, typography, and shadows without
naming individual components. Keep legacy component-specific values for
compatibility rather than extending them for each new widget.

`Theme::spacing_tokens()` returns the default scale. `Theme::apply_semantic_tokens(...)`
doesn't store custom spacing or elevation scales. You can't recover them with
`cx.theme().semantic_tokens()`. Keep your own `SemanticThemeTokens` or the
subset you need and make it available to application components.

Edit the global GPUI Component theme with `Theme::update(cx, |theme| ...)`.
The theme stores solid colors in `colors` and renderable backgrounds, including
gradients, in `tokens`. Base has its own copy for scrollbars and resize handles.
After the closure returns, `update` synchronizes all three and refreshes every
window. `Theme::change(...)` also updates Base during a full theme change.

`Theme::global_mut(cx)` changes only the fields you edit. For example, a sidebar
could draw its text with new colors but use old tokens for the background.
If you edit `colors` this way, derive `tokens` from `colors`, call
`Theme::sync_base(cx)`, and refresh the windows yourself.

Leave room for outward focus rings. An ancestor with `overflow_hidden()` clips
them. If the design requires extensive clipping, use the theme's focus-ring
policy and keep the focused border visible for keyboard users.

### Base font is the application zoom control

Before `Root` renders, the Component plugin calls
`window.set_rem_size(cx.theme().font_size)` in its `prepare` hook. The theme's
base font size sets the window's `rem`. As in Tailwind, type, spacing, and size
steps all use this relative scale. See the
[Tailwind CSS theme reference](https://tailwindcss.com/docs/theme) for the
scale and the [Style guide](gpui/layout-style.md) for GPUI methods and layout.

Change zoom by updating the base font and refreshing the window:

```rust
Theme::update(cx, |theme| theme.font_size = px(18.));
```

Set the base font size in pixels. Use relative helpers such as `text_sm()`,
`gap_2()`, `px_3()`, `h_8()`, and `size_4()` for child elements so type,
spacing, controls, and icons scale together. If a custom component mixes
rem-based text with fixed padding or icons, document why the fixed parts
shouldn't zoom.

Treat every direct `px(...)` and raw color constructor in application UI as a
review finding. Accept it only for a documented physical/platform boundary,
measured runtime geometry, raster/data color, or the theme/token definition
itself. Convenience and matching a screenshot are not valid exceptions.

Anything cached from resolved layout must include `window.rem_size()` in its
invalidation key, directly or through a revision that changes with it. This
includes wrapped row heights, text shaping/layout, virtual-list measurement,
popup and dialog geometry, icon sizing derived from text, and custom canvas
metrics. For example, Command remeasures variable-height rows when `rem`
changes because a larger font can wrap differently at the same width.

Dock panel zoom is a separate layout operation. It expands a tab group to
fill the DockArea while keeping the container's chrome and the control that
restores the layout. It must not change the window's `rem` size.

## Events, actions, and focus

Use pointer callbacks for behavior specific to the pointer. Use GPUI
[Actions](gpui/action.md) for commands available through shortcuts, menus,
or several input methods. Keep handlers near the view that owns the command.

Implement a command once. Its toolbar Button, `DropdownMenu` item, `ContextMenu`
item, menu-bar item, and key binding should dispatch the same Action or call the
same owner method. Where possible, derive the label, icon, shortcut, and enabled
state from one policy. The menu handles navigation and dismissal. The feature
decides whether to allow the command and what it does.

Use a `Button` or `Action` for commands and the relevant navigation component
for an in-app destination. To reduce emphasis, choose an `outline`, `ghost`,
or icon Button rather than a `Link`. Reserve `Link` for resources that open in
a browser or mail client, such as a URL, web document, or email address. This
is an application convention. `sitka_gpui::base::Link` can route destinations
elsewhere through `open_with`.

Only stop propagation when a nested interaction must prevent its parent from
handling the same event. Blanket propagation stops break menus, selection,
dragging, and window-level commands in ways that are difficult to diagnose.

Call `cx.bind_keys` before `cx.set_menus`. The latter reads the current keymap
and copies shortcuts into the native menu. A shortcut registered later neither
appears next to the item nor activates it through the menu. Call `cx.set_menus`
again if the keymap changes, for example after loading a user keymap or
switching to a locale that rebuilds menus.

Make focus ownership explicit:

- Keep a `FocusHandle` in the entity that owns keyboard interaction.
- Register key contexts and actions on the appropriate focused region.
- Transfer focus when opening an overlay and restore it on dismissal.
- Show keyboard focus with `focus_visible`.
- Don't request focus unconditionally in `render`.

To make a tracked handle a Tab stop, create it with
`cx.focus_handle().tab_stop(true)` or `.tab_index(n)`. The element's own
`tab_index` and `tab_stop` settings don't apply to a handle passed to
`track_focus`. Stateless components such as `Button` can create the handle in
`render` with `window.use_keyed_state`. The keyed state survives subsequent
renders and keeps the Tab order stable.

Attach a `key_context` and its `on_action` handlers to the same focused region.
Registering an Action isn't enough if the focus path doesn't reach it.
Composite widgets should support arrow keys, confirmation, cancellation, Tab,
and, where appropriate, Home, End, or page movement.

Modal surfaces must trap focus and restore the previous valid focus target on
dismissal. Dismiss nested overlays from the top down. If overlays close and
open in quick succession, don't return focus to one that's already closing.

## Async work and side effects

Start a [task](gpui/async.md) from an event, lifecycle hook, or named method.
Don't start work unconditionally in `render`. Capture weak entity handles when
the task shouldn't keep a closed view alive. On completion, check whether the
entity and window still exist. Update state through the GPUI context and notify
once after all related changes.

Keep recurring tasks on their owner so dropping the owner cancels them. Don't
detach them by default. For a one-shot task that must finish independently,
`Task::detach()` gives up the cancellation handle. Handle errors and failed
updates through weak entity handles explicitly.

Represent idle, loading, loaded, and failed states explicitly. Keep previous
data usable during refresh when possible. Prevent duplicate destructive
submissions. Show recoverable errors in the UI rather than relying on logs.

Run expensive parsing or computation on a background executor. Mutate GPUI
entities through the appropriate application context. Tag each result with a
revision or ID and discard it if the request, document, view, or selection
has changed.

## Layout, measurement, and scrolling

`h_flex()` centers its children on the cross axis. `v_flex()` keeps the flexbox
default, `stretch`. Centering works well for an icon and label in a row. Inside
that same row, a column takes its content's height rather than the row's height.
If the column is taller than the row, centering can push its header above the
top edge and clip it.

For columns with a header, footer, or scroll region that depends on the row
height, set `h_full()` on the column or `items_start()` or `items_stretch()` on
the row. For example:

```rust
h_flex()
    .items_stretch()
    .size_full()
    .child(sidebar)
    .child(content)
```

Prefer GPUI layout to manual measurement. Measure when behavior depends on
resolved geometry, as in popups, virtualization, editors, resize handles, and
charts.

- Put measurement and geometry in the layer that owns the behavior.
- Observe bounds in prepaint only when ordinary layout cannot express the
  relationship.
- Never mutate unrelated application state every prepaint.
- Use measurements only for the current frame or revision. Changes to
  typography, rem size, width, theme, or content can invalidate them.
- Centralize shared geometry such as popup flipping and viewport clamping so
  every overlay follows the same edge policy.

Give sibling regions the same spacing token or shared inset rather than
repeating equivalent literals. Add geometry assertions or visual regression
tests for important repeated edges, columns, and gaps. Check several window
sizes, rem values, and display scales. Fractional coordinates can cause a
one-pixel difference on one display even when the default screenshot looks
aligned.

Measure the resolved layout, but don't compensate with a raw `px(...)` offset.
Check for duplicated padding, nested insets, border ownership, font metrics,
or rounding errors. Fix the layout that produced the mismatch.

Give each scrollable region one owner. In a flex layout, apply `min_w_0()` or
`min_h_0()` to the child that should shrink. A flex item keeps its automatic
content-based minimum while its overflow is visible. `Scrollable` handles this
for its wrapper, but an intervening `div` still needs its minimum set explicitly.
Avoid unintentional nested scrolling. Route wheel input to the intended axis
and account for platform and wasm differences in nonportable APIs.

Attach `Scrollable` to the element that owns the full panel, editor, or window
viewport so its scrollbar resolves against the region edge. Put content inset
inside that scroll owner rather than wrapping the scroll owner in a padded
container. A scrollbar floating between content and the panel boundary usually
reveals the wrong scroll owner or padding on the wrong layer.

## Lists, tables, and large data

Virtualize collections that can grow beyond a small, fixed size. Keep row IDs
independent of visible positions. Don't clone the entire collection on each
render. Let the stateful list or table manage navigation, selection, scrolling,
and the visible range. Let item renderers determine how rows look.

Keep updates local and the data model independent of the view tree. Separate
source data and domain IDs from filtering and sorting, selection, viewport and
scroll state, and row rendering.

Invalidate measurements when width, typography, rem size, or row content
changes. Keyboard selection and scrolling to an item must use model coordinates
even when most rows have no elements in the current frame.

## Public API design

- Give reusable components constructors with valid defaults.
- Name builders in the language of the domain. Take and return `Self`.
- Use callbacks to report requested changes. Include pointer events only when
  modifiers or pointer details matter.
- Keep behavioral fields private so they can change without breaking callers.
  Supply builders for construction and readers for inspection.
- Use `is_` or `has_` for boolean readers when the builder takes the field name.
- Use `with_` for non-boolean setters when the reader needs the plain field name.
- Prefer explicit compound parts to inspecting arbitrary descendants.
- Don't force a visual choice when adding reusable behavior.

Public fields are appropriate for record-like configuration, theme tokens,
geometry, and serialized schemas. Mark every public struct with public fields
`#[non_exhaustive]`. Supply constructors, `Default`, or builders so callers
don't need exhaustive struct literals. You can then add fields without breaking
callers. Apply this rule to new types and public API changes. Migrate unrelated
existing types separately.

Keep public module paths stable with explicit re-exports so reorganizing
internal folders doesn't change downstream imports. Prefer platform control
terms and established project names to web framework vocabulary.

## Platform and capability boundaries

Do not assume every native or web target supports the same facility. Window
decorations, accessibility bridges, system notifications, clipboard behavior,
scroll gestures, fonts, and timing can differ. Keep platform-specific code
behind a small interface and define the fallback behavior.

A platform branch must preserve the semantic contract even if presentation
differs. For example, a system notification may have different retraction
support, but the application still needs a coherent delivery state. Test both
the shared state machine and the platform adapter where possible.

## File and naming conventions

- Name views and entities after product concepts such as `ProjectList`,
  `ProjectEditor`, and `SettingsState`.
- Name handlers after intent, as in `confirm_delete`, `open_project`, and
  `on_query_changed`.
- Give each module one main responsibility. Split a file when understanding
  state ownership or lifecycle requires reading unrelated behavior.
- Keep a component's module, state, events, and focused tests together if they
  change together.
- Document invariants and surprising lifecycle constraints. Don't narrate
  obvious builder calls.
- Use `rustfmt` and follow the workspace's Clippy rules. Avoid broad `allow`
  attributes that hide unrelated warnings.

### Vocabulary is part of the API

Use one term for a concept across components. Before naming a method, search
GPUI, `gpui-base`, and GPUI Component for an established term. If none exists,
prefer macOS or Windows control terminology.

In translations, keep API identifiers unchanged and format them as code. Keep
established UI framework terms when translating would lose precision. Explain
them when needed. Don't mix languages just to sound technical.

| Concept | Naming pattern | Example |
| --- | --- | --- |
| Value-like rendered control | noun | `Button`, `Checkbox`, `Tab` |
| Retained behavioral model | `<Control>State` | `InputState`, `TableState` |
| Imperative shared reference | `<Control>Handle` | `DialogHandle`, scroll handle |
| Semantic notification | `<Control>Event` | `TableEvent`, `SelectEvent` |
| Keyboard command | verb or intent noun | `Confirm`, `Cancel`, `SelectNext` |
| Pluggable data/behavior owner | `<Role>Delegate` / `<Role>Provider` | `TableDelegate`, `CompletionProvider` |
| Application-supplied presentation | `render_<part>` or `<part>_renderer` | `render_item` |
| Construction | `new`, or a semantic constructor | `new`, `horizontal`, `vertical` |
| Fluent property | noun/adjective | `label`, `disabled`, `selected`, `placement` |
| General non-boolean replacement builder | `with_<field>` | `with_size`, `with_mode` |
| In-place mutation | `set_<field>` | `set_items`, `set_selected_index` |
| Boolean reader | `is_<adjective>` / `has_<noun>` | `is_open`, `is_closable`, `has_selection` |
| Plain value reader | field noun | `placement`, `selected_value` |
| Callback registration | `on_<event or intent>` | `on_click`, `on_open_change` |
| Rendering a named region | `render_<region>` | `render_toolbar`, `render_content` |

For new APIs, reserve `set_` for methods that mutate through `&mut self`.
Fluent builders consume and return `Self`. Preserve existing names when a
rename would cause needless churn. Builders such as `set_position` are
compatibility exceptions, not examples to follow.

Use `has_<noun>` for something the value holds and `is_<adjective>` for a
state or permission. Prefer `is_closable`, `is_zoomable`, and `is_copyable` to
`can_close`, `can_zoom`, and `can_copy`. If the action has no adjective, name
what it needs. For example, use `has_definition` instead of
`can_go_to_definition`. Don't add `can_` readers.

A boolean builder can take the field name, as in `disabled(bool)` with an
`is_disabled()` reader. For non-boolean fields on public types, use names such
as `with_item_ix(...)` for construction and `item_ix()` for reading. Don't
publish a builder just for symmetry if callers never construct the value.
Prefer `_ix` for new local or internal zero-based indices. Preserve established
public names such as `selected_index` and don't introduce `_idx`.

### Let the enclosing name carry the context

A field's type or a parameter's method may already supply part of the name.
Write `with_item_ix(ix)` rather than `with_item_ix(item_ix)`.

Abbreviate fields consistently within a type. Spelling out just one field
suggests a distinction that might not exist. When shortening a field name,
shorten its `with_<field>` builder to match.

Abbreviate only when the enclosing name makes the meaning clear. If another
part of the ecosystem uses the short form for a different quantity, explain
which one you mean in the doc comment rather than lengthening the name.
Readers can see the explanation at the call site.

### Use precise domain words

| Term | Meaning |
| --- | --- |
| selected | Persistent membership or the active item |
| focused | Current keyboard target |
| hovered | Pointer presence |
| confirmed | Result of activation |
| open / close | Overlay or disclosure state |
| show / hide | Request to display or remove transient content |
| expand / collapse | Structural change |
| disabled | Prevents interaction |
| readonly | Allows navigation and selection but prevents editing |
| loading | Prevents duplicate work while an operation is pending |
| index | Current position |
| id | Stable identity |
| `IndexPath` | Hierarchical position |
| value | Controlled domain data |
| presentation | Immutable snapshot prepared for rendering |
| state | Retained behavior |
| placement | Side or anchor policy |
| position | Resolved geometry |
| size | Semantic control tier |
| width / height / bounds | Geometry |
| child / children | GPUI composition |
| `header`, `footer`, `trigger`, `content` | Named slots with specific roles |

Don't use these terms interchangeably. Spell `readonly` as one word in
identifiers, interface labels, and documentation, as in `readonly(bool)` and
`is_readonly()`. Don't write `read-only` or `read only` for this state.
Never use the index to persist or key data that can change order.

Avoid vague public names such as `data`, `item2`, `handle_action`, `update_ui`,
`process`, `manager`, or `config` when a narrower domain term exists. `Manager`
is appropriate only when a type truly coordinates a collection or lifecycle,
as `ToastManager` does.

### Type and module style

- Use `UpperCamelCase` for Rust types and Actions. Use `snake_case` for modules,
  functions, methods, fields, and local variables. Use `SCREAMING_SNAKE_CASE`
  for constants.
- Export a component's public API from a module named for that component.
  Keep internal folders for state, elements, geometry, platform adapters, and
  tests out of public imports.
- Use singular module names for one component concept and established
  ecosystem names for families (`input`, `table`, `dock`).
- Prefix a wrapper with `Any` only when it erases a type boundary, as in
  `AnyInputState` and `AnyElement`.
- Suffix identifiers with `Id`, zero-based indices with `ix`, and collections
  with meaningful plurals. Do not alternate `idx`, `index`, and `ix` in one
  subsystem.
- Name predicates positively when possible. A positive `enabled`/`visible`
  contract is easier to compose than multiple negatives, but preserve
  established API terms such as `disabled` where they match control semantics.

### Callback and event wording

Use `on_click` for actual clicks. Prefer `on_change(next_value, ...)` for a
controlled Base component. A styled component may keep `on_click` for pointer
details or API compatibility. Don't invent a `ClickEvent` for a model change.

Name lifecycle hooks according to what they do:

- `on_will_change` prepares for a change or vetoes it.
- `on_change` observes a requested or current value.
- `on_confirm` commits a choice.
- `on_dismiss` closes a transient surface.

Document whether a callback runs before, after, or instead of an internal state
change and whether it can synchronously reenter the component.

### Documentation and copy style

Public docs should begin with what a type does and who owns its state. Examples
must use current, compilable APIs and show stable IDs. Document defaults,
platform limitations, focus behavior, callback ordering, and any requirement
to call `notify`, `emit`, or a theme synchronization method.

Follow the [interface-language rules](../../sitka-gpui-design-guides/references/design-guides.md#interface-language) for
labels, commands, confirmation dialogs, capitalization, and ellipses. Keep one
canonical term for each domain object, command, and state.

Translation keys describe stable intent (`dialog.delete_project.title`), not a
source-language sentence or a screen coordinate. Never assemble a sentence
from translated fragments or reuse one key for meanings that happen to share
the same English text.

Let each locale determine word order, pluralization, punctuation, and how much
context to include. Use tests or lint checks for missing keys, unintended CJK
text in English resources, three-dot ellipses, unreviewed ALL CAPS, and
inconsistent terms. A person still needs to decide whether repetition helps.
Check every string in the component with realistic data, longer translations,
and application zoom.

## Testing strategy

Test at the lowest layer that can establish the behavior:

1. Use pure tests for state transitions, geometry, parsing, and ordering.
2. Use GPUI context tests for entities, events, and subscriptions.
3. Use `VisualTestContext` interaction tests for focus, keyboard, pointer,
   layout, and rendered state.
4. Use example or application smoke tests for complete workflows.

Test what interactive components do rather than how they work. Cover pointer
and keyboard activation, controlled value changes, disabled behavior, focus
movement, event count and order, stable identity, and important empty or
failure states. If a bug reproduces deterministically, add a regression test
before fixing it.

For behavior that depends on the real window system, check the accessibility
tree by role, label, value, enabled state, focus, and selection. Element
indexes refer to one snapshot, so read the tree again after each action that
changes state. Use screenshots for visual details the tree can't express.
Use coordinate input only as a fallback. Report automated and manual checks
separately.

## Performance rules

- Do not mutate state or notify unconditionally in `render`.
- Avoid rebuilding entities, subscriptions, focus handles, and expensive data
  structures per frame.
- Notify the narrowest owning entity after a coherent state change.
- Virtualize long collections and render only the visible range.
- Capture stable handles or shared data instead of cloning large strings or
  collections just for a closure.
- Measure before adding caches. A cache must have a clear invalidation owner.
- Keep animation work bounded and honor reduced motion.

## Common failure modes

Avoid these patterns:

- One entity containing the entire application's unrelated state.
- Business logic and network requests embedded in a long `render` method.
- Random or index-based `ElementId` values for reorderable content.
- Literal colors and radii that break custom themes.
- Custom clickable `div`s where a semantic component already supplies focus,
  keyboard, disabled, and accessibility behavior.
- Duplicated local state that drifts from a controlled model value.
- `cx.notify()` loops caused by mutation during every render.
- Nested scroll containers without explicit ownership.
- A new component variant for a one-off screen.
- Confirmation dialogs for reversible, low-risk actions.
- Tests that call internal methods but never exercise keyboard or pointer
  behavior.

## Rules for coding agents

Before editing, read the nearest implementation, its tests, the public
re-exports, and the relevant component documentation. Check signatures in the
current source. Don't infer APIs from React, CSS, or older GPUI examples.

For each change, be prepared to answer these questions:

1. Who owns the behavior and the presentation?
2. Which identities persist, and how long does each piece of state live?
3. How does the component handle pointer input, keys, focus, and accessibility?
4. Who controls layout and overflow?
5. Which theme tokens apply, and what exceptions are intentional?
6. Which test would fail if the behavior regressed?

A person must review and test generated code. Compilation alone doesn't
establish UI quality. Follow the repository's architecture rather than making
broad cosmetic changes to generated code.

## Implementation checklist

Before opening a change for review, check each item:

- Each piece of state and each side effect has an explicit owner.
- The choice of `RenderOnce` or `Entity<T>` fits the component.
- Repeated elements have stable domain-based IDs.
- Theme tokens and component sizes replace isolated visual literals.
- Keyboard actions, focus, disabled state, and overlays work together.
- The UI handles loading, empty results, errors, and cancellation.
- Long data sets use an appropriate virtualized component.
- Public API additions preserve dependency direction and encapsulation.
- Tests establish behavior at the appropriate layer.
- Formatting, Clippy, targeted tests, and relevant examples pass.

See [usage](usage.md) for application setup and the crates' pages on
[docs.rs](https://docs.rs/sitka-gpui) for current API details.
