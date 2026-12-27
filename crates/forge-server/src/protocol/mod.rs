mod context;
mod envelope;
mod handlers;
mod helpers;
mod introspect;

use crate::delivery::bus_adapter::ClientFilterSet;

use crate::access::policy::RequestAccess;
pub(crate) use context::{DispatchContext, Services, Session};
pub use envelope::{WireEventFilter, WsEnvelope, WsRequest};
pub(crate) use envelope::{WsErrorCode, WsResponse, merge_payload, serialize_response_frame};
pub(crate) use handlers::{
    handle_do_action, handle_get_actions, handle_get_active_viewers, handle_get_events,
    handle_get_global, handle_get_globals, handle_get_info, handle_get_overlay_files,
    handle_get_user_globals, handle_replay_event, handle_set_global, handle_trigger_code_event,
};

use context::{handle_authenticate, is_authenticated, unauthenticated};
use helpers::parse_wire_filters;

const MAX_SUBSCRIPTIONS_PER_CLIENT: usize = 256;

fn too_many_subscriptions() -> WsResponse {
    WsResponse::error(
        WsErrorCode::TooManySubscriptions,
        format!("a connection holds at most {MAX_SUBSCRIPTIONS_PER_CLIENT} event filters"),
    )
}

fn invalid_filter(refusal: helpers::UnknownEventSource) -> WsResponse {
    WsResponse::error(WsErrorCode::InvalidPayload, refusal.to_string())
}

pub(crate) async fn dispatch(
    req: WsEnvelope<WsRequest>,
    ctx: &DispatchContext,
) -> WsEnvelope<WsResponse> {
    let id = req.id.clone();
    let inner = route(req.inner, ctx).await;
    WsEnvelope { id, inner }
}

async fn route(req: WsRequest, ctx: &DispatchContext) -> WsResponse {
    if access_refused(req.access(), ctx) {
        return unauthenticated();
    }
    let services = &ctx.services;
    match req {
        WsRequest::Auth {
            token,
            overlay_credential,
            preview_connection,
        } => handle_authenticate(token, overlay_credential, preview_connection, ctx).await,
        WsRequest::Subscribe { events } => handle_subscribe(events, ctx).await,
        WsRequest::Unsubscribe { events } => handle_unsubscribe(events, ctx).await,
        WsRequest::GetInfo => handle_get_info(services).await,
        WsRequest::GetActions => handle_get_actions(services).await,
        WsRequest::DoAction { action_id, args } => {
            handle_do_action(action_id, args, services).await
        }
        WsRequest::GetGlobals => handle_get_globals(services).await,
        WsRequest::GetGlobal { name } => handle_get_global(name, services).await,
        WsRequest::SetGlobal {
            name,
            value,
            persisted,
        } => handle_set_global(name, value, persisted, services).await,
        WsRequest::GetUserGlobals {
            broadcaster_id,
            user_id,
        } => handle_get_user_globals(broadcaster_id, user_id, services).await,
        WsRequest::TriggerCodeEvent { name, args } => {
            handle_trigger_code_event(name, args, services).await
        }
        WsRequest::GetEvents { limit, since } => handle_get_events(limit, since, services).await,
        WsRequest::ReplayEvent { event_id } => handle_replay_event(event_id, services).await,
        WsRequest::GetActiveViewers => handle_get_active_viewers(services).await,
        WsRequest::GetOverlayFiles { recursive } => {
            handle_get_overlay_files(recursive, services).await
        }
    }
}

fn access_refused(access: RequestAccess, ctx: &DispatchContext) -> bool {
    access.needs_credential(&ctx.services.auth_state) && !is_authenticated(ctx)
}

async fn handle_subscribe(events: Vec<WireEventFilter>, ctx: &DispatchContext) -> WsResponse {
    let new_filters = match parse_wire_filters(&events) {
        Ok(filters) => filters,
        Err(message) => return invalid_filter(message),
    };
    let adapter = &ctx.services.bus_adapter;
    let client_id = ctx.session.client.id;
    let mut current = adapter.current_subscriptions(client_id).await;
    current.extend(new_filters);
    if current.len() > MAX_SUBSCRIPTIONS_PER_CLIENT {
        return too_many_subscriptions();
    }
    adapter
        .update_subscriptions(client_id, ClientFilterSet::new(current))
        .await;
    WsResponse::Ok(serde_json::json!({ "subscribed": events }))
}

async fn handle_unsubscribe(events: Vec<WireEventFilter>, ctx: &DispatchContext) -> WsResponse {
    let to_remove = match parse_wire_filters(&events) {
        Ok(filters) => filters,
        Err(message) => return invalid_filter(message),
    };
    let adapter = &ctx.services.bus_adapter;
    let client_id = ctx.session.client.id;
    let mut current = adapter.current_subscriptions(client_id).await;
    current.retain(|f| !to_remove.contains(f));
    adapter
        .update_subscriptions(client_id, ClientFilterSet::new(current))
        .await;
    WsResponse::Ok(serde_json::json!({ "unsubscribed": events }))
}

#[cfg(test)]
mod tests {
    use forge_types::{Action, ActionId, EventId, QueueId, Secret, SubActionStep, Variant};
    use std::collections::{BTreeSet, HashSet};
    use std::sync::Arc;

    use std::collections::BTreeMap;

    use forge_bus::{BusError, EventHistory};
    use forge_events::{
        Event, EventChannel, EventObserver, EventPublisher, EventSource, EventSubscription,
    };
    use forge_storage::{DataProvider, StorageError};
    use rstest::rstest;

    use super::*;
    use crate::delivery::bus_adapter::{ClientFilterSet, EventFilter};
    use crate::lifecycle::server_info::ServerInfo;
    use forge_storage::GlobalEntry;
    use time::OffsetDateTime;

    use crate::test_support::fixtures::{
        TestDataProvider, dispatch_ctx, registered_dispatch_ctx, test_dp,
    };

    const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(120);

    fn make_ctx(authenticated: bool, auth_required_for_reads: bool) -> DispatchContext {
        let mut tdp = TestDataProvider::new();
        tdp.action().expect_list().returning(|| Ok(vec![]));
        tdp.action().expect_get().returning(|_| Ok(None));
        tdp.globals().expect_get().returning(|_| Ok(None));
        tdp.globals().expect_set().returning(|_, _, _| Ok(()));
        tdp.user_globals()
            .expect_list_for_broadcaster()
            .returning(|_| Ok(vec![]));
        let ctx = dispatch_ctx(Arc::new(tdp), auth_required_for_reads);
        if authenticated {
            ctx.session
                .client
                .mark_bearer_authenticated(ctx.services.auth_state.token_generation());
        }
        ctx
    }

    fn make_ctx_with_dp(authenticated: bool, dp: Arc<dyn DataProvider>) -> DispatchContext {
        let ctx = dispatch_ctx(dp, false);
        if authenticated {
            ctx.session
                .client
                .mark_bearer_authenticated(ctx.services.auth_state.token_generation());
        }
        ctx
    }

    async fn make_registered_ctx(
        authenticated: bool,
        auth_required_for_reads: bool,
    ) -> DispatchContext {
        let ctx = registered_dispatch_ctx(test_dp(), auth_required_for_reads).await;
        if authenticated {
            ctx.session
                .client
                .mark_bearer_authenticated(ctx.services.auth_state.token_generation());
        }
        ctx
    }

    fn sample_action() -> Action {
        Action {
            id: ActionId::new(),
            name: "Test Action".to_string(),
            group: Some("Chat".to_string()),
            queue_id: QueueId::new(),
            enabled: true,
            concurrent: false,
            bypass_pause: false,
            execution_mode: forge_types::ExecutionMode::Sequential,
            description: Some("A test action".to_string()),
            sub_actions: vec![SubActionStep {
                kind_id: "core.log.write".to_owned(),
                config: BTreeMap::from([
                    ("level".to_owned(), Variant::String("info".to_owned())),
                    ("message".to_owned(), Variant::String("hello".to_owned())),
                ]),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            }],
        }
    }

