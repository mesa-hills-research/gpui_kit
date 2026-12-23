//! Builds GPUI elements from a snapshot without consuming it. GPUI can repaint
//! a view from the same snapshot until the script replaces it.
//!
//! Rust builds the ordinary element tree without calling the script. We can
//! benchmark that work and test snapshots independently of the VM. Event
//! handlers use the runtime to dispatch events later.
//!
//! # Lazy lists
//!
//! Some components need to call the script during layout. Besides dock chrome
//! and component callbacks, these include lazy lists. GPUI can call a list's
//! item renderer even when the script state hasn't changed. It can call twice
//! in one frame, once to measure and once to place the rows during prepaint.
//!
//! The script describes only the rows GPUI needs. If 20 of 10,000 rows fit on
//! screen, the cost depends on those 20 rows and any overdraw. The GPUI API
//! determines how often the renderer runs:
//!
//! * [`Component::VirtualList`] and `uniform_list` request the visible range
//!   in one call regardless of its size.
//! * `list` measures each item separately so the script needn't supply
//!   heights. It makes one call per index. With 20 visible rows it needs 20
//!   calls plus one per row in the overdraw band.
//!
//! Item renderers run in [`ScopePhase::Layout`] with the render time budget.
//! They can't create retained state or call `cx.notify()`. Requesting another
//! render during layout would cause a loop. They also can't register
//! callbacks. See [`components::virtual_list`] for how to handle row events.
//!
//! Each batch uses a temporary [`SpecArena`]. The shell builds the rows with
//! [`materialize_subtree`] and drops their descriptions before returning. Both
//! the script call and the work to build the rows count towards
//! `materialize_time` rather than `script_render_time`. See
//! [`crate::metrics`].
//!
//! [`ScopePhase::Layout`]: crate::scope::ScopePhase::Layout

use std::{
    cell::Cell,
    cell::RefCell,
    rc::{Rc, Weak},
    time::Duration,
};

// `materialize_node` returns a fallback element on failure so the rest of the
// frame can still render. Adapters building a deferred slot or temporary
// subtree need the error too. Use `with_error_frame` to capture the first
// registered component failure in a build. Only that function manages this
// stack.
thread_local! {
    static FACTORY_MATERIALIZE_ERRORS: RefCell<Vec<Option<anyhow::Error>>> = const { RefCell::new(Vec::new()) };
}

/// Runs `build`. If any registered component fails, returns the first such
/// error.
fn with_error_frame(build: impl FnOnce() -> AnyElement) -> anyhow::Result<AnyElement> {
    FACTORY_MATERIALIZE_ERRORS.with(|errors| errors.borrow_mut().push(None));
    // Pops the frame if `build` unwinds, so a panic cannot leave the stack one
    // frame deep for every later build on this thread.
    struct Frame(bool);
    impl Drop for Frame {
        fn drop(&mut self) {
            if !self.0 {
                FACTORY_MATERIALIZE_ERRORS.with(|errors| {
                    errors.borrow_mut().pop();
                });
            }
        }
    }
    let mut frame = Frame(false);
    let element = build();
    let error = FACTORY_MATERIALIZE_ERRORS
        .with(|errors| errors.borrow_mut().pop().expect("this frame was pushed"));
    frame.0 = true;
    error.map_or(Ok(element), Err)
}

fn materialize_factory_subtree(
    runtime: &Rc<ShellRuntime>,
    snapshot: &RenderSnapshot,
    root: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<AnyElement> {
    with_error_frame(|| {
        materialize_node(
            runtime,
            Some(snapshot),
            snapshot.arena(),
            root,
            inherited,
            window,
            cx,
        )
    })
}

use smallvec::SmallVec;

use gpui::{
    AbsoluteLength, AnyElement, App, Bounds, DefiniteLength, InteractiveElement, IntoElement,
    Length, MouseButton, ParentElement, Pixels, Refineable as _, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
};
use gpui_base::{
    Button, Checkbox, CheckboxState, ElementExt as _, Link, ScrollbarAxis, Switch, TextView,
    TextViewStyle, Theme,
    animation::{ease_in_cubic, ease_in_out_cubic, ease_out_cubic},
    h_flex,
    input::{Input, InputBase},
    motion::{Spring, Transition, spring, transition},
    v_flex,
};

mod components;
mod text_view;

use crate::{
    capability::is_openable_url,
    engine::ShellRuntime,
    scroll::Scrollable,
    snapshot::RenderSnapshot,
    spec::{CallbackId, Component, SpecArena, SpecId, SpecNode, SpecOp},
    style,
    value::Bridged,
};

/// The children of one node. Up to eight fit inline. More require a heap
/// allocation.
use crate::component_registry::Children;

/// The component's named slots in the order the script filled them. The two
/// inline slots can hold a `Collapsible`'s content or a popover's trigger and
/// content. A number input needs a third slot and a heap allocation.
use crate::component_registry::Slots;

/// The same list before the slots are materialized.
use crate::component_registry::SlotSpecs;

/// Child descriptions for components that require a specific child type.
///
/// For most components [`materialize_node`] builds [`Children`] with
/// `AnyElement` entries for `ParentElement::child`. But
/// `ResizablePanelGroup::child` takes a `ResizablePanel`. Base can wrap an
/// `AnyElement` in a panel, but the wrapper loses the original `size`,
/// `size_range`, and `visible` constraints.
///
/// The parent inspects the descriptions, builds the typed children itself, and
/// delegates the rest to the usual builder.
#[derive(Clone, Copy)]
struct ChildSpecs<'a> {
    runtime: &'a Rc<ShellRuntime>,
    snapshot: Option<&'a RenderSnapshot>,
    arena: &'a SpecArena,
    ids: &'a [SpecId],
    /// The resolved text color inherited from the parent.
    inherited: gpui::Hsla,
}

impl<'a> ChildSpecs<'a> {
    /// Returns the child IDs in the order the script attached them.
    fn ids(&self) -> &'a [SpecId] {
        self.ids
    }

    /// Returns the runtime that dispatches callbacks.
    fn runtime(&self) -> &'a Rc<ShellRuntime> {
        self.runtime
    }

    /// Returns the component at `id` so the parent can identify typed
    /// children.
    fn component(&self, id: SpecId) -> Option<&'a Component> {
        self.arena.node(id).and_then(SpecNode::component)
    }

    /// Builds a child the parent does not handle.
    fn element(&self, id: SpecId, window: &mut Window, cx: &mut App) -> AnyElement {
        materialize_node(
            self.runtime,
            self.snapshot,
            self.arena,
            id,
            self.inherited,
            window,
            cx,
        )
    }

    /// Resolves the styles, behavior, and children of a typed child as
    /// [`materialize_node`] does. The parent builds the child.
    ///
    /// These containers have no retained path geometry or slots. Warn if the
    /// script filled a slot anyway. Filling a slot detaches its content from
    /// the tree, so ignoring it would lose the content.
    fn parts(&self, id: SpecId, window: &mut Window, cx: &mut App) -> Option<NodeParts> {
        let node = self.arena.node(id)?;
        let component = node.component()?;
        let (mut refinement, behavior, states, motions, slots) = resolve_ops(self.arena, node);
        apply_motion(
            motion_element_id(id, behavior.key.clone(), component),
            &motions,
            &mut refinement,
            window,
            cx,
        );
        for (name, _) in slots.iter() {
            tracing::warn!(
                "{} has no `{name}` slot, so the element given to it is not rendered at all",
                component.name()
            );
        }
        let inherited = refinement.text.color.unwrap_or(self.inherited);
        let children: Children = node
            .children()
            .iter()
            .map(|child| {
                materialize_node(
                    self.runtime,
                    self.snapshot,
                    self.arena,
                    *child,
                    inherited,
                    window,
                    cx,
                )
            })
            .collect();
        Some(NodeParts {
            refinement,
            behavior,
            states,
            children,
        })
    }
}

/// One child resolved but not yet constructed. See [`ChildSpecs::parts`].
struct NodeParts {
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
}

/// Returns whether the component takes child descriptions. See [`ChildSpecs`].
fn takes_typed_children(component: &Component) -> bool {
    matches!(component, Component::Resizable(..))
}

/// Style refinements that apply only in a runtime state. The shell collects
/// behavior separately and applies it after styling.
#[derive(Default)]
struct StateStyles {
    hover: Option<StyleRefinement>,
    active: Option<StyleRefinement>,
    focus: Option<StyleRefinement>,
}

impl StateStyles {
    /// Returns whether the element needs a stable identity for `active` or
    /// `focus`. `hover` works without one.
    fn needs_identity(&self) -> bool {
        self.active.is_some() || self.focus.is_some()
    }
}

#[derive(Default)]
struct Behavior {
    disabled: bool,
    selectable: Option<bool>,
    text_scrollable: Option<bool>,
    on_link_click: Option<CallbackId>,

    /// Whether to stack both step buttons to the right of the `NumberInput`
    /// text instead of placing one on each side.
    controls_right: bool,
    selected: bool,
    checked: bool,
    /// The controlled state of a `Toggle`. Base distinguishes `pressed` from
    /// `checked` so a screen reader announces a toggle button rather than a
    /// checkbox.
    pressed: bool,
    /// The GPUI ID assigned by the script with a call like `id("toolbar")`.
    ///
    /// By default GPUI identifies a node by its position in the description.
    /// Inserting a conditional child shifts later positions. Focus, active
    /// state, and other state keyed by ID can then move to a different
    /// element.
    key: Option<SharedString>,
    /// The label a screen reader announces. An icon-only control needs one
    /// because it has no text.
    accessibility_label: Option<SharedString>,
    href: Option<SharedString>,
    on_click: Option<CallbackId>,
    on_change: Option<CallbackId>,
    token: Option<CallbackId>,
    on_token_click: Option<CallbackId>,
    on_token_hover: Option<CallbackId>,
    on_mouse_move: Option<CallbackId>,
    on_hover: Option<CallbackId>,
    /// A handler for key presses on the focus path. GPUI delivers them only
    /// when this element or a descendant has focus. Use `track_focus(handle)`
    /// so the element itself can receive keyboard focus.
    on_key_down: Option<CallbackId>,
    /// A handler for key releases on the same focus path as
    /// [`Behavior::on_key_down`].
    on_key_up: Option<CallbackId>,
    /// A handler for modifier-only changes on the keyboard focus path.
    on_modifiers_changed: Option<CallbackId>,
    /// Mouse press handlers by button. GPUI takes the button as an argument.
    /// One element can use a left press to select and a right press to open a
    /// menu.
    on_mouse_down: SmallVec<[(MouseButton, CallbackId); 1]>,
    /// Mouse release handlers by button.
    on_mouse_up: SmallVec<[(MouseButton, CallbackId); 1]>,
    /// A handler for presses outside this element during capture. Scripts can
    /// use it to dismiss a surface on an outside press just as Base does.
    on_mouse_down_out: Option<CallbackId>,
    /// Wheel and trackpad scrolling over this element.
    on_scroll_wheel: Option<CallbackId>,
    /// Handlers for named actions. A pane might handle Save, Close, and Split.
    /// All script actions use the same GPUI type, so the id distinguishes
    /// them.
    on_action: SmallVec<[(SharedString, CallbackId); 1]>,
    /// The heading level a screen reader announces for an `AccordionHeader`.
    aria_level: Option<usize>,
    /// Whether a closed `AccordionPanel` stays in the tree.
    keep_mounted: bool,
    /// The key binding context for this element and its descendants. A keymap
    /// can match `context` to bind the same chord to different actions in a
    /// list and an editor.
    key_context: Option<SharedString>,

