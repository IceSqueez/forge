use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDeclaration, SetupDraft, SetupOutcome,
    SetupProgress, StoredSetup,
};
use forge_storage::{Setting, SettingsRepo, Tally, read_stored_setting, write_setting};

pub(crate) struct PersistedSetup {
    inner: Arc<dyn IntegrationSetup>,
    tallies: Vec<&'static Setting<Tally>>,
    settings: Arc<dyn SettingsRepo>,
}

impl PersistedSetup {
    pub(crate) fn new(
        inner: Arc<dyn IntegrationSetup>,
        tallies: Vec<&'static Setting<Tally>>,
        settings: Arc<dyn SettingsRepo>,
    ) -> Self {
        Self {
            inner,
            tallies,
            settings,
        }
    }

    fn tally(&self, key: &str) -> Option<&'static Setting<Tally>> {
        self.tallies
            .iter()
            .copied()
            .find(|setting| setting.name() == key)
    }

    pub(crate) async fn restore(&self) {
        for setting in &self.tallies {
            let stored = match read_stored_setting(self.settings.as_ref(), setting).await {
                Ok(Some(stored)) => stored,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(error = %error, setting = setting.name(), "could not read a setup value");
                    continue;
                }
            };
            let Ok(stored) = i64::try_from(stored) else {
                continue;
            };
            if let Err(failure) = self
                .inner
                .adjust(setting.name(), QuickActionFieldValue::Int(stored))
                .await
            {
                tracing::warn!(%failure, setting = setting.name(), "could not restore a setup value");
            }
        }
    }
}

#[async_trait]
impl IntegrationSetup for PersistedSetup {
    fn declaration(&self) -> SetupDeclaration {
        self.inner.declaration()
    }

    async fn stored(&self) -> SetupOutcome<StoredSetup> {
        self.inner.stored().await
    }

    fn probe(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        Arc::clone(&self.inner).probe(draft)
    }

    fn commit(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        Arc::clone(&self.inner).commit(draft)
    }

    async fn forget(&self) -> SetupOutcome<()> {
        self.inner.forget().await
    }

    async fn adjust(
        &self,
        key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        let applied = self.inner.adjust(key, value).await?;
        if let (Some(setting), QuickActionFieldValue::Int(applied)) = (self.tally(key), &applied)
            && let Ok(applied) = u64::try_from(*applied)
            && let Err(error) = write_setting(self.settings.as_ref(), setting, &applied).await
        {
            tracing::warn!(%error, setting = setting.name(), "could not keep a setup value");
        }
        Ok(applied)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_donatello::{
        DEFAULT_POLL_INTERVAL, DONATELLO_POLL_INTERVAL_SECS, DonatelloConfig, DonatelloProvider,
        MAX_POLL_INTERVAL, MIN_POLL_INTERVAL,
    };
    use forge_platform_core::{DonationProvider, PlatformEndpoints};

    use futures_util::StreamExt as _;

    use super::*;
    use crate::test_support::test_backend;

    async fn interval_after_restoring(stored: Option<&str>) -> Duration {
        let (backend, _writes) = test_backend();
        if let Some(stored) = stored {
            backend.seed_raw(&DONATELLO_POLL_INTERVAL_SECS, stored);
        }
        let config = DonatelloConfig::new(&PlatformEndpoints::default());
        let gateway =
            forge_donatello::donatello_gateway(&config, forge_donatello::default_rate_limiter())
                .expect("the gateway builds offline");
        let provider = Arc::new(DonatelloProvider::new(
            config,
            backend.credentials_repo(),
            gateway,
            Arc::new(forge_events::test_support::NullPublisher),
        ));

        PersistedSetup::new(
            Arc::clone(&provider) as Arc<dyn IntegrationSetup>,
            vec![&DONATELLO_POLL_INTERVAL_SECS],
            backend.settings_repo(),
        )
        .restore()
        .await;

        let mut feed = provider.donations();
        let first = feed.next().await;
        assert!(
            matches!(first, Some(Err(_))),
            "without a token the first poll reports the missing token"
        );
        provider.poll_status().poll_interval
    }

    #[tokio::test]
    async fn a_stored_interval_is_applied_and_held_inside_the_allowed_range() {
        for (stored, expected) in [
            ("60", Duration::from_secs(60)),
            (" 45 ", Duration::from_secs(45)),
            ("3", MIN_POLL_INTERVAL),
            ("100000", MAX_POLL_INTERVAL),
        ] {
            assert_eq!(
                interval_after_restoring(Some(stored)).await,
                expected,
                "{stored:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_unreadable_or_missing_interval_leaves_the_default_polling_pace() {
        for stored in [
            None,
            Some(""),
            Some("abc"),
            Some("-5"),
            Some("1.5"),
            Some("99999999999999999999"),
        ] {
            assert_eq!(
                interval_after_restoring(stored).await,
                DEFAULT_POLL_INTERVAL,
                "{stored:?}"
            );
        }
    }
}
