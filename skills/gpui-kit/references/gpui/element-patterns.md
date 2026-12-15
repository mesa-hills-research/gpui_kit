# Common Element Patterns

[Text Rendering Elements](#text-rendering-elements) · [Container Elements](#container-elements) · [Interactive Elements](#interactive-elements) · [Composite Elements](#composite-elements) · [Scrollable Elements](#scrollable-elements) · [Pattern Selection Guide](#pattern-selection-guide)

## Text Rendering Elements

Use `StyledText` to lay out and draw text. Split the text into runs for highlighting and custom styles. To support selection, create hitboxes in `prepaint` and register handlers for them in `paint`.

### Implementation Template

```rust
pub struct TextElement {
    id: ElementId,
    text: SharedString,
    style: TextStyle,
}

impl Element for TextElement {
    type RequestLayoutState = StyledText;
    type PrepaintState = Hitbox;

    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, StyledText)
    {
        let mut styled_text = StyledText::new(self.text.clone())
            .with_runs(vec![self.style.to_run(self.text.len())]);
        let (layout_id, _) = styled_text.request_layout(None, None, window, cx);
        (layout_id, styled_text)
    }

    fn prepaint(&mut self, .., bounds: Bounds<Pixels>, styled_text: &mut StyledText,
                window: &mut Window, cx: &mut App) -> Hitbox
    {
        styled_text.prepaint(None, None, bounds, &mut (), window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(&mut self, .., bounds: Bounds<Pixels>, styled_text: &mut StyledText,
             hitbox: &mut Hitbox, window: &mut Window, cx: &mut App)
    {
        styled_text.paint(None, None, bounds, &mut (), &mut (), window, cx);
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
    }
}
```

### Use Cases

- Code editors with syntax highlighting
- Rich text displays
- Labels with custom formatting
- Selectable text areas

## Container Elements

Use a container to lay out and position children in a flex or grid layout. Coordinate interactions between children and delegate events to them. Add scrolling and clipping as needed.

### Implementation Template

```rust
pub struct ContainerElement {
    id: ElementId,
    children: Vec<AnyElement>,
    direction: FlexDirection,
    gap: Pixels,
}

impl Element for ContainerElement {
    type RequestLayoutState = Vec<LayoutId>;
    type PrepaintState = Vec<Bounds<Pixels>>;

    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, Vec<LayoutId>)
    {
        let child_layout_ids: Vec<_> = self.children
            .iter_mut()
            .map(|child| child.request_layout(window, cx))
            .collect();

        let layout_id = window.request_layout(
            Style {
                display: Display::Flex,
                flex_direction: self.direction,
                gap: size(self.gap.into(), self.gap.into()),
                ..Style::default()
            },
            child_layout_ids.clone(),
            cx
        );

        (layout_id, child_layout_ids)
    }

    fn prepaint(&mut self, .., bounds: Bounds<Pixels>, layout_ids: &mut Vec<LayoutId>,
                window: &mut Window, cx: &mut App) -> Vec<Bounds<Pixels>>
    {
        let mut child_bounds = Vec::new();

        for (child, layout_id) in self.children.iter_mut().zip(layout_ids.iter()) {
            let child_bound = window.layout_bounds(*layout_id);
            child.prepaint(window, cx);
            child_bounds.push(child_bound);
        }

        child_bounds
    }

    fn paint(&mut self, .., child_bounds: &mut Vec<Bounds<Pixels>>,
             window: &mut Window, cx: &mut App)
    {
        for child in &mut self.children {
            child.paint(window, cx);
        }
    }
}
```

### Use Cases

- Panels and split views
- List containers
- Grid layouts
- Tab containers

## Interactive Elements

Create hitboxes for interactive areas and handle mouse, keyboard, and touch events. Manage focus and cursor styles. Support hover, active, and disabled states.

### Implementation Template

```rust
pub struct InteractiveElement {
    id: ElementId,
    content: AnyElement,
    on_click: Option<Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>>,
    hover_style: Option<Style>,
}

impl Element for InteractiveElement {
    type RequestLayoutState = LayoutId;
    type PrepaintState = (Hitbox, bool); // hitbox and is_hovered

    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, LayoutId)
    {
        let content_layout = self.content.request_layout(window, cx);
        (content_layout, content_layout)
    }

    fn prepaint(&mut self, .., bounds: Bounds<Pixels>, content_layout: &mut LayoutId,
                window: &mut Window, cx: &mut App) -> (Hitbox, bool)
    {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let is_hovered = hitbox.is_hovered(window);

        self.content.prepaint(window, cx);

        (hitbox, is_hovered)
    }

    fn paint(&mut self, .., bounds: Bounds<Pixels>, content_layout: &mut LayoutId,
             prepaint: &mut (Hitbox, bool), window: &mut Window, cx: &mut App)
    {
        let (hitbox, is_hovered) = prepaint;

        if *is_hovered {
            if let Some(hover_style) = &self.hover_style {
                let background = hover_style.background.as_ref()
                    .and_then(Fill::color)
                    .unwrap_or_else(|| cx.theme().list_hover.into());
                window.paint_quad(fill(bounds, background).corner_radii(px(4.)));
            }
        }

        self.content.paint(window, cx);

        if let Some(on_click) = self.on_click.as_ref() {
            window.on_mouse_event({
                let on_click = on_click.clone();
                let hitbox = hitbox.clone();
                move |event: &MouseUpEvent, phase, window, cx| {
                    if hitbox.is_hovered(window) && phase.bubble() {
                        on_click(event, window, cx);
                        cx.stop_propagation();
                    }
                }
            });
        }

        window.set_cursor_style(CursorStyle::PointingHand, hitbox);
    }
}
```

### Use Cases

- Buttons
- Links
- Clickable cards
- Drag handles
- Menu items

## Composite Elements

Use a composite element when children of different types share complex state. Coordinate animations and transitions in the parent and delegate focus to the appropriate child.

### Implementation Template

```rust
pub struct CompositeElement {
    id: ElementId,
    header: AnyElement,
    content: AnyElement,
    footer: Option<AnyElement>,
}

struct CompositeLayoutState {
    header_layout: LayoutId,
    content_layout: LayoutId,
    footer_layout: Option<LayoutId>,
}

struct CompositePaintState {
    header_bounds: Bounds<Pixels>,
    content_bounds: Bounds<Pixels>,
    footer_bounds: Option<Bounds<Pixels>>,
}

impl Element for CompositeElement {
    type RequestLayoutState = CompositeLayoutState;
    type PrepaintState = CompositePaintState;

    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, CompositeLayoutState)
    {
        let header_layout = self.header.request_layout(window, cx);
        let content_layout = self.content.request_layout(window, cx);
        let footer_layout = self.footer.as_mut()
            .map(|f| f.request_layout(window, cx));

        let mut children = vec![header_layout, content_layout];
        if let Some(footer) = footer_layout {
            children.push(footer);
        }

        let layout_id = window.request_layout(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                size: Size {
                    width: relative(1.0).into(),
                    height: auto(),
                },
                ..Style::default()
            },
            children,
            cx
        );

        (layout_id, CompositeLayoutState {
            header_layout,
            content_layout,
            footer_layout,
        })
    }

    fn prepaint(&mut self, .., bounds: Bounds<Pixels>, layout: &mut CompositeLayoutState,
                window: &mut Window, cx: &mut App) -> CompositePaintState
    {
        let header_bounds = window.layout_bounds(layout.header_layout);
        let content_bounds = window.layout_bounds(layout.content_layout);
        let footer_bounds = layout.footer_layout
            .map(|id| window.layout_bounds(id));

        self.header.prepaint(window, cx);
        self.content.prepaint(window, cx);
        if let Some(footer) = &mut self.footer {
            footer.prepaint(window, cx);
        }

        CompositePaintState {
            header_bounds,
            content_bounds,
            footer_bounds,
        }
    }

    fn paint(&mut self, .., paint_state: &mut CompositePaintState,
             window: &mut Window, cx: &mut App)
    {
        self.header.paint(window, cx);
        self.content.paint(window, cx);
        if let Some(footer) = &mut self.footer {
            footer.paint(window, cx);
        }
    }
}
```

### Use Cases

- Dialogs with a header, content, and footer
- Cards with multiple sections
- Form layouts
- Panels with toolbars

## Scrollable Elements

Track the scroll offset and velocity. Handle wheel, drag, and touch events, clip the content to the visible area, and draw the scrollbar track and thumb.

The example stores the offset in an entity so the wheel handler can update it. Once `prepaint` has the viewport width, it calls `layout_as_root` to measure the content.

### Implementation Template

```rust
pub struct ScrollableElement {
    id: ElementId,
    content: AnyElement,
    scroll_offset: Entity<Point<Pixels>>,
    content_size: Size<Pixels>,
}

struct ScrollPaintState {
    hitbox: Hitbox,
    visible_bounds: Bounds<Pixels>,
}

impl Element for ScrollableElement {
    type RequestLayoutState = (LayoutId, Size<Pixels>);
    type PrepaintState = ScrollPaintState;

    fn request_layout(&mut self, .., window: &mut Window, cx: &mut App)
        -> (LayoutId, (LayoutId, Size<Pixels>))
    {
        let content_layout = self.content.request_layout(window, cx);
        let content_size = Size::default();

        let layout_id = window.request_layout(
            Style {
                size: Size {
                    width: relative(1.0).into(),
                    height: px(400.).into(), // Fixed viewport height
                },
                overflow: point(Overflow::Hidden, Overflow::Hidden),
                ..Style::default()
            },
            vec![],
            cx
        );

        (layout_id, (content_layout, content_size))
    }

    fn prepaint(&mut self, .., bounds: Bounds<Pixels>, layout: &mut (LayoutId, Size<Pixels>),
                window: &mut Window, cx: &mut App) -> ScrollPaintState
    {
        layout.1 = self.content.layout_as_root(
            size(bounds.size.width.into(), AvailableSpace::MaxContent),
            window,
            cx,
        );
        let origin = point(bounds.left(), bounds.top() - self.scroll_offset.read(cx).y);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.content.prepaint_at(origin, window, cx);
        });

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

        ScrollPaintState {
            hitbox,
            visible_bounds: bounds,
        }
    }

    fn paint(&mut self, .., layout: &mut (LayoutId, Size<Pixels>),
             paint_state: &mut ScrollPaintState, window: &mut Window, cx: &mut App)
    {
        let (_, content_size) = layout;

        let bounds = paint_state.visible_bounds;
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.content.paint(window, cx);
        });

        self.paint_scrollbar(paint_state.visible_bounds, *content_size, window, cx);

        window.on_mouse_event({
            let hitbox = paint_state.hitbox.clone();
            let content_height = content_size.height;
            let visible_height = paint_state.visible_bounds.size.height;
            let offset = self.scroll_offset.downgrade();

            move |event: &ScrollWheelEvent, phase, window, cx| {
                if hitbox.should_handle_scroll(window) && phase.bubble() {
                    let delta = event.delta.pixel_delta(window.line_height());
                    let max_scroll = (content_height - visible_height).max(px(0.));
                    let _ = offset.update(cx, |offset, cx| {
                        offset.y = (offset.y - delta.y).max(px(0.)).min(max_scroll);
                        cx.notify();
                    });
                    cx.stop_propagation();
                }
            }
        });
    }
}

impl ScrollableElement {
    fn paint_scrollbar(
        &self,
        bounds: Bounds<Pixels>,
        content_size: Size<Pixels>,
        window: &mut Window,
        cx: &mut App
    ) {
        let visible_height = bounds.size.height;
        let content_height = content_size.height;

        if content_height <= visible_height {
            return;
        }

        let scrollbar_width = px(8.);

        let scroll_ratio = self.scroll_offset.read(cx).y / (content_height - visible_height);
        let thumb_height = (visible_height / content_height) * visible_height;
        let thumb_y = scroll_ratio * (visible_height - thumb_height);

        // Paint track
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.right() - scrollbar_width, bounds.top()),
                size(scrollbar_width, visible_height)
            ),
            cx.theme().scrollbar,
        ));

        // Paint thumb
        window.paint_quad(fill(
            Bounds::new(
                point(bounds.right() - scrollbar_width, bounds.top() + thumb_y),
                size(scrollbar_width, thumb_height)
            ),
            cx.theme().scrollbar_thumb,
        ).corner_radii(px(4.)));
    }
}
```

### Use Cases

- Scrollable lists
- Code editors with large files
- Long-form text content
- Image galleries

## Pattern Selection Guide

| Need | Pattern | Complexity |
|------|---------|------------|
| Display styled text | Text Rendering | Low |
| Lay out multiple children | Container | Low-Medium |
| Handle clicks and hover events | Interactive | Medium |
| Complex multi-part UI | Composite | Medium-High |
| Large content with scrolling | Scrollable | High |

Choose the simplest pattern that meets your needs and extend it as necessary.
