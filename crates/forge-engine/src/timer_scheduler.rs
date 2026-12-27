use std::collections::HashMap;
use std::sync::Arc;

use forge_events::Event;
use forge_net::TaskOwner;
use forge_registry::{TriggerKindDescriptor, effective_config};
use forge_storage::CatalogChanges;
use forge_types::{AuthorAccount, ChatPayload, PlatformScope, Shared, TriggerInstanceId};
use serde::Deserialize;
use tokio::time::Instant;
use tracing::warn;

use crate::catalog::{Catalog, CatalogSnapshot};
use crate::triggers::{TIMER_TICK_KIND, TimerSchedule, TimerTickDescriptor};
use forge_audience_state::StreamLiveHandle;
use forge_audience_state::{ChatRecord, ChatRecordMapper};
use forge_bus::EventBus;
use forge_events::{Delivery, EventSubscription};

const TIMER_SCHEDULER: &str = "timer_scheduler";

struct ArmedTimer {
    schedule: TimerSchedule,
    scope: PlatformScope,
    next_fire: Instant,
    chat_messages: u32,
}

impl ArmedTimer {
    fn fresh(schedule: TimerSchedule, scope: PlatformScope, now: Instant) -> Self {
        Self {
            schedule,
            scope,
            next_fire: now + schedule.interval(),
            chat_messages: 0,
        }
    }

    fn restart(&mut self, now: Instant) {
        self.next_fire = now + self.schedule.interval();
        self.chat_messages = 0;
    }

    fn gates_open(&self, live: bool) -> bool {
        (live || !self.schedule.only_while_live)
            && self.chat_messages >= self.schedule.min_chat_messages
    }
}

struct TimerScheduler {
    bus: Arc<EventBus>,
    catalog: Arc<Catalog>,
    armed: HashMap<TriggerInstanceId, ArmedTimer>,
    live: bool,
    chat: ChatRecordMapper,
    bot_accounts: Shared<Vec<String>>,
}

pub type TimerSchedulerHandle = TaskOwner;

pub fn spawn_timer_scheduler(
    bus: Arc<EventBus>,
    catalog: Arc<Catalog>,
    stream_live: StreamLiveHandle,
    bot_accounts: Shared<Vec<String>>,
) -> TimerSchedulerHandle {
    let chat = bus.subscribe_observer(TIMER_SCHEDULER);
    let changes = catalog.changes();
    let scheduler = TimerScheduler {
        live: stream_live.current().is_live(),
        bus,
        catalog,
        armed: HashMap::new(),
        chat: ChatRecordMapper::default(),
        bot_accounts,
    };
    let tasks = TaskOwner::new();
    let stop = tasks.clone();
    tasks.spawn(async move { scheduler.run(changes, stream_live, chat, &stop).await });
    tasks
}

impl TimerScheduler {
    async fn run(
        mut self,
        mut changes: CatalogChanges,
        mut stream_live: StreamLiveHandle,
        mut chat: EventSubscription,
        stop: &TaskOwner,
    ) {
        self.reconcile().await;
        let mut catalog_open = true;
        let mut live_open = true;
        loop {
            let next_fire = self.armed.values().map(|timer| timer.next_fire).min();
            tokio::select! {
                biased;
                () = stop.stopped() => return,
                revision = changes.changed(), if catalog_open => match revision {
                    Some(_) => self.reconcile().await,
                    None => catalog_open = false,
                },
                state = stream_live.changed(), if live_open => match state {
                    Some(state) => self.follow_live(state.is_live()),
                    None => live_open = false,
                },
                delivery = chat.next() => match delivery {
                    Delivery::Event(event) => self.count_chat(&event),
                    Delivery::Skipped(_) => {}
                    Delivery::Closed => return,
                },
                () = sleep_until_due(next_fire) => self.fire_due(),
            }
        }
    }

