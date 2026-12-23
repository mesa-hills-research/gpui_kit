# GPUI Shell Architecture

> [!WARNING]
> GPUI Shell is experimental. Scripting interfaces, Standard Runtime
> compatibility, capability semantics, and module behavior may change between
> minor releases.

## Status and Scope

GPUI Shell runs JavaScript applications on `gpui-base`. The host handles
rendering, layout, text editing, focus, overlays, and system access. Scripts
define the composition, presentation, and business logic. The default engine is
QuickJS with JIT support (§6.3).

This reference describes the implementation in `shell/crates/shell`. For
individual methods, use the exports in `shell/crates/shell/src/lib.rs`, the
Rust API documentation, and the generated `sitka-gpui.d.ts`. See
[Architecture](ARCHITECTURE.md) for the boundary between base and the
application and [Styling and Motion](STYLING-AND-MOTION.md) for the tokens
available to scripts.

To run the to-do list, use `cargo run --manifest-path shell/Cargo.toml -p
gpui-shell -- examples/js_todolist` from the repository root.

Scripts can supply dock panels (§15). The crate includes a multi-plugin
manager, but the CLI doesn't use it to load plugins (§18). The status summary
in §26 can lag behind the implementation. Check the source for recent changes.

---

## 1. Overview

A JavaScript application can compose base controls and make every visual
decision, just as a Rust application can. You can change the interface without
recompiling Rust. Rust and the GPU still handle rendering.

The runtime has four parts:

1. An embeddable runtime with a VM, scheduler, error recovery, and hot reload.
   The engine module isolates the VM (§6.5).
2. Bindings for GPUI elements and styles and for `gpui-base` behavior.
3. A system API that checks permissions for filesystem, `localStorage`,
   clipboard, process, HTTP, TCP, and WebSocket access.
4. A command-line host that runs or checks an application directory and
   generates type declarations (§23).

Plugin support includes manifests, discovery, isolated policy, storage,
loading, and unloading (§18). Contribution registration, an authorization UI,
packaging, and distribution are still missing.

### 1.1 Standard Runtime installation and removal

`gpui-shell` includes the Standard Runtime. Script applications don't need to
install LLRT, Node.js, external package tools, or a second VM. A Rust host adds
GPUI Shell as a dependency and initializes it:

```toml
[dependencies]
gpui-shell = { path = "shell/crates/shell" }
```

```rust
gpui_shell::init(cx);
let runtime = gpui_shell::ShellRuntime::new(cx)?;
```

The shell pins LLRT crates to commit `7b95c82a9b15e7ddfb2778eca4b5a63111e74f51`
through `quickjs-jit-stdlib`. LLRT provides implementations and data types. A
local `rquickjs` 0.12 compatibility crate lets LLRT share the shell's
`quickjs-jit` types and VM. GPUI Shell controls the VM, scheduler, `Policy`,
and access to the operating system.

Scripts import bare GPUI Shell module names:

```js
import { Buffer } from "buffer";
import { WebSocket } from "websocket";
import * as fs from "fs/promises";
import process from "process";
import { connect } from "net";
```

Bare imports resolve to built-in modules, modules registered by the host, or
Git dependencies declared in the manifest. Unknown names are errors. The shell
doesn't support `node:` aliases or promise Node.js compatibility.

| API | Implementation and limits |
| --- | --- |
| `buffer`, `path`, `url`, `crypto`, `zlib` | LLRT modules in the existing QuickJS context |
| `console` | LLRT-compatible logging through the `gpui_shell::script` tracing target |
| `process` | The shell filters metadata, bounds asynchronous `run` calls, and routes `exit` through the host. |
| `os` | Read-only platform, architecture, and line ending. The module doesn't invent home or temporary directory paths. |
| `fs/promises` | The shell uses directory handles with explicit permissions. Scripts get neither callback-style `fs` nor unrestricted `std::fs` access. |
| Global `fetch` | HTTP requests and every redirect require permission. The timeout is 30 seconds and the buffered body limit is 8 MiB. |
| `net` | TCP `connect` requires permission. I/O times out after 30 seconds. Each read or write is limited to 1 MiB. |
| `websocket.WebSocket` | Use `connect` with the appropriate permission, then asynchronous `read`, `write`, and `close`. Text and binary messages and frames are limited to 8 MiB. This isn't a browser global or constructor. |

Replace the removed `gpui.fs` and `gpui.process` exports with `fs/promises` and
`process`. You can still use `console` as a global or import it from `console`.

To remove the Standard Runtime from a Rust host, remove the `gpui-shell`
dependency and calls to `gpui_shell::init` and `ShellRuntime`. There's no
separate system runtime or installation directory to remove.

To uninstall a standalone script application, delete its application directory.
To delete its persistent data too, remove only the directory for its generated
identity under `<data-home>/gpui-shell/apps/` (§23). Plugin data lives under
`<data-home>/gpui-shell/plugins/<plugin-id>`. Keep the shared `gpui-shell` data
root when uninstalling one application.

---

## 2. Why It Exists

### 2.1 Three costs in this repository

Changing a gap, color, or filter in a Rust application requires another
`cargo build`. The kit workspace uses the published `mhr-gpui` crates,
Mesquite for tree-sitter support, syntect, and reqwest. A cold build takes
minutes, and even an incremental build can require linking.

Extending the dock in a Rust-only host also requires a rebuild. In
`crates/base/src/dock`, `PanelRegistry` can reconstruct a panel by its
`panel_name`. A panel can store private state in
`PanelInfo::panel(serde_json::Value)`. A placeholder preserves an unregistered
panel when a layout is saved and restored. The host still has to compile in
each implementation. To add a panel independently, a contributor must fork
that host.

Generated Rust interfaces must type-check, satisfy the borrow checker, and
compile before you can try them. A generated script can run and draw
immediately. If it fails, the host can recover from the exception without
exiting.

Editors and code generation tools can use the type declarations in §14.4.
Generated code may assume it can use `document`, the full browser `fetch`,
`require("fs")`, third-party packages, or `setTimeout`. Only the documented
Standard Runtime subset is available. Named stubs report calls to unsupported
globals, and the resolver rejects unknown modules (§19.1).

### 2.2 Who it is for

| Audience              | Situation                                                             | What it needs                                                       |
| --------------------- | --------------------------------------------------------------------- | ------------------------------------------------------------------- |
| Plugin authors        | Adding a panel, command, or side tool to an existing Rust application | Stable contribution points, a sandbox, and dock persistence |
| Internal tool authors | Dashboards, ops panels, data viewers, and one-off tools | Low start-up cost, a complete system API, and packaging |
| Generated interfaces  | A model writing the interface and its interactions | Common syntax, recoverable errors, hot reload, and a typed API contract |

All three uses keep the product core in Rust.

### 2.3 What the reference projects do and do not prove

VS Code supports a large ecosystem of JavaScript extensions through a single
host namespace, declared capabilities, and contribution points. Figma uses
QuickJS in production as a restricted VM for UI plugins. In Neovim, the host
exposes a stable `vim.api` that scripts use to extend the editor.

None of these examples establishes how well scripting works when the script has
to rebuild an element tree. GPUI Shell uses scripts for that step (§20).

---

## 3. Scope and Non-Goals

Scripts control presentation, including styles for individual states, colors,
and spacing. They can use GPUI elements and styles, a subset of `gpui-base`
behavior, semantic theme tokens, the window overlay stack, and a system API
with capability checks.

The runtime will keep these seven constraints:

1. The product core stays in Rust. This includes text editing, syntax
   highlighting, LSP, virtualization, and animation.
2. Interfaces use ordinary functions and builder chains (§5.3) instead of a
   DSL, markup, or JSX.
3. Rust handles layout, painting, hit testing, scrolling, and IME. A virtual
   list can call a script item renderer during layout to describe the visible
   rows, but it doesn't call the view's `render` (§8.4).
4. The VM and GPUI's `App` run on the main thread (§12.4). Scripts don't have a
   `Worker` API.
5. The shell doesn't load native plugins dynamically. Rust lacks a stable ABI,
   and loading native code with `dlopen` into the same process would bypass the
   sandbox.
6. Scripting belongs in `shell/crates/shell` and must not change `gpui-base`.
7. The Standard Runtime offers selected bare modules and a WinterCG-style
   `fetch`, not a browser or Node.js compatibility layer. There is no DOM,
   CommonJS `require`, general Node module resolution, or `node:` namespace.
   The `window` and `process` globals expose only GPUI and host capabilities.

---

## 4. Relation to the Existing Architecture

### 4.1 Layering

```text
     JS application            main.js · views · styles · business logic
              │  import ... from "sitka-gpui" · "gpui-base" · "gpui-fps"
              ▼
     shell/crates/shell ── gpui-shell
     ┌──────────────────────────────────────────────┐
     │ engine/ seam: QuickJS                        │
     ├──────────────────────────────────────────────┤
     │ CallScope · SpecArena · style reflection     │
     │ materialize · theme tokens · capabilities    │
     │ ShellRoot · entities · typings · watch       │
     └──────────────────────────────────────────────┘
              │
              ▼
     gpui-base              behavior · state · infrastructure (unstyled)
              │
              ▼
     gpui / gpui_platform   elements · style · rendering · GPU · platform
```

In the dependency diagram in [Architecture](ARCHITECTURE.md),
`shell/crates/shell` and the script application belong on the application-owned
UI branch alongside `gpui-component`. They don't depend on that crate. The
parts of the runtime above the engine seam are independent of the
scripting language (§6.5).

### 4.2 Why it binds `gpui-base` and `gpui`

Binding `gpui-base` lets scripts set styles, state styles, spacing, and colors.
Binding only `gpui-component` would impose a visual design on every host,
including those with their own design systems. Even a change to a button's
corner radius could require a Rust edit.

Base also has a smaller, more stable API because it leaves out presentation.
For example, `gpui_base::Button` defines 11 public methods and associated
functions directly in its `impl Button` block. The styled `Button` defines 21.
The crates list 27 and 31 dependencies respectively in the main
`[dependencies]` sections of their manifests. A smaller API makes complete
bindings more practical. Partial coverage leaves callers guessing which methods
are available.

A smaller dependency tree also reduces build time and binary size and makes
WebAssembly support more practical. QuickJS already adds a full ECMAScript
engine.

`crates/base/examples/showcase` demonstrates this approach in Rust. It
implements the dock renderer traits, supplies its own `InputEditorStyle` and
colors, uses syntect for highlighting, and builds for WebAssembly.
`examples/js_todolist` composes and styles controls in JavaScript. Its `ui.js`
follows the showcase's visual design.

Imports identify the layer a script uses. Each name belongs to one module:

- `"sitka-gpui"` provides GPUI elements and runtime additions.
- `"gpui-base"` provides layout helpers, components, and the theme.
- `"gpui-fps"` provides the performance overlay.
- Hosts can register the separate `"gpui-component"` adapter without changing
  the meaning of existing imports (§14.6).

### 4.3 What base-first makes the shell carry

Using base leaves four responsibilities to `shell/crates/shell`:

1. Choose the CLI palette. Base supplies default radius and spacing tokens and
   a light palette through `ColorTokens::default()`. Embedders can use those
   defaults or supply their own. The command embeds a separate light and dark
   palette from `src/default-tokens.json` and installs it from `host.rs` after
   initialization (§13.3).
2. Coordinate overlays. Base provides `Root`, but the shell needs its own
   stacking and dismissal order. `Dialog` and `Sheet` each build a
   viewport-sized host. `ToastManager` and `ToastStackState` handle stacking
   geometry, and `FocusTrapElement` traps focus. `ShellRoot` in `root.rs`
   decides how those parts interact (§16).
3. Provide window chrome. Base doesn't supply `Icon`, `IconName`, `TitleBar`,
   `Notification`, or `window_border`. Those belong to `gpui-component`.
   Scripts draw their own chrome and load icons with `svg(path)`. The resolver
   in `assets.rs` uses the application directory.
4. Render the dock. A `DockArea` without a renderer supports docking, dragging,
   and persistence but draws no chrome. `ScriptDockSkin` supplies the renderers
   (§15).

### 4.4 Constraints on existing crates

The shell requires no changes to `crates/base` or `crates/component`. It
depends on `gpui` and `gpui-base`, not `gpui-component`. Consumers that don't
add the shell keep the same build output and dependency tree.

`shell/crates/shell` always enables `gpui-base/inspector`. This enables
`gpui/inspector` in turn. The reflection tables require `#[cfg(any(feature =
"inspector", debug_assertions))]`, so release builds need the feature to expose
reflected styles (§13.1).

---

## 5. Design Principles

**5.1 The host grants capabilities.** Scripts compose and present the interface
using only capabilities the host explicitly registers. The shell doesn't
register the `std` or `os` modules from quickjs-libc or provide a Node
compatibility layer.

**5.2 Elements are values.** `Button.new("id")` returns a description that
expires at the end of the render pass. GPUI consumes elements by value (§8.1).

**5.3 Use ordinary builder chains.** Script builders map one-to-one to the
Rust API, so learning one teaches you the other. Follow the
[Coding Guides](../skills/sitka-gpui/references/coding-guides.md)
and use a single chain with `when` for conditions. A DSL would require a
parser, diagnostics, editor support, and versioning. JSX would require a
compile step before you could see an edit.

**5.4 A context lasts for one call.** `&mut App`, `&mut Window`, and
`&mut Context<T>` are borrows. The call scope checks their validity. An
access outside the call throws a script exception instead of reading a dead
stack frame (§9).

**5.5 Generate bindings from data.** GPUI's reflection tables supply the names
of styles that take no arguments. The same tables drive dispatch and generation
of `sitka-gpui.d.ts` (§14.4). Handwritten bindings can fall out of sync when an
upstream signature changes.

**5.6 Scripts control presentation.** The Rust layer supplies overridable color
tokens rather than imposing a third visual system on top of base. Scripts must
be able to replace the presentation.

**5.7 Start with no grants.** `Capabilities::default()` is the empty set. All
fields are private, so hosts use the builder in `capability.rs` to grant access
(§19.2).

**5.8 Recover from errors.** The shell converts each script error into an
exception with the script's stack, logs it, and displays the failure in the
affected part of the interface. The rest of the host keeps running. Rust panics
don't cross the boundary (§21.1).

**5.9 Isolate the engine.** Keep code above the engine seam unless it
depends on the scripting language (§6.5).

---

## 6. Runtime Overview

### 6.1 Modules

Most of the runtime sits above the engine seam. The element model,
styling, themes, permissions, and context checks work independently of the VM.
Only code below the interface needs to know how the engine represents a script
value.

| Module | Responsibility | Side of the interface |
| --- | --- | --- |
| `engine/` | VM lifecycle, module loading, method dispatch, callbacks, and exception conversion | Below |
| `engine/quickjs/` | Prelude, host API, scheduler, overlays, entities, native bridge, themes, and sandbox | Below |
| `scope` | Host context stack, call phases, and generation checks | Above |
| `snapshot` | `RenderSnapshot` data published by script renders and replayed each frame | Above |
| `metrics` | `RuntimeMetrics` counts and timings for script renders and materializations | Above |
| `spec` | Element descriptions in `SpecArena`, single-use checks, and `debug_tree` | Above |
| `materialize` | Pure Rust conversion of a snapshot to GPUI elements without consuming the snapshot | Above |
| `style` | Style reflection table, bindings for methods with parameters, and spelling suggestions | Above |
| `theme_tokens` | Semantic token lookup and theme revisions | Above |
| `host` | CLI and its default palette | Above |
| `value` | Engine-independent `Bridged` arguments and color and length conversions | Above |
| `error` | Engine-independent `ShellError` type | Above |
| `entities` | One `EntityStore` per runtime for retained state indexed by handle | Above |
| `capability` | Capabilities, installed grant, path resolution, and denial messages | Above |
| `runtime` | `CallbackArena<T>` grouped by snapshot generation, application root resolution, and error display | Above |
| `root` | Window overlay stack in `ShellRoot` | Above |
| `dock` | `ScriptPanel`, `ScriptDockSkin`, panel registration, and name interning | Above |
| `host_modules` | Registry of native modules supplied by the host | Above |
| `view` | `ScriptView` storage for snapshots and integration with GPUI's render loop | Above |
| `assets` | Application directory as the asset source for `svg(path)` | Above |
| `watch` | Source watching and in-place reload | Above |
| `typings` | Generation of `sitka-gpui.d.ts` | Above |

### 6.2 Key Rust types

Every script-defined view, dialog body, and sheet body reaches GPUI through a
`ScriptView`. This sketch shows the normal render path:

```rust,ignore
pub struct ScriptView {
    runtime: Rc<ShellRuntime>,
    object: ViewObject,
    policy: Rc<Policy>,
    current: Option<RenderSnapshot>,
    dirty: bool,
}

impl Render for ScriptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_dirty() {
            self.rebuild(window, cx);
        }
        materialize(&self.runtime, self.current.as_ref().unwrap(), window, cx)
    }
}
```

A clean view only materializes cached data. The implementation also handles
failures. It displays an error over the last good snapshot, or just the error
if the first build failed.

`ScriptView` stores the current and previous snapshots, a dirty flag (§8.4),
and a `ViewObject`. In QuickJS the handle wraps a `Persistent<Object>`. The
view doesn't need to know how the engine represents that object.

Hot reload calls `replace_object` to swap the script object without losing the
window, focus, or element identities (§21.2). The Rust method `invalidate`
marks the view dirty when script calls `cx.notify()`.

Call `gpui_shell::init(cx)` once at startup for the bare runtime. It calls
`gpui_base::init` to initialize base and its default theme and builds the
reflection table before the first script call. The CLI installs its own
palette. For a component catalog, use `gpui_shell::init_with_components`.

### 6.3 The engine choice

The shell uses QuickJS through `quickjs-jit` and `quickjs-jit-runtime` 0.12.11.
The binding is named `rquickjs` in Rust and enables `macro`, `loader`, and
`jit-abi`. The runtime enables `compiler`. QuickJS is the only engine behind
the interface in §6.5.

JavaScript makes application code easy to read. A full ECMAScript engine adds
substantial code, including regular expressions and Unicode support.

QuickJS interprets bytecode. Release builds can JIT-compile hot functions to
native code. Debug builds set the call and loop thresholds to `u32::MAX` to
stay on the interpreter. The shell suspends the JIT during startup, script
initialization, and the first render of a view object. The interpreter alone
emits no machine code, so it avoids the write/execute restrictions that affect
JITs on Apple Silicon. The C interpreter can also compile to WebAssembly.

QuickJS uses reference counting. It releases the value behind a host handle
like `Persistent<Function>` or `Persistent<Object>` when the last reference
goes away. Cycles still have to wait for collection (§7.4).

The cost of each call across the language boundary remains the main reason to
consider a second engine (§20.3). It matters less now that the shell builds a
description only when needed rather than on every frame (§8.4).

The script API must work the same way across engines. Languages can differ in
syntax, but the same use case must produce the same description tree. The same
application activity must also trigger the same number of script renders.

### 6.4 The JavaScript surface

Import each binding from its module. Component type tables expose a single
constructor, `.new`:

```js
import { View } from "sitka-gpui";
import { v_flex, Button } from "gpui-base";

export default class Counter extends View {
  init(props = {}) {
    this.count = props.start ?? 0;
  }

  render() {
    return v_flex()
      .gap(12)
      .child(`${this.count}`)
      .child(
        Button.new("increment")
          .on_click((_event, cx) => {
            this.count += 1;
            cx.notify();
          })
          .child("Increment"),
      );
  }
}
```

The CLI loads `main.js`. Its default export must be a class that extends
`View`. The host creates one instance and mounts it as the window's root view.

The three built-in UI modules correspond to the layers in §4.2. `"sitka-gpui"`
exports GPUI elements and runtime additions. `"gpui"` is a compatibility alias.
`"gpui-base"` exports layout helpers, components, and the theme. `"gpui-fps"`
provides the performance overlay. The optional `"gpui-component"` adapter has
its own module. Each binding belongs to one layer, so the import shows which
layer a script depends on.

Other imports can refer to Standard Runtime modules (§1.1), host modules,
application files, or Git dependencies declared in the manifest (§19.1).

Place each binding according to where it comes from in Rust rather than what
category it belongs to:

| Rust                      | JavaScript                              | Example                                              |
| ------------------------- | --------------------------------------- | ---------------------------------------------------- |
| Method on `App`           | Method on `cx`                          | `App::open_url` → `cx.open_url(url)`                 |
| Method on `Window`        | Method on the `window` global           | `Window::paint_path` → `window.paint_path(path, bg)` |
| Type plus `::new`         | Capitalized type table with only `.new` | `Button::new(id)` → `Button.new(id)`                 |
| Free function             | Lowercase function                      | `div()`, `h_flex()`, and `v_flex()`                  |
| State entity              | Capitalized type table                  | `InputState::new(...)` → `InputState.new({...})`     |
| No GPUI or base equivalent | Conventional web API location          | `localStorage`, `console`                            |
| A standard-runtime module | Lowercase module import                 | `fs/promises`, `process`, and `path`                 |
| View base class           | `class X extends View`                  | `export default class Counter extends View`          |

The `App` methods `open_url`, `spawn`, `read_from_clipboard`,
`write_to_clipboard`, and `focus_handle` belong on `cx`. For example, use
`cx.focus_handle()` to create a focus handle. GPUI has no `FocusHandle.new()`
constructor.

An `Entity<V>` can be a child in GPUI. Likewise, `.child(handle)` mounts a
retained nested view in a script. A view's `render` can also return the handle
directly.

#### Style and behavior methods keep their Rust snake_case spelling

GPUI methods keep names like `items_center`, `size_full`, `gap_2`,
`text_3xl`, `on_click`, and `border_color` in JavaScript. There are three
reasons not to add camelCase aliases:

1. GPUI reflection supplies the entire table of styles that take no arguments
   (§13.1). New methods become available automatically. A second set of names
   would require maintenance.
2. The conversion is ambiguous for dozens of common names. `items_center`
   naturally becomes `itemsCenter`, but should `gap_2` become `gap2` or
   `gapTwo`? Similar choices arise between `text3xl` and `text3Xl` for
   `text_3xl`, and between `roundedTl` and `roundedTL` for `rounded_tl`.
3. One spelling keeps examples, type declarations, documentation, and generated
   code consistent.

