#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures assert directly"
)]
use crate::common::{
    ALERT_KIND, BLOB_IDENTITY, IDENTITY, UNSAFE_IDENTITIES, names_in, registry, sub_alert_instance,
    unborn_root,
};

use std::fs;
use std::path::{Path, PathBuf};

use forge_overlay::config::SOUND;
use forge_overlay::{
    BEHAVIOR_FILE, CONFIG_FILE, GENERATED_MEDIA_DIRECTORY, MARKUP_FILE, MOTION_ASSET, OverlayError,
    OverlayInstance, OverlayMedia, RESERVED_DIRECTORY, RUNTIME_ASSET, ResolvedMedia, SAMPLE_FILE,
    STYLE_FILE, ensure_shared_directory, materialize_overlay, refresh_config_credential,
    remove_overlay_directory,
};
use forge_types::Variant;
use rstest::rstest;
use tempfile::TempDir;

const IDENTITY_LEN_LIMIT: usize = 64;
#[cfg(unix)]
const STAGING_NAMES_PLANTED: u32 = 4096;

fn instance(source_overrides: &[&str]) -> OverlayInstance {
    OverlayInstance {
        source_overrides: source_overrides.iter().map(|n| (*n).to_owned()).collect(),
        ..sub_alert_instance(ALERT_KIND)
    }
}

const OTHER_IDENTITY: &str =
    "sha256-610f5ae4d76e332636a17bd357fd6ce99029316a99d320280d4d77a746bf29e8";
const MEDIA_FORMAT: &str = "wav";
const MEDIA_BYTES: &[u8] = b"RIFF\x04\x00\x00\x00WAVE";

fn media_file(identity: &str) -> String {
    format!("{identity}.{MEDIA_FORMAT}")
}

fn resolved_media(identity: &str) -> ResolvedMedia {
    ResolvedMedia::new(SOUND, identity, MEDIA_FORMAT, MEDIA_BYTES.to_vec())
        .expect("a content id is a safe token")
}

fn instance_holding(resolved: Vec<ResolvedMedia>) -> OverlayInstance {
    let mut held = instance(&[]);
    held.media = OverlayMedia {
        resolved,
        issues: Vec::new(),
    };
    held
}

fn namespace_of(directory: &Path) -> PathBuf {
    directory.join(GENERATED_MEDIA_DIRECTORY)
}

fn sorted(values: &[String]) -> Vec<String> {
    let mut owned = values.to_vec();
    owned.sort();
    owned
}

fn generated_page() -> Vec<String> {
    sorted(&[
        MARKUP_FILE.to_owned(),
        STYLE_FILE.to_owned(),
        BEHAVIOR_FILE.to_owned(),
        CONFIG_FILE.to_owned(),
        SAMPLE_FILE.to_owned(),
    ])
}

#[test]
fn writes_into_identity_directory() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    let report = materialize_overlay(&root, &instance(&[]), &registry())
        .expect("a fresh overlay materializes into a root that does not exist yet");

    assert_eq!(
        report.directory,
        root.canonicalize().unwrap().join(IDENTITY)
    );
}

#[test]
fn writes_exactly_page_files_without_staging() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    let report = materialize_overlay(&root, &instance(&[]), &registry()).expect("materialize");

    assert_eq!(names_in(&report.directory), generated_page());
}

#[test]
fn reports_every_page_file_written() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    let report = materialize_overlay(&root, &instance(&[]), &registry()).expect("materialize");

    assert_eq!(
        (
            sorted(&report.written),
            report.preserved.is_empty(),
            report.missing_overrides.is_empty()
        ),
        (generated_page(), true, true)
    );
}

#[rstest]
#[case::markup(MARKUP_FILE)]
#[case::style(STYLE_FILE)]
#[case::behavior(BEHAVIOR_FILE)]
fn writes_asset_body(#[case] name: &str) {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();
    let assets = reg
        .get(ALERT_KIND)
        .expect("the alert kind ships in this build")
        .page_assets();
    let body = match name {
        MARKUP_FILE => assets.markup,
        STYLE_FILE => assets.style,
        _ => assets.behavior,
    };

    let report = materialize_overlay(&root, &instance(&[]), &reg).expect("materialize");

    assert_eq!(
        fs::read_to_string(report.directory.join(name)).unwrap(),
        body
    );
}

