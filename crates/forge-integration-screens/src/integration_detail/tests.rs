use super::*;
use crate::integration_quick_actions::reachable_quick_actions;
use forge_bus::EventBus;
use forge_host::IntegrationSignOut;
use forge_host::test_support::PlatformCredentialManagers;
use forge_host::test_support::{SignOutRoute, SignOutRoutes, SlotRebuild};
use forge_host::{ObsInstallSeed, PreConnectionPorts, VTubeInstallSeed};
use forge_platform_core::CollectionId;
use forge_platform_core::QuickAction;
use forge_platform_core::test_support::{DeviceCodeEnding, ScriptedDeviceCodeSignIn};
use forge_platform_core::{
    BuiltinCollections, BuiltinContent, BuiltinControl, BuiltinHealth, BuiltinStatus,
    CapabilityFlags, DetailSection, HeaderAction, HealthMetric, QuickActions, SectionIcon,
};
use forge_registry::TriggerRegistry;
use forge_storage::CredentialsRepo;
use forge_types::VerbatimText;
use std::sync::Arc;

struct NoSlots;

#[async_trait::async_trait]
impl SlotRebuild for NoSlots {
    async fn rebuild(&self, _: &forge_types::IntegrationId) {}
}

fn sign_out_over(
    credentials: Arc<dyn CredentialsRepo>,
    managers: PlatformCredentialManagers,
    slots: Arc<dyn SlotRebuild>,
) -> IntegrationSignOut {
    let mut routes = SignOutRoutes::default();
    for platform in [PlatformId::Twitch, PlatformId::YouTube, PlatformId::Kick] {
        routes.register(
            forge_types::IntegrationId::new(platform.as_str()),
            SignOutRoute::platform(platform, managers.clone(), Arc::clone(&credentials)),
        );
    }
    routes.register(
        forge_types::IntegrationId::new("obs"),
        SignOutRoute::obs(
            Arc::clone(&credentials),
            ObsInstallSeed::new(Default::default()),
        ),
    );
    routes.register(
        forge_types::IntegrationId::new("vtube"),
        SignOutRoute::vtube(credentials, VTubeInstallSeed::new(Default::default())),
    );
    routes.over(slots)
}

fn twitch_ports(
    roles: Option<Arc<dyn forge_platform_core::IntegrationAccountRoles>>,
) -> PreConnectionPorts {
    let twitch = forge_types::IntegrationId::new(PlatformId::Twitch.as_str());
    let stand_ins = forge_host::test_support::PreConnectionStandIns::default().device_code_sign_in(
        twitch.clone(),
        ScriptedDeviceCodeSignIn::ending(DeviceCodeEnding::AwaitingCancel).shared(),
    );
    match roles {
        Some(roles) => stand_ins.account_roles(twitch, roles),
        None => stand_ins,
    }
    .ports()
}

fn bot_role_port() -> Arc<dyn forge_platform_core::IntegrationAccountRoles> {
    forge_platform_core::test_support::ScriptedAccountRoles::declaring([
        forge_platform_core::test_support::scripted_role(
            "bot",
            Some(forge_events::SenderRole::Bot),
        ),
    ])
    .shared()
}

struct DeclaredActions(Vec<QuickAction>);

impl QuickActions for DeclaredActions {
    fn actions(&self) -> Vec<QuickAction> {
        self.0.clone()
    }
}

struct DeclaredCollections(Vec<&'static str>);

#[async_trait::async_trait]
impl BuiltinCollections for DeclaredCollections {
    fn collections(&self) -> Vec<forge_platform_core::CollectionMetadata> {
        self.0
            .iter()
            .map(|id| forge_platform_core::CollectionMetadata {
                id: CollectionId::new(*id),
                label: VerbatimText::new(*id).into(),
                icon: SectionIcon::new("diamond"),
                capacity: None,
                fields: Vec::new(),
                toggles: Vec::new(),
                operations: Vec::new(),
                texts: None,
                item_choices: None,
            })
            .collect()
    }

    fn revisions(&self) -> forge_platform_core::CollectionRevisions {
        forge_platform_core::CollectionRevisionSignal::new().subscribe()
    }

    async fn list(
        &self,
        _: &CollectionId,
    ) -> forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn create(
        &self,
        _: &CollectionId,
        _: &std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue>,
    ) -> forge_platform_core::CollectionOutcome<forge_platform_core::CollectionItem> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn update(
        &self,
        _: &CollectionId,
        _: &forge_platform_core::CollectionItemId,
        _: &std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue>,
    ) -> forge_platform_core::CollectionOutcome<forge_platform_core::CollectionItem> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn delete(
        &self,
        _: &CollectionId,
        _: &forge_platform_core::CollectionItemId,
    ) -> forge_platform_core::CollectionOutcome<()> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }

    async fn set_toggle(
        &self,
        _: &CollectionId,
        _: &forge_platform_core::CollectionItemId,
        _: &str,
        _: bool,
    ) -> forge_platform_core::CollectionOutcome<forge_platform_core::CollectionItem> {
        Err(forge_platform_core::CollectionFailure::Transport)
    }
}

fn action(label: &str, collection: Option<&str>) -> QuickAction {
    QuickAction {
        label: VerbatimText::new(label).into(),
        icon: SectionIcon::new("play"),
        enabled: true,
        locked_reason: None,
        liveness: forge_platform_core::QuickActionLiveness::Unknown,
        group: None,
        destructive: false,
        accent: forge_platform_core::QuickActionAccent::Brand,
        subaction_template: forge_types::SubActionStep {
            kind_id: String::new(),
            config: std::collections::BTreeMap::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        },
        fields: Vec::new(),
        collection: collection.map(CollectionId::new),
    }
}

fn reachable_labels(collections: Option<&DeclaredCollections>) -> Vec<String> {
    let quick = DeclaredActions(vec![
        action("Fulfill redemption", None),
        action("Manage rewards", Some("rewards")),
        action("Manage scenes", Some("scenes")),
    ]);
    reachable_quick_actions(&quick, collections.map(|c| c as &dyn BuiltinCollections))
        .into_iter()
        .map(|action| action.label.code_or_text())
        .collect()
}

mod reachable_actions {
    use super::*;

    #[test]
    fn keep_collection_action_when_collection_is_declared() {
        let declared = DeclaredCollections(vec!["rewards"]);

        assert_eq!(
            reachable_labels(Some(&declared)),
            vec!["Fulfill redemption".to_owned(), "Manage rewards".to_owned()]
        );
    }

    #[test]
    fn keep_only_step_actions_without_collections() {
        assert_eq!(
            reachable_labels(None),
            vec!["Fulfill redemption".to_owned()]
        );
    }
}

mod client_presence;
mod device_sign_in;
mod offline_actions;
mod shown_texts;

mod quick_action_bridge {
    use std::sync::Mutex;

    use forge_components::{Density, ThemeId};
    use forge_platform_core::{
        CollectionRevisionSignal, CollectionRevisions, CredentialState, HealthStream,
    };

    use forge_types::{IntegrationId, MessageCode, RecoverMutex, VerbatimText};
    use gpui::TestAppContext;

    use super::action;
    use super::*;
    use crate::account_roles::PrimarySignInRequested;
    use crate::test_support::{
        NullEventLogRepo, ScriptedSetup, StubHistory, runtime, test_backend,
    };
    use forge_components::Presentation;
    use forge_platform_core::HealthDelta;
    use forge_platform_core::HealthMetricId;
    use forge_platform_core::HealthText;
    use forge_platform_core::HealthValue;
    use std::time::Duration;

    pub(super) struct ShiftingActions {
        id: IntegrationId,
        label: Mutex<&'static str>,
        signal: CollectionRevisionSignal,
        refreshes: std::sync::atomic::AtomicUsize,
        version: Mutex<Option<String>>,
        status_signal: CollectionRevisionSignal,
        banner: Mutex<&'static str>,
        content_signal: CollectionRevisionSignal,
        token_expiry: Mutex<Option<std::time::SystemTime>>,
        credential: Mutex<CredentialState>,
        connection: Mutex<ConnectionState>,
        header_actions: Mutex<Vec<HeaderAction>>,
        hero: Mutex<Option<String>>,
    }

    impl ShiftingActions {
        fn labelled(label: &'static str) -> Arc<Self> {
            Self::for_integration("discord", label)
        }

        pub(super) fn for_integration(id: &str, label: &'static str) -> Arc<Self> {
            Arc::new(Self {
                id: IntegrationId::new(id),
                label: Mutex::new(label),
                signal: CollectionRevisionSignal::new(),
                refreshes: std::sync::atomic::AtomicUsize::new(0),
                version: Mutex::new(None),
                status_signal: CollectionRevisionSignal::new(),
                banner: Mutex::new(""),
                content_signal: CollectionRevisionSignal::new(),
                token_expiry: Mutex::new(None),
                credential: Mutex::new(CredentialState::Valid),
                connection: Mutex::new(ConnectionState::Connected),
                header_actions: Mutex::new(Vec::new()),
                hero: Mutex::new(None),
            })
        }

        pub(super) fn name_hero(&self, hero: &str) {
            *self.hero.lock_recover() = Some(hero.to_owned());
        }

        fn set_version(&self, version: &str) {
            *self.version.lock_recover() = Some(version.to_owned());
            self.status_signal.bump();
        }

        fn set_banner(&self, banner: &'static str) {
            *self.banner.lock_recover() = banner;
            self.content_signal.bump();
        }

        pub(super) fn report_credential(&self, state: CredentialState) {
            *self.credential.lock_recover() = state;
            self.status_signal.bump();
        }

        pub(super) fn report_connection(&self, state: ConnectionState) {
            *self.connection.lock_recover() = state;
            self.status_signal.bump();
        }

        pub(super) fn offer_header_action(&self, action: HeaderAction) {
            self.header_actions.lock_recover().push(action);
            self.status_signal.bump();
        }

        fn set_token_expiry(&self, expiry: Option<std::time::SystemTime>) {
            *self.token_expiry.lock_recover() = expiry;
            self.status_signal.bump();
        }

        fn relabel(&self, label: &'static str) {
            *self.label.lock_recover() = label;
            self.signal.bump();
        }

