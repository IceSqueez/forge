#![expect(clippy::expect_used, reason = "test fixtures assert directly")]
use crate::common;
use crate::common::{
    ALERT_KIND, BLOB_IDENTITY, CHAT_KIND, IDENTITY, UNSAFE_IDENTITIES, names_in, registry,
    sub_alert_instance, unborn_root, with_kind,
};

use std::fs;

use forge_overlay::config::{HEADLINE, IMAGE, SOUND};
use forge_overlay::{
    OverlayConfig, OverlayError, RUNTIME_SOURCE, ResolvedMedia, SHOW_IMAGE, SHOW_MEDIA_DIRECTORY,
    SHOW_SOUND, clear_show_media, clip_reference, image_reference, materialize_overlay,
    place_show_media, show_media_overrides, show_media_page_path, without_show_media,
};
use forge_types::{ArgStack, Variant};
use rstest::rstest;
use tempfile::TempDir;

const CLIP_ULID: &str = "01J9P4S2M7Q8V3X5Y6Z7A8B9C0";
const PNG: &str = "png";
const PICTURE_BYTES: &[u8] = b"\x89PNG\r\n\x1a\n";

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn supplied(entries: &[(&str, &str)]) -> OverlayConfig {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), text(value)))
        .collect()
}

fn overrides(kind_id: &str, step: &OverlayConfig, args: &ArgStack) -> OverlayConfig {
    with_kind(kind_id, |descriptor| {
        show_media_overrides(descriptor, step, args)
    })
}

fn picture() -> ResolvedMedia {
    ResolvedMedia::new(IMAGE, BLOB_IDENTITY, PNG, PICTURE_BYTES.to_vec())
        .expect("a content id is a safe token")
}

mod overrides {
    use super::*;

    #[test]
    fn replace_image_and_sound_only() {
        let step = supplied(&[
            (HEADLINE, "New follower"),
            (SHOW_IMAGE, &image_reference(BLOB_IDENTITY)),
            (SHOW_SOUND, &clip_reference(CLIP_ULID)),
        ]);

        assert_eq!(
            overrides(ALERT_KIND, &step, &ArgStack::new()),
            supplied(&[
                (IMAGE, &image_reference(BLOB_IDENTITY)),
                (SOUND, &clip_reference(CLIP_ULID)),
            ])
        );
    }

    #[rstest]
    #[case::empty("")]
    #[case::spaces("   ")]
    #[case::tab_newline("\t\n")]
    fn empty_for_blank_pick(#[case] blank: &str) {
        let step = supplied(&[(SHOW_IMAGE, blank), (SHOW_SOUND, blank)]);

        assert!(overrides(ALERT_KIND, &step, &ArgStack::new()).is_empty());
    }

    #[test]
    fn expands_variable_from_run() {
        let args = ArgStack::new().set("sound".to_owned(), text(&clip_reference(CLIP_ULID)));
        let step = supplied(&[(SHOW_SOUND, " %sound% ")]);

        assert_eq!(
            overrides(ALERT_KIND, &step, &args),
            supplied(&[(SOUND, &clip_reference(CLIP_ULID))])
        );
    }

    #[test]
    fn imageless_look_keeps_only_sound() {
        let step = supplied(&[
            (SHOW_IMAGE, &image_reference(BLOB_IDENTITY)),
            (SHOW_SOUND, &clip_reference(CLIP_ULID)),
        ]);

        assert_eq!(
            overrides(CHAT_KIND, &step, &ArgStack::new()),
            supplied(&[(SOUND, &clip_reference(CLIP_ULID))])
        );
    }
}

#[test]
fn without_show_media_drops_picks() {
    let delivered = supplied(&[
        (HEADLINE, "New follower"),
        (SHOW_IMAGE, "forge-show-media/a.png"),
        (SHOW_SOUND, "forge-show-media/b.wav"),
    ]);

    assert_eq!(
        without_show_media(&delivered),
        supplied(&[(HEADLINE, "New follower")])
    );
}

#[derive(Clone, Copy)]
enum Operation {
    Place,
    Clear,
}

fn run(operation: Operation, root: &std::path::Path, identity: &str) -> Result<(), OverlayError> {
    match operation {
        Operation::Place => place_show_media(root, identity, &[picture()]).map(|_| ()),
        Operation::Clear => clear_show_media(root, identity),
    }
}

mod place {
    use super::*;

    #[test]
    fn returns_false_without_overlay_folder() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        fs::create_dir_all(&root).unwrap();

        let placed =
            place_show_media(&root, IDENTITY, &[picture()]).expect("an absent folder is no error");

