//! Tests native input, filtering, selection, and callbacks in searchable
//! controls.
mod common;
use sitka_gpui::component::{
    Disableable, IndexPath, Root,
    command::{Command, CommandGroup, CommandItem, CommandState},
};
use sitka_gpui::test::{TestSupportExt, TestWindowExt};
use sitka_gpui::{
    App, AppContext, Context, Entity, TestAppContext, Window, div, prelude::*, px, size,
};

sitka_gpui::actions!(search_test, [Save]);

struct Palette {
    state: Entity<CommandState>,
    confirmed: Vec<IndexPath>,
    cancellations: usize,
    saves: usize,
    queries: Vec<String>,
}
impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let confirm = cx.entity();
        let cancel = cx.entity();
        let query = cx.entity();
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &Save, _, cx| {
                this.saves += 1;
                cx.notify();
            }))
            .child(
                Command::new(&self.state)
                    .group(
                        CommandGroup::new()
                            .label("Files")
                            .item(CommandItem::new().label("Open"))
                            .item(CommandItem::new().label("Delete").disabled(true))
                            .item(
                                CommandItem::new()
                                    .label("Save")
                                    .keywords(["persist", "保存"])
                                    .action(Box::new(Save)),
                            ),
                    )
                    .empty(|_, _, _| div().id("no-results").test_support().child("No commands"))
                    .on_confirm(move |index, _, cx| {
                        confirm.update(cx, |view, cx| {
                            view.confirmed.push(index);
                            cx.notify();
                        })
                    })
                    .on_cancel(move |_, cx| {
                        cancel.update(cx, |view, cx| {
                            view.cancellations += 1;
                            cx.notify();
                        })
                    })
                    .on_query(move |value, _, cx| {
                        query.update(cx, |view, _| {
                            view.queries.push(value.to_owned());
                        })
                    }),
            )
    }
}
fn palette(cx: &mut TestAppContext) -> (sitka_gpui::WindowHandle<Root>, Entity<Palette>) {
    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let entity = cx.new(|cx| Palette {
            state: cx.new(|cx| CommandState::new(window, cx)),
            confirmed: vec![],
            cancellations: 0,
            saves: 0,
            queries: vec![],
        });
        entity
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).state.clone();
        state.update(cx, |state, cx| state.focus(window, cx));
        window.render_frame(cx);
    })
    .unwrap();
    (window, view)
}

/// A palette whose commands change while it's open, as those of a search on a server do.
struct ChangingPalette {
    state: Entity<CommandState>,
    commands: Vec<&'static str>,
    selected: Vec<usize>,
    confirmed: Vec<&'static str>,
}

impl Render for ChangingPalette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (select, confirm) = (cx.entity(), cx.entity());
        let items = self.commands.iter().copied();
        Command::new(&self.state)
            .items(items.map(|label| CommandItem::new().label(label)))
            .on_select(move |index, _, cx| {
                select.update(cx, |view, _| view.selected.push(index.row));
            })
            .on_confirm(move |index, _, cx| {
                confirm.update(cx, |view, _| view.confirmed.push(view.commands[index.row]));
            })
    }
}

/// Commands with the same label are told apart by their IDs.
#[sitka_gpui::test]
fn an_id_tells_commands_with_the_same_label_apart(cx: &mut TestAppContext) {
    struct Files(Entity<CommandState>, Vec<&'static str>, Vec<&'static str>);

    impl Render for Files {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let view = cx.entity();
            let items = self.1.iter().copied();
            Command::new(&self.0)
                .items(items.map(|path| CommandItem::new().id(path).label("index.ts")))
                .on_confirm(move |index, _, cx| {
                    view.update(cx, |view, _| view.2.push(view.1[index.row]));
                })
        }
    }

    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let state = cx.new(|cx| CommandState::new(window, cx));
        cx.new(|_| Files(state, vec!["src", "tests"], vec![]))
    });
    let press = |cx: &mut TestAppContext, key: &str| {
        cx.update_window(window.into(), |_, window, cx| {
            window.press(key, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).0.clone();
        state.update(cx, |state, cx| state.focus(window, cx));
    })
    .unwrap();
    press(cx, "down");
    view.update(cx, |view, cx| {
        view.1 = vec!["docs", "lib", "src", "tests"];
        cx.notify();
    });
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    press(cx, "enter");
    view.read_with(cx, |view, _| assert_eq!(view.2, ["tests"]));
}

