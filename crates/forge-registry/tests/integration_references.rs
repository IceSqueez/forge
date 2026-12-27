#![expect(clippy::expect_used, reason = "helpers outside #[test] functions")]

use std::collections::HashMap;

use forge_events::{DONATION_PROVIDER_CONFIG_KEY, DONATION_RECEIVED_KIND};
use forge_registry::{
    FormField, IntegrationReferences, ReferencingAction, SubActionRegistry, TriggerRegistry,
    tally_references,
};
use forge_types::{
    Action, IntegrationId, SubActionConfig, SubActionStep, TriggerInstance, Variant,
};

use rstest::rstest;

use crate::fakes::{FakeRunner, FakeTrigger, action, encode_chain, runner, step, trigger_of};

const TWITCH_SEND: &str = "twitch.chat.send";
const TWITCH_SHOUTOUT: &str = "twitch.shoutout";
const OBS_SCENE: &str = "obs.scene.set";
const CORE_LOG: &str = "core.log";
const TWITCH_CHAT: &str = "twitch.chat";
const OBS_SCENE_CHANGED: &str = "obs.scene.changed";
const CORE_TIMER: &str = "core.timer";
const NESTING_KIND: &str = "fake.container";
const NESTED_CHAIN_KEY: &str = "body";

fn sub_actions() -> SubActionRegistry {
    let mut registry = SubActionRegistry::new();
    registry
        .register(Box::new(FakeRunner {
            fields: vec![FormField::SubChain {
                key: NESTED_CHAIN_KEY,
                label: "Body",
            }],
            ..runner(NESTING_KIND)
        }))
        .expect("the container fake registers");
    for (kind, owner) in [
        (TWITCH_SEND, "twitch"),
        (TWITCH_SHOUTOUT, "twitch"),
        (OBS_SCENE, "obs"),
    ] {
        registry
            .owned_by(IntegrationId::from_static(owner))
            .register(Box::new(runner(kind)))
            .expect("every owned fake carries its own id");
    }
    registry
}

fn trigger_kinds() -> TriggerRegistry {
    let mut registry = TriggerRegistry::new();
    for (kind, owner) in [(TWITCH_CHAT, "twitch"), (OBS_SCENE_CHANGED, "obs")] {
        registry
            .owned_by(IntegrationId::from_static(owner))
            .register(Box::new(FakeTrigger {
                id: kind,
                variables: None,
            }))
            .expect("every owned fake carries its own id");
    }
    registry
        .register(Box::new(FakeTrigger {
            id: DONATION_RECEIVED_KIND,
            variables: None,
        }))
        .expect("the unowned donation fake carries its own id");
    registry
}

fn no_unowned_candidates(_: &str) -> Vec<IntegrationId> {
    Vec::new()
}

fn donation_services(kind_id: &str) -> Vec<IntegrationId> {
    if kind_id == DONATION_RECEIVED_KIND {
        vec![donatello(), monobank()]
    } else {
        Vec::new()
    }
}

fn tally(
    actions: &[Action],
    triggers: &[TriggerInstance],
) -> HashMap<IntegrationId, IntegrationReferences> {
    tally_references(
        actions,
        triggers,
        &sub_actions(),
        &trigger_kinds(),
        &no_unowned_candidates,
    )
}

fn owned(kind_id: &str, enabled: bool) -> SubActionStep {
    step(kind_id, SubActionConfig::new(), enabled)
}

fn container(body: Vec<SubActionStep>, enabled: bool) -> SubActionStep {
    step(
        NESTING_KIND,
        SubActionConfig::from([(NESTED_CHAIN_KEY.to_owned(), encode_chain(&body))]),
        enabled,
    )
}

fn referencing(action: &Action) -> ReferencingAction {
    ReferencingAction {
        id: action.id,
        name: action.name.clone(),
    }
}

fn twitch() -> IntegrationId {
    IntegrationId::new("twitch")
}

fn obs() -> IntegrationId {
    IntegrationId::new("obs")
}

fn donatello() -> IntegrationId {
    IntegrationId::new("donatello")
}

fn monobank() -> IntegrationId {
    IntegrationId::new("monobank")
}

fn trigger_counts(
    tally: HashMap<IntegrationId, IntegrationReferences>,
) -> HashMap<IntegrationId, usize> {
    tally
        .into_iter()
        .map(|(id, references)| (id, references.triggers))
        .collect()
}

fn donation_trigger(filter: Option<&str>) -> TriggerInstance {
    let mut trigger = trigger_of(DONATION_RECEIVED_KIND);
    if let Some(service) = filter {
        trigger.overrides.insert(
            DONATION_PROVIDER_CONFIG_KEY.to_owned(),
            Variant::String(service.to_owned()),
        );
    }
    trigger
}

mod actions {
    use super::*;

