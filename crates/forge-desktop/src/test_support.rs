mod actions_screen;
mod setup_transfer;

use forge_events::Event;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use forge_registry::ActorRole;
use forge_registry::{
    ActorBlock, ActorIdentity, ChatTriggerFamily, EventFilter, FormField, KindPlatformContract,
    LoginSlot, TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerRegistry,
    TriggerVariables,
};
use forge_storage::DataProvider;
use forge_types::{ActionId, EventId, PlatformId, TriggerConfig};

pub(crate) use actions_screen::{ActionsRepos, actions_deps, actions_screen};
pub(crate) use forge_binding_capture::test_support::stored_shortcut_overrides;
pub(crate) use forge_bus::NullEventLogRepo;
pub(crate) use forge_host::test_support::{
    LiveAliases, NeutralOverlaySamples, NoOverlayPages, ReadFault, RecordingSink,
    SETTINGS_READ_FAILED, SETTINGS_WRITE_FAILED, SettingWrite, StubActions, StubHistory,
    StubOverlays, TestBackend, alive_tasks, default_twitch_bot, every_registry_entry,
    held_queue_scheduler, idle_supervisor, live_alias, overlay_definition, overlay_named,
    paused_runtime, pump, pump_until, runtime, sandboxed_provider, spawn_speak_queue,
    spawn_speak_queue_listing, spawn_speak_queue_never_listing, spawn_speak_queue_with_registry,
    stopped_handle, stub_action_engine, stub_catalog, test_backend,
    test_backend_with_actions_and_triggers, test_backend_with_media, wait_until_worker_drains_to,
    within_hang_guard, worker_runtime, writes_to, yield_until,
};
pub(crate) use forge_integration_lifecycle::test_support::start_failure;
pub(crate) use forge_integration_presence::test_support::{
    hub_crumb_targets, lifecycle_switch, switch_lifecycle,
};
pub(crate) use forge_registry::{owned_sub_actions, owned_triggers};
pub(crate) use forge_storage::test_support::{
    MemoryScripts, link, seed_action, seed_trigger, stored_clip,
};
pub(crate) use forge_test_support::{action_running, toggled_step};
pub(crate) use forge_ui_base::test_support::{
    ClickArea, FORMAT_ISOLATES, blank_window, click_grid, click_outside_the_list, click_selector,
    error_toasts, install_presentation, nav_log, open_under_root, press_undo, quiet_bus,
    settle_focus, settle_paused_runtime_work, settle_runtime_work, settle_until,
    settle_until_tasks_drain_to,
};

pub(crate) fn shown_in_english<F>(failure: F) -> String
where
    F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
{
    forge_ui_base::test_support::shown_in_english(crate::app::i18n::install_language, failure)
}

pub(crate) async fn booted_runtime_handles() -> crate::app::runtime_handles::RuntimeHandles {
    let backend = forge_host::test_support::open_store().await;
    forge_host::test_support::seed_integrations_and_server_off(backend.settings_repo().as_ref())
        .await;
    forge_storage::write_setting(
        backend.settings_repo().as_ref(),
        &forge_ui_base::STAY_AWAKE,
        &false,
    )
    .await
    .unwrap();
    let pre_boot = crate::app::boot::run_pre_boot(&backend).await;
    let booted = forge_host::test_support::boot_host(
        Arc::clone(&backend),
        forge_host::test_support::fake_identities(),
        pre_boot.anonymous_donor.clone(),
    )
    .await;
    crate::app::boot::present_host(
        booted.host,
        backend,
        forge_diagnostics::LogTail::default(),
        pre_boot,
    )
    .await
}

pub(crate) const STORAGE_KEY: [u8; 32] = [0x11; 32];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Declares {
    Nothing,
    AnEmptyList,
    APrincipal,
}

pub(crate) struct StubTrigger {
    id: String,
    label: String,
    category: TriggerCategory,
    declares: Declares,
    fields: Vec<FormField>,
    defaults: TriggerConfig,
    chat_family: Option<ChatTriggerFamily>,
    contract: KindPlatformContract,
    filter_source: Option<forge_events::EventSource>,
    filter_prefix: Option<String>,
    role: Option<forge_registry::EventRole>,
    refused: Option<(&'static str, &'static str)>,
}

