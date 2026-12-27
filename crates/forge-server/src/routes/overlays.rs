use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use forge_storage::OverlayId;
use std::path::{Path, PathBuf};
use tokio_util::io::ReaderStream;

use crate::access::origin::accepts_origin;
use crate::files::media_type::mime_for_extension;
use crate::lifecycle::server::AppState;

const OVERLAY_ENTRY_DOCUMENT: &str = "index.html";
pub(crate) const FAVICON_PATH: &str = "/favicon.ico";
pub(crate) const NOSNIFF: &str = "nosniff";
const NO_REFERRER: &str = "no-referrer";
const ANY_ORIGIN: &str = "*";
const SELF_SCHEME: &str = "http://";

const CACHE_CONTROL_PUBLIC: &str = "public";
const CACHE_CONTROL_MAX_AGE_PARAM: &str = "max-age";
const CACHE_CONTROL_IMMUTABLE: &str = "immutable";
const SECONDS_PER_MINUTE: u64 = 60;
const MINUTES_PER_HOUR: u64 = 60;
const HOURS_PER_DAY: u64 = 24;
const DAYS_PER_YEAR: u64 = 365;
const GENERATED_MEDIA_CACHE_MAX_AGE_SECONDS: u64 =
    SECONDS_PER_MINUTE * MINUTES_PER_HOUR * HOURS_PER_DAY * DAYS_PER_YEAR;

pub(crate) async fn serve_overlay_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(requested): axum::extract::Path<String>,
) -> Response {
    let Some(path) = strip_overlay_token(&state, &requested) else {
        return refused_response();
    };
    match resolve_and_open(&state, path).await {
        Ok(served) => {
            let resolved = served.path;
            let ext = resolved
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default();
            let mime = mime_for_extension(ext).unwrap_or("application/octet-stream");
            let cors_value = if is_overlay_config(&resolved) {
                scoped_cors_header_value(&state, &headers)
            } else {
                cors_header_value(&state, &headers)
            };

            let mut response_headers = HeaderMap::new();
            response_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            response_headers.insert(header::CONTENT_LENGTH, HeaderValue::from(served.len));
            response_headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, cors_value);
            response_headers.insert(header::VARY, HeaderValue::from_name(header::ORIGIN));
            response_headers.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static(NOSNIFF),
            );
            response_headers.insert(
                header::REFERRER_POLICY,
                HeaderValue::from_static(NO_REFERRER),
            );
            if is_generated_media_path(path) {
                response_headers.insert(header::CACHE_CONTROL, immutable_cache_control());
            }

            let body = Body::from_stream(ReaderStream::new(served.file));
            (StatusCode::OK, response_headers, body).into_response()
        }
        Err(status) => (
            status,
            [(
                header::REFERRER_POLICY,
                HeaderValue::from_static(NO_REFERRER),
            )],
        )
            .into_response(),
    }
}

fn refused_response() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(
            header::REFERRER_POLICY,
            HeaderValue::from_static(NO_REFERRER),
        )],
    )
        .into_response()
}

fn strip_overlay_token<'a>(state: &AppState, requested: &'a str) -> Option<&'a str> {
    let token_gate = state.auth.overlay_token();
    let (first, remainder) = requested.split_once('/').unwrap_or((requested, ""));
    if token_gate.verify(first) {
        return (!remainder.is_empty()).then_some(remainder);
    }
    (!token_gate.required()).then_some(requested)
}

pub(crate) async fn serve_empty_favicon() -> Response {
    (
        StatusCode::NO_CONTENT,
        [(header::CACHE_CONTROL, immutable_cache_control())],
    )
        .into_response()
}

fn is_generated_media_path(url_path: &str) -> bool {
    let segments: Vec<&str> = url_path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    matches!(
        segments.as_slice(),
        [_, namespace, _] if *namespace == forge_overlay::GENERATED_MEDIA_DIRECTORY
    )
}

fn immutable_cache_control() -> HeaderValue {
    let value = format!(
        "{CACHE_CONTROL_PUBLIC}, {CACHE_CONTROL_MAX_AGE_PARAM}={GENERATED_MEDIA_CACHE_MAX_AGE_SECONDS}, {CACHE_CONTROL_IMMUTABLE}"
    );
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static(CACHE_CONTROL_PUBLIC))
}

fn is_overlay_config(resolved: &Path) -> bool {
    resolved.file_name().and_then(|name| name.to_str()) == Some(forge_overlay::CONFIG_FILE)
}

pub(crate) fn cors_header_value(state: &AppState, headers: &HeaderMap) -> HeaderValue {
    if state.overlay_cors_any_origin {
        return HeaderValue::from_static(ANY_ORIGIN);
    }
    scoped_cors_header_value(state, headers)
}

fn scoped_cors_header_value(state: &AppState, headers: &HeaderMap) -> HeaderValue {
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    origin
        .filter(|_| accepts_origin(&state.allowed_origins, origin, host))
        .and_then(|raw| HeaderValue::from_str(raw.trim()).ok())
        .unwrap_or_else(|| {
            let addr = format!("{SELF_SCHEME}{}", state.bind_addr);
            HeaderValue::from_str(&addr).unwrap_or_else(|_| HeaderValue::from_static(ANY_ORIGIN))
        })
}

struct ServedFile {
    file: tokio::fs::File,
    len: u64,
    path: PathBuf,
}

