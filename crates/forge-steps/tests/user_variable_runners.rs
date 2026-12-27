#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use forge_events::test_support::NullPublisher;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_registry::{RunContext, SubActionRunner};
use forge_steps::{CoreUsersGetVarRunner, CoreUsersIncrementVarRunner, CoreUsersSetVarRunner};
use forge_storage::{
    GlobalEntry, GlobalsRepo, StorageError, UserGlobalEntry, UserGlobalKey, UserGlobalViewer,
    UserGlobalsRepo,
};
use forge_types::{ArgStack, EventId, PlatformId, SubActionConfig, SubActionOutcome, Variant};

struct EmptyGlobals;

#[async_trait]
impl GlobalsRepo for EmptyGlobals {
    async fn get(&self, _name: &str) -> Result<Option<Variant>, StorageError> {
        Ok(None)
    }
    async fn set(
        &self,
        _name: &str,
        _value: Variant,
        _persisted: bool,
    ) -> Result<(), StorageError> {
        Ok(())
    }
    async fn delete(&self, _name: &str) -> Result<bool, StorageError> {
        Ok(false)
    }
    async fn list(&self) -> Result<Vec<GlobalEntry>, StorageError> {
        Ok(vec![])
    }
    async fn incr(&self, name: &str, _amount: i64) -> Result<Variant, StorageError> {
        Err(StorageError::NotFound {
            key: name.to_owned(),
        })
    }

    async fn peek(
        &self,
        name: &str,
    ) -> Result<Option<forge_types::Variant>, forge_storage::StorageError> {
        forge_storage::GlobalsRepo::get(self, name).await
    }

