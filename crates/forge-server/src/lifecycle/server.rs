use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router, middleware};
use tokio::net::TcpListener;

use forge_bus::EventHistory;
use forge_engine::ActionEngineHandle;
use forge_events::EventObserver;
use forge_storage::{
    ActionRepo, CredentialsRepo, GlobalsRepo, OverlayRepo, SettingsRepo, UserGlobalsRepo,
    read_setting,
};

use crate::access::auth::AuthState;
use crate::access::origin::{accepts_host, build_allowed_origins};
use crate::access::policy::RequestAccess;
use crate::delivery::bus_adapter::BusAdapter;
use crate::delivery::delivery_hub::DeliveryHub;
use crate::files::audio_clips::AudioClipStore;
use crate::lifecycle::listener::{GuardedListener, PeerInfo};
use crate::lifecycle::server_info::ServerInfo;
use crate::protocol::Services;
use crate::routes::refusal::{RefusalCode, refusal_response};
use crate::routes::{api_v1, audio, overlays, ws};
use crate::settings;
use crate::{ServerConfig, ServerError, ServerHandle, ServerTiming};

const BEARER_PREFIX: &str = "Bearer ";

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) auth: Arc<AuthState>,
    pub(crate) bus: Arc<dyn EventHistory>,
    pub(crate) bus_adapter: Arc<BusAdapter>,
    pub(crate) actions: Arc<dyn ActionRepo>,
    pub(crate) globals: Arc<dyn GlobalsRepo>,
    pub(crate) user_globals: Arc<dyn UserGlobalsRepo>,
    pub(crate) overlays: Arc<dyn OverlayRepo>,
    pub(crate) credentials: Arc<dyn CredentialsRepo>,
    pub(crate) settings: Arc<dyn SettingsRepo>,
    pub(crate) server_info: Arc<ServerInfo>,
    pub(crate) action_engine: Arc<ActionEngineHandle>,
    pub(crate) audio_clips: Arc<AudioClipStore>,
    pub(crate) overlay_root: Arc<std::path::PathBuf>,
    pub(crate) default_overlay_root: Arc<std::path::PathBuf>,
    pub(crate) overlay_cors_any_origin: bool,
    pub(crate) bind_addr: std::net::SocketAddr,
    pub(crate) allowed_origins: Arc<HashSet<String>>,
    pub(crate) timing: ServerTiming,
}

impl AppState {
    pub(crate) fn services(&self) -> Services {
        Services {
            bus: Arc::clone(&self.bus),
            bus_adapter: Arc::clone(&self.bus_adapter),
            actions: Arc::clone(&self.actions),
            globals: Arc::clone(&self.globals),
            user_globals: Arc::clone(&self.user_globals),
            overlays: Arc::clone(&self.overlays),
            auth_state: Arc::clone(&self.auth),
            credentials: Arc::clone(&self.credentials),
            server_info: Arc::clone(&self.server_info),
            action_engine: Arc::clone(&self.action_engine),
            overlay_root: Arc::clone(&self.overlay_root),
        }
    }
}

async fn build_state(config: ServerConfig, bind_addr: SocketAddr) -> Result<AppState, ServerError> {
    let auth = AuthState::load(config.auth_required_for_reads, config.credentials.as_ref()).await?;
    auth.set_lan_exposed(is_lan_bind(bind_addr.ip()));
    auth.overlay_token().set_required(
        read_setting(
            config.settings.as_ref(),
            &settings::HTTP_OVERLAY_REQUIRE_TOKEN,
        )
        .await?,
    );
    let bus = Arc::clone(&config.event_bus);
    let observer: Arc<dyn EventObserver> = bus.clone();
    let bus_adapter = config
        .delivery_hub
        .unwrap_or_else(|| DeliveryHub::new(observer))
        .adapter();
    let allowed_origins = Arc::new(build_allowed_origins(bind_addr, &config.additional_origins));
    Ok(AppState {
        auth,
        bus,
        bus_adapter,
        actions: config.actions,
        globals: config.globals,
        user_globals: config.user_globals,
        overlays: config.overlays,
        credentials: config.credentials,
        settings: config.settings,
        server_info: ServerInfo::serving(config.available_platforms),
        action_engine: config.action_engine,
        audio_clips: AudioClipStore::new(),
        overlay_root: Arc::new(config.overlay_root),
        default_overlay_root: Arc::new(config.default_overlay_root),
        overlay_cors_any_origin: config.overlay_cors_any_origin,
        bind_addr,
        allowed_origins,
        timing: config.timing,
    })
}

pub async fn start_server(config: ServerConfig) -> Result<ServerHandle, ServerError> {
    let addr = config.bind_addr;
    validate_lan_bind(&addr, config.lan_bind_enabled)?;
    let listener = TcpListener::bind(addr)
        .await
        .map_err(|source| ServerError::Bind {
            addr: addr.to_string(),
            source,
        })?;
    let bind_addr = listener.local_addr().unwrap_or(addr);
    let state = build_state(config, bind_addr).await?;
    Ok(serve_on(listener, state))
}

pub async fn stopped_server(config: ServerConfig) -> Result<ServerHandle, ServerError> {
    let bind_addr = config.bind_addr;
    let state = build_state(config, bind_addr).await?;
    Ok(ServerHandle::stopped(state, bind_addr))
}

pub(crate) fn is_lan_bind(address: IpAddr) -> bool {
    !address.to_canonical().is_loopback()
}

pub(crate) fn validate_lan_bind(
    addr: &SocketAddr,
    lan_bind_enabled: bool,
) -> Result<(), ServerError> {
    if is_lan_bind(addr.ip()) && !lan_bind_enabled {
        return Err(ServerError::LanBindNotEnabled {
            addr: addr.to_string(),
        });
    }
    Ok(())
}

async fn metrics_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    state.server_info.record_http_request();
    next.run(request).await
}

async fn auth_middleware(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if RequestAccess::of_http_method(request.method()).needs_credential(&state.auth) {
        let maybe_token = request
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix(BEARER_PREFIX))
            .map(str::trim);

        let authorized = match maybe_token {
            Some(token) => state.auth.verify(token).await,
            None => false,
        };

        if !authorized {
            return unauthenticated_response();
        }
    }

    next.run(request).await
}

fn unauthenticated_response() -> Response {
    refusal_response(
        StatusCode::UNAUTHORIZED,
        RefusalCode::Unauthenticated,
        "Bearer token required",
    )
}

async fn host_middleware(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .map(|value| value.to_str().ok());
    let accepted = match host {
        None => true,
        Some(host) => host.is_some_and(|host| accepts_host(&state.allowed_origins, host)),
    };
    if !accepted {
        return misdirected_response();
    }
    next.run(request).await
}

fn misdirected_response() -> Response {
    refusal_response(
        StatusCode::MISDIRECTED_REQUEST,
        RefusalCode::HostNotAllowed,
        "Host not allowed; open the server by IP address or add the origin in Settings",
    )
}

fn build_router(state: AppState, shutdown: tokio::sync::watch::Receiver<bool>) -> Router {
    let host_guard = middleware::from_fn_with_state(state.clone(), host_middleware);
    let api_routes = api_v1::router()
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ))
        .route_layer(host_guard.clone());

    Router::new()
        .route("/ws/v1/", get(ws::ws_handler).layer(Extension(shutdown)))
        .nest("/api/v1", api_routes)
        .route(
            &format!(
                "/{}/{{*path}}",
                crate::lifecycle::overlay_url::OVERLAY_ROUTE
            ),
            get(overlays::serve_overlay_file).route_layer(host_guard.clone()),
        )
        .route(
            overlays::FAVICON_PATH,
            get(overlays::serve_empty_favicon).route_layer(host_guard.clone()),
        )
        .merge(audio::router().route_layer(host_guard))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            metrics_middleware,
        ))
        .with_state(state)
}

pub(crate) fn serve_on_with_shutdown(
    listener: TcpListener,
    state: AppState,
    run_state_tx: tokio::sync::watch::Sender<bool>,
) -> (
    tokio::task::JoinHandle<Result<(), ServerError>>,
    tokio::sync::watch::Sender<bool>,
) {
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::watch::channel(false);
    let read_timeout = state.timing.request_read_timeout;
    let app =
        build_router(state, shutdown_rx.clone()).into_make_service_with_connect_info::<PeerInfo>();
    let listener = GuardedListener::new(listener).with_read_timeout(read_timeout);
    let join = tokio::spawn(async move {
        let result = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                crate::routes::ws::shutdown_signalled(&mut shutdown_rx).await;
            })
            .await
            .map_err(|e| ServerError::Io(std::io::Error::other(e)));
        run_state_tx.send_replace(false);
        result
    });
    (join, shutdown_tx)
}

