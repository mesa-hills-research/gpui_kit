//! JavaScript bindings for [`crate::dock`]. The engine-independent code hosts
//! a script view in a [`Panel`], forwards appearance hooks to [`DockChrome`],
//! and encodes their arguments as JSON.
//!
//! `DockArea.new(id)` creates a [`gpui_base::dock::DockArea`] in the entity
//! store and returns a handle. Retaining the layout preserves user changes
//! between script renders, including drags, resizes, closed tabs, and
//! collapsed docks.
//!
//! # Chrome and commands
//!
//! GPUI first requests the four `dock_area(...)` handlers during layout. Each
//! runs in [`ScopePhase::Layout`] with a temporary arena. The runtime leaves
//! pending jobs for later and caches descriptions by callback and native
//! state. An unchanged frame reuses the description without entering the VM.
//! See [`ShellRuntime::describe_dock_chrome`].
//!
//! A handler can rerun whenever native state changes. Callbacks registered
//! inside it could outlive the temporary description. Use a
//! [`DockCommand`](crate::dock::DockCommand) instead. Commands like
//! `select_tab(group, i)`, `close_panel(group, id)`, and `toggle_dock(dock)`
//! identify the container and action. They use contexts from the last drawn
//! frame and retain no script values.
//!
//! # Restoring panels
//!
//! `DockArea.register_panel(name, Class)` registers a builder with
//! [`PanelRegistry`](gpui_base::dock::PanelRegistry). A panel can supply
//! `serialize()` to save its state. When restoring the layout, the builder
//! constructs `Class` and passes non-null saved data to the instance's
//! `deserialize(data)` method.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use gpui::{
    AnyElement, App, AppContext as _, Empty, Entity, EntityId, IntoElement as _,
    ParentElement as _, Styled as _, Window, div, px,
};
use gpui_base::dock::{
    DockContext, DockEvent, DockPlacement, DropIndicator, PanelId, TabGroupContext,
};
use rquickjs::{Ctx, Exception, Object, Persistent, Result as JsResult, Value, function::Func};
use serde_json::{Value as Json, json};

use crate::{
    dock::{
        DockChrome, PanelScript, ScriptDockSkin, ScriptPanel, dock_data, drop_indicator_data,
        tab_group_data,
    },
    entities::EntityHandle,
    materialize::dock_placement,
    scope::{self, ScopePhase},
    spec::{CallbackId, Component, SpecArena, SpecId},
    view::ScriptView,
};

use super::{ShellRuntime, ViewType};

