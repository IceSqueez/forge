use forge_platform_core::{TimeoutRange, ViewerAction, ViewerRef, ViewerStep};
use forge_types::Variant;

use crate::vocabulary::{config_keys, sub_action_ids};

const SECONDS_PER_MINUTE: u64 = 60;
const MAX_TIMEOUT_SECONDS: i64 = 604_800;

pub const KICK_TIMEOUT_RANGE: TimeoutRange =
    TimeoutRange::new(MAX_TIMEOUT_SECONDS, SECONDS_PER_MINUTE as i64);

pub fn viewer_step(viewer: ViewerRef<'_>, action: &ViewerAction) -> Option<ViewerStep> {
    let user_id = viewer.viewer_id.filter(|id| id.parse::<u64>().is_ok())?;
    let user = (
        config_keys::USER_ID.to_owned(),
        Variant::String(user_id.to_owned()),
    );
    let display_name = viewer.display_name_entry(config_keys::DISPLAY_NAME);
    match action {
        ViewerAction::Timeout { seconds } => {
            let minutes = u64::try_from(*seconds)
                .ok()
                .filter(|_| KICK_TIMEOUT_RANGE.contains(*seconds))?
                .div_ceil(SECONDS_PER_MINUTE);
            let minutes = i64::try_from(minutes).ok()?;
            Some(ViewerStep::new(
                sub_action_ids::MODERATION_TIMEOUT,
                [
                    user,
                    display_name,
                    (
                        config_keys::DURATION_MINUTES.to_owned(),
                        Variant::Int(minutes),
                    ),
                ],
            ))
        }
        ViewerAction::Ban => Some(ViewerStep::new(
            sub_action_ids::MODERATION_BAN,
            [user, display_name],
        )),
        ViewerAction::Unban => Some(ViewerStep::new(sub_action_ids::MODERATION_UNBAN, [user])),
        ViewerAction::Shoutout | ViewerAction::Whisper(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn config(entries: &[(&str, Variant)]) -> BTreeMap<String, Variant> {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone()))
            .collect()
    }

    fn step_of(
        viewer_id: Option<&str>,
        action: &ViewerAction,
    ) -> Option<(&'static str, BTreeMap<String, Variant>)> {
        let viewer = ViewerRef {
            name: "alice",
            viewer_id,
        };
        viewer_step(viewer, action).map(|step| (step.kind_id, step.config))
    }

    mod step {
        use super::*;
        use rstest::rstest;

        #[rstest]
        #[case::timeout(
            ViewerAction::Timeout { seconds: 600 },
            "kick.moderation.timeout",
            config(&[
                ("user_id", text("4242")),
                ("display_name", text("alice")),
                ("duration_minutes", Variant::Int(10)),
            ])
        )]
        #[case::ban(
            ViewerAction::Ban,
            "kick.moderation.ban",
            config(&[("user_id", text("4242")), ("display_name", text("alice"))])
        )]
        #[case::unban(
            ViewerAction::Unban,
            "kick.moderation.unban",
            config(&[("user_id", text("4242"))])
        )]
        fn targets_viewer_by_numeric_user_id(
            #[case] action: ViewerAction,
            #[case] kind: &str,
            #[case] expected: BTreeMap<String, Variant>,
        ) {
            assert_eq!(step_of(Some("4242"), &action), Some((kind, expected)));
        }

        #[rstest]
        fn absent_without_numeric_user_id(
            #[values(None, Some(""), Some("alice"), Some("-5"))] viewer_id: Option<&str>,
            #[values(
                ViewerAction::Shoutout,
                ViewerAction::Whisper("hi".to_owned()),
                ViewerAction::Timeout { seconds: 600 },
                ViewerAction::Ban,
                ViewerAction::Unban
            )]
            action: ViewerAction,
        ) {
            assert_eq!(step_of(viewer_id, &action), None);
        }

        #[rstest]
        #[case::shoutout(ViewerAction::Shoutout)]
        #[case::whisper(ViewerAction::Whisper("hi".to_owned()))]
        fn absent_for_twitch_only_action(#[case] action: ViewerAction) {
            assert_eq!(step_of(Some("4242"), &action), None);
        }
    }

    mod timeout {
        use super::*;

        use rstest::rstest;

        #[rstest]
        #[case::negative(-60, None)]
        #[case::zero(0, None)]
        #[case::one_second(1, Some(1))]
        #[case::one_minute(60, Some(1))]
        #[case::one_minute_one_second(61, Some(2))]
        #[case::week_minus_one(604_799, Some(10_080))]
        #[case::week(604_800, Some(10_080))]
        #[case::week_plus_one(604_801, None)]
        fn rounds_seconds_up_to_minutes_within_week(
            #[case] seconds: i64,
            #[case] expected_minutes: Option<i64>,
        ) {
            let viewer = ViewerRef {
                name: "Alice",
                viewer_id: Some("777"),
            };
            let duration = viewer_step(viewer, &ViewerAction::Timeout { seconds })
                .map(|step| step.config[config_keys::DURATION_MINUTES].clone());
            assert_eq!(duration, expected_minutes.map(Variant::Int));
        }
    }
}
