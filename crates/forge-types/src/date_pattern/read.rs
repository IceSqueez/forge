use crate::error::TypesError;
use jiff::civil;
use jiff::tz::TimeZone;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

use super::names::{self, NameForm, NameWidth, NamesLanguage};
use super::render::PatternZone;
use super::syntax::{DateField, Padding, PatternPiece};
use super::units::{
    DAYS_IN_WEEK, FOUR_DIGITS, HOURS_PER_HALF_DAY, MONTHS_IN_YEAR, NANOSECOND_DIGITS,
    OFFSET_SEPARATOR, SECONDS_PER_HOUR, SECONDS_PER_MINUTE, TWO_DIGITS,
};

const DECIMAL_BASE: u32 = 10;
const CENTURY_OF_TWO_DIGIT_YEARS: i32 = 2000;
const ONE_DIGIT: usize = 1;
const MAX_YEAR_DIGITS: usize = 6;
const UTC_DESIGNATORS: [char; 2] = ['Z', 'z'];
const NAME_FORMS: [NameForm; 2] = [NameForm::Format, NameForm::StandAlone];
const NAME_WIDTHS: [NameWidth; 2] = [NameWidth::Wide, NameWidth::Abbreviated];

#[derive(Default)]
struct ReadFields {
    year: Option<i32>,
    month: Option<u8>,
    day: Option<u8>,
    days_from_monday: Option<u8>,
    hour24: Option<u8>,
    hour12: Option<u8>,
    after_noon: Option<bool>,
    minute: u8,
    second: u8,
    nanosecond: u32,
    offset: Option<UtcOffset>,
}

struct Cursor<'a> {
    text: &'a str,
    byte: usize,
}

impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.byte..]
    }

    fn position(&self) -> usize {
        self.text[..self.byte].chars().count()
    }

    fn mismatch(&self, expected: impl Into<String>) -> TypesError {
        TypesError::DateTextMismatch {
            expected: expected.into(),
            position: self.position(),
        }
    }

    fn digits(&mut self, min: usize, max: usize, expected: &str) -> Result<u32, TypesError> {
        let run: String = self
            .rest()
            .chars()
            .take(max)
            .take_while(char::is_ascii_digit)
            .collect();
        if run.len() < min {
            return Err(self.mismatch(expected));
        }
        let value = run.parse::<u32>().map_err(|_| self.mismatch(expected))?;
        self.byte += run.len();
        Ok(value)
    }

    fn padded(&mut self, padding: Padding, expected: &str) -> Result<u8, TypesError> {
        let min = match padding {
            Padding::Minimal => ONE_DIGIT,
            Padding::TwoDigits => TWO_DIGITS,
        };
        let value = self.digits(min, TWO_DIGITS, expected)?;
        u8::try_from(value).map_err(|_| TypesError::DateOutOfRange)
    }

    fn longest_name<T: Copy>(
        &mut self,
        candidates: &[(T, &str)],
        expected: &str,
    ) -> Result<T, TypesError> {
        let best = candidates
            .iter()
            .filter(|(_, name)| !name.is_empty())
            .filter_map(|(value, name)| {
                prefix_len_ignoring_case(self.rest(), name).map(|len| (*value, len))
            })
            .max_by_key(|(_, len)| *len);
        match best {
            Some((value, len)) => {
                self.byte += len;
                Ok(value)
            }
            None => Err(self.mismatch(expected)),
        }
    }

    fn literal(&mut self, literal: &str) -> Result<(), TypesError> {
        match prefix_len_ignoring_case(self.rest(), literal) {
            Some(len) => {
                self.byte += len;
                Ok(())
            }
            None => Err(self.mismatch(format!("'{literal}'"))),
        }
    }

    fn offset(&mut self) -> Result<UtcOffset, TypesError> {
        const EXPECTED: &str = "a UTC offset such as +02:00";
        let Some(sign) = self.rest().chars().next() else {
            return Err(self.mismatch(EXPECTED));
        };
        if UTC_DESIGNATORS.contains(&sign) {
            self.byte += sign.len_utf8();
            return Ok(UtcOffset::UTC);
        }
        let negative = match sign {
            '+' => false,
            '-' => true,
            _ => return Err(self.mismatch(EXPECTED)),
        };
        self.byte += sign.len_utf8();
        let hours = self.digits(TWO_DIGITS, TWO_DIGITS, EXPECTED)?;
        if !self.rest().starts_with(OFFSET_SEPARATOR) {
            return Err(self.mismatch(EXPECTED));
        }
        self.byte += OFFSET_SEPARATOR.len_utf8();
        let minutes = self.digits(TWO_DIGITS, TWO_DIGITS, EXPECTED)?;
        let magnitude = i32::try_from(hours)
            .ok()
            .zip(i32::try_from(minutes).ok())
            .map(|(h, m)| h * SECONDS_PER_HOUR + m * SECONDS_PER_MINUTE)
            .ok_or(TypesError::DateOutOfRange)?;
        let seconds = if negative { -magnitude } else { magnitude };
        UtcOffset::from_whole_seconds(seconds).map_err(|_| TypesError::DateOutOfRange)
    }
}

