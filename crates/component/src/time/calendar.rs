use std::rc::Rc;

use chrono::{Datelike as _, NaiveDate, Weekday};
use gpui::{
    App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, Pixels, Rems,
    RenderOnce, SharedString, StyleRefinement, Styled, Window, div, prelude::FluentBuilder as _,
    px, relative, rems, transparent_black,
};
use rust_i18n::t;

use crate::{ActiveTheme, Icon, IconName, Sizable, Size, StyledExt as _, ThemeStyled as _};

use gpui_base::behavior::{HoldToRepeat, Setting};
use gpui_base::{Calendar as BaseCalendar, CalendarItemKind, CalendarRangePart};
pub use gpui_base::{CalendarEvent, CalendarState, CalendarView, Date, Matcher};

/// The calendar's padding and border.
const FRAME: Pixels = px(13.);

fn month_name(month: i32) -> SharedString {
    match month {
        1 => t!("Calendar.month.January"),
        2 => t!("Calendar.month.February"),
        3 => t!("Calendar.month.March"),
        4 => t!("Calendar.month.April"),
        5 => t!("Calendar.month.May"),
        6 => t!("Calendar.month.June"),
        7 => t!("Calendar.month.July"),
        8 => t!("Calendar.month.August"),
        9 => t!("Calendar.month.September"),
        10 => t!("Calendar.month.October"),
        11 => t!("Calendar.month.November"),
        12 => t!("Calendar.month.December"),
        _ => "".into(),
    }
    .into()
}

fn weekday_name(weekday: i32) -> SharedString {
    match weekday {
        0 => t!("Calendar.weekday.0"),
        1 => t!("Calendar.weekday.1"),
        2 => t!("Calendar.weekday.2"),
        3 => t!("Calendar.weekday.3"),
        4 => t!("Calendar.weekday.4"),
        5 => t!("Calendar.weekday.5"),
        _ => t!("Calendar.weekday.6"),
    }
    .into()
}

/// A day in words, for screen readers.
fn day_name(day: NaiveDate) -> SharedString {
    t!(
        "Calendar.date",
        weekday = weekday_name(day.weekday().num_days_from_sunday() as i32),
        month = month_name(day.month() as i32),
        number = day.month(),
        day = day.day(),
        year = day.year()
    )
    .into()
}

fn month_title(year: i32, month: u32) -> SharedString {
    t!(
        "Calendar.title",
        month = month_name(month as i32),
        number = month,
        year = year
    )
    .into()
}

/// The side of a day, in rem.
fn cell_size(size: Size) -> f32 {
    match size {
        Size::Small => 1.75,
        Size::Large => 2.5,
        _ => 2.,
    }
}

/// The width of months beside each other without the calendar's padding. They're 1 rem apart.
pub(crate) fn months_width(size: Size, count: usize) -> Rems {
    let count = count.max(1) as f32;
    rems(cell_size(size) * 7. * count + count - 1.)
}

fn uses_compact_text(kind: CalendarItemKind) -> bool {
    kind == CalendarItemKind::Month
}

/// Styled facade for the complete behavior and structure in `gpui-base`.
#[derive(IntoElement)]
pub struct Calendar {
    id: ElementId,
    size: Size,
    state: Entity<CalendarState>,
    style: StyleRefinement,
    number_of_months: usize,
    first_day_of_week: Weekday,
    hold_to_repeat: Setting<HoldToRepeat>,
    accessibility_label: Option<SharedString>,
    on_pick: Option<OnPick>,
}

type OnPick = Rc<dyn Fn(Date, &mut Window, &mut App)>;

