use std::path::{Path, PathBuf};

use directories::BaseDirs;

use crate::EmulatorError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePaths {
    pub data_dir: PathBuf,
    pub home: PathBuf,
}

impl LivePaths {
    pub fn discover() -> Result<Self, EmulatorError> {
        let base = BaseDirs::new().ok_or_else(|| EmulatorError::InvalidLaunch {
            reason: "the real home directory cannot be resolved, so the live data directory cannot be ruled out".to_owned(),
        })?;
        Ok(Self {
            data_dir: base.data_dir().join(forge_paths::app_segment()),
            home: base.home_dir().to_owned(),
        })
    }

    pub fn refuse_overlap(&self, data_dir: &Path, home: &Path) -> Result<(), EmulatorError> {
        let live_data = resolved(&self.data_dir);
        let fixture_data = resolved(data_dir);
        if fixture_data.starts_with(&live_data) || live_data.starts_with(&fixture_data) {
            return Err(EmulatorError::LiveDataDir { path: fixture_data });
        }
        let scratch_home = resolved(home);
        if resolved(&self.home).starts_with(&scratch_home) {
            return Err(EmulatorError::LiveHome { path: scratch_home });
        }
        Ok(())
    }
}

fn resolved(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    for ancestor in absolute.ancestors() {
        if let Ok(real) = ancestor.canonicalize() {
            return match absolute.strip_prefix(ancestor) {
                Ok(missing) if !missing.as_os_str().is_empty() => real.join(missing),
                _ => real,
            };
        }
    }
    absolute
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn live() -> LivePaths {
        LivePaths {
            data_dir: PathBuf::from("/nonexistent-user/.local/share/forge"),
            home: PathBuf::from("/nonexistent-user"),
        }
    }

    mod guard {
        use super::*;

        #[rstest]
        #[case::apart_from_live_paths(
            "/nonexistent-run/attempt-1/data",
            "/nonexistent-run/attempt-1/home"
        )]
        #[case::home_inside_real_home("/nonexistent-user/runs/data", "/nonexistent-user/runs/home")]
        fn accepts_scratch_path(#[case] data_dir: &str, #[case] home_dir: &str) {
            let refusal = live().refuse_overlap(Path::new(data_dir), Path::new(home_dir));
            assert!(refusal.is_ok(), "got {refusal:?}");
        }

        #[rstest]
        #[case::equal("/nonexistent-user/.local/share/forge")]
        #[case::nested("/nonexistent-user/.local/share/forge/nested")]
        #[case::ancestor("/nonexistent-user/.local/share")]
        fn refuses_data_dir(#[case] data_dir: &str) {
            let refusal = live().refuse_overlap(Path::new(data_dir), Path::new("/scratch/home"));
            assert!(
                matches!(&refusal, Err(EmulatorError::LiveDataDir { path }) if path == Path::new(data_dir)),
                "got {refusal:?}"
            );
        }

        #[rstest]
        #[case::equal("/nonexistent-user")]
        #[case::ancestor("/")]
        fn refuses_scratch_home(#[case] home: &str) {
            let refusal = live().refuse_overlap(Path::new("/scratch/data"), Path::new(home));
            assert!(
                matches!(refusal, Err(EmulatorError::LiveHome { .. })),
                "got {refusal:?}"
            );
        }

        #[cfg(unix)]
        #[rstest]
        #[case::alias("")]
        #[case::uncreated_child("attempt-1/data")]
        fn refuses_symlinked_data_dir(#[case] below_alias: &str) {
            let root = tempfile::tempdir().unwrap();
            let real = root.path().join("share/forge");
            std::fs::create_dir_all(&real).unwrap();
            let alias = root.path().join("alias");
            std::os::unix::fs::symlink(&real, &alias).unwrap();
            let live = LivePaths {
                data_dir: real,
                home: PathBuf::from("/nonexistent-user"),
            };
            let refusal = live.refuse_overlap(&alias.join(below_alias), Path::new("/scratch/home"));
            assert!(
                matches!(refusal, Err(EmulatorError::LiveDataDir { .. })),
                "got {refusal:?}"
            );
        }
    }
}
