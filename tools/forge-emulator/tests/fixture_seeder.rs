use forge_overlay::OVERLAY_SEND_KIND_ID;
use forge_overlay::kinds::alert;
use forge_platform_twitch::vocabulary::trigger_ids::SUPPORT_SUBSCRIBER;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use forge_emulator::EmulatorError;
use forge_emulator::fixture::{
    ChatCommand, DATA_DIR_VARIABLE, EventTrigger, Fixture, KEY_FILE_VARIABLE, QueueFixture,
    SeedReport, TwitchAccount, seed,
};
use forge_events::{Event, EventSource};
use forge_platform_twitch::TwitchCredentialsManager;
use forge_registry::TriggerRegistry;
use forge_server::{ServerSettings, settings as server_settings};
use forge_storage::{CredentialId, DataProvider, SERVER_BEARER_CREDENTIAL_ID};
use forge_storage_sqlite::SqliteBackend;
use forge_storage_sqlite::test_support::open_existing;
use forge_types::{Action, ActionId, TriggerInstance};
use forge_types::{SubActionStep, Variant};
use rstest::rstest;
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;

use crate::support;
use support::{EMULATOR, endpoints_from};

async fn seed_fresh(fixture: &Fixture) -> (TempDir, SeedReport) {
    let dir = tempfile::tempdir().unwrap();
    let report = seed(Path::new(EMULATOR), dir.path(), fixture)
        .await
        .unwrap();
    (dir, report)
}

async fn stored_bearer_token(backend: &SqliteBackend) -> Option<String> {
    backend
        .credentials_repo()
        .load(&CredentialId::new(SERVER_BEARER_CREDENTIAL_ID))
        .await
        .unwrap()
}

async fn seed_and_reopen(
    fixture: &Fixture,
    integration: &forge_types::IntegrationId,
) -> (TempDir, Arc<SqliteBackend>, bool) {
    let (dir, _) = seed_fresh(fixture).await;
    let backend = Arc::new(open_existing(dir.path()).await);
    let configured =
        forge_storage::has_credentials_for(backend.credentials_repo().as_ref(), integration)
            .await
            .unwrap();
    (dir, backend, configured)
}

fn expected_token(token_expired: bool, refreshed: String, seeded: &str) -> String {
    if token_expired {
        refreshed
    } else {
        seeded.to_owned()
    }
}

async fn stored_action(dir: &TempDir, id: ActionId) -> Action {
    let backend = open_existing(dir.path()).await;
    let action = backend
        .action_repo()
        .get(id)
        .await
        .unwrap()
        .expect("action is stored");
    backend.shutdown().await;
    action
}

async fn linked_trigger(dir: &TempDir, action: ActionId) -> TriggerInstance {
    let backend = open_existing(dir.path()).await;
    let linked = backend
        .trigger_instance_repo()
        .list_for_action(action)
        .await
        .unwrap();
    backend.shutdown().await;
    let [instance] = linked.as_slice() else {
        panic!("expected exactly one linked trigger, got {linked:?}");
    };
    instance.clone()
}

