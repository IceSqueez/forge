use std::path::{Component, Path, PathBuf};

const DRIVE_SEPARATOR: u8 = b':';

#[derive(Debug)]
pub enum SandboxRefusal {
    Empty,
    Absolute,
    Parent,
    Escapes,
    Io(std::io::Error),
}

pub async fn resolve_sandboxed(root: &Path, rel: &str) -> Result<PathBuf, SandboxRefusal> {
    if rel.trim().is_empty() {
        return Err(SandboxRefusal::Empty);
    }
    if is_rooted(rel) {
        return Err(SandboxRefusal::Absolute);
    }
    let candidate = PathBuf::from(rel);
    for component in candidate.components() {
        match component {
            Component::ParentDir => {
                return Err(SandboxRefusal::Parent);
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err(SandboxRefusal::Absolute);
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }

    tokio::fs::create_dir_all(root)
        .await
        .map_err(SandboxRefusal::Io)?;
    let canon_root = tokio::fs::canonicalize(root)
        .await
        .map_err(SandboxRefusal::Io)?;

    let mut canon_prefix = canon_root.clone();
    let mut remaining = candidate.components().peekable();
    while let Some(component) = remaining.peek().copied() {
        let probe = canon_prefix.join(component.as_os_str());
        match tokio::fs::canonicalize(&probe).await {
            Ok(canon_probe) => {
                if !canon_probe.starts_with(&canon_root) {
                    return Err(SandboxRefusal::Escapes);
                }
                canon_prefix = canon_probe;
                remaining.next();
            }
            Err(_) => {
                if is_symlink(&probe).await {
                    return Err(SandboxRefusal::Escapes);
                }
                break;
            }
        }
    }

    let tail: PathBuf = remaining.collect();
    if tail.as_os_str().is_empty() {
        return Ok(canon_prefix);
    }
    Ok(canon_prefix.join(tail))
}

fn is_rooted(rel: &str) -> bool {
    let drive_letter = matches!(
        rel.as_bytes(),
        [letter, DRIVE_SEPARATOR, ..] if letter.is_ascii_alphabetic()
    );
    rel.starts_with('/') || rel.starts_with('\\') || drive_letter
}

async fn is_symlink(path: &Path) -> bool {
    tokio::fs::symlink_metadata(path)
        .await
        .is_ok_and(|meta| meta.file_type().is_symlink())
}
