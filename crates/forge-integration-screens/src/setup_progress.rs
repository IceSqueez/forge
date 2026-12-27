use forge_platform_core::{SetupProgress, SetupStep};
use futures_util::StreamExt as _;
use tokio::sync::mpsc;

pub(crate) async fn settled_step(mut progress: SetupProgress) -> Option<SetupStep> {
    let mut last = None;
    while let Some(step) = progress.next().await {
        let settled = step.is_settled();
        last = Some(step);
        if settled {
            break;
        }
    }
    last
}

pub(crate) fn steps_on_runtime(
    handle: &tokio::runtime::Handle,
    mut progress: SetupProgress,
) -> mpsc::UnboundedReceiver<SetupStep> {
    let (steps, received) = mpsc::unbounded_channel();
    drop(handle.spawn(async move {
        loop {
            tokio::select! {
                () = steps.closed() => return,
                step = progress.next() => {
                    let Some(step) = step else { return };
                    if steps.send(step).is_err() {
                        return;
                    }
                }
            }
        }
    }));
    received
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use forge_platform_core::{IntegrationSetup, SetupDraft, SetupSuccess};
    use forge_test_support::HANG_GUARD;
    use futures_util::stream;

    use super::*;
    use crate::test_support::ScriptedSetup;

    #[tokio::test]
    async fn forwards_every_step_until_progress_ends() {
        let steps = [
            SetupStep::Busy,
            SetupStep::Succeeded(SetupSuccess::default()),
        ];
        let mut received = steps_on_runtime(
            &tokio::runtime::Handle::current(),
            SetupProgress::new(stream::iter(steps.clone())),
        );

        let mut forwarded = Vec::new();
        while let Some(step) = tokio::time::timeout(HANG_GUARD, received.recv())
            .await
            .expect("forwarding ended within the hang guard")
        {
            forwarded.push(step);
        }

        assert_eq!(forwarded, steps);
    }

    #[tokio::test]
    async fn drops_progress_once_receiver_is_gone() {
        let setup = ScriptedSetup::committing([SetupStep::Busy]);
        let progress = Arc::clone(&setup).commit(SetupDraft::default());
        let mut received = steps_on_runtime(&tokio::runtime::Handle::current(), progress);
        tokio::time::timeout(HANG_GUARD, received.recv())
            .await
            .expect("first step forwarded within the hang guard");

        drop(received);

        let dropped = tokio::time::timeout(HANG_GUARD, async {
            while !setup.commit_dropped() {
                tokio::task::yield_now().await;
            }
        })
        .await;

        assert!(dropped.is_ok(), "progress outlived its receiver");
    }
}
