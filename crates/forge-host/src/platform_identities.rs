use forge_types::Secret;

pub(crate) struct OAuthClientIdentity {
    pub(crate) client_id: String,
    pub(crate) client_secret: Secret,
}

impl From<(String, Secret)> for OAuthClientIdentity {
    fn from((client_id, client_secret): (String, Secret)) -> Self {
        Self {
            client_id,
            client_secret,
        }
    }
}

#[derive(Default)]
pub struct PlatformIdentities {
    pub(crate) twitch_client_id: Option<String>,
    pub(crate) youtube: Option<OAuthClientIdentity>,
    pub(crate) kick: Option<OAuthClientIdentity>,
}

impl PlatformIdentities {
    pub fn from_environment() -> Self {
        Self {
            twitch_client_id: forge_platform_twitch::client_id(),
            youtube: forge_platform_youtube::client_credentials().map(Into::into),
            kick: forge_platform_kick::client_credentials().map(Into::into),
        }
    }
}
