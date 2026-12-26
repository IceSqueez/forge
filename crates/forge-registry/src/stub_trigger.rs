#![expect(clippy::expect_used, reason = "test fixtures")]

use forge_events::{Event, EventSource};
use forge_types::{PlatformId, TriggerConfig, Variant};

use crate::{
    ActorBlock, ActorIdentity, ActorRole, ChatTriggerFamily, ConfigProblem, ConfigReason,
    EventFilter, EventRole, FormField, KindPlatformContract, LoginSlot, TriggerCatalogEntry,
    TriggerCategory, TriggerKindDescriptor, TriggerRegistry, TriggerVariables,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Declares {
    Nothing,
    AnEmptyList,
    APrincipal,
}

pub struct StubTrigger {
    id: String,
    label: String,
    category: TriggerCategory,
    declares: Declares,
    fields: Vec<FormField>,
    defaults: TriggerConfig,
    chat_family: Option<ChatTriggerFamily>,
    contract: KindPlatformContract,
    filter_source: Option<EventSource>,
    filter_prefix: Option<String>,
    role: Option<EventRole>,
    refused: Option<(&'static str, &'static str)>,
}

impl StubTrigger {
    pub fn new(id: &str, label: &str, category: TriggerCategory, declares: Declares) -> Self {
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
    pub fn refusing(mut self, key: &'static str, value: &'static str) -> Self {
        self.refused = Some((key, value));
        self
    }

    #[must_use]
    pub fn listening_to(mut self, source: Option<EventSource>, prefix: &str) -> Self {
        self.filter_source = source;
        self.filter_prefix = Some(prefix.to_owned());
        self
    }

    #[must_use]
    pub fn with_role(mut self, role: EventRole) -> Self {
        self.role = Some(role);
        self
    }

    #[must_use]
    pub fn with_contract(mut self, contract: KindPlatformContract) -> Self {
        self.contract = contract;
        self
    }

    #[must_use]
    pub fn with_fields(mut self, fields: Vec<FormField>) -> Self {
        self.fields = fields;
        self
    }

    #[must_use]
    pub fn with_defaults(mut self, defaults: TriggerConfig) -> Self {
        self.defaults = defaults;
        self
    }

    #[must_use]
    pub fn in_chat_family(mut self, family: ChatTriggerFamily) -> Self {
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

    fn check_config(&self, config: &TriggerConfig) -> Result<(), ConfigProblem> {
        match self.refused {
            Some((key, value)) if config.get(key).and_then(Variant::as_str) == Some(value) => {
                Err(ConfigProblem::field(key, ConfigReason::Required))
            }
            _ => Ok(()),
        }
    }

    fn chat_trigger_family(&self) -> Option<ChatTriggerFamily> {
        self.chat_family
    }

    fn event_role(&self) -> Option<EventRole> {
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

pub fn trigger_registry(stubs: Vec<StubTrigger>) -> TriggerRegistry {
    let mut registry = TriggerRegistry::new();
    for stub in stubs {
        registry
            .register(Box::new(stub))
            .expect("every stub carries its own id");
    }
    registry
}