#[test]
fn preserves_overridden_file() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();

    let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first materialize");
    let owned = first.directory.join(STYLE_FILE);
    let user_body = b"#stage { opacity: 0.5; }\n\xc2\xa0/* kept */\n";
    fs::write(&owned, user_body).unwrap();

    for headline in ["Changed once", "Changed twice"] {
        let mut claimed = instance(&[STYLE_FILE]);
        claimed.config.insert(
            forge_overlay::config::HEADLINE.to_owned(),
            Variant::String(headline.to_owned()),
        );

        let report = materialize_overlay(&root, &claimed, &reg).expect("regenerate");

        assert_eq!(
            fs::read(&owned).unwrap(),
            user_body,
            "regenerating after a config change rewrote a file the user owns"
        );
        assert_eq!(report.preserved, vec![STYLE_FILE.to_owned()]);
        assert!(
            !report.written.contains(&STYLE_FILE.to_owned()),
            "an overridden file must never be reported as written"
        );
        assert!(report.missing_overrides.is_empty());
    }
}

#[test]
fn rewrites_documents_when_all_sources_overridden() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();

    let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first materialize");
    for name in [CONFIG_FILE, SAMPLE_FILE] {
        fs::write(first.directory.join(name), "stale document").unwrap();
    }

    let report = materialize_overlay(
        &root,
        &instance(&[MARKUP_FILE, STYLE_FILE, BEHAVIOR_FILE]),
        &reg,
    )
    .expect("regenerate with every source file owned by the user");

    assert_eq!(
        report.written,
        vec![CONFIG_FILE.to_owned(), SAMPLE_FILE.to_owned()]
    );
}

#[rstest]
#[case::config(CONFIG_FILE)]
#[case::sample(SAMPLE_FILE)]
fn refreshes_stale_document_when_all_sources_overridden(#[case] name: &str) {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();
    let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first materialize");
    fs::write(first.directory.join(name), "stale document").unwrap();

    materialize_overlay(
        &root,
        &instance(&[MARKUP_FILE, STYLE_FILE, BEHAVIOR_FILE]),
        &reg,
    )
    .expect("regenerate");

    assert_ne!(
        fs::read_to_string(first.directory.join(name)).unwrap(),
        "stale document"
    );
}

#[test]
fn reports_missing_override_without_recreating() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();

    let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first materialize");
    fs::remove_file(first.directory.join(BEHAVIOR_FILE)).unwrap();

    let report = materialize_overlay(&root, &instance(&[BEHAVIOR_FILE]), &reg).expect("regenerate");

    assert_eq!(report.missing_overrides, vec![BEHAVIOR_FILE.to_owned()]);
    assert_eq!(report.preserved, vec![BEHAVIOR_FILE.to_owned()]);
    assert!(
        !first.directory.join(BEHAVIOR_FILE).exists(),
        "a missing override must be surfaced, not silently filled in from the shipped asset"
    );
}

#[test]
fn ignores_non_overridable_override_names() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);

    let report = materialize_overlay(
        &root,
        &instance(&[
            CONFIG_FILE,
            SAMPLE_FILE,
            "overlay.CSS",
            "../../etc/passwd",
            "styles.css",
            "",
        ]),
        &registry(),
    )
    .expect("unrecognised override names must not fail materialization");

    assert!(
        report.preserved.is_empty(),
        "only the three generated source files can be claimed by the user"
    );
    assert_eq!(sorted(&report.written), generated_page());
}

#[test]
fn rejects_unsafe_identity_before_creating_anything() {
    let reg = registry();

    for &(id, label) in UNSAFE_IDENTITIES {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let mut unsafe_identity = instance(&[]);
        unsafe_identity.id = id.to_owned();

        let err = materialize_overlay(&root, &unsafe_identity, &reg)
            .expect_err("an identity is a directory name and must be refused when it is not");

        assert!(
            matches!(&err, OverlayError::UnsafeIdentity(got) if got == id),
            "{label} ({id:?}) produced {err:?}"
        );
        assert!(
            !root.exists(),
            "{label} ({id:?}) must leave the filesystem untouched"
        );
    }
}

