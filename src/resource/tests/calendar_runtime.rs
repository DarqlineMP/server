//! Calendar arithmetic behind `dlmp.date` and `dlmp.time`: round trips at the edges, offsets across midnight, the
//! carry of fields out of range and the range of years.

use super::super::calendar::{Date, Fields, date, time};

fn at(unix: i64, offset: i64) -> Date {
    date(unix, offset).expect("in range")
}

fn fields(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Fields {
    Fields {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }
}

fn ymd_hms(d: Date) -> (i64, u8, u8, u8, u8, u8) {
    (d.year, d.month, d.day, d.hour, d.minute, d.second)
}

#[test]
fn dates_and_unix_times_round_trip_at_the_edges() {
    // (unix, offset, date, weekday, yearday)
    let cases = [
        (0, 0, (1970, 1, 1, 0, 0, 0), 4, 1),
        (951_782_400, 0, (2000, 2, 29, 0, 0, 0), 2, 60),
        (1_709_208_000, 0, (2024, 2, 29, 12, 0, 0), 4, 60),
        (1_735_689_599, 0, (2024, 12, 31, 23, 59, 59), 2, 366),
        (1_767_225_599, 0, (2025, 12, 31, 23, 59, 59), 3, 365),
        // Across midnight both ways: UTC-5 is still the old year, UTC+3 and UTC+5:30 are already the new one.
        (1_767_225_600, -300, (2025, 12, 31, 19, 0, 0), 3, 365),
        (1_767_214_800, 180, (2026, 1, 1, 0, 0, 0), 4, 1),
        (1_767_205_800, 330, (2026, 1, 1, 0, 0, 0), 4, 1),
        (0, -720, (1969, 12, 31, 12, 0, 0), 3, 365),
        (-62_135_596_800, 0, (1, 1, 1, 0, 0, 0), 1, 1),
        (253_402_300_799, 0, (9999, 12, 31, 23, 59, 59), 5, 365),
    ];
    for (unix, offset, expected, weekday, yearday) in cases {
        let d = at(unix, offset);
        assert_eq!(ymd_hms(d), expected, "{unix} at {offset}");
        assert_eq!((d.weekday, d.yearday), (weekday, yearday), "{unix} at {offset}");
        let (y, mo, da, h, mi, s) = expected;
        let back = time(&fields(y, mo.into(), da.into(), h.into(), mi.into(), s.into()), offset);
        assert_eq!(back, Ok(unix), "{expected:?} at {offset}");
    }
}

#[test]
fn every_day_of_four_centuries_round_trips() {
    // From 1900 through 2299: the leap rules of 100 and 400 years, every weekday and yearday in a row.
    let first = time(&fields(1900, 1, 1, 0, 0, 0), 0).expect("1900");
    let mut previous: Option<Date> = None;
    for n in 0..146_097 {
        let unix = first + n * 86_400 + 45_296;
        let d = at(unix, 0);
        assert_eq!((d.hour, d.minute, d.second), (12, 34, 56));
        let fields = fields(d.year, d.month.into(), d.day.into(), 12, 34, 56);
        assert_eq!(time(&fields, 0), Ok(unix), "{d:?}");
        if let Some(p) = previous {
            assert_eq!(d.weekday, p.weekday % 7 + 1, "{d:?}");
            let new_year = d.year != p.year;
            assert_eq!(d.yearday, if new_year { 1 } else { p.yearday + 1 }, "{d:?}");
        }
        previous = Some(d);
    }
    assert_eq!(
        at(time(&fields(1900, 12, 31, 0, 0, 0), 0).unwrap(), 0).yearday,
        365,
        "1900 is not a leap year"
    );
    assert_eq!(
        at(time(&fields(2000, 12, 31, 0, 0, 0), 0).unwrap(), 0).yearday,
        366,
        "2000 is a leap year"
    );
}

#[test]
fn fields_out_of_range_carry_into_the_next() {
    let carried = |f: Fields| ymd_hms(at(time(&f, 0).expect("in range"), 0));
    assert_eq!(carried(fields(2026, 1, 32, 0, 0, 0)), (2026, 2, 1, 0, 0, 0));
    assert_eq!(carried(fields(2026, 13, 1, 0, 0, 0)), (2027, 1, 1, 0, 0, 0));
    assert_eq!(carried(fields(2026, 0, 1, 0, 0, 0)), (2025, 12, 1, 0, 0, 0));
    assert_eq!(carried(fields(2026, -1, 1, 0, 0, 0)), (2025, 11, 1, 0, 0, 0));
    assert_eq!(carried(fields(2026, 3, 0, 0, 0, 0)), (2026, 2, 28, 0, 0, 0));
    assert_eq!(carried(fields(2024, 3, 0, 0, 0, 0)), (2024, 2, 29, 0, 0, 0));
    assert_eq!(carried(fields(1900, 2, 29, 0, 0, 0)), (1900, 3, 1, 0, 0, 0));
    assert_eq!(carried(fields(2026, 1, 1, 25, 0, 0)), (2026, 1, 2, 1, 0, 0));
    assert_eq!(carried(fields(2026, 1, 1, 0, 1440, 0)), (2026, 1, 2, 0, 0, 0));
    assert_eq!(carried(fields(2026, 1, 1, 0, 0, -1)), (2025, 12, 31, 23, 59, 59));
    assert_eq!(carried(fields(2025, 12, 31, 23, 59, 60)), (2026, 1, 1, 0, 0, 0));
    assert_eq!(carried(fields(2026, 1, 1 + 365, 0, 0, 0)), (2027, 1, 1, 0, 0, 0));
    // The year bound applies to the carried date, not to the year the months carry into.
    assert_eq!(carried(fields(9999, 25, -366, 0, 0, 0)), (9999, 12, 31, 0, 0, 0));
    assert_eq!(carried(fields(0, 13, 1, 0, 0, 0)), (1, 1, 1, 0, 0, 0));
    assert_eq!(carried(fields(10_000, 1, 0, 0, 0, 0)), (9999, 12, 31, 0, 0, 0));
}

#[test]
fn the_offset_and_the_years_are_bounded() {
    let years = Some("the date is outside years 1 to 9999".to_string());
    assert_eq!(date(253_402_300_800, 0).err(), years);
    assert_eq!(date(253_402_300_799, 1).err(), years);
    assert_eq!(date(-62_135_596_800, -1).err(), years);
    assert_eq!(date(i64::MAX, 840).err(), years);
    assert_eq!(date(i64::MIN, -720).err(), years);
    assert_eq!(time(&fields(10_000, 1, 1, 0, 0, 0), 0).err(), years);
    assert_eq!(time(&fields(9999, 12, 31, 23, 59, 60), 0).err(), years);
    assert_eq!(time(&fields(1, 1, 1, 0, 0, 0), 1), Ok(-62_135_596_860));
    assert_eq!(time(&fields(0, 12, 31, 0, 0, 0), 0).err(), years);
    assert_eq!(time(&fields(i64::MAX, i64::MAX, 1, 0, 0, 0), 0).err(), years);
    assert_eq!(time(&fields(i64::MIN, 1, 1, 0, 0, 0), 0).err(), years);
    assert_eq!(
        time(&fields(2026, 1, i64::MAX, i64::MAX, i64::MAX, i64::MAX), 0).err(),
        years
    );
    assert_eq!(time(&fields(2026, 1, i64::MIN, 0, 0, 0), 0).err(), years);

    let offset = |o: i64| Some(format!("utc offset {o} out of range (-720..=840 minutes)"));
    assert_eq!(date(0, 841).err(), offset(841));
    assert_eq!(date(0, -721).err(), offset(-721));
    assert_eq!(time(&fields(2026, 1, 1, 0, 0, 0), 841).err(), offset(841));
    assert_eq!(time(&fields(2026, 1, 1, 0, 0, 0), i64::MIN).err(), offset(i64::MIN));
    assert_eq!(time(&fields(2026, 1, 1, 0, 0, 0), 840), Ok(1_767_225_600 - 840 * 60));
}
