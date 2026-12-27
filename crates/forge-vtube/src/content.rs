use forge_types::RecoverRwLock;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use tokio::sync::{broadcast, mpsc};

use forge_platform_core::Tone;
use forge_platform_core::{
    AtomicConnectionState, BuiltinContent, CollectionRevisions, DetailSection, HealthDelta,
    SectionIcon,
};

use crate::client::VTubeClient;
use crate::error::VTubeError;
use crate::health::{
    EXPRESSIONS_METRIC, HealthSnapshot, ITEMS_METRIC, MODEL_METRIC, expressions_value, items_value,
    model_value,
};
use crate::vocabulary::labels;
use crate::vts::message_type::{
    API_STATE_REQUEST, AVAILABLE_MODELS_REQUEST, CURRENT_MODEL_REQUEST, EXPRESSION_STATE_REQUEST,
    HOTKEYS_IN_CURRENT_MODEL_REQUEST, ITEM_LIST_REQUEST,
};
use crate::vts::protocol::check_response;
use crate::vts::request::{PendingRequest, ReqTxSlot, round_trip};

const CATALOG_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub(crate) struct ContentSnapshot {
    pub(crate) models: Vec<ModelItem>,
    pub(crate) current_model_id: Option<String>,
    pub(crate) current_model_param_count: Option<u32>,
    pub(crate) hotkeys: Vec<HotkeyItem>,
    pub(crate) expressions: Vec<ExpressionItem>,
    pub(crate) item_count: Option<u32>,
    pub(crate) signal: crate::catalog::CatalogSignal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelItem {
    pub(crate) id: String,
    pub(crate) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HotkeyItem {
    pub(crate) id: String,
    pub(crate) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExpressionItem {
    pub(crate) name: String,
    pub(crate) file: String,
    pub(crate) active: bool,
}

#[derive(Clone)]
pub(crate) struct ContentNotifier {
    model_changed_tx: mpsc::UnboundedSender<()>,
    items_changed_tx: mpsc::UnboundedSender<()>,
}

impl ContentNotifier {
    pub(crate) fn new() -> (
        Self,
        mpsc::UnboundedReceiver<()>,
        mpsc::UnboundedReceiver<()>,
    ) {
        let (model_changed_tx, model_changed_rx) = mpsc::unbounded_channel();
        let (items_changed_tx, items_changed_rx) = mpsc::unbounded_channel();
        (
            Self {
                model_changed_tx,
                items_changed_tx,
            },
            model_changed_rx,
            items_changed_rx,
        )
    }

    #[cfg(test)]
    pub(crate) fn noop() -> Self {
        let (model_changed_tx, _) = mpsc::unbounded_channel();
        let (items_changed_tx, _) = mpsc::unbounded_channel();
        Self {
            model_changed_tx,
            items_changed_tx,
        }
    }

    pub(crate) fn notify_items_changed(&self) {
        send_refresh(&self.items_changed_tx);
    }

    pub(crate) fn items_changed_sender(&self) -> mpsc::UnboundedSender<()> {
        self.items_changed_tx.clone()
    }

    pub(crate) fn notify_model_changed(&self) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the model watcher may already have stopped"
        )]
        let _ = self.model_changed_tx.send(());
    }
}

fn send_refresh(items_changed_tx: &mpsc::UnboundedSender<()>) {
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the catalog task may already have stopped"
    )]
    let _ = items_changed_tx.send(());
}

async fn current_sender(slot: &ReqTxSlot) -> mpsc::UnboundedSender<PendingRequest> {
    slot.lock().await.clone()
}

pub(crate) fn spawn_content_task(
    snap: Arc<RwLock<ContentSnapshot>>,
    req_tx: ReqTxSlot,
    model_changed_rx: mpsc::UnboundedReceiver<()>,
    items_changed_tx: mpsc::UnboundedSender<()>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run_content_task(
        snap,
        req_tx,
        model_changed_rx,
        items_changed_tx,
    ))
}

async fn run_content_task(
    snap: Arc<RwLock<ContentSnapshot>>,
    req_tx: ReqTxSlot,
    mut model_changed_rx: mpsc::UnboundedReceiver<()>,
    items_changed_tx: mpsc::UnboundedSender<()>,
) {
    refresh_models_and_hotkeys(&snap, &current_sender(&req_tx).await).await;

    while let Some(()) = model_changed_rx.recv().await {
        refresh_models_and_hotkeys(&snap, &current_sender(&req_tx).await).await;
        send_refresh(&items_changed_tx);
    }
}

pub(crate) fn spawn_catalog_metrics_task(
    content_state: Arc<RwLock<ContentSnapshot>>,
    health_state: Arc<RwLock<HealthSnapshot>>,
    connection: Arc<AtomicConnectionState>,
    req_tx: ReqTxSlot,
    health_tx: broadcast::Sender<HealthDelta>,
    items_changed_rx: mpsc::UnboundedReceiver<()>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run_catalog_metrics_task(
        content_state,
        health_state,
        connection,
        req_tx,
        health_tx,
        items_changed_rx,
    ))
}

