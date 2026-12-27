use super::spec::TwitchTriggerSpec;
use crate::vocabulary::trigger_ids;
use crate::vocabulary::{event_kinds, messages};
use forge_events::Event;
use forge_registry::{
    ActorIdentity, ActorRole, CanonicalVariable, FormField, SubActionConfigExt, TriggerCategory,
    TriggerVariables,
};
use forge_types::{DeclaredVariable, SynthesisHint, TriggerConfig, UserText, Variant, VariantKind};

use super::payload_read::{self, twitch_actor};
use crate::collection_keys::REWARD_OPTIONS_KEY;
use crate::vocabulary::fields::channel_points as fields;

fn default_config() -> TriggerConfig {
    let mut cfg = TriggerConfig::new();
    cfg.insert("reward_id".to_owned(), Variant::String(String::new()));
    cfg.insert("reward_title".to_owned(), Variant::String(String::new()));
    cfg
}

fn config_fields() -> Vec<FormField> {
    vec![
        FormField::DynamicSelect {
            key: "reward_id",
            label: "Reward ID (leave blank to match any reward)",
            options_key: REWARD_OPTIONS_KEY,
        },
        FormField::Text {
            key: "reward_title",
            label: "Reward title (used only when Reward ID is blank; leave blank to match any)",
            placeholder: "",
        },
    ]
}

fn condition_display(config: &TriggerConfig) -> UserText {
    let text_of = |key: &str| {
        config
            .get(key)
            .and_then(Variant::as_str)
            .filter(|text| !text.is_empty())
    };
    if let Some(reward_id) = text_of("reward_id") {
        return messages::condition_reward_id(reward_id).into();
    }
    if let Some(reward_title) = text_of("reward_title") {
        return messages::condition_reward(reward_title).into();
    }
    messages::CONDITION_ANY_REWARD.into()
}

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    let reward_id = config.str("reward_id").unwrap_or_default();

    if !reward_id.is_empty() {
        let event_reward_id = event
            .payload
            .get(fields::REWARD)
            .and_then(|r| r.get(fields::REWARD_ID))
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        return event_reward_id == reward_id;
    }

    let reward_title = config.str("reward_title").unwrap_or_default();

    if !reward_title.is_empty() {
        let event_reward_title = event
            .payload
            .get(fields::REWARD)
            .and_then(|r| r.get(fields::REWARD_TITLE))
            .and_then(|v| v.as_str())
            .unwrap_or_default();
        return event_reward_title == reward_title;
    }

    true
}

fn variables() -> Option<TriggerVariables> {
    Some(
        TriggerVariables::new()
            .actor(twitch_actor(ActorRole::Principal), redeemer_identity)
            .message_text(redemption_user_input)
            .event_specific(
                DeclaredVariable {
                    name: "redemption.id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        fields::REDEMPTION,
                        fields::REDEMPTION_ID,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "redemption.status".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        fields::REDEMPTION,
                        fields::REDEMPTION_STATUS,
                    ))
                },
            )
            .event_specific_optional(
                DeclaredVariable {
                    name: "redeemed_at".to_owned(),
                    kind: VariantKind::Datetime,
                    synthesis: None,
                },
                |event| {
                    payload_read::nested_timestamp(event, fields::REDEMPTION, fields::REDEEMED_AT)
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "reward.id".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        fields::REWARD,
                        fields::REWARD_ID,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "reward.title".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        fields::REWARD,
                        fields::REWARD_TITLE,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "reward.cost".to_owned(),
                    kind: VariantKind::Int,
                    synthesis: Some(SynthesisHint::BoundedInt {
                        min: 0,
                        max: super::MAX_SYNTHESIZED_COUNT,
                    }),
                },
                |event| {
                    Variant::Int(payload_read::nested_number(
                        event,
                        fields::REWARD,
                        fields::REWARD_COST,
                    ))
                },
            )
            .event_specific(
                DeclaredVariable {
                    name: "reward.prompt".to_owned(),
                    kind: VariantKind::String,
                    synthesis: None,
                },
                |event| {
                    Variant::String(payload_read::nested_text(
                        event,
                        fields::REWARD,
                        fields::REWARD_PROMPT,
                    ))
                },
            )
            .legacy("user_input", CanonicalVariable::MessageText),
    )
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::CHANNEL_POINTS_REDEMPTION,
    category: TriggerCategory::ChannelPoints,
    label: "Channel Point Redemption",
    summary: "Fires when a viewer redeems a channel point reward",
    search_text: "twitch channel points reward redemption redeem",
    icon: "star",
    kind: event_kinds::CHANNEL_CHANNEL_POINTS_CUSTOM_REWARD_REDEMPTION_ADD,
    variables,
    matches,
    default_config,
    config_fields,
    condition_display,
    ..TwitchTriggerSpec::BASE
};

fn redeemer_identity(event: &Event) -> ActorIdentity {
    payload_read::identity(
        event.payload.get(fields::USER),
        fields::USER_ID,
        fields::USER_LOGIN,
        fields::USER_DISPLAY_NAME,
    )
}

fn redemption_user_input(event: &Event) -> String {
    payload_read::nested_text(event, fields::REDEMPTION, fields::USER_INPUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{config, published, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;

    fn redemption_event() -> Event {
        twitch_event(
            "twitch.channel.channel_points_custom_reward_redemption.add",
            serde_json::json!({
                "redemption": {
                    "id": "redemption-42",
                    "status": "unfulfilled",
                    "user_input": "play my song",
                },
                "user": { "id": "777", "login": "viewer_one", "display_name": "ViewerOne" },
                "reward": {
                    "id": "r1",
                    "title": "Hydrate",
                    "cost": 500,
                    "prompt": "Make the streamer drink water",
                },
            }),
        )
    }

    mod matching {
        use super::*;

        #[rstest]
        #[case::both_blank("", "", true)]
        #[case::id_hit("r1", "", true)]
        #[case::id_miss("rX", "", false)]
        #[case::title_hit_without_id("", "Hydrate", true)]
        #[case::title_miss_without_id("", "Other", false)]
        #[case::id_wins_over_title("r1", "Other", true)]
        fn reward_filter_prefers_id_over_title(
            #[case] reward_id: &str,
            #[case] reward_title: &str,
            #[case] fires: bool,
        ) {
            let cfg = config(&[
                ("reward_id", text(reward_id)),
                ("reward_title", text(reward_title)),
            ]);
            assert_eq!(SPEC.matches_trigger(&cfg, &redemption_event()), fires);
        }
    }

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_redeemer_input_with_reward() {
            let stack = SPEC.build_arg_stack(&redemption_event());
            let (actual, wanted) = published(
                &stack,
                &[
                    ("user_id", text("777")),
                    ("user_name", text("ViewerOne")),
                    ("user_login", text("viewer_one")),
                    ("user_platform", text("twitch")),
                    ("message_text", text("play my song")),
                    ("redemption.id", text("redemption-42")),
                    ("redemption.status", text("unfulfilled")),
                    ("reward.id", text("r1")),
                    ("reward.title", text("Hydrate")),
                    ("reward.prompt", text("Make the streamer drink water")),
                    ("reward.cost", Variant::Int(500)),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
