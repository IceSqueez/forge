use std::collections::BTreeMap;
use std::fmt;

use forge_types::{
    ActionId, EventId, ExecutionContext, ExecutionMetadata, ExecutionOutcome, IntegrationId,
    REDACTION_STAMP, RehearsalKind, SubActionOutcome, SubActionTelemetry, Variant,
    datetime_to_text,
};
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq)]
pub enum DisclosedValue {
    Int(i64),
    Float(f64),
    Bool(bool),
    Datetime(OffsetDateTime),
    Text { chars: usize },
    Array { items: usize },
    Object { entries: usize },
}

impl DisclosedValue {
    fn text(value: &str) -> Self {
        Self::Text {
            chars: value.chars().count(),
        }
    }
}

impl From<&Variant> for DisclosedValue {
    fn from(value: &Variant) -> Self {
        match value {
            Variant::Int(v) => Self::Int(*v),
            Variant::Float(v) => Self::Float(*v),
            Variant::Bool(v) => Self::Bool(*v),
            Variant::Datetime(v) => Self::Datetime(*v),
            Variant::String(v) => Self::text(v),
            Variant::Array(items) => Self::Array { items: items.len() },
            Variant::Object(fields) => Self::Object {
                entries: fields.len(),
            },
        }
    }
}

impl fmt::Display for DisclosedValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Bool(v) => write!(f, "{v}"),
            Self::Datetime(v) => f.write_str(&datetime_to_text(v)),
            Self::Text { chars } => write!(f, "{REDACTION_STAMP} len={chars}>"),
            Self::Array { items } => write!(f, "array({items})"),
            Self::Object { entries } => write!(f, "object({entries})"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DisclosedTrigger {
    Event {
        event_id: EventId,
        trigger_kind: Option<String>,
    },
    QuickAction {
        builtin_id: String,
        label_chars: usize,
    },
    Scheduled {
        event_id: EventId,
        scheduled_run_id: i64,
    },
    Rehearsal {
        event_id: EventId,
        trigger_kind: Option<String>,
        rehearsal: RehearsalKind,
    },
}

impl From<&ExecutionMetadata> for DisclosedTrigger {
    fn from(metadata: &ExecutionMetadata) -> Self {
        match metadata {
            ExecutionMetadata::Trigger {
                event_id,
                trigger_kind,
            } => Self::Event {
                event_id: *event_id,
                trigger_kind: trigger_kind.clone(),
            },
            ExecutionMetadata::QuickAction { builtin_id, label } => Self::QuickAction {
                builtin_id: builtin_id.clone(),
                label_chars: label.chars().count(),
            },
            ExecutionMetadata::Scheduled {
                event_id,
                scheduled_run_id,
                ..
            } => Self::Scheduled {
                event_id: *event_id,
                scheduled_run_id: *scheduled_run_id,
            },
            ExecutionMetadata::Rehearsal {
                event_id,
                trigger_kind,
                rehearsal,
            } => Self::Rehearsal {
                event_id: *event_id,
                trigger_kind: trigger_kind.clone(),
                rehearsal: *rehearsal,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisclosedOutcome {
    Success,
    Failed { reason_chars: usize },
    Cancelled,
}

impl From<&ExecutionOutcome> for DisclosedOutcome {
    fn from(outcome: &ExecutionOutcome) -> Self {
        match outcome {
            ExecutionOutcome::Success => Self::Success,
            ExecutionOutcome::Failed(reason) => Self::Failed {
                reason_chars: reason.code_or_text().chars().count(),
            },
            ExecutionOutcome::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisclosedStepOutcome {
    Success,
    Failed { reason_chars: usize },
    Skipped { reason_chars: usize },
    IntegrationDisabled(IntegrationId),
}

impl From<&SubActionOutcome> for DisclosedStepOutcome {
    fn from(outcome: &SubActionOutcome) -> Self {
        match outcome {
            SubActionOutcome::Success => Self::Success,
            SubActionOutcome::Failed(reason) => Self::Failed {
                reason_chars: reason.code_or_text().chars().count(),
            },
            SubActionOutcome::Skipped(reason) => Self::Skipped {
                reason_chars: reason.code_or_text().chars().count(),
            },
            SubActionOutcome::IntegrationDisabled(integration) => {
                Self::IntegrationDisabled(integration.clone())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisclosedStep {
    pub index: Option<usize>,
    pub kind: String,
    pub duration_ms: u64,
    pub outcome: DisclosedStepOutcome,
    pub args_in: BTreeMap<String, DisclosedValue>,
    pub produced: BTreeMap<String, DisclosedValue>,
}

impl From<&SubActionTelemetry> for DisclosedStep {
    fn from(step: &SubActionTelemetry) -> Self {
        Self {
            index: step.position.top_level(),
            kind: step.kind.clone(),
            duration_ms: step.duration_ms,
            outcome: DisclosedStepOutcome::from(&step.outcome),
            args_in: disclose_rendered(&step.args_in),
            produced: disclose_rendered(&step.produced),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DisclosedRun {
    pub action_id: ActionId,
    pub trigger: DisclosedTrigger,
    pub started_at: OffsetDateTime,
    pub completed_at: Option<OffsetDateTime>,
    pub outcome: DisclosedOutcome,
    pub arguments: BTreeMap<String, DisclosedValue>,
    pub steps: Vec<DisclosedStep>,
}

impl From<&ExecutionContext> for DisclosedRun {
    fn from(ctx: &ExecutionContext) -> Self {
        Self {
            action_id: ctx.action_id,
            trigger: DisclosedTrigger::from(&ctx.metadata),
            started_at: ctx.started_at,
            completed_at: ctx.completed_at,
            outcome: DisclosedOutcome::from(&ctx.outcome),
            arguments: disclose_variants(&ctx.arg_stack_snapshot),
            steps: ctx.telemetry.iter().map(DisclosedStep::from).collect(),
        }
    }
}

fn disclose_variants(values: &BTreeMap<String, Variant>) -> BTreeMap<String, DisclosedValue> {
    values
        .iter()
        .map(|(name, value)| (name.clone(), DisclosedValue::from(value)))
        .collect()
}

fn disclose_rendered(values: &BTreeMap<String, String>) -> BTreeMap<String, DisclosedValue> {
    values
        .iter()
        .map(|(name, value)| (name.clone(), DisclosedValue::text(value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Duration;

    const SENTINEL: &str = "nova_the_viewer";

    fn instant(offset_secs: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_700_000_000).expect("valid timestamp")
            + Duration::seconds(offset_secs)
    }

    fn map(pairs: &[(&str, Variant)]) -> BTreeMap<String, Variant> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    fn rendered(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    use forge_types::StepPosition;

    fn step(index: usize, kind: &str, outcome: SubActionOutcome) -> SubActionTelemetry {
        SubActionTelemetry {
            position: forge_types::StepPosition::TopLevel(index),
            kind: kind.to_owned(),
            started_at: instant(5),
            duration_ms: 42,
            outcome,
            args_in: rendered(&[("message", SENTINEL)]),
            produced: rendered(&[("reply", SENTINEL)]),
        }
    }

    mod disclosed_value {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::cyrillic_string(Variant::String("Привіт".to_owned()), DisclosedValue::Text { chars: 6 })]
        #[case::empty_string(Variant::String(String::new()), DisclosedValue::Text { chars: 0 })]
        #[case::array(
            Variant::Array(vec![Variant::Int(1), Variant::Int(2)]),
            DisclosedValue::Array { items: 2 }
        )]
        #[case::empty_array(Variant::Array(Vec::new()), DisclosedValue::Array { items: 0 })]
        #[case::object(
            Variant::Object(map(&[("a", Variant::Bool(false))])),
            DisclosedValue::Object { entries: 1 }
        )]
        fn sizes_content_bearing_variant(
            #[case] variant: Variant,
            #[case] expected: DisclosedValue,
        ) {
            assert_eq!(DisclosedValue::from(&variant), expected);
        }

        #[test]
        fn hides_nested_string_from_debug_rendering() {
            let deep = Variant::Array(vec![Variant::Object(map(&[(
                "inner",
                Variant::Array(vec![Variant::String(SENTINEL.to_owned())]),
            )]))]);

            let disclosed = DisclosedValue::from(&deep);

            assert!(
                !format!("{disclosed:?}").contains(SENTINEL),
                "the debug rendering leaked a nested string: {disclosed:?}",
            );
        }

        #[test]
        fn displays_nested_container_as_outer_item_count() {
            let deep = Variant::Array(vec![Variant::Object(map(&[(
                "inner",
                Variant::Array(vec![Variant::String(SENTINEL.to_owned())]),
            )]))]);

            assert_eq!(DisclosedValue::from(&deep).to_string(), "array(1)");
        }

        #[test]
        fn datetime_displays_canonical_text() {
            let at = instant(0);

            assert_eq!(
                DisclosedValue::Datetime(at).to_string(),
                datetime_to_text(&at)
            );
        }

        #[rstest]
        #[case::empty("", 0)]
        #[case::ascii("abc", 3)]
        #[case::cyrillic("Привіт", 6)]
        #[case::emoji("🙂🙂", 2)]
        fn text_displays_char_count_behind_shared_stamp(#[case] value: &str, #[case] chars: usize) {
            assert_eq!(
                DisclosedValue::text(value).to_string(),
                format!("{REDACTION_STAMP} len={chars}>"),
            );
        }
    }

    mod disclosed_outcome {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::success(ExecutionOutcome::Success, DisclosedOutcome::Success)]
        #[case::cancelled(ExecutionOutcome::Cancelled, DisclosedOutcome::Cancelled)]
        #[case::failed(
            ExecutionOutcome::Failed(forge_types::VerbatimText::new("Привіт").into()),
            DisclosedOutcome::Failed { reason_chars: 6 }
        )]
        fn reduces_failure_reason_to_char_count(
            #[case] outcome: ExecutionOutcome,
            #[case] expected: DisclosedOutcome,
        ) {
            assert_eq!(DisclosedOutcome::from(&outcome), expected);
        }
    }

    mod disclosed_step_outcome {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::success(SubActionOutcome::Success, DisclosedStepOutcome::Success)]
        #[case::failed(
            SubActionOutcome::Failed(forge_types::VerbatimText::new("Привіт").into()),
            DisclosedStepOutcome::Failed { reason_chars: 6 }
        )]
        #[case::skipped(
            SubActionOutcome::Skipped(forge_types::VerbatimText::new("ab").into()),
            DisclosedStepOutcome::Skipped { reason_chars: 2 }
        )]
        fn reduces_reason_to_char_count(
            #[case] outcome: SubActionOutcome,
            #[case] expected: DisclosedStepOutcome,
        ) {
            assert_eq!(DisclosedStepOutcome::from(&outcome), expected);
        }
    }

    mod disclosed_step {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::top_level_first(StepPosition::TopLevel(0), Some(0))]
        #[case::top_level_seventh(StepPosition::TopLevel(7), Some(7))]
        #[case::nested(StepPosition::Nested, None)]
        fn index_follows_position(#[case] position: StepPosition, #[case] expected: Option<usize>) {
            let disclosed = DisclosedStep::from(&SubActionTelemetry {
                position,
                ..step(0, "core.log", SubActionOutcome::Success)
            });

            assert_eq!(disclosed.index, expected);
        }
    }

    mod disclosed_trigger {
        use super::*;

        #[test]
        fn keeps_event_id_with_trigger_kind() {
            let event_id = EventId::new();

            let triggered = DisclosedTrigger::from(&ExecutionMetadata::Trigger {
                event_id,
                trigger_kind: Some("twitch.chat".to_owned()),
            });

            assert_eq!(
                triggered,
                DisclosedTrigger::Event {
                    event_id,
                    trigger_kind: Some("twitch.chat".to_owned()),
                },
            );
        }

        #[test]
        fn sizes_quick_action_label() {
            let quick = DisclosedTrigger::from(&ExecutionMetadata::QuickAction {
                builtin_id: "twitch".to_owned(),
                label: SENTINEL.to_owned(),
            });

            assert_eq!(
                quick,
                DisclosedTrigger::QuickAction {
                    builtin_id: "twitch".to_owned(),
                    label_chars: SENTINEL.chars().count(),
                },
            );
        }
    }

    fn context_with_sentinels(action_id: ActionId, event_id: EventId) -> ExecutionContext {
        ExecutionContext {
            action_id,
            data_origin: Default::default(),
            metadata: ExecutionMetadata::Trigger {
                event_id,
                trigger_kind: Some("twitch.chat".to_owned()),
            },
            arg_stack_snapshot: map(&[
                ("user", Variant::String(SENTINEL.to_owned())),
                (
                    "payload",
                    Variant::Object(map(&[("nick", Variant::String(SENTINEL.to_owned()))])),
                ),
            ]),
            started_at: instant(0),
            completed_at: Some(instant(3)),
            telemetry: vec![
                step(0, "twitch.send_chat", SubActionOutcome::Success),
                SubActionTelemetry {
                    position: StepPosition::Nested,
                    ..step(
                        0,
                        "core.branch/0/core.log",
                        SubActionOutcome::Failed(forge_types::VerbatimText::new(SENTINEL).into()),
                    )
                },
            ],
            outcome: ExecutionOutcome::Failed(forge_types::VerbatimText::new(SENTINEL).into()),
        }
    }

    mod disclosed_run {
        use super::*;

        #[test]
        fn keeps_reproduction_structure() {
            let action_id = ActionId::new();
            let event_id = EventId::new();

            let run = DisclosedRun::from(&context_with_sentinels(action_id, event_id));

            assert_eq!(run.action_id, action_id);
            assert_eq!(
                run.trigger,
                DisclosedTrigger::Event {
                    event_id,
                    trigger_kind: Some("twitch.chat".to_owned()),
                },
            );
            assert_eq!(run.started_at, instant(0));
            assert_eq!(run.completed_at, Some(instant(3)));
            assert_eq!(
                run.steps
                    .iter()
                    .map(|s| s.kind.as_str())
                    .collect::<Vec<_>>(),
                vec!["twitch.send_chat", "core.branch/0/core.log"],
            );
            assert_eq!(
                run.steps.iter().map(|s| s.duration_ms).collect::<Vec<_>>(),
                vec![42, 42],
            );
            assert_eq!(
                run.arguments.keys().map(String::as_str).collect::<Vec<_>>(),
                vec!["payload", "user"],
            );
        }

        #[test]
        fn carries_no_value_content() {
            let run = DisclosedRun::from(&context_with_sentinels(ActionId::new(), EventId::new()));

            assert!(
                !format!("{run:?}").contains(SENTINEL),
                "a value reached the disclosed run: {run:?}",
            );
        }
    }
}
