#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test fixtures assert directly"
)]
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::{Arc, Barrier};

use forge_durable::{
    copy_atomically, discard_leftovers_as_sole_writer, replace_atomically, write_atomically,
};
use rstest::rstest;
use tempfile::TempDir;

const TARGET: &str = "state.json";
const WRITERS: u8 = 8;
const PAYLOAD_LEN: usize = 256 * 1024;

fn names_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn observed_staged_name(target: &Path) -> String {
    let directory = target.parent().unwrap().to_owned();
    let mut staged = None;
    replace_atomically(target, |_| {
        staged = names_in(&directory)
            .into_iter()
            .find(|name| !target.ends_with(name));
        Ok(())
    })
    .unwrap();
    staged.expect("the fill runs while the staged sibling exists")
}

#[rstest]
#[case::write_atomically(|path: &Path| write_atomically(path, b"body"))]
#[case::discard_leftovers(|path: &Path| discard_leftovers_as_sole_writer(path))]
fn rejects_path_without_file_name(#[case] operation: fn(&Path) -> io::Result<()>) {
    let home = TempDir::new().unwrap();

    let failure = operation(&home.path().join("..")).unwrap_err();

    assert_eq!(failure.kind(), io::ErrorKind::InvalidInput);
}

mod write_atomically {
    use super::*;

