use crate::TestSupportExt as _;
use std::{rc::Rc, time::Duration};

use crate::{
    actions::{
        Cancel, SelectDown, SelectFirst, SelectLast, SelectLeft, SelectPageDown, SelectPageUp,
        SelectRight, SelectUp,
    },
    behavior::{Behavior, HoldToRepeat, Setting},
    h_flex, last_press_was_key, repeat_while_held,
    styled::StyledExt as _,
    v_flex,
};
use chrono::{Datelike, Local, NaiveDate, Weekday};
use gpui::{
    Action, AnyElement, App, ClickEvent, Context, Div, ElementId, Empty, Entity, EventEmitter,
    FocusHandle, InteractiveElement, IntoElement, KeyBinding, Length, MouseButton, ParentElement,
    Render, RenderOnce, Role, SharedString, Stateful, StatefulInteractiveElement, StyleRefinement,
    Styled, Subscription, Task, Window, accesskit, actions, div, prelude::FluentBuilder as _, px,
    relative, rems,
};

mod steps;
use steps::{MONTHS, Step, first_of, month_of, step_cell, step_day, year_and_month};

const CONTEXT: &str = "Calendar";
/// The key context of a calendar with a range that has only its first day.
const UNFINISHED: &str = "CalendarRange";

actions!(calendar, [SelectPreviousYear, SelectNextYear]);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
        KeyBinding::new("pageup", SelectPageUp, Some(CONTEXT)),
        KeyBinding::new("pagedown", SelectPageDown, Some(CONTEXT)),
        KeyBinding::new("shift-pageup", SelectPreviousYear, Some(CONTEXT)),
        KeyBinding::new("shift-pagedown", SelectNextYear, Some(CONTEXT)),
        // Otherwise Escape is for the popup or the dialog around the calendar.
        KeyBinding::new("escape", Cancel, Some(UNFINISHED)),
    ]);
}

/// A controlled calendar value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Date {
    Single(Option<NaiveDate>),
    Range(Option<NaiveDate>, Option<NaiveDate>),
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Single(Some(date)) => write!(f, "{date}"),
            Self::Single(None) | Self::Range(None, None) => write!(f, "nil"),
            Self::Range(Some(start), Some(end)) => write!(f, "{start} - {end}"),
            Self::Range(Some(start), None) => write!(f, "{start} - nil"),
            Self::Range(None, Some(end)) => write!(f, "nil - {end}"),
        }
    }
}

impl From<NaiveDate> for Date {
    fn from(value: NaiveDate) -> Self {
        Self::Single(Some(value))
    }
}
impl From<(NaiveDate, NaiveDate)> for Date {
    fn from((start, end): (NaiveDate, NaiveDate)) -> Self {
        Self::Range(Some(start), Some(end))
    }
}

impl Date {
    pub fn is_some(&self) -> bool {
        matches!(self, Self::Single(Some(_)) | Self::Range(Some(_), _))
    }
    pub fn is_complete(&self) -> bool {
        matches!(self, Self::Single(Some(_)) | Self::Range(Some(_), Some(_)))
    }
    pub fn start(&self) -> Option<NaiveDate> {
        match self {
            Self::Single(Some(v)) | Self::Range(Some(v), _) => Some(*v),
            _ => None,
        }
    }
    pub fn end(&self) -> Option<NaiveDate> {
        match self {
            Self::Range(_, Some(v)) => Some(*v),
            _ => None,
        }
    }
    /// Formats a complete value, joining a range with an en dash.
    pub fn format(&self, format: &str) -> Option<SharedString> {
        match self {
            Self::Single(Some(v)) => Some(v.format(format).to_string().into()),
            Self::Range(Some(a), Some(b)) => {
                Some(format!("{} – {}", a.format(format), b.format(format)).into())
            }
            _ => None,
        }
    }
    pub fn is_active(&self, value: &NaiveDate) -> bool {
        match self {
            Self::Single(v) => *v == Some(*value),
            Self::Range(a, b) => *a == Some(*value) || *b == Some(*value),
        }
    }
    pub fn is_single(&self) -> bool {
        matches!(self, Self::Single(_))
    }
    pub fn is_in_range(&self, value: &NaiveDate) -> bool {
        matches!(self, Self::Range(Some(a), Some(b)) if value >= a && value <= b)
    }

    /// Where `value` is in a range of several days, or `None` outside it.
    fn range_part(&self, value: &NaiveDate) -> Option<CalendarRangePart> {
        let Self::Range(Some(first), Some(last)) = self else {
            return None;
        };
        if first >= last || !self.is_in_range(value) {
            return None;
        }
        Some(match value {
            value if value == first => CalendarRangePart::First,
            value if value == last => CalendarRangePart::Last,
            _ => CalendarRangePart::Middle,
        })
    }
}

/// Where a day is in a range of several days.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarRangePart {
    First,
    Middle,
    Last,
}

