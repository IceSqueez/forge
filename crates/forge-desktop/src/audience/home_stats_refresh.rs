use std::sync::Arc;

use forge_registry::TriggerRegistry;
use forge_runtime::compute_stats;
use forge_storage::{DataProvider, GlobalsRepo};
use gpui::{AsyncApp, Entity};

use crate::audience::home_stats::HomeStats;

const DASHBOARD_RUN_WINDOW: time::Duration = time::Duration::hours(24);

pub(crate) async fn refresh_dashboard_stats(
    home_stats: Entity<HomeStats>,
    backend: Arc<dyn DataProvider>,
    trigger_registry: Arc<TriggerRegistry>,
    rt_handle: tokio::runtime::Handle,
    cx: &mut AsyncApp,
) {
    let actions = backend.action_repo();
    let globals: Arc<dyn GlobalsRepo> = backend.globals_repo();
    let history = backend.history_repo();
    let triggers = backend.trigger_instance_repo();
    let reply = crate::ui_base::async_bridge::on_runtime(&rt_handle, async move {
        compute_stats(
            &*actions,
            &*globals,
            &*history,
            &*triggers,
            &trigger_registry,
            time::OffsetDateTime::now_utc() - DASHBOARD_RUN_WINDOW,
        )
        .await
    });
    match reply.await {
        Ok(Ok(stats)) => {
            home_stats.update(cx, |stats_topic, cx| {
                if stats_topic.set_stats(stats) {
                    cx.notify();
                }
            });
        }
        Ok(Err(err)) => {
            tracing::warn!(error = %err, "home dashboard stats load failed");
        }
        Err(_) => {}
    }
}
