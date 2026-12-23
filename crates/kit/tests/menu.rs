mod common;
use sitka_gpui::component::{
    IndexPath, Selectable as _,
    button::Button,
    combobox::{Combobox, ComboboxState},
    menu::DropdownMenu,
    popover::Popover,
    select::{SearchableVec, Select, SelectState},
};
use sitka_gpui::test::{TestAppContextExt, TestSupportExt, TestWindowExt};
use sitka_gpui::{
    AppContext, Context, Entity, Pixels, SharedString, TestAppContext, Window, actions, div,
    prelude::*, px, size,
};
use std::time::Duration;

actions!(menu_test, [Save, Unavailable]);
struct Commands {
    saved: bool,
    focus: sitka_gpui::FocusHandle,
}
impl Render for Commands {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("workspace")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .p_4()
            .on_action(cx.listener(|this, _: &Save, _, cx| {
                this.saved = true;
                cx.notify();
            }))
            .on_action(|_: &Unavailable, _, _| panic!("disabled command dispatched"))
            .child(
                Button::new("commands")
                    .label("Commands")
                    .dropdown_menu(|menu, window, cx| {
                        menu.menu_with_disabled("Unavailable", Box::new(Unavailable), true)
                            .menu("Save", Box::new(Save))
                            .submenu("More", window, cx, |menu, _, _| {
                                menu.menu("Save copy", Box::new(Save))
                            })
                    }),
            )
            .child(div().id("result").test_support().child(if self.saved {
                div().id("saved").test_support().child("Saved")
            } else {
                div().id("unsaved").test_support().child("Unsaved")
            }))
    }
}
#[sitka_gpui::test]
async fn menu_skips_disabled_commands_confirms_and_restores_focus(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let view = cx.new(|cx| Commands {
            saved: false,
            focus: cx.focus_handle(),
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        assert_eq!(window.find("popup-menu").focused(), Some(true));
        window.within("popup-menu").click(0usize, cx);
        assert!(window.find("unsaved").visible());
        window.within("popup-menu").press("down", cx);
        assert!(window.within("popup-menu").find(1usize).active());
        window.within("popup-menu").press("enter", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("popup-menu").is_none() && window.try_find("saved").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("workspace").focused(), Some(true));
        window.click("commands", cx);
        window.press("escape", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("popup-menu").is_none()
    })
    .await;
}

#[sitka_gpui::test]
async fn hovering_submenu_opens_and_clicking_item_dismisses_the_chain(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let view = cx.new(|cx| Commands {
            saved: false,
            focus: cx.focus_handle(),
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        let mut menu = window.within("popup-menu");
        menu.hover(2usize, cx);
        assert!(menu.find(2usize).active());
    })
    .unwrap();
    // Submenus already own a native "submenu" identity scope.
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("submenu").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            window.within("submenu").find(0usize).label(),
            Some("Save copy")
        );
        window.within("submenu").click(0usize, cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("saved").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, _| {
        assert!(window.try_find("submenu").is_none());
        assert!(window.try_find("popup-menu").is_none());
    })
    .unwrap();
}

/// A scrollable menu whose only submenu item is the last of 31 rows, so it
/// starts scrolled out of the 160px viewport.
struct ScrollableCommands {
    focus: sitka_gpui::FocusHandle,
}
impl Render for ScrollableCommands {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("workspace")
            .test_support()
            .track_focus(&self.focus)
            .size_full()
            .p_4()
            .child(
                Button::new("commands")
                    .label("Commands")
                    .dropdown_menu(|menu, window, cx| {
                        (0..30)
                            .fold(menu.scrollable(true).max_h(px(160.)), |menu, ix| {
                                menu.menu(format!("Item {ix}"), Box::new(Save))
                            })
                            .submenu("More", window, cx, |menu, _, _| {
                                menu.menu("Save copy", Box::new(Save))
                            })
                    }),
            )
    }
}

