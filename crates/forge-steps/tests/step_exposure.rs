use forge_registry::StepExposure;

use crate::core_steps_rig::CoreStepsRig;

const SENSITIVE_KINDS: [&str; 6] = [
    "core.url.open",
    "core.clipboard.copy",
    "core.clipboard.read",
    "core.file.write",
    "core.file.delete",
    "core.file.list",
];

const CONTAINED_KINDS: [&str; 19] = [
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
];

async fn exposures(kind_ids: &[&'static str]) -> Vec<(&'static str, StepExposure)> {
    let rig = CoreStepsRig::start(Vec::new()).await;
    kind_ids
        .iter()
        .map(|kind_id| (*kind_id, rig.step(kind_id).exposure()))
        .collect()
}

// Why: a sensitive step needs the run's permission rung before it reaches the desktop, the
// clipboard or the assets folder; a contained step would let any chat viewer drive it.
#[tokio::test]
async fn sensitive_when_step_reaches_outside_forge() {
    let expected: Vec<_> = SENSITIVE_KINDS
        .into_iter()
        .map(|kind_id| (kind_id, StepExposure::Sensitive))
        .collect();

    assert_eq!(exposures(&SENSITIVE_KINDS).await, expected);
}

#[tokio::test]
async fn contained_when_step_stays_inside_forge() {
    let expected: Vec<_> = CONTAINED_KINDS
        .into_iter()
        .map(|kind_id| (kind_id, StepExposure::Contained))
        .collect();

    assert_eq!(exposures(&CONTAINED_KINDS).await, expected);
}