async fn resolve_and_open(state: &AppState, url_path: &str) -> Result<ServedFile, StatusCode> {
    let requested =
        crate::access::sandbox::request_relative_path(url_path).ok_or(StatusCode::NOT_FOUND)?;
    let canon_root = tokio::fs::canonicalize(state.overlay_root.as_ref())
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    let canon_target = crate::access::sandbox::confine_within(&canon_root, &requested)
        .await
        .ok_or(StatusCode::NOT_FOUND)?;

    let meta = tokio::fs::metadata(&canon_target)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;

    let canon_file = if meta.is_dir() {
        let entry_relative = requested.join(OVERLAY_ENTRY_DOCUMENT);
        let canon_entry = crate::access::sandbox::confine_within(&canon_root, &entry_relative)
            .await
            .ok_or(StatusCode::NOT_FOUND)?;
        let entry_meta = tokio::fs::metadata(&canon_entry)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        if !entry_meta.is_file() {
            return Err(StatusCode::NOT_FOUND);
        }
        canon_entry
    } else {
        canon_target
    };

    if !overlay_serving_enabled(state, &canon_root, &canon_file).await {
        return Err(StatusCode::NOT_FOUND);
    }

    let file = tokio::fs::File::open(&canon_file)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let len = file
        .metadata()
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?
        .len();
    Ok(ServedFile {
        file,
        len,
        path: canon_file,
    })
}

