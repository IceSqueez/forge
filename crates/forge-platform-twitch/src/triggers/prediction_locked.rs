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
    Variable::nested_timestamp(
        "prediction.locked_at",
        fields::PREDICTION,
        fields::LOCKED_AT,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::PREDICTION_LOCKED,
    category: TriggerCategory::Predictions,
    label: "Prediction locked",
    summary: "Fires when a prediction is locked and no more points can be placed",
    search_text: "twitch prediction locked closed outcome",
    icon: "chart-bar",
    kind: event_kinds::CHANNEL_PREDICTION_LOCK,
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
        fn publishes_prediction_id_with_title() {
            let stack = stack_of(
                &SPEC,
                serde_json::json!({ "prediction": { "id": "pred-3", "title": "Final score?" } }),
            );
            let (actual, wanted) = published(
                &stack,
                &[
                    ("prediction.id", text("pred-3")),
                    ("prediction.title", text("Final score?")),
                ],
            );
            assert_eq!(actual, wanted);
        }
    }
}
