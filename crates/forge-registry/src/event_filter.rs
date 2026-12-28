use forge_events::EventSource;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventFilter {
    pub source: Option<EventSource>,
    pub kind_prefix: Option<String>,
}

pub fn kind_matches_prefix(kind: &str, prefix: &str) -> bool {
    match kind.strip_prefix(prefix) {
        Some(rest) => {
            rest.is_empty()
                || (!prefix.is_empty() && (prefix.ends_with('.') || rest.starts_with('.')))
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    mod kind_matches_prefix {
        use rstest::rstest;

        use super::super::kind_matches_prefix;

        #[rstest]
        #[case::own_kind("twitch.channel.unban", "twitch.channel.unban")]
        #[case::child("obs.scene.changed", "obs.scene")]
        #[case::prefix_with_trailing_dot("obs.scene.changed", "obs.scene.")]
        fn matches_own_kind_or_dotted_descendant(#[case] kind: &str, #[case] prefix: &str) {
            assert!(kind_matches_prefix(kind, prefix));
        }

        #[rstest]
        #[case::underscore_suffix(
            "twitch.channel.chat.message_delete",
            "twitch.channel.chat.message"
        )]
        #[case::letter_suffix("youtube.channel.raided", "youtube.channel.raid")]
        fn never_matches_sibling_extending_last_segment(#[case] kind: &str, #[case] prefix: &str) {
            assert!(!kind_matches_prefix(kind, prefix));
        }

        #[rstest]
        #[case::parent_of_prefix("twitch.channel", "twitch.channel.unban")]
        #[case::prefix_in_middle("twitch.chat.message", "chat.message")]
        fn never_matches_shorter_or_unrelated_kind(#[case] kind: &str, #[case] prefix: &str) {
            assert!(!kind_matches_prefix(kind, prefix));
        }

        #[test]
        fn empty_prefix_matches_empty_kind() {
            assert!(kind_matches_prefix("", ""));
        }

        #[test]
        fn empty_prefix_never_matches_non_empty_kind() {
            let kind: &str = ".x";
            assert!(!kind_matches_prefix(kind, ""));
        }
    }
}