#[test]
fn accepts_identity_at_length_limit() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let mut at_limit = instance(&[]);
    at_limit.id = "a".repeat(IDENTITY_LEN_LIMIT);

    let report = materialize_overlay(&root, &at_limit, &registry())
        .expect("an identity exactly at the limit is still a legal directory name");

    assert_eq!(report.directory.file_name().unwrap(), at_limit.id.as_str());
}

#[test]
fn rejects_identity_past_length_limit() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let mut past_limit = instance(&[]);
    past_limit.id = "a".repeat(IDENTITY_LEN_LIMIT + 1);

    let err = materialize_overlay(&root, &past_limit, &registry())
        .expect_err("one byte past the limit must be refused");

    assert!(
        matches!(&err, OverlayError::UnsafeIdentity(got) if got == &past_limit.id),
        "{err:?}"
    );
}

mod shared_directory {
    use super::*;

    #[rstest]
    #[case::runtime(RUNTIME_ASSET, forge_overlay::RUNTIME_SOURCE)]
    #[case::motion(MOTION_ASSET, forge_overlay::MOTION_SOURCE)]
    fn writes_shipped_asset_on_first_ensure(#[case] asset: &str, #[case] shipped: &str) {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        let shared =
            ensure_shared_directory(&root).expect("the shared subtree is created on demand");

        assert_eq!(fs::read_to_string(shared.join(asset)).unwrap(), shipped);
    }

    #[rstest]
    #[case::runtime(RUNTIME_ASSET, forge_overlay::RUNTIME_SOURCE)]
    #[case::motion(MOTION_ASSET, forge_overlay::MOTION_SOURCE)]
    fn reclaims_hand_edited_asset(#[case] asset: &str, #[case] shipped: &str) {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let shared = ensure_shared_directory(&root).expect("first ensure");
        fs::write(shared.join(asset), "hand-edited").unwrap();

        ensure_shared_directory(&root).expect("a second call succeeds");

        assert_eq!(fs::read_to_string(shared.join(asset)).unwrap(), shipped);
    }

    #[test]
    fn returns_reserved_path_on_every_call() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        let first = ensure_shared_directory(&root).expect("first ensure");
        let second = ensure_shared_directory(&root).expect("second ensure");

        assert_eq!(
            [first, second],
            [0, 1].map(|_| root.canonicalize().unwrap().join(RESERVED_DIRECTORY))
        );
    }
}

#[test]
fn rejects_unregistered_kind_without_creating_root() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let mut unshipped = instance(&[]);
    unshipped.kind_id = "overlay.vendor_unshipped".to_owned();

    let err = materialize_overlay(&root, &unshipped, &registry())
        .expect_err("a record whose kind this build lacks must not be materialized");

    assert!(
        matches!(&err, OverlayError::UnknownKind(id) if id == "overlay.vendor_unshipped"),
        "{err:?}"
    );
    assert!(!root.exists());
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_overlay_directory() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    fs::create_dir_all(&root).unwrap();
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.join(IDENTITY)).unwrap();

    let err = materialize_overlay(&root, &instance(&[]), &registry())
        .expect_err("a linked overlay directory must be refused");

    assert!(
        matches!(&err, OverlayError::SymlinkedPath { .. }),
        "{err:?}"
    );
    assert!(
        names_in(&elsewhere).is_empty(),
        "the link target received generated files"
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_generated_file() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();
    let outside = home.path().join("victim.css");
    fs::write(&outside, "victim content").unwrap();

    let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first materialize");
    fs::remove_file(first.directory.join(STYLE_FILE)).unwrap();
    std::os::unix::fs::symlink(&outside, first.directory.join(STYLE_FILE)).unwrap();

    let err = materialize_overlay(&root, &instance(&[]), &reg)
        .expect_err("a linked target file must be refused");

    assert!(
        matches!(&err, OverlayError::SymlinkedPath { .. }),
        "{err:?}"
    );
    assert_eq!(
        fs::read_to_string(&outside).unwrap(),
        "victim content",
        "the generated stylesheet was written through the link"
    );
}

