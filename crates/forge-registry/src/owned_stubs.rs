#![expect(clippy::expect_used, reason = "test fixtures")]

use forge_types::{
    ArgStack, IntegrationId, PlatformId, SubActionConfig, SubActionTelemetry, TriggerConfig,
};

use crate::{
    EventFilter, FormField, KindPlatformContract, RegistryError, RunContext, StepCatalogEntry,
    SubActionCategory, SubActionRegistry, SubActionRunner, TriggerCatalogEntry, TriggerCategory,
    TriggerKindDescriptor, TriggerRegistry, TriggerVariables,
};

struct StubRunner(&'static str);

impl StepCatalogEntry for StubRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Chat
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
impl SubActionRunner for StubRunner {
    fn id(&self) -> &str {
        self.0
    }

    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }

    fn config_fields(&self) -> Vec<FormField> {
        Vec::new()
    }

    fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }

    async fn execute(
        &self,
        _: &SubActionConfig,
        _: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        unreachable!("ownership stubs are inspected, never run")
    }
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

    fn matches_trigger(&self, _: &TriggerConfig, _: &forge_events::Event) -> bool {
        true
    }

    fn variables(&self) -> Option<TriggerVariables> {
        None
    }
}

pub fn owned_sub_actions(owned: &[(&'static str, &'static str)]) -> SubActionRegistry {
    let mut registry = SubActionRegistry::new();
    for (kind, owner) in owned {
        registry
            .owned_by(IntegrationId::from_static(owner))
            .register(Box::new(StubRunner(kind)))
            .expect("every owned stub carries its own id");
    }
    registry
}

pub fn owned_triggers(owned: &[(&'static str, &'static str)]) -> TriggerRegistry {
    let mut registry = TriggerRegistry::new();
    for (kind, owner) in owned {
        registry
            .owned_by(IntegrationId::from_static(owner))
            .register(Box::new(StubTrigger(kind)))
            .expect("every owned stub carries its own id");
    }
    registry
}
