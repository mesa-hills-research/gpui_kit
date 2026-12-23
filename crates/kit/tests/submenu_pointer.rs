//! Moves the mouse through real menus with submenus. The rule for which row is highlighted has its
//! own tests in `crates/component/src/menu/menu_highlight.rs`. These check that menus follow it.
mod common;

use sitka_gpui::component::{
    GlobalState,
    behavior::{Behavior, Setting, SubmenuCone},
    button::Button,
    menu::{AppMenuBar, ContextMenuExt, DropdownMenu, PopupMenu},
};
use sitka_gpui::{
    AnyWindowHandle, AppContext, Bounds, Context, Entity, InputEvent, Menu, MenuItem, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, ScrollDelta,
    ScrollWheelEvent, TestAppContext, TouchEvent, TouchId, TouchPhase, Window, actions,
    base::test_support::{ElementSnapshot, snapshots},
    div, point,
    prelude::*,
    px, size,
    test::TestWindowExt,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

actions!(submenu_pointer_test, [Pick]);

/// A window with a menu bar, a button with a dropdown menu, and an area with a context menu. All
/// three show the same File menu.
struct Menus {
    menu_bar: Entity<AppMenuBar>,
    picked: Rc<RefCell<usize>>,
    button_left: Pixels,
    scrollable: bool,
    /// The setting of the button's menu.
    submenu_cone: Setting<SubmenuCone>,
}

fn file_menu(
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    scrollable: bool,
) -> PopupMenu {
    let item = |menu: PopupMenu, label: &'static str| menu.menu(label, Box::new(Pick));
    let menu = if scrollable {
        menu.scrollable(true).max_h(px(120.))
    } else {
        menu
    };
    let menu = item(item(menu.min_w(px(180.)), "New"), "Open").submenu(
        "Recent",
        window,
        cx,
        move |menu, window, cx| {
            let menu = item(menu.min_w(px(160.)), "Notes").submenu(
                "Older",
                window,
                cx,
                move |menu, _, _| {
                    ["Budget", "Invoice", "Report"]
                        .into_iter()
                        .fold(menu.min_w(px(120.)), item)
                },
            );
            ["Plan", "Draft", "Photo"].into_iter().fold(menu, item)
        },
    );
    ["Save", "Save As", "Close", "Print", "Quit"]
        .into_iter()
        .fold(menu, item)
}

impl Render for Menus {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let picked = self.picked.clone();
        let (scrollable, submenu_cone) = (self.scrollable, self.submenu_cone);
        div()
            .size_full()
            .on_action(move |_: &Pick, _, _| *picked.borrow_mut() += 1)
            .child(div().h(px(32.)).child(self.menu_bar.clone()))
            .child(
                div().pl(self.button_left).child(
                    Button::new("files")
                        .label("Files")
                        .dropdown_menu(move |menu, window, cx| {
                            file_menu(menu.submenu_cone(submenu_cone), window, cx, scrollable)
                        }),
                ),
            )
            .child(
                div()
                    .id("area")
                    .test_support()
                    .size_full()
                    .context_menu(|menu, window, cx| file_menu(menu, window, cx, false)),
            )
    }
}

use sitka_gpui::test::TestSupportExt as _;

/// Drives one window's pointer and clock.
struct Driver<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    view: Entity<Menus>,
    picked: Rc<RefCell<usize>>,
    pointer: Point<Pixels>,
}

