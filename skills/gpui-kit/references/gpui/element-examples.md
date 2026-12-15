# Element Implementation Examples

[Simple Text Element](#simple-text-element) · [Interactive Element with Selection](#interactive-element-with-selection) · [Complex Element with Child Management](#complex-element-with-child-management) · [Usage Examples](#usage-examples)

## Simple Text Element

`SimpleText` splits the text into runs and applies syntax highlighting to the specified ranges.

```rust
pub struct SimpleText {
    id: ElementId,
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

impl IntoElement for SimpleText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SimpleText {
    type RequestLayoutState = StyledText;
    type PrepaintState = Hitbox;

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut runs = Vec::new();
        let mut ix = 0;

        for (range, highlight) in &self.highlights {
            // Add unstyled text before highlight
            if ix < range.start {
                runs.push(window.text_style().to_run(range.start - ix));
            }

            runs.push(
                window.text_style()
                    .highlight(*highlight)
                    .to_run(range.len())
            );
            ix = range.end;
        }

        // Add remaining unstyled text
        if ix < self.text.len() {
            runs.push(window.text_style().to_run(self.text.len() - ix));
        }

        let mut styled_text = StyledText::new(self.text.clone()).with_runs(runs);
        let (layout_id, _) = styled_text.request_layout(
            global_id,
            inspector_id,
            window,
            cx
        );

        (layout_id, styled_text)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        styled_text: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App
    ) -> Self::PrepaintState {
        styled_text.prepaint(
            global_id,
            inspector_id,
            bounds,
            &mut (),
            window,
            cx
        );

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        hitbox
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        styled_text: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App
    ) {
        styled_text.paint(
            global_id,
            inspector_id,
            bounds,
            &mut (),
            &mut (),
            window,
            cx
        );

        window.set_cursor_style(CursorStyle::IBeam, hitbox);
    }
}
```

## Interactive Element with Selection

`SelectableText` lets the user drag to select text. The owning view keeps the selection in an entity so the mouse handlers can update it between frames. `TextLayout` maps mouse positions to byte offsets.

```rust
#[derive(Clone)]
pub struct Selection {
    pub start: usize,
    pub end: usize,
}

pub struct SelectableText {
    id: ElementId,
    text: SharedString,
    selectable: bool,
    selection: Entity<Option<Selection>>,
}

impl IntoElement for SelectableText {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SelectableText {
    type RequestLayoutState = StyledText;
    type PrepaintState = Option<Hitbox>;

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut styled_text = StyledText::new(self.text.clone());
        if let Some(selection) = self.selection.read(cx) {
            let start = selection.start.min(selection.end);
            let end = selection.start.max(selection.end);
            if start < end && self.text.is_char_boundary(start) && self.text.is_char_boundary(end) {
                let highlight = HighlightStyle {
                    background_color: Some(cx.theme().selection),
                    ..HighlightStyle::default()
                };
                styled_text = styled_text.with_highlights([(start..end, highlight)]);
            }
        }
        let (layout_id, _) = styled_text.request_layout(global_id, inspector_id, window, cx);
        (layout_id, styled_text)
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        styled_text: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App
    ) -> Self::PrepaintState {
        styled_text.prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        if self.selectable {
            Some(window.insert_hitbox(bounds, HitboxBehavior::Normal))
        } else {
            None
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        styled_text: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App
    ) {
        styled_text.paint(global_id, inspector_id, bounds, &mut (), &mut (), window, cx);

        if let Some(hitbox) = hitbox {
            window.set_cursor_style(CursorStyle::IBeam, hitbox);

            // Mouse down to start selection
            window.on_mouse_event({
                let hitbox = hitbox.clone();
                let selection = self.selection.downgrade();
                let layout = styled_text.layout().clone();
                move |event: &MouseDownEvent, phase, window, cx| {
                    if hitbox.is_hovered(window) && phase.bubble() {
                        let index = layout.index_for_position(event.position).unwrap_or_else(|i| i);
                        let _ = selection.update(cx, |selection, cx| {
                            *selection = Some(Selection { start: index, end: index });
                            cx.notify();
                        });
                        cx.stop_propagation();
                    }
                }
            });

            // Mouse drag to extend selection
            window.on_mouse_event({
                let selection = self.selection.downgrade();
                let layout = styled_text.layout().clone();
                move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.bubble() && event.dragging() {
                        let _ = selection.update(cx, |selection, cx| {
                            if let Some(selection) = selection {
                                selection.end = layout.index_for_position(event.position)
                                    .unwrap_or_else(|i| i);
                                cx.notify();
                            }
                        });
                    }
                }
            });
        }
    }
}
```

## Complex Element with Child Management

`ComplexElement` lays out its children in a column and paints only the visible ones. The owning view keeps the scroll offset in an entity.

```rust
pub struct ComplexElement {
    id: ElementId,
    children: Vec<AnyElement>,
    scrollable: bool,
    scroll_offset: Entity<Point<Pixels>>,
}

pub struct ComplexLayoutState {
    child_layouts: Vec<LayoutId>,
    total_height: Pixels,
}

pub struct ComplexPaintState {
    child_bounds: Vec<Bounds<Pixels>>,
    hitbox: Hitbox,
}

impl IntoElement for ComplexElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ComplexElement {
    type RequestLayoutState = ComplexLayoutState;
    type PrepaintState = ComplexPaintState;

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
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut child_layouts = Vec::new();
        for child in &mut self.children {
            child_layouts.push(child.request_layout(window, cx));
        }

        let layout_id = window.request_layout(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                gap: size(px(8.).into(), px(8.).into()),
                size: Size {
                    width: relative(1.0).into(),
                    height: if self.scrollable { px(400.).into() } else { auto() },
                },
                ..Style::default()
            },
            child_layouts.clone(),
            cx
        );

        (layout_id, ComplexLayoutState {
            child_layouts,
            total_height: px(0.),
        })
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App
    ) -> Self::PrepaintState {
        let mut child_bounds = Vec::new();
        let offset = point(px(0.), -self.scroll_offset.read(cx).y);
        let mut bottom = bounds.top();
        for id in &layout_state.child_layouts {
            let mut child = window.layout_bounds(*id);
            bottom = bottom.max(child.bottom());
            child.origin += offset;
            child_bounds.push(child);
        }
        layout_state.total_height = bottom - bounds.top();

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_element_offset(offset, |window| {
                for (child, child_bounds) in self.children.iter_mut().zip(&child_bounds) {
                    if Self::is_visible(child_bounds, &bounds) {
                        child.prepaint(window, cx);
                    }
                }
            });
        });

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);

        ComplexPaintState {
            child_bounds,
            hitbox,
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout_state: &mut Self::RequestLayoutState,
        paint_state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App
    ) {
        window.paint_quad(fill(bounds, cx.theme().background).corner_radii(px(4.)));

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (child, child_bounds) in self.children.iter_mut().zip(&paint_state.child_bounds) {
                if Self::is_visible(child_bounds, &bounds) {
                    child.paint(window, cx);
                }
            }
        });

        if self.scrollable {
            self.paint_scrollbar(bounds, layout_state, window, cx);
        }

        if self.scrollable {
            window.on_mouse_event({
                let hitbox = paint_state.hitbox.clone();
                let total_height = layout_state.total_height;
                let visible_height = bounds.size.height;

                let offset = self.scroll_offset.downgrade();
                move |event: &ScrollWheelEvent, phase, window, cx| {
                    if hitbox.should_handle_scroll(window) && phase.bubble() {
                        let delta = event.delta.pixel_delta(window.line_height());
                        let max_scroll = (total_height - visible_height).max(px(0.));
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
}

impl ComplexElement {
    fn is_visible(child_bounds: &Bounds<Pixels>, container_bounds: &Bounds<Pixels>) -> bool {
        child_bounds.bottom() >= container_bounds.top() &&
        child_bounds.top() <= container_bounds.bottom()
    }

    fn paint_scrollbar(
        &self,
        bounds: Bounds<Pixels>,
        layout_state: &ComplexLayoutState,
        window: &mut Window,
        cx: &mut App
    ) {
        let scrollbar_width = px(8.);
        let visible_height = bounds.size.height;
        let total_height = layout_state.total_height;

        if total_height <= visible_height {
            return;
        }

        let scroll_ratio = self.scroll_offset.read(cx).y / (total_height - visible_height);
        let thumb_height = (visible_height / total_height) * visible_height;
        let thumb_y = scroll_ratio * (visible_height - thumb_height);

        // Paint scrollbar track
        let track_bounds = Bounds::new(
            point(bounds.right() - scrollbar_width, bounds.top()),
            size(scrollbar_width, visible_height)
        );
        window.paint_quad(fill(track_bounds, cx.theme().scrollbar));

        // Paint scrollbar thumb
        let thumb_bounds = Bounds::new(
            point(bounds.right() - scrollbar_width, bounds.top() + thumb_y),
            size(scrollbar_width, thumb_height)
        );
        window.paint_quad(fill(thumb_bounds, cx.theme().scrollbar_thumb).corner_radii(px(4.)));
    }
}
```

## Usage Examples

### Using SimpleText

```rust
fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div()
        .child(SimpleText {
            id: ElementId::Name("code-text".into()),
            text: "fn main() { println!(\"Hello\"); }".into(),
            highlights: vec![
                (0..2, HighlightStyle::from(FontWeight::BOLD)),
                (3..7, HighlightStyle::from(cx.theme().primary)),
            ],
        })
}
```

### Using SelectableText

```rust
fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    div()
        .child(SelectableText {
            id: ElementId::Name("selectable-text".into()),
            text: "Select this text with your mouse".into(),
            selectable: true,
            selection: self.current_selection.clone(),
        })
}
```

### Using ComplexElement

```rust
fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
    let children: Vec<AnyElement> = self.items
        .iter()
        .map(|item| div().child(item.name.clone()).into_any_element())
        .collect();

    div()
        .child(ComplexElement {
            id: ElementId::Name("scrollable-list".into()),
            children,
            scrollable: true,
            scroll_offset: self.scroll_offset.clone(),
        })
}
```
