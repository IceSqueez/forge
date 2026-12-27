#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use forge_events::test_support::NullPublisher;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, FormField, RegistryError, RunContext, SubActionRegistry,
    SubActionRunner, ValueBounds,
};
use forge_soundboard::{
    PlaySoundRunner, SetMasterVolumeRunner, SoundboardControl, SoundboardError,
    StopAllSoundsRunner, StopSoundRunner, register_soundboard_sub_actions,
};
use forge_types::{
    ArgStack, ClipId, EventId, MessageCode, MessageRef, OutputDevice, SubActionConfig,
    SubActionOutcome, UpstreamDetail, Variant,
};
use rstest::rstest;

const PLAY: &str = "soundboard.sound.play";
const STOP: &str = "soundboard.sound.stop";
const STOP_ALL: &str = "soundboard.sound.stop_all";
const SET_MASTER_VOLUME: &str = "soundboard.volume.set_master";
const CLIP_OPTIONS: &str = "soundboard.clip_ids";
const CONTROL_FAILURE: &str = "output device vanished";
const GAIN_TOLERANCE: f32 = 1e-4;

#[derive(Debug, Clone, PartialEq)]
enum ControlCall {
    Play(ClipId),
    Stop(ClipId),
    StopAll,
    SetMasterVolume(f32),
}

struct RecordingControl {
    calls: Mutex<Vec<ControlCall>>,
    fail: bool,
}

impl RecordingControl {
    fn ok() -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            fail: false,
        })
    }

    fn failing() -> Arc<Self> {
        Arc::new(Self {
            calls: Mutex::new(Vec::new()),
            fail: true,
        })
    }

    fn record(&self, call: ControlCall) -> Result<(), SoundboardError> {
        self.calls.lock().unwrap().push(call);
        if self.fail {
            Err(SoundboardError::Storage(
                forge_storage::StorageError::Connection {
                    reason: CONTROL_FAILURE.to_owned(),
                },
            ))
        } else {
            Ok(())
        }
    }

    fn calls(&self) -> Vec<ControlCall> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl SoundboardControl for RecordingControl {
    async fn play(
        &self,
        clip_id: ClipId,
        _output_device_override: Option<OutputDevice>,
    ) -> Result<(), SoundboardError> {
        self.record(ControlCall::Play(clip_id))
    }

    async fn stop(&self, clip_id: ClipId) -> Result<(), SoundboardError> {
        self.record(ControlCall::Stop(clip_id))
    }

    async fn stop_all(&self) -> Result<(), SoundboardError> {
        self.record(ControlCall::StopAll)
    }

    async fn set_master_volume(&self, gain: f32) -> Result<(), SoundboardError> {
        self.record(ControlCall::SetMasterVolume(gain))
    }
}

fn make_ctx(stack: &ArgStack) -> RunContext<'_> {
    RunContext::leaf(stack, 0, EventId::new(), &NullPublisher)
}

fn clip_config(clip_id: &str) -> SubActionConfig {
    let mut cfg = SubActionConfig::new();
    cfg.insert("clip_id".to_owned(), Variant::String(clip_id.to_owned()));
    cfg
}

fn volume_config(volume_db: Variant) -> SubActionConfig {
    let mut cfg = SubActionConfig::new();
    cfg.insert("volume_db".to_owned(), volume_db);
    cfg
}

fn clip_on_stack(clip: &str) -> ArgStack {
    ArgStack::new().set("clip".to_owned(), Variant::String(clip.to_owned()))
}

fn sound_registry(control: Arc<dyn SoundboardControl>) -> SubActionRegistry {
    let mut reg = SubActionRegistry::new();
    register_soundboard_sub_actions(&mut reg, control).unwrap();
    reg
}

