//! Choosing several rows of a DataTable, by mouse and by key. The rules are those of a List.
mod common;

use sitka_gpui::component::table::{Column, DataTable, TableDelegate, TableEvent, TableState};
use sitka_gpui::test::{TestSupportExt as _, TestWindowExt as _};
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, Focusable as _, InputEvent as _,
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Render, Role, SharedString, Task,
    TestAppContext, Window, base::test_support::snapshots, div, point, prelude::*, px, size,
};
use std::ops::Range;

/// Files by name. An empty name isn't loaded.
struct Files {
    names: Vec<&'static str>,
    chosen: String,
    asked: Vec<Range<usize>>,
}

impl TableDelegate for Files {
    fn columns_count(&self, _: &App) -> usize {
        2
    }

    fn rows_count(&self, _: &App) -> usize {
        self.names.len()
    }

    fn column(&self, ix: usize, _: &App) -> Column {
        Column::new(["name", "size"][ix], ["Name", "Size"][ix]).width(px(100.))
    }

    fn render_td(
        &mut self,
        row: usize,
        _: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        self.names[row]
    }

    fn row_key(&self, row: usize, _: &App) -> Option<SharedString> {
        let name = *self.names.get(row)?;
        (!name.is_empty()).then(|| name.into())
    }

    fn is_row_enabled(&self, row: usize, _: &App) -> bool {
        self.names[row] != "off"
    }

    fn set_chosen_keys(
        &mut self,
        keys: &[SharedString],
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        self.chosen = keys.join(" ");
    }

    fn load_keys(
        &mut self,
        rows: Range<usize>,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Option<Task<Vec<SharedString>>> {
        self.asked.push(rows);
        Some(Task::ready(vec!["d".into(), "e".into()]))
    }
}

struct Folder(Entity<TableState<Files>>);

impl Render for Folder {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("folder")
            .test_support()
            .size_full()
            .child(DataTable::new(&self.0).checkboxes(true))
    }
}

struct Hand<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    table: Entity<TableState<Files>>,
}

const NONE: Modifiers = Modifiers {
    control: false,
    alt: false,
    shift: false,
    platform: false,
    function: false,
};

impl<'a> Hand<'a> {
    fn open(cx: &'a mut TestAppContext, names: &str) -> Self {
        Self::open_with(cx, names, |table| table)
    }

    fn open_with(
        cx: &'a mut TestAppContext,
        names: &str,
        build: impl FnOnce(TableState<Files>) -> TableState<Files>,
    ) -> Self {
        cx.update(sitka_gpui::init);
        let names: Vec<&'static str> = names
            .split(' ')
            .map(|name| &*name.to_owned().leak())
            .collect();
        let (window, view) =
            common::open_window(cx, Some(size(px(400.), px(300.))), |window, cx| {
                let files = Files {
                    names,
                    chosen: String::new(),
                    asked: vec![],
                };
                let table = cx.new(|cx| build(TableState::new(files, window, cx).multiple(true)));
                table.focus_handle(cx).focus(window, cx);
                cx.new(|_| Folder(table))
            });
        let table = view.read_with(cx, |view, _| view.0.clone());
        let mut hand = Self {
            cx,
            window: window.into(),
            table,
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

    /// Clicks on row `ix`, on its text or beside its checkbox.
    fn click(&mut self, ix: usize, modifiers: Modifiers, on_check: bool) -> String {
        self.click_at(ix, modifiers, if on_check { px(3.) } else { px(60.) }, 1)
    }

    fn click_at(
        &mut self,
        ix: usize,
        modifiers: Modifiers,
        x: sitka_gpui::Pixels,
        click_count: usize,
    ) -> String {
        self.update(|window, cx| {
            let mut rows = snapshots(window);
            rows.retain(|row| row.role() == Some(Role::Row));
            rows.sort_by_key(|row| row.bounds().top());
            let row = rows[ix].bounds();
            let position = point(row.left() + x, row.center().y);
            let press = MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count,
                first_mouse: false,
            };
            let release = MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count,
            };
            window.dispatch_event(press.to_platform_input(), cx);
            window.dispatch_event(release.to_platform_input(), cx);
        });
        self.chosen()
    }

