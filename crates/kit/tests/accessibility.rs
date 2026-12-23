//! What screen readers get of the kit's popups.

mod common;

use sitka_gpui::component::{
    IconName, IndexPath, WindowExt as _,
    button::{Button, Toggle},
    combobox::{Combobox, ComboboxState},
    command::{Command, CommandGroup, CommandItem, CommandState},
    menu::{AppMenuBar, ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
    popover::Popover,
    select::{SearchableVec, Select, SelectState},
};
use sitka_gpui::test::{TestSupportExt as _, TestWindowExt as _};
use sitka_gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, FocusHandle, Render, Role,
    SharedString, TestAppContext, Window, div, prelude::*, px, size,
};

struct Scene {
    focus: FocusHandle,
    content: Box<dyn Fn(&mut Window, &mut App) -> AnyElement>,
}

impl Render for Scene {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .child((self.content)(window, cx))
    }
}

fn open<F: Fn(&mut Window, &mut App) -> AnyElement + 'static>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> F,
) -> AnyWindowHandle {
    cx.update(sitka_gpui::init);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (handle, _) = common::open_window(cx, Some(size(px(600.), px(500.))), |window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let content = Box::new(build(window, cx));
        cx.new(|_| Scene { focus, content })
    });
    draw(cx, handle.into());
    handle.into()
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }
}

fn act(cx: &mut TestAppContext, window: AnyWindowHandle, act: impl FnOnce(&mut Window, &mut App)) {
    cx.update_window(window, |_, window, cx| act(window, cx))
        .unwrap();
    draw(cx, window);
}

#[sitka_gpui::test]
fn a_dialog_takes_its_name_from_its_title(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| |_, _| div().into_any_element());
    act(cx, window, |window, cx| {
        window.open_alert_dialog(cx, |alert, _, _| {
            alert
                .title("Delete the folder?")
                .description("Its 12 files are deleted too.")
        });
    });
    act(cx, window, |window, _| {
        let dialog = window.find("dialog-0");
        assert_eq!(dialog.role(), Some(Role::AlertDialog));
        assert_eq!(dialog.label(), Some("Delete the folder?"));
    });

    act(cx, window, |window, cx| {
        window.close_dialog(cx);
        window.open_dialog(cx, |dialog, _, _| {
            dialog
                .title(div().child("Settings"))
                .accessibility_label("Settings")
        });
    });
    act(cx, window, |window, _| {
        let dialog = window.find("dialog-0");
        assert_eq!(dialog.role(), Some(Role::Dialog));
        assert_eq!(dialog.label(), Some("Settings"));
    });
}

#[sitka_gpui::test]
fn a_trigger_says_whether_its_popup_is_open(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| {
        |_, _| {
            div()
                .p_4()
                .child(
                    Popover::new("share")
                        .trigger(Button::new("share-button").label("Share"))
                        .child("Anyone with the link"),
                )
                .child(Button::new("save").label("Save"))
                .into_any_element()
        }
    });
    let expanded = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(window, |_, window, _| window.find(id).expanded())
            .unwrap()
    };
    assert_eq!(expanded(cx, "share-button"), Some(false));
    assert_eq!(expanded(cx, "save"), None);
    act(cx, window, |window, cx| window.click("share-button", cx));
    assert_eq!(expanded(cx, "share-button"), Some(true));
}

