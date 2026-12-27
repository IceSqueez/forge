use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner,
    TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::TARGET_LOGIN;
use crate::account::identity::{SelfIdentity, resolve_user_id};
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TARGET_LOGIN]);

#[derive(Clone, Copy)]
struct RoleGrantSpec {
    id: &'static str,
    label: &'static str,
    summary: &'static str,
    search_text: &'static str,
    icon: &'static str,
    method: HelixMethod,
    path: &'static str,
}

const ADD_VIP: RoleGrantSpec = RoleGrantSpec {
    id: sub_action_ids::MODERATION_ADD_VIP,
    label: "Add VIP",
    summary: "Grants VIP status to a user in the channel.",
    search_text: "twitch moderation add vip grant role channel",
    icon: "star-plus",
    method: HelixMethod::Post,
    path: "/helix/channels/vips",
};

const REMOVE_VIP: RoleGrantSpec = RoleGrantSpec {
    id: sub_action_ids::MODERATION_REMOVE_VIP,
    label: "Remove VIP",
    summary: "Revokes VIP status from a user in the channel.",
    search_text: "twitch moderation remove vip revoke unvip channel",
    icon: "star-minus",
    method: HelixMethod::Delete,
    path: "/helix/channels/vips",
};

const ADD_MODERATOR: RoleGrantSpec = RoleGrantSpec {
    id: sub_action_ids::MODERATION_ADD_MODERATOR,
    label: "Add Moderator",
    summary: "Grants moderator status to a user in the channel.",
    search_text: "twitch moderation add moderator grant mod role",
    icon: "shield-plus",
    method: HelixMethod::Post,
    path: "/helix/moderation/moderators",
};

const REMOVE_MODERATOR: RoleGrantSpec = RoleGrantSpec {
    id: sub_action_ids::MODERATION_REMOVE_MODERATOR,
    label: "Remove Moderator",
    summary: "Revokes moderator status from a user in the channel.",
    search_text: "twitch moderation remove moderator revoke unmod role",
    icon: "shield-minus",
    method: HelixMethod::Delete,
    path: "/helix/moderation/moderators",
};

pub(crate) struct RoleGrantRunner {
    spec: RoleGrantSpec,
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl RoleGrantRunner {
    fn new(
        spec: RoleGrantSpec,
        transport: Arc<dyn HelixTransport>,
        identity: Arc<SelfIdentity>,
    ) -> Self {
        Self {
            spec,
            transport,
            identity,
        }
    }

    pub(crate) fn add_vip(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self::new(ADD_VIP, transport, identity)
    }

    pub(crate) fn remove_vip(
        transport: Arc<dyn HelixTransport>,
        identity: Arc<SelfIdentity>,
    ) -> Self {
        Self::new(REMOVE_VIP, transport, identity)
    }

    pub(crate) fn add_moderator(
        transport: Arc<dyn HelixTransport>,
        identity: Arc<SelfIdentity>,
    ) -> Self {
        Self::new(ADD_MODERATOR, transport, identity)
    }

    pub(crate) fn remove_moderator(
        transport: Arc<dyn HelixTransport>,
        identity: Arc<SelfIdentity>,
    ) -> Self {
        Self::new(REMOVE_MODERATOR, transport, identity)
    }

    async fn apply(&self, target_login: &str) -> SubActionOutcome {
        let broadcaster_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let user_id = match resolve_user_id(self.transport.as_ref(), target_login).await {
            Ok(id) => id,
            Err(e) => return step_failure::failed(&e),
        };
        let request = HelixRequest::new(self.spec.method, self.spec.path)
            .query("broadcaster_id", broadcaster_id)
            .query("user_id", user_id);
        step_failure::outcome(&self.transport.execute(request).await)
    }
}

impl StepCatalogEntry for RoleGrantRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        self.spec.label
    }
    fn summary(&self) -> &str {
        self.spec.summary
    }
    fn search_text(&self) -> &str {
        self.spec.search_text
    }
    fn icon_name(&self) -> &str {
        self.spec.icon
    }
}

#[async_trait]
impl SubActionRunner for RoleGrantRunner {
    fn id(&self) -> &str {
        self.spec.id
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
        let target_login = match TARGET_LOGIN.read(config, ctx.arg_stack) {
            Ok(login) => login,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(&target_login).await), None)
    }
}

#[cfg(test)]
mod tests {
    use forge_types::{ArgStack, SubActionOutcome, Variant};

    use crate::helix::HelixMethod;
    use crate::sub_actions::tests::{Harness, config, sorted_query};
    use crate::test_support::{SELF_USER_ID, users_fixture};
    use rstest::rstest;

    mod execute {
        use super::*;

        #[rstest]
        #[case::add_moderator(
            "twitch.moderation.add_moderator",
            HelixMethod::Post,
            "/helix/moderation/moderators"
        )]
        #[case::remove_moderator(
            "twitch.moderation.remove_moderator",
            HelixMethod::Delete,
            "/helix/moderation/moderators"
        )]
        #[case::add_vip("twitch.moderation.add_vip", HelixMethod::Post, "/helix/channels/vips")]
        #[case::remove_vip(
            "twitch.moderation.remove_vip",
            HelixMethod::Delete,
            "/helix/channels/vips"
        )]
        #[tokio::test]
        async fn changes_role_of_resolved_user(
            #[case] id: &str,
            #[case] method: HelixMethod,
            #[case] path: &str,
        ) {
            let harness =
                Harness::signed_in(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);
            let stack = ArgStack::new().set(
                "user_login".to_owned(),
                Variant::String("target".to_owned()),
            );

            let (outcome, _) = harness
                .run(
                    id,
                    &config(&[("target_user_login", "%user_login%")]),
                    &stack,
                )
                .await;

            assert_eq!(outcome, SubActionOutcome::Success);
            let act = harness.transport.last_request();
            assert_eq!(
                (act.method, act.path, sorted_query(&act)),
                (
                    method,
                    path,
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("user_id".to_owned(), "555".to_owned()),
                    ]
                )
            );
        }
    }
}
