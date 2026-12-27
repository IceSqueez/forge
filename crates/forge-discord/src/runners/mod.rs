mod delete_message;
mod edit_message;
mod fields;
mod mention_fields;
mod post_embed;
mod post_text;
mod send_file;
mod step_failure;

use std::path::PathBuf;
use std::sync::Arc;

use forge_registry::{RegistryError, SubActionIo, SubActionRegistry};
use forge_types::{ArgStack, Variant};

use crate::client::DiscordClient;
use crate::error::DiscordError;
use crate::sink::DiscordSink;
use crate::vocabulary::variables;

pub(crate) use delete_message::DeleteMessageRunner;
pub(crate) use edit_message::EditMessageRunner;
pub(crate) use post_embed::PostEmbedRunner;
pub(crate) use post_text::PostTextRunner;
pub(crate) use send_file::SendFileRunner;

pub(crate) fn message_id_scope_io() -> SubActionIo {
    SubActionIo {
        fixed_outputs: vec![variables::MESSAGE_ID.to_owned()],
        ..SubActionIo::default()
    }
}

pub(crate) fn message_id_stack(
    stack: &ArgStack,
    posted: &Result<String, DiscordError>,
) -> Option<ArgStack> {
    posted.as_ref().ok().map(|id| {
        stack.clone().set(
            variables::MESSAGE_ID.to_owned(),
            Variant::String(id.clone()),
        )
    })
}

pub fn register_discord_sub_actions(
    reg: &mut SubActionRegistry,
    client: Arc<DiscordClient>,
    files_root: PathBuf,
) -> Result<(), RegistryError> {
    register_runners(reg, client, files_root)
}

