use crate::error::TwitchError;
use forge_registry::{
    ConfigProblem, ConfigReason, Interpolation, SubActionConfigExt, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig};

use super::identity::{login_handle, resolve_user_id};
use crate::helix::HelixTransport;
use crate::vocabulary::messages;
use forge_types::MessageRef;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UserTarget<'a> {
    Id(&'a str),
    Login(&'a str),
}

impl<'a> UserTarget<'a> {
    pub(crate) fn pick(id: &'a str, login: &'a str) -> Option<Self> {
        let id = id.trim();
        let login = login_handle(login);
        if !id.is_empty() {
            Some(Self::Id(id))
        } else if !login.is_empty() {
            Some(Self::Login(login))
        } else {
            None
        }
    }

    pub(crate) async fn user_id(
        self,
        transport: &dyn HelixTransport,
    ) -> Result<String, TwitchError> {
        match self {
            Self::Id(id) => Ok(id.to_owned()),
            Self::Login(login) => resolve_user_id(transport, login).await,
        }
    }
}

pub(crate) struct TargetFields {
    pub(crate) id: TextField,
    pub(crate) login: TextField,
}

impl TargetFields {
    pub(crate) fn check(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        self.id.peek(config, interpolation)?;
        let stored = |key| config.str(key).unwrap_or_default();
        if UserTarget::pick(stored(self.id.key), stored(self.login.key)).is_some() {
            return Ok(());
        }
        Err(ConfigProblem::field(self.login.key, ConfigReason::Required))
    }

    pub(crate) fn read(
        &self,
        config: &SubActionConfig,
        args: &ArgStack,
    ) -> Result<InterpolatedTarget, ConfigProblem> {
        Ok(InterpolatedTarget {
            id: self.id.read(config, args)?,
            login: self.login.read(config, args)?,
        })
    }

    pub(crate) fn empty_after_interpolation(&self) -> MessageRef {
        messages::target_empty(self.login.key, self.id.key)
    }
}

pub(crate) struct InterpolatedTarget {
    id: String,
    login: String,
}

impl InterpolatedTarget {
    pub(crate) fn target(&self) -> Option<UserTarget<'_>> {
        UserTarget::pick(&self.id, &self.login)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use forge_registry::{ConfigProblem, ConfigReason, RegistryError, SubActionRunner};
    use forge_types::{ArgStack, SubActionOutcome, Variant};
    use rstest::rstest;

    use super::super::identity::SelfIdentity;
    use crate::error::TwitchError;
    use crate::helix::{HelixRequest, HelixTransport};
    use crate::sub_actions::{
        BanUserRunner, SendShoutoutRunner, SendWhisperRunner, TimeoutUserRunner, UnbanUserRunner,
    };
    use crate::test_support::{MockTransport, make_ctx, users_fixture};

    const USERS_PATH: &str = "/helix/users";

    type BuildRunner = fn(Arc<dyn HelixTransport>, Arc<SelfIdentity>) -> Box<dyn SubActionRunner>;

    struct Case {
        kind: &'static str,
        build: BuildRunner,
        id_key: &'static str,
        login_key: &'static str,
        extra: &'static [(&'static str, &'static str)],
        sent_id: fn(&HelixRequest) -> Option<String>,
    }

    fn body_user_id(request: &HelixRequest) -> Option<String> {
        request.body.as_ref()?["data"]["user_id"]
            .as_str()
            .map(str::to_owned)
    }

    fn query_value(request: &HelixRequest, key: &str) -> Option<String> {
        request
            .query
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    }

    fn ban_user() -> Case {
        Case {
            kind: "ban_user",
            build: |t, i| Box::new(BanUserRunner::new(t, i)),
            id_key: "target_user_id",
            login_key: "target_user_login",
            extra: &[("reason", "spam")],
            sent_id: body_user_id,
        }
    }

    fn timeout_user() -> Case {
        Case {
            kind: "timeout_user",
            build: |t, i| Box::new(TimeoutUserRunner::new(t, i)),
            id_key: "target_user_id",
            login_key: "target_user_login",
            extra: &[],
            sent_id: body_user_id,
        }
    }

    fn unban_user() -> Case {
        Case {
            kind: "unban_user",
            build: |t, i| Box::new(UnbanUserRunner::new(t, i)),
            id_key: "target_user_id",
            login_key: "target_user_login",
            extra: &[],
            sent_id: |r| query_value(r, "user_id"),
        }
    }

    fn send_shoutout() -> Case {
        Case {
            kind: "send_shoutout",
            build: |t, i| Box::new(SendShoutoutRunner::new(t, i)),
            id_key: "to_broadcaster_id",
            login_key: "to_broadcaster_login",
            extra: &[],
            sent_id: |r| query_value(r, "to_broadcaster_id"),
        }
    }

    fn send_whisper() -> Case {
        Case {
            kind: "send_whisper",
            build: |t, i| Box::new(SendWhisperRunner::new(t, i)),
            id_key: "to_user_id",
            login_key: "to_user_login",
            extra: &[("message", "hi")],
            sent_id: |r| query_value(r, "to_user_id"),
        }
    }

    impl Case {
        fn config(&self, id: Option<&str>, login: Option<&str>) -> BTreeMap<String, Variant> {
            let mut config: BTreeMap<String, Variant> = self
                .extra
                .iter()
                .map(|(k, v)| ((*k).to_owned(), Variant::String((*v).to_owned())))
                .collect();
            for (key, value) in [(self.id_key, id), (self.login_key, login)] {
                if let Some(value) = value {
                    config.insert(key.to_owned(), Variant::String(value.to_owned()));
                }
            }
            config
        }

        fn runner_with(
            &self,
            responses: Vec<Result<serde_json::Value, TwitchError>>,
        ) -> (Arc<MockTransport>, Box<dyn SubActionRunner>) {
            let transport = Arc::new(MockTransport::returning_sequence(responses));
            let runner = (self.build)(
                Arc::clone(&transport) as Arc<dyn HelixTransport>,
                crate::test_support::self_identity(),
            );
            (transport, runner)
        }

        async fn run(
            &self,
            config: &BTreeMap<String, Variant>,
            stack: &ArgStack,
        ) -> (Arc<MockTransport>, SubActionOutcome) {
            let (transport, runner) =
                self.runner_with(vec![users_fixture("555"), Ok(serde_json::Value::Null)]);
            let (telemetry, _) = runner.execute(config, &make_ctx(stack)).await;
            (transport, telemetry.outcome)
        }
    }

    fn assert_single_call_carrying(
        case: &Case,
        transport: &MockTransport,
        outcome: &SubActionOutcome,
        expected_id: &str,
    ) {
        assert_eq!(*outcome, SubActionOutcome::Success, "{}", case.kind);
        assert_eq!(
            transport.call_count(),
            1,
            "{}: no lookup expected",
            case.kind
        );
        let request = transport.last_request();
        assert_ne!(request.path, USERS_PATH, "{}", case.kind);
        assert_eq!(
            (case.sent_id)(&request).as_deref(),
            Some(expected_id),
            "{}",
            case.kind
        );
    }

    #[derive(Clone, Copy, Debug)]
    enum Key {
        Id,
        Login,
    }

    fn with_non_text(runner: &Case, key: Key) -> BTreeMap<String, Variant> {
        let (non_text_key, mut config) = match key {
            Key::Id => (runner.id_key, runner.config(None, Some("target"))),
            Key::Login => (runner.login_key, runner.config(Some(""), None)),
        };
        config.insert(non_text_key.to_owned(), Variant::Int(1001));
        config
    }

    fn assert_failed_without_call(transport: &MockTransport, outcome: &SubActionOutcome) {
        assert!(
            matches!(outcome, SubActionOutcome::Failed(_)) && transport.call_count() == 0,
            "{outcome:?} after {} calls",
            transport.call_count()
        );
    }

    mod id_key {
        use super::*;

        #[rstest]
        #[tokio::test]
        async fn targets_call_without_users_lookup(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let (transport, outcome) = runner
                .run(&runner.config(Some("1001"), None), &ArgStack::new())
                .await;

            assert_single_call_carrying(&runner, &transport, &outcome, "1001");
        }

        #[rstest]
        #[tokio::test]
        async fn wins_over_login_key(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let (transport, outcome) = runner
                .run(
                    &runner.config(Some("1001"), Some("target")),
                    &ArgStack::new(),
                )
                .await;

            assert_single_call_carrying(&runner, &transport, &outcome, "1001");
        }

        #[rstest]
        #[tokio::test]
        async fn interpolates_variables(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let stack =
                ArgStack::new().set("viewer_id".to_owned(), Variant::String("2002".to_owned()));

            let (transport, outcome) = runner
                .run(&runner.config(Some("%viewer_id%"), None), &stack)
                .await;

            assert_single_call_carrying(&runner, &transport, &outcome, "2002");
        }

        #[rstest]
        #[tokio::test]
        async fn falls_back_to_login_lookup_when_interpolated_empty(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let stack = ArgStack::new().set("viewer_id".to_owned(), Variant::String(String::new()));

            let (transport, outcome) = runner
                .run(&runner.config(Some("%viewer_id%"), Some("target")), &stack)
                .await;

            assert_eq!(
                (
                    outcome,
                    transport.call_count(),
                    transport.request(0).path,
                    (runner.sent_id)(&transport.last_request())
                ),
                (
                    SubActionOutcome::Success,
                    2,
                    USERS_PATH,
                    Some("555".to_owned())
                ),
                "{}",
                runner.kind
            );
        }
    }

    mod execute {
        use super::*;

        #[rstest]
        #[tokio::test]
        async fn fails_without_helix_call_when_both_keys_interpolate_empty(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let stack = ArgStack::new()
                .set("viewer_id".to_owned(), Variant::String(String::new()))
                .set("user_login".to_owned(), Variant::String(String::new()));

            let (transport, outcome) = runner
                .run(
                    &runner.config(Some("%viewer_id%"), Some("%user_login%")),
                    &stack,
                )
                .await;

            assert_failed_without_call(&transport, &outcome);
        }

        #[rstest]
        #[tokio::test]
        async fn fails_without_helix_call_when_key_non_text(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
            #[values(Key::Id, Key::Login)] key: Key,
        ) {
            let (transport, outcome) = runner
                .run(&with_non_text(&runner, key), &ArgStack::new())
                .await;

            assert_failed_without_call(&transport, &outcome);
        }

        #[rstest]
        #[case::blank_id_blank_login(Some("  "), Some("  "))]
        #[case::blank_id_bare_at_login(Some("  "), Some("@"))]
        #[case::blank_id_padded_at_login(Some(" "), Some(" @ "))]
        #[case::no_id_bare_at_login(None, Some("@"))]
        #[tokio::test]
        async fn fails_without_helix_call_when_id_blank_with_unusable_login(
            #[case] id: Option<&str>,
            #[case] login: Option<&str>,
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let (transport, outcome) = runner
                .run(&runner.config(id, login), &ArgStack::new())
                .await;

            assert_failed_without_call(&transport, &outcome);
        }
    }

    mod validate_config {
        use super::*;

        #[rstest]
        fn rejects_non_text_key(
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
            #[values(Key::Id, Key::Login)] key: Key,
        ) {
            let (_, built) = runner.runner_with(Vec::new());

            assert!(built.validate_config(&with_non_text(&runner, key)).is_err());
        }

        #[rstest]
        #[case::blank_id_blank_login(Some("  "), Some("  "))]
        #[case::blank_id_bare_at_login(Some("  "), Some("@"))]
        #[case::blank_id_padded_at_login(Some(" "), Some(" @ "))]
        #[case::no_id_bare_at_login(None, Some("@"))]
        fn requires_login_key_when_id_blank_with_unusable_login(
            #[case] id: Option<&str>,
            #[case] login: Option<&str>,
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let (_, built) = runner.runner_with(Vec::new());

            let validated = built.validate_config(&runner.config(id, login));

            assert_eq!(
                validated.err().map(|e| e.to_string()),
                Some(
                    RegistryError::InvalidConfig(ConfigProblem::field(
                        runner.login_key,
                        ConfigReason::Required,
                    ))
                    .to_string()
                )
            );
        }

        #[rstest]
        #[case::id_only(Some("1001"), None)]
        #[case::login_only(None, Some("target"))]
        #[case::id_with_empty_login(Some("1001"), Some(""))]
        #[case::empty_id_with_login(Some(""), Some("target"))]
        fn accepts_non_empty_id_or_login(
            #[case] id: Option<&str>,
            #[case] login: Option<&str>,
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let (_, built) = runner.runner_with(Vec::new());

            let result = built.validate_config(&runner.config(id, login));

            assert!(result.is_ok(), "{result:?}");
        }

        #[rstest]
        #[case::neither(None, None)]
        #[case::both_empty(Some(""), Some(""))]
        #[case::empty_id_only(Some(""), None)]
        fn rejects_without_id_or_login(
            #[case] id: Option<&str>,
            #[case] login: Option<&str>,
            #[values(
                ban_user(),
                timeout_user(),
                unban_user(),
                send_shoutout(),
                send_whisper()
            )]
            runner: Case,
        ) {
            let (_, built) = runner.runner_with(Vec::new());

            assert!(built.validate_config(&runner.config(id, login)).is_err());
        }
    }
}
