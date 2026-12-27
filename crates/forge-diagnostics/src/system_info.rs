use std::fs;
use std::path::Path;

use forge_audio::{DeviceInfo, pick_default_output_device};
use forge_types::OutputDevice;
use forge_update::{InstallKind, InstallLayout, ManualReason, detect_install, is_release_build};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

pub(crate) const BUILD_COMMIT: &str = env!("FORGE_BUILD_COMMIT");

const BYTES_PER_KIB: u64 = 1024;
const BYTE_UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
const ONE_DECIMAL_SCALE: f64 = 10.0;
const MIN_SCRUBBED_IDENTITY_LEN: usize = 3;
const REDACTED: &str = "[redacted]";
const UNKNOWN: &str = "unknown";
const USER_NAME_ENVS: [&str; 3] = ["USER", "USERNAME", "LOGNAME"];

#[cfg(target_os = "macos")]
const GPU_BACKEND: &str = "Metal";
#[cfg(target_os = "windows")]
const GPU_BACKEND: &str = "DirectX 11";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const GPU_BACKEND: &str = "wgpu (Vulkan or OpenGL)";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuFacts {
    pub device: String,
    pub driver: String,
    pub driver_info: String,
    pub software_emulated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplaySize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct WindowFacts {
    pub gpu: Option<GpuFacts>,
    pub displays: Vec<DisplaySize>,
    pub scale_factor: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpeechOutput {
    SystemDefault { device: Option<String> },
    Chosen { device: String },
    ChosenMissing { fallback: Option<String> },
    Unknown,
}

impl SpeechOutput {
    fn resolve(preference: Option<&OutputDevice>, devices: &[DeviceInfo]) -> Self {
        let Some(preference) = preference else {
            return SpeechOutput::Unknown;
        };
        let chosen = match preference {
            OutputDevice::Default => {
                return SpeechOutput::SystemDefault {
                    device: default_device_name(devices),
                };
            }
            OutputDevice::ById { id } => devices.iter().find(|device| device.id.as_str() == id),
            OutputDevice::ByName { name } => devices.iter().find(|device| &device.name == name),
        };
        match chosen {
            Some(device) => SpeechOutput::Chosen {
                device: device.name.clone(),
            },
            None => SpeechOutput::ChosenMissing {
                fallback: default_device_name(devices),
            },
        }
    }

    fn describe(&self) -> String {
        match self {
            SpeechOutput::SystemDefault { device } => system_default_label(device.as_deref()),
            SpeechOutput::Chosen { device } => device.clone(),
            SpeechOutput::ChosenMissing { fallback } => format!(
                "{} - chosen device not connected",
                system_default_label(fallback.as_deref())
            ),
            SpeechOutput::Unknown => UNKNOWN.to_owned(),
        }
    }
}

fn default_device_name(devices: &[DeviceInfo]) -> Option<String> {
    let default_id = pick_default_output_device(devices)?;
    devices
        .iter()
        .find(|device| device.id == default_id)
        .map(|device| device.name.clone())
}

fn system_default_label(device: Option<&str>) -> String {
    match device {
        Some(device) => format!("system default ({device})"),
        None => "system default".to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputs {
    pub device_count: usize,
    pub speech: SpeechOutput,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HostFacts {
    pub install: Option<InstallKind>,
    pub os_name: Option<String>,
    pub os_version: Option<String>,
    pub kernel: Option<String>,
    pub cpu_model: Option<String>,
    pub logical_cores: Option<usize>,
    pub total_memory_bytes: Option<u64>,
    pub audio_outputs: Option<AudioOutputs>,
    pub data_dir_bytes: Option<u64>,
    pub identity: IdentityScrubber,
}

impl HostFacts {
    pub fn collect(data_dir: &Path, speech_preference: Option<OutputDevice>) -> Self {
        let audio_outputs = forge_audio::list_output_devices()
            .inspect_err(|error| tracing::warn!(%error, "audio outputs unreadable for host facts"))
            .ok()
            .map(|devices| AudioOutputs {
                device_count: devices.len(),
                speech: SpeechOutput::resolve(speech_preference.as_ref(), &devices),
            });
        Self {
            audio_outputs,
            data_dir_bytes: directory_size(data_dir),
            ..Self::collect_static()
        }
    }

    pub(crate) fn collect_static() -> Self {
        let system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing())
                .with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .ok();
        let cpus = system.as_ref().map(System::cpus).unwrap_or_default();
        let cpu_model = cpus
            .first()
            .map(|cpu| cpu.brand().trim().to_owned())
            .filter(|brand| !brand.is_empty());
        let logical_cores = (!cpus.is_empty()).then_some(cpus.len());
        let total_memory_bytes = system
            .as_ref()
            .map(System::total_memory)
            .filter(|bytes| *bytes > 0);
        Self {
            install: Some(detect_install()),
            os_name: System::name().ok(),
            os_version: System::os_version().ok(),
            kernel: System::kernel_version().ok(),
            cpu_model,
            logical_cores,
            total_memory_bytes,
            audio_outputs: None,
            data_dir_bytes: None,
            identity: IdentityScrubber::current(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IdentityScrubber {
    needles: Vec<String>,
}

impl IdentityScrubber {
    pub fn new(identities: impl IntoIterator<Item = String>) -> Self {
        let mut needles: Vec<String> = identities
            .into_iter()
            .map(|identity| {
                identity
                    .trim()
                    .chars()
                    .flat_map(char::to_lowercase)
                    .collect::<String>()
            })
            .filter(|identity| identity.len() >= MIN_SCRUBBED_IDENTITY_LEN)
            .collect();
        needles.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        needles.dedup();
        Self { needles }
    }

    pub fn current() -> Self {
        let user_names = USER_NAME_ENVS
            .iter()
            .filter_map(|name| std::env::var(name).ok());
        let home = std::env::home_dir().map(|dir| dir.to_string_lossy().into_owned());
        Self::new(
            System::host_name()
                .ok()
                .into_iter()
                .chain(user_names)
                .chain(home),
        )
    }

    pub fn scrub(&self, text: &str) -> String {
        let mut scrubbed = String::with_capacity(text.len());
        let mut copied_until = 0;
        let mut position = 0;
        while let Some(rest) = text.get(position..).filter(|rest| !rest.is_empty()) {
            match self.longest_needle_at_start_of(rest) {
                Some(needle_len) => {
                    scrubbed.push_str(&text[copied_until..position]);
                    scrubbed.push_str(REDACTED);
                    position += needle_len;
                    copied_until = position;
                }
                None => position += rest.chars().next().map_or(1, char::len_utf8),
            }
        }
        scrubbed.push_str(&text[copied_until..]);
        scrubbed
    }

    fn longest_needle_at_start_of(&self, text: &str) -> Option<usize> {
        self.needles
            .iter()
            .find_map(|needle| case_folded_prefix_len(text, needle))
    }
}

fn case_folded_prefix_len(text: &str, folded_needle: &str) -> Option<usize> {
    let mut expected = folded_needle.chars();
    for (offset, found) in text.char_indices() {
        for folded in found.to_lowercase() {
            if expected.next() != Some(folded) {
                return None;
            }
        }
        if expected.as_str().is_empty() {
            return Some(offset + found.len_utf8());
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub enum InfoField {
    Forge,
    Build,
    Os,
    Kernel,
    Cpu,
    Memory,
    Gpu,
    GpuBackend,
    Displays,
    AudioOutputs,
    DataDir,
}

impl InfoField {
    pub const ALL: [InfoField; 11] = [
        InfoField::Forge,
        InfoField::Build,
        InfoField::Os,
        InfoField::Kernel,
        InfoField::Cpu,
        InfoField::Memory,
        InfoField::Gpu,
        InfoField::GpuBackend,
        InfoField::Displays,
        InfoField::AudioOutputs,
        InfoField::DataDir,
    ];

    fn report_label(self) -> &'static str {
        match self {
            InfoField::Forge => "forge",
            InfoField::Build => "Build",
            InfoField::Os => "OS",
            InfoField::Kernel => "Kernel",
            InfoField::Cpu => "CPU",
            InfoField::Memory => "Memory",
            InfoField::Gpu => "GPU",
            InfoField::GpuBackend => "GPU backend",
            InfoField::Displays => "Displays",
            InfoField::AudioOutputs => "Audio outputs",
            InfoField::DataDir => "Data folder size",
        }
    }
}

#[derive(Debug)]
pub struct SystemInfo {
    pub forge_version: String,
    pub build_commit: String,
    pub release_build: bool,
    pub window: WindowFacts,
    pub host: HostFacts,
}

impl SystemInfo {
    pub fn assemble(window: WindowFacts, host: HostFacts) -> Self {
        Self {
            forge_version: env!("CARGO_PKG_VERSION").to_owned(),
            build_commit: BUILD_COMMIT.to_owned(),
            release_build: is_release_build(),
            window,
            host,
        }
    }

    pub fn value(&self, field: InfoField) -> Option<String> {
        let raw = match field {
            InfoField::Forge => Some(format!("v{} ({})", self.forge_version, self.build_commit)),
            InfoField::Build => Some(self.build_value()),
            InfoField::Os => self.os_value(),
            InfoField::Kernel => self.host.kernel.clone(),
            InfoField::Cpu => self.cpu_value(),
            InfoField::Memory => self.host.total_memory_bytes.map(format_bytes),
            InfoField::Gpu => self.window.gpu.as_ref().map(gpu_value),
            InfoField::GpuBackend => Some(GPU_BACKEND.to_owned()),
            InfoField::Displays => self.displays_value(),
            InfoField::AudioOutputs => self.audio_value(),
            InfoField::DataDir => self.host.data_dir_bytes.map(format_bytes),
        }?;
        Some(self.host.identity.scrub(&raw))
    }

    pub fn to_report_text(&self) -> String {
        let mut lines = Vec::with_capacity(InfoField::ALL.len());
        for field in InfoField::ALL {
            let value = self.value(field).unwrap_or_else(|| UNKNOWN.to_owned());
            let label = field.report_label();
            if value.contains('\n') {
                lines.push(format!("{label}:"));
                lines.extend(value.lines().map(|line| format!("  - {line}")));
            } else {
                lines.push(format!("{label}: {value}"));
            }
        }
        lines.join("\n")
    }

    fn build_value(&self) -> String {
        if !self.release_build {
            return "dev".to_owned();
        }
        match &self.host.install {
            Some(install) => format!("release, {}", install_label(install)),
            None => "release".to_owned(),
        }
    }

    fn os_value(&self) -> Option<String> {
        let name = self.host.os_name.as_deref()?;
        let arch = std::env::consts::ARCH;
        Some(match self.host.os_version.as_deref() {
            Some(version) => format!("{name} {version} ({arch})"),
            None => format!("{name} ({arch})"),
        })
    }

    fn cpu_value(&self) -> Option<String> {
        let model = self.host.cpu_model.as_deref()?;
        Some(match self.host.logical_cores {
            Some(cores) => format!("{model}, {cores} logical cores"),
            None => model.to_owned(),
        })
    }

    pub fn display_sizes(&self) -> String {
        let displays = &self.window.displays;
        let sizes = displays
            .iter()
            .map(|size| format!("{}x{}", size.width, size.height))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{}: {sizes}", displays.len())
    }

    fn displays_value(&self) -> Option<String> {
        if self.window.displays.is_empty() {
            return None;
        }
        let sizes = self.display_sizes();
        Some(match self.window.scale_factor {
            Some(scale) => format!("{sizes} (window scale {scale})"),
            None => sizes,
        })
    }

    fn audio_value(&self) -> Option<String> {
        let outputs = self.host.audio_outputs.as_ref()?;
        let count = match outputs.device_count {
            0 => return Some("none".to_owned()),
            1 => "1 device".to_owned(),
            many => format!("{many} devices"),
        };
        Some(format!(
            "{count}; forge uses: {}",
            outputs.speech.describe()
        ))
    }
}

fn gpu_value(gpu: &GpuFacts) -> String {
    let driver = [gpu.driver.trim(), gpu.driver_info.trim()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut value = if driver.is_empty() {
        gpu.device.clone()
    } else {
        format!("{} ({driver})", gpu.device)
    };
    if gpu.software_emulated {
        value.push_str(" [software]");
    }
    value
}

fn install_label(install: &InstallKind) -> &'static str {
    match install {
        InstallKind::Updatable(updatable) => match updatable.layout {
            InstallLayout::MacAppBundle => "macOS app bundle",
            InstallLayout::WindowsPerUserMsi => "Windows installer (per-user)",
            InstallLayout::WindowsPortable => "Windows portable",
            InstallLayout::LinuxAppImage => "AppImage",
        },
        InstallKind::ManualOnly(reason) => match reason {
            ManualReason::NotReleaseBuild => "development build",
            ManualReason::UnsupportedPlatform => "unsupported platform",
            ManualReason::UnknownExecutable => "unknown location",
            ManualReason::MacTranslocated => "macOS app (translocated)",
            ManualReason::ReadOnlyLocation => "read-only location",
            ManualReason::WindowsMachineWideInstall => "Windows installer (all users)",
            ManualReason::LinuxPackageManaged => "system package",
        },
    }
}

pub fn format_bytes(bytes: u64) -> String {
    let divisor = BYTES_PER_KIB as f64;
    let mut value = bytes as f64;
    let mut unit = 0;
    while rounded_to_one_decimal(value) >= divisor && unit + 1 < BYTE_UNITS.len() {
        value /= divisor;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} {}", BYTE_UNITS[0])
    } else {
        format!("{value:.1} {}", BYTE_UNITS[unit])
    }
}

fn rounded_to_one_decimal(value: f64) -> f64 {
    (value * ONE_DECIMAL_SCALE).round() / ONE_DECIMAL_SCALE
}

fn directory_size(root: &Path) -> Option<u64> {
    if !fs::metadata(root).ok()?.is_dir() {
        return None;
    }
    let mut total: u64 = 0;
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) => {
                tracing::debug!(%error, "directory left out of the size total");
                continue;
            }
        };
        for entry in entries.flatten() {
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) => {
                    tracing::debug!(%error, "entry left out of the size total");
                    continue;
                }
            };
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                total = total.saturating_add(metadata.len());
            }
        }
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    use forge_audio::{DeviceId, DeviceInfo};
    use forge_types::OutputDevice;
    use forge_update::{InstallKind, InstallLayout, ManualReason, UpdatableInstall};
    use rstest::rstest;

    use super::{
        AudioOutputs, GpuFacts, HostFacts, IdentityScrubber, InfoField, SpeechOutput, WindowFacts,
        directory_size, format_bytes, install_label,
    };
    use crate::test_support::{GIB, KIB, MIB, appimage, full_host, full_window, info, scrubber};

    const TIB: u64 = GIB * KIB;

    fn device(id: &str, name: &str, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId::new(id),
            name: name.to_owned(),
            is_default,
        }
    }

    fn speakers_and_hdmi() -> Vec<DeviceInfo> {
        vec![
            device("hw:1", "HDMI", false),
            device("hw:0", "Speakers", true),
        ]
    }

    fn report_line(report: &str, label: &str) -> String {
        let prefix = format!("{label}:");
        report
            .lines()
            .find(|line| line.starts_with(&prefix))
            .map(str::to_owned)
            .expect("report has a line for the label")
    }

    fn by_id(id: &str) -> Option<OutputDevice> {
        Some(OutputDevice::ById { id: id.to_owned() })
    }

    fn by_name(name: &str) -> Option<OutputDevice> {
        Some(OutputDevice::ByName {
            name: name.to_owned(),
        })
    }

    fn speakers() -> Option<String> {
        Some("Speakers".to_owned())
    }

    fn host_with_speech(device_count: usize, speech: SpeechOutput) -> HostFacts {
        HostFacts {
            audio_outputs: Some(AudioOutputs {
                device_count,
                speech,
            }),
            ..full_host()
        }
    }

    mod format_bytes {
        use super::*;

        #[rstest]
        #[case::zero(0, "0 B")]
        #[case::one_byte(1, "1 B")]
        #[case::one_below_kib(KIB - 1, "1023 B")]
        #[case::one_kib(KIB, "1.0 KiB")]
        #[case::one_and_half_kib(KIB + KIB / 2, "1.5 KiB")]
        #[case::one_mib(MIB, "1.0 MiB")]
        #[case::one_gib(GIB, "1.0 GiB")]
        #[case::two_and_half_gib(5 * GIB / 2, "2.5 GiB")]
        #[case::one_tib(TIB, "1.0 TiB")]
        fn switches_unit(#[case] bytes: u64, #[case] expected: &str) {
            assert_eq!(format_bytes(bytes), expected);
        }

        #[rstest]
        #[case::below_rounding_boundary(1_048_524, "1023.9 KiB")]
        #[case::at_rounding_boundary(1_048_525, "1.0 MiB")]
        #[case::one_below_mib(MIB - 1, "1.0 MiB")]
        #[case::one_below_gib(GIB - 1, "1.0 GiB")]
        #[case::one_below_tib(TIB - 1, "1.0 TiB")]
        fn rounds_into_next_unit(#[case] bytes: u64, #[case] expected: &str) {
            assert_eq!(format_bytes(bytes), expected);
        }

        #[rstest]
        #[case::two_thousand_tib(2048 * TIB, "2048.0 TiB")]
        #[case::max(u64::MAX, "16777216.0 TiB")]
        fn stays_in_tib(#[case] bytes: u64, #[case] expected: &str) {
            assert_eq!(format_bytes(bytes), expected);
        }
    }

    mod directory_size {
        use super::*;

        #[test]
        fn sums_nested_files() {
            let root = tempfile::tempdir().expect("tempdir");
            let nested = root.path().join("a").join("b");
            fs::create_dir_all(&nested).expect("nested dirs");
            fs::create_dir(root.path().join("empty")).expect("empty dir");
            fs::write(root.path().join("top.db"), [0u8; 100]).expect("top file");
            fs::write(root.path().join("a").join("mid.log"), [0u8; 20]).expect("mid file");
            fs::write(nested.join("deep.bin"), [0u8; 3]).expect("deep file");

            assert_eq!(directory_size(root.path()), Some(123));
        }

        #[test]
        fn zero_for_empty_directory() {
            let root = tempfile::tempdir().expect("tempdir");

            assert_eq!(directory_size(root.path()), Some(0));
        }

        #[rstest]
        #[case::missing(|dir: &Path| dir.join("missing"))]
        #[case::file(|dir: &Path| {
            let file = dir.join("forge.db");
            fs::write(&file, [0u8; 10]).expect("file");
            file
        })]
        fn unknown_for_non_directory_root(#[case] make_root: fn(&Path) -> PathBuf) {
            let dir = tempfile::tempdir().expect("tempdir");

            let root = make_root(dir.path());

            assert_eq!(directory_size(&root), None);
        }

        #[cfg(unix)]
        #[test]
        fn ignores_inner_symlinks() {
            let outside = tempfile::tempdir().expect("outside");
            fs::write(outside.path().join("huge.bin"), [0u8; 500]).expect("outside file");
            let root = tempfile::tempdir().expect("tempdir");
            fs::write(root.path().join("own.db"), [0u8; 7]).expect("own file");
            std::os::unix::fs::symlink(outside.path(), root.path().join("linked_dir"))
                .expect("dir symlink");
            std::os::unix::fs::symlink(
                outside.path().join("huge.bin"),
                root.path().join("linked_file"),
            )
            .expect("file symlink");

            assert_eq!(directory_size(root.path()), Some(7));
        }

        #[cfg(unix)]
        #[test]
        fn follows_root_symlink() {
            let target = tempfile::tempdir().expect("target");
            fs::write(target.path().join("forge.db"), [0u8; 9]).expect("target file");
            let parent = tempfile::tempdir().expect("parent");
            let link = parent.path().join("data");
            std::os::unix::fs::symlink(target.path(), &link).expect("root symlink");

            assert_eq!(directory_size(&link), Some(9));
        }

        #[cfg(unix)]
        #[test]
        fn survives_symlink_loop() {
            let root = tempfile::tempdir().expect("tempdir");
            fs::write(root.path().join("own.db"), [0u8; 4]).expect("own file");
            std::os::unix::fs::symlink(root.path(), root.path().join("loop"))
                .expect("loop symlink");

            assert_eq!(directory_size(root.path()), Some(4));
        }
    }

    mod identity_scrubber {
        use super::*;

        #[rstest]
        #[case::every_occurrence_any_case(
            "Alice",
            "ALICE met alice and aLiCe",
            "[redacted] met [redacted] and [redacted]"
        )]
        #[case::keeps_non_ascii_around_hit(
            "alice",
            "Динамік alice ünïcode 🎧",
            "Динамік [redacted] ünïcode 🎧"
        )]
        #[case::cyrillic_upper_text(
            "Олександр",
            "ОЛЕКСАНДР і олександр",
            "[redacted] і [redacted]"
        )]
        #[case::cyrillic_upper_identity(
            "ОЛЕКСАНДР",
            "/home/Олександр/.config",
            "/home/[redacted]/.config"
        )]
        #[case::hyphenated_cyrillic("Ґанна-Єва", "ґАННА-єВА пише", "[redacted] пише")]
        #[case::dotted_capital_i("İpek", "x İPEK/y", "x [redacted]/y")]
        #[case::combining_dot("İpek", "İpek i\u{307}pek", "[redacted] [redacted]")]
        #[case::hit_after_growing_lowercase("alice", "İİİ ALICE ẞ", "İİİ [redacted] ẞ")]
        fn redacts_identity(#[case] identity: &str, #[case] text: &str, #[case] expected: &str) {
            assert_eq!(scrubber(&[identity]).scrub(text), expected);
        }

        #[test]
        fn ignores_short_identities() {
            let scrubber = scrubber(&["ab", "  xy  ", "", "abc"]);

            assert_eq!(scrubber.scrub("ab xy abcd"), "ab xy [redacted]d");
        }

        #[rstest]
        #[case::short_first(["alice", "/home/alice"])]
        #[case::long_first(["/home/alice", "alice"])]
        fn prefers_longer_overlap(#[case] identities: [&str; 2]) {
            let scrubber = scrubber(&identities);

            assert_eq!(
                scrubber.scrub("/home/alice/.local/share/forge"),
                "[redacted]/.local/share/forge",
            );
        }

        #[test]
        fn skips_inserted_marker() {
            let scrubber = scrubber(&["ted", "/home/ted"]);

            assert_eq!(
                scrubber.scrub("/home/ted/x and Ted"),
                "[redacted]/x and [redacted]",
            );
        }

        #[test]
        fn keeps_marker_containing_identity() {
            let scrubber = scrubber(&["red", "alice"]);

            assert_eq!(scrubber.scrub("alice red"), "[redacted] [redacted]");
        }

        #[rstest]
        #[case::different_cyrillic_name("Олександр", "Олексій")]
        #[case::cyrillic_prefix("Олександр", "оле")]
        #[case::dotted_capital_in_text("ali", "alİ")]
        #[case::plain_i_for_dotted_identity("İpek", "ipek")]
        fn keeps_partial_match(#[case] identity: &str, #[case] text: &str) {
            assert_eq!(scrubber(&[identity]).scrub(text), text);
        }

        #[rstest]
        #[case::default(IdentityScrubber::default())]
        #[case::empty(scrubber(&[]))]
        fn unchanged_without_identities(#[case] scrubber: IdentityScrubber) {
            let text = "Arch Linux rolling (x86_64)";

            assert_eq!(scrubber.scrub(text), text);
        }
    }

    mod install_label {
        use super::*;

        #[test]
        fn distinct_per_kind() {
            let updatable = [
                InstallLayout::MacAppBundle,
                InstallLayout::WindowsPerUserMsi,
                InstallLayout::WindowsPortable,
                InstallLayout::LinuxAppImage,
            ]
            .map(|layout| {
                InstallKind::Updatable(UpdatableInstall {
                    layout,
                    target: PathBuf::from("/opt/forge"),
                })
            });
            let manual = [
                ManualReason::NotReleaseBuild,
                ManualReason::UnsupportedPlatform,
                ManualReason::UnknownExecutable,
                ManualReason::MacTranslocated,
                ManualReason::ReadOnlyLocation,
                ManualReason::WindowsMachineWideInstall,
                ManualReason::LinuxPackageManaged,
            ]
            .map(InstallKind::ManualOnly);
            let kinds: Vec<InstallKind> = updatable.into_iter().chain(manual).collect();

            let labels: HashSet<&str> = kinds.iter().map(install_label).collect();

            assert_eq!(labels.len(), kinds.len(), "{labels:?}");
            assert!(labels.iter().all(|label| !label.trim().is_empty()));
        }
    }

    mod report {
        use super::*;

        #[test]
        fn lists_formatted_fields_in_order() {
            let info = info(full_window(), full_host());
            let backend = info.value(InfoField::GpuBackend).expect("backend");
            let arch = std::env::consts::ARCH;

            let expected = [
                "forge: v0.9.0 (abc1234)".to_owned(),
                "Build: release, AppImage".to_owned(),
                format!("OS: Arch Linux rolling ({arch})"),
                "Kernel: 6.17.1".to_owned(),
                "CPU: Ryzen 9, 32 logical cores".to_owned(),
                "Memory: 64.0 GiB".to_owned(),
                "GPU: Radeon RX (radv Mesa 25.2)".to_owned(),
                format!("GPU backend: {backend}"),
                "Displays: 2: 2560x1440, 1920x1080 (window scale 1.5)".to_owned(),
                "Audio outputs: 2 devices; forge uses: system default (Speakers)".to_owned(),
                "Data folder size: 1.5 MiB".to_owned(),
            ]
            .join("\n");

            assert_eq!(info.to_report_text(), expected);
        }

        #[test]
        fn labels_follow_info_field_order() {
            let report = info(WindowFacts::default(), HostFacts::default()).to_report_text();

            let labels: Vec<&str> = report
                .lines()
                .map(|line| line.split_once(':').map_or(line, |(label, _)| label))
                .collect();
            let expected: Vec<&str> = InfoField::ALL
                .iter()
                .map(|field| field.report_label())
                .collect();

            assert_eq!(labels, expected);
        }

        #[rstest]
        #[case::os(InfoField::Os)]
        #[case::kernel(InfoField::Kernel)]
        #[case::cpu(InfoField::Cpu)]
        #[case::memory(InfoField::Memory)]
        #[case::gpu(InfoField::Gpu)]
        #[case::displays(InfoField::Displays)]
        #[case::audio_outputs(InfoField::AudioOutputs)]
        #[case::data_dir(InfoField::DataDir)]
        fn marks_missing_fact_unknown(#[case] field: InfoField) {
            let report = info(WindowFacts::default(), HostFacts::default()).to_report_text();

            let label = field.report_label();
            assert_eq!(report_line(&report, label), format!("{label}: unknown"));
        }

        #[rstest]
        #[case::none(0, "Audio outputs: none")]
        #[case::singular(1, "Audio outputs: 1 device; forge uses: Headset")]
        fn counts_audio_outputs(#[case] device_count: usize, #[case] expected: &str) {
            let headset = SpeechOutput::Chosen {
                device: "Headset".to_owned(),
            };
            let report =
                info(full_window(), host_with_speech(device_count, headset)).to_report_text();

            assert_eq!(report_line(&report, "Audio outputs"), expected);
        }

        #[rstest]
        #[case::default_named(SpeechOutput::SystemDefault { device: speakers() }, "system default (Speakers)")]
        #[case::default_unnamed(SpeechOutput::SystemDefault { device: None }, "system default")]
        #[case::chosen(SpeechOutput::Chosen { device: "Headset".to_owned() }, "Headset")]
        #[case::missing_with_fallback(
            SpeechOutput::ChosenMissing { fallback: speakers() },
            "system default (Speakers) - chosen device not connected"
        )]
        #[case::missing_without_fallback(
            SpeechOutput::ChosenMissing { fallback: None },
            "system default - chosen device not connected"
        )]
        #[case::unknown(SpeechOutput::Unknown, "unknown")]
        fn describes_speech_output(#[case] speech: SpeechOutput, #[case] expected: &str) {
            let report = info(full_window(), host_with_speech(2, speech)).to_report_text();

            assert_eq!(
                report_line(&report, "Audio outputs"),
                format!("Audio outputs: 2 devices; forge uses: {expected}"),
            );
        }

        #[test]
        fn redacts_identities() {
            let leak = "BoxOfAlice";
            let mut info = info(
                WindowFacts {
                    gpu: Some(GpuFacts {
                        device: format!("{leak} GPU"),
                        driver: format!("{leak}-driver"),
                        driver_info: format!("/home/{leak}/mesa"),
                        software_emulated: false,
                    }),
                    ..full_window()
                },
                HostFacts {
                    os_name: Some(format!("{leak} OS")),
                    os_version: Some(format!("{leak}-1")),
                    kernel: Some(format!("6.1-{leak}")),
                    cpu_model: Some(format!("{leak} CPU")),
                    audio_outputs: Some(AudioOutputs {
                        device_count: 2,
                        speech: SpeechOutput::Chosen {
                            device: format!("{leak}'s headset"),
                        },
                    }),
                    identity: scrubber(&["boxofalice"]),
                    ..full_host()
                },
            );
            info.forge_version = format!("0.9.0-{leak}");
            info.build_commit = format!("{leak}-commit");

            let report = info.to_report_text();

            assert!(
                !report.to_ascii_lowercase().contains("boxofalice"),
                "{report}"
            );
            assert_eq!(report.matches("[redacted]").count(), 10, "{report}");
        }
    }

    mod speech_output {
        use super::*;

        #[rstest]
        #[case::no_preference(None, speakers_and_hdmi(), SpeechOutput::Unknown)]
        #[case::no_preference_without_devices(None, Vec::new(), SpeechOutput::Unknown)]
        #[case::default_with_devices(
            Some(OutputDevice::Default),
            speakers_and_hdmi(),
            SpeechOutput::SystemDefault { device: speakers() }
        )]
        #[case::default_without_devices(
            Some(OutputDevice::Default),
            Vec::new(),
            SpeechOutput::SystemDefault { device: None }
        )]
        #[case::id_connected(
            by_id("hw:1"),
            speakers_and_hdmi(),
            SpeechOutput::Chosen { device: "HDMI".to_owned() }
        )]
        #[case::id_missing(
            by_id("hw:9"),
            speakers_and_hdmi(),
            SpeechOutput::ChosenMissing { fallback: speakers() }
        )]
        #[case::id_matching_only_name(
            by_id("HDMI"),
            speakers_and_hdmi(),
            SpeechOutput::ChosenMissing { fallback: speakers() }
        )]
        #[case::id_without_devices(
            by_id("hw:1"),
            Vec::new(),
            SpeechOutput::ChosenMissing { fallback: None }
        )]
        #[case::name_connected(
            by_name("HDMI"),
            speakers_and_hdmi(),
            SpeechOutput::Chosen { device: "HDMI".to_owned() }
        )]
        #[case::name_missing(
            by_name("USB Headset"),
            speakers_and_hdmi(),
            SpeechOutput::ChosenMissing { fallback: speakers() }
        )]
        fn resolves_preference(
            #[case] preference: Option<OutputDevice>,
            #[case] devices: Vec<DeviceInfo>,
            #[case] expected: SpeechOutput,
        ) {
            assert_eq!(
                SpeechOutput::resolve(preference.as_ref(), &devices),
                expected
            );
        }
    }

    mod info_value {
        use super::*;

        #[rstest]
        #[case::dev_appimage(false, Some(appimage()), "dev")]
        #[case::dev_unknown_install(false, None, "dev")]
        #[case::release_appimage(true, Some(appimage()), "release, AppImage")]
        #[case::release_package(
            true,
            Some(InstallKind::ManualOnly(ManualReason::LinuxPackageManaged)),
            "release, system package"
        )]
        #[case::release_unknown_install(true, None, "release")]
        fn build(
            #[case] release_build: bool,
            #[case] install: Option<InstallKind>,
            #[case] expected: &str,
        ) {
            let mut info = info(
                WindowFacts::default(),
                HostFacts {
                    install,
                    ..HostFacts::default()
                },
            );
            info.release_build = release_build;

            assert_eq!(info.value(InfoField::Build).as_deref(), Some(expected));
        }

        #[rstest]
        #[case::both_parts("radv", "Mesa 25.2", false, "Radeon RX (radv Mesa 25.2)")]
        #[case::driver_only(" radv ", "  ", false, "Radeon RX (radv)")]
        #[case::info_only("", "Mesa 25.2", false, "Radeon RX (Mesa 25.2)")]
        #[case::no_parts("", " ", false, "Radeon RX")]
        #[case::software_with_driver("llvmpipe", "", true, "Radeon RX (llvmpipe) [software]")]
        #[case::software_only("", "", true, "Radeon RX [software]")]
        fn gpu(
            #[case] driver: &str,
            #[case] driver_info: &str,
            #[case] software_emulated: bool,
            #[case] expected: &str,
        ) {
            let window = WindowFacts {
                gpu: Some(GpuFacts {
                    device: "Radeon RX".to_owned(),
                    driver: driver.to_owned(),
                    driver_info: driver_info.to_owned(),
                    software_emulated,
                }),
                ..WindowFacts::default()
            };

            assert_eq!(
                info(window, HostFacts::default())
                    .value(InfoField::Gpu)
                    .as_deref(),
                Some(expected),
            );
        }

        #[rstest]
        #[case::os(InfoField::Os, format!("Arch Linux ({})", std::env::consts::ARCH))]
        #[case::cpu(InfoField::Cpu, "Ryzen 9".to_owned())]
        #[case::displays(InfoField::Displays, "2: 2560x1440, 1920x1080".to_owned())]
        fn omits_missing_part(#[case] field: InfoField, #[case] expected: String) {
            let host = HostFacts {
                os_version: None,
                logical_cores: None,
                ..full_host()
            };
            let window = WindowFacts {
                scale_factor: None,
                ..full_window()
            };

            assert_eq!(info(window, host).value(field), Some(expected));
        }
    }
}
