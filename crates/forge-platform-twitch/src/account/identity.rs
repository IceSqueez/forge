use crate::account::broadcaster::{BroadcasterIdentity, BroadcasterSlot};
use crate::error::TwitchError;
use crate::vocabulary::labels;
use forge_net::status::NOT_FOUND;
use forge_types::MessageCode;
use std::sync::Arc;

use crate::helix::{HelixMethod, HelixRequest, HelixTransport};

pub(crate) struct SelfIdentity {
    slot: Arc<BroadcasterSlot>,
}

impl SelfIdentity {
    pub(crate) fn new(slot: Arc<BroadcasterSlot>) -> Self {
        Self { slot }
    }

    pub(crate) async fn user_id(&self) -> Result<String, TwitchError> {
        Ok(self.slot.current()?.user_id().to_owned())
    }

    pub(crate) fn broadcaster(&self) -> Result<BroadcasterIdentity, TwitchError> {
        self.slot.current()
    }
}

pub(crate) fn login_handle(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed.strip_prefix('@').unwrap_or(trimmed).trim_start()
}

pub(crate) fn normalize_login(raw: &str) -> String {
    login_handle(raw).to_lowercase()
}

pub(crate) async fn resolve_user_id(
    transport: &dyn HelixTransport,
    login: &str,
) -> Result<String, TwitchError> {
    let login = normalize_login(login);
    let not_found = || TwitchError::Http {
        status: NOT_FOUND,
        body: format!("user not found: {login}"),
    };
    if login.is_empty() {
        return Err(not_found());
    }
    let request =
        HelixRequest::new(HelixMethod::Get, "/helix/users").query("login", login.as_str());
    let resp = transport.execute(request).await?;
    resp["data"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|u| u["id"].as_str())
        .map(|s| s.to_owned())
        .ok_or(TwitchError::UserNotFound { login })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BroadcasterTier {
    #[default]
    Standard,
    Affiliate,
    Partner,
}

impl BroadcasterTier {
    pub fn label(self) -> MessageCode {
        match self {
            Self::Standard => labels::STANDARD,
            Self::Affiliate => labels::AFFILIATE,
            Self::Partner => labels::PARTNER,
        }
    }

    pub(crate) fn from_helix_str(raw: &str) -> Self {
        match raw {
            "partner" => Self::Partner,
            "affiliate" => Self::Affiliate,
            _ => Self::Standard,
        }
    }
}

pub(crate) async fn resolve_broadcaster_tier(
    transport: &dyn HelixTransport,
    user_id: &str,
) -> Result<BroadcasterTier, TwitchError> {
    let request = HelixRequest::new(HelixMethod::Get, "/helix/users").query("id", user_id);
    let resp = transport.execute(request).await?;
    let raw = resp["data"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|u| u["broadcaster_type"].as_str())
        .unwrap_or_default();
    Ok(BroadcasterTier::from_helix_str(raw))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;
    use crate::test_support::{MockTransport, users_fixture};

    mod resolve_user_id {
        use super::*;

        #[tokio::test]
        async fn returns_first_id() {
            let transport = MockTransport::returning(users_fixture("555"));

            let id = resolve_user_id(&transport, "target").await.unwrap();

            assert_eq!(id, "555");
        }

        #[tokio::test]
        async fn queries_users_by_login() {
            let transport = MockTransport::returning(users_fixture("555"));

            resolve_user_id(&transport, "target").await.unwrap();

            let request = transport.last_request();
            assert_eq!(
                (request.method, request.path, request.query),
                (
                    HelixMethod::Get,
                    "/helix/users",
                    vec![("login".to_owned(), "target".to_owned())]
                )
            );
        }

        #[rstest]
        #[case::at_prefixed("@Name")]
        #[case::padded("  @name ")]
        #[case::uppercase("NAME")]
        #[case::plain("name")]
        #[case::at_then_space("@ Name")]
        #[tokio::test]
        async fn sends_normalized_login(#[case] raw: &str) {
            let transport = MockTransport::returning(users_fixture("555"));

            resolve_user_id(&transport, raw).await.unwrap();

            assert_eq!(
                transport.last_request().query,
                vec![("login".to_owned(), "name".to_owned())]
            );
        }

        #[tokio::test]
        async fn returns_user_not_found_when_no_user_matches() {
            let transport = MockTransport::returning(Ok(json!({ "data": [] })));

            let err = resolve_user_id(&transport, "ghost").await.unwrap_err();

            assert!(matches!(err, TwitchError::UserNotFound { .. }), "{err}");
        }
    }

    mod resolve_broadcaster_tier {
        use super::*;

        fn user_with_type(raw: &str) -> Result<Value, TwitchError> {
            Ok(json!({ "data": [{ "id": "555", "broadcaster_type": raw }] }))
        }

        #[rstest]
        #[case::empty(user_with_type(""), BroadcasterTier::Standard)]
        #[case::affiliate(user_with_type("affiliate"), BroadcasterTier::Affiliate)]
        #[case::partner(user_with_type("partner"), BroadcasterTier::Partner)]
        #[case::unknown_type(user_with_type("gold_plus"), BroadcasterTier::Standard)]
        #[case::field_absent(users_fixture("555"), BroadcasterTier::Standard)]
        #[tokio::test]
        async fn maps_broadcaster_type(
            #[case] reply: Result<Value, TwitchError>,
            #[case] expected: BroadcasterTier,
        ) {
            let transport = MockTransport::returning(reply);

            let tier = resolve_broadcaster_tier(&transport, "555").await.unwrap();

            assert_eq!(tier, expected);
        }
    }
}
