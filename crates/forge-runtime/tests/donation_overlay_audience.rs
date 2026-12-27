#![expect(clippy::expect_used, reason = "test fixtures")]
use crate::common;
use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use forge_bus::{EventBus, NullEventLogRepo};
use forge_engine::Catalog;
use forge_events::DONATION_RECEIVED_KIND;
use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay::{OverlayKindRegistry, register_builtin_kinds};
use forge_overlay_delivery::{
    OverlayFrameSink, OverlayReceivers, OverlayServiceHandle, OverlayServiceParts,
};
use forge_registry::SubActionRegistry;
use forge_runtime::{DonationAudience, DonationOverlayAudience};
use forge_storage::MockActionRepo;
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::test_support::MemorySettings;
use forge_storage::{
    CatalogRevision, MockOverlayRepo, OverlayConfig, OverlayDefinition, OverlayId, OverlayRepo,
    SettingsRepo, StorageError,
};
use forge_types::{
    Action, ActionId, LATEST_DONATION_SLOT, NOW_PLAYING_SLOT, PermissionRung, PlatformScope,
    QueueId, SubActionConfig, SubActionStep, TriggerConfig, TriggerInstance, TriggerInstanceId,
    Variant,
};

const ALERT_KIND: &str = "overlay.alert";
const LATEST_KIND: &str = "overlay.latest";
const BRANCH_KIND: &str = "core.logic.if_then_else";
const THEN_CHAIN_KEY: &str = "then_chain";
const FOLLOW_KIND: &str = "twitch.follow";
const ALERT_BOX: &str = "donation-alert";
const SECOND_BOX: &str = "donation-ticker";
const LAST_DONATION: &str = "last-donation";

const NOBODY: OverlayReceivers = OverlayReceivers {
    sources: 0,
    preview_tabs: 0,
};
const PREVIEW_ONLY: OverlayReceivers = OverlayReceivers {
    sources: 0,
    preview_tabs: 2,
};
const ONE_SOURCE: OverlayReceivers = OverlayReceivers {
    sources: 1,
    preview_tabs: 0,
};

struct ConnectedPages(HashMap<String, OverlayReceivers>);

#[async_trait]
impl OverlayFrameSink for ConnectedPages {
    async fn deliver_content(
        &self,
        _: &OverlayId,
        _: serde_json::Value,
        _: Option<u64>,
    ) -> OverlayReceivers {
        OverlayReceivers::default()
    }

    async fn deliver_reload(&self, _: &OverlayId) {}

    async fn revoke(&self, _: &OverlayId) {}

    async fn receivers(&self, identity: &OverlayId) -> OverlayReceivers {
        self.0.get(identity.as_str()).copied().unwrap_or_default()
    }
}

fn failure() -> StorageError {
    StorageError::Connection {
        reason: "disk gone".to_owned(),
    }
}

fn sub_actions() -> Arc<SubActionRegistry> {
    common::core_steps_off_any_runtime()
}

fn send(identity: &str) -> SubActionStep {
    let mut config = SubActionConfig::new();
    config.insert(
        OVERLAY_TARGET_KEY.to_owned(),
        Variant::String(identity.to_owned()),
    );
    SubActionStep {
        kind_id: OVERLAY_SEND_KIND_ID.to_owned(),
        config,
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn inside_branch(body: SubActionStep) -> SubActionStep {
    let mut encoded = SubActionConfig::new();
    encoded.insert("kind_id".to_owned(), Variant::String(body.kind_id.clone()));
    encoded.insert("config".to_owned(), Variant::Object(body.config.clone()));
    encoded.insert("enabled".to_owned(), Variant::Bool(true));
    let mut config = SubActionConfig::new();
    config.insert(
        THEN_CHAIN_KEY.to_owned(),
        Variant::Array(vec![Variant::Object(encoded)]),
    );
    SubActionStep {
        kind_id: BRANCH_KIND.to_owned(),
        config,
        ..send("")
    }
}

struct Wiring {
    trigger_kind: &'static str,
    steps: Vec<SubActionStep>,
}

fn on(trigger_kind: &'static str, steps: Vec<SubActionStep>) -> Wiring {
    Wiring {
        trigger_kind,
        steps,
    }
}

fn action(steps: Vec<SubActionStep>) -> Action {
    forge_test_support::sequential_action(ActionId::new(), "Donation alert", QueueId::new(), steps)
}

fn trigger(kind_id: &str) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: kind_id.to_owned(),
        name: kind_id.to_owned(),
        overrides: TriggerConfig::new(),
        enabled: true,
        user_defined: false,
        platform_scope: PlatformScope::Any,
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::default(),
    }
}