    async fn persisted(&self, name: &str) -> Result<Option<bool>, forge_storage::StorageError> {
        Ok(forge_storage::GlobalsRepo::list(self)
            .await?
            .into_iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.persisted))
    }

    async fn set_persisted(
        &self,
        _name: &str,
        _persisted: bool,
    ) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn rename(
        &self,
        _old_name: &str,
        _new_name: &str,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn rename_and_set(
        &self,
        _old_name: &str,
        _new_name: &str,
        _value: Variant,
        _persisted: bool,
    ) -> Result<(), forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn count(&self) -> Result<usize, forge_storage::StorageError> {
        Ok(forge_storage::GlobalsRepo::list(self).await?.len())
    }

    async fn archive(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn restore(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn list_archived(
        &self,
    ) -> Result<Vec<forge_storage::GlobalEntry>, forge_storage::StorageError> {
        Ok(Vec::new())
    }

    async fn array_append(
        &self,
        _name: &str,
        _item: forge_types::Variant,
        _max_len: Option<usize>,
    ) -> Result<usize, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn array_remove(
        &self,
        _name: &str,
        _item: &forge_types::Variant,
        _remove_all: bool,
    ) -> Result<usize, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }

    async fn toggle(&self, _name: &str) -> Result<bool, forge_storage::StorageError> {
        Err(forge_storage::StorageError::Connection {
            reason: "unavailable".to_owned(),
        })
    }
}

type Key = (String, String, String);

#[derive(Default)]
struct MapUserGlobals {
    store: Mutex<HashMap<Key, Variant>>,
    get_keys: Mutex<Vec<Key>>,
    fail: bool,
    directory: Option<(PlatformId, String)>,
    lookups: Mutex<Vec<(String, Option<PlatformId>)>>,
    adoptions: Mutex<Vec<(PlatformId, String, String)>>,
    calls: Mutex<Vec<&'static str>>,
    failing_lookup: bool,
    failing_adoption: bool,
}

impl MapUserGlobals {
    fn new() -> Self {
        Self::default()
    }

    fn failing() -> Self {
        Self {
            fail: true,
            ..Self::default()
        }
    }

    fn seeded(broadcaster: &str, user: &str, name: &str, value: Variant) -> Self {
        let me = Self::default();
        me.store.lock().unwrap().insert(
            (broadcaster.to_owned(), user.to_owned(), name.to_owned()),
            value,
        );
        me
    }

    fn knowing(platform: PlatformId, viewer_id: &str) -> Self {
        Self {
            directory: Some((platform, viewer_id.to_owned())),
            ..Self::default()
        }
    }

    fn lookups(&self) -> Vec<(String, Option<PlatformId>)> {
        self.lookups.lock().unwrap().clone()
    }

    fn adoptions(&self) -> Vec<(PlatformId, String, String)> {
        self.adoptions.lock().unwrap().clone()
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().clone()
    }

    fn stored(&self, broadcaster: &str, user: &str, name: &str) -> Option<Variant> {
        self.store
            .lock()
            .unwrap()
            .get(&(broadcaster.to_owned(), user.to_owned(), name.to_owned()))
            .cloned()
    }

    fn last_get(&self) -> Key {
        self.get_keys
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a get must have been recorded")
    }
}

fn tuple_of(key: &UserGlobalKey) -> (String, String, String) {
    (
        key.broadcaster_id.clone(),
        match &key.viewer {
            UserGlobalViewer::Login(login) => login.clone(),
            UserGlobalViewer::Platform {
                platform,
                viewer_id,
            } => format!("{}:{viewer_id}", platform.as_str()),
        },
        key.name.clone(),
    )
}

#[async_trait]
impl UserGlobalsRepo for MapUserGlobals {
    async fn get(&self, key: &UserGlobalKey) -> Result<Option<Variant>, StorageError> {
        self.calls.lock().unwrap().push("get");
        self.get_keys.lock().unwrap().push(tuple_of(key));
        if self.fail {
            return Err(StorageError::Connection {
                reason: "unavailable".to_owned(),
            });
        }
        Ok(self.store.lock().unwrap().get(&tuple_of(key)).cloned())
    }

    async fn set(&self, key: &UserGlobalKey, value: Variant) -> Result<(), StorageError> {
        self.calls.lock().unwrap().push("set");
        if self.fail {
            return Err(StorageError::Connection {
                reason: "unavailable".to_owned(),
            });
        }
        self.store.lock().unwrap().insert(tuple_of(key), value);
        Ok(())
    }
    async fn list_for_user(
        &self,
        _broadcaster_id: &str,
        _user_id: &str,
    ) -> Result<Vec<UserGlobalEntry>, StorageError> {
        Ok(vec![])
    }

    async fn list_for_broadcaster(
        &self,
        _broadcaster_id: &str,
    ) -> Result<Vec<UserGlobalEntry>, StorageError> {
        Ok(vec![])
    }

    async fn incr(
        &self,
        key: &UserGlobalKey,
        amount: i64,
    ) -> Result<forge_types::Variant, forge_storage::StorageError> {
        let current = forge_storage::UserGlobalsRepo::get(self, key).await?;
        let next = forge_storage::incremented(&key.name, current, amount)?;
        forge_storage::UserGlobalsRepo::set(self, key, next.clone()).await?;
        Ok(next)
    }

    async fn find_viewer(
        &self,
        login: &str,
        platform: Option<PlatformId>,
    ) -> Result<Option<(PlatformId, String)>, StorageError> {
        self.calls.lock().unwrap().push("find_viewer");
        self.lookups
            .lock()
            .unwrap()
            .push((login.to_owned(), platform));
        if self.failing_lookup {
            return Err(StorageError::Connection {
                reason: "unavailable".to_owned(),
            });
        }
        Ok(self.directory.clone())
    }

    async fn adopt_login(
        &self,
        platform: PlatformId,
        viewer_id: &str,
        login: &str,
    ) -> Result<u64, StorageError> {
        self.calls.lock().unwrap().push("adopt_login");
        self.adoptions
            .lock()
            .unwrap()
            .push((platform, viewer_id.to_owned(), login.to_owned()));
        if self.failing_adoption {
            return Err(StorageError::Connection {
                reason: "unavailable".to_owned(),
            });
        }
        Ok(0)
    }
}

fn cfg(pairs: &[(&str, Variant)]) -> SubActionConfig {
    let mut c = SubActionConfig::new();
    for (key, value) in pairs {
        c.insert((*key).to_owned(), value.clone());
    }
    c
}

async fn run<R: SubActionRunner + ?Sized>(
    runner: &R,
    config: &SubActionConfig,
    stack: &ArgStack,
) -> (SubActionOutcome, Option<ArgStack>) {
    let ctx = RunContext::leaf(stack, 0, EventId::new(), &NullPublisher);
    let (telemetry, new_stack) = runner.execute(config, &ctx).await;
    (telemetry.outcome, new_stack)
}

fn var_config(user: &str, name: &str, extra: &[(&str, Variant)]) -> SubActionConfig {
    let mut entries = vec![
        ("user_login", Variant::String(user.to_owned())),
        ("var_name", Variant::String(name.to_owned())),
    ];
    entries.extend(extra.iter().cloned());
    cfg(&entries)
}

fn get_config() -> SubActionConfig {
    var_config(
        "viewer",
        "points",
        &[
            ("into_var", Variant::String("result".to_owned())),
            ("default_value", Variant::String("0".to_owned())),
        ],
    )
}

type ActorSlots = &'static [(&'static str, &'static str)];

fn with_actor(stack: ArgStack, role: &str, slots: &[(&str, &str)]) -> ArgStack {
    slots.iter().fold(stack, |stack, (slot, value)| {
        stack.set(
            format!("{role}_{slot}"),
            Variant::String((*value).to_owned()),
        )
    })
}

fn set_points(login: &str) -> SubActionConfig {
    var_config(
        login,
        "points",
        &[("value", Variant::String("3".to_owned()))],
    )
}

#[derive(Clone, Copy, Debug)]
enum UserStep {
    Get,
    Set,
    Increment,
}

fn user_runner(step: UserStep, repo: Arc<MapUserGlobals>) -> Box<dyn SubActionRunner> {
    let globals: Arc<dyn GlobalsRepo> = Arc::new(EmptyGlobals);
    match step {
        UserStep::Get => Box::new(CoreUsersGetVarRunner::new(globals, repo)),
        UserStep::Set => Box::new(CoreUsersSetVarRunner::new(globals, repo)),
        UserStep::Increment => Box::new(CoreUsersIncrementVarRunner::new(globals, repo)),
    }
}

const YOUTUBE_PRINCIPAL: ActorSlots = &[
    ("name", "BigDonor"),
    ("platform", "youtube"),
    ("id", "UCbig1"),
];

fn youtube_stack() -> ArgStack {
    with_actor(ArgStack::new(), "user", YOUTUBE_PRINCIPAL)
}

fn seed(repo: &MapUserGlobals, user: &str, value: i64) {
    repo.store.lock().unwrap().insert(
        ("local".to_owned(), user.to_owned(), "points".to_owned()),
        Variant::Int(value),
    );
}

fn failure_message(outcome: SubActionOutcome) -> forge_types::MessageRef {
    match outcome {
        SubActionOutcome::Failed(forge_types::UserText::Message(message)) => message,
        other => unreachable!("expected a failed message, got {other:?}"),
    }
}

fn assert_not_identifiable(outcome: SubActionOutcome, name: &str) {
    let message = failure_message(outcome);
    assert_eq!(message.code().to_string(), "core.user_not_identifiable");
    assert_eq!(
        message.arg("name"),
        Some(&forge_types::MessageArg::from(
            forge_types::VerbatimText::new(name)
        ))
    );
}

fn gifter_and_recipient_named_lucky(gifter_id: &str, recipient_id: &str) -> ArgStack {
    with_actor(
        with_actor(
            ArgStack::new(),
            "gifter",
            &[
                ("name", "Lucky"),
                ("platform", "youtube"),
                ("id", gifter_id),
            ],
        ),
        "recipient",
        &[
            ("name", "Lucky"),
            ("platform", "youtube"),
            ("id", recipient_id),
        ],
    )
}

mod get_var {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn binds_existing_value_into_output() {
        let repo = Arc::new(MapUserGlobals::seeded(
            "local",
            "viewer",
            "points",
            Variant::Int(5),
        ));
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo);
        let (outcome, stack) = run(&runner, &get_config(), &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Success));
        let stack = stack.expect("get_var returns an updated stack");
        assert!(matches!(stack.get("result"), Some(Variant::Int(5))));
    }

    #[tokio::test]
    async fn falls_back_to_default_when_missing() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo);
        let (outcome, stack) = run(&runner, &get_config(), &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Success));
        assert!(matches!(
            stack.unwrap().get("result"),
            Some(Variant::Int(0))
        ));
    }

    #[tokio::test]
    async fn keys_by_login_in_local_namespace() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config(
            "viewer1",
            "points",
            &[
                ("into_var", Variant::String("result".to_owned())),
                ("default_value", Variant::String("0".to_owned())),
            ],
        );
        run(&runner, &config, &ArgStack::new()).await;
        assert_eq!(
            repo.last_get(),
            (
                "local".to_owned(),
                "viewer1".to_owned(),
                "points".to_owned()
            )
        );
    }

    #[tokio::test]
    async fn repo_error_fails_without_output() {
        let repo = Arc::new(MapUserGlobals::failing());
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo);
        let (outcome, stack) = run(&runner, &get_config(), &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
        assert!(stack.is_none());
    }

    #[tokio::test]
    async fn reads_stored_value_over_same_named_argument() {
        let repo = Arc::new(MapUserGlobals::seeded(
            "local",
            "viewer",
            "points",
            Variant::Int(5),
        ));
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo);
        let stack = ArgStack::new().set("points".to_owned(), Variant::Int(999));
        let (_, out) = run(&runner, &get_config(), &stack).await;
        let out = out.unwrap();
        assert!(
            matches!(out.get("result"), Some(Variant::Int(5))),
            "value comes from the repo, not the same-named arg"
        );
        assert!(
            matches!(out.get("points"), Some(Variant::Int(999))),
            "the transient arg is left untouched"
        );
    }

    #[rstest]
    #[case::id_row_present(Some(7), 7)]
    #[case::only_provisional_row(None, 5)]
    #[tokio::test]
    async fn reads_viewer_id_row_before_provisional_row(
        #[case] id_value: Option<i64>,
        #[case] expected: i64,
    ) {
        let repo = Arc::new(MapUserGlobals::knowing(PlatformId::Twitch, "t-1"));
        if let Some(value) = id_value {
            seed(&repo, "twitch:t-1", value);
        }
        seed(&repo, "viewer", 5);
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());

        let (_, stack) = run(&runner, &get_config(), &ArgStack::new()).await;

        assert!(
            matches!(stack.expect("a stack").get("result"), Some(Variant::Int(v)) if *v == expected)
        );
    }

    #[tokio::test]
    async fn reading_viewer_rows_adopts_nothing() {
        let repo = Arc::new(MapUserGlobals::knowing(PlatformId::Twitch, "t-1"));
        seed(&repo, "viewer", 5);
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());

        run(&runner, &get_config(), &ArgStack::new()).await;

        assert!(repo.adoptions().is_empty());
    }
}