    #[test]
    fn creates_missing_parent_dirs() {
        let home = TempDir::new().unwrap();
        let target = home.path().join("deep").join("er").join(TARGET);

        write_atomically(&target, b"first").unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"first");
    }

    #[test]
    fn replaces_existing_file() {
        let home = TempDir::new().unwrap();
        let target = home.path().join(TARGET);
        write_atomically(&target, b"first").unwrap();

        write_atomically(&target, b"second").unwrap();

        assert_eq!(fs::read(&target).unwrap(), b"second");
    }

    #[test]
    fn leaves_only_target_after_replacing() {
        let home = TempDir::new().unwrap();
        let target = home.path().join(TARGET);
        write_atomically(&target, b"first").unwrap();

        write_atomically(&target, b"second").unwrap();

        assert_eq!(names_in(home.path()), [TARGET]);
    }

    #[test]
    fn removes_staged_file_when_target_is_directory() {
        let home = TempDir::new().unwrap();
        let target = home.path().join(TARGET);
        fs::create_dir(&target).unwrap();

        write_atomically(&target, b"body").unwrap_err();

        assert_eq!(names_in(home.path()), [TARGET]);
        assert!(target.is_dir());
    }

    #[test]
    fn lands_one_whole_payload_when_writers_race() {
        let home = TempDir::new().unwrap();
        let target = Arc::new(home.path().join(TARGET));
        let start = Arc::new(Barrier::new(usize::from(WRITERS)));

        let writers: Vec<_> = (0..WRITERS)
            .map(|writer| {
                let (target, start) = (Arc::clone(&target), Arc::clone(&start));
                std::thread::spawn(move || {
                    start.wait();
                    write_atomically(&target, &vec![writer; PAYLOAD_LEN])
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap().unwrap();
        }

        let landed = fs::read(target.as_ref()).unwrap();
        assert_eq!(landed.len(), PAYLOAD_LEN);
        assert!(landed.iter().all(|byte| *byte == landed[0]), "torn write");
        assert_eq!(names_in(home.path()), [TARGET]);
    }
}

mod replace_atomically {
    use super::*;

    fn fail_fill_over_previous(home: &TempDir) -> io::Error {
        let target = home.path().join(TARGET);
        write_atomically(&target, b"previous").unwrap();
        replace_atomically(&target, |file| {
            file.write_all(b"half of the ne")?;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        })
        .unwrap_err()
    }

    #[test]
    fn returns_fill_error_when_fill_fails() {
        let home = TempDir::new().unwrap();

        let failure = fail_fill_over_previous(&home);

        assert_eq!(failure.kind(), io::ErrorKind::StorageFull);
    }

    #[test]
    fn keeps_previous_file_when_fill_fails() {
        let home = TempDir::new().unwrap();

        fail_fill_over_previous(&home);

        assert_eq!(fs::read(home.path().join(TARGET)).unwrap(), b"previous");
        assert_eq!(names_in(home.path()), [TARGET]);
    }

    #[test]
    fn leaves_no_file_when_fill_fails_on_new_target() {
        let home = TempDir::new().unwrap();

        replace_atomically(&home.path().join(TARGET), |_| {
            Err(io::Error::from(io::ErrorKind::Interrupted))
        })
        .unwrap_err();

        assert!(names_in(home.path()).is_empty());
    }
}

mod copy_atomically {
    use std::path::PathBuf;

    use super::*;

    const BYTES: &[u8] = b"\x00\xffbytes";

    fn copied(home: &TempDir) -> (PathBuf, PathBuf) {
        let source = home.path().join("source.db");
        let destination = home.path().join("copies").join("copy.db");
        fs::write(&source, BYTES).unwrap();
        copy_atomically(&source, &destination).unwrap();
        (source, destination)
    }

    #[test]
    fn writes_source_bytes_to_destination() {
        let home = TempDir::new().unwrap();

        let (_, destination) = copied(&home);

        assert_eq!(fs::read(&destination).unwrap(), BYTES);
    }

    #[test]
    fn keeps_source() {
        let home = TempDir::new().unwrap();

        let (source, _) = copied(&home);

        assert_eq!(fs::read(&source).unwrap(), BYTES);
    }

    #[test]
    fn keeps_destination_when_source_is_missing() {
        let home = TempDir::new().unwrap();
        let destination = home.path().join(TARGET);
        fs::write(&destination, b"previous").unwrap();

        let failure = copy_atomically(&home.path().join("absent"), &destination).unwrap_err();

        assert_eq!(failure.kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read(&destination).unwrap(), b"previous");
        assert_eq!(names_in(home.path()), [TARGET]);
    }
}

mod discard_leftovers {
    use super::*;

    #[test]
    fn removes_staged_file_left_by_crash() {
        let home = TempDir::new().unwrap();
        let target = home.path().join(TARGET);
        let staged = observed_staged_name(&target);
        fs::write(home.path().join(&staged), b"partial").unwrap();

        discard_leftovers_as_sole_writer(&target).unwrap();

        assert_eq!(names_in(home.path()), [TARGET]);
    }

    #[test]
    fn keeps_names_not_matching_staged_pattern() {
        let home = TempDir::new().unwrap();
        let kept = [
            TARGET,
            ".state.json",
            ".state.json.tmp",
            ".state.json.123.tmp",
            ".state.json..7.tmp",
            ".state.json.123..tmp",
            ".state.json.x.7.tmp",
            ".state.json.123.x.tmp",
            ".state.json.123.7.8.tmp",
            ".state.json.123.7.tmpx",
            ".state.json.-1.7.tmp",
            ".state.json.bak.123.7.tmp",
            ".state.jsonx.123.7.tmp",
            ".xstate.json.123.7.tmp",
            "state.json.123.7.tmp",
            "..state.json.123.7.tmp",
            ".other.json.123.7.tmp",
        ];
        for name in kept {
            fs::write(home.path().join(name), b"keep").unwrap();
        }
        for leftover in [".state.json.123.7.tmp", ".state.json.0.0.tmp"] {
            fs::write(home.path().join(leftover), b"partial").unwrap();
        }

        discard_leftovers_as_sole_writer(&home.path().join(TARGET)).unwrap();

        let mut expected = kept.map(str::to_owned).to_vec();
        expected.sort();
        assert_eq!(names_in(home.path()), expected);
    }

    #[test]
    fn removes_leftover_when_name_is_non_ascii() {
        let home = TempDir::new().unwrap();
        let target = home.path().join("сцена 1.json");
        fs::write(home.path().join(".сцена 1.json.9.3.tmp"), b"partial").unwrap();

        discard_leftovers_as_sole_writer(&target).unwrap();

        assert!(names_in(home.path()).is_empty());
    }

    #[test]
    fn succeeds_when_directory_is_missing() {
        let home = TempDir::new().unwrap();

        discard_leftovers_as_sole_writer(&home.path().join("absent").join(TARGET)).unwrap();

        assert!(names_in(home.path()).is_empty());
    }
}

#[cfg(unix)]
mod unix {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use forge_durable::{create_private, sync_dir, sync_parent};

    use super::*;

    const OWNER_ONLY: u32 = 0o600;
    const WIDE_FILE: u32 = 0o644;
    const PERMISSION_BITS: u32 = 0o777;

    fn mode_of(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & PERMISSION_BITS
    }

    #[rstest]
    #[case::sync_dir(|absent: &Path| sync_dir(absent))]
    #[case::sync_parent(|absent: &Path| sync_parent(&absent.join(TARGET)))]
    fn returns_not_found_when_directory_is_missing(#[case] sync: fn(&Path) -> io::Result<()>) {
        let home = TempDir::new().unwrap();

        let failure = sync(&home.path().join("absent")).unwrap_err();

        assert_eq!(failure.kind(), io::ErrorKind::NotFound);
    }

    mod write_atomically {
        use super::*;

        #[rstest]
        #[case::fresh_target(None)]
        #[case::wider_existing_target(Some(WIDE_FILE))]
        fn publishes_owner_only_file(#[case] existing_mode: Option<u32>) {
            let home = TempDir::new().unwrap();
            let target = home.path().join(TARGET);
            if let Some(mode) = existing_mode {
                fs::write(&target, b"old").unwrap();
                fs::set_permissions(&target, fs::Permissions::from_mode(mode)).unwrap();
            }

            write_atomically(&target, b"body").unwrap();

            assert_eq!(mode_of(&target), OWNER_ONLY);
        }

        #[test]
        fn replaces_target_link_without_writing_through() {
            let home = TempDir::new().unwrap();
            let victim = home.path().join("victim");
            fs::write(&victim, b"victim content").unwrap();
            let target = home.path().join(TARGET);
            symlink(&victim, &target).unwrap();

            write_atomically(&target, b"body").unwrap();

            assert_eq!(fs::read(&victim).unwrap(), b"victim content");
            assert!(fs::symlink_metadata(&target).unwrap().file_type().is_file());
        }
    }

    mod replace_atomically {
        use super::*;

        #[test]
        fn stages_owner_only_file() {
            let home = TempDir::new().unwrap();
            let target = home.path().join(TARGET);
            let mut staged_mode = None;

            replace_atomically(&target, |file| {
                staged_mode = Some(file.metadata()?.permissions().mode() & PERMISSION_BITS);
                Ok(())
            })
            .unwrap();

            assert_eq!(staged_mode, Some(OWNER_ONLY));
        }
    }

    mod create_private {
        use super::*;

        #[rstest]
        #[case::live_link(true)]
        #[case::dangling_link(false)]
        fn refuses_existing_link(#[case] link_target_exists: bool) {
            let home = TempDir::new().unwrap();
            let link_target = home.path().join("victim");
            if link_target_exists {
                fs::write(&link_target, b"victim content").unwrap();
            }
            let link = home.path().join("link");
            symlink(&link_target, &link).unwrap();

            let refused = create_private(&link).unwrap_err();

            assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        }

        #[rstest]
        #[case::live_link(true)]
        #[case::dangling_link(false)]
        fn leaves_link_target_untouched(#[case] link_target_exists: bool) {
            let home = TempDir::new().unwrap();
            let link_target = home.path().join("victim");
            if link_target_exists {
                fs::write(&link_target, b"victim content").unwrap();
            }
            let link = home.path().join("link");
            symlink(&link_target, &link).unwrap();

            create_private(&link).unwrap_err();

            let after = fs::read(&link_target).ok();
            assert_eq!(
                after,
                link_target_exists.then(|| b"victim content".to_vec())
            );
        }
    }

    mod discard_leftovers {
        use super::*;

        #[test]
        fn removes_link_leftover_without_touching_target() {
            let home = TempDir::new().unwrap();
            let victim = home.path().join("victim");
            fs::write(&victim, b"victim content").unwrap();
            symlink(&victim, home.path().join(".state.json.1.2.tmp")).unwrap();

            discard_leftovers_as_sole_writer(&home.path().join(TARGET)).unwrap();

            assert_eq!(names_in(home.path()), ["victim"]);
            assert_eq!(fs::read(&victim).unwrap(), b"victim content");
        }
    }
}