pub struct IntervalMatcher {
    before: Option<NaiveDate>,
    after: Option<NaiveDate>,
}
pub struct RangeMatcher {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}
pub enum Matcher {
    DayOfWeek(Vec<u32>),
    Interval(IntervalMatcher),
    Range(RangeMatcher),
    Custom(Box<dyn Fn(&NaiveDate) -> bool + Send + Sync>),
}
impl From<Vec<u32>> for Matcher {
    fn from(v: Vec<u32>) -> Self {
        Self::DayOfWeek(v)
    }
}
impl<F: Fn(&NaiveDate) -> bool + Send + Sync + 'static> From<F> for Matcher {
    fn from(v: F) -> Self {
        Self::Custom(Box::new(v))
    }
}
impl Matcher {
    pub fn interval(before: Option<NaiveDate>, after: Option<NaiveDate>) -> Self {
        Self::Interval(IntervalMatcher { before, after })
    }
    pub fn range(from: Option<NaiveDate>, to: Option<NaiveDate>) -> Self {
        Self::Range(RangeMatcher { from, to })
    }
    pub fn custom<F: Fn(&NaiveDate) -> bool + Send + Sync + 'static>(f: F) -> Self {
        Self::Custom(Box::new(f))
    }
    pub fn is_match(&self, date: &Date) -> bool {
        match date {
            Date::Single(Some(v)) => self.matched(v),
            Date::Range(Some(a), Some(b)) => self.matched(a) || self.matched(b),
            _ => false,
        }
    }
    pub fn matched(&self, date: &NaiveDate) -> bool {
        match self {
            Self::DayOfWeek(days) => days.contains(&date.weekday().num_days_from_sunday()),
            Self::Interval(v) => {
                v.before.is_some_and(|x| date < &x) || v.after.is_some_and(|x| date > &x)
            }
            Self::Range(v) => {
                !v.from.is_some_and(|x| date < &x) && !v.to.is_some_and(|x| date > &x)
            }
            Self::Custom(f) => f(date),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarView {
    Day,
    Month,
    Year,
}
impl CalendarView {
    pub fn is_day(self) -> bool {
        self == Self::Day
    }
    pub fn is_month(self) -> bool {
        self == Self::Month
    }
    pub fn is_year(self) -> bool {
        self == Self::Year
    }
}

/// How many months or years are in a row of their list.
const fn columns(view: CalendarView) -> i32 {
    match view {
        CalendarView::Day => 7,
        CalendarView::Month => 3,
        CalendarView::Year => 5,
    }
}

const YEARS_ON_PAGE: i32 = 20;

fn date_now() -> NaiveDate {
    #[cfg(test)]
    if let Some(day) = tests::TODAY.get() {
        return day;
    }
    Local::now().date_naive()
}

pub enum CalendarEvent {
    /// The user chose another day, or the last day of another range.
    Selected(Date),
}

pub struct CalendarState {
    /// On the day, month, or year that the arrow keys start from. Focus it to give the calendar the keyboard.
    pub focus_handle: FocusHandle,
    /// Around everything in the calendar.
    within: FocusHandle,
    view: CalendarView,
    date: Date,
    /// The date from before a range that has only its first day.
    unfinished_from: Option<Date>,
    /// The first of the months that show, counted as [`month_of`] does.
    first_month: i32,
    /// The day that a key or a press went to last.
    active: Option<NaiveDate>,
    /// The day of the last click.
    clicked: Option<NaiveDate>,
    /// Where the keys are in the list of months, from 0.
    month_at: i32,
    /// Where the keys are in the list of years. Its page is the one that shows.
    year_at: i32,
    years: Vec<Vec<i32>>,
    today: NaiveDate,
    number_of_months: usize,
    disabled_matcher: Option<Rc<Matcher>>,
    _focus_out: Subscription,
}

impl CalendarState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let today = date_now();
        let within = cx.focus_handle();
        let _focus_out = cx.on_focus_out(&within, window, |this, _, window, cx| {
            // A window that loses the focus keeps the element that has it.
            if !this.within.contains_focused(window, cx) && this.give_up_range() {
                cx.notify();
            }
        });
        Self {
            focus_handle: cx.focus_handle().tab_stop(true),
            within,
            view: CalendarView::Day,
            date: Date::Single(None),
            unfinished_from: None,
            first_month: month_of(today),
            active: None,
            clicked: None,
            month_at: 0,
            year_at: today.year(),
            years: vec![],
            today,
            number_of_months: 1,
            disabled_matcher: None,
            _focus_out,
        }
        .year_range((today.year() - 50, today.year() + 50))
    }
    pub fn disabled_matcher(mut self, matcher: impl Into<Matcher>) -> Self {
        self.disabled_matcher = Some(Rc::new(matcher.into()));
        self
    }
    pub fn set_disabled_matcher(
        &mut self,
        matcher: impl Into<Matcher>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.disabled_matcher = Some(Rc::new(matcher.into()));
    }
    pub fn set_disabled_matcher_shared(&mut self, matcher: Option<Rc<Matcher>>) {
        self.disabled_matcher = matcher;
    }
    pub fn disabled_matcher_ref(&self) -> Option<&Matcher> {
        self.disabled_matcher.as_deref()
    }
    pub fn set_date(&mut self, date: impl Into<Date>, _: &mut Window, cx: &mut Context<Self>) {
        if self.apply_date(date.into()) {
            cx.notify();
        }
    }
    /// Sets the date, and shows its first day if that's in none of the months that show.
    pub fn apply_date(&mut self, date: Date) -> bool {
        if self
            .disabled_matcher
            .as_ref()
            .is_some_and(|m| m.is_match(&date))
        {
            return false;
        }
        if date != self.date {
            self.active = None;
        }
        self.date = date;
        self.unfinished_from = None;
        if let Some(start) = date.start()
            && !self.shows(start)
        {
            self.go_to_month(month_of(start));
        }
        true
    }
    /// Chooses a day as a press on it does. The month turns only if the day isn't in one that shows.
    pub fn select_date(&mut self, value: NaiveDate) -> bool {
        if self
            .disabled_matcher
            .as_ref()
            .is_some_and(|m| m.matched(&value))
        {
            return false;
        }
        let next = match self.date {
            Date::Single(_) => Date::Single(Some(value)),
            Date::Range(Some(start), None) if value >= start => {
                Date::Range(Some(start), Some(value))
            }
            Date::Range(..) => Date::Range(Some(value), None),
        };
        if next.is_complete() {
            self.unfinished_from = None;
        } else if self.date.is_complete() || !self.date.is_some() {
            self.unfinished_from = Some(self.date);
        }
        self.date = next;
        self.reveal(value);
        next.is_complete()
    }
    /// Activates a day item and emits [`CalendarEvent::Selected`] once the
    /// controlled value is complete and another one than before. This is the
    /// single pointer/keyboard activation path used by the calendar root.
    pub fn activate_date(&mut self, value: NaiveDate, cx: &mut Context<Self>) -> bool {
        let before = self.unfinished_from.unwrap_or(self.date);
        let complete = self.select_date(value);
        if complete && self.date != before {
            cx.emit(CalendarEvent::Selected(self.date()));
        }
        cx.notify();
        complete
    }
    /// Goes back to the date from before a range that has only its first day. Returns whether there was one.
    fn give_up_range(&mut self) -> bool {
        let before = self.unfinished_from.take();
        if let Some(before) = before {
            self.date = before;
        }
        before.is_some()
    }
    /// Shows the days again, with the first chosen one or today among them.
    #[doc(hidden)]
    pub fn start_over(&mut self) {
        self.give_up_range();
        self.view = CalendarView::Day;
        self.active = None;
        self.today = date_now();
        let start = self.date.start().unwrap_or(self.today);
        if !self.shows(start) {
            self.go_to_month(month_of(start));
        }
    }
    pub fn date(&self) -> Date {
        self.date
    }
    pub fn set_number_of_months(&mut self, n: usize, _: &mut Window, cx: &mut Context<Self>) {
        if self.number_of_months != n {
            self.number_of_months = n;
            cx.notify();
        }
    }
    pub fn number_of_months(&self) -> usize {
        self.number_of_months
    }
    pub fn year_range(mut self, range: (i32, i32)) -> Self {
        self.apply_year_range(range);
        self
    }
    pub fn set_year_range(&mut self, range: (i32, i32), cx: &mut Context<Self>) {
        self.apply_year_range(range);
        cx.notify();
    }
    fn apply_year_range(&mut self, range: (i32, i32)) {
        self.years = (range.0..range.1)
            .collect::<Vec<_>>()
            .chunks(YEARS_ON_PAGE as usize)
            .map(<[_]>::to_vec)
            .collect();
        self.year_at = self.nearest_year(self.current_year());
    }
    /// The nearest year of the list.
    fn nearest_year(&self, year: i32) -> i32 {
        let first = self.years.first().and_then(|page| page.first());
        let last = self.years.last().and_then(|page| page.last());
        match (first, last) {
            (Some(first), Some(last)) => year.clamp(*first, *last),
            _ => year,
        }
    }
    fn year_page(&self) -> Option<usize> {
        let mut pages = self.years.iter();
        pages.position(|page| page.contains(&self.year_at))
    }
    pub fn offset_year_month(&self, offset: usize) -> (i32, u32) {
        year_and_month(self.first_month + offset as i32)
    }
    pub fn days(&self) -> Vec<Vec<NaiveDate>> {
        self.month_days().into_iter().flatten().collect()
    }
    /// Calendar weeks grouped by visible month. This preserves six-week
    /// months and is the preferred rendering API.
    pub fn month_days(&self) -> Vec<Vec<Vec<NaiveDate>>> {
        (0..self.number_of_months)
            .map(|n| {
                let (year, month) = self.offset_year_month(n);
                days_in_month(year, month, Weekday::Sun)
            })
            .collect()
    }

    fn month_count(&self) -> i32 {
        self.number_of_months.max(1) as i32
    }
    fn shows(&self, day: NaiveDate) -> bool {
        (self.first_month..self.first_month + self.month_count()).contains(&month_of(day))
    }
    fn go_to_month(&mut self, month: i32) {
        self.first_month = month;
        self.year_at = self.nearest_year(self.current_year());
    }
    /// Shows a day with as little movement as that takes, and lets the keys go on from it.
    fn reveal(&mut self, day: NaiveDate) {
        let month = month_of(day);
        let last_first = month - self.month_count() + 1;
        self.go_to_month(month.min(self.first_month.max(last_first)));
        self.active = Some(day);
    }
    /// The day that the keys go on from.
    fn day_at(&self) -> NaiveDate {
        let days = [self.active, self.date.start(), Some(self.today)];
        let mut shown = days.into_iter().flatten().filter(|day| self.shows(*day));
        shown.next().unwrap_or_else(|| first_of(self.first_month))
    }
    /// Goes where a key goes in what shows now.
    fn step(&mut self, step: Step, first_day_of_week: Weekday) {
        match (self.view, step) {
            (CalendarView::Day, _) => {
                self.reveal(step_day(self.day_at(), step, first_day_of_week));
            }
            (CalendarView::Month, _) => {
                let to = step_cell(self.month_at, step, columns(CalendarView::Month));
                if (0..12).contains(&to) {
                    self.month_at = to;
                }
            }
            (CalendarView::Year, Step::Pages(by)) => {
                self.year_at = self.nearest_year(self.year_at + by * YEARS_ON_PAGE);
            }
            (CalendarView::Year, _) => {
                let page = self.years_on_page().first();
                let start = page.copied().unwrap_or(self.year_at);
                let cell = step_cell(self.year_at - start, step, columns(CalendarView::Year));
                self.year_at = self.nearest_year(start + cell);
            }
        }
    }

    pub fn has_prev_year_page(&self) -> bool {
        self.year_page().is_some_and(|page| page > 0)
    }
    pub fn has_next_year_page(&self) -> bool {
        self.year_page()
            .is_some_and(|page| page + 1 < self.years.len())
    }
    pub fn prev_year_page(&mut self) -> bool {
        let has_page = self.has_prev_year_page();
        if has_page {
            self.year_at = self.nearest_year(self.year_at - YEARS_ON_PAGE);
        }
        has_page
    }
    pub fn next_year_page(&mut self) -> bool {
        let has_page = self.has_next_year_page();
        if has_page {
            self.year_at = self.nearest_year(self.year_at + YEARS_ON_PAGE);
        }
        has_page
    }
    fn has_prev_month(&self) -> bool {
        self.first_month > *MONTHS.start()
    }
    fn has_next_month(&self) -> bool {
        self.first_month + self.month_count() <= *MONTHS.end()
    }
    pub fn prev_month(&mut self) {
        if self.has_prev_month() {
            self.go_to_month(self.first_month - 1);
        }
    }
    pub fn next_month(&mut self) {
        if self.has_next_month() {
            self.go_to_month(self.first_month + 1);
        }
    }
    /// Whether the arrow back has something to show, and the one ahead.
    fn can_turn(&self) -> (bool, bool) {
        match self.view {
            CalendarView::Day => (self.has_prev_month(), self.has_next_month()),
            CalendarView::Month => (false, false),
            CalendarView::Year => (self.has_prev_year_page(), self.has_next_year_page()),
        }
    }
    fn turn(&mut self, is_ahead: bool) {
        match (self.view, is_ahead) {
            (CalendarView::Day, false) => self.prev_month(),
            (CalendarView::Day, true) => self.next_month(),
            (CalendarView::Month, _) => {}
            (CalendarView::Year, false) => _ = self.prev_year_page(),
            (CalendarView::Year, true) => _ = self.next_year_page(),
        }
    }
    pub fn view(&self) -> CalendarView {
        self.view
    }
    pub fn set_view(&mut self, view: CalendarView) {
        if view != self.view {
            self.month_at = i32::from(self.current_month()) - 1;
            self.year_at = self.nearest_year(self.current_year());
        }
        self.view = view;
    }
    pub fn current_year(&self) -> i32 {
        year_and_month(self.first_month).0
    }
    pub fn current_month(&self) -> u8 {
        year_and_month(self.first_month).1 as u8
    }
    pub fn today(&self) -> NaiveDate {
        self.today
    }
    pub fn years_on_page(&self) -> &[i32] {
        self.year_page()
            .and_then(|page| self.years.get(page))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn select_month(&mut self, month: u8) {
        self.go_to_month(self.current_year() * 12 + i32::from(month) - 1);
        self.view = CalendarView::Day;
    }
    pub fn select_year(&mut self, year: i32) {
        self.go_to_month(year * 12 + i32::from(self.current_month()) - 1);
        self.view = CalendarView::Day;
    }
}
impl EventEmitter<CalendarEvent> for CalendarState {}
impl Render for CalendarState {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The semantic kind of a calendar control rendered by [`Calendar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarItemKind {
    Previous,
    MonthToggle,
    YearToggle,
    Next,
    Weekday,
    Day,
    Month,
    Year,
}

/// State available to a calendar item slot. Applications can use it to style
/// the item while Base handles all interaction.
///
/// The fields are private and reached through the methods below, so that a new
/// one can be added without breaking the item slots.
#[derive(Clone, Copy, Debug)]
pub struct CalendarItemState {
    kind: CalendarItemKind,
    active: bool,
    in_range: bool,
    range_part: Option<CalendarRangePart>,
    muted: bool,
    disabled: bool,
    today: bool,
    focus_visible: bool,
}

impl CalendarItemState {
    /// Create a state for `kind`, with every flag off.
    pub fn new(kind: CalendarItemKind) -> Self {
        Self {
            kind,
            active: false,
            in_range: false,
            range_part: None,
            muted: false,
            disabled: false,
            today: false,
            focus_visible: false,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    /// Set whether the item is between the two ends of a range selection.
    pub fn in_range(mut self, in_range: bool) -> Self {
        self.in_range = in_range;
        self
    }

    /// Set where the item is in a range of several days.
    pub fn range_part(mut self, range_part: Option<CalendarRangePart>) -> Self {
        self.range_part = range_part;
        self
    }

    /// Mark the item as primary or secondary. Weekday headers and days from a
    /// neighboring month are examples of secondary items.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn today(mut self, today: bool) -> Self {
        self.today = today;
        self
    }

    /// Set whether the item has the focus and shows it.
    pub fn focus_visible(mut self, focus_visible: bool) -> Self {
        self.focus_visible = focus_visible;
        self
    }

    pub fn kind(&self) -> CalendarItemKind {
        self.kind
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    pub fn is_in_range(&self) -> bool {
        self.in_range
    }

    /// Where the day is in a range of several days, or `None` outside one. The days between the first and the
    /// last look best as one straight band.
    pub fn part_of_range(&self) -> Option<CalendarRangePart> {
        self.range_part
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn is_today(&self) -> bool {
        self.today
    }

    /// Whether the item has the focus and shows it, because a key brought it there. A ring around a day
    /// goes under the days beside it. Draw that one with [`Calendar::focus_ring`].
    pub fn is_focus_visible(&self) -> bool {
        self.focus_visible
    }
}

/// An unstyled, pre-wired calendar item passed to the item slot.
#[derive(IntoElement)]
pub struct CalendarItem {
    base: crate::ObservedElement<Stateful<Div>>,
    state: CalendarItemState,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    /// Steps while the item is held. A facade that clears the children keeps it.
    stepper: Option<AnyElement>,
}

impl CalendarItem {
    fn new(id: impl Into<ElementId>, state: CalendarItemState) -> Self {
        Self {
            base: div().id(id.into()).test_support(),
            state,
            style: StyleRefinement::default(),
            children: vec![],
            stepper: None,
        }
    }

    /// Makes the item take a step when it's activated, and again and again while it's held.
    fn steps(
        mut self,
        repeats: Option<HoldToRepeat>,
        on_step: impl Fn(&mut App) + 'static,
    ) -> Self {
        let on_step = Rc::new(on_step);
        // Months and years have no multiples to stop at.
        self.stepper = repeats.map(|numbers| {
            let on_step = on_step.clone();
            let on_step = Rc::new(move |_, _: &mut Window, cx: &mut App| on_step(cx));
            repeat_while_held(numbers.speed_up(false), on_step).into_any_element()
        });
        self.on_click(move |event, _, cx| {
            // The press has stepped already.
            if repeats.is_none() || event.is_keyboard() {
                on_step(cx);
            }
        })
    }

    /// Says what the item is to a screen reader, with a name that can be longer than its text.
    fn announced(self, role: Role, name: SharedString) -> Self {
        let CalendarItemState {
            kind,
            active,
            in_range,
            disabled,
            today,
            ..
        } = self.state;
        let is_cell = role == Role::GridCell;
        self.role(role)
            .aria_label(name)
            .when(is_cell && (active || in_range || !disabled), |this| {
                this.aria_selected(active || in_range)
            })
            .when(
                matches!(
                    kind,
                    CalendarItemKind::MonthToggle | CalendarItemKind::YearToggle
                ),
                |this| this.aria_expanded(active),
            )
            .a11y_synthetic_children(move |builder| {
                let node = builder.parent_node();
                if disabled && role != Role::ColumnHeader {
                    node.set_disabled();
                }
                if today {
                    node.set_aria_current(accesskit::AriaCurrent::Date);
                }
            })
    }

    /// Lets Tab reach the item. A press leaves the focus where the user is working.
    fn tab_stop(self, focus_handle: &FocusHandle) -> Self {
        self.track_focus(focus_handle)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    }

    pub fn item_state(&self) -> CalendarItemState {
        self.state
    }

    /// Adds an element behind the label.
    pub fn backdrop(mut self, element: impl IntoElement) -> Self {
        self.children.insert(0, element.into_any_element());
        self
    }

    /// Remove the default label so a styled facade can provide custom content.
    pub fn clear_children(mut self) -> Self {
        self.children.clear();
        self
    }
}
impl ParentElement for CalendarItem {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
impl Styled for CalendarItem {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
impl InteractiveElement for CalendarItem {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.base.interactivity()
    }

    fn track_focus(mut self, handle: &gpui::FocusHandle) -> Self {
        self.base = self.base.track_focus(handle);
        self
    }
}
impl StatefulInteractiveElement for CalendarItem {}
impl RenderOnce for CalendarItem {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.base
            .relative()
            .children(self.children)
            .children(self.stepper)
            .refine_style(&self.style)
    }
}

type ItemRenderer =
    Rc<dyn Fn(CalendarItem, CalendarItemState, &mut Window, &mut App) -> AnyElement>;
type Labeler = Rc<dyn Fn(CalendarItemKind, i32) -> SharedString>;
type OnPick = Rc<dyn Fn(Date, &mut Window, &mut App)>;

/// Complete unstyled calendar structure and behavior.
///
/// Base owns navigation, view switching, grids, disabled/selection state, and
/// click handling. The UI crate only decorates the pre-wired item slot.
///
/// The days, months, and years are grids for screen readers, with one tab stop. The arrow keys, Home,
/// End, Page Up, and Page Down go through them, and Enter and Space choose. With Shift, Page Up and Page
/// Down go a year back and ahead.
#[derive(IntoElement)]
pub struct Calendar {
    id: ElementId,
    state: Entity<CalendarState>,
    number_of_months: usize,
    first_day_of_week: Weekday,
    style: StyleRefinement,
    item: ItemRenderer,
    label: Labeler,
    name: Labeler,
    day_name: Rc<dyn Fn(NaiveDate) -> SharedString>,
    month_title: Option<Rc<dyn Fn(i32, u32) -> SharedString>>,
    accessibility_label: Option<SharedString>,
    focus_ring: Option<Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>>,
    on_pick: Option<OnPick>,
    hold_to_repeat: Setting<HoldToRepeat>,
    min_body_height: Option<Length>,
}

impl Calendar {
    pub fn new(id: impl Into<ElementId>, state: &Entity<CalendarState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            number_of_months: 1,
            first_day_of_week: Weekday::Sun,
            style: StyleRefinement::default(),
            item: Rc::new(|item, _, _, _| item.into_any_element()),
            label: Rc::new(|kind, value| match kind {
                CalendarItemKind::Previous => "‹".into(),
                CalendarItemKind::Next => "›".into(),
                CalendarItemKind::Weekday => value.to_string().into(),
                _ => value.to_string().into(),
            }),
            name: Rc::new(|kind, value| match kind {
                CalendarItemKind::Previous => "Previous".into(),
                CalendarItemKind::Next => "Next".into(),
                _ => value.to_string().into(),
            }),
            day_name: Rc::new(|day| day.to_string().into()),
            month_title: None,
            accessibility_label: None,
            focus_ring: None,
            on_pick: None,
            hold_to_repeat: Setting::Inherit,
            min_body_height: None,
        }
    }
    /// Sets how the arrows repeat while they're held.
    /// `false` makes each step a click, which counts once the button is released.
    pub fn hold_to_repeat(mut self, hold_to_repeat: impl Into<Setting<HoldToRepeat>>) -> Self {
        self.hold_to_repeat = hold_to_repeat.into();
        self
    }
    pub fn number_of_months(mut self, n: usize) -> Self {
        self.number_of_months = n;
        self
    }
    pub fn first_day_of_week(mut self, d: Weekday) -> Self {
        self.first_day_of_week = d;
        self
    }
    /// Keeps the room of this height for the days and the lists of months and years, so what's around them
    /// doesn't move when they change.
    pub fn min_body_height(mut self, height: impl Into<Length>) -> Self {
        self.min_body_height = Some(height.into());
        self
    }
    pub fn item(
        mut self,
        render: impl Fn(CalendarItem, CalendarItemState, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.item = Rc::new(render);
        self
    }
    /// Sets the text of the items.
    pub fn label(
        mut self,
        label: impl Fn(CalendarItemKind, i32) -> SharedString + 'static,
    ) -> Self {
        self.label = Rc::new(label);
        self
    }
    /// Sets the names that screen readers announce for the arrows, the weekdays, the months, and the
    /// years. Weekdays count from Sunday, which is 0. The days have [`Self::day_name`].
    pub fn item_name(
        mut self,
        name: impl Fn(CalendarItemKind, i32) -> SharedString + 'static,
    ) -> Self {
        self.name = Rc::new(name);
        self
    }
    /// Sets the names that screen readers announce for the days, such as "Tuesday, September 15, 2026".
    pub fn day_name(mut self, name: impl Fn(NaiveDate) -> SharedString + 'static) -> Self {
        self.day_name = Rc::new(name);
        self
    }
    /// Sets how a year and a month are written together, such as "September 2026".
    pub fn month_title(mut self, title: impl Fn(i32, u32) -> SharedString + 'static) -> Self {
        self.month_title = Some(Rc::new(title));
        self
    }
    /// Names the calendar for screen readers.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }
    /// Draws the focus ring of a day. It lies over the day and above the ones beside it.
    pub fn focus_ring(
        mut self,
        ring: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.focus_ring = Some(Rc::new(ring));
        self
    }
    /// Calls `on_pick` for each day that the user chooses and for the last day of each range. Unlike
    /// [`CalendarEvent::Selected`], it's also called for the one that's chosen already.
    pub fn on_pick(mut self, on_pick: impl Fn(Date, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(on_pick));
        self
    }

    fn title_of(&self, month: i32) -> SharedString {
        let (year, month) = year_and_month(month);
        match &self.month_title {
            Some(title) => title(year, month),
            None => {
                let name = (self.label)(CalendarItemKind::MonthToggle, month as i32);
                format!("{name} {year}").into()
            }
        }
    }

    /// What shows, which screen readers hear when it changes.
    fn title(&self, cx: &App) -> SharedString {
        let state = self.state.read(cx);
        let year = |year| (self.label)(CalendarItemKind::YearToggle, year);
        let (first, last) = match state.view() {
            CalendarView::Day => {
                let last = state.first_month + state.month_count() - 1;
                (self.title_of(state.first_month), self.title_of(last))
            }
            CalendarView::Month => (year(state.current_year()), year(state.current_year())),
            CalendarView::Year => match state.years_on_page() {
                [first, .., last] => (year(*first), year(*last)),
                _ => (year(state.year_at), year(state.year_at)),
            },
        };
        match first == last {
            true => first,
            false => format!("{first} – {last}").into(),
        }
    }

    fn arrow(&self, kind: CalendarItemKind, window: &mut Window, cx: &mut App) -> AnyElement {
        let is_ahead = kind == CalendarItemKind::Next;
        let (can_go_back, can_go_on) = self.state.read(cx).can_turn();
        let can_turn = if is_ahead { can_go_on } else { can_go_back };
        let id = if is_ahead {
            "calendar-next"
        } else {
            "calendar-prev"
        };
        let (focus_handle, focus_visible) = self.tab_stop(id, window, cx);
        let st = CalendarItemState::new(kind)
            .disabled(!can_turn)
            .focus_visible(focus_visible);
        let mut item = CalendarItem::new(id, st)
            .child((self.label)(kind, 0))
            .announced(Role::Button, (self.name)(kind, 0))
            .tab_stop(&focus_handle);
        if can_turn {
            let repeats = self
                .hold_to_repeat
                .resolve(Behavior::global(cx).hold_to_repeat);
            let state = self.state.clone();
            item = item.steps(repeats, move |cx| {
                state.update(cx, |state, cx| {
                    state.turn(is_ahead);
                    cx.notify();
                })
            });
        }
        (self.item)(item, st, window, cx)
    }

    fn tab_stop(&self, id: &'static str, window: &mut Window, cx: &mut App) -> (FocusHandle, bool) {
        let focus_handle = window
            .use_keyed_state((self.id.clone(), id), cx, |_, cx| {
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let is_visible = last_press_was_key(window, cx) && focus_handle.is_focused(window);
        (focus_handle, is_visible)
    }

    /// Opens the list of months or years, and closes it again.
    fn toggle(
        &self,
        kind: CalendarItemKind,
        view: CalendarView,
        value: i32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = match view {
            CalendarView::Year => "calendar-YearToggle",
            _ => "calendar-MonthToggle",
        };
        let (focus_handle, focus_visible) = self.tab_stop(id, window, cx);
        let st = CalendarItemState::new(kind)
            .active(self.state.read(cx).view() == view)
            .focus_visible(focus_visible);
        let state = self.state.clone();
        let item = CalendarItem::new(id, st)
            .child((self.label)(kind, value))
            .announced(Role::Button, (self.name)(kind, value))
            .tab_stop(&focus_handle)
            .on_click(move |_, window, cx| {
                let focus_handle = state.update(cx, |state, cx| {
                    state.set_view(match state.view() == view {
                        true => CalendarView::Day,
                        false => view,
                    });
                    cx.notify();
                    state.focus_handle.clone()
                });
                focus_handle.focus(window, cx);
            });
        (self.item)(item, st, window, cx)
    }

    /// The arrows with the month and the year between them, or with the name of each of several months over
    /// its days.
    fn header(&self, count: usize, window: &mut Window, cx: &mut App) -> AnyElement {
        use CalendarItemKind::*;
        let previous = self.arrow(Previous, window, cx);
        let next = self.arrow(Next, window, cx);
        let (month, year, first_month) = {
            let state = self.state.read(cx);
            (
                i32::from(state.current_month()),
                state.current_year(),
                state.first_month,
            )
        };
        if count == 1 {
            return h_flex()
                .items_center()
                .justify_between()
                .child(previous)
                .child(self.toggle(MonthToggle, CalendarView::Month, month, window, cx))
                .child(self.toggle(YearToggle, CalendarView::Year, year, window, cx))
                .child(next)
                .into_any_element();
        }
        let part = |offset: usize| {
            let title = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .text_sm()
                .font_medium()
                .child(self.title_of(first_month + offset as i32));
            h_flex().relative().flex_1().items_center().child(title)
        };
        let mut parts: Vec<_> = (0..count).map(part).collect();
        parts[0].extend([previous]);
        parts[count - 1].extend([div().flex_1().into_any_element(), next]);
        h_flex()
            .items_stretch()
            .gap(rems(1.))
            .children(parts)
            .into_any_element()
    }

    /// The days of a month in their weeks.
    fn month(&self, offset: usize, window: &mut Window, cx: &mut App) -> AnyElement {
        let state = self.state.read(cx);
        let shown_month = state.first_month + offset as i32;
        let (year, month_number) = year_and_month(shown_month);
        let weeks = days_in_month(year, month_number, self.first_day_of_week);
        let date = state.date();
        let day_at = Some(state.day_at()).filter(|day| month_of(*day) == shown_month);
        let shows_focus = last_press_was_key(window, cx) && state.focus_handle.is_focused(window);

        let mut header = h_flex().id("calendar-weekdays").role(Role::Row);
        for index in 0..7 {
            let weekday = (index + self.first_day_of_week.num_days_from_sunday() as i32) % 7;
            let st = CalendarItemState::new(CalendarItemKind::Weekday)
                .muted(true)
                .disabled(true);
            let item = CalendarItem::new(format!("weekday-{offset}-{index}"), st)
                .child((self.label)(st.kind(), weekday))
                .announced(Role::ColumnHeader, (self.name)(st.kind(), weekday));
            header = header.child((self.item)(item, st, window, cx));
        }
        let mut grid = v_flex()
            .id(("calendar-days", offset))
            .relative()
            .role(Role::Grid)
            .aria_label(self.title_of(shown_month))
            .when(!date.is_single(), |this| {
                this.a11y_synthetic_children(|builder| builder.parent_node().set_multiselectable())
            })
            .child(header);
        let rows = weeks.len() as f32 + 1.;
        let mut ring = None;
        for (week_index, week) in weeks.into_iter().enumerate() {
            let mut row = h_flex().id(("calendar-week", week_index)).role(Role::Row);
            for (column, day) in week.into_iter().enumerate() {
                let has_keys = day_at == Some(day);
                let item = self.day(
                    day,
                    format!("calendar-{day}-{offset}-{week_index}"),
                    month_of(day) == shown_month,
                    has_keys,
                    window,
                    cx,
                );
                if has_keys && shows_focus {
                    let place = (column as f32 / 7., (week_index as f32 + 1.) / rows);
                    ring = self.focus_ring.clone().map(|ring| (ring, place));
                }
                row = row.child(item);
            }
            grid = grid.child(row);
        }
        grid.when_some(ring, |this, (ring, (left, top))| {
            this.child(
                div()
                    .absolute()
                    .left(relative(left))
                    .top(relative(top))
                    .w(relative(1. / 7.))
                    .h(relative(1. / rows))
                    .child(ring(window, cx)),
            )
        })
        .into_any_element()
    }

    fn day(
        &self,
        day: NaiveDate,
        id: String,
        is_of_month: bool,
        has_keys: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let state = self.state.read(cx);
        let matcher = state.disabled_matcher_ref();
        let disabled = matcher.is_some_and(|matcher| matcher.matched(&day));
        let focus_handle = has_keys.then(|| state.focus_handle.clone());
        let focus_visible = last_press_was_key(window, cx)
            && (focus_handle.as_ref()).is_some_and(|handle| handle.is_focused(window));
        let st = CalendarItemState::new(CalendarItemKind::Day)
            .active(state.date().is_active(&day))
            .in_range(state.date().is_in_range(&day))
            .range_part(state.date().range_part(&day))
            .muted(!is_of_month || disabled)
            .disabled(disabled)
            .today(day == state.today())
            .focus_visible(focus_visible);
        let mut item = CalendarItem::new(id, st)
            .child((self.label)(st.kind(), day.day() as i32))
            .announced(Role::GridCell, (self.day_name)(day))
            .when_some(focus_handle, |this, handle| this.track_focus(&handle));
        if !disabled {
            let (state, on_pick) = (self.state.clone(), self.on_pick.clone());
            item = item.on_click(move |event, window, cx| {
                pick(&state, day, event, on_pick.as_ref(), window, cx)
            });
        }
        (self.item)(item, st, window, cx)
    }

    /// The months of a year, or a page of years.
    fn list(&self, view: CalendarView, window: &mut Window, cx: &mut App) -> AnyElement {
        let state = self.state.read(cx);
        let (kind, values, chosen, value_at) = match view {
            CalendarView::Year => (
                CalendarItemKind::Year,
                state.years_on_page().to_vec(),
                state.current_year(),
                state.year_at,
            ),
            _ => (
                CalendarItemKind::Month,
                (1..=12).collect(),
                i32::from(state.current_month()),
                state.month_at + 1,
            ),
        };
        let focus_handle = state.focus_handle.clone();
        let shows_focus = last_press_was_key(window, cx) && focus_handle.is_focused(window);
        let columns = columns(view) as usize;
        let mut rows = Vec::new();
        for (index, values) in values.chunks(columns).enumerate() {
            let mut row = div()
                .id(("calendar-row", index))
                .role(Role::Row)
                .grid()
                .grid_cols(columns as u16)
                .gap_x(px(4.));
            for value in values.iter().copied() {
                let has_keys = value == value_at;
                let st = CalendarItemState::new(kind)
                    .active(value == chosen)
                    .focus_visible(has_keys && shows_focus);
                let id = match view {
                    CalendarView::Year => format!("calendar-year-{value}"),
                    _ => format!("calendar-month-{value}"),
                };
                let (state, focus) = (self.state.clone(), focus_handle.clone());
                let item = CalendarItem::new(id, st)
                    .child((self.label)(kind, value))
                    .announced(Role::GridCell, (self.name)(kind, value))
                    .when(has_keys, |this| this.track_focus(&focus_handle))
                    .on_click(move |_, window, cx| {
                        state.update(cx, |state, cx| {
                            match view {
                                CalendarView::Year => state.select_year(value),
                                _ => state.select_month(value as u8),
                            }
                            cx.notify();
                        });
                        focus.focus(window, cx);
                    });
                row = row.child((self.item)(item, st, window, cx));
            }
            rows.push(row);
        }
        v_flex()
            .id("calendar-list")
            .role(Role::Grid)
            .aria_label(self.title(cx))
            .children(rows)
            .into_any_element()
    }
}

/// Chooses a day with a click, Enter, Space, or a screen reader. The focus goes to it.
fn pick(
    state: &Entity<CalendarState>,
    day: NaiveDate,
    event: &ClickEvent,
    on_pick: Option<&OnPick>,
    window: &mut Window,
    cx: &mut App,
) {
    let focus_handle = state.read(cx).focus_handle.clone();
    focus_handle.focus(window, cx);
    let picked = state.update(cx, |state, cx| {
        // The month can turn under a double click, and the second click is for the same day.
        if event.click_count() > 1 && state.clicked != Some(day) {
            return None;
        }
        state.clicked = Some(day);
        state.activate_date(day, cx).then(|| state.date())
    });
    if let (Some(date), Some(on_pick)) = (picked, on_pick) {
        on_pick(date, window, cx);
    }
}

fn on_step<A: Action>(
    element: Div,
    step: Step,
    state: &Entity<CalendarState>,
    first_day_of_week: Weekday,
) -> Div {
    let state = state.clone();
    element.on_action(move |_: &A, _, cx| {
        state.update(cx, |state, cx| {
            state.step(step, first_day_of_week);
            cx.notify();
        })
    })
}

/// Draws the calendar again after midnight, while it shows.
fn follow_today(id: &ElementId, state: &Entity<CalendarState>, window: &mut Window, cx: &mut App) {
    let state = state.downgrade();
    window.use_keyed_state((id.clone(), "today"), cx, |_, cx| -> Task<()> {
        cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let is_there = state.update(cx, |state, cx| {
                    if state.today != date_now() {
                        cx.notify();
                    }
                });
                if is_there.is_err() {
                    return;
                }
            }
        })
    });
}

impl Styled for Calendar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Calendar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let count = self.number_of_months.max(1);
        self.state.update(cx, |state, cx| {
            state.today = date_now();
            state.set_number_of_months(count, window, cx);
        });
        follow_today(&self.id, &self.state, window, cx);

        let title = self.title(cx);
        let header = self.header(count, window, cx);
        let view = self.state.read(cx).view();
        let body = match view {
            CalendarView::Day => {
                let mut months = h_flex().items_start().gap(rems(1.));
                for offset in 0..count {
                    let month = self.month(offset, window, cx);
                    months = months.child(div().flex().flex_1().justify_center().child(month));
                }
                months.into_any_element()
            }
            view => self.list(view, window, cx),
        };
        let body = v_flex()
            .key_context(CONTEXT)
            .when_some(self.min_body_height, |this, height| this.min_h(height))
            .child(body);
        let first_day = self.first_day_of_week;
        let step = &self.state;
        let body = on_step::<SelectLeft>(body, Step::Cells(-1), step, first_day);
        let body = on_step::<SelectRight>(body, Step::Cells(1), step, first_day);
        let body = on_step::<SelectUp>(body, Step::Rows(-1), step, first_day);
        let body = on_step::<SelectDown>(body, Step::Rows(1), step, first_day);
        let body = on_step::<SelectFirst>(body, Step::RowStart, step, first_day);
        let body = on_step::<SelectLast>(body, Step::RowEnd, step, first_day);
        let body = on_step::<SelectPageUp>(body, Step::Pages(-1), step, first_day);
        let body = on_step::<SelectPageDown>(body, Step::Pages(1), step, first_day);
        let body = on_step::<SelectPreviousYear>(body, Step::Years(-1), step, first_day);
        let body = on_step::<SelectNextYear>(body, Step::Years(1), step, first_day);

        let state = self.state.read(cx);
        let is_unfinished = state.unfinished_from.is_some();
        let within = state.within.clone();
        let state = self.state.clone();
        v_flex()
            .id(self.id)
            .role(Role::Group)
            .when_some(self.accessibility_label, |this, label| {
                this.aria_label(label)
            })
            .track_focus(&within)
            // A press on a day that can't be chosen, or beside the days, leaves the focus where it is.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .when(is_unfinished, |this| {
                this.key_context(UNFINISHED)
                    .on_action(move |_: &Cancel, _, cx| {
                        state.update(cx, |state, cx| {
                            state.give_up_range();
                            cx.notify();
                        })
                    })
            })
            .child(header)
            // The month as it changes, which the header shows.
            .child(
                div()
                    .id("calendar-title")
                    .absolute()
                    .size_0()
                    .role(Role::Label)
                    .aria_label(title)
                    .a11y_synthetic_children(|builder| {
                        builder.parent_node().set_live(accesskit::Live::Polite)
                    }),
            )
            .child(body)
            .refine_style(&self.style)
    }
}

fn days_in_month(year: i32, month: u32, first_day: Weekday) -> Vec<Vec<NaiveDate>> {
    let total = year as i64 * 12 + month as i64 - 1;
    let year = total.div_euclid(12) as i32;
    let month = total.rem_euclid(12) as u32 + 1;
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap();
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1).unwrap()
    };
    let offset =
        (first.weekday().num_days_from_sunday() + 7 - first_day.num_days_from_sunday()) % 7;
    let start = first - chrono::Duration::days(offset as i64);
    let count = ((next - start).num_days() as usize).div_ceil(7) * 7;
    (0..count)
        .map(|n| start + chrono::Duration::days(n as i64))
        .collect::<Vec<_>>()
        .chunks(7)
        .map(<[_]>::to_vec)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use gpui::{AppContext as _, Context, Entity, IntoElement, Render, Subscription, Window};

    use super::*;

    thread_local! {
        /// What the calendar takes for today.
        pub(super) static TODAY: Cell<Option<NaiveDate>> = const { Cell::new(None) };
    }

    #[gpui::test]
    fn calendar_items_expose_names_in_every_view(cx: &mut gpui::TestAppContext) {
        use gpui::{Element as _, accesskit};
        struct Names {
            calendar: Entity<CalendarState>,
            labels: Rc<RefCell<Vec<(CalendarItemKind, String)>>>,
        }
        impl Render for Names {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let labels = self.labels.clone();
                labels.borrow_mut().clear();
                Calendar::new("named-calendar", &self.calendar).item(move |item, state, _, _| {
                    let mut node = accesskit::Node::new(accesskit::Role::Button);
                    item.base.write_a11y_info(&mut node);
                    labels
                        .borrow_mut()
                        .push((state.kind(), node.label().unwrap_or("").to_string()));
                    item.into_any_element()
                })
            }
        }
        let (view, cx) = cx.add_window_view(|window, cx| Names {
            calendar: cx.new(|cx| CalendarState::new(window, cx)),
            labels: Rc::new(RefCell::new(Vec::new())),
        });
        for mode in [CalendarView::Day, CalendarView::Month, CalendarView::Year] {
            cx.update(|window, cx| {
                view.read(cx).calendar.clone().update(cx, |state, cx| {
                    state.apply_date(Date::Single(Some(
                        NaiveDate::from_ymd_opt(2026, 9, 7).unwrap(),
                    )));
                    state.set_view(mode);
                    cx.notify();
                });
                window.draw(cx).clear(cx);
                let labels = view.read(cx).labels.borrow();
                assert!(!labels.is_empty());
                for (kind, label) in labels.iter() {
                    assert!(!label.is_empty(), "missing name for {kind:?}");
                }
                if mode.is_day() {
                    assert!(labels.iter().any(
                        |(kind, label)| *kind == CalendarItemKind::Day && label == "2026-09-07"
                    ));
                }
            });
        }
    }

    struct EventHarness {
        calendar: Entity<CalendarState>,
        events: Rc<RefCell<Vec<Date>>>,
        _subscription: Option<Subscription>,
    }
    impl EventHarness {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let calendar = cx.new(|cx| CalendarState::new(window, cx));
            let events = Rc::new(RefCell::new(Vec::new()));
            let mut this = Self {
                calendar: calendar.clone(),
                events: events.clone(),
                _subscription: None,
            };
            this._subscription = Some(cx.subscribe(&calendar, move |_, _, event, _| {
                let CalendarEvent::Selected(date) = event;
                events.borrow_mut().push(*date);
            }));
            this
        }
    }
    impl Render for EventHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Empty
        }
    }
    fn state(cx: &mut gpui::TestAppContext, date: Date) -> gpui::Entity<CalendarState> {
        let (state, _) = cx.add_window_view(CalendarState::new);
        state.update(cx, |state, _| {
            state.date = date;
        });
        state
    }
    #[gpui::test]
    fn range_selection_restarts_and_completes(cx: &mut gpui::TestAppContext) {
        let s = state(cx, Date::Range(None, None));
        let a = NaiveDate::from_ymd_opt(2025, 2, 10).unwrap();
        let b = NaiveDate::from_ymd_opt(2025, 2, 12).unwrap();
        s.update(cx, |s, _| {
            assert!(!s.select_date(a));
            assert!(s.select_date(b));
        });
        assert_eq!(
            s.read_with(cx, |s, _| s.date()),
            Date::Range(Some(a), Some(b))
        );
        s.update(cx, |s, _| assert!(!s.select_date(a)));
        assert_eq!(s.read_with(cx, |s, _| s.date()), Date::Range(Some(a), None));
    }
    #[gpui::test]
    fn disabled_date_is_rejected(cx: &mut gpui::TestAppContext) {
        let s = state(cx, Date::Single(None));
        s.update(cx, |s, _| {
            s.disabled_matcher = Some(Rc::new(Matcher::range(
                Some(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap()),
                Some(NaiveDate::from_ymd_opt(2025, 1, 31).unwrap()),
            )))
        });
        s.update(cx, |s, _| {
            assert!(!s.select_date(NaiveDate::from_ymd_opt(2025, 1, 2).unwrap()))
        });
    }
    #[gpui::test]
    fn month_navigation_crosses_year(cx: &mut gpui::TestAppContext) {
        let s = state(
            cx,
            Date::Single(Some(NaiveDate::from_ymd_opt(2025, 1, 1).unwrap())),
        );
        s.update(cx, |s, _| {
            s.apply_date(Date::Single(Some(
                NaiveDate::from_ymd_opt(2025, 1, 1).unwrap(),
            )));
            s.prev_month();
        });
        assert_eq!(
            s.read_with(cx, |s, _| (s.current_year(), s.current_month())),
            (2024, 12)
        );
        s.update(cx, |s, _| s.next_month());
        assert_eq!(
            s.read_with(cx, |s, _| (s.current_year(), s.current_month())),
            (2025, 1)
        );
    }

    #[gpui::test]
    fn six_week_month_is_not_truncated(cx: &mut gpui::TestAppContext) {
        let s = state(
            cx,
            Date::Single(Some(NaiveDate::from_ymd_opt(2025, 8, 1).unwrap())),
        );
        s.update(cx, |s, _| {
            s.apply_date(Date::Single(Some(
                NaiveDate::from_ymd_opt(2025, 8, 1).unwrap(),
            )));
            assert_eq!(s.month_days().len(), 1);
            assert_eq!(s.month_days()[0].len(), 6);
            assert_eq!(s.days().len(), 6);
            assert_eq!(s.month_days()[0][5][0].day(), 31);
        });
    }

    #[gpui::test]
    fn day_month_and_year_views_have_complete_transitions(cx: &mut gpui::TestAppContext) {
        let s = state(cx, Date::Single(None));
        s.update(cx, |s, _| {
            assert_eq!(s.view(), CalendarView::Day);
            s.set_view(CalendarView::Month);
            s.select_month(11);
            assert_eq!((s.view(), s.current_month()), (CalendarView::Day, 11));
            s.set_view(CalendarView::Year);
            s.select_year(2032);
            assert_eq!((s.view(), s.current_year()), (CalendarView::Day, 2032));
        });
    }

    #[gpui::test]
    fn the_list_of_years_opens_at_the_year_that_shows(cx: &mut gpui::TestAppContext) {
        let s = state(cx, Date::Single(None));
        s.update(cx, |s, _| {
            s.apply_year_range((2000, 2050));
            let day = |year| NaiveDate::from_ymd_opt(year, 12, 5);
            s.apply_date(Date::Single(day(2041)));
            assert_eq!(s.years_on_page(), (2040..2050).collect::<Vec<_>>());
            s.select_year(2039);
            assert_eq!(s.years_on_page(), (2020..2040).collect::<Vec<_>>());
            s.next_month();
            assert_eq!(s.years_on_page()[0], 2040);
            s.prev_month();
            assert_eq!(s.years_on_page()[0], 2020);
            // Years outside of the list show its nearest page.
            s.apply_date(Date::Single(day(1950)));
            assert_eq!(s.years_on_page()[0], 2000);
            assert!(!s.has_prev_year_page());
            s.apply_date(Date::Single(day(2100)));
            assert_eq!(s.years_on_page()[0], 2040);
            assert!(!s.has_next_year_page());
            // A shorter last page still counts as one.
            assert!(s.prev_year_page() && s.next_year_page());
        });
    }

    #[gpui::test]
    fn the_arrows_stop_at_the_first_and_the_last_year(cx: &mut gpui::TestAppContext) {
        let s = state(cx, Date::Single(None));
        s.update(cx, |s, _| {
            s.apply_date(Date::Single(NaiveDate::from_ymd_opt(1, 2, 1)));
            s.prev_month();
            assert_eq!(s.can_turn(), (false, true));
            s.prev_month();
            assert_eq!((s.current_year(), s.current_month()), (1, 1));
            s.number_of_months = 2;
            s.apply_date(Date::Single(NaiveDate::from_ymd_opt(9999, 10, 1)));
            s.next_month();
            assert_eq!(s.can_turn(), (true, false));
            s.set_view(CalendarView::Month);
            assert_eq!(s.can_turn(), (false, false));
        });
    }

    /// A window can stay open overnight.
    #[gpui::test]
    fn today_is_read_again(cx: &mut gpui::TestAppContext) {
        struct Page(Entity<CalendarState>);
        impl Render for Page {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                Calendar::new("calendar", &self.0)
            }
        }
        let today = NaiveDate::from_ymd_opt(2026, 9, 30).unwrap();
        TODAY.set(Some(today));
        let (page, cx) =
            cx.add_window_view(|window, cx| Page(cx.new(|cx| CalendarState::new(window, cx))));
        let calendar = page.read_with(cx, |page, _| page.0.clone());
        cx.run_until_parked();
        assert_eq!(calendar.read_with(cx, |it, _| it.today()), today);
        let tomorrow = today.succ_opt().unwrap();
        TODAY.set(Some(tomorrow));
        cx.executor().advance_clock(Duration::from_secs(61));
        cx.run_until_parked();
        assert_eq!(calendar.read_with(cx, |it, _| it.today()), tomorrow);
        // September stays.
        assert_eq!(calendar.read_with(cx, |it, _| it.current_month()), 9);
        TODAY.set(None);
    }

    #[gpui::test]
    fn year_page_navigation_respects_both_bounds(cx: &mut gpui::TestAppContext) {
        let s = state(cx, Date::Single(None));
        s.update(cx, |s, _| {
            s.apply_year_range((2000, 2041));
            while s.prev_year_page() {}
            assert!(!s.has_prev_year_page());
            assert!(!s.prev_year_page());
            assert!(s.next_year_page());
            while s.next_year_page() {}
            assert!(!s.has_next_year_page());
            assert!(!s.next_year_page());
        });
    }

    #[gpui::test]
    fn activation_emits_only_for_complete_enabled_values(cx: &mut gpui::TestAppContext) {
        let (harness, _) = cx.add_window_view(EventHarness::new);
        let s = harness.read_with(cx, |h, _| h.calendar.clone());
        s.update(cx, |s, _| s.date = Date::Range(None, None));
        let start = NaiveDate::from_ymd_opt(2025, 4, 4).unwrap();
        let end = NaiveDate::from_ymd_opt(2025, 4, 8).unwrap();
        s.update(cx, |s, cx| {
            assert!(!s.activate_date(start, cx));
            assert!(s.activate_date(end, cx));
            assert_eq!(s.date(), Date::Range(Some(start), Some(end)));
            s.set_disabled_matcher_shared(Some(Rc::new(Matcher::custom(move |d| *d == start))));
            assert!(!s.activate_date(start, cx));
            assert_eq!(s.date(), Date::Range(Some(start), Some(end)));
        });
        assert_eq!(
            harness.read_with(cx, |h, _| h.events.borrow().clone()),
            vec![Date::Range(Some(start), Some(end))]
        );

        s.update(cx, |s, cx| {
            s.date = Date::Single(None);
            assert!(s.activate_date(end, cx));
            assert_eq!(s.date(), Date::Single(Some(end)));
        });
        assert_eq!(
            harness.read_with(cx, |h, _| h.events.borrow().clone()),
            vec![Date::Range(Some(start), Some(end)), Date::Single(Some(end))]
        );
    }
}
