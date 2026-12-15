# UI integration testing in GPUI Kit

UI integration tests render real components in a headless window. They simulate
clicks, keyboard input, and scrolling and check state, focus, layout, and owner
callbacks. Use `#[gpui_kit::test]` to run a test and `gpui_kit::test` to operate
and inspect the UI.

Enable `test-support` on `mhr-gpui-kit` under `[dev-dependencies]` and import
`gpui_kit::test::{TestWindowExt, TestAppContextExt, TestSupportExt, ElementSnapshot}`.
The helpers use public GPUI APIs. You don't need your own fork, a Cargo patch,
or a separate crate.

For a component regression example, start with the
[Input, Textarea, and Editor suite](tests/input/README.md). It groups real editing
workflows by behavior and explains how to add a case without bypassing focus,
keyboard bindings, or pointer dispatch. The separate `input_focus` target covers
Tab/Shift-Tab traversal, addon button focus and activation, and Textarea/Editor
body clicks. Run both from the repository root:

```sh
cargo test -p mhr-gpui-kit --features test-support --test input --test input_focus --locked
```

To run one module, use a filter like `--test input --locked -- history::`. The
suite README also shows how to run an exact case. Append `-- --list` to the
combined command to list tests without running them. A passing run covers only
the assertions on that revision and platform. Check the OS input method (IME),
accessibility actions, system clipboard adapters, and pixels separately.