async fn applied_gain(cfg: &SubActionConfig, stack: &ArgStack) -> f32 {
    let control = RecordingControl::ok();
    let runner = SetMasterVolumeRunner::new(control.clone());

    let (telemetry, _) = runner.execute(cfg, &make_ctx(stack)).await;

    assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
    let calls = control.calls();
    let gains: Vec<f32> = calls
        .iter()
        .filter_map(|call| match call {
            ControlCall::SetMasterVolume(gain) => Some(*gain),
            _ => None,
        })
        .collect();
    assert!(
        calls.len() == 1 && gains.len() == 1,
        "expected one SetMasterVolume call, got {calls:?}"
    );
    gains.into_iter().next().unwrap()
}

const VALID_CLIP: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
const HALF_AMPLITUDE: f32 = 0.501_187;
const FLOOR_GAIN: f32 = 0.031_623;

fn runner(id: &str, control: Arc<RecordingControl>) -> Box<dyn SubActionRunner> {
    let runner: Option<Box<dyn SubActionRunner>> = match id {
        PLAY => Some(Box::new(PlaySoundRunner::new(control))),
        STOP => Some(Box::new(StopSoundRunner::new(control))),
        STOP_ALL => Some(Box::new(StopAllSoundsRunner::new(control))),
        SET_MASTER_VOLUME => Some(Box::new(SetMasterVolumeRunner::new(control))),
        _ => None,
    };
    runner.unwrap()
}

fn volume_form_bounds() -> (i64, i64) {
    let runner = SetMasterVolumeRunner::new(RecordingControl::ok());
    match runner.config_fields().as_slice() {
        [
            FormField::Integer {
                key: "volume_db",
                min,
                max,
                ..
            },
        ] => Some((*min, *max)),
        _ => None,
    }
    .unwrap()
}

fn assert_gain(gain: f32, expected: f32) {
    assert!(
        (gain - expected).abs() < GAIN_TOLERANCE,
        "expected ~{expected}, got {gain}"
    );
}

mod registration {
    use super::*;

    #[test]
    fn registers_every_sound_runner() {
        let reg = sound_registry(RecordingControl::ok());

        let ids: BTreeSet<&str> = reg.all().map(|runner| runner.id()).collect();

        assert_eq!(
            ids,
            BTreeSet::from([PLAY, STOP, STOP_ALL, SET_MASTER_VOLUME])
        );
    }

    #[rstest]
    #[case::play(PLAY)]
    #[case::stop(STOP)]
    #[case::stop_all(STOP_ALL)]
    #[case::set_master_volume(SET_MASTER_VOLUME)]
    fn leaves_runner_owned_by_no_integration(#[case] id: &str) {
        let reg = sound_registry(RecordingControl::ok());

        assert!(reg.owning_integration(id).is_none());
    }
}

mod telemetry {
    use super::*;

    #[rstest]
    #[case::play(PLAY)]
    #[case::stop(STOP)]
    #[case::stop_all(STOP_ALL)]
    #[case::set_master_volume(SET_MASTER_VOLUME)]
    #[tokio::test]
    async fn reports_under_runner_id(#[case] id: &str) {
        let runner = runner(id, RecordingControl::ok());
        let stack = ArgStack::new();

        let (telemetry, _) = runner
            .execute(&runner.default_config(), &make_ctx(&stack))
            .await;

        assert_eq!(telemetry.kind, id);
    }

    #[rstest]
    #[case::play(PLAY)]
    #[case::stop(STOP)]
    #[case::stop_all(STOP_ALL)]
    #[case::set_master_volume(SET_MASTER_VOLUME)]
    #[tokio::test]
    async fn produces_no_variables(#[case] id: &str) {
        let runner = runner(id, RecordingControl::ok());
        let stack = ArgStack::new();

        let (_, updated) = runner
            .execute(&runner.default_config(), &make_ctx(&stack))
            .await;

        assert!(updated.is_none());
    }
}

mod form {
    use super::*;

