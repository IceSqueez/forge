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
use crate::cadence::CadenceLedger;
use crate::chat_sender::{ChatDelivery, ChatSenders, StepResult, failed_step, step_result};
use crate::helix::HelixTransport;
use crate::vocabulary::{config_keys, sub_action_ids};

const TARGET: TargetFields = TargetFields {
    id: TextField {
        key: config_keys::TO_BROADCASTER_ID,
        label: "Target Channel ID",
        editor: TextEditor::Line { placeholder: "" },
        default: "",
        required: false,
    },
    login: TextField {
        key: config_keys::TO_BROADCASTER_LOGIN,
        label: "Target Channel",
        required: false,
        ..TARGET_LOGIN
    },
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TARGET.login, &SENDER]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(InterpolatedTarget, SendAs), ConfigProblem> {
    Ok((TARGET.read(config, args)?, SENDER.read(config, args)?))
}

pub(crate) struct SendShoutoutRunner {
    senders: ChatSenders,
}

impl SendShoutoutRunner {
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

    async fn shoutout(
        &self,
        target: Option<UserTarget<'_>>,
        sender: SenderPreference,
        events: &dyn EventPublisher,
    ) -> StepResult {
        let Some(target) = target else {
            return failed_step(TARGET.empty_after_interpolation());
        };
        step_result(
            self.senders
                .deliver(ChatDelivery::Shoutout { target }, sender, events)
                .await,
        )
    }
}

impl StepCatalogEntry for SendShoutoutRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Send Shoutout"
    }
    fn summary(&self) -> &str {
        "Sends a shoutout to another broadcaster in the channel chat."
    }
    fn search_text(&self) -> &str {
        "twitch shoutout so channel raid highlight streamer"
    }
    fn icon_name(&self) -> &str {
        "shoutout"
    }
}

#[async_trait]
impl SubActionRunner for SendShoutoutRunner {
    fn id(&self) -> &str {
        sub_action_ids::CHANNEL_SEND_SHOUTOUT
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        TARGET.check(config, interpolation)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (target, sender) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let (outcome, produced) = self
            .shoutout(target.target(), sender.0, ctx.publisher)
            .await;
        let mut telemetry = timer.finish(outcome);
        telemetry.produced = produced;
        (telemetry, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::helix::HelixMethod;
    use crate::sub_actions::tests::{Harness, config, sorted_query};
    use crate::test_support::{SELF_USER_ID, users_fixture};
    use forge_types::SubActionOutcome;
    use forge_types::Variant;

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_shoutout_to_resolved_broadcaster() {
            let harness =
                Harness::signed_in(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "user_login".to_owned(),
                Variant::String("target".to_owned()),
            );

            let (outcome, _) = harness
                .run(
                    "twitch.channel.send_shoutout",
                    &config(&[("to_broadcaster_login", "%user_login%")]),
                    &stack,
                )
                .await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let act = harness.transport.last_request();
            assert_eq!(
                (act.method, act.path, sorted_query(&act), act.body),
                (
                    HelixMethod::Post,
                    "/helix/chat/shoutouts",
                    vec![
                        ("from_broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("to_broadcaster_id".to_owned(), "555".to_owned()),
                    ],
                    None
                )
            );
        }
    }
}