    struct ScriptedHistory {
        channel: EventChannel,
        asked: std::sync::Mutex<Vec<(usize, Option<EventId>)>>,
        replay_failure: std::sync::Mutex<Option<BusError>>,
    }

    impl ScriptedHistory {
        fn failing_replay_with(failure: Option<BusError>) -> Arc<Self> {
            Arc::new(Self {
                channel: EventChannel::new(16),
                asked: std::sync::Mutex::new(Vec::new()),
                replay_failure: std::sync::Mutex::new(failure),
            })
        }

        fn asked(&self) -> Vec<(usize, Option<EventId>)> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl EventPublisher for ScriptedHistory {
        fn publish(&self, event: Event) {
            self.channel.publish(event);
        }
    }

    impl EventObserver for ScriptedHistory {
        fn observe(&self, _consumer: &'static str) -> EventSubscription {
            self.channel.subscribe()
        }
    }

    #[async_trait::async_trait]
    impl EventHistory for ScriptedHistory {
        async fn recent_since(&self, limit: usize, since: Option<EventId>) -> Vec<Event> {
            self.asked.lock().unwrap().push((limit, since));
            Vec::new()
        }

        async fn replay_and_publish(&self, _event_id: EventId) -> Result<(), BusError> {
            match self.replay_failure.lock().unwrap().take() {
                Some(failure) => Err(failure),
                None => Ok(()),
            }
        }
    }

    fn ctx_over(history: Arc<ScriptedHistory>) -> DispatchContext {
        let mut ctx = make_ctx(true, false);
        ctx.services.bus = history;
        ctx
    }

    fn get_events(limit: Option<u32>, since: Option<String>) -> WsEnvelope<WsRequest> {
        WsEnvelope {
            id: Some("13".into()),
            inner: WsRequest::GetEvents { limit, since },
        }
    }

    const PRIVATE_VALUE: &str = "sk_live_private_value";
    const PRIVATE_KEY: &str = "sk_live_private_key";

    fn too_deep_to_represent() -> serde_json::Value {
        (0..=forge_types::VARIANT_MAX_DEPTH).fold(serde_json::json!(PRIVATE_VALUE), |inner, _| {
            serde_json::json!([inner])
        })
    }

    fn sample_global_entry() -> GlobalEntry {
        GlobalEntry {
            name: "counter".to_string(),
            value: forge_types::Variant::Int(42),
            persisted: true,
            reads: 5,
            writes: 2,
            created_at: OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
            last_modified: OffsetDateTime::from_unix_timestamp(1_700_001_000).unwrap(),
        }
    }

    fn sample_user_global_entry() -> forge_storage::UserGlobalEntry {
        forge_storage::UserGlobalEntry {
            broadcaster_id: "12345678".to_string(),
            platform: Some(forge_types::PlatformId::Twitch),
            user_id: "87654321".to_string(),
            name: "points".to_string(),
            value: forge_types::Variant::Int(500),
            last_modified: OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
        }
    }

    fn chat_event(
        source: EventSource,
        kind: &str,
        viewer: Option<(&str, &str)>,
        user: Option<serde_json::Value>,
    ) -> Event {
        let mut payload = serde_json::json!({ "message": "hi" });
        if let Some(user) = user {
            payload["user"] = user;
        }
        if let Some((id, name)) = viewer {
            forge_types::ChatViewer::new(id, name).attach(&mut payload);
        }
        Event::new(source, kind, payload)
    }

    async fn active_viewers(ctx: &DispatchContext) -> Vec<serde_json::Value> {
        let req = WsEnvelope {
            id: Some("av".into()),
            inner: WsRequest::GetActiveViewers,
        };
        let json = serialize_response_frame(&dispatch(req, ctx).await);
        json["viewers"].as_array().unwrap().clone()
    }