    #[rstest]
    #[case::play(PLAY)]
    #[case::stop(STOP)]
    #[case::stop_all(STOP_ALL)]
    #[case::set_master_volume(SET_MASTER_VOLUME)]
    fn field_keys_match_default_config_keys(#[case] id: &str) {
        let runner = runner(id, RecordingControl::ok());

        let field_keys: BTreeSet<&str> =
            runner.config_fields().iter().map(FormField::key).collect();
        let default_keys: BTreeSet<String> = runner.default_config().into_keys().collect();
        let default_keys: BTreeSet<&str> = default_keys.iter().map(String::as_str).collect();

        assert_eq!(field_keys, default_keys);
    }

    #[rstest]
    #[case::play(PLAY)]
    #[case::stop(STOP)]
    fn clip_picker_reads_soundboard_clip_list(#[case] id: &str) {
        let fields = runner(id, RecordingControl::ok()).config_fields();

        assert!(
            matches!(
                fields.as_slice(),
                [FormField::DynamicSelect { key: "clip_id", options_key, .. }] if *options_key == CLIP_OPTIONS
            ),
            "{fields:?}"
        );
    }

    #[rstest]
    #[case::play(PLAY, r#"{"clip_id":{"type":"string","value":""}}"#)]
    #[case::stop(STOP, r#"{"clip_id":{"type":"string","value":""}}"#)]
    #[case::stop_all(STOP_ALL, r#"{}"#)]
    #[case::set_master_volume(SET_MASTER_VOLUME, r#"{"volume_db":{"type":"int","value":0}}"#)]
    fn seeds_stored_default_config(#[case] id: &str, #[case] stored: &str) {
        let expected: serde_json::Value = serde_json::from_str(stored).unwrap();

        assert_eq!(
            serde_json::to_value(runner(id, RecordingControl::ok()).default_config()).unwrap(),
            expected
        );
    }

    #[rstest]
    #[case::stop(STOP)]
    #[case::stop_all(STOP_ALL)]
    #[case::set_master_volume(SET_MASTER_VOLUME)]
    fn default_config_validates(#[case] id: &str) {
        let runner = runner(id, RecordingControl::ok());

        assert!(runner.validate_config(&runner.default_config()).is_ok());
    }

    #[test]
    fn play_default_config_requires_clip() {
        let runner = runner(PLAY, RecordingControl::ok());

        let problem = runner
            .validate_config(&runner.default_config())
            .err()
            .map(RegistryError::into_config_problem);

        assert_eq!(
            problem,
            Some(ConfigProblem::field("clip_id", ConfigReason::Required))
        );
    }
}

fn clip_problem(runner: &dyn SubActionRunner, cfg: &SubActionConfig) -> Option<ConfigProblem> {
    runner
        .validate_config(cfg)
        .err()
        .map(RegistryError::into_config_problem)
}

mod play_validation {
    use super::*;

    #[rstest]
    #[case::missing_key(SubActionConfig::new())]
    #[case::empty(clip_config(""))]
    #[case::blank(clip_config("  "))]
    fn requires_clip(#[case] cfg: SubActionConfig) {
        let play = PlaySoundRunner::new(RecordingControl::ok());

        assert_eq!(
            clip_problem(&play, &cfg),
            Some(ConfigProblem::field("clip_id", ConfigReason::Required))
        );
    }

    #[test]
    fn rejects_malformed_clip_id() {
        let play = PlaySoundRunner::new(RecordingControl::ok());

        assert_eq!(
            clip_problem(&play, &clip_config("not-a-ulid")),
            Some(ConfigProblem::field(
                "clip_id",
                forge_registry::invalid_id()
            ))
        );
    }

    #[test]
    fn accepts_chosen_clip() {
        let play = PlaySoundRunner::new(RecordingControl::ok());

        assert_eq!(clip_problem(&play, &clip_config(VALID_CLIP)), None);
    }
}

mod stop_validation {
    use super::*;

