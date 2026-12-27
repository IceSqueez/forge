use std::collections::HashSet;

use serde::{Deserialize, Serialize};

pub(crate) const CANONICAL_OUTPUT_CHAIN: &[&str] = &["default", "pipewire", "pulse"];
pub(crate) const CANONICAL_INPUT_CHAIN: &[&str] = &["default", "pipewire", "pulse"];

const NULL_DEVICE_ID: &str = "null";

const NOISE_ID_PREFIXES: &[&str] = &[
    "sysdefault",
    "dmix",
    "dsnoop",
    "dcmix",
    "surround",
    "front",
    "rear",
    "center_lfe",
    "side",
    "iec958",
    "spdif",
    "hdmi",
    "usbstream",
    "samplerate",
    "speexrate",
    "upmix",
    "vdownmix",
    "lavrate",
    "plug:",
    "plughw:",
    "hw:",
];

fn is_noise_device_id(id_str: &str) -> bool {
    id_str == NULL_DEVICE_ID
        || NOISE_ID_PREFIXES
            .iter()
            .any(|prefix| id_str.starts_with(prefix))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub name: String,
    pub is_default: bool,
}

pub fn pick_default_output_device(devices: &[DeviceInfo]) -> Option<DeviceId> {
    pick_default_device(CANONICAL_OUTPUT_CHAIN, devices)
}

pub fn pick_default_input_device(devices: &[DeviceInfo]) -> Option<DeviceId> {
    pick_default_device(CANONICAL_INPUT_CHAIN, devices)
}

pub(crate) fn selectable_devices(all: Vec<DeviceInfo>) -> Vec<DeviceInfo> {
    let default_entry = all.iter().find(|d| d.is_default).cloned();

    let mut out = Vec::new();
    let mut seen_names: HashSet<String> = HashSet::new();
    for device in all {
        if is_noise_device_id(device.id.as_str()) {
            continue;
        }
        if !seen_names.insert(device.name.clone()) {
            continue;
        }
        out.push(device);
    }

    if !out.iter().any(|d| d.is_default)
        && let Some(default_entry) = default_entry
        && !is_noise_device_id(default_entry.id.as_str())
    {
        out.push(default_entry);
    }

    out
}

