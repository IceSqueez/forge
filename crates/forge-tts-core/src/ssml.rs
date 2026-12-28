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
    use super::*;

    mod xml_escape {
        use super::*;

        #[test]
        fn replaces_every_markup_character() {
            assert_eq!(
                xml_escape("Tom & \"Jerry\" say <hi> it's"),
                "Tom &amp; &quot;Jerry&quot; say &lt;hi&gt; it&apos;s"
            );
        }

        #[test]
        fn keeps_text_without_markup_unchanged() {
            assert_eq!(xml_escape("привіт 🎉"), "привіт 🎉");
        }
    }
}
