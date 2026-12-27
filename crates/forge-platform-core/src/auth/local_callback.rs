use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use forge_net::canonical_status_reason;
use forge_net::status::{BAD_REQUEST, NOT_FOUND, OK};
use forge_types::Secret;
use rand::TryRng;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{timeout, timeout_at};

use crate::error::PlatformError;

const CALLBACK_PATH: &str = "/oauth/callback";

const VERIFIER_BYTES: usize = 32;
const STATE_BYTES: usize = 32;
const READ_BUFFER: usize = 8192;
const CONNECTION_READ_TIMEOUT: Duration = Duration::from_secs(5);
const ACCEPT_LANGUAGE_HEADER: &str = "accept-language";
const UKRAINIAN_LANGUAGE: &str = "uk";

struct CallbackPageText {
    success_heading: &'static str,
    success_detail: &'static str,
    failure_heading: &'static str,
    failure_detail: &'static str,
}

const ENGLISH_PAGE: CallbackPageText = CallbackPageText {
    success_heading: "Authentication successful",
    success_detail: "You may close this tab and return to forge.",
    failure_heading: "Authentication failed",
    failure_detail: "Return to forge and try again.",
};

const UKRAINIAN_PAGE: CallbackPageText = CallbackPageText {
    success_heading: "Вхід виконано",
    success_detail: "Цю вкладку можна закрити й повернутися до forge.",
    failure_heading: "Не вдалося увійти",
    failure_detail: "Поверніться до forge і спробуйте ще раз.",
};

pub(crate) struct LocalCallbackDriver {
    listener: TcpListener,
    state: String,
    code_verifier: Secret,
    code_challenge: String,
    redirect_uri: String,
}

#[derive(Debug, Clone)]
pub(crate) struct CallbackCode {
    pub code: Secret,
}

impl LocalCallbackDriver {
    pub(crate) async fn bind(preferred_port: Option<u16>) -> Result<Self, PlatformError> {
        let listener =
            match preferred_port {
                Some(port) => TcpListener::bind(("127.0.0.1", port))
                    .await
                    .map_err(|e| match e.kind() {
                        std::io::ErrorKind::AddrInUse => PlatformError::LoopbackPortInUse { port },
                        _ => PlatformError::Io(e),
                    })?,
                None => TcpListener::bind("127.0.0.1:0").await?,
            };
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}{CALLBACK_PATH}");

        let code_verifier = random_url_safe(VERIFIER_BYTES);
        let code_challenge = challenge_from_verifier(&code_verifier);
        let state = random_url_safe(STATE_BYTES);

        Ok(Self {
            listener,
            state,
            code_verifier: Secret::new(code_verifier),
            code_challenge,
            redirect_uri,
        })
    }

    pub(crate) fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    pub(crate) fn state(&self) -> &str {
        &self.state
    }

    pub(crate) fn code_challenge(&self) -> &str {
        &self.code_challenge
    }

    pub(crate) fn code_verifier(&self) -> &Secret {
        &self.code_verifier
    }

    pub(crate) async fn await_callback(self, dur: Duration) -> Result<CallbackCode, PlatformError> {
        let deadline = tokio::time::Instant::now() + dur;
        timeout_at(deadline, self.serve_until_callback())
            .await
            .map_err(|_| PlatformError::Auth {
                reason: "callback timeout".into(),
            })?
    }

    async fn serve_until_callback(&self) -> Result<CallbackCode, PlatformError> {
        loop {
            let (mut socket, _peer) = self.listener.accept().await?;
            let request = match timeout(CONNECTION_READ_TIMEOUT, read_request(&mut socket)).await {
                Ok(Ok(request)) => request,
                Ok(Err(error)) => {
                    tracing::debug!(%error, "callback connection ignored");
                    continue;
                }
                Err(_) => {
                    tracing::debug!(
                        "callback connection ignored: no request before the read deadline"
                    );
                    continue;
                }
            };
            if !targets_callback_path(&request) {
                if let Err(error) = write_response(&mut socket, NOT_FOUND, "").await {
                    tracing::debug!(%error, "not-found response could not be written");
                }
                continue;
            }
            let result = process_request(&request, &self.state);
            let ends_wait = result.is_ok() || carries_state(&request, &self.state);
            let text = page_text(&request);
            let (status, body) = match &result {
                Ok(_) => (OK, callback_page(text.success_heading, text.success_detail)),
                Err(_) => (
                    BAD_REQUEST,
                    callback_page(text.failure_heading, text.failure_detail),
                ),
            };
            if let Err(error) = write_response(&mut socket, status, &body).await {
                tracing::debug!(%error, "callback response could not be written to the browser");
            }
            if !ends_wait {
                tracing::debug!("callback request without the expected state ignored");
                continue;
            }
            return result.map(|code| CallbackCode {
                code: Secret::new(code),
            });
        }
    }
}

