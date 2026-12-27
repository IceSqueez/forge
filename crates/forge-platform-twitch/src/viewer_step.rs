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
