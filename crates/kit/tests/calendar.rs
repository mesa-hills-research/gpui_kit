//! A Calendar and a DatePicker by mouse, by key, and for screen readers.
mod common;

use sitka_gpui::component::{
    Disableable as _,
    button::Button,
    calendar::{Calendar, CalendarEvent, CalendarState, Date},
    date_picker::{DatePicker, DatePickerEvent, DatePickerState},
    input::{Input, InputState},
};
use sitka_gpui::test::TestWindowExt as _;
use sitka_gpui::{
    AnyWindowHandle, App, AppContext as _, Context, ElementId, Entity, InputEvent, KeyDownEvent,
    KeyUpEvent, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, Role,
    TestAppContext, Window,
    base::test_support::{ElementSnapshot, snapshots},
    div,
    prelude::*,
    px, size,
};
use std::{cell::RefCell, rc::Rc};

fn day(text: &str) -> chrono::NaiveDate {
    text.parse().unwrap()
}

fn range(first: &str, last: &str) -> Date {
    Date::Range(Some(day(first)), Some(day(last)))
}

/// What the application heard.
type Log = Rc<RefCell<Vec<String>>>;

struct Months {
    calendar: Entity<CalendarState>,
    count: usize,
    log: Log,
}

impl Render for Months {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        div()
            .size_full()
            .child(Button::new("before").label("Before"))
            .child(
                Calendar::new(&self.calendar)
                    .accessibility_label("Release day")
                    .number_of_months(self.count)
                    .on_pick(move |date, _, _| log.borrow_mut().push(format!("picked {date}"))),
            )
            .child(Button::new("after").label("After"))
    }
}

struct Hand<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    log: Log,
}

impl<'a> Hand<'a> {
    fn new<V: Render>(
        cx: &'a mut TestAppContext,
        build: impl FnOnce(Log, &mut Window, &mut App) -> Entity<V>,
    ) -> Self {
        cx.update(sitka_gpui::init);
        cx.update(|cx| cx.set_reduce_motion(true));
        let log = Log::default();
        let (window, _) = common::open_window(cx, Some(size(px(800.), px(700.))), |window, cx| {
            build(log.clone(), window, cx)
        });
        let mut hand = Self {
            cx,
            window: window.into(),
            log,
        };
        hand.update(|window, _| window.activate_window());
        hand.update(|_, _| {});
        hand
    }

    /// A calendar with some months and a date.
    fn open(cx: &'a mut TestAppContext, count: usize, date: Date) -> (Self, Entity<CalendarState>) {
        let mut made = None;
        let hand = Self::new(cx, |log, window, cx| {
            let calendar = cx.new(|cx| {
                let mut calendar = CalendarState::new(window, cx);
                calendar.set_date(date, window, cx);
                calendar
            });
            made = Some(calendar.clone());
            let heard = log.clone();
            cx.subscribe(&calendar, move |_, event: &CalendarEvent, _| {
                let CalendarEvent::Selected(date) = event;
                heard.borrow_mut().push(format!("selected {date}"));
            })
            .detach();
            cx.new(|_| Months {
                calendar,
                count,
                log,
            })
        });
        (hand, made.unwrap())
    }

    fn update<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let result = self
            .cx
            .update_window(self.window, |_, window, cx| act(window, cx))
            .unwrap();
        self.cx.run_until_parked();
        self.cx
            .update_window(self.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        self.cx.run_until_parked();
        result
    }

    fn send(&mut self, event: impl InputEvent) {
        let event = event.to_platform_input();
        self.update(|window, cx| {
            window.dispatch_event(event, cx);
        });
    }

