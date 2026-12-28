use std::time::UNIX_EPOCH;

use forge_platform_twitch::TWITCH_CREDENTIAL_ID;
use forge_platform_twitch::credentials::StoredCredential;
use forge_storage::{CredentialId, CredentialsRepo};
use forge_types::OAuthToken;

pub(crate) async fn store_broadcaster(repo: &dyn CredentialsRepo, cred: &StoredCredential) {
    let bundle = serde_json::json!({
        "access_token": cred.access_token.expose(),
        "refresh_token": cred.refresh_token.as_ref().map(OAuthToken::expose),
        "user_id": cred.user_id,
        "login": cred.login,
        "expires_at_unix": cred
            .expires_at
            .map(|at| at.duration_since(UNIX_EPOCH).unwrap().as_secs()),
    });
    repo.store(
        &CredentialId::new(TWITCH_CREDENTIAL_ID),
        &bundle.to_string(),
    )
    .await
    .unwrap();
}
