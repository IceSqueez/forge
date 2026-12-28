use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::EventHistory;
use forge_engine::ActionEngineHandle;
use forge_storage::{
    ActionRepo, CredentialsRepo, GlobalsRepo, OverlayRepo, SettingsRepo, StorageError,
    UserGlobalsRepo, read_setting, write_setting,
};
use forge_types::PlatformId;

use crate::DeliveryHub;
use crate::ServerError;
use crate::lifecycle::handle::CONNECTION_DRAIN_BUDGET;
use crate::lifecycle::listener::REQUEST_READ_TIMEOUT;
use crate::routes::ws::PRE_AUTH_WINDOW;
use crate::settings::{self, StoredOrigins};
use forge_storage::settings::core_settings;

pub const LOCALHOST_BIND_ADDRESS: &str = "127.0.0.1";
pub const LAN_BIND_ADDRESS: &str = "0.0.0.0";
pub const DEFAULT_PORT: u16 = 8081;

const VALID_BIND_ADDRESSES: &[&str] = &[LOCALHOST_BIND_ADDRESS, LAN_BIND_ADDRESS, "::1", "::"];

#[derive(Clone, Copy, Debug)]
pub(crate) struct ServerTiming {
    pub(crate) request_read_timeout: Duration,
    pub(crate) pre_auth_window: Duration,
    pub(crate) connection_drain_budget: Duration,
}

impl Default for ServerTiming {
    fn default() -> Self {
        Self {
            request_read_timeout: REQUEST_READ_TIMEOUT,
            pre_auth_window: PRE_AUTH_WINDOW,
            connection_drain_budget: CONNECTION_DRAIN_BUDGET,
        }
    }
}

pub struct ServerConfig {
    pub bind_addr: SocketAddr,
    pub overlay_root: PathBuf,
    pub(crate) default_overlay_root: PathBuf,
    pub auth_required_for_reads: bool,
    pub overlay_cors_any_origin: bool,
    pub lan_bind_enabled: bool,
    pub additional_origins: Vec<String>,
    pub available_platforms: BTreeSet<PlatformId>,
    pub(crate) settings: Arc<dyn SettingsRepo>,
    pub(crate) credentials: Arc<dyn CredentialsRepo>,
    pub(crate) event_bus: Arc<dyn EventHistory>,
    pub(crate) actions: Arc<dyn ActionRepo>,
    pub(crate) globals: Arc<dyn GlobalsRepo>,
    pub(crate) user_globals: Arc<dyn UserGlobalsRepo>,
    pub(crate) overlays: Arc<dyn OverlayRepo>,
    pub(crate) action_engine: Arc<ActionEngineHandle>,
    pub delivery_hub: Option<DeliveryHub>,
    pub(crate) timing: ServerTiming,
}

impl ServerConfig {
    #[expect(
        clippy::too_many_arguments,
        reason = "constructor receives each shared handle it wires"
    )]
    pub fn new(
        default_overlay_root: PathBuf,
        settings: Arc<dyn SettingsRepo>,
        credentials: Arc<dyn CredentialsRepo>,
        event_bus: Arc<dyn EventHistory>,
        actions: Arc<dyn ActionRepo>,
        globals: Arc<dyn GlobalsRepo>,
        user_globals: Arc<dyn UserGlobalsRepo>,
        overlays: Arc<dyn OverlayRepo>,
        action_engine: Arc<ActionEngineHandle>,
    ) -> Self {
        Self {
            bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), DEFAULT_PORT),
            overlay_root: default_overlay_root.clone(),
            default_overlay_root,
            auth_required_for_reads: settings::AUTH_REQUIRED_FOR_READS.codec().default,
            overlay_cors_any_origin: true,
            lan_bind_enabled: false,
            additional_origins: Vec::new(),
            available_platforms: BTreeSet::new(),
            settings,
            credentials,
            event_bus,
            actions,
            globals,
            user_globals,
            overlays,
            action_engine,
            delivery_hub: None,
            timing: ServerTiming::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServerSettings {
    pub enabled: bool,
    pub bind_address: String,
    pub port: u16,
    pub lan_bind_enabled: bool,
    pub auth_required_for_reads: bool,
    pub http_overlay_require_token: bool,
    pub overlay_cors_any_origin: bool,
    pub overlay_root: Option<String>,
    pub additional_origins: Vec<String>,
    pub additional_origins_unreadable: bool,
}

