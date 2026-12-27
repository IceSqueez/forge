use crate::error::TypesError;

use super::names::{NameForm, NameWidth};

const QUOTE: char = '\'';
const MAX_FRACTION_DIGITS: usize = 9;
const FRACTION_LETTER: char = 'S';
const SUPPORTED_LETTERS: &str = "yMLdEcHhamsSx";

const DOT_NET_SPELLINGS: [(&str, &str); 3] = [("dddd", "EEEE"), ("ddd", "EEE"), ("tt", "a")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Padding {
    Minimal,
    TwoDigits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DateField {
    Year,
    YearFourDigits,
    YearTwoDigits,
    MonthNumber(Padding),
    MonthName(NameForm, NameWidth),
    Day(Padding),
    WeekdayName(NameForm, NameWidth),
    Hour24(Padding),
    Hour12(Padding),
    DayPeriod,
    Minute(Padding),
    Second(Padding),
    Fraction(usize),
    OffsetHoursMinutes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PatternPiece {
    Literal(String),
    Field(DateField),
}

pub(super) fn parse_pieces(pattern: &str) -> Result<Vec<PatternPiece>, TypesError> {
    if pattern.is_empty() {
        return Err(TypesError::EmptyDatePattern);
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut pieces = Vec::new();
    let mut literal = String::new();
    let mut index = 0;
    while let Some(&current) = chars.get(index) {
        if current == QUOTE {
            index = read_quoted(&chars, index, &mut literal)?;
        } else if current.is_ascii_alphabetic() {
            let run_end = chars[index..]
                .iter()
                .position(|&c| c != current)
                .map_or(chars.len(), |offset| index + offset);
            let field = field_for_run(current, run_end - index, index)?;
            if !literal.is_empty() {
                pieces.push(PatternPiece::Literal(std::mem::take(&mut literal)));
            }
            pieces.push(PatternPiece::Field(field));
            index = run_end;
        } else {
            literal.push(current);
            index += 1;
        }
    }
    if !literal.is_empty() {
        pieces.push(PatternPiece::Literal(literal));
    }
    Ok(pieces)
}

fn read_quoted(chars: &[char], open: usize, literal: &mut String) -> Result<usize, TypesError> {
    if chars.get(open + 1) == Some(&QUOTE) {
        literal.push(QUOTE);
        return Ok(open + 2);
    }
    let mut index = open + 1;
    loop {
        match chars.get(index) {
            None => return Err(TypesError::UnterminatedQuote { position: open }),
            Some(&QUOTE) if chars.get(index + 1) == Some(&QUOTE) => {
                literal.push(QUOTE);
                index += 2;
            }
            Some(&QUOTE) => return Ok(index + 1),
            Some(&other) => {
                literal.push(other);
                index += 1;
            }
        }
    }
}

fn field_for_run(letter: char, length: usize, position: usize) -> Result<DateField, TypesError> {
    let spelling: String = std::iter::repeat_n(letter, length).collect();
    if let Some(field) = field_for_spelling(&spelling) {
        return Ok(field);
    }
    if letter == FRACTION_LETTER && length <= MAX_FRACTION_DIGITS {
        return Ok(DateField::Fraction(length));
    }
    if let Some((_, replacement)) = DOT_NET_SPELLINGS
        .iter()
        .find(|(dot_net, _)| *dot_net == spelling)
    {
        return Err(TypesError::DotNetSpelling {
            spelling,
            replacement,
            position,
        });
    }
    if SUPPORTED_LETTERS.contains(letter) {
        Err(TypesError::UnsupportedLength {
            letter,
            spelling,
            position,
        })
    } else {
        Err(TypesError::UnsupportedLetter { letter, position })
    }
}

fn field_for_spelling(spelling: &str) -> Option<DateField> {
    use DateField::*;
    use NameForm::{Format, StandAlone};
    use NameWidth::{Abbreviated, Wide};
    Some(match spelling {
        "y" => Year,
        "yy" => YearTwoDigits,
        "yyyy" => YearFourDigits,
        "M" => MonthNumber(Padding::Minimal),
        "MM" => MonthNumber(Padding::TwoDigits),
        "MMM" => MonthName(Format, Abbreviated),
        "MMMM" => MonthName(Format, Wide),
        "LLL" => MonthName(StandAlone, Abbreviated),
        "LLLL" => MonthName(StandAlone, Wide),
        "d" => Day(Padding::Minimal),
        "dd" => Day(Padding::TwoDigits),
        "EEE" => WeekdayName(Format, Abbreviated),
        "EEEE" => WeekdayName(Format, Wide),
        "ccc" => WeekdayName(StandAlone, Abbreviated),
        "cccc" => WeekdayName(StandAlone, Wide),
        "H" => Hour24(Padding::Minimal),
        "HH" => Hour24(Padding::TwoDigits),
        "h" => Hour12(Padding::Minimal),
        "hh" => Hour12(Padding::TwoDigits),
        "a" => DayPeriod,
        "m" => Minute(Padding::Minimal),
        "mm" => Minute(Padding::TwoDigits),
        "s" => Second(Padding::Minimal),
        "ss" => Second(Padding::TwoDigits),
        "xxx" => OffsetHoursMinutes,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use time::{Date, Month, UtcOffset};

    use super::TypesError::{self, *};
    use crate::date_pattern::{DatePattern, NamesLanguage, PatternZone};

    fn render_utc(pattern: &str) -> String {
        let value = Date::from_calendar_date(2026, Month::March, 7)
            .unwrap()
            .with_hms(4, 5, 9)
            .unwrap()
            .assume_offset(UtcOffset::UTC);
        DatePattern::parse(pattern)
            .unwrap()
            .format(value, PatternZone::Utc, NamesLanguage::En)
    }

    fn letter(letter: char, position: usize) -> TypesError {
        UnsupportedLetter { letter, position }
    }

    fn length(letter: char, spelling: &str, position: usize) -> TypesError {
        UnsupportedLength {
            letter,
            spelling: spelling.to_owned(),
            position,
        }
    }

    fn dot_net(spelling: &str, replacement: &'static str, position: usize) -> TypesError {
        DotNetSpelling {
            spelling: spelling.to_owned(),
            replacement,
            position,
        }
    }

    #[rstest]
    #[case::escaped_quote("''", "'")]
    #[case::quoted_with_escaped_quote("'o''clock'", "o'clock")]
    #[case::field_then_quoted("h 'o''clock'", "4 o'clock")]
    #[case::escaped_quote_between_fields("HH''mm", "04'05")]
    #[case::quoted_then_field("'it''s' HH", "it's 04")]
    #[case::quoted_field_letters("'yyyy MM'", "yyyy MM")]
    #[case::adjacent_fields("HHmm", "0405")]
    #[case::bare_punctuation("HH:mm:ss", "04:05:09")]
    #[case::bare_cyrillic("привіт HH", "привіт 04")]
    #[case::bare_punctuation_and_space("dd.MM.yyyy, HH:mm", "07.03.2026, 04:05")]
    #[case::two_escaped_quotes("'' ''", "' '")]
    fn literal_renders_verbatim(#[case] pattern: &str, #[case] expected: &str) {
        assert_eq!(render_utc(pattern), expected);
    }

    #[rstest]
    #[case::empty_pattern("", EmptyDatePattern)]
    #[case::unsupported_letter_alone("Q", letter('Q', 0))]
    #[case::unsupported_letter_after_fields("yyyy-MM-dd Q", letter('Q', 11))]
    #[case::unsupported_letter_after_cyrillic("привіт Q", letter('Q', 7))]
    #[case::unsupported_era_letter("HH:mm G", letter('G', 6))]
    #[case::unsupported_dot_net_time_letter("t", letter('t', 0))]
    #[case::three_letter_year("yyy", length('y', "yyy", 0))]
    #[case::five_letter_year("yyyyy", length('y', "yyyyy", 0))]
    #[case::five_letter_month("MMMMM", length('M', "MMMMM", 0))]
    #[case::one_letter_stand_alone_month("L", length('L', "L", 0))]
    #[case::two_letter_stand_alone_month("LL", length('L', "LL", 0))]
    #[case::one_letter_weekday("E", length('E', "E", 0))]
    #[case::five_letter_weekday("EEEEE", length('E', "EEEEE", 0))]
    #[case::one_letter_stand_alone_weekday("c", length('c', "c", 0))]
    #[case::two_letter_day_period("aa", length('a', "aa", 0))]
    #[case::one_letter_offset("x", length('x', "x", 0))]
    #[case::two_letter_offset("xx", length('x', "xx", 0))]
    #[case::three_letter_hour("HHH", length('H', "HHH", 0))]
    #[case::ten_digit_fraction("SSSSSSSSSS", length('S', "SSSSSSSSSS", 0))]
    #[case::ten_digit_fraction_after_seconds("ss.SSSSSSSSSS", length('S', "SSSSSSSSSS", 3))]
    #[case::five_letter_day("ddddd", length('d', "ddddd", 0))]
    #[case::dot_net_wide_weekday("dddd", dot_net("dddd", "EEEE", 0))]
    #[case::dot_net_abbreviated_weekday("ddd", dot_net("ddd", "EEE", 0))]
    #[case::dot_net_day_period("HH:mm tt", dot_net("tt", "a", 6))]
    #[case::unterminated_lone_quote("'", UnterminatedQuote { position: 0 })]
    #[case::unterminated_after_field("HH 'abc", UnterminatedQuote { position: 3 })]
    #[case::unterminated_ending_in_escaped_quote("'abc''", UnterminatedQuote { position: 0 })]
    #[case::unterminated_after_cyrillic("привіт 'x", UnterminatedQuote { position: 7 })]
    fn parse_rejects_with_variant_at_char_position(
        #[case] pattern: &str,
        #[case] expected: TypesError,
    ) {
        assert_eq!(DatePattern::parse(pattern), Err(expected));
    }
}
