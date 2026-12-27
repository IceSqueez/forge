use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;

use crate::vocabulary::fields::prediction as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("prediction.id", fields::PREDICTION, fields::PREDICTION_ID),
    Variable::nested_text(
        "prediction.title",
        fields::PREDICTION,
        fields::PREDICTION_TITLE,
    ),
    Variable::nested_text(
        "prediction.winning_outcome_id",
        fields::PREDICTION,
        fields::WINNING_OUTCOME_ID,
    ),
    Variable::nested_text("prediction.status", fields::PREDICTION, fields::STATUS),
    Variable::nested_timestamp("prediction.ended_at", fields::PREDICTION, fields::ENDED_AT),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::PREDICTION_ENDED,
    category: TriggerCategory::Predictions,
    label: "Prediction ended",
    summary: "Fires when a prediction resolves or is canceled",
    search_text: "twitch prediction ended resolved canceled winner outcome",
    icon: "chart-bar",
    kind: event_kinds::CHANNEL_PREDICTION_END,
    variables,
    ..TwitchTriggerSpec::BASE
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::triggers::test_fixtures::{published, stack_of, text};

    mod arg_stack {
        use super::*;

        #[test]
        fn publishes_winning_outcome_with_status() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({
                    "prediction": {
                        "id": "pred-4",
                        "title": "Who wins?",
                        "winning_outcome_id": "outcome-42",
                        "status": "resolved",
                    },
                }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("prediction.winning_outcome_id", text("outcome-42")),
                    ("prediction.status", text("resolved")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
