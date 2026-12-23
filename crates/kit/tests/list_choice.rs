//! Choosing several items of a List, by mouse and by key.
mod common;

use sitka_gpui::component::{
    IndexPath,
    list::{List, ListDelegate, ListItem, ListState},
};
use sitka_gpui::test::{TestSupportExt as _, TestWindowExt as _};
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Focusable as _, InputEvent as _,
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Render, SharedString, Task,
    TestAppContext, Window, base::test_support::snapshots, div, point, prelude::*, px, size,
};
use std::ops::Range;

/// Mail in two sections. An empty name isn't loaded.
struct Mail {
    sections: Vec<Vec<&'static str>>,
    chosen: String,
    confirmed: usize,
    asked: Vec<Range<usize>>,
}

impl ListDelegate for Mail {
    type Item = ListItem;

    fn sections_count(&self, _: &App) -> usize {
        self.sections.len()
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.sections[section].len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let name = self.sections[ix.section][ix.row];
        Some(ListItem::new("mail").child(name))
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }

    fn item_key(&self, ix: IndexPath, _: &App) -> Option<SharedString> {
        let name = *self.sections.get(ix.section)?.get(ix.row)?;
        (!name.is_empty()).then(|| name.into())
    }

    fn is_item_enabled(&self, ix: IndexPath, _: &App) -> bool {
        self.sections[ix.section][ix.row] != "off"
    }

    fn set_chosen_keys(
        &mut self,
        keys: &[SharedString],
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.chosen = keys.join(" ");
    }

    fn load_keys(
        &mut self,
        rows: Range<usize>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<Task<Vec<SharedString>>> {
        self.asked.push(rows);
        Some(Task::ready(vec!["d".into(), "e".into()]))
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.confirmed += 1;
    }
}

struct Inbox(Entity<ListState<Mail>>);

impl Render for Inbox {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("inbox")
            .test_support()
            .size_full()
            .child(List::new(&self.0).checkboxes(true))
    }
}

struct Hand<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    list: Entity<ListState<Mail>>,
}

impl<'a> Hand<'a> {
    fn open(cx: &'a mut TestAppContext, sections: Vec<Vec<&'static str>>) -> Self {
        cx.update(sitka_gpui::init);
        let (window, view) =
            common::open_window(cx, Some(size(px(300.), px(500.))), |window, cx| {
                let mail = Mail {
                    sections,
                    chosen: String::new(),
                    confirmed: 0,
                    asked: vec![],
                };
                let list = cx.new(|cx| ListState::new(mail, window, cx).multiple(true));
                list.focus_handle(cx).focus(window, cx);
                cx.new(|_| Inbox(list))
            });
        let list = view.read_with(cx, |view, _| view.0.clone());
        let mut hand = Self {
            cx,
            window: window.into(),
            list,
        };
        hand.update(|_, _| {});
        hand
    }

    fn update(&mut self, act: impl FnOnce(&mut Window, &mut App)) {
        self.cx
            .update_window(self.window, |_, window, cx| {
                act(window, cx);
                window.render_frame(cx);
            })
            .unwrap();
        self.cx.run_until_parked();
    }

    fn press(&mut self, key: &str) -> String {
        self.update(|window, cx| window.press(key, cx));
        self.chosen()
    }

    /// Clicks on item `ix`, on its text or on its checkbox.
    fn click(&mut self, ix: usize, modifiers: Modifiers, on_check: bool) -> String {
        self.update(|window, cx| {
            let mut rows = snapshots(window);
            rows.retain(|row| row.role() == Some(sitka_gpui::Role::ListItem));
            rows.sort_by_key(|row| row.bounds().top());
            let row = rows[ix].bounds();
            let x = if on_check { px(20.) } else { px(200.) };
            let position = point(row.left() + x, row.center().y);
            let press = MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            };
            let release = MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
            };
            window.dispatch_event(press.to_platform_input(), cx);
            window.dispatch_event(release.to_platform_input(), cx);
        });
        self.chosen()
    }

    fn chosen(&mut self) -> String {
        self.list.read_with(self.cx, |list, cx| {
            let chosen = list.chosen_keys(cx).join(" ");
            assert_eq!(chosen, list.delegate().chosen, "the delegate knows");
            chosen
        })
    }

    fn confirmed(&mut self) -> usize {
        self.list.update(self.cx, |list, _| {
            std::mem::take(&mut list.delegate_mut().confirmed)
        })
    }
}

