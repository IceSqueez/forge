use std::fmt;
use std::path::PathBuf;

use forge_types::{ActionId, TriggerInstanceId};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedReport {
    pub data_dir: PathBuf,
    pub server: SeededServer,
    pub twitch: Option<SeededTwitch>,
    #[serde(default)]
    pub overlays: Vec<SeededOverlay>,
    pub chat_commands: Vec<SeededCommand>,
    #[serde(default)]
    pub event_triggers: Vec<SeededEventTrigger>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededServer {
    pub port: u16,
    pub bearer_token: String,
    pub overlay_token: String,
}

impl fmt::Debug for SeededServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeededServer")
            .field("port", &self.port)
            .field("bearer_token", &crate::vocabulary::REDACTED)
            .field("overlay_token", &crate::vocabulary::REDACTED)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededTwitch {
    pub client_id: String,
    pub user_id: String,
    pub login: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededOverlay {
    pub id: String,
    pub display_name: String,
    pub kind_id: String,
    pub credential: String,
}

impl fmt::Debug for SeededOverlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SeededOverlay")
            .field("id", &self.id)
            .field("display_name", &self.display_name)
            .field("kind_id", &self.kind_id)
            .field("credential", &crate::vocabulary::REDACTED)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededCommand {
    pub phrase: String,
    pub action_name: String,
    pub action_id: ActionId,
    pub trigger_instance_id: TriggerInstanceId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededEventTrigger {
    pub trigger_kind: String,
    pub action_name: String,
    pub action_id: ActionId,
    pub trigger_instance_id: TriggerInstanceId,
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    const SECRET: &str = "s3cret-value";

    fn server_with_bearer_token() -> String {
        let server = SeededServer {
            port: 40000,
            bearer_token: SECRET.to_owned(),
            overlay_token: "fgo_other".to_owned(),
        };
        format!("{server:?}")
    }

    fn server_with_overlay_token() -> String {
        let server = SeededServer {
            port: 40000,
            bearer_token: "other".to_owned(),
            overlay_token: SECRET.to_owned(),
        };
        format!("{server:?}")
    }

    fn overlay_with_credential() -> String {
        let overlay = SeededOverlay {
            id: "alert-box".to_owned(),
            display_name: "Alert Box".to_owned(),
            kind_id: "kind".to_owned(),
            credential: SECRET.to_owned(),
        };
        format!("{overlay:?}")
    }

    mod debug {
        use super::*;

        #[rstest]
        #[case::server_bearer_token(server_with_bearer_token)]
        #[case::server_overlay_token(server_with_overlay_token)]
        #[case::overlay_credential(overlay_with_credential)]
        fn omits_secret(#[case] render: fn() -> String) {
            let rendered = render();
            assert!(!rendered.contains(SECRET), "{rendered}");
        }
    }
}
