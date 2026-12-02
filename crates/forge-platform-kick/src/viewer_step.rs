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
