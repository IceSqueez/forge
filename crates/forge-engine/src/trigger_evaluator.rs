use crate::error::EngineError;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use forge_events::{CommandMatched, Event, EventSource, TRIGGER_BLOCKED_KIND, TypedEvent};
use forge_net::TaskOwner;
use forge_registry::{
    COMMAND_PHRASE_KEY, ChatTriggerFamily, TriggerKindDescriptor, TriggerRegistry,
    effective_config, ignores_bot_messages, kind_matches_prefix,
};
use forge_types::{
    ArgStack, COMMAND_TAIL_VARIABLE, ChatPayload, EventId, PermissionRung, SynthesisHint,
    TriggerConfig, TriggerInstance, TriggerInstanceId, Variant,
};
use serde::Deserialize;
use serde_json::json;
use tracing::{Level, debug, enabled, trace, warn};

use crate::catalog::{Catalog, CatalogSnapshot};
use crate::chat_authorship::{ChatAuthor, ChatAuthorship};
use crate::cooldown::{CooldownKey, CooldownMap};
use crate::{EngineTunables, QueueAdmission, QueueSchedulerHandle, SchedulerRequest};
use forge_bus::CriticalSubscription;
use forge_bus::EventBus;
use forge_bus::identity_digest;

const DECISION_TARGET: &str = "forge::trigger";

pub const COMMAND_LINE_TARGET: &str = "forge::command";

pub const TRIGGER_EVALUATOR: &str = "trigger_evaluator";

const MAX_RESOLVED_EVENT_SHAPES: usize = 4096;

pub type TriggerEvaluatorHandle = TaskOwner;

pub(crate) struct TriggerEvaluator {
    bus: Arc<EventBus>,
    registry: Arc<TriggerRegistry>,
    catalog: Arc<Catalog>,
    scheduler: QueueSchedulerHandle,
    subscription: CriticalSubscription,
    cooldowns: CooldownMap,
    resolved: ResolvedBindings,
    authorship: ChatAuthorship,
}

#[derive(Default)]
struct ResolvedBindings {
    revision: Option<u64>,
    by_shape: HashMap<EventSource, HashMap<String, Arc<[usize]>>>,
    shapes: usize,
}

impl TriggerEvaluator {
    pub(crate) fn spawn(
        bus: Arc<EventBus>,
        registry: Arc<TriggerRegistry>,
        catalog: Arc<Catalog>,
        scheduler: QueueSchedulerHandle,
        config: EngineTunables,
    ) -> TriggerEvaluatorHandle {
        let subscription = bus.subscribe_critical(TRIGGER_EVALUATOR);
        let evaluator = Self {
            bus,
            registry,
            catalog,
            scheduler,
            subscription,
            cooldowns: CooldownMap::new(config.max_cooldown_entries),
            resolved: ResolvedBindings::default(),
            authorship: ChatAuthorship::default(),
        };
        let tasks = TaskOwner::new();
        let stop = tasks.clone();
        tasks.spawn(async move { evaluator.run(&stop).await });
        tasks
    }

    async fn run(mut self, stop: &TaskOwner) {
        loop {
            let event = tokio::select! {
                biased;
                () = stop.stopped() => break,
                received = self.subscription.recv() => match received {
                    Some(event) => event,
                    None => break,
                },
            };
            self.handle(&event).await;
        }
        self.drain_backlog().await;
    }

    async fn drain_backlog(&mut self) {
        while let Some(event) = self.subscription.try_recv() {
            self.handle(&event).await;
        }
    }