        pub(super) fn object(self: &Arc<Self>) -> BuiltinObject {
            BuiltinObject {
                status: self.clone(),
                health: self.clone(),
                content: self.clone(),
                quick: self.clone(),
                control: None,
                collections: None,
                option_source: None,
                current_values: None,
                follow: None,
                ban_list: None,
            }
        }
    }

    pub(super) struct LiveControl;

    #[async_trait::async_trait]
    impl BuiltinControl for LiveControl {
        async fn reconnect(&self) -> forge_platform_core::ControlOutcome {
            Ok(())
        }
        async fn disconnect(&self) -> forge_platform_core::ControlOutcome {
            Ok(())
        }
        async fn refresh_token(&self) -> forge_platform_core::ControlOutcome {
            Ok(())
        }
    }

    impl BuiltinStatus for ShiftingActions {
        fn id(&self) -> &IntegrationId {
            &self.id
        }
        fn credential_state(&self) -> CredentialState {
            *self.credential.lock_recover()
        }
        fn display_name(&self) -> &str {
            "Discord"
        }
        fn version(&self) -> Option<String> {
            self.version.lock_recover().clone()
        }
        fn connection(&self) -> ConnectionState {
            *self.connection.lock_recover()
        }
        fn uptime(&self) -> Option<Duration> {
            None
        }
        fn endpoint(&self) -> Option<forge_types::UserText> {
            None
        }
        fn capability_flags(&self) -> CapabilityFlags {
            CapabilityFlags {
                limited: false,
                label: None,
            }
        }
        fn header_actions(&self) -> Vec<HeaderAction> {
            self.header_actions.lock_recover().clone()
        }

        fn hero_name(&self) -> Option<String> {
            self.hero.lock_recover().clone()
        }

        fn token_expiry(&self) -> Option<std::time::SystemTime> {
            *self.token_expiry.lock_recover()
        }