impl Default for ServerSettings {
    fn default() -> Self {
        Self {
            enabled: settings::ENABLED.codec().default,
            bind_address: LOCALHOST_BIND_ADDRESS.to_owned(),
            port: DEFAULT_PORT,
            lan_bind_enabled: settings::LAN_BIND_ENABLED.codec().default,
            auth_required_for_reads: settings::AUTH_REQUIRED_FOR_READS.codec().default,
            http_overlay_require_token: settings::HTTP_OVERLAY_REQUIRE_TOKEN.codec().default,
            overlay_cors_any_origin: settings::OVERLAY_CORS_ANY_ORIGIN.codec().default,
            overlay_root: None,
            additional_origins: Vec::new(),
            additional_origins_unreadable: false,
        }
    }
}

impl ServerSettings {
    pub async fn load(repo: &dyn SettingsRepo) -> Result<Self, StorageError> {
        let enabled = read_setting(repo, &settings::ENABLED).await?;
        let bind_address = read_setting(repo, &settings::BIND_ADDRESS).await?;
        let port =
            u16::try_from(read_setting(repo, &settings::PORT).await?).unwrap_or(DEFAULT_PORT);
        let lan_bind_enabled = read_setting(repo, &settings::LAN_BIND_ENABLED).await?;
        let auth_required_for_reads =
            read_setting(repo, &settings::AUTH_REQUIRED_FOR_READS).await?;
        let http_overlay_require_token =
            read_setting(repo, &settings::HTTP_OVERLAY_REQUIRE_TOKEN).await?;
        let overlay_cors_any_origin =
            read_setting(repo, &settings::OVERLAY_CORS_ANY_ORIGIN).await?;
        let overlay_root = read_setting(repo, &core_settings::SERVER_OVERLAY_ROOT).await?;
        let StoredOrigins {
            origins: additional_origins,
            unreadable: additional_origins_unreadable,
        } = read_setting(repo, &settings::ADDITIONAL_ORIGINS).await?;
        Ok(Self {
            enabled,
            bind_address,
            port,
            lan_bind_enabled,
            auth_required_for_reads,
            http_overlay_require_token,
            overlay_cors_any_origin,
            overlay_root,
            additional_origins,
            additional_origins_unreadable,
        })
    }

    pub fn bind_socket(&self) -> Result<SocketAddr, ServerError> {
        let ip: IpAddr =
            self.bind_address
                .parse()
                .map_err(|_| ServerError::InvalidBindAddress {
                    addr: self.bind_address.clone(),
                })?;
        Ok(SocketAddr::new(ip, self.port))
    }

    pub fn overlay_root_override(&self) -> Option<PathBuf> {
        self.overlay_root
            .as_deref()
            .filter(|root| !root.is_empty())
            .map(PathBuf::from)
    }

    pub async fn save_enabled(repo: &dyn SettingsRepo, enabled: bool) -> Result<(), StorageError> {
        write_setting(repo, &settings::ENABLED, &enabled).await
    }

    pub async fn save_bind_address(
        repo: &dyn SettingsRepo,
        addr: &str,
    ) -> Result<(), StorageError> {
        if !VALID_BIND_ADDRESSES.contains(&addr) {
            return Err(StorageError::ValidationFailed {
                field: settings::BIND_ADDRESS.name().to_owned(),
                reason: format!("must be one of: {}", VALID_BIND_ADDRESSES.join(", ")),
            });
        }
        write_setting(repo, &settings::BIND_ADDRESS, &addr.to_owned()).await
    }

