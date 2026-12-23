use std::io;
use std::path::{Path, PathBuf};

use forge_registry::{SandboxRefusal, resolve_sandboxed};
use tempfile::TempDir;

fn files_root(base: &Path) -> io::Result<PathBuf> {
    let root = base.join("files");
    std::fs::create_dir_all(&root)?;
    Ok(root)
}

fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, bytes)
}

#[tokio::test]
async fn blank_paths_are_refused_as_empty() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();
    for rel in ["", "   ", "\t"] {
        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();
        assert!(
            matches!(refusal, SandboxRefusal::Empty),
            "{rel:?}: {refusal:?}"
        );
    }
}

#[tokio::test]
async fn rooted_paths_in_any_os_syntax_are_refused_as_absolute() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();
    write(&root.join("clip.png"), &[1]).unwrap();
    let inside = root.join("clip.png").to_str().unwrap().to_owned();
    for rel in [
        inside.as_str(),
        "/etc/hostname",
        "\\clip.png",
        "\\\\server\\share\\clip.png",
        "C:\\clip.png",
        "c:clip.png",
    ] {
        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();
        assert!(
            matches!(refusal, SandboxRefusal::Absolute),
            "{rel:?}: {refusal:?}"
        );
    }
}

#[tokio::test]
async fn a_digit_before_a_colon_is_a_plain_relative_name() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();

    let resolved = resolve_sandboxed(&root, "1:clip.png").await;

    assert_eq!(
        resolved.ok(),
        Some(std::fs::canonicalize(&root).unwrap().join("1:clip.png"))
    );
}

#[tokio::test]
async fn any_parent_component_is_refused_even_when_it_resolves_inside() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();
    write(&root.join("clips").join("clip.png"), &[1]).unwrap();
    for rel in ["..", "../secret.png", "clips/../clips/clip.png", "clips/.."] {
        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();
        assert!(
            matches!(refusal, SandboxRefusal::Parent),
            "{rel:?}: {refusal:?}"
        );
    }
}

#[tokio::test]
async fn an_existing_nested_file_resolves_to_its_canonical_path() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();
    let file = root.join("clips").join("today").join("clip.png");
    write(&file, &[1]).unwrap();

    let resolved = resolve_sandboxed(&root, "./clips/today/clip.png").await;

    assert_eq!(resolved.ok(), Some(std::fs::canonicalize(&file).unwrap()));
}

#[tokio::test]
async fn a_unicode_file_name_resolves_inside_the_root() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();
    let file = root.join("кліпи").join("момент 🎬.png");
    write(&file, &[1]).unwrap();

    let resolved = resolve_sandboxed(&root, "кліпи/момент 🎬.png").await;

    assert_eq!(resolved.ok(), Some(std::fs::canonicalize(&file).unwrap()));
}

#[tokio::test]
async fn a_path_that_does_not_exist_yet_resolves_under_the_canonical_root() {
    let temp = TempDir::new().unwrap();
    let root = files_root(temp.path()).unwrap();
    std::fs::create_dir_all(root.join("clips")).unwrap();

    let resolved = resolve_sandboxed(&root, "clips/new/later.txt").await;

    assert_eq!(
        resolved.ok(),
        Some(
            std::fs::canonicalize(&root)
                .unwrap()
                .join("clips")
                .join("new")
                .join("later.txt")
        )
    );
}

#[tokio::test]
async fn a_missing_root_is_created() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("files");

    let resolved = resolve_sandboxed(&root, "clip.png").await;

    assert!(root.is_dir());
    assert_eq!(
        resolved.ok(),
        Some(std::fs::canonicalize(&root).unwrap().join("clip.png"))
    );
}

#[tokio::test]
async fn a_root_that_is_a_regular_file_is_an_io_refusal() {
    let temp = TempDir::new().unwrap();
    let root = temp.path().join("files");
    write(&root, &[1]).unwrap();

    let refusal = resolve_sandboxed(&root, "clip.png").await.unwrap_err();

    assert!(matches!(refusal, SandboxRefusal::Io(_)), "{refusal:?}");
}

#[cfg(unix)]
mod links {
    use std::os::unix::fs::symlink;

    use super::*;

    #[tokio::test]
    async fn a_link_to_an_outside_file_is_refused_as_an_escape() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();
        let root = base.join("files");
        write(&base.join("secret.png"), &[7]).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        symlink(base.join("secret.png"), root.join("clip.png")).unwrap();

        let refusal = resolve_sandboxed(&root, "clip.png").await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Escapes), "{refusal:?}");
    }

    #[tokio::test]
    async fn a_path_through_a_link_to_an_outside_folder_is_refused_even_for_a_new_file() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();
        let root = base.join("files");
        write(&base.join("outside").join("secret.png"), &[7]).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        symlink(base.join("outside"), root.join("clips")).unwrap();
        for rel in ["clips/secret.png", "clips/new.png", "clips/new/deeper.png"] {
            let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();
            assert!(
                matches!(refusal, SandboxRefusal::Escapes),
                "{rel:?}: {refusal:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_broken_link_is_refused_as_an_escape_wherever_it_sits() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        std::fs::create_dir_all(root.join("clips")).unwrap();
        symlink(
            root.join("gone.png"),
            root.join("clips").join("dangling.png"),
        )
        .unwrap();
        symlink(root.join("gone"), root.join("dangling-dir")).unwrap();
        for rel in ["clips/dangling.png", "dangling-dir/clip.png"] {
            let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();
            assert!(
                matches!(refusal, SandboxRefusal::Escapes),
                "{rel:?}: {refusal:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_link_that_stays_inside_the_root_resolves_to_its_target() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        let target = root.join("clips").join("real.png");
        write(&target, &[1]).unwrap();
        symlink(&target, root.join("alias.png")).unwrap();

        let resolved = resolve_sandboxed(&root, "alias.png").await;

        assert_eq!(resolved.ok(), Some(std::fs::canonicalize(&target).unwrap()));
    }

    #[tokio::test]
    async fn a_root_reached_through_a_link_still_confines_paths_to_its_target() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();
        let real = base.join("real-files");
        write(&real.join("clip.png"), &[1]).unwrap();
        symlink(&real, base.join("files")).unwrap();

        let resolved = resolve_sandboxed(&base.join("files"), "clip.png").await;

        assert_eq!(
            resolved.ok(),
            Some(std::fs::canonicalize(real.join("clip.png")).unwrap())
        );
    }
}
