#![expect(clippy::expect_used, reason = "helpers outside #[test] functions")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use forge_registry::{SandboxRefusal, resolve_sandboxed};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn scratch(label: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("file_sandbox")
        .join(format!(
            "{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
    std::fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

fn files_root(label: &str) -> PathBuf {
    let root = scratch(label).join("files");
    std::fs::create_dir_all(&root).expect("files root");
    root
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("parent dir");
    std::fs::write(path, bytes).expect("fixture file");
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).expect("canonical path")
}

#[tokio::test]
async fn blank_paths_are_refused_as_empty() {
    let root = files_root("blank");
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
    let root = files_root("absolute");
    write(&root.join("clip.png"), &[1]);
    let inside = root.join("clip.png").to_str().expect("utf-8").to_owned();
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
    let root = files_root("colon");

    let resolved = resolve_sandboxed(&root, "1:clip.png").await;

    assert_eq!(resolved.ok(), Some(canonical(&root).join("1:clip.png")));
}

#[tokio::test]
async fn any_parent_component_is_refused_even_when_it_resolves_inside() {
    let root = files_root("parent");
    write(&root.join("clips").join("clip.png"), &[1]);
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
    let root = files_root("nested");
    let file = root.join("clips").join("today").join("clip.png");
    write(&file, &[1]);

    let resolved = resolve_sandboxed(&root, "./clips/today/clip.png").await;

    assert_eq!(resolved.ok(), Some(canonical(&file)));
}

#[tokio::test]
async fn a_unicode_file_name_resolves_inside_the_root() {
    let root = files_root("unicode");
    let file = root.join("кліпи").join("момент 🎬.png");
    write(&file, &[1]);

    let resolved = resolve_sandboxed(&root, "кліпи/момент 🎬.png").await;

    assert_eq!(resolved.ok(), Some(canonical(&file)));
}

#[tokio::test]
async fn a_path_that_does_not_exist_yet_resolves_under_the_canonical_root() {
    let root = files_root("pending");
    std::fs::create_dir_all(root.join("clips")).expect("clips dir");

    let resolved = resolve_sandboxed(&root, "clips/new/later.txt").await;

    assert_eq!(
        resolved.ok(),
        Some(canonical(&root).join("clips").join("new").join("later.txt"))
    );
}

#[tokio::test]
async fn a_missing_root_is_created() {
    let root = scratch("missing-root").join("files");

    let resolved = resolve_sandboxed(&root, "clip.png").await;

    assert!(root.is_dir());
    assert_eq!(resolved.ok(), Some(canonical(&root).join("clip.png")));
}

#[tokio::test]
async fn a_root_that_is_a_regular_file_is_an_io_refusal() {
    let root = scratch("file-root").join("files");
    write(&root, &[1]);

    let refusal = resolve_sandboxed(&root, "clip.png").await.unwrap_err();

    assert!(matches!(refusal, SandboxRefusal::Io(_)), "{refusal:?}");
}

#[cfg(unix)]
mod links {
    use std::os::unix::fs::symlink;

    use super::*;

    #[tokio::test]
    async fn a_link_to_an_outside_file_is_refused_as_an_escape() {
        let base = scratch("link-file");
        let root = base.join("files");
        write(&base.join("secret.png"), &[7]);
        std::fs::create_dir_all(&root).expect("root");
        symlink(base.join("secret.png"), root.join("clip.png")).expect("link");

        let refusal = resolve_sandboxed(&root, "clip.png").await.unwrap_err();

        assert!(matches!(refusal, SandboxRefusal::Escapes), "{refusal:?}");
    }

    #[tokio::test]
    async fn a_path_through_a_link_to_an_outside_folder_is_refused_even_for_a_new_file() {
        let base = scratch("link-dir");
        let root = base.join("files");
        write(&base.join("outside").join("secret.png"), &[7]);
        std::fs::create_dir_all(&root).expect("root");
        symlink(base.join("outside"), root.join("clips")).expect("link");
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
        let root = files_root("dangling");
        std::fs::create_dir_all(root.join("clips")).expect("clips dir");
        symlink(
            root.join("gone.png"),
            root.join("clips").join("dangling.png"),
        )
        .expect("link");
        symlink(root.join("gone"), root.join("dangling-dir")).expect("link");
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
        let root = files_root("link-inside");
        let target = root.join("clips").join("real.png");
        write(&target, &[1]);
        symlink(&target, root.join("alias.png")).expect("link");

        let resolved = resolve_sandboxed(&root, "alias.png").await;

        assert_eq!(resolved.ok(), Some(canonical(&target)));
    }

    #[tokio::test]
    async fn a_root_reached_through_a_link_still_confines_paths_to_its_target() {
        let base = scratch("linked-root");
        let real = base.join("real-files");
        write(&real.join("clip.png"), &[1]);
        symlink(&real, base.join("files")).expect("link");

        let resolved = resolve_sandboxed(&base.join("files"), "clip.png").await;

        assert_eq!(resolved.ok(), Some(canonical(&real.join("clip.png"))));
    }
}
