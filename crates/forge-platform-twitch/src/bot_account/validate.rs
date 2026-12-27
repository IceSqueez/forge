use forge_platform_core::PlatformError;
use forge_types::OAuthToken;
use tokio_util::sync::CancellationToken;
use tracing::debug;

use crate::auth::TWITCH_BOT_SCOPES;
use crate::oauth_client::{TwitchOAuthClient, ValidatedToken};
use forge_net::status::UNAUTHORIZED;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenVerdict {
    Valid,
    Invalid,
    Unknown,
}

pub(super) struct TokenValidator {
    oauth: TwitchOAuthClient,
}

impl TokenValidator {
    pub(super) fn new(oauth: TwitchOAuthClient) -> Self {
        Self { oauth }
    }

    pub(super) async fn check(&self, token: &OAuthToken) -> TokenVerdict {
        match self.oauth.validate(token, &CancellationToken::new()).await {
            Ok(validated) => verdict_for(&validated, self.oauth.client_id()),
            Err(PlatformError::Http { status, .. }) if status == UNAUTHORIZED => {
                TokenVerdict::Invalid
            }
            Err(e) => {
                debug!(error = %e, "bot token validation inconclusive");
                TokenVerdict::Unknown
            }
        }
    }
}

fn verdict_for(validated: &ValidatedToken, client_id: &str) -> TokenVerdict {
    let scopes_complete = TWITCH_BOT_SCOPES
        .iter()
        .all(|required| validated.scopes.iter().any(|granted| granted == required));
    if validated.client_id == client_id && scopes_complete {
        TokenVerdict::Valid
    } else {
        TokenVerdict::Invalid
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_net::RateLimiter;
    use forge_net::test_support::RecordingRateLimiter;
    use rstest::rstest;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::test_support::oauth_client_limited_by;

    const CLIENT: &str = "test_client";
    const TOKEN: &str = "BOT_VALIDATE_SENTINEL_q8";
    const UNREACHABLE: &str = "http://127.0.0.1:0";

    enum Answer {
        Http(ResponseTemplate),
        BudgetExhausted,
        Unreachable,
    }

    fn validated(client_id: &str, scopes: &[&str]) -> Answer {
        Answer::Http(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(serde_json::json!({
                "client_id": client_id,
                "user_id": "4242",
                "scopes": scopes,
                "expires_in": 3600,
            })),
        )
    }

    fn status(code: u16) -> Answer {
        Answer::Http(ResponseTemplate::new(code))
    }

    fn with_scopes(scopes: Vec<&'static str>) -> Answer {
        validated(CLIENT, &scopes)
    }

    async fn check_against(answer: Answer) -> TokenVerdict {
        let server = MockServer::start().await;
        let limiter = match answer {
            Answer::BudgetExhausted => RecordingRateLimiter::exhausted(),
            _ => RecordingRateLimiter::granting(),
        };
        let base = match answer {
            Answer::Http(response) => {
                Mock::given(path("/validate"))
                    .respond_with(response)
                    .mount(&server)
                    .await;
                server.uri()
            }
            Answer::BudgetExhausted => server.uri(),
            Answer::Unreachable => UNREACHABLE.to_owned(),
        };
        let validator = TokenValidator::new(oauth_client_limited_by(
            &base,
            CLIENT,
            Arc::new(limiter) as Arc<dyn RateLimiter>,
        ));
        validator.check(&OAuthToken::new(TOKEN)).await
    }

    mod check {
        use super::*;

        #[rstest]
        #[case::all_bot_scopes(validated(CLIENT, TWITCH_BOT_SCOPES))]
        #[case::extra_scopes(with_scopes([TWITCH_BOT_SCOPES, &["channel:bot"]].concat()))]
        #[tokio::test]
        async fn is_valid_when_token_carries_bot_scopes(#[case] answer: Answer) {
            assert_eq!(check_against(answer).await, TokenVerdict::Valid);
        }

        #[rstest]
        #[case::foreign_client(validated("other_client", TWITCH_BOT_SCOPES))]
        #[case::missing_scope(validated(CLIENT, &TWITCH_BOT_SCOPES[..TWITCH_BOT_SCOPES.len() - 1]))]
        #[case::no_scopes_field(Answer::Http(
            ResponseTemplate::new(reqwest::StatusCode::OK)
                .set_body_json(serde_json::json!({ "client_id": CLIENT, "user_id": "4242" })),
        ))]
        #[case::rejected(status(401))]
        #[tokio::test]
        async fn is_invalid_when_token_unusable_for_bot(#[case] answer: Answer) {
            assert_eq!(check_against(answer).await, TokenVerdict::Invalid);
        }

        #[rstest]
        #[case::throttled(Answer::Http(
            ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
                .insert_header("Retry-After", "7"),
        ))]
        #[case::budget_exhausted(Answer::BudgetExhausted)]
        #[case::forbidden(status(403))]
        #[case::server_error(status(503))]
        #[case::unreachable(Answer::Unreachable)]
        #[case::unparseable_body(Answer::Http(
            ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("not json"),
        ))]
        #[tokio::test]
        async fn is_unknown_when_answer_inconclusive(#[case] answer: Answer) {
            assert_eq!(check_against(answer).await, TokenVerdict::Unknown);
        }
    }
}
