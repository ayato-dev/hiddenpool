//! Dates in a query: ages such as `7d`, days such as `2026-12-01` and ranges of days.

use super::{Comparison, Now};
use crate::clock::days_from_civil;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DateTest {
    /// How long ago, in milliseconds: `>7d` is more than a week ago.
    Age(Comparison, i64),
    /// Days since 1970-01-01 on the clock on the wall.
    Day(Comparison, i64),
    /// Both days included.
    Days(i64, i64),
    Never,
    Ever,
}

impl DateTest {
    /// `None` when the text is not a date.
    pub(super) fn parse(text: &str) -> Option<Self> {
        match text {
            "none" => return Some(Self::Never),
            "any" => return Some(Self::Ever),
            _ => {}
        }
        if let Some((from, to)) = text.split_once("..") {
            return Some(Self::Days(parse_day(from)?, parse_day(to)?));
        }
        let (comparison, date) = split_comparison(text);
        if let Some(age) = parse_age(date) {
            // Without a sign: within that time.
            return Some(Self::Age(
                comparison.unwrap_or(Comparison::LessOrEqual),
                age,
            ));
        }
        let day = parse_day(date)?;
        Some(match comparison {
            Some(comparison) => Self::Day(comparison, day),
            None => Self::Days(day, day),
        })
    }

    pub(super) fn holds(self, moment: Option<i64>, now: Now) -> bool {
        let Some(moment) = moment else {
            return self == Self::Never;
        };
        let day = || (moment + (now.utc_offset_ms)(moment)).div_euclid(DAY);
        match self {
            Self::Age(comparison, age) => comparison.holds((now.unix_ms - moment).cmp(&age)),
            Self::Day(comparison, bound) => comparison.holds(day().cmp(&bound)),
            Self::Days(from, to) => (from..=to).contains(&day()),
            Self::Never => false,
            Self::Ever => true,
        }
    }
}

/// Splits a leading `<`, `<=`, `>` or `>=` off.
pub(super) fn split_comparison(text: &str) -> (Option<Comparison>, &str) {
    [
        ("<=", Comparison::LessOrEqual),
        (">=", Comparison::GreaterOrEqual),
        ("<", Comparison::Less),
        (">", Comparison::Greater),
    ]
    .into_iter()
    .find_map(|(sign, comparison)| Some((Some(comparison), text.strip_prefix(sign)?)))
    .unwrap_or((None, text))
}

/// `30m`, `12h`, `7d`, `3w`, `6m`, `1y`. The `m` after a number up to 12 means months, after a
/// larger one minutes: nobody asks for the last 6 minutes or the last 30 months.
fn parse_age(text: &str) -> Option<i64> {
    let unit = text.chars().last()?;
    let number: i64 = text.strip_suffix(unit)?.parse().ok()?;
    let unit = match unit {
        'm' if number <= 12 => 30 * DAY,
        'm' => MINUTE,
        'h' => HOUR,
        'd' => DAY,
        'w' => 7 * DAY,
        'y' => 365 * DAY,
        _ => return None,
    };
    (number > 0).then(|| number.checked_mul(unit)).flatten()
}

fn parse_day(text: &str) -> Option<i64> {
    let mut parts = text.split('-');
    let mut next = |digits: usize| -> Option<i64> {
        let part = parts.next()?;
        (part.len() == digits).then(|| part.parse().ok()).flatten()
    };
    let (year, month, day) = (next(4)?, next(2)?, next(2)?);
    if parts.next().is_some() {
        return None;
    }
    days_from_civil(year, month, day)
}
