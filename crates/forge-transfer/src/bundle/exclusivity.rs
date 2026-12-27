use std::sync::Arc;

use tokio::sync::watch;

#[derive(Debug, Clone)]
pub struct TransferExclusivity {
    held: Arc<watch::Sender<bool>>,
}

#[derive(Debug)]
pub struct TransferGuard {
    held: Arc<watch::Sender<bool>>,
}

#[derive(Debug)]
pub struct TransferHeldWatch(watch::Receiver<bool>);

impl TransferHeldWatch {
    pub async fn changed(&mut self) -> Option<()> {
        self.0.changed().await.ok()
    }
}

impl Default for TransferExclusivity {
    fn default() -> Self {
        Self {
            held: Arc::new(watch::Sender::new(false)),
        }
    }
}

impl TransferExclusivity {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self) -> Option<TransferGuard> {
        let acquired = self.held.send_if_modified(|held| {
            let was_free = !*held;
            *held = true;
            was_free
        });
        acquired.then(|| TransferGuard {
            held: Arc::clone(&self.held),
        })
    }

    pub async fn acquire_when_free(&self) -> TransferGuard {
        let mut held = self.held.subscribe();
        loop {
            if let Some(guard) = self.try_acquire() {
                return guard;
            }
            drop(held.wait_for(|held| !*held).await);
        }
    }

    pub fn is_held(&self) -> bool {
        *self.held.borrow()
    }

    pub fn watch_held(&self) -> TransferHeldWatch {
        TransferHeldWatch(self.held.subscribe())
    }
}

impl Drop for TransferGuard {
    fn drop(&mut self) {
        self.held.send_replace(false);
    }
}

#[cfg(test)]
mod tests {
    use super::TransferExclusivity;

    const SCHEDULER_TURNS: usize = 8;

    async fn let_waiters_run() {
        for _ in 0..SCHEDULER_TURNS {
            tokio::task::yield_now().await;
        }
    }

    mod try_acquire {
        use super::*;

        #[test]
        fn fails_while_guard_held() {
            let exclusivity = TransferExclusivity::new();
            let _guard = exclusivity.try_acquire();

            assert!(exclusivity.try_acquire().is_none());
        }
    }

    mod clones {
        use super::*;

        #[test]
        fn block_each_other_while_guard_held() {
            let scheduler = TransferExclusivity::new();
            let manual = scheduler.clone();
            let _guard = scheduler.try_acquire().unwrap();

            assert_eq!(
                (manual.is_held(), manual.try_acquire().is_some()),
                (true, false)
            );
        }

        #[test]
        fn acquire_after_guard_dropped() {
            let scheduler = TransferExclusivity::new();
            let manual = scheduler.clone();
            drop(scheduler.try_acquire().unwrap());

            assert_eq!(
                (manual.is_held(), manual.try_acquire().is_some()),
                (false, true)
            );
        }
    }

    mod acquire_when_free {
        use super::*;

        #[tokio::test]
        async fn takes_free_exclusivity_at_once() {
            let exclusivity = TransferExclusivity::new();

            let _guard = exclusivity.acquire_when_free().await;

            assert!(exclusivity.try_acquire().is_none());
        }

        #[tokio::test]
        async fn stays_parked_while_held() {
            let exclusivity = TransferExclusivity::new();
            let _running = exclusivity.try_acquire().unwrap();
            let waiting = exclusivity.clone();
            let waiter = tokio::spawn(async move { waiting.acquire_when_free().await });

            let_waiters_run().await;

            assert!(!waiter.is_finished());
        }

        #[tokio::test]
        async fn takes_guard_on_release() {
            let exclusivity = TransferExclusivity::new();
            let running = exclusivity.try_acquire().unwrap();
            let waiting = exclusivity.clone();
            let waiter = tokio::spawn(async move { waiting.acquire_when_free().await });
            let_waiters_run().await;

            drop(running);
            let _taken = waiter.await.unwrap();

            assert!(exclusivity.try_acquire().is_none());
        }

