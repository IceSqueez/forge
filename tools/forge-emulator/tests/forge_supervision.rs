#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use forge_emulator::EmulatorError;
use forge_emulator::fixture::{DATA_DIR_VARIABLE, ForgeDataDir};
use forge_emulator::harness::launch::{
    DEFAULT_LOG_DIRECTIVES, ForgeCommand, ForgeProcess, GameGuard, HyprlandProbe,
    INHERITED_VARIABLES, LaunchSpec, LivePaths,
};
use forge_platform_twitch::TWITCH_CLIENT_ID_ENV;
use futures_util::{SinkExt, StreamExt};
use rstest::rstest;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;

use crate::support;
use support::{BIND_FAILURE_LINE, clear_desktop, elsewhere, process_is_gone};

const DEADLINE: Duration = Duration::from_secs(30);
const TOKEN: &str = "fixture-bearer-token";
const BOOT_FAILED_LINE: &str = "2026-10-28T10:00:00.000000Z ERROR boot failed signal=readiness outcome=failed failure=upgrade_required";

struct Stage {
    root: TempDir,
    data: PathBuf,
    home: PathBuf,
}

impl Stage {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        std::fs::create_dir(&data).unwrap();
        let home = root.path().join("home");
        Self { root, data, home }
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn stub(&self, body: &str) -> ForgeCommand {
        let script = self.file("stub-forge.sh");
        std::fs::write(&script, body).unwrap();
        ForgeCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec![script.into_os_string()],
        }
    }

    fn spec(&self, forge: ForgeCommand) -> LaunchSpec {
        LaunchSpec {
            forge,
            data_dir: ForgeDataDir::fresh(&self.data).unwrap(),
            home: self.home.clone(),
            twitch_client_id: Some("fixtureclientid".to_owned()),
            kick_client: None,
            endpoint_overrides: vec![(
                "FORGE_TWITCH_API_BASE_URL",
                "http://127.0.0.1:1".to_owned(),
            )],
            log_directives: DEFAULT_LOG_DIRECTIVES.to_owned(),
        }
    }

    async fn spawn(&self, body: &str) -> ForgeProcess {
        ForgeProcess::spawn(&self.spec(self.stub(body)), &clear_desktop(), &elsewhere())
            .await
            .unwrap()
    }
}

fn guard_script(body: &str) -> GameGuard {
    GameGuard::probing(probe_script(body))
}

fn probe_script(body: &str) -> HyprlandProbe {
    HyprlandProbe::command("/bin/sh", vec!["-c".into(), body.into(), "sh".into()])
}

fn reserved_port() -> (TcpSocket, u16) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind((Ipv4Addr::LOCALHOST, 0).into()).unwrap();
    let port = socket.local_addr().unwrap().port();
    (socket, port)
}

async fn wait_until_gone(pid: u32) {
    assert!(
        support::wait_until_gone(pid, DEADLINE).await,
        "process {pid} is still running"
    );
}

async fn wait_for_line(process: &ForgeProcess, text: &str) {
    process
        .output()
        .wait_for(text, DEADLINE, |lines| {
            lines
                .iter()
                .any(|line| line.text.starts_with(text))
                .then_some(())
        })
        .await
        .unwrap();
}

fn serve_auth(listener: TcpListener) -> mpsc::UnboundedReceiver<String> {
    let (seen_tx, seen) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let seen_tx = seen_tx.clone();
            tokio::spawn(async move {
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                while let Some(Ok(message)) = socket.next().await {
                    let Message::Text(text) = message else {
                        continue;
                    };
                    let Ok(request) = serde_json::from_str::<Value>(text.as_str()) else {
                        let _ = seen_tx.send(format!("undecodable frame: {}", text.as_str()));
                        return;
                    };
                    let token = request["token"].as_str().unwrap_or_default().to_owned();
                    let reply = if token == TOKEN {
                        json!({ "id": request["id"], "status": "ok" })
                    } else {
                        json!({ "id": request["id"], "status": "error",
                                "error": { "code": "auth_failed", "message": "bad token" } })
                    };
                    let _ = seen_tx.send(token);
                    if socket
                        .send(Message::Text(reply.to_string().into()))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            });
        }
    });
    seen
}

mod readiness {
    use super::*;

    #[tokio::test]
    async fn reports_exit_code_with_stderr_tail() {
        let stage = Stage::new();
        let mut process = stage.spawn("echo 'panicked at boot' >&2; exit 3").await;
        let (_reserved, port) = reserved_port();
        let failure = timeout(DEADLINE, process.wait_ready(port, TOKEN, DEADLINE))
            .await
            .unwrap();
        assert!(
            matches!(&failure, Err(EmulatorError::ForgeExited { code: Some(3), stderr_tail, .. })
                if stderr_tail.contains("panicked at boot")),
            "got {:?}",
            failure.map(drop)
        );
    }

