use std::{cell::Cell, rc::Rc};

use gpui_base::TestSupportExt as _;
use rust_i18n::t;

use crate::{
    ElementExt as _, InteractiveElementExt as _, Selectable, Sizable,
    actions::{Cancel, Confirm, SelectDown, SelectLeft, SelectRight},
    button::{Button, ButtonVariants},
    global_state::GlobalState,
    h_flex,
    menu::{PopupMenu, menu_behavior::MenuBehavior},
};
use gpui::{
    App, AppContext as _, Bounds, ClickEvent, Context, DismissEvent, Entity, FocusHandle,
    Focusable, HighlightStyle, InteractiveElement as _, IntoElement, KeyBinding, KeyDownEvent,
    MouseButton, OwnedMenu, ParentElement, Pixels, Render, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, UnderlineStyle, Window, actions,
    anchored, canvas, deferred, div, prelude::FluentBuilder, px,
};
use gpui_base::behavior::{
    ContextRows, DragToChoose, FillGaps, PointerSlack, Setting, SubmenuCone, TypeAhead,
};

const CONTEXT: &str = "AppMenuBar";

actions!(
    app_menu_bar,
    [
        /// Move keyboard focus to the window's menu bar, on its first menu,
        /// or back to where it was. Bound to F10 on Windows and Linux.
        FocusAppMenuBar,
        /// A tap of Alt alone. It does what [`FocusAppMenuBar`] does unless
        /// the pointer was pressed or scrolled while Alt was down, or the
        /// window lost focus meanwhile (an Alt+click, or Alt+Tab away and
        /// back, is no tap). Bound to `alt` on Windows and Linux.
        AltTap
    ]
);

pub fn init(cx: &mut App) {
    cx.bind_keys(gpui_base::enter_confirms(CONTEXT));
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        // Tab reaches a title as a button, which Enter and Space press by themselves.
        KeyBinding::new(
            "space",
            Confirm { secondary: false },
            Some("AppMenuBar && focused"),
        ),
    ]);
    // macOS keeps its menus in the system menu bar.
    if !cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("f10", FocusAppMenuBar, None),
            KeyBinding::new("alt", AltTap, None),
        ]);
    }
}

/// The application menu bar, for Windows and Linux.
///
/// Use the pointer or the standard Windows keyboard shortcuts. Keyboard support
/// requires the window root mounted by [`sitka_gpui::open_window`].
///
/// - Press F10 or tap Alt to focus the first menu title. Use Left and Right to
///   move between titles.
/// - Press Down, Enter, or Space to open the focused menu. Escape goes back.
/// - Hold Alt or focus the bar to underline the access keys. Press Alt with an
///   underlined letter to open that menu directly.
pub struct AppMenuBar {
    menus: Vec<Entity<AppMenu>>,
    selected_index: Option<usize>,
    action_context: Option<FocusHandle>,
    focus_handle: FocusHandle,
    /// The menu whose title has keyboard focus while no menu is open.
    highlighted_index: Option<usize>,
    /// The byte offset and lowercase letter of each access key in the menu
    /// name.
    mnemonics: Vec<Option<(usize, char)>>,
    /// What the bar's menus say about their behavior.
    behavior: MenuBehavior,
    /// Whether Alt is held, so the access keys are underlined.
    alt_held: bool,
    accessibility_label: Option<SharedString>,
    /// Ends keyboard mode when focus moves out of the bar and its menus.
    _focus_out: Option<Subscription>,
}

/// Assign each name the first letter or digit not taken by an earlier name.
/// Return each access key as `(byte offset, lowercase letter)`.
fn mnemonics<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Option<(usize, char)>> {
    let mut taken = Vec::new();
    names
        .into_iter()
        .map(|name| {
            let found = name
                .char_indices()
                .filter(|(_, ch)| ch.is_alphanumeric())
                .map(|(ix, ch)| (ix, ch.to_lowercase().next().unwrap_or(ch)))
                .find(|(_, ch)| !taken.contains(ch));
            if let Some((_, ch)) = found {
                taken.push(ch);
            }
            found
        })
        .collect()
}

