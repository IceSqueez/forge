use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigProblem, ConfigReason, ConfigSpec, DurationBounds, DurationField,
    Interpolation, RunContext, StepCatalogEntry, StepExposure, StepTimer, SubActionCategory,
    SubActionRunner, TextEditor, TextField, TypedField, ValueBounds,
};
use forge_registry::{DesktopNotice, NotifyPort, NotifyUrgency};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry, Variant};

use crate::step_messages;

const TIMEOUT_MIN_MS: i64 = 1000;
const TIMEOUT_MAX_MS: i64 = 60000;
const DEFAULT_TIMEOUT_MS: i64 = 5000;
const MIN_TITLE_CHARS: usize = 1;
const MAX_TITLE_CHARS: usize = 100;

const TITLE: TextField = TextField {
    key: "title",
    label: "Title",
    editor: TextEditor::Line {
        placeholder: "Stream starting",
    },
    default: "",
    required: false,
};

const BODY: TextField = TextField {
    key: "body",
    label: "Body",
    editor: TextEditor::Area,
    default: "",
    required: false,
};

const URGENCY: ChoiceField<NotifyUrgency> = ChoiceField {
    key: "urgency",
    label: "Urgency (Linux only)",
    default: NotifyUrgency::Normal,
};

const ICON_PATH: TextField = TextField {
    key: "icon_path",
    label: "Icon Path",
    editor: TextEditor::Line {
        placeholder: "/path/to/icon.png",
    },
    default: "",
    required: false,
};

const TIMEOUT: DurationField = DurationField {
    key: "timeout_ms",
    label: "Timeout",
    default: DEFAULT_TIMEOUT_MS,
    bounds: DurationBounds::in_millis(TIMEOUT_MIN_MS, TIMEOUT_MAX_MS),
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TITLE, &BODY, &URGENCY, &ICON_PATH, &TIMEOUT]);

fn title_length(config: &SubActionConfig) -> Result<(), ConfigProblem> {
    let title_chars = config
        .get(TITLE.key)
        .and_then(Variant::as_str)
        .map_or(0, |title| title.chars().count());
    if (MIN_TITLE_CHARS..=MAX_TITLE_CHARS).contains(&title_chars) {
        Ok(())
    } else {
        Err(ConfigProblem::field(
            TITLE.key,
            ConfigReason::LengthOutOfRange(ValueBounds::between(MIN_TITLE_CHARS, MAX_TITLE_CHARS)),
        ))
    }
}

fn read_notice(config: &SubActionConfig, args: &ArgStack) -> Result<DesktopNotice, ConfigProblem> {
    let timeout = TIMEOUT.read(config, args)?;
    let title = TITLE.read(config, args)?;
    if title.trim().is_empty() {
        return Err(ConfigProblem::field(
            TITLE.key,
            ConfigReason::LengthOutOfRange(ValueBounds::between(MIN_TITLE_CHARS, MAX_TITLE_CHARS)),
        ));
    }
    Ok(DesktopNotice {
        title: title.chars().take(MAX_TITLE_CHARS).collect(),
        body: BODY.read(config, args)?,
        urgency: URGENCY.read(config, args)?,
        icon_path: Some(ICON_PATH.read(config, args)?).filter(|path| !path.is_empty()),
        timeout_ms: u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
    })
}

pub(crate) struct CoreNotifyShowRunner {
    notify: Arc<dyn NotifyPort>,
}

impl CoreNotifyShowRunner {
    pub(crate) fn new(notify: Arc<dyn NotifyPort>) -> Self {
        Self { notify }
    }
}

impl StepCatalogEntry for CoreNotifyShowRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }

    fn exposure(&self) -> StepExposure {
        StepExposure::Contained
    }
    fn label(&self) -> &str {
        "Show Desktop Notification"
    }
    fn summary(&self) -> &str {
        "Show an OS-level notification"
    }
    fn search_text(&self) -> &str {
        "notification notify desktop toast popup os alert"
    }
    fn icon_name(&self) -> &str {
        "bell"
    }
}

#[async_trait]
impl SubActionRunner for CoreNotifyShowRunner {
    fn id(&self) -> &str {
        "core.notify.show"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        _interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        title_length(config)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let notice = match read_notice(config, ctx.arg_stack) {
            Ok(notice) => notice,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let notify = Arc::clone(&self.notify);
        let outcome = match tokio::task::spawn_blocking(move || notify.show(notice)).await {
            Ok(Ok(())) => SubActionOutcome::Success,
            Ok(Err(e)) => SubActionOutcome::Failed(step_messages::system_service_failed(e).into()),
            Err(e) => SubActionOutcome::Failed(step_messages::task_failed(e).into()),
        };

        (timer.finish(outcome), None)
    }
}
