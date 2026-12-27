use forge_types::{
    NamesLanguage, PatternZone, RecoverRwLock, datetime_to_text, shared_date_pattern,
};
use std::cell::Cell;
use std::sync::RwLock;

use time::{Date, OffsetDateTime, Time};

use crate::display_formats::{ClockStyle, DisplayFormatChoices, DisplayFormats};
use crate::locale::{CatalogLanguage, active_language, relative_within_week, tr_lookup};
use crate::region::Region;

const DATE_TIME_SEPARATOR: &str = ", ";
const MONTH_YEAR_PATTERN: &str = "LLLL yyyy";
const WEEKDAY_SHORT_PATTERN: &str = "ccc";
const DAY_PERIOD_PATTERN: &str = "a";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DateShape {
    Date,
    Time,
    TimeWithSeconds,
    TimeWithMillis,
    DateTime,
    MonthYear,
    WeekdayShort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateDisplay {
    formats: DisplayFormats,
    names: NamesLanguage,
    zone: PatternZone,
}

impl DateDisplay {
    pub fn new(formats: DisplayFormats, names: NamesLanguage, zone: PatternZone) -> Self {
        Self {
            formats,
            names,
            zone,
        }
    }

    pub fn format(&self, shape: DateShape, value: OffsetDateTime) -> String {
        match shape {
            DateShape::Date => self.render(self.formats.date_format.pattern(self.names), value),
            DateShape::Time | DateShape::TimeWithSeconds | DateShape::TimeWithMillis => {
                self.render(time_pattern(self.formats.clock, shape), value)
            }
            DateShape::DateTime => format!(
                "{}{DATE_TIME_SEPARATOR}{}",
                self.format(DateShape::Date, value),
                self.format(DateShape::Time, value)
            ),
            DateShape::MonthYear => self.render(MONTH_YEAR_PATTERN, value),
            DateShape::WeekdayShort => self.render(WEEKDAY_SHORT_PATTERN, value),
        }
    }

    pub fn relative(&self, value: Option<OffsetDateTime>, now: OffsetDateTime) -> String {
        let Some(value) = value else {
            return tr_lookup("fmt_relative_never", None);
        };
        relative_within_week(now - value).unwrap_or_else(|| self.format(DateShape::Date, value))
    }

    fn render(&self, pattern: &str, value: OffsetDateTime) -> String {
        match shared_date_pattern(pattern).as_ref() {
            Ok(parsed) => parsed.format(value, self.zone, self.names),
            Err(_) => datetime_to_text(&value),
        }
    }
}

fn time_pattern(clock: ClockStyle, shape: DateShape) -> &'static str {
    match (clock, shape) {
        (ClockStyle::TwentyFourHour, DateShape::TimeWithSeconds) => "HH:mm:ss",
        (ClockStyle::TwentyFourHour, DateShape::TimeWithMillis) => "HH:mm:ss.SSS",
        (ClockStyle::TwentyFourHour, _) => "HH:mm",
        (ClockStyle::TwelveHour, DateShape::TimeWithSeconds) => "h:mm:ss a",
        (ClockStyle::TwelveHour, DateShape::TimeWithMillis) => "h:mm:ss.SSS a",
        (ClockStyle::TwelveHour, _) => "h:mm a",
    }
}

static PROCESS_FORMATS: RwLock<Option<DisplayFormats>> = RwLock::new(None);

thread_local! {
    static THREAD_FORMATS: Cell<Option<DisplayFormats>> = const { Cell::new(None) };
}

pub fn install_process_display_formats(formats: DisplayFormats) {
    *PROCESS_FORMATS.write_recover() = Some(formats);
}

pub fn install_display_formats(formats: DisplayFormats) {
    THREAD_FORMATS.set(Some(formats));
}

pub fn active_display_formats() -> DisplayFormats {
    THREAD_FORMATS
        .get()
        .or_else(|| *PROCESS_FORMATS.read_recover())
        .unwrap_or_else(|| {
            DisplayFormatChoices::following(Region::for_language(CatalogLanguage::En)).resolve()
        })
}

pub fn ui_names_language() -> NamesLanguage {
    active_language().names_language()
}

pub(crate) fn date_display() -> DateDisplay {
    DateDisplay::new(
        active_display_formats(),
        ui_names_language(),
        PatternZone::Local,
    )
}

pub fn fmt_display(shape: DateShape, value: OffsetDateTime) -> String {
    date_display().format(shape, value)
}

pub(crate) fn fmt_calendar_date(shape: DateShape, date: Date) -> String {
    DateDisplay::new(
        active_display_formats(),
        ui_names_language(),
        PatternZone::Utc,
    )
    .format(shape, date.midnight().assume_utc())
}

pub fn fmt_display_relative(value: Option<OffsetDateTime>) -> String {
    date_display().relative(value, OffsetDateTime::now_utc())
}

