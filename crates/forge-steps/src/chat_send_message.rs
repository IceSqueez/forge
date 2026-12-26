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