    /// A handler for step requests on a `NumberInput`. It receives the
    /// direction and replaces the entire Base handler. The script must update
    /// the value, enforce `min` and `max`, and apply the numeric mask itself.
    on_step: Option<CallbackId>,
    /// A handler for changes to an anchored surface's open state from outside
    /// the script. Examples include clicking the trigger, clicking outside,
    /// and pressing Escape.
    on_open_change: Option<CallbackId>,
    /// A handler for Enter on an open `Select` or `Combobox`. The root stores
    /// no value. The event has no payload and confirms whatever the script
    /// highlighted.
    on_confirm: Option<CallbackId>,
    /// A handler for Escape on an open `Select` or `Combobox`. It runs before
    /// the close request so the script can commit a pending value.
    on_dismiss: Option<CallbackId>,
    scroll_x: bool,
    scroll_y: bool,
    scrollbar: bool,
    /// The display mode for a `Scrollbar`. `None` uses the theme setting.
    scrollbar_mode: Option<gpui_base::ScrollbarMode>,
    /// The content size used to calculate the `Scrollbar` thumb size. A script
    /// can supply it when the scroll area sees only part of the content, as in
    /// a list that draws only visible rows.
    scroll_size: Option<gpui::Size<Pixels>>,
    /// Whether the `Scrollbar` uses its own layout box as the viewport instead
    /// of the scroll area. Use this to keep the bar below a fixed header.
    viewport_from_layout: bool,
    /// The initial size of a resizable panel along the group axis.
    ///
    /// `ResizablePanel::size` shadows `Styled::size` in Base. The prelude
    /// gives the panel object its own `size` property and records the
    /// operation under an internal name. Scripts can write `.size(200)` for a
    /// panel and still use `size` to set both width and height on other
    /// elements.
    panel_size: Option<Pixels>,
    /// The range of sizes allowed when dragging the panel. `None` keeps Base's
    /// default of `PANEL_MIN_SIZE..Pixels::MAX`.
    size_range: Option<std::ops::Range<Pixels>>,
    /// Whether to render a resizable panel. Base shows it by default.
    visible: Option<bool>,
    /// A handler that receives the panel sizes when a drag ends.
    on_resize: Option<CallbackId>,
    /// A single click handler for the whole `VirtualList`. It receives the key
    /// of the clicked item. See [`components::virtual_list`] for why rows
    /// cannot register their own handlers.
    on_item_click: Option<CallbackId>,
    /// A list handler for secondary presses. Like `on_item_click`, it receives
    /// the row key. It also receives the press event.
    on_item_secondary_click: Option<CallbackId>,
    /// The item a `VirtualList` measures to infer its cross-axis size. Base
    /// measures the first by default.
    item_to_measure_index: Option<usize>,
    /// The commands Base runs on a click or drag in the dock chrome. A tab can
    /// support both selection and dragging.
    dock_commands: SmallVec<[crate::dock::DockAction; 2]>,
    /// The script handlers that draw the chrome of a `dock_area`. The shell
    /// writes all four entries to [`DockChromeSlots`] together so the skin can
    /// read them as a group.
    ///
    /// [`DockChromeSlots`]: crate::dock::DockChromeSlots
    dock_chrome: crate::dock::DockChromeHooks,
    /// The retained scroll position a `VirtualList` was told to drive.
    virtual_scroll: Option<crate::entities::EntityHandle>,
    /// The one-based position and collection size for announcements like “tab
    /// 2 of 5”. The element does not display them.
    position_in_set: Option<(usize, usize)>,
    /// The progress percentage to announce. Base defaults to 0.
    value: Option<f32>,
    /// Whether to omit the value from the accessibility tree. A screen reader
    /// can then announce progress without giving a percentage.
    indeterminate: bool,
    /// The orientation to announce. By default a radio group is vertical and a
    /// toolbar is horizontal.
    axis: Option<gpui::Axis>,
    /// The full table dimensions. Include rows and columns outside the
    /// rendered range. Omit both counts if the script renders the whole table.
    row_count: Option<usize>,
    column_count: Option<usize>,
    /// Whether a `SliderThumb` marks the start of a range. By default it marks
    /// the end. A single-value slider has only the end thumb.
    start: bool,
    /// The style of the fill in a `SliderIndicator`. Base computes its
    /// position from the current state on each frame. A position set by the
    /// script would reflect only the value at the last script render.
    range_style: Option<StyleRefinement>,
    /// Style templates for `OtpInput` cells, the cell awaiting the next digit,
    /// and its caret. As with [`Self::range_style`], Base rebuilds the
    /// elements from current state on each frame. Elements built by the script
    /// would show the digits from the last script render.
    ///
    /// `cell_active_style` overrides `cell_style` like a hover style, so the
    /// script supplies only the differences.
    cell_style: Option<StyleRefinement>,
    cell_active_style: Option<StyleRefinement>,
    caret_style: Option<StyleRefinement>,
    /// Whether a `Collapsible` renders its `content` slot or a `Popover` is
    /// open.
    ///
    /// With `None` the popover controls its own state and starts at
    /// `default_open`. An explicit `open(false)` keeps it closed until the
    /// script opens it.
    open: Option<bool>,
    /// The initial state of an uncontrolled `Popover`.
    default_open: bool,
    /// Whether an outside press closes a `Popover`. Defaults to true.
    overlay_closable: Option<bool>,
    /// The point on the surface to pin to the trigger. A popover defaults to
    /// the top left and a hover card to the top center.
    anchor: Option<gpui::Anchor>,
    frame_budget: Option<Duration>,
    /// The pointer button that opens a `Popover`.
    mouse_button: Option<MouseButton>,
    /// The label to show on hover. The overlay rebuilds its content each frame
    /// while visible. A string lets it do this without calling a script
    /// closure on every frame.
    tooltip: Option<SharedString>,
    /// The time the pointer must rest on a `HoverCard` trigger to open it.
    /// `close_delay` sets how long the pointer can stay away before it closes.
    open_delay: Option<Duration>,
    close_delay: Option<Duration>,
    /// The script handle for the `FocusHandle` this element tracks.
    /// [`resolve_ops`] lacks the runtime needed to look up the
    /// `gpui::FocusHandle`. Resolving it at the point of use also lets us
    /// report a released handle once.
    focus_handle: Option<crate::entities::EntityHandle>,
    /// The focus target when a `Select` or `Combobox` opens. A combobox needs
    /// this handle as well as [`Self::focus_handle`]. The trigger takes focus
    /// while closed and the list takes focus while open.
    content_focus_handle: Option<crate::entities::EntityHandle>,
    /// The element's position in the window's focus order.
    tab_index: Option<isize>,
    /// Whether Tab can reach this element. `tab_stop(false)` skips a container
    /// without changing its place in the order set by [`Self::tab_index`].
    tab_stop: Option<bool>,
    /// The element's accessibility role.
    role: Option<gpui::Role>,
    aria_selected: Option<bool>,
    /// Whether to announce this node as focused while an ancestor has keyboard
    /// focus. A combobox can highlight an option while its input retains
    /// focus.
    aria_active_descendant: bool,
}

impl Behavior {
    /// Returns whether a pointer listener needs the element bounds to report
    /// local coordinates.
    fn wants_pointer_geometry(&self) -> bool {
        !self.on_mouse_down.is_empty()
            || !self.on_mouse_up.is_empty()
            || self.on_mouse_down_out.is_some()
            || self.on_scroll_wheel.is_some()
    }

    /// Returns whether this behavior needs an element id. A tab stop loses
    /// focus if its identity changes between renders. GPUI creates
    /// accessibility nodes only for elements with ids.
    fn needs_identity(&self) -> bool {
        self.focus_handle.is_some()
            || self.tooltip.is_some()
            || self.tab_index.is_some()
            || self.tab_stop.is_some()
            || self.role.is_some()
            || self.aria_selected.is_some()
            || self.aria_active_descendant
            || self.on_mouse_move.is_some()
            || self.on_hover.is_some()
            || self.on_key_down.is_some()
            || self.on_key_up.is_some()
            || self.on_modifiers_changed.is_some()
            || !self.on_mouse_down.is_empty()
            || !self.on_mouse_up.is_empty()
            || self.on_mouse_down_out.is_some()
            || self.on_scroll_wheel.is_some()
            || !self.on_action.is_empty()
            || self.key_context.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MotionProperty {
    Opacity,
    Width,
    Height,
    Left,
    Top,
}

impl MotionProperty {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "opacity" => Some(Self::Opacity),
            "width" => Some(Self::Width),
            "height" => Some(Self::Height),
            "left" => Some(Self::Left),
            "top" => Some(Self::Top),
            _ => None,
        }
    }

    fn channel(self) -> &'static str {
        match self {
            Self::Opacity => "opacity",
            Self::Width => "width",
            Self::Height => "height",
            Self::Left => "left",
            Self::Top => "top",
        }
    }
}

#[derive(Clone)]
struct Motion {
    property: MotionProperty,
    policy: MotionPolicy,
}

#[derive(Clone)]
enum MotionPolicy {
    Transition {
        duration: Duration,
        delay: Duration,
        easing: String,
    },
    Spring {
        response: Duration,
        damping: f32,
        epsilon: f32,
    },
}

/// Builds the element tree without consuming the snapshot. GPUI can reuse it
/// for a hover, cursor blink, or animation frame without asking the script to
/// render again.
///
/// `window` and `cx` provide the context for building tooltips and components
/// backed by entities.
pub fn materialize(
    runtime: &Rc<ShellRuntime>,
    snapshot: &RenderSnapshot,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ambient = window.text_style().color;
    // Counted and timed because this is the native half of rebuilding a dirty
    // script view. Clean window frames reuse ShellRoot's cached subtree and do
    // not enter here at all.
    let metrics = runtime.metrics();
    metrics.time_materialize(|| {
        materialize_node(
            runtime,
            Some(snapshot),
            snapshot.arena(),
            snapshot.root(),
            ambient,
            window,
            cx,
        )
    })
}

