use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;

use crate::EmulatorError;

const HYPRCTL: &str = "hyprctl";
const CLIENTS_QUERY: [&str; 2] = ["clients", "-j"];
const GAME_CLASS_PREFIXES: [&str; 2] = ["steam_app_", "gamescope"];
const FULLSCREEN_MODE: f64 = 2.0;
const DEFAULT_PROBE_DEADLINE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct GameGuard {
    probe: HyprlandProbe,
    allow_over_game: bool,
}

impl GameGuard {
    pub fn system() -> Self {
        Self::probing(HyprlandProbe::system())
    }

    pub fn probing(probe: HyprlandProbe) -> Self {
        Self {
            probe,
            allow_over_game: false,
        }
    }

    pub fn allow_over_game(mut self) -> Self {
        self.allow_over_game = true;
        self
    }

    pub async fn ensure_no_game(&self) -> Result<(), EmulatorError> {
        if self.allow_over_game {
            return Ok(());
        }
        self.probe.ensure_no_game().await
    }
}

#[derive(Debug, Clone)]
pub struct HyprlandProbe {
    program: PathBuf,
    args: Vec<OsString>,
    deadline: Duration,
}

impl HyprlandProbe {
    pub fn system() -> Self {
        Self::command(HYPRCTL, Vec::new())
    }

