use chrono::NaiveDate;
use sitka_gpui::component::{
    Size,
    calendar::{Calendar, CalendarState, CalendarView, Date},
};

use super::*;

/// A range over three weeks, one that begins at the end of a week, and one of a single day.
struct Ranges(Vec<Entity<CalendarState>>);

impl Render for Ranges {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = [Size::Medium, Size::Small, Size::Large];
        let calendars = self.0.iter().zip(sizes);
        page(cx)
            .flex_row()
            .items_start()
            .children(calendars.map(|(calendar, size)| Calendar::new(calendar).with_size(size)))
    }
}

#[test]
fn a_range_is_one_band() {
    for (name, mode, scale) in [
        ("calendar-range", ThemeMode::Light, 1.),
        ("calendar-range-2x", ThemeMode::Light, 2.),
        ("calendar-range-dark", ThemeMode::Dark, 2.),
    ] {
        let mut app = app(mode);
        let window = open(&mut app, (840., 380.), scale, |window, cx| {
            let ranges = [(8, 23), (12, 14), (15, 15)];
            Ranges(
                ranges
                    .map(|(first, last)| {
                        cx.new(|cx| {
                            let day = |day| NaiveDate::from_ymd_opt(2026, 9, day);
                            let mut calendar = CalendarState::new(window, cx);
                            if first == 8 {
                                // Sundays can't be chosen, and the band goes on through them.
                                calendar = calendar.disabled_matcher(vec![0]);
                            }
                            calendar.set_date(Date::Range(day(first), day(last)), window, cx);
                            calendar
                        })
                    })
                    .into(),
            )
        });
        goldens().assert(name, &app.capture(window).unwrap());
    }
}

/// Two months with their names over them, and a list of months. The arrow keys have gone to a day in the
/// range, whose ring is above the days beside it, and to a month.
struct Keys([Entity<CalendarState>; 2]);

impl Render for Keys {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let [months, list] = &self.0;
        page(cx)
            .flex_row()
            .items_start()
            .child(Calendar::new(months).number_of_months(2))
            .child(Calendar::new(list))
    }
}

#[test]
fn the_keys_show_where_they_are() {
    for (mode, suffix) in [(ThemeMode::Light, ""), (ThemeMode::Dark, "-dark")] {
        for (index, name) in ["calendar-focus", "calendar-focus-month"]
            .iter()
            .enumerate()
        {
            let mut app = app(mode);
            app.update(|cx| cx.set_reduce_motion(true));
            let mut handles = Vec::new();
            let window = open(&mut app, (840., 380.), SCALE, |window, cx| {
                let day = |month, day| NaiveDate::from_ymd_opt(2026, month, day);
                let calendars = [CalendarView::Day, CalendarView::Month].map(|view| {
                    cx.new(|cx| {
                        let mut calendar = CalendarState::new(window, cx);
                        calendar.set_date(Date::Range(day(10, 14), day(11, 10)), window, cx);
                        calendar.set_view(view);
                        handles.push(calendar.focus_handle.clone());
                        calendar
                    })
                });
                Keys(calendars)
            });
            let focus = handles[index].clone();
            act(&mut app, window, |window, cx| focus.focus(window, cx));
            for key in ["down", "right"] {
                act(&mut app, window, |window, cx| {
                    window.dispatch_keystroke(sitka_gpui::Keystroke::parse(key).unwrap(), cx);
                });
            }
            goldens().assert(&format!("{name}{suffix}"), &app.capture(window).unwrap());
        }
    }
}