async fn overlay_serving_enabled(state: &AppState, canon_root: &Path, canon_file: &Path) -> bool {
    let Some(identity) = canon_file
        .strip_prefix(canon_root)
        .ok()
        .and_then(|relative| relative.components().next())
        .and_then(|first| first.as_os_str().to_str())
    else {
        return false;
    };

    match state.overlays.get(&OverlayId::new(identity)).await {
        Ok(Some(definition)) => definition.enabled,
        Ok(None) => true,
        Err(error) => {
            tracing::warn!(%identity, %error, "overlay enabled lookup failed; refusing to serve");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::Arc;

    use forge_storage::{
        CredentialId, CredentialsRepo, MockOverlayRepo, OverlayConfig, OverlayDefinition,
        OverlayId, OverlayRepo, StorageError,
    };
    use forge_types::OverlayCredential;
    use rstest::rstest;
    use time::OffsetDateTime;
    use tokio::net::TcpListener;

    use crate::ServerHandle;
    use crate::access::auth::AuthState;
    use crate::lifecycle::server::AppState;
    use crate::test_support::fixtures::{MemoryCredentials, app_state, log_capture};

    const FIXTURE_BIND_ADDR: &str = "127.0.0.1:9515";
    const FIXTURE_OVERLAY_TOKEN: &str = "fgo_fixture";
    const FOREIGN_ORIGIN: &str = "https://evil.example";

    async fn make_overlay_server(
        overlay_root: std::path::PathBuf,
        overlay_cors_any_origin: bool,
        creds: Arc<MemoryCredentials>,
    ) -> (ServerHandle, SocketAddr) {
        make_overlay_server_with_overlays(overlay_root, overlay_cors_any_origin, creds, None).await
    }

    async fn make_overlay_server_with_overlays(
        overlay_root: std::path::PathBuf,
        overlay_cors_any_origin: bool,
        creds: Arc<MemoryCredentials>,
        overlay_repo: Option<Arc<dyn OverlayRepo>>,
    ) -> (ServerHandle, SocketAddr) {
        creds
            .store(
                &CredentialId::new(forge_storage::SERVER_OVERLAY_TOKEN_CREDENTIAL_ID),
                FIXTURE_OVERLAY_TOKEN,
            )
            .await
            .expect("seed overlay token");
        let auth = AuthState::load(false, &*creds).await.expect("auth load");
        let creds_dyn: Arc<dyn CredentialsRepo> = creds;
        let base = app_state(auth, creds_dyn);
        let state = AppState {
            overlays: overlay_repo.unwrap_or_else(|| Arc::clone(&base.overlays)),
            overlay_root: Arc::new(overlay_root.clone()),
            default_overlay_root: Arc::new(overlay_root),
            overlay_cors_any_origin,
            ..base
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("local addr");
        let (run_state_tx, _run_state_rx) = tokio::sync::watch::channel(true);
        let (join, shutdown_tx) = crate::lifecycle::server::serve_on_with_shutdown(
            listener,
            state.clone(),
            run_state_tx.clone(),
        );
        (
            ServerHandle::new(join, shutdown_tx, state, addr, run_state_tx),
            addr,
        )
    }

    async fn raw_get(
        addr: SocketAddr,
        target: &str,
        extra_headers: &str,
    ) -> (reqwest::StatusCode, String) {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
        let request = format!(
            "GET {target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n{extra_headers}\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("write request");
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).await.expect("read response");
        let text = String::from_utf8_lossy(&raw).into_owned();
        let status = text
            .split_whitespace()
            .nth(1)
            .and_then(|code| reqwest::StatusCode::from_bytes(code.as_bytes()).ok())
            .expect("status line");
        (status, text)
    }

    fn qa_tempdir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("forge-qa-overlay")
            .tempdir()
            .expect("tempdir")
    }

    const ESCAPE_MARKER: &str = "ESCAPED-OVERLAY-ROOT";

    async fn root_with_outside_decoy(base: &std::path::Path) -> (std::path::PathBuf, &'static str) {
        let root = base.join("root");
        tokio::fs::create_dir(&root).await.expect("create root");
        tokio::fs::write(base.join("secret.html"), ESCAPE_MARKER.as_bytes())
            .await
            .expect("write decoy");
        (root, "secret.html")
    }

    const WIDGET_FILE: &str = "widget.js";
    const ANY_ORIGIN_WILDCARD: &str = "*";

    async fn overlay_response_headers<F>(
        any_origin: bool,
        origin_for: F,
    ) -> (SocketAddr, reqwest::header::HeaderMap)
    where
        F: FnOnce(SocketAddr) -> Option<String>,
    {
        let dir = qa_tempdir();
        tokio::fs::write(dir.path().join(WIDGET_FILE), b"console.log('hi')")
            .await
            .expect("write");
        let (handle, addr) = make_overlay_server(
            dir.path().to_path_buf(),
            any_origin,
            Arc::new(MemoryCredentials::default()),
        )
        .await;

        let mut request =
            reqwest::Client::new().get(format!("http://{addr}/overlays/fgo_fixture/{WIDGET_FILE}"));
        if let Some(origin) = origin_for(addr) {
            request = request.header(reqwest::header::ORIGIN, origin);
        }
        let response = request.send().await.expect("request");
        assert_eq!(response.status(), reqwest::StatusCode::OK);
        let headers = response.headers().clone();

        handle.stop().await.expect("stop");
        (addr, headers)
    }

    fn header_text(
        headers: &reqwest::header::HeaderMap,
        name: reqwest::header::HeaderName,
    ) -> String {
        headers
            .get(&name)
            .expect("response carries the header under test")
            .to_str()
            .expect("header value is ascii")
            .to_owned()
    }

    fn allowed_origin(headers: &reqwest::header::HeaderMap) -> String {
        header_text(headers, reqwest::header::ACCESS_CONTROL_ALLOW_ORIGIN)
    }

    async fn make_root(base: &std::path::Path) -> std::path::PathBuf {
        let root = base.join("root");
        tokio::fs::create_dir(&root).await.expect("create root");
        root
    }

    async fn write_at(path: std::path::PathBuf, body: &str) {
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .expect("create parent");
        }
        tokio::fs::write(path, body.as_bytes())
            .await
            .expect("write");
    }

    async fn get_status_and_body(addr: SocketAddr, target: &str) -> (reqwest::StatusCode, String) {
        let resp = reqwest::get(format!("http://{addr}{target}"))
            .await
            .expect("request");
        let status = resp.status();
        let body = resp.text().await.expect("body");
        (status, body)
    }

    const MEDIA_FILE: &str =
        "sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8.wav";
    const CACHEABLE_FLOOR_SECONDS: u64 = 30 * 24 * 60 * 60;

    async fn media_overlay_root(base: &std::path::Path) -> std::path::PathBuf {
        let root = make_root(base).await;
        let overlay = root.join("alerts");
        write_at(overlay.join("index.html"), "<h1>Entry</h1>").await;
        write_at(overlay.join("config.json"), "{}").await;
        write_at(overlay.join(MEDIA_FILE), "hand placed").await;
        write_at(
            overlay
                .join(forge_overlay::GENERATED_MEDIA_DIRECTORY)
                .join(MEDIA_FILE),
            "generated",
        )
        .await;
        write_at(
            overlay
                .join(forge_overlay::GENERATED_MEDIA_DIRECTORY)
                .join("nested")
                .join(MEDIA_FILE),
            "deeper",
        )
        .await;
        write_at(
            overlay
                .join(format!("{}-user", forge_overlay::GENERATED_MEDIA_DIRECTORY))
                .join(MEDIA_FILE),
            "lookalike",
        )
        .await;
        root
    }

    async fn cache_control_of(addr: SocketAddr, target: &str) -> Option<String> {
        let response = reqwest::get(format!("http://{addr}{target}"))
            .await
            .expect("request");
        assert_eq!(
            response.status(),
            reqwest::StatusCode::OK,
            "expected 200 for {target}"
        );
        response
            .headers()
            .get(reqwest::header::CACHE_CONTROL)
            .map(|value| {
                value
                    .to_str()
                    .expect("an ascii cache-control value")
                    .to_owned()
            })
    }

    fn overlay_definition(identity: &str, enabled: bool) -> OverlayDefinition {
        OverlayDefinition {
            id: OverlayId::new(identity),
            display_name: identity.to_owned(),
            kind_id: "forge.chat".to_owned(),
            enabled,
            position: 0,
            config: OverlayConfig::new(),
            config_schema_version: 1,
            generator_version: 1,
            source_overrides: Vec::new(),
            credential: OverlayCredential::new("overlay-read-credential"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn gated_overlay_repo() -> Arc<dyn OverlayRepo> {
        let mut repo = MockOverlayRepo::new();
        repo.expect_get().returning(|id| match id.as_str() {
            "off" => Ok(Some(overlay_definition("off", false))),
            "on" => Ok(Some(overlay_definition("on", true))),
            "boom" => Err(StorageError::Connection {
                reason: "overlay store offline".to_owned(),
            }),
            _ => Ok(None),
        });
        Arc::new(repo)
    }

    async fn gated_overlay_root(base: &std::path::Path) -> std::path::PathBuf {
        let root = make_root(base).await;
        for identity in ["off", "on", "boom", "stranger"] {
            write_at(
                root.join(identity).join("index.html"),
                &format!("<p>{identity}</p>"),
            )
            .await;
        }
        write_at(root.join("off").join("asset.js"), "console.log('off')").await;
        write_at(
            root.join("forge-shared").join("runtime-v1.js"),
            "export const runtime = 1;",
        )
        .await;
        root
    }

    const OVERLAY_PAGE_PATHS: &[&str] = &[
        "alerts/",
        "alerts/index.html",
        "alerts/config.json",
        "alerts/overlay.css",
        "alerts/media/chime.ogg",
        "forge-shared/runtime-v1.js",
        "loose.html",
    ];

    async fn overlay_page_root(base: &std::path::Path) -> std::path::PathBuf {
        let root = make_root(base).await;
        write_at(root.join("alerts").join("index.html"), "<p>entry</p>").await;
        write_at(
            root.join("alerts").join("config.json"),
            "{\"credential\":\"c\"}",
        )
        .await;
        write_at(root.join("alerts").join("overlay.css"), "body{}").await;
        write_at(root.join("alerts").join("media").join("chime.ogg"), "ogg").await;
        write_at(
            root.join("forge-shared").join("runtime-v1.js"),
            "export const runtime = 1;",
        )
        .await;
        write_at(root.join("loose.html"), "<p>loose</p>").await;
        root
    }

    fn referrer_policy(response: &reqwest::Response) -> Option<String> {
        response
            .headers()
            .get(reqwest::header::REFERRER_POLICY)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    }

    mod files {
        use super::*;

        #[tokio::test]
        async fn serves_existing_file_typed() {
            let dir = tempfile::tempdir().expect("tempdir");
            tokio::fs::write(dir.path().join("alerts.html"), b"<h1>Alert</h1>")
                .await
                .expect("write");

            let (handle, addr) = make_overlay_server(
                dir.path().to_path_buf(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let resp = reqwest::get(format!("http://{}/overlays/fgo_fixture/alerts.html", addr))
                .await
                .expect("request");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            let ct = resp.headers().get("content-type").expect("content-type");
            assert!(ct.to_str().unwrap().contains("text/html"));
            let body = resp.bytes().await.expect("body");
            assert_eq!(&body[..], b"<h1>Alert</h1>");

            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        const GENERATED_IDENTITY: &str = "sub-alert-1";
        #[cfg(unix)]
        const GENERATED_CLIP_IDENTITY: &str =
            "sha256-1fe5a351bf0314c8a1840b023fd1e4cab3f0f123468940c241bd7bf20e989ab8";

        #[cfg(unix)]
        struct Generated {
            _dir: tempfile::TempDir,
            root: std::path::PathBuf,
            overlay: std::path::PathBuf,
            shared: std::path::PathBuf,
        }

        #[cfg(unix)]
        fn materialized_overlay() -> Generated {
            let dir = tempfile::tempdir().expect("tempdir");
            let root = dir.path().join("overlays");
            let mut kinds = forge_overlay::OverlayKindRegistry::new();
            forge_overlay::register_builtin_kinds(&mut kinds).expect("the builtin kinds register");
            let shared = forge_overlay::ensure_shared_directory(&root).expect("shared directory");
            let clip = forge_overlay::ResolvedMedia::new(
                forge_overlay::config::SOUND,
                GENERATED_CLIP_IDENTITY,
                "wav",
                b"RIFF\x04\x00\x00\x00WAVE".to_vec(),
            )
            .expect("a content id is a safe token");
            let report = forge_overlay::materialize_overlay(
                &root,
                &forge_overlay::OverlayInstance {
                    id: GENERATED_IDENTITY.to_owned(),
                    display_name: "Sub alert".to_owned(),
                    kind_id: "overlay.alert".to_owned(),
                    config: forge_overlay::OverlayConfig::new(),
                    source_overrides: Vec::new().into_iter().collect(),
                    credential: None,
                    media: forge_overlay::OverlayMedia {
                        resolved: vec![clip],
                        issues: Vec::new(),
                    },
                    sample: forge_overlay::SampleContext::neutral(),
                },
                &kinds,
            )
            .expect("materialize");
            Generated {
                root: root.canonicalize().expect("canonical root"),
                overlay: report.directory,
                shared,
                _dir: dir,
            }
        }

        #[cfg(unix)]
        #[derive(Clone, Copy)]
        enum GeneratedFile {
            Markup,
            Style,
            Behavior,
            Config,
            Sample,
            Media,
            Runtime,
            Motion,
        }

        #[cfg(unix)]
        #[rstest]
        #[case::markup(GeneratedFile::Markup)]
        #[case::style(GeneratedFile::Style)]
        #[case::behavior(GeneratedFile::Behavior)]
        #[case::config(GeneratedFile::Config)]
        #[case::sample(GeneratedFile::Sample)]
        #[case::media(GeneratedFile::Media)]
        #[case::runtime(GeneratedFile::Runtime)]
        #[case::motion(GeneratedFile::Motion)]
        #[tokio::test]
        async fn serves_owner_only_generated_file_whole(#[case] which: GeneratedFile) {
            let generated = materialized_overlay();
            let file = match which {
                GeneratedFile::Markup => generated.overlay.join(forge_overlay::MARKUP_FILE),
                GeneratedFile::Style => generated.overlay.join(forge_overlay::STYLE_FILE),
                GeneratedFile::Behavior => generated.overlay.join(forge_overlay::BEHAVIOR_FILE),
                GeneratedFile::Config => generated.overlay.join(forge_overlay::CONFIG_FILE),
                GeneratedFile::Sample => generated.overlay.join(forge_overlay::SAMPLE_FILE),
                GeneratedFile::Media => generated
                    .overlay
                    .join(forge_overlay::GENERATED_MEDIA_DIRECTORY)
                    .join(format!("{GENERATED_CLIP_IDENTITY}.wav")),
                GeneratedFile::Runtime => generated.shared.join(forge_overlay::RUNTIME_ASSET),
                GeneratedFile::Motion => generated.shared.join(forge_overlay::MOTION_ASSET),
            };
            let relative = file
                .strip_prefix(&generated.root)
                .expect("under the root")
                .display()
                .to_string();
            let (handle, addr) = make_overlay_server(
                generated.root.clone(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let resp = reqwest::get(format!("http://{addr}/overlays/fgo_fixture/{relative}"))
                .await
                .expect("request");

            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(
                resp.bytes().await.expect("body")[..],
                std::fs::read(&file).expect("the file reads back")[..]
            );
            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn serves_owner_only_generated_page() {
            let generated = materialized_overlay();
            let (handle, addr) = make_overlay_server(
                generated.root.clone(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let page = reqwest::get(format!(
                "http://{addr}/overlays/fgo_fixture/{GENERATED_IDENTITY}/"
            ))
            .await
            .expect("request");

            assert_eq!(page.status(), reqwest::StatusCode::OK);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn ignores_query_string() {
            let dir = tempfile::tempdir().expect("tempdir");
            tokio::fs::write(dir.path().join("wave.gif"), b"GIF89a")
                .await
                .expect("write");

            let (handle, addr) = make_overlay_server(
                dir.path().to_path_buf(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let resp = reqwest::get(format!(
                "http://{addr}/overlays/fgo_fixture/wave.gif?play=3"
            ))
            .await
            .expect("request");
            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            assert_eq!(&resp.bytes().await.expect("body")[..], b"GIF89a");

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn missing_file_not_found() {
            let dir = tempfile::tempdir().expect("tempdir");

            let (handle, addr) = make_overlay_server(
                dir.path().to_path_buf(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let resp = reqwest::get(format!("http://{}/overlays/fgo_fixture/nope.html", addr))
                .await
                .expect("request");
            assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn serves_unknown_extension_as_octet_stream() {
            let dir = qa_tempdir();
            let root = make_root(dir.path()).await;
            write_at(root.join("blob.unknownext"), "opaque").await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let resp = reqwest::get(format!(
                "http://{addr}/overlays/fgo_fixture/blob.unknownext"
            ))
            .await
            .expect("request");

            assert_eq!(
                (
                    resp.status(),
                    resp.headers()
                        .get("content-type")
                        .and_then(|value| value.to_str().ok())
                ),
                (reqwest::StatusCode::OK, Some("application/octet-stream"))
            );
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn streams_large_file_under_exact_length() {
            const LARGE_FILE_BYTES: usize = 100 * 1024 + 7;
            let dir = qa_tempdir();
            let root = make_root(dir.path()).await;
            let content: Vec<u8> = (0..LARGE_FILE_BYTES)
                .map(|n| u8::try_from(n % 251).expect("below 251"))
                .collect();
            tokio::fs::write(root.join("clip.wav"), &content)
                .await
                .expect("write");

            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let response = reqwest::get(format!("http://{addr}/overlays/fgo_fixture/clip.wav"))
                .await
                .expect("request");
            assert_eq!(
                header_text(response.headers(), reqwest::header::CONTENT_LENGTH),
                LARGE_FILE_BYTES.to_string()
            );
            let body = response.bytes().await.expect("body");
            assert!(
                body[..] == content[..],
                "the streamed body differs from the file"
            );

            handle.stop().await.expect("stop");
        }
    }

    mod sandbox {
        use super::*;

        #[rstest]
        #[case::lower_hex("/overlays/fgo_fixture/%2e%2e%2fsecret.html")]
        #[case::encoded_slash("/overlays/fgo_fixture/..%2fsecret.html")]
        #[case::upper_hex("/overlays/fgo_fixture/%2E%2E%2Fsecret.html")]
        #[case::nested("/overlays/fgo_fixture/sub%2f%2e%2e%2f%2e%2e%2fsecret.html")]
        #[case::half_encoded_dots("/overlays/fgo_fixture/.%2e%2fsecret.html")]
        #[tokio::test]
        async fn refuses_encoded_traversal(#[case] target: &str) {
            let dir = qa_tempdir();
            let (root, _) = root_with_outside_decoy(dir.path()).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, body) = raw_get(addr, target, "").await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains(ESCAPE_MARKER));
            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[case::encoded(true)]
        #[case::raw(false)]
        #[tokio::test]
        async fn refuses_absolute_path(#[case] encoded: bool) {
            let dir = qa_tempdir();
            let (root, _) = root_with_outside_decoy(dir.path()).await;
            let outside = dir.path().join("secret.html");
            let absolute = outside.to_str().expect("utf8 path");
            let requested = if encoded {
                absolute.replace('/', "%2F")
            } else {
                absolute.to_owned()
            };
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, body) =
                raw_get(addr, &format!("/overlays/fgo_fixture/{requested}"), "").await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains(ESCAPE_MARKER));
            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn refuses_escaping_symlink() {
            let dir = qa_tempdir();
            let (root, decoy) = root_with_outside_decoy(dir.path()).await;
            std::os::unix::fs::symlink(dir.path().join(decoy), root.join("link.html"))
                .expect("symlink");

            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, body) = raw_get(addr, "/overlays/fgo_fixture/link.html", "").await;
            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains(ESCAPE_MARKER));

            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn follows_inner_symlink() {
            let dir = qa_tempdir();
            let root = dir.path().join("root");
            tokio::fs::create_dir(&root).await.expect("create root");
            tokio::fs::write(root.join("real.html"), b"<p>inside</p>")
                .await
                .expect("write");
            std::os::unix::fs::symlink("real.html", root.join("alias.html")).expect("symlink");

            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, body) = raw_get(addr, "/overlays/fgo_fixture/alias.html", "").await;
            assert_eq!(status, reqwest::StatusCode::OK);
            assert!(body.contains("<p>inside</p>"));

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn hidden_file_not_found() {
            let dir = tempfile::tempdir().expect("tempdir");
            tokio::fs::write(dir.path().join(".secret"), b"hidden")
                .await
                .expect("write");

            let (handle, addr) = make_overlay_server(
                dir.path().to_path_buf(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let resp = reqwest::get(format!("http://{}/overlays/fgo_fixture/.secret", addr))
                .await
                .expect("request");
            assert_eq!(resp.status(), reqwest::StatusCode::NOT_FOUND);

            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn refuses_backslash_shaped_path() {
            let dir = qa_tempdir();
            let root = make_root(dir.path()).await;
            write_at(root.join("a\\b.html"), ESCAPE_MARKER).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, body) = raw_get(addr, "/overlays/fgo_fixture/a%5Cb.html", "").await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains(ESCAPE_MARKER));
            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[case::plain("../secret.html")]
        #[case::through_overlay("alerts/../../secret.html")]
        #[case::encoded_dots("%2e%2e/secret.html")]
        #[case::encoded_slash("..%2fsecret.html")]
        #[case::mixed("%2e%2e%2f..%2fsecret.html")]
        #[tokio::test]
        async fn refuses_traversal_after_token(#[case] tail: &str) {
            let dir = qa_tempdir();
            let (root, _) = root_with_outside_decoy(dir.path()).await;
            write_at(root.join("alerts").join("index.html"), "<p>entry</p>").await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, response) = raw_get(
                addr,
                &format!("/overlays/{FIXTURE_OVERLAY_TOKEN}/{tail}"),
                "",
            )
            .await;

            assert_ne!(status, reqwest::StatusCode::OK);
            assert!(!response.contains(ESCAPE_MARKER));
            handle.stop().await.expect("stop");
        }
    }

    mod cors {
        use super::*;

        #[rstest]
        #[case::any_origin_wildcard(true, ANY_ORIGIN_WILDCARD.to_owned())]
        #[case::bind_authority_fallback(false, format!("http://{FIXTURE_BIND_ADDR}"))]
        #[tokio::test]
        async fn allow_origin_follows_any_origin_setting(
            #[case] any_origin: bool,
            #[case] expected: String,
        ) {
            let (_, headers) = overlay_response_headers(any_origin, |_| None).await;

            assert_eq!(allowed_origin(&headers), expected);
        }

        #[tokio::test]
        async fn echoes_accepted_origin() {
            let (addr, headers) =
                overlay_response_headers(false, |addr| Some(format!("http://{addr}"))).await;

            assert_eq!(allowed_origin(&headers), format!("http://{addr}"));
        }

        #[tokio::test]
        async fn withholds_rejected_origin() {
            let (_, headers) =
                overlay_response_headers(false, |_| Some(FOREIGN_ORIGIN.to_owned())).await;

            assert_eq!(
                allowed_origin(&headers),
                format!("http://{FIXTURE_BIND_ADDR}")
            );
        }

        #[rstest]
        #[case::any_origin(true)]
        #[case::allowlist(false)]
        #[tokio::test]
        async fn varies_on_origin(#[case] any_origin: bool) {
            let (_, headers) = overlay_response_headers(any_origin, |_| None).await;

            assert!(
                header_text(&headers, reqwest::header::VARY)
                    .eq_ignore_ascii_case(reqwest::header::ORIGIN.as_str())
            );
        }

        #[tokio::test]
        async fn config_json_skips_wildcard() {
            let dir = qa_tempdir();
            let root = make_root(dir.path()).await;
            write_at(root.join("alerts").join(forge_overlay::CONFIG_FILE), "{}").await;
            write_at(root.join("alerts").join(WIDGET_FILE), "console.log('hi')").await;

            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let mut granted = Vec::new();
            for file in [forge_overlay::CONFIG_FILE, WIDGET_FILE] {
                let response = reqwest::Client::new()
                    .get(format!("http://{addr}/overlays/fgo_fixture/alerts/{file}"))
                    .header(reqwest::header::ORIGIN, FOREIGN_ORIGIN)
                    .send()
                    .await
                    .expect("request");
                assert_eq!(response.status(), reqwest::StatusCode::OK, "{file}");
                granted.push(allowed_origin(response.headers()));
            }

            assert_eq!(
                granted,
                [
                    format!("http://{FIXTURE_BIND_ADDR}"),
                    ANY_ORIGIN_WILDCARD.to_owned()
                ]
            );
            handle.stop().await.expect("stop");
        }
    }

    mod index {
        use super::*;

        #[rstest]
        #[case::trailing_slash("/overlays/fgo_fixture/alerts/")]
        #[case::bare("/overlays/fgo_fixture/alerts")]
        #[tokio::test]
        async fn serves_index_document_as_html(#[case] target: &str) {
            let dir = qa_tempdir();
            let root = make_root(dir.path()).await;
            write_at(root.join("alerts").join("index.html"), "<h1>Entry</h1>").await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let resp = reqwest::get(format!("http://{addr}{target}"))
                .await
                .expect("request");

            assert_eq!(resp.status(), reqwest::StatusCode::OK);
            let content_type = resp
                .headers()
                .get("content-type")
                .expect("content-type")
                .to_str()
                .expect("ascii content-type")
                .to_owned();
            assert!(content_type.contains("text/html"), "{content_type}");
            assert_eq!(resp.text().await.expect("body"), "<h1>Entry</h1>");
            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[case::bare_slash("/overlays/fgo_fixture/bare/")]
        #[case::bare("/overlays/fgo_fixture/bare")]
        #[case::shadowed_slash("/overlays/fgo_fixture/shadowed/")]
        #[case::shadowed("/overlays/fgo_fixture/shadowed")]
        #[tokio::test]
        async fn not_found_without_index_document(#[case] target: &str) {
            let dir = qa_tempdir();
            let root = make_root(dir.path()).await;
            tokio::fs::create_dir(root.join("bare"))
                .await
                .expect("create bare");
            tokio::fs::create_dir_all(root.join("shadowed").join("index.html"))
                .await
                .expect("create shadowed");
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, _) = get_status_and_body(addr, target).await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        #[rstest]
        #[case::trailing_slash("/overlays/fgo_fixture/alerts/")]
        #[case::bare("/overlays/fgo_fixture/alerts")]
        #[tokio::test]
        async fn refuses_index_symlinked_outside_root(#[case] target: &str) {
            let dir = qa_tempdir();
            let (root, decoy) = root_with_outside_decoy(dir.path()).await;
            tokio::fs::create_dir(root.join("alerts"))
                .await
                .expect("create overlay dir");
            std::os::unix::fs::symlink(
                dir.path().join(decoy),
                root.join("alerts").join("index.html"),
            )
            .expect("symlink");
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let (status, body) = raw_get(addr, target, "").await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains(ESCAPE_MARKER));
            handle.stop().await.expect("stop");
        }
    }

    mod cache {
        use super::*;

        #[rstest]
        #[case::directory("alerts".to_owned())]
        #[case::directory_slash("alerts/".to_owned())]
        #[case::index("alerts/index.html".to_owned())]
        #[case::config("alerts/config.json".to_owned())]
        #[case::hand_placed_media(format!("alerts/{MEDIA_FILE}"))]
        #[case::nested_generated(format!(
            "alerts/{}/nested/{MEDIA_FILE}",
            forge_overlay::GENERATED_MEDIA_DIRECTORY
        ))]
        #[case::lookalike_namespace(format!(
            "alerts/{}-user/{MEDIA_FILE}",
            forge_overlay::GENERATED_MEDIA_DIRECTORY
        ))]
        #[tokio::test]
        async fn not_immutable_outside_generated_media(#[case] path: String) {
            let dir = qa_tempdir();
            let root = media_overlay_root(dir.path()).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            let cached = cache_control_of(addr, &format!("/overlays/fgo_fixture/{path}")).await;

            assert_eq!(cached, None);
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn generated_media_cached_forever() {
            let dir = qa_tempdir();
            let root = media_overlay_root(dir.path()).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;
            let namespace = forge_overlay::GENERATED_MEDIA_DIRECTORY;

            let cached = cache_control_of(
                addr,
                &format!("/overlays/fgo_fixture/alerts/{namespace}/{MEDIA_FILE}"),
            )
            .await
            .expect("a content-named generated file carries a cache directive");

            assert!(cached.contains("public"), "{cached}");
            assert!(cached.contains("immutable"), "{cached}");
            let max_age: u64 = cached
                .split(',')
                .filter_map(|part| part.trim().strip_prefix("max-age="))
                .next()
                .expect("the directive states a max age")
                .parse()
                .expect("the max age is a number of seconds");
            assert!(max_age >= CACHEABLE_FLOOR_SECONDS, "{max_age}");
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn favicon_answers_no_content_cached_forever() {
            let dir = qa_tempdir();
            let (handle, addr) = make_overlay_server(
                dir.path().to_path_buf(),
                true,
                Arc::new(MemoryCredentials::default()),
            )
            .await;

            let response = reqwest::get(format!("http://{addr}{}", super::super::FAVICON_PATH))
                .await
                .expect("request");

            assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);
            assert_eq!(
                response.headers().get(reqwest::header::CACHE_CONTROL),
                Some(&super::super::immutable_cache_control()),
                "a browser source must not ask for the icon again"
            );
            assert!(response.bytes().await.expect("body").is_empty());

            handle.stop().await.expect("stop");
        }
    }

    mod enabled_gate {
        use super::*;

        #[rstest]
        #[case::slash("/overlays/fgo_fixture/off/")]
        #[case::bare("/overlays/fgo_fixture/off")]
        #[case::index("/overlays/fgo_fixture/off/index.html")]
        #[case::asset("/overlays/fgo_fixture/off/asset.js")]
        #[tokio::test]
        async fn disabled_overlay_not_found(#[case] target: &str) {
            let dir = qa_tempdir();
            let root = gated_overlay_root(dir.path()).await;
            let (handle, addr) = make_overlay_server_with_overlays(
                root,
                true,
                Arc::new(MemoryCredentials::default()),
                Some(gated_overlay_repo()),
            )
            .await;

            let (status, body) = get_status_and_body(addr, target).await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains("<p>off</p>"));
            handle.stop().await.expect("stop");
        }

        #[cfg(unix)]
        #[rstest]
        #[case::index("/overlays/fgo_fixture/alias/index.html")]
        #[case::asset("/overlays/fgo_fixture/alias/asset.js")]
        #[case::directory("/overlays/fgo_fixture/alias/")]
        #[tokio::test]
        async fn gates_resolved_identity(#[case] target: &str) {
            let dir = qa_tempdir();
            let root = gated_overlay_root(dir.path()).await;
            std::os::unix::fs::symlink("off", root.join("alias")).expect("symlink");
            let (handle, addr) = make_overlay_server_with_overlays(
                root,
                true,
                Arc::new(MemoryCredentials::default()),
                Some(gated_overlay_repo()),
            )
            .await;

            let (status, body) = get_status_and_body(addr, target).await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            assert!(!body.contains("<p>off</p>"));
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn store_failure_not_found() {
            let dir = qa_tempdir();
            let root = gated_overlay_root(dir.path()).await;
            let (handle, addr) = make_overlay_server_with_overlays(
                root,
                true,
                Arc::new(MemoryCredentials::default()),
                Some(gated_overlay_repo()),
            )
            .await;

            let (status, _) =
                get_status_and_body(addr, "/overlays/fgo_fixture/boom/index.html").await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[case::enabled("/overlays/fgo_fixture/on/index.html", "<p>on</p>")]
        #[case::unknown_identity("/overlays/fgo_fixture/stranger/index.html", "<p>stranger</p>")]
        #[case::shared_runtime(
            "/overlays/fgo_fixture/forge-shared/runtime-v1.js",
            "export const runtime = 1;"
        )]
        #[tokio::test]
        async fn serves_unless_store_reports_disabled(
            #[case] target: &str,
            #[case] expected_body: &str,
        ) {
            let dir = qa_tempdir();
            let root = gated_overlay_root(dir.path()).await;
            let (handle, addr) = make_overlay_server_with_overlays(
                root,
                true,
                Arc::new(MemoryCredentials::default()),
                Some(gated_overlay_repo()),
            )
            .await;

            let served = get_status_and_body(addr, target).await;

            assert_eq!(served, (reqwest::StatusCode::OK, expected_body.to_owned()));
            handle.stop().await.expect("stop");
        }
    }

    mod token_gate {
        use super::*;

        #[rstest]
        #[case::absent("")]
        #[case::wrong("fgo_wrong/")]
        #[case::truncated("fgo_fixtur/")]
        #[case::extended("fgo_fixturee/")]
        #[case::upper_case("FGO_FIXTURE/")]
        #[case::other_prefix("fg_fixture/")]
        #[case::empty_segment("/")]
        #[tokio::test]
        async fn refuses_without_exact_token(#[case] prefix: &str) {
            let dir = qa_tempdir();
            let root = overlay_page_root(dir.path()).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            for path in OVERLAY_PAGE_PATHS {
                let target = format!("http://{addr}/overlays/{prefix}{path}");
                let response = reqwest::get(&target).await.expect("request");

                assert_eq!(
                    response.status(),
                    reqwest::StatusCode::NOT_FOUND,
                    "{target}"
                );
                assert_eq!(
                    referrer_policy(&response).as_deref(),
                    Some("no-referrer"),
                    "{target}"
                );
                assert!(response.bytes().await.expect("body").is_empty(), "{target}");
            }
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn opens_page_files_under_no_referrer() {
            let dir = qa_tempdir();
            let root = overlay_page_root(dir.path()).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;

            for path in OVERLAY_PAGE_PATHS {
                let target = format!("http://{addr}/overlays/{FIXTURE_OVERLAY_TOKEN}/{path}");
                let response = reqwest::get(&target).await.expect("request");

                assert_eq!(response.status(), reqwest::StatusCode::OK, "{target}");
                assert_eq!(
                    referrer_policy(&response).as_deref(),
                    Some("no-referrer"),
                    "{target} would leak the tokenized path to third-party subresources"
                );
            }

            handle.stop().await.expect("stop");
        }

        #[rstest]
        #[tokio::test]
        async fn bare_token_serves_nothing(
            #[values(true, false)] required: bool,
            #[values("", "/")] trailing: &str,
        ) {
            let dir = qa_tempdir();
            let root = overlay_page_root(dir.path()).await;
            write_at(root.join("index.html"), "<p>root entry</p>").await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;
            handle.set_http_overlay_token_required(required);

            let served = get_status_and_body(
                addr,
                &format!("/overlays/{FIXTURE_OVERLAY_TOKEN}{trailing}"),
            )
            .await;

            assert_eq!(served, (reqwest::StatusCode::NOT_FOUND, String::new()));
            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn requirement_switch_applies_immediately() {
            let dir = qa_tempdir();
            let root = overlay_page_root(dir.path()).await;
            let (handle, addr) =
                make_overlay_server(root, true, Arc::new(MemoryCredentials::default())).await;
            let tokenless = "/overlays/alerts/config.json";
            let tokened = format!("/overlays/{FIXTURE_OVERLAY_TOKEN}/alerts/config.json");

            handle.set_http_overlay_token_required(false);
            assert_eq!(
                get_status_and_body(addr, tokenless).await.0,
                reqwest::StatusCode::OK
            );
            assert_eq!(
                get_status_and_body(addr, &tokened).await.0,
                reqwest::StatusCode::OK,
                "a copied URL must keep working while the requirement is off"
            );

            handle.set_http_overlay_token_required(true);
            assert_eq!(
                get_status_and_body(addr, tokenless).await.0,
                reqwest::StatusCode::NOT_FOUND
            );

            handle.stop().await.expect("stop");
        }

        #[tokio::test]
        async fn refusal_skips_store() {
            let dir = qa_tempdir();
            let root = overlay_page_root(dir.path()).await;
            let mut repo = MockOverlayRepo::new();
            repo.expect_get().times(0);
            let (handle, addr) = make_overlay_server_with_overlays(
                root,
                true,
                Arc::new(MemoryCredentials::default()),
                Some(Arc::new(repo)),
            )
            .await;

            let (status, _) = get_status_and_body(addr, "/overlays/fgo_wrong/alerts/").await;

            assert_eq!(status, reqwest::StatusCode::NOT_FOUND);
            handle.stop().await.expect("stop");
        }
    }

    mod logging {
        use super::*;

        #[test]
        fn never_logs_overlay_token() {
            let dir = qa_tempdir();
            let base = dir.path().to_path_buf();

            let ((), lines) = log_capture::capture_blocking(tracing::Level::TRACE, async move {
                let root = overlay_page_root(&base).await;
                let mut repo = MockOverlayRepo::new();
                repo.expect_get().returning(|_| {
                    Err(StorageError::Connection {
                        reason: "overlay store offline".to_owned(),
                    })
                });
                let (handle, addr) = make_overlay_server_with_overlays(
                    root,
                    true,
                    Arc::new(MemoryCredentials::default()),
                    Some(Arc::new(repo)),
                )
                .await;
                for target in [
                    format!("/overlays/{FIXTURE_OVERLAY_TOKEN}/alerts/"),
                    format!("/overlays/{FIXTURE_OVERLAY_TOKEN}/alerts/missing.js"),
                    format!("/overlays/{FIXTURE_OVERLAY_TOKEN}/../escape.html"),
                    "/overlays/fgo_guess/alerts/".to_owned(),
                ] {
                    raw_get(addr, &target, "").await;
                }
                handle.stop().await.expect("stop");
            });

            assert!(
                !log_capture::forge_warnings(&lines).is_empty(),
                "the store failure should have produced a warning to inspect"
            );
            for token in [FIXTURE_OVERLAY_TOKEN, "fgo_guess"] {
                assert!(
                    !lines.iter().any(|line| line.mentions(token)),
                    "a log line carries {token}"
                );
            }
        }
    }
}
