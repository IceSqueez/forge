#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]
use std::path::{Path, PathBuf};

use forge_update::{
    InstallEnvironment, InstallKind, InstallLayout, ManualReason, UpdatableInstall,
    classify_install,
};
use rstest::rstest;

fn env(executable: impl Into<PathBuf>) -> InstallEnvironment {
    InstallEnvironment {
        release_build: true,
        executable: executable.into(),
        appimage: None,
        appdir: None,
        program_files: Vec::new(),
        local_app_data: None,
    }
}

fn updatable(layout: InstallLayout, target: impl Into<PathBuf>) -> InstallKind {
    InstallKind::Updatable(UpdatableInstall {
        layout,
        target: target.into(),
    })
}

fn manual(reason: ManualReason) -> InstallKind {
    InstallKind::ManualOnly(reason)
}

fn unwritable_dir(root: &Path) -> PathBuf {
    let blocker = root.join("not-a-dir");
    std::fs::write(&blocker, b"").unwrap();
    blocker
}

mod classify_install {
    use super::*;

    #[test]
    fn manual_without_release_marker() {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("Local");
        let mut environment = env(local.join("Programs").join("Forge").join("forge.exe"));
        environment.release_build = false;
        environment.appimage = Some(dir.path().join("forge.AppImage"));
        environment.appdir = Some(dir.path().to_path_buf());
        environment.local_app_data = Some(local);

        assert_eq!(
            classify_install(&environment),
            manual(ManualReason::NotReleaseBuild)
        );
    }

    #[cfg(target_os = "linux")]
    mod linux {
        use super::*;

        struct Mounted {
            _dir: tempfile::TempDir,
            image: PathBuf,
            foreign_image: PathBuf,
            blocked_image: PathBuf,
            mount: PathBuf,
            mounted_exe: PathBuf,
            mount_link: PathBuf,
            other_mount: PathBuf,
        }

        fn mounted() -> Mounted {
            let dir = tempfile::tempdir().unwrap();
            let mount = dir.path().join(".mount_forgeXYZ");
            let mounted_exe = mount.join("usr").join("bin").join("forge");
            std::fs::create_dir_all(mounted_exe.parent().unwrap()).unwrap();
            std::fs::write(&mounted_exe, b"").unwrap();
            let mount_link = dir.path().join("mount-link");
            std::os::unix::fs::symlink(&mount, &mount_link).unwrap();
            let other_mount = dir.path().join(".mount_terminalABC");
            std::fs::create_dir_all(&other_mount).unwrap();
            Mounted {
                image: dir.path().join("forge.AppImage"),
                foreign_image: dir.path().join("terminal.AppImage"),
                blocked_image: unwritable_dir(dir.path()).join("forge.AppImage"),
                mount,
                mounted_exe,
                mount_link,
                other_mount,
                _dir: dir,
            }
        }

        fn appimage_env(
            executable: &Path,
            appimage: &Path,
            appdir: Option<&Path>,
        ) -> InstallEnvironment {
            let mut environment = env(executable);
            environment.appimage = Some(appimage.to_path_buf());
            environment.appdir = appdir.map(Path::to_path_buf);
            environment
        }

        enum Scenario {
            ExeInMount,
            SymlinkedAppdir,
            SymlinkedMount,
            UnwritableImageDir,
            ForeignAppimage,
            AppimageWithoutAppdir,
            ExeOutsideAppdir,
            DistroPackage,
        }