For changes to Input, Textarea, or Editor, run `script/test-input` from the
repository root. It combines Kit UI tests with Base editing, IME, and token
regressions and Component InputGroup tests. See [operation coverage and review
criteria](tests/input/README.md#operation-coverage-and-review-gate) for how to
review input changes and decide which native checks are still needed.

## Core semantics

- `find` requires a target and reports missing or ambiguous paths. Use `try_find`
  if the target may be absent.
- `within` follows GPUI ID scopes, including unobserved parents. Pointer operations
  and `drag_to` resolve scoped IDs. Keyboard operations require an observed focus
  binding inside the scope.
- `ElementSnapshot` is immutable. Query again after each interaction. For optional
  state, including `disabled`, `None` means unreported rather than false.
- `.test_support()` registers the element's identity. State comes from native
  accessibility properties rather than test-only setters. In particular, `label`
  and `value` are accessibility properties, not rendered text. Focus queries can
  detect native focus support without an observed binding. Call `.test_support()`
  before `.track_focus(&handle)`.
- Use `render_frame` after external changes. Synchronous interactions refresh their
  own frames. For deferred or asynchronous effects, call `wait_for` outside a
  window update.
- `press` sends native key-down and key-up events for commands. Use it for Enter
  instead of injecting a newline through the IME. `input` supplies text without
  simulating a full OS input method.
- Clicks use real hit testing. Pass a local offset to `click_at` for clipped targets.
- Instrumentation evaluates computed style an extra time without adding a layout
  container. Snapshots can't infer an unobserved ancestor's opacity or inspect pixels.

The component suites cover disclosures, date and calendar selection, virtualized
Table and Tree controls, modal forms, notifications, nested menus, and Dock drag and
zoom interactions. The [coverage table](tests/input/README.md#operation-coverage-and-review-gate)
lists the checks for each input operation. There's no equivalent table for the
other suites. The tests don't cover every option or automate packaged apps.

## Adding test support to controls

Call `.test_support()` on the element with the ID before `.track_focus(&handle)`.
Use the same handle as the production keyboard bindings. Observing an outer
container without a tracked handle doesn't expose an unobserved custom input to
scoped `input` or `press`. Both helpers require observed focus within the scope and
recheck it for every character.

Diagnostics for missed bindings depend on the native accessibility action
`Action::Focus`. Without that action a custom element can return `None` even if
`.track_focus` came before `.test_support()`. A test that doesn't panic may still
have the wrong registration order. Check the builder order and assert both focused
and unfocused snapshots. Debug output shows detected omissions as
`focused: <binding missed>` rather than `None`.

If a component stores an observed native base, forward both `track_focus` and
`interactivity()` to that base. The trait's default setter bypasses observation.
`native_parts_forward_their_public_focus_binding` checks this builder behavior
with real Table and Accordion parts.

Let queued actions finish before editing the values they read. Legacy GPUI
animations use wall time. Advancing the test clock won't advance them. Use reduced
motion for Base geometry tests or wait for the legacy entrance animation to finish
before checking bounds. Keep real hit testing for close controls shown only on hover.

## Verification

```sh
cargo test -p mhr-gpui-kit --features test-support --locked
cargo test -p mhr-gpui-kit --no-default-features --features test-support --locked
```

The regression suites cover:

- Real form controls, selection, Unicode input, disabled and read-only controls,
  and privacy for masked values
- Immutable snapshots, duplicate IDs in separate scopes, reordered composite IDs,
  and accessibility forwarding
- Native hover, right-click, double-click, clicks on clipped controls, scrolling,
  and drag and drop
- Deferred Select confirmation, bounded asynchronous waits, and delayed opening
  and closing of a real HoverCard
- Virtual row lifetimes, cache invalidation, mounting and remounting, isolation
  between windows and apps, and cleanup of stale registrations when a list
  shrinks from 1,000 elements to 10

CI runs the full suite across platforms. The large-list cases check correctness,
not rendering speed. On macOS, the `rendering` target also checks Metal images on
the main thread. It catches missing checkbox marks and invisible input text even
when native state is correct. The target is opt-in (`test = false`). On a runner
with Metal support, use
`cargo test -p mhr-gpui-kit --features test-support --test rendering --locked`.

The macOS CI job requires this command. The `rendering` target checks specific
drawing errors rather than a full set of golden images. It needs GPUI's headless
Metal renderer, so it skips all other platforms. Linux and Windows run the
portable interaction and layout suite. Linux also runs a separate screenshot suite.

## Golden screenshots on Linux

`tests/screenshots.rs` renders components headlessly and compares the pixels with
PNGs in `tests/screenshots`. The suite includes light and dark themes and covers:

- Buttons, inputs, a textarea and its suggestion menu, a list, and popup menus with
  and without shortcut keycaps
- A text editor with its spelling menu and line-number gutters
- Full and compact font pickers and a clipboard button showing its check mark
- A smooth caret partway through a keystroke in a text editor and a single-line
  input, and a tooltip switching between buttons. The single-line caret and
  tooltip cases use the light theme.

The suite also checks that every bundled theme draws the text editor on its
`editor.background`. It uses the GPUI fork's `mhr-gpui-screenshot` with Mesa's
software Vulkan driver (`mesa-vulkan-drivers` on Debian and Ubuntu). You don't need
a display or GPU. The suite runs with the other Linux kit tests. To run it alone:

```sh
cargo test -p mhr-gpui-kit --features test-support --test screenshots --locked
```

Each pixel channel can differ by up to 2 levels because Mesa and LLVM releases
round antialiased edges differently. A larger difference fails the test and saves
the capture and a diff in `tests/screenshots/failures`. The failure message names
both the current driver and the one used for the golden image.

After an intentional change, set `UPDATE_GOLDENS=1` to replace goldens that differ
by more than the tolerance. See the GPUI fork's
[screenshot docs](https://github.com/mesa-hills-research/gpui/blob/main/docs/screenshots.md)
for how to write tests, review failures, and set a tolerance.

## Working on the gpui fork alongside

The `mhr-gpui` crates and `mhr-gpui-screenshot` harness on crates.io come from
[Mesa Hills Research's fork of GPUI](https://github.com/mesa-hills-research/gpui).

To build against a checkout of the fork beside this repository, add these patches to
`.cargo/local.toml`. Git ignores the file and `.cargo/config.toml` includes it:

```toml
[patch.crates-io]
mhr-bench-metrics        = { path = "../gpui/crates/bench_metrics" }
mhr-collections          = { path = "../gpui/crates/collections" }
mhr-derive-refineable    = { path = "../gpui/crates/refineable/derive_refineable" }
mhr-gpui                 = { path = "../gpui/crates/gpui" }
mhr-gpui-apple           = { path = "../gpui/crates/gpui_apple" }
mhr-gpui-linux           = { path = "../gpui/crates/gpui_linux" }
mhr-gpui-macos           = { path = "../gpui/crates/gpui_macos" }
mhr-gpui-macros          = { path = "../gpui/crates/gpui_macros" }
mhr-gpui-platform        = { path = "../gpui/crates/gpui_platform" }
mhr-gpui-screenshot      = { path = "../gpui/crates/gpui_screenshot" }
mhr-gpui-shared-string   = { path = "../gpui/crates/gpui_shared_string" }
mhr-gpui-util            = { path = "../gpui/crates/gpui_util" }
mhr-gpui-web             = { path = "../gpui/crates/gpui_web" }
mhr-gpui-wgpu            = { path = "../gpui/crates/gpui_wgpu" }
mhr-gpui-windows         = { path = "../gpui/crates/gpui_windows" }
mhr-http-client          = { path = "../gpui/crates/http_client" }
mhr-http-client-tls      = { path = "../gpui/crates/http_client_tls" }
mhr-perf                 = { path = "../gpui/tooling/perf" }
mhr-refineable           = { path = "../gpui/crates/refineable" }
mhr-reqwest-client       = { path = "../gpui/crates/reqwest_client" }
mhr-scheduler            = { path = "../gpui/crates/scheduler" }
mhr-sum-tree             = { path = "../gpui/crates/sum_tree" }
mhr-util-macros          = { path = "../gpui/crates/util_macros" }
mhr-zlog                 = { path = "../gpui/crates/zlog" }
mhr-ztracing             = { path = "../gpui/crates/ztracing" }
mhr-ztracing-macro       = { path = "../gpui/crates/ztracing_macro" }
```

A patch applies only if the checkout's version matches the workspace's `=x.y.z` pin.
Otherwise Cargo warns that the patch is unused. If the checkout has a newer version,
update the pins to match.

Cargo records the local paths in `Cargo.lock`. Run the first build without `--locked`
and restore the lock file with `git checkout Cargo.lock` before committing. Delete
`.cargo/local.toml` to switch back to crates.io.