    async fn reconcile(&mut self) {
        let snapshot = match self.catalog.current().await {
            Ok(snapshot) => snapshot,
            Err(e) => {
                warn!(error = %e, "timer catalog rebuild failed, keeping armed timers");
                return;
            }
        };
        let wanted = armed_set(&snapshot);
        let now = Instant::now();
        self.armed.retain(|id, _| wanted.contains_key(id));
        for (id, (schedule, scope)) in wanted {
            let unchanged = self
                .armed
                .get(&id)
                .is_some_and(|timer| timer.schedule == schedule && timer.scope == scope);
            if !unchanged {
                self.armed
                    .insert(id, ArmedTimer::fresh(schedule, scope, now));
            }
        }
    }

    fn follow_live(&mut self, live: bool) {
        let went_live = live && !self.live;
        self.live = live;
        if !went_live {
            return;
        }
        let now = Instant::now();
        self.armed
            .values_mut()
            .filter(|timer| timer.schedule.only_while_live)
            .for_each(|timer| timer.restart(now));
    }

    fn count_chat(&mut self, event: &Event) {
        if self.armed.is_empty() || event.replay {
            return;
        }
        let Some(ChatRecord::Row(row)) = self.chat.map(event) else {
            return;
        };
        if row.is_event
            || row.is_from_bot(&self.bot_accounts.load())
            || reported_author_account(event) != Some(AuthorAccount::Other)
        {
            return;
        }
        let platform = event.source.to_platform_id();
        self.armed
            .values_mut()
            .filter(|timer| timer.scope.matches(platform))
            .for_each(|timer| timer.chat_messages = timer.chat_messages.saturating_add(1));
    }

    fn fire_due(&mut self) {
        let now = Instant::now();
        for (id, timer) in &mut self.armed {
            if timer.next_fire > now {
                continue;
            }
            if !timer.gates_open(self.live) {
                timer.next_fire = now + timer.schedule.interval();
                continue;
            }
            self.bus
                .publish(timer.schedule.tick_event(*id, timer.chat_messages));
            timer.restart(now);
        }
    }
}

fn armed_set(
    snapshot: &CatalogSnapshot,
) -> HashMap<TriggerInstanceId, (TimerSchedule, PlatformScope)> {
    let defaults = TimerTickDescriptor.default_config();
    snapshot
        .binding_indexes_for_kinds([TIMER_TICK_KIND])
        .into_iter()
        .filter_map(|index| snapshot.binding(index))
        .map(|binding| {
            let config = effective_config(&defaults, &binding.instance.overrides);
            (
                binding.instance.id,
                (
                    TimerSchedule::from_config(&config),
                    binding.instance.platform_scope.clone(),
                ),
            )
        })
        .collect()
}

fn reported_author_account(event: &Event) -> Option<AuthorAccount> {
    let chat = event.payload.get(ChatPayload::KEY)?;
    ChatPayload::deserialize(chat)
        .ok()
        .map(|payload| payload.author_account)
}