/// Enter runs the command that was highlighted, also when others have arrived above it.
#[sitka_gpui::test]
fn a_command_keeps_the_highlight_when_others_arrive_above_it(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        cx.new(|cx| ChangingPalette {
            state: cx.new(|cx| CommandState::new(window, cx)),
            commands: vec!["Open", "Close", "Save"],
            selected: vec![],
            confirmed: vec![],
        })
    });
    let update = |cx: &mut TestAppContext, act: &dyn Fn(&mut Window, &mut App)| {
        cx.update_window(window.into(), |_, window, cx| {
            act(window, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    };
    let press = |cx: &mut TestAppContext, key: &str| {
        update(cx, &|window, cx| window.press(key, cx));
    };
    let show = |cx: &mut TestAppContext, commands: &[&'static str]| {
        update(cx, &|_, cx| {
            view.update(cx, |view, cx| {
                view.commands = commands.to_vec();
                cx.notify();
            })
        });
    };
    let confirmed = |cx: &mut TestAppContext| view.update(cx, |view, _| view.confirmed.pop());
    let state = view.read_with(cx, |view, _| view.state.clone());
    update(cx, &|window, cx| {
        state.update(cx, |state, cx| state.focus(window, cx))
    });

    // Until the user moves the highlight, it's on the first command.
    show(cx, &["New", "Open", "Close", "Save"]);
    press(cx, "enter");
    assert_eq!(confirmed(cx), Some("New"));

    press(cx, "down");
    press(cx, "down");
    show(cx, &["Undo", "Redo", "New", "Open", "Close", "Save"]);
    press(cx, "enter");
    assert_eq!(confirmed(cx), Some("Close"));
    view.read_with(cx, |view, _| assert_eq!(view.selected, [1, 2, 4]));

    // It goes along when others leave, too.
    show(cx, &["Close", "Save"]);
    press(cx, "enter");
    assert_eq!(confirmed(cx), Some("Close"));

    // The one that takes the place of a command that's gone has the highlight.
    press(cx, "down");
    show(cx, &["Close", "Print"]);
    press(cx, "enter");
    assert_eq!(confirmed(cx), Some("Print"));
}

#[sitka_gpui::test]
fn command_skips_disabled_rows_wraps_and_confirms_original_index(cx: &mut TestAppContext) {
    let (handle, view) = palette(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find(IndexPath::new(0)).selected(), Some(true));
        window.click(IndexPath::new(1), cx);
        window.press("down", cx);
        assert_eq!(window.find(IndexPath::new(2)).selected(), Some(true));
        window.press("down", cx);
        assert_eq!(window.find(IndexPath::new(0)).selected(), Some(true));
        window.press("up", cx);
        assert_eq!(window.find(IndexPath::new(2)).selected(), Some(true));
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).confirmed, vec![IndexPath::new(2)]);
        assert_eq!(view.read(cx).saves, 1);
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.click(IndexPath::new(0), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).confirmed,
            vec![IndexPath::new(2), IndexPath::new(0)]
        )
    });
}

#[sitka_gpui::test]
fn command_searches_unicode_keywords_and_escape_clears_before_cancel(cx: &mut TestAppContext) {
    let (handle, view) = palette(cx);
    cx.update_window(handle.into(), |_, window, cx| window.input("保存", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(IndexPath::new(0)).is_none());
        assert_eq!(window.find(IndexPath::new(2)).selected(), Some(true));
        assert_eq!(view.read(cx).state.read(cx).matched_count(), 1);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).confirmed, vec![IndexPath::new(2)]);
        assert_eq!(view.read(cx).saves, 1);
    });
    cx.update_window(handle.into(), |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).state.read(cx).query(cx), "");
        assert_eq!(view.read(cx).cancellations, 0);
        assert!(window.find(IndexPath::new(0)).visible());
        window.press("escape", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(view.read(cx).cancellations, 1);
        assert!(view.read(cx).queries.iter().any(|query| query == "保存"));
    });
}