/// The submenu is painted as a deferred draw outside the items container, so
/// the container's `overflow_y_scroll` clip must not hide it and its items
/// must still be hit-testable.
#[sitka_gpui::test]
async fn submenu_opens_unclipped_from_a_scrollable_menu(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let view = cx.new(|cx| ScrollableCommands {
            focus: cx.focus_handle(),
        });
        view.read(cx).focus.clone().focus(window, cx);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("commands", cx);
        let mut menu = window.within("popup-menu");
        // `up` wraps to the last item and scrolls it into view, where the
        // pointer can reach it.
        menu.press("up", cx);
        assert!(menu.find(30usize).visible(), "{:?}", menu.find(30usize));
        menu.hover(30usize, cx);
        assert!(menu.find(30usize).active());
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("submenu").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        let submenu = window.find("submenu");
        let viewport = sitka_gpui::Bounds::new(Default::default(), window.viewport_size());
        assert!(submenu.visible(), "submenu is clipped: {submenu:?}");
        assert!(
            viewport.contains(&submenu.bounds().origin)
                && viewport.contains(&submenu.bounds().bottom_right()),
            "submenu {:?} is outside the window {viewport:?}",
            submenu.bounds()
        );
        let mut submenu = window.within("submenu");
        assert_eq!(submenu.find(0usize).label(), Some("Save copy"));
        submenu.click(0usize, cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("popup-menu").is_none()
    })
    .await;
}

#[cfg(not(target_os = "macos"))]
mod menu_bar_keys {
    use super::*;
    use std::{cell::RefCell, rc::Rc, time::Duration};

    use sitka_gpui::{
        AnyWindowHandle, Capslock, Entity, Modifiers, ModifiersChangedEvent, MouseButton,
        MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, VisualTestContext,
        component::{GlobalState, WindowExt as _, menu::AppMenuBar},
    };

    actions!(menu_bar_test, [NewFile, Undo]);

    /// A window with a menu bar in its title bar, a focusable document, and a
    /// text field.
    struct MenuBarWindow {
        menu_bar: sitka_gpui::Entity<sitka_gpui::component::menu::AppMenuBar>,
        doc: sitka_gpui::FocusHandle,
        notes: sitka_gpui::Entity<sitka_gpui::component::input::InputState>,
        /// Whether Alt was down, at each modifier change the content saw.
        alt_seen: std::rc::Rc<std::cell::RefCell<Vec<bool>>>,
    }

