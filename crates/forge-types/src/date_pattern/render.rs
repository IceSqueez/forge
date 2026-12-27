use jiff::Timestamp;
use jiff::tz::TimeZone;
use time::{OffsetDateTime, UtcOffset};

use super::names::{self, NamesLanguage};
use super::syntax::{DateField, Padding, PatternPiece};
use super::units::{
    FOUR_DIGITS, HOURS_PER_HALF_DAY, NANOSECOND_DIGITS, OFFSET_SEPARATOR, SECONDS_PER_HOUR,
    SECONDS_PER_MINUTE, TWO_DIGITS,
};

const MINIMAL_DIGITS: usize = 1;
const YEARS_PER_CENTURY: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PatternZone {
    #[default]
    Local,
    Utc,
}

struct CivilFields {
    year: i32,
    month: u8,
    day: u8,
    days_from_monday: u8,
    hour: u8,
    minute: u8,
    second: u8,
    nanosecond: u32,
    offset_seconds: i32,
}

impl CivilFields {
    fn utc(value: OffsetDateTime) -> Self {
        let utc = value.to_offset(UtcOffset::UTC);
        Self {
            year: utc.year(),
            month: u8::from(utc.month()),
            day: utc.day(),
            days_from_monday: utc.weekday().number_days_from_monday(),
            hour: utc.hour(),
            minute: utc.minute(),
            second: utc.second(),
            nanosecond: utc.nanosecond(),
            offset_seconds: 0,
        }
    }

    fn local(value: OffsetDateTime) -> Self {
        let timestamp = i32::try_from(value.nanosecond())
            .ok()
            .and_then(|nanos| Timestamp::new(value.unix_timestamp(), nanos).ok());
        let Some(timestamp) = timestamp else {
            return Self::utc(value);
        };
        let zoned = timestamp.to_zoned_datetime(TimeZone::system());
        Self {
            year: i32::from(zoned.year()),
            month: zoned.month().unsigned_abs(),
            day: zoned.day().unsigned_abs(),
            days_from_monday: zoned.weekday().to_monday_zero_offset().unsigned_abs(),
            hour: zoned.hour().unsigned_abs(),
            minute: zoned.minute().unsigned_abs(),
            second: zoned.second().unsigned_abs(),
            nanosecond: zoned.subsec_nanosecond().unsigned_abs(),
            offset_seconds: zoned.offset().seconds(),
        }
    }
}

pub(super) fn render(
    pieces: &[PatternPiece],
    value: OffsetDateTime,
    zone: PatternZone,
    language: NamesLanguage,
) -> String {
    let fields = match zone {
        PatternZone::Local => CivilFields::local(value),
        PatternZone::Utc => CivilFields::utc(value),
    };
    let mut out = String::new();
    for piece in pieces {
        match piece {
            PatternPiece::Literal(text) => out.push_str(text),
            PatternPiece::Field(field) => out.push_str(&render_field(*field, &fields, language)),
        }
    }
    out
}

fn render_field(field: DateField, fields: &CivilFields, language: NamesLanguage) -> String {
    match field {
        DateField::Year => signed_padded(fields.year, MINIMAL_DIGITS),
        DateField::YearFourDigits => signed_padded(fields.year, FOUR_DIGITS),
        DateField::YearTwoDigits => {
            signed_padded(fields.year.rem_euclid(YEARS_PER_CENTURY), TWO_DIGITS)
        }
        DateField::MonthNumber(padding) => padded(fields.month, padding),
        DateField::MonthName(form, width) => {
            names::month_name(language, form, width, fields.month).to_owned()
        }
        DateField::Day(padding) => padded(fields.day, padding),
        DateField::WeekdayName(form, width) => {
            names::weekday_name(language, form, width, fields.days_from_monday).to_owned()
        }
        DateField::Hour24(padding) => padded(fields.hour, padding),
        DateField::Hour12(padding) => {
            let on_clock = fields.hour % HOURS_PER_HALF_DAY;
            let shown = if on_clock == 0 {
                HOURS_PER_HALF_DAY
            } else {
                on_clock
            };
            padded(shown, padding)
        }
        DateField::DayPeriod => {
            names::day_period(language, fields.hour >= HOURS_PER_HALF_DAY).to_owned()
        }
        DateField::Minute(padding) => padded(fields.minute, padding),
        DateField::Second(padding) => padded(fields.second, padding),
        DateField::Fraction(digits) => {
            let all = format!("{:0width$}", fields.nanosecond, width = NANOSECOND_DIGITS);
            all.chars().take(digits).collect()
        }
        DateField::OffsetHoursMinutes => offset_hours_minutes(fields.offset_seconds),
    }
}