/// Home and End belong to the text of the search field. A palette without one goes to its ends.
#[sitka_gpui::test]
fn home_and_end_go_to_the_ends_of_a_command_without_a_search_field(cx: &mut TestAppContext) {
    struct Actions(Entity<CommandState>, bool);
    impl Render for Actions {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let items = ["Off", "Copy", "Paste", "Delete", "Off"];
            let item = |label| CommandItem::new().label(label).disabled(label == "Off");
            Command::new(&self.0)
                .searchable(self.1)
                .items(items.map(item))
        }
    }

    cx.update(sitka_gpui::init);
    for (searchable, end, home) in [(false, 3, 1), (true, 1, 1)] {
        let (handle, view) = common::open_window(cx, None, |window, cx| {
            cx.new(|cx| Actions(cx.new(|cx| CommandState::new(window, cx)), searchable))
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let state = view.read(cx).0.clone();
            state.update(cx, |state, cx| state.focus(window, cx));
            window.render_frame(cx);
            for (key, expected) in [("end", end), ("home", home)] {
                window.press(key, cx);
                let selected = state.read(cx).selected_index();
                assert_eq!(
                    selected,
                    Some(IndexPath::new(expected)),
                    "{key}, {searchable}"
                );
            }
        })
        .unwrap();
    }
}

/// A person without the letters of a language on the keyboard finds its names too.
#[sitka_gpui::test]
fn a_command_is_found_without_its_accents(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, view) = common::open_window(cx, None, |window, cx| {
        cx.new(|cx| ChangingPalette {
            state: cx.new(|cx| CommandState::new(window, cx)),
            commands: vec!["Rio", "São Paulo", "Tromsø"],
            selected: vec![],
            confirmed: vec![],
        })
    });
    for (query, found) in [("sao", "São Paulo"), ("TROMSO", "Tromsø")] {
        let state = view.read_with(cx, |view, _| view.state.clone());
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            state.update(cx, |state, cx| {
                state.focus(window, cx);
                state.set_query(query, window, cx);
            });
            window.render_frame(cx);
            assert_eq!(state.read(cx).matched_count(), 1, "{query}");
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.confirmed.last(), Some(&found), "{query}");
        });
    }
}

#[sitka_gpui::test]
fn command_empty_and_disabled_only_results_cannot_confirm(cx: &mut TestAppContext) {
    let (handle, view) = palette(cx);
    for query in ["missing", "Delete"] {
        cx.update_window(handle.into(), |_, window, cx| window.input(query, cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(view.read(cx).state.read(cx).selected_index(), None);
            if query == "missing" {
                assert!(window.find("no-results").visible());
            } else {
                window.click(IndexPath::new(1), cx);
            }
            window.press("down", cx);
            window.press("enter", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update(|cx| assert!(view.read(cx).confirmed.is_empty()));
        cx.update_window(handle.into(), |_, window, cx| window.press("escape", cx))
            .unwrap();
        cx.run_until_parked();
    }
}

use sitka_gpui::component::{
    combobox::{Combobox, ComboboxEvent, ComboboxState},
    searchable_list::SearchableVec,
};
use sitka_gpui::test::TestAppContextExt;
use std::time::Duration;

type LanguageState = ComboboxState<SearchableVec<&'static str>>;
struct Languages {
    state: Entity<LanguageState>,
    disabled: bool,
    changes: Vec<Vec<&'static str>>,
    confirmations: Vec<Vec<&'static str>>,
    _subscription: sitka_gpui::Subscription,
}
impl Render for Languages {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().p_4().child(
            div()
                .id("language-field")
                .test_support()
                .w_64()
                .h_10()
                .child(
                    Combobox::new(&self.state)
                        .disabled(self.disabled)
                        .cleanable(true)
                        .empty(|_, _| {
                            div()
                                .id("no-languages")
                                .test_support()
                                .child("No languages")
                        }),
                ),
        )
    }
}
fn languages(
    cx: &mut TestAppContext,
    multiple: bool,
    disabled: bool,
) -> (sitka_gpui::WindowHandle<Root>, Entity<Languages>) {
    cx.update(sitka_gpui::init);
    let (handle, view) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        let entity = cx.new(|cx| {
            let state = cx.new(|cx| {
                ComboboxState::new(
                    SearchableVec::new(vec!["Rust", "Go", "中文"]),
                    vec![],
                    window,
                    cx,
                )
                .multiple(multiple)
                .searchable(true)
            });
            let subscription =
                cx.subscribe(&state, |this: &mut Languages, _, event, _| match event {
                    ComboboxEvent::Change(values) => this.changes.push(values.clone()),
                    ComboboxEvent::Confirm(values) => this.confirmations.push(values.clone()),
                });
            Languages {
                state,
                disabled,
                changes: vec![],
                confirmations: vec![],
                _subscription: subscription,
            }
        });
        entity
    });
    (handle, view)
}

