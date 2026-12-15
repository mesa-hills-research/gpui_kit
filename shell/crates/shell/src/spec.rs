//! The arena of element descriptions recorded by script builders.
//!
//! A script object cannot double as a GPUI element because
//! `RenderOnce::render` consumes `self` and `ParentElement::child` takes its
//! child by value. Instead the builder records operations here. During
//! `Render::render`, [`crate::materialize`] replays them to build GPUI
//! elements.
//!
//! The runtime resets its scratch arena before each script render. A
//! successful render freezes the arena into a
//! [`crate::snapshot::RenderSnapshot`] and leaves a fresh arena for the next
//! render. Reading the snapshot preserves it, so GPUI can replay the same
//! description across frames without entering the VM to rebuild it.

use std::{collections::HashSet, rc::Rc};

use gpui::SharedString;
use smallvec::SmallVec;

use crate::HostValue;
use crate::value::Bridged;

/// Index of a node inside a [`SpecArena`].
pub type SpecId = u32;

/// A hash of the description's structure without its values.
///
/// Changing a price, label, or handler identity leaves the fingerprint
/// unchanged. Taking a different branch, adding a node, or calling a different
/// style method changes it. A template could fill in the values instead of
/// rebuilding the description if the structure repeats (§20.7 of
/// `docs/gpui-shell.md`).
///
/// The runtime computes the hash while recording. A separate pass over
/// `arena.len()` nodes would add the very cost a template cache aims to remove
/// and distort the measurement.
///
/// Matching hashes suggest the structures match but cannot prove it. Different
/// structures can collide and the hash omits payloads a stricter comparison
/// might keep (see [`Component::shape`]). This is sufficient for a counter. A
/// cache that skips work must establish validity at the call site rather than
/// comparing hashes afterward (the first problem in §20.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct StructureFingerprint(u64);

/// Mixes one value into the fingerprint.
///
/// Recording each builder operation calls this two or three times. The cost of
/// SipHash in `DefaultHasher` would be significant against a minimum of about
/// 90 ns per recorded call (§20.6). SplitMix64's finalizer with the running
/// state rotated in takes only a few instructions. Changing one input bit can
/// affect every output bit.
#[inline]
fn mix(state: u64, value: u64) -> u64 {
    let mut hashed = state.rotate_left(23) ^ value.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    hashed ^= hashed >> 30;
    hashed = hashed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    hashed ^ (hashed >> 27)
}

/// Hashes a reflected method name by address and length.
///
/// Each builder method uses the same `&'static str` on every call. Mixing its
/// pointer once avoids hashing twenty bytes on the recording path. Including
/// the length distinguishes names that share a prefix in one interned block.
#[inline]
fn static_name(name: &'static str) -> u64 {
    mix(name.as_ptr() as u64, name.len() as u64)
}

/// Reduces a `Hash` value to a `u64` with [`mix`]. Used off the hot path for
/// enum discriminants and script-defined action names.
fn hashed<T: std::hash::Hash>(value: &T) -> u64 {
    #[derive(Default)]
    struct Mixer(u64);

    impl std::hash::Hasher for Mixer {
        fn finish(&self) -> u64 {
            self.0
        }

        fn write(&mut self, bytes: &[u8]) {
            for byte in bytes {
                self.0 = mix(self.0, u64::from(*byte));
            }
        }

        // Mix each discriminant once rather than one byte at a time.
        fn write_u8(&mut self, value: u8) {
            self.0 = mix(self.0, u64::from(value));
        }

        fn write_u16(&mut self, value: u16) {
            self.0 = mix(self.0, u64::from(value));
        }

        fn write_u32(&mut self, value: u32) {
            self.0 = mix(self.0, u64::from(value));
        }

        fn write_u64(&mut self, value: u64) {
            self.0 = mix(self.0, value);
        }

        fn write_usize(&mut self, value: usize) {
            self.0 = mix(self.0, value as u64);
        }

        fn write_i64(&mut self, value: i64) {
            self.0 = mix(self.0, value as u64);
        }

        fn write_isize(&mut self, value: isize) {
            self.0 = mix(self.0, value as u64);
        }
    }

    let mut mixer = Mixer::default();
    value.hash(&mut mixer);
    std::hash::Hasher::finish(&mixer)
}

/// Runtime-unique identifier for a script callback.
pub type CallbackId = u64;

