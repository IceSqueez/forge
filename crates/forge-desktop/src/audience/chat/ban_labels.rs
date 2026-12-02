use forge_components::{DateShape, fmt_display, fmt_display_relative, tr};
use forge_events::Event;
use forge_platform_core::{BanDuration, BanListUnavailable, UnbanRefusal};
use forge_types::PlatformId;
use time::OffsetDateTime;

use crate::app::runtime_event;
use crate::audience::chat_drawer::DASH;
use crate::integrations::integration_catalog::platform_display_name;

pub(crate) fn changed_platforms(events: &[Event]) -> Vec<PlatformId> {
    let mut platforms = Vec::new();
    for platform in events.iter().filter_map(runtime_event::viewer_ban_platform) {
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
        BanListUnavailable::QuotaExhausted | BanListUnavailable::Transport => {
            tr!("chat_banned_try_later")
        }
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
        BanListUnavailable::QuotaExhausted => Some(tr!(
            "chat_restriction_status_quota_exhausted",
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
    use time::OffsetDateTime;

    use super::{
        changed_platforms, expiry_label, optional_label, status_unavailable_notice,
        unavailable_label,
    };
    use crate::app::i18n::install_language;
    use crate::audience::chat_drawer::DASH;

    const MAR_15_2026_2330_UTC: i64 = 1_773_617_400;

    fn event(kind: &str) -> Event {
        Event::new(EventSource::Twitch, kind, serde_json::Value::Null)
    }

    #[test]
    fn changed_platforms_lists_each_platform_once_in_first_seen_order() {
        let batch = [
            event("kick.moderation.banned"),
            event("twitch.chat.message"),
            event("twitch.channel.ban"),
            event("kick.moderation.banned"),
            event("twitch.channel.unban"),
        ];

        assert_eq!(
            changed_platforms(&batch),
            [PlatformId::Kick, PlatformId::Twitch]
        );
    }

    #[test]
    fn changed_platforms_is_empty_for_a_batch_without_ban_changes() {
        let batch = [event("twitch.chat.message"), event("obs.scene.changed")];

        assert!(changed_platforms(&batch).is_empty());
        assert!(changed_platforms(&[]).is_empty());
    }

    #[test]
    fn unavailable_label_separates_reconnect_advice_from_transient_failures() {
        install_language(Language::En);
        for (reason, expected) in [
            (BanListUnavailable::NotConnected, "Not connected"),
            (
                BanListUnavailable::MissingScope,
                "Missing permission - reconnect to grant it",
            ),
            (
                BanListUnavailable::QuotaExhausted,
                "Could not load bans - try again later",
            ),
            (
                BanListUnavailable::Transport,
                "Could not load bans - try again later",
            ),
        ] {
            assert_eq!(unavailable_label(reason), expected, "{reason:?}");
        }
    }

    #[test]
    fn expiry_label_is_permanent_for_a_ban_without_an_end() {
        install_language(Language::En);

        assert_eq!(expiry_label(BanDuration::Permanent), "Permanent");
    }

    #[test]
    fn expiry_label_shows_the_end_as_a_display_date_time() {
        install_language(Language::En);
        let ends = OffsetDateTime::from_unix_timestamp(MAR_15_2026_2330_UTC).unwrap();

        let label = expiry_label(BanDuration::Until(ends));

        assert!(label.starts_with("until"), "{label:?}");
        assert!(
            label.contains(&fmt_display(DateShape::DateTime, ends)),
            "{label:?}"
        );
    }

    #[test]
    fn optional_label_trims_the_value_and_falls_back_to_a_dash_when_blank() {
        for (value, expected) in [
            (None, DASH),
            (Some(""), DASH),
            (Some("   "), DASH),
            (Some("\t\n"), DASH),
            (Some(" spam links "), "spam links"),
            (
                Some("\u{0441}\u{043f}\u{0430}\u{043c} \u{1f6ab}"),
                "\u{0441}\u{043f}\u{0430}\u{043c} \u{1f6ab}",
            ),
        ] {
            assert_eq!(optional_label(value), expected, "{value:?}");
        }
    }

    #[test]
    fn a_transient_status_failure_raises_no_notice() {
        assert_eq!(
            status_unavailable_notice(PlatformId::Twitch, BanListUnavailable::Transport),
            None
        );
    }

    #[test]
    fn each_persistent_status_failure_names_the_platform_in_its_own_words() {
        install_language(Language::En);
        let notices: Vec<Option<String>> = [
            BanListUnavailable::NotConnected,
            BanListUnavailable::MissingScope,
            BanListUnavailable::QuotaExhausted,
        ]
        .map(|reason| status_unavailable_notice(PlatformId::Kick, reason))
        .into();

        let unique: std::collections::HashSet<_> = notices.iter().collect();
        assert_eq!(unique.len(), 3);
        for notice in notices {
            let notice = notice.expect("a persistent failure is announced");
            assert!(notice.contains("Kick"), "{notice:?}");
        }
    }

    #[test]
    fn status_notices_exist_in_both_shipped_languages() {
        let in_language = |language| {
            install_language(language);
            status_unavailable_notice(PlatformId::Kick, BanListUnavailable::MissingScope)
                .expect("announced")
        };

        let english = in_language(Language::En);
        let ukrainian = in_language(Language::Uk);
        install_language(Language::En);

        assert_ne!(english, ukrainian);
        assert!(ukrainian.contains("Kick"), "{ukrainian:?}");
        assert!(
            !ukrainian.contains("chat_restriction_status"),
            "{ukrainian:?}"
        );
    }
}