    async fn handle(&mut self, event: &Event) {
        self.authorship.observe(event);
        let catalog = match self.catalog.current().await {
            Ok(catalog) => catalog,
            Err(e) => {
                warn!(error = %e, "trigger evaluator catalog rebuild failed");
                return;
            }
        };
        let bindings = self.resolve(&catalog, event);
        if bindings.is_empty() {
            return;
        }

        let mut decided: HashMap<TriggerInstanceId, Option<ArgStack>> = HashMap::new();
        let mut admitted: HashSet<TriggerInstanceId> = HashSet::new();

        for &index in bindings.iter() {
            let Some(binding) = catalog.binding(index) else {
                continue;
            };
            let instance = &binding.instance;

            let decision = match decided.get(&instance.id) {
                Some(cached) => cached.clone(),
                None => {
                    let fresh = self.decide(instance, event);
                    decided.insert(instance.id, fresh.clone());
                    fresh
                }
            };

            let Some(args) = decision else {
                continue;
            };

            let action = &binding.action;
            let req = SchedulerRequest {
                queue_id: action.queue_id,
                action_id: action.id,
                trigger_event_id: event.id,
                trigger_kind: Some(instance.kind_id.clone()),
                manual_test: false,
                initial_args: args,
                admission: QueueAdmission::from(action.as_ref()),
            };
            match self.scheduler.offer(req).await {
                Ok(()) => {
                    admitted.insert(instance.id);
                }
                Err(EngineError::QueueRefused(reason)) => {
                    debug!(
                        target: DECISION_TARGET,
                        event = %event.id,
                        instance = %instance.id,
                        %reason,
                        "queue refused the triggered run"
                    );
                }
                Err(e) => warn!(error = %e, "trigger evaluator scheduler dispatch failed"),
            }
        }

        for &index in bindings.iter() {
            let Some(binding) = catalog.binding(index) else {
                continue;
            };
            let instance = &binding.instance;
            if admitted.contains(&instance.id) {
                continue;
            }
            let Some(Some(args)) = decided.remove(&instance.id) else {
                continue;
            };
            let Some(descriptor) = self.registry.get(&instance.kind_id) else {
                continue;
            };
            if let Some(key) = cooldown_key(descriptor, instance, &args) {
                self.cooldowns.release(&key, event.id);
            }
        }
    }

    fn resolve(&mut self, catalog: &CatalogSnapshot, event: &Event) -> Arc<[usize]> {
        if self.resolved.revision != Some(catalog.revision())
            || self.resolved.shapes >= MAX_RESOLVED_EVENT_SHAPES
        {
            self.resolved.revision = Some(catalog.revision());
            self.resolved.by_shape.clear();
            self.resolved.shapes = 0;
        }
        if let Some(indexes) = self
            .resolved
            .by_shape
            .get(&event.source)
            .and_then(|by_kind| by_kind.get(event.kind.as_str()))
        {
            return Arc::clone(indexes);
        }
        let matching_kinds = self.registry.all().filter_map(|d| {
            let filter = d.event_filter();
            let source_ok = filter.source.is_none_or(|s| s == event.source);
            let prefix_ok = filter
                .kind_prefix
                .as_deref()
                .is_none_or(|p| kind_matches_prefix(&event.kind, p));
            (source_ok && prefix_ok).then(|| d.id())
        });
        let indexes: Arc<[usize]> = catalog.binding_indexes_for_kinds(matching_kinds).into();
        self.resolved
            .by_shape
            .entry(event.source)
            .or_default()
            .insert(event.kind.clone(), Arc::clone(&indexes));
        self.resolved.shapes += 1;
        indexes
    }

