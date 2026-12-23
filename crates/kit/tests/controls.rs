mod common;
use sitka_gpui::component::{
    ActiveTheme as _, Disableable, IndexPath,
    button::Button,
    checkbox::Checkbox,
    progress::{Progress, ProgressCircle, ProgressSegment, UsageBar},
    radio::{Radio, RadioGroup},
    select::{SearchableVec, Select, SelectEvent, SelectState},
    switch::Switch,
    tab::{Tab, TabBar},
};
use sitka_gpui::test::{TestAppContextExt, TestWindowExt};
use sitka_gpui::{
    AnyWindowHandle, AppContext, Context, Entity, InputEvent as _, KeyDownEvent, KeyUpEvent,
    Keystroke, TestAppContext, Window, base::test_support::snapshots, div, prelude::*, px, size,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

struct Form {
    agreed: bool,
    notifications: bool,
    tab: usize,
    language: Entity<SelectState<SearchableVec<&'static str>>>,
}
impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                Checkbox::new("agree")
                    .label("Agree")
                    .checked(self.agreed)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.agreed = *checked;
                        cx.notify();
                    })),
            )
            .child(
                Switch::new("notifications")
                    .checked(self.notifications)
                    .on_change(cx.listener(|this, checked, _, cx| {
                        this.notifications = *checked;
                        cx.notify();
                    })),
            )
            .child(
                Checkbox::new("locked")
                    .label("Locked")
                    .checked(true)
                    .disabled(true),
            )
            .child(
                TabBar::new("settings-tabs")
                    .selected_index(self.tab)
                    .children([Tab::new().label("General"), Tab::new().label("Advanced")])
                    .on_click(cx.listener(|this, index, _, cx| {
                        this.tab = *index;
                        cx.notify();
                    })),
            )
            .child(
                Select::new(&self.language)
                    .id("language")
                    .title_prefix("Language: ")
                    .w(px(240.)),
            )
    }
}

#[sitka_gpui::test]
fn checkbox_switch_and_tabs_report_controlled_state(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(600.))), |window, cx| {
        cx.new(|cx| Form {
            agreed: false,
            notifications: false,
            tab: 0,
            language: cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(vec!["Rust", "Go"]),
                    Some(IndexPath::new(0)),
                    window,
                    cx,
                )
            }),
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let before = window.find("agree");
        assert_eq!(before.checked(), Some(false));
        window.click("agree", cx);
        assert_eq!(window.find("agree").checked(), Some(true));
        assert_eq!(
            before.checked(),
            Some(false),
            "an owned snapshot remains a record of its original frame"
        );
        window.click("notifications", cx);
        assert_eq!(window.find("notifications").checked(), Some(true));
        window.click("notifications", cx);
        assert_eq!(window.find("notifications").checked(), Some(false));
        window.click("locked", cx);
        assert_eq!(window.find("locked").disabled(), None);
        assert_eq!(window.find("locked").checked(), Some(true));
        assert_eq!(
            window.within("settings-tabs").find(0usize).selected(),
            Some(true)
        );
        window.within("settings-tabs").click(1usize, cx);
        assert_eq!(
            window.within("settings-tabs").find(0usize).selected(),
            Some(false)
        );
        assert_eq!(
            window.within("settings-tabs").find(1usize).selected(),
            Some(true)
        );
    })
    .unwrap();
}

#[sitka_gpui::test]
async fn select_reports_value_and_keyboard_open_state(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(600.))), |window, cx| {
        cx.new(|cx| Form {
            agreed: false,
            notifications: false,
            tab: 0,
            language: cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(vec!["Rust", "Go"]),
                    Some(IndexPath::new(0)),
                    window,
                    cx,
                )
            }),
        })
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("language").value(), Some("Language: Rust"));
        assert_eq!(window.find("language").expanded(), Some(false));
        window.within("language").click("input", cx);
        assert_eq!(window.find("language").expanded(), Some(true));
        window.press("escape", cx);
        assert_eq!(window.find("language").expanded(), Some(false));
        window.within("language").click("input", cx);
        window.press("down", cx);
        window.press("enter", cx);
    })
    .unwrap();
    // Select commits through defer_in after the dispatch callback returns.
    cx.wait_for(handle.into(), Duration::from_millis(100), |window, _| {
        window.find("language").expanded() == Some(false)
            && window.find("language").value() == Some("Language: Go")
    })
    .await;
}

