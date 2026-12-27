use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, FieldLiteral, FormField, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry, Variant};

use super::step_failure;
use crate::chat::send_chat::YouTubeSendChat;
use crate::vocabulary::{config_keys, sub_action_ids};

const MIN_OPTIONS: usize = 2;
const MAX_OPTIONS: usize = 4;

const QUESTION: TextField = TextField {
    key: config_keys::QUESTION,
    label: "Question",
    editor: TextEditor::Line {
        placeholder: "Poll question",
    },
    default: "",
    required: true,
};

struct PollOptionsField;

const OPTIONS: PollOptionsField = PollOptionsField;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&QUESTION, &OPTIONS]);

fn parse_options(raw: &str) -> Result<Vec<String>, ConfigReason> {
    let options: Vec<String> = raw
        .lines()
        .map(str::trim)
        .filter(|option| !option.is_empty())
        .map(str::to_owned)
        .collect();
    if options.is_empty() {
        Err(ConfigReason::Required)
    } else if (MIN_OPTIONS..=MAX_OPTIONS).contains(&options.len()) {
        Ok(options)
    } else {
        Err(ConfigReason::CountOutOfRange(ValueBounds::between(
            MIN_OPTIONS,
            MAX_OPTIONS,
        )))
    }
}

impl TypedField for PollOptionsField {
    type Value = Vec<String>;

    fn key(&self) -> &'static str {
        config_keys::OPTIONS
    }

    fn form_field(&self) -> FormField {
        FormField::TextArea {
            key: config_keys::OPTIONS,
            label: "Options (one per line, 2-4)",
        }
    }

    fn default_value(&self) -> Variant {
        Variant::String(String::new())
    }

    fn literal<'a>(
        &self,
        value: &'a Variant,
    ) -> Result<FieldLiteral<'a, Vec<String>>, ConfigReason> {
        match value {
            Variant::String(text) => match FieldLiteral::of_text(text) {
                Some(template) => Ok(template),
                None => parse_options(text).map(FieldLiteral::Value),
            },
            _ => Err(ConfigReason::NotText),
        }
    }

    fn parse_text(&self, text: &str) -> Result<Vec<String>, ConfigReason> {
        parse_options(text)
    }
}

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, Vec<String>), ConfigProblem> {
    Ok((QUESTION.read(config, args)?, OPTIONS.read(config, args)?))
}

pub(crate) struct CreatePollRunner {
    sender: Arc<YouTubeSendChat>,
}

impl CreatePollRunner {
    pub(crate) fn new(sender: Arc<YouTubeSendChat>) -> Self {
        Self { sender }
    }
}

impl StepCatalogEntry for CreatePollRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::PollsPredictions
    }
    fn label(&self) -> &str {
        "Create Live Poll"
    }
    fn summary(&self) -> &str {
        "Posts a poll to the active YouTube live chat."
    }
    fn search_text(&self) -> &str {
        "youtube poll vote create question options live chat"
    }
    fn icon_name(&self) -> &str {
        "chart-bar"
    }
}

