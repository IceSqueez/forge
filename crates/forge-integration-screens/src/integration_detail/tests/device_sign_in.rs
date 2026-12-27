use std::ffi::OsString;
use std::sync::Arc;
use std::time::Instant;

use forge_events::EventPublisher;
use forge_platform_core::PlatformEndpoints;
use forge_platform_twitch::endpoint_surfaces::TWITCH_OAUTH;
use forge_test_support::HANG_GUARD;
use forge_ui_base::Screen;
use gpui::{TestAppContext, VisualTestContext};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::quick_action_bridge::{ShiftingActions, open_detail_signing_in_with};
use super::{NoSlots, sign_out_over};
use crate::test_support::{
    FORMAT_ISOLATES, LaidOutText, nav_log, open_under_root, press_the_last_tab_stop,
    press_the_tab_stop_from_the_end, pump, runtime, shown_texts_watching, test_backend,
};
use forge_host::test_support::{PlatformCredentialManagers, PreConnectionStandIns};

const FIRST_CODE: &str = "WDJBMKHT";
const SECOND_CODE: &str = "QPRZXLNV";
const SECS_PER_MINUTE: u64 = 60;
const VERIFICATION_LINK: &str = "https://example.invalid/activate";
const CODE_LIFETIME_SECS: u64 = 1800;
const GRANTED_POLL_SECS: u64 = 7;
const FASTEST_POLL_SECS: u64 = 1;
const OAUTH_REFUSAL: u16 = 400;
const OAUTH_OK: u16 = 200;
const GET_NEW_CODE_FROM_THE_END: usize = 3;

const DENIED_TITLE: &str = "Authorization denied";
const DENIED_DETAIL: &str = "You declined access on Twitch. Retry to request a new code.";
const EXPIRED_TITLE: &str = "This code expired before you finished";
const FAILED_TITLE: &str = "Could not start authorization";
const UNSAFE_LINK: &str = "Twitch returned a sign-in link that is not a secure https address, so it was not opened. Retry to request a new code.";

fn device_code(user_code: &str, verification_uri: &str, interval: u64) -> ResponseTemplate {
    ResponseTemplate::new(OAUTH_OK).set_body_json(serde_json::json!({
        "device_code": format!("device-{user_code}"),
        "user_code": user_code,
        "verification_uri": verification_uri,
        "expires_in": CODE_LIFETIME_SECS,
        "interval": interval,
    }))
}

fn token_answer(message: &str) -> ResponseTemplate {
    ResponseTemplate::new(OAUTH_REFUSAL).set_body_json(serde_json::json!({
        "status": OAUTH_REFUSAL,
        "message": message,
    }))
}

struct TwitchOAuth {
    codes: Vec<ResponseTemplate>,
    token: ResponseTemplate,
}

impl TwitchOAuth {
    fn issuing(code: ResponseTemplate, token: &str) -> Self {
        Self {
            codes: vec![code],
            token: token_answer(token),
        }
    }

    async fn serve(self) -> MockServer {
        let server = MockServer::start().await;
        let last = self.codes.len().saturating_sub(1);
        for (index, code) in self.codes.into_iter().enumerate() {
            let mock = Mock::given(method("POST")).and(path("/device"));
            let mock = if index < last {
                mock.respond_with(code).up_to_n_times(1)
            } else {
                mock.respond_with(code)
            };
            mock.with_priority(u8::try_from(index + 1).unwrap_or(u8::MAX))
                .mount(&server)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(self.token)
            .mount(&server)
            .await;
        server
    }
}

fn twitch_sign_in_at(
    server: &MockServer,
    credentials: Arc<dyn forge_storage::CredentialsRepo>,
) -> Arc<dyn forge_platform_core::DeviceCodeSignIn> {
    let base = server.uri();
    let endpoints = PlatformEndpoints::resolve(&[TWITCH_OAUTH], |variable| {
        (variable == TWITCH_OAUTH.env_var()).then(|| OsString::from(base.clone()))
    })
    .unwrap();
    let publisher: Arc<dyn EventPublisher> = Arc::new(forge_events::test_support::NullPublisher);
    forge_platform_twitch::TwitchAssembly::new(
        &mut forge_registry::SubActionRegistry::new(),
        credentials,
        &publisher,
        &endpoints,
        "client".to_owned(),
    )
    .unwrap()
    .device_code_sign_in()
}

struct SignInPage<'a> {
    vcx: &'a mut VisualTestContext,
    rt: &'a tokio::runtime::Runtime,
    texts: &'a LaidOutText,
    navigations: gpui::Entity<forge_ui_base::test_support::NavLog>,
}