    #[rstest]
    #[case::missing_key(SubActionConfig::new())]
    #[case::empty(clip_config(""))]
    #[case::chosen_clip(clip_config(VALID_CLIP))]
    fn accepts_clip_or_none_as_all(#[case] cfg: SubActionConfig) {
        let stop = StopSoundRunner::new(RecordingControl::ok());

        assert_eq!(clip_problem(&stop, &cfg), None);
    }

    #[rstest]
    #[case::blank(clip_config("  "))]
    #[case::malformed(clip_config("not-a-ulid"))]
    fn rejects_malformed_clip_id(#[case] cfg: SubActionConfig) {
        let stop = StopSoundRunner::new(RecordingControl::ok());

        assert_eq!(
            clip_problem(&stop, &cfg),
            Some(ConfigProblem::field(
                "clip_id",
                forge_registry::invalid_id()
            ))
        );
    }
}

mod invalid_clip_id {
    use super::*;

    #[rstest]
    #[tokio::test]
    async fn fails_without_echoing_id(
        #[values(PLAY, STOP)] id: &str,
        #[values(
            "not-a-ulid-a-viewer-typed-this",
            "with\"quote",
            " 01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "  "
        )]
        bad: &str,
    ) {
        let runner = runner(id, RecordingControl::ok());
        let stack = ArgStack::new();

        let (telemetry, _) = runner.execute(&clip_config(bad), &make_ctx(&stack)).await;

        let SubActionOutcome::Failed(message) = telemetry.outcome else {
            panic!("expected Failed, got {:?}", telemetry.outcome);
        };
        assert!(!message.code_or_text().contains(bad), "{message:?}");
    }

    #[rstest]
    #[tokio::test]
    async fn leaves_player_untouched(
        #[values(PLAY, STOP)] id: &str,
        #[values(
            "not-a-ulid-a-viewer-typed-this",
            "with\"quote",
            " 01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "  "
        )]
        bad: &str,
    ) {
        let control = RecordingControl::ok();
        let runner = runner(id, control.clone());
        let stack = ArgStack::new();

        runner.execute(&clip_config(bad), &make_ctx(&stack)).await;

        assert_eq!(control.calls(), Vec::new());
    }
}

mod play {
    use super::*;

    #[tokio::test]
    async fn plays_clip_its_template_resolves_to() {
        let control = RecordingControl::ok();
        let runner = PlaySoundRunner::new(control.clone());
        let clip_id = ClipId::new();
        let stack = clip_on_stack(&clip_id.to_string());

        let (telemetry, _) = runner
            .execute(&clip_config("%clip%"), &make_ctx(&stack))
            .await;

        assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
        assert_eq!(control.calls(), vec![ControlCall::Play(clip_id)]);
    }

    #[rstest]
    #[case::default_config(clip_config(""), ArgStack::new())]
    #[case::missing_key(SubActionConfig::new(), ArgStack::new())]
    #[case::template_resolving_to_blank(clip_config("%clip%"), clip_on_stack(""))]
    #[tokio::test]
    async fn fails_without_playing_when_no_clip_resolves(
        #[case] cfg: SubActionConfig,
        #[case] stack: ArgStack,
    ) {
        let control = RecordingControl::ok();
        let runner = PlaySoundRunner::new(control.clone());

        let (telemetry, _) = runner.execute(&cfg, &make_ctx(&stack)).await;

        assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
        assert!(control.calls().is_empty());
    }
}

mod stop {
    use super::*;

    #[tokio::test]
    async fn stops_clip_its_template_resolves_to() {
        let control = RecordingControl::ok();
        let runner = StopSoundRunner::new(control.clone());
        let clip_id = ClipId::new();
        let stack = clip_on_stack(&clip_id.to_string());

        let (telemetry, _) = runner
            .execute(&clip_config("%clip%"), &make_ctx(&stack))
            .await;

        assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
        assert_eq!(control.calls(), vec![ControlCall::Stop(clip_id)]);
    }