impl StubTrigger {
    pub(crate) fn new(
        id: &str,
        label: &str,
        category: TriggerCategory,
        declares: Declares,
    ) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned(),
            category,
            declares,
            fields: Vec::new(),
            defaults: TriggerConfig::new(),
            chat_family: None,
            contract: KindPlatformContract::PlatformSpecific(PlatformId::Twitch),
            filter_source: None,
            filter_prefix: None,
            role: None,
            refused: None,
        }
    }

    #[must_use]
    pub(crate) fn refusing(mut self, key: &'static str, value: &'static str) -> Self {
        self.refused = Some((key, value));
        self
    }

    pub(crate) fn listening_to(
        mut self,
        source: Option<forge_events::EventSource>,
        prefix: &str,
    ) -> Self {
        self.filter_source = source;
        self.filter_prefix = Some(prefix.to_owned());
        self
    }

    #[must_use]
    pub(crate) fn with_role(mut self, role: forge_registry::EventRole) -> Self {
        self.role = Some(role);
        self
    }

    #[must_use]
    pub(crate) fn with_fields(mut self, fields: Vec<FormField>) -> Self {
        self.fields = fields;
        self
    }

    #[must_use]
    pub(crate) fn with_defaults(mut self, defaults: TriggerConfig) -> Self {
        self.defaults = defaults;
        self
    }
}

impl TriggerCatalogEntry for StubTrigger {
    fn category(&self) -> TriggerCategory {
        self.category
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn summary(&self) -> &str {
        &self.label
    }

    fn search_text(&self) -> &str {
        &self.label
    }

    fn icon_name(&self) -> &str {
        "bell"
    }
}

impl TriggerKindDescriptor for StubTrigger {
    fn id(&self) -> &str {
        &self.id
    }

    fn platform_contract(&self) -> KindPlatformContract {
        self.contract
    }

    fn default_config(&self) -> TriggerConfig {
        self.defaults.clone()
    }

    fn config_fields(&self) -> Vec<FormField> {
        self.fields.clone()
    }

    fn check_config(&self, config: &TriggerConfig) -> Result<(), forge_registry::ConfigProblem> {
        match self.refused {
            Some((key, value))
                if config.get(key).and_then(forge_types::Variant::as_str) == Some(value) =>
            {
                Err(forge_registry::ConfigProblem::field(
                    key,
                    forge_registry::ConfigReason::Required,
                ))
            }
            _ => Ok(()),
        }
    }

    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        self.chat_family
    }

    fn event_role(&self) -> Option<forge_registry::EventRole> {
        self.role
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: self.filter_source,
            kind_prefix: self.filter_prefix.clone(),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        match self.declares {
            Declares::Nothing => None,
            Declares::AnEmptyList => Some(TriggerVariables::new()),
            Declares::APrincipal => Some(TriggerVariables::new().actor(
                ActorBlock {
                    role: ActorRole::Principal,
                    platform: PlatformId::Twitch,
                    login: LoginSlot::Declared,
                },
                |_| ActorIdentity {
                    id: "1".to_owned(),
                    display_name: "Someone".to_owned(),
                    login: Some("someone".to_owned()),
                },
            )),
        }
    }
}

pub(crate) fn platform_event_catalog() -> crate::audience::event_categories::EventCategories {
    let mut registry = TriggerRegistry::new();
    forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
    forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
    forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
    crate::audience::event_categories::EventCategories::from_registry(&registry)
}

pub(crate) fn trigger_registry(stubs: Vec<StubTrigger>) -> TriggerRegistry {
    let mut registry = TriggerRegistry::new();
    for stub in stubs {
        registry
            .register(Box::new(stub))
            .expect("every stub carries its own id");
    }
    registry
}

pub(crate) use forge_storage_sqlite::test_support::{Sandboxed, sandboxed_backend_at};

pub(crate) fn sandboxed_over(provider: Arc<dyn DataProvider>) -> Sandboxed<Arc<dyn DataProvider>> {
    Sandboxed::new(
        provider,
        tempfile::tempdir().expect("a temporary media root"),
    )
}

