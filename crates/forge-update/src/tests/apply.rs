use std::ffi::OsString;
use std::path::Path;

#[cfg(unix)]
use super::harness::bundle_binary;
use super::harness::{FROM, Fixture, NEW_BUILD, OLD_BUILD, SCHEMA, Spawn, TO};
use crate::apply_state::ApplyPhase;
use crate::{
    ApplyFailure, ApplyMode, ChildExit, InstallLayout, SupervisorOutcome, UpdateReport,
    take_update_report,
};

fn not_applied_reason(fixture: &Fixture) -> ApplyFailure {
    match take_update_report(&fixture.data_dir, FROM).unwrap() {
        Some(UpdateReport::NotApplied { version, reason }) => {
            assert_eq!(version, TO);
            reason
        }
        other => panic!("expected a not-applied report, got {other:?}"),
    }
}

fn install_dir_names(fixture: &Fixture) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(&fixture.install_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

struct Entry<'a> {
    path: &'a str,
    body: &'a [u8],
    mode: u32,
}

fn archive(files: &[Entry<'_>], symlinks: &[(&str, &Path)]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    for entry in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(entry.body.len() as u64);
        header.set_mode(entry.mode);
        header.set_entry_type(tar::EntryType::Regular);
        builder
            .append_data(&mut header, entry.path, entry.body)
            .unwrap();
    }
    for (path, target) in symlinks {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        builder.append_link(&mut header, path, target).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

fn with_raw_entry(name: &[u8], body: &[u8]) -> Vec<u8> {
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut builder = tar::Builder::new(encoder);
    let mut header = tar::Header::new_gnu();
    header.set_size(NEW_BUILD.len() as u64);
    header.set_mode(0o755);
    builder
        .append_data(&mut header, "Forge.app/Contents/MacOS/forge", NEW_BUILD)
        .unwrap();
    let mut raw = tar::Header::new_gnu();
    raw.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
    raw.set_size(body.len() as u64);
    raw.set_mode(0o644);
    raw.set_entry_type(tar::EntryType::Regular);
    raw.set_cksum();
    builder.append(&raw, body).unwrap();
    builder.into_inner().unwrap().finish().unwrap()
}

#[cfg(unix)]
pub(super) fn valid_bundle() -> Vec<u8> {
    archive(
        &[
            Entry {
                path: "Forge.app/Contents/MacOS/forge",
                body: NEW_BUILD,
                mode: 0o750,
            },
            Entry {
                path: "Forge.app/Contents/Info.plist",
                body: b"<plist/>",
                mode: 0o640,
            },
        ],
        &[("Forge.app/Contents/MacOS/forge-link", Path::new("forge"))],
    )
}

pub(super) fn msi_installer(exit: ChildExit, target: &Path) -> Spawn {
    let target = target.to_path_buf();
    Spawn::child(move |_| {
        std::fs::write(&target, NEW_BUILD).unwrap();
        Some(exit)
    })
}

mod parent_wait {
    use super::*;

    #[test]
    fn leaves_install_untouched_when_parent_never_exits() {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::Restart);
        let mut host = fixture.host([]).parent_never_exits();

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert_eq!(
            not_applied_reason(&fixture),
            ApplyFailure::ParentStillRunning
        );
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert!(host.launches().is_empty());
        assert!(!fixture.staged.exists());
        assert!(fixture.records_cleared());
    }
}

mod swap {
    use super::*;

    #[test]
    fn renames_back_when_failing_mid_chain() {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPortable, ApplyMode::Restart);
        std::fs::remove_file(&fixture.staged).unwrap();
        let mut host = fixture.host([]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert!(matches!(
            not_applied_reason(&fixture),
            ApplyFailure::FileOperation { .. }
        ));
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert_eq!(install_dir_names(&fixture), ["forge.exe"]);
    }
}

mod failed_apply {
    use super::super::harness::Launch;
    use super::*;

    fn failed_apply_launches(mode: ApplyMode) -> Vec<Launch> {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPortable, mode);
        std::fs::remove_file(&fixture.staged).unwrap();
        let mut host = fixture.host([]);
        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();
        host.launches()
    }

    #[test]
    fn relaunches_old_build_when_restart_mode() {
        let launches = failed_apply_launches(ApplyMode::Restart);

        assert_eq!(launches.len(), 1);
        assert!(launches[0].args.is_empty());
        assert_eq!(launches[0].watched.as_deref(), Some(OLD_BUILD));
    }

    #[test]
    fn launches_nothing_when_on_quit_mode() {
        assert!(failed_apply_launches(ApplyMode::OnQuit).is_empty());
    }
}

