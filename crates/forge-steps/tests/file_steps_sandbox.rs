#![expect(clippy::panic, clippy::unwrap_used, reason = "test fixtures")]
use forge_events::test_support::NullPublisher;
use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};

use forge_registry::{RunContext, SubActionRunner};
use forge_steps::{
    CoreFileDeleteRunner, CoreFileListRunner, CoreFileReadRunner, CoreFileWriteRunner,
};
use forge_types::{
    ArgStack, EventId, MessageArg, SubActionConfig, SubActionOutcome, UserText,
    VARIANT_MAX_COLLECTION_LEN, Variant,
};
use tempfile::TempDir;

fn code(text: &UserText) -> String {
    text.code_or_text()
}

fn wire(text: &UserText) -> String {
    serde_json::to_string(text).unwrap()
}

const TRAVERSAL: &str = "core.file_path_parent";
const ABSOLUTE: &str = "core.file_path_absolute";
#[cfg(unix)]
const ESCAPE: &str = "core.file_path_escapes";
const READ_CAP_BYTES: usize = 1024 * 1024;
const SENTINEL: &str = "qa-sentinel";

struct Sandbox {
    run_root: TempDir,
    next: Cell<u64>,
}

impl Sandbox {
    fn new() -> io::Result<Self> {
        let run_root = TempDir::new_in(std::fs::canonicalize(std::env::temp_dir())?)?;
        std::fs::create_dir_all(run_root.path().join("data").join("assets"))?;
        Ok(Self {
            run_root,
            next: Cell::new(0),
        })
    }

    fn assets_root(&self) -> PathBuf {
        self.run_root.path().join("data").join("assets")
    }

    fn unique(&self, label: &str) -> String {
        let index = self.next.get();
        self.next.set(index + 1);
        format!("{label}-{index}")
    }

    fn case_dir(&self, label: &str) -> io::Result<(PathBuf, String)> {
        let rel = self.unique(label);
        let abs = self.assets_root().join(&rel);
        std::fs::create_dir_all(&abs)?;
        Ok((abs, rel))
    }

