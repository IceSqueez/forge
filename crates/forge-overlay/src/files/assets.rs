pub const MARKUP_FILE: &str = "index.html";
pub const STYLE_FILE: &str = "overlay.css";
pub const BEHAVIOR_FILE: &str = "overlay.js";

pub const CONFIG_FILE: &str = "config.json";

pub const SAMPLE_FILE: &str = "sample.json";

pub const OVERRIDABLE_FILES: &[&str] = &[MARKUP_FILE, STYLE_FILE, BEHAVIOR_FILE];

pub const RESERVED_DIRECTORY: &str = "forge-shared";

pub const RUNTIME_ASSET: &str = "runtime-v1.js";

pub const RUNTIME_SOURCE: &str = include_str!("../../assets/shared/runtime-v1.js");

pub const MOTION_ASSET: &str = "motion-v1.js";

pub const MOTION_SOURCE: &str = include_str!("../../assets/shared/motion-v1.js");

pub(crate) const BADGE_ICON_ASSETS: &[(&str, &str)] = &[
    (
        "badge-broadcaster.svg",
        include_str!("../../assets/shared/badge-broadcaster.svg"),
    ),
    (
        "badge-moderator.svg",
        include_str!("../../assets/shared/badge-moderator.svg"),
    ),
    (
        "badge-vip.svg",
        include_str!("../../assets/shared/badge-vip.svg"),
    ),
    (
        "badge-subscriber.svg",
        include_str!("../../assets/shared/badge-subscriber.svg"),
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageAssets {
    pub markup: &'static str,
    pub style: &'static str,
    pub behavior: &'static str,
}

impl PageAssets {
    pub(crate) fn files(&self) -> [(&'static str, &'static str); 3] {
        [
            (MARKUP_FILE, self.markup),
            (STYLE_FILE, self.style),
            (BEHAVIOR_FILE, self.behavior),
        ]
    }
}
