#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures fail loudly by design"
)]

use std::sync::Arc;

use forge_events::{ActionDone, Delivery, Event, EventSource, EventSubscription, TypedEvent};
use forge_host::Host;
use forge_host::PlatformIdentities;
use forge_host::declarations;
use forge_host::test_support::{
    ALL_INTEGRATIONS, RecordingSinkFactory, boot_host, fake_identities, guarded, on_app_runtime,
    open_store, runs_here_in_isolation, seed_integrations_and_server_off, tone,
};
use forge_integration_lifecycle::LifecycleState;
use forge_platform_core::QuickActionFieldValue;
use forge_registry::GLOBAL_SET_KIND_ID;
use forge_storage::{DataProvider, GlobalsRepo, read_setting_or_default, write_setting};
use forge_transfer::ScheduleState;
use forge_types::{
    Action, ActionId, DEFAULT_QUEUE_ID, ExecutionMetadata, ExecutionMode, ExecutionOutcome,
    PermissionRung, PlatformScope, Shared, SubActionConfig, SubActionStep, TriggerConfig,
    TriggerInstance, TriggerInstanceId, Variant,
};

const CUSTOM_EVENT_NAME: &str = "boot_smoke";
const STORED_POLL_INTERVAL_SECS: u64 = 60;
const GLOBAL_NAME: &str = "boot_smoke_ran";
const GLOBAL_VALUE: &str = "the action ran";

const IDENTITY_GATED_STEPS: &[&str] = &[
    "twitch.chat.send_announcement",
    "twitch.guest_star.end_session",
    "youtube.chat.send_message",
    "youtube.lookup.viewer",
    "kick.chat.send_message",
    "kick.lookup.category",
];

const ALWAYS_WIRED_STEPS: &[&str] = &[
    "obs.collection.switch",
    "vtube.model.set_physics",
    "discord.webhook.send_message",
    "discord.webhook.delete_message",
    "midi.send",
    "tts.speak.text",
    "soundboard.sound.stop",
    "core.latest.get",
    GLOBAL_SET_KIND_ID,
];

async fn seed_action_on_custom_event(backend: &Arc<dyn DataProvider>) -> ActionId {
    let action = Action {
        id: ActionId::new(),
        name: "boot smoke".to_owned(),
        group: None,
        queue_id: DEFAULT_QUEUE_ID,
        enabled: true,
        concurrent: false,
        bypass_pause: false,
        execution_mode: ExecutionMode::Sequential,
        description: None,
        sub_actions: vec![SubActionStep {
            kind_id: GLOBAL_SET_KIND_ID.to_owned(),
            config: SubActionConfig::from([
                ("name".to_owned(), Variant::String(GLOBAL_NAME.to_owned())),
                ("value".to_owned(), Variant::String(GLOBAL_VALUE.to_owned())),
                ("persisted".to_owned(), Variant::Bool(true)),
            ]),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }],
    };
    backend.action_repo().save(&action).await.unwrap();
    let instance = TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: "script.event.custom".to_owned(),
        name: "boot smoke".to_owned(),
        overrides: TriggerConfig::from([(
            "event_name".to_owned(),
            Variant::String(CUSTOM_EVENT_NAME.to_owned()),
        )]),
        enabled: true,
        user_defined: true,
        platform_scope: PlatformScope::Any,
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    };
    let triggers = backend.trigger_instance_repo();
    triggers.save(&instance).await.unwrap();
    triggers.link_action(action.id, instance.id).await.unwrap();
    action.id
}

struct Booted {
    host: Host,
    backend: Arc<dyn DataProvider>,
    sinks: Arc<RecordingSinkFactory>,
    action: ActionId,
}

async fn boot(platform_identities: PlatformIdentities) -> Booted {
    let backend = open_store().await;
    seed_integrations_and_server_off(backend.settings_repo().as_ref()).await;
    let action = seed_action_on_custom_event(&backend).await;
    let booted = boot_host(
        Arc::clone(&backend),
        platform_identities,
        Shared::new("anonymous".to_owned()),
    )
    .await;
    Booted {
        host: booted.host,
        backend,
        sinks: booted.sinks,
        action,
    }
}

async fn until_action_done(subscription: &mut EventSubscription) {
    loop {
        match subscription.next().await {
            Delivery::Event(event) if event.kind == ActionDone::KIND => return,
            Delivery::Event(_) | Delivery::Skipped(_) => {}
            Delivery::Closed => panic!("the bus closed before the action finished"),
        }
    }
}

