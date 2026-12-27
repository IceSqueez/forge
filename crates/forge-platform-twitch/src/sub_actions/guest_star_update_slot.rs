use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ChoiceField, ConfigProblem, ConfigSpec, IntegerEditor, IntegerField, OptionalField, RunContext,
    StepCatalogEntry, StepTimer, SubActionCategory, SubActionRunner, TypedField, ValueBounds,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use super::fields::{ModeToggle, mode_toggle};
use super::guest_star::{SESSION_ID, SLOT_ID};
use crate::account::identity::SelfIdentity;
use crate::helix::{HelixMethod, HelixRequest, HelixTransport};
use crate::step_failure;
use crate::vocabulary::{config_keys, sub_action_ids};

const VOLUME_MIN: i64 = 0;
const VOLUME_MAX: i64 = 100;

const AUDIO_ENABLED: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::AUDIO_ENABLED, "Audio Enabled");
const VIDEO_ENABLED: ChoiceField<ModeToggle> =
    mode_toggle(config_keys::VIDEO_ENABLED, "Video Enabled");
const VOLUME: OptionalField<IntegerField> = OptionalField::shared(IntegerField {
    key: config_keys::VOLUME,
    label: "Volume (0-100)",
    editor: IntegerEditor::Number,
    default: VOLUME_MIN,
    bounds: ValueBounds {
        min: Some(VOLUME_MIN),
        max: Some(VOLUME_MAX),
    },
});

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &SESSION_ID,
    &SLOT_ID,
    &AUDIO_ENABLED,
    &VIDEO_ENABLED,
    &VOLUME,
]);

struct SlotSettings {
    session_id: String,
    slot_id: String,
    audio_enabled: ModeToggle,
    video_enabled: ModeToggle,
    volume: Option<i64>,
}

impl SlotSettings {
    fn read(config: &SubActionConfig, args: &ArgStack) -> Result<Self, ConfigProblem> {
        Ok(Self {
            session_id: SESSION_ID.read(config, args)?,
            slot_id: SLOT_ID.read(config, args)?,
            audio_enabled: AUDIO_ENABLED.read(config, args)?,
            video_enabled: VIDEO_ENABLED.read(config, args)?,
            volume: VOLUME.read(config, args)?,
        })
    }

    fn body(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut body = serde_json::Map::new();
        if let Some(on) = self.audio_enabled.applied() {
            body.insert("is_audio_enabled".to_owned(), on.into());
        }
        if let Some(on) = self.video_enabled.applied() {
            body.insert("is_video_enabled".to_owned(), on.into());
        }
        if let Some(volume) = self.volume {
            body.insert("volume".to_owned(), volume.into());
        }
        body
    }
}

pub(crate) struct GuestStarUpdateSlotRunner {
    transport: Arc<dyn HelixTransport>,
    identity: Arc<SelfIdentity>,
}

impl GuestStarUpdateSlotRunner {
    pub(crate) fn new(transport: Arc<dyn HelixTransport>, identity: Arc<SelfIdentity>) -> Self {
        Self {
            transport,
            identity,
        }
    }

    async fn apply(&self, settings: &SlotSettings) -> SubActionOutcome {
        let user_id = match self.identity.user_id().await {
            Ok(id) => id,
            Err(e) => {
                return step_failure::failed(&e);
            }
        };
        let body = settings.body();
        if body.is_empty() {
            return SubActionOutcome::Success;
        }
        let request = HelixRequest::new(HelixMethod::Patch, "/helix/guest_star/slot_settings")
            .query("broadcaster_id", user_id.clone())
            .query("moderator_id", user_id)
            .query("session_id", settings.session_id.clone())
            .query("slot_id", settings.slot_id.clone())
            .body(serde_json::Value::Object(body));
        match self.transport.execute(request).await {
            Ok(_) => SubActionOutcome::Success,
            Err(e) => step_failure::failed(&e),
        }
    }
}

impl StepCatalogEntry for GuestStarUpdateSlotRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Update Guest Star Slot Settings"
    }
    fn summary(&self) -> &str {
        "Updates audio, video, or volume settings for a slot in the active Guest Star session."
    }
    fn search_text(&self) -> &str {
        "twitch guest star slot audio video volume settings update collab session"
    }
    fn icon_name(&self) -> &str {
        "adjustments"
    }
}

