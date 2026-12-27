#![expect(clippy::unwrap_used, reason = "helpers outside #[test] functions")]

mod common;

use common::in_child_zone;
use forge_types::{DatePattern, NamesLanguage, PatternZone};
use time::{Date, Month, OffsetDateTime, UtcOffset};

const FULL_PATTERN: &str = "yyyy-MM-dd HH:mm:ss xxx";

fn utc(year: i32, month: Month, day: u8, hms: (u8, u8, u8)) -> OffsetDateTime {
    Date::from_calendar_date(year, month, day)
        .unwrap()
        .with_hms(hms.0, hms.1, hms.2)
        .unwrap()
        .assume_offset(UtcOffset::UTC)
}

fn local(pattern: &str, value: OffsetDateTime) -> String {
    DatePattern::parse(pattern)
        .unwrap()
        .format(value, PatternZone::Local, NamesLanguage::En)
}

#[test]
fn local_zone_follows_kyiv_fall_back_on_last_october_sunday() {
    if !in_child_zone(
        "local_zone_follows_kyiv_fall_back_on_last_october_sunday",
        "Europe/Kyiv",
    ) {
        return;
    }
    for (instant, expected) in [
        (
            utc(2026, Month::October, 25, (0, 59, 59)),
            "2026-10-25 03:59:59 +03:00",
        ),
        (
            utc(2026, Month::October, 25, (1, 0, 0)),
            "2026-10-25 03:00:00 +02:00",
        ),
        (
            utc(2026, Month::October, 24, (22, 30, 0)),
            "2026-10-25 01:30:00 +03:00",
        ),
    ] {
        assert_eq!(local(FULL_PATTERN, instant), expected, "{instant}");
    }
}

#[test]
fn local_zone_renders_negative_half_hour_offset() {
    if !in_child_zone(
        "local_zone_renders_negative_half_hour_offset",
        "America/St_Johns",
    ) {
        return;
    }
    assert_eq!(
        local(FULL_PATTERN, utc(2026, Month::January, 15, (2, 0, 0))),
        "2026-01-14 22:30:00 -03:30"
    );
}

#[test]
fn local_zone_ignores_input_offset() {
    if !in_child_zone("local_zone_ignores_input_offset", "Europe/Kyiv") {
        return;
    }
    let tokyo =
        utc(2026, Month::January, 15, (12, 0, 0)).to_offset(UtcOffset::from_hms(9, 0, 0).unwrap());
    assert_eq!(local(FULL_PATTERN, tokyo), "2026-01-15 14:00:00 +02:00");
}

#[test]
fn utc_zone_ignores_system_zone() {
    if !in_child_zone("utc_zone_ignores_system_zone", "Europe/Kyiv") {
        return;
    }
    let rendered = DatePattern::parse(FULL_PATTERN).unwrap().format(
        utc(2026, Month::July, 1, (12, 0, 0)),
        PatternZone::Utc,
        NamesLanguage::En,
    );
    assert_eq!(rendered, "2026-07-01 12:00:00 +00:00");
}

#[test]
fn local_zone_renders_last_supported_instant_in_local_time() {
    if !in_child_zone(
        "local_zone_renders_last_supported_instant_in_local_time",
        "Europe/Kyiv",
    ) {
        return;
    }
    assert_eq!(
        local(FULL_PATTERN, utc(9999, Month::December, 30, (21, 0, 0))),
        "9999-12-30 23:00:00 +02:00"
    );
}

#[test]
fn local_zone_falls_back_to_utc_outside_supported_range() {
    if !in_child_zone(
        "local_zone_falls_back_to_utc_outside_supported_range",
        "Europe/Kyiv",
    ) {
        return;
    }
    for (instant, expected) in [
        (
            utc(9999, Month::December, 31, (23, 0, 0)),
            "9999-12-31 23:00:00 +00:00",
        ),
        (
            utc(-9999, Month::January, 1, (0, 0, 0)),
            "-9999-01-01 00:00:00 +00:00",
        ),
    ] {
        assert_eq!(local(FULL_PATTERN, instant), expected, "{instant}");
    }
}

#[test]
fn parse_text_in_local_zone_reads_kyiv_civil_time_with_its_offset() {
    if !in_child_zone(
        "parse_text_in_local_zone_reads_kyiv_civil_time_with_its_offset",
        "Europe/Kyiv",
    ) {
        return;
    }
    let pattern = DatePattern::parse("yyyy-MM-dd HH:mm").unwrap();
    for (text, instant, offset_hours) in [
        (
            "2026-01-15 12:00",
            utc(2026, Month::January, 15, (10, 0, 0)),
            2,
        ),
        ("2026-07-01 12:00", utc(2026, Month::July, 1, (9, 0, 0)), 3),
        (
            "2026-03-29 03:30",
            utc(2026, Month::March, 29, (1, 30, 0)),
            3,
        ),
        (
            "2026-10-25 03:30",
            utc(2026, Month::October, 25, (0, 30, 0)),
            3,
        ),
    ] {
        let parsed = pattern
            .parse_text(text, PatternZone::Local, NamesLanguage::En)
            .unwrap();
        assert_eq!(
            (parsed, parsed.offset().whole_hours()),
            (instant, offset_hours),
            "{text}"
        );
    }
}
