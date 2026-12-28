use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use tokio::process::Command;

use crate::EmulatorError;
use crate::fixture::ForgeDataDir;

pub const DEFAULT_LOG_DIRECTIVES: &str = "info,forge=debug";

pub const INHERITED_VARIABLES: [&str; 20] = [
    "PATH",
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_DESKTOP",
    "XDG_DATA_DIRS",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "DBUS_SESSION_BUS_ADDRESS",
    "XCURSOR_THEME",
    "XCURSOR_SIZE",
    "GDK_SCALE",
    "__GLX_VENDOR_LIBRARY_NAME",
    "__EGL_VENDOR_LIBRARY_FILENAMES",
    "VK_ICD_FILENAMES",
    "VK_DRIVER_FILES",
    "MESA_LOADER_DRIVER_OVERRIDE",
    "LIBGL_ALWAYS_SOFTWARE",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeCommand {
    pub program: PathBuf,
    pub args: Vec<OsString>,
}

impl ForgeCommand {
    pub fn binary(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct KickClient {
    pub client_id: String,
    pub client_secret: String,
}

impl std::fmt::Debug for KickClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KickClient")
            .field("client_id", &self.client_id)
            .field("client_secret", &crate::vocabulary::REDACTED)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct LaunchSpec {
    pub forge: ForgeCommand,
    pub data_dir: ForgeDataDir,
    pub home: PathBuf,
    pub twitch_client_id: Option<String>,
    pub kick_client: Option<KickClient>,
    pub endpoint_overrides: Vec<(&'static str, String)>,
    pub log_directives: String,
}

impl LaunchSpec {
    pub(crate) fn validate(&self) -> Result<(), EmulatorError> {
        let invalid = |reason: String| EmulatorError::InvalidLaunch { reason };
        if !self.home.is_absolute() {
            return Err(invalid(format!(
                "scratch home {} is not absolute",
                self.home.display()
            )));
        }
        for (variable, _) in &self.endpoint_overrides {
            if !crate::endpoint_surfaces()
                .iter()
                .any(|surface| surface.env_var() == *variable)
            {
                return Err(invalid(format!(
                    "`{variable}` is not a forge endpoint-override variable"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn configure_environment<K, V>(
        &self,
        command: &mut Command,
        inherited: impl IntoIterator<Item = (K, V)>,
    ) where
        K: AsRef<OsStr>,
        V: AsRef<OsStr>,
    {
        command.env_clear();
        for (key, value) in inherited {
            if INHERITED_VARIABLES
                .iter()
                .any(|allowed| OsStr::new(allowed) == key.as_ref())
            {
                command.env(key, value);
            }
        }
        command
            .env("HOME", &self.home)
            .env("XDG_DATA_HOME", self.home.join(".local/share"))
            .env("XDG_CONFIG_HOME", self.home.join(".config"))
            .env("XDG_CACHE_HOME", self.home.join(".cache"))
            .env("XDG_STATE_HOME", self.home.join(".local/state"))
            .env("LANG", "C.UTF-8")
            .env("NO_COLOR", "1")
            .env("RUST_BACKTRACE", "1")
            .env("RUST_LOG", &self.log_directives);
        if let Some(client_id) = &self.twitch_client_id {
            command.env(forge_platform_twitch::TWITCH_CLIENT_ID_ENV, client_id);
        }
        if let Some(kick) = &self.kick_client {
            command
                .env(forge_platform_kick::KICK_CLIENT_ID_ENV, &kick.client_id)
                .env(
                    forge_platform_kick::KICK_CLIENT_SECRET_ENV,
                    &kick.client_secret,
                );
        }
        for (variable, url) in &self.endpoint_overrides {
            command.env(variable, url);
        }
        self.data_dir.configure(command);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_platform_kick::{KICK_CLIENT_ID_ENV, KICK_CLIENT_SECRET_ENV};
    use forge_platform_twitch::TWITCH_CLIENT_ID_ENV;

    use super::*;
    use crate::fixture::DATA_DIR_VARIABLE;

    fn spec(data: &std::path::Path, home: PathBuf) -> LaunchSpec {
        LaunchSpec {
            forge: ForgeCommand::binary("/nonexistent/forge"),
            data_dir: ForgeDataDir::fresh(data).unwrap(),
            home,
            twitch_client_id: Some("fixtureclient".to_owned()),
            kick_client: None,
            endpoint_overrides: vec![(
                forge_platform_twitch::endpoint_surfaces::TWITCH_API.env_var(),
                "http://127.0.0.1:1".to_owned(),
            )],
            log_directives: DEFAULT_LOG_DIRECTIVES.to_owned(),
        }
    }

    fn configured(spec: &LaunchSpec, inherited: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut command = Command::new("forge");
        spec.configure_environment(&mut command, inherited.iter().copied());
        command
            .as_std()
            .get_envs()
            .filter_map(|(key, value)| {
                Some((
                    key.to_str()?.to_owned(),
                    value?.to_str().unwrap().to_owned(),
                ))
            })
            .collect()
    }

    fn scratch_spec(data: &tempfile::TempDir) -> LaunchSpec {
        spec(data.path(), PathBuf::from("/scratch/home"))
    }

    mod environment {
        use super::*;

        const SESSION: &[(&str, &str)] = &[
            ("WAYLAND_DISPLAY", "wayland-1"),
            ("HYPRLAND_INSTANCE_SIGNATURE", "sig"),
            (KICK_CLIENT_SECRET_ENV, "real-secret"),
            ("FORGE_YOUTUBE_API_BASE_URL", "http://127.0.0.1:9"),
            ("CARGO_HOME", "/home/user/.cargo"),
            ("SSH_AUTH_SOCK", "/run/user/1000/ssh"),
        ];

        fn picked<'a>(
            env: &'a BTreeMap<String, String>,
            variables: &[&'a str],
        ) -> BTreeMap<&'a str, &'a str> {
            variables
                .iter()
                .filter_map(|variable| Some((*variable, env.get(*variable)?.as_str())))
                .collect()
        }

        #[test]
        fn inherits_only_allowlisted_session_variables() {
            let data = tempfile::tempdir().unwrap();
            let env = configured(&scratch_spec(&data), SESSION);
            let session: Vec<&str> = SESSION.iter().map(|(variable, _)| *variable).collect();
            assert_eq!(
                picked(&env, &session),
                BTreeMap::from([
                    ("HYPRLAND_INSTANCE_SIGNATURE", "sig"),
                    ("WAYLAND_DISPLAY", "wayland-1"),
                ])
            );
        }

        #[test]
        fn points_every_home_variable_into_scratch_home() {
            let data = tempfile::tempdir().unwrap();
            let env = configured(
                &scratch_spec(&data),
                &[
                    ("HOME", "/home/user"),
                    ("XDG_DATA_HOME", "/home/user/.local/share"),
                    ("XDG_CONFIG_HOME", "/home/user/.config"),
                ],
            );
            assert_eq!(
                picked(
                    &env,
                    &[
                        "HOME",
                        "XDG_DATA_HOME",
                        "XDG_CONFIG_HOME",
                        "XDG_CACHE_HOME",
                        "XDG_STATE_HOME",
                    ]
                ),
                BTreeMap::from([
                    ("HOME", "/scratch/home"),
                    ("XDG_CACHE_HOME", "/scratch/home/.cache"),
                    ("XDG_CONFIG_HOME", "/scratch/home/.config"),
                    ("XDG_DATA_HOME", "/scratch/home/.local/share"),
                    ("XDG_STATE_HOME", "/scratch/home/.local/state"),
                ])
            );
        }

        #[test]
        fn sets_every_launch_variable() {
            let data = tempfile::tempdir().unwrap();
            let env = configured(&scratch_spec(&data), &[]);
            assert_eq!(
                picked(
                    &env,
                    &[
                        TWITCH_CLIENT_ID_ENV,
                        "FORGE_TWITCH_API_BASE_URL",
                        "RUST_LOG",
                        "NO_COLOR",
                    ]
                ),
                BTreeMap::from([
                    (TWITCH_CLIENT_ID_ENV, "fixtureclient"),
                    ("FORGE_TWITCH_API_BASE_URL", "http://127.0.0.1:1"),
                    ("RUST_LOG", DEFAULT_LOG_DIRECTIVES),
                    ("NO_COLOR", "1"),
                ])
            );
        }

        #[test]
        fn sets_data_dir_variable() {
            let data = tempfile::tempdir().unwrap();
            let spec = scratch_spec(&data);
            let env = configured(&spec, &[]);
            assert_eq!(
                env.get(DATA_DIR_VARIABLE).map(String::as_str),
                spec.data_dir.path().to_str()
            );
        }

        #[test]
        fn omits_client_id_without_twitch_account() {
            let data = tempfile::tempdir().unwrap();
            let mut spec = scratch_spec(&data);
            spec.twitch_client_id = None;
            let env = configured(&spec, &[(TWITCH_CLIENT_ID_ENV, "inherited")]);
            assert!(!env.contains_key(TWITCH_CLIENT_ID_ENV), "{env:?}");
        }

        #[test]
        fn takes_kick_client_from_fixture() {
            let data = tempfile::tempdir().unwrap();
            let mut spec = scratch_spec(&data);
            spec.kick_client = Some(KickClient {
                client_id: "fixturekick".to_owned(),
                client_secret: "fixture-kick-secret".to_owned(),
            });
            let env = configured(
                &spec,
                &[
                    (KICK_CLIENT_ID_ENV, "real-id"),
                    (KICK_CLIENT_SECRET_ENV, "real-secret"),
                ],
            );
            assert_eq!(
                (
                    env.get(KICK_CLIENT_ID_ENV).map(String::as_str),
                    env.get(KICK_CLIENT_SECRET_ENV).map(String::as_str),
                ),
                (Some("fixturekick"), Some("fixture-kick-secret"))
            );
        }
    }

    mod kick_client {
        use super::*;

        #[test]
        fn debug_omits_secret() {
            let client = KickClient {
                client_id: "fixturekick".to_owned(),
                client_secret: "fixture-kick-secret".to_owned(),
            };
            let rendered = format!("{client:?}");
            assert!(!rendered.contains("fixture-kick-secret"), "{rendered}");
        }
    }

    mod validate {
        use super::*;

        #[test]
        fn refuses_override_names_outside_forge_surfaces() {
            let data = tempfile::tempdir().unwrap();
            let mut spec = scratch_spec(&data);
            spec.endpoint_overrides = vec![("LD_PRELOAD", "/tmp/evil.so".to_owned())];
            assert!(matches!(
                spec.validate(),
                Err(EmulatorError::InvalidLaunch { reason }) if reason.contains("LD_PRELOAD")
            ));
        }

        #[test]
        fn refuses_relative_scratch_home() {
            let data = tempfile::tempdir().unwrap();
            let spec = spec(data.path(), PathBuf::from("scratch/home"));
            assert!(matches!(
                spec.validate(),
                Err(EmulatorError::InvalidLaunch { .. })
            ));
        }
    }
}