#[cfg(unix)]
fn plant_links_on_every_staging_name(directory: &Path, name: &str, target: &Path) {
    let process = std::process::id();
    for writer in 0..STAGING_NAMES_PLANTED {
        std::os::unix::fs::symlink(
            target,
            directory.join(format!(".{name}.{process}.{writer}.tmp")),
        )
        .unwrap();
    }
}

#[cfg(unix)]
fn assert_refused_as_existing(failure: &OverlayError) {
    assert!(
        matches!(
            failure,
            OverlayError::Io { source, .. } if source.kind() == std::io::ErrorKind::AlreadyExists
        ),
        "{failure:?}"
    );
}

#[cfg(unix)]
#[test]
fn rejects_symlinked_staging_name() {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let reg = registry();
    let outside = home.path().join("victim.css");
    fs::write(&outside, "victim content").unwrap();

    let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first materialize");
    plant_links_on_every_staging_name(&first.directory, STYLE_FILE, &outside);

    let failure = materialize_overlay(&root, &instance(&[]), &reg)
        .expect_err("a link on the staging name must be refused");

    assert_refused_as_existing(&failure);
    assert_eq!(
        fs::read_to_string(&outside).unwrap(),
        "victim content",
        "the staging write followed a link out of the overlay root"
    );
}

mod remove {
    use super::*;

    struct TwoOverlays {
        _home: TempDir,
        root: PathBuf,
        doomed: PathBuf,
        kept: PathBuf,
    }

    fn two_overlays() -> TwoOverlays {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();
        ensure_shared_directory(&root).unwrap();
        let doomed = materialize_overlay(&root, &instance(&[]), &reg).expect("the doomed overlay");
        let mut neighbour = instance(&[]);
        neighbour.id = "keep-me".to_owned();
        let kept = materialize_overlay(&root, &neighbour, &reg).expect("the neighbouring overlay");
        TwoOverlays {
            _home: home,
            root,
            doomed: doomed.directory,
            kept: kept.directory,
        }
    }

    #[test]
    fn reports_removed_directory() {
        let overlays = two_overlays();

        assert!(remove_overlay_directory(&overlays.root, IDENTITY).expect("removable"));
    }

    #[test]
    fn deletes_overlay_directory() {
        let overlays = two_overlays();

        remove_overlay_directory(&overlays.root, IDENTITY).expect("removable");

        assert!(!overlays.doomed.exists());
    }

    #[test]
    fn keeps_neighbour_overlay() {
        let overlays = two_overlays();

        remove_overlay_directory(&overlays.root, IDENTITY).expect("removable");

        assert_eq!(names_in(&overlays.kept), generated_page());
    }

    #[test]
    fn keeps_shared_runtime() {
        let overlays = two_overlays();

        remove_overlay_directory(&overlays.root, IDENTITY).expect("removable");

        assert!(
            overlays
                .root
                .join(RESERVED_DIRECTORY)
                .join(RUNTIME_ASSET)
                .exists()
        );
    }

    #[rstest]
    #[case::no_root(false)]
    #[case::no_directory(true)]
    fn returns_false_when_absent(#[case] root_exists: bool) {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        if root_exists {
            ensure_shared_directory(&root).unwrap();
        }

        assert!(!remove_overlay_directory(&root, IDENTITY).expect("absence is not an error"));
    }

    #[test]
    fn removing_reports_false_when_the_directory_or_the_whole_root_is_already_gone() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        assert!(
            !remove_overlay_directory(&root, IDENTITY).expect("a missing root is not an error"),
            "a root that was never created must report nothing to remove"
        );

        ensure_shared_directory(&root).unwrap();
        assert!(
            !remove_overlay_directory(&root, IDENTITY)
                .expect("a missing directory is not an error"),
            "an overlay that owns no directory yet must report nothing to remove"
        );
    }

    #[test]
    fn rejects_unsafe_identity() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let shared = ensure_shared_directory(&root).unwrap();
        materialize_overlay(&root, &instance(&[]), &registry()).expect("a neighbour to protect");

        for &(id, label) in UNSAFE_IDENTITIES {
            let err = remove_overlay_directory(&root, id)
                .expect_err("an identity is a directory name and must be refused when it is not");

            assert!(
                matches!(&err, OverlayError::UnsafeIdentity(got) if got == id),
                "{label} ({id:?}) produced {err:?}"
            );
        }

        assert!(
            home.path().exists() && shared.join(RUNTIME_ASSET).exists(),
            "a refused identity still deleted something"
        );
        assert_eq!(
            names_in(&root.canonicalize().unwrap().join(IDENTITY)),
            generated_page(),
            "a refused identity reached the neighbouring overlay"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_directory() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        fs::create_dir_all(&root).unwrap();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("keep.txt"), "victim content").unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(IDENTITY)).unwrap();

        let err = remove_overlay_directory(&root, IDENTITY)
            .expect_err("a linked overlay directory must be refused, never followed");

        assert!(
            matches!(&err, OverlayError::SymlinkedPath { .. }),
            "{err:?}"
        );
        assert_eq!(
            fs::read_to_string(elsewhere.join("keep.txt")).unwrap(),
            "victim content",
            "the removal followed a link out of the overlay root"
        );
    }
}

