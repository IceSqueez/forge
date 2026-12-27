use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::catalog::instance::OverlayInstance;
use crate::catalog::registry::OverlayKindRegistry;
use crate::error::OverlayError;
use crate::files::assets::{
    BADGE_ICON_ASSETS, CONFIG_FILE, MOTION_ASSET, MOTION_SOURCE, RESERVED_DIRECTORY, RUNTIME_ASSET,
    RUNTIME_SOURCE, SAMPLE_FILE,
};
use crate::files::media::{GENERATED_MEDIA_DIRECTORY, MediaIssue, ResolvedMedia};
use crate::render::document::{config_document, sample_document};
use crate::render::show_media::SHOW_MEDIA_DIRECTORY;

pub const GENERATOR_VERSION: u32 = 5;

const MAX_IDENTITY_LEN: usize = 64;

const CREDENTIAL_FIELD: &str = "credential";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterializeReport {
    pub directory: PathBuf,
    pub written: Vec<String>,
    pub preserved: Vec<String>,
    pub missing_overrides: Vec<String>,
    pub media_written: Vec<String>,
    pub media_removed: Vec<String>,
    pub media_sweep_failures: Vec<String>,
    pub media_issues: Vec<MediaIssue>,
}

pub fn ensure_shared_directory(root: &Path) -> Result<PathBuf, OverlayError> {
    let root = ensure_root(root)?;
    let shared = root.join(RESERVED_DIRECTORY);
    reject_symlink(&shared)?;
    create_dir(&shared)?;
    write_atomic(&shared, RUNTIME_ASSET, RUNTIME_SOURCE.as_bytes())?;
    write_atomic(&shared, MOTION_ASSET, MOTION_SOURCE.as_bytes())?;
    for (name, source) in BADGE_ICON_ASSETS {
        write_atomic(&shared, name, source.as_bytes())?;
    }
    Ok(shared)
}

pub fn materialize_overlay(
    root: &Path,
    instance: &OverlayInstance,
    registry: &OverlayKindRegistry,
) -> Result<MaterializeReport, OverlayError> {
    let descriptor = registry
        .get(&instance.kind_id)
        .ok_or_else(|| OverlayError::UnknownKind(instance.kind_id.clone()))?;

    let directory = overlay_directory(root, &instance.id)?;
    let document = config_document(instance, descriptor)?;
    let sample = sample_document(instance, descriptor)?;

    let mut report = MaterializeReport {
        directory: directory.clone(),
        written: Vec::new(),
        preserved: Vec::new(),
        missing_overrides: Vec::new(),
        media_written: Vec::new(),
        media_removed: Vec::new(),
        media_sweep_failures: Vec::new(),
        media_issues: instance.media.issues.clone(),
    };

    write_generated_media(&directory, &instance.media.resolved, &mut report)?;

    for (name, body) in descriptor.page_assets().files() {
        if instance.source_overrides.iter().any(|held| held == name) {
            report.preserved.push(name.to_owned());
            if !directory.join(name).exists() {
                report.missing_overrides.push(name.to_owned());
            }
            continue;
        }
        write_atomic(&directory, name, body.as_bytes())?;
        report.written.push(name.to_owned());
    }

    write_atomic(&directory, CONFIG_FILE, document.as_bytes())?;
    report.written.push(CONFIG_FILE.to_owned());

    write_atomic(&directory, SAMPLE_FILE, sample.as_bytes())?;
    report.written.push(SAMPLE_FILE.to_owned());

    Ok(report)
}

fn write_generated_media(
    directory: &Path,
    resolved: &[ResolvedMedia],
    report: &mut MaterializeReport,
) -> Result<(), OverlayError> {
    let namespace = directory.join(GENERATED_MEDIA_DIRECTORY);
    if resolved.is_empty() && !namespace.exists() {
        return Ok(());
    }

    reject_symlink(&namespace)?;
    create_dir(&namespace)?;

    let mut named = BTreeSet::new();
    for media in resolved {
        named.insert(media.file_name().to_owned());
        if is_regular_file(&namespace.join(media.file_name())) {
            continue;
        }
        write_atomic(&namespace, media.file_name(), media.bytes())?;
        report.media_written.push(media.file_name().to_owned());
    }

    sweep_generated_media(&namespace, &named, report);
    Ok(())
}

