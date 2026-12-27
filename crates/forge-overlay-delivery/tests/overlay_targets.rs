#![expect(clippy::expect_used, reason = "test fixtures")]
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use forge_overlay::{OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY};
use forge_overlay_delivery::OverlayWiringService;
use forge_overlay_delivery::{OverlaySendTarget, feeds_overlay, overlay_send_targets};
use forge_registry::{
    FormField, RegistryError, RunContext, StepCatalogEntry, SubActionCategory, SubActionRegistry,
    SubActionRunner,
};
use forge_storage::MockActionRepo;
use forge_storage::MockQueueRepo;
use forge_storage::MockTriggerInstanceRepo;
use forge_storage::OverlayId;
use forge_types::ArgStack;
use forge_types::{
    Action, ActionId, PermissionRung, PlatformScope, QueueId, SubActionConfig, SubActionStep,
    SubActionTelemetry, TriggerConfig, TriggerInstance, TriggerInstanceId, Variant,
};

const OVERLAY: &str = "goal-box";
const OTHER_OVERLAY: &str = "alert-box";
const BRANCH_KIND: &str = "core.logic.if_then_else";
const THEN_CHAIN_KEY: &str = "then_chain";

struct BranchStep;

impl StepCatalogEntry for BranchStep {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }

    fn label(&self) -> &str {
        "If"
    }

    fn summary(&self) -> &str {
        "If"
    }

    fn search_text(&self) -> &str {
        "if"
    }

    fn icon_name(&self) -> &str {
        "split"
    }
}

#[async_trait::async_trait]
impl SubActionRunner for BranchStep {
    fn id(&self) -> &str {
        BRANCH_KIND
    }

    fn default_config(&self) -> SubActionConfig {
        SubActionConfig::new()
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![FormField::SubChain {
            key: THEN_CHAIN_KEY,
            label: "Then",
        }]
    }

    fn validate_config(&self, _: &SubActionConfig) -> Result<(), RegistryError> {
        Ok(())
    }

    async fn execute(
        &self,
        _: &SubActionConfig,
        _: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        unreachable!("target collection inspects steps, never runs them")
    }
}

fn registry() -> Arc<SubActionRegistry> {
    let mut registry = SubActionRegistry::new();
    registry
        .register(Box::new(BranchStep))
        .expect("the branch step registers");
    Arc::new(registry)
}

fn step(kind_id: &str, config: SubActionConfig, enabled: bool) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config,
        enabled,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn send_value(target: Option<Variant>, enabled: bool) -> SubActionStep {
    let mut config = SubActionConfig::new();
    if let Some(target) = target {
        config.insert(OVERLAY_TARGET_KEY.to_owned(), target);
    }
    step(OVERLAY_SEND_KIND_ID, config, enabled)
}

fn send(identity: &str, enabled: bool) -> SubActionStep {
    send_value(Some(Variant::String(identity.to_owned())), enabled)
}

fn encode(steps: &[SubActionStep]) -> Variant {
    Variant::Array(
        steps
            .iter()
            .map(|step| {
                let mut obj = SubActionConfig::new();
                obj.insert("kind_id".to_owned(), Variant::String(step.kind_id.clone()));
                obj.insert("config".to_owned(), Variant::Object(step.config.clone()));
                obj.insert("enabled".to_owned(), Variant::Bool(step.enabled));
                Variant::Object(obj)
            })
            .collect(),
    )
}

fn branch(key: &str, body: Vec<SubActionStep>, enabled: bool) -> SubActionStep {
    let mut config = SubActionConfig::new();
    config.insert(key.to_owned(), encode(&body));
    step(BRANCH_KIND, config, enabled)
}

fn then_branch(body: Vec<SubActionStep>, enabled: bool) -> SubActionStep {
    branch(THEN_CHAIN_KEY, body, enabled)
}

fn overlay(identity: &str) -> OverlaySendTarget {
    OverlaySendTarget::Overlay(identity.to_owned())
}

fn collect_rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|name| name == "target" || name == "tests")
            {
                continue;
            }
            collect_rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn action(name: &str, enabled: bool, sub_actions: Vec<SubActionStep>) -> Action {
    Action {
        enabled,
        ..forge_test_support::sequential_action(ActionId::new(), name, QueueId::new(), sub_actions)
    }
}

