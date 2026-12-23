//! Scripts can add panels to a dock layout and draw the dock's chrome.
//!
//! `gpui_base::dock` stores layouts as data with a `serde_json::Value` for
//! each panel. When restoring a layout,
//! [`PanelRegistry`](gpui_base::dock::PanelRegistry) looks up panels by their
//! saved names. This module lets the registry restore panels defined outside
//! the host binary (see `docs/gpui-shell.md` §15).
//!
//! Three parts work independently:
//!
//! - [`ScriptPanel`] implements [`Panel`] with a [`ScriptView`] for its body.
//!   It saves the result of the script's `serialize()` in
//!   [`PanelInfo::panel`](gpui_base::dock::PanelInfo::panel). Use
//!   [`register_panel`] so the registry can restore the panel in place after a
//!   restart.
//! - [`ScriptDockSkin`] implements both renderer traits and forwards requests
//!   for tab bars and dock frames to [`DockChrome`]. Without a renderer, Base
//!   draws only the panels. Docking, dragging, resizing, and saving still work
//!   without chrome.
//! - A dock command tells a chrome element what to do. The dock caches chrome
//!   descriptions until the callback or resolved native state changes. Cached
//!   elements cannot register handlers because they have no script callback
//!   lifetime. Instead a command names a container and an operation. On
//!   pointer input the dock resolves the command against the contexts from the
//!   last frame.
//!
//! # Engine independence
//!
//! The engine implements [`DockChrome`] for chrome callbacks and
//! [`PanelScript`] for construction, serialization, and deserialization.
//! Commands contain only data. The dock works independently of the engine
//! because it uses [`Entity<ScriptView>`], [`AnyElement`], callback IDs, and
//! `serde_json::Value` instead of script values.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::{Arc, Mutex, OnceLock},
};

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, Empty, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
    Window, div,
};
use gpui_base::dock::{
    DockAreaRenderer, DockContext, DockPlacement, DropIndicator, DropPlaceholderBounds, Panel,
    PanelBuildContext, PanelEvent, PanelId, PanelInfo, PanelState, PanelView, TabGroupContext,
    TabGroupRenderer,
};
use serde_json::{Value, json};

use crate::{
    entities::EntityHandle,
    scope::{self, ScopePhase},
    spec::CallbackId,
    view::ScriptView,
};

/// Use `shell:` rather than an engine name so saved layouts still load if the
/// host switches engines.
const NAME_PREFIX: &str = "shell:";

/// Returns the interned name `shell:<application>/<panel>` for a script panel.
///
/// Host panel names never start with `shell:`. The application name keeps two
/// panels called `inbox` from colliding in the same layout file.
///
/// Names are interned process-wide. The same pair always returns the same
/// `&'static str`, so passing it back to [`ScriptPanel::new`] leaks no
/// additional memory.
pub fn panel_name(application: &str, panel: &str) -> &'static str {
    intern(&format!("{NAME_PREFIX}{application}/{panel}"))
}

/// Interns each distinct panel name once for the life of the process.
///
/// [`Panel::panel_name`] must return `&'static str`, but the application
/// supplies its panel names at load time. The table leaks one string per
/// distinct registered name, typically tens of bytes each for a few hundred
/// panels. Unloading an application doesn't free the name because a saved
/// layout can refer to it later (§15.6).
fn intern(name: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

    let mut names = NAMES
        .get_or_init(|| Mutex::new(HashSet::new()))
        .lock()
        // Inserts are the only mutation. If a panic poisons the lock after
        // leaking a name but before inserting it, existing names stay valid
        // and a retry may leak that name again.
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    if let Some(interned) = names.get(name) {
        return interned;
    }

    let interned: &'static str = Box::leak(name.to_owned().into_boxed_str());
    names.insert(interned);
    interned
}

/// The engine's interface to a script panel.
///
/// When saving a layout, the engine calls `serialize()`. When restoring it,
/// the engine builds the view and passes any saved data to
/// `deserialize(data)`. The layout tracks panel names, positions, and the
/// active panel. The script supplies panel options and receives lifecycle
/// notifications.
#[allow(unused_variables)]
pub trait PanelScript: 'static {
    /// Returns whether the restored panel can be closed.
    ///
    /// The application defines panel options. The registry asks the script for
    /// them on every load instead of storing them in the layout.
    fn closable(&self) -> bool {
        true
    }

    /// Returns whether the restored panel can fill its dock.
    fn zoomable(&self) -> bool {
        true
    }

    /// Returns whether the restored panel is visible.
    fn visible(&self) -> bool {
        true
    }

    /// Builds a fresh script view when
    /// [`PanelRegistry`](gpui_base::dock::PanelRegistry) restores a saved
    /// panel.
    ///
    /// Returns `None` if the application is broken or its entry point throws
    /// during construction. The saved state survives a failed build unchanged.
    fn build(&self, window: &mut Window, cx: &mut App) -> Option<Entity<ScriptView>>;

    /// Returns the result of the script's `serialize()` or `None` if the panel
    /// has no such method.
    ///
    /// [`Panel::dump`] is read-only. It supplies `&App` but no `&mut Window`,
    /// so the engine cannot open a call scope. The script must return a value
    /// without calling back into the host.
    fn serialize(&self, view: &Entity<ScriptView>, cx: &App) -> Option<Value> {
        None
    }

    /// Passes the data saved by [`Self::serialize`] to `deserialize(data)`.
    ///
    /// This runs after [`Self::build`] with a host call available, so the
    /// engine can open a scope and access entities.
    fn deserialize(
        &self,
        view: &Entity<ScriptView>,
        data: &Value,
        window: &mut Window,
        cx: &mut App,
    ) {
    }

    /// Notifies the panel when its group starts or stops displaying it.
    ///
    /// Hidden tabs do not render. This notification is the only way a panel
    /// learns it is visible again so it can refresh any data it stopped
    /// updating while hidden.
    fn set_active(
        &self,
        view: &Entity<ScriptView>,
        active: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
    }

    /// Notifies the panel when its container zooms in or out.
    fn set_zoomed(
        &self,
        view: &Entity<ScriptView>,
        zoomed: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
    }

    /// Releases resources when the panel leaves the layout, just before its
    /// view drops.
    ///
    /// Release only the handles and registrations created by [`Self::build`].
    /// If the script created the view and still owns it, the engine must leave
    /// it intact.
    fn release(&self, view: &Entity<ScriptView>, window: &mut Window, cx: &mut App) {}
}

