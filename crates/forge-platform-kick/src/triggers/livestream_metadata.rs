use forge_events::Event;
use forge_events::EventSource;
use forge_registry::{
    EventFilter, KindPlatformContract, TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor,
    TriggerVariables,
};
use forge_types::{DeclaredVariable, PlatformId, TriggerConfig, Variant, VariantKind};

use super::payload_read;
use crate::vocabulary::fields::stream as fields;
use crate::vocabulary::{event_kinds, trigger_ids, variables};

pub(crate) struct LivestreamMetadataDescriptor;

impl TriggerCatalogEntry for LivestreamMetadataDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Streams
    }

    fn label(&self) -> &str {
        "Livestream metadata"
    }

    fn summary(&self) -> &str {
        "Fires when the Kick channel stream title or category changes"
    }

    fn search_text(&self) -> &str {
        "kick livestream metadata title category edit update stream"
    }

    fn icon_name(&self) -> &str {
        "edit"
    }
}

impl TriggerKindDescriptor for LivestreamMetadataDescriptor {
    fn id(&self) -> &str {
        trigger_ids::LIVESTREAM_METADATA_UPDATED
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::PlatformSpecific(PlatformId::Kick)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Kick),
            kind_prefix: Some(event_kinds::LIVESTREAM_METADATA_UPDATED.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .event_specific(
                    DeclaredVariable {
                        name: variables::livestream::STREAM_TITLE.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| Variant::String(payload_read::text(event, fields::STREAM_TITLE)),
                )
                .event_specific(
                    DeclaredVariable {
                        name: variables::livestream::CATEGORY_ID.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| {
                        Variant::String(payload_read::numeric_id(
                            event.payload.get(fields::CATEGORY),
                            fields::CATEGORY_ID,
                        ))
                    },
                )
                .event_specific(
                    DeclaredVariable {
                        name: variables::livestream::CATEGORY_NAME.to_owned(),
                        kind: VariantKind::String,
                        synthesis: None,
                    },
                    |event| {
                        Variant::String(payload_read::nested_text(
                            event.payload.get(fields::CATEGORY),
                            fields::CATEGORY_NAME,
                        ))
                    },
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use rstest::rstest;
    use serde_json::json;

    mod arg_stack {
        use super::*;

        #[rstest]
        #[case::full(
            json!({
                "stream_title": "New title",
                "category": { "id": 7, "name": "Software & Game Dev" }
            }),
            ["New title", "7", "Software & Game Dev"],
        )]
        #[case::title_only(json!({ "stream_title": "Title only" }), ["Title only", "", ""])]
        #[case::category_id_only(json!({ "category": { "id": 7 } }), ["", "7", ""])]
        fn publishes_title_with_nested_category(
            #[case] payload: serde_json::Value,
            #[case] expected: [&str; 3],
        ) {
            let stack = LivestreamMetadataDescriptor.build_arg_stack(&Event::new(
                EventSource::Kick,
                "kick.livestream.metadata.updated",
                payload,
            ));
            let published = ["stream_title", "category_id", "category_name"]
                .map(|name| stack.get(name).cloned());
            assert_eq!(
                published,
                expected.map(|value| Some(Variant::String(value.to_owned())))
            );
        }
    }
}
