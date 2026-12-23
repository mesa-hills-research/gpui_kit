# Architecture

These guides describe the current architecture of `gpui-base` and the crates
built directly on it. They document the implementation rather than tracking
work in progress.

- [Architecture](ARCHITECTURE.md) explains the crate boundaries, ownership model,
  component taxonomy, state flow, overlay system, and native/WASM integration.
- [Styling and Motion](STYLING-AND-MOTION.md) explains semantic tokens, typed
  state styles, application-owned presentation, and animation primitives.
- [Behavior](behavior.md) lists the details of interaction that an application can change or turn off.
- [Themes](themes.md) explains the theme contrast checker, the theme generator, and the
  contrast rules they apply.
- [GPUI Shell](gpui-shell.md) describes the scripting runtime built on
  `gpui-base`. It covers the engine interface, rendering protocol, call scopes,
  object model, capabilities, and sandbox. It also explains the performance
  model and the measurements behind it.

For component-level APIs and runnable examples, see the
[`gpui_base` API documentation](https://docs.rs/mhr-gpui-kit-base/latest/gpui_base/).
