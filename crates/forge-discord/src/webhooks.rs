use forge_storage::CredentialId;
use forge_types::{RecoverMutex, Secret};

use crate::client::{DiscordClient, SendRecord};
use crate::credentials::{DISCORD_CRED_PREFIX, WebhookCredential};
use crate::error::{DiscordError, ValidationFault};
use crate::mention::MentionPolicy;
use crate::route::WebhookRoute;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WebhookWrite {
    Create,
    Replace,
}

pub fn validate_webhook_url(url: &str) -> Result<(), DiscordError> {
    WebhookRoute::parse(url).map(|_| ())
}

pub(crate) fn credential_id(name: &str) -> CredentialId {
    CredentialId::new(format!("{DISCORD_CRED_PREFIX}{name}"))
}

impl DiscordClient {
    pub async fn list_webhooks(&self) -> Result<Vec<String>, DiscordError> {
        let _serial = self.webhook_registry_serial().lock().await;
        let ids = self
            .creds()
            .list_ids()
            .await
            .map_err(|e| DiscordError::Credential(e.to_string()))?;

        let mut names: Vec<String> = ids
            .iter()
            .filter_map(|id| id.as_str().strip_prefix(DISCORD_CRED_PREFIX))
            .map(str::to_owned)
            .collect();
        names.sort_unstable();

        let changed = self.content_state().lock_recover().registry.replace(&names);
        if changed {
            self.status_signal().bump();
        }

        Ok(names)
    }

    pub async fn create_webhook(&self, name: &str, url: &str) -> Result<(), DiscordError> {
        self.write_webhook(name, url, WebhookWrite::Create).await
    }

    pub async fn save_webhook(&self, name: &str, url: &str) -> Result<(), DiscordError> {
        self.write_webhook(name, url, WebhookWrite::Replace).await
    }