impl SignInPage<'_> {
    fn wait_until(&mut self, what: &str, mut reached: impl FnMut(&LaidOutText) -> bool) {
        let deadline = Instant::now() + HANG_GUARD;
        while !reached(self.texts) {
            assert!(Instant::now() < deadline, "the page never showed {what}");
            pump(self.rt);
            self.vcx.run_until_parked();
        }
    }

    fn wait_until_shown(&mut self, text: &str) {
        self.wait_until(text, |texts| texts.shows(text));
    }

    fn wait_until_code_shown(&mut self, code: &str) {
        self.wait_until(code, |texts| shows_code(texts, code));
    }

    fn navigations(&mut self) -> Vec<Screen> {
        self.navigations.read_with(self.vcx, |log, _| log.screens())
    }
}

fn twitch_sign_in_page(oauth: TwitchOAuth, interact: impl FnOnce(&mut SignInPage<'_>) + 'static) {
    shown_texts_watching(move |cx: &mut TestAppContext, texts| {
        let rt = runtime();
        let _enter = rt.enter();
        let server = rt.block_on(oauth.serve());
        let (backend, _writes) = test_backend();
        let credentials = backend.credentials_repo();
        let sign_out = sign_out_over(
            Arc::clone(&credentials),
            PlatformCredentialManagers::default(),
            Arc::new(NoSlots),
        );
        let sign_in = twitch_sign_in_at(&server, Arc::clone(&credentials));
        let detail = open_detail_signing_in_with(
            cx,
            &rt,
            ShiftingActions::for_integration("twitch", "x").object(),
            credentials,
            sign_out,
            PreConnectionStandIns::default()
                .device_code_sign_in(forge_platform_twitch::TWITCH_INTEGRATION.id, sign_in)
                .ports(),
        );
        let navigations = cx.update(|cx| nav_log(&detail, cx));
        let (_, vcx) = open_under_root(cx, |_| detail.clone());
        let mut page = SignInPage {
            vcx,
            rt: &rt,
            texts,
            navigations,
        };
        interact(&mut page);
    });
}

fn with_a_registered_twitch_client(test_name: &str, test: impl FnOnce()) {
    if forge_platform_twitch::client_id().is_some() {
        test();
        return;
    }
    let test_path = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, path)| path);
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{test_path}::{test_name}")])
        .env(forge_platform_twitch::TWITCH_CLIENT_ID_ENV, "registered")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr),
    );
}

fn shows_code(texts: &LaidOutText, code: &str) -> bool {
    let glyphs: String = texts
        .lines()
        .iter()
        .filter(|line| line.chars().count() == 1)
        .map(String::as_str)
        .collect();
    glyphs.contains(code)
}

fn shows_line_starting(texts: &LaidOutText, prefix: &str) -> bool {
    texts.lines().iter().any(|line| {
        line.chars()
            .filter(|c| !FORMAT_ISOLATES.contains(c))
            .collect::<String>()
            .starts_with(prefix)
    })
}

fn shown_clock_secs(texts: &LaidOutText) -> Option<u64> {
    texts.lines().iter().find_map(|line| {
        let (minutes, seconds) = line.split_once(':')?;
        if seconds.len() != 2 {
            return None;
        }
        Some(minutes.parse::<u64>().ok()? * SECS_PER_MINUTE + seconds.parse::<u64>().ok()?)
    })
}

#[test]
fn shows_issued_code_with_verification_link_when_signed_out() {
    with_a_registered_twitch_client(
        "shows_issued_code_with_verification_link_when_signed_out",
        || {
            twitch_sign_in_page(
                TwitchOAuth::issuing(
                    device_code(FIRST_CODE, VERIFICATION_LINK, GRANTED_POLL_SECS),
                    "authorization_pending",
                ),
                |page| {
                    page.wait_until_code_shown(FIRST_CODE);
                    page.wait_until_shown(VERIFICATION_LINK);
                },
            );
        },
    );
}

