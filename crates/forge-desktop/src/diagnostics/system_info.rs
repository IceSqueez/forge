use std::fs;
use std::path::Path;

use forge_audio::{DeviceInfo, OutputDevice, pick_default_output_device};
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
pub(crate) struct GpuFacts {
    pub(crate) device: String,
    pub(crate) driver: String,
    pub(crate) driver_info: String,
    pub(crate) software_emulated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplaySize {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct WindowFacts {
    pub(crate) gpu: Option<GpuFacts>,
    pub(crate) displays: Vec<DisplaySize>,
    pub(crate) scale_factor: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SpeechOutput {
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
    pub(crate) device_count: usize,
    pub(crate) speech: SpeechOutput,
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

    pub(crate) fn display_sizes(&self) -> String {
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