    impl Render for MenuBarWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let alt_seen = self.alt_seen.clone();
            div()
                .size_full()
                .on_modifiers_changed(move |event, _, _| {
                    alt_seen.borrow_mut().push(event.modifiers.alt)
                })
                .child(div().h(px(32.)).child(self.menu_bar.clone()))
                .child(sitka_gpui::component::input::Input::new(&self.notes).id("notes"))
                .child(
                    div()
                        .id("doc")
                        .test_support()
                        .track_focus(&self.doc)
                        .size_full(),
                )
        }
    }

    /// A window with File and Edit menus, the document focused.
    fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<AppMenuBar>) {
        let (handle, bar, _) = open_watching_alt(cx);
        (handle, bar)
    }

    /// The same, and whether Alt was down at each modifier change the
    /// content saw.
    fn open_watching_alt(
        cx: &mut TestAppContext,
    ) -> (AnyWindowHandle, Entity<AppMenuBar>, Rc<RefCell<Vec<bool>>>) {
        open_with_focus(cx, true)
    }

    /// The same window with nothing focused, as a window is before it's
    /// first clicked.
    fn open_unfocused(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<AppMenuBar>) {
        let (handle, bar, _) = open_with_focus(cx, false);
        (handle, bar)
    }

    fn open_with_focus(
        cx: &mut TestAppContext,
        focus_doc: bool,
    ) -> (AnyWindowHandle, Entity<AppMenuBar>, Rc<RefCell<Vec<bool>>>) {
        cx.update(|cx| {
            sitka_gpui::init(cx);
            GlobalState::global_mut(cx).set_app_menus(vec![
                sitka_gpui::Menu::new("File")
                    .items([sitka_gpui::MenuItem::action("New", NewFile)])
                    .owned(),
                sitka_gpui::Menu::new("Edit")
                    .items([sitka_gpui::MenuItem::action("Undo", Undo)])
                    .owned(),
            ]);
        });
        let (handle, view) =
            common::open_window(cx, Some(size(px(600.), px(400.))), |window, cx| {
                cx.new(|cx| {
                    let doc = cx.focus_handle();
                    if focus_doc {
                        doc.focus(window, cx);
                    }
                    MenuBarWindow {
                        menu_bar: AppMenuBar::new(cx),
                        doc,
                        notes: cx
                            .new(|cx| sitka_gpui::component::input::InputState::new(window, cx)),
                        alt_seen: Rc::default(),
                    }
                })
            });
        let (menu_bar, alt_seen) =
            view.read_with(cx, |view, _| (view.menu_bar.clone(), view.alt_seen.clone()));
        let handle: AnyWindowHandle = handle.into();
        // Active, as an app's window is: GPUI reports focus changes and
        // activation only for an active window.
        cx.update_window(handle, |_, window, cx| {
            window.activate_window();
            window.render_frame(cx);
        })
        .unwrap();
        settle_after_focus(cx);
        (handle, menu_bar, alt_seen)
    }

    /// Let the moment after the window gained focus pass, in which an Alt
    /// reported down counts as held from before.
    fn settle_after_focus(cx: &mut TestAppContext) {
        cx.background_executor.advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }

    fn state(bar: &Entity<AppMenuBar>, cx: &mut TestAppContext) -> (Option<usize>, Option<usize>) {
        bar.read_with(cx, |bar, _| (bar.highlighted_index(), bar.open_index()))
    }

    fn act(
        cx: &mut TestAppContext,
        handle: AnyWindowHandle,
        f: impl FnOnce(&mut Window, &mut sitka_gpui::App),
    ) {
        cx.update_window(handle, |_, window, cx| {
            f(window, cx);
            window.render_frame(cx);
        })
        .unwrap()
    }

    fn press(cx: &mut TestAppContext, handle: AnyWindowHandle, key: &str) {
        act(cx, handle, |window, cx| window.press(key, cx));
    }

    fn modifiers(window: &mut Window, cx: &mut sitka_gpui::App, modifiers: Modifiers) {
        window.dispatch_event(
            PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers,
                capslock: Capslock { on: false },
            }),
            cx,
        );
    }

    /// Presses and releases Alt alone. GPUI turns the release into an `alt`
    /// keystroke.
    fn tap_alt(cx: &mut TestAppContext, handle: AnyWindowHandle) {
        act(cx, handle, |window, cx| {
            modifiers(window, cx, Modifiers::alt());
            modifiers(window, cx, Modifiers::default());
        });
    }

    fn focused(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) -> Option<bool> {
        cx.update_window(handle, |_, window, _| window.find(id).focused())
            .unwrap()
    }

    /// F10 or a tap of Alt focuses the first menu title. Left and Right move
    /// between titles, Down opens the menu, and Escape returns to the document.
    /// Alt plus a menu's letter opens it directly.
    #[sitka_gpui::test]
    fn the_menu_bar_is_reachable_from_the_keyboard(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);

        press(cx, handle, "f10");
        assert_eq!(focused(cx, handle, "app-menu-bar"), Some(true));
        assert_eq!(state(&bar, cx), (Some(0), None));
        press(cx, handle, "right");
        assert_eq!(state(&bar, cx), (Some(1), None));
        press(cx, handle, "right");
        assert_eq!(state(&bar, cx), (Some(0), None), "Right wraps around");
        press(cx, handle, "down");
        assert_eq!(
            state(&bar, cx),
            (None, Some(0)),
            "Down opens the focused menu"
        );
        press(cx, handle, "escape");
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "doc"), Some(true), "focus goes back");

        // A tap of Alt toggles the bar, as F10 does.
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (Some(0), None));
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "doc"), Some(true));

        // Alt with the Edit menu's letter opens it straight away.
        press(cx, handle, "alt-e");
        assert_eq!(state(&bar, cx), (None, Some(1)));
        press(cx, handle, "escape");
        assert_eq!(focused(cx, handle, "doc"), Some(true));
    }

    fn nothing_focused(cx: &mut TestAppContext, handle: AnyWindowHandle) -> bool {
        cx.update_window(handle, |_, window, cx| window.focused(cx).is_none())
            .unwrap()
    }

    /// Checks that F10, a tap of Alt, and Alt plus a letter reach the menu bar
    /// before anything has focus. Leaving the bar restores that unfocused
    /// state.
    #[sitka_gpui::test]
    fn the_menu_bar_is_reachable_with_nothing_focused(cx: &mut TestAppContext) {
        let (handle, bar) = open_unfocused(cx);
        assert!(nothing_focused(cx, handle));

        press(cx, handle, "f10");
        assert_eq!(focused(cx, handle, "app-menu-bar"), Some(true));
        assert_eq!(state(&bar, cx), (Some(0), None));
        press(cx, handle, "escape");
        assert_eq!(state(&bar, cx), (None, None));
        assert!(nothing_focused(cx, handle), "focus goes back to nothing");

        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (Some(0), None));
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (None, None));
        assert!(nothing_focused(cx, handle));

        press(cx, handle, "alt-e");
        assert_eq!(state(&bar, cx), (None, Some(1)));
        press(cx, handle, "escape");
        assert_eq!(state(&bar, cx), (None, None));
        assert!(nothing_focused(cx, handle));
    }

    /// With nothing focused, Alt+wheel is no tap, nor is Alt held when the
    /// window gains focus. A tap a moment later is one.
    #[sitka_gpui::test]
    fn alt_with_nothing_focused_is_a_tap_only_alone(cx: &mut TestAppContext) {
        let (handle, bar) = open_unfocused(cx);
        let position = cx
            .update_window(handle, |_, window, _| window.find("doc").bounds().center())
            .unwrap();
        act(cx, handle, |window, cx| {
            modifiers(window, cx, Modifiers::alt());
            window.dispatch_event(
                PlatformInput::ScrollWheel(sitka_gpui::ScrollWheelEvent {
                    position,
                    modifiers: Modifiers::alt(),
                    ..Default::default()
                }),
                cx,
            );
            modifiers(window, cx, Modifiers::default());
        });
        assert_eq!(state(&bar, cx), (None, None));
        assert!(nothing_focused(cx, handle));

        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.deactivate_window();
        act(cx, handle, |window, _| window.activate_window());
        cx.run_until_parked();
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (None, None));

        settle_after_focus(cx);
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (Some(0), None));
    }

    /// Alt+click to add a caret or select a column and Alt+wheel must not count
    /// as Alt taps. Releasing Alt leaves focus unchanged.
    #[sitka_gpui::test]
    fn alt_with_the_pointer_is_no_tap(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);
        let position = cx
            .update_window(handle, |_, window, cx| {
                window.click("notes", cx);
                window.find("notes").bounds().center()
            })
            .unwrap();
        assert_eq!(focused(cx, handle, "notes"), Some(true));

        act(cx, handle, |window, cx| {
            modifiers(window, cx, Modifiers::alt());
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::alt(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Modifiers::alt(),
                    click_count: 1,
                }),
                cx,
            );
            modifiers(window, cx, Modifiers::default());
        });
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "notes"), Some(true));

        act(cx, handle, |window, cx| {
            modifiers(window, cx, Modifiers::alt());
            window.dispatch_event(
                PlatformInput::ScrollWheel(sitka_gpui::ScrollWheelEvent {
                    position,
                    modifiers: Modifiers::alt(),
                    ..Default::default()
                }),
                cx,
            );
            modifiers(window, cx, Modifiers::default());
        });
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "notes"), Some(true));
    }

    /// Pressing Alt, switching away with Alt+Tab, and releasing Alt after
    /// returning must not count as a tap.
    #[sitka_gpui::test]
    fn alt_across_a_focus_change_is_no_tap(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);
        act(cx, handle, |window, cx| {
            modifiers(window, cx, Modifiers::alt())
        });
        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.deactivate_window();
        act(cx, handle, |window, cx| {
            window.activate_window();
            modifiers(window, cx, Modifiers::default());
        });
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "doc"), Some(true));
    }

    /// While a dialog is open, F10, Alt, and Alt with a letter don't reach the
    /// menu bar behind it.
    #[sitka_gpui::test]
    fn the_menu_bar_keys_stop_at_a_dialog(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);
        act(cx, handle, |window, cx| {
            window.open_dialog(cx, |dialog, _, _| dialog.title("Delete?"));
        });
        press(cx, handle, "f10");
        tap_alt(cx, handle);
        press(cx, handle, "alt-f");
        assert_eq!(state(&bar, cx), (None, None));
        let dialog_open = cx
            .update_window(handle, |_, window, cx| window.has_active_dialog(cx))
            .unwrap();
        assert!(dialog_open);
        assert_ne!(focused(cx, handle, "app-menu-bar"), Some(true));
    }

    /// Clicking another control ends keyboard mode. The next Alt tap starts it
    /// again and the following tap returns focus to that control.
    #[sitka_gpui::test]
    fn a_click_away_ends_keyboard_mode(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);
        press(cx, handle, "f10");
        assert_eq!(state(&bar, cx), (Some(0), None));
        act(cx, handle, |window, cx| window.click("notes", cx));
        assert_eq!(focused(cx, handle, "notes"), Some(true));
        assert_eq!(state(&bar, cx), (None, None));

        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (Some(0), None));
        tap_alt(cx, handle);
        assert_eq!(focused(cx, handle, "notes"), Some(true));
    }

    /// A tap of Alt, and Alt let go after Alt+click, both reach the window's
    /// modifier listeners as Alt let go, so access keys stop being
    /// underlined and nothing is left thinking Alt is down.
    #[sitka_gpui::test]
    fn alt_let_go_reaches_the_window_after_a_tap_or_not(cx: &mut TestAppContext) {
        let (handle, bar, alt_seen) = open_watching_alt(cx);
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (Some(0), None), "a tap");
        assert_eq!(alt_seen.borrow().last(), Some(&false), "and Alt let go");
        press(cx, handle, "escape");

        let position = cx
            .update_window(handle, |_, window, cx| {
                window.click("notes", cx);
                window.find("notes").bounds().center()
            })
            .unwrap();
        alt_seen.borrow_mut().clear();
        act(cx, handle, |window, cx| {
            modifiers(window, cx, Modifiers::alt());
            for down in [true, false] {
                let (button, modifiers) = (MouseButton::Left, Modifiers::alt());
                window.dispatch_event(
                    if down {
                        PlatformInput::MouseDown(MouseDownEvent {
                            button,
                            position,
                            modifiers,
                            click_count: 1,
                            first_mouse: false,
                        })
                    } else {
                        PlatformInput::MouseUp(MouseUpEvent {
                            button,
                            position,
                            modifiers,
                            click_count: 1,
                        })
                    },
                    cx,
                );
            }
            modifiers(window, cx, Modifiers::default());
        });
        assert_eq!(state(&bar, cx), (None, None), "no tap");
        assert_eq!(*alt_seen.borrow(), vec![true, false], "Alt let go");
    }

    /// If the window gains focus with Alt held, releasing it must not count as
    /// a tap. This can happen after Alt+Tab or a tiling compositor shortcut. A
    /// new tap immediately afterward still counts.
    #[sitka_gpui::test]
    fn alt_held_when_the_window_gains_focus_is_no_tap(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);
        let mut visual = VisualTestContext::from_window(handle, cx);
        visual.deactivate_window();
        act(cx, handle, |window, _| window.activate_window());
        cx.run_until_parked();
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "doc"), Some(true));

        settle_after_focus(cx);
        tap_alt(cx, handle);
        assert_eq!(state(&bar, cx), (Some(0), None));
    }

    /// A drag begun before Alt went down and let go with Alt held (Alt pressed
    /// mid-drag for a column selection) makes Alt's release no tap.
    #[sitka_gpui::test]
    fn a_drag_finished_with_alt_is_no_tap(cx: &mut TestAppContext) {
        let (handle, bar) = open(cx);
        let bounds = cx
            .update_window(handle, |_, window, cx| {
                window.click("notes", cx);
                window.find("notes").bounds()
            })
            .unwrap();
        let (start, end) = (
            bounds.origin + sitka_gpui::point(px(4.), px(4.)),
            bounds.center(),
        );
        act(cx, handle, |window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: start,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            modifiers(window, cx, Modifiers::alt());
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::alt(),
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: end,
                    modifiers: Modifiers::alt(),
                    click_count: 1,
                }),
                cx,
            );
            modifiers(window, cx, Modifiers::default());
        });
        assert_eq!(state(&bar, cx), (None, None));
        assert_eq!(focused(cx, handle, "notes"), Some(true));
    }
}

