#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::settings::core_settings::{ACCENT, LANGUAGE, THEME};
use forge_storage::{load_setting_rows, read_setting, reset_setting, write_setting};
use forge_storage_sqlite::SqliteSettingsRepo;

use crate::common;
use common::Sandboxed;

async fn setup() -> Sandboxed<SqliteSettingsRepo> {
    let pools = common::migrated_pools().await;
    pools.map(SqliteSettingsRepo::new)
}

async fn with_theme() -> Sandboxed<SqliteSettingsRepo> {
    let repo = setup().await;
    write_setting(&*repo, &THEME, &Some("inter".to_owned()))
        .await
        .expect("set");
    repo
}

#[tokio::test]
async fn load_rows_returns_stored_entries() {
    let repo = setup().await;
    let seeded = load_setting_rows(&*repo).await.expect("load seeded rows");
    write_setting(&*repo, &THEME, &Some("catppuccin_mocha".to_owned()))
        .await
        .expect("set theme");
    write_setting(&*repo, &ACCENT, &Some("lavender".to_owned()))
        .await
        .expect("set accent");

    let rows = load_setting_rows(&*repo).await.expect("load rows");
    let value_of = |name: &str| {
        rows.iter()
            .find(|row| row.key() == name)
            .map(|row| row.value())
    };
    assert_eq!(
        (value_of(THEME.name()), value_of(ACCENT.name()), rows.len()),
        (Some("catppuccin_mocha"), Some("lavender"), seeded.len() + 2)
    );
}

#[tokio::test]
async fn reset_returns_true_when_present() {
    let repo = with_theme().await;

    let deleted = reset_setting(&*repo, &THEME).await.expect("reset");

    assert!(deleted);
}

#[tokio::test]
async fn reset_clears_setting() {
    let repo = with_theme().await;

    reset_setting(&*repo, &THEME).await.expect("reset");

    let got = read_setting(&*repo, &THEME).await.expect("get after reset");
    assert_eq!(got, None);
}

#[tokio::test]
async fn reset_returns_false_when_missing() {
    let repo = setup().await;

    let deleted = reset_setting(&*repo, &THEME).await.expect("reset missing");

    assert!(!deleted);
}

#[tokio::test]
async fn write_overwrites_value() {
    let repo = setup().await;
    write_setting(&*repo, &ACCENT, &Some("lavender".to_owned()))
        .await
        .expect("set 1");

    write_setting(&*repo, &ACCENT, &Some("sky".to_owned()))
        .await
        .expect("set 2");

    let got = read_setting(&*repo, &ACCENT).await.expect("get");
    assert_eq!(got, Some("sky".to_owned()));
}

#[tokio::test]
async fn migrations_seed_language_en() {
    let repo = setup().await;

    let language = read_setting(&*repo, &LANGUAGE).await.expect("read seeded");

    assert_eq!(language, "en");
}
