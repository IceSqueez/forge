use std::sync::Arc;

use forge_audio::{alert_cue, play_on_default_output};
use forge_components::{PushToast, ToastKind, tr};
use forge_runtime::{
    ActionFailureNotice, NotificationIntent, NotificationIntents, NotificationPolicyHandle,
};
use forge_runtime::{DesktopNotice, NotifyPort, NotifyUrgency, OsPortError};
use gpui::AsyncApp;
use tokio::runtime::Handle;

use crate::shared::user_text::resolve_user_text;

const NOTICE_REASON_MAX_CHARS: usize = 160;
const NOTICE_DISPLAY_MS: u32 = 8000;
const FLUENT_ISOLATE_START: char = '\u{2068}';
const FLUENT_ISOLATE_END: char = '\u{2069}';
const TRUNCATION_MARK: &str = "...";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoticeText {
    pub(crate) title: String,
    pub(crate) body: String,
}

impl NoticeText {
    pub(crate) fn toast_message(&self) -> String {
        tr!(
            "system_notice_toast",
            title = self.title.as_str(),
            body = self.body.as_str()
        )
    }

    pub(crate) fn desktop_notice(&self) -> DesktopNotice {
        DesktopNotice {
            title: without_isolates(&self.title),
            body: without_isolates(&self.body),
            urgency: NotifyUrgency::Normal,
            icon_path: None,
            timeout_ms: NOTICE_DISPLAY_MS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum NoticePlan {
    Show(NoticeText),
    PlayCue,
}

fn plan_for(intent: &NotificationIntent) -> NoticePlan {
    match intent {
        NotificationIntent::ActionFailed(notice) => NoticePlan::Show(action_failed_text(notice)),
        NotificationIntent::ActionFailuresFolded { count } => NoticePlan::Show(NoticeText {
            title: tr!("system_notice_actions_folded_title"),
            body: tr!(
                "system_notice_actions_folded_body",
                count = i64::from(*count)
            ),
        }),
        NotificationIntent::ConnectionLossCue { .. } => NoticePlan::PlayCue,
    }
}

fn action_failed_text(notice: &ActionFailureNotice) -> NoticeText {
    let action = notice.action_name.clone();
    let reason = notice
        .reason
        .as_ref()
        .map(|reason| resolve_user_text(reason).inline());
    let body = match reason.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(reason) => tr!(
            "system_notice_action_failed_body_reason",
            action = action,
            reason = truncate_reason(reason, NOTICE_REASON_MAX_CHARS)
        ),
        None => tr!("system_notice_action_failed_body", action = action),
    };
    NoticeText {
        title: tr!("system_notice_action_failed_title"),
        body,
    }
}

fn truncate_reason(reason: &str, max_chars: usize) -> String {
    if reason.chars().count() <= max_chars {
        return reason.to_owned();
    }
    let mut kept: String = reason
        .chars()
        .take(max_chars.saturating_sub(TRUNCATION_MARK.len()))
        .collect();
    kept.push_str(TRUNCATION_MARK);
    kept
}

fn without_isolates(text: &str) -> String {
    text.chars()
        .filter(|c| *c != FLUENT_ISOLATE_START && *c != FLUENT_ISOLATE_END)
        .collect()
}

#[derive(Default)]
pub(crate) struct FallbackLog {
    reported: bool,
}

impl FallbackLog {
    pub(crate) fn first_failure(&mut self) -> bool {
        !std::mem::replace(&mut self.reported, true)
    }
}

pub(crate) fn start_system_notices(
    cx: &mut AsyncApp,
    policy: &NotificationPolicyHandle,
    port: Arc<dyn NotifyPort>,
    rt: Handle,
) {
    let Some(intents) = policy.take_intents() else {
        tracing::warn!("notification intents already claimed; system notices stay off");
        return;
    };
    cx.spawn(async move |cx| drain_intents(intents, port, rt, cx).await)
        .detach();
}

async fn drain_intents(
    mut intents: NotificationIntents,
    port: Arc<dyn NotifyPort>,
    rt: Handle,
    cx: &mut AsyncApp,
) {
    let mut fallback_log = FallbackLog::default();
    while let Some(intent) = intents.next().await {
        let plan = cx.update(|_| plan_for(&intent));
        match plan {
            NoticePlan::Show(text) => {
                if let Err(error) =
                    show_off_thread(&rt, Arc::clone(&port), text.desktop_notice()).await
                {
                    if fallback_log.first_failure() {
                        tracing::warn!(
                            error = %error,
                            "desktop notifications unavailable; notices fall back to in-app toasts"
                        );
                    }
                    cx.update(|cx| cx.push_toast(ToastKind::Error, text.toast_message()));
                }
            }
            NoticePlan::PlayCue => play_cue_detached(&rt),
        }
    }
}

pub(crate) async fn show_off_thread(
    rt: &Handle,
    port: Arc<dyn NotifyPort>,
    notice: DesktopNotice,
) -> Result<(), OsPortError> {
    let reply = crate::ui_base::async_bridge::on_runtime_blocking(rt, move || port.show(notice));
    reply
        .await
        .unwrap_or_else(|_| Err(OsPortError::OperationFailed("notice task ended".to_owned())))
}

fn play_cue_detached(rt: &Handle) {
    rt.spawn(async {
        if let Err(error) = play_on_default_output(alert_cue()).await {
            tracing::warn!(error = %error, "connection loss cue could not play");
        }
    });
}
