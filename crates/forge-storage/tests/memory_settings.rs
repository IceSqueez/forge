#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use std::time::Duration;

use forge_storage::settings::core_settings::{
    CREDENTIALS_KEY_LOSS, INTEGRATION_ENABLED, LANGUAGE, THEME, TTS_ENGINE_PARAMS,
};
use forge_storage::test_support::{INJECTED_FAILURE_REASON, MemorySettings, SettingsWrite};
use forge_storage::{
    PlainText, RowClasses, Setting, SettingDisclosure, SettingPortability, StorageError,
    load_setting_rows, read_family_setting, read_setting, read_stored_setting,
    reset_family_setting, reset_setting, write_family_setting, write_setting,
};
use rstest::rstest;
use tokio::task::yield_now;

const HANG_GUARD: Duration = Duration::from_secs(30);
const ABSENCE_PROBE: Duration = Duration::from_millis(20);

const fn note(name: &'static str) -> Setting<PlainText> {
    Setting::new(
        name,
        PlainText { default: "none" },
        SettingPortability::Portable,
        SettingDisclosure::Verbatim,
    )
}

const NOTE: Setting<PlainText> = note("test.note");
const NOTE_B: Setting<PlainText> = note("test.note_b");
const NOTE_C: Setting<PlainText> = note("test.note_c");

async fn put(store: &MemorySettings, setting: &Setting<PlainText>, value: &str) {
    write_setting(store, setting, &value.to_owned())
        .await
        .unwrap();
}

fn is_injected(error: &StorageError) -> bool {
    matches!(error, StorageError::Connection { reason } if reason == INJECTED_FAILURE_REASON)
}

async fn until(condition: impl Fn() -> bool) {
    tokio::time::timeout(HANG_GUARD, async {
        while !condition() {
            yield_now().await;
        }
    })
    .await
    .expect("condition never became true");
}

mod setting_portability {
    use super::*;

    #[rstest]
    #[case::portable(SettingPortability::Portable)]
    #[case::machine_local(SettingPortability::MachineLocal)]
    #[case::repository_owned(SettingPortability::RepositoryOwned)]
    fn from_code_round_trips(#[case] class: SettingPortability) {
        assert_eq!(SettingPortability::from_code(class.code()), Some(class));
    }

    #[rstest]
    #[case::empty("")]
    #[case::title("Portable")]
    #[case::upper("PORTABLE")]
    #[case::leading_space(" portable")]
    #[case::hyphenated("machine-local")]
    #[case::unknown("x")]
    fn from_code_rejects_unknown(#[case] code: &str) {
        assert_eq!(SettingPortability::from_code(code), None);
    }
}

mod setting_disclosure {
    use super::*;

    #[rstest]
    #[case::verbatim(SettingDisclosure::Verbatim)]
    #[case::kind(SettingDisclosure::Kind)]
    #[case::presence(SettingDisclosure::Presence)]
    #[case::withheld(SettingDisclosure::Withheld)]
    fn from_code_round_trips(#[case] class: SettingDisclosure) {
        assert_eq!(SettingDisclosure::from_code(class.code()), Some(class));
    }

    #[rstest]
    #[case::empty("")]
    #[case::title("Verbatim")]
    #[case::leading_space(" kind")]
    #[case::unknown("hidden")]
    #[case::trailing_space("withheld ")]
    fn from_code_rejects_unknown(#[case] code: &str) {
        assert_eq!(SettingDisclosure::from_code(code), None);
    }
}

mod member_key {
    use super::*;

    #[rstest]
    #[case::empty("")]
    #[case::space(" ")]
    #[case::inner_space("a b")]
    #[case::leading_space(" a")]
    #[case::trailing_space("a ")]
    #[case::tab("a\tb")]
    #[case::newline("a\nb")]
    #[case::nul("a\u{0}b")]
    #[case::del("a\u{7f}b")]
    fn rejects_invalid_member(#[case] member: &str) {
        let error = INTEGRATION_ENABLED.member_key(member).unwrap_err();

        assert!(matches!(
            &error,
            StorageError::InvalidSettingMember { family, member: named }
                if family == "integration.enabled." && named == member
        ));
    }