const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

#[sitka_gpui::test]
fn the_mouse_chooses_several(cx: &mut TestAppContext) {
    let (shift, ctrl) = (Modifiers::shift(), Modifiers::secondary_key());
    let mut hand = Hand::open(cx, vec![vec!["a", "b", "c"], vec!["d", "e", "f"]]);
    assert_eq!(hand.click(1, NONE, false), "b");
    assert_eq!(hand.confirmed(), 1);
    // Across the sections, in the list's order.
    assert_eq!(hand.click(4, shift, false), "b c d e");
    assert_eq!(hand.click(0, shift, false), "a b");
    assert_eq!(hand.click(5, ctrl, false), "a b f");
    assert_eq!(hand.click(0, ctrl, false), "b f");
    assert_eq!(hand.confirmed(), 0, "only a plain click confirms");
    // A checkbox needs no key, and Shift does the same on it.
    assert_eq!(hand.click(2, NONE, true), "b f c");
    assert_eq!(hand.click(3, NONE, true), "b f c d");
    assert_eq!(hand.click(3, NONE, true), "b f c");
    assert_eq!(hand.click(1, NONE, true), "f c");
    assert_eq!(hand.click(1, NONE, true), "f c b");
    assert_eq!(hand.click(2, shift, true), "f c b");
    assert_eq!(hand.click(0, NONE, true), "f c b a");
    assert_eq!(hand.click(1, shift, true), "f c b a");
    assert_eq!(hand.confirmed(), 0);
    assert_eq!(hand.click(4, NONE, false), "e");
    assert_eq!(hand.confirmed(), 1);
}

#[sitka_gpui::test]
fn the_keys_choose_several(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "off", "b", "c"], vec!["d", "e"]]);
    assert_eq!(hand.press("down"), "a");
    assert_eq!(hand.press("shift-down"), "a b");
    assert_eq!(hand.press("shift-down"), "a b c");
    assert_eq!(hand.press("shift-up"), "a b");
    // Moves on, and then adds.
    assert_eq!(hand.press("secondary-down"), "a b");
    assert_eq!(hand.press("secondary-down"), "a b");
    assert_eq!(hand.press("space"), "a b d");
    assert_eq!(hand.press("space"), "a b");
    assert_eq!(hand.press("secondary-a"), "a b c d e");
    assert_eq!(hand.press("escape"), "d");
    // A range doesn't go around.
    assert_eq!(hand.press("down"), "e");
    assert_eq!(hand.press("shift-down"), "e");
    assert_eq!(hand.press("enter"), "e");
    assert_eq!(hand.confirmed(), 1);
}

#[sitka_gpui::test]
fn home_and_end_choose(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["off", "a", "b"], vec!["c", "d", "off"]]);
    assert_eq!(hand.press("end"), "d");
    assert_eq!(hand.press("home"), "a");
    assert_eq!(hand.press("shift-end"), "a b c d");
    assert_eq!(hand.press("shift-home"), "a");
    // Moves without choosing, and then Shift and Space add what's between.
    assert_eq!(hand.press("secondary-end"), "a");
    assert_eq!(hand.press("space"), "a d");
    assert_eq!(hand.press("secondary-home"), "a d");
    assert_eq!(hand.press("down"), "b");
    assert_eq!(hand.press("secondary-end"), "b");
    assert_eq!(hand.press("shift-space"), "b c d");
    // Ctrl and Shift keep the others.
    assert_eq!(hand.press("home"), "a");
    assert_eq!(hand.press("secondary-end"), "a");
    assert_eq!(hand.press("space"), "a d");
    assert_eq!(hand.press("secondary-shift-up"), "a d c");
    // The keys do the same without a choice of several.
    let list = hand.list.clone();
    hand.update(|_, cx| {
        list.update(cx, |list, cx| {
            list.set_multiple(false, cx);
            list.delegate_mut().chosen.clear();
        })
    });
    let place = |hand: &mut Hand| list.read_with(hand.cx, |list, _| list.selected_index());
    hand.press("home");
    assert_eq!(place(&mut hand), Some(IndexPath::new(1)));
    hand.press("end");
    assert_eq!(place(&mut hand), Some(IndexPath::new(1).section(1)));
    hand.press("shift-home");
    assert_eq!(place(&mut hand), Some(IndexPath::new(1).section(1)));
}

