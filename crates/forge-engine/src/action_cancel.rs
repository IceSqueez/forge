use forge_types::{ActionId, RecoverMutex};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use forge_registry::CancelSignal;

#[derive(Clone, Default)]
pub struct ActionCancelRegistry {
    inner: Arc<Mutex<RegistryInner>>,
}

#[derive(Default)]
struct RegistryInner {
    next_exec_id: u64,
    by_action: HashMap<ActionId, HashMap<u64, CancelSignal>>,
}

impl ActionCancelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, action_id: ActionId, signal: CancelSignal) -> u64 {
        let mut inner = self.lock();
        let exec_id = inner.next_exec_id;
        inner.next_exec_id = inner.next_exec_id.wrapping_add(1);
        inner
            .by_action
            .entry(action_id)
            .or_default()
            .insert(exec_id, signal);
        exec_id
    }

    pub fn deregister(&self, action_id: ActionId, exec_id: u64) {
        let mut inner = self.lock();
        if let Some(execs) = inner.by_action.get_mut(&action_id) {
            execs.remove(&exec_id);
            if execs.is_empty() {
                inner.by_action.remove(&action_id);
            }
        }
    }

    pub fn cancel(&self, action_id: ActionId) -> usize {
        let inner = self.lock();
        match inner.by_action.get(&action_id) {
            Some(execs) => {
                for signal in execs.values() {
                    signal.cancel();
                }
                execs.len()
            }
            None => 0,
        }
    }

    pub fn cancel_all(&self) -> usize {
        let inner = self.lock();
        let mut count = 0;
        for execs in inner.by_action.values() {
            for signal in execs.values() {
                signal.cancel();
                count += 1;
            }
        }
        count
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryInner> {
        self.inner.lock_recover()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod cancel {
        use super::*;

        #[test]
        fn trips_only_signals_under_named_action() {
            let registry = ActionCancelRegistry::new();
            let a = ActionId::new();
            let b = ActionId::new();
            let (a1, a2, other) = (
                CancelSignal::new(),
                CancelSignal::new(),
                CancelSignal::new(),
            );
            registry.register(a, a1.clone());
            registry.register(a, a2.clone());
            registry.register(b, other.clone());

            registry.cancel(a);

            assert_eq!(
                [a1.is_cancelled(), a2.is_cancelled(), other.is_cancelled()],
                [true, true, false]
            );
        }

        #[test]
        fn returns_count_of_tripped_signals() {
            let registry = ActionCancelRegistry::new();
            let a = ActionId::new();
            registry.register(a, CancelSignal::new());
            registry.register(a, CancelSignal::new());
            registry.register(ActionId::new(), CancelSignal::new());

            assert_eq!(registry.cancel(a), 2);
        }

        #[test]
        fn returns_zero_when_registry_empty() {
            assert_eq!(ActionCancelRegistry::new().cancel(ActionId::new()), 0);
        }
    }

    mod cancel_all {
        use super::*;

        fn registry_with(signals: &[CancelSignal; 3]) -> ActionCancelRegistry {
            let registry = ActionCancelRegistry::new();
            let a = ActionId::new();
            registry.register(a, signals[0].clone());
            registry.register(a, signals[1].clone());
            registry.register(ActionId::new(), signals[2].clone());
            registry
        }

        #[test]
        fn trips_every_signal_across_actions() {
            let signals = [
                CancelSignal::new(),
                CancelSignal::new(),
                CancelSignal::new(),
            ];
            let registry = registry_with(&signals);

            registry.cancel_all();

            assert!(signals.iter().all(CancelSignal::is_cancelled));
        }

        #[test]
        fn returns_count_of_every_signal() {
            let signals = [
                CancelSignal::new(),
                CancelSignal::new(),
                CancelSignal::new(),
            ];

            assert_eq!(registry_with(&signals).cancel_all(), 3);
        }

        #[test]
        fn returns_zero_when_registry_empty() {
            assert_eq!(ActionCancelRegistry::new().cancel_all(), 0);
        }
    }

    mod deregister {
        use super::*;

        #[test]
        fn leaves_concurrent_run_of_same_action_cancellable() {
            let registry = ActionCancelRegistry::new();
            let action = ActionId::new();
            let finished = CancelSignal::new();
            let still_running = CancelSignal::new();
            let finished_exec = registry.register(action, finished.clone());
            registry.register(action, still_running.clone());

            registry.deregister(action, finished_exec);
            registry.cancel(action);

            assert_eq!(
                [still_running.is_cancelled(), finished.is_cancelled()],
                [true, false]
            );
        }
    }
}