fn serve_on(listener: TcpListener, state: AppState) -> ServerHandle {
    let bind_addr = listener.local_addr().unwrap_or(state.bind_addr);
    let stored_state = state.clone();
    let (run_state_tx, _run_state_rx) = tokio::sync::watch::channel(true);
    let (reported_tx, reported_rx) = tokio::sync::watch::channel(true);
    let (join, shutdown_tx) = serve_on_with_shutdown(listener, state, reported_tx);
    let handle = ServerHandle::new(join, shutdown_tx, stored_state, bind_addr, run_state_tx);
    handle.adopt_generation(reported_rx);
    handle
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Arc, Mutex};

    use rstest::rstest;

    use async_trait::async_trait;
    use forge_bus::{EventBus, NullEventLogRepo};
    use forge_storage::{CredentialsRepo, SettingsRepo};
    use time::OffsetDateTime;
    use tokio::net::TcpListener;
    use tracing::Level;

    use super::{
        AppState, AuthState, BusAdapter, ServerConfig, ServerHandle, build_state, is_lan_bind,
        serve_on, start_server, stopped_server, validate_lan_bind,
    };
    use crate::ServerError;
    use crate::delivery::bus_adapter::{ClientFilterSet, ClientId, EventFilter, WsFrame};
    use crate::delivery::ws_client::WsClient;
    use crate::files::audio_clips::{ClipMediaType, ClipOffer, ClipOutcome};
    use crate::test_support::fixtures::{
        MemoryCredentials, app_state, bearer_creds, log_capture, mem_settings, server_config,
        test_dp,
    };
    use forge_overlay_delivery::OverlayFrameSink;
    use forge_storage::test_support::MemorySettings;

    async fn make_server(
        auth_required_for_reads: bool,
        creds: Arc<MemoryCredentials>,
    ) -> (ServerHandle, std::net::SocketAddr) {
        let auth = AuthState::load(auth_required_for_reads, &*creds)
            .await
            .expect("auth load");
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        let state = app_state(auth, creds_dyn);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let handle = serve_on(listener, state);
        (handle, addr)
    }

    async fn make_server_with_shared_auth(
        auth_required_for_reads: bool,
        creds: Arc<MemoryCredentials>,
    ) -> (ServerHandle, std::net::SocketAddr, Arc<AuthState>) {
        let auth = AuthState::load(auth_required_for_reads, &*creds)
            .await
            .expect("auth load");
        let auth_ref = Arc::clone(&auth);
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        let state = app_state(auth, creds_dyn);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let handle = serve_on(listener, state);
        (handle, addr, auth_ref)
    }

    async fn make_server_exposing_state() -> (ServerHandle, AppState) {
        let creds = Arc::new(MemoryCredentials::default());
        let auth = AuthState::load(false, &*creds).await.expect("auth load");
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        let state = app_state(auth, creds_dyn);
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let observed = state.clone();
        (serve_on(listener, state), observed)
    }

    async fn attach_client(
        state: &AppState,
        identification: &str,
    ) -> (ClientId, tokio::sync::broadcast::Receiver<WsFrame>) {
        let filters = ClientFilterSet::new(std::collections::HashSet::from([EventFilter::new(
            None, None,
        )]));
        let (client_handle, rx) = state.bus_adapter.register_client(filters).await;
        let client = Arc::new(WsClient::new(
            client_handle.id,
            "203.0.113.10:5555".parse().expect("addr"),
            Arc::clone(&client_handle.drop_counter),
        ));
        client
            .identification
            .store(Arc::new(identification.to_owned()));
        state
            .bus_adapter
            .attach_session(client_handle.id, client)
            .await;
        (client_handle.id, rx)
    }

    async fn make_server_targeting_a_free_port() -> (ServerHandle, u16) {
        let settings = mem_settings();
        let creds = bearer_creds("my-token");
        let auth = AuthState::load(false, &*creds).await.expect("auth load");
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        let state = AppState {
            settings: Arc::clone(&settings) as Arc<dyn SettingsRepo>,
            ..app_state(auth, creds_dyn)
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let boot_addr = listener.local_addr().expect("local addr");
        let handle = serve_on(listener, state);

        let new_port = reserve_a_free_port().await;
        assert_ne!(
            boot_addr.port(),
            new_port,
            "target port must differ from boot"
        );

        crate::config::ServerSettings::save_bind_address(&*settings, "127.0.0.1")
            .await
            .expect("save addr");
        crate::config::ServerSettings::save_port(&*settings, new_port)
            .await
            .expect("save port");

        (handle, new_port)
    }

    const RESERVED_PORT_FLOOR: u16 = 20_000;
    const RESERVED_PORT_SPAN: u16 = 10_000;
    const PROCESS_PORT_STRIDE: u64 = 1_009;

    async fn reserve_a_free_port() -> u16 {
        static NEXT_OFFSET: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
        loop {
            let next = NEXT_OFFSET.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let process_start = u64::from(std::process::id()) * PROCESS_PORT_STRIDE;
            let offset = (u64::from(next) + process_start) % u64::from(RESERVED_PORT_SPAN);
            let port = RESERVED_PORT_FLOOR + u16::try_from(offset).unwrap();
            if TcpListener::bind(format!("{LOOPBACK}:{port}"))
                .await
                .is_ok()
            {
                return port;
            }
        }
    }

    fn loopback_config(
        settings: Arc<MemorySettings>,
        port: u16,
        additional_origins: Vec<String>,
    ) -> ServerConfig {
        let mut config = server_config(
            settings as Arc<dyn SettingsRepo>,
            Arc::new(MemoryCredentials::default()),
            test_dp(),
        );
        config.bind_addr = format!("127.0.0.1:{port}").parse().expect("addr");
        config.overlay_root = std::path::PathBuf::new();
        config.additional_origins = additional_origins;
        config
    }

    async fn start_on_an_ephemeral_port(
        settings: Arc<MemorySettings>,
        additional_origins: Vec<String>,
    ) -> (ServerHandle, std::net::SocketAddr) {
        start_with_timing(settings, additional_origins, crate::ServerTiming::default()).await
    }

    async fn start_with_timing(
        settings: Arc<MemorySettings>,
        additional_origins: Vec<String>,
        timing: crate::ServerTiming,
    ) -> (ServerHandle, std::net::SocketAddr) {
        let mut config = loopback_config(settings, EPHEMERAL_PORT, additional_origins);
        config.timing = timing;
        let handle = start_server(config).await.expect("start");
        let addr = handle.bind_addr().await;
        (handle, addr)
    }

    async fn handle_awaiting_a_port(
        settings: Arc<MemorySettings>,
        listening: bool,
    ) -> (ServerHandle, u16) {
        let port = reserve_a_free_port().await;
        crate::config::ServerSettings::save_bind_address(&*settings, LOOPBACK)
            .await
            .expect("save addr");
        crate::config::ServerSettings::save_port(&*settings, port)
            .await
            .expect("save port");
        let config = loopback_config(settings, port, Vec::new());
        let handle = if listening {
            start_server(config).await.expect("listening handle")
        } else {
            stopped_server(config).await.expect("stopped handle")
        };
        (handle, port)
    }

    async fn stopped_awaiting_a_port(settings: Arc<MemorySettings>) -> (ServerHandle, u16) {
        handle_awaiting_a_port(settings, false).await
    }

    async fn accepts_on(port: u16) -> bool {
        tokio::net::TcpStream::connect(format!("{LOOPBACK}:{port}"))
            .await
            .is_ok()
    }

    async fn info_status(port: u16) -> reqwest::StatusCode {
        reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/api/v1/info"))
            .send()
            .await
            .expect("HTTP request")
            .status()
    }

    async fn authorized_info_status(handle: &ServerHandle, port: u16) -> reqwest::StatusCode {
        reqwest::Client::new()
            .get(format!("http://127.0.0.1:{port}/api/v1/info"))
            .bearer_auth(handle.bearer_token().await.expose())
            .send()
            .await
            .expect("HTTP request")
            .status()
    }

    async fn store_reads_open(settings: &MemorySettings) {
        crate::config::ServerSettings::save_auth_required_for_reads(settings, false)
            .await
            .expect("save reads open");
    }

    async fn ws_handshake(
        addr: std::net::SocketAddr,
        origin: Option<&str>,
    ) -> Result<(), tokio_tungstenite::tungstenite::Error> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        let mut request = format!("ws://{addr}/ws/v1/")
            .into_client_request()
            .expect("client request");
        if let Some(origin) = origin {
            request.headers_mut().insert(
                axum::http::header::ORIGIN,
                origin.parse().expect("origin header value"),
            );
        }
        tokio_tungstenite::connect_async(request).await.map(|_| ())
    }

    async fn ws_handshake_presenting_host(
        addr: std::net::SocketAddr,
        origin: &str,
        host: &str,
    ) -> Result<(), tokio_tungstenite::tungstenite::Error> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;

        let mut request = format!("ws://{addr}/ws/v1/")
            .into_client_request()
            .expect("client request");
        let headers = request.headers_mut();
        headers.insert(
            axum::http::header::HOST,
            host.parse().expect("host header value"),
        );
        headers.insert(
            axum::http::header::ORIGIN,
            origin.parse().expect("origin header value"),
        );
        tokio_tungstenite::connect_async(request).await.map(|_| ())
    }

    fn as_http_refusal(
        error: tokio_tungstenite::tungstenite::Error,
    ) -> tokio_tungstenite::tungstenite::http::Response<Option<Vec<u8>>> {
        match error {
            tokio_tungstenite::tungstenite::Error::Http(response) => Some(*response),
            _ => None,
        }
        .expect("refusal must arrive as an HTTP response, not a transport error")
    }

    async fn refused_ws_handshake(
        addr: std::net::SocketAddr,
        origin: &str,
    ) -> tokio_tungstenite::tungstenite::http::Response<Option<Vec<u8>>> {
        as_http_refusal(
            ws_handshake(addr, Some(origin))
                .await
                .expect_err("handshake must be refused"),
        )
    }

    fn origin_rejection_code(
        response: &tokio_tungstenite::tungstenite::http::Response<Option<Vec<u8>>>,
    ) -> String {
        let body = response.body().as_deref().expect("rejection body");
        let json: serde_json::Value = serde_json::from_slice(body).expect("json body");
        json["error"]["code"]
            .as_str()
            .expect("error code")
            .to_owned()
    }

    const LAN_AUTHORITY: &str = "192.168.1.4:8081";
    const REBINDING_AUTHORITY: &str = "evil.example:8081";
    const ORIGIN_NOT_ALLOWED: &str = "ORIGIN_NOT_ALLOWED";
    const LOOPBACK: &str = "127.0.0.1";
    const EPHEMERAL_PORT: u16 = 0;
    const SHORT_DRAIN_BUDGET: std::time::Duration = std::time::Duration::from_millis(100);
    const PROMISED_BODY_BYTES: usize = 64;
    const INTERIM_RESPONSE_CAPACITY: usize = 256;
    const CONTINUE_STATUS_LINE: &str = "100 Continue";

    struct RecordingListener(Mutex<Vec<forge_storage::OverlayId>>);

    #[async_trait]
    impl forge_overlay_delivery::OverlayConnectListener for RecordingListener {
        async fn overlay_connected(
            &self,
            identity: &forge_storage::OverlayId,
            _: forge_overlay_delivery::OverlayPage,
        ) {
            self.0.lock().expect("mutex").push(identity.clone());
        }
    }

    async fn hub_backed_server_on_a_persisted_port(
        hub: &crate::DeliveryHub,
    ) -> (ServerHandle, u16) {
        let settings = mem_settings();
        let port = reserve_a_free_port().await;
        crate::config::ServerSettings::save_bind_address(&*settings, LOOPBACK)
            .await
            .expect("save addr");
        crate::config::ServerSettings::save_port(&*settings, port)
            .await
            .expect("save port");
        let mut config = loopback_config(settings, port, Vec::new());
        let mut overlays = forge_storage::MockOverlayRepo::new();
        overlays.expect_get_by_credential().returning(|credential| {
            Ok((credential.expose() == OVERLAY_PAGE_CREDENTIAL).then(served_overlay))
        });
        config.overlays = Arc::new(overlays);
        config.delivery_hub = Some(hub.clone());
        (start_server(config).await.expect("start"), port)
    }

    const OVERLAY_IDENTITY: &str = "goal-box";
    const OVERLAY_PAGE_CREDENTIAL: &str = "2f8b1d0c9a7e6f5b4c3d2e1f0a9b8c7d";
    const HANG_GUARD: std::time::Duration = std::time::Duration::from_secs(30);

    fn served_overlay() -> forge_storage::OverlayDefinition {
        forge_storage::OverlayDefinition {
            id: forge_storage::OverlayId::new(OVERLAY_IDENTITY),
            display_name: "Sub goal".to_owned(),
            kind_id: "overlay.goal".to_owned(),
            enabled: true,
            position: 0,
            config: forge_storage::OverlayConfig::new(),
            config_schema_version: 1,
            generator_version: 0,
            source_overrides: Vec::new(),
            credential: forge_types::OverlayCredential::new(OVERLAY_PAGE_CREDENTIAL),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    async fn make_server_serving_one_overlay()
    -> (ServerHandle, std::net::SocketAddr, Arc<BusAdapter>) {
        let state = state_serving_one_overlay().await;
        let adapter = Arc::clone(&state.bus_adapter);

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        (serve_on(listener, state), addr, adapter)
    }

    async fn state_serving_one_overlay() -> AppState {
        let creds = bearer_creds(BEARER_TOKEN);
        let auth = AuthState::load(false, &*creds).await.expect("auth load");
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        let mut state = app_state(auth, creds_dyn);

        let mut overlays = forge_storage::MockOverlayRepo::new();
        overlays.expect_get_by_credential().returning(|credential| {
            Ok((credential.expose() == OVERLAY_PAGE_CREDENTIAL).then(served_overlay))
        });
        state.overlays = Arc::new(overlays);
        state
    }

    async fn next_text_frame<S: ClientIo>(
        socket: &mut tokio_tungstenite::WebSocketStream<S>,
    ) -> String {
        let message = tokio::time::timeout(HANG_GUARD, futures_util::StreamExt::next(socket))
            .await
            .expect("timeout waiting for a frame")
            .expect("the socket closed before a frame arrived")
            .expect("ws error");
        match message {
            tokio_tungstenite::tungstenite::Message::Text(text) => Some(text.to_string()),
            _ => None,
        }
        .expect("the page received a frame that is not text")
    }

    const WILDCARD_EPHEMERAL_BIND: &str = "0.0.0.0:0";
    const OVERLAY_PAGE_BODY: &str = "<p>goal box</p>";
    const OVERLAY_RUNTIME_BODY: &str = "export const runtime = 1;";

    struct LanOverlayServer {
        handle: ServerHandle,
        port: u16,
        hub: crate::DeliveryHub,
        overlay_token: String,
        _overlay_root: tempfile::TempDir,
    }

    impl LanOverlayServer {
        async fn start() -> Self {
            let overlay_root = tempfile::tempdir().expect("tempdir");
            let page = overlay_root.path().join(OVERLAY_IDENTITY);
            let shared = overlay_root.path().join("forge-shared");
            std::fs::create_dir_all(&page).expect("page dir");
            std::fs::create_dir_all(&shared).expect("shared dir");
            std::fs::write(page.join("index.html"), OVERLAY_PAGE_BODY).expect("page");
            std::fs::write(
                page.join("config.json"),
                serde_json::json!({ "credential": OVERLAY_PAGE_CREDENTIAL }).to_string(),
            )
            .expect("config");
            std::fs::write(shared.join("runtime-v1.js"), OVERLAY_RUNTIME_BODY).expect("runtime");

            let mut overlays = forge_storage::MockOverlayRepo::new();
            overlays
                .expect_get()
                .returning(|id| Ok((id.as_str() == OVERLAY_IDENTITY).then(served_overlay)));
            overlays.expect_get_by_credential().returning(|credential| {
                Ok((credential.expose() == OVERLAY_PAGE_CREDENTIAL).then(served_overlay))
            });
            let hub = crate::DeliveryHub::new(EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ));

            let mut config = loopback_config(mem_settings(), EPHEMERAL_PORT, Vec::new());
            config.bind_addr = WILDCARD_EPHEMERAL_BIND.parse().expect("addr");
            config.lan_bind_enabled = true;
            config.overlay_root = overlay_root.path().to_path_buf();
            config.overlays = Arc::new(overlays);
            config.delivery_hub = Some(hub.clone());

            let handle = start_server(config).await.expect("start on all interfaces");
            let port = handle.bind_addr().await.port();
            let overlay_token = handle.overlay_token().expose().to_owned();
            Self {
                handle,
                port,
                hub,
                overlay_token,
                _overlay_root: overlay_root,
            }
        }

        fn link(&self, file: &str) -> String {
            format!(
                "http://127.0.0.1:{}/overlays/{}/{file}",
                self.port, self.overlay_token
            )
        }

        async fn lan_get(&self, url: String) -> (reqwest::StatusCode, String) {
            let response = reqwest::Client::new()
                .get(url)
                .header(reqwest::header::HOST, LAN_AUTHORITY)
                .send()
                .await
                .expect("HTTP request");
            let status = response.status();
            (status, response.text().await.expect("body"))
        }

        async fn lan_socket(
            &self,
        ) -> tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        > {
            use tokio_tungstenite::tungstenite::client::IntoClientRequest;

            let mut request = format!("ws://127.0.0.1:{}/ws/v1/", self.port)
                .into_client_request()
                .expect("client request");
            let headers = request.headers_mut();
            headers.insert(
                axum::http::header::HOST,
                LAN_AUTHORITY.parse().expect("host header value"),
            );
            headers.insert(
                axum::http::header::ORIGIN,
                format!("http://{LAN_AUTHORITY}")
                    .parse()
                    .expect("origin header value"),
            );
            tokio_tungstenite::connect_async(request)
                .await
                .expect("the page's websocket must upgrade")
                .0
        }
    }

    async fn request_frame(
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        frame: serde_json::Value,
    ) -> serde_json::Value {
        futures_util::SinkExt::send(
            socket,
            tokio_tungstenite::tungstenite::Message::Text(frame.to_string().into()),
        )
        .await
        .expect("send frame");
        serde_json::from_str(&next_text_frame(socket).await).expect("json response")
    }

    type ClientSocket<S = tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> =
        tokio_tungstenite::WebSocketStream<S>;

    trait ClientIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin {}

    impl<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin> ClientIo for S {}

    type DuplexSocket = ClientSocket<tokio::io::DuplexStream>;
    use axum::extract::ws::close_code;
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    const BEARER_TOKEN: &str = "fg_bearer-under-test";
    const FOREIGN_HOST: &str = "evil.example";
    const LAN_ADDRESS: &str = "192.168.1.50";
    const SHARED_IDENTIFICATION: &str = "obs-browser";
    const AUDIO_OWNER: &str = "alerts";
    const AUDIO_CLIP_BYTES: &[u8] = b"RIFF\0\0\0\0WAVEfmt ";
    const AUDIO_CLIP_DURATION_MS: u64 = 1_200;
    const ADDED_ORIGIN_HOST: &str = "dash.test";
    const PRE_AUTH_LIMIT: usize = crate::routes::ws::PRE_AUTH_MAX_MESSAGE_BYTES;
    const PROTOCOL_LIMIT: usize = crate::routes::ws::MAX_MESSAGE_BYTES;
    const PAST_PRE_AUTH_PAYLOAD: usize = 100 * 1024;
    const ROUND_TRIPS: usize = 8;
    const PRE_AUTH_WINDOW: std::time::Duration = std::time::Duration::from_secs(4);
    const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(9);
    const PRE_AUTH_MARGIN: std::time::Duration = std::time::Duration::from_secs(1);
    const SHORT_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(50);
    const SHORT_PRE_AUTH_WINDOW: std::time::Duration = std::time::Duration::from_millis(50);
    const DUPLEX_WS_URL: &str = "ws://127.0.0.1:9515/ws/v1/";

    fn duplex_timing() -> crate::ServerTiming {
        crate::ServerTiming {
            request_read_timeout: READ_TIMEOUT,
            pre_auth_window: PRE_AUTH_WINDOW,
            ..crate::ServerTiming::default()
        }
    }

    async fn serve_over_duplex(
        mut state: AppState,
    ) -> crate::lifecycle::listener::tests::DuplexDialer {
        state.timing = duplex_timing();
        let (listener, dialer) = crate::lifecycle::listener::tests::duplex_listener(READ_TIMEOUT);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let app = super::build_router(state, shutdown_rx)
            .into_make_service_with_connect_info::<crate::lifecycle::listener::PeerInfo>();
        tokio::spawn(async move {
            let _shutdown_tx = shutdown_tx;
            axum::serve(listener, app).await
        });
        dialer
    }

    async fn duplex_server(
        auth_required_for_reads: bool,
        creds: Arc<MemoryCredentials>,
    ) -> crate::lifecycle::listener::tests::DuplexDialer {
        let auth = AuthState::load(auth_required_for_reads, &*creds)
            .await
            .expect("auth load");
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        serve_over_duplex(app_state(auth, creds_dyn)).await
    }

    async fn open_duplex_ws(
        dialer: &crate::lifecycle::listener::tests::DuplexDialer,
    ) -> DuplexSocket {
        tokio_tungstenite::client_async(DUPLEX_WS_URL, dialer.dial())
            .await
            .expect("ws handshake")
            .0
    }

    async fn make_server_with_timing(
        timing: crate::ServerTiming,
    ) -> (ServerHandle, std::net::SocketAddr) {
        let (handle, addr) = start_with_timing(mem_settings(), Vec::new(), timing).await;
        (handle, addr)
    }

    async fn open_ws(addr: std::net::SocketAddr) -> ClientSocket {
        tokio_tungstenite::connect_async(format!("ws://{addr}/ws/v1/"))
            .await
            .expect("ws connect")
            .0
    }

    async fn send_text<S: ClientIo>(socket: &mut ClientSocket<S>, text: String) {
        futures_util::SinkExt::send(socket, ClientMessage::Text(text.into()))
            .await
            .expect("send frame");
    }

    async fn next_message<S: ClientIo>(socket: &mut ClientSocket<S>) -> Option<ClientMessage> {
        tokio::time::timeout(HANG_GUARD, futures_util::StreamExt::next(socket))
            .await
            .expect("timeout waiting for the server")
            .and_then(Result::ok)
    }

    async fn ask<S: ClientIo>(
        socket: &mut ClientSocket<S>,
        request: serde_json::Value,
    ) -> serde_json::Value {
        send_text(socket, request.to_string()).await;
        serde_json::from_str(&next_text_frame(socket).await).expect("json response")
    }

    fn close_code_of(message: Option<ClientMessage>) -> Option<u16> {
        match message {
            Some(ClientMessage::Close(Some(frame))) => Some(u16::from(frame.code)),
            _ => None,
        }
    }

    fn get_info_request() -> serde_json::Value {
        serde_json::json!({ "id": "info", "request": "getInfo" })
    }

    fn bearer_auth_request(token: &str) -> serde_json::Value {
        serde_json::json!({ "id": "auth", "request": "auth", "token": token })
    }

    fn code_event_request() -> serde_json::Value {
        serde_json::json!({
            "id": "evt",
            "request": "triggerCodeEvent",
            "name": "qa_probe",
            "args": {},
        })
    }

    async fn authenticated_duplex_ws(
        dialer: &crate::lifecycle::listener::tests::DuplexDialer,
        token: &str,
    ) -> DuplexSocket {
        let mut socket = open_duplex_ws(dialer).await;
        let ack = ask(&mut socket, bearer_auth_request(token)).await;
        assert_eq!(ack["status"], "ok", "the bearer was refused: {ack}");
        socket
    }

    async fn authenticated_ws(addr: std::net::SocketAddr, token: &str) -> ClientSocket {
        let mut socket = open_ws(addr).await;
        let ack = ask(&mut socket, bearer_auth_request(token)).await;
        assert_eq!(ack["status"], "ok", "the bearer was refused: {ack}");
        socket
    }

    async fn assert_still_serving<S: ClientIo>(socket: &mut ClientSocket<S>, who: &str) {
        for _ in 0..ROUND_TRIPS {
            send_text(socket, get_info_request().to_string()).await;
            assert!(
                matches!(next_message(socket).await, Some(ClientMessage::Text(_))),
                "{who} was closed"
            );
        }
    }

    async fn raw_exchange(
        addr: std::net::SocketAddr,
        head: String,
    ) -> (reqwest::StatusCode, String) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
        stream.write_all(head.as_bytes()).await.expect("write");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.expect("read");
        let text = String::from_utf8_lossy(&raw).into_owned();
        let status = text
            .split_whitespace()
            .nth(1)
            .and_then(|code| reqwest::StatusCode::from_bytes(code.as_bytes()).ok())
            .expect("status line");
        let body = text
            .split_once("\r\n\r\n")
            .map(|(_, body)| body.to_owned())
            .unwrap_or_default();
        (status, body)
    }

    async fn raw_request_naming(
        addr: std::net::SocketAddr,
        target: &str,
        host: Option<&str>,
    ) -> (reqwest::StatusCode, String) {
        let head = match host {
            Some(host) => {
                format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
            }
            None => format!("GET {target} HTTP/1.0\r\n\r\n"),
        };
        raw_exchange(addr, head).await
    }

    async fn raw_report_naming(
        addr: std::net::SocketAddr,
        target: &str,
        host: &str,
    ) -> reqwest::StatusCode {
        let body = serde_json::json!({ "verdict": "played" }).to_string();
        let head = format!(
            "POST {target} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        raw_exchange(addr, head).await.0
    }

    fn audio_clip_offer() -> ClipOffer {
        ClipOffer {
            bytes: AUDIO_CLIP_BYTES.to_vec(),
            media_type: ClipMediaType::Wave,
            duration_ms: AUDIO_CLIP_DURATION_MS,
        }
    }

    async fn start_on_all_interfaces() -> (ServerHandle, std::net::SocketAddr) {
        let mut config = loopback_config(mem_settings(), EPHEMERAL_PORT, Vec::new());
        config.bind_addr = std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED),
            EPHEMERAL_PORT,
        );
        config.lan_bind_enabled = true;
        let handle = start_server(config).await.expect("start");
        let addr = handle.bind_addr().await;
        assert!(addr.ip().is_unspecified(), "the bind must stay a wildcard");
        (handle, addr)
    }

    #[derive(Clone, Copy)]
    enum NamedHost {
        Ipv4,
        Ipv6,
        Localhost,
        AddedOrigin,
        Absent,
    }

    mod build {
        use super::*;

        #[rstest]
        #[case::started(true)]
        #[case::stopped(false)]
        #[tokio::test]
        async fn refuses_on_unreadable_overlay_token_switch(#[case] listening: bool) {
            let settings = mem_settings();
            settings.fail_reads_for(crate::settings::HTTP_OVERLAY_REQUIRE_TOKEN.name());
            let config = loopback_config(settings, EPHEMERAL_PORT, Vec::new());

            let built = if listening {
                start_server(config).await.map(drop)
            } else {
                stopped_server(config).await.map(drop)
            };

            assert!(matches!(built, Err(ServerError::Storage(_))));
        }

        #[rstest]
        #[case::unset_gated(None, reqwest::StatusCode::NOT_FOUND)]
        #[case::on_gated(Some(true), reqwest::StatusCode::NOT_FOUND)]
        #[case::off_open(Some(false), reqwest::StatusCode::OK)]
        #[tokio::test]
        async fn gates_tokenless_overlay_files_by_stored_setting(
            #[case] stored: Option<bool>,
            #[case] tokenless_status: reqwest::StatusCode,
        ) {
            let root = tempfile::tempdir().expect("tempdir");
            tokio::fs::write(root.path().join("page.html"), b"<p>page</p>")
                .await
                .expect("write page");
            let settings = mem_settings();
            if let Some(required) = stored {
                crate::config::ServerSettings::save_http_overlay_require_token(
                    &*settings, required,
                )
                .await
                .expect("save setting");
            }
            let mut config = loopback_config(settings, EPHEMERAL_PORT, Vec::new());
            config.overlay_root = root.path().to_path_buf();
            let handle = start_server(config).await.expect("start");
            let addr = handle.bind_addr().await;

            let status = reqwest::get(format!("http://{addr}/overlays/page.html"))
                .await
                .expect("request")
                .status();

            assert_eq!(status, tokenless_status);
            handle.stop().await.expect("stop");
        }
    }

    mod ws_origin {
        use super::*;

        #[tokio::test]
        async fn accepts_missing_origin() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            assert!(
                ws_handshake(addr, None).await.is_ok(),
                "a non-browser client sends no Origin and must still connect"
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn accepts_configured_origin() {
            let (handle, addr) = start_on_an_ephemeral_port(
                mem_settings(),
                vec!["https://overlay.example.com".to_owned()],
            )
            .await;

            assert!(
                ws_handshake(addr, Some("https://overlay.example.com"))
                    .await
                    .is_ok()
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_foreign_origin_with_code() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            let response = refused_ws_handshake(addr, "https://evil.example.com").await;

            assert_eq!(response.status(), axum::http::StatusCode::FORBIDDEN);
            assert_eq!(origin_rejection_code(&response), ORIGIN_NOT_ALLOWED);

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn accepts_page_served_at_requested_lan_address() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            assert!(
                ws_handshake_presenting_host(
                    addr,
                    &format!("http://{LAN_AUTHORITY}"),
                    LAN_AUTHORITY
                )
                .await
                .is_ok(),
                "a browser source dialling the machine's LAN address must upgrade without configuration"
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_self_consistent_name_authority() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            let response = as_http_refusal(
                ws_handshake_presenting_host(
                    addr,
                    &format!("http://{REBINDING_AUTHORITY}"),
                    REBINDING_AUTHORITY,
                )
                .await
                .expect_err("a rebound name must not complete the handshake"),
            );

            assert_eq!(response.status(), axum::http::StatusCode::FORBIDDEN);
            assert_eq!(origin_rejection_code(&response), ORIGIN_NOT_ALLOWED);

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refusal_never_echoes_origin() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;
            let foreign = "https://evil.example.com";

            let response = refused_ws_handshake(addr, foreign).await;

            for (name, value) in response.headers() {
                let rendered = String::from_utf8_lossy(value.as_bytes());
                assert!(
                    !rendered.contains("evil.example.com"),
                    "header {name} echoed the rejected origin: {rendered}"
                );
            }
            let body = String::from_utf8_lossy(response.body().as_deref().unwrap_or_default());
            assert!(
                !body.contains("evil.example.com"),
                "rejection body echoed the origin: {body}"
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refusal_registers_no_client() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            refused_ws_handshake(addr, "https://evil.example.com").await;

            assert!(
                handle.snapshot().await.connected_clients.is_empty(),
                "a refused handshake must not reach the socket loop"
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn accepts_origin_on_live_port() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            assert!(
                ws_handshake(addr, Some(&format!("http://127.0.0.1:{}", addr.port())))
                    .await
                    .is_ok()
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_origin_on_requested_zero_port() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;

            let response = refused_ws_handshake(addr, "http://127.0.0.1:0").await;

            assert_eq!(response.status(), reqwest::StatusCode::FORBIDDEN);
            handle.stop().await.expect("stop");
        }

        fn warnings_for_refused(origin: &'static str) -> (u16, Vec<log_capture::CapturedLine>) {
            log_capture::capture_blocking(Level::WARN, async move {
                let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;
                refused_ws_handshake(addr, origin).await;
                handle.stop().await.expect("stop");
                addr.port()
            })
        }

        #[rstest]
        #[case::well_formed("https://evil.example.com")]
        #[case::userinfo("http://user:pass@evil.example")]
        #[case::path("http://evil.example/overlays/a")]
        #[case::ws_scheme("ws://evil.example")]
        fn refusal_logs_one_warning_naming_dialled_host(#[case] origin: &'static str) {
            let (port, lines) = warnings_for_refused(origin);

            let warnings = log_capture::forge_warnings(&lines);

            assert_eq!(
                warnings
                    .iter()
                    .map(|warning| warning.field("host"))
                    .collect::<Vec<_>>(),
                [Some(format!("127.0.0.1:{port}").as_str())]
            );
        }

        #[test]
        fn refusal_logs_well_formed_origin_verbatim() {
            let (_port, lines) = warnings_for_refused("https://evil.example.com");

            assert_eq!(
                log_capture::forge_warnings(&lines)[0].field("origin"),
                Some("https://evil.example.com")
            );
        }

        #[rstest]
        #[case::userinfo("http://user:pass@evil.example")]
        #[case::path("http://evil.example/overlays/a")]
        #[case::ws_scheme("ws://evil.example")]
        fn refusal_withholds_malformed_origin_from_log(#[case] origin: &'static str) {
            let (_port, lines) = warnings_for_refused(origin);

            assert!(!lines.iter().any(|line| line.mentions("evil.example")));
        }
    }

    mod restart {
        use super::*;

        #[tokio::test]
        async fn rebuilds_allowlist_for_new_bind() {
            let settings = mem_settings();
            let (handle, boot_addr) =
                start_on_an_ephemeral_port(Arc::clone(&settings), Vec::new()).await;
            let new_port = reserve_a_free_port().await;
            crate::config::ServerSettings::save_bind_address(&*settings, "127.0.0.1")
                .await
                .expect("save addr");
            crate::config::ServerSettings::save_port(&*settings, new_port)
                .await
                .expect("save port");

            handle.restart().await.expect("restart");

            let new_addr: std::net::SocketAddr =
                format!("127.0.0.1:{new_port}").parse().expect("addr");
            assert!(
                ws_handshake(new_addr, Some(&format!("http://127.0.0.1:{new_port}")))
                    .await
                    .is_ok(),
                "the rebound port must be on the rebuilt allowlist"
            );
            let stale =
                refused_ws_handshake(new_addr, &format!("http://127.0.0.1:{}", boot_addr.port()))
                    .await;
            assert_eq!(
                stale.status(),
                403,
                "the pre-restart port must not survive on the allowlist"
            );

            handle.stop().await.expect("stop after restart");
        }

        #[tokio::test]
        async fn reloads_additional_origins() {
            let settings = mem_settings();
            let (handle, _boot_addr) =
                start_on_an_ephemeral_port(Arc::clone(&settings), Vec::new()).await;
            let new_port = reserve_a_free_port().await;
            crate::config::ServerSettings::save_bind_address(&*settings, "127.0.0.1")
                .await
                .expect("save addr");
            crate::config::ServerSettings::save_port(&*settings, new_port)
                .await
                .expect("save port");
            crate::config::ServerSettings::save_additional_origins(
                &*settings,
                &["https://dash.test".to_owned()],
            )
            .await
            .expect("save origins");

            handle.restart().await.expect("restart");

            let new_addr: std::net::SocketAddr =
                format!("127.0.0.1:{new_port}").parse().expect("addr");
            assert!(
                ws_handshake(new_addr, Some("https://dash.test"))
                    .await
                    .is_ok(),
                "an origin saved since boot must be honoured after a restart"
            );

            handle.stop().await.expect("stop after restart");
        }

        #[tokio::test]
        async fn hub_page_keeps_receiving_content() {
            let hub = crate::DeliveryHub::new(EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ));
            let (handle, _port) = hub_backed_server_on_a_persisted_port(&hub).await;
            let identity = forge_storage::OverlayId::new(OVERLAY_IDENTITY);

            handle.restart().await.expect("restart");
            let (client, _initial) = hub
                .adapter()
                .register_client(ClientFilterSet::new(std::collections::HashSet::new()))
                .await;
            let mut page = hub
                .adapter()
                .promote_to_overlay(
                    client.id,
                    identity.clone(),
                    crate::delivery::bus_adapter::OverlayClientClass::BrowserSource,
                )
                .await
                .expect("a just-registered client is still on the registry");
            let reached = hub
                .deliver_content(&identity, serde_json::json!({ "value": 3 }), None)
                .await;

            assert_eq!(reached.sources, 1);
            assert!(matches!(page.try_recv(), Ok(WsFrame::Text(_))));
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn connect_listener_hears_page_after_restart() {
            let hub = crate::DeliveryHub::new(EventBus::new(
                Arc::new(NullEventLogRepo),
                forge_bus::EventBusConfig::default(),
            ));
            let listener = Arc::new(RecordingListener(Mutex::new(Vec::new())));
            hub.set_overlay_connect_listener(listener.clone());
            let (handle, port) = hub_backed_server_on_a_persisted_port(&hub).await;
            handle.restart().await.expect("restart");

            let (mut socket, _) =
                tokio_tungstenite::connect_async(format!("ws://{LOOPBACK}:{port}/ws/v1/"))
                    .await
                    .expect("ws connect");
            futures_util::SinkExt::send(
                &mut socket,
                tokio_tungstenite::tungstenite::Message::Text(
                    serde_json::json!({
                        "id": "1",
                        "request": "auth",
                        "overlayCredential": OVERLAY_PAGE_CREDENTIAL,
                    })
                    .to_string()
                    .into(),
                ),
            )
            .await
            .expect("the page sends its credential");
            let ack: serde_json::Value =
                serde_json::from_str(&next_text_frame(&mut socket).await).expect("json response");

            assert_eq!(ack["status"], "ok");
            assert_eq!(
                *listener.0.lock().expect("mutex"),
                vec![forge_storage::OverlayId::new(OVERLAY_IDENTITY)]
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn lingering_listener_cannot_report_stopped() {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

            let settings = mem_settings();
            let creds = bearer_creds(BEARER_TOKEN);
            let auth = AuthState::load(false, &*creds).await.expect("auth load");
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let boot_addr = listener.local_addr().expect("local addr");
            let state = AppState {
                settings: Arc::clone(&settings) as Arc<dyn SettingsRepo>,
                bind_addr: boot_addr,
                allowed_origins: Arc::new(crate::access::origin::build_allowed_origins(
                    boot_addr,
                    &[],
                )),
                timing: crate::ServerTiming {
                    connection_drain_budget: SHORT_DRAIN_BUDGET,
                    ..crate::ServerTiming::default()
                },
                ..app_state(auth, creds)
            };
            let (run_state_tx, _run_state_rx) = tokio::sync::watch::channel(true);
            let (reported_tx, reported_rx) = tokio::sync::watch::channel(true);
            let old_listener_reports = reported_tx.clone();
            let (join, shutdown_tx) =
                super::super::serve_on_with_shutdown(listener, state.clone(), reported_tx);
            let handle = ServerHandle::new(join, shutdown_tx, state, boot_addr, run_state_tx);
            handle.adopt_generation(reported_rx);
            let new_port = reserve_a_free_port().await;
            crate::config::ServerSettings::save_bind_address(&*settings, LOOPBACK)
                .await
                .expect("save addr");
            crate::config::ServerSettings::save_port(&*settings, new_port)
                .await
                .expect("save port");

            let mut lingering = tokio::net::TcpStream::connect(boot_addr)
                .await
                .expect("connect");
            let head = format!(
                "POST /api/v1/globals/score HTTP/1.1\r\nHost: {boot_addr}\r\n\
                 Authorization: Bearer {BEARER_TOKEN}\r\nContent-Type: application/json\r\n\
                 Content-Length: {PROMISED_BODY_BYTES}\r\nExpect: 100-continue\r\n\r\n"
            );
            lingering.write_all(head.as_bytes()).await.expect("write");
            let mut interim = [0_u8; INTERIM_RESPONSE_CAPACITY];
            let read = tokio::time::timeout(HANG_GUARD, lingering.read(&mut interim))
                .await
                .expect("the handler never asked for the body")
                .expect("read");
            assert!(
                String::from_utf8_lossy(&interim[..read]).contains(CONTINUE_STATUS_LINE),
                "the request never reached a handler waiting on its body"
            );

            tokio::time::timeout(HANG_GUARD, handle.restart())
                .await
                .expect("the restart never finished draining")
                .expect("restart");
            assert!(
                *old_listener_reports.borrow(),
                "the old listener must still be serving the unfinished request after the drain"
            );
            let mut run_state = handle.run_state();
            assert!(
                run_state.latest(),
                "the restarted listener is serving and must report running"
            );

            drop(lingering);
            tokio::time::timeout(HANG_GUARD, old_listener_reports.closed())
                .await
                .expect("the old listener never reported its end");

            assert!(
                run_state.latest(),
                "the previous listener finishing reported the live server stopped"
            );
            handle.stop().await.expect("stop after restart");
        }

        #[tokio::test]
        async fn stopped_handle_serves_nothing() {
            let (handle, port) = stopped_awaiting_a_port(mem_settings()).await;

            assert_eq!(
                (handle.run_state().latest(), accepts_on(port).await),
                (false, false)
            );
        }

        #[tokio::test]
        async fn brings_stopped_handle_up() {
            let (handle, port) = stopped_awaiting_a_port(mem_settings()).await;

            handle.restart().await.expect("restart");

            assert_eq!(
                authorized_info_status(&handle, port).await,
                reqwest::StatusCode::OK
            );
            handle.stop().await.expect("stop after restart");
        }

        #[tokio::test]
        async fn taken_port_reports_bind_error() {
            let settings = mem_settings();
            let (handle, port) = stopped_awaiting_a_port(Arc::clone(&settings)).await;
            let squatter = TcpListener::bind(format!("{LOOPBACK}:{port}"))
                .await
                .expect("squatter bind");

            let err = handle
                .restart()
                .await
                .expect_err("a port already held must refuse");

            assert!(matches!(err, ServerError::Bind { .. }));
            assert!(
                !handle.run_state().is_running(),
                "a refused bind must leave the handle stopped, not half started"
            );
            drop(squatter);
        }

        #[rstest]
        #[case::was_serving(true)]
        #[case::never_listened(false)]
        #[tokio::test]
        async fn disabled_switch_refuses_restart(#[case] listening: bool) {
            let settings = mem_settings();
            let (handle, port) = handle_awaiting_a_port(Arc::clone(&settings), listening).await;
            crate::config::ServerSettings::save_enabled(&*settings, false)
                .await
                .expect("save enabled");

            let err = handle
                .restart()
                .await
                .expect_err("a switched-off server must refuse to come up");

            assert!(matches!(err, ServerError::Disabled));
            assert_eq!(
                (handle.run_state().is_running(), accepts_on(port).await),
                (false, false)
            );
        }

        #[tokio::test]
        async fn reenabled_switch_binds_again() {
            let settings = mem_settings();
            let (handle, port) = handle_awaiting_a_port(Arc::clone(&settings), true).await;
            crate::config::ServerSettings::save_enabled(&*settings, false)
                .await
                .expect("save enabled");
            handle
                .restart()
                .await
                .expect_err("the switched-off restart must refuse");

            crate::config::ServerSettings::save_enabled(&*settings, true)
                .await
                .expect("save enabled");
            handle.restart().await.expect("restart once switched on");

            assert!(handle.run_state().is_running());
            assert_eq!(
                authorized_info_status(&handle, port).await,
                reqwest::StatusCode::OK
            );

            handle.stop().await.expect("stop after restart");
        }

        #[tokio::test]
        async fn applies_lan_read_gate_of_new_bind() {
            let settings = mem_settings();
            store_reads_open(&settings).await;
            let (handle, port) = handle_awaiting_a_port(Arc::clone(&settings), true).await;
            crate::config::ServerSettings::save_lan_bind_enabled(&*settings, true)
                .await
                .expect("save flag");
            crate::config::ServerSettings::save_bind_address(&*settings, "0.0.0.0")
                .await
                .expect("save addr");

            handle.restart().await.expect("restart onto the LAN");

            assert_eq!(info_status(port).await, reqwest::StatusCode::UNAUTHORIZED);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn lifts_lan_read_gate_back_on_loopback() {
            let settings = mem_settings();
            store_reads_open(&settings).await;
            let (handle, port) = handle_awaiting_a_port(Arc::clone(&settings), true).await;
            crate::config::ServerSettings::save_lan_bind_enabled(&*settings, true)
                .await
                .expect("save flag");
            crate::config::ServerSettings::save_bind_address(&*settings, "0.0.0.0")
                .await
                .expect("save addr");
            handle.restart().await.expect("restart onto the LAN");
            crate::config::ServerSettings::save_bind_address(&*settings, LOOPBACK)
                .await
                .expect("save addr");

            handle.restart().await.expect("restart back to loopback");

            assert_eq!(info_status(port).await, reqwest::StatusCode::OK);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn concurrent_restarts_leave_one_serve_task() {
            let (handle, new_port) = make_server_targeting_a_free_port().await;

            let (first, second) = tokio::join!(handle.restart(), handle.restart());

            first.expect("first restart");
            second.expect("second restart");
            assert!(
                accepts_on(new_port).await,
                "a restart must leave a listener"
            );
            handle.stop().await.expect("stop");
            assert!(
                !accepts_on(new_port).await,
                "a serve task survived the stop, so a restart orphaned it"
            );
        }

        #[rstest]
        #[case::open(false, reqwest::StatusCode::OK)]
        #[case::required(true, reqwest::StatusCode::UNAUTHORIZED)]
        #[tokio::test]
        async fn applies_saved_reads_choice(
            #[case] required: bool,
            #[case] anonymous_status: reqwest::StatusCode,
        ) {
            let settings = mem_settings();
            crate::config::ServerSettings::save_auth_required_for_reads(&*settings, !required)
                .await
                .expect("save reads choice");
            let (handle, port) = handle_awaiting_a_port(Arc::clone(&settings), true).await;
            crate::config::ServerSettings::save_auth_required_for_reads(&*settings, required)
                .await
                .expect("save reads choice");

            handle.restart().await.expect("restart");

            assert_eq!(info_status(port).await, anonymous_status);
            handle.stop().await.expect("stop after restart");
        }
    }

    mod http_auth {
        use super::*;

        #[tokio::test]
        async fn refuses_anonymous_mutation() {
            let creds = bearer_creds("fg_secret-token");
            let (handle, addr) = make_server(false, creds).await;
            let url = format!("http://{}/api/v1/actions/test-id:do", addr);
            let resp = reqwest::Client::new()
                .post(&url)
                .send()
                .await
                .expect("HTTP request");
            assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
            let body: serde_json::Value = resp.json().await.expect("JSON body");
            assert_eq!(body["error"]["code"], "UNAUTHENTICATED");
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_mutation_under_wrong_bearer() {
            let creds = bearer_creds("fg_secret-token");
            let (handle, addr) = make_server(false, creds).await;
            let url = format!("http://{}/api/v1/actions/test-id:do", addr);
            let resp = reqwest::Client::new()
                .post(&url)
                .header("Authorization", "Bearer wrong-token")
                .send()
                .await
                .expect("HTTP request");
            assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn admits_read_under_bearer_when_reads_required() {
            let creds = bearer_creds("fg_secret-token");
            let (handle, addr) = make_server(true, creds).await;
            let url = format!("http://{}/api/v1/info", addr);
            let resp = reqwest::Client::new()
                .get(&url)
                .header("Authorization", "Bearer fg_secret-token")
                .send()
                .await
                .expect("HTTP request");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn regenerate_closes_old_bearer_session() {
            let creds = bearer_creds(BEARER_TOKEN);
            let (handle, addr, auth) =
                make_server_with_shared_auth(false, Arc::clone(&creds)).await;
            let mut session = authenticated_ws(addr, BEARER_TOKEN).await;

            auth.regenerate(&*creds).await.expect("regenerate");

            assert_eq!(
                close_code_of(next_message(&mut session).await),
                Some(close_code::POLICY)
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn regenerated_bearer_session_may_mutate() {
            let creds = bearer_creds(BEARER_TOKEN);
            let (handle, addr, auth) =
                make_server_with_shared_auth(false, Arc::clone(&creds)).await;
            let fresh = auth.regenerate(&*creds).await.expect("regenerate");

            let mut session = authenticated_ws(addr, fresh.expose()).await;

            assert_eq!(
                ask(&mut session, code_event_request()).await["status"],
                "ok"
            );
            handle.stop().await.expect("stop");
        }
    }

    mod shutdown {
        use super::*;

        #[tokio::test]
        async fn repeated_stop_is_ok() {
            let (handle, _addr) = make_server(false, Arc::new(MemoryCredentials::default())).await;
            handle.stop().await.expect("first stop");
            handle.stop().await.expect("second stop must be a no-op Ok");
        }

        #[tokio::test]
        async fn stop_without_listener_is_ok() {
            let (handle, _port) = stopped_awaiting_a_port(mem_settings()).await;

            handle
                .stop()
                .await
                .expect("stop must not fail with no listener");

            assert!(!handle.run_state().is_running());
        }

        #[tokio::test]
        async fn late_socket_closed_immediately() {
            let creds = Arc::new(MemoryCredentials::default());
            let auth = AuthState::load(false, &*creds).await.expect("auth load");
            let state = app_state(auth, creds as Arc<dyn CredentialsRepo>);
            let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("local addr");
            let app = super::super::build_router(state, shutdown_rx)
                .into_make_service_with_connect_info::<crate::lifecycle::listener::PeerInfo>(
            );
            let serving = tokio::spawn(async move {
                axum::serve(
                    crate::lifecycle::listener::GuardedListener::new(listener),
                    app,
                )
                .await
            });
            let mut late = open_ws(addr).await;

            let first = next_message(&mut late).await;

            assert!(
                matches!(first, Some(ClientMessage::Close(_))),
                "a socket admitted after shutdown was left open: {first:?}"
            );
            serving.abort();
        }

        #[rstest]
        #[case::stop(false)]
        #[case::restart(true)]
        #[tokio::test]
        async fn closes_every_connected_socket(#[case] restart: bool) {
            let (handle, _new_port) = make_server_targeting_a_free_port().await;
            let boot_addr = handle.bind_addr().await;
            let mut first = open_ws(boot_addr).await;
            let mut second = open_ws(boot_addr).await;

            if restart {
                handle.restart().await.expect("restart");
            } else {
                handle.stop().await.expect("stop");
            }

            assert!(matches!(
                (
                    next_message(&mut first).await,
                    next_message(&mut second).await
                ),
                (Some(ClientMessage::Close(_)), Some(ClientMessage::Close(_)))
            ));
            handle.stop().await.expect("stop");
        }
    }

    mod kick {
        use super::*;

        #[tokio::test]
        async fn removes_only_named_client() {
            let (handle, state) = make_server_exposing_state().await;
            let (kicked, _kicked_rx) = attach_client(&state, "dashboard-a").await;
            let (_survivor, _survivor_rx) = attach_client(&state, "dashboard-b").await;

            assert!(handle.kick_client(kicked).await);

            let snapshot = handle.snapshot().await;
            let remaining: Vec<&str> = snapshot
                .connected_clients
                .iter()
                .map(|c| c.identification.as_str())
                .collect();
            assert_eq!(remaining, ["dashboard-b"]);

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn spares_namesake_client() {
            let (handle, state) = make_server_exposing_state().await;
            let (first, mut first_rx) = attach_client(&state, SHARED_IDENTIFICATION).await;
            let (second, mut second_rx) = attach_client(&state, SHARED_IDENTIFICATION).await;

            assert!(handle.kick_client(second).await);

            let snapshot = handle.snapshot().await;
            let remaining: Vec<ClientId> =
                snapshot.connected_clients.iter().map(|c| c.id).collect();
            assert_eq!(remaining, [first]);
            assert!(matches!(
                second_rx.try_recv().expect("close frame"),
                WsFrame::Close
            ));
            assert!(
                first_rx.try_recv().is_err(),
                "the namesake must keep its socket open"
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn second_kick_misses() {
            let (handle, state) = make_server_exposing_state().await;
            let (client, _rx) = attach_client(&state, "dashboard-a").await;

            assert!(handle.kick_client(client).await);
            assert!(!handle.kick_client(client).await);

            handle.stop().await.expect("stop");
        }
    }

    mod run_state {
        use super::*;

        #[tokio::test]
        async fn stop_flips_before_drain() {
            let (handle, _addr) = make_server(false, Arc::new(MemoryCredentials::default())).await;
            let mut run_state = handle.run_state();

            let stopper = {
                let handle = handle.clone();
                tokio::spawn(async move { handle.stop().await })
            };

            tokio::time::timeout(HANG_GUARD, run_state.changed())
                .await
                .expect("run state must flip without waiting for the drain")
                .expect("server handle alive");
            assert!(!run_state.is_running());

            stopper.await.expect("stop task").expect("stop");
        }

        #[tokio::test]
        async fn late_subscriber_reads_stopped() {
            let (handle, _addr) = make_server(false, Arc::new(MemoryCredentials::default())).await;
            handle.stop().await.expect("stop");
            assert!(
                !handle.run_state().is_running(),
                "a late subscriber must read the live state, not a fresh channel"
            );
        }

        #[tokio::test]
        async fn restart_reports_running() {
            let (handle, _new_port) = make_server_targeting_a_free_port().await;
            let mut run_state = handle.run_state();

            handle.restart().await.expect("restart");

            assert!(
                run_state.latest(),
                "a restarted server must report running again"
            );

            handle.stop().await.expect("stop after restart");
        }
    }

    mod lan_bind {
        use super::*;

        #[rstest]
        #[case::ipv4_wildcard_without_flag("0.0.0.0:9595", false, true)]
        #[case::ipv6_wildcard_without_flag("[::]:9595", false, true)]
        #[case::lan_without_flag("192.168.1.50:9595", false, true)]
        #[case::mapped_lan_without_flag("[::ffff:192.168.1.50]:9595", false, true)]
        #[case::wildcard_with_flag("0.0.0.0:9595", true, false)]
        #[case::lan_with_flag("192.168.1.50:9595", true, false)]
        #[case::loopback("127.0.0.1:9595", false, false)]
        #[case::ipv6_loopback("[::1]:9595", false, false)]
        #[case::mapped_loopback("[::ffff:127.0.0.1]:9595", false, false)]
        fn validate_refuses_off_loopback_without_flag(
            #[case] addr: &str,
            #[case] enabled: bool,
            #[case] refused: bool,
        ) {
            let parsed: std::net::SocketAddr = addr.parse().expect("addr");

            assert_eq!(
                matches!(
                    validate_lan_bind(&parsed, enabled),
                    Err(ServerError::LanBindNotEnabled { .. })
                ),
                refused
            );
        }

        #[rstest]
        #[case::lan("192.168.1.50", true)]
        #[case::mapped_lan("::ffff:192.168.1.50", true)]
        #[case::ipv4_wildcard("0.0.0.0", true)]
        #[case::ipv6_wildcard("::", true)]
        #[case::loopback("127.0.0.1", false)]
        #[case::ipv6_loopback("::1", false)]
        #[case::mapped_loopback("::ffff:127.0.0.1", false)]
        fn is_lan_off_loopback_only(#[case] address: &str, #[case] lan: bool) {
            assert_eq!(is_lan_bind(address.parse().expect("address")), lan);
        }

        #[tokio::test]
        async fn start_refuses_lan_address_without_flag() {
            let mut config = loopback_config(mem_settings(), EPHEMERAL_PORT, Vec::new());
            config.bind_addr =
                std::net::SocketAddr::new(LAN_ADDRESS.parse().expect("address"), EPHEMERAL_PORT);

            let result = start_server(config).await;

            assert!(matches!(result, Err(ServerError::LanBindNotEnabled { .. })));
        }

        #[rstest]
        #[case::page(format!("{OVERLAY_IDENTITY}/"), OVERLAY_PAGE_BODY.to_owned())]
        #[case::config(
            format!("{OVERLAY_IDENTITY}/config.json"),
            serde_json::json!({ "credential": OVERLAY_PAGE_CREDENTIAL }).to_string()
        )]
        #[case::runtime("forge-shared/runtime-v1.js".to_owned(), OVERLAY_RUNTIME_BODY.to_owned())]
        #[tokio::test]
        async fn overlay_file_loads_without_bearer(
            #[case] file: String,
            #[case] expected_body: String,
        ) {
            let server = LanOverlayServer::start().await;

            let served = server.lan_get(server.link(&file)).await;

            assert_eq!(served, (reqwest::StatusCode::OK, expected_body));
            server.handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn overlay_page_receives_content_without_bearer() {
            let server = LanOverlayServer::start().await;
            let mut socket = server.lan_socket().await;

            let ack = request_frame(
                &mut socket,
                serde_json::json!({
                    "id": "1",
                    "request": "auth",
                    "overlayCredential": OVERLAY_PAGE_CREDENTIAL,
                }),
            )
            .await;
            assert_eq!(ack["status"], "ok", "the page was refused: {ack}");

            let reached = server
                .hub
                .deliver_content(
                    &forge_storage::OverlayId::new(OVERLAY_IDENTITY),
                    serde_json::json!({ "value": 42 }),
                    None,
                )
                .await;
            assert_eq!(reached.sources, 1);
            let delivered: serde_json::Value =
                serde_json::from_str(&next_text_frame(&mut socket).await).expect("json frame");
            assert_eq!(
                delivered,
                serde_json::json!({ "frame": "content", "content": { "value": 42 } })
            );

            server.handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_anonymous_api_read_with_reads_switch_off() {
            let server = LanOverlayServer::start().await;

            let (anonymous, _) = server
                .lan_get(format!("http://127.0.0.1:{}/api/v1/info", server.port))
                .await;

            assert_eq!(anonymous, reqwest::StatusCode::UNAUTHORIZED);
            server.handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn serves_api_read_under_bearer() {
            let server = LanOverlayServer::start().await;
            let bearer = server.handle.bearer_token().await;

            let authorized = reqwest::Client::new()
                .get(format!("http://127.0.0.1:{}/api/v1/info", server.port))
                .bearer_auth(bearer.expose())
                .send()
                .await
                .expect("HTTP request")
                .status();

            assert_eq!(authorized, reqwest::StatusCode::OK);
            server.handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_anonymous_socket_reads_until_bearer() {
            let server = LanOverlayServer::start().await;
            let mut socket = server.lan_socket().await;
            let info = serde_json::json!({ "id": "1", "request": "getInfo" });

            let refused = request_frame(&mut socket, info.clone()).await;
            let auth = request_frame(
                &mut socket,
                serde_json::json!({
                    "id": "2",
                    "request": "auth",
                    "token": server.handle.bearer_token().await.expose(),
                }),
            )
            .await;
            let allowed = request_frame(&mut socket, info).await;

            assert_eq!(refused["error"]["code"], "UNAUTHENTICATED");
            assert_eq!(auth["status"], "ok");
            assert_eq!(allowed["status"], "ok");
            server.handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn remote_page_fetches_and_reports_clip() {
            let (handle, bound) = start_on_all_interfaces().await;
            let dial = std::net::SocketAddr::new(
                std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                bound.port(),
            );
            let page_host = format!("{LAN_ADDRESS}:{}", bound.port());
            let (ticket, outcome) = handle
                .offer_audio_clip(
                    &forge_storage::OverlayId::new(AUDIO_OWNER),
                    audio_clip_offer(),
                )
                .expect("offer");

            let (clip_status, clip_body) =
                raw_request_naming(dial, ticket.clip_path(), Some(&page_host)).await;
            let report_status = raw_report_naming(dial, ticket.report_path(), &page_host).await;

            assert_eq!(clip_status, reqwest::StatusCode::OK);
            assert_eq!(clip_body.as_bytes(), AUDIO_CLIP_BYTES);
            assert_eq!(report_status, reqwest::StatusCode::NO_CONTENT);
            assert_eq!(
                tokio::time::timeout(HANG_GUARD, outcome.recv())
                    .await
                    .expect("the clip outcome never settled"),
                ClipOutcome::Played
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn clip_route_skips_read_gate_on_all_interfaces() {
            let (handle, bound) = start_on_all_interfaces().await;
            let dial = std::net::SocketAddr::new(
                std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                bound.port(),
            );
            let page_host = format!("{LAN_ADDRESS}:{}", bound.port());
            let (ticket, _outcome) = handle
                .offer_audio_clip(
                    &forge_storage::OverlayId::new(AUDIO_OWNER),
                    audio_clip_offer(),
                )
                .expect("offer");
            let (api, _) = raw_request_naming(dial, "/api/v1/info", Some(&page_host)).await;
            assert_eq!(
                api,
                reqwest::StatusCode::UNAUTHORIZED,
                "the read gate never engaged, so nothing below is proven"
            );

            let (clip, _) = raw_request_naming(dial, ticket.clip_path(), Some(&page_host)).await;

            assert_eq!(clip, reqwest::StatusCode::OK);
            handle.stop().await.expect("stop");
        }
    }

    mod reads_gate {
        use super::*;

        #[rstest]
        #[case::lan(LAN_ADDRESS, true)]
        #[case::loopback("127.0.0.1", false)]
        #[case::mapped_loopback("::ffff:127.0.0.1", false)]
        #[tokio::test]
        async fn lan_forces_token_for_reads(#[case] address: &str, #[case] required: bool) {
            let mut config = loopback_config(mem_settings(), EPHEMERAL_PORT, Vec::new());
            config.auth_required_for_reads = false;
            let bind_addr =
                std::net::SocketAddr::new(address.parse().expect("address"), EPHEMERAL_PORT);

            let state = build_state(config, bind_addr).await.expect("state");

            assert_eq!(state.auth.reads_required(), required);
        }

        #[tokio::test]
        async fn loopback_default_requires_token() {
            let config = loopback_config(mem_settings(), EPHEMERAL_PORT, Vec::new());
            let bind_addr = std::net::SocketAddr::new(
                std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
                EPHEMERAL_PORT,
            );

            let state = build_state(config, bind_addr).await.expect("state");

            assert!(state.auth.reads_required());
        }

        #[tokio::test]
        async fn enabling_closes_anonymous_session() {
            let (handle, addr, auth) =
                make_server_with_shared_auth(false, bearer_creds(BEARER_TOKEN)).await;
            let mut anonymous = open_ws(addr).await;
            assert_eq!(
                ask(&mut anonymous, get_info_request()).await["status"],
                "ok"
            );

            auth.set_reads_required(true);

            assert_eq!(
                close_code_of(next_message(&mut anonymous).await),
                Some(close_code::POLICY)
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_new_anonymous_socket_reader() {
            let (handle, addr, auth) =
                make_server_with_shared_auth(false, bearer_creds(BEARER_TOKEN)).await;
            auth.set_reads_required(true);

            let mut late = open_ws(addr).await;

            assert_eq!(
                ask(&mut late, get_info_request()).await["error"]["code"],
                "UNAUTHENTICATED"
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_new_anonymous_http_reader() {
            let (handle, addr, auth) =
                make_server_with_shared_auth(false, bearer_creds(BEARER_TOKEN)).await;
            auth.set_reads_required(true);

            let http = reqwest::get(format!("http://{addr}/api/v1/globals"))
                .await
                .expect("HTTP request");

            assert_eq!(http.status(), reqwest::StatusCode::UNAUTHORIZED);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn enabling_keeps_bearer_and_overlay_sessions() {
            let (handle, addr, _) = make_server_serving_one_overlay().await;
            let mut bearer = authenticated_ws(addr, BEARER_TOKEN).await;
            let mut page = open_ws(addr).await;
            let ack = ask(
                &mut page,
                serde_json::json!({
                    "id": "1",
                    "request": "auth",
                    "overlayCredential": OVERLAY_PAGE_CREDENTIAL,
                }),
            )
            .await;
            assert_eq!(
                ack["status"], "ok",
                "the page never became an overlay session"
            );
            let mut sentinel = open_ws(addr).await;
            assert_eq!(ask(&mut sentinel, get_info_request()).await["status"], "ok");

            handle.auth.set_reads_required(true);
            assert_eq!(
                close_code_of(next_message(&mut sentinel).await),
                Some(close_code::POLICY),
                "the policy change never reached the sockets, so nothing below is proven"
            );

            assert_still_serving(&mut bearer, "a bearer session").await;
            assert_still_serving(&mut page, "an overlay page").await;
            handle.stop().await.expect("stop");
        }
    }

    mod host_guard {
        use super::*;

        #[tokio::test]
        async fn foreign_host_cannot_spend_clip() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;
            let foreign = format!("{FOREIGN_HOST}:{}", addr.port());
            let (ticket, _outcome) = handle
                .offer_audio_clip(
                    &forge_storage::OverlayId::new(AUDIO_OWNER),
                    audio_clip_offer(),
                )
                .expect("offer");

            let (refused, _) = raw_request_naming(addr, ticket.clip_path(), Some(&foreign)).await;
            let served =
                raw_request_naming(addr, ticket.clip_path(), Some(&addr.to_string())).await;

            assert_eq!(
                (refused, served.0, served.1.into_bytes()),
                (
                    reqwest::StatusCode::MISDIRECTED_REQUEST,
                    reqwest::StatusCode::OK,
                    AUDIO_CLIP_BYTES.to_vec()
                )
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn foreign_host_cannot_settle_report() {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;
            let foreign = format!("{FOREIGN_HOST}:{}", addr.port());
            let addressed = addr.to_string();
            let (ticket, outcome) = handle
                .offer_audio_clip(
                    &forge_storage::OverlayId::new(AUDIO_OWNER),
                    audio_clip_offer(),
                )
                .expect("offer");
            raw_request_naming(addr, ticket.clip_path(), Some(&addressed)).await;

            let refused = raw_report_naming(addr, ticket.report_path(), &foreign).await;
            let accepted = raw_report_naming(addr, ticket.report_path(), &addressed).await;

            assert_eq!(
                (refused, accepted),
                (
                    reqwest::StatusCode::MISDIRECTED_REQUEST,
                    reqwest::StatusCode::NO_CONTENT
                )
            );
            assert_eq!(
                tokio::time::timeout(HANG_GUARD, outcome.recv())
                    .await
                    .expect("the clip outcome never settled"),
                ClipOutcome::Played
            );
            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[case::api("/api/v1/info")]
        #[case::overlay_config("/overlays/alerts/config.json")]
        #[case::favicon(crate::routes::overlays::FAVICON_PATH)]
        #[tokio::test]
        async fn misdirects_foreign_host_on_guarded_route(#[case] target: &str) {
            let (handle, addr) = start_on_an_ephemeral_port(mem_settings(), Vec::new()).await;
            let foreign = format!("{FOREIGN_HOST}:{}", addr.port());

            let (status, body) = raw_request_naming(addr, target, Some(&foreign)).await;

            let json: serde_json::Value = serde_json::from_str(&body).expect("json body");
            assert_eq!(
                (status, json["error"]["code"].as_str()),
                (
                    reqwest::StatusCode::MISDIRECTED_REQUEST,
                    Some("HOST_NOT_ALLOWED")
                )
            );
            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[case::ipv4(NamedHost::Ipv4)]
        #[case::ipv6(NamedHost::Ipv6)]
        #[case::localhost(NamedHost::Localhost)]
        #[case::added_origin(NamedHost::AddedOrigin)]
        #[case::absent(NamedHost::Absent)]
        #[tokio::test]
        async fn serves_host_rebinding_page_cannot_present(#[case] named: NamedHost) {
            let mut config = loopback_config(
                mem_settings(),
                EPHEMERAL_PORT,
                vec![format!("https://{ADDED_ORIGIN_HOST}")],
            );
            config.auth_required_for_reads = false;
            let handle = start_server(config).await.expect("start");
            let addr = handle.bind_addr().await;
            let port = addr.port();
            let host = match named {
                NamedHost::Ipv4 => Some(format!("127.0.0.1:{port}")),
                NamedHost::Ipv6 => Some(format!("[::1]:{port}")),
                NamedHost::Localhost => Some(format!("localhost:{port}")),
                NamedHost::AddedOrigin => Some(format!("{ADDED_ORIGIN_HOST}:{port}")),
                NamedHost::Absent => None,
            };

            let (status, _) = raw_request_naming(addr, "/api/v1/info", host.as_deref()).await;

            assert_eq!(status, reqwest::StatusCode::OK);
            handle.stop().await.expect("stop");
        }
    }

    mod frame_limits {
        use super::*;

        #[tokio::test]
        async fn answers_anonymous_frame_at_pre_auth_limit() {
            let (handle, addr) = make_server(false, bearer_creds(BEARER_TOKEN)).await;
            let mut anonymous = open_ws(addr).await;

            send_text(&mut anonymous, "x".repeat(PRE_AUTH_LIMIT)).await;

            assert!(matches!(
                next_message(&mut anonymous).await,
                Some(ClientMessage::Text(_))
            ));
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn closes_anonymous_frame_past_pre_auth_limit_with_size_code() {
            let (handle, addr) = make_server(false, bearer_creds(BEARER_TOKEN)).await;
            let mut anonymous = open_ws(addr).await;

            send_text(&mut anonymous, "x".repeat(PRE_AUTH_LIMIT + 1)).await;

            assert_eq!(
                close_code_of(next_message(&mut anonymous).await),
                Some(close_code::SIZE)
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn authenticated_session_exceeds_pre_auth_limit() {
            let (handle, addr) = make_server(false, bearer_creds(BEARER_TOKEN)).await;
            let mut session = authenticated_ws(addr, BEARER_TOKEN).await;

            send_text(&mut session, "x".repeat(PAST_PRE_AUTH_PAYLOAD)).await;

            assert!(matches!(
                next_message(&mut session).await,
                Some(ClientMessage::Text(_))
            ));
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refuses_frame_past_protocol_limit_before_socket_loop() {
            let (handle, addr) = make_server(false, bearer_creds(BEARER_TOKEN)).await;
            let mut session = authenticated_ws(addr, BEARER_TOKEN).await;

            let sent = futures_util::SinkExt::send(
                &mut session,
                ClientMessage::Binary(vec![0_u8; PROTOCOL_LIMIT + 1].into()),
            )
            .await;
            let ending = match sent {
                Ok(()) => next_message(&mut session).await,
                Err(refused_mid_write) => {
                    assert!(
                        matches!(
                            refused_mid_write,
                            tokio_tungstenite::tungstenite::Error::Io(_)
                                | tokio_tungstenite::tungstenite::Error::ConnectionClosed
                                | tokio_tungstenite::tungstenite::Error::AlreadyClosed
                        ),
                        "the oversized frame failed to send for a reason other than the refusal"
                    );
                    None
                }
            };

            assert!(
                !matches!(ending, Some(ClientMessage::Text(_))),
                "the oversized frame was answered"
            );
            assert_ne!(
                close_code_of(ending),
                Some(close_code::UNSUPPORTED),
                "the oversized frame reached the socket loop"
            );
            handle.stop().await.expect("stop");
        }
    }

    mod deadlines {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn silent_connection_closed_at_read_deadline() {
            use tokio::io::AsyncReadExt as _;

            let dialer = duplex_server(false, Arc::new(MemoryCredentials::default())).await;
            let mut silent = dialer.dial();
            let opened = tokio::time::Instant::now();

            let mut buf = [0_u8; 1];
            let outcome = silent.read(&mut buf).await;

            assert!(
                matches!(outcome, Ok(0) | Err(_)),
                "the server answered nothing yet sent bytes"
            );
            assert_eq!(opened.elapsed(), READ_TIMEOUT);
        }

        #[tokio::test]
        async fn configured_read_timeout_applies() {
            use tokio::io::AsyncReadExt as _;

            let (handle, addr) = make_server_with_timing(crate::ServerTiming {
                request_read_timeout: SHORT_READ_TIMEOUT,
                ..crate::ServerTiming::default()
            })
            .await;
            let mut silent = tokio::net::TcpStream::connect(addr).await.expect("connect");
            let opened = tokio::time::Instant::now();

            let mut buf = [0_u8; 1];
            let outcome = tokio::time::timeout(HANG_GUARD, silent.read(&mut buf))
                .await
                .expect("the silent connection outlived the configured read deadline");

            assert!(
                matches!(outcome, Ok(0) | Err(_)),
                "the server answered nothing yet sent bytes"
            );
            assert!(opened.elapsed() >= SHORT_READ_TIMEOUT);
            handle.stop().await.expect("stop");
        }

        #[tokio::test(start_paused = true)]
        async fn upgraded_websocket_outlives_read_deadline() {
            let dialer = duplex_server(false, Arc::new(MemoryCredentials::default())).await;
            let mut socket = open_duplex_ws(&dialer).await;
            assert_eq!(ask(&mut socket, get_info_request()).await["status"], "ok");

            tokio::time::sleep(READ_TIMEOUT + PRE_AUTH_MARGIN).await;

            assert_eq!(ask(&mut socket, get_info_request()).await["status"], "ok");
        }

        #[tokio::test(start_paused = true)]
        async fn silent_socket_closed_at_pre_auth_window() {
            let dialer = duplex_server(false, Arc::new(MemoryCredentials::default())).await;
            let mut socket = open_duplex_ws(&dialer).await;
            let opened = tokio::time::Instant::now();

            let closed = futures_util::StreamExt::next(&mut socket).await;

            assert_eq!(
                close_code_of(closed.and_then(Result::ok)),
                Some(close_code::POLICY),
                "a socket that never spoke must be closed once the window passes"
            );
            assert_eq!(opened.elapsed(), PRE_AUTH_WINDOW);
        }

        #[tokio::test]
        async fn configured_pre_auth_window_applies() {
            let (handle, addr) = make_server_with_timing(crate::ServerTiming {
                pre_auth_window: SHORT_PRE_AUTH_WINDOW,
                ..crate::ServerTiming::default()
            })
            .await;
            let mut socket = open_ws(addr).await;

            let closed =
                tokio::time::timeout(HANG_GUARD, futures_util::StreamExt::next(&mut socket))
                    .await
                    .expect("the silent socket outlived the configured window");

            assert_eq!(
                close_code_of(closed.and_then(Result::ok)),
                Some(close_code::POLICY)
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test(start_paused = true)]
        async fn spoken_socket_stays_open_past_window_when_reads_are_open() {
            let dialer = duplex_server(false, Arc::new(MemoryCredentials::default())).await;
            let mut socket = open_duplex_ws(&dialer).await;

            assert_eq!(ask(&mut socket, get_info_request()).await["status"], "ok");
            tokio::time::sleep(PRE_AUTH_WINDOW + PRE_AUTH_MARGIN).await;

            assert_still_serving(&mut socket, "a reader that had spoken while reads are open")
                .await;
        }

        #[tokio::test(start_paused = true)]
        async fn anonymous_socket_closed_at_window_when_reads_required() {
            let dialer = duplex_server(true, bearer_creds(BEARER_TOKEN)).await;
            let mut socket = open_duplex_ws(&dialer).await;

            assert_eq!(
                ask(&mut socket, get_info_request()).await["error"]["code"],
                "UNAUTHENTICATED",
                "an unauthenticated request must be answered, not silently dropped"
            );
            tokio::time::sleep(PRE_AUTH_WINDOW + PRE_AUTH_MARGIN).await;

            assert_eq!(
                close_code_of(next_message(&mut socket).await),
                Some(close_code::POLICY),
                "having sent a message must not exempt an unauthenticated socket at the window"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn bearer_socket_stays_open_past_window_when_reads_required() {
            let dialer = duplex_server(true, bearer_creds(BEARER_TOKEN)).await;
            let mut session = authenticated_duplex_ws(&dialer, BEARER_TOKEN).await;

            tokio::time::sleep(PRE_AUTH_WINDOW + PRE_AUTH_MARGIN).await;

            assert_still_serving(&mut session, "a bearer-authenticated session").await;
        }

        #[tokio::test(start_paused = true)]
        async fn overlay_socket_stays_open_past_window_when_reads_required() {
            let state = state_serving_one_overlay().await;
            state.auth.set_reads_required(true);
            let dialer = serve_over_duplex(state).await;
            let mut page = open_duplex_ws(&dialer).await;
            let ack = ask(
                &mut page,
                serde_json::json!({
                    "id": "1",
                    "request": "auth",
                    "overlayCredential": OVERLAY_PAGE_CREDENTIAL,
                }),
            )
            .await;
            assert_eq!(
                ack["status"], "ok",
                "the page never became an overlay session"
            );

            tokio::time::sleep(PRE_AUTH_WINDOW + PRE_AUTH_MARGIN).await;

            assert_still_serving(&mut page, "an overlay session").await;
        }
    }
}
