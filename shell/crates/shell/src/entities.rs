//! Scripts use handles to retain state across frames.
//!
//! The object model distinguishes three kinds of data (design doc §7). Values
//! are copied. Element descriptions last for one script render. GPUI owns
//! entities that persist across frames. A script holds a handle into a store
//! instead of the entity itself, so using a released handle produces an error
//! rather than a dangling reference.
//!
//! # One store per runtime
//!
//! Each runtime owns its store. Two runtimes in one process must not share
//! state even on the same thread, whether they belong to separate plugins or
//! the same test.
//!
//! The high bits of a handle identify its store. Looking up a handle in
//! another runtime reports the mismatch and returns nothing even if the same
//! index exists there.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    rc::{Rc, Weak},
};

use gpui::{App, AppContext as _, Entity, EntityId, FocusHandle, Subscription, Window};
use gpui_base::VirtualListScrollHandle;
use gpui_base::dock::{DockArea, DockEvent};
use gpui_base::input::{
    InputBaseState, InputEditorStyle, InputEvent, InputModeKind, InputState, TextareaState,
};
use gpui_base::slider::{SliderEvent, SliderScale, SliderState, SliderValue};
use gpui_base::{CalendarEvent, CalendarState, OtpEvent, OtpState};

use crate::{
    dock::{DockChromeSlots, DockContexts, ScriptDockSkin},
    engine::ShellRuntime,
    runtime::ApplicationGeneration,
    view::ScriptView,
};

/// A script handle to retained state.
///
/// The low 32 bits hold an increasing ID that the store never reuses. The
/// upper 21 bits identify the store, shifted left by [`STORE_SHIFT`]. A
/// JavaScript number can represent all 53 bits exactly.
pub type EntityHandle = u64;

const STORE_SHIFT: u32 = 32;
const MAX_STORE_ID: u32 = (1 << 21) - 1;
const ENTITY_ID_MASK: u64 = u32::MAX as u64;
pub(crate) const MAX_LIVE_ENTITIES: usize = 10_000;

/// The runtime-wide retained-state budget is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntityLimitError;

/// What a handle points at. One variant per entity type the script can create.
enum Record {
    /// A retained script view. Its entity manages the child snapshots. This
    /// record owns the handle visible to scripts.
    View {
        view: Entity<ScriptView>,
        application: Option<Rc<ApplicationGeneration>>,
        runtime: Weak<ShellRuntime>,
    },
    Input {
        state: Entity<InputState>,
        application: Option<Rc<ApplicationGeneration>>,
        /// Subscriptions kept alive by the store. Dropping a `Subscription`
        /// stops delivery, so returning it to a script that cannot retain it
        /// would silently disable the handler.
        subscriptions: Vec<Subscription>,
    },
    /// Multiline text state.
    ///
    /// `TextareaState` uses a different mode of the same editing engine as
    /// [`Record::Input`]. It needs a separate variant because `Textarea::new`
    /// cannot take an `InputState`. Both types share their events and almost
    /// all methods, so the store handles them together.
    Textarea {
        state: Entity<TextareaState>,
        application: Option<Rc<ApplicationGeneration>>,
        subscriptions: Vec<Subscription>,
    },
    /// The current month, view, and selected date of a calendar.
    ///
    /// The month persists across frames and determines the day grid. After
    /// `next_month` updates the state, `month_days()` returns the new grid.
    Calendar {
        state: Entity<CalendarState>,
        application: Option<Rc<ApplicationGeneration>>,
        subscriptions: Vec<Subscription>,
    },
    /// A slider's value, bounds, and scale.
    ///
    /// During a drag, GPUI's pointer listener updates the state directly. The
    /// next frame reads it without entering the VM to rebuild the description.
    Slider {
        state: Entity<SliderState>,
        application: Option<Rc<ApplicationGeneration>>,
        subscriptions: Vec<Subscription>,
    },
    /// The digits, focus, and cursor blink of a one-time code.
    ///
    /// The digits must survive repaints just like text input. A timer notifies
    /// the entity twice per second to blink the cursor. Keeping both in the
    /// entity lets the input update without waiting for the script to rebuild
    /// its description.
    Otp {
        state: Entity<OtpState>,
        application: Option<Rc<ApplicationGeneration>>,
        subscriptions: HashMap<OtpEventName, OtpSubscription>,
    },
    /// A focus handle created by the script for use by elements.
    ///
    /// Keyboard focus belongs to the window and must outlive elements rebuilt
    /// on each frame. The script uses this handle to identify the focused
    /// control. `Select` and `DatePicker` require it at construction rather
    /// than in a builder method.
    Focus {
        handle: FocusHandle,
        application: Option<Rc<ApplicationGeneration>>,
    },
    /// A dock layout with its trees, docks, panel entities, and skin.
    ///
    /// The user can drag or resize panels, close tabs, and collapse docks
    /// without running the script. Rebuilding the layout from the last script
    /// description would undo those changes.
    Dock {
        area: Entity<DockArea>,
        /// The chrome handlers for this frame. The skin installed in `area`
        /// reads the same slots.
        slots: Rc<DockChromeSlots>,
        /// Contexts from the last time the skin drew the dock. Event handlers
        /// use them to resolve commands.
        contexts: Rc<DockContexts>,
        application: Option<Rc<ApplicationGeneration>>,
        subscriptions: Vec<Subscription>,
    },
    /// The scroll position and pending scroll target of a virtualized list.
    ///
    /// `scroll_to_item` stores an index in the `VirtualListScrollHandle` until
    /// the next prepaint. Recreating the handle each frame would lose all
    /// requests made between frames, including every script request.
    VirtualScroll {
        handle: VirtualListScrollHandle,
        application: Option<Rc<ApplicationGeneration>>,
    },
}