fn catalog(wirings: Vec<Wiring>, readable: bool) -> Arc<Catalog> {
    let seeded: Vec<(Action, TriggerInstance)> = wirings
        .into_iter()
        .map(|wiring| (action(wiring.steps), trigger(wiring.trigger_kind)))
        .collect();
    let actions: Vec<Action> = seeded.iter().map(|(action, _)| action.clone()).collect();
    let instances: HashMap<ActionId, Vec<TriggerInstance>> = seeded
        .into_iter()
        .map(|(action, instance)| (action.id, vec![instance]))
        .collect();

    let mut action_repo = MockActionRepo::new();
    action_repo.expect_list().returning(move || {
        if readable {
            Ok(actions.clone())
        } else {
            Err(failure())
        }
    });
    let mut trigger_repo = MockTriggerInstanceRepo::new();
    let by_action = instances.clone();
    trigger_repo
        .expect_instances_by_action()
        .returning(move || Ok(by_action.clone().into_iter().collect()));
    trigger_repo
        .expect_list_for_action()
        .returning(move |id| Ok(instances.get(&id).cloned().unwrap_or_default()));
    Catalog::new(
        Arc::new(action_repo),
        Arc::new(trigger_repo),
        CatalogRevision::new(),
    )
}

struct Page {
    id: &'static str,
    kind_id: &'static str,
    slot: Option<&'static str>,
    enabled: bool,
    receivers: OverlayReceivers,
}

const fn alert(id: &'static str, receivers: OverlayReceivers) -> Page {
    Page {
        id,
        kind_id: ALERT_KIND,
        slot: None,
        enabled: true,
        receivers,
    }
}

const fn latest(slot: &'static str, receivers: OverlayReceivers) -> Page {
    Page {
        id: LAST_DONATION,
        kind_id: LATEST_KIND,
        slot: Some(slot),
        enabled: true,
        receivers,
    }
}

const fn switched_off(page: Page) -> Page {
    Page {
        enabled: false,
        ..page
    }
}

fn definition(page: &Page) -> OverlayDefinition {
    let mut config = OverlayConfig::new();
    if let Some(slot) = page.slot {
        config.insert("slot".to_owned(), Variant::String(slot.to_owned()));
    }
    OverlayDefinition {
        enabled: page.enabled,
        ..common::overlay_definition(page.id, page.id, page.kind_id, config)
    }
}

fn overlays(pages: &[Page], readable: bool) -> OverlayServiceHandle {
    let definitions: Vec<OverlayDefinition> = pages.iter().map(definition).collect();
    let mut repo = MockOverlayRepo::new();
    repo.expect_list().returning(move || {
        if readable {
            Ok(definitions.clone())
        } else {
            Err(failure())
        }
    });
    let connected = ConnectedPages(
        pages
            .iter()
            .map(|page| (page.id.to_owned(), page.receivers))
            .collect(),
    );
    let mut kinds = OverlayKindRegistry::new();
    register_builtin_kinds(&mut kinds).expect("the builtin overlay kinds register");
    OverlayServiceHandle::new(OverlayServiceParts {
        default_root: std::path::PathBuf::new(),
        date_names: forge_bus::DateNamesHandle::default(),
        tasks: forge_net::TaskOwner::new(),
        repo: Arc::new(repo) as Arc<dyn OverlayRepo>,
        settings: Arc::new(MemorySettings::new()) as Arc<dyn SettingsRepo>,
        kinds: Arc::new(kinds),
        bus: EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        ),
        frames: Arc::new(connected) as Arc<dyn OverlayFrameSink>,
        media: None,
        speaker: None,
        latest: None,
    })
}

fn audience(wirings: Vec<Wiring>, pages: &[Page]) -> DonationOverlayAudience {
    DonationOverlayAudience::new(catalog(wirings, true), overlays(pages, true), sub_actions())
}

mod may_release_held {
    use rstest::rstest;

    use super::*;

    fn none_wired() -> Vec<Wiring> {
        Vec::new()
    }

    fn follow_to_alert() -> Vec<Wiring> {
        vec![on(FOLLOW_KIND, vec![send(ALERT_BOX)])]
    }