mod media {
    use super::*;

    #[test]
    fn writes_resolved_media_into_namespace() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);

        let report = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &registry(),
        )
        .expect("an overlay carrying media materializes");

        let namespace = namespace_of(&report.directory);
        assert_eq!(report.media_written, vec![media_file(BLOB_IDENTITY)]);
        assert_eq!(names_in(&namespace), vec![media_file(BLOB_IDENTITY)]);
        assert_eq!(
            fs::read(namespace.join(media_file(BLOB_IDENTITY))).unwrap(),
            MEDIA_BYTES,
            "the generated file did not receive the clip bytes"
        );
        let mut expected = generated_page();
        expected.push(GENERATED_MEDIA_DIRECTORY.to_owned());
        assert_eq!(
            names_in(&report.directory),
            sorted(&expected),
            "media writing added or removed something beside the namespace"
        );
    }

    #[test]
    fn keeps_existing_content_named_file() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();
        let held = instance_holding(vec![resolved_media(BLOB_IDENTITY)]);

        let first = materialize_overlay(&root, &held, &reg).expect("first pass");
        let landed = namespace_of(&first.directory).join(media_file(BLOB_IDENTITY));
        let cached = b"the body a browser already cached under this name";
        fs::write(&landed, cached).unwrap();

        let second = materialize_overlay(&root, &held, &reg).expect("second pass");

        assert!(
            second.media_written.is_empty(),
            "a content-named file that is already there must not be reported written again"
        );
        assert_eq!(
            fs::read(&landed).unwrap(),
            cached,
            "the content-named file was rewritten, so its cached body could go stale"
        );
    }

    #[test]
    fn sweeps_unreferenced_file() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();

        let first = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &reg,
        )
        .expect("first pass");
        let namespace = namespace_of(&first.directory);

        let second = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(OTHER_IDENTITY)]),
            &reg,
        )
        .expect("second pass");

        assert_eq!(second.media_removed, vec![media_file(BLOB_IDENTITY)]);
        assert_eq!(
            names_in(&namespace),
            vec![media_file(OTHER_IDENTITY)],
            "replacing the clip must leave exactly the file the config now names"
        );
    }

    #[test]
    fn sweep_stays_inside_namespace() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();

        let first = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &reg,
        )
        .expect("first pass");
        let twin = first.directory.join(media_file(BLOB_IDENTITY));
        fs::write(&twin, b"a file the user put in the overlay directory").unwrap();

        let second =
            materialize_overlay(&root, &instance_holding(Vec::new()), &reg).expect("second pass");

        assert_eq!(second.media_removed, vec![media_file(BLOB_IDENTITY)]);
        assert!(
            names_in(&namespace_of(&first.directory)).is_empty(),
            "dropping the reference must empty the namespace"
        );
        assert_eq!(
            fs::read(&twin).unwrap(),
            b"a file the user put in the overlay directory",
            "the sweep matched on the name and reached outside the namespace"
        );
    }

    #[test]
    fn sweep_reports_planted_subdirectory() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();

        let first = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &reg,
        )
        .expect("first pass");
        let planted = namespace_of(&first.directory).join("nested");
        fs::create_dir(&planted).unwrap();
        fs::write(planted.join("keep.txt"), b"planted").unwrap();

        let second =
            materialize_overlay(&root, &instance_holding(Vec::new()), &reg).expect("second pass");

        assert!(
            second
                .media_sweep_failures
                .iter()
                .any(|path| path.ends_with("nested")),
            "a directory the sweep cannot remove must be reported: {:?}",
            second.media_sweep_failures
        );
        assert!(
            planted.join("keep.txt").exists(),
            "the sweep recursed into a planted directory"
        );
    }

    #[cfg(unix)]
    #[test]
    fn sweep_reports_planted_symlink() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();
        let outside = home.path().join("victim.wav");
        fs::write(&outside, b"victim content").unwrap();

        let first = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &reg,
        )
        .expect("first pass");
        let planted = namespace_of(&first.directory).join(media_file(OTHER_IDENTITY));
        std::os::unix::fs::symlink(&outside, &planted).unwrap();

        let second = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &reg,
        )
        .expect("second pass");

        assert!(
            second
                .media_sweep_failures
                .iter()
                .any(|path| path.ends_with(&media_file(OTHER_IDENTITY))),
            "a linked entry the sweep refuses must be reported: {:?}",
            second.media_sweep_failures
        );
        assert_eq!(
            fs::read(&outside).unwrap(),
            b"victim content",
            "the sweep deleted through a link and out of the overlay root"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_namespace() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();

        let first = materialize_overlay(&root, &instance(&[]), &reg).expect("first pass");
        std::os::unix::fs::symlink(&elsewhere, namespace_of(&first.directory)).unwrap();

        let err = materialize_overlay(
            &root,
            &instance_holding(vec![resolved_media(BLOB_IDENTITY)]),
            &reg,
        )
        .expect_err("a linked media namespace must be refused");

        assert!(
            matches!(&err, OverlayError::SymlinkedPath { .. }),
            "{err:?}"
        );
        assert!(
            names_in(&elsewhere).is_empty(),
            "the link target received the generated media"
        );
    }
}