fn targets_callback_path(request: &str) -> bool {
    request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .is_some_and(|target| target.split('?').next() == Some(CALLBACK_PATH))
}

fn page_text(request: &str) -> &'static CallbackPageText {
    let preferred_language = request
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(ACCEPT_LANGUAGE_HEADER))
        .and_then(|(_, value)| value.split([',', ';', '-']).next())
        .map(str::trim);
    if preferred_language.is_some_and(|tag| tag.eq_ignore_ascii_case(UKRAINIAN_LANGUAGE)) {
        &UKRAINIAN_PAGE
    } else {
        &ENGLISH_PAGE
    }
}

fn callback_page(heading: &str, detail: &str) -> String {
    let heading = escape_html(heading);
    let detail = escape_html(detail);
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>forge</title></head><body style=\"font-family:system-ui;text-align:center;padding:3rem\"><h2>{heading}</h2><p>{detail}</p></body></html>"
    )
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

async fn read_request(socket: &mut TcpStream) -> Result<String, PlatformError> {
    let mut buf = [0u8; READ_BUFFER];
    let n = socket.read(&mut buf).await?;
    std::str::from_utf8(&buf[..n])
        .map(str::to_owned)
        .map_err(|_| PlatformError::Auth {
            reason: "callback request was not valid UTF-8".into(),
        })
}

struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

fn parse_callback(request: &str) -> Result<CallbackParams, PlatformError> {
    let request_line = request.lines().next().ok_or_else(|| PlatformError::Auth {
        reason: "empty callback request".into(),
    })?;
    let path_query = request_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| PlatformError::Auth {
            reason: "missing path in callback request".into(),
        })?;

    let (path, query) = path_query
        .split_once('?')
        .ok_or_else(|| PlatformError::Auth {
            reason: "callback request missing query string".into(),
        })?;
    if path != CALLBACK_PATH {
        return Err(PlatformError::Auth {
            reason: format!("unexpected callback path: {path}"),
        });
    }

    let mut params = CallbackParams {
        code: None,
        state: None,
        error: None,
    };
    for pair in query.split('&') {
        let Some((key, raw_value)) = pair.split_once('=') else {
            continue;
        };
        let value = percent_decode(raw_value);
        match key {
            "code" => params.code = Some(value),
            "state" => params.state = Some(value),
            "error" => params.error = Some(value),
            _ => {}
        }
    }
    Ok(params)
}

fn carries_state(request: &str, expected_state: &str) -> bool {
    parse_callback(request).is_ok_and(|params| params.state.as_deref() == Some(expected_state))
}

fn process_request(request: &str, expected_state: &str) -> Result<String, PlatformError> {
    let params = parse_callback(request)?;

    let returned_state = params.state.ok_or_else(|| PlatformError::Auth {
        reason: "state parameter missing from callback".into(),
    })?;
    if returned_state != expected_state {
        return Err(PlatformError::Auth {
            reason: "state mismatch (possible CSRF)".into(),
        });
    }

    if let Some(err) = params.error {
        return Err(PlatformError::Auth {
            reason: format!("authorization denied: {err}"),
        });
    }

    params.code.ok_or_else(|| PlatformError::Auth {
        reason: "code parameter missing from callback".into(),
    })
}