/// Builds the eager element tree for a source check. Returns errors from
/// registered components instead of just displaying a fallback. Skips deferred
/// slots, nested views, and layout callbacks.
pub(crate) fn try_materialize(
    runtime: &Rc<ShellRuntime>,
    snapshot: &RenderSnapshot,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<AnyElement> {
    with_error_frame(|| materialize(runtime, snapshot, window, cx))
}

/// Builds a subtree from an arena outside a [`RenderSnapshot`]. A virtual list
/// uses a temporary arena for each batch of rows and drops it as soon as the
/// elements exist. The caller times the script call and this traversal
/// together.
pub(crate) fn materialize_subtree(
    runtime: &Rc<ShellRuntime>,
    arena: &SpecArena,
    root: SpecId,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let ambient = window.text_style().color;
    materialize_node(runtime, None, arena, root, ambient, window, cx)
}

pub(crate) fn try_materialize_subtree(
    runtime: &Rc<ShellRuntime>,
    arena: &SpecArena,
    root: SpecId,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<AnyElement> {
    with_error_frame(|| materialize_subtree(runtime, arena, root, window, cx))
}

/// Builds a node and passes the text color to its children. GPUI normally
/// resolves inherited text color during paint. An SVG needs the color on its
/// own style before it can paint, so we resolve it here while the description
/// is available. Each node passes down its `text_color` or the inherited
/// color.
fn materialize_node(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    id: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Some(node) = arena.node(id) else {
        return div().into_any_element();
    };
    let Some(component) = node.component().cloned() else {
        return div().into_any_element();
    };

    let (mut refinement, behavior, states, motions, slot_specs) = resolve_ops(arena, node);
    let motion_identity = motion_element_id(id, behavior.key.clone(), &component);
    apply_motion(motion_identity, &motions, &mut refinement, window, cx);
    let inherited = refinement.text.color.unwrap_or(inherited);

    // Most nodes have few children. `SmallVec` avoids a heap allocation for
    // each such node on every frame. Keep the descriptions intact for
    // components that need typed children. See [`ChildSpecs`].
    let children: Children = if takes_typed_children(&component)
        || matches!(component, Component::Registered(_))
    {
        Children::new()
    } else {
        node.children()
            .iter()
            .map(|child| materialize_node(runtime, snapshot, arena, *child, inherited, window, cx))
            .collect()
    };

    // Build slots alongside children so they inherit the same text color
    // wherever the component places them.
    let slots: Slots = if matches!(component, Component::Registered(_)) {
        SmallVec::new()
    } else if materializes_slots(&component, &behavior) {
        slot_specs
            .iter()
            .filter(|(name, _)| {
                !matches!(component, Component::Popover(_))
                    || *name != "content"
                    || behavior.open != Some(false)
            })
            .map(|(name, slot)| {
                (
                    *name,
                    materialize_node(runtime, snapshot, arena, *slot, inherited, window, cx),
                )
            })
            .collect()
    } else {
        SmallVec::new()
    };
    // Every component that reads a slot reports its own leftovers, because only
    // it knows which names it read.
    if !matches!(
        component,
        Component::Registered(_)
            | Component::Collapsible
            | Component::Popover(_)
            | Component::HoverCard(_)
            | Component::Popup(_)
    ) {
        warn_unread_slots(&slots, component.name());
    }

    // Check while we can still inspect the tree. Without a `SliderIndicator`,
    // nothing records the bounds needed to convert pointer positions to
    // values.
    if let Component::Slider(handle) = &component {
        components::slider::warn_without_indicator(arena, id, *handle);
    }

    components::tooltip::warn_unhonoured_tooltip(&component, &behavior);
    warn_unhonoured_input(&component, &behavior);

    match component {
        Component::Registered(component) => materialize_registered_component(
            runtime,
            snapshot,
            arena,
            node,
            element_id(id, behavior.key.clone()),
            component,
            inherited,
            Box::new(RegisteredMaterializeParts {
                refinement,
                behavior,
                children,
                slots,
                slot_specs,
            }),
            window,
            cx,
        ),
        component => materialize_component(
            runtime, snapshot, arena, node, id, component, inherited, refinement, behavior, states,
            children, slots, slot_specs, window, cx,
        ),
    }
}

/// The parts of a node passed to a registered component.
///
/// Keep the large component dispatch outside the recursive `materialize_node`.
/// Each level of the tree needs a stack frame. Adding the space for the
/// monomorphized builders to each frame could exhaust the default Rust test
/// thread stack even for ordinary nested layouts.
struct RegisteredMaterializeParts {
    refinement: StyleRefinement,
    behavior: Behavior,
    children: Children,
    slots: Slots,
    slot_specs: SlotSpecs,
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn materialize_registered_component(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    node: &SpecNode,
    identity: gpui::ElementId,
    component: crate::spec::RegisteredComponentSpec,
    inherited: gpui::Hsla,
    parts: Box<RegisteredMaterializeParts>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let RegisteredMaterializeParts {
        refinement,
        behavior,
        children,
        slots,
        slot_specs,
    } = *parts;
    let Some(descriptor) = runtime.component_registry().descriptor(component.id()) else {
        tracing::error!(
            "registered component `{}` has an unknown registry id {}",
            component.name(),
            component.id().as_u32()
        );
        return div()
            .child(format!("Unknown component: {}", component.name()))
            .into_any_element();
    };
    let mut resolve_element = |element, window: Option<&mut Window>, cx: Option<&mut App>| {
        let window =
            window.ok_or_else(|| anyhow::anyhow!("render Window authority is unavailable"))?;
        let cx = cx.ok_or_else(|| anyhow::anyhow!("render App authority is unavailable"))?;
        Ok(materialize_node(
            runtime, snapshot, arena, element, inherited, window, cx,
        ))
    };
    let child_specs = node
        .children()
        .iter()
        .map(|child| {
            let name = arena
                .node(*child)
                .and_then(SpecNode::component)
                .and_then(|component| match component {
                    Component::Registered(component) => Some(component.name()),
                    _ => None,
                });
            (*child, name)
        })
        .collect();
    // Each factory holds a snapshot lease and allocates an `Rc`. Most adapters
    // use eager slots, so create a factory only when the adapter asks for one
    // by name.
    let slot_factory_specs: crate::component_registry::SlotSpecs = match snapshot {
        Some(_) => slot_specs.iter().copied().collect(),
        None => SmallVec::new(),
    };
    let make_slot_factory = |slot: SpecId| {
        let snapshot = snapshot.cloned();
        let runtime = Rc::downgrade(runtime);
        crate::ComponentElementFactory::new(move |window, cx| {
            let runtime = runtime.upgrade().ok_or_else(|| {
                anyhow::anyhow!("component element factory runtime has been released")
            })?;
            let snapshot = snapshot
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("component element factory has no snapshot"))?;
            anyhow::ensure!(
                snapshot.belongs_to(&runtime),
                "component element factory belongs to a different runtime"
            );
            materialize_factory_subtree(&runtime, snapshot, slot, inherited, window, cx)
        })
    };
    let mut request =
        crate::MaterializeRequest::new(crate::component_registry::MaterializeRequestInit {
            component_name: component.name(),
            element_id: identity,
            payload: component.payload(),
            operations: node.ops(),
            runtime,
            resolve_element: &mut resolve_element,
            style: refinement,
            children,
            child_specs,
            slots,
            slot_factory_specs,
            make_slot_factory: &make_slot_factory,
            disabled: behavior.disabled,
            selected: behavior.selected,
            on_click: behavior.on_click,
            application_owner: snapshot.and_then(RenderSnapshot::application_owner),
        });
    request.attach_render_authority(window, cx);
    match descriptor.materializer().materialize(request) {
        Ok(element) => element,
        Err(error) => {
            tracing::error!("failed to materialize `{}`: {error:#}", component.name());
            FACTORY_MATERIALIZE_ERRORS.with(|frames| {
                if let Some(held) = frames.borrow_mut().last_mut()
                    && held.is_none()
                {
                    *held = Some(
                        error.context(format!("failed to materialize `{}`", component.name())),
                    );
                }
            });
            div()
                .child(format!("Failed to render {}", component.name()))
                .into_any_element()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn materialize_component(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    node: &SpecNode,
    id: SpecId,
    component: Component,
    inherited: gpui::Hsla,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    slots: Slots,
    slot_specs: SlotSpecs,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match component {
        Component::Registered(_) => {
            unreachable!("registered components dispatch before the built-in component match")
        }
        Component::ChildView(child) => child.view().clone().into_any_element(),
        Component::Div => flex_element(
            runtime,
            div(),
            id,
            refinement,
            behavior,
            states,
            children,
            window,
            cx,
        ),
        Component::HFlex => flex_element(
            runtime,
            h_flex(),
            id,
            refinement,
            behavior,
            states,
            children,
            window,
            cx,
        ),
        Component::VFlex => flex_element(
            runtime,
            v_flex(),
            id,
            refinement,
            behavior,
            states,
            children,
            window,
            cx,
        ),
        Component::Module(spec) => {
            let registry = spec.policy.modules();
            let component = registry
                .get(&spec.module)
                .and_then(|module| module.resolve_component(&spec.component));
            let Ok(component) = component else {
                tracing::warn!(
                    "component `{}.{}` was revoked before materialization",
                    spec.module,
                    spec.component
                );
                return div().into_any_element();
            };
            component.build(
                crate::ComponentArgs {
                    id: &spec.id,
                    props: &spec.props,
                    children: children.into_vec(),
                },
                window,
                cx,
            )
        }
        Component::TextView(spec) => {
            let mut view = match spec.format {
                crate::spec::TextViewFormat::Html => TextView::html(spec.id, spec.text),
                crate::spec::TextViewFormat::Markdown => TextView::markdown(spec.id, spec.text),
            }
            .style(TextViewStyle::from_theme(&Theme::global(cx)));
            if let Some(selectable) = behavior.selectable {
                view = view.selectable(selectable);
            }
            if let Some(scrollable) = behavior.text_scrollable {
                view = view.scrollable(scrollable);
            }
            if let Some(callback) = behavior.on_link_click {
                let route = crate::script_callback::ScriptCallbackRoute::new(
                    Rc::downgrade(runtime),
                    callback,
                );
                view = view.on_link_click(move |url, _event, window, cx| {
                    route.emit(crate::HostValue::from(url.to_string()), window, cx);
                });
            } else {
                view = view.on_link_click(|url, event, _, cx| {
                    // Preserve Base's activation behavior, but apply Shell's URL rules.
                    let activate = match event {
                        gpui::ClickEvent::Mouse(click) => {
                            matches!(click.up.button, MouseButton::Left | MouseButton::Middle)
                        }
                        gpui::ClickEvent::Keyboard(_) => true,
                        gpui::ClickEvent::Touch(click) => !click.long_press,
                    };
                    if activate && is_openable_url(url) {
                        cx.open_url(url);
                    }
                });
            }
            Styled::style(&mut view).refine(&refinement);
            text_view::with_policy(view, spec.policy).into_any_element()
        }
        Component::Text(value) => {
            // GPUI can render a string directly. A `div` would add a box to
            // every label. Text has no identity or interaction of its own, so
            // put roles and tab stops on its parent.
            warn_unhonoured_a11y(&behavior, "text", &[]);
            warn_without_surface("text", &refinement, &states, &children);
            SharedString::from(value).into_any_element()
        }
        Component::Button(id) => {
            warn_ignored_key(&behavior, "Button");
            warn_unhonoured_a11y(
                &behavior,
                "Button",
                &["track_focus", "tab_index", "tab_stop", "role"],
            );
            let mut button = Button::new(SharedString::from(id))
                .disabled(behavior.disabled)
                .selected(behavior.selected);

            if let Some(label) = behavior.accessibility_label.clone() {
                button = button.accessibility_label(label);
            }

            // Use Base's builders. `Button::render` uses these three fields to
            // build its focus handle and would overwrite GPUI's trait
            // settings.
            if let Some(focus) = tracked_focus(runtime, &behavior, "Button") {
                button = button.track_focus(&focus);
            }
            if let Some(index) = behavior.tab_index {
                button = button.tab_index(index);
            }
            if let Some(stop) = behavior.tab_stop {
                button = button.tab_stop(stop);
            }
            // Override the implicit `Role::Button` for controls such as menu
            // buttons.
            if let Some(role) = behavior.role {
                button = button.role(role);
            }

            if let Some(callback) = behavior.on_click {
                let runtime = Rc::downgrade(runtime);
                button = button.on_click(move |event, window, cx| {
                    dispatch_click(&runtime, callback, event, window, cx);
                });
            }

            let button = with_hover(button, &states);
            let button = with_active_and_focus(button, &states);
            let button = components::tooltip::with_tooltip(button, &behavior);
            let button = with_input_handlers(button, &behavior, runtime);
            finish(button, refinement, children)
        }
        Component::Link(id) => {
            warn_ignored_key(&behavior, "Link");
            // Base's `Link` always uses its own keyed focus handle. A
            // script-supplied handle wouldn't receive focus.
            warn_unhonoured_a11y(&behavior, "Link", &["tab_index", "tab_stop"]);
            let mut link = Link::new(SharedString::from(id)).disabled(behavior.disabled);
            if let Some(label) = behavior.accessibility_label.clone() {
                link = link.accessibility_label(label);
            }
            if let Some(index) = behavior.tab_index {
                link = link.tab_index(index);
            }
            if let Some(stop) = behavior.tab_stop {
                link = link.tab_stop(stop);
            }
            if let Some(href) = behavior.href.clone() {
                link = link
                    .href(href)
                    .open_with(|href, _, _, cx| cx.open_url(href));
            }
            if let Some(callback) = behavior.on_click {
                let runtime = Rc::downgrade(runtime);
                link = link.on_activate(move |event, window, cx| {
                    dispatch_click(&runtime, callback, event, window, cx);
                });
            }
            let link = with_hover(link, &states);
            let link = with_active_and_focus(link, &states);
            let link = with_input_handlers(link, &behavior, runtime);
            finish(link, refinement, children)
        }
        Component::Checkbox(id) => {
            warn_ignored_key(&behavior, "Checkbox");
            warn_unhonoured_a11y(
                &behavior,
                "Checkbox",
                &["track_focus", "tab_index", "tab_stop", "role"],
            );
            let mut checkbox = Checkbox::new(SharedString::from(id))
                .disabled(behavior.disabled)
                .checked(behavior.checked);

            if let Some(label) = behavior.accessibility_label.clone() {
                checkbox = checkbox.accessibility_label(label);
            }

            if let Some(focus) = tracked_focus(runtime, &behavior, "Checkbox") {
                checkbox = checkbox.track_focus(&focus);
            }
            if let Some(index) = behavior.tab_index {
                checkbox = checkbox.tab_index(index);
            }
            if let Some(stop) = behavior.tab_stop {
                checkbox = checkbox.tab_stop(stop);
            }
            // A checked menu item needs a different announcement from a
            // checkbox.
            if let Some(role) = behavior.role {
                checkbox = checkbox.role(role);
            }

            if let Some(callback) = behavior.on_change {
                let runtime = Rc::downgrade(runtime);
                checkbox = checkbox.on_change(move |state, _, window, cx| {
                    dispatch_change(
                        &runtime,
                        callback,
                        matches!(state, CheckboxState::Checked),
                        window,
                        cx,
                    );
                });
            }

            let checkbox = with_hover(checkbox, &states);
            let checkbox = with_active_and_focus(checkbox, &states);
            let checkbox = with_input_handlers(checkbox, &behavior, runtime);
            finish(checkbox, refinement, children)
        }
        Component::Switch(id) => {
            warn_ignored_key(&behavior, "Switch");
            // Like `Link`, `Switch` builds its own keyed focus handle and
            // announces `Role::Switch` itself.
            warn_unhonoured_a11y(&behavior, "Switch", &["tab_index", "tab_stop"]);
            let mut switch = Switch::new(SharedString::from(id))
                .disabled(behavior.disabled)
                .checked(behavior.checked);

            if let Some(index) = behavior.tab_index {
                switch = switch.tab_index(index);
            }
            if let Some(stop) = behavior.tab_stop {
                switch = switch.tab_stop(stop);
            }

            if let Some(callback) = behavior.on_change {
                let runtime = Rc::downgrade(runtime);
                switch = switch.on_change(move |checked, _, window, cx| {
                    dispatch_change(&runtime, callback, checked, window, cx);
                });
            }

            // Only `SwitchTrack` handles input. Warn about state styles on the
            // noninteractive switch root.
            if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
                tracing::warn!(
                    "state styles on a Switch are ignored; style the row around it instead"
                );
            }
            let switch = with_input_handlers(switch, &behavior, runtime);
            finish(switch, refinement, children)
        }
        Component::Tabs(id) => {
            components::tabs::tab_list(runtime, id, refinement, behavior, states, children)
        }
        Component::Tab(id) => {
            components::tabs::tab(runtime, id, refinement, behavior, states, children)
        }
        Component::Progress(id) => {
            components::progress::progress(id, refinement, behavior, states, children)
        }
        Component::ProgressTrack => {
            components::progress::progress_track(refinement, behavior, states, children)
        }
        Component::ProgressIndicator => {
            components::progress::progress_indicator(refinement, behavior, states, children)
        }
        Component::FpsMonitor => {
            components::fps::fps_monitor(refinement, behavior, states, children, window, cx)
        }
        Component::Radio(id) => {
            components::radio::radio(runtime, id, refinement, behavior, states, children)
        }
        Component::Toggle(id) => {
            components::toggle::toggle(runtime, id, refinement, behavior, states, children)
        }
        Component::RadioGroup(id) => {
            components::group::radio_group(id, refinement, behavior, states, children)
        }
        Component::ToggleGroup(id) => {
            components::group::toggle_group(id, refinement, behavior, states, children)
        }
        Component::Table(id) => {
            components::table::table(runtime, id, refinement, behavior, states, children)
        }
        Component::TableHeader(id) => {
            components::table::table_header(runtime, id, refinement, behavior, states, children)
        }
        Component::TableBody(id) => {
            components::table::table_body(runtime, id, refinement, behavior, states, children)
        }
        Component::TableRow(id, row_index) => components::table::table_row(
            runtime, id, row_index, refinement, behavior, states, children,
        ),
        Component::TableHead(id, column_index) => components::table::table_head(
            runtime,
            id,
            column_index,
            refinement,
            behavior,
            states,
            children,
        ),
        Component::TableCell(id, column_index) => components::table::table_cell(
            runtime,
            id,
            column_index,
            refinement,
            behavior,
            states,
            children,
        ),
        Component::TableCaption(id) => {
            components::table::table_caption(runtime, id, refinement, behavior, states, children)
        }
        Component::Resizable(id, axis) => components::resizable::panel_group(
            ChildSpecs {
                runtime,
                snapshot,
                arena,
                ids: node.children(),
                inherited,
            },
            id,
            axis,
            refinement,
            behavior,
            states,
            window,
            cx,
        ),
        // Base can render a panel only inside a group.
        Component::ResizablePanel => {
            components::resizable::orphan_panel(refinement, behavior, states, children)
        }
        Component::Slider(handle) => {
            components::slider::slider(runtime, handle, refinement, behavior, states, children)
        }
        Component::SliderTrack(handle) => components::slider::slider_track(
            runtime, handle, refinement, behavior, states, children,
        ),
        Component::SliderIndicator(handle) => components::slider::slider_indicator(
            runtime, handle, refinement, behavior, states, children, cx,
        ),
        Component::SliderThumb(handle) => components::slider::slider_thumb(
            runtime, handle, refinement, behavior, states, children, cx,
        ),
        Component::Collapsible => {
            components::collapsible::collapsible(refinement, behavior, states, slots, children)
        }
        Component::Popover(id) => {
            components::popover::popover(runtime, id, refinement, behavior, states, slots, children)
        }
        Component::HoverCard(id) => components::popover::hover_card(
            runtime, id, refinement, behavior, states, slots, children,
        ),
        Component::Popup(id) => {
            components::popover::popup(runtime, id, refinement, behavior, states, slots, children)
        }
        Component::Select(id) => {
            components::select::select(runtime, id, refinement, behavior, states, children)
        }
        Component::Combobox(id) => {
            components::select::combobox(runtime, id, refinement, behavior, states, children)
        }
        Component::DatePicker(id, focus) => components::select::date_picker(
            runtime, id, focus, refinement, behavior, states, children,
        ),
        Component::Svg(path) => {
            // GPUI paints an SVG only if its own style sets a text color.
            // Inheritance alone changes the text style passed to children.
            // Copy the resolved color onto the SVG so icons inherit the
            // surrounding text color unless they specify their own.
            warn_unhonoured_a11y(&behavior, "svg", &[]);
            let mut image = gpui::svg().path(SharedString::from(path));
            image.style().refine(&refinement);
            image.style().text.color = Some(inherited);
            image.into_any_element()
        }
        Component::Accordion(id) => {
            components::accordion::accordion(&id, refinement, behavior, children)
        }
        Component::AccordionItem => components::accordion::accordion_item(
            runtime, snapshot, arena, inherited, refinement, behavior, states, slot_specs,
            children, window, cx,
        ),
        Component::AccordionHeader => {
            components::accordion::orphan("AccordionHeader", "an AccordionItem's `header` slot")
        }
        Component::AccordionPanel => {
            components::accordion::orphan("AccordionPanel", "an AccordionItem's `panel` slot")
        }
        Component::AccordionTrigger(_) => components::accordion::orphan(
            "AccordionTrigger",
            "an AccordionHeader.new(trigger) call",
        ),
        Component::Pagination(id) => {
            components::pagination::pagination(&id, refinement, behavior, states, children)
        }
        Component::Avatar => components::avatar::avatar(
            runtime, snapshot, arena, inherited, refinement, behavior, states, slot_specs,
            children, window, cx,
        ),
        Component::AvatarImage(_) => components::avatar::orphan("AvatarImage"),
        Component::AvatarFallback => components::avatar::orphan("AvatarFallback"),
        Component::Image(path) => {
            warn_unhonoured_a11y(&behavior, "image", &[]);
            let mut image = gpui::img(SharedString::from(path));
            image.style().refine(&refinement);
            image.into_any_element()
        }
        Component::Path {
            fill,
            background,
            stroke_width,
        } => {
            warn_unhonoured_a11y(&behavior, "path", &[]);
            crate::path::NativePath::new(
                fill,
                background,
                stroke_width,
                node.ops().to_vec(),
                refinement,
            )
            .into_any_element()
        }
        Component::Scrollbar(id) => {
            components::scrollbar::scrollbar(id, refinement, behavior, states, children, window, cx)
        }
        Component::DockArea(handle) => {
            let hooks = behavior.dock_chrome;
            components::dock::dock_area(
                runtime, handle, hooks, refinement, behavior, states, children, window, cx,
            )
        }
        Component::DockContent => components::dock::dock_content(refinement, behavior, children),
        Component::VirtualList(spec) => components::virtual_list::virtual_list(
            runtime, &spec, refinement, behavior, states, children, window, cx,
        ),
        Component::List(spec) => components::list::list(
            runtime, &spec, refinement, behavior, states, children, window, cx,
        ),
        Component::Input(handle) => {
            // Focus the `InputState` on mouse down. A second handle on the
            // frame would receive focus without moving the caret.
            warn_unhonoured_a11y(&behavior, "Input", &[]);
            let Some(state) = runtime.entities().input(handle) else {
                tracing::error!("input handle {handle} is no longer live");
                return div().into_any_element();
            };

            // `Input` draws the text. `InputBase` provides the frame, focus
            // styling, and accessibility role.
            //
            // Set defaults before applying the script's styles. Center the
            // text vertically and fill the available width. Clicking anywhere
            // in the frame, including the padding, focuses the input.
            let focus_target = state.clone();
            let mut frame = InputBase::new(("gpui-shell-input", handle))
                .describes_text()
                .flex()
                .items_center()
                .w_full()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    focus_target.update(cx, |state, cx| state.focus(window, cx));
                });

            frame.style().refine(&refinement);
            frame.extend(children);
            let frame = with_hover(frame, &states);
            let frame = with_active_and_focus(frame, &states);
            let callbacks = crate::InlineTokenCallbacks::new(
                &state,
                behavior
                    .token
                    .map(|id| crate::ComponentElementCallback::from_runtime(runtime, id)),
                behavior
                    .on_token_click
                    .map(|id| crate::ComponentCallback::from_runtime(runtime, id)),
            )
            .with_hover(
                &state,
                behavior
                    .on_token_hover
                    .map(|id| crate::ComponentCallback::from_runtime(runtime, id)),
            );
            let input = callbacks.apply_hover(
                callbacks.apply(
                    Input::new(&state),
                    |input, render| input.token(move |token, window, cx| render(token, window, cx)),
                    |input, listen| {
                        input.on_token_click(move |event, window, cx| listen(event, window, cx))
                    },
                ),
                |input, listen| {
                    input.on_token_hover(move |event, window, cx| listen(event, window, cx))
                },
            );
            frame.child(input).into_any_element()
        }
        Component::OtpInput(handle) => components::otp_input::otp_input(
            runtime, handle, refinement, behavior, states, children, window, cx,
        ),
        Component::Textarea(handle) => {
            components::textarea::textarea(runtime, handle, refinement, behavior, states, children)
        }
        Component::NumberInput(handle) => components::number_input::number_input(
            runtime, snapshot, arena, handle, inherited, refinement, behavior, states, slot_specs,
            children, window, cx,
        ),
    }
}

fn materializes_slots(component: &Component, behavior: &Behavior) -> bool {
    // These components read slot descriptions directly. Building `NumberInput`
    // slots here would duplicate a subtree under the same ID. `Avatar` needs
    // the image path, and `AccordionItem` needs concrete types for its header,
    // trigger, and panel.
    if matches!(
        component,
        Component::NumberInput(_) | Component::Avatar | Component::AccordionItem
    ) {
        return false;
    }
    // A closed `Collapsible` can skip every slot. Popovers and hover cards
    // still need their triggers. Filter out only the content of an explicitly
    // closed popover above. Base owns the uncontrolled state.
    !matches!(component, Component::Collapsible) || behavior.open.unwrap_or(false)
}

fn finish<E>(mut element: E, refinement: StyleRefinement, children: Children) -> AnyElement
where
    E: Styled + ParentElement + IntoElement + 'static,
{
    element.style().refine(&refinement);
    element.extend(children);
    element.into_any_element()
}

/// Applies the hover style. Unlike `active`, it works without a stable element
/// id. A `Button` is already stateful but a `div()` becomes stateful only when
/// needed. Noninteractive components ignore state styles and log a `tracing`
/// warning instead of failing the render.
fn with_hover<E: InteractiveElement>(element: E, states: &StateStyles) -> E {
    match states.hover.clone() {
        Some(hover) => element.hover(move |mut style| {
            style.refine(&hover);
            style
        }),
        None => element,
    }
}

fn with_active_and_focus<E: StatefulInteractiveElement>(element: E, states: &StateStyles) -> E {
    let mut element = element;
    if let Some(active) = states.active.clone() {
        element = element.active(move |mut style| {
            style.refine(&active);
            style
        });
    }
    if let Some(focus) = states.focus.clone() {
        element = element.focus(move |mut style| {
            style.refine(&focus);
            style
        });
    }
    element
}

/// Resolves the focus handle the script supplied. Report a released handle
/// rather than silently switching to keyed focus. Otherwise
/// `handle.is_focused()` would check a different handle from the one the
/// element uses.
fn tracked_focus(
    runtime: &Rc<ShellRuntime>,
    behavior: &Behavior,
    component: &str,
) -> Option<gpui::FocusHandle> {
    resolve_focus(runtime, behavior.focus_handle, component, "track_focus")
}

/// The handle a `Select` or `Combobox` moves the keyboard to when it opens.
fn content_focus(
    runtime: &Rc<ShellRuntime>,
    behavior: &Behavior,
    component: &str,
) -> Option<gpui::FocusHandle> {
    resolve_focus(
        runtime,
        behavior.content_focus_handle,
        component,
        "content_focus_handle",
    )
}

fn resolve_focus(
    runtime: &Rc<ShellRuntime>,
    handle: Option<crate::entities::EntityHandle>,
    component: &str,
    method: &str,
) -> Option<gpui::FocusHandle> {
    let handle = handle?;
    let resolved = runtime.entities().focus(handle);
    if resolved.is_none() {
        tracing::error!(
            "the focus handle {handle} given to `{method}` on a {component} has been released; \
             the element keeps its own focus instead"
        );
    }
    resolved
}

/// Applies GPUI focus settings to elements that rely on GPUI for focus.
///
/// `Button`, `Checkbox`, `Radio`, `Toggle`, `Switch`, and `Link` use their own
/// `tab_index` and `tab_stop` builders. Their `render` methods build the focus
/// handle and would overwrite any setting applied here.
fn with_gpui_focus<E: InteractiveElement>(
    element: E,
    behavior: &Behavior,
    focus: Option<&gpui::FocusHandle>,
) -> E {
    let mut element = element;
    match focus {
        // Set `tab_index` and `tab_stop` on the tracked handle. GPUI reads
        // them from `Interactivity` only when it creates the handle itself.
        Some(handle) => {
            let mut handle = handle.clone();
            if let Some(index) = behavior.tab_index {
                // A tab index implies a tab stop, as GPUI's own does.
                handle = handle.tab_index(index).tab_stop(true);
            }
            // Second, so an explicit `tab_stop(false)` still wins.
            if let Some(stop) = behavior.tab_stop {
                handle = handle.tab_stop(stop);
            }
            element = element.track_focus(&handle);
        }
        None => {
            if let Some(index) = behavior.tab_index {
                element = element.tab_index(index);
            }
            if let Some(stop) = behavior.tab_stop {
                element = element.tab_stop(stop);
            }
        }
    }
    element
}

/// Installs the keyboard and pointer listeners together so a component cannot
/// omit half of its input support. GPUI listeners require
/// `InteractiveElement`. The `on_prepaint` canvas that records the bounds
/// needs `ParentElement`.
///
/// Pointer events depend on the hitbox and key events follow the focus path. A
/// `Tab` accepts no script focus handle, so it receives pointer presses but
/// not key events even with both listeners installed. The focus check reports
/// this limitation.
fn with_input_handlers<E>(element: E, behavior: &Behavior, runtime: &Rc<ShellRuntime>) -> E
where
    E: InteractiveElement + ParentElement,
{
    let mut element = element;
    if let Some(callback) = behavior.on_key_down {
        let runtime = Rc::downgrade(runtime);
        element = element.on_key_down(move |event, window, cx| {
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_key(callback, &event.keystroke, Some(event.is_held), window, cx);
            }
        });
    }
    if let Some(callback) = behavior.on_key_up {
        let runtime = Rc::downgrade(runtime);
        element = element.on_key_up(move |event, window, cx| {
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_key(callback, &event.keystroke, None, window, cx);
            }
        });
    }
    if let Some(callback) = behavior.on_modifiers_changed {
        let runtime = Rc::downgrade(runtime);
        element = element.on_modifiers_changed(move |event, window, cx| {
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_modifiers_changed(callback, event, window, cx);
            }
        });
    }
    // The pointer half. It needs the element's box for `local_position`, and
    // captures it only when something asked.
    if behavior.wants_pointer_geometry() {
        let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let writer = Rc::clone(&bounds);
        element = element.on_prepaint(move |value, _, _| writer.set(Some(value)));

        for (button, callback) in behavior.on_mouse_down.iter().copied() {
            let runtime = Rc::downgrade(runtime);
            let bounds = Rc::clone(&bounds);
            element = element.on_mouse_down(button, move |event, window, cx| {
                dispatch_mouse_button(&runtime, callback, event, bounds.get(), window, cx);
            });
        }
        for (button, callback) in behavior.on_mouse_up.iter().copied() {
            let runtime = Rc::downgrade(runtime);
            let bounds = Rc::clone(&bounds);
            element = element.on_mouse_up(button, move |event, window, cx| {
                dispatch_mouse_button(&runtime, callback, event, bounds.get(), window, cx);
            });
        }
        if let Some(callback) = behavior.on_mouse_down_out {
            let runtime = Rc::downgrade(runtime);
            let bounds = Rc::clone(&bounds);
            element = element.on_mouse_down_out(move |event, window, cx| {
                dispatch_mouse_button(&runtime, callback, event, bounds.get(), window, cx);
            });
        }
        if let Some(callback) = behavior.on_scroll_wheel {
            let runtime = Rc::downgrade(runtime);
            let bounds = Rc::clone(&bounds);
            element = element.on_scroll_wheel(move |event, window, cx| {
                let Some(runtime) = runtime.upgrade() else {
                    return;
                };
                // Convert lines to pixels using the window's line height so
                // the script always gets pixel deltas. Keep the original line
                // counts in `delta_lines` when available.
                let line_height = window.line_height();
                runtime.dispatch_scroll_wheel(
                    callback,
                    event,
                    line_height,
                    bounds.get(),
                    window,
                    cx,
                );
            });
        }
    }

    // Install the key context before the listeners so keymap predicates can
    // match against it.
    if let Some(context) = behavior.key_context.as_deref() {
        // Parse the context with GPUI. Log a malformed context but keep the
        // element and the rest of the frame.
        match gpui::KeyContext::try_from(context) {
            Ok(context) => element = element.key_context(context),
            Err(error) => {
                tracing::error!("`key_context(\"{context}\")` is not a valid key context: {error}")
            }
        }
    }
    // Use one GPUI listener for all actions on this element. GPUI matches by
    // `TypeId` and normally stops bubbling after the first match. Since every
    // script action is a `ShellAction`, separate listeners would let the first
    // one swallow actions meant for the others.
    //
    // Route by ID instead. Resume propagation for unknown IDs so an ancestor
    // can handle them.
    if !behavior.on_action.is_empty() {
        let runtime = Rc::downgrade(runtime);
        let handlers: SmallVec<[(SharedString, CallbackId); 1]> = behavior.on_action.clone();
        element = element.on_action::<crate::action::ShellAction>(move |action, window, cx| {
            let Some((_, callback)) = handlers
                .iter()
                .find(|(wanted, _)| wanted.as_ref() == action.id())
            else {
                cx.propagate();
                return;
            };
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_action(*callback, action.id(), window, cx);
            }
        });
    }
    element
}