/// Installs the host half of the dock API. The prelude wraps these into
/// `DockArea`, `dock_area(...)`, and `dock_content()`.
pub fn install(
    ctx: &Ctx<'_>,
    module: &Object<'_>,
    runtime: std::rc::Weak<ShellRuntime>,
) -> JsResult<()> {
    let _ = module;
    let globals = ctx.globals();

    let create = runtime.clone();
    globals.set(
        "__dock_area_new",
        Func::from(
            move |ctx: Ctx<'_>, id: String, version: Option<f64>| -> JsResult<EntityHandle> {
                refuse_in_render(&ctx, "DockArea.new(id)")?;
                let runtime = alive(&ctx, &create)?;
                let chrome = Rc::new(ScriptChrome::new(std::rc::Rc::downgrade(&runtime)));
                let skin = ScriptDockSkin::new(chrome.clone()).with_slots(chrome.slots());
                let version = version
                    .map(|value| non_negative_integer(&ctx, value, "DockArea.new version"))
                    .transpose()?
                    .map(|value| {
                        usize::try_from(value).map_err(|_| {
                            Exception::throw_range(
                                &ctx,
                                "DockArea.new version exceeds this platform's index range",
                            )
                        })
                    })
                    .transpose()?;
                scope::with_current(|window, cx| {
                    runtime
                        .entities()
                        .create_dock(
                            &id,
                            version,
                            skin,
                            scope::current_application_generation(),
                            window,
                            cx,
                        )
                        .map_err(|_| super::entity_api::entity_limit_reached(&ctx))
                })
                .ok_or_else(|| {
                    Exception::throw_type(
                        &ctx,
                        "DockArea.new(id) needs a live host call; call it from init() or an \
                         event handler",
                    )
                })?
            },
        ),
    )?;

    // Apply edits in order after the script returns. `add_panel` can refer to
    // a view still waiting for `cx.new(Class)` to finish, and `load`
    // constructs views. Queue removals too so they can't run ahead of either
    // operation.
    let add = runtime.clone();
    globals.set(
        "__dock_add_panel",
        Func::from(
            move |ctx: Ctx<'_>,
                  dock: EntityHandle,
                  view: u32,
                  options: PanelOptions|
                  -> JsResult<()> {
                refuse_in_render(&ctx, "add_panel(view, options)")?;
                let runtime = alive(&ctx, &add)?;
                // Validated here rather than at the boundary, so a bad
                // placement is reported at the line that wrote it.
                placement_of(&ctx, &options.placement)?;
                let live = { runtime.entities().dock(dock).is_some() };
                if !live {
                    return Err(released(&ctx));
                }
                let name = qualified_name(&options.name);
                runtime.queue_dock_edit(
                    &ctx,
                    dock,
                    DockEdit::AddPanel {
                        view,
                        name,
                        options,
                    },
                    "add_panel(view, options)",
                )
            },
        ),
    )?;

    let remove = runtime.clone();
    globals.set(
        "__dock_remove_panel",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, panel: f64| -> JsResult<()> {
                refuse_in_render(&ctx, "remove_panel(id)")?;
                let panel = non_negative_integer(&ctx, panel, "remove_panel(id)")?;
                let runtime = alive(&ctx, &remove)?;
                let live = { runtime.entities().dock(dock).is_some() };
                if !live {
                    return Err(released(&ctx));
                }
                runtime.queue_dock_edit(
                    &ctx,
                    dock,
                    DockEdit::RemovePanel(panel),
                    "remove_panel(id)",
                )
            },
        ),
    )?;

    // Pass the panel list and saved layout to the prelude as JSON.
    let panels = runtime.clone();
    globals.set(
        "__dock_panels",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle| -> JsResult<String> {
                let area = area_of(&ctx, &panels, dock)?;
                let listed = scope::with_current_app(|cx| {
                    let area = area.read(cx);
                    let mut listed = Vec::new();
                    for placement in PLACEMENTS {
                        let Some(tree) = area.layout(placement) else {
                            continue;
                        };
                        // Walk the nodes instead of using `tree.panels()` so
                        // the script can tell which group holds the panel,
                        // where it sits, and whether it's active.
                        tree.root().walk(&mut |node| {
                            let (panels, active_ix) = match node.kind() {
                                gpui_base::dock::PaneRef::Tabs { panels, active_ix } => {
                                    (panels.to_vec(), Some(active_ix))
                                }
                                gpui_base::dock::PaneRef::Split { .. } => return,
                            };
                            for (index, id) in panels.into_iter().enumerate() {
                                let Some(panel) = area.panel(id) else {
                                    continue;
                                };
                                listed.push(json!({
                                    "id": id.as_u64(),
                                    "name": panel.panel_name(cx),
                                    "placement": placement_word(placement),
                                    "node": node.id().as_u64(),
                                    "index": index,
                                    "active": active_ix == Some(index),
                                    "visible": panel.visible(cx),
                                    "closable": panel.closable(cx),
                                    "zoomable": panel.zoomable(cx),
                                }));
                            }
                        });
                    }
                    Json::Array(listed)
                })
                .ok_or_else(|| needs_call(&ctx, "panels()"))?;
                Ok(listed.to_string())
            },
        ),
    )?;

    let dump = runtime.clone();
    globals.set(
        "__dock_dump",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle| -> JsResult<String> {
                let area = area_of(&ctx, &dump, dock)?;
                let state = scope::with_current_app(|cx| area.read(cx).dump(cx))
                    .ok_or_else(|| needs_call(&ctx, "dump()"))?;
                serde_json::to_string(&state).map_err(|error| {
                    Exception::throw_type(&ctx, &format!("this layout has no JSON form: {error}"))
                })
            },
        ),
    )?;

    // Loading a layout builds views through the panel registry. Wait until
    // QuickJS releases the runtime lock, as for `cx.new(Class)`.
    let load = runtime.clone();
    globals.set(
        "__dock_load",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, state: JsonArgument| -> JsResult<()> {
                refuse_in_render(&ctx, "load(state)")?;
                let runtime = alive(&ctx, &load)?;
                let live = { runtime.entities().dock(dock).is_some() };
                if !live {
                    return Err(released(&ctx));
                }
                let state = serde_json::from_value(state.0).map_err(|error| {
                    Exception::throw_type(
                        &ctx,
                        &format!("this is not a layout written by dump(): {error}"),
                    )
                })?;
                runtime.queue_dock_edit(&ctx, dock, DockEdit::Load(Box::new(state)), "load(state)")
            },
        ),
    )?;

    // Expose a separate getter for each dock property so a script reads only
    // the value it needs.
    let is_open = runtime.clone();
    globals.set(
        "__dock_is_open",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, placement: String| -> JsResult<bool> {
                let area = area_of(&ctx, &is_open, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current_app(|cx| area.read(cx).is_dock_open(placement))
                    .ok_or_else(|| needs_call(&ctx, "is_dock_open(placement)"))
            },
        ),
    )?;

    let has_dock = runtime.clone();
    globals.set(
        "__dock_has",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, placement: String| -> JsResult<bool> {
                let area = area_of(&ctx, &has_dock, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current_app(|cx| area.read(cx).has_dock(placement))
                    .ok_or_else(|| needs_call(&ctx, "has_dock(placement)"))
            },
        ),
    )?;

    let toggle = runtime.clone();
    globals.set(
        "__dock_toggle",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, placement: String| -> JsResult<()> {
                refuse_in_render(&ctx, "toggle_dock(placement)")?;
                let area = area_of(&ctx, &toggle, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current(|window, cx| {
                    area.update(cx, |area, cx| area.toggle_dock(placement, window, cx));
                })
                .ok_or_else(|| needs_call(&ctx, "toggle_dock(placement)"))
            },
        ),
    )?;

    let remove_dock = runtime.clone();
    globals.set(
        "__dock_remove",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, placement: String| -> JsResult<()> {
                refuse_in_render(&ctx, "remove_dock(placement)")?;
                let area = area_of(&ctx, &remove_dock, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current(|window, cx| {
                    area.update(cx, |area, cx| area.remove_dock(placement, window, cx));
                })
                .ok_or_else(|| needs_call(&ctx, "remove_dock(placement)"))
            },
        ),
    )?;

    let dock_size = runtime.clone();
    globals.set(
        "__dock_size",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, placement: String| -> JsResult<Option<f32>> {
                let area = area_of(&ctx, &dock_size, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current_app(|cx| area.read(cx).dock_size(placement).map(f32::from))
                    .ok_or_else(|| needs_call(&ctx, "dock_size(placement)"))
            },
        ),
    )?;

    let set_dock_size = runtime.clone();
    globals.set(
        "__dock_set_size",
        Func::from(
            move |ctx: Ctx<'_>,
                  dock: EntityHandle,
                  placement: String,
                  value: f32|
                  -> JsResult<()> {
                refuse_in_render(&ctx, "set_dock_size(placement, size)")?;
                finite_non_negative(&ctx, value, "set_dock_size(placement, size)")?;
                let area = area_of(&ctx, &set_dock_size, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current(|window, cx| {
                    area.update(cx, |area, cx| {
                        area.set_dock_size(placement, px(value), window, cx)
                    });
                })
                .ok_or_else(|| needs_call(&ctx, "set_dock_size(placement, size)"))
            },
        ),
    )?;

    let collapsible = runtime.clone();
    globals.set(
        "__dock_set_collapsible",
        Func::from(
            move |ctx: Ctx<'_>,
                  dock: EntityHandle,
                  placement: String,
                  value: bool|
                  -> JsResult<()> {
                refuse_in_render(&ctx, "set_dock_collapsible(placement, collapsible)")?;
                let area = area_of(&ctx, &collapsible, dock)?;
                let placement = placement_of(&ctx, &placement)?;
                scope::with_current(|window, cx| {
                    area.update(cx, |area, cx| {
                        area.set_dock_collapsible(placement, value, window, cx)
                    });
                })
                .ok_or_else(|| needs_call(&ctx, "set_dock_collapsible(placement, collapsible)"))
            },
        ),
    )?;

    let locked = runtime.clone();
    globals.set(
        "__dock_is_locked",
        Func::from(move |ctx: Ctx<'_>, dock: EntityHandle| -> JsResult<bool> {
            let area = area_of(&ctx, &locked, dock)?;
            scope::with_current_app(|cx| area.read(cx).is_locked())
                .ok_or_else(|| needs_call(&ctx, "is_locked()"))
        }),
    )?;

    let set_locked = runtime.clone();
    globals.set(
        "__dock_set_locked",
        Func::from(
            move |ctx: Ctx<'_>, dock: EntityHandle, value: bool| -> JsResult<()> {
                refuse_in_render(&ctx, "set_locked(locked)")?;
                let area = area_of(&ctx, &set_locked, dock)?;
                scope::with_current(|window, cx| {
                    area.update(cx, |area, cx| area.set_locked(value, window, cx));
                })
                .ok_or_else(|| needs_call(&ctx, "set_locked(locked)"))
            },
        ),
    )?;

    let zoomed = runtime.clone();
    globals.set(
        "__dock_is_zoomed",
        Func::from(move |ctx: Ctx<'_>, dock: EntityHandle| -> JsResult<bool> {
            let area = area_of(&ctx, &zoomed, dock)?;
            scope::with_current_app(|cx| area.read(cx).is_zoomed())
                .ok_or_else(|| needs_call(&ctx, "is_zoomed()"))
        }),
    )?;

    let zoom_out = runtime.clone();
    globals.set(
        "__dock_zoom_out",
        Func::from(move |ctx: Ctx<'_>, dock: EntityHandle| -> JsResult<()> {
            refuse_in_render(&ctx, "zoom_out()")?;
            let area = area_of(&ctx, &zoom_out, dock)?;
            scope::with_current(|window, cx| {
                area.update(cx, |area, cx| area.set_zoomed_out(window, cx));
            })
            .ok_or_else(|| needs_call(&ctx, "zoom_out()"))
        }),
    )?;

    let subscribe = runtime.clone();
    globals.set(
        "__dock_on",
        Func::from(
            move |ctx: Ctx<'_>,
                  dock: EntityHandle,
                  name: String,
                  handler: super::entity_api::Handler|
                  -> JsResult<bool> {
                subscribe_dock(&ctx, &subscribe, dock, &name, handler)
            },
        ),
    )?;

    let register = runtime.clone();
    globals.set(
        "__dock_register_panel",
        Func::from(
            move |ctx: Ctx<'_>, name: String, class: PanelClass| -> JsResult<String> {
                let runtime = alive(&ctx, &register)?;
                let view_type = ViewType::from_panel_class(class.0);
                runtime.register_panel_class(&ctx, &name, view_type)
            },
        ),
    )?;

    install_elements(&globals, runtime.clone())?;

    let discard = runtime.clone();
    globals.set(
        "__dock_release",
        Func::from(move |handle: EntityHandle| {
            discard
                .upgrade()
                .is_some_and(|runtime| runtime.entities().release(handle))
        }),
    )?;

    Ok(())
}

