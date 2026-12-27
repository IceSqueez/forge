use async_trait::async_trait;
use forge_events::{ChatSendRequest, EventSource, TypedEvent};
use forge_platform_core::{SENDER_FIELD, SenderPreference};
use forge_registry::{CHAT_SEND_KIND_ID, CHAT_TARGET_OPTIONS_KEY};
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, PickedTextField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TextEditor, TextField,
    TextPicker, TypedField,
};
use forge_registry::{StepCardDetail, card_text};
use forge_types::{
    ArgStack, IntegrationId, MessageRef, NO_CHAT_PLATFORM_ENABLED, SubActionConfig,
    SubActionTelemetry, resolve_chat_target,
};

const CHAT_SEND_DEFAULT_TARGET: &str = "twitch";
const CHAT_SEND_MESSAGE_KEY: &str = "message";
const CHAT_SEND_TARGET_KEY: &str = "target";

#[derive(Clone, Copy)]
struct SendAs(SenderPreference);

impl ConfigChoice for SendAs {
    const ALL: &'static [Self] = &[
        Self(SenderPreference::Default),
        Self(SenderPreference::Streamer),
        Self(SenderPreference::BotOnly),
    ];
    const WIRE_NAMES: &'static [&'static str] = SenderPreference::WIRE_NAMES;

    fn wire_name(self) -> &'static str {
        self.0.as_str()
    }
}

const MESSAGE: TextField = TextField {
    key: CHAT_SEND_MESSAGE_KEY,
    label: "Message",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const TARGET: PickedTextField = PickedTextField {
    key: CHAT_SEND_TARGET_KEY,
    label: "Target Platform",
    picker: TextPicker::Options {
        options_key: CHAT_TARGET_OPTIONS_KEY,
    },
    default: CHAT_SEND_DEFAULT_TARGET,
    required: false,
};

const SENDER: ChoiceField<SendAs> = ChoiceField {
    key: SENDER_FIELD,
    label: "Send As",
    default: SendAs(SenderPreference::Default),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE, &TARGET, &SENDER]);

struct ChatSendConfig {
    message: String,
    target: String,
    sender: SenderPreference,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<ChatSendConfig, ConfigProblem> {
    Ok(ChatSendConfig {
        message: MESSAGE.read(config, args)?,
        target: TARGET.read(config, args)?,
        sender: SENDER.read(config, args)?.0,
    })
}

pub struct ChatSendMessageRunner;

impl StepCatalogEntry for ChatSendMessageRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
    }
    fn label(&self) -> &str {
        "Send Chat Message"
    }
    fn summary(&self) -> &str {
        "Send a message to a platform chat channel"
    }
    fn search_text(&self) -> &str {
        "send chat message twitch write post"
    }
    fn icon_name(&self) -> &str {
        "message-circle"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        let target = card_text(config, CHAT_SEND_TARGET_KEY).unwrap_or(CHAT_SEND_DEFAULT_TARGET);
        let message = card_text(config, CHAT_SEND_MESSAGE_KEY).unwrap_or("");
        Some(StepCardDetail::Text(format!(
            "\u{2192} {target}: \"{message}\""
        )))
    }
}

#[async_trait]
impl SubActionRunner for ChatSendMessageRunner {
    fn id(&self) -> &str {
        CHAT_SEND_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn targeted_integration(
        &self,
        config: &SubActionConfig,
        arg_stack: &ArgStack,
    ) -> Option<IntegrationId> {
        let target = TARGET.read(config, arg_stack).ok()?;
        resolve_chat_target(&target)
            .ok()
            .flatten()
            .map(|platform| IntegrationId::from_static(platform.as_str()))
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, CHAT_SEND_KIND_ID);
        let ChatSendConfig {
            message,
            target,
            sender,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let target = match resolve_chat_target(&target) {
            Err(reason) => return (timer.failed(reason.into()), None),
            Ok(Some(platform)) => Some(platform.as_str().to_owned()),
            Ok(None) => {
                let none_enabled = ctx
                    .executor
                    .integration_availability()
                    .is_some_and(|integrations| !integrations.any_chat_platform_enabled());
                if none_enabled {
                    return (
                        timer.failed(MessageRef::new(NO_CHAT_PLATFORM_ENABLED).into()),
                        None,
                    );
                }
                None
            }
        };

        ChatSendRequest {
            message,
            target,
            sender: (sender != SenderPreference::Default).then(|| sender.as_str().to_owned()),
            ..ChatSendRequest::default()
        }
        .publish(ctx.publisher, EventSource::Core, Some(ctx.parent_event_id));

        (timer.success(), None)
    }
}

#[cfg(test)]
mod tests {