fn log_step(message: &str) -> SubActionStep {
    SubActionStep {
        kind_id: "core.log.write".to_owned(),
        config: BTreeMap::from([("message".to_owned(), Variant::String(message.to_owned()))]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

mod server {
    use super::*;

    async fn seeded_server() -> (ServerSettings, Vec<String>, SeedReport) {
        let (dir, report) = seed_fresh(&Fixture::default()).await;
        let backend = open_existing(dir.path()).await;
        let loaded = ServerSettings::load(backend.settings_repo().as_ref())
            .await
            .unwrap();
        let stored = backend
            .stored_setting_rows()
            .await
            .unwrap()
            .into_iter()
            .map(|row| row.key)
            .collect();
        backend.shutdown().await;
        (loaded, stored, report)
    }

    #[tokio::test]
    async fn is_enabled() {
        let (loaded, _, _) = seeded_server().await;
        assert!(loaded.enabled);
    }

    #[tokio::test]
    async fn listens_on_reported_loopback_port() {
        let (loaded, _, report) = seeded_server().await;
        assert_eq!(
            (loaded.bind_address.as_str(), loaded.port),
            ("127.0.0.1", report.server.port)
        );
    }

    #[rstest]
    #[case::enabled(server_settings::ENABLED.name())]
    #[case::bind_address(server_settings::BIND_ADDRESS.name())]
    #[case::port(server_settings::PORT.name())]
    #[tokio::test]
    async fn stores_setting_explicitly(#[case] key: &str) {
        let (_, stored, _) = seeded_server().await;
        assert!(
            stored.iter().any(|row| row == key),
            "{key} rides on forge's default instead of the fixture"
        );
    }

    #[tokio::test]
    async fn stores_reported_bearer_token() {
        let (dir, report) = seed_fresh(&Fixture::default()).await;
        let backend = open_existing(dir.path()).await;
        let stored = stored_bearer_token(&backend).await;
        backend.shutdown().await;

        assert_eq!(stored, Some(report.server.bearer_token));
    }
}

mod twitch {
    use super::*;

    fn fixture_account() -> TwitchAccount {
        TwitchAccount {
            user_id: "4242".to_owned(),
            login: "fixture_login".to_owned(),
            access_token: "fixture-access-token".to_owned(),
            ..TwitchAccount::default()
        }
    }

    async fn seeded_account() -> (
        forge_platform_twitch::credentials::StoredCredential,
        SeedReport,
    ) {
        let fixture = Fixture {
            twitch: Some(fixture_account()),
            ..Fixture::default()
        };
        let (dir, report) = seed_fresh(&fixture).await;
        let backend = open_existing(dir.path()).await;
        let stored = forge_platform_twitch::credentials::load(backend.credentials_repo().as_ref())
            .await
            .unwrap()
            .expect("twitch credential is stored");
        backend.shutdown().await;
        (stored, report)
    }

    #[tokio::test]
    async fn loads_fixture_identity() {
        let (stored, _) = seeded_account().await;
        let account = fixture_account();
        assert_eq!(
            (
                stored.access_token.expose(),
                stored.user_id.as_str(),
                stored.login.as_str()
            ),
            (
                account.access_token.as_str(),
                account.user_id.as_str(),
                account.login.as_str()
            )
        );
    }

    #[tokio::test]
    async fn stores_no_refresh_token() {
        let (stored, _) = seeded_account().await;
        assert!(
            stored.refresh_token.is_none(),
            "a refresh token lets forge call the real token endpoint"
        );
    }

    #[tokio::test]
    async fn reports_fixture_client_id() {
        let (_, report) = seeded_account().await;
        let seeded = report.twitch.expect("report names the twitch account");
        assert_eq!(seeded.client_id, fixture_account().client_id);
    }

    #[tokio::test]
    async fn serves_access_token_without_refresh() {
        let (dir, report) = seed_fresh(&Fixture::chat_command_mvp()).await;
        let backend = Arc::new(open_existing(dir.path()).await);
        let client_id = report.twitch.expect("mvp fixture seeds twitch").client_id;
        let unroutable_oauth = forge_platform_core::PlatformEndpoints::resolve(
            &forge_emulator::endpoint_surfaces(),
            |variable| {
                (variable == forge_platform_twitch::endpoint_surfaces::TWITCH_OAUTH.env_var())
                    .then(|| std::ffi::OsString::from("http://127.0.0.1:9/oauth2"))
            },
        )
        .unwrap();
        let oauth = forge_platform_twitch::TwitchOAuthClient::new(
            forge_platform_twitch::twitch_oauth_gateway(
                &unroutable_oauth,
                Arc::new(forge_net::TokenBucketRateLimiter::new(
                    forge_platform_twitch::TWITCH_OAUTH_BUDGET_CAPACITY,
                    forge_platform_twitch::TWITCH_OAUTH_BUDGET_WINDOW,
                )),
            )
            .unwrap(),
            client_id,
        );
        let manager = TwitchCredentialsManager::new(oauth, backend.credentials_repo());
        let served = manager.get_valid_access_token().await;
        backend.shutdown().await;

        let token =
            served.expect("a token inside the refresh buffer would demand re-authorization");
        assert_eq!(token.expose(), TwitchAccount::default().access_token);
    }

    #[tokio::test]
    async fn server_only_fixture_stores_no_credential() {
        let (dir, report) = seed_fresh(&Fixture::default()).await;
        let backend = open_existing(dir.path()).await;
        let stored = forge_platform_twitch::credentials::load(backend.credentials_repo().as_ref())
            .await
            .unwrap();
        backend.shutdown().await;

        assert!(stored.is_none());
        assert!(report.twitch.is_none());
    }
}

mod chat_command {
    use super::*;

    fn pong_steps() -> Vec<SubActionStep> {
        vec![log_step("pong"), log_step("second")]
    }

    async fn seeded_ping() -> Action {
        let fixture = Fixture {
            chat_commands: vec![ChatCommand {
                phrase: "!ping".to_owned(),
                action_name: "Ping".to_owned(),
                steps: pong_steps(),
                queue: None,
            }],
            ..Fixture::default()
        };
        let (dir, report) = seed_fresh(&fixture).await;
        stored_action(&dir, report.chat_commands[0].action_id).await
    }

    #[tokio::test]
    async fn action_is_enabled() {
        let action = seeded_ping().await;
        assert_eq!((action.name.as_str(), action.enabled), ("Ping", true));
    }

    #[tokio::test]
    async fn action_uses_default_queue() {
        let fixture = Fixture {
            chat_commands: vec![ChatCommand {
                phrase: "!ping".to_owned(),
                action_name: "Ping".to_owned(),
                steps: pong_steps(),
                queue: None,
            }],
            ..Fixture::default()
        };
        let (dir, report) = seed_fresh(&fixture).await;
        let backend = open_existing(dir.path()).await;
        let default_queue = backend
            .queue_repo()
            .get_by_name("Default")
            .await
            .unwrap()
            .expect("migrations create the Default queue");
        backend.shutdown().await;

        let action = stored_action(&dir, report.chat_commands[0].action_id).await;
        assert_eq!(action.queue_id, default_queue.id);
    }

    #[tokio::test]
    async fn action_keeps_steps() {
        let action = seeded_ping().await;
        assert_eq!(action.sub_actions, pong_steps());
    }

    #[tokio::test]
    async fn links_trigger_to_action() {
        let (dir, report) = seed_fresh(&Fixture::chat_command_mvp()).await;
        let seeded = &report.chat_commands[0];

        let instance = linked_trigger(&dir, seeded.action_id).await;

        assert_eq!(
            (instance.id, instance.enabled),
            (seeded.trigger_instance_id, true)
        );
    }

    #[tokio::test]
    async fn trigger_matches_phrase_with_arguments() {
        let (dir, report) = seed_fresh(&Fixture::chat_command_mvp()).await;
        let instance = linked_trigger(&dir, report.chat_commands[0].action_id).await;

        let mut registry = TriggerRegistry::new();
        forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
        let descriptor = registry
            .get(&instance.kind_id)
            .unwrap_or_else(|| panic!("forge registers no trigger kind `{}`", instance.kind_id));
        let chat = Event::new(
            EventSource::Twitch,
            "chat.message",
            serde_json::json!({ "message": "!PING with arguments" }),
        );
        assert!(descriptor.matches_trigger(&instance.overrides, &chat));
    }
}

mod queue {
    use super::*;

    async fn queue_of_alert_action() -> forge_types::Queue {
        let mut trigger = subscriber_trigger(Vec::new());
        trigger.queue = Some("Alerts".to_owned());
        let fixture = Fixture {
            queues: vec![QueueFixture {
                name: "Alerts".to_owned(),
                concurrency: 1,
            }],
            event_triggers: vec![trigger],
            ..Fixture::default()
        };
        let (dir, report) = seed_fresh(&fixture).await;
        let action = stored_action(&dir, report.event_triggers[0].action_id).await;
        let backend = open_existing(dir.path()).await;
        let queue = backend
            .queue_repo()
            .get(action.queue_id)
            .await
            .unwrap()
            .expect("the action's queue is stored");
        backend.shutdown().await;
        queue
    }

    #[tokio::test]
    async fn stores_action_on_fixture_queue() {
        assert_eq!(queue_of_alert_action().await.name, "Alerts");
    }

    #[tokio::test]
    async fn keeps_declared_concurrency() {
        assert_eq!(queue_of_alert_action().await.concurrency.get(), 1);
    }
}

mod reseed {
    use super::*;

    #[tokio::test]
    async fn is_refused() {
        let (dir, _) = seed_fresh(&Fixture::default()).await;

        let second = seed(Path::new(EMULATOR), dir.path(), &Fixture::default()).await;

        assert!(
            matches!(second, Err(EmulatorError::DataDirNotEmpty { .. })),
            "got {second:?}"
        );
    }

    #[tokio::test]
    async fn keeps_first_seed() {
        let (dir, first) = seed_fresh(&Fixture::default()).await;
        let second = seed(Path::new(EMULATOR), dir.path(), &Fixture::default()).await;
        assert!(second.is_err(), "the second seed must be refused");

        let backend = open_existing(dir.path()).await;
        let stored = stored_bearer_token(&backend).await;
        backend.shutdown().await;
        assert_eq!(stored, Some(first.server.bearer_token));
    }
}

mod seed {
    use super::*;

    #[tokio::test]
    async fn closes_database_before_returning() {
        let (dir, _report) = seed_fresh(&Fixture::chat_command_mvp()).await;
        let leftovers: Vec<PathBuf> = entries(dir.path())
            .into_iter()
            .filter(|path| {
                let name = path.file_name().unwrap().to_string_lossy();
                name.ends_with("-wal") || name.ends_with("-shm")
            })
            .collect();
        assert!(leftovers.is_empty(), "open database files: {leftovers:?}");
    }
}

enum Refusal {
    DataDirUnset,
    NonEmptyDir,
    KeyFileOverride,
    GarbageFixture,
    EmptyPhrase,
}

mod process {
    use super::*;

    #[rstest]
    #[case::data_dir_unset(Refusal::DataDirUnset)]
    #[case::non_empty_data_dir(Refusal::NonEmptyDir)]
    #[case::key_file_override(Refusal::KeyFileOverride)]
    #[case::garbage_fixture(Refusal::GarbageFixture)]
    #[case::empty_phrase(Refusal::EmptyPhrase)]
    #[tokio::test]
    async fn refuses_environment(#[case] case: Refusal) {
        let valid = serde_json::to_vec(&Fixture::chat_command_mvp()).unwrap();
        let empty_phrase = serde_json::to_vec(&Fixture {
            chat_commands: vec![ChatCommand {
                phrase: String::new(),
                action_name: "Silent".to_owned(),
                steps: Vec::new(),
                queue: None,
            }],
            ..Fixture::default()
        })
        .unwrap();
        let data_dir = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let mut command = tokio::process::Command::new(EMULATOR);
        command
            .arg("seed")
            .env("HOME", home.path())
            .env("XDG_DATA_HOME", home.path())
            .env("APPDATA", home.path())
            .env(DATA_DIR_VARIABLE, data_dir.path())
            .env_remove(KEY_FILE_VARIABLE)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut input = valid.as_slice();
        let mut expected_entries = 0;
        let key_file = home.path().join("elsewhere-credentials-key");
        match case {
            Refusal::DataDirUnset => {
                command.env_remove(DATA_DIR_VARIABLE);
            }
            Refusal::NonEmptyDir => {
                std::fs::write(data_dir.path().join("stray"), b"").unwrap();
                expected_entries = 1;
            }
            Refusal::KeyFileOverride => {
                command.env(KEY_FILE_VARIABLE, &key_file);
            }
            Refusal::GarbageFixture => input = b"{ not json",
            Refusal::EmptyPhrase => input = empty_phrase.as_slice(),
        }

        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input).await.unwrap();
        drop(stdin);
        let output = child.wait_with_output().await.unwrap();

        assert!(!output.status.success(), "seeder exited successfully");
        assert!(
            !String::from_utf8_lossy(&output.stdout).contains("bearer_token"),
            "a refused seed printed a report"
        );
        assert_eq!(
            entries(data_dir.path()).len(),
            expected_entries,
            "fixture directory was written"
        );
        assert!(
            entries(home.path()).is_empty(),
            "something was written under the user's data directory"
        );
    }
}

fn overlay_send_step(target: &str, headline: &str) -> SubActionStep {
    SubActionStep {
        kind_id: OVERLAY_SEND_KIND_ID.to_owned(),
        config: BTreeMap::from([
            ("overlay_id".to_owned(), Variant::String(target.to_owned())),
            ("headline".to_owned(), Variant::String(headline.to_owned())),
        ]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn alert_fixture() -> Fixture {
    Fixture {
        overlays: vec![forge_emulator::fixture::OverlayFixture {
            display_name: "Alert Box".to_owned(),
            kind_id: alert::KIND_ID.to_owned(),
            config: BTreeMap::from([(
                "headline".to_owned(),
                Variant::String("stored headline".to_owned()),
            )]),
        }],
        chat_commands: vec![ChatCommand {
            phrase: "!alert".to_owned(),
            action_name: "Raise Alert".to_owned(),
            steps: vec![overlay_send_step(
                "Alert Box",
                "%user_login% raised an alert",
            )],
            queue: None,
        }],
        ..Fixture::default()
    }
}

fn subscriber_trigger(steps: Vec<SubActionStep>) -> EventTrigger {
    EventTrigger {
        trigger_kind: SUPPORT_SUBSCRIBER.to_owned(),
        action_name: "Announce Subscriber".to_owned(),
        config: BTreeMap::from([("tier".to_owned(), Variant::String("1000".to_owned()))]),
        steps,
        queue: None,
    }
}

fn go_live_webhook(url: &str) -> Fixture {
    Fixture {
        discord_webhooks: vec![forge_emulator::fixture::DiscordWebhook {
            name: "go-live".to_owned(),
            url: url.to_owned(),
        }],
        ..Fixture::default()
    }
}

fn obs_connection(port: u16) -> Fixture {
    Fixture {
        obs: Some(forge_emulator::fixture::ObsConnection {
            password: "obs-seed-secret".to_owned(),
            port,
        }),
        ..Fixture::default()
    }
}

fn vtube_connection(port: u16) -> Fixture {
    Fixture {
        vtube: Some(forge_emulator::fixture::VTubeConnection {
            token: "vtube-seed-token".to_owned(),
            port,
        }),
        ..Fixture::default()
    }
}

mod overlay {
    use super::*;

    async fn seeded_alert_box() -> (forge_storage::OverlayDefinition, String) {
        let (dir, report) = seed_fresh(&alert_fixture()).await;
        let seeded = report.overlays[0].clone();
        let backend = open_existing(dir.path()).await;
        let stored = backend
            .overlay_repo()
            .get(&forge_storage::OverlayId::new(&seeded.id))
            .await
            .unwrap()
            .expect("the overlay row is stored");
        backend.shutdown().await;
        (stored, seeded.display_name)
    }

    #[tokio::test]
    async fn is_enabled() {
        let (stored, _) = seeded_alert_box().await;
        assert!(
            stored.enabled,
            "a disabled overlay refuses its own page credential, so nothing could connect"
        );
    }

    #[tokio::test]
    async fn stores_fixture_config_under_minted_id() {
        let (stored, display_name) = seeded_alert_box().await;
        assert_eq!(
            (
                display_name.as_str(),
                stored.kind_id.as_str(),
                stored.config.get("headline")
            ),
            (
                "Alert Box",
                alert::KIND_ID,
                Some(&Variant::String("stored headline".to_owned()))
            )
        );
    }

    #[tokio::test]
    async fn reports_stored_page_credential() {
        let (dir, report) = seed_fresh(&alert_fixture()).await;
        let seeded = &report.overlays[0];
        let backend = open_existing(dir.path()).await;
        let found = backend
            .overlay_repo()
            .get_by_credential(&forge_types::OverlayCredential::new(&seeded.credential))
            .await
            .unwrap()
            .expect("forge resolves a page by the credential the report carries");
        backend.shutdown().await;

        assert_eq!(found.id.as_str(), seeded.id);
    }

    #[tokio::test]
    async fn refuses_unknown_kind() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = Fixture {
            overlays: vec![forge_emulator::fixture::OverlayFixture {
                display_name: "Alert Box".to_owned(),
                kind_id: "vendor.unshipped".to_owned(),
                config: BTreeMap::new(),
            }],
            ..Fixture::default()
        };

        let refusal = seed(Path::new(EMULATOR), dir.path(), &fixture).await;

        assert!(
            matches!(&refusal, Err(EmulatorError::SeederProcess { reason }) if reason.contains("vendor.unshipped")),
            "got {refusal:?}"
        );
    }
}

mod overlay_send {
    use super::*;

    #[derive(Clone, Copy)]
    enum Sender {
        ChatCommand,
        EventTrigger,
    }

    impl Sender {
        fn fixture(self) -> Fixture {
            match self {
                Sender::ChatCommand => alert_fixture(),
                Sender::EventTrigger => Fixture {
                    overlays: alert_fixture().overlays,
                    event_triggers: vec![subscriber_trigger(vec![overlay_send_step(
                        "Alert Box",
                        "%user_name% just subscribed",
                    )])],
                    ..Fixture::default()
                },
            }
        }

        fn action_id(self, report: &SeedReport) -> ActionId {
            match self {
                Sender::ChatCommand => report.chat_commands[0].action_id,
                Sender::EventTrigger => report.event_triggers[0].action_id,
            }
        }
    }

    #[rstest]
    #[case::chat_command(Sender::ChatCommand)]
    #[case::event_trigger(Sender::EventTrigger)]
    #[tokio::test]
    async fn targets_minted_identity(#[case] sender: Sender) {
        let (dir, report) = seed_fresh(&sender.fixture()).await;
        let seeded = report.overlays[0].clone();
        assert_ne!(
            seeded.id, seeded.display_name,
            "this assertion is only meaningful while the two differ"
        );

        let action = stored_action(&dir, sender.action_id(&report)).await;

        assert_eq!(
            action.sub_actions[0].config.get("overlay_id"),
            Some(&Variant::String(seeded.id)),
            "forge answers to the minted slug; a display name would leave the step addressing nothing"
        );
    }

    #[tokio::test]
    async fn leaves_other_config_untouched() {
        let (dir, report) = seed_fresh(&alert_fixture()).await;

        let action = stored_action(&dir, report.chat_commands[0].action_id).await;

        assert_eq!(
            action.sub_actions[0].config.get("headline"),
            Some(&Variant::String("%user_login% raised an alert".to_owned()))
        );
    }
}

mod event_trigger {
    use super::*;

    async fn seeded_subscriber_trigger() -> (TriggerInstance, forge_types::TriggerInstanceId) {
        let fixture = Fixture {
            event_triggers: vec![subscriber_trigger(vec![log_step("a sub")])],
            ..Fixture::default()
        };
        let (dir, report) = seed_fresh(&fixture).await;
        let seeded = &report.event_triggers[0];
        (
            linked_trigger(&dir, seeded.action_id).await,
            seeded.trigger_instance_id,
        )
    }

    #[tokio::test]
    async fn uses_named_descriptor() {
        let (instance, _) = seeded_subscriber_trigger().await;
        let mut registry = TriggerRegistry::new();
        forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
        assert!(
            registry.get(&instance.kind_id).is_some(),
            "`{}` is no trigger descriptor id; trigger_instances never store event kinds",
            instance.kind_id
        );
    }

    #[tokio::test]
    async fn carries_config() {
        let (instance, _) = seeded_subscriber_trigger().await;
        assert_eq!(
            instance.overrides.get("tier"),
            Some(&Variant::String("1000".to_owned()))
        );
    }

    #[tokio::test]
    async fn is_bound_to_action() {
        let (instance, reported) = seeded_subscriber_trigger().await;
        assert_eq!((instance.id, instance.enabled), (reported, true));
    }
}

mod discord {
    use super::*;

    const GO_LIVE_URL: &str =
        "https://discord.com/api/webhooks/1300000000000000001/fake-discord-token-0";

    async fn seeded_discord() -> (
        Arc<SqliteBackend>,
        Arc<forge_discord::DiscordClient>,
        TempDir,
    ) {
        let (dir, _) = seed_fresh(&go_live_webhook(GO_LIVE_URL)).await;
        let backend = Arc::new(open_existing(dir.path()).await);
        let client = forge_discord::DiscordClient::new(
            forge_platform_core::PlatformEndpoints::default()
                .base_url(forge_discord::endpoint_surfaces::DISCORD_API),
            Arc::new(forge_events::test_support::NullPublisher),
            backend.credentials_repo(),
        )
        .unwrap();
        (backend, client, dir)
    }

    #[tokio::test]
    async fn lists_seeded_webhook() {
        let (backend, client, _dir) = seeded_discord().await;
        let names = client.list_webhooks().await.unwrap();
        backend.shutdown().await;
        assert_eq!(names, ["go-live"]);
    }

    #[tokio::test]
    async fn loads_seeded_webhook() {
        let (backend, client, _dir) = seeded_discord().await;
        let stored = client.webhook_url("go-live").await.unwrap();
        backend.shutdown().await;
        assert_eq!(stored, GO_LIVE_URL);
    }

    #[tokio::test]
    async fn refuses_webhook_without_address() {
        let dir = tempfile::tempdir().unwrap();

        let refused = seed(Path::new(EMULATOR), dir.path(), &go_live_webhook("  ")).await;

        assert!(
            matches!(&refused, Err(EmulatorError::SeederProcess { reason }) if reason.contains("has no address")),
            "{refused:?}"
        );
    }
}

mod obs {
    use super::*;

    #[tokio::test]
    async fn stores_connection_forge_dials() {
        let (dir, _) = seed_fresh(&obs_connection(4455)).await;
        let backend = open_existing(dir.path()).await;

        let configured = forge_storage::has_credentials_for(
            backend.credentials_repo().as_ref(),
            &forge_obs::OBS_INTEGRATION.id,
        )
        .await;
        let stored = forge_obs::credentials::load(backend.credentials_repo().as_ref())
            .await
            .unwrap()
            .unwrap();
        backend.shutdown().await;

        assert_eq!(
            (
                configured.unwrap(),
                stored.url().as_str(),
                stored
                    .password
                    .as_ref()
                    .map_or("", forge_types::Secret::expose)
            ),
            (true, "ws://127.0.0.1:4455", "obs-seed-secret")
        );
    }
}

mod vtube {
    use super::*;

    #[tokio::test]
    async fn stores_connection_forge_dials() {
        let (dir, _) = seed_fresh(&vtube_connection(8123)).await;
        let backend = open_existing(dir.path()).await;

        let configured = forge_storage::has_credentials_for(
            backend.credentials_repo().as_ref(),
            &forge_vtube::VTUBE_INTEGRATION.id,
        )
        .await;
        let stored = forge_vtube::credentials::load(backend.credentials_repo().as_ref())
            .await
            .unwrap()
            .unwrap();
        backend.shutdown().await;

        assert_eq!(
            (
                configured.unwrap(),
                stored.host.as_str(),
                stored.port,
                stored.token.expose()
            ),
            (true, "127.0.0.1", 8123, "vtube-seed-token")
        );
    }
}

mod connection {
    use super::*;

    #[rstest]
    #[case::obs(obs_connection(0))]
    #[case::vtube(vtube_connection(0))]
    #[tokio::test]
    async fn refuses_without_port(#[case] fixture: Fixture) {
        let dir = tempfile::tempdir().unwrap();

        let refused = seed(Path::new(EMULATOR), dir.path(), &fixture).await;

        assert!(
            matches!(&refused, Err(EmulatorError::SeederProcess { reason }) if reason.contains("has no port")),
            "{refused:?}"
        );
    }
}

mod kick {
    use super::*;

    #[rstest]
    #[case::fresh(false)]
    #[case::expired(true)]
    #[tokio::test]
    async fn serves_token_refreshing_only_when_expired(#[case] token_expired: bool) {
        {
            let account = forge_emulator::fixture::KickAccount {
                token_expired,
                ..forge_emulator::fixture::KickAccount::default()
            };
            let fake = forge_emulator::fakes::kick::FakeKick::start(
                forge_emulator::fakes::kick::FakeKickConfig::for_account(
                    &account,
                    &forge_emulator::fakes::kick::FakeKickSetup::default(),
                ),
            )
            .await
            .unwrap();
            let overrides = fake.endpoint_overrides();
            let endpoints = endpoints_from(&overrides);
            let (_dir, backend, configured) = seed_and_reopen(
                &Fixture {
                    kick: Some(account.clone()),
                    ..Fixture::default()
                },
                &forge_platform_kick::KICK_INTEGRATION.id,
            )
            .await;
            let oauth = forge_platform_kick::KickOAuthClient::new(
                &endpoints,
                forge_platform_kick::kick_oauth_gateway(
                    &endpoints,
                    Arc::new(forge_net::TokenBucketRateLimiter::new(
                        forge_platform_kick::KICK_OAUTH_BUDGET_CAPACITY,
                        forge_platform_kick::KICK_OAUTH_BUDGET_WINDOW,
                    )),
                )
                .unwrap(),
                account.client_id.clone(),
                forge_types::Secret::new(account.client_secret.clone()),
            );
            let api = forge_platform_kick::kick_api_gateway(
                &endpoints,
                Arc::new(forge_net::TokenBucketRateLimiter::new(
                    forge_platform_kick::KICK_API_BUDGET_CAPACITY,
                    forge_platform_kick::KICK_API_BUDGET_WINDOW,
                )),
                Arc::new(forge_events::test_support::NullPublisher),
            )
            .unwrap();
            let manager = forge_platform_kick::KickCredentialsManager::new(
                backend.credentials_repo(),
                oauth,
                api,
            );
            let served = manager.get_valid_access_token().await.unwrap();
            let user_id = manager.user_id().await.unwrap();
            backend.shutdown().await;

            let expected_token =
                expected_token(token_expired, fake.access_token(), &account.access_token);
            assert_eq!(
                (configured, served, user_id),
                (true, expected_token, account.user_id),
            );
        }
    }
}

mod youtube {
    use super::*;

    #[rstest]
    #[case::fresh(false)]
    #[case::expired(true)]
    #[tokio::test]
    async fn serves_token_refreshing_only_when_expired(#[case] token_expired: bool) {
        {
            let account = forge_emulator::fixture::YouTubeAccount {
                token_expired,
                ..forge_emulator::fixture::YouTubeAccount::default()
            };
            let fake = forge_emulator::fakes::youtube::FakeYouTube::start(
                forge_emulator::fakes::youtube::FakeYouTubeConfig::for_account(
                    &account,
                    &forge_emulator::fakes::youtube::FakeYouTubeSetup::default(),
                ),
            )
            .await
            .unwrap();
            let overrides = fake.endpoint_overrides();
            let endpoints = endpoints_from(&overrides);
            let (_dir, backend, configured) = seed_and_reopen(
                &Fixture {
                    youtube: Some(account.clone()),
                    ..Fixture::default()
                },
                &forge_platform_youtube::YOUTUBE_INTEGRATION.id,
            )
            .await;
            let oauth = forge_platform_youtube::GoogleOAuthClient::new(
                forge_platform_youtube::google_oauth_gateway(
                    &endpoints,
                    Arc::new(forge_net::TokenBucketRateLimiter::new(
                        forge_platform_youtube::GOOGLE_OAUTH_BUDGET_CAPACITY,
                        forge_platform_youtube::GOOGLE_OAUTH_BUDGET_WINDOW,
                    )),
                )
                .unwrap(),
                support::YOUTUBE_CLIENT_ID.to_owned(),
                forge_types::Secret::new("emulator-youtube-secret"),
            );
            let api = forge_platform_youtube::YouTubeDataApi::new(
                &endpoints,
                forge_platform_youtube::SharedQuota::default(),
                Arc::new(forge_events::test_support::NullPublisher),
            )
            .unwrap();
            let manager = forge_platform_youtube::YouTubeCredentialsManager::new(
                backend.credentials_repo(),
                oauth,
                api,
            );
            let served = manager.get_valid_access_token().await.unwrap();
            let stored = manager.load().await.unwrap().unwrap();
            backend.shutdown().await;

            let expected_token =
                expected_token(token_expired, fake.access_token(), &account.access_token);
            assert_eq!(
                (configured, served, stored.channel_id, stored.channel_handle),
                (
                    true,
                    expected_token,
                    account.channel_id.clone(),
                    Some(account.channel_handle.clone())
                ),
            );
        }
    }
}
