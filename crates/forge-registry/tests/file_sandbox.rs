use std::io;
use std::path::{Path, PathBuf};

use forge_registry::{SandboxRefusal, resolve_sandboxed};
use rstest::rstest;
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

mod refusal {
    use super::*;

    #[rstest]
    #[case::empty("")]
    #[case::spaces("   ")]
    #[case::tab("\t")]
    #[tokio::test]
    async fn blank_path_is_refused_as_empty(#[case] rel: &str) {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();

        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Empty), "{refusal:?}");
    }

    #[rstest]
    #[case::unix_root("/etc/hostname")]
    #[case::backslash_root("\\clip.png")]
    #[case::unc_share("\\\\server\\share\\clip.png")]
    #[case::drive_root("C:\\clip.png")]
    #[case::drive_relative("c:clip.png")]
    #[tokio::test]
    async fn rooted_path_is_refused_as_absolute(#[case] rel: &str) {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();

        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Absolute), "{refusal:?}");
    }

    #[tokio::test]
    async fn absolute_path_pointing_inside_root_is_refused_as_absolute() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        write(&root.join("clip.png"), &[1]).unwrap();
        let inside = root.join("clip.png").to_str().unwrap().to_owned();

        let refusal = resolve_sandboxed(&root, &inside).await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Absolute), "{refusal:?}");
    }

    #[rstest]
    #[case::bare_parent("..")]
    #[case::leading_parent("../secret.png")]
    #[case::parent_resolving_inside("clips/../clips/clip.png")]
    #[case::trailing_parent("clips/..")]
    #[tokio::test]
    async fn parent_component_is_refused_even_when_it_resolves_inside(#[case] rel: &str) {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        write(&root.join("clips").join("clip.png"), &[1]).unwrap();

        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Parent), "{refusal:?}");
    }

    #[tokio::test]
    async fn root_that_is_regular_file_is_io_refusal() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("files");
        write(&root, &[1]).unwrap();

        let refusal = resolve_sandboxed(&root, "clip.png").await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Io(_)), "{refusal:?}");
    }
}

mod resolution {
    use super::*;

    #[tokio::test]
    async fn digit_before_colon_is_plain_relative_name() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();

        let resolved = resolve_sandboxed(&root, "1:clip.png").await;

        assert_eq!(
            resolved.ok(),
            Some(std::fs::canonicalize(&root).unwrap().join("1:clip.png"))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn backslash_parent_is_literal_file_name_inside_root_on_unix() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        std::fs::create_dir_all(root.join("clips")).unwrap();

        let resolved = resolve_sandboxed(&root, "clips/..\\x").await;

        assert_eq!(
            resolved.ok(),
            Some(
                std::fs::canonicalize(&root)
                    .unwrap()
                    .join("clips")
                    .join("..\\x")
            )
        );
    }

    #[tokio::test]
    async fn existing_nested_file_resolves_to_its_canonical_path() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        let file = root.join("clips").join("today").join("clip.png");
        write(&file, &[1]).unwrap();

        let resolved = resolve_sandboxed(&root, "./clips/today/clip.png").await;

        assert_eq!(resolved.ok(), Some(std::fs::canonicalize(&file).unwrap()));
    }

    #[tokio::test]
    async fn unicode_file_name_resolves_inside_root() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        let file = root.join("кліпи").join("момент 🎬.png");
        write(&file, &[1]).unwrap();

        let resolved = resolve_sandboxed(&root, "кліпи/момент 🎬.png").await;

        assert_eq!(resolved.ok(), Some(std::fs::canonicalize(&file).unwrap()));
    }

    #[tokio::test]
    async fn path_that_does_not_exist_yet_resolves_under_canonical_root() {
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
    async fn missing_root_is_created() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("files");

        resolve_sandboxed(&root, "clip.png").await.unwrap();

        assert!(root.is_dir());
    }

    #[tokio::test]
    async fn path_under_missing_root_resolves_under_created_root() {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("files");

        let resolved = resolve_sandboxed(&root, "clip.png").await;

        assert_eq!(
            resolved.ok(),
            Some(std::fs::canonicalize(&root).unwrap().join("clip.png"))
        );
    }
}

#[cfg(unix)]
mod links {
    use std::os::unix::fs::symlink;

    use super::*;

    #[tokio::test]
    async fn link_to_outside_file_is_refused_as_escape() {
        let temp = TempDir::new().unwrap();
        let base = temp.path();
        let root = base.join("files");
        write(&base.join("secret.png"), &[7]).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        symlink(base.join("secret.png"), root.join("clip.png")).unwrap();

        let refusal = resolve_sandboxed(&root, "clip.png").await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Escapes), "{refusal:?}");
    }

    #[rstest]
    #[case::existing_file("clips/secret.png")]
    #[case::new_file("clips/new.png")]
    #[case::new_nested_file("clips/new/deeper.png")]
    #[tokio::test]
    async fn path_through_link_to_outside_folder_is_refused_as_escape(#[case] rel: &str) {
        let temp = TempDir::new().unwrap();
        let base = temp.path();
        let root = base.join("files");
        write(&base.join("outside").join("secret.png"), &[7]).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        symlink(base.join("outside"), root.join("clips")).unwrap();

        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Escapes), "{refusal:?}");
    }

    #[rstest]
    #[case::as_file("clips/dangling.png")]
    #[case::as_folder("dangling-dir/clip.png")]
    #[tokio::test]
    async fn broken_link_is_refused_as_escape(#[case] rel: &str) {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        std::fs::create_dir_all(root.join("clips")).unwrap();
        symlink(
            root.join("gone.png"),
            root.join("clips").join("dangling.png"),
        )
        .unwrap();
        symlink(root.join("gone"), root.join("dangling-dir")).unwrap();

        let refusal = resolve_sandboxed(&root, rel).await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Escapes), "{refusal:?}");
    }

    #[tokio::test]
    async fn link_that_stays_inside_root_resolves_to_its_target() {
        let temp = TempDir::new().unwrap();
        let root = files_root(temp.path()).unwrap();
        let target = root.join("clips").join("real.png");
        write(&target, &[1]).unwrap();
        symlink(&target, root.join("alias.png")).unwrap();

        let resolved = resolve_sandboxed(&root, "alias.png").await;

        assert_eq!(resolved.ok(), Some(std::fs::canonicalize(&target).unwrap()));
    }

    #[tokio::test]
    async fn root_reached_through_link_still_confines_paths_to_its_target() {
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