impl<'a> Driver<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        Self::open(cx, px(0.), false)
    }

    fn open(cx: &'a mut TestAppContext, button_left: Pixels, scrollable: bool) -> Self {
        cx.update(|cx| {
            sitka_gpui::init(cx);
            let items = |labels: &[&'static str]| -> Vec<MenuItem> {
                labels
                    .iter()
                    .map(|label| MenuItem::action(*label, Pick))
                    .collect()
            };
            let recent = Menu::new("Recent").items(items(&["Notes", "Plan", "Draft", "Photo"]));
            let mut file = items(&["New", "Open"]);
            file.push(MenuItem::submenu(recent));
            file.extend(items(&["Save", "Save As", "Close"]));
            GlobalState::global_mut(cx).set_app_menus(vec![
                Menu::new("File").items(file).owned(),
                Menu::new("Edit").items(items(&["Undo", "Redo"])).owned(),
            ]);
        });
        let picked = Rc::new(RefCell::new(0));
        let (window, view) = common::open_window(cx, Some(size(px(800.), px(600.))), |_, cx| {
            let picked = picked.clone();
            cx.new(|cx| Menus {
                menu_bar: AppMenuBar::new(cx),
                picked,
                button_left,
                scrollable,
                submenu_cone: Setting::Inherit,
            })
        });
        let mut driver = Self {
            cx,
            window: window.into(),
            view,
            picked,
            pointer: Point::default(),
        };
        driver.settle();
        driver
    }

    /// Opens the button's menu.
    fn open_dropdown(&mut self) {
        let button = self.update(|window, _| window.find("files").bounds());
        self.click(button.center());
    }

    fn update<R>(&mut self, f: impl FnOnce(&mut Window, &mut sitka_gpui::App) -> R) -> R {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap()
    }

    fn settle(&mut self) {
        self.cx.run_until_parked();
        self.update(|window, cx| window.render_frame(cx));
        self.cx.run_until_parked();
    }

    fn send(&mut self, event: impl InputEvent) {
        let event = event.to_platform_input();
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
        self.settle();
    }

    fn wait(&mut self, ms: u64) {
        self.cx
            .background_executor
            .advance_clock(Duration::from_millis(ms));
        self.settle();
    }

    fn move_to(&mut self, position: Point<Pixels>) {
        self.pointer = position;
        self.send(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        });
    }

    /// Moves in a straight line, 8 px at a time and 16 ms apart, and returns the highlighted rows
    /// after each step.
    fn glide_to(&mut self, to: Point<Pixels>) -> Vec<Vec<String>> {
        let from = self.pointer;
        let steps = ((to - from).magnitude() / 8.).ceil().max(1.) as usize;
        (1..=steps)
            .map(|step| {
                self.wait(16);
                self.move_to(from + (to - from) * (step as f32 / steps as f32));
                self.highlighted()
            })
            .collect()
    }

    fn press_button(&mut self, button: MouseButton, position: Point<Pixels>) {
        self.send(MouseDownEvent {
            button,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
    }

    fn mouse_down(&mut self, position: Point<Pixels>) {
        self.press_button(MouseButton::Left, position);
    }

    fn right_press(&mut self, position: Point<Pixels>) {
        self.press_button(MouseButton::Right, position);
    }

    fn mouse_up(&mut self, position: Point<Pixels>) {
        self.send(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        });
    }

    fn click(&mut self, position: Point<Pixels>) {
        self.move_to(position);
        self.mouse_down(position);
        self.mouse_up(position);
    }

    fn touch(&mut self, phase: TouchPhase, position: Point<Pixels>) {
        self.send(TouchEvent {
            id: TouchId(1),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }

    fn tap(&mut self, position: Point<Pixels>) {
        self.touch(TouchPhase::Started, position);
        self.touch(TouchPhase::Ended, position);
    }

    fn press(&mut self, key: &str) {
        self.update(|window, cx| window.press(key, cx));
        self.settle();
    }

    fn rows(&mut self) -> Vec<ElementSnapshot> {
        let mut rows = self.update(|window, _| snapshots(window));
        rows.retain(|row| row.role() == Some(Role::MenuItem));
        rows.sort_by_key(|row| row.path().len());
        rows
    }

    /// The labels of the highlighted rows, from the outermost menu inwards.
    fn highlighted(&mut self) -> Vec<String> {
        self.rows()
            .iter()
            // Not the titles of a menu bar.
            .filter(|row| row.path().contains(&"popup-menu".into()))
            // The row of an open submenu is lit, too.
            .filter(|row| row.active() || row.expanded() == Some(true))
            .map(|row| row.label().unwrap_or("").to_string())
            .collect()
    }

    fn try_row(&mut self, label: &str) -> Option<Bounds<Pixels>> {
        self.rows()
            .iter()
            .find(|row| row.label() == Some(label))
            .map(|row| row.bounds())
    }

    #[track_caller]
    fn row(&mut self, label: &str) -> Bounds<Pixels> {
        self.try_row(label)
            .unwrap_or_else(|| panic!("no row {label:?}"))
    }

    fn picked(&self) -> usize {
        *self.picked.borrow()
    }
}

/// A point in `row`, `x` px from its left edge and halfway down.
fn at(row: Bounds<Pixels>, x: f32) -> Point<Pixels> {
    point(row.left() + px(x), row.center().y)
}

#[track_caller]
fn assert_all(steps: &[Vec<String>], expected: &[&str]) {
    assert!(!steps.is_empty());
    for step in steps {
        assert_eq!(step, expected, "{steps:?}");
    }
}

/// The highlight stays on `from` until the pointer reaches `to`.
#[track_caller]
fn assert_reaches(steps: &[Vec<String>], from: &[&str], to: &[&str]) {
    let reached = steps.iter().position(|step| step == to);
    let (before, after) = steps.split_at(reached.unwrap_or(steps.len()));
    assert_all(before, from);
    assert_all(after, to);
}

/// The menu bar's File menu, by a diagonal move that crosses Save and Save As.
#[sitka_gpui::test]
fn a_diagonal_move_reaches_the_submenu_of_a_menu_bar_menu(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.click(point(px(16.), px(16.)));
    let recent = menus.row("Recent");
    menus.glide_to(at(recent, 30.));
    assert_eq!(menus.highlighted(), ["Recent"]);

    let (save, draft) = (menus.row("Save"), menus.row("Draft"));
    let to = at(draft, 6.);
    let across = (to.x - menus.pointer.x) / (to.y - menus.pointer.y);
    let on_save = menus.pointer + point((save.center().y - menus.pointer.y) * across, px(28.));
    assert!(
        save.contains(&on_save),
        "the path must cross Save: {on_save:?}"
    );

    let steps = menus.glide_to(to);
    assert_reaches(&steps, &["Recent"], &["Recent", "Draft"]);

    menus.click(to);
    assert_eq!(menus.picked(), 1);
    assert_eq!(menus.try_row("Recent"), None, "a click closes the menus");
}

#[sitka_gpui::test]
fn a_diagonal_move_reaches_the_submenu_of_a_context_menu(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.right_press(point(px(100.), px(150.)));
    let recent = menus.row("Recent");
    menus.move_to(at(recent, 30.));
    let photo = menus.row("Photo");
    let steps = menus.glide_to(at(photo, 6.));
    assert_reaches(&steps, &["Recent"], &["Recent", "Photo"]);
}

/// In a corner of the window, a context menu moves so that it fits and ends up under the pointer. Its
/// row there takes the highlight once the pointer moves.
#[sitka_gpui::test]
fn a_menu_that_opens_under_the_pointer_waits_for_it_to_move(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let position = point(px(780.), px(575.));
    menus.right_press(position);
    assert_eq!(menus.highlighted(), Vec::<String>::new());
    menus.move_to(position + point(px(2.), px(2.)));
    assert_eq!(menus.highlighted(), Vec::<String>::new());
    menus.move_to(position + point(px(5.), px(0.)));
    assert_eq!(menus.highlighted().len(), 1);
}

#[sitka_gpui::test]
fn a_menu_without_slack_highlights_the_row_it_opens_over(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus
        .cx
        .update(|cx| Behavior::global_mut(cx).pointer_slack = false.into());
    let position = point(px(780.), px(575.));
    menus.right_press(position);
    let rows = menus.rows();
    let row = rows.iter().find(|row| row.bounds().contains(&position));
    let row = row.expect("a row under the pointer").label().unwrap();
    assert_eq!(menus.highlighted(), [row]);
}

/// Near the window's right edge, submenus open to the left.
#[sitka_gpui::test]
fn a_diagonal_move_reaches_a_submenu_on_the_left(cx: &mut TestAppContext) {
    let mut menus = Driver::open(cx, px(560.), false);
    menus.open_dropdown();
    let recent = menus.row("Recent");
    menus.glide_to(at(recent, 150.));
    let photo = menus.row("Photo");
    assert!(photo.right() < recent.center().x, "{photo:?} {recent:?}");
    let steps = menus.glide_to(at(photo, photo.size.width.as_f32() - 6.));
    assert_reaches(&steps, &["Recent"], &["Recent", "Photo"]);
}

/// The submenu opens a few pixels beside the menu. A hand that trembles there goes back and forth
/// over the menu's edge.
#[sitka_gpui::test]
fn a_tremble_at_the_edge_of_the_menu_keeps_the_submenu(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let edge = menus.update(|window, _| window.find("popup-menu").bounds().right());
    let recent = menus.row("Recent");
    menus.glide_to(at(recent, 120.));
    let (save, notes) = (menus.row("Save"), menus.row("Notes"));
    menus.glide_to(point(save.right() - px(1.), save.center().y));
    let beside = point(edge + px(1.), save.center().y + px(1.));
    assert!(beside.x < notes.left(), "{beside:?} {notes:?}");
    for _ in 0..3 {
        menus.move_to(beside);
        assert_eq!(menus.highlighted(), ["Recent"]);
        menus.move_to(point(save.right() - px(1.), save.center().y + px(1.)));
        assert_eq!(menus.highlighted(), ["Recent"]);
    }
}

#[sitka_gpui::test]
fn a_move_straight_down_highlights_each_row_at_once(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let recent = menus.row("Recent");
    menus.glide_to(at(recent, 90.));
    let mut last = "Recent";
    for label in ["Save", "Save As", "Close"] {
        let row = menus.row(label);
        for step in menus.glide_to(at(row, 90.)) {
            assert!(step.is_empty() || step == [last] || step == [label]);
        }
        assert_eq!(menus.highlighted(), [label]);
        assert_eq!(menus.try_row("Notes"), None, "the submenu closed");
        last = label;
    }
}

#[sitka_gpui::test]
fn a_pointer_that_stops_on_the_way_highlights_the_row_under_it(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    menus.glide_to(at(recent, 30.));
    menus.glide_to(at(save, 80.));
    assert_eq!(menus.highlighted(), ["Recent"]);
    menus.wait(250);
    assert_eq!(menus.highlighted(), ["Recent"]);
    menus.wait(50);
    assert_eq!(menus.highlighted(), ["Save"]);
    assert_eq!(menus.try_row("Notes"), None, "the submenu closed");
}

/// A click on a row on the way to the submenu runs it, with one submenu open or two.
#[sitka_gpui::test]
fn a_click_on_the_way_to_the_submenu_picks_the_row(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    for nested in [false, true] {
        menus.open_dropdown();
        let recent = menus.row("Recent");
        menus.glide_to(at(recent, 30.));
        if nested {
            let older = menus.row("Older");
            menus.move_to(at(older, 30.));
            assert!(menus.try_row("Budget").is_some());
            menus.move_to(at(recent, 30.));
        }
        let save = menus.row("Save");
        menus.glide_to(at(save, 80.));
        assert_eq!(menus.highlighted()[0], "Recent");

        let before = menus.picked();
        menus.mouse_down(at(save, 80.));
        assert_eq!(menus.highlighted(), ["Save"], "nested: {nested}");
        menus.mouse_up(at(save, 80.));
        assert_eq!(menus.picked(), before + 1, "nested: {nested}");
        assert_eq!(menus.try_row("Save"), None);
    }
}

#[sitka_gpui::test]
fn a_diagonal_move_reaches_a_nested_submenu(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let recent = menus.row("Recent");
    menus.glide_to(at(recent, 150.));
    let older = menus.row("Older");
    menus.glide_to(at(older, 40.));
    assert_eq!(menus.highlighted(), ["Recent", "Older"]);

    let report = menus.row("Report");
    let steps = menus.glide_to(at(report, 6.));
    assert_reaches(&steps, &["Recent", "Older"], &["Recent", "Older", "Report"]);

    // Back in the first menu, the pointer moves away from the submenus.
    let close = menus.row("Close");
    menus.move_to(at(close, 90.));
    assert_eq!(menus.highlighted(), ["Close"]);

    // The submenu opens without the row that was highlighted in it before.
    menus.move_to(at(recent, 90.));
    assert_eq!(menus.highlighted(), ["Recent"]);
    assert_eq!(menus.try_row("Budget"), None);
}

/// A wheel turned under a still pointer brings another row there.
#[sitka_gpui::test]
fn a_menu_that_scrolls_highlights_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let mut menus = Driver::open(cx, px(0.), true);
    menus.open_dropdown();
    let recent = menus.row("Recent");
    menus.glide_to(at(recent, 30.));
    let save = menus.row("Save");
    menus.glide_to(at(save, 80.));
    assert_eq!(menus.highlighted(), ["Recent"]);

    let position = menus.pointer;
    menus.send(ScrollWheelEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-28.))),
        ..Default::default()
    });
    assert!(menus.row("Save As").contains(&position));
    assert_eq!(menus.highlighted(), ["Save As"]);
}