/// A dockable panel with a script view for its body.
///
/// It implements [`gpui_base::dock::Panel`] for behavior but leaves
/// presentation to [`ScriptDockSkin`] rather than implementing the
/// higher-level presentation trait. The skin draws the title, toolbar, and
/// menus with the script's elements.
pub struct ScriptPanel {
    /// Interned, always prefixed. See [`intern`].
    name: &'static str,
    view: Entity<ScriptView>,
    script: Option<Rc<dyn PanelScript>>,
    focus_handle: FocusHandle,
    closable: bool,
    zoomable: bool,
    visible: bool,
}

impl ScriptPanel {
    /// Wraps `view` in a panel named `name`.
    ///
    /// Pass the name returned by [`panel_name`] or [`register_panel`]. If the
    /// name lacks the `shell:` prefix, the constructor adds it.
    pub fn new(name: &str, view: Entity<ScriptView>, cx: &mut App) -> Self {
        let name = if name.starts_with(NAME_PREFIX) {
            intern(name)
        } else {
            intern(&format!("{NAME_PREFIX}{name}"))
        };

        Self {
            name,
            view,
            script: None,
            focus_handle: cx.focus_handle(),
            closable: true,
            zoomable: true,
            visible: true,
        }
    }

    /// Connects the script hooks. Without them the panel saves only its
    /// position.
    pub fn with_script(mut self, script: Rc<dyn PanelScript>) -> Self {
        self.script = Some(script);
        self
    }

    /// Sets whether the dock can close the panel. This corresponds to the
    /// script's `static options.closable`.
    pub fn with_closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    pub fn with_zoomable(mut self, zoomable: bool) -> Self {
        self.zoomable = zoomable;
        self
    }

    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Returns the interned name used to save the panel.
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn view(&self) -> &Entity<ScriptView> {
        &self.view
    }
}

impl Panel for ScriptPanel {
    fn panel_name(&self) -> &'static str {
        self.name
    }

    fn visible(&self, _: &App) -> bool {
        self.visible
    }

    fn closable(&self, _: &App) -> bool {
        self.closable
    }

    fn zoomable(&self, _: &App) -> bool {
        self.zoomable
    }

    /// Stores the script's state under its interned panel name. Even without
    /// `serialize()`, a panel gets a leaf in the saved layout so it keeps its
    /// position.
    fn dump(&self, cx: &App) -> PanelState {
        let mut state = PanelState::new(self.name);
        if let Some(value) = self
            .script
            .as_ref()
            .and_then(|script| script.serialize(&self.view, cx))
        {
            state.info = PanelInfo::panel(value);
        }
        state
    }

    fn set_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(script) = self.script.clone() {
            script.set_active(&self.view, active, window, cx);
        }
    }

    fn set_zoomed(&mut self, zoomed: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(script) = self.script.clone() {
            script.set_zoomed(&self.view, zoomed, window, cx);
        }
    }

    /// Base removed the panel, so whatever [`PanelScript::build`] retained for
    /// it is released here rather than at the next teardown.
    fn on_removed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(script) = self.script.clone() {
            script.release(&self.view, window, cx);
        }
    }
}

impl EventEmitter<PanelEvent> for ScriptPanel {}

impl Focusable for ScriptPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for ScriptPanel {
    /// Wraps the script's root element in a single focus target. The tab group
    /// treats the panel as an ordinary child, so the wrapper needs `size_full`
    /// to give the root room to fill.
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .child(self.view.clone())
    }
}

