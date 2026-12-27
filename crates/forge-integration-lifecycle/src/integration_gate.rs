use forge_types::{
    ArgStack, IntegrationAvailability, IntegrationId, RecoverMutex, SubActionConfig,
    SubActionOutcome, SubActionTelemetry,
};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

use forge_registry::{RunContext, StepTimer, SubActionRegistry, SubActionRunner};
use tokio::sync::Notify;

#[derive(Clone, Default)]
pub struct IntegrationGate {
    state: Arc<Mutex<GateState>>,
}

#[derive(Default)]
struct GateState {
    disabled: HashSet<IntegrationId>,
    next_step_id: u64,
    in_flight: HashMap<IntegrationId, HashMap<u64, Arc<Notify>>>,
}

impl IntegrationGate {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn disable(&self, integration: IntegrationId) -> usize {
        let mut state = self.lock();
        let cancelled = state.in_flight.remove(&integration).map_or(0, |steps| {
            for revoked in steps.values() {
                revoked.notify_one();
            }
            steps.len()
        });
        state.disabled.insert(integration);
        cancelled
    }

    pub fn enable(&self, integration: &IntegrationId) {
        self.lock().disabled.remove(integration);
    }

    pub fn is_disabled(&self, integration: &IntegrationId) -> bool {
        self.lock().disabled.contains(integration)
    }

    fn admit(&self, integration: &IntegrationId) -> Option<AdmittedStep> {
        let mut state = self.lock();
        if state.disabled.contains(integration) {
            return None;
        }
        let step_id = state.next_step_id;
        state.next_step_id = state.next_step_id.wrapping_add(1);
        let revoked = Arc::new(Notify::new());
        state
            .in_flight
            .entry(integration.clone())
            .or_default()
            .insert(step_id, Arc::clone(&revoked));
        Some(AdmittedStep {
            gate: self.clone(),
            integration: integration.clone(),
            step_id,
            revoked,
        })
    }

