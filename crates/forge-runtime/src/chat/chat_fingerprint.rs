use forge_types::ChatSegment;

pub(crate) fn text_fingerprint(text: &str) -> String {
    text.chars()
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