/// Every region a panel can live in, in the order `panels()` reports them.
const PLACEMENTS: [DockPlacement; 4] = [
    DockPlacement::Center,
    DockPlacement::Left,
    DockPlacement::Right,
    DockPlacement::Bottom,
];

fn placement_word(placement: DockPlacement) -> &'static str {
    match placement {
        DockPlacement::Center => "center",
        DockPlacement::Left => "left",
        DockPlacement::Right => "right",
        DockPlacement::Bottom => "bottom",
    }
}

/// The options for `add_panel(view, options)`. Keep plain data in the queue
/// until the runtime can resolve the view.
pub(in crate::engine) struct PanelOptions {
    name: String,
    placement: String,
    size: Option<f32>,
    closable: bool,
    zoomable: bool,
    visible: bool,
}

impl<'js> rquickjs::FromJs<'js> for PanelOptions {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        let object = value.as_object().ok_or_else(|| {
            Exception::throw_type(ctx, "add_panel(view, options) expects an options object")
        })?;
        let name = object.get::<_, String>("name")?;
        if name.is_empty() {
            return Err(Exception::throw_type(
                ctx,
                "add_panel(view, options) expects a non-empty name",
            ));
        }
        let size = object.get::<_, Option<f32>>("size")?;
        if let Some(size) = size {
            finite_non_negative(ctx, size, "add_panel size")?;
        }
        Ok(Self {
            name,
            placement: object
                .get::<_, Option<String>>("placement")?
                .unwrap_or_else(|| "center".to_owned()),
            size,
            closable: object.get::<_, Option<bool>>("closable")?.unwrap_or(true),
            zoomable: object.get::<_, Option<bool>>("zoomable")?.unwrap_or(true),
            visible: object.get::<_, Option<bool>>("visible")?.unwrap_or(true),
        })
    }
}