/// Registers a builder for `panel` in `application` with
/// [`PanelRegistry`](gpui_base::dock::PanelRegistry) and returns the interned
/// panel name.
///
/// Register the panel when the application is activated, before any call to
/// [`DockArea::load`](gpui_base::dock::DockArea::load) that might restore it.
/// The builder calls [`PanelScript::build`] and passes any non-null saved
/// `serde_json::Value` to [`PanelScript::deserialize`].
///
/// # Restoring an unavailable panel
///
/// If the application isn't loaded, `DockArea::load` finds no builder. Base
/// substitutes an invisible `PlaceholderPanel` (see `dock_area.rs`). Its
/// `Panel::dump` returns the original `PanelState`, so the next save preserves
/// the panel's name, payload, and position. Reinstalling the application
/// restores its panels where they were.
///
/// This module also preserves the saved state if a registered
/// [`PanelScript::build`] fails.
pub fn register_panel(
    application: &str,
    panel: &str,
    script: Rc<dyn PanelScript>,
    cx: &mut App,
) -> &'static str {
    let name = panel_name(application, panel);

    gpui_base::dock::register_panel(cx, name, move |context: PanelBuildContext, window, cx| {
        build_panel(name, &script, &context, window, cx)
    });

    name
}

fn build_panel(
    name: &'static str,
    script: &Rc<dyn PanelScript>,
    context: &PanelBuildContext,
    window: &mut Window,
    cx: &mut App,
) -> Arc<dyn PanelView> {
    let Some(view) = script.build(window, cx) else {
        return Arc::new(cx.new(|cx| RetainedPanel::new(name, context.state().clone(), cx)));
    };

    if let PanelInfo::Panel(data) = context.info() {
        if !data.is_null() {
            script.deserialize(&view, data, window, cx);
        }
    }

    let closable = script.closable();
    let zoomable = script.zoomable();
    let visible = script.visible();
    Arc::new(cx.new(|cx| {
        ScriptPanel::new(name, view, cx)
            .with_script(script.clone())
            .with_closable(closable)
            .with_zoomable(zoomable)
            .with_visible(visible)
    }))
}

/// Preserves the [`PanelState`] when a registered builder fails. The panel
/// stays blank for this session but keeps its position and saved data. Base
/// handles panels with no builder the same way.
struct RetainedPanel {
    name: &'static str,
    state: PanelState,
    focus_handle: FocusHandle,
}

impl RetainedPanel {
    fn new(name: &'static str, state: PanelState, cx: &mut Context<Self>) -> Self {
        Self {
            name,
            state,
            focus_handle: cx.focus_handle(),
        }
    }
}

impl Panel for RetainedPanel {
    fn panel_name(&self) -> &'static str {
        self.name
    }

    fn dump(&self, _: &App) -> PanelState {
        self.state.clone()
    }
}

impl EventEmitter<PanelEvent> for RetainedPanel {}

impl Focusable for RetainedPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for RetainedPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The engine's interface to script-defined dock chrome.
///
/// Each method draws one part of the dock. With the defaults, the application
/// can dock, drag, resize, and save panels without drawing any chrome.
///
/// Base handles input on the returned elements. Renderers receive resolved
/// contexts rather than drag events, pointer positions, or hit tests. The
/// script draws elements from that state and calls `select_tab`, `close`,
/// `toggle_zoom`, or `resize_to` on the context to change it.
///
/// The engine uses [`tab_group_data`] and [`dock_data`] to pass the state to
/// scripts as JSON.
#[allow(unused_variables)]
pub trait DockChrome: 'static {
    /// Builds the tab bar above the group's visible panel.
    fn tab_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
        Empty.into_any_element()
    }

    /// Returns the content for a group with no visible panel.
    fn empty_group(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    /// Returns an indicator showing where the dragged panel would land.
    fn drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        None
    }

    /// Draws a title strip, collapse control, and resize handle around the
    /// dock content. The result replaces `content`, so include `content` to
    /// keep it visible. Base sets the size along the dock axis and applies
    /// `flex_none` around the result.
    fn dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        content
    }
}

/// Matches Base's default [`DockChrome`] behavior of drawing only the panels.
struct BareChrome;

impl DockChrome for BareChrome {}

/// One handler per [`DockChrome`] method. `None` leaves that part of the dock
/// without chrome.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(crate) struct DockChromeHooks {
    pub(crate) tab_bar: Option<CallbackId>,
    pub(crate) empty_group: Option<CallbackId>,
    pub(crate) drop_indicator: Option<CallbackId>,
    pub(crate) dock: Option<CallbackId>,
}

/// The chrome handlers for the current frame.
///
/// A [`DockArea`](gpui_base::dock::DockArea) keeps its original skin, but a
/// new snapshot can replace the handlers. When [`crate::materialize`] replays
/// `dock_area(...)`, it updates these handlers before Base calls the skin. The
/// engine's [`DockChrome`] reads them at that point.
#[derive(Default)]
pub(crate) struct DockChromeSlots(Cell<DockChromeHooks>);

impl DockChromeSlots {
    pub(crate) fn set(&self, hooks: DockChromeHooks) {
        self.0.set(hooks);
    }

    pub(crate) fn get(&self) -> DockChromeHooks {
        self.0.get()
    }
}