    #[cfg(unix)]
    fn outside_dir(&self) -> io::Result<PathBuf> {
        let dir = self.run_root.path().join(self.unique("outside"));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Read,
    Write,
    List,
    Delete,
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn whole_file() -> (&'static str, Variant) {
    ("read_as", text("Whole file"))
}

async fn run_with(
    sandbox: &Sandbox,
    step: Step,
    path: &str,
    stack: &ArgStack,
    extra: &[(&str, Variant)],
) -> (SubActionOutcome, Option<ArgStack>) {
    let mut cfg = SubActionConfig::new();
    cfg.insert("path".to_owned(), text(path));
    match step {
        Step::Read => {
            cfg.insert("target_var".to_owned(), text("out"));
        }
        Step::Write => {
            cfg.insert("content".to_owned(), text("payload"));
        }
        Step::List | Step::Delete => {}
    }
    for (key, value) in extra {
        cfg.insert((*key).to_owned(), value.clone());
    }
    let ctx = RunContext::leaf(stack, 0, EventId::new(), &NullPublisher);
    let (telemetry, produced) = match step {
        Step::Read => {
            CoreFileReadRunner::new(sandbox.assets_root())
                .execute(&cfg, &ctx)
                .await
        }
        Step::Write => {
            CoreFileWriteRunner::new(sandbox.assets_root())
                .execute(&cfg, &ctx)
                .await
        }
        Step::List => {
            CoreFileListRunner::new(sandbox.assets_root())
                .execute(&cfg, &ctx)
                .await
        }
        Step::Delete => {
            CoreFileDeleteRunner::new(sandbox.assets_root())
                .execute(&cfg, &ctx)
                .await
        }
    };
    (telemetry.outcome, produced)
}

async fn run(sandbox: &Sandbox, step: Step, path: &str) -> (SubActionOutcome, Option<ArgStack>) {
    run_with(sandbox, step, path, &ArgStack::new(), &[]).await
}

async fn failure_with(
    sandbox: &Sandbox,
    step: Step,
    path: &str,
    stack: &ArgStack,
    extra: &[(&str, Variant)],
) -> UserText {
    let (outcome, produced) = run_with(sandbox, step, path, stack, extra).await;
    let SubActionOutcome::Failed(msg) = outcome else {
        panic!("{step:?} {path:?}: expected a failure, got {outcome:?}");
    };
    assert!(
        produced.is_none(),
        "{step:?} {path:?}: a failed step must not bind variables"
    );
    msg
}

async fn failure(sandbox: &Sandbox, step: Step, path: &str) -> UserText {
    failure_with(sandbox, step, path, &ArgStack::new(), &[]).await
}

fn names_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    names
}

async fn read_fixture(
    sandbox: &Sandbox,
    read_as: Option<&str>,
    target_var: &str,
    out_key: &str,
    contents: &str,
) -> (SubActionOutcome, Option<Variant>) {
    let (abs, rel) = sandbox.case_dir("read").unwrap();
    std::fs::write(abs.join("fixture.dat"), contents).unwrap();
    let mut extra = vec![("target_var", text(target_var))];
    if let Some(mode) = read_as {
        extra.push(("read_as", text(mode)));
    }
    let (outcome, produced) = run_with(
        sandbox,
        Step::Read,
        &format!("{rel}/fixture.dat"),
        &ArgStack::new(),
        &extra,
    )
    .await;
    (outcome, produced.and_then(|s| s.get(out_key).cloned()))
}

fn strings(items: &[&str]) -> Variant {
    Variant::Array(items.iter().map(|s| text(s)).collect())
}

mod path_check {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[tokio::test]
    async fn refuses_parent_traversal(
        #[values(Step::Read, Step::Write, Step::List, Step::Delete)] step: Step,
    ) {
        let sandbox = Sandbox::new().unwrap();

        let msg = failure(&sandbox, step, "../escape.txt").await;

        assert_eq!(code(&msg), TRAVERSAL);
        assert!(
            !sandbox
                .assets_root()
                .parent()
                .unwrap()
                .join("escape.txt")
                .exists()
        );
    }

    #[rstest]
    #[tokio::test]
    async fn refuses_absolute_path(
        #[values(Step::Read, Step::Write, Step::List, Step::Delete)] step: Step,
    ) {
        let sandbox = Sandbox::new().unwrap();

        let msg = failure(&sandbox, step, "/etc/passwd").await;

        assert_eq!(code(&msg), ABSOLUTE);
    }

    #[rstest]
    #[tokio::test]
    async fn refuses_blank_path_as_required_field(
        #[values(Step::Read, Step::Write, Step::List, Step::Delete)] step: Step,
    ) {
        let sandbox = Sandbox::new().unwrap();

        let msg = failure(&sandbox, step, " ").await;

        assert!(
            forge_test_support::is_field_problem(&msg, "path", "config.required"),
            "{msg:?}"
        );
    }

    #[rstest]
    #[case::parent_value("..", TRAVERSAL)]
    #[case::parent_after_folder_value("sub/../..", TRAVERSAL)]
    #[case::rooted_value("/etc", ABSOLUTE)]
    #[case::drive_value("C:", ABSOLUTE)]
    #[case::empty_value("", ABSOLUTE)]
    #[tokio::test]
    async fn checks_interpolated_segment(
        #[case] value: &str,
        #[case] expected: &str,
        #[values(Step::Read, Step::Write, Step::List, Step::Delete)] step: Step,
    ) {
        let sandbox = Sandbox::new().unwrap();
        let stack = ArgStack::new().set("dir".to_owned(), text(value));

        let msg = failure_with(&sandbox, step, "%dir%/x.txt", &stack, &[]).await;

        assert_eq!(code(&msg), expected);
    }
}

mod files_folder {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn written_file_round_trips_through_list_read_delete() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("shared").unwrap();
        let file = format!("{rel}/notes/today.txt");

