mod shown;

use std::fs;
use std::path::Path;

use forge_audio::{DeviceInfo, OutputDevice, pick_default_output_device};
use forge_update::{InstallKind, InstallLayout, ManualReason, detect_install, is_release_build};
use gpui::{App, Window};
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
pub(crate) struct GpuFacts {
    device: String,
    driver: String,
    driver_info: String,
    software_emulated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplaySize {
    width: u32,
    height: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct WindowFacts {
    pub(crate) gpu: Option<GpuFacts>,
    pub(crate) displays: Vec<DisplaySize>,
    pub(crate) scale_factor: Option<f32>,
}

impl WindowFacts {
    pub(crate) fn read(window: &Window, cx: &App) -> Self {
        let gpu = window.gpu_specs().map(|specs| GpuFacts {
            device: specs.device_name,
            driver: specs.driver_name,
            driver_info: specs.driver_info,
            software_emulated: specs.is_software_emulated,
        });
        let displays = cx
            .displays()
            .iter()
            .map(|display| {
                let size = display.bounds().size;
                DisplaySize {
                    width: u32::from(size.width),
                    height: u32::from(size.height),
                }
            })
            .collect();
        Self {
            gpu,
            displays,
            scale_factor: Some(window.scale_factor()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SpeechOutput {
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
pub(crate) struct AudioOutputs {
    device_count: usize,
    speech: SpeechOutput,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct HostFacts {
    pub(crate) install: Option<InstallKind>,
    pub(crate) os_name: Option<String>,
    pub(crate) os_version: Option<String>,
    pub(crate) kernel: Option<String>,
    pub(crate) cpu_model: Option<String>,
    pub(crate) logical_cores: Option<usize>,
    pub(crate) total_memory_bytes: Option<u64>,
    pub(crate) audio_outputs: Option<AudioOutputs>,
    pub(crate) data_dir_bytes: Option<u64>,
    pub(crate) identity: IdentityScrubber,
}

impl HostFacts {
    pub(crate) fn collect(data_dir: &Path, speech_preference: Option<OutputDevice>) -> Self {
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
pub(crate) struct IdentityScrubber {
    needles: Vec<String>,
}

impl IdentityScrubber {
    pub(crate) fn new(identities: impl IntoIterator<Item = String>) -> Self {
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

    pub(crate) fn current() -> Self {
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

    pub(crate) fn scrub(&self, text: &str) -> String {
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
pub(crate) enum InfoField {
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
    pub(crate) const ALL: [InfoField; 11] = [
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
pub(crate) struct SystemInfo {
    pub(crate) forge_version: String,
    pub(crate) build_commit: String,
    pub(crate) release_build: bool,
    pub(crate) window: WindowFacts,
    pub(crate) host: HostFacts,
}

impl SystemInfo {
    pub(crate) fn assemble(window: WindowFacts, host: HostFacts) -> Self {
        Self {
            forge_version: env!("CARGO_PKG_VERSION").to_owned(),
            build_commit: BUILD_COMMIT.to_owned(),
            release_build: is_release_build(),
            window,
            host,
        }
    }

    pub(crate) fn value(&self, field: InfoField) -> Option<String> {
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

    pub(crate) fn to_report_text(&self) -> String {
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

    fn display_sizes(&self) -> String {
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

pub(crate) fn format_bytes(bytes: u64) -> String {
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
    use std::path::PathBuf;

    use forge_audio::{DeviceId, DeviceInfo, OutputDevice};
    use forge_update::{InstallKind, InstallLayout, ManualReason, UpdatableInstall};

    use super::{
        AudioOutputs, DisplaySize, GpuFacts, HostFacts, IdentityScrubber, InfoField, SpeechOutput,
        SystemInfo, WindowFacts, directory_size, format_bytes, install_label,
    };

    const KIB: u64 = 1024;
    const MIB: u64 = KIB * KIB;
    const GIB: u64 = MIB * KIB;
    const TIB: u64 = GIB * KIB;

    fn scrubber(identities: &[&str]) -> IdentityScrubber {
        IdentityScrubber::new(identities.iter().map(|identity| (*identity).to_owned()))
    }

    fn info(window: WindowFacts, host: HostFacts) -> SystemInfo {
        SystemInfo {
            forge_version: "0.9.0".to_owned(),
            build_commit: "abc1234".to_owned(),
            release_build: true,
            window,
            host,
        }
    }

    #[test]
    fn the_build_line_follows_the_interface_language() {
        let dev = |language| {
            crate::app::i18n::install_language(language);
            let mut shown = info(full_window(), full_host());
            shown.release_build = false;
            shown.shown_value(InfoField::Build)
        };
        let release = |language| {
            crate::app::i18n::install_language(language);
            let mut host = full_host();
            host.install = None;
            info(full_window(), host).shown_value(InfoField::Build)
        };

        assert_eq!(dev(forge_storage::Language::En).as_deref(), Some("dev"));
        assert_eq!(
            dev(forge_storage::Language::Uk).as_deref(),
            Some("\u{440}\u{43e}\u{437}\u{440}\u{43e}\u{431}\u{43a}\u{430}")
        );
        assert_eq!(
            release(forge_storage::Language::En).as_deref(),
            Some("release")
        );
        assert_eq!(
            release(forge_storage::Language::Uk).as_deref(),
            Some("\u{440}\u{435}\u{43b}\u{456}\u{437}")
        );
        crate::app::i18n::install_language(forge_storage::Language::En);
    }

    #[test]
    fn a_shown_value_never_carries_the_identity_the_host_scrubs() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let mut host = full_host();
        host.cpu_model = Some("Ryzen of streamer".to_owned());
        host.identity = scrubber(&["streamer"]);

        let shown = info(full_window(), host).shown_value(InfoField::Cpu);

        assert!(
            shown
                .as_deref()
                .is_some_and(|cpu| !cpu.contains("streamer")),
            "{shown:?}"
        );
    }

    fn appimage() -> InstallKind {
        InstallKind::Updatable(UpdatableInstall {
            layout: InstallLayout::LinuxAppImage,
            target: PathBuf::from("/opt/forge/forge.AppImage"),
        })
    }

    fn full_window() -> WindowFacts {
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

    fn full_host() -> HostFacts {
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

    #[test]
    fn format_bytes_switches_units_at_each_power_of_1024() {
        for (bytes, expected) in [
            (0, "0 B"),
            (1, "1 B"),
            (KIB - 1, "1023 B"),
            (KIB, "1.0 KiB"),
            (KIB + KIB / 2, "1.5 KiB"),
            (MIB, "1.0 MiB"),
            (GIB, "1.0 GiB"),
            (5 * GIB / 2, "2.5 GiB"),
            (TIB, "1.0 TiB"),
        ] {
            assert_eq!(format_bytes(bytes), expected, "{bytes}");
        }
    }

    #[test]
    fn format_bytes_moves_to_the_next_unit_when_rounding_reaches_1024() {
        for (bytes, expected) in [
            (1_048_524, "1023.9 KiB"),
            (1_048_525, "1.0 MiB"),
            (MIB - 1, "1.0 MiB"),
            (GIB - 1, "1.0 GiB"),
            (TIB - 1, "1.0 TiB"),
        ] {
            assert_eq!(format_bytes(bytes), expected, "{bytes}");
        }
    }

    #[test]
    fn format_bytes_stays_in_tib_above_the_largest_unit() {
        assert_eq!(format_bytes(2048 * TIB), "2048.0 TiB");
        assert_eq!(format_bytes(u64::MAX), "16777216.0 TiB");
    }

    #[test]
    fn directory_size_sums_files_in_every_nested_directory() {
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
    fn directory_size_of_an_empty_directory_is_zero() {
        let root = tempfile::tempdir().expect("tempdir");

        assert_eq!(directory_size(root.path()), Some(0));
    }

    #[test]
    fn directory_size_is_unknown_for_a_missing_or_file_root() {
        let root = tempfile::tempdir().expect("tempdir");
        let file = root.path().join("forge.db");
        fs::write(&file, [0u8; 10]).expect("file");

        assert_eq!(directory_size(&root.path().join("missing")), None);
        assert_eq!(directory_size(&file), None);
    }

    #[cfg(unix)]
    #[test]
    fn directory_size_does_not_follow_symlinks_inside_the_tree() {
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
    fn directory_size_follows_a_root_symlink_to_its_target_directory() {
        let target = tempfile::tempdir().expect("target");
        fs::write(target.path().join("forge.db"), [0u8; 9]).expect("target file");
        let parent = tempfile::tempdir().expect("parent");
        let link = parent.path().join("data");
        std::os::unix::fs::symlink(target.path(), &link).expect("root symlink");

        assert_eq!(directory_size(&link), Some(9));
    }

    #[cfg(unix)]
    #[test]
    fn directory_size_survives_a_symlink_loop() {
        let root = tempfile::tempdir().expect("tempdir");
        fs::write(root.path().join("own.db"), [0u8; 4]).expect("own file");
        std::os::unix::fs::symlink(root.path(), root.path().join("loop")).expect("loop symlink");

        assert_eq!(directory_size(root.path()), Some(4));
    }

    #[test]
    fn scrubber_redacts_identities_as_each_case_expects() {
        for (label, identities, text, expected) in [
            (
                "scrubber_redacts_every_occurrence_regardless_of_case",
                "Alice",
                "ALICE met alice and aLiCe",
                "[redacted] met [redacted] and [redacted]",
            ),
            (
                "scrubber_leaves_non_ascii_text_around_a_hit_intact",
                "alice",
                "Динамік alice ünïcode 🎧",
                "Динамік [redacted] ünïcode 🎧",
            ),
        ] {
            let scrubber = scrubber(&[identities]);

            assert_eq!(scrubber.scrub(text), expected, "{label}");
        }
    }

    #[test]
    fn scrubber_ignores_identities_shorter_than_three_characters_after_trimming() {
        let scrubber = scrubber(&["ab", "  xy  ", "", "abc"]);

        assert_eq!(scrubber.scrub("ab xy abcd"), "ab xy [redacted]d");
    }

    #[test]
    fn scrubber_prefers_the_longer_overlapping_identity_whatever_the_input_order() {
        for identities in [["alice", "/home/alice"], ["/home/alice", "alice"]] {
            let scrubber = scrubber(&identities);

            assert_eq!(
                scrubber.scrub("/home/alice/.local/share/forge"),
                "[redacted]/.local/share/forge",
                "{identities:?}",
            );
        }
    }

    #[test]
    fn scrubber_does_not_rescan_an_inserted_marker_for_a_shorter_identity() {
        let scrubber = scrubber(&["ted", "/home/ted"]);

        assert_eq!(
            scrubber.scrub("/home/ted/x and Ted"),
            "[redacted]/x and [redacted]",
        );
    }

    #[test]
    fn scrubber_keeps_markers_intact_when_an_identity_is_part_of_the_marker() {
        let scrubber = scrubber(&["red", "alice"]);

        assert_eq!(scrubber.scrub("alice red"), "[redacted] [redacted]");
    }

    #[test]
    fn scrubber_redacts_cyrillic_and_dotted_capital_identities_written_in_another_case() {
        for (identity, text, expected) in [
            (
                "Олександр",
                "ОЛЕКСАНДР і олександр",
                "[redacted] і [redacted]",
            ),
            (
                "ОЛЕКСАНДР",
                "/home/Олександр/.config",
                "/home/[redacted]/.config",
            ),
            ("Ґанна-Єва", "ґАННА-єВА пише", "[redacted] пише"),
            ("İpek", "x İPEK/y", "x [redacted]/y"),
            ("İpek", "İpek i\u{307}pek", "[redacted] [redacted]"),
        ] {
            assert_eq!(
                scrubber(&[identity]).scrub(text),
                expected,
                "{identity} in {text}"
            );
        }
    }

    #[test]
    fn scrubber_finds_a_hit_after_text_whose_lowercase_form_is_longer() {
        assert_eq!(
            scrubber(&["alice"]).scrub("İİİ ALICE ẞ"),
            "İİİ [redacted] ẞ",
        );
    }

    #[test]
    fn scrubber_keeps_text_that_only_partly_matches_a_folded_identity() {
        for (identity, text) in [
            ("Олександр", "Олексій"),
            ("Олександр", "оле"),
            ("ali", "alİ"),
            ("İpek", "ipek"),
        ] {
            assert_eq!(
                scrubber(&[identity]).scrub(text),
                text,
                "{identity} in {text}"
            );
        }
    }

    #[test]
    fn scrubber_without_identities_returns_text_unchanged() {
        let text = "Arch Linux rolling (x86_64)";

        assert_eq!(IdentityScrubber::default().scrub(text), text);
        assert_eq!(scrubber(&[]).scrub(text), text);
    }

    #[test]
    fn install_label_names_every_install_kind_distinctly() {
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

    #[test]
    fn report_lists_every_field_in_order_with_its_formatted_value() {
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
    fn report_labels_follow_info_field_order() {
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

    #[test]
    fn report_marks_every_missing_fact_unknown() {
        let report = info(WindowFacts::default(), HostFacts::default()).to_report_text();

        for field in [
            InfoField::Os,
            InfoField::Kernel,
            InfoField::Cpu,
            InfoField::Memory,
            InfoField::Gpu,
            InfoField::Displays,
            InfoField::AudioOutputs,
            InfoField::DataDir,
        ] {
            let label = field.report_label();
            assert_eq!(report_line(&report, label), format!("{label}: unknown"));
        }
    }

    #[test]
    fn report_says_none_without_devices_and_uses_singular_for_one_device() {
        let headset = SpeechOutput::Chosen {
            device: "Headset".to_owned(),
        };
        for (device_count, expected) in [
            (0, "Audio outputs: none"),
            (1, "Audio outputs: 1 device; forge uses: Headset"),
        ] {
            let host = HostFacts {
                audio_outputs: Some(AudioOutputs {
                    device_count,
                    speech: headset.clone(),
                }),
                ..full_host()
            };
            let report = info(full_window(), host).to_report_text();

            assert_eq!(report_line(&report, "Audio outputs"), expected);
        }
    }

    #[test]
    fn report_describes_the_speech_output_for_every_resolution() {
        for (speech, expected) in [
            (
                SpeechOutput::SystemDefault {
                    device: Some("Speakers".to_owned()),
                },
                "system default (Speakers)",
            ),
            (
                SpeechOutput::SystemDefault { device: None },
                "system default",
            ),
            (
                SpeechOutput::Chosen {
                    device: "Headset".to_owned(),
                },
                "Headset",
            ),
            (
                SpeechOutput::ChosenMissing {
                    fallback: Some("Speakers".to_owned()),
                },
                "system default (Speakers) - chosen device not connected",
            ),
            (
                SpeechOutput::ChosenMissing { fallback: None },
                "system default - chosen device not connected",
            ),
            (SpeechOutput::Unknown, "unknown"),
        ] {
            let host = HostFacts {
                audio_outputs: Some(AudioOutputs {
                    device_count: 2,
                    speech,
                }),
                ..full_host()
            };
            let report = info(full_window(), host).to_report_text();

            assert_eq!(
                report_line(&report, "Audio outputs"),
                format!("Audio outputs: 2 devices; forge uses: {expected}"),
            );
        }
    }

    #[test]
    fn speech_output_resolves_the_preference_against_connected_devices() {
        let speakers = || Some("Speakers".to_owned());
        let by_id = |id: &str| OutputDevice::ById { id: id.to_owned() };
        let by_name = |name: &str| OutputDevice::ByName {
            name: name.to_owned(),
        };
        for (preference, devices, expected) in [
            (None, speakers_and_hdmi(), SpeechOutput::Unknown),
            (
                Some(OutputDevice::Default),
                speakers_and_hdmi(),
                SpeechOutput::SystemDefault { device: speakers() },
            ),
            (
                Some(OutputDevice::Default),
                Vec::new(),
                SpeechOutput::SystemDefault { device: None },
            ),
            (
                Some(by_id("hw:1")),
                speakers_and_hdmi(),
                SpeechOutput::Chosen {
                    device: "HDMI".to_owned(),
                },
            ),
            (
                Some(by_id("hw:9")),
                speakers_and_hdmi(),
                SpeechOutput::ChosenMissing {
                    fallback: speakers(),
                },
            ),
            (
                Some(by_id("HDMI")),
                speakers_and_hdmi(),
                SpeechOutput::ChosenMissing {
                    fallback: speakers(),
                },
            ),
            (
                Some(by_name("HDMI")),
                speakers_and_hdmi(),
                SpeechOutput::Chosen {
                    device: "HDMI".to_owned(),
                },
            ),
            (
                Some(by_name("USB Headset")),
                speakers_and_hdmi(),
                SpeechOutput::ChosenMissing {
                    fallback: speakers(),
                },
            ),
            (
                Some(by_id("hw:1")),
                Vec::new(),
                SpeechOutput::ChosenMissing { fallback: None },
            ),
            (None, Vec::new(), SpeechOutput::Unknown),
        ] {
            assert_eq!(
                SpeechOutput::resolve(preference.as_ref(), &devices),
                expected,
                "{preference:?} with {} devices",
                devices.len(),
            );
        }
    }

    #[test]
    fn build_value_reports_dev_or_release_with_the_install_label() {
        for (release_build, install, expected) in [
            (false, Some(appimage()), "dev"),
            (false, None, "dev"),
            (true, Some(appimage()), "release, AppImage"),
            (
                true,
                Some(InstallKind::ManualOnly(ManualReason::LinuxPackageManaged)),
                "release, system package",
            ),
            (true, None, "release"),
        ] {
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
    }

    #[test]
    fn gpu_value_joins_present_driver_parts_and_flags_software_rendering() {
        for (driver, driver_info, software_emulated, expected) in [
            ("radv", "Mesa 25.2", false, "Radeon RX (radv Mesa 25.2)"),
            (" radv ", "  ", false, "Radeon RX (radv)"),
            ("", "Mesa 25.2", false, "Radeon RX (Mesa 25.2)"),
            ("", " ", false, "Radeon RX"),
            ("llvmpipe", "", true, "Radeon RX (llvmpipe) [software]"),
            ("", "", true, "Radeon RX [software]"),
        ] {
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
    }

    #[test]
    fn partial_os_cpu_and_display_facts_omit_only_the_missing_part() {
        let arch = std::env::consts::ARCH;
        let host = HostFacts {
            os_version: None,
            logical_cores: None,
            ..full_host()
        };
        let window = WindowFacts {
            scale_factor: None,
            ..full_window()
        };
        let info = info(window, host);

        assert_eq!(
            info.value(InfoField::Os),
            Some(format!("Arch Linux ({arch})"))
        );
        assert_eq!(info.value(InfoField::Cpu).as_deref(), Some("Ryzen 9"));
        assert_eq!(
            info.value(InfoField::Displays).as_deref(),
            Some("2: 2560x1440, 1920x1080"),
        );
    }

    #[test]
    fn report_redacts_identities_from_every_value() {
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
