# Element Best Practices

[State Management](#state-management) · [Performance Considerations](#performance-considerations) · [Interaction Handling](#interaction-handling) · [Layout Strategies](#layout-strategies) · [Error Handling](#error-handling) · [Testing Element Implementations](#testing-element-implementations) · [Common Pitfalls](#common-pitfalls) · [Performance Checklist](#performance-checklist)

## State Management

### Pass State Through Associated Types

Use the associated types to pass data to later phases:

```rust
type RequestLayoutState = (StyledText, Vec<ChildLayout>);
type PrepaintState = (Hitbox, Vec<ChildBounds>);
```

Don't use `()` when a later phase needs the data:

```rust
type RequestLayoutState = ();
type PrepaintState = ();
```

### Managing Complex State

Use a dedicated struct for complex state. Named fields document the layout, provide type-safe access, and make it easy to add more fields:

```rust
pub struct TextElementState {
    pub styled_text: StyledText,
    pub text_layout: TextLayout,
    pub child_states: Vec<ChildState>,
}

type RequestLayoutState = TextElementState;
```

### State Lifecycle

State flows in one direction through the rendering phases:

```
request_layout → RequestLayoutState →
prepaint → PrepaintState →
paint
```

- Keep phase-specific state in the associated types rather than in the element struct.
- Don't mutate element state during `paint`. Update the owning entity in an event handler and call `cx.notify()` on its context to request a redraw.
- Don't carry mutable references from one phase into the next.

## Performance Considerations

### Minimize Allocations in `paint`

GPUI calls `paint` on every frame of an animation. Allocate the data it needs in `request_layout` or `prepaint`:

```rust
impl Element for MyElement {
    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, Vec<StyledText>)
    {
        let styled_texts = self.children
            .iter()
            .map(|child| StyledText::new(child.text.clone()))
            .collect();

        (layout_id, styled_texts)
    }

    fn paint(&mut self, .., styled_texts: &mut Vec<StyledText>, ..) {
        for text in styled_texts {
            text.paint(..);
        }
    }
}
```

Avoid allocating the same data on every call to `paint`:

```rust
fn paint(&mut self, ..) {
    let styled_texts: Vec<_> = self.children
        .iter()
        .map(|child| StyledText::new(child.text.clone()))
        .collect();
}
```

### Cache Expensive Computations

Cache expensive results and recompute them only when the inputs change. Here the text and available width form the cache key:

```rust
pub struct CachedElement {
    last_text: Option<SharedString>,
    last_width: Option<Pixels>,

    cached_layout: Option<TextLayout>,
}

impl Element for CachedElement {
    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, TextLayout)
    {
        let current_width = window.bounds().size.width;

        if self.last_text.as_ref() != Some(&self.text)
            || self.last_width != Some(current_width)
            || self.cached_layout.is_none()
        {
            self.cached_layout = Some(self.compute_text_layout(current_width));
            self.last_text = Some(self.text.clone());
            self.last_width = Some(current_width);
        }

        let layout = self.cached_layout.as_ref().unwrap();
        (layout_id, layout.clone())
    }
}
```

### Lazy Child Rendering

In a scrollable container, render only the visible children:

```rust
fn paint(&mut self, .., bounds: Bounds<Pixels>, paint_state: &mut Self::PrepaintState, ..) {
    for (i, child) in self.children.iter_mut().enumerate() {
        let child_bounds = paint_state.child_bounds[i];

        if self.is_visible(&child_bounds, &bounds) {
            child.paint(..);
        }
    }
}

fn is_visible(&self, child_bounds: &Bounds<Pixels>, container_bounds: &Bounds<Pixels>) -> bool {
    child_bounds.bottom() >= container_bounds.top() &&
    child_bounds.top() <= container_bounds.bottom()
}
```

## Interaction Handling

### Event Bubbling

Before handling an event, check the phase with `phase.bubble()` or `phase.capture()`. Check the hitbox's hover state or compare the event position with the bounds. If you handle the event, call `cx.stop_propagation()`.

A mouse handler must be `'static`. Clone the callback and hitbox rather than borrowing `self`:

```rust
fn paint(&mut self, .., window: &mut Window, cx: &mut App) {
    window.on_mouse_event({
        let hitbox = self.hitbox.clone();
        let on_click = self.on_click.clone();
        move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }

            if !hitbox.is_hovered(window) {
                return;
            }

            on_click(event);

            cx.stop_propagation();
        }
    });
}
```

### Hitbox Management

Create hitboxes in `prepaint` and use them in `paint`:

```rust
fn prepaint(&mut self, .., bounds: Bounds<Pixels>, window: &mut Window, ..) -> Hitbox {
    window.insert_hitbox(bounds, HitboxBehavior::Normal)
}

fn paint(&mut self, .., hitbox: &mut Hitbox, window: &mut Window, ..) {
    window.set_cursor_style(CursorStyle::PointingHand, hitbox);
}
```

Choose whether the hitbox should block mouse interaction with elements behind it:

```rust
// Block mouse interaction with hitboxes behind this one.
HitboxBehavior::BlockMouse

// Leave other hitboxes unaffected.
HitboxBehavior::Normal
```

### Cursor Style Guidelines

Use the cursor to show what the user can do. On desktop, use `Arrow` for buttons. On the web, reserve `PointingHand` for links:

```rust
// Text selection
window.set_cursor_style(CursorStyle::IBeam, &hitbox);

// Desktop buttons
window.set_cursor_style(CursorStyle::Arrow, &hitbox);

// Web links
window.set_cursor_style(CursorStyle::PointingHand, &hitbox);

// Resizable edges
window.set_cursor_style(CursorStyle::ResizeLeftRight, &hitbox);
```

## Layout Strategies

### Fixed-Size Elements

Specify both dimensions if the size is fixed:

```rust
fn request_layout(&mut self, .., window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
    let layout_id = window.request_layout(
        Style {
            size: size(px(200.).into(), px(100.).into()),
            ..Style::default()
        },
        vec![], // No children
        cx
    );
    (layout_id, ())
}
```

### Content-Based Sizing

Measure the content and add padding to get the element's size:

```rust
fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
    -> (LayoutId, Size<Pixels>)
{
    // Measure content
    let text_bounds = self.measure_text(window);
    let padding = px(16.);

    let layout_id = window.request_layout(
        Style {
            size: size(
                (text_bounds.width + padding * 2.).into(),
                (text_bounds.height + padding * 2.).into(),
            ),
            ..Style::default()
        },
        vec![],
        cx
    );

    (layout_id, text_bounds)
}
```

### Flexible Layouts

Use relative dimensions or `auto()` to adapt to the available space:

```rust
fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
    -> (LayoutId, Vec<LayoutId>)
{
    let mut child_layout_ids = Vec::new();

    for child in &mut self.children {
        let layout_id = child.request_layout(window, cx);
        child_layout_ids.push(layout_id);
    }

    let layout_id = window.request_layout(
        Style {
            display: Display::Flex,
            flex_direction: FlexDirection::Row,
            gap: size(px(8.).into(), px(8.).into()),
            size: Size {
                width: relative(1.0).into(),  // Fill parent width
                height: auto(),
            },
            ..Style::default()
        },
        child_layout_ids.clone(),
        cx
    );

    (layout_id, child_layout_ids)
}
```

## Error Handling

### Provide a Fallback

Handle errors without panicking. If the application's `try_layout_text` helper fails, log the error and display a simpler message:

```rust
fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
    -> (LayoutId, Option<TextLayout>)
{
    match self.try_layout_text(window, cx) {
        Ok((layout_id, text_layout)) => {
            (layout_id, Some(text_layout))
        }
        Err(e) => {
            eprintln!("Failed to layout text: {}", e);

            let mut fallback_text = StyledText::new("(Error loading text)");
            let (layout_id, _) = fallback_text.request_layout(None, None, window, cx);
            (layout_id, None)
        }
    }
}
```

### Defensive Bounds Checking

Always validate bounds and indices. Here the application clamps the selection to the length of the text before calling its `selection_rects` helper:

```rust
fn paint_selection(&self, selection: &Selection, text_layout: &TextLayout, ..) {
    let start = selection.start.min(self.text.len());
    let end = selection.end.min(self.text.len());

    if start >= end {
        return; // Invalid selection
    }

    let rects = self.selection_rects(text_layout, start..end);
    // Paint selection...
}
```

## Testing Element Implementations

### Layout Tests

Draw the element in a test window and check the calculated size. Here the element returns a hitbox in its prepaint state:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use sitka_gpui::TestAppContext;

    #[sitka_gpui::test]
    fn test_element_layout(cx: &mut TestAppContext) {
        let cx = cx.add_empty_window();
        let (_, paint_state) = cx.draw(
            point(px(0.), px(0.)),
            size(px(400.), px(300.)),
            |_, _| MyElement::new(),
        );
        let bounds = paint_state.hitbox.bounds;
        assert_eq!(bounds.size.width, px(200.));
        assert_eq!(bounds.size.height, px(100.));
    }
}
```

### Interaction Tests

Simulate a click and check the result. In this example, the test view renders the element and records the click:

```rust
#[sitka_gpui::test]
fn test_element_click(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| MyTestView::new(cx));
    cx.simulate_click(point(px(10.), px(10.)), Modifiers::default());
    view.read_with(cx, |view, _| view.assert_clicked());
}
```

## Common Pitfalls

### Don't Store Layout State in the Element

Avoid caching the layout in the element struct:

```rust
pub struct MyElement {
    id: ElementId,
    cached_layout: Option<TextLayout>,
}
```

Return it as `RequestLayoutState` instead:

```rust
pub struct MyElement {
    id: ElementId,
    text: SharedString,
}

