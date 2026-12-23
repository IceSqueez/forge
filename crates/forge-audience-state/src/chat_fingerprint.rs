use forge_types::ChatSegment;

const EMOTE_MARKUP_OPEN: &str = "[emote:";
const EMOTE_MARKUP_ID_END: char = ':';
const EMOTE_MARKUP_CLOSE: char = ']';

pub(crate) fn text_fingerprint(text: &str) -> String {
    without_emote_markup(text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn segments_fingerprint(segments: &[ChatSegment]) -> String {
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

    #[test]
    fn a_sent_line_and_its_echo_share_a_fingerprint_across_case_spacing_and_emote_markup() {
        for (sent, echoed) in [
            ("Hello  World", vec![text("hello world")]),
            (
                "gg [emote:37226:KEKW] gg",
                vec![text("gg "), emote("KEKW"), text(" gg")],
            ),
            ("[emote:1:A][emote:22:B]", vec![emote("A"), emote("B")]),
            (
                "hi @Streamer",
                vec![
                    text("hi "),
                    ChatSegment::Mention {
                        username: "streamer".to_owned(),
                    },
                ],
            ),
            ("Привіт Світ", vec![text("привіт світ")]),
        ] {
            assert_eq!(
                text_fingerprint(sent),
                segments_fingerprint(&echoed),
                "{sent:?}"
            );
        }
    }

    #[test]
    fn emote_markup_with_a_non_numeric_id_or_no_name_stays_literal_text() {
        for markup in [
            "[emote:abc:kekw]",
            "[emote::kekw]",
            "[emote:12:]",
            "[emote:12:kekw",
            "[emote:12",
            "[emote:",
        ] {
            assert_eq!(
                text_fingerprint(markup),
                markup.to_lowercase(),
                "{markup:?}"
            );
        }
    }

    #[test]
    fn a_whitespace_only_line_has_an_empty_fingerprint() {
        assert_eq!(text_fingerprint(" \t\r\n "), "");
    }
}