/// Up and Down scroll the menu under a pointer that doesn't move.
#[sitka_gpui::test]
fn a_menu_scrolled_by_the_keyboard_keeps_the_chosen_row(cx: &mut TestAppContext) {
    let mut menus = Driver::open(cx, px(0.), true);
    menus.open_dropdown();
    let open = menus.row("Open");
    menus.glide_to(at(open, 30.));
    menus.press("up");
    menus.press("up");
    assert_eq!(menus.highlighted(), ["Quit"]);
    menus.wait(1000);
    assert_eq!(menus.highlighted(), ["Quit"]);
}

/// A key pressed while the pointer rests on the way to the submenu decides, not the pointer.
#[sitka_gpui::test]
fn a_key_ends_the_wait_for_the_pointer(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    for (keys, expected) in [
        (&["right"][..], &["Recent", "Notes"][..]),
        (&["right", "down"], &["Recent", "Older"]),
        (&["down"], &["Save"]),
        (&["up"], &["Open"]),
    ] {
        menus.open_dropdown();
        let (recent, save_as) = (menus.row("Recent"), menus.row("Save As"));
        menus.glide_to(at(recent, 30.));
        menus.glide_to(at(save_as, 100.));
        assert_eq!(menus.highlighted(), ["Recent"]);
        for key in keys {
            menus.press(key);
        }
        menus.wait(1000);
        assert_eq!(menus.highlighted(), expected, "{keys:?}");
        menus.press("escape");
    }
}