pub(crate) fn hold_one_dispatch(
    rt: &tokio::runtime::Runtime,
    scheduler: &forge_engine::QueueSchedulerHandle,
    queue_id: forge_types::QueueId,
) {
    scheduler
        .dispatch(forge_engine::SchedulerRequest {
            queue_id,
            action_id: ActionId::new(),
            trigger_event_id: EventId::new(),
            trigger_kind: None,
            manual_test: false,
            initial_args: forge_types::ArgStack::new(),
            admission: forge_engine::QueueAdmission::default(),
        })
        .expect("the scheduler is running");
    pump(rt);
}

pub(crate) const REWARDS: &str = "rewards";

pub(crate) struct FakeCollections {
    listing:
        Mutex<forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>>>,
    held_listings: Mutex<std::collections::VecDeque<HeldListing>>,
    released_listings: AtomicUsize,
    lists: AtomicUsize,
    signal: forge_platform_core::CollectionRevisionSignal,
}

type HeldListing = (
    tokio::sync::oneshot::Receiver<()>,
    forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>>,
);

impl FakeCollections {
    pub(crate) fn listing(
        listing: forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            listing: Mutex::new(listing),
            held_listings: Mutex::default(),
            released_listings: AtomicUsize::new(0),
            lists: AtomicUsize::new(0),
            signal: forge_platform_core::CollectionRevisionSignal::new(),
        })
    }

    pub(crate) fn relist(
        &self,
        listing: forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>>,
    ) {
        *self.listing.lock().unwrap() = listing;
    }

    pub(crate) fn hold_next_listing(
        &self,
        listing: forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>>,
    ) -> tokio::sync::oneshot::Sender<()> {
        let (release, released) = tokio::sync::oneshot::channel();
        self.held_listings
            .lock()
            .unwrap()
            .push_back((released, listing));
        release
    }

    pub(crate) fn bump(&self) {
        self.signal.bump();
    }

    pub(crate) fn list_calls(&self) -> usize {
        self.lists.load(Ordering::SeqCst)
    }

    pub(crate) fn released_listings(&self) -> usize {
        self.released_listings.load(Ordering::SeqCst)
    }

    pub(crate) fn metadata() -> forge_platform_core::CollectionMetadata {
        forge_platform_core::CollectionMetadata {
            id: forge_platform_core::CollectionId::new(REWARDS),
            label: forge_types::VerbatimText::new("Channel point rewards").into(),
            icon: forge_platform_core::SectionIcon::new("diamond"),
            capacity: None,
            fields: Vec::new(),
            toggles: Vec::new(),
        }
    }

    pub(crate) fn installed_as(
        self: &Arc<Self>,
        builtin: &str,
    ) -> forge_host::integrations::BuiltinRegistry {
        let registry = forge_host::integrations::BuiltinRegistry::default();
        registry.install(forge_host::integrations::BuiltinObject {
            collections: Some(Arc::clone(self) as Arc<dyn forge_platform_core::BuiltinCollections>),
            ..forge_integration_presence::unavailable_builtin(&forge_types::IntegrationId::new(
                builtin,
            ))
        });
        registry
    }
}

pub(crate) fn reward(
    id: &str,
    title: &str,
    access: forge_platform_core::CollectionItemAccess,
) -> forge_platform_core::CollectionItem {
    forge_platform_core::CollectionItem {
        id: forge_platform_core::CollectionItemId::new(id),
        title: title.to_owned(),
        values: std::collections::BTreeMap::new(),
        toggles: std::collections::BTreeMap::new(),
        access,
    }
}

pub(crate) fn owned_reward(id: &str, title: &str) -> forge_platform_core::CollectionItem {
    reward(
        id,
        title,
        forge_platform_core::CollectionItemAccess::Manageable,
    )
}

#[async_trait::async_trait]
impl forge_platform_core::BuiltinCollections for FakeCollections {
    fn collections(&self) -> Vec<forge_platform_core::CollectionMetadata> {
        vec![Self::metadata()]
    }