#[test]
fn issued_code_counts_down_from_granted_lifetime() {
    with_a_registered_twitch_client("issued_code_counts_down_from_granted_lifetime", || {
        twitch_sign_in_page(
            TwitchOAuth::issuing(
                device_code(FIRST_CODE, VERIFICATION_LINK, GRANTED_POLL_SECS),
                "authorization_pending",
            ),
            |page| {
                page.wait_until("the expiry clock", |texts| {
                    shown_clock_secs(texts).is_some()
                });
                let shown = shown_clock_secs(page.texts).unwrap_or_default();
                assert!(
                    (CODE_LIFETIME_SECS.saturating_sub(HANG_GUARD.as_secs())..CODE_LIFETIME_SECS)
                        .contains(&shown),
                    "{shown}"
                );
            },
        );
    });
}

#[test]
fn waiting_page_shows_granted_poll_cadence() {
    with_a_registered_twitch_client("waiting_page_shows_granted_poll_cadence", || {
        twitch_sign_in_page(
            TwitchOAuth::issuing(
                device_code(FIRST_CODE, VERIFICATION_LINK, GRANTED_POLL_SECS),
                "authorization_pending",
            ),
            |page| {
                let cadence = format!("polling every {GRANTED_POLL_SECS}s");
                page.wait_until(&cadence, |texts| shows_line_starting(texts, &cadence));
            },
        );
    });
}

#[test]
fn get_new_code_replaces_shown_code_with_fresh_one() {
    with_a_registered_twitch_client("get_new_code_replaces_shown_code_with_fresh_one", || {
        let oauth = TwitchOAuth {
            codes: vec![
                device_code(FIRST_CODE, VERIFICATION_LINK, GRANTED_POLL_SECS),
                device_code(SECOND_CODE, VERIFICATION_LINK, GRANTED_POLL_SECS),
            ],
            token: token_answer("authorization_pending"),
        };
        twitch_sign_in_page(oauth, |page| {
            page.wait_until_code_shown(FIRST_CODE);

            press_the_tab_stop_from_the_end(page.vcx, GET_NEW_CODE_FROM_THE_END);

            page.wait_until_code_shown(SECOND_CODE);
        });
    });
}

#[test]
fn shows_denied_with_reason_when_authorization_declined() {
    with_a_registered_twitch_client(
        "shows_denied_with_reason_when_authorization_declined",
        || {
            twitch_sign_in_page(
                TwitchOAuth::issuing(
                    device_code(FIRST_CODE, VERIFICATION_LINK, FASTEST_POLL_SECS),
                    "access_denied",
                ),
                |page| {
                    page.wait_until_shown(DENIED_TITLE);
                    page.wait_until_shown(DENIED_DETAIL);
                },
            );
        },
    );
}

#[test]
fn shows_expired_when_code_runs_out_before_authorization() {
    with_a_registered_twitch_client(
        "shows_expired_when_code_runs_out_before_authorization",
        || {
            twitch_sign_in_page(
                TwitchOAuth::issuing(
                    device_code(FIRST_CODE, VERIFICATION_LINK, FASTEST_POLL_SECS),
                    "expired_token",
                ),
                |page| page.wait_until_shown(EXPIRED_TITLE),
            );
        },
    );
}

#[test]
fn hides_code_when_verification_link_is_not_https() {
    with_a_registered_twitch_client("hides_code_when_verification_link_is_not_https", || {
        twitch_sign_in_page(
            TwitchOAuth::issuing(
                device_code(
                    FIRST_CODE,
                    "http://example.invalid/activate",
                    GRANTED_POLL_SECS,
                ),
                "authorization_pending",
            ),
            |page| {
                page.wait_until_shown(FAILED_TITLE);
                page.wait_until_shown(UNSAFE_LINK);
                assert!(!shows_code(page.texts, FIRST_CODE));
            },
        );
    });
}

#[test]
fn do_it_later_returns_to_integrations_hub() {
    with_a_registered_twitch_client("do_it_later_returns_to_integrations_hub", || {
        twitch_sign_in_page(
            TwitchOAuth::issuing(
                device_code(FIRST_CODE, VERIFICATION_LINK, GRANTED_POLL_SECS),
                "authorization_pending",
            ),
            |page| {
                page.wait_until_code_shown(FIRST_CODE);

                press_the_last_tab_stop(page.vcx);
                page.vcx.run_until_parked();

                assert_eq!(page.navigations(), vec![Screen::Integrations(None)]);
            },
        );
    });
}