        fn status_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
            Some(self.status_signal.subscribe())
        }
    }

    const STUB_METRIC_IDS: [HealthMetricId; 4] = [
        HealthMetricId::new(MessageCode::from_static("stub", "metric0")),
        HealthMetricId::new(MessageCode::from_static("stub", "metric1")),
        HealthMetricId::new(MessageCode::from_static("stub", "metric2")),
        HealthMetricId::new(MessageCode::from_static("stub", "metric3")),
    ];

    impl BuiltinHealth for ShiftingActions {
        fn metrics(&self) -> [HealthMetric; 4] {
            std::array::from_fn(|i| HealthMetric {
                id: STUB_METRIC_IDS[i].clone(),
                value: HealthValue::Text {
                    primary: VerbatimText::new("").into(),
                    secondary: None,
                },
            })
        }
        fn stream(&self) -> HealthStream {
            Box::pin(futures_util::stream::pending())
        }
    }

    impl BuiltinContent for ShiftingActions {
        fn sections(&self) -> Vec<DetailSection> {
            vec![DetailSection::WarningBanner {
                level: forge_platform_core::BannerLevel::Info,
                title: VerbatimText::new(*self.banner.lock_recover()).into(),
                body: VerbatimText::new("").into(),
            }]
        }

        fn request_refresh(&self) {
            self.refreshes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }

        fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
            Some(self.content_signal.subscribe())
        }
    }

    impl QuickActions for ShiftingActions {
        fn actions(&self) -> Vec<QuickAction> {
            vec![action(*self.label.lock_recover(), None)]
        }

        fn revisions(&self) -> Option<CollectionRevisions> {
            Some(self.signal.subscribe())
        }
    }

    fn open_detail(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        object: BuiltinObject,
    ) -> Entity<IntegrationDetail> {
        let (backend, _writes) = test_backend();
        open_detail_with(cx, rt, object, backend.credentials_repo())
    }

    pub(super) fn open_detail_with(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        object: BuiltinObject,
        credentials: Arc<dyn CredentialsRepo>,
    ) -> Entity<IntegrationDetail> {
        let sign_out = sign_out_over(
            Arc::clone(&credentials),
            PlatformCredentialManagers::default(),
            Arc::new(NoSlots),
        );
        open_detail_over(cx, rt, object, sign_out)
    }

    pub(super) fn open_detail_over(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        object: BuiltinObject,
        sign_out: IntegrationSignOut,
    ) -> Entity<IntegrationDetail> {
        open_detail_signing_in_with(cx, rt, object, sign_out, PreConnectionPorts::default())
    }

    pub(super) fn setup_ports(id: &str, setup: Arc<ScriptedSetup>) -> PreConnectionPorts {
        forge_host::test_support::PreConnectionStandIns::default()
            .setup(IntegrationId::new(id), setup)
            .ports()
    }

    pub(super) fn open_detail_signing_in_with(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        object: BuiltinObject,
        sign_out: IntegrationSignOut,
        pre_connection: PreConnectionPorts,
    ) -> Entity<IntegrationDetail> {
        open_detail_in_slot(cx, rt, object, sign_out, pre_connection, None)
    }

    pub(super) fn open_detail_in_slot(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        object: BuiltinObject,
        sign_out: IntegrationSignOut,
        pre_connection: PreConnectionPorts,
        slot: Option<forge_integration_lifecycle::IntegrationSlot<BuiltinObject>>,
    ) -> Entity<IntegrationDetail> {
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        });
        let services = detail_services(rt, sign_out, pre_connection, slot);
        let view = cx.new(|cx| IntegrationDetail::new(object, services, cx));
        cx.run_until_parked();
        view
    }

    pub(super) fn detail_services(
        rt: &tokio::runtime::Runtime,
        sign_out: IntegrationSignOut,
        pre_connection: PreConnectionPorts,
        slot: Option<forge_integration_lifecycle::IntegrationSlot<BuiltinObject>>,
    ) -> DetailServices {
        let bus = EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        );
        DetailServices {
            rt_handle: rt.handle().clone(),
            action_engine: crate::test_support::stub_action_engine(Arc::clone(&bus)),
            history: Arc::new(StubHistory),
            trigger_registry: Arc::new(TriggerRegistry::new()),
            sub_actions: Arc::new(forge_registry::SubActionRegistry::new()),
            actions: Arc::new(crate::test_support::StubActions),
            slot,
            pre_connection,
            sign_out,
        }
    }

    fn shown_labels(cx: &mut TestAppContext, view: &Entity<IntegrationDetail>) -> Vec<String> {
        let panel = view.read_with(cx, |detail, _| detail.quick.clone());
        panel.read_with(cx, |panel, _| {
            panel
                .actions
                .iter()
                .map(|action| action.label.code_or_text())
                .collect()
        })
    }

    fn shown_banner(cx: &mut TestAppContext, view: &Entity<IntegrationDetail>) -> Option<String> {
        view.read_with(cx, |detail, _| match detail.shown.sections.as_slice() {
            [DetailSection::WarningBanner { title, .. }] => Some(title.code_or_text()),
            _ => None,
        })
    }

    fn shown_metric_values(
        cx: &mut TestAppContext,
        view: &Entity<IntegrationDetail>,
    ) -> Vec<HealthValue> {
        view.read_with(cx, |detail, _| {
            detail
                .shown
                .health_metrics
                .iter()
                .map(|metric| metric.value.clone())
                .collect()
        })
    }

    fn live_value() -> HealthValue {
        HealthValue::Text {
            primary: VerbatimText::new("42").into(),
            secondary: None,
        }
    }

    struct LiveOptionSource(CollectionRevisionSignal);

    #[async_trait::async_trait]
    impl forge_platform_core::BuiltinOptionSource for LiveOptionSource {
        fn option_lists(&self) -> Vec<forge_platform_core::OptionListMetadata> {
            vec![forge_platform_core::OptionListMetadata::new(
                forge_platform_core::OptionListId::new("twitch.live"),
            )]
        }

        fn revisions(&self) -> CollectionRevisions {
            self.0.subscribe()
        }

        async fn resolve(
            &self,
            _: &forge_platform_core::OptionListId,
            _: &std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue>,
        ) -> forge_platform_core::CollectionOutcome<Vec<forge_platform_core::OptionEntry>> {
            Ok(Vec::new())
        }
    }

    fn adopted_option_lists(
        cx: &mut TestAppContext,
        view: &Entity<IntegrationDetail>,
    ) -> Option<Vec<forge_platform_core::OptionListMetadata>> {
        view.read_with(cx, |detail, _| {
            detail
                .ports
                .option_source
                .as_ref()
                .map(|source| source.option_lists())
        })
    }

    struct NoCurrentValues;

    #[async_trait::async_trait]
    impl forge_platform_core::BuiltinCurrentValues for NoCurrentValues {
        async fn read_current(
            &self,
            _: &[String],
        ) -> std::collections::BTreeMap<String, forge_platform_core::QuickActionFieldValue>
        {
            std::collections::BTreeMap::new()
        }
    }

    fn quick_actions_read_current_values(
        cx: &mut TestAppContext,
        view: &Entity<IntegrationDetail>,
    ) -> bool {
        view.read_with(cx, |detail, _| {
            detail.ports.quick_action_source().current_values.is_some()
        })
    }

    fn viewer_metric(count: u64) -> HealthDelta {
        HealthDelta {
            metric: HealthMetricId::VIEWERS,
            new_value: HealthValue::Text {
                primary: HealthText::Count(count),
                secondary: None,
            },
        }
    }

    fn open_viewer_page(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
    ) -> Entity<IntegrationDetail> {
        let view = open_detail(cx, rt, ShiftingActions::labelled("idle").object());
        view.update(cx, |detail, _| {
            detail.shown.health_metrics[1].id = HealthMetricId::VIEWERS;
        });
        view
    }

    fn feed(
        cx: &mut TestAppContext,
        view: &Entity<IntegrationDetail>,
        deltas: impl IntoIterator<Item = HealthDelta>,
    ) -> Option<i64> {
        view.update(cx, |detail, cx| {
            for delta in deltas {
                detail.apply_health_delta(delta, cx);
            }
            detail.viewer_delta()
        })
    }

    mod revisions {
        use super::*;

        #[gpui::test]
        fn quick_action_revision_reloads_quick_actions(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let builtin = ShiftingActions::labelled("Start Shield mode");
            let view = open_detail(cx, &rt, builtin.object());

            builtin.relabel("End Shield mode");
            cx.run_until_parked();

            assert_eq!(shown_labels(cx, &view), vec!["End Shield mode".to_owned()]);
        }

        fn after_content_revision(cx: &mut TestAppContext) -> Entity<IntegrationDetail> {
            let rt = runtime();
            let _enter = rt.enter();
            let builtin = ShiftingActions::labelled("before");
            let view = open_detail(cx, &rt, builtin.object());

            *builtin.label.lock_recover() = "not re-read";
            builtin.set_banner("new rows");
            cx.run_until_parked();
            view
        }

        #[gpui::test]
        fn content_revision_rereads_sections(cx: &mut TestAppContext) {
            let view = after_content_revision(cx);

            assert_eq!(shown_banner(cx, &view).as_deref(), Some("new rows"));
        }

        #[gpui::test]
        fn content_revision_leaves_quick_actions_alone(cx: &mut TestAppContext) {
            let view = after_content_revision(cx);

            assert_eq!(shown_labels(cx, &view), vec!["before".to_owned()]);
        }

        #[gpui::test]
        fn status_revision_reloads_status(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let builtin = ShiftingActions::labelled("x");
            let view = open_detail(cx, &rt, builtin.object());

            builtin.set_version("31.0");
            cx.run_until_parked();

            let version = view.read_with(cx, |detail, _| detail.shown.version.clone());
            assert_eq!(version.as_deref(), Some("31.0"));
        }

        #[gpui::test]
        fn reconnected_integration_reloads_on_own_quick_action_revisions(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let first = ShiftingActions::labelled("first session");
            let view = open_detail(cx, &rt, first.object());
            let second = ShiftingActions::labelled("second session");
            view.update(cx, |detail, cx| detail.adopt_builtin(second.object(), cx));

            second.relabel("second session, shield on");
            cx.run_until_parked();

            assert_eq!(
                shown_labels(cx, &view),
                vec!["second session, shield on".to_owned()]
            );
        }
    }

    mod adoption {
        use super::*;

        struct Adopted {
            view: Entity<IntegrationDetail>,
            first: Arc<ShiftingActions>,
            second: Arc<ShiftingActions>,
            rt: tokio::runtime::Runtime,
        }

        fn adopted_second_object(cx: &mut TestAppContext) -> Adopted {
            let rt = runtime();
            let _enter = rt.enter();
            let first = ShiftingActions::labelled("x");
            let view = open_detail(cx, &rt, first.object());
            let second = ShiftingActions::labelled("x");
            view.update(cx, |detail, cx| detail.adopt_builtin(second.object(), cx));
            drop(_enter);
            Adopted {
                view,
                first,
                second,
                rt,
            }
        }

        #[gpui::test]
        fn retired_object_changes_are_ignored(cx: &mut TestAppContext) {
            let adopted = adopted_second_object(cx);
            let _enter = adopted.rt.enter();

            adopted.first.set_banner("retired object");
            adopted.first.set_version("retired");
            cx.run_until_parked();

            assert_eq!(shown_banner(cx, &adopted.view).as_deref(), Some(""));
        }

        #[gpui::test]
        fn adopted_object_changes_reach_page(cx: &mut TestAppContext) {
            let adopted = adopted_second_object(cx);
            let _enter = adopted.rt.enter();

            adopted.second.set_banner("adopted rows");
            adopted.second.set_version("adopted");
            cx.run_until_parked();

            let version = adopted
                .view
                .read_with(cx, |detail, _| detail.shown.version.clone());
            assert_eq!(
                (shown_banner(cx, &adopted.view), version),
                (Some("adopted rows".to_owned()), Some("adopted".to_owned()))
            );
        }

        #[gpui::test]
        fn section_refresh_asks_adopted_integration_to_fetch(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let opened = ShiftingActions::labelled("opened");
            let view = open_detail(cx, &rt, opened.object());
            let adopted = ShiftingActions::labelled("adopted");
            view.update(cx, |detail, cx| detail.adopt_builtin(adopted.object(), cx));

            view.update(cx, |detail, cx| detail.resync_content(cx));

            let refreshes = |builtin: &ShiftingActions| {
                builtin.refreshes.load(std::sync::atomic::Ordering::SeqCst)
            };
            assert_eq!((refreshes(&opened), refreshes(&adopted)), (0, 1));
        }

        #[gpui::test]
        fn pickers_follow_adopted_object(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let signed_out = ShiftingActions::labelled("signed out").object();
            let view = open_detail(cx, &rt, signed_out.clone());
            let mut signed_in = ShiftingActions::labelled("signed in").object();
            signed_in.option_source =
                Some(Arc::new(LiveOptionSource(CollectionRevisionSignal::new())));
            let declared = signed_in
                .option_source
                .as_ref()
                .map(|source| source.option_lists());

            view.update(cx, |detail, cx| detail.adopt_builtin(signed_in, cx));
            let after_sign_in = adopted_option_lists(cx, &view);
            view.update(cx, |detail, cx| detail.adopt_builtin(signed_out, cx));

            assert_eq!(
                (after_sign_in, adopted_option_lists(cx, &view)),
                (declared, None)
            );
        }

        #[gpui::test]
        fn current_values_follow_adopted_object(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let signed_out = ShiftingActions::labelled("signed out").object();
            let view = open_detail(cx, &rt, signed_out.clone());
            let mut signed_in = ShiftingActions::labelled("signed in").object();
            signed_in.current_values = Some(Arc::new(NoCurrentValues));

            view.update(cx, |detail, cx| detail.adopt_builtin(signed_in, cx));
            let after_sign_in = quick_actions_read_current_values(cx, &view);
            view.update(cx, |detail, cx| detail.adopt_builtin(signed_out, cx));

            assert_eq!(
                (after_sign_in, quick_actions_read_current_values(cx, &view)),
                (true, false)
            );
        }
    }

    mod token_countdown {
        use super::*;

        fn countdown_armed(cx: &mut TestAppContext, expiry: Option<std::time::SystemTime>) -> bool {
            let rt = runtime();
            let _enter = rt.enter();
            let builtin = ShiftingActions::labelled("x");
            let view = open_detail(cx, &rt, builtin.object());
            if expiry.is_some() {
                builtin.set_token_expiry(Some(
                    std::time::SystemTime::now() + Duration::from_secs(3600),
                ));
                cx.run_until_parked();
                builtin.set_token_expiry(expiry);
                cx.run_until_parked();
            }
            view.read_with(cx, |detail, _| {
                detail.background._token_countdown_repaint.is_some()
            })
        }

        #[gpui::test]
        fn stays_idle_without_expiry(cx: &mut TestAppContext) {
            assert!(!countdown_armed(cx, None));
        }

        #[gpui::test]
        fn runs_while_live_expiry_is_shown(cx: &mut TestAppContext) {
            let live = std::time::SystemTime::now() + Duration::from_secs(7200);

            assert!(countdown_armed(cx, Some(live)));
        }

        #[gpui::test]
        fn stops_once_shown_expiry_passed(cx: &mut TestAppContext) {
            assert!(!countdown_armed(
                cx,
                Some(std::time::SystemTime::UNIX_EPOCH)
            ));
        }
    }

    mod health_metrics {
        use super::*;

        #[gpui::test]
        fn delta_replaces_only_named_metric(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_detail(cx, &rt, ShiftingActions::labelled("idle").object());
            let mut expected = shown_metric_values(cx, &view);
            expected[2] = live_value();

            view.update(cx, |detail, cx| {
                detail.apply_health_delta(
                    HealthDelta {
                        metric: STUB_METRIC_IDS[2].clone(),
                        new_value: live_value(),
                    },
                    cx,
                );
            });

            assert_eq!(shown_metric_values(cx, &view), expected);
        }

        #[gpui::test]
        fn undeclared_metric_delta_changes_nothing(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_detail(cx, &rt, ShiftingActions::labelled("idle").object());
            let before = shown_metric_values(cx, &view);

            view.update(cx, |detail, cx| {
                detail.apply_health_delta(
                    HealthDelta {
                        metric: HealthMetricId::new(MessageCode::from_static(
                            "stub",
                            "not_declared",
                        )),
                        new_value: live_value(),
                    },
                    cx,
                );
            });

            assert_eq!(shown_metric_values(cx, &view), before);
        }

        #[gpui::test]
        fn viewer_trend_lands_on_viewers_metric(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_detail(cx, &rt, ShiftingActions::labelled("idle").object());

            let augmented = view.update(cx, |detail, _| {
                detail.shown.health_metrics[1].id = HealthMetricId::VIEWERS;
                detail.augmented_health()
            });

            let trends: Vec<bool> = augmented
                .iter()
                .map(|metric| {
                    matches!(
                        &metric.value,
                        HealthValue::Text {
                            secondary: Some(_),
                            ..
                        }
                    )
                })
                .collect();
            assert_eq!(trends, [false, true, false, false]);
        }
    }

    mod viewer_delta {
        use super::*;

        #[gpui::test]
        fn comes_from_page_own_metric(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let twitch = open_viewer_page(cx, &rt);
            let kick = open_viewer_page(cx, &rt);

            let twitch_delta = feed(cx, &twitch, [viewer_metric(100), viewer_metric(130)]);
            let kick_delta = feed(cx, &kick, [viewer_metric(40), viewer_metric(35)]);

            assert_eq!((twitch_delta, kick_delta), (Some(30), Some(-5)));
        }

        fn other_metric(cx: &mut TestAppContext, view: &Entity<IntegrationDetail>) -> HealthDelta {
            HealthDelta {
                metric: view.read_with(cx, |detail, _| detail.shown.health_metrics[0].id.clone()),
                new_value: HealthValue::Text {
                    primary: HealthText::Count(9_999),
                    secondary: None,
                },
            }
        }

        #[gpui::test]
        fn ignores_offline_zero_before_first_reading(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_viewer_page(cx, &rt);
            let other = other_metric(cx, &view);

            assert_eq!(feed(cx, &view, [viewer_metric(0), other]), None);
        }

        #[gpui::test]
        fn skips_offline_zero_and_other_metrics_across_stream_end(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_viewer_page(cx, &rt);
            let other = other_metric(cx, &view);

            let delta = feed(
                cx,
                &view,
                [
                    viewer_metric(50),
                    other,
                    viewer_metric(0),
                    viewer_metric(60),
                ],
            );

            assert_eq!(delta, Some(10));
        }

        #[gpui::test]
        fn live_page_measures_from_opened_count(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_viewer_page(cx, &rt);
            view.update(cx, |detail, _| {
                detail.shown.health_metrics[1].value = viewer_metric(70).new_value;
                detail.sample_viewers();
            });

            assert_eq!(feed(cx, &view, [viewer_metric(75)]), Some(5));
        }
    }

    mod account_roles {
        use super::*;

        #[gpui::test]
        fn primary_sign_in_request_restarts_twitch_connect_flow(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let mut object = ShiftingActions::for_integration("twitch", "x").object();
            object.control = Some(Arc::new(LiveControl));
            let (backend, _writes) = test_backend();
            let view = open_detail_signing_in_with(
                cx,
                &rt,
                object,
                sign_out_over(
                    backend.credentials_repo(),
                    PlatformCredentialManagers::default(),
                    Arc::new(NoSlots),
                ),
                twitch_ports(Some(bot_role_port())),
            );
            let roles = view.read_with(cx, |detail, _| detail.sign_in.account_roles.clone());
            let connect_flow = |cx: &mut TestAppContext| {
                view.read_with(cx, |detail, _| {
                    detail
                        .sign_in
                        .connect
                        .as_ref()
                        .map(|connect| connect.view.entity_id())
                })
            };
            let before = connect_flow(cx);

            if let Some(roles) = roles {
                roles.update(cx, |_, cx| cx.emit(PrimarySignInRequested));
            }
            cx.run_until_parked();
            crate::test_support::pump(&rt);
            cx.run_until_parked();

            let after = connect_flow(cx);
            assert!(
                after.is_some() && after != before,
                "{before:?} -> {after:?}"
            );
        }
    }
}