fn prefix_len_ignoring_case(text: &str, prefix: &str) -> Option<usize> {
    let mut text_chars = text.char_indices();
    let mut consumed = 0;
    for expected in prefix.chars() {
        let (index, actual) = text_chars.next()?;
        if !expected.to_lowercase().eq(actual.to_lowercase()) {
            return None;
        }
        consumed = index + actual.len_utf8();
    }
    Some(consumed)
}

fn accepted_languages(language: NamesLanguage) -> Vec<NamesLanguage> {
    if language == NamesLanguage::En {
        vec![NamesLanguage::En]
    } else {
        vec![language, NamesLanguage::En]
    }
}

fn month_candidates(language: NamesLanguage) -> Vec<(u8, &'static str)> {
    let mut out = Vec::new();
    for language in accepted_languages(language) {
        for form in NAME_FORMS {
            for width in NAME_WIDTHS {
                for month in 1..=MONTHS_IN_YEAR {
                    out.push((month, names::month_name(language, form, width, month)));
                }
            }
        }
    }
    out
}

fn weekday_candidates(language: NamesLanguage) -> Vec<(u8, &'static str)> {
    let mut out = Vec::new();
    for language in accepted_languages(language) {
        for form in NAME_FORMS {
            for width in NAME_WIDTHS {
                for day in 0..DAYS_IN_WEEK {
                    out.push((day, names::weekday_name(language, form, width, day)));
                }
            }
        }
    }
    out
}

fn day_period_candidates(language: NamesLanguage) -> Vec<(bool, &'static str)> {
    accepted_languages(language)
        .into_iter()
        .flat_map(|language| {
            [false, true].map(|after_noon| (after_noon, names::day_period(language, after_noon)))
        })
        .collect()
}

pub(super) fn read(
    pieces: &[PatternPiece],
    text: &str,
    zone: PatternZone,
    language: NamesLanguage,
) -> Result<OffsetDateTime, TypesError> {
    let mut cursor = Cursor { text, byte: 0 };
    let mut fields = ReadFields::default();
    for piece in pieces {
        match piece {
            PatternPiece::Literal(literal) => cursor.literal(literal)?,
            PatternPiece::Field(field) => read_field(*field, &mut cursor, &mut fields, language)?,
        }
    }
    if !cursor.rest().is_empty() {
        return Err(TypesError::TrailingText {
            position: cursor.position(),
        });
    }
    assemble(&fields, zone)
}