mod set_var {
    use super::*;

    #[tokio::test]
    async fn stores_under_broadcaster_user_name() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config(
            "viewer",
            "points",
            &[("value", Variant::String("42".to_owned()))],
        );
        let (outcome, _) = run(&runner, &config, &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Success));
        assert!(matches!(
            repo.stored("local", "viewer", "points"),
            Some(Variant::Int(42))
        ));
    }

    #[tokio::test]
    async fn stores_under_normalized_login() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = cfg(&[
            ("user_login", Variant::String("%user_login%".to_owned())),
            ("var_name", Variant::String("points".to_owned())),
            ("value", Variant::String("3".to_owned())),
        ]);
        let stack = ArgStack::new().set(
            "user_login".to_owned(),
            Variant::String("@Viewer ".to_owned()),
        );
        let (outcome, _) = run(&runner, &config, &stack).await;
        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert!(matches!(
            repo.stored("local", "viewer", "points"),
            Some(Variant::Int(3))
        ));
    }

    #[tokio::test]
    async fn value_round_trips_through_get_var() {
        let repo = Arc::new(MapUserGlobals::new());
        let globals: Arc<dyn GlobalsRepo> = Arc::new(EmptyGlobals);
        let setter = CoreUsersSetVarRunner::new(globals.clone(), repo.clone());
        let getter = CoreUsersGetVarRunner::new(globals, repo.clone());
        let set_cfg = var_config(
            "viewer",
            "points",
            &[("value", Variant::String("7".to_owned()))],
        );
        run(&setter, &set_cfg, &ArgStack::new()).await;
        let (outcome, stack) = run(&getter, &get_config(), &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Success));
        assert!(matches!(
            stack.unwrap().get("result"),
            Some(Variant::Int(7))
        ));
    }
}

