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

    #[test]
    fn timeout_rounds_seconds_up_to_whole_minutes_within_one_week() {
        let viewer = ViewerRef {
            name: "Alice",
            viewer_id: Some("777"),
        };
        for (seconds, expected_minutes) in [
            (-60, None),
            (0, None),
            (1, Some(1)),
            (60, Some(1)),
            (61, Some(2)),
            (604_799, Some(10_080)),
            (604_800, Some(10_080)),
            (604_801, None),
        ] {
            let duration = viewer_step(viewer, &ViewerAction::Timeout { seconds })
                .map(|step| step.config[config_keys::DURATION_MINUTES].clone());
            assert_eq!(duration, expected_minutes.map(Variant::Int), "{seconds}");
        }
    }
}
