#![expect(clippy::unwrap_used, reason = "test fixtures")]
use forge_storage::settings::core_settings::{
    AUDIO_VOICE_GATE_HOLD_MS, AUDIO_VOICE_GATE_THRESHOLD, CHAT_HISTORY_DISPLAY_LIMIT,
    CHAT_HISTORY_PER_VIEWER_LIMIT, TTS_MASTER_VOLUME,
};
use forge_storage::test_support::MemorySettings;
use forge_storage::{Count, Level, Setting, SettingCodec, read_setting, write_setting};
use rstest::rstest;

async fn stored_after_write<C: SettingCodec>(setting: &Setting<C>, value: &C::Value) -> String {
    let repo = MemorySettings::new();
    write_setting(&repo, setting, value).await.unwrap();
    repo.row(setting.name()).unwrap().value
}

async fn read_back<C: SettingCodec>(setting: &Setting<C>, raw: &str) -> C::Value {
    let repo = MemorySettings::new();
    repo.seed_raw(setting, raw);
    read_setting(&repo, setting).await.unwrap()
}

mod core_counts {
    use super::*;

    #[rstest]
    #[case::display_limit_below_min(&CHAT_HISTORY_DISPLAY_LIMIT, 0, "1")]
    #[case::display_limit_at_min(&CHAT_HISTORY_DISPLAY_LIMIT, 1, "1")]
    #[case::display_limit_at_max(&CHAT_HISTORY_DISPLAY_LIMIT, 10_000, "10000")]
    #[case::display_limit_above_max(&CHAT_HISTORY_DISPLAY_LIMIT, 10_001, "10000")]
    #[case::hold_ms_at_min(&AUDIO_VOICE_GATE_HOLD_MS, 0, "0")]
    #[case::hold_ms_at_max(&AUDIO_VOICE_GATE_HOLD_MS, 10_000, "10000")]
    #[case::hold_ms_above_max(&AUDIO_VOICE_GATE_HOLD_MS, 10_001, "10000")]
    #[case::hold_ms_u32_max(&AUDIO_VOICE_GATE_HOLD_MS, u32::MAX, "10000")]
    #[case::per_viewer_unlimited(&CHAT_HISTORY_PER_VIEWER_LIMIT, 0, "0")]
    #[case::per_viewer_at_min(&CHAT_HISTORY_PER_VIEWER_LIMIT, 1, "1")]
    #[case::per_viewer_at_max(&CHAT_HISTORY_PER_VIEWER_LIMIT, 10_000, "10000")]
    #[case::per_viewer_above_max(&CHAT_HISTORY_PER_VIEWER_LIMIT, 10_001, "10000")]
    #[case::per_viewer_u32_max(&CHAT_HISTORY_PER_VIEWER_LIMIT, u32::MAX, "10000")]
    #[tokio::test]
    async fn write_clamps_to_declared_range(
        #[case] setting: &Setting<Count>,
        #[case] value: u32,
        #[case] stored: &str,
    ) {
        assert_eq!(stored_after_write(setting, &value).await, stored);
    }

    #[rstest]
    #[case::display_limit_below_min(&CHAT_HISTORY_DISPLAY_LIMIT, "0", 1)]
    #[case::display_limit_at_min(&CHAT_HISTORY_DISPLAY_LIMIT, "1", 1)]
    #[case::display_limit_at_max(&CHAT_HISTORY_DISPLAY_LIMIT, "10000", 10_000)]
    #[case::display_limit_above_max(&CHAT_HISTORY_DISPLAY_LIMIT, "10001", 10_000)]
    #[case::hold_ms_at_min(&AUDIO_VOICE_GATE_HOLD_MS, "0", 0)]
    #[case::hold_ms_at_max(&AUDIO_VOICE_GATE_HOLD_MS, "10000", 10_000)]
    #[case::hold_ms_above_max(&AUDIO_VOICE_GATE_HOLD_MS, "10001", 10_000)]
    #[case::per_viewer_unlimited(&CHAT_HISTORY_PER_VIEWER_LIMIT, "0", 0)]
    #[case::per_viewer_in_range(&CHAT_HISTORY_PER_VIEWER_LIMIT, "20", 20)]
    #[case::per_viewer_at_max(&CHAT_HISTORY_PER_VIEWER_LIMIT, "10000", 10_000)]
    #[case::per_viewer_above_max(&CHAT_HISTORY_PER_VIEWER_LIMIT, "10001", 10_000)]
    #[tokio::test]
    async fn read_clamps_to_declared_range(
        #[case] setting: &Setting<Count>,
        #[case] raw: &str,
        #[case] expected: u32,
    ) {
        assert_eq!(read_back(setting, raw).await, expected);
    }
}

mod core_levels {
    use super::*;

    #[rstest]
    #[case::master_volume_below_silent(&TTS_MASTER_VOLUME, "-0.5", 0.0)]
    #[case::master_volume_above_full(&TTS_MASTER_VOLUME, "1.5", 1.0)]
    #[case::voice_gate_below_silent(&AUDIO_VOICE_GATE_THRESHOLD, "-0.5", 0.0)]
    #[case::voice_gate_above_full(&AUDIO_VOICE_GATE_THRESHOLD, "1.5", 1.0)]
    #[tokio::test]
    async fn read_clamps_to_unit_range(
        #[case] setting: &Setting<Level>,
        #[case] raw: &str,
        #[case] expected: f32,
    ) {
        assert_eq!(read_back(setting, raw).await, expected);
    }

    #[rstest]
    #[case::master_volume_below_silent(&TTS_MASTER_VOLUME, -0.5, "0")]
    #[case::master_volume_above_full(&TTS_MASTER_VOLUME, 1.5, "1")]
    #[case::voice_gate_below_silent(&AUDIO_VOICE_GATE_THRESHOLD, -0.5, "0")]
    #[case::voice_gate_above_full(&AUDIO_VOICE_GATE_THRESHOLD, 1.5, "1")]
    #[tokio::test]
    async fn write_clamps_to_unit_range(
        #[case] setting: &Setting<Level>,
        #[case] value: f32,
        #[case] stored: &str,
    ) {
        assert_eq!(stored_after_write(setting, &value).await, stored);
    }

    #[rstest]
    #[case::master_volume(&TTS_MASTER_VOLUME, 1.0)]
    #[case::voice_gate_threshold(&AUDIO_VOICE_GATE_THRESHOLD, 0.15)]
    #[tokio::test]
    async fn read_returns_declared_default_when_non_finite(
        #[case] setting: &Setting<Level>,
        #[case] default: f32,
    ) {
        assert_eq!(read_back(setting, "NaN").await, default);
    }
}