/// The keyboard moves inside the submenu while the pointer rests on another row of its parent.
#[sitka_gpui::test]
fn a_key_in_the_submenu_ends_the_wait_for_the_pointer(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    menus.glide_to(at(recent, 30.));
    menus.press("right");
    assert_eq!(menus.highlighted(), ["Recent", "Notes"]);
    menus.glide_to(at(save, 80.));
    menus.press("down");
    menus.wait(1000);
    assert_eq!(menus.highlighted(), ["Recent", "Older"]);
}

/// The pointer rests on the way to a submenu of File when the keyboard opens Edit. File must open
/// afresh later.
#[cfg(not(target_os = "macos"))]
#[sitka_gpui::test]
fn another_menu_of_the_bar_ends_the_wait_for_the_pointer(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.click(point(px(16.), px(16.)));
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    menus.glide_to(at(recent, 30.));
    menus.glide_to(at(save, 80.));
    assert_eq!(menus.highlighted(), ["Recent"]);

    menus.press("alt-e");
    assert!(menus.try_row("Undo").is_some());
    menus.wait(1000);
    menus.press("alt-f");
    assert!(menus.try_row("Save").is_some());
    assert_eq!(menus.highlighted(), Vec::<String>::new());
}

/// After a key press, GPUI reports no hover until the pointer moves. The menu must still notice
/// that the pointer went into the submenu.
#[sitka_gpui::test]
fn a_submenu_stays_open_under_the_pointer_after_a_key(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    menus.glide_to(at(recent, 30.));
    menus.glide_to(at(save, 80.));
    menus.press("x");
    let plan = menus.row("Plan");
    menus.move_to(at(plan, 40.));
    menus.wait(1000);
    assert_eq!(menus.highlighted(), ["Recent", "Plan"]);
}

