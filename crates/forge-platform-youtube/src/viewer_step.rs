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

    mod timeout {
        use super::*;

        #[rstest]
        #[case::one_day(86_400, Some(Variant::Int(86_400)))]
        #[case::one_day_plus_one(86_401, None)]
        fn builds_step_only_up_to_one_day(#[case] seconds: i64, #[case] expected: Option<Variant>) {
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