impl AppMenuBar {
    /// Create a new app menu bar.
    pub fn new(cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let mut this = Self {
                selected_index: None,
                action_context: None,
                menus: Vec::new(),
                focus_handle: cx.focus_handle(),
                highlighted_index: None,
                mnemonics: Vec::new(),
                behavior: MenuBehavior::default(),
                alt_held: false,
                accessibility_label: None,
                _focus_out: None,
            };
            this.reload(cx);
            this
        })
    }

    /// Sets the name that screen readers announce for the bar. By default it's "Application", as in
    /// Windows.
    pub fn set_accessibility_label(
        &mut self,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.accessibility_label = Some(label.into());
        cx.notify();
    }

    /// Reload the menus from the app.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let menu_bar = cx.entity();
        let menus: Vec<OwnedMenu> = GlobalState::global(cx)
            .app_menus()
            .iter()
            .cloned()
            .collect();
        self.mnemonics = mnemonics(menus.iter().map(|menu| menu.name.as_ref()));
        self.menus = menus
            .iter()
            .enumerate()
            .map(|(ix, menu)| AppMenu::new(ix, menu, menu_bar.clone(), cx))
            .collect();
        self.selected_index = None;
        self.highlighted_index = None;
        self.action_context = None;
        cx.notify();
    }

    /// Sets how the bar's menus treat a pointer on its way to an open submenu. See
    /// [`PopupMenu::submenu_cone`].
    pub fn set_submenu_cone(
        &mut self,
        submenu_cone: impl Into<Setting<SubmenuCone>>,
        cx: &mut Context<Self>,
    ) {
        self.behavior.submenu_cone = submenu_cone.into();
        cx.notify();
    }

    /// Sets how many items of a menu that scrolls stay in sight on either side of the highlighted
    /// one. See [`PopupMenu::context_rows`].
    pub fn set_context_rows(
        &mut self,
        context_rows: impl Into<Setting<ContextRows>>,
        cx: &mut Context<Self>,
    ) {
        self.behavior.context_rows = context_rows.into();
        cx.notify();
    }

    /// Sets whether the space beside an item of the bar's menus belongs to the item. See
    /// [`PopupMenu::fill_gaps`].
    pub fn set_fill_gaps(
        &mut self,
        fill_gaps: impl Into<Setting<FillGaps>>,
        cx: &mut Context<Self>,
    ) {
        self.behavior.fill_gaps = fill_gaps.into();
        cx.notify();
    }

    /// Sets how far the pointer has to move after a key before it takes the highlight of a menu. See
    /// [`PopupMenu::pointer_slack`].
    pub fn set_pointer_slack(
        &mut self,
        pointer_slack: impl Into<Setting<PointerSlack>>,
        cx: &mut Context<Self>,
    ) {
        self.behavior.pointer_slack = pointer_slack.into();
        cx.notify();
    }

    /// Sets whether letters find an item of the bar's menus by its label. See
    /// [`PopupMenu::type_ahead`].
    pub fn set_type_ahead(
        &mut self,
        type_ahead: impl Into<Setting<TypeAhead>>,
        cx: &mut Context<Self>,
    ) {
        self.behavior.type_ahead = type_ahead.into();
        cx.notify();
    }

    /// Sets whether a press can open a menu of the bar, move to an item, and run it by letting go. See
    /// [`PopupMenu::drag_to_choose`].
    pub fn set_drag_to_choose(
        &mut self,
        drag_to_choose: impl Into<Setting<DragToChoose>>,
        cx: &mut Context<Self>,
    ) {
        self.behavior.drag_to_choose = drag_to_choose.into();
        cx.notify();
    }

    /// Returns whether a menu title has keyboard focus or a menu is open.
    pub fn is_active(&self) -> bool {
        self.selected_index.is_some() || self.highlighted_index.is_some()
    }

    /// The menu whose title has keyboard focus while no menu is open.
    pub fn highlighted_index(&self) -> Option<usize> {
        self.highlighted_index
    }

    /// The menu that is open.
    pub fn open_index(&self) -> Option<usize> {
        self.selected_index
    }

    /// Focus the first menu's title from the keyboard, remembering what had
    /// focus. If the bar already has the keyboard, give focus back instead.
    /// What F10 and a tap of Alt do.
    pub fn toggle_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_active() {
            self.leave(window, cx);
        } else if !self.menus.is_empty() {
            self.action_context = window.focused(cx);
            self.focus_handle.focus(window, cx);
            self.highlighted_index = Some(0);
            cx.notify();
        }
    }

    /// Open the menu whose access key is `key`, as Alt with that letter
    /// does. Returns whether one did.
    pub fn open_menu_with_key(
        &mut self,
        key: char,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = key.to_lowercase().next().unwrap_or(key);
        let Some(ix) = self
            .mnemonics
            .iter()
            .position(|mnemonic| mnemonic.is_some_and(|(_, ch)| ch == key))
        else {
            return false;
        };
        self.highlighted_index = None;
        self.set_selected_index(Some(ix), window, cx);
        true
    }

    /// Underline the access keys while Alt is held.
    pub(crate) fn set_alt_held(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.alt_held != held {
            self.alt_held = held;
            cx.notify();
        }
    }

    /// End keyboard mode when focus leaves both the bar and its open menu.
    /// Leave focus on the control the user chose.
    fn on_focus_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_active() || self.focus_handle.contains_focused(window, cx) {
            return;
        }
        let in_open_menu = self
            .selected_index
            .and_then(|ix| self.menus.get(ix))
            .and_then(|menu| menu.read(cx).popup_menu.clone())
            .is_some_and(|popup| popup.read(cx).focus_handle(cx).contains_focused(window, cx));
        if in_open_menu {
            return;
        }
        self.highlighted_index = None;
        self.set_open_index(None, cx);
        self.action_context = None;
        cx.notify();
    }

    /// Give focus back to what had it and leave keyboard mode.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.highlighted_index = None;
        self.set_selected_index(None, window, cx);
    }

    fn on_open_highlighted(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        gpui_base::spend_key(cx);
        self.open_highlighted(window, cx);
    }

    fn on_move_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.open_highlighted(window, cx);
    }

    fn open_highlighted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.highlighted_index.take() {
            self.set_selected_index(Some(ix), window, cx);
        }
    }

    /// Go from the title at `ix`, which has the focus as a button, to the one
    /// `step` further along.
    fn move_from_title(
        &mut self,
        ix: usize,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.action_context = window.focused(cx);
        self.focus_handle.focus(window, cx);
        let count = self.menus.len() as isize;
        self.highlighted_index = Some((ix as isize + step).rem_euclid(count) as usize);
        cx.notify();
    }

    /// Open the focused title's menu with its access key.
    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if self.highlighted_index.is_none()
            || keystroke.modifiers.modified()
            || keystroke.key.chars().count() != 1
        {
            return;
        }
        if let Some(key) = keystroke.key.chars().next()
            && self.open_menu_with_key(key, window, cx)
        {
            cx.stop_propagation();
        }
    }

    fn on_move_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.highlighted_index {
            self.highlighted_index = Some(ix.checked_sub(1).unwrap_or(self.menus.len() - 1));
            cx.notify();
            return;
        }
        let Some(selected_index) = self.selected_index else {
            return;
        };

        let new_ix = if selected_index == 0 {
            self.menus.len().saturating_sub(1)
        } else {
            selected_index.saturating_sub(1)
        };
        self.set_selected_index(Some(new_ix), window, cx);
    }

    fn on_move_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ix) = self.highlighted_index {
            self.highlighted_index = Some((ix + 1) % self.menus.len());
            cx.notify();
            return;
        }
        let Some(selected_index) = self.selected_index else {
            return;
        };

        let new_ix = if selected_index + 1 >= self.menus.len() {
            0
        } else {
            selected_index + 1
        };
        self.set_selected_index(Some(new_ix), window, cx);
    }

    fn on_cancel(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx);
    }

    fn set_selected_index(
        &mut self,
        ix: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Keep what had focus before the bar took the keyboard, not the bar.
        if self.selected_index.is_none() && ix.is_some() && self.action_context.is_none() {
            self.action_context = window.focused(cx);
        } else if ix.is_none() {
            match self.action_context.take() {
                Some(action_context) => action_context.focus(window, cx),
                // Nothing had focus before the bar took the keyboard, so
                // nothing has it after.
                None if self.focus_handle.contains_focused(window, cx) => window.blur(cx),
                None => {}
            }
        }

        self.set_open_index(ix, cx);
        cx.notify();
    }

    fn set_open_index(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let closed = self.selected_index.filter(|closed| ix != Some(*closed));
        self.selected_index = ix;
        if let Some(closed) = closed.and_then(|closed| self.menus.get(closed)) {
            // The menu may be what asked for the change, so it's being updated
            // here.
            let closed = closed.downgrade();
            cx.defer(move |cx| _ = closed.update(cx, |menu, cx| menu.reset_popup_menu(cx)));
        }
    }

    #[inline]
    fn has_activated_menu(&self) -> bool {
        self.selected_index.is_some()
    }
}