mod sign_out {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use forge_storage::{CredentialId, StorageError};
    use forge_types::IntegrationId;
    use gpui::TestAppContext;
    use time::OffsetDateTime;

    use super::super::banners::{CREDENTIAL_RECOVERY_SELECTOR, CredentialRecovery};
    use super::quick_action_bridge::{
        LiveControl, ShiftingActions, open_detail_in_slot, open_detail_over,
        open_detail_signing_in_with, open_detail_with, setup_ports,
    };
    use super::*;
    use crate::test_support::{
        ScriptedSetup, click_selector, error_toasts, in_test_app, open_under_root, pump, runtime,
    };
    use forge_components::ToastKind;
    use forge_components::Toasts;
    use forge_platform_core::{ControlFailure, ControlOutcome, CredentialState};
    use rstest::rstest;
    use std::time::Duration;

    pub(super) struct ScriptedCredentials {
        delete_fails: bool,
        release: Option<Arc<tokio::sync::Notify>>,
        deletes: AtomicUsize,
    }

    impl ScriptedCredentials {
        pub(super) fn new(
            delete_fails: bool,
            release: Option<Arc<tokio::sync::Notify>>,
        ) -> Arc<Self> {
            Arc::new(Self {
                delete_fails,
                release,
                deletes: AtomicUsize::new(0),
            })
        }
    }

    #[async_trait]
    impl CredentialsRepo for ScriptedCredentials {
        async fn store(&self, _: &CredentialId, _: &str) -> Result<(), StorageError> {
            Ok(())
        }
        async fn load(&self, _: &CredentialId) -> Result<Option<String>, StorageError> {
            Ok(None)
        }
        async fn delete(&self, _: &CredentialId) -> Result<bool, StorageError> {
            self.deletes.fetch_add(1, Ordering::SeqCst);
            if let Some(release) = &self.release {
                release.notified().await;
            }
            if self.delete_fails {
                Err(StorageError::Connection {
                    reason: "credentials store is read-only".to_owned(),
                })
            } else {
                Ok(true)
            }
        }
        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(Vec::new())
        }
        async fn last_refresh(
            &self,
            _: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            Ok(None)
        }
        async fn mark_refreshed(&self, _: &CredentialId) -> Result<(), StorageError> {
            Ok(())
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    struct SignOutView {
        control_kept: bool,
        connect_flow_open: bool,
        signed_out_events: usize,
        error_toasts: usize,
    }

    struct SignedInDetail {
        view: Entity<IntegrationDetail>,
        signed_out_events: Rc<RefCell<usize>>,
        _subs: Vec<Subscription>,
    }

    fn signed_in_detail(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        id: &'static str,
        credentials: Arc<dyn CredentialsRepo>,
    ) -> SignedInDetail {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let mut object = ShiftingActions::for_integration(id, "x").object();
        object.control = Some(Arc::new(LiveControl));
        let view = open_detail_with(cx, rt, object, credentials);
        let signed_out_events = Rc::new(RefCell::new(0));
        let events = Rc::clone(&signed_out_events);
        let subs = cx.update(|cx| {
            vec![cx.subscribe(&view, move |_, _: &IntegrationSignedOut, _| {
                *events.borrow_mut() += 1;
            })]
        });
        SignedInDetail {
            view,
            signed_out_events,
            _subs: subs,
        }
    }

    fn detail_with_credentials(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        actions: &Arc<ShiftingActions>,
        credentials: Arc<ScriptedCredentials>,
    ) -> SignedInDetail {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let mut object = actions.object();
        object.control = Some(Arc::new(LiveControl));
        let view = open_detail_with(cx, rt, object, credentials as Arc<dyn CredentialsRepo>);
        let signed_out_events = Rc::new(RefCell::new(0));
        let events = Rc::clone(&signed_out_events);
        let subs = cx.update(|cx| {
            vec![cx.subscribe(&view, move |_, _: &IntegrationSignedOut, _| {
                *events.borrow_mut() += 1;
            })]
        });
        SignedInDetail {
            view,
            signed_out_events,
            _subs: subs,
        }
    }

    fn signed_in_detail_over(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        actions: &Arc<ShiftingActions>,
    ) -> SignedInDetail {
        detail_with_credentials(cx, rt, actions, ScriptedCredentials::new(false, None))
    }

    struct UnreachableControl;

    #[async_trait]
    impl BuiltinControl for UnreachableControl {
        async fn reconnect(&self) -> forge_platform_core::ControlOutcome {
            Ok(())
        }
        async fn disconnect(&self) -> forge_platform_core::ControlOutcome {
            Err(forge_platform_core::ControlFailure::Transport)
        }
        async fn refresh_token(&self) -> forge_platform_core::ControlOutcome {
            Ok(())
        }
    }

    pub(super) fn warnings(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Warn)
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    fn confirm_sign_out(cx: &mut TestAppContext, detail: &SignedInDetail) {
        detail.view.update(cx, |this, cx| {
            this.request_disconnect(cx);
            this.confirm_disconnect(cx);
        });
    }

    fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        cx.run_until_parked();
        pump(rt);
        cx.run_until_parked();
    }

    fn observe(cx: &mut TestAppContext, detail: &SignedInDetail) -> SignOutView {
        let (control_kept, connect_flow_open) = detail.view.read_with(cx, |this, _| {
            (this.ports.control.is_some(), this.sign_in.connect.is_some())
        });
        SignOutView {
            control_kept,
            connect_flow_open,
            signed_out_events: *detail.signed_out_events.borrow(),
            error_toasts: cx.update(|cx| error_toasts(cx)),
        }
    }

    #[derive(Default)]
    struct ErasedPlatforms(std::sync::Mutex<Vec<PlatformId>>);