/// Keeps the latest chrome contexts for event handlers.
///
/// A [`TabGroupContext`] provides callbacks such as `select_tab`, `close`, and
/// `toggle_zoom`. Base lends the context to the renderer, but clicks arrive
/// after the renderer returns. Clone each context under the ID the script
/// received so a later command can find it. The clones share `Rc` handlers.
///
/// [`crate::materialize`] clears the table before laying out the area. Only
/// nodes still in the layout get new entries.
#[derive(Default)]
pub(crate) struct DockContexts {
    /// Scripts return numeric IDs. Use
    /// [`NodeId::as_u64`](gpui_base::dock::NodeId::as_u64) as the key because
    /// Base exposes no constructor for the reverse conversion.
    tab_groups: RefCell<HashMap<u64, TabGroupContext>>,
    docks: RefCell<HashMap<DockPlacement, DockContext>>,
}

impl DockContexts {
    /// Clears the previous frame's contexts before drawing the next frame.
    pub(crate) fn clear(&self) {
        self.tab_groups.borrow_mut().clear();
        self.docks.borrow_mut().clear();
    }

    fn record_tab_group(&self, group: &TabGroupContext) {
        self.tab_groups
            .borrow_mut()
            .insert(group.node().as_u64(), group.clone());
    }

    fn record_dock(&self, dock: &DockContext) {
        self.docks
            .borrow_mut()
            .insert(dock.placement(), dock.clone());
    }

    pub(crate) fn tab_group(&self, node: u64) -> Option<TabGroupContext> {
        self.tab_groups.borrow().get(&node).cloned()
    }

    pub(crate) fn dock(&self, placement: DockPlacement) -> Option<DockContext> {
        self.docks.borrow().get(&placement).cloned()
    }
}

thread_local! {
    /// Holds the `AnyElement` that Base gives the chrome renderer. The
    /// renderer's return value replaces the content. To include that content,
    /// the script inserts a `dock_content()` placeholder that takes the
    /// element from this slot.
    ///
    /// Base calls the renderer during layout, so the script can't receive the
    /// element directly. Both the VM and GPUI's `App` run on the main thread
    /// and can share a thread-local slot.
    static DOCK_CONTENT: RefCell<Option<AnyElement>> = const { RefCell::new(None) };
}

/// Makes the dock content available to `dock_content()` until the guard drops.
/// Restore the previous element on drop so dock areas can nest.
pub(crate) struct ContentSlot(Option<AnyElement>);

impl ContentSlot {
    pub(crate) fn install(content: AnyElement) -> Self {
        Self(DOCK_CONTENT.with(|slot| slot.borrow_mut().replace(content)))
    }

    /// Returns the content the caller must draw if the chrome omitted it.
    pub(crate) fn unplaced(&self) -> Option<AnyElement> {
        take_dock_content()
    }
}

impl Drop for ContentSlot {
    fn drop(&mut self) {
        DOCK_CONTENT.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}

/// The first `dock_content()` consumes the `AnyElement`. A second placeholder
/// in the same description gets no content and triggers a warning.
pub(crate) fn take_dock_content() -> Option<AnyElement> {
    DOCK_CONTENT.with(|slot| slot.borrow_mut().take())
}

/// Removes a panel by `PanelId` and returns whether it was found and removed.
///
/// Base removes a panel by entity. Look up the script's ID in the dock area,
/// then downcast the registered `Arc<dyn PanelView>` through `as_any` to
/// recover the entity.
pub(crate) fn remove_panel(
    area: &Entity<gpui_base::dock::DockArea>,
    panel: PanelId,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let view = area.read(cx).panel(panel).cloned();
    let Some(view) = view else {
        return false;
    };

    if let Some(entity) = view.as_any().downcast_ref::<Entity<ScriptPanel>>() {
        let entity = entity.clone();
        area.update(cx, |area, cx| area.remove_panel(entity, window, cx));
        return true;
    }
    // If the script failed to build the panel, remove its placeholder from the
    // layout.
    if let Some(entity) = view.as_any().downcast_ref::<Entity<RetainedPanel>>() {
        let entity = entity.clone();
        area.update(cx, |area, cx| area.remove_panel(entity, window, cx));
        return true;
    }
    false
}

/// Records the container and operation for a chrome element. On input, GPUI
/// resolves the command against [`DockContexts`] because the renderer's borrow
/// of [`TabGroupContext`] has ended.
///
/// Commands hold no script values. Registering a new script callback on each
/// render would accumulate handlers, just as it would in
/// [`crate::materialize::components::virtual_list`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockCommand {
    /// Display the tab at this position in its group.
    SelectTab { node: u64, index: usize },
    /// Close this panel if its group allows it.
    ClosePanel { node: u64, panel: u64 },
    /// Toggle zoom for this group.
    ToggleGroupZoom { node: u64 },
    /// Use this tab as a drag source with Base's panel payload.
    DragTab { node: u64, index: usize },
    /// Accept a panel at `index`. Use `None` to append it.
    DropTab { node: u64, index: Option<usize> },
    /// Open or close this dock.
    ToggleDock { placement: DockPlacement },
    /// Resize this dock by dragging its edge. Base clamps the size.
    ResizeDock { placement: DockPlacement },
}

/// Identifies the dock for `on_drag_move` during a resize. Base already tracks
/// the gesture.
#[derive(Clone, Copy)]
pub(crate) struct ResizingDock(pub(crate) DockPlacement);

