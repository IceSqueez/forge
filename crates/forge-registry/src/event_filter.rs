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
        #[case::grandchild("obs.scene.item.enable_state_changed", "obs.scene")]
        #[case::prefix_with_trailing_dot("obs.scene.changed", "obs.scene.")]
        #[case::kind_ending_in_dot("custom.", "custom.")]
        fn matches_own_kind_or_dotted_descendant(#[case] kind: &str, #[case] prefix: &str) {
            assert!(kind_matches_prefix(kind, prefix));
        }

        #[rstest]
        #[case::underscore_suffix(
            "twitch.channel.chat.message_delete",
            "twitch.channel.chat.message"
        )]
        #[case::underscore_suffix_before_child(
            "twitch.channel.unban_request.create",
            "twitch.channel.unban"
        )]
        #[case::word_suffix("youtube.channel.member_gift", "youtube.channel.member")]
        #[case::letter_suffix("youtube.channel.raided", "youtube.channel.raid")]
        #[case::dash_suffix("youtube.channel.member-x", "youtube.channel.member")]
        fn never_matches_sibling_extending_last_segment(#[case] kind: &str, #[case] prefix: &str) {
            assert!(!kind_matches_prefix(kind, prefix));
        }

        #[rstest]
        #[case::parent_of_prefix("twitch.channel", "twitch.channel.unban")]
        #[case::prefix_without_trailing_dot("obs.scene", "obs.scene.")]
        #[case::empty_kind("", "obs.scene")]
        #[case::prefix_in_middle("twitch.chat.message", "chat.message")]
        #[case::different_case("Obs.scene.changed", "obs.scene")]
        fn never_matches_shorter_or_unrelated_kind(#[case] kind: &str, #[case] prefix: &str) {
            assert!(!kind_matches_prefix(kind, prefix));
        }

        #[test]
        fn empty_prefix_matches_empty_kind() {
            assert!(kind_matches_prefix("", ""));
        }

        #[rstest]
        #[case::dotted_kind("twitch.channel.unban")]
        #[case::leading_dot_kind(".x")]
        fn empty_prefix_never_matches_non_empty_kind(#[case] kind: &str) {
            assert!(!kind_matches_prefix(kind, ""));
        }
    }
}