mod increment_var {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn starts_missing_variable_at_amount() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config("viewer", "points", &[("amount", Variant::Int(5))]);
        let (outcome, _) = run(&runner, &config, &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Success));
        assert!(matches!(
            repo.stored("local", "viewer", "points"),
            Some(Variant::Int(5))
        ));
    }

    #[rstest]
    #[case::plain_sum(10, 5, 15)]
    #[case::saturates_at_max(i64::MAX, 1, i64::MAX)]
    #[case::saturates_at_min(i64::MIN, -1, i64::MIN)]
    #[tokio::test]
    async fn saturating_adds_to_existing_int(
        #[case] start: i64,
        #[case] amount: i64,
        #[case] expected: i64,
    ) {
        let repo = Arc::new(MapUserGlobals::seeded(
            "local",
            "viewer",
            "points",
            Variant::Int(start),
        ));
        let runner = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config("viewer", "points", &[("amount", Variant::Int(amount))]);

        let (outcome, _) = run(&runner, &config, &ArgStack::new()).await;

        assert!(matches!(outcome, SubActionOutcome::Success));
        assert!(
            matches!(repo.stored("local", "viewer", "points"), Some(Variant::Int(v)) if v == expected)
        );
    }

    #[tokio::test]
    async fn adds_to_existing_float() {
        let repo = Arc::new(MapUserGlobals::seeded(
            "local",
            "viewer",
            "ratio",
            Variant::float(1.5).unwrap(),
        ));
        let runner = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config("viewer", "ratio", &[("amount", Variant::Int(2))]);
        let (outcome, _) = run(&runner, &config, &ArgStack::new()).await;
        assert!(matches!(outcome, SubActionOutcome::Success));
        assert!(matches!(
            repo.stored("local", "viewer", "ratio"),
            Some(Variant::Float(f)) if (f - 3.5).abs() < 1e-12
        ));
    }

    #[tokio::test]
    async fn non_numeric_value_fails_unchanged() {
        let repo = Arc::new(MapUserGlobals::seeded(
            "local",
            "viewer",
            "name",
            Variant::String("alice".to_owned()),
        ));
        let runner = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config("viewer", "name", &[("amount", Variant::Int(1))]);
        let (outcome, _) = run(&runner, &config, &ArgStack::new()).await;
        match outcome {
            SubActionOutcome::Failed(msg) => {
                assert_eq!(msg.code_or_text(), "core.user_variable_not_numeric")
            }
            other => panic!("expected Failed, got {other:?}"),
        }
        assert!(matches!(
            repo.stored("local", "viewer", "name"),
            Some(Variant::String(s)) if s == "alice"
        ));
    }

    #[tokio::test]
    async fn carries_on_from_points_stored_under_login() {
        let backend = forge_storage_sqlite::test_support::sandboxed_backend().await;
        let user_globals = forge_storage::DataProvider::user_globals_repo(&*backend);
        user_globals
            .set(
                &UserGlobalKey::for_login("local", "alice", "points"),
                Variant::Int(10),
            )
            .await
            .expect("seed the pre-upgrade points");
        let runner = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), user_globals.clone());
        let stack = with_actor(
            ArgStack::new(),
            "user",
            &[("login", "alice"), ("platform", "twitch"), ("id", "t-1")],
        );

        let (outcome, _) = run(
            &runner,
            &var_config("%user_login%", "points", &[("amount", Variant::Int(1))]),
            &stack,
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert_eq!(
            user_globals
                .get(&UserGlobalKey::for_viewer(
                    "local",
                    PlatformId::Twitch,
                    "t-1",
                    "points"
                ))
                .await
                .expect("read the id key"),
            Some(Variant::Int(11))
        );
    }
}

