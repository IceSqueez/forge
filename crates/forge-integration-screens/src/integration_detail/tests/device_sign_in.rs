use std::sync::Arc;
use std::time::Instant;

use forge_platform_core::test_support::{
    DeviceCodeEnding, SCRIPTED_CODE_LIFETIME, SCRIPTED_POLL_INTERVAL, SCRIPTED_USER_CODE,
    SCRIPTED_VERIFICATION_URI, ScriptedDeviceCodeSignIn,
};
use forge_platform_core::{DeviceAuthEnd, DeviceCodeEndTexts};
use forge_storage::Language;
use forge_test_support::HANG_GUARD;
use forge_types::{IntegrationId, MessageCode, MessageRef, PlatformId};
use forge_ui_base::Screen;
use gpui::{TestAppContext, VisualTestContext};

use super::quick_action_bridge::{ShiftingActions, open_detail_signing_in_with};
use super::{NoSlots, sign_out_over};
use crate::test_support::{
    FORMAT_ISOLATES, LaidOutText, message_in, nav_log, open_under_root, press_the_last_tab_stop,
    press_the_tab_stop_from_the_end, pump, runtime, shown_texts_watching, test_backend,
};
use forge_host::test_support::{PlatformCredentialManagers, PreConnectionStandIns};

const FRESH_CODE: &str = "QPRZXLNV";
const SECS_PER_MINUTE: u64 = 60;
const GET_NEW_CODE_FROM_THE_END: usize = 3;
const INSECURE_LINK: &str = "http://example.invalid/activate";

const DENIED_TITLE: &str = "Authorization denied";
const EXPIRED_TITLE: &str = "This code expired before you finished";
const FAILED_TITLE: &str = "Could not start authorization";

const DECLARED_DENIED: MessageCode = forge_types::NO_CHAT_PLATFORM_ENABLED;
const DECLARED_UNSAFE_LINK: MessageCode = forge_types::NO_WHISPER_PLATFORM_ENABLED;

fn awaiting_grant() -> ScriptedDeviceCodeSignIn {
    ScriptedDeviceCodeSignIn::ending(DeviceCodeEnding::AwaitingCancel)
}

fn declaring_end_texts(sign_in: ScriptedDeviceCodeSignIn) -> ScriptedDeviceCodeSignIn {
    sign_in.with_end_texts(DeviceCodeEndTexts {
        denied: MessageRef::new(DECLARED_DENIED),
        unsafe_link: MessageRef::new(DECLARED_UNSAFE_LINK),
    })
}

fn declared(code: MessageCode) -> String {
    message_in(Language::En, &code.ftl_key())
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

fn sign_in_page(
    sign_in: ScriptedDeviceCodeSignIn,
    interact: impl FnOnce(&mut SignInPage<'_>) + 'static,
) {
    shown_texts_watching(move |cx: &mut TestAppContext, texts| {
        let rt = runtime();
        let _enter = rt.enter();
        let (backend, _writes) = test_backend();
        let sign_out = sign_out_over(
            backend.credentials_repo(),
            PlatformCredentialManagers::default(),
            Arc::new(NoSlots),
        );
        let detail = open_detail_signing_in_with(
            cx,
            &rt,
            ShiftingActions::for_integration(PlatformId::Twitch.as_str(), "x").object(),
            sign_out,
            PreConnectionStandIns::default()
                .device_code_sign_in(
                    IntegrationId::new(PlatformId::Twitch.as_str()),
                    sign_in.shared(),
                )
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
fn shows_issued_code_when_signed_out() {
    sign_in_page(awaiting_grant(), |page| {
        page.wait_until_code_shown(SCRIPTED_USER_CODE);
    });
}

#[test]
fn shows_verification_link_when_signed_out() {
    sign_in_page(awaiting_grant(), |page| {
        page.wait_until_shown(SCRIPTED_VERIFICATION_URI);
    });
}

#[test]
fn issued_code_counts_down_from_granted_lifetime() {
    sign_in_page(awaiting_grant(), |page| {
        page.wait_until("the expiry clock", |texts| {
            shown_clock_secs(texts).is_some()
        });
        let lifetime = SCRIPTED_CODE_LIFETIME.as_secs();
        let shown = shown_clock_secs(page.texts).unwrap_or_default();
        assert!(
            (lifetime.saturating_sub(HANG_GUARD.as_secs())..lifetime).contains(&shown),
            "{shown}"
        );
    });
}

#[test]
fn waiting_page_shows_granted_poll_cadence() {
    sign_in_page(awaiting_grant(), |page| {
        let cadence = format!("polling every {}s", SCRIPTED_POLL_INTERVAL.as_secs());
        page.wait_until(&cadence, |texts| shows_line_starting(texts, &cadence));
    });
}

#[test]
fn get_new_code_replaces_shown_code_with_fresh_one() {
    sign_in_page(
        awaiting_grant().issuing_codes([SCRIPTED_USER_CODE, FRESH_CODE]),
        |page| {
            page.wait_until_code_shown(SCRIPTED_USER_CODE);

            press_the_tab_stop_from_the_end(page.vcx, GET_NEW_CODE_FROM_THE_END);

            page.wait_until_code_shown(FRESH_CODE);
        },
    );
}

#[test]
fn shows_denied_title_when_authorization_declined() {
    sign_in_page(
        ScriptedDeviceCodeSignIn::ending(DeviceCodeEnding::Ended(DeviceAuthEnd::Denied)),
        |page| page.wait_until_shown(DENIED_TITLE),
    );
}

#[test]
fn shows_declared_denied_text_when_authorization_declined() {
    sign_in_page(
        declaring_end_texts(ScriptedDeviceCodeSignIn::ending(DeviceCodeEnding::Ended(
            DeviceAuthEnd::Denied,
        ))),
        |page| page.wait_until_shown(&declared(DECLARED_DENIED)),
    );
}

#[test]
fn shows_expired_when_code_runs_out_before_authorization() {
    sign_in_page(
        ScriptedDeviceCodeSignIn::ending(DeviceCodeEnding::Ended(DeviceAuthEnd::Expired)),
        |page| page.wait_until_shown(EXPIRED_TITLE),
    );
}

mod insecure_verification_link {
    use super::*;

    fn insecure_page(interact: impl FnOnce(&mut SignInPage<'_>) + 'static) {
        sign_in_page(
            declaring_end_texts(awaiting_grant().linking_to(INSECURE_LINK)),
            interact,
        );
    }

    #[test]
    fn shows_failed_title() {
        insecure_page(|page| page.wait_until_shown(FAILED_TITLE));
    }

    #[test]
    fn shows_declared_unsafe_link_text() {
        insecure_page(|page| page.wait_until_shown(&declared(DECLARED_UNSAFE_LINK)));
    }

    #[test]
    fn hides_issued_code() {
        insecure_page(|page| {
            page.wait_until_shown(FAILED_TITLE);
            assert!(!shows_code(page.texts, SCRIPTED_USER_CODE));
        });
    }
}

#[test]
fn do_it_later_returns_to_integrations_hub() {
    sign_in_page(awaiting_grant(), |page| {
        page.wait_until_code_shown(SCRIPTED_USER_CODE);

        press_the_last_tab_stop(page.vcx);
        page.vcx.run_until_parked();

        assert_eq!(page.navigations(), vec![Screen::Integrations(None)]);
    });
}
