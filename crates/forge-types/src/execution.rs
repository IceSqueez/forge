use crate::data_origin::DataOrigin;
use crate::date_pattern::{NamesLanguage, render_inline_pattern};
use crate::ids::{ActionId, EventId};
use crate::integration::IntegrationId;
use crate::message::{
    INTEGRATION_DISABLED, MessageRef, UserText, VerbatimText, WHISPERS_UNSUPPORTED,
};
use crate::redaction::RedactedText;
use crate::template::{TemplatePiece, TemplatePieces};
use crate::variant::Variant;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExecutionOutcome {
    Success,
    Failed(UserText),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubActionOutcome {
    Success,
    Failed(UserText),
    Skipped(UserText),
    IntegrationDisabled(IntegrationId),
}

pub fn whispers_unsupported_message(target: &str) -> MessageRef {
    MessageRef::new(WHISPERS_UNSUPPORTED).with_arg("target", VerbatimText::new(target))
}

pub fn integration_disabled_message(integration: &IntegrationId) -> MessageRef {
    MessageRef::new(INTEGRATION_DISABLED).with_arg("integration", integration.clone())
}

impl SubActionOutcome {
    pub fn failure_reason(&self) -> Option<UserText> {
        match self {
            Self::Failed(reason) => Some(reason.clone()),
            Self::IntegrationDisabled(integration) => {
                Some(integration_disabled_message(integration).into())
            }
            Self::Success | Self::Skipped(_) => None,
        }
    }

    pub fn is_failure(&self) -> bool {
        matches!(self, Self::Failed(_) | Self::IntegrationDisabled(_))
    }
}

const RELEASED_NESTED_INDEX: usize = usize::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Option<usize>", into = "Option<usize>")]
pub enum StepPosition {
    TopLevel(usize),
    Nested,
}

impl StepPosition {
    pub fn top_level(self) -> Option<usize> {
        match self {
            Self::TopLevel(index) => Some(index),
            Self::Nested => None,
        }
    }
}

impl From<Option<usize>> for StepPosition {
    fn from(index: Option<usize>) -> Self {
        index
            .filter(|index| *index != RELEASED_NESTED_INDEX)
            .map_or(Self::Nested, Self::TopLevel)
    }
}

impl From<StepPosition> for Option<usize> {
    fn from(position: StepPosition) -> Self {
        position.top_level()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubActionTelemetry {
    #[serde(rename = "index")]
    pub position: StepPosition,
    pub kind: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    pub duration_ms: u64,
    pub outcome: SubActionOutcome,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub args_in: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub produced: BTreeMap<String, String>,
}

struct RedactedValues<'a>(&'a BTreeMap<String, String>);

impl fmt::Debug for RedactedValues<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map()
            .entries(
                self.0
                    .iter()
                    .map(|(key, value)| (key, RedactedText::new(value))),
            )
            .finish()
    }
}

impl fmt::Debug for SubActionTelemetry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SubActionTelemetry")
            .field("position", &self.position)
            .field("kind", &self.kind)
            .field("started_at", &self.started_at)
            .field("duration_ms", &self.duration_ms)
            .field("outcome", &self.outcome)
            .field("args_in", &RedactedValues(&self.args_in))
            .field("produced", &RedactedValues(&self.produced))
            .finish()
    }
}

