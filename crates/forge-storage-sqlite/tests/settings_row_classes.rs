#![expect(clippy::expect_used, reason = "test fixtures")]
use std::sync::Arc;

use async_trait::async_trait;
use forge_storage::settings::core_settings::{INTEGRATION_ENABLED, SERVER_OVERLAY_ROOT, THEME};
use forge_storage::test_support::{FAIL_CLOSED_CLASSES, MemorySettings, StoredSettingRow};
use forge_storage::{
    DataProvider, RowClasses, SettingDisclosure, SettingPortability, SettingsRepo,
    write_family_setting, write_setting,
};
use forge_storage_sqlite::SqliteBackend;
use rstest::rstest;

use crate::common;
use common::{Sandboxed, TEST_KEY};

const PORTABLE_KIND: RowClasses = RowClasses {
    portability: SettingPortability::Portable,
    disclosure: SettingDisclosure::Kind,
};
const OVERLAY_CLASSES: RowClasses = RowClasses {
    portability: SettingPortability::MachineLocal,
    disclosure: SettingDisclosure::Presence,
};
const THEME_CLASSES: RowClasses = RowClasses {
    portability: SettingPortability::Portable,
    disclosure: SettingDisclosure::Verbatim,
};
const FOREIGN_CLASSES: RowClasses = RowClasses {
    portability: SettingPortability::RepositoryOwned,
    disclosure: SettingDisclosure::Kind,
};

#[async_trait]
trait Store: Send + Sync {
    fn repo(&self) -> Arc<dyn SettingsRepo>;
    async fn seed(&self, key: &str, value: &str, classes: Option<RowClasses>);
    async fn row(&self, key: &str) -> Option<StoredSettingRow>;
}

#[async_trait]
impl Store for MemorySettings {
    fn repo(&self) -> Arc<dyn SettingsRepo> {
        Arc::new(self.clone())
    }

    async fn seed(&self, key: &str, value: &str, classes: Option<RowClasses>) {
        self.seed_foreign(key, value, classes);
    }

    async fn row(&self, key: &str) -> Option<StoredSettingRow> {
        MemorySettings::row(self, key)
    }
}

#[async_trait]
impl Store for Sandboxed<SqliteBackend> {
    fn repo(&self) -> Arc<dyn SettingsRepo> {
        self.settings_repo()
    }

    async fn seed(&self, key: &str, value: &str, classes: Option<RowClasses>) {
        self.seed_foreign_setting(key, value, classes)
            .await
            .expect("seed a foreign row");
    }

    async fn row(&self, key: &str) -> Option<StoredSettingRow> {
        self.stored_setting_rows()
            .await
            .expect("stored rows")
            .into_iter()
            .find(|row| row.key == key)
    }
}

#[derive(Clone, Copy)]
enum StoreKind {
    Memory,
    Sqlite,
}

async fn store_of(kind: StoreKind) -> Box<dyn Store> {
    match kind {
        StoreKind::Memory => Box::new(MemorySettings::new()),
        StoreKind::Sqlite => Box::new(common::migrated_backend(TEST_KEY).await),
    }
}

fn classes_of(row: Option<StoredSettingRow>) -> Option<RowClasses> {
    row.map(|row| row.classes)
}

#[rstest]
#[case::memory(StoreKind::Memory)]
#[case::sqlite(StoreKind::Sqlite)]
#[tokio::test]
async fn typed_write_restamps_fail_closed_row(#[case] kind: StoreKind) {
    let store = store_of(kind).await;
    store.seed(SERVER_OVERLAY_ROOT.name(), "/old", None).await;
    assert_eq!(
        classes_of(store.row(SERVER_OVERLAY_ROOT.name()).await),
        Some(FAIL_CLOSED_CLASSES)
    );

    write_setting(
        store.repo().as_ref(),
        &SERVER_OVERLAY_ROOT,
        &Some("/new".to_owned()),
    )
    .await
    .expect("typed write");

    let row = store
        .row(SERVER_OVERLAY_ROOT.name())
        .await
        .expect("the row");
    assert_eq!((row.value.as_str(), row.classes), ("/new", OVERLAY_CLASSES));
}

#[rstest]
#[case::memory(StoreKind::Memory)]
#[case::sqlite(StoreKind::Sqlite)]
#[tokio::test]
async fn typed_write_overrides_foreign_classes(#[case] kind: StoreKind) {
    let store = store_of(kind).await;
    store.seed(THEME.name(), "old", Some(FOREIGN_CLASSES)).await;

    write_setting(store.repo().as_ref(), &THEME, &Some("mocha".to_owned()))
        .await
        .expect("typed write");

    assert_eq!(classes_of(store.row("theme").await), Some(THEME_CLASSES));
}

#[rstest]
#[case::memory(StoreKind::Memory)]
#[case::sqlite(StoreKind::Sqlite)]
#[tokio::test]
async fn family_write_stamps_family_classes(#[case] kind: StoreKind) {
    let store = store_of(kind).await;

    write_family_setting(store.repo().as_ref(), &INTEGRATION_ENABLED, "twitch", &true)
        .await
        .expect("family write");

    let row = store
        .row("integration.enabled.twitch")
        .await
        .expect("the row");
    assert_eq!((row.value.as_str(), row.classes), ("true", THEME_CLASSES));
}

#[tokio::test]
async fn optional_text_none_deletes_row() {
    let store = store_of(StoreKind::Sqlite).await;
    write_setting(store.repo().as_ref(), &THEME, &Some("mocha".to_owned()))
        .await
        .expect("typed write");

    write_setting(store.repo().as_ref(), &THEME, &None)
        .await
        .expect("typed clear");

    assert_eq!(store.row("theme").await, None);
}

#[rstest]
#[case::memory(StoreKind::Memory)]
#[case::sqlite(StoreKind::Sqlite)]
#[tokio::test]
async fn seed_without_classes_keeps_existing_classes(#[case] kind: StoreKind) {
    let store = store_of(kind).await;
    store.seed("seed.twice", "1", Some(PORTABLE_KIND)).await;

    store.seed("seed.twice", "2", None).await;

    let row = store.row("seed.twice").await.expect("the row");
    assert_eq!((row.value.as_str(), row.classes), ("2", PORTABLE_KIND));
}

#[tokio::test]
async fn stored_rows_ordered_by_key() {
    let sqlite = common::migrated_backend(TEST_KEY).await;
    for key in ["zz.last", "aa.first", "mm.middle"] {
        sqlite
            .seed_foreign_setting(key, "v", None)
            .await
            .expect("seed");
    }

    let keys: Vec<String> = sqlite
        .stored_setting_rows()
        .await
        .expect("rows")
        .into_iter()
        .map(|row| row.key)
        .filter(|key| key.ends_with(".first") || key.ends_with(".middle") || key.ends_with(".last"))
        .collect();

    assert_eq!(keys, ["aa.first", "mm.middle", "zz.last"]);
}
