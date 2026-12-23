//! Window roots and presentation-layer plugins.
use crate::focus_trap::trap_around;
use crate::input::Copy;
use crate::text_selection::TextSelectionFocus;
use crate::{GlobalState, StyledExt, TextSelectionLayer};
use gpui::{
    AnyElement, AnyView, App, AppContext, ClipboardItem, Context, Div, Entity, FocusHandle, Global,
    InteractiveElement, IntoElement, KeyBinding, Keystroke, MouseDownEvent, MouseUpEvent,
    ParentElement, Render, Stateful, StyleRefinement, Styled, Subscription, Window, actions,
    canvas, div,
};
use std::{any::TypeId, rc::Rc};

actions!(root, [Tab, TabPrev]);

/// Goes to a control that Tab or Shift-Tab has just moved the focus to. A text field of one line selects its
/// text then, which it doesn't when code gives it the focus.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = root, no_json, no_register)]
pub(crate) struct ReachedByTab {
    /// What had the focus before.
    pub(crate) from: Option<FocusHandle>,
}

pub(crate) const CONTEXT: &str = "Root";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", Tab, Some(CONTEXT)),
        KeyBinding::new("shift-tab", TabPrev, Some(CONTEXT)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
    ]);
}

/// Which way Tab goes.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TabStep {
    Next,
    /// With Shift.
    Previous,
}

impl TabStep {
    /// Moves the focus as the key does. What gets it hears of that from [`tell_reached_by_tab`] alone.
    #[doc(hidden)]
    pub fn go(self, window: &mut Window, cx: &mut App) {
        // A trap with nothing in it that takes the focus must not hang the key.
        const MAX_ATTEMPTS: usize = 100;

        let step = match self {
            Self::Next => Window::focus_next,
            Self::Previous => Window::focus_prev,
        };
        let before = window.focused(cx);
        let trap = crate::active_focus_trap(window, cx);
        step(window, cx);
        let Some(trap) = trap else {
            return;
        };
        // Go around to the trap's other end, or back to where the focus was.
        for _ in 0..MAX_ATTEMPTS {
            if trap.contains_focused(window, cx) || window.focused(cx) == before {
                break;
            }
            step(window, cx);
        }
    }
}

/// Calls `on_tab` for Tab and Shift+Tab. When it returns `false`, the key then moves the focus from where it
/// is by then.
#[doc(hidden)]
pub fn before_tab<E: InteractiveElement>(
    element: E,
    on_tab: impl Fn(TabStep, &mut Window, &mut App) -> bool + 'static,
) -> E {
    let on_tab = Rc::new(on_tab);
    let on_shift_tab = on_tab.clone();
    element
        .on_action(move |_: &Tab, window, cx| {
            if !on_tab(TabStep::Next, window, cx) {
                cx.propagate();
            }
        })
        .on_action(move |_: &TabPrev, window, cx| {
            if !on_shift_tab(TabStep::Previous, window, cx) {
                cx.propagate();
            }
        })
}