    fn click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        self.update(|window, cx| window.click(id, cx));
    }

    /// Two clicks on the place where `id` is before them.
    fn double_click(&mut self, id: impl Into<ElementId>) {
        let id = id.into();
        let position = self.update(|window, _| window.find(id).bounds().center());
        self.send(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        });
        for click_count in 1..=2 {
            self.send(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count,
                first_mouse: false,
            });
            self.send(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count,
            });
        }
    }

    fn key_down(&mut self, key: &str) {
        self.send(KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        });
    }

    fn keys(&mut self, keys: &str) {
        for key in keys.split(' ') {
            self.key_down(key);
            self.send(KeyUpEvent {
                keystroke: Keystroke::parse(key).unwrap(),
            });
        }
    }

    fn all(&mut self) -> Vec<ElementSnapshot> {
        self.update(|window, _| snapshots(window))
    }

    fn find(&mut self, id: impl Into<ElementId>) -> ElementSnapshot {
        let id = id.into();
        self.update(|window, _| window.find(id))
    }

    /// The name of the button or the cell that has the focus.
    fn focused(&mut self) -> String {
        let mut focused = self.all();
        focused.retain(|one| {
            matches!(
                one.role(),
                Some(Role::Button | Role::GridCell | Role::ComboBox)
            ) && one.focused() == Some(true)
        });
        let deepest = focused.into_iter().max_by_key(|one| one.path().len());
        let name = deepest.and_then(|one| one.label().map(str::to_owned));
        name.unwrap_or_default()
    }

    fn heard(&mut self) -> Vec<String> {
        self.log.take()
    }
}

#[sitka_gpui::test]
fn the_arrows_go_from_day_to_day(cx: &mut TestAppContext) {
    let (mut hand, calendar) = Hand::open(cx, 1, day("2026-09-15").into());
    hand.keys("tab");
    // The days are one tab stop, after the arrows and the names.
    for name in ["Previous", "September", "2026", "Next"] {
        hand.keys("tab");
        assert_eq!(hand.focused(), name);
    }
    hand.keys("tab");
    assert_eq!(hand.focused(), "Tuesday, September 15, 2026");
    for (key, name) in [
        ("right", "Wednesday, September 16, 2026"),
        ("down", "Wednesday, September 23, 2026"),
        ("left", "Tuesday, September 22, 2026"),
        ("home", "Sunday, September 20, 2026"),
        ("end", "Saturday, September 26, 2026"),
        ("down", "Saturday, October 3, 2026"),
        ("up", "Saturday, September 26, 2026"),
        ("pagedown", "Monday, October 26, 2026"),
        ("shift-pageup", "Sunday, October 26, 2025"),
        ("pageup", "Friday, September 26, 2025"),
    ] {
        hand.keys(key);
        assert_eq!(hand.focused(), name, "{key}");
    }
    assert_eq!(hand.heard(), [""; 0]);
    hand.keys("enter");
    assert_eq!(hand.heard(), ["picked 2025-09-26", "selected 2025-09-26"]);
    // The day that's chosen already isn't news.
    hand.keys("space");
    assert_eq!(hand.heard(), ["picked 2025-09-26"]);
    hand.keys("tab");
    assert_eq!(hand.focused(), "After");
    hand.keys("shift-tab");
    assert_eq!(hand.focused(), "Friday, September 26, 2025");

    // The day that the application sets is where the keys go on.
    hand.update(|window, cx| {
        calendar.update(cx, |calendar, cx| {
            calendar.set_date(day("2025-09-04"), window, cx)
        })
    });
    assert_eq!(hand.focused(), "Thursday, September 4, 2025");
}