    fn revisions(&self) -> forge_platform_core::CollectionRevisions {
        self.signal.subscribe()
    }

    async fn list(
        &self,
        _: &forge_platform_core::CollectionId,
    ) -> forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>> {
        self.lists.fetch_add(1, Ordering::SeqCst);
        let held = self.held_listings.lock().unwrap().pop_front();
        if let Some((released, listing)) = held {
            released.await.unwrap();
            self.released_listings.fetch_add(1, Ordering::SeqCst);
            return listing;
        }
        self.listing.lock().unwrap().clone()
    }

    async fn create(
        &self,
        _: &forge_platform_core::CollectionId,
        _: &std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue>,
    ) -> forge_platform_core::CollectionOutcome<forge_platform_core::CollectionItem> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn update(
        &self,
        _: &forge_platform_core::CollectionId,
        _: &forge_platform_core::CollectionItemId,
        _: &std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue>,
    ) -> forge_platform_core::CollectionOutcome<forge_platform_core::CollectionItem> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn delete(
        &self,
        _: &forge_platform_core::CollectionId,
        _: &forge_platform_core::CollectionItemId,
    ) -> forge_platform_core::CollectionOutcome<()> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn set_toggle(
        &self,
        _: &forge_platform_core::CollectionId,
        _: &forge_platform_core::CollectionItemId,
        _: &str,
        _: bool,
    ) -> forge_platform_core::CollectionOutcome<forge_platform_core::CollectionItem> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }
}

pub(crate) fn trigger_of(kind_id: &str) -> forge_types::TriggerInstance {
    forge_types::TriggerInstance::new_user_defined(kind_id, kind_id, TriggerConfig::new())
}