/// A menu button somewhere in a small window. Its menu has a submenu.
struct Placed {
    left: sitka_gpui::Pixels,
    top: sitka_gpui::Pixels,
    wide: bool,
}
impl Render for Placed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let wide = self.wide;
        div().size_full().pl(self.left).pt(self.top).child(
            Button::new("file")
                .label("File")
                .dropdown_menu(move |menu, window, cx| {
                    menu.min_w(px(130.))
                        .submenu("Share", window, cx, move |menu, _, _| {
                            menu.min_w(if wide { px(300.) } else { px(130.) })
                                .menu("Email", Box::new(Save))
                                .menu("Message", Box::new(Save))
                        })
                        .menu("Rename", Box::new(Save))
                }),
        )
    }
}

type Rects = [sitka_gpui::Bounds<sitka_gpui::Pixels>; 3];

/// Opens the menu in a window of 420 by 260, and returns the bounds of the button, the menu, and the
/// submenu.
fn place_menu(cx: &mut TestAppContext, left: f32, top: f32, wide: bool) -> Rects {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(420.), px(260.))), |_, cx| {
        cx.new(|_| Placed {
            left: px(left),
            top: px(top),
            wide,
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("file", cx);
        window.render_frame(cx);
        let menu = window.find("popup-menu").bounds();
        window.within("popup-menu").hover(0usize, cx);
        window.render_frame(cx);
        window.render_frame(cx);
        [
            window.find("file").bounds(),
            menu,
            window.find("submenu").bounds(),
        ]
    })
    .unwrap()
}

