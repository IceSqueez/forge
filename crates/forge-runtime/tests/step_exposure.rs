#![expect(clippy::unwrap_used, reason = "test fixtures")]
use crate::common;

use forge_registry::{StepExposure, SubActionRegistry};

fn exposure_of(registry: &SubActionRegistry, kind_id: &str) -> StepExposure {
    registry.get(kind_id).unwrap().exposure()
}

#[tokio::test]
async fn steps_that_open_urls_touch_the_clipboard_or_files_are_sensitive() {
    let registry = common::core_steps().await;

    let contained: Vec<_> = [
        "core.url.open",
        "core.clipboard.copy",
        "core.clipboard.read",
        "core.file.write",
        "core.file.delete",
        "core.file.list",
    ]
    .into_iter()
    .filter(|kind_id| exposure_of(&registry, kind_id) != StepExposure::Sensitive)
    .collect();
    assert!(contained.is_empty(), "{contained:?}");
}

#[tokio::test]
async fn text_time_math_arg_and_notify_steps_are_contained() {
    let registry = common::core_steps().await;

    let sensitive: Vec<_> = [
        "core.string.concat",
        "core.string.format",
        "core.string.length",
        "core.string.lowercase",
        "core.string.regex_match",
        "core.string.replace",
        "core.string.split",
        "core.string.substring",
        "core.string.titlecase",
        "core.string.trim",
        "core.string.uppercase",
        "core.time.add",
        "core.time.diff",
        "core.time.format",
        "core.time.now",
        "core.time.parse",
        "core.math.evaluate",
        "core.args.set",
        "core.notify.show",
    ]
    .into_iter()
    .filter(|kind_id| exposure_of(&registry, kind_id) != StepExposure::Contained)
    .collect();
    assert!(sensitive.is_empty(), "{sensitive:?}");
}