A call like `.items_center()` looks unfamiliar in JavaScript, and the file
mixes two naming conventions. In `examples/js_todolist`,
snake_case identifies host methods and camelCase identifies script code like
`visible()`, `setFilter`, and `onConfirm`.

#### `Button.new(id)`, not `new Button(id)`

`new Button(id)` would suggest an instance you could store and reuse. A button
description lasts one render pass, and reusing it throws (§8.3).
`Button.new(id)` matches the Rust constructor without implying a persistent
identity.

A view has an identity and keeps state across frames. GPUI owns the view
(§7.3), so scripts use an ordinary class that extends `View`.

### 6.5 The engine seam

The interface in `shell/crates/shell/src/engine/mod.rs` includes `ShellRuntime`
and two handles that callers treat as opaque, `ViewType` and `ViewObject`. The
main internal entry points are:

```text
ShellRuntime::new(&mut App) -> anyhow::Result<Rc<Self>>
ShellRuntime::new_isolated() -> anyhow::Result<Rc<Self>>
ShellRuntime::arena_mut(&self) -> RefMut<'_, SpecArena>

ShellRuntime::load_app(&Rc<Self>, &Path, entry: &str) -> anyhow::Result<ViewType>
ShellRuntime::load_source(&Rc<Self>, &str, &str) -> anyhow::Result<ViewType>
ShellRuntime::instantiate(&Rc<Self>, &ViewType, &mut Window, &mut App)
    -> anyhow::Result<ViewObject>
ShellRuntime::instantiate_view(&Rc<Self>, &ViewType, &mut Window, &mut App)
    -> anyhow::Result<Entity<ScriptView>>
ShellRuntime::instantiate_view_with_policy(&Rc<Self>, &ViewType, Rc<Policy>,
    &mut Window, &mut App) -> anyhow::Result<Entity<ScriptView>>
ShellRuntime::instantiate_for_view(&Rc<Self>, &ViewType, Entity<ScriptView>,
    &mut Window, &mut App) -> anyhow::Result<ViewObject>

ShellRuntime::build_snapshot(&Rc<Self>, &ViewObject, Option<Entity<ScriptView>>,
    Rc<Policy>, &mut Window, &mut App) -> anyhow::Result<RenderSnapshot>
ShellRuntime::render_to_spec(&Rc<Self>, &ViewObject, Option<Entity<ScriptView>>,
    &mut Window, &mut App) -> anyhow::Result<String>

ShellRuntime::dispatch_click(&Rc<Self>, CallbackId, &ClickEvent, &mut Window, &mut App)
ShellRuntime::dispatch_change(&Rc<Self>, CallbackId, bool, &mut Window, &mut App)
```

The engine module's exports define the seam. Code above it uses only those
exports. The list shows the main calls, not every entry point. A trait would
have to account for the lifetimes of `ViewType` and `ViewObject`, including
the engine's `'js` lifetime.

Description tests use `instantiate` to create an object directly. To create a
view, `instantiate_view` first constructs the JavaScript object without calling
`init`. It creates the `ScriptView` entity with its final `Policy`, then
calls `init` in a scope that includes the entity. Work started in `init`
inherits the correct runtime, policy, and weak owner. During hot reload,
`instantiate_for_view` follows the same rule but keeps the existing entity.

`load_app` takes the entry filename because plugins specify their own entry in
a manifest (§18). Only the engine needs to know the file extension it supports.
The shell limits each source module to 8 MiB before passing it to QuickJS.

#### Exactly one engine

```rust,ignore
#[cfg(not(feature = "quickjs"))]
compile_error!("enable a scripting engine: `quickjs` is the default and the only one today");
```

A build selects exactly one engine. Two implementations would compete for the
names `ShellRuntime`, `ViewType`, and `ViewObject`. Selecting none is a
compile error.

A process can run several `ShellRuntime` instances on the same UI thread. Each
has its own QuickJS VM, heap limit, globals, module cache, callbacks, retained
entities, and pending tasks. Dropping a runtime cancels only its own work. A
continuation uses a `Weak<ShellRuntime>` to resume in the VM that created it
instead of looking up a global runtime.

The three boundaries serve different purposes:

```text
Policy       permission and host-capability boundary
ShellRuntime VM, heap, modules, and lifecycle boundary
OS process   strong security and crash-isolation boundary
```

By default, each independent application has one runtime. Trusted views or
plugins can share it under separate policies. Use separate runtimes for
independent globals, memory limits, module caches, reload teardown, or
shutdown. Separate runtimes isolate VM state but don't provide a security
sandbox. All VMs and Rust bindings still share one native process. Run
untrusted code in a separate process.

#### The two sides

| Independent of the VM | Specific to the engine |
| --- | --- |
| Snapshots published by script renders and replayed by frames | Conversion of engine values to `Bridged` |
| Description arena, single-use checks, and `debug_tree` | Module system, such as ES modules with a resolver or `require` with a path list |
| Pure Rust materialization of elements | Method dispatch through a shared prototype or an `__index` metamethod and method cache |
| Call phases, generation checks, and unsafe access to borrowed contexts in `scope.rs` | Callback handles such as `Persistent<Function>` |
| Style reflection, methods with arguments, and spelling suggestions | Conversion of `ShellError` to a language exception |
| Default palette and token lookup | View definition syntax such as `class extends View` |
| Capabilities, installed grant, and path resolution | Language restrictions, intrinsics, and promise jobs (§19) |

The modules for values, errors, entities, runtime state, overlays, views, hot
reload, declarations, and assets also sit above the engine seam (§6.1).

The key constraint is when the engine calls `render`. Only `build_snapshot`
enters the view's script `render`, and a repaint alone doesn't trigger it
(§8.4). Running script on every frame would put that cost back on the frame
budget. Benchmark C checks for this regression (§20.3).

The interface isolates dependencies, but it doesn't make engines
interchangeable. The handles and runtime are concrete QuickJS types, not
associated types on a trait. A second engine would require changes to
`engine/mod.rs` and a port of the interface. No trait checks it for
completeness. At that point it would make sense to define a trait and compile a
test engine against it.

The host sets the application grant above the engine seam. An engine can read
the grant but can't decide it. This keeps a change of engine from silently
bypassing the host's security settings. Each engine must implement
`set_storage_path` and `set_development_mode`. A build fails if either is
missing.

#### Adding capability

Keep new capabilities above the engine seam unless the language prevents
it. Ask three questions in order:

1. Does the feature need to know how the engine represents a script value?
2. Can it use `Bridged`, `SpecOp`, and `ShellError` instead?
3. If the code lives in the engine, does it actually depend on the language?

With only one engine, it's easy to put shared behavior in the QuickJS module
(§25). The module includes `host.rs`, `scheduler.rs`, `sandbox.rs`,
`overlay.rs`, and `entity_api.rs`. Managing promise jobs and restricting
intrinsics belong there. But `engine/quickjs/host.rs` also handles filesystem
requests and drives the storage write queue. It uses the grants in
`capability.rs` and the store in `storage.rs`. The engine should leave that
work above the seam and only convert arguments and results.

QuickJS needs the host to drain the job queue for continuations after `await`
to run (§12.2). Other engines may work differently. That's why
`engine/quickjs/scheduler.rs` manages the queue outside the shared interface.
It also handles ownership and cancellation. That logic is independent of the
engine and belongs above the seam, but there's no shared implementation yet.

A snapshot build for a view checks for pending jobs and delegates the drain to
the foreground executor. It does nothing if the queue is empty or the runtime
has quarantined the queue. This keeps continuations of unbounded length off the
render path. Event handlers still drain jobs inline so an `await` can resume
promptly.

---

## 7. Object Model

Objects that pass between scripts and Rust fall into three classes:

| Class           | Rust side                   | Script side                                                   | Lifetime                     | Examples                             |
| --------------- | --------------------------- | ------------------------------------------------------------- | ---------------------------- | ------------------------------------ |
| **Value**       | Small `Copy`/`Clone` data   | number, string, boolean, plain object                         | Copied on transfer           | `Pixels`, `Hsla`, `ElementId`, enums |
| Description | Node ID in an arena | Object with a shared prototype and an `__id` property | One render pass | `div()`, `Button.new(...)` |
| Entity | `Entity<T>` behind a handle | Handle with methods | GPUI retains it across frames | `InputState`, `ScriptView` |

### 7.1 Values

The engine converts simple script arguments into four `Bridged` variants
defined in `value.rs`. Code above the engine seam works with `Nil`,
`Bool`, `Number`, and `Str`.

| Script input                         | Target           | Rule                          |
| ------------------------------------ | ---------------- | ----------------------------- |
| `12`                                 | `Pixels`         | `px(12.)`                     |
| `"50%"`                              | `DefiniteLength` | `relative(0.5)`               |
| `"12px"`, `"1rem"`                   | `AbsoluteLength` | Explicit unit                 |
| `"auto"`                             | `Length`         | `Length::Auto`                |
| `"#1e88e5"`, `"#1e88e5cc"`, `"#f00"` | `Hsla`           | Hex parsing, three lengths    |
| `cx.theme().colors.accent` | `Hsla` | Hex value from the active theme (§13.3) |

Both `null` and `undefined` mean that the caller omitted the argument. The
engine converts both to `Bridged::Nil`.

Errors identify valid choices instead of just reporting an invalid argument.
For example, passing a bare token name as a color produces this message:

```text
`surfacee` is not a color value; pass a color from `cx.theme().colors` or a #rgb, #rrggbb, or #rrggbbaa literal
```

The shell keeps the list of token names in one place rather than rebuilding it
at each call site.

GPUI's three length types nest. `Length` includes `DefiniteLength`, and
`DefiniteLength` includes `AbsoluteLength`. `style.rs` parses a length once
and narrows it to the type required by the method. The error can then identify
the rejected form. For example, `.p("auto")` fails because padding needs a
definite length. A corner radius needs an absolute length, so `.rounded("50%")`
fails.

The one exception for bare numbers is `line_height`. Following the usual
convention, `line_height(1.45)` means 1.45 times the font size rather than 1.45
pixels. Strings follow the ordinary length rules.

### 7.2 Descriptions

A description expires at the end of the render pass that built it. Reusing one
is an error (§8).

### 7.3 Entities

A script holds a handle rather than a reference to a Rust entity. Each runtime
keeps its own `EntityStore` in `entities.rs`. The store maps IDs to live
records. Releasing an input removes its record, and the store doesn't reissue
the handle. This prevents a stale handle from referring to a new input.

```js
const state = InputState.new({ placeholder: "Search" });
state.set_value("hello");
state.value();
state.on("submit", (event, cx) => {
  /* ... */
});
state.release();
```

Create an entity inside a live host call, usually in `init` or an event
handler. Creation during `render` or layout fails. For example, the input
constructor reports
`InputState.new(...) cannot run during render; create state in init() or in an event handler and keep it on the view`.

Using a released input handle throws `this input state has been released` at
the call site. Returning `undefined` could defer the failure until the value
reaches unrelated code. Releasing a handle drops the store's reference. If it
was the last owner, GPUI releases the entity.

The store keeps GPUI subscriptions for the lifetime of the input handle.
Scripts have no natural place to keep a `Subscription`. Dropping one would
silently stop delivery and leave little clue as to why the handler stopped
firing.

Inputs support `change`, `submit`, `focus`, and `blur`. The names describe the
action rather than the key that triggered it. For example, `submit` corresponds
to `InputEvent::PressEnter`. An unknown event name produces an error listing
all four choices.

When it creates an input, `entities.rs` installs `InputEditorStyle::default()`.
This leaves the colors unset so base can resolve them at paint time from the
active palette. Base supplies a light palette by default. Embedders can replace
it.

### 7.4 Cycles across two garbage collectors

If Rust holds a script closure and that closure captures a handle to a Rust
entity, neither side can see the full cycle.

For callbacks like `on_click` and `on_change`, `CallbackArena` groups
registrations by snapshot generation. Each `CallbackId` is a runtime-unique
`u64`. The arena stores the generation separately. Dropping the snapshot
retires its generation and releases the callbacks. A view keeps the published
snapshot and its immediate predecessor because events can still arrive for the
previous frame.

Entity subscriptions, timers, and task continuations can outlive a snapshot, so
they have owners. A timer or spawned task tied to a view holds a
`WeakEntity<ScriptView>`. If the view goes away, the callback is skipped
(§12.3).

`ShellRuntime::drop` shuts down the scheduler, clears the callback arena,
retires panel scripts, and clears the entity store before tearing down QuickJS.
Releasing a `Persistent` after its runtime aborts the process. The order of
fields in `ShellRuntime` matters because Rust drops them in declaration order.

The shell doesn't expose `gc_stats` yet. To spot a slow leak, monitor memory
use.

---

## 8. The Render Protocol

`snapshot.rs`, `spec.rs`, and `materialize.rs` implement the protocol above the
engine seam. None depends on a particular script value type.

### 8.1 The constraint: GPUI elements are consumed values

```rust,ignore
#[derive(IntoElement)]
pub struct Button { /* ... */ }

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement { /* ... */ }
}
```

`render(self, ...)` consumes the element, and `.child(impl IntoElement)` takes
its child by value. Each element can be used only once. A JavaScript object
can't be the element itself or refer to a Rust `Button` entity. `Button` is a
value, not an entity.

A view's `Render::render` must rebuild the whole element tree on each redraw.
It reuses the description until something invalidates it (§8.4).

### 8.2 Why descriptions rather than a retained tree

The shell uses builder chains rather than a retained tree or nested object
literals.

Keeping a script control tree and a matching Rust tree would require a virtual
DOM and a reconciler. GPUI would still rebuild its own elements on every
redraw.

Returning nested object literals for Rust to interpret is natural in
JavaScript, especially for authors used to React. But literals and builder
chains would express the same description in two different ways. Examples,
documentation, declarations, and generated code would need to cover both.

Object literals could reduce the number of host calls per description. The
savings matter less now that descriptions survive repaints (§8.4).
Virtualization also reduces the number of calls (§20.6).

### 8.3 The description arena

```rust,ignore
pub struct SpecArena {
    nodes: Vec<SpecNode>,
    /// Nodes already attached to a parent. Reusing one is an error.
    parented: Vec<bool>,
    /// Nodes consumed by an operation instead of a parent. For example,
    /// a state style can take style operations but can't enter the tree.
    claimed: Vec<bool>,
}

struct SpecNode {
    component: Option<Component>,
    ops: SmallVec<[SpecOp; 8]>,
    children: SmallVec<[SpecId; 4]>,
}