fn trigger(name: &str) -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: "stub.trigger".to_owned(),
        name: name.to_owned(),
        overrides: TriggerConfig::new(),
        enabled: true,
        user_defined: false,
        platform_scope: PlatformScope::Any,
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::default(),
    }
}

const DIRECT: &str = "feeds the overlay directly";
const NESTED: &str = "feeds the overlay from a branch";
const SHUT_OFF: &str = "feeds the overlay while switched off";

fn service_over(seed: Vec<(Action, Vec<TriggerInstance>)>) -> OverlayWiringService {
    let actions: Vec<Action> = seed.iter().map(|(action, _)| action.clone()).collect();
    let triggers: HashMap<ActionId, Vec<TriggerInstance>> = seed
        .into_iter()
        .map(|(action, instances)| (action.id, instances))
        .collect();

    let mut action_repo = MockActionRepo::new();
    action_repo
        .expect_list()
        .returning(move || Ok(actions.clone()));

    let mut trigger_repo = MockTriggerInstanceRepo::new();
    let by_action = triggers.clone();
    trigger_repo
        .expect_instances_by_action()
        .returning(move || Ok(by_action.clone().into_iter().collect()));
    trigger_repo
        .expect_list_for_action()
        .returning(move |id| Ok(triggers.get(&id).cloned().unwrap_or_default()));

    OverlayWiringService::new(
        Arc::new(action_repo),
        Arc::new(MockQueueRepo::new()),
        Arc::new(trigger_repo),
    )
}

fn seeded_service() -> OverlayWiringService {
    service_over(vec![
        (
            action(DIRECT, true, vec![send(OVERLAY, true)]),
            vec![trigger("a raid"), trigger("a follow")],
        ),
        (
            action(
                NESTED,
                true,
                vec![then_branch(vec![send(OVERLAY, true)], true)],
            ),
            vec![trigger("a cheer")],
        ),
        (
            action(SHUT_OFF, false, vec![send(OVERLAY, true)]),
            Vec::new(),
        ),
        (
            action(
                "sends to another overlay",
                true,
                vec![send(OTHER_OVERLAY, true)],
            ),
            vec![trigger("a sub")],
        ),
        (
            action(
                "names its overlay with a variable",
                true,
                vec![send("%overlay%", true)],
            ),
            vec![trigger("a chat message")],
        ),
        (
            action("has a switched-off send", true, vec![send(OVERLAY, false)]),
            Vec::new(),
        ),
    ])
}

mod send_targets {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::top_level(vec![send(OVERLAY, true)])]
    #[case::inside_then_branch(vec![then_branch(vec![send(OVERLAY, true)], true)])]
    fn collects_target(#[case] steps: Vec<SubActionStep>) {
        assert_eq!(
            overlay_send_targets(&steps, &registry()),
            vec![overlay(OVERLAY)]
        );
    }

    #[test]
    fn skips_live_send_inside_disabled_branch() {
        let steps = vec![then_branch(vec![send(OVERLAY, true)], false)];

        assert_eq!(overlay_send_targets(&steps, &registry()), Vec::new());
    }

    #[test]
    fn percent_closing_no_variable_is_plain_identity() {
        assert_eq!(
            overlay_send_targets(&[send("100%", true)], &registry()),
            vec![overlay("100%")]
        );
    }

    #[rstest]
    #[case::never_picked(None)]
    #[case::cleared(Some(Variant::String(String::new())))]
    #[case::only_spaces(Some(Variant::String("   ".to_owned())))]
    #[case::only_tab_and_newline(Some(Variant::String("\t\n".to_owned())))]
    #[case::number(Some(Variant::Int(7)))]
    #[case::boolean(Some(Variant::Bool(true)))]
    #[case::array(Some(Variant::Array(Vec::new())))]
    fn skips_blank_or_non_string_target(#[case] target: Option<Variant>) {
        assert_eq!(
            overlay_send_targets(&[send_value(target, true)], &registry()),
            Vec::new()
        );
    }

    #[test]
    fn trims_target_to_sent_identity() {
        assert_eq!(
            overlay_send_targets(&[send("  goal-box \n", true)], &registry()),
            vec![overlay(OVERLAY)],
        );
    }

    #[test]
    fn keeps_every_send_in_depth_first_order() {
        let steps = vec![
            send(OVERLAY, true),
            then_branch(vec![send(OTHER_OVERLAY, true), send(OVERLAY, true)], true),
            send(OVERLAY, true),
        ];

        assert_eq!(
            overlay_send_targets(&steps, &registry()),
            vec![
                overlay(OVERLAY),
                overlay(OTHER_OVERLAY),
                overlay(OVERLAY),
                overlay(OVERLAY),
            ],
        );
    }

    mod unregistered_kind {
        use super::*;

        #[test]
        fn send_still_yields_its_target() {
            assert_eq!(
                overlay_send_targets(&[send(OVERLAY, true)], &SubActionRegistry::new()),
                vec![overlay(OVERLAY)],
            );
        }

        #[test]
        fn container_declares_no_chains_to_walk() {
            assert_eq!(
                overlay_send_targets(
                    &[then_branch(vec![send(OVERLAY, true)], true)],
                    &SubActionRegistry::new()
                ),
                Vec::new(),
            );
        }
    }

    mod templated_target {
        use super::*;

        const TEMPLATED: &str = "%overlay%";

        #[test]
        fn stays_unresolved() {
            assert_eq!(
                overlay_send_targets(&[send(TEMPLATED, true)], &registry()),
                vec![OverlaySendTarget::Unresolved(TEMPLATED.to_owned())]
            );
        }

        #[rstest]
        #[case::template_text(TEMPLATED)]
        #[case::variable_name("overlay")]
        fn feeds_no_overlay(#[case] query: &str) {
            assert!(!feeds_overlay(&[send(TEMPLATED, true)], &registry(), query));
        }
    }
}

