use forge_components::tr;
use forge_registry::KindPlatformContract;
use forge_types::{PermissionRung, PlatformId, PlatformScope};

pub(super) fn gated_platforms(
    contract: KindPlatformContract,
    scope: &PlatformScope,
) -> Vec<PlatformId> {
    let candidates = match contract {
        KindPlatformContract::PlatformSpecific(platform) => vec![platform],
        KindPlatformContract::Universal => PlatformId::ALL.to_vec(),
    };
    candidates
        .into_iter()
        .filter(|platform| scope.matches(Some(*platform)))
        .collect()
}

pub(super) fn rung_meanings(rung: PermissionRung, platforms: &[PlatformId]) -> Vec<String> {
    if rung == PermissionRung::Everyone {
        return vec![tr!("triggers_permission_meaning_everyone")];
    }
    platforms
        .iter()
        .map(|platform| rung_meaning(*platform, rung))
        .collect()
}

fn rung_meaning(platform: PlatformId, rung: PermissionRung) -> String {
    match (platform, rung) {
        (_, PermissionRung::Everyone) => tr!("triggers_permission_meaning_everyone"),
        (PlatformId::Twitch, PermissionRung::Subscriber) => {
            tr!("triggers_permission_meaning_twitch_subscriber")
        }
        (PlatformId::Twitch, PermissionRung::Vip) => tr!("triggers_permission_meaning_twitch_vip"),
        (PlatformId::Twitch, PermissionRung::Moderator) => {
            tr!("triggers_permission_meaning_twitch_moderator")
        }
        (PlatformId::Twitch, PermissionRung::Broadcaster) => {
            tr!("triggers_permission_meaning_twitch_broadcaster")
        }
        (PlatformId::YouTube, PermissionRung::Subscriber) => {
            tr!("triggers_permission_meaning_youtube_subscriber")
        }
        (PlatformId::YouTube, PermissionRung::Vip) => {
            tr!("triggers_permission_meaning_youtube_vip")
        }
        (PlatformId::YouTube, PermissionRung::Moderator) => {
            tr!("triggers_permission_meaning_youtube_moderator")
        }
        (PlatformId::YouTube, PermissionRung::Broadcaster) => {
            tr!("triggers_permission_meaning_youtube_broadcaster")
        }
        (PlatformId::Kick, PermissionRung::Subscriber) => {
            tr!("triggers_permission_meaning_kick_subscriber")
        }
        (PlatformId::Kick, PermissionRung::Vip) => tr!("triggers_permission_meaning_kick_vip"),
        (PlatformId::Kick, PermissionRung::Moderator) => {
            tr!("triggers_permission_meaning_kick_moderator")
        }
        (PlatformId::Kick, PermissionRung::Broadcaster) => {
            tr!("triggers_permission_meaning_kick_broadcaster")
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use forge_storage::Language;

    use super::*;
    use crate::test_support::install_language;

    fn only(platforms: &[PlatformId]) -> PlatformScope {
        PlatformScope::Only(platforms.iter().copied().collect::<BTreeSet<_>>())
    }

    mod gated_platforms {
        use super::*;
        use PlatformId::{Kick, Twitch, YouTube};
        use rstest::rstest;

        #[rstest]
        #[case::universal_under_any(KindPlatformContract::Universal, PlatformScope::Any, vec![Twitch, YouTube, Kick])]
        #[case::universal_under_only(KindPlatformContract::Universal, only(&[Kick, YouTube]), vec![YouTube, Kick])]
        #[case::specific_under_any(KindPlatformContract::PlatformSpecific(Twitch), PlatformScope::Any, vec![Twitch])]
        #[case::specific_excluded(KindPlatformContract::PlatformSpecific(Twitch), only(&[Kick]), vec![])]
        #[case::specific_included(KindPlatformContract::PlatformSpecific(Kick), only(&[Twitch, Kick]), vec![Kick])]
        fn intersects_contract_with_scope(
            #[case] contract: KindPlatformContract,
            #[case] scope: PlatformScope,
            #[case] expected: Vec<PlatformId>,
        ) {
            assert_eq!(gated_platforms(contract, &scope), expected);
        }
    }

    mod rung_meanings {
        use super::*;
        use PermissionRung::{Broadcaster, Moderator, Subscriber, Vip};
        use PlatformId::{Kick, Twitch, YouTube};
        use rstest::rstest;

        #[rstest]
        #[case::twitch_subscriber(Twitch, Subscriber, "Twitch:", "subscriber or founder")]
        #[case::twitch_vip(Twitch, Vip, "Twitch:", "VIP badge")]
        #[case::twitch_moderator(Twitch, Moderator, "Twitch:", "moderator badge")]
        #[case::twitch_broadcaster(Twitch, Broadcaster, "Twitch:", "owner only")]
        #[case::youtube_subscriber(YouTube, Subscriber, "YouTube:", "members")]
        #[case::youtube_vip(YouTube, Vip, "YouTube:", "only moderators and the channel owner")]
        #[case::youtube_moderator(YouTube, Moderator, "YouTube:", "channel moderators")]
        #[case::youtube_broadcaster(YouTube, Broadcaster, "YouTube:", "owner only")]
        #[case::kick_subscriber(Kick, Subscriber, "Kick:", "subscriber or founder")]
        #[case::kick_vip(Kick, Vip, "Kick:", "VIP badge")]
        #[case::kick_moderator(Kick, Moderator, "Kick:", "moderator badge")]
        #[case::kick_broadcaster(Kick, Broadcaster, "Kick:", "owner only")]
        fn describes_rung_in_platform_terms(
            #[case] platform: PlatformId,
            #[case] rung: PermissionRung,
            #[case] prefix: &str,
            #[case] marker: &str,
        ) {
            install_language(Language::En);

            let lines = rung_meanings(rung, &[platform]);

            assert!(
                lines.len() == 1 && lines[0].starts_with(prefix) && lines[0].contains(marker),
                "{lines:?}"
            );
        }

        #[test]
        fn lists_one_line_per_platform_in_order() {
            install_language(Language::En);

            let lines = rung_meanings(Moderator, &[Kick, Twitch]);

            assert_eq!(
                lines
                    .iter()
                    .map(|line| line.split(':').next().unwrap_or_default())
                    .collect::<Vec<_>>(),
                ["Kick", "Twitch"]
            );
        }

        #[test]
        fn everyone_rung_is_single_line() {
            install_language(Language::En);

            assert_eq!(rung_meanings(PermissionRung::Everyone, &[Kick]).len(), 1);
        }

        #[rstest]
        #[case::no_platforms(vec![])]
        #[case::one_platform(vec![Twitch])]
        #[case::every_platform(PlatformId::ALL.to_vec())]
        fn everyone_rung_line_ignores_platforms(#[case] platforms: Vec<PlatformId>) {
            install_language(Language::En);
            let shared = rung_meanings(PermissionRung::Everyone, &[Kick]);

            assert_eq!(rung_meanings(PermissionRung::Everyone, &platforms), shared);
        }
    }
}
