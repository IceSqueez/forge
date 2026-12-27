use forge_events::Event;
use forge_registry::{FormField, SubActionConfigExt};
use forge_types::{TriggerConfig, UserText};

use crate::vocabulary::fields::audio as fields;
use crate::vocabulary::{messages, picker_keys};

const SOURCE_NAME_KEY: &str = "source_name";

pub(super) fn config_fields() -> Vec<FormField> {
    vec![FormField::Optional {
        key: SOURCE_NAME_KEY,
        label: "Source name (leave empty to match any)",
        inner: Box::new(FormField::DynamicSelect {
            key: SOURCE_NAME_KEY,
            label: "Source name",
            options_key: picker_keys::AUDIO_INPUT_NAMES,
        }),
    }]
}

pub(super) fn condition_display(config: &TriggerConfig) -> UserText {
    match config.str_nonempty(SOURCE_NAME_KEY) {
        Some(source) => messages::condition_source(source).into(),
        None => messages::CONDITION_ANY_SOURCE.into(),
    }
}

pub(super) fn source_name_matches(config: &TriggerConfig, event: &Event) -> bool {
    match config.str_nonempty(SOURCE_NAME_KEY) {
        Some(source) => {
            event
                .payload
                .get(fields::SOURCE_NAME)
                .and_then(serde_json::Value::as_str)
                == Some(source)
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_events::EventSource;
    use forge_types::Variant;
    use rstest::rstest;
    use serde_json::{Value, json};

    fn config(source: Option<&str>) -> TriggerConfig {
        source
            .map(|source| {
                (
                    SOURCE_NAME_KEY.to_owned(),
                    Variant::String(source.to_owned()),
                )
            })
            .into_iter()
            .collect()
    }

    fn event(payload: Value) -> Event {
        Event::new(EventSource::Obs, "obs.audio.source_mute_changed", payload)
    }

    mod source_name_matches {
        use super::*;

        #[rstest]
        #[case::unset_filter(None)]
        #[case::empty_filter(Some(""))]
        fn admits_any_source_when_filter_is_blank(#[case] filter: Option<&str>) {
            assert!(source_name_matches(
                &config(filter),
                &event(json!({ "source_name": "Desktop" }))
            ));
        }

        #[rstest]
        #[case::same_source(json!({ "source_name": "Mic" }), true)]
        #[case::other_source(json!({ "source_name": "Desktop" }), false)]
        #[case::no_source_name(json!({}), false)]
        fn admits_only_named_source(#[case] payload: Value, #[case] expected: bool) {
            assert_eq!(
                source_name_matches(&config(Some("Mic")), &event(payload)),
                expected
            );
        }
    }

    mod condition_display {
        use super::*;

        #[rstest]
        #[case::unset_filter(None, messages::CONDITION_ANY_SOURCE.into())]
        #[case::named_source(Some("Mic"), messages::condition_source("Mic").into())]
        fn describes_source_filter(#[case] source: Option<&str>, #[case] expected: UserText) {
            assert_eq!(condition_display(&config(source)), expected);
        }
    }
}