#[sitka_gpui::test]
fn a_menu_reports_its_name_and_what_its_rows_are(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| {
        |_, _| {
            // The button has no text, so its tooltip is its name.
            Button::new("more")
                .icon(IconName::Ellipsis)
                .tooltip("More")
                .dropdown_menu(|menu, window, cx| {
                    menu.label("Page")
                        .item(PopupMenuItem::new("Pinned").checked(true))
                        .item(PopupMenuItem::new("Archived").checked(false))
                        .separator()
                        .item(PopupMenuItem::new("Copy link"))
                        .submenu("Export", window, cx, |menu, _, _| {
                            menu.item(PopupMenuItem::new("As text"))
                        })
                })
                .into_any_element()
        }
    });
    act(cx, window, |window, cx| window.click("more", cx));
    act(cx, window, |window, _| {
        assert_eq!(window.find("more").label(), Some("More"));
        assert_eq!(window.find("more").expanded(), Some(true));
        let menu = window.find("popup-menu");
        assert_eq!(
            (menu.role(), menu.label()),
            (Some(Role::Menu), Some("More"))
        );

        let menu = window.within("popup-menu");
        let row = |ix: usize| {
            let row = menu.find(ix);
            let place = row.position_in_set().zip(row.size_of_set());
            (row.role(), row.checked(), row.expanded(), place)
        };
        let checkbox = Some(Role::MenuItemCheckBox);
        assert_eq!(row(0), (Some(Role::Label), None, None, None));
        assert_eq!(row(1), (checkbox, Some(true), None, Some((1, 4))));
        assert_eq!(row(2), (checkbox, Some(false), None, Some((2, 4))));
        assert_eq!(row(3), (None, None, None, None));
        let item = Some(Role::MenuItem);
        assert_eq!(row(4), (item, None, None, Some((3, 4))));
        assert_eq!(row(5), (item, None, Some(false), Some((4, 4))));
    });
    act(cx, window, |window, cx| {
        window.press("up", cx);
        window.press("right", cx);
    });
    act(cx, window, |window, _| {
        // The highlighted row has the focus for a screen reader, and isn't "selected". With a submenu
        // open, that's the row in there.
        let row = window.find(5usize);
        assert_eq!((row.expanded(), row.active()), (Some(true), false));
        assert_eq!(row.selected(), None);
        let submenu = window.within("submenu");
        assert_eq!(submenu.find("popup-menu").label(), Some("Export"));
        assert!(submenu.find(0usize).active());
    });
}

/// A menu that opens with a right click has a name, and all its rows are there when only some are in sight.
#[sitka_gpui::test]
fn a_context_menu_and_a_menu_bar_have_names(cx: &mut TestAppContext) {
    let window =
        open(cx, |_, cx| {
            cx.set_menus(vec![sitka_gpui::Menu {
                name: "File".into(),
                items: vec![],
                disabled: false,
            }]);
            let bar = AppMenuBar::new(cx);
            move |_, _| {
                div()
                    .size_full()
                    .child(div().h_8().child(bar.clone()))
                    .child(div().id("page").test_support().size_full().context_menu(
                        |menu, _, _| {
                            let menu = menu.scrollable(true).max_h(px(100.));
                            (0..30).fold(menu, |menu, ix| {
                                menu.item(PopupMenuItem::new(format!("Item {ix}")))
                            })
                        },
                    ))
                    .into_any_element()
            }
        });
    act(cx, window, |window, _| {
        let bar = window.find("app-menu-bar");
        assert_eq!(
            (bar.role(), bar.label()),
            (Some(Role::MenuBar), Some("Application"))
        );
    });
    act(cx, window, |window, cx| window.right_click("page", cx));
    act(cx, window, |window, _| {
        assert_eq!(window.find("popup-menu").label(), Some("Context"));
        let mut rows = sitka_gpui::base::test_support::snapshots(window);
        rows.retain(|row| row.role() == Some(Role::MenuItem) && row.size_of_set() == Some(30));
        assert_eq!(rows.len(), 30);
    });
}

#[sitka_gpui::test]
fn a_toggle_takes_its_name_from_its_label(cx: &mut TestAppContext) {
    let window = open(cx, |_, _| {
        |_, _| {
            let bold = Toggle::new("bold").label("Bold").tooltip("Ctrl+B");
            bold.into_any_element()
        }
    });
    act(cx, window, |window, _| {
        assert_eq!(window.find("bold").label(), Some("Bold"));
    });
}

