use rust_i18n::t;

use crate::ThemeStyled as _;
use crate::actions::{Cancel, Confirm, SelectDown, SelectFirst, SelectLast, SelectUp};
use crate::actions::{SelectLeft, SelectRight};
use crate::menu::menu_behavior::MenuBehavior;
use crate::menu::menu_highlight::{self, Layout, MenuHighlight, Rect, Row};
use crate::menu::menu_item::MenuItemElement;
use crate::scroll::{ScrollableElement, Scrollbar};
use crate::sizing::POPUP_ITEM_INSET;
use crate::{ActiveTheme, Icon, IconName, Sizable as _, h_flex, nested_radius, v_flex};
use crate::{Side, Size, kbd::Kbd};
use gpui::{
    Action, Anchor, AnyElement, App, AppContext, Bounds, Context, DismissEvent, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, Keystroke,
    ParentElement, Pixels, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, WeakEntity, Window, deferred, div, prelude::FluentBuilder, px, rems,
};
use gpui::{
    ClickEvent, Hitbox, HitboxBehavior, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, OwnedMenuItem, Point, Subscription, Task, TouchDragEvent,
    TouchPhase, canvas,
};
use gpui_base::behavior::{
    ContextRows, DragToChoose, FillGaps, ListPress, Over, PointerRest, PointerSlack, Release,
    RowSpan, RowsView, Setting, SubmenuCone, TypeAhead, TypedText, typed_letter,
};
use gpui_base::{Align, GlobalState, Placement, Positioner, TestSupportExt as _};
use web_time::Instant;

use std::{cell::Cell, rc::Rc};

const CONTEXT: &str = "PopupMenu";

/// The space between a menu and its submenu.
const SUBMENU_GAP: Pixels = px(4.);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("enter", Confirm { secondary: false }, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
        KeyBinding::new("pageup", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("pagedown", SelectLast, Some(CONTEXT)),
    ]);
}

/// An menu item in a popup menu.
pub enum PopupMenuItem {
    /// A menu separator item.
    Separator,
    /// A non-interactive label item.
    Label(SharedString),
    /// A standard menu item.
    Item {
        icon: Option<Icon>,
        label: SharedString,
        disabled: bool,
        /// `None` for an item that isn't one of a choice.
        checked: Option<bool>,
        is_link: bool,
        action: Option<Box<dyn Action>>,
        // For link item
        handler: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    },
    /// A menu item with custom element render.
    ElementItem {
        icon: Option<Icon>,
        disabled: bool,
        /// `None` for an item that isn't one of a choice.
        checked: Option<bool>,
        action: Option<Box<dyn Action>>,
        render: Box<dyn Fn(&mut Window, &mut App) -> AnyElement + 'static>,
        handler: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    },
    /// A submenu item that opens another popup menu.
    Submenu {
        icon: Option<Icon>,
        label: SharedString,
        disabled: bool,
        menu: Entity<PopupMenu>,
    },
}

impl FluentBuilder for PopupMenuItem {}
impl PopupMenuItem {
    /// Create a new menu item with the given label.
    #[inline]
    pub fn new(label: impl Into<SharedString>) -> Self {
        PopupMenuItem::Item {
            icon: None,
            label: label.into(),
            disabled: false,
            checked: None,
            action: None,
            is_link: false,
            handler: None,
        }
    }

    /// Create a new menu item with custom element render.
    #[inline]
    pub fn element<F, E>(builder: F) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        PopupMenuItem::ElementItem {
            icon: None,
            disabled: false,
            checked: None,
            action: None,
            render: Box::new(move |window, cx| builder(window, cx).into_any_element()),
            handler: None,
        }
    }

    /// Create a new submenu item that opens another popup menu.
    #[inline]
    pub fn submenu(label: impl Into<SharedString>, menu: Entity<PopupMenu>) -> Self {
        PopupMenuItem::Submenu {
            icon: None,
            label: label.into(),
            disabled: false,
            menu,
        }
    }

    /// Create a separator menu item.
    #[inline]
    pub fn separator() -> Self {
        PopupMenuItem::Separator
    }

    /// Creates a label menu item.
    #[inline]
    pub fn label(label: impl Into<SharedString>) -> Self {
        PopupMenuItem::Label(label.into())
    }

    /// Set the icon for the menu item.
    ///
    /// Only works for [`PopupMenuItem::Item`], [`PopupMenuItem::ElementItem`], and [`PopupMenuItem::Submenu`].
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        match &mut self {
            PopupMenuItem::Item { icon: i, .. } => {
                *i = Some(icon.into());
            }
            PopupMenuItem::ElementItem { icon: i, .. } => {
                *i = Some(icon.into());
            }
            PopupMenuItem::Submenu { icon: i, .. } => {
                *i = Some(icon.into());
            }
            _ => {}
        }
        self
    }

    /// Set the action for the menu item.
    ///
    /// Only works for [`PopupMenuItem::Item`] and [`PopupMenuItem::ElementItem`].
    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        match &mut self {
            PopupMenuItem::Item { action: a, .. } => {
                *a = Some(action);
            }
            PopupMenuItem::ElementItem { action: a, .. } => {
                *a = Some(action);
            }
            _ => {}
        }
        self
    }

    /// Set the disabled state for the menu item.
    ///
    /// Only works for [`PopupMenuItem::Item`], [`PopupMenuItem::ElementItem`], and [`PopupMenuItem::Submenu`].
    pub fn disabled(mut self, disabled: bool) -> Self {
        match &mut self {
            PopupMenuItem::Item { disabled: d, .. } => {
                *d = disabled;
            }
            PopupMenuItem::ElementItem { disabled: d, .. } => {
                *d = disabled;
            }
            PopupMenuItem::Submenu { disabled: d, .. } => {
                *d = disabled;
            }
            _ => {}
        }
        self
    }

    /// Set checked state for the menu item.
    ///
    /// If `check_side` is [`Side::Left`], a checkmark replaces the icon. Screen readers announce an item
    /// with `false` as unchecked. Leave this out for one that can't be checked.
    pub fn checked(mut self, checked: bool) -> Self {
        match &mut self {
            PopupMenuItem::Item { checked: c, .. } => {
                *c = Some(checked);
            }
            PopupMenuItem::ElementItem { checked: c, .. } => {
                *c = Some(checked);
            }
            _ => {}
        }
        self
    }

    /// Add a click handler for the menu item.
    ///
    /// Only works for [`PopupMenuItem::Item`] and [`PopupMenuItem::ElementItem`].
    pub fn on_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        match &mut self {
            PopupMenuItem::Item { handler: h, .. } => {
                *h = Some(Rc::new(handler));
            }
            PopupMenuItem::ElementItem { handler: h, .. } => {
                *h = Some(Rc::new(handler));
            }
            _ => {}
        }
        self
    }

    /// Create a link menu item.
    #[inline]
    pub fn link(label: impl Into<SharedString>, href: impl Into<String>) -> Self {
        let href = href.into();
        PopupMenuItem::Item {
            icon: None,
            label: label.into(),
            disabled: false,
            checked: None,
            action: None,
            is_link: true,
            handler: Some(Rc::new(move |_, _, cx| cx.open_url(&href))),
        }
    }

    #[inline]
    fn is_clickable(&self) -> bool {
        !matches!(self, PopupMenuItem::Separator)
            && matches!(
                self,
                PopupMenuItem::Item {
                    disabled: false,
                    ..
                } | PopupMenuItem::ElementItem {
                    disabled: false,
                    ..
                } | PopupMenuItem::Submenu {
                    disabled: false,
                    ..
                }
            )
    }

    /// Whether a click runs the item. A submenu opens under the pointer.
    fn is_runnable(&self) -> bool {
        self.is_clickable() && !matches!(self, PopupMenuItem::Submenu { .. })
    }

    /// Whether it's one of those that are counted, and not a label or a separator.
    fn is_counted(&self) -> bool {
        !matches!(self, PopupMenuItem::Separator | PopupMenuItem::Label(_))
    }

    #[inline]
    fn is_separator(&self) -> bool {
        matches!(self, PopupMenuItem::Separator)
    }

    fn has_left_icon(&self, check_side: Side) -> bool {
        match self {
            PopupMenuItem::Item { icon, checked, .. } => {
                icon.is_some() || (check_side.is_left() && *checked == Some(true))
            }
            PopupMenuItem::ElementItem { icon, checked, .. } => {
                icon.is_some() || (check_side.is_left() && *checked == Some(true))
            }
            PopupMenuItem::Submenu { icon, .. } => icon.is_some(),
            _ => false,
        }
    }

    fn checked_state(&self) -> Option<bool> {
        match self {
            PopupMenuItem::Item { checked, .. } | PopupMenuItem::ElementItem { checked, .. } => {
                *checked
            }
            _ => None,
        }
    }

    fn is_checked(&self) -> bool {
        self.checked_state() == Some(true)
    }

    fn a11y_label(&self) -> Option<SharedString> {
        match self {
            PopupMenuItem::Item { label, .. }
            | PopupMenuItem::Label(label)
            | PopupMenuItem::Submenu { label, .. } => Some(label.clone()),
            PopupMenuItem::Separator | PopupMenuItem::ElementItem { .. } => None,
        }
    }
}