        fn classify(scenario: Scenario) -> (InstallKind, InstallKind) {
            let m = mounted();
            let (environment, expected) = match scenario {
                Scenario::ExeInMount => (
                    appimage_env(&m.mounted_exe, &m.image, Some(&m.mount)),
                    updatable(InstallLayout::LinuxAppImage, &m.image),
                ),
                Scenario::SymlinkedAppdir => (
                    appimage_env(&m.mounted_exe, &m.image, Some(&m.mount_link)),
                    updatable(InstallLayout::LinuxAppImage, &m.image),
                ),
                Scenario::SymlinkedMount => (
                    appimage_env(
                        &m.mount_link.join("usr").join("bin").join("forge"),
                        &m.image,
                        Some(&m.mount),
                    ),
                    updatable(InstallLayout::LinuxAppImage, &m.image),
                ),
                Scenario::UnwritableImageDir => (
                    appimage_env(&m.mounted_exe, &m.blocked_image, Some(&m.mount)),
                    manual(ManualReason::ReadOnlyLocation),
                ),
                Scenario::ForeignAppimage => (
                    appimage_env(
                        Path::new("/usr/bin/forge"),
                        &m.foreign_image,
                        Some(&m.other_mount),
                    ),
                    manual(ManualReason::LinuxPackageManaged),
                ),
                Scenario::AppimageWithoutAppdir => (
                    appimage_env(&m.mounted_exe, &m.image, None),
                    manual(ManualReason::LinuxPackageManaged),
                ),
                Scenario::ExeOutsideAppdir => (
                    appimage_env(&m.mounted_exe, &m.image, Some(&m.other_mount)),
                    manual(ManualReason::LinuxPackageManaged),
                ),
                Scenario::DistroPackage => (
                    env("/usr/bin/forge"),
                    manual(ManualReason::LinuxPackageManaged),
                ),
            };
            (classify_install(&environment), expected)
        }

        #[rstest]
        #[case::exe_in_mount(Scenario::ExeInMount)]
        #[case::symlinked_appdir(Scenario::SymlinkedAppdir)]
        #[case::symlinked_mount(Scenario::SymlinkedMount)]
        #[case::unwritable_image_dir(Scenario::UnwritableImageDir)]
        #[case::foreign_appimage(Scenario::ForeignAppimage)]
        #[case::appimage_without_appdir(Scenario::AppimageWithoutAppdir)]
        #[case::exe_outside_appdir(Scenario::ExeOutsideAppdir)]
        #[case::distro_package(Scenario::DistroPackage)]
        fn requires_exe_from_appimage_mount(#[case] scenario: Scenario) {
            let (classified, expected) = classify(scenario);

            assert_eq!(classified, expected);
        }
    }

    #[cfg(target_os = "macos")]
    mod macos {
        use super::*;

        enum Scenario {
            WritableBundle,
            UnwritableBundle,
            Translocated,
            BareBinary,
        }

        #[rstest]
        #[case::writable_bundle(Scenario::WritableBundle)]
        #[case::unwritable_bundle(Scenario::UnwritableBundle)]
        #[case::translocated(Scenario::Translocated)]
        #[case::bare_binary(Scenario::BareBinary)]
        fn follows_enclosing_app_bundle(#[case] scenario: Scenario) {
            let dir = tempfile::tempdir().unwrap();
            let bundle = dir.path().join("Forge.app");
            let (environment, expected) = match scenario {
                Scenario::WritableBundle => (
                    env(bundle.join("Contents").join("MacOS").join("forge")),
                    updatable(InstallLayout::MacAppBundle, &bundle),
                ),
                Scenario::UnwritableBundle => (
                    env(unwritable_dir(dir.path())
                        .join("Forge.app")
                        .join("Contents")
                        .join("MacOS")
                        .join("forge")),
                    manual(ManualReason::ReadOnlyLocation),
                ),
                Scenario::Translocated => (
                    env(
                        "/private/var/folders/xy/T/AppTranslocation/0A1B/d/Forge.app/Contents/MacOS/forge",
                    ),
                    manual(ManualReason::MacTranslocated),
                ),
                Scenario::BareBinary => (
                    env("/usr/local/bin/forge"),
                    manual(ManualReason::UnknownExecutable),
                ),
            };

            assert_eq!(classify_install(&environment), expected);
        }
    }

    #[cfg(target_os = "windows")]
    mod windows {
        use super::*;

        enum Scenario {
            MachineWide,
            MachineWideOtherCase,
            PerUserMsi,
            Portable,
            ProgramFilesSibling,
            UnwritablePortable,
        }