/// Dispatches mouse presses and releases through the four fields shared by
/// `MouseDownEvent` and `MouseUpEvent`. `on_mouse_down_out` also uses
/// `MouseDownEvent`.
fn dispatch_mouse_button<E: MouseButtonEventFields>(
    runtime: &std::rc::Weak<ShellRuntime>,
    callback: CallbackId,
    event: &E,
    bounds: Option<Bounds<Pixels>>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(runtime) = runtime.upgrade() else {
        return;
    };
    runtime.dispatch_mouse_button(
        callback,
        event.button(),
        event.position(),
        event.click_count(),
        event.modifiers(),
        bounds,
        window,
        cx,
    );
}

/// The four fields a press and a release both carry.
trait MouseButtonEventFields {
    fn button(&self) -> MouseButton;
    fn position(&self) -> gpui::Point<Pixels>;
    fn click_count(&self) -> usize;
    fn modifiers(&self) -> gpui::Modifiers;
}

macro_rules! mouse_button_event_fields {
    ($event:ty) => {
        impl MouseButtonEventFields for $event {
            fn button(&self) -> MouseButton {
                self.button
            }
            fn position(&self) -> gpui::Point<Pixels> {
                self.position
            }
            fn click_count(&self) -> usize {
                self.click_count
            }
            fn modifiers(&self) -> gpui::Modifiers {
                self.modifiers
            }
        }
    };
}

