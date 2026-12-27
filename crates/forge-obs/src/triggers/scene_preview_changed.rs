use forge_events::Event;
use forge_events::EventSource;
use forge_registry::TriggerVariables;
use forge_registry::{
    EventTriggerSpec, EventVariable, TriggerCondition, TriggerMatcher, event_variables,
};
use forge_registry::{FormField, SubActionConfigExt};
use forge_types::{TriggerConfig, UserText};

use crate::vocabulary::fields::scene as fields;
use crate::vocabulary::messages;
use crate::vocabulary::{event_kinds, picker_keys, trigger_ids, variables};

fn matches(config: &TriggerConfig, event: &Event) -> bool {
    if event.kind != event_kinds::SCENE_PREVIEW_CHANGED {
        return false;
    }
    match config.str_nonempty("scene") {
        Some(s) => {
            event
                .payload
                .get(fields::SCENE_NAME_NEW)
                .and_then(|v| v.as_str())
                == Some(s)
        }
        None => true,
    }
}

fn condition_display(config: &TriggerConfig) -> UserText {
    match config.str_nonempty("scene") {
        Some(s) => messages::condition_preview(s).into(),
        None => messages::CONDITION_ANY_PREVIEW_SCENE.into(),
    }
}

fn config_fields() -> Vec<FormField> {
    vec![FormField::Optional {
        key: "scene",
        label: "Scene name (leave empty to match any)",
        inner: Box::new(FormField::DynamicSelect {
            key: "scene",
            label: "Scene",
            options_key: picker_keys::SCENE_NAMES,
        }),
    }]
}

const VARIABLES: &[EventVariable] = &[
    EventVariable::text(variables::scene::PROGRAM, fields::SCENE_NAME_NEW),
    EventVariable::text(variables::scene::PREVIOUS, fields::SCENE_NAME_OLD),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SCENE_PREVIEW_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SCENE_PREVIEW_CHANGED,
    source: EventSource::Obs,
    label: "OBS preview scene changed",
    summary: "Fires when the Studio Mode preview scene changes.",
    search_text: "obs preview scene changed studio mode",
    icon: "layers-subtract",
    prefix: event_kinds::SCENE_PREFIX,
    matcher: TriggerMatcher::Custom(matches),
    condition: TriggerCondition::FromConfig(condition_display),
    config_fields,
    variables,
};

#[cfg(test)]
mod tests {
    use super::*;
    use forge_registry::TriggerKindDescriptor;
    use forge_types::Variant;
    use rstest::rstest;
    use serde_json::json;

    fn config(scene: Option<&str>) -> TriggerConfig {
        scene
            .map(|scene| ("scene".to_owned(), Variant::String(scene.to_owned())))
            .into_iter()
            .collect()
    }

    fn event(kind: &str) -> Event {
        Event::new(
            EventSource::Obs,
            kind,
            json!({ "scene_name_old": "Menu", "scene_name_new": "Gameplay" }),
        )
    }

    mod matches_trigger {
        use super::*;

        #[rstest]
        #[case::unset_filter(None, true)]
        #[case::empty_filter(Some(""), true)]
        #[case::same_scene(Some("Gameplay"), true)]
        #[case::other_scene(Some("BRB"), false)]
        fn filters_on_new_scene(#[case] scene: Option<&str>, #[case] expected: bool) {
            assert_eq!(
                SCENE_PREVIEW_CHANGED
                    .matches_trigger(&config(scene), &event("obs.scene.preview_changed")),
                expected
            );
        }

        #[test]
        fn rejects_other_scene_kind() {
            assert!(
                !SCENE_PREVIEW_CHANGED.matches_trigger(&config(None), &event("obs.scene.changed"))
            );
        }
    }

    mod condition_display {
        use super::*;

        #[rstest]
        #[case::unset_filter(None, messages::CONDITION_ANY_PREVIEW_SCENE.into())]
        #[case::named_scene(Some("Gameplay"), messages::condition_preview("Gameplay").into())]
        fn describes_scene_filter(#[case] scene: Option<&str>, #[case] expected: UserText) {
            assert_eq!(
                SCENE_PREVIEW_CHANGED.condition_display(&config(scene)),
                expected
            );
        }
    }
}