        let (written, _) = run_with(
            &sandbox,
            Step::Write,
            &file,
            &ArgStack::new(),
            &[("create_parent_dirs", Variant::Bool(true))],
        )
        .await;
        assert_eq!(written, SubActionOutcome::Success);
        assert!(abs.join("notes").join("today.txt").is_file());

        let (_, listed) = run_with(
            &sandbox,
            Step::List,
            &rel,
            &ArgStack::new(),
            &[("recursive", Variant::Bool(true))],
        )
        .await;
        assert_eq!(
            listed.unwrap().get("file.entries").cloned(),
            Some(Variant::Array(vec![text("notes/today.txt")]))
        );

        let (_, read) = run_with(
            &sandbox,
            Step::Read,
            &file,
            &ArgStack::new(),
            &[whole_file()],
        )
        .await;
        assert_eq!(read.unwrap().get("out").cloned(), Some(text("payload")));

        let (deleted, _) = run(&sandbox, Step::Delete, &file).await;
        assert_eq!(deleted, SubActionOutcome::Success);
        assert!(!abs.join("notes").join("today.txt").exists());
    }

    #[rstest]
    #[case::read(Step::Read, vec![])]
    #[case::append(Step::Write, vec![("mode", text("append"))])]
    #[case::overwrite(Step::Write, vec![("mode", text("overwrite"))])]
    #[case::delete(Step::Delete, vec![])]
    #[tokio::test]
    async fn existing_file_is_reachable(#[case] step: Step, #[case] extra: Vec<(&str, Variant)>) {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("existing").unwrap();
        std::fs::write(abs.join("kept.txt"), "before").unwrap();

        let (outcome, _) = run_with(
            &sandbox,
            step,
            &format!("{rel}/kept.txt"),
            &ArgStack::new(),
            &extra,
        )
        .await;

        assert_eq!(outcome, SubActionOutcome::Success);
    }
}

mod write {
    use super::*;

    #[tokio::test]
    async fn overwrite_replaces_content_leaving_only_target() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("overwrite").unwrap();
        let file = format!("{rel}/note.txt");

        for content in ["a longer first version", "second"] {
            let (written, _) = run_with(
                &sandbox,
                Step::Write,
                &file,
                &ArgStack::new(),
                &[("content", text(content))],
            )
            .await;
            assert_eq!(written, SubActionOutcome::Success, "{content}");
        }

        assert_eq!(
            std::fs::read_to_string(abs.join("note.txt")).unwrap(),
            "second"
        );
        assert_eq!(names_in(&abs), ["note.txt"]);
    }

    #[tokio::test]
    async fn failed_overwrite_leaves_no_staged_file_with_target_untouched() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("blocked-overwrite").unwrap();
        let occupied = abs.join("occupied");
        std::fs::create_dir(&occupied).unwrap();
        std::fs::write(occupied.join("kept.txt"), SENTINEL).unwrap();

        let reason = failure(&sandbox, Step::Write, &format!("{rel}/occupied")).await;

        assert_eq!(code(&reason), "core.file_io_failed");
        assert_eq!(names_in(&abs), ["occupied"]);
        assert_eq!(
            std::fs::read_to_string(occupied.join("kept.txt")).unwrap(),
            SENTINEL
        );
    }
}

mod list {
    use super::*;

    #[tokio::test]
    async fn returns_entries_sorted_whatever_order_folder_yields() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("sorted").unwrap();
        std::fs::create_dir(abs.join("m")).unwrap();
        for file in ["z.txt", "a.txt", "m/b.txt", "m/a.txt"] {
            std::fs::write(abs.join(file), SENTINEL).unwrap();
        }

        let (_, listed) = run_with(
            &sandbox,
            Step::List,
            &rel,
            &ArgStack::new(),
            &[("recursive", Variant::Bool(true))],
        )
        .await;

