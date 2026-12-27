use forge_components::CTA_HOVER_ALPHA;
use forge_components::FONT_LABEL;
use forge_components::FONT_MICRO;
use forge_components::ROW_HOVER_WASH_ALPHA;
use gpui::Pixels;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use forge_components::{
    ActivePresentation, BORDER_THIN, Density, FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated,
    Radius, Spacing, icon, pulse_dot, radius, scaled, spacing, spinner, tr, with_alpha,
};
use forge_platform_core::{
    DeviceAuthEnd, DeviceCodeAttempt, DeviceCodeEndTexts, DeviceCodePrompt, DeviceCodeSignIn,
    PlatformError, PollCadence,
};
use forge_types::MessageRef;
use forge_ui_base::resolve_message;
use gpui::{
    AnyElement, App, ClipboardItem, Context, FontWeight, HighlightStyle, Hsla, Rgba, SharedString,
    StyledText, div, prelude::*, px,
};
use tokio_util::sync::CancellationToken;

use super::{ConnectFlow, FlowState, SignInTarget, credentials_missing, status_dot};
use forge_host::BuiltinObject;
use forge_integration_lifecycle::IntegrationStartError;
use forge_ui_base::DesktopError;
use forge_ui_base::start_failure_text;

mod view;

type AttemptHandle = Arc<tokio::sync::Mutex<Option<Box<dyn DeviceCodeAttempt>>>>;

const COPY_FLIP: Duration = Duration::from_millis(1400);
const SHOWN_SCOPES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DevicePhase {
    Starting,
    Waiting,
    Expired,
    Denied,
    Failed,
    Authorized,
}

struct DeviceCodeData {
    user_code: String,
    verification_uri: String,
    expires_at: SystemTime,
    poll_interval: Duration,
    requested_scopes: &'static [&'static str],
}

const SECURE_WEB_PREFIX: &str = "https://";

fn is_secure_web_link(uri: &str) -> bool {
    uri.get(..SECURE_WEB_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(SECURE_WEB_PREFIX))
        && uri.len() > SECURE_WEB_PREFIX.len()
}

impl DeviceCodeData {
    fn remaining(&self) -> Duration {
        self.expires_at
            .duration_since(SystemTime::now())
            .unwrap_or(Duration::ZERO)
    }

