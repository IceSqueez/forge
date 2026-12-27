use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::EmulatorError;

pub const DATA_DIR_VARIABLE: &str = forge_paths::DATA_DIR_ENV;
pub const KEY_FILE_VARIABLE: &str = forge_paths::CREDENTIALS_KEY_FILE_ENV;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeDataDir {
    path: PathBuf,
}

impl ForgeDataDir {
    pub fn fresh(path: &Path) -> Result<Self, EmulatorError> {
        let unusable = |reason: String| EmulatorError::DataDir {
            path: path.to_owned(),
            reason,
        };
        let path = path.canonicalize().map_err(|e| unusable(e.to_string()))?;
        let mut entries = std::fs::read_dir(&path).map_err(|e| unusable(e.to_string()))?;
        if entries.next().is_some() {
            return Err(EmulatorError::DataDirNotEmpty { path });
        }
        Ok(Self { path })
    }

    pub fn from_forge_environment(
        data_dir: Option<OsString>,
        key_file: Option<OsString>,
    ) -> Result<Self, EmulatorError> {
        if key_file.is_some() {
            return Err(EmulatorError::KeyFileOverride {
                variable: KEY_FILE_VARIABLE,
            });
        }
        let path = data_dir
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .ok_or(EmulatorError::DataDirUnset {
                variable: DATA_DIR_VARIABLE,
            })?;
        if !path.is_absolute() {
            return Err(EmulatorError::DataDir {
                path,
                reason: "path is not absolute".to_owned(),
            });
        }
        Self::fresh(&path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn configure(&self, command: &mut tokio::process::Command) {
        command
            .env(DATA_DIR_VARIABLE, &self.path)
            .env_remove(KEY_FILE_VARIABLE);
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;
    use rstest::rstest;

    mod fresh {
        use super::*;

        #[test]
        fn returns_canonical_path_for_empty_directory() {
            let dir = tempfile::tempdir().unwrap();
            let dotted = dir.path().join(".");
            let data_dir = ForgeDataDir::fresh(&dotted).unwrap();
            assert_eq!(data_dir.path(), dir.path().canonicalize().unwrap());
        }

        #[rstest]
        #[case::database_file(forge_storage::DATABASE_FILE_NAME)]
        #[case::hidden_file(".hidden")]
        fn refuses_directory_holding(#[case] entry: &str) {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(entry), b"").unwrap();
            let refusal = ForgeDataDir::fresh(dir.path());
            assert!(
                matches!(refusal, Err(EmulatorError::DataDirNotEmpty { .. })),
                "got {refusal:?}"
            );
        }

        #[rstest]
        #[case::missing(false)]
        #[case::regular_file(true)]
        fn refuses_path(#[case] create_file: bool) {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("entry");
            if create_file {
                std::fs::write(&path, b"").unwrap();
            }
            let refusal = ForgeDataDir::fresh(&path);
            assert!(
                matches!(&refusal, Err(EmulatorError::DataDir { path: echoed, .. }) if *echoed == path),
                "got {refusal:?}"
            );
        }
    }

    mod forge_environment {
        use super::*;

        #[rstest]
        #[case::unset(None)]
        #[case::empty(Some(OsString::new()))]
        fn refuses_data_dir(#[case] data_dir: Option<OsString>) {
            let refusal = ForgeDataDir::from_forge_environment(data_dir, None);
            assert!(
                matches!(refusal, Err(EmulatorError::DataDirUnset { .. })),
                "got {refusal:?}"
            );
        }

        #[test]
        fn refuses_key_file_override() {
            let dir = tempfile::tempdir().unwrap();
            let refusal = ForgeDataDir::from_forge_environment(
                Some(dir.path().as_os_str().to_owned()),
                Some(OsString::from("/elsewhere/credentials-key")),
            );
            assert!(matches!(
                refusal,
                Err(EmulatorError::KeyFileOverride { .. })
            ));
        }

        #[test]
        fn refuses_relative_data_dir() {
            let refusal =
                ForgeDataDir::from_forge_environment(Some(OsString::from("relative/dir")), None);
            assert!(
                matches!(&refusal, Err(EmulatorError::DataDir { reason, .. }) if reason.contains("absolute")),
                "got {refusal:?}"
            );
        }
    }

    mod configure {
        use super::*;

        fn configured_envs(data_dir: &ForgeDataDir) -> Vec<(OsString, Option<OsString>)> {
            let mut command = tokio::process::Command::new("forge");
            command.env(KEY_FILE_VARIABLE, "/elsewhere/credentials-key");
            data_dir.configure(&mut command);
            command
                .as_std()
                .get_envs()
                .map(|(key, value)| (key.to_owned(), value.map(OsStr::to_owned)))
                .collect()
        }

        #[test]
        fn sets_data_dir_variable() {
            let dir = tempfile::tempdir().unwrap();
            let data_dir = ForgeDataDir::fresh(dir.path()).unwrap();
            let envs = configured_envs(&data_dir);
            assert!(envs.contains(&(
                OsString::from(DATA_DIR_VARIABLE),
                Some(data_dir.path().as_os_str().to_owned())
            )));
        }

        #[test]
        fn removes_key_file_override() {
            let dir = tempfile::tempdir().unwrap();
            let data_dir = ForgeDataDir::fresh(dir.path()).unwrap();
            let envs = configured_envs(&data_dir);
            assert!(envs.contains(&(OsString::from(KEY_FILE_VARIABLE), None)));
        }
    }
}