/// A view class retained by a host function. Save it in `FromJs` while `Ctx`
/// and `Value` share a lifetime. A closure infers separate lifetimes for them.
struct PanelClass(Persistent<Object<'static>>);

impl<'js> rquickjs::FromJs<'js> for PanelClass {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        let class = value.as_object().ok_or_else(|| {
            Exception::throw_type(
                ctx,
                "register_panel(name, Class) expects the View subclass the panel is rebuilt from",
            )
        })?;
        Ok(Self(Persistent::save(ctx, class.clone())))
    }
}

/// A plain-data argument converted where the lifetimes still agree.
struct JsonArgument(Json);

impl<'js> rquickjs::FromJs<'js> for JsonArgument {
    fn from_js(ctx: &Ctx<'js>, value: Value<'js>) -> JsResult<Self> {
        Ok(Self(super::host::to_json(ctx, &value, 0)?))
    }
}

/// The script implementation of [`DockChrome`]. Each time a snapshot is
/// replayed, [`crate::materialize`] writes its handlers to slots shared with
/// the skin. The skin outlives snapshots, but callback ids and cached
/// descriptions belong to the snapshot that registered them.
pub(super) struct ScriptChrome {
    runtime: std::rc::Weak<ShellRuntime>,
    slots: Rc<crate::dock::DockChromeSlots>,
    cache: RefCell<HashMap<ChromeSlotKey, ChromeSpec>>,
}