type OtpHandler = dyn Fn(&OtpEvent, &mut Window, &mut App);

/// One native subscription per event name. Re-registering replaces only the
/// script handler behind it, so the subscription count stays bounded and GPUI's
/// deferred activation cannot race an old subscription's cancellation.
struct OtpSubscription {
    _subscription: Subscription,
    handler: Rc<RefCell<Box<OtpHandler>>>,
}

/// A retained record and the view that created it, if any.
///
/// Application ownership determines what to release on unload. Removing a
/// nested view releases the handles it created without affecting siblings or
/// records owned directly by the application.
struct StoredRecord {
    record: Record,
    owner: Option<EntityId>,
}

thread_local! {
    /// Handed out at construction so two stores never share an id. Thread-local
    /// because the VM and GPUI's `App` are both main-thread only.
    static NEXT_STORE_ID: Cell<u32> = const { Cell::new(0) };
}

/// The retained state for one runtime.
///
/// Dropping the runtime drops the store and releases all entities created by
/// its scripts. A store that outlived the application would cause GPUI to
/// report a handle leak at shutdown.
pub struct EntityStore {
    id: u32,
    next_id: u32,
    records: HashMap<u32, StoredRecord>,
}

/// The records removed from the store during release.
///
/// Remove the records under a mutable borrow, then retire them once the borrow
/// ends. Calling `Entity::update` while the `EntityStore` cell is borrowed
/// would violate `RefCell` borrowing rules.
pub(crate) struct EntityRelease {
    handles: HashSet<EntityHandle>,
    _records: Vec<StoredRecord>,
    views: Vec<(Entity<ScriptView>, Weak<ShellRuntime>)>,
}

impl EntityRelease {
    fn empty() -> Self {
        Self {
            handles: HashSet::new(),
            _records: Vec::new(),
            views: Vec::new(),
        }
    }

    pub(crate) fn contains(&self, handle: EntityHandle) -> bool {
        self.handles.contains(&handle)
    }

    fn cancel_owned_work(&self) {
        for (view, runtime) in &self.views {
            if let Some(runtime) = runtime.upgrade() {
                runtime.retire_view_callbacks(view.entity_id());
                crate::engine::quickjs::cancel_view_tasks(&runtime, view.entity_id());
            }
        }
    }

    /// Makes every released view inert before the plan and its records drop.
    pub(crate) fn retire(self, cx: &mut impl gpui::AppContext) {
        self.cancel_owned_work();
        for (view, _) in &self.views {
            view.update(cx, |view, _| view.retire());
        }
        // `records` and the extra entity clones drop only after every snapshot
        // has been cleared. Script values therefore remain inside VM lifetime.
    }

    /// Performs best-effort cleanup in `Drop` without a GPUI context. All
    /// store records are still removed and owned work is canceled. Entities
    /// retained by a frame become unreachable when its root frame drops.
    pub(crate) fn retire_without_context(self) {
        self.cancel_owned_work();
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EntityCheckpoint {
    next_id: u32,
}

impl EntityStore {
    pub(crate) fn kind(&self, handle: EntityHandle) -> Option<&'static str> {
        match self.record(handle)? {
            Record::View { .. } => Some("View"),
            Record::Input { .. } => Some("InputState"),
            Record::Textarea { .. } => Some("TextareaState"),
            Record::Calendar { .. } => Some("CalendarState"),
            Record::Slider { .. } => Some("SliderState"),
            Record::Otp { .. } => Some("OtpState"),
            Record::Focus { .. } => Some("FocusHandle"),
            Record::Dock { .. } => Some("DockArea"),
            Record::VirtualScroll { .. } => Some("VirtualListScrollHandle"),
        }
    }

    /// Creates a store with a unique namespace on the application's main
    /// thread. Handles fit exactly in JavaScript numbers.
    ///
    /// Returns `None` on exhaustion. Wrapping could let a stale handle from an
    /// earlier runtime refer to a new runtime's entity.
    pub fn try_new() -> Option<Self> {
        let id = NEXT_STORE_ID.with(|next| {
            let (id, following) = allocate_store_id(next.get())?;
            next.set(following);
            Some(id)
        })?;
        Some(Self {
            id,
            next_id: 0,
            records: HashMap::new(),
        })
    }

    /// Retains a nested script view and returns its script-visible handle.
    pub(crate) fn create_view(
        &mut self,
        view: Entity<ScriptView>,
        application: Option<Rc<ApplicationGeneration>>,
        runtime: &Rc<ShellRuntime>,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.push(Record::View {
            view,
            application,
            runtime: Rc::downgrade(runtime),
        })
    }

    /// Returns the nested view if the handle is live and belongs to this
    /// store.
    pub(crate) fn view(&self, handle: EntityHandle) -> Option<Entity<ScriptView>> {
        match self.record(handle) {
            Some(Record::View { view, .. }) => Some(view.clone()),
            _ => None,
        }
    }

    /// Creates text input state and returns its handle.
    ///
    /// The store installs `InputEditorStyle::default()` to leave the colors
    /// unset. Base resolves them from the active palette when painting. The
    /// default light palette is readable without further setup and hosts can
    /// replace it.
    pub fn create_input(
        &mut self,
        placeholder: Option<String>,
        value: Option<String>,
        application: Option<Rc<ApplicationGeneration>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let state = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            if let Some(placeholder) = placeholder {
                state = state.placeholder(placeholder);
            }
            state.set_editor_style(editor_style());
            state
        });