mouse_button_event_fields!(gpui::MouseDownEvent);
mouse_button_event_fields!(gpui::MouseUpEvent);

/// Warns when a component cannot use an input handler. A script can still
/// record the call, but the listener would never reach GPUI. The log names the
/// method and suggests moving it to a wrapper. See also
/// [`components::tooltip::warn_unhonoured_tooltip`].
fn warn_unhonoured_input(component: &Component, behavior: &Behavior) {
    if honours_input(component) {
        return;
    }
    let asked = [
        ("on_key_down", behavior.on_key_down.is_some()),
        ("on_key_up", behavior.on_key_up.is_some()),
        (
            "on_modifiers_changed",
            behavior.on_modifiers_changed.is_some(),
        ),
        ("on_mouse_down", !behavior.on_mouse_down.is_empty()),
        ("on_mouse_up", !behavior.on_mouse_up.is_empty()),
        ("on_mouse_down_out", behavior.on_mouse_down_out.is_some()),
        ("on_scroll_wheel", behavior.on_scroll_wheel.is_some()),
        ("on_action", !behavior.on_action.is_empty()),
        ("key_context", behavior.key_context.is_some()),
    ];
    for (method, called) in asked {
        if called {
            tracing::warn!(
                "`{method}` is not wired on a {}: the shell installs GPUI's input listeners                  on the element it owns outright, which is a plain `div`, `h_flex` or                  `v_flex`. Wrap it and write `{method}` on the wrapper",
                component.name()
            );
        }
    }
}

/// Returns whether the shell calls [`with_input_handlers`] for this component.
///
/// Some components have no interactive base element (`Collapsible` and
/// `Progress`). Others already handle keyboard input (`Input`, `Select`, and
/// `OtpInput`), so a second set of listeners would conflict. To add support
/// for another component, add it here and call the helper in its builder.
fn honours_input(component: &Component) -> bool {
    matches!(
        component,
        Component::Div
            | Component::HFlex
            | Component::VFlex
            | Component::Button(_)
            | Component::Link(_)
            | Component::Checkbox(_)
            | Component::Switch(_)
            | Component::Radio(_)
            | Component::Toggle(_)
            | Component::Tabs(_)
            | Component::Tab(_)
    )
}

/// The accessibility semantics GPUI reads off the element itself.
fn with_aria<E: StatefulInteractiveElement>(element: E, behavior: &Behavior) -> E {
    let mut element = element;
    if let Some(role) = behavior.role {
        element = element.role(role);
    }
    if let Some(selected) = behavior.aria_selected {
        element = element.aria_selected(selected);
    }
    if behavior.aria_active_descendant {
        element = element.aria_active_descendant();
    }
    element
}

/// Warns about unsupported focus and accessibility settings. `honoured` lists
/// the settings the component applies through its own builders. Its `render`
/// method would overwrite the rest on `Interactivity`.
fn warn_unhonoured_a11y(behavior: &Behavior, component: &str, honoured: &[&str]) {
    let asked = [
        ("track_focus", behavior.focus_handle.is_some()),
        (
            "content_focus_handle",
            behavior.content_focus_handle.is_some(),
        ),
        ("tab_index", behavior.tab_index.is_some()),
        ("tab_stop", behavior.tab_stop.is_some()),
        ("role", behavior.role.is_some()),
        ("aria_selected", behavior.aria_selected.is_some()),
        ("aria_active_descendant", behavior.aria_active_descendant),
    ];
    for (method, called) in asked {
        if called && !honoured.contains(&method) {
            tracing::warn!(
                "`{method}` is not wired on a {component}: base's {component} owns this part \
                 of its own focus and accessibility. Put it on an element around it"
            );
        }
    }
}

/// Assigns an id to a `div` if the script names it or its styles or
/// behavior require one. Prefer the name. A node's position is stable for
/// the life of the snapshot but can change when the script reorders the tree.
// A scroll area needs window element state to share its position with an
// explicit `Scrollbar`.
#[allow(clippy::too_many_arguments)]
fn flex_element(
    runtime: &Rc<ShellRuntime>,
    element: gpui::Div,
    id: SpecId,
    refinement: StyleRefinement,
    behavior: Behavior,
    states: StateStyles,
    children: Children,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let element = with_hover(element, &states);
    if behavior.key.is_none()
        && !states.needs_identity()
        && !behavior.needs_identity()
        && behavior.on_click.is_none()
        && behavior.on_mouse_move.is_none()
        && behavior.on_hover.is_none()
        && behavior.on_key_down.is_none()
        && behavior.on_key_up.is_none()
        && behavior.on_modifiers_changed.is_none()
        && behavior.on_mouse_down.is_empty()
        && behavior.on_mouse_up.is_empty()
        && behavior.on_mouse_down_out.is_none()
        && behavior.on_scroll_wheel.is_none()
        && behavior.on_action.is_empty()
        && behavior.key_context.is_none()
        && !behavior.scroll_x
        && !behavior.scroll_y
    {
        return finish(element, refinement, children);
    }

    let scroll_x = behavior.scroll_x;
    let scroll_y = behavior.scroll_y;
    // Plain elements have no implicit focus or role. Scripts can use GPUI's
    // builders to define a listbox option, a toolbar, or a composite that
    // keeps focus on its container.
    let focus = tracked_focus(runtime, &behavior, "div");
    let identity = element_id(id, behavior.key.clone());
    let stateful = element.id(identity.clone());
    let stateful = with_gpui_focus(stateful, &behavior, focus.as_ref());
    let stateful = with_input_handlers(stateful, &behavior, runtime);
    let stateful = components::dock::with_commands(stateful, &behavior, runtime, cx);
    let stateful = with_aria(stateful, &behavior);
    let mut stateful = with_active_and_focus(stateful, &states);
    if !behavior.disabled
        && let Some(callback) = behavior.on_click
    {
        let runtime = Rc::downgrade(runtime);
        stateful = stateful.on_click(move |event, window, cx| {
            dispatch_click(&runtime, callback, event, window, cx);
        });
    }
    let bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
    let bounds_writer = Rc::clone(&bounds);
    let mut stateful = stateful.on_prepaint(move |value, _, _| bounds_writer.set(Some(value)));
    if let Some(callback) = behavior.on_mouse_move {
        let runtime = Rc::downgrade(runtime);
        let bounds = Rc::clone(&bounds);
        stateful = stateful.on_mouse_move(move |event, window, cx| {
            let Some(bounds) = bounds.get() else { return };
            let local = event.position - bounds.origin;
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_mouse_move(callback, event, local, bounds, window, cx);
            }
        });
    }
    if let Some(callback) = behavior.on_hover {
        let runtime = Rc::downgrade(runtime);
        let bounds = Rc::clone(&bounds);
        stateful = stateful.on_hover(move |hovered, window, cx| {
            if !should_dispatch_hover(*hovered, bounds.get(), window.mouse_position()) {
                return;
            }
            if let Some(runtime) = runtime.upgrade() {
                runtime.dispatch_change(callback, *hovered, window, cx);
            }
        });
    }
    let stateful = components::tooltip::with_tooltip(stateful, &behavior);
    if behavior.scrollbar {
        let mut stateful = stateful;
        stateful.style().refine(&refinement);
        stateful.extend(children);
        return match (scroll_x, scroll_y) {
            (true, true) => Scrollable::new(stateful, ScrollbarAxis::Both)
                .id(identity)
                .into_any_element(),
            (true, false) => Scrollable::new(stateful, ScrollbarAxis::Horizontal)
                .id(identity)
                .into_any_element(),
            (false, true) => Scrollable::new(stateful, ScrollbarAxis::Vertical)
                .id(identity)
                .into_any_element(),
            (false, false) => stateful.into_any_element(),
        };
    }
    // An explicit `Scrollbar` with the same name reads the scroll position
    // from this element's window state. With `overflow_*_scrollbar`, the inner
    // `Scrollable` manages its own position instead.
    let stateful = match (scroll_x, scroll_y) {
        (true, true) => {
            components::scrollbar::track_scroll_position(stateful, &identity, window, cx)
                .overflow_scroll()
        }
        (true, false) => {
            components::scrollbar::track_scroll_position(stateful, &identity, window, cx)
                .overflow_x_scroll()
        }
        (false, true) => {
            components::scrollbar::track_scroll_position(stateful, &identity, window, cx)
                .overflow_y_scroll()
        }
        (false, false) => stateful,
    };
    finish(stateful, refinement, children)
}