/// The pointer leaves the window right after a key press, without a move outside the menu.
#[sitka_gpui::test]
fn a_pointer_that_leaves_the_window_after_a_key_has_left_the_menu(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    menus.glide_to(at(recent, 30.));
    menus.glide_to(at(save, 80.));
    menus.press("x");
    menus.send(MouseExitEvent {
        position: point(px(-1.), px(200.)),
        ..Default::default()
    });
    menus.wait(1000);
    assert_eq!(menus.highlighted(), ["Recent"]);
}

/// If the space beside the rows and between them belongs to none, a pointer that moves there leaves
/// the keyboard's row alone.
#[sitka_gpui::test]
fn a_nudge_beside_the_rows_keeps_the_keyboards_row(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.cx.update(|cx| {
        let behavior = Behavior::global_mut(cx);
        behavior.fill_gaps = false.into();
        behavior.pointer_slack = false.into();
    });
    menus.open_dropdown();
    let (new, open) = (menus.row("New"), menus.row("Open"));
    let beside = point(new.left() - px(2.), new.center().y);
    let between = point(new.center().x, (new.bottom() + open.top()) / 2.);
    assert!(!new.contains(&between) && !open.contains(&between));
    for place in [beside, between] {
        menus.move_to(place);
        menus.press("up");
        assert_eq!(menus.highlighted(), ["Quit"]);
        menus.move_to(place + point(px(0.5), px(0.)));
        assert_eq!(menus.highlighted(), ["Quit"]);
        menus.press("up");
        assert_eq!(menus.highlighted(), ["Print"]);
        menus.press("down");
        menus.press("down");
    }
}

