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
    if event.kind != event_kinds::SCENE_CHANGED {
        return false;
    }
    match config.str_nonempty("scene") {
        Some(s) => event.payload.get(fields::TO_SCENE).and_then(|v| v.as_str()) == Some(s),
        None => true,
    }
}

fn condition_display(config: &TriggerConfig) -> UserText {
    match config.str_nonempty("scene") {
        Some(s) => messages::condition_scene(s).into(),
        None => messages::CONDITION_ANY_SCENE.into(),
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
    EventVariable::text(variables::scene::PROGRAM, fields::TO_SCENE),
    EventVariable::text(variables::scene::PREVIOUS, fields::FROM_SCENE),
];

fn variables() -> Option<TriggerVariables> {
    event_variables(VARIABLES)
}

pub(crate) const SCENE_CURRENT_CHANGED: EventTriggerSpec = EventTriggerSpec {
    id: trigger_ids::SCENE_CHANGED,
    source: EventSource::Obs,
    label: "OBS scene changed",
    summary: "Fires when the current OBS program scene changes.",
    search_text: "obs scene changed current program switch",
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
            json!({ "from_scene": "Menu", "to_scene": "Gameplay" }),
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
                SCENE_CURRENT_CHANGED.matches_trigger(&config(scene), &event("obs.scene.changed")),
                expected
            );
        }

        #[test]
        fn rejects_other_scene_kind() {
            assert!(
                !SCENE_CURRENT_CHANGED
                    .matches_trigger(&config(None), &event("obs.scene.preview_changed"))
            );
        }
    }

    mod condition_display {
        use super::*;

        #[rstest]
        #[case::unset_filter(None, messages::CONDITION_ANY_SCENE.into())]
        #[case::named_scene(Some("Gameplay"), messages::condition_scene("Gameplay").into())]
        fn describes_scene_filter(#[case] scene: Option<&str>, #[case] expected: UserText) {
            assert_eq!(
                SCENE_CURRENT_CHANGED.condition_display(&config(scene)),
                expected
            );
        }
    }
}