        assert_eq!(
            listed.unwrap().get("file.entries").cloned(),
            Some(Variant::Array(vec![
                text("a.txt"),
                text("m/a.txt"),
                text("m/b.txt"),
                text("z.txt"),
            ]))
        );
    }

    fn folder_with_entries(sandbox: &Sandbox, count: usize) -> String {
        let (abs, rel) = sandbox.case_dir("capped").unwrap();
        for index in 0..count {
            std::fs::File::create(abs.join(index.to_string())).unwrap();
        }
        rel
    }

    #[tokio::test]
    async fn accepts_folder_at_entry_cap() {
        let sandbox = Sandbox::new().unwrap();
        let rel = folder_with_entries(&sandbox, VARIANT_MAX_COLLECTION_LEN);

        let (at_cap, listed) = run(&sandbox, Step::List, &rel).await;

        assert_eq!(at_cap, SubActionOutcome::Success);
        assert_eq!(
            listed
                .unwrap()
                .get("file.entries")
                .and_then(Variant::as_array)
                .map(<[Variant]>::len),
            Some(VARIANT_MAX_COLLECTION_LEN)
        );
    }

    #[tokio::test]
    async fn refuses_folder_one_entry_past_cap() {
        let sandbox = Sandbox::new().unwrap();
        let rel = folder_with_entries(&sandbox, VARIANT_MAX_COLLECTION_LEN + 1);

        let reason = failure(&sandbox, Step::List, &rel).await;

        assert_eq!(code(&reason), "core.directory_too_large");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn listing_through_file_fails_as_io_failure() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("through-a-file").unwrap();
        std::fs::write(abs.join("plain.txt"), SENTINEL).unwrap();

        let reason = failure(&sandbox, Step::List, &format!("{rel}/plain.txt/inner")).await;

        assert_eq!(code(&reason), "core.file_io_failed");
    }
}

#[cfg(unix)]
mod symlink {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::read(Step::Read, vec![])]
    #[case::list(Step::List, vec![])]
    #[case::delete(Step::Delete, vec![])]
    #[case::overwrite(Step::Write, vec![("mode", text("overwrite"))])]
    #[case::append(Step::Write, vec![("mode", text("append"))])]
    #[tokio::test]
    async fn link_to_outside_file_is_refused_as_escape(
        #[case] step: Step,
        #[case] extra: Vec<(&str, Variant)>,
    ) {
        let sandbox = Sandbox::new().unwrap();
        let outside = sandbox.outside_dir().unwrap();
        let secret = outside.join("secret.txt");
        std::fs::write(&secret, "outside-secret").unwrap();
        let (abs, rel) = sandbox.case_dir("link-file").unwrap();
        std::os::unix::fs::symlink(&secret, abs.join("to_file")).unwrap();

        let msg = failure_with(
            &sandbox,
            step,
            &format!("{rel}/to_file"),
            &ArgStack::new(),
            &extra,
        )
        .await;

        assert_eq!(code(&msg), ESCAPE);
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside-secret");
    }
}

mod read {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn accepts_file_at_size_cap() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("size").unwrap();
        std::fs::write(abs.join("at_cap.txt"), "a".repeat(READ_CAP_BYTES)).unwrap();

        let (at_cap, produced) = run_with(
            &sandbox,
            Step::Read,
            &format!("{rel}/at_cap.txt"),
            &ArgStack::new(),
            &[whole_file()],
        )
        .await;

