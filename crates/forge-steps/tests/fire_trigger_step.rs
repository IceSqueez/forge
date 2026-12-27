#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use forge_engine::{QueueAdmission, SchedulerRequest};
use forge_events::EventSubscription;
use forge_events::test_support::NullPublisher;
use forge_registry::RunContext;
use forge_test_support::{code_of, failure_message, verbatim_arg};
use forge_types::{
    Action, ActionId, ArgStack, EventId, QueueId, SubActionConfig, SubActionOutcome, SubActionStep,
    TriggerInstanceId, Variant,
};
use rstest::rstest;

use crate::core_steps_rig::{CoreStepsRig, action_done, queue};

const FIRE: &str = "core.test.fire_trigger";
const TEST_KIND: &str = "test.kind";
const MARKER: &str = "synthetic-output-marker";

struct Fixture {
    rig: CoreStepsRig,
    queue_id: QueueId,
    events: EventSubscription,
}

async fn serial_fixture() -> Fixture {
    let queue_id = QueueId::new();
    let rig = CoreStepsRig::start(vec![queue(queue_id, 1)]).await;
    let events = rig.bus.subscribe();
    Fixture {
        rig,
        queue_id,
        events,
    }
}

fn set_global_step(name: &str, value: &str) -> SubActionStep {
    SubActionStep {
        kind_id: "core.globals.set".to_owned(),
        config: BTreeMap::from([
            ("name".to_owned(), Variant::String(name.to_owned())),
            ("value".to_owned(), Variant::String(value.to_owned())),
        ]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

impl Fixture {
    async fn save_action(&self, enabled: bool, global: &str, value: &str) -> ActionId {
        let id = ActionId::new();
        let action = Action {
            enabled,
            ..forge_test_support::sequential_action(
                id,
                "bound",
                self.queue_id,
                vec![set_global_step(global, value)],
            )
        };
        self.rig.dp.action_repo().save(&action).await.unwrap();
        id
    }

    async fn instance(&self, kind_id: &str, bound: &[ActionId]) -> TriggerInstanceId {
        let repo = self.rig.dp.trigger_instance_repo();
        let instance = repo.upsert_default(kind_id, "Test Trigger").await.unwrap();
        for action_id in bound {
            repo.link_action(*action_id, instance).await.unwrap();
        }
        instance
    }

    async fn fire(&self, instance_id: &str, override_outputs: Variant) -> SubActionOutcome {
        let config = SubActionConfig::from([
            (
                "trigger_instance_id".to_owned(),
                Variant::String(instance_id.to_owned()),
            ),
            ("override_outputs".to_owned(), override_outputs),
        ]);
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        self.rig.step(FIRE).execute(&config, &ctx).await.0.outcome
    }

    async fn global(&self, name: &str) -> Option<Variant> {
        self.rig.dp.globals_repo().get(name).await.unwrap()
    }

    async fn drain_queue(&mut self) {
        let barrier = self.save_action(true, "barrier_ran", "yes").await;
        self.rig
            .queues
            .dispatch(SchedulerRequest {
                queue_id: self.queue_id,
                action_id: barrier,
                trigger_event_id: EventId::new(),
                trigger_kind: None,
                manual_test: false,
                initial_args: ArgStack::new(),
                admission: QueueAdmission::default(),
            })
            .unwrap();
        assert!(action_done(&mut self.events, barrier).await);
    }
}

fn no_outputs() -> Variant {
    Variant::String(String::new())
}

mod bound_action {
    use super::*;

    #[rstest]
    #[case::object(Variant::Object(BTreeMap::from([(
        "out_key".to_owned(),
        Variant::String(MARKER.to_owned()),
    )])))]
    #[case::json_text(Variant::String(format!(r#"{{"out_key": "{MARKER}"}}"#)))]
    #[tokio::test]
    async fn runs_with_override_outputs_as_its_variables(#[case] outputs: Variant) {
        let mut fixture = serial_fixture().await;
        let bound = fixture.save_action(true, "captured", "%out_key%").await;
        let instance = fixture.instance(TEST_KIND, &[bound]).await;

        let outcome = fixture.fire(&instance.to_string(), outputs).await;
        assert!(action_done(&mut fixture.events, bound).await);

        assert_eq!(
            (outcome, fixture.global("captured").await),
            (
                SubActionOutcome::Success,
                Some(Variant::String(MARKER.to_owned()))
            )
        );
    }

    #[tokio::test]
    async fn runs_marked_with_chat_event_of_trigger_kind() {
        let mut fixture = serial_fixture().await;
        let bound = fixture
            .save_action(
                true,
                "captured",
                &format!("%{}%", forge_registry::CHAT_EVENT_VARIABLE),
            )
            .await;
        let instance = fixture
            .instance(forge_events::DONATION_RECEIVED_KIND, &[bound])
            .await;

        fixture.fire(&instance.to_string(), no_outputs()).await;
        assert!(action_done(&mut fixture.events, bound).await);

        assert_eq!(
            fixture.global("captured").await,
            Some(Variant::String(
                forge_registry::ChatEventKind::Donation.wire_id().to_owned()
            ))
        );
    }

    #[tokio::test]
    async fn disabled_action_still_reports_success() {
        let fixture = serial_fixture().await;
        let disabled = fixture.save_action(false, "disabled_ran", "yes").await;
        let instance = fixture.instance(TEST_KIND, &[disabled]).await;

        let outcome = fixture.fire(&instance.to_string(), no_outputs()).await;

        assert_eq!(outcome, SubActionOutcome::Success);
    }

    #[tokio::test]
    async fn none_dispatched_when_instance_has_no_bound_actions() {
        let mut fixture = serial_fixture().await;
        fixture.save_action(true, "trap_ran", "yes").await;
        let instance = fixture.instance(TEST_KIND, &[]).await;

        let outcome = fixture.fire(&instance.to_string(), no_outputs()).await;
        fixture.drain_queue().await;

        assert_eq!(
            (outcome, fixture.global("trap_ran").await),
            (SubActionOutcome::Success, None)
        );
    }
}