type RequestLayoutState = TextLayout;
```

### Don't Mutate the Element in `paint`

Painting a frame shouldn't change the counter:

```rust
fn paint(&mut self, ..) {
    self.counter += 1;
}
```

Update the counter in the event handler through a weak entity reference:

```rust
fn paint(&mut self, .., window: &mut Window, cx: &mut App) {
    let owner = self.owner.clone();
    let hitbox = self.hitbox.clone();
    window.on_mouse_event(move |_: &MouseDownEvent, phase, window, cx| {
        if phase.bubble() && hitbox.is_hovered(window) {
            let _ = owner.update(cx, |state, cx| {
                state.counter += 1;
                cx.notify(); // Schedule re-render
            });
        }
    });
}
```

### Don't Create Hitboxes in `paint`

By the time `paint` runs, it's too late to insert a hitbox:

```rust
fn paint(&mut self, .., bounds: Bounds<Pixels>, window: &mut Window, ..) {
    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
}
```

Create the hitbox in `prepaint` instead:

```rust
fn prepaint(&mut self, .., bounds: Bounds<Pixels>, window: &mut Window, ..) -> Hitbox {
    window.insert_hitbox(bounds, HitboxBehavior::Normal)
}
```

### Don't Ignore the Event Phase

This handler runs during both capture and bubbling:

```rust
window.on_mouse_event(move |event, phase, window, cx| {
    self.handle_click(event);
});
```

Check the phase before handling the click:

```rust
let on_click = self.on_click.clone();
let hitbox = self.hitbox.clone();
window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
    if !phase.bubble() || !hitbox.is_hovered(window) {
        return;
    }
    on_click(event);
    cx.stop_propagation();
});
```

## Performance Checklist

Before shipping an element, check each of these rules:

- [ ] Allocate nothing in `paint` except event handlers.
- [ ] Cache expensive computations.
- [ ] Render only visible children in scrollable containers.
- [ ] Create hitboxes in `prepaint`, not `paint`.
- [ ] Check the event phase and bounds in event handlers.
- [ ] Pass layout state through associated types rather than storing it in the element.
- [ ] Handle errors and provide fallbacks.
- [ ] Test layout calculations and interactions.