impl SubActionTelemetry {
    pub fn is_nested(&self) -> bool {
        self.position == StepPosition::Nested
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExecutionMetadata {
    Trigger {
        event_id: EventId,
        #[serde(default)]
        trigger_kind: Option<String>,
    },
    QuickAction {
        builtin_id: String,
        label: String,
    },
    Scheduled {
        event_id: EventId,
        scheduled_run_id: i64,
        #[serde(default)]
        scheduled_by_action: Option<ActionId>,
        #[serde(default)]
        scheduled_by_run: Option<EventId>,
    },
    Rehearsal {
        event_id: EventId,
        #[serde(default)]
        trigger_kind: Option<String>,
        rehearsal: RehearsalKind,
    },
}

impl ExecutionMetadata {
    pub fn is_rehearsal(&self) -> bool {
        matches!(self, Self::Rehearsal { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RehearsalKind {
    TestRun,
    Replay,
}

pub const COMMAND_NAME_VARIABLE: &str = "command_name";
pub const COMMAND_ARGS_VARIABLE: &str = "command.args";
pub const COMMAND_TAIL_VARIABLE: &str = "command.tail";

#[derive(Clone, Default)]
pub struct ArgStack {
    values: BTreeMap<String, Variant>,
    names_language: NamesLanguage,
}

impl fmt::Debug for ArgStack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.values.keys()).finish()
    }
}

impl ArgStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_names_language(mut self, names_language: NamesLanguage) -> Self {
        self.names_language = names_language;
        self
    }

    pub fn names_language(&self) -> NamesLanguage {
        self.names_language
    }

    pub fn get(&self, key: &str) -> Option<&Variant> {
        self.values.get(key)
    }

    pub fn snapshot(&self) -> BTreeMap<String, Variant> {
        self.values.clone()
    }

    pub fn set(mut self, key: String, value: Variant) -> Self {
        self.values.insert(key, value);
        self
    }

    pub fn resolve(&self, key: &str) -> Option<&Variant> {
        if let Some(exact) = self.values.get(key) {
            return Some(exact);
        }
        key.match_indices('.')
            .find_map(|(dot, _)| walk_path(self.values.get(&key[..dot])?, &key[dot + 1..]))
    }

    pub fn interpolate(&self, template: &str) -> String {
        let mut result = String::with_capacity(template.len());
        for piece in TemplatePieces::new(template) {
            match piece {
                TemplatePiece::Literal(text) => result.push_str(text),
                TemplatePiece::Reference { name, format, raw } => match self.resolve(name) {
                    Some(value) => {
                        result.push_str(&render_reference(value, format, self.names_language));
                    }
                    None => result.push_str(raw),
                },
            }
        }
        result
    }
}

fn walk_path<'v>(root: &'v Variant, path: &str) -> Option<&'v Variant> {
    let mut current = root;
    for segment in path.split('.') {
        current = match current {
            Variant::Object(fields) => fields.get(segment)?,
            Variant::Array(items) => items.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(current)
}

fn render_reference(value: &Variant, format: Option<&str>, language: NamesLanguage) -> String {
    match (value, format) {
        (Variant::Datetime(at), Some(pattern)) => render_inline_pattern(*at, pattern, language),
        _ => value.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionContext {
    pub action_id: ActionId,
    pub metadata: ExecutionMetadata,
    pub arg_stack_snapshot: BTreeMap<String, Variant>,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub completed_at: Option<OffsetDateTime>,
    pub telemetry: Vec<SubActionTelemetry>,
    pub outcome: ExecutionOutcome,
    #[serde(default)]
    pub data_origin: DataOrigin,
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::*;
    use crate::ids::{ActionId, EventId};
    use crate::message::MessageArg;
    use crate::template::normalize_var_name;
    use crate::variant::Variant;

    fn stack_with(pairs: &[(&str, Variant)]) -> ArgStack {
        let mut s = ArgStack::new();
        for (k, v) in pairs {
            s = s.set(k.to_string(), v.clone());
        }
        s
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_string())
    }

    fn object(fields: &[(&str, Variant)]) -> Variant {
        Variant::Object(
            fields
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
        )
    }

    fn mid_year_noon() -> OffsetDateTime {
        time::Date::from_calendar_date(2026, time::Month::July, 1)
            .unwrap()
            .with_hms(12, 0, 0)
            .unwrap()
            .assume_utc()
    }

    mod step_position {
        use super::*;

        #[rstest]
        #[case::top_level("3", StepPosition::TopLevel(3))]
        #[case::null("null", StepPosition::Nested)]
        #[case::released_index("18446744073709551615", StepPosition::Nested)]
        fn decodes_stored_position(#[case] stored: &str, #[case] expected: StepPosition) {
            assert_eq!(
                serde_json::from_str::<StepPosition>(stored).unwrap(),
                expected
            );
        }

        #[test]
        fn top_level_position_is_written_as_its_index() {
            assert_eq!(
                serde_json::to_string(&StepPosition::TopLevel(3)).unwrap(),
                "3"
            );
        }

        #[test]
        fn nested_position_is_written_as_null() {
            assert_eq!(
                serde_json::to_string(&StepPosition::Nested).unwrap(),
                "null"
            );
        }
    }

    mod resolve {
        use super::*;

        fn command_stack() -> ArgStack {
            stack_with(&[
                (
                    "command.args",
                    Variant::Array(vec![text("alice"), text("bob")]),
                ),
                ("command.tail", text("alice bob")),
            ])
        }

        #[rstest]
        #[case::first_item("%command.args.0%", "alice")]
        #[case::second_item("%command.args.1%", "bob")]
        #[case::flat_sibling("%command.tail%", "alice bob")]
        fn dotted_flat_key_answers_positional_reference(
            #[case] template: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(command_stack().interpolate(template), expected);
        }

        #[rstest]
        #[case::past_end("%command.args.2%")]
        #[case::negative("%command.args.-1%")]
        #[case::non_numeric("%command.args.first%")]
        #[case::index_into_string("%command.tail.0%")]
        #[case::empty_segment("%command.args.%")]
        fn keeps_unresolvable_index_verbatim(#[case] template: &str) {
            assert_eq!(command_stack().interpolate(template), template);
        }

        #[test]
        fn walks_nested_values_below_dotted_flat_key() {
            let stack = stack_with(&[(
                "command.args",
                Variant::Array(vec![object(&[("name", text("alice"))])]),
            )]);
            assert_eq!(stack.resolve("command.args.0.name"), Some(&text("alice")));
        }

        #[test]
        fn returns_none_for_missing_field_below_dotted_flat_key() {
            let stack = stack_with(&[(
                "command.args",
                Variant::Array(vec![object(&[("name", text("alice"))])]),
            )]);
            assert_eq!(stack.resolve("command.args.0.age"), None);
        }

        fn shorter_root() -> Variant {
            object(&[("b", object(&[("c", text("from a"))]))])
        }

        fn longer_root() -> Variant {
            object(&[("c", text("from a.b"))])
        }

        #[rstest]
        #[case::both_roots_resolve(
            stack_with(&[("a", shorter_root()), ("a.b", longer_root())]),
            "from a"
        )]
        #[case::shorter_root_misses_key(
            stack_with(&[("a", object(&[("other", text("unused"))])), ("a.b", longer_root())]),
            "from a.b"
        )]
        #[case::shorter_root_holds_scalar_mid_path(
            stack_with(&[("a", object(&[("b", text("scalar"))])), ("a.b", longer_root())]),
            "from a.b"
        )]
        #[case::exact_flat_key_outranks_every_path(
            stack_with(&[("a", shorter_root()), ("a.b", longer_root()), ("a.b.c", text("exact"))]),
            "exact"
        )]
        fn shortest_resolving_prefix_wins(#[case] stack: ArgStack, #[case] expected: &str) {
            assert_eq!(stack.resolve("a.b.c"), Some(&text(expected)));
        }
    }

    mod interpolate {
        use super::*;

        #[rstest]
        #[case::empty("", "")]
        #[case::no_tokens("no substitutions here", "no substitutions here")]
        #[case::lone_token("%first%", "Hello")]
        #[case::token_inside_text("say %first%, then stop", "say Hello, then stop")]
        #[case::two_tokens("%first% %second%", "Hello World")]
        #[case::adjacent_tokens("%first%%second%", "HelloWorld")]
        #[case::int_value("%count% times", "3 times")]
        #[case::trailing_percent("100%", "100%")]
        fn substitutes_known_tokens_leaving_surrounding_text(
            #[case] template: &str,
            #[case] expected: &str,
        ) {
            let stack = stack_with(&[
                ("first", text("Hello")),
                ("second", text("World")),
                ("count", Variant::Int(3)),
            ]);
            assert_eq!(stack.interpolate(template), expected);
        }

        #[rstest]
        #[case::unknown_token("%missing%", "%missing%")]
        #[case::unterminated_tail("start %missing", "start %missing")]
        #[case::lone_percent("%", "%")]
        #[case::closed_token_before_unterminated_tail(
            "%known% then %dangling",
            "value then %dangling"
        )]
        fn reprints_unresolvable_text_verbatim(#[case] template: &str, #[case] expected: &str) {
            let stack = stack_with(&[("known", text("value"))]);
            assert_eq!(stack.interpolate(template), expected);
        }

        #[test]
        fn never_rescans_substituted_value() {
            let stack = stack_with(&[("known", text("value")), ("recursive", text("%known%"))]);
            assert_eq!(stack.interpolate("%recursive%"), "%known%");
        }

        #[rstest]
        #[case::percent_sign_after_token("%user% gets 50% off", "alice gets 50% off")]
        #[case::percent_sign_before_token("50%%user%", "50%alice")]
        #[case::space_after_percent_sign("Discount 50% for %user%!", "Discount 50% for alice!")]
        #[case::percent_sign_then_text_then_token("50% the prize %user%", "50% the prize alice")]
        #[case::invalid_name_before_token("%a$b%user%", "%a$balice")]
        #[case::adjacent_tokens("%user%%count%", "alice3")]
        #[case::cyrillic_name("%користувач%!", "Оля!")]
        fn resumes_after_percent_opening_no_valid_name(
            #[case] template: &str,
            #[case] expected: &str,
        ) {
            let stack = stack_with(&[
                ("user", text("alice")),
                ("count", Variant::Int(3)),
                ("користувач", text("Оля")),
            ]);
            assert_eq!(stack.interpolate(template), expected);
        }

        #[test]
        fn ignores_format_on_values_that_are_not_datetimes() {
            let stack = stack_with(&[("name", text("alice")), ("count", Variant::Int(5))]);
            assert_eq!(stack.interpolate("%name:HH% %count:yyyy%"), "alice 5");
        }

        #[rstest]
        #[case::unsupported_letter("%at:qqq%")]
        #[case::empty_format("%at:%")]
        #[case::dot_net_spelling("%at:dddd%")]
        fn renders_datetime_with_invalid_format_in_canonical_form(#[case] template: &str) {
            let at = mid_year_noon();
            let stack = stack_with(&[("at", Variant::Datetime(at))]);
            assert_eq!(stack.interpolate(template), crate::datetime_to_text(&at));
        }

        #[test]
        fn reprints_formatted_token_for_missing_variable_verbatim() {
            let stack = stack_with(&[("at", Variant::Datetime(mid_year_noon()))]);
            assert_eq!(
                stack.interpolate("at %gone:HH:mm% then"),
                "at %gone:HH:mm% then"
            );
        }

        #[test]
        fn formats_datetime_reached_through_nested_path() {
            let stack =
                stack_with(&[("obj", object(&[("at", Variant::Datetime(mid_year_noon()))]))]);
            assert_eq!(stack.interpolate("%obj.at:yyyy/MM%"), "2026/07");
        }

        #[rstest]
        #[case::dotted_name("%regex.matched%")]
        #[case::dashed_name("  a-b  ")]
        #[case::cyrillic_name("%\u{434}\u{43e}\u{43d}\u{430}\u{442}%")]
        #[case::cjk_and_hangul_name("\u{540d}\u{524d}.\u{ad6d}")]
        #[case::trailing_dot("trailing.")]
        fn reads_back_every_name_normalize_accepts(#[case] raw: &str) {
            let name = normalize_var_name(raw).unwrap();
            let stack = stack_with(&[(name.as_str(), text("stored"))]);
            assert_eq!(stack.interpolate(&format!("<%{name}%>")), "<stored>");
        }
    }

    #[test]
    fn snapshot_holds_every_set_value() {
        let stack = stack_with(&[("x", Variant::Int(1)), ("y", text("two"))]);
        assert_eq!(
            stack.snapshot(),
            BTreeMap::from([
                ("x".to_string(), Variant::Int(1)),
                ("y".to_string(), text("two")),
            ])
        );
    }

    #[rstest]
    #[case::trigger(
        ExecutionMetadata::Trigger { event_id: EventId::new(), trigger_kind: None },
        false
    )]
    #[case::quick_action(
        ExecutionMetadata::QuickAction { builtin_id: "obs".to_string(), label: "x".to_string() },
        false
    )]
    #[case::rehearsal(
        ExecutionMetadata::Rehearsal {
            event_id: EventId::new(),
            trigger_kind: None,
            rehearsal: RehearsalKind::Replay,
        },
        true
    )]
    fn is_rehearsal_only_for_rehearsal_metadata(
        #[case] metadata: ExecutionMetadata,
        #[case] expected: bool,
    ) {
        assert_eq!(metadata.is_rehearsal(), expected);
    }

    #[test]
    fn chained_sets_keep_every_earlier_key() {
        let stack = ArgStack::new()
            .set("x".to_string(), Variant::Int(1))
            .set("y".to_string(), Variant::Int(2));
        assert_eq!(
            (stack.get("x"), stack.get("y")),
            (Some(&Variant::Int(1)), Some(&Variant::Int(2)))
        );
    }

    mod execution_context {
        use super::*;

        #[test]
        fn reads_missing_data_origin_as_unattributed() {
            let ctx = ExecutionContext {
                action_id: ActionId::new(),
                metadata: ExecutionMetadata::Trigger {
                    event_id: EventId::new(),
                    trigger_kind: None,
                },
                arg_stack_snapshot: BTreeMap::new(),
                started_at: OffsetDateTime::UNIX_EPOCH,
                completed_at: None,
                telemetry: vec![],
                outcome: ExecutionOutcome::Success,
                data_origin: DataOrigin::Local,
            };
            let mut stored = serde_json::to_value(&ctx).unwrap();
            stored.as_object_mut().unwrap().remove("data_origin");

            let back: ExecutionContext = serde_json::from_value(stored).unwrap();

            assert_eq!(back.data_origin, DataOrigin::Unattributed);
        }
    }

    mod sub_action_outcome {
        use super::*;

        fn twitch() -> IntegrationId {
            IntegrationId::from_static("twitch")
        }

        #[rstest]
        #[case::success(SubActionOutcome::Success, None)]
        #[case::failed(
            SubActionOutcome::Failed(VerbatimText::new("timeout").into()),
            Some(VerbatimText::new("timeout").into())
        )]
        #[case::skipped(SubActionOutcome::Skipped(VerbatimText::new("disabled").into()), None)]
        #[case::integration_disabled(
            SubActionOutcome::IntegrationDisabled(twitch()),
            Some(UserText::from(integration_disabled_message(&twitch())))
        )]
        fn failure_reason_reports_reason_of_failures_only(
            #[case] outcome: SubActionOutcome,
            #[case] expected: Option<UserText>,
        ) {
            assert_eq!(outcome.failure_reason(), expected);
        }

        #[rstest]
        #[case::success(SubActionOutcome::Success, false)]
        #[case::failed(SubActionOutcome::Failed(VerbatimText::new("timeout").into()), true)]
        #[case::skipped(SubActionOutcome::Skipped(VerbatimText::new("disabled").into()), false)]
        #[case::integration_disabled(SubActionOutcome::IntegrationDisabled(twitch()), true)]
        fn is_failure_counts_disabled_integration_but_not_skip(
            #[case] outcome: SubActionOutcome,
            #[case] expected: bool,
        ) {
            assert_eq!(outcome.is_failure(), expected);
        }

        #[test]
        fn integration_disabled_message_names_integration() {
            assert_eq!(
                integration_disabled_message(&twitch()).arg("integration"),
                Some(&MessageArg::Integration(twitch()))
            );
        }
    }

    mod sub_action_telemetry {
        use super::*;

        fn carrying_interpolated_text() -> SubActionTelemetry {
            SubActionTelemetry {
                position: StepPosition::TopLevel(0),
                kind: "SendChat".to_string(),
                started_at: OffsetDateTime::UNIX_EPOCH,
                duration_ms: 5,
                outcome: SubActionOutcome::Success,
                args_in: BTreeMap::from([("message".to_string(), "SENTINEL_BODY".to_string())]),
                produced: BTreeMap::from([("reply".to_string(), "SENTINEL_REPLY".to_string())]),
            }
        }

        #[rstest]
        #[case::args_in_key("message")]
        #[case::produced_key("reply")]
        #[case::kind("SendChat")]
        #[case::duration("duration_ms: 5")]
        fn debug_keeps_non_sensitive_field(#[case] verbatim: &str) {
            assert!(format!("{:?}", carrying_interpolated_text()).contains(verbatim));
        }

        #[rstest]
        #[case::top_level(StepPosition::TopLevel(0), false)]
        #[case::nested(StepPosition::Nested, true)]
        fn is_nested_only_for_nested_position(
            #[case] position: StepPosition,
            #[case] expected: bool,
        ) {
            let telemetry = SubActionTelemetry {
                position,
                ..carrying_interpolated_text()
            };
            assert_eq!(telemetry.is_nested(), expected);
        }

        #[rstest]
        #[case::args_in_value("SENTINEL_BODY")]
        #[case::produced_value("SENTINEL_REPLY")]
        fn debug_redacts_argument_value(#[case] planted: &str) {
            assert!(!format!("{:?}", carrying_interpolated_text()).contains(planted));
        }
    }
}