        if let Some(value) = value {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }

        self.push(Record::Input {
            state,
            application,
            subscriptions: Vec::new(),
        })
    }

    /// Returns the input if the handle is live and belongs to this store.
    pub fn input(&self, handle: EntityHandle) -> Option<Entity<InputState>> {
        match self.record(handle) {
            Some(Record::Input { state, .. }) => Some(state.clone()),
            _ => None,
        }
    }

    /// Creates multiline text state and returns its handle.
    ///
    /// The text mode permits multiple lines but the layout defaults to a
    /// single row. Set `rows` at construction to make the textarea taller than
    /// a regular input. As in [`Self::create_input`], the default editor style
    /// leaves colors for Base to resolve at paint time.
    pub fn create_textarea(
        &mut self,
        placeholder: Option<String>,
        value: Option<String>,
        rows: Option<usize>,
        application: Option<Rc<ApplicationGeneration>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let state = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx);
            if let Some(placeholder) = placeholder {
                state = state.placeholder(placeholder);
            }
            if let Some(rows) = rows {
                state = state.rows(rows);
            }
            state.set_editor_style(editor_style());
            state
        });

        if let Some(value) = value {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }

        self.push(Record::Textarea {
            state,
            application,
            subscriptions: Vec::new(),
        })
    }

    /// Returns the textarea if the handle is live and belongs to this store.
    pub fn textarea(&self, handle: EntityHandle) -> Option<Entity<TextareaState>> {
        match self.record(handle) {
            Some(Record::Textarea { state, .. }) => Some(state.clone()),
            _ => None,
        }
    }

    /// Creates slider state and returns its handle.
    ///
    /// Base's builders consume `self`, so apply all five settings before
    /// reading the state. Set the bounds before `scale` because a logarithmic
    /// scale rejects the default range of `0..100`. The caller validates the
    /// settings first to prevent a script error from triggering an assertion
    /// and aborting the host.
    ///
    /// Unlike [`Self::create_input`], this method needs no window. The caller
    /// can use the window from a live host call to update the value with
    /// `set_value`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_slider(
        &mut self,
        min: f32,
        max: f32,
        step: f32,
        scale: SliderScale,
        value: SliderValue,
        application: Option<Rc<ApplicationGeneration>>,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let state = cx.new(|_| {
            SliderState::new()
                .min(min)
                .max(max)
                .step(step)
                .scale(scale)
                .default_value(value)
        });

        self.push(Record::Slider {
            state,
            application,
            subscriptions: Vec::new(),
        })
    }

    /// Returns the slider if the handle is live and belongs to this store.
    pub fn slider(&self, handle: EntityHandle) -> Option<Entity<SliderState>> {
        match self.record(handle) {
            Some(Record::Slider { state, .. }) => Some(state.clone()),
            _ => None,
        }
    }

    /// Creates one-time code state and returns its handle.
    ///
    /// Base fixes the cell count at construction. `OtpState` has no length
    /// setter, so `length` is required here.
    ///
    /// Unlike [`Self::create_slider`], this constructor needs a window. On
    /// window activation the cursor resumes blinking if the code still has
    /// focus.
    pub fn create_otp(
        &mut self,
        length: usize,
        value: Option<String>,
        masked: bool,
        application: Option<Rc<ApplicationGeneration>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let state = cx.new(|cx| {
            let state = OtpState::new(length, window, cx).masked(masked);
            match value {
                Some(value) => state.default_value(value),
                None => state,
            }
        });

        self.push(Record::Otp {
            state,
            application,
            subscriptions: HashMap::new(),
        })
    }

    /// Creates calendar state and returns its handle.
    ///
    /// Like [`Self::create_otp`], this method takes a window because the Base
    /// constructor requires that argument. `CalendarState` creates a focus
    /// handle through its GPUI context.
    pub fn create_calendar(
        &mut self,
        application: Option<Rc<ApplicationGeneration>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let state = cx.new(|cx| CalendarState::new(window, cx));
        self.push(Record::Calendar {
            state,
            application,
            subscriptions: Vec::new(),
        })
    }

    /// Returns the calendar if the handle is live and belongs to this store.
    pub fn calendar(&self, handle: EntityHandle) -> Option<Entity<CalendarState>> {
        match self.record(handle) {
            Some(Record::Calendar { state, .. }) => Some(state.clone()),
            _ => None,
        }
    }

    /// Subscribes to date selection.
    ///
    /// `CalendarEvent` has only one variant, so a `Vec` suffices without a map
    /// keyed by event name. A second registration replaces the first handler.
    pub fn subscribe_calendar(
        &mut self,
        handle: EntityHandle,
        window: &mut Window,
        cx: &mut App,
        handler: impl Fn(&CalendarEvent, &mut Window, &mut App) + 'static,
    ) -> bool {
        let state = match self.record(handle) {
            Some(Record::Calendar { state, .. }) => state.clone(),
            _ => return false,
        };
        let subscription =
            window.subscribe(&state, cx, move |_, event: &CalendarEvent, window, cx| {
                handler(event, window, cx)
            });
        match self.record_mut(handle) {
            Some(Record::Calendar { subscriptions, .. }) => {
                // As with other `on(...)` calls, a second registration
                // replaces the handler.
                subscriptions.clear();
                subscriptions.push(subscription);
                true
            }
            _ => false,
        }
    }

    /// Creates a dock area and returns its handle.
    ///
    /// Base requires [`DockArea::with_renderer`] at construction and cannot
    /// replace the renderer later. The skin reads its script handlers from
    /// [`DockChromeSlots`]. Replacing the handlers lets one skin serve every
    /// snapshot.
    pub(crate) fn create_dock(
        &mut self,
        id: &str,
        version: Option<usize>,
        skin: ScriptDockSkin,
        application: Option<Rc<ApplicationGeneration>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let contexts = skin.contexts();
        let slots = skin.slots();
        let id = id.to_owned();
        let area = cx.new(|cx| DockArea::new(id, version, window, cx).with_renderer(Rc::new(skin)));
        self.push(Record::Dock {
            area,
            slots,
            contexts,
            application,
            subscriptions: Vec::new(),
        })
    }

    /// Returns the dock area if the handle is live and belongs to this store.
    pub(crate) fn dock(&self, handle: EntityHandle) -> Option<Entity<DockArea>> {
        match self.record(handle) {
            Some(Record::Dock { area, .. }) => Some(area.clone()),
            _ => None,
        }
    }

    /// Where the next frame's chrome handlers are written.
    pub(crate) fn dock_slots(&self, handle: EntityHandle) -> Option<Rc<DockChromeSlots>> {
        match self.record(handle) {
            Some(Record::Dock { slots, .. }) => Some(slots.clone()),
            _ => None,
        }
    }

    /// Returns the contexts recorded in the last frame. Script event handlers
    /// resolve dock commands against these contexts.
    pub(crate) fn dock_contexts(&self, handle: EntityHandle) -> Option<Rc<DockContexts>> {
        match self.record(handle) {
            Some(Record::Dock { contexts, .. }) => Some(contexts.clone()),
            _ => None,
        }
    }

    /// Subscribes to dock layout changes. As for a calendar, a `Vec` holds one
    /// subscription. Calling `on(...)` again replaces the handler.
    pub(crate) fn subscribe_dock(
        &mut self,
        handle: EntityHandle,
        window: &mut Window,
        cx: &mut App,
        handler: impl Fn(&DockEvent, &mut Window, &mut App) + 'static,
    ) -> bool {
        let area = match self.record(handle) {
            Some(Record::Dock { area, .. }) => area.clone(),
            _ => return false,
        };
        let subscription = window.subscribe(&area, cx, move |_, event: &DockEvent, window, cx| {
            handler(event, window, cx)
        });
        match self.record_mut(handle) {
            Some(Record::Dock { subscriptions, .. }) => {
                subscriptions.clear();
                subscriptions.push(subscription);
                true
            }
            _ => false,
        }
    }

    /// Returns the one-time code input if the handle is live and belongs to
    /// this store.
    pub fn otp(&self, handle: EntityHandle) -> Option<Entity<OtpState>> {
        match self.record(handle) {
            Some(Record::Otp { state, .. }) => Some(state.clone()),
            _ => None,
        }
    }

    /// Creates a GPUI focus handle and returns its script handle.
    ///
    /// [`App::focus_handle`] needs only `&App` and no window. As with
    /// [`Self::create_input`], scripts cannot call this during render.
    /// Recreating the handle on every frame would lose focus on the next
    /// repaint.
    pub fn create_focus(
        &mut self,
        application: Option<Rc<ApplicationGeneration>>,
        cx: &mut App,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.push(Record::Focus {
            handle: cx.focus_handle(),
            application,
        })
    }

    /// Returns the focus handle if the handle is live and belongs to this
    /// store.
    pub fn focus(&self, handle: EntityHandle) -> Option<FocusHandle> {
        match self.record(handle) {
            Some(Record::Focus { handle, .. }) => Some(handle.clone()),
            _ => None,
        }
    }

    /// Creates a scroll handle for a virtualized list.
    ///
    /// Scripts cannot create the handle during render. Replacing it on every
    /// repaint would lose both the scroll position and any pending
    /// `scroll_to_item` request.
    pub fn create_virtual_scroll(
        &mut self,
        application: Option<Rc<ApplicationGeneration>>,
    ) -> Result<EntityHandle, EntityLimitError> {
        self.push(Record::VirtualScroll {
            handle: VirtualListScrollHandle::new(),
            application,
        })
    }

    /// Returns the scroll position if the handle is live and belongs to this
    /// store.
    pub fn virtual_scroll(&self, handle: EntityHandle) -> Option<VirtualListScrollHandle> {
        match self.record(handle) {
            Some(Record::VirtualScroll { handle, .. }) => Some(handle.clone()),
            _ => None,
        }
    }

    /// Subscribes to an input event for the lifetime of the handle.
    ///
    /// Scripts cannot retain the subscription. The store keeps it alive so the
    /// handler continues to receive events.
    ///
    /// Both text states emit [`InputEvent`]. Only the type of the entity
    /// passed to [`subscribe_to_events`] differs between the two match arms.
    pub fn subscribe_input(
        &mut self,
        handle: EntityHandle,
        event: InputEventName,
        window: &mut Window,
        cx: &mut App,
        handler: impl Fn(&InputEvent, &mut Window, &mut App) + 'static,
    ) -> bool {
        let subscription = match self.record(handle) {
            Some(Record::Input { state, .. }) => {
                subscribe_to_events(&state.clone(), event, window, cx, handler)
            }
            Some(Record::Textarea { state, .. }) => {
                subscribe_to_events(&state.clone(), event, window, cx, handler)
            }
            _ => return false,
        };

        match self.record_mut(handle) {
            Some(Record::Input { subscriptions, .. } | Record::Textarea { subscriptions, .. }) => {
                subscriptions.push(subscription);
                true
            }
            _ => false,
        }
    }

    /// Subscribes to a slider event for the lifetime of the handle.
    ///
    /// Slider events carry a value. A separate method keeps the handler
    /// specific to that payload instead of requiring it to accept the events
    /// handled by [`Self::subscribe_input`] as well.
    pub fn subscribe_slider(
        &mut self,
        handle: EntityHandle,
        event: SliderEventName,
        window: &mut Window,
        cx: &mut App,
        handler: impl Fn(SliderValue, &mut Window, &mut App) + 'static,
    ) -> bool {
        // Resolved and cloned inside the match so the immutable borrow ends
        // before the subscription is stored through a mutable one.
        let state = match self.record(handle) {
            Some(Record::Slider { state, .. }) => state.clone(),
            _ => return false,
        };

        let subscription =
            window.subscribe(&state, cx, move |_, emitted: &SliderEvent, window, cx| {
                if let Some(value) = event.value(emitted) {
                    handler(value, window, cx);
                }
            });

        match self.record_mut(handle) {
            Some(Record::Slider { subscriptions, .. }) => {
                subscriptions.push(subscription);
                true
            }
            _ => false,
        }
    }

    /// Subscribes to an event on a one-time code input for the lifetime of its
    /// handle.
    ///
    /// [`Self::subscribe_input`] handles [`InputEvent`] and is generic over
    /// the text engine's mode. `OtpState` uses `OtpEvent` instead. Scripts get
    /// a separate completion event in addition to `change` and no `submit`
    /// event.
    pub fn subscribe_otp(
        &mut self,
        handle: EntityHandle,
        event: OtpEventName,
        window: &mut Window,
        cx: &mut App,
        handler: impl Fn(&OtpEvent, &mut Window, &mut App) + 'static,
    ) -> bool {
        // Resolved and cloned inside the match so the immutable borrow ends
        // before the subscription is stored through a mutable one.
        let state = match self.record(handle) {
            Some(Record::Otp { state, .. }) => state.clone(),
            _ => return false,
        };

        if let Some(Record::Otp { subscriptions, .. }) = self.record_mut(handle) {
            if let Some(subscription) = subscriptions.get_mut(&event) {
                *subscription.handler.borrow_mut() = Box::new(handler);
                return true;
            }
        }

        let handler: Rc<RefCell<Box<OtpHandler>>> = Rc::new(RefCell::new(Box::new(handler)));
        let dispatch = handler.clone();
        let subscription =
            window.subscribe(&state, cx, move |_, emitted: &OtpEvent, window, cx| {
                if event.matches(emitted) {
                    dispatch.borrow()(emitted, window, cx);
                }
            });

        match self.record_mut(handle) {
            Some(Record::Otp { subscriptions, .. }) => {
                subscriptions.insert(
                    event,
                    OtpSubscription {
                        _subscription: subscription,
                        handler,
                    },
                );
                true
            }
            _ => false,
        }
    }

    /// Drops a handle. The entity itself is released when GPUI has no other
    /// owner.
    pub fn release(&mut self, handle: EntityHandle) -> bool {
        let Some(id) = self.entity_id(handle) else {
            return false;
        };
        let Some(record) = self.records.get(&id) else {
            return false;
        };
        if matches!(record.record, Record::View { .. }) {
            return false;
        }
        self.records.remove(&id).is_some()
    }

    /// Releases a retained view and everything it owns.
    ///
    /// A separate method for views lets the store clear snapshots and callback
    /// generations synchronously even if GPUI retains the entity for a
    /// rendered frame.
    pub(crate) fn release_view(&mut self, handle: EntityHandle) -> Option<EntityRelease> {
        let Some(id) = self.entity_id(handle) else {
            return None;
        };
        let Some(Record::View { view, .. }) = self.records.get(&id).map(|stored| &stored.record)
        else {
            return None;
        };

        // A child view can create retained state and other views during
        // initialization, event handling, and tasks. Find the entire tree
        // before removing any records so a destructor can't re-enter the map
        // midway through the change.
        let mut owners = HashSet::from([view.entity_id()]);
        let mut removed = HashSet::from([id]);
        loop {
            let mut changed = false;
            for (candidate_id, stored) in &self.records {
                if removed.contains(candidate_id)
                    || !stored.owner.is_some_and(|owner| owners.contains(&owner))
                {
                    continue;
                }
                removed.insert(*candidate_id);
                if let Record::View { view, .. } = &stored.record {
                    owners.insert(view.entity_id());
                }
                changed = true;
            }
            if !changed {
                break;
            }
        }

        Some(self.take_records(removed))
    }

    /// Releases all handles before the VM shuts down. Otherwise dropping the
    /// store with the runtime releases them.
    pub fn clear(&mut self) {
        self.records.clear();
    }

    /// Releases state created by one evaluated application.
    ///
    /// Dropping input records also drops their GPUI subscriptions so the
    /// runtime store retains neither the handlers nor their persistent
    /// JavaScript functions after unload.
    pub(crate) fn release_application(
        &mut self,
        application: &Rc<ApplicationGeneration>,
    ) -> EntityRelease {
        let removed = self.records.iter().filter_map(|(id, stored)| {
            let owner = match &stored.record {
                Record::View {
                    application: owner, ..
                }
                | Record::Input {
                    application: owner, ..
                }
                | Record::Otp {
                    application: owner, ..
                }
                | Record::Calendar {
                    application: owner, ..
                }
                | Record::Textarea {
                    application: owner, ..
                }
                | Record::Slider {
                    application: owner, ..
                }
                | Record::Focus {
                    application: owner, ..
                }
                | Record::VirtualScroll {
                    application: owner, ..
                }
                | Record::Dock {
                    application: owner, ..
                } => owner,
            };
            owner
                .as_ref()
                .is_some_and(|owner| Rc::ptr_eq(owner, application))
                .then_some(*id)
        });
        self.take_records(removed.collect())
    }

    /// Marks a boundary from which newly retained records can be rolled back.
    pub(crate) fn checkpoint(&self) -> EntityCheckpoint {
        EntityCheckpoint {
            next_id: self.next_id,
        }
    }

    /// Removes records allocated after `checkpoint` without reusing their ids.
    pub(crate) fn rollback(&mut self, checkpoint: EntityCheckpoint) -> EntityRelease {
        let removed = self
            .records
            .keys()
            .copied()
            .filter(|id| *id >= checkpoint.next_id)
            .collect();
        self.take_records(removed)
    }

    fn take_records(&mut self, ids: HashSet<u32>) -> EntityRelease {
        if ids.is_empty() {
            return EntityRelease::empty();
        }
        let handles = ids
            .iter()
            .map(|id| (u64::from(self.id) << STORE_SHIFT) | u64::from(*id))
            .collect();
        let mut records = Vec::with_capacity(ids.len());
        let mut views = Vec::new();
        for id in ids {
            if let Some(stored) = self.records.remove(&id) {
                if let Record::View { view, runtime, .. } = &stored.record {
                    views.push((view.clone(), runtime.clone()));
                }
                records.push(stored);
            }
        }
        EntityRelease {
            handles,
            _records: records,
            views,
        }
    }

    /// Tests count live handles to detect unbounded growth. [`Self::push`]
    /// enforces the capacity limit.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Return focus handles in creation order so tests can identify which
    /// control has focus.
    #[cfg(test)]
    pub(crate) fn focus_handles(&self) -> Vec<FocusHandle> {
        let mut ids: Vec<u32> = self.records.keys().copied().collect();
        ids.sort_unstable();
        ids.iter()
            .filter_map(
                |id| match self.records.get(id).map(|stored| &stored.record) {
                    Some(Record::Focus { handle, .. }) => Some(handle.clone()),
                    _ => None,
                },
            )
            .collect()
    }

    /// Lets tests change a slider from Rust and check that the next frame
    /// doesn't reenter the VM.
    #[cfg(test)]
    pub(crate) fn first_slider(&self) -> Option<Entity<SliderState>> {
        self.records
            .values()
            .find_map(|stored| match &stored.record {
                Record::Slider { state, .. } => Some(state.clone()),
                _ => None,
            })
    }

    /// Lets tests change a one-time code from Rust and check that the next
    /// frame doesn't reenter the VM.
    #[cfg(test)]
    pub(crate) fn first_otp(&self) -> Option<Entity<OtpState>> {
        self.records
            .values()
            .find_map(|stored| match &stored.record {
                Record::Otp { state, .. } => Some(state.clone()),
                _ => None,
            })
    }

    /// Lets tests inspect the stored `Date` variant. A single date uses
    /// `Date::Single`, not a range with no end.
    #[cfg(test)]
    pub(crate) fn first_calendar(&self) -> Option<Entity<CalendarState>> {
        self.records
            .values()
            .find_map(|stored| match &stored.record {
                Record::Calendar { state, .. } => Some(state.clone()),
                _ => None,
            })
    }

    #[cfg(test)]
    pub(crate) fn first_input(&self) -> Option<Entity<InputState>> {
        self.records
            .values()
            .find_map(|stored| match &stored.record {
                Record::Input { state, .. } => Some(state.clone()),
                _ => None,
            })
    }

    /// Extracts the entity ID if the handle belongs to this store.
    ///
    /// Scripts receive handles only from their own runtime. A mismatch
    /// indicates a host bug, so the store logs it and returns `None` instead
    /// of throwing a script exception.
    fn entity_id(&self, handle: EntityHandle) -> Option<u32> {
        let store = (handle >> STORE_SHIFT) as u32;
        if store != self.id {
            tracing::error!(
                "entity handle {handle} belongs to store {store}, not to store {}",
                self.id
            );
            return None;
        }
        Some((handle & ENTITY_ID_MASK) as u32)
    }

    fn record(&self, handle: EntityHandle) -> Option<&Record> {
        self.records
            .get(&self.entity_id(handle)?)
            .map(|stored| &stored.record)
    }

    fn record_mut(&mut self, handle: EntityHandle) -> Option<&mut Record> {
        let id = self.entity_id(handle)?;
        self.records.get_mut(&id).map(|stored| &mut stored.record)
    }

    fn push(&mut self, record: Record) -> Result<EntityHandle, EntityLimitError> {
        self.ensure_capacity()?;
        let id = self.next_id;
        self.next_id = self
            .next_id
            .checked_add(1)
            .expect("a shell runtime cannot create more than 2^32 retained entities");
        self.records.insert(
            id,
            StoredRecord {
                record,
                owner: crate::scope::current_view().map(|view| view.entity_id()),
            },
        );
        Ok((u64::from(self.id) << STORE_SHIFT) | u64::from(id))
    }

    fn ensure_capacity(&self) -> Result<(), EntityLimitError> {
        (self.records.len() < MAX_LIVE_ENTITIES)
            .then_some(())
            .ok_or(EntityLimitError)
    }
}

