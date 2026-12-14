//! Calendar dates for `dlmp.date` and `dlmp.time`: the proleptic Gregorian calendar at a fixed UTC offset, without
//! daylight saving, locale or the computer's time zone. Pure functions: the caller supplies the unix time (ADR 0046).

use crate::clock::{MAX_UTC_OFFSET_MIN, MIN_UTC_OFFSET_MIN};

const DAY_SECS: i128 = 86_400;
/// The dates both functions handle, at the offset: years 1 through 9999.
pub(crate) const MIN_YEAR: i64 = 1;
pub(crate) const MAX_YEAR: i64 = 9999;

/// A calendar date and time of day; `weekday` runs 1..=7 from Monday, `yearday` 1..=366.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Date {
    pub(crate) year: i64,
    pub(crate) month: u8,
    pub(crate) day: u8,
    pub(crate) hour: u8,
    pub(crate) minute: u8,
    pub(crate) second: u8,
    pub(crate) weekday: u8,
    pub(crate) yearday: u16,
}

/// The fields `time` reads. A field out of its usual range carries into the next one, as in Lua's `os.time`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Fields {
    pub(crate) year: i64,
    pub(crate) month: i64,
    pub(crate) day: i64,
    pub(crate) hour: i64,
    pub(crate) minute: i64,
    pub(crate) second: i64,
}

/// The offset in minutes east of UTC, refused out of `MIN_UTC_OFFSET_MIN..=MAX_UTC_OFFSET_MIN`.
pub(crate) fn utc_offset(minutes: i64) -> Result<i64, String> {
    if (i64::from(MIN_UTC_OFFSET_MIN)..=i64::from(MAX_UTC_OFFSET_MIN)).contains(&minutes) {
        Ok(minutes)
    } else {
        Err(format!(
            "utc offset {minutes} out of range ({MIN_UTC_OFFSET_MIN}..={MAX_UTC_OFFSET_MIN} minutes)"
        ))
    }
}

/// The date of `unix` seconds at `utc_offset_min` minutes east of UTC; fails outside years `MIN_YEAR..=MAX_YEAR` at
/// that offset.
pub(crate) fn date(unix: i64, utc_offset_min: i64) -> Result<Date, String> {
    let local = i128::from(unix) + i128::from(utc_offset(utc_offset_min)?) * 60;
    check_range(local)?;
    let days = local.div_euclid(DAY_SECS);
    let secs = local.rem_euclid(DAY_SECS);
    let (year, month, day) = civil_from_days(days);
    // Ranges: the year by `check_range`, the rest by the Euclidean division above.
    Ok(Date {
        year: year as i64,
        month: month as u8,
        day: day as u8,
        hour: (secs / 3600) as u8,
        minute: (secs / 60 % 60) as u8,
        second: (secs % 60) as u8,
        // 1970-01-01 was a Thursday.
        weekday: ((days + 3).rem_euclid(7) + 1) as u8,
        yearday: (days - days_from_civil(year, 1, 1) + 1) as u16,
    })
}

/// The unix seconds of `fields` at `utc_offset_min` minutes east of UTC, after the carry; fails when the date after the
/// carry lies outside years `MIN_YEAR..=MAX_YEAR`.
pub(crate) fn time(fields: &Fields, utc_offset_min: i64) -> Result<i64, String> {
    let offset = utc_offset(utc_offset_min)?;
    // i128 holds every carry of i64 fields without overflow (below 2^90 seconds), so only the carried date is checked.
    let months = i128::from(fields.year) * 12 + i128::from(fields.month) - 1;
    let year = months.div_euclid(12);
    let month = months.rem_euclid(12) + 1;
    let local = (days_from_civil(year, month, 1) + i128::from(fields.day) - 1) * DAY_SECS
        + i128::from(fields.hour) * 3600
        + i128::from(fields.minute) * 60
        + i128::from(fields.second);
    check_range(local)?;
    Ok((local - i128::from(offset) * 60) as i64)
}

fn check_range(local: i128) -> Result<(), String> {
    let first = days_from_civil(i128::from(MIN_YEAR), 1, 1) * DAY_SECS;
    let end = days_from_civil(i128::from(MAX_YEAR) + 1, 1, 1) * DAY_SECS;
    if (first..end).contains(&local) {
        Ok(())
    } else {
        Err(out_of_range())
    }
}

fn out_of_range() -> String {
    format!("the date is outside years {MIN_YEAR} to {MAX_YEAR}")
}

// Days since 1970-01-01 from a date and back, by eras of 400 years (146097 days), each starting on March 1 so that the
// leap day ends the year. See https://howardhinnant.github.io/date_algorithms.html.

fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i128) -> (i128, i128, i128) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    (year, month, day)
}
