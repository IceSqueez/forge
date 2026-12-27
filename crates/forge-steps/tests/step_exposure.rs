use forge_registry::StepExposure;
use rstest::rstest;

use crate::core_steps_rig::CoreStepsRig;

// Why: a sensitive step needs the run's permission rung before it reaches the desktop, the
// clipboard or the assets folder; a contained step would let any chat viewer drive it.
#[rstest]
#[case::url_open("core.url.open")]
#[case::clipboard_copy("core.clipboard.copy")]
#[case::clipboard_read("core.clipboard.read")]
#[case::file_write("core.file.write")]
#[case::file_delete("core.file.delete")]
#[case::file_list("core.file.list")]
#[tokio::test]
async fn sensitive_when_step_reaches_outside_forge(#[case] kind_id: &str) {
    let rig = CoreStepsRig::start(Vec::new()).await;

    assert_eq!(rig.step(kind_id).exposure(), StepExposure::Sensitive);
}

#[rstest]
#[case::string_concat("core.string.concat")]
#[case::string_format("core.string.format")]
#[case::string_length("core.string.length")]
#[case::string_lowercase("core.string.lowercase")]
#[case::string_regex_match("core.string.regex_match")]
#[case::string_replace("core.string.replace")]
#[case::string_split("core.string.split")]
#[case::string_substring("core.string.substring")]
#[case::string_titlecase("core.string.titlecase")]
#[case::string_trim("core.string.trim")]
#[case::string_uppercase("core.string.uppercase")]
#[case::time_add("core.time.add")]
#[case::time_diff("core.time.diff")]
#[case::time_format("core.time.format")]
#[case::time_now("core.time.now")]
#[case::time_parse("core.time.parse")]
#[case::math_evaluate("core.math.evaluate")]
#[case::args_set("core.args.set")]
#[case::notify_show("core.notify.show")]
#[tokio::test]
async fn contained_when_step_stays_inside_forge(#[case] kind_id: &str) {
    let rig = CoreStepsRig::start(Vec::new()).await;

    assert_eq!(rig.step(kind_id).exposure(), StepExposure::Contained);
}