    use std::sync::Arc;

    use async_trait::async_trait;
    use forge_registry::{
        CancelSignal, ChainExecutor, ChildChainOutcome, ControlCell, TelemetrySink,
    };
    use forge_types::{
        EventId, IntegrationAvailability, SubActionOutcome, SubActionStep,
        unknown_chat_target_message,
    };

    use super::*;

    use forge_events::test_support::CapturingPublisher;
    use forge_integration_lifecycle::IntegrationGate;

    use forge_registry::FormField;
    use forge_registry::RegistryError;
    use forge_types::Variant;
    use rstest::rstest;

    struct GatedExecutor(IntegrationGate);

    #[async_trait]
    impl ChainExecutor for GatedExecutor {
        async fn run_child_chain(
            &self,
            _steps: &[SubActionStep],
            _arg_stack: &ArgStack,
            _parent_event_id: EventId,
        ) -> Result<ChildChainOutcome, RegistryError> {
            unreachable!("chat send runs no child chain")
        }

        fn cancel_signal(&self) -> CancelSignal {
            CancelSignal::new()
        }

        fn integration_availability(&self) -> Option<Arc<dyn IntegrationAvailability>> {
            Some(Arc::new(self.0.clone()))
        }
    }

    fn gate_disabling(ids: &[&'static str]) -> IntegrationGate {
        let gate = IntegrationGate::new();
        for id in ids {
            gate.disable(IntegrationId::from_static(id));
        }
        gate
    }

    async fn run_gated(
        target: Option<&str>,
        gate: IntegrationGate,
    ) -> (SubActionOutcome, Vec<serde_json::Value>) {
        let publisher = CapturingPublisher::default();
        let executor = GatedExecutor(gate);
        let args = ArgStack::new();
        let ctx = RunContext {
            arg_stack: &args,
            index: 0,
            parent_event_id: EventId::new(),
            publisher: &publisher,
            executor: &executor,
            cancel: CancelSignal::new(),
            control: ControlCell::new(),
            telemetry: TelemetrySink::new(),
        };
        let (telemetry, _) = ChatSendMessageRunner
            .execute(&config_with_target(target), &ctx)
            .await;
        (telemetry.outcome, sent_requests(&publisher))
    }

    fn config_with_target(target: Option<&str>) -> SubActionConfig {
        let mut cfg = SubActionConfig::new();
        cfg.insert("message".to_owned(), Variant::String("hi".to_owned()));
        if let Some(target) = target {
            cfg.insert("target".to_owned(), Variant::String(target.to_owned()));
        }
        cfg
    }

    fn sent_requests(publisher: &CapturingPublisher) -> Vec<serde_json::Value> {
        publisher
            .of_kind("chat.send.request")
            .into_iter()
            .map(|event| event.payload)
            .collect()
    }

    fn config_with_sender(sender: Option<Variant>) -> SubActionConfig {
        let mut cfg = config_with_target(Some("twitch"));
        if let Some(sender) = sender {
            cfg.insert(SENDER_FIELD.to_owned(), sender);
        }
        cfg
    }

    async fn run_with_sender(
        sender: Option<Variant>,
    ) -> (SubActionOutcome, Vec<serde_json::Value>) {
        let publisher = CapturingPublisher::default();
        let args = ArgStack::new();
        let ctx = RunContext::leaf(&args, 0, EventId::new(), &publisher);
        let (telemetry, _) = ChatSendMessageRunner
            .execute(&config_with_sender(sender), &ctx)
            .await;
        (telemetry.outcome, sent_requests(&publisher))
    }

    mod message {
        use super::*;

        #[rstest]
        #[case::bare_reference("%reply%")]
        #[case::padded_reference("  %reply%  ")]
        #[tokio::test]
        async fn fails_unsent_when_it_interpolates_to_blank(#[case] template: &str) {
            let args = ArgStack::new().set("reply".to_owned(), Variant::String(" \t ".to_owned()));
            let publisher = CapturingPublisher::default();
            let ctx = RunContext::leaf(&args, 0, EventId::new(), &publisher);
            let mut cfg = SubActionConfig::new();
            cfg.insert("message".to_owned(), Variant::String(template.to_owned()));

            let (telemetry, _) = ChatSendMessageRunner.execute(&cfg, &ctx).await;

            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(reason) if forge_test_support::is_field_problem(reason, CHAT_SEND_MESSAGE_KEY, "config.required")),
                "{:?}",
                telemetry.outcome
            );
            assert!(sent_requests(&publisher).is_empty());
        }
    }

