use forge_platform_core::{SetupProgress, SetupStep};
use futures_util::StreamExt as _;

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