pub fn place_show_media(
    root: &Path,
    id: &str,
    media: &[ResolvedMedia],
) -> Result<bool, OverlayError> {
    let Some(directory) = existing_overlay_directory(root, id)? else {
        return Ok(false);
    };
    let namespace = directory.join(SHOW_MEDIA_DIRECTORY);
    reject_symlink(&namespace)?;
    create_dir(&namespace)?;
    for placed in media {
        if is_regular_file(&namespace.join(placed.file_name())) {
            continue;
        }
        write_atomic(&namespace, placed.file_name(), placed.bytes())?;
    }
    Ok(true)
}

pub fn clear_show_media(root: &Path, id: &str) -> Result<(), OverlayError> {
    let Some(directory) = existing_overlay_directory(root, id)? else {
        return Ok(());
    };
    let namespace = directory.join(SHOW_MEDIA_DIRECTORY);
    reject_symlink(&namespace)?;
    match fs::remove_dir_all(&namespace) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(OverlayError::Io {
            path: display(&namespace),
            source,
        }),
    }
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_file())
}

fn sweep_generated_media(
    namespace: &Path,
    named: &BTreeSet<String>,
    report: &mut MaterializeReport,
) {
    let entries = match fs::read_dir(namespace) {
        Ok(entries) => entries,
        Err(error) => {
            report
                .media_sweep_failures
                .push(sweep_failure(namespace, &error));
            return;
        }
    };

    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                report
                    .media_sweep_failures
                    .push(sweep_failure(namespace, &error));
                continue;
            }
        };
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            report.media_sweep_failures.push(display(&path));
            continue;
        };
        if named.contains(&name) {
            continue;
        }
        if !is_regular_file(&path) {
            report.media_sweep_failures.push(display(&path));
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => report.media_removed.push(name),
            Err(error) => report
                .media_sweep_failures
                .push(sweep_failure(&path, &error)),
        }
    }
}

pub fn refresh_config_credential(
    root: &Path,
    id: &str,
    credential: &str,
) -> Result<bool, OverlayError> {
    let Some(resolved) = existing_overlay_directory(root, id)? else {
        return Ok(false);
    };

    let target = resolved.join(CONFIG_FILE);
    reject_symlink(&target)?;
    let existing = match fs::read_to_string(&target) {
        Ok(existing) => existing,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(OverlayError::Io {
                path: display(&target),
                source,
            });
        }
    };

    let mut document: serde_json::Value = serde_json::from_str(&existing)?;
    let Some(fields) = document.as_object_mut() else {
        return Err(OverlayError::ConfigDocumentShape {
            path: display(&resolved),
        });
    };
    fields.insert(
        CREDENTIAL_FIELD.to_owned(),
        serde_json::Value::String(credential.to_owned()),
    );
    let rewritten = serde_json::to_string_pretty(&document)?;
    write_atomic(&resolved, CONFIG_FILE, rewritten.as_bytes())?;
    Ok(true)
}

pub fn remove_overlay_directory(root: &Path, id: &str) -> Result<bool, OverlayError> {
    let Some(resolved) = existing_overlay_directory(root, id)? else {
        return Ok(false);
    };

    fs::remove_dir_all(&resolved).map_err(|source| OverlayError::Io {
        path: display(&resolved),
        source,
    })?;
    Ok(true)
}

pub(crate) fn overlay_directory(root: &Path, id: &str) -> Result<PathBuf, OverlayError> {
    check_identity(id)?;
    let root = ensure_root(root)?;
    let directory = root.join(id);

    reject_symlink(&directory)?;
    create_dir(&directory)?;

    confine_to_root(&root, &directory, canonicalize(&directory)?)
}