    mod targeted_integration {
        use super::*;

        #[rstest]
        #[case::named_platform(Some("youtube"), Some("youtube"))]
        #[case::argument_reference(Some("%platform%"), Some("kick"))]
        #[case::padded_name(Some("  kick \t"), Some("kick"))]
        #[case::mixed_case_name(Some("Twitch"), Some("twitch"))]
        #[case::unknown_name(Some("myspace"), None)]
        #[case::absent_target(None, Some("twitch"))]
        #[case::empty_target(Some(""), None)]
        #[case::whitespace_target(Some("   "), None)]
        fn is_resolved_send_target(#[case] target: Option<&str>, #[case] expected: Option<&str>) {
            let args =
                ArgStack::new().set("platform".to_owned(), Variant::String("kick".to_owned()));

            let resolved =
                ChatSendMessageRunner.targeted_integration(&config_with_target(target), &args);

            assert_eq!(resolved, expected.map(IntegrationId::new));
        }
    }

    mod blank_target {
        use super::*;

        #[rstest]
        #[case::empty_with_all_enabled("", &[])]
        #[case::whitespace_with_all_enabled("  \t", &[])]
        #[case::empty_with_only_kick_enabled("", &["twitch", "youtube"])]
        #[case::space_with_only_twitch_enabled(" ", &["youtube", "kick", "obs"])]
        #[tokio::test]
        async fn broadcasts_without_target_key_when_any_chat_platform_is_enabled(
            #[case] target: &str,
            #[case] disabled: &[&'static str],
        ) {
            let (outcome, sent) = run_gated(Some(target), gate_disabling(disabled)).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            assert_eq!(sent.len(), 1);
            assert!(sent[0].get("target").is_none(), "published {}", sent[0]);
            assert_eq!(sent[0]["message"].as_str(), Some("hi"));
        }

        #[tokio::test]
        async fn fails_unsent_when_every_chat_platform_is_disabled() {
            let (outcome, sent) =
                run_gated(Some("  "), gate_disabling(&["twitch", "youtube", "kick"])).await;

            assert_eq!(
                outcome,
                SubActionOutcome::Failed(MessageRef::new(NO_CHAT_PLATFORM_ENABLED).into())
            );
            assert!(sent.is_empty(), "published {sent:?}");
        }

        #[tokio::test]
        async fn broadcasts_when_executor_knows_no_integration_availability() {
            let publisher = CapturingPublisher::default();
            let args = ArgStack::new();
            let ctx = RunContext::leaf(&args, 0, EventId::new(), &publisher);

            let (telemetry, _) = ChatSendMessageRunner
                .execute(&config_with_target(Some("")), &ctx)
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let sent = sent_requests(&publisher);
            assert_eq!(sent.len(), 1);
            assert!(sent[0].get("target").is_none(), "published {}", sent[0]);
        }
    }

    mod target {
        use super::*;

        #[rstest]
        #[case::padded("  kick \t", "kick")]
        #[case::mixed_case("Twitch", "twitch")]
        #[tokio::test]
        async fn is_published_normalized(#[case] target: &str, #[case] published: &str) {
            let (outcome, sent) = run_gated(Some(target), IntegrationGate::new()).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["target"].as_str(), Some(published));
        }

