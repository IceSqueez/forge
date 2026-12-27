use forge_hotkey::{DEFAULT_HOLD_CEILING_SECS, HOLD_CEILING, load_hold_ceiling, save_hold_ceiling};
use forge_storage::test_support::MemorySettings;
use rstest::rstest;

mod load_hold_ceiling {
    use super::*;

    #[tokio::test]
    async fn defaults_on_when_unset() {
        let settings = MemorySettings::new();

        assert_eq!(
            load_hold_ceiling(&settings).await,
            Some(DEFAULT_HOLD_CEILING_SECS)
        );
    }

    #[rstest]
    #[case::zero_off("0", None)]
    #[case::one("1", Some(1))]
    #[case::forty_five("45", Some(45))]
    #[case::padded(" 45 ", Some(45))]
    #[case::hour("3600", Some(3600))]
    #[case::empty_default("", Some(DEFAULT_HOLD_CEILING_SECS))]
    #[case::negative_default("-1", Some(DEFAULT_HOLD_CEILING_SECS))]
    #[case::suffixed_default("30s", Some(DEFAULT_HOLD_CEILING_SECS))]
    #[tokio::test]
    async fn reads_stored_value(#[case] stored: &str, #[case] expected: Option<u64>) {
        let settings = MemorySettings::new();
        settings.seed_raw(&HOLD_CEILING, stored);

        assert_eq!(load_hold_ceiling(&settings).await, expected);
    }
}

mod save_hold_ceiling {
    use super::*;

    #[rstest]
    #[case::off(None)]
    #[case::forty_five(Some(45))]
    #[tokio::test]
    async fn round_trips(#[case] ceiling: Option<u64>) {
        let settings = MemorySettings::new();

        save_hold_ceiling(&settings, ceiling).await.unwrap();

        assert_eq!(load_hold_ceiling(&settings).await, ceiling);
    }
}