    #[tokio::test]
    async fn reports_port_race_before_deadline() {
        let stage = Stage::new();
        let mut process = stage
            .spawn(&format!("echo '{BIND_FAILURE_LINE}'; exec sleep 600"))
            .await;
        let (_reserved, port) = reserved_port();
        let failure = timeout(
            DEADLINE,
            process.wait_ready(port, TOKEN, Duration::from_secs(120)),
        )
        .await
        .expect("bind failure short-circuits readiness");
        assert!(
            matches!(failure, Err(EmulatorError::ServerPortTaken { .. })),
            "got {:?}",
            failure.map(drop)
        );
        process.shutdown(DEADLINE).await.unwrap();
    }

    #[tokio::test]
    async fn ends_on_boot_failure_before_deadline() {
        let stage = Stage::new();
        let mut process = stage
            .spawn(&format!("echo '{BOOT_FAILED_LINE}'; exec sleep 600"))
            .await;
        let (_reserved, port) = reserved_port();
        let failure = timeout(
            DEADLINE,
            process.wait_ready(port, TOKEN, Duration::from_secs(120)),
        )
        .await
        .expect("a boot failure short-circuits readiness");
        assert!(
            matches!(&failure, Err(EmulatorError::BootFailed { failure, line })
                if failure == "upgrade_required" && line == BOOT_FAILED_LINE),
            "got {:?}",
            failure.map(drop)
        );
        process.shutdown(DEADLINE).await.unwrap();
    }

    #[tokio::test]
    async fn times_out_when_forge_never_serves() {
        let stage = Stage::new();
        let mut process = stage.spawn("exec sleep 600").await;
        let readiness_deadline = Duration::from_millis(300);
        let (_reserved, port) = reserved_port();
        let failure = timeout(
            DEADLINE,
            process.wait_ready(port, TOKEN, readiness_deadline),
        )
        .await
        .unwrap();
        assert!(
            matches!(failure, Err(EmulatorError::ReadinessTimeout { waited, .. }) if waited == readiness_deadline),
            "got {:?}",
            failure.map(drop)
        );
        process.shutdown(DEADLINE).await.unwrap();
    }

    #[tokio::test]
    async fn retries_until_authenticated() {
        let stage = Stage::new();
        let mut process = stage.spawn("echo booted; exec sleep 600").await;
        let (reserved, port) = reserved_port();
        let output = process.output().clone();
        let waiting = tokio::spawn(async move {
            let ready = process.wait_ready(port, TOKEN, DEADLINE).await.map(drop);
            (process, ready)
        });
        output
            .wait_for("boot line", DEADLINE, |lines| {
                lines.iter().any(|line| line.text == "booted").then_some(())
            })
            .await
            .unwrap();
        let mut tokens = serve_auth(reserved.listen(16).unwrap());

        let (process, ready) = timeout(DEADLINE, waiting).await.unwrap().unwrap();
        assert!(ready.is_ok(), "got {ready:?}");
        assert_eq!(tokens.recv().await.as_deref(), Some(TOKEN));
        process.shutdown(DEADLINE).await.unwrap();
    }

    #[tokio::test]
    async fn ends_on_refused_authentication() {
        let stage = Stage::new();
        let mut process = stage.spawn("exec sleep 600").await;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let _tokens = serve_auth(listener);
        let failure = timeout(
            DEADLINE,
            process.wait_ready(port, "stale-token", Duration::from_secs(120)),
        )
        .await
        .expect("an auth refusal is not retried");
        assert!(
            matches!(failure, Err(EmulatorError::AuthRefused { .. })),
            "got {:?}",
            failure.map(drop)
        );
        process.shutdown(DEADLINE).await.unwrap();
    }
}

mod shutdown {
    use super::*;

    #[tokio::test]
    async fn terminates_gracefully() {
        let stage = Stage::new();
        let process = stage.spawn("exec sleep 600").await;
        let exit = process.shutdown(DEADLINE).await.unwrap();
        assert!(!exit.forced, "{exit:?}");
    }

    #[tokio::test]
    async fn reaps_process() {
        let stage = Stage::new();
        let process = stage.spawn("exec sleep 600").await;
        let pid = process.pid();
        process.shutdown(DEADLINE).await.unwrap();
        assert!(process_is_gone(pid));
    }

    #[tokio::test]
    async fn kills_forge_ignoring_terminate_after_grace() {
        let stage = Stage::new();
        let process = stage
            .spawn("trap '' TERM; echo armed; exec sleep 600")
            .await;
        wait_for_line(&process, "armed").await;
        let pid = process.pid();
        let exit = timeout(DEADLINE, process.shutdown(Duration::from_millis(200)))
            .await
            .unwrap()
            .unwrap();
        assert!(exit.forced, "{exit:?}");
        assert!(process_is_gone(pid));
    }