    fn donation_to_alert() -> Vec<Wiring> {
        vec![on(DONATION_RECEIVED_KIND, vec![send(ALERT_BOX)])]
    }

    fn donation_to_variable_target() -> Vec<Wiring> {
        vec![on(DONATION_RECEIVED_KIND, vec![send("%overlay%")])]
    }

    fn donation_to_alert_in_branch() -> Vec<Wiring> {
        vec![on(
            DONATION_RECEIVED_KIND,
            vec![inside_branch(send(ALERT_BOX))],
        )]
    }

    fn idle_alert() -> Vec<Page> {
        vec![alert(ALERT_BOX, NOBODY)]
    }

    fn alert_page(receivers: OverlayReceivers) -> Page {
        alert(ALERT_BOX, receivers)
    }

    fn latest_donation_page(receivers: OverlayReceivers) -> Page {
        latest(LATEST_DONATION_SLOT, receivers)
    }

    #[rstest]
    #[case::no_overlay(none_wired, Vec::new)]
    #[case::follow_only_alert(follow_to_alert, idle_alert)]
    #[case::variable_target(donation_to_variable_target, idle_alert)]
    #[case::disabled_alert(donation_to_alert, || vec![switched_off(alert(ALERT_BOX, NOBODY))])]
    #[case::other_slot_latest(none_wired, || vec![latest(NOW_PLAYING_SLOT, NOBODY)])]
    #[case::disabled_latest_widget(
        none_wired,
        || vec![switched_off(latest(LATEST_DONATION_SLOT, NOBODY))]
    )]
    #[tokio::test]
    async fn releases_without_donation_overlay(
        #[case] wirings: fn() -> Vec<Wiring>,
        #[case] pages: fn() -> Vec<Page>,
    ) {
        assert!(audience(wirings(), &pages()).may_release_held().await);
    }

    #[rstest]
    #[case::direct_alert_nobody(donation_to_alert, alert_page, NOBODY, false)]
    #[case::direct_alert_preview_only(donation_to_alert, alert_page, PREVIEW_ONLY, false)]
    #[case::direct_alert_one_source(donation_to_alert, alert_page, ONE_SOURCE, true)]
    #[case::branched_alert_nobody(donation_to_alert_in_branch, alert_page, NOBODY, false)]
    #[case::branched_alert_preview_only(
        donation_to_alert_in_branch,
        alert_page,
        PREVIEW_ONLY,
        false
    )]
    #[case::branched_alert_one_source(donation_to_alert_in_branch, alert_page, ONE_SOURCE, true)]
    #[case::latest_widget_nobody(none_wired, latest_donation_page, NOBODY, false)]
    #[case::latest_widget_preview_only(none_wired, latest_donation_page, PREVIEW_ONLY, false)]
    #[case::latest_widget_one_source(none_wired, latest_donation_page, ONE_SOURCE, true)]
    #[tokio::test]
    async fn releases_only_once_browser_source_connects(
        #[case] wiring: fn() -> Vec<Wiring>,
        #[case] page: fn(OverlayReceivers) -> Page,
        #[case] receivers: OverlayReceivers,
        #[case] expected: bool,
    ) {
        assert_eq!(
            audience(wiring(), &[page(receivers)])
                .may_release_held()
                .await,
            expected
        );
    }

    #[tokio::test]
    async fn releases_when_any_donation_overlay_connected() {
        let audience = audience(
            vec![on(
                DONATION_RECEIVED_KIND,
                vec![send(ALERT_BOX), send(SECOND_BOX)],
            )],
            &[
                alert(ALERT_BOX, NOBODY),
                alert(SECOND_BOX, ONE_SOURCE),
                latest(LATEST_DONATION_SLOT, PREVIEW_ONLY),
            ],
        );

        assert!(audience.may_release_held().await);
    }

    #[rstest]
    #[case::action_list(false, true)]
    #[case::overlay_list(true, false)]
    #[tokio::test]
    async fn holds_when_unreadable(
        #[case] catalog_readable: bool,
        #[case] overlays_readable: bool,
    ) {
        let pages = [latest(LATEST_DONATION_SLOT, ONE_SOURCE)];
        let audience = DonationOverlayAudience::new(
            catalog(Vec::new(), catalog_readable),
            overlays(&pages, overlays_readable),
            sub_actions(),
        );

        assert!(!audience.may_release_held().await);
    }
}
