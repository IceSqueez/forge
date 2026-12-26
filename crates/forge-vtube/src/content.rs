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

    use tokio::sync::mpsc;

    use forge_events::ConnectionState;
    use forge_platform_core::{
        BuiltinContent, BuiltinHealth, DetailSection, HealthMetricId, HealthValue,
    };

    use super::*;
    use crate::client::VTubeClient;
    use crate::client::tests::wait_for;

    fn status() -> Arc<AtomicConnectionState> {
        Arc::new(AtomicConnectionState::new(ConnectionState::Connected))
    }

    async fn mock_sequential_handler(
        mut rx: mpsc::UnboundedReceiver<PendingRequest>,
        responses: Vec<serde_json::Value>,
    ) {
        for data in responses {
            if let Some(req) = rx.recv().await {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = req.respond_to.send(data);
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
        tokio::time::timeout(tokio::time::Duration::from_secs(30), done_rx)
            .await
            .expect("mock VTS handler must serve every queued response")
            .expect("mock VTS handler must not be dropped");
    }

    #[tokio::test]
    async fn available_models_response_populates_models_list() {
        let snap = Arc::new(RwLock::new(ContentSnapshot::default()));
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();

        let done = serve(
            req_rx,
            vec![
                serde_json::json!({
                    "availableModels": [
                        { "modelID": "m1", "modelName": "Avatar1" },
                        { "modelID": "m2", "modelName": "Avatar2" }
                    ]
                }),
                serde_json::json!({ "modelLoaded": true, "modelID": "m1" }),
                serde_json::json!({ "availableHotkeys": [] }),
            ],
        );

        refresh_models_and_hotkeys(&snap, &req_tx).await;
        await_served(done).await;

        let s = snap.read().unwrap();
        assert_eq!(s.models.len(), 2);
        assert_eq!(s.models[0].name, "Avatar1");
        assert_eq!(s.models[1].name, "Avatar2");
        assert_eq!(s.current_model_id.as_deref(), Some("m1"));
    }

    #[tokio::test]
    async fn parameter_count_is_captured_only_while_a_model_is_loaded() {
        for (current_model, expected) in [
            (
                serde_json::json!({
                    "modelLoaded": true,
                    "modelID": "m1",
                    "numberOfLive2DParameters": 37
                }),
                Some(37),
            ),
            (
                serde_json::json!({ "modelLoaded": false, "numberOfLive2DParameters": 37 }),
                None,
            ),
        ] {
            let snap = Arc::new(RwLock::new(ContentSnapshot::default()));
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(
                req_rx,
                vec![
                    serde_json::json!({ "availableModels": [] }),
                    current_model,
                    serde_json::json!({ "availableHotkeys": [] }),
                ],
            );

            refresh_models_and_hotkeys(&snap, &req_tx).await;
            await_served(done).await;

            assert_eq!(snap.read().unwrap().current_model_param_count, expected);
        }
    }

    #[tokio::test]
    async fn a_model_refresh_asks_the_catalog_sweep_to_run_again() {
        let snap = Arc::new(RwLock::new(ContentSnapshot::default()));
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let (notifier, model_changed_rx, mut items_changed_rx) = ContentNotifier::new();
        let empty_refresh = || {
            vec![
                serde_json::json!({ "availableModels": [] }),
                serde_json::json!({ "modelLoaded": false }),
                serde_json::json!({ "availableHotkeys": [] }),
            ]
        };
        let done = serve(req_rx, [empty_refresh(), empty_refresh()].concat());

        let handle = spawn_content_task(
            Arc::clone(&snap),
            slot_of(req_tx),
            model_changed_rx,
            notifier.items_changed_sender(),
        );
        notifier.notify_model_changed();
        let requested = tokio::time::timeout(
            tokio::time::Duration::from_secs(30),
            items_changed_rx.recv(),
        )
        .await;
        await_served(done).await;
        handle.abort();

        assert_eq!(requested, Ok(Some(())));
    }

    #[tokio::test]
    async fn model_loaded_notification_triggers_catalog_refresh() {
        let snap = Arc::new(RwLock::new(ContentSnapshot::default()));
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let (notifier, model_changed_rx, _items_changed_rx) = ContentNotifier::new();

        let done = serve(
            req_rx,
            vec![
                serde_json::json!({ "availableModels": [] }),
                serde_json::json!({ "modelLoaded": false }),
                serde_json::json!({ "availableHotkeys": [] }),
                serde_json::json!({
                    "availableModels": [{ "modelID": "m3", "modelName": "NewAvatar" }]
                }),
                serde_json::json!({ "modelLoaded": true, "modelID": "m3" }),
                serde_json::json!({ "availableHotkeys": [] }),
            ],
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
        assert_eq!(s.models.len(), 1);
        assert_eq!(s.models[0].name, "NewAvatar");
        assert_eq!(s.current_model_id.as_deref(), Some("m3"));
    }

    #[tokio::test]
    async fn an_error_reply_from_vts_is_returned_as_a_rejection() {
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let done = serve(
            req_rx,
            vec![serde_json::json!({ "errorID": 8, "message": "item list unavailable" })],
        );

        let result = send_internal(&req_tx, "ItemListRequest", serde_json::json!({})).await;
        await_served(done).await;

        assert!(matches!(
            result,
            Err(VTubeError::Rejected { error_id: 8, ref message }) if message == "item list unavailable"
        ));
    }

    #[tokio::test]
    async fn item_list_response_populates_the_scene_item_count() {
        let snap = Arc::new(RwLock::new(ContentSnapshot::default()));
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let done = serve(req_rx, vec![serde_json::json!({ "itemsInSceneCount": 4 })]);

        refresh_items(&snap, &req_tx).await;
        await_served(done).await;

        assert_eq!(snap.read().unwrap().item_count, Some(4));
    }

    #[tokio::test]
    async fn expression_state_response_populates_expressions() {
        let snap = Arc::new(RwLock::new(ContentSnapshot::default()));
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();

        let data = serde_json::json!({
            "expressions": [
                { "file": "blush.exp3.json", "name": "Blush", "active": true },
                { "file": "wink.exp3.json", "name": "Wink", "active": false },
                { "file": "cry.exp3.json", "name": "Cry", "active": false }
            ]
        });

        tokio::spawn(async move {
            let mut rx = req_rx;
            if let Some(req) = rx.recv().await {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = req.respond_to.send(data);
            }
        });

        refresh_expressions(&snap, &req_tx).await;

        let s = snap.read().unwrap();
        assert_eq!(s.expressions.len(), 3);
        assert!(s.expressions[0].active);
        assert_eq!(s.expressions[0].file, "blush.exp3.json");
        assert!(!s.expressions[1].active);
        assert!(!s.expressions[2].active);
    }

    #[test]
    fn expression_chips_use_the_display_name_and_fall_back_to_the_file_name() {
        let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
        {
            let mut s = c.content.state.write_recover();
            s.expressions = vec![
                ExpressionItem {
                    name: "Blush".to_owned(),
                    file: "blush.exp3.json".to_owned(),
                    active: true,
                },
                ExpressionItem {
                    name: String::new(),
                    file: "wink.exp3.json".to_owned(),
                    active: false,
                },
            ];
        }

        let content: &dyn BuiltinContent = &c;
        let section = content
            .sections()
            .into_iter()
            .next()
            .expect("the connected VTube surface must expose a section");
        let DetailSection::ChipGrid { items, .. } = section else {
            panic!("the connected VTube surface must expose the expressions as a chip grid");
        };

        assert_eq!(items, ["Blush".to_owned(), "wink.exp3.json".to_owned()]);
    }

    fn slot_of(req_tx: mpsc::UnboundedSender<PendingRequest>) -> ReqTxSlot {
        Arc::new(tokio::sync::Mutex::new(req_tx))
    }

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

    fn connected_client() -> VTubeClient {
        let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
        c.state.store(ConnectionState::Connected);
        c
    }

    fn answer(request: PendingRequest, data: serde_json::Value) {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = request.respond_to.send(data);
    }

    fn expressions(count: usize) -> serde_json::Value {
        let listed: Vec<_> = (0..count)
            .map(|n| serde_json::json!({ "file": format!("{n}.exp3.json"), "name": "E", "active": false }))
            .collect();
        serde_json::json!({ "expressions": listed })
    }

    #[tokio::test(start_paused = true)]
    async fn the_first_sweep_publishes_the_expression_count_without_asking_for_the_items() {
        let c = connected_client();
        let mut health_rx = c.health.tx.subscribe();
        let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let (handle, _items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));

        answer(next_request(&mut req_rx).await, expressions(2));

        let (metric, value) = next_text_delta(&mut health_rx, &c).await;
        let unasked = req_rx.try_recv();
        handle.abort();
        assert_eq!(metric, EXPRESSIONS_METRIC);
        assert_eq!(value, expressions_value(2));
        assert!(
            matches!(unasked, Err(mpsc::error::TryRecvError::Empty)),
            "the sweep asked for the item list with no change announced"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_burst_of_item_changes_refreshes_the_item_count_once() {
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
            serde_json::json!({ "itemsInSceneCount": 3 }),
        );

        let (metric, value) = next_text_delta(&mut health_rx, &c).await;
        let repeated = req_rx.try_recv();
        handle.abort();
        assert_eq!(metric, ITEMS_METRIC);
        assert_eq!(value, items_value(3));
        assert!(
            matches!(repeated, Err(mpsc::error::TryRecvError::Empty)),
            "one burst of changes must collapse into one refresh"
        );
    }

    #[test]
    fn the_model_metric_regains_its_parameter_count_after_a_switch() {
        let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
        {
            let mut s = c.health.state.write_recover();
            s.model_loaded = true;
            s.model_name = "NewAvatar".to_owned();
        }
        {
            let mut s = c.content.state.write_recover();
            s.current_model_param_count = Some(55);
        }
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
        assert_eq!(delta.metric, MODEL_METRIC);
        assert_eq!(delta.new_value, model_value("NewAvatar", Some(55)));
    }

    #[test]
    fn the_sweep_leaves_an_unloaded_model_slot_alone() {
        let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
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

    #[tokio::test(start_paused = true)]
    async fn the_version_fetch_waits_until_a_connection_announces_itself() {
        let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let (connected_tx, connected_rx) = mpsc::unbounded_channel::<()>();
        let version = Arc::new(OnceLock::<String>::new());
        let status = status();
        let mut status_revisions = status.status_revisions();
        let handle = spawn_version_fetch(
            slot_of(req_tx),
            Arc::clone(&version),
            Arc::clone(&status),
            connected_rx,
        );

        assert!(
            tokio::time::timeout(tokio::time::Duration::from_millis(50), req_rx.recv())
                .await
                .is_err(),
            "no request may be queued before a connection announces itself"
        );

        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = connected_tx.send(());
        let req = tokio::time::timeout(tokio::time::Duration::from_secs(30), req_rx.recv())
            .await
            .expect("a connection announcement must trigger the version fetch")
            .expect("the request channel must stay open");
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = req
            .respond_to
            .send(serde_json::json!({ "vTubeStudioVersion": "1.28.0" }));

        assert!(
            wait_for(|| version.get().is_some()).await,
            "the answered version must reach the shared cell"
        );
        assert!(
            signalled(&mut status_revisions).await,
            "a learned version is a status change"
        );
        handle.abort();
        assert_eq!(version.get().map(String::as_str), Some("1.28.0"));
    }

    #[tokio::test]
    async fn a_later_connection_retries_a_version_fetch_that_was_never_answered() {
        let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let (connected_tx, connected_rx) = mpsc::unbounded_channel::<()>();
        let version = Arc::new(OnceLock::<String>::new());
        let handle = spawn_version_fetch(
            slot_of(req_tx),
            Arc::clone(&version),
            status(),
            connected_rx,
        );

        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = connected_tx.send(());
        let unanswered = tokio::time::timeout(tokio::time::Duration::from_secs(30), req_rx.recv())
            .await
            .expect("the first announcement must trigger a version fetch")
            .expect("the request channel must stay open");
        drop(unanswered);

        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = connected_tx.send(());
        let retried = tokio::time::timeout(tokio::time::Duration::from_secs(30), req_rx.recv())
            .await
            .expect("a later connection must retry the unanswered version fetch")
            .expect("the request channel must stay open");
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the receiver may already be gone"
        )]
        let _ = retried
            .respond_to
            .send(serde_json::json!({ "vTubeStudioVersion": "1.29.0" }));

        assert!(
            wait_for(|| version.get().is_some()).await,
            "the retried version must reach the shared cell"
        );
        handle.abort();
        assert_eq!(version.get().map(String::as_str), Some("1.29.0"));
    }

    async fn next_text_delta(
        rx: &mut broadcast::Receiver<HealthDelta>,
        c: &VTubeClient,
    ) -> (HealthMetricId, HealthValue) {
        let delta = tokio::time::timeout(tokio::time::Duration::from_secs(30), rx.recv())
            .await
            .expect("the catalog sweep must publish a health delta")
            .expect("the health channel must stay open");
        assert!(
            c.metrics().iter().any(|metric| metric.id == delta.metric),
            "the delta must target a declared metric"
        );
        (delta.metric, delta.new_value)
    }

    #[tokio::test(start_paused = true)]
    async fn a_model_switch_between_equal_parameter_counts_still_republishes_the_count() {
        let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
        {
            let mut s = c.health.state.write_recover();
            s.model_loaded = true;
            s.model_name = "Avatar A".to_owned();
        }
        {
            let mut s = c.content.state.write_recover();
            s.current_model_id = Some("m-a".to_owned());
            s.current_model_param_count = Some(42);
        }
        let mut health_rx = c.health.tx.subscribe();
        let (req_tx, _req_rx) = mpsc::unbounded_channel::<PendingRequest>();

        let (handle, items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));

        assert_eq!(
            next_text_delta(&mut health_rx, &c).await,
            (MODEL_METRIC, model_value("Avatar A", Some(42)))
        );

        {
            let mut s = c.health.state.write_recover();
            s.model_name = "Avatar B".to_owned();
        }
        {
            let mut s = c.content.state.write_recover();
            s.current_model_id = Some("m-b".to_owned());
        }
        items_changed_tx.send(()).unwrap();

        let healed = next_text_delta(&mut health_rx, &c).await;
        handle.abort();
        assert_eq!(healed, (MODEL_METRIC, model_value("Avatar B", Some(42))));
    }

    #[tokio::test]
    async fn the_catalog_sweep_enqueues_nothing_until_the_session_is_connected() {
        for state in [
            ConnectionState::Disconnected,
            ConnectionState::Connecting,
            ConnectionState::Reconnecting,
        ] {
            let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            c.state.store(state);
            {
                let mut s = c.health.state.write_recover();
                s.model_loaded = true;
                s.model_name = "Avatar A".to_owned();
            }
            {
                let mut s = c.content.state.write_recover();
                s.current_model_param_count = Some(42);
            }
            let mut health_rx = c.health.tx.subscribe();
            let (req_tx, mut req_rx) = mpsc::unbounded_channel::<PendingRequest>();

            let (handle, items_changed_tx) = spawn_sweep(&c, slot_of(req_tx));
            items_changed_tx.send(()).unwrap();

            assert_eq!(next_text_delta(&mut health_rx, &c).await.0, MODEL_METRIC);
            let queued = req_rx.try_recv();
            handle.abort();

            assert!(
                matches!(queued, Err(mpsc::error::TryRecvError::Empty)),
                "{state:?}: a sweep queued a request no session will drain"
            );
        }
    }

    async fn next_request(rx: &mut mpsc::UnboundedReceiver<PendingRequest>) -> PendingRequest {
        tokio::time::timeout(tokio::time::Duration::from_secs(30), rx.recv())
            .await
            .expect("the sweep must reach the channel the slot currently holds")
            .expect("the request channel must stay open")
    }

    #[tokio::test(start_paused = true)]
    async fn a_catalog_sweep_reaches_the_request_channel_a_reconnect_swapped_in() {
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

    async fn signalled(changes: &mut forge_platform_core::CollectionRevisions) -> bool {
        tokio::time::timeout(tokio::time::Duration::from_secs(1), changes.changed())
            .await
            .is_ok()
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

    #[tokio::test(start_paused = true)]
    async fn a_model_and_hotkey_refresh_signals_a_catalog_change_only_when_a_list_differs() {
        let avatar = serde_json::json!({ "modelID": "m1", "modelName": "Avatar" });
        let wave = serde_json::json!({ "hotkeyID": "h1", "name": "Wave" });
        for (case, models, hotkeys, expected) in [
            (
                "same lists",
                vec![avatar.clone()],
                vec![wave.clone()],
                false,
            ),
            (
                "hotkey renamed",
                vec![avatar.clone()],
                vec![serde_json::json!({ "hotkeyID": "h1", "name": "Wave hello" })],
                true,
            ),
            (
                "model added",
                vec![
                    avatar.clone(),
                    serde_json::json!({ "modelID": "m2", "modelName": "Other" }),
                ],
                vec![wave.clone()],
                true,
            ),
        ] {
            let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            {
                let mut s = c.content.state.write().unwrap();
                s.models = vec![model("m1", "Avatar")];
                s.hotkeys = vec![hotkey("h1", "Wave")];
                s.current_model_id = Some("m1".to_owned());
            }
            let mut changes = forge_platform_core::BuiltinOptionSource::revisions(&c);
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(
                req_rx,
                vec![
                    serde_json::json!({ "availableModels": models }),
                    serde_json::json!({ "modelLoaded": true, "modelID": "m1" }),
                    serde_json::json!({ "availableHotkeys": hotkeys }),
                ],
            );

            refresh_models_and_hotkeys(&c.content.state, &req_tx).await;
            await_served(done).await;

            assert_eq!(signalled(&mut changes).await, expected, "{case}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_expression_refresh_signals_a_catalog_change_only_when_the_list_differs() {
        let blush =
            serde_json::json!({ "file": "blush.exp3.json", "name": "Blush", "active": false });
        for (case, expressions, expected) in [
            ("same list", vec![blush.clone()], false),
            (
                "expression added",
                vec![
                    blush.clone(),
                    serde_json::json!({ "file": "wink.exp3.json", "name": "Wink", "active": false }),
                ],
                true,
            ),
        ] {
            let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            c.content.state.write().unwrap().expressions = vec![ExpressionItem {
                name: "Blush".to_owned(),
                file: "blush.exp3.json".to_owned(),
                active: false,
            }];
            let mut changes = forge_platform_core::BuiltinOptionSource::revisions(&c);
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(
                req_rx,
                vec![serde_json::json!({ "expressions": expressions })],
            );

            refresh_expressions(&c.content.state, &req_tx).await;
            await_served(done).await;

            assert_eq!(signalled(&mut changes).await, expected, "{case}");
        }
    }

    #[tokio::test]
    async fn refreshed_hotkeys_are_offered_by_their_hotkey_id() {
        let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
        let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
        let done = serve(
            req_rx,
            vec![
                serde_json::json!({ "availableModels": [] }),
                serde_json::json!({ "modelLoaded": false }),
                serde_json::json!({
                    "availableHotkeys": [{ "hotkeyID": "6f2a-wave", "name": "Wave" }]
                }),
            ],
        );

        refresh_models_and_hotkeys(&c.content.state, &req_tx).await;
        await_served(done).await;

        let offered = crate::option_source::hotkey_entries(&c.content.state.read().unwrap());
        assert_eq!(
            offered
                .iter()
                .map(|entry| (entry.value.as_str(), entry.label.as_str()))
                .collect::<Vec<_>>(),
            [("6f2a-wave", "Wave")]
        );
    }

    fn revision_moved(revisions: &mut forge_platform_core::CollectionRevisions) -> bool {
        futures_util::FutureExt::now_or_never(revisions.changed()).is_some()
    }

    #[tokio::test]
    async fn a_current_model_change_moves_the_option_revision() {
        for (case, current, expected) in [
            (
                "model switched",
                serde_json::json!({ "modelLoaded": true, "modelID": "m2" }),
                true,
            ),
            (
                "model unloaded",
                serde_json::json!({ "modelLoaded": false }),
                true,
            ),
            (
                "same model",
                serde_json::json!({ "modelLoaded": true, "modelID": "m1" }),
                false,
            ),
        ] {
            let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            {
                let mut s = c.content.state.write().unwrap();
                s.models = vec![model("m1", "Avatar"), model("m2", "Other")];
                s.current_model_id = Some("m1".to_owned());
            }
            let mut revisions = forge_platform_core::BuiltinOptionSource::revisions(&c);
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(
                req_rx,
                vec![
                    serde_json::json!({ "availableModels": [
                        { "modelID": "m1", "modelName": "Avatar" },
                        { "modelID": "m2", "modelName": "Other" }
                    ] }),
                    current,
                    serde_json::json!({ "availableHotkeys": [] }),
                ],
            );

            refresh_models_and_hotkeys(&c.content.state, &req_tx).await;
            await_served(done).await;

            assert_eq!(revision_moved(&mut revisions), expected, "{case}");
        }
    }

    #[tokio::test]
    async fn an_item_count_change_moves_the_option_revision() {
        for (case, before, reply, expected) in [
            (
                "item spawned",
                Some(1),
                serde_json::json!({ "itemsInSceneCount": 2 }),
                true,
            ),
            (
                "first count",
                None,
                serde_json::json!({ "itemsInSceneCount": 0 }),
                true,
            ),
            (
                "same count",
                Some(2),
                serde_json::json!({ "itemsInSceneCount": 2 }),
                false,
            ),
        ] {
            let c = VTubeClient::new_for_test("ws://127.0.0.1:8001/");
            c.content.state.write().unwrap().item_count = before;
            let mut revisions = forge_platform_core::BuiltinOptionSource::revisions(&c);
            let mut content_revisions = c.content_revisions().expect("vtube declares a signal");
            let (req_tx, req_rx) = mpsc::unbounded_channel::<PendingRequest>();
            let done = serve(req_rx, vec![reply]);

            refresh_items(&c.content.state, &req_tx).await;
            await_served(done).await;

            assert_eq!(revision_moved(&mut revisions), expected, "{case}");
            assert_eq!(revision_moved(&mut content_revisions), expected, "{case}");
        }
    }
}