#[async_trait]
impl SubActionRunner for GuestStarUpdateSlotRunner {
    fn id(&self) -> &str {
        sub_action_ids::GUEST_STAR_UPDATE_SLOT
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let settings = match SlotSettings::read(config, ctx.arg_stack) {
            Ok(settings) => settings,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(self.apply(&settings).await), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str = "on";
    const OFF: &str = "off";
    const UNCHANGED: &str = "unchanged";

    use crate::error::TwitchError;
    use crate::test_support::{MockTransport, SELF_USER_ID, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    fn runner_with(
        response: Result<serde_json::Value, TwitchError>,
    ) -> (Arc<MockTransport>, GuestStarUpdateSlotRunner) {
        crate::test_support::runner_with(vec![response], GuestStarUpdateSlotRunner::new)
    }

    fn cfg(edits: &[(&str, Variant)]) -> SubActionConfig {
        let mut c = BTreeMap::from([
            ("session_id".to_owned(), select("SESSION-7")),
            ("slot_id".to_owned(), select("2")),
        ]);
        for (k, v) in edits {
            c.insert((*k).to_owned(), v.clone());
        }
        c
    }

    fn select(v: &str) -> Variant {
        Variant::String(v.to_owned())
    }

    mod execute {
        use super::*;

        #[tokio::test]
        async fn patches_opted_settings_of_session_slot() {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));
            let config = cfg(&[
                ("audio_enabled", select(ON)),
                ("video_enabled", select(OFF)),
                ("volume", Variant::Int(50)),
            ]);

            let (telemetry, out) = runner.execute(&config, &make_ctx(&ArgStack::new())).await;

            assert_eq!(
                (telemetry.outcome, out.is_none()),
                (SubActionOutcome::Success, true)
            );
            let request = transport.request(0);
            let mut query = request.query.clone();
            query.sort();
            assert_eq!(
                (request.method, request.path, query, request.body),
                (
                    HelixMethod::Patch,
                    "/helix/guest_star/slot_settings",
                    vec![
                        ("broadcaster_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("moderator_id".to_owned(), SELF_USER_ID.to_owned()),
                        ("session_id".to_owned(), "SESSION-7".to_owned()),
                        ("slot_id".to_owned(), "2".to_owned()),
                    ],
                    Some(serde_json::json!({
                        "is_audio_enabled": true,
                        "is_video_enabled": false,
                        "volume": 50,
                    }))
                )
            );
        }

        #[rstest]
        #[case::audio(
            cfg(&[
                ("audio_enabled", select(ON)),
                ("video_enabled", select(UNCHANGED)),
                ("volume", select("")),
            ]),
            serde_json::json!({ "is_audio_enabled": true })
        )]
        #[case::typed_volume(cfg(&[("volume", select("33"))]), serde_json::json!({ "volume": 33 }))]
        #[tokio::test]
        async fn sends_only_opted_fields(
            #[case] config: SubActionConfig,
            #[case] expected: serde_json::Value,
        ) {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            runner.execute(&config, &make_ctx(&ArgStack::new())).await;

            assert_eq!(transport.request(0).body, Some(expected));
        }

        #[rstest]
        #[case::unchanged_toggles(cfg(&[
            ("audio_enabled", select(UNCHANGED)),
            ("video_enabled", select(UNCHANGED)),
        ]))]
        #[case::blank_volume(cfg(&[("volume", select(""))]))]
        #[tokio::test]
        async fn succeeds_without_request_when_nothing_opted(#[case] config: SubActionConfig) {
            let (transport, runner) = runner_with(Ok(serde_json::Value::Null));

            let (telemetry, _) = runner.execute(&config, &make_ctx(&ArgStack::new())).await;

            assert_eq!(
                (telemetry.outcome, transport.call_count()),
                (SubActionOutcome::Success, 0)
            );
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        #[case::no_edits(cfg(&[]), true)]
        #[case::volume_at_minimum(cfg(&[("volume", Variant::Int(VOLUME_MIN))]), true)]
        #[case::volume_at_maximum(cfg(&[("volume", Variant::Int(VOLUME_MAX))]), true)]
        #[case::volume_below_minimum(cfg(&[("volume", Variant::Int(VOLUME_MIN - 1))]), false)]
        #[case::volume_above_maximum(cfg(&[("volume", Variant::Int(VOLUME_MAX + 1))]), false)]
        #[case::toggle_outside_choices(cfg(&[("audio_enabled", select("maybe"))]), false)]
        fn accepts_config(#[case] config: SubActionConfig, #[case] accepted: bool) {
            let (_transport, runner) = runner_with(Ok(serde_json::Value::Null));

            assert_eq!(runner.validate_config(&config).is_ok(), accepted);
        }
    }
}
