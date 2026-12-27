use forge_types::OAuthToken;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub const YOUTUBE_CREDENTIAL_ID: &str = "youtube:broadcaster";
pub(crate) const DEFAULT_ACCESS_TOKEN_LIFETIME_SECS: u64 = 3600;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YouTubeCredentials {
    #[serde(serialize_with = "OAuthToken::serialize_exposed")]
    pub access_token: OAuthToken,
    #[serde(serialize_with = "OAuthToken::serialize_exposed")]
    pub refresh_token: OAuthToken,
    pub client_id: String,
    pub channel_id: String,
    pub channel_title: String,
    #[serde(default)]
    pub channel_handle: Option<String>,
    pub expires_at: OffsetDateTime,
}

impl YouTubeCredentials {
    pub(crate) fn identity_pending(&self) -> bool {
        self.channel_id.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YouTubeBroadcaster {
    pub channel_id: String,
    pub channel_title: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCESS: &str = "ya29.access-sentinel";
    const REFRESH: &str = "1//refresh-sentinel";
    const SAVED_BUNDLE: &str = r#"{"access_token":"ya29.access-sentinel","refresh_token":"1//refresh-sentinel","client_id":"client.apps.example","channel_id":"UC123","channel_title":"Канал","channel_handle":"@handle","expires_at":[2026,264,14,13,20,123456789,0,0,0]}"#;

    fn saved() -> YouTubeCredentials {
        serde_json::from_str(SAVED_BUNDLE).expect("a saved bundle loads")
    }

    mod saved_bundle {
        use super::*;

        #[test]
        fn loads_tokens() {
            let loaded = saved();

            assert_eq!(
                (loaded.access_token.expose(), loaded.refresh_token.expose()),
                (ACCESS, REFRESH)
            );
        }

        #[test]
        fn round_trips_byte_identical() {
            assert_eq!(serde_json::to_string(&saved()).unwrap(), SAVED_BUNDLE);
        }

        #[test]
        fn loads_without_handle_when_field_is_absent() {
            let without_handle = SAVED_BUNDLE.replace(r#""channel_handle":"@handle","#, "");

            let loaded: YouTubeCredentials = serde_json::from_str(&without_handle).unwrap();

            assert_eq!(loaded.channel_handle, None);
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn omits_tokens() {
            let loaded = saved();

            let rendered = format!("{loaded:?} {loaded:#?}");

            for secret in [ACCESS, REFRESH] {
                assert!(!rendered.contains(secret), "leaked: {rendered}");
            }
        }
    }
}