    async fn write_webhook(
        &self,
        name: &str,
        url: &str,
        write: WebhookWrite,
    ) -> Result<(), DiscordError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(DiscordError::Validation(ValidationFault::WebhookNameEmpty));
        }
        let url = url.trim();
        validate_webhook_url(url)?;

        let _serial = self.webhook_registry_serial().lock().await;
        if write == WebhookWrite::Create && self.webhook_stored(name).await? {
            return Err(DiscordError::Validation(
                ValidationFault::WebhookNameTaken {
                    name: name.to_owned(),
                },
            ));
        }
        let payload = serde_json::to_string(&WebhookCredential {
            name: name.to_owned(),
            url: Secret::new(url),
        })?;
        self.creds()
            .store(&credential_id(name), &payload)
            .await
            .map_err(|e| DiscordError::Credential(e.to_string()))?;

        self.content_state().lock_recover().registry.insert(name);
        self.status_signal().bump();

        Ok(())
    }

    async fn webhook_stored(&self, name: &str) -> Result<bool, DiscordError> {
        self.creds()
            .load(&credential_id(name))
            .await
            .map(|stored| stored.is_some())
            .map_err(|e| DiscordError::Credential(e.to_string()))
    }

    pub async fn delete_webhook(&self, name: &str) -> Result<bool, DiscordError> {
        let _serial = self.webhook_registry_serial().lock().await;
        let removed = self
            .creds()
            .delete(&credential_id(name))
            .await
            .map_err(|e| DiscordError::Credential(e.to_string()))?;

        self.content_state().lock_recover().registry.remove(name);
        self.status_signal().bump();

        Ok(removed)
    }

    pub async fn webhook_url(&self, name: &str) -> Result<String, DiscordError> {
        Ok(self.load_webhook(name).await?.url.expose().to_owned())
    }

    pub async fn post_test(
        &self,
        webhook_name: &str,
        url: &str,
        content: &str,
    ) -> Result<String, DiscordError> {
        let route = self
            .prepare(webhook_name, async { WebhookRoute::parse(url) })
            .await?;
        let body = serde_json::json!({
            "content": content,
            "allowed_mentions": MentionPolicy::default().to_wire(),
        });
        let record = SendRecord { embed_count: 0 };
        self.execute_post(&route, &body, webhook_name, record).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::content::record_send;
    use forge_storage::test_support::MemoryCredentials;
    use forge_storage::{CredentialsRepo, StorageError};

    const SECRET: &str = "S3CRET-WEBHOOK-TOKEN";

    fn secret_url() -> String {
        format!("https://discord.com/api/webhooks/1234567890/{SECRET}")
    }

    fn client_with(creds: &Arc<MemoryCredentials>) -> Arc<DiscordClient> {
        DiscordClient::new_for_test(creds.clone())
    }

    fn stored_url(creds: &Arc<MemoryCredentials>, key: &str) -> Option<String> {
        let raw = creds.stored(key)?;
        let blob: serde_json::Value = serde_json::from_str(&raw).unwrap();
        Some(blob["url"].as_str().unwrap().to_owned())
    }

    mod validate_webhook_url {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::discord("discord.com")]
        #[case::discordapp("discordapp.com")]
        #[case::ptb("ptb.discord.com")]
        #[case::canary("canary.discord.com")]
        #[case::canary_discordapp("canary.discordapp.com")]
        #[case::nested_subdomain("a.b.discord.com")]
        fn accepts_discord_host(#[case] host: &str) {
            let url = format!("https://{host}/api/webhooks/1234567890/token-value");

            assert!(validate_webhook_url(&url).is_ok());
        }

        #[rstest]
        #[case::plain_http("http://discord.com/api/webhooks/1/tok")]
        #[case::ftp_scheme("ftp://discord.com/api/webhooks/1/tok")]
        #[case::schemeless("discord.com/api/webhooks/1/tok")]
        #[case::prefixed_host("https://evildiscord.com/api/webhooks/1/tok")]
        #[case::prefixed_app_host("https://evildiscordapp.com/api/webhooks/1/tok")]
        #[case::hyphenated_host("https://evil-discord.com/api/webhooks/1/tok")]
        #[case::lookalike_tld("https://discord.community/api/webhooks/1/tok")]
        #[case::discord_as_subdomain("https://discord.com.attacker.io/api/webhooks/1/tok")]
        #[case::discord_as_userinfo("https://discord.com@attacker.io/api/webhooks/1/tok")]
        #[case::explicit_port("https://discord.com:8443/api/webhooks/1/tok")]
        #[case::foreign_host("https://attacker.io/api/webhooks/1/tok")]
        #[case::backslash_host("https://x.io\\.discord.com/api/webhooks/1/tok")]
        #[case::encoded_slash_host("https://x.io%2f.discord.com/api/webhooks/1/tok")]
        #[case::fragment_host("https://x.io#.discord.com/api/webhooks/1/tok")]
        #[case::query_host("https://x.io?.discord.com/api/webhooks/1/tok")]
        #[case::fragment_path("https://discord.com#/api/webhooks/1/tok")]
        #[case::query_path("https://discord.com?/api/webhooks/1/tok")]
        #[case::no_path("https://discord.com")]
        #[case::missing_token("https://discord.com/api/webhooks/1")]
        #[case::empty_token("https://discord.com/api/webhooks/1/")]
        #[case::empty_id("https://discord.com/api/webhooks//tok")]
        #[case::wrong_api_prefix("https://discord.com/v1/webhooks/1/tok")]
        #[case::channels_path("https://discord.com/api/channels/1/tok")]
        #[case::alphanumeric_id("https://discord.com/api/webhooks/12a/tok")]
        #[case::plus_signed_id("https://discord.com/api/webhooks/+1/tok")]
        #[case::negative_id("https://discord.com/api/webhooks/-1/tok")]
        #[case::id_over_u64("https://discord.com/api/webhooks/18446744073709551616/tok")]
        #[case::arabic_digit_id("https://discord.com/api/webhooks/\u{0661}/tok")]
        #[case::dot_dot_token("https://discord.com/api/webhooks/1/..")]
        #[case::inner_dot_dot_token("https://discord.com/api/webhooks/1/to..ken")]
        #[case::encoded_dot_dot_token("https://discord.com/api/webhooks/1/%2e%2e")]
        #[case::encoded_slash_token("https://discord.com/api/webhooks/1/tok%2Fen")]
        #[case::encoded_space_token("https://discord.com/api/webhooks/1/tok%20en")]
        #[case::empty("")]
        #[case::not_url("not a url at all")]
        fn rejects_url_outside_webhook_contract(#[case] url: &str) {
            assert!(matches!(
                validate_webhook_url(url),
                Err(DiscordError::Validation(_))
            ));
        }
    }

    mod errors {
        use rstest::rstest;

        use super::*;

        #[derive(Clone, Copy)]
        enum Surface {
            Validate,
            Save,
            PostTest,
            StoredMalformed,
            Absent,
        }

        async fn error_from(surface: Surface) -> DiscordError {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put(
                "discord:broken",
                &serde_json::json!({ "url": 7 }).to_string(),
            );
            let client = client_with(&creds);
            let rejected = format!("https://attacker.io/api/webhooks/1/{SECRET}");
            match surface {
                Surface::Validate => validate_webhook_url(&rejected).unwrap_err(),
                Surface::Save => client.save_webhook("alerts", &rejected).await.unwrap_err(),
                Surface::PostTest => client
                    .post_test("alerts", &rejected, "hello")
                    .await
                    .unwrap_err(),
                Surface::StoredMalformed => client.webhook_url("broken").await.unwrap_err(),
                Surface::Absent => client.webhook_url("absent").await.unwrap_err(),
            }
        }

        #[rstest]
        #[case::validate(Surface::Validate)]
        #[case::save(Surface::Save)]
        #[case::post_test(Surface::PostTest)]
        #[case::stored_malformed(Surface::StoredMalformed)]
        #[case::absent(Surface::Absent)]
        #[tokio::test]
        async fn never_echo_endpoint_secret(#[case] surface: Surface) {
            let shown = error_from(surface).await.to_string();

            assert!(!shown.contains(SECRET), "{shown}");
        }

        #[rstest]
        #[case::validate(Surface::Validate)]
        #[case::save(Surface::Save)]
        #[case::post_test(Surface::PostTest)]
        #[case::stored_malformed(Surface::StoredMalformed)]
        #[case::absent(Surface::Absent)]
        #[tokio::test]
        async fn never_echo_endpoint_host(#[case] surface: Surface) {
            let shown = error_from(surface).await.to_string();

            assert!(!shown.contains("attacker.io"), "{shown}");
        }
    }

    mod list_webhooks {
        use super::*;

        #[tokio::test]
        async fn returns_sorted_names() {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put(
                "discord:zulu",
                &serde_json::json!({ "url": "u" }).to_string(),
            );
            creds.put(
                "discord:alpha",
                &serde_json::json!({ "url": "u" }).to_string(),
            );
            let client = client_with(&creds);

            assert_eq!(client.list_webhooks().await.unwrap(), ["alpha", "zulu"]);
        }

        #[tokio::test]
        async fn ignores_foreign_credentials() {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put(
                "discord:alpha",
                &serde_json::json!({ "url": "u" }).to_string(),
            );
            creds.put("twitch:broadcaster", "{}");
            creds.put("obs:default", "{}");
            let client = client_with(&creds);

            assert_eq!(client.list_webhooks().await.unwrap(), ["alpha"]);
        }

        #[tokio::test]
        async fn drops_cached_names_missing_from_storage() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            {
                let mut snap = client.content_state().lock().unwrap();
                record_send(&mut snap, "ghost", None, false, true);
            }

            client.list_webhooks().await.unwrap();

            assert!(client.webhook_names().is_empty());
        }
    }

    mod save_webhook {
        use super::*;

        #[tokio::test]
        async fn persists_credential() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            client.save_webhook("alerts", &secret_url()).await.unwrap();

            assert_eq!(stored_url(&creds, "discord:alerts"), Some(secret_url()));
        }

        #[tokio::test]
        async fn caches_name() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            client.save_webhook("alerts", &secret_url()).await.unwrap();

            assert_eq!(client.webhook_names(), ["alerts"]);
        }

        #[tokio::test]
        async fn rejects_blank_name_without_storage_write() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            let err = client.save_webhook("   ", &secret_url()).await.unwrap_err();

            assert!(matches!(
                err,
                DiscordError::Validation(ValidationFault::WebhookNameEmpty)
            ));
            assert!(creds.ids().is_empty());
        }

        #[tokio::test]
        async fn refused_url_leaves_storage_empty() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            let err = client
                .save_webhook("alerts", "https://attacker.io/api/webhooks/1/tok")
                .await
                .unwrap_err();

            assert!(matches!(err, DiscordError::Validation(_)));
            assert_eq!(
                (creds.ids().is_empty(), client.webhook_names().is_empty()),
                (true, true)
            );
        }

        #[tokio::test]
        async fn replaces_existing_endpoint_without_duplicate_name() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            let replacement = "https://discord.com/api/webhooks/999/replacement-token";
            client.save_webhook("alerts", &secret_url()).await.unwrap();

            client.save_webhook("alerts", replacement).await.unwrap();

            assert_eq!(
                (stored_url(&creds, "discord:alerts"), client.webhook_names()),
                (Some(replacement.to_owned()), vec!["alerts".to_owned()])
            );
        }
    }

    mod create_webhook {
        use super::*;

        #[tokio::test]
        async fn stores_new_name() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            client
                .create_webhook("alerts", &secret_url())
                .await
                .unwrap();

            assert_eq!(stored_url(&creds, "discord:alerts"), Some(secret_url()));
        }

        #[tokio::test]
        async fn rejects_taken_name_after_trimming() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            client.save_webhook("alerts", &secret_url()).await.unwrap();

            let err = client
                .create_webhook(" alerts ", "https://discord.com/api/webhooks/999/other")
                .await
                .unwrap_err();

            assert!(matches!(
                err,
                DiscordError::Validation(ValidationFault::WebhookNameTaken { ref name })
                    if name == "alerts"
            ));
        }

        #[tokio::test]
        async fn taken_name_keeps_its_endpoint() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            client.save_webhook("alerts", &secret_url()).await.unwrap();

            client
                .create_webhook(" alerts ", "https://discord.com/api/webhooks/999/other")
                .await
                .unwrap_err();

            assert_eq!(stored_url(&creds, "discord:alerts"), Some(secret_url()));
        }

        #[tokio::test]
        async fn case_differing_name_is_new() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            client.save_webhook("alerts", &secret_url()).await.unwrap();

            client
                .create_webhook("Alerts", &secret_url())
                .await
                .unwrap();

            assert_eq!(client.webhook_names(), ["Alerts", "alerts"]);
        }
    }

    mod delete_webhook {
        use super::*;

        #[tokio::test]
        async fn removes_credential_with_cache_entry() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            client.save_webhook("alerts", &secret_url()).await.unwrap();
            client.save_webhook("clips", &secret_url()).await.unwrap();

            assert!(client.delete_webhook("alerts").await.unwrap());

            assert_eq!(
                (creds.ids(), client.webhook_names()),
                (vec!["discord:clips".to_owned()], vec!["clips".to_owned()])
            );
        }

        #[tokio::test]
        async fn returns_false_for_unknown_name() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            assert!(!client.delete_webhook("absent").await.unwrap());
        }
    }

    mod webhook_url {
        use super::*;

        #[tokio::test]
        async fn returns_stored_endpoint() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);
            client.save_webhook("alerts", &secret_url()).await.unwrap();

            assert_eq!(client.webhook_url("alerts").await.unwrap(), secret_url());
        }

        #[tokio::test]
        async fn unknown_name_is_not_found() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = client_with(&creds);

            let err = client.webhook_url("absent").await.unwrap_err();

            assert!(matches!(err, DiscordError::WebhookNotFound { .. }));
        }
    }

    struct StalledListing {
        inner: Arc<MemoryCredentials>,
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    impl StalledListing {
        fn over(inner: &Arc<MemoryCredentials>) -> Arc<Self> {
            Arc::new(Self {
                inner: Arc::clone(inner),
                entered: tokio::sync::Notify::new(),
                release: tokio::sync::Notify::new(),
            })
        }
    }

    #[async_trait::async_trait]
    impl CredentialsRepo for StalledListing {
        async fn store(&self, id: &CredentialId, bundle: &str) -> Result<(), StorageError> {
            self.inner.store(id, bundle).await
        }

        async fn load(&self, id: &CredentialId) -> Result<Option<String>, StorageError> {
            self.inner.load(id).await
        }

        async fn delete(&self, id: &CredentialId) -> Result<bool, StorageError> {
            self.inner.delete(id).await
        }

        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            let snapshot = self.inner.list_ids().await;
            self.entered.notify_one();
            self.release.notified().await;
            snapshot
        }

        async fn last_refresh(
            &self,
            id: &CredentialId,
        ) -> Result<Option<time::OffsetDateTime>, StorageError> {
            self.inner.last_refresh(id).await
        }

        async fn mark_refreshed(&self, id: &CredentialId) -> Result<(), StorageError> {
            self.inner.mark_refreshed(id).await
        }
    }

    async fn while_a_listing_is_stalled<F, Fut, T>(
        creds: &Arc<MemoryCredentials>,
        edit: F,
    ) -> (Arc<DiscordClient>, T)
    where
        F: FnOnce(Arc<DiscordClient>) -> Fut,
        Fut: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let stalled = StalledListing::over(creds);
        let client = DiscordClient::new_for_test(Arc::clone(&stalled) as Arc<dyn CredentialsRepo>);
        let listing = tokio::spawn({
            let client = Arc::clone(&client);
            async move { client.list_webhooks().await }
        });
        stalled.entered.notified().await;
        let mut edited = Box::pin(edit(Arc::clone(&client)));
        tokio::select! {
            biased;
            _ = &mut edited => panic!("the edit ran through the listing instead of waiting for it"),
            () = std::future::ready(()) => {}
        }
        stalled.release.notify_one();
        let (listed, output) = tokio::join!(listing, edited);
        listed.unwrap().unwrap();
        (client, output)
    }

    mod listing_race {
        use super::*;

        #[tokio::test]
        async fn delete_during_startup_listing_stays_deleted() {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put(
                "discord:alerts",
                &serde_json::json!({ "url": secret_url() }).to_string(),
            );

            let (client, removed) = while_a_listing_is_stalled(&creds, |client| async move {
                client.delete_webhook("alerts").await.unwrap()
            })
            .await;

            assert_eq!(
                (removed, client.webhook_names()),
                (true, Vec::<String>::new())
            );
        }

        #[tokio::test]
        async fn save_during_startup_listing_stays_listed() {
            let creds = Arc::new(MemoryCredentials::default());

            let (client, ()) = while_a_listing_is_stalled(&creds, |client| async move {
                client.save_webhook("alerts", &secret_url()).await.unwrap()
            })
            .await;

            assert_eq!(client.webhook_names(), ["alerts"]);
        }
    }

    mod revisions {
        use super::*;
        use forge_platform_core::CollectionRevisions;

        fn moved(revisions: &mut CollectionRevisions) -> bool {
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            let changed = std::pin::pin!(revisions.changed());
            changed.poll(&mut context).is_ready()
        }

        async fn listed_client(creds: &Arc<MemoryCredentials>) -> Arc<DiscordClient> {
            let client = client_with(creds);
            client.list_webhooks().await.unwrap();
            client
        }

        #[tokio::test]
        async fn relisting_unchanged_storage_keeps_revision() {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put(
                "discord:alerts",
                &serde_json::json!({ "url": secret_url() }).to_string(),
            );
            let client = listed_client(&creds).await;
            let mut revisions = client.status_signal().subscribe();

            client.list_webhooks().await.unwrap();

            assert!(!moved(&mut revisions));
        }

        #[tokio::test]
        async fn relisting_after_storage_change_bumps_revision() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = listed_client(&creds).await;
            let mut revisions = client.status_signal().subscribe();
            creds.put(
                "discord:alerts",
                &serde_json::json!({ "url": secret_url() }).to_string(),
            );

            client.list_webhooks().await.unwrap();

            assert!(moved(&mut revisions));
        }

        #[tokio::test]
        async fn saving_bumps_revision() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = listed_client(&creds).await;
            let mut revisions = client.status_signal().subscribe();

            client.save_webhook("alerts", &secret_url()).await.unwrap();

            assert!(moved(&mut revisions));
        }

        #[tokio::test]
        async fn deleting_bumps_revision() {
            let creds = Arc::new(MemoryCredentials::default());
            creds.put(
                "discord:alerts",
                &serde_json::json!({ "url": secret_url() }).to_string(),
            );
            let client = listed_client(&creds).await;
            let mut revisions = client.status_signal().subscribe();

            client.delete_webhook("alerts").await.unwrap();

            assert!(moved(&mut revisions));
        }

        #[tokio::test]
        async fn rejected_save_keeps_revision() {
            let creds = Arc::new(MemoryCredentials::default());
            let client = listed_client(&creds).await;
            let mut revisions = client.status_signal().subscribe();

            client
                .save_webhook("alerts", "not a url")
                .await
                .unwrap_err();

            assert!(!moved(&mut revisions));
        }
    }
}