    fn decide(&mut self, instance: &TriggerInstance, event: &Event) -> Option<ArgStack> {
        let descriptor = match self.registry.get(&instance.kind_id) {
            Some(d) => d,
            None => {
                warn!(
                    kind_id = %instance.kind_id,
                    "unknown trigger kind - trigger will never fire"
                );
                return None;
            }
        };

        let filter = descriptor.event_filter();
        let source_ok = filter.source.is_none_or(|s| s == event.source);
        let prefix_ok = filter
            .kind_prefix
            .as_deref()
            .is_none_or(|p| kind_matches_prefix(&event.kind, p));

        if !source_ok || !prefix_ok {
            return None;
        }

        let chat_family = descriptor.chat_trigger_family();
        let is_command = chat_family == Some(ChatTriggerFamily::Command);

        let addressed = match descriptor.targeted_instance_field() {
            Some(field) => addresses_instance(event, field, instance),
            None => scope_matches(instance, event),
        };
        if !addressed {
            log_rejected(instance, event, is_command, Rejection::Scope);
            return None;
        }

        let effective = effective_config(&descriptor.default_config(), &instance.overrides);
        let author = match chat_family {
            Some(_) => self.authorship.author_of(event),
            None => ChatAuthor::Audience,
        };
        if author.may_be_forge() && ignores_bot_messages(&effective) {
            log_rejected(instance, event, is_command, Rejection::BotAuthor);
            return None;
        }
        if !descriptor.matches_trigger(&effective, event) {
            log_rejected(instance, event, is_command, Rejection::Phrase);
            return None;
        }

        let args = self.registry.with_chat_event(
            &instance.kind_id,
            self.registry
                .arg_stack(&instance.kind_id, event, &effective),
        );

        if is_command {
            self.bus.publish(
                CommandMatched {
                    command: command_phrase(&effective),
                    kind_id: instance.kind_id.clone(),
                }
                .into_event(EventSource::Core, Some(event.id)),
            );
            log_command_match(instance, event, descriptor, &effective, &args);
        }

        if chat_family.is_some() {
            let resolved = match author {
                ChatAuthor::Forge | ChatAuthor::PossiblyForge | ChatAuthor::ConcurrentWithForge => {
                    PermissionRung::Everyone
                }
                ChatAuthor::Audience => resolve_rung(event),
            };
            if resolved < instance.permission_rung {
                self.publish_blocked(
                    instance,
                    event.id,
                    BlockReason::Permission {
                        required: instance.permission_rung,
                        resolved,
                    },
                );
                log_rejected(instance, event, is_command, Rejection::Permission);
                return None;
            }
        }

        if event.is_rehearsal() {
            return Some(args);
        }

        let cooldown = cooldown_key(descriptor, instance, &args);
        if let Some(remaining) = self.cooldown_remaining(instance, cooldown, event.id) {
            self.publish_blocked(instance, event.id, BlockReason::Cooldown { remaining });
            log_rejected(instance, event, is_command, Rejection::Cooldown);
            return None;
        }

        Some(args)
    }

    fn publish_blocked(&self, instance: &TriggerInstance, cause: EventId, reason: BlockReason) {
        self.bus.publish(Event::child_of(
            EventSource::Core,
            TRIGGER_BLOCKED_KIND,
            reason.into_payload(instance),
            cause,
        ));
    }

    fn cooldown_remaining(
        &mut self,
        instance: &TriggerInstance,
        key: Option<CooldownKey>,
        event_id: EventId,
    ) -> Option<Duration> {
        if instance.cooldown_secs == 0 {
            return None;
        }

        let key = key?;
        let window = Duration::from_secs(u64::from(instance.cooldown_secs));
        self.cooldowns.remaining_or_stamp(key, window, event_id)
    }
}

fn cooldown_key(
    descriptor: &dyn TriggerKindDescriptor,
    instance: &TriggerInstance,
    args: &ArgStack,
) -> Option<CooldownKey> {
    let user = if instance.cooldown_global {
        None
    } else {
        Some(descriptor.cooldown_identity(args)?)
    };
    Some((instance.id, user))
}

enum Rejection {
    Scope,
    BotAuthor,
    Phrase,
    Permission,
    Cooldown,
}

impl Rejection {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Scope => "scope",
            Self::BotAuthor => "bot_author",
            Self::Phrase => "phrase",
            Self::Permission => "permission",
            Self::Cooldown => "cooldown",
        }
    }
}

fn log_rejected(instance: &TriggerInstance, event: &Event, is_command: bool, reason: Rejection) {
    if !is_command {
        return;
    }
    debug!(
        target: DECISION_TARGET,
        event = %event.id,
        instance = %instance.id,
        kind = %instance.kind_id,
        reason = reason.as_str(),
        "command trigger did not fire"
    );
}

