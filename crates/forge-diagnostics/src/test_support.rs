use std::path::PathBuf;

use forge_update::{InstallKind, InstallLayout, UpdatableInstall};

use crate::issue_link::{FIELD_VERSION, IssueForm};
use crate::system_info::{
    AudioOutputs, DisplaySize, GpuFacts, HostFacts, IdentityScrubber, SpeechOutput, SystemInfo,
    WindowFacts,
};

pub fn issue_version(form: &IssueForm) -> Option<&str> {
    form.fields
        .iter()
        .find(|field| field.id == FIELD_VERSION)
        .map(|field| field.value.as_str())
}

pub(crate) const KIB: u64 = 1024;
pub(crate) const MIB: u64 = KIB * KIB;
pub(crate) const GIB: u64 = MIB * KIB;

pub fn scrubber(identities: &[&str]) -> IdentityScrubber {
    IdentityScrubber::new(identities.iter().map(|identity| (*identity).to_owned()))
}

pub fn info(window: WindowFacts, host: HostFacts) -> SystemInfo {
    SystemInfo {
        forge_version: "0.9.0".to_owned(),
        build_commit: "abc1234".to_owned(),
        release_build: true,
        window,
        host,
    }
}

pub(crate) fn appimage() -> InstallKind {
    InstallKind::Updatable(UpdatableInstall {
        layout: InstallLayout::LinuxAppImage,
        target: PathBuf::from("/opt/forge/forge.AppImage"),
    })
}

pub fn full_window() -> WindowFacts {
    WindowFacts {
        gpu: Some(GpuFacts {
            device: "Radeon RX".to_owned(),
            driver: "radv".to_owned(),
            driver_info: "Mesa 25.2".to_owned(),
            software_emulated: false,
        }),
        displays: vec![
            DisplaySize {
                width: 2560,
                height: 1440,
            },
            DisplaySize {
                width: 1920,
                height: 1080,
            },
        ],
        scale_factor: Some(1.5),
    }
}

pub fn full_host() -> HostFacts {
    HostFacts {
        install: Some(appimage()),
        os_name: Some("Arch Linux".to_owned()),
        os_version: Some("rolling".to_owned()),
        kernel: Some("6.17.1".to_owned()),
        cpu_model: Some("Ryzen 9".to_owned()),
        logical_cores: Some(32),
        total_memory_bytes: Some(64 * GIB),
        audio_outputs: Some(AudioOutputs {
            device_count: 2,
            speech: SpeechOutput::SystemDefault {
                device: Some("Speakers".to_owned()),
            },
        }),
        data_dir_bytes: Some(3 * MIB / 2),
        identity: IdentityScrubber::default(),
    }
}
