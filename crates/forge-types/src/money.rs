use crate::error::TypesError;
use std::fmt;

use serde::{Deserialize, Serialize};

pub const MICROS_PER_MAJOR_UNIT: u64 = 1_000_000;

const MICRO_DIGITS: u32 = 6;
const SHOWN_FRACTION_DIGITS: usize = 2;
const CURRENCY_CODE_LEN: usize = 3;
const DECIMAL_SEPARATOR: char = '.';
const DECIMAL_BASE: u64 = 10;
const CURRENCY_SYMBOLS: [(&str, &str); 5] = [
    ("EUR", "\u{20ac}"),
    ("GBP", "\u{a3}"),
    ("JPY", "\u{a5}"),
    ("UAH", "\u{20b4}"),
    ("USD", "$"),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct CurrencyCode(String);

impl CurrencyCode {
    pub fn parse(raw: &str) -> Result<Self, TypesError> {
        let trimmed = raw.trim();
        if trimmed.len() == CURRENCY_CODE_LEN && trimmed.chars().all(|c| c.is_ascii_alphabetic()) {
            Ok(Self(trimmed.to_ascii_uppercase()))
        } else {
            Err(TypesError::InvalidCurrency(raw.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CurrencyCode {
    type Error = TypesError;

    fn try_from(raw: String) -> Result<Self, Self::Error> {
        Self::parse(&raw)
    }
}

impl From<CurrencyCode> for String {
    fn from(code: CurrencyCode) -> Self {
        code.0
    }
}

impl fmt::Display for CurrencyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MoneyAmount {
    micros: u64,
    currency: CurrencyCode,
}

impl MoneyAmount {
    pub const fn from_micros(micros: u64, currency: CurrencyCode) -> Self {
        Self { micros, currency }
    }

    pub fn from_minor_units(
        minor_units: u64,
        exponent: u32,
        currency: CurrencyCode,
    ) -> Result<Self, TypesError> {
        let scale = MICRO_DIGITS
            .checked_sub(exponent)
            .ok_or(TypesError::UnsupportedExponent(exponent))?;
        let micros = minor_units
            .checked_mul(DECIMAL_BASE.pow(scale))
            .ok_or(TypesError::MoneyOverflow)?;
        Ok(Self { micros, currency })
    }

    pub fn parse_decimal(text: &str, currency: CurrencyCode) -> Result<Self, TypesError> {
        let trimmed = text.trim();
        let (whole, fraction) = trimmed
            .split_once(DECIMAL_SEPARATOR)
            .map_or((trimmed, None), |(whole, fraction)| (whole, Some(fraction)));
        let all_digits = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
        if !all_digits(whole) || fraction.is_some_and(|part| !all_digits(part)) {
            return Err(TypesError::InvalidAmount(text.to_owned()));
        }
        let fraction = fraction.unwrap_or_default();
        if fraction.len() > MICRO_DIGITS as usize {
            return Err(TypesError::TooPrecise(text.to_owned()));
        }
        let whole_units: u64 = whole.parse().map_err(|_| TypesError::MoneyOverflow)?;
        let padded = format!("{fraction:0<width$}", width = MICRO_DIGITS as usize);
        let fraction_micros: u64 = padded
            .parse()
            .map_err(|_| TypesError::InvalidAmount(text.to_owned()))?;
        let micros = whole_units
            .checked_mul(MICROS_PER_MAJOR_UNIT)
            .and_then(|scaled| scaled.checked_add(fraction_micros))
            .ok_or(TypesError::MoneyOverflow)?;
        Ok(Self { micros, currency })
    }

    pub const fn micros(&self) -> u64 {
        self.micros
    }

    pub fn currency(&self) -> &CurrencyCode {
        &self.currency
    }

    pub fn major_units(&self) -> f64 {
        self.micros as f64 / MICROS_PER_MAJOR_UNIT as f64
    }

    pub fn formatted(&self) -> String {
        format_money(self.micros, self.currency.as_str())
    }
}

fn format_money(micros: u64, currency: &str) -> String {
    let code = currency.trim().to_ascii_uppercase();
    let units = major_units_text(micros);
    match currency_symbol(&code) {
        Some(symbol) => format!("{symbol}{units}"),
        None if code.is_empty() => units,
        None => format!("{units} {code}"),
    }
}

fn currency_symbol(code: &str) -> Option<&'static str> {
    CURRENCY_SYMBOLS
        .iter()
        .find(|(known, _)| *known == code)
        .map(|(_, symbol)| *symbol)
}

fn major_units_text(micros: u64) -> String {
    let whole = micros / MICROS_PER_MAJOR_UNIT;
    let fraction = micros % MICROS_PER_MAJOR_UNIT;
    if fraction == 0 {
        return whole.to_string();
    }
    let digits = format!("{fraction:0>width$}", width = MICRO_DIGITS as usize);
    let significant = digits.trim_end_matches('0');
    format!("{whole}.{significant:0<SHOWN_FRACTION_DIGITS$}")
}

impl fmt::Display for MoneyAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.formatted())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn uah() -> CurrencyCode {
        CurrencyCode::parse("UAH").unwrap()
    }

    fn micros_of(text: &str) -> Result<u64, TypesError> {
        MoneyAmount::parse_decimal(text, uah()).map(|amount| amount.micros())
    }

    mod currency_code {
        use super::*;

        #[rstest]
        #[case::uppercase("UAH", "UAH")]
        #[case::lowercase("uah", "UAH")]
        #[case::mixed_case("eUr", "EUR")]
        #[case::padded(" usd ", "USD")]
        fn parse_canonicalizes_three_ascii_letters(#[case] raw: &str, #[case] canonical: &str) {
            assert_eq!(
                CurrencyCode::parse(raw).map(|code| code.as_str().to_owned()),
                Ok(canonical.to_owned())
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::two_letters("UA")]
        #[case::four_letters("UAHH")]
        #[case::trailing_digit("UAH1")]
        #[case::leading_digits("12A")]
        #[case::inner_space("U A")]
        #[case::non_ascii_latin("ÄBC")]
        #[case::cyrillic("грн")]
        fn parse_rejects_anything_but_three_ascii_letters_echoing_input(#[case] raw: &str) {
            assert_eq!(
                CurrencyCode::parse(raw),
                Err(TypesError::InvalidCurrency(raw.to_owned()))
            );
        }

        #[test]
        fn deserialize_canonicalizes_like_parse() {
            assert_eq!(
                serde_json::from_str::<CurrencyCode>("\"uah\"")
                    .map(|code| code.to_string())
                    .ok(),
                Some("UAH".to_owned())
            );
        }

        #[test]
        fn deserialize_rejects_like_parse() {
            assert!(serde_json::from_str::<CurrencyCode>("\"UAH1\"").is_err());
        }
    }

    mod parse_decimal {
        use super::*;

        #[rstest]
        #[case::whole("100", 100_000_000)]
        #[case::one_fraction_digit("100.5", 100_500_000)]
        #[case::smallest("0.000001", 1)]
        #[case::zero("0", 0)]
        #[case::leading_zeros("007.25", 7_250_000)]
        #[case::padded(" 12 ", 12_000_000)]
        #[case::largest("18446744073709.551615", u64::MAX)]
        #[case::six_fraction_digits("1.123456", 1_123_456)]
        fn converts_amount_to_micros(#[case] text: &str, #[case] micros: u64) {
            assert_eq!(micros_of(text), Ok(micros));
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank(" ")]
        #[case::no_integral_part(".5")]
        #[case::no_fraction_after_dot("5.")]
        #[case::negative("-1")]
        #[case::explicit_plus("+1")]
        #[case::comma_separator("1,5")]
        #[case::two_dots("1.2.3")]
        #[case::digit_grouping("1 000")]
        #[case::letters("abc")]
        #[case::exponent("1e3")]
        #[case::arabic_indic_digits("١٢")]
        fn rejects_malformed_number_echoing_input(#[case] text: &str) {
            assert_eq!(
                micros_of(text),
                Err(TypesError::InvalidAmount(text.to_owned()))
            );
        }

        #[test]
        fn rejects_seven_fraction_digits_as_too_precise() {
            assert_eq!(
                micros_of("1.1234567"),
                Err(TypesError::TooPrecise("1.1234567".to_owned()))
            );
        }

        #[rstest]
        #[case::one_micro_past_largest("18446744073709.551616")]
        #[case::whole_past_largest("18446744073710")]
        #[case::far_past_largest("99999999999999999999999")]
        fn reports_overflow_past_largest_representable_amount(#[case] text: &str) {
            assert_eq!(micros_of(text), Err(TypesError::MoneyOverflow));
        }
    }

    mod from_minor_units {
        use super::*;

        #[rstest]
        #[case::exponent_zero(100, 0, 100_000_000)]
        #[case::exponent_two(1250, 2, 12_500_000)]
        #[case::exponent_six(5, 6, 5)]
        fn scales_by_currency_exponent(
            #[case] minor: u64,
            #[case] exponent: u32,
            #[case] micros: u64,
        ) {
            assert_eq!(
                MoneyAmount::from_minor_units(minor, exponent, uah()).map(|amount| amount.micros()),
                Ok(micros)
            );
        }

        #[test]
        fn rejects_exponent_finer_than_micros() {
            assert_eq!(
                MoneyAmount::from_minor_units(1, 7, uah()),
                Err(TypesError::UnsupportedExponent(7))
            );
        }

        #[test]
        fn reports_overflow_when_scaling_exceeds_u64() {
            assert_eq!(
                MoneyAmount::from_minor_units(u64::MAX, 2, uah()),
                Err(TypesError::MoneyOverflow)
            );
        }
    }

    mod format_money {
        use super::*;

        #[rstest]
        #[case::hundred(100_000_000, "100")]
        #[case::zero(0, "0")]
        fn drops_integral_fraction(#[case] micros: u64, #[case] shown: &str) {
            assert_eq!(format_money(micros, ""), shown);
        }

        #[rstest]
        #[case::one_significant_digit(12_500_000, "12.50")]
        #[case::leading_zero_fraction(12_050_000, "12.05")]
        #[case::three_digits(125_000, "0.125")]
        #[case::smallest(1, "0.000001")]
        #[case::six_digits(1_123_456, "1.123456")]
        fn shows_at_least_two_fraction_digits(#[case] micros: u64, #[case] shown: &str) {
            assert_eq!(format_money(micros, ""), shown);
        }

        #[rstest]
        #[case::dollar(10_000_000, "USD", "$10")]
        #[case::hryvnia(100_000_000, "UAH", "\u{20b4}100")]
        #[case::euro(5_000_000, "EUR", "\u{20ac}5")]
        #[case::pound(5_000_000, "GBP", "\u{a3}5")]
        #[case::yen(1_000_000_000, "JPY", "\u{a5}1000")]
        #[case::code_without_symbol(1_250_000, "KWD", "1.25 KWD")]
        #[case::code_without_symbol_whole(10_000_000, "CAD", "10 CAD")]
        #[case::padded_lowercase_code(10_000_000, " usd ", "$10")]
        #[case::no_currency(10_000_000, "", "10")]
        fn shows_currency_amount_came_in(
            #[case] micros: u64,
            #[case] currency: &str,
            #[case] shown: &str,
        ) {
            assert_eq!(format_money(micros, currency), shown);
        }
    }

    #[test]
    fn formatted_shows_amount_in_own_currency() {
        assert_eq!(
            MoneyAmount::from_micros(12_500_000, uah()).formatted(),
            "\u{20b4}12.50"
        );
    }

    #[test]
    fn major_units_divides_micros_into_whole_currency_units() {
        assert_eq!(
            MoneyAmount::from_micros(12_500_000, uah()).major_units(),
            12.5
        );
    }
}