#[sitka_gpui::test]
fn a_finger_highlights_the_row_it_lands_on(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let (open, close) = (menus.row("Open"), menus.row("Close"));
    menus.move_to(at(open, 30.));
    menus.touch(TouchPhase::Started, at(close, 30.));
    assert_eq!(menus.highlighted(), ["Close"]);
}

#[sitka_gpui::test]
fn a_tap_highlights_the_row_it_lands_on(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let recent = menus.row("Recent");
    menus.tap(at(recent, 30.));
    assert_eq!(menus.highlighted(), ["Recent"]);
    assert!(menus.try_row("Notes").is_some(), "a tap opens the submenu");

    // Another tap towards the submenu picks what it lands on.
    let save = menus.row("Save");
    menus.tap(at(save, 80.));
    assert_eq!(menus.picked(), 1);
    assert_eq!(menus.try_row("Save"), None);
}

/// Outside the menus, an open submenu stays open. Any other row loses the highlight.
#[sitka_gpui::test]
fn a_pointer_outside_the_menus_leaves_the_submenu_open(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus.open_dropdown();
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    let outside = point(px(700.), px(500.));
    menus.glide_to(at(recent, 30.));
    menus.glide_to(at(save, 80.));
    menus.move_to(outside);
    menus.wait(1000);
    assert_eq!(menus.highlighted(), ["Recent"]);

    menus.move_to(at(save, 80.));
    assert_eq!(menus.highlighted(), ["Save"]);
    menus.move_to(outside);
    assert_eq!(menus.highlighted(), Vec::<String>::new());
}