/// A presentation layer's retained, per-window facilities.
///
/// Register plugins during application initialization before creating windows.
/// The view renders above application content. Base owns the root regardless of
/// registered plugins or enabled Cargo features.
///
/// On every root render, each plugin participates in three stages:
///
/// 1. [`RootPlugin::prepare`] synchronizes window state before elements are built.
/// 2. [`RootPlugin::style`] supplies defaults for the root surface.
/// 3. [`RootPlugin::decorate`] wraps the completed surface in presentation owned
///    by the plugin.
///
/// Each plugin's [`Render`] output appears in an overlay above application
/// content. Plugins and overlays run in registration order, so later plugins
/// appear above earlier ones. Notify the plugin entity after a state change to
/// render the root again. `prepare` and `style` run during that render and must
/// not notify.
///
/// Factories are captured when a root is created, so registration affects only
/// future windows.
pub trait RootPlugin: Render + Sized {
    /// Synchronize settings derived from this plugin with the window.
    ///
    /// This runs before the root surface and plugin overlays are built. It is
    /// intended for window-scoped state such as rem size or the active text
    /// selection scope, not for producing elements.
    fn prepare(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// Apply this plugin's default styles directly to the root surface.
    ///
    /// Styles set on the [`Root`] instance are refined onto the surface after
    /// this hook and therefore take precedence over plugin defaults.
    fn style(&self, _surface: &mut Stateful<Div>, _window: &mut Window, _cx: &mut App) {}

    /// Add presentation around the completed root surface.
    ///
    /// This runs after plugin defaults and instance styles have been applied.
    /// Return `surface` unchanged when no outer presentation is needed. Typical
    /// uses include client-side window borders or another structural wrapper.
    /// `root` provides read-only access to the root and its application view.
    fn decorate(
        &self,
        surface: AnyElement,
        _root: &Root,
        _window: &mut Window,
        _cx: &mut App,
    ) -> impl IntoElement {
        surface
    }
}

type PluginFactory = Rc<dyn Fn(&mut Window, &mut Context<Root>) -> Plugin>;
type Prepare = Rc<dyn Fn(&mut Window, &mut App)>;
type SurfaceStyle = Rc<dyn Fn(&mut Stateful<Div>, &mut Window, &mut App)>;
type Decorate = Rc<dyn Fn(AnyElement, &Root, &mut Window, &mut App) -> AnyElement>;
#[derive(Default)]
struct PluginRegistry(Vec<(TypeId, PluginFactory)>);
impl Global for PluginRegistry {}
struct Plugin {
    view: AnyView,
    prepare: Prepare,
    style: SurfaceStyle,
    decorate: Decorate,
}

/// The window's content and overlay host, independent of any styled component library.
pub struct Root {
    view: AnyView,
    style: StyleRefinement,
    plugins: Vec<Plugin>,
    /// Reads the system's reduced-motion preference again when the window
    /// becomes active. See [`crate::apply_system_reduce_motion`].
    _activation: Subscription,
    /// A key is released where nothing hears of it once nothing has the focus.
    _focus_lost: Subscription,
}

impl Root {
    /// Register a presentation plugin once per application. Re-registering its
    /// type replaces the factory for future windows rather than mounting it twice.
    pub fn register_plugin<V: RootPlugin>(
        cx: &mut App,
        build: fn(&mut Window, &mut Context<V>) -> V,
    ) {
        if !cx.has_global::<PluginRegistry>() {
            cx.set_global(PluginRegistry::default());
        }
        let factory: PluginFactory = Rc::new(move |window, cx| {
            let entity = cx.new(|cx| build(window, cx));
            let root = cx.weak_entity();
            let observed = entity.clone();
            // Plugin construction can enqueue notifications. Observe only after
            // that effect cycle so mounting a Root does not immediately render
            // application content a second time.
            cx.defer(move |cx| {
                cx.observe(&observed, move |_, cx| {
                    let _ = root.update(cx, |_, cx| cx.notify());
                })
                .detach();
            });
            let prepare = entity.clone();
            let style = entity.clone();
            let decorate = entity.clone();
            Plugin {
                view: entity.into(),
                prepare: Rc::new(move |window, cx| {
                    prepare.update(cx, |state, cx| state.prepare(window, cx))
                }),
                style: Rc::new(move |surface, window, cx| {
                    style.update(cx, |state, cx| state.style(surface, window, cx))
                }),
                decorate: Rc::new(move |surface, root, window, cx| {
                    decorate.update(cx, |state, cx| {
                        state.decorate(surface, root, window, cx).into_any_element()
                    })
                }),
            }
        });
        let plugins = &mut cx.global_mut::<PluginRegistry>().0;
        if let Some(entry) = plugins.iter_mut().find(|(id, _)| *id == TypeId::of::<V>()) {
            entry.1 = factory;
        } else {
            plugins.push((TypeId::of::<V>(), factory));
        }
    }