const MAX_CHROME_CACHE_ENTRIES: usize = 4_096;

/// The cache key for a piece of dock chrome. A container uses the same key
/// each time it requests that piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ChromeSlotKey {
    TabBar(u64),
    EmptyGroup(u64),
    /// The only cache key without a container. Only the group under the
    /// pointer draws an indicator. Other groups clear theirs on the same drag
    /// event. [`DropIndicator`] has no node id.
    DropIndicator,
    Dock(DockPlacement),
}

struct ChromeSpec {
    callback: CallbackId,
    payload: Json,
    arena: SpecArena,
    root: Option<SpecId>,
}

impl ScriptChrome {
    fn new(runtime: std::rc::Weak<ShellRuntime>) -> Self {
        Self {
            runtime,
            slots: Rc::new(crate::dock::DockChromeSlots::default()),
            cache: RefCell::new(HashMap::new()),
        }
    }

    fn slots(&self) -> Rc<crate::dock::DockChromeSlots> {
        self.slots.clone()
    }

    /// Builds an element from the cached description for this callback and
    /// state. On a miss, run the handler and cache the result, including
    /// `null` for empty chrome. If the handler throws, keep the previous entry
    /// and retry on the next frame.
    fn draw(
        &self,
        key: ChromeSlotKey,
        handler: Option<CallbackId>,
        payload: Json,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let handler = handler?;
        let runtime = self.runtime.upgrade()?;
        let stale = self
            .cache
            .borrow()
            .get(&key)
            .is_none_or(|cached| cached.callback != handler || cached.payload != payload);
        if stale {
            let (arena, root) = runtime.describe_dock_chrome(handler, &payload, window, cx)?;
            let mut cache = self.cache.borrow_mut();
            // Clear the cache when a new entry would exceed the limit. There's
            // no reliable way to predict which containers will be reused.
            if cache.len() >= MAX_CHROME_CACHE_ENTRIES && !cache.contains_key(&key) {
                cache.clear();
            }
            cache.insert(
                key,
                ChromeSpec {
                    callback: handler,
                    payload,
                    arena,
                    root,
                },
            );
        }

        // Take the description out of the cache before building it. A nested
        // dock can access the same cache and would panic if this borrow were
        // still active.
        let spec = self.cache.borrow_mut().remove(&key)?;
        let element = spec.root.map(|root| {
            crate::materialize::materialize_subtree(&runtime, &spec.arena, root, window, cx)
        });
        self.cache.borrow_mut().insert(key, spec);
        element
    }
}

