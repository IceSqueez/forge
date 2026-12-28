use std::time::{Duration, SystemTime};

use forge_discord::DISCORD_CRED_PREFIX;
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay::{OverlayKindRegistry, register_builtin_kinds};
use forge_platform_twitch::TWITCH_CREDENTIAL_ID;
use forge_platform_twitch::vocabulary::trigger_ids::CHAT_COMMAND;
use forge_registry::{COMMAND_CASE_SENSITIVE_KEY, COMMAND_PHRASE_KEY};
use forge_server::ServerSettings;
use forge_storage::{
    CredentialId, DATABASE_FILE_NAME, DataProvider, SERVER_BEARER_CREDENTIAL_ID,
    SERVER_OVERLAY_TOKEN_CREDENTIAL_ID, StorageError,
};
use forge_storage_sqlite::{OpenConfig, SqliteBackend};
use forge_types::{
    Action, ActionId, ExecutionMode, Queue, QueueId, SubActionStep, TriggerConfig, TriggerInstance,
    TriggerInstanceId, Variant,
};

use super::data_dir::{DATA_DIR_VARIABLE, ForgeDataDir, KEY_FILE_VARIABLE};
use super::port::free_loopback_port;
use super::report::{
    SeedReport, SeededCommand, SeededEventTrigger, SeededOverlay, SeededServer, SeededTwitch,
};
use super::spec::{
    ChatCommand, DEFAULT_QUEUE_NAME, DiscordWebhook, EventTrigger, Fixture, KickAccount,
    ObsConnection, OverlayFixture, QueueFixture, TwitchAccount, VTubeConnection, YouTubeAccount,
};
use crate::EmulatorError;
use crate::vocabulary::FAKE_DONATELLO_TOKEN;
use crate::vocabulary::FAKE_MONOBANK_TOKEN;
use forge_donatello::DONATELLO_CREDENTIAL_ID;
use forge_monobank::MONOBANK_CREDENTIAL_ID;

const SERVER_BIND_ADDRESS: &str = "127.0.0.1";
const OBS_HOST: &str = "127.0.0.1";
const VTUBE_HOST: &str = "127.0.0.1";
const TWITCH_TOKEN_LIFETIME: Duration = Duration::from_secs(10 * 365 * 24 * 60 * 60);
const KICK_TOKEN_LIFETIME: time::Duration = time::Duration::days(3650);
const KICK_TOKEN_EXPIRED_AGO: time::Duration = time::Duration::hours(1);
const YOUTUBE_TOKEN_LIFETIME: time::Duration = time::Duration::days(3650);
const YOUTUBE_TOKEN_EXPIRED_AGO: time::Duration = time::Duration::hours(1);
const YOUTUBE_SEEDED_CLIENT_ID: &str = "emulator-youtube-client";

pub async fn seed_forge_environment(fixture: &Fixture) -> Result<SeedReport, EmulatorError> {
    fixture.validate()?;
    let data_dir = ForgeDataDir::from_forge_environment(
        std::env::var_os(DATA_DIR_VARIABLE),
        std::env::var_os(KEY_FILE_VARIABLE),
    )?;
    let port = free_loopback_port()?;
    let bearer_token = forge_server::generate_token();
    let overlay_token = forge_server::generate_overlay_token();

    let paths = forge_paths::AppPaths::resolve();
    let database = data_dir.path().join(DATABASE_FILE_NAME);
    let url = format!("sqlite://{}?mode=rwc", database.display());
    let backend = SqliteBackend::open(OpenConfig::app_data(&url, &paths))
        .await
        .map_err(|e| storage_error(e.into()))?;
    let written = write_fixture(&backend, fixture, port, &bearer_token, &overlay_token).await;
    backend.shutdown().await;
    let Written {
        twitch,
        overlays,
        chat_commands,
        event_triggers,
    } = written?;

    Ok(SeedReport {
        data_dir: data_dir.path().to_owned(),
        server: SeededServer {
            port,
            bearer_token,
            overlay_token,
        },
        twitch,
        overlays,
        chat_commands,
        event_triggers,
    })
}

struct Written {
    twitch: Option<SeededTwitch>,
    overlays: Vec<SeededOverlay>,
    chat_commands: Vec<SeededCommand>,
    event_triggers: Vec<SeededEventTrigger>,
}

