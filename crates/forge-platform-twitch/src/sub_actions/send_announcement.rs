use crate::vocabulary::labels;
use forge_types::{MessageCode, SubActionConfig};
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::EventPublisher;
use forge_platform_core::SenderPreference;
use forge_registry::{
    ChoiceField, ConfigChoice, ConfigProblem, ConfigSpec, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionTelemetry};

use super::fields::{SENDER, SendAs};
use crate::account::identity::SelfIdentity;
use crate::bot_account::TwitchBotAccount;
use crate::cadence::CadenceLedger;
use crate::chat::MAX_MESSAGE_LEN;
use crate::chat_sender::{ChatDelivery, ChatSenders, StepResult, failed_step, step_result};
use crate::helix::HelixTransport;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnnouncementColor {
    Primary,
    Blue,
    Green,
    Orange,
    Purple,
}

impl AnnouncementColor {
    pub(crate) fn label(self) -> MessageCode {
        match self {
            Self::Primary => labels::PRIMARY,
            Self::Blue => labels::BLUE,
            Self::Green => labels::GREEN,
            Self::Orange => labels::ORANGE,
            Self::Purple => labels::PURPLE,
        }
    }
}

impl ConfigChoice for AnnouncementColor {
    const ALL: &'static [Self] = &[
        Self::Primary,
        Self::Blue,
        Self::Green,
        Self::Orange,
        Self::Purple,
    ];
    const WIRE_NAMES: &'static [&'static str] = &["primary", "blue", "green", "orange", "purple"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Orange => "orange",
            Self::Purple => "purple",
        }
    }
}

const MESSAGE: TextField = TextField {
    key: config_keys::MESSAGE,
    label: "Message",
    editor: TextEditor::Area,
    default: "",
    required: true,
};

pub(crate) const COLOR: ChoiceField<AnnouncementColor> = ChoiceField {
    key: config_keys::COLOR,
    label: "Color",
    default: AnnouncementColor::Primary,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MESSAGE, &COLOR, &SENDER]);

struct AnnouncementConfig {
    message: String,
    color: AnnouncementColor,
    sender: SendAs,
}

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<AnnouncementConfig, ConfigProblem> {
    Ok(AnnouncementConfig {
        message: MESSAGE.read(config, args)?,
        color: COLOR.read(config, args)?,
        sender: SENDER.read(config, args)?,
    })
}

pub(crate) struct SendAnnouncementRunner {
    senders: ChatSenders,
}

impl SendAnnouncementRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            senders: ChatSenders::new(transport, identity),
        }
    }

    pub(crate) fn with_bot(mut self, bot: Option<Arc<TwitchBotAccount>>) -> Self {
        self.senders = self.senders.with_bot(bot);
        self
    }

    pub(crate) fn with_cadence(mut self, cadence: Arc<CadenceLedger>) -> Self {
        self.senders = self.senders.with_cadence(cadence);
        self
    }

    async fn send(
        &self,
        message: &str,
        color: AnnouncementColor,
        sender: SenderPreference,
        events: &dyn EventPublisher,
    ) -> StepResult {
        if message.chars().count() > MAX_MESSAGE_LEN {
            return failed_step(messages::message_too_long(MAX_MESSAGE_LEN));
        }
        let delivery = ChatDelivery::Announcement {
            text: message,
            color: color.wire_name(),
        };
        step_result(self.senders.deliver(delivery, sender, events).await)
    }
}

impl StepCatalogEntry for SendAnnouncementRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
    }
    fn label(&self) -> &str {
        "Send Announcement"
    }
    fn summary(&self) -> &str {
        "Posts a highlighted announcement in the Twitch chat."
    }
    fn search_text(&self) -> &str {
        "twitch chat announcement announce highlight banner notice"
    }
    fn icon_name(&self) -> &str {
        "speakerphone"
    }
}

#[async_trait]
impl SubActionRunner for SendAnnouncementRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHAT_SEND_ANNOUNCEMENT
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
        let read = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let (outcome, produced) = self
            .send(&read.message, read.color, read.sender.0, ctx.publisher)
            .await;
        let mut telemetry = timer.finish(outcome);
        telemetry.produced = produced;
        (telemetry, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::helix::HelixMethod;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use forge_types::SubActionOutcome;
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, SendAnnouncementRunner) {
        crate::test_support::runner_with(vec![response], SendAnnouncementRunner::new)
    }

    fn config(message: &str, color: Option<&str>) -> SubActionConfig {
        let mut c = BTreeMap::from([("message".to_owned(), Variant::String(message.to_owned()))]);
        if let Some(color) = color {
            c.insert("color".to_owned(), Variant::String(color.to_owned()));
        }
        c
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_announcement_as_self_moderator() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner
                .execute(
                    &config("big news", Some("blue")),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.last_request();
            let mut query = request.query.clone();
            query.sort();
            let body = request.body.unwrap();
            assert_eq!(
                (
                    request.method,
                    request.path,
                    query,
                    &body["message"],
                    &body["color"]
                ),
                (
                    HelixMethod::Post,
                    "/helix/chat/announcements",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ],
                    &serde_json::json!("big news"),
                    &serde_json::json!("blue")
                )
            );
        }

        #[tokio::test]
        async fn interpolates_message() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
            let stack =
                ArgStack::new().set("user".to_owned(), Variant::String("viewer42".to_owned()));

            runner
                .execute(&config("Welcome %user%!", None), &make_ctx(&stack))
                .await;

            assert_eq!(
                transport.last_request().body.unwrap()["message"],
                "Welcome viewer42!"
            );
        }

        #[tokio::test]
        async fn fails_without_request_on_unlisted_color() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner
                .execute(
                    &config("big news", Some("magenta")),
                    &make_ctx(&ArgStack::new()),
                )
                .await;

            assert!(
                matches!(&telemetry.outcome, SubActionOutcome::Failed(msg) if crate::test_support::rejected_field(msg) == Some("color")),
                "{:?}",
                telemetry.outcome
            );
            assert_eq!(transport.call_count(), 0);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::listed_color(config("hi", Some("green")), true)]
        #[case::absent_color(config("hi", None), true)]
        #[case::missing_message(BTreeMap::new(), false)]
        #[case::unlisted_color(config("hi", Some("magenta")), false)]
        fn accepts_config(#[case] stored: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&stored).is_ok(), accepted);
        }
    }
}
