use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, ListedChoiceField, ProducedVariable, RegistryError, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionIo, SubActionRegistry,
    SubActionRunner, TextEditor, TextField, TypedField, VariableField,
};
use forge_types::{
    ArgStack, LATEST_DONATION_SLOT, LatestScope, LatestValueReader, SubActionConfig,
    SubActionTelemetry, Variant, VariantKind,
};

use crate::overlays::latest::slots::latest_slot_ids;

pub(crate) const LATEST_GET_SUB_ACTION: &str = "core.latest.get";

const INTO_VAR_KEY: &str = "into_var";
const DEFAULT_INTO_VAR: &str = "latest";

const SLOT: ListedChoiceField = ListedChoiceField {
    key: "slot",
    label: "Slot",
    default: LATEST_DONATION_SLOT,
    options: latest_slot_ids,
};

const PLATFORM: TextField = TextField {
    key: "platform",
    label: "Platform or service (empty = most recent of all)",
    editor: TextEditor::Line { placeholder: "" },
    default: "",
    required: false,
};

const INTO_VAR: VariableField = VariableField {
    key: INTO_VAR_KEY,
    label: "Output Variable",
    placeholder: DEFAULT_INTO_VAR,
    default: DEFAULT_INTO_VAR,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SLOT, &PLATFORM, &INTO_VAR]);

struct LatestRead {
    slot: &'static str,
    platform: String,
    into_var: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<LatestRead, ConfigProblem> {
    Ok(LatestRead {
        slot: SLOT.read(config, args)?,
        platform: PLATFORM.read(config, args)?,
        into_var: INTO_VAR.read(config, args)?,
    })
}

pub(crate) struct LatestGetRunner {
    values: Arc<dyn LatestValueReader>,
}

impl LatestGetRunner {
    pub(crate) fn new(values: Arc<dyn LatestValueReader>) -> Self {
        Self { values }
    }
}

impl StepCatalogEntry for LatestGetRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Globals
    }
    fn label(&self) -> &str {
        "Get Latest Value"
    }
    fn summary(&self) -> &str {
        "Read the latest recorded value of a widget slot (such as the last donation) into an argument"
    }
    fn search_text(&self) -> &str {
        "latest last donation tip cheer bits super chat now playing widget read"
    }
    fn icon_name(&self) -> &str {
        "database-import"
    }
}

#[async_trait]
impl SubActionRunner for LatestGetRunner {
    fn id(&self) -> &str {
        LATEST_GET_SUB_ACTION
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        SubActionIo {
            produces: vec![ProducedVariable {
                output_name_key: INTO_VAR_KEY.to_owned(),
                kind: Some(VariantKind::Object),
                label: "Latest value".to_owned(),
            }],
            ..SubActionIo::default()
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, LATEST_GET_SUB_ACTION);
        let LatestRead {
            slot,
            platform,
            into_var,
        } = match read_config(config, ctx.arg_stack) {
            Ok(read) => read,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let value = self
            .values
            .latest(slot, LatestScope::from_platform_filter(&platform))
            .map(|value| value.to_variant())
            .unwrap_or_else(|| Variant::Object(BTreeMap::new()));
        let stack = ctx.arg_stack.clone().set(into_var, value);
        (timer.success(), Some(stack))
    }
}

pub fn register_latest_sub_actions(
    registry: &mut SubActionRegistry,
    values: Arc<dyn LatestValueReader>,
) -> Result<(), RegistryError> {
    registry.register(Box::new(LatestGetRunner::new(values)))
}
