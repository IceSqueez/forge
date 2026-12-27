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
