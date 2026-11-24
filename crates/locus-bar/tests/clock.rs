#![allow(clippy::unwrap_used, reason = "test fixtures")]

mod common;

use std::time::Duration;

use locus_bar::providers::clock::{Unit, options_unit, time_zone, unit, until_next};
use locus_bar::widgets::clock_text;
use locus_config::ClockOptions;

fn at(h: i8, m: i8, s: i8, nanos: i32) -> jiff::ZonedDateTime {
    jiff::civil::date(2026, 10, 9)
        .at(h, m, s, nanos)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .unwrap()
}

#[test]
fn finest_unit_of_a_format() {
    for (format, expected) in [
        ("%H:%M", Unit::Minute),
        ("%a %d %b  %H:%M", Unit::Minute),
        ("%H:%M:%S", Unit::Second),
        ("%T", Unit::Second),
        ("%s", Unit::Second),
        ("%r", Unit::Second),
        ("%X", Unit::Second),
        ("%c", Unit::Second),
        ("%-S", Unit::Second),
        ("%%S", Unit::Minute),
        ("%Y-%m-%d", Unit::Minute),
    ] {
        assert_eq!(unit(format), expected, "{format}");
    }
    let mut options = ClockOptions::default();
    assert_eq!(options_unit(&options), Unit::Minute);
    options.alt_format = Some("%T".into());
    assert_eq!(options_unit(&options), Unit::Second);
}

#[test]
fn next_boundary_table() {
    let cases = [
        (
            at(12, 0, 59, 500_000_000),
            Unit::Minute,
            Duration::from_millis(500),
        ),
        (at(12, 0, 0, 0), Unit::Minute, Duration::from_secs(60)),
        (
            at(12, 0, 30, 250_000_000),
            Unit::Minute,
            Duration::from_millis(29_750),
        ),
        (
            at(12, 0, 30, 250_000_000),
            Unit::Second,
            Duration::from_millis(750),
        ),
        (
            at(23, 59, 59, 999_999_999),
            Unit::Second,
            Duration::from_millis(1),
        ),
    ];
    for (now, unit, expected) in cases {
        assert_eq!(until_next(&now, unit), expected, "{now} {unit:?}");
    }
}

#[test]
fn time_zones_offsets_and_names() {
    let now = at(12, 0, 0, 0);
    let plus = time_zone(Some("+05:30")).unwrap();
    let options = ClockOptions {
        format: "%H:%M".into(),
        ..ClockOptions::default()
    };
    assert_eq!(
        clock_text(&options, &now.with_time_zone(plus), false),
        "17:30"
    );
    let kyiv = time_zone(Some("Europe/Kyiv")).unwrap();
    assert_eq!(
        clock_text(&options, &now.with_time_zone(kyiv), false),
        "15:00"
    );
    let err = time_zone(Some("Mars/Olympus")).unwrap_err();
    assert_eq!(err.code(), "bar_config");
    assert!(err.to_string().contains("Mars/Olympus"), "{err}");
    time_zone(None).unwrap();
}

#[test]
fn alt_format_toggles() {
    let now = common::now();
    let options = ClockOptions {
        format: "%H:%M".into(),
        alt_format: Some("%Y-%m-%d".into()),
        ..ClockOptions::default()
    };
    assert_eq!(clock_text(&options, &now, false), "14:05");
    assert_eq!(clock_text(&options, &now, true), "2026-10-09");
    let plain = ClockOptions {
        alt_format: None,
        ..options
    };
    assert_eq!(clock_text(&plain, &now, true), "14:05");
}
