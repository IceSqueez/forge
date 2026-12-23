use std::collections::{BTreeMap, HashMap};
use std::pin::pin;
use std::sync::Arc;

use forge_host::integrations::{BuiltinObject, BuiltinRegistry};
use forge_platform_core::{
    BuiltinCollections, BuiltinOptionSource, CollectionId, CollectionItem, CollectionItemAccess,
    CollectionRevisions, OptionListId, RevisionWait,
};
use forge_registry::{FormField, ReferenceNamespace, ReferenceScope};
use forge_runtime::{
    ALIAS_OPTIONS_KEY, CHAT_TARGET_OPTIONS_KEY, DONATION_PROVIDER_OPTIONS_KEY, ENGINE_OPTIONS_KEY,
    VOICE_OPTIONS_PREFIX,
};
use forge_speech_types::ENGINE_VOICE_OPTIONS_KEY;
use forge_types::IntegrationId;
use futures_util::future::{self, Either, join, join_all};
use futures_util::stream::{self, LocalBoxStream, SelectAll, StreamExt as _};
use gpui::{Context, Task};

const COLLECTION_KEY_PREFIX: &str = "collections";
const MANAGEABLE_SUFFIX: &str = "manageable";

const APP_FILLED_OPTION_KEYS: [&str; 6] = [
    ENGINE_OPTIONS_KEY,
    VOICE_OPTIONS_PREFIX,
    ENGINE_VOICE_OPTIONS_KEY,
    DONATION_PROVIDER_OPTIONS_KEY,
    ALIAS_OPTIONS_KEY,
    CHAT_TARGET_OPTIONS_KEY,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChoiceOption {
    pub(crate) value: String,
    pub(crate) label: String,
}

impl ChoiceOption {
    pub(crate) fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

pub(crate) type ChoiceOptions = HashMap<String, Vec<ChoiceOption>>;

pub(crate) fn names_integration_data(options_key: &str) -> bool {
    ReferenceNamespace::for_options_key(options_key).scope() == ReferenceScope::External
        && !APP_FILLED_OPTION_KEYS.contains(&options_key)
}

pub(crate) fn integration_option_keys(specs: &[FormField]) -> Vec<String> {
    let mut out = Vec::new();
    for spec in specs {
        push_option_key(spec, &mut out);
    }
    out
}

fn push_option_key(spec: &FormField, out: &mut Vec<String>) {
    match spec {
        FormField::DynamicSelect { options_key, .. } => {
            if names_integration_data(options_key) && !out.iter().any(|key| key == options_key) {
                out.push((*options_key).to_owned());
            }
        }
        FormField::Optional { inner, .. } => push_option_key(inner, out),
        _ => {}
    }
}

pub(crate) fn distinct_keys<'a>(keys: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in keys {
        if !out.contains(key) {
            out.push(key.clone());
        }
    }
    out
}

fn collection_key(integration: &IntegrationId, collection: &CollectionId) -> String {
    format!("{COLLECTION_KEY_PREFIX}.{integration}.{collection}")
}

fn narrowing_of(object: &BuiltinObject, key: &str) -> Option<(CollectionId, bool)> {
    let capability = object.collections.as_ref()?;
    let integration = object.status.id();
    capability.collections().into_iter().find_map(|metadata| {
        let plain = collection_key(integration, &metadata.id);
        if key == plain {
            return Some((metadata.id, false));
        }
        (key == format!("{plain}.{MANAGEABLE_SUFFIX}")).then_some((metadata.id, true))
    })
}

fn declares_list(source: &dyn BuiltinOptionSource, key: &str) -> bool {
    source
        .option_lists()
        .iter()
        .any(|list| list.id.as_str() == key)
}

struct OptionListRead {
    options_key: String,
    source: Arc<dyn BuiltinOptionSource>,
}

impl OptionListRead {
    async fn choices(&self) -> (String, Vec<ChoiceOption>) {
        let entries = self
            .source
            .resolve(&OptionListId::new(&*self.options_key), &BTreeMap::new())
            .await
            .unwrap_or_else(|failure| {
                tracing::debug!(key = %self.options_key, %failure, "options unavailable");
                Vec::new()
            });
        let choices = entries
            .into_iter()
            .map(|entry| ChoiceOption::new(entry.value, entry.label))
            .collect();
        (self.options_key.clone(), choices)
    }
}

struct CollectionListing {
    integration: IntegrationId,
    collection: CollectionId,
    capability: Arc<dyn BuiltinCollections>,
}

impl CollectionListing {
    async fn items(&self) -> Vec<CollectionItem> {
        self.capability
            .list(&self.collection)
            .await
            .unwrap_or_else(|failure| {
                tracing::debug!(
                    integration = %self.integration,
                    collection = %self.collection,
                    %failure,
                    "collection options unavailable"
                );
                Vec::new()
            })
    }
}

struct CollectionKey {
    options_key: String,
    listing: usize,
    manageable_only: bool,
}

