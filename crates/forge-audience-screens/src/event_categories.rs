use std::sync::Arc;

use forge_events::{Event, EventSource};
use forge_registry::{
    ChatEventKind, EventRole, TriggerCategory, TriggerKindDescriptor, TriggerRegistry,
    kind_matches_prefix,
};
use forge_types::{IntegrationId, TriggerConfig};

struct CategorizedPrefix {
    descriptor: Arc<dyn TriggerKindDescriptor>,
    default_config: TriggerConfig,
    source: Option<EventSource>,
    prefix: String,
    category: TriggerCategory,
    owner: Option<IntegrationId>,
    role: Option<EventRole>,
    follow: bool,
}

impl CategorizedPrefix {
    fn listens_to(&self, event: &Event) -> bool {
        self.source.is_none_or(|source| source == event.source)
            && kind_matches_prefix(&event.kind, &self.prefix)
    }

    fn admits_by_default(&self, event: &Event) -> bool {
        self.descriptor.matches_trigger(&self.default_config, event)
    }
}

#[derive(Debug, Default)]
pub(crate) struct EventClasses {
    pub(crate) categories: Vec<TriggerCategory>,
    pub(crate) owners: Vec<IntegrationId>,
    pub(crate) role: Option<EventRole>,
    pub(crate) obs_owned: bool,
}

#[derive(Clone, Default)]
pub struct EventCategories {
    prefixes: Arc<[CategorizedPrefix]>,
    obs_owners: Arc<[IntegrationId]>,
}

impl EventCategories {
    pub fn from_registry(registry: &TriggerRegistry) -> Self {
        let prefixes: Arc<[CategorizedPrefix]> = registry
            .shared_all()
            .filter_map(|descriptor| {
                let filter = descriptor.event_filter();
                Some(CategorizedPrefix {
                    default_config: descriptor.default_config(),
                    source: filter.source,
                    prefix: filter.kind_prefix?,
                    category: descriptor.category(),
                    owner: registry.owning_integration(descriptor.id()).cloned(),
                    role: descriptor.event_role(),
                    follow: descriptor.chat_event() == Some(ChatEventKind::Follow),
                    descriptor,
                })
            })
            .collect();
        let mut obs_owners: Vec<IntegrationId> = Vec::new();
        for entry in prefixes.iter() {
            if entry.source == Some(EventSource::Obs)
                && let Some(owner) = &entry.owner
                && !obs_owners.contains(owner)
            {
                obs_owners.push(owner.clone());
            }
        }
        Self {
            prefixes,
            obs_owners: obs_owners.into(),
        }
    }

    fn candidates(&self, event: &Event) -> Vec<&CategorizedPrefix> {
        let listening: Vec<&CategorizedPrefix> = self
            .prefixes
            .iter()
            .filter(|entry| entry.listens_to(event))
            .collect();
        if listening.iter().any(|entry| entry.admits_by_default(event)) {
            listening
                .into_iter()
                .filter(|entry| entry.admits_by_default(event))
                .collect()
        } else {
            listening
        }
    }

    pub(crate) fn role_of(&self, event: &Event) -> Option<EventRole> {
        role_among(&self.candidates(event))
    }

    pub(crate) fn of(&self, event: &Event) -> EventClasses {
        let candidates = self.candidates(event);
        let mut classes = EventClasses {
            role: role_among(&candidates),
            ..EventClasses::default()
        };
        let Some(longest) = candidates.iter().map(|entry| entry.prefix.len()).max() else {
            return classes;
        };
        let mut follow = false;
        for entry in candidates
            .into_iter()
            .filter(|entry| entry.prefix.len() == longest)
        {
            follow |= entry.follow;
            if !classes.categories.contains(&entry.category) {
                classes.categories.push(entry.category);
            }
            if entry.category == TriggerCategory::Integration
                && let Some(owner) = &entry.owner
                && !classes.owners.contains(owner)
            {
                classes.owners.push(owner.clone());
            }
        }
        if follow && !classes.categories.contains(&TriggerCategory::Subscriptions) {
            classes.categories.push(TriggerCategory::Subscriptions);
        }
        classes.obs_owned = classes
            .owners
            .iter()
            .any(|owner| self.obs_owners.contains(owner));
        classes
    }
}