#[sitka_gpui::test]
fn a_menu_opens_above_its_button_without_room_below(cx: &mut TestAppContext) {
    let [button, menu, _] = place_menu(cx, 10., 20., false);
    assert_eq!(menu.top(), button.bottom() + px(4.));
    let [button, menu, _] = place_menu(cx, 10., 210., false);
    assert_eq!(menu.bottom(), button.top() - px(4.));
}

/// The first row of the submenu is beside its item on either side.
#[sitka_gpui::test]
fn a_submenu_opens_where_it_fits(cx: &mut TestAppContext) {
    let [_, menu, submenu] = place_menu(cx, 10., 20., false);
    assert_eq!(submenu.left(), menu.right() + px(4.));
    assert_eq!(submenu.top(), menu.top());

    let [_, menu, submenu] = place_menu(cx, 270., 20., false);
    assert_eq!(submenu.right(), menu.left() - px(4.));
    assert_eq!(submenu.top(), menu.top());

    // It fits on neither side, so it goes to the roomier one and stays in the window.
    let [_, menu, submenu] = place_menu(cx, 10., 20., true);
    assert!(submenu.center().x > menu.center().x);
    assert_eq!(submenu.right(), px(416.));
}

#[sitka_gpui::test]
fn long_text_in_a_popover_wraps_inside_the_window(cx: &mut TestAppContext) {
    struct Help;
    impl Render for Help {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p_4().child(
                Popover::new("help")
                    .default_open(true)
                    .trigger(Button::new("help-button").label("Help"))
                    .child(div().id("text").test_support().child(
                        "A shared page can be opened by anyone who has its link. ".repeat(5),
                    )),
            )
        }
    }
    cx.update(sitka_gpui::init);
    let (handle, _) =
        common::open_window(cx, Some(size(px(480.), px(300.))), |_, cx| cx.new(|_| Help));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let text = window.find("text").bounds();
        assert!(
            text.left() >= px(8.) && text.right() <= px(472.),
            "{text:?}"
        );
        assert!(text.size.height > px(40.), "{text:?}");
    })
    .unwrap();
}

