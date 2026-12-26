use forge_platform_core::IntegrationCategory;
use forge_ui_base::test_support::install_presentation;
use forge_ui_base::{NavRequested, Screen};
use gpui::{AppContext as _, Context, Entity, EventEmitter, Render, TestAppContext, Window};

use crate::hub_crumb::hub_crumb_id;

const CRUMB_WINDOW_W: f32 = 1000.0;
const CRUMB_WINDOW_H: f32 = 700.0;

struct NavLog {
    screens: Vec<Screen>,
    _sub: gpui::Subscription,
}

fn nav_log<V: EventEmitter<NavRequested>>(view: &Entity<V>, cx: &mut gpui::App) -> Entity<NavLog> {
    cx.new(|cx| NavLog {
        screens: Vec::new(),
        _sub: cx.subscribe(view, |log: &mut NavLog, _, event: &NavRequested, _| {
            log.screens.push(event.0.clone());
        }),
    })
}

#[expect(clippy::panic, reason = "a missing selector fails the test loudly")]
pub(crate) fn click_selector(vcx: &mut gpui::VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing painted the selector {selector}"));
    vcx.simulate_click(bounds.center(), gpui::Modifiers::none());
}

pub fn hub_crumb_targets<V>(
    cx: &mut TestAppContext,
    category: Option<IntegrationCategory>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Vec<Screen>
where
    V: Render + EventEmitter<NavRequested>,
{
    install_presentation(cx);
    let (view, vcx) = cx.add_window_view(build);
    let log = vcx.update(|_, cx| nav_log(&view, cx));
    vcx.simulate_resize(gpui::size(
        gpui::px(CRUMB_WINDOW_W),
        gpui::px(CRUMB_WINDOW_H),
    ));
    vcx.run_until_parked();
    click_selector(vcx, hub_crumb_id(category).leak());
    log.read_with(vcx, |log, _| log.screens.clone())
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use std::sync::Arc;

    use forge_host::integrations::BuiltinObject;
    use forge_integration_lifecycle::{
        IntegrationFactory, IntegrationGate, IntegrationStartError, IntegrationSupervisor,
        LifecycleStates, RunningIntegration, StartFailureCategory,
    };
    use forge_registry::{
        EventFilter, FormField, KindPlatformContract, SubActionRegistry, TriggerCatalogEntry,
        TriggerCategory, TriggerKindDescriptor, TriggerRegistry, TriggerVariables,
    };
    use forge_storage::{DataProvider, Language, SettingsRepo, StorageError};
    use forge_types::{
        Action, ActionId, IntegrationId, MessageRef, PlatformId, SubActionStep, TriggerConfig,
        TriggerInstance, TriggerInstanceId, UpstreamDetail,
    };
    use gpui::{AppContext as _, Entity, TestAppContext};

    use crate::integration_lifecycle::IntegrationLifecycle;
    use crate::integration_switch::IntegrationSwitch;
    use crate::locale_fragment;

    pub(crate) use forge_host::test_support::{
        SettingWrite, pump, runtime, sandboxed_provider, test_backend,
    };

    pub(crate) fn install_language(lang: Language) {
        let catalog = forge_ui_base::catalog_language(lang);
        forge_components::install_thread_language(
            catalog,
            &[locale_fragment(lang), forge_ui_base::locale_fragment(lang)],
        );
    }

    pub(crate) fn declared(id: &'static str) -> forge_platform_core::IntegrationDeclaration {
        forge_host::integration_catalog::declaration_of(&IntegrationId::from_static(id))
            .expect("the host declares every built-in integration")
    }

    pub(crate) fn start_failure(detail: &str) -> IntegrationStartError {
        IntegrationStartError::new(
            StartFailureCategory::Internal,
            MessageRef::upstream_failure(UpstreamDetail::from_redacted(detail)),
        )
    }

    pub(crate) fn error_toasts(cx: &gpui::App) -> usize {
        cx.global::<forge_components::Toasts>()
            .items()
            .iter()
            .filter(|toast| toast.kind == forge_components::ToastKind::Error)
            .count()
    }

    pub(crate) fn settle_until(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        mut reached: impl FnMut(&mut TestAppContext) -> bool,
    ) {
        let deadline = std::time::Instant::now() + forge_test_support::HANG_GUARD;
        loop {
            cx.run_until_parked();
            if reached(cx) {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the awaited state never arrived"
            );
            pump(rt);
        }
    }

    struct IdleFactory(IntegrationId);

    #[async_trait::async_trait]
    impl IntegrationFactory<BuiltinObject> for IdleFactory {
        fn id(&self) -> IntegrationId {
            self.0.clone()
        }

        async fn is_configured(&self) -> Result<bool, StorageError> {
            Ok(true)
        }

        async fn start(&self) -> Result<RunningIntegration<BuiltinObject>, IntegrationStartError> {
            Ok(RunningIntegration::idle())
        }
    }

    pub(crate) fn idle_supervisor(
        rt: &tokio::runtime::Runtime,
        settings: Arc<dyn SettingsRepo>,
        ids: &[IntegrationId],
    ) -> IntegrationSupervisor<BuiltinObject> {
        let _entered = rt.enter();
        IntegrationSupervisor::launch(
            ids.iter()
                .map(|id| {
                    Arc::new(IdleFactory(id.clone())) as Arc<dyn IntegrationFactory<BuiltinObject>>
                })
                .collect(),
            settings,
            IntegrationGate::new(),
            Arc::new(forge_host::integrations::BuiltinRegistry::default()),
            forge_audience_state::spawn_live_viewer_aggregator(&forge_net::TaskOwner::new()),
        )
    }

    pub(crate) fn lifecycle_switch(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        initial: LifecycleStates,
    ) -> (Entity<IntegrationLifecycle>, IntegrationSwitch) {
        let (settings, _writes) = test_backend();
        let supervisor = idle_supervisor(rt, settings.settings_repo(), &[]);
        cx.update(|cx| {
            let lifecycle = cx.new(|_| IntegrationLifecycle::new(initial));
            let switch = IntegrationSwitch::new(lifecycle.clone(), supervisor);
            (lifecycle, switch)
        })
    }

    pub(crate) fn switch_lifecycle(
        cx: &mut TestAppContext,
        lifecycle: &Entity<IntegrationLifecycle>,
        states: LifecycleStates,
    ) {
        lifecycle.update(cx, |lifecycle, cx| {
            lifecycle.replace(states);
            cx.notify();
        });
        cx.run_until_parked();
    }

    pub(crate) fn step(kind_id: &str, enabled: bool) -> SubActionStep {
        SubActionStep {
            kind_id: kind_id.to_owned(),
            config: forge_types::SubActionConfig::new(),
            enabled,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    }

    async fn default_queue(backend: &Arc<dyn DataProvider>) -> forge_types::QueueId {
        backend
            .queue_repo()
            .get(forge_types::DEFAULT_QUEUE_ID)
            .await
            .unwrap()
            .expect("migrations seed the default queue")
            .id
    }

    pub(crate) async fn seed_action(
        backend: &Arc<dyn DataProvider>,
        name: &str,
        steps: Vec<SubActionStep>,
    ) -> ActionId {
        let action = Action {
            id: ActionId::new(),
            name: name.to_owned(),
            group: None,
            queue_id: default_queue(backend).await,
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: forge_types::ExecutionMode::Sequential,
            description: None,
            sub_actions: steps,
        };
        backend.action_repo().save(&action).await.unwrap();
        action.id
    }

    pub(crate) async fn seed_trigger(
        backend: &Arc<dyn DataProvider>,
        kind_id: &str,
    ) -> TriggerInstanceId {
        let instance = TriggerInstance::new_user_defined(kind_id, kind_id, TriggerConfig::new());
        backend
            .trigger_instance_repo()
            .save(&instance)
            .await
            .unwrap();
        instance.id
    }

    pub(crate) async fn link(
        backend: &Arc<dyn DataProvider>,
        action: ActionId,
        trigger: TriggerInstanceId,
    ) {
        backend
            .trigger_instance_repo()
            .link_action(action, trigger)
            .await
            .unwrap();
    }

    struct StubRunner(&'static str);

    impl forge_registry::StepCatalogEntry for StubRunner {
        fn category(&self) -> forge_registry::SubActionCategory {
            forge_registry::SubActionCategory::Chat
        }
        fn label(&self) -> &str {
            self.0
        }
        fn summary(&self) -> &str {
            self.0
        }
        fn search_text(&self) -> &str {
            self.0
        }
        fn icon_name(&self) -> &str {
            "bolt"
        }
    }

    #[async_trait::async_trait]
    impl forge_registry::SubActionRunner for StubRunner {
        fn id(&self) -> &str {
            self.0
        }

        fn default_config(&self) -> forge_types::SubActionConfig {
            forge_types::SubActionConfig::new()
        }

        fn config_fields(&self) -> Vec<FormField> {
            Vec::new()
        }

        fn validate_config(
            &self,
            _: &forge_types::SubActionConfig,
        ) -> Result<(), forge_registry::RegistryError> {
            Ok(())
        }

        async fn execute(
            &self,
            _: &forge_types::SubActionConfig,
            _: &forge_registry::RunContext<'_>,
        ) -> (
            forge_types::SubActionTelemetry,
            Option<forge_types::ArgStack>,
        ) {
            unreachable!("stub steps are inspected, never run")
        }
    }

    pub(crate) fn owned_sub_actions(owned: &[(&'static str, &'static str)]) -> SubActionRegistry {
        let mut registry = SubActionRegistry::new();
        for (kind, owner) in owned {
            registry
                .owned_by(IntegrationId::from_static(owner))
                .register(Box::new(StubRunner(kind)))
                .expect("every owned stub carries its own id");
        }
        registry
    }

    struct StubTrigger(&'static str);

    impl TriggerCatalogEntry for StubTrigger {
        fn category(&self) -> TriggerCategory {
            TriggerCategory::Chat
        }

        fn label(&self) -> &str {
            self.0
        }

        fn summary(&self) -> &str {
            self.0
        }

        fn search_text(&self) -> &str {
            self.0
        }

        fn icon_name(&self) -> &str {
            "bell"
        }
    }

    impl TriggerKindDescriptor for StubTrigger {
        fn id(&self) -> &str {
            self.0
        }

        fn platform_contract(&self) -> KindPlatformContract {
            KindPlatformContract::PlatformSpecific(PlatformId::Twitch)
        }

        fn default_config(&self) -> TriggerConfig {
            TriggerConfig::new()
        }

        fn config_fields(&self) -> Vec<FormField> {
            Vec::new()
        }

        fn event_filter(&self) -> EventFilter {
            EventFilter {
                source: None,
                kind_prefix: None,
            }
        }

        fn matches_trigger(&self, _config: &TriggerConfig, _event: &forge_events::Event) -> bool {
            true
        }

        fn variables(&self) -> Option<TriggerVariables> {
            None
        }
    }

    pub(crate) fn owned_triggers(owned: &[(&'static str, &'static str)]) -> TriggerRegistry {
        let mut registry = TriggerRegistry::new();
        for (kind, owner) in owned {
            registry
                .owned_by(IntegrationId::from_static(owner))
                .register(Box::new(StubTrigger(kind)))
                .expect("every owned stub carries its own id");
        }
        registry
    }
}
