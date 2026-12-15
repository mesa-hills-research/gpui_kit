# Custom Elements

[When to Use](#when-to-use) · [Quick Start](#quick-start) · [Core Concepts](#core-concepts) · [Reference Documentation](#reference-documentation)

## When to Use

Prefer `Render` or `RenderOnce` for simple components, standard layouts, and declarative UIs. Use the low-level `Element` trait when those APIs aren't enough. For example, you might need precise control over layout calculations, a custom masonry or circular layout, or a complex component where performance is critical.

## Quick Start

Implement `Element` to control all three rendering phases:

```rust
impl Element for MyElement {
    type RequestLayoutState = MyLayoutState;
    type PrepaintState = MyPaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    // Phase 1: Calculate sizes and positions
    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, Self::RequestLayoutState)
    {
        let layout_id = window.request_layout(
            Style { size: size(px(200.).into(), px(100.).into()), ..Style::default() },
            vec![],
            cx
        );
        (layout_id, MyLayoutState { /* ... */ })
    }

    // Phase 2: Create hitboxes, prepare for painting
    fn prepaint(&mut self, .., bounds: Bounds<Pixels>, layout: &mut Self::RequestLayoutState,
                window: &mut Window, cx: &mut App) -> Self::PrepaintState
    {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        MyPaintState { hitbox }
    }

    // Phase 3: Render and handle interactions
    fn paint(&mut self, .., bounds: Bounds<Pixels>, layout: &mut Self::RequestLayoutState,
             paint_state: &mut Self::PrepaintState, window: &mut Window, cx: &mut App)
    {
        window.paint_quad(fill(bounds, cx.theme().background).corner_radii(px(4.)));

        window.on_mouse_event({
            let hitbox = paint_state.hitbox.clone();
            move |event: &MouseDownEvent, phase, window, cx| {
                if hitbox.is_hovered(window) && phase.bubble() {
                    // Handle interaction
                    cx.stop_propagation();
                }
            }
        });
    }
}

impl IntoElement for MyElement {
    type Element = Self;
    fn into_element(self) -> Self::Element { self }
}
```

## Core Concepts

### Three-Phase Rendering

1. In `request_layout`, request sizes and positions and return the layout ID and state.
2. In `prepaint`, compute the final bounds and create hitboxes.
3. In `paint`, draw the element, register mouse handlers, and set the cursor style.

### State Flow

```
RequestLayoutState → PrepaintState → paint
```

GPUI passes a mutable reference to `RequestLayoutState` to both `prepaint` and `paint`. It also passes a mutable reference to `PrepaintState` to `paint`.

### Key Operations

| Method | Purpose |
| --- | --- |
| `window.request_layout(style, children, cx)` | Create a layout node. |
| `window.insert_hitbox(bounds, behavior)` | Define an interactive area. |
| `window.paint_quad(...)` | Draw a rectangle. |
| `window.on_mouse_event(handler)` | Register a mouse event handler. |

## Reference Documentation

- [Element API, associated types, hitboxes, events, and cursors](element-api.md)
- [Examples of text, interactive, and complex elements](element-examples.md)
- [Patterns for text, container, interactive, composite, and scrollable elements](element-patterns.md)
- [Performance, state, and common pitfalls](element-best-practices.md)
- [Masonry and circular layouts, memoization, and virtual lists](element-advanced.md)
