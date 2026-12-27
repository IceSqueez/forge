#![cfg(target_os = "linux")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;
use tokio_stream::StreamExt;
use zbus::Connection;
use zbus::{DynamicType, OwnedObjectPath, OwnedVariant, Variant};

use crate::HotkeyError;

pub(crate) const PORTAL_DESTINATION: &str = "org.freedesktop.portal.Desktop";
pub(crate) const PORTAL_OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
const REQUEST_INTERFACE: &str = "org.freedesktop.portal.Request";
const REQUEST_PATH_PREFIX: &str = "/org/freedesktop/portal/desktop/request";
const RESPONSE_SIGNAL: &str = "Response";
const RESPONSE_SUCCESS: u32 = 0;
const RESPONSE_CANCELLED: u32 = 1;

static TOKEN_SERIAL: AtomicU64 = AtomicU64::new(0);

pub(crate) enum PortalOutcome {
    Success(HashMap<String, OwnedVariant>),
    Cancelled,
    Ended(u32),
}

impl PortalOutcome {
    pub(crate) fn into_results(
        self,
        method: &'static str,
    ) -> Result<HashMap<String, OwnedVariant>, HotkeyError> {
        match self {
            Self::Success(results) => Ok(results),
            Self::Cancelled => Err(HotkeyError::PortalCancelled { method }),
            Self::Ended(code) => Err(HotkeyError::PortalEnded { method, code }),
        }
    }
}

pub(crate) fn make_token(app_name: &str, purpose: &str) -> String {
    let app: String = app_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let serial = TOKEN_SERIAL.fetch_add(1, Ordering::Relaxed);
    format!("{app}_{purpose}_{serial}")
}

pub(crate) async fn call_with_response<B>(
    conn: &Connection,
    proxy: &zbus::Proxy<'_>,
    method: &str,
    body: &B,
    handle_token: &str,
    timeout: Duration,
) -> zbus::Result<PortalOutcome>
where
    B: Serialize + DynamicType,
{
    let request_path = predicted_request_path(conn, handle_token);
    let request_proxy = zbus::Proxy::new(
        conn,
        PORTAL_DESTINATION,
        request_path.as_str(),
        REQUEST_INTERFACE,
    )
    .await?;
    let responses = request_proxy.receive_signal(RESPONSE_SIGNAL).await?;
    let mut responses = std::pin::pin!(responses);

    let _request: OwnedObjectPath = proxy.call(method, body).await?;

    let msg = tokio::time::timeout(timeout, responses.next())
        .await
        .map_err(|_| zbus::Error::Failure(format!("{method} response timed out")))?
        .ok_or_else(|| zbus::Error::Failure(format!("{method} response stream closed")))?;

    let (code, results): (u32, HashMap<String, OwnedVariant>) = msg.body().deserialize()?;
    Ok(match code {
        RESPONSE_SUCCESS => PortalOutcome::Success(results),
        RESPONSE_CANCELLED => PortalOutcome::Cancelled,
        other => PortalOutcome::Ended(other),
    })
}

pub(crate) fn object_path_result(
    results: &HashMap<String, OwnedVariant>,
    key: &str,
) -> Option<OwnedObjectPath> {
    match &**results.get(key)? {
        Variant::ObjectPath(p) => OwnedObjectPath::try_from(p.as_str()).ok(),
        Variant::Str(s) => OwnedObjectPath::try_from(s.as_str()).ok(),
        _ => None,
    }
}

fn predicted_request_path(conn: &Connection, handle_token: &str) -> String {
    let unique = conn
        .unique_name()
        .map(|n| n.as_str().to_owned())
        .unwrap_or_default();
    let sender = unique.trim_start_matches(':').replace('.', "_");
    format!("{REQUEST_PATH_PREFIX}/{sender}/{handle_token}")
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use zbus::ObjectPath;

    use super::*;

    const SESSION_PATH: &str = "/org/freedesktop/portal/desktop/session/1_2/t";

    fn results(key: &str, value: Variant<'_>) -> HashMap<String, OwnedVariant> {
        HashMap::from([(key.to_owned(), OwnedVariant::try_from(value).unwrap())])
    }

    mod outcome {
        use super::*;

        #[test]
        fn returns_results_on_success() {
            let outcome = PortalOutcome::Success(results("session_handle", Variant::from("x")));

            let out = outcome.into_results("CreateSession").unwrap();

            assert!(out.contains_key("session_handle"));
        }

        #[rstest]
        #[case::cancelled(PortalOutcome::Cancelled, "cancelled")]
        #[case::ended(PortalOutcome::Ended(2), "response 2")]
        fn error_names_method_with_reason(#[case] outcome: PortalOutcome, #[case] reason: &str) {
            let err = outcome
                .into_results("BindShortcuts")
                .unwrap_err()
                .to_string();

            assert!(
                err.contains("BindShortcuts") && err.contains(reason),
                "unexpected message {err:?}"
            );
        }
    }

    mod object_path_result {
        use super::*;

        #[rstest]
        #[case::object_path(Variant::from(ObjectPath::try_from(SESSION_PATH).unwrap()))]
        #[case::path_string(Variant::from(SESSION_PATH))]
        fn reads_path(#[case] value: Variant<'static>) {
            let found = object_path_result(&results("session_handle", value), "session_handle");

            assert_eq!(found.as_ref().map(|p| p.as_str()), Some(SESSION_PATH));
        }

        #[rstest]
        #[case::plain_string(Variant::from("not a path"))]
        #[case::integer(Variant::from(7_u32))]
        fn returns_none_for_non_path_value(#[case] value: Variant<'static>) {
            let found = object_path_result(&results("session_handle", value), "session_handle");

            assert!(found.is_none());
        }

        #[test]
        fn returns_none_when_key_is_missing() {
            let found =
                object_path_result(&results("other", Variant::from("/a")), "session_handle");

            assert!(found.is_none());
        }
    }

    mod token {
        use super::*;

        #[rstest]
        #[case::plain("forge")]
        #[case::dotted("dev.forge.Forge-desktop")]
        #[case::cyrillic("\u{444}\u{43e}\u{440}\u{434}\u{436}")]
        #[case::empty("")]
        fn is_valid_path_element(#[case] app: &str) {
            let token = make_token(app, "bind");

            assert!(
                ObjectPath::try_from(format!("{REQUEST_PATH_PREFIX}/1_42/{token}")).is_ok(),
                "token {token:?} is not a valid path element"
            );
        }

        #[test]
        fn differs_on_each_call() {
            let first = make_token("forge", "bind");
            let second = make_token("forge", "bind");

            assert_ne!(first, second);
        }
    }
}
