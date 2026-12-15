# Executable application recipes

This crate depends only on `mhr-gpui-kit` (named `gpui-kit` in this workspace). It contains complete examples of public APIs for managing state and ownership. Each **Tested consumer recipe** must compile and pass interaction tests.

The settings recipe retains state and subscriptions. It uses `on_change` for Checkbox, Switch, and RadioGroup and keeps typed Form fields separate from the footer. It installs Root and renders dialog, sheet, and notification layers.

Run these commands from the repository root:

```sh
cargo run -p gpui-kit-recipes
cargo test -p gpui-kit-recipes
script/check-ai docs
```

The interaction test types into the input and checks that its owner receives changes. It forces an unrelated redraw and types again to catch dropped subscriptions and state lifetime regressions. The test uses a GPUI test window. Check visual layout and OS accessibility separately on the native platform.

## Maintaining recipes

Choose between two kinds of example:

- **Tested consumer recipes** are complete sources in this workspace. Use one to demonstrate public initialization, ownership boundaries, extension trait imports, or lifecycle rules that might otherwise drift. Add a stable ID, source, destinations, and the `Tested consumer recipe` trust label to `recipes.json`. Enclose a Rust code block in recipe markers at each destination.
- **Contextual fragments** explain a single API detail. Keep them brief. State the context if someone could mistake the fragment for a complete app. Don't add recipes just to duplicate every component page.

Use a canonical recipe when an app must combine components, retain state, or import a trait to make a public call. Keep the source in `src/` and import only what `gpui-kit` exposes. Add an interaction test for any recipe that demonstrates behavior.

`recipes.json` maps source files to published fragments. After editing and formatting a source file, run `script/check-ai-recipes --sync`. It replaces only the Rust code inside matching `<!-- recipe:<id>:start -->` and `<!-- recipe:<id>:end -->` markers. It leaves surrounding prose unchanged. CI rejects an empty inventory, missing or duplicate IDs or destinations, invalid trust labels, and outdated fragments.

## Acceptance standards

Add a regression check for each change in observable behavior. Run the required checks on the submitted revision and make sure they pass. In the pull request, say what you tested and what remains untested.

| Change | Required command | Evidence |
| --- | --- | --- |
| Published recipe prose or fragments | `script/check-ai docs` | Source and documentation agree and drift detection tests pass |
| Rust application recipes | `cargo test -p gpui-kit-recipes` | Consumer crate compiles against `gpui-kit` alone and passes interaction tests |
| Component conventions | `script/check-ai rust` | Control callbacks, legacy aliases, and Form geometry pass contract tests without default features |
| Shell runtime or generated types | `script/check-ai shell` | Render tests, component binding tests, actual CLI failures, and pinned TypeScript positive/negative contracts pass |
| Changes across these areas | `script/check-ai all` and `cargo test -p gpui-kit-recipes` | All of the above |

Run the other existing tests for each subsystem you change. For UI changes, also check the affected interactions, focus, layout, and accessibility on the native platform. Shell `check` validates eager materialization only. It doesn't check deferred rendering, layout, paint, or later interactions.

The checks reproduce compiler, runtime, and example failures. They don't measure a model's success rate. A skipped check doesn't count as a pass.