    #[rstest]
    #[case::default_config(clip_config(""), ArgStack::new())]
    #[case::missing_key(SubActionConfig::new(), ArgStack::new())]
    #[case::template_resolving_to_blank(clip_config("%clip%"), clip_on_stack(""))]
    #[tokio::test]
    async fn stops_everything_when_no_clip_resolves(
        #[case] cfg: SubActionConfig,
        #[case] stack: ArgStack,
    ) {
        let control = RecordingControl::ok();
        let runner = StopSoundRunner::new(control.clone());

        let (telemetry, _) = runner.execute(&cfg, &make_ctx(&stack)).await;

        assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
        assert_eq!(control.calls(), vec![ControlCall::StopAll]);
    }

    #[tokio::test]
    async fn fails_instead_of_stopping_everything_when_template_resolves_to_whitespace() {
        let control = RecordingControl::ok();
        let runner = StopSoundRunner::new(control.clone());
        let stack = clip_on_stack("   ");

        let (telemetry, _) = runner
            .execute(&clip_config("%clip%"), &make_ctx(&stack))
            .await;

        assert!(matches!(telemetry.outcome, SubActionOutcome::Failed(_)));
        assert!(control.calls().is_empty());
    }
}

mod stop_all {
    use super::*;

    #[tokio::test]
    async fn stops_everything() {
        let control = RecordingControl::ok();
        let runner = StopAllSoundsRunner::new(control.clone());
        let stack = ArgStack::new();

        let (telemetry, _) = runner
            .execute(&SubActionConfig::new(), &make_ctx(&stack))
            .await;

        assert!(matches!(telemetry.outcome, SubActionOutcome::Success));
        assert_eq!(control.calls(), vec![ControlCall::StopAll]);
    }
}

mod control_failure {
    use super::*;

    #[rstest]
    #[case::play(PLAY, clip_config(VALID_CLIP))]
    #[case::stop_clip(STOP, clip_config(VALID_CLIP))]
    #[case::stop_everything(STOP, clip_config(""))]
    #[case::stop_all(STOP_ALL, SubActionConfig::new())]
    #[case::set_master_volume(SET_MASTER_VOLUME, volume_config(Variant::Int(-6)))]
    #[tokio::test]
    async fn fails_step_with_mapped_storage_message(
        #[case] id: &str,
        #[case] cfg: SubActionConfig,
    ) {
        let runner = runner(id, RecordingControl::failing());
        let stack = ArgStack::new();

        let (telemetry, _) = runner.execute(&cfg, &make_ctx(&stack)).await;

        assert_eq!(
            telemetry.outcome,
            SubActionOutcome::Failed(
                MessageRef::new(MessageCode::from_static("soundboard", "storage_failed"))
                    .with_detail(UpstreamDetail::from_redacted(
                        forge_storage::StorageError::Connection {
                            reason: CONTROL_FAILURE.to_owned(),
                        }
                        .to_string(),
                    ))
                    .into(),
            )
        );
    }
}

mod master_volume {
    use super::*;

    #[rstest]
    #[case::unity(volume_config(Variant::Int(0)), 1.0)]
    #[case::half_amplitude(volume_config(Variant::Int(-6)), HALF_AMPLITUDE)]
    #[case::floor(volume_config(Variant::Int(-30)), FLOOR_GAIN)]
    #[case::missing(SubActionConfig::new(), 1.0)]
    #[tokio::test]
    async fn converts_decibels_to_linear_gain(#[case] cfg: SubActionConfig, #[case] expected: f32) {
        assert_gain(applied_gain(&cfg, &ArgStack::new()).await, expected);
    }

    #[rstest]
    #[case::numeric_text(volume_config(Variant::String("-6".to_owned())), HALF_AMPLITUDE)]
    #[case::whole_float(volume_config(Variant::Float(-6.0)), HALF_AMPLITUDE)]
    #[case::whole_float_zero(volume_config(Variant::Float(0.0)), 1.0)]
    #[case::whole_float_floor(volume_config(Variant::Float(-30.0)), FLOOR_GAIN)]
    #[tokio::test]
    async fn reads_volume_stored_as_text_or_whole_float(
        #[case] cfg: SubActionConfig,
        #[case] expected: f32,
    ) {
        assert_gain(applied_gain(&cfg, &ArgStack::new()).await, expected);
    }