    impl ErasedPlatforms {
        fn erased(&self) -> Vec<PlatformId> {
            self.0.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl forge_host::test_support::PlatformDataErasure for ErasedPlatforms {
        async fn erase(&self, platform: PlatformId, _: time::OffsetDateTime) {
            self.0.lock().unwrap().push(platform);
        }
    }

    struct NothingBuffered;

    #[async_trait]
    impl forge_host::test_support::PublishedEventsPersistence for NothingBuffered {
        async fn persist_published(&self) {}
    }

    struct NoStoredRows;

    #[async_trait]
    impl forge_host::test_support::StoredPlatformData for NoStoredRows {
        async fn erase(
            &self,
            _: PlatformId,
            _: time::OffsetDateTime,
        ) -> Result<forge_storage::PlatformDataErasure, StorageError> {
            Ok(forge_storage::PlatformDataErasure::default())
        }
    }

    pub(super) struct LockedStoredRows;

    #[async_trait]
    impl forge_host::test_support::StoredPlatformData for LockedStoredRows {
        async fn erase(
            &self,
            _: PlatformId,
            _: time::OffsetDateTime,
        ) -> Result<forge_storage::PlatformDataErasure, StorageError> {
            Err(StorageError::Connection {
                reason: "database is locked".to_owned(),
            })
        }
    }

    pub(super) struct ErasingDetail {
        pub(super) view: Entity<IntegrationDetail>,
        credentials: Arc<ScriptedCredentials>,
        erased: Arc<ErasedPlatforms>,
    }

    fn erasing_detail(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        actions: &Arc<ShiftingActions>,
    ) -> ErasingDetail {
        erasing_detail_over(
            cx,
            rt,
            actions,
            Arc::new(NoStoredRows),
            PreConnectionPorts::default(),
        )
    }

    pub(super) fn erasing_detail_over(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        actions: &Arc<ShiftingActions>,
        stored: Arc<dyn forge_host::test_support::StoredPlatformData>,
        pre_connection: PreConnectionPorts,
    ) -> ErasingDetail {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let credentials = ScriptedCredentials::new(false, None);
        let repo = Arc::clone(&credentials) as Arc<dyn CredentialsRepo>;
        let erased = Arc::new(ErasedPlatforms::default());
        let sign_out = sign_out_over(
            Arc::clone(&repo),
            PlatformCredentialManagers::default(),
            Arc::new(NoSlots),
        )
        .erasing(forge_host::test_support::SignOutErasure {
            intents: Arc::new(forge_storage::test_support::MemorySettings::new()),
            revocations: forge_host::test_support::PendingRevocations::new(
                Arc::clone(&repo),
                std::collections::HashMap::new(),
            ),
            published: Arc::new(NothingBuffered),
            stored,
            in_memory: vec![Arc::clone(&erased) as _],
        });
        let mut object = actions.object();
        object.control = Some(Arc::new(LiveControl));
        let view = open_detail_signing_in_with(cx, rt, object, sign_out, pre_connection);
        ErasingDetail {
            view,
            credentials,
            erased,
        }
    }

    struct ScriptedRefresh(ControlOutcome);

    #[async_trait]
    impl BuiltinControl for ScriptedRefresh {
        async fn reconnect(&self) -> ControlOutcome {
            Ok(())
        }
        async fn disconnect(&self) -> ControlOutcome {
            Ok(())
        }
        async fn refresh_token(&self) -> ControlOutcome {
            self.0.clone()
        }
    }

    type Journal = Arc<std::sync::Mutex<Vec<&'static str>>>;

    struct JournalingKick {
        journal: Journal,
    }

    #[async_trait]
    impl forge_integration_lifecycle::IntegrationFactory<BuiltinObject> for JournalingKick {
        fn id(&self) -> IntegrationId {
            IntegrationId::new("kick")
        }
        fn teardown_grace(&self) -> Duration {
            Duration::from_millis(1)
        }
        async fn is_configured(&self) -> Result<bool, StorageError> {
            Ok(true)
        }
        async fn start(
            &self,
        ) -> Result<
            forge_integration_lifecycle::RunningIntegration<BuiltinObject>,
            forge_integration_lifecycle::IntegrationStartError,
        > {
            self.journal.lock().unwrap().push("start");
            let journal = Arc::clone(&self.journal);
            Ok(
                forge_integration_lifecycle::RunningIntegration::idle().with_teardown(Box::pin(
                    async move {
                        journal.lock().unwrap().push("teardown");
                    },
                )),
            )
        }
    }

    struct JournalingRows {
        journal: Journal,
        delete_fails: bool,
    }

    #[async_trait]
    impl CredentialsRepo for JournalingRows {
        async fn store(&self, _: &CredentialId, _: &str) -> Result<(), StorageError> {
            Ok(())
        }
        async fn load(&self, _: &CredentialId) -> Result<Option<String>, StorageError> {
            Ok(None)
        }
        async fn delete(&self, _: &CredentialId) -> Result<bool, StorageError> {
            self.journal.lock().unwrap().push("forget");
            if self.delete_fails {
                Err(StorageError::Connection {
                    reason: "credentials store is read-only".to_owned(),
                })
            } else {
                Ok(true)
            }
        }
        async fn list_ids(&self) -> Result<Vec<CredentialId>, StorageError> {
            Ok(Vec::new())
        }
        async fn last_refresh(
            &self,
            _: &CredentialId,
        ) -> Result<Option<OffsetDateTime>, StorageError> {
            Ok(None)
        }
        async fn mark_refreshed(&self, _: &CredentialId) -> Result<(), StorageError> {
            Ok(())
        }
    }

    fn running_kick_supervisor(
        rt: &tokio::runtime::Runtime,
        journal: &Journal,
    ) -> forge_integration_lifecycle::IntegrationSupervisor<BuiltinObject> {
        let supervisor = kick_supervisor(journal);
        let slot = supervisor.slot(&IntegrationId::new("kick")).unwrap();
        rt.block_on(slot.set_enabled(true)).unwrap();
        supervisor
    }

    fn kick_supervisor(
        journal: &Journal,
    ) -> forge_integration_lifecycle::IntegrationSupervisor<BuiltinObject> {
        let (settings, _writes) = crate::test_support::test_backend();
        forge_integration_lifecycle::IntegrationSupervisor::launch(
            vec![Arc::new(JournalingKick {
                journal: Arc::clone(journal),
            })
                as Arc<
                    dyn forge_integration_lifecycle::IntegrationFactory<BuiltinObject>,
                >],
            settings.settings_repo(),
            forge_integration_lifecycle::IntegrationGate::new(),
            Arc::new(forge_host::BuiltinRegistry::default()),
            forge_audience_state::spawn_live_viewer_aggregator(&forge_net::TaskOwner::new()),
        )
    }

    mod sign_out_outcome {
        use super::*;

        #[rstest]
        #[case::twitch("twitch")]
        #[case::youtube("youtube")]
        #[case::kick("kick")]
        #[case::obs("obs")]
        #[case::vtube("vtube")]
        fn failed_credential_delete_keeps_integration_signed_in(#[case] id: &'static str) {
            in_test_app(move |cx| {
                let rt = runtime();
                let _enter = rt.enter();
                let detail = signed_in_detail(cx, &rt, id, ScriptedCredentials::new(true, None));

                confirm_sign_out(cx, &detail);
                settle(cx, &rt);

                assert_eq!(
                    observe(cx, &detail),
                    SignOutView {
                        control_kept: true,
                        connect_flow_open: false,
                        signed_out_events: 0,
                        error_toasts: 1,
                    }
                );
            });
        }

        #[rstest]
        #[case::obs("obs")]
        #[case::vtube("vtube")]
        fn unclosable_connection_warns_and_still_signs_out(#[case] id: &'static str) {
            in_test_app(move |cx| {
                crate::test_support::install_language(forge_storage::Language::En);
                let rt = runtime();
                let _enter = rt.enter();
                let detail = signed_in_detail(cx, &rt, id, ScriptedCredentials::new(false, None));
                detail.view.update(cx, |this, _| {
                    this.ports.control = Some(Arc::new(UnreachableControl));
                });

                confirm_sign_out(cx, &detail);
                settle(cx, &rt);

                let display_name = detail
                    .view
                    .read_with(cx, |this, _| this.shown.display_name.clone());
                assert_eq!(
                    (
                        observe(cx, &detail),
                        warnings(cx)
                            .iter()
                            .map(|toast| toast.replace(crate::test_support::FORMAT_ISOLATES, ""))
                            .collect::<Vec<_>>()
                    ),
                    (
                        SignOutView {
                            control_kept: false,
                            connect_flow_open: false,
                            signed_out_events: 1,
                            error_toasts: 0,
                        },
                        vec![format!(
                            "Signed out of {display_name}, but its live connection could not be closed. Restart forge if it stays connected."
                        )]
                    )
                );
            });
        }

        #[gpui::test]
        fn clean_sign_out_raises_no_warning(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let detail = signed_in_detail(cx, &rt, "obs", ScriptedCredentials::new(false, None));

            confirm_sign_out(cx, &detail);
            settle(cx, &rt);

            assert_eq!(warnings(cx), Vec::<String>::new());
        }

        #[rstest]
        #[case::kick_reopens_sign_in("kick", true, 0)]
        #[case::obs_announces_sign_out("obs", false, 1)]
        #[case::vtube_announces_sign_out("vtube", false, 1)]
        fn forgotten_credential_applies_signed_out_state_once(
            #[case] id: &'static str,
            #[case] connect_flow_open: bool,
            #[case] signed_out_events: usize,
            #[values(CredentialState::Valid, CredentialState::Rejected)]
            credential: CredentialState,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let _enter = rt.enter();
                let actions = ShiftingActions::for_integration(id, "x");
                actions.report_credential(credential);
                let detail = detail_with_credentials(
                    cx,
                    &rt,
                    &actions,
                    ScriptedCredentials::new(false, None),
                );

                confirm_sign_out(cx, &detail);
                settle(cx, &rt);

                assert_eq!(
                    observe(cx, &detail),
                    SignOutView {
                        control_kept: false,
                        connect_flow_open,
                        signed_out_events,
                        error_toasts: 0,
                    }
                );
            });
        }

        #[gpui::test]
        fn repeated_requests_while_pending_are_ignored(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let release = Arc::new(tokio::sync::Notify::new());
            let credentials = ScriptedCredentials::new(false, Some(Arc::clone(&release)));
            let detail = signed_in_detail(
                cx,
                &rt,
                "obs",
                Arc::clone(&credentials) as Arc<dyn CredentialsRepo>,
            );

            confirm_sign_out(cx, &detail);
            settle(cx, &rt);
            confirm_sign_out(cx, &detail);
            detail.view.update(cx, |this, cx| this.sign_out(cx));
            detail.view.update(cx, |this, cx| this.reauthorize(cx));
            settle(cx, &rt);
            release.notify_one();
            settle(cx, &rt);

            assert_eq!(
                (
                    credentials.deletes.load(Ordering::SeqCst),
                    *detail.signed_out_events.borrow()
                ),
                (1, 1)
            );
        }
    }

    mod credential_recovery {
        use super::*;