/// The list keeps clear of its control, and the arrow keys still show every option.
#[sitka_gpui::test]
fn a_long_list_fits_in_a_short_window(cx: &mut TestAppContext) {
    type Cities = SearchableVec<SharedString>;
    enum Field {
        Select(Entity<SelectState<Cities>>),
        Combobox(Entity<ComboboxState<Cities>>),
    }
    struct Form {
        field: Field,
        top: Pixels,
    }
    impl Render for Form {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("city")
                .pt(self.top)
                .px_4()
                .child(match &self.field {
                    Field::Select(state) => Select::new(state).into_any_element(),
                    Field::Combobox(state) => Combobox::new(state)
                        .footer(|_, _| div().h(px(24.)).child("Add a city"))
                        .into_any_element(),
                })
        }
    }
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    for kind in ["plain", "searchable", "combobox"] {
        // There's more room below the control, and then above it.
        for top in [60., 190.] {
            let window_size = Some(size(px(260.), px(280.)));
            let (handle, _) = common::open_window(cx, window_size, |window, cx| {
                let cities = (0..30).map(|ix| SharedString::from(format!("City {ix}")));
                let cities = SearchableVec::new(cities.collect::<Vec<_>>());
                let chosen = IndexPath::new(12);
                let field = if kind == "combobox" {
                    Field::Combobox(cx.new(|cx| {
                        ComboboxState::new(cities, vec![chosen], window, cx).searchable(true)
                    }))
                } else {
                    Field::Select(cx.new(|cx| {
                        SelectState::new(cities, Some(chosen), window, cx)
                            .searchable(kind == "searchable")
                    }))
                };
                cx.new(|_| Form {
                    field,
                    top: px(top),
                })
            });
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.press("tab", cx);
                window.press("space", cx);
                for _ in 0..4 {
                    window.render_frame(cx);
                }
                // The control is 32 px high.
                let control = px(top)..px(top + 32.);
                for row in 12..18usize {
                    let id = SharedString::from(format!("list-item-{}", IndexPath::new(row)));
                    let row = window.within("city").find(id).bounds();
                    let fits = if top < 100. {
                        row.top() >= control.end && row.bottom() <= px(272.)
                    } else {
                        row.top() >= px(8.) && row.bottom() <= control.start
                    };
                    assert!(fits, "{kind} at {top}: {row:?} beside {control:?}");
                    window.press("down", cx);
                    window.render_frame(cx);
                    window.render_frame(cx);
                }
            })
            .unwrap();
        }
    }
}