async fn run_catalog_metrics_task(
    content_state: Arc<RwLock<ContentSnapshot>>,
    health_state: Arc<RwLock<HealthSnapshot>>,
    connection: Arc<AtomicConnectionState>,
    req_tx: ReqTxSlot,
    health_tx: broadcast::Sender<HealthDelta>,
    mut items_changed_rx: mpsc::UnboundedReceiver<()>,
) {
    let mut last_param_count: Option<Option<u32>> = None;
    let mut last_model_id: Option<Option<String>> = None;

    let mut items_changed = false;
    loop {
        if connection.load().is_connected() {
            let tx = current_sender(&req_tx).await;
            report_expressions(&content_state, &tx, &health_tx).await;
            if items_changed {
                report_items(&content_state, &tx, &health_tx).await;
            }
        }

        let current_model_id = content_state
            .read()
            .map(|s| s.current_model_id.clone())
            .unwrap_or(None);
        if last_model_id != Some(current_model_id.clone()) {
            last_param_count = None;
        }
        last_model_id = Some(current_model_id);

        report_model_secondary(
            &content_state,
            &health_state,
            &health_tx,
            &mut last_param_count,
        );

        if items_changed_rx.recv().await.is_none() {
            return;
        }
        while items_changed_rx.try_recv().is_ok() {}
        items_changed = true;
    }
}

async fn report_expressions(
    snap: &Arc<RwLock<ContentSnapshot>>,
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
    health_tx: &broadcast::Sender<HealthDelta>,
) {
    let before = snap.read_recover().expressions.len();
    refresh_expressions(snap, req_tx).await;
    let after = snap.read_recover().expressions.len();
    if after != before {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = health_tx.send(HealthDelta {
            metric: EXPRESSIONS_METRIC,
            new_value: expressions_value(after),
        });
    }
}

async fn report_items(
    snap: &Arc<RwLock<ContentSnapshot>>,
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
    health_tx: &broadcast::Sender<HealthDelta>,
) {
    let before = snap.read_recover().item_count;
    refresh_items(snap, req_tx).await;
    let after = snap.read_recover().item_count;
    if after != before {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = health_tx.send(HealthDelta {
            metric: ITEMS_METRIC,
            new_value: items_value(after.map_or(0, u64::from)),
        });
    }
}

fn report_model_secondary(
    content_state: &Arc<RwLock<ContentSnapshot>>,
    health_state: &Arc<RwLock<HealthSnapshot>>,
    health_tx: &broadcast::Sender<HealthDelta>,
    last_param_count: &mut Option<Option<u32>>,
) {
    let param_count = content_state
        .read()
        .map(|s| s.current_model_param_count)
        .unwrap_or(None);
    if *last_param_count == Some(param_count) {
        return;
    }
    *last_param_count = Some(param_count);

    let health = health_state.read_recover();
    if !health.model_loaded || health.model_name.is_empty() {
        return;
    }
    let primary = health.model_name.clone();
    drop(health);

    #[expect(
        clippy::let_underscore_must_use,
        reason = "having no subscribers is a normal state"
    )]
    let _ = health_tx.send(HealthDelta {
        metric: MODEL_METRIC,
        new_value: model_value(&primary, param_count.map(u64::from)),
    });
}