/// Moves from Recent towards its submenu's Photo and returns the rows that had the highlight, in
/// order.
fn rows_on_the_way_to_photo(menus: &mut Driver) -> Vec<String> {
    let recent = menus.row("Recent");
    menus.move_to(at(recent, 30.));
    let photo = menus.row("Photo");
    let mut rows: Vec<String> = menus
        .glide_to(at(photo, 6.))
        .into_iter()
        .filter_map(|step| step.into_iter().last())
        .collect();
    rows.dedup();
    rows
}

#[sitka_gpui::test]
fn an_application_can_turn_the_way_to_a_submenu_off(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let bar = menus
        .view
        .read_with(menus.cx, |view, _| view.menu_bar.clone());
    menus.cx.update(|cx| {
        let behavior = Behavior::global_mut(cx);
        behavior.submenu_cone = false.into();
        behavior.fill_gaps = false.into();
    });
    menus.open_dropdown();
    let rows = rows_on_the_way_to_photo(&mut menus);
    assert_eq!(rows, ["Recent", "Save", "Save As", "Close"]);
    menus.press("escape");
    // The menu bar's menu is narrower, so the way there ends before Close.
    menus.click(point(px(16.), px(16.)));
    let rows = rows_on_the_way_to_photo(&mut menus);
    assert_eq!(rows, ["Recent", "Save", "Save As"]);
    menus.press("escape");

    // A menu and a menu bar can turn it back on for themselves.
    menus
        .view
        .update(menus.cx, |view, _| view.submenu_cone = true.into());
    bar.update(menus.cx, |bar, cx| bar.set_submenu_cone(true, cx));
    menus.settle();
    menus.open_dropdown();
    assert_eq!(rows_on_the_way_to_photo(&mut menus), ["Recent", "Photo"]);
    menus.press("escape");
    menus.click(point(px(16.), px(16.)));
    assert_eq!(rows_on_the_way_to_photo(&mut menus), ["Recent", "Photo"]);
}

/// The setting of the first menu holds for the menus it opens.
#[sitka_gpui::test]
fn a_submenu_treats_the_pointer_as_its_menu_does(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    menus
        .view
        .update(menus.cx, |view, _| view.submenu_cone = false.into());
    menus.settle();
    menus.open_dropdown();
    let recent = menus.row("Recent");
    menus.move_to(at(recent, 150.));
    let older = menus.row("Older");
    menus.move_to(at(older, 40.));
    let report = menus.row("Report");
    let steps = menus.glide_to(at(report, 6.));
    assert!(
        steps.iter().any(|step| step == &["Recent", "Plan"]),
        "{steps:?}"
    );
}

#[sitka_gpui::test]
fn a_menu_can_wait_longer_for_a_pointer_that_stops(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let stop_delay = Duration::from_millis(1000);
    menus.view.update(menus.cx, |view, _| {
        view.submenu_cone = SubmenuCone::new().stop_delay(stop_delay).into()
    });
    menus.settle();
    menus.open_dropdown();
    let (recent, save) = (menus.row("Recent"), menus.row("Save"));
    menus.glide_to(at(recent, 30.));
    menus.glide_to(at(save, 80.));
    menus.wait(950);
    assert_eq!(menus.highlighted(), ["Recent"]);
    menus.wait(50);
    assert_eq!(menus.highlighted(), ["Save"]);
}

/// No number that an application gives makes a menu panic.
#[sitka_gpui::test]
fn odd_numbers_for_the_way_to_a_submenu_do_no_harm(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    for stop_delay in [Duration::ZERO, Duration::MAX] {
        for reach in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -50., f32::MAX] {
            let numbers = SubmenuCone::new().stop_delay(stop_delay).reach(px(reach));
            menus
                .cx
                .update(|cx| Behavior::global_mut(cx).submenu_cone = numbers.into());
            menus.open_dropdown();
            rows_on_the_way_to_photo(&mut menus);
            menus.wait(1000);
            menus.press("escape");
        }
    }
}