#[sitka_gpui::test]
fn the_keys_choose_a_month_and_a_year(cx: &mut TestAppContext) {
    let (mut hand, calendar) = Hand::open(cx, 1, day("2031-11-30").into());
    let shown = |hand: &mut Hand| {
        calendar.read_with(hand.cx, |calendar, _| {
            (calendar.current_year(), calendar.current_month())
        })
    };
    hand.keys("tab tab tab");
    assert_eq!(hand.focused(), "November");
    hand.keys("enter");
    assert_eq!(hand.find("calendar-MonthToggle").expanded(), Some(true));
    assert_eq!(hand.focused(), "November");
    assert_eq!(hand.find("calendar-month-11").selected(), Some(true));
    // It stops at the ends of the year.
    for (key, name) in [
        ("right", "December"),
        ("right", "December"),
        ("home", "October"),
        ("up", "July"),
        ("up", "April"),
        ("end", "June"),
        ("up", "March"),
        ("up", "March"),
        ("left", "February"),
    ] {
        hand.keys(key);
        assert_eq!(hand.focused(), name, "{key}");
    }
    // There's no other page of months, but the arrows stay where they are.
    hand.click("calendar-next");
    assert_eq!(hand.focused(), "February");
    hand.keys("enter");
    assert_eq!(shown(&mut hand), (2031, 2));
    assert_eq!(hand.focused(), "Saturday, February 1, 2031");

    // The list of years opens at the year that shows.
    hand.click("calendar-YearToggle");
    assert_eq!(hand.focused(), "2031");
    assert_eq!(hand.find("calendar-year-2031").selected(), Some(true));
    let first = calendar.read_with(hand.cx, |calendar, _| calendar.years_on_page()[0]);
    for (key, year) in [
        ("home", first + (2031 - first) / 5 * 5),
        ("end", first + (2031 - first) / 5 * 5 + 4),
        ("pagedown", first + (2031 - first) / 5 * 5 + 24),
    ] {
        hand.keys(key);
        assert_eq!(hand.focused(), year.to_string(), "{key}");
    }
    let year = hand.focused();
    hand.keys("space");
    assert_eq!(shown(&mut hand), (year.parse().unwrap(), 2));
}

#[sitka_gpui::test]
fn a_press_moves_the_months_no_more_than_it_has_to(cx: &mut TestAppContext) {
    let (mut hand, calendar) = Hand::open(cx, 2, day("2026-10-15").into());
    let first = |hand: &mut Hand| calendar.read_with(hand.cx, |it, _| it.current_month());
    // November is the second month, and stays there.
    hand.click("calendar-2026-11-20-1-2");
    assert_eq!(first(&mut hand), 10);
    assert_eq!(hand.focused(), "Friday, November 20, 2026");
    // The last week of November goes on in December.
    hand.click("calendar-2026-12-03-1-4");
    assert_eq!(first(&mut hand), 11);
    hand.keys("up");
    assert_eq!(first(&mut hand), 11);
    hand.keys("pageup pageup");
    assert_eq!(hand.focused(), "Saturday, September 26, 2026");
    assert_eq!(first(&mut hand), 9);
    // The same holds for a date that the application sets.
    hand.update(|window, cx| {
        calendar.update(cx, |it, cx| it.set_date(day("2026-10-01"), window, cx))
    });
    assert_eq!(first(&mut hand), 9);
}

#[sitka_gpui::test]
fn a_range_without_its_last_day_is_given_up(cx: &mut TestAppContext) {
    let (mut hand, calendar) = Hand::open(cx, 1, range("2026-09-08", "2026-09-10"));
    let date = |hand: &mut Hand| calendar.read_with(hand.cx, |it, _| it.date());
    hand.click("calendar-2026-09-22-0-3");
    assert_eq!(date(&mut hand), Date::Range(Some(day("2026-09-22")), None));
    hand.keys("right escape");
    assert_eq!(date(&mut hand), range("2026-09-08", "2026-09-10"));
    assert_eq!(hand.focused(), "Wednesday, September 23, 2026");

    // The focus goes elsewhere.
    hand.keys("enter tab");
    assert_eq!(hand.focused(), "After");
    assert_eq!(date(&mut hand), range("2026-09-08", "2026-09-10"));
    assert_eq!(hand.heard(), [""; 0]);

    // The keys choose both days. An earlier one begins again.
    hand.keys("shift-tab enter up enter right right enter");
    assert_eq!(date(&mut hand), range("2026-09-16", "2026-09-18"));
    assert_eq!(
        hand.heard(),
        [
            "picked 2026-09-16 - 2026-09-18",
            "selected 2026-09-16 - 2026-09-18"
        ]
    );
    // The same range again.
    hand.click("calendar-2026-09-16-0-2");
    hand.click("calendar-2026-09-18-0-2");
    assert_eq!(hand.heard(), ["picked 2026-09-16 - 2026-09-18"]);
}