/// Delivers one named text event to `handler`.
///
/// Using the mode marker as a type parameter lets both text states share the
/// same filter and subscription logic so they agree on events like `change`.
fn subscribe_to_events<M: InputModeKind>(
    state: &Entity<InputBaseState<M>>,
    event: InputEventName,
    window: &mut Window,
    cx: &mut App,
    handler: impl Fn(&InputEvent, &mut Window, &mut App) + 'static,
) -> Subscription {
    window.subscribe(state, cx, move |_, emitted: &InputEvent, window, cx| {
        if event.matches(emitted) {
            handler(emitted, window, cx);
        }
    })
}

fn allocate_store_id(next: u32) -> Option<(u32, u32)> {
    (next <= MAX_STORE_ID).then(|| (next, next + 1))
}

/// The events a script can subscribe to, named for what they mean rather than
/// for the key that produced them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputEventName {
    Change,
    Submit,
    Focus,
    Blur,
}

impl InputEventName {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "change" => Some(Self::Change),
            "submit" => Some(Self::Submit),
            "focus" => Some(Self::Focus),
            "blur" => Some(Self::Blur),
            _ => None,
        }
    }

    pub const NAMES: &'static [&'static str] = &["change", "submit", "focus", "blur"];

    fn matches(self, event: &InputEvent) -> bool {
        matches!(
            (self, event),
            (Self::Change, InputEvent::Change)
                | (Self::Submit, InputEvent::PressEnter { .. })
                | (Self::Focus, InputEvent::Focus)
                | (Self::Blur, InputEvent::Blur)
        )
    }
}

