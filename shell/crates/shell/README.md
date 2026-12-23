# gpui-shell

Use `gpui-shell` to extend a Rust GPUI application with JavaScript plugins.
Once you ship the host, contributors can add a panel, a side tool, or business
logic without forking, rebuilding, or redistributing the application. The host
loads the scripts in its own process.

You can also write a whole application in JavaScript. To develop a plugin, run
it as a standalone application first, then mount it in the host.

The script composes the interface and controls its appearance and behavior.
The Rust host uses [`gpui-base`](../../../crates/base/README.md) for layout,
rendering, input, and access to the system. It turns the script's description
into native GPUI elements on each frame and uses the same GPU renderer as a Rust
application. Unlike Electron or Tauri, `gpui-shell` uses no browser engine or
WebView. There's no DOM, HTML, CSS, or Node.js.

The API is experimental (milestone M0). Scripts can contribute dockable panels
and draw the dock's controls. Rust hosts can use `gpui_shell::dock`. Scripts
have `DockArea`, `dock_area(...)`, and `DockArea.register_panel`. The rest of
the contribution registry is incomplete, and the CLI doesn't use `PluginManager`
yet. For now, the standalone application is the only complete workflow.

## Styling Base controls

Base controls are unstyled by design. In Rust, `Button::new("save")` has no
padding, background, corner radius, or size. Its JavaScript equivalent,
`Button.new("save")`, draws only its children until you style it.

```js
function saveButton(cx) {

  // Activation, focus, and disabled state work even without styling.
  Button.new("plain-save").on_click(save).child("Save");

  // The script sets the button's appearance.
  return Button.new("save")
    .h(32)
    .px(14)
    .items_center()
    .justify_center()
    .text_sm()
    .bg(cx.theme().colors.primary)
    .text_color(cx.theme().colors.primary_foreground)
    .rounded(6)
    .on_click(save)
    .child("Save");
}
```

As in Rust, you can use `gpui-base` directly or choose `gpui-component` for
prestyled controls. The bare `gpui-shell` host gives you Base controls and
semantic color tokens. You decide where to use each color.

For prestyled controls, use the `gpui-component-shell` host and import the
`gpui-component` script module. Run
`cargo run --manifest-path shell/Cargo.toml -p gpui-component-shell -- examples/js_story`
to see the gallery.

## Quick Start

Run the bundled example from the repository root:

```bash
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- examples/js_todolist
```

The runtime loads `main.js` from the directory you specify. It creates one
instance of the default export and mounts it as the window's root view:

```js
// main.js
import { View, div } from "sitka-gpui";
import { v_flex, Button, InputState } from "gpui-base";

export default class Notes extends View {
  init() {
    this.draft = InputState.new({ placeholder: "What needs doing?" });
    this.draft.on("submit", (_event, cx) => this.add(cx));
    this.items = [];
  }

  add(cx) {
    const caption = this.draft.value().trim();
    if (caption === "") return;
    this.items = [...this.items, caption];
    this.draft.set_value("");
    cx.notify();
  }

  render(cx) {
    return v_flex()
      .size_full()
      .p(24)
      .gap(12)
      .bg(cx.theme().colors.background)
      .children(this.items.map((item) => div().text_color(cx.theme().colors.foreground).child(item)));
  }
}
```

The [complete example](../../../examples/js_todolist) includes retained input
state, controlled checkboxes, a confirmation dialog, a toast, and icons. It
stores data in memory if the host hasn't granted storage access.