/// Returns whether to dispatch a hover transition. A callback can rebuild an
/// element under a stationary pointer before GPUI delivers the old snapshot's
/// exit event. Ignore that exit if the pointer is still inside the old bounds.
/// Keep all entries and exits outside those bounds.
fn should_dispatch_hover(
    hovered: bool,
    bounds: Option<Bounds<Pixels>>,
    mouse_position: gpui::Point<Pixels>,
) -> bool {
    hovered || !bounds.is_some_and(|bounds| bounds.contains(&mouse_position))
}

/// Builds the children of a slot whose parent resolves the slot type and
/// styles itself.
pub(in crate::materialize) fn materialize_children(
    runtime: &Rc<ShellRuntime>,
    snapshot: Option<&RenderSnapshot>,
    arena: &SpecArena,
    id: SpecId,
    inherited: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Children {
    let Some(node) = arena.node(id) else {
        return Children::new();
    };
    node.children()
        .iter()
        .map(|child| materialize_node(runtime, snapshot, arena, *child, inherited, window, cx))
        .collect()
}

/// Resolves slot styles, behavior, and nested slots. Samples motion under the
/// same element id as an ordinary node. Without this step, a call like
/// `AccordionPanel.new().transition("height", ...)` would register a
/// transition without animating the panel.
///
/// All slot builders use this helper to sample motion. The sampler needs the
/// current element during `request_layout`, `prepaint`, or `paint`. Tests that
/// inspect the description tree cannot see the resulting refinement.
///
/// Report unsupported state styles. The shell hands finished values to
/// `RenderOnce` components and has no `Interactivity` to attach hover, active,
/// or focus styles to.
pub(in crate::materialize) fn resolve_slot(
    arena: &SpecArena,
    slot: SpecId,
    part: &str,
    window: &mut Window,
    cx: &mut App,
) -> (StyleRefinement, Behavior, SlotSpecs) {
    let Some(node) = arena.node(slot) else {
        return (
            StyleRefinement::default(),
            Behavior::default(),
            SlotSpecs::new(),
        );
    };
    let (mut refinement, behavior, states, motions, inner) = resolve_ops(arena, node);
    apply_motion(
        element_id(slot, behavior.key.clone()),
        &motions,
        &mut refinement,
        window,
        cx,
    );
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a {part} are ignored: it is rebuilt from its description as a \
             value, so there is no interactive element here for a hover or a press to land \
             on. Put them on an element around it"
        );
    }
    (refinement, behavior, inner)
}

/// Takes the `SpecId` from the named slot so the component can build it
/// itself.
pub(in crate::materialize) fn take_slot_spec(slots: &mut SlotSpecs, name: &str) -> Option<SpecId> {
    slots
        .iter()
        .position(|(slot, _)| *slot == name)
        .map(|index| slots.remove(index).1)
}

/// Removes and returns the element in the named slot, if present.
fn take_slot(slots: &mut Slots, name: &str) -> Option<AnyElement> {
    slots
        .iter()
        .position(|(slot, _)| *slot == name)
        .map(|index| slots.remove(index).1)
}

/// Warns about unused slots. Filling a slot detaches its content from the
/// tree, so the content disappears if the component ignores it.
fn warn_unread_slots(slots: &Slots, component: &str) {
    for (name, _) in slots.iter() {
        tracing::warn!(
            "{component} has no `{name}` slot, so the element given to it is not rendered \
             at all: a slot element is not drawn as an ordinary child"
        );
    }
}

/// A control that already takes an identity from `new(id)` has nowhere to put a
/// second one. Saying so beats dropping it without a word.
fn warn_ignored_key(behavior: &Behavior, component: &str) {
    if let Some(key) = &behavior.key {
        tracing::warn!(
            "id(\"{key}\") is ignored on a {component}: it is already identified by the id \
             passed to {component}.new(...)"
        );
    }
}

/// The script's name for an element, or its address in the description.
fn element_id(id: SpecId, key: Option<SharedString>) -> gpui::ElementId {
    match key {
        Some(key) => gpui::ElementId::Name(key),
        None => gpui::ElementId::NamedInteger("gpui-shell".into(), id as u64),
    }
}

/// Resolves the identity used by native retained motion.
///
/// Controls and retained inputs already carry an identity that survives tree
/// reordering. Falling back to the snapshot position for them would make the
/// visual track jump to another control whenever a conditional sibling shifts
/// its `SpecId`.
fn motion_element_id(
    id: SpecId,
    key: Option<SharedString>,
    component: &Component,
) -> gpui::ElementId {
    match component {
        Component::Button(id)
        | Component::Link(id)
        | Component::Checkbox(id)
        | Component::Switch(id)
        | Component::Tabs(id)
        | Component::Tab(id)
        | Component::Progress(id)
        | Component::Radio(id)
        | Component::Toggle(id)
        | Component::RadioGroup(id)
        | Component::ToggleGroup(id)
        | Component::Popover(id)
        | Component::HoverCard(id)
        | Component::Popup(id)
        | Component::Select(id)
        | Component::Combobox(id)
        | Component::DatePicker(id, _) => gpui::ElementId::Name(id.clone().into()),
        Component::Table(id)
        | Component::TableHeader(id)
        | Component::TableBody(id)
        | Component::TableCaption(id)
        | Component::TableRow(id, _)
        | Component::TableHead(id, _)
        | Component::TableCell(id, _) => gpui::ElementId::Name(id.clone().into()),
        Component::Scrollbar(id) => gpui::ElementId::Name(id.clone().into()),
        // Use the same name for motion, scrollbar pairing, and scroll position
        // so they survive a reorder.
        Component::VirtualList(spec) => gpui::ElementId::Name(spec.id().to_owned().into()),
        Component::List(spec) => gpui::ElementId::Name(spec.id().to_owned().into()),
        // Use the group ID for both motion and panel sizes.
        Component::Resizable(id, _) => gpui::ElementId::Name(id.clone().into()),
        // Slider parts share a handle but need separate motion channels. A
        // range slider also has two thumbs, so let `SliderThumb` use the
        // script's `id(...)` or the fallback address below.
        Component::Slider(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-slider".into(), *handle)
        }
        Component::SliderTrack(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-slider-track".into(), *handle)
        }
        Component::SliderIndicator(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-slider-indicator".into(), *handle)
        }
        Component::Input(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-input".into(), *handle)
        }
        Component::Textarea(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-textarea".into(), *handle)
        }
        Component::NumberInput(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-number-input".into(), *handle)
        }
        Component::OtpInput(handle) => {
            gpui::ElementId::NamedInteger("gpui-shell-otp-input".into(), *handle)
        }
        _ => element_id(id, key),
    }
}

pub(in crate::materialize) fn resolve_ops(
    arena: &SpecArena,
    node: &SpecNode,
) -> (
    StyleRefinement,
    Behavior,
    StateStyles,
    SmallVec<[Motion; 2]>,
    SlotSpecs,
) {
    let mut refinement = StyleRefinement::default();
    let mut behavior = Behavior::default();
    let mut states = StateStyles::default();
    let mut motions = SmallVec::new();
    let mut slots = SlotSpecs::new();

    for op in node.ops() {
        match op {
            SpecOp::NullaryStyle(index) => {
                refinement = style::apply_nullary(*index, refinement);
            }
            SpecOp::ParamStyle(name, args) => {
                match style::apply_param(name, args, refinement.clone()) {
                    Ok(next) => refinement = next,
                    Err(error) => {
                        // Argument coercion already ran when the op was
                        // recorded, so reaching here means a host bug rather
                        // than a script error. Keep the frame renderable.
                        tracing::error!("style `{name}` failed during materialize: {error}");
                    }
                }
            }
            SpecOp::Method("transition", args) => {
                if let [
                    Bridged::Str(property),
                    Bridged::Number(duration),
                    Bridged::Number(delay),
                    Bridged::Str(easing),
                ] = args.as_slice()
                    && let Some(property) = MotionProperty::parse(property)
                {
                    set_motion(
                        &mut motions,
                        Motion {
                            property,
                            policy: MotionPolicy::Transition {
                                duration: checked_milliseconds(f64::from(*duration))
                                    .unwrap_or(Duration::ZERO),
                                delay: checked_milliseconds(f64::from(*delay))
                                    .unwrap_or(Duration::ZERO),
                                easing: easing.clone(),
                            },
                        },
                    );
                }
            }
            SpecOp::Method("spring", args) => {
                if let [
                    Bridged::Str(property),
                    Bridged::Number(response),
                    Bridged::Number(damping),
                    Bridged::Number(epsilon),
                ] = args.as_slice()
                    && let Some(property) = MotionProperty::parse(property)
                {
                    set_motion(
                        &mut motions,
                        Motion {
                            property,
                            policy: MotionPolicy::Spring {
                                response: checked_milliseconds(f64::from(*response))
                                    .unwrap_or(Duration::ZERO),
                                damping: *damping as f32,
                                epsilon: *epsilon as f32,
                            },
                        },
                    );
                }
            }
            SpecOp::Method(name, args) => {
                if !matches!(
                    *name,
                    "move_to"
                        | "line_to"
                        | "curve_to"
                        | "cubic_bezier_to"
                        | "arc_to"
                        | "close"
                        | "dash_array"
                ) {
                    apply_behavior(&mut behavior, name, args)
                }
            }
            SpecOp::StateStyle(name, node) => {
                let resolved = resolve_state(arena, *node);
                match *name {
                    "hover" => states.hover = Some(resolved),
                    "active" => states.active = Some(resolved),
                    "focus" => states.focus = Some(resolved),
                    // Range and OTP styles use the state-style operation
                    // because they also collect ordinary style refinements.
                    "range_style" => behavior.range_style = Some(resolved),
                    "cell_style" => behavior.cell_style = Some(resolved),
                    "cell_active_style" => behavior.cell_active_style = Some(resolved),
                    "caret_style" => behavior.caret_style = Some(resolved),
                    other => tracing::error!("unhandled state style `{other}`"),
                }
            }
            SpecOp::Callback(name, id) => match *name {
                "on_click" => behavior.on_click = Some(*id),
                "on_link_click" => behavior.on_link_click = Some(*id),
                "on_mouse_move" => behavior.on_mouse_move = Some(*id),
                "on_hover" => behavior.on_hover = Some(*id),
                "on_key_down" => behavior.on_key_down = Some(*id),
                "on_key_up" => behavior.on_key_up = Some(*id),
                "on_modifiers_changed" => behavior.on_modifiers_changed = Some(*id),
                // Encode the mouse button in the name so `SpecOp::Callback`
                // still needs only a static string and a handle.
                "on_mouse_down_left" => behavior.on_mouse_down.push((MouseButton::Left, *id)),
                "on_mouse_down_right" => behavior.on_mouse_down.push((MouseButton::Right, *id)),
                "on_mouse_down_middle" => behavior.on_mouse_down.push((MouseButton::Middle, *id)),
                "on_mouse_up_left" => behavior.on_mouse_up.push((MouseButton::Left, *id)),
                "on_mouse_up_right" => behavior.on_mouse_up.push((MouseButton::Right, *id)),
                "on_mouse_up_middle" => behavior.on_mouse_up.push((MouseButton::Middle, *id)),
                "on_mouse_down_out" => behavior.on_mouse_down_out = Some(*id),
                "on_scroll_wheel" => behavior.on_scroll_wheel = Some(*id),
                "on_resize" => behavior.on_resize = Some(*id),
                "on_change" => behavior.on_change = Some(*id),
                "token" => behavior.token = Some(*id),
                "on_token_click" => behavior.on_token_click = Some(*id),
                "on_token_hover" => behavior.on_token_hover = Some(*id),
                "on_step" => behavior.on_step = Some(*id),
                "on_open_change" => behavior.on_open_change = Some(*id),
                "on_confirm" => behavior.on_confirm = Some(*id),
                "on_dismiss" => behavior.on_dismiss = Some(*id),
                "on_item_click" => behavior.on_item_click = Some(*id),
                "on_item_secondary_click" => behavior.on_item_secondary_click = Some(*id),
                "tab_bar" => behavior.dock_chrome.tab_bar = Some(*id),
                "empty_group" => behavior.dock_chrome.empty_group = Some(*id),
                "drop_indicator" => behavior.dock_chrome.drop_indicator = Some(*id),
                "dock" => behavior.dock_chrome.dock = Some(*id),
                other => tracing::error!("unhandled callback `{other}` reached materialize"),
            },
            SpecOp::ActionCallback(id, callback) => {
                behavior.on_action.push((id.clone(), *callback))
            }
            SpecOp::RegisteredMethod(_) => {}
            // If a chain sets the same slot more than once, the last call
            // wins.
            SpecOp::Slot(name, slot) => match slots.iter_mut().find(|(held, _)| held == name) {
                Some(existing) => existing.1 = *slot,
                None => slots.push((*name, *slot)),
            },
        }
    }

    (refinement, behavior, states, motions, slots)
}

fn set_motion(motions: &mut SmallVec<[Motion; 2]>, motion: Motion) {
    if let Some(existing) = motions
        .iter_mut()
        .find(|existing| existing.property == motion.property)
    {
        *existing = motion;
    } else {
        motions.push(motion);
    }
}