/// There's no room for the list, its search field, and its footer on either side of the control.
#[sitka_gpui::test]
fn a_combobox_shows_a_row_in_a_very_short_window(cx: &mut TestAppContext) {
    struct City(Entity<ComboboxState<SearchableVec<&'static str>>>);
    impl Render for City {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .pt(px(44.))
                .px_4()
                .child(Combobox::new(&self.0).footer(|_, _| div().h(px(24.)).child("Add a city")))
        }
    }
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (handle, _) = common::open_window(cx, Some(size(px(260.), px(120.))), |window, cx| {
        let cities = SearchableVec::new(vec!["Oslo", "Lima", "Quito"]);
        let state = cx.new(|cx| ComboboxState::new(cities, vec![], window, cx).searchable(true));
        cx.new(|_| City(state))
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("tab", cx);
        window.press("space", cx);
        for _ in 0..3 {
            window.render_frame(cx);
        }
        let first = SharedString::from(format!("list-item-{}", IndexPath::new(0)));
        let row = window.find(first).bounds();
        assert!(row.top() >= px(0.) && row.bottom() <= px(120.), "{row:?}");
    })
    .unwrap();
}

/// GPUI allows one hover style for each element, and the kit has its own for an open button.
#[sitka_gpui::test]
fn a_button_that_stays_open_takes_a_hover_style(cx: &mut TestAppContext) {
    struct Panel;
    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().p_4().child(
                Button::new("panel")
                    .label("Panel")
                    .open(true)
                    .hover(|style| style.opacity(0.9)),
            )
        }
    }
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, None, |_, cx| cx.new(|_| Panel));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("panel").visible());
    })
    .unwrap();
}