async fn write_fixture(
    provider: &dyn DataProvider,
    fixture: &Fixture,
    port: u16,
    bearer_token: &str,
    overlay_token: &str,
) -> Result<Written, EmulatorError> {
    let settings_repo = provider.settings_repo();
    let settings = settings_repo.as_ref();
    ServerSettings::save_enabled(settings, true)
        .await
        .map_err(storage_error)?;
    ServerSettings::save_bind_address(settings, SERVER_BIND_ADDRESS)
        .await
        .map_err(storage_error)?;
    ServerSettings::save_port(settings, port)
        .await
        .map_err(storage_error)?;
    provider
        .credentials_repo()
        .store(
            &CredentialId::new(SERVER_BEARER_CREDENTIAL_ID),
            bearer_token,
        )
        .await
        .map_err(storage_error)?;
    provider
        .credentials_repo()
        .store(
            &CredentialId::new(SERVER_OVERLAY_TOKEN_CREDENTIAL_ID),
            overlay_token,
        )
        .await
        .map_err(storage_error)?;

    let twitch = match &fixture.twitch {
        Some(account) => Some(seed_twitch_account(provider, account).await?),
        None => None,
    };
    if let Some(kick) = &fixture.kick {
        seed_kick_account(provider, kick).await?;
    }
    if let Some(youtube) = &fixture.youtube {
        seed_youtube_account(provider, youtube).await?;
    }
    for queue in &fixture.queues {
        seed_queue(provider, queue).await?;
    }
    for webhook in &fixture.discord_webhooks {
        seed_discord_webhook(provider, webhook).await?;
    }
    if let Some(obs) = &fixture.obs {
        seed_obs_connection(provider, obs).await?;
    }
    if let Some(vtube) = &fixture.vtube {
        seed_vtube_connection(provider, vtube).await?;
    }
    if fixture.donatello.is_some() {
        let token = serde_json::json!({ "token": FAKE_DONATELLO_TOKEN }).to_string();
        provider
            .credentials_repo()
            .store(&CredentialId::new(DONATELLO_CREDENTIAL_ID), &token)
            .await
            .map_err(storage_error)?;
    }
    if let Some(monobank) = &fixture.monobank {
        let credential =
            serde_json::json!({ "token": FAKE_MONOBANK_TOKEN, "jar_id": monobank.jar_id })
                .to_string();
        provider
            .credentials_repo()
            .store(&CredentialId::new(MONOBANK_CREDENTIAL_ID), &credential)
            .await
            .map_err(storage_error)?;
    }
    let kinds = builtin_overlay_kinds()?;
    let mut overlays = Vec::with_capacity(fixture.overlays.len());
    for overlay in &fixture.overlays {
        overlays.push(seed_overlay(provider, &kinds, overlay).await?);
    }
    let mut chat_commands = Vec::with_capacity(fixture.chat_commands.len());
    for command in &fixture.chat_commands {
        chat_commands.push(seed_chat_command(provider, command, &overlays).await?);
    }
    let mut event_triggers = Vec::with_capacity(fixture.event_triggers.len());
    for trigger in &fixture.event_triggers {
        event_triggers.push(seed_event_trigger(provider, trigger, &overlays).await?);
    }
    Ok(Written {
        twitch,
        overlays,
        chat_commands,
        event_triggers,
    })
}

async fn seed_kick_account(
    provider: &dyn DataProvider,
    account: &KickAccount,
) -> Result<(), EmulatorError> {
    let now = time::OffsetDateTime::now_utc();
    let credentials = forge_platform_kick::KickCredentials {
        access_token: forge_types::OAuthToken::new(account.access_token.clone()),
        refresh_token: forge_types::OAuthToken::new(account.refresh_token.clone()),
        user_id: account.user_id,
        username: account.username.clone(),
        client_id: account.client_id.clone(),
        expires_at: if account.token_expired {
            now - KICK_TOKEN_EXPIRED_AGO
        } else {
            now + KICK_TOKEN_LIFETIME
        },
    };
    let stored = serde_json::to_string(&credentials).map_err(|e| EmulatorError::Storage {
        reason: format!("Kick credentials could not be encoded: {e}"),
    })?;
    provider
        .credentials_repo()
        .store(
            &CredentialId::new(forge_platform_kick::KICK_CREDENTIAL_ID),
            &stored,
        )
        .await
        .map_err(storage_error)
}

async fn seed_youtube_account(
    provider: &dyn DataProvider,
    account: &YouTubeAccount,
) -> Result<(), EmulatorError> {
    let now = time::OffsetDateTime::now_utc();
    let credentials = forge_platform_youtube::YouTubeCredentials {
        access_token: forge_types::OAuthToken::new(account.access_token.clone()),
        refresh_token: forge_types::OAuthToken::new(account.refresh_token.clone()),
        client_id: YOUTUBE_SEEDED_CLIENT_ID.to_owned(),
        channel_id: account.channel_id.clone(),
        channel_title: account.channel_title.clone(),
        channel_handle: Some(account.channel_handle.clone()).filter(|handle| !handle.is_empty()),
        expires_at: if account.token_expired {
            now - YOUTUBE_TOKEN_EXPIRED_AGO
        } else {
            now + YOUTUBE_TOKEN_LIFETIME
        },
    };
    let stored = serde_json::to_string(&credentials).map_err(|e| EmulatorError::Storage {
        reason: format!("YouTube credentials could not be encoded: {e}"),
    })?;
    provider
        .credentials_repo()
        .store(
            &CredentialId::new(forge_platform_youtube::YOUTUBE_CREDENTIAL_ID),
            &stored,
        )
        .await
        .map_err(storage_error)
}