        assert_eq!(at_cap, SubActionOutcome::Success);
        assert!(matches!(
            produced.unwrap().get("out"),
            Some(Variant::String(s)) if s.len() == READ_CAP_BYTES
        ));
    }

    #[tokio::test]
    async fn refuses_file_one_byte_past_cap_naming_limit() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("size").unwrap();
        std::fs::write(abs.join("over_cap.txt"), "a".repeat(READ_CAP_BYTES + 1)).unwrap();

        let msg = failure(&sandbox, Step::Read, &format!("{rel}/over_cap.txt")).await;

        assert_eq!(code(&msg), "core.file_too_large");
        let UserText::Message(refusal) = &msg else {
            panic!("expected a coded refusal, got {msg:?}");
        };
        assert_eq!(
            refusal.arg("limit"),
            Some(&MessageArg::Int(READ_CAP_BYTES as i64))
        );
    }

    #[rstest]
    #[case::nested_folder(false)]
    #[case::files_folder_itself(true)]
    #[tokio::test]
    async fn directory_fails_as_not_file(#[case] root_itself: bool) {
        let sandbox = Sandbox::new().unwrap();
        let (_, rel) = sandbox.case_dir("dir-target").unwrap();
        let path = if root_itself { ".".to_owned() } else { rel };

        let msg = failure(&sandbox, Step::Read, &path).await;

        assert_eq!(code(&msg), "core.path_not_file");
    }

    #[tokio::test]
    async fn missing_file_fails_as_not_found() {
        let sandbox = Sandbox::new().unwrap();

        let msg = failure(&sandbox, Step::Read, "never-written.txt").await;

        assert_eq!(code(&msg), "core.file_not_found");
    }

    #[tokio::test]
    async fn non_utf8_content_fails_as_io_failure_with_detail() {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir("binary").unwrap();
        std::fs::write(abs.join("blob.bin"), [0xFF, 0xFE, 0x00, 0xC3]).unwrap();

        let msg = failure(&sandbox, Step::Read, &format!("{rel}/blob.bin")).await;

        assert_eq!(code(&msg), "core.file_io_failed");
        let UserText::Message(refusal) = &msg else {
            panic!("expected a coded refusal, got {msg:?}");
        };
        assert!(refusal.detail().is_some());
    }

    #[rstest]
    #[case::lines_mode_strips_carriage_returns(
        Some("Lines array"),
        "alpha\r\nbeta\ngamma",
        &["alpha", "beta", "gamma"]
    )]
    #[case::absent_mode_defaults_to_lines(None, "x\ny", &["x", "y"])]
    #[tokio::test]
    async fn lines_mode_binds_lines(
        #[case] read_as: Option<&str>,
        #[case] contents: &str,
        #[case] expected: &[&str],
    ) {
        let sandbox = Sandbox::new().unwrap();

        let (outcome, value) = read_fixture(&sandbox, read_as, "out", "out", contents).await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert_eq!(value, Some(strings(expected)));
    }

    #[tokio::test]
    async fn unrecognised_read_as_fails_without_value() {
        let sandbox = Sandbox::new().unwrap();

        let (outcome, value) =
            read_fixture(&sandbox, Some("something-else"), "out", "out", "x\ny").await;

        assert!(
            matches!(&outcome, SubActionOutcome::Failed(m) if forge_test_support::rejected_field(m) == Some("read_as")),
            "{outcome:?}"
        );
        assert_eq!(value, None);
    }

    #[rstest]
    #[case::entire_content("out", "out", "line1\nline2\n")]
    #[case::sanitized_target_var("  %result%  ", "result", "hi")]
    #[tokio::test]
    async fn whole_file_binds_one_string(
        #[case] target_var: &str,
        #[case] out_key: &str,
        #[case] contents: &str,
    ) {
        let sandbox = Sandbox::new().unwrap();

        let (outcome, value) =
            read_fixture(&sandbox, Some("Whole file"), target_var, out_key, contents).await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert_eq!(value, Some(text(contents)));
    }

    #[tokio::test]
    async fn json_object_root_parses_into_object() {
        let sandbox = Sandbox::new().unwrap();

        let (outcome, value) = read_fixture(
            &sandbox,
            Some("JSON"),
            "out",
            "out",
            r#"{"name":"forge","count":3}"#,
        )
        .await;

        assert_eq!(outcome, SubActionOutcome::Success);
        let Some(Variant::Object(map)) = value else {
            panic!("expected Variant::Object, got {value:?}");
        };
        assert_eq!(map.get("name"), Some(&text("forge")));
        assert_eq!(map.get("count"), Some(&Variant::Int(3)));
    }

    #[rstest]
    #[case::malformed("{not valid json", "key must be a string")]
    #[case::null_root("null", "null is not a supported")]
    #[tokio::test]
    async fn unusable_json_fails_as_not_json_without_value(
        #[case] contents: &str,
        #[case] detail_fragment: &str,
    ) {
        let sandbox = Sandbox::new().unwrap();

        let (outcome, value) = read_fixture(&sandbox, Some("JSON"), "out", "out", contents).await;

        let SubActionOutcome::Failed(UserText::Message(refusal)) = &outcome else {
            panic!("expected a coded failure, got {outcome:?}");
        };
        assert_eq!(refusal.code().to_string(), "core.file_not_json");
        assert!(
            refusal
                .detail()
                .is_some_and(|d| d.as_str().contains(detail_fragment)),
            "{refusal:?}",
        );
        assert!(value.is_none());
    }
}