        assert_eq!((placed, names_in(&root)), (false, Vec::<String>::new()));
    }

    #[test]
    fn page_path_names_written_file() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let report = materialize_overlay(&root, &sub_alert_instance(ALERT_KIND), &registry())
            .expect("the overlay materializes");

        let placed = place_show_media(&root, IDENTITY, &[picture()]).expect("the media is placed");

        assert!(placed);
        assert_eq!(
            fs::read(report.directory.join(show_media_page_path(&picture()))).unwrap(),
            PICTURE_BYTES
        );
    }

    #[test]
    fn survives_rematerialize() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let reg = registry();
        let report = materialize_overlay(&root, &sub_alert_instance(ALERT_KIND), &reg)
            .expect("the overlay materializes");
        place_show_media(&root, IDENTITY, &[picture()]).expect("the media is placed");

        materialize_overlay(&root, &sub_alert_instance(ALERT_KIND), &reg).expect("a second pass");

        assert_eq!(
            names_in(&report.directory.join(SHOW_MEDIA_DIRECTORY)),
            vec![picture().file_name().to_owned()]
        );
    }
}

mod clear {
    use super::*;

    #[test]
    fn removes_folder_keeping_page() {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        let report = materialize_overlay(&root, &sub_alert_instance(ALERT_KIND), &registry())
            .expect("the overlay materializes");
        let page = names_in(&report.directory);
        place_show_media(&root, IDENTITY, &[picture()]).expect("the media is placed");

        clear_show_media(&root, IDENTITY).expect("the folder clears");

        assert_eq!(names_in(&report.directory), page);
    }

    #[rstest]
    #[case::no_root(false)]
    #[case::no_folder(true)]
    fn ok_when_absent(#[case] materialized: bool) {
        let home = TempDir::new().unwrap();
        let root = unborn_root(&home);
        if materialized {
            materialize_overlay(&root, &sub_alert_instance(ALERT_KIND), &registry())
                .expect("the overlay materializes");
        }

        clear_show_media(&root, IDENTITY).expect("absence is no error");
    }
}

#[cfg(unix)]
#[rstest]
fn rejects_symlinked_folder(#[values(Operation::Place, Operation::Clear)] operation: Operation) {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    let elsewhere = home.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("keep.txt"), b"victim").unwrap();
    let report = materialize_overlay(&root, &sub_alert_instance(ALERT_KIND), &registry())
        .expect("the overlay materializes");
    std::os::unix::fs::symlink(&elsewhere, report.directory.join(SHOW_MEDIA_DIRECTORY)).unwrap();

    let refused = run(operation, &root, IDENTITY).expect_err("a linked folder is refused");

    assert!(
        matches!(refused, OverlayError::SymlinkedPath { .. }),
        "{refused:?}"
    );
    assert_eq!(names_in(&elsewhere), vec!["keep.txt".to_owned()]);
}

#[rstest]
fn rejects_unsafe_identity(#[values(Operation::Place, Operation::Clear)] operation: Operation) {
    let home = TempDir::new().unwrap();
    let root = unborn_root(&home);
    fs::create_dir_all(&root).unwrap();

    for &(identity, label) in UNSAFE_IDENTITIES {
        let refused = run(operation, &root, identity).expect_err("an unsafe identity is refused");

        assert!(
            matches!(&refused, OverlayError::UnsafeIdentity(got) if got == identity),
            "{label}: {refused:?}"
        );
    }
}

mod page {
    use super::*;

    #[test]
    fn runtime_declares_show_sound_key() {
        assert!(RUNTIME_SOURCE.contains(&format!("var SHOW_SOUND_KEY = \"{SHOW_SOUND}\";")));
    }

    #[test]
    fn runtime_reads_show_sound_on_delivery() {
        assert!(common::js_function(RUNTIME_SOURCE, "deliver").contains("values[SHOW_SOUND_KEY]"));
    }

    #[test]
    fn runtime_prefers_show_sound() {
        assert!(
            common::js_function(RUNTIME_SOURCE, "present")
                .contains("showSound || (config && config.sound)")
        );
    }

    #[test]
    fn runtime_strips_show_sound_from_look() {
        assert!(
            common::js_function(RUNTIME_SOURCE, "withoutShowToken")
                .contains("key !== SHOW_SOUND_KEY")
        );
    }

    #[test]
    fn alert_prefers_show_image() {
        let reg = registry();
        let script = reg
            .get(ALERT_KIND)
            .expect("the alert kind ships")
            .page_assets()
            .behavior;

        assert_eq!(
            (
                script.contains(&format!("var SHOW_IMAGE_KEY = \"{SHOW_IMAGE}\";")),
                script.contains("values[SHOW_IMAGE_KEY] || config.image")
            ),
            (true, true)
        );
    }
}