pub(crate) fn fmt_day_period(time_of_day: Time) -> String {
    DateDisplay::new(
        active_display_formats(),
        ui_names_language(),
        PatternZone::Utc,
    )
    .render(
        DAY_PERIOD_PATTERN,
        OffsetDateTime::UNIX_EPOCH.replace_time(time_of_day),
    )
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use time::{Date, Duration, Month, Time, UtcOffset};

    use super::*;

    use crate::display_formats::{DateFormatChoice, FirstWeekday};

    use crate::locale::set_thread_language;

    use crate::test_support::install_catalog;

    fn utc(year: i32, month: Month, day: u8, hour: u8, minute: u8) -> OffsetDateTime {
        OffsetDateTime::new_utc(
            Date::from_calendar_date(year, month, day).unwrap(),
            Time::from_hms(hour, minute, 0).unwrap(),
        )
    }

    fn formats(date_format: DateFormatChoice, clock: ClockStyle) -> DisplayFormats {
        DisplayFormats {
            date_format,
            clock,
            first_day: FirstWeekday::Monday,
        }
    }

    fn in_utc(
        date_format: DateFormatChoice,
        clock: ClockStyle,
        names: NamesLanguage,
    ) -> DateDisplay {
        DateDisplay::new(formats(date_format, clock), names, PatternZone::Utc)
    }

    mod format {
        use super::*;

        #[rstest]
        #[case::day_month_year_dot(DateFormatChoice::DayMonthYearDot, "05.03.2026")]
        #[case::day_month_year_slash(DateFormatChoice::DayMonthYearSlash, "05/03/2026")]
        #[case::month_day_year_slash(DateFormatChoice::MonthDayYearSlash, "03/05/2026")]
        #[case::year_month_day(DateFormatChoice::YearMonthDay, "2026-03-05")]
        fn date_shape_pads_single_digit_day_month(
            #[case] date_format: DateFormatChoice,
            #[case] expected: &str,
        ) {
            let display = in_utc(date_format, ClockStyle::TwentyFourHour, NamesLanguage::En);

            assert_eq!(
                display.format(DateShape::Date, utc(2026, Month::March, 5, 12, 0)),
                expected
            );
        }

        #[rstest]
        #[case::named_month_en(
            DateFormatChoice::NamedMonth,
            DateShape::Date,
            NamesLanguage::En,
            "Mar 5, 2026"
        )]
        #[case::named_month_uk(
            DateFormatChoice::NamedMonth,
            DateShape::Date,
            NamesLanguage::Uk,
            "5 бер. 2026"
        )]
        #[case::month_year_en(
            DateFormatChoice::YearMonthDay,
            DateShape::MonthYear,
            NamesLanguage::En,
            "March 2026"
        )]
        #[case::month_year_uk(
            DateFormatChoice::YearMonthDay,
            DateShape::MonthYear,
            NamesLanguage::Uk,
            "березень 2026"
        )]
        fn date_text_follows_names_language(
            #[case] format: DateFormatChoice,
            #[case] shape: DateShape,
            #[case] names: NamesLanguage,
            #[case] expected: &str,
        ) {
            let display = in_utc(format, ClockStyle::TwentyFourHour, names);

            assert_eq!(
                display.format(shape, utc(2026, Month::March, 5, 12, 0)),
                expected
            );
        }

        #[rstest]
        #[case::midnight((0, 0), "00:00", "12:00 AM")]
        #[case::last_minute_after_midnight((0, 59), "00:59", "12:59 AM")]
        #[case::early_morning((1, 5), "01:05", "1:05 AM")]
        #[case::before_noon((11, 59), "11:59", "11:59 AM")]
        #[case::noon((12, 0), "12:00", "12:00 PM")]
        #[case::after_noon((12, 1), "12:01", "12:01 PM")]
        #[case::afternoon((13, 5), "13:05", "1:05 PM")]
        #[case::before_midnight((23, 59), "23:59", "11:59 PM")]
        fn time_shape_renders_both_clocks_around_midnight_noon(
            #[case] (hour, minute): (u8, u8),
            #[case] twenty_four: &str,
            #[case] twelve: &str,
        ) {
            let value = utc(2026, Month::March, 5, hour, minute);

            let rendered = [ClockStyle::TwentyFourHour, ClockStyle::TwelveHour].map(|clock| {
                in_utc(DateFormatChoice::YearMonthDay, clock, NamesLanguage::En)
                    .format(DateShape::Time, value)
            });

            assert_eq!(rendered, [twenty_four, twelve]);
        }

        #[test]
        fn twelve_hour_day_period_follows_names_language() {
            let morning = utc(2026, Month::March, 5, 0, 30);
            let evening = utc(2026, Month::March, 5, 12, 30);
            let display = in_utc(
                DateFormatChoice::YearMonthDay,
                ClockStyle::TwelveHour,
                NamesLanguage::Uk,
            );

            assert_eq!(
                [morning, evening].map(|value| display.format(DateShape::Time, value)),
                ["12:30 дп", "12:30 пп"]
            );
        }

        #[rstest]
        #[case::twenty_four_hour(ClockStyle::TwentyFourHour, "21:05:07", "21:05:07.042")]
        #[case::twelve_hour(ClockStyle::TwelveHour, "9:05:07 PM", "9:05:07.042 PM")]
        fn seconds_millis_shapes_extend_time(
            #[case] clock: ClockStyle,
            #[case] seconds: &str,
            #[case] millis: &str,
        ) {
            let value = utc(2026, Month::March, 5, 21, 5) + Duration::milliseconds(7_042);
            let display = in_utc(DateFormatChoice::YearMonthDay, clock, NamesLanguage::En);

            assert_eq!(
                [DateShape::TimeWithSeconds, DateShape::TimeWithMillis]
                    .map(|shape| display.format(shape, value)),
                [seconds, millis]
            );
        }

        #[test]
        fn date_time_joins_chosen_date_with_short_time() {
            let value = utc(2026, Month::October, 21, 23, 5);
            let display = in_utc(
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwelveHour,
                NamesLanguage::En,
            );

            assert_eq!(
                display.format(DateShape::DateTime, value),
                "21.10.2026, 11:05 PM"
            );
        }

        #[test]
        fn utc_zone_renders_instant_not_stored_offset_wall_clock() {
            let kyiv = UtcOffset::from_hms(3, 0, 0).unwrap();
            let after_kyiv_midnight = utc(2026, Month::March, 15, 23, 30).to_offset(kyiv);
            let display = in_utc(
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                NamesLanguage::En,
            );

            assert_eq!(
                display.format(DateShape::DateTime, after_kyiv_midnight),
                "15.03.2026, 23:30"
            );
        }

        #[test]
        fn local_zone_renders_instant_identically_whatever_offset() {
            let instant = utc(2026, Month::October, 21, 20, 5) + Duration::milliseconds(90);
            let display = DateDisplay::new(
                formats(
                    DateFormatChoice::DayMonthYearDot,
                    ClockStyle::TwentyFourHour,
                ),
                NamesLanguage::En,
                PatternZone::Local,
            );
            let rendered: Vec<String> = [(0, 0), (3, 0), (-5, 0), (5, 45), (14, 0)]
                .into_iter()
                .map(|(hours, minutes)| UtcOffset::from_hms(hours, minutes, 0).unwrap())
                .map(|offset| display.format(DateShape::TimeWithMillis, instant.to_offset(offset)))
                .collect();

            assert!(
                rendered.windows(2).all(|pair| pair[0] == pair[1]),
                "{rendered:?}"
            );
        }
    }

    mod relative {
        use super::*;

        #[test]
        fn reads_never_for_missing_instant() {
            install_catalog(CatalogLanguage::En);
            let display = in_utc(
                DateFormatChoice::YearMonthDay,
                ClockStyle::TwentyFourHour,
                NamesLanguage::En,
            );

            assert_eq!(
                display.relative(None, utc(2026, Month::March, 5, 12, 0)),
                "never"
            );
        }

        #[rstest]
        #[case::within_week(Duration::days(7) - Duration::seconds(1), "6d ago")]
        #[case::one_week(Duration::days(7), "08.03.2026")]
        #[case::forty_days(Duration::days(40), "03.02.2026")]
        fn switches_to_display_date_from_one_week_back(
            #[case] ago: Duration,
            #[case] expected: &str,
        ) {
            install_catalog(CatalogLanguage::En);
            let now = utc(2026, Month::March, 15, 12, 0);
            let display = in_utc(
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                NamesLanguage::En,
            );

            assert_eq!(display.relative(Some(now - ago), now), expected);
        }
    }

    mod fmt_display {
        use super::*;

        #[test]
        fn applies_installed_formats_live() {
            let value = utc(2026, Month::March, 15, 12, 0);
            let shape_of = |rendered: String| -> String {
                rendered
                    .chars()
                    .map(|c| if c.is_ascii_digit() { 'd' } else { c })
                    .collect()
            };

            install_display_formats(formats(
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
            ));
            let dotted = shape_of(fmt_display(DateShape::Date, value));
            install_display_formats(formats(
                DateFormatChoice::YearMonthDay,
                ClockStyle::TwentyFourHour,
            ));
            let iso = shape_of(fmt_display(DateShape::Date, value));

            assert_eq!(
                (dotted, iso),
                ("dd.dd.dddd".to_owned(), "dddd-dd-dd".to_owned())
            );
        }

        #[test]
        fn names_follow_ui_language() {
            let value = utc(2026, Month::March, 15, 12, 0);
            install_display_formats(formats(
                DateFormatChoice::NamedMonth,
                ClockStyle::TwentyFourHour,
            ));
            let mut rendered = Vec::new();
            for language in [CatalogLanguage::En, CatalogLanguage::Uk] {
                set_thread_language(language);
                rendered.push(fmt_display(DateShape::Date, value));
            }

            assert!(
                rendered[0].starts_with("Mar ") && rendered[1].contains(" бер. "),
                "{rendered:?}"
            );
        }
    }
}
