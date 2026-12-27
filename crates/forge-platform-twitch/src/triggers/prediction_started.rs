use super::families::build_outcomes_variant;
use super::spec::{TwitchTriggerSpec, Variable, table_variables};
use crate::vocabulary::event_kinds;
use crate::vocabulary::trigger_ids;
use forge_registry::TriggerCategory;
use forge_registry::TriggerVariables;
use forge_types::VariantKind;

use crate::vocabulary::fields::prediction as fields;

const VARIABLES: &[Variable] = &[
    Variable::nested_text("prediction.id", fields::PREDICTION, fields::PREDICTION_ID),
    Variable::nested_text(
        "prediction.title",
        fields::PREDICTION,
        fields::PREDICTION_TITLE,
    ),
    Variable::nested_timestamp(
        "prediction.started_at",
        fields::PREDICTION,
        fields::STARTED_AT,
    ),
    Variable::nested_timestamp("prediction.locks_at", fields::PREDICTION, fields::LOCKS_AT),
    Variable::custom(
        "prediction.outcomes",
        VariantKind::Array,
        build_outcomes_variant,
    ),
];

fn variables() -> Option<TriggerVariables> {
    Some(table_variables(VARIABLES))
}

pub(super) const SPEC: TwitchTriggerSpec = TwitchTriggerSpec {
    id: trigger_ids::PREDICTION_STARTED,
    category: TriggerCategory::Predictions,
    label: "Prediction started",
    summary: "Fires when a prediction begins on the broadcaster's channel",
    search_text: "twitch prediction started begin outcome",
    icon: "chart-bar",
    kind: event_kinds::CHANNEL_PREDICTION_BEGIN,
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