async fn write_response(
    socket: &mut TcpStream,
    status: u16,
    body: &str,
) -> Result<(), PlatformError> {
    let reason = canonical_status_reason(status).unwrap_or_default();
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(response.as_bytes()).await?;
    socket.flush().await?;
    Ok(())
}

fn random_url_safe(byte_count: usize) -> String {
    let mut bytes = vec![0u8; byte_count];
    match rand::rng().try_fill_bytes(&mut bytes) {
        Ok(()) => {}
        Err(never) => match never {},
    }
    URL_SAFE_NO_PAD.encode(&bytes)
}

fn challenge_from_verifier(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                match (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                    (Some(h), Some(l)) => {
                        out.push((h << 4) | l);
                        i += 3;
                    }
                    _ => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const HANG_GUARD: Duration = Duration::from_secs(30);
    const FRESH_PORT_ATTEMPTS: usize = 16;

    fn port_of(driver: &LocalCallbackDriver) -> u16 {
        driver.listener.local_addr().unwrap().port()
    }

    async fn released_ephemeral_port() -> u16 {
        let probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        port
    }

    async fn send(port: u16, raw: &[u8]) -> String {
        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        socket.write_all(raw).await.unwrap();
        let mut response = Vec::new();
        socket.read_to_end(&mut response).await.unwrap_or_default();
        String::from_utf8_lossy(&response).into_owned()
    }

    fn callback_request(query: &str) -> Vec<u8> {
        format!("GET /oauth/callback?{query} HTTP/1.1\r\n\r\n").into_bytes()
    }

    async fn browser_visit(query_without_state: &str) -> (String, String) {
        let driver = LocalCallbackDriver::bind(None).await.unwrap();
        let state = driver.state().to_owned();
        let port = port_of(&driver);
        let callback = tokio::spawn(driver.await_callback(HANG_GUARD));

        let mut socket = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!(
            "GET {CALLBACK_PATH}?{query_without_state}&state={state} HTTP/1.1\r\nConnection: close\r\n\r\n"
        );
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).await.unwrap();
        callback.await.unwrap().ok();

        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        (head.to_owned(), body.to_owned())
    }

    mod challenge {
        use super::*;

        #[test]
        fn matches_rfc7636_test_vector() {
            let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
            let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
            assert_eq!(challenge_from_verifier(verifier), expected);
        }
    }

    mod percent_decode {
        use super::*;

        #[rstest]
        #[case::plus_as_space("hello+world", "hello world")]
        #[case::hex_escape("a%3Db", "a=b")]
        #[case::escaped_percent_decodes_once("%2520", "%20")]
        #[case::plain_text("plain", "plain")]
        #[case::non_hex_escape("%ZZ", "%ZZ")]
        #[case::lone_percent("%", "%")]
        fn decodes_query_value(#[case] raw: &str, #[case] expected: &str) {
            assert_eq!(super::super::percent_decode(raw), expected);
        }
    }

    mod hex_digit {
        use super::*;

        #[rstest]
        #[case::lowest_digit(b'0', Some(0))]
        #[case::highest_digit(b'9', Some(9))]
        #[case::lowercase_letter(b'a', Some(10))]
        #[case::uppercase_letter(b'F', Some(15))]
        #[case::letter_past_f(b'g', None)]
        fn reads_hex_value(#[case] byte: u8, #[case] expected: Option<u8>) {
            assert_eq!(super::super::hex_digit(byte), expected);
        }
    }

    mod process_request {
        use super::*;

        #[rstest]
        #[case::plain_code(
            "GET /oauth/callback?code=abc123&state=xyz HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            "abc123"
        )]
        #[case::percent_encoded_code(
            "GET /oauth/callback?code=ab%2Fcd&state=xyz HTTP/1.1\r\n\r\n",
            "ab/cd"
        )]
        fn returns_decoded_code(#[case] request: &str, #[case] expected: &str) {
            let code = super::super::process_request(request, "xyz").unwrap();
            assert_eq!(code, expected);
        }

        #[rstest]
        #[case::state_mismatch(
            "GET /oauth/callback?code=abc&state=wrong HTTP/1.1\r\n\r\n",
            "expected",
            "state mismatch"
        )]
        #[case::user_denial(
            "GET /oauth/callback?error=access_denied&state=xyz HTTP/1.1\r\n\r\n",
            "xyz",
            "access_denied"
        )]
        #[case::missing_state(
            "GET /oauth/callback?code=abc HTTP/1.1\r\n\r\n",
            "xyz",
            "state parameter missing"
        )]
        #[case::missing_code(
            "GET /oauth/callback?state=xyz HTTP/1.1\r\n\r\n",
            "xyz",
            "code parameter missing"
        )]
        #[case::wrong_path(
            "GET /not/the/callback?code=abc&state=xyz HTTP/1.1\r\n\r\n",
            "xyz",
            "unexpected callback path"
        )]
        fn refuses_invalid_callback_with_reason(
            #[case] request: &str,
            #[case] expected_state: &str,
            #[case] reason_text: &str,
        ) {
            let err = super::super::process_request(request, expected_state).unwrap_err();
            assert!(
                matches!(err, PlatformError::Auth { ref reason } if reason.contains(reason_text)),
                "{err:?}"
            );
        }
    }

    mod bind {
        use super::*;

        #[tokio::test]
        async fn generates_fresh_state_per_bind() {
            let a = LocalCallbackDriver::bind(None).await.unwrap();
            let b = LocalCallbackDriver::bind(None).await.unwrap();
            assert_ne!(a.state(), b.state());
        }

        #[tokio::test]
        async fn generates_fresh_verifier_per_bind() {
            let a = LocalCallbackDriver::bind(None).await.unwrap();
            let b = LocalCallbackDriver::bind(None).await.unwrap();
            assert_ne!(a.code_verifier(), b.code_verifier());
        }

        #[tokio::test]
        async fn derives_challenge_from_its_verifier() {
            let d = LocalCallbackDriver::bind(None).await.unwrap();
            assert_eq!(
                challenge_from_verifier(d.code_verifier().expose()),
                d.code_challenge()
            );
        }

        #[rstest]
        #[case::state(|d: &LocalCallbackDriver| d.state().len())]
        #[case::code_verifier(|d: &LocalCallbackDriver| d.code_verifier().expose().len())]
        #[case::code_challenge(|d: &LocalCallbackDriver| d.code_challenge().len())]
        #[tokio::test]
        async fn issues_value_of_rfc7636_length(
            #[case] length_of: fn(&LocalCallbackDriver) -> usize,
        ) {
            let d = LocalCallbackDriver::bind(None).await.unwrap();
            assert_eq!(length_of(&d), 43);
        }

        #[tokio::test]
        async fn redirect_uri_points_at_loopback_callback_path() {
            let d = LocalCallbackDriver::bind(None).await.unwrap();
            assert!(d.redirect_uri().starts_with("http://127.0.0.1:"));
            assert!(d.redirect_uri().ends_with(CALLBACK_PATH));
        }

        #[tokio::test]
        async fn preferred_port_appears_in_redirect_uri() {
            let mut bound = None;
            for _ in 0..FRESH_PORT_ATTEMPTS {
                let port = released_ephemeral_port().await;
                match LocalCallbackDriver::bind(Some(port)).await {
                    Err(PlatformError::LoopbackPortInUse { .. }) => {}
                    outcome => {
                        bound = Some((port, outcome.unwrap()));
                        break;
                    }
                }
            }
            assert!(
                bound.is_some(),
                "no free port obtained after {FRESH_PORT_ATTEMPTS} attempts"
            );
            let (port, d) = bound.unwrap();
            let uri = reqwest::Url::parse(d.redirect_uri()).unwrap();
            assert_eq!(uri.port(), Some(port));
        }

        #[tokio::test]
        async fn held_port_is_refused_as_loopback_port_in_use() {
            let holder = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = holder.local_addr().unwrap().port();

            let err = LocalCallbackDriver::bind(Some(port)).await.err();

            assert!(
                matches!(err, Some(PlatformError::LoopbackPortInUse { port: p }) if p == port),
                "{err:?}"
            );
        }

        #[tokio::test]
        async fn held_port_refusal_text_names_port() {
            let holder = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = holder.local_addr().unwrap().port();

            let err = LocalCallbackDriver::bind(Some(port))
                .await
                .err()
                .expect("binding a port held by a live listener must fail");

            assert!(err.to_string().contains(&port.to_string()), "{err}");
        }
    }

    mod await_callback {
        use super::*;

        #[tokio::test]
        async fn times_out_with_auth_error_when_no_connection_arrives() {
            let driver = LocalCallbackDriver::bind(None).await.unwrap();

            let result = driver.await_callback(Duration::from_millis(20)).await;

            assert!(
                matches!(result, Err(PlatformError::Auth { ref reason }) if reason == "callback timeout"),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn silent_connection_cannot_outlast_overall_timeout() {
            let driver = LocalCallbackDriver::bind(None).await.unwrap();
            let _silent = TcpStream::connect(("127.0.0.1", port_of(&driver)))
                .await
                .unwrap();

            let result = driver.await_callback(Duration::from_millis(50)).await;

            assert!(
                matches!(result, Err(PlatformError::Auth { ref reason }) if reason == "callback timeout"),
                "{result:?}"
            );
        }

        #[tokio::test]
        async fn garbage_connection_does_not_block_real_callback() {
            let driver = LocalCallbackDriver::bind(None).await.unwrap();
            let port = port_of(&driver);
            let state = driver.state().to_owned();
            let waiting = tokio::spawn(driver.await_callback(HANG_GUARD));

            let mut stray = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            stray.write_all(&[0xff, 0xfe, 0xfd]).await.unwrap();
            drop(stray);
            let response = send(port, &callback_request(&format!("code=real&state={state}"))).await;

            let code = waiting.await.unwrap().unwrap();
            assert_eq!(code.code.expose(), "real");
            assert!(response.starts_with("HTTP/1.1 200 OK"), "{response}");
        }

        #[tokio::test]
        async fn other_path_gets_404_without_consuming_callback() {
            let driver = LocalCallbackDriver::bind(None).await.unwrap();
            let port = port_of(&driver);
            let state = driver.state().to_owned();
            let waiting = tokio::spawn(driver.await_callback(HANG_GUARD));

            let probe = send(
                port,
                format!("GET /favicon.ico?code=x&state={state} HTTP/1.1\r\n\r\n").as_bytes(),
            )
            .await;
            let real = send(port, &callback_request(&format!("code=real&state={state}"))).await;

            let code = waiting.await.unwrap().unwrap();
            assert!(probe.starts_with("HTTP/1.1 404 Not Found"), "{probe}");
            assert!(real.starts_with("HTTP/1.1 200 OK"), "{real}");
            assert_eq!(code.code.expose(), "real");
        }

        #[rstest]
        #[case::forged_state("code=forged&state=forged")]
        #[case::code_without_state("code=forged")]
        #[case::error_without_state("error=x")]
        #[case::error_with_forged_state("error=x&state=forged")]
        #[tokio::test]
        async fn forged_callback_gets_400_without_consuming_callback(#[case] forged_query: &str) {
            let driver = LocalCallbackDriver::bind(None).await.unwrap();
            let port = port_of(&driver);
            let state = driver.state().to_owned();
            let waiting = tokio::spawn(driver.await_callback(HANG_GUARD));

            let forged = send(port, &callback_request(forged_query)).await;
            let real = send(port, &callback_request(&format!("code=real&state={state}"))).await;

            let result = waiting.await.unwrap();
            assert!(forged.starts_with("HTTP/1.1 400 Bad Request"), "{forged}");
            assert!(real.starts_with("HTTP/1.1 200 OK"), "{real}");
            assert!(
                matches!(result, Ok(ref code) if code.code.expose() == "real"),
                "{result:?}"
            );
        }

        #[rstest]
        #[case::denied("error=access_denied", "authorization denied: access_denied")]
        #[case::missing_code("", "code parameter missing")]
        #[tokio::test]
        async fn codeless_callback_ends_wait_with_its_reason(
            #[case] query_without_state: &str,
            #[case] reason_text: &str,
        ) {
            let driver = LocalCallbackDriver::bind(None).await.unwrap();
            let port = port_of(&driver);
            let state = driver.state().to_owned();
            let waiting = tokio::spawn(driver.await_callback(HANG_GUARD));

            let response = send(
                port,
                &callback_request(&format!("{query_without_state}&state={state}")),
            )
            .await;

            let result = waiting.await.unwrap();
            assert!(
                response.starts_with("HTTP/1.1 400 Bad Request"),
                "{response}"
            );
            assert!(
                matches!(result, Err(PlatformError::Auth { ref reason }) if reason.contains(reason_text)),
                "{result:?}"
            );
        }
    }

    mod callback_page {
        use super::*;

        #[test]
        fn escape_html_neutralizes_every_markup_significant_character() {
            assert_eq!(
                escape_html("<a href=\"x\">&</a>"),
                "&lt;a href=&quot;x&quot;&gt;&amp;&lt;/a&gt;"
            );
        }

        #[test]
        fn escapes_heading() {
            let page = callback_page("<b>h</b>", "d");

            assert!(page.contains("<h2>&lt;b&gt;h&lt;/b&gt;</h2>"), "{page}");
        }

        #[test]
        fn escapes_detail() {
            let page = callback_page("h", "<i>d</i>");

            assert!(page.contains("<p>&lt;i&gt;d&lt;/i&gt;</p>"), "{page}");
        }

        #[tokio::test]
        async fn denied_page_never_reflects_error_parameter_as_markup() {
            let (head, body) = browser_visit("error=%3Cscript%3Ealert(1)%3C%2Fscript%3E").await;

            assert!(head.starts_with("HTTP/1.1 400 Bad Request"), "{head}");
            assert!(!body.contains("script"), "{body}");
            assert!(body.contains("<h2>Authentication failed</h2>"), "{body}");
        }

        #[tokio::test]
        async fn successful_callback_serves_success_page_with_status_200() {
            let (head, body) = browser_visit("code=abc").await;

            assert!(head.starts_with("HTTP/1.1 200 OK"), "{head}");
            assert!(
                body.contains("<h2>Authentication successful</h2>"),
                "{body}"
            );
        }

        #[rstest]
        #[case::ukrainian_first(
            "GET / HTTP/1.1\r\nAccept-Language: uk-UA,uk;q=0.9,en;q=0.8\r\n\r\n",
            UKRAINIAN_PAGE.success_heading
        )]
        #[case::lowercase_header_name(
            "GET / HTTP/1.1\r\naccept-language: uk\r\n\r\n",
            UKRAINIAN_PAGE.success_heading
        )]
        #[case::english_first(
            "GET / HTTP/1.1\r\nAccept-Language: en-US,uk;q=0.5\r\n\r\n",
            ENGLISH_PAGE.success_heading
        )]
        #[case::no_language_header("GET / HTTP/1.1\r\n\r\n", ENGLISH_PAGE.success_heading)]
        fn follows_first_browser_language(#[case] request: &str, #[case] heading: &str) {
            assert_eq!(page_text(request).success_heading, heading);
        }
    }
}