#[sitka_gpui::test]
fn select_emits_one_dismiss_event_for_each_open_to_closed_transition(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    for searchable in [false, true] {
        let (handle, handle_content) =
            common::open_window(cx, Some(size(px(640.), px(600.))), |window, cx| {
                cx.new(|cx| Form {
                    agreed: false,
                    notifications: false,
                    tab: 0,
                    language: cx.new(|cx| {
                        SelectState::new(
                            SearchableVec::new(vec!["Rust", "Go"]),
                            Some(IndexPath::new(0)),
                            window,
                            cx,
                        )
                        .searchable(searchable)
                    }),
                })
            });
        let language = common::update_content(handle, &handle_content, cx, |form, _, _| {
            form.language.clone()
        })
        .unwrap();
        cx.update_window(handle.into(), |_, window, _| window.activate_window())
            .unwrap();
        cx.run_until_parked();
        let events = Rc::new(RefCell::new(Vec::new()));
        let _subscriptions = cx.update(|cx| {
            let dismissed = events.clone();
            let confirmed = events.clone();
            [
                cx.subscribe(&language, move |_, _: &sitka_gpui::DismissEvent, _| {
                    dismissed.borrow_mut().push("dismiss");
                }),
                cx.subscribe(
                    &language,
                    move |_, _: &SelectEvent<SearchableVec<&str>>, _| {
                        confirmed.borrow_mut().push("confirm");
                    },
                ),
            ]
        });

        for close in ["escape", "outside", "blur", "confirm"] {
            events.borrow_mut().clear();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.within("language").click("input", cx);
                assert_eq!(window.find("language").expanded(), Some(true));
            })
            .unwrap();
            cx.run_until_parked();
            assert!(events.borrow().is_empty(), "opening must not dismiss");

            cx.update_window(handle.into(), |_, window, cx| {
                match close {
                    "escape" => window.press("escape", cx),
                    "outside" => window.click("agree", cx),
                    "blur" => window.blur(cx),
                    "confirm" => window.press("enter", cx),
                    _ => unreachable!(),
                }
                window.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(
                    window.find("language").expanded(),
                    Some(false),
                    "{close}, searchable={searchable}"
                );
                // Follow-up Escape and blur notifications must not dismiss twice.
                language.update(cx, |language, cx| language.focus(window, cx));
                window.press("escape", cx);
                window.blur(cx);
                window.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
            let expected = if close == "confirm" {
                vec!["confirm", "dismiss"]
            } else {
                vec!["dismiss"]
            };
            assert_eq!(
                *events.borrow(),
                expected,
                "{close}, searchable={searchable}"
            );
        }
    }
}

struct HoverHelp;
impl Render for HoverHelp {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        use sitka_gpui::component::{button::Button, hover_card::HoverCard};
        use sitka_gpui::test::TestSupportExt as _;
        div().size_full().flex().flex_col().gap_8().children([
            HoverCard::new("help")
                .open_delay(Duration::from_millis(30))
                .close_delay(Duration::from_millis(20))
                .trigger(Button::new("help-trigger").label("Help"))
                .content(|_, _, _| {
                    div()
                        .id("help-content")
                        .test_support()
                        .aria_label("Explanation")
                        .w(px(100.))
                        .h(px(40.))
                        .child("Explanation")
                })
                .into_any_element(),
            Button::new("away")
                .label("Away")
                .absolute()
                .bottom_0()
                .right_0()
                .into_any_element(),
        ])
    }
}

#[sitka_gpui::test]
async fn real_hover_card_opens_and_closes_after_pointer_delays(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |_window, cx| {
        let view = cx.new(|_| HoverHelp);
        view
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("help-content").is_none());
        window.hover("help-trigger", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_millis(100), |window, _| {
        window
            .try_find("help-content")
            .is_some_and(|snapshot| snapshot.visible())
    })
    .await;
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(window.find("help-content").label(), Some("Explanation"));
        window.hover("away", cx);
    })
    .unwrap();
    cx.wait_for(handle.into(), Duration::from_millis(100), |window, _| {
        window.try_find("help-content").is_none()
    })
    .await;
}

struct DisconnectedCheckbox;
impl Render for DisconnectedCheckbox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Deliberate application defect: activation never updates the owner.
        Checkbox::new("agree").label("Agree").checked(false)
    }
}

#[sitka_gpui::test]
fn checkbox_click_cannot_fabricate_a_successful_state_change(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, None, |_, cx| cx.new(|_| DisconnectedCheckbox));
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("agree", cx);
        assert_eq!(window.find("agree").checked(), Some(false));
        window.press("space", cx);
        assert_eq!(window.find("agree").checked(), Some(false));
    })
    .unwrap();
}

