# JavaScript Story gallery

The gallery lists the routes available through the public component-shell host.
It imports the registered `gpui-component` APIs. Infrastructure routes without
constructors show status panels instead of using placeholder constructors.

## Coverage audit

The independent coverage check reads the component-shell APIs listed in
`shell/crates/component-shell/component-inventory.json`. It compares them with
the explicit imports, routes, and `coveredBy` metadata in `stories/coverage.js`:

```bash
node examples/js_story/fixtures/verify-coverage.mjs
```

The gallery imports only the public `sitka-gpui`, `gpui-base`, and `gpui-component`
script modules. `catalog.js` imports each family module explicitly. Every route
records its Rust Story source. The inventory has 81 mirrored Story entries and
78 tracked catalog APIs. The check fails if the catalog's coverage or status
no longer matches the inventory.

## Registration status

For each registered API, the gallery renders a real public constructor. If its
descriptor exposes a method, the gallery calls it. The `left_content(element)`
and `right_content(element)` regions belong to `StatusBar` rather than to every
script element. The verifier checks registration status against the inventory so
an extra status can't hide a missing binding.

Registered routes follow the Rust Story app's layout. Each example has a titled
section with an optional description and one demonstration. The gallery manages
interactive controls. Compound examples combine the same public parts as apps.

Two infrastructure routes have live examples:

- `Dock` uses the public `gpui-base` `DockArea` with a side dock, panels, and a
  center tab group.
- `VirtualList` uses `v_virtual_list` and a paired scrollbar for 10,000 stable
  rows. It creates only the visible rows.

Editable `Input` examples create the public `gpui-base` `InputState` in the owning
view's `init()` method. This preserves the Rust story's state lifetime and
placeholder behavior instead of creating new state on every render.

The JavaScript story uses `NativeMenuTrigger` for native menus under the
inventory's `platform-integration` category.

The only Rust story omitted is `ThemeColorsStory` because every route already
uses the active theme. `verify-coverage.mjs` lists each exclusion and the reason
for it. The verifier permits exclusions only for inventory items marked
`infrastructure` so the list can't hide a component that has something to show.

## Editor checking

Generate `sitka-gpui.d.ts` from the public component-shell declaration API instead
of editing it by hand:

```bash
cargo run --manifest-path shell/Cargo.toml -p gpui-component-shell --bin gpui-component-shell -- types examples/js_story
```

`jsconfig.json` enables strict JSDoc checking for the gallery and all family
modules against the generated declarations.
