use forge_platform_core::{TimeoutRange, ViewerAction, ViewerRef, ViewerStep};
use forge_types::Variant;

use crate::vocabulary::{config_keys, sub_action_ids};

const SECONDS_PER_DAY: i64 = 86_400;

pub const YOUTUBE_TIMEOUT_RANGE: TimeoutRange = TimeoutRange::new(SECONDS_PER_DAY, 1);

pub fn viewer_step(viewer: ViewerRef<'_>, action: &ViewerAction) -> Option<ViewerStep> {
    let channel_id = viewer.viewer_id.filter(|id| !id.is_empty())?;
    let channel = (
        config_keys::CHANNEL_ID.to_owned(),
        Variant::String(channel_id.to_owned()),
    );
    let display_name = viewer.display_name_entry(config_keys::DISPLAY_NAME);
    match action {
        ViewerAction::Timeout { seconds } => YOUTUBE_TIMEOUT_RANGE.contains(*seconds).then(|| {
            ViewerStep::new(
                sub_action_ids::MODERATION_TIMEOUT_USER,
                [
                    channel,
                    display_name,
                    (
                        config_keys::DURATION_SECONDS.to_owned(),
                        Variant::Int(*seconds),
                    ),
                ],
            )
        }),
        ViewerAction::Ban => Some(ViewerStep::new(
            sub_action_ids::MODERATION_BAN_USER,
            [channel, display_name],
        )),
        ViewerAction::Unban => Some(ViewerStep::new(
            sub_action_ids::MODERATION_UNBAN_USER,
            [channel],
        )),
        ViewerAction::Shoutout | ViewerAction::Whisper(_) => None,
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
        #[case::timeout(
            ViewerAction::Timeout { seconds: 600 },
            "youtube.moderation.timeout_user",
            config(&[
                ("channel_id", text("UCabc")),
                ("display_name", text("alice")),
                ("duration_seconds", Variant::Int(600)),
            ])
        )]
        #[case::ban(
            ViewerAction::Ban,
            "youtube.moderation.ban_user",
            config(&[("channel_id", text("UCabc")), ("display_name", text("alice"))])
        )]
        #[case::unban(
            ViewerAction::Unban,
            "youtube.moderation.unban_user",
            config(&[("channel_id", text("UCabc"))])
        )]
        fn targets_viewer_by_channel_id(
            #[case] action: ViewerAction,
            #[case] kind: &str,
            #[case] expected: BTreeMap<String, Variant>,
        ) {
            assert_eq!(step_of(Some("UCabc"), &action), Some((kind, expected)));
        }

        #[rstest]
        fn absent_without_channel_id(
            #[values(None, Some(""))] viewer_id: Option<&str>,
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
            assert_eq!(step_of(Some("UCabc"), &action), None);
        }
    }

    mod timeout {
        use super::*;

        #[rstest]
        #[case::zero(0, None)]
        #[case::one_second(1, Some(Variant::Int(1)))]
        #[case::one_day(86_400, Some(Variant::Int(86_400)))]
        #[case::one_day_plus_one(86_401, None)]
        fn builds_step_from_one_second_to_one_day(
            #[case] seconds: i64,
            #[case] expected: Option<Variant>,
        ) {
            let viewer = ViewerRef {
                name: "Alice",
                viewer_id: Some("UCviewer"),
            };
            let duration = viewer_step(viewer, &ViewerAction::Timeout { seconds })
                .map(|step| step.config[config_keys::DURATION_SECONDS].clone());
            assert_eq!(duration, expected);
        }
    }
}