impl Calendar {
    pub fn new(state: &Entity<CalendarState>) -> Self {
        Self {
            id: ("calendar", state.entity_id()).into(),
            size: Size::default(),
            state: state.clone(),
            style: StyleRefinement::default(),
            number_of_months: 1,
            first_day_of_week: Weekday::Sun,
            hold_to_repeat: Setting::Inherit,
            accessibility_label: None,
            on_pick: None,
        }
    }
    /// Names the calendar for screen readers.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
    /// Calls `on_pick` for each day or range that the user chooses. Unlike [`CalendarEvent::Selected`], it's
    /// also called for the one that's chosen already.
    pub fn on_pick(mut self, on_pick: impl Fn(Date, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(on_pick));
        self
    }
    /// Sets how the arrows repeat while they're held. See [`gpui_base::Calendar::hold_to_repeat`].
    pub fn hold_to_repeat(mut self, hold_to_repeat: impl Into<Setting<HoldToRepeat>>) -> Self {
        self.hold_to_repeat = hold_to_repeat.into();
        self
    }
    pub fn number_of_months(mut self, count: usize) -> Self {
        self.number_of_months = count;
        self
    }
    /// Set the first day of the week for the calendar.
    pub fn first_day_of_week(mut self, day: Weekday) -> Self {
        self.first_day_of_week = day;
        self
    }
}
impl Sizable for Calendar {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = size.into();
        self
    }
}
impl Styled for Calendar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Calendar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size;
        let cell = cell_size(size);
        let months = months_width(size, self.number_of_months).to_pixels(window.rem_size());
        let padding = rems(0.75);
        BaseCalendar::new(self.id, &self.state)
            .number_of_months(self.number_of_months)
            .first_day_of_week(self.first_day_of_week)
            .hold_to_repeat(self.hold_to_repeat)
            .when_some(self.accessibility_label, |this, label| {
                this.accessibility_label(label)
            })
            .when_some(self.on_pick, |this, on_pick| {
                this.on_pick(move |date, window, cx| on_pick(date, window, cx))
            })
            .item_name(|kind, value| match kind {
                CalendarItemKind::Previous => t!("Calendar.previous").into(),
                CalendarItemKind::Next => t!("Calendar.next").into(),
                CalendarItemKind::MonthToggle | CalendarItemKind::Month => month_name(value),
                CalendarItemKind::Weekday => weekday_name(value),
                _ => value.to_string().into(),
            })
            .day_name(day_name)
            .month_title(month_title)
            .focus_ring(|window, cx| {
                div()
                    .size_full()
                    .rounded_inside(cx.theme().radius_lg, FRAME)
                    .focus_ring_style(window, cx)
                    .into_any_element()
            })
            .label(|kind, value| match kind {
                CalendarItemKind::Previous => "‹".into(),
                CalendarItemKind::Next => "›".into(),
                CalendarItemKind::MonthToggle | CalendarItemKind::Month => month_name(value),
                CalendarItemKind::Weekday => match value {
                    0 => t!("Calendar.week.0"),
                    1 => t!("Calendar.week.1"),
                    2 => t!("Calendar.week.2"),
                    3 => t!("Calendar.week.3"),
                    4 => t!("Calendar.week.4"),
                    5 => t!("Calendar.week.5"),
                    _ => t!("Calendar.week.6"),
                }
                .into(),
                _ => value.to_string().into(),
            })
            .item(move |item, state, window, cx| {
                let item = match state.kind() {
                    CalendarItemKind::Previous => item
                        .clear_children()
                        .child(Icon::new(IconName::ChevronLeft).size_4()),
                    CalendarItemKind::Next => item
                        .clear_children()
                        .child(Icon::new(IconName::ChevronRight).size_4()),
                    _ => item,
                };
                item.size(rems(cell))
                    .rounded_inside(cx.theme().radius_lg, FRAME)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(
                        state.kind() != CalendarItemKind::Weekday,
                        |this| match size {
                            Size::Small => this.text_xs(),
                            _ => this.text_sm(),
                        },
                    )
                    .when(state.kind() == CalendarItemKind::Weekday, |this| {
                        this.text_xs()
                            .font_normal()
                            .text_color(cx.theme().muted_foreground)
                    })
                    .when(uses_compact_text(state.kind()), |this| this.text_xs())
                    .when(
                        matches!(
                            state.kind(),
                            CalendarItemKind::MonthToggle | CalendarItemKind::YearToggle
                        ),
                        |this| this.text_sm().font_medium(),
                    )
                    .when(
                        matches!(
                            state.kind(),
                            CalendarItemKind::Month | CalendarItemKind::MonthToggle
                        ),
                        |this| {
                            this.when(state.kind() == CalendarItemKind::Month, |this| {
                                this.w_full().my_1()
                            })
                            .when(state.kind() == CalendarItemKind::MonthToggle, |this| {
                                this.w_auto().px_2()
                            })
                        },
                    )
                    .when(
                        matches!(
                            state.kind(),
                            CalendarItemKind::Year | CalendarItemKind::YearToggle
                        ),
                        |this| {
                            this.when(state.kind() == CalendarItemKind::Year, |this| {
                                this.w_full().my_1()
                            })
                            .when(state.kind() == CalendarItemKind::YearToggle, |this| {
                                this.w_auto().px_2()
                            })
                        },
                    )
                    .when(state.is_muted(), |this| {
                        this.text_color(cx.theme().muted_foreground)
                    })
                    .when(state.is_in_range(), |this| {
                        this.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    // A range is one straight band.
                    .when(
                        state.part_of_range() == Some(CalendarRangePart::Middle),
                        |this| this.rounded_none(),
                    )
                    .when(
                        !state.is_active()
                            && !state.is_disabled()
                            && state.kind() != CalendarItemKind::Weekday,
                        |this| {
                            this.hover(|this| {
                                this.bg(cx.theme().tokens.secondary_hover)
                                    .text_color(cx.theme().foreground)
                            })
                        },
                    )
                    .when(state.is_active(), |this| {
                        this.text_color(cx.theme().primary_foreground).map(|this| {
                            match state.part_of_range() {
                                Some(part) => {
                                    this.bg(transparent_black()).backdrop(range_end(part, cx))
                                }
                                None => this.bg(cx.theme().tokens.primary),
                            }
                        })
                    })
                    .when(state.is_today() && !state.is_active(), |this| {
                        this.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    })
                    // Only the text, so the band of a range is even.
                    .when(state.is_disabled(), |this| {
                        let ink = match () {
                            _ if state.is_active() => cx.theme().primary_foreground,
                            _ if state.is_in_range() || state.is_today() => {
                                cx.theme().accent_foreground
                            }
                            _ => cx.theme().muted_foreground,
                        };
                        this.text_color(ink.opacity(0.5))
                    })
                    // The ring of a day is above the days beside it.
                    .when(
                        state.is_focus_visible() && state.kind() != CalendarItemKind::Day,
                        |this| this.focus_ring_style(window, cx),
                    )
                    .into_any_element()
            })
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius_lg)
            .p(padding)
            .gap_0p5()
            // The weekdays and six weeks.
            .min_body_height(rems(cell * 7.))
            .w(months + padding.to_pixels(window.rem_size()) * 2. + px(2.))
            .refine_style(&self.style)
    }
}