fn pick_default_device(chain: &[&str], devices: &[DeviceInfo]) -> Option<DeviceId> {
    chain
        .iter()
        .find_map(|preferred| devices.iter().find(|d| d.id.as_str() == *preferred))
        .or_else(|| {
            devices
                .iter()
                .find(|d| d.is_default && d.id.as_str() != NULL_DEVICE_ID)
        })
        .or_else(|| devices.iter().find(|d| d.id.as_str() != NULL_DEVICE_ID))
        .or_else(|| devices.first())
        .map(|d| d.id.clone())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn dev(id: &str, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId::new(id),
            name: id.to_owned(),
            is_default,
        }
    }

    fn named(id: &str, name: &str, is_default: bool) -> DeviceInfo {
        DeviceInfo {
            id: DeviceId::new(id),
            name: name.to_owned(),
            is_default,
        }
    }

    fn ids(devices: &[DeviceInfo]) -> Vec<&str> {
        devices.iter().map(|d| d.id.as_str()).collect()
    }

    mod default_output {
        use super::*;

        #[rstest]
        #[case::canonical_beats_flagged(
            vec![dev("sysdefault", true), dev("pipewire", false)],
            "pipewire",
        )]
        #[case::flagged_when_no_canonical(
            vec![dev("BuiltInOutput", false), dev("USB DAC", true)],
            "USB DAC",
        )]
        #[case::default_beats_pipewire_and_pulse(
            vec![dev("default", false), dev("pipewire", false), dev("pulse", true)],
            "default",
        )]
        #[case::pipewire_beats_pulse(
            vec![dev("pipewire", false), dev("pulse", true)],
            "pipewire",
        )]
        #[case::chain_order_ignores_host_order(
            vec![dev("pulse", false), dev("pipewire", false), dev("default", false)],
            "default",
        )]
        fn picks_by_canonical_chain_then_flag(
            #[case] devices: Vec<DeviceInfo>,
            #[case] expected: &str,
        ) {
            assert_eq!(
                pick_default_output_device(&devices),
                Some(DeviceId::new(expected))
            );
        }
    }

    #[test]
    fn canonical_chain_ids_survive_noise_filtering() {
        for id in CANONICAL_OUTPUT_CHAIN.iter().chain(CANONICAL_INPUT_CHAIN) {
            assert!(
                !is_noise_device_id(id),
                "chain member wrongly filtered as noise: {id}"
            );
        }
    }

    mod default_input {
        use super::*;

        #[rstest]
        #[case::canonical_beats_flagged_sysdefault(
            vec![dev("sysdefault", true), dev("pipewire", false)],
            "pipewire",
        )]
        #[case::default_beats_pipewire_and_pulse(
            vec![dev("pulse", false), dev("pipewire", false), dev("default", true)],
            "default",
        )]
        #[case::pipewire_beats_flagged_pulse(
            vec![dev("pulse", true), dev("pipewire", false)],
            "pipewire",
        )]
        #[case::flagged_when_no_canonical(
            vec![dev("Built-in Mic", false), dev("USB Mic", true)],
            "USB Mic",
        )]
        #[case::non_null_beats_flagged_null(
            vec![dev("null", true), dev("Webcam Mic", false)],
            "Webcam Mic",
        )]
        #[case::null_when_nothing_else(vec![dev("null", false)], "null")]
        fn picks_canonical_then_default_then_non_null(
            #[case] devices: Vec<DeviceInfo>,
            #[case] expected: &str,
        ) {
            assert_eq!(
                pick_default_input_device(&devices),
                Some(DeviceId::new(expected))
            );
        }

        #[test]
        fn returns_none_when_host_reports_no_devices() {
            assert_eq!(pick_default_input_device(&[]), None);
        }
    }

    mod selectable_devices {
        use super::*;

        #[rstest]
        #[case::nothing_listed(vec![], vec![])]
        #[case::alsa_plugin_families_and_null_hidden(
            vec![
                named("null", "Discard all samples", false),
                named("sysdefault:CARD=PCH", "HDA Intel", false),
                named("dmix:CARD=PCH,DEV=0", "Direct mix", false),
                named("surround51:CARD=PCH", "Surround", false),
                named("hdmi:CARD=NVidia,DEV=0", "HDMI", false),
                named("plughw:CARD=PCH,DEV=0", "Plug", false),
                named("hw:CARD=PCH,DEV=0", "Raw", false),
                named("pipewire", "PipeWire", false),
            ],
            vec!["pipewire"],
        )]
        #[case::only_noise_offers_nothing(
            vec![named("hw:0,0", "Raw", true), named("null", "Null", false)],
            vec![],
        )]
        #[case::first_of_each_name_kept(
            vec![
                named("hw:CARD=Mic", "Mic", false),
                named("pipewire", "Speakers", false),
                named("speakers-copy", "Speakers", false),
                named("headset", "Headset", false),
            ],
            vec!["pipewire", "headset"],
        )]
        #[case::noise_does_not_claim_name_from_real_device(
            vec![named("hw:CARD=Mic", "Mic", false), named("usb-mic", "Mic", false)],
            vec!["usb-mic"],
        )]
        #[case::default_hidden_as_duplicate_name_listed_again(
            vec![
                named("speakers-a", "Speakers", false),
                named("speakers-b", "Speakers", true),
            ],
            vec!["speakers-a", "speakers-b"],
        )]
        #[case::noise_default_never_listed(
            vec![named("hw:CARD=Mic", "Mic", true), named("pipewire", "Speakers", false)],
            vec!["pipewire"],
        )]
        #[case::kept_default_not_listed_twice(
            vec![named("pipewire", "Speakers", true)],
            vec!["pipewire"],
        )]
        #[case::host_order_survives(
            vec![named("zebra", "Zebra", false), named("alpha", "Alpha", false)],
            vec!["zebra", "alpha"],
        )]
        fn lists_real_devices_once(#[case] listed: Vec<DeviceInfo>, #[case] expected: Vec<&str>) {
            assert_eq!(ids(&selectable_devices(listed)), expected);
        }
    }
}