#[sitka_gpui::test]
async fn combobox_filters_and_commits_single_selection(cx: &mut TestAppContext) {
    let (handle, view) = languages(cx, false, false);
    let id = cx.update(|cx| ("multi-combo-box", view.read(cx).state.entity_id()));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id).expanded(), Some(false));
        window.click("language-field", cx);
        assert_eq!(window.find(id).expanded(), Some(true));
        window.input("中文", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).state.read(cx).query(cx), "中文");
        window.press("enter", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.find(id).expanded() == Some(false)
    })
    .await;
    cx.update_window(handle.into(), |_, window, _| {
        assert_eq!(window.find(id).focused(), Some(true));
    })
    .unwrap();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.state.read(cx).selected_value(), Some("中文"));
        assert_eq!(view.changes, vec![vec!["中文"]]);
        assert_eq!(view.confirmations, vec![vec!["中文"]]);
    });
}

#[sitka_gpui::test]
async fn combobox_multiple_selection_toggles_and_confirms_on_escape(cx: &mut TestAppContext) {
    let (handle, view) = languages(cx, true, false);
    let id = cx.update(|cx| ("multi-combo-box", view.read(cx).state.entity_id()));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("language-field", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find(id).expanded(), Some(true));
        assert_eq!(view.read(cx).state.read(cx).selected_values(), vec!["Rust"]);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(
            view.read(cx).state.read(cx).selected_values(),
            vec!["Rust", "Go"]
        );
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| window.press("escape", cx))
        .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.find(id).expanded() == Some(false)
    })
    .await;
    cx.update_window(handle.into(), |_, window, _| {
        assert_eq!(window.find(id).focused(), Some(true));
    })
    .unwrap();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(
            view.changes,
            vec![vec!["Rust"], vec!["Rust", "Go"], vec!["Rust"]]
        );
        assert_eq!(view.confirmations, vec![vec!["Rust"]]);
        assert_eq!(view.state.read(cx).selected_values(), vec!["Rust"]);
    });
}

#[sitka_gpui::test]
fn disabled_combobox_rejects_opening_and_emits_no_selection(cx: &mut TestAppContext) {
    let (handle, view) = languages(cx, false, true);
    let id = cx.update(|cx| ("multi-combo-box", view.read(cx).state.entity_id()));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("language-field", cx);
        window.press("down", cx);
        window.press("enter", cx);
        assert_eq!(window.find(id).expanded(), Some(false));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.state.read(cx).selected_values().is_empty());
        assert!(view.changes.is_empty());
        assert!(view.confirmations.is_empty());
    });
}

#[sitka_gpui::test]
async fn combobox_empty_search_cannot_select_and_can_recover(cx: &mut TestAppContext) {
    let (handle, view) = languages(cx, false, false);
    let id = cx.update(|cx| ("multi-combo-box", view.read(cx).state.entity_id()));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("language-field", cx);
        window.input("missing", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("no-languages").is_some()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(window.find("no-languages").visible());
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(view.read(cx).state.read(cx).selected_values().is_empty());
        assert!(view.read(cx).changes.is_empty());
        assert!(view.read(cx).confirmations.is_empty());
        assert_eq!(window.find(id).expanded(), Some(true));
        window.press("secondary-a", cx);
        window.input("Go", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_secs(1), |window, _| {
        window.try_find("no-languages").is_none()
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        // An empty result clears the list cursor; navigate to the recovered row.
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert_eq!(view.state.read(cx).selected_value(), Some("Go"));
        assert_eq!(view.changes, vec![vec!["Go"]]);
        assert_eq!(view.confirmations, vec![vec!["Go"]]);
    });
}

#[sitka_gpui::test]
fn combobox_clear_button_updates_selection_without_reopening(cx: &mut TestAppContext) {
    let (handle, view) = languages(cx, false, false);
    let id = cx.update(|cx| ("multi-combo-box", view.read(cx).state.entity_id()));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("language-field", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).state.read(cx).selected_value(), Some("Rust"));
        window.click("clean", cx);
        assert_eq!(window.find(id).expanded(), Some(false));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        assert!(view.state.read(cx).selected_values().is_empty());
        assert_eq!(view.changes, vec![vec!["Rust"], vec![]]);
        assert_eq!(view.confirmations, vec![vec!["Rust"]]);
    });
}
