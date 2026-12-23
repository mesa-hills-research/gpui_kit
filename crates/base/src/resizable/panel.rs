use std::{
    ops::{Deref, Range},
    rc::Rc,
};

use gpui::{
    Along, AnyElement, App, AppContext, Axis, Bounds, Context, Element, ElementId, Empty, Entity,
    EventEmitter, InteractiveElement as _, IntoElement, IsZero as _, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, RenderOnce, SharedString, Style, StyleRefinement, Styled,
    Subscription, Window, div, prelude::FluentBuilder, px,
};

use crate::{AxisExt, ElementExt, StyledExt as _, h_flex, resizable::PANEL_MIN_SIZE, v_flex};

use super::{
    HandleKey, HandleSeparator, ResizableState, ResizeHandleRenderer, resizable_panel,
    resize_handle,
};

pub enum ResizablePanelEvent {
    Resized,
}

#[derive(Clone)]
pub(crate) struct DragPanel;

type OnResize = Rc<dyn Fn(&Entity<ResizableState>, &mut Window, &mut App)>;

impl Render for DragPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        Empty
    }
}

/// A group of resizable panels.
#[derive(IntoElement)]
pub struct ResizablePanelGroup {
    id: ElementId,
    state: Option<Entity<ResizableState>>,
    axis: Axis,
    size: Option<Pixels>,
    children: Vec<ResizablePanel>,
    on_resize: OnResize,
    handle_appearance: Option<ResizeHandleRenderer>,
    handle_label: SharedString,
}

impl ResizablePanelGroup {
    /// Create a new resizable panel group.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            axis: Axis::Horizontal,
            children: vec![],
            state: None,
            size: None,
            on_resize: Rc::new(|_, _, _| {}),
            handle_appearance: None,
            handle_label: "Resize".into(),
        }
    }

    /// Sets the name that screen readers announce for the handles between panels without an
    /// [`accessibility_label`](ResizablePanel::accessibility_label). It's "Resize" by default.
    pub fn handle_label(mut self, label: impl Into<SharedString>) -> Self {
        self.handle_label = label.into();
        self
    }

    /// Hand the painted part of every divider in this group to `appearance`.
    ///
    /// The group still controls the hit area, cursor, and drag behavior. Return
    /// `None` for a handle to keep its built-in line.
    pub fn with_handle_appearance(mut self, appearance: ResizeHandleRenderer) -> Self {
        self.handle_appearance = Some(appearance);
        self
    }

    /// Bind yourself to a resizable state entity.
    ///
    /// If not provided, it will handle its own state internally.
    pub fn with_state(mut self, state: &Entity<ResizableState>) -> Self {
        self.state = Some(state.clone());
        self
    }

    /// Set the axis of the resizable panel group, default is horizontal.
    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    /// Add a panel to the group.
    ///
    /// - The `axis` will be set to the same axis as the group.
    /// - The `initial_size` will be set to the average size of all panels if not provided.
    /// - The `group` will be set to the group entity.
    pub fn child(mut self, panel: impl Into<ResizablePanel>) -> Self {
        self.children.push(panel.into());
        self
    }

    /// Add multiple panels to the group.
    pub fn children<I>(mut self, panels: impl IntoIterator<Item = I>) -> Self
    where
        I: Into<ResizablePanel>,
    {
        self.children.extend(panels.into_iter().map(Into::into));
        self
    }

    /// Set size of the resizable panel group
    ///
    /// - When the axis is horizontal, the size is the height of the group.
    /// - When the axis is vertical, the size is the width of the group.
    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    /// Set the callback to be called when the panels are resized. It's called once the user lets go of a
    /// handle or of the key that moved it.
    ///
    /// ## Callback arguments
    ///
    /// - Entity<ResizableState>: The state of the ResizablePanelGroup.
    pub fn on_resize(
        mut self,
        on_resize: impl Fn(&Entity<ResizableState>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_resize = Rc::new(on_resize);
        self
    }
}

impl<T> From<T> for ResizablePanel
where
    T: Into<AnyElement>,
{
    fn from(value: T) -> Self {
        resizable_panel().child(value.into())
    }
}

