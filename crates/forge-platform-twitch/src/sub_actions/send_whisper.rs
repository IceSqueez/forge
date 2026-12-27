use std::sync::Arc;

use async_trait::async_trait;
use forge_events::EventPublisher;
use forge_platform_core::SenderPreference;
use forge_registry::{
    ConfigProblem, ConfigSpec, Interpolation, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::fields::{SENDER, SendAs, TARGET_LOGIN};
use crate::account::identity::SelfIdentity;
use crate::account::user_target::{InterpolatedTarget, TargetFields, UserTarget};
use crate::bot_account::TwitchBotAccount;
use crate::chat_sender::{ChatDelivery, ChatSenders, StepResult, step_result};
use crate::helix::HelixTransport;
use crate::vocabulary::{config_keys, sub_action_ids};

const RECIPIENT: TargetFields = TargetFields {
    id: TextField {
        key: config_keys::TO_USER_ID,
        label: "Recipient User ID",
        editor: TextEditor::Line { placeholder: "" },
        default: "",
        required: false,
    },
    login: TextField {
        key: config_keys::TO_USER_LOGIN,
        label: "Recipient Username",
        required: false,
        ..TARGET_LOGIN
    },
};

const MESSAGE: TextField = TextField {
    key: config_keys::MESSAGE,
    label: "Message",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&RECIPIENT.login, &MESSAGE, &SENDER]);

struct WhisperConfig {
    recipient: InterpolatedTarget,
    message: String,
    sender: SendAs,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<WhisperConfig, ConfigProblem> {
    Ok(WhisperConfig {
        recipient: RECIPIENT.read(config, args)?,
        message: MESSAGE.read(config, args)?,
        sender: SENDER.read(config, args)?,
    })
}

pub(crate) struct SendWhisperRunner {
    senders: ChatSenders,
}

impl SendWhisperRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            senders: ChatSenders::new(transport, identity),
        }
    }

    pub(crate) fn with_bot(mut self, bot: Option<Arc<TwitchBotAccount>>) -> Self {
        self.senders = self.senders.with_bot(bot);
        self
    }

    async fn whisper(
        &self,
        recipient: Option<UserTarget<'_>>,
        message: &str,
        sender: SenderPreference,
        events: &dyn EventPublisher,
    ) -> StepResult {
        let delivery = ChatDelivery::WhisperToTarget {
            recipient,
            text: message,
        };
        step_result(self.senders.deliver(delivery, sender, events).await)
    }
}

impl StepCatalogEntry for SendWhisperRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
    }
    fn label(&self) -> &str {
        "Send Whisper"
    }
    fn summary(&self) -> &str {
        "Sends a private whisper to another user."
    }
    fn search_text(&self) -> &str {
        "twitch whisper private message dm direct"
    }
    fn icon_name(&self) -> &str {
        "message"
    }
}

#[async_trait]
impl SubActionRunner for SendWhisperRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_SEND_WHISPER
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        RECIPIENT.check(config, interpolation)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let read = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let (outcome, produced) = self
            .whisper(
                read.recipient.target(),
                &read.message,
                read.sender.0,
                ctx.publisher,
            )
            .await;
        let mut telemetry = timer.finish(outcome);
        telemetry.produced = produced;
        (telemetry, None)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::{ArgStack, SubActionOutcome, Variant};

    use super::*;
    use crate::test_support::bot_account::{BOT_LOGIN, BOT_USER_ID, BotHarness};
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx, users_fixture};
    use wiremock::ResponseTemplate;

    fn config(to_user_login: &str, message: &str) -> SubActionConfig {
        BTreeMap::from([
            (
                "to_user_login".to_owned(),
                Variant::String(to_user_login.to_owned()),
            ),
            ("message".to_owned(), Variant::String(message.to_owned())),
        ])
    }

    async fn whisper_through_connected_bot() -> (BotHarness, Arc<MockTransport>, SubActionTelemetry)
    {
        let harness = BotHarness::connected().await;
        harness
            .mount(
                "GET",
                "/helix/users",
                ResponseTemplate::new(reqwest::StatusCode::OK)
                    .set_body_json(serde_json::json!({"data": [{"id": "555", "login": "target"}]})),
            )
            .await;
        harness
            .mount(
                "POST",
                "/helix/whispers",
                ResponseTemplate::new(reqwest::StatusCode::NO_CONTENT),
            )
            .await;
        let streamer = Arc::new(MockTransport::returning(Ok(serde_json::Value::Null)));
        let runner = SendWhisperRunner::new(
            Arc::clone(&streamer) as Arc<dyn HelixTransport>,
            crate::test_support::self_identity(),
        )
        .with_bot(Some(Arc::clone(&harness.bot)));

        let (telemetry, _) = runner
            .execute(&config("target", "hey"), &make_ctx(&ArgStack::new()))
            .await;

        (harness, streamer, telemetry)
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn whispers_from_signed_in_streamer() {
            let (transport, runner) = crate::test_support::runner_with(
                vec![users_fixture("555"), Ok(serde_json::Value::Null)],
                SendWhisperRunner::new,
            );

            let (telemetry, _) = runner
                .execute(&config("target", "hey there"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            assert!(
                transport
                    .last_request()
                    .query
                    .contains(&("from_user_id".to_owned(), SELF_USER_ID.to_owned()))
            );
        }

        #[tokio::test]
        async fn whispers_from_connected_bot() {
            let (harness, streamer, telemetry) = whisper_through_connected_bot().await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let whisper = &harness.requests_to("/helix/whispers").await[0];
            assert_eq!(
                (
                    whisper
                        .url
                        .query_pairs()
                        .any(|(key, value)| key == "from_user_id" && value == BOT_USER_ID),
                    streamer.call_count()
                ),
                (true, 0)
            );
        }

        #[tokio::test]
        async fn records_connected_bot_as_sender() {
            let (_harness, _streamer, telemetry) = whisper_through_connected_bot().await;

            assert_eq!(
                serde_json::from_str::<serde_json::Value>(
                    &telemetry.produced[forge_events::SENT_AS_FIELD]
                )
                .unwrap(),
                serde_json::json!({ "role": "bot", "login": BOT_LOGIN })
            );
        }
    }
}