/// Retained description of GPUI's reusable `Background` value.
#[derive(Clone, Debug, PartialEq)]
pub struct BackgroundSpec {
    pub kind: BackgroundKind,
    pub opacity: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BackgroundKind {
    Solid {
        color: String,
    },
    LinearGradient {
        angle: f32,
        from: (String, f32),
        to: (String, f32),
        color_space: String,
    },
    PatternSlash {
        color: String,
        width: f32,
        interval: f32,
    },
    Checkerboard {
        color: String,
        size: f32,
    },
}

#[derive(Clone)]
pub(crate) struct ModuleComponentSpec {
    pub(crate) module: SharedString,
    pub(crate) component: SharedString,
    pub(crate) id: SharedString,
    pub(crate) props: HostValue,
    pub(crate) policy: Rc<crate::policy::Policy>,
}

impl std::fmt::Debug for ModuleComponentSpec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ModuleComponentSpec")
            .field("module", &self.module)
            .field("component", &self.component)
            .field("id", &self.id)
            .field("props", &self.props)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ModuleComponentSpec {
    fn eq(&self, other: &Self) -> bool {
        self.module == other.module
            && self.component == other.component
            && self.id == other.id
            && self.props == other.props
            && Rc::ptr_eq(&self.policy, &other.policy)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextViewFormat {
    Html,
    Markdown,
}

/// A document keeps the authority of the script that described it. Image
/// loads happen in later native rendering phases, after the script scope ends.
#[derive(Clone)]
pub(crate) struct TextViewSpec {
    pub(crate) id: SharedString,
    pub(crate) text: SharedString,
    pub(crate) format: TextViewFormat,
    pub(crate) policy: Rc<crate::policy::Policy>,
}

impl std::fmt::Debug for TextViewSpec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TextViewSpec")
            .field("id", &self.id)
            .field("text", &self.text)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl PartialEq for TextViewSpec {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.text == other.text
            && self.format == other.format
            && Rc::ptr_eq(&self.policy, &other.policy)
    }
}

/// Which constructor produced a node.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Component {
    Div,
    HFlex,
    VFlex,
    Module(ModuleComponentSpec),
    TextView(TextViewSpec),
    /// A retained nested script view. The frozen description keeps the entity
    /// itself alive, so releasing the numeric handle cannot invalidate a frame
    /// that was already published.
    ChildView(ChildViewSpec),
    Text(String),
    #[allow(dead_code)] // Constructed by descriptor-driven QuickJS installation in the next layer.
    Registered(RegisteredComponentSpec),
    Button(String),
    Link(String),
    Checkbox(String),
    Switch(String),
    /// A scrollbar placed by the script. It shares a `ScrollHandle` in window
    /// element state with the scroll area of the same ID. This lets the bar
    /// sit beside a fixed header, span two panes, or control a list that draws
    /// no bar of its own.
    Scrollbar(String),
    /// A text input identified by its entity handle. The state outlives the
    /// description, so it supplies the identity instead of a separate ID.
    Input(crate::entities::EntityHandle),
    /// A multiline input identified by its entity handle like
    /// [`Component::Input`]. `TextareaState` needs a separate variant because
    /// the store distinguishes the two types and `Textarea::new` cannot accept
    /// an `InputState`.
    Textarea(crate::entities::EntityHandle),

    /// A spinbutton around the same `InputState` as [`Component::Input`]. The
    /// handle identifies a text state with a step, range, and numeric mask
    /// rather than a separate numeric state. The element describes only how
    /// the step buttons look and what pressing them does.
    NumberInput(crate::entities::EntityHandle),
    /// A fixed-length one-time code identified by its entity handle like
    /// [`Component::Input`]. The script leaves the cells to the materializer.
    /// Base draws none, and cells described by the script would show only the
    /// digits from its last render. See `materialize::components::otp_input`.
    OtpInput(crate::entities::EntityHandle),
    /// A vector image from the application's own directory.
    Svg(String),
    /// An accordion group with no visible elements of its own.
    Accordion(String),
    /// An item that connects a header and panel and passes its `open` state to
    /// both.
    AccordionItem,
    /// The heading that owns one item's trigger.
    AccordionHeader,
    /// The region an item reveals. Unmounted while shut unless
    /// `keep_mounted(true)` says otherwise.
    AccordionPanel,
    /// The button that asks for the opposite of the item's `open`.
    AccordionTrigger(String),
    /// A navigation landmark with an accessible label. The root draws nothing.
    ///
    /// The script supplies the page buttons. Base computes where the ellipses
    /// go, so the binding exports `pagination_items(...)` as a function rather
    /// than a component.
    Pagination(String),
    /// An avatar that displays only the script's `image` slot or its
    /// `fallback` slot when the image is missing.
    Avatar,
    /// The image slot of a [`Component::Avatar`]. Images load from the
    /// application directory as for [`Component::Image`].
    ///
    /// Base's `Avatar::image` accepts an `AvatarImage` rather than an element.
    /// A separate variant preserves the path needed to build that type.
    AvatarImage(String),
    /// An ordinary box for the fallback image. The script can supply initials,
    /// a shape, or an SVG.
    AvatarFallback,
    /// A full-color image from the application's own directory.
    Image(String),
    /// A native GPUI path. Its geometry is retained in method operations and
    /// resolved against final element bounds during prepaint.
    Path {
        fill: bool,
        background: BackgroundSpec,
        stroke_width: f32,
    },
    /// A stateless tab list. Each `Tab` receives its selected state and
    /// reports activation through `on_click`.
    Tabs(String),
    /// One tab in a [`Component::Tabs`].
    Tab(String),
    /// A progress bar root that announces the progress role and a value in
    /// `0..=100` but draws nothing. The script styles the visible
    /// [`Component::ProgressTrack`] and its [`Component::ProgressIndicator`].
    Progress(String),
    /// The groove of a progress bar. The surrounding [`Component::Progress`]
    /// supplies all accessibility semantics.
    ProgressTrack,
    /// The filled part of a progress bar. The script sizes it from the same
    /// value it passed to [`Component::Progress`].
    ProgressIndicator,
    /// The native per-window performance HUD supplied by `gpui-fps`.
    FpsMonitor,
    /// The slider root handles behavior and announces the value. Like
    /// [`Component::Input`], it uses an entity handle because the state
    /// identifies the slider and outlives the description. Only the three
    /// parts below draw anything.
    Slider(crate::entities::EntityHandle),
    /// The press and drag surface of a [`Component::Slider`].
    SliderTrack(crate::entities::EntityHandle),
    /// The groove. Only this part records the bounds used to interpret pointer
    /// positions. Without it the slider cannot move.
    SliderIndicator(crate::entities::EntityHandle),
    /// The knob. Its position along the axis is read from the state while it
    /// is materialized, never described by the script.
    SliderThumb(crate::entities::EntityHandle),
    /// A radio button that reports only transitions to checked. A radio cannot
    /// deselect itself, so Base drops the handler when the button is checked
    /// or disabled.
    Radio(String),
    /// A button that stays down. Controlled through `pressed`.
    Toggle(String),
    /// A group of radio buttons with no selection state of its own. Each
    /// button receives its checked state and reports changes through
    /// `on_change`.
    RadioGroup(String),
    /// A set of toggles announced as a toolbar. Like
    /// [`Component::RadioGroup`], the group holds no state. Each toggle holds
    /// its own.
    ToggleGroup(String),
    /// A semantic table root without a data source or delegate. The script
    /// nests groups, rows, and cells as in HTML.
    Table(String),
    /// The header row group of a [`Component::Table`].
    TableHeader(String),
    /// The body row group of a [`Component::Table`].
    TableBody(String),
    /// A row with a one-based index in the full table. Screen readers can
    /// locate it even when only part of the table is visible.
    TableRow(String, usize),
    /// A column header with a one-based column index.
    TableHead(String, usize),
    /// A data cell with a one-based column index.
    TableCell(String, usize),
    /// A slot that determines where to put a caption. It currently has no
    /// caption role.
    TableCaption(String),
    /// A row or column of panes the user can resize by dragging. Base fixes
    /// the axis in `h_resizable` or `v_resizable`. Every panel reads that axis
    /// and no builder can change it later.
    Resizable(String, gpui::Axis),
    /// One pane of a [`Component::Resizable`]. Base identifies each panel and
    /// its stored size by position in the group, so panels need no separate
    /// IDs.
    ResizablePanel,
    /// A region that renders its `content` slot only while open. It always
    /// renders ordinary children.
    Collapsible,
    /// An anchored surface with `trigger` and `content` slots. Clicks request
    /// changes to the open state. The script owns that state and receives
    /// notifications of pointer changes.
    Popover(String),
    /// A hover-triggered surface with the same two slots. It manages its own
    /// open state. The script sets only the delays after the pointer enters
    /// and leaves.
    HoverCard(String),
    /// The anchored surface used by [`Component::Popover`]. It measures the
    /// trigger, computes corner positions, defers painting above the window
    /// content, and snaps to window edges. It has no open state. The script
    /// opens it by filling the `content` slot and closes it by emptying that
    /// slot.
    Popup(String),
    /// A combobox root that manages the role, controlled `open` state, and
    /// keyboard focus transfer between trigger and popup content. It stores
    /// neither options nor a value.
    Select(String),
    /// A combobox root for an editable trigger. Base uses `Select` with the
    /// `Combobox` key context and the same combobox role.
    Combobox(String),
    /// A date picker with a focus handle for keyboard access to its trigger.
    /// Base requires the handle in `DatePicker::new` because the keyboard
    /// cannot reach the trigger without it. The calendar holds the date.
    DatePicker(String, crate::entities::EntityHandle),
    /// A dock layout identified by an entity handle like [`Component::Input`].
    /// The layout outlives each description. The user can change it without a
    /// script render.
    ///
    /// The script supplies panel entities and this node holds the chrome
    /// handlers (see [`crate::dock`]). The description needs no child nodes.
    DockArea(crate::entities::EntityHandle),
    /// A placeholder for dock content in script-defined chrome.
    ///
    /// Base passes a finished element to the chrome renderer and uses whatever
    /// the renderer returns. To show the content as well as the chrome, the
    /// renderer must place that element. An element cannot cross into script
    /// code, so `dock_content()` marks the position and the materializer
    /// inserts the element there.
    DockContent,
    /// A virtualized list. This node describes only the list. GPUI calls a row
    /// renderer during layout. See [`VirtualListSpec`] and the layout
    /// exception in [`crate::materialize`].
    VirtualList(Rc<VirtualListSpec>),
    /// GPUI's lazy lists. Like [`Component::VirtualList`], they get their
    /// items from a layout callback. `list` measures each item it draws so the
    /// script need not specify row heights. `uniform_list` measures one item
    /// and uses its height for the rest. See [`ListSpec`].
    List(Rc<ListSpec>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegisteredComponentSpec {
    id: crate::ComponentId,
    name: &'static str,
    payload: crate::ComponentPayload,
}

impl RegisteredComponentSpec {
    #[allow(dead_code)] // Constructed by descriptor-driven QuickJS installation in the next layer.
    pub fn new(
        id: crate::ComponentId,
        name: &'static str,
        payload: crate::ComponentPayload,
    ) -> Self {
        Self { id, name, payload }
    }

    pub fn id(&self) -> crate::ComponentId {
        self.id
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn payload(&self) -> &crate::ComponentPayload {
        &self.payload
    }
}

/// The retained entity mounted by `child_view(handle)`.
///
/// Equality and diagnostics use the runtime-unique handle. The frame keeps the
/// entity alive directly, so materialization needs no second lookup.
#[derive(Clone)]
pub struct ChildViewSpec {
    handle: crate::entities::EntityHandle,
    view: gpui::Entity<crate::view::ScriptView>,
}

impl ChildViewSpec {
    pub(crate) fn new(
        handle: crate::entities::EntityHandle,
        view: gpui::Entity<crate::view::ScriptView>,
    ) -> Self {
        Self { handle, view }
    }

    pub(crate) fn handle(&self) -> crate::entities::EntityHandle {
        self.handle
    }

    pub(crate) fn view(&self) -> &gpui::Entity<crate::view::ScriptView> {
        &self.view
    }
}

impl std::fmt::Debug for ChildViewSpec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChildViewSpec")
            .field("handle", &self.handle)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ChildViewSpec {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

/// The non-style parameters of a virtualized list.
///
/// Each frame clones a component per node. [`Component::VirtualList`] stores
/// these parameters in an [`Rc`] to avoid copying the vector of item sizes.
///
/// Base's `v_virtual_list` expects a `Size` per item and uses the vector
/// length as the item count. Passing that vector from a script would transfer
/// 100,000 numbers on every render of a 100,000-row list. Instead the script
/// supplies a count and either one size or a size per item. The runtime builds
/// the vector once during recording rather than on every frame.
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualListSpec {
    id: String,
    axis: gpui::Axis,
    sizes: Rc<Vec<gpui::Size<gpui::Pixels>>>,
    get_key: CallbackId,
    render_items: CallbackId,
}

impl VirtualListSpec {
    pub fn new(
        id: String,
        axis: gpui::Axis,
        sizes: Rc<Vec<gpui::Size<gpui::Pixels>>>,
        get_key: CallbackId,
        render_items: CallbackId,
    ) -> Self {
        Self {
            id,
            axis,
            sizes,
            get_key,
            render_items,
        }
    }

    /// Returns the list's GPUI ID. A `Scrollbar` uses this ID to find the
    /// list.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn axis(&self) -> gpui::Axis {
        self.axis
    }

    /// Returns one size per item. The length of the vector is the item count.
    pub fn sizes(&self) -> &Rc<Vec<gpui::Size<gpui::Pixels>>> {
        &self.sizes
    }

    /// Returns the ID of the callback that maps an item index to a stable key.
    pub fn get_key(&self) -> CallbackId {
        self.get_key
    }

    /// Returns the ID of the callback that describes a range of items.
    pub fn render_items(&self) -> CallbackId {
        self.render_items
    }
}

/// The type of lazy list described by a [`ListSpec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// A `gpui::list` measures every item it draws so row heights can vary.
    Measured,
    /// A `gpui::uniform_list` measures one item for the height of every row.
    Uniform,
}

/// The parameters of a `list` or `uniform_list` call for this frame.
///
/// Unlike a [`VirtualListSpec`], these lists need no size table. GPUI measures
/// the items, so the script supplies the count but no heights.
#[derive(Clone, Debug, PartialEq)]
pub struct ListSpec {
    id: String,
    kind: ListKind,
    item_count: usize,
    get_key: CallbackId,
    render_items: CallbackId,
}

impl ListSpec {
    pub fn new(
        id: String,
        kind: ListKind,
        item_count: usize,
        get_key: CallbackId,
        render_items: CallbackId,
    ) -> Self {
        Self {
            id,
            kind,
            item_count,
            get_key,
            render_items,
        }
    }

    /// Returns the ID supplied by the script. A `Scrollbar` uses this ID to
    /// find the list.
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn kind(&self) -> ListKind {
        self.kind
    }

    /// Returns the total number of items, including those outside the
    /// viewport.
    pub fn item_count(&self) -> usize {
        self.item_count
    }

    /// Returns the ID of the callback that maps an item index to a stable key.
    pub fn get_key(&self) -> CallbackId {
        self.get_key
    }

    /// Returns the ID of the callback that describes a range of items.
    pub fn render_items(&self) -> CallbackId {
        self.render_items
    }
}

impl Component {
    /// Returns the constructor's contribution to the [`StructureFingerprint`].
    ///
    /// The constructor determines the slots in a template. The string in
    /// `Text`, ID in `Button`, item count in `VirtualList`, and handle in
    /// `ChildView` are values that fill those slots. Only the constructor
    /// counts toward the structure.
    ///
    /// The discriminant can change between builds because the runtime compares
    /// fingerprints only for consecutive renders of one view in one process.
    fn shape(&self) -> u64 {
        match self {
            Component::Registered(component) => mix(59, u64::from(component.id().as_u32())),
            _ => hashed(&std::mem::discriminant(self)),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Component::Div => "div",
            Component::HFlex => "h_flex",
            Component::VFlex => "v_flex",
            Component::Module(_) => "module_component",
            Component::TextView(_) => "TextView",
            Component::ChildView(_) => "child_view",
            Component::Text(_) => "text",
            Component::Registered(component) => component.name(),
            Component::Button(_) => "Button",
            Component::Link(_) => "Link",
            Component::Checkbox(_) => "Checkbox",
            Component::Switch(_) => "Switch",
            Component::Scrollbar(_) => "Scrollbar",
            Component::Input(_) => "Input",
            Component::Textarea(_) => "Textarea",
            Component::NumberInput(_) => "NumberInput",
            Component::OtpInput(_) => "OtpInput",
            Component::Svg(_) => "svg",
            Component::Image(_) => "image",
            Component::Accordion(_) => "Accordion",
            Component::AccordionItem => "AccordionItem",
            Component::AccordionHeader => "AccordionHeader",
            Component::AccordionPanel => "AccordionPanel",
            Component::AccordionTrigger(_) => "AccordionTrigger",
            Component::Pagination(_) => "Pagination",
            Component::Avatar => "Avatar",
            Component::AvatarImage(_) => "AvatarImage",
            Component::AvatarFallback => "AvatarFallback",
            Component::Path { fill: true, .. } => "path fill",
            Component::Path { fill: false, .. } => "path stroke",
            Component::Tabs(_) => "Tabs",
            Component::Tab(_) => "Tab",
            Component::Progress(_) => "Progress",
            Component::ProgressTrack => "ProgressTrack",
            Component::ProgressIndicator => "ProgressIndicator",
            Component::FpsMonitor => "FpsMonitor",
            Component::Slider(_) => "Slider",
            Component::SliderTrack(_) => "SliderTrack",
            Component::SliderIndicator(_) => "SliderIndicator",
            Component::SliderThumb(_) => "SliderThumb",
            Component::Radio(_) => "Radio",
            Component::Toggle(_) => "Toggle",
            Component::RadioGroup(_) => "RadioGroup",
            Component::ToggleGroup(_) => "ToggleGroup",
            Component::Table(_) => "Table",
            Component::TableHeader(_) => "TableHeader",
            Component::TableBody(_) => "TableBody",
            Component::TableRow(..) => "TableRow",
            Component::TableHead(..) => "TableHead",
            Component::TableCell(..) => "TableCell",
            Component::TableCaption(_) => "TableCaption",
            Component::DockArea(_) => "dock_area",
            Component::DockContent => "dock_content",
            // Named after the constructor rather than the type, because the
            // axis is not a call a reader of the dump could otherwise see.
            Component::Resizable(_, gpui::Axis::Horizontal) => "h_resizable",
            Component::Resizable(_, gpui::Axis::Vertical) => "v_resizable",
            Component::ResizablePanel => "resizable_panel",
            Component::Collapsible => "Collapsible",
            Component::Popover(_) => "Popover",
            Component::HoverCard(_) => "HoverCard",
            Component::Popup(_) => "Popup",
            Component::Select(_) => "Select",
            Component::Combobox(_) => "Combobox",
            Component::DatePicker(..) => "DatePicker",
            // Use the constructor name so the dump shows the axis.
            Component::VirtualList(spec) => match spec.axis() {
                gpui::Axis::Vertical => "v_virtual_list",
                gpui::Axis::Horizontal => "h_virtual_list",
            },
            Component::List(spec) => match spec.kind() {
                ListKind::Measured => "list",
                ListKind::Uniform => "uniform_list",
            },
        }
    }
}

/// One recorded builder call.
#[derive(Clone, Debug, PartialEq)]
pub enum SpecOp {
    /// A no-argument style method, addressed by index into the reflection table.
    NullaryStyle(u16),
    /// A style method that takes arguments.
    ParamStyle(&'static str, SmallVec<[Bridged; 2]>),
    /// A component behavior method.
    Method(&'static str, SmallVec<[Bridged; 2]>),
    /// A method recorded by a registered descriptor. Its erased payload is
    /// interpreted only by the adapter that registered the component.
    RegisteredMethod(crate::RecordedComponentMethod),
    /// An event handler pointing into the callback arena.
    Callback(&'static str, CallbackId),
    /// A handler for a named script action.
    ///
    /// [`SpecOp::Callback`] requires a `&'static str`, but the script defines
    /// action names at runtime. A separate operation avoids leaking one
    /// interned string for every distinct name introduced across reloads.
    ActionCallback(SharedString, CallbackId),
    /// A hover, active, or focus style recorded on a detached node. Reusing
    /// ordinary style methods avoids a second syntax for style values.
    StateStyle(&'static str, SpecId),
    /// An element the component places separately from its children. Examples
    /// include collapsible content, a popover trigger, and number input
    /// buttons.
    ///
    /// Filling the slot detaches the element from the tree. The component can
    /// then render it elsewhere or omit it without also drawing it as an
    /// ordinary child. A single `children` list cannot express that choice.
    Slot(&'static str, SpecId),
}

impl SpecOp {
    /// Returns the contribution of this call to the [`StructureFingerprint`].
    ///
    /// The hash identifies the call by its reflection table index for a style
    /// with no arguments or by its method name otherwise.
    /// [`SpecArena::attach`] hashes the tree separately to distinguish
    /// operations on different nodes.
    ///
    /// Arguments are excluded because a template can accommodate changes to
    /// colors, lengths, and labels. Each render creates a new [`CallbackId`]
    /// that expires with its snapshot generation (`snapshot.rs`). Including
    /// that ID would make every description with a handler appear to change
    /// structure on every render.
    fn shape(&self) -> u64 {
        match self {
            SpecOp::NullaryStyle(index) => mix(1, u64::from(*index)),
            SpecOp::ParamStyle(name, _) => mix(2, static_name(name)),
            SpecOp::Method(name, _) => mix(3, static_name(name)),
            SpecOp::RegisteredMethod(method) => mix(3, static_name(method.name())),
            SpecOp::Callback(name, _) => mix(4, static_name(name)),
            // Action names come from the script at runtime. Hash the bytes
            // because the names have no stable address.
            SpecOp::ActionCallback(name, _) => mix(5, hashed(&name.as_bytes())),
            // Include the detached node so the shape covers both the hover
            // style and its declarations.
            SpecOp::StateStyle(name, id) => mix(mix(6, static_name(name)), u64::from(*id)),
            SpecOp::Slot(name, id) => mix(mix(7, static_name(name)), u64::from(*id)),
        }
    }
}

/// The constructor, recorded operations, and children of one element.
///
/// Private fields and accessors allow a description to gain a stable key,
/// dependency metadata, or source span without breaking callers across a crate
/// boundary. See “Public Data Types Across the Seam” in
/// `docs/ARCHITECTURE.md`.
#[derive(Clone, Debug, Default)]
pub struct SpecNode {
    component: Option<Component>,
    ops: SmallVec<[SpecOp; 8]>,
    children: SmallVec<[SpecId; 4]>,
}

impl SpecNode {
    /// Returns the constructor for this node. Treat `None` as an absent node.
    /// Only a node that was never pushed can have no constructor.
    pub fn component(&self) -> Option<&Component> {
        self.component.as_ref()
    }

    /// The builder calls recorded on it, in the order the script made them.
    pub fn ops(&self) -> &[SpecOp] {
        &self.ops
    }

    /// The nodes attached to it, in order.
    pub fn children(&self) -> &[SpecId] {
        &self.children
    }
}

/// The rows described by one call to a virtual list's item renderer.
///
/// Each batch has an arena separate from the runtime's scratch arena. The
/// scratch arena belongs to the current script render and resets before the
/// next one. Layout materializes and drops the batch in the same pass, so its
/// descriptions cannot outlive the frame or refer to nodes in another batch.
pub struct ItemSpecs {
    arena: SpecArena,
    roots: SmallVec<[SpecId; 16]>,
    keys: Vec<String>,
}

impl ItemSpecs {
    pub(crate) fn new(arena: SpecArena, roots: SmallVec<[SpecId; 16]>, keys: Vec<String>) -> Self {
        Self { arena, roots, keys }
    }

    pub fn arena(&self) -> &SpecArena {
        &self.arena
    }

    /// One root per item, in the order the script returned them.
    pub fn roots(&self) -> &[SpecId] {
        &self.roots
    }

    /// One stable domain key per item, in the same order as [`Self::roots`].
    pub fn keys(&self) -> &[String] {
        &self.keys
    }
}

/// One of the three locations where a [`crate::spec::Template`] can write a
/// call argument into a node.
///
/// A node may record the same method twice. The operation index distinguishes
/// the two slots even when their names match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SlotSite {
    /// The string `.child(value)` records on a [`Component::Text`] node.
    Text,
    /// One argument of a recorded [`SpecOp::ParamStyle`] or [`SpecOp::Method`].
    Argument { op: u16, argument: u8 },
    /// The [`CallbackId`] of a recorded [`SpecOp::Callback`]. Each call needs
    /// a fresh ID. Templates save the cost of constructing the surrounding
    /// structure but not the handler.
    Handler { op: u16 },
}

/// A template position and the argument that fills it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slot {
    node: SpecId,
    site: SlotSite,
    /// The index of the template parameter whose sentinel came to rest here.
    argument: u16,
}

impl Slot {
    pub(crate) fn new(node: SpecId, site: SlotSite, argument: u16) -> Self {
        Self {
            node,
            site,
            argument,
        }
    }

    pub(crate) fn node(&self) -> SpecId {
        self.node
    }

    pub(crate) fn site(&self) -> SlotSite {
        self.site
    }

    pub(crate) fn argument(&self) -> u16 {
        self.argument
    }
}

/// What a call writes into one slot.
#[derive(Clone, Debug)]
pub(crate) enum SlotValue {
    Text(String),
    Value(Bridged),
    Handler(CallbackId),
}

/// A description recorded once with slots for each call's values (§20.7).
///
/// The runtime runs the script's template body once with a sentinel for each
/// parameter. To instantiate the template, it grafts the structure into the
/// live arena and writes the arguments into [`Self::slots`]. This step runs no
/// script.
///
/// A handler slot gets a fresh [`CallbackId`] per call. Storing a closure in
/// the template would capture the first call's values for the lifetime of the
/// template.
pub(crate) struct Template {
    arena: SpecArena,
    root: SpecId,
    slots: Vec<Slot>,
    arity: usize,
    /// The application generation that defined the template.
    ///
    /// Templates outlive individual renders. Releasing a generation drops its
    /// templates along with its callbacks and tasks. Otherwise every hot
    /// reload would add another entry for every `template(...)` call site.
    /// Only test runtimes without an application generation use `None`.
    application: Option<Rc<crate::runtime::ApplicationGeneration>>,
}

impl Template {
    pub(crate) fn new(
        arena: SpecArena,
        root: SpecId,
        slots: Vec<Slot>,
        arity: usize,
        application: Option<Rc<crate::runtime::ApplicationGeneration>>,
    ) -> Self {
        Self {
            arena,
            root,
            slots,
            arity,
            application,
        }
    }

    /// Returns whether the specified application generation owns this
    /// template.
    pub(crate) fn belongs_to(
        &self,
        application: &Rc<crate::runtime::ApplicationGeneration>,
    ) -> bool {
        self.application
            .as_ref()
            .is_some_and(|owner| Rc::ptr_eq(owner, application))
    }

    pub(crate) fn arena(&self) -> &SpecArena {
        &self.arena
    }

    pub(crate) fn root(&self) -> SpecId {
        self.root
    }

    pub(crate) fn slots(&self) -> &[Slot] {
        &self.slots
    }

    pub(crate) fn arity(&self) -> usize {
        self.arity
    }
}

/// Element descriptions for one script render.
#[derive(Default)]
pub struct SpecArena {
    nodes: Vec<SpecNode>,
    /// Total virtual rows whose native size records this render owns.
    virtual_items: usize,
    /// Nodes already attached to a parent. Rejecting reuse enforces Rust's
    /// move semantics in a garbage-collected language.
    parented: Vec<bool>,
    /// Nodes consumed by an operation instead of a parent. They can still
    /// receive operations but cannot join the tree. Examples include state
    /// style declarations and elements in named slots.
    claimed: Vec<bool>,
    /// Retained view handles already described in this snapshot. GPUI cannot
    /// mount one entity at two positions in the same tree.
    mounted_views: HashSet<crate::entities::EntityHandle>,
    /// The shape of everything recorded so far. See [`StructureFingerprint`].
    structure: u64,
}

impl SpecArena {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drops every node. The runtime resets only the scratch arena at the
    /// start of a script render. Published snapshots remain intact.
    pub fn reset(&mut self) {
        self.nodes.clear();
        self.parented.clear();
        self.claimed.clear();
        self.mounted_views.clear();
        self.virtual_items = 0;
        self.structure = 0;
    }

    /// Returns the recorded structure without the values.
    ///
    /// Compare published snapshots rather than scratch arenas because the next
    /// render resets the scratch arena.
    pub(crate) fn structure(&self) -> StructureFingerprint {
        StructureFingerprint(self.structure)
    }

    pub(crate) fn claim_virtual_items(&mut self, count: usize, limit: usize) -> bool {
        let Some(total) = self.virtual_items.checked_add(count) else {
            return false;
        };
        if total > limit {
            return false;
        }
        self.virtual_items = total;
        true
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn push(&mut self, component: Component) -> SpecId {
        self.structure = mix(self.structure, component.shape());
        self.nodes.push(SpecNode {
            component: Some(component),
            ..Default::default()
        });
        self.parented.push(false);
        self.claimed.push(false);
        (self.nodes.len() - 1) as SpecId
    }

    /// Records a retained child view. Rejects a second mount in the same
    /// description before the shell can publish the snapshot.
    pub(crate) fn push_child_view(&mut self, child: ChildViewSpec) -> Result<SpecId, SpecError> {
        if !self.mounted_views.insert(child.handle()) {
            return Err(SpecError::DuplicateChildView);
        }
        Ok(self.push(Component::ChildView(child)))
    }

    /// Records a dock area. Rejects a second `dock_area(...)` for the same
    /// entity.
    ///
    /// GPUI cannot mount one entity twice in a tree. Dock areas and child
    /// views share the same table because their handles come from one store
    /// that never reuses IDs.
    pub(crate) fn push_dock_area(
        &mut self,
        handle: crate::entities::EntityHandle,
    ) -> Result<SpecId, SpecError> {
        if !self.mounted_views.insert(handle) {
            return Err(SpecError::DuplicateChildView);
        }
        Ok(self.push(Component::DockArea(handle)))
    }

    pub fn node(&self, id: SpecId) -> Option<&SpecNode> {
        self.nodes.get(id as usize)
    }

    pub fn push_op(&mut self, id: SpecId, op: SpecOp) -> Result<(), SpecError> {
        self.check_live(id)?;
        // Rejected calls must leave the fingerprint unchanged.
        self.structure = mix(self.structure, op.shape());
        self.nodes[id as usize].ops.push(op);
        Ok(())
    }

    /// Marks a node as consumed by an operation. A claimed node can no longer
    /// be attached to a parent.
    pub fn claim(&mut self, id: SpecId) -> Result<(), SpecError> {
        self.ensure_claimable(id)?;
        self.structure = mix(self.structure, mix(8, u64::from(id)));
        self.claimed[id as usize] = true;
        Ok(())
    }

    /// Checks whether [`Self::claim`] would succeed without claiming the node.
    pub(crate) fn ensure_claimable(&self, id: SpecId) -> Result<(), SpecError> {
        self.check_live(id)?;
        if self.claimed[id as usize] {
            return Err(SpecError::Claimed);
        }
        Ok(())
    }

    /// Attaches `child` to `parent`. The child can no longer take children of
    /// its own.
    pub fn attach(&mut self, parent: SpecId, child: SpecId) -> Result<(), SpecError> {
        self.check_live(parent)?;
        self.check_live(child)?;
        if self.claimed[child as usize] {
            return Err(SpecError::Claimed);
        }
        if parent == child {
            return Err(SpecError::SelfParent);
        }
        // The same nodes can form different trees. Include their arrangement
        // so a template for one tree won't match another.
        self.structure = mix(
            mix(self.structure, u64::from(parent)),
            u64::from(child) ^ (1 << 32),
        );
        self.parented[child as usize] = true;
        self.nodes[parent as usize].children.push(child);
        Ok(())
    }

    /// Copies a template's nodes into this arena and returns the new root ID.
    ///
    /// This step instantiates the structure without running scripts,
    /// transferring values across the bridge, or interpreting builder methods.
    /// Template IDs are consecutive and start at zero. Adding the same offset
    /// to each copied ID preserves node order.
    ///
    /// Copies retain the original `parented` and `claimed` flags. Interior
    /// nodes are already in use, so only the root can be attached. This
    /// enforces the same single-use rule as for a subtree described directly.
    pub(crate) fn graft(&mut self, template: &Template) -> SpecId {
        let base = self.nodes.len() as SpecId;
        let source = &template.arena;

        self.nodes.reserve(source.nodes.len());
        for node in &source.nodes {
            let mut node = node.clone();
            for child in &mut node.children {
                *child += base;
            }
            for op in &mut node.ops {
                match op {
                    SpecOp::StateStyle(_, id) | SpecOp::Slot(_, id) => *id += base,
                    SpecOp::NullaryStyle(_)
                    | SpecOp::ParamStyle(..)
                    | SpecOp::Method(..)
                    | SpecOp::RegisteredMethod(..)
                    | SpecOp::Callback(..)
                    | SpecOp::ActionCallback(..) => {}
                }
            }
            self.nodes.push(node);
        }
        self.parented.extend_from_slice(&source.parented);
        self.claimed.extend_from_slice(&source.claimed);

        // The root arrives with no parent so the caller can attach it, whatever
        // it was in the template.
        self.parented[(template.root + base) as usize] = false;

        // Mix the template's fingerprint once per instance. It already covers
        // all the nodes in the template and distinguishes grafts with
        // different structures.
        self.structure = mix(self.structure, mix(9, source.structure));

        template.root + base
    }

    /// Writes a call argument to a slot in the grafted copy.
    ///
    /// Subtract the template's original root ID from the ID returned by
    /// [`Self::graft`] to obtain `base`. This offset maps the recorded slot to
    /// the copy.
    pub(crate) fn write_slot(
        &mut self,
        base: SpecId,
        slot: &Slot,
        value: SlotValue,
    ) -> Result<(), SpecError> {
        let node = self
            .nodes
            .get_mut((slot.node() + base) as usize)
            .ok_or(SpecError::Expired)?;

        match (slot.site(), value) {
            (SlotSite::Text, SlotValue::Text(text)) => {
                node.component = Some(Component::Text(text));
            }
            (SlotSite::Argument { op, argument }, SlotValue::Value(bridged)) => {
                let target = node.ops.get_mut(op as usize).ok_or(SpecError::Expired)?;
                let arguments = match target {
                    SpecOp::ParamStyle(_, arguments) | SpecOp::Method(_, arguments) => arguments,
                    _ => return Err(SpecError::Expired),
                };
                *arguments
                    .get_mut(argument as usize)
                    .ok_or(SpecError::Expired)? = bridged;
            }
            (SlotSite::Handler { op }, SlotValue::Handler(callback)) => {
                match node.ops.get_mut(op as usize).ok_or(SpecError::Expired)? {
                    SpecOp::Callback(_, id) => *id = callback,
                    _ => return Err(SpecError::Expired),
                }
            }
            // Every pairing is decided when the slot is recorded, so a mismatch
            // is the runtime disagreeing with itself rather than a script
            // mistake. `Expired` is the arena's word for "this description is
            // not what you think it is".
            _ => return Err(SpecError::Expired),
        }

        Ok(())
    }

    /// Returns whether any node mounts a retained entity.
    ///
    /// A template can be grafted repeatedly, but GPUI cannot mount one entity
    /// twice in a tree. The runtime rejects such templates at definition time
    /// rather than on the second call.
    pub(crate) fn mounts_an_entity(&self) -> bool {
        !self.mounted_views.is_empty()
    }

    pub(crate) fn check_live(&self, id: SpecId) -> Result<(), SpecError> {
        let index = id as usize;
        if index >= self.nodes.len() || self.nodes[index].component.is_none() {
            return Err(SpecError::Expired);
        }
        if self.parented[index] {
            return Err(SpecError::AlreadyParented {
                component: self.nodes[index]
                    .component
                    .as_ref()
                    .map(Component::name)
                    .unwrap_or("element"),
            });
        }
        Ok(())
    }

    /// Returns a stable text representation for snapshot tests. The
    /// description is plain data, so tests can check it without a GPU.
    pub fn debug_tree(&self, root: SpecId) -> String {
        let mut out = String::new();
        self.write_tree(root, 0, &mut out);
        out
    }

    fn write_tree(&self, id: SpecId, depth: usize, out: &mut String) {
        let Some(node) = self.node(id) else {
            return;
        };
        let Some(component) = node.component.as_ref() else {
            return;
        };
        out.push_str(&"  ".repeat(depth));
        out.push_str(component.name());
        match component {
            Component::Module(spec) => out.push_str(&format!(
                " {}.{} {:?} props={:?}",
                spec.module, spec.component, spec.id, spec.props
            )),
            Component::TextView(spec) => out.push_str(&format!(
                " {} {:?} {:?}",
                match spec.format {
                    TextViewFormat::Html => "html",
                    TextViewFormat::Markdown => "markdown",
                },
                spec.id,
                spec.text,
            )),
            Component::Text(value)
            | Component::Button(value)
            | Component::Link(value)
            | Component::Checkbox(value)
            | Component::Switch(value)
            | Component::Svg(value)
            | Component::Image(value)
            | Component::Tabs(value)
            | Component::Tab(value)
            | Component::Progress(value)
            | Component::Radio(value)
            | Component::Toggle(value)
            | Component::RadioGroup(value)
            | Component::ToggleGroup(value)
            | Component::Popover(value)
            | Component::HoverCard(value)
            | Component::Popup(value)
            | Component::Select(value)
            | Component::Combobox(value) => out.push_str(&format!(" {value:?}")),
            // The focus handle is part of what a `DatePicker` *is* rather than
            // something called on it, so the dump carries it beside the id the
            // way a row carries its index.
            Component::DatePicker(value, handle) => out.push_str(&format!(" {value:?} #{handle}")),
            Component::Table(value)
            | Component::TableHeader(value)
            | Component::TableBody(value)
            | Component::TableCaption(value) => out.push_str(&format!(" {value:?}")),
            // The axis is already in the name, so only the id is left to write.
            Component::Resizable(value, _) => out.push_str(&format!(" {value:?}")),
            // Show the index next to the ID so a misplaced cell is easy to
            // spot.
            Component::TableRow(value, index)
            | Component::TableHead(value, index)
            | Component::TableCell(value, index) => out.push_str(&format!(" {value:?} #{index}")),
            Component::Scrollbar(value) => out.push_str(&format!(" {value:?}")),
            Component::Pagination(value) => out.push_str(&format!(" {value:?}")),
            Component::Accordion(value) | Component::AccordionTrigger(value) => {
                out.push_str(&format!(" {value:?}"))
            }
            Component::AvatarImage(path) => out.push_str(&format!(" {path:?}")),
            // Show the count instead of dumping every item's dimensions.
            Component::VirtualList(spec) => {
                out.push_str(&format!(" {:?} \u{d7}{}", spec.id(), spec.sizes().len()))
            }
            Component::List(spec) => {
                out.push_str(&format!(" {:?} \u{d7}{}", spec.id(), spec.item_count()))
            }
            Component::ChildView(spec) => out.push_str(&format!(" #{}", spec.handle())),
            Component::Slider(handle)
            | Component::SliderTrack(handle)
            | Component::SliderIndicator(handle)
            | Component::SliderThumb(handle) => out.push_str(&format!(" #{handle}")),
            Component::Input(handle)
            | Component::Textarea(handle)
            | Component::NumberInput(handle)
            | Component::OtpInput(handle) => out.push_str(&format!(" #{handle}")),
            _ => {}
        }
        for op in node.ops() {
            match op {
                SpecOp::NullaryStyle(index) => {
                    out.push_str(&format!(" .{}", crate::style::nullary_name(*index)))
                }
                SpecOp::ParamStyle(name, args) => out.push_str(&format!(" .{name}{args:?}")),
                SpecOp::Method("transition", args) => {
                    if let [
                        Bridged::Str(property),
                        Bridged::Number(duration),
                        Bridged::Number(delay),
                        Bridged::Str(easing),
                    ] = args.as_slice()
                    {
                        out.push_str(&format!(
                            " :transition({property}, {duration}ms, {delay}ms, {easing})"
                        ));
                    } else {
                        out.push_str(" :transition(?)");
                    }
                }
                SpecOp::Method("spring", args) => {
                    if let [
                        Bridged::Str(property),
                        Bridged::Number(response),
                        Bridged::Number(damping),
                        Bridged::Number(epsilon),
                    ] = args.as_slice()
                    {
                        out.push_str(&format!(
                            " :spring({property}, {response}ms, {damping}, {epsilon})"
                        ));
                    } else {
                        out.push_str(" :spring(?)");
                    }
                }
                SpecOp::Method(name, args) => out.push_str(&format!(" :{name}{args:?}")),
                SpecOp::RegisteredMethod(method) => {
                    out.push_str(&format!(" :{}(registered)", method.name()))
                }
                SpecOp::Callback(name, _) => out.push_str(&format!(" :{name}(fn)")),
                SpecOp::ActionCallback(id, _) => out.push_str(&format!(" :on_action({id}, fn)")),
                SpecOp::StateStyle(name, node) => {
                    out.push_str(&format!(" :{name}("));
                    match self.node(*node) {
                        Some(state) => {
                            for op in state.ops() {
                                match op {
                                    SpecOp::NullaryStyle(index) => out.push_str(&format!(
                                        ".{}",
                                        crate::style::nullary_name(*index)
                                    )),
                                    SpecOp::ParamStyle(name, args) => {
                                        out.push_str(&format!(".{name}{args:?}"))
                                    }
                                    _ => {}
                                }
                            }
                        }
                        None => out.push_str("?"),
                    }
                    out.push(')');
                }
                // A slot holds a whole subtree, so it is written under the
                // node instead of on its line of calls.
                SpecOp::Slot(..) => {}
            }
        }
        out.push('\n');
        // Slots aren't in `children`. Visit them separately to include their
        // content in the dump.
        for op in node.ops() {
            if let SpecOp::Slot(name, slot) = op {
                out.push_str(&"  ".repeat(depth + 1));
                out.push_str(&format!("@{name}\n"));
                self.write_tree(*slot, depth + 2, out);
            }
        }
        for child in node.children() {
            self.write_tree(*child, depth + 1, out);
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum SpecError {
    /// An operation consumed the node as a state style declaration or named
    /// slot, so it cannot also join the tree.
    Claimed,
    /// The node belongs to a previous render pass.
    Expired,
    /// The node was already added to a parent.
    AlreadyParented { component: &'static str },
    /// An element was added to itself.
    SelfParent,
    /// One retained entity was described at two positions in one snapshot.
    DuplicateChildView,
}

impl std::fmt::Display for SpecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpecError::Expired => f.write_str(
                "this element belongs to a previous render pass; elements are single-use values \
                 and must be rebuilt each time render runs",
            ),
            SpecError::AlreadyParented { component } => write!(
                f,
                "element `{component}` was already added to a parent; elements are single-use values"
            ),
            SpecError::Claimed => f.write_str(
                "this element was given to a method that takes one — a state style's \
                 declarations, or a named slot such as content — and cannot also be added \
                 to the tree",
            ),
            SpecError::SelfParent => f.write_str("an element cannot be added to itself"),
            SpecError::DuplicateChildView => f.write_str(
                "a child view handle can be mounted only once in one snapshot; create a second \
                 Entity for a second position",
            ),
        }
    }
}

impl std::error::Error for SpecError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attaching_an_element_twice_is_an_error() {
        let mut arena = SpecArena::new();
        let parent = arena.push(Component::Div);
        let other_parent = arena.push(Component::Div);
        let child = arena.push(Component::Text("hi".into()));

        arena.attach(parent, child).unwrap();
        let error = arena.attach(other_parent, child).unwrap_err();

        assert!(matches!(error, SpecError::AlreadyParented { .. }));
    }

    #[test]
    fn a_parented_element_can_no_longer_take_ops() {
        let mut arena = SpecArena::new();
        let parent = arena.push(Component::Div);
        let child = arena.push(Component::Div);
        arena.attach(parent, child).unwrap();

        assert_eq!(
            arena.push_op(child, SpecOp::NullaryStyle(0)).unwrap_err(),
            SpecError::AlreadyParented { component: "div" }
        );
    }

    #[test]
    fn a_claimed_node_still_takes_styles_but_cannot_be_attached() {
        let mut arena = SpecArena::new();
        let parent = arena.push(Component::Div);
        let state = arena.push(Component::Div);
        arena.claim(state).unwrap();

        assert!(arena.push_op(state, SpecOp::NullaryStyle(0)).is_ok());
        assert_eq!(arena.attach(parent, state).unwrap_err(), SpecError::Claimed);
    }

    #[test]
    fn a_slot_node_can_only_be_claimed_once() {
        let mut arena = SpecArena::new();
        let content = arena.push(Component::Text("body".into()));

        arena.claim(content).unwrap();

        assert_eq!(arena.claim(content).unwrap_err(), SpecError::Claimed);
    }

    #[test]
    fn reset_expires_every_node() {
        let mut arena = SpecArena::new();
        let node = arena.push(Component::Div);
        arena.reset();

        assert_eq!(
            arena.push_op(node, SpecOp::NullaryStyle(0)).unwrap_err(),
            SpecError::Expired
        );
    }

    #[test]
    fn debug_tree_renders_structure_without_a_gpu() {
        let mut arena = SpecArena::new();
        let root = arena.push(Component::VFlex);
        let label = arena.push(Component::Text("Save".into()));
        arena.attach(root, label).unwrap();

        assert_eq!(arena.debug_tree(root), "v_flex\n  text \"Save\"\n");
    }

    #[test]
    fn a_filled_slot_is_dumped_under_the_node_holding_it() {
        let mut arena = SpecArena::new();
        let root = arena.push(Component::Collapsible);
        let content = arena.push(Component::Text("body".into()));
        arena.claim(content).unwrap();
        arena
            .push_op(root, SpecOp::Slot("content", content))
            .unwrap();

        assert_eq!(
            arena.debug_tree(root),
            "Collapsible\n  @content\n    text \"body\"\n"
        );
    }
}
