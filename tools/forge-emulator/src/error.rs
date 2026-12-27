use std::path::PathBuf;

use thiserror::Error;

use crate::Problem;

#[derive(Debug, Error)]
pub enum EmulatorError {
    #[error("control host `{host}` is not a loopback address")]
    NonLoopbackHost { host: String },

    #[error("control port must be non-zero")]
    ZeroPort,

    #[error("bearer token missing: set {variable}")]
    MissingToken { variable: &'static str },

    #[error("control connection failed: {reason}")]
    Connect { reason: String },

    #[error("control connection timed out")]
    ConnectTimeout,

    #[error("control connection closed")]
    ConnectionClosed,

    #[error("`{request}` got no response in time")]
    RequestTimeout { request: &'static str },

    #[error("authentication refused: {message}")]
    AuthRefused { message: String },

    #[error("`{request}` refused: {message}")]
    Refused {
        request: &'static str,
        code: Option<String>,
        message: String,
    },

    #[error("`{request}` answered with an unexpected shape: {reason}")]
    UnexpectedResponse {
        request: &'static str,
        reason: String,
    },

    #[error("writing output failed: {reason}")]
    Output { reason: String },

    #[error("scenario report {} could not be written: {reason}", path.display())]
    ReportWrite { path: PathBuf, reason: String },

    #[error("refusing to seed: {variable} must name the fixture directory")]
    DataDirUnset { variable: &'static str },

    #[error("refusing to seed: {variable} is set, so forge would not read the fixture's key file")]
    KeyFileOverride { variable: &'static str },

    #[error("fixture directory {} is unusable: {reason}", path.display())]
    DataDir { path: PathBuf, reason: String },

    #[error("fixture directory {} is not empty; seed a fresh directory", path.display())]
    DataDirNotEmpty { path: PathBuf },

    #[error("invalid fixture: {reason}")]
    InvalidFixture { reason: String },

    #[error("no free loopback port: {reason}")]
    PortProbe { reason: String },

    #[error("seeding storage failed: {reason}")]
    Storage { reason: String },

    #[error("seeder process failed: {reason}")]
    SeederProcess { reason: String },

    #[error("the fixture seeded no overlay named `{overlay}`")]
    OverlayNotSeeded { overlay: String },

    #[error("config.json for overlay `{identity}` could not be read: {reason}")]
    OverlayConfigUnreadable { identity: String, reason: String },

    #[error("config.json for overlay `{identity}` carries no page credential")]
    OverlayCredentialMissing { identity: String },

    #[error("forge refused the page credential of overlay `{identity}`: {message}")]
    OverlayAuthRefused { identity: String, message: String },

    #[error("fake platform could not listen on loopback: {reason}")]
    FakeBind { reason: String },

    #[error("invalid fake platform configuration: {reason}")]
    InvalidFakeConfig { reason: String },

    #[error("the fake OBS refused: {reason}")]
    FakeObsRefused { reason: String },

    #[error("the fake VTube Studio refused: {reason}")]
    FakeVTubeRefused { reason: String },

    #[error("no live Kick chat connection has joined `{channel}`")]
    KickChannelNotJoined { channel: String },

    #[error("the fake YouTube chat `{live_chat_id}` is not live: start the broadcast first")]
    YouTubeChatNotLive { live_chat_id: String },

    #[error("no live EventSub session holds a `{subscription_type}` subscription")]
    NotSubscribed { subscription_type: String },

    #[error("no live EventSub session is connected")]
    NoLiveSession,

    #[error("timed out waiting for {what}")]
    WaitTimeout { what: String },

    #[error("refusing to launch forge: a fullscreen window or a running game is open ({windows})")]
    GameInProgress { windows: String },

    #[error("{cause}; teardown also failed: {teardown}")]
    AbandonFailed {
        cause: Box<EmulatorError>,
        teardown: Box<EmulatorError>,
    },

    #[error(
        "refusing to launch forge: Hyprland state is unreadable, so a fullscreen game cannot be ruled out: {reason}"
    )]
    GameStateUnreadable { reason: String },

    #[error("refusing to launch forge: {} overlaps the live forge data directory", path.display())]
    LiveDataDir { path: PathBuf },

    #[error("refusing to launch forge: {} would stand in for the real home directory", path.display())]
    LiveHome { path: PathBuf },

    #[error("invalid launch: {reason}")]
    InvalidLaunch { reason: String },

    #[error("forge could not be started: {reason}")]
    ForgeSpawn { reason: String },

    #[error("forge exited ({status}); stderr tail: {stderr_tail}; stdout tail: {stdout_tail}")]
    ForgeExited {
        status: String,
        code: Option<i32>,
        stderr_tail: String,
        stdout_tail: String,
    },

    #[error("forge refused its endpoint override {variable} and exited: {line}")]
    EndpointOverrideRefused { variable: String, line: String },

    #[error("another forge instance already holds the fixture data directory: {line}")]
    AlreadyRunning { line: String },

    #[error("forge left its control server off: {line}")]
    ServerNotStarted { line: String },

    #[error("forge boot failed ({failure}): {line}")]
    BootFailed { failure: String, line: String },

    #[error("forge could not bind its seeded server port after {attempts} attempt(s)")]
    ServerPortTaken { attempts: u32 },

    #[error("forge did not authenticate a control connection within {}s; stderr tail: {stderr_tail}", waited.as_secs_f32())]
    ReadinessTimeout {
        waited: std::time::Duration,
        stderr_tail: String,
    },

    #[error("forge teardown failed: {reason}")]
    ForgeTeardown { reason: String },

    #[error("cannot read scenario {}: {reason}", path.display())]
    ScenarioUnreadable { path: PathBuf, reason: String },

    #[error("{}:{line}:{column}: {reason}", path.display())]
    ScenarioSyntax {
        path: PathBuf,
        line: usize,
        column: usize,
        reason: String,
    },

    #[error("{}: invalid scenario{}", path.display(), listed(problems))]
    ScenarioInvalid {
        path: PathBuf,
        problems: Vec<Problem>,
    },

    #[error("stress profile {}: {reason}", path.display())]
    StressProfileUnreadable { path: PathBuf, reason: String },

    #[error("{}:{line}:{column}: {reason}", path.display())]
    StressProfileSyntax {
        path: PathBuf,
        line: usize,
        column: usize,
        reason: String,
    },

    #[error("{}: invalid stress profile{}", path.display(), listed(problems))]
    StressProfileInvalid {
        path: PathBuf,
        problems: Vec<Problem>,
    },
}

fn listed(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|problem| format!("\n  {problem}"))
        .collect()
}

pub const EXIT_FAILURE: u8 = 1;
pub const EXIT_GAME_GUARD: u8 = 3;
pub const EXIT_LIVE_PATHS: u8 = 4;
pub const EXIT_FORGE_EXITED: u8 = 5;
pub const EXIT_OVERRIDE_REFUSED: u8 = 6;
pub const EXIT_PORT_TAKEN: u8 = 7;
pub const EXIT_NOT_READY: u8 = 8;
pub const EXIT_INPUT_UNREADABLE: u8 = 9;
pub const EXIT_INPUT_SYNTAX: u8 = 10;
pub const EXIT_INPUT_INVALID: u8 = 11;
pub const EXIT_SERVER_NOT_STARTED: u8 = 12;
pub const EXIT_BOOT_FAILED: u8 = 13;
pub const EXIT_ALREADY_RUNNING: u8 = 14;

impl EmulatorError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::GameInProgress { .. } | Self::GameStateUnreadable { .. } => EXIT_GAME_GUARD,
            Self::LiveDataDir { .. } | Self::LiveHome { .. } => EXIT_LIVE_PATHS,
            Self::ForgeExited { .. } => EXIT_FORGE_EXITED,
            Self::EndpointOverrideRefused { .. } => EXIT_OVERRIDE_REFUSED,
            Self::ServerPortTaken { .. } => EXIT_PORT_TAKEN,
            Self::ReadinessTimeout { .. } => EXIT_NOT_READY,
            Self::ScenarioUnreadable { .. } => EXIT_INPUT_UNREADABLE,
            Self::ScenarioSyntax { .. } | Self::StressProfileUnreadable { .. } => EXIT_INPUT_SYNTAX,
            Self::ScenarioInvalid { .. } | Self::StressProfileInvalid { .. } => EXIT_INPUT_INVALID,
            Self::ServerNotStarted { .. } => EXIT_SERVER_NOT_STARTED,
            Self::BootFailed { .. } => EXIT_BOOT_FAILED,
            Self::AlreadyRunning { .. } => EXIT_ALREADY_RUNNING,
            Self::AbandonFailed { cause, .. } => cause.exit_code(),
            _ => EXIT_FAILURE,
        }
    }

    pub(crate) fn with_teardown_failure(self, teardown: Self) -> Self {
        Self::AbandonFailed {
            cause: Box::new(self),
            teardown: Box::new(teardown),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn abandoned() -> EmulatorError {
        EmulatorError::AlreadyRunning {
            line: "cause line".to_owned(),
        }
        .with_teardown_failure(EmulatorError::Output {
            reason: "teardown reason".to_owned(),
        })
    }

    mod teardown_failure {
        use super::*;

        #[test]
        fn keeps_exit_code_of_first_failure() {
            assert_eq!(abandoned().exit_code(), EXIT_ALREADY_RUNNING);
        }

        #[test]
        fn reports_both_failures() {
            let text = abandoned().to_string();

            assert!(
                text.contains("cause line") && text.contains("teardown reason"),
                "{text}"
            );
        }
    }
}