    #[test]
    fn step_buried_in_nested_chains_is_attributed_to_its_integration() {
        let raid = action(
            "Raid",
            vec![container(
                vec![container(vec![owned(TWITCH_SEND, true)], true)],
                true,
            )],
        );

        let tally = tally(std::slice::from_ref(&raid), &[]);

        assert_eq!(tally[&twitch()].actions, vec![referencing(&raid)]);
    }

    #[rstest]
    #[case::disabled_top_level_step(vec![owned(TWITCH_SEND, false)])]
    #[case::enabled_step_in_disabled_container(vec![container(vec![owned(TWITCH_SEND, true)], false)])]
    #[case::disabled_step_in_enabled_container(vec![container(vec![owned(TWITCH_SEND, false)], true)])]
    fn disabled_step_references_nothing(#[case] steps: Vec<SubActionStep>) {
        let tally = tally(&[action("Muted", steps)], &[]);

        assert!(!tally.contains_key(&twitch()));
    }

    #[test]
    fn action_using_one_integration_in_many_steps_is_listed_once() {
        let welcome = action(
            "Welcome",
            vec![
                owned(TWITCH_SEND, true),
                owned(TWITCH_SHOUTOUT, true),
                container(vec![owned(TWITCH_SEND, true)], true),
            ],
        );

        let tally = tally(std::slice::from_ref(&welcome), &[]);

        assert_eq!(tally[&twitch()].actions, vec![referencing(&welcome)]);
    }

    #[rstest]
    #[case::twitch(twitch())]
    #[case::obs(obs())]
    fn action_reaching_two_integrations_is_listed_under_each(#[case] id: IntegrationId) {
        let go_live = action(
            "Go live",
            vec![
                owned(OBS_SCENE, true),
                container(vec![owned(TWITCH_SEND, true)], true),
            ],
        );

        let tally = tally(std::slice::from_ref(&go_live), &[]);

        assert_eq!(tally[&id].actions, vec![referencing(&go_live)]);
    }

    #[test]
    fn same_named_actions_on_one_integration_each_carry_their_own_id_in_order() {
        let first = action("Shoutout", vec![owned(TWITCH_SEND, true)]);
        let second = action("Shoutout", vec![owned(TWITCH_SHOUTOUT, true)]);

        let tally = tally(&[first.clone(), second.clone()], &[]);

        assert_eq!(
            tally[&twitch()].actions,
            vec![referencing(&first), referencing(&second)]
        );
    }

    #[test]
    fn steps_no_integration_owns_reference_nothing() {
        let housekeeping = action(
            "Housekeeping",
            vec![
                owned(CORE_LOG, true),
                container(vec![owned(CORE_LOG, true)], true),
            ],
        );

        assert!(tally(&[housekeeping], &[]).is_empty());
    }
}

mod triggers {
    use super::*;

    #[test]
    fn count_toward_integration_owning_their_kind() {
        let triggers = [
            trigger_of(TWITCH_CHAT),
            trigger_of(TWITCH_CHAT),
            trigger_of(OBS_SCENE_CHANGED),
            trigger_of(CORE_TIMER),
        ];

        assert_eq!(
            trigger_counts(tally(&[], &triggers)),
            HashMap::from([(twitch(), 2), (obs(), 1)])
        );
    }

    #[rstest]
    #[case::no_filter(None, &["donatello", "monobank"])]
    #[case::empty_filter(Some(""), &["donatello", "monobank"])]
    #[case::blank_filter(Some("   "), &["donatello", "monobank"])]
    #[case::filter_naming_one_candidate(Some("monobank"), &["monobank"])]
    #[case::padded_filter(Some(" donatello "), &["donatello"])]
    #[case::filter_naming_no_candidate(Some("streamlabs"), &[])]
    fn unowned_trigger_counts_toward_candidates_its_service_filter_admits(
        #[case] filter: Option<&str>,
        #[case] admitted: &[&str],
    ) {
        let tally = tally_references(
            &[],
            &[donation_trigger(filter)],
            &sub_actions(),
            &trigger_kinds(),
            &donation_services,
        );

        let expected: HashMap<IntegrationId, usize> = admitted
            .iter()
            .map(|id| (IntegrationId::new(*id), 1))
            .collect();
        assert_eq!(trigger_counts(tally), expected);
    }

    #[test]
    fn owned_trigger_ignores_unowned_candidates() {
        let tally = tally_references(
            &[],
            &[trigger_of(TWITCH_CHAT)],
            &sub_actions(),
            &trigger_kinds(),
            &|_| vec![donatello()],
        );

        assert_eq!(trigger_counts(tally), HashMap::from([(twitch(), 1)]));
    }
}

#[test]
fn reference_total_counts_actions_plus_triggers() {
    let tally = tally(
        &[action("Clip", vec![owned(TWITCH_SEND, true)])],
        &[trigger_of(TWITCH_CHAT)],
    );

    assert_eq!(tally[&twitch()].total(), 2);
}