mod no_user_in_scope {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::empty_stack(ArgStack::new())]
    #[case::blank_login(ArgStack::new().set("user_login".to_owned(), Variant::String(" ".to_owned())))]
    #[tokio::test]
    async fn step_fails_without_storage_access(
        #[values(UserStep::Get, UserStep::Set, UserStep::Increment)] step: UserStep,
        #[case] stack: ArgStack,
    ) {
        let repo = Arc::new(MapUserGlobals::new());
        let config = cfg(&[
            ("user_login", Variant::String("%user_login%".to_owned())),
            ("var_name", Variant::String("points".to_owned())),
            ("into_var", Variant::String("result".to_owned())),
            ("value", Variant::String("1".to_owned())),
            ("amount", Variant::Int(1)),
        ]);

        let (outcome, produced) = run(&*user_runner(step, repo.clone()), &config, &stack).await;

        assert!(
            matches!(outcome, SubActionOutcome::Failed(_)),
            "{outcome:?}"
        );
        assert!(produced.is_none());
        assert!(repo.get_keys.lock().unwrap().is_empty());
        assert!(repo.store.lock().unwrap().is_empty());
    }
}

mod context_actor {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn login_match_keys_by_platform_id_without_lookup() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            ArgStack::new(),
            "user",
            &[("login", "Alice"), ("platform", "twitch"), ("id", "t-1")],
        );

        let (outcome, _) = run(&runner, &set_points("%user_login%"), &stack).await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert!(repo.lookups().is_empty());
        assert!(matches!(
            repo.stored("local", "twitch:t-1", "points"),
            Some(Variant::Int(3))
        ));
    }

    #[tokio::test]
    async fn non_principal_role_login_match_supplies_viewer_id() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            with_actor(
                ArgStack::new(),
                "user",
                &[("login", "bob"), ("platform", "twitch"), ("id", "b-1")],
            ),
            "recipient",
            &[("login", "alice"), ("platform", "kick"), ("id", "k-1")],
        );

        run(&runner, &set_points("@Alice"), &stack).await;

        assert!(matches!(
            repo.stored("local", "kick:k-1", "points"),
            Some(Variant::Int(3))
        ));
    }

    #[rstest]
    #[case::no_id(&[("login", "alice"), ("platform", "twitch")], Some(PlatformId::Twitch))]
    #[case::blank_id(
        &[("login", "alice"), ("platform", "twitch"), ("id", "  ")],
        Some(PlatformId::Twitch)
    )]
    #[case::unknown_platform(&[("login", "alice"), ("platform", "trovo"), ("id", "t-1")], None)]
    #[tokio::test]
    async fn incomplete_identity_falls_back_to_viewer_lookup(
        #[case] slots: ActorSlots,
        #[case] hint: Option<PlatformId>,
    ) {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(ArgStack::new(), "user", slots);

        run(&runner, &set_points("alice"), &stack).await;

        assert_eq!(repo.lookups(), [("alice".to_owned(), hint)]);
    }

    #[tokio::test]
    async fn display_name_match_is_not_taken_as_viewer() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            ArgStack::new(),
            "user",
            &[("name", "Alice"), ("platform", "twitch"), ("id", "t-1")],
        );

        run(&runner, &set_points("alice"), &stack).await;

        assert!(repo.stored("local", "twitch:t-1", "points").is_none());
    }
}