pub enum SpecOp {
    NullaryStyle(u16),                       // index into the reflection table
    ParamStyle(&'static str, SmallVec<[Bridged; 2]>),
    Method(&'static str, SmallVec<[Bridged; 2]>),
    Callback(&'static str, CallbackId),
    StateStyle(&'static str, SpecId),        // e.g. hover, active, or focus
}
```

The sketch shows the core fields and operations. A JavaScript element stores a
`SpecId` in its `__id` property and shares a prototype with other elements. A
style or behavior method records a `SpecOp` and returns the same object to
continue the chain.

The `Component` variants include `Div`, `HFlex`, `VFlex`, `Text`, `Button`,
`Link`, `Checkbox`, `Switch`, `Svg`, and `Input`. A `Link` takes an absolute
HTTP or HTTPS URL through `.href(url)` and asks the host to open it. An `Input`
uses its entity handle rather than a separate ID because the state identifies
it across render passes.

Runtime checks enforce Rust's single-use rule in JavaScript. Attaching a node
to a parent sets `parented`. Trying to use it again in the same pass, for
example by attaching it to a second parent, produces this error:

```text
element `Button` was already added to a parent; elements are single-use values
```

A node from an earlier pass produces a different error:

```text
this element belongs to a previous render pass; elements are single-use values
and must be rebuilt each time render runs
```

The `claimed` flag marks a node consumed by an operation rather than attached
as a child. For example, a detached state style can accept style operations
(§10.4), but trying to add it to the tree fails.

Use `debug_tree` to check the structure of a description without a GPU (§22.1).
It prints the arena as text:

```text
v_flex .size_full .items_center .gap[Number(12.0)] .bg[Str("#ffffff")]
  div .text_size[Number(12.0)] .text_color[Str("#111111")]
    text "Count: 0"
  Button "increment" :accessibility_label[Str("Increment")] .h[Number(28.0)] .bg[Str("#2563eb")] :hover(.opacity[Number(0.9)]) :on_click(fn)
    text "Increment"
```

### 8.4 The render snapshot

A GPUI repaint doesn't require a script render. A pointer crossing a button, a
blinking caret, a scrolling list, or an advancing animation can all trigger a
repaint without invalidating the view's description. Script `render` describes
the interface once in a `RenderSnapshot`. Rust replays that snapshot on
subsequent frames until it becomes invalid:

```text
      SCRIPT WORLD                     NATIVE WORLD

  script state changes
        │
        │ cx.notify()  →  script_dirty = true, GPUI notify
        ▼
  ScriptView::render ── dirty? ──no──▶ materialize(snapshot) ──▶ GPUI
        │                                        ▲
       yes                                       │
        ▼                                        │
  CallScope(Render) · script render(cx)          │
        │                                        │
        ▼                                        │
  ┌──────────────────┐                           │
  │ RenderSnapshot   │───────────────────────────┘
  │  SpecArena       │        replayed by every frame
  │  root SpecId     │        until something invalidates it
  │  callback gen    │
  └──────────────────┘
```

A dirty view builds a snapshot in this order:

```text
ScriptView::render(window, cx), snapshot dirty
        ├─ script_dirty = false, before the script runs               (see below)
        ├─ SpecArena::reset() on the runtime's scratch arena
        ├─ CallbackArena::begin() → a fresh generation, not yet callable
        ├─ CallScope::enter(phase = Render)                            §9
        ├─ call the script's render(cx)  →  root SpecId
        ├─ CallScope::exit()
        │
        ├─ on failure: CallbackArena::abort() · arena reset · keep the old
        │              snapshot · record the message · draw it over the
        │              interface that still works                      §21
        │
        ├─ on success: CallbackArena::commit()
        ├─           mem::take the arena → RenderSnapshot
        ├─           publish: previous ← current ← new
        └─ schedule pending promise jobs on the foreground executor   §12.2
        │
        ▼
materialize(snapshot) → AnyElement                            (pure Rust)
        │
        ▼
GPUI layout / paint (item renderers can run during layout, §8.5)
```

Publishing a snapshot is transactional. The shell stages the description in a
scratch arena and the callbacks in a new generation. If the script throws, the
shell discards both and keeps the previous snapshot and its handlers intact.

The view clears the dirty flag before running the script. A job queued during
the build can notify the same view. That notification must survive until the
next frame. After a failure, the shell waits for another invalidation before
trying again. Otherwise a script that always throws would run on every frame.

`error_banner` displays the error over the last good interface so the user
keeps the current scroll position and focus. If the first render failed,
there's no previous interface to preserve. Only then does the shell display the
full-screen `error_overlay`.

#### What invalidates a snapshot

Only four things invalidate a snapshot:

- Script `cx.notify()` in the `Event` or `Task` phase marks the view dirty and
  notifies GPUI. GPUI schedules and coalesces repaints. Three notifications
  before the next frame cause one rebuild.
- Hot reload calls `ScriptView::replace_object` (§21.2). It preserves the
  entity, window, and focus but invalidates the description.
- Rust hosts call `ScriptView::refresh` after changing data the script reads
  through a native module (§17.6). A Rust `cx.notify()` alone requests only a
  repaint. Use it for host-side animation and `refresh` for data changes.
  Embedders that used `notify` for both must now distinguish the two.
- A theme change invalidates the snapshot. For example,
  `bg(cx.theme().colors.surface)` records a concrete color. Replaying that
  description can't pick up a new palette. `ScriptView` compares the tokens and
  appearance returned by `theme_tokens::sync` with those used for the snapshot.

Hover, focus, active state, scrolling, cursor blink, input editing, and
animation are native. They don't invalidate the snapshot on their own.

#### Materialization

`materialize` walks the snapshot's arena depth first in Rust. It replays each
node's operations in order, visits the children, and builds an `AnyElement`. It
leaves the description intact for the next frame. The native replay can be
benchmarked and snapshot-tested without running the VM (§20.3, §22.1).

The walk also resolves text color and element identity. GPUI resolves inherited
text color at paint time, but an `svg` needs a color on its own style to paint
at all. Materialization is the last step with access to the description. Each
`materialize_node` call passes the node's `text_color` to its children if set,
or the inherited color otherwise. An `svg` copies the result into its style. A
light text color on a dark button can therefore color a nested icon without a
second declaration. The script can still override the icon's color, as
`examples/js_todolist` does for `icon("check", 11)`.

GPUI can apply `hover` to any interactive element. `active` and `focus` require
a stable identity. A plain `div` needs no identity until a style, behavior, or
explicit name requires one. By default the shell derives its `ElementId` from
its position in the description. The ID stays stable within the snapshot.
Across rebuilds it stays stable only if the script builds the same tree in the
same order. Inserting a conditional child can shift the addresses that follow
it.

Use `div().id("toolbar")` to keep the same ID when the tree changes order.
`Button`, `Link`, `Checkbox`, and `Switch` already take IDs in `new(id)`.
Supplying a second ID logs a warning.

A string child becomes a GPUI text run without a wrapping `div`. Apply styles
to the containing element. An `Input` uses an `InputBase` frame for input
semantics, focus styles, and the accessibility role. The default frame centers
a row, fills the available width, and focuses the input on a click anywhere
inside it. Scripts can override all three defaults.

The shell warns when a component can't apply a state style. For example,
`SwitchTrack` handles interaction, so a style on the `Switch` root has nowhere
to apply.

#### State styles resolve natively

During script rendering, `.hover(...)`, `.active(...)`, and `.focus(...)`
record declarations on a detached node. Materialization converts them to
`StyleRefinement` values. GPUI can then apply a style as the pointer moves
without executing script. Animation follows the same rule. The script creates a
native animation once and can receive at most a completion callback, not a
callback per frame.

#### The invariants

Changes must preserve the properties tested in §22:

1. `Render::render` on a `ScriptView` does not inherently execute script.
2. A clean snapshot may be materialized any number of times without entering
   the VM.
3. Script `render` executes only when the view has been invalidated.
4. `cx.notify()` invalidates script render state and delegates scheduling and
   coalescing of the repaint to GPUI.
5. Hover, focus, cursor blink, scrolling, and animation run natively unless
   they require an explicit script event.
6. Materialization is a pure native operation on frozen description data.
7. Render callbacks belong to the snapshot that registered them rather than a
   single frame.
8. A failed script render leaves the current snapshot intact because
   replacement is transactional.

### 8.5 Re-entrancy

Some base components call application code during GPUI layout and prepaint to
render individual items. Examples include `VirtualList` rows, `TreeEntry` in
`Tree`, `CalendarItem` in `Calendar`, table cells, and the dock renderers in
§15. These calls occur outside `ScriptView::render`.

`ScopePhase::Layout` lets a renderer read state and build elements. It
prohibits `notify`, entity creation, and spawning tasks. Mutating state during
layout could leave a frame inconsistent or invalidate the view recursively.

Every `ScriptDockSkin` chrome callback runs inside `in_layout_scope` (§15).
A dock nested in a script view already has an enclosing scope. Pushing a new
frame gives each callback a fresh render deadline and rejects a `cx` captured
during an earlier call. The new scope inherits the enclosing view because the
chrome has no view of its own.

Virtual lists also use the layout phase. The same pattern would apply to item
renderers for `Tree` and `Calendar` once bound.

### 8.6 Memoization

Repainting an unchanged view already reuses its entire description without a
script render (§8.4). A finer-grained cache would help only when part of a view
needs rebuilding. The proposed `gpui.memo` would reuse subtrees with unchanged
data. It isn't implemented. See §20.6 for the trade-offs and §20.7 for the
complementary template cache. A template reuses structure even when the values
change.

---

## 9. Context Safety: CallScope

`scope.rs` manages the unsafe access to GPUI contexts borrowed during a host
call.

### 9.1 The problem

GPUI's core contexts are borrows:

```rust,ignore
fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement
fn on_click(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut App)
```

The JavaScript garbage collector determines how long a script object lives. It
can't enforce a Rust borrow. A timer could use a `cx` saved in a module
variable long after the original stack frame disappeared. An arrow function can
capture the same `cx` implicitly.

### 9.2 The design

```rust,ignore
pub fn enter(window: &mut Window, app: &mut App, phase: ScopePhase,
             view: Option<Entity<ScriptView>>) -> (CallScopeGuard, u64);
pub fn with_context<R>(generation: u64,
             f: impl FnOnce(&mut Window, &mut App) -> R) -> Result<R, StaleContext>;
```

Every call from Rust into script pushes a frame with a fresh generation. This
includes rendering, event dispatch, timers, task resumption, and view
construction. `CallScopeGuard` pops the frame on return. For a call-bound `cx`,
each method checks its generation against the top frame. A mismatch throws:

```text
cx is no longer valid: it was captured during an earlier call and used later.
Use cx.spawn or take cx from the callback arguments instead.
```

#### Two flavors, the way GPUI has two

In Rust the borrow checker prevents `App` and `Context<T>` borrows from
outliving the call. `Context::spawn` supplies an `AsyncApp` that can live
across an `await`. Scripts use `ContextBinding` to make the same distinction at
runtime:

- `render` and event handlers receive a `Context` bound to one call generation.
  Capturing it in a closure doesn't extend its lifetime.
- `init` and the callbacks passed to `cx.spawn` and `cx.timer` receive an
  `AsyncContext`. It resolves the active frame at each use. Its binding fails
  only when no frame is available.

A frame can explicitly adopt one earlier generation. For example, a virtual
list's row renderer can use the `cx` captured from the `render` that registered
it. It accesses the current layout frame's pointers, not the original frame's.
Unrelated generations are still rejected.

Both contexts use the same operations after checking the binding. Most
operations already use the current frame. Entity creation, overlays, storage,
clipboard access, themes, and native modules use `with_current` or
`with_current_app`. Overlays moved from `cx` to the global `window` for this
reason (see `overlay.rs`). `notify` also gets its view from `current_view()`. A
later call can use `AsyncContext` because these operations work against the
live frame, whereas a call-bound context also needs a matching generation.

The safety requirements for borrowed contexts are documented in `scope.rs`. The
VM and `App` run on the main thread. Only that thread can see the stack. Guards
pop frames in last-in-first-out order. A frame's pointers are accessible only
while its guard is alive, and `HostContextBorrow` prevents overlapping mutable
borrows.

Scripts can't forge a generation. Only the Rust closures that implement the
methods hold the number. Even `Object.keys(cx)` exposes just the methods.

Three common accessors need no explicit generation:

- `with_current_app` lets value conversion look up theme tokens without passing
  a context through every conversion.
- `with_current` supplies the `Window` and `App` when a script creates an
  entity at a time the host doesn't control.
- `current_view` identifies the view to record when registering a callback so a
  later `notify` can reach it.

### 9.3 What each phase permits

| Phase    | Permits                                                               | Refuses                                       |
| -------- | --------------------------------------------------------------------- | --------------------------------------------- |
| `Render` | Reading state and the theme, building elements, registering callbacks | `notify`, creating entities, opening overlays |
| `Event`  | Changing state, creating entities, `notify`, `spawn`, and overlays     | Blocking                                      |
| `Task`   | Same as `Event`                                                       | Blocking                                      |
| `Layout` | Reading and building elements (§8.5)                                  | `notify`, creating or destroying entities     |

The shell reports the operation and phase when it refuses a call. For example:

```text
cx.notify() is not allowed during the `render` phase;
request a re-render from an event handler instead
```

```text
window.open_dialog(content, options) is not allowed during the `render` phase;
overlays may only be opened or closed while handling an event or a task
```

The interrupt handler uses the phase to choose a deadline (§19.3). Rendering
and layout have tighter budgets than event handlers. A new generation marks the
start of a new call.

---

## 10. Events and Callbacks

### 10.1 Registration and lifetime

```js
Button.new("save")
  .child("Save")
  .on_click((event, cx) => {
    this.saved = true;
    cx.notify();
  });
```

Use an arrow function so `this` still refers to the view. The handler can then
change view state directly. A common mistake is to write `function () {}`. An
ordinary function binds its own `this`. The examples and declaration comments
use arrows throughout.

`on_click` stores the function in the current generation of the
`CallbackArena`. The description holds only a `CallbackId`. The runtime assigns
each callback a unique 64-bit id and tracks its generation separately. At
materialization Rust builds a closure that holds the id and a
`Weak<ShellRuntime>`.

A callback belongs to a snapshot, not a frame. A button from snapshot #42 might
stay on screen for hundreds of repaints. Its handler must work through all of
them. Each view owns its generations, so dropping a snapshot retires only its
own callbacks, even if two views share a runtime.

An event can still arrive for a frame that GPUI has replaced. Each view keeps
the previous snapshot for one more generation to handle those events. The
runtime drops older events and logs them at `debug` level. A late event isn't a
script error.

If `render` throws, the runtime discards the open generation. None of the
handlers registered during that render can run.

### 10.2 Event objects

Events are plain objects with the same field names as the Rust structs:

```js
.on_click((event, cx) => {
  // event.click_count === 1
  // event.modifiers === { shift: false, control: false, alt: false, platform: true, function: false }
});
```

Scripts receive events only after base has normalized them. They don't see raw
platform events. For example, pressing Enter to activate a button and clicking
it invoke the same callback.

### 10.3 Controlled values

A controlled component asks for a change instead of updating its own value (see
"Controlled values" in [ARCHITECTURE.md](ARCHITECTURE.md)). The bindings follow
the same rule:

```js
Checkbox.new("agree")
  .checked(this.agreed) // The script supplies the current value.
  .on_change((checked, cx) => {
    // The control only requests a change.
    this.agreed = checked;
    cx.notify();
  });
```

The script decides whether to accept the change. If the shell kept its own
checked state, the same control in the same application would behave
differently in JavaScript and Rust.

### 10.4 State styles

Use the same style methods for hover, active, and focus styles as for the rest
of the element:

```js
function saveButton(cx) {
  return Button.new("save")
    .bg(cx.theme().colors.primary)
    .hover((style) => style.opacity(0.9))
    .active((style) => style.opacity(0.8))
    .focus((style) => style.border_color(cx.theme().colors.ring));
}
```

The function receives a detached element. The shell ignores the return value,
so you can use a chain or a block. The arena marks the node `claimed` and
records `SpecOp::StateStyle(name, node)`. During materialization, the shell
builds a `StyleRefinement` and applies it with GPUI's native `hover`, `active`,
or `focus` modifier.

The bindings don't expose the checked, selected, and disabled styles that base
resolves through `state_style::resolve_style`. Use conditions instead:

```js
function saveButton(cx, disabled, selected) {
  return Button.new("save")
    .when(disabled, (el) => el.opacity(0.4))
    .when(selected, (el) =>
      el.bg(cx.theme().colors.muted).border_color(cx.theme().colors.foreground),
    );
}
```

This gap in the bindings also leaves scripts without the precedence rules for
those states (see [Styling and Motion](STYLING-AND-MOTION.md)). You have to
implement the rules yourself with `when`.

### 10.5 Input events

`materialize::with_input_handlers` installs GPUI's `InteractiveElement`
handlers together:

- Keyboard events use `on_key_down`, `on_key_up`, and `on_modifiers_changed`.
- Pointer events use `on_mouse_down(button, …)`, `on_mouse_up`,
  `on_mouse_down_out`, and `on_scroll_wheel`.

```js
div()
  .track_focus(this.handle)
  .on_key_down((event, cx) => {
    if (event.keystroke === "cmd-s") {
      this.save();
      cx.stop_propagation();
    }
  });
```

Pressing or releasing a modifier alone produces GPUI's native
`ModifiersChangedEvent` rather than a synthetic key event:

```js
div()
  .track_focus(this.handle)
  .on_modifiers_changed((event, cx) => {
    this.primaryModifierDown = event.modifiers.control;
    this.capslockOn = event.capslock.on;
    cx.notify();
  });
```

The event has the same fields as in GPUI. The `modifiers` object contains
`shift`, `control`, `alt`, `platform`, and `function`. The `capslock` object
contains `on`. Like other key events, it travels the focus path.

The shell installs these handlers on `div`, `h_flex`, `v_flex`, `Button`,
`Link`, `Checkbox`, `Switch`, `Radio`, `Toggle`, `Tabs`, and `Tab`. Other
components build their own base types and install their own listeners. The
description records any input handlers on them, but GPUI never receives those
handlers. `warn_unhonoured_input` reports the omission, just as the shell warns
about unsupported tooltips.

Pointer events follow the hitbox rather than the focus path. For example, `Tab`
receives pointer presses but no key events even with both sets of handlers
installed. The limitation is in `Tab` itself. It accepts no script focus
handle.

To add input support to a component, call `with_input_handlers` once. It
installs both keyboard and pointer handlers.

`event.keystroke` gives the whole chord. GPUI's `Keystroke::unparse` uses the
platform spelling for the platform modifier (`cmd-`, `super-`, or `win-`). That
helps people read a keymap, but the same script has to compare strings on all
three platforms.

The QuickJS binding's `script_keystroke` always uses `cmd-`. `Keystroke::parse`
accepts it everywhere, so a binding for `cmd-s` matches
`event.keystroke === "cmd-s"` on every platform. Use `key` and `modifiers` to
read the chord in parts.

By default GPUI delivers an input event to every handler on its path. If a
parent and child both handle the event, both run. `cx.stop_propagation()` and
`cx.propagate()` work like the corresponding `App` methods for both keyboard
and pointer events.

### 10.6 Actions and key bindings

GPUI actions are Rust types, usually generated at compile time by `actions!`.
Scripts can't define Rust types. All script actions use
`crate::action::ShellAction` and carry a script-defined id.

Use `cx.bind_keys` to install `KeyBinding`s, `key_context(...)` to specify
where they apply, and `on_action(id, handler)` to handle an action. Call
`window.dispatch_action(id)` to send an action without a keystroke. The example
uses a focus handle from `cx.focus_handle()`.

```js
init(_props, cx) {
  cx.bind_keys([{ keystroke: "cmd-s", action: "save", context: "Editor" }]);
}

render(_cx) {
  return div()
    .key_context("Editor")
    .track_focus(this.handle)
    .on_action("save", (event, cx) => this.save(cx));
}
```

GPUI matches action listeners by `TypeId`. During bubbling it stops by default
at the first match, so the innermost element claiming an action handles it
once. That works when each action has its own type. If two `on_action` calls on
one element installed separate listeners for `ShellAction`, the first would
intercept even the actions meant for the second.

Instead, `materialize` installs one listener per element for all its script
actions. The listener looks up the handler by id. If none matches, it calls
`cx.propagate()` to let an outer element handle the action.

GPUI also compares actions when it looks up the chord bound to an action.
`ShellAction::partial_eq` compares ids. Comparing types would make every script
action equal.

`Action::name()` returns `&'static str`. All script actions share a name for
display and for the keymap's JSON representation. Dispatch needs only the type
and the id.

There's no contribution registry yet (§18.4). A running script installs its
bindings in `init` rather than declaring them in a manifest.

### 10.7 Entity subscriptions

```js
const state = InputState.new({ placeholder: "What needs doing?" });
state.on("submit", (event, cx) => this.add(cx));
```

The entity store owns the subscription and keeps the callback alive (§7.3). If
you misspell an event name, the error lists all the names in `InputEventName`.

---

## 11. State

### 11.1 Three layers

| Layer            | Where it lives                             | Suited to                                  | After a change                |
| ---------------- | ------------------------------------------ | ------------------------------------------ | ----------------------------- |
| View-local       | Fields on the view instance (`this.count`) | Expansion, filters, drafts                 | `cx.notify()`                 |
| Host entity      | `Entity<T>` behind a handle (`InputState`) | Text, calendar state, and dock layout       | The entity notifies itself    |
| Application-wide | `localStorage` (§17.3) or module scope     | Settings, caches                           | Subscribers notify explicitly |

### 11.2 There is no automatic dependency tracking

Change state, then call `cx.notify()`. Unlike many front-end frameworks, the
shell has no signals, observables, `useState`, or dependency arrays.

The main reason is consistency. GPUI requires explicit notification. Having to
remember two sets of rules in one application makes mistakes more likely.

Automatic tracking would also put a `Proxy` around every view instance and add
work to every render. Section 13.2 gives the measured cost of a single
diagnostic `Proxy`. And if you forget to call `notify`, the interface stops
updating. That's easier to diagnose than too many updates.

### 11.3 View definition

```js
import { View } from "sitka-gpui";
import { v_flex } from "gpui-base";

export default class Counter extends View {
  init(props = {}) {
    // Runs once in the Event phase when the view is created.
    this.count = props.start ?? 0;
  }

  render(cx) {
    // Return one root element in the Render phase.
    return v_flex().gap(12).child(`${this.count}`);
  }
}
```

Define `init` instead of a constructor. A subclass constructor must call
`super(props)` before it can use `this`. Forgetting that call raises an
exception.

When the host creates a view, it waits until the `ScriptView` entity exists
before calling `init(props, cx)` (§12.3). The root view needs no props. If you
call `new Class(props)` directly, the `View` constructor calls `init` itself.
Both paths supply an `AsyncContext`.

For a dialog or sheet, pass a function that builds the content. The shell wraps
it in a view and calls it from `render` (§16).

---

## 12. Asynchrony

### 12.1 Executors

GPUI's foreground executor runs scripts on the UI thread and can access `App`.
The background executor runs `Send` computations and I/O on a thread pool. The
shell uses these executors rather than depending directly on Tokio.

### 12.2 Promises, `await`, and the job queue

Scripts use ordinary JavaScript promises and `await`. The scheduler in
`engine/quickjs/scheduler.rs` supplies a clock, tracks who owns pending work,
and runs jobs from the QuickJS queue.

```js
cx.spawn(async (cx) => {
  await cx.sleep(200);
  // The AsyncContext passed to this callback is still valid after await.
  this.ready = true;
  cx.notify();
});
```

Code after an `await` runs only when the host drains the QuickJS job queue. The
shell drains it after dispatching clicks, changes, and input events and after
the scheduler resumes script code. A view that builds a snapshot schedules a
drain on the foreground executor instead of running continuations during
rendering.

Two rules govern when a drain can run:

- Leave `Context::with` first. It holds the same runtime lock that
  `execute_pending_job` needs.
- Keep a host scope open so resumed code can use `cx`. A deferred drain runs in
  a fresh `ScopePhase::Task` scope rather than under `Render`.

If a job throws, the scheduler reports the error and continues. An ordinary
drain runs at most 100,000 jobs. If a continuation keeps queuing more work, the
scheduler logs an error and leaves the remaining jobs for the next entry point.
This keeps the frame loop running.

Constructing a nested view changes the owner, so the shell must finish the
current jobs first. It can't just wait for an empty queue because even an
interrupted job can leave another job pending. A transactional drain runs at
most 10,000 jobs. If work remains, the shell quarantines the runtime because
QuickJS can't selectively remove pending jobs.

Don't capture the `cx` from `render` or an event handler for use after `await`.
It's still in lexical scope, but its call generation can expire (§9.2). The
`AsyncContext` passed to `init`, `cx.spawn`, and `cx.timer` callbacks stays
usable across `await`.

Neither a bare constructor nor module-level code receives a context or can
request one. At module scope GPUI has no view to own the work. Module
evaluation has to finish synchronously, so don't use top-level `await`. Start
asynchronous work in `init` with `cx.spawn`.

An unhandled promise rejection can otherwise go unnoticed. `cx.spawn` adopts
the returned promise and installs handlers that log rejections with
`tracing::error!` and the script's stack. It also reports synchronous
exceptions.

### 12.3 Ownership and cancellation

```js
const task = cx.timer.every(1000, (cx) => {
  /* ... */
});
task.cancel();
task.is_done();
```

By default the current view owns the task. The task holds a
`WeakEntity<ScriptView>`. If the panel closes and the view goes away, the
scheduler skips the callback. Otherwise a callback could silently change state
on an object that nobody will render again.

Work started in `init` has the same owner. The runtime constructs the
JavaScript object, creates its `ScriptView`, and enters a scope with that
entity and its policy before calling `init`. Calling `init` from the base
constructor would be too early. A continuation could keep the policy but have
no view to invalidate and no owner to cancel the work.

Set `opts.owner` to `null` for work that must outlive every view. Passing any
view other than the current one throws a `TypeError`. The engine can't look up
an entity for another script instance. Silently using the wrong owner could
leave work running after its panel closed.

Cancellation can't interrupt an existing JavaScript promise chain. What happens
depends on the task:

- A cancelled timer won't fire again.
- A cancelled `sleep` leaves its promise pending forever.
- The runtime stops adopting the result of a cancelled `spawn`. The chain can
  still run until the next host operation checks ownership and cancellation.
- Host operations can register a hook to stop the underlying work. For example,
  `process.run` kills and reaps its child when the task is cancelled or the
  owner or runtime goes away.

A cancelled task reports itself done immediately. The scheduler removes
finished and cancelled tasks from the registry so elapsed timers don't
accumulate. Each runtime allows up to 1,024 outstanding host tasks. Further
calls fail until a slot is free.

### 12.4 No background script

Only the host can dispatch Rust work to the background executor. The arguments
and results must be plain data that can cross threads. Scripts have no `Worker`
API.

### 12.5 Timers

Use `cx.timer.after(ms, fn, opts?)` for a single callback or
`cx.timer.every(ms, fn, opts?)` for a repeating timer. Both follow the
ownership rules in §12.3. Each time the callback returns, `every` starts a new
wait. A slow callback delays the next tick instead of letting ticks pile up.
For an async callback the wait starts when the function returns its promise,
not when the promise settles.

Hosts supply `setTimeout` and `setInterval`. They aren't part of JavaScript
itself. A global interval has no owner and could keep running after its panel
closed. In the shell, both names are stubs that throw an error explaining what
to use instead (§19.1).

---

## 13. Styling and Theme

Scripts control presentation. The shell implements styles and semantic tokens
in `style.rs` and `theme_tokens.rs` independently of the engine.

### 13.1 No-argument styles: reflected, zero maintenance

The shell builds the same lookup table as `crates/component/src/inspector.rs`:

```rust,ignore
let table: Vec<_> = [
    gpui_base::styled_ext_reflection_methods::<StyleRefinement>(),
    gpui::styled_reflection::methods::<StyleRefinement>(),
]
.into_iter()
.flatten()
.collect();
```

The table maps names to methods at runtime. It uses reflection in `gpui-base`
and `gpui` without depending on `gpui-component`. An earlier count found 3,148
no-argument style methods, including `flex`, `flex_col`, `items_center`,
`gap_2`, `rounded_md`, `text_sm`, and `size_full`. Adding a reflected method to
GPUI makes it available to scripts automatically. The arena records a two-byte
`u16` index instead of a method name.

Reflection has three limits:

- `FunctionReflection::invoke` takes only a receiver. It covers
  `fn(self) -> Self`. Methods with arguments need separate bindings (§13.2).
- Both crates guard reflection with
  `#[cfg(any(feature = "inspector", debug_assertions))]`. The shell always
  enables `gpui-base/inspector`. A test in `style.rs` checks for more than 100
  reflected methods. Only a release build catches a missing feature because
  debug builds already enable reflection.
- The reflection pass misses trait methods generated by macros, including the
  nine font weights from `font_thin` through `font_black` in `gpui-base`. The
  shell appends them to the reflected table by hand and uses the same `u16`
  indices.

At startup, the QuickJS prelude installs one small function per name on the
element prototype. All the no-argument methods call the same Rust function:

```js
const defineNullaryStyle = (name, index) => {
  methods[name] = function () {
    __applyNullaryStyle(this.__id, index);
    return this;
  };
};

for (let i = 0; i < __nullaryStyles.length; i += 1) {
  defineNullaryStyle(__nullaryStyles[i], __nullaryStyleIndexes[i]);
}
```

Registering thousands of Rust closures instead of JavaScript closures would
take more memory and require a separate call across the language boundary for
each method.

### 13.2 Styles that take arguments

The 59 methods bound by hand in `style.rs` use the same syntax as the reflected
methods:

```js
function panel(cx) {
  return v_flex()
    .size_full()
    .items_center() // reflected
    .bg(cx.theme().colors.surface)
    .p(12)
    .rounded(8)
    .gap(8); // hand-bound
}
```

The table covers 9 size methods, 7 padding, 7 margin, 5 position, 6 flex, 8
paint, 8 border, and 9 radius. The prelude passes an index and a value to
`__applyParamStyle`. For example, `font_weight` takes a number from 100 to 900.

Five methods have no binding:

- `shadow` takes a `Vec<BoxShadow>`. A full shadow API belongs with animation
  and tokens rather than in a list of positional arguments. Scripts can use the
  reflected `shadow_*` presets.
- `cursor`, `text_align`, and `text_overflow` take GPUI enums. Mapping names to
  those variants would duplicate existing no-argument methods such as
  `cursor_pointer` and `text_center`.
- `scrollbar_width` would require a setting for native scrollbar width that the
  shell doesn't expose.

Overflow is element behavior, not a `StyleRefinement` entry. Use
`.overflow_scroll()`, `.overflow_x_scroll()`, or `.overflow_y_scroll()` to wrap
a bounded element in GPUI's retained native scroll container. The shell assigns
an identity if needed. Set `.id(...)` explicitly to keep the scroll offset with
the same viewport when its surroundings change.

#### The cost of a good diagnostic

One reason to use methods rather than a string of class names is to catch typos
at the call site. But a method missing from the prototype never reaches Rust.
QuickJS reports `TypeError: not a function` without naming the property.

A `Proxy` can intercept the failed lookup. In the M0 benchmark, using one for
all lookups increased description time for 443 nodes from 1.09 ms to 1.42 ms,
about 30%.

The shell normally uses a plain prototype. If a render fails with "not a
function", the shell resets the arena, rolls back the callbacks, and tries once
more with a `Proxy` to get a better error message. Its `get` trap returns a
function that throws with a suggested correction. The shell turns diagnostics
off after the retry. Only failed renders pay for the extra pass.

The retry depends on `error.to_string().contains("not a function")`. If QuickJS
changes the wording, scripts will get the bare `TypeError` without a
suggestion.

The shell compares the misspelling with every style name using Levenshtein
distance. To avoid misleading suggestions, it allows at most two edits or a
third of the identifier length, whichever is greater. For example:

```text
unknown element method `items_centre` (did you mean `items_center`?)
```

Two checks work independently of the engine. An editor can catch the same typo
before the script runs with `sitka-gpui.d.ts` and `// @ts-check` (§14.4). At
runtime the dispatcher throws on any unknown name that reaches `__apply`.

### 13.3 Semantic tokens and the default palette

`gpui_base::Theme` defaults to a light palette. `ColorTokens`, `RadiusTokens`,
and `SpacingTokens` all have usable defaults. The embedding application
supplies the active theme. The standalone `gpui-shell` binary embeds
`shell/crates/shell/src/default-tokens.json` so it can run on its own. The
shell library defines neither a palette registry nor a JSON file format.

As in [Architecture](ARCHITECTURE.md), the theme exposes semantic roles rather
than component-specific fields. It has 18 color tokens, seven spacing steps,
and six radius steps. The colors include `background`, `foreground`, `border`,
`input`, `ring`, `selection`, and six pairs. Each pair has a role (`surface`,
`primary`, `secondary`, `muted`, `accent`, or `destructive`) and a matching
`*_foreground`. A test compares the three name lists with the serialized fields
of the corresponding base types. Adding a field without its name fails the
test.

The shell caches tokens in thread-local storage. A script recording a style has
a call scope and can reach `App`, but materialization also needs colors outside
that scope. Caching keeps those colors available and saves repeated lookups
between theme changes.

Read tokens during the current call. For example, in `render(cx)` use
`el.bg(cx.theme().colors.surface)`, `cx.theme().spacing.md`, or
`cx.theme().radius.lg`. Keep the full path at each use instead of destructuring
or aliasing the snapshot. That makes API changes easier to apply mechanically.

Color arguments accept values from `cx.theme().colors` or hex literals (`#rgb`,
`#rrggbb`, or `#rrggbbaa`). Literals can be handy in one-off tools, but they
don't follow theme changes. Passing a bare token name throws an error rather
than silently painting a transparent color.

`cx.theme()` returns each color both directly and under `colors`, along with
`spacing`, `radius`, `typography`, `appearance`, and `is_dark`. The prelude
freezes the snapshot and its `colors`, `spacing`, and `radius` objects. It
reuses the snapshot while the serialized theme stays the same. After a change
the next read returns a new snapshot.

Import `set_theme` from `"gpui-base"` and call
`set_theme({ appearance, tokens })` from an event handler or task. It needs a
live host call and rejects changes during render or layout. Supply complete
`colors`, `spacing`, and `radius` groups. Typography overrides are optional and
keep any settings you omit. The function validates the values, replaces the
active theme, and refreshes the windows. It returns no value.

Applications manage named themes themselves. They can keep the objects in
JavaScript or load and parse a JSON file.

### 13.4 The preset module

There's no `gpui/preset` module. The to-do application defines its own
`button`, `iconButton`, `checkbox`, `field`, `label`, `muted`, `surface`, and
`emptyState` helpers in `examples/js_todolist/ui.js`. A preset shipped with the
shell would follow three rules:

1. Ship the script source so an application can replace or fork it in full.
2. Keep visual decisions out of Rust (§5.6). Otherwise the shell adds a third
   visual system on top of base.
3. Don't reproduce `gpui-component` or promise visual parity with it.

Keep presets small. Engines can share Rust code above the seam, but each needs
its own version of any bundled script.

### 13.5 Animation

Every element can declare an animation target. Set the target with an ordinary
style method, then choose a native animation policy:

```js
div()
  .id("sidebar")
  .w(this.expanded ? 320 : 64)
  .transition("width", { duration: 180, easing: "ease-out" });
```

`transition` and `spring` support `opacity`, `width`, `height`, `left`, and
`top`. Length targets must be in pixels. The snapshot stores only the target
and policy. The `gpui-base` motion module retains state by key, samples values,
handles interruptions and reduced motion, and requests animation frames.

Changing the target calls JavaScript once. Rust renders every intermediate
frame. For a runnable example, open the standalone Motion section of the Shell
story.

---

## 14. Bindings and Generated Declarations

### 14.1 The surface, measured

The shell binds a subset of `gpui-base` along with GPUI's own elements. For
example:

- Use `div`, `h_flex`, and `v_flex` for layout. Pass text as a string child.
  Use `svg` or `image` for graphics.
- Controls include `Button`, `Link`, `Checkbox`, `Switch`, `Input`, and
  `Textarea`. `InputState` and `TextareaState` retain the editor state.
- Scripts can also build tables, lazy lists, virtual lists, and docks.

Elements share methods for composition (`child`, `children`, and `when`),
events (`on_click` and `on_change`), and behavior. The latter include
`disabled`, `selected`, `checked`, `accessibility_label`, `href`, and `id`.
Section 13 covers the style methods and motion policies. See §10.4 for hover,
active, and focus styles.

The smaller API in base makes wider coverage practical (§4.2). The generated
declarations list the available bindings (§14.4).

### 14.2 What will and will not be bound

Base's semantic elements, compound behavior roots, and stateful systems are all
in scope. They include Checkbox, Radio, Switch, Toggle, Link, Input, Textarea,
Select, Combobox, Tabs, Dialog, Sheet, Popover, Tooltip, Scrollbar, Tree,
Table, VirtualList, Dock, and the other [module
families](ARCHITECTURE.md#module-families).

Two examples show when to leave the element out:

- Call `month_days()` on a `CalendarState` instance to get the month grid.
  Binding the `Calendar` element itself would call a script renderer for each
  cell during layout, up to 42 calls per month per frame. A virtual list can
  batch its rows in one call (§8.5).
- Scripts already have `window.open_dialog`. Binding the backdrop, popup,
  title, and description of `AlertDialog` would mostly add names for `div`
  elements with fixed ids.

The shell won't bind the LSP, folding, diagnostics, or highlighting interfaces
of `input::Editor`. They rely on Rust traits and generics such as
`InputHighlighter`, `CompletionProvider`, and `HighlightStyleResolver`. Mapping
them to another language would cost time and lose functionality. Keep that work
in Rust (§3). An editor binding should expose only a narrow interface for the
text, language, and read-only flag.

### 14.3 The binding table, for registered components only

A common binding table could describe methods as data for a macro to expand.
The built-in `gpui-base` components don't use one yet. The QuickJS engine lists
behavior names in `install_globals` and matches methods by name in `apply`.

Registered components use descriptors (§14.7). Each `MethodDescriptor` supplies
the runtime validation rules, the TypeScript signature, and the documentation.
The style bindings also use tables for both dispatch and declarations, though
only the no-argument methods support reflection (§13).

### 14.4 `sitka-gpui.d.ts`

Run `gpui-shell types <directory>` to write `sitka-gpui.d.ts` next to an
application. `typings.rs` generates the declarations without timestamps or
dependencies on reflection order. After a runtime upgrade, you can compare the
files to see what changed.

Applications stay in plain JavaScript. The declarations need no compile step.
Editors can check a script with `// @ts-check`, and code generation tools can
use the same file as an API reference.

The file groups declarations by module. `"sitka-gpui"` exports the element and
component factory types that `"gpui-base"` uses. `"gpui"` re-exports
`"sitka-gpui"` for compatibility. Shared signatures in `"sitka-gpui"` use inline
imports such as `import("gpui-base").Theme` for `cx.theme()`. The file also
covers `"gpui-shell"`, `"gpui-fps"`, `"gpui-component"`, the Standard Runtime,
and registered host modules.

The generator uses the same tables as the runtime:

- `style::known_names()` lists the methods the prelude installs.
- `argument_of` tries sample values with `style::apply_param` to distinguish
  `Length`, `DefiniteLength`, `AbsoluteLength`, colors, and numbers. For
  example, `.p("auto")` and `.rounded("50%")` fail both type checking and
  runtime validation. The generator handles `font_family` and `font_weight`
  explicitly as a string and a number. An unrecognized argument type becomes
  `never`, so a missing probe causes a type error at the call site.
- `theme_tokens::color_token_names()` supplies the `ColorToken` union. The
  `Color` type requires a string beginning with `#`. The runtime checks the hex
  digits and length.
- The phase union comes from `ScopePhase`.

The declarations can't check everything:

- A call to the filesystem, storage, clipboard, or process API can type-check
  even if the host denies access at runtime.
- TypeScript can't enforce element or `cx` lifetimes. Reusing a consumed
  element type-checks but throws at runtime. A retained entity can also outlive
  the validity of its handle.
- Built-in elements share a prototype. For example, `.checked(true)`
  type-checks on a `div` but has no effect. Registered components can restrict
  common methods through their descriptors.

### 14.5 Drift

The shell doesn't automatically compare its bindings with the public API of
`crates/base`. Comparing rustdoc JSON with a complete binding table would
require the table in §14.3.

Within the shell, tests in `typings.rs` compare the declared values with the
runtime exports of `"sitka-gpui"`, `"gpui-base"`, `"gpui-shell"`, and
`"gpui-fps"`. They also check that:

- Declared style methods match the runtime table and don't collide with element
  methods.
- Every style method with an argument has a known argument type.
- The `ColorToken` union includes every color token.
- Internal names such as `__id`, `__apply`, and `__gpui` stay out of the
  declarations.

### 14.6 A `gpui-component` module

A host can add `gpui-component` controls alongside the base bindings. Both use
the same render protocol, call scopes, event model, and arena.

```js
import { div } from "sitka-gpui";
import { v_flex } from "gpui-base"; // The script supplies the styles.
import { Button } from "gpui-component"; // The button comes styled.
```

Both modules export `Button`. Some methods share names but differ in behavior.
The import identifies the implementation, and aliases let one file use both. To
migrate between them, change the imports and the functions that build the
interface. The application logic and state can stay the same.

### 14.7 The component registry

The adapter in `shell/crates/component-shell` depends on both the runtime and
`gpui-component`. The runtime in `shell/crates/shell` depends on neither the
adapter nor the component library. Linking `gpui-shell` alone gives the host an
empty registry by default, with no component module to import at runtime.

`gpui_shell::init` initializes base and the style table.
`gpui_component_shell::init` initializes the component library first, then the
shell. Call `gpui_component_shell::components()` to build the catalog or
`gpui_component_shell::new_isolated_runtime()` to create a runtime with that
catalog.

To build a registry:

1. Call `ComponentRegistry::new(api_version, module_specifier)`. The adapter
   chooses the import name. The shipped adapter uses `DEFAULT_COMPONENT_MODULE`
   (`"gpui-component"`). The registry rejects names reserved for the runtime's
   own modules to avoid collisions.
2. Use `register` to add components and `register_state` to add retained state.
3. Call `freeze` to consume the registry. The resulting
   `FrozenComponentRegistry` is cheap to clone and share across runtimes. Its
   type prevents further registration.

`ComponentDescriptor::new` takes a name and a materializer. Add constructors,
methods, and documentation with `with_constructors`, `with_methods`, and
`with_documentation`. Private fields let the runtime add new `with_` methods
without breaking existing adapters. The registry rejects undocumented methods
rather than putting placeholder text in `sitka-gpui.d.ts`.

An `ArgumentDescriptor` pairs a name with an `ArgumentSchema`. Schemas cover
strings, numbers, booleans, elements, entities of a named kind, callbacks with
a TypeScript signature, literal enums, arrays, and optional arguments. The
engine validates calls against the same schema that `typings.rs` uses to
generate the declarations.

The descriptor's recorder decodes the validated arguments once into an
adapter-owned `ComponentPayload` and stores it on the node. During
materialization the adapter downcasts that payload instead of matching method
names on every frame.

`MaterializeRequest` gives the adapter the constructor payload, recorded
methods, style, children, named slots, and common behavior (`disabled`,
`selected`, and `on_click`). When the request drops, the shell warns about
unused styles, children, or slots. An unread slot means an element the script
supplied won't appear.

Choose one way to take the children:

- `take_children` returns materialized `AnyElement` values for ordinary
  containers.
- `take_typed_children` returns opaque tokens for builders that need concrete
  child types. The adapter identifies each component and materializes it
  itself.

Mixing the two calls returns an error rather than an empty list.

For each slot, choose between an element and a factory. `take_slot` builds the
element immediately. It returns `Ok(None)` for an absent slot and an error if
the element can't be built. `take_slot_factory` returns a
`ComponentElementFactory` that can build the element more than once. Use it for
deferred callbacks such as tooltips and popover content. The shell creates a
factory only on request. It leases the snapshot so a later build still has a
valid arena.

A factory registered with `register_state` runs on the application thread. It
returns an adapter-owned value such as a native `Entity` or input state. The
application generation that created the value owns it and releases it when the
generation ends.

The script gets an opaque, frozen object. A private `WeakMap` in the generated
module maps the object back to its handle. The module supplies a proof with the
handle to distinguish it from an object a script could construct. The proof
uses the OS-seeded keys of `RandomState`. A process id, clock, or counter would
be predictable and could let a script pass off a handle to another
application's state as its own.

Some effects outlive a render, including changes to the application menu bar or
window title. Use `MaterializeRequest::app_effects` and
`replace(key, revision, …)` to install an effect. The installer returns a
cleanup function. The shell reinstalls the effect only when the revision
changes. Hash the content the effect displays to get the revision. Rust doesn't
guarantee a stable `Debug` format.

Keys belong to an application generation. A reload can't replace an
installation from a previous generation, so cleanup runs when the generation
retires. Waiting for the window to close would accumulate one installation per
reload. For an effect that lasts only one event,
`ComponentWindowEffects::run_once(key, …)` runs at most once per key during
that event.

To see what's available, check
`shell/crates/component-shell/component-inventory.json`. It covers every public
`crates/component` module and Story. Entries list registered descriptors,
exports, and companion parts or explain why there's no binding. Tests compare
the inventory with the public exports and the frozen catalog.

---

## 15. Dock and Panels

`dock.rs` lets a script supply panels that the host didn't compile into its
binary. Base stores the layout as data. Its `PanelRegistry` rebuilds each panel
by name from the saved layout, including any `serde_json::Value` saved with
that panel. The bindings in `engine/quickjs/dock_api.rs` let scripts use the
same mechanism.

`ScriptPanel` implements `gpui_base::dock::Panel` with a `ScriptView` for the
body. It handles behavior only. The skin draws the title, toolbar, and menus
using elements from the script.

On save, `dump` writes the result of `serialize()` to `PanelInfo::panel`. Use
`register_panel` to give the registry a builder. On restore it calls
`PanelScript::build`, then `deserialize` if the saved payload isn't null. The
`PanelScript` trait also has hooks for `set_active`, `set_zoomed`, and
`release`. The engine uses `release` to free only the handles its own `build`
created.

`ScriptDockSkin` implements both renderer traits and delegates to `DockChrome`.
All its methods default to base's behavior without chrome. Even with no custom
drawing, the dock supports docking, dragging, resizing, and persistence.

Base handles drag sources, drop-target hit testing, keyboard actions, and
focus. The skin receives the results through `TabGroupContext` and
`DockContext` rather than raw drag events, pointer positions, or hit tests.

Scripts use `DockArea` for retained state, `dock_area(area)` to describe where
to mount it, and `dock_content()` to place the dock's content inside the
chrome.

### 15.1 Why the area is retained rather than described

Users can drag or resize a panel, close a tab, or collapse a dock without
triggering a script render. Rebuilding from the last script description would
undo their changes. The entity store retains the area just as it retains an
input's text.

### 15.2 Commands, not callbacks

The shell calls a chrome handler when the callback or the resolved native state
changes. On other frames Rust replays the cached description. Event handlers
registered during layout would have no reliable lifetime and could accumulate
after repeated changes. `ScopePhase::Layout` rejects them just as it does for
virtual-list rows.

Instead, a chrome element carries a `DockCommand`. The seven commands cover tab
selection, panel closing, group zoom, tab dragging, tab dropping, dock
toggling, and dock resizing. Each command identifies a container and an
operation without holding any script value.

When the event arrives, the shell looks up the container in `DockContexts`.
Each frame, `materialize` clears the table before the skin records the contexts
it receives from base. The contexts are cheap to clone because they share their
handlers through `Rc`.

Commands work only on the stateful `div` path (`div`, `h_flex`, and `v_flex`).
They need `on_click`, `on_drag`, and `on_drop`. A `Button` builds its own
interior and doesn't expose all three.

### 15.3 The chrome slots

`DockArea` keeps the skin installed at creation, but a new snapshot can supply
new handlers. Each time `materialize` replays `dock_area(...)`, it writes the
current callback ids into `DockChromeSlots`. The four slots are `tab_bar`,
`empty_group`, `drop_indicator`, and `dock`.

The skin reads the slots when base asks for chrome. Materialization updates
them every frame before that can happen, even if nothing changed. An id is
valid only while its snapshot lives.

`ScriptChrome` caches each native container's `SpecArena`, root, callback id,
and resolved JSON payload. If the callback and payload match, Rust replays the
description without entering QuickJS. Otherwise the new description replaces
the old one. Each retained dock has a bounded cache. It stores descriptions
rather than `AnyElement` values because `dock_content()` has to use the current
frame's native content.

Only the `dock` hook receives an element. An `AnyElement` can't cross into
script, so the engine holds it in a `ContentSlot` for the duration of the call.
Place `dock_content()` once to take it. If the script draws chrome but omits
the content, the shell logs a warning and draws the content after the chrome.

### 15.4 Every edit is deferred

The shell queues every panel edit (`add_panel`, `remove_panel`, and `load`).
Other dock operations such as `toggle_dock` can run immediately.

`add_panel` takes a token from `cx.new(Class)`. The view behind it might not
exist yet. Loading a layout can also construct views through the registry. Both
calls run while QuickJS holds the runtime lock, so neither can construct those
views directly.

The shell queues all three edits as `PendingNestedOperation::EditDock` and
applies them in order after releasing the lock, just as it does for `cx.new`.
Removal only needs to wait to preserve that order.

In the same turn, `panels()` and `dump()` still show the layout before the
queued edits. Read the updated layout in `on("layout_changed", …)`.

### 15.5 Re-entering the VM for `serialize()`

`Panel::dump` takes only `&App`. Without a mutable window,
`PanelScript::serialize` can't open a call scope. A script's `serialize()` must
return a plain value without calling back into the host.

When a script calls `dock.dump()`, QuickJS already holds the runtime lock.
Entering `Context::with` again to run `serialize()` would panic on a re-entrant
borrow.

`ShellRuntime::with_js_nested` reuses the borrow instead. `with_js` records the
active context in a runtime field, then restores the previous value before
returning. A thread-local could let two runtimes on the same thread use each
other's contexts. As with the pointers in `crate::scope`, the borrow lasts only
while the enclosing call is on the stack.

### 15.6 Two constraints that were known in advance

`Panel::panel_name` returns `&'static str`, but the shell learns a script's
panel name only when the application loads. A process-wide table interns each
distinct name once and keeps it even after unload. A saved layout can still
refer to it. Calling `panel_name("mail", "inbox")` twice returns the same
pointer.

The number of names is bounded by the number of applications loaded times the
number of panels in each. Expect hundreds of names at tens of bytes each.

Names have the form `shell:<application>/<panel>`. The `shell:` prefix lets a
host switch engines without invalidating saved layouts. The application id
comes from `Policy::application()`, so persistence uses the same identity as
permission checks. A single-application host sets it with `set_bundle_id`. A
plugin uses its manifest id.

### 15.7 The property that makes it worth building

If the registry has no builder for a name, `DockArea` substitutes an invisible
placeholder. Its `dump` returns the original `PanelState`. The next save
preserves the panel's name, payload, and position. A user can uninstall an
application and get the panels back in the same places after reinstalling it.

If a registered panel throws during construction, `dock.rs` substitutes a
`RetainedPanel` with the same behavior. The panel's contents are unavailable
for the session, but its saved state and position survive.

`register_panel` stores the builder in an `App` global that can outlive the
runtime. The class is a `Persistent` QuickJS value and must be released before
its context goes away. `ShellRuntime::drop` calls `ScriptPanelClass::retire` to
drop the class but leave the registration in place. Attempts to rebuild the
panel then get the same placeholder.

---

## 16. ShellRoot: the Window and its Overlays

### 16.1 Base ships the parts, not the host

`gpui-base` provides `Root`. `gpui-component` registers its `WindowState` as a
root plugin. The base crate also supplies the individual overlays and the
behavior they need:

- `Dialog` and `Sheet` each build a host the size of the viewport.
- `ToastManager` and `ToastStackState` manage the layout and lifetime of a stack
  of toasts.
- `FocusTrapElement` keeps focus inside an overlay.
- `Popup` and `Positioner` place popups and handle collisions.

`ShellRoot` decides how to stack and dismiss overlays when several are open at
once. `root.rs` implements those rules and the basic overlay styles. The
standalone shell mounts `ShellRoot` as the window's root view. The
`gpui-component` catalog wraps it in `Root` (§27). The shell's overlay bindings
call `ShellRoot::update`. That lookup expects `ShellRoot` at the window root.

The root paints these layers from back to front:

1. The script's content.
2. At most one sheet along an edge of the viewport.
3. Dialogs in the order they opened. Each dialog draws at deferred priority
   `10 + index`, so later dialogs appear on top regardless of the order in which
   the elements were built.
4. Toasts at `POPUP_PRIORITY + 1`.

A sheet is part of the window. A dialog opened from a sheet must be visible
above it, and opening a sheet under an existing dialog must leave that dialog
visible. Only the topmost dialog draws a backdrop. Even with three dialogs open,
the window dims just once. The backdrop separates the active dialog from the
inactive ones behind it.

Each dismissal closes one layer. Only the topmost dialog handles Escape, so
repeated presses close one dialog at a time. Escape cannot reach the sheet while
a dialog is open. Setting `escape_dismissable: false` removes the key binding
but keeps the cancel action, so a close button inside the dialog still works.
The script can require an answer without trapping the user. Pressing the
backdrop closes the topmost dialog only if `backdrop_dismissable` is enabled.

Enter does nothing at the root. `ShellRoot` disables the base dialog host's
default behavior of confirming and closing the dialog on Enter. The dialog's
primary button handles confirmation.

The root records focus when each dialog opens and restores it on close. Closing
the second dialog returns focus to the first. Closing the first returns focus to
the original view. `close_all_dialogs` restores focus directly to that view to
avoid flicker as the other views disappear. Tab and Shift-Tab respect the base
focus trap. The search for a focusable child stops after 100 steps so it cannot
loop forever in an empty trap.

A toast consists of a title, an optional description, a level, a timeout, and an
optional id. The root lays out and manages toasts without asking the script to
render a view. A second toast with the same id replaces the first, so repeated
"Saved" messages appear only once. The root mounts up to three toasts at a time
and queues the rest.

The root checks toast timeouts every 50 ms. The clock pauses while hover or
focus keeps the stack expanded so the user can read it. It keeps running in an
inactive window. Otherwise a window visible beside the active one or on a second
monitor could display its toasts indefinitely.

### 16.2 The script surface

```js
const depth = window.open_dialog(confirmClear(count, cx, onConfirm), {
  escape_dismissable: false,
});
window.close_dialog(); // Returns true if a dialog closed.
window.close_all_dialogs(); // Returns the number of dialogs closed.
window.has_active_dialog();

window.open_sheet(() => filtersPanel(filters)); // Defaults to the right.
window.open_sheet_at("left", () => navigation());
window.close_sheet();
window.has_active_sheet();

window.push_toast({
  title: "Saved",
  description: "3 files",
  level: "success",
  timeout: 4000,
  id: "save",
});
window.remove_toast("save");
window.clear_toasts();
```

The global `window` refers to the current window. Scripts don't need to import
it. GPUI Shell has no DOM to conflict with that name.

A dialog belongs to the window rather than the view that opened it.
`cx.notify()` redraws one view, but `window.open_dialog()` affects the whole
window. This follows the convention in `gpui-component`. The `window` global
also exposes focus, size, and appearance methods from Rust's `Window`.

Pass `open_dialog` and `open_sheet` a function that returns an element. An
element belongs to the arena for one render pass, but the overlay outlives the
call that opened it. The runtime calls the function on every draw, just as it
calls `render`. The function captures the state it needs, so scripts no longer
pass a view class or `props`.

`open_dialog` returns the new stack depth. A script can use it to close dialogs
back to a known depth. The root addresses dialogs by position, so there's no
handle for closing a particular dialog by id.

The runtime rejects unknown options. For example, `{ escapeDismissable: false }`
throws an error that names the invalid key and lists the valid keys. Ignoring it
would leave Escape enabled. Both `{ count: 3 }` and `{ props: { count: 3 } }`
are invalid dialog options. Capture `count` in the content function instead.

Omit `timeout` to keep the default toast timeout. Set it to `null` to keep the
toast visible until dismissed.

Overlay mutations are prohibited during `Render` and `Layout` (§9.3). For host
calls, `ShellRoot` logs the violation and ignores the request. For scripts,
`overlay.rs` throws a `TypeError` that names the current phase. Read-only calls
like `has_active_dialog` and `has_active_sheet` are allowed during rendering.

### 16.3 Windows and window decoration

The host opens one window (§23). Scripts cannot call `gpui.open_window`. To
display a title bar or border, draw it in script. The shell has no bindings for
`TitleBar`, `window_border`, native drag regions, double-click to maximize, or
window buttons.

---

## 17. System Capabilities

The runtime checks each protected operation against the current grants and
denies access by default (§19.2). `capability.rs` implements those checks and
resolves paths independently of the script engine. The engine adapts the
arguments for these checks.

```js
import * as fs from "fs/promises";
import process from "process";
// `localStorage`, `sessionStorage`, and `console` are globals.
// Use `cx.read_from_clipboard` and `cx.write_to_clipboard` for the clipboard.
```

All filesystem APIs must resolve paths through `Capabilities::open` rather than
calling `std::fs` directly. This gives `fs/promises` and any future API that
takes a path the same policy and a single check for path traversal.

A denied operation reports the manifest key to change. For example:

```text
`/etc/passwd` is outside every granted read root; add its directory to
capabilities.fs.read in the manifest
```

```text
running `curl` is not granted; add it to capabilities.fs.execute in the manifest
```

### 17.1 Filesystem

Import `fs/promises` for asynchronous file operations. The runtime doesn't
register the callback-based `fs` module. The experimental API excludes streams,
file descriptors, watches, and synchronous operations.

- `readFile(path)` resolves to a `Uint8Array`. Pass `"utf8"` or
  `{ encoding: "utf8" }` to read text. Files over 64 MiB fail with an error that
  names the file. Without that limit a large file could exhaust the JavaScript
  heap before the VM could report the cause.
- `writeFile` accepts a string or `Uint8Array` of up to 8 MiB per call.
- `readdir(path)` sorts names so scripts can display them in a consistent order
  across filesystems. Pass `{ withFileTypes: true }` for `Dirent` objects with
  an `isDirectory()` method. The limit is 10,000 entries or 1 MiB of UTF-8 name
  bytes, whichever comes first.
- `exists` throws if the capability check denies access. Returning `false` would
  confuse a denied lookup with a missing file. Checking the grant before the
  lookup prevents scripts from probing for files outside their roots.
- `mkdir` creates a directory. `unlink` removes a file and `rmdir` removes an
  empty directory. Neither removes a directory tree. Write access applies to a
  whole root, so a typo in a recursive delete could erase all the application's
  data.

The resolver normalizes paths lexically against the granted roots and rejects
traversal outside them. Each operation uses a `cap-std` directory handle rather
than reconstructing a host path after authorization.

Every operation returns a promise. The background executor runs the file
operation because disk I/O can take arbitrarily long. On the main thread it
would block both rendering and the VM. The script interrupt budget can't stop a
call waiting in the kernel.

The capability check runs on the calling thread. It's cheap and needs the
current scope. A denial throws at the call site rather than rejecting a promise
the script might never await. The symlink and denial tests can therefore run
without an executor.

Unlike file operations, `getItem` and `setItem` are synchronous. They use an
in-memory cache. `localStorage` writes changes through to disk (§17.3).

### 17.2 Network

GPUI Shell provides three experimental network APIs. Each checks the current
grants at the call site before starting background work. All potentially
blocking operations are asynchronous.

The global `fetch(url, options?)` accepts any HTTP method. The policy determines
which methods may reach each host and path. In particular, the manifest's
`network.http` rules accept only GET and POST (§18.1). The body can be a string
or `Uint8Array`. Scripts may set request headers except those reserved for the
client, including framing headers.

`fetch` resolves to `{ status, ok, url, text(), json() }`. Both body readers
return promises. HTTP requests time out after 30 seconds. Request and response
bodies are each limited to 8 MiB.

`fetch` checks the method, host, and path of every redirect against the grants.
It refuses to downgrade HTTPS or replay a non-GET request across origins.
Caller-supplied headers, including Authorization, cannot cross origins. A
same-origin redirect may retain the method, body, and headers.

The name `fetch` follows WinterCG conventions. The API doesn't guarantee
streaming bodies, abort signals, cookies, or browser proxy behavior. GPUI Shell
has no DOM or browser package resolution and doesn't claim browser
compatibility.

Import `WebSocket` from `websocket`. `WebSocket.connect(url, { headers }?)`
resolves after a successful handshake and doesn't follow redirects. You can
supply ordinary or custom protocol headers. The client rejects Authorization,
Proxy-Authorization, Cookie, Host, Connection, Upgrade, and all
`Sec-WebSocket-*` headers before connecting.

The socket supports asynchronous `read`, `write`, and `close`. Text and binary
messages and frames are limited to 8 MiB. The transport deadline for connecting,
completing the TLS and Upgrade handshake, and writing is 30 seconds.

`read()` waits for a text or binary message, a local or peer close, or a
transport error. It has no public timeout. If a read is pending, a second read
on the same socket returns a rejected promise immediately.

The socket actor reads from the transport in short intervals. Between intervals
it handles writes and close requests, so it can send a heartbeat or close the
connection during a pending read. The queue holds eight commands in total across
reads, writes, and closes. If the queue is full, the next call returns a
rejected promise immediately.

Import `connect` from `net` for raw TCP. `connect(host, port)` returns a promise
for a socket. Asynchronous `read` and `write` calls transfer up to 1 MiB per
call. The synchronous `close(): void` shuts down the cloned transport handles
immediately. Neither TCP nor WebSocket supports listening for connections.

### 17.3 Storage

GPUI Shell implements the [Web Storage
API](https://developer.mozilla.org/en-US/docs/Web/API/Web_Storage_API).
`localStorage` and `sessionStorage` are available as globals and as properties
of `window`, just as in a browser. Both provide `length`, `key`, `getItem`,
`setItem`, `removeItem`, and `clear`.

The stores differ in lifetime. `sessionStorage` needs no grant because its data
stays in memory and never leaves the process. `localStorage` persists one flat
JSON object per application in a file the host chooses. A missing file means the
store is empty on first use. A malformed file is an error. Even if that stops
the application from starting, it's better than silently discarding settings.

The manifest grants `localStorage` by default. The bundle id identifies the
store and the script can't choose the file. Rust's `Capabilities` denies
storage until the host grants access.

Web Storage values are strings. Use `JSON.stringify` for structured data. The
script controls how to encode `undefined`, `NaN`, or cyclic references rather
than relying on the runtime's JSON conversion.

Reads use the cache so `getItem` in `render` doesn't read a file on every frame.
Changes to `localStorage` trigger a background write. Only one write runs at a
time. The writer renames a temporary file over the target so a crash during a
write leaves the previous settings intact. For small settings files the cost of
an extra rename is preferable to losing a change when a script forgets to save.

Browser storage calls are synchronous. GPUI Shell adds `flush()` so a script can
wait for persistence. `localStorage.flush()` returns a promise that resolves
when the current revision is durable and rejects if the write fails. Up to
1,024 calls can wait at once. The serialized file is limited to 8 MiB, with at
most 4,096 keys and 1 MiB per JSON value.

### 17.4 Clipboard and logging

`cx.read_from_clipboard` and `cx.write_to_clipboard` have the same names as the
`App` methods they call. Read and write access require separate grants, and a
denial names the missing grant. Both methods require a live host call. Outside
one they report a script error rather than panicking.

Any script can log diagnostics with `console.debug`, `console.log`,
`console.info`, `console.warn`, or `console.error`. Logging needs no capability.
All five use the `gpui_shell::script` target in `tracing`, so you can filter
script output separately from host output. Arguments are separated by spaces.
Structured values print as JSON. An unprintable value produces a placeholder
instead of interrupting the call.

### 17.5 Processes

`process` is a global and the default export of the `process` module.
`process.nextTick(callback, ...args)` queues a QuickJS job without creating a
timer or a separate scheduler.

`process.run(command, args?)` returns a promise for `{ code, stdout, stderr }`.
The command needs a grant in `capabilities.fs.execute`. The check runs on the
calling thread so a denial throws immediately, even if the script never awaits
the promise.

Waiting for a command on the main thread would block both rendering and the VM.
A script interrupt couldn't stop a command waiting for input (§17.1). The
runtime starts the child with an empty environment. Scripts cannot opt into
inheriting host variables.

The runtime captures output for the script because a windowed host may have
nowhere to display it. The host drains both pipes concurrently so a child cannot
deadlock by filling stderr while the host waits on stdout. The limits are 30
seconds and 8 MiB per output stream. Exceeding either limit kills and reaps the
child. The runtime does the same if the owner goes away, the task is canceled,
or the runtime shuts down.

The API doesn't stream subprocess output because pipe semantics conflict with
its asynchronous model. If you need streaming, register a host module that can
provide a structured result and a timeout.

`process.exit(code?)` requests an exit and requires `capabilities.process.exit`.
The runtime passes the code to the handler installed with
`gpui_shell::on_exit_request`. The host can close a panel, close the window, or
end the process. The runtime cannot call `exit(2)` directly because that would
let a plugin terminate the entire application. The standalone `gpui-shell`
binary ends the process with the requested code.

If the host grants exit without installing a handler, the call fails with an
error that names the missing handler.

### 17.6 Host modules

Scripts cannot load native extensions. Rust has no stable ABI for `dlopen`, and
native code loaded into the process would inherit all its permissions and
bypass the sandbox. Instead, the host chooses its Rust functions at compile
time. Scripts can call only the functions the host registers. Adding another
native function requires changing the host.

```rust,ignore
gpui_shell::export_module(
    HostModule::new("workspace")
        .function("project_name", |_| Ok(HostValue::from("gpui-component")))
        .function("version", |_| Ok(HostValue::from("0.1.0"))),
)?;
```

```js
import { project_name } from "workspace";

project_name();
```

A registered module is an ES module. Call `export_module` before the runtime
calls `load_app` to link the application. Linking fixes the set of exported
names. Each export is a stub that calls `dispatch` or `dispatch_async` on every
invocation. If the host withdraws the module, the next call fails even through a
name the script already imported.

A lookup like `native("workspace")` could return a frozen object of functions,
but an export typo would fail only at run time. An import catches the typo while
linking the module graph. A lookup would also limit `sitka-gpui.d.ts` to
`Record<string, (...args) => any>` for `native(name)`. More precise types would
need a separate handwritten `.d.ts` file with no check against the registry.
With module specifiers the runtime can generate declarations directly from the
registry (§21).

Built-ins and Standard Runtime modules resolve before host modules in the same
namespace. A host module called `path` would be unreachable, so `validate`
rejects names in `RESERVED_SPECIFIERS` at registration and lists the reserved
names. An engine test compares that list with the resolvers to catch additions
missing on either side.

A host function receives `HostArguments` and returns a `HostValue`. Values can
be null, booleans, numbers, strings, arrays, or objects that preserve field
insertion order. Any engine can use the registry in `host_modules.rs` because
it doesn't depend on an engine's own value types.

A script handle could outlive the call and the scope frame that made its context
valid, so host functions receive only plain data. The API also prevents the
host and script from sharing object identity. That rules out exporting classes
because a constructor would return a live host object to the script.

The host calls the script and the script calls the host function. Calling back
into the VM at that point could re-enter a render pass while it was building the
element tree. The function has no script handle to make such a call. If it finds
another way to call back, `dispatch` rejects the nested call with an error. A
function can still read or write host state through the current `App` and
request a redraw. The redraw runs after the call returns.

The host grants access by registering modules. There is no separate per-module
capability. The default registry is empty, so every host module call fails by
default, just as `Capabilities::default()` grants nothing. Errors distinguish an
empty registry from an unknown module so a missing registration doesn't look
like a misspelled import:

```text
host module `workspace` is not available: this host registered none. Host
modules are granted by the embedding application, with gpui_shell::export_module(...).
```

```text
unknown host module `workspaces`; this host registered: editor, workspace
```

```text
host module `editor` has no function `line_cont`; it provides: line_count
```

The `string`, `number`, `integer`, and `boolean` argument readers report the
position of an invalid argument and what the caller passed instead. A
`HostError` holds just the message. The engine adds the module and function
names when it converts the error to a script exception.

`HostModule::async_function` takes a closure that runs on the main thread in the
caller's scope. It can read host state and returns a `Send + 'static` future.
The script gets a promise. As with `fs.readFile`, `scheduler` runs the work on
GPUI's background executor. Slow calls don't block rendering, and the future
cannot re-enter the engine because the background thread has no `Ctx`.
Cancellation follows `cx.sleep`. If the view disappears, its promise stays
pending rather than reporting an error to code that was asked to stop.

`HostModule::declarations` takes the body of a TypeScript `declare module`
block. `validate` checks the declared exports against the registered functions.
Keeping declarations with registrations prevents an editor from suggesting a
function the host has removed.

QuickJS supplies a resolver, a loader, and the conversions between script values
and `HostValue`. The resolver tags the resolved name with the registry
generation. QuickJS caches a linked module by name for the runtime's lifetime.
Without that tag two plugins importing `workspace` would share the first
plugin's module.

For each synchronous function the loader generates
`export const name = __host_function(module, name)`. An asynchronous export uses
an arrow function to call a free function instead of a bound stub.
`Promise<'js>` borrows the context, and a closure can't be polymorphic over a
lifetime in both its parameter and its return type.

A resolver miss returns a resolution error. Throwing would leave a pending
exception and prevent the file resolver from running next. Argument conversion
limits nesting to 16 levels. A list 100,000 levels deep produces an error at the
call site rather than overflowing the Rust stack.

---

## 18. The Plugin Model

When you run one application from a directory, you can omit the manifest. The
CLI then uses the local defaults and identifies the storage directory by the
application path (§23). If `gpui-shell.json` exists, the CLI parses it, checks
`shell-version`, and applies the local capability policy to the requested grants
(§18.4). An invalid manifest produces an error before the entry module runs.

A host running several applications needs to know each plugin's identity,
capabilities, and storage location before it runs any plugin code. `plugin.rs`
handles manifest parsing, JSON Schema generation, discovery, loading, and
unloading. It manages a separate policy, capability set, and data directory for
each plugin. Discovery checks `shell-version` without running the entry module.

- `ShellRuntime::load` reads one application's manifest directly. A manifest
  request cannot expand the host's default policy.
- `PluginManager` discovers plugins in directories and loads or unloads them by
  id. Its `load` method requires an authorization callback before granting the
  requested capabilities.

### 18.1 The manifest

The filename `gpui-shell.json` identifies the runtime. The manifest accepts
seven fields. Only `id`, `name`, and `entry` are required. The optional fields
are `version`, `shell-version`, `dependencies`, and `capabilities`.

If you omit `version`, the runtime reports `unknown`. Omitting `shell-version`
accepts the current runtime. An omitted `capabilities` block and an empty object
both request only the application's own storage (§17.3).

```json
{
  "id": "com.example.inbox",
  "name": "Inbox",
  "version": "1.2.0",
  "shell-version": "0.6.0",
  "entry": "main.js",
  "dependencies": {
    "omarchy-ui": "huacnlee/omarchy-ui#main"
  },
  "capabilities": {
    "fs": {
      "read": ["${pluginDir}", "${dataDir}"],
      "write": ["${dataDir}"],
      "execute": ["git"]
    },
    "network": {
      "hosts": ["quotes.example.com"],
      "http": [
        {
          "scheme": "https",
          "host": "api.example.com",
          "methods": ["GET"],
          "paths": ["/v1/account"],
          "path_prefixes": ["/v1/quotes/"]
        }
      ]
    },
    "storage": true,
    "clipboard": { "write": true }
  }
}
```

`dependencies` maps bare JavaScript module names to Git dependencies. A string
can use GitHub shorthand (`owner/repository` or `owner/repository#ref`) or a
full Git URL with an optional `#ref`. Without a fragment, the shorthand selects
`main` and a full URL selects the remote's `HEAD`. The ref can be a branch, tag,
or Git commit-ish. The host fetches and resolves branches, tags, and remote
`HEAD` on every load. A commit id always selects that commit.

For a string dependency, the host reads `package.json` at the root of the
immutable checkout. A string `main` field selects the entry file. If the file or
field is missing, the entry defaults to `index.js`. Invalid JSON or a non-string
`main` fails the load before application code runs. The load also fails at this
stage if the entry is missing, isn't a file, or lies outside the checkout.

Existing manifests can still use the object form without changes. Specify
exactly one of `branch` and `tag`. The optional `entry` is relative to the
repository root and defaults to `index.js`.

Before linking the application module graph, the host fetches each repository
into `~/.gpui-shell/cache/dependencies/`. A lock per remote serializes local
mirror updates. The host publishes an immutable checkout atomically under its
commit id and registers it with the application's module generation.

The exact URL without the fragment identifies both the remote and its cache
entry. The host checks the raw configured origin. Git can still use
`url.*.insteadOf` rules to choose the actual fetch URL. The host needs `git`,
runs it non-interactively, and allows 30 seconds per command. Fetching code
grants it no network access. Relative imports in a dependency stay inside its
checkout, and dependencies cannot shadow runtime or Standard Runtime modules.

`network.hosts` preserves the original grant for every supported network API.
Use `network.http` for selected REST operations without granting TCP or
WebSocket access to the same host. An HTTP request must match the scheme,
effective port, host, and method. Its path must match an exact `paths` entry or
a `path_prefixes` entry. The scheme defaults to HTTPS and the port defaults to
the standard port for that scheme. Specify `port` only for a nonstandard port.
The same checks apply to each redirect, so a credentialed request can't be
redirected to an unlisted host or path.

Permissions belong in the manifest so the host can ask the user to approve them
before running any code. Scripts already register panels and key bindings.
The design calls for registering commands, settings, and themes in script too
(§18.4). A second list in the manifest could get out of sync.

The shell follows `crates/component/src/theme/schema.rs` and uses `schemars` to
generate the schema from Rust types so it stays consistent with the parser.

Manifest errors name the field and explain what the parser expected. At this
point no script has run, so there's no stack trace. The parser checks for
unknown fields before missing ones to report a typo at its source. Silently
ignoring a misspelled `capabilities` would leave the plugin with only the
default grant even though the author had listed additional permissions.

- `id` accepts lowercase ASCII letters, digits, `.`, `-`, and `_`. It must start
  and end with a letter or digit. It can't contain `..` or path separators
  because the data must stay under `<data home>/gpui-shell/plugins`.
  Lowercase ids avoid collisions on case-insensitive filesystems.
- An explicit `version` must follow SemVer so versions can be compared across
  upgrades. `shell-version` also uses SemVer and names the oldest compatible
  runtime. Any runtime at or above that version qualifies.
- `entry` must stay inside the plugin directory. The module resolver enforces
  the same boundary for local imports.

The manifest specifies what access the plugin requests. Only the host can set
`${pluginDir}` and `${dataDir}`. If plugins could choose their own storage
location, they could point it anywhere. Relative paths resolve against the
plugin directory. The host uses absolute paths as written, so a host policy or
approval prompt must control access to them.

`fs.execute` accepts an allowlist of command names or the string `"*"` for
unrestricted execution. The wildcard lets a host express that permission
directly rather than encouraging broader wildcard read grants. Its distinct
syntax lets a permission sheet highlight the risk.

### 18.2 Lifecycle

`PluginManager::discover` reads manifests in directory order. The host can list
names, versions, and requested permissions without running any code. If two
plugins share an `id`, the first wins so a user's copy can override a bundled
one. Only `load` evaluates script.

The entry module runs at load time and should only register contributions. Put
the implementation in other modules and have each handler load what it needs
with a dynamic `import()`. The sandbox allows `import()` for this purpose
(§19.1). Lazy loading applies to modules rather than whole plugins, so each
plugin still has a startup cost (§20.8).

### 18.3 Authority travels with the code, not with the moment

At load time the manager builds a `Policy` for each plugin from its manifest.
The policy holds the plugin's grants, storage, and native modules. Each call
frame (`scope::Frame`) carries the policy of the plugin whose code is running.
Calls to `fs` and `localStorage` use that policy, so plugins in the same runtime
can have different grants without gaining access to each other's files.

A single grant for the process or even the runtime wouldn't work. After an
`await`, a continuation could resume with the permissions of whichever plugin
was running when the promise settled. A guard around the initial call can't
cover work that outlives it. Each continuation needs to restore the policy on
its own call frame.

A `ScriptView` captures its policy at construction. A callback that runs three
seconds later still has the original grant. Construction precedes `init`, so
filesystem, process, and timer promises started during initialization capture
the same policy and a weak reference to the final view. Each asynchronous
continuation holds a `Weak<ShellRuntime>` rather than looking up the global
runtime when it resumes.

Before dropping a plugin, the manager cancels every scheduler entry that carries
the plugin's `Policy`. This includes tasks that opted out of view ownership.
They cannot retain or use the plugin's grants after unload.

### 18.4 What is still missing

The shell still needs a permission sheet before the first run, three decision
states (`granted`, `denied`, and `prompt`), and a way to save decisions in the
host configuration outside the plugin directory. An update that adds a
capability should prompt again.

There is no general contribution registry with `gpui.command`, `gpui.keymap`,
`gpui.register_panel`, or `gpui.register_theme`. The dock has its own
`DockArea.register_panel` (§15).

Running a directory from the command line is an explicit act of trust, much like
`node app.js`. The CLI always grants read access to the application and storage
directories, write access to the storage directory, and permission to request an
exit. These settings override the manifest's read roots, write roots, and exit
flag. Without a manifest the CLI also grants `localStorage` but denies network
access, child processes, and clipboard access. With a manifest those permissions
follow its settings (§23).

---

## 19. The Sandbox

This section describes the QuickJS sandbox. Each engine needs its own language
restrictions. All engines share the same capability checks and path resolver, so
switching engines cannot relax the host policy.

### 19.1 Language trimming

JavaScript's standard library has no file, process, or network I/O. The sandbox
controls the APIs the host supplies, compilation of strings into code, module
resolution, and changes to shared built-in prototypes.

| Target | Default policy |
| --- | --- |
| `std` and `os` from quickjs-libc | Omitted from the build |
| `eval` and function constructors | Delete `globalThis.eval` and replace all four constructors with throwing stubs |
| Static and dynamic imports | Resolve runtime, component, host, application, and declared dependency modules through the shell's resolvers |
| `Object`, `Array`, `Function`, `String`, and `Number` prototypes | Freeze them because plugins share the VM |
| `fs/promises`, `process.run`, `process.exit`, `fetch`, `net.connect`, and `websocket.WebSocket.connect` | Check capabilities (§17). Each async operation captures the caller's policy before leaving the VM. |
| `setTimeout`, `setInterval`, `clearTimeout`, `clearInterval`, and `require` | Throw an error that names the replacement |

The quickjs-libc modules provide unrestricted operations like `open`, `exec`,
`getenv`, and `popen`. Excluding them from the build is more reliable than
trying to remove them from a running VM. `quickjs-jit-sys` omits the source
file, the bindings don't inject the modules, and the shell doesn't register
them. A test checks that they remain absent. The Standard Runtime's `os` is a
separate module (§1.1).

Deleting `globalThis.Function` alone would leave the same constructor available
as `(function(){}).constructor`. Async, generator, and async generator functions
each have their own constructor that can compile code. The sandbox replaces
`Function`, `AsyncFunction`, `GeneratorFunction`, and `AsyncGeneratorFunction`.
The replacement for `Function` keeps the original `Function.prototype` so
`x instanceof Function` and `Function.prototype.{call,apply,bind}` still work.

The sandbox deletes `eval` rather than installing a throwing stub. A feature
test could mistake a stub for a working `eval`. Referring directly to a missing
`eval` raises a `ReferenceError`.

QuickJS also supports a stronger restriction. A context built with
`Context::custom` can omit `intrinsic::Eval` from `intrinsic::All` and leave out
both `eval` and the function compiler. The remaining intrinsics are `Date`,
`RegExpCompiler`, `RegExp`, `Json`, `Proxy`, `MapSet`, `TypedArrays`, `Promise`,
`Performance`, and `WeakRef`.

GPUI Shell uses `Context::full` because `Ctx::eval` calls `JS_Eval` and needs
that same intrinsic. The host uses `ctx.eval` to install the JavaScript prelude
and two policy snippets. Omitting the intrinsic would first require switching
those to `Module::evaluate` or precompiled bytecode. For now the shell uses the
weaker restriction of removing access from script while retaining it in the VM.

Browser feature tests often use `typeof`. A throwing getter would break those
tests. The shell leaves `document` undefined, but it supplies `window`,
`localStorage`, and `fetch` (§16 and §17). A bundle that tests
`typeof window === "undefined"` won't take its non-browser branch here.

The runtime installs the sandbox after the prelude, host API, scheduler, and
Standard Runtime globals, but before evaluating any application module. Freezing
prototypes earlier could block the prelude's own writes. Later setup could also
restore a global the sandbox removed. Installing the policy after application
code starts would expose `eval` and a writable `Object.prototype`.

A polyfill or older utility library that patches a frozen `Array.prototype`
can fail on import. In JavaScript strict mode a write throws a `TypeError` that
points to the library rather than the sandbox. In non-strict mode JavaScript
silently discards the write. A test checks that the property remains absent.

Code inside the shell crate can call `set_strict_builtins(false)` for a library
that needs writable prototypes. This switch keeps the other restrictions and
isn't part of the public host API. A test checks that the switch alone doesn't
restore dynamic compilation.

The shell uses a custom resolver because `rquickjs`'s `FileResolver` checks
paths against the process working directory and fails to match an absolute
application path. Both static imports and dynamic `import()` use the same
resolvers. Dynamic imports let plugins load modules on demand (§18.2).

Built-ins include `sitka-gpui`, `gpui`, `gpui-base`, `gpui-shell`, `gpui-fps`, and
the Standard Runtime modules in §1.1. The host can register component and host
modules. There are no `node:` aliases. The shell checks application files and
declared Git dependencies last. Unknown modules fail resolution. After
canonicalization an application file must stay inside the application root and a
dependency file must stay inside its checkout. An import like
`import "../../../etc/passwd"` cannot load a file outside that boundary.

### 19.2 Capability grants

`Capabilities::default()` grants nothing. All fields are private and the builder
sets each grant explicitly. The runtime checks the calling frame's `Policy` on
every call. A view keeps the grant it received when it loaded. Changing the
default policy affects only later views.

### 19.3 Resource limits

| Resource | Mechanism | Limit |
| --- | --- | --- |
| Execution | `Runtime::set_interrupt_handler` | 50 ms per `Render` or `Layout` call, 500 ms per `Event` or `Task` call, and 5 s per evaluation outside a scope |
| Memory | `Runtime::set_memory_limit` | 256 MiB |
| Stack | `Runtime::set_max_stack_size` | 1 MiB |
| Microtasks | Bounded drain (§12.2) | 100,000 jobs per drain |
| Host tasks | Scheduler registry | 1,024 outstanding tasks per runtime |
| Module source | Module loader | 8 MiB per module |
| Filesystem output | Filesystem adapters | 8 MiB per `writeFile`, 10,000 entries or 1 MiB of names per `readdir` |
| Storage | Cache and flush barriers | 8 MiB total, 4,096 keys, 1 MiB per value, and 1,024 pending flush waiters |
| Assets | Asset source | 16 MiB per asset, 10,000 entries or 1 MiB of names per listing |
| WebSocket queue | Actor channel | 8 commands in total for reads, writes, and closes |
| Child processes | Process adapter and cancellation hook | 30 seconds, 8 MiB of stdout, and 8 MiB of stderr |

The heap limit lets a script catch an exception at the allocation that exceeded
the limit instead of losing the host to an out-of-memory kill. The stack limit
matches the default in the bundled QuickJS. Deep recursion raises a `RangeError`
rather than aborting the process with a native stack overflow. See §17.5 for
child process cleanup.

Each `scope::enter` starts a new generation. The interrupt handler restarts the
clock when the generation changes, so render calls can have a tighter budget
than event handlers without reinstalling the handler between calls.

Scripts cannot catch an interrupt. If `try { while (true) {} } catch {}` could
suppress it, the host would have to discard the plugin's entire execution
context. The test `an_interrupt_cannot_be_swallowed_by_a_catch_block` in
`sandbox.rs` checks that the interrupt ends execution.

### 19.4 Development mode

`--dev` enables source watching and calls `gpui_shell::set_development_mode`
before creating the runtime. This restores `eval` and leaves built-in prototypes
writable for use in a REPL. Keep development mode off in shipped applications.
It leaves capability checks unchanged so a script can't rely on extra
permissions that will disappear in production.

The CLI logs the change at startup, but the window still lacks a visible
development mode indicator. Signature verification, a list of capabilities at
installation time, and new prompts for added capabilities belong to the plugin
model (§18).

---

## 20. Performance

The rendering model works with any scripting language. Costs depend on the
engine, so the runtime isolates the engine behind the API in §6.5.

### 20.1 When rendering happens

Measure GPUI renders and script renders separately. The two can run at very
different rates.

GPUI calls `Render::render` when a view receives a notification, a dependency
changes, or the window is invalidated. During continuous interaction this can
happen nearly every frame. The script's `render` runs only when application
activity invalidates the view's snapshot (§8.4).

```text
GPUI render frequency   ×   script render cost      ← the old model
GPUI render frequency   ×   materialization cost    ← what is actually paid
script invalidations    ×   script render cost      ← what the script costs
```

Most work during dragging, scrolling, typing, and animation stays in Rust. A
scroll offset, hover state, text cursor, or animation frame can change without
running the script's `render`.

Frequent changes to application state still require frequent script renders. A
view that updates on every tick of a 10 Hz market feed costs ten script renders
per second. At about 1.4 ms each (§20.3), that's 14 ms of CPU time per second.
Repainting the window at 120 Hz doesn't force the script to run 120 times a
second.

If a real-time chart, canvas, long list, or drag interaction needs work every
frame, let the script configure a native component like `InputState` rather than
trying to speed up `render`.

### 20.2 The cost model

```text
T_render ≈ N_nodes × (C_new + K_ops × C_op) + N_nodes × C_materialize + C_scope
```

`C_op` is the cost of one method call from script into Rust, including argument
conversion. `C_materialize` is the cost of constructing an element entirely in
Rust.

Behavior methods with varying arguments still use the generic wrapper. In
QuickJS a call through that wrapper involves these steps:

1. Look up the property on the prototype. The normal path uses no proxy trap
   (§13.2).
2. Call a JavaScript function.
3. Allocate an array for the rest parameter in the prelude's
   `function (...args)` wrapper.
4. Call the Rust host function.
5. Convert `Value` to `Bridged` and push the result into a `SmallVec`.

No-argument styles are by far the most common calls. Specialized wrappers for
styles with zero or one argument avoid allocating the array (§20.6).

A script that styles base components makes more calls per node than a
`gpui-component` binding would require. For example, a single `.primary()` could
replace five or six style calls. The shell offers only one way to express styles
(§13.2), so scripts can't batch them. The alternatives are to reduce `C_op`,
memoize, or virtualize.

### 20.3 Measured

The unit tests in `shell/crates/shell/src/tests/benchmark.rs` measure script
rendering, materialization, and cached repainting separately. A single timing
would hide how often repainting runs the script. Benchmark D breaks down one
call from A to show where the time goes.

```bash
cargo test --manifest-path shell/Cargo.toml -p gpui-shell --release tests::benchmark -- --nocapture
```

| Benchmark | Work | 443 nodes | Frequency |
| --- | --- | --- | --- |
| A | Build a snapshot in script | 1.4 ms | Per invalidation |
| B | Materialize a snapshot as `AnyElement` | 0.7 ms | Per frame |
| C | Repaint a cached view | 1.8 ms, 0 script renders | Per frame |
| D | Record one call | Nanoseconds per stage | Within A |

| Metric | Target | Measurement |
| --- | --- | --- |
| Frame budget at 120 Hz | 8.3 ms | Includes layout and paint |
| Script description per invalidation | < 1.5 ms | 1.4 ms for 443 nodes (A) |
| Materialization per frame | | 0.7 ms for 443 nodes (B) |
| Typical nodes per panel | 200–800 | 443 (40 rows × 5 cells plus wrappers) |
| Operations per node with base components | 6–12 | About 10 |
| Implied `C_op` ceiling | About 150 ns | About 320 ns |

Benchmark C asserts that 50 repaints of an unchanged view enter the VM zero
times. A single entry fails the test regardless of the time it takes. This is
the key regression check for the snapshot invariants in §8.4.

The timings come from one machine. Compare the results with the budgets rather
than expecting the same timings elsewhere. A met its target, B took only a
small fraction of the frame, and C ran the script zero times.

The measured `C_op` exceeded the implied ceiling. A stayed under budget because
it took fewer operations per node than the model assumed, not because individual
operations were cheaper.

A and B have loose 200 ms limits so the assertions can also pass in debug
builds. Compare the printed release timings with the actual budgets. For C the
assertion itself determines whether the test passes.

The first Standard Runtime baseline came from a release build on Apple Silicon
running macOS on 2026-08-25:

| Standard Runtime build metric                       |                    Baseline |
| --------------------------------------------------- | --------------------------: |
| `gpui-shell` executable                             | 28,540,608 bytes (27.2 MiB) |
| `gpui-shell check examples/js_todolist` wall time   |                      1.19 s |
| Maximum resident set reported by `/usr/bin/time -l` | 65,781,760 bytes (62.7 MiB) |

The pre-LLRT branch has no equivalent startup or size measurements, so this
baseline is the starting point for comparing later LLRT revisions or feature
changes. The figures depend on the platform and linker. CI checks correctness
rather than enforcing these absolute values.

### 20.4 The view as the invalidation boundary

The script's `render` describes an entire view. If the view contains 400 nodes,
`cx.notify()` rebuilds all 400 even when only one changes. The cost in §20.2
applies per invalidated view. The application decides how large a view is.

Use `cx.new(Class, props)` to give a smaller part of the interface its own
`ScriptView` entity, snapshot, and dirty flag (`view.rs`).

| Event | Script calls |
| --- | --- |
| A child calls `cx.notify()` | The child's `render` |
| The parent calls `cx.notify()` | The parent's `render`. Each clean child reuses its snapshot. |
| `entity.set_props(props)` | The child's `update` and `render`. `src/tests/render.rs` checks that the parent isn't rebuilt. |

Mounting a child records a `Component::ChildView` handle. When GPUI renders a
clean child, `ScriptView::render` materializes its snapshot without running the
script. In a five-panel window with four clean child views, rebuilding the
parent costs one script description and four native entity renders.

To control how much work an invalidation triggers, split the application into
views. Each view already has its own cache, so you can do this now without
waiting for the proposed optimizations in §20.6. A separate application gives
you a separate set of permissions (§18). You don't need more plugins,
applications, or processes to cache parts of a window independently.

`RuntimeMetrics` reports totals for the runtime. Per-view counters would help
identify which views rebuild and how large they are. For now, check
`ScriptView::is_dirty` and the length of `snapshot()` on individual views.
Presentation latency is another gap in the metrics (§20.5).

### 20.5 Rendering frequency and presentation latency

Measure frame rate and presentation latency separately:

```text
rendering FPS          is the frame smooth?
state → presentation   how long after state changes does the reader see it?
```

Explicit invalidation can fail in two ways. Only one costs frame time.

- Notify too often and the script rebuilds views for changes the user can't see.
  If `script_renders` per second exceeds the data update rate, the extra work
  can eventually cause dropped frames.
- Notify late or miss a notification and GPUI keeps replaying the last good
  description at full speed. The HUD can show 120 FPS while the view displays
  stale data. An unrelated invalidation can then make the view jump to the
  latest state.

Rendering every frame used to bound staleness to one frame. With cached
snapshots a view can stay out of date indefinitely while all rendering metrics
look normal. Benchmark C (§20.3) checks that a clean view never enters the VM.
No test checks the converse because the runtime can't infer when the application
intended to invalidate a view.

Report whether a performance change improved frame rate or the time from a state
change to presentation. A steady frame rate doesn't establish that invalidation
is correct. The next `gpui-shell` metric should track a timestamp from a state
change in the host to the first materialization that displays it.

### 20.6 What is left

Rust handles virtualization. `VirtualList` and `Tree` request only the items
they need to display. With the same visible range, a 10,000-row list costs as
much in script as a 100-row list. `gpui-base` exports `v_virtual_list` and
`h_virtual_list`. For `Tree`, use the separate `gpui-component` catalog. The
base `Table` composes `Stateful<Div>` elements and renders every row it receives.
The virtualized table is `DataTable` in `crates/component`.

The prelude now uses specialized wrappers for styles and `child`.
`__applyNullaryStyle` and `__applyParamStyle` take a table index instead of a
method name. The latter takes the style argument directly. `__attach` takes two
element ids. These calls avoid allocating a JavaScript array, copying a method
name into a Rust `String`, and looking it up again in the dispatcher.

Benchmark D measures the savings at each stage. On one Linux x86-64 machine a
recorded `items_center()` fell from 196 ns to 94 ns and `bg("surface")` from 360
ns to 208 ns. Benchmark A for the 443-node panel fell from 0.96 ms to 0.62 ms.
That total includes borrowing the semantic palette with
`theme_tokens::with_tokens` instead of copying it on every token lookup.

With one call into Rust per builder method, the minimum cost on the interpreter
was about 90 ns per call. QuickJS spent about 60 ns executing the method and 30
ns crossing into Rust. Batching calls would require JavaScript arrays that cost
almost as much.

Those measurements predate JIT support. Release builds can now compile hot
functions to native code. Debug builds set the call and loop thresholds to
`u32::MAX` to keep execution in the interpreter.

The shell also implements an internal template cache for invalidated views
whose structure stays the same (§20.7).

Two other options remain:

- `gpui.memo` could skip rebuilding a subtree whose data hasn't changed.
  Whole-view caching (§8.4) already covers most cases. Subtree memoization would
  mainly help large views with one small region that changes constantly. It's
  not implemented (§8.6).
- Item and dock renderers could reuse preallocated context objects instead of
  creating one per row.

Keep layout, text shaping, scroll offsets, animation interpolation, and hit
testing in Rust.

### 20.7 The template cache

A public `template(...)` function would give authors two ways to describe the
same panel and make them choose one for performance. The shell keeps templates
internal because the largest speedup required that choice. Ordinary builder
code benefits much less from automatic templates.

The timings use release builds on one Linux x86-64 machine. Each timing is the
best of seven batches of 50 iterations.

The snapshot cache (§8.4) lets Rust replay an unchanged view without entering
the VM (benchmark C). Even a small change still invalidates the entire snapshot
because its nodes hold both structure and values. Consider this stock quote:

```text
StockRow
├── Text("AAPL")
├── Text("230.42")
└── Text("+1.42%")
```

When the price changes to `230.51`, only one leaf changes. The structure stays
the same. On every tick the script still calls every `div()`, `.gap()`, and
`.bg()` in the view. Each call crosses into Rust to record a new `SpecArena`.

A template cache adds a third case between reusing a snapshot and rebuilding the
entire description:

| Cache or operation | Condition | Work | Availability |
| --- | --- | --- | --- |
| Snapshot cache | View still valid | Materialize without entering the VM | Built (§8.4) |
| Template cache | View invalidated but structure unchanged | Reuse the structure and fill the slots | Internal only |
| Full render | View invalidated and structure changed | Run `render` and record a description | Built |

#### What a template would be

A `SpecArena` stores a `Vec<SpecNode>`. Each node has a component, a
`SmallVec<[SpecOp; 8]>`, and a list of children (`spec.rs`). The original design
used slots for the parts of the arena that change:

```rust,ignore
struct Template {
    /// Stores the structure and constant operations from the first call.
    arena: SpecArena,
    /// Positions to fill in the order the script supplies the values.
    slots: Box<[Slot]>,
}

struct Slot {
    node: SpecId,
    site: SlotSite,
}

enum SlotSite {
    /// A constructor argument such as the string in `Component::Text(String)`
    /// or `Component::Button(String)`.
    Component,
    /// One `Bridged` argument of a recorded `ParamStyle` or `Method`.
    OpArgument { op: u16, argument: u8 },
    /// A `CallbackId` in a `Callback` or `ActionCallback`.
    Handler { op: u16 },
}
```

Once the runtime has the structure, filling the slots takes `slots.len()`
writes. It doesn't need to search all `arena.len()` nodes for changes. A quote
update on a panel with 443 nodes and 4,430 recorded operations might change only
a few dozen values.

#### The four problems, in the order they bite

1. Checking validity must take O(slots) time rather than O(nodes). Comparing a
   fresh description with the cached one would already incur the cost of
   producing the description. The script must select a template before making
   any builder calls. This requirement determines the rest of the design.
2. A cache must eliminate the builder calls. In the measurements in §20.6,
   interpreting a builder method took roughly 60 ns and crossing into Rust took
   30 ns. Reusing the Rust arena while JavaScript still runs
   `div().flex().gap(4).p(8).bg(…)` leaves the larger cost intact. A 30% saving
   wouldn't justify the complexity. Skipping the calls requires a change to the
   script API, not just the arena.
3. Handlers still cost time. Each `on_click(() => …)` allocates a closure over
   the current state and registers a `CallbackId` that expires with the snapshot
   generation (§8.4, `snapshot.rs`). A slot can mark the handler's position.
   Unless the captured state becomes an argument, the script still needs a fresh
   closure on every render. Count handlers on a real panel to estimate how much
   work a template can save.
4. Some values only look constant. `bg(cx.theme().colors.surface)` records a
   resolved color. A new palette changes that operation even though the
   expression stays the same (§13.3 and §8.4). The same applies to values read
   from a `HostModule` during rendering and to locale lookups like `t()`. Giving
   every such value a slot could enlarge the slot list well beyond the values
   the author expects to vary. The simpler rule is to invalidate the whole
   template when the theme or locale changes.

#### Loops and conditionals are not the obstacle

Loops with a fixed row structure are ideal for templates:

```js
items.map((item) => h_flex().child(text(item.symbol)).child(text(item.price)));
```

The item count varies, but the runtime can instantiate the same row template
once per item. Virtual list rows, table cells, tree items, and menu items follow
this pattern. They account for some of the highest concentrations of recorded
calls in an application.

A conditional can select from a small set of stable structures:

```text
Variant 0 → loading
Variant 1 → content
```

A cache can support several structures as long as their number is bounded and
selecting one costs less than describing it. This is the validity requirement
from problem 1.

#### Where the separation could come from

Four approaches can separate the reusable structure from the values that change.
Two conflict with existing design decisions.

| Approach | How it works | Trade-off |
| --- | --- | --- |
| Build-time transform | Extract static builder chains from `render` into a template constant and generate a function for the values. | Automatic and saves all the builder calls, but requires compilation (§5.3 and §24). Line numbers would need source maps (§21.1). |
| Engine call-site keys | Identify the builder chain by its QuickJS bytecode position. | Automatic and needs no source changes, but would expose engine internals outside the engine (§6.5). |
| Explicit templates | The script supplies a key and values. | Saves the builder calls without compilation. It needs an API and asks authors to identify hot paths. |
| Record and compare | Record the description, hash the structure, and check for a match. | Useful for measurement, but saves no JavaScript work (problem 2). |

Only explicit templates meet all the requirements. They also complement the
proposed `gpui.memo` (§8.6 and §20.6). Memoization reuses a subtree when its
values stay the same. Templates reuse structure when values change. A panel
could memoize its controls and use templates for its rows.

#### The surface: a template discovers its own slots

The example shows a proposed API. The shell implements slot discovery but
has no public `template` export.

Explicit templates must work with ordinary JavaScript builder chains. A second
language for describing templates would be a DSL (§5.3). Instead, the runtime
discovers slots by calling the body once with a sentinel object for each
argument:

```js
import { template } from "sitka-gpui";

const Row = template((symbol, price, onSelect) =>
  h_flex().gap(6).py(2)
    .child(div().w(80).text_sm().child(symbol))
    .child(div().w(80).text_sm().child(price))
    .child(Button.new("trade").on_click(onSelect).child("Trade")));

render() {
  return v_flex().children(
    this.quotes.map((quote) =>
      Row(quote.symbol, quote.price, () => this.select(quote))),
  );
}
```

The runtime records the description as usual and marks each place a sentinel
appears. A text child, style argument, or handler can become a slot. The rest of
the description is the reusable structure. On subsequent calls the runtime
copies the structure into the current arena and writes the arguments into the
slots. The caller still runs `map`, but filling the slots in Rust requires no
further JavaScript or builder calls across the bridge.

This design meets three requirements:

- The function call selects the template before the first builder call. Checking
  validity takes O(slots) time without comparing descriptions.
- `template(...)` is an ordinary JavaScript function. There's no compile step,
  so errors still refer to source line numbers (§5.3 and §21.1).
- Each variant has its own template. A conditional in the body would keep the
  branch taken during discovery. Use separate templates for the loading and
  content states.

The runtime enforces two more rules:

- Pass arguments directly to builder calls. `.child(price)` preserves the
  sentinel, but `` `${price}` `` would convert it to a string during discovery
  and leave a constant in the template. The sentinel's `Symbol.toPrimitive`,
  `toString`, and `valueOf` throw an error explaining the rule on first use.
  Format values at the call site so the panel keeps updating.
- Pass handlers as arguments. The runtime rejects a closure registered inside
  the body because it would capture the values from discovery for the lifetime
  of the template.

Even with a handler argument, the caller must allocate a closure and the runtime
must register it on each call. The measurements below show how much that limits
the savings.

#### Why this comes before a QuickJS JIT

The shell now uses a JIT in release builds (§20.6). The reason to try templates
first still applies. A JIT can make JavaScript faster, but it doesn't remove the
call into Rust, the `Bridged` conversion, the `SmallVec` push, or the arena
work. Together those accounted for roughly a third of a recorded call.

After the lower-cost changes to `C_op`, skipping builder calls offered the only
prospect of a tenfold improvement. Templates could eliminate work on both sides
of the call.

#### What was measured

The first two steps were to measure how often a structure repeats and count the
positions that change. The recorder computes a
[`StructureFingerprint`](../shell/crates/shell/src/spec.rs) as it builds the
description. The hash covers the structure but excludes payloads and
`CallbackId`s. `ScriptView::rebuild` compares consecutive fingerprints. The
Shell story displays `RuntimeMetrics::structure_repeats`, `structure_changes`,
and `structure_repeat_rate` live. The comparison is for measurement only. By the
time it runs, the builder has already done the work (problem 1).

The Shell story gets live updates from a market entity. Its board defaults to
10 rows of six cells (`shell/crates/story/src/shell_story.rs`). In the recorded
run, all 40 quote updates produced the same structure as the previous render.
Only values changed, but the runtime rebuilt the entire description each time.

On a separate 40-row watchlist, a price update changed 80 of 1,045 positions
(`src/tests/structure.rs`). Half of the changes were prices and half were
handlers.

| Position | Count | Share |
| --- | ---: | ---: |
| Nodes | 361 | |
| Recorded operations | 684 | |
| Changed component payloads (prices) | 40 | 11.1% of nodes |
| Changed argument values | 0 | 0% of operations |
| Handlers registered on each render | 40 | 5.8% of operations |
| All changed positions | 80 | 7.7% of 1,045 |

Prices account for about 4% of all positions and handlers for another 4%. Each
handler still needs a fresh closure and a callback registration (problem 3). In
all, 7.7% of positions change and 92.3% (965) stay the same.

Computing the fingerprint had no measurable cost. Benchmark A on the 443-node
panel took 0.628 ms before and 0.623 ms after the change. Two or three hash
mixing steps per operation were within measurement noise, so the counter is
always on.

To measure filling alone, `src/tests/structure.rs` replays the watchlist into a
fresh arena using `push`, `push_op`, and `attach`. This measures the work of
reproducing the structure and filling slots without JavaScript, calls across the
bridge, or `Bridged` conversions. The timings use the same release build
settings, machine, and method as above.

| Operation | Time per build | Speedup over rebuilding |
| --- | ---: | ---: |
| Build a snapshot from script | 0.315 ms | |
| Replay the structure and fill the slots | 0.036 ms | 8.7× |
| Rebuild without the 40 `on_click` handlers | 0.292 ms | |
| Estimated cost of the handlers | 0.023 ms | |
| Fill and register handlers | 0.060 ms | 5.3× |

The 0.036 ms result is a lower bound on the cost because it excludes handlers.
Including them gives a more realistic estimate of about 5× rather than 30×.
Neither estimate includes selecting the template and variant. The proposed API
requires only a property lookup for selection, but that still costs time.

#### What a template costs to keep

Templates outlive individual renders. Hot reload re-evaluates the module,
discards the closure's cached id, and runs discovery again. Without cleanup the
store would retain another arena per `template(...)` call site on every reload.

A template keeps the `ApplicationGeneration` of the script that defined it.
`release_application_generation` retires the application's templates along with
its callbacks and tasks. It frees each template's arena but keeps the empty slot
in the store. A template id is an index and a closure in a loaded module may
still hold it. Using a retired id reports an error rather than returning another
application's structure.

None of these caches accumulates live descriptions over time. A live view keeps
up to two snapshots (§8.4). Dropping the view releases those snapshots. Each
snapshot releases its callbacks, and each application generation releases its
templates.

#### What that licenses, and what it does not

On the watchlist with one button per row, handlers accounted for half the
positions that needed updating. Allocating closures and registering handlers
took 7% of the rebuild time and 38% of the estimated fill time. A panel with
fewer handlers per row should benefit more. A panel made up mostly of controls
should benefit less.

The repeated structure makes templates worth considering, but they can't
eliminate the entire cost of `C_op`. Before exposing a public API, measure how
often the structure repeats in the larger, more varied Longbridge terminal.

#### What was built, and what it turned out to be worth

The implementation in `engine/quickjs/template.rs` uses `SpecArena::graft` and
`write_slot`. The first call runs the body once with sentinels to find the
slots. Each call copies the structure and fills those slots.

`src/tests/template.rs` checks that a filled template produces a description
identical byte for byte to the equivalent builder chain. The tests also check
five cases the runtime rejects:

- Computing a new value from an argument
- Registering an inline handler
- Declaring a parameter that fills no slot
- Nesting templates
- Using a slot in an unsupported position

The explicit template was 3.5× faster than the builder chain for the same 40-row
watchlist:

|               |    Per build |
| ------------- | -----------: |
| Builder chain | **0.310 ms** |
| Template      | **0.090 ms** |

The measured speedup was below the estimated 5.3×. The estimate omitted the
JavaScript function call, its argument array, and one call across the bridge per
argument.

An automatic wrapper would spare panel authors the choice of two ways to
describe one interface. It would need to fall back to ordinary builder code
whenever a sentinel is read but doesn't appear in the recorded description. A
branch can consume an argument without recording it. A computation can trigger
an error on coercion. Both cases require a fallback.

The benchmark used helpers modeled on the Shell story's `ui.js`. Only the first
group was eligible for automatic conversion.

| Helper | Can a wrapper use a template? |
| --- | --- |
| `title`, `label`, `muted`, and `rule` | Yes. The builder gets the varying value directly. |
| `cell(width, options)`, `watchMarker(watched)`, and `action(…, {primary})` | No. An argument selects a structure through a ternary or `when`. |
| `quoteRow(quote, onClick, cx)` | No. ``Button.new(`quote-${quote.symbol}`)`` computes a string from an argument. |

The synthetic board in `shell/crates/shell/src/tests/template.rs` has 20 rows
of six cells each. The benchmark estimates how much a wrapper could save by
using handwritten templates for the eligible helpers.

| Implementation | Time per build |
| --- | ---: |
| Plain helper functions | 0.339 ms |
| Templates for eligible helpers | 0.272 ms |

The potential automatic speedup on this board was only 1.25×. Ordinary
presentation code frequently interpolates strings and branches on arguments. A
template can't represent either operation. Getting a roughly threefold speedup
would require authors to annotate hot paths by writing explicit templates. The
shell therefore keeps templates internal.

Reusing work in the recorder alone saved less. The largest single check a
rebuild with the same structure could skip was eager validation with
`style::apply_param`. Removing it entirely reduced benchmark A from 0.628 ms to
0.573 ms (8%). Of the 140 ns per recorded call, roughly 90 ns went to the
interpreter and the call into Rust (§20.6). Changes to the Rust recorder can't
recover that time while JavaScript builds the description.

#### Where that leaves it

Tests can use `globalThis.__template` to compare later implementations with
these results. A virtual list is a good candidate for automatic conversion.
The runtime calls the item renderer twice per frame per list during layout and
prepaint. It controls that loop and could reuse a row template every frame.

A template body can't call another template. Passing an outer sentinel to an
inner slot during discovery would let a panel template compose row templates.
That change alone wouldn't improve the 1.25× result because string
interpolation would still prevent automatic conversion.

#### What is left to do, in order

1. Discover row templates inside the virtual list. Use the fallback rule above
   to avoid requiring script changes.
2. Allow nested templates if composing a whole panel becomes worthwhile. The
   1.25× result doesn't justify it yet.
3. Before investing further, repeat the counts on the terminal and report the
   results alongside those for the Shell story.

### 20.8 Start-up

The startup targets are still unmeasured:

- Under 2 ms to create the VM and apply the sandbox restrictions
- Under 5 ms to register globals, including the reflection table
- Under 1 ms to install the palette

Measure the prelude first. It creates roughly 3,200 JavaScript closures once at
startup. If that proves expensive, the runtime could cache the prototype as
QuickJS bytecode or define methods on first use. Deferring the work increases
`C_op`, so the startup savings would need to justify it.

---

## 21. Errors, Diagnostics, and Hot Reload

### 21.1 Failure is recoverable

When Rust calls a script, the engine catches exceptions at the call boundary.
For a QuickJS `Exception`, `describe` combines the message with the script's
stack trace when available. The host gets an `anyhow::Error` and needs no
knowledge of the VM's error types.

If the application fails to load, the window still opens and explains what
happened. The user may never see the terminal. The same error screen replaces a
view whose first render fails. If a later render fails, the view shows a banner
over the last good snapshot and keeps its scroll position and focus.

The error screen in `runtime.rs` has a heading, the message and stack trace, one
line on how to recover, and a button to copy the details for pasting elsewhere.
Three choices keep the message easy to read:

- Colors come from the same semantic tokens as the rest of the application.
  Hardcoded red would be unreadable in many themes.
- Only a thin line uses `destructive`. More emphasis would distract from the
  message.
- The screen has square corners because it fills the window rather than floating
  above the content.

When an event handler fails, the runtime logs the error and leaves the state
alone. The promise adoption hook reports unhandled rejections the same way
(§12.2). They would otherwise go unreported. Event errors don't yet trigger a
toast. The host in `host.rs` installs a `tracing` subscriber before starting the
runtime because a host without one loses these messages.

The shell doesn't compile JSX or TypeScript. Line numbers in errors refer
directly to the source, so there's no need for source maps.

### 21.2 Hot reload

```text
a source file changes → debounce 200 ms → re-evaluate the module →
construct a new view instance → swap the object in and notify
```

On each reload, `ShellRuntime::watch` evaluates the module and constructs a view
instance before replacing the live script object. Either step can throw. If a
save introduces a syntax error or construction fails, the reload returns the
error to the caller and the previous view keeps running. The watcher logs the
error and can show it in a toast.

The host keeps the same entity, window, focus, and element identities. Only the
script object changes.

QuickJS caches evaluated modules by name and can't unload an ES module.
Re-evaluating `main.js` alone would miss edits to imported files. Each
`load_app` increments a generation counter. The loader appends `?v=N` to the
name of each resolved source module, including the entry point. QuickJS sees
new names and reads every module again.

The cache keeps old generations until the runtime shuts down. This leak affects
development reloads. The engine could instead discard and rebuild the whole
context, but it doesn't yet do so.

A reload starts with the state the new constructor sets. The proposed fix is
to restore state just before the swap. Using the same `serialize()` and
`deserialize()` calls as layout persistence would exercise them on every save
without a second mechanism for saving state.

`SourceWatcher` polls every 250 ms to avoid a dependency on `notify`. For a
typical application with a handful of source files, each poll costs one `stat`
per file. The walk stops at depth 8 or 4,096 files so a large tree of symlinks
or vendored sources can't make a poll unbounded.

The watcher compares the newest modification time, file count, and total bytes.
Each can catch a change the others miss. A change that preserves all three goes
undetected. Swapping two filenames is one example.

An event-based watcher using `notify` could detect renames in milliseconds
instead of waiting up to a poll interval for changes. Its cost wouldn't scale
with the file count. Replacing the detector would leave the public
`ShellRuntime::watch` lifecycle unchanged.

### 21.3 Checking, declarations, and DevTools

`gpui-shell check <directory>` loads the application in a real but hidden
window. The script API is dynamic, so the command runs the script to build the
description and materializes the eager native elements once. It exits with 0 on
success or 1 on a load, render, or component materialization error. Add
`--print-spec` to print the description tree.

The check catches syntax errors, unresolved imports, a missing or malformed
default export, incorrect style argument types, and elements used twice. For an
unknown style method it suggests a correction. The check stops short of a full
frame. It skips layout, paint, deferred slots, nested view renders, and later
states reached through interaction or asynchronous work.

Run `gpui-shell types <directory>` to generate `sitka-gpui.d.ts` (§14.4). An
editor can then catch some mistakes before the script runs.

The proposed DevTools panel would use the script API to show VM memory use,
live views, the persistent handle count, node count and duration for the last
frame, style table hits, and error history. Its REPL would use the `Eval`
intrinsic available in development mode (§19.4).

---

## 22. Testing

### 22.1 Description snapshots, with no GPU

A script builds a `SpecArena` that contains only data. Tests can inspect the
structure in a GPUI test window without painting a frame:

```rust,ignore
let tree = runtime.render_to_spec(&object, None, window, cx)?;
assert!(tree.contains("Button \"increment\""));
```

Use `render_to_spec` to run the script and see what it produces. To check what a
view already shows, use `RenderSnapshot::debug_tree`. It reads the existing
description without entering the VM. Running the script again for that check
would test a different sequence of calls from the one used in production.

Description snapshots are the main way to catch regressions in the script layer.
This is one benefit of storing descriptions instead of a retained tree (§8.2).

### 22.2 Sandbox escape tests

The tests in `engine/quickjs/sandbox.rs` check that scripts can't compile source
with `eval` or any of seven uses of function constructors, including the
constructors on function prototypes. They also check writes to frozen
prototypes, calls to `process.run` and `process.exit` without grants, and
attempts to catch an interrupt (§19.3).

`engine/quickjs/host.rs` tests reads outside the granted root, reads without a
grant, and local storage calls without the capability. It also checks that
clipboard errors name the missing permission to read or write. The denial
messages tell the caller what to fix, so the tests check the wording as well as
the refusal.

Two assertions guard against changes to the build:

- The `std` and `os` globals must be absent. `quickjs-jit-sys` omits
  `quickjs-libc` from the build.
- Dynamic `import()` must remain callable for lazy loading. The resolver
  restricts what it can load.

### 22.3 The render-frequency regression suite

A misplaced `arena.reset()` or an unconditional rebuild could make every repaint
run the script again. The first symptom might be a drop in an application's
frame rate. The tests in `src/tests/snapshot.rs` check the invariants in §8.4
directly by counting calls to the script's `render` method. Counts include the
initial render.

| Test | Expected result |
| --- | --- |
| First render and 64 repaints of a clean view | One script render in 65 frames (invariants 1–3). |
| One `on_change` followed by a frame | Two renders. `notify` causes one rebuild. |
| Three events followed by one frame | Two renders. The script receives all three events. GPUI coalesces the repaints without a second scheduler. |
| Dispatch to a handler 32 frames later | The handler still runs (invariant 7). |
| A render throws | The view keeps the previous description (invariant 8). |
| 16 frames after a failed render | The runtime doesn't retry the script on each frame. |
| One of two views on a shared runtime rebuilds | The other view's handlers still work. |
| The palette changes | The view rebuilds because the snapshot contains resolved tokens. |
| Rust calls `cx.notify()` and then `refresh` | The first call repaints. The second runs the script again. |

The tests read `script_renders` and `materializations` from
`runtime.metrics().read()`. The metrics include the time spent on each
operation. Hosts can use `ShellRuntime::read_metrics()` to get the same
counters.

The Shell story shows both rates live as its quote board updates every 50 ms. An
end-to-end test in `shell/crates/story/src/shell_story.rs` compares quote
updates with repaints at that interval through a native module and a real
script. Benchmark C in `src/tests/benchmark.rs` (§20.3) checks the same
distinction in a release build with a realistic node count.

`src/tests/render.rs` tests the full protocol. It checks the counter's
description, an element added to two parents, a suggestion for a mistyped style
name, input events, and reloads. It also checks that a real paint completes
without a panic.

### 22.4 JavaScript host-API integration tests

The integration tests load JavaScript modules, create `ScriptView` entities, and
drive the GPUI event loop. For async calls they check the snapshot the script
publishes after the promise settles.

The tests in `src/tests/` cover these cases:

- `fs.rs` tests filesystem calls and flushing the store.
- `standard_runtime.rs` runs the LLRT buffer, path, URL, crypto, and compression
  modules in the shell VM through `quickjs-jit-stdlib`. It checks bare module
  names, rejection of `node:` aliases, and removal of the old `gpui.fs` and
  `gpui.process` exports.
- `process.rs` tests successful launches, nonzero exit status, spawn failure,
  capture of both output streams, and rejection of oversized output. The
  cross-platform test checks denial, environment filtering, and `nextTick`. It
  also checks that scripts can't send signals or change process identity.
- `network.rs` and `http_request.rs` use local servers so the tests don't depend
  on the public Internet. They check HTTP and TCP success, denial by default,
  authorization of each redirect, response and socket size limits, and two
  simultaneous runtime policies. WebSocket tests cover the handshake, header
  filtering, text and binary messages, and concurrent operations while a read is
  pending.
- `host_api.rs` tests reading and writing the clipboard, canceling a timer, and
  calling a native module registered by the host. An async context must still
  reach its own view after `await`.

The plugin integration test follows a manifest declaration into the `Policy`,
starts async work from `init`, and checks filesystem access under that policy.
The test also checks that the final view gets notified. A manual call to
`render_to_spec` after the promise settles would hide a lost owner or a missed
`cx.notify()`. The view needs an owner before `init` runs, so the runtime
constructs the script object, creates the entity, and only then initializes the
view (§6.5).

### 22.5 Interaction tests

Tests in `engine/quickjs/overlay.rs` and `root.rs` use `TestAppContext` and
`VisualTestContext` directly. They open and stack dialogs, close one layer at a
time with Escape, and check that each close restores focus. Other cases cover
replacing a sheet, drawing every layer together, dismissing and timing out
toasts, and rejecting overlay changes during render. These tests catch duplicate
element ids and missing hitboxes.

### 22.6 Relation to the repository's testing rules

The [testing rules](../CONTRIBUTING.md#run-the-tests) call for testing complex
behavior rather than presentation dimensions. The shell tests cover call scope
validity, arena reuse errors, the snapshot lifecycle, render frequency, and
callback lifetimes. They also check value conversions, a nonempty style table,
sandbox restrictions, overlay order and focus, and task ownership and
cancellation.

### 22.7 CI split

The shell has its own workspace. The main OS matrix doesn't rerun the relatively
expensive QuickJS and LLRT suite. Two jobs test `gpui-shell` directly:

- GPUI Shell Core runs on Linux. Its first pass skips the Standard Runtime,
  filesystem, process, network, and benchmark groups. It then runs the
  benchmarks separately in release mode, runs the doc tests, and checks the
  crate with Clippy.
- GPUI Shell Standard Runtime runs the JavaScript integration tests on macOS,
  Linux, and Windows. It includes the Standard Runtime, filesystem, process,
  network, render, snapshot, host API, and HTTP request groups. Network tests
  use only loopback servers.

Separate jobs cover the component bindings and the Shell story. To run the same
checks locally, use the commands in `.github/workflows/ci.yml`. Add a black-box
JavaScript test to the Standard Runtime job for each new Standard Runtime API.
Tests for rendering, scheduling, or the bridge belong in the core job.

---

## 23. Running an Application

```text
gpui-shell <directory> [--watch] [--dev]
gpui-shell check <directory> [--print-spec]
gpui-shell types <directory>
gpui-shell --help | --version
```

To run an application, the command parses the arguments, installs a log sink,
starts one runtime, and opens one window. Pass `--watch` or `--dev` to watch the
sources for changes. If the initial load fails, there's no view to reload. Fix
the error and restart the command to enable watching.

Pass the application root or the `main.js` inside it. If you pass the parent
directory by mistake, the error explains what the resolver expected and lists
any application directories it found one level down.

The command reports unknown flags instead of treating them as paths. A typo in
`--watch` would otherwise produce an error about a missing `main.js`. The parser
handles `--help` and `--version` first so you can still get help if another flag
is wrong. Usage errors exit with 2. If the runtime fails to start, the command
exits with 1.

The command stores data for each application under the user's data directory.
The application directory is often a Git checkout, may be read-only, and isn't
where users expect to find their data. The store path is
`<data home>/gpui-shell/apps/<directory name>-<16 hex digits>/store.json`.

The sanitized directory name makes the folder recognizable. The 16 digits are an
FNV-1a hash of the application's canonical root path. The hash distinguishes
directories with the same name, including two checkouts of one application. It
isn't a security boundary. For installed plugins, the plugin manager uses the
manifest `id` instead of the path so an upgrade can move the plugin without
losing its data.

A nonempty `XDG_DATA_HOME` sets `<data home>`. Otherwise the default is
`~/Library/Application Support` on macOS, `%APPDATA%` on Windows, and
`~/.local/share` elsewhere.

Imports and assets use different base paths:

- `import "./counter.js"` resolves relative to the importing file, as in other
  JavaScript module systems.
- `svg("icons/check.svg")` resolves relative to the application root, like a
  file in a web application's public directory. The runtime can't tell which
  module called `svg`. It serves assets only from the application directory and
  checks for traversal outside it, as the module resolver does for source files.

GPUI may request assets it never uses, so a missing asset doesn't fail the
frame. To help track down missing icons, the runtime logs the exact path it
tried. It suppresses repeat warnings for the last 256 distinct paths per thread.

An asset can contain at most 16 MiB. A directory walk stops at 10,000 entries or
1 MiB of UTF-8 name bytes.

Set `shell-version` in the manifest to the oldest compatible `gpui-shell`
release. The runtime must be at least that new. Omit the field to accept the
current runtime. The loader checks the version before executing the entry module
so a mismatch fails at load time rather than while the interface is running.

The manifest and version number don't identify the engine. The same release must
provide the same capabilities and behavior under either engine.

The shell has no application packaging or distribution format yet. The proposed
format pairs a `.tar.zst` archive of script sources with an `index.json` file.
The archive would omit generated dependency trees. A static file server or Git
repository could host both files. The installer would take a URL and check the
signature and checksum. A dedicated registry would only be worth running once
there are enough plugins to need one.

---

## 24. Alternatives, and Why They Stay Rejected

| Alternative | Why the shell doesn't use it |
| --- | --- |
| A second engine such as LuaJIT | An unused fallback falls behind. The Lua engine lacked basic controls, state styles, accessibility labels, scheduling, host APIs, sandboxing, and overlays. The engine boundary still keeps VM types out of most of the crate. |
| WebAssembly component model | Serializing every call would be expensive for frequent, fine-grained UI operations. It also requires a large toolchain and makes debugging harder. |
| Node.js or Deno | The size, native dependencies, and process model don't suit an embedded runtime on the main thread. VS Code uses a separate extension process. |
| A Rust scripting language such as Rhai, Steel, or Koto | Authors would have to learn another language with a small ecosystem and few examples for code generators to learn from. |
| Rust dynamic libraries | Plugins would still need to compile, with neither a stable ABI nor a sandbox (§2.1). |
| Rust hot reload | Faster compilation doesn't solve plugin distribution or third-party extension. Preserving state is fragile. |
| A UI DSL or JSX | A DSL needs its own parser, diagnostics, editor support, and versioning. JSX adds a compilation step between saving and seeing the result (§5.3). |
| Object literals for elements | A second syntax would describe exactly the same elements as builder chains (§8.2). |
| Automatic dependency tracking | Authors would have to learn a second model alongside GPUI's explicit `notify`. Each render would also pay for `Proxy` access (§11.2). |

---

## 25. Standing Risks

| Risk | Impact | Status |
| --- | --- | --- |
| Calls across the bridge exceed the budget | Contained | Styling base components takes more operations per node, and scripts can't batch styles. The 443-node benchmark met its budget (§20.3). Snapshots keep this cost off the frame budget (§8.4). Options if it grows include specialized calls, subtree memoization, virtualization, and smaller views. |
| Every repaint runs the script | Fatal | Rebuilding the description on every frame could cause a drop in frame rate that's hard to catch by inspection. Benchmark C and `src/tests/snapshot.rs` check the snapshot lifecycle (§8.4 and §20.3). |
| Scripts produce inconsistent interfaces | High | Authors can use the default palette, follow `examples/js_todolist/ui.js`, or use the `gpui-component` catalog (§14.6). A preset module is still under consideration (§13.4). |
| Bindings fall behind the Rust API | High | Reflection tracks no-argument styles. Tests compare the component inventory with public exports and registered descriptors. The hand-written base bindings still lack a general check against Rust (§14.5). |
| A continuation resumes in another runtime | Fatal | Several VMs can share a UI thread, so a global lookup after `await` could select the wrong VM and policy. Each task keeps a `Weak<ShellRuntime>`, a `Policy`, and a weak reference to its view. Shutdown cancels only that runtime's tasks. Scheduler and failed-render tests cover both cases (§12.3). |
| Cycles between Rust and JavaScript leak memory | Medium | Render callbacks expire with the snapshot and longer-lived callbacks with their owners (§7.4). Each runtime drops its `EntityStore` and releases persistent values before dropping QuickJS. Module registries belong to the `Policy`. |
| A symlink leads outside a filesystem grant | Fatal | The resolver returns an open directory handle. Each operation uses that handle through `cap-std` (§17.1). A string comparison misses symlinks, and canonicalizing a path before use cannot protect against a later change. The test `a_symlink_planted_after_the_check_is_still_refused` covers that case. |
| A script escapes the sandbox | High | The build omits `quickjs-libc`. By default the sandbox freezes prototypes and blocks compiler access in JavaScript. It doesn't remove the `Eval` intrinsic (§19.1). The sandbox tests cover these restrictions and the diagnostics for denied calls. |
| Generated code expects Node.js or a browser | Medium | Stubs identify a replacement or a required capability. The declarations in `sitka-gpui.d.ts` let editors flag unsupported calls. Core doesn't aim to provide a full browser or Node.js standard library (§3 and §19.1). |
| Two plugins need different permissions at the same time | High | Each call frame carries the owning plugin's `Policy`. The grant survives `await` (§18.3). |
| Interned panel names accumulate | Low | Each distinct application and panel pair costs tens of bytes for an `&'static str`. The number of names depends on the applications loaded and panels registered. Names remain allocated after unload because a saved layout can still refer to them (§15). |

---

## 26. What Is Built and What Is Not

### Built and reachable from script

The shell uses QuickJS. A build without a scripting engine fails at compile
time. The script API includes:

- Views and events. A script builds a single-use element tree in a `SpecArena`.
  The resulting `RenderSnapshot` can outlive a frame. Rust resolves inherited
  text colors and materializes the elements. The call scope distinguishes four
  phases and checks generations. Dispatch also checks callback generations.
  Retained state such as `InputState` uses handles and subscriptions owned by
  the store.
- Styles and motion. The shell reflects no-argument styles and adds nine font
  weight helpers and 59 methods that take arguments. Two prototypes and
  Levenshtein distance help diagnose unknown methods. Scripts can style hover,
  active, and focus states. Native transitions and springs animate opacity and
  pixel geometry without per-frame script callbacks.
- Themes. The CLI ships light and dark palettes. Read the deeply immutable
  snapshot with `cx.theme()`. To switch themes, import `set_theme` from
  `gpui-base` (§13.3).
- Components. The base bindings include `Link`. The host opens the absolute HTTP
  or HTTPS URL passed to `.href(...)`. Hosts can also install the
  `gpui-component` catalog through `gpui-component-shell` (§14.7).
- Docking. `DockArea` and `dock_area` expose retained state and rendering.
  Scripts can register panels, save and restore layouts, and draw the dock
  controls (§15). Rust interns panel names, registers panels for layout
  restoration, and converts renderer contexts to JSON. `ScriptDockSkin`
  implements `DockAreaRenderer` and `TabGroupRenderer` and delegates drawing
  to `DockChrome`.
- Overlays. The global `window` gives scripts access to `ShellRoot`'s dialog
  stack, single sheet, and toast stack. The root handles focus restoration and
  Tab navigation.
- Async work. The runtime bridges promises to GPUI tasks, drains the job queue,
  and reports unhandled rejections. Scripts can use `cx.spawn`, `cx.sleep`,
  `cx.timer.after`, and `cx.timer.every`. Tasks keep their original runtime and
  policy and are canceled with their owner. Initialization waits until the final
  `ScriptView` exists.
- System access. Grants control asynchronous file operations, persistent
  storage, the clipboard, processes, scoped HTTP, TCP, and WebSockets. Each
  redirect requires authorization. The WebSocket actor bounds text and binary
  traffic (§17.2). A new `Capabilities` grants nothing. Manifest defaults and
  local CLI grants differ (§18). Scripts import host-registered functions as ES
  modules (§17.6).

The shell checks `shell-version` before loading a script. The sandbox confines
modules, restricts compilation, freezes prototypes by default, stubs unsupported
globals, and limits execution time and memory (§19). Reloads invalidate source
modules by generation. The CLI can check an application and generate
`sitka-gpui.d.ts` from the dispatch tables (§21.3).

### Built in Rust, with no engine binding above it

Hosts manage discovery and plugin lifetimes (§18). The shell parses manifests
and generates a schema. `PluginManager` discovers, loads, and unloads plugins by
id. Each plugin has its own policy, capabilities, and data directory. The CLI
and `ShellRuntime::load` can read one application's manifest directly without
discovery. Integration tests cover direct loading and async initialization under
a manifest policy.

### Not built

- Subtree memoization, including the proposed `gpui.memo`. The template cache is
  internal. `RuntimeMetrics` reports how often structures repeat (§20.7).
- Base bindings for `Tree`, the higher-level `List`, the `Calendar` element, the
  parts of `AlertDialog`, and `ColorPicker`. Base exposes `CalendarState`
  (§14.2). The separate `gpui-component` catalog has its own bindings.
- Style rules for checked, selected, and disabled states with base's precedence
  rules, and a preset module.
- Script-created windows and multi-window applications.
- A general registry for commands, keymaps, panels, and themes. Scripts can
  already install key bindings at run time (§10.6) and register panels with
  `DockArea.register_panel` (§15).
- Permission prompts, saved user decisions, and renewed approval after upgrades.
  Hosts can already set policies (§18).
- A binding table for built-in base components and a comparison with rustdoc
  JSON (§14.5).
- Packaging and distribution, removal of the `Eval` intrinsic, DevTools,
  `gc_stats`, and state restoration on reload.

The shell also omits general drag-and-drop bindings. The application examples in
`crates/story/src` call `.on_drag` and `.on_drop` once each, compared with 103
calls to `.on_action`. The 12 calls to `.on_drag` and `.on_drop` in
`crates/component/src` are in the table and dock implementations and a list
item test.

---

## 27. Open Questions

1. What belongs in a preset module? Authors shouldn't have to style every button
   from scratch, but a large preset could become a third visual system (§13.4).
   The button, icon button, checkbox, field, label, surface, and empty state in
   `examples/js_todolist/ui.js` are a starting point. Each engine would need its
   own implementation.

2. Should `ShellRoot` delegate overlays to `Root`? The component catalog already
   puts `ShellRoot` inside `Root`. Sharing dialog, sheet, and notification
   stacks would have to preserve per-dialog dismissal options, a backdrop for
   the top dialog only, and the ability to veto Enter.

3. Should plugins be able to import each other's modules? This would require
   version resolution, load ordering, and cycle handling. Scripts can share
   modules within a plugin.

4. Should windows share a VM? One VM makes sharing state easy. A VM per window
   gives better isolation but requires synchronization. The current design
   assumes a shared VM and freezes built-in prototypes on that basis (§19.1).
   The host opens only one window, so this assumption is untested.

5. How much of `Editor` should scripts control? The component catalog exposes
   initial text, an optional language (Rust or JSON), and a read-only setting.
   The full LSP, folding, and highlighting interfaces remain out of scope
   (§14.2).

6. Who should draw plugin settings? A plugin could draw its own for flexibility.
   The current preference is a consistent host interface based on a schema the
   plugin would supply through `gpui.register_settings(schema)`.

7. Which compatibility APIs belong in the shell? The proposed rule is to support
   exact matches and reject approximations. For example, `console` uses the
   host's logger, but `setTimeout` throws and suggests `cx.timer.after`. The
   shell provides `fetch` subject to network permissions (§17.2). Scripts can
   import `URL` from `url` and `randomUUID` from `crypto`.

8. When would another engine justify its cost? A platform or embedder that
   QuickJS can't support would be a reason. A faster benchmark alone wouldn't,
   because a repaint needn't rebuild the description (§8.4).

9. Is the engine boundary still useful? Measurements favored QuickJS. Even with
   one engine, keeping the rest of the runtime independent of VM types makes it
   easier to change the implementation.

---

## 28. Appendices

### Appendix A: A worked example

`examples/js_todolist` shows how retained input state, controlled checkboxes, a
dialog, a toast, and persistent storage work together. The current filter
survives every change to the list. A test in `src/tests/render.rs` loads and
renders the application used in the quickstart.

The example has four JavaScript modules:

- `main.js` defines the view and handles edits.
- `ui.js` styles the controls.
- `storage.js` loads and saves the list when the host grants storage access.
- `confirm.js` builds the confirmation dialog.

This shortened version of `main.js` shows how to handle input and render rows.
The full example also defines `composer` and `row`, assigns item ids, applies
the filter, and saves edits.

```js
import { View } from "sitka-gpui";
import { h_flex, v_flex, InputState } from "gpui-base";

export default class TodoList extends View {
  init() {
    this.draft = InputState.new({ placeholder: "What needs doing?" });
    // Enter submits the draft. The Add button does the same for pointer users.
    this.draft.on("submit", (_event, cx) => this.add(cx));
    this.items = [];
    this.filter = "all";
  }

  add(cx) {
    const caption = this.draft.value().trim();
    if (caption === "") return;
    this.items = [...this.items, { caption, done: false }];
    this.draft.set_value("");
    cx.notify();
  }

  render(cx) {
    return v_flex()
      .size_full()
      .bg(cx.theme().colors.background)
      .p(24)
      .gap(16)
      .child(this.composer(cx))
      .children(this.items.map((item) => this.row(item, cx)));
  }
}
```

The submit handler is an arrow function so `this` still refers to the view
(§10.1). The `children` method takes an array, so `map` can turn each item into
a row.

Use `when(condition, fn)` to keep conditional styles in the builder chain. This
follows the [coding guides](../skills/sitka-gpui/references/coding-guides.md)
without a temporary variable or a series of `if` statements:

```js
label(item.caption, cx).when(item.done, (el) =>
  el.text_color(cx.theme().colors.muted_foreground).line_through(),
);
```

Bound methods keep their Rust names, including `items_center` and `on_change`
(§6.4). The application's own methods follow JavaScript conventions. Examples
include `visible`, `setFilter`, and `clearCompleted`.

Handle a missing capability where you use it. The caller doesn't need to check
permissions before every save. If `localStorage.setItem` throws, `storage.js`
catches the error and returns `false`. The interface shows “Not saved” and the
list stays usable:

```js
export function save(items) {
  try {
    localStorage.setItem(KEY, JSON.stringify(items));
    return true;
  } catch (error) {
    console.warn(`todolist: could not save (${error.message})`);
    return false;
  }
}
```

`confirmClear` returns a function that builds the dialog each time it draws. It
captures the count, the context, and the confirmation callback:

```js
window.open_dialog(confirmClear(count, cx, onConfirm));
```

### Appendix B: Crate layout

```text
shell/crates/shell/           # gpui-shell uses gpui-base without gpui-component
  Cargo.toml                  # features: quickjs (default)
  src/
    lib.rs                    # init, capability and storage APIs, and exports
    engine/                   # engine boundary
      mod.rs                  # contract, feature checks, and forwarding
      quickjs/
        mod.rs                # prelude, dispatch, resolver, and callbacks
        host.rs               # files, storage, clipboard, and logging
        scheduler.rs          # promises, timers, task owners, and job queue
        sandbox.rs            # language restrictions, process API, and limits
        overlay.rs            # dialogs, sheets, and toasts on window
        entity_api.rs         # retained state bindings
        host_modules.rs       # imports and host value conversions
        theme_api.rs          # cx.theme() and set_theme
    scope.rs                  # CallScopeGuard and ScopePhase
    snapshot.rs               # RenderSnapshot across frames
    metrics.rs                # render and materialization counts and timings
    spec.rs                   # SpecArena, SpecNode, and SpecOp
    materialize.rs            # Rust elements from a reusable snapshot
    style.rs                  # reflection, 59 argument styles, and suggestions
    theme_tokens.rs           # theme snapshots and token names
    value.rs                  # Bridged and coercions for colors and lengths
    error.rs                  # ShellError
    capability.rs             # Capabilities, path resolution, and denials
    entities.rs               # per-runtime EntityStore and handles
    runtime.rs                # CallbackArena<T>, root lookup, and error screen
    root.rs                   # ShellRoot
    dock.rs                   # ScriptPanel, ScriptDockSkin, and registration
    host_modules.rs           # HostModule and the host module registry
    plugin.rs                 # manifests, discovery, policy, and lifetimes
    view.rs                   # ScriptView snapshot ownership and invalidation
    assets.rs                 # application-directory asset source
    watch.rs                  # source watching and in-place reload
    typings.rs                # sitka-gpui.d.ts generation
    bin/gpui-shell.rs         # run, check, and types
    default-tokens.json       # the CLI host's light and dark palettes
    tests/
      render.rs               # end-to-end description tests
      snapshot.rs             # the render-frequency invariants (§22.3)
      benchmark.rs            # rendering, materialization, and repainting
      fs.rs                   # async file and storage calls from ScriptView
      process.rs              # subprocess promises and limits in ScriptView
      host_api.rs             # clipboard, timer cancellation, and host modules
examples/js_todolist/         # the reference application
```

### Appendix C: Naming

The shell follows the naming rules in
[CONTRIBUTING.md](../CONTRIBUTING.md#code-style) and
[Architecture](ARCHITECTURE.md#public-data-types-across-the-seam).

- Name the type directly. Use `ScopePhase`, `ExecuteGrant`, and `SpecOp` rather
  than `ScopeKind`, `CapabilityKind`, and `SpecOpKind`.
- Give public types that cross the engine boundary private fields and a builder.
  This lets you add fields to types such as `Capabilities`, `DialogOptions`, and
  `ToastRequest` without breaking callers.
- If every field is a boolean, name setters after the field and prefix getters
  with `is_` or `has_`. For example, `DialogOptions` has `escape_dismissable`
  and `is_escape_dismissable`.
- For other builders, prefix setters with `with_` as in
  `ToastRequest::with_description`. `Capabilities` is an exception. Its setters
  include `read_roots`, `execute`, `storage`, and `clipboard_read`.
- Spell out `Context` in names such as `PanelBuildContext` and
  `TabGroupContext`. Reserve `cx` for GPUI's `App`, `Context<T>`, and `AsyncApp`
  and for the corresponding script object.
- Keep language names out of Rust types above the engine boundary. Use
  `ScriptView`, `ScriptPanel`, and `ScriptDockSkin` rather than names like
  `JsView`. Inside the engine, types can name the language.
- Keep Rust's snake_case method names in script bindings (§6.4). For your own
  methods, follow the conventions of the language you're writing in.
- Namespace script contributions by shell rather than engine. The panel name in
  `dock.rs` is `shell:<application>/<panel>` (§15). The invalid-id error in
  `plugin.rs` still says `script:<id>/<panel>`, but the dock uses `shell:`.

In module documentation under `shell/crates/shell/src`, use “script” for code
that can run under any engine. Reserve “QuickJS” for `engine/quickjs`.