    fn scopes_preview(&self) -> String {
        self.requested_scopes
            .iter()
            .take(SHOWN_SCOPES)
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

struct DeviceAttemptState {
    phase: DevicePhase,
    code: Option<DeviceCodeData>,
    copied: bool,
    cancel: CancellationToken,
    error: Option<String>,
}

impl DeviceAttemptState {
    fn starting() -> Self {
        Self {
            phase: DevicePhase::Starting,
            code: None,
            copied: false,
            cancel: CancellationToken::new(),
            error: None,
        }
    }

    fn failed(phase: DevicePhase, error: String) -> Self {
        Self {
            phase,
            code: None,
            copied: false,
            cancel: CancellationToken::new(),
            error: Some(error),
        }
    }
}

pub(super) struct DeviceCodeState {
    sign_in: Option<Arc<dyn DeviceCodeSignIn>>,
    attempt: Option<DeviceAttemptState>,
}

impl DeviceCodeState {
    pub(super) fn new(sign_in: Option<Arc<dyn DeviceCodeSignIn>>) -> Self {
        Self {
            sign_in,
            attempt: None,
        }
    }

    pub(super) fn cancel(&self) {
        if let Some(attempt) = &self.attempt {
            attempt.cancel.cancel();
        }
    }
}

enum DeviceWaitError {
    Cancelled,
    Denied,
    Expired,
    Refused,
    Other(DesktopError),
}

async fn request_code(handle: AttemptHandle) -> Result<DeviceCodePrompt, DesktopError> {
    let mut guard = handle.lock().await;
    let attempt = guard.as_mut().ok_or(DesktopError::SignInFlowConsumed)?;
    attempt.start().await.map_err(DesktopError::from)
}

fn wait_failure(error: PlatformError) -> DeviceWaitError {
    match error {
        PlatformError::DeviceAuthEnded(DeviceAuthEnd::Cancelled) => DeviceWaitError::Cancelled,
        PlatformError::DeviceAuthEnded(DeviceAuthEnd::Denied) => DeviceWaitError::Denied,
        PlatformError::DeviceAuthEnded(DeviceAuthEnd::Expired) => DeviceWaitError::Expired,
        PlatformError::DeviceAuthEnded(DeviceAuthEnd::Refused) => DeviceWaitError::Refused,
        other => DeviceWaitError::Other(other.into()),
    }
}

async fn wait_for_grant(
    handle: AttemptHandle,
    cancel: CancellationToken,
) -> Result<(), DeviceWaitError> {
    let attempt = {
        let mut guard = handle.lock().await;
        guard
            .take()
            .ok_or(DeviceWaitError::Other(DesktopError::SignInFlowConsumed))?
    };
    attempt
        .complete(Box::pin(cancel.cancelled_owned()))
        .await
        .map_err(wait_failure)
}

impl ConnectFlow {
    fn device_flow(&self) -> Option<&DeviceCodeState> {
        match &self.state {
            FlowState::DeviceCode(state) => Some(state),
            FlowState::LocalCallback(_) => None,
        }
    }

    fn device_flow_mut(&mut self) -> Option<&mut DeviceCodeState> {
        match &mut self.state {
            FlowState::DeviceCode(state) => Some(state),
            FlowState::LocalCallback(_) => None,
        }
    }

    fn device(&self) -> Option<&DeviceAttemptState> {
        self.device_flow()?.attempt.as_ref()
    }

    fn device_mut(&mut self) -> Option<&mut DeviceAttemptState> {
        self.device_flow_mut()?.attempt.as_mut()
    }

    fn set_device(&mut self, attempt: Option<DeviceAttemptState>) {
        if let Some(flow) = self.device_flow_mut() {
            flow.attempt = attempt;
        }
    }

    fn end_text(&self, pick: fn(DeviceCodeEndTexts) -> MessageRef) -> String {
        self.device_flow()
            .and_then(|flow| flow.sign_in.as_ref())
            .map_or_else(String::new, |sign_in| {
                resolve_message(&pick(sign_in.end_texts())).primary
            })
    }

    fn refused_text(&self) -> String {
        match &self.target {
            SignInTarget::AccountRole { refused } => refused.clone(),
            SignInTarget::Integration(_) => self.end_text(|texts| texts.denied),
        }
    }

    pub(super) fn begin_device_sign_in(&mut self, cx: &mut Context<Self>) {
        if let Some(dev) = self.device() {
            dev.cancel.cancel();
        }
        let Some(sign_in) = self.device_flow().and_then(|flow| flow.sign_in.clone()) else {
            self.set_device(Some(DeviceAttemptState::failed(
                DevicePhase::Failed,
                credentials_missing(self.platform),
            )));
            cx.notify();
            return;
        };
        let handle: AttemptHandle = Arc::new(tokio::sync::Mutex::new(Some(sign_in.attempt())));
        let attempt = DeviceAttemptState::starting();
        let cancel = attempt.cancel.clone();
        self.set_device(Some(attempt));
        forge_ui_base::run_async(
            &self.rt_handle,
            request_code(Arc::clone(&handle)),
            move |this, result, cx| this.on_device_start(handle, cancel, result, cx),
            cx,
        );
        cx.notify();
    }

    fn on_device_start(
        &mut self,
        handle: AttemptHandle,
        cancel: CancellationToken,
        result: Result<DeviceCodePrompt, DesktopError>,
        cx: &mut Context<Self>,
    ) {
        if !cancel.is_cancelled() {
            self.apply_device_start(handle, cancel, result, cx);
        }
    }

    fn apply_device_start(
        &mut self,
        handle: AttemptHandle,
        cancel: CancellationToken,
        result: Result<DeviceCodePrompt, DesktopError>,
        cx: &mut Context<Self>,
    ) {
        let prompt = match result {
            Ok(prompt) => prompt,
            Err(e) => {
                tracing::warn!(error = %e, integration = %self.platform.integration_id(), "device code request failed");
                self.set_device(Some(DeviceAttemptState::failed(
                    DevicePhase::Failed,
                    e.user_message(),
                )));
                cx.notify();
                return;
            }
        };
        if !is_secure_web_link(&prompt.verification_uri) {
            tracing::warn!(
                integration = %self.platform.integration_id(),
                "device authorization returned a non-https verification link"
            );
            self.set_device(Some(DeviceAttemptState::failed(
                DevicePhase::Failed,
                self.end_text(|texts| texts.unsafe_link),
            )));
            cx.notify();
            return;
        }
        if let Some(dev) = self.device_mut() {
            dev.phase = DevicePhase::Waiting;
            dev.error = None;
            dev.code = Some(DeviceCodeData {
                user_code: prompt.user_code,
                verification_uri: prompt.verification_uri,
                expires_at: prompt.expires_at,
                poll_interval: prompt.poll_cadence.current(),
                requested_scopes: prompt.requested_scopes,
            });
        }
        self.follow_poll_cadence(prompt.poll_cadence, cancel.clone(), cx);
        forge_ui_base::run_async(
            &self.rt_handle,
            wait_for_grant(handle, cancel.clone()),
            move |this, result, cx| this.on_device_wait(&cancel, result, cx),
            cx,
        );
        cx.notify();
    }
    fn follow_poll_cadence(
        &self,
        mut cadence: PollCadence,
        cancel: CancellationToken,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            while let Some(interval) = cadence.changed().await {
                let updated = this.update(cx, |this, cx| {
                    this.apply_poll_interval(&cancel, interval, cx);
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_poll_interval(
        &mut self,
        cancel: &CancellationToken,
        interval: Duration,
        cx: &mut Context<Self>,
    ) {
        if cancel.is_cancelled() {
            return;
        }
        if let Some(code) = self.device_mut().and_then(|device| device.code.as_mut()) {
            code.poll_interval = interval;
            cx.notify();
        }
    }

    fn on_device_wait(
        &mut self,
        cancel: &CancellationToken,
        result: Result<(), DeviceWaitError>,
        cx: &mut Context<Self>,
    ) {
        if !cancel.is_cancelled() {
            self.apply_device_wait(result, cx);
        }
    }

    fn apply_device_wait(&mut self, result: Result<(), DeviceWaitError>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => {
                if let Some(dev) = self.device_mut() {
                    dev.phase = DevicePhase::Authorized;
                }
                self.activate_signed_in(cx);
                cx.notify();
            }
            Err(DeviceWaitError::Cancelled) => {}
            Err(DeviceWaitError::Denied) => {
                let detail = self.end_text(|texts| texts.denied);
                if let Some(dev) = self.device_mut() {
                    dev.phase = DevicePhase::Denied;
                    dev.error = Some(detail);
                }
                cx.notify();
            }
            Err(DeviceWaitError::Refused) => {
                let detail = self.refused_text();
                if let Some(dev) = self.device_mut() {
                    dev.phase = DevicePhase::Failed;
                    dev.error = Some(detail);
                }
                cx.notify();
            }
            Err(DeviceWaitError::Expired) => {
                if let Some(dev) = self.device_mut() {
                    dev.phase = DevicePhase::Expired;
                    dev.error = None;
                }
                cx.notify();
            }
            Err(DeviceWaitError::Other(msg)) => {
                tracing::warn!(error = %msg, integration = %self.platform.integration_id(), "device authorization failed");
                if let Some(dev) = self.device_mut() {
                    dev.phase = DevicePhase::Failed;
                    dev.error = Some(msg.user_message());
                }
                cx.notify();
            }
        }
    }

    fn activate_signed_in(&mut self, cx: &mut Context<Self>) {
        if self.signs_in_account_role() {
            self.signed_in(cx);
            return;
        }
        let Some(slot) = self.signed_in(cx) else {
            let missing = credentials_missing(self.platform);
            if let Some(dev) = self.device_mut() {
                dev.phase = DevicePhase::Failed;
                dev.error = Some(missing);
            }
            cx.notify();
            return;
        };
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { slot.activate().await },
            |this, result, cx| this.apply_device_activation(result, cx),
            cx,
        );
    }

    fn apply_device_activation(
        &mut self,
        result: Result<BuiltinObject, IntegrationStartError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(object) => self.finish(object, cx),
            Err(error) => {
                tracing::warn!(error = %error, integration = %self.platform.integration_id(), "in-session connect failed");
                if let Some(dev) = self.device_mut() {
                    dev.phase = DevicePhase::Failed;
                    dev.error = Some(start_failure_text(&error).primary);
                }
                cx.notify();
            }
        }
    }

    fn on_copy_code(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self
            .device()
            .and_then(|d| d.code.as_ref())
            .map(|c| c.user_code.clone())
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        if let Some(dev) = self.device_mut() {
            dev.copied = true;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPY_FLIP).await;
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |this, cx| {
                if let Some(dev) = this.device_mut() {
                    dev.copied = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open_verification_url(&self, cx: &mut Context<Self>) {
        let Some(url) = self
            .device()
            .and_then(|d| d.code.as_ref())
            .map(|c| c.verification_uri.clone())
            .filter(|uri| is_secure_web_link(uri))
        else {
            return;
        };
        self.open_url(url, cx);
    }

    fn cancel_device_and_leave(&mut self, cx: &mut Context<Self>) {
        if let Some(dev) = self.device() {
            dev.cancel.cancel();
        }
        self.set_device(None);
        self.leave(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod wait_failure {
        use super::*;

        #[rstest::rstest]
        #[case::cancelled(DeviceAuthEnd::Cancelled, DeviceWaitError::Cancelled)]
        #[case::denied(DeviceAuthEnd::Denied, DeviceWaitError::Denied)]
        #[case::expired(DeviceAuthEnd::Expired, DeviceWaitError::Expired)]
        #[case::refused(DeviceAuthEnd::Refused, DeviceWaitError::Refused)]
        fn maps_ended_flow_to_its_own_failure(
            #[case] end: DeviceAuthEnd,
            #[case] expected: DeviceWaitError,
        ) {
            assert_eq!(
                std::mem::discriminant(&wait_failure(PlatformError::DeviceAuthEnded(end))),
                std::mem::discriminant(&expected)
            );
        }

        #[test]
        fn maps_other_platform_error_to_other_failure() {
            assert!(matches!(
                wait_failure(PlatformError::Auth {
                    reason: "refused".into(),
                }),
                DeviceWaitError::Other(_)
            ));
        }
    }

    mod is_secure_web_link {
        use super::*;

        #[rstest::rstest]
        #[case::https("https://www.twitch.tv/activate", true)]
        #[case::upper_case_scheme("HTTPS://www.twitch.tv/activate", true)]
        #[case::mixed_case_scheme("HtTpS://x", true)]
        #[case::plain_http("http://www.twitch.tv/activate", false)]
        #[case::javascript("javascript:alert(1)", false)]
        #[case::file("file:///etc/passwd", false)]
        #[case::empty("", false)]
        #[case::scheme_without_destination("https://", false)]
        #[case::single_slash("https:/", false)]
        #[case::leading_space(" https://www.twitch.tv/activate", false)]
        #[case::single_slash_unicode("https:/\u{e9}x", false)]
        fn accepts_only_https_with_destination(#[case] uri: &str, #[case] secure: bool) {
            assert_eq!(is_secure_web_link(uri), secure);
        }
    }

    use crate::connect_flow::{ConnectFlowEvent, ConnectFlowLaunch, ConnectSignIn};

    use forge_types::PlatformId;
    use gpui::Entity;

    struct Mounted {
        flow: Entity<ConnectFlow>,
        _runtime: tokio::runtime::Runtime,
    }

    fn mounted_flow(cx: &mut gpui::TestAppContext) -> Mounted {
        mounted_flow_for(cx, SignInTarget::Integration(None))
    }

    fn mounted_flow_for(cx: &mut gpui::TestAppContext, target: SignInTarget) -> Mounted {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let launch = ConnectFlowLaunch {
            platform: PlatformId::Twitch,
            display_name: "Twitch".to_owned(),
            rt_handle: runtime.handle().clone(),
            target,
            sign_in: ConnectSignIn::DeviceCode(None),
        };
        let flow = {
            let _runtime_context = runtime.enter();
            cx.new(|_| ConnectFlow::idle(launch))
        };
        Mounted {
            flow,
            _runtime: runtime,
        }
    }

    fn device_state(
        flow: &Entity<ConnectFlow>,
        cx: &mut gpui::TestAppContext,
    ) -> (DevicePhase, Option<String>, bool) {
        flow.read_with(cx, |this, _| {
            let dev = this.device().unwrap();
            (dev.phase, dev.error.clone(), dev.code.is_some())
        })
    }

    fn device_code() -> DeviceCodePrompt {
        DeviceCodePrompt {
            user_code: "ABCD-EFGH".to_owned(),
            verification_uri: "https://example.invalid/activate".to_owned(),
            expires_at: std::time::SystemTime::UNIX_EPOCH,
            poll_cadence: PollCadence::fixed(Duration::from_secs(5)),
            requested_scopes: &[],
        }
    }

    fn no_flow() -> AttemptHandle {
        Arc::new(tokio::sync::Mutex::new(None))
    }

    fn newer_attempt_after_cancelling_one(
        flow: &Entity<ConnectFlow>,
        cx: &mut gpui::TestAppContext,
    ) -> CancellationToken {
        flow.update(cx, |this, _| {
            let stale = CancellationToken::new();
            stale.cancel();
            this.set_device(Some(DeviceAttemptState::starting()));
            stale
        })
    }

    const GRANTED_POLL: Duration = Duration::from_secs(5);
    const RAISED_POLL: Duration = Duration::from_secs(10);

    fn poll_interval_after_raise(
        stale_only: bool,
        cx: &mut gpui::TestAppContext,
    ) -> Option<Duration> {
        let mounted = mounted_flow(cx);
        let stale = CancellationToken::new();
        stale.cancel();

        mounted.flow.update(cx, |this, cx| {
            let mut device = DeviceAttemptState::starting();
            device.code = Some(DeviceCodeData {
                user_code: "ABCD-EFGH".to_owned(),
                verification_uri: "https://example.invalid/activate".to_owned(),
                expires_at: std::time::SystemTime::UNIX_EPOCH,
                poll_interval: GRANTED_POLL,
                requested_scopes: &[],
            });
            let live = device.cancel.clone();
            this.set_device(Some(device));

            let target = if stale_only { stale } else { live };
            this.apply_poll_interval(&target, RAISED_POLL, cx);
            this.device()
                .and_then(|device| device.code.as_ref())
                .map(|code| code.poll_interval)
        })
    }

    mod cancelled_attempt {
        use super::*;

        #[rstest::rstest]
        #[case::code(Ok(device_code()))]
        #[case::failure(Err(DesktopError::TaskStopped))]
        fn late_device_code_leaves_newer_attempt_alone(
            #[case] late: Result<DeviceCodePrompt, DesktopError>,
        ) {
            let mut cx = gpui::TestAppContext::single();
            let mounted = mounted_flow(&mut cx);
            let stale = newer_attempt_after_cancelling_one(&mounted.flow, &mut cx);

            mounted.flow.update(&mut cx, |this, cx| {
                this.on_device_start(no_flow(), stale, late, cx);
            });

            assert_eq!(
                device_state(&mounted.flow, &mut cx),
                (DevicePhase::Starting, None, false)
            );
        }

        #[gpui::test]
        fn raised_poll_interval_is_ignored(cx: &mut gpui::TestAppContext) {
            assert_eq!(poll_interval_after_raise(true, cx), Some(GRANTED_POLL));
        }

        #[gpui::test]
        fn sign_in_result_is_dropped(cx: &mut gpui::TestAppContext) {
            let mounted = mounted_flow(cx);
            let stale = newer_attempt_after_cancelling_one(&mounted.flow, cx);

            mounted.flow.update(cx, |this, cx| {
                this.on_device_wait(&stale, Err(DeviceWaitError::Denied), cx);
            });

            assert_eq!(
                device_state(&mounted.flow, cx),
                (DevicePhase::Starting, None, false)
            );
        }
    }

    mod live_attempt {
        use super::*;

        #[gpui::test]
        fn raised_poll_interval_is_applied(cx: &mut gpui::TestAppContext) {
            assert_eq!(poll_interval_after_raise(false, cx), Some(RAISED_POLL));
        }

        #[gpui::test]
        fn device_code_failure_shows_on_screen(cx: &mut gpui::TestAppContext) {
            let mounted = mounted_flow(cx);
            let live = CancellationToken::new();
            mounted.flow.update(cx, |this, cx| {
                this.set_device(Some(DeviceAttemptState::starting()));
                this.on_device_start(no_flow(), live, Err(DesktopError::TaskStopped), cx);
            });

            assert_eq!(
                device_state(&mounted.flow, cx),
                (
                    DevicePhase::Failed,
                    Some(DesktopError::TaskStopped.user_message()),
                    false
                )
            );
        }

        #[gpui::test]
        fn authorized_sign_in_without_install_seed_fails_with_credentials_missing(
            cx: &mut gpui::TestAppContext,
        ) {
            let Mounted { flow, _runtime } = mounted_flow(cx);
            let _runtime_context = _runtime.enter();
            let (phase, error) = flow.update(cx, |this, cx| {
                this.set_device(Some(DeviceAttemptState::starting()));
                this.activate_signed_in(cx);
                let dev = this.device().unwrap();
                (dev.phase, dev.error.clone())
            });

            assert_eq!(
                (phase, error),
                (
                    DevicePhase::Failed,
                    Some(credentials_missing(PlatformId::Twitch))
                )
            );
        }
    }

    mod account_role_target {
        use std::cell::Cell;
        use std::rc::Rc;

        use super::*;

        const REFUSED: &str = "That is the streamer account.";

        fn mounted_role_flow(cx: &mut gpui::TestAppContext) -> Mounted {
            mounted_flow_for(
                cx,
                SignInTarget::AccountRole {
                    refused: REFUSED.to_owned(),
                },
            )
        }

        #[gpui::test]
        fn refused_grant_shows_role_refused_text(cx: &mut gpui::TestAppContext) {
            let mounted = mounted_role_flow(cx);

            mounted.flow.update(cx, |this, cx| {
                this.set_device(Some(DeviceAttemptState::starting()));
                this.apply_device_wait(Err(DeviceWaitError::Refused), cx);
            });

            assert_eq!(
                device_state(&mounted.flow, cx),
                (DevicePhase::Failed, Some(REFUSED.to_owned()), false)
            );
        }

        #[gpui::test]
        fn authorized_grant_emits_account_role_signed_in(cx: &mut gpui::TestAppContext) {
            let mounted = mounted_role_flow(cx);
            let signed_in = Rc::new(Cell::new(false));
            let seen = Rc::clone(&signed_in);
            let _subscription = cx.update(|cx| {
                cx.subscribe(&mounted.flow, move |_, event: &ConnectFlowEvent, _| {
                    if matches!(event, ConnectFlowEvent::AccountRoleSignedIn) {
                        seen.set(true);
                    }
                })
            });

            mounted.flow.update(cx, |this, cx| {
                this.set_device(Some(DeviceAttemptState::starting()));
                this.apply_device_wait(Ok(()), cx);
            });

            assert!(signed_in.get());
        }

        #[gpui::test]
        fn authorized_grant_without_install_seed_reports_no_failure(cx: &mut gpui::TestAppContext) {
            let mounted = mounted_role_flow(cx);

            mounted.flow.update(cx, |this, cx| {
                this.set_device(Some(DeviceAttemptState::starting()));
                this.apply_device_wait(Ok(()), cx);
            });

            assert_eq!(
                device_state(&mounted.flow, cx),
                (DevicePhase::Authorized, None, false)
            );
        }
    }
}