impl Render for AppMenuBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The window's root routes F10, Alt, and Alt with a letter here.
        let this = cx.entity().downgrade();
        crate::root::WindowState::try_update(window, cx, |state, _, _| {
            state.register_app_menu_bar(this)
        });
        if self._focus_out.is_none() {
            self._focus_out = Some(cx.on_focus_out(
                &self.focus_handle.clone(),
                window,
                |this, _, window, cx| this.on_focus_out(window, cx),
            ));
        }
        h_flex()
            .id("app-menu-bar")
            .overflow_x_scroll()
            .lock_scroll_axis()
            .test_support()
            .track_focus(&self.focus_handle)
            .role(Role::MenuBar)
            .aria_label(match &self.accessibility_label {
                Some(label) => label.clone(),
                None => t!("Menu.bar").into(),
            })
            .key_context(gpui_base::container_context(
                CONTEXT,
                self.focus_handle.is_focused(window),
            ))
            .on_action(cx.listener(Self::on_move_left))
            .on_action(cx.listener(Self::on_move_right))
            .on_action(cx.listener(Self::on_move_down))
            .on_action(cx.listener(Self::on_open_highlighted))
            .on_action(cx.listener(Self::on_cancel))
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .gap_x_1()
            .children(self.menus.clone())
    }
}

