use forge_events::test_support::NullPublisher;
use forge_registry::{RunContext, SubActionRunner};
use forge_steps::{
    CoreFileDeleteRunner, CoreFileListRunner, CoreFileReadRunner, CoreFileWriteRunner,
};
use forge_types::{ArgStack, EventId, SubActionConfig, SubActionOutcome, Variant};
use rstest::rstest;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug)]
enum Step {
    Read,
    Write,
    List,
    Delete,
}

fn runner(step: Step, root: PathBuf) -> Box<dyn SubActionRunner> {
    match step {
        Step::Read => Box::new(CoreFileReadRunner::new(root)),
        Step::Write => Box::new(CoreFileWriteRunner::new(root)),
        Step::List => Box::new(CoreFileListRunner::new(root)),
        Step::Delete => Box::new(CoreFileDeleteRunner::new(root)),
    }
}

#[rstest]
#[tokio::test]
async fn step_fails_as_io_failure_when_files_folder_cannot_be_created(
    #[values(Step::Read, Step::Write, Step::List, Step::Delete)] step: Step,
) {
    let base = tempfile::tempdir().unwrap();
    let not_a_directory = base.path().join("plain-file");
    std::fs::write(&not_a_directory, "occupied").unwrap();
    let mut config = SubActionConfig::new();
    config.insert("path".to_owned(), Variant::String("note.txt".to_owned()));
    config.insert("content".to_owned(), Variant::String("hello".to_owned()));
    config.insert("target_var".to_owned(), Variant::String("out".to_owned()));
    let stack = ArgStack::new();
    let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);

    let outcome = runner(step, not_a_directory.join("assets"))
        .execute(&config, &ctx)
        .await
        .0
        .outcome;

    assert!(
        matches!(&outcome, SubActionOutcome::Failed(reason) if reason.code_or_text() == "core.file_io_failed"),
        "{outcome:?}"
    );
}