    fn show(&mut self, names: &[&'static str]) -> String {
        let (table, names) = (self.table.clone(), names.to_vec());
        self.update(|_, cx| {
            table.update(cx, |table, cx| {
                table.delegate_mut().names = names;
                cx.notify();
            })
        });
        self.update(|_, _| {});
        self.chosen()
    }

    fn chosen(&mut self) -> String {
        self.table.read_with(self.cx, |table, cx| {
            let chosen = table.chosen_keys(cx).join(" ");
            assert_eq!(chosen, table.delegate().chosen, "the delegate knows");
            chosen
        })
    }

    fn cursor(&mut self) -> Option<usize> {
        self.table
            .read_with(self.cx, |table, _| table.selected_row())
    }
}

#[sitka_gpui::test]
fn the_mouse_chooses_several_rows(cx: &mut TestAppContext) {
    let (shift, ctrl) = (Modifiers::shift(), Modifiers::secondary_key());
    let mut hand = Hand::open(cx, "a b off c d");
    assert_eq!(hand.click(1, NONE, false), "b");
    assert_eq!(hand.click(4, shift, false), "b c d");
    assert_eq!(hand.click(0, shift, false), "a b");
    assert_eq!(hand.click(3, ctrl, false), "a b c");
    assert_eq!(hand.click(0, ctrl, false), "b c");
    assert_eq!(hand.click(2, NONE, false), "b c", "a disabled row");
    // A checkbox needs no key, and the space beside it is its own.
    assert_eq!(hand.click(4, NONE, true), "b c d");
    assert_eq!(hand.click(4, NONE, true), "b c");
    assert_eq!(hand.click_at(4, NONE, px(16.), 1), "b c d", "on the box");
    assert_eq!(hand.click(2, NONE, true), "b c d");
    assert_eq!(hand.click(0, shift, true), "b c d a");
    assert_eq!(hand.click(4, NONE, false), "d");
}

#[sitka_gpui::test]
fn the_keys_choose_several_rows(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, "off a b off c d");
    assert_eq!(hand.press("down"), "a");
    assert_eq!(hand.press("shift-down"), "a b");
    assert_eq!(hand.press("shift-down"), "a b c");
    assert_eq!(hand.press("shift-up"), "a b");
    assert_eq!(hand.press("secondary-end"), "a b");
    assert_eq!(hand.press("space"), "a b d");
    assert_eq!(hand.press("shift-down"), "a b d");
    assert_eq!(hand.press("secondary-a"), "a b c d");
    assert_eq!(hand.press("escape"), "d");
    // Then to none, and the next one is the application's.
    assert_eq!(hand.press("escape"), "");
    assert_eq!(hand.cursor(), None);
    assert_eq!(hand.press("end"), "d");
    assert_eq!(hand.press("home"), "a");
    assert_eq!(hand.press("shift-end"), "a b c d");
    assert_eq!(hand.press("secondary-home"), "a b c d");
    assert_eq!(hand.press("shift-home"), "a");
    // The arrows go around, and pass over disabled rows.
    assert_eq!(hand.press("up"), "d");
    assert_eq!(hand.press("down"), "a");
    assert_eq!(hand.press("pagedown"), "d");
    assert_eq!(hand.press("shift-pageup"), "a b c d");
}

#[sitka_gpui::test]
fn a_choice_stays_with_its_rows(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, "a b c d");
    hand.click(1, NONE, false);
    assert_eq!(hand.press("shift-down"), "b c");
    assert_eq!(hand.show(&["x", "a", "b", "c", "d"]), "b c");
    assert_eq!(hand.cursor(), Some(3));
    assert_eq!(hand.show(&["x", "a", "c", "d"]), "c");
    assert_eq!(hand.show(&["x", "a", "b", "c", "d"]), "c");

    let table = hand.table.clone();
    hand.update(|_, cx| {
        table.update(cx, |table, cx| {
            table.set_chosen_keys(["d"], cx);
            table.delegate_mut().chosen = "d".into();
        })
    });
    assert_eq!(hand.press("up"), "c");
}

#[sitka_gpui::test]
fn a_range_asks_for_the_keys_of_rows_that_are_not_loaded(cx: &mut TestAppContext) {
    let mut hand = Hand::open(cx, "a b");
    hand.show(&["a", "b", "c", "", "", "f"]);
    assert_eq!(hand.press("secondary-a"), "a b c d e f");
    let asked = hand
        .table
        .read_with(hand.cx, |table, _| table.delegate().asked.clone());
    assert_eq!(asked, [3..5]);
    assert_eq!(hand.click(1, NONE, false), "b");
    for on_check in [false, true] {
        assert_eq!(hand.click(3, Modifiers::shift(), on_check), "b");
    }
}

/// In a table with cells to select, the header beside a row chooses it. A selected cell leaves the choice.
#[sitka_gpui::test]
fn the_header_of_a_row_chooses_it(cx: &mut TestAppContext) {
    let ctrl = Modifiers::secondary_key();
    let mut hand = Hand::open_with(cx, "a b c", |table| table.cell_selectable(true));
    assert_eq!(hand.click_at(0, NONE, px(5.), 1), "a");
    assert_eq!(hand.click_at(2, ctrl, px(5.), 1), "a c");
    assert_eq!(hand.click_at(1, NONE, px(80.), 1), "a c");
    let selected = |hand: &mut Hand| {
        let table = hand.table.clone();
        table.read_with(hand.cx, |table, _| table.selected_cell())
    };
    assert_eq!(selected(&mut hand), Some((1, 0)));
    // The keys go through the cells then.
    assert_eq!(hand.press("down"), "a c");
    assert_eq!(selected(&mut hand), Some((2, 0)));
    // Rows that the application chooses leave the cell selected.
    let table = hand.table.clone();
    hand.update(|_, cx| {
        table.update(cx, |table, cx| {
            table.set_chosen_keys(["b"], cx);
            table.delegate_mut().chosen = "b".into();
        })
    });
    assert_eq!(hand.chosen(), "b");
    assert_eq!(selected(&mut hand), Some((2, 0)));
}

/// Without it, a table is as before, and the other keys are the application's.
#[sitka_gpui::test]
fn a_table_with_one_choice_is_as_before(cx: &mut TestAppContext) {
    let mut hand = Hand::open_with(cx, "a b c", |table| table.multiple(false));
    let opened = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = opened.clone();
    let table = hand.table.clone();
    hand.cx.update(|cx| {
        cx.subscribe(&table, move |_, event: &TableEvent, _| {
            if let TableEvent::DoubleClickedRow(_) = event {
                counter.set(counter.get() + 1);
            }
        })
        .detach()
    });
    hand.press("down");
    for key in ["shift-down", "space", "secondary-a", "secondary-down"] {
        assert_eq!(hand.press(key), "");
        assert_eq!(hand.cursor(), Some(0), "{key}");
    }
    hand.click(2, Modifiers::secondary_key(), false);
    assert_eq!(hand.cursor(), Some(2));
    hand.click_at(2, NONE, px(60.), 2);
    assert_eq!(opened.get(), 1);
    // Home goes to the first column there.
    hand.press("home");
    assert_eq!(hand.cursor(), None);
}
