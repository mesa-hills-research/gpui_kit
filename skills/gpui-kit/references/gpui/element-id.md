# ElementId

An `ElementId` identifies an element within its parent scope. Use an ID to track interactions, handle clicks and hover events, or store state with `window.use_keyed_state`.

## Making an Element Stateful

Call `.id()` on a `div()` to create a `Stateful<Div>`:

```rust
div().id("my-element")
div().id(42usize)
div().id(ElementId::from(idx))
```

A plain `div()` can handle mouse events like `on_mouse_down`. Call `.id()` before using stateful handlers like `on_click` and `on_hover` or storing element state.

## Accepted Types

```rust
impl Into<ElementId> for &'static str // "my-id"
impl Into<ElementId> for String    // String::from("my-id")
impl Into<ElementId> for usize     // 0, 1, 2, ...
impl Into<ElementId> for u64
impl Into<ElementId> for SharedString
```

## Uniqueness Rules

IDs must be unique within the scope of a stateful parent. GPUI combines each ID with its ancestors' IDs to form a `GlobalElementId`:

```rust
div().id("app").child(
    div().id("list1").children(vec![
        div().id(1usize).child("Item 1"),  // GlobalId: ["app", "list1", 1]
        div().id(2usize).child("Item 2"),  // GlobalId: ["app", "list1", 2]
    ])
).child(
    div().id("list2").children(vec![
        div().id(1usize).child("Item 1"),  // GlobalId: ["app", "list2", 1] — no conflict
    ])
)
```

Items in different parent scopes can reuse the same integer or short string.

## In Component Structs

For a component like `Button`, always accept an ID in `new()`, store it as an `ElementId`, and pass it to the base element:

```rust
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    base: Stateful<Div>,
    // ...
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        let id = id.into();
        Self {
            id: id.clone(),
            base: div().id(id),
            // ...
        }
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base
            .on_click(/* ... */)
    }
}
```

## Usage at Call Sites

```rust
// Use unique string IDs for named components
Button::new("save-btn").label("Save")
Button::new("cancel-btn").label("Cancel")

// Use index-based IDs in lists
for (i, item) in items.iter().enumerate() {
    div().id(i)  // unique within this parent
}

// Use descriptive IDs for debugging
Input::new(&search_input).id("search-input")
Select::new(&country_select).id("country-select")
```