For a larger application, see
[longbridge/longbridge-lite](https://github.com/longbridge/longbridge-lite).
It has its own Rust host and uses OAuth, a live WebSocket quote feed, a
virtualized watchlist, and retained nested views.

### Checking an application without running it

```bash
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- check examples/js_todolist    # exit 0 or 1
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- check examples/js_todolist --print-spec
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- types examples/js_todolist    # writes sitka-gpui.d.ts
```

`check` loads the application, builds its UI description, and creates the native
elements that can be built immediately in a hidden window. It exits with a
nonzero status if loading, rendering, or creating a registered component fails.
That includes invalid structured children and unsupported styles. Pass
`--print-spec` to print the description used to build the elements.

The check doesn't cover layout, painting, deferred slots, nested view renders,
later interactions, or asynchronous states.

Use `types` to generate TypeScript declarations from the runtime's registration
tables so your editor can catch invalid calls.

### Working on an application

```bash
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- examples/js_todolist --watch
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- examples/js_todolist --dev    # implies --watch
```

A reload reads every module again, including the entry module. If the new code
fails to load, the runtime reports the error and keeps the previous view open.

## Naming

Host methods keep their Rust `snake_case` names, such as `items_center`,
`on_click`, `gap_2`, and `text_sm`. The bindings for style methods that take no
arguments come from GPUI's reflection table. New methods in that table appear
in JavaScript under their Rust names.

Use camelCase for the variables, functions, classes, and object keys you define
in JavaScript. That way you can distinguish script calls from host calls.

## API Surface

Each script module exposes the API of the corresponding crate:

```js
import { View, div, svg, image } from "sitka-gpui";
import { h_flex, v_flex, Button, Link, Checkbox, Switch } from "gpui-base";
import { fps_monitor } from "gpui-fps";
```

| API | Form | Description |
| --- | --- | --- |
| `div()` | function | An element with no layout of its own |
| `h_flex()` / `v_flex()` | functions | A flex row or column |
| `.child("text")` | method | Adds a text element |
| `svg(path)` / `image(path)` | functions | A theme-tinted vector icon or a full-color application asset |
| `fps_monitor()` | function | The native `gpui-fps` performance display. It measures frames without requesting them. |
| `Button.new(id)` | type | An unstyled button with activation, focus, disabled state, and selected state |
| `Link.new(id)` | type | An external link. Set the target with `.href("https://…")`. |
| `Checkbox.new(id)` / `Switch.new(id)` | types | An unstyled, controlled toggle |
| `InputState.new(options)` / `Input.new(state)` | types | Retained text state and the input that displays it |
| `View` | class | Base class for all views. Export your root view subclass as the default. |
| `cx.open_url(url)` | `cx` method | Calls `App::open_url` to open the URL in the system browser |
| `cx.read_from_clipboard()` / `cx.write_to_clipboard(s)` | `cx` methods | Call `App::read_from_clipboard` and `App::write_to_clipboard` |
| `cx.focus_handle()` | `cx` method | Calls `App::focus_handle` to create a focus target the script can keep |
| `cx.spawn(body, opts?)` | `cx` method | Calls `App::spawn`. The body's `cx` stays valid across `await`. |
| `cx.sleep(ms)` / `cx.timer.after` / `cx.timer.every` | `cx` methods | Work on the foreground executor |
| `window.paint_path(path, bg)` | `window` method | `Window::paint_path` |
| `localStorage` / `sessionStorage` | globals, also on `window` | The Web Storage API |

Look for `App` methods on `cx` and `Window` methods on the global `window`.
Rust constructors use `Type.new(...)` in JavaScript. Free functions stay free
functions. APIs without a GPUI or Base equivalent follow web conventions, as
with the storage globals and `console` for diagnostics.

### Elements

| Method | Description |
| --- | --- |
| `.child(element)` | Consumes the child. Reusing it is an error. |
| `.child(viewHandle)` | Mounts a retained nested view like a child `Entity<V>` in GPUI |
| `.children([a, b])` | Adds several children |
| `.when(condition, el => el)` | Calls the function only if `condition` holds, without breaking the chain |
| `.href(url)` | Gives a `Link` an absolute HTTP(S) target opened by the host |
| `.transition(property, policy)` | Animates a later target change in native Rust code |
| `.spring(property, policy?)` | Springs a later target change in native Rust code |
| `.overflow_scrollbar()` | Scrolls both axes and paints native scrollbars |
| `.overflow_x_scrollbar()` / `.overflow_y_scrollbar()` | Scrolls one axis and paints its native scrollbar |

### Styling

Every element supports GPUI style methods that take no arguments, including
`.size_full()`, `.items_center()`, `.justify_center()`, `.flex_col()`,
`.rounded_md()`, `.text_sm()`, and `.font_semibold()`. The 59 methods that
take arguments fall into these groups:

| Method | Argument |
| --- | --- |
| `.w(n)` `.h(n)` `.size(n)` and their `min_` and `max_` forms | length |
| `.p(n)` `.px(n)` `.py(n)` `.pt(n)` `.pb(n)` `.pl(n)` `.pr(n)` | length |
| `.m(n)` `.mx(n)` `.my(n)` `.mt(n)` `.mb(n)` `.ml(n)` `.mr(n)` | length |
| `.inset(n)` `.top(n)` `.bottom(n)` `.left(n)` `.right(n)` | length |
| `.gap(n)` `.gap_x(n)` `.gap_y(n)` `.flex_basis(n)` | length |
| `.flex_grow(n)` `.flex_shrink(n)` `.opacity(n)` | number |
| `.border(n)` and its per-edge forms, `.rounded(n)` and its per-corner forms | length |
| `.bg(color)` `.text_color(color)` `.text_bg(color)` `.border_color(color)` | color |
| `.text_size(n)` | length |
| `.line_height(n)` | multiplier or string length |
| `.font_family(name)` | string |
| `.font_weight(n)` | finite number from 100 to 900 |

A numeric length is in pixels except in `.line_height()`, where a number
multiplies the font size. String lengths include `"auto"`, `"50%"`, `"12px"`,
and `"1rem"`. Each method accepts the same lengths as its Rust counterpart.
For example, `.p()` rejects `"auto"`, and `.rounded()` rejects percentages.
An unknown style method throws at the call site.

Read theme values where you use them, as in `cx.theme().colors.surface` or
`cx.theme().spacing.md`. Don't destructure the snapshot or give it an alias.
Pass the color value, not the token name. For example, use
`cx.theme().colors.primary` rather than `"primary"`. Hex literals (`#rgb`,
`#rrggbb`, and `#rrggbbaa`) bypass the theme.

The color roles include:

- `background`, `foreground`, `surface`, and `surface_foreground`
- `primary`, `primary_foreground`, `secondary`, and `secondary_foreground`
- `muted`, `muted_foreground`, `accent`, and `accent_foreground`
- `destructive`, `destructive_foreground`, `border`, `input`, `ring`, and `selection`

The light or dark snapshot exposes the color roles directly as well as through
`colors`. It also includes `spacing`, `radius`, `typography`, `appearance`, and
`is_dark`. The runtime freezes the snapshot, `colors`, `spacing`, and `radius`.

Import `set_theme` from `gpui-base`. In an event handler or task with a live
host call, use `set_theme({ appearance, tokens })` to replace the active theme
and refresh the windows. Applications choose theme names and can load token
objects from JSON.

Use `transition` or `spring` to animate a change in `opacity`, `width`, `height`,
`left`, or `top`. Length targets must be in pixels. JavaScript sets the target
once. Rust retains the animation state, samples it, handles interruptions and
reduced motion, and requests frames.

### Components

| Method | On | Description |
| --- | --- | --- |
| `.disabled(bool)` | all | Blocks activation and reports the disabled state |
| `.selected(bool)` | `Button` | Reports the selected state |
| `.on_click(handler)` | `Button` | `handler(event, cx)`, called on click and on keyboard activation |
| `.checked(bool)` | `Checkbox`, `Switch` | The controlled value |
| `.on_change(handler)` | `Checkbox`, `Switch` | Calls `handler(checked, cx)`. Store the new value in the script and notify the view. |

Base reports the disabled, selected, and checked states. Your script decides how
to draw them.

### Views

```js
export default class Counter extends View {
  init(props) {}   // called once, when the view is created
  render(cx) {}    // returns one element, retained Entity, or string
}
```

Call `cx.notify()` in an event callback or a task to request a new render.
Calling it during `render` would cause a loop, so it throws.

`render` runs when the view changes, for example after a notification, a hot
reload, or a theme change. It publishes a description that Rust reuses on
subsequent frames.

Build elements in `render`. Don't store them on the view instance. They belong
to that render, and reusing one throws.

## Capabilities and Asynchronous I/O

Scripts have no system access by default. For a local application, declare the
permissions the CLI should grant in `gpui-shell.json`:

```json
{
  "id": "com.example.viewer",
  "name": "Viewer",
  "version": "1.0.0",
  "shell-version": "0.6.0",
  "entry": "main.js",
  "dependencies": {
    "omarchy-ui": "huacnlee/omarchy-ui"
  },
  "capabilities": {
    "fs": { "read": ["${pluginDir}"], "write": ["${dataDir}"] },
    "network": {
      "hosts": ["stream.example.com"],
      "http": [{
        "scheme": "https",
        "host": "api.example.com",
        "methods": ["GET"],
        "paths": ["/v1/profile"],
        "path_prefixes": ["/v1/items/"]
      }]
    },
    "storage": true,
    "clipboard": { "write": true }
  }
}
```

### Git dependencies

The runtime fetches Git dependencies before it runs the entry module. Use the
key from the `dependencies` map as a bare import:

```js
import { label, style } from "omarchy-ui";
```

A string dependency can use GitHub shorthand (`"owner/repository"` or
`"owner/repository#ref"`) or a full Git URL such as
`"https://github.com/owner/repository#ref"`. Without a fragment, the shorthand
selects `main` and a full URL selects the remote's HEAD.

The fragment can name a branch, tag, or commit-ish such as a commit ID. The
runtime fetches moving references each time it loads the application. To use
the same commit every time, specify its ID.

For string dependencies, `gpui-shell` reads `package.json` at the root of the
immutable checkout. The `main` string names the package entry. If the file or
`main` is missing, the entry defaults to `index.js`. Loading fails before the
application's JavaScript runs if:

- The metadata is malformed or `main` isn't a string.
- The entry is missing, isn't a file, or points outside the checkout.

You can still use the original object form. Specify either `branch` or `tag`,
but not both. The `entry` path is relative to the repository root and defaults
to `index.js`:

```json
{
  "omarchy-ui": {
    "git": "https://github.com/huacnlee/omarchy-ui",
    "tag": "v1.2.0",
    "entry": "src/public.js"
  }
}
```

The host needs `git` to fetch dependencies. Fetching happens before script
permissions take effect. Git commands run without prompts and time out after
30 seconds. Relative imports within a package must stay inside its checkout.

The cache under `~/.gpui-shell/cache/dependencies/` uses the exact URL without
its fragment to identify the remote. The runtime checks the configured origin
even when Git's `url.*.insteadOf` changes the fetch URL. A lock per remote
serializes updates to the local mirror. Each commit has its own immutable
checkout, so concurrent launches and older versions still running during a hot
reload don't interfere with each other.

### HTTP and images

`network.hosts` grants HTTP, raw TCP, and WebSocket access to a host. To grant
only HTTP access, use `network.http`. It restricts requests to the specified
scheme, effective port, methods, and paths. The scheme defaults to `https`.
Set `port` only if the endpoint uses a nonstandard port for its scheme.

`fetch` supports GET and POST with safe headers and string or `Uint8Array`
bodies. Requests time out after 30 seconds. Requests and responses are each
limited to 8 MiB. Every redirect target needs permission. The runtime rejects:

- Redirects from HTTPS to HTTP
- Cross-origin redirects that replay a POST
- Cross-origin redirects that carry Authorization or any caller-supplied header

Images in `TextView.html` and `TextView.markdown` use the network permissions
captured for the document. This applies even to inline images and requests to
measure an image's intrinsic size. Only absolute HTTP or HTTPS URLs with GET
permission can load. The loader rejects relative URLs, URLs without a scheme,
`data:`, `file:`, custom schemes, and URLs with credentials. It also rejects SVGs
with an `<image>` that references a file.

Image requests time out after 30 seconds and have an 8 MiB response limit.
The loader checks each redirect and allows at most 10, with no HTTPS downgrade.
It doesn't fall back to the host's unrestricted URI loader.

Each TextView has a separate cache for each policy. A request with broader
permissions can't populate a cache used with narrower permissions. The cache
lasts as long as the native element state. These rules don't change how
`image(path)` loads application assets or how links work by default.

### WebSockets

Import `WebSocket` from `websocket`. After the handshake,
`WebSocket.connect(url, { headers })` resolves to a socket with asynchronous
`read`, `write`, and `close` methods. Messages can be text or binary. The socket
rejects credential and handshake-control headers.

- Frames and messages are each limited to 8 MiB.
- Connecting and completing the handshake has a 30-second deadline. Writes also
  time out after 30 seconds.
- Only one `read()` can be pending. It waits for a message, close, or error
  without a public timeout. The socket still processes writes and close
  requests while it waits.
- Reads, writes, and close requests share an eight-command queue per socket.
  New operations reject when the queue is full.

### Files

Import filesystem functions from `fs/promises`. All calls return promises.
There's no callback-style `fs` module or synchronous API. The runtime checks
permissions at the call site and runs filesystem operations off the UI and VM
thread.

- `readFile(path)` returns a promise for a `Uint8Array`. Use
  `readFile(path, "utf8")` for text.
- `writeFile` accepts up to 8 MiB of text or bytes.
- `readdir(path)` returns sorted names. Pass `{ withFileTypes: true }` for
  `Dirent` objects with `isDirectory()`. The limits are 10,000 entries and
  1 MiB of UTF-8 names.
- You can also call `exists`, `unlink`, `rmdir`, and `mkdir`.

### Resource limits

| Resource | Limit |
| --- | --- |
| JavaScript module | 8 MiB |
| Asset | 16 MiB |
| Asset listing | 10,000 entries or 1 MiB of names, whichever comes first |
| Outstanding host tasks | 1,024 per runtime |
| `localStorage` | 8 MiB total, 4,096 keys, 1 MiB per value, and 1,024 pending `flush()` waiters |

Unloading a plugin cancels every task with that plugin's `Policy`, even tasks
without an owner. `process.run` clears the child's environment so it doesn't
inherit host environment variables.

## Host capabilities

In addition to the elements and styles above, the host supports:

- State styles for `hover`, `active`, and `focus`
- Retained `InputState` with input events
- Dialogs, sheets, and toasts on `window`
- Promises and timers
- Clipboard and process access with the corresponding permissions

The host opens the window. Scripts can't call `gpui.open_window` or run a
multi-window application. The shell doesn't package or install applications
as distributable archives.

A Rust API doesn't necessarily have a script binding. The styled adapter has
bindings for collections, selects, tables, trees, charts, and editors. Check
[the component inventory](../component-shell/component-inventory.json) and
[the gallery](../../../examples/js_story/README.md) before depending on a
delegate, LSP, or WebView feature.

## TypeScript declarations

Running an application, `check`, or `types` updates `sitka-gpui.d.ts` in each
directory that imports a built-in module. Use `types` to generate declarations
without running or checking the application:

```bash
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- path/to/app
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- check path/to/app
cargo run --manifest-path shell/Cargo.toml -p gpui-shell -- types path/to/app
```

One file declares all the built-in modules:

- `sitka-gpui` provides GPUI elements and runtime extensions. `gpui` is a
  compatibility alias, so `import { div } from "gpui"` uses the same binding.
- `gpui-base` provides layout helpers, components, and the theme.
- `gpui-fps` provides the performance overlay.

The runtime generates style methods, argument types, and the color token union
from the same tables it uses to dispatch calls. If a name passes type checking,
the dispatcher accepts it.

### Git dependencies in your editor

For an import like `import { style } from "omarchy-ui"`, editors search parent
directories for `node_modules`. They don't read `gpui-shell.json`. Without a
local copy of the package, the editor reports a missing module and can't show
types, parameter hints, or documentation.

To make imports work in the editor, the same commands link each checkout into
the application's `node_modules` under its manifest name. The editor reads the
same files as the runtime and shows the package's own JSDoc. TypeScript treats
the checkout as an external library, so its implicit-`any` diagnostics stay out
of your build. This step needs no package manager or registry.

`gpui-shell` only replaces or removes symlinks into its dependency cache and
directories with its own marker file. It removes stale links when you drop a
dependency from the manifest and leaves installed packages of the same name
alone.

If the platform refuses a symlink, as it may for an unprivileged Windows
process, `gpui-shell` writes a small package that re-exports the checkout.
Type checking works for bare imports but can't resolve package subpaths in
this case.

### Host modules

Each `HostModule` registration generates a `declare module` block. The editor
checks `import { quotes } from "market"` like a built-in import. Describe the
module's TypeScript API in Rust alongside the registration:

```rust
module.declarations(r#"
    export interface Quote { symbol: string; watched: boolean }
    export function quotes(): Quote[];
    export function watch(symbol: string): boolean;
"#);
```

`export_module` compares the declaration with the registered functions and
reports a mismatch at startup. If you omit the declaration, the functions get
`(...args: any[]) => any` signatures. The editor still checks the module name
and each export name. For a configuration that enables checking, see
[the quotes example](../story/js/quotes/jsconfig.json).

### Keeping declarations current

Add `sitka-gpui.d.ts` and `node_modules` to `.gitignore`. Stale declarations can
suggest removed methods and flag valid calls. The CLI refreshes the declarations
on every invocation. In an embedded application, `ShellRuntime::load` refreshes
them as it loads the application. Matching files stay untouched so editors don't
reload them. If a directory is read-only, the runtime logs any write failure and
continues.

Commit `jsconfig.json` to enable checking. If the directory contains neither
`jsconfig.json` nor `tsconfig.json`, `gpui-shell` creates a `jsconfig.json` like
[the one in the example](../../../examples/js_todolist/jsconfig.json).
It leaves existing configurations alone.

The header of `sitka-gpui.d.ts` names the `gpui-shell` version that generated it.
Set `shell-version` in `gpui-shell.json` to the oldest compatible runtime version.
The runtime checks compatibility before executing the entry module.

## Embedding the runtime

Use `watch` for hot reload and `refresh` when Rust changes state the script
reads. `read_metrics` reports the cost of rendering:

```rust,ignore
let root = runtime.load(&app_root, window, cx);

// In embedded hosts, normally enable hot reload only under #[cfg(debug_assertions)].
// Keep the handle while the view is mounted. Dropping it stops the watcher.
let watch = runtime.watch(&root, window, cx)?;

// Refresh after changing Rust state the script reads. A notify only repaints.
runtime.refresh(&root, cx)?;

// Compare script renders with frames and the time each took.
let reading = runtime.read_metrics();

// Clear HostModule closures when the host goes away. They capture entity
// handles that would otherwise fail GPUI's leak check.
gpui_shell::clear_exported_modules();
```

## How it works

GPUI builds a new element tree on each redraw. `RenderOnce::render` takes
`self` by value, and `child` consumes its argument. A reusable JavaScript object
can't serve as a GPUI element. Instead, a script builder records calls in an
arena of element descriptions. Rust replays the calls to create fresh elements
on each frame. Callbacks belong to the render that registered them.

`build_snapshot` runs the view's `render` method only when the view needs a
new description. Hover, scrolling, cursor blinks, and animation can all repaint
without running `render`. A virtualized list can still call its script item
renderer during layout to describe the visible rows.

The only scripting engine is QuickJS through `rquickjs`. The
[engine module](src/engine/mod.rs) keeps script values out of the rest of the
runtime, but it doesn't define a common interface for interchangeable engines.
`ShellRuntime` and the view handles are QuickJS types. Supporting another engine
would require a port.

See the [shell design](../../../docs/gpui-shell.md),
[architecture](../../../docs/ARCHITECTURE.md), and
[styling and motion guide](../../../docs/STYLING-AND-MOTION.md).

## License

[Apache-2.0](../../../LICENSE-APACHE).