impl From<ResizablePanelGroup> for ResizablePanel {
    fn from(value: ResizablePanelGroup) -> Self {
        resizable_panel().child(value)
    }
}

impl EventEmitter<ResizablePanelEvent> for ResizablePanelGroup {}

impl RenderOnce for ResizablePanelGroup {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.unwrap_or(
            window.use_keyed_state(self.id.clone(), cx, |_, _| ResizableState::default()),
        );
        // The focus can be anywhere while the mouse drags a handle.
        window.use_keyed_state(
            ("resizable-escape", state.entity_id()),
            cx,
            |_, cx: &mut Context<Subscription>| {
                let state = state.downgrade();
                cx.intercept_keystrokes(move |event, window, cx| {
                    let state = state.upgrade().filter(|_| event.keystroke.key == "escape");
                    if state
                        .is_some_and(|state| state.update(cx, |state, cx| state.cancel_drag(cx)))
                    {
                        cx.stop_propagation();
                        cx.stop_active_drag(window);
                    }
                })
            },
        );
        let container = if self.axis.is_horizontal() {
            h_flex()
        } else {
            v_flex()
        };

        // Sync panels to the state
        let panels_count = self.children.len();
        state.update(cx, |state, cx| {
            state.sync_panels_count(self.axis, panels_count, cx);
        });

        // Names each handle after the panel in front of it, or the one behind it.
        let mut before: Option<Option<SharedString>> = None;
        let handles: Vec<_> = (self.children.iter())
            .map(|panel| {
                if !panel.visible {
                    return None;
                }
                let own = panel.accessibility_label.clone();
                let front = before.replace(own.clone())?;
                Some(front.or(own).unwrap_or_else(|| self.handle_label.clone()))
            })
            .collect();

        container
            .id(self.id)
            .size_full()
            // The group only distributes space along its own axis, so a caller
            // supplied size can only mean the cross axis.
            .when_some(self.size, |this, size| match self.axis {
                Axis::Horizontal => this.h(size),
                Axis::Vertical => this.w(size),
            })
            .children(self.children.into_iter().zip(handles).enumerate().map(
                |(ix, (mut panel, handle))| {
                    panel.handle = handle;
                    panel.on_resize = Some(self.on_resize.clone());
                    panel.panel_ix = ix;
                    panel.axis = self.axis;
                    panel.state = Some(state.clone());
                    panel.handle_appearance = self.handle_appearance.clone();
                    panel
                },
            ))
            .on_prepaint({
                let state = state.clone();
                move |bounds, window, cx| {
                    state.update(cx, |state, cx| {
                        let size_changed =
                            state.bounds.size.along(self.axis) != bounds.size.along(self.axis);

                        state.bounds = bounds;

                        if size_changed {
                            state.adjust_to_container_size(cx);
                            // The adjustment lands after this frame's layout has
                            // already been computed, and a notify raised during a
                            // draw only records the view as dirty without scheduling
                            // a frame for it. Defer the notify so it runs once the
                            // draw has finished and can schedule the settling frame.
                            // Otherwise that frame stays pending until some later
                            // input repaints the window, and the divider appears to
                            // jump on hover.
                            let state = cx.entity();
                            window.defer(cx, move |_, cx| {
                                state.update(cx, |_, cx| cx.notify());
                            });
                        }
                    })
                }
            })
            .child(ResizePanelGroupElement {
                state: state.clone(),
                on_resize: self.on_resize.clone(),
            })
    }
}

