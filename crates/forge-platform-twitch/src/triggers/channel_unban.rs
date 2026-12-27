use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::{ActorRole, EventRole, TriggerCategory, TriggerVariables};

use super::payload_read::{self, twitch_actor};

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(
                twitch_actor(ActorRole::Principal),
                payload_read::moderated_user_identity,
            )
            .actor(
                twitch_actor(ActorRole::Moderator),
                payload_read::acting_moderator_identity,
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_UNBAN,
    category: TriggerCategory::Moderation,
    label: "User unbanned",
    summary: "Fires when a viewer's ban or timeout is lifted",
    search_text: "twitch unban unbanned moderation pardon",
    icon: "check",
    kind: event_kinds::CHANNEL_UNBAN,
    variables,
    event_role: Some(EventRole::RestrictionChange),
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};
    use rstest::rstest;

    mod arg_stack {
        use super::*;

        fn unban_stack() -> forge_types::ArgStack {
            stack_of(
                &SPEC,
                serde_json::json!({
                    "user": { "id": "777", "login": "viewer_one", "display_name": "ViewerOne" },
                    "moderator": { "login": "mod_jane", "display_name": "ModJane" },
                }),
            )
        }

        #[test]
        fn publishes_user_with_moderator() {
            let (actual, wanted) = published(
                &unban_stack(),
                &[
                    ("user_login", text("viewer_one")),
                    ("user_id", text("777")),
                    ("user_name", text("ViewerOne")),
                    ("moderator_login", text("mod_jane")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[rstest]
        #[case::reason("reason")]
        #[case::banned_at("banned_at")]
        #[case::ends_at("ends_at")]
        fn omits_ban_specific_variable(#[case] name: &str) {
            assert_eq!(unban_stack().get(name), None);
        }
    }
}