impl Render for ResizingDock {
    /// The dock edge follows the pointer, so GPUI needs no drag image.
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A command and its target dock area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DockAction {
    dock: EntityHandle,
    command: DockCommand,
}

impl DockAction {
    pub(crate) fn new(dock: EntityHandle, command: DockCommand) -> Self {
        Self { dock, command }
    }

    pub(crate) fn dock(&self) -> EntityHandle {
        self.dock
    }

    pub(crate) fn command(&self) -> DockCommand {
        self.command
    }
}

/// A dock skin that delegates rendering to the script.
///
/// Install it with
/// [`DockArea::with_renderer`](gpui_base::dock::DockArea::with_renderer). The
/// skin implements both renderer traits and clones itself for each container.
/// The clones share the chrome handle and context table so a command from a
/// tab can find the group recorded by the tab group renderer.
pub struct ScriptDockSkin {
    chrome: Rc<dyn DockChrome>,
    contexts: Rc<DockContexts>,
    slots: Rc<DockChromeSlots>,
}

impl ScriptDockSkin {
    pub fn new(chrome: Rc<dyn DockChrome>) -> Self {
        Self {
            chrome,
            contexts: Rc::new(DockContexts::default()),
            slots: Rc::new(DockChromeSlots::default()),
        }
    }

    /// Shares the slots the chrome reads, so the frame being described and the
    /// frame being drawn agree about which handlers are in force.
    pub(crate) fn with_slots(mut self, slots: Rc<DockChromeSlots>) -> Self {
        self.slots = slots;
        self
    }

    /// The entity store uses this table to resolve commands.
    pub(crate) fn contexts(&self) -> Rc<DockContexts> {
        self.contexts.clone()
    }

    /// Where the next frame's chrome handlers are written.
    pub(crate) fn slots(&self) -> Rc<DockChromeSlots> {
        self.slots.clone()
    }

    fn clone_skin(&self) -> Self {
        Self {
            chrome: self.chrome.clone(),
            contexts: self.contexts.clone(),
            slots: self.slots.clone(),
        }
    }
}

impl Default for ScriptDockSkin {
    /// Draws only the panels. Dragging, resizing, and persistence still work.
    fn default() -> Self {
        Self::new(Rc::new(BareChrome))
    }
}

/// Runs a chrome callback in a nested [`ScopePhase::Layout`] scope during GPUI
/// layout or prepaint.
///
/// The scope inherits the enclosing view, if any. Each callback gets a fresh
/// render budget and rejects stale `cx` values from earlier calls. Scripts
/// can't notify, create entities, or spawn tasks during layout.
fn in_layout_scope<R>(
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let (_guard, _generation) = scope::enter(window, cx, ScopePhase::Layout, scope::current_view());
    f(window, cx)
}

impl DockAreaRenderer for ScriptDockSkin {
    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        self.contexts.record_dock(dock);
        in_layout_scope(window, cx, |window, cx| {
            self.chrome.dock(dock, content, window, cx)
        })
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(self.clone_skin())
    }
}

impl TabGroupRenderer for ScriptDockSkin {
    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // Recorded here rather than in `render_empty`, because this hook runs
        // for every group and that one only for a group with nothing to show.
        self.contexts.record_tab_group(group);
        in_layout_scope(window, cx, |window, cx| {
            self.chrome.tab_bar(group, window, cx)
        })
    }

    /// Skip the panel when the group is collapsed. Only the tab strip remains
    /// visible, but the trait default still renders the hidden content.
    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        if group.is_collapsed() {
            return Empty.into_any_element();
        }

        panel.into_any_element()
    }

    fn render_empty(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        self.contexts.record_tab_group(group);
        in_layout_scope(window, cx, |window, cx| {
            self.chrome.empty_group(group, window, cx)
        })
    }

    fn render_drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        in_layout_scope(window, cx, |window, cx| {
            self.chrome.drop_indicator(indicator, window, cx)
        })
    }
}

/// Returns the tab group's state as JSON for the script:
///
/// ```json
/// {
///   "node": 3,
///   "active_index": 0,
///   "zoomed": false, "collapsed": false, "locked": false,
///   "draggable": true, "droppable": true, "closable": true,
///   "tabs": [
///     { "index": 0, "name": "shell:mail/inbox", "id": 42,
///       "active": true, "visible": true, "closable": true, "zoomable": true }
///   ]
/// }
/// ```
///
/// Pass `index` to [`TabGroupContext::select_tab`] to select the tab at its
/// position in the group. Base includes hidden panels in tab order. To omit
/// them, filter on `visible` and keep the original indices.
///
/// JSON cannot represent callbacks. The engine keeps the [`TabGroupContext`]
/// alongside the data and attaches `select_tab`, `close`, and `toggle_zoom` to
/// the elements the script returns.
pub fn tab_group_data(group: &TabGroupContext, cx: &App) -> Value {
    let active = group.active_panel().map(|panel| panel.panel_id(cx));

    let tabs = group
        .panels()
        .iter()
        .enumerate()
        .map(|(index, panel)| {
            let id = panel.panel_id(cx);
            json!({
                "index": index,
                "name": panel.panel_name(cx),
                "id": id.as_u64(),
                "active": Some(id) == active,
                "visible": panel.visible(cx),
                "closable": panel.closable(cx),
                "zoomable": panel.zoomable(cx),
            })
        })
        .collect::<Vec<_>>();

    json!({
        "node": group.node().as_u64(),
        "active_index": group.active_ix(),
        "zoomed": group.is_zoomed(),
        "collapsed": group.is_collapsed(),
        "locked": group.is_locked(),
        "draggable": group.is_draggable(),
        "droppable": group.is_droppable(),
        "closable": group.is_closable(),
        "tabs": tabs,
    })
}