    pub async fn save_port(repo: &dyn SettingsRepo, port: u16) -> Result<(), StorageError> {
        write_setting(repo, &settings::PORT, &u32::from(port)).await
    }

    pub async fn save_lan_bind_enabled(
        repo: &dyn SettingsRepo,
        enabled: bool,
    ) -> Result<(), StorageError> {
        write_setting(repo, &settings::LAN_BIND_ENABLED, &enabled).await
    }

    pub async fn save_auth_required_for_reads(
        repo: &dyn SettingsRepo,
        required: bool,
    ) -> Result<(), StorageError> {
        write_setting(repo, &settings::AUTH_REQUIRED_FOR_READS, &required).await
    }

    pub async fn save_http_overlay_require_token(
        repo: &dyn SettingsRepo,
        required: bool,
    ) -> Result<(), StorageError> {
        write_setting(repo, &settings::HTTP_OVERLAY_REQUIRE_TOKEN, &required).await
    }

    pub async fn save_overlay_cors_any_origin(
        repo: &dyn SettingsRepo,
        allow: bool,
    ) -> Result<(), StorageError> {
        write_setting(repo, &settings::OVERLAY_CORS_ANY_ORIGIN, &allow).await
    }

    pub async fn save_overlay_root(
        repo: &dyn SettingsRepo,
        path: &str,
    ) -> Result<(), StorageError> {
        write_setting(
            repo,
            &core_settings::SERVER_OVERLAY_ROOT,
            &Some(path.to_owned()),
        )
        .await
    }

    pub async fn save_additional_origins(
        repo: &dyn SettingsRepo,
        origins: &[String],
    ) -> Result<(), StorageError> {
        let stored = StoredOrigins {
            origins: origins.to_vec(),
            unreadable: false,
        };
        write_setting(repo, &settings::ADDITIONAL_ORIGINS, &stored).await
    }
}

#[cfg(test)]
mod tests {
    use forge_storage::StorageError;
    use forge_storage::test_support::MemorySettings;
    use rstest::rstest;

    use super::*;

    mod load {
        use super::*;

        #[tokio::test]
        async fn keeps_loopback_token_gates_when_empty() {
            let repo = MemorySettings::new();
            let s = ServerSettings::load(&repo).await.unwrap();
            assert_eq!(s.bind_address, "127.0.0.1");
            assert_eq!(s.port, 8081);
            assert!(!s.lan_bind_enabled);
            assert!(
                s.auth_required_for_reads,
                "an unset key must keep reads behind the token"
            );
            assert!(
                s.http_overlay_require_token,
                "an unset key must keep overlay files behind the token"
            );
            assert!(s.overlay_cors_any_origin);
            assert!(s.overlay_root.is_none());
            assert!(s.additional_origins.is_empty());
        }

        #[tokio::test]
        async fn reads_back_every_saved_field() {
            let repo = MemorySettings::new();
            ServerSettings::save_bind_address(&repo, "0.0.0.0")
                .await
                .unwrap();
            ServerSettings::save_port(&repo, 9000).await.unwrap();
            ServerSettings::save_lan_bind_enabled(&repo, true)
                .await
                .unwrap();
            ServerSettings::save_auth_required_for_reads(&repo, false)
                .await
                .unwrap();
            ServerSettings::save_http_overlay_require_token(&repo, false)
                .await
                .unwrap();
            ServerSettings::save_overlay_cors_any_origin(&repo, false)
                .await
                .unwrap();
            ServerSettings::save_overlay_root(&repo, "/overlays")
                .await
                .unwrap();
            ServerSettings::save_additional_origins(
                &repo,
                &["https://overlay.example.com".to_owned(), "null".to_owned()],
            )
            .await
            .unwrap();

            let s = ServerSettings::load(&repo).await.unwrap();
            assert_eq!(s.bind_address, "0.0.0.0");
            assert_eq!(s.port, 9000);
            assert!(s.lan_bind_enabled);
            assert!(!s.auth_required_for_reads);
            assert!(!s.http_overlay_require_token);
            assert!(!s.overlay_cors_any_origin);
            assert_eq!(s.overlay_root.as_deref(), Some("/overlays"));
            assert_eq!(
                s.additional_origins,
                ["https://overlay.example.com", "null"]
            );
        }