mod windows_portable {
    use super::*;

    #[test]
    fn keeps_old_exe_as_backup() {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPortable, ApplyMode::OnQuit);
        let mut host = fixture.host([]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(fixture.running_build(), NEW_BUILD);
        assert_eq!(std::fs::read(fixture.previous()).unwrap(), OLD_BUILD);
        assert!(!fixture.staged.exists());
    }
}

#[cfg(unix)]
mod appimage {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn gives_new_build_old_mode_plus_execute() {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::OnQuit);
        std::fs::set_permissions(&fixture.target, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::fs::set_permissions(&fixture.staged, std::fs::Permissions::from_mode(0o600)).unwrap();
        let mut host = fixture.host([]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        let mode = std::fs::metadata(&fixture.target)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(fixture.running_build(), NEW_BUILD);
        assert_eq!(mode & 0o7777, 0o751);
    }
}

#[cfg(unix)]
mod bundle {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn swapped_bundle() -> Fixture {
        let fixture = Fixture::bundle(ApplyMode::OnQuit, &valid_bundle());
        let mut host = fixture.host([]);
        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();
        assert_eq!(outcome, SupervisorOutcome::AwaitingFirstStart);
        fixture
    }

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn installs_archived_app() {
        assert_eq!(swapped_bundle().running_build(), NEW_BUILD);
    }

    #[test]
    fn keeps_archived_modes() {
        let fixture = swapped_bundle();

        let contents = fixture.target.join("Contents");
        assert_eq!(mode_of(&bundle_binary(&fixture.target)), 0o750);
        assert_eq!(mode_of(&contents.join("Info.plist")), 0o640);
    }

    #[test]
    fn keeps_archived_symlinks() {
        let fixture = swapped_bundle();

        let link = fixture.target.join("Contents/MacOS/forge-link");
        assert_eq!(std::fs::read_link(link).unwrap(), Path::new("forge"));
    }

    #[test]
    fn keeps_old_bundle_as_backup() {
        let fixture = swapped_bundle();

        assert_eq!(
            std::fs::read(bundle_binary(&fixture.previous())).unwrap(),
            OLD_BUILD
        );
    }

    #[test]
    fn cleans_scratch() {
        let fixture = swapped_bundle();

        assert_eq!(
            install_dir_names(&fixture),
            [".forge-previous-Forge.app", "Forge.app"]
        );
    }
}

mod archive {
    use rstest::rstest;

    use super::*;

    fn bundle_entry(path: &str) -> Entry<'_> {
        Entry {
            path,
            body: NEW_BUILD,
            mode: 0o755,
        }
    }