pub struct PopupMenu {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) accessibility_label: Option<SharedString>,
    pub(crate) menu_items: Vec<PopupMenuItem>,
    /// Focus handle of the entity that handles actions.
    pub(crate) action_context: Option<FocusHandle>,
    /// Restore this focus on dismissal. Unlike `action_context`, this handle
    /// doesn't redirect actions. They still bubble from the menu's focus path
    /// through the trigger's ancestors.
    pub(crate) previous_focus_handle: Option<FocusHandle>,
    /// A focus handle on the trigger's dispatch path, so shortcut hints can
    /// resolve against the key contexts the menu's actions bubble through on
    /// the very frame the menu opens. GPUI looks a handle up in the previously
    /// rendered frame, and the trigger was in it when the menu was not yet.
    pub(crate) trigger_focus_handle: Option<FocusHandle>,
    pub(super) dropdown_anchor: Option<Anchor>,
    /// What this menu says about its behavior.
    pub(super) behavior: MenuBehavior,
    /// What the menus this one was opened from say.
    inherited_behavior: MenuBehavior,
    /// Which item is highlighted. An open submenu belongs to the highlighted
    /// item.
    highlight: MenuHighlight,
    /// Whether the pointer may take the highlight. `None` until the menu is
    /// drawn, because it depends on where the pointer lay then.
    pointer: Option<PointerRest>,
    /// The press that opened this menu, or that began in it or in a menu around
    /// it, and the button.
    press: Option<(ListPress, MouseButton)>,
    /// Where the menu's trigger is, if it has one.
    pub(super) trigger_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The items as they were last laid out.
    rows: Vec<Row>,
    /// The time `highlight` counts from.
    created_at: Instant,
    /// The timer for a pointer that stops, and the time it's set for.
    wake: Option<(f64, Task<()>)>,
    /// The highlighted item's submenu was closed with the keyboard, and the
    /// item still has the highlight.
    submenu_closed: bool,
    /// The letters typed to find an item.
    typed: TypedText,
    /// Hears of keys while the menu is alive. See [`Self::follow_keys`].
    _keys: Option<Subscription>,
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
    max_height: Option<Pixels>,
    bounds: Bounds<Pixels>,
    /// The bounds of the first frame that drew the menu.
    #[cfg(test)]
    first_bounds: Option<Bounds<Pixels>>,
    size: Size,
    check_side: Side,

    /// The parent menu of this menu, if this is a submenu
    parent_menu: Option<WeakEntity<Self>>,
    scrollable: bool,
    external_link_icon: bool,
    scroll_handle: ScrollHandle,

    /// The paint priority of this menu layer. Priority starts at 1 for the
    /// top-level menu and increases with each submenu, so deeper menus appear
    /// on top. If nested `anchored` popovers share a paint order, background
    /// content like the underlying list can show through.
    ///
    /// The top-level menu relies on its container (e.g. `Popover`,
    /// `ContextMenu`) to `deferred`-draw it, and each submenu is deferred once
    /// in `render_item` with `priority + 1`. Keeping a single deferred layer
    /// per level matters because GPUI caps nested deferred depth (see
    /// `prepaint_deferred_draws`).
    ///
    /// Deferring also lets submenus open from a `scrollable` menu. GPUI paints
    /// them at window level without an inherited content mask. The anchor
    /// includes the scroll offset but the items container's `overflow_y_scroll`
    /// does not clip the submenu.
    priority: usize,

    _subscriptions: Vec<Subscription>,
}