#[derive(Default)]
struct ResolvePlan {
    lists: Vec<OptionListRead>,
    listings: Vec<CollectionListing>,
    collection_keys: Vec<CollectionKey>,
    unclaimed: Vec<String>,
}

impl ResolvePlan {
    fn for_keys(objects: &[BuiltinObject], keys: Vec<String>) -> Self {
        let mut plan = Self::default();
        for key in keys {
            plan.claim(objects, key);
        }
        plan
    }

    fn claim(&mut self, objects: &[BuiltinObject], key: String) {
        let list_source = objects
            .iter()
            .filter_map(|object| object.option_source.as_ref())
            .find(|source| declares_list(source.as_ref(), &key));
        if let Some(source) = list_source {
            self.lists.push(OptionListRead {
                options_key: key,
                source: Arc::clone(source),
            });
            return;
        }
        let collection = objects.iter().find_map(|object| {
            let (collection, manageable_only) = narrowing_of(object, &key)?;
            Some((object, collection, manageable_only))
        });
        match collection {
            Some((object, collection, manageable_only)) => {
                let listing = self.listing_index(object, collection);
                self.collection_keys.push(CollectionKey {
                    options_key: key,
                    listing,
                    manageable_only,
                });
            }
            None => self.unclaimed.push(key),
        }
    }

    fn listing_index(&mut self, object: &BuiltinObject, collection: CollectionId) -> usize {
        let integration = object.status.id();
        let known = self.listings.iter().position(|listing| {
            listing.integration == *integration && listing.collection == collection
        });
        if let Some(index) = known {
            return index;
        }
        if let Some(capability) = &object.collections {
            self.listings.push(CollectionListing {
                integration: integration.clone(),
                collection,
                capability: Arc::clone(capability),
            });
        }
        self.listings.len().saturating_sub(1)
    }
}

fn collection_choices(items: &[CollectionItem], manageable_only: bool) -> Vec<ChoiceOption> {
    items
        .iter()
        .filter(|item| !manageable_only || item.access == CollectionItemAccess::Manageable)
        .map(|item| ChoiceOption::new(item.id.as_str(), item.title.clone()))
        .collect()
}

pub(crate) async fn resolve_options(builtins: BuiltinRegistry, keys: Vec<String>) -> ChoiceOptions {
    let plan = ResolvePlan::for_keys(&builtins.snapshot(), keys);
    let (read_lists, listed) = join(
        join_all(plan.lists.iter().map(OptionListRead::choices)),
        join_all(plan.listings.iter().map(CollectionListing::items)),
    )
    .await;
    let mut options: ChoiceOptions = read_lists.into_iter().collect();
    options.extend(plan.unclaimed.into_iter().map(|key| (key, Vec::new())));
    for key in plan.collection_keys {
        let items = listed
            .get(key.listing)
            .map(Vec::as_slice)
            .unwrap_or_default();
        options.insert(
            key.options_key,
            collection_choices(items, key.manageable_only),
        );
    }
    options
}

type RevisionSignals = SelectAll<LocalBoxStream<'static, ()>>;

fn revision_signal(revisions: CollectionRevisions) -> LocalBoxStream<'static, ()> {
    stream::unfold(revisions, |mut revisions| async move {
        (revisions.changed().await == RevisionWait::Changed).then_some(((), revisions))
    })
    .boxed_local()
}

fn revision_signals(objects: &[BuiltinObject], keys: &[String]) -> RevisionSignals {
    let mut signals = Vec::new();
    for object in objects {
        if let Some(source) = &object.option_source
            && keys.iter().any(|key| declares_list(source.as_ref(), key))
        {
            signals.push(revision_signal(source.revisions()));
        }
        if let Some(capability) = &object.collections
            && keys.iter().any(|key| narrowing_of(object, key).is_some())
        {
            signals.push(revision_signal(capability.revisions()));
        }
    }
    stream::select_all(signals)
}

async fn next_revision(signals: &mut RevisionSignals) {
    if signals.next().await.is_none() {
        future::pending::<()>().await;
    }
}

pub(crate) fn watch_option_changes<V: 'static>(
    builtins: &BuiltinRegistry,
    keys: Vec<String>,
    on_change: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> Option<Task<()>> {
    if keys.is_empty() {
        return None;
    }
    let builtins = builtins.clone();
    let mut registry = builtins.changes();
    Some(cx.spawn(async move |this, cx| {
        loop {
            let mut signals = revision_signals(&builtins.snapshot(), &keys);
            loop {
                let replaced = pin!(registry.changed());
                let bumped = pin!(next_revision(&mut signals));
                match future::select(replaced, bumped).await {
                    Either::Left((true, _)) => break,
                    Either::Left((false, _)) => return,
                    Either::Right(((), _)) => {
                        if this.update(cx, on_change).is_err() {
                            return;
                        }
                    }
                }
            }
            if this.update(cx, on_change).is_err() {
                return;
            }
        }
    }))
}
