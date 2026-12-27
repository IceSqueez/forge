use forge_registry::{ConfigProblem, ToggleField, TypedField};
use forge_types::{ArgStack, SubActionConfig};

use crate::mention::MentionPolicy;
use crate::vocabulary::config_keys;

pub(super) const ALLOW_USER_PINGS: ToggleField = ToggleField {
    key: config_keys::ALLOW_USER_PINGS,
    label: "Allow user pings",
    default: MentionPolicy::DEFAULT.allow_users,
};

pub(super) const ALLOW_ROLE_PINGS: ToggleField = ToggleField {
    key: config_keys::ALLOW_ROLE_PINGS,
    label: "Allow role pings",
    default: MentionPolicy::DEFAULT.allow_roles,
};

pub(super) const ALLOW_EVERYONE_PINGS: ToggleField = ToggleField {
    key: config_keys::ALLOW_EVERYONE_PINGS,
    label: "Allow @everyone / @here",
    default: MentionPolicy::DEFAULT.allow_everyone,
};

pub(super) fn read_mention_policy(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<MentionPolicy, ConfigProblem> {
    Ok(MentionPolicy {
        allow_users: ALLOW_USER_PINGS.read(config, args)?,
        allow_roles: ALLOW_ROLE_PINGS.read(config, args)?,
        allow_everyone: ALLOW_EVERYONE_PINGS.read(config, args)?,
    })
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;

    use forge_registry::{ConfigReason, RunContext, SubActionRunner};
    use forge_types::{ArgStack, EventId, SubActionOutcome, Variant};

    use super::*;
    use crate::embed::DiscordEmbed;
    use crate::error::DiscordError;
    use crate::runners::{EditMessageRunner, PostTextRunner, SendFileRunner};
    use crate::sink::DiscordSink;

    fn policy(allow_users: bool, allow_roles: bool, allow_everyone: bool) -> MentionPolicy {
        MentionPolicy {
            allow_users,
            allow_roles,
            allow_everyone,
        }
    }

    fn step_config(extra: &[(&str, Variant)]) -> SubActionConfig {
        let mut config = BTreeMap::from([
            (
                "webhook_name".to_owned(),
                Variant::String("alerts".to_owned()),
            ),
            ("message_id".to_owned(), Variant::String("m1".to_owned())),
            (
                "content".to_owned(),
                Variant::String("<@&42> live".to_owned()),
            ),
        ]);
        for (key, value) in extra {
            config.insert((*key).to_owned(), value.clone());
        }
        config
    }

    #[derive(Clone, Copy)]
    enum Step {
        PostText,
        EditMessage,
        SendFile,
    }

    fn runner(
        step: Step,
        sink: &Arc<PolicySink>,
        files: &std::path::Path,
    ) -> Box<dyn SubActionRunner> {
        let sink = Arc::clone(sink) as Arc<dyn DiscordSink>;
        match step {
            Step::PostText => Box::new(PostTextRunner::new(sink)),
            Step::EditMessage => Box::new(EditMessageRunner::new(sink)),
            Step::SendFile => Box::new(SendFileRunner::new(sink, files.to_path_buf())),
        }
    }

    mod read_mention_policy {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::users(true, false, false)]
        #[case::roles(false, true, false)]
        #[case::everyone(false, false, true)]
        #[case::all(true, true, true)]
        #[case::none(false, false, false)]
        fn maps_bool_toggles(#[case] users: bool, #[case] roles: bool, #[case] everyone: bool) {
            let config = step_config(&[
                (config_keys::ALLOW_USER_PINGS, Variant::Bool(users)),
                (config_keys::ALLOW_ROLE_PINGS, Variant::Bool(roles)),
                (config_keys::ALLOW_EVERYONE_PINGS, Variant::Bool(everyone)),
            ]);

            assert_eq!(
                read_mention_policy(&config, &ArgStack::new()),
                Ok(policy(users, roles, everyone))
            );
        }

        #[test]
        fn missing_toggles_ping_nobody() {
            assert_eq!(
                read_mention_policy(&step_config(&[]), &ArgStack::new()),
                Ok(policy(false, false, false))
            );
        }

        #[test]
        fn parses_toggle_text_with_templates() {
            let stack = ArgStack::new().set("ping".to_owned(), Variant::String("true".to_owned()));
            let config = step_config(&[
                (
                    config_keys::ALLOW_USER_PINGS,
                    Variant::String("%ping%".to_owned()),
                ),
                (
                    config_keys::ALLOW_ROLE_PINGS,
                    Variant::String("false".to_owned()),
                ),
                (
                    config_keys::ALLOW_EVERYONE_PINGS,
                    Variant::String("%ping%".to_owned()),
                ),
            ]);

            assert_eq!(
                read_mention_policy(&config, &stack),
                Ok(policy(true, false, true))
            );
        }

        #[rstest]
        #[case::float_users(config_keys::ALLOW_USER_PINGS, Variant::Float(1.0))]
        #[case::int_roles(config_keys::ALLOW_ROLE_PINGS, Variant::Int(0))]
        #[case::word_everyone(config_keys::ALLOW_EVERYONE_PINGS, Variant::String("yes".to_owned()))]
        fn rejects_non_boolean_toggle_naming_its_key(#[case] key: &str, #[case] value: Variant) {
            let problem =
                read_mention_policy(&step_config(&[(key, value)]), &ArgStack::new()).unwrap_err();

            assert_eq!(problem.field.as_deref(), Some(key));
            assert!(matches!(problem.reason, ConfigReason::InvalidChoice(_)));
        }
    }

    #[derive(Default)]
    struct PolicySink {
        seen: Mutex<Vec<MentionPolicy>>,
    }

    #[async_trait]
    impl DiscordSink for PolicySink {
        async fn post_text(
            &self,
            _: &str,
            _: &str,
            mentions: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.seen.lock().unwrap().push(mentions);
            Ok("m1".to_owned())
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
            mentions: MentionPolicy,
        ) -> Result<(), DiscordError> {
            self.seen.lock().unwrap().push(mentions);
            Ok(())
        }
        async fn send_file(
            &self,
            _: &str,
            _: Option<&str>,
            _: &str,
            _: &[u8],
            mentions: MentionPolicy,
        ) -> Result<String, DiscordError> {
            self.seen.lock().unwrap().push(mentions);
            Ok("m1".to_owned())
        }
        async fn delete_message(&self, _: &str, _: &str) -> Result<(), DiscordError> {
            Ok(())
        }
    }

    mod runners {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::post_text(Step::PostText)]
        #[case::edit_message(Step::EditMessage)]
        #[tokio::test]
        async fn non_boolean_toggle_fails_naming_field(#[case] step: Step) {
            let config = step_config(&[(config_keys::ALLOW_ROLE_PINGS, Variant::Int(1))]);
            let sink = Arc::new(PolicySink::default());
            let runner = runner(step, &sink, &std::env::temp_dir());
            let stack = ArgStack::new();
            let publisher = NullPublisher;
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);

            let (telemetry, _) = runner.execute(&config, &ctx).await;

            assert!(
                matches!(
                    &telemetry.outcome,
                    SubActionOutcome::Failed(forge_types::UserText::Message(message))
                        if message.arg("field")
                            == Some(&forge_types::MessageArg::StepFields {
                                kind: runner.id().to_owned(),
                                keys: vec![config_keys::ALLOW_ROLE_PINGS.to_owned()],
                            })
                ),
                "{:?}",
                telemetry.outcome
            );
        }

        #[rstest]
        #[case::post_text(Step::PostText)]
        #[case::edit_message(Step::EditMessage)]
        #[tokio::test]
        async fn non_boolean_toggle_skips_sink(#[case] step: Step) {
            let config = step_config(&[(config_keys::ALLOW_ROLE_PINGS, Variant::Int(1))]);
            let sink = Arc::new(PolicySink::default());
            let runner = runner(step, &sink, &std::env::temp_dir());
            let stack = ArgStack::new();
            let publisher = NullPublisher;
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);

            runner.execute(&config, &ctx).await;

            assert!(sink.seen.lock().unwrap().is_empty());
        }

        #[rstest]
        #[case::post_text(Step::PostText)]
        #[case::edit_message(Step::EditMessage)]
        #[case::send_file(Step::SendFile)]
        #[tokio::test]
        async fn forward_step_toggles_to_sink(#[case] step: Step) {
            let files = tempfile::tempdir().unwrap();
            std::fs::write(files.path().join("clip.png"), [1]).unwrap();
            let config = step_config(&[
                (config_keys::ALLOW_USER_PINGS, Variant::Bool(true)),
                (config_keys::ALLOW_ROLE_PINGS, Variant::Bool(false)),
                (config_keys::ALLOW_EVERYONE_PINGS, Variant::Bool(true)),
                (
                    config_keys::FILE_PATH,
                    Variant::String("clip.png".to_owned()),
                ),
            ]);
            let sink = Arc::new(PolicySink::default());
            let runner = runner(step, &sink, files.path());
            let stack = ArgStack::new();
            let publisher = NullPublisher;
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);

            let (telemetry, _) = runner.execute(&config, &ctx).await;

            assert_eq!(
                (telemetry.outcome, sink.seen.lock().unwrap().clone()),
                (SubActionOutcome::Success, vec![policy(true, false, true)])
            );
        }
    }
}
