use std::sync::Arc;

use forge_audio::{alert_cue, play_on_default_output};
use forge_components::{PushToast, ToastKind, tr};
use forge_integration_lifecycle::{
    ActionFailureNotice, NotificationIntent, NotificationIntents, NotificationPolicyHandle,
};
use forge_registry::{DesktopNotice, NotifyPort, NotifyUrgency, RegistryError};
use gpui::AsyncApp;
use tokio::runtime::Handle;

use crate::user_text::resolve_user_text;

const NOTICE_REASON_MAX_CHARS: usize = 160;
const NOTICE_DISPLAY_MS: u32 = 8000;
const FLUENT_ISOLATE_START: char = '\u{2068}';
const FLUENT_ISOLATE_END: char = '\u{2069}';
const TRUNCATION_MARK: &str = "...";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeText {
    pub title: String,
    pub body: String,
}

impl NoticeText {
    pub fn toast_message(&self) -> String {
        tr!(
            "system_notice_toast",
            title = self.title.as_str(),
            body = self.body.as_str()
        )
    }

    pub fn desktop_notice(&self) -> DesktopNotice {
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
pub struct FallbackLog {
    reported: bool,
}

impl FallbackLog {
    pub fn first_failure(&mut self) -> bool {
        !std::mem::replace(&mut self.reported, true)
    }
}

pub fn start_system_notices(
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

pub async fn show_off_thread(
    rt: &Handle,
    port: Arc<dyn NotifyPort>,
    notice: DesktopNotice,
) -> Result<(), RegistryError> {
    let reply = crate::async_bridge::on_runtime_blocking(rt, move || port.show(notice));
    reply.await.unwrap_or_else(|_| {
        Err(RegistryError::OsOperationFailed(
            "notice task ended".to_owned(),
        ))
    })
}

fn play_cue_detached(rt: &Handle) {
    rt.spawn(async {
        if let Err(error) = play_on_default_output(alert_cue()).await {
            tracing::warn!(error = %error, "connection loss cue could not play");
        }
    });
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use forge_components::Toasts;
    use forge_events::{ActionDone, Event, EventSource, RunOutcome, TypedEvent};
    use forge_integration_lifecycle::{NotificationPreferences, spawn_notification_policy};
    use forge_storage::Language;
    use forge_types::ActionId;
    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{quiet_bus, settle_until};
    use forge_host::test_support::{pump, runtime};

    const ALL_ON: NotificationPreferences = NotificationPreferences {
        action_failure_notice: true,
        connection_loss_cue: true,
    };

    struct ScriptedPort {
        results: Mutex<VecDeque<Result<(), RegistryError>>>,
        seen: Mutex<Vec<DesktopNotice>>,
    }

    impl ScriptedPort {
        fn new(results: Vec<Result<(), RegistryError>>) -> Arc<Self> {
            Arc::new(Self {
                results: Mutex::new(results.into()),
                seen: Mutex::new(Vec::new()),
            })
        }

        fn seen_bodies(&self) -> Vec<String> {
            self.seen
                .lock()
                .unwrap()
                .iter()
                .map(|notice| notice.body.clone())
                .collect()
        }
    }

    impl NotifyPort for ScriptedPort {
        fn show(&self, notice: DesktopNotice) -> Result<(), RegistryError> {
            self.seen.lock().unwrap().push(notice);
            self.results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| Err(RegistryError::OsOperationFailed("unscripted".to_owned())))
        }
    }

    fn run_failed(name: &str) -> (Event, NotificationIntent) {
        let action_id = ActionId::new();
        let event = ActionDone {
            action_id,
            action_name: name.to_owned(),
            outcome: RunOutcome::Failed,
            total_ms: 0,
            manual_test: false,
            reason: Some("OBS is offline".to_owned()),
            reason_text: Some(forge_types::VerbatimText::new("OBS is offline").into()),
        }
        .into_event(EventSource::Core, None);
        let intent = NotificationIntent::ActionFailed(ActionFailureNotice {
            action_id,
            action_name: name.to_owned(),
            reason: Some(forge_types::VerbatimText::new("OBS is offline").into()),
        });
        (event, intent)
    }

    fn fallback_toast(intent: &NotificationIntent) -> (ToastKind, String) {
        match plan_for(intent) {
            NoticePlan::Show(text) => (ToastKind::Error, text.toast_message()),
            NoticePlan::PlayCue => panic!("expected a notice for {intent:?}"),
        }
    }

    fn toasts(cx: &mut TestAppContext) -> Vec<(ToastKind, String)> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|t| (t.kind, t.message.to_string()))
                .collect()
        })
    }

    fn drain_events_through(
        cx: &mut TestAppContext,
        port: Arc<ScriptedPort>,
        events: Vec<Event>,
        expected_toasts: usize,
    ) -> Vec<(ToastKind, String)> {
        install_language(Language::En);
        cx.executor().allow_parking();
        cx.update(|cx| cx.set_global(Toasts::new()));
        let rt = runtime();
        let bus = quiet_bus(&rt);
        let policy = rt.block_on(async {
            spawn_notification_policy(&bus, ALL_ON, &forge_net::TaskOwner::new())
        });
        start_system_notices(
            &mut cx.to_async(),
            &policy,
            port as Arc<dyn NotifyPort>,
            rt.handle().clone(),
        );
        pump(&rt);
        rt.block_on(async {
            for event in events {
                bus.publish(event);
            }
        });
        settle_until(cx, &rt, |cx| toasts(cx).len() >= expected_toasts);
        pump(&rt);
        cx.run_until_parked();
        toasts(cx)
    }

    #[gpui::test]
    fn rejected_desktop_notice_falls_back_to_one_error_toast(cx: &mut TestAppContext) {
        let port = ScriptedPort::new(vec![Err(RegistryError::OsServiceUnavailable(
            "no daemon".to_owned(),
        ))]);
        let (event, intent) = run_failed("Shoutout");

        let shown = drain_events_through(cx, Arc::clone(&port), vec![event], 1);

        assert_eq!(
            (port.seen_bodies().len(), shown),
            (1, vec![fallback_toast(&intent)])
        );
    }

    #[gpui::test]
    fn shown_desktop_notice_raises_no_toast(cx: &mut TestAppContext) {
        let port = ScriptedPort::new(vec![
            Ok(()),
            Err(RegistryError::OsOperationFailed("daemon gone".to_owned())),
        ]);
        let (shown_event, _) = run_failed("Alpha");
        let (rejected_event, rejected) = run_failed("Beta");

        let shown =
            drain_events_through(cx, Arc::clone(&port), vec![shown_event, rejected_event], 1);

        assert_eq!(
            (port.seen_bodies(), shown),
            (
                vec![
                    "Alpha - OBS is offline".to_owned(),
                    "Beta - OBS is offline".to_owned()
                ],
                vec![fallback_toast(&rejected)]
            )
        );
    }

    fn failed(action: &str, reason: Option<&str>) -> NotificationIntent {
        NotificationIntent::ActionFailed(ActionFailureNotice {
            action_id: ActionId::new(),
            action_name: action.to_owned(),
            reason: reason.map(|text| forge_types::VerbatimText::new(text).into()),
        })
    }

    fn shown(intent: &NotificationIntent) -> DesktopNotice {
        match plan_for(intent) {
            NoticePlan::Show(text) => text.desktop_notice(),
            NoticePlan::PlayCue => panic!("expected a notice for {intent:?}"),
        }
    }

    fn folded_body(lang: Language, count: u32) -> String {
        install_language(lang);
        shown(&NotificationIntent::ActionFailuresFolded { count }).body
    }

    mod action_failed {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::en(Language::En, "Action failed")]
        #[case::uk(Language::Uk, "Дія не виконалася")]
        fn title_reads_in_language(#[case] lang: Language, #[case] title: &str) {
            install_language(lang);

            assert_eq!(
                shown(&failed("Shoutout", Some("OBS is offline"))).title,
                title
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn body_carries_action_with_reason(#[case] lang: Language) {
            install_language(lang);

            assert_eq!(
                shown(&failed("Shoutout", Some("OBS is offline"))).body,
                "Shoutout - OBS is offline"
            );
        }

        #[rstest]
        #[case::en_no_reason(Language::En, None, "Shoutout did not finish.")]
        #[case::en_empty_reason(Language::En, Some(""), "Shoutout did not finish.")]
        #[case::en_blank_reason(Language::En, Some("   \n\t"), "Shoutout did not finish.")]
        #[case::uk_no_reason(Language::Uk, None, "Shoutout не завершилася.")]
        #[case::uk_empty_reason(Language::Uk, Some(""), "Shoutout не завершилася.")]
        #[case::uk_blank_reason(Language::Uk, Some("   \n\t"), "Shoutout не завершилася.")]
        fn uses_reasonless_body_without_usable_reason(
            #[case] lang: Language,
            #[case] reason: Option<&str>,
            #[case] expected: &str,
        ) {
            install_language(lang);

            assert_eq!(shown(&failed("Shoutout", reason)).body, expected);
        }

        #[test]
        fn trims_reason_before_display() {
            install_language(Language::En);

            assert_eq!(
                shown(&failed("Shoutout", Some("  OBS is offline \n"))).body,
                "Shoutout - OBS is offline"
            );
        }

        #[test]
        fn truncates_reason_over_notice_limit() {
            install_language(Language::En);
            let over_limit = "є".repeat(NOTICE_REASON_MAX_CHARS + 1);

            assert_eq!(
                shown(&failed("A", Some(&over_limit))).body,
                format!(
                    "A - {}...",
                    "є".repeat(NOTICE_REASON_MAX_CHARS - TRUNCATION_MARK.len())
                )
            );
        }
    }

    mod folded_notice {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::en_one(Language::En, 1, "1 more action failed. See the event log.")]
        #[case::en_two(Language::En, 2, "2 more actions failed. See the event log.")]
        #[case::en_zero(Language::En, 0, "0 more actions failed. See the event log.")]
        #[case::uk_one(Language::Uk, 1, "Ще 1 дія не виконалася. Перегляньте журнал подій.")]
        #[case::uk_twenty_one(
            Language::Uk,
            21,
            "Ще 21 дія не виконалася. Перегляньте журнал подій."
        )]
        #[case::uk_few(Language::Uk, 3, "Ще 3 дії не виконалися. Перегляньте журнал подій.")]
        #[case::uk_twenty_two(
            Language::Uk,
            22,
            "Ще 22 дії не виконалися. Перегляньте журнал подій."
        )]
        #[case::uk_many(Language::Uk, 5, "Ще 5 дій не виконалися. Перегляньте журнал подій.")]
        #[case::uk_eleven(Language::Uk, 11, "Ще 11 дій не виконалися. Перегляньте журнал подій.")]
        #[case::uk_twelve(Language::Uk, 12, "Ще 12 дій не виконалися. Перегляньте журнал подій.")]
        fn body_picks_plural_form(
            #[case] lang: Language,
            #[case] count: u32,
            #[case] expected: &str,
        ) {
            assert_eq!(folded_body(lang, count), expected);
        }

        #[rstest]
        #[case::en(Language::En, "More actions failed")]
        #[case::uk(Language::Uk, "Не виконалися й інші дії")]
        fn title_reads_in_language(#[case] lang: Language, #[case] title: &str) {
            install_language(lang);

            assert_eq!(
                shown(&NotificationIntent::ActionFailuresFolded { count: 2 }).title,
                title
            );
        }
    }

    mod truncate_reason {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::ascii("a")]
        #[case::cyrillic("є")]
        #[case::emoji("🎮")]
        fn keeps_reason_at_limit(#[case] unit: &str) {
            let reason = unit.repeat(8);

            assert_eq!(truncate_reason(&reason, 8), reason);
        }

        #[rstest]
        #[case::ascii("a")]
        #[case::cyrillic("є")]
        #[case::emoji("🎮")]
        fn ends_with_mark_at_limit_length_one_over_limit(#[case] unit: &str) {
            assert_eq!(
                truncate_reason(&unit.repeat(9), 8),
                format!("{}...", unit.repeat(5))
            );
        }

        #[test]
        fn yields_only_mark_when_limit_below_mark_length() {
            assert_eq!(truncate_reason("abcdef", 2), "...");
        }
    }

    const ISOLATED: &str = "\u{2068}Shout\u{2069}out";

    #[rstest::rstest]
    #[case::en_failure_with_reason(Language::En, failed(ISOLATED, Some(ISOLATED)))]
    #[case::en_failure_without_reason(Language::En, failed(ISOLATED, None))]
    #[case::en_folded(Language::En, NotificationIntent::ActionFailuresFolded { count: 3 })]
    #[case::uk_failure_with_reason(Language::Uk, failed(ISOLATED, Some(ISOLATED)))]
    #[case::uk_failure_without_reason(Language::Uk, failed(ISOLATED, None))]
    #[case::uk_folded(Language::Uk, NotificationIntent::ActionFailuresFolded { count: 3 })]
    fn desktop_notice_contains_no_fluent_isolate_marks(
        #[case] lang: Language,
        #[case] intent: NotificationIntent,
    ) {
        install_language(lang);

        let notice = shown(&intent);
        let text = format!("{}{}", notice.title, notice.body);

        assert!(!text.contains([FLUENT_ISOLATE_START, FLUENT_ISOLATE_END]));
    }

    #[test]
    fn connection_loss_cue_plans_cue_instead_of_notice() {
        install_language(Language::En);
        let intent = NotificationIntent::ConnectionLossCue {
            platform_ids: vec!["twitch".to_owned(), "kick".to_owned()],
        };

        assert_eq!(plan_for(&intent), NoticePlan::PlayCue);
    }

    #[test]
    fn fallback_log_reports_only_first_failure_of_session() {
        let mut log = FallbackLog::default();

        let reports: Vec<bool> = (0..3).map(|_| log.first_failure()).collect();

        assert_eq!(reports, [true, false, false]);
    }
}
