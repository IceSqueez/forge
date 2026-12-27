use std::fmt;

pub const REDACTION_STAMP: &str = "<redacted";

const REDACTION_MARKER: &str = "<redacted>";

pub struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTION_MARKER)
    }
}

pub struct RedactedText(usize);

impl RedactedText {
    pub fn new(value: &str) -> Self {
        Self(value.chars().count())
    }
}

impl fmt::Debug for RedactedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{REDACTION_STAMP} len={}>", self.0)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::marker(REDACTION_MARKER.to_owned())]
    #[case::bare_placeholder(format!("{Redacted:?}"))]
    #[case::empty_text(format!("{:?}", RedactedText::new("")))]
    #[case::cyrillic_text(format!("{:?}", RedactedText::new("Привіт")))]
    fn placeholder_rendering_opens_with_shared_stamp(#[case] rendering: String) {
        assert!(rendering.starts_with(REDACTION_STAMP), "{rendering:?}");
    }

    #[rstest]
    #[case::empty("", 0)]
    #[case::ascii("plain ascii", 11)]
    #[case::cyrillic("Привіт", 6)]
    #[case::emoji("🙂🙂", 2)]
    #[case::combining_mark("e\u{0301}", 2)]
    fn redacted_text_length_counts_characters_not_bytes(#[case] input: &str, #[case] chars: usize) {
        assert_eq!(
            format!("{:?}", RedactedText::new(input)),
            format!("<redacted len={chars}>")
        );
    }
}
