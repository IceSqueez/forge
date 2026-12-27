use forge_events::Event;
use forge_registry::TriggerVariables;
use forge_types::Variant;

use super::spec::{Variable, table_variables};
use crate::vocabulary::fields::charity as charity_fields;
use crate::vocabulary::fields::poll as fields;
use crate::vocabulary::fields::prediction as prediction_fields;
use crate::vocabulary::fields::reward as reward_fields;

const CHARITY: &[Variable] = &[
    Variable::nested_text(
        "charity.id",
        charity_fields::CHARITY,
        charity_fields::CHARITY_ID,
    ),
    Variable::nested_text(
        "charity.name",
        charity_fields::CHARITY,
        charity_fields::CHARITY_NAME,
    ),
    Variable::nested_int(
        "charity.current_amount_cents",
        charity_fields::CHARITY,
        charity_fields::CURRENT_AMOUNT_CENTS,
    )
    .bounded(0, super::MAX_SYNTHESIZED_COUNT),
    Variable::nested_int(
        "charity.target_amount_cents",
        charity_fields::CHARITY,
        charity_fields::TARGET_AMOUNT_CENTS,
    )
    .bounded(0, super::MAX_SYNTHESIZED_COUNT),
    Variable::nested_text(
        "charity.currency_code",
        charity_fields::CHARITY,
        charity_fields::CURRENCY_CODE,
    ),
    Variable::nested_int(
        "charity.decimal_places",
        charity_fields::CHARITY,
        charity_fields::DECIMAL_PLACES,
    )
    .bounded(0, 3),
];

pub(super) fn charity_variables() -> Option<TriggerVariables> {
    Some(table_variables(CHARITY))
}

pub(super) fn build_choices_variant(event: &Event) -> Variant {
    let choices = event
        .payload
        .get(fields::CHOICES)
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    Variant::Array(
        choices
            .iter()
            .map(|choice| {
                let mut obj = std::collections::BTreeMap::new();
                obj.insert(
                    "id".to_owned(),
                    Variant::String(
                        choice
                            .get(fields::CHOICE_ID)
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_owned(),
                    ),
                );
                obj.insert(
                    "title".to_owned(),
                    Variant::String(
                        choice
                            .get(fields::CHOICE_TITLE)
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_owned(),
                    ),
                );
                obj.insert(
                    "votes".to_owned(),
                    Variant::Int(
                        choice
                            .get(fields::CHOICE_VOTES)
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0),
                    ),
                );
                Variant::Object(obj)
            })
            .collect(),
    )
}

pub(super) fn build_outcomes_variant(event: &Event) -> Variant {
    let outcomes = event
        .payload
        .get(prediction_fields::OUTCOMES)
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    Variant::Array(
        outcomes
            .iter()
            .map(|outcome| {
                let mut obj = std::collections::BTreeMap::new();
                obj.insert(
                    "id".to_owned(),
                    Variant::String(
                        outcome
                            .get(prediction_fields::OUTCOME_ID)
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_owned(),
                    ),
                );
                obj.insert(
                    "title".to_owned(),
                    Variant::String(
                        outcome
                            .get(prediction_fields::OUTCOME_TITLE)
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_owned(),
                    ),
                );
                obj.insert(
                    "color".to_owned(),
                    Variant::String(
                        outcome
                            .get(prediction_fields::OUTCOME_COLOR)
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_owned(),
                    ),
                );
                obj.insert(
                    "users".to_owned(),
                    Variant::Int(
                        outcome
                            .get(prediction_fields::OUTCOME_USERS)
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0),
                    ),
                );
                obj.insert(
                    "channel_points".to_owned(),
                    Variant::Int(
                        outcome
                            .get(prediction_fields::OUTCOME_CHANNEL_POINTS)
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0),
                    ),
                );
                Variant::Object(obj)
            })
            .collect(),
    )
}

const REWARD: &[Variable] = &[
    Variable::nested_text("reward.id", reward_fields::REWARD, reward_fields::REWARD_ID),
    Variable::nested_text(
        "reward.title",
        reward_fields::REWARD,
        reward_fields::REWARD_TITLE,
    ),
    Variable::nested_int(
        "reward.cost",
        reward_fields::REWARD,
        reward_fields::REWARD_COST,
    )
    .bounded(0, super::MAX_SYNTHESIZED_COUNT),
    Variable::nested_text(
        "reward.prompt",
        reward_fields::REWARD,
        reward_fields::REWARD_PROMPT,
    ),
    Variable::nested_flag(
        "reward.is_enabled",
        reward_fields::REWARD,
        reward_fields::REWARD_IS_ENABLED,
    ),
];