/// A menu in the menu bar.
pub(super) struct AppMenu {
    menu_bar: Entity<AppMenuBar>,
    ix: usize,
    name: SharedString,
    menu: OwnedMenu,
    popup_menu: Option<Entity<PopupMenu>>,
    /// A handle registered on the menu title but never focused. GPUI looks up
    /// handles in the previous frame. That frame lacks the popup element when
    /// the popup first opens. The title's handle lets it resolve shortcuts in
    /// the menu bar's key contexts even when focus is elsewhere or nothing has
    /// focus.
    trigger_focus: FocusHandle,
    /// Where the title is.
    title_bounds: Rc<Cell<Bounds<Pixels>>>,

    _subscription: Option<Subscription>,
}

impl AppMenu {
    pub(super) fn new(
        ix: usize,
        menu: &OwnedMenu,
        menu_bar: Entity<AppMenuBar>,
        cx: &mut App,
    ) -> Entity<Self> {
        let name = menu.name.clone();
        cx.new(|cx| Self {
            ix,
            menu_bar,
            name,
            menu: menu.clone(),
            popup_menu: None,
            trigger_focus: cx.focus_handle(),
            title_bounds: Rc::default(),
            _subscription: None,
        })
    }

    /// Whether this menu's popup is the one the menu bar currently has open.
    fn is_open(&self, cx: &App) -> bool {
        self.menu_bar.read(cx).selected_index == Some(self.ix)
    }