    pub fn command(program: impl Into<PathBuf>, args: Vec<OsString>) -> Self {
        Self {
            program: program.into(),
            args,
            deadline: DEFAULT_PROBE_DEADLINE,
        }
    }

    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    pub async fn ensure_no_game(&self) -> Result<(), EmulatorError> {
        let unreadable = |reason: String| EmulatorError::GameStateUnreadable { reason };
        let mut command = Command::new(&self.program);
        command
            .args(&self.args)
            .args(CLIENTS_QUERY)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let child = command
            .spawn()
            .map_err(|e| unreadable(format!("{}: {e}", self.program.display())))?;
        let output = tokio::time::timeout(self.deadline, child.wait_with_output())
            .await
            .map_err(|_| unreadable(format!("no answer within {:?}", self.deadline)))?
            .map_err(|e| unreadable(e.to_string()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(unreadable(format!("{}: {}", output.status, stderr.trim())));
        }
        assess_hyprland_clients(&output.stdout)
    }
}

pub fn assess_hyprland_clients(json: &[u8]) -> Result<(), EmulatorError> {
    let unreadable = |reason: &str| EmulatorError::GameStateUnreadable {
        reason: reason.to_owned(),
    };
    let clients: Value =
        serde_json::from_slice(json).map_err(|_| unreadable("client list is not JSON"))?;
    let Value::Array(clients) = clients else {
        return Err(unreadable("client list is not a JSON array"));
    };
    let mut games = BTreeSet::new();
    for client in &clients {
        let Value::Object(client) = client else {
            return Err(unreadable("a client entry is not a JSON object"));
        };
        let class = match client.get("class") {
            None | Some(Value::Null) => "",
            Some(Value::String(class)) => class.as_str(),
            Some(_) => return Err(unreadable("a client class is not a string")),
        };
        let fullscreen = match client.get("fullscreen") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(Value::Bool(true)) => true,
            Some(Value::Number(mode)) => mode.as_f64().is_some_and(|mode| mode >= FULLSCREEN_MODE),
            Some(_) => return Err(unreadable("a client fullscreen state is not a number")),
        };
        let game_class = GAME_CLASS_PREFIXES
            .iter()
            .any(|prefix| class.starts_with(prefix));
        if fullscreen || game_class {
            games.insert(class.to_owned());
        }
    }
    if games.is_empty() {
        return Ok(());
    }
    Err(EmulatorError::GameInProgress {
        windows: games.into_iter().collect::<Vec<_>>().join(", "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn assess(json: &str) -> Result<(), EmulatorError> {
        assess_hyprland_clients(json.as_bytes())
    }

    fn refused_windows(json: &str) -> String {
        match assess(json) {
            Err(EmulatorError::GameInProgress { windows }) => windows,
            other => panic!("expected a game refusal, got {other:?}"),
        }
    }

    mod verdict {
        use super::*;

        #[rstest]
        #[case::no_windows("[]")]
        #[case::terminal(r#"[{"class": "com.mitchellh.ghostty", "fullscreen": 0}]"#)]
        #[case::maximised_browser(r#"[{"class": "firefox", "fullscreen": 1}]"#)]
        #[case::null_fields(r#"[{"class": null, "fullscreen": null}, {}]"#)]
        #[case::boolean_not_fullscreen(r#"[{"class": "kitty", "fullscreen": false}]"#)]
        #[case::steam_app_infix(r#"[{"class": "my_steam_app_notes", "fullscreen": 0}]"#)]
        #[case::capitalised_gamescope(r#"[{"class": "Gamescope", "fullscreen": 0}]"#)]
        fn clears_desktop(#[case] json: &str) {
            assert!(assess(json).is_ok());
        }

        #[rstest]
        #[case::one_cleared("1", false)]
        #[case::just_under_two_cleared("1.9", false)]
        #[case::two_refused("2", true)]
        #[case::three_refused("3", true)]
        fn fullscreen_mode(#[case] mode: &str, #[case] refused: bool) {
            let json = format!(r#"[{{"class": "mpv", "fullscreen": {mode}}}]"#);
            assert_eq!(
                matches!(assess(&json), Err(EmulatorError::GameInProgress { .. })),
                refused
            );
        }

        #[rstest]
        #[case::steam_app("steam_app_570")]
        #[case::gamescope("gamescope")]
        fn refuses_game_class(#[case] class: &str) {
            let json = format!(r#"[{{"class": "{class}", "fullscreen": 0}}]"#);
            assert_eq!(refused_windows(&json), class);
        }

        #[test]
        fn refuses_boolean_fullscreen() {
            let json = r#"[{"class": "legacy-player", "fullscreen": true}]"#;
            assert_eq!(refused_windows(json), "legacy-player");
        }

        #[test]
        fn names_each_window_once() {
            let json = r#"[
                {"class": "steam_app_570", "fullscreen": 0},
                {"class": "gamescope", "fullscreen": 0},
                {"class": "steam_app_570", "fullscreen": 2},
                {"class": "legacy-player", "fullscreen": true},
                {"class": "kitty", "fullscreen": 0}
            ]"#;
            assert_eq!(
                refused_windows(json),
                "gamescope, legacy-player, steam_app_570"
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::not_json("not json")]
        #[case::object_not_list(r#"{"class": "kitty"}"#)]
        #[case::string_entry(r#"["kitty"]"#)]
        #[case::numeric_class(r#"[{"class": 7, "fullscreen": 0}]"#)]
        #[case::text_fullscreen(r#"[{"class": "kitty", "fullscreen": "2"}]"#)]
        fn fails_closed_on(#[case] json: &str) {
            let refusal = assess(json);
            assert!(
                matches!(refusal, Err(EmulatorError::GameStateUnreadable { .. })),
                "got {refusal:?}"
            );
        }
    }

    #[cfg(unix)]
    mod allowed_guard {
        use super::*;

        fn shell_probe(script: String) -> HyprlandProbe {
            HyprlandProbe::command("/bin/sh", vec!["-c".into(), script.into(), "sh".into()])
        }

        #[tokio::test]
        async fn clears_over_game() {
            let probe =
                shell_probe(r#"printf '[{"class":"steam_app_570","fullscreen":2}]'"#.to_owned());
            let allowed = GameGuard::probing(probe)
                .allow_over_game()
                .ensure_no_game()
                .await;
            assert!(allowed.is_ok(), "got {allowed:?}");
        }

        #[tokio::test]
        async fn never_runs_probe() {
            let dir = tempfile::tempdir().unwrap();
            let marker = dir.path().join("probe-ran");
            let probe = shell_probe(format!("touch '{}'; printf '[]'", marker.display()));
            GameGuard::probing(probe)
                .allow_over_game()
                .ensure_no_game()
                .await
                .unwrap();
            assert!(!marker.exists());
        }
    }

    #[cfg(unix)]
    mod probe {
        use super::*;

        #[rstest]
        #[case::hyprctl_fails(HyprlandProbe::command(
            "/bin/sh",
            vec!["-c".into(), "echo no socket >&2; exit 3".into(), "sh".into()],
        ))]
        #[case::hyprctl_missing(HyprlandProbe::command("/nonexistent/hyprctl", Vec::new()))]
        #[tokio::test]
        async fn refuses_when(#[case] probe: HyprlandProbe) {
            let refusal = probe.ensure_no_game().await;
            assert!(
                matches!(refusal, Err(EmulatorError::GameStateUnreadable { .. })),
                "got {refusal:?}"
            );
        }

        #[tokio::test]
        async fn refuses_at_deadline_when_silent() {
            let probe = HyprlandProbe::command(
                "/bin/sh",
                vec!["-c".into(), "exec sleep 30".into(), "sh".into()],
            )
            .with_deadline(Duration::from_millis(200));
            let refusal = tokio::time::timeout(Duration::from_secs(10), probe.ensure_no_game())
                .await
                .expect("probe deadline is enforced");
            assert!(matches!(
                refusal,
                Err(EmulatorError::GameStateUnreadable { .. })
            ));
        }

        #[tokio::test]
        async fn passes_clients_query_to_hyprctl() {
            let probe = HyprlandProbe::command(
                "/bin/sh",
                vec![
                    "-c".into(),
                    r#"[ "$1 $2" = "clients -j" ] && printf '[]' || exit 9"#.into(),
                    "sh".into(),
                ],
            );
            assert!(probe.ensure_no_game().await.is_ok());
        }
    }
}
