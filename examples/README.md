# GPUI Component basic examples

Each example demonstrates one GPUI Component feature. Run a Rust package with
`cargo run -p <package-name>`. Larger examples use the `story` gallery components
as a normal dependency. Running them doesn't enable the gallery's `test-support`
development dependency.

| Example | Command |
| --- | --- |
| Editor | `cargo run -p example-editor` |
| Brush | `cargo run -p example-brush` |
| Dock | `cargo run -p example-dock` |
| HTML | `cargo run -p example-html` |
| Large text | `cargo run -p example-large-text` |
| Markdown | `cargo run -p example-markdown` |
| Streaming Markdown | `cargo run -p example-stream-markdown` |
| Text selection | `cargo run -p text_selection` |
| Touch selection | `cargo run -p touch_selection` |

Shared sample documents live in `fixtures/`.

## Opening windows

Call `sitka_gpui::init(cx)` before `sitka_gpui::open_window(options, cx, build)`.
The latter mounts the Base `Root` and returns the window handle and content
entity. The native Story gallery uses the same helper.

Headless test fixtures may construct Root directly through GPUI's test harness.

## Contributing

To demonstrate a new feature or use case, add an example file here and open a pull request. We welcome new examples.

1. Show one thing per example.
2. Test that the example works as expected.
3. Explain key parts of the code in comments.
4. Follow the coding and naming conventions in existing examples or elsewhere in GPUI Component.