struct SearchableLanguageForm {
    language: Entity<SelectState<SearchableVec<&'static str>>>,
}
impl Render for SearchableLanguageForm {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Select::new(&self.language).id("language").w(px(240.)))
    }
}

fn open_searchable_language(cx: &mut TestAppContext) -> AnyWindowHandle {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(640.), px(480.))), |window, cx| {
        cx.new(|cx| {
            let items = SearchableVec::new(vec!["Dutch", "English", "French", "Hungarian"]);
            SearchableLanguageForm {
                language: cx.new(|cx| {
                    SelectState::new(items, Some(IndexPath::new(1)), window, cx).searchable(true)
                }),
            }
        })
    });
    handle.into()
}

async fn wait_select_closed(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.wait_for(handle, Duration::from_millis(500), |window, _| {
        window.find("language").expanded() == Some(false)
    })
    .await;
}

fn select_value(cx: &mut TestAppContext, handle: AnyWindowHandle) -> Option<String> {
    cx.update_window(handle, |_, window, _| {
        window.find("language").value().map(str::to_owned)
    })
    .unwrap()
}

/// Opens the menu and types the query. The list filters in a task.
fn search_language(cx: &mut TestAppContext, handle: AnyWindowHandle, query: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.within("language").click("input", cx);
        if !query.is_empty() {
            window.input(query, cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
}

fn press_language_keys(cx: &mut TestAppContext, handle: AnyWindowHandle, keys: &[&str]) {
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        for key in keys {
            window.press(key, cx);
        }
    })
    .unwrap();
}

#[sitka_gpui::test]
async fn searchable_select_next_open_after_cancel_shows_all_items(cx: &mut TestAppContext) {
    let handle = open_searchable_language(cx);

    search_language(cx, handle, "hun");
    press_language_keys(cx, handle, &["escape"]);
    wait_select_closed(cx, handle).await;

    // With an empty query, Down moves from English to French.
    search_language(cx, handle, "");
    press_language_keys(cx, handle, &["down", "enter"]);
    wait_select_closed(cx, handle).await;
    assert_eq!(select_value(cx, handle).as_deref(), Some("French"));
}

#[sitka_gpui::test]
async fn searchable_select_next_open_after_confirm_shows_all_items(cx: &mut TestAppContext) {
    let handle = open_searchable_language(cx);

    search_language(cx, handle, "hun");
    press_language_keys(cx, handle, &["enter"]);
    wait_select_closed(cx, handle).await;
    assert_eq!(select_value(cx, handle).as_deref(), Some("Hungarian"));

    // With an empty query, Up moves from Hungarian to French.
    search_language(cx, handle, "");
    press_language_keys(cx, handle, &["up", "enter"]);
    wait_select_closed(cx, handle).await;
    assert_eq!(select_value(cx, handle).as_deref(), Some("French"));
}

struct Plans {
    group_disabled: bool,
    selected: Option<usize>,
}
impl Render for Plans {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        RadioGroup::vertical("plan")
            .disabled(self.group_disabled)
            .selected_index(self.selected)
            .child(Radio::new("free").label("Free"))
            .child(Radio::new("pro").label("Pro").disabled(true))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.selected = Some(*ix);
                cx.notify();
            }))
    }
}

#[sitka_gpui::test]
fn radio_group_keeps_a_disabled_item_disabled(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, Some(size(px(320.), px(240.))), |_, cx| {
        cx.new(|_| Plans {
            group_disabled: false,
            selected: None,
        })
    });
    let selected = |cx: &mut TestAppContext| view.read_with(cx, |view, _| view.selected);

    cx.update_window(window.into(), |_, window, cx| {
        window.within("plan").click(1usize, cx)
    })
    .unwrap();
    assert_eq!(
        selected(cx),
        None,
        "a disabled item inside an enabled group"
    );

    cx.update_window(window.into(), |_, window, cx| {
        window.within("plan").click(0usize, cx)
    })
    .unwrap();
    assert_eq!(selected(cx), Some(0));

    // A disabled group still disables every item.
    view.update(cx, |view, cx| {
        view.group_disabled = true;
        view.selected = None;
        cx.notify();
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.within("plan").click(0usize, cx);
    })
    .unwrap();
    assert_eq!(
        selected(cx),
        None,
        "an enabled item inside a disabled group"
    );
}