    fn release(&self, integration: &IntegrationId, step_id: u64) {
        let mut state = self.lock();
        if let Some(steps) = state.in_flight.get_mut(integration) {
            steps.remove(&step_id);
            if steps.is_empty() {
                state.in_flight.remove(integration);
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock_recover()
    }
}

impl IntegrationAvailability for IntegrationGate {
    fn is_disabled(&self, integration: &IntegrationId) -> bool {
        IntegrationGate::is_disabled(self, integration)
    }
}

struct AdmittedStep {
    gate: IntegrationGate,
    integration: IntegrationId,
    step_id: u64,
    revoked: Arc<Notify>,
}

impl Drop for AdmittedStep {
    fn drop(&mut self) {
        self.gate.release(&self.integration, self.step_id);
    }
}

pub fn step_owner(
    registry: &SubActionRegistry,
    runner: &dyn SubActionRunner,
    kind_id: &str,
    config: &SubActionConfig,
    arg_stack: &ArgStack,
) -> Option<IntegrationId> {
    registry
        .owning_integration(kind_id)
        .cloned()
        .or_else(|| runner.targeted_integration(config, arg_stack))
}

pub async fn run_gated_step<F>(
    gate: &IntegrationGate,
    owner: Option<&IntegrationId>,
    ctx: &RunContext<'_>,
    kind_id: &str,
    run: F,
) -> (SubActionTelemetry, Option<ArgStack>)
where
    F: Future<Output = (SubActionTelemetry, Option<ArgStack>)>,
{
    let Some(owner) = owner else {
        return run.await;
    };
    let timer = StepTimer::start(ctx, kind_id);
    let Some(admitted) = gate.admit(owner) else {
        return (
            timer.finish(SubActionOutcome::IntegrationDisabled(owner.clone())),
            None,
        );
    };
    tokio::select! {
        biased;
        () = admitted.revoked.notified() => (
            timer.finish(SubActionOutcome::IntegrationDisabled(owner.clone())),
            None,
        ),
        result = run => result,
    }
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::NullPublisher;
    use std::pin::pin;
    use std::sync::atomic::{AtomicBool, Ordering};

    use forge_types::EventId;
    use futures_util::FutureExt;
    use tokio::sync::oneshot;

    use super::*;

    struct DropFlag(Arc<AtomicBool>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    fn twitch() -> IntegrationId {
        IntegrationId::from_static("twitch")
    }

    fn kick() -> IntegrationId {
        IntegrationId::from_static("kick")
    }

    fn telemetry(ctx: &RunContext<'_>, outcome: SubActionOutcome) -> SubActionTelemetry {
        StepTimer::start(ctx, "test.step").finish(outcome)
    }

    async fn run_once(
        gate: &IntegrationGate,
        owner: Option<&IntegrationId>,
        ran: &AtomicBool,
    ) -> SubActionOutcome {
        let stack = ArgStack::new();
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
        let (tel, _) = run_gated_step(gate, owner, &ctx, "test.step", async {
            ran.store(true, Ordering::SeqCst);
            (telemetry(&ctx, SubActionOutcome::Success), None)
        })
        .await;
        tel.outcome
    }

    mod disabled_integration {
        use super::*;

        #[tokio::test]
        async fn step_fails_as_integration_disabled() {
            let gate = IntegrationGate::new();
            gate.disable(twitch());
            let ran = AtomicBool::new(false);

            let outcome = run_once(&gate, Some(&twitch()), &ran).await;

            assert_eq!(outcome, SubActionOutcome::IntegrationDisabled(twitch()));
        }

        #[tokio::test]
        async fn step_never_runs() {
            let gate = IntegrationGate::new();
            gate.disable(twitch());
            let ran = AtomicBool::new(false);

            run_once(&gate, Some(&twitch()), &ran).await;

            assert!(!ran.load(Ordering::SeqCst));
        }
    }

    #[tokio::test]
    async fn enabled_integration_step_runs_with_own_outcome() {
        let gate = IntegrationGate::new();
        gate.disable(kick());
        let ran = AtomicBool::new(false);

        let outcome = run_once(&gate, Some(&twitch()), &ran).await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert!(ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn core_step_runs_when_integrations_disabled() {
        let gate = IntegrationGate::new();
        gate.disable(twitch());
        let ran = AtomicBool::new(false);

        let outcome = run_once(&gate, None, &ran).await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert!(ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn re_enabling_admits_steps_again() {
        let gate = IntegrationGate::new();
        gate.disable(twitch());
        gate.enable(&twitch());
        let ran = AtomicBool::new(false);

        let outcome = run_once(&gate, Some(&twitch()), &ran).await;

        assert_eq!(outcome, SubActionOutcome::Success);
        assert!(!gate.is_disabled(&twitch()));
    }

    mod mid_flight_disable {
        use super::*;

        #[tokio::test]
        async fn cancels_running_step() {
            let gate = IntegrationGate::new();
            let owner = twitch();
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let dropped = Arc::new(AtomicBool::new(false));
            let guard = DropFlag(Arc::clone(&dropped));
            let (_never_tx, never_rx) = oneshot::channel::<()>();
            let mut step = pin!(run_gated_step(
                &gate,
                Some(&owner),
                &ctx,
                "test.step",
                async {
                    let _guard = guard;
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "only completion matters here"
                    )]
                    let _ = never_rx.await;
                    (telemetry(&ctx, SubActionOutcome::Success), None)
                },
            ));
            assert!(step.as_mut().now_or_never().is_none());

            let cancelled = gate.disable(twitch());
            let (tel, produced) = step.await;

            assert_eq!(cancelled, 1);
            assert_eq!(tel.outcome, SubActionOutcome::IntegrationDisabled(twitch()));
            assert!(produced.is_none());
            assert!(dropped.load(Ordering::SeqCst));
        }

        #[tokio::test]
        async fn leaves_other_integration_step_running() {
            let gate = IntegrationGate::new();
            let owner = twitch();
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let (release_tx, release_rx) = oneshot::channel::<()>();
            let mut step = pin!(run_gated_step(
                &gate,
                Some(&owner),
                &ctx,
                "test.step",
                async {
                    #[expect(
                        clippy::let_underscore_must_use,
                        reason = "only completion matters here"
                    )]
                    let _ = release_rx.await;
                    (telemetry(&ctx, SubActionOutcome::Success), None)
                },
            ));
            assert!(step.as_mut().now_or_never().is_none());

            let cancelled = gate.disable(kick());
            release_tx.send(()).unwrap();
            let (tel, _) = step.await;

            assert_eq!(cancelled, 0);
            assert_eq!(tel.outcome, SubActionOutcome::Success);
        }

        #[tokio::test]
        async fn cancels_every_step_of_integration() {
            let gate = IntegrationGate::new();
            let owner = twitch();
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let (_tx_a, rx_a) = oneshot::channel::<()>();
            let (_tx_b, rx_b) = oneshot::channel::<()>();
            let mut first = pin!(run_gated_step(&gate, Some(&owner), &ctx, "a", async {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "only completion matters here"
                )]
                let _ = rx_a.await;
                (telemetry(&ctx, SubActionOutcome::Success), None)
            }));
            let mut second = pin!(run_gated_step(&gate, Some(&owner), &ctx, "b", async {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "only completion matters here"
                )]
                let _ = rx_b.await;
                (telemetry(&ctx, SubActionOutcome::Success), None)
            }));
            assert!(first.as_mut().now_or_never().is_none());
            assert!(second.as_mut().now_or_never().is_none());

            assert_eq!(gate.disable(twitch()), 2);
            let (a, b) = tokio::join!(first, second);

            assert_eq!(a.0.outcome, SubActionOutcome::IntegrationDisabled(twitch()));
            assert_eq!(b.0.outcome, SubActionOutcome::IntegrationDisabled(twitch()));
        }
    }

    mod in_flight_set {
        use super::*;

        #[tokio::test]
        async fn releases_finished_step() {
            let gate = IntegrationGate::new();
            let ran = AtomicBool::new(false);
            run_once(&gate, Some(&twitch()), &ran).await;

            assert_eq!(gate.disable(twitch()), 0);
        }

        #[tokio::test]
        async fn releases_abandoned_step() {
            let gate = IntegrationGate::new();
            let owner = twitch();
            let stack = ArgStack::new();
            let ctx = RunContext::leaf(&stack, 0, EventId::new(), &NullPublisher);
            let (_never_tx, never_rx) = oneshot::channel::<()>();
            {
                let mut abandoned = pin!(run_gated_step(
                    &gate,
                    Some(&owner),
                    &ctx,
                    "test.step",
                    async {
                        #[expect(
                            clippy::let_underscore_must_use,
                            reason = "only completion matters here"
                        )]
                        let _ = never_rx.await;
                        (telemetry(&ctx, SubActionOutcome::Success), None)
                    },
                ));
                assert!(abandoned.as_mut().now_or_never().is_none());
            }

            assert_eq!(gate.disable(twitch()), 0);
        }
    }
}