mod viewer_lookup {
    use super::*;
    use rstest::rstest;

    #[tokio::test]
    async fn prefers_principal_platform() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            ArgStack::new(),
            "user",
            &[("login", "bob"), ("platform", "kick"), ("id", "b-1")],
        );

        run(&runner, &set_points("alice"), &stack).await;

        assert_eq!(
            repo.lookups(),
            [("alice".to_owned(), Some(PlatformId::Kick))]
        );
    }

    #[tokio::test]
    async fn miss_writes_under_login_without_adopting() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());

        run(&runner, &set_points("alice"), &ArgStack::new()).await;

        assert!(repo.adoptions().is_empty());
        assert!(matches!(
            repo.stored("local", "alice", "points"),
            Some(Variant::Int(3))
        ));
    }

    #[rstest]
    #[case::set(UserStep::Set)]
    #[case::increment(UserStep::Increment)]
    #[tokio::test]
    async fn hit_adopts_login_before_storage_access(#[case] step: UserStep) {
        let config = var_config(
            "alice",
            "points",
            &[
                ("value", Variant::String("3".to_owned())),
                ("amount", Variant::Int(1)),
            ],
        );
        let repo = Arc::new(MapUserGlobals::knowing(PlatformId::Kick, "k-1"));

        run(&*user_runner(step, repo.clone()), &config, &ArgStack::new()).await;

        assert_eq!(
            repo.adoptions(),
            [(PlatformId::Kick, "k-1".to_owned(), "alice".to_owned())]
        );
        assert_eq!(repo.calls()[..2], ["find_viewer", "adopt_login"]);
        assert!(repo.stored("local", "kick:k-1", "points").is_some());
    }

    fn lookup_failure() -> MapUserGlobals {
        MapUserGlobals {
            failing_lookup: true,
            ..MapUserGlobals::default()
        }
    }

    fn adoption_failure() -> MapUserGlobals {
        MapUserGlobals {
            failing_adoption: true,
            ..MapUserGlobals::knowing(PlatformId::Twitch, "t-1")
        }
    }

    #[rstest]
    #[case::get_on_lookup(UserStep::Get, lookup_failure())]
    #[case::set_on_lookup(UserStep::Set, lookup_failure())]
    #[case::increment_on_lookup(UserStep::Increment, lookup_failure())]
    #[case::set_on_adoption(UserStep::Set, adoption_failure())]
    #[case::increment_on_adoption(UserStep::Increment, adoption_failure())]
    #[tokio::test]
    async fn storage_error_fails_as_storage_failed_without_writing(
        #[case] step: UserStep,
        #[case] repo: MapUserGlobals,
    ) {
        let repo = Arc::new(repo);
        let config = cfg(&[
            ("user_login", Variant::String("alice".to_owned())),
            ("var_name", Variant::String("points".to_owned())),
            ("into_var", Variant::String("result".to_owned())),
            ("value", Variant::String("1".to_owned())),
            ("amount", Variant::Int(1)),
        ]);

        let (outcome, produced) =
            run(&*user_runner(step, repo.clone()), &config, &ArgStack::new()).await;

        assert!(
            matches!(&outcome, SubActionOutcome::Failed(msg) if msg.code_or_text() == "core.storage_failed"),
            "{outcome:?}"
        );
        assert!(produced.is_none());
        assert!(repo.store.lock().unwrap().is_empty());
    }
}