        #[rstest]
        #[case::chat_platform("twitch", Some(CredentialRecovery::SignInAgain))]
        #[case::credential_form("obs", Some(CredentialRecovery::ReplaceCredentials))]
        #[case::no_sign_in("discord", None)]
        fn banner_follows_credential_state_to_declared_route(
            #[case] id: &'static str,
            #[case] expected: Option<CredentialRecovery>,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let _enter = rt.enter();
                let actions = ShiftingActions::for_integration(id, "x");
                let detail = signed_in_detail_over(cx, &rt, &actions);
                let view = detail.view.clone();
                let (_, vcx) = open_under_root(cx, |_| view.clone());

                let mut seen = Vec::new();
                for state in [
                    CredentialState::Valid,
                    CredentialState::ReauthRequired,
                    CredentialState::Rejected,
                    CredentialState::Valid,
                ] {
                    actions.report_credential(state);
                    vcx.run_until_parked();
                    seen.push((
                        state,
                        view.read_with(vcx, |this, _| this.needed_credential_recovery()),
                        vcx.debug_bounds(CREDENTIAL_RECOVERY_SELECTOR).is_some(),
                    ));
                }

                assert_eq!(
                    seen,
                    vec![
                        (CredentialState::Valid, None, false),
                        (
                            CredentialState::ReauthRequired,
                            expected,
                            expected.is_some()
                        ),
                        (CredentialState::Rejected, expected, expected.is_some()),
                        (CredentialState::Valid, None, false),
                    ]
                );
            });
        }

        #[gpui::test]
        fn page_opened_after_failure_offers_recovery(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let actions = ShiftingActions::for_integration("twitch", "x");
            actions.report_credential(CredentialState::ReauthRequired);

            let detail = signed_in_detail_over(cx, &rt, &actions);

            assert_eq!(
                detail
                    .view
                    .read_with(cx, |this, _| this.needed_credential_recovery()),
                Some(CredentialRecovery::SignInAgain)
            );
        }

        struct Recovered {
            connect_flow_open: bool,
            signed_out_events: usize,
            settings_open: bool,
            deletes: usize,
        }

        fn press_recovery(
            cx: &mut TestAppContext,
            id: &'static str,
            offers_settings: bool,
            state: CredentialState,
        ) -> Recovered {
            let rt = runtime();
            let _enter = rt.enter();
            let credentials = ScriptedCredentials::new(false, None);
            let actions = ShiftingActions::for_integration(id, "x");
            if offers_settings {
                actions.offer_header_action(HeaderAction::Settings);
            }
            actions.report_credential(state);
            let mut object = actions.object();
            object.control = Some(Arc::new(LiveControl));
            cx.update(|cx| cx.set_global(Toasts::new()));
            let sign_out = sign_out_over(
                Arc::clone(&credentials) as Arc<dyn CredentialsRepo>,
                PlatformCredentialManagers::default(),
                Arc::new(NoSlots),
            );
            let view = open_detail_signing_in_with(
                cx,
                &rt,
                object,
                sign_out,
                setup_ports(id, ScriptedSetup::committing([])),
            );
            let events = Rc::new(RefCell::new(0));
            let counted = Rc::clone(&events);
            let _sub = cx.update(|cx| {
                cx.subscribe(&view, move |_, _: &IntegrationSignedOut, _| {
                    *counted.borrow_mut() += 1;
                })
            });
            let shown = view.clone();
            let (_, vcx) = open_under_root(cx, |_| shown.clone());

            click_selector(vcx, CREDENTIAL_RECOVERY_SELECTOR);
            vcx.run_until_parked();
            pump(&rt);
            vcx.run_until_parked();

            Recovered {
                connect_flow_open: view.read_with(vcx, |this, _| this.sign_in.connect.is_some()),
                signed_out_events: *events.borrow(),
                settings_open: view.read_with(vcx, |this, _| this.sign_in.setup.is_some()),
                deletes: credentials.deletes.load(Ordering::SeqCst),
            }
        }

        #[gpui::test]
        fn chat_platform_button_reopens_sign_in(cx: &mut TestAppContext) {
            let recovered = press_recovery(cx, "twitch", false, CredentialState::ReauthRequired);

            assert_eq!(
                (
                    recovered.connect_flow_open,
                    recovered.signed_out_events,
                    recovered.settings_open,
                    recovered.deletes
                ),
                (true, 0, false, 1)
            );
        }

        #[rstest]
        #[case::vtube("vtube")]
        #[case::obs("obs")]
        fn credential_form_button_opens_settings_without_sign_out(#[case] id: &'static str) {
            in_test_app(move |cx| {
                let recovered = press_recovery(cx, id, true, CredentialState::Rejected);

                assert_eq!(
                    (
                        recovered.connect_flow_open,
                        recovered.signed_out_events,
                        recovered.settings_open,
                        recovered.deletes
                    ),
                    (false, 0, true, 0)
                );
            });
        }
    }

    mod disconnect_hint {
        use super::*;

        fn disconnect_hint_of(cx: &mut TestAppContext, id: &str) -> (String, String) {
            crate::test_support::install_language(forge_storage::Language::En);
            let rt = runtime();
            let _enter = rt.enter();
            let view = open_detail_with(
                cx,
                &rt,
                ShiftingActions::for_integration(id, "x").object(),
                ScriptedCredentials::new(false, None) as Arc<dyn CredentialsRepo>,
            );
            view.read_with(cx, |this, _| {
                (this.disconnect_hint(), this.shown.display_name.clone())
            })
        }

        #[gpui::test]
        fn youtube_names_data_erasure(cx: &mut TestAppContext) {
            let (shown, name) = disconnect_hint_of(cx, "youtube");

            assert_eq!(
                shown,
                forge_components::tr!("integration_sign_out_erase_hint", name = name)
            );
        }

        #[rstest]
        #[case::twitch("twitch")]
        #[case::kick("kick")]
        fn chat_platform_names_data_age_out(#[case] id: &'static str) {
            in_test_app(move |cx| {
                let (shown, name) = disconnect_hint_of(cx, id);

                assert_eq!(
                    shown,
                    forge_components::tr!(
                        "integration_sign_out_age_out_hint",
                        name = name,
                        days = forge_storage::PLATFORM_DATA_RETENTION_DAYS
                    )
                );
            });
        }

        #[rstest]
        #[case::obs("obs")]
        #[case::vtube("vtube")]
        fn local_integration_shows_generic_hint(#[case] id: &'static str) {
            in_test_app(move |cx| {
                let (shown, _) = disconnect_hint_of(cx, id);

                assert_eq!(
                    shown,
                    forge_components::tr!("builtin_disconnect_confirm_hint")
                );
            });
        }
    }

    mod platform_data {
        use super::*;

        #[gpui::test]
        fn confirmed_youtube_disconnect_erases_its_data(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let detail = erasing_detail(cx, &rt, &ShiftingActions::for_integration("youtube", "x"));

            detail.view.update(cx, |this, cx| {
                this.request_disconnect(cx);
                this.confirm_disconnect(cx);
            });
            settle(cx, &rt);

            assert_eq!(
                (
                    detail.credentials.deletes.load(Ordering::SeqCst),
                    detail.erased.erased()
                ),
                (1, vec![PlatformId::YouTube])
            );
        }

        #[gpui::test]
        fn pending_erasure_warns_and_still_signs_out(cx: &mut TestAppContext) {
            crate::test_support::install_language(forge_storage::Language::En);
            let rt = runtime();
            let _enter = rt.enter();
            let detail = erasing_detail_over(
                cx,
                &rt,
                &ShiftingActions::for_integration("youtube", "x"),
                Arc::new(LockedStoredRows),
                PreConnectionPorts::default(),
            );

            detail.view.update(cx, |this, cx| {
                this.request_disconnect(cx);
                this.confirm_disconnect(cx);
            });
            settle(cx, &rt);

            let (control_kept, connect_flow_open, display_name) =
                detail.view.read_with(cx, |this, _| {
                    (
                        this.ports.control.is_some(),
                        this.sign_in.connect.is_some(),
                        this.shown.display_name.clone(),
                    )
                });
            assert_eq!(
                (
                    control_kept,
                    connect_flow_open,
                    cx.update(|cx| error_toasts(cx)),
                    warnings(cx)
                        .iter()
                        .map(|toast| toast.replace(crate::test_support::FORMAT_ISOLATES, ""))
                        .collect::<Vec<_>>()
                ),
                (
                    false,
                    true,
                    0,
                    vec![format!(
                        "Signed out of {display_name}, but the data stored for it could not be deleted yet. forge tries again at the next start."
                    )]
                )
            );
        }

        #[gpui::test]
        fn banner_sign_in_again_keeps_platform_data(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let actions = ShiftingActions::for_integration("kick", "x");
            actions.report_credential(CredentialState::ReauthRequired);
            let detail = erasing_detail(cx, &rt, &actions);
            let shown = detail.view.clone();
            let (_, vcx) = open_under_root(cx, |_| shown.clone());

            click_selector(vcx, CREDENTIAL_RECOVERY_SELECTOR);
            vcx.run_until_parked();
            pump(&rt);
            vcx.run_until_parked();

            assert_eq!(
                (
                    detail.credentials.deletes.load(Ordering::SeqCst),
                    detail.erased.erased()
                ),
                (1, Vec::new())
            );
        }

        #[gpui::test]
        fn primary_sign_in_request_keeps_twitch_data(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let detail = erasing_detail_over(
                cx,
                &rt,
                &ShiftingActions::for_integration("twitch", "x"),
                Arc::new(NoStoredRows),
                twitch_ports(Some(bot_role_port())),
            );
            let roles = detail
                .view
                .read_with(cx, |this, _| this.sign_in.account_roles.clone())
                .unwrap();

            roles.update(cx, |_, cx| {
                cx.emit(crate::account_roles::PrimarySignInRequested)
            });
            settle(cx, &rt);

            assert_eq!(
                (
                    detail.credentials.deletes.load(Ordering::SeqCst),
                    detail.erased.erased()
                ),
                (1, Vec::new())
            );
        }
    }

    mod token_refresh {
        use super::*;

        fn refresh_error_toasts(
            cx: &mut TestAppContext,
            id: &str,
            outcome: ControlOutcome,
        ) -> usize {
            let rt = runtime();
            let _enter = rt.enter();
            let actions = ShiftingActions::for_integration(id, "x");
            let mut object = actions.object();
            object.control = Some(Arc::new(ScriptedRefresh(outcome)));
            cx.update(|cx| cx.set_global(Toasts::new()));
            let view = open_detail_with(cx, &rt, object, ScriptedCredentials::new(false, None));
            let shown = view.clone();
            let (_, vcx) = open_under_root(cx, |_| shown.clone());

            view.update_in(vcx, |this, window, cx| {
                this.on_header_action(HeaderAction::RefreshToken, window, cx)
            });
            vcx.run_until_parked();
            pump(&rt);
            vcx.run_until_parked();
            vcx.update(|_, cx| error_toasts(cx))
        }

        #[rstest]
        #[case::twitch("twitch")]
        #[case::youtube("youtube")]
        #[case::kick("kick")]
        fn unauthorized_refresh_leaves_recovery_to_banner(#[case] id: &'static str) {
            in_test_app(move |cx| {
                assert_eq!(
                    refresh_error_toasts(cx, id, Err(ControlFailure::Unauthorized)),
                    0
                );
            });
        }

        #[gpui::test]
        fn transport_failure_toasts_error(cx: &mut TestAppContext) {
            assert_eq!(
                refresh_error_toasts(cx, "twitch", Err(ControlFailure::Transport)),
                1
            );
        }

        #[gpui::test]
        fn successful_refresh_raises_no_toast(cx: &mut TestAppContext) {
            assert_eq!(refresh_error_toasts(cx, "kick", Ok(())), 0);
        }
    }

    mod kick_sign_out {
        use super::*;

        fn kick_disconnect(
            cx: &mut TestAppContext,
            delete_fails: bool,
        ) -> (Vec<&'static str>, usize, bool) {
            let rt = runtime();
            let _enter = rt.enter();
            let journal: Journal = Arc::default();
            let supervisor = running_kick_supervisor(&rt, &journal);
            let managed = Arc::new(JournalingRows {
                journal: Arc::clone(&journal),
                delete_fails,
            });
            let managers = PlatformCredentialManagers {
                kick: Some(forge_host::test_support::kick_manager_over(
                    managed as Arc<dyn CredentialsRepo>,
                )),
                ..PlatformCredentialManagers::default()
            };
            let unmanaged = ScriptedCredentials::new(false, None);
            cx.update(|cx| cx.set_global(Toasts::new()));
            let mut object = ShiftingActions::for_integration("kick", "x").object();
            object.control = Some(Arc::new(LiveControl));
            let unmanaged_repo = Arc::clone(&unmanaged) as Arc<dyn CredentialsRepo>;
            let sign_out =
                sign_out_over(Arc::clone(&unmanaged_repo), managers, Arc::new(supervisor));
            let view = open_detail_over(cx, &rt, object, sign_out);

            view.update(cx, |this, cx| {
                this.request_disconnect(cx);
                this.confirm_disconnect(cx);
            });
            settle(cx, &rt);

            let journal = journal.lock().unwrap().clone();
            (
                journal,
                unmanaged.deletes.load(Ordering::SeqCst),
                view.read_with(cx, |this, _| this.sign_in.connect.is_some()),
            )
        }

        #[gpui::test]
        fn forgets_through_wired_manager_before_rebuilding(cx: &mut TestAppContext) {
            assert_eq!(
                kick_disconnect(cx, false),
                (vec!["start", "forget", "teardown", "start"], 0, true)
            );
        }

        #[gpui::test]
        fn failed_forget_keeps_slot_running(cx: &mut TestAppContext) {
            assert_eq!(
                kick_disconnect(cx, true),
                (vec!["start", "forget"], 0, false)
            );
        }
    }

    mod collection_item {
        use super::*;

        #[gpui::test]
        fn enables_disabled_integration_when_created(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();
            let journal: Journal = Arc::default();
            let supervisor = kick_supervisor(&journal);
            let slot = supervisor.slot(&IntegrationId::new("kick")).unwrap();
            let (backend, _writes) = crate::test_support::test_backend();
            let sign_out = sign_out_over(
                backend.credentials_repo(),
                PlatformCredentialManagers::default(),
                Arc::new(supervisor),
            );
            let object = ShiftingActions::for_integration("kick", "x").object();
            let view = open_detail_in_slot(
                cx,
                &rt,
                object,
                sign_out,
                PreConnectionPorts::default(),
                Some(slot),
            );

            view.update(cx, |detail, cx| {
                let panel = detail.quick.clone();
                detail.on_quick_panel_event(
                    panel,
                    &crate::integration_quick_actions::QuickActionsPanelEvent::CollectionItemCreated,
                    cx,
                )
            });
            crate::test_support::settle_until(cx, &rt, |_| !journal.lock().unwrap().is_empty());

            assert_eq!(journal.lock().unwrap().clone(), vec!["start"]);
        }
    }
}