impl DockChrome for ScriptChrome {
    fn tab_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
        let hooks = self.slots.get();
        let payload = tab_group_data(group, cx);
        self.draw(
            ChromeSlotKey::TabBar(group.node().as_u64()),
            hooks.tab_bar,
            payload,
            window,
            cx,
        )
        .unwrap_or_else(|| Empty.into_any_element())
    }

    fn empty_group(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let hooks = self.slots.get();
        let payload = tab_group_data(group, cx);
        self.draw(
            ChromeSlotKey::EmptyGroup(group.node().as_u64()),
            hooks.empty_group,
            payload,
            window,
            cx,
        )
    }

    fn drop_indicator(
        &self,
        indicator: DropIndicator,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let hooks = self.slots.get();
        let payload = drop_indicator_data(&indicator);
        self.draw(
            ChromeSlotKey::DropIndicator,
            hooks.drop_indicator,
            payload,
            window,
            cx,
        )
    }

    /// Builds dock chrome around an `AnyElement`. The element cannot cross
    /// into JavaScript, so a temporary slot holds it for `dock_content()` to
    /// consume. If the script omits the placeholder, draw the content after
    /// the returned chrome.
    fn dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let hooks = self.slots.get();
        let Some(handler) = hooks.dock else {
            return content;
        };
        let payload = dock_data(dock);
        let slot = crate::dock::ContentSlot::install(content);
        let drawn = self.draw(
            ChromeSlotKey::Dock(dock.placement()),
            Some(handler),
            payload,
            window,
            cx,
        );
        let unplaced = slot.unplaced();
        drop(slot);

        match (drawn, unplaced) {
            (Some(drawn), None) => drawn,
            (Some(drawn), Some(content)) => {
                tracing::warn!(
                    "a dock's chrome handler drew no dock_content(), so the dock's own panels \
                     are drawn after it; place dock_content() where they belong"
                );
                div()
                    .size_full()
                    .child(drawn)
                    .child(content)
                    .into_any_element()
            }
            (None, Some(content)) => content,
            (None, None) => Empty.into_any_element(),
        }
    }
}

/// A registered panel's view class and its persistence hooks.
pub(super) struct ScriptPanelClass {
    runtime: std::rc::Weak<ShellRuntime>,
    /// The view class while the runtime is alive.
    /// [`register_panel`](gpui_base::dock::register_panel) stores the builder
    /// in an `App` global that can outlive the runtime. Clear the `Option`
    /// during runtime drop to release the `Persistent` class before its
    /// context. Otherwise QuickJS aborts at shutdown.
    view_type: RefCell<Option<ViewType>>,
    policy: Rc<crate::policy::Policy>,
    /// Handles indexed by the views this builder created. No script owns a
    /// restored panel's handle. Release it when Base reports that the panel
    /// left the layout rather than waiting for application unload.
    built: RefCell<HashMap<EntityId, EntityHandle>>,
}

impl ScriptPanelClass {
    pub(super) fn new(
        runtime: std::rc::Weak<ShellRuntime>,
        view_type: ViewType,
        policy: Rc<crate::policy::Policy>,
    ) -> Self {
        Self {
            runtime,
            view_type: RefCell::new(Some(view_type)),
            policy,
            built: RefCell::new(HashMap::new()),
        }
    }

    /// Releases the view class but keeps the registration. As for an unloaded
    /// application, the builder returns a placeholder that draws nothing and
    /// preserves the panel's saved state.
    pub(super) fn retire(&self) {
        self.view_type.borrow_mut().take();
        self.built.borrow_mut().clear();
    }
}

impl PanelScript for ScriptPanelClass {
    fn build(&self, window: &mut Window, cx: &mut App) -> Option<Entity<ScriptView>> {
        let runtime = self.runtime.upgrade()?;
        let view_type = self.view_type.borrow().clone()?;
        let handle = runtime
            .instantiate_nested_view(&view_type, self.policy.clone(), None, window, cx)
            .map_err(|error| tracing::error!("a dock panel's script could not be built: {error}"))
            .ok()?;
        let view = runtime.entities().view(handle)?;
        self.built.borrow_mut().insert(view.entity_id(), handle);
        Some(view)
    }

    /// Calls `serialize()` if the instance provides it. `Panel::dump` has no
    /// `&mut Window` to open a call scope. A host call from the serializer
    /// therefore fails as it would outside any scope.
    fn serialize(&self, view: &Entity<ScriptView>, cx: &App) -> Option<Json> {
        let runtime = self.runtime.upgrade()?;
        let object = view.read(cx).object().clone();
        runtime.call_panel_serialize(&object)
    }

    fn deserialize(
        &self,
        view: &Entity<ScriptView>,
        data: &Json,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        runtime.call_panel_deserialize(view, data, window, cx);
    }

    fn release(&self, view: &Entity<ScriptView>, _: &mut Window, cx: &mut App) {
        let handle = self.built.borrow_mut().remove(&view.entity_id());
        if let (Some(handle), Some(runtime)) = (handle, self.runtime.upgrade()) {
            runtime.release_view_handle(handle, cx);
        }
    }
}

