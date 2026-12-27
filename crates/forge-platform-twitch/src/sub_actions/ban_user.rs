use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, Interpolation, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::{MODERATION_TARGET, OPTIONAL_REASON};
use crate::account::identity::SelfIdentity;
use crate::account::user_target::{InterpolatedTarget, UserTarget};
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MODERATION_TARGET.login, &OPTIONAL_REASON]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(InterpolatedTarget, String), ConfigProblem> {
    Ok((
        MODERATION_TARGET.read(config, args)?,
        OPTIONAL_REASON.read(config, args)?,
    ))
}

pub(crate) struct BanUserRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl BanUserRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn ban(&self, target: Option<UserTarget<'_>>, reason: &str) -> SubActionOutcome {
        let Some(target) = target else {
            return SubActionOutcome::Failed(MODERATION_TARGET.empty_after_interpolation().into());
        };
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let target_user_id = match target.user_id(self.transport.as_ref()).await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let mut data = serde_json::json!({ "user_id": target_user_id });
        if !reason.is_empty() {
            data["reason"] = serde_json::Value::String(reason.to_owned());
        }
        let request = HelixRequest::new(HelixMethod::Post, "/helix/moderation/bans")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .body(serde_json::json!({ "data": data }));
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for BanUserRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Ban User"
    }
    fn summary(&self) -> &str {
        "Permanently bans a user from the channel."
    }
    fn search_text(&self) -> &str {
        "twitch moderation ban user permanent remove"
    }
    fn icon_name(&self) -> &str {
        "ban"
    }
}

#[async_trait]
impl SubActionRunner for BanUserRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODERATION_BAN_USER
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        MODERATION_TARGET.check(config, interpolation)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (target, reason) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.ban(target.target(), &reason).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx, users_fixture};
    use forge_types::Variant;
    use std::collections::BTreeMap;

    fn runner_with(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
    ) -> (Arc<MockTransport>, BanUserRunner) {
        crate::test_support::runner_with(responses, BanUserRunner::new)
    }

    fn config(target: &str, reason: &str) -> SubActionConfig {
        BTreeMap::from([
            (
                "target_user_login".to_owned(),
                Variant::String(target.to_owned()),
            ),
            ("reason".to_owned(), Variant::String(reason.to_owned())),
        ])
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn posts_ban_of_resolved_user_as_self_moderator() {
            let (transport, runner) =
                runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "user_login".to_owned(),
                Variant::String("target".to_owned()),
            );

            let (telemetry, _) = runner
                .execute(&config("%user_login%", "spam"), &make_ctx(&stack))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let ban = transport.last_request();
            let mut query = ban.query.clone();
            query.sort();
            assert_eq!(
                (ban.method, ban.path, query, ban.body),
                (
                    HelixMethod::Post,
                    "/helix/moderation/bans",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                    ],
                    Some(serde_json::json!({ "data": { "user_id": "555", "reason": "spam" } }))
                )
            );
        }

        #[tokio::test]
        async fn omits_empty_reason() {
            let (transport, runner) =
                runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);

            runner
                .execute(&config("target", ""), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(
                transport.last_request().body,
                Some(serde_json::json!({ "data": { "user_id": "555" } }))
            );
        }
    }
}
