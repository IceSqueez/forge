#![expect(clippy::unwrap_used, reason = "test fixtures")]

use std::net::SocketAddr;
use std::sync::Arc;

use forge_server::test_support::ServerDeps;
use forge_server::{ServerConfig, ServerHandle, ServerSettings, start_server};
use forge_storage::CredentialsRepo;
use forge_storage::credentials::MockCredentialsRepo;
use forge_storage::test_support::{MemoryCredentials, MemorySettings};
use reqwest::StatusCode;

const LOOPBACK: &str = "127.0.0.1";
const OVERLAY_ROOT_NAME: &str = "overlays";

static ONE_SERVER_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const BELOW_EPHEMERAL_FLOOR: u16 = 10_000;
const BELOW_EPHEMERAL_SPAN: u32 = 10_000;
const PROCESS_PORT_STRIDE: u32 = 1_009;

fn port_no_ephemeral_bind_can_take() -> u16 {
    let start = std::process::id().wrapping_mul(PROCESS_PORT_STRIDE) % BELOW_EPHEMERAL_SPAN;
    (0..BELOW_EPHEMERAL_SPAN)
        .map(|step| (start + step) % BELOW_EPHEMERAL_SPAN)
        .map(|offset| BELOW_EPHEMERAL_FLOOR + u16::try_from(offset).unwrap())
        .find(|port| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, *port)).is_ok())
        .unwrap()
}

fn config(
    settings: Arc<MemorySettings>,
    credentials: Arc<dyn CredentialsRepo>,
    overlay_root: &std::path::Path,
) -> ServerConfig {
    ServerDeps::new(overlay_root)
        .with_settings(settings)
        .with_credentials(credentials)
        .build()
}

async fn authorized_info_status(handle: &ServerHandle, addr: SocketAddr) -> StatusCode {
    reqwest::Client::new()
        .get(format!("http://{addr}/api/v1/info"))
        .bearer_auth(handle.bearer_token().await.expose())
        .send()
        .await
        .unwrap()
        .status()
}

struct Server {
    handle: ServerHandle,
    addr: SocketAddr,
    _root: tempfile::TempDir,
}

impl Server {
    async fn running() -> Self {
        Self::running_with(Arc::new(MemoryCredentials::default())).await
    }

    async fn running_with(credentials: Arc<dyn CredentialsRepo>) -> Self {
        Self::running_on(credentials, None).await
    }

    async fn running_on(credentials: Arc<dyn CredentialsRepo>, port: Option<u16>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let overlays = root.path().join(OVERLAY_ROOT_NAME);
        std::fs::create_dir(&overlays).unwrap();
        std::fs::write(overlays.join("page.html"), "<p>live</p>").unwrap();
        let mut server_config = config(Arc::new(MemorySettings::new()), credentials, &overlays);
        if let Some(port) = port {
            server_config.bind_addr.set_port(port);
        }
        let handle = start_server(server_config).await.unwrap();
        let addr = handle.bind_addr().await;
        Self {
            handle,
            addr,
            _root: root,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    async fn info_status(&self) -> StatusCode {
        reqwest::get(self.url("/api/v1/info"))
            .await
            .unwrap()
            .status()
    }

    async fn authorized_info_status(&self) -> StatusCode {
        authorized_info_status(&self.handle, self.addr).await
    }

    async fn run_action(&self, bearer: Option<&str>) -> StatusCode {
        let request = reqwest::Client::new().post(self.url("/api/v1/actions/any-id:do"));
        let request = match bearer {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        request.send().await.unwrap().status()
    }
}

mod start {
    use super::*;

    #[tokio::test]
    async fn binds_real_port_serving_reads() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let server = Server::running().await;

        assert_ne!(server.addr.port(), 0);
        assert_eq!(server.authorized_info_status().await, StatusCode::OK);
        assert!(server.handle.run_state().is_running());

        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn fails_when_token_cannot_be_kept() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let mut credentials = MockCredentialsRepo::new();
        credentials.expect_load().returning(|_| Ok(None));
        credentials
            .expect_store()
            .returning(|_, _| Err(forge_storage::StorageError::Encryption));
        let root = tempfile::tempdir().unwrap();

        let outcome = start_server(config(
            Arc::new(MemorySettings::new()),
            Arc::new(credentials),
            root.path(),
        ))
        .await;

        assert!(outcome.is_err());
    }
}

mod stop {
    use super::*;

    #[tokio::test]
    async fn refuses_connections_reporting_stopped() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let server = Server::running_on(
            Arc::new(MemoryCredentials::default()),
            Some(port_no_ephemeral_bind_can_take()),
        )
        .await;

        server.handle.stop().await.unwrap();

        assert!(tokio::net::TcpStream::connect(server.addr).await.is_err());
        assert!(!server.handle.run_state().is_running());
    }
}

mod restart {
    use super::*;

    #[tokio::test]
    async fn applies_saved_settings() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let settings = Arc::new(MemorySettings::new());
        let root = tempfile::tempdir().unwrap();
        let handle = start_server(config(
            Arc::clone(&settings),
            Arc::new(MemoryCredentials::default()),
            root.path(),
        ))
        .await
        .unwrap();
        let saved_port = port_no_ephemeral_bind_can_take();
        ServerSettings::save_bind_address(settings.as_ref(), LOOPBACK)
            .await
            .unwrap();
        ServerSettings::save_port(settings.as_ref(), saved_port)
            .await
            .unwrap();

        handle.restart().await.unwrap();

        let addr = handle.bind_addr().await;
        assert_eq!(addr.port(), saved_port);
        assert_eq!(authorized_info_status(&handle, addr).await, StatusCode::OK);
        assert!(handle.run_state().is_running());
        handle.stop().await.unwrap();
    }
}

mod auth {
    use super::*;

    #[tokio::test]
    async fn mutation_refused_without_bearer() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let server = Server::running().await;

        assert_eq!(server.run_action(None).await, StatusCode::UNAUTHORIZED);
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn mutation_admitted_under_current_bearer() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let server = Server::running().await;
        let original = server.handle.bearer_token().await.expose().to_owned();

        assert_ne!(
            server.run_action(Some(&original)).await,
            StatusCode::UNAUTHORIZED
        );
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn rotation_retires_old_bearer() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let server = Server::running().await;
        let original = server.handle.bearer_token().await.expose().to_owned();

        let rotated = server.handle.regenerate_bearer_token().await.unwrap();

        assert_eq!(
            (
                server.run_action(Some(&original)).await == StatusCode::UNAUTHORIZED,
                server.run_action(Some(rotated.expose())).await == StatusCode::UNAUTHORIZED
            ),
            (true, false)
        );
        server.handle.stop().await.unwrap();
    }

    #[tokio::test]
    async fn reads_switch_applies_live() {
        let _released_port_stays_ours = ONE_SERVER_AT_A_TIME.lock().await;
        let server = Server::running().await;
        server.handle.set_reads_require_auth(false).await.unwrap();
        assert_eq!(
            server.info_status().await,
            StatusCode::OK,
            "reads never opened, so the switch below proves nothing"
        );

        server.handle.set_reads_require_auth(true).await.unwrap();

        assert_eq!(server.info_status().await, StatusCode::UNAUTHORIZED);
        server.handle.stop().await.unwrap();
    }
}
