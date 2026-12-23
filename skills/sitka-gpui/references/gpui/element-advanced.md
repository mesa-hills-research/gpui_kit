# Advanced Element Patterns

[Custom Layout Algorithms](#custom-layout-algorithms) · [Element Composition with Traits](#element-composition-with-traits) · [Async Element Updates](#async-element-updates) · [Element Memoization](#element-memoization) · [Virtual List Pattern](#virtual-list-pattern)

The examples show parts of an `Element` implementation. They omit `IntoElement` and some required methods.

## Custom Layout Algorithms

Write a custom layout if GPUI's built-in layouts can't arrange the children the way you need.

### Masonry Layout (Pinterest-Style)

Measure each child at the column width and put it in the shortest column. Keep the child's index so `prepaint` can position the same element.

```rust
pub struct MasonryLayout {
    id: ElementId,
    columns: usize,
    gap: Pixels,
    children: Vec<AnyElement>,
}

struct MasonryLayoutState {
    column_layouts: Vec<Vec<(usize, Size<Pixels>)>>,
    column_heights: Vec<Pixels>,
}

struct MasonryPaintState {
    child_bounds: Vec<Bounds<Pixels>>,
}

impl Element for MasonryLayout {
    type RequestLayoutState = MasonryLayoutState;
    type PrepaintState = MasonryPaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App
    ) -> (LayoutId, MasonryLayoutState) {
        let column_width = px(200.); // Fixed column width
        let mut columns = vec![Vec::new(); self.columns];
        let mut column_heights = vec![px(0.); self.columns];

        for (child_idx, child) in self.children.iter_mut().enumerate() {
            let child_size = child.layout_as_root(
                size(column_width.into(), AvailableSpace::MaxContent),
                window,
                cx,
            );

            // Find shortest column
            let min_column_idx = column_heights
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .unwrap()
                .0;

            columns[min_column_idx].push((child_idx, child_size));
            column_heights[min_column_idx] += child_size.height + self.gap;
        }

        let total_width = column_width * self.columns as f32
            + self.gap * (self.columns - 1) as f32;
        let total_height = column_heights.iter()
            .max_by(|a, b| a.partial_cmp(b).unwrap())
            .copied()
            .unwrap_or(px(0.));

        let layout_id = window.request_layout(
            Style {
                size: size(total_width.into(), total_height.into()),
                ..Style::default()
            },
            vec![],
            cx
        );

        (layout_id, MasonryLayoutState {
            column_layouts: columns,
            column_heights,
        })
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut MasonryLayoutState,
        window: &mut Window,
        cx: &mut App
    ) -> MasonryPaintState {
        let column_width = px(200.);
        let mut child_bounds = Vec::new();

        for (col_idx, column) in layout_state.column_layouts.iter().enumerate() {
            let x_offset = bounds.left()
                + (column_width + self.gap) * col_idx as f32;
            let mut y_offset = bounds.top();

            for &(child_idx, child_size) in column {
                let child_bound = Bounds::new(
                    point(x_offset, y_offset),
                    size(column_width, child_size.height)
                );

                self.children[child_idx].prepaint_at(child_bound.origin, window, cx);

                child_bounds.push(child_bound);
                y_offset += child_size.height + self.gap;
            }
        }

        MasonryPaintState { child_bounds }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout_state: &mut MasonryLayoutState,
        paint_state: &mut MasonryPaintState,
        window: &mut Window,
        cx: &mut App
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}
```

### Circular Layout

Space the children evenly around a circle. Offset each child in `prepaint` so its center lies on the circumference.

```rust
pub struct CircularLayout {
    id: ElementId,
    radius: Pixels,
    children: Vec<AnyElement>,
}

impl Element for CircularLayout {
    type RequestLayoutState = Vec<LayoutId>;
    type PrepaintState = Vec<Bounds<Pixels>>;

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App
    ) -> (LayoutId, Vec<LayoutId>) {
        let child_layouts: Vec<_> = self.children
            .iter_mut()
            .map(|child| child.request_layout(window, cx))
            .collect();

        let diameter = self.radius * 2.;
        let layout_id = window.request_layout(
            Style {
                size: size(diameter.into(), diameter.into()),
                ..Style::default()
            },
            child_layouts.clone(),
            cx
        );

        (layout_id, child_layouts)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_ids: &mut Vec<LayoutId>,
        window: &mut Window,
        cx: &mut App
    ) -> Vec<Bounds<Pixels>> {
        let center = bounds.center();
        let angle_step = 2.0 * std::f32::consts::PI / self.children.len() as f32;

        let mut child_bounds = Vec::new();

        for (i, (child, layout_id)) in self.children.iter_mut()
            .zip(layout_ids.iter())
            .enumerate()
        {
            let angle = angle_step * i as f32;
            let layout = window.layout_bounds(*layout_id);
            let child_size = layout.size;

            let x = center.x + self.radius * angle.cos() - child_size.width / 2.;
            let y = center.y + self.radius * angle.sin() - child_size.height / 2.;

            let child_bound = Bounds::new(point(x, y), child_size);

            window.with_element_offset(child_bound.origin - layout.origin, |window| {
                child.prepaint(window, cx);
            });
            child_bounds.push(child_bound);
        }

        child_bounds
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _layout_ids: &mut Vec<LayoutId>,
        child_bounds: &mut Vec<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut App
    ) {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}
```

## Element Composition with Traits

Define a trait for each behavior you want to share across elements. An element can implement both `Hoverable` and `Clickable`.

### Hoverable Trait

```rust
pub trait Hoverable: Element {
    fn on_hover<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&mut Window, &mut App) + 'static;

    fn on_hover_end<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&mut Window, &mut App) + 'static;
}

pub struct HoverableElement {
    id: ElementId,
    content: AnyElement,
    hover_handlers: Vec<Box<dyn Fn(&mut Window, &mut App)>>,
    hover_end_handlers: Vec<Box<dyn Fn(&mut Window, &mut App)>>,
    was_hovered: bool,
}

impl Hoverable for HoverableElement {
    fn on_hover<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&mut Window, &mut App) + 'static
    {
        self.hover_handlers.push(Box::new(f));
        self
    }

    fn on_hover_end<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&mut Window, &mut App) + 'static
    {
        self.hover_end_handlers.push(Box::new(f));
        self
    }
}

impl Element for HoverableElement {
    type RequestLayoutState = LayoutId;
    type PrepaintState = Hitbox;

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut LayoutId,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App
    ) {
        let is_hovered = hitbox.is_hovered(window);

        if is_hovered && !self.was_hovered {
            for handler in &self.hover_handlers {
                handler(window, cx);
            }
        } else if !is_hovered && self.was_hovered {
            for handler in &self.hover_end_handlers {
                handler(window, cx);
            }
        }

        self.was_hovered = is_hovered;

        self.content.paint(window, cx);
    }

    // ... other methods
}
```

### Clickable Trait

```rust
pub trait Clickable: Element {
    fn on_click<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&MouseUpEvent, &mut Window, &mut App) + 'static;

    fn on_double_click<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&MouseUpEvent, &mut Window, &mut App) + 'static;
}

pub struct ClickableElement {
    id: ElementId,
    content: AnyElement,
    click_handlers: Vec<Box<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>>,
    double_click_handlers: Vec<Box<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>>,
    last_click_time: Option<Instant>,
}

impl Clickable for ClickableElement {
    fn on_click<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&MouseUpEvent, &mut Window, &mut App) + 'static
    {
        self.click_handlers.push(Box::new(f));
        self
    }

    fn on_double_click<F>(&mut self, f: F) -> &mut Self
    where
        F: Fn(&MouseUpEvent, &mut Window, &mut App) + 'static
    {
        self.double_click_handlers.push(Box::new(f));
        self
    }
}
```

## Async Element Updates

On a click, start a task and set the loading flag. When the data arrives, update the state and notify observers.

```rust
pub struct AsyncElement {
    id: ElementId,
    state: Entity<AsyncState>,
    loading: bool,
    data: Option<String>,
}

pub struct AsyncState {
    loading: bool,
    data: Option<String>,
}

impl Element for AsyncElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _layout: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App
    ) {
        if self.loading {
            self.paint_loading(bounds, window, cx);
        } else if let Some(data) = &self.data {
            self.paint_data(data, bounds, window, cx);
        }

        window.on_mouse_event({
            let state = self.state.clone();
            let hitbox = hitbox.clone();

            move |event: &MouseUpEvent, phase, window, cx| {
                if hitbox.is_hovered(window) && phase.bubble() {
                    cx.spawn({
                        let state = state.clone();
                        async move |cx| {
                            let result = fetch_data_async().await;

                            state.update(cx, |state, cx| {
                                state.loading = false;
                                state.data = Some(result);
                                cx.notify();
                            });
                        }
                    }).detach();

                    state.update(cx, |state, cx| {
                        state.loading = true;
                        cx.notify();
                    });

                    cx.stop_propagation();
                }
            }
        });
    }

    // ... other methods
}

async fn fetch_data_async() -> String {
    // Simulate async operation
    tokio::time::sleep(Duration::from_secs(1)).await;
    "Data loaded!".to_string()
}
```

## Element Memoization

Use `with_element_state` to reuse an expensive result across consecutive frames while the input stays the same. GPUI can paint an `AnyElement` only once, so cache the text and build a new child each frame.

```rust
pub struct MemoizedElement<T: PartialEq + Clone + 'static> {
    id: ElementId,
    value: T,
    compute: Box<dyn Fn(&T) -> SharedString>,
}

impl<T: PartialEq + Clone + 'static> MemoizedElement<T> {
    pub fn new<F>(id: ElementId, value: T, compute: F) -> Self
    where
        F: Fn(&T) -> SharedString + 'static,
    {
        Self {
            id,
            value,
            compute: Box::new(compute),
        }
    }
}

impl<T: PartialEq + Clone + 'static> Element for MemoizedElement<T> {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App
    ) -> (LayoutId, AnyElement) {
        let text = window.with_element_state(
            global_id.unwrap(),
            |previous: Option<(T, SharedString)>, _| {
                let text = match previous {
                    Some((value, text)) if value == self.value => text,
                    _ => (self.compute)(&self.value),
                };
                (text.clone(), (self.value.clone(), text))
            },
        );
        let mut child = div().child(text).into_any_element();
        let layout_id = child.request_layout(window, cx);
        (layout_id, child)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App
    ) -> () {
        child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App
    ) {
        child.paint(window, cx);
    }
}

fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    MemoizedElement::new(
        ElementId::Name("memoized".into()),
        self.expensive_value.clone(),
        |value| format!("Computed: {}", value).into(),
    )
}
```

## Virtual List Pattern

For a long list of fixed-height rows, use the scroll offset and viewport height to find the visible rows. Render just those rows. The view keeps the scroll offset in an entity so the wheel handler can update it.

```rust
pub struct VirtualList {
    id: ElementId,
    item_count: usize,
    item_height: Pixels,
    viewport_height: Pixels,
    scroll_offset: Entity<Pixels>,
    render_item: Box<dyn Fn(usize) -> AnyElement>,
}

struct VirtualListState {
    visible_range: Range<usize>,
    visible_items: Vec<AnyElement>,
}

impl Element for VirtualList {
    type RequestLayoutState = VirtualListState;
    type PrepaintState = Hitbox;

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App
    ) -> (LayoutId, VirtualListState) {
        let offset = *self.scroll_offset.read(cx);
        let start_idx = (offset / self.item_height).floor() as usize;
        let end_idx = ((offset + self.viewport_height) / self.item_height)
            .ceil() as usize;
        let visible_range = start_idx..end_idx.min(self.item_count);

        let visible_items = visible_range.clone()
            .map(|i| (self.render_item)(i))
            .collect();

        let layout_id = window.request_layout(
            Style {
                size: size(relative(1.0).into(), self.viewport_height.into()),
                overflow: point(Overflow::Hidden, Overflow::Hidden),
                ..Style::default()
            },
            vec![],
            cx
        );

        (layout_id, VirtualListState {
            visible_range,
            visible_items,
        })
    }

    fn prepaint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut VirtualListState,
        window: &mut Window,
        cx: &mut App
    ) -> Hitbox {
        let offset = *self.scroll_offset.read(cx);
        let item_size = size(bounds.size.width, self.item_height);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (i, item) in state.visible_range.clone().zip(&mut state.visible_items) {
                let y = self.item_height * i as f32 - offset;
                let origin = point(bounds.left(), bounds.top() + y);
                item.prepaint_as_root(origin, item_size.into(), window, cx);
            }
        });

        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut VirtualListState,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for item in &mut state.visible_items {
                item.paint(window, cx);
            }
        });

        window.on_mouse_event({
            let hitbox = hitbox.clone();
            let offset = self.scroll_offset.downgrade();
            let total_height = self.item_height * self.item_count as f32;
            let max_scroll = (total_height - self.viewport_height).max(px(0.));

            move |event: &ScrollWheelEvent, phase, window, cx| {
                if hitbox.should_handle_scroll(window) && phase.bubble() {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let _ = offset.update(cx, |offset, cx| {
                        *offset = (*offset - delta.y).max(px(0.)).min(max_scroll);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}

// Render only the visible rows out of 10,000.
let virtual_list = VirtualList {
    id: ElementId::Name("large-list".into()),
    item_count: 10_000,
    item_height: px(40.),
    viewport_height: px(400.),
    scroll_offset: self.scroll_offset.clone(),
    render_item: Box::new(|index| {
        div().child(format!("Item {}", index)).into_any_element()
    }),
};
```
