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
