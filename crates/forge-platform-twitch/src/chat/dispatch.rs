use super::session::ChatSession;
use super::topic_catalog::TOPICS;

pub(super) type NotificationRoute = fn(&ChatSession, &serde_json::Value, &str);

pub(super) fn route_for(subscription_type: &str) -> Option<NotificationRoute> {
    TOPICS
        .iter()
        .find(|topic| topic.kind == subscription_type)
        .map(|topic| topic.route)
}

#[cfg(test)]
mod tests {
    mod route_for {
        use rstest::rstest;

        use super::super::route_for;

        #[rstest]
        #[case::unknown_channel_type("channel.guest")]
        #[case::bare_namespace("stream")]
        #[case::empty("")]
        #[case::removed_guest_star_slot("channel.guest_star_slot.update")]
        #[case::prefixed_automod_message_hold("channel.automod.message.hold")]
        #[case::prefixed_automod_message_update("channel.automod.message.update")]
        #[case::prefixed_automod_settings_update("channel.automod.settings.update")]
        #[case::prefixed_automod_terms_update("channel.automod.terms.update")]
        fn returns_none_for_unrouted_type(#[case] wire_type: &str) {
            assert!(route_for(wire_type).is_none());
        }
    }
}
