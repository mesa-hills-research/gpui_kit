# Element API Reference

[Element Trait Structure](#element-trait-structure) · [Associated Types](#associated-types) · [Methods](#methods) · [IntoElement Integration](#intoelement-integration) · [Layout System Integration](#layout-system-integration) · [Hitbox System](#hitbox-system) · [Event Handling](#event-handling) · [Cursor Styles](#cursor-styles)

## Element Trait Structure

Implement `IntoElement` and define two associated types and five methods for `Element`:

```rust
pub trait Element: 'static + IntoElement {
    type RequestLayoutState: 'static;
    type PrepaintState: 'static;

    fn id(&self) -> Option<ElementId>;
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>>;
    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState);
    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState;
    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    );
}
```

## Associated Types

### RequestLayoutState

`request_layout` returns this state for `prepaint` and `paint`. Use it to store styled text, child layout IDs, and other layout results. You can also cache expensive computations and pass child state between phases:

```rust
// Use () when later phases need no layout state.
type RequestLayoutState = ();

type RequestLayoutState = StyledText;

type RequestLayoutState = (StyledText, Vec<ChildLayout>);

pub struct MyLayoutState {
    pub styled_text: StyledText,
    pub child_layouts: Vec<(LayoutId, ChildState)>,
    pub computed_bounds: Bounds<Pixels>,
}
type RequestLayoutState = MyLayoutState;
```

### PrepaintState

`prepaint` returns this state for `paint`. Use it to store hitboxes, cache visual bounds, and pass along other results from `prepaint`:

```rust
type PrepaintState = Hitbox;

type PrepaintState = Option<Hitbox>;

type PrepaintState = (Hitbox, Vec<Bounds<Pixels>>);

pub struct MyPaintState {
    pub hitbox: Hitbox,
    pub child_bounds: Vec<Bounds<Pixels>>,
    pub visible_range: Range<usize>,
}
type PrepaintState = MyPaintState;
```

## Methods

### id()

Returns the element's unique ID for tracking, debugging, and inspection, or `None` if it has no ID.

```rust
fn id(&self) -> Option<ElementId> {
    Some(self.id.clone())
}

// Or if no ID needed
fn id(&self) -> Option<ElementId> {
    None
}
```

### source_location()

Returns the source location for debugging. Usually you can return `None`.

```rust
fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
    None
}
```

### request_layout()

Requests sizes and positions for the element tree. All three phases receive optional global and inspector IDs and mutable references to the window and app context.

1. Call `child.request_layout()` for each child.
2. Pass the child layout IDs to `window.request_layout()` to create the parent's layout.
3. Return `(LayoutId, Self::RequestLayoutState)` for the next two phases.

```rust
fn request_layout(
    &mut self,
    global_id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    window: &mut Window,
    cx: &mut App,
) -> (LayoutId, Self::RequestLayoutState) {
    let child_layout_id = self.child.request_layout(
        global_id,
        inspector_id,
        window,
        cx
    ).0;

    let layout_id = window.request_layout(
        Style {
            size: size(px(200.).into(), px(100.).into()),
            ..Style::default()
        },
        vec![child_layout_id],
        cx
    );

    (layout_id, MyLayoutState { child_layout_id })
}
```

### prepaint()

Prepares the element for painting. In addition to the common parameters, `prepaint` receives the final `bounds` from the layout engine and a mutable reference to the layout state.

1. Compute the final child bounds from the layout bounds.
2. Call `child.prepaint()` for each child.
3. Create hitboxes with `window.insert_hitbox()`.
4. Return `Self::PrepaintState` for `paint`.

```rust
fn prepaint(
    &mut self,
    global_id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    bounds: Bounds<Pixels>,
    request_layout: &mut Self::RequestLayoutState,
    window: &mut Window,
    cx: &mut App,
) -> Self::PrepaintState {
    let child_bounds = bounds; // or calculated subset

    self.child.prepaint(
        global_id,
        inspector_id,
        child_bounds,
        &mut request_layout.child_state,
        window,
        cx
    );

    let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

    MyPaintState { hitbox }
}
```

### paint()

Draws the element and registers event handlers. Along with the common parameters, `paint` receives the final `bounds` and mutable references to both the layout and prepaint state.

1. Paint the children first, from bottom to top.
2. Paint the element's own content, including backgrounds and borders.
3. Register mouse handlers and set cursor styles.

```rust
fn paint(
    &mut self,
    global_id: Option<&GlobalElementId>,
    inspector_id: Option<&InspectorElementId>,
    bounds: Bounds<Pixels>,
    request_layout: &mut Self::RequestLayoutState,
    prepaint: &mut Self::PrepaintState,
    window: &mut Window,
    cx: &mut App,
) {
    self.child.paint(
        global_id,
        inspector_id,
        child_bounds,
        &mut request_layout.child_state,
        &mut prepaint.child_paint_state,
        window,
        cx
    );

    window.paint_quad(fill(bounds, cx.theme().background).corner_radii(px(4.)));

    window.on_mouse_event({
        let hitbox = prepaint.hitbox.clone();
        move |event: &MouseDownEvent, phase, window, cx| {
            if hitbox.is_hovered(window) && phase.bubble() {
                // Handle click
                cx.stop_propagation();
            }
        }
    });

    window.set_cursor_style(CursorStyle::PointingHand, &prepaint.hitbox);
}
```

## IntoElement Integration

Implement `IntoElement` to pass the element directly to `.child()`:

```rust
impl IntoElement for MyElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}
```

```rust
div()
    .child(MyElement::new())
```

## Common Parameters

### Global and Inspector IDs

Both IDs are optional. `global_id` identifies an element by its path through the window's element tree. Developer tools use `inspector_id` to identify it in the inspector. The examples pass both IDs to the child's `Element` methods. For an `AnyElement` child, call `request_layout`, `prepaint`, and `paint` with just `window` and `cx`. GPUI manages the IDs.

### Window and Context

Use `window: &mut Window` to paint, create hitboxes, and register event handlers. Use `cx: &mut App` to spawn tasks and access globals.

## Layout System Integration

### window.request_layout()

Creates a layout node with the given style and children:

```rust
let layout_id = window.request_layout(
    Style {
        size: size(px(200.).into(), px(100.).into()),
        display: Display::Flex,
        flex_direction: FlexDirection::Column,
        gap: size(px(8.).into(), px(8.).into()),
        ..Style::default()
    },
    vec![child1_layout_id, child2_layout_id],
    cx
);
```

### `Bounds<Pixels>`

A rectangle defined by its origin and size:

```rust
pub struct Bounds<T> {
    pub origin: Point<T>,
    pub size: Size<T>,
}

let bounds = Bounds::new(
    point(px(10.), px(20.)),
    size(px(100.), px(50.))
);

bounds.left()    // origin.x
bounds.top()     // origin.y
bounds.right()   // origin.x + size.width
bounds.bottom()  // origin.y + size.height
bounds.center()
```

## Hitbox System

### Creating Hitboxes

```rust
// Block mouse interaction with hitboxes behind this one.
let hitbox = window.insert_hitbox(bounds, HitboxBehavior::BlockMouse);

// Leave other hitboxes unaffected.
let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
```

### Using Hitboxes

```rust
if hitbox.is_hovered(window) {
    // ...
}

window.set_cursor_style(CursorStyle::PointingHand, &hitbox);

window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
    if hitbox.is_hovered(window) && phase.bubble() {
        // Handle event
    }
});
```

## Event Handling

### Mouse Events

```rust
window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
    if phase.bubble() && bounds.contains(&event.position) {
        // Handle mouse down
        cx.stop_propagation(); // Stop the event from bubbling to the parent.
    }
});

window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
    // Handle mouse up
});

window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
    // Handle mouse move
});

window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, cx| {
    // Handle scroll
});
```

### Event Phase

During capture, events travel from parent to child. During bubbling, they travel from child to parent.

```rust
move |event, phase, window, cx| {
    if phase.capture() {
        // Handle in capture phase
    } else if phase.bubble() {
        // Handle in bubble phase
    }

    cx.stop_propagation();
}
```

## Cursor Styles

```rust
CursorStyle::Arrow
CursorStyle::IBeam           // Text selection
CursorStyle::PointingHand    // Clickable
CursorStyle::ResizeLeft
CursorStyle::ResizeRight
CursorStyle::ResizeUp
CursorStyle::ResizeDown
CursorStyle::ResizeLeftRight
CursorStyle::ResizeUpDown
CursorStyle::Crosshair
CursorStyle::OperationNotAllowed
```

Set the cursor for a hitbox during `paint`:

```rust
window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
```
