use forge_components::{DateShape, fmt_display, fmt_display_relative, tr};
use forge_events::Event;
use forge_platform_core::{BanDuration, BanListUnavailable, UnbanRefusal};
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::chat::restrictions::restriction_platform;
use crate::chat_drawer::DASH;
use crate::event_categories::EventCategories;
use forge_ui_base::platform_display_name;

pub(crate) fn changed_platforms(events: &[Event], catalog: &EventCategories) -> Vec<PlatformId> {
    let mut platforms = Vec::new();
    for platform in events
        .iter()
        .filter_map(|event| restriction_platform(event, catalog))
    {
        if !platforms.contains(&platform) {
            platforms.push(platform);
        }
    }
    platforms
}

pub(crate) fn unavailable_label(reason: BanListUnavailable) -> String {
    match reason {
        BanListUnavailable::NotConnected => tr!("chat_banned_not_connected"),
        BanListUnavailable::MissingScope => tr!("chat_banned_missing_permission"),
        BanListUnavailable::Transport => tr!("chat_banned_try_later"),
    }
}

pub(crate) fn status_unavailable_notice(
    platform: PlatformId,
    reason: BanListUnavailable,
) -> Option<String> {
    let platform = platform_display_name(platform);
    match reason {
        BanListUnavailable::NotConnected => Some(tr!(
            "chat_restriction_status_not_connected",
            platform = platform
        )),
        BanListUnavailable::MissingScope => Some(tr!(
            "chat_restriction_status_missing_permission",
            platform = platform
        )),
        BanListUnavailable::Transport => None,
    }
}

pub(crate) fn refusal_label(refusal: UnbanRefusal) -> String {
    match refusal {
        UnbanRefusal::BannedOutsideForge => tr!("chat_banned_outside_forge"),
    }
}

pub(crate) fn expiry_label(duration: BanDuration) -> String {
    match duration {
        BanDuration::Permanent => tr!("chat_banned_permanent"),
        BanDuration::Until(at) => tr!(
            "chat_banned_until",
            time = fmt_display(DateShape::DateTime, at)
        ),
    }
}

pub(crate) fn banned_at_label(created_at: Option<OffsetDateTime>) -> String {
    match created_at {
        Some(at) => fmt_display_relative(Some(at)),
        None => DASH.to_owned(),
    }
}

pub(crate) fn optional_label(value: Option<&str>) -> String {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DASH)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use forge_components::{DateShape, fmt_display};
    use forge_events::{Event, EventSource};
    use forge_platform_core::{BanDuration, BanListUnavailable};
    use forge_storage::Language;
    use forge_types::PlatformId;
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::{
        changed_platforms, expiry_label, optional_label, status_unavailable_notice,
        unavailable_label,
    };
    use crate::chat_drawer::DASH;
    use crate::test_support::install_language;
    use crate::test_support::platform_event_catalog;

    const MAR_15_2026_2330_UTC: i64 = 1_773_617_400;

    fn event(source: EventSource, kind: &str) -> Event {
        Event::new(source, kind, serde_json::Value::Null)
    }

    mod changed_platforms {
        use super::*;

        #[test]
        fn lists_each_platform_once_in_first_seen_order() {
            let batch = [
                event(EventSource::Kick, "kick.moderation.banned"),
                event(EventSource::Twitch, "twitch.chat.message"),
                event(EventSource::Twitch, "twitch.channel.ban"),
                event(EventSource::Kick, "kick.moderation.banned"),
                event(EventSource::Twitch, "twitch.channel.unban"),
            ];

            assert_eq!(
                changed_platforms(&batch, &platform_event_catalog()),
                [PlatformId::Kick, PlatformId::Twitch]
            );
        }

        #[test]
        fn empty_without_ban_changes() {
            let batch = [
                event(EventSource::Twitch, "twitch.chat.message"),
                event(EventSource::Obs, "obs.scene.changed"),
            ];

            assert!(changed_platforms(&batch, &platform_event_catalog()).is_empty());
        }
    }

    #[rstest]
    #[case::not_connected(BanListUnavailable::NotConnected, "Not connected")]
    #[case::missing_scope(
        BanListUnavailable::MissingScope,
        "Missing permission - reconnect to grant it"
    )]
    #[case::transport(BanListUnavailable::Transport, "Could not load bans - try again later")]
    fn unavailable_label_names_reason(#[case] reason: BanListUnavailable, #[case] expected: &str) {
        install_language(Language::En);

        assert_eq!(unavailable_label(reason), expected);
    }

    mod expiry_label {
        use super::*;

        #[test]
        fn permanent_without_end() {
            install_language(Language::En);

            assert_eq!(expiry_label(BanDuration::Permanent), "Permanent");
        }

        #[test]
        fn shows_end_as_display_date_time() {
            install_language(Language::En);
            let ends = OffsetDateTime::from_unix_timestamp(MAR_15_2026_2330_UTC).unwrap();

            let label = expiry_label(BanDuration::Until(ends));

            assert!(
                label.starts_with("until")
                    && label.contains(&fmt_display(DateShape::DateTime, ends)),
                "{label:?}"
            );
        }
    }

    #[rstest]
    #[case::none(None, DASH)]
    #[case::empty(Some(""), DASH)]
    #[case::spaces(Some("   "), DASH)]
    #[case::tab_newline(Some("\t\n"), DASH)]
    #[case::padded_trimmed(Some(" spam links "), "spam links")]
    #[case::cyrillic_emoji_kept(
        Some("\u{0441}\u{043f}\u{0430}\u{043c} \u{1f6ab}"),
        "\u{0441}\u{043f}\u{0430}\u{043c} \u{1f6ab}"
    )]
    fn optional_label_trims_or_falls_back_to_dash(
        #[case] value: Option<&str>,
        #[case] expected: &str,
    ) {
        assert_eq!(optional_label(value), expected);
    }

    mod status_notice {
        use super::*;

        #[test]
        fn none_for_transient_failure() {
            assert_eq!(
                status_unavailable_notice(PlatformId::Twitch, BanListUnavailable::Transport),
                None
            );
        }

        #[test]
        fn differs_per_persistent_failure() {
            install_language(Language::En);

            assert_ne!(
                status_unavailable_notice(PlatformId::Kick, BanListUnavailable::NotConnected),
                status_unavailable_notice(PlatformId::Kick, BanListUnavailable::MissingScope)
            );
        }

        #[rstest]
        #[case::not_connected(BanListUnavailable::NotConnected)]
        #[case::missing_scope(BanListUnavailable::MissingScope)]
        fn names_platform(#[case] reason: BanListUnavailable) {
            install_language(Language::En);

            let notice = status_unavailable_notice(PlatformId::Kick, reason)
                .expect("persistent failure is announced");

            assert!(notice.contains("Kick"), "{notice:?}");
        }

        #[test]
        fn translated_to_ukrainian() {
            let in_language = |language| {
                install_language(language);
                status_unavailable_notice(PlatformId::Kick, BanListUnavailable::MissingScope)
                    .expect("announced")
            };

            let english = in_language(Language::En);
            let ukrainian = in_language(Language::Uk);
            install_language(Language::En);

            assert!(
                ukrainian != english
                    && ukrainian.contains("Kick")
                    && !ukrainian.contains("chat_restriction_status"),
                "{ukrainian:?}"
            );
        }
    }
}