/// Moves the pointer with a button down, 8 px at a time, and lets go.
fn drag_and_release(menus: &mut Driver, button: MouseButton, to: Point<Pixels>) {
    let from = menus.pointer;
    let steps = ((to - from).magnitude() / 8.).ceil().max(1.) as usize;
    for step in 1..=steps {
        menus.wait(16);
        menus.pointer = from + (to - from) * (step as f32 / steps as f32);
        menus.send(MouseMoveEvent {
            position: menus.pointer,
            pressed_button: Some(button),
            modifiers: Default::default(),
        });
    }
    menus.send(MouseUpEvent {
        button,
        position: to,
        modifiers: Default::default(),
        click_count: 1,
    });
}

/// One press goes from the menu bar over a row with a submenu into the submenu.
#[sitka_gpui::test]
fn one_press_goes_through_a_submenu_to_its_row(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let title = point(px(16.), px(16.));
    menus.move_to(title);
    menus.mouse_down(title);
    let recent = menus.row("Recent");
    let button = MouseButton::Left;
    // Letting go on the row with the submenu leaves it open.
    drag_and_release(&mut menus, button, at(recent, 30.));
    assert_eq!(menus.highlighted(), ["Recent"]);
    assert_eq!(menus.picked(), 0);
    menus.press("escape");

    menus.move_to(title);
    menus.mouse_down(title);
    menus.move_to(at(recent, 30.));
    let draft = menus.row("Draft");
    drag_and_release(&mut menus, button, at(draft, 30.));
    assert_eq!(menus.picked(), 1);
    assert_eq!(menus.try_row("Recent"), None, "the menus close");
}

/// On the way to a submenu, the pointer is over rows that aren't lit. Letting go there chooses nothing.
#[sitka_gpui::test]
fn letting_go_on_the_way_to_a_submenu_chooses_nothing(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let title = point(px(16.), px(16.));
    menus.move_to(title);
    menus.mouse_down(title);
    let recent = menus.row("Recent");
    menus.move_to(at(recent, 30.));
    let save = menus.row("Save");
    drag_and_release(&mut menus, MouseButton::Left, at(save, 60.));
    assert_eq!(menus.highlighted(), ["Recent"]);
    assert_eq!(menus.picked(), 0);
    assert!(menus.try_row("Notes").is_some(), "the submenu stays open");
}

/// A right click opens a context menu, and so does a right press that goes on to a row.
#[sitka_gpui::test]
fn a_right_press_goes_on_to_a_row_of_a_context_menu(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let button = MouseButton::Right;
    let place = point(px(300.), px(200.));
    for (to, picked, stays) in [
        // A click, and one that slips onto the first row.
        (place, 0, true),
        (place + point(px(6.), px(6.)), 0, true),
        (place + point(px(40.), px(20.)), 1, false),
        (point(px(700.), px(150.)), 1, false),
    ] {
        menus.move_to(place);
        menus.right_press(place);
        assert!(menus.try_row("New").is_some());
        drag_and_release(&mut menus, button, to);
        assert_eq!(menus.picked(), picked, "{to:?}");
        assert_eq!(menus.try_row("New").is_some(), stays, "{to:?}");
        menus.press("escape");
    }
}

/// A press that goes along the menu bar opens one menu after the other.
#[cfg(not(target_os = "macos"))]
#[sitka_gpui::test]
fn a_press_goes_along_the_menu_bar(cx: &mut TestAppContext) {
    let mut menus = Driver::new(cx);
    let title = point(px(16.), px(16.));
    menus.move_to(title);
    menus.mouse_down(title);
    assert!(menus.try_row("Save").is_some());
    let edit = title + point(px(40.), px(0.));
    menus.move_to(edit);
    assert!(menus.try_row("Undo").is_some());
    let redo = menus.row("Redo");
    drag_and_release(&mut menus, MouseButton::Left, at(redo, 20.));
    assert_eq!(menus.picked(), 1);
    assert_eq!(menus.try_row("Undo"), None);
}
