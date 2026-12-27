pub fn is_variable_reference(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

pub fn strip_var_decoration(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('%')
        .and_then(|inner| inner.strip_suffix('%'))
        .unwrap_or(trimmed)
        .trim()
        .to_owned()
}

pub fn normalize_var_name(raw: &str) -> Option<String> {
    let name = strip_var_decoration(raw);
    is_variable_reference(&name).then_some(name)
}

pub fn variable_references(template: &str) -> impl Iterator<Item = &str> {
    TemplatePieces::new(template).filter_map(|piece| match piece {
        TemplatePiece::Reference { name, .. } => Some(name),
        TemplatePiece::Literal(_) => None,
    })
}

#[derive(Debug)]
pub enum TemplatePiece<'a> {
    Literal(&'a str),
    Reference {
        name: &'a str,
        format: Option<&'a str>,
        raw: &'a str,
    },
}

fn split_reference(body: &str) -> Option<(&str, Option<&str>)> {
    if is_variable_reference(body) {
        return Some((body, None));
    }
    let (name, format) = body.split_once(FORMAT_SEPARATOR)?;
    is_variable_reference(name).then_some((name, Some(format)))
}

const FORMAT_SEPARATOR: char = ':';

#[derive(Debug)]
pub struct TemplatePieces<'a> {
    rest: &'a str,
}

impl<'a> TemplatePieces<'a> {
    pub fn new(template: &'a str) -> Self {
        Self { rest: template }
    }
}