    #[rstest]
    #[case::no_bundle(archive(&[bundle_entry("Contents/MacOS/forge")], &[]))]
    #[case::two_bundles(archive(
        &[
            bundle_entry("Forge.app/Contents/MacOS/forge"),
            bundle_entry("Other.app/Contents/MacOS/other"),
        ],
        &[],
    ))]
    fn refuses_app_bundle_count_other_than_one(#[case] payload: Vec<u8>) {
        let fixture = Fixture::bundle(ApplyMode::Restart, &payload);
        let mut host = fixture.host([]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert_eq!(not_applied_reason(&fixture), ApplyFailure::MalformedPayload);
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert_eq!(install_dir_names(&fixture), ["Forge.app"]);
    }

    #[test]
    fn refuses_parent_dir_entry() {
        let fixture = Fixture::bundle(
            ApplyMode::Restart,
            &with_raw_entry(b"../escaped", b"payload"),
        );
        let mut host = fixture.host([]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert_eq!(not_applied_reason(&fixture), ApplyFailure::MalformedPayload);
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert!(!fixture.install_dir.join("escaped").exists());
        assert!(!fixture.root.path().join("escaped").exists());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_write_through_symlink() {
        let outside = tempfile::tempdir().unwrap();
        let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut binary = tar::Header::new_gnu();
        binary.set_size(NEW_BUILD.len() as u64);
        binary.set_mode(0o755);
        builder
            .append_data(&mut binary, "Forge.app/Contents/MacOS/forge", NEW_BUILD)
            .unwrap();
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_size(0);
        builder
            .append_link(&mut link, "Forge.app/escape", outside.path())
            .unwrap();
        let mut planted = tar::Header::new_gnu();
        planted.set_size(7);
        planted.set_mode(0o644);
        builder
            .append_data(&mut planted, "Forge.app/escape/planted", &b"payload"[..])
            .unwrap();
        let payload = builder.into_inner().unwrap().finish().unwrap();
        let fixture = Fixture::bundle(ApplyMode::Restart, &payload);
        let mut host = fixture.host([]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert!(!outside.path().join("planted").exists());
        assert_eq!(fixture.running_build(), OLD_BUILD);
    }
}

mod msi {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::ok(0)]
    #[case::reboot_required(3010)]
    #[case::reboot_initiated(1641)]
    fn installs_candidate_on_success_code(#[case] code: i32) {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPerUserMsi, ApplyMode::Restart);
        let mut host = fixture.host([msi_installer(ChildExit::Code(code), &fixture.target)]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::Updated);
        assert_eq!(fixture.running_build(), NEW_BUILD);
        assert_eq!(host.launches().len(), 2);
    }

    #[test]
    fn runs_quiet_norestart_on_staged_package() {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPerUserMsi, ApplyMode::OnQuit);
        let mut host = fixture.host([msi_installer(ChildExit::Code(0), &fixture.target)]);

        fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        let installer = &host.launches()[0];
        assert_eq!(
            installer.program.file_name().unwrap(),
            OsString::from("msiexec.exe")
        );
        assert_eq!(
            installer.args,
            [
                OsString::from("/i"),
                fixture.staged.clone().into_os_string(),
                OsString::from("/qn"),
                OsString::from("/norestart"),
            ]
        );
    }

    #[rstest]
    #[case::fatal_1603(ChildExit::Code(1603), Some(1603))]
    #[case::code_1(ChildExit::Code(1), Some(1))]
    #[case::negative(ChildExit::Code(-1), Some(-1))]
    #[case::terminated(ChildExit::Terminated, None)]
    fn reports_exit_code_when_installer_fails(
        #[case] exit: ChildExit,
        #[case] expected: Option<i32>,
    ) {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPerUserMsi, ApplyMode::Restart);
        let mut host = fixture.host([Spawn::exits(exit)]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert_eq!(
            not_applied_reason(&fixture),
            ApplyFailure::InstallerFailed {
                exit_code: expected
            }
        );
        assert_eq!(fixture.running_build(), OLD_BUILD);
        assert!(!fixture.previous().exists());
    }

    #[test]
    fn kills_installer_past_timeout() {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPerUserMsi, ApplyMode::Restart);
        let mut host = fixture.host([Spawn::hangs()]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert_eq!(host.kills(), 1);
        assert_eq!(
            not_applied_reason(&fixture),
            ApplyFailure::InstallerTimedOut
        );
    }

    #[test]
    fn restores_previous_exe_when_candidate_crashes() {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPerUserMsi, ApplyMode::Restart);
        let mut host = fixture.host([
            msi_installer(ChildExit::Code(0), &fixture.target),
            Spawn::exits(ChildExit::Code(5)),
        ]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::RolledBack);
        assert_eq!(fixture.running_build(), OLD_BUILD);
    }

    #[test]
    fn puts_backup_back_when_failure_removed_target() {
        let fixture = Fixture::file_layout(InstallLayout::WindowsPerUserMsi, ApplyMode::Restart);
        let target = fixture.target.clone();
        let mut host = fixture.host([Spawn::child(move |_| {
            std::fs::remove_file(&target).unwrap();
            Some(ChildExit::Code(1603))
        })]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::NotApplied);
        assert_eq!(
            not_applied_reason(&fixture),
            ApplyFailure::InstallerFailed {
                exit_code: Some(1603)
            }
        );
        assert_eq!(std::fs::read(&fixture.target).unwrap(), OLD_BUILD);
        assert!(!fixture.previous().exists());
    }
}

mod on_quit {
    use super::*;

    #[test]
    fn waits_for_first_start_without_launching() {
        let fixture = Fixture::file_layout(InstallLayout::LinuxAppImage, ApplyMode::OnQuit);
        let mut host = fixture.host([]);

        let outcome = fixture.supervise(&mut host, Some(SCHEMA)).unwrap();

        assert_eq!(outcome, SupervisorOutcome::AwaitingFirstStart);
        assert!(host.launches().is_empty());
        assert_eq!(fixture.phase(), Some(ApplyPhase::AwaitingFirstStart));
        assert_eq!(fixture.running_build(), NEW_BUILD);
    }
}
