use std::collections::{BTreeMap, BTreeSet};

use forge_conformance::every_registered_trigger;
use forge_events::{Event, EventSource};
use forge_registry::KindPlatformContract;
use forge_registry::{ActorRole, ActorSlot, CanonicalVariable};
use forge_types::{TriggerConfig, Variant, VariantKind};

fn canonical_by_name() -> BTreeMap<&'static str, CanonicalVariable> {
    ActorRole::ALL
        .into_iter()
        .flat_map(|role| {
            ActorSlot::ALL
                .into_iter()
                .map(move |slot| CanonicalVariable::actor(role, slot))
        })
        .chain(std::iter::once(CanonicalVariable::MessageText))
        .chain(
            forge_registry::CanonicalCount::ALL
                .into_iter()
                .map(CanonicalVariable::Count),
        )
        .chain(std::iter::once(CanonicalVariable::SubTier))
        .map(|canonical| (canonical.name(), canonical))
        .collect()
}

const COMMAND_VARIABLES: [&str; 3] = ["command_name", "command.args", "command.tail"];

fn command_triggers() -> [(&'static str, Event); 3] {
    [
        (
            "twitch.chat.command",
            command_line_event(EventSource::Twitch, "message"),
        ),
        (
            "kick.chat.command",
            command_line_event(EventSource::Kick, "content"),
        ),
        (
            "youtube.chat.command",
            command_line_event(EventSource::YouTube, "message_text"),
        ),
    ]
}

fn command_line_event(source: EventSource, text_field: &str) -> Event {
    Event::new(
        source,
        "chat",
        serde_json::json!({ text_field: "!SHOUT OUT  alice   bob " }),
    )
}

fn shout_out_config() -> TriggerConfig {
    TriggerConfig::from([
        (
            "phrase".to_owned(),
            Variant::String("!shout out".to_owned()),
        ),
        ("case_sensitive".to_owned(), Variant::Bool(false)),
    ])
}

#[test]
fn every_chat_command_trigger_publishes_the_same_command_from_the_same_line() {
    let registry = every_registered_trigger();
    let expected = [
        Variant::String("shout".to_owned()),
        Variant::Array(vec![
            Variant::String("alice".to_owned()),
            Variant::String("bob".to_owned()),
        ]),
        Variant::String("alice   bob".to_owned()),
    ];

    for (trigger_id, event) in command_triggers() {
        let stack = registry.arg_stack(trigger_id, &event, &shout_out_config());

        for (name, value) in COMMAND_VARIABLES.into_iter().zip(&expected) {
            assert_eq!(stack.get(name), Some(value), "{trigger_id} {name}");
        }
    }
}

#[test]
fn every_chat_command_trigger_declares_the_command_variables_with_the_same_kinds() {
    let registry = every_registered_trigger();

    for (trigger_id, _) in command_triggers() {
        let schema = registry.get(trigger_id).unwrap().output_schema().unwrap();
        let kinds: Vec<(&str, VariantKind)> = schema
            .variables
            .iter()
            .filter(|variable| COMMAND_VARIABLES.contains(&variable.name.as_str()))
            .map(|variable| (variable.name.as_str(), variable.kind))
            .collect();

        assert_eq!(
            kinds,
            [
                ("command_name", VariantKind::String),
                ("command.args", VariantKind::Array),
                ("command.tail", VariantKind::String),
            ],
            "{trigger_id}"
        );
    }
}

#[test]
fn no_trigger_declares_the_same_variable_name_twice() {
    let registry = every_registered_trigger();

    for descriptor in registry.all() {
        let Some(schema) = descriptor.output_schema() else {
            continue;
        };
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for variable in schema.variables {
            assert!(
                seen.insert(variable.name.clone()),
                "'{}' declares '{}' twice",
                descriptor.id(),
                variable.name
            );
        }
    }
}

#[test]
fn a_canonical_name_is_declared_only_with_the_kind_the_vocabulary_gives_it() {
    let registry = every_registered_trigger();
    let vocabulary = canonical_by_name();

    for descriptor in registry.all() {
        let Some(schema) = descriptor.output_schema() else {
            continue;
        };
        for variable in schema.variables {
            let Some(canonical) = vocabulary.get(variable.name.as_str()) else {
                continue;
            };
            assert_eq!(
                variable.kind,
                canonical.kind(),
                "'{}' declares canonical '{}' as {:?}",
                descriptor.id(),
                variable.name,
                variable.kind
            );
        }
    }
}

#[test]
fn every_variable_a_platform_trigger_declares_is_set_with_its_kind_unless_it_is_an_absent_moment() {
    let registry = every_registered_trigger();

    for descriptor in registry.all() {
        if !matches!(
            descriptor.platform_contract(),
            KindPlatformContract::PlatformSpecific(_)
        ) {
            continue;
        }
        let Some(schema) = descriptor.output_schema() else {
            continue;
        };
        let source = descriptor
            .event_filter()
            .source
            .unwrap_or(EventSource::Core);
        let event = Event::new(source, descriptor.id(), serde_json::json!({}));
        let stack = descriptor.build_arg_stack(&event).snapshot();

        for declared in schema.variables {
            let Some(actual) = stack.get(&declared.name) else {
                assert_eq!(
                    declared.kind,
                    VariantKind::Datetime,
                    "'{}' declares '{}' but never sets it",
                    descriptor.id(),
                    declared.name
                );
                continue;
            };
            assert_eq!(
                VariantKind::from_variant(actual),
                declared.kind,
                "'{}' declares '{}' as {:?} but emits {actual:?}",
                descriptor.id(),
                declared.name,
                declared.kind,
            );
        }
    }
}