        #[tokio::test]
        async fn mixed_case_argument_value_is_published_normalized() {
            let publisher = CapturingPublisher::default();
            let args =
                ArgStack::new().set("platform".to_owned(), Variant::String("Kick".to_owned()));
            let ctx = RunContext::leaf(&args, 0, EventId::new(), &publisher);

            let (telemetry, _) = ChatSendMessageRunner
                .execute(&config_with_target(Some("%platform%")), &ctx)
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let sent = sent_requests(&publisher);
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["target"].as_str(), Some("kick"));
        }

        #[tokio::test]
        async fn unknown_fails_unsent_naming_valid_targets() {
            let (outcome, sent) = run_gated(Some("myspace"), IntegrationGate::new()).await;

            assert_eq!(
                outcome,
                SubActionOutcome::Failed(unknown_chat_target_message("myspace").into())
            );
            assert!(sent.is_empty(), "published {sent:?}");
        }

        #[tokio::test]
        async fn mixed_case_name_of_disabled_platform_keeps_disabled_outcome() {
            let publisher = CapturingPublisher::default();
            let gate = gate_disabling(&["twitch"]);
            let executor = GatedExecutor(gate.clone());
            let args = ArgStack::new();
            let config = config_with_target(Some("Twitch"));
            let ctx = RunContext {
                arg_stack: &args,
                index: 0,
                parent_event_id: EventId::new(),
                publisher: &publisher,
                executor: &executor,
                cancel: CancelSignal::new(),
                control: ControlCell::new(),
                telemetry: TelemetrySink::new(),
            };
            let owner = ChatSendMessageRunner.targeted_integration(&config, &args);

            let (telemetry, _) = forge_integration_lifecycle::run_gated_step(
                &gate,
                owner.as_ref(),
                &ctx,
                "twitch.chat.send_message",
                ChatSendMessageRunner.execute(&config, &ctx),
            )
            .await;

            assert_eq!(
                telemetry.outcome,
                SubActionOutcome::IntegrationDisabled(IntegrationId::from_static("twitch"))
            );
            assert!(sent_requests(&publisher).is_empty());
        }
    }

    mod sender {
        use super::*;

        #[rstest]
        #[case::absent(None, None)]
        #[case::default_choice(Some("default"), None)]
        #[case::streamer(Some("streamer"), Some("streamer"))]
        #[case::bot(Some("bot"), Some("bot"))]
        #[tokio::test]
        async fn is_published_only_when_not_default(
            #[case] sender: Option<&str>,
            #[case] published: Option<&str>,
        ) {
            let (outcome, sent) =
                run_with_sender(sender.map(|s| Variant::String(s.to_owned()))).await;

            assert_eq!(outcome, SubActionOutcome::Success);
            assert_eq!(sent.len(), 1);
            assert_eq!(
                sent[0].get(SENDER_FIELD).and_then(|v| v.as_str()),
                published,
                "published {}",
                sent[0]
            );
        }

        #[rstest]
        #[case::capitalized(Variant::String("Bot".to_owned()))]
        #[case::empty(Variant::String(String::new()))]
        #[case::unknown_choice(Variant::String("bot_only".to_owned()))]
        #[case::non_string(Variant::Int(1))]
        #[tokio::test]
        async fn unknown_fails_unsent(#[case] sender: Variant) {
            let (outcome, sent) = run_with_sender(Some(sender)).await;

            assert!(
                matches!(outcome, SubActionOutcome::Failed(_)),
                "{outcome:?}"
            );
            assert!(sent.is_empty(), "published {sent:?}");
        }
    }

    mod validate_config {
        use super::*;

        #[test]
        fn accepts_every_sender_offered_by_form() {
            let offered = ChatSendMessageRunner
                .config_fields()
                .into_iter()
                .find_map(|field| match field {
                    FormField::Select { key, options, .. } if key == SENDER_FIELD => Some(options),
                    _ => None,
                })
                .unwrap();
            for option in offered {
                let config = config_with_sender(Some(Variant::String((*option).to_owned())));
                assert!(
                    ChatSendMessageRunner.validate_config(&config).is_ok(),
                    "{option}"
                );
            }
        }

        #[rstest]
        #[case::capitalized(Variant::String("Bot".to_owned()))]
        #[case::empty(Variant::String(String::new()))]
        #[case::unknown_choice(Variant::String("bot_only".to_owned()))]
        #[case::non_string(Variant::Int(1))]
        fn rejects_unknown_sender_on_sender_field(#[case] sender: Variant) {
            let err = ChatSendMessageRunner
                .validate_config(&config_with_sender(Some(sender)))
                .unwrap_err();

            assert!(
                matches!(&err, RegistryError::InvalidConfig(problem) if problem.field.as_deref() == Some(SENDER_FIELD)),
                "{err:?}"
            );
        }
    }
}