mod refusal {
    use super::*;

    #[tokio::test]
    async fn invalid_override_outputs_fail_naming_field_without_dispatch() {
        let mut fixture = serial_fixture().await;
        let bound = fixture.save_action(true, "captured", "%out_key%").await;
        let instance = fixture.instance(TEST_KIND, &[bound]).await;

        let outcome = fixture
            .fire(
                &instance.to_string(),
                Variant::String("object{0}".to_owned()),
            )
            .await;
        fixture.drain_queue().await;

        assert_eq!(
            (
                matches!(&outcome, SubActionOutcome::Failed(m) if forge_test_support::rejected_field(m) == Some("override_outputs")),
                fixture.global("captured").await
            ),
            (true, None),
            "{outcome:?}"
        );
    }

    #[tokio::test]
    async fn unknown_instance_fails_naming_it() {
        let fixture = serial_fixture().await;
        let missing = TriggerInstanceId::new();

        let outcome = fixture.fire(&missing.to_string(), no_outputs()).await;

        let refusal = failure_message(&outcome);
        assert_eq!(
            (code_of(refusal), verbatim_arg(refusal, "instance")),
            (
                "core.unknown_trigger_instance".to_owned(),
                Some(missing.to_string().as_str())
            )
        );
    }

    #[tokio::test]
    async fn unparseable_instance_id_fails_without_echoing_it() {
        let fixture = serial_fixture().await;

        let outcome = fixture
            .fire("not-an-instance-id-a-viewer-typed-this", no_outputs())
            .await;

        assert_eq!(
            outcome,
            SubActionOutcome::Failed(forge_registry::plain_field_problem(
                FIRE,
                "trigger_instance_id",
                "config.unknown_entry"
            ))
        );
    }
}