pub(crate) fn existing_overlay_directory(
    root: &Path,
    id: &str,
) -> Result<Option<PathBuf>, OverlayError> {
    check_identity(id)?;
    let Some(root) = optional_canonicalize(root)? else {
        return Ok(None);
    };
    let directory = root.join(id);
    reject_symlink(&directory)?;

    let Some(resolved) = optional_canonicalize(&directory)? else {
        return Ok(None);
    };
    confine_to_root(&root, &directory, resolved).map(Some)
}

fn confine_to_root(
    root: &Path,
    directory: &Path,
    resolved: PathBuf,
) -> Result<PathBuf, OverlayError> {
    if resolved.starts_with(root) {
        Ok(resolved)
    } else {
        Err(OverlayError::OutsideRoot {
            path: display(directory),
        })
    }
}

pub(crate) fn check_identity(id: &str) -> Result<(), OverlayError> {
    let safe = !id.is_empty()
        && id.len() <= MAX_IDENTITY_LEN
        && id != RESERVED_DIRECTORY
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');

    if safe {
        Ok(())
    } else {
        Err(OverlayError::UnsafeIdentity(id.to_owned()))
    }
}

fn ensure_root(root: &Path) -> Result<PathBuf, OverlayError> {
    create_dir(root)?;
    canonicalize(root)
}

pub(crate) fn write_atomic(directory: &Path, name: &str, body: &[u8]) -> Result<(), OverlayError> {
    let target = directory.join(name);
    reject_symlink(&target)?;

    forge_durable::write_atomically(&target, body).map_err(|source| OverlayError::Io {
        path: display(&target),
        source,
    })
}

pub(crate) fn reject_symlink(path: &Path) -> Result<(), OverlayError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(OverlayError::SymlinkedPath {
            path: display(path),
        }),
        Ok(_) => Ok(()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(OverlayError::Io {
            path: display(path),
            source,
        }),
    }
}

fn create_dir(path: &Path) -> Result<(), OverlayError> {
    fs::create_dir_all(path).map_err(|source| OverlayError::Io {
        path: display(path),
        source,
    })
}

pub(crate) fn optional_canonicalize(path: &Path) -> Result<Option<PathBuf>, OverlayError> {
    match fs::canonicalize(path) {
        Ok(resolved) => Ok(Some(resolved)),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(OverlayError::Io {
            path: display(path),
            source,
        }),
    }
}

fn canonicalize(path: &Path) -> Result<PathBuf, OverlayError> {
    fs::canonicalize(path).map_err(|source| OverlayError::Io {
        path: display(path),
        source,
    })
}

fn sweep_failure(path: &Path, error: &std::io::Error) -> String {
    format!("{}: {error}", path.display())
}

pub(crate) fn display(path: &Path) -> String {
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn entries(directory: &Path) -> Vec<String> {
        fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn sweep_reports_unlistable_namespace() {
        let directory = TempDir::new().unwrap();
        let namespace = directory.path().join("not-a-directory");
        fs::write(&namespace, b"body").unwrap();
        let mut report = MaterializeReport {
            directory: directory.path().to_path_buf(),
            written: Vec::new(),
            preserved: Vec::new(),
            missing_overrides: Vec::new(),
            media_written: Vec::new(),
            media_removed: Vec::new(),
            media_sweep_failures: Vec::new(),
            media_issues: Vec::new(),
        };

        sweep_generated_media(&namespace, &BTreeSet::new(), &mut report);

        assert_eq!(report.media_sweep_failures.len(), 1);
        assert!(report.media_sweep_failures[0].starts_with(&display(&namespace)));
    }

    #[test]
    fn failed_replace_reports_target() {
        let directory = TempDir::new().unwrap();
        fs::create_dir(directory.path().join("occupied")).unwrap();

        let result = write_atomic(directory.path(), "occupied", b"body");

        assert!(
            matches!(&result, Err(OverlayError::Io { path, .. }) if path.ends_with("occupied")),
            "{result:?}"
        );
    }

    #[test]
    fn failed_replace_leaves_no_staged_file() {
        let directory = TempDir::new().unwrap();
        fs::create_dir(directory.path().join("occupied")).unwrap();

        write_atomic(directory.path(), "occupied", b"body")
            .expect_err("a directory blocks the replace");

        assert_eq!(entries(directory.path()), ["occupied"]);
    }
}
