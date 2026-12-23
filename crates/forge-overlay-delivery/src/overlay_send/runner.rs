use async_trait::async_trait;
use forge_overlay::config::{DURATION_MAX_SECS, DURATION_MIN_SECS};
use forge_registry::OVERLAY_OPTIONS_KEY;
use forge_registry::{
    ConfigProblem, ConfigSpec, DynamicSelectField, FormRefinement, IntegerEditor, IntegerField,
    OptionalField, RunContext, StepCardDetail, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, ToggleField, TypedField, ValueBounds, card_text,
};
use forge_storage::{OverlayConfig, OverlayId};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::overlay_messages;
use crate::overlay_service::{
    OverlayDelivery, OverlayDispatch, OverlaySendOptions, OverlayServiceHandle,
};
use crate::overlay_shows::ShowEnd;
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};

const DURATION_KEY: &str = "duration_seconds";
const WAIT_KEY: &str = "wait_for_show";
const MILLIS_PER_SECOND: u64 = 1_000;

use forge_overlay::CONTENT_SCHEMA_KEY;

const TARGET: DynamicSelectField<String> =
    DynamicSelectField::new(OVERLAY_TARGET_KEY, "Overlay", OVERLAY_OPTIONS_KEY);

const DURATION: OptionalField<IntegerField> = OptionalField::shared(IntegerField {
    key: DURATION_KEY,
    label: "Override duration",
    editor: IntegerEditor::Slider { unit: "s" },
    default: DURATION_MIN_SECS,
    bounds: ValueBounds {
        min: Some(DURATION_MIN_SECS),
        max: Some(DURATION_MAX_SECS),
    },
});

const WAIT: ToggleField = ToggleField {
    key: WAIT_KEY,
    label: "Wait until the show ends",
    default: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&TARGET, &DURATION, &WAIT]);

struct SendConfig {
    target: String,
    duration_ms: Option<u64>,
    wait_for_show: bool,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<SendConfig, ConfigProblem> {
    Ok(SendConfig {
        target: TARGET.read(config, args)?,
        duration_ms: DURATION.read(config, args)?.and_then(|seconds| {
            u64::try_from(seconds)
                .ok()
                .map(|seconds| seconds.saturating_mul(MILLIS_PER_SECOND))
        }),
        wait_for_show: WAIT.read(config, args)?,
    })
}

pub(super) struct OverlaySendRunner {
    overlays: OverlayServiceHandle,
}

impl OverlaySendRunner {
    pub(super) fn new(overlays: OverlayServiceHandle) -> Self {
        Self { overlays }
    }

    async fn send(
        &self,
        config: &SubActionConfig,
        send: SendConfig,
        ctx: &RunContext<'_>,
    ) -> SubActionOutcome {
        let identity = send.target.as_str();
        let id = OverlayId::new(identity);
        let content = supplied_content(config);
        let options = OverlaySendOptions {
            duration_ms: send.duration_ms,
            caused_by: Some(ctx.parent_event_id),
        };
        let dispatch = if ctx.rehearsal().is_some() {
            self.overlays
                .preview_send(&id, &content, ctx.arg_stack, options)
                .await
        } else {
            self.overlays
                .send_to(&id, &content, ctx.arg_stack, options)
                .await
        };

        match dispatch {
            Ok(OverlayDispatch::Applied(delivery)) => delivered(identity, delivery),
            Ok(OverlayDispatch::Queued(ticket)) if send.wait_for_show => {
                show_outcome(identity, ticket.finished().await)
            }
            Ok(OverlayDispatch::Queued(_)) => SubActionOutcome::Success,
            Ok(OverlayDispatch::Withheld) => {
                SubActionOutcome::Skipped(overlay_messages::overlay_row_withheld().into())
            }
            Err(error) => {
                SubActionOutcome::Failed(overlay_messages::overlay_send_failed(error).into())
            }
        }
    }
}

fn delivered(identity: &str, delivery: OverlayDelivery) -> SubActionOutcome {
    if delivery == OverlayDelivery::NoPage {
        tracing::debug!(overlay = %identity, "overlay content had no page to reach");
    }
    SubActionOutcome::Success
}

fn show_outcome(identity: &str, end: ShowEnd) -> SubActionOutcome {
    match end {
        ShowEnd::Shown(delivery) => delivered(identity, delivery),
        ShowEnd::Cleared => {
            SubActionOutcome::Failed(overlay_messages::overlay_show_cleared().into())
        }
        ShowEnd::Withdrawn => {
            SubActionOutcome::Failed(overlay_messages::overlay_show_withdrawn().into())
        }
    }
}

impl StepCatalogEntry for OverlaySendRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Overlay
    }
    fn label(&self) -> &str {
        "Send to Overlay"
    }
    fn summary(&self) -> &str {
        "Send content to a browser-source overlay"
    }
    fn search_text(&self) -> &str {
        "overlay send show alert browser source display banner goal ticker"
    }
    fn icon_name(&self) -> &str {
        "layout"
    }

    fn card_detail(&self, config: &SubActionConfig) -> Option<StepCardDetail> {
        Some(StepCardDetail::OptionLabel {
            options_key: OVERLAY_OPTIONS_KEY,
            value: card_text(config, OVERLAY_TARGET_KEY)
                .unwrap_or_default()
                .to_owned(),
        })
    }
}

#[async_trait]
impl SubActionRunner for OverlaySendRunner {
    fn id(&self) -> &str {
        OVERLAY_SEND_KIND_ID
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn config_refinement(&self) -> Option<FormRefinement> {
        Some(FormRefinement {
            selector_key: OVERLAY_TARGET_KEY,
            schema_key: CONTENT_SCHEMA_KEY,
        })
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, OVERLAY_SEND_KIND_ID);
        let send = match read_config(config, ctx.arg_stack) {
            Ok(send) => send,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let outcome = self.send(config, send, ctx).await;
        (timer.finish(outcome), None)
    }
}

fn supplied_content(config: &SubActionConfig) -> OverlayConfig {
    config
        .iter()
        .filter(|(key, _)| ![OVERLAY_TARGET_KEY, DURATION_KEY, WAIT_KEY].contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}