/// The two slider events available to scripts.
///
/// `change` fires for every pixel of a drag. Use it for live readouts.
/// `release` fires once. Use it to send a request, write the value, or add an
/// undo entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SliderEventName {
    Change,
    Release,
}

impl SliderEventName {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "change" => Some(Self::Change),
            "release" => Some(Self::Release),
            _ => None,
        }
    }

    pub const NAMES: &'static [&'static str] = &["change", "release"];

    /// Returns the slider value if the event matches the subscription.
    fn value(self, event: &SliderEvent) -> Option<SliderValue> {
        match (self, event) {
            (Self::Change, SliderEvent::Change(value))
            | (Self::Release, SliderEvent::Release(value)) => Some(*value),
            _ => None,
        }
    }
}

/// The four events available to scripts for a one-time code input.
///
/// Unlike a text input, `OtpState` never emits `InputEvent::PressEnter`, so
/// `submit` would never fire. A separate completion event lets scripts
/// validate each `change` without starting verification early.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OtpEventName {
    Change,
    Complete,
    Focus,
    Blur,
}

impl OtpEventName {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "change" => Some(Self::Change),
            "complete" => Some(Self::Complete),
            "focus" => Some(Self::Focus),
            "blur" => Some(Self::Blur),
            _ => None,
        }
    }

    pub const NAMES: &'static [&'static str] = &["change", "complete", "focus", "blur"];

    fn matches(self, event: &OtpEvent) -> bool {
        matches!(
            (self, event),
            (Self::Change, OtpEvent::Change)
                | (Self::Complete, OtpEvent::Complete)
                | (Self::Focus, OtpEvent::Focus)
                | (Self::Blur, OtpEvent::Blur)
        )
    }
}