    #[tokio::test]
    async fn stops_helpers_forge_spawned() {
        let stage = Stage::new();
        let process = stage.spawn("sleep 600 & echo \"helper $!\"; wait").await;
        wait_for_line(&process, "helper ").await;
        let helper: u32 = process
            .output()
            .lines()
            .iter()
            .find_map(|line| line.text.strip_prefix("helper ")?.parse().ok())
            .unwrap();
        process.shutdown(DEADLINE).await.unwrap();
        wait_until_gone(helper).await;
    }

    #[tokio::test]
    async fn returns_recorded_exit_after_self_exit() {
        let stage = Stage::new();
        let mut process = stage.spawn("exit 4").await;
        let exited = timeout(DEADLINE, process.exited()).await.unwrap().unwrap();
        assert_eq!(exited.code, Some(4));
        let shut_down = process.shutdown(DEADLINE).await.unwrap();
        assert_eq!(shut_down, exited);
    }
}

mod on_drop {
    use super::*;

    #[tokio::test]
    async fn kills_unreaped_forge() {
        let stage = Stage::new();
        let process = stage.spawn("exec sleep 600").await;
        let pid = process.pid();
        drop(process);
        wait_until_gone(pid).await;
    }
}

mod environment {
    use super::*;

    #[tokio::test]
    async fn holds_only_allowlisted_variables() {
        let stage = Stage::new();
        let dump = stage.file("env.txt");
        let mut process = stage.spawn(&format!("env > '{}'", dump.display())).await;
        timeout(DEADLINE, process.exited()).await.unwrap().unwrap();

        let dumped = std::fs::read_to_string(&dump).unwrap();
        let variables: Vec<(&str, &str)> = dumped
            .lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(key, _)| key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .collect();
        let launch_set = [
            DATA_DIR_VARIABLE,
            "HOME",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
            "LANG",
            "NO_COLOR",
            "RUST_BACKTRACE",
            "RUST_LOG",
            TWITCH_CLIENT_ID_ENV,
            "FORGE_TWITCH_API_BASE_URL",
        ];
        let shell_set = ["PWD", "OLDPWD", "SHLVL", "_"];
        let permitted: BTreeSet<&str> = INHERITED_VARIABLES
            .iter()
            .chain(&launch_set)
            .chain(&shell_set)
            .copied()
            .collect();
        let unexpected: Vec<&str> = variables
            .iter()
            .map(|(key, _)| *key)
            .filter(|key| !permitted.contains(key))
            .collect();
        assert!(unexpected.is_empty(), "leaked into forge: {unexpected:?}");
    }
}

mod game_guard {
    use super::*;

    #[rstest]
    #[case::game_on_screen(
        r#"printf '[{"class":"steam_app_570","fullscreen":2}]'"#,
        Some("steam_app_570")
    )]
    #[case::unreadable_desktop("echo 'no hyprland socket' >&2; exit 1", None)]
    #[tokio::test]
    async fn prevents_spawn(#[case] probe: &str, #[case] game: Option<&str>) {
        let stage = Stage::new();
        let marker = stage.file("spawned");
        let spec = stage.spec(stage.stub(&format!(": > '{}'", marker.display())));

        let refusal = ForgeProcess::spawn(&spec, &guard_script(probe), &elsewhere()).await;

        match (&refusal, game) {
            (Err(EmulatorError::GameInProgress { windows }), Some(game)) => {
                assert_eq!(windows, game);
            }
            (Err(EmulatorError::GameStateUnreadable { .. }), None) => {}
            _ => panic!("got {:?}", refusal.map(|p| p.pid())),
        }
        assert!(!marker.exists(), "stub forge ran");
    }

    #[tokio::test]
    async fn allowed_launch_skips_compositor() {
        let stage = Stage::new();
        let asked = stage.file("probe-ran");
        let guard = guard_script(&format!(
            r#": > '{}'; printf '[{{"class":"steam_app_570","fullscreen":2}}]'"#,
            asked.display()
        ))
        .allow_over_game();
        let spec = stage.spec(stage.stub("exec sleep 600"));

        let process = ForgeProcess::spawn(&spec, &guard, &elsewhere())
            .await
            .expect("the bypassed guard let the spawn through");

        assert!(!asked.exists(), "the bypassed guard still ran its probe");
        process.shutdown(DEADLINE).await.unwrap();
    }
}

mod live_paths {
    use super::*;

    #[tokio::test]
    async fn overlap_prevents_spawn() {
        let stage = Stage::new();
        let marker = stage.file("spawned");
        let spec = stage.spec(stage.stub(&format!(": > '{}'", marker.display())));
        let live = LivePaths {
            data_dir: stage.data.clone(),
            home: PathBuf::from("/nonexistent-live-user"),
        };
        let refusal = ForgeProcess::spawn(&spec, &clear_desktop(), &live).await;
        assert!(
            matches!(refusal, Err(EmulatorError::LiveDataDir { .. })),
            "got {:?}",
            refusal.map(|p| p.pid())
        );
        assert!(!marker.exists());
    }
}
