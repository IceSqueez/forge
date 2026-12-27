use unic_langid::LanguageIdentifier;

use crate::display_formats::{ClockStyle, DateFormatChoice, FirstWeekday};
use crate::locale::CatalogLanguage;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Region {
    Ukraine,
    UnitedStates,
    UnitedKingdom,
    Canada,
    Poland,
    Germany,
    France,
    Spain,
    Italy,
    Czechia,
    Kazakhstan,
    Australia,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionDefaults {
    pub date_format: DateFormatChoice,
    pub clock: ClockStyle,
    pub first_day: FirstWeekday,
}

struct RegionEntry {
    code: &'static str,
    name_key: &'static str,
    defaults: RegionDefaults,
}

const fn entry(
    code: &'static str,
    name_key: &'static str,
    date_format: DateFormatChoice,
    clock: ClockStyle,
    first_day: FirstWeekday,
) -> RegionEntry {
    RegionEntry {
        code,
        name_key,
        defaults: RegionDefaults {
            date_format,
            clock,
            first_day,
        },
    }
}

const REGION_COUNT: usize = 12;
const LOCALE_ENCODING_MARK: char = '.';
const LOCALE_MODIFIER_MARK: char = '@';
const POSIX_SUBTAG_SEPARATOR: char = '_';
const BCP47_SUBTAG_SEPARATOR: &str = "-";

impl Region {
    pub const ALL: [Region; REGION_COUNT] = [
        Self::Ukraine,
        Self::UnitedStates,
        Self::UnitedKingdom,
        Self::Canada,
        Self::Poland,
        Self::Germany,
        Self::France,
        Self::Spain,
        Self::Italy,
        Self::Czechia,
        Self::Kazakhstan,
        Self::Australia,
    ];

    const fn entry(self) -> RegionEntry {
        match self {
            Self::Ukraine => entry(
                "UA",
                "region_name_ua",
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::UnitedStates => entry(
                "US",
                "region_name_us",
                DateFormatChoice::MonthDayYearSlash,
                ClockStyle::TwelveHour,
                FirstWeekday::Sunday,
            ),
            Self::UnitedKingdom => entry(
                "GB",
                "region_name_gb",
                DateFormatChoice::DayMonthYearSlash,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Canada => entry(
                "CA",
                "region_name_ca",
                DateFormatChoice::YearMonthDay,
                ClockStyle::TwelveHour,
                FirstWeekday::Sunday,
            ),
            Self::Poland => entry(
                "PL",
                "region_name_pl",
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Germany => entry(
                "DE",
                "region_name_de",
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::France => entry(
                "FR",
                "region_name_fr",
                DateFormatChoice::DayMonthYearSlash,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Spain => entry(
                "ES",
                "region_name_es",
                DateFormatChoice::DayMonthYearSlash,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Italy => entry(
                "IT",
                "region_name_it",
                DateFormatChoice::DayMonthYearSlash,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Czechia => entry(
                "CZ",
                "region_name_cz",
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Kazakhstan => entry(
                "KZ",
                "region_name_kz",
                DateFormatChoice::DayMonthYearDot,
                ClockStyle::TwentyFourHour,
                FirstWeekday::Monday,
            ),
            Self::Australia => entry(
                "AU",
                "region_name_au",
                DateFormatChoice::DayMonthYearSlash,
                ClockStyle::TwelveHour,
                FirstWeekday::Monday,
            ),
        }
    }

    pub fn code(self) -> &'static str {
        self.entry().code
    }

    pub fn name_key(self) -> &'static str {
        self.entry().name_key
    }

    pub fn defaults(self) -> RegionDefaults {
        self.entry().defaults
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|region| region.code().eq_ignore_ascii_case(code))
    }

    pub fn for_language(language: CatalogLanguage) -> Self {
        match language {
            CatalogLanguage::En => Self::UnitedStates,
            CatalogLanguage::Uk => Self::Ukraine,
        }
    }

    pub fn from_locale_tag(tag: &str) -> Option<Self> {
        let bcp47: String = tag
            .split([LOCALE_ENCODING_MARK, LOCALE_MODIFIER_MARK])
            .next()
            .unwrap_or_default()
            .replace(POSIX_SUBTAG_SEPARATOR, BCP47_SUBTAG_SEPARATOR);
        let identifier: LanguageIdentifier = bcp47.parse().ok()?;
        Self::from_code(identifier.region?.as_str())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use ClockStyle::{TwelveHour, TwentyFourHour};
    use DateFormatChoice::{DayMonthYearDot, DayMonthYearSlash, MonthDayYearSlash, YearMonthDay};
    use FirstWeekday::{Monday, Sunday};

    mod preset {
        use super::*;

        #[rstest]
        #[case::ukraine("UA", DayMonthYearDot, TwentyFourHour, Monday)]
        #[case::united_states("US", MonthDayYearSlash, TwelveHour, Sunday)]
        #[case::united_kingdom("GB", DayMonthYearSlash, TwentyFourHour, Monday)]
        #[case::canada("CA", YearMonthDay, TwelveHour, Sunday)]
        #[case::poland("PL", DayMonthYearDot, TwentyFourHour, Monday)]
        #[case::germany("DE", DayMonthYearDot, TwentyFourHour, Monday)]
        #[case::france("FR", DayMonthYearSlash, TwentyFourHour, Monday)]
        #[case::spain("ES", DayMonthYearSlash, TwentyFourHour, Monday)]
        #[case::italy("IT", DayMonthYearSlash, TwentyFourHour, Monday)]
        #[case::czechia("CZ", DayMonthYearDot, TwentyFourHour, Monday)]
        #[case::kazakhstan("KZ", DayMonthYearDot, TwentyFourHour, Monday)]
        #[case::australia("AU", DayMonthYearSlash, TwelveHour, Monday)]
        fn resolves_code_to_its_formats(
            #[case] code: &str,
            #[case] date_format: DateFormatChoice,
            #[case] clock: ClockStyle,
            #[case] first_day: FirstWeekday,
        ) {
            assert_eq!(
                Region::from_code(code).map(Region::defaults),
                Some(RegionDefaults {
                    date_format,
                    clock,
                    first_day,
                })
            );
        }
    }

    mod from_code {
        use super::*;

        #[rstest]
        #[case::lower("ua", Region::Ukraine)]
        #[case::mixed("Gb", Region::UnitedKingdom)]
        fn accepts_any_ascii_case(#[case] code: &str, #[case] expected: Region) {
            assert_eq!(Region::from_code(code), Some(expected));
        }

        #[rstest]
        #[case::empty("")]
        #[case::unknown("XX")]
        #[case::three_letters("UKR")]
        #[case::leading_space(" UA")]
        #[case::trailing_space("UA ")]
        #[case::one_letter("U")]
        fn rejects_non_codes(#[case] code: &str) {
            assert_eq!(Region::from_code(code), None);
        }
    }

    mod from_locale_tag {
        use super::*;

        #[rstest]
        #[case::posix_with_codeset("uk_UA.UTF-8", Region::Ukraine)]
        #[case::bcp47("en-US", Region::UnitedStates)]
        #[case::posix_bare("en_GB", Region::UnitedKingdom)]
        #[case::posix_with_modifier("de_DE@euro", Region::Germany)]
        #[case::posix_with_codeset_modifier("fr_CA.UTF-8@latin", Region::Canada)]
        #[case::bcp47_with_script("sr-Latn-CZ", Region::Czechia)]
        fn reads_region_of_tag(#[case] tag: &str, #[case] expected: Region) {
            assert_eq!(Region::from_locale_tag(tag), Some(expected));
        }

        #[rstest]
        #[case::unlisted_region("en_NZ.UTF-8")]
        #[case::numeric_area("es-419")]
        #[case::language_only("uk")]
        #[case::c_locale("C")]
        #[case::posix_locale("POSIX")]
        #[case::empty("")]
        #[case::free_text("not a locale")]
        fn returns_none_without_preset_region(#[case] tag: &str) {
            assert_eq!(Region::from_locale_tag(tag), None);
        }
    }

    mod name_keys {
        use super::*;
        use crate::display_formats::FormatOption;
        use crate::locale::resolve_in_language;

        #[rstest]
        #[case::en(CatalogLanguage::En)]
        #[case::uk(CatalogLanguage::Uk)]
        fn every_region_clock_weekday_name_resolves(#[case] language: CatalogLanguage) {
            let keys = Region::ALL
                .map(Region::name_key)
                .into_iter()
                .chain(ClockStyle::ALL.iter().map(|clock| clock.label_key()))
                .chain(FirstWeekday::ALL.iter().map(|day| day.label_key()));
            for key in keys {
                assert_ne!(resolve_in_language(language, &[], key), key, "{key}");
            }
        }
    }
}
