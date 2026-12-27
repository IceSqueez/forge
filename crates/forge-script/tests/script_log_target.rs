use forge_events::test_support::NullPublisher;
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_script::{
    Engine, EngineConfig, ForgeApi, GlobalDeletion, GlobalIncrement, ScriptError, ScriptGlobals,
};
use forge_test_support::log_capture::capture;
use forge_types::{EventId, SCRIPT_LOG_TARGET, Variant};
use rstest::rstest;
use tracing::Level;

struct UnusedGlobals;

fn unused() -> ScriptError {
    ScriptError::DescribeOnly
}

#[async_trait::async_trait]
impl ScriptGlobals for UnusedGlobals {
    async fn get(&self, _key: &str) -> Result<Option<Variant>, ScriptError> {
        Err(unused())
    }

    async fn set(
        &self,
        _key: &str,
        _value: Variant,
        _persisted: bool,
        _caused_by: EventId,
    ) -> Result<Option<Variant>, ScriptError> {
        Err(unused())
    }

    async fn increment(
        &self,
        _key: &str,
        _delta: i64,
        _caused_by: EventId,
    ) -> Result<GlobalIncrement, ScriptError> {
        Err(unused())
    }

    async fn delete(&self, _key: &str, _caused_by: EventId) -> Result<GlobalDeletion, ScriptError> {
        Err(unused())
    }
}

fn engine() -> Engine {
    let api = ForgeApi::new(
        Arc::new(NullPublisher),
        Arc::new(UnusedGlobals),
        EventId::new(),
        Instant::now() + Duration::from_secs(10),
    );
    Engine::new(forge_script::EngineSetup {
        config: EngineConfig {
            wall_time_ms: 30_000,
            ..EngineConfig::default()
        },
        api: Some(api),
        ..forge_script::EngineSetup::default()
    })
}

#[rstest]
#[tokio::test]
async fn script_log_native_emits_one_line_on_script_target(
    #[values("log", "warn", "error")] native: &str,
) {
    let engine = engine();
    let marker = format!("marker-{native}");

    let (_, lines) = capture(Level::TRACE, || {
        let _evaluated = engine
            .eval_script(&format!(r#"forge::{native}("{marker}")"#))
            .unwrap();
    });

    let targets: Vec<_> = lines
        .iter()
        .filter(|line| line.message() == marker)
        .map(|line| line.target.clone())
        .collect();
    assert_eq!(targets, [SCRIPT_LOG_TARGET]);
}