mod feeds_overlay_query {
    use super::*;
    use rstest::rstest;

    #[rstest]
    #[case::exact_identity(OVERLAY, true)]
    #[case::prefix("goal", false)]
    #[case::longer_identity("goal-boxes", false)]
    #[case::other_case("Goal-Box", false)]
    #[case::empty("", false)]
    fn matches_only_whole_stored_identity(#[case] query: &str, #[case] expected: bool) {
        assert_eq!(
            feeds_overlay(&[send(OVERLAY, true)], &registry(), query),
            expected
        );
    }

    #[test]
    fn matches_trimmed_target() {
        assert!(feeds_overlay(
            &[send("  goal-box \n", true)],
            &registry(),
            OVERLAY
        ));
    }
}

mod send_literals {
    use super::*;

    #[test]
    fn live_in_one_production_file() {
        let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("the crate sits under the workspace crates directory")
            .to_path_buf();
        let owner = crates_dir.join("forge-overlay/src/catalog/send_step.rs");

        let mut sources = Vec::new();
        collect_rust_sources(&crates_dir, &mut sources);
        assert!(
            sources.contains(&owner),
            "the walk never reached the owning file",
        );

        for constant in [OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY] {
            let needle = format!("{0}{constant}{0}", '"');
            let holders: BTreeSet<&PathBuf> = sources
                .iter()
                .filter(|path| {
                    fs::read_to_string(path).is_ok_and(|source| source.contains(&needle))
                })
                .collect();
            assert_eq!(
                holders,
                BTreeSet::from([&owner]),
                "{constant} must be spelled out in one production file only",
            );
        }
    }
}

mod overlay_feeds {
    use super::*;

    #[tokio::test]
    async fn lists_only_actions_whose_live_steps_name_overlay() {
        let feeds = seeded_service()
            .overlay_feeds(&OverlayId::new(OVERLAY), &registry())
            .await
            .expect("the seeded repositories answer");

        assert_eq!(
            feeds
                .iter()
                .map(|feed| feed.action_name.as_str())
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([DIRECT, NESTED, SHUT_OFF]),
        );
    }

    #[tokio::test]
    async fn carries_each_actions_triggers_and_switched_off_state() {
        let feeds = seeded_service()
            .overlay_feeds(&OverlayId::new(OVERLAY), &registry())
            .await
            .expect("the seeded repositories answer");

        let carried: BTreeMap<&str, (bool, Vec<&str>)> = feeds
            .iter()
            .map(|feed| {
                (
                    feed.action_name.as_str(),
                    (
                        feed.action_enabled,
                        feed.triggers
                            .iter()
                            .map(|instance| instance.name.as_str())
                            .collect(),
                    ),
                )
            })
            .collect();

        assert_eq!(
            carried,
            BTreeMap::from([
                (DIRECT, (true, vec!["a raid", "a follow"])),
                (NESTED, (true, vec!["a cheer"])),
                (SHUT_OFF, (false, Vec::new())),
            ]),
        );
    }
}