/// The first click shows October, and its 30th is then where the 2nd was.
#[sitka_gpui::test]
fn a_double_click_chooses_one_day(cx: &mut TestAppContext) {
    let (mut hand, calendar) = Hand::open(cx, 1, day("2026-09-15").into());
    hand.double_click("calendar-2026-10-02-0-4");
    let date = calendar.read_with(hand.cx, |it, _| it.date());
    assert_eq!(date, day("2026-10-02").into());
    assert_eq!(hand.focused(), "Friday, October 2, 2026");
    assert_eq!(hand.heard(), ["picked 2026-10-02", "selected 2026-10-02"]);
}

struct Form {
    date: Entity<DatePickerState>,
    note: Entity<InputState>,
    is_cleanable: bool,
    is_disabled: bool,
    log: Log,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let log = self.log.clone();
        let button = move |id: &'static str| {
            let log = log.clone();
            Button::new(id)
                .label(id)
                .w_full()
                .on_click(move |_, _, _| log.borrow_mut().push(id.into()))
        };
        div()
            .size_full()
            .child(
                DatePicker::new(&self.date)
                    .cleanable(self.is_cleanable)
                    .disabled(self.is_disabled),
            )
            .children(["one", "two", "three", "four", "five", "six"].map(button))
            .child(div().pt(px(300.)).child(Input::new(&self.note).id("note")))
    }
}

impl<'a> Hand<'a> {
    fn open_picker(
        cx: &'a mut TestAppContext,
        date: Date,
    ) -> (Self, Entity<Form>, Entity<DatePickerState>) {
        let mut made = None;
        let hand = Self::new(cx, |log, window, cx| {
            let state = cx.new(|cx| {
                let mut state = match date.is_single() {
                    true => DatePickerState::new(window, cx),
                    false => DatePickerState::range(window, cx),
                };
                state.set_date(date, window, cx);
                state
            });
            let heard = log.clone();
            cx.subscribe(&state, move |state, _: &DatePickerEvent, cx| {
                let date = state.read(cx).date();
                heard.borrow_mut().push(format!("changed to {date}"));
            })
            .detach();
            let form = cx.new(|cx| Form {
                date: state.clone(),
                note: cx.new(|cx| InputState::new(window, cx)),
                is_cleanable: false,
                is_disabled: false,
                log,
            });
            made = Some((form.clone(), state));
            form
        });
        let (form, state) = made.unwrap();
        (hand, form, state)
    }

    fn is_open(&mut self) -> bool {
        let mut pickers = self.all();
        pickers.retain(|one| one.role() == Some(Role::ComboBox));
        assert_eq!(pickers.len(), 1);
        pickers[0].expanded() == Some(true)
    }

    fn has_picker_focus(&mut self) -> bool {
        let mut buttons = self.all();
        buttons.retain(|one| {
            matches!(one.role(), Some(Role::Button | Role::GridCell)) && one.focused() == Some(true)
        });
        buttons.is_empty()
    }
}