/// A RadioGroup is one Tab stop, and the arrows choose, as in browsers.
#[sitka_gpui::test]
fn the_arrows_choose_in_a_radio_group(cx: &mut TestAppContext) {
    struct Sizes {
        selected: Option<usize>,
        changes: Vec<usize>,
    }
    impl Render for Sizes {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let sizes = ["Small", "Medium", "Large", "Huge"].map(Radio::from);
            let sizes = (sizes.into_iter().enumerate()).map(|(ix, size)| size.disabled(ix == 1));
            div()
                .child(Button::new("before").label("Before"))
                .child(
                    RadioGroup::vertical("size")
                        .children(sizes)
                        .selected_index(self.selected)
                        .on_change(cx.listener(|this, ix: &usize, _, cx| {
                            this.selected = Some(*ix);
                            this.changes.push(*ix);
                            cx.notify();
                        })),
                )
                .child(Button::new("after").label("After"))
        }
    }

    cx.update(sitka_gpui::init);
    let (window, view) = common::open_window(cx, Some(size(px(320.), px(240.))), |_, cx| {
        cx.new(|_| Sizes {
            selected: None,
            changes: vec![],
        })
    });
    let key = |cx: &mut TestAppContext, key: &str, is_held: bool| {
        cx.update_window(window.into(), |_, window, cx| {
            let keystroke = Keystroke::parse(key).unwrap();
            let down = KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held,
                prefer_character_input: false,
            };
            window.dispatch_event(down.to_platform_input(), cx);
            if !is_held {
                window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
            }
            window.render_frame(cx);
        })
        .unwrap();
    };
    let changes =
        |cx: &mut TestAppContext| view.update(cx, |view, _| std::mem::take(&mut view.changes));
    let focused = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, _| {
            let all = snapshots(window);
            let focused = all.iter().find(|element| element.focused() == Some(true));
            focused.and_then(|element| element.label().map(str::to_owned))
        })
        .unwrap()
    };
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();

    // Tab reaches the first radio, since none is chosen, and the next Tab leaves the group.
    key(cx, "tab", false);
    key(cx, "tab", false);
    assert_eq!(focused(cx).as_deref(), Some("Small"));
    key(cx, "tab", false);
    assert_eq!(focused(cx).as_deref(), Some("After"));
    key(cx, "shift-tab", false);
    assert!(changes(cx).is_empty());

    // The arrows choose, pass over the disabled radio, and go around.
    key(cx, "down", false);
    assert_eq!(focused(cx).as_deref(), Some("Large"));
    key(cx, "right", false);
    key(cx, "down", false);
    key(cx, "up", false);
    key(cx, "left", false);
    assert_eq!(changes(cx), [2, 3, 0, 3, 2]);

    // Tab comes back to the chosen one.
    key(cx, "tab", false);
    key(cx, "shift-tab", false);
    assert_eq!(focused(cx).as_deref(), Some("Large"));
}

struct Meters;
impl Render for Meters {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                ProgressCircle::new("context-ring")
                    .value(14.2)
                    .tick(95.)
                    .accessibility_label("Context")
                    .accessibility_value("142k of 1M tokens"),
            )
            .child(
                Progress::new("split").segments([
                    ProgressSegment::new(2., theme.chart_1).with_label("System"),
                    ProgressSegment::new(12.2, theme.chart_2)
                        .with_label("Conversation")
                        .with_value_text("about 122k"),
                ]),
            )
            .child(
                UsageBar::new("five-hours", "5-hour limit")
                    .value(82.)
                    .value_text("82%")
                    .description("Resets at 14:00"),
            )
    }
}

#[sitka_gpui::test]
fn meters_read_their_ratio_as_text(cx: &mut TestAppContext) {
    cx.update(sitka_gpui::init);
    let (handle, _) = common::open_window(cx, Some(size(px(400.), px(300.))), |_, cx| {
        cx.new(|_| Meters)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let ring = window.find("context-ring");
        assert_eq!(ring.role(), Some(sitka_gpui::Role::ProgressIndicator));
        assert_eq!(ring.label(), Some("Context"));
        assert_eq!(ring.value(), Some("142k of 1M tokens"));

        // Without value text, a segmented bar reads each labelled segment.
        assert_eq!(
            window.find("split").value(),
            Some("System 2%, Conversation about 122k")
        );

        // A usage bar names its bar after the label and reads the value text.
        let usage = window.find("five-hours");
        assert_eq!(usage.role(), Some(sitka_gpui::Role::Meter));
        assert_eq!(usage.label(), Some("5-hour limit"));
        assert_eq!(usage.value(), Some("82%"));
    })
    .unwrap();
}