mod failure_message {
    use super::*;
    use rstest::rstest;

    async fn leaks(step: Step, path_after_folder: &str, extra: &[(&str, Variant)]) -> String {
        let sandbox = Sandbox::new().unwrap();
        let (abs, rel) = sandbox.case_dir(SENTINEL).unwrap();
        std::fs::create_dir_all(abs.join("sub-dir")).unwrap();
        std::fs::write(abs.join("big.txt"), "a".repeat(READ_CAP_BYTES + 1)).unwrap();
        std::fs::write(abs.join("blob.bin"), [0xFF, 0xFE]).unwrap();
        std::fs::write(abs.join("exists.txt"), "x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(sandbox.outside_dir().unwrap(), abs.join("escape")).unwrap();
        let path = path_after_folder.replace("{rel}", &rel);
        let root = sandbox.assets_root().to_string_lossy().into_owned();

        let wire = wire(&failure_with(&sandbox, step, &path, &ArgStack::new(), extra).await);

        [SENTINEL, root.as_str()]
            .into_iter()
            .filter(|secret| wire.contains(secret))
            .map(|secret| format!("{secret} in {wire}"))
            .collect()
    }

    #[rstest]
    #[case::missing_read(Step::Read, "{rel}/missing.txt", vec![])]
    #[case::absolute_read(Step::Read, "/{rel}/abs.txt", vec![])]
    #[case::parent_read(Step::Read, "../{rel}", vec![])]
    #[case::folder_read(Step::Read, "{rel}/sub-dir", vec![])]
    #[case::oversized_read(Step::Read, "{rel}/big.txt", vec![])]
    #[case::binary_read(Step::Read, "{rel}/blob.bin", vec![])]
    #[case::write_into_missing_folder(Step::Write, "{rel}/no-dir/x.txt", vec![])]
    #[case::create_new_over_existing(
        Step::Write,
        "{rel}/exists.txt",
        vec![("mode", text("create_new"))]
    )]
    #[case::missing_folder_list(Step::List, "{rel}/no-dir", vec![])]
    #[case::missing_delete(Step::Delete, "{rel}/missing.txt", vec![])]
    #[case::folder_delete(Step::Delete, "{rel}/sub-dir", vec![])]
    #[tokio::test]
    async fn names_neither_path_nor_files_folder(
        #[case] step: Step,
        #[case] path: &str,
        #[case] extra: Vec<(&str, Variant)>,
    ) {
        assert_eq!(leaks(step, path, &extra).await, "");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn names_neither_path_nor_files_folder_for_escaping_link() {
        assert_eq!(leaks(Step::Read, "{rel}/escape/x.txt", &[]).await, "");
    }
}