    #[tokio::test]
    async fn applies_template_volume_resolved_at_run_time() {
        let cfg = volume_config(Variant::String("%db%".to_owned()));
        let stack = ArgStack::new().set("db".to_owned(), Variant::Int(-6));

        assert_gain(applied_gain(&cfg, &stack).await, HALF_AMPLITUDE);
    }

    #[test]
    fn validation_defers_template_volume() {
        let runner = SetMasterVolumeRunner::new(RecordingControl::ok());

        assert!(
            runner
                .validate_config(&volume_config(Variant::String("%db%".to_owned())))
                .is_ok()
        );
    }

    #[rstest]
    #[case::floor(|(min, _): (i64, i64)| min, FLOOR_GAIN)]
    #[case::ceiling(|(_, max): (i64, i64)| max, 1.0)]
    #[tokio::test]
    async fn applies_form_bound(#[case] bound: fn((i64, i64)) -> i64, #[case] expected: f32) {
        let volume = bound(volume_form_bounds());

        let gain = applied_gain(&volume_config(Variant::Int(volume)), &ArgStack::new()).await;

        assert_gain(gain, expected);
    }

    async fn assert_rejected(cfg: SubActionConfig, reason: ConfigReason) {
        let (min, _) = volume_form_bounds();
        let template_stack = ArgStack::new().set("db".to_owned(), Variant::Int(min - 1));
        let control = RecordingControl::ok();
        let runner = SetMasterVolumeRunner::new(control.clone());
        let problem = ConfigProblem::field("volume_db", reason);

        let (telemetry, _) = runner.execute(&cfg, &make_ctx(&template_stack)).await;

        assert_eq!(
            (telemetry.outcome, control.calls()),
            (
                SubActionOutcome::Failed(
                    problem
                        .message(|keys| forge_types::MessageArg::StepFields {
                            kind: SET_MASTER_VOLUME.to_owned(),
                            keys: keys.to_vec(),
                        })
                        .into()
                ),
                Vec::new()
            )
        );
    }

    #[rstest]
    #[case::one_below_floor(|min, _| Variant::Int(min - 1))]
    #[case::one_above_ceiling(|_, max| Variant::Int(max + 1))]
    #[case::smallest_integer(|_, _| Variant::Int(i64::MIN))]
    #[case::largest_integer(|_, _| Variant::Int(i64::MAX))]
    #[case::whole_float_below_floor(|_, _| Variant::Float(-31.0))]
    #[case::numeric_text_above_ceiling(|_, _| Variant::String("1".to_owned()))]
    #[case::template_resolving_below_floor(|_, _| Variant::String("%db%".to_owned()))]
    #[tokio::test]
    async fn rejects_out_of_range_volume_without_touching_player(
        #[case] volume: fn(i64, i64) -> Variant,
    ) {
        let (min, max) = volume_form_bounds();

        assert_rejected(
            volume_config(volume(min, max)),
            ConfigReason::OutOfRange(ValueBounds::between(min, max)),
        )
        .await;
    }

    #[rstest]
    #[case::fractional_float(Variant::Float(-6.5))]
    #[case::nan_float(Variant::Float(f64::NAN))]
    #[case::infinite_float(Variant::Float(f64::NEG_INFINITY))]
    #[case::text(Variant::String("loud".to_owned()))]
    #[case::bool(Variant::Bool(true))]
    #[case::array(Variant::Array(vec![Variant::Int(-6)]))]
    #[tokio::test]
    async fn rejects_non_numeric_volume_without_touching_player(#[case] volume: Variant) {
        assert_rejected(volume_config(volume), ConfigReason::NotANumber).await;
    }
}
