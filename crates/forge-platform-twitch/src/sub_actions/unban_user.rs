use crate::error::TwitchError;
use std::sync::Arc;

use async_trait::async_trait;
use forge_net::status::BAD_REQUEST;
use forge_registry::{
    ConfigProblem, ConfigSpec, Interpolation, RunContext, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::MODERATION_TARGET;
use crate::account::identity::SelfIdentity;
use crate::account::user_target::UserTarget;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::sub_action_ids;

const NOT_BANNED_MARKER: &str = "not banned";

const CONFIG: ConfigSpec = ConfigSpec::new(&[&MODERATION_TARGET.login]);

fn already_unbanned(error: &TwitchError) -> bool {
    match error {
        TwitchError::Http { status, body } => {
            *status == BAD_REQUEST && body.to_lowercase().contains(NOT_BANNED_MARKER)
        }
        _ => false,
    }
}

pub(crate) struct UnbanUserRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl UnbanUserRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn unban(&self, target: Option<UserTarget<'_>>) -> SubActionOutcome {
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
        let request = HelixRequest::new(HelixMethod::Delete, "/helix/moderation/bans")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .query("user_id", target_user_id)
            .expect_status_with_excerpt(BAD_REQUEST, NOT_BANNED_MARKER);
        match self.transport.execute(request).await {
            Err(error) if already_unbanned(&error) => SubActionOutcome::Success,
            result => step_failure::outcome(&result),
        }
    }
}

impl StepCatalogEntry for UnbanUserRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Moderation
    }
    fn label(&self) -> &str {
        "Unban User"
    }
    fn summary(&self) -> &str {
        "Removes a ban or active timeout from a user."
    }
    fn search_text(&self) -> &str {
        "twitch moderation unban untimeout lift remove ban user"
    }
    fn icon_name(&self) -> &str {
        "shield-check"
    }
}

#[async_trait]
impl SubActionRunner for UnbanUserRunner {
    fn id(&self) -> &str {
        sub_action_ids::MODERATION_UNBAN_USER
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
        let target = match MODERATION_TARGET.read(config, ctx.arg_stack) {
            Ok(target) => target,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.unban(target.target()).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::TwitchError;
    use crate::test_support::{
        MockTransport, REQUEST_FAIL_KIND, SELF_USER_ID, make_ctx, observed_helix_at, users_fixture,
    };
    use forge_types::Variant;
    use reqwest::StatusCode;
    use rstest::rstest;
    use std::collections::BTreeMap;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn runner_with(
        responses: Vec<Result<serde_json::Value, TwitchError>>,
    ) -> (Arc<MockTransport>, UnbanUserRunner) {
        crate::test_support::runner_with(responses, UnbanUserRunner::new)
    }

    fn config(target: &str) -> SubActionConfig {
        BTreeMap::from([(
            "target_user_login".to_owned(),
            Variant::String(target.to_owned()),
        )])
    }

    fn http(status: StatusCode, body: &str) -> TwitchError {
        TwitchError::Http {
            status: status.as_u16(),
            body: body.to_owned(),
        }
    }

    async fn unban_answered_with(error: TwitchError) -> SubActionOutcome {
        let (_transport, runner) = runner_with(vec![users_fixture("555"), Err(error)]);
        let (telemetry, _) = runner
            .execute(&config("target"), &make_ctx(&ArgStack::new()))
            .await;
        telemetry.outcome
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn deletes_ban_of_resolved_user_as_self_moderator() {
            let (transport, runner) =
                runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);

            let (telemetry, _) = runner
                .execute(&config("target"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(telemetry.outcome, SubActionOutcome::Success);
            let request = transport.last_request();
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query, request.body),
                (
                    HelixMethod::Delete,
                    "/helix/moderation/bans",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("user_id".to_owned(), "555".to_owned()),
                    ],
                    None
                )
            );
        }

        #[rstest]
        #[case::json_message(
            "{\"error\":\"Bad Request\",\"status\":400,\"message\":\"The user is not banned or in a timeout.\"}"
        )]
        #[case::lowercase("user is not banned")]
        #[case::uppercase("USER IS NOT BANNED")]
        #[case::mixed_script("Пользователь not Banned")]
        #[tokio::test]
        async fn succeeds_when_refusal_says_user_not_banned(#[case] body: &str) {
            let outcome = unban_answered_with(http(StatusCode::BAD_REQUEST, body)).await;

            assert_eq!(outcome, SubActionOutcome::Success);
        }

        #[rstest]
        #[case::bad_request_without_marker(http(
            StatusCode::BAD_REQUEST,
            "Missing required parameter user_id"
        ))]
        #[case::bad_request_with_empty_body(http(StatusCode::BAD_REQUEST, ""))]
        #[case::bad_request_with_words_apart(http(StatusCode::BAD_REQUEST, "not a banned word"))]
        #[case::not_found_with_marker(http(StatusCode::NOT_FOUND, "user is not banned"))]
        #[case::unprocessable_with_marker(http(
            StatusCode::UNPROCESSABLE_ENTITY,
            "user is not banned"
        ))]
        #[case::server_error_with_marker(http(
            StatusCode::INTERNAL_SERVER_ERROR,
            "user is not banned"
        ))]
        #[case::transport_with_marker(TwitchError::Transport("user is not banned".to_owned()))]
        #[case::reauth_required(TwitchError::ReauthRequired)]
        #[case::rate_limited(TwitchError::RateLimited)]
        #[tokio::test]
        async fn fails_on_other_unban_error(#[case] error: TwitchError) {
            let outcome = unban_answered_with(error).await;

            assert!(
                matches!(outcome, SubActionOutcome::Failed(_)),
                "{outcome:?}"
            );
        }
    }

    mod request_fail {
        use super::*;

        #[rstest]
        #[case::suppressed_for_not_banned(
            StatusCode::BAD_REQUEST,
            "The user is not banned or in a timeout.",
            0
        )]
        #[case::suppressed_for_uppercase_not_banned(
            StatusCode::BAD_REQUEST,
            "USER IS NOT BANNED",
            0
        )]
        #[case::published_for_other_bad_request(
            StatusCode::BAD_REQUEST,
            "Missing required parameter user_id",
            1
        )]
        #[case::published_for_not_found(StatusCode::NOT_FOUND, "user is not banned", 1)]
        #[tokio::test]
        async fn published_only_for_real_refusal(
            #[case] status: StatusCode,
            #[case] message: &str,
            #[case] published: usize,
        ) {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .and(path("/helix/users"))
                .respond_with(
                    ResponseTemplate::new(StatusCode::OK.as_u16())
                        .set_body_json(users_fixture("555").unwrap()),
                )
                .mount(&server)
                .await;
            Mock::given(method("DELETE"))
                .and(path("/helix/moderation/bans"))
                .respond_with(ResponseTemplate::new(status.as_u16()).set_body_json(
                    serde_json::json!({"error": "x", "status": status.as_u16(), "message": message}),
                ))
                .mount(&server)
                .await;
            let (transport, bus) = observed_helix_at(&server.uri());
            let runner = UnbanUserRunner::new(transport, crate::test_support::self_identity());

            runner
                .execute(&config("target"), &make_ctx(&ArgStack::new()))
                .await;

            assert_eq!(bus.of_kind(REQUEST_FAIL_KIND).len(), published);
        }
    }
}