/// Registers the dock area and content placeholder constructors.
fn install_elements(globals: &Object<'_>, runtime: std::rc::Weak<ShellRuntime>) -> JsResult<()> {
    let area = runtime.clone();
    globals.set(
        "__dock_area_element",
        Func::from(move |ctx: Ctx<'_>, handle: EntityHandle| -> JsResult<u32> {
            let runtime = alive(&ctx, &area)?;
            let live = { runtime.entities().dock(handle).is_some() };
            if !live {
                return Err(Exception::throw_type(
                    &ctx,
                    "this dock area has been released and can no longer be drawn",
                ));
            }
            runtime
                .arena_mut()
                .push_dock_area(handle)
                .map_err(|error| Exception::throw_type(&ctx, &error.to_string()))
        }),
    )?;

    globals.set(
        "__dock_content",
        Func::from(move |ctx: Ctx<'_>| -> JsResult<u32> {
            let runtime = alive(&ctx, &runtime)?;
            Ok(runtime.push_component(Component::DockContent))
        }),
    )?;

    Ok(())
}

fn subscribe_dock(
    ctx: &Ctx<'_>,
    runtime: &std::rc::Weak<ShellRuntime>,
    dock: EntityHandle,
    name: &str,
    handler: super::entity_api::Handler,
) -> JsResult<bool> {
    if name != "layout_changed" {
        return Err(Exception::throw_type(
            ctx,
            &format!(
                "unknown dock event `{name}`; the only one is \"layout_changed\", which fires on \
                 every edit, so save on a timer rather than on every one"
            ),
        ));
    }

    let runtime = alive(ctx, runtime)?;
    let owner = runtime.callback_owner();
    let saved = handler.0;
    let dispatcher = std::rc::Rc::downgrade(&runtime);
    let subscribed = scope::with_current(|window, cx| {
        runtime
            .entities()
            .subscribe_dock(dock, window, cx, move |event, window, cx| {
                if !matches!(event, DockEvent::LayoutChanged) {
                    return;
                }
                if let Some(runtime) = dispatcher.upgrade() {
                    runtime.dispatch_dock_event(&saved, &owner, window, cx);
                }
            })
    })
    .ok_or_else(|| needs_call(ctx, "on(\"layout_changed\", handler)"))?;

    if !subscribed {
        return Err(released(ctx));
    }
    Ok(true)
}

/// Returns the layout key `shell:<application>/<panel>`.
fn qualified_name(panel: &str) -> String {
    crate::dock::panel_name(scope::policy().application(), panel).to_owned()
}

fn placement_of(ctx: &Ctx<'_>, name: &str) -> JsResult<DockPlacement> {
    dock_placement(name).ok_or_else(|| {
        Exception::throw_type(
            ctx,
            &format!(
                "`{name}` is not a dock placement; expected \"center\", \"left\", \"right\" or \
                 \"bottom\""
            ),
        )
    })
}

fn area_of(
    ctx: &Ctx<'_>,
    runtime: &std::rc::Weak<ShellRuntime>,
    dock: EntityHandle,
) -> JsResult<Entity<gpui_base::dock::DockArea>> {
    let runtime = alive(ctx, runtime)?;
    let area = { runtime.entities().dock(dock) };
    area.ok_or_else(|| released(ctx))
}

fn alive(ctx: &Ctx<'_>, runtime: &std::rc::Weak<ShellRuntime>) -> JsResult<Rc<ShellRuntime>> {
    runtime
        .upgrade()
        .ok_or_else(|| Exception::throw_type(ctx, "the shell runtime is no longer available"))
}

fn released(ctx: &Ctx<'_>) -> rquickjs::Error {
    Exception::throw_type(
        ctx,
        "this dock area has been released; a handle cannot be used after release()",
    )
}

fn needs_call(ctx: &Ctx<'_>, api: &str) -> rquickjs::Error {
    Exception::throw_type(
        ctx,
        &format!("{api} needs a live host call; call it from init() or an event handler"),
    )
}

fn finite_number(ctx: &Ctx<'_>, value: f32, api: &str) -> JsResult<()> {
    if !value.is_finite() {
        return Err(Exception::throw_type(
            ctx,
            &format!("{api} expects a finite number"),
        ));
    }
    Ok(())
}

fn finite_non_negative(ctx: &Ctx<'_>, value: f32, api: &str) -> JsResult<()> {
    finite_number(ctx, value, api)?;
    if value < 0.0 {
        return Err(Exception::throw_range(
            ctx,
            &format!("{api} expects a non-negative number"),
        ));
    }
    Ok(())
}

