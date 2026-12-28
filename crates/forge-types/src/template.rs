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
    #[case::adjacent_tokens("%a%%b%", vec!["a", "b"])]
    #[case::unterminated_tail("%user% then %dangling", vec!["user"])]
    #[case::empty("", vec![])]
    #[case::formatted_token("%t:HH:mm% for %user%", vec!["t", "user"])]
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
        #[case::empty_format("%a:%", vec![("a", Some(""), "%a:%")])]
        #[case::closes_at_next_percent("%a:b%user%", vec![("a", Some("b"), "%a:b%")])]
        #[case::unformatted("%user%", vec![("user", None, "%user%")])]
        fn split_formatted_token_at_its_first_colon(
            #[case] template: &str,
            #[case] expected: Vec<Reference<'_>>,
        ) {
            assert_eq!(references(template), expected);
        }

        #[rstest]
        #[case::empty_name("%:x%")]
        #[case::symbol_in_name("%a$b:x%")]
        fn keep_colon_body_literal_when_name_part_is_invalid(#[case] template: &str) {
            assert_eq!(references(template), vec![]);
        }

        #[rstest]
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
        #[case::dot("user.name")]
        #[case::dash("a-b")]
        #[case::underscore("a_b")]
        #[case::cyrillic("користувач")]
        fn accepts_name(#[case] name: &str) {
            assert!(is_variable_reference(name));
        }

        #[rstest]
        #[case::empty("")]
        #[case::inner_space("a b")]
        #[case::dollar("a$b")]
        fn rejects_name(#[case] name: &str) {
            assert!(!is_variable_reference(name));
        }
    }

    #[rstest]
    #[case::padded(" index ", "index")]
    #[case::percent_pair("%index%", "index")]
    #[case::padded_inside_percent_pair("% index %", "index")]
    #[case::double_percent_pair("%%x%%", "%x%")]
    #[case::empty_percent_pair("%%", "")]
    #[case::leading_percent_only("%index", "%index")]
    #[case::trailing_percent_only("index%", "index%")]
    fn strip_var_decoration_trims_then_peels_one_percent_pair_then_trims(
        #[case] input: &str,
        #[case] expected: &str,
    ) {
        assert_eq!(strip_var_decoration(input), expected);
    }

    mod normalize_var_name {
        use super::*;

        #[rstest]
        #[case::percent_pair("%index%", "index")]
        #[case::padded_inside_percent_pair("%  padded_id  %", "padded_id")]
        fn accepts_identifier_after_peeling(#[case] input: &str, #[case] expected: &str) {
            assert_eq!(normalize_var_name(input).as_deref(), Some(expected));
        }

        #[rstest]
        #[case::inner_space("has space")]
        #[case::double_percent_pair("%%x%%")]
        #[case::empty("")]
        #[case::colon_in_percent_pair("%a:b%")]
        #[case::combining_mark("\u{438}\u{306}")]
        fn rejects_non_identifier_after_peeling(#[case] input: &str) {
            assert_eq!(normalize_var_name(input), None);
        }
    }
}