/// One row of the last page stays in sight.
#[sitka_gpui::test]
fn page_up_and_page_down_choose(cx: &mut TestAppContext) {
    const NAMES: &str = "a b c d e f g h i j k l m n o p q r s t u v w x y z";
    for multiple in [false, true] {
        let names: Vec<_> = NAMES.split(' ').collect();
        let mut hand = Hand::open(cx, vec![names]);
        let list = hand.list.clone();
        hand.update(|_, cx| list.update(cx, |list, cx| list.set_multiple(multiple, cx)));
        // How many rows are in sight as a whole.
        let window = hand.window;
        let mut rows = hand
            .cx
            .update_window(window, |_, window, _| snapshots(window))
            .unwrap();
        rows.retain(|row| row.role() == Some(sitka_gpui::Role::ListItem));
        let page = (px(500.) / rows[0].bounds().size.height).floor() as usize - 1;
        assert!((5..20).contains(&page), "{page}");

        let place = |hand: &mut Hand| {
            let ix = list.read_with(hand.cx, |list, _| list.selected_index());
            ix.unwrap().row
        };
        hand.press("home");
        for (key, expected) in [
            ("pagedown", page),
            ("pagedown", (2 * page).min(25)),
            ("home", 0),
            ("pageup", 0),
            ("end", 25),
            ("pagedown", 25),
            ("pageup", 25 - page),
        ] {
            hand.press(key);
            assert_eq!(place(&mut hand), expected, "{key}, several: {multiple}");
        }
        if multiple {
            hand.press("home");
            let chosen = hand.press("shift-pagedown");
            assert_eq!(chosen.split(' ').count(), page + 1);
        }
    }
}

/// The application chose some items, and the keys go on from the first one it named.
#[sitka_gpui::test]
fn the_keys_go_on_from_what_the_application_chose(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "b", "c", "d", "e"]]);
    hand.press("down");
    let list = hand.list.clone();
    let choose = |hand: &mut Hand, keys: &'static [&'static str]| {
        hand.update(|_, cx| {
            list.update(cx, |list, cx| {
                list.set_chosen_keys(keys.iter().copied(), cx);
                list.delegate_mut().chosen = keys.join(" ");
            })
        })
    };
    choose(&mut hand, &["d", "b"]);
    assert_eq!(hand.press("shift-down"), "d e");
    // It stays at a chosen one.
    choose(&mut hand, &["a", "e"]);
    assert_eq!(hand.press("up"), "d");
    // The same ones again leave it where the person went meanwhile.
    hand.press("home");
    hand.press("secondary-end");
    choose(&mut hand, &["a"]);
    assert_eq!(hand.press("space"), "a e");
}

/// The choice and the place of the keys stay with their items.
#[sitka_gpui::test]
fn a_choice_stays_with_its_items(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "b", "c", "d"]]);
    hand.press("down");
    hand.press("down");
    assert_eq!(hand.press("shift-down"), "b c");
    let list = hand.list.clone();
    let show = |hand: &mut Hand, mail: Vec<&'static str>| {
        hand.update(|_, cx| {
            list.update(cx, |list, cx| {
                list.delegate_mut().sections = vec![mail];
                cx.notify();
            })
        });
        // The delegate hears of what has left.
        hand.chosen()
    };
    assert_eq!(show(&mut hand, vec!["x", "y", "a", "b", "c", "d"]), "b c");
    assert_eq!(hand.press("shift-down"), "b c d");
    // What has left isn't chosen any more.
    assert_eq!(show(&mut hand, vec!["x", "a", "c", "d"]), "c d");
    assert_eq!(hand.press("down"), "x");
    assert_eq!(hand.press("shift-down"), "x a");
    assert_eq!(show(&mut hand, vec!["x", "c", ""]), "x");
    // It isn't chosen when it comes back.
    assert_eq!(show(&mut hand, vec!["x", "a", "c", ""]), "x");
}