#[async_trait]
impl SubActionRunner for CreatePollRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_CREATE_POLL
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (question, options) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let outcome = step_failure::outcome(&self.sender.create_poll(&question, &options).await);
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use rstest::rstest;
    use std::sync::Arc;

    use forge_types::EventId;
    use futures::future::BoxFuture;
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::broadcast::live_chat_id::LiveChatIdHandle;
    use forge_registry::RegistryError;
    use forge_types::SubActionOutcome;
    use std::collections::BTreeMap;

    fn make_ctx(stack: &ArgStack) -> RunContext<'_> {
        RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
    }

    fn token_source() -> Arc<
        dyn Fn() -> BoxFuture<'static, Result<String, forge_platform_core::PlatformError>>
            + Send
            + Sync,
    > {
        Arc::new(|| Box::pin(async { Ok("poll-token".to_owned()) }))
    }

    fn runner_on(server: &MockServer, live: bool) -> CreatePollRunner {
        let handle = LiveChatIdHandle::new();
        if live {
            handle.set(Some("lc".to_owned()));
        }
        let sender = YouTubeSendChat::new(
            crate::endpoints_test_support::data_api_at(&server.uri()),
            token_source(),
            handle,
        );
        CreatePollRunner::new(Arc::new(sender))
    }

    fn config(question: &str, options: &str) -> SubActionConfig {
        BTreeMap::from([
            ("question".to_owned(), Variant::String(question.to_owned())),
            ("options".to_owned(), Variant::String(options.to_owned())),
        ])
    }

    fn offline_runner() -> CreatePollRunner {
        let sender = YouTubeSendChat::new(
            crate::endpoints_test_support::data_api_at("http://127.0.0.1:0"),
            token_source(),
            LiveChatIdHandle::new(),
        );
        CreatePollRunner::new(Arc::new(sender))
    }

    fn option_count_out_of_range() -> ConfigReason {
        ConfigReason::CountOutOfRange(ValueBounds::between(2, 4))
    }

    mod parse_options {
        use super::*;

        #[rstest]
        #[case::two("Red\nBlue", vec!["Red", "Blue"])]
        #[case::four("A\nB\nC\nD", vec!["A", "B", "C", "D"])]
        #[case::trims("  a \n b ", vec!["a", "b"])]
        #[case::drops_blank_lines("a\n\n\nb", vec!["a", "b"])]
        #[case::crlf("a\r\nb", vec!["a", "b"])]
        #[case::keeps_commas("Yes, definitely\nNo, never", vec!["Yes, definitely", "No, never"])]
        #[case::cyrillic("Так\nНі", vec!["Так", "Ні"])]
        fn splits_on_newlines(#[case] raw: &str, #[case] expected: Vec<&str>) {
            assert_eq!(
                parse_options(raw),
                Ok(expected.iter().map(|o| (*o).to_owned()).collect())
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::whitespace_lines(" \n \n ")]
        fn rejects_blank_input_as_required(#[case] raw: &str) {
            assert_eq!(parse_options(raw), Err(ConfigReason::Required));
        }

        #[rstest]
        #[case::one("only-one")]
        #[case::comma_separated("a,b")]
        #[case::five("a\nb\nc\nd\ne")]
        fn rejects_count_outside_two_to_four(#[case] raw: &str) {
            assert_eq!(parse_options(raw), Err(option_count_out_of_range()));
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::valid(config("Q?", "A\nB"), None)]
        #[case::templated_options(config("Q?", "%choices%"), None)]
        #[case::empty_question(config("", "A\nB"), question_required())]
        #[case::whitespace_question(config(" \t ", "A\nB"), question_required())]
        #[case::missing_question(BTreeMap::new(), question_required())]
        #[case::invalid_options(
            config("Q?", "A"),
            Some(ConfigProblem::field("options", option_count_out_of_range()))
        )]
        fn reports_problem(#[case] cfg: SubActionConfig, #[case] expected: Option<ConfigProblem>) {
            assert_eq!(
                offline_runner()
                    .validate_config(&cfg)
                    .err()
                    .map(RegistryError::into_config_problem),
                expected
            );
        }

        fn question_required() -> Option<ConfigProblem> {
            Some(ConfigProblem::field("question", ConfigReason::Required))
        }
    }

    mod execute {
        use super::*;

        #[rstest]
        #[case::none("%none%", ConfigReason::Required)]
        #[case::one("%one%", option_count_out_of_range())]
        #[case::five("%five%", option_count_out_of_range())]
        #[tokio::test]
        async fn fails_without_send_when_options_template_resolves_to_bad_count(
            #[case] template: &str,
            #[case] reason: ConfigReason,
        ) {
            let stack = ArgStack::new()
                .set("none".to_owned(), Variant::String(" \n ".to_owned()))
                .set("one".to_owned(), Variant::String("Pizza".to_owned()))
                .set(
                    "five".to_owned(),
                    Variant::String("a\nb\nc\nd\ne".to_owned()),
                );
            let server = MockServer::start().await;
            let runner = runner_on(&server, true);

            let (telemetry, _) = runner
                .execute(&config("Q?", template), &make_ctx(&stack))
                .await;

            assert_eq!(
                (
                    telemetry.outcome,
                    server.received_requests().await.unwrap().len()
                ),
                (
                    SubActionOutcome::Failed(
                        ConfigProblem::field("options", reason)
                            .message(|keys| forge_types::MessageArg::StepFields {
                                kind: "youtube.chat.create_poll".to_owned(),
                                keys: keys.to_vec(),
                            })
                            .into()
                    ),
                    0
                )
            );
        }

        #[tokio::test]
        async fn fails_without_send_when_question_interpolates_to_empty() {
            let server = MockServer::start().await;
            let runner = runner_on(&server, true);
            let stack = ArgStack::new().set("q".to_owned(), Variant::String(String::new()));

            let (telemetry, _) = runner
                .execute(&config("%q%", "A\nB"), &make_ctx(&stack))
                .await;

            assert_eq!(
                telemetry.outcome,
                crate::sub_actions::rejected_config(
                    &telemetry.kind,
                    forge_registry::ConfigProblem::field(
                        crate::vocabulary::config_keys::QUESTION,
                        forge_registry::ConfigReason::Required
                    )
                )
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }

        #[tokio::test]
        async fn posts_poll_with_interpolated_question() {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(path("/liveChat/messages"))
                .respond_with(
                    ResponseTemplate::new(reqwest::StatusCode::OK)
                        .set_body_json(json!({"kind": "x"})),
                )
                .expect(1)
                .mount(&server)
                .await;

            let runner = runner_on(&server, true);
            let stack =
                ArgStack::new().set("topic".to_owned(), Variant::String("dinner".to_owned()));

            let (telemetry, _) = runner
                .execute(&config("Pick %topic%?", "Pizza\nSushi"), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let req = &server.received_requests().await.unwrap()[0];
            let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
            assert_eq!(
                body["snippet"]["pollDetails"]["metadata"]["questionText"],
                "Pick dinner?"
            );
        }
    }
}
