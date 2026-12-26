use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, SubActionCategory, SubActionIo,
    SubActionRunner,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

pub(crate) struct StubStep {
    id: &'static str,
    fields: Vec<FormField>,
    io: SubActionIo,
}

impl StubStep {
    pub(crate) fn declaring(id: &'static str, fields: Vec<FormField>) -> Self {
        Self {
            id,
            fields,
            io: SubActionIo::default(),
        }
    }

    pub(crate) fn producing(self, io: SubActionIo) -> Self {
        Self { io, ..self }
    }
}

impl StepCatalogEntry for StubStep {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        self.id
    }
    fn summary(&self) -> &str {
        self.id
    }
    fn search_text(&self) -> &str {
        self.id
    }
    fn icon_name(&self) -> &str {
        "bolt"
    }
}

#[async_trait::async_trait]
impl SubActionRunner for StubStep {
    fn id(&self) -> &str {
        self.id
    }

    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }

    fn config_fields(&self) -> Vec<FormField> {
        self.fields.clone()
    }

    fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }

    fn scope_io(&self) -> SubActionIo {
        self.io.clone()
    }

    async fn execute(
        &self,
        _: &SubActionConfig,
        _: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        unreachable!("the actions screen never runs a step")
    }
}