        #[tokio::test]
        async fn keeps_waiting_when_beaten_to_release() {
            let exclusivity = TransferExclusivity::new();
            let first = exclusivity.try_acquire().unwrap();
            let waiting = exclusivity.clone();
            let waiter = tokio::spawn(async move { waiting.acquire_when_free().await });
            let_waiters_run().await;

            drop(first);
            let regrabbed = exclusivity.try_acquire().unwrap();
            let_waiters_run().await;
            let parked_after_losing = !waiter.is_finished();
            drop(regrabbed);
            let _taken = waiter.await.unwrap();

            assert_eq!((parked_after_losing, exclusivity.is_held()), (true, true));
        }

        #[tokio::test]
        async fn hands_guard_to_one_waiter_per_release() {
            let exclusivity = TransferExclusivity::new();
            let running = exclusivity.try_acquire().unwrap();
            let spawn_waiter = |exclusivity: TransferExclusivity| {
                tokio::spawn(async move { exclusivity.acquire_when_free().await })
            };
            let first = spawn_waiter(exclusivity.clone());
            let second = spawn_waiter(exclusivity.clone());
            let_waiters_run().await;

            drop(running);
            let_waiters_run().await;
            let finished_after_one_release =
                usize::from(first.is_finished()) + usize::from(second.is_finished());
            let (winner, loser) = if first.is_finished() {
                (first, second)
            } else {
                (second, first)
            };
            drop(winner.await.unwrap());
            let _last = loser.await.unwrap();

            assert_eq!(
                (finished_after_one_release, exclusivity.is_held()),
                (1, true)
            );
        }
    }

    mod watch_held {
        use super::*;

        async fn signalled(watch: &mut super::super::TransferHeldWatch) -> bool {
            tokio::select! {
                biased;
                changed = watch.changed() => changed.is_some(),
                () = std::future::ready(()) => false,
            }
        }

        #[tokio::test]
        async fn signals_on_acquire() {
            let exclusivity = TransferExclusivity::new();
            let mut watch = exclusivity.watch_held();

            let _guard = exclusivity.try_acquire().unwrap();

            assert_eq!(
                (signalled(&mut watch).await, exclusivity.is_held()),
                (true, true)
            );
        }

        #[tokio::test]
        async fn signals_on_release() {
            let exclusivity = TransferExclusivity::new();
            let mut watch = exclusivity.watch_held();
            let guard = exclusivity.try_acquire().unwrap();
            signalled(&mut watch).await;

            drop(guard);

            assert_eq!(
                (signalled(&mut watch).await, exclusivity.is_held()),
                (true, false)
            );
        }

        #[tokio::test]
        async fn stays_quiet_while_idle() {
            let exclusivity = TransferExclusivity::new();
            let mut watch = exclusivity.watch_held();

            assert!(!signalled(&mut watch).await);
        }

        #[tokio::test]
        async fn stays_quiet_on_refused_take() {
            let exclusivity = TransferExclusivity::new();
            let mut watch = exclusivity.watch_held();
            let _guard = exclusivity.try_acquire().unwrap();
            signalled(&mut watch).await;

            let refused = exclusivity.try_acquire();

            assert_eq!(
                (refused.is_none(), signalled(&mut watch).await),
                (true, false)
            );
        }

        #[tokio::test]
        async fn reports_final_held_state_after_burst() {
            let exclusivity = TransferExclusivity::new();
            let mut watch = exclusivity.watch_held();

            drop(exclusivity.try_acquire().unwrap());
            let _again = exclusivity.try_acquire().unwrap();

            assert_eq!(
                (signalled(&mut watch).await, exclusivity.is_held()),
                (true, true)
            );
        }

        #[tokio::test]
        async fn signals_when_waiter_takes_guard() {
            let exclusivity = TransferExclusivity::new();
            let mut watch = exclusivity.watch_held();

            let _guard = exclusivity.acquire_when_free().await;

            assert!(signalled(&mut watch).await);
        }
    }
}