mod youtube_principal {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::by_user_name("%user_name%")]
    #[case::by_user_id("%user_id%")]
    #[tokio::test]
    async fn writes_under_channel_id_leaving_same_named_rows(#[case] login_template: &str) {
        let repo = Arc::new(MapUserGlobals::knowing(PlatformId::Twitch, "t-9"));
        seed(&repo, "twitch:t-9", 100);
        seed(&repo, "bigdonor", 50);
        let set = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let increment = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), repo.clone());

        let (set_outcome, _) = run(&set, &set_points(login_template), &youtube_stack()).await;
        let (incr_outcome, _) = run(
            &increment,
            &var_config(login_template, "points", &[("amount", Variant::Int(2))]),
            &youtube_stack(),
        )
        .await;

        assert!(
            matches!(set_outcome, SubActionOutcome::Success),
            "{set_outcome:?}"
        );
        assert!(
            matches!(incr_outcome, SubActionOutcome::Success),
            "{incr_outcome:?}"
        );
        assert!(matches!(
            repo.stored("local", "youtube:UCbig1", "points"),
            Some(Variant::Int(5))
        ));
        assert!(matches!(
            repo.stored("local", "twitch:t-9", "points"),
            Some(Variant::Int(100))
        ));
        assert!(matches!(
            repo.stored("local", "bigdonor", "points"),
            Some(Variant::Int(50))
        ));
        assert!(repo.lookups().is_empty());
    }

    #[tokio::test]
    async fn get_var_without_value_returns_default_ignoring_provisional_rows() {
        let repo = Arc::new(MapUserGlobals::new());
        seed(&repo, "bigdonor", 50);
        let runner = CoreUsersGetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let config = var_config(
            "%user_name%",
            "points",
            &[
                ("into_var", Variant::String("result".to_owned())),
                ("default_value", Variant::String("0".to_owned())),
            ],
        );

        let (outcome, stack) = run(&runner, &config, &youtube_stack()).await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert!(matches!(
            stack.expect("a stack").get("result"),
            Some(Variant::Int(0))
        ));
        assert_eq!(
            repo.last_get(),
            (
                "local".to_owned(),
                "youtube:UCbig1".to_owned(),
                "points".to_owned()
            )
        );
    }

    #[rstest]
    #[case::get(UserStep::Get)]
    #[case::set(UserStep::Set)]
    #[case::increment(UserStep::Increment)]
    #[tokio::test]
    async fn targeting_another_viewer_fails_as_not_identifiable_without_storage(
        #[case] step: UserStep,
    ) {
        let repo = Arc::new(MapUserGlobals::knowing(PlatformId::Twitch, "t-9"));
        seed(&repo, "someoneelse", 7);
        let config = var_config(
            "SomeoneElse",
            "points",
            &[
                ("into_var", Variant::String("result".to_owned())),
                ("value", Variant::String("3".to_owned())),
                ("amount", Variant::Int(1)),
            ],
        );

        let (outcome, produced) =
            run(&*user_runner(step, repo.clone()), &config, &youtube_stack()).await;

        assert_not_identifiable(outcome, "someoneelse");
        assert!(produced.is_none());
        assert!(repo.get_keys.lock().unwrap().is_empty());
        assert!(repo.lookups().is_empty());
        assert!(repo.adoptions().is_empty());
        assert_eq!(repo.store.lock().unwrap().len(), 1);
        assert!(matches!(
            repo.stored("local", "someoneelse", "points"),
            Some(Variant::Int(7))
        ));
    }

    #[tokio::test]
    async fn leaves_same_named_provisional_row_untouched_in_real_storage() {
        let backend = forge_storage_sqlite::test_support::sandboxed_backend().await;
        let user_globals = forge_storage::DataProvider::user_globals_repo(&*backend);
        let provisional = UserGlobalKey::for_login("local", "bigdonor", "points");
        user_globals
            .set(&provisional, Variant::Int(50))
            .await
            .expect("seed the provisional row");
        let runner = CoreUsersIncrementVarRunner::new(Arc::new(EmptyGlobals), user_globals.clone());

        let (outcome, _) = run(
            &runner,
            &var_config("%user_name%", "points", &[("amount", Variant::Int(1))]),
            &youtube_stack(),
        )
        .await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert_eq!(
            user_globals.get(&provisional).await.expect("read"),
            Some(Variant::Int(50))
        );
        assert_eq!(
            user_globals
                .get(&UserGlobalKey::for_viewer(
                    "local",
                    PlatformId::YouTube,
                    "UCbig1",
                    "points"
                ))
                .await
                .expect("read the id key"),
            Some(Variant::Int(1))
        );
    }
}