/// Returns the default editor style without overriding any colors.
///
/// Base resolves colors from the active palette on every render. An input
/// created in `init` can outlive the palette used to create it. Copying the
/// default light colors there could leave a black caret and an invisible
/// placeholder in dark mode.
fn editor_style() -> InputEditorStyle {
    InputEditorStyle::default()
}

#[cfg(test)]
mod tests {
    #[gpui::test]
    fn an_input_paints_with_the_palette_that_is_current_not_the_one_it_was_built_under(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::hsla;

        // Create the input style before a task installs the palette, as a
        // script can do in `init`.
        let style = super::editor_style();
        assert_eq!(
            style.foreground.a, 0.,
            "the shell must project nothing, or base cannot tell unset from chosen"
        );

        cx.update(|cx| {
            let mut dark = gpui_base::SemanticThemeTokens::default();
            dark.colors.foreground = hsla(0., 0., 0.98, 1.0);
            dark.colors.muted_foreground = hsla(0., 0., 0.64, 1.0);
            let resolved = style.resolved(&dark);

            // The caret uses the foreground color and the placeholder uses the
            // muted foreground.
            assert_eq!(resolved.caret, dark.colors.foreground);
            assert_eq!(resolved.muted_foreground, dark.colors.muted_foreground);

            let mut light = gpui_base::SemanticThemeTokens::default();
            light.colors.foreground = hsla(0., 0., 0.04, 1.0);
            assert_ne!(
                style.resolved(&light).caret,
                resolved.caret,
                "the same projected style must follow whichever palette is current"
            );
            let _ = cx;
        });
    }