fn non_negative_integer(ctx: &Ctx<'_>, value: f64, api: &str) -> JsResult<u64> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_991.0
    {
        return Err(Exception::throw_type(
            ctx,
            &format!("{api} expects a whole, non-negative safe integer"),
        ));
    }
    Ok(value as u64)
}

/// Rejects layout changes during rendering and layout, including chrome
/// callbacks. Changing the layout while describing it could make the
/// description differ from what GPUI draws. Queued edits have the same
/// restriction even though they take effect later.
fn refuse_in_render(ctx: &Ctx<'_>, api: &str) -> JsResult<()> {
    if matches!(
        scope::current_phase(),
        Some(ScopePhase::Render | ScopePhase::Layout)
    ) {
        return Err(Exception::throw_type(
            ctx,
            &format!(
                "{api} changes the layout and cannot be called while one is being described or \
                 laid out; call it from init(), an event handler or a task"
            ),
        ));
    }
    Ok(())
}

/// Converts JSON directly to a JavaScript value. Chrome callbacks receive a
/// payload on each cache miss, so avoid allocating a string just to parse it
/// again with `JSON.parse`.
pub(super) fn to_js<'js>(ctx: &Ctx<'js>, value: &Json) -> JsResult<Value<'js>> {
    Ok(match value {
        Json::Null => Value::new_null(ctx.clone()),
        Json::Bool(flag) => Value::new_bool(ctx.clone(), *flag),
        Json::Number(number) => Value::new_number(ctx.clone(), number.as_f64().unwrap_or(f64::NAN)),
        Json::String(text) => rquickjs::String::from_str(ctx.clone(), text)?.into_value(),
        Json::Array(items) => {
            let array = rquickjs::Array::new(ctx.clone())?;
            for (index, item) in items.iter().enumerate() {
                array.set(index, to_js(ctx, item)?)?;
            }
            array.into_value()
        }
        Json::Object(entries) => {
            let object = Object::new(ctx.clone())?;
            for (key, entry) in entries {
                object.set(key.as_str(), to_js(ctx, entry)?)?;
            }
            object.into_value()
        }
    })
}

/// One queued change to a dock area's layout.
pub(in crate::engine) enum DockEdit {
    /// Install a whole layout, rebuilding its panels through the registry.
    Load(Box<gpui_base::dock::DockAreaState>),
    /// Dock the view one `cx.new(Class)` token names, under `name`.
    AddPanel {
        view: u32,
        /// The qualified panel name `shell:<application>/<panel>`.
        name: String,
        options: PanelOptions,
    },
    /// Removal by panel id regardless of position.
    RemovePanel(u64),
}

/// Applies a queued edit once the runtime can construct views.
pub(super) fn apply_edit(
    runtime: &Rc<ShellRuntime>,
    dock: EntityHandle,
    edit: DockEdit,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<()> {
    let area = { runtime.entities().dock(dock) };
    let Some(area) = area else {
        anyhow::bail!("this dock area was released before an edit to it could be applied");
    };

    match edit {
        DockEdit::Load(state) => area
            .update(cx, |area, cx| area.load(*state, window, cx))
            .map_err(|error| anyhow::anyhow!("{error}")),
        DockEdit::AddPanel {
            view,
            name,
            options,
        } => {
            let handle = runtime.nested_view_for_token(view).ok_or_else(|| {
                anyhow::anyhow!(
                    "add_panel(view, options) was given a view that was released before the \
                     panel could be added"
                )
            })?;
            let body = { runtime.entities().view(handle) }.ok_or_else(|| {
                anyhow::anyhow!(
                    "add_panel(view, options) expects a view from cx.new(Class); this one has \
                     been released"
                )
            })?;
            let placement = dock_placement(&options.placement).ok_or_else(|| {
                anyhow::anyhow!("`{}` is not a dock placement", options.placement)
            })?;
            let script = runtime.panel_script(&name);
            let panel = cx.new(|cx| {
                let mut panel = ScriptPanel::new(&name, body, cx)
                    .with_closable(options.closable)
                    .with_zoomable(options.zoomable)
                    .with_visible(options.visible);
                if let Some(script) = script {
                    panel = panel.with_script(script);
                }
                panel
            });
            area.update(cx, |area, cx| {
                area.add_panel(panel, placement, options.size.map(px), window, cx)
            });
            Ok(())
        }
        DockEdit::RemovePanel(panel) => {
            crate::dock::remove_panel(&area, PanelId::from_u64(panel), window, cx);
            Ok(())
        }
    }
}