    fn build_popup_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let bar = self.menu_bar.read(cx);
        let (action_context, behavior) = (bar.action_context.clone(), bar.behavior);
        let popup_menu = match self.popup_menu.as_ref() {
            None => {
                let items = self.menu.items.clone();
                let popup_menu = PopupMenu::build(window, cx, |menu, window, cx| {
                    menu.with_menu_items(items, window, cx)
                });
                let trigger_focus = self.trigger_focus.clone();
                popup_menu.update(cx, |menu, cx| {
                    menu.accessibility_label = Some(self.name.clone());
                    menu.set_action_context(action_context.clone(), cx);
                    menu.set_trigger_focus(Some(trigger_focus), cx);
                });
                self._subscription =
                    Some(cx.subscribe_in(&popup_menu, window, Self::handle_dismiss));
                self.popup_menu = Some(popup_menu.clone());

                popup_menu
            }
            Some(menu) => {
                menu.update(cx, |menu, cx| {
                    menu.set_action_context(action_context.clone(), cx);
                });
                menu.clone()
            }
        };

        popup_menu.update(cx, |menu, _| {
            menu.behavior = behavior;
            menu.trigger_bounds = self.title_bounds.clone();
        });

        let focus_handle = popup_menu.read(cx).focus_handle(cx);
        if !focus_handle.contains_focused(window, cx) {
            focus_handle.focus(window, cx);
        }

        popup_menu
    }

    /// Forgets which item was highlighted once the menu has closed.
    fn reset_popup_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(popup_menu) = &self.popup_menu {
            popup_menu.update(cx, |menu, cx| menu.reset(cx));
        }
    }

    fn handle_dismiss(
        &mut self,
        _: &Entity<PopupMenu>,
        _: &DismissEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._subscription.take();
        self.popup_menu.take();
        self.menu_bar.update(cx, |state, cx| {
            state.on_cancel(&Cancel, window, cx);
        });
    }

    fn handle_trigger_click(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, ClickEvent::Mouse(_)) {
            return;
        }

        self.toggle(window, cx);
    }

    /// Down opens the menu of a title that Tab reached, and Left and Right go to
    /// the titles beside it.
    fn on_title_key(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu_bar.read(cx).is_active() {
            cx.propagate();
        } else if step == 0 {
            self.toggle(window, cx);
        } else {
            let ix = self.ix;
            self.menu_bar
                .update(cx, |bar, cx| bar.move_from_title(ix, step, window, cx));
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.is_open(cx);
        _ = self.menu_bar.update(cx, |state, cx| {
            let new_ix = if is_open { None } else { Some(self.ix) };
            state.set_selected_index(new_ix, window, cx);
        });
    }

    fn handle_hover(&mut self, hovered: &bool, window: &mut Window, cx: &mut Context<Self>) {
        if !*hovered {
            return;
        }

        let has_activated_menu = self.menu_bar.read(cx).has_activated_menu();
        if !has_activated_menu {
            return;
        }

        _ = self.menu_bar.update(cx, |state, cx| {
            state.set_selected_index(Some(self.ix), window, cx);
        });
    }
}

