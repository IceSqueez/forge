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