fn register_runners(
    reg: &mut SubActionRegistry,
    sink: Arc<dyn DiscordSink>,
    files_root: PathBuf,
) -> Result<(), RegistryError> {
    let mut reg = reg.owned_by(crate::DISCORD_INTEGRATION.id);
    reg.register(Box::new(PostTextRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(PostEmbedRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(EditMessageRunner::new(Arc::clone(&sink))))?;
    reg.register(Box::new(SendFileRunner::new(Arc::clone(&sink), files_root)))?;
    reg.register(Box::new(DeleteMessageRunner::new(Arc::clone(&sink))))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embed::DiscordEmbed;
    use crate::error::DiscordError;
    use crate::mention::MentionPolicy;
    use async_trait::async_trait;
    use forge_events::test_support::NullPublisher;

    struct MockSink;

    #[async_trait]
    impl DiscordSink for MockSink {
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
            _: &str,
            _: Option<&str>,
            _: &str,
            _: &[u8],
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            Ok(String::new())
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), DiscordError> {
            Ok(())
        }
    }

    struct IdSink {
        fail: bool,
    }

    impl IdSink {
        fn outcome(&self) -> Result<String, DiscordError> {
            if self.fail {
                Err(DiscordError::Connect("down".to_owned()))
            } else {
                Ok("987654321".to_owned())
            }
        }
    }

    #[async_trait]
    impl DiscordSink for IdSink {
        async fn post_text(
            &self,
            _: &str,
            _: &str,
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.outcome()
        }
        async fn post_embed(&self, _: &str, _: DiscordEmbed) -> Result<String, DiscordError> {
            self.outcome()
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
            _: &str,
            _: Option<&str>,
            _: &str,
            _: &[u8],
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.outcome()
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), DiscordError> {
            Ok(())
        }
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    #[derive(Clone, Copy)]
    enum Posting {
        Text,
        Embed,
        File,
    }

    async fn run_posting(posting: Posting, fail: bool) -> (Option<ArgStack>, SubActionIo) {
        use forge_registry::{RunContext, SubActionRunner};
        use forge_types::EventId;

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clip.txt"), b"data").unwrap();
        let sink: Arc<dyn DiscordSink> = Arc::new(IdSink { fail });
        let stack = ArgStack::new().set("user".to_owned(), text("alice"));
        let publisher = NullPublisher;
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);
        let (runner, content): (Box<dyn SubActionRunner>, (&str, &str)) = match posting {
            Posting::Text => (Box::new(PostTextRunner::new(sink)), ("content", "hello")),
            Posting::Embed => (
                Box::new(PostEmbedRunner::new(sink)),
                ("embed_title", "title"),
            ),
            Posting::File => (
                Box::new(SendFileRunner::new(sink, dir.path().to_path_buf())),
                ("file_path", "clip.txt"),
            ),
        };
        let mut config = runner.default_config();
        config.insert("webhook_name".to_owned(), text("alerts"));
        config.insert(content.0.to_owned(), text(content.1));

        (runner.execute(&config, &ctx).await.1, runner.scope_io())
    }

    mod posting_runners {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::post_text(Posting::Text)]
        #[case::post_embed(Posting::Embed)]
        #[case::send_file(Posting::File)]
        #[tokio::test]
        async fn keep_existing_variables(#[case] posting: Posting) {
            let (produced, _) = run_posting(posting, false).await;

            assert_eq!(produced.unwrap().get("user"), Some(&text("alice")));
        }

        #[rstest]
        #[case::post_text(Posting::Text)]
        #[case::post_embed(Posting::Embed)]
        #[case::send_file(Posting::File)]
        #[tokio::test]
        async fn publish_message_id(#[case] posting: Posting) {
            let (produced, _) = run_posting(posting, false).await;

            assert_eq!(
                produced.unwrap().interpolate("%discord.message_id%"),
                "987654321"
            );
        }

        #[rstest]
        #[case::post_text(Posting::Text)]
        #[case::post_embed(Posting::Embed)]
        #[case::send_file(Posting::File)]
        #[tokio::test]
        async fn return_no_stack_on_sink_failure(#[case] posting: Posting) {
            let (produced, _) = run_posting(posting, true).await;

            assert!(produced.is_none());
        }

        #[rstest]
        #[case::post_text(Posting::Text)]
        #[case::post_embed(Posting::Embed)]
        #[case::send_file(Posting::File)]
        #[tokio::test]
        async fn declare_message_id_as_fixed_output(#[case] posting: Posting) {
            let (_, io) = run_posting(posting, true).await;

            assert_eq!(io.fixed_outputs, vec![variables::MESSAGE_ID.to_owned()]);
        }
    }

    const STORED_DEFAULT_CONFIGS: [(&str, &str); 5] = [
        (
            "discord.webhook.send_message",
            r#"{"allow_everyone_pings":{"type":"bool","value":false},"allow_role_pings":{"type":"bool","value":false},"allow_user_pings":{"type":"bool","value":false},"content":{"type":"string","value":""},"webhook_name":{"type":"string","value":""}}"#,
        ),
        (
            "discord.webhook.send_embed",
            r#"{"embed_description":{"type":"string","value":""},"embed_title":{"type":"string","value":""},"webhook_name":{"type":"string","value":""}}"#,
        ),
        (
            "discord.webhook.update_message",
            r#"{"allow_everyone_pings":{"type":"bool","value":false},"allow_role_pings":{"type":"bool","value":false},"allow_user_pings":{"type":"bool","value":false},"content":{"type":"string","value":""},"message_id":{"type":"string","value":""},"webhook_name":{"type":"string","value":""}}"#,
        ),
        (
            "discord.webhook.send_file",
            r#"{"allow_everyone_pings":{"type":"bool","value":false},"allow_role_pings":{"type":"bool","value":false},"allow_user_pings":{"type":"bool","value":false},"content":{"type":"string","value":""},"file_path":{"type":"string","value":""},"webhook_name":{"type":"string","value":""}}"#,
        ),
        (
            "discord.webhook.delete_message",
            r#"{"message_id":{"type":"string","value":""},"webhook_name":{"type":"string","value":""}}"#,
        ),
    ];

    fn all_runners(
        sink: &Arc<dyn DiscordSink>,
        files_root: &std::path::Path,
    ) -> Vec<Box<dyn forge_registry::SubActionRunner>> {
        vec![
            Box::new(PostTextRunner::new(Arc::clone(sink))),
            Box::new(PostEmbedRunner::new(Arc::clone(sink))),
            Box::new(EditMessageRunner::new(Arc::clone(sink))),
            Box::new(SendFileRunner::new(
                Arc::clone(sink),
                files_root.to_path_buf(),
            )),
            Box::new(DeleteMessageRunner::new(Arc::clone(sink))),
        ]
    }

    fn config_of(entries: &[(&str, &str)]) -> forge_types::SubActionConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), text(value)))
            .collect()
    }

    fn runner_by_id(
        sink: &Arc<dyn DiscordSink>,
        files_root: &std::path::Path,
        id: &str,
    ) -> Box<dyn forge_registry::SubActionRunner> {
        all_runners(sink, files_root)
            .into_iter()
            .find(|runner| runner.id() == id)
            .unwrap_or_else(|| panic!("missing runner: {id}"))
    }

    mod register_runners {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::send_message("discord.webhook.send_message")]
        #[case::send_embed("discord.webhook.send_embed")]
        #[case::update_message("discord.webhook.update_message")]
        #[case::send_file("discord.webhook.send_file")]
        #[case::delete_message("discord.webhook.delete_message")]
        fn registers_runner(#[case] id: &str) {
            let mut reg = SubActionRegistry::new();
            register_runners(&mut reg, Arc::new(MockSink), std::env::temp_dir()).unwrap();

            assert!(reg.get(id).is_some());
        }
    }

    mod default_config {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::send_message(STORED_DEFAULT_CONFIGS[0])]
        #[case::send_embed(STORED_DEFAULT_CONFIGS[1])]
        #[case::update_message(STORED_DEFAULT_CONFIGS[2])]
        #[case::send_file(STORED_DEFAULT_CONFIGS[3])]
        #[case::delete_message(STORED_DEFAULT_CONFIGS[4])]
        fn matches_stored_shape(#[case] stored: (&str, &str)) {
            let (id, shape) = stored;
            let sink: Arc<dyn DiscordSink> = Arc::new(MockSink);
            let runner = runner_by_id(&sink, &std::env::temp_dir(), id);
            let expected: serde_json::Value = serde_json::from_str(shape).unwrap();

            assert_eq!(
                serde_json::to_value(runner.default_config()).unwrap(),
                expected
            );
        }
    }

    mod post_text {
        use forge_registry::SubActionRunner;
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::empty(vec![], Some("webhook_name"))]
        #[case::content_only(vec![("content", "hi")], Some("webhook_name"))]
        #[case::webhook_only(vec![("webhook_name", "alerts")], Some("content"))]
        #[case::complete_is_valid(vec![("webhook_name", "alerts"), ("content", "hi")], None)]
        fn validation_reports_first_missing_field(
            #[case] entries: Vec<(&str, &str)>,
            #[case] expected: Option<&str>,
        ) {
            let runner = PostTextRunner::new(Arc::new(MockSink));

            let field = runner
                .validate_config(&config_of(&entries))
                .err()
                .and_then(|error| error.into_config_problem().field);

            assert_eq!(field.as_deref(), expected);
        }
    }

    #[derive(Default)]
    struct CountingSink {
        calls: std::sync::atomic::AtomicUsize,
    }

    impl CountingSink {
        fn called(&self) {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }

        fn calls(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl DiscordSink for CountingSink {
        async fn post_text(
            &self,
            _: &str,
            _: &str,
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.called();
            Ok(String::new())
        }
        async fn post_embed(&self, _: &str, _: DiscordEmbed) -> Result<String, DiscordError> {
            self.called();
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
            self.called();
            Ok(())
        }
        async fn send_file(
            &self,
            _: &str,
            _: Option<&str>,
            _: &str,
            _: &[u8],
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.called();
            Ok(String::new())
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), DiscordError> {
            self.called();
            Ok(())
        }
    }

    fn invalid_config(
        kind: &str,
        problem: forge_registry::ConfigProblem,
    ) -> forge_types::SubActionOutcome {
        let message = problem.message(|keys| forge_types::MessageArg::StepFields {
            kind: kind.to_owned(),
            keys: keys.to_vec(),
        });
        forge_types::SubActionOutcome::Failed(message.into())
    }

    fn base_config(id: &str) -> forge_types::SubActionConfig {
        let entries: &[(&str, &str)] = match id {
            "discord.webhook.send_message" => &[("content", "hi")],
            "discord.webhook.send_embed" => &[("embed_title", "Live")],
            "discord.webhook.update_message" => &[("message_id", "42"), ("content", "hi")],
            "discord.webhook.send_file" => &[("file_path", "clip.txt")],
            _ => &[("message_id", "42")],
        };
        config_of(entries)
    }

    mod required_field {
        use forge_registry::{ConfigProblem, ConfigReason, RunContext};
        use forge_types::EventId;
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::send_message_webhook("discord.webhook.send_message", "webhook_name")]
        #[case::send_message_content("discord.webhook.send_message", "content")]
        #[case::send_embed_webhook("discord.webhook.send_embed", "webhook_name")]
        #[case::update_message_webhook("discord.webhook.update_message", "webhook_name")]
        #[case::update_message_message_id("discord.webhook.update_message", "message_id")]
        #[case::send_file_webhook("discord.webhook.send_file", "webhook_name")]
        #[case::send_file_file_path("discord.webhook.send_file", "file_path")]
        #[case::delete_message_webhook("discord.webhook.delete_message", "webhook_name")]
        #[case::delete_message_message_id("discord.webhook.delete_message", "message_id")]
        #[tokio::test]
        async fn blank_resolution_fails_without_sink_call(#[case] id: &str, #[case] key: &str) {
            let counting = Arc::new(CountingSink::default());
            let sink: Arc<dyn DiscordSink> = counting.clone();
            let runner = runner_by_id(&sink, &std::env::temp_dir(), id);
            let mut config = base_config(id);
            config.insert("webhook_name".to_owned(), text("alerts"));
            config.insert(key.to_owned(), text("%blank%"));
            assert!(runner.validate_config(&config).is_ok());
            let stack = ArgStack::new().set("blank".to_owned(), text(" \t "));
            let publisher = NullPublisher;
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);

            let (telemetry, _) = runner.execute(&config, &ctx).await;

            assert_eq!(
                (telemetry.outcome, counting.calls()),
                (
                    invalid_config(id, ConfigProblem::field(key, ConfigReason::Required)),
                    0
                )
            );
        }
    }

    fn any_of<const N: usize>(keys: [&str; N]) -> forge_registry::ConfigProblem {
        forge_registry::ConfigProblem::whole(forge_registry::ConfigReason::any_of(keys))
    }

    #[derive(Clone, Copy)]
    enum ContentStep {
        Embed,
        Edit,
    }

    impl ContentStep {
        fn runner(self, sink: Arc<dyn DiscordSink>) -> Box<dyn forge_registry::SubActionRunner> {
            match self {
                ContentStep::Embed => Box::new(PostEmbedRunner::new(sink)),
                ContentStep::Edit => Box::new(EditMessageRunner::new(sink)),
            }
        }

        fn needs(self) -> forge_registry::ConfigProblem {
            match self {
                ContentStep::Embed => any_of(["embed_title", "embed_description"]),
                ContentStep::Edit => any_of(["content"]),
            }
        }
    }

    mod content_steps {
        use forge_registry::RunContext;
        use forge_types::EventId;
        use rstest::rstest;

        use super::*;

        fn validation_problem(
            step: ContentStep,
            entries: &[(&str, &str)],
        ) -> Option<forge_registry::ConfigProblem> {
            let mut config = config_of(entries);
            config.insert("webhook_name".to_owned(), text("alerts"));
            config.insert("message_id".to_owned(), text("42"));
            step.runner(Arc::new(MockSink))
                .validate_config(&config)
                .err()
                .map(|error| error.into_config_problem())
        }

        #[rstest]
        #[case::embed_without_content(ContentStep::Embed, vec![])]
        #[case::embed_empty_strings(ContentStep::Embed, vec![("embed_title", ""), ("embed_description", "")])]
        #[case::embed_whitespace(ContentStep::Embed, vec![("embed_title", "  "), ("embed_description", "\t")])]
        #[case::edit_without_content(ContentStep::Edit, vec![])]
        #[case::edit_empty_string(ContentStep::Edit, vec![("content", "")])]
        #[case::edit_whitespace(ContentStep::Edit, vec![("content", "  ")])]
        fn validation_refuses_missing_content(
            #[case] step: ContentStep,
            #[case] entries: Vec<(&str, &str)>,
        ) {
            assert_eq!(validation_problem(step, &entries), Some(step.needs()));
        }

        #[rstest]
        #[case::embed_title(ContentStep::Embed, vec![("embed_title", "Live")])]
        #[case::embed_description(ContentStep::Embed, vec![("embed_description", "Now playing")])]
        #[case::embed_template(ContentStep::Embed, vec![("embed_title", "%title%")])]
        #[case::edit_text(ContentStep::Edit, vec![("content", "Ended")])]
        #[case::edit_template(ContentStep::Edit, vec![("content", "%summary%")])]
        fn validation_accepts_one_content_field(
            #[case] step: ContentStep,
            #[case] entries: Vec<(&str, &str)>,
        ) {
            assert_eq!(validation_problem(step, &entries), None);
        }

        #[rstest]
        #[case::embed(ContentStep::Embed, "embed_title")]
        #[case::edit(ContentStep::Edit, "content")]
        #[tokio::test]
        async fn empty_resolution_fails_without_sink_call(
            #[case] step: ContentStep,
            #[case] key: &str,
        ) {
            let counting = Arc::new(CountingSink::default());
            let runner = step.runner(counting.clone());
            let config = config_of(&[
                ("webhook_name", "alerts"),
                ("message_id", "42"),
                (key, "%empty%"),
            ]);
            let stack = ArgStack::new().set("empty".to_owned(), text(""));
            let publisher = NullPublisher;
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);

            let (telemetry, _) = runner.execute(&config, &ctx).await;

            assert_eq!(
                (telemetry.outcome, counting.calls()),
                (invalid_config(runner.id(), step.needs()), 0)
            );
        }
    }

    #[derive(Default)]
    struct WebhookRecordingSink {
        webhooks: std::sync::Mutex<Vec<String>>,
    }

    impl WebhookRecordingSink {
        fn record(&self, webhook: &str) {
            self.webhooks.lock().unwrap().push(webhook.to_owned());
        }

        fn webhooks(&self) -> Vec<String> {
            self.webhooks.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl DiscordSink for WebhookRecordingSink {
        async fn post_text(
            &self,
            webhook: &str,
            _: &str,
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.record(webhook);
            Ok(String::new())
        }
        async fn post_embed(&self, webhook: &str, _: DiscordEmbed) -> Result<String, DiscordError> {
            self.record(webhook);
            Ok(String::new())
        }
        async fn edit_message(
            &self,
            webhook: &str,
            _: &str,
            _: Option<&str>,
            _: Option<DiscordEmbed>,
            _: MentionPolicy,
        ) -> Result<(), DiscordError> {
            self.record(webhook);
            Ok(())
        }
        async fn send_file(
            &self,
            webhook: &str,
            _: Option<&str>,
            _: &str,
            _: &[u8],
            _: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.record(webhook);
            Ok(String::new())
        }
        async fn delete_message(&self, webhook: &str, _: &str) -> Result<(), DiscordError> {
            self.record(webhook);
            Ok(())
        }
    }

    mod webhook_name {
        use forge_registry::RunContext;
        use forge_types::EventId;
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::picked("Stream Alerts")]
        #[case::variable("%hook%")]
        #[tokio::test]
        async fn reaches_sink(
            #[case] stored: &str,
            #[values(
                "discord.webhook.send_message",
                "discord.webhook.send_embed",
                "discord.webhook.update_message",
                "discord.webhook.send_file",
                "discord.webhook.delete_message"
            )]
            id: &str,
        ) {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("clip.txt"), b"data").unwrap();
            let recording = Arc::new(WebhookRecordingSink::default());
            let sink: Arc<dyn DiscordSink> = recording.clone();
            let runner = runner_by_id(&sink, dir.path(), id);
            let mut config = base_config(id);
            config.insert("webhook_name".to_owned(), text(stored));
            let stack = ArgStack::new().set("hook".to_owned(), text("Stream Alerts"));
            let publisher = NullPublisher;
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);

            let (telemetry, _) = runner.execute(&config, &ctx).await;

            assert_eq!(
                (telemetry.outcome, recording.webhooks()),
                (
                    forge_types::SubActionOutcome::Success,
                    vec!["Stream Alerts".to_owned()]
                )
            );
        }
    }
}
