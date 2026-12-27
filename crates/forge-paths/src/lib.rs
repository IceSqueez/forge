use std::path::PathBuf;

use directories::BaseDirs;

pub const MACOS_BUNDLE_ID: &str = "com.icesqueez.forge";

#[cfg(not(target_os = "macos"))]
const APP_DIR_NAME: &str = "forge";

pub const MEDIA_DIR_NAME: &str = "media";

pub const ASSETS_DIR_NAME: &str = "assets";

pub const OVERLAYS_DIR_NAME: &str = "overlays";

pub const TTS_DIR_NAME: &str = "tts";

pub const BACKUPS_DIR_NAME: &str = "backups";

const CRASHES_DIR_NAME: &str = "crashes";

const PROBLEM_REPORTS_DIR_NAME: &str = "reports";

pub const LOGS_DIR_NAME: &str = "logs";

#[expect(
    clippy::expect_used,
    reason = "running without a home directory is unsupported"
)]
fn base_dirs() -> BaseDirs {
    BaseDirs::new().expect("home directory must be discoverable on supported platforms")
}

pub const DATA_DIR_ENV: &str = "FORGE_DATA_DIR";

#[cfg(target_os = "macos")]
pub fn app_segment() -> &'static str {
    MACOS_BUNDLE_ID
}

#[cfg(not(target_os = "macos"))]
pub fn app_segment() -> &'static str {
    APP_DIR_NAME
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        Self::at(resolve_data_dir())
    }

    pub fn at(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_dir.clone()
    }

    pub fn overlays_dir(&self) -> PathBuf {
        self.data_dir.join(OVERLAYS_DIR_NAME)
    }

    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join(MEDIA_DIR_NAME)
    }

    pub fn assets_dir(&self) -> PathBuf {
        self.data_dir.join(ASSETS_DIR_NAME)
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join(LOGS_DIR_NAME)
    }

    pub fn crashes_dir(&self) -> PathBuf {
        self.data_dir.join(CRASHES_DIR_NAME)
    }

    pub fn problem_reports_dir(&self) -> PathBuf {
        self.data_dir.join(PROBLEM_REPORTS_DIR_NAME)
    }
}

fn resolve_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    base_dirs().data_dir().join(app_segment())
}

pub fn data_dir() -> PathBuf {
    resolve_data_dir()
}

pub fn overlays_dir() -> PathBuf {
    AppPaths::resolve().overlays_dir()
}

pub const CREDENTIALS_KEY_FILE_NAME: &str = "credentials-key";

pub const CREDENTIALS_KEY_FILE_ENV: &str = "FORGE_CREDENTIAL_KEY_FILE";

pub fn credentials_key_path_in(data_dir: &std::path::Path) -> PathBuf {
    match std::env::var_os(CREDENTIALS_KEY_FILE_ENV) {
        Some(overridden) => PathBuf::from(overridden),
        None => data_dir.join(CREDENTIALS_KEY_FILE_NAME),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[expect(unsafe_code, reason = "env mutation is unsafe in edition 2024")]
    fn with_env<R>(name: &str, value: Option<&str>, body: impl FnOnce() -> R) -> R {
        let _guard = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = std::env::var_os(name);
        // SAFETY: ENV_LOCK serialises every test in this binary that touches these variables, and every other test in it reads neither.
        unsafe {
            match value {
                Some(v) => std::env::set_var(name, v),
                None => std::env::remove_var(name),
            }
        }
        let result = body();
        // SAFETY: still under ENV_LOCK, restoring the value seen on entry.
        unsafe {
            match previous {
                Some(v) => std::env::set_var(name, v),
                None => std::env::remove_var(name),
            }
        }
        result
    }

    fn with_credentials_key_env<R>(value: Option<&str>, body: impl FnOnce() -> R) -> R {
        with_env(CREDENTIALS_KEY_FILE_ENV, value, body)
    }

    fn default_data_dir() -> PathBuf {
        with_env(DATA_DIR_ENV, None, data_dir)
    }

    mod credentials_key_path_in {
        use super::*;

        #[test]
        fn returns_data_dir_key_file_when_override_unset() {
            let data_dir = Path::new("/srv/forge-data");

            let path = with_credentials_key_env(None, || credentials_key_path_in(data_dir));

            assert_eq!(path, data_dir.join(CREDENTIALS_KEY_FILE_NAME));
        }

        #[test]
        fn returns_override_file_when_override_set() {
            let overridden = "/elsewhere/keys/forge.key";

            let path = with_credentials_key_env(Some(overridden), || {
                credentials_key_path_in(Path::new("/srv/forge-data"))
            });

            assert_eq!(path, PathBuf::from(overridden));
        }
    }

    mod app_paths_at {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::overlays(AppPaths::overlays_dir, "overlays")]
        #[case::media(AppPaths::media_dir, "media")]
        #[case::assets(AppPaths::assets_dir, "assets")]
        #[case::logs(AppPaths::logs_dir, "logs")]
        #[case::crashes(AppPaths::crashes_dir, "crashes")]
        #[case::problem_reports(AppPaths::problem_reports_dir, "reports")]
        fn places_folder_under_root(#[case] folder: fn(&AppPaths) -> PathBuf, #[case] name: &str) {
            let root = PathBuf::from("/srv/forge data");

            let paths = AppPaths::at(root.clone());

            assert_eq!(folder(&paths), root.join(name));
        }

        #[test]
        fn keeps_relative_root_relative() {
            let paths = AppPaths::at(PathBuf::from("portable"));

            assert_eq!(paths.data_dir(), Path::new("portable"));
        }
    }

    mod data_dir {
        use super::*;

        #[test]
        fn returns_override_when_env_set() {
            let overridden = with_env(DATA_DIR_ENV, Some("/srv/forge-data"), data_dir);

            assert_eq!(overridden, PathBuf::from("/srv/forge-data"));
        }

        #[test]
        fn ignores_override_when_env_empty() {
            let empty = with_env(DATA_DIR_ENV, Some(""), data_dir);

            assert_eq!(empty, default_data_dir());
        }

        fn suffix_under_platform_data_dir() -> PathBuf {
            default_data_dir()
                .strip_prefix(base_dirs().data_dir())
                .unwrap()
                .to_path_buf()
        }

        #[cfg(not(target_os = "macos"))]
        #[test]
        fn appends_forge_to_platform_data_dir() {
            assert_eq!(suffix_under_platform_data_dir(), PathBuf::from("forge"));
        }

        #[cfg(target_os = "macos")]
        #[test]
        fn appends_bundle_id_on_macos() {
            assert_eq!(
                suffix_under_platform_data_dir(),
                PathBuf::from(MACOS_BUNDLE_ID)
            );
        }
    }
}
