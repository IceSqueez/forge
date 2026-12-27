pub fn xml_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod xml_escape {
        use super::*;

        #[rstest]
        #[case::ampersand("&", "&amp;")]
        #[case::less_than("<", "&lt;")]
        #[case::greater_than(">", "&gt;")]
        #[case::double_quote("\"", "&quot;")]
        #[case::apostrophe("'", "&apos;")]
        #[case::mixed_sentence(
            "Tom & \"Jerry\" say <hi> it's",
            "Tom &amp; &quot;Jerry&quot; say &lt;hi&gt; it&apos;s"
        )]
        #[case::existing_entity_escaped_again("&amp;", "&amp;amp;")]
        fn replaces_markup_character(#[case] input: &str, #[case] expected: &str) {
            assert_eq!(xml_escape(input), expected);
        }

        #[rstest]
        #[case::cyrillic_and_emoji("привіт 🎉")]
        #[case::empty("")]
        fn keeps_text_without_markup_unchanged(#[case] input: &str) {
            assert_eq!(xml_escape(input), input);
        }
    }
}