    #[rstest]
    #[case::ascii("twitch")]
    #[case::cyrillic("ключ")]
    #[case::punctuated("a.b-c_d")]
    #[case::colon("x:y")]
    fn accepts_member(#[case] member: &str) {
        assert_eq!(
            INTEGRATION_ENABLED.member_key(member).unwrap(),
            format!("integration.enabled.{member}")
        );
    }
}

mod family_setting {
    use super::*;

    fn is_invalid_member<T>(result: &Result<T, StorageError>) -> bool {
        matches!(result, Err(StorageError::InvalidSettingMember { .. }))
    }

    #[tokio::test]
    async fn write_rejects_invalid_member() {
        let store = MemorySettings::new();

        let write = write_family_setting(&store, &INTEGRATION_ENABLED, "a b", &true).await;

        assert!(is_invalid_member(&write));
    }

    #[tokio::test]
    async fn read_rejects_invalid_member() {
        let store = MemorySettings::new();

        let read = read_family_setting(&store, &INTEGRATION_ENABLED, "").await;

        assert!(is_invalid_member(&read));
    }

    #[tokio::test]
    async fn reset_rejects_invalid_member() {
        let store = MemorySettings::new();

        let reset = reset_family_setting(&store, &INTEGRATION_ENABLED, "a\tb").await;

        assert!(is_invalid_member(&reset));
    }

    #[test]
    fn seed_rejects_invalid_member() {
        let store = MemorySettings::new();

        let seed = store.seed_family(&INTEGRATION_ENABLED, "", &true);

        assert!(is_invalid_member(&seed));
    }

    #[tokio::test]
    async fn write_stores_nothing_when_member_is_invalid() {
        let store = MemorySettings::new();

        write_family_setting(&store, &INTEGRATION_ENABLED, "a b", &true)
            .await
            .unwrap_err();

        assert_eq!((store.rows().len(), store.write_log().len()), (0, 0));
    }
}

mod optional_text {
    use super::*;

    async fn store_after_clearing_theme() -> MemorySettings {
        let store = MemorySettings::new();
        write_setting(&store, &THEME, &Some("mocha".to_owned()))
            .await
            .unwrap();
        write_setting(&store, &THEME, &None).await.unwrap();
        store
    }

    #[tokio::test]
    async fn write_none_deletes_row() {
        let store = store_after_clearing_theme().await;

        assert_eq!(store.row("theme"), None);
    }

    #[tokio::test]
    async fn write_none_logs_delete() {
        let store = store_after_clearing_theme().await;

        assert!(matches!(
            store.write_log().last(),
            Some(SettingsWrite::Delete { key }) if key == "theme"
        ));
    }
}

mod choice {
    use super::*;

    async fn store_with_ukrainian() -> MemorySettings {
        let store = MemorySettings::new();
        write_setting(&store, &LANGUAGE, &"uk".to_owned())
            .await
            .unwrap();
        store
    }

    #[rstest]
    #[case::other_language("de")]
    #[case::upper("UK")]
    #[case::empty("")]
    #[case::padded("uk ")]
    #[tokio::test]
    async fn write_rejects_unlisted_value(#[case] value: &str) {
        let store = store_with_ukrainian().await;

        let error = write_setting(&store, &LANGUAGE, &value.to_owned())
            .await
            .unwrap_err();

        assert!(
            matches!(&error, StorageError::UnstorableSetting { key } if key == LANGUAGE.name())
        );
    }

    #[tokio::test]
    async fn write_keeps_stored_row_when_value_is_unlisted() {
        let store = store_with_ukrainian().await;

        write_setting(&store, &LANGUAGE, &"de".to_owned())
            .await
            .unwrap_err();

        assert_eq!(store.row(LANGUAGE.name()).unwrap().value, "uk");
    }

    #[tokio::test]
    async fn read_returns_default_when_stored_value_is_unlisted() {
        let store = MemorySettings::new();
        store.seed_foreign(LANGUAGE.name(), "de", None);

        assert_eq!(read_setting(&store, &LANGUAGE).await.unwrap(), "en");
    }
}