mod refresh_credential {
    use super::*;

    const STALE_CREDENTIAL: &str = "0a1b2c3d4e5f60718293a4b5c6d7e8f9";
    const FRESH_CREDENTIAL: &str = "f9e8d7c6b5a4938271605f4e3d2c1b0a";
    const CREDENTIAL_KEY: &str = "credential";

    fn credentialed(credential: Option<&str>) -> OverlayInstance {
        let mut held = instance(&[]);
        held.credential = credential.map(forge_types::OverlayCredential::new);
        held
    }

    fn config_of(directory: &Path) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(directory.join(CONFIG_FILE)).unwrap()).unwrap()
    }

    fn without_credential(mut document: serde_json::Value) -> serde_json::Value {
        document.as_object_mut().unwrap().remove(CREDENTIAL_KEY);
        document
    }

    #[test]
    fn replaces_only_credential_field() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let page = materialize_overlay(&root, &credentialed(Some(STALE_CREDENTIAL)), &registry())
            .expect("materialize");
        let before = config_of(&page.directory);

        let refreshed =
            refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL).expect("refresh");

        let after = config_of(&page.directory);
        assert!(refreshed, "a rewritten config must be reported");
        assert_eq!(after[CREDENTIAL_KEY].as_str(), Some(FRESH_CREDENTIAL));
        assert_eq!(without_credential(after), without_credential(before));
    }

    #[test]
    fn adds_credential_when_absent() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let page =
            materialize_overlay(&root, &credentialed(None), &registry()).expect("materialize");

        refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL).expect("refresh");

        assert_eq!(
            config_of(&page.directory)[CREDENTIAL_KEY].as_str(),
            Some(FRESH_CREDENTIAL)
        );
    }

    #[test]
    fn leaves_no_staging_file() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let page = materialize_overlay(&root, &credentialed(Some(STALE_CREDENTIAL)), &registry())
            .expect("materialize");

        refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL).expect("refresh");

        assert_eq!(names_in(&page.directory), generated_page());
    }

    #[rstest]
    #[case::no_root(0)]
    #[case::no_directory(1)]
    #[case::no_config(2)]
    fn returns_false_without_creating(#[case] existing_levels: usize) {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let levels = [home.path().to_path_buf(), root.clone(), root.join(IDENTITY)];
        fs::create_dir_all(&levels[existing_levels]).unwrap();

        let refreshed =
            refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL).expect("absent");

        assert_eq!(
            (refreshed, names_in(&levels[existing_levels])),
            (false, Vec::<String>::new())
        );
    }

    #[test]
    fn rejects_non_object_config_unchanged() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let directory = root.join(IDENTITY);
        fs::create_dir_all(&directory).unwrap();
        let body = "[\"not\", \"an\", \"object\"]";
        fs::write(directory.join(CONFIG_FILE), body).unwrap();

        let refused = refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL);

        assert!(matches!(
            refused,
            Err(OverlayError::ConfigDocumentShape { .. })
        ));
        assert_eq!(
            fs::read_to_string(directory.join(CONFIG_FILE)).unwrap(),
            body
        );
    }

    #[test]
    fn rejects_unparsable_config_unchanged() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let directory = root.join(IDENTITY);
        fs::create_dir_all(&directory).unwrap();
        let body = "{ hand edited, half saved";
        fs::write(directory.join(CONFIG_FILE), body).unwrap();

        let err = refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL)
            .expect_err("an unreadable config must be reported");

        assert!(matches!(&err, OverlayError::ConfigDocument(_)), "{err:?}");
        assert_eq!(
            fs::read_to_string(directory.join(CONFIG_FILE)).unwrap(),
            body
        );
    }

    #[test]
    fn rejects_unsafe_identity() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        materialize_overlay(&root, &credentialed(Some(STALE_CREDENTIAL)), &registry())
            .expect("a neighbour to protect");

        for &(id, label) in UNSAFE_IDENTITIES {
            let err = refresh_config_credential(&root, id, FRESH_CREDENTIAL)
                .expect_err("an identity is a directory name and must be refused when it is not");

            assert!(
                matches!(&err, OverlayError::UnsafeIdentity(got) if got == id),
                "{label} ({id:?}) produced {err:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_directory() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        fs::create_dir_all(&root).unwrap();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        let body = "{\"credential\": \"victim\"}";
        fs::write(elsewhere.join(CONFIG_FILE), body).unwrap();
        std::os::unix::fs::symlink(&elsewhere, root.join(IDENTITY)).unwrap();

        let err = refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL)
            .expect_err("a linked overlay directory must be refused");

        assert!(
            matches!(&err, OverlayError::SymlinkedPath { .. }),
            "{err:?}"
        );
        assert_eq!(
            fs::read_to_string(elsewhere.join(CONFIG_FILE)).unwrap(),
            body
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_config() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let page = materialize_overlay(&root, &credentialed(Some(STALE_CREDENTIAL)), &registry())
            .expect("materialize");
        let outside = home.path().join("victim.json");
        let body = "{\"credential\": \"victim\"}";
        fs::write(&outside, body).unwrap();
        fs::remove_file(page.directory.join(CONFIG_FILE)).unwrap();
        std::os::unix::fs::symlink(&outside, page.directory.join(CONFIG_FILE)).unwrap();

        let err = refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL)
            .expect_err("a linked config must be refused");

        assert!(
            matches!(&err, OverlayError::SymlinkedPath { .. }),
            "{err:?}"
        );
        assert_eq!(fs::read_to_string(&outside).unwrap(), body);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_staging_name() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let page = materialize_overlay(&root, &credentialed(Some(STALE_CREDENTIAL)), &registry())
            .expect("materialize");
        let outside = home.path().join("victim.json");
        fs::write(&outside, "victim content").unwrap();
        plant_links_on_every_staging_name(&page.directory, CONFIG_FILE, &outside);

        let failure = refresh_config_credential(&root, IDENTITY, FRESH_CREDENTIAL)
            .expect_err("a link on the staging name must be refused");

        assert_refused_as_existing(&failure);
        assert_eq!(fs::read_to_string(&outside).unwrap(), "victim content");
        assert_eq!(
            config_of(&page.directory)[CREDENTIAL_KEY].as_str(),
            Some(STALE_CREDENTIAL),
            "a refused refresh must leave the published config whole"
        );
    }
}