fn missing_steps(host: &Host, kind_ids: &[&'static str]) -> Vec<&'static str> {
    kind_ids
        .iter()
        .copied()
        .filter(|kind_id| host.automation.sub_action_registry.get(kind_id).is_none())
        .collect()
}

mod ports {
    use super::*;

    #[test]
    fn routes_sign_out_for_every_stored_sign_in() {
        if !runs_here_in_isolation("ports::routes_sign_out_for_every_stored_sign_in") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;

            let routed: Vec<String> = declarations()
                .into_iter()
                .filter(|declaration| {
                    booted
                        .host
                        .integrations
                        .sign_out
                        .entry(&declaration.id)
                        .is_some()
                })
                .map(|declaration| declaration.id.to_string())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();

            assert_eq!(routed, ["kick", "obs", "twitch", "vtube", "youtube"]);
        });
    }

    #[test]
    fn keys_sign_in_ports_by_integration_id() {
        if !runs_here_in_isolation("ports::keys_sign_in_ports_by_integration_id") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let ports = &booted.host.integrations.pre_connection;

            let keyed = |has_port: &dyn Fn(&forge_types::IntegrationId) -> bool| {
                declarations()
                    .into_iter()
                    .filter(|declaration| has_port(&declaration.id))
                    .map(|declaration| declaration.id.to_string())
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let device_code = keyed(&|id| ports.device_code_sign_in(id).is_some());
            let loopback = keyed(&|id| ports.loopback_sign_in(id).is_some());

            assert_eq!(
                (device_code, loopback),
                (
                    ["twitch".to_owned()].into(),
                    ["kick".to_owned(), "youtube".to_owned()].into()
                )
            );
        });
    }

    #[test]
    fn keys_account_role_ports_by_integration_id() {
        if !runs_here_in_isolation("ports::keys_account_role_ports_by_integration_id") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let ports = &booted.host.integrations.pre_connection;

            let keyed: std::collections::BTreeSet<String> = declarations()
                .into_iter()
                .filter(|declaration| ports.account_roles(&declaration.id).is_some())
                .map(|declaration| declaration.id.to_string())
                .collect();

            assert_eq!(keyed, ["twitch".to_owned()].into());
        });
    }

    #[test]
    fn keys_setup_ports_by_integration_id() {
        if !runs_here_in_isolation("ports::keys_setup_ports_by_integration_id") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let ports = &booted.host.integrations.pre_connection;

            let keyed: std::collections::BTreeSet<String> = declarations()
                .into_iter()
                .filter(|declaration| ports.setup(&declaration.id).is_some())
                .map(|declaration| declaration.id.to_string())
                .collect();

            assert_eq!(
                keyed,
                [
                    "donatello".to_owned(),
                    "monobank".to_owned(),
                    "obs".to_owned(),
                    "vtube".to_owned()
                ]
                .into()
            );
        });
    }

    #[test]
    fn hands_stored_poll_interval_to_donatello_setup() {
        if !runs_here_in_isolation("ports::hands_stored_poll_interval_to_donatello_setup") {
            return;
        }
        on_app_runtime(async {
            let backend = open_store().await;
            seed_integrations_and_server_off(backend.settings_repo().as_ref()).await;
            write_setting(
                backend.settings_repo().as_ref(),
                &forge_donatello::DONATELLO_POLL_INTERVAL_SECS,
                &STORED_POLL_INTERVAL_SECS,
            )
            .await
            .unwrap();
            let booted = boot_host(
                Arc::clone(&backend),
                fake_identities(),
                Shared::new("anonymous".to_owned()),
            )
            .await;
            let setup = booted
                .host
                .integrations
                .pre_connection
                .setup(&forge_donatello::DONATELLO_INTEGRATION.id)
                .unwrap();

            let stored = setup.stored().await.unwrap();

            assert_eq!(
                stored
                    .live_values
                    .get(forge_donatello::DONATELLO_POLL_INTERVAL_SECS.name()),
                Some(&QuickActionFieldValue::Int(
                    i64::try_from(STORED_POLL_INTERVAL_SECS).unwrap()
                ))
            );
        });
    }
}

mod steps {
    use super::*;