fn log_command_match(
    instance: &TriggerInstance,
    event: &Event,
    descriptor: &dyn TriggerKindDescriptor,
    effective: &TriggerConfig,
    args: &ArgStack,
) {
    let debug_wanted = enabled!(target: DECISION_TARGET, Level::DEBUG);
    let line_wanted = enabled!(target: COMMAND_LINE_TARGET, Level::TRACE);
    if !debug_wanted && !line_wanted {
        return;
    }

    if debug_wanted {
        let phrase = command_phrase(effective);
        let tail = match args.get(COMMAND_TAIL_VARIABLE) {
            Some(Variant::String(tail)) => tail.as_str(),
            _ => "",
        };
        let viewer = viewer_digest(event);
        debug!(
            target: DECISION_TARGET,
            event = %event.id,
            instance = %instance.id,
            kind = %instance.kind_id,
            phrase = %phrase,
            viewer = viewer.as_deref(),
            arg_count = tail.split_whitespace().count(),
            arg_len = tail.chars().count(),
            "command matched"
        );
    }

    if line_wanted {
        let line = matched_line(descriptor, args);
        trace!(
            target: COMMAND_LINE_TARGET,
            event = %event.id,
            instance = %instance.id,
            line = %line,
            "matched command line"
        );
    }
}

fn matched_line(descriptor: &dyn TriggerKindDescriptor, args: &ArgStack) -> String {
    descriptor
        .output_schema()
        .into_iter()
        .flat_map(|schema| schema.variables)
        .find(|variable| variable.synthesis == Some(SynthesisHint::Message))
        .and_then(|variable| match args.get(&variable.name) {
            Some(Variant::String(s)) => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn viewer_digest(event: &Event) -> Option<String> {
    event
        .payload
        .get(ChatPayload::KEY)
        .and_then(|v| ChatPayload::deserialize(v).ok())
        .filter(|chat| !chat.author.is_empty())
        .map(|chat| identity_digest(&chat.author))
}

enum BlockReason {
    Permission {
        required: PermissionRung,
        resolved: PermissionRung,
    },
    Cooldown {
        remaining: Duration,
    },
}

impl BlockReason {
    fn into_payload(self, instance: &TriggerInstance) -> serde_json::Value {
        match self {
            Self::Permission { required, resolved } => json!({
                "instance_id": instance.id,
                "kind_id": instance.kind_id,
                "reason": Rejection::Permission.as_str(),
                "rung_required": required.as_str(),
                "rung_resolved": resolved.as_str(),
            }),
            Self::Cooldown { remaining } => json!({
                "instance_id": instance.id,
                "kind_id": instance.kind_id,
                "reason": Rejection::Cooldown.as_str(),
                "remaining_ms": u64::try_from(remaining.as_millis()).unwrap_or(u64::MAX),
            }),
        }
    }
}

fn resolve_rung(event: &Event) -> PermissionRung {
    event
        .payload
        .get(ChatPayload::KEY)
        .and_then(|v| ChatPayload::deserialize(v).ok())
        .map(|chat| PermissionRung::from_badges(&chat.badges))
        .unwrap_or_default()
}

fn command_phrase(config: &TriggerConfig) -> String {
    match config.get(COMMAND_PHRASE_KEY) {
        Some(Variant::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn scope_matches(instance: &forge_types::TriggerInstance, event: &forge_events::Event) -> bool {
    instance
        .platform_scope
        .matches(event.source.to_platform_id())
}

fn addresses_instance(event: &Event, field: &str, instance: &TriggerInstance) -> bool {
    event
        .payload
        .get(field)
        .and_then(serde_json::Value::as_str)
        .is_some_and(|addressed| addressed == instance.id.to_string())
}

pub fn spawn_trigger_evaluator(
    bus: Arc<EventBus>,
    registry: Arc<TriggerRegistry>,
    catalog: Arc<Catalog>,
    scheduler: QueueSchedulerHandle,
    config: EngineTunables,
) -> TriggerEvaluatorHandle {
    TriggerEvaluator::spawn(bus, registry, catalog, scheduler, config)
}