fn apply_motion(
    identity: gpui::ElementId,
    motions: &[Motion],
    refinement: &mut StyleRefinement,
    window: &mut Window,
    cx: &mut App,
) {
    for motion in motions {
        let channel = motion.property.channel();
        match motion.property {
            MotionProperty::Opacity => {
                if let Some(target) = refinement.opacity {
                    refinement.opacity = Some(sample_f32(
                        identity.clone(),
                        channel,
                        target,
                        &motion.policy,
                        window,
                        cx,
                    ));
                }
            }
            MotionProperty::Width => animate_length(
                &mut refinement.size.width,
                identity.clone(),
                channel,
                &motion.policy,
                window,
                cx,
            ),
            MotionProperty::Height => animate_length(
                &mut refinement.size.height,
                identity.clone(),
                channel,
                &motion.policy,
                window,
                cx,
            ),
            MotionProperty::Left => animate_length(
                &mut refinement.inset.left,
                identity.clone(),
                channel,
                &motion.policy,
                window,
                cx,
            ),
            MotionProperty::Top => animate_length(
                &mut refinement.inset.top,
                identity.clone(),
                channel,
                &motion.policy,
                window,
                cx,
            ),
        }
    }
}

fn animate_length(
    target: &mut Option<Length>,
    identity: gpui::ElementId,
    channel: &'static str,
    policy: &MotionPolicy,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(Length::Definite(DefiniteLength::Absolute(AbsoluteLength::Pixels(pixels)))) = *target
    else {
        return;
    };
    let sampled = sample_pixels(identity, channel, pixels, policy, window, cx);
    *target = Some(sampled.into());
}

fn transition_policy(duration: Duration, delay: Duration, easing: &str) -> Transition {
    let policy = Transition::new(duration).delay(delay);
    match easing {
        "linear" => policy.ease(|value| value),
        "ease-in" => policy.ease(ease_in_cubic),
        "ease-in-out" => policy.ease(ease_in_out_cubic),
        _ => policy.ease(ease_out_cubic),
    }
}

fn sample_f32(
    identity: gpui::ElementId,
    channel: &'static str,
    target: f32,
    policy: &MotionPolicy,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    match policy {
        MotionPolicy::Transition {
            duration,
            delay,
            easing,
        } => transition(
            (identity, channel),
            target,
            transition_policy(*duration, *delay, easing),
            window,
            cx,
        ),
        MotionPolicy::Spring {
            response,
            damping,
            epsilon,
        } => spring(
            (identity, channel),
            target,
            Spring::new(*response)
                .with_damping(*damping)
                .with_epsilon(*epsilon),
            window,
            cx,
        ),
    }
}

fn sample_pixels(
    identity: gpui::ElementId,
    channel: &'static str,
    target: Pixels,
    policy: &MotionPolicy,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    match policy {
        MotionPolicy::Transition {
            duration,
            delay,
            easing,
        } => transition(
            (identity, channel),
            target,
            transition_policy(*duration, *delay, easing),
            window,
            cx,
        ),
        MotionPolicy::Spring {
            response,
            damping,
            epsilon,
        } => spring(
            (identity, channel),
            target,
            Spring::new(*response)
                .with_damping(*damping)
                .with_epsilon(*epsilon),
            window,
            cx,
        ),
    }
}

/// Resolves a detached state node into a style refinement. The call site
/// already reports operations other than styling.
fn resolve_state(arena: &SpecArena, node: SpecId) -> StyleRefinement {
    let Some(node) = arena.node(node) else {
        return StyleRefinement::default();
    };

    let mut refinement = StyleRefinement::default();
    for op in node.ops() {
        match op {
            SpecOp::NullaryStyle(index) => refinement = style::apply_nullary(*index, refinement),
            SpecOp::ParamStyle(name, args) => {
                if let Ok(next) = style::apply_param(name, args, refinement.clone()) {
                    refinement = next;
                }
            }
            _ => {}
        }
    }
    refinement
}

/// Reads a row or column count. A negative total is announced as zero.
fn whole_count(args: &[Bridged]) -> Option<usize> {
    args.first()
        .and_then(|value| value.as_f32().ok())
        .map(|count| count.max(0.0) as usize)
}

/// Reads a duration in milliseconds, the same unit as `transition` and a
/// toast's `timeout`. Negative durations become zero.
fn milliseconds(args: &[Bridged]) -> Option<Duration> {
    args.first()
        .and_then(|value| value.as_f32().ok())
        .and_then(|ms| checked_milliseconds(f64::from(ms)))
}

fn checked_milliseconds(ms: f64) -> Option<Duration> {
    ms.is_finite()
        .then(|| Duration::try_from_secs_f64(ms.max(0.0) / 1000.0).ok())
        .flatten()
}

/// The names `anchor(...)` accepts in `gpui::Anchor` declaration order. GPUI
/// provides no name table. The prelude and `sitka-gpui.d.ts` use these names,
/// and `anchor_from_name` must recognize each one.
pub(crate) const ANCHOR_NAMES: [&str; 8] = [
    "top_left",
    "top_right",
    "bottom_left",
    "bottom_right",
    "top_center",
    "bottom_center",
    "left_center",
    "right_center",
];

/// Returns the matching anchor or `None` for an unknown name.
pub(crate) fn anchor_from_name(name: &str) -> Option<gpui::Anchor> {
    match name {
        "top_left" => Some(gpui::Anchor::TopLeft),
        "top_right" => Some(gpui::Anchor::TopRight),
        "bottom_left" => Some(gpui::Anchor::BottomLeft),
        "bottom_right" => Some(gpui::Anchor::BottomRight),
        "top_center" => Some(gpui::Anchor::TopCenter),
        "bottom_center" => Some(gpui::Anchor::BottomCenter),
        "left_center" => Some(gpui::Anchor::LeftCenter),
        "right_center" => Some(gpui::Anchor::RightCenter),
        _ => None,
    }
}

/// Warns about styles and children on components that have no surface of their
/// own. Neither `Popover` nor `HoverCard` implements `Styled` or
/// `ParentElement`. Apply styles and add children to the trigger or content
/// instead.
fn warn_without_surface(
    component: &str,
    refinement: &StyleRefinement,
    states: &StateStyles,
    children: &Children,
) {
    if *refinement != StyleRefinement::default() {
        tracing::warn!(
            "styles on a {component} are ignored: it has no box of its own. Style the element \
             you gave to `trigger`, or the one you gave to `content`"
        );
    }
    if states.hover.is_some() || states.active.is_some() || states.focus.is_some() {
        tracing::warn!(
            "state styles on a {component} are ignored; put them on the element you gave to \
             `trigger`"
        );
    }
    if !children.is_empty() {
        tracing::warn!(
            "a {component} renders its `trigger` and `content` slots and nothing else, so the \
             {} ordinary children given to it are dropped",
            children.len()
        );
    }
}

/// Warns about unsupported builder calls. All elements share one prototype, so
/// scripts can set a hover delay on a popover or an overlay on a hover card
/// even though the component ignores the setting.
fn warn_unsupported(component: &str, methods: &[(&str, bool)]) {
    for (method, called) in methods {
        if *called {
            tracing::warn!(
                "`{method}` is not a {component} method: base's {component} has no such builder, \
                 so the call is dropped"
            );
        }
    }
}

/// Returns whether a chrome method names a dock command.
///
/// Each command starts with a handle for the dock area whose contexts it uses.
/// The prelude extracts the handle from the container object passed by the
/// script. The next argument identifies the group node or dock placement
/// within that area.
fn is_dock_command(name: &str) -> bool {
    matches!(
        name,
        "select_tab"
            | "close_panel"
            | "toggle_zoom"
            | "drag_tab"
            | "drop_tab"
            | "toggle_dock"
            | "resize_dock"
    )
}

fn dock_action(name: &str, args: &[Bridged]) -> Option<crate::dock::DockAction> {
    use crate::dock::{DockAction, DockCommand};

    let number = |index: usize| args.get(index).and_then(|value| value.as_f32().ok());
    let handle = |index: usize| {
        args.get(index).and_then(|value| match value {
            Bridged::Number(raw) if *raw >= 0.0 => Some(*raw as crate::entities::EntityHandle),
            _ => None,
        })
    };
    let whole = |index: usize| {
        number(index)
            .filter(|value| *value >= 0.0)
            .map(|value| value as usize)
    };
    let text = |index: usize| args.get(index).and_then(|value| value.as_str().ok());

    let dock = handle(0)?;
    let node = || handle(1);

    let command = match name {
        "select_tab" => DockCommand::SelectTab {
            node: node()?,
            index: whole(2)?,
        },
        "close_panel" => DockCommand::ClosePanel {
            node: node()?,
            panel: handle(2)?,
        },
        "toggle_zoom" => DockCommand::ToggleGroupZoom { node: node()? },
        "drag_tab" => DockCommand::DragTab {
            node: node()?,
            index: whole(2)?,
        },
        // A drop past the last tab has no index and appends the panel.
        "drop_tab" => DockCommand::DropTab {
            node: node()?,
            index: whole(2),
        },
        "toggle_dock" => DockCommand::ToggleDock {
            placement: dock_placement(text(1)?)?,
        },
        "resize_dock" => DockCommand::ResizeDock {
            placement: dock_placement(text(1)?)?,
        },
        _ => return None,
    };

    Some(DockAction::new(dock, command))
}

/// The four regions of an area, spelled as the persisted layout spells them.
pub(crate) fn dock_placement(name: &str) -> Option<gpui_base::dock::DockPlacement> {
    use gpui_base::dock::DockPlacement;
    match name {
        "center" => Some(DockPlacement::Center),
        "left" => Some(DockPlacement::Left),
        "right" => Some(DockPlacement::Right),
        "bottom" => Some(DockPlacement::Bottom),
        _ => {
            tracing::error!(
                "`{name}` is not a dock placement; expected \"center\", \"left\", \"right\" or \"bottom\""
            );
            None
        }
    }
}