fn padded(value: u8, padding: Padding) -> String {
    match padding {
        Padding::Minimal => value.to_string(),
        Padding::TwoDigits => format!("{value:0TWO_DIGITS$}"),
    }
}

fn signed_padded(value: i32, width: usize) -> String {
    let sign = if value < 0 { "-" } else { "" };
    format!("{sign}{:0width$}", value.unsigned_abs())
}

fn offset_hours_minutes(offset_seconds: i32) -> String {
    let sign = if offset_seconds < 0 { '-' } else { '+' };
    let magnitude = offset_seconds.abs();
    let hours = magnitude / SECONDS_PER_HOUR;
    let minutes = magnitude % SECONDS_PER_HOUR / SECONDS_PER_MINUTE;
    format!("{sign}{hours:0TWO_DIGITS$}{OFFSET_SEPARATOR}{minutes:0TWO_DIGITS$}")
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use time::{Date, Month, OffsetDateTime, UtcOffset};

    use crate::date_pattern::{DatePattern, NamesLanguage, PatternZone};

    fn at(year: i32, month: Month, day: u8, hms: (u8, u8, u8), nanos: u32) -> OffsetDateTime {
        Date::from_calendar_date(year, month, day)
            .unwrap()
            .with_hms_nano(hms.0, hms.1, hms.2, nanos)
            .unwrap()
            .assume_offset(UtcOffset::UTC)
    }

    fn utc_en(pattern: &str, value: OffsetDateTime) -> String {
        DatePattern::parse(pattern)
            .unwrap()
            .format(value, PatternZone::Utc, NamesLanguage::En)
    }

    fn new_year(year: i32) -> OffsetDateTime {
        at(year, Month::January, 1, (0, 0, 0), 0)
    }

    #[rstest]
    #[case::minimal_year("y", "2026")]
    #[case::two_digit_year("yy", "26")]
    #[case::four_digit_year("yyyy", "2026")]
    #[case::minimal_month("M", "3")]
    #[case::padded_month("MM", "03")]
    #[case::abbreviated_month("MMM", "Mar")]
    #[case::wide_month("MMMM", "March")]
    #[case::abbreviated_stand_alone_month("LLL", "Mar")]
    #[case::wide_stand_alone_month("LLLL", "March")]
    #[case::minimal_day("d", "7")]
    #[case::padded_day("dd", "07")]
    #[case::abbreviated_weekday("EEE", "Sat")]
    #[case::wide_weekday("EEEE", "Saturday")]
    #[case::abbreviated_stand_alone_weekday("ccc", "Sat")]
    #[case::wide_stand_alone_weekday("cccc", "Saturday")]
    #[case::minimal_hour("H", "4")]
    #[case::padded_hour("HH", "04")]
    #[case::minimal_twelve_hour("h", "4")]
    #[case::padded_twelve_hour("hh", "04")]
    #[case::day_period("a", "AM")]
    #[case::minimal_minute("m", "5")]
    #[case::padded_minute("mm", "05")]
    #[case::minimal_second("s", "9")]
    #[case::padded_second("ss", "09")]
    #[case::fraction_1("S", "1")]
    #[case::fraction_2("SS", "12")]
    #[case::fraction_3("SSS", "123")]
    #[case::fraction_4("SSSS", "1234")]
    #[case::fraction_5("SSSSS", "12345")]
    #[case::fraction_6("SSSSSS", "123456")]
    #[case::fraction_7("SSSSSSS", "1234567")]
    #[case::fraction_8("SSSSSSSS", "12345678")]
    #[case::fraction_9("SSSSSSSSS", "123456789")]
    #[case::offset("xxx", "+00:00")]
    fn spelling_renders_its_field_in_utc_english(#[case] pattern: &str, #[case] expected: &str) {
        let value = at(2026, Month::March, 7, (4, 5, 9), 123_456_789);
        assert_eq!(utc_en(pattern, value), expected);
    }

    #[test]
    fn two_digit_padding_leaves_two_digit_values_unchanged() {
        let value = at(2026, Month::December, 31, (23, 59, 58), 0);
        assert_eq!(
            utc_en("M/MM d/dd H/HH h/hh m/mm s/ss", value),
            "12/12 31/31 23/23 11/11 59/59 58/58"
        );
    }

    #[rstest]
    #[case::midnight(0, 0, "12:00 AM / 12")]
    #[case::last_minute_after_midnight(0, 59, "12:59 AM / 12")]
    #[case::one_am(1, 0, "1:00 AM / 01")]
    #[case::minute_before_noon(11, 59, "11:59 AM / 11")]
    #[case::noon(12, 0, "12:00 PM / 12")]
    #[case::last_minute_after_noon(12, 59, "12:59 PM / 12")]
    #[case::one_pm(13, 0, "1:00 PM / 01")]
    #[case::minute_before_midnight(23, 59, "11:59 PM / 11")]
    fn twelve_hour_clock_renders_hour(
        #[case] hour: u8,
        #[case] minute: u8,
        #[case] expected: &str,
    ) {
        let value = at(2026, Month::March, 7, (hour, minute, 0), 0);
        assert_eq!(utc_en("h:mm a / hh", value), expected);
    }

    #[rstest]
    #[case::leading_zero_at_century_start(2000, "00")]
    #[case::leading_zero(2009, "09")]
    #[case::two_digits(2010, "10")]
    #[case::previous_century(1999, "99")]
    #[case::wraps_century_below_zero(-1, "99")]
    fn two_digit_year_renders_last_two_digits(#[case] year: i32, #[case] expected: &str) {
        assert_eq!(utc_en("yy", new_year(year)), expected);
    }

    #[rstest]
    #[case::negative_short(-44, "-44 -0044")]
    #[case::negative_four_digits(-2026, "-2026 -2026")]
    #[case::zero(0, "0 0000")]
    #[case::single_digit(7, "7 0007")]
    #[case::largest_four_digits(9999, "9999 9999")]
    fn year_renders_sign_in_each_width(#[case] year: i32, #[case] expected: &str) {
        assert_eq!(utc_en("y yyyy", new_year(year)), expected);
    }

    #[rstest]
    #[case::one_digit_of_nines(999_999_999, "S", "9")]
    #[case::millis_of_nines(999_999_999, "SSS", "999")]
    #[case::millis_below_rounding(123_999_999, "SSS", "123")]
    #[case::centis_of_five_millis(5_000_000, "SS", "00")]
    #[case::millis_of_five_millis(5_000_000, "SSS", "005")]
    #[case::nanos_of_zero(0, "SSSSSSSSS", "000000000")]
    #[case::nanos_of_one(1, "SSSSSSSSS", "000000001")]
    #[case::eight_digits_of_one_nano(1, "SSSSSSSS", "00000000")]
    fn fraction_truncates_instead_of_rounding(
        #[case] nanos: u32,
        #[case] pattern: &str,
        #[case] expected: &str,
    ) {
        let value = at(2026, Month::March, 7, (4, 5, 9), nanos);
        assert_eq!(utc_en(pattern, value), expected);
    }

    #[rstest]
    #[case::positive_offset_previous_day(19_800, (1, 0, 0), "2026-03-07 19:30 +00:00")]
    #[case::negative_offset_next_day(-12_600, (22, 45, 0), "2026-03-09 02:15 +00:00")]
    #[case::zero_offset(0, (0, 0, 0), "2026-03-08 00:00 +00:00")]
    fn utc_zone_converts_from_input_offset(
        #[case] offset_seconds: i32,
        #[case] local_hms: (u8, u8, u8),
        #[case] expected: &str,
    ) {
        let value = Date::from_calendar_date(2026, Month::March, 8)
            .unwrap()
            .with_hms(local_hms.0, local_hms.1, local_hms.2)
            .unwrap()
            .assume_offset(UtcOffset::from_whole_seconds(offset_seconds).unwrap());
        assert_eq!(utc_en("yyyy-MM-dd HH:mm xxx", value), expected);
    }

    #[test]
    fn weekday_follows_utc_date_not_input_date() {
        let value = Date::from_calendar_date(2026, Month::March, 9)
            .unwrap()
            .with_hms(1, 0, 0)
            .unwrap()
            .assume_offset(UtcOffset::from_hms(3, 0, 0).unwrap());
        assert_eq!(utc_en("EEEE d", value), "Sunday 8");
    }
}