fn read_field(
    field: DateField,
    cursor: &mut Cursor<'_>,
    fields: &mut ReadFields,
    language: NamesLanguage,
) -> Result<(), TypesError> {
    const YEAR: &str = "a year";
    const MONTH: &str = "a month";
    const DAY: &str = "a day";
    const HOUR: &str = "an hour";
    const MINUTE: &str = "minutes";
    const SECOND: &str = "seconds";
    match field {
        DateField::Year => {
            fields.year = Some(year(cursor.digits(ONE_DIGIT, MAX_YEAR_DIGITS, YEAR)?)?)
        }
        DateField::YearFourDigits => {
            fields.year = Some(year(cursor.digits(FOUR_DIGITS, FOUR_DIGITS, YEAR)?)?);
        }
        DateField::YearTwoDigits => {
            let short = year(cursor.digits(TWO_DIGITS, TWO_DIGITS, YEAR)?)?;
            fields.year = Some(CENTURY_OF_TWO_DIGIT_YEARS + short);
        }
        DateField::MonthNumber(padding) => fields.month = Some(cursor.padded(padding, MONTH)?),
        DateField::MonthName(..) => {
            fields.month = Some(cursor.longest_name(&month_candidates(language), "a month name")?);
        }
        DateField::Day(padding) => fields.day = Some(cursor.padded(padding, DAY)?),
        DateField::WeekdayName(..) => {
            fields.days_from_monday =
                Some(cursor.longest_name(&weekday_candidates(language), "a weekday name")?);
        }
        DateField::Hour24(padding) => fields.hour24 = Some(cursor.padded(padding, HOUR)?),
        DateField::Hour12(padding) => fields.hour12 = Some(cursor.padded(padding, HOUR)?),
        DateField::DayPeriod => {
            fields.after_noon =
                Some(cursor.longest_name(&day_period_candidates(language), "a day period")?);
        }
        DateField::Minute(padding) => fields.minute = cursor.padded(padding, MINUTE)?,
        DateField::Second(padding) => fields.second = cursor.padded(padding, SECOND)?,
        DateField::Fraction(digits) => {
            let value = cursor.digits(digits, digits, "fractional seconds")?;
            let scale = u32::try_from(NANOSECOND_DIGITS.saturating_sub(digits))
                .map(|exponent| DECIMAL_BASE.pow(exponent))
                .map_err(|_| TypesError::DateOutOfRange)?;
            fields.nanosecond = value * scale;
        }
        DateField::OffsetHoursMinutes => fields.offset = Some(cursor.offset()?),
    }
    Ok(())
}

fn year(digits: u32) -> Result<i32, TypesError> {
    i32::try_from(digits).map_err(|_| TypesError::DateOutOfRange)
}

fn hour_of_day(fields: &ReadFields) -> Result<u8, TypesError> {
    if let Some(hour) = fields.hour24 {
        return Ok(hour);
    }
    let Some(on_clock) = fields.hour12 else {
        return Ok(0);
    };
    let after_noon = fields.after_noon.ok_or(TypesError::HourWithoutPeriod)?;
    if on_clock == 0 || on_clock > HOURS_PER_HALF_DAY {
        return Err(TypesError::DateOutOfRange);
    }
    let morning_hour = on_clock % HOURS_PER_HALF_DAY;
    Ok(if after_noon {
        morning_hour + HOURS_PER_HALF_DAY
    } else {
        morning_hour
    })
}

fn assemble(fields: &ReadFields, zone: PatternZone) -> Result<OffsetDateTime, TypesError> {
    let (Some(year), Some(month), Some(day)) = (fields.year, fields.month, fields.day) else {
        return Err(TypesError::MissingDate);
    };
    let hour = hour_of_day(fields)?;
    let month_of_year = Month::try_from(month).map_err(|_| TypesError::DateOutOfRange)?;
    let date = Date::from_calendar_date(year, month_of_year, day)
        .map_err(|_| TypesError::DateOutOfRange)?;
    if fields
        .days_from_monday
        .is_some_and(|named| named != date.weekday().number_days_from_monday())
    {
        return Err(TypesError::WeekdayMismatch);
    }
    let time = Time::from_hms_nano(hour, fields.minute, fields.second, fields.nanosecond)
        .map_err(|_| TypesError::DateOutOfRange)?;
    let civil_time = PrimitiveDateTime::new(date, time);
    match (fields.offset, zone) {
        (Some(offset), _) => Ok(civil_time.assume_offset(offset)),
        (None, PatternZone::Utc) => Ok(civil_time.assume_utc()),
        (None, PatternZone::Local) => in_system_zone(civil_time),
    }
}

