//! Where a key goes among the days, the months, or the years of a calendar.

use std::ops::RangeInclusive;

use chrono::{Datelike, Days, Months, NaiveDate, Weekday};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    /// To the cells beside this one.
    Cells(i32),
    Rows(i32),
    RowStart,
    RowEnd,
    /// Months while the days show, and pages of years.
    Pages(i32),
    /// Only among the days.
    Years(i32),
}

/// The months that the arrows and the keys reach. They count from January of the year 0.
pub(super) const MONTHS: RangeInclusive<i32> = 12..=9999 * 12 + 11;

pub(super) fn month_of(day: NaiveDate) -> i32 {
    day.year() * 12 + day.month0() as i32
}

pub(super) fn year_and_month(month: i32) -> (i32, u32) {
    (month.div_euclid(12), month.rem_euclid(12) as u32 + 1)
}

pub(super) fn first_of(month: i32) -> NaiveDate {
    let (year, month) = year_and_month(month);
    NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_default()
}

/// The place of a day in its week.
fn column(day: NaiveDate, first_day: Weekday) -> i32 {
    let day = day.weekday().num_days_from_sunday() + 7 - first_day.num_days_from_sunday();
    day as i32 % 7
}

/// The day that a key goes to from `day`. A month that's too short for it gives its last day.
pub(super) fn step_day(day: NaiveDate, step: Step, first_day: Weekday) -> NaiveDate {
    let far = |by: i32| u64::from(by.unsigned_abs());
    let add_days = |by: i32| match by < 0 {
        true => day.checked_sub_days(Days::new(far(by))),
        false => day.checked_add_days(Days::new(far(by))),
    };
    let add_months = |by: i32| match by < 0 {
        true => day.checked_sub_months(Months::new(by.unsigned_abs())),
        false => day.checked_add_months(Months::new(by.unsigned_abs())),
    };
    let to = match step {
        Step::Cells(by) => add_days(by),
        Step::Rows(by) => add_days(by * 7),
        Step::RowStart => add_days(-column(day, first_day)),
        Step::RowEnd => add_days(6 - column(day, first_day)),
        Step::Pages(by) => add_months(by),
        Step::Years(by) => add_months(by * 12),
    };
    to.filter(|to| MONTHS.contains(&month_of(*to)))
        .unwrap_or(day)
}

/// The cell that a key goes to in rows of `columns`. It can be out of them.
pub(super) fn step_cell(cell: i32, step: Step, columns: i32) -> i32 {
    let row_start = cell - cell.rem_euclid(columns);
    match step {
        Step::Cells(by) => cell + by,
        Step::Rows(by) => cell + by * columns,
        Step::RowStart => row_start,
        Step::RowEnd => row_start + columns - 1,
        Step::Pages(_) | Step::Years(_) => cell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    #[test]
    fn a_key_goes_from_day_to_day() {
        let to = |from, step| step_day(day(from), step, Weekday::Mon).to_string();
        assert_eq!(to("2026-09-15", Step::Cells(-1)), "2026-09-14");
        assert_eq!(to("2026-09-30", Step::Cells(1)), "2026-10-01");
        assert_eq!(to("2026-09-03", Step::Rows(-1)), "2026-08-27");
        // A Tuesday, in a week that begins on Monday.
        assert_eq!(to("2026-09-15", Step::RowStart), "2026-09-14");
        assert_eq!(to("2026-09-15", Step::RowEnd), "2026-09-20");
        assert_eq!(
            step_day(day("2026-09-15"), Step::RowStart, Weekday::Sun),
            day("2026-09-13")
        );
        assert_eq!(to("2026-01-31", Step::Pages(1)), "2026-02-28");
        assert_eq!(to("2024-02-29", Step::Years(-1)), "2023-02-28");
        // The first and the last day stay where they are.
        assert_eq!(to("0001-01-01", Step::Cells(-1)), "0001-01-01");
        assert_eq!(to("9999-12-20", Step::Pages(1)), "9999-12-20");
    }

    #[test]
    fn a_key_goes_from_cell_to_cell() {
        assert_eq!(step_cell(4, Step::Rows(-1), 3), 1);
        assert_eq!(step_cell(4, Step::RowStart, 3), 3);
        assert_eq!(step_cell(3, Step::RowEnd, 3), 5);
        assert_eq!(step_cell(11, Step::Cells(1), 3), 12);
    }

    #[test]
    fn months_count_from_the_year_0() {
        let month = month_of(day("2026-09-15"));
        assert_eq!(year_and_month(month), (2026, 9));
        assert_eq!(first_of(month + 4), day("2027-01-01"));
        assert_eq!(year_and_month(-1), (-1, 12));
    }
}
