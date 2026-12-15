# Generated type contracts

Run from the repository root:

```sh
npm --prefix shell/crates/component-shell/tests/types ci
npm --prefix shell/crates/component-shell/tests/types test
```

The harness generates declarations with the styled host, compiles the strict positive TypeScript fixture, and runs the JavaScript it emits. There's no separate copy of the fixture to maintain. The harness also checks a separate strict negative fixture and the JavaScript gallery of registered components. It runs both valid and invalid scripts through the CLI and removes temporary declarations and applications after each run.

Set `GPUI_COMPONENT_SHELL_BIN` to use a host you've already built. Otherwise the harness uses `cargo run --locked`.

Fluent methods preserve the component's type. For example, `new Spinner().p(4).size('small')` is valid. You still can't call `.on_click(...)` on a spinner after styling it or chaining methods conditionally. TypeScript rejects `Spinner.role(...)` and `Spinner.transition(...)` even after styling. Both methods work on native `div()` builders.

Native factories return `NativeElement`. Use it for helpers that need native method signatures such as a numeric size. For children and general render results, use `Element`, the union of renderable native and registered builders.

Like the generated editor configuration, the harness uses `skipLibCheck` for consumer code. It doesn't check all ambient runtime library declarations. A fixture with `@ts-expect-error` fails if TypeScript starts accepting a forbidden call. The directive doesn't suppress unrelated errors the way a cast might.