/// A resizable panel inside a [`ResizablePanelGroup`].
///
/// Implements [`Styled`], so call sites can override the panel's
/// rendered styles. User overrides are applied **between** the panel's
/// flex defaults and its size management — the caller can override the
/// internal `flex_grow: 1` (e.g. via `.flex_none()`) and add their own
/// padding / colors / borders, while the panel's runtime size
/// constraints (`min_w`/`max_w`/`flex_basis` driven by `ResizableState`)
/// always win.
///
/// Panels set `flex_grow: 1` by default. Use `.flex_none()` to keep a sized
/// panel at its current width when a sibling collapses.
///
/// ```ignore
/// h_resizable("layout")
///     .child(resizable_panel().size(px(220.)).flex_none().child(sidebar))
///     .child(resizable_panel().child(content))                // flex
///     .child(resizable_panel().size(px(280.)).flex_none().child(metadata))
/// ```
///
/// **Reserved styles**: do not call these from outside — they fight the
/// panel's own layout management:
/// - `.flex_basis(...)` — driven by `ResizableState`, not by the caller.
/// - `.absolute()` — would remove the panel from the resizable's flex flow.
/// - `.overflow_hidden()` — may clip the resize handle, which is positioned
///   absolute at `left: -4px` of each panel after the first.
#[derive(IntoElement)]
pub struct ResizablePanel {
    axis: Axis,
    panel_ix: usize,
    state: Option<Entity<ResizableState>>,
    /// Initial size is the size that the panel has when it is created.
    initial_size: Option<Pixels>,
    /// size range limit of this panel.
    size_range: Range<Pixels>,
    children: Vec<AnyElement>,
    visible: bool,
    style: StyleRefinement,
    handle_appearance: Option<ResizeHandleRenderer>,
    accessibility_label: Option<SharedString>,
    /// The name of the handle in front of the panel, if there is one.
    handle: Option<SharedString>,
    on_resize: Option<OnResize>,
}

impl ResizablePanel {
    /// Create a new resizable panel.
    pub(super) fn new() -> Self {
        Self {
            panel_ix: 0,
            initial_size: None,
            state: None,
            size_range: (PANEL_MIN_SIZE..Pixels::MAX),
            axis: Axis::Horizontal,
            children: vec![],
            visible: true,
            style: StyleRefinement::default(),
            handle_appearance: None,
            accessibility_label: None,
            handle: None,
            on_resize: None,
        }
    }

    /// Set the visibility of the panel, default is true.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Names the panel, such as "Files". Screen readers announce the handle behind it by this name.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Set the initial size of the panel.
    pub fn size(mut self, size: impl Into<Pixels>) -> Self {
        self.initial_size = Some(size.into());
        self
    }

    /// Set the size range to limit panel resize.
    ///
    /// Default is [`PANEL_MIN_SIZE`] to [`Pixels::MAX`].
    pub fn size_range(mut self, range: impl Into<Range<Pixels>>) -> Self {
        self.size_range = range.into();
        self
    }
}

