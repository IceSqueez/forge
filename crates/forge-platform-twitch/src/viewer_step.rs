use forge_platform_core::{TimeoutRange, ViewerAction, ViewerRef, ViewerStep};
use forge_types::Variant;

use crate::vocabulary::{config_keys, sub_action_ids};

const LONGEST_TIMEOUT_SECONDS: i64 = 1_209_600;
const TIMEOUT_GRANULARITY_SECONDS: i64 = 1;

pub const TWITCH_TIMEOUT_RANGE: TimeoutRange =
    TimeoutRange::new(LONGEST_TIMEOUT_SECONDS, TIMEOUT_GRANULARITY_SECONDS);

pub fn viewer_step(viewer: ViewerRef<'_>, action: &ViewerAction) -> Option<ViewerStep> {
    let user_id = viewer
        .viewer_id
        .map(str::trim)
        .filter(|id| !id.is_empty())?;
    let id = Variant::String(user_id.to_owned());
    let target = (config_keys::TARGET_USER_ID.to_owned(), id.clone());
    match action {
        ViewerAction::Shoutout => Some(ViewerStep::new(
            sub_action_ids::CHANNEL_SEND_SHOUTOUT,
            [(config_keys::TO_BROADCASTER_ID.to_owned(), id)],
        )),
        ViewerAction::Whisper(message) => Some(ViewerStep::new(
            sub_action_ids::CHAT_SEND_WHISPER,
            [
                (config_keys::TO_USER_ID.to_owned(), id),
                (
                    config_keys::MESSAGE.to_owned(),
                    Variant::String(message.clone()),
                ),
            ],
        )),
        ViewerAction::Timeout { seconds } => TWITCH_TIMEOUT_RANGE.contains(*seconds).then(|| {
            ViewerStep::new(
                sub_action_ids::MODERATION_TIMEOUT_USER,
                [
                    target,
                    (
                        config_keys::DURATION_SECONDS.to_owned(),
                        Variant::Int(*seconds),
                    ),
                ],
            )
        }),
        ViewerAction::Ban => Some(ViewerStep::new(
            sub_action_ids::MODERATION_BAN_USER,
            [target],
        )),
        ViewerAction::Unban => Some(ViewerStep::new(
            sub_action_ids::MODERATION_UNBAN_USER,
            [target],
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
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

        #[rstest]
        #[case::shoutout(
            ViewerAction::Shoutout,
            "twitch.channel.send_shoutout",
            config(&[("to_broadcaster_id", text("1001"))])
        )]
        #[case::whisper(
            ViewerAction::Whisper("hi there".to_owned()),
            "twitch.chat.send_whisper",
            config(&[("to_user_id", text("1001")), ("message", text("hi there"))])
        )]
        #[case::timeout(
            ViewerAction::Timeout { seconds: 600 },
            "twitch.moderation.timeout_user",
            config(&[("target_user_id", text("1001")), ("duration_seconds", Variant::Int(600))])
        )]
        #[case::ban(
            ViewerAction::Ban,
            "twitch.moderation.ban_user",
            config(&[("target_user_id", text("1001"))])
        )]
        #[case::unban(
            ViewerAction::Unban,
            "twitch.moderation.unban_user",
            config(&[("target_user_id", text("1001"))])
        )]
        fn targets_viewer_by_user_id(
            #[case] action: ViewerAction,
            #[case] kind: &str,
            #[case] expected: BTreeMap<String, Variant>,
        ) {
            assert_eq!(step_of(Some("1001"), &action), Some((kind, expected)));
        }

        #[rstest]
        fn absent_without_user_id(
            #[values(None, Some(""), Some("  "))] viewer_id: Option<&str>,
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
    }

    mod timeout {
        use super::*;

        fn duration_of(seconds: i64) -> Option<Variant> {
            let viewer = ViewerRef {
                name: "Alice",
                viewer_id: Some("555"),
            };
            viewer_step(viewer, &ViewerAction::Timeout { seconds })
                .map(|step| step.config[config_keys::DURATION_SECONDS].clone())
        }

        #[rstest]
        #[case::one_second(1)]
        #[case::two_weeks(1_209_600)]
        fn builds_step_within_bounds(#[case] seconds: i64) {
            assert_eq!(duration_of(seconds), Some(Variant::Int(seconds)));
        }

        #[rstest]
        #[case::negative(-1)]
        #[case::zero(0)]
        #[case::one_over_two_weeks(1_209_601)]
        fn builds_no_step_outside_bounds(#[case] seconds: i64) {
            assert_eq!(duration_of(seconds), None);
        }
    }
}