impl Render for AppMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_open = self.is_open(cx);
        let bar = self.menu_bar.read(cx);
        let is_highlighted = bar.highlighted_index == Some(self.ix);
        let is_announced = is_highlighted && bar.focus_handle.is_focused(window);
        let show_mnemonic = bar.alt_held || bar.is_active();
        let mnemonic = bar.mnemonics.get(self.ix).copied().flatten();

        let trigger_focus = self.trigger_focus.clone();
        let title_bounds = self.title_bounds.clone();
        div()
            .id(self.ix)
            .relative()
            .on_prepaint(move |bounds, _, _| title_bounds.set(bounds))
            .on_action(
                cx.listener(|this, _: &SelectDown, window, cx| this.on_title_key(0, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectLeft, window, cx| this.on_title_key(-1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &SelectRight, window, cx| this.on_title_key(1, window, cx)),
            )
            // Registers the handle on this path without making the title
            // focusable.
            .child(
                canvas(
                    move |_, window, cx| window.set_focus_handle(&trigger_focus, cx),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            )
            .child(
                Button::new("menu")
                    .role(Role::MenuItem)
                    .small()
                    .py_0p5()
                    .compact()
                    .ghost()
                    .map(|this| match mnemonic.filter(|_| show_mnemonic) {
                        Some((offset, _)) => {
                            let end = offset
                                + self.name[offset..].chars().next().map_or(1, char::len_utf8);
                            this.accessibility_label(self.name.clone()).child(
                                StyledText::new(self.name.clone()).with_highlights([(
                                    offset..end,
                                    HighlightStyle {
                                        underline: Some(UnderlineStyle {
                                            thickness: px(1.),
                                            ..Default::default()
                                        }),
                                        ..Default::default()
                                    },
                                )]),
                            )
                        }
                        None => this.label(self.name.clone()),
                    })
                    .selected(is_highlighted)
                    // The bar has the focus while the arrow keys go through its titles.
                    .active_descendant(is_announced)
                    .open(is_open)
                    .on_mouse_down(
                        MouseButton::Left,
                        window.listener_for(&cx.entity(), move |this, _, window, cx| {
                            // Stop propagation to avoid dragging the window.
                            window.prevent_default();
                            cx.stop_propagation();
                            this.toggle(window, cx);
                        }),
                    )
                    .on_click(cx.listener(Self::handle_trigger_click)),
            )
            .on_hover(cx.listener(Self::handle_hover))
            .when(is_open, |this| {
                this.child(deferred(
                    anchored()
                        .anchor(gpui::Anchor::TopLeft)
                        .snap_to_window_with_margin(px(8.))
                        .child(
                            div()
                                .size_full()
                                .occlude()
                                .top_1()
                                .child(self.build_popup_menu(window, cx)),
                        ),
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gpui::TestAppContext;

    gpui::actions!(app_menu_bar_tests, [SaveDoc]);

    /// A document under a menu bar, inside the key context its shortcuts are
    /// bound in, the way an application lays out its window.
    struct DocRoot {
        menu_bar: Entity<AppMenuBar>,
        doc: FocusHandle,
    }

    impl Render for DocRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .key_context("Doc")
                .on_action(|_: &SaveDoc, _, _| {})
                .size_full()
                .child(div().h(px(30.)).child(self.menu_bar.clone()))
                .child(div().id("doc").track_focus(&self.doc).size_full())
        }
    }

    /// Checks that the menu opens at its final width with shortcuts beside the
    /// items on the first frame, whether or not the document has focus.
    #[gpui::test]
    fn a_menu_opens_with_its_shortcuts(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::init(cx);
            cx.bind_keys([KeyBinding::new("ctrl-alt-shift-s", SaveDoc, Some("Doc"))]);
            GlobalState::global_mut(cx).set_app_menus(vec![
                gpui::Menu::new("File")
                    .items([gpui::MenuItem::action("Save a Copy", SaveDoc)])
                    .owned(),
            ]);
        });
        for focused in [true, false] {
            let (root, cx) = cx.add_window_view(|window, cx| {
                let doc = cx.focus_handle();
                if focused {
                    doc.focus(window, cx);
                }
                DocRoot {
                    menu_bar: AppMenuBar::new(cx),
                    doc,
                }
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let menu_bar = root.read_with(cx, |root, _| root.menu_bar.clone());
            let popup = move |cx: &App| {
                menu_bar.read(cx).menus[0]
                    .read(cx)
                    .popup_menu
                    .clone()
                    .expect("the menu is open")
            };

            cx.simulate_mouse_down(
                gpui::point(px(10.), px(10.)),
                MouseButton::Left,
                Default::default(),
            );
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert!(cx.debug_bounds("kbd:ctrl-alt-shift-s").is_some());
            let (first, settled) = cx.update(|_, cx| popup(cx).read(cx).first_and_last_bounds());
            assert_eq!(
                first.size.width, settled.size.width,
                "focused: {focused}, the menu must open at its width"
            );
        }
    }

    struct TestRoot {
        menu_bar: Entity<AppMenuBar>,
        first_focus: FocusHandle,
        second_focus: FocusHandle,
    }

    impl Render for TestRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .child(div().id("first").track_focus(&self.first_focus))
                .child(div().id("second").track_focus(&self.second_focus))
                .child(self.menu_bar.clone())
        }
    }

    /// A window with File and Edit menus, with the document focused or
    /// nothing focused, and the window active.
    #[cfg(not(target_os = "macos"))]
    fn open_with_menus(
        focused: bool,
        cx: &mut TestAppContext,
    ) -> (Entity<AppMenuBar>, &mut gpui::VisualTestContext) {
        cx.update(|cx| {
            crate::init(cx);
            GlobalState::global_mut(cx).set_app_menus(vec![
                gpui::Menu::new("File")
                    .items([gpui::MenuItem::action("Save a Copy", SaveDoc)])
                    .owned(),
                gpui::Menu::new("Edit")
                    .items([gpui::MenuItem::action("Undo", SaveDoc)])
                    .owned(),
            ]);
        });
        let menu_bar = cx.update(AppMenuBar::new);
        let (_, cx) = cx.add_window_view({
            let menu_bar = menu_bar.clone();
            move |window, cx| {
                let doc = cx.focus_handle();
                if focused {
                    doc.focus(window, cx);
                }
                let view = cx.new(|_| DocRoot { menu_bar, doc });
                crate::Root::new(view, window, cx)
            }
        });
        cx.update(|window, cx| {
            window.activate_window();
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.is_window_active()));
        assert_eq!(
            cx.update(|window, cx| window.focused(cx).is_some()),
            focused
        );
        (menu_bar, cx)
    }

    /// Reports to the window that these modifiers are down.
    #[cfg(not(target_os = "macos"))]
    fn hold_modifiers(cx: &mut gpui::VisualTestContext, modifiers: gpui::Modifiers) {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::ModifiersChanged(gpui::ModifiersChangedEvent {
                    modifiers,
                    capslock: gpui::Capslock { on: false },
                }),
                cx,
            );
        });
    }

    /// With nothing focused, GPUI sends modifier changes to no element of
    /// the window. Alt held still underlines the access keys at once, with no
    /// time passing, and letting go of it hides them again.
    #[cfg(not(target_os = "macos"))]
    #[gpui::test]
    fn alt_underlines_the_access_keys_with_nothing_focused(cx: &mut TestAppContext) {
        let (menu_bar, cx) = open_with_menus(false, cx);
        let alt_held =
            |cx: &mut gpui::VisualTestContext| menu_bar.read_with(cx, |bar, _| bar.alt_held);
        assert!(!alt_held(cx));

        hold_modifiers(cx, gpui::Modifiers::alt());
        assert!(alt_held(cx), "Alt went down");

        hold_modifiers(cx, gpui::Modifiers::default());
        assert!(!alt_held(cx), "Alt was let go");

        // Alt held with Shift is no Alt press.
        hold_modifiers(
            cx,
            gpui::Modifiers {
                alt: true,
                shift: true,
                ..Default::default()
            },
        );
        assert!(!alt_held(cx));
        hold_modifiers(cx, gpui::Modifiers::default());

        // It goes on after the bar was used with the keyboard.
        cx.simulate_keystrokes("f10 escape");
        assert!(!alt_held(cx), "the bar closed");
        hold_modifiers(cx, gpui::Modifiers::alt());
        assert!(alt_held(cx), "Alt went down again");
        hold_modifiers(cx, gpui::Modifiers::default());
        assert!(!alt_held(cx));
    }

    /// The access keys stay hidden while the window isn't the active one.
    #[cfg(not(target_os = "macos"))]
    #[gpui::test]
    fn alt_in_an_inactive_window_underlines_nothing(cx: &mut TestAppContext) {
        let (menu_bar, cx) = open_with_menus(false, cx);
        cx.deactivate_window();
        hold_modifiers(cx, gpui::Modifiers::alt());
        assert!(!menu_bar.read_with(cx, |bar, _| bar.alt_held));
    }

    /// With something focused the window's surface hears Alt itself, at once.
    #[cfg(not(target_os = "macos"))]
    #[gpui::test]
    fn alt_underlines_the_access_keys_at_once_with_a_focus(cx: &mut TestAppContext) {
        let (menu_bar, cx) = open_with_menus(true, cx);
        hold_modifiers(cx, gpui::Modifiers::alt());
        assert!(menu_bar.read_with(cx, |bar, _| bar.alt_held));
        hold_modifiers(cx, gpui::Modifiers::default());
        assert!(!menu_bar.read_with(cx, |bar, _| bar.alt_held));
    }

    #[test]
    fn access_keys_take_each_names_first_free_letter() {
        assert_eq!(
            mnemonics(["File", "Edit", "Format", "Fx", "Ünicode", "123", "--"]),
            vec![
                Some((0, 'f')),
                Some((0, 'e')),
                Some((1, 'o')),
                Some((1, 'x')),
                Some((0, 'ü')),
                Some((0, '1')),
                None
            ]
        );
    }

    #[gpui::test]
    fn preserves_action_context_while_switching_menus(cx: &mut TestAppContext) {
        let (root, cx) = cx.add_window_view(|window, cx| {
            let first_focus = cx.focus_handle();
            let second_focus = cx.focus_handle();
            first_focus.focus(window, cx);

            TestRoot {
                menu_bar: cx.new(|cx| AppMenuBar {
                    menus: Vec::new(),
                    selected_index: None,
                    action_context: None,
                    focus_handle: cx.focus_handle(),
                    highlighted_index: None,
                    mnemonics: Vec::new(),
                    behavior: MenuBehavior::default(),
                    alt_held: false,
                    accessibility_label: None,
                    _focus_out: None,
                }),
                first_focus,
                second_focus,
            }
        });

        let (menu_bar, first_focus, second_focus) = root.read_with(cx, |root, _| {
            (
                root.menu_bar.clone(),
                root.first_focus.clone(),
                root.second_focus.clone(),
            )
        });

        menu_bar.update_in(cx, |menu_bar, window, cx| {
            menu_bar.set_selected_index(Some(0), window, cx);
            assert_eq!(menu_bar.action_context.as_ref(), Some(&first_focus));

            second_focus.focus(window, cx);
            menu_bar.set_selected_index(Some(1), window, cx);
            assert_eq!(menu_bar.action_context.as_ref(), Some(&first_focus));

            menu_bar.set_selected_index(None, window, cx);
            assert!(menu_bar.action_context.is_none());
            assert_eq!(window.focused(cx).as_ref(), Some(&first_focus));

            second_focus.focus(window, cx);
            menu_bar.set_selected_index(Some(0), window, cx);
            assert_eq!(menu_bar.action_context.as_ref(), Some(&second_focus));
        });
    }
}