pub(super) fn reward_variables() -> Option<TriggerVariables> {
    Some(table_variables(REWARD))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text, twitch_event};
    use forge_registry::TriggerKindDescriptor;
    use rstest::rstest;
    use std::collections::BTreeMap;

    #[rstest]
    #[case::moderator_added(&crate::triggers::moderator_added::SPEC)]
    #[case::moderator_removed(&crate::triggers::moderator_removed::SPEC)]
    #[case::vip_added(&crate::triggers::vip_added::SPEC)]
    #[case::vip_removed(&crate::triggers::vip_removed::SPEC)]
    #[case::warning_acknowledged(&crate::triggers::warning_acknowledged::SPEC)]
    fn user_block_publishes_nested_user(#[case] descriptor: &dyn TriggerKindDescriptor) {
        let stack = stack_of(
            descriptor,
            serde_json::json!({
                "user": { "id": "777", "login": "viewer_one", "display_name": "ViewerOne" },
            }),
        );
        let (actual, wanted) = published(
            &stack,
            &[
                ("user_id", text("777")),
                ("user_login", text("viewer_one")),
                ("user_name", text("ViewerOne")),
            ],
        );
        assert_eq!(actual, wanted);
    }

    #[rstest]
    #[case::chat_cleared(&crate::triggers::chat_cleared::SPEC)]
    #[case::stream_offline(&crate::triggers::stream_offline::SPEC)]
    fn broadcaster_block_publishes_nested_broadcaster(
        #[case] descriptor: &dyn TriggerKindDescriptor,
    ) {
        let stack = stack_of(
            descriptor,
            serde_json::json!({ "broadcaster": { "id": "100", "login": "host_channel" } }),
        );
        let (actual, wanted) = published(
            &stack,
            &[
                ("broadcaster_login", text("host_channel")),
                ("broadcaster_id", text("100")),
            ],
        );
        assert_eq!(actual, wanted);
    }

    #[rstest]
    #[case::added(&crate::triggers::reward_added::SPEC)]
    #[case::removed(&crate::triggers::reward_removed::SPEC)]
    #[case::updated(&crate::triggers::reward_updated::SPEC)]
    fn reward_block_publishes_typed_reward(#[case] descriptor: &dyn TriggerKindDescriptor) {
        let stack = stack_of(
            descriptor,
            serde_json::json!({
                "reward": {
                    "id": "reward-7",
                    "title": "Hydrate",
                    "cost": 500,
                    "prompt": "Make the streamer drink water",
                    "is_enabled": true,
                },
            }),
        );
        let (actual, wanted) = published(
            &stack,
            &[
                ("reward.id", text("reward-7")),
                ("reward.title", text("Hydrate")),
                ("reward.cost", Variant::Int(500)),
                ("reward.prompt", text("Make the streamer drink water")),
                ("reward.is_enabled", Variant::Bool(true)),
            ],
        );
        assert_eq!(actual, wanted);
    }

    #[rstest]
    #[case::began(&crate::triggers::shared_chat_session_began::SPEC)]
    #[case::updated(&crate::triggers::shared_chat_session_updated::SPEC)]
    #[case::ended(&crate::triggers::shared_chat_session_ended::SPEC)]
    fn shared_chat_session_publishes_session_and_host(
        #[case] descriptor: &dyn TriggerKindDescriptor,
    ) {
        let stack = stack_of(
            descriptor,
            serde_json::json!({
                "shared_chat": { "session_id": "sess-abc" },
                "host": { "id": "100", "login": "host_chan", "display_name": "Host" },
            }),
        );
        let (actual, wanted) = published(
            &stack,
            &[
                ("shared_chat.session_id", text("sess-abc")),
                ("host_login", text("host_chan")),
                ("host_id", text("100")),
            ],
        );
        assert_eq!(actual, wanted);
    }

    #[rstest]
    #[case::started(&crate::triggers::shield_mode_started::SPEC)]
    #[case::ended(&crate::triggers::shield_mode_ended::SPEC)]
    fn shield_mode_publishes_moderator(#[case] descriptor: &dyn TriggerKindDescriptor) {
        let stack = stack_of(
            descriptor,
            serde_json::json!({
                "moderator": { "id": "42", "login": "mod_jane", "display_name": "ModJane" },
            }),
        );
        let (actual, wanted) = published(
            &stack,
            &[
                ("moderator_login", text("mod_jane")),
                ("moderator_id", text("42")),
            ],
        );
        assert_eq!(actual, wanted);
    }

    #[rstest]
    #[case::subscriber(&crate::triggers::support_subscriber::SPEC)]
    #[case::resubscriber(&crate::triggers::support_resubscriber::SPEC)]
    fn subscription_publishes_prime_flag(#[case] descriptor: &dyn TriggerKindDescriptor) {
        let stack = stack_of(descriptor, serde_json::json!({ "is_prime": true }));
        assert_eq!(stack.get("sub_is_prime"), Some(&Variant::Bool(true)));
    }

    mod choices {
        use super::*;

        #[test]
        fn keep_wire_order_with_every_field() {
            let event = twitch_event(
                "twitch.channel.poll.progress",
                serde_json::json!({
                    "choices": [
                        { "id": "c-2", "title": "No", "votes": 7 },
                        { "id": "c-1", "title": "Yes", "votes": 3 },
                    ],
                }),
            );
            let row = |id: &str, title: &str, votes: i64| {
                Variant::Object(BTreeMap::from([
                    ("id".to_owned(), text(id)),
                    ("title".to_owned(), text(title)),
                    ("votes".to_owned(), Variant::Int(votes)),
                ]))
            };
            assert_eq!(
                build_choices_variant(&event),
                Variant::Array(vec![row("c-2", "No", 7), row("c-1", "Yes", 3)])
            );
        }
    }

    mod outcomes {
        use super::*;

        fn outcome_row(id: &str, title: &str, color: &str, users: i64, points: i64) -> Variant {
            Variant::Object(BTreeMap::from([
                ("id".to_owned(), text(id)),
                ("title".to_owned(), text(title)),
                ("color".to_owned(), text(color)),
                ("users".to_owned(), Variant::Int(users)),
                ("channel_points".to_owned(), Variant::Int(points)),
            ]))
        }

        fn event_with(payload: serde_json::Value) -> Event {
            twitch_event("twitch.channel.prediction.begin", payload)
        }

        #[test]
        fn keep_wire_order_with_every_field() {
            let event = event_with(serde_json::json!({ "outcomes": [
                {"id": "o-2", "title": "No", "color": "pink", "users": 7, "channel_points": 900},
                {"id": "o-1", "title": "Yes", "color": "blue", "users": 3, "channel_points": 40},
            ]}));

            assert_eq!(
                build_outcomes_variant(&event),
                Variant::Array(vec![
                    outcome_row("o-2", "No", "pink", 7, 900),
                    outcome_row("o-1", "Yes", "blue", 3, 40),
                ])
            );
        }

        #[test]
        fn read_missing_fields_as_blank_with_zero_counts() {
            let event = event_with(serde_json::json!({ "outcomes": [
                {"id": "o-1", "users": null, "channel_points": "many"},
            ]}));

            assert_eq!(
                build_outcomes_variant(&event),
                Variant::Array(vec![outcome_row("o-1", "", "", 0, 0)])
            );
        }

        #[rstest]
        #[case::absent(serde_json::json!({}))]
        #[case::not_array(serde_json::json!({ "outcomes": "none" }))]
        fn are_empty_without_outcome_list(#[case] payload: serde_json::Value) {
            assert_eq!(
                build_outcomes_variant(&event_with(payload)),
                Variant::Array(Vec::new())
            );
        }

        #[rstest]
        #[case::started(&crate::triggers::prediction_started::SPEC)]
        #[case::progress(&crate::triggers::prediction_progress::SPEC)]
        fn publish_on_prediction_trigger(#[case] descriptor: &dyn TriggerKindDescriptor) {
            let stack = stack_of(
                descriptor,
                serde_json::json!({ "outcomes": [
                    {"id": "o-1", "title": "Yes", "color": "blue", "users": 1, "channel_points": 2},
                ]}),
            );

            assert_eq!(
                stack.get("prediction.outcomes"),
                Some(&Variant::Array(vec![outcome_row(
                    "o-1", "Yes", "blue", 1, 2
                )]))
            );
        }
    }
}
