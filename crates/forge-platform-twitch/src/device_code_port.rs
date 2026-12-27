use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    DeviceAuthEnd, DeviceCodeAttempt, DeviceCodeEndTexts, DeviceCodePrompt, DeviceCodeSignIn,
    PlatformError, SignInCancelled, credential_storage_error,
};
use tokio_util::sync::CancellationToken;

use crate::auth::{TWITCH_BROADCASTER_SCOPES, TWITCH_CLIENT_ID_ENV, TwitchAuthFlow, TwitchSignIn};
use crate::credentials_manager::TwitchCredentialsManager;
use crate::vocabulary::PLATFORM_ID;
use crate::vocabulary::messages;

const CLIENT_ID_LOG_PREFIX_CHARS: usize = 6;

pub(crate) struct BroadcasterDeviceCodeSignIn {
    sign_in: TwitchSignIn,
    manager: Arc<TwitchCredentialsManager>,
}

impl BroadcasterDeviceCodeSignIn {
    pub(crate) fn new(sign_in: TwitchSignIn, manager: Arc<TwitchCredentialsManager>) -> Self {
        Self { sign_in, manager }
    }
}

impl DeviceCodeSignIn for BroadcasterDeviceCodeSignIn {
    fn attempt(&self) -> Box<dyn DeviceCodeAttempt> {
        Box::new(BroadcasterDeviceCodeAttempt {
            flow: self.sign_in.broadcaster_flow(),
            manager: Arc::clone(&self.manager),
        })
    }

    fn end_texts(&self) -> DeviceCodeEndTexts {
        DeviceCodeEndTexts {
            denied: messages::sign_in_denied(),
            unsafe_link: messages::sign_in_link_unsafe(),
        }
    }
}

struct BroadcasterDeviceCodeAttempt {
    flow: TwitchAuthFlow,
    manager: Arc<TwitchCredentialsManager>,
}

#[async_trait]
impl DeviceCodeAttempt for BroadcasterDeviceCodeAttempt {
    async fn start(&mut self) -> Result<DeviceCodePrompt, PlatformError> {
        log_sign_in_start(self.flow.client_id());
        let info = self.flow.start().await?;
        Ok(DeviceCodePrompt {
            user_code: info.user_code,
            verification_uri: info.verification_uri,
            expires_at: info.expires_at,
            poll_cadence: info.poll_cadence,
            requested_scopes: TWITCH_BROADCASTER_SCOPES,
        })
    }

    async fn complete(self: Box<Self>, cancelled: SignInCancelled) -> Result<(), PlatformError> {
        let Self { mut flow, manager } = *self;
        let polling = CancellationToken::new();
        let _stop_polling = polling.clone().drop_guard();
        let bundle = tokio::select! {
            biased;
            () = cancelled => {
                return Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled));
            }
            granted = flow.wait_for_authorization(polling.clone()) => granted?,
        };
        manager.adopt(&bundle).await.map_err(|e| {
            credential_storage_error(PLATFORM_ID, e.stored_secret_unrecoverable(), e)
        })?;
        tracing::info!(
            login = %bundle.user_info.login,
            id = %bundle.user_info.id,
            "twitch authorization complete",
        );
        Ok(())
    }
}

