use forge_components::TextInput;
use gpui::Entity;

use crate::{AmountScale, ConfigField, TriggerFillForm};

pub fn unit_picker_key(scale: &AmountScale, key: &str) -> String {
    scale.unit_picker_key(key)
}

pub fn fill_name_field(form: &TriggerFillForm) -> Entity<TextInput> {
    form.name_field.clone()
}

pub fn fill_fields(form: &TriggerFillForm) -> &[ConfigField] {
    &form.fields
}

pub fn fill_saving(form: &TriggerFillForm) -> bool {
    form.saving
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use forge_events::Event;
    use forge_registry::{
        ChatTriggerFamily, EventFilter, FormField, KindPlatformContract, TriggerCatalogEntry,
        TriggerCategory, TriggerKindDescriptor, TriggerRegistry, TriggerVariables,
    };
    use forge_storage::Language;
    use forge_types::{PlatformId, TriggerConfig};

    pub(crate) use forge_host::test_support::{
        ReadFault, SettingWrite, TestBackend, alive_tasks, every_registry_entry, runtime,
        test_backend, within_hang_guard, writes_to,
    };
    pub(crate) use forge_ui_base::test_support::{FORMAT_ISOLATES, install_presentation};

    use crate::locale_fragment;

    const PUMP_HANG_GUARD: std::time::Duration = forge_test_support::HANG_GUARD;

    const PRODUCER_CATALOGS: [forge_types::MessageCatalog; 3] = [
        forge_registry::CONDITION_MESSAGES,
        forge_registry::CONFIG_MESSAGES,
        forge_engine::ENGINE_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [locale_fragment(lang), forge_ui_base::locale_fragment(lang)]
            .into_iter()
            .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
                Language::En => catalog.en_ftl,
                Language::Uk => catalog.uk_ftl,
            }))
            .collect()
    }

    pub(crate) fn install_language(lang: Language) {
        forge_components::install_thread_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
        );
    }

    pub(crate) fn message_in(lang: Language, key: &str) -> String {
        forge_components::resolve_in_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
            key,
        )
    }

    pub(crate) fn error_toasts(cx: &gpui::App) -> usize {
        cx.global::<forge_components::Toasts>()
            .items()
            .iter()
            .filter(|toast| toast.kind == forge_components::ToastKind::Error)
            .count()
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Declares {
        Nothing,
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
        pub(crate) fn with_contract(mut self, contract: KindPlatformContract) -> Self {
            self.contract = contract;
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

        #[must_use]
        pub(crate) fn in_chat_family(mut self, family: ChatTriggerFamily) -> Self {
            self.chat_family = Some(family);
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

        fn check_config(
            &self,
            config: &TriggerConfig,
        ) -> Result<(), forge_registry::ConfigProblem> {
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
            }
        }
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

    const QUIET_ROUNDS_TO_SETTLE: usize = 2;
    const UNDRIVEN_FENCE_WAIT: std::time::Duration = std::time::Duration::from_millis(20);

    pub(crate) fn settle_runtime_work(cx: &mut gpui::TestAppContext, rt: &tokio::runtime::Runtime) {
        settle_until_runtime_quiet(cx, rt, forge_host::test_support::run_until_tasks_park);
    }

    fn settle_until_runtime_quiet(
        cx: &mut gpui::TestAppContext,
        rt: &tokio::runtime::Runtime,
        run_tasks: fn(&tokio::runtime::Runtime),
    ) {
        let deadline = std::time::Instant::now() + PUMP_HANG_GUARD;
        let mut quiet_rounds = 0;
        let mut last_alive = usize::MAX;
        while quiet_rounds < QUIET_ROUNDS_TO_SETTLE {
            let stayed_idle = settle_one_runtime_round(cx, rt, run_tasks);
            let alive = alive_tasks(rt);
            quiet_rounds = if stayed_idle && alive == last_alive {
                quiet_rounds + 1
            } else {
                0
            };
            last_alive = alive;
            assert!(
                std::time::Instant::now() < deadline,
                "the runtime never went quiet"
            );
        }
    }

    fn settle_one_runtime_round(
        cx: &mut gpui::TestAppContext,
        rt: &tokio::runtime::Runtime,
        run_tasks: fn(&tokio::runtime::Runtime),
    ) -> bool {
        let gpui_was_idle = gpui_drained_without_work(cx);
        run_tasks(rt);
        let blocking_pool_was_idle = blocking_pool_drained_without_wakes(rt);
        run_tasks(rt);
        let gpui_stayed_idle = gpui_drained_without_work(cx);
        gpui_was_idle && blocking_pool_was_idle && gpui_stayed_idle
    }

    fn gpui_drained_without_work(cx: &mut gpui::TestAppContext) -> bool {
        let worked = cx.executor().tick();
        cx.run_until_parked();
        !worked
    }

    fn blocking_pool_drained_without_wakes(rt: &tokio::runtime::Runtime) -> bool {
        let (reached, fenced) = std::sync::mpsc::channel();
        let fence = rt.spawn_blocking(move || reached.send(()));
        if fenced.recv_timeout(UNDRIVEN_FENCE_WAIT).is_ok() {
            return rt.metrics().global_queue_depth() == 0;
        }
        let reached_fence = rt.block_on(within_hang_guard(fence)).expect("fence");
        assert!(reached_fence.is_ok(), "the fence lost its waiter");
        false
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
            listing: forge_platform_core::CollectionOutcome<
                Vec<forge_platform_core::CollectionItem>,
            >,
        ) -> Arc<Self> {
            Arc::new(Self {
                listing: Mutex::new(listing),
                held_listings: Mutex::default(),
                released_listings: AtomicUsize::new(0),
                lists: AtomicUsize::new(0),
                signal: forge_platform_core::CollectionRevisionSignal::new(),
            })
        }

        pub(crate) fn bump(&self) {
            self.signal.bump();
        }

        pub(crate) fn list_calls(&self) -> usize {
            self.lists.load(Ordering::SeqCst)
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
                collections: Some(
                    Arc::clone(self) as Arc<dyn forge_platform_core::BuiltinCollections>
                ),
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

    pub(crate) fn foreign_reward(id: &str, title: &str) -> forge_platform_core::CollectionItem {
        reward(
            id,
            title,
            forge_platform_core::CollectionItemAccess::ReadOnly {
                reason: forge_types::VerbatimText::new("created elsewhere").into(),
            },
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
        ) -> forge_platform_core::CollectionOutcome<Vec<forge_platform_core::CollectionItem>>
        {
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
}