pub(crate) fn click_until(
    vcx: &mut gpui::VisualTestContext,
    area: &ClickArea,
    mut done: impl FnMut(&mut gpui::VisualTestContext) -> bool,
) -> bool {
    let mut y = area.y.start + area.step_y / 2.0;
    while y < area.y.end {
        let mut x = area.x.start + area.step_x / 2.0;
        while x < area.x.end {
            vcx.simulate_click(
                gpui::point(gpui::px(x), gpui::px(y)),
                gpui::Modifiers::none(),
            );
            settle_focus(vcx);
            if done(vcx) {
                return true;
            }
            x += area.step_x;
        }
        y += area.step_y;
    }
    false
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AliasShape {
    pub(crate) id: String,
    pub(crate) viewer_id: String,
    pub(crate) viewer_name: String,
    pub(crate) engine_id: String,
    pub(crate) voice_id: String,
    pub(crate) pitch_semitones: Option<f32>,
    pub(crate) rate_multiplier: Option<f32>,
    pub(crate) state: forge_speech_types::AliasState,
}

pub(crate) fn alias_shape(alias: &forge_speech_types::VoiceAlias) -> AliasShape {
    AliasShape {
        id: alias.id.as_str().to_owned(),
        viewer_id: alias.alias_key.clone(),
        viewer_name: alias.viewer_name.clone(),
        engine_id: alias.engine_id.0.clone(),
        voice_id: alias.voice_id.0.clone(),
        pitch_semitones: alias.pitch_semitones,
        rate_multiplier: alias.rate_multiplier,
        state: alias.state.clone(),
    }
}

#[gpui::test]
fn a_quiet_runtime_proves_slow_blocking_work_and_its_awaiting_task_finished(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let finished = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&finished);
    rt.spawn(async move {
        tokio::task::spawn_blocking(|| std::thread::sleep(std::time::Duration::from_millis(20)))
            .await
            .expect("first job");
        tokio::task::spawn_blocking(move || recorded.store(1, Ordering::SeqCst))
            .await
            .expect("second job");
    });

    settle_runtime_work(cx, &rt);

    assert_eq!(finished.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn a_quiet_runtime_lets_a_chain_longer_than_any_pump_run_to_its_end(cx: &mut gpui::TestAppContext) {
    const NESTED_SPAWNS: usize = 300;

    fn descend(depth: usize, bottom: Arc<AtomicUsize>) {
        tokio::spawn(async move {
            tokio::task::yield_now().await;
            if depth == 0 {
                bottom.store(1, Ordering::SeqCst);
            } else {
                descend(depth - 1, bottom);
            }
        });
    }

    let rt = runtime();
    let reached_the_bottom = Arc::new(AtomicUsize::new(0));
    {
        let _entered = rt.enter();
        descend(NESTED_SPAWNS, Arc::clone(&reached_the_bottom));
    }

    settle_runtime_work(cx, &rt);

    assert_eq!(reached_the_bottom.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn a_task_parked_on_a_gate_does_not_keep_the_runtime_from_going_quiet(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let (gate, gated) = tokio::sync::oneshot::channel::<()>();
    let waiting = rt.spawn(gated);

    settle_runtime_work(cx, &rt);

    assert!(!waiting.is_finished());
    drop(gate);
}

const BLOCKING_HOPS: usize = 5;
const SLOW_BLOCKING_JOB: std::time::Duration = std::time::Duration::from_millis(20);

#[gpui::test]
fn a_quiet_paused_runtime_proves_a_detached_slow_blocking_job_finished(
    cx: &mut gpui::TestAppContext,
) {
    let rt = paused_runtime();
    let finished = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&finished);
    drop(rt.spawn_blocking(move || {
        std::thread::sleep(SLOW_BLOCKING_JOB);
        recorded.store(1, Ordering::SeqCst);
    }));

    settle_paused_runtime_work(cx, &rt);

    assert_eq!(finished.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn a_quiet_runtime_proves_every_blocking_hop_of_a_task_that_stays_alive_finished(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let hops = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&hops);
    let (gate, gated) = tokio::sync::oneshot::channel::<()>();
    rt.spawn(async move {
        for _ in 0..BLOCKING_HOPS {
            let hop = Arc::clone(&counted);
            tokio::task::spawn_blocking(move || {
                std::thread::sleep(SLOW_BLOCKING_JOB);
                hop.fetch_add(1, Ordering::SeqCst);
            })
            .await
            .expect("hop");
        }
        drop(gated.await);
    });

    settle_runtime_work(cx, &rt);

    assert_eq!(hops.load(Ordering::SeqCst), BLOCKING_HOPS);
    drop(gate);
}

#[gpui::test]
fn a_quiet_runtime_lets_an_exchange_between_the_ui_and_a_live_task_run_to_its_end(
    cx: &mut gpui::TestAppContext,
) {
    const EXCHANGES: usize = 5;

    let rt = runtime();
    let (ask, mut asked) = tokio::sync::mpsc::unbounded_channel::<()>();
    let (answer, mut answered) = tokio::sync::mpsc::unbounded_channel::<()>();
    rt.spawn(async move {
        while asked.recv().await.is_some() {
            if answer.send(()).is_err() {
                break;
            }
        }
    });
    let exchanged = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&exchanged);
    cx.update(|cx| {
        cx.spawn(async move |_| {
            for _ in 0..EXCHANGES {
                if ask.send(()).is_err() || answered.recv().await.is_none() {
                    return;
                }
                counted.fetch_add(1, Ordering::SeqCst);
            }
            std::future::pending::<()>().await;
        })
        .detach();
    });

    settle_runtime_work(cx, &rt);

    assert_eq!(exchanged.load(Ordering::SeqCst), EXCHANGES);
}

#[gpui::test]
fn a_blocking_job_waiting_on_a_runtime_task_settles_instead_of_deadlocking(
    cx: &mut gpui::TestAppContext,
) {
    let rt = runtime();
    let finished = Arc::new(AtomicUsize::new(0));
    let recorded = Arc::clone(&finished);
    let (reply, replied) = tokio::sync::oneshot::channel();
    rt.spawn(async move { reply.send(()) });
    let handle = rt.handle().clone();
    drop(rt.spawn_blocking(move || {
        handle.block_on(replied).expect("reply");
        recorded.store(1, Ordering::SeqCst);
    }));

    settle_runtime_work(cx, &rt);

    assert_eq!(finished.load(Ordering::SeqCst), 1);
}