/// Returns the proposed drop location for a dragged panel as JSON:
///
/// ```json
/// {
///   "placement": "left",
///   "bounds": { "x": 0.0, "y": 0.0, "width": 600.0, "height": 400.0 },
///   "from": { "x": 0.0, "y": 0.0, "width": 600.0, "height": 400.0 },
///   "to":   { "x": 0.0, "y": 0.0, "width": 300.0, "height": 400.0 }
/// }
/// ```
///
/// `bounds` gives the hovered group's content box in window coordinates. The
/// skin animates the placeholder between `from` and `to`, both relative to
/// that box. A `null` placement merges the panel into the group's tabs instead
/// of splitting the group.
pub fn drop_indicator_data(indicator: &DropIndicator) -> Value {
    let placeholder = |bounds: DropPlaceholderBounds| {
        json!({
            "x": f32::from(bounds.origin().x),
            "y": f32::from(bounds.origin().y),
            "width": f32::from(bounds.size().width),
            "height": f32::from(bounds.size().height),
        })
    };
    let bounds = indicator.bounds();

    json!({
        "placement": indicator.placement().map(placement_name),
        "bounds": {
            "x": f32::from(bounds.origin.x),
            "y": f32::from(bounds.origin.y),
            "width": f32::from(bounds.size.width),
            "height": f32::from(bounds.size.height),
        },
        "from": placeholder(indicator.from()),
        "to": placeholder(indicator.to()),
    })
}

/// Uses Base's lowercase placement names for splits and docks.
fn placement_name(placement: gpui_base::Placement) -> &'static str {
    match placement {
        gpui_base::Placement::Left => "left",
        gpui_base::Placement::Right => "right",
        gpui_base::Placement::Top => "top",
        gpui_base::Placement::Bottom => "bottom",
    }
}

/// Returns the dock's state as JSON:
///
/// ```json
/// { "placement": "left", "size": 240.0, "open": true, "collapsible": true }
/// ```
///
/// `placement` uses the fixed tags from the saved layout. `size` is the width
/// of a left or right dock or the height of a bottom dock.
pub fn dock_data(dock: &DockContext) -> Value {
    json!({
        "placement": serde_json::to_value(dock.placement()).unwrap_or(Value::Null),
        "size": f32::from(dock.size()),
        "open": dock.is_open(),
        "collapsible": dock.is_collapsible(),
    })
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, ops::Deref as _};

    use gpui::{TestAppContext, VisualTestContext};
    use gpui_base::dock::{DockArea, DockLayout, DockPlacement};

    use super::*;
    use crate::engine::{ShellRuntime, ViewType};

    /// A minimal panel view for testing what survives a save and reload.
    #[cfg(feature = "quickjs")]
    const PANEL_SOURCE: &str = r#"
import { View, div } from "sitka-gpui";

export default class Inbox extends View {
  render() {
    return div();
  }
}
"#;
    #[cfg(not(feature = "quickjs"))]
    const PANEL_SOURCE: &str = r#"
local gpui = require("sitka-gpui")
local Inbox = gpui.view("Inbox")

function Inbox:render(cx)
  return gpui.div()
end

