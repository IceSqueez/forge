use super::spec::TwitchTriggerSpec;
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, ActorSlot, CanonicalVariable, TriggerCategory, TriggerVariables,
};
use forge_types::{DeclaredVariable, SynthesisHint, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::vocabulary::fields::ad_break as ad_break_fields;

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), requester_identity)
            .event_specific(
                DeclaredVariable {
                    name: "ad_break.duration_seconds".to_owned(),
                    kind: VariantKind::Int,
                    synthesis: Some(SynthesisHint::BoundedInt { min: 0, max: 180 }),
                },
                |event| {
                    Variant::Int(payload_read::nested_number(
                        event,
                        ad_break_fields::AD_BREAK,
                        ad_break_fields::DURATION_SECONDS,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "ad_break.is_automatic".to_owned(),
                    kind: VariantKind::Bool,
                    synthesis: None,
                },
                |event| {
                    Variant::Bool(payload_read::nested_flag(
                        event,
                        ad_break_fields::AD_BREAK,
                        ad_break_fields::IS_AUTOMATIC,
                    ))
                },
            )
            .event_specific_optional(
                DeclaredVariable {
                    name: "ad_break.started_at".to_owned(),
                    kind: VariantKind::Datetime,
                    synthesis: None,
                },
                |event| {
                    payload_read::nested_timestamp(
                        event,
                        ad_break_fields::AD_BREAK,
                        ad_break_fields::STARTED_AT,
                    )
                },
            )
            .legacy(
                "requester_login",
                CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login),
            ),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::STREAM_AD_BREAK_STARTED,
    category: TriggerCategory::Streams,
    label: "Ad break started",
    summary: "Fires when an ad break begins on the broadcaster's channel",
    search_text: "twitch ad break commercial started begun automatic",
    icon: "broadcast",
    kind: event_kinds::CHANNEL_AD_BREAK_BEGIN,
    variables,
    ..TwitchTriggerSpec::BASE
};

fn requester_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(ad_break_fields::REQUESTER),
        ad_break_fields::REQUESTER_ID,
        ad_break_fields::REQUESTER_LOGIN,
        ad_break_fields::REQUESTER_DISPLAY_NAME,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        fn ad_break_stack() -> forge_types::ArgStack {
            stack_of(
                &SPEC,
                serde_json::json!({
                    "ad_break": { "duration_seconds": 90, "is_automatic": true },
                    "requester": {
                        "id": "1",
                        "login": "broadcaster_one",
                        "display_name": "BroadcasterOne",
                    },
                }),
            )
        }

        #[test]
        fn publishes_requester_as_canonical_actor() {
            let (actual, wanted) = published(
                &ad_break_stack(),
                &[
                    ("user_id", text("1")),
                    ("user_name", text("BroadcasterOne")),
                    ("user_login", text("broadcaster_one")),
                    ("user_platform", text("twitch")),
                    ("requester_login", text("broadcaster_one")),
                ],
            );
            assert_eq!(actual, wanted);
        }

        #[test]
        fn types_duration_as_int_with_automatic_flag() {
            let (actual, wanted) = published(
                &ad_break_stack(),
                &[
                    ("ad_break.duration_seconds", Variant::Int(90)),
                    ("ad_break.is_automatic", Variant::Bool(true)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