impl Styled for ResizablePanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for ResizablePanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ResizablePanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self
            .state
            .expect("BUG: The `state` in ResizablePanel should be present.");
        if !self.visible {
            state.update(cx, |state, _| state.hide_panel(self.panel_ix));
            return div().id(("resizable-panel", self.panel_ix));
        }

        let handle = self.handle.map(|label| {
            let focus_handle =
                window.use_keyed_state(("resizable-handle-focus", self.panel_ix), cx, |_, cx| {
                    cx.focus_handle().tab_index(-1).tab_stop(true)
                });
            HandleSeparator {
                focus_handle: focus_handle.read(cx).clone(),
                label,
                reach: (state.read(cx).handle_reach(self.panel_ix)).unwrap_or_default(),
                on_key: on_handle_key(state.clone(), self.panel_ix, self.on_resize),
            }
        });
        let panel_state = state
            .read(cx)
            .panels
            .get(self.panel_ix)
            .expect("BUG: The `index` of ResizablePanel should be one of in `state`.");
        let size_range = self.size_range.clone();

        div()
            .id(("resizable-panel", self.panel_ix))
            // The handle is drawn over the panel, and Tab gets to it first.
            .when(handle.is_some(), |this| this.tab_group())
            .flex()
            .flex_grow_1()
            .size_full()
            .relative()
            // Apply overrides after the flex defaults so callers can set
            // padding, colors, and borders. A sized panel next to a collapsing
            // sibling can use `.flex_none()` to cancel `.flex_grow_1()`. Apply
            // the min, max, and `flex_basis` from `ResizableState` last so they
            // still constrain the panel.
            .refine_style(&self.style)
            .when(self.axis.is_vertical(), |this| {
                this.min_h(size_range.start).max_h(size_range.end)
            })
            .when(self.axis.is_horizontal(), |this| {
                this.min_w(size_range.start).max_w(size_range.end)
            })
            // 1. initial_size is None, to use auto size.
            // 2. initial_size is Some and size is none, to use the initial size of the panel for first time render.
            // 3. initial_size is Some and size is Some, use `size`.
            .when(self.initial_size.is_none(), |this| this.flex_shrink_1())
            .when_some(self.initial_size, |this, initial_size| {
                // The `self.size` is None, that mean the initial size for the panel,
                // so we need set `flex_shrink_0` To let it keep the initial size.
                this.when(
                    panel_state.size.is_none() && !initial_size.is_zero(),
                    |this| this.flex_none(),
                )
                .flex_basis(initial_size)
            })
            .map(|this| match panel_state.size {
                Some(size) => this.flex_basis(size.min(size_range.end).max(size_range.start)),
                None => this,
            })
            .on_prepaint({
                let state = state.clone();
                move |bounds, _, cx| {
                    state.update(cx, |state, cx| {
                        state.update_panel_size(self.panel_ix, bounds, self.size_range, cx)
                    })
                }
            })
            .children(self.children)
            .when_some(handle, |this, separator| {
                let ix = self.panel_ix;
                this.child(
                    resize_handle(("resizable-handle", ix - 1), self.axis)
                        .separator(separator)
                        .when_some(self.handle_appearance.clone(), |handle, appearance| {
                            handle.with_appearance(appearance)
                        })
                        .on_drag(DragPanel, move |drag_panel, from, window, cx| {
                            cx.stop_propagation();
                            state.update(cx, |state, cx| {
                                state.drag_handle(ix, *from);
                                state.drag_to(window.mouse_position(), cx);
                            });
                            cx.new(|_| drag_panel.deref().clone())
                        }),
                )
            })
    }
}

/// How far an arrow moves a handle.
const STEP: Pixels = px(10.);

fn on_handle_key(
    state: Entity<ResizableState>,
    panel_ix: usize,
    on_resize: Option<OnResize>,
) -> Rc<dyn Fn(HandleKey, &mut Window, &mut App)> {
    Rc::new(move |key, window, cx| {
        let by = match key {
            HandleKey::Back => -STEP,
            HandleKey::On => STEP,
            // The panels stop it at the end of its way.
            HandleKey::ToStart => -Pixels::MAX,
            HandleKey::ToEnd => Pixels::MAX,
            HandleKey::Released => {
                let has_moved = state.update(cx, |state, cx| state.done_stepping(cx));
                if let Some(on_resize) = on_resize.as_ref().filter(|_| has_moved) {
                    on_resize(&state, window, cx);
                }
                return;
            }
        };
        state.update(cx, |state, cx| state.step_handle(panel_ix, by, cx));
    })
}

struct ResizePanelGroupElement {
    state: Entity<ResizableState>,
    on_resize: OnResize,
}

impl IntoElement for ResizePanelGroupElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ResizePanelGroupElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        ()
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        window.on_mouse_event({
            let state = self.state.clone();
            let on_resize = self.on_resize.clone();
            move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() || !state.read(cx).is_dragging() {
                    return;
                }
                // The release went to another window.
                if event.pressed_button.is_none() {
                    state.update(cx, |state, cx| state.done_resizing(cx));
                    return on_resize(&state, window, cx);
                }
                state.update(cx, |state, cx| state.drag_to(event.position, cx));
            }
        });

        // When any mouse up, stop dragging
        window.on_mouse_event({
            let state = self.state.clone();
            let on_resize = self.on_resize.clone();
            move |_: &MouseUpEvent, phase, window, cx| {
                if phase.bubble() && state.read(cx).is_dragging() {
                    state.update(cx, |state, cx| state.done_resizing(cx));
                    on_resize(&state, window, cx);
                }
            }
        })
    }
}