fn log_sign_in_start(client_id: &str) {
    let source = if std::env::var(TWITCH_CLIENT_ID_ENV).is_ok_and(|value| !value.is_empty()) {
        "runtime env"
    } else {
        "compiled default"
    };
    tracing::info!(
        source,
        id_prefix = %client_id.chars().take(CLIENT_ID_LOG_PREFIX_CHARS).collect::<String>(),
        "starting twitch device flow",
    );
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_storage::test_support::MemoryCredentials;
    use tokio::sync::Notify;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    use super::*;
    use crate::auth::{DeviceTiming, TwitchAuthFlowConfig};
    use crate::credentials::{self, TWITCH_CREDENTIAL_ID};
    use crate::test_support::{helix_gateway_at, oauth_client_at};

    const CLIENT: &str = "test_client";
    const ACCESS: &str = "ACCESS_SENTINEL_d4";
    const USER_ID: &str = "4242";
    const QUICK_POLL: Duration = Duration::from_millis(5);
    const HANG_GUARD: Duration = Duration::from_secs(30);

    async fn mount(server: &MockServer, route: &str, response: impl Respond + 'static) {
        Mock::given(path(route))
            .respond_with(response)
            .mount(server)
            .await;
    }

    fn ok(body: serde_json::Value) -> ResponseTemplate {
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_json(body)
    }

    async fn device_server() -> MockServer {
        let server = MockServer::start().await;
        mount(
            &server,
            "/device",
            ok(serde_json::json!({
                "device_code": "DEV123",
                "user_code": "WXYZ-1234",
                "verification_uri": "https://www.twitch.tv/activate",
                "expires_in": 1800,
                "interval": 5,
            })),
        )
        .await;
        server
    }

    async fn granting_server() -> MockServer {
        let server = device_server().await;
        mount(
            &server,
            "/token",
            ok(serde_json::json!({ "access_token": ACCESS, "expires_in": 3600 })),
        )
        .await;
        mount(
            &server,
            "/validate",
            ok(serde_json::json!({
                "client_id": CLIENT,
                "login": "streamer",
                "user_id": USER_ID,
                "scopes": [],
                "expires_in": 3600,
            })),
        )
        .await;
        mount(
            &server,
            "/helix/users",
            ok(serde_json::json!({ "data": [{ "id": USER_ID, "login": "streamer" }] })),
        )
        .await;
        server
    }

    fn quick_attempt(
        server: &MockServer,
        creds: Arc<MemoryCredentials>,
    ) -> Box<dyn DeviceCodeAttempt> {
        Box::new(BroadcasterDeviceCodeAttempt {
            flow: TwitchAuthFlow::new(
                oauth_client_at(&server.uri(), CLIENT),
                helix_gateway_at(&server.uri()),
                TwitchAuthFlowConfig {
                    timing: DeviceTiming {
                        poll_interval: Some(QUICK_POLL),
                        ..DeviceTiming::default()
                    },
                    ..TwitchAuthFlowConfig::default()
                },
            ),
            manager: Arc::new(TwitchCredentialsManager::new(
                oauth_client_at(&server.uri(), CLIENT),
                creds,
            )),
        })
    }

    async fn completed(
        server: &MockServer,
        creds: Arc<MemoryCredentials>,
        cancelled: SignInCancelled,
    ) -> Result<(), PlatformError> {
        let mut attempt = quick_attempt(server, creds);
        attempt.start().await.unwrap();
        tokio::time::timeout(HANG_GUARD, attempt.complete(cancelled))
            .await
            .expect("complete must end on its own")
    }

    fn never() -> SignInCancelled {
        Box::pin(std::future::pending())
    }

    struct HeldPoll(Arc<Notify>);

    impl Respond for HeldPoll {
        fn respond(&self, _: &Request) -> ResponseTemplate {
            self.0.notify_one();
            ResponseTemplate::new(reqwest::StatusCode::OK).set_delay(HANG_GUARD * 2)
        }
    }

    mod start {
        use super::*;

        #[tokio::test]
        async fn prompts_scopes_sent_to_twitch() {
            let server = device_server().await;
            let port = BroadcasterDeviceCodeSignIn::new(
                TwitchSignIn::new(
                    oauth_client_at(&server.uri(), CLIENT),
                    helix_gateway_at(&server.uri()),
                ),
                Arc::new(TwitchCredentialsManager::new(
                    oauth_client_at(&server.uri(), CLIENT),
                    Arc::new(MemoryCredentials::default()),
                )),
            );

            let prompt = port.attempt().start().await.unwrap();

            let requests = server.received_requests().await.unwrap();
            let body = String::from_utf8_lossy(&requests[0].body).into_owned();
            let sent = reqwest::Url::parse(&format!("http://form.invalid/?{body}"))
                .unwrap()
                .query_pairs()
                .find(|(key, _)| key == "scopes")
                .map(|(_, value)| value.into_owned());
            assert_eq!(sent, Some(prompt.requested_scopes.join(" ")));
        }
    }

    mod complete {
        use super::*;

        #[tokio::test]
        async fn stores_granted_credential_before_returning() {
            let server = granting_server().await;
            let creds = Arc::new(MemoryCredentials::default());

            completed(&server, Arc::clone(&creds), never())
                .await
                .unwrap();

            let stored = credentials::load(creds.as_ref()).await.unwrap().unwrap();
            assert_eq!(
                (stored.access_token.expose(), stored.user_id.as_str()),
                (ACCESS, USER_ID)
            );
        }

        #[tokio::test]
        async fn reports_storage_failure_when_credential_write_is_refused() {
            let server = granting_server().await;
            let creds = Arc::new(MemoryCredentials::default());
            creds.refuse_every_write(true);

            let outcome = completed(&server, creds, never()).await;

            assert!(
                matches!(outcome, Err(PlatformError::Storage { .. })),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn ends_cancelled_without_storing_when_cancelled_during_poll() {
            let server = device_server().await;
            let polled = Arc::new(Notify::new());
            mount(&server, "/token", HeldPoll(Arc::clone(&polled))).await;
            let creds = Arc::new(MemoryCredentials::default());
            let reached = Arc::clone(&polled);
            let cancelled: SignInCancelled = Box::pin(async move { reached.notified().await });

            let outcome = completed(&server, Arc::clone(&creds), cancelled).await;

            assert!(
                matches!(
                    outcome,
                    Err(PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled))
                ),
                "{outcome:?}"
            );
            assert_eq!(creds.stored(TWITCH_CREDENTIAL_ID), None);
        }
    }
}