    #[test]
    fn registers_all_steps_when_identities_supplied() {
        if !runs_here_in_isolation("steps::registers_all_steps_when_identities_supplied") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;

            let missing = missing_steps(
                &booted.host,
                &[IDENTITY_GATED_STEPS, ALWAYS_WIRED_STEPS].concat(),
            );

            assert_eq!(missing, Vec::<&str>::new());
        });
    }

    #[test]
    fn drops_only_identity_gated_steps_when_identity_missing() {
        if !runs_here_in_isolation("steps::drops_only_identity_gated_steps_when_identity_missing") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(PlatformIdentities::default()).await;

            let missing_gated = missing_steps(&booted.host, IDENTITY_GATED_STEPS);
            let missing_wired = missing_steps(&booted.host, ALWAYS_WIRED_STEPS);

            assert_eq!(
                (missing_gated, missing_wired),
                (IDENTITY_GATED_STEPS.to_vec(), Vec::new())
            );
        });
    }
}

mod integrations {
    use super::*;

    #[test]
    fn stay_disabled_when_seeded_off() {
        if !runs_here_in_isolation("integrations::stay_disabled_when_seeded_off") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;

            let states = booted.host.integrations.supervisor.watch().current();

            for integration in &ALL_INTEGRATIONS {
                assert!(
                    matches!(states.get(&integration.id), Some(LifecycleState::Disabled)),
                    "{}: {:?}",
                    integration.brand_name,
                    states.get(&integration.id)
                );
            }
        });
    }
}

mod services {
    use super::*;

    #[test]
    fn answer_after_boot() {
        if !runs_here_in_isolation("services::answer_after_boot") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let host = &booted.host;

            let queues = guarded("the scheduler", host.automation.scheduler.queue_states())
                .await
                .unwrap();
            let server = host.server.as_ref().unwrap();
            guarded("the server", server.snapshot()).await;

            assert!(queues.contains_key(&DEFAULT_QUEUE_ID));
            assert!(!server.run_state().is_running());
        });
    }
}

mod custom_event {
    use super::*;

    #[test]
    fn runs_seeded_action() {
        if !runs_here_in_isolation("custom_event::runs_seeded_action") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let host = &booted.host;
            let mut subscription = host.core.bus.subscribe();
            let event = Event::new(
                EventSource::Server,
                format!("custom.{CUSTOM_EVENT_NAME}"),
                serde_json::json!({}),
            );
            let event_id = event.id;

            host.core.bus.publish(event);
            guarded("the action run", until_action_done(&mut subscription)).await;
            host.core.bus.shutdown();
            guarded("the event and history flush", host.core.bus.await_flush()).await;

            let runs = booted
                .backend
                .history_repo()
                .recent_for_action(booted.action, 10)
                .await
                .unwrap();
            let [run] = runs.as_slice() else {
                panic!("expected one recorded run, got {}", runs.len());
            };
            assert_eq!(run.outcome, ExecutionOutcome::Success);
            assert!(matches!(
                run.metadata,
                ExecutionMetadata::Trigger { event_id: recorded, .. } if recorded == event_id
            ));
            let globals: Arc<dyn GlobalsRepo> = booted.backend.globals_repo();
            assert_eq!(
                globals.get(GLOBAL_NAME).await.unwrap(),
                Some(Variant::String(GLOBAL_VALUE.to_owned()))
            );
        });
    }
}

mod audio {
    use super::*;

    #[test]
    fn opens_sink_only_on_first_speech() {
        if !runs_here_in_isolation("audio::opens_sink_only_on_first_speech") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let host = &booted.host;

            let applied = guarded("the route apply", host.audio.audio_router.apply()).await;
            let builds_after_apply = booted.sinks.builds();
            host.audio
                .audio_router
                .speech_sink()
                .play(tone())
                .await
                .unwrap();

            assert!(applied.is_some());
            assert_eq!(
                (
                    builds_after_apply,
                    booted.sinks.builds(),
                    booted.sinks.sink.calls()
                ),
                (0, 1, 1)
            );
        });
    }
}

mod graceful_stop {
    use super::*;

    #[test]
    fn leaves_store_that_reopens_with_settings() {
        if !runs_here_in_isolation("graceful_stop::leaves_store_that_reopens_with_settings") {
            return;
        }
        on_app_runtime(async {
            let booted = boot(fake_identities()).await;
            let host = &booted.host;

            guarded("the graceful stop", host.stop.clone().run()).await;
            guarded("the flush tasks", host.core.bus.await_flush()).await;
            guarded("the storage close", booted.backend.shutdown()).await;

            let mut backups = host.core.scheduled_backups.status();
            guarded(
                "the scheduled backup stop",
                backups.wait_for(|status| status.state != ScheduleState::Running),
            )
            .await
            .unwrap();
            let reopened = guarded("the reopen", open_store()).await;
            let server_enabled = read_setting_or_default(
                reopened.settings_repo().as_ref(),
                &forge_server::settings::ENABLED,
            )
            .await;
            assert!(!server_enabled);
        });
    }
}