    pub fn new(view: impl Into<AnyView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        #[cfg(all(target_os = "macos", not(test)))]
        crate::install_window_hit_test_forwarder(window);
        let factories = cx
            .try_global::<PluginRegistry>()
            .map(|e| e.0.clone())
            .unwrap_or_default();
        // Check again on activation. On Windows, GPUI receives preference
        // changes through window messages. On macOS, the preference may have
        // changed while the app was in the background.
        let activation = cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                crate::apply_system_reduce_motion(cx);
            } else {
                // Enter's release goes to another window from here on.
                crate::key_press::release_keys(cx);
            }
        });
        let focus_lost = cx.on_focus_lost(window, |_, window, cx| {
            // The control with the focus went away or was disabled. In a dialog, the keys go on in the
            // dialog, or it wouldn't hear Escape.
            let around = window.focus_lost_restore_target(cx);
            if let Some(trap) = around.and_then(|around| trap_around(&around, window, cx)) {
                crate::key_press::spend_key(cx);
                trap.focus(window, cx);
            } else {
                crate::key_press::release_keys(cx);
            }
        });
        Self {
            view: view.into(),
            style: StyleRefinement::default(),
            plugins: factories
                .into_iter()
                .map(|(_, build)| build(window, cx))
                .collect(),
            _activation: activation,
            _focus_lost: focus_lost,
        }
    }

    /// The original application content entity.
    pub fn view(&self) -> &AnyView {
        &self.view
    }

    /// Find a presentation plugin owned by this window.
    pub fn plugin<V: RootPlugin>(&self) -> Option<Entity<V>> {
        self.plugins
            .iter()
            .find_map(|entry| entry.view.clone().downcast::<V>().ok())
    }

    pub fn read<'a>(window: &'a Window, cx: &'a App) -> &'a Self {
        window
            .root::<Self>()
            .flatten()
            .expect("window must have a Base Root")
            .read(cx)
    }
    pub fn update<R>(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> R,
    ) -> R {
        let root = window
            .root::<Self>()
            .flatten()
            .expect("window must have a Base Root");
        root.update(cx, |root, cx| f(root, window, cx))
    }
    fn on_action_tab(&mut self, _: &Tab, window: &mut Window, cx: &mut Context<Self>) {
        focus_by_tab(TabStep::Next, window, cx);
    }

    fn on_action_tab_prev(&mut self, _: &TabPrev, window: &mut Window, cx: &mut Context<Self>) {
        focus_by_tab(TabStep::Previous, window, cx);
    }

    fn on_action_copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        let text = crate::TextSelection::selected_text(window, cx)
            .trim()
            .to_string();
        if text.is_empty() {
            cx.propagate();
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// The context menu of selectable text copies the window's selection
    /// whatever has focus, a text field included.
    fn on_action_copy_text_selection(
        &mut self,
        _: &crate::CopyTextSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = crate::TextSelection::selected_text(window, cx)
            .trim()
            .to_string();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn on_action_select_all_text(
        &mut self,
        _: &crate::SelectAllText,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::TextSelection::select_all_in_menu_target(window, cx);
    }
}

/// Tab goes to the window's first control, and Shift-Tab to its last, when nothing has the focus. A
/// key goes to no element then, so the bindings of [`Root`] don't see it.
pub(crate) fn focus_first(keystroke: &Keystroke, window: &mut Window, cx: &mut App) {
    let modifiers = keystroke.modifiers;
    if keystroke.key != "tab"
        || modifiers.control
        || modifiers.alt
        || modifiers.platform
        || window.root::<Root>().flatten().is_none()
    {
        return;
    }
    if modifiers.shift {
        focus_by_tab(TabStep::Previous, window, cx);
    } else {
        focus_by_tab(TabStep::Next, window, cx);
    }
}

/// Moves the focus by `step`, and stays inside a focus trap that has it.
fn focus_by_tab(step: TabStep, window: &mut Window, cx: &mut App) {
    let before = window.focused(cx);
    step.go(window, cx);
    if window.focused(cx) != before {
        tell_reached_by_tab(before, window, cx);
    }
}

/// Tells what has the focus that Tab moved it there from `from`, so a text field selects its text. Call it
/// in the handler of a Tab action that moves the focus itself.
#[doc(hidden)]
pub fn tell_reached_by_tab(from: Option<FocusHandle>, window: &mut Window, cx: &mut App) {
    if let Some(focused) = window.focused(cx) {
        focused.dispatch_action(&ReachedByTab { from }, window, cx);
        // Where nothing took it, the action leaves the key that's under way free to go on.
        cx.stop_propagation();
    }
}

impl Styled for Root {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for plugin in &self.plugins {
            (plugin.prepare)(window, cx);
        }
        let mut content = div()
            .id("root")
            .key_context(CONTEXT)
            // A screen reader gets the plain text of the whole application.
            .aria_reads_text(true)
            .capture_key_up(|event, _, cx| crate::key_press::on_key_up(event, cx))
            .on_action(cx.listener(Self::on_action_tab))
            .on_action(cx.listener(Self::on_action_tab_prev))
            .on_action(cx.listener(Self::on_action_copy))
            .on_action(cx.listener(Self::on_action_copy_text_selection))
            .on_action(cx.listener(Self::on_action_select_all_text))
            .relative()
            .size_full()
            // Hears a press on a popup too, which would hide it from a listener of this element.
            .child(
                canvas(
                    |_, _, _| {},
                    |_, _, window, _| {
                        window.on_mouse_event(|event: &MouseDownEvent, phase, window, cx| {
                            if phase.capture() {
                                crate::key_press::on_mouse_down(window, cx);
                                GlobalState::on_mouse_down(event, cx);
                            }
                        });
                        window.on_mouse_event(|_: &MouseUpEvent, phase, _, cx| {
                            if phase.capture() {
                                GlobalState::on_mouse_up(cx);
                            }
                        });
                    },
                )
                .absolute()
                .size_0(),
            )
            .child(TextSelectionLayer)
            // Before the content, which takes the keys back from it.
            .child(TextSelectionFocus)
            .child(self.view.clone())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .children(self.plugins.iter().map(|plugin| plugin.view.clone())),
            );
        for plugin in &self.plugins {
            (plugin.style)(&mut content, window, cx);
        }
        let mut content = content.refine_style(&self.style).into_any_element();
        for plugin in &self.plugins {
            content = (plugin.decorate)(content, self, window, cx);
        }
        content
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    struct Content;
    impl Render for Content {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    struct Layer;
    impl Render for Layer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }
    impl RootPlugin for Layer {}
    fn layer(_: &mut Window, _: &mut Context<Layer>) -> Layer {
        Layer
    }

    #[gpui::test]
    fn plugin_registration_is_idempotent_and_state_is_per_window(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::init(cx);
            Root::register_plugin(cx, layer);
            Root::register_plugin(cx, layer);
        });
        let mut ids = Vec::new();
        for _ in 0..2 {
            let (root, _) = cx.add_window_view(|window, cx| {
                let content = cx.new(|_| Content);
                Root::new(content, window, cx)
            });
            let id = root.read_with(cx, |root, _| {
                assert_eq!(root.plugins.len(), 1);
                root.plugin::<Layer>().unwrap().entity_id()
            });
            ids.push(id);
        }
        assert_ne!(ids[0], ids[1]);
    }
}