mod seed {
    use super::*;

    #[test]
    fn deletes_row_when_value_is_none() {
        let store = MemorySettings::new();
        store.seed(&THEME, &Some("mocha".to_owned())).unwrap();

        store.seed(&THEME, &None).unwrap();

        assert_eq!(store.row("theme"), None);
    }

    #[test]
    fn rejects_unstorable_value() {
        let store = MemorySettings::new();

        let unstorable = store.seed(&LANGUAGE, &"de".to_owned());

        assert!(matches!(
            unstorable,
            Err(StorageError::UnstorableSetting { .. })
        ));
    }

    #[test]
    fn skips_write_log() {
        let store = MemorySettings::new();

        store.seed(&THEME, &Some("mocha".to_owned())).unwrap();

        assert_eq!(store.write_log(), Vec::new());
    }

    #[test]
    fn ignores_write_faults() {
        let store = MemorySettings::new();
        store.fail_writes(true);

        store
            .seed_family(&INTEGRATION_ENABLED, "twitch", &true)
            .unwrap();

        assert!(store.row("integration.enabled.twitch").is_some());
    }

    #[test]
    fn raw_family_stores_text_verbatim() {
        let store = MemorySettings::new();

        store
            .seed_raw_family(&TTS_ENGINE_PARAMS, "piper", "{not json")
            .unwrap();

        assert_eq!(
            store.row("tts.engine_params.piper").unwrap().value,
            "{not json"
        );
    }

    #[test]
    fn stamps_declared_classes() {
        let store = MemorySettings::new();

        store
            .seed_raw_family(&TTS_ENGINE_PARAMS, "piper", "{not json")
            .unwrap();

        assert_eq!(
            store.row("tts.engine_params.piper").unwrap().classes,
            RowClasses {
                portability: SettingPortability::Portable,
                disclosure: SettingDisclosure::Verbatim,
            }
        );
    }
}

mod fail_reads {
    use super::*;

    fn failing_store() -> MemorySettings {
        let store = MemorySettings::new();
        store.seed_raw(&NOTE, "v");
        store.fail_reads(true);
        store
    }

    #[tokio::test]
    async fn fails_single_read() {
        let error = read_stored_setting(&failing_store(), &NOTE)
            .await
            .unwrap_err();

        assert!(is_injected(&error));
    }

    #[tokio::test]
    async fn fails_row_load() {
        let error = load_setting_rows(&failing_store()).await.unwrap_err();

        assert!(is_injected(&error));
    }

    #[tokio::test]
    async fn allows_writes() {
        let write = write_setting(&failing_store(), &NOTE_B, &"v2".to_owned()).await;

        assert!(write.is_ok());
    }

    #[tokio::test]
    async fn recovers_when_cleared() {
        let store = failing_store();

        store.fail_reads(false);

        assert_eq!(
            read_stored_setting(&store, &NOTE).await.unwrap().as_deref(),
            Some("v")
        );
    }
}

mod fail_writes {
    use super::*;

    fn failing_store() -> MemorySettings {
        let store = MemorySettings::new();
        store.seed_raw(&NOTE, "1");
        store.fail_writes(true);
        store
    }

    #[tokio::test]
    async fn rejects_overwrite() {
        let error = write_setting(&failing_store(), &NOTE, &"2".to_owned())
            .await
            .unwrap_err();

        assert!(is_injected(&error));
    }

    #[tokio::test]
    async fn rejects_delete() {
        let error = reset_setting(&failing_store(), &NOTE).await.unwrap_err();

        assert!(is_injected(&error));
    }

    #[tokio::test]
    async fn rejects_fresh_write() {
        let error = write_setting(&failing_store(), &THEME, &Some("x".to_owned()))
            .await
            .unwrap_err();

        assert!(is_injected(&error));
    }