mod youtube_recipient {
    use super::*;

    #[tokio::test]
    async fn keys_by_its_own_id() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            with_actor(
                ArgStack::new(),
                "user",
                &[("name", "Bob"), ("platform", "youtube"), ("id", "UCbob")],
            ),
            "recipient",
            &[
                ("name", "Lucky"),
                ("platform", "youtube"),
                ("id", "UClucky"),
            ],
        );

        let (outcome, _) = run(&runner, &set_points("%recipient_name%"), &stack).await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert!(matches!(
            repo.stored("local", "youtube:UClucky", "points"),
            Some(Variant::Int(3))
        ));
        assert!(repo.lookups().is_empty());
    }

    #[tokio::test]
    async fn name_shared_by_two_channels_is_not_identifiable() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            gifter_and_recipient_named_lucky("UCone", "UCtwo"),
            "user",
            &[("name", "Host"), ("platform", "youtube"), ("id", "UChost")],
        );

        let (outcome, _) = run(&runner, &set_points("%recipient_name%"), &stack).await;

        assert_not_identifiable(outcome, "lucky");
        assert!(repo.store.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn name_shared_by_one_channel_resolves_to_it() {
        let repo = Arc::new(MapUserGlobals::new());
        let runner = CoreUsersSetVarRunner::new(Arc::new(EmptyGlobals), repo.clone());
        let stack = with_actor(
            gifter_and_recipient_named_lucky("UCone", "UCone"),
            "user",
            &[("name", "Lucky"), ("platform", "youtube"), ("id", "UCone")],
        );

        let (outcome, _) = run(&runner, &set_points("%recipient_name%"), &stack).await;

        assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
        assert!(matches!(
            repo.stored("local", "youtube:UCone", "points"),
            Some(Variant::Int(3))
        ));
    }
}
