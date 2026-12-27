use forge_types::ChatSegment;

const EMOTE_MARKUP_OPEN: &str = "[emote:";
const EMOTE_MARKUP_ID_END: char = ':';
const EMOTE_MARKUP_CLOSE: char = ']';

pub(super) fn text_fingerprint(text: &str) -> String {
    without_emote_markup(text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn segments_fingerprint(segments: &[ChatSegment]) -> String {
    let mut text = String::new();
    for segment in segments {
        match segment {
            ChatSegment::Text { text: part } => text.push_str(part),
            ChatSegment::Emote { name, .. } => text.push_str(name),
            ChatSegment::Mention { username } => {
                text.push('@');
                text.push_str(username);
            }
        }
    }
    text_fingerprint(&text)
}

fn without_emote_markup(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(EMOTE_MARKUP_OPEN) {
        plain.push_str(&rest[..start]);
        let inner = &rest[start + EMOTE_MARKUP_OPEN.len()..];
        match emote_markup_name(inner) {
            Some((name, after)) => {
                plain.push_str(name);
                rest = after;
            }
            None => {
                plain.push_str(EMOTE_MARKUP_OPEN);
                rest = inner;
            }
        }
    }
    plain.push_str(rest);
    plain
}

fn emote_markup_name(inner: &str) -> Option<(&str, &str)> {
    let (id, named) = inner.split_once(EMOTE_MARKUP_ID_END)?;
    let (name, after) = named.split_once(EMOTE_MARKUP_CLOSE)?;
    let numeric_id = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit());
    let plain_name = !name.is_empty() && !name.contains(EMOTE_MARKUP_OPEN);
    (numeric_id && plain_name).then_some((name, after))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn emote(name: &str) -> ChatSegment {
        ChatSegment::Emote {
            id: "37226".to_owned(),
            name: name.to_owned(),
        }
    }

    fn text(part: &str) -> ChatSegment {
        ChatSegment::Text {
            text: part.to_owned(),
        }
    }

    mod text_fingerprint {
        use super::*;

        #[rstest]
        #[case::mixed_case_spacing("Hello  World", vec![text("hello world")])]
        #[case::emote_markup(
            "gg [emote:37226:KEKW] gg",
            vec![text("gg "), emote("KEKW"), text(" gg")]
        )]
        #[case::adjacent_emotes("[emote:1:A][emote:22:B]", vec![emote("A"), emote("B")])]
        #[case::mention(
            "hi @Streamer",
            vec![
                text("hi "),
                ChatSegment::Mention {
                    username: "streamer".to_owned(),
                },
            ]
        )]
        #[case::cyrillic("Привіт Світ", vec![text("привіт світ")])]
        fn matches_echo_segments_fingerprint(#[case] sent: &str, #[case] echoed: Vec<ChatSegment>) {
            assert_eq!(text_fingerprint(sent), segments_fingerprint(&echoed));
        }

        #[rstest]
        #[case::non_numeric_id("[emote:abc:kekw]")]
        #[case::empty_id("[emote::kekw]")]
        #[case::empty_name("[emote:12:]")]
        #[case::unclosed("[emote:12:kekw")]
        #[case::missing_name("[emote:12")]
        #[case::bare_prefix("[emote:")]
        fn keeps_malformed_emote_markup_as_literal_text(#[case] markup: &str) {
            assert_eq!(text_fingerprint(markup), markup.to_lowercase());
        }

        #[test]
        fn is_empty_for_whitespace_only_line() {
            assert_eq!(text_fingerprint(" \t\r\n "), "");
        }
    }
}