    async fn store_after_refused_writes() -> MemorySettings {
        let store = failing_store();
        write_setting(&store, &NOTE, &"2".to_owned())
            .await
            .unwrap_err();
        reset_setting(&store, &NOTE).await.unwrap_err();
        write_setting(&store, &THEME, &Some("x".to_owned()))
            .await
            .unwrap_err();
        store
    }

    #[tokio::test]
    async fn keeps_existing_row() {
        let store = store_after_refused_writes().await;

        assert_eq!(store.row(NOTE.name()).unwrap().value, "1");
    }

    #[tokio::test]
    async fn adds_no_row() {
        let store = store_after_refused_writes().await;

        assert!(store.row("theme").is_none());
    }

    #[tokio::test]
    async fn logs_nothing() {
        let store = store_after_refused_writes().await;

        assert_eq!(store.write_log(), Vec::new());
    }

    #[tokio::test]
    async fn recovers_when_cleared() {
        let store = store_after_refused_writes().await;

        store.fail_writes(false);
        put(&store, &NOTE, "3").await;

        assert_eq!(store.write_log().len(), 1);
    }
}

mod write_log {
    use super::*;

    #[tokio::test]
    async fn records_successful_writes_in_call_order() {
        let store = MemorySettings::new();
        store.fail_writes(true);
        write_setting(&store, &NOTE_B, &"x".to_owned())
            .await
            .unwrap_err();
        store.fail_writes(false);

        put(&store, &NOTE, "1").await;
        write_setting(&store, &THEME, &Some("mocha".to_owned()))
            .await
            .unwrap();
        reset_setting(&store, &NOTE).await.unwrap();

        assert_eq!(
            store.write_log(),
            vec![
                SettingsWrite::Put {
                    key: NOTE.name().to_owned(),
                    value: "1".to_owned(),
                    classes: RowClasses::from(&NOTE.spec()),
                },
                SettingsWrite::Put {
                    key: "theme".to_owned(),
                    value: "mocha".to_owned(),
                    classes: RowClasses::from(&THEME.spec()),
                },
                SettingsWrite::Delete {
                    key: NOTE.name().to_owned()
                },
            ]
        );
    }
}

mod hold_writes {
    use super::*;

    fn spawn_held_write(
        store: &MemorySettings,
    ) -> tokio::task::JoinHandle<Result<(), StorageError>> {
        store.hold_writes();
        tokio::spawn({
            let store = store.clone();
            async move { write_setting(&store, &NOTE, &"v".to_owned()).await }
        })
    }

    #[tokio::test]
    async fn keeps_write_invisible_until_released() {
        let store = MemorySettings::new();
        let writer = spawn_held_write(&store);
        until(|| store.peak_concurrent_writes() == 1).await;
        yield_now().await;

        assert_eq!(
            (
                writer.is_finished(),
                store.row(NOTE.name()),
                store.write_log()
            ),
            (false, None, Vec::new())
        );
    }

    #[tokio::test]
    async fn lands_write_when_released() {
        let store = MemorySettings::new();
        let writer = spawn_held_write(&store);
        until(|| store.peak_concurrent_writes() == 1).await;

        store.release_writes();
        writer.await.unwrap().unwrap();

        assert_eq!(store.row(NOTE.name()).unwrap().value, "v");
    }
}

mod peak_concurrent_writes {
    use super::*;

    #[tokio::test]
    async fn counts_one_for_sequential_writes() {
        let store = MemorySettings::new();
        for setting in [&NOTE, &NOTE_B, &NOTE_C] {
            put(&store, setting, "x").await;
        }

        assert_eq!(store.peak_concurrent_writes(), 1);
    }

    #[tokio::test]
    async fn counts_simultaneously_pending_writes() {
        let store = MemorySettings::new();
        store.hold_writes();
        let writers: Vec<_> = [NOTE, NOTE_B, NOTE_C]
            .into_iter()
            .map(|setting| {
                let store = store.clone();
                tokio::spawn(async move { write_setting(&store, &setting, &"x".to_owned()).await })
            })
            .collect();
        until(|| store.peak_concurrent_writes() == 3).await;
        store.release_writes();
        for writer in writers {
            writer.await.unwrap().unwrap();
        }

        assert_eq!(store.peak_concurrent_writes(), 3);
    }