/// The first or the last day of a range. The band goes on behind its inner half.
fn range_end(part: CalendarRangePart, cx: &App) -> impl IntoElement {
    let fill = || div().absolute().inset_0();
    div()
        .absolute()
        .inset_0()
        .child(fill().bg(cx.theme().accent).map(|this| match part {
            CalendarRangePart::First => this.left(relative(0.5)),
            _ => this.right(relative(0.5)),
        }))
        .child(
            fill()
                .rounded_inside(cx.theme().radius_lg, FRAME)
                .bg(cx.theme().tokens.primary),
        )
}

#[cfg(test)]
mod tests {
    use super::{CalendarItemKind, Date, uses_compact_text};
    use chrono::NaiveDate;

    #[test]
    fn date_display_is_stable() {
        assert_eq!(
            Date::Single(Some(NaiveDate::from_ymd_opt(2024, 8, 3).unwrap())).to_string(),
            "2024-08-03"
        );
        assert_eq!(Date::Single(None).to_string(), "nil");
    }

    #[test]
    fn only_month_options_use_compact_text() {
        assert!(uses_compact_text(CalendarItemKind::Month));
        assert!(!uses_compact_text(CalendarItemKind::MonthToggle));
        assert!(!uses_compact_text(CalendarItemKind::Day));
    }
}
