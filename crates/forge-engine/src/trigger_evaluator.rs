use crate::error::EngineError;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use forge_events::{CommandMatched, Event, EventSource, TRIGGER_BLOCKED_KIND, TypedEvent};
use forge_net::TaskOwner;
use forge_platform_core::ChatEchoBounds;
use forge_registry::{
    COMMAND_PHRASE_KEY, ChatTriggerFamily, TriggerKindDescriptor, TriggerRegistry,
    effective_config, ignores_bot_messages, kind_matches_prefix,
};
use forge_types::{
    ArgStack, COMMAND_TAIL_VARIABLE, ChatPayload, EventId, PermissionRung, PlatformId,
    SynthesisHint, TriggerConfig, TriggerInstance, TriggerInstanceId, Variant,
};
use serde::Deserialize;
use serde_json::json;
use tracing::{Level, debug, enabled, trace, warn};

use crate::catalog::{Catalog, CatalogSnapshot};
use crate::cooldown::{CooldownKey, CooldownMap};
use crate::own_messages::{LineVerdict, OwnMessages};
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
    own_messages: OwnMessages,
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
        echo_bounds_of: fn(PlatformId) -> ChatEchoBounds,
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
            own_messages: OwnMessages::new(echo_bounds_of),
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
        self.own_messages.observe(event, observed_now());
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
            Some(_) => self.own_messages.verdict_of(event, observed_now()),
            None => LineVerdict::Genuine,
        };
        if author.is_forge_line() && ignores_bot_messages(&effective) {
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
            let resolved = if author.is_genuine() {
                resolve_rung(event)
            } else {
                PermissionRung::Everyone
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

fn observed_now() -> std::time::Instant {
    tokio::time::Instant::now().into_std()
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
    echo_bounds_of: fn(PlatformId) -> ChatEchoBounds,
) -> TriggerEvaluatorHandle {
    TriggerEvaluator::spawn(bus, registry, catalog, scheduler, config, echo_bounds_of)
}

#[cfg(test)]
mod tests {
    use forge_registry::TriggerCatalogEntry;
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;
    use std::time::Duration;

    use crate::test_support::{Sandboxed, sandboxed_backend};
    use forge_events::{Event, EventSource};
    use forge_registry::{
        EventFilter, FormField, IGNORE_BOT_MESSAGES_KEY, KindPlatformContract, SubActionRegistry,
        TriggerCategory, TriggerRegistry,
    };
    use forge_storage::DataProvider;
    use forge_storage_sqlite::SqliteBackend;
    use forge_test_support::log_capture::{capture, capture_on, on_target};
    use forge_types::{
        Action, ActionId, AuthorAccount, ChatSegment, DeclaredVariable, ModerationMarks,
        PlatformId, PlatformScope, Queue, QueueId, SubActionStep, TriggerInstance,
        TriggerInstanceId, UserBadge, VariableSchema, VariantKind,
    };
    use serde_json::json;

    use rstest::rstest;

    use super::*;
    use crate::{QueueMode, QueueScheduler, triggers::register_core_triggers};

    const DECLARED_ECHO_BOUND: Duration = Duration::from_secs(30);

    fn declared_echo_bounds(_: PlatformId) -> ChatEchoBounds {
        ChatEchoBounds::over_gateway(DECLARED_ECHO_BOUND)
    }
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_events::EventSubscription;

    async fn make_backend() -> Sandboxed<Arc<SqliteBackend>> {
        sandboxed_backend().await.map(Arc::new)
    }

    fn log_action(id: ActionId, queue_id: QueueId) -> Action {
        Action {
            id,
            name: "test-action".to_string(),
            group: None,
            queue_id,
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: forge_types::ExecutionMode::Sequential,
            description: None,
            sub_actions: vec![SubActionStep {
                kind_id: SUCCEEDING_STEP_KIND.to_owned(),
                config: BTreeMap::new(),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            }],
        }
    }

    fn custom_event_instance(event_name: &str) -> TriggerInstance {
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert(
            "event_name".to_owned(),
            forge_types::Variant::String(event_name.to_owned()),
        );
        TriggerInstance {
            id: TriggerInstanceId::new(),
            kind_id: "script.event.custom".to_owned(),
            name: "custom".to_owned(),
            overrides,
            enabled: true,
            user_defined: true,
            platform_scope: Default::default(),
            cooldown_secs: 0,
            cooldown_global: true,
            permission_rung: forge_types::PermissionRung::Everyone,
        }
    }

    const HANG_GUARD: Duration = Duration::from_secs(30);

    async fn collect_kind(sub: &mut EventSubscription, target: &str) -> Option<Event> {
        tokio::time::timeout(HANG_GUARD, async {
            loop {
                match sub.recv().await {
                    Ok(ev) if ev.kind == target => return Some(ev),
                    Ok(_) | Err(forge_events::EventsError::LaggingReceiver) => {}
                    Err(_) => return None,
                }
            }
        })
        .await
        .ok()
        .flatten()
    }

    const SUCCEEDING_STEP_KIND: &str = "test.succeed";

    struct SucceedingStep;

    impl forge_registry::StepCatalogEntry for SucceedingStep {
        fn category(&self) -> forge_registry::SubActionCategory {
            forge_registry::SubActionCategory::Util
        }
        fn label(&self) -> &str {
            ""
        }
        fn summary(&self) -> &str {
            ""
        }
        fn search_text(&self) -> &str {
            ""
        }
        fn icon_name(&self) -> &str {
            ""
        }
    }

    #[async_trait::async_trait]
    impl forge_registry::SubActionRunner for SucceedingStep {
        fn id(&self) -> &str {
            SUCCEEDING_STEP_KIND
        }
        async fn execute(
            &self,
            _: &forge_types::SubActionConfig,
            ctx: &forge_registry::RunContext<'_>,
        ) -> (
            forge_types::SubActionTelemetry,
            Option<forge_types::ArgStack>,
        ) {
            (
                forge_registry::StepTimer::start(ctx, SUCCEEDING_STEP_KIND).success(),
                None,
            )
        }
    }

    fn succeeding_step_registry() -> Arc<SubActionRegistry> {
        let mut steps = SubActionRegistry::new();
        steps.register(Box::new(SucceedingStep)).unwrap();
        Arc::new(steps)
    }

    fn core_trigger_registry() -> Arc<TriggerRegistry> {
        let mut triggers = TriggerRegistry::new();
        register_core_triggers(&mut triggers).unwrap();
        Arc::new(triggers)
    }

    fn spawn_pipeline(
        bus: &Arc<EventBus>,
        dp: &Arc<dyn DataProvider>,
        queues: Vec<Queue>,
    ) -> (Arc<Catalog>, QueueSchedulerHandle) {
        let catalog = Catalog::new(
            dp.action_repo(),
            dp.trigger_instance_repo(),
            dp.catalog_revision(),
        );
        let engine = crate::action_engine::spawn_action_engine(crate::ActionEngineParts {
            bus: Arc::clone(bus),
            catalog: Arc::clone(&catalog),
            actions: dp.action_repo(),
            history: dp.history_repo(),
            sub_action_registry: succeeding_step_registry(),
            cancel_registry: Arc::new(crate::action_cancel::ActionCancelRegistry::new()),
            date_names: forge_bus::DateNamesHandle::default(),
            config: crate::EngineTunables::default(),
        });
        (
            catalog,
            QueueScheduler::spawn(engine, Arc::clone(bus), queues),
        )
    }

    struct EvaluatorFixture {
        bus: Arc<EventBus>,
        registry: Arc<TriggerRegistry>,
        catalog: Arc<Catalog>,
        scheduler: QueueSchedulerHandle,
        _backend: Sandboxed<Arc<SqliteBackend>>,
    }

    async fn fixture(bus: Arc<EventBus>) -> EvaluatorFixture {
        let backend = make_backend().await;
        let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;

        let q_id = QueueId::new();
        let a_id = ActionId::new();
        let queue = Queue {
            id: q_id,
            name: "default".into(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(8).unwrap(),
        };
        let action = log_action(a_id, q_id);
        let instance = custom_event_instance("my_event");

        dp.queue_repo().save(&queue).await.unwrap();
        dp.action_repo().save(&action).await.unwrap();
        dp.trigger_instance_repo().save(&instance).await.unwrap();
        backend
            .trigger_instance_repo()
            .link_action_at(a_id, instance.id, 0)
            .await
            .unwrap();

        let (catalog, scheduler) = spawn_pipeline(&bus, &dp, vec![queue]);

        EvaluatorFixture {
            bus,
            registry: core_trigger_registry(),
            catalog,
            scheduler,
            _backend: backend,
        }
    }

    impl EvaluatorFixture {
        fn spawn_evaluator(&self) -> TriggerEvaluatorHandle {
            spawn_trigger_evaluator(
                Arc::clone(&self.bus),
                Arc::clone(&self.registry),
                Arc::clone(&self.catalog),
                self.scheduler.clone(),
                EngineTunables::default(),
                declared_echo_bounds,
            )
        }

        fn evaluator(&self, subscription: CriticalSubscription) -> TriggerEvaluator {
            TriggerEvaluator {
                bus: Arc::clone(&self.bus),
                registry: Arc::clone(&self.registry),
                catalog: Arc::clone(&self.catalog),
                scheduler: self.scheduler.clone(),
                subscription,
                cooldowns: CooldownMap::new(EngineTunables::default().max_cooldown_entries),
                resolved: ResolvedBindings::default(),
                own_messages: OwnMessages::new(declared_echo_bounds),
            }
        }
    }

    async fn let_spawned_tasks_park() {
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
    }

    async fn count_done(sub: &mut EventSubscription, wanted: usize) -> usize {
        let mut seen = 0;
        while seen < wanted && collect_kind(sub, "action.done").await.is_some() {
            seen += 1;
        }
        seen
    }

    fn matching_event() -> Event {
        Event::new(
            EventSource::Server,
            "custom.my_event",
            json!({ "user": "alice" }),
        )
    }

    const COMMAND_KIND: &str = "test.chat.command";
    const PHRASE: &str = "!go";
    const LINE: &str = "!go secretword";
    const TAIL: &str = "secretword";

    fn message_variable(name: &str) -> DeclaredVariable {
        DeclaredVariable {
            name: name.to_owned(),
            kind: VariantKind::String,
            synthesis: Some(SynthesisHint::Message),
        }
    }

    struct CommandDescriptor {
        family: Option<ChatTriggerFamily>,
        matches: bool,
        schema: Option<VariableSchema>,
        reads_the_command_line: bool,
        source: EventSource,
    }

    impl CommandDescriptor {
        fn command() -> Self {
            Self {
                source: EventSource::Twitch,
                family: Some(ChatTriggerFamily::Command),
                matches: true,
                schema: Some(VariableSchema {
                    variables: vec![message_variable("message_text")],
                }),
                reads_the_command_line: false,
            }
        }
    }

    impl TriggerCatalogEntry for CommandDescriptor {
        fn category(&self) -> TriggerCategory {
            TriggerCategory::Chat
        }

        fn label(&self) -> &str {
            "fake"
        }

        fn summary(&self) -> &str {
            ""
        }

        fn search_text(&self) -> &str {
            ""
        }

        fn icon_name(&self) -> &str {
            ""
        }
    }

    impl TriggerKindDescriptor for CommandDescriptor {
        fn id(&self) -> &str {
            COMMAND_KIND
        }
        fn platform_contract(&self) -> KindPlatformContract {
            KindPlatformContract::Universal
        }
        fn default_config(&self) -> TriggerConfig {
            let mut config = TriggerConfig::new();
            config.insert("phrase".to_owned(), Variant::String(PHRASE.to_owned()));
            config
        }
        fn config_fields(&self) -> Vec<FormField> {
            Vec::new()
        }
        fn event_filter(&self) -> EventFilter {
            EventFilter {
                source: Some(self.source),
                kind_prefix: Some("test.chat".to_owned()),
            }
        }
        fn matches_trigger(&self, _: &TriggerConfig, _: &Event) -> bool {
            self.matches
        }
        fn build_arg_stack(&self, event: &Event) -> ArgStack {
            let line = event
                .payload
                .get("line")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            ArgStack::new()
                .set("message_text".to_owned(), Variant::String(line.to_owned()))
                .set("user".to_owned(), Variant::String("alice".to_owned()))
                .set(
                    COMMAND_TAIL_VARIABLE.to_owned(),
                    Variant::String(line.strip_prefix(PHRASE).unwrap_or(line).trim().to_owned()),
                )
        }
        fn output_schema(&self) -> Option<VariableSchema> {
            self.schema.clone()
        }
        fn variables(&self) -> Option<forge_registry::TriggerVariables> {
            self.reads_the_command_line.then(|| {
                forge_registry::TriggerVariables::new().command_line(|event| {
                    event
                        .payload
                        .get("line")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_owned()
                })
            })
        }
        fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
            self.family
        }
    }

    fn chat_payload(author: &str, line: &str, badges: Vec<UserBadge>) -> ChatPayload {
        ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: "m-1".to_owned(),
            author: author.to_owned(),
            author_color: None,
            segments: vec![ChatSegment::Text {
                text: line.to_owned(),
            }],
            badges,
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::Other,
            mirrored: false,
        }
    }

    fn command_event(line: &str, author: &str, badges: Vec<UserBadge>) -> Event {
        let chat = chat_payload(author, line, badges);
        Event::new(
            EventSource::Twitch,
            "test.chat.message",
            json!({
                "line": line,
                (ChatPayload::KEY): serde_json::to_value(&chat).unwrap(),
            }),
        )
    }

    fn command_instance(
        scope: PlatformScope,
        rung: PermissionRung,
        cooldown_secs: u32,
    ) -> TriggerInstance {
        TriggerInstance {
            id: TriggerInstanceId::new(),
            kind_id: COMMAND_KIND.to_owned(),
            name: "cmd".to_owned(),
            overrides: BTreeMap::new(),
            enabled: true,
            user_defined: true,
            platform_scope: scope,
            cooldown_secs,
            cooldown_global: true,
            permission_rung: rung,
        }
    }

    fn decide_harness(descriptor: CommandDescriptor) -> (Arc<EventBus>, TriggerEvaluator) {
        let mut registry = TriggerRegistry::new();
        registry.register(Box::new(descriptor)).unwrap();
        decide_harness_with(registry)
    }

    fn decide_harness_with(registry: TriggerRegistry) -> (Arc<EventBus>, TriggerEvaluator) {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let actions: Arc<dyn forge_storage::ActionRepo> =
            Arc::new(forge_storage::MockActionRepo::new());
        let catalog = Catalog::new(
            Arc::clone(&actions),
            Arc::new(forge_storage::MockTriggerInstanceRepo::new()),
            forge_storage::CatalogRevision::new(),
        );
        let engine = crate::action_engine::spawn_action_engine(crate::ActionEngineParts {
            bus: Arc::clone(&bus),
            catalog: Arc::clone(&catalog),
            actions,
            history: Arc::new(forge_storage::MockHistoryRepo::new()),
            sub_action_registry: Arc::new(SubActionRegistry::new()),
            cancel_registry: Arc::new(crate::action_cancel::ActionCancelRegistry::new()),
            date_names: forge_bus::DateNamesHandle::default(),
            config: crate::EngineTunables::default(),
        });
        let evaluator = TriggerEvaluator {
            bus: Arc::clone(&bus),
            registry: Arc::new(registry),
            catalog,
            scheduler: QueueScheduler::spawn(engine, Arc::clone(&bus), vec![]),
            subscription: bus.subscribe_critical(TRIGGER_EVALUATOR),
            cooldowns: CooldownMap::new(EngineTunables::default().max_cooldown_entries),
            resolved: ResolvedBindings::default(),
            own_messages: OwnMessages::new(declared_echo_bounds),
        };
        (bus, evaluator)
    }

    async fn stored_harness(descriptor: CommandDescriptor) -> (EvaluatorFixture, TriggerEvaluator) {
        let mut registry = TriggerRegistry::new();
        registry.register(Box::new(descriptor)).unwrap();
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let fixture = fixture(Arc::clone(&bus)).await;
        let evaluator = TriggerEvaluator {
            bus: Arc::clone(&bus),
            registry: Arc::new(registry),
            catalog: Arc::clone(&fixture.catalog),
            scheduler: fixture.scheduler.clone(),
            subscription: bus.subscribe_critical(TRIGGER_EVALUATOR),
            cooldowns: CooldownMap::new(EngineTunables::default().max_cooldown_entries),
            resolved: ResolvedBindings::default(),
            own_messages: OwnMessages::new(declared_echo_bounds),
        };
        (fixture, evaluator)
    }

    fn account_command_event(account: AuthorAccount) -> Event {
        let mut chat = chat_payload("forgebot", LINE, vec![]);
        chat.author_account = account;
        Event::new(
            EventSource::Twitch,
            "test.chat.message",
            json!({
                "line": LINE,
                (ChatPayload::KEY): serde_json::to_value(&chat).unwrap(),
            }),
        )
    }

    fn instance_ignoring_bot_messages(ignore: bool) -> TriggerInstance {
        let mut instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
        instance
            .overrides
            .insert(IGNORE_BOT_MESSAGES_KEY.to_owned(), Variant::Bool(ignore));
        instance
    }

    fn command_matches_published(sub: &mut EventSubscription) -> usize {
        let mut matched = 0;
        while let Ok(Some(event)) = sub.try_recv() {
            if event.kind == "command.matched" {
                matched += 1;
            }
        }
        matched
    }

    struct PrefixDescriptor {
        id: &'static str,
        source: EventSource,
        prefix: &'static str,
        chat_event: Option<forge_registry::ChatEventKind>,
    }

    impl TriggerCatalogEntry for PrefixDescriptor {
        fn category(&self) -> TriggerCategory {
            TriggerCategory::Chat
        }

        fn label(&self) -> &str {
            ""
        }

        fn summary(&self) -> &str {
            ""
        }

        fn search_text(&self) -> &str {
            ""
        }

        fn icon_name(&self) -> &str {
            ""
        }
    }

    impl TriggerKindDescriptor for PrefixDescriptor {
        fn id(&self) -> &str {
            self.id
        }
        fn platform_contract(&self) -> KindPlatformContract {
            KindPlatformContract::Universal
        }
        fn default_config(&self) -> TriggerConfig {
            TriggerConfig::new()
        }
        fn config_fields(&self) -> Vec<FormField> {
            Vec::new()
        }
        fn event_filter(&self) -> EventFilter {
            EventFilter {
                source: Some(self.source),
                kind_prefix: Some(self.prefix.to_owned()),
            }
        }
        fn matches_trigger(&self, _: &TriggerConfig, _: &Event) -> bool {
            true
        }
        fn chat_event(&self) -> Option<forge_registry::ChatEventKind> {
            self.chat_event
        }
    }

    const PREFIX_CASES: &[(&str, EventSource, &str)] = &[
        (
            "twitch.chat.message",
            EventSource::Twitch,
            "twitch.channel.chat.message",
        ),
        (
            "youtube.chat.message",
            EventSource::YouTube,
            "youtube.chat.message",
        ),
        ("twitch.unban", EventSource::Twitch, "twitch.channel.unban"),
        (
            "youtube.member",
            EventSource::YouTube,
            "youtube.channel.member",
        ),
    ];

    fn prefix_harness() -> (Arc<EventBus>, TriggerEvaluator) {
        let mut registry = TriggerRegistry::new();
        for (id, source, prefix) in PREFIX_CASES {
            registry
                .register(Box::new(PrefixDescriptor {
                    id,
                    source: *source,
                    prefix,
                    chat_event: None,
                }))
                .unwrap();
        }
        decide_harness_with(registry)
    }

    fn prefix_instance(kind_id: &str) -> TriggerInstance {
        TriggerInstance {
            kind_id: kind_id.to_owned(),
            ..command_instance(PlatformScope::Any, PermissionRung::Everyone, 0)
        }
    }

    fn chat_event_harness() -> (Arc<EventBus>, TriggerEvaluator) {
        let mut registry = TriggerRegistry::new();
        for (id, prefix, chat_event) in [
            (
                "twitch.raid",
                "twitch.channel.raid",
                Some(forge_registry::ChatEventKind::Raid),
            ),
            ("twitch.chat", "twitch.channel.chat.message", None),
        ] {
            registry
                .register(Box::new(PrefixDescriptor {
                    id,
                    source: EventSource::Twitch,
                    prefix,
                    chat_event,
                }))
                .unwrap();
        }
        decide_harness_with(registry)
    }

    const CATALOG_WAIT: Duration = forge_test_support::HANG_GUARD;

    struct CatalogRig {
        bus: Arc<EventBus>,
        dp: Arc<dyn DataProvider>,
        fence: ActionId,
        target: Action,
        target_instance: TriggerInstance,
        _evaluator: TriggerEvaluatorHandle,
        _backend: Sandboxed<Arc<SqliteBackend>>,
    }

    #[derive(Clone, Copy, Debug)]
    enum CatalogWrite {
        CreateAndLinkTarget,
        EnableTargetAction,
        EnableTargetInstance,
        DisableTargetAction,
        DeleteTargetAction,
        DisableTargetInstance,
        RenameTargetEvent,
        UnlinkTarget,
        MoveTargetToUnscheduledQueue,
    }

    impl CatalogWrite {
        fn target_linked_at_start(self) -> bool {
            !matches!(self, Self::CreateAndLinkTarget)
        }

        fn target_enabled_at_start(self) -> (bool, bool) {
            match self {
                Self::EnableTargetAction => (false, true),
                Self::EnableTargetInstance => (true, false),
                _ => (true, true),
            }
        }

        fn fires_after(self) -> bool {
            matches!(
                self,
                Self::CreateAndLinkTarget | Self::EnableTargetAction | Self::EnableTargetInstance
            )
        }
    }

    async fn catalog_rig(write: CatalogWrite) -> CatalogRig {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let backend = make_backend().await;
        let dp: Arc<dyn DataProvider> = Arc::clone(&backend) as Arc<dyn DataProvider>;
        let queue = Queue {
            id: QueueId::new(),
            name: "serial".into(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::MIN,
        };
        dp.queue_repo().save(&queue).await.unwrap();

        let fence = log_action(ActionId::new(), queue.id);
        let fence_instance = custom_event_instance("fence");
        dp.action_repo().save(&fence).await.unwrap();
        dp.trigger_instance_repo()
            .save(&fence_instance)
            .await
            .unwrap();
        dp.trigger_instance_repo()
            .link_action(fence.id, fence_instance.id)
            .await
            .unwrap();

        let (action_enabled, instance_enabled) = write.target_enabled_at_start();
        let target = Action {
            enabled: action_enabled,
            ..log_action(ActionId::new(), queue.id)
        };
        let target_instance = TriggerInstance {
            enabled: instance_enabled,
            ..custom_event_instance("target")
        };
        if write.target_linked_at_start() {
            dp.action_repo().save(&target).await.unwrap();
            dp.trigger_instance_repo()
                .save(&target_instance)
                .await
                .unwrap();
            dp.trigger_instance_repo()
                .link_action(target.id, target_instance.id)
                .await
                .unwrap();
        }

        let (catalog, scheduler) = spawn_pipeline(&bus, &dp, vec![queue.clone()]);
        let evaluator = spawn_trigger_evaluator(
            Arc::clone(&bus),
            core_trigger_registry(),
            catalog,
            scheduler,
            EngineTunables::default(),
            declared_echo_bounds,
        );

        CatalogRig {
            bus,
            dp,
            fence: fence.id,
            target,
            target_instance,
            _evaluator: evaluator,
            _backend: backend,
        }
    }

    impl CatalogRig {
        async fn target_fires(&self) -> bool {
            let mut sub = self.bus.subscribe();
            self.bus
                .publish(Event::new(EventSource::Server, "custom.target", json!({})));
            self.bus
                .publish(Event::new(EventSource::Server, "custom.fence", json!({})));
            let fence = self.fence.to_string();
            let target = self.target.id.to_string();
            let mut target_started = false;
            loop {
                let event = tokio::time::timeout(CATALOG_WAIT, sub.recv())
                    .await
                    .expect("the fence action never started")
                    .unwrap();
                if event.kind != "action.start" {
                    continue;
                }
                let started = event.payload["action_id"].as_str().unwrap_or_default();
                if started == target {
                    target_started = true;
                } else if started == fence {
                    return target_started;
                }
            }
        }

        async fn apply(&self, write: CatalogWrite) {
            let actions = self.dp.action_repo();
            let instances = self.dp.trigger_instance_repo();
            let (target, instance) = (self.target.id, self.target_instance.id);
            match write {
                CatalogWrite::CreateAndLinkTarget => {
                    actions.save(&self.target).await.unwrap();
                    instances.save(&self.target_instance).await.unwrap();
                    instances.link_action(target, instance).await.unwrap();
                }
                CatalogWrite::EnableTargetAction => {
                    actions.set_enabled(target, true).await.unwrap();
                }
                CatalogWrite::EnableTargetInstance => {
                    instances.set_enabled(instance, true).await.unwrap();
                }
                CatalogWrite::DisableTargetAction => {
                    actions.set_enabled(target, false).await.unwrap();
                }
                CatalogWrite::DeleteTargetAction => {
                    self.dp
                        .commit_changes(&[forge_storage::StoreChange::DeleteAction(target)])
                        .await
                        .unwrap();
                }
                CatalogWrite::DisableTargetInstance => {
                    instances.set_enabled(instance, false).await.unwrap();
                }
                CatalogWrite::RenameTargetEvent => {
                    instances
                        .save(&TriggerInstance {
                            id: instance,
                            ..custom_event_instance("renamed")
                        })
                        .await
                        .unwrap();
                }
                CatalogWrite::UnlinkTarget => {
                    instances.unlink_action(target, instance).await.unwrap();
                }
                CatalogWrite::MoveTargetToUnscheduledQueue => {
                    let unscheduled = Queue {
                        id: QueueId::new(),
                        name: "unscheduled".into(),
                        description: String::new(),
                        concurrency: std::num::NonZeroU32::MIN,
                    };
                    self.dp.queue_repo().save(&unscheduled).await.unwrap();
                    actions
                        .save(&Action {
                            queue_id: unscheduled.id,
                            ..self.target.clone()
                        })
                        .await
                        .unwrap();
                }
            }
        }
    }

    fn timer_instance(scope: PlatformScope) -> TriggerInstance {
        TriggerInstance {
            kind_id: crate::triggers::TIMER_TICK_KIND.to_owned(),
            ..command_instance(scope, PermissionRung::Everyone, 0)
        }
    }

    fn tick_for(instance: &TriggerInstance) -> Event {
        let config = crate::triggers::TimerTickDescriptor.default_config();
        crate::triggers::TimerSchedule::from_config(&config).tick_event(instance.id, 0)
    }

    fn timer_harness() -> (Arc<EventBus>, TriggerEvaluator) {
        let mut registry = TriggerRegistry::new();
        registry
            .register(Box::new(crate::triggers::TimerTickDescriptor))
            .unwrap();
        registry
            .register(Box::new(PrefixDescriptor {
                id: "twitch.chat.message",
                source: EventSource::Twitch,
                prefix: "twitch.channel.chat.message",
                chat_event: None,
            }))
            .unwrap();
        decide_harness_with(registry)
    }

    struct CooldownRig {
        fixture: EvaluatorFixture,
        evaluator: TriggerEvaluator,
        instance: TriggerInstance,
    }

    impl CooldownRig {
        async fn new(cooldown_global: bool) -> Self {
            let (fixture, evaluator) = stored_harness(CommandDescriptor::command()).await;
            let instance = TriggerInstance {
                cooldown_global,
                ..command_instance(PlatformScope::Any, PermissionRung::Everyone, 60)
            };
            fixture
                ._backend
                .trigger_instance_repo()
                .save(&instance)
                .await
                .unwrap();
            Self {
                fixture,
                evaluator,
                instance,
            }
        }

        async fn bound_queue(&self) -> QueueId {
            let queue = Queue {
                id: QueueId::new(),
                name: format!("queue {}", QueueId::new()),
                description: String::new(),
                concurrency: std::num::NonZeroU32::new(8).unwrap(),
            };
            let action = log_action(ActionId::new(), queue.id);
            let backend = &self.fixture._backend;
            backend.queue_repo().save(&queue).await.unwrap();
            backend.action_repo().save(&action).await.unwrap();
            backend
                .trigger_instance_repo()
                .link_action(action.id, self.instance.id)
                .await
                .unwrap();
            self.fixture
                .scheduler
                .register(queue.clone())
                .await
                .unwrap();
            queue.id
        }

        async fn fill_to_cap(&self, queue: QueueId) {
            self.fixture
                .scheduler
                .set_mode(queue, QueueMode::HOLDING)
                .await
                .unwrap();
            for _ in 0..crate::queue_scheduler::MAX_PENDING_PER_QUEUE {
                self.fixture
                    .scheduler
                    .dispatch(SchedulerRequest {
                        queue_id: queue,
                        action_id: ActionId::new(),
                        trigger_event_id: forge_types::EventId::new(),
                        trigger_kind: None,
                        manual_test: false,
                        initial_args: ArgStack::new(),
                        admission: QueueAdmission::default(),
                    })
                    .unwrap();
            }
        }

        async fn fire(&mut self) {
            let event = command_event(LINE, "alice", vec![]);
            self.evaluator.handle(&event).await;
        }

        fn window_is_open(&mut self) -> bool {
            let instance = self.instance.clone();
            let later = command_event(LINE, "alice", vec![]);
            self.evaluator.decide(&instance, &later).is_some()
        }
    }

    #[derive(Clone, Copy, Debug)]
    enum Refusal {
        Paused,
        Overflow,
        Deleted,
    }

    async fn refuse(rig: &CooldownRig, queue: QueueId, refusal: Refusal) {
        match refusal {
            Refusal::Paused => {
                rig.fixture
                    .scheduler
                    .set_mode(queue, QueueMode::PAUSED)
                    .await
                    .unwrap();
            }
            Refusal::Overflow => rig.fill_to_cap(queue).await,
            Refusal::Deleted => {
                rig.fixture.scheduler.deregister(queue).await.unwrap();
            }
        }
    }

    fn platform_line(
        platform: PlatformId,
        line: &str,
        account: AuthorAccount,
        badges: Vec<UserBadge>,
    ) -> Event {
        let mut chat = chat_payload("someone", line, badges);
        chat.author_account = account;
        Event::new(
            EventSource::from(platform),
            "test.chat.message",
            json!({
                "line": line,
                (ChatPayload::KEY): serde_json::to_value(&chat).unwrap(),
            }),
        )
    }

    fn streamer_line(platform: PlatformId, line: &str) -> Event {
        platform_line(
            platform,
            line,
            AuthorAccount::Streamer,
            vec![UserBadge::Broadcaster],
        )
    }

    fn echo_harness(platform: PlatformId) -> TriggerEvaluator {
        decide_harness(CommandDescriptor {
            source: EventSource::from(platform),
            ..CommandDescriptor::command()
        })
        .1
    }

    async fn past_cold_start_guard(platform: PlatformId) -> TriggerEvaluator {
        let mut evaluator = echo_harness(platform);
        let healthy = forge_events::ChatReceiveHealthChanged {
            health: forge_events::ChatReceiveHealth::Healthy,
        }
        .into_event(EventSource::from(platform), None);
        evaluator.own_messages.observe(&healthy, observed_now());
        tokio::time::advance(DECLARED_ECHO_BOUND + Duration::from_secs(1)).await;
        evaluator
    }

    fn broadcaster_only(ignore_bot_messages: bool) -> TriggerInstance {
        let mut instance = instance_ignoring_bot_messages(ignore_bot_messages);
        instance.permission_rung = PermissionRung::Broadcaster;
        instance
    }

    fn fires_after(
        evaluator: &mut TriggerEvaluator,
        sends: &[Event],
        instance: &TriggerInstance,
        line: &Event,
    ) -> bool {
        for send in sends {
            evaluator.own_messages.observe(send, observed_now());
        }
        evaluator.own_messages.observe(line, observed_now());
        evaluator.decide(instance, line).is_some()
    }

    fn attempt(
        platform: PlatformId,
        text: &str,
        origin: forge_events::SendOrigin,
        sent_as: Option<forge_events::SenderRole>,
    ) -> Event {
        forge_events::ChatSendAttempt {
            channel: platform.as_str().to_owned(),
            message: text.to_owned(),
            sent_as,
            origin,
        }
        .into_event(EventSource::from(platform), Some(EventId::new()))
    }

    fn automation_attempt(
        platform: PlatformId,
        text: &str,
        sent_as: Option<forge_events::SenderRole>,
    ) -> Event {
        attempt(
            platform,
            text,
            forge_events::SendOrigin::Automation,
            sent_as,
        )
    }

    fn default_bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    fn blocked_events(sub: &mut EventSubscription) -> Vec<Event> {
        let mut blocked = Vec::new();
        while let Ok(Some(event)) = sub.try_recv() {
            if event.kind == TRIGGER_BLOCKED_KIND {
                blocked.push(event);
            }
        }
        blocked
    }

    mod dispatch {
        use super::*;

        #[tokio::test]
        async fn runs_action_for_matching_custom_event() {
            let bus = default_bus();
            let fixture = fixture(Arc::clone(&bus)).await;
            let mut sub = bus.subscribe();
            let _handle = fixture.spawn_evaluator();

            bus.publish(matching_event());

            assert!(collect_kind(&mut sub, "action.done").await.is_some());
        }

        #[tokio::test]
        async fn ignores_non_matching_custom_event() {
            let bus = default_bus();
            let fixture = fixture(Arc::clone(&bus)).await;
            let mut sub = bus.subscribe();
            let _handle = fixture.spawn_evaluator();

            bus.publish(Event::new(
                EventSource::Server,
                "custom.other_event",
                json!({}),
            ));
            let matching = Event::new(EventSource::Server, "custom.my_event", json!({}));
            let matching_id = matching.id;
            bus.publish(matching);

            let started = collect_kind(&mut sub, "action.start").await.unwrap();
            assert_eq!(started.caused_by, Some(matching_id));
        }
    }

    mod shutdown {
        use super::*;

        #[tokio::test]
        async fn drains_idle_evaluator_without_another_event() {
            let fixture = fixture(default_bus()).await;
            let handle = fixture.spawn_evaluator();
            let_spawned_tasks_park().await;

            assert_eq!(
                handle.shutdown(HANG_GUARD).await,
                forge_net::TaskShutdown::Drained
            );
        }

        #[tokio::test]
        async fn dispatches_every_event_queued_before_first_poll() {
            let bus = default_bus();
            let fixture = fixture(Arc::clone(&bus)).await;
            let mut sub = bus.subscribe();
            let handle = fixture.spawn_evaluator();
            bus.publish(matching_event());
            bus.publish(matching_event());

            let stopped = handle.shutdown(HANG_GUARD).await == forge_net::TaskShutdown::Drained;

            assert_eq!((stopped, count_done(&mut sub, 2).await), (true, 2));
        }

        #[tokio::test]
        async fn dispatches_event_in_hand_when_stop_arrives() {
            let bus = default_bus();
            let fixture = fixture(Arc::clone(&bus)).await;
            let mut sub = bus.subscribe();
            let handle = fixture.spawn_evaluator();
            let_spawned_tasks_park().await;
            bus.publish(matching_event());
            tokio::task::yield_now().await;

            let stopped = handle.shutdown(HANG_GUARD).await == forge_net::TaskShutdown::Drained;

            assert_eq!((stopped, count_done(&mut sub, 1).await), (true, 1));
        }

        #[tokio::test]
        async fn run_returns_once_feeding_bus_is_gone() {
            let fixture = fixture(default_bus()).await;
            let gone = default_bus();
            let evaluator = fixture.evaluator(gone.subscribe_critical(TRIGGER_EVALUATOR));
            drop(gone);

            let finished = tokio::time::timeout(HANG_GUARD, evaluator.run(&TaskOwner::new())).await;

            assert!(finished.is_ok());
        }
    }

    mod command_args {
        use super::*;

        #[rstest]
        #[case::command_name("command_name", "shout")]
        #[case::command_tail("command.tail", "alice")]
        #[tokio::test]
        async fn follow_phrase_instance_overrides(#[case] variable: &str, #[case] expected: &str) {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor {
                reads_the_command_line: true,
                ..CommandDescriptor::command()
            });
            let mut instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            instance.overrides.insert(
                "phrase".to_owned(),
                Variant::String("!shout out".to_owned()),
            );
            let event = command_event("!shout out alice", "alice", vec![]);

            let args = evaluator.decide(&instance, &event).unwrap();

            assert_eq!(
                args.get(variable),
                Some(&Variant::String(expected.to_owned()))
            );
        }
    }

    mod command_log {
        use super::*;

        fn matched_command_lines(
            level: Level,
        ) -> Vec<forge_test_support::log_capture::CapturedLine> {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            let event = command_event(LINE, "alice", vec![]);

            capture(level, || {
                evaluator.decide(&instance, &event);
            })
            .1
        }

        #[rstest]
        #[case::phrase("phrase", PHRASE.to_owned())]
        #[case::viewer("viewer", identity_digest("alice"))]
        #[case::arg_count("arg_count", "1".to_owned())]
        #[case::arg_len("arg_len", TAIL.chars().count().to_string())]
        #[tokio::test]
        async fn debug_summary_reports_field(#[case] field: &str, #[case] expected: String) {
            let lines = matched_command_lines(Level::DEBUG);

            let matched = on_target(&lines, DECISION_TARGET)
                .into_iter()
                .find(|line| line.message() == "command matched")
                .unwrap();
            assert_eq!(matched.field(field), Some(expected.as_str()));
        }

        #[tokio::test]
        async fn debug_lines_never_mention_argument_tail() {
            let lines = matched_command_lines(Level::DEBUG);

            assert!(!lines.iter().any(|line| line.mentions(TAIL)));
        }

        #[tokio::test]
        async fn command_line_target_stays_silent_below_trace() {
            let lines = matched_command_lines(Level::DEBUG);

            assert!(on_target(&lines, COMMAND_LINE_TARGET).is_empty());
        }

        #[tokio::test]
        async fn raises_full_line_once_on_command_target_at_trace() {
            let lines = matched_command_lines(Level::TRACE);

            let raised = on_target(&lines, COMMAND_LINE_TARGET);
            assert_eq!(
                raised
                    .iter()
                    .map(|line| (line.level, line.field("line")))
                    .collect::<Vec<_>>(),
                [(Level::TRACE, Some(LINE))]
            );
        }

        #[tokio::test]
        async fn raises_full_line_when_only_command_target_is_traced() {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            let event = command_event(LINE, "alice", vec![]);

            let (_, lines) = capture_on(COMMAND_LINE_TARGET, Level::TRACE, || {
                evaluator.decide(&instance, &event);
            });

            assert_eq!(
                lines
                    .iter()
                    .map(|line| line.field("line"))
                    .collect::<Vec<_>>(),
                [Some(LINE)]
            );
        }

        #[tokio::test]
        async fn trace_keeps_argument_tail_off_decision_target() {
            let lines = matched_command_lines(Level::TRACE);

            assert!(
                !on_target(&lines, DECISION_TARGET)
                    .iter()
                    .any(|line| line.mentions(TAIL))
            );
        }

        fn refusal_lines(
            matches: bool,
            scope: PlatformScope,
            rung: PermissionRung,
            cooldown_secs: u32,
            invocations: usize,
        ) -> Vec<forge_test_support::log_capture::CapturedLine> {
            let descriptor = CommandDescriptor {
                matches,
                ..CommandDescriptor::command()
            };
            let (_bus, mut evaluator) = decide_harness(descriptor);
            let instance = command_instance(scope, rung, cooldown_secs);
            for _ in 1..invocations {
                evaluator.decide(&instance, &command_event(LINE, "alice", vec![]));
            }
            let event = command_event(LINE, "alice", vec![]);
            capture(Level::DEBUG, || {
                evaluator.decide(&instance, &event);
            })
            .1
        }

        fn kick_only() -> PlatformScope {
            PlatformScope::Only(BTreeSet::from([PlatformId::Kick]))
        }

        #[rstest]
        #[case::scope("scope", true, kick_only(), PermissionRung::Everyone, 0, 1)]
        #[case::phrase("phrase", false, PlatformScope::Any, PermissionRung::Everyone, 0, 1)]
        #[case::permission(
            "permission",
            true,
            PlatformScope::Any,
            PermissionRung::Moderator,
            0,
            1
        )]
        #[case::cooldown("cooldown", true, PlatformScope::Any, PermissionRung::Everyone, 30, 2)]
        #[tokio::test]
        async fn refusal_names_its_decision_point(
            #[case] reason: &str,
            #[case] matches: bool,
            #[case] scope: PlatformScope,
            #[case] rung: PermissionRung,
            #[case] cooldown_secs: u32,
            #[case] invocations: usize,
        ) {
            let lines = refusal_lines(matches, scope, rung, cooldown_secs, invocations);

            let refusal = on_target(&lines, DECISION_TARGET)
                .into_iter()
                .find(|line| line.message() == "command trigger did not fire")
                .unwrap();
            assert_eq!(
                (refusal.field("reason"), refusal.field("kind")),
                (Some(reason), Some(COMMAND_KIND))
            );
        }

        #[rstest]
        #[case::scope(true, kick_only(), PermissionRung::Everyone, 0, 1)]
        #[case::phrase(false, PlatformScope::Any, PermissionRung::Everyone, 0, 1)]
        #[case::permission(true, PlatformScope::Any, PermissionRung::Moderator, 0, 1)]
        #[case::cooldown(true, PlatformScope::Any, PermissionRung::Everyone, 30, 2)]
        #[tokio::test]
        async fn refusal_stays_content_free(
            #[case] matches: bool,
            #[case] scope: PlatformScope,
            #[case] rung: PermissionRung,
            #[case] cooldown_secs: u32,
            #[case] invocations: usize,
        ) {
            let lines = refusal_lines(matches, scope, rung, cooldown_secs, invocations);

            assert!(!lines.iter().any(|line| line.mentions(TAIL)));
        }

        #[rstest]
        #[case::message_family(Some(ChatTriggerFamily::Message))]
        #[case::no_family(None)]
        #[tokio::test]
        async fn trigger_outside_command_family_records_no_decision_line(
            #[case] family: Option<ChatTriggerFamily>,
        ) {
            let descriptor = CommandDescriptor {
                family,
                matches: false,
                ..CommandDescriptor::command()
            };
            let (_bus, mut evaluator) = decide_harness(descriptor);
            let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            let event = command_event(LINE, "alice", vec![]);

            let (_, lines) = capture(Level::TRACE, || {
                evaluator.decide(&instance, &event);
            });

            assert!(
                lines.iter().all(
                    |line| line.target != DECISION_TARGET && line.target != COMMAND_LINE_TARGET
                )
            );
        }

        #[tokio::test]
        async fn skipped_bot_command_logs_bot_author_reason() {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            let event = account_command_event(AuthorAccount::ConnectedBot);

            let (_, lines) = capture(Level::DEBUG, || {
                evaluator.decide(&instance, &event);
            });

            let refusal = on_target(&lines, DECISION_TARGET)
                .into_iter()
                .find(|line| line.message() == "command trigger did not fire")
                .unwrap();
            assert_eq!(refusal.field("reason"), Some("bot_author"));
        }
    }

    mod bot_filter {
        use super::*;

        fn default_instance() -> TriggerInstance {
            command_instance(PlatformScope::Any, PermissionRung::Everyone, 0)
        }

        #[rstest]
        #[case::command_by_default(ChatTriggerFamily::Command, default_instance(), false)]
        #[case::command_ignoring_bots(
            ChatTriggerFamily::Command,
            instance_ignoring_bot_messages(true),
            false
        )]
        #[case::command_allowing_bots(
            ChatTriggerFamily::Command,
            instance_ignoring_bot_messages(false),
            true
        )]
        #[case::message_by_default(ChatTriggerFamily::Message, default_instance(), false)]
        #[case::message_ignoring_bots(
            ChatTriggerFamily::Message,
            instance_ignoring_bot_messages(true),
            false
        )]
        #[case::message_allowing_bots(
            ChatTriggerFamily::Message,
            instance_ignoring_bot_messages(false),
            true
        )]
        #[tokio::test]
        async fn fires_on_connected_bot_line_only_when_bot_messages_allowed(
            #[case] family: ChatTriggerFamily,
            #[case] instance: TriggerInstance,
            #[case] fires: bool,
        ) {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor {
                family: Some(family),
                ..CommandDescriptor::command()
            });

            let decision = evaluator.decide(
                &instance,
                &account_command_event(AuthorAccount::ConnectedBot),
            );

            assert_eq!(decision.is_some(), fires);
        }

        #[tokio::test]
        async fn skipped_bot_command_publishes_no_command_match() {
            let (bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let mut observer = bus.subscribe();
            let instance = default_instance();

            evaluator.decide(
                &instance,
                &account_command_event(AuthorAccount::ConnectedBot),
            );
            let after_bot = command_matches_published(&mut observer);
            evaluator.decide(&instance, &account_command_event(AuthorAccount::Other));
            let after_viewer = command_matches_published(&mut observer);

            assert_eq!((after_bot, after_viewer), (0, 1));
        }

        #[rstest]
        #[case::streamer(AuthorAccount::Streamer)]
        #[case::possibly_bot(AuthorAccount::PossiblyBot)]
        #[case::other(AuthorAccount::Other)]
        #[tokio::test]
        async fn fires_for_account_other_than_connected_bot(#[case] account: AuthorAccount) {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor::command());

            let decision = evaluator.decide(&default_instance(), &account_command_event(account));

            assert!(decision.is_some());
        }

        #[tokio::test]
        async fn trigger_outside_chat_families_fires_on_connected_bot_line() {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor {
                family: None,
                ..CommandDescriptor::command()
            });

            let decision = evaluator.decide(
                &default_instance(),
                &account_command_event(AuthorAccount::ConnectedBot),
            );

            assert!(decision.is_some());
        }
    }

    mod gate {
        use super::*;

        #[tokio::test]
        async fn permission_refusal_leaves_cooldown_window_unspent() {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let instance = command_instance(PlatformScope::Any, PermissionRung::Moderator, 30);
            for _ in 0..2 {
                evaluator.decide(&instance, &command_event(LINE, "rando", vec![]));
            }

            let moderator = command_event(LINE, "mod_user", vec![UserBadge::Moderator]);

            assert!(evaluator.decide(&instance, &moderator).is_some());
        }

        #[tokio::test]
        async fn each_matching_instance_publishes_own_command_matched() {
            let (bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let mut observer = bus.subscribe();
            let event = command_event(LINE, "rando", vec![]);

            for _ in 0..2 {
                let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
                evaluator.decide(&instance, &event);
            }

            assert_eq!(command_matches_published(&mut observer), 2);
        }

        #[tokio::test]
        async fn refused_instance_leaves_open_instance_firing_on_same_line() {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let open = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            let gated = command_instance(PlatformScope::Any, PermissionRung::Moderator, 0);
            let event = command_event(LINE, "rando", vec![]);

            let decisions = (
                evaluator.decide(&gated, &event).is_some(),
                evaluator.decide(&open, &event).is_some(),
            );

            assert_eq!(decisions, (false, true));
        }

        #[tokio::test]
        async fn permission_block_names_refused_instance() {
            let (bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let mut observer = bus.subscribe();
            let open = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);
            let gated = command_instance(PlatformScope::Any, PermissionRung::Moderator, 0);
            let event = command_event(LINE, "rando", vec![]);

            evaluator.decide(&open, &event);
            evaluator.decide(&gated, &event);

            let refused: Vec<_> = blocked_events(&mut observer)
                .into_iter()
                .map(|blocked| blocked.payload["instance_id"].clone())
                .collect();
            assert_eq!(refused, [json!(gated.id)]);
        }

        #[tokio::test]
        async fn permission_block_links_refused_event() {
            let (bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let mut observer = bus.subscribe();
            let gated = command_instance(PlatformScope::Any, PermissionRung::Moderator, 0);
            let event = command_event(LINE, "rando", vec![]);

            evaluator.decide(&gated, &event);

            let causes: Vec<_> = blocked_events(&mut observer)
                .into_iter()
                .map(|blocked| blocked.caused_by)
                .collect();
            assert_eq!(causes, [Some(event.id)]);
        }

        #[rstest]
        #[case::missing_envelope(json!({ "line": LINE }))]
        #[case::non_object_envelope(json!({ "line": LINE, (ChatPayload::KEY): 42 }))]
        #[case::partial_envelope(
            json!({ "line": LINE, (ChatPayload::KEY): { "badges": ["moderator"] } })
        )]
        #[tokio::test]
        async fn resolves_unusable_chat_envelope_to_floor_rung(#[case] payload: serde_json::Value) {
            let (bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let mut observer = bus.subscribe();
            let instance = command_instance(PlatformScope::Any, PermissionRung::Subscriber, 0);
            let event = Event::new(EventSource::Twitch, "test.chat.message", payload);

            evaluator.decide(&instance, &event);

            let rungs: Vec<_> = blocked_events(&mut observer)
                .into_iter()
                .map(|blocked| {
                    (
                        blocked.payload["rung_resolved"].clone(),
                        blocked.payload["rung_required"].clone(),
                    )
                })
                .collect();
            assert_eq!(rungs, [(json!("everyone"), json!("subscriber"))]);
        }

        #[tokio::test]
        async fn non_chat_trigger_ignores_permission_rung() {
            let (_bus, mut evaluator) = decide_harness(CommandDescriptor {
                family: None,
                ..CommandDescriptor::command()
            });
            let instance = command_instance(PlatformScope::Any, PermissionRung::Broadcaster, 0);
            let event = Event::new(
                EventSource::Twitch,
                "test.chat.message",
                json!({ "line": LINE }),
            );

            assert!(evaluator.decide(&instance, &event).is_some());
        }

        fn cooldown_block() -> (Option<Event>, EventId) {
            let (bus, mut evaluator) = decide_harness(CommandDescriptor::command());
            let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 30);
            evaluator.decide(&instance, &command_event(LINE, "alice", vec![]));
            let mut observer = bus.subscribe();
            let second = command_event(LINE, "alice", vec![]);

            evaluator.decide(&instance, &second);

            (blocked_events(&mut observer).into_iter().next(), second.id)
        }

        #[tokio::test]
        async fn cooldown_block_names_cooldown_reason() {
            let (blocked, _) = cooldown_block();

            assert_eq!(blocked.unwrap().payload["reason"], json!("cooldown"));
        }

        #[tokio::test]
        async fn cooldown_block_reports_remaining_window() {
            let (blocked, _) = cooldown_block();

            assert!(
                blocked.unwrap().payload["remaining_ms"]
                    .as_u64()
                    .is_some_and(|ms| ms > 0)
            );
        }

        #[tokio::test]
        async fn cooldown_block_makes_no_rung_assertion() {
            let (blocked, _) = cooldown_block();

            let payload = blocked.unwrap().payload;
            assert_eq!(
                (payload.get("rung_required"), payload.get("rung_resolved")),
                (None, None)
            );
        }

        #[tokio::test]
        async fn cooldown_block_links_refused_event() {
            let (blocked, cause) = cooldown_block();

            assert_eq!(blocked.unwrap().caused_by, Some(cause));
        }
    }

    mod matched_line {
        use super::*;

        #[test]
        fn takes_first_message_hint_when_schema_declares_two() {
            let descriptor = CommandDescriptor {
                schema: Some(VariableSchema {
                    variables: vec![message_variable("content"), message_variable("args")],
                }),
                ..CommandDescriptor::command()
            };
            let args = ArgStack::new()
                .set("content".to_owned(), Variant::String(LINE.to_owned()))
                .set("args".to_owned(), Variant::String(TAIL.to_owned()));

            assert_eq!(matched_line(&descriptor, &args), LINE);
        }

        fn username_only() -> Option<VariableSchema> {
            Some(VariableSchema {
                variables: vec![DeclaredVariable {
                    name: "user".to_owned(),
                    kind: VariantKind::String,
                    synthesis: Some(SynthesisHint::Username),
                }],
            })
        }

        fn hinting(name: &str) -> Option<VariableSchema> {
            Some(VariableSchema {
                variables: vec![message_variable(name)],
            })
        }

        #[rstest]
        #[case::no_output_schema(None)]
        #[case::no_message_hint(username_only())]
        #[case::hinted_variable_absent(hinting("message_text"))]
        #[case::hinted_variable_not_string(hinting("count"))]
        fn is_empty_without_string_message_variable(#[case] schema: Option<VariableSchema>) {
            let descriptor = CommandDescriptor {
                schema,
                ..CommandDescriptor::command()
            };
            let args = ArgStack::new()
                .set("user".to_owned(), Variant::String("alice".to_owned()))
                .set("count".to_owned(), Variant::Int(3));

            assert_eq!(matched_line(&descriptor, &args), "");
        }
    }

    mod viewer_digest {
        use super::*;

        #[test]
        fn matches_bridge_digest_for_same_author() {
            let event = command_event(LINE, "alice", vec![]);

            assert_eq!(viewer_digest(&event), Some(identity_digest("alice")));
        }

        #[rstest]
        #[case::no_chat_envelope(json!({ "line": LINE }))]
        #[case::malformed_chat_envelope(json!({ (ChatPayload::KEY): 42 }))]
        #[case::empty_author(json!({
            (ChatPayload::KEY): serde_json::to_value(chat_payload("", LINE, vec![])).unwrap(),
        }))]
        fn is_absent_without_usable_chat_author(#[case] payload: serde_json::Value) {
            let event = Event::new(EventSource::Twitch, "test.chat.message", payload);

            assert!(viewer_digest(&event).is_none());
        }
    }

    mod chat_event {
        use super::*;

        #[tokio::test]
        async fn stream_event_trigger_run_carries_its_chat_event() {
            let (_bus, mut evaluator) = chat_event_harness();
            let event = Event::new(EventSource::Twitch, "twitch.channel.raid", json!({}));

            let args = evaluator.decide(&prefix_instance("twitch.raid"), &event);

            assert_eq!(
                args.as_ref()
                    .and_then(forge_registry::ChatEventKind::of_run),
                Some(forge_registry::ChatEventKind::Raid)
            );
        }

        #[tokio::test]
        async fn plain_chat_trigger_run_carries_no_chat_event() {
            let (_bus, mut evaluator) = chat_event_harness();
            let event = Event::new(
                EventSource::Twitch,
                "twitch.channel.chat.message",
                json!({}),
            );

            let args = evaluator
                .decide(&prefix_instance("twitch.chat"), &event)
                .unwrap();

            assert_eq!(args.get(forge_registry::CHAT_EVENT_VARIABLE), None);
        }
    }

    mod kind_prefix {
        use super::*;

        #[rstest]
        #[case::twitch_chat_message(
            "twitch.chat.message",
            EventSource::Twitch,
            "twitch.channel.chat.message"
        )]
        #[case::youtube_chat_message(
            "youtube.chat.message",
            EventSource::YouTube,
            "youtube.chat.message"
        )]
        #[case::twitch_unban("twitch.unban", EventSource::Twitch, "twitch.channel.unban")]
        #[case::youtube_member("youtube.member", EventSource::YouTube, "youtube.channel.member")]
        #[tokio::test]
        async fn platform_trigger_fires_on_exact_kind_its_prefix_names(
            #[case] id: &str,
            #[case] source: EventSource,
            #[case] kind: &str,
        ) {
            let (_bus, mut evaluator) = prefix_harness();

            let decision =
                evaluator.decide(&prefix_instance(id), &Event::new(source, kind, json!({})));

            assert!(decision.is_some());
        }

        #[rstest]
        #[case::twitch_chat_message_delete(
            "twitch.chat.message",
            EventSource::Twitch,
            "twitch.channel.chat.message_delete"
        )]
        #[case::youtube_chat_message_deleted(
            "youtube.chat.message",
            EventSource::YouTube,
            "youtube.chat.message_deleted"
        )]
        #[case::twitch_unban_request(
            "twitch.unban",
            EventSource::Twitch,
            "twitch.channel.unban_request.create"
        )]
        #[case::youtube_member_gift(
            "youtube.member",
            EventSource::YouTube,
            "youtube.channel.member_gift"
        )]
        #[case::youtube_member_milestone(
            "youtube.member",
            EventSource::YouTube,
            "youtube.channel.member_milestone"
        )]
        #[tokio::test]
        async fn platform_trigger_ignores_sibling_kind_sharing_prefix_text(
            #[case] id: &str,
            #[case] source: EventSource,
            #[case] sibling: &str,
        ) {
            let (_bus, mut evaluator) = prefix_harness();

            let decision = evaluator.decide(
                &prefix_instance(id),
                &Event::new(source, sibling, json!({})),
            );

            assert!(decision.is_none());
        }
    }

    mod catalog_write {
        use super::*;

        #[rstest]
        #[case::create_and_link_target(CatalogWrite::CreateAndLinkTarget)]
        #[case::enable_target_action(CatalogWrite::EnableTargetAction)]
        #[case::enable_target_instance(CatalogWrite::EnableTargetInstance)]
        #[case::disable_target_action(CatalogWrite::DisableTargetAction)]
        #[case::delete_target_action(CatalogWrite::DeleteTargetAction)]
        #[case::disable_target_instance(CatalogWrite::DisableTargetInstance)]
        #[case::rename_target_event(CatalogWrite::RenameTargetEvent)]
        #[case::unlink_target(CatalogWrite::UnlinkTarget)]
        #[case::move_target_to_unscheduled_queue(CatalogWrite::MoveTargetToUnscheduledQueue)]
        #[tokio::test]
        async fn next_event_is_evaluated_against_returned_write(#[case] write: CatalogWrite) {
            let rig = catalog_rig(write).await;
            assert_eq!(rig.target_fires().await, !write.fires_after());

            rig.apply(write).await;

            assert_eq!(rig.target_fires().await, write.fires_after());
        }
    }

    mod timer_tick {
        use super::*;

        #[tokio::test]
        async fn tick_fires_timer_instance_it_names() {
            let (_bus, mut evaluator) = timer_harness();
            let named = timer_instance(PlatformScope::Any);

            assert!(evaluator.decide(&named, &tick_for(&named)).is_some());
        }

        #[tokio::test]
        async fn tick_skips_timer_instance_it_does_not_name() {
            let (_bus, mut evaluator) = timer_harness();
            let named = timer_instance(PlatformScope::Any);
            let other = timer_instance(PlatformScope::Any);

            assert!(evaluator.decide(&other, &tick_for(&named)).is_none());
        }

        #[tokio::test]
        async fn platform_scoped_timer_fires_on_its_own_tick() {
            let (_bus, mut evaluator) = timer_harness();
            let kick_only = PlatformScope::Only(BTreeSet::from([PlatformId::Kick]));
            let named = timer_instance(kick_only);

            assert!(evaluator.decide(&named, &tick_for(&named)).is_some());
        }

        #[rstest]
        #[case::missing_instance_id(json!({}))]
        #[case::numeric_instance_id(json!({ "instance_id": 7 }))]
        #[case::empty_instance_id(json!({ "instance_id": "" }))]
        #[tokio::test]
        async fn ignores_tick_without_usable_instance_id(#[case] payload: serde_json::Value) {
            let (_bus, mut evaluator) = timer_harness();
            let named = timer_instance(PlatformScope::Any);
            let tick = Event::new(
                EventSource::Timer,
                crate::triggers::TIMER_TICK_KIND,
                payload,
            );

            assert!(evaluator.decide(&named, &tick).is_none());
        }

        #[tokio::test]
        async fn untargeted_trigger_ignores_instance_id_in_payload() {
            let (_bus, mut evaluator) = timer_harness();
            let chat = prefix_instance("twitch.chat.message");
            let event = Event::new(
                EventSource::Twitch,
                "twitch.channel.chat.message",
                json!({ "instance_id": TriggerInstanceId::new() }),
            );

            assert!(evaluator.decide(&chat, &event).is_some());
        }
    }

    mod cooldown {
        use super::*;

        #[rstest]
        #[case::global_paused(true, Refusal::Paused)]
        #[case::global_overflow(true, Refusal::Overflow)]
        #[case::global_deleted(true, Refusal::Deleted)]
        #[case::per_viewer_paused(false, Refusal::Paused)]
        #[case::per_viewer_overflow(false, Refusal::Overflow)]
        #[case::per_viewer_deleted(false, Refusal::Deleted)]
        #[tokio::test]
        async fn run_every_queue_refuses_leaves_window_unspent(
            #[case] global: bool,
            #[case] refusal: Refusal,
        ) {
            let mut rig = CooldownRig::new(global).await;
            let queue = rig.bound_queue().await;
            refuse(&rig, queue, refusal).await;

            rig.fire().await;

            assert!(rig.window_is_open());
        }

        #[rstest]
        #[case::global(true)]
        #[case::per_viewer(false)]
        #[tokio::test]
        async fn run_queue_accepts_spends_window(#[case] global: bool) {
            let mut rig = CooldownRig::new(global).await;
            rig.bound_queue().await;

            rig.fire().await;

            assert!(!rig.window_is_open());
        }

        #[tokio::test]
        async fn run_held_in_buffering_queue_spends_window() {
            let mut rig = CooldownRig::new(true).await;
            let queue = rig.bound_queue().await;
            rig.fixture
                .scheduler
                .set_mode(queue, QueueMode::HOLDING)
                .await
                .unwrap();

            rig.fire().await;

            assert!(!rig.window_is_open());
        }

        #[rstest]
        #[case::first_queue_refuses(0)]
        #[case::second_queue_refuses(1)]
        #[tokio::test]
        async fn fan_out_with_one_accepting_queue_spends_window(#[case] refused_index: usize) {
            let mut rig = CooldownRig::new(true).await;
            let queues = [rig.bound_queue().await, rig.bound_queue().await];
            refuse(&rig, queues[refused_index], Refusal::Paused).await;

            rig.fire().await;

            assert!(!rig.window_is_open());
        }

        #[tokio::test]
        async fn refused_event_leaves_earlier_viewers_window_spent() {
            let mut rig = CooldownRig::new(false).await;
            let queue = rig.bound_queue().await;
            rig.fire().await;
            rig.fixture
                .scheduler
                .set_mode(queue, QueueMode::PAUSED)
                .await
                .unwrap();

            rig.fire().await;

            assert!(!rig.window_is_open());
        }

        #[tokio::test]
        async fn next_accepted_run_spends_window_left_by_refusal() {
            let mut rig = CooldownRig::new(true).await;
            let queue = rig.bound_queue().await;
            rig.fixture
                .scheduler
                .set_mode(queue, QueueMode::PAUSED)
                .await
                .unwrap();
            rig.fire().await;
            rig.fixture
                .scheduler
                .set_mode(queue, QueueMode::RUNNING)
                .await
                .unwrap();

            rig.fire().await;

            assert!(!rig.window_is_open());
        }

        fn test_marked_event() -> Event {
            let mut event = command_event(LINE, "alice", vec![]);
            event.mark_test_in_object_payload();
            event
        }

        fn replayed_event() -> Event {
            let mut event = command_event(LINE, "alice", vec![]);
            event.replay = true;
            event
        }

        #[rstest]
        #[case::test_marked(test_marked_event())]
        #[case::replayed(replayed_event())]
        #[tokio::test]
        async fn rehearsal_event_fires_while_window_is_spent(#[case] rehearsal: Event) {
            let mut rig = CooldownRig::new(true).await;
            rig.bound_queue().await;
            rig.fire().await;
            let instance = rig.instance.clone();

            assert!(rig.evaluator.decide(&instance, &rehearsal).is_some());
        }

        #[rstest]
        #[case::test_marked(test_marked_event())]
        #[case::replayed(replayed_event())]
        #[tokio::test]
        async fn rehearsal_run_leaves_window_unspent(#[case] rehearsal: Event) {
            let mut rig = CooldownRig::new(true).await;
            rig.bound_queue().await;

            rig.evaluator.handle(&rehearsal).await;

            assert!(rig.window_is_open());
        }
    }

    mod own_echo {
        use super::*;

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test(start_paused = true)]
        async fn forge_echo_never_reaches_broadcaster_only_command(#[case] platform: PlatformId) {
            let mut evaluator = past_cold_start_guard(platform).await;

            assert!(!fires_after(
                &mut evaluator,
                &[automation_attempt(platform, LINE, None)],
                &broadcaster_only(false),
                &streamer_line(platform, LINE)
            ));
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test(start_paused = true)]
        async fn streamer_line_keeps_broadcaster_standing_when_nothing_sent(
            #[case] platform: PlatformId,
        ) {
            let mut evaluator = past_cold_start_guard(platform).await;

            assert!(fires_after(
                &mut evaluator,
                &[],
                &broadcaster_only(true),
                &streamer_line(platform, LINE)
            ));
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test(start_paused = true)]
        async fn streamer_line_keeps_broadcaster_standing_after_composer_line(
            #[case] platform: PlatformId,
        ) {
            let mut evaluator = past_cold_start_guard(platform).await;
            let composer = attempt(platform, LINE, forge_events::SendOrigin::Operator, None);

            assert!(fires_after(
                &mut evaluator,
                &[composer],
                &broadcaster_only(true),
                &streamer_line(platform, LINE)
            ));
        }

        #[tokio::test]
        async fn streamer_line_loses_broadcaster_standing_before_receive_is_healthy() {
            assert!(!fires_after(
                &mut echo_harness(PlatformId::Twitch),
                &[],
                &broadcaster_only(true),
                &streamer_line(PlatformId::Twitch, LINE)
            ));
        }

        #[rstest]
        #[case::twitch(PlatformId::Twitch)]
        #[case::youtube(PlatformId::YouTube)]
        #[case::kick(PlatformId::Kick)]
        #[tokio::test(start_paused = true)]
        async fn forge_never_retriggers_itself_through_own_echo(#[case] platform: PlatformId) {
            let mut evaluator = past_cold_start_guard(platform).await;
            let instance = command_instance(PlatformScope::Any, PermissionRung::Everyone, 0);

            assert!(!fires_after(
                &mut evaluator,
                &[automation_attempt(platform, LINE, None)],
                &instance,
                &streamer_line(platform, LINE)
            ));
        }

        #[tokio::test(start_paused = true)]
        async fn forge_echo_fires_with_everyone_standing_when_bot_messages_allowed() {
            let mut evaluator = past_cold_start_guard(PlatformId::Kick).await;
            let everyone = instance_ignoring_bot_messages(false);

            assert!(fires_after(
                &mut evaluator,
                &[automation_attempt(PlatformId::Kick, LINE, None)],
                &everyone,
                &streamer_line(PlatformId::Kick, LINE)
            ));
        }

        fn streamer_send() -> Event {
            automation_attempt(
                PlatformId::Kick,
                "welcome!",
                Some(forge_events::SenderRole::Streamer),
            )
        }

        #[tokio::test(start_paused = true)]
        async fn unverified_own_line_fires_trigger_ignoring_bot_messages() {
            let mut evaluator = past_cold_start_guard(PlatformId::Kick).await;

            assert!(fires_after(
                &mut evaluator,
                &[streamer_send()],
                &instance_ignoring_bot_messages(true),
                &streamer_line(PlatformId::Kick, LINE)
            ));
        }

        #[tokio::test(start_paused = true)]
        async fn unverified_own_line_loses_broadcaster_standing() {
            let mut evaluator = past_cold_start_guard(PlatformId::Kick).await;

            assert!(!fires_after(
                &mut evaluator,
                &[streamer_send()],
                &broadcaster_only(true),
                &streamer_line(PlatformId::Kick, LINE)
            ));
        }
    }
}
