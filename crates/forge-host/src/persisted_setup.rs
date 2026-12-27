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
    use std::sync::Mutex;

    use forge_platform_core::{SetupFailure, SetupStep};
    use forge_storage::SettingDisclosure::Withheld;
    use forge_storage::SettingPortability::Portable;
    use forge_types::{MessageCode, RecoverMutex};
    use rstest::rstest;

    use super::*;
    use crate::test_support::{ReadFault, test_backend, writes_to};

    static INTERVAL: Setting<Tally> = Setting::new(
        "tests.setup.interval_secs",
        Tally { default: 0 },
        Portable,
        Withheld,
    );
    const APPLIED: i64 = 30;
    const UNTRACKED: &str = "tests.setup.untracked";

    fn refused() -> SetupFailure {
        SetupFailure::new(MessageCode::from_static("tests", "refused"))
    }

    struct RecordingSetup {
        applies: SetupOutcome<QuickActionFieldValue>,
        adjusted: Mutex<Vec<(String, QuickActionFieldValue)>>,
    }

    impl RecordingSetup {
        fn applying(applies: SetupOutcome<QuickActionFieldValue>) -> Arc<Self> {
            Arc::new(Self {
                applies,
                adjusted: Mutex::default(),
            })
        }

        fn adjusted(&self) -> Vec<(String, QuickActionFieldValue)> {
            self.adjusted.lock_recover().clone()
        }
    }

    #[async_trait]
    impl IntegrationSetup for RecordingSetup {
        fn declaration(&self) -> SetupDeclaration {
            SetupDeclaration {
                fields: Vec::new(),
                live_settings: Vec::new(),
                target_choice: None,
                probes: false,
                forgets: false,
            }
        }

        async fn stored(&self) -> SetupOutcome<StoredSetup> {
            Ok(StoredSetup::default())
        }

        fn probe(self: Arc<Self>, _draft: SetupDraft) -> SetupProgress {
            SetupProgress::settling(async { SetupStep::Busy })
        }

        fn commit(self: Arc<Self>, _draft: SetupDraft) -> SetupProgress {
            SetupProgress::settling(async { SetupStep::Busy })
        }

        async fn forget(&self) -> SetupOutcome<()> {
            Ok(())
        }

        async fn adjust(
            &self,
            key: &str,
            value: QuickActionFieldValue,
        ) -> SetupOutcome<QuickActionFieldValue> {
            self.adjusted.lock_recover().push((key.to_owned(), value));
            self.applies.clone()
        }
    }

    fn persisted(inner: &Arc<RecordingSetup>, settings: Arc<dyn SettingsRepo>) -> PersistedSetup {
        PersistedSetup::new(
            Arc::clone(inner) as Arc<dyn IntegrationSetup>,
            vec![&INTERVAL],
            settings,
        )
    }

    mod restore {
        use super::*;

        #[tokio::test]
        async fn hands_stored_value_to_setup() {
            let (backend, _writes) = test_backend();
            backend.seed_raw(&INTERVAL, "60");
            let inner = RecordingSetup::applying(Ok(QuickActionFieldValue::Int(60)));

            persisted(&inner, backend.settings_repo()).restore().await;

            assert_eq!(
                inner.adjusted(),
                vec![(INTERVAL.name().to_owned(), QuickActionFieldValue::Int(60))]
            );
        }

        #[rstest]
        #[case::nothing_stored(None)]
        #[case::undecodable(Some("abc"))]
        #[case::beyond_signed_range(Some("18446744073709551615"))]
        #[tokio::test]
        async fn leaves_setup_untouched_without_usable_value(#[case] stored: Option<&str>) {
            let (backend, _writes) = test_backend();
            if let Some(stored) = stored {
                backend.seed_raw(&INTERVAL, stored);
            }
            let inner = RecordingSetup::applying(Ok(QuickActionFieldValue::Int(APPLIED)));

            persisted(&inner, backend.settings_repo()).restore().await;

            assert_eq!(inner.adjusted(), Vec::new());
        }

        #[tokio::test]
        async fn leaves_setup_untouched_when_setting_cannot_be_read() {
            let (backend, _writes) = test_backend();
            backend.seed_raw(&INTERVAL, "60");
            backend.fault_reads(INTERVAL.name(), ReadFault::Fails);
            let inner = RecordingSetup::applying(Ok(QuickActionFieldValue::Int(APPLIED)));

            persisted(&inner, backend.settings_repo()).restore().await;

            assert_eq!(inner.adjusted(), Vec::new());
        }
    }

    mod adjust {
        use super::*;

        #[tokio::test]
        async fn keeps_value_setup_applied_rather_than_requested() {
            let (backend, mut writes) = test_backend();
            let inner = RecordingSetup::applying(Ok(QuickActionFieldValue::Int(APPLIED)));

            persisted(&inner, backend.settings_repo())
                .adjust(INTERVAL.name(), QuickActionFieldValue::Int(3))
                .await
                .unwrap();

            assert_eq!(
                writes_to(&mut writes, INTERVAL.name()),
                [APPLIED.to_string()]
            );
        }

        #[tokio::test]
        async fn returns_value_setup_applied() {
            let (backend, _writes) = test_backend();
            let inner = RecordingSetup::applying(Ok(QuickActionFieldValue::Int(APPLIED)));

            let applied = persisted(&inner, backend.settings_repo())
                .adjust(INTERVAL.name(), QuickActionFieldValue::Int(3))
                .await;

            assert_eq!(applied, Ok(QuickActionFieldValue::Int(APPLIED)));
        }

        #[rstest]
        #[case::untracked_key(UNTRACKED, Ok(QuickActionFieldValue::Int(APPLIED)))]
        #[case::refused_by_setup(INTERVAL.name(), Err(refused()))]
        #[case::negative_value(INTERVAL.name(), Ok(QuickActionFieldValue::Int(-1)))]
        #[case::non_integer_value(
            INTERVAL.name(),
            Ok(QuickActionFieldValue::Text("30".to_owned()))
        )]
        #[tokio::test]
        async fn keeps_nothing_without_storable_tally(
            #[case] key: &str,
            #[case] applies: SetupOutcome<QuickActionFieldValue>,
        ) {
            let (backend, mut writes) = test_backend();
            let inner = RecordingSetup::applying(applies);

            let _applied = persisted(&inner, backend.settings_repo())
                .adjust(key, QuickActionFieldValue::Int(3))
                .await;

            assert_eq!(writes_to(&mut writes, key), Vec::<String>::new());
        }

        #[tokio::test]
        async fn passes_on_refusal_from_setup() {
            let (backend, _writes) = test_backend();
            let inner = RecordingSetup::applying(Err(refused()));

            let applied = persisted(&inner, backend.settings_repo())
                .adjust(INTERVAL.name(), QuickActionFieldValue::Int(3))
                .await;

            assert_eq!(applied, Err(refused()));
        }

        #[tokio::test]
        async fn returns_applied_value_when_setting_cannot_be_kept() {
            let (backend, _writes) = test_backend();
            backend.fail_writes(INTERVAL.name());
            let inner = RecordingSetup::applying(Ok(QuickActionFieldValue::Int(APPLIED)));

            let applied = persisted(&inner, backend.settings_repo())
                .adjust(INTERVAL.name(), QuickActionFieldValue::Int(3))
                .await;

            assert_eq!(applied, Ok(QuickActionFieldValue::Int(APPLIED)));
        }
    }
}