    use super::*;
    use gpui::{TestAppContext, VisualTestContext};

    #[test]
    fn a_released_handle_stops_resolving() {
        let mut store = EntityStore::try_new().expect("store id");
        // Returning `None` lets the shell report a stale handle without
        // panicking.
        let unissued = u64::from(store.id) << STORE_SHIFT;
        assert!(store.input(unissued).is_none());
        assert!(!store.release(unissued));
    }

    #[test]
    fn a_store_starts_empty() {
        let store = EntityStore::try_new().expect("store id");
        assert_eq!(store.len(), 0);
        assert!(store.is_empty());
    }

    #[test]
    fn live_entity_limit_is_enforced_by_the_store() {
        let mut store = EntityStore::try_new().expect("store id");
        for _ in 0..MAX_LIVE_ENTITIES {
            store
                .push(Record::VirtualScroll {
                    handle: VirtualListScrollHandle::new(),
                    application: None,
                })
                .expect("the advertised live-entity capacity");
        }

        let overflow = store.push(Record::VirtualScroll {
            handle: VirtualListScrollHandle::new(),
            application: None,
        });
        assert_eq!(overflow, Err(EntityLimitError));
        assert_eq!(store.len(), MAX_LIVE_ENTITIES);
    }

    #[test]
    fn a_handle_from_another_store_does_not_resolve() {
        let first = EntityStore::try_new().expect("first store id");
        let second = EntityStore::try_new().expect("second store id");
        assert_ne!(first.id, second.id, "stores must not share an id");

        // Slot zero can occur in both stores. Only the high bits identify the
        // store.
        let foreign = u64::from(second.id) << STORE_SHIFT;
        assert!(first.entity_id(foreign).is_none());
    }

