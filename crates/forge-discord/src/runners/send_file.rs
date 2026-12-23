use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::SubActionConfig;
use forge_registry::{
    ConfigProblem, ConfigSpec, RunContext, SandboxRefusal, StepCatalogEntry, StepTimer,
    SubActionCategory, SubActionIo, SubActionRunner, TextEditor, TextField, TypedField,
    resolve_sandboxed,
};
use forge_types::{ArgStack, MessageRef, SubActionTelemetry};

use super::fields::{WEBHOOK, filled_text, optional_text};
use super::mention_fields::{
    ALLOW_EVERYONE_PINGS, ALLOW_ROLE_PINGS, ALLOW_USER_PINGS, read_mention_policy,
};
use super::step_failure;
use super::{message_id_scope_io, message_id_stack};
use crate::mention::MentionPolicy;
use crate::sink::DiscordSink;
use crate::vocabulary::{config_keys, messages, sub_action_ids};

const BYTES_PER_MEBIBYTE: u64 = 1024 * 1024;
const UPLOAD_LIMIT_MEBIBYTES: u64 = 25;
const DISCORD_UPLOAD_LIMIT_BYTES: u64 = UPLOAD_LIMIT_MEBIBYTES * BYTES_PER_MEBIBYTE;

const CAPTION: TextField = optional_text(config_keys::CONTENT, "Caption", TextEditor::Area);

const FILE_PATH: TextField = filled_text(
    config_keys::FILE_PATH,
    "File path (relative to the files folder)",
    TextEditor::Line {
        placeholder: "clips/clip.png",
    },
);

const CONFIG: ConfigSpec = ConfigSpec::new(&[
    &WEBHOOK,
    &CAPTION,
    &FILE_PATH,
    &ALLOW_USER_PINGS,
    &ALLOW_ROLE_PINGS,
    &ALLOW_EVERYONE_PINGS,
]);

struct FileUpload {
    webhook: String,
    caption: Option<String>,
    file_path: String,
    mentions: MentionPolicy,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<FileUpload, ConfigProblem> {
    Ok(FileUpload {
        webhook: WEBHOOK.read(config, args)?,
        caption: Some(CAPTION.read(config, args)?).filter(|text| !text.trim().is_empty()),
        file_path: FILE_PATH.read(config, args)?,
        mentions: read_mention_policy(config, args)?,
    })
}

fn refusal_message(refusal: SandboxRefusal, file_path: &str) -> MessageRef {
    match refusal {
        SandboxRefusal::Empty => messages::file_name_unavailable(file_path),
        SandboxRefusal::Absolute => messages::file_path_absolute(file_path),
        SandboxRefusal::Parent => messages::file_path_parent(file_path),
        SandboxRefusal::Escapes => messages::file_path_escapes(file_path),
        SandboxRefusal::Io(cause) => messages::files_folder_unavailable(&cause.to_string()),
    }
}

pub(crate) struct SendFileRunner {
    sink: Arc<dyn DiscordSink>,
    files_root: PathBuf,
}

impl SendFileRunner {
    pub(crate) fn new(sink: Arc<dyn DiscordSink>, files_root: PathBuf) -> Self {
        Self { sink, files_root }
    }
}

impl StepCatalogEntry for SendFileRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Send File Attachment"
    }
    fn summary(&self) -> &str {
        "Uploads a file from the files folder to a Discord webhook with an optional caption."
    }
    fn search_text(&self) -> &str {
        "discord webhook send file attachment upload"
    }
    fn icon_name(&self) -> &str {
        "paperclip"
    }
}