impl PopupMenu {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            accessibility_label: None,
            action_context: None,
            previous_focus_handle: None,
            trigger_focus_handle: None,
            dropdown_anchor: None,
            parent_menu: None,
            menu_items: Vec::new(),
            behavior: MenuBehavior::default(),
            inherited_behavior: MenuBehavior::default(),
            highlight: MenuHighlight::default(),
            pointer: None,
            press: None,
            trigger_bounds: Rc::default(),
            rows: Vec::new(),
            created_at: cx.background_executor().now(),
            wake: None,
            submenu_closed: false,
            typed: TypedText::default(),
            _keys: None,
            min_width: None,
            max_width: None,
            max_height: None,
            check_side: Side::Left,
            bounds: Bounds::default(),
            #[cfg(test)]
            first_bounds: None,
            scrollable: false,
            scroll_handle: ScrollHandle::default(),
            external_link_icon: true,
            size: Size::default(),
            priority: gpui_base::POPUP_PRIORITY,
            _subscriptions: vec![],
        }
    }

    pub fn build(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(Self, &mut Window, &mut Context<PopupMenu>) -> Self,
    ) -> Entity<Self> {
        cx.new(|cx| f(Self::new(cx), window, cx))
    }

    /// Sets the name a screen reader announces when the menu opens. The menu of a [`Button`], of a
    /// title in a menu bar, or of another menu's item takes the name of that by default. A context menu is
    /// named "Context".
    ///
    /// [`Button`]: crate::button::Button
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Set the focus handle of Entity to handle actions.
    ///
    /// When the menu is dismissed or before an action is triggered, the focus will be returned to this handle.
    ///
    /// Then the action will be dispatched to this handle.
    pub fn action_context(mut self, handle: FocusHandle) -> Self {
        self.action_context = Some(handle);
        self
    }

    pub(crate) fn set_action_context(
        &mut self,
        action_context: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.action_context = action_context.clone();

        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item {
                menu.update(cx, |menu, cx| {
                    menu.set_action_context(action_context.clone(), cx);
                });
            }
        }
    }

    /// Set the focus to restore when the menu is dismissed, without changing
    /// where actions are dispatched.
    pub(crate) fn set_previous_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.previous_focus_handle = handle.clone();

        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item {
                menu.update(cx, |menu, cx| {
                    menu.set_previous_focus(handle.clone(), cx);
                });
            }
        }
    }

    /// Set the focus handle on the trigger's dispatch path that shortcut hints
    /// resolve against, without changing focus or where actions are dispatched.
    pub(crate) fn set_trigger_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_focus_handle = handle.clone();

        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item {
                menu.update(cx, |menu, cx| {
                    menu.set_trigger_focus(handle.clone(), cx);
                });
            }
        }
    }

    /// Set min width of the popup menu, default is 120px
    pub fn min_w(mut self, width: impl Into<Pixels>) -> Self {
        self.min_width = Some(width.into());
        self
    }

    /// Set max width of the popup menu, default is 500px
    pub fn max_w(mut self, width: impl Into<Pixels>) -> Self {
        self.max_width = Some(width.into());
        self
    }

    /// Set max height of the popup menu, default is half of the window height
    pub fn max_h(mut self, height: impl Into<Pixels>) -> Self {
        self.max_height = Some(height.into());
        self
    }

    /// Set the menu to be scrollable to show vertical scrollbar.
    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    /// Set the side to show check icon, default is `Side::Left`.
    pub fn check_side(mut self, side: Side) -> Self {
        self.check_side = side;
        self
    }

    /// Set the menu to show external link icon, default is true.
    pub fn external_link_icon(mut self, visible: bool) -> Self {
        self.external_link_icon = visible;
        self
    }

    /// Sets how the menu treats a pointer on its way to an open submenu. By default the submenu stays
    /// open while the pointer heads for it.
    ///
    /// Submenus do the same unless they have a setting of their own.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn submenu_cone(mut self, submenu_cone: impl Into<Setting<SubmenuCone>>) -> Self {
        self.behavior.submenu_cone = submenu_cone.into();
        self
    }

    /// Sets how many items stay in sight on either side of the highlighted one when a key moves the
    /// highlight in a menu that scrolls. The default is 2.
    ///
    /// Submenus do the same unless they have a setting of their own.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn context_rows(mut self, context_rows: impl Into<Setting<ContextRows>>) -> Self {
        self.behavior.context_rows = context_rows.into();
        self
    }

    /// Sets whether the space between two items and the padding around them belong to the nearest
    /// item. By default they do, so the highlight never goes out inside the menu.
    ///
    /// Submenus do the same unless they have a setting of their own.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn fill_gaps(mut self, fill_gaps: impl Into<Setting<FillGaps>>) -> Self {
        self.behavior.fill_gaps = fill_gaps.into();
        self
    }

    /// Sets how far the pointer has to move after a key, or after the menu opened under it, before it
    /// takes the highlight. The default is 4 px.
    ///
    /// Submenus do the same unless they have a setting of their own.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn pointer_slack(mut self, pointer_slack: impl Into<Setting<PointerSlack>>) -> Self {
        self.behavior.pointer_slack = pointer_slack.into();
        self
    }

    /// Sets whether letters find an item by its label, and how long after a letter the next one adds to
    /// it. The default is 1,000 ms. Turn it off if the application uses single letters while the menu
    /// is open.
    ///
    /// Submenus do the same unless they have a setting of their own.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn type_ahead(mut self, type_ahead: impl Into<Setting<TypeAhead>>) -> Self {
        self.behavior.type_ahead = type_ahead.into();
        self
    }

    /// Sets whether a press can open the menu, move to an item, and run it by letting go. By default it
    /// can.
    ///
    /// Submenus do the same unless they have a setting of their own.
    /// [`Behavior`](gpui_base::behavior::Behavior) has the default for the whole application.
    pub fn drag_to_choose(mut self, drag_to_choose: impl Into<Setting<DragToChoose>>) -> Self {
        self.behavior.drag_to_choose = drag_to_choose.into();
        self
    }

    /// Add Menu Item
    pub fn menu(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
        self.menu_with_disabled(label, action, false)
    }

    /// Add Menu Item with enable state
    pub fn menu_with_enable(
        mut self,
        label: impl Into<SharedString>,
        action: Box<dyn Action>,
        enable: bool,
    ) -> Self {
        self.add_menu_item(label, None, action, !enable, None);
        self
    }

    /// Add Menu Item with disabled state
    pub fn menu_with_disabled(
        mut self,
        label: impl Into<SharedString>,
        action: Box<dyn Action>,
        disabled: bool,
    ) -> Self {
        self.add_menu_item(label, None, action, disabled, None);
        self
    }

    /// Add label
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.menu_items.push(PopupMenuItem::label(label.into()));
        self
    }

    /// Add Menu to open link
    pub fn link(self, label: impl Into<SharedString>, href: impl Into<String>) -> Self {
        self.link_with_disabled(label, href, false)
    }

    /// Add Menu to open link with disabled state
    pub fn link_with_disabled(
        mut self,
        label: impl Into<SharedString>,
        href: impl Into<String>,
        disabled: bool,
    ) -> Self {
        let href = href.into();
        self.menu_items
            .push(PopupMenuItem::link(label, href).disabled(disabled));
        self
    }

    /// Add Menu to open link
    pub fn link_with_icon(
        self,
        label: impl Into<SharedString>,
        icon: impl Into<Icon>,
        href: impl Into<String>,
    ) -> Self {
        self.link_with_icon_and_disabled(label, icon, href, false)
    }

    /// Add Menu to open link with icon and disabled state
    fn link_with_icon_and_disabled(
        mut self,
        label: impl Into<SharedString>,
        icon: impl Into<Icon>,
        href: impl Into<String>,
        disabled: bool,
    ) -> Self {
        let href = href.into();
        self.menu_items.push(
            PopupMenuItem::link(label, href)
                .icon(icon)
                .disabled(disabled),
        );
        self
    }

    /// Add Menu Item with Icon.
    pub fn menu_with_icon(
        self,
        label: impl Into<SharedString>,
        icon: impl Into<Icon>,
        action: Box<dyn Action>,
    ) -> Self {
        self.menu_with_icon_and_disabled(label, icon, action, false)
    }

    /// Add Menu Item with Icon and disabled state
    pub fn menu_with_icon_and_disabled(
        mut self,
        label: impl Into<SharedString>,
        icon: impl Into<Icon>,
        action: Box<dyn Action>,
        disabled: bool,
    ) -> Self {
        self.add_menu_item(label, Some(icon.into()), action, disabled, None);
        self
    }

    /// Add Menu Item with check icon
    pub fn menu_with_check(
        self,
        label: impl Into<SharedString>,
        checked: bool,
        action: Box<dyn Action>,
    ) -> Self {
        self.menu_with_check_and_disabled(label, checked, action, false)
    }

    /// Add Menu Item with check icon and disabled state
    pub fn menu_with_check_and_disabled(
        mut self,
        label: impl Into<SharedString>,
        checked: bool,
        action: Box<dyn Action>,
        disabled: bool,
    ) -> Self {
        self.add_menu_item(label, None, action, disabled, Some(checked));
        self
    }

    /// Add Menu Item with custom element render.
    pub fn menu_element<F, E>(self, action: Box<dyn Action>, builder: F) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.menu_element_with_check_and_disabled(None, action, false, builder)
    }

    /// Add Menu Item with custom element render with disabled state.
    pub fn menu_element_with_disabled<F, E>(
        self,
        action: Box<dyn Action>,
        disabled: bool,
        builder: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.menu_element_with_check_and_disabled(None, action, disabled, builder)
    }

    /// Add Menu Item with custom element render with icon.
    pub fn menu_element_with_icon<F, E>(
        self,
        icon: impl Into<Icon>,
        action: Box<dyn Action>,
        builder: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.menu_element_with_icon_and_disabled(icon, action, false, builder)
    }

    /// Add Menu Item with custom element render with check state
    pub fn menu_element_with_check<F, E>(
        self,
        checked: bool,
        action: Box<dyn Action>,
        builder: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.menu_element_with_check_and_disabled(Some(checked), action, false, builder)
    }

    /// Add Menu Item with custom element render with icon and disabled state
    fn menu_element_with_icon_and_disabled<F, E>(
        mut self,
        icon: impl Into<Icon>,
        action: Box<dyn Action>,
        disabled: bool,
        builder: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.menu_items.push(
            PopupMenuItem::element(builder)
                .action(action)
                .icon(icon)
                .disabled(disabled),
        );
        self
    }

    /// Add Menu Item with custom element render with check state and disabled state
    fn menu_element_with_check_and_disabled<F, E>(
        mut self,
        checked: Option<bool>,
        action: Box<dyn Action>,
        disabled: bool,
        builder: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.menu_items.push(
            PopupMenuItem::element(builder)
                .action(action)
                .when_some(checked, |item, checked| item.checked(checked))
                .disabled(disabled),
        );
        self
    }

    /// Add a separator Menu Item
    pub fn separator(mut self) -> Self {
        if self.menu_items.is_empty() {
            return self;
        }

        if let Some(PopupMenuItem::Separator) = self.menu_items.last() {
            return self;
        }

        self.menu_items.push(PopupMenuItem::separator());
        self
    }

    /// Add a Submenu
    pub fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.submenu_with_icon(None, label, window, cx, f)
    }

    /// Add a Submenu item with icon
    pub fn submenu_with_icon(
        mut self,
        icon: Option<Icon>,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        let submenu = PopupMenu::build(window, cx, f);
        let parent_menu = cx.entity().downgrade();
        let parent_priority = self.priority;
        submenu.update(cx, |view, _| {
            view.parent_menu = Some(parent_menu);
            view.priority = parent_priority + 1;
        });

        self.menu_items.push(
            PopupMenuItem::submenu(label, submenu).when_some(icon, |this, icon| this.icon(icon)),
        );
        self
    }

    /// Add menu item.
    pub fn item(mut self, item: impl Into<PopupMenuItem>) -> Self {
        let item: PopupMenuItem = item.into();
        self.menu_items.push(item);
        self
    }

    /// Replace all menu items by re-running a builder on this menu, keeping its
    /// identity (focus, parent menu, layer priority).
    ///
    /// For menus whose content arrives asynchronously after the menu is shown,
    /// e.g. swapping a "loading…" placeholder for the loaded items:
    ///
    /// ```ignore
    /// cx.spawn_in(window, async move |menu, cx| {
    ///     let items = fetch_items().await;
    ///     _ = menu.update_in(cx, |menu, window, cx| {
    ///         menu.rebuild(window, cx, |menu, _, _| {
    ///             items.into_iter().fold(menu, |menu, item| {
    ///                 menu.menu(item.label, Box::new(item.action))
    ///             })
    ///         });
    ///     });
    /// })
    /// .detach();
    /// ```
    pub fn rebuild(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) {
        let mut menu = std::mem::replace(self, Self::new(cx));
        menu.menu_items.clear();
        menu.highlight.select(None);
        menu.wake = None;
        menu.rows.clear();
        *self = f(menu, window, cx);
        cx.notify();
    }

    fn add_menu_item(
        &mut self,
        label: impl Into<SharedString>,
        icon: Option<Icon>,
        action: Box<dyn Action>,
        disabled: bool,
        checked: Option<bool>,
    ) -> &mut Self {
        self.menu_items.push(
            PopupMenuItem::new(label)
                .when_some(icon, |item, icon| item.icon(icon))
                .disabled(disabled)
                .when_some(checked, |item, checked| item.checked(checked))
                .action(action),
        );
        self
    }

    pub(super) fn with_menu_items<I>(
        mut self,
        items: impl IntoIterator<Item = I>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self
    where
        I: Into<OwnedMenuItem>,
    {
        for item in items {
            match item.into() {
                OwnedMenuItem::Action {
                    name,
                    action,
                    checked,
                    disabled,
                    ..
                } => {
                    // GPUI doesn't say which of the others can be checked.
                    let checked = checked.then_some(true);
                    self.add_menu_item(name, None, action.boxed_clone(), disabled, checked);
                }
                OwnedMenuItem::Separator => {
                    self = self.separator();
                }
                OwnedMenuItem::Submenu(submenu) => {
                    self = self.submenu(submenu.name, window, cx, move |menu, window, cx| {
                        menu.with_menu_items(submenu.items.clone(), window, cx)
                    })
                }
                OwnedMenuItem::SystemMenu(_) => {}
            }
        }

        if self.menu_items.len() > 20 {
            self.scrollable = true;
        }

        self
    }

    /// The open submenu, which belongs to the highlighted item.
    pub(crate) fn active_submenu(&self) -> Option<Entity<PopupMenu>> {
        self.highlighted_submenu().filter(|_| !self.submenu_closed)
    }

    /// The highlighted item's submenu, open or not.
    fn highlighted_submenu(&self) -> Option<Entity<PopupMenu>> {
        match self.menu_items.get(self.selected_index()?)? {
            PopupMenuItem::Submenu {
                menu,
                disabled: false,
                ..
            } => Some(menu.clone()),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.menu_items.is_empty()
    }

    fn clickable_menu_items(&self) -> impl Iterator<Item = (usize, &PopupMenuItem)> {
        self.menu_items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_clickable())
    }

    fn on_click(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.prevent_default();
        self.highlight_item(Some(ix), cx);
        self.confirm(&Confirm { secondary: false }, window, cx);
    }

    /// Runs the highlighted item, or enters its submenu. The pointer can
    /// highlight a disabled item, and that one doesn't run.
    fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let item = self
            .selected_index()
            .and_then(|ix| self.menu_items.get(ix))
            .filter(|item| item.is_clickable());
        gpui_base::spend_key(cx);
        match item {
            Some(
                PopupMenuItem::Item {
                    handler, action, ..
                }
                | PopupMenuItem::ElementItem {
                    handler, action, ..
                },
            ) => {
                if let Some(handler) = handler {
                    handler(&ClickEvent::default(), window, cx);
                } else if let Some(action) = action.as_ref() {
                    self.dispatch_confirm_action(action, window, cx);
                }

                self.dismiss(&Cancel, window, cx)
            }
            Some(PopupMenuItem::Submenu { .. }) => {
                self.enter_submenu(window, cx);
            }
            _ => {}
        }
    }

    fn dispatch_confirm_action(
        &self,
        action: &Box<dyn Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(context) = self.action_context.as_ref() {
            context.focus(window, cx);
        }

        window.dispatch_action(action.boxed_clone(), cx);
    }

    fn selected_index(&self) -> Option<usize> {
        self.highlight.row()
    }

    fn set_selected_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected_index() != Some(ix) {
            self.scroll_to_item(ix, cx);
        }
        self.highlight_item(Some(ix), cx);
    }

    /// Scrolls just enough to show an item with the items around it.
    fn scroll_to_item(&self, ix: usize, cx: &App) {
        let handle = &self.scroll_handle;
        let bounds = handle.bounds();
        let row = |ix: usize| {
            let row = handle.bounds_for_item(ix)?;
            Some(RowSpan {
                start: (row.top() - bounds.top()).into(),
                end: (row.bottom() - bounds.top()).into(),
            })
        };
        let context_rows = self.behavior().context_rows(cx);
        let (Some(context_rows), Some(chosen)) = (context_rows, row(ix)) else {
            handle.scroll_to_item(ix);
            return;
        };
        let neighbor = |ix: usize| row(ix).filter(|_| !self.menu_items[ix].is_separator());
        let offset = handle.offset();
        let height = bounds.size.height;
        let top = context_rows.scroll_top(
            RowsView {
                top: -f64::from(offset.y),
                height: height.into(),
                content: (height + handle.max_offset().y).into(),
            },
            chosen,
            (0..ix).rev().filter_map(neighbor),
            (ix + 1..self.menu_items.len()).filter_map(neighbor),
        );
        handle.set_offset(gpui::point(offset.x, px(-top as f32)));
    }

    /// Highlights an item, or none, whatever the pointer is over.
    fn highlight_item(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        if let Some(pointer) = &mut self.pointer {
            pointer.key();
        }
        self.update_highlight(cx, |menu| menu.highlight.select(ix));
    }

    /// Clears the highlight of a menu that's no longer shown, so it opens
    /// afresh the next time.
    pub(super) fn reset(&mut self, cx: &mut Context<Self>) {
        self.bounds = Bounds::default();
        self.rows.clear();
        self.pointer = None;
        self.press = None;
        self.highlight_item(None, cx);
    }

    /// Keeps the highlight for the keyboard, in this menu and the menus it was
    /// opened from, until the pointer moves again.
    fn forget_pointer(&mut self, cx: &mut Context<Self>) {
        self.highlight_item(self.selected_index(), cx);
        if let Some(parent) = self.parent() {
            parent.update(cx, |parent, cx| parent.forget_pointer(cx));
        }
    }

    fn behavior(&self) -> MenuBehavior {
        self.behavior.or(self.inherited_behavior)
    }

    fn parent(&self) -> Option<Entity<Self>> {
        self.parent_menu.as_ref()?.upgrade()
    }

    /// The time in milliseconds, as `highlight` counts it.
    fn now(&self, cx: &App) -> f64 {
        let now = cx.background_executor().now();
        now.duration_since(self.created_at).as_secs_f64() * 1000.
    }

    /// Changes the highlight with `update` and shows what changed.
    fn update_highlight(&mut self, cx: &mut Context<Self>, update: impl FnOnce(&mut Self)) {
        let before = self.selected_index();
        update(self);
        if self.selected_index() != before {
            self.submenu_closed = false;
            if let Some(PopupMenuItem::Submenu { menu, .. }) =
                before.and_then(|ix| self.menu_items.get(ix))
            {
                Self::reset_later(menu, cx);
            }
            cx.notify();
        }
        self.set_wake_timer(cx);
    }

    /// Resets a submenu that's no longer shown. It may be what asked for that,
    /// and is being updated then.
    fn reset_later(menu: &Entity<Self>, cx: &mut Context<Self>) {
        let menu = menu.downgrade();
        cx.defer(move |cx| _ = menu.update(cx, |menu, cx| menu.reset(cx)));
    }

    /// Sets a timer for when the pointer will have stopped, if it's on the way
    /// to a submenu.
    fn set_wake_timer(&mut self, cx: &mut Context<Self>) {
        let wake_at = self.highlight.wake_at();
        if self.wake.as_ref().map(|(at, _)| *at) == wake_at {
            return;
        }
        self.wake = wake_at.map(|at| {
            let timer = gpui_base::async_util::timer_ms(at - self.now(cx), cx);
            let task = cx.spawn(async move |this, cx| {
                timer.await;
                _ = this.update(cx, |this, cx| {
                    this.update_highlight(cx, |menu| {
                        menu.highlight.wake(at);
                    });
                });
            });
            (at, task)
        });
    }

    /// Passes a pointer event to `highlight`, with the time and the layout.
    fn update_pointer(
        &mut self,
        cx: &mut Context<Self>,
        input: impl FnOnce(&mut MenuHighlight, f64, Layout),
    ) {
        let submenu = self
            .active_submenu()
            .map(|menu| menu.read(cx).bounds)
            .filter(|bounds| !bounds.is_empty())
            .map(to_rect);
        let time = self.now(cx);
        let filled = self.filled_bounds(cx);
        self.update_highlight(cx, |menu| {
            let mut highlight = std::mem::take(&mut menu.highlight);
            input(&mut highlight, time, menu.layout(filled, submenu));
            menu.highlight = highlight;
        });
    }

    fn layout(&self, filled: Option<Rect>, submenu: Option<Rect>) -> Layout<'_> {
        Layout {
            menu: to_rect(self.bounds),
            filled,
            rows: &self.rows,
            submenu,
        }
    }

    /// The part of the menu where the space beside an item belongs to it. The
    /// scrollbar belongs to none.
    fn filled_bounds(&self, cx: &App) -> Option<Rect> {
        let mut bounds = self.bounds;
        if self.scrollable && self.scroll_handle.max_offset().y > px(0.) {
            bounds.size.width -= Scrollbar::width();
        }
        self.behavior().fills_gaps(cx).then(|| to_rect(bounds))
    }

    /// A mouse button went down at `position` in the window.
    fn note_press(
        &mut self,
        button: MouseButton,
        position: Point<Pixels>,
        hovered: bool,
        cx: &App,
    ) {
        let is_in_list = hovered || self.are_menus_at(position, cx);
        let counts = button == MouseButton::Left && is_in_list && !self.is_on_scrollbar(position);
        let press = ListPress {
            at: position,
            opened: false,
        };
        self.press = counts.then_some((press, button));
    }

    /// A mouse button was released at `position` in the window.
    fn on_pointer_released(
        &mut self,
        button: MouseButton,
        position: Point<Pixels>,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let press = self.press.take().filter(|(_, pressed)| *pressed == button);
        let Some((press, _)) = press.filter(|_| !cx.has_active_drag()) else {
            return;
        };
        let drags = self.behavior().drags_to_choose(cx);
        if !hovered {
            // The first menu answers for the places that are in none.
            let is_outside = self.parent_menu.is_none()
                && !self.are_menus_at(position, cx)
                && !self.trigger_bounds.get().contains(&position);
            if drags && is_outside && press.release(position, Over::Outside) == Release::Close {
                self.dismiss(&Cancel, window, cx);
            }
            return;
        }

        let layout = self.layout(self.filled_bounds(cx), None);
        let (from, to) = (to_point(press.at), to_point(position));
        let row = layout
            .row_at(to)
            .filter(|_| !self.is_on_scrollbar(position));
        let Some(ix) = row.filter(|ix| {
            self.menu_items
                .get(*ix)
                .is_some_and(|item| item.is_runnable())
        }) else {
            return;
        };
        // GPUI reports a click if the item itself was pressed and released.
        let is_on_item = |point| layout.rows[ix].rect.contains(point);
        if !press.opened && is_on_item(from) && is_on_item(to) {
            return;
        }
        let is_chosen = if drags {
            // On the way to a submenu, the highlight stays on the row that opened it.
            let is_lit = self.selected_index() == Some(ix);
            let over = if is_lit { Over::Row } else { Over::List };
            press.release(position, over) == Release::Choose
        } else {
            !press.opened && layout.row_at(from) == Some(ix)
        };
        if is_chosen {
            self.on_click(ix, window, cx);
        }
    }

    /// Whether `position` is in this menu, one it was opened from, or an open
    /// submenu.
    fn are_menus_at(&self, position: Point<Pixels>, cx: &App) -> bool {
        let mut parent = self.parent();
        while let Some(menu) = parent {
            let menu = menu.read(cx);
            if menu.bounds.contains(&position) {
                return true;
            }
            parent = menu.parent();
        }
        let mut submenu = self.active_submenu();
        while let Some(menu) = submenu {
            let menu = menu.read(cx);
            if menu.bounds.contains(&position) {
                return true;
            }
            submenu = menu.active_submenu();
        }
        self.bounds.contains(&position)
    }

    fn is_on_scrollbar(&self, position: Point<Pixels>) -> bool {
        self.scrollable
            && self.scroll_handle.max_offset().y > px(0.)
            && self.bounds.contains(&position)
            && position.x >= self.bounds.right() - Scrollbar::width()
    }

    /// The mouse moved to `position` in the window. `hovered` is whether that's
    /// in this menu.
    fn on_pointer_moved(&mut self, position: Point<Pixels>, hovered: bool, cx: &mut Context<Self>) {
        if let Some(slack) = self.behavior().pointer_slack(cx)
            && let Some(pointer) = &mut self.pointer
            && !pointer.moved(position, slack)
        {
            return;
        }
        let point = to_point(position);
        self.update_pointer(cx, |highlight, time, layout| {
            if hovered {
                highlight.pointer_moved(point, time, layout)
            } else {
                highlight.pointer_moved_outside(point, time, layout)
            }
        });
        // Pointing at an item opens its submenu again after a key closed it.
        if hovered && std::mem::take(&mut self.submenu_closed) {
            cx.notify();
        }
    }

    /// A mouse button or a finger went down at `position` in the window.
    fn on_pointer_pressed(
        &mut self,
        position: Point<Pixels>,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(pointer) = &mut self.pointer {
            pointer.pressed(position);
        }
        let point = to_point(position);
        self.update_pointer(cx, |highlight, time, layout| {
            if hovered {
                highlight.pointer_pressed(point, time, layout)
            } else {
                highlight.pointer_moved_outside(point, time, layout)
            }
        });
    }

    /// Follows the pointer in the whole window. Hover events alone would miss
    /// it leaving this menu after a key press, and a finger that lands here
    /// while the mouse rests on another item.
    fn follow_pointer(menu: WeakEntity<Self>, hitbox: Hitbox, window: &mut Window) {
        window.on_mouse_event({
            let (menu, hitbox) = (menu.clone(), hitbox.clone());
            move |event: &MouseMoveEvent, phase, window, cx| {
                if phase.capture() {
                    let hovered = hitbox.is_hovered(window) && !cx.has_active_drag();
                    _ = menu.update(cx, |menu, cx| {
                        menu.on_pointer_moved(event.position, hovered, cx)
                    });
                }
            }
        });
        window.on_mouse_event({
            let (menu, hitbox) = (menu.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    let hovered = hitbox.is_hovered(window);
                    _ = menu.update(cx, |menu, cx| {
                        menu.note_press(event.button, event.position, hovered, cx);
                        menu.on_pointer_pressed(event.position, hovered, cx)
                    });
                }
            }
        });
        window.on_mouse_event({
            let (menu, hitbox) = (menu.clone(), hitbox.clone());
            move |event: &MouseUpEvent, phase, window, cx| {
                if phase.bubble() {
                    let hovered = hitbox.is_hovered(window);
                    _ = menu.update(cx, |menu, cx| {
                        let (button, position) = (event.button, event.position);
                        menu.on_pointer_released(button, position, hovered, window, cx)
                    });
                }
            }
        });
        window.on_mouse_event({
            let menu = menu.clone();
            move |event: &TouchDragEvent, phase, window, cx| {
                if phase.capture() && event.phase == TouchPhase::Started {
                    let hovered = hitbox.is_hovered(window);
                    _ = menu.update(cx, |menu, cx| {
                        menu.on_pointer_pressed(event.start_position, hovered, cx)
                    });
                }
            }
        });
        window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
            if phase.capture() {
                _ = menu.update(cx, |menu, cx| {
                    menu.update_pointer(cx, MenuHighlight::pointer_left)
                });
            }
        });
    }

    /// Records where the menu and its items are.
    fn on_laid_out(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.bounds = bounds;
        #[cfg(test)]
        self.first_bounds.get_or_insert(bounds);

        let offset = self.scroll_handle.offset();
        let rows: Vec<Row> = self
            .menu_items
            .iter()
            .enumerate()
            .map_while(|(ix, item)| {
                let mut bounds = self.scroll_handle.bounds_for_item(ix)?;
                bounds.origin += offset;
                Some(Row {
                    rect: to_rect(bounds),
                    submenu: matches!(
                        item,
                        PopupMenuItem::Submenu {
                            disabled: false,
                            ..
                        }
                    ),
                })
            })
            .collect();
        if self.rows != rows {
            self.rows = rows;
            // The rows may have moved under a pointer that didn't.
            cx.defer_in(window, |this, window, cx| {
                let point = to_point(window.mouse_position());
                this.update_pointer(cx, |highlight, time, layout| {
                    highlight.rows_moved(point, time, layout)
                });
            });
        }
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.selected_index().unwrap_or(0);
        // A held key stops at the first item.
        let last = (self.clickable_menu_items().last()).filter(|_| !gpui_base::is_key_repeat(cx));
        let previous = self
            .clickable_menu_items()
            .take_while(|(ix, _)| *ix < current)
            .last();
        self.select_by_key(previous.or(last).map(|(ix, _)| ix), cx);
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.selected_index();
        // A held key stops at the last item.
        let first = (self.clickable_menu_items().next()).filter(|_| !gpui_base::is_key_repeat(cx));
        let next = self
            .clickable_menu_items()
            .find(|(ix, _)| current.is_none_or(|current| *ix > current));
        self.select_by_key(next.or(first).map(|(ix, _)| ix), cx);
    }

    fn select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        let first = self.clickable_menu_items().next().map(|(ix, _)| ix);
        self.select_by_key(first, cx);
    }

    fn select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        let last = self.clickable_menu_items().last().map(|(ix, _)| ix);
        self.select_by_key(last, cx);
    }

    /// Highlights an item for the keyboard. `None` leaves the highlight where
    /// it is.
    fn select_by_key(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.forget_pointer(cx);
        if let Some(ix) = ix {
            self.set_selected_index(ix, cx);
        }
    }

    /// Hears of keys before the bindings of the application around the menu
    /// do, which can include Space and single letters.
    fn follow_keys(&mut self, cx: &mut Context<Self>) {
        if self._keys.is_some() {
            return;
        }
        let menu = cx.weak_entity();
        self._keys = Some(cx.intercept_keystrokes(move |event, window, cx| {
            _ = menu.update(cx, |menu, cx| {
                // A text field in the menu, or an open submenu, has the focus
                // to itself.
                if menu.focus_handle.is_focused(window)
                    && !gpui_base::is_key_spent(&event.keystroke.key, cx)
                {
                    menu.on_key(&event.keystroke, window, cx);
                }
            });
        }));
    }

    /// Space runs the highlighted item, and letters find one by its label.
    fn on_key(&mut self, keystroke: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(letter) = typed_letter(keystroke) else {
            return;
        };
        let type_ahead = self.behavior().type_ahead(cx);
        let now = cx.background_executor().now();
        let is_searching = |type_ahead| self.typed.is_searching(now, type_ahead);
        if letter == ' ' && !type_ahead.is_some_and(is_searching) {
            cx.stop_propagation();
            return self.confirm(&Confirm { secondary: false }, window, cx);
        }
        let Some(type_ahead) = type_ahead else {
            return;
        };
        let current = self.selected_index();
        let items = &self.menu_items;
        let label = |ix: usize| items[ix].a11y_label().filter(|_| items[ix].is_clickable());
        let found = self
            .typed
            .type_letter(letter, now, type_ahead, current, items.len(), label);
        self.select_by_key(found, cx);
    }

    /// Closes this submenu, or the open submenu of the highlighted item. In a
    /// menu bar, Left in a menu without one goes to the menu before it.
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_pointer(cx);
        if let Some(parent) = self.parent() {
            parent.update(cx, |parent, cx| {
                parent.focus_handle.focus(window, cx);
                parent.close_submenu(cx);
            });
        } else if self.active_submenu().is_some() {
            self.close_submenu(cx);
        } else {
            cx.propagate();
        }
    }

    /// Enters the submenu of the highlighted item. In a menu bar, Right on an
    /// item without one goes to the next menu.
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_pointer(cx);
        // The key also comes here from a submenu that has no use for it.
        if !self.focus_handle.is_focused(window) || !self.enter_submenu(window, cx) {
            cx.propagate();
        }
    }

    /// Moves the keyboard into the highlighted item's submenu, and returns
    /// whether there is one.
    fn enter_submenu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(submenu) = self.highlighted_submenu() else {
            return false;
        };
        self.submenu_closed = false;
        submenu.update(cx, |submenu, cx| {
            let first = submenu.clickable_menu_items().next().map(|(ix, _)| ix);
            if let Some(first) = first {
                submenu.set_selected_index(first, cx);
            }
            submenu.focus_handle.focus(window, cx);
        });
        cx.notify();
        true
    }

    /// Closes the highlighted item's submenu and leaves the highlight there.
    fn close_submenu(&mut self, cx: &mut Context<Self>) {
        if let Some(submenu) = self.active_submenu() {
            Self::reset_later(&submenu, cx);
            self.submenu_closed = true;
            cx.notify();
        }
    }

    /// Dismiss the menu and the entire parent chain.
    ///
    /// The submenu is closed together with its parent, same as macOS menus.
    fn dismiss(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.highlight_item(None, cx);
        cx.emit(DismissEvent);

        // Focus back to the previous focused handle, unless the item's click
        // handler has already moved focus elsewhere (e.g. opened a dialog and
        // focused its input) -- stealing focus back would break that.
        let focus_moved_away =
            window.focused(cx).is_some() && !self.focus_handle.contains_focused(window, cx);
        if !focus_moved_away {
            if let Some(handle) = self
                .previous_focus_handle
                .as_ref()
                .or(self.action_context.as_ref())
            {
                window.focus(handle, cx);
            }
        }

        let Some(parent) = self.parent() else {
            return;
        };

        // Dismiss parent menu, when this menu is dismissed. It gives the focus
        // back, so it has to have it. A frame drawn before that wouldn't have
        // this menu any more.
        let had_focus = self.focus_handle.contains_focused(window, cx);
        parent.update(cx, |parent, cx| {
            if had_focus {
                parent.focus_handle.focus(window, cx);
            }
            parent.dismiss(&Cancel, window, cx);
        });
    }

    fn handle_dismiss(
        &mut self,
        position: &Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Do not dismiss, if click inside a menu this one was opened from
        let mut parent = self.parent();
        while let Some(menu) = parent {
            let menu = menu.read(cx);
            if menu.bounds.contains(position) {
                return;
            }
            parent = menu.parent();
        }

        // Do not dismiss, if there have an active submenu, the click may be
        // inside the submenu, let the submenu to handle it.
        //
        // Otherwise the submenu will be dismissed before its item's `on_click`.
        if self.active_submenu().is_some() {
            return;
        }

        self.dismiss(&Cancel, window, cx);
    }

    fn on_mouse_down_out(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_dismiss(&e.position, window, cx);
    }

    fn render_key_binding(
        &self,
        action: Option<Box<dyn Action>>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Kbd> {
        let action = action?;

        // Resolve shortcuts against dispatch paths from the previous frame. Try
        // the explicit action target first, then the trigger, then the focus
        // interrupted by the menu. The trigger is available even when the menu
        // first opens. Once the menu has rendered, try its own path too.
        //
        // A binding without a key context works on every path. Use it as the
        // fallback instead of the window's remaining context stack. The stack
        // describes only the last element painted.
        [
            self.action_context.as_ref(),
            self.trigger_focus_handle.as_ref(),
            self.previous_focus_handle.as_ref(),
            Some(&self.focus_handle),
        ]
        .into_iter()
        .flatten()
        .find_map(|handle| Kbd::binding_for_action_in(action.as_ref(), handle, window))
        .or_else(|| Kbd::global_binding_for_action(action.as_ref(), window))
    }

    fn render_icon(
        has_icon: bool,
        checked: bool,
        icon: Option<Icon>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !has_icon {
            return None;
        }

        let icon = if checked {
            Icon::new(IconName::Check)
        } else {
            icon.unwrap_or_else(Icon::empty)
        };

        Some(icon.xsmall())
    }

    /// The bounds of the items in the first frame that drew the menu and in
    /// the last, for tests.
    #[cfg(test)]
    pub(crate) fn first_and_last_bounds(&self) -> (Bounds<Pixels>, Bounds<Pixels>) {
        (self.first_bounds.unwrap_or_default(), self.bounds)
    }

    #[inline]
    fn max_width(&self) -> Pixels {
        self.max_width.unwrap_or(px(500.))
    }

    /// Whether screen readers take the item for the focused one. It's the highlighted one, or the one that's
    /// highlighted in its open submenu.
    fn is_announced(&self, ix: usize, window: &Window, cx: &App) -> bool {
        let is_deeper = |menu: Entity<Self>| menu.read(cx).selected_index().is_some();
        self.selected_index() == Some(ix)
            && !self.active_submenu().is_some_and(is_deeper)
            && self.is_in_focused_menu(window, cx)
    }

    /// The pointer can go into a submenu while the menu it belongs to has the focus.
    fn is_in_focused_menu(&self, window: &Window, cx: &App) -> bool {
        let parent = self.parent_menu.as_ref().and_then(|menu| menu.upgrade());
        self.focus_handle.is_focused(window)
            || parent.is_some_and(|menu| menu.read(cx).is_in_focused_menu(window, cx))
    }

    fn render_item(
        &self,
        ix: usize,
        item: &PopupMenuItem,
        options: RenderOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> MenuItemElement {
        let has_left_icon = options.has_left_icon;
        let is_left_check = options.check_side.is_left() && item.is_checked();
        let right_check_icon = if options.check_side.is_right() && item.is_checked() {
            Some(Icon::new(IconName::Check).xsmall())
        } else {
            None
        };

        let selected = self.selected_index() == Some(ix);
        const EDGE_PADDING: Pixels = px(4.);
        const INNER_PADDING: Pixels = px(8.);

        let item_height = match self.size {
            Size::Small => px(20.),
            _ => px(26.),
        };

        let this = MenuItemElement::new(ix)
            .relative()
            .text_sm()
            .py_0()
            .px(INNER_PADDING)
            .rounded(options.radius)
            .items_center()
            .selected(selected)
            .active(self.is_announced(ix, window, cx))
            .checked(item.checked_state())
            .when_some(item.a11y_label(), |this, label| this.aria_label(label));

        match item {
            PopupMenuItem::Separator => this
                .role(None)
                .h_auto()
                .p_0()
                .my_0p5()
                .mx_neg_1()
                .border_b(px(2.))
                .border_color(cx.theme().border)
                .disabled(true),
            PopupMenuItem::Label(label) => this
                .role(Some(Role::Label))
                .disabled(true)
                .cursor_default()
                .child(
                    h_flex()
                        .cursor_default()
                        .items_center()
                        .gap_x_1()
                        .children(Self::render_icon(has_left_icon, false, None, window, cx))
                        .child(div().flex_1().child(label.clone())),
                ),
            PopupMenuItem::ElementItem {
                render,
                icon,
                disabled,
                ..
            } => this
                .when(!disabled, |this| {
                    this.on_click(
                        cx.listener(move |this, _, window, cx| this.on_click(ix, window, cx)),
                    )
                })
                .disabled(*disabled)
                .child(
                    h_flex()
                        .flex_1()
                        .min_h(item_height)
                        .items_center()
                        .gap_x_1()
                        .children(Self::render_icon(
                            has_left_icon,
                            is_left_check,
                            icon.clone(),
                            window,
                            cx,
                        ))
                        .child((render)(window, cx))
                        .children(right_check_icon.map(|icon| icon.ml_3())),
                ),
            PopupMenuItem::Item {
                icon,
                label,
                action,
                disabled,
                is_link,
                ..
            } => {
                let show_link_icon = *is_link && self.external_link_icon;
                let action = action.as_ref().map(|action| action.boxed_clone());
                let key = self.render_key_binding(action, window, cx);

                this.when(!disabled, |this| {
                    this.on_click(
                        cx.listener(move |this, _, window, cx| this.on_click(ix, window, cx)),
                    )
                })
                .disabled(*disabled)
                .h(item_height)
                .gap_x_1()
                .children(Self::render_icon(
                    has_left_icon,
                    is_left_check,
                    icon.clone(),
                    window,
                    cx,
                ))
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .items_center()
                        .justify_between()
                        .when(!show_link_icon, |this| this.child(label.clone()))
                        .children(right_check_icon)
                        .when(show_link_icon, |this| {
                            this.child(
                                h_flex()
                                    .w_full()
                                    .justify_between()
                                    .gap_1p5()
                                    .child(label.clone())
                                    .child(
                                        Icon::new(IconName::ExternalLink)
                                            .xsmall()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                            )
                        })
                        .children(key),
                )
            }
            PopupMenuItem::Submenu {
                icon,
                label,
                menu,
                disabled,
            } => this
                .expanded(selected && self.active_submenu().is_some())
                .disabled(*disabled)
                .items_start()
                .child(
                    h_flex()
                        .min_h(item_height)
                        .size_full()
                        .items_center()
                        .gap_x_1()
                        .children(Self::render_icon(
                            has_left_icon,
                            false,
                            icon.clone(),
                            window,
                            cx,
                        ))
                        .child(
                            h_flex()
                                .flex_1()
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .child(label.clone())
                                .child(
                                    Icon::new(IconName::ChevronRight)
                                        .xsmall()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        ),
                )
                .when(selected && self.active_submenu().is_some(), |this| {
                    menu.update(cx, |menu, _| {
                        menu.accessibility_label.get_or_insert(label.clone());
                    });
                    let row = Rc::new(Cell::new(Bounds::default()));
                    this.child(
                        canvas(
                            {
                                let row = row.clone();
                                move |bounds, _, _| row.set(bounds)
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        // The first rows of the two menus line up when the
                        // submenu starts as far above its item as its own
                        // edge is from its first row.
                        .inset(-POPUP_ITEM_INSET),
                    )
                    .child(
                        deferred(
                            Positioner::side(Bounds::default())
                                .track_trigger(row)
                                .placement(Placement::Right)
                                .align(Align::Start)
                                .offset(SUBMENU_GAP)
                                .margin(EDGE_PADDING)
                                .child(
                                    div()
                                        .id("submenu")
                                        .test_support()
                                        .occlude()
                                        .child(menu.clone()),
                                ),
                        )
                        .with_priority(self.priority + 1),
                    )
                }),
        }
    }
}

fn to_point(position: Point<Pixels>) -> menu_highlight::Point {
    menu_highlight::Point {
        x: position.x.into(),
        y: position.y.into(),
    }
}

fn to_rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
    }
}

impl FluentBuilder for PopupMenu {}
impl EventEmitter<DismissEvent> for PopupMenu {}
impl Focusable for PopupMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[derive(Clone, Copy)]
struct RenderOptions {
    has_left_icon: bool,
    check_side: Side,
    radius: Pixels,
}

impl Render for PopupMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_keys(cx);

        // Submenus attached via the public `item()` + `PopupMenuItem::submenu()`
        // path (from contexts that only have the menu value, e.g. a table
        // delegate's `context_menu`) have no parent wired at construction time.
        // Wire them here so the dismiss chain, click-outside checks, and keyboard
        // navigation treat them the same as `submenu()`-built children.
        let parent = cx.entity().downgrade();
        let parent_priority = self.priority;
        let behavior = self.behavior();
        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item {
                menu.update(cx, |menu, _| {
                    menu.inherited_behavior = behavior;
                    if menu.parent_menu.is_none() {
                        menu.parent_menu = Some(parent.clone());
                        menu.priority = parent_priority + 1;
                    }
                });
            }
        }
        self.highlight.set_cone(behavior.cone(cx));
        if self.pointer.is_none() {
            self.pointer = Some(PointerRest::at(window.mouse_position()));
            // The button that opened the menu is still down.
            let held = GlobalState::held_mouse_button(cx);
            self.press = held.map(|(button, at)| (ListPress { at, opened: true }, button));
        }

        let items_count = self.menu_items.len();

        let max_height = self.max_height.unwrap_or_else(|| {
            let window_half_height = window.window_bounds().get_bounds().size.height * 0.5;
            window_half_height.min(px(450.))
        });

        let has_left_icon = self
            .menu_items
            .iter()
            .any(|item| item.has_left_icon(self.check_side));

        let count = (self.menu_items.iter())
            .filter(|item| item.is_counted())
            .count();
        let mut position = 0;
        let max_width = self.max_width();
        let options = RenderOptions {
            has_left_icon,
            check_side: self.check_side,
            // The rows sit `POPUP_ITEM_INSET` inside the popover's edge.
            radius: nested_radius(cx.theme().radius, POPUP_ITEM_INSET),
        };

        v_flex()
            .id("popup-menu")
            .test_support()
            .role(Role::Menu)
            .aria_label(match &self.accessibility_label {
                Some(label) => label.clone(),
                None => t!("Menu.context").into(),
            })
            .key_context(CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::dismiss))
            .on_mouse_down_out(cx.listener(Self::on_mouse_down_out))
            .on_hover(cx.listener(|this, hovered, window, cx| {
                // The menu can open under a pointer that doesn't move.
                if *hovered {
                    this.on_pointer_moved(window.mouse_position(), true, cx)
                }
            }))
            .popover_style(cx)
            .when_some(
                self.dropdown_anchor.filter(|_| cx.theme().is_connected()),
                |this, anchor| {
                    let this = this.shadow_none().border_1().border_color(cx.theme().input);
                    match anchor {
                        Anchor::TopLeft | Anchor::TopCenter | Anchor::TopRight => {
                            this.rounded_t_none()
                        }
                        Anchor::BottomLeft | Anchor::BottomCenter | Anchor::BottomRight => {
                            this.rounded_b_none()
                        }
                        Anchor::LeftCenter => this.rounded_l_none(),
                        Anchor::RightCenter => this.rounded_r_none(),
                    }
                },
            )
            .text_color(cx.theme().popover_foreground)
            .relative()
            .occlude()
            .child(
                v_flex()
                    .id("items")
                    .p(POPUP_ITEM_INSET)
                    .gap_y_0p5()
                    .min_w(rems(8.))
                    .when_some(self.min_width, |this, min_width| this.min_w(min_width))
                    .max_w(max_width)
                    .track_scroll(&self.scroll_handle)
                    .when(self.scrollable, |this| {
                        this.max_h(max_height).overflow_y_scroll()
                    })
                    .children(
                        self.menu_items
                            .iter()
                            .enumerate()
                            // Ignore last separator
                            .filter(|(ix, item)| !(*ix + 1 == items_count && item.is_separator()))
                            .map(|(ix, item)| {
                                position += usize::from(item.is_counted());
                                let place = item.is_counted().then_some((position, count));
                                self.render_item(ix, item, options, window, cx).place(place)
                            }),
                    ),
            )
            .child(
                canvas(
                    {
                        let menu = cx.weak_entity();
                        move |bounds, window, cx| {
                            _ = menu.update(cx, |menu, cx| menu.on_laid_out(bounds, window, cx));
                            window.insert_hitbox(bounds, HitboxBehavior::Normal)
                        }
                    },
                    {
                        let menu = cx.weak_entity();
                        move |_, hitbox, window, _| Self::follow_pointer(menu, hitbox, window)
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .when(self.scrollable, |this| {
                this.vertical_scrollbar(&self.scroll_handle)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn popup_menu_item_a11y_label_uses_visible_label(cx: &mut gpui::TestAppContext) {
        let submenu = cx.update(|cx| cx.new(|cx| PopupMenu::new(cx)));

        assert_eq!(PopupMenuItem::new("Open").a11y_label(), Some("Open".into()));
        assert_eq!(
            PopupMenuItem::link("Docs", "https://example.com").a11y_label(),
            Some("Docs".into())
        );
        assert_eq!(
            PopupMenuItem::label("Recent files").a11y_label(),
            Some("Recent files".into())
        );
        assert_eq!(
            PopupMenuItem::submenu("More", submenu).a11y_label(),
            Some("More".into())
        );
        assert_eq!(PopupMenuItem::separator().a11y_label(), None);
        assert_eq!(PopupMenuItem::element(|_, _| div()).a11y_label(), None);
    }
}