    #[tokio::test]
    async fn excludes_failed_write_from_in_flight_count() {
        let store = MemorySettings::new();
        store.fail_writes(true);
        write_setting(&store, &NOTE, &"x".to_owned())
            .await
            .unwrap_err();
        store.fail_writes(false);
        put(&store, &NOTE_B, "x").await;

        assert_eq!(store.peak_concurrent_writes(), 1);
    }
}

mod hold_reads {
    use super::*;

    async fn started_held_read(
        store: &MemorySettings,
    ) -> tokio::task::JoinHandle<Result<Option<String>, StorageError>> {
        store.seed_raw(&NOTE, "v");
        store.hold_reads();
        let reader = tokio::spawn({
            let store = store.clone();
            async move { read_stored_setting(&store, &NOTE).await }
        });
        tokio::time::timeout(HANG_GUARD, store.wait_for_read_start())
            .await
            .expect("the read never started");
        reader
    }

    #[tokio::test]
    async fn keeps_read_pending_until_released() {
        let store = MemorySettings::new();
        let reader = started_held_read(&store).await;
        yield_now().await;

        assert!(!reader.is_finished());
    }

    #[tokio::test]
    async fn completes_read_when_released() {
        let store = MemorySettings::new();
        let reader = started_held_read(&store).await;

        store.release_reads();

        assert_eq!(reader.await.unwrap().unwrap().as_deref(), Some("v"));
    }
}

mod wait_for_read_start {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn stays_pending_when_no_read_issued() {
        let store = MemorySettings::new();
        store.seed_raw(&NOTE, "v");
        put(&store, &NOTE, "w").await;

        let outcome = tokio::time::timeout(ABSENCE_PROBE, store.wait_for_read_start()).await;

        assert!(outcome.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn releases_once_per_read() {
        let store = MemorySettings::new();
        read_setting(&store, &NOTE).await.unwrap();
        read_setting(&store, &NOTE_B).await.unwrap();

        store.wait_for_read_start().await;
        store.wait_for_read_start().await;
        let third = tokio::time::timeout(ABSENCE_PROBE, store.wait_for_read_start()).await;

        assert!(third.is_err());
    }
}

mod tally {
    use super::*;

    #[rstest]
    #[case::zero(0)]
    #[case::one(1)]
    #[case::u64_max(u64::MAX)]
    #[tokio::test]
    async fn round_trips_value(#[case] value: u64) {
        let store = MemorySettings::new();
        write_setting(&store, &CREDENTIALS_KEY_LOSS, &value)
            .await
            .unwrap();

        assert_eq!(
            read_setting(&store, &CREDENTIALS_KEY_LOSS).await.unwrap(),
            value
        );
    }

    #[rstest]
    #[case::negative("-1")]
    #[case::fraction("1.5")]
    #[case::empty("")]
    #[case::overflow("18446744073709551616")]
    #[case::word("abc")]
    #[tokio::test]
    async fn read_returns_default_when_not_count(#[case] stored: &str) {
        let store = MemorySettings::new();
        store.seed_foreign(CREDENTIALS_KEY_LOSS.name(), stored, None);

        assert_eq!(
            read_setting(&store, &CREDENTIALS_KEY_LOSS).await.unwrap(),
            0
        );
    }
}

mod plain_text {
    use super::*;

    #[rstest]
    #[case::empty("")]
    #[case::padded(" padded ")]
    #[case::crlf("line1\r\nline2")]
    #[case::cyrillic("Привіт")]
    #[tokio::test]
    async fn round_trips_verbatim(#[case] value: &str) {
        let store = MemorySettings::new();
        put(&store, &NOTE, value).await;

        assert_eq!(read_setting(&store, &NOTE).await.unwrap(), value);
    }

    #[tokio::test]
    async fn stores_row_for_empty_value() {
        let store = MemorySettings::new();

        put(&store, &NOTE, "").await;

        assert!(store.row(NOTE.name()).is_some());
    }
}