fn apply_behavior(behavior: &mut Behavior, name: &str, args: &[Bridged]) {
    let flag = args.first().map(Bridged::is_truthy);
    // Handle dock commands separately so a malformed one can't fall through to
    // the ordinary behavior handlers.
    if is_dock_command(name) {
        match dock_action(name, args) {
            Some(action) => behavior.dock_commands.push(action),
            None => tracing::error!(
                "`{name}` did not name a container in a dock area; the command is dropped"
            ),
        }
        return;
    }
    match name {
        "accessibility_label" => {
            behavior.accessibility_label = args
                .first()
                .and_then(|value| value.as_str().ok())
                .map(SharedString::from);
        }
        "aria_level" => {
            behavior.aria_level = args
                .first()
                .and_then(|value| value.as_f32().ok())
                .map(|level| level.max(1.0) as usize);
        }
        "keep_mounted" => behavior.keep_mounted = flag.unwrap_or(true),
        "key_context" => {
            behavior.key_context = args
                .first()
                .and_then(|value| value.as_str().ok())
                .map(SharedString::from);
        }
        "id" => {
            behavior.key = args
                .first()
                .and_then(|value| value.as_str().ok())
                .map(SharedString::from);
        }
        "href" => {
            behavior.href = args
                .first()
                .and_then(|value| value.as_str().ok())
                .map(SharedString::from);
        }
        "disabled" => behavior.disabled = flag.unwrap_or(true),
        "selectable" => behavior.selectable = Some(flag.unwrap_or(true)),
        "scrollable" => behavior.text_scrollable = Some(flag.unwrap_or(true)),
        "selected" => behavior.selected = flag.unwrap_or(true),
        "checked" => behavior.checked = flag.unwrap_or(true),
        "value" => behavior.value = args.first().and_then(|value| value.as_f32().ok()),
        "indeterminate" => behavior.indeterminate = flag.unwrap_or(true),
        "pressed" => behavior.pressed = flag.unwrap_or(true),
        "start" => behavior.start = flag.unwrap_or(true),
        "overflow_scroll" => {
            behavior.scroll_x = true;
            behavior.scroll_y = true;
        }
        "overflow_x_scroll" => behavior.scroll_x = true,
        "overflow_y_scroll" => behavior.scroll_y = true,
        "overflow_scrollbar" => {
            behavior.scroll_x = true;
            behavior.scroll_y = true;
            behavior.scrollbar = true;
        }
        "overflow_x_scrollbar" => {
            behavior.scroll_x = true;
            behavior.scrollbar = true;
        }
        "overflow_y_scrollbar" => {
            behavior.scroll_y = true;
            behavior.scrollbar = true;
        }
        "mode" => {
            // Leave the mode unset to follow the theme.
            behavior.scrollbar_mode =
                args.first()
                    .and_then(|value| value.as_str().ok())
                    .and_then(|value| match value {
                        "scrolling" => Some(gpui_base::ScrollbarMode::Scrolling),
                        "hover" => Some(gpui_base::ScrollbarMode::Hover),
                        "always" => Some(gpui_base::ScrollbarMode::Always),
                        _ => None,
                    });
        }
        "scroll_size" => {
            // Accept both dimensions together so the thumb reflects one
            // consistent size.
            let width = args.first().and_then(|value| value.as_f32().ok());
            let height = args.get(1).and_then(|value| value.as_f32().ok());
            if let (Some(width), Some(height)) = (width, height) {
                behavior.scroll_size = Some(gpui::size(gpui::px(width), gpui::px(height)));
            }
        }
        "viewport_from_layout" => behavior.viewport_from_layout = true,
        "controls_right" => behavior.controls_right = true,
        "panel_visible" => behavior.visible = Some(flag.unwrap_or(true)),
        "panel_size" => {
            behavior.panel_size = args
                .first()
                .and_then(|value| value.as_f32().ok())
                .map(gpui::px);
        }
        "size_range" => {
            // Every panel has a minimum size (`PANEL_MIN_SIZE` by default). A
            // maximum is optional.
            if let Some(min) = args.first().and_then(|value| value.as_f32().ok()) {
                let max = args.get(1).and_then(|value| value.as_f32().ok());
                behavior.size_range = Some(gpui::px(min)..max.map_or(Pixels::MAX, gpui::px));
            }
        }
        "set_position" => {
            // An announcement needs both the position and the total.
            let position = args.first().and_then(|value| value.as_f32().ok());
            let size = args.get(1).and_then(|value| value.as_f32().ok());
            if let (Some(position), Some(size)) = (position, size) {
                behavior.position_in_set = Some((position as usize, size as usize));
            }
        }
        "axis" => {
            // Each grouping container supplies its own default orientation.
            behavior.axis = args
                .first()
                .and_then(|value| value.as_str().ok())
                .and_then(|value| match value {
                    "horizontal" => Some(gpui::Axis::Horizontal),
                    "vertical" => Some(gpui::Axis::Vertical),
                    _ => None,
                });
        }
        // `EntityHandle` fits in the 53 bits of integer precision in a
        // JavaScript number. Ignore malformed arguments to `track_scroll` and
        // `track_focus`. The list can still scroll using its own keyed
        // position, and Base provides its usual keyed focus.
        "track_scroll" => {
            behavior.virtual_scroll = match args.first() {
                Some(Bridged::Number(handle)) if *handle >= 0.0 && handle.fract() == 0.0 => {
                    Some(*handle as crate::entities::EntityHandle)
                }
                _ => None,
            };
        }
        "with_item_to_measure_index" => {
            behavior.item_to_measure_index = args
                .first()
                .and_then(|value| value.as_f32().ok())
                .filter(|index| *index >= 0.0 && index.fract() == 0.0)
                .map(|index| index as usize);
        }
        "track_focus" => {
            behavior.focus_handle = match args.first() {
                Some(Bridged::Number(handle)) if *handle >= 0.0 && handle.fract() == 0.0 => {
                    Some(*handle as crate::entities::EntityHandle)
                }
                _ => None,
            };
        }
        "content_focus_handle" => {
            behavior.content_focus_handle = match args.first() {
                Some(Bridged::Number(handle)) if *handle >= 0.0 && handle.fract() == 0.0 => {
                    Some(*handle as crate::entities::EntityHandle)
                }
                _ => None,
            };
        }
        "tab_index" => {
            behavior.tab_index = args
                .first()
                .and_then(|value| value.as_f32().ok())
                .map(|index| index as isize);
        }
        "tab_stop" => behavior.tab_stop = Some(flag.unwrap_or(true)),
        "role" => {
            behavior.role = args
                .first()
                .and_then(|value| value.as_str().ok())
                .and_then(crate::a11y::role_from_name);
        }
        "aria_selected" => behavior.aria_selected = Some(flag.unwrap_or(true)),
        "aria_active_descendant" => behavior.aria_active_descendant = true,
        "row_count" => behavior.row_count = whole_count(args),
        "column_count" => behavior.column_count = whole_count(args),
        "open" => behavior.open = Some(flag.unwrap_or(true)),
        "default_open" => behavior.default_open = flag.unwrap_or(true),
        "overlay_closable" => behavior.overlay_closable = Some(flag.unwrap_or(true)),
        // Keep the default anchor unless the script overrides it. Popovers
        // default to top left and hover cards to top center.
        "anchor" => {
            behavior.anchor = args
                .first()
                .and_then(|value| value.as_str().ok())
                .and_then(|value| anchor_from_name(value));
        }
        "frame_budget" => behavior.frame_budget = milliseconds(args),
        "mouse_button" => {
            behavior.mouse_button =
                args.first()
                    .and_then(|value| value.as_str().ok())
                    .and_then(|value| match value {
                        "left" => Some(MouseButton::Left),
                        "right" => Some(MouseButton::Right),
                        "middle" => Some(MouseButton::Middle),
                        _ => None,
                    });
        }
        "tooltip" => {
            behavior.tooltip = args
                .first()
                .and_then(|value| value.as_str().ok())
                .map(SharedString::from);
        }
        "open_delay" => behavior.open_delay = milliseconds(args),
        "close_delay" => behavior.close_delay = milliseconds(args),
        _ => tracing::error!("unhandled component method `{name}` reached materialize"),
    }
}

#[cfg(test)]
mod motion_identity_tests {
    use super::*;

    #[test]
    fn a_stale_hover_exit_is_suppressed_but_a_real_exit_is_dispatched() {
        use gpui::{point, px};

        let bounds = Bounds::from_corners(point(px(10.), px(20.)), point(px(110.), px(100.)));

        assert!(
            !should_dispatch_hover(false, Some(bounds), point(px(50.), px(60.))),
            "an outgoing snapshot must not clear hover while the pointer remains in its box"
        );
        assert!(
            should_dispatch_hover(false, Some(bounds), point(px(120.), px(60.))),
            "moving outside the box is a real hover exit"
        );
        assert!(
            should_dispatch_hover(true, Some(bounds), point(px(50.), px(60.))),
            "hover entries remain dispatchable"
        );
    }

    #[test]
    fn a_closed_collapsible_does_not_materialize_its_content_slot() {
        let mut behavior = Behavior::default();
        assert!(!materializes_slots(&Component::Collapsible, &behavior));

        behavior.open = Some(true);
        assert!(materializes_slots(&Component::Collapsible, &behavior));
        assert!(materializes_slots(&Component::Div, &Behavior::default()));
    }

    #[test]
    fn control_motion_uses_the_constructor_identity_instead_of_spec_position() {
        assert_eq!(
            motion_element_id(41, None, &Component::Button("save".into())),
            gpui::ElementId::Name("save".into())
        );
        assert_eq!(
            motion_element_id(7, None, &Component::Link("authorize".into())),
            gpui::ElementId::Name("authorize".into())
        );
        assert_eq!(
            motion_element_id(99, None, &Component::Checkbox("remember".into())),
            gpui::ElementId::Name("remember".into())
        );
    }

    #[test]
    fn retained_input_motion_uses_its_entity_handle() {
        assert_eq!(
            motion_element_id(41, None, &Component::Input(23)),
            gpui::ElementId::NamedInteger("gpui-shell-input".into(), 23)
        );
    }

    #[test]
    fn the_last_motion_policy_for_a_property_wins() {
        let mut motions = SmallVec::new();
        set_motion(
            &mut motions,
            Motion {
                property: MotionProperty::Left,
                policy: MotionPolicy::Transition {
                    duration: Duration::from_millis(100),
                    delay: Duration::ZERO,
                    easing: "linear".to_owned(),
                },
            },
        );
        set_motion(
            &mut motions,
            Motion {
                property: MotionProperty::Left,
                policy: MotionPolicy::Spring {
                    response: Duration::from_millis(300),
                    damping: 0.8,
                    epsilon: 0.001,
                },
            },
        );

        assert_eq!(motions.len(), 1);
        assert!(matches!(motions[0].policy, MotionPolicy::Spring { .. }));
    }

    /// Check the concrete element as Base does for its controls. `AnyElement`
    /// doesn't forward `a11y_role` or `write_a11y_info`. During prepaint it
    /// records the results in a tree only GPUI can inspect.
    #[test]
    fn accessibility_calls_land_where_gpui_reads_them() {
        use gpui::Element as _;

        let mut behavior = Behavior::default();
        apply_behavior(
            &mut behavior,
            "role",
            &[Bridged::Str("list_box_option".to_owned())],
        );
        apply_behavior(&mut behavior, "aria_selected", &[Bridged::Bool(true)]);
        apply_behavior(&mut behavior, "aria_active_descendant", &[]);

        let element = with_aria(div().id("option"), &behavior);
        assert_eq!(element.a11y_role(), Some(gpui::Role::ListBoxOption));

        let mut node = gpui::accesskit::Node::new(gpui::Role::Unknown);
        element.write_a11y_info(&mut node);
        assert_eq!(node.is_selected(), Some(true));
    }

    /// When an element tracks a focus handle, GPUI takes the tab order from
    /// the handle instead of the element.
    #[gpui::test]
    fn a_tracked_handle_carries_the_tab_order_the_element_would_have(
        cx: &mut gpui::TestAppContext,
    ) {
        let handle = cx.update(|cx| cx.focus_handle());

        let mut behavior = Behavior::default();
        apply_behavior(&mut behavior, "tab_index", &[Bridged::Number(3.0)]);
        let _ = with_gpui_focus(div().id("custom"), &behavior, Some(&handle));
        // Cloning the handle reads the window's focus map after the builders
        // have updated it.
        assert_eq!(handle.clone().tab_index, 3);
        assert!(
            handle.clone().tab_stop,
            "a tab index implies a tab stop, as GPUI's own does"
        );

        // `tab_stop(false)` cancels the implicit tab stop.
        let mut behavior = Behavior::default();
        apply_behavior(&mut behavior, "tab_index", &[Bridged::Number(3.0)]);
        apply_behavior(&mut behavior, "tab_stop", &[Bridged::Bool(false)]);
        let _ = with_gpui_focus(div().id("custom"), &behavior, Some(&handle));
        assert!(!handle.clone().tab_stop);
    }

    /// A name accepted by the prelude and TypeScript but missing from the
    /// parser would have no effect at runtime.
    #[test]
    fn every_declared_anchor_name_parses_back_to_a_variant() {
        for name in ANCHOR_NAMES {
            assert!(
                anchor_from_name(name).is_some(),
                "`{name}` is declared but does not parse"
            );
        }
        assert_eq!(anchor_from_name("top_left"), Some(gpui::Anchor::TopLeft));
        assert_eq!(
            anchor_from_name("right_center"),
            Some(gpui::Anchor::RightCenter)
        );
        assert_eq!(anchor_from_name("topLeft"), None);
        assert_eq!(anchor_from_name(""), None);
    }

    /// `default_open` applies when the script omits `open`, not when it
    /// explicitly sets `open(false)`.
    #[test]
    fn an_unsaid_open_state_is_not_a_closed_one() {
        let mut behavior = Behavior::default();
        assert_eq!(behavior.open, None);

        apply_behavior(&mut behavior, "open", &[Bridged::Bool(false)]);
        assert_eq!(behavior.open, Some(false));
    }

    #[test]
    fn a_delay_crosses_the_bridge_in_milliseconds() {
        let mut behavior = Behavior::default();
        apply_behavior(&mut behavior, "open_delay", &[Bridged::Number(250.0)]);
        assert_eq!(behavior.open_delay, Some(Duration::from_millis(250)));

        // Clamp negative delays to zero.
        apply_behavior(&mut behavior, "close_delay", &[Bridged::Number(-5.0)]);
        assert_eq!(behavior.close_delay, Some(Duration::ZERO));
    }

    #[test]
    fn boolean_behaviors_use_javascript_truthiness() {
        for falsy in [
            Bridged::Nil,
            Bridged::Bool(false),
            Bridged::Number(0.0),
            Bridged::Number(f64::NAN),
            Bridged::Str(String::new()),
        ] {
            let mut behavior = Behavior::default();
            apply_behavior(&mut behavior, "disabled", &[falsy]);
            assert!(!behavior.disabled);
        }

        for truthy in [
            Bridged::Bool(true),
            Bridged::Number(1.0),
            Bridged::Str("false".to_owned()),
        ] {
            let mut behavior = Behavior::default();
            apply_behavior(&mut behavior, "disabled", &[truthy]);
            assert!(behavior.disabled);
        }
    }
}

/// Reports the panel sizes of a resizable group in pixels. Base supplies the
/// `ResizableState` entity, but the script has no handle to it and needs only
/// the sizes.
fn dispatch_resize(
    runtime: &Weak<ShellRuntime>,
    callback: CallbackId,
    sizes: Vec<f32>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(runtime) = runtime.upgrade() else {
        return;
    };
    runtime.dispatch_resize(callback, sizes, window, cx);
}

fn dispatch_change(
    runtime: &Weak<ShellRuntime>,
    callback: CallbackId,
    checked: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(runtime) = runtime.upgrade() else {
        return;
    };
    runtime.dispatch_change(callback, checked, window, cx);
}

/// Dispatches `on_confirm` or `on_dismiss` with an empty payload. The combobox
/// root holds no value. Keeping the usual `(payload, cx)` signature lets
/// scripts write `(_, cx) => …` for either event.
fn dispatch_signal(
    runtime: &Weak<ShellRuntime>,
    callback: CallbackId,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(runtime) = runtime.upgrade() else {
        return;
    };
    runtime.dispatch_signal(callback, window, cx);
}

fn dispatch_click(
    runtime: &Weak<ShellRuntime>,
    callback: CallbackId,
    event: &gpui::ClickEvent,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(runtime) = runtime.upgrade() else {
        return;
    };
    runtime.dispatch_click(callback, event, window, cx);
}