return Inbox
"#;

    /// A test implementation of [`PanelScript`]. It builds a real script view,
    /// returns a fixed value from `serialize`, and records the data passed to
    /// `deserialize`.
    struct Probe {
        /// The view type must drop before the runtime. Releasing a script
        /// handle afterward aborts the process. Rust drops fields in
        /// declaration order, as in `ShellRuntime`.
        view_type: ViewType,
        runtime: Rc<ShellRuntime>,
        payload: Option<Value>,
        restored: Rc<RefCell<Vec<Value>>>,
        closable: bool,
        zoomable: bool,
        visible: bool,
    }

    impl PanelScript for Probe {
        fn build(&self, window: &mut Window, cx: &mut App) -> Option<Entity<ScriptView>> {
            let object = self.runtime.instantiate(&self.view_type, window, cx).ok()?;
            let runtime = self.runtime.clone();
            Some(cx.new(|_| ScriptView::new(runtime, object)))
        }

        fn serialize(&self, _: &Entity<ScriptView>, _: &App) -> Option<Value> {
            self.payload.clone()
        }

        fn deserialize(&self, _: &Entity<ScriptView>, data: &Value, _: &mut Window, _: &mut App) {
            self.restored.borrow_mut().push(data.clone());
        }

        fn closable(&self) -> bool {
            self.closable
        }

        fn zoomable(&self) -> bool {
            self.zoomable
        }

        fn visible(&self) -> bool {
            self.visible
        }
    }

    fn boot(cx: &mut TestAppContext) -> (Rc<ShellRuntime>, ViewType) {
        cx.update(|cx| crate::init(cx));
        let runtime = ShellRuntime::new_isolated().expect("runtime");
        cx.update(|cx| runtime.set_global(cx));
        let view_type = runtime.load_source("inbox", PANEL_SOURCE).expect("load");
        (runtime, view_type)
    }

    fn probe(
        runtime: &Rc<ShellRuntime>,
        view_type: &ViewType,
        payload: Option<Value>,
    ) -> (Rc<Probe>, Rc<RefCell<Vec<Value>>>) {
        let restored = Rc::new(RefCell::new(Vec::new()));
        let script = Rc::new(Probe {
            view_type: view_type.clone(),
            runtime: runtime.clone(),
            payload,
            restored: restored.clone(),
            closable: true,
            zoomable: true,
            visible: true,
        });
        (script, restored)
    }

    #[gpui::test]
    fn registered_panel_restores_its_static_options(cx: &mut TestAppContext) {
        let (runtime, view_type) = boot(cx);
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (script, _) = probe(&runtime, &view_type, None);
        let mut script = Rc::try_unwrap(script).ok().expect("unique probe");
        script.closable = false;
        script.zoomable = false;
        script.visible = false;
        let script = Rc::new(script);
        let name = context.update(|_, cx| register_panel("mail", "fixed", script.clone(), cx));

        let saved = context.update(|window, cx| {
            let object = runtime
                .instantiate(&view_type, window, cx)
                .expect("instance");
            let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
            let panel = cx.new(|cx| {
                ScriptPanel::new(name, view, cx)
                    .with_script(script.clone())
                    .with_closable(false)
                    .with_zoomable(false)
                    .with_visible(false)
            });
            let area = cx.new(|cx| DockArea::new("workspace", None, window, cx));
            area.update(cx, |area, cx| {
                area.set_center(DockLayout::tabs().panel(panel), window, cx);
                area.dump(cx)
            })
        });

        let area = context.update(|window, cx| {
            let area = cx.new(|cx| DockArea::new("workspace", None, window, cx));
            area.update(cx, |area, cx| {
                area.load(saved, window, cx).expect("load");
            });
            area
        });

        context.read(|cx| {
            let panel_id = area
                .read(cx)
                .layout(DockPlacement::Center)
                .expect("center")
                .panels()
                .next()
                .expect("restored panel");
            let panel = area.read(cx).panel(panel_id).expect("live panel");
            assert!(!panel.closable(cx));
            assert!(!panel.zoomable(cx));
            assert!(!panel.visible(cx));
        });
    }

    /// Finds the panel named `name` in the saved tree.
    fn leaf<'a>(state: &'a PanelState, name: &str) -> Option<&'a PanelState> {
        if state.panel_name == name {
            return Some(state);
        }
        state.children.iter().find_map(|child| leaf(child, name))
    }

    #[test]
    fn a_name_is_namespaced_and_interned_once() {
        let name = panel_name("mail", "inbox");
        assert_eq!(name, "shell:mail/inbox");
        assert!(std::ptr::eq(name, panel_name("mail", "inbox")));
    }

    #[test]
    fn the_same_panel_name_in_two_applications_does_not_collide() {
        assert_ne!(panel_name("mail", "inbox"), panel_name("chat", "inbox"));
        assert_eq!(panel_name("chat", "inbox"), "shell:chat/inbox");
    }

    #[gpui::test]
    fn a_panel_reports_its_interned_name(cx: &mut TestAppContext) {
        let (runtime, view_type) = boot(cx);
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let panel = context.update(|window, cx| {
            let object = runtime
                .instantiate(&view_type, window, cx)
                .expect("instance");
            let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
            cx.new(|cx| ScriptPanel::new(panel_name("mail", "inbox"), view, cx))
        });

        context.read(|cx| {
            let name = panel.read(cx).panel_name();
            assert_eq!(name, "shell:mail/inbox");
            // Check that the panel uses the interned string itself.
            assert!(std::ptr::eq(name, panel_name("mail", "inbox")));
        });
    }

    /// `ScriptPanel::new` prefixes an unqualified name so it can't shadow a
    /// host panel.
    #[gpui::test]
    fn an_unqualified_name_is_still_namespaced(cx: &mut TestAppContext) {
        let (runtime, view_type) = boot(cx);
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let panel = context.update(|window, cx| {
            let object = runtime
                .instantiate(&view_type, window, cx)
                .expect("instance");
            let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
            cx.new(|cx| ScriptPanel::new("TabPanel", view, cx))
        });

        context.read(|cx| assert_eq!(panel.read(cx).panel_name(), "shell:TabPanel"));
    }

    #[gpui::test]
    fn a_round_trip_preserves_the_scripts_own_payload(cx: &mut TestAppContext) {
        let (runtime, view_type) = boot(cx);
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (script, restored) = probe(
            &runtime,
            &view_type,
            Some(json!({ "filter": "unread", "sort": 2 })),
        );
        let name = context.update(|_, cx| register_panel("mail", "inbox", script.clone(), cx));

        let saved = context.update(|window, cx| {
            let object = runtime
                .instantiate(&view_type, window, cx)
                .expect("instance");
            let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
            let panel = cx.new(|cx| ScriptPanel::new(name, view, cx).with_script(script.clone()));
            let area = cx.new(|cx| DockArea::new("workspace", Some(1), window, cx));
            area.update(cx, |area, cx| {
                area.set_center(DockLayout::tabs().panel(panel), window, cx);
                area.dump(cx)
            })
        });

        let written = leaf(&saved.center, name).expect("the panel is in the saved layout");
        assert_eq!(
            written.info,
            PanelInfo::panel(json!({ "filter": "unread", "sort": 2 }))
        );

        // Restore through the registry as on a restart.
        let reloaded = context.update(|window, cx| {
            let area = cx.new(|cx| DockArea::new("workspace", Some(1), window, cx));
            area.update(cx, |area, cx| {
                area.load(saved.clone(), window, cx).expect("load");
                area.dump(cx)
            })
        });

        assert_eq!(
            restored.borrow().as_slice(),
            [json!({ "filter": "unread", "sort": 2 })],
            "deserialize was handed exactly what serialize wrote"
        );
        assert_eq!(
            leaf(&reloaded.center, name).map(|state| &state.info),
            Some(&PanelInfo::panel(json!({ "filter": "unread", "sort": 2 }))),
            "and saving again writes it back"
        );
    }

    #[gpui::test]
    fn a_panel_without_serialize_still_round_trips_its_position(cx: &mut TestAppContext) {
        let (runtime, view_type) = boot(cx);
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (script, restored) = probe(&runtime, &view_type, None);
        let name = context.update(|_, cx| register_panel("mail", "outbox", script.clone(), cx));

        let saved = context.update(|window, cx| {
            let object = runtime
                .instantiate(&view_type, window, cx)
                .expect("instance");
            let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
            let panel = cx.new(|cx| ScriptPanel::new(name, view, cx).with_script(script.clone()));
            let area = cx.new(|cx| DockArea::new("workspace", None, window, cx));
            area.update(cx, |area, cx| {
                area.set_dock(
                    DockPlacement::Bottom,
                    DockLayout::tabs().panel(panel),
                    window,
                    cx,
                );
                area.dump(cx)
            })
        });

        let bottom = saved.bottom_dock.clone().expect("a bottom dock was saved");
        let written = leaf(bottom.panel(), name).expect("the panel is in the saved layout");
        assert_eq!(written.info, PanelInfo::panel(Value::Null));

        let reloaded = context.update(|window, cx| {
            let area = cx.new(|cx| DockArea::new("workspace", None, window, cx));
            area.update(cx, |area, cx| {
                area.load(saved.clone(), window, cx).expect("load");
                area.dump(cx)
            })
        });

        assert!(
            restored.borrow().is_empty(),
            "an absent payload is not handed to deserialize"
        );
        assert!(
            leaf(
                reloaded
                    .bottom_dock
                    .expect("the bottom dock came back")
                    .panel(),
                name
            )
            .is_some(),
            "the panel came back in the dock it was saved in"
        );
    }

    /// If the script fails to build, preserve the layout as Base does for a
    /// missing panel builder.
    #[gpui::test]
    fn a_panel_whose_script_fails_keeps_its_persisted_state(cx: &mut TestAppContext) {
        struct Broken;

        impl PanelScript for Broken {
            fn build(&self, _: &mut Window, _: &mut App) -> Option<Entity<ScriptView>> {
                None
            }
        }

        let (runtime, view_type) = boot(cx);
        let window = cx.add_window(|_, _| Empty);
        let mut context = VisualTestContext::from_window(*window.deref(), cx);

        let (script, _) = probe(&runtime, &view_type, Some(json!({ "filter": "all" })));
        let name = context.update(|_, cx| register_panel("mail", "drafts", script.clone(), cx));

        let saved = context.update(|window, cx| {
            let object = runtime
                .instantiate(&view_type, window, cx)
                .expect("instance");
            let view = cx.new(|_| ScriptView::new(runtime.clone(), object));
            let panel = cx.new(|cx| ScriptPanel::new(name, view, cx).with_script(script.clone()));
            let area = cx.new(|cx| DockArea::new("workspace", None, window, cx));
            area.update(cx, |area, cx| {
                area.set_center(DockLayout::tabs().panel(panel), window, cx);
                area.dump(cx)
            })
        });

        // The application reloads with a script that throws on construction.
        context.update(|_, cx| register_panel("mail", "drafts", Rc::new(Broken), cx));

        let reloaded = context.update(|window, cx| {
            let area = cx.new(|cx| DockArea::new("workspace", None, window, cx));
            area.update(cx, |area, cx| {
                area.load(saved.clone(), window, cx).expect("load");
                area.dump(cx)
            })
        });

        assert_eq!(
            leaf(&reloaded.center, name).map(|state| &state.info),
            Some(&PanelInfo::panel(json!({ "filter": "all" }))),
            "a failed build carries the payload forward instead of erasing it"
        );
    }
}