async fn seed_queue(
    provider: &dyn DataProvider,
    queue: &QueueFixture,
) -> Result<(), EmulatorError> {
    provider
        .queue_repo()
        .save(&Queue {
            id: QueueId::new(),
            name: queue.name.clone(),
            description: String::new(),
            concurrency: std::num::NonZeroU32::new(queue.concurrency)
                .unwrap_or(std::num::NonZeroU32::MIN),
        })
        .await
        .map_err(storage_error)
}

async fn seed_discord_webhook(
    provider: &dyn DataProvider,
    webhook: &DiscordWebhook,
) -> Result<(), EmulatorError> {
    if webhook.url.trim().is_empty() {
        return Err(EmulatorError::InvalidFixture {
            reason: format!(
                "Discord webhook `{}` has no address; a scenario run fills it from fakes.discord",
                webhook.name
            ),
        });
    }
    let credential = serde_json::json!({ "url": webhook.url }).to_string();
    provider
        .credentials_repo()
        .store(
            &CredentialId::new(format!("{DISCORD_CRED_PREFIX}{}", webhook.name)),
            &credential,
        )
        .await
        .map_err(storage_error)
}

async fn seed_obs_connection(
    provider: &dyn DataProvider,
    obs: &ObsConnection,
) -> Result<(), EmulatorError> {
    if obs.port == 0 {
        return Err(EmulatorError::InvalidFixture {
            reason: "the OBS connection has no port; a scenario run fills it from fakes.obs"
                .to_owned(),
        });
    }
    let endpoint = forge_obs::ObsEndpoint::new(OBS_HOST, obs.port, &obs.password);
    forge_obs::credentials::store(provider.credentials_repo().as_ref(), &endpoint)
        .await
        .map_err(storage_error)
}

async fn seed_vtube_connection(
    provider: &dyn DataProvider,
    vtube: &VTubeConnection,
) -> Result<(), EmulatorError> {
    if vtube.port == 0 {
        return Err(EmulatorError::InvalidFixture {
            reason:
                "the VTube Studio connection has no port; a scenario run fills it from fakes.vtube"
                    .to_owned(),
        });
    }
    forge_vtube::credentials::store(
        provider.credentials_repo().as_ref(),
        &vtube.token,
        VTUBE_HOST,
        vtube.port,
        false,
    )
    .await
    .map_err(storage_error)
}

fn builtin_overlay_kinds() -> Result<OverlayKindRegistry, EmulatorError> {
    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).map_err(|e| EmulatorError::InvalidFixture {
        reason: format!("overlay types could not be registered: {e}"),
    })?;
    Ok(kinds)
}

async fn seed_overlay(
    provider: &dyn DataProvider,
    kinds: &OverlayKindRegistry,
    overlay: &OverlayFixture,
) -> Result<SeededOverlay, EmulatorError> {
    let descriptor = kinds
        .get(&overlay.kind_id)
        .ok_or_else(|| EmulatorError::InvalidFixture {
            reason: format!(
                "overlay `{}` needs overlay type `{}`, which this build does not carry",
                overlay.display_name, overlay.kind_id
            ),
        })?;
    let repo = provider.overlay_repo();
    let mut definition = repo
        .create(
            &overlay.display_name,
            &overlay.kind_id,
            descriptor.config_schema_version(),
        )
        .await
        .map_err(storage_error)?;
    definition.config = overlay.config.clone();
    repo.save(&definition).await.map_err(storage_error)?;

    Ok(SeededOverlay {
        id: definition.id.as_str().to_owned(),
        display_name: overlay.display_name.clone(),
        kind_id: overlay.kind_id.clone(),
        credential: definition.credential.expose().to_owned(),
    })
}

fn addressed_steps(steps: &[SubActionStep], overlays: &[SeededOverlay]) -> Vec<SubActionStep> {
    steps
        .iter()
        .cloned()
        .map(|mut step| {
            if step.kind_id != OVERLAY_SEND_KIND_ID {
                return step;
            }
            let identity = step
                .config
                .get(OVERLAY_TARGET_KEY)
                .and_then(Variant::as_str)
                .and_then(|target| {
                    overlays
                        .iter()
                        .find(|overlay| overlay.display_name == target)
                })
                .map(|overlay| overlay.id.clone());
            if let Some(identity) = identity {
                step.config
                    .insert(OVERLAY_TARGET_KEY.to_owned(), Variant::String(identity));
            }
            step
        })
        .collect()
}

