#![expect(clippy::panic, clippy::unwrap_used, reason = "test fixtures")]
mod common;
use forge_events::test_support::NullPublisher;
use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};

use forge_registry::{RunContext, SubActionRunner};
use forge_runtime::{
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
    assets_root: PathBuf,
    next: Cell<u64>,
}

impl Sandbox {
    fn new() -> io::Result<Self> {
        let run_root = TempDir::new()?;
        let assets_root = run_root.path().join("data").join("assets");
        std::fs::create_dir_all(&assets_root)?;
        let assets_root = std::fs::canonicalize(assets_root)?;
        Ok(Self {
            run_root,
            assets_root,
            next: Cell::new(0),
        })
    }

    fn assets_root(&self) -> &Path {
        &self.assets_root
    }

    fn unique(&self, label: &str) -> String {
        let index = self.next.get();
        self.next.set(index + 1);
        format!("{label}-{index}")
    }

    fn case_dir(&self, label: &str) -> io::Result<(PathBuf, String)> {
        let rel = self.unique(label);
        let abs = self.assets_root.join(&rel);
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

const ALL_STEPS: [Step; 4] = [Step::Read, Step::Write, Step::List, Step::Delete];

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
            CoreFileReadRunner::new(sandbox.assets_root().to_path_buf())
                .execute(&cfg, &ctx)
                .await
        }
        Step::Write => {
            CoreFileWriteRunner::new(sandbox.assets_root().to_path_buf())
                .execute(&cfg, &ctx)
                .await
        }
        Step::List => {
            CoreFileListRunner::new(sandbox.assets_root().to_path_buf())
                .execute(&cfg, &ctx)
                .await
        }
        Step::Delete => {
            CoreFileDeleteRunner::new(sandbox.assets_root().to_path_buf())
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

#[tokio::test]
async fn every_file_step_refuses_parent_traversal() {
    let sandbox = Sandbox::new().unwrap();
    for path in ["..", "../escape.txt", "a/../b", "sub/../../x", "./.."] {
        for step in ALL_STEPS {
            let msg = failure(&sandbox, step, path).await;
            assert_eq!(code(&msg), TRAVERSAL, "{step:?} {path:?}");
        }
    }
    let data_dir = sandbox.assets_root().parent().unwrap();
    assert!(!data_dir.join("escape.txt").exists());
    assert!(!data_dir.join("x").exists());
}

#[tokio::test]
async fn every_file_step_refuses_absolute_paths_in_any_os_syntax() {
    let sandbox = Sandbox::new().unwrap();
    for path in [
        "/etc/passwd",
        "/",
        "\\abs",
        "\\\\server\\share",
        "//server/share",
        "C:\\x",
        "c:/x",
        "C:",
        "z:relative",
    ] {
        for step in ALL_STEPS {
            let msg = failure(&sandbox, step, path).await;
            assert_eq!(code(&msg), ABSOLUTE, "{step:?} {path:?}");
        }
    }
}

#[tokio::test]
async fn every_file_step_refuses_an_empty_or_whitespace_path() {
    let sandbox = Sandbox::new().unwrap();
    for path in ["", " ", "\t\n"] {
        for step in ALL_STEPS {
            let msg = failure(&sandbox, step, path).await;
            assert!(
                common::is_field_problem(&msg, "path", "config.required"),
                "{step:?} {path:?}: {msg:?}"
            );
        }
    }
}

#[tokio::test]
async fn interpolated_segments_go_through_the_same_checks() {
    let sandbox = Sandbox::new().unwrap();
    for (value, expected) in [
        ("..", TRAVERSAL),
        ("sub/../..", TRAVERSAL),
        ("/etc", ABSOLUTE),
        ("C:", ABSOLUTE),
        ("", ABSOLUTE),
    ] {
        let stack = ArgStack::new().set("dir".to_owned(), text(value));
        for step in ALL_STEPS {
            let msg = failure_with(&sandbox, step, "%dir%/x.txt", &stack, &[]).await;
            assert_eq!(code(&msg), expected, "{step:?} dir={value:?}");
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn backslash_parent_is_a_literal_file_name_inside_the_root_on_unix() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir("literal").unwrap();
    let path = format!("{rel}/..\\x");

    let (outcome, _) = run(&sandbox, Step::Write, &path).await;

    assert_eq!(outcome, SubActionOutcome::Success);
    assert_eq!(
        std::fs::read_to_string(abs.join("..\\x")).unwrap(),
        "payload"
    );
}

#[tokio::test]
async fn write_then_list_read_and_delete_share_the_files_folder() {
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

fn names_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_unstable();
    names
}

#[tokio::test]
async fn overwriting_replaces_the_content_and_leaves_only_the_target_file() {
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
async fn an_overwrite_that_fails_leaves_no_staged_file_and_the_target_untouched() {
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

#[tokio::test]
async fn list_returns_entries_sorted_whatever_order_the_folder_yields() {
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

#[tokio::test]
async fn list_accepts_a_folder_at_the_entry_cap_and_refuses_one_entry_more() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir("capped").unwrap();
    for index in 0..VARIANT_MAX_COLLECTION_LEN {
        std::fs::File::create(abs.join(index.to_string())).unwrap();
    }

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

    std::fs::File::create(abs.join("one-more")).unwrap();
    let reason = failure(&sandbox, Step::List, &rel).await;
    assert_eq!(code(&reason), "core.directory_too_large");
}

#[cfg(unix)]
#[tokio::test]
async fn listing_through_a_file_is_an_io_failure_not_a_missing_folder() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir("through-a-file").unwrap();
    std::fs::write(abs.join("plain.txt"), SENTINEL).unwrap();

    let reason = failure(&sandbox, Step::List, &format!("{rel}/plain.txt/inner")).await;

    assert_eq!(code(&reason), "core.file_io_failed");
}

#[tokio::test]
async fn an_existing_file_is_reachable_by_every_step() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir("existing").unwrap();
    std::fs::write(abs.join("kept.txt"), "before").unwrap();
    let path = format!("{rel}/kept.txt");

    for (step, extra) in [
        (Step::Read, vec![]),
        (Step::Write, vec![("mode", text("append"))]),
        (Step::Write, vec![("mode", text("overwrite"))]),
        (Step::Delete, vec![]),
    ] {
        let (outcome, _) = run_with(&sandbox, step, &path, &ArgStack::new(), &extra).await;
        assert_eq!(outcome, SubActionOutcome::Success, "{step:?} {extra:?}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_to_an_outside_file_is_refused_by_every_step() {
    let sandbox = Sandbox::new().unwrap();
    let outside = sandbox.outside_dir().unwrap();
    let secret = outside.join("secret.txt");
    std::fs::write(&secret, "outside-secret").unwrap();
    let (abs, rel) = sandbox.case_dir("link-file").unwrap();
    std::os::unix::fs::symlink(&secret, abs.join("to_file")).unwrap();
    let path = format!("{rel}/to_file");

    for (step, extra) in [
        (Step::Read, vec![]),
        (Step::List, vec![]),
        (Step::Delete, vec![]),
        (Step::Write, vec![("mode", text("overwrite"))]),
        (Step::Write, vec![("mode", text("append"))]),
    ] {
        let msg = failure_with(&sandbox, step, &path, &ArgStack::new(), &extra).await;
        assert_eq!(code(&msg), ESCAPE, "{step:?} {extra:?}");
    }
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside-secret");
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_to_an_outside_directory_is_refused_by_every_step() {
    let sandbox = Sandbox::new().unwrap();
    let outside = sandbox.outside_dir().unwrap();
    std::fs::write(outside.join("secret.txt"), "outside-secret").unwrap();
    let (abs, rel) = sandbox.case_dir("link-dir").unwrap();
    std::os::unix::fs::symlink(&outside, abs.join("to_dir")).unwrap();

    for (step, path) in [
        (Step::Read, format!("{rel}/to_dir/secret.txt")),
        (Step::Write, format!("{rel}/to_dir/new.txt")),
        (Step::List, format!("{rel}/to_dir")),
        (Step::Delete, format!("{rel}/to_dir/secret.txt")),
    ] {
        let msg = failure(&sandbox, step, &path).await;
        assert_eq!(code(&msg), ESCAPE, "{step:?} {path:?}");
    }
    assert!(outside.join("secret.txt").exists());
    assert!(!outside.join("new.txt").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn broken_symlink_is_refused_and_writes_create_nothing_outside() {
    let sandbox = Sandbox::new().unwrap();
    let outside = sandbox.outside_dir().unwrap();
    let target = outside.join("not-yet.txt");
    let (abs, rel) = sandbox.case_dir("link-broken").unwrap();
    std::os::unix::fs::symlink(&target, abs.join("broken")).unwrap();
    let path = format!("{rel}/broken");

    for (step, extra) in [
        (Step::Read, vec![]),
        (Step::List, vec![]),
        (Step::Delete, vec![]),
        (Step::Write, vec![("mode", text("overwrite"))]),
        (Step::Write, vec![("mode", text("append"))]),
        (Step::Write, vec![("mode", text("create_new"))]),
    ] {
        let msg = failure_with(&sandbox, step, &path, &ArgStack::new(), &extra).await;
        assert_eq!(code(&msg), ESCAPE, "{step:?} {extra:?}");
    }
    assert!(!target.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_that_stays_inside_the_root_is_followed() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir("link-inside").unwrap();
    std::fs::write(abs.join("real.txt"), "inside").unwrap();
    std::os::unix::fs::symlink(abs.join("real.txt"), abs.join("alias.txt")).unwrap();

    let (outcome, produced) = run_with(
        &sandbox,
        Step::Read,
        &format!("{rel}/alias.txt"),
        &ArgStack::new(),
        &[whole_file()],
    )
    .await;

    assert_eq!(outcome, SubActionOutcome::Success);
    assert_eq!(produced.unwrap().get("out").cloned(), Some(text("inside")));
}

#[tokio::test]
async fn read_accepts_exactly_the_size_cap_and_refuses_one_byte_more() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir("size").unwrap();
    std::fs::write(abs.join("at_cap.txt"), "a".repeat(READ_CAP_BYTES)).unwrap();
    std::fs::write(abs.join("over_cap.txt"), "a".repeat(READ_CAP_BYTES + 1)).unwrap();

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

#[tokio::test]
async fn read_of_a_directory_fails_as_not_a_file() {
    let sandbox = Sandbox::new().unwrap();
    let (_, rel) = sandbox.case_dir("dir-target").unwrap();

    for path in [rel.clone(), ".".to_owned()] {
        let msg = failure(&sandbox, Step::Read, &path).await;
        assert_eq!(code(&msg), "core.path_not_file", "{path:?}");
    }
}

#[tokio::test]
async fn read_of_a_missing_file_names_the_files_folder() {
    let sandbox = Sandbox::new().unwrap();
    let msg = failure(&sandbox, Step::Read, "never-written.txt").await;

    assert_eq!(code(&msg), "core.file_not_found");
}

#[tokio::test]
async fn read_of_non_utf8_content_fails_as_a_read_error() {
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

#[tokio::test]
async fn failure_messages_never_contain_the_path_or_the_files_folder() {
    let sandbox = Sandbox::new().unwrap();
    let (abs, rel) = sandbox.case_dir(SENTINEL).unwrap();
    std::fs::create_dir_all(abs.join("sub-dir")).unwrap();
    std::fs::write(abs.join("big.txt"), "a".repeat(READ_CAP_BYTES + 1)).unwrap();
    std::fs::write(abs.join("blob.bin"), [0xFF, 0xFE]).unwrap();
    std::fs::write(abs.join("exists.txt"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(sandbox.outside_dir().unwrap(), abs.join("escape")).unwrap();

    let mut rows = vec![
        (Step::Read, format!("{rel}/missing.txt"), vec![]),
        (Step::Read, format!("/{rel}/abs.txt"), vec![]),
        (Step::Read, format!("../{rel}"), vec![]),
        (Step::Read, format!("{rel}/sub-dir"), vec![]),
        (Step::Read, format!("{rel}/big.txt"), vec![]),
        (Step::Read, format!("{rel}/blob.bin"), vec![]),
        (Step::Write, format!("{rel}/no-dir/x.txt"), vec![]),
        (
            Step::Write,
            format!("{rel}/exists.txt"),
            vec![("mode", text("create_new"))],
        ),
        (Step::List, format!("{rel}/no-dir"), vec![]),
        (Step::Delete, format!("{rel}/missing.txt"), vec![]),
        (Step::Delete, format!("{rel}/sub-dir"), vec![]),
    ];
    if cfg!(unix) {
        rows.push((Step::Read, format!("{rel}/escape/x.txt"), vec![]));
    }

    let root = sandbox.assets_root().to_string_lossy().into_owned();
    for (step, path, extra) in rows {
        let msg = failure_with(&sandbox, step, &path, &ArgStack::new(), &extra).await;
        let wire = wire(&msg);
        assert!(!wire.contains(SENTINEL), "{step:?} {path:?} leaked: {wire}");
        assert!(!wire.contains(&root), "{step:?} {path:?} leaked: {wire}");
    }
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

#[tokio::test]
async fn reading_as_lines_splits_on_newlines() {
    let sandbox = Sandbox::new().unwrap();
    for (label, read, content) in [
        (
            "lines_mode_splits_on_newlines_stripping_trailing_carriage_returns",
            read_fixture(
                &sandbox,
                Some("Lines array"),
                "out",
                "out",
                "alpha\r\nbeta\ngamma",
            ),
            &["alpha", "beta", "gamma"][..],
        ),
        (
            "absent_read_as_defaults_to_lines_array",
            read_fixture(&sandbox, None, "out", "out", "x\ny"),
            &["x", "y"][..],
        ),
    ] {
        let (outcome, value) = read.await;
        assert_eq!(outcome, SubActionOutcome::Success, "{label}");
        assert_eq!(value, Some(strings(content)), "{label}");
    }
}

#[tokio::test]
async fn unrecognised_read_as_fails_without_producing_a_value() {
    let sandbox = Sandbox::new().unwrap();
    let (outcome, value) =
        read_fixture(&sandbox, Some("something-else"), "out", "out", "x\ny").await;
    assert!(
        matches!(&outcome, SubActionOutcome::Failed(m) if common::rejected_field(m) == Some("read_as")),
        "{outcome:?}"
    );
    assert_eq!(value, None);
}

#[tokio::test]
async fn reading_the_whole_file_binds_one_string_to_the_sanitized_name() {
    let sandbox = Sandbox::new().unwrap();
    for (label, read, content) in [
        (
            "whole_file_mode_returns_the_entire_content_as_one_string",
            read_fixture(&sandbox, Some("Whole file"), "out", "out", "line1\nline2\n"),
            "line1\nline2\n",
        ),
        (
            "target_var_name_is_sanitized_before_binding",
            read_fixture(&sandbox, Some("Whole file"), "  %result%  ", "result", "hi"),
            "hi",
        ),
    ] {
        let (outcome, value) = read.await;
        assert_eq!(outcome, SubActionOutcome::Success, "{label}");
        assert_eq!(value, Some(text(content)), "{label}");
    }
}

#[tokio::test]
async fn json_mode_parses_object_root_into_variant_object() {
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

#[tokio::test]
async fn json_mode_failures_report_typed_message_and_produce_no_binding() {
    let sandbox = Sandbox::new().unwrap();
    for (contents, detail_fragment) in [
        ("{not valid json", "key must be a string"),
        ("null", "null is not a supported"),
    ] {
        let (outcome, value) = read_fixture(&sandbox, Some("JSON"), "out", "out", contents).await;
        let SubActionOutcome::Failed(UserText::Message(refusal)) = &outcome else {
            panic!("contents {contents:?}: expected a coded failure, got {outcome:?}");
        };
        assert_eq!(refusal.code().to_string(), "core.file_not_json");
        assert!(
            refusal
                .detail()
                .is_some_and(|d| d.as_str().contains(detail_fragment)),
            "contents {contents:?}: {refusal:?}",
        );
        assert!(value.is_none());
    }
}