    fn viewer_of<'a>(
        viewers: &'a [serde_json::Value],
        platform: &str,
        id: &str,
    ) -> &'a serde_json::Value {
        viewers
            .iter()
            .find(|v| v["platform"] == platform && v["id"] == id)
            .unwrap_or_else(|| panic!("no {platform} viewer {id} in {viewers:?}"))
    }

    const OVERLAY_PAGE_CREDENTIAL: &str = "3d90f1a7c46b28e5a0d7f3b1c9e64a08";

    async fn make_overlay_credential_ctx(known: bool) -> DispatchContext {
        let mut tdp = TestDataProvider::new();
        tdp.overlay()
            .expect_get_by_credential()
            .returning(move |credential| {
                Ok(
                    (known && credential.expose() == OVERLAY_PAGE_CREDENTIAL).then(|| {
                        forge_storage::OverlayDefinition {
                            id: forge_storage::OverlayId::new("goal-box"),
                            display_name: "Sub goal".to_owned(),
                            kind_id: "overlay.goal".to_owned(),
                            enabled: true,
                            position: 0,
                            config: forge_storage::OverlayConfig::new(),
                            config_schema_version: 1,
                            generator_version: 1,
                            source_overrides: Vec::new(),
                            credential: forge_types::OverlayCredential::new(
                                OVERLAY_PAGE_CREDENTIAL,
                            ),
                            created_at: OffsetDateTime::UNIX_EPOCH,
                            updated_at: OffsetDateTime::UNIX_EPOCH,
                        }
                    }),
                )
            });
        tdp.action().expect_list().returning(|| Ok(vec![]));
        registered_dispatch_ctx(Arc::new(tdp), true).await
    }

    fn auth_frame(
        token: Option<&str>,
        overlay_credential: Option<&str>,
        preview_connection: bool,
    ) -> WsEnvelope<WsRequest> {
        WsEnvelope {
            id: Some("auth".into()),
            inner: WsRequest::Auth {
                token: token.map(forge_types::Secret::new),
                overlay_credential: overlay_credential.map(forge_types::OverlayCredential::new),
                preview_connection,
            },
        }
    }

    fn make_ctx_with_overlay_root(root: std::path::PathBuf) -> DispatchContext {
        let mut ctx = make_ctx(false, false);
        ctx.services.overlay_root = Arc::new(root);
        ctx
    }

    fn subscribe_to(kinds: impl IntoIterator<Item = String>) -> WsEnvelope<WsRequest> {
        WsEnvelope {
            id: Some("sub".into()),
            inner: WsRequest::Subscribe {
                events: kinds
                    .into_iter()
                    .map(|kind| WireEventFilter {
                        source: Some("twitch".to_owned()),
                        kind: Some(kind),
                    })
                    .collect(),
            },
        }
    }

    fn error_code(resp: &WsEnvelope<WsResponse>) -> Option<&str> {
        match &resp.inner {
            WsResponse::Error { code, .. } => Some(code.as_str()),
            WsResponse::Ok(_) => None,
        }
    }

    fn golden_keys_sorted(value: serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(fields) => {
                let sorted: std::collections::BTreeMap<String, serde_json::Value> = fields
                    .into_iter()
                    .map(|(key, value)| (key, golden_keys_sorted(value)))
                    .collect();
                serde_json::Value::Object(sorted.into_iter().collect())
            }
            serde_json::Value::Array(items) => {
                serde_json::Value::Array(items.into_iter().map(golden_keys_sorted).collect())
            }
            other => other,
        }
    }

    fn assert_matches_golden(events: &[Event], fixture: &str) {
        let emitted: Vec<serde_json::Value> = events
            .iter()
            .map(|event| {
                let mut payload = event.payload.clone();
                if let Some(duration) = payload.get_mut("duration_ms") {
                    assert!(
                        duration.is_u64(),
                        "duration_ms must stay an unsigned integer"
                    );
                    *duration = serde_json::json!(0);
                }
                serde_json::json!({ "source": event.source, "payload": payload })
            })
            .collect();
        let actual = format!(
            "{}\n",
            serde_json::to_string_pretty(&golden_keys_sorted(serde_json::Value::Array(emitted)))
                .unwrap()
        );
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/observability")
            .join(fixture);
        let golden = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            golden == actual,
            "{fixture} drifted:\n--- golden\n{golden}--- emitted\n{actual}"
        );
    }

    mod parse {
        use super::*;

        #[rstest]
        #[case::get_info_with_id(r#"{"id":"1","request":"getInfo"}"#, Some("1"), "GetInfo")]
        #[case::get_actions_without_id(r#"{"request":"getActions"}"#, None, "GetActions")]
        fn reads_request_variant_with_id(
            #[case] json: &str,
            #[case] id: Option<&str>,
            #[case] variant: &str,
        ) {
            let env: WsEnvelope<WsRequest> = serde_json::from_str(json).expect("valid frame");

            assert_eq!(
                (env.id, format!("{:?}", env.inner)),
                (id.map(serde_json::Value::from), variant.to_owned())
            );
        }

        #[test]
        fn do_action_reads_camel_case_fields() {
            let json =
                r#"{"id":"5","request":"doAction","actionId":"abc","args":{"user":"Alice"}}"#;
            let env: WsEnvelope<WsRequest> = serde_json::from_str(json).unwrap();
            assert_eq!(env.id, Some("5".into()));
            match env.inner {
                WsRequest::DoAction { action_id, args } => {
                    assert_eq!(action_id, "abc");
                    assert_eq!(args["user"], "Alice");
                }
                other => panic!("expected DoAction, got {other:?}"),
            }
        }
    }

    mod response {
        use super::*;

        #[test]
        fn error_frame_carries_code_with_message() {
            let env = WsEnvelope {
                id: Some("2".into()),
                inner: WsResponse::Error {
                    code: WsErrorCode::NotFound,
                    message: "action not found".to_owned(),
                },
            };
            let json = serialize_response_frame(&env);
            assert_eq!(json["id"], "2");
            assert_eq!(json["status"], "error");
            assert_eq!(json["error"]["code"], "NOT_FOUND");
            assert_eq!(json["error"]["message"], "action not found");
        }
    }

    mod auth_gate {
        use super::*;

        #[rstest]
        #[case::do_action(WsRequest::DoAction { action_id: "fake-id".to_owned(), args: serde_json::Value::Null })]
        #[case::set_global(WsRequest::SetGlobal { name: "counter".to_owned(), value: serde_json::json!(42), persisted: true })]
        #[case::trigger_code_event(WsRequest::TriggerCodeEvent { name: "my_event".to_owned(), args: serde_json::json!({}) })]
        #[tokio::test]
        async fn mutation_requires_auth(#[case] inner: WsRequest) {
            let ctx = make_ctx(false, false);

            let resp = dispatch(
                WsEnvelope {
                    id: Some("x".into()),
                    inner,
                },
                &ctx,
            )
            .await;

            assert!(matches!(
                resp.inner,
                WsResponse::Error {
                    code: WsErrorCode::Unauthenticated,
                    ..
                }
            ));
        }

        #[rstest]
        #[case::open_by_default(false, "ok")]
        #[case::required_unauthenticated(true, "error")]
        #[tokio::test]
        async fn anonymous_read_follows_reads_switch(
            #[case] reads_required: bool,
            #[case] status: &str,
        ) {
            let ctx = make_ctx(false, reads_required);

            let resp = dispatch(
                WsEnvelope {
                    id: Some("8".into()),
                    inner: WsRequest::GetInfo,
                },
                &ctx,
            )
            .await;

            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], status);
            if reads_required {
                assert_eq!(json["error"]["code"], "UNAUTHENTICATED");
            }
        }

        #[tokio::test]
        async fn rotated_session_refused_mutations() {
            let ctx = make_ctx(false, false);
            let auth = dispatch(
                WsEnvelope {
                    id: Some("a".into()),
                    inner: WsRequest::Auth {
                        token: Some(Secret::new("fg_test-token")),
                        overlay_credential: None,
                        preview_connection: false,
                    },
                },
                &ctx,
            )
            .await;
            assert_eq!(error_code(&auth), None, "the session never authenticated");
            let mut creds = forge_storage::credentials::MockCredentialsRepo::new();
            creds.expect_store().returning(|_, _| Ok(()));
            ctx.services.auth_state.regenerate(&creds).await.unwrap();

            let resp = dispatch(
                WsEnvelope {
                    id: Some("m".into()),
                    inner: WsRequest::TriggerCodeEvent {
                        name: "my_event".to_owned(),
                        args: serde_json::json!({}),
                    },
                },
                &ctx,
            )
            .await;

            assert_eq!(error_code(&resp), Some("UNAUTHENTICATED"));
        }
    }

    mod actions {
        use super::*;

        #[tokio::test]
        async fn empty_without_actions() {
            let ctx = make_ctx(false, false);
            let req = WsEnvelope {
                id: Some("5".into()),
                inner: WsRequest::GetActions,
            };
            let resp = dispatch(req, &ctx).await;
            assert_eq!(resp.id, Some("5".into()));
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["actions"].as_array().unwrap().len(), 0);
        }

        #[tokio::test]
        async fn lists_wire_shape() {
            let action = sample_action();
            let action_id_str = action.id.to_string();
            let actions = vec![action];
            let mut tdp = TestDataProvider::new();
            tdp.action()
                .expect_list()
                .returning(move || Ok(actions.clone()));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(false, dp);
            let req = WsEnvelope {
                id: Some("5".into()),
                inner: WsRequest::GetActions,
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            let actions = json["actions"].as_array().unwrap();
            assert_eq!(actions.len(), 1);
            assert_eq!(actions[0]["id"].as_str().unwrap(), action_id_str);
            assert_eq!(actions[0]["name"], "Test Action");
            assert_eq!(actions[0]["group"], "Chat");
            assert_eq!(actions[0]["enabled"], true);
            assert_eq!(actions[0]["concurrent"], false);
            assert_eq!(actions[0]["bypass_queue_pause"], false);
            assert_eq!(actions[0]["sub_action_count"], 1u64);
            assert!(actions[0]["queue_id"].is_string());
        }

        #[tokio::test]
        async fn do_action_returns_execution_id() {
            let action = sample_action();
            let action_id_str = action.id.to_string();
            let action_clone = action.clone();
            let mut tdp = TestDataProvider::new();
            tdp.action()
                .expect_get()
                .returning(move |_| Ok(Some(action_clone.clone())));
            tdp.history().expect_save_batch().returning(|_| Ok(()));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(true, dp);
            let req = WsEnvelope {
                id: Some("6".into()),
                inner: WsRequest::DoAction {
                    action_id: action_id_str,
                    args: serde_json::json!({ "user": "Alice", "count": 3 }),
                },
            };
            let resp = dispatch(req, &ctx).await;
            assert_eq!(resp.id, Some("6".into()));
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["ok"], true);
            assert!(json["execution_id"].is_string());
            assert!(!json["execution_id"].as_str().unwrap().is_empty());
        }

        #[tokio::test]
        async fn do_action_unknown_not_found() {
            let ctx = make_ctx(true, false);
            let nonexistent = ActionId::new().to_string();
            let req = WsEnvelope {
                id: Some("7".into()),
                inner: WsRequest::DoAction {
                    action_id: nonexistent,
                    args: serde_json::Value::Null,
                },
            };
            let resp = dispatch(req, &ctx).await;
            assert_eq!(resp.id, Some("7".into()));
            match &resp.inner {
                WsResponse::Error { code, message } => {
                    assert_eq!(code.as_str(), "NOT_FOUND");
                    assert!(!message.is_empty());
                }
                other => panic!("expected NOT_FOUND error, got {other:?}"),
            }
        }

        #[tokio::test]
        async fn do_action_emits_only_action_start() {
            let action = sample_action();
            let action_id_str = action.id.to_string();
            let action_clone = action.clone();
            let mut tdp = TestDataProvider::new();
            let listed = action.clone();
            tdp.action()
                .expect_get()
                .returning(move |_| Ok(Some(action_clone.clone())));
            tdp.action()
                .expect_list()
                .returning(move || Ok(vec![listed.clone()]));
            tdp.trigger_instance()
                .expect_instances_by_action()
                .returning(|| Ok(Default::default()));
            tdp.history().expect_save_batch().returning(|_| Ok(()));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(true, dp);
            let mut sub = ctx.services.bus.observe("ws_dispatch_test");

            let req = WsEnvelope {
                id: Some("9".into()),
                inner: WsRequest::DoAction {
                    action_id: action_id_str,
                    args: serde_json::Value::Null,
                },
            };
            let resp = dispatch(req, &ctx).await;
            assert_eq!(serialize_response_frame(&resp)["status"], "ok");

            let mut kinds = Vec::new();
            for _ in 0..40 {
                match tokio::time::timeout(std::time::Duration::from_secs(30), sub.recv()).await {
                    Ok(Ok(ev)) => {
                        let kind = ev.kind.clone();
                        kinds.push(kind);
                        if ev.kind == "action.start" {
                            break;
                        }
                    }
                    _ => break,
                }
            }

            assert!(
                kinds.iter().any(|k| k == "action.start"),
                "engine must still emit action.start for the WS-dispatched execution"
            );
            assert!(
                !kinds.iter().any(|k| k == "action.invoked"),
                "WS do_action must not emit the removed action.invoked event"
            );
        }
    }

    mod events {
        use super::*;

        #[rstest]
        #[case::events(WsRequest::GetEvents { limit: None, since: None }, "events")]
        #[case::active_viewers(WsRequest::GetActiveViewers, "viewers")]
        #[tokio::test]
        async fn empty_bus_lists_nothing(#[case] inner: WsRequest, #[case] list_key: &str) {
            let ctx = make_ctx(false, false);

            let resp = dispatch(
                WsEnvelope {
                    id: Some("13".into()),
                    inner,
                },
                &ctx,
            )
            .await;

            let json = serialize_response_frame(&resp);
            assert_eq!(
                (
                    json["status"].as_str(),
                    json[list_key].as_array().map(Vec::len)
                ),
                (Some("ok"), Some(0))
            );
        }

        #[tokio::test]
        async fn lists_every_event_in_wire_shape() {
            let ctx = make_ctx(false, false);
            for i in 0u32..3 {
                ctx.services.bus.publish(Event::new(
                    EventSource::Core,
                    "test.event",
                    serde_json::json!({ "i": i }),
                ));
            }
            let req = WsEnvelope {
                id: Some("13".into()),
                inner: WsRequest::GetEvents {
                    limit: None,
                    since: None,
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            let events = json["events"].as_array().unwrap();
            assert_eq!(events.len(), 3);
            assert!(events[0]["id"].is_string());
            assert!(events[0]["source"].is_string());
            assert!(events[0]["kind"].is_string());
            assert!(events[0]["timestamp"].is_string());
            assert!(events[0]["payload"].is_object());
            assert_eq!(events[0]["replay"], false);
        }

        #[tokio::test]
        async fn reports_severity_label() {
            let ctx = make_ctx(false, false);
            let mut failed = Event::new(EventSource::Core, "script.failed", serde_json::json!({}));
            failed.severity = forge_events::EventSeverity::Failure;
            ctx.services.bus.publish(failed);
            ctx.services.bus.publish(Event::new(
                EventSource::Core,
                "timer.tick",
                serde_json::json!({}),
            ));

            let resp = dispatch(get_events(None, None), &ctx).await;
            let json = serialize_response_frame(&resp);

            let severities: Vec<(&str, &str)> = json["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|event| {
                    (
                        event["kind"].as_str().unwrap(),
                        event["severity"].as_str().unwrap_or("<absent>"),
                    )
                })
                .collect();
            assert_eq!(
                severities,
                vec![("timer.tick", "neutral"), ("script.failed", "failure")]
            );
        }

        #[rstest]
        #[case::default(None, 100)]
        #[case::below_max(Some(499), 499)]
        #[case::at_max(Some(500), 500)]
        #[case::above_max(Some(501), 500)]
        #[case::u32_max(Some(u32::MAX), 500)]
        #[tokio::test]
        async fn clamps_limit_asked_of_history(#[case] limit: Option<u32>, #[case] asked: usize) {
            let history = ScriptedHistory::failing_replay_with(None);
            let ctx = ctx_over(Arc::clone(&history));

            dispatch(get_events(limit, None), &ctx).await;

            let limits: Vec<usize> = history
                .asked()
                .into_iter()
                .map(|(limit, _)| limit)
                .collect();
            assert_eq!(limits, vec![asked]);
        }

        #[tokio::test]
        async fn forwards_since_anchor() {
            let history = ScriptedHistory::failing_replay_with(None);
            let ctx = ctx_over(Arc::clone(&history));
            let anchor = EventId::new();

            dispatch(get_events(Some(1), Some(anchor.to_string())), &ctx).await;

            assert_eq!(history.asked(), vec![(1, Some(anchor))]);
        }

        #[tokio::test]
        async fn rejects_malformed_since() {
            let history = ScriptedHistory::failing_replay_with(None);
            let ctx = ctx_over(Arc::clone(&history));

            let resp = dispatch(get_events(None, Some("not-an-event-id".to_owned())), &ctx).await;

            assert_eq!(error_code(&resp), Some("INVALID_PAYLOAD"));
            assert!(history.asked().is_empty());
        }
    }

    mod args {
        use super::*;

        #[test]
        fn tagged_shape_stays_object() {
            let stack = super::helpers::build_arg_stack(serde_json::json!({
                "reward": { "type": "bonus", "value": 5 },
            }));

            let Some(forge_types::Variant::Object(reward)) = stack.get("reward") else {
                panic!("the arg must arrive as an object");
            };
            assert_eq!(
                reward.get("type"),
                Some(&forge_types::Variant::String("bonus".to_owned()))
            );
        }

        #[rstest]
        #[case::string(serde_json::json!(PRIVATE_VALUE), "shape", "string")]
        #[case::array(serde_json::json!([PRIVATE_VALUE]), "shape", "array")]
        #[case::too_deep(serde_json::json!({ PRIVATE_KEY: too_deep_to_represent() }), "dropped", "1")]
        fn rejection_logs_shape_only(
            #[case] args: serde_json::Value,
            #[case] field: &str,
            #[case] expected: &str,
        ) {
            let (stack, lines) =
                forge_test_support::log_capture::capture(tracing::Level::TRACE, || {
                    super::helpers::build_arg_stack(args)
                });

            let warnings = forge_test_support::log_capture::forge_warnings(&lines);
            let [warning] = warnings.as_slice() else {
                panic!("expected one warning, got {lines:?}");
            };
            assert_eq!(warning.field(field), Some(expected));
            assert!(stack.snapshot().is_empty());
            assert!(
                !lines
                    .iter()
                    .any(|line| line.mentions(PRIVATE_VALUE) || line.mentions(PRIVATE_KEY)),
                "{lines:?}"
            );
        }

        #[test]
        fn drop_keeps_siblings() {
            let stack = super::helpers::build_arg_stack(serde_json::json!({
                "broken": too_deep_to_represent(),
                "kept": 1,
            }));

            assert_eq!(
                stack.snapshot(),
                BTreeMap::from([("kept".to_owned(), Variant::Int(1))])
            );
        }
    }

    mod replay {
        use super::*;

        #[derive(Clone, Copy)]
        enum ReplayFailure {
            Unknown,
            Storage,
            Malformed,
        }

        #[rstest]
        #[case::not_found(ReplayFailure::Unknown, "NOT_FOUND")]
        #[case::storage_runtime_error(ReplayFailure::Storage, "RUNTIME_ERROR")]
        #[case::malformed_invalid_payload(ReplayFailure::Malformed, "INVALID_PAYLOAD")]
        #[tokio::test]
        async fn maps_failure_to_wire_code(#[case] failure: ReplayFailure, #[case] expected: &str) {
            let ghost = EventId::new();
            let (event_id, scripted) = match failure {
                ReplayFailure::Unknown => (ghost.to_string(), Some(BusError::EventNotFound(ghost))),
                ReplayFailure::Storage => (
                    ghost.to_string(),
                    Some(BusError::Storage(StorageError::Connection {
                        reason: "database is locked".to_owned(),
                    })),
                ),
                ReplayFailure::Malformed => ("not-an-event-id".to_owned(), None),
            };
            let ctx = ctx_over(ScriptedHistory::failing_replay_with(scripted));

            let resp = dispatch(
                WsEnvelope {
                    id: Some("14".into()),
                    inner: WsRequest::ReplayEvent { event_id },
                },
                &ctx,
            )
            .await;

            assert_eq!(error_code(&resp), Some(expected));
        }

        #[tokio::test]
        async fn hides_storage_cause() {
            const CAUSE: &str = "database /home/streamer/forge.db is locked";
            let ctx = ctx_over(ScriptedHistory::failing_replay_with(Some(
                BusError::Storage(StorageError::Connection {
                    reason: CAUSE.to_owned(),
                }),
            )));
            let req = WsEnvelope {
                id: Some("15".into()),
                inner: WsRequest::ReplayEvent {
                    event_id: EventId::new().to_string(),
                },
            };

            let resp = dispatch(req, &ctx).await;

            assert!(!format!("{resp:?}").contains("forge.db"), "{resp:?}");
        }

        #[tokio::test]
        async fn re_emits_event_marked_replay() {
            let ctx = make_ctx(true, false);
            let original = Event::new(EventSource::Core, "test.original", serde_json::json!({}));
            let original_id = original.id.to_string();
            ctx.services.bus.publish(original);

            let mut bus_sub = ctx.services.bus.observe("ws_dispatch_test");

            let req = WsEnvelope {
                id: Some("14".into()),
                inner: WsRequest::ReplayEvent {
                    event_id: original_id,
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["ok"], true);

            let replayed = tokio::time::timeout(HANG_GUARD, bus_sub.recv())
                .await
                .expect("the bus delivered nothing")
                .unwrap();
            assert_eq!(replayed.kind, "test.original");
            assert!(replayed.replay);
        }
    }

    mod subscribe {
        use super::*;

        #[tokio::test]
        async fn registers_filter() {
            let ctx = make_registered_ctx(false, false).await;
            let req = WsEnvelope {
                id: Some("2".into()),
                inner: WsRequest::Subscribe {
                    events: vec![WireEventFilter {
                        source: Some("twitch".to_owned()),
                        kind: Some("chat.message".to_owned()),
                    }],
                },
            };
            let resp = dispatch(req, &ctx).await;
            assert_eq!(resp.id, Some("2".into()));
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(
                json["subscribed"],
                serde_json::json!([{ "source": "twitch", "type": "chat.message" }])
            );

            let subs = ctx
                .services
                .bus_adapter
                .current_subscriptions(ctx.session.client.id)
                .await;
            assert!(subs.contains(&EventFilter::new(
                Some(EventSource::Twitch),
                Some("chat.message".to_owned()),
            )));
        }

        #[tokio::test]
        async fn unsubscribe_removes_filter() {
            let ctx = make_registered_ctx(false, false).await;
            let filter =
                EventFilter::new(Some(EventSource::Twitch), Some("chat.message".to_owned()));
            ctx.services
                .bus_adapter
                .update_subscriptions(
                    ctx.session.client.id,
                    ClientFilterSet::new(HashSet::from([filter.clone()])),
                )
                .await;

            let req = WsEnvelope {
                id: Some("3".into()),
                inner: WsRequest::Unsubscribe {
                    events: vec![WireEventFilter {
                        source: Some("twitch".to_owned()),
                        kind: Some("chat.message".to_owned()),
                    }],
                },
            };
            let resp = dispatch(req, &ctx).await;
            assert_eq!(resp.id, Some("3".into()));
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(
                json["unsubscribed"],
                serde_json::json!([{ "source": "twitch", "type": "chat.message" }])
            );

            let subs = ctx
                .services
                .bus_adapter
                .current_subscriptions(ctx.session.client.id)
                .await;
            assert!(!subs.contains(&filter));
        }

        #[tokio::test]
        async fn accumulates_across_calls() {
            let ctx = make_registered_ctx(false, false).await;
            let req1 = WsEnvelope {
                id: Some("2".into()),
                inner: WsRequest::Subscribe {
                    events: vec![WireEventFilter {
                        source: Some("twitch".to_owned()),
                        kind: None,
                    }],
                },
            };
            dispatch(req1, &ctx).await;

            let req2 = WsEnvelope {
                id: Some("3".into()),
                inner: WsRequest::Subscribe {
                    events: vec![WireEventFilter {
                        source: Some("obs".to_owned()),
                        kind: None,
                    }],
                },
            };
            dispatch(req2, &ctx).await;

            let subs = ctx
                .services
                .bus_adapter
                .current_subscriptions(ctx.session.client.id)
                .await;
            assert_eq!(subs.len(), 2);
        }

        #[rstest]
        #[case::subscribe(true)]
        #[case::unsubscribe(false)]
        #[tokio::test]
        async fn refuses_unknown_source(#[case] subscribe: bool) {
            let ctx = make_registered_ctx(false, false).await;
            let events = vec![
                WireEventFilter {
                    source: Some("twitch".to_owned()),
                    kind: None,
                },
                WireEventFilter {
                    source: Some("not-a-source".to_owned()),
                    kind: None,
                },
            ];
            let request = if subscribe {
                WsRequest::Subscribe { events }
            } else {
                WsRequest::Unsubscribe { events }
            };

            let resp = dispatch(
                WsEnvelope {
                    id: Some(1.into()),
                    inner: request,
                },
                &ctx,
            )
            .await;

            let json = serialize_response_frame(&resp);
            assert_eq!(json["error"]["code"], "INVALID_PAYLOAD");
            assert!(
                json["error"]["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("not-a-source")),
                "{json}"
            );
            assert!(
                ctx.services
                    .bus_adapter
                    .current_subscriptions(ctx.session.client.id)
                    .await
                    .is_empty()
            );
        }

        #[tokio::test]
        async fn star_kind_registers_wildcard() {
            let ctx = make_registered_ctx(false, false).await;
            let req = WsEnvelope {
                id: Some("4".into()),
                inner: WsRequest::Subscribe {
                    events: vec![WireEventFilter {
                        source: Some("twitch".to_owned()),
                        kind: Some("*".to_owned()),
                    }],
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");

            let subs = ctx
                .services
                .bus_adapter
                .current_subscriptions(ctx.session.client.id)
                .await;
            assert!(subs.contains(&EventFilter::new(Some(EventSource::Twitch), None)));
        }

        #[tokio::test]
        async fn cap_counts_distinct_filters() {
            let ctx = make_registered_ctx(false, false).await;
            let at_cap: Vec<String> = (0..MAX_SUBSCRIPTIONS_PER_CLIENT)
                .map(|n| format!("kind.{n}"))
                .collect();

            let filled = dispatch(subscribe_to(at_cap.clone()), &ctx).await;
            assert_eq!(
                error_code(&filled),
                None,
                "the cap itself must be reachable"
            );

            let repeated = dispatch(subscribe_to(at_cap.iter().take(1).cloned()), &ctx).await;
            assert_eq!(
                error_code(&repeated),
                None,
                "a filter the connection already holds adds nothing and must not count"
            );

            let over = dispatch(subscribe_to(["kind.one-too-many".to_owned()]), &ctx).await;
            assert_eq!(error_code(&over), Some("TOO_MANY_SUBSCRIPTIONS"));
            assert_eq!(
                ctx.services
                    .bus_adapter
                    .current_subscriptions(ctx.session.client.id)
                    .await
                    .len(),
                MAX_SUBSCRIPTIONS_PER_CLIENT,
                "a refused subscribe must leave the held filters as they were"
            );
        }
    }

    mod info {
        use super::*;

        #[tokio::test]
        async fn idle_server_reports_empty_telemetry() {
            let ctx = make_ctx(false, false);
            let req = WsEnvelope {
                id: Some("1".into()),
                inner: WsRequest::GetInfo,
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
            assert!(json["uptime_seconds"].is_number());
            let clients = json["connected_clients"].as_array().unwrap();
            assert!(clients.is_empty());
            assert_eq!(json["bandwidth"]["outbound_bytes_total"], 0u64);
            assert_eq!(json["bandwidth"]["peak_outbound_bytes_per_second"], 0u64);
            assert_eq!(json["available_platforms"], serde_json::json!([]));
        }

        #[tokio::test]
        async fn reports_connected_client_telemetry() {
            let ctx = make_registered_ctx(false, false).await;
            ctx.services
                .bus_adapter
                .attach_session(ctx.session.client.id, Arc::clone(&ctx.session.client))
                .await;

            let req = WsEnvelope {
                id: Some("1".into()),
                inner: WsRequest::GetInfo,
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            let clients = json["connected_clients"].as_array().unwrap();
            assert_eq!(clients.len(), 1);
            assert!(clients[0]["client_id"].as_str().unwrap().starts_with("ws_"));
            assert_eq!(clients[0]["bytes_sent"], 0);
            assert_eq!(clients[0]["events_per_second"], 0.0);
            assert_eq!(clients[0]["subscriptions"], serde_json::json!([]));
        }

        #[tokio::test]
        async fn reports_configured_platforms() {
            let mut ctx = make_ctx(false, false);
            ctx.services.server_info = ServerInfo::serving(BTreeSet::from([
                forge_types::PlatformId::Kick,
                forge_types::PlatformId::Twitch,
            ]));
            let req = WsEnvelope {
                id: Some("ap".into()),
                inner: WsRequest::GetInfo,
            };

            let json = serialize_response_frame(&dispatch(req, &ctx).await);

            assert_eq!(
                json["available_platforms"],
                serde_json::json!(["twitch", "kick"])
            );
        }
    }

    mod globals {
        use super::*;

        #[tokio::test]
        async fn lists_wire_shape() {
            let entry = sample_global_entry();
            let entries = vec![entry];
            let mut tdp = TestDataProvider::new();
            tdp.globals()
                .expect_list()
                .returning(move || Ok(entries.clone()));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(false, dp);
            let req = WsEnvelope {
                id: Some("8".into()),
                inner: WsRequest::GetGlobals,
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            let globals = json["globals"].as_array().unwrap();
            assert_eq!(globals.len(), 1);
            assert_eq!(globals[0]["key"], "counter");
            assert_eq!(globals[0]["value"], 42i64);
            assert_eq!(globals[0]["type"], "int");
            assert_eq!(globals[0]["persisted"], true);
            assert_eq!(globals[0]["reads"], 5u64);
            assert_eq!(globals[0]["writes"], 2u64);
            assert!(globals[0]["last_modified"].is_string());
        }

        #[tokio::test]
        async fn get_existing_value() {
            let entry = sample_global_entry();
            let entry_clone = entry.clone();
            let mut tdp = TestDataProvider::new();
            tdp.globals()
                .expect_get()
                .returning(move |_| Ok(Some(entry_clone.value.clone())));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(false, dp);
            let req = WsEnvelope {
                id: Some("9".into()),
                inner: WsRequest::GetGlobal {
                    name: "counter".to_owned(),
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["name"], "counter");
            assert_eq!(json["value"], 42i64);
            assert_eq!(json["type"], "int");
        }

        #[tokio::test]
        async fn get_missing_not_found() {
            let ctx = make_ctx(false, false);
            let req = WsEnvelope {
                id: Some("9".into()),
                inner: WsRequest::GetGlobal {
                    name: "missing".to_owned(),
                },
            };
            let resp = dispatch(req, &ctx).await;
            match resp.inner {
                WsResponse::Error { code, .. } => assert_eq!(code.as_str(), "NOT_FOUND"),
                other => panic!("expected NOT_FOUND error, got {other:?}"),
            }
        }

        #[tokio::test]
        async fn set_with_auth() {
            let ctx = make_ctx(true, false);
            let req = WsEnvelope {
                id: Some("10".into()),
                inner: WsRequest::SetGlobal {
                    name: "counter".to_owned(),
                    value: serde_json::json!(99),
                    persisted: false,
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(
                (&json["status"], &json["ok"]),
                (&serde_json::json!("ok"), &serde_json::json!(true))
            );
        }

        #[tokio::test]
        async fn set_event_matches_golden() {
            let mut tdp = TestDataProvider::new();
            tdp.globals()
                .expect_get()
                .returning(|_| Ok(Some(forge_types::Variant::Int(41))));
            tdp.globals().expect_set().returning(|_, _, _| Ok(()));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(true, dp);
            let mut bus_sub = ctx.services.bus.observe("ws_dispatch_test");
            for (value, persisted) in [
                (serde_json::json!(99), false),
                (serde_json::json!("ninety"), true),
            ] {
                let req = WsEnvelope {
                    id: Some("10".into()),
                    inner: WsRequest::SetGlobal {
                        name: "counter".to_owned(),
                        value,
                        persisted,
                    },
                };
                dispatch(req, &ctx).await;
            }

            let mut events = Vec::new();
            while events.len() < 2 {
                let event = tokio::time::timeout(HANG_GUARD, bus_sub.recv())
                    .await
                    .expect("the bus delivered nothing")
                    .unwrap();
                if event.kind == "global.set" {
                    events.push(event);
                }
            }
            assert_matches_golden(&events, "global.set.json");
        }
    }

    mod mutations {
        use super::*;

        #[rstest]
        #[case::null_global_value(WsRequest::SetGlobal { name: "counter".to_owned(), value: serde_json::Value::Null, persisted: false })]
        #[case::bad_code_event_name(WsRequest::TriggerCodeEvent { name: "Invalid-Name!".to_owned(), args: serde_json::json!({}) })]
        #[case::empty_code_event_name(WsRequest::TriggerCodeEvent { name: String::new(), args: serde_json::json!({}) })]
        #[tokio::test]
        async fn refuses_invalid_payload(#[case] inner: WsRequest) {
            let ctx = make_ctx(true, false);

            let resp = dispatch(
                WsEnvelope {
                    id: Some("10".into()),
                    inner,
                },
                &ctx,
            )
            .await;

            assert!(matches!(
                resp.inner,
                WsResponse::Error {
                    code: WsErrorCode::InvalidPayload,
                    ..
                }
            ));
        }
    }

    mod user_globals {
        use super::*;

        #[tokio::test]
        async fn empty_without_store() {
            let ctx = make_ctx(false, false);
            let req = WsEnvelope {
                id: Some("11".into()),
                inner: WsRequest::GetUserGlobals {
                    broadcaster_id: "12345678".to_owned(),
                    user_id: None,
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["globals"].as_array().unwrap().len(), 0);
        }

        #[tokio::test]
        async fn filters_by_user() {
            let entry = sample_user_global_entry();
            let other_entry = forge_storage::UserGlobalEntry {
                broadcaster_id: "12345678".to_string(),
                platform: Some(forge_types::PlatformId::Twitch),
                user_id: "11111111".to_string(),
                name: "other".to_string(),
                value: forge_types::Variant::Int(0),
                last_modified: OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
            };
            let stored = [entry, other_entry];
            let mut tdp = TestDataProvider::new();
            tdp.user_globals()
                .expect_list_for_user()
                .returning(move |broadcaster_id, user_id| {
                    Ok(stored
                        .iter()
                        .filter(|e| e.broadcaster_id == broadcaster_id && e.user_id == user_id)
                        .cloned()
                        .collect())
                });
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(false, dp);
            let req = WsEnvelope {
                id: Some("11".into()),
                inner: WsRequest::GetUserGlobals {
                    broadcaster_id: "12345678".to_owned(),
                    user_id: Some("87654321".to_owned()),
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            let globals = json["globals"].as_array().unwrap();
            assert_eq!(globals.len(), 1);
            assert_eq!(globals[0]["user_id"], "87654321");
            assert_eq!(globals[0]["key"], "points");
            assert_eq!(globals[0]["value"], 500i64);
            assert_eq!(globals[0]["type"], "int");
            assert!(globals[0]["last_modified"].is_string());
        }

        #[tokio::test]
        async fn lists_broadcaster_without_user() {
            let entry1 = sample_user_global_entry();
            let entry2 = forge_storage::UserGlobalEntry {
                broadcaster_id: "12345678".to_string(),
                platform: Some(forge_types::PlatformId::Twitch),
                user_id: "11111111".to_string(),
                name: "level".to_string(),
                value: forge_types::Variant::Int(5),
                last_modified: OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap(),
            };
            let all_entries = vec![entry1, entry2];
            let mut tdp = TestDataProvider::new();
            tdp.user_globals()
                .expect_list_for_broadcaster()
                .returning(move |_| Ok(all_entries.clone()));
            let dp: Arc<dyn DataProvider> = Arc::new(tdp);
            let ctx = make_ctx_with_dp(false, dp);
            let req = WsEnvelope {
                id: Some("11".into()),
                inner: WsRequest::GetUserGlobals {
                    broadcaster_id: "12345678".to_owned(),
                    user_id: None,
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            let globals = json["globals"].as_array().unwrap();
            assert_eq!(globals.len(), 2);
        }
    }

    mod code_event {
        use super::*;

        #[tokio::test]
        async fn publishes_custom_event() {
            let ctx = make_ctx(true, false);
            let mut bus_sub = ctx.services.bus.observe("ws_dispatch_test");
            let req = WsEnvelope {
                id: Some("12".into()),
                inner: WsRequest::TriggerCodeEvent {
                    name: "my_event".to_owned(),
                    args: serde_json::json!({ "scene": "Gameplay" }),
                },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert_eq!(json["ok"], true);

            let event = tokio::time::timeout(HANG_GUARD, bus_sub.recv())
                .await
                .expect("the bus delivered nothing")
                .unwrap();
            assert_eq!(event.source, EventSource::Server);
            assert_eq!(event.kind, "custom.my_event");
            assert_eq!(event.payload["scene"], "Gameplay");
        }
    }

    mod authenticate {
        use super::*;

        #[tokio::test]
        async fn correct_token_records_generation() {
            let ctx = make_ctx(false, true);
            let req = WsEnvelope {
                id: Some("a1".into()),
                inner: WsRequest::Auth {
                    token: Some(Secret::new("fg_test-token")),
                    overlay_credential: None,
                    preview_connection: false,
                },
            };
            let resp = dispatch(req, &ctx).await;
            match resp.inner {
                WsResponse::Ok(data) => {
                    assert_eq!(data.get("authenticated"), Some(&serde_json::json!(true)));
                }
                other => panic!("expected ok response, got {other:?}"),
            }
            assert_eq!(
                ctx.session.client.bearer_generation(),
                Some(ctx.services.auth_state.token_generation()),
                "the session must record the generation of the token it presented"
            );
        }

        #[rstest]
        #[case::wrong("wrong-token")]
        #[case::empty("")]
        #[tokio::test]
        async fn bad_token_fails(#[case] token: &str) {
            let ctx = make_ctx(false, true);

            let resp = dispatch(
                WsEnvelope {
                    id: Some("a2".into()),
                    inner: WsRequest::Auth {
                        token: Some(Secret::new(token)),
                        overlay_credential: None,
                        preview_connection: false,
                    },
                },
                &ctx,
            )
            .await;

            assert!(matches!(
                resp.inner,
                WsResponse::Error {
                    code: WsErrorCode::AuthFailed,
                    ..
                }
            ));
        }

        #[rstest]
        #[case::both(Some("fg_test-token"), Some(OVERLAY_PAGE_CREDENTIAL))]
        #[case::neither(None, None)]
        #[tokio::test]
        async fn refuses_credential_mix(
            #[case] token: Option<&str>,
            #[case] overlay_credential: Option<&str>,
        ) {
            let ctx = make_ctx(false, true);

            let resp = dispatch(auth_frame(token, overlay_credential, false), &ctx).await;

            assert!(matches!(
                resp.inner,
                WsResponse::Error {
                    code: WsErrorCode::AuthFailed,
                    ..
                }
            ));
            assert!(ctx.session.client.bearer_generation().is_none());
        }
    }

    mod viewers {
        use super::*;

        #[tokio::test]
        async fn dedupes_by_platform_id_pair() {
            let ctx = make_ctx(false, false);
            let twitch = |id, name| {
                chat_event(
                    EventSource::Twitch,
                    "twitch.channel.chat.message",
                    Some((id, name)),
                    None,
                )
            };
            ctx.services.bus.publish(twitch("111", "alice"));
            ctx.services.bus.publish(twitch("111", "alice"));
            ctx.services.bus.publish(twitch("222", "bob"));
            ctx.services.bus.publish(chat_event(
                EventSource::Kick,
                "kick.chat.message.sent",
                Some(("111", "alice")),
                None,
            ));

            let viewers = active_viewers(&ctx).await;

            assert_eq!(viewers.len(), 3);
            viewer_of(&viewers, "twitch", "111");
            viewer_of(&viewers, "twitch", "222");
            viewer_of(&viewers, "kick", "111");
        }

        #[rstest]
        #[case::youtube(
            EventSource::YouTube,
            "youtube.chat.message",
            "youtube",
            "UCyt",
            "Yuliia"
        )]
        #[case::kick(EventSource::Kick, "kick.chat.message.sent", "kick", "77", "kicker")]
        #[tokio::test]
        async fn login_from_envelope_name(
            #[case] source: EventSource,
            #[case] kind: &str,
            #[case] platform: &str,
            #[case] id: &str,
            #[case] name: &str,
        ) {
            let ctx = make_ctx(false, false);
            ctx.services
                .bus
                .publish(chat_event(source, kind, Some((id, name)), None));

            let viewers = active_viewers(&ctx).await;

            assert_eq!(viewer_of(&viewers, platform, id)["login"], name);
        }

        #[tokio::test]
        async fn twitch_login_wins_over_envelope_name() {
            let ctx = make_ctx(false, false);
            ctx.services.bus.publish(chat_event(
                EventSource::Twitch,
                "twitch.channel.chat.message",
                Some(("111", "Alice_Display")),
                Some(serde_json::json!({ "login": "alice", "roles": ["moderator", "vip"] })),
            ));

            let viewers = active_viewers(&ctx).await;

            let alice = viewer_of(&viewers, "twitch", "111");
            assert_eq!(
                (&alice["login"], &alice["roles"]),
                (
                    &serde_json::json!("alice"),
                    &serde_json::json!(["moderator", "vip"])
                )
            );
        }

        #[tokio::test]
        async fn empty_twitch_login_falls_back_to_envelope_name() {
            let ctx = make_ctx(false, false);
            ctx.services.bus.publish(chat_event(
                EventSource::Twitch,
                "twitch.channel.chat.message",
                Some(("222", "Bob_Display")),
                Some(serde_json::json!({ "login": "", "roles": [] })),
            ));

            let viewers = active_viewers(&ctx).await;

            assert_eq!(viewer_of(&viewers, "twitch", "222")["login"], "Bob_Display");
        }

        #[rstest]
        #[case::no_envelope(None, Some(serde_json::json!({ "login": "legacy", "id": "9", "roles": [] })))]
        #[case::empty_id(Some(("", "nameless")), None)]
        #[tokio::test]
        async fn skips_chat_without_viewer_envelope(
            #[case] envelope: Option<(&str, &str)>,
            #[case] payload: Option<serde_json::Value>,
        ) {
            let ctx = make_ctx(false, false);
            ctx.services.bus.publish(chat_event(
                EventSource::Twitch,
                "twitch.channel.chat.message",
                envelope,
                payload,
            ));

            assert!(active_viewers(&ctx).await.is_empty());
        }

        #[tokio::test]
        async fn counts_only_platform_sources() {
            let ctx = make_ctx(false, false);
            ctx.services.bus.publish(chat_event(
                EventSource::Server,
                "server.chat.relay",
                Some(("1", "relayed")),
                None,
            ));
            ctx.services.bus.publish(chat_event(
                EventSource::Core,
                "core.chat.echo",
                Some(("2", "echoed")),
                None,
            ));
            ctx.services.bus.publish(chat_event(
                EventSource::Kick,
                "kick.chat.message.sent",
                Some(("3", "kicker")),
                None,
            ));

            let viewers = active_viewers(&ctx).await;

            assert_eq!(viewers.len(), 1);
            viewer_of(&viewers, "kick", "3");
        }

        #[tokio::test]
        async fn ignores_non_chat_kinds() {
            let ctx = make_ctx(false, false);
            ctx.services.bus.publish(Event::new(
                EventSource::Twitch,
                "platform.connection.changed",
                serde_json::json!({ "state": "connected" }),
            ));
            ctx.services.bus.publish(Event::new(
                EventSource::Core,
                "action.start",
                serde_json::json!({}),
            ));
            let req = WsEnvelope {
                id: Some("av3".into()),
                inner: WsRequest::GetActiveViewers,
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["viewers"].as_array().unwrap().len(), 0);
        }
    }

    mod overlay_auth {
        use super::*;

        #[tokio::test]
        async fn credential_promotes_without_bearer() {
            let ctx = make_overlay_credential_ctx(true).await;

            let resp = dispatch(auth_frame(None, Some(OVERLAY_PAGE_CREDENTIAL), false), &ctx).await;

            assert!(
                matches!(resp.inner, WsResponse::Ok(_)),
                "a page presenting its own credential was refused: {:?}",
                resp.inner
            );
            assert!(
                ctx.session.overlay_channel_swap.lock().await.is_some(),
                "the connection was never promoted, so this proves nothing about what it grants"
            );
            assert!(
                ctx.session.client.bearer_generation().is_none(),
                "a read-scoped overlay credential unlocked every authenticated method"
            );
        }

        #[rstest]
        #[case::browser_source(false, forge_overlay_delivery::OverlayReceivers { sources: 1, preview_tabs: 0 })]
        #[case::preview_tab(true, forge_overlay_delivery::OverlayReceivers { sources: 0, preview_tabs: 1 })]
        #[tokio::test]
        async fn promotes_by_class_addressed_same(
            #[case] preview_connection: bool,
            #[case] expected: forge_overlay_delivery::OverlayReceivers,
        ) {
            let ctx = make_overlay_credential_ctx(true).await;

            let resp = dispatch(
                auth_frame(None, Some(OVERLAY_PAGE_CREDENTIAL), preview_connection),
                &ctx,
            )
            .await;

            assert!(matches!(resp.inner, WsResponse::Ok(_)), "{:?}", resp.inner);
            assert_eq!(
                ctx.services
                    .bus_adapter
                    .deliver_overlay_content(
                        &forge_storage::OverlayId::new("goal-box"),
                        &serde_json::json!({ "value": "42" }),
                        None,
                    )
                    .await,
                expected
            );
            ctx.services
                .bus_adapter
                .attach_session(ctx.session.client.id, Arc::clone(&ctx.session.client))
                .await;
            assert_eq!(
                ctx.services.bus_adapter.client_rows().await.is_empty(),
                preview_connection
            );
        }

        #[tokio::test]
        async fn unknown_credential_refused() {
            let ctx = make_overlay_credential_ctx(false).await;

            let resp = dispatch(auth_frame(None, Some(OVERLAY_PAGE_CREDENTIAL), false), &ctx).await;

            match resp.inner {
                WsResponse::Error { code, .. } => assert_eq!(code.as_str(), "AUTH_FAILED"),
                other => panic!("expected AUTH_FAILED, got {other:?}"),
            }
            assert!(
                ctx.session.overlay_channel_swap.lock().await.is_none(),
                "an unknown credential still put the connection onto the overlay delivery channel"
            );
        }
    }

    mod overlay_files {
        use super::*;

        #[tokio::test]
        async fn empty_root_lists_nothing_hiding_root() {
            let tmp = tempfile::tempdir().expect("tempdir");
            let ctx = make_ctx_with_overlay_root(tmp.path().to_path_buf());
            let req = WsEnvelope {
                id: Some("of1".into()),
                inner: WsRequest::GetOverlayFiles { recursive: false },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            assert_eq!(json["status"], "ok");
            assert!(
                json.get("root_path").is_none(),
                "the overlay directory path must not reach a client"
            );
            assert_eq!(json["files"].as_array().unwrap().len(), 0);
        }

        #[tokio::test]
        async fn non_recursive_lists_top_level() {
            let tmp = tempfile::tempdir().expect("tempdir");
            let root = tmp.path();
            std::fs::write(root.join("alerts.html"), b"<html/>").expect("write");
            std::fs::create_dir_all(root.join("sub")).expect("mkdir");
            std::fs::write(root.join("sub").join("nested.js"), b"//").expect("write nested");

            let ctx = make_ctx_with_overlay_root(root.to_path_buf());
            let req = WsEnvelope {
                id: Some("of2".into()),
                inner: WsRequest::GetOverlayFiles { recursive: false },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            let files = json["files"].as_array().unwrap();
            assert_eq!(files.len(), 2);
            let names: HashSet<&str> = files.iter().map(|f| f["name"].as_str().unwrap()).collect();
            assert!(names.contains("alerts.html"));
            assert!(names.contains("sub"));
            assert!(!names.iter().any(|n| n.contains("nested.js")));
            let alerts = files.iter().find(|f| f["name"] == "alerts.html").unwrap();
            assert_eq!(alerts["mime"], "text/html");
            assert_eq!(alerts["kind"], "file");
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn filters_escaping_symlink() {
            let outside = tempfile::tempdir().expect("outside tempdir");
            std::fs::write(outside.path().join("secret.txt"), b"shh").expect("write secret");
            let root = tempfile::tempdir().expect("root tempdir");
            std::os::unix::fs::symlink(outside.path(), root.path().join("escape"))
                .expect("symlink");

            let ctx = make_ctx_with_overlay_root(root.path().to_path_buf());
            let req = WsEnvelope {
                id: Some("of3".into()),
                inner: WsRequest::GetOverlayFiles { recursive: true },
            };
            let resp = dispatch(req, &ctx).await;
            let json = serialize_response_frame(&resp);
            let files = json["files"].as_array().unwrap();
            assert!(
                !files
                    .iter()
                    .any(|f| f["name"].as_str().unwrap().contains("secret"))
            );
        }
    }
}