/// An arrow onto an item that isn't loaded chooses it once it is.
#[sitka_gpui::test]
fn an_arrow_chooses_an_item_when_it_is_loaded(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "", "c"]]);
    assert_eq!(hand.press("down"), "a");
    assert_eq!(hand.press("down"), "a");
    let list = hand.list.clone();
    hand.update(|_, cx| {
        list.update(cx, |list, cx| {
            list.delegate_mut().sections = vec![vec!["a", "b", "c"]];
            cx.notify();
        })
    });
    hand.update(|_, _| {});
    assert_eq!(hand.chosen(), "b");

    // Once others came, the item at that place is another one, and it isn't chosen.
    let show = |hand: &mut Hand, mail: Vec<&'static str>| {
        hand.update(|_, cx| {
            list.update(cx, |list, cx| {
                list.delegate_mut().sections = vec![mail];
                cx.notify();
            })
        });
        hand.update(|_, _| {});
        hand.chosen()
    };
    assert_eq!(show(&mut hand, vec!["a", "b", ""]), "b");
    assert_eq!(hand.press("down"), "b");
    assert_eq!(show(&mut hand, vec!["x", "a", "b", "c"]), "b");
}

#[sitka_gpui::test]
fn a_disabled_item_is_not_chosen_by_its_checkbox(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "off"]]);
    assert_eq!(hand.click(1, NONE, true), "");
}

/// Nobody can see which item it would be.
#[sitka_gpui::test]
fn a_click_on_an_item_that_is_not_loaded_does_nothing(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "b", "", "d"]]);
    assert_eq!(hand.click(0, NONE, false), "a");
    hand.confirmed();
    for modifiers in [Modifiers::shift(), Modifiers::secondary_key(), NONE] {
        assert_eq!(hand.click(2, modifiers, false), "a", "{modifiers:?}");
    }
    let list = hand.list.clone();
    list.read_with(hand.cx, |list, _| {
        assert!(list.delegate().asked.is_empty());
        assert_eq!(list.selected_index(), Some(IndexPath::new(0)));
    });
    // Enter on it waits until it's there.
    hand.press("end");
    hand.press("up");
    hand.press("enter");
    assert_eq!(hand.confirmed(), 0);
}

#[sitka_gpui::test]
fn a_range_asks_for_the_keys_of_items_that_are_not_loaded(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "b", "c"], vec!["", "", "f"]]);
    assert_eq!(hand.press("secondary-a"), "a b c d e f");
    let list = hand.list.clone();
    list.read_with(hand.cx, |list, _| {
        assert_eq!(list.delegate().asked, [3..5]);
    });
    hand.click(1, NONE, false);
    assert_eq!(hand.click(5, Modifiers::shift(), false), "b c d e f");
}

/// Without it, a list is as before. Ctrl and a click confirm, and the other keys are the application's.
#[sitka_gpui::test]
fn a_list_with_one_choice_is_as_before(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, vec![vec!["a", "b", "c"]]);
    let list = hand.list.clone();
    hand.update(|window, cx| {
        list.update(cx, |list, cx| list.set_multiple(false, cx));
        window.refresh();
    });
    hand.press("down");
    for key in ["shift-down", "space", "secondary-a", "secondary-down"] {
        assert_eq!(hand.press(key), "");
        let selected = list.read_with(hand.cx, |list, _| list.selected_index());
        assert_eq!(selected, Some(IndexPath::new(0)), "{key}");
    }
    hand.click(2, Modifiers::secondary_key(), false);
    assert_eq!(hand.confirmed(), 1);
}