impl<'a> Iterator for TemplatePieces<'a> {
    type Item = TemplatePiece<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let rest = self.rest;
        if rest.is_empty() {
            return None;
        }
        let open = rest.find('%').unwrap_or(rest.len());
        if open > 0 {
            self.rest = &rest[open..];
            return Some(TemplatePiece::Literal(&rest[..open]));
        }
        let after = &rest[1..];
        let Some(close) = after.find('%') else {
            self.rest = "";
            return Some(TemplatePiece::Literal(rest));
        };
        if let Some((name, format)) = split_reference(&after[..close]) {
            self.rest = &after[close + 1..];
            return Some(TemplatePiece::Reference {
                name,
                format,
                raw: &rest[..close + 2],
            });
        }
        self.rest = after;
        Some(TemplatePiece::Literal(&rest[..1]))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::percent_sign_after_token("%user% gets 50% off", vec!["user"])]
    #[case::percent_sign_before_token("50%%user%", vec!["user"])]
    #[case::space_padded_name("% user %", vec![])]
    #[case::trailing_space_in_name("%user %", vec![])]
    #[case::space_after_percent_sign("Discount 50% for %user%!", vec!["user"])]
    #[case::adjacent_tokens("%a%%b%", vec!["a", "b"])]
    #[case::unterminated_tail("%user% then %dangling", vec!["user"])]
    #[case::percent_sign_then_text_then_token("50% the prize %user%", vec!["user"])]
    #[case::cjk_name("%名前%", vec!["名前"])]
    #[case::trailing_percent("100%", vec![])]
    #[case::double_percent("%%", vec![])]
    #[case::empty("", vec![])]
    #[case::formatted_token("%t:HH:mm% for %user%", vec!["t", "user"])]
    #[case::formatted_dotted_token("%a.b:yyyy%", vec!["a.b"])]
    fn variable_references_yields_names_of_valid_tokens_in_order(
        #[case] template: &str,
        #[case] expected: Vec<&str>,
    ) {
        assert_eq!(variable_references(template).collect::<Vec<_>>(), expected);
    }

    mod template_pieces {
        use super::*;

        type Reference<'a> = (&'a str, Option<&'a str>, &'a str);

        fn references(template: &str) -> Vec<Reference<'_>> {
            TemplatePieces::new(template)
                .filter_map(|piece| match piece {
                    TemplatePiece::Reference { name, format, raw } => Some((name, format, raw)),
                    TemplatePiece::Literal(_) => None,
                })
                .collect()
        }

        #[rstest]
        #[case::colon_inside_format("%t:HH:mm%", vec![("t", Some("HH:mm"), "%t:HH:mm%")])]
        #[case::dotted_name("%a.b:yyyy%", vec![("a.b", Some("yyyy"), "%a.b:yyyy%")])]
        #[case::empty_format("%a:%", vec![("a", Some(""), "%a:%")])]
        #[case::closes_at_next_percent("%a:b%user%", vec![("a", Some("b"), "%a:b%")])]
        #[case::unformatted("%user%", vec![("user", None, "%user%")])]
        #[case::formatted_then_unformatted(
            "at %t:H% by %user%",
            vec![("t", Some("H"), "%t:H%"), ("user", None, "%user%")]
        )]
        fn split_formatted_token_at_its_first_colon(
            #[case] template: &str,
            #[case] expected: Vec<Reference<'_>>,
        ) {
            assert_eq!(references(template), expected);
        }

        #[rstest]
        #[case::empty_name("%:x%")]
        #[case::space_in_name("%a b:x%")]
        #[case::leading_space("% a:x%")]
        #[case::symbol_in_name("%a$b:x%")]
        #[case::colon_only("%:%")]
        fn keep_colon_body_literal_when_name_part_is_invalid(#[case] template: &str) {
            assert_eq!(references(template), vec![]);
        }

        #[rstest]
        #[case::formatted_token("%t:HH:mm% done")]
        #[case::token_after_formatted_token("%a:b%user%")]
        #[case::invalid_name_then_token("%a b:x%user%")]
        #[case::mixed_literals("%:x% 50% %a:%")]
        #[case::unterminated_tail("tail %open:HH")]
        fn reassemble_into_original_template(#[case] template: &str) {
            let rebuilt: String = TemplatePieces::new(template)
                .map(|piece| match piece {
                    TemplatePiece::Literal(text) => text,
                    TemplatePiece::Reference { raw, .. } => raw,
                })
                .collect();
            assert_eq!(rebuilt, template);
        }
    }

    mod is_variable_reference {
        use super::*;

        #[rstest]
        #[case::letters("user")]
        #[case::dot("user.name")]
        #[case::dash("a-b")]
        #[case::underscore("a_b")]
        #[case::leading_digit("1st")]
        #[case::cjk("名前")]
        #[case::cyrillic("користувач")]
        fn accepts_name(#[case] name: &str) {
            assert!(is_variable_reference(name));
        }

        #[rstest]
        #[case::empty("")]
        #[case::inner_space("a b")]
        #[case::leading_space(" user")]
        #[case::dollar("a$b")]
        #[case::bang("a!")]
        #[case::slash("a/b")]
        fn rejects_name(#[case] name: &str) {
            assert!(!is_variable_reference(name));
        }
    }

    #[rstest]
    #[case::bare("index", "index")]
    #[case::padded(" index ", "index")]
    #[case::percent_pair("%index%", "index")]
    #[case::padded_inside_percent_pair("% index %", "index")]
    #[case::double_percent_pair("%%x%%", "%x%")]
    #[case::empty("", "")]
    #[case::blank("   ", "")]
    #[case::lone_percent("%", "%")]
    #[case::empty_percent_pair("%%", "")]
    #[case::leading_percent_only("%index", "%index")]
    #[case::trailing_percent_only("index%", "index%")]
    #[case::dotted("regex.matched", "regex.matched")]
    #[case::dotted_in_percent_pair("%regex.matched%", "regex.matched")]
    fn strip_var_decoration_trims_then_peels_one_percent_pair_then_trims(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(strip_var_decoration(input), expected);
    }

    mod normalize_var_name {
        use super::*;

        #[rstest]
        #[case::bare("index", "index")]
        #[case::percent_pair("%index%", "index")]
        #[case::padded("  raw_name123  ", "raw_name123")]
        #[case::padded_inside_percent_pair("%  padded_id  %", "padded_id")]
        #[case::dotted("%regex.matched%", "regex.matched")]
        #[case::dashed("a-b", "a-b")]
        #[case::cyrillic(
            "%\u{434}\u{43e}\u{43d}\u{430}\u{442}%",
            "\u{434}\u{43e}\u{43d}\u{430}\u{442}"
        )]
        fn accepts_identifier_after_peeling(#[case] input: &str, #[case] expected: &str) {
            assert_eq!(normalize_var_name(input).as_deref(), Some(expected));
        }

        #[rstest]
        #[case::inner_space("has space")]
        #[case::double_percent_pair("%%x%%")]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::lone_percent("%")]
        #[case::colon("a:b")]
        #[case::colon_in_percent_pair("%a:b%")]
        #[case::slash("a/b")]
        #[case::combining_mark("\u{438}\u{306}")]
        fn rejects_non_identifier_after_peeling(#[case] input: &str) {
            assert_eq!(normalize_var_name(input), None);
        }
    }
}
