//! Moments as people say them (07 §20).

use gpui_kit::{App, SharedString};
use hp_domain::clock::{CivilUtc, civil_utc};
use hp_domain::{Clock as _, SystemClock};

use super::i18n;

const DAY: i64 = 24 * 60 * 60 * 1000;

/// How far a day is from today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Day {
    Today,
    Yesterday,
    ThisYear,
    Earlier,
}

impl Day {
    /// Both moments are on the clock on the wall.
    fn of(moment: i64, now: i64) -> Self {
        match now.div_euclid(DAY) - moment.div_euclid(DAY) {
            0 => Self::Today,
            1 => Self::Yesterday,
            _ if civil_utc(moment).year == civil_utc(now).year => Self::ThisYear,
            _ => Self::Earlier,
        }
    }
}

fn on_the_wall(unix_ms: i64) -> i64 {
    unix_ms + hp_platform::os::utc_offset_ms(unix_ms)
}

/// The number of the day on the clock on the wall.
pub fn today() -> i64 {
    on_the_wall(SystemClock.now_ms()).div_euclid(DAY)
}

/// `сегодня, 14:05`, `12 дек, 14:05` or `12 дек 2025`.
pub fn moment(unix_ms: i64, cx: &App) -> SharedString {
    let local = on_the_wall(unix_ms);
    let CivilUtc {
        year,
        month,
        day,
        hour,
        minute,
        ..
    } = civil_utc(local);
    let key = match Day::of(local, on_the_wall(SystemClock.now_ms())) {
        Day::Today => "time.today",
        Day::Yesterday => "time.yesterday",
        Day::ThisYear => "time.this_year",
        Day::Earlier => "time.earlier",
    };
    let locale = i18n::locale(cx);
    let month = locale.text(&format!("time.month.m{month}")).into_owned();
    let values = [
        ("time", format!("{hour:02}:{minute:02}")),
        ("day", day.to_string()),
        ("month", month),
        ("year", year.to_string()),
    ];
    let values = values
        .each_ref()
        .map(|(name, value)| (*name, value.as_str()));
    locale.fill(key, &values).into()
}

/// `дек 2026` for `2026-12`.
pub fn month(year_and_month: &str, cx: &App) -> SharedString {
    let Some((year, month)) = year_and_month.split_once('-') else {
        return year_and_month.to_owned().into();
    };
    let month = month.trim_start_matches('0');
    let month = i18n::text(&format!("time.month.m{month}"), cx);
    format!("{month}\u{a0}{year}").into()
}

/// How far something is, from 0 to 1.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a bar on the screen has a few hundred pixels"
)]
pub fn share(done: u64, total: u64) -> f32 {
    (done as f64 / total.max(1) as f64).min(1.) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_told_by_its_distance_from_today() {
        // 2026-12-22, 00:30.
        let now = 1_797_897_600_000 + DAY / 48;
        assert_eq!(Day::of(now, now), Day::Today);
        assert_eq!(Day::of(now - DAY / 24, now), Day::Yesterday);
        assert_eq!(Day::of(now - 2 * DAY, now), Day::ThisYear);
        assert_eq!(Day::of(now - 400 * DAY, now), Day::Earlier);
        // A clock that was set back.
        assert_eq!(Day::of(now + DAY, now), Day::ThisYear);
    }
}
