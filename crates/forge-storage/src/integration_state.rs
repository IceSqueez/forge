use std::future::Future;

use forge_types::IntegrationId;

use crate::settings::core_settings;
use crate::settings::typed::{read_stored_family_setting, write_family_setting};
use crate::{CredentialsRepo, SettingsRepo, StorageError};

#[cfg(feature = "test-support")]
pub fn integration_enabled_key(id: &IntegrationId) -> String {
    format!(
        "{}{}",
        core_settings::INTEGRATION_ENABLED.prefix(),
        id.as_str()
    )
}

fn readable_flag(result: Result<Option<bool>, StorageError>) -> Result<Option<bool>, StorageError> {
    match result {
        Err(StorageError::UndecodableSetting { key }) => {
            tracing::warn!(
                key,
                "stored integration switch cannot be decoded; seeding it again"
            );
            Ok(None)
        }
        other => other,
    }
}

pub(crate) async fn stored_integration_enabled(
    settings: &dyn SettingsRepo,
    id: &IntegrationId,
) -> Result<Option<bool>, StorageError> {
    readable_flag(
        read_stored_family_setting(settings, &core_settings::INTEGRATION_ENABLED, id.as_str())
            .await,
    )
}

pub async fn set_integration_enabled(
    settings: &dyn SettingsRepo,
    id: &IntegrationId,
    enabled: bool,
) -> Result<(), StorageError> {
    write_family_setting(
        settings,
        &core_settings::INTEGRATION_ENABLED,
        id.as_str(),
        &enabled,
    )
    .await
}

pub async fn resolve_integration_enabled<F>(
    settings: &dyn SettingsRepo,
    id: &IntegrationId,
    seed_when_unresolved: F,
) -> Result<bool, StorageError>
where
    F: Future<Output = Result<bool, StorageError>> + Send,
{
    if let Some(enabled) = stored_integration_enabled(settings, id).await? {
        return Ok(enabled);
    }
    let seeded = seed_when_unresolved.await?;
    set_integration_enabled(settings, id, seeded).await?;
    Ok(seeded)
}