    #[gpui::test]
    fn released_and_cleared_handles_are_never_reissued(cx: &mut TestAppContext) {
        let mut store = EntityStore::try_new().expect("store id");
        let window = cx.add_window(|_, _| gpui::Empty);
        let mut context = VisualTestContext::from_window(*window, cx);

        let first = context
            .update(|window, cx| store.create_input(None, None, None, window, cx))
            .expect("room");
        assert!(store.release(first));
        let second = context
            .update(|window, cx| store.create_input(None, None, None, window, cx))
            .expect("room");
        assert_ne!(first, second);
        assert!(store.input(first).is_none());
        assert!(store.input(second).is_some());

        store.clear();
        let third = context
            .update(|window, cx| store.create_input(None, None, None, window, cx))
            .expect("room");
        assert_ne!(second, third);
        assert!(store.input(second).is_none());
        assert!(store.input(third).is_some());
    }

    /// The store can release a focus handle individually or with the rest of
    /// an application's state.
    #[gpui::test]
    fn a_focus_handle_is_retained_and_released_like_any_other_entity(cx: &mut TestAppContext) {
        let mut store = EntityStore::try_new().expect("store id");
        let window = cx.add_window(|_, _| gpui::Empty);
        let mut context = VisualTestContext::from_window(*window, cx);

        let focus = context
            .update(|_, cx| store.create_focus(None, cx))
            .expect("room");
        let input = context
            .update(|window, cx| store.create_input(None, None, None, window, cx))
            .expect("room");

        // A focus handle and an input aren't interchangeable.
        assert!(store.focus(focus).is_some());
        assert!(store.input(focus).is_none());
        assert!(store.focus(input).is_none());

        assert!(store.release(focus));
        assert!(store.focus(focus).is_none());
        assert!(store.input(input).is_some());
    }

    /// `Textarea::new` requires `TextareaState`, so the store must distinguish
    /// textarea handles from handles for `InputState`.
    #[gpui::test]
    fn a_textarea_handle_is_never_mistaken_for_an_input(cx: &mut TestAppContext) {
        let mut store = EntityStore::try_new().expect("store id");
        let window = cx.add_window(|_, _| gpui::Empty);
        let mut context = VisualTestContext::from_window(*window, cx);

        let input = context
            .update(|window, cx| store.create_input(None, None, None, window, cx))
            .expect("room");
        let textarea = context
            .update(|window, cx| store.create_textarea(None, None, Some(4), None, window, cx))
            .expect("room");

        assert!(store.textarea(input).is_none());
        assert!(store.input(textarea).is_none());
        assert!(store.textarea(textarea).is_some());

        // `subscribe_input` handles both types.
        assert!(context.update(|window, cx| store.subscribe_input(
            textarea,
            InputEventName::Change,
            window,
            cx,
            |_, _, _| {}
        )));

        assert!(store.release(textarea));
        assert!(store.textarea(textarea).is_none());
        assert!(store.input(input).is_some());
    }

    #[gpui::test]
    fn releasing_an_application_drops_only_its_entities(cx: &mut TestAppContext) {
        let mut store = EntityStore::try_new().expect("store id");
        let first_application = ApplicationGeneration::new(1);
        let second_application = ApplicationGeneration::new(2);
        let window = cx.add_window(|_, _| gpui::Empty);
        let mut context = VisualTestContext::from_window(*window, cx);

        let first = context
            .update(|window, cx| {
                store.create_input(None, None, Some(first_application.clone()), window, cx)
            })
            .expect("room");
        let second = context
            .update(|window, cx| {
                store.create_input(None, None, Some(second_application.clone()), window, cx)
            })
            .expect("room");
        let focus = context
            .update(|_, cx| store.create_focus(Some(first_application.clone()), cx))
            .expect("room");

        store.release_application(&first_application).retire(cx);

        assert!(store.input(first).is_none());
        assert!(store.focus(focus).is_none());
        assert!(store.input(second).is_some());
    }

    #[test]
    fn store_ids_stop_before_the_javascript_safe_namespace_would_wrap() {
        assert_eq!(
            allocate_store_id(MAX_STORE_ID),
            Some((MAX_STORE_ID, MAX_STORE_ID + 1))
        );
        assert_eq!(allocate_store_id(MAX_STORE_ID + 1), None);
    }
}