async fn seed_twitch_account(
    provider: &dyn DataProvider,
    account: &TwitchAccount,
) -> Result<SeededTwitch, EmulatorError> {
    let expires_at_unix = (SystemTime::now() + TWITCH_TOKEN_LIFETIME)
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| EmulatorError::Storage {
            reason: e.to_string(),
        })?
        .as_secs();
    let credential = serde_json::json!({
        "access_token": account.access_token,
        "user_id": account.user_id,
        "login": account.login,
        "expires_at_unix": expires_at_unix,
    })
    .to_string();
    provider
        .credentials_repo()
        .store(&CredentialId::new(TWITCH_CREDENTIAL_ID), &credential)
        .await
        .map_err(storage_error)?;
    Ok(SeededTwitch {
        client_id: account.client_id.clone(),
        user_id: account.user_id.clone(),
        login: account.login.clone(),
    })
}

async fn seed_chat_command(
    provider: &dyn DataProvider,
    command: &ChatCommand,
    overlays: &[SeededOverlay],
) -> Result<SeededCommand, EmulatorError> {
    let mut overrides = TriggerConfig::new();
    overrides.insert(
        COMMAND_PHRASE_KEY.to_owned(),
        Variant::String(command.phrase.clone()),
    );
    overrides.insert(COMMAND_CASE_SENSITIVE_KEY.to_owned(), Variant::Bool(false));
    let triggered = seed_triggered_action(
        provider,
        TriggeredAction {
            action_name: &command.action_name,
            steps: &command.steps,
            kind_id: CHAT_COMMAND,
            instance_name: &command.phrase,
            overrides,
            queue: command.queue.as_deref(),
        },
        overlays,
    )
    .await?;

    Ok(SeededCommand {
        phrase: command.phrase.clone(),
        action_name: command.action_name.clone(),
        action_id: triggered.action_id,
        trigger_instance_id: triggered.trigger_instance_id,
    })
}

async fn seed_event_trigger(
    provider: &dyn DataProvider,
    trigger: &EventTrigger,
    overlays: &[SeededOverlay],
) -> Result<SeededEventTrigger, EmulatorError> {
    let triggered = seed_triggered_action(
        provider,
        TriggeredAction {
            action_name: &trigger.action_name,
            steps: &trigger.steps,
            kind_id: &trigger.trigger_kind,
            instance_name: &trigger.trigger_kind,
            overrides: trigger.config.clone(),
            queue: trigger.queue.as_deref(),
        },
        overlays,
    )
    .await?;

    Ok(SeededEventTrigger {
        trigger_kind: trigger.trigger_kind.clone(),
        action_name: trigger.action_name.clone(),
        action_id: triggered.action_id,
        trigger_instance_id: triggered.trigger_instance_id,
    })
}

struct TriggeredAction<'a> {
    action_name: &'a str,
    steps: &'a [SubActionStep],
    kind_id: &'a str,
    instance_name: &'a str,
    overrides: TriggerConfig,
    queue: Option<&'a str>,
}

struct Triggered {
    action_id: ActionId,
    trigger_instance_id: TriggerInstanceId,
}

async fn seed_triggered_action(
    provider: &dyn DataProvider,
    spec: TriggeredAction<'_>,
    overlays: &[SeededOverlay],
) -> Result<Triggered, EmulatorError> {
    let queue_name = spec.queue.unwrap_or(DEFAULT_QUEUE_NAME);
    let queue = provider
        .queue_repo()
        .get_by_name(queue_name)
        .await
        .map_err(storage_error)?
        .ok_or_else(|| EmulatorError::Storage {
            reason: format!("the `{queue_name}` queue is missing"),
        })?;
    let action = Action {
        id: ActionId::new(),
        name: spec.action_name.to_owned(),
        group: None,
        queue_id: queue.id,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::default(),
        description: None,
        sub_actions: addressed_steps(spec.steps, overlays),
    };
    provider
        .action_repo()
        .save(&action)
        .await
        .map_err(storage_error)?;

    let instance =
        TriggerInstance::new_user_defined(spec.kind_id, spec.instance_name, spec.overrides);
    let triggers = provider.trigger_instance_repo();
    triggers.save(&instance).await.map_err(storage_error)?;
    triggers
        .link_action(action.id, instance.id)
        .await
        .map_err(storage_error)?;

    Ok(Triggered {
        action_id: action.id,
        trigger_instance_id: instance.id,
    })
}

fn storage_error(e: StorageError) -> EmulatorError {
    EmulatorError::Storage {
        reason: e.to_string(),
    }
}
