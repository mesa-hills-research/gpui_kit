# gpui-base examples

The `components.rs` binary runs every documented `gpui-base` component. It selects a component
from the shared `showcase` implementation. The examples initialize Base and use GPUI's window
API directly, so they depend on Base and GPUI but not the higher-level Kit crate.

To run one component:

```bash
cargo run -p gpui-base-examples -- button
cargo run -p gpui-base-examples -- alert-dialog
cargo run -p gpui-base-examples -- virtual-list
```

Run without a component slug to show the overview:

```bash
cargo run -p gpui-base-examples
```

Motion has its own example because it shows continuous behavior rather than a single component. It has separate pages for transitions, springs, keyframes, presence, stagger, and sequences:

```bash
cargo run -p gpui-base-examples --bin motion
```

## dock

The `dock` example builds a larger workspace with nested splits, tab groups, and a bottom
dock using only `gpui-base`. The Base dock draws nothing on its own. For a minimal complete
example of how to draw it, see the `DockAreaRenderer` and `TabGroupRenderer` implementations
in `showcase/components/dock.rs`.

```bash
cargo run -p gpui-base-examples -- dock
```