mod detail_lifetime {
    use std::sync::Mutex;

    use forge_components::{Density, ThemeId};
    use forge_events::ConnectionState;
    use forge_platform_core::{
        BuiltinContent, BuiltinHealth, BuiltinStatus, CapabilityFlags, DetailSection, HeaderAction,
        HealthDelta, HealthMetric, HealthMetricId, HealthStream, HealthValue, QuickAction,
        QuickActions,
    };

    use forge_types::{IntegrationId, MessageCode};
    use gpui::TestAppContext;

    use crate::test_support::{runtime, test_backend};
    use forge_components::Presentation;
    use forge_host::BuiltinObject;

    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::mpsc;

    struct HeldStreamBuiltin {
        id: IntegrationId,
        deltas: Mutex<Option<mpsc::UnboundedReceiver<HealthDelta>>>,
    }

    impl BuiltinStatus for HeldStreamBuiltin {
        fn id(&self) -> &IntegrationId {
            &self.id
        }
        fn credential_state(&self) -> forge_platform_core::CredentialState {
            forge_platform_core::CredentialState::Valid
        }
        fn display_name(&self) -> &str {
            "OBS"
        }
        fn version(&self) -> Option<String> {
            None
        }
        fn connection(&self) -> ConnectionState {
            ConnectionState::Connected
        }
        fn uptime(&self) -> Option<Duration> {
            None
        }
        fn endpoint(&self) -> Option<forge_types::UserText> {
            None
        }
        fn capability_flags(&self) -> CapabilityFlags {
            CapabilityFlags {
                limited: false,
                label: None,
            }
        }
        fn header_actions(&self) -> Vec<HeaderAction> {
            Vec::new()
        }

        fn status_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
            None
        }
    }

    const STUB_METRIC_IDS: [HealthMetricId; 4] = [
        HealthMetricId::new(MessageCode::from_static("stub", "metric0")),
        HealthMetricId::new(MessageCode::from_static("stub", "metric1")),
        HealthMetricId::new(MessageCode::from_static("stub", "metric2")),
        HealthMetricId::new(MessageCode::from_static("stub", "metric3")),
    ];

    impl BuiltinHealth for HeldStreamBuiltin {
        fn metrics(&self) -> [HealthMetric; 4] {
            std::array::from_fn(|i| HealthMetric {
                id: STUB_METRIC_IDS[i].clone(),
                value: HealthValue::Text {
                    primary: forge_types::VerbatimText::new("").into(),
                    secondary: None,
                },
            })
        }
        fn stream(&self) -> HealthStream {
            let rx = self.deltas.lock().unwrap().take().unwrap();
            Box::pin(futures_util::stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|delta| (delta, rx))
            }))
        }
    }

    impl BuiltinContent for HeldStreamBuiltin {
        fn sections(&self) -> Vec<DetailSection> {
            Vec::new()
        }

        fn content_revisions(&self) -> Option<forge_platform_core::CollectionRevisions> {
            None
        }
    }

    impl QuickActions for HeldStreamBuiltin {
        fn actions(&self) -> Vec<QuickAction> {
            Vec::new()
        }
    }

    #[gpui::test]
    fn closing_screen_ends_health_stream_task(cx: &mut TestAppContext) {
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        });
        let rt = runtime();
        let _enter = rt.enter();
        let (deltas_tx, deltas_rx) = mpsc::unbounded_channel();
        let probe = Arc::new(HeldStreamBuiltin {
            id: IntegrationId::new("obs"),
            deltas: Mutex::new(Some(deltas_rx)),
        });
        let object = BuiltinObject {
            status: probe.clone(),
            health: probe.clone(),
            content: probe.clone(),
            quick: probe,
            control: None,
            collections: None,
            option_source: None,
            current_values: None,
            follow: None,
            ban_list: None,
        };
        let (backend, _writes) = test_backend();
        let view = super::quick_action_bridge::open_detail_with(
            cx,
            &rt,
            object,
            backend.credentials_repo(),
        );
        cx.run_until_parked();
        assert!(
            !deltas_tx.is_closed(),
            "the open screen must hold its health stream"
        );

        drop(view);
        cx.update(|_| {});
        cx.run_until_parked();

        assert!(
            deltas_tx.is_closed(),
            "the closed screen's health task must end without waiting for a delta"
        );
    }
}

mod account_roles_attachment {
    use std::sync::Arc;

    use rstest::rstest;

    use super::quick_action_bridge::{ShiftingActions, open_detail_signing_in_with};
    use super::{NoSlots, bot_role_port, sign_out_over, twitch_ports};
    use crate::test_support::{in_test_app, runtime, test_backend};
    use forge_host::test_support::PlatformCredentialManagers;

    #[rstest]
    #[case::registered(true, true)]
    #[case::unregistered(false, false)]
    fn attaches_only_when_account_roles_are_registered(
        #[case] registered: bool,
        #[case] attached: bool,
    ) {
        in_test_app(move |cx| {
            let rt = runtime();
            let _enter = rt.enter();
            let (backend, _writes) = test_backend();
            let credentials = backend.credentials_repo();
            let roles = registered.then(bot_role_port);

            let view = open_detail_signing_in_with(
                cx,
                &rt,
                ShiftingActions::for_integration("twitch", "x").object(),
                sign_out_over(
                    credentials,
                    PlatformCredentialManagers::default(),
                    Arc::new(NoSlots),
                ),
                twitch_ports(roles),
            );

            assert_eq!(
                view.read_with(cx, |detail, _| detail.sign_in.account_roles.is_some()),
                attached
            );
        });
    }
}

mod setup_link {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use forge_components::Toasts;
    use forge_platform_core::{
        HeaderAction, QuickActionField, QuickActionFieldKind, SecretReveal, SetupDeclaration,
        SetupField, SetupSecret, StoredSetup,
    };
    use forge_types::VerbatimText;
    use gpui::{Entity, TestAppContext};
    use rstest::rstest;

    use super::quick_action_bridge::{
        LiveControl, ShiftingActions, open_detail_signing_in_with, setup_ports,
    };
    use super::{NoSlots, sign_out_over};
    use crate::integration_detail::IntegrationDetail;
    use crate::setup_page::{SetupCommitted, SetupPageEvent};
    use crate::test_support::{
        LaidOutText, ScriptedSetup, open_under_root, pump, runtime, settle_until, shown_texts,
        test_backend,
    };
    use forge_host::test_support::PlatformCredentialManagers;

    pub(super) const SCRIPTED: &str = "scripted";
    const TOKEN: &str = "token";