#[sitka_gpui::test]
fn a_date_picker_gives_its_calendar_the_keys(cx: &mut TestAppContext) {
    let (mut hand, _, state) = Hand::open_picker(cx, day("2026-09-15").into());
    hand.keys("tab");
    for key in ["enter", "space", "down"] {
        // A key that's held opens it, and chooses nothing.
        for _ in 0..3 {
            hand.key_down(key);
        }
        hand.keys(key);
        assert!(hand.is_open(), "{key}");
        hand.keys("escape");
        assert!(!hand.is_open(), "{key}");
        assert!(hand.has_picker_focus(), "{key}");
        assert_eq!(hand.heard(), [""; 0], "{key}");
    }
    hand.keys("enter");
    assert_eq!(hand.focused(), "Tuesday, September 15, 2026");
    hand.keys("pagedown right enter");
    assert!(!hand.is_open());
    assert!(hand.has_picker_focus());
    assert_eq!(hand.heard(), ["changed to 2026-10-16"]);

    // It opens at the chosen day, and that day again closes it without a change.
    hand.keys("enter pageup pageup escape enter");
    assert_eq!(hand.focused(), "Friday, October 16, 2026");
    hand.keys("enter");
    assert!(!hand.is_open());
    assert_eq!(hand.heard(), [""; 0]);

    // Tab goes on from the picker.
    hand.keys("enter tab");
    assert!(!hand.is_open());
    assert_eq!(hand.focused(), "one");
    // So does a press on another control.
    hand.keys("shift-tab enter");
    assert!(hand.is_open());
    hand.click("note");
    assert!(!hand.is_open());
    assert_eq!(hand.find("note").focused(), Some(true));
    assert_eq!(hand.heard(), [""; 0]);
    let date = state.read_with(hand.cx, |state, _| state.date());
    assert_eq!(date, day("2026-10-16").into());
}

#[sitka_gpui::test]
fn escape_gives_up_a_range_before_it_closes_the_picker(cx: &mut TestAppContext) {
    let chosen = range("2026-09-08", "2026-09-10");
    let (mut hand, _, state) = Hand::open_picker(cx, chosen);
    hand.keys("tab enter down enter escape");
    assert!(hand.is_open());
    hand.keys("escape");
    assert!(!hand.is_open());
    assert_eq!(state.read_with(hand.cx, |state, _| state.date()), chosen);
    assert_eq!(hand.heard(), [""; 0]);
    hand.keys("enter enter right enter");
    assert_eq!(hand.heard(), ["changed to 2026-09-08 - 2026-09-09"]);
}

#[sitka_gpui::test]
fn delete_clears_a_date_picker_that_can_be_cleared(cx: &mut TestAppContext) {
    let (mut hand, form, state) = Hand::open_picker(cx, day("2026-09-15").into());
    let date = |hand: &mut Hand| state.read_with(hand.cx, |state, _| state.date());
    hand.keys("tab delete backspace");
    assert_eq!(date(&mut hand), day("2026-09-15").into());
    hand.update(|_, cx| {
        form.update(cx, |form, cx| {
            form.is_cleanable = true;
            cx.notify();
        })
    });
    // In the calendar the key is no longer the control's.
    hand.keys("enter delete");
    assert_eq!(date(&mut hand), day("2026-09-15").into());
    hand.keys("escape delete delete");
    assert_eq!(date(&mut hand), Date::Single(None));
    assert_eq!(hand.heard(), ["changed to nil"]);
}

#[sitka_gpui::test]
fn a_double_click_on_a_day_goes_no_further(cx: &mut TestAppContext) {
    let (mut hand, _, _) = Hand::open_picker(cx, day("2026-09-15").into());
    hand.keys("tab enter");
    hand.double_click("calendar-2026-09-02-0-0");
    assert!(!hand.is_open());
    assert_eq!(hand.heard(), ["changed to 2026-09-02"]);
    // The next click is an ordinary one.
    hand.click("three");
    assert_eq!(hand.heard(), ["three"]);
}

#[sitka_gpui::test]
fn a_date_picker_that_was_disabled_stays_closed(cx: &mut TestAppContext) {
    let (mut hand, form, _) = Hand::open_picker(cx, day("2026-09-15").into());
    hand.keys("tab enter");
    for is_disabled in [true, false] {
        hand.update(|_, cx| {
            form.update(cx, |form, cx| {
                form.is_disabled = is_disabled;
                cx.notify();
            })
        });
        assert!(!hand.is_open(), "{is_disabled}");
    }
}