        #[rstest]
        #[case::absent(None, &[], false)]
        #[case::valid_json(
            Some(r#"["https://overlay.example.com"]"#),
            &["https://overlay.example.com"],
            false
        )]
        #[case::bare_string(Some("https://overlay.example.com"), &[], true)]
        #[tokio::test]
        async fn reads_additional_origins(
            #[case] stored: Option<&str>,
            #[case] origins: &[&str],
            #[case] unreadable: bool,
        ) {
            let repo = MemorySettings::new();
            if let Some(raw) = stored {
                repo.seed_raw(&settings::ADDITIONAL_ORIGINS, raw);
            }

            let s = ServerSettings::load(&repo).await.unwrap();

            assert_eq!(
                (s.additional_origins, s.additional_origins_unreadable),
                (
                    origins.iter().map(|o| (*o).to_owned()).collect::<Vec<_>>(),
                    unreadable
                )
            );
        }

        #[tokio::test]
        async fn serves_other_settings_when_origins_are_unreadable() {
            let repo = MemorySettings::new();
            ServerSettings::save_port(&repo, 9000).await.unwrap();
            repo.seed_raw(&settings::ADDITIONAL_ORIGINS, "https://overlay.example.com");

            let s = ServerSettings::load(&repo).await.unwrap();

            assert_eq!(s.port, 9000);
        }

        #[tokio::test]
        async fn fails_when_any_setting_cannot_be_read() {
            let keys = [
                settings::ENABLED.name(),
                settings::BIND_ADDRESS.name(),
                settings::PORT.name(),
                settings::LAN_BIND_ENABLED.name(),
                settings::AUTH_REQUIRED_FOR_READS.name(),
                settings::HTTP_OVERLAY_REQUIRE_TOKEN.name(),
                settings::OVERLAY_CORS_ANY_ORIGIN.name(),
                core_settings::SERVER_OVERLAY_ROOT.name(),
                settings::ADDITIONAL_ORIGINS.name(),
            ];

            let mut loaded_despite_failure = Vec::new();
            for key in keys {
                let repo = MemorySettings::new();
                repo.fail_reads_for(key);
                if !matches!(
                    ServerSettings::load(&repo).await,
                    Err(StorageError::Connection { .. })
                ) {
                    loaded_despite_failure.push(key);
                }
            }

            assert_eq!(loaded_despite_failure, Vec::<&str>::new());
        }

        #[tokio::test]
        async fn clamps_port_above_range_to_highest_port() {
            let repo = MemorySettings::new();
            repo.seed_raw(&settings::PORT, "65536");

            let s = ServerSettings::load(&repo).await.unwrap();

            assert_eq!(s.port, u16::MAX);
        }
    }

    mod save_bind_address {
        use super::*;

        #[tokio::test]
        async fn rejects_address_off_allowlist() {
            let repo = MemorySettings::new();

            let err = ServerSettings::save_bind_address(&repo, "192.168.1.100")
                .await
                .unwrap_err();

            assert!(matches!(err, StorageError::ValidationFailed { .. }));
        }

        #[tokio::test]
        async fn stores_every_allowlisted_address() {
            let allowlisted = ["127.0.0.1", "0.0.0.0", "::1", "::"];

            let mut stored = Vec::new();
            for addr in allowlisted {
                let repo = MemorySettings::new();
                ServerSettings::save_bind_address(&repo, addr)
                    .await
                    .unwrap();
                stored.push(ServerSettings::load(&repo).await.unwrap().bind_address);
            }

            assert_eq!(stored, allowlisted);
        }
    }
}