#[sitka_gpui::test]
fn a_select_says_which_option_is_chosen(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let options = SearchableVec::new(vec!["Small", "Large"]);
        let state = cx.new(|cx| SelectState::new(options, Some(Default::default()), window, cx));
        move |_, _| Select::new(&state).id("size").into_any_element()
    });
    act(cx, window, |window, cx| {
        window.within("size").click("input", cx)
    });
    act(cx, window, |window, cx| window.press("down", cx));
    act(cx, window, |window, _| {
        let select = window.within("size");
        let row = |ix: usize| {
            let id = SharedString::from(format!("list-item-{}", IndexPath::new(ix)));
            let row = select.find(id);
            let label = row.label().map(ToOwned::to_owned);
            (label.unwrap_or_default(), row.checked(), row.selected())
        };
        // The highlight moved on, and nothing else is chosen yet.
        assert_eq!(row(0), ("Small".into(), Some(true), Some(false)));
        assert_eq!(row(1), ("Large".into(), Some(false), Some(true)));
    });
}

#[sitka_gpui::test]
fn a_combobox_has_a_name_and_a_value(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let combobox = |chosen: &[usize], window: &mut Window, cx: &mut App| {
            let options = SearchableVec::new(vec!["Small", "Medium", "Large"]);
            let chosen = chosen.iter().copied().map(IndexPath::new).collect();
            cx.new(|cx| {
                ComboboxState::new(options, chosen, window, cx)
                    .multiple(true)
                    .searchable(true)
            })
        };
        let (sizes, colors) = (combobox(&[0, 2], window, cx), combobox(&[], window, cx));
        move |_, _| {
            div()
                .child(
                    Combobox::new(&sizes)
                        .id("sizes")
                        .cleanable(true)
                        .accessibility_label("Sizes")
                        .search_placeholder("Search sizes"),
                )
                .child(Combobox::new(&colors).id("colors").placeholder("Any color"))
                .into_any_element()
        }
    });
    act(cx, window, |window, _| {
        let sizes = window.find("sizes");
        assert_eq!(sizes.role(), Some(Role::ComboBox));
        assert_eq!(sizes.label(), Some("Sizes"));
        assert_eq!(sizes.value(), Some("Small, Large"));
        let clear = window.within("sizes").find("clean");
        assert_eq!(clear.label(), Some("Clear"));
        // Without a name, only the value is there, and it says what shows.
        let colors = window.find("colors");
        assert_eq!(colors.label(), None);
        assert_eq!(colors.value(), Some("Any color"));
    });
    act(cx, window, |window, cx| {
        window.within("sizes").click("input", cx)
    });
    act(cx, window, |window, _| {
        let all = sitka_gpui::base::test_support::snapshots(window);
        let named = |role: Role| {
            let found = all.iter().filter(|element| element.role() == Some(role));
            found.map(|element| element.label()).collect::<Vec<_>>()
        };
        assert_eq!(named(Role::TextInput), [Some("Search sizes")]);
        assert_eq!(named(Role::List), [Some("Sizes")]);
        let mut rows = named(Role::ListItem);
        rows.sort();
        assert_eq!(rows, [Some("Large"), Some("Medium"), Some("Small")]);
    });
}

#[sitka_gpui::test]
fn a_command_says_what_its_rows_are(cx: &mut TestAppContext) {
    let window = open(cx, |window, cx| {
        let state = cx.new(|cx| CommandState::new(window, cx));
        move |_, _| {
            Command::new(&state)
                .accessibility_label("Commands")
                .group(
                    CommandGroup::new()
                        .label("View")
                        .item(CommandItem::new().label("Zoom in"))
                        .item(CommandItem::new().label("Line numbers").checked(true))
                        .item(CommandItem::new().label("Word wrap").checked(false)),
                )
                .into_any_element()
        }
    });
    act(cx, window, |window, _| {
        let all = sitka_gpui::base::test_support::snapshots(window);
        let list = all.iter().find(|one| one.role() == Some(Role::ListBox));
        assert_eq!(list.unwrap().label(), Some("Commands"));
        let mut rows = (all.iter())
            .filter(|one| one.role() == Some(Role::ListBoxOption))
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| row.bounds().top());
        let says = |row: &&sitka_gpui::test::ElementSnapshot| {
            (row.label().map(str::to_owned), row.checked())
        };
        assert_eq!(
            rows.iter().map(says).collect::<Vec<_>>(),
            [
                (Some("Zoom in".into()), None),
                (Some("Line numbers".into()), Some(true)),
                (Some("Word wrap".into()), Some(false)),
            ]
        );
    });
}