    pub(super) fn token_declaration() -> SetupDeclaration {
        SetupDeclaration {
            fields: vec![SetupField {
                field: QuickActionField {
                    key: TOKEN.to_owned(),
                    label: VerbatimText::new(TOKEN).into(),
                    kind: QuickActionFieldKind::Text,
                    default: None,
                    placeholder: None,
                    hint: None,
                    required: true,
                    reads_current: false,
                },
                secret: Some(SetupSecret {
                    reveal: SecretReveal::PresenceOnly,
                    blank_keeps_stored: false,
                }),
                link: None,
            }],
            ..SetupDeclaration::default()
        }
    }

    pub(super) fn token_stored() -> StoredSetup {
        StoredSetup {
            stored_secrets: [TOKEN.to_owned()].into(),
            ..StoredSetup::default()
        }
    }

    pub(super) fn opened(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        actions: &Arc<ShiftingActions>,
        live: bool,
        setup: ScriptedSetup,
    ) -> Entity<IntegrationDetail> {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let mut object = actions.object();
        if live {
            object.control = Some(Arc::new(LiveControl));
        }
        let (backend, _writes) = test_backend();
        let detail = open_detail_signing_in_with(
            cx,
            rt,
            object,
            sign_out_over(
                backend.credentials_repo(),
                PlatformCredentialManagers::default(),
                Arc::new(NoSlots),
            ),
            setup_ports(SCRIPTED, setup.shared()),
        );
        cx.run_until_parked();
        pump(rt);
        cx.run_until_parked();
        detail
    }

    fn configured(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
    ) -> Entity<IntegrationDetail> {
        opened(
            cx,
            rt,
            &ShiftingActions::for_integration(SCRIPTED, "x"),
            true,
            ScriptedSetup::declaring(token_declaration()).storing(token_stored()),
        )
    }

    pub(super) fn open_settings(cx: &mut TestAppContext, detail: &Entity<IntegrationDetail>) {
        let shown = detail.clone();
        let (_, vcx) = open_under_root(cx, |_| shown.clone());
        vcx.update(|window, cx| {
            detail.update(cx, |detail, cx| {
                detail.on_header_action(HeaderAction::Settings, window, cx);
            });
        });
        vcx.run_until_parked();
    }

    fn setup_open(cx: &mut TestAppContext, detail: &Entity<IntegrationDetail>) -> bool {
        detail.read_with(cx, |detail, _| detail.sign_in.setup.is_some())
    }

    pub(super) fn emit_from_page(
        cx: &mut TestAppContext,
        detail: &Entity<IntegrationDetail>,
        emit: fn(&mut gpui::Context<crate::setup_page::SetupPage>),
    ) {
        let page = detail.read_with(cx, |detail, _| {
            detail.sign_in.setup.as_ref().map(|link| link.page.clone())
        });
        let Some(page) = page else {
            panic!("the setup page is not open");
        };
        page.update(cx, |_, cx| emit(cx));
        cx.run_until_parked();
    }

    #[rstest]
    #[case::required_secret_missing(StoredSetup::default(), true)]
    #[case::required_secret_stored(token_stored(), false)]
    fn opening_detail_opens_setup_only_when_unconfigured(
        #[case] stored: StoredSetup,
        #[case] expected: bool,
    ) {
        let mut cx = TestAppContext::single();
        let rt = runtime();
        let _enter = rt.enter();
        let detail = opened(
            &mut cx,
            &rt,
            &ShiftingActions::for_integration(SCRIPTED, "x"),
            false,
            ScriptedSetup::declaring(token_declaration()).storing(stored),
        );

        assert_eq!(setup_open(&mut cx, &detail), expected);
    }

    #[gpui::test]
    fn settings_header_action_opens_setup(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let detail = configured(cx, &rt);

        open_settings(cx, &detail);

        assert!(setup_open(cx, &detail));
    }

    #[gpui::test]
    fn closed_setup_returns_to_detail(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let detail = configured(cx, &rt);
        open_settings(cx, &detail);

        emit_from_page(cx, &detail, |cx| cx.emit(SetupPageEvent::Closed));

        assert!(!setup_open(cx, &detail));
    }

    #[gpui::test]
    fn committed_setup_closes_page(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let detail = configured(cx, &rt);
        open_settings(cx, &detail);

        emit_from_page(cx, &detail, |cx| cx.emit(SetupCommitted));

        assert!(!setup_open(cx, &detail));
    }

    #[gpui::test]
    fn committed_setup_is_announced_by_detail(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let detail = configured(cx, &rt);
        open_settings(cx, &detail);
        let announced = Rc::new(Cell::new(false));
        let seen = Rc::clone(&announced);
        let _subscription =
            cx.update(|cx| cx.subscribe(&detail, move |_, _: &SetupCommitted, _| seen.set(true)));

        emit_from_page(cx, &detail, |cx| cx.emit(SetupCommitted));

        assert!(announced.get());
    }

    #[gpui::test]
    fn disconnect_from_settings_asks_to_confirm(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let detail = configured(cx, &rt);
        open_settings(cx, &detail);

        emit_from_page(cx, &detail, |cx| {
            cx.emit(SetupPageEvent::DisconnectRequested)
        });

        assert!(detail.read_with(cx, |detail, _| {
            detail.modals.pending_disconnect.is_pending()
        }));
    }

    fn shown_settings(live: bool, header_disconnect: bool) -> Arc<LaidOutText> {
        shown_texts(move |cx| {
            let actions = ShiftingActions::for_integration(SCRIPTED, "x");
            if header_disconnect {
                actions.offer_header_action(HeaderAction::Disconnect);
            }
            let rt = runtime();
            let _enter = rt.enter();
            let detail = opened(
                cx,
                &rt,
                &actions,
                live,
                ScriptedSetup::declaring(token_declaration()).storing(token_stored()),
            );
            settle_until(cx, &rt, |cx| {
                detail.read_with(cx, |detail, _| detail.shown.header_actions.len())
                    == usize::from(header_disconnect)
            });
            open_settings(cx, &detail);
        })
    }

    #[rstest]
    #[case::live_without_header_disconnect(true, false, true)]
    #[case::header_offers_disconnect(true, true, false)]
    #[case::not_live(false, false, false)]
    fn settings_offer_disconnect_only_when_header_lacks_it(
        #[case] live: bool,
        #[case] header_disconnect: bool,
        #[case] offered: bool,
    ) {
        let texts = shown_settings(live, header_disconnect);

        crate::test_support::install_language(forge_storage::Language::En);
        assert_eq!(
            texts.shows(&forge_components::tr!(
                "integration_setup_disconnect_hint",
                service = SCRIPTED
            )),
            offered
        );
    }

    fn shown_header(setup_owner: &'static str) -> Arc<LaidOutText> {
        shown_texts(move |cx| {
            let actions = ShiftingActions::for_integration(SCRIPTED, "x");
            actions.offer_header_action(HeaderAction::Settings);
            let rt = runtime();
            let _enter = rt.enter();
            let (backend, _writes) = test_backend();
            let detail = open_detail_signing_in_with(
                cx,
                &rt,
                actions.object(),
                sign_out_over(
                    backend.credentials_repo(),
                    PlatformCredentialManagers::default(),
                    Arc::new(NoSlots),
                ),
                setup_ports(
                    setup_owner,
                    ScriptedSetup::declaring(token_declaration())
                        .storing(token_stored())
                        .shared(),
                ),
            );
            settle_until(cx, &rt, |cx| {
                detail.read_with(cx, |detail, _| detail.shown.header_actions.len()) == 1
            });
            let shown = detail.clone();
            let (_, vcx) = open_under_root(cx, |_| shown.clone());
            vcx.run_until_parked();
        })
    }

    #[rstest]
    #[case::setup_page_declared(SCRIPTED, true)]
    #[case::no_setup_page("other", false)]
    fn settings_header_action_shows_only_with_setup_page(
        #[case] setup_owner: &'static str,
        #[case] shown: bool,
    ) {
        let texts = shown_header(setup_owner);

        crate::test_support::install_language(forge_storage::Language::En);
        assert_eq!(
            texts.shows(&forge_components::tr!("widget_header_action_settings")),
            shown
        );
    }
}

mod breadcrumb {
    use std::sync::Arc;

    use forge_host::{PreConnectionPorts, declaration_of};
    use forge_integration_presence::test_support::hub_crumb_targets;
    use forge_types::IntegrationId;
    use forge_ui_base::Screen;
    use gpui::TestAppContext;

    use super::quick_action_bridge::{ShiftingActions, detail_services, open_detail_with};
    use super::{NoSlots, sign_out_over};
    use crate::integration_detail::IntegrationDetail;
    use crate::test_support::{open_under_root, runtime, shown_texts, test_backend};
    use forge_host::test_support::PlatformCredentialManagers;

    const INTEGRATION: &str = "obs";

    #[test]
    fn leaf_crumb_names_integration() {
        let shown = shown_texts(|cx| {
            let rt = runtime();
            let _enter = rt.enter();
            let actions = ShiftingActions::for_integration(INTEGRATION, "x");
            actions.name_hero("Studio");
            let (backend, _writes) = test_backend();
            let view = open_detail_with(cx, &rt, actions.object(), backend.credentials_repo());
            let (_, vcx) = open_under_root(cx, |_| view.clone());
            vcx.run_until_parked();
        });

        assert!(shown.shows("Discord"), "{:?}", shown.lines());
    }

    #[gpui::test]
    fn ancestor_crumb_opens_hub_on_integration_category(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let category = declaration_of(&IntegrationId::new(INTEGRATION))
            .expect("declared integration")
            .category;
        let (backend, _writes) = test_backend();
        let sign_out = sign_out_over(
            backend.credentials_repo(),
            PlatformCredentialManagers::default(),
            Arc::new(NoSlots),
        );
        let services = detail_services(&rt, sign_out, PreConnectionPorts::default(), None);
        let object = ShiftingActions::for_integration(INTEGRATION, "x").object();

        let targets = hub_crumb_targets(cx, Some(category), move |_, cx| {
            IntegrationDetail::new(object, services, cx)
        });

        assert_eq!(targets, vec![Screen::Integrations(Some(category))]);
    }
}