async fn sleep_until_due(next_fire: Option<Instant>) {
    match next_fire {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Mutex as StdMutex;
    use std::time::Duration;

    use forge_events::EventSource;
    use forge_platform_core::ViewerReport;
    use forge_storage::MockActionRepo;
    use forge_storage::MockTriggerInstanceRepo;
    use forge_storage::{ActionRepo, CatalogRevision, TriggerInstanceRepo};
    use forge_types::{
        Action, ActionId, AuthorAccount, ChatPayload, ChatSegment, ModerationMarks, PermissionRung,
        PlatformId, QueueId, TriggerConfig, TriggerInstance, UserBadge, Variant,
    };
    use serde_json::json;
    use tokio::sync::mpsc::UnboundedSender;

    use super::*;
    use crate::test_support::channel_viewer_source;
    use forge_audience_state::spawn_stream_live_signal;
    use forge_audience_state::{LiveViewerAggregatorHandle, spawn_live_viewer_aggregator};
    use forge_bus::NullEventLogRepo;

    const MINUTE: Duration = Duration::from_secs(60);
    const SECOND: Duration = Duration::from_secs(1);

    #[derive(Clone, Copy)]
    struct Timer {
        minutes: i64,
        only_while_live: bool,
        min_chat_messages: i64,
    }

    impl Timer {
        fn every(minutes: i64) -> Self {
            Self {
                minutes,
                only_while_live: false,
                min_chat_messages: 0,
            }
        }

        fn live_only(self) -> Self {
            Self {
                only_while_live: true,
                ..self
            }
        }

        fn after_messages(self, min_chat_messages: i64) -> Self {
            Self {
                min_chat_messages,
                ..self
            }
        }

        fn instance(self) -> TriggerInstance {
            let mut overrides = TriggerConfig::new();
            overrides.insert("interval_minutes".to_owned(), Variant::Int(self.minutes));
            overrides.insert(
                "only_while_live".to_owned(),
                Variant::Bool(self.only_while_live),
            );
            overrides.insert(
                "min_chat_messages".to_owned(),
                Variant::Int(self.min_chat_messages),
            );
            TriggerInstance {
                id: TriggerInstanceId::new(),
                kind_id: TIMER_TICK_KIND.to_owned(),
                name: "timer".to_owned(),
                overrides,
                enabled: true,
                user_defined: true,
                platform_scope: PlatformScope::Any,
                cooldown_secs: 0,
                cooldown_global: true,
                permission_rung: PermissionRung::Everyone,
            }
        }
    }

    fn twitch_only(instance: TriggerInstance) -> TriggerInstance {
        TriggerInstance {
            platform_scope: PlatformScope::Only(BTreeSet::from([PlatformId::Twitch])),
            ..instance
        }
    }

    type Stored<T> = Arc<StdMutex<T>>;

    struct Rig {
        bus: Arc<EventBus>,
        ticks: EventSubscription,
        action: Stored<Action>,
        instances: Stored<Vec<TriggerInstance>>,
        revision: CatalogRevision,
        live_reports: UnboundedSender<ViewerReport>,
        next_message: u32,
        stop: TimerSchedulerHandle,
        _viewers: LiveViewerAggregatorHandle,
        _obs: tokio::sync::watch::Sender<bool>,
    }

    async fn rig(instances: Vec<TriggerInstance>) -> Rig {
        let action: Stored<Action> = Arc::new(StdMutex::new(Action {
            id: ActionId::new(),
            name: "timed".to_owned(),
            group: None,
            queue_id: QueueId::new(),
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: forge_types::ExecutionMode::Sequential,
            description: None,
            sub_actions: vec![],
        }));
        let instances: Stored<Vec<TriggerInstance>> = Arc::new(StdMutex::new(instances));

        let mut action_repo = MockActionRepo::new();
        let listed = Arc::clone(&action);
        action_repo
            .expect_list()
            .returning(move || Ok(vec![listed.lock().unwrap().clone()]));
        let mut instance_repo = MockTriggerInstanceRepo::new();
        let linked = Arc::clone(&instances);
        let linked_action = Arc::clone(&action);
        instance_repo
            .expect_instances_by_action()
            .returning(move || {
                Ok(HashMap::from([(
                    linked_action.lock().unwrap().id,
                    linked.lock().unwrap().clone(),
                )]))
            });

        let revision = CatalogRevision::new();
        let catalog = Catalog::new(
            Arc::new(action_repo) as Arc<dyn ActionRepo>,
            Arc::new(instance_repo) as Arc<dyn TriggerInstanceRepo>,
            revision.clone(),
        );

        let viewers = spawn_live_viewer_aggregator(&forge_net::TaskOwner::new());
        let (obs, obs_active) = tokio::sync::watch::channel(false);
        let stream_live = spawn_stream_live_signal(
            &viewers,
            crate::test_support::WatchedObs(obs_active),
            &TaskOwner::new(),
        );
        let (source, live_reports) = channel_viewer_source();
        viewers.register(PlatformId::Twitch, source);

        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        let ticks = bus.subscribe();
        let stop = spawn_timer_scheduler(Arc::clone(&bus), catalog, stream_live, Shared::default());
        let rig = Rig {
            bus,
            ticks,
            action,
            instances,
            revision,
            live_reports,
            next_message: 0,
            stop,
            _viewers: viewers,
            _obs: obs,
        };
        settle().await;
        rig
    }

    async fn settle() {
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
    }

    impl Rig {
        async fn elapse(&mut self, by: Duration) -> Vec<Event> {
            tokio::time::advance(by).await;
            settle().await;
            let mut ticks = Vec::new();
            while let Ok(Some(event)) = self.ticks.try_recv() {
                if event.kind == TIMER_TICK_KIND {
                    ticks.push(event);
                }
            }
            ticks
        }

        async fn tick_count_over(&mut self, by: Duration) -> usize {
            self.elapse(by).await.len()
        }

        async fn go_live(&self) {
            self.live_reports
                .send(ViewerReport::Live { count: 1 })
                .unwrap();
            settle().await;
        }

        async fn go_offline(&self) {
            self.live_reports.send(ViewerReport::Absent).unwrap();
            settle().await;
        }

        async fn chat(&mut self, source: EventSource) {
            self.post(source, viewer_line()).await;
        }

        async fn post(&mut self, source: EventSource, line: ChatPayload) {
            self.publish(source, serde_json::to_value(&line).unwrap())
                .await;
        }

        async fn publish(&mut self, source: EventSource, mut line: serde_json::Value) {
            self.next_message += 1;
            line["platform_msg_id"] = json!(format!("msg-{}", self.next_message));
            self.bus.publish(Event::new(
                source,
                "chat.message",
                json!({ (ChatPayload::KEY): line }),
            ));
            settle().await;
        }

        async fn viewer_messages(&mut self, count: u32) {
            for _ in 0..count {
                self.chat(EventSource::Twitch).await;
            }
        }

        async fn edit(&self, change: impl FnOnce(&mut Action, &mut Vec<TriggerInstance>)) {
            change(
                &mut self.action.lock().unwrap(),
                &mut self.instances.lock().unwrap(),
            );
            self.revision.advance();
            settle().await;
        }
    }

    fn viewer_line() -> ChatPayload {
        ChatPayload {
            badge_images: Vec::new(),
            platform_msg_id: String::new(),
            author: "viewer".to_owned(),
            author_color: None,
            segments: vec![ChatSegment::Text {
                text: "hello".to_owned(),
            }],
            badges: Vec::new(),
            is_event: false,
            event_detail: None,
            moderation: ModerationMarks::default(),
            author_account: AuthorAccount::Other,
            mirrored: false,
        }
    }

    fn addressed_instance(tick: &Event) -> serde_json::Value {
        tick.payload["instance_id"].clone()
    }

    mod shutdown {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn publishes_no_tick_after_stop_returns() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;
            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 1);

            rig.stop.shutdown(SECOND).await;

            assert_eq!(rig.tick_count_over(60 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn drains_without_waiting_for_armed_timer() {
            let rig = rig(vec![Timer::every(10).instance()]).await;
            let asked = Instant::now();

            let shutdown = rig.stop.shutdown(SECOND).await;

            assert_eq!(
                (shutdown, asked.elapsed()),
                (forge_net::TaskShutdown::Drained, Duration::ZERO)
            );
        }
    }

    mod schedule {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn first_fire_lands_one_interval_after_arming() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;

            let early = rig.tick_count_over(10 * MINUTE - SECOND).await;
            let on_time = rig.tick_count_over(SECOND).await;

            assert_eq!((early, on_time), (0, 1));
        }

        #[tokio::test(start_paused = true)]
        async fn keeps_firing_every_interval_after_first() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;
            rig.elapse(10 * MINUTE).await;

            let counts = [
                rig.tick_count_over(10 * MINUTE - SECOND).await,
                rig.tick_count_over(SECOND).await,
                rig.tick_count_over(10 * MINUTE).await,
            ];

            assert_eq!(counts, [0, 1, 1]);
        }

        #[tokio::test(start_paused = true)]
        async fn tick_names_only_timer_that_came_due() {
            let fast = Timer::every(10).instance();
            let slow = Timer::every(15).instance();
            let fast_id = serde_json::to_value(fast.id).unwrap();
            let mut rig = rig(vec![fast, slow]).await;

            let ticks = rig.elapse(10 * MINUTE).await;

            assert_eq!(
                ticks.iter().map(addressed_instance).collect::<Vec<_>>(),
                vec![fast_id]
            );
        }

        const LONG_SUSPEND: Duration = Duration::from_secs(10 * 10 * 60 + 3 * 60);

        #[tokio::test(start_paused = true)]
        async fn long_suspend_yields_one_late_fire() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;

            assert_eq!(rig.tick_count_over(LONG_SUSPEND).await, 1);
        }

        #[tokio::test(start_paused = true)]
        async fn re_anchors_on_late_fire_after_long_suspend() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;
            rig.elapse(LONG_SUSPEND).await;

            let before_next = rig.tick_count_over(10 * MINUTE - SECOND).await;
            let next = rig.tick_count_over(SECOND).await;

            assert_eq!((before_next, next), (0, 1));
        }
    }

    mod live_state {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn live_only_timer_stays_silent_while_offline() {
            let mut rig = rig(vec![Timer::every(10).live_only().instance()]).await;

            assert_eq!(rig.tick_count_over(30 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn going_live_re_anchors_live_only_timer_to_live_moment() {
            let mut rig = rig(vec![Timer::every(10).live_only().instance()]).await;
            rig.elapse(7 * MINUTE).await;
            rig.go_live().await;

            let at_original_deadline = rig.tick_count_over(3 * MINUTE).await;
            let before_live_deadline = rig.tick_count_over(7 * MINUTE - SECOND).await;
            let at_live_deadline = rig.tick_count_over(SECOND).await;

            assert_eq!(
                (at_original_deadline, before_live_deadline, at_live_deadline),
                (0, 0, 1)
            );
        }

        #[tokio::test(start_paused = true)]
        async fn going_offline_silences_live_only_timer() {
            let mut rig = rig(vec![Timer::every(10).live_only().instance()]).await;
            rig.go_live().await;
            rig.elapse(10 * MINUTE).await;
            rig.go_offline().await;

            assert_eq!(rig.tick_count_over(30 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn going_live_keeps_phase_of_timer_ignoring_live_state() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;
            rig.elapse(7 * MINUTE).await;
            rig.go_live().await;

            assert_eq!(rig.tick_count_over(3 * MINUTE).await, 1);
        }

        #[tokio::test(start_paused = true)]
        async fn going_live_discards_chat_counted_while_offline() {
            let mut rig = rig(vec![
                Timer::every(10).live_only().after_messages(2).instance(),
            ])
            .await;
            rig.viewer_messages(2).await;
            rig.go_live().await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 0);
        }
    }

    mod chat_minimum {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn skips_fire_one_message_short() {
            let mut rig = rig(vec![Timer::every(10).after_messages(3).instance()]).await;
            rig.viewer_messages(2).await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn fires_at_minimum_reporting_message_count() {
            let mut rig = rig(vec![Timer::every(10).after_messages(3).instance()]).await;
            rig.viewer_messages(3).await;

            let ticks = rig.elapse(10 * MINUTE).await;

            assert_eq!(
                ticks
                    .iter()
                    .map(|tick| tick.payload["message_count"].clone())
                    .collect::<Vec<_>>(),
                vec![json!(3)]
            );
        }

        #[tokio::test(start_paused = true)]
        async fn fire_resets_chat_counter() {
            let mut rig = rig(vec![Timer::every(10).after_messages(3).instance()]).await;
            rig.viewer_messages(3).await;
            rig.elapse(10 * MINUTE).await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn skipped_fire_keeps_counting_toward_next_deadline() {
            let mut rig = rig(vec![Timer::every(10).after_messages(3).instance()]).await;
            rig.viewer_messages(2).await;
            rig.elapse(10 * MINUTE).await;
            rig.viewer_messages(1).await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 1);
        }
    }

    mod chat_counting {
        use rstest::rstest;

        use super::*;

        fn line_from(account: AuthorAccount) -> ChatPayload {
            ChatPayload {
                author_account: account,
                ..viewer_line()
            }
        }

        #[rstest]
        #[case::streamer(ChatPayload { badges: vec![UserBadge::Broadcaster], ..line_from(AuthorAccount::Streamer) })]
        #[case::connected_bot(line_from(AuthorAccount::ConnectedBot))]
        #[case::possibly_bot(line_from(AuthorAccount::PossiblyBot))]
        #[case::bot_badge(ChatPayload { badges: vec![UserBadge::Bot], ..viewer_line() })]
        #[case::known_bot_account(ChatPayload { author: "Nightbot".to_owned(), ..viewer_line() })]
        #[case::notice(ChatPayload { is_event: true, ..viewer_line() })]
        #[tokio::test(start_paused = true)]
        async fn skips_line_not_from_viewer(#[case] line: ChatPayload) {
            let mut rig = rig(vec![Timer::every(10).after_messages(1).instance()]).await;
            rig.post(EventSource::Twitch, line).await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn skips_line_without_reported_author_class() {
            let mut rig = rig(vec![Timer::every(10).after_messages(1).instance()]).await;
            let mut unclassified = serde_json::to_value(viewer_line()).unwrap();
            unclassified
                .as_object_mut()
                .unwrap()
                .remove("author_account");
            rig.publish(EventSource::Twitch, unclassified).await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn skips_replayed_viewer_line() {
            let mut rig = rig(vec![Timer::every(10).after_messages(1).instance()]).await;
            let mut replayed = Event::new(
                EventSource::Twitch,
                "chat.message",
                json!({ (ChatPayload::KEY): serde_json::to_value(viewer_line()).unwrap() }),
            );
            replayed.replay = true;
            rig.bus.publish(replayed);
            settle().await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn counts_viewer_line_mirrored_from_partner_channel() {
            let mut rig = rig(vec![Timer::every(10).after_messages(1).instance()]).await;
            rig.post(
                EventSource::Twitch,
                ChatPayload {
                    mirrored: true,
                    ..viewer_line()
                },
            )
            .await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, 1);
        }

        #[rstest]
        #[case::outside_scope(EventSource::Kick, 0)]
        #[case::inside_scope(EventSource::Twitch, 1)]
        #[tokio::test(start_paused = true)]
        async fn follows_platform_scope(#[case] source: EventSource, #[case] ticks: usize) {
            let mut rig = rig(vec![twitch_only(
                Timer::every(10).after_messages(1).instance(),
            )])
            .await;
            rig.chat(source).await;

            assert_eq!(rig.tick_count_over(10 * MINUTE).await, ticks);
        }
    }

    mod catalog_edit {
        use rstest::rstest;

        use super::*;

        #[tokio::test(start_paused = true)]
        async fn arms_timer_created_at_runtime_from_write() {
            let mut rig = rig(vec![]).await;
            rig.elapse(4 * MINUTE).await;
            rig.edit(|_, instances| instances.push(Timer::every(10).instance()))
                .await;

            let before = rig.tick_count_over(10 * MINUTE - SECOND).await;
            let due = rig.tick_count_over(SECOND).await;

            assert_eq!((before, due), (0, 1));
        }

        type CatalogEdit = fn(&mut Action, &mut Vec<TriggerInstance>);

        #[rstest]
        #[case::disabled_instance((|_, instances| instances[0].enabled = false) as CatalogEdit)]
        #[case::disabled_action((|action, _| action.enabled = false) as CatalogEdit)]
        #[case::deleted_instance((|_, instances| instances.clear()) as CatalogEdit)]
        #[tokio::test(start_paused = true)]
        async fn stops_timer(#[case] change: CatalogEdit) {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;
            rig.elapse(5 * MINUTE).await;
            rig.edit(change).await;

            assert_eq!(rig.tick_count_over(30 * MINUTE).await, 0);
        }

        #[tokio::test(start_paused = true)]
        async fn re_arms_from_interval_edit() {
            let mut rig = rig(vec![Timer::every(10).instance()]).await;
            rig.elapse(5 * MINUTE).await;
            rig.edit(|_, instances| {
                instances[0]
                    .overrides
                    .insert("interval_minutes".to_owned(), Variant::Int(20));
            })
            .await;

            let before = rig.tick_count_over(20 * MINUTE - SECOND).await;
            let due = rig.tick_count_over(SECOND).await;

            assert_eq!((before, due), (0, 1));
        }

        #[tokio::test(start_paused = true)]
        async fn rename_keeps_phase_with_counted_chat() {
            let mut rig = rig(vec![Timer::every(10).after_messages(1).instance()]).await;
            rig.viewer_messages(1).await;
            rig.elapse(5 * MINUTE).await;
            rig.edit(|_, instances| instances[0].name = "renamed".to_owned())
                .await;

            assert_eq!(rig.tick_count_over(5 * MINUTE).await, 1);
        }
    }
}