#[async_trait]
impl SubActionRunner for SendFileRunner {
    fn id(&self) -> &str {
        sub_action_ids::WEBHOOK_SEND_FILE
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn scope_io(&self) -> SubActionIo {
        message_id_scope_io()
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let upload = match read_config(config, ctx.arg_stack) {
            Ok(upload) => upload,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let Some(file_name) = Path::new(&upload.file_path)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
        else {
            return (
                timer.failed(messages::file_name_unavailable(&upload.file_path).into()),
                None,
            );
        };

        let resolved = match resolve_sandboxed(&self.files_root, &upload.file_path).await {
            Ok(resolved) => resolved,
            Err(refusal) => {
                return (
                    timer.failed(refusal_message(refusal, &upload.file_path).into()),
                    None,
                );
            }
        };

        match tokio::fs::metadata(&resolved).await {
            Ok(meta) if meta.is_file() && meta.len() <= DISCORD_UPLOAD_LIMIT_BYTES => {}
            Ok(_) => {
                return (
                    timer.failed(messages::file_not_uploadable(&upload.file_path).into()),
                    None,
                );
            }
            Err(e) => {
                return (
                    timer.failed(
                        messages::file_unreadable(&upload.file_path, &e.to_string()).into(),
                    ),
                    None,
                );
            }
        }

        let file_bytes = match tokio::fs::read(&resolved).await {
            Ok(bytes) => bytes,
            Err(e) => {
                return (
                    timer.failed(
                        messages::file_unreadable(&upload.file_path, &e.to_string()).into(),
                    ),
                    None,
                );
            }
        };

        let posted = self
            .sink
            .send_file(
                &upload.webhook,
                upload.caption.as_deref(),
                &file_name,
                &file_bytes,
                upload.mentions,
            )
            .await;
        let produced = message_id_stack(ctx.arg_stack, &posted);
        (timer.finish(step_failure::outcome(&posted)), produced)
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::collections::BTreeMap;

    use forge_types::Variant;

    use forge_types::SubActionOutcome;

    use super::*;
    use crate::embed::DiscordEmbed;
    use crate::error::DiscordError;
    use crate::mention::MentionPolicy;

    use forge_types::EventId;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Captured {
        webhook_name: String,
        content: Option<String>,
        file_name: String,
        file_bytes: Vec<u8>,
    }

    struct CapturingSink {
        captured: Mutex<Option<Captured>>,
        should_fail: bool,
    }

    impl CapturingSink {
        fn ok() -> Arc<Self> {
            Arc::new(Self {
                captured: Mutex::new(None),
                should_fail: false,
            })
        }

        fn failing() -> Arc<Self> {
            Arc::new(Self {
                captured: Mutex::new(None),
                should_fail: true,
            })
        }

        fn captured(&self) -> Option<Captured> {
            self.captured.lock().unwrap().take()
        }
    }

    #[async_trait]
    impl DiscordSink for CapturingSink {
        async fn post_text(
            &self,
            _: &str,
            _: &str,
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            Ok(String::new())
        }
        async fn post_embed(&self, _: &str, _: DiscordEmbed) -> Result<String, DiscordError> {
            Ok(String::new())
        }
        async fn edit_message(
            &self,
            _: &str,
            _: &str,
            _: Option<&str>,
            _: Option<DiscordEmbed>,
            _: MentionPolicy,
        ) -> Result<(), DiscordError> {
            Ok(())
        }
        async fn send_file(
            &self,
            webhook_name: &str,
            content: Option<&str>,
            file_name: &str,
            file_bytes: &[u8],
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            *self.captured.lock().unwrap() = Some(Captured {
                webhook_name: webhook_name.to_owned(),
                content: content.map(str::to_owned),
                file_name: file_name.to_owned(),
                file_bytes: file_bytes.to_vec(),
            });
            if self.should_fail {
                Err(DiscordError::WebhookNotFound {
                    name: webhook_name.to_owned(),
                })
            } else {
                Ok("msg-1".to_owned())
            }
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), DiscordError> {
            Ok(())
        }
    }

    fn config(file_path: &str, caption: &str) -> SubActionConfig {
        BTreeMap::from([
            (
                "webhook_name".to_owned(),
                Variant::String("alerts".to_owned()),
            ),
            ("content".to_owned(), Variant::String(caption.to_owned())),
            (
                "file_path".to_owned(),
                Variant::String(file_path.to_owned()),
            ),
        ])
    }

    fn ctx<'a>(stack: &'a ArgStack, publisher: &'a NullPublisher) -> RunContext<'a> {
        RunContext::leaf(stack, 0, EventId::new(), publisher)
    }

    fn files_with(rel: &str, bytes: &[u8]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        dir
    }

    async fn run_upload(
        sink: &Arc<CapturingSink>,
        files_root: &Path,
        file_path: &str,
        caption: &str,
    ) -> SubActionOutcome {
        let runner = SendFileRunner::new(
            Arc::clone(sink) as Arc<dyn DiscordSink>,
            files_root.to_path_buf(),
        );
        let stack = ArgStack::new();
        let publisher = NullPublisher;
        let (telemetry, _) = runner
            .execute(&config(file_path, caption), &ctx(&stack, &publisher))
            .await;
        telemetry.outcome
    }

    async fn upload_of(
        files_root: &Path,
        file_path: &str,
    ) -> (SubActionOutcome, Arc<CapturingSink>) {
        let sink = CapturingSink::ok();
        let outcome = run_upload(&sink, files_root, file_path, "cap").await;
        (outcome, sink)
    }

    fn failed_with(message: MessageRef) -> SubActionOutcome {
        SubActionOutcome::Failed(message.into())
    }

    #[tokio::test]
    async fn empty_file_path_fails_without_calling_sink() {
        let files = tempfile::tempdir().unwrap();

        let (outcome, sink) = upload_of(files.path(), "").await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
        assert!(sink.captured().is_none(), "sink must not run on empty path");
    }

    #[tokio::test]
    async fn missing_file_inside_the_files_folder_fails_without_calling_sink() {
        let files = tempfile::tempdir().unwrap();

        let (outcome, sink) = upload_of(files.path(), "clips/missing.png").await;

        assert!(
            matches!(
                &outcome,
                SubActionOutcome::Failed(forge_types::UserText::Message(message))
                    if message.code() == messages::file_unreadable("", "").code()
            ),
            "{outcome:?}"
        );
        assert!(
            sink.captured().is_none(),
            "sink must not run on unreadable file"
        );
    }

    #[tokio::test]
    async fn an_absolute_path_is_refused_even_when_it_names_a_file_inside_the_files_folder() {
        let files = files_with("clip.png", &[1]);
        let inside = files.path().join("clip.png");
        let mut absolute = vec![inside.to_str().unwrap().to_owned()];
        absolute.extend(
            [
                "/etc/hostname",
                "\\server\\share\\clip.png",
                "C:\\clip.png",
                "C:clip.png",
            ]
            .map(str::to_owned),
        );

        for path in absolute {
            let (outcome, sink) = upload_of(files.path(), &path).await;

            assert_eq!(
                outcome,
                failed_with(messages::file_path_absolute(&path)),
                "{path}"
            );
            assert!(sink.captured().is_none(), "{path} reached the sink");
        }
    }

    #[tokio::test]
    async fn a_path_with_parent_components_is_refused_even_when_it_resolves_inside() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("files");
        std::fs::create_dir_all(root.join("clips")).unwrap();
        std::fs::write(parent.path().join("secret.png"), [7]).unwrap();
        std::fs::write(root.join("clip.png"), [1]).unwrap();

        for path in [
            "../secret.png",
            "clips/../clip.png",
            "clips/../../secret.png",
        ] {
            let (outcome, sink) = upload_of(&root, path).await;

            assert_eq!(
                outcome,
                failed_with(messages::file_path_parent(path)),
                "{path}"
            );
            assert!(sink.captured().is_none(), "{path} reached the sink");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_leading_outside_the_files_folder_is_refused_without_reading_the_target() {
        let outside = files_with("secret.png", &[7]);
        let files = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("secret.png"),
            files.path().join("file-link.png"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), files.path().join("dir-link")).unwrap();

        for path in ["file-link.png", "dir-link/secret.png"] {
            let (outcome, sink) = upload_of(files.path(), path).await;

            assert_eq!(
                outcome,
                failed_with(messages::file_path_escapes(path)),
                "{path}"
            );
            assert!(sink.captured().is_none(), "{path} reached the sink");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_broken_link_is_refused_as_an_escape() {
        let files = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(
            files.path().join("gone.png"),
            files.path().join("dangling.png"),
        )
        .unwrap();

        let (outcome, sink) = upload_of(files.path(), "dangling.png").await;

        assert_eq!(
            outcome,
            failed_with(messages::file_path_escapes("dangling.png"))
        );
        assert!(sink.captured().is_none());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_that_stays_inside_the_files_folder_is_followed() {
        let files = files_with("clips/real.png", &[4, 2]);
        std::os::unix::fs::symlink(
            files.path().join("clips/real.png"),
            files.path().join("alias.png"),
        )
        .unwrap();

        let (outcome, sink) = upload_of(files.path(), "alias.png").await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert_eq!(
            sink.captured().expect("sink must be called").file_bytes,
            vec![4, 2]
        );
    }

    #[tokio::test]
    async fn a_files_folder_that_cannot_be_opened_fails_without_calling_sink() {
        let parent = files_with("not-a-folder", &[1]);

        let (outcome, sink) = upload_of(&parent.path().join("not-a-folder"), "clip.png").await;

        assert!(
            matches!(
                &outcome,
                SubActionOutcome::Failed(forge_types::UserText::Message(message))
                    if message.code() == messages::files_folder_unavailable("").code()
            ),
            "{outcome:?}"
        );
        assert!(sink.captured().is_none());
    }

    fn sized_file(dir: &tempfile::TempDir, len: u64) -> String {
        let rel = format!("sized-{len}.bin");
        std::fs::File::create(dir.path().join(&rel))
            .unwrap()
            .set_len(len)
            .unwrap();
        rel
    }

    #[tokio::test]
    async fn a_path_that_is_not_an_uploadable_regular_file_fails_without_reading_it() {
        let files = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(files.path().join("clips")).unwrap();
        let oversize = sized_file(&files, DISCORD_UPLOAD_LIMIT_BYTES + 1);

        for path in ["clips".to_owned(), oversize] {
            let (outcome, sink) = upload_of(files.path(), &path).await;

            assert_eq!(
                outcome,
                failed_with(messages::file_not_uploadable(&path)),
                "{path}"
            );
            assert!(sink.captured().is_none(), "{path} reached the sink");
        }
    }

    #[tokio::test]
    async fn a_file_of_exactly_the_upload_limit_is_sent() {
        let files = tempfile::tempdir().unwrap();
        let at_limit = sized_file(&files, DISCORD_UPLOAD_LIMIT_BYTES);

        let (outcome, sink) = upload_of(files.path(), &at_limit).await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert_eq!(
            sink.captured()
                .expect("sink must be called")
                .file_bytes
                .len() as u64,
            DISCORD_UPLOAD_LIMIT_BYTES
        );
    }

    #[tokio::test]
    async fn a_nested_relative_path_forwards_bytes_basename_and_no_caption_when_blank() {
        let files = files_with("clips/today/clip-a.png", &[0xDE, 0xAD, 0xBE, 0xEF]);
        let sink = CapturingSink::ok();

        let outcome = run_upload(&sink, files.path(), "./clips/today/clip-a.png", "   ").await;

        assert_eq!(outcome, SubActionOutcome::Success);
        let c = sink.captured().expect("sink must be called");
        assert_eq!(c.file_bytes, vec![0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(c.file_name, "clip-a.png");
        assert_eq!(c.webhook_name, "alerts");
        assert!(c.content.is_none(), "blank caption must become None");
    }

    #[tokio::test]
    async fn a_missing_files_folder_is_created_and_the_file_reported_missing() {
        let parent = tempfile::tempdir().unwrap();
        let root = parent.path().join("assets");

        let (outcome, _) = upload_of(&root, "clip.png").await;

        assert!(root.is_dir());
        assert!(
            matches!(
                &outcome,
                SubActionOutcome::Failed(forge_types::UserText::Message(message))
                    if message.code() == messages::file_unreadable("", "").code()
            ),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn non_empty_caption_is_forwarded_as_some() {
        let files = files_with("clip-b.png", &[1, 2, 3]);
        let sink = CapturingSink::ok();

        run_upload(&sink, files.path(), "clip-b.png", "look at this").await;

        let c = sink.captured().expect("sink must be called");
        assert_eq!(c.content.as_deref(), Some("look at this"));
    }

    #[tokio::test]
    async fn sink_error_yields_failed_outcome() {
        let files = files_with("clip-c.png", &[9]);
        let sink = CapturingSink::failing();

        let outcome = run_upload(&sink, files.path(), "clip-c.png", "cap").await;

        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
    }
}
