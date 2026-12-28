use crate::common::{IDENTITY, UNSAFE_IDENTITIES, names_in, unborn_root};

use std::fs;

use forge_overlay::{
    BEHAVIOR_FILE, CONFIG_FILE, MARKUP_FILE, OVERRIDABLE_FILES, OverlayError, RUNTIME_ASSET,
    STYLE_FILE, read_overlay_source, write_overlay_source,
};
use rstest::rstest;
use tempfile::TempDir;

const NOT_HANDED_OVER: &[(&str, &str)] = &[
    (CONFIG_FILE, "generated configuration, never the user's"),
    (RUNTIME_ASSET, "the shared runtime the page loads"),
    ("../../etc/passwd", "an escape out of the overlay directory"),
    ("..", "parent traversal"),
    ("sub/index.html", "a nested path"),
    ("index.html.tmp", "a staging file"),
    (".index.html.tmp", "the staging file of a real page"),
    ("Index.html", "a case that is not the shipped name"),
    ("", "an empty name"),
    ("overlay.scss", "a file this build never generates"),
];

const PAGE_BODY: &str = "\u{feff}<div class=\"stage\">\r\n  \u{433}\u{43e}\u{43b}\u{43e}\u{432}\u{43d}\u{435} \u{1f389}\r\n</div>\n";

#[derive(Clone, Copy)]
enum Access {
    Read,
    Write,
}

fn access(
    mode: Access,
    root: &std::path::Path,
    identity: &str,
    name: &str,
) -> Result<(), OverlayError> {
    match mode {
        Access::Read => read_overlay_source(root, identity, name).map(|_| ()),
        Access::Write => write_overlay_source(root, identity, name, "payload"),
    }
}

#[test]
fn round_trips_bytes() {
    let cases: [&str; 3] = [MARKUP_FILE, STYLE_FILE, BEHAVIOR_FILE];
    for name in cases {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        write_overlay_source(&root, IDENTITY, name, PAGE_BODY)
            .expect("a page file lands in a root that does not exist yet");

        assert_eq!(
            read_overlay_source(&root, IDENTITY, name).unwrap(),
            Some(PAGE_BODY.to_owned())
        );
    }
}

#[test]
fn write_leaves_no_staging_file() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    for name in OVERRIDABLE_FILES {
        write_overlay_source(&root, IDENTITY, name, PAGE_BODY).expect("write");
    }

    let mut expected: Vec<String> = OVERRIDABLE_FILES.iter().map(|n| (*n).to_owned()).collect();
    expected.sort();
    assert_eq!(
        names_in(&root.canonicalize().unwrap().join(IDENTITY)),
        expected
    );
}

#[test]
fn rewrite_truncates_previous_body() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    write_overlay_source(&root, IDENTITY, STYLE_FILE, &"/* long */\n".repeat(64)).unwrap();
    write_overlay_source(&root, IDENTITY, STYLE_FILE, "#stage{}").unwrap();

    assert_eq!(
        read_overlay_source(&root, IDENTITY, STYLE_FILE).unwrap(),
        Some("#stage{}".to_owned())
    );
}

mod read_returns_none_when {
    use super::*;

    #[test]
    fn no_root() {
        let home = TempDir::new().unwrap();

        assert_eq!(
            read_overlay_source(&unborn_root(&home), IDENTITY, MARKUP_FILE).unwrap(),
            None
        );
    }

    #[test]
    fn no_directory() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        fs::create_dir_all(&root).unwrap();

        assert_eq!(
            read_overlay_source(&root, IDENTITY, MARKUP_FILE).unwrap(),
            None
        );
    }

    #[test]
    fn unclaimed_file() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        write_overlay_source(&root, IDENTITY, MARKUP_FILE, "<div/>").unwrap();

        assert_eq!(
            read_overlay_source(&root, IDENTITY, STYLE_FILE).unwrap(),
            None
        );
    }
}

#[rstest]
fn rejects_non_overridable_name(#[values(Access::Read, Access::Write)] mode: Access) {
    for &(name, label) in NOT_HANDED_OVER {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        let refused = access(mode, &root, IDENTITY, name)
            .expect_err("only the three generated page files can be handed to their owner");

        assert!(
            matches!(&refused, OverlayError::NotOverridable(got) if got == name),
            "{label} ({name:?}) produced {refused:?}"
        );
        assert!(!root.exists(), "{label} ({name:?}) touched the filesystem");
    }
}

#[test]
fn read_reports_identity_before_name() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    for &(id, label) in UNSAFE_IDENTITIES {
        let err = read_overlay_source(&root, id, "../../etc/passwd")
            .expect_err("both the identity and the name are refusable");
        assert!(
            matches!(&err, OverlayError::UnsafeIdentity(got) if got == id),
            "{label} ({id:?}) produced {err:?}"
        );
    }
}

#[rstest]
fn rejects_unsafe_identity(#[values(Access::Read, Access::Write)] mode: Access) {
    for &(id, label) in UNSAFE_IDENTITIES {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        let refused = access(mode, &root, id, MARKUP_FILE)
            .expect_err("an identity is a directory name and must be refused when it is not");

        assert!(
            matches!(&refused, OverlayError::UnsafeIdentity(got) if got == id),
            "{label} ({id:?}) produced {refused:?}"
        );
        assert!(!root.exists(), "{label} ({id:?}) touched the filesystem");
    }
}

#[cfg(unix)]
#[rstest]
fn rejects_symlinked_file(#[values(Access::Read, Access::Write)] mode: Access) {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let outside = home.path().join("victim.css");
    fs::write(&outside, "victim content").unwrap();
    write_overlay_source(&root, IDENTITY, MARKUP_FILE, "<div/>").unwrap();
    let directory = root.canonicalize().unwrap().join(IDENTITY);
    std::os::unix::fs::symlink(&outside, directory.join(STYLE_FILE)).unwrap();

    let refused = access(mode, &root, IDENTITY, STYLE_FILE).expect_err("a linked file is refused");

    assert!(
        matches!(&refused, OverlayError::SymlinkedPath { .. }),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "victim content");
}

#[cfg(unix)]
#[rstest]
fn rejects_symlinked_directory(#[values(Access::Read, Access::Write)] mode: Access) {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    fs::create_dir_all(&root).unwrap();
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join(BEHAVIOR_FILE), "victim content").unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.join(IDENTITY)).unwrap();

    let refused =
        access(mode, &root, IDENTITY, BEHAVIOR_FILE).expect_err("a linked directory is refused");

    assert!(
        matches!(&refused, OverlayError::SymlinkedPath { .. }),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(elsewhere.join(BEHAVIOR_FILE)).unwrap(),
        "victim content"
    );
}