        #[rstest]
        #[case::machine_wide(Scenario::MachineWide)]
        #[case::machine_wide_other_case(Scenario::MachineWideOtherCase)]
        #[case::per_user_msi(Scenario::PerUserMsi)]
        #[case::portable(Scenario::Portable)]
        #[case::program_files_sibling(Scenario::ProgramFilesSibling)]
        #[case::unwritable_portable(Scenario::UnwritablePortable)]
        fn follows_install_root_of_executable(#[case] scenario: Scenario) {
            let dir = tempfile::tempdir().unwrap();
            let program_files = dir.path().join("Program Files");
            let program_files_x86 = dir.path().join("Program Files (x86)");
            let local = dir.path().join("Local");
            let per_user_dir = local.join("Programs").join("Forge");
            let sibling_dir = dir.path().join("Program Files Extra");
            for created in [
                &program_files,
                &program_files_x86,
                &per_user_dir,
                &sibling_dir,
            ] {
                std::fs::create_dir_all(created).unwrap();
            }
            let (executable, expected) = match scenario {
                Scenario::MachineWide => (
                    program_files.join("Forge").join("bin").join("forge.exe"),
                    manual(ManualReason::WindowsMachineWideInstall),
                ),
                Scenario::MachineWideOtherCase => (
                    PathBuf::from(program_files_x86.to_string_lossy().to_uppercase())
                        .join("Forge")
                        .join("forge.exe"),
                    manual(ManualReason::WindowsMachineWideInstall),
                ),
                Scenario::PerUserMsi => {
                    let exe = per_user_dir.join("forge.exe");
                    (
                        exe.clone(),
                        updatable(InstallLayout::WindowsPerUserMsi, exe),
                    )
                }
                Scenario::Portable => {
                    let exe = dir.path().join("forge.exe");
                    (exe.clone(), updatable(InstallLayout::WindowsPortable, exe))
                }
                Scenario::ProgramFilesSibling => {
                    let exe = sibling_dir.join("forge.exe");
                    (exe.clone(), updatable(InstallLayout::WindowsPortable, exe))
                }
                Scenario::UnwritablePortable => (
                    unwritable_dir(dir.path()).join("forge.exe"),
                    manual(ManualReason::ReadOnlyLocation),
                ),
            };
            let mut environment = env(executable);
            environment.program_files = vec![program_files, program_files_x86];
            environment.local_app_data = Some(local);

            assert_eq!(classify_install(&environment), expected);
        }
    }
}

mod staging_dir {
    use super::*;

    #[test]
    fn is_next_to_target() {
        let install = UpdatableInstall {
            layout: InstallLayout::LinuxAppImage,
            target: PathBuf::from("/home/nova/Apps/forge.AppImage"),
        };

        assert_eq!(install.staging_dir(), Some(Path::new("/home/nova/Apps")));
    }
}

#[cfg(target_os = "windows")]
mod leftover_machine_install {
    use forge_update::leftover_machine_install;

    use super::*;

    struct MachineInstall {
        dir: tempfile::TempDir,
        program_files: PathBuf,
        install_dir: PathBuf,
        empty_root: PathBuf,
    }

    fn machine_install() -> MachineInstall {
        let dir = tempfile::tempdir().unwrap();
        let program_files = dir.path().join("Program Files");
        let install_dir = program_files.join("Forge");
        std::fs::create_dir_all(install_dir.join("bin")).unwrap();
        std::fs::write(install_dir.join("bin").join("forge.exe"), b"").unwrap();
        let empty_root = dir.path().join("Program Files (x86)");
        std::fs::create_dir_all(&empty_root).unwrap();
        MachineInstall {
            dir,
            program_files,
            install_dir,
            empty_root,
        }
    }

    fn leftover_for(root: PathBuf, executable: PathBuf) -> Option<PathBuf> {
        let mut environment = env(executable);
        environment.program_files = vec![root];
        leftover_machine_install(&environment)
    }

    #[test]
    fn reported_when_running_from_per_user_copy() {
        let fixture = machine_install();

        let leftover = leftover_for(
            fixture.program_files.clone(),
            fixture.dir.path().join("Local").join("forge.exe"),
        );

        assert_eq!(leftover, Some(fixture.install_dir));
    }

    #[test]
    fn absent_when_running_from_machine_copy() {
        let fixture = machine_install();

        let leftover = leftover_for(
            fixture.program_files.clone(),
            fixture.install_dir.join("bin").join("forge.exe"),
        );

        assert_eq!(leftover, None);
    }

    #[test]
    fn absent_when_no_machine_copy_exists() {
        let fixture = machine_install();

        let leftover = leftover_for(
            fixture.empty_root.clone(),
            fixture.dir.path().join("forge.exe"),
        );

        assert_eq!(leftover, None);
    }
}
