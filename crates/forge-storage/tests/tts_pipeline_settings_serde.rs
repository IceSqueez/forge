#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::TtsPipelineSettings;
use rstest::rstest;

fn restored_without(field: &str, settings: &TtsPipelineSettings) -> TtsPipelineSettings {
    let mut serialized = serde_json::to_value(settings).expect("serialize settings");
    serialized
        .as_object_mut()
        .expect("settings serialize as an object")
        .remove(field)
        .expect("field is serialized");
    serde_json::from_value(serialized).expect("settings without the field still deserialize")
}

mod tts_pipeline_settings {
    use super::*;

    #[test]
    fn strip_emoji_defaults_off_when_field_missing() {
        let with_flag = TtsPipelineSettings {
            strip_emoji: true,
            ..TtsPipelineSettings::default()
        };

        assert!(!restored_without("strip_emoji", &with_flag).strip_emoji);
    }

    #[rstest]
    #[case::skip_prefix_enabled("skip_prefix_enabled", |s: &TtsPipelineSettings| s.skip_prefix_enabled)]
    #[case::output_max_duration_enabled(
        "output_max_duration_enabled",
        |s: &TtsPipelineSettings| s.output_max_duration_enabled
    )]
    fn row_switch_defaults_on_when_field_missing(
        #[case] field: &str,
        #[case] switch: fn(&TtsPipelineSettings) -> bool,
    ) {
        let switched_off = TtsPipelineSettings {
            skip_prefix_enabled: false,
            output_max_duration_enabled: false,
            ..TtsPipelineSettings::default()
        };

        assert!(switch(&restored_without(field, &switched_off)));
    }
}