pub async fn has_credentials_for(
    credentials: &dyn CredentialsRepo,
    id: &IntegrationId,
) -> Result<bool, StorageError> {
    let credential_namespace = format!("{}:", id.as_str());
    Ok(credentials
        .list_ids()
        .await?
        .iter()
        .any(|stored| stored.as_str().starts_with(&credential_namespace)))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::*;
    use crate::CredentialId;
    use crate::test_support::MemorySettings;

    fn settings_with(entries: &[(&str, &str)]) -> MemorySettings {
        let settings = MemorySettings::new();
        for (key, value) in entries {
            settings.seed_foreign(key, value, None);
        }
        settings
    }

    fn value_of(settings: &MemorySettings, key: &str) -> Option<String> {
        settings.row(key).map(|row| row.value)
    }

    struct StoredIds(Vec<&'static str>);

    #[async_trait]
    impl CredentialsRepo for StoredIds {
        async fn store(&self, _: &CredentialId, _: &str) -> Result<(), StorageError> {
            Ok(())
        }
        async fn load(&self, _: &CredentialId) -> Result<Option<String>, StorageError> {
            Ok(None)
        }
        async fn delete(&self, _: &CredentialId) -> Result<bool, StorageError> {
            Ok(false)
        }
        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(self.0.iter().map(|id| CredentialId::new(*id)).collect())
        }
        async fn last_refresh(
            &self,
            _: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            Ok(None)
        }
        async fn mark_refreshed(&self, _: &CredentialId) -> Result<(), StorageError> {
            Ok(())
        }
    }

    const NEW_TWITCH: &str = "integration.enabled.twitch";

    fn id(raw: &'static str) -> IntegrationId {
        IntegrationId::from_static(raw)
    }

    async fn probe(answer: bool, calls: &AtomicUsize) -> Result<bool, StorageError> {
        calls.fetch_add(1, Ordering::SeqCst);
        Ok(answer)
    }

    mod resolve_integration_enabled {
        use super::*;

        #[rstest]
        #[case::configured(true)]
        #[case::unconfigured(false)]
        #[tokio::test]
        async fn returns_probe_answer_when_unset(#[case] configured: bool) {
            let settings = MemorySettings::new();
            let calls = AtomicUsize::new(0);

            let enabled =
                resolve_integration_enabled(&settings, &id("twitch"), probe(configured, &calls))
                    .await
                    .unwrap();

            assert_eq!(enabled, configured);
        }

        #[rstest]
        #[case::configured(true, "true")]
        #[case::unconfigured(false, "false")]
        #[tokio::test]
        async fn persists_probe_answer_when_unset(#[case] configured: bool, #[case] stored: &str) {
            let settings = MemorySettings::new();
            let calls = AtomicUsize::new(0);

            resolve_integration_enabled(&settings, &id("twitch"), probe(configured, &calls))
                .await
                .unwrap();

            assert_eq!(value_of(&settings, NEW_TWITCH).as_deref(), Some(stored));
        }

        #[rstest]
        #[case::stored_false("false", true)]
        #[case::stored_true("true", false)]
        #[tokio::test]
        async fn returns_stored_choice_over_probe(#[case] stored: &str, #[case] probed: bool) {
            let settings = settings_with(&[(NEW_TWITCH, stored)]);
            let calls = AtomicUsize::new(0);

            let enabled =
                resolve_integration_enabled(&settings, &id("twitch"), probe(probed, &calls))
                    .await
                    .unwrap();

            assert_eq!(enabled, !probed);
        }

        #[tokio::test]
        async fn skips_probe_when_choice_is_stored() {
            let settings = settings_with(&[(NEW_TWITCH, "false")]);
            let calls = AtomicUsize::new(0);

            resolve_integration_enabled(&settings, &id("twitch"), probe(true, &calls))
                .await
                .unwrap();

            assert_eq!(calls.load(Ordering::SeqCst), 0);
        }

        async fn resolve_twice(
            settings: &MemorySettings,
            calls: &AtomicUsize,
        ) -> (bool, Vec<crate::test_support::StoredSettingRow>) {
            resolve_integration_enabled(settings, &id("hotkey"), probe(false, calls))
                .await
                .unwrap();
            let snapshot = settings.rows();
            let second = resolve_integration_enabled(settings, &id("hotkey"), probe(true, calls))
                .await
                .unwrap();
            (second, snapshot)
        }

        #[tokio::test]
        async fn reuses_seeded_answer_when_resolved_again() {
            let settings = MemorySettings::new();
            let calls = AtomicUsize::new(0);

            let (second, _) = resolve_twice(&settings, &calls).await;

            assert!(!second);
        }

        #[tokio::test]
        async fn probes_once_when_resolved_twice() {
            let settings = MemorySettings::new();
            let calls = AtomicUsize::new(0);

            resolve_twice(&settings, &calls).await;

            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }

        #[tokio::test]
        async fn leaves_store_unchanged_when_resolved_again() {
            let settings = MemorySettings::new();
            let calls = AtomicUsize::new(0);

            let (_, snapshot) = resolve_twice(&settings, &calls).await;

            assert_eq!(settings.rows(), snapshot);
        }

        #[tokio::test]
        async fn reseeds_from_probe_when_stored_value_is_unreadable() {
            let settings = settings_with(&[(NEW_TWITCH, "maybe")]);
            let calls = AtomicUsize::new(0);

            resolve_integration_enabled(&settings, &id("twitch"), probe(true, &calls))
                .await
                .unwrap();

            assert_eq!(value_of(&settings, NEW_TWITCH).as_deref(), Some("true"));
        }

        async fn resolve_with_failing_probe(
            settings: &MemorySettings,
        ) -> Result<bool, StorageError> {
            resolve_integration_enabled(settings, &id("twitch"), async {
                Err(StorageError::Connection {
                    reason: "unavailable".to_owned(),
                })
            })
            .await
        }

        #[tokio::test]
        async fn propagates_probe_failure() {
            let settings = MemorySettings::new();

            let result = resolve_with_failing_probe(&settings).await;

            assert!(matches!(result, Err(StorageError::Connection { .. })));
        }

        #[tokio::test]
        async fn persists_nothing_when_probe_fails() {
            let settings = MemorySettings::new();

            resolve_with_failing_probe(&settings).await.unwrap_err();

            assert_eq!(value_of(&settings, NEW_TWITCH), None);
        }
    }

    mod has_credentials_for {
        use super::*;

        #[tokio::test]
        async fn finds_credential_in_own_namespace() {
            let repo = StoredIds(vec!["twitch:broadcaster"]);

            assert!(has_credentials_for(&repo, &id("twitch")).await.unwrap());
        }

        #[rstest]
        #[case::lookalike_prefix(vec!["twitchy:broadcaster", "kick:broadcaster"])]
        #[case::bare_id(vec!["server:bearer", "twitch"])]
        #[case::empty(vec![])]
        #[tokio::test]
        async fn ignores_credentials_outside_own_namespace(#[case] stored: Vec<&'static str>) {
            let repo = StoredIds(stored);

            assert!(!has_credentials_for(&repo, &id("twitch")).await.unwrap());
        }
    }
}