async fn refresh_models_and_hotkeys(
    snap: &Arc<RwLock<ContentSnapshot>>,
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
) {
    if let Ok(data) = send_internal(req_tx, AVAILABLE_MODELS_REQUEST, serde_json::json!({})).await {
        let models: Vec<ModelItem> = data["availableModels"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|m| ModelItem {
                        id: m["modelID"].as_str().unwrap_or("").to_owned(),
                        name: m["modelName"].as_str().unwrap_or("").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        {
            let mut s = snap.write_recover();
            let changed = s.models != models;
            s.models = models;
            if changed {
                s.signal.bump();
            }
        }
    }

    if let Ok(data) = send_internal(req_tx, CURRENT_MODEL_REQUEST, serde_json::json!({})).await {
        let loaded = data["modelLoaded"].as_bool().unwrap_or(false);
        let current_id = loaded.then(|| data["modelID"].as_str().unwrap_or("").to_owned());
        let param_count = loaded
            .then(|| data["numberOfLive2DParameters"].as_u64())
            .flatten()
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
        {
            let mut s = snap.write_recover();
            let changed = s.current_model_id != current_id;
            s.current_model_id = current_id;
            s.current_model_param_count = param_count;
            if changed {
                s.signal.bump();
            }
        }
    }

    if let Ok(data) = send_internal(
        req_tx,
        HOTKEYS_IN_CURRENT_MODEL_REQUEST,
        serde_json::json!({}),
    )
    .await
    {
        let hotkeys: Vec<HotkeyItem> = data["availableHotkeys"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|h| HotkeyItem {
                        id: h["hotkeyID"].as_str().unwrap_or("").to_owned(),
                        name: h["name"].as_str().unwrap_or("").to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        {
            let mut s = snap.write_recover();
            let changed = s.hotkeys != hotkeys;
            s.hotkeys = hotkeys;
            if changed {
                s.signal.bump();
            }
        }
    }
}

async fn refresh_expressions(
    snap: &Arc<RwLock<ContentSnapshot>>,
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
) {
    let Ok(data) = send_internal(req_tx, EXPRESSION_STATE_REQUEST, serde_json::json!({})).await
    else {
        return;
    };
    let expressions: Vec<ExpressionItem> = data["expressions"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|e| ExpressionItem {
                    name: e["name"].as_str().unwrap_or("").to_owned(),
                    file: e["file"].as_str().unwrap_or("").to_owned(),
                    active: e["active"].as_bool().unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default();
    {
        let mut s = snap.write_recover();
        let changed = s.expressions != expressions;
        s.expressions = expressions;
        if changed {
            s.signal.bump();
        }
    }
}

async fn refresh_items(
    snap: &Arc<RwLock<ContentSnapshot>>,
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
) {
    let Ok(data) = send_internal(
        req_tx,
        ITEM_LIST_REQUEST,
        serde_json::json!({
            "includeAvailableSpots": false,
            "includeItemInstancesInScene": false,
            "includeAvailableItemFiles": false,
        }),
    )
    .await
    else {
        return;
    };
    let item_count = data["itemsInSceneCount"]
        .as_u64()
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    {
        let mut s = snap.write_recover();
        let changed = s.item_count != item_count;
        s.item_count = item_count;
        if changed {
            s.signal.bump();
        }
    }
}

pub(crate) fn spawn_version_fetch(
    req_tx: ReqTxSlot,
    vtube_version: Arc<OnceLock<String>>,
    status: Arc<AtomicConnectionState>,
    mut connected_rx: mpsc::UnboundedReceiver<()>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while connected_rx.recv().await.is_some() {
            if vtube_version.get().is_some() {
                continue;
            }
            let tx = current_sender(&req_tx).await;
            if let Ok(data) = send_internal(&tx, API_STATE_REQUEST, serde_json::json!({})).await
                && let Some(version) = data["vTubeStudioVersion"].as_str()
                && vtube_version.set(version.to_owned()).is_ok()
            {
                status.mark_status_changed();
            }
        }
    })
}

async fn send_internal(
    req_tx: &mpsc::UnboundedSender<PendingRequest>,
    msg_type: &str,
    data: serde_json::Value,
) -> Result<serde_json::Value, VTubeError> {
    round_trip(req_tx, msg_type, data, CATALOG_REQUEST_TIMEOUT)
        .await
        .and_then(|reply| check_response(&reply).map(|()| reply))
        .inspect_err(|error| tracing::debug!(msg_type, %error, "catalog refresh failed"))
}

impl BuiltinContent for VTubeClient {
    fn sections(&self) -> Vec<DetailSection> {
        let snap = self.content.state.read_recover().clone();

        let expression_names: Vec<String> = snap
            .expressions
            .iter()
            .map(|e| {
                if e.name.is_empty() {
                    e.file.clone()
                } else {
                    e.name.clone()
                }
            })
            .collect();

        let expressions = DetailSection::ChipGrid {
            title: labels::AVAILABLE_EXPRESSIONS.into(),
            icon: SectionIcon::new("mood-smile"),
            icon_tint: Some(Tone::Highlight),
            chip_icon: SectionIcon::new("mood-smile"),
            items: expression_names,
        };
        vec![expressions]
    }

    fn content_revisions(&self) -> Option<CollectionRevisions> {
        Some(self.catalog_signal().revisions())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rstest::rstest;
    use serde_json::json;
    use tokio::sync::mpsc;

    use forge_events::ConnectionState;
    use forge_platform_core::{
        BuiltinContent, BuiltinHealth, CollectionRevisions, DetailSection, HealthMetricId,
        HealthValue,
    };

    use super::*;
    use crate::client::VTubeClient;
    use crate::client::tests::wait_for;

    const HANG_GUARD: tokio::time::Duration = tokio::time::Duration::from_secs(30);

    fn status() -> Arc<AtomicConnectionState> {
        Arc::new(AtomicConnectionState::new(ConnectionState::Connected))
    }

    fn client() -> VTubeClient {
        VTubeClient::new_for_test("ws://127.0.0.1:8001/")
    }

    fn connected_client() -> VTubeClient {
        let c = client();
        c.state.store(ConnectionState::Connected);
        c
    }

    fn empty_snapshot() -> Arc<RwLock<ContentSnapshot>> {
        Arc::new(RwLock::new(ContentSnapshot::default()))
    }

    async fn mock_sequential_handler(
        mut rx: mpsc::UnboundedReceiver<PendingRequest>,
        responses: Vec<serde_json::Value>,
    ) {
        for data in responses {
            if let Some(req) = rx.recv().await {
                answer(req, data);
            }
        }
    }

    fn serve(
        rx: mpsc::UnboundedReceiver<PendingRequest>,
        responses: Vec<serde_json::Value>,
    ) -> tokio::sync::oneshot::Receiver<()> {
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            mock_sequential_handler(rx, responses).await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the receiver may already be gone"
            )]
            let _ = done_tx.send(());
        });
        done_rx
    }

    async fn await_served(done_rx: tokio::sync::oneshot::Receiver<()>) {
        tokio::time::timeout(HANG_GUARD, done_rx)
            .await
            .expect("mock VTS handler must serve every queued response")
            .expect("mock VTS handler must not be dropped");
    }

    async fn refresh_models_served(
        snap: &Arc<RwLock<ContentSnapshot>>,
        responses: Vec<serde_json::Value>,
    ) {
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let done = serve(req_rx, responses);
        refresh_models_and_hotkeys(snap, &req_tx).await;
        await_served(done).await;
    }

    fn answer(request: PendingRequest, data: serde_json::Value) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = request.respond_to.send(data);
    }

    fn slot_of(req_tx: mpsc::UnboundedSender<PendingRequest>) -> ReqTxSlot {
        Arc::new(tokio::sync::Mutex::new(req_tx))
    }

    fn model(id: &str, name: &str) -> ModelItem {
        ModelItem {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn hotkey(id: &str, name: &str) -> HotkeyItem {
        HotkeyItem {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn set_loaded_model(c: &VTubeClient, name: &str, param_count: Option<u32>) {
        {
            let mut s = c.health.state.write_recover();
            s.model_loaded = true;
            s.model_name = name.to_owned();
        }
        c.content.state.write_recover().current_model_param_count = param_count;
    }

    async fn signalled(changes: &mut CollectionRevisions) -> bool {
        tokio::time::timeout(tokio::time::Duration::from_secs(1), changes.changed())
            .await
            .is_ok()
    }

    fn revision_moved(revisions: &mut CollectionRevisions) -> bool {
        futures_util::FutureExt::now_or_never(revisions.changed()).is_some()
    }

    mod catalog_refresh {
        use super::*;

        #[tokio::test]
        async fn fills_models_with_current_model() {
            let snap = empty_snapshot();

            refresh_models_served(
                &snap,
                vec![
                    json!({
                        "availableModels": [
                            { "modelID": "m1", "modelName": "Avatar1" },
                            { "modelID": "m2", "modelName": "Avatar2" }
                        ]
                    }),
                    json!({ "modelLoaded": true, "modelID": "m1" }),
                    json!({ "availableHotkeys": [] }),
                ],
            )
            .await;

            let s = snap.read().unwrap();
            let names: Vec<&str> = s.models.iter().map(|m| m.name.as_str()).collect();
            assert_eq!(
                (names, s.current_model_id.as_deref()),
                (vec!["Avatar1", "Avatar2"], Some("m1"))
            );
        }

        #[rstest]
        #[case::loaded(
            json!({ "modelLoaded": true, "modelID": "m1", "numberOfLive2DParameters": 37 }),
            Some(37)
        )]
        #[case::unloaded(
            json!({ "modelLoaded": false, "numberOfLive2DParameters": 37 }),
            None
        )]
        #[tokio::test]
        async fn captures_param_count_only_while_model_loaded(
            #[case] current_model: serde_json::Value,
            #[case] expected: Option<u32>,
        ) {
            let snap = empty_snapshot();

            refresh_models_served(
                &snap,
                vec![
                    json!({ "availableModels": [] }),
                    current_model,
                    json!({ "availableHotkeys": [] }),
                ],
            )
            .await;

            assert_eq!(snap.read().unwrap().current_model_param_count, expected);
        }

        #[rstest]
        #[case::same_lists(
            vec![json!({ "modelID": "m1", "modelName": "Avatar" })],
            vec![json!({ "hotkeyID": "h1", "name": "Wave" })],
            false
        )]
        #[case::hotkey_renamed(
            vec![json!({ "modelID": "m1", "modelName": "Avatar" })],
            vec![json!({ "hotkeyID": "h1", "name": "Wave hello" })],
            true
        )]
        #[case::model_added(
            vec![
                json!({ "modelID": "m1", "modelName": "Avatar" }),
                json!({ "modelID": "m2", "modelName": "Other" }),
            ],
            vec![json!({ "hotkeyID": "h1", "name": "Wave" })],
            true
        )]
        #[tokio::test(start_paused = true)]
        async fn signals_catalog_change_only_when_list_differs(
            #[case] models: Vec<serde_json::Value>,
            #[case] hotkeys: Vec<serde_json::Value>,
            #[case] expected: bool,
        ) {
            let c = client();
            {
                let mut s = c.content.state.write().unwrap();
                s.models = vec![model("m1", "Avatar")];
                s.hotkeys = vec![hotkey("h1", "Wave")];
                s.current_model_id = Some("m1".to_owned());
            }
            let mut changes = forge_platform_core::BuiltinOptionSource::revisions(&c);

            refresh_models_served(
                &c.content.state,
                vec![
                    json!({ "availableModels": models }),
                    json!({ "modelLoaded": true, "modelID": "m1" }),
                    json!({ "availableHotkeys": hotkeys }),
                ],
            )
            .await;

            assert_eq!(signalled(&mut changes).await, expected);
        }

        #[tokio::test]
        async fn offers_hotkeys_by_hotkey_id() {
            let c = client();

            refresh_models_served(
                &c.content.state,
                vec![
                    json!({ "availableModels": [] }),
                    json!({ "modelLoaded": false }),
                    json!({
                        "availableHotkeys": [{ "hotkeyID": "6f2a-wave", "name": "Wave" }]
                    }),
                ],
            )
            .await;

            let offered = crate::option_source::hotkey_entries(&c.content.state.read().unwrap());
            assert_eq!(
                offered
                    .iter()
                    .map(|entry| (entry.value.as_str(), entry.label.as_str()))
                    .collect::<Vec<_>>(),
                [("6f2a-wave", "Wave")]
            );
        }

        #[rstest]
        #[case::model_switched(json!({ "modelLoaded": true, "modelID": "m2" }), true)]
        #[case::model_unloaded(json!({ "modelLoaded": false }), true)]
        #[case::same_model(json!({ "modelLoaded": true, "modelID": "m1" }), false)]
        #[tokio::test]
        async fn moves_option_revision_only_when_current_model_changes(
            #[case] current: serde_json::Value,
            #[case] expected: bool,
        ) {
            let c = client();
            {
                let mut s = c.content.state.write().unwrap();
                s.models = vec![model("m1", "Avatar"), model("m2", "Other")];
                s.current_model_id = Some("m1".to_owned());
            }
            let mut revisions = forge_platform_core::BuiltinOptionSource::revisions(&c);

            refresh_models_served(
                &c.content.state,
                vec![
                    json!({ "availableModels": [
                        { "modelID": "m1", "modelName": "Avatar" },
                        { "modelID": "m2", "modelName": "Other" }
                    ] }),
                    current,
                    json!({ "availableHotkeys": [] }),
                ],
            )
            .await;

            assert_eq!(revision_moved(&mut revisions), expected);
        }
    }

    mod content_task {
        use super::*;

        fn empty_refresh() -> Vec<serde_json::Value> {
            vec![
                json!({ "availableModels": [] }),
                json!({ "modelLoaded": false }),
                json!({ "availableHotkeys": [] }),
            ]
        }

        #[tokio::test]
        async fn requests_catalog_sweep_after_model_refresh() {
            let snap = empty_snapshot();
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (notifier, model_changed_rx, mut items_changed_rx) = ContentNotifier::new();
            let done = serve(req_rx, [empty_refresh(), empty_refresh()].concat());

            let handle = spawn_content_task(
                Arc::clone(&snap),
                slot_of(req_tx),
                model_changed_rx,
                notifier.items_changed_sender(),
            );
            notifier.notify_model_changed();
            let requested = tokio::time::timeout(HANG_GUARD, items_changed_rx.recv()).await;
            await_served(done).await;
            handle.abort();

            assert_eq!(requested, Ok(Some(())));
        }

        #[tokio::test]
        async fn refreshes_models_on_model_change() {
            let snap = empty_snapshot();
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (notifier, model_changed_rx, _items_changed_rx) = ContentNotifier::new();
            let done = serve(
                req_rx,
                [
                    empty_refresh(),
                    vec![
                        json!({
                            "availableModels": [{ "modelID": "m3", "modelName": "NewAvatar" }]
                        }),
                        json!({ "modelLoaded": true, "modelID": "m3" }),
                        json!({ "availableHotkeys": [] }),
                    ],
                ]
                .concat(),
            );

            let handle = spawn_content_task(
                Arc::clone(&snap),
                slot_of(req_tx),
                model_changed_rx,
                notifier.items_changed_sender(),
            );
            notifier.notify_model_changed();
            await_served(done).await;
            handle.abort();

            let s = snap.read().unwrap();
            let names: Vec<&str> = s.models.iter().map(|m| m.name.as_str()).collect();
            assert_eq!(
                (names, s.current_model_id.as_deref()),
                (vec!["NewAvatar"], Some("m3"))
            );
        }
    }

    mod send_internal {
        use super::*;

        #[tokio::test]
        async fn returns_rejected_for_error_reply() {
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(
                req_rx,
                vec![json!({ "errorID": 8, "message": "item list unavailable" })],
            );

            let result = send_internal(&req_tx, "ItemListRequest", json!({})).await;
            await_served(done).await;

            assert!(matches!(
                result,
                Err(VTubeError::Rejected { error_id: 8, ref message }) if message == "item list unavailable"
            ));
        }
    }

    mod refresh_items {
        use super::*;

        async fn refresh_with(c: &VTubeClient, reply: serde_json::Value) {
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(req_rx, vec![reply]);
            refresh_items(&c.content.state, &req_tx).await;
            await_served(done).await;
        }

        #[tokio::test]
        async fn sets_scene_item_count() {
            let c = client();

            refresh_with(&c, json!({ "itemsInSceneCount": 4 })).await;

            assert_eq!(c.content.state.read().unwrap().item_count, Some(4));
        }

        #[rstest]
        #[case::item_spawned(Some(1), 2, true)]
        #[case::first_count(None, 0, true)]
        #[case::same_count(Some(2), 2, false)]
        #[tokio::test]
        async fn moves_option_revision_only_when_count_changes(
            #[case] before: Option<u32>,
            #[case] reported: u32,
            #[case] expected: bool,
        ) {
            let c = client();
            c.content.state.write().unwrap().item_count = before;
            let mut revisions = forge_platform_core::BuiltinOptionSource::revisions(&c);

            refresh_with(&c, json!({ "itemsInSceneCount": reported })).await;

            assert_eq!(revision_moved(&mut revisions), expected);
        }

        #[rstest]
        #[case::item_spawned(Some(1), 2, true)]
        #[case::first_count(None, 0, true)]
        #[case::same_count(Some(2), 2, false)]
        #[tokio::test]
        async fn moves_content_revision_only_when_count_changes(
            #[case] before: Option<u32>,
            #[case] reported: u32,
            #[case] expected: bool,
        ) {
            let c = client();
            c.content.state.write().unwrap().item_count = before;
            let mut content_revisions = c.content_revisions().expect("vtube declares a signal");

            refresh_with(&c, json!({ "itemsInSceneCount": reported })).await;

            assert_eq!(revision_moved(&mut content_revisions), expected);
        }
    }

    mod refresh_expressions {
        use super::*;

        #[tokio::test]
        async fn fills_expressions_from_state_reply() {
            let snap = empty_snapshot();
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(
                req_rx,
                vec![json!({
                    "expressions": [
                        { "file": "blush.exp3.json", "name": "Blush", "active": true },
                        { "file": "wink.exp3.json", "name": "Wink", "active": false },
                        { "file": "cry.exp3.json", "name": "Cry", "active": false }
                    ]
                })],
            );

            refresh_expressions(&snap, &req_tx).await;
            await_served(done).await;

            let s = snap.read().unwrap();
            let listed: Vec<(&str, bool)> = s
                .expressions
                .iter()
                .map(|e| (e.file.as_str(), e.active))
                .collect();
            assert_eq!(
                listed,
                [
                    ("blush.exp3.json", true),
                    ("wink.exp3.json", false),
                    ("cry.exp3.json", false)
                ]
            );
        }

        #[rstest]
        #[case::same_list(vec![], false)]
        #[case::expression_added(
            vec![json!({ "file": "wink.exp3.json", "name": "Wink", "active": false })],
            true
        )]
        #[tokio::test(start_paused = true)]
        async fn signals_catalog_change_only_when_list_differs(
            #[case] added: Vec<serde_json::Value>,
            #[case] expected: bool,
        ) {
            let c = client();
            c.content.state.write().unwrap().expressions = vec![ExpressionItem {
                name: "Blush".to_owned(),
                file: "blush.exp3.json".to_owned(),
                active: false,
            }];
            let mut changes = forge_platform_core::BuiltinOptionSource::revisions(&c);
            let mut expressions =
                vec![json!({ "file": "blush.exp3.json", "name": "Blush", "active": false })];
            expressions.extend(added);
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(req_rx, vec![json!({ "expressions": expressions })]);

            refresh_expressions(&c.content.state, &req_tx).await;
            await_served(done).await;

            assert_eq!(signalled(&mut changes).await, expected);
        }
    }

    mod sections {
        use super::*;

        #[rstest]
        #[case::named("Blush", "Blush")]
        #[case::unnamed_falls_back_to_file("", "blush.exp3.json")]
        fn expression_chip_shows_label(#[case] name: &str, #[case] expected: &str) {
            let c = client();
            c.content.state.write_recover().expressions = vec![ExpressionItem {
                name: name.to_owned(),
                file: "blush.exp3.json".to_owned(),
                active: true,
            }];

            let content: &dyn BuiltinContent = &c;
            let section = content
                .sections()
                .into_iter()
                .next()
                .expect("the connected VTube surface must expose a section");
            let DetailSection::ChipGrid { items, .. } = section else {
                panic!("the connected VTube surface must expose the expressions as a chip grid");
            };

            assert_eq!(items, [expected.to_owned()]);
        }
    }

    mod catalog_sweep {
        use super::*;

        fn spawn_sweep(
            c: &VTubeClient,
            req_tx: ReqTxSlot,
        ) -> (tokio::task::JoinHandle<()>, mpsc::UnboundedSender<()>) {
            let (items_changed_tx, items_changed_rx) = mpsc::unbounded_channel();
            let handle = spawn_catalog_metrics_task(
                Arc::clone(&c.content.state),
                Arc::clone(&c.health.state),
                Arc::clone(&c.state),
                req_tx,
                c.health.tx.clone(),
                items_changed_rx,
            );
            (handle, items_changed_tx)
        }

        fn expressions(count: usize) -> serde_json::Value {
            let listed: Vec<_> = (0..count)
                .map(|n| json!({ "file": format!("{n}.exp3.json"), "name": "E", "active": false }))
                .collect();
            json!({ "expressions": listed })
        }

        async fn next_request(rx: &mut mpsc::UnboundedReceiver<PendingRequest>) -> PendingRequest {
            tokio::time::timeout(HANG_GUARD, rx.recv())
                .await
                .expect("the sweep must reach the channel the slot currently holds")
                .expect("the request channel must stay open")
        }

        async fn next_text_delta(
            rx: &mut broadcast::Receiver<HealthDelta>,
            c: &VTubeClient,
        ) -> (HealthMetricId, HealthValue) {
            let delta = tokio::time::timeout(HANG_GUARD, rx.recv())
                .await
                .expect("the catalog sweep must publish a health delta")
                .expect("the health channel must stay open");
            assert!(
                c.metrics().iter().any(|metric| metric.id == delta.metric),
                "the delta must target a declared metric"
            );
            (delta.metric, delta.new_value)
        }

        struct ItemBurst {
            delta: (HealthMetricId, HealthValue),
            repeated: Result<PendingRequest, mpsc::error::TryRecvError>,
        }

        async fn sweep_after_item_burst() -> ItemBurst {
            let c = connected_client();
            let mut health_rx = c.health.tx.subscribe();
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (handle, items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));
            answer(next_request(&mut req_rx).await, expressions(0));

            for _ in 0..3 {
                items_changed_tx.send(()).unwrap();
            }
            answer(next_request(&mut req_rx).await, expressions(0));
            answer(
                next_request(&mut req_rx).await,
                json!({ "itemsInSceneCount": 3 }),
            );

            let delta = next_text_delta(&mut health_rx, &c).await;
            let repeated = req_rx.try_recv();
            handle.abort();
            ItemBurst { delta, repeated }
        }

        #[tokio::test(start_paused = true)]
        async fn publishes_expression_count_first() {
            let c = connected_client();
            let mut health_rx = c.health.tx.subscribe();
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (handle, _items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));

            answer(next_request(&mut req_rx).await, expressions(2));

            let delta = next_text_delta(&mut health_rx, &c).await;
            handle.abort();
            assert_eq!(delta, (EXPRESSIONS_METRIC, expressions_value(2)));
        }

        #[tokio::test(start_paused = true)]
        async fn skips_item_list_until_change_announced() {
            let c = connected_client();
            let mut health_rx = c.health.tx.subscribe();
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (handle, _items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));

            answer(next_request(&mut req_rx).await, expressions(2));
            next_text_delta(&mut health_rx, &c).await;

            let unasked = req_rx.try_recv();
            handle.abort();
            assert!(
                matches!(unasked, Err(mpsc::error::TryRecvError::Empty)),
                "the sweep asked for the item list with no change announced"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn publishes_item_count_after_change_burst() {
            let burst = sweep_after_item_burst().await;

            assert_eq!(burst.delta, (ITEMS_METRIC, items_value(3)));
        }

        #[tokio::test(start_paused = true)]
        async fn refreshes_once_per_change_burst() {
            let burst = sweep_after_item_burst().await;

            assert!(
                matches!(burst.repeated, Err(mpsc::error::TryRecvError::Empty)),
                "one burst of changes must collapse into one refresh"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn republishes_equal_param_count_after_model_switch() {
            let c = client();
            set_loaded_model(&c, "Avatar A", Some(42));
            c.content.state.write_recover().current_model_id = Some("m-a".to_owned());
            let mut health_rx = c.health.tx.subscribe();
            let (req_tx, _req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (handle, items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));
            assert_eq!(
                next_text_delta(&mut health_rx, &c).await,
                (MODEL_METRIC, model_value("Avatar A", Some(42)))
            );

            c.health.state.write_recover().model_name = "Avatar B".to_owned();
            c.content.state.write_recover().current_model_id = Some("m-b".to_owned());
            items_changed_tx.send(()).unwrap();

            let healed = next_text_delta(&mut health_rx, &c).await;
            handle.abort();
            assert_eq!(healed, (MODEL_METRIC, model_value("Avatar B", Some(42))));
        }

        #[rstest]
        #[case::disconnected(ConnectionState::Disconnected)]
        #[case::connecting(ConnectionState::Connecting)]
        #[case::reconnecting(ConnectionState::Reconnecting)]
        #[tokio::test]
        async fn queues_nothing_until_connected(#[case] state: ConnectionState) {
            let c = client();
            c.state.store(state);
            set_loaded_model(&c, "Avatar A", Some(42));
            let mut health_rx = c.health.tx.subscribe();
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();

            let (handle, items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));
            items_changed_tx.send(()).unwrap();

            assert_eq!(next_text_delta(&mut health_rx, &c).await.0, MODEL_METRIC);
            let queued = req_rx.try_recv();
            handle.abort();
            assert!(
                matches!(queued, Err(mpsc::error::TryRecvError::Empty)),
                "a sweep queued a request no session will drain"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn follows_request_channel_reconnect_swapped_in() {
            let c = connected_client();
            let (retired_tx, mut retired_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (fresh_tx, mut fresh_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let slot: ReqTxSlot = Arc::new(tokio::sync::Mutex::new(retired_tx));
            let (handle, items_changed_tx) = spawn_sweep(&c, Arc::clone(&slot));
            drop(next_request(&mut retired_rx).await);

            *slot.lock().await = fresh_tx;
            items_changed_tx.send(()).unwrap();

            let redirected = next_request(&mut fresh_rx).await;
            handle.abort();
            assert!(
                redirected.payload.contains("ExpressionStateRequest"),
                "the first sweep after a reconnect must carry the catalog refresh, got {}",
                redirected.payload
            );
        }
    }

    mod report_model_secondary {
        use super::*;

        #[test]
        fn republishes_param_count_after_model_switch() {
            let c = client();
            set_loaded_model(&c, "NewAvatar", Some(55));
            let mut health_rx = c.health.tx.subscribe();
            let mut last_param_count = Some(Some(42));

            report_model_secondary(
                &c.content.state,
                &c.health.state,
                &c.health.tx,
                &mut last_param_count,
            );

            let delta = health_rx
                .try_recv()
                .expect("a freshly landed parameter count must be published");
            assert_eq!(
                (delta.metric, delta.new_value),
                (MODEL_METRIC, model_value("NewAvatar", Some(55)))
            );
        }

        #[test]
        fn skips_unloaded_model() {
            let c = client();
            let mut health_rx = c.health.tx.subscribe();
            let mut last_param_count = Some(Some(42));

            report_model_secondary(
                &c.content.state,
                &c.health.state,
                &c.health.tx,
                &mut last_param_count,
            );

            assert!(
                health_rx.try_recv().is_err(),
                "an unloaded model must not be re-announced under a blank name"
            );
        }
    }

    mod version_fetch {
        use super::*;

        struct Fetch {
            req_rx: mpsc::UnboundedReceiver<PendingRequest>,
            connected_tx: mpsc::UnboundedSender<()>,
            version: Arc<OnceLock<String>>,
            status: Arc<AtomicConnectionState>,
            handle: tokio::task::JoinHandle<()>,
        }

        fn spawn_fetch() -> Fetch {
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let (connected_tx, connected_rx) = mpsc::unbounded_channel::<()>();
            let version = Arc::new(OnceLock::<String>::new());
            let status = status();
            let handle = spawn_version_fetch(
                slot_of(req_tx),
                Arc::clone(&version),
                Arc::clone(&status),
                connected_rx,
            );
            Fetch {
                req_rx,
                connected_tx,
                version,
                status,
                handle,
            }
        }

        impl Fetch {
            async fn announce_connection(&mut self) -> PendingRequest {
                self.connected_tx.send(()).unwrap();
                tokio::time::timeout(HANG_GUARD, self.req_rx.recv())
                    .await
                    .expect("a connection announcement must trigger the version fetch")
                    .expect("the request channel must stay open")
            }
        }

        #[tokio::test(start_paused = true)]
        async fn queues_nothing_before_connection() {
            let mut fetch = spawn_fetch();

            let queued =
                tokio::time::timeout(tokio::time::Duration::from_millis(50), fetch.req_rx.recv())
                    .await;

            fetch.handle.abort();
            assert!(
                queued.is_err(),
                "a request was queued before any connection"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn stores_version_answered_after_connection() {
            let mut fetch = spawn_fetch();

            let request = fetch.announce_connection().await;
            answer(request, json!({ "vTubeStudioVersion": "1.28.0" }));

            assert!(wait_for(|| fetch.version.get().is_some()).await);
            fetch.handle.abort();
            assert_eq!(fetch.version.get().map(String::as_str), Some("1.28.0"));
        }

        #[tokio::test(start_paused = true)]
        async fn moves_status_revision_when_version_learned() {
            let mut fetch = spawn_fetch();
            let mut status_revisions = fetch.status.status_revisions();

            let request = fetch.announce_connection().await;
            answer(request, json!({ "vTubeStudioVersion": "1.28.0" }));

            assert!(signalled(&mut status_revisions).await);
            fetch.handle.abort();
        }

        #[tokio::test]
        async fn retries_unanswered_fetch_on_next_connection() {
            let mut fetch = spawn_fetch();
            drop(fetch.announce_connection().await);

            let retried = fetch.announce_connection().await;
            answer(retried, json!({ "vTubeStudioVersion": "1.29.0" }));

            assert!(wait_for(|| fetch.version.get().is_some()).await);
            fetch.handle.abort();
            assert_eq!(fetch.version.get().map(String::as_str), Some("1.29.0"));
        }
    }
}