fn in_system_zone(civil_time: PrimitiveDateTime) -> Result<OffsetDateTime, TypesError> {
    let narrow = |value: u8| i8::try_from(value).map_err(|_| TypesError::DateOutOfRange);
    let year = i16::try_from(civil_time.year()).map_err(|_| TypesError::DateOutOfRange)?;
    let nanosecond =
        i32::try_from(civil_time.nanosecond()).map_err(|_| TypesError::DateOutOfRange)?;
    let zoned = civil::DateTime::new(
        year,
        narrow(u8::from(civil_time.month()))?,
        narrow(civil_time.day())?,
        narrow(civil_time.hour())?,
        narrow(civil_time.minute())?,
        narrow(civil_time.second())?,
        nanosecond,
    )
    .and_then(|civil| civil.to_zoned_datetime(TimeZone::system()))
    .map_err(|_| TypesError::DateOutOfRange)?;
    let offset = UtcOffset::from_whole_seconds(zoned.offset().seconds())
        .map_err(|_| TypesError::DateOutOfRange)?;
    OffsetDateTime::from_unix_timestamp_nanos(zoned.timestamp().as_nanosecond())
        .map(|instant| instant.to_offset(offset))
        .map_err(|_| TypesError::DateOutOfRange)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use time::{Date, Month, OffsetDateTime, UtcOffset};

    use crate::date_pattern::{DatePattern, NamesLanguage, PatternZone, TypesError};

    fn at(year: i32, month: Month, day: u8, hms: (u8, u8, u8), nanos: u32) -> OffsetDateTime {
        Date::from_calendar_date(year, month, day)
            .unwrap()
            .with_hms_nano(hms.0, hms.1, hms.2, nanos)
            .unwrap()
            .assume_offset(UtcOffset::UTC)
    }

    fn day(year: i32, month: Month, day_of_month: u8) -> OffsetDateTime {
        at(year, month, day_of_month, (0, 0, 0), 0)
    }

    fn read_in(
        pattern: &str,
        text: &str,
        language: NamesLanguage,
    ) -> Result<OffsetDateTime, TypesError> {
        DatePattern::parse(pattern)
            .unwrap()
            .parse_text(text, PatternZone::Utc, language)
    }

    fn read(pattern: &str, text: &str) -> Result<OffsetDateTime, TypesError> {
        read_in(pattern, text, NamesLanguage::En)
    }

    fn mismatch_position(result: Result<OffsetDateTime, TypesError>) -> Option<usize> {
        match result {
            Err(TypesError::DateTextMismatch { position, .. }) => Some(position),
            _ => None,
        }
    }

    fn read_with_offset(text: &str) -> (OffsetDateTime, i32) {
        let parsed = read("yyyy-MM-dd'T'HH:mmxxx", text).unwrap();
        (parsed, parsed.offset().whole_seconds())
    }

    mod numeric_field {
        use super::*;

        #[rstest]
        #[case::padded("yyyy-MM-dd HH:mm:ss", "2026-03-07 04:05:09", at(2026, Month::March, 7, (4, 5, 9), 0))]
        #[case::minimal("y-M-d H:m:s", "2026-3-7 4:5:9", at(2026, Month::March, 7, (4, 5, 9), 0))]
        #[case::minimal_with_two_digits(
            "y-M-d H:m:s",
            "2026-12-31 23:59:58",
            at(2026, Month::December, 31, (23, 59, 58), 0)
        )]
        #[case::minimal_single_digit_year("y.M.d", "7.1.2", day(7, Month::January, 2))]
        #[case::minimal_four_digit_year("y.M.d", "9999.1.2", day(9999, Month::January, 2))]
        #[case::day_first("dd.MM.yyyy", "07.03.2026", day(2026, Month::March, 7))]
        fn reads_spelling(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] expected: OffsetDateTime,
        ) {
            assert_eq!(read(pattern, text), Ok(expected));
        }

        #[rstest]
        #[case::month("yyyy-MM-dd", "2026-3-07", 5)]
        #[case::day("yyyy-MM-dd", "2026-03-7", 8)]
        #[case::hour("yyyy-MM-dd HH", "2026-03-07 4", 11)]
        #[case::short_year("yyyy", "202", 0)]
        fn padded_field_rejects_single_digit(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] position: usize,
        ) {
            assert_eq!(mismatch_position(read(pattern, text)), Some(position));
        }

        #[rstest]
        #[case::zero("00", 2000)]
        #[case::current("26", 2026)]
        #[case::last("99", 2099)]
        fn two_digit_year_lands_in_two_thousands(#[case] text: &str, #[case] year: i32) {
            assert_eq!(
                read("dd.MM.yy", &format!("01.01.{text}")),
                Ok(day(year, Month::January, 1))
            );
        }
    }

    mod fraction {
        use super::*;

        #[rstest]
        #[case::one_digit("S", "1", 100_000_000)]
        #[case::millis("SSS", "123", 123_000_000)]
        #[case::millis_with_leading_zeros("SSS", "005", 5_000_000)]
        #[case::micros("SSSSSS", "123456", 123_456_000)]
        #[case::smallest_nanos("SSSSSSSSS", "000000001", 1)]
        #[case::largest_nanos("SSSSSSSSS", "999999999", 999_999_999)]
        fn reads_digit_count_as_leading_nanosecond_digits(
            #[case] fraction: &str,
            #[case] text: &str,
            #[case] nanos: u32,
        ) {
            let pattern = format!("yyyy-MM-dd HH:mm:ss.{fraction}");
            assert_eq!(
                read(&pattern, &format!("2026-03-07 04:05:09.{text}")),
                Ok(at(2026, Month::March, 7, (4, 5, 9), nanos))
            );
        }

        #[test]
        fn fewer_digits_than_letters_is_mismatch() {
            assert_eq!(
                mismatch_position(read("yyyy-MM-dd.SSS", "2026-03-07.12")),
                Some(11)
            );
        }
    }

    mod offset {
        use super::*;

        #[rstest]
        #[case::positive("2026-03-07T12:00+02:00", (10, 0), 7_200)]
        #[case::negative_half_hour("2026-03-07T12:00-03:30", (15, 30), -12_600)]
        #[case::zero("2026-03-07T12:00+00:00", (12, 0), 0)]
        fn reads_signed_hours_minutes(
            #[case] text: &str,
            #[case] utc_hm: (u8, u8),
            #[case] offset_seconds: i32,
        ) {
            assert_eq!(
                read_with_offset(text),
                (
                    at(2026, Month::March, 7, (utc_hm.0, utc_hm.1, 0), 0),
                    offset_seconds
                )
            );
        }

        #[rstest]
        #[case::uppercase("2026-03-07T12:00Z")]
        #[case::lowercase("2026-03-07T12:00z")]
        fn reads_utc_designator(#[case] text: &str) {
            assert_eq!(
                read_with_offset(text),
                (at(2026, Month::March, 7, (12, 0, 0), 0), 0)
            );
        }

        #[rstest]
        #[case::unsigned("2026-03-07 02:00", 11)]
        #[case::without_colon("2026-03-07 +0200", 14)]
        #[case::single_digit_hour("2026-03-07 +2:00", 12)]
        #[case::missing("2026-03-07 ", 11)]
        fn without_sign_or_colon_is_mismatch(#[case] text: &str, #[case] position: usize) {
            assert_eq!(
                mismatch_position(read("yyyy-MM-dd xxx", text)),
                Some(position)
            );
        }

        #[rstest]
        fn in_text_wins_over_requested_zone(
            #[values(PatternZone::Utc, PatternZone::Local)] zone: PatternZone,
        ) {
            let parsed = DatePattern::parse("yyyy-MM-dd HH:mm xxx")
                .unwrap()
                .parse_text("2026-03-07 12:00 +05:30", zone, NamesLanguage::En)
                .unwrap();
            assert_eq!(
                (parsed, parsed.offset().whole_seconds()),
                (at(2026, Month::March, 7, (6, 30, 0), 0), 19_800)
            );
        }

        #[test]
        fn absent_from_text_reads_as_utc_in_utc_zone() {
            let parsed = read("yyyy-MM-dd HH:mm", "2026-03-07 12:00").unwrap();
            assert_eq!(parsed.offset(), UtcOffset::UTC);
        }
    }

    mod names {
        use super::*;

        #[rstest]
        fn month_reads_back_in_every_spelling(
            #[values(NamesLanguage::En, NamesLanguage::Uk)] language: NamesLanguage,
            #[values("MMM", "MMMM", "LLL", "LLLL")] spelling: &str,
        ) {
            let pattern = DatePattern::parse(&format!("d {spelling} yyyy")).unwrap();
            for month in 1..=12u8 {
                let value = day(2026, Month::try_from(month).unwrap(), 1);
                let text = pattern.format(value, PatternZone::Utc, language);
                assert_eq!(
                    pattern.parse_text(&text, PatternZone::Utc, language),
                    Ok(value),
                    "{text:?}"
                );
            }
        }

        #[rstest]
        fn weekday_is_consumed_in_every_spelling(
            #[values(NamesLanguage::En, NamesLanguage::Uk)] language: NamesLanguage,
            #[values("EEE", "EEEE", "ccc", "cccc")] spelling: &str,
        ) {
            let pattern = DatePattern::parse(&format!("{spelling}, dd.MM.yyyy")).unwrap();
            for day_of_month in 2..=8u8 {
                let value = day(2026, Month::March, day_of_month);
                let text = pattern.format(value, PatternZone::Utc, language);
                assert_eq!(
                    pattern.parse_text(&text, PatternZone::Utc, language),
                    Ok(value),
                    "{text:?}"
                );
            }
        }

        #[rstest]
        #[case::english_monday("Mon, 03.03.2026", NamesLanguage::En)]
        #[case::english_wednesday("Wed, 03.03.2026", NamesLanguage::En)]
        #[case::ukrainian_monday("пн, 03.03.2026", NamesLanguage::Uk)]
        fn weekday_contradicting_date_is_refused(
            #[case] text: &str,
            #[case] language: NamesLanguage,
        ) {
            assert_eq!(
                read_in("EEE, dd.MM.yyyy", text, language),
                Err(TypesError::WeekdayMismatch)
            );
        }

        #[test]
        fn weekday_is_compared_only_after_date_is_known_to_exist() {
            assert_eq!(
                read("EEE, dd.MM.yyyy", "Mon, 31.02.2026"),
                Err(TypesError::DateOutOfRange)
            );
        }

        #[rstest]
        #[case::genitive("15 жовтня 2026")]
        #[case::nominative("15 жовтень 2026")]
        #[case::abbreviated("15 жовт. 2026")]
        #[case::english_wide("15 October 2026")]
        #[case::english_abbreviated("15 Oct 2026")]
        fn ukrainian_month_field_accepts_any_ukrainian_or_english_spelling(#[case] text: &str) {
            assert_eq!(
                read_in("d MMMM yyyy", text, NamesLanguage::Uk),
                Ok(day(2026, Month::October, 15))
            );
        }

        #[test]
        fn english_month_field_rejects_ukrainian_names() {
            assert_eq!(
                mismatch_position(read_in("d MMMM yyyy", "15 жовтня 2026", NamesLanguage::En)),
                Some(3)
            );
        }

        #[rstest]
        #[case::wide_english_under_abbreviated_letter(
            "d MMM yyyy",
            "1 March 2026",
            NamesLanguage::En,
            day(2026, Month::March, 1)
        )]
        #[case::ukrainian_genitive(
            "d MMMM yyyy",
            "1 листопада 2026",
            NamesLanguage::Uk,
            day(2026, Month::November, 1)
        )]
        #[case::ukrainian_nominative_prefix_of_genitive(
            "d MMMM yyyy",
            "1 листопад 2026",
            NamesLanguage::Uk,
            day(2026, Month::November, 1)
        )]
        #[case::ukrainian_june(
            "d MMMM yyyy",
            "1 червня 2026",
            NamesLanguage::Uk,
            day(2026, Month::June, 1)
        )]
        #[case::wide_ukrainian_weekday_under_abbreviated_letter(
            "EEE dd.MM.yyyy",
            "середа 04.03.2026",
            NamesLanguage::Uk,
            day(2026, Month::March, 4)
        )]
        #[case::ukrainian_weekday_with_apostrophe(
            "EEEE dd.MM.yyyy",
            "пʼятниця 06.03.2026",
            NamesLanguage::Uk,
            day(2026, Month::March, 6)
        )]
        fn take_longest_matching_candidate(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] language: NamesLanguage,
            #[case] expected: OffsetDateTime,
        ) {
            assert_eq!(read_in(pattern, text, language), Ok(expected));
        }

        #[rstest]
        #[case::english_month(
            "d MMMM yyyy",
            "15 OCTOBER 2026",
            NamesLanguage::En,
            day(2026, Month::October, 15)
        )]
        #[case::ukrainian_month(
            "d MMMM yyyy",
            "15 ЖОВТНЯ 2026",
            NamesLanguage::Uk,
            day(2026, Month::October, 15)
        )]
        #[case::day_period(
            "yyyy-MM-dd h:mm a",
            "2026-03-07 3:00 pm",
            NamesLanguage::En,
            at(2026, Month::March, 7, (15, 0, 0), 0)
        )]
        fn match_case_insensitively(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] language: NamesLanguage,
            #[case] expected: OffsetDateTime,
        ) {
            assert_eq!(read_in(pattern, text, language), Ok(expected));
        }
    }

    mod literal {
        use super::*;

        #[rstest]
        #[case::latin(
            "yyyy-MM-dd'T'HH:mm",
            "2026-03-07t04:05",
            NamesLanguage::En,
            at(2026, Month::March, 7, (4, 5, 0), 0)
        )]
        #[case::cyrillic(
            "yyyy-MM-dd 'о' HH",
            "2026-03-07 О 04",
            NamesLanguage::Uk,
            at(2026, Month::March, 7, (4, 0, 0), 0)
        )]
        fn matches_case_insensitively(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] language: NamesLanguage,
            #[case] expected: OffsetDateTime,
        ) {
            assert_eq!(read_in(pattern, text, language), Ok(expected));
        }
    }

    mod twelve_hour_clock {
        use super::*;

        #[rstest]
        #[case::twelve_am_is_midnight("12:30 AM", NamesLanguage::En, 0)]
        #[case::one_am("1:30 AM", NamesLanguage::En, 1)]
        #[case::eleven_am("11:30 AM", NamesLanguage::En, 11)]
        #[case::twelve_pm_is_noon("12:30 PM", NamesLanguage::En, 12)]
        #[case::one_pm("1:30 PM", NamesLanguage::En, 13)]
        #[case::eleven_pm("11:30 PM", NamesLanguage::En, 23)]
        #[case::ukrainian_twelve_am_is_midnight("12:30 дп", NamesLanguage::Uk, 0)]
        #[case::ukrainian_twelve_pm_is_noon("12:30 пп", NamesLanguage::Uk, 12)]
        #[case::english_period_on_ukrainian_stack("11:30 PM", NamesLanguage::Uk, 23)]
        fn maps_hour_with_day_period_to_clock_hour(
            #[case] text: &str,
            #[case] language: NamesLanguage,
            #[case] hour: u8,
        ) {
            assert_eq!(
                read_in("yyyy-MM-dd h:mm a", &format!("2026-03-07 {text}"), language),
                Ok(at(2026, Month::March, 7, (hour, 30, 0), 0))
            );
        }

        #[rstest]
        #[case::zero("2026-03-07 0:30 AM")]
        #[case::thirteen("2026-03-07 13:30 PM")]
        fn hour_outside_one_to_twelve_is_out_of_range(#[case] text: &str) {
            assert_eq!(
                read("yyyy-MM-dd h:mm a", text),
                Err(TypesError::DateOutOfRange)
            );
        }

        #[test]
        fn hour_without_day_period_is_rejected() {
            assert_eq!(
                read("yyyy-MM-dd h:mm", "2026-03-07 3:00"),
                Err(TypesError::HourWithoutPeriod)
            );
        }
    }

    mod missing_fields {
        use super::*;

        #[test]
        fn time_defaults_to_midnight() {
            assert_eq!(
                read("dd.MM.yyyy HH", "07.03.2026 05"),
                Ok(at(2026, Month::March, 7, (5, 0, 0), 0))
            );
        }

        #[rstest]
        #[case::time_only("HH:mm", "12:30")]
        #[case::no_day("yyyy-MM", "2026-03")]
        #[case::no_year("MM-dd", "03-07")]
        #[case::no_month("yyyy dd", "2026 07")]
        fn date_without_year_month_or_day_is_missing_date(
            #[case] pattern: &str,
            #[case] text: &str,
        ) {
            assert_eq!(read(pattern, text), Err(TypesError::MissingDate));
        }
    }

    mod range {
        use super::*;

        #[rstest]
        #[case::february_thirty_first("dd.MM.yyyy", "31.02.2026")]
        #[case::february_twenty_ninth_in_common_year("dd.MM.yyyy", "29.02.2026")]
        #[case::day_zero("dd.MM.yyyy", "00.03.2026")]
        #[case::month_thirteen("dd.MM.yyyy", "07.13.2026")]
        #[case::month_zero("dd.MM.yyyy", "07.00.2026")]
        #[case::hour_twenty_four("dd.MM.yyyy HH:mm", "07.03.2026 24:00")]
        #[case::minute_sixty("dd.MM.yyyy HH:mm", "07.03.2026 12:60")]
        #[case::second_sixty("dd.MM.yyyy HH:mm:ss", "07.03.2026 12:00:60")]
        #[case::offset_twenty_six_hours("dd.MM.yyyy xxx", "07.03.2026 +26:00")]
        #[case::six_digit_year("d.M.y", "1.1.123456")]
        fn impossible_value_is_out_of_range(#[case] pattern: &str, #[case] text: &str) {
            assert_eq!(read(pattern, text), Err(TypesError::DateOutOfRange));
        }

        #[rstest]
        #[case::february_in_common_year("28.02.2026", day(2026, Month::February, 28))]
        #[case::february_in_leap_year("29.02.2028", day(2028, Month::February, 29))]
        #[case::december("31.12.2026", day(2026, Month::December, 31))]
        fn last_valid_day_of_month_is_accepted(
            #[case] text: &str,
            #[case] expected: OffsetDateTime,
        ) {
            assert_eq!(read("dd.MM.yyyy", text), Ok(expected));
        }
    }

    mod errors {
        use super::*;

        #[rstest]
        #[case::word("yyyy-MM-dd", "2026-03-07 extra", NamesLanguage::En, 10)]
        #[case::offset_designator("yyyy-MM-dd", "2026-03-07Z", NamesLanguage::En, 10)]
        #[case::after_cyrillic("d MMMM yyyy", "15 жовтня 2026р", NamesLanguage::Uk, 14)]
        fn leftover_text_is_trailing_text_at_its_char_position(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] language: NamesLanguage,
            #[case] position: usize,
        ) {
            assert_eq!(
                read_in(pattern, text, language),
                Err(TypesError::TrailingText { position })
            );
        }

        #[test]
        fn mismatch_names_expected_literal_at_char_position() {
            assert_eq!(
                read("yyyy-MM-dd", "2026/03/07"),
                Err(TypesError::DateTextMismatch {
                    expected: "'-'".to_owned(),
                    position: 4,
                })
            );
        }

        #[test]
        fn mismatch_position_counts_chars_after_cyrillic_text() {
            assert_eq!(
                mismatch_position(read_in("d MMMM yyyy", "15 жовтня x026", NamesLanguage::Uk)),
                Some(10)
            );
        }

        #[rstest]
        #[case::unknown_month_name("d MMMM yyyy", "1 Smarch 2026", 2)]
        #[case::unknown_weekday_name("EEEE dd.MM.yyyy", "Funday 07.03.2026", 0)]
        #[case::unknown_day_period("yyyy-MM-dd h a", "2026-03-07 3 noon", 13)]
        #[case::empty_text("yyyy-MM-dd", "", 0)]
        fn unreadable_text_is_mismatch(
            #[case] pattern: &str,
            #[case] text: &str,
            #[case] position: usize,
        ) {
            assert_eq!(mismatch_position(read(pattern, text)), Some(position));
        }
    }

    #[rstest]
    fn format_then_parse_text_round_trips_full_utc_instant(
        #[values(NamesLanguage::En, NamesLanguage::Uk)] language: NamesLanguage,
        #[values(
            at(2026, Month::October, 20, (14, 35, 59), 999_999_999),
            at(2000, Month::January, 1, (0, 0, 0), 0),
            at(2028, Month::February, 29, (12, 0, 0), 1)
        )]
        value: OffsetDateTime,
    ) {
        let pattern = DatePattern::parse("EEEE, d MMMM yyyy h:mm:ss.SSSSSSSSS a xxx").unwrap();
        let text = pattern.format(value, PatternZone::Utc, language);
        assert_eq!(
            pattern.parse_text(&text, PatternZone::Utc, language),
            Ok(value)
        );
    }
}