fn role_among(candidates: &[&CategorizedPrefix]) -> Option<EventRole> {
    candidates
        .iter()
        .filter(|entry| entry.role.is_some())
        .max_by_key(|entry| entry.prefix.len())
        .and_then(|entry| entry.role)
}

#[cfg(test)]
mod tests {
    use forge_events::{Event, EventSource};
    use forge_registry::{EventRole, TriggerCategory, TriggerRegistry};
    use forge_types::IntegrationId;
    use rstest::rstest;

    use super::EventCategories;
    use crate::test_support::{Declares, StubTrigger};

    type Listener<'a> = (&'a str, Option<EventSource>, &'a str, TriggerCategory);

    fn categories(listeners: &[Listener<'_>]) -> EventCategories {
        let mut registry = TriggerRegistry::new();
        for (id, source, prefix, category) in listeners {
            registry
                .register(Box::new(
                    StubTrigger::new(id, id, *category, Declares::Nothing)
                        .listening_to(*source, prefix),
                ))
                .unwrap();
        }
        EventCategories::from_registry(&registry)
    }

    fn of(categories: &EventCategories, source: EventSource, kind: &str) -> Vec<TriggerCategory> {
        categories
            .of(&Event::new(source, kind, serde_json::Value::Null))
            .categories
    }

    fn cheer_and_moderation() -> EventCategories {
        categories(&[
            (
                "moderation",
                None,
                "twitch.channel",
                TriggerCategory::Moderation,
            ),
            ("cheer", None, "twitch.channel.cheer", TriggerCategory::Bits),
        ])
    }

    mod categories_of {
        use super::*;

        #[rstest]
        #[case::exact("twitch.channel.cheer", vec![TriggerCategory::Bits])]
        #[case::deeper("twitch.channel.cheer.combo", vec![TriggerCategory::Bits])]
        #[case::shorter_prefix("twitch.channel.ban", vec![TriggerCategory::Moderation])]
        #[case::non_boundary("twitch.channel.cheers", vec![TriggerCategory::Moderation])]
        #[case::no_match("youtube.chat.message", Vec::new())]
        fn longest_matching_prefix_decides(
            #[case] kind: &str,
            #[case] expected: Vec<TriggerCategory>,
        ) {
            assert_eq!(
                of(&cheer_and_moderation(), EventSource::Twitch, kind),
                expected
            );
        }

        #[rstest]
        #[case::own_source(EventSource::Kick, vec![TriggerCategory::Chat])]
        #[case::other_source(EventSource::Twitch, Vec::new())]
        fn source_filtered_prefix_applies_to_own_source_only(
            #[case] source: EventSource,
            #[case] expected: Vec<TriggerCategory>,
        ) {
            let registry = categories(&[(
                "kick-chat",
                Some(EventSource::Kick),
                "chat.message",
                TriggerCategory::Chat,
            )]);

            assert_eq!(of(&registry, source, "chat.message"), expected);
        }

        #[test]
        fn foreign_source_longer_prefix_does_not_shadow_shorter_match() {
            let registry = categories(&[
                (
                    "scene-switch",
                    Some(EventSource::Obs),
                    "obs.scene.changed",
                    TriggerCategory::Integration,
                ),
                ("scene-any", None, "obs.scene", TriggerCategory::Streams),
            ]);

            assert_eq!(
                of(&registry, EventSource::Core, "obs.scene.changed"),
                vec![TriggerCategory::Streams]
            );
        }

        #[test]
        fn shared_prefix_lists_each_distinct_category_once() {
            let registry = categories(&[
                (
                    "gift-sub",
                    None,
                    "kick.subscription.gifted",
                    TriggerCategory::Subscriptions,
                ),
                (
                    "gift-hype",
                    None,
                    "kick.subscription.gifted",
                    TriggerCategory::Hype,
                ),
                (
                    "gift-sub-again",
                    None,
                    "kick.subscription.gifted",
                    TriggerCategory::Subscriptions,
                ),
            ]);

            let mut found = of(&registry, EventSource::Kick, "kick.subscription.gifted");
            found.sort_by_key(|category| format!("{category:?}"));

            assert_eq!(
                found,
                vec![TriggerCategory::Hype, TriggerCategory::Subscriptions]
            );
        }

        #[test]
        fn descriptor_without_kind_prefix_categorises_nothing() {
            let mut registry = TriggerRegistry::new();
            registry
                .register(Box::new(StubTrigger::new(
                    "anything",
                    "anything",
                    TriggerCategory::Core,
                    Declares::Nothing,
                )))
                .unwrap();
            let categories = EventCategories::from_registry(&registry);

            assert!(of(&categories, EventSource::Core, "core.started").is_empty());
        }
    }

    mod owners {
        use super::*;

        #[rstest]
        #[case::integration_grouped("obs.scene.changed", vec![IntegrationId::from_static("obs")])]
        #[case::functional("obs.stream.started", Vec::new())]
        fn reported_only_for_integration_grouped_kind(
            #[case] kind: &str,
            #[case] expected: Vec<IntegrationId>,
        ) {
            let mut registry = TriggerRegistry::new();
            let mut owned = registry.owned_by(IntegrationId::from_static("obs"));
            owned
                .register(Box::new(
                    StubTrigger::new(
                        "grouped",
                        "grouped",
                        TriggerCategory::Integration,
                        Declares::Nothing,
                    )
                    .listening_to(None, "obs.scene"),
                ))
                .unwrap();
            owned
                .register(Box::new(
                    StubTrigger::new(
                        "functional",
                        "functional",
                        TriggerCategory::Streams,
                        Declares::Nothing,
                    )
                    .listening_to(None, "obs.stream"),
                ))
                .unwrap();
            let categories = EventCategories::from_registry(&registry);

            let owners = categories
                .of(&Event::new(
                    EventSource::Core,
                    kind,
                    serde_json::Value::Null,
                ))
                .owners;

            assert_eq!(owners, expected);
        }
    }

    fn roled(entries: &[(&str, Option<EventSource>, &str, Option<EventRole>)]) -> EventCategories {
        let mut registry = TriggerRegistry::new();
        for (id, source, prefix, role) in entries {
            let stub = StubTrigger::new(id, id, TriggerCategory::Chat, Declares::Nothing)
                .listening_to(*source, prefix);
            let stub = match role {
                Some(role) => stub.with_role(*role),
                None => stub,
            };
            registry.register(Box::new(stub)).unwrap();
        }
        EventCategories::from_registry(&registry)
    }

    fn role_of(categories: &EventCategories, source: EventSource, kind: &str) -> Option<EventRole> {
        categories.role_of(&Event::new(source, kind, serde_json::Value::Null))
    }

    mod role {
        use super::*;

        #[rstest]
        #[case::declared_source(EventSource::Kick, Some(EventRole::RestrictionChange))]
        #[case::other_source(EventSource::Twitch, None)]
        fn applies_only_to_declared_source(
            #[case] source: EventSource,
            #[case] expected: Option<EventRole>,
        ) {
            let categories = roled(&[(
                "kick-ban",
                Some(EventSource::Kick),
                "kick.moderation.banned",
                Some(EventRole::RestrictionChange),
            )]);

            assert_eq!(
                role_of(&categories, source, "kick.moderation.banned"),
                expected
            );
        }

        #[test]
        fn roleless_longer_prefix_keeps_shorter_prefix_role() {
            let categories = roled(&[
                ("chat", None, "twitch.chat", Some(EventRole::ChatMessage)),
                ("chat-extra", None, "twitch.chat.message", None),
            ]);

            assert_eq!(
                role_of(&categories, EventSource::Twitch, "twitch.chat.message"),
                Some(EventRole::ChatMessage)
            );
        }
    }
}
