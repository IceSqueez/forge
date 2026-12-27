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
