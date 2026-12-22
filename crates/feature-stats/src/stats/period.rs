//! Calendar week, month, year, or all-time periods and stepping helpers.

use chrono::{Datelike as _, Days, Months, NaiveDate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Span {
    Week,
    Month,
    Year,
    All,
}

impl Span {
    pub const ALL: [Span; 4] = [Self::Week, Self::Month, Self::Year, Self::All];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Day,
    Month,
    Year,
}

impl Unit {
    pub fn start_of(self, day: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => day,
            Self::Month => day.with_day(1).unwrap_or(day),
            Self::Year => NaiveDate::from_ymd_opt(day.year(), 1, 1).unwrap_or(day),
        }
    }

    pub fn next(self, start: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => start + Days::new(1),
            Self::Month => start + Months::new(1),
            Self::Year => start + Months::new(12),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Period {
    pub span: Span,
    pub start: NaiveDate,
}

const ALL_TIME_MONTHS: i32 = 24;

impl Period {
    pub fn containing(span: Span, day: NaiveDate, first: Option<NaiveDate>) -> Self {
        let start = match span {
            Span::Week => day - Days::new(u64::from(day.weekday().num_days_from_monday())),
            Span::Month => Unit::Month.start_of(day),
            Span::Year => Unit::Year.start_of(day),
            Span::All => first.unwrap_or(day).min(day),
        };
        Self { span, start }
    }

    pub fn end(&self, today: NaiveDate) -> NaiveDate {
        match self.span {
            Span::Week => self.start + Days::new(7),
            Span::Month => self.start + Months::new(1),
            Span::Year => self.start + Months::new(12),
            Span::All => today.succ_opt().unwrap_or(today),
        }
    }

    pub fn contains(&self, day: NaiveDate, today: NaiveDate) -> bool {
        (self.start..self.end(today)).contains(&day)
    }

    pub fn previous(&self) -> Option<Self> {
        let start = match self.span {
            Span::Week => self.start - Days::new(7),
            Span::Month => self.start - Months::new(1),
            Span::Year => self.start - Months::new(12),
            Span::All => return None,
        };
        Some(Self { start, ..*self })
    }

    pub fn next(&self, today: NaiveDate) -> Option<Self> {
        (self.span != Span::All).then(|| Self {
            start: self.end(today),
            ..*self
        })
    }

    pub fn is_current(&self, today: NaiveDate) -> bool {
        self.contains(today, today)
    }

    pub fn days_elapsed(&self, today: NaiveDate) -> u32 {
        let end = self.end(today).min(today.succ_opt().unwrap_or(today));
        (end - self.start).num_days().max(0) as u32
    }

    pub fn unit(&self, today: NaiveDate) -> Unit {
        match self.span {
            Span::Week | Span::Month => Unit::Day,
            Span::Year => Unit::Month,
            Span::All => {
                let months = (today.year() - self.start.year()) * 12 + today.month() as i32
                    - self.start.month() as i32;
                if months >= ALL_TIME_MONTHS {
                    Unit::Year
                } else {
                    Unit::Month
                }
            }
        }
    }

    pub fn bars(&self, today: NaiveDate) -> Vec<NaiveDate> {
        let (unit, end) = (self.unit(today), self.end(today));
        let (mut bars, mut at) = (Vec::new(), unit.start_of(self.start));
        while at < end {
            bars.push(at);
            at = unit.next(at);
        }
        bars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn calendar_periods_and_stepping() {
        // A Tuesday.
        let today = day("2026-11-03");
        let week = Period::containing(Span::Week, today, None);
        assert_eq!(week.start, day("2026-11-02"));
        assert_eq!(week.end(today), day("2026-11-09"));
        assert_eq!(week.days_elapsed(today), 2);
        assert!(week.is_current(today));
        let before = week.previous().unwrap();
        assert_eq!(before.start, day("2026-10-26"));
        assert_eq!(before.days_elapsed(today), 7);
        assert_eq!(before.next(today), Some(week));

        let month = Period::containing(Span::Month, day("2026-03-31"), None);
        assert_eq!(month.start, day("2026-03-01"));
        assert_eq!(month.previous().unwrap().start, day("2026-02-01"));
        assert_eq!(month.previous().unwrap().bars(today).len(), 28);

        let year = Period::containing(Span::Year, today, None);
        assert_eq!(year.bars(today).len(), 12);
        assert_eq!(year.unit(today), Unit::Month);
        let next = year.next(today).unwrap();
        assert_eq!(next.start, day("2027-01-01"));
        assert_eq!(next.days_elapsed(today), 0);
    }

    #[test]
    fn all_time_starts_with_the_history_and_charts_long_ones_by_year() {
        let today = day("2026-11-03");
        let short = Period::containing(Span::All, today, Some(day("2026-05-20")));
        assert_eq!(short.start, day("2026-05-20"));
        assert_eq!(short.unit(today), Unit::Month);
        assert_eq!(short.bars(today).first(), Some(&day("2026-05-01")));
        assert_eq!(short.bars(today).len(), 7);
        assert_eq!(short.previous(), None);
        assert_eq!(short.next(today), None);
        assert!(short.contains(today, today));

        let long = Period::containing(Span::All, today, Some(day("2022-02-10")));
        assert_eq!(long.unit(today), Unit::Year);
        assert_eq!(long.bars(today).len(), 5);
        // Without a history it is just today.
        assert_eq!(Period::containing(Span::All, today, None).start, today);
    }
}
