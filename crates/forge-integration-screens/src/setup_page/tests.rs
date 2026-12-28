use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use forge_components::{InputEvent, ToastKind, Toasts, tr};
use forge_platform_core::{
    IntegrationSetup, QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SecretReveal,
    SetupActionText, SetupDeclaration, SetupFailure, SetupForgetTexts, SetupFragment,
    SetupFragmentTone, SetupGuide, SetupGuideStep, SetupSecret, SetupStep, SetupSuccess,
    SetupTarget, SetupTargetChoice, SetupTargetTexts, StoredSetup,
};
use forge_storage::Language;
use forge_types::{IntegrationId, UserText, VerbatimText};
use gpui::{Entity, TestAppContext, VisualTestContext};
use rstest::rstest;

use super::form::AttemptStatus;
use super::*;
use crate::test_support::{
    LaidOutText, ScriptedSetup, alive_tasks, install_language, install_presentation,
    open_under_root, pump, pump_until, runtime, settle_until, settle_until_tasks_drain_to,
    shown_texts,
};

pub(super) const SCRIPTED: &str = "scripted";
const HOST: &str = "host";
const PORT: &str = "port";
const TOKEN: &str = "token";
const PASTED: &str = "pasted-token";
const SAVED_TARGET: &str = "jar-saved";
const OTHER_TARGET: &str = "jar-other";
const PROMPT: &str = "Allow the plugin inside the app";
const SUBTITLE: &str = "Talks to the app on this computer";
const FIRST_ATTEMPT_HINT: &str = "The first attempt asks for approval";
const NONE_AVAILABLE: &str = "This account has no jars";
const TARGET_LABEL: &str = "Jar";
const SHOWN_TARGET_LABEL: &str = "JAR";
const TARGET_HINT: &str = "Load the jars of this token";
const LOAD_IDLE: &str = "Load jars";
const LOAD_BUSY: &str = "Loading jars";
const CONFIRM: &str = "Use this jar";
const FORGET_BODY: &str = "Donations stop arriving until you pick a jar again";

pub(super) fn text(value: &str) -> UserText {
    VerbatimText::new(value).into()
}

pub(super) fn plain_field(key: &str, kind: QuickActionFieldKind) -> QuickActionField {
    QuickActionField {
        key: key.to_owned(),
        label: text(key),
        kind,
        default: None,
        placeholder: None,
        hint: None,
        required: false,
        reads_current: false,
    }
}

fn endpoint_field(key: &str) -> SetupField {
    SetupField {
        field: plain_field(key, QuickActionFieldKind::Text),
        secret: None,
        link: None,
    }
}

fn token_field(blank_keeps_stored: bool, reveal: SecretReveal) -> SetupField {
    SetupField {
        field: plain_field(TOKEN, QuickActionFieldKind::Text).required(),
        secret: Some(SetupSecret {
            reveal,
            blank_keeps_stored,
        }),
        link: None,
    }
}

fn endpoint_declaration() -> SetupDeclaration {
    SetupDeclaration {
        fields: vec![endpoint_field(HOST), endpoint_field(PORT)],
        probes: true,
        ..SetupDeclaration::default()
    }
}

fn token_declaration(blank_keeps_stored: bool) -> SetupDeclaration {
    SetupDeclaration {
        fields: vec![token_field(blank_keeps_stored, SecretReveal::PresenceOnly)],
        probes: true,
        forgets: true,
        ..SetupDeclaration::default()
    }
}

fn target_texts() -> SetupTargetTexts {
    SetupTargetTexts {
        label: text(TARGET_LABEL),
        hint: text(TARGET_HINT),
        load: SetupActionText {
            idle: text(LOAD_IDLE),
            busy: text(LOAD_BUSY),
        },
        confirm: text(CONFIRM),
        forget_body: text(FORGET_BODY),
    }
}

fn target_declaration() -> SetupDeclaration {
    SetupDeclaration {
        target_choice: Some(SetupTargetChoice {
            none_available: text(NONE_AVAILABLE),
            texts: Some(target_texts()),
        }),
        ..token_declaration(true)
    }
}

fn stored_token() -> StoredSetup {
    StoredSetup {
        stored_secrets: BTreeSet::from([TOKEN.to_owned()]),
        target: Some(SAVED_TARGET.to_owned()),
        ..StoredSetup::default()
    }
}

const REMOVE_ACTION: &str = "Remove saved password";
const REMOVE_TITLE: &str = "Remove it now?";
const REMOVE_BODY: &str = "The app disconnects";
const REMOVE_DONE: &str = "Password is gone";
const REMOVE_FAILED: &str = "Password stayed";

fn forget_texts() -> SetupForgetTexts {
    SetupForgetTexts {
        action: text(REMOVE_ACTION),
        title: text(REMOVE_TITLE),
        body: text(REMOVE_BODY),
        done: text(REMOVE_DONE),
        failed: text(REMOVE_FAILED),
    }
}

fn worded_declaration() -> SetupDeclaration {
    SetupDeclaration {
        forget_texts: Some(forget_texts()),
        ..target_declaration()
    }
}

fn optional_secret_declaration() -> SetupDeclaration {
    let mut password = token_field(false, SecretReveal::PresenceOnly);
    password.field.required = false;
    SetupDeclaration {
        fields: vec![endpoint_field(HOST), password],
        forgets: true,
        ..SetupDeclaration::default()
    }
}

fn target(id: &str) -> SetupTarget {
    SetupTarget {
        id: id.to_owned(),
        title: text(id),
        details: Vec::new(),
    }
}

fn listing(ids: &[&str]) -> SetupStep {
    SetupStep::ChooseTarget {
        targets: ids.iter().map(|id| target(id)).collect(),
    }
}

fn failed_on(field: Option<&str>) -> SetupStep {
    SetupStep::Failed(SetupFailure {
        message: text("refused"),
        field: field.map(str::to_owned),
    })
}

pub(super) struct Mounted {
    pub(super) page: Entity<SetupPage>,
    pub(super) setup: Arc<ScriptedSetup>,
    pub(super) rt: tokio::runtime::Runtime,
}

pub(super) fn launch(
    setup: &Arc<ScriptedSetup>,
    rt: &tokio::runtime::Runtime,
    mode: SetupMode,
) -> SetupLaunch {
    SetupLaunch {
        integration: IntegrationId::new(SCRIPTED),
        setup: Arc::clone(setup) as Arc<dyn IntegrationSetup>,
        rt_handle: rt.handle().clone(),
        mode,
        offers_disconnect: false,
    }
}

pub(super) fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
    cx.run_until_parked();
    pump(rt);
    cx.run_until_parked();
}

pub(super) fn mounted_in(
    cx: &mut TestAppContext,
    setup: ScriptedSetup,
    mode: SetupMode,
) -> Mounted {
    install_presentation(cx);
    install_language(Language::En);
    cx.update(|cx| cx.set_global(Toasts::new()));
    let rt = runtime();
    let setup = setup.shared();
    let page = cx.new(|cx| SetupPage::new(launch(&setup, &rt, mode), cx));
    settle(cx, &rt);
    Mounted { page, setup, rt }
}

pub(super) fn mounted(cx: &mut TestAppContext, setup: ScriptedSetup) -> Mounted {
    mounted_in(cx, setup, SetupMode::Connect)
}

fn typed(cx: &mut TestAppContext, mounted: &Mounted, key: &str, value: &str) {
    let input = mounted.page.read_with(cx, |page, _| {
        page.inputs
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.input.clone())
    });
    let Some(input) = input else {
        panic!("no input for {key}");
    };
    input.update(cx, |input, cx| {
        input.set_content(value.to_owned(), cx);
        cx.emit(InputEvent::Changed(value.to_owned().into()));
    });
    cx.run_until_parked();
}

fn content_of(cx: &mut TestAppContext, mounted: &Mounted, key: &str) -> Option<String> {
    mounted.page.read_with(cx, |page, cx| {
        page.inputs
            .iter()
            .find(|field| field.key == key)
            .map(|field| field.input.read(cx).content().to_owned())
    })
}

fn submitted(cx: &mut TestAppContext, setup: ScriptedSetup) -> Mounted {
    let mounted = mounted(cx, setup);
    mounted.page.update(cx, |page, cx| page.on_submit(cx));
    settle(cx, &mounted.rt);
    mounted
}

fn tested(cx: &mut TestAppContext, mounted: &Mounted) {
    mounted.page.update(cx, |page, cx| page.on_test(cx));
    settle_until(cx, &mounted.rt, |cx| {
        mounted.page.read_with(cx, |page, _| page.is_idle())
    });
}

fn status_title(cx: &mut TestAppContext, mounted: &Mounted) -> Option<String> {
    mounted.page.read_with(cx, |page, _| match &page.status {
        Some(
            AttemptStatus::Success { title, .. }
            | AttemptStatus::Failure { title, .. }
            | AttemptStatus::AwaitingOutside { title, .. },
        )
        | Some(AttemptStatus::Busy(title)) => Some(title.clone()),
        None => None,
    })
}

fn status_detail(cx: &mut TestAppContext, mounted: &Mounted) -> Option<String> {
    mounted.page.read_with(cx, |page, _| match &page.status {
        Some(AttemptStatus::Failure { detail, .. }) => Some(detail.clone()),
        Some(AttemptStatus::Success { detail, .. }) => detail.clone(),
        Some(AttemptStatus::AwaitingOutside { prompt, .. }) => Some(prompt.clone()),
        _ => None,
    })
}

fn picked(cx: &mut TestAppContext, mounted: &Mounted) -> Option<String> {
    mounted
        .page
        .read_with(cx, |page, _| page.targets.picked.clone())
}

fn with_probe_failing_on(field: Option<&'static str>) -> ScriptedSetup {
    ScriptedSetup::declaring(endpoint_declaration()).probes(failed_on(field))
}

mod commit {
    use super::*;

    mod cancel {
        use super::*;

        #[gpui::test]
        fn returns_page_to_idle(cx: &mut TestAppContext) {
            let mounted = submitted(
                cx,
                ScriptedSetup::declaring(endpoint_declaration()).commits([SetupStep::Busy]),
            );

            mounted.page.update(cx, |page, cx| page.on_submit(cx));

            mounted.page.read_with(cx, |page, _| {
                assert!(page.is_idle() && page.status.is_none());
            });
        }

        #[gpui::test]
        fn drops_commit_progress(cx: &mut TestAppContext) {
            let mounted = submitted(
                cx,
                ScriptedSetup::declaring(endpoint_declaration()).commits([SetupStep::Busy]),
            );

            mounted.page.update(cx, |page, cx| page.on_submit(cx));
            cx.run_until_parked();

            pump_until(&mounted.rt, || mounted.setup.commit_dropped());
        }
    }

    #[gpui::test]
    fn closing_page_drops_commit_progress(cx: &mut TestAppContext) {
        let Mounted { page, setup, rt } = submitted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).commits([SetupStep::Busy]),
        );

        drop(page);
        cx.update(|_| {});
        cx.run_until_parked();

        pump_until(&rt, || setup.commit_dropped());
    }

    #[gpui::test]
    fn submitting_while_test_runs_starts_no_attempt(cx: &mut TestAppContext) {
        let mounted = mounted(cx, ScriptedSetup::declaring(endpoint_declaration()));
        mounted.page.update(cx, |page, cx| page.on_test(cx));

        mounted.page.update(cx, |page, cx| page.on_submit(cx));
        settle(cx, &mounted.rt);

        assert!(mounted.setup.committed_drafts().is_empty());
    }

    #[gpui::test]
    fn awaiting_outside_shows_approval_prompt(cx: &mut TestAppContext) {
        let mounted = submitted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).commits([
                SetupStep::Busy,
                SetupStep::AwaitingOutside {
                    prompt: text(PROMPT),
                },
            ]),
        );

        assert_eq!(status_detail(cx, &mounted).as_deref(), Some(PROMPT));
    }

    #[gpui::test]
    fn awaiting_outside_title_names_service(cx: &mut TestAppContext) {
        let mounted = submitted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).commits([
                SetupStep::Busy,
                SetupStep::AwaitingOutside {
                    prompt: text(PROMPT),
                },
            ]),
        );

        assert_eq!(
            status_title(cx, &mounted),
            Some(tr!("integration_setup_awaiting_title", service = SCRIPTED))
        );
    }

    #[gpui::test]
    fn success_emits_setup_committed(cx: &mut TestAppContext) {
        let committed = Rc::new(Cell::new(false));
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).commits([
                SetupStep::Busy,
                SetupStep::Succeeded(SetupSuccess::default()),
            ]),
        );
        let seen = Rc::clone(&committed);
        let _subscription = cx.update(|cx| {
            cx.subscribe(&mounted.page, move |_, _: &SetupCommitted, _| {
                seen.set(true);
            })
        });

        mounted.page.update(cx, |page, cx| page.on_submit(cx));
        settle(cx, &mounted.rt);

        assert!(committed.get());
    }

    #[gpui::test]
    fn success_toasts_its_lines(cx: &mut TestAppContext) {
        let _mounted = submitted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).commits([SetupStep::Succeeded(
                SetupSuccess {
                    lines: vec![text("Connected"), text("v30")],
                    saved_target: None,
                },
            )]),
        );

        let toasts = cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Success)
                .map(|toast| toast.message.to_string())
                .collect::<Vec<_>>()
        });
        assert_eq!(toasts, vec!["Connected · v30".to_owned()]);
    }

    #[rstest]
    #[case::field_named(Some(HOST), "integration_setup_error_title")]
    #[case::no_field(None, "integration_setup_failed")]
    fn failure_title_follows_failure_field(
        #[case] field: Option<&'static str>,
        #[case] expected: &str,
    ) {
        let mut cx = TestAppContext::single();
        let mounted = submitted(
            &mut cx,
            ScriptedSetup::declaring(endpoint_declaration())
                .commits([SetupStep::Busy, failed_on(field)]),
        );

        assert_eq!(status_title(&mut cx, &mounted), Some(tr!(expected)));
    }

    #[gpui::test]
    fn target_listing_during_commit_returns_page_to_idle(cx: &mut TestAppContext) {
        let mounted = submitted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration())
                .commits([SetupStep::Busy, listing(&[OTHER_TARGET])]),
        );

        mounted.page.read_with(cx, |page, _| {
            assert!(page.is_idle() && page.status.is_none());
        });
    }
}

mod probe {
    use super::*;

    #[rstest]
    #[case::succeeded(
        ScriptedSetup::declaring(endpoint_declaration())
            .probes(SetupStep::Succeeded(SetupSuccess::default())),
        "integration_setup_test_successful"
    )]
    #[case::failed_without_field(with_probe_failing_on(None), "integration_setup_test_failed")]
    #[case::failed_on_field(with_probe_failing_on(Some(PORT)), "integration_setup_error_title")]
    fn outcome_title_follows_probe_result(#[case] setup: ScriptedSetup, #[case] expected: &str) {
        let mut cx = TestAppContext::single();
        let mounted = mounted(&mut cx, setup);

        tested(&mut cx, &mounted);

        assert_eq!(status_title(&mut cx, &mounted), Some(tr!(expected)));
    }

    #[gpui::test]
    fn success_detail_joins_its_lines(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).probes(SetupStep::Succeeded(
                SetupSuccess {
                    lines: vec![text("OBS 30.1"), text("WebSocket 5.4")],
                    saved_target: None,
                },
            )),
        );

        tested(cx, &mounted);

        assert_eq!(
            status_detail(cx, &mounted).as_deref(),
            Some("OBS 30.1 · WebSocket 5.4")
        );
    }

    #[gpui::test]
    fn empty_listing_reports_none_available(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration())
                .storing(stored_token())
                .probes(listing(&[])),
        );

        tested(cx, &mounted);

        assert_eq!(status_detail(cx, &mounted).as_deref(), Some(NONE_AVAILABLE));
    }

    #[gpui::test]
    fn picking_target_while_testing_is_ignored(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration())
                .storing(stored_token())
                .probes(listing(&[SAVED_TARGET, OTHER_TARGET])),
        );
        tested(cx, &mounted);

        mounted.page.update(cx, |page, cx| {
            page.on_test(cx);
            page.on_pick_target(OTHER_TARGET.to_owned(), cx);
        });

        assert_eq!(picked(cx, &mounted).as_deref(), Some(SAVED_TARGET));
    }

    #[gpui::test]
    fn testing_state_uses_declared_busy_text(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration()).storing(stored_token()),
        );

        mounted.page.update(cx, |page, cx| page.on_test(cx));

        assert_eq!(status_title(cx, &mounted).as_deref(), Some(LOAD_BUSY));
    }
}

mod gating {
    use super::*;

    #[rstest]
    #[case::pasted_token(token_declaration(false), StoredSetup::default(), PASTED, true)]
    #[case::stored_token_reusable(token_declaration(true), stored_token(), "", true)]
    #[case::stored_token_not_reusable(token_declaration(false), stored_token(), "", false)]
    #[case::nothing_stored_or_pasted(token_declaration(true), StoredSetup::default(), "", false)]
    #[case::whitespace_token(token_declaration(false), StoredSetup::default(), "  ", false)]
    fn probe_needs_typed_or_reusable_secret(
        #[case] declaration: SetupDeclaration,
        #[case] stored: StoredSetup,
        #[case] token: &str,
        #[case] expected: bool,
    ) {
        let mut cx = TestAppContext::single();
        let mounted = mounted(
            &mut cx,
            ScriptedSetup::declaring(declaration).storing(stored),
        );
        typed(&mut cx, &mounted, TOKEN, token);

        assert_eq!(
            mounted.page.read_with(&cx, |page, cx| page.can_test(cx)),
            expected
        );
    }

    #[rstest]
    #[case::whitespace("   ", false)]
    #[case::pasted(PASTED, true)]
    fn commit_needs_typed_required_secret(#[case] token: &str, #[case] expected: bool) {
        let mut cx = TestAppContext::single();
        let mounted = mounted(
            &mut cx,
            ScriptedSetup::declaring(token_declaration(false)).storing(stored_token()),
        );
        typed(&mut cx, &mounted, TOKEN, token);

        assert_eq!(
            mounted.page.read_with(&cx, |page, cx| page.can_commit(cx)),
            expected
        );
    }

    #[gpui::test]
    fn running_probe_blocks_probe_and_commit(cx: &mut TestAppContext) {
        let mounted = mounted(cx, ScriptedSetup::declaring(token_declaration(false)));
        typed(cx, &mounted, TOKEN, PASTED);

        mounted.page.update(cx, |page, cx| page.on_test(cx));

        assert_eq!(
            mounted
                .page
                .read_with(cx, |page, cx| (page.can_test(cx), page.can_commit(cx))),
            (false, false)
        );
    }

    #[gpui::test]
    fn editing_secret_drops_targets_listed_from_pasted_secret(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration()).probes(listing(&[OTHER_TARGET])),
        );
        typed(cx, &mounted, TOKEN, PASTED);
        tested(cx, &mounted);

        typed(cx, &mounted, TOKEN, "pasted-token-edited");

        assert!(
            mounted
                .page
                .read_with(cx, |page, _| page.targets.offered.is_empty())
        );
    }

    #[gpui::test]
    fn editing_secret_clears_shown_outcome(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(token_declaration(false)).probes(failed_on(None)),
        );
        typed(cx, &mounted, TOKEN, PASTED);
        tested(cx, &mounted);

        typed(cx, &mounted, TOKEN, "pasted-token-edited");

        assert_eq!(status_title(cx, &mounted), None);
    }
}

mod target_commit {
    use super::*;

    #[gpui::test]
    fn stored_listing_commits_picked_target_without_secret(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration())
                .storing(stored_token())
                .probes(listing(&[SAVED_TARGET, OTHER_TARGET])),
        );
        tested(cx, &mounted);
        mounted.page.update(cx, |page, cx| {
            page.on_pick_target(OTHER_TARGET.to_owned(), cx)
        });

        mounted.page.update(cx, |page, cx| page.on_submit(cx));
        settle(cx, &mounted.rt);

        let drafts = mounted.setup.committed_drafts();
        assert_eq!(
            drafts
                .iter()
                .map(|draft| (draft.target.as_deref(), draft.text(TOKEN)))
                .collect::<Vec<_>>(),
            vec![(Some(OTHER_TARGET), "")]
        );
    }

    #[gpui::test]
    fn pasted_listing_commits_typed_secret(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration())
                .storing(stored_token())
                .probes(listing(&[SAVED_TARGET])),
        );
        typed(cx, &mounted, TOKEN, PASTED);
        tested(cx, &mounted);

        mounted.page.update(cx, |page, cx| page.on_submit(cx));
        settle(cx, &mounted.rt);

        let drafts = mounted.setup.committed_drafts();
        assert_eq!(
            drafts
                .iter()
                .map(|draft| (draft.target.as_deref(), draft.text(TOKEN)))
                .collect::<Vec<_>>(),
            vec![(Some(SAVED_TARGET), PASTED)]
        );
    }
}

mod forget {
    use super::*;

    fn forgetting(cx: &mut TestAppContext, setup: ScriptedSetup) -> Mounted {
        let mounted = mounted(cx, setup.storing(stored_token()));
        mounted.page.update(cx, |page, cx| {
            page.request_forget(cx);
            page.confirm_forget(cx);
        });
        settle_until(cx, &mounted.rt, |cx| {
            mounted.page.read_with(cx, |page, _| page.is_idle())
        });
        mounted
    }

    #[gpui::test]
    fn unrequested_confirm_forgets_nothing(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration()).storing(stored_token()),
        );
        let background_tasks = alive_tasks(&mounted.rt);

        mounted.page.update(cx, |page, cx| page.confirm_forget(cx));
        settle_until_tasks_drain_to(cx, &mounted.rt, background_tasks);

        assert_eq!(mounted.setup.forget_calls(), 0);
    }

    #[gpui::test]
    fn confirmed_forget_drops_stored_secret(cx: &mut TestAppContext) {
        let mounted = forgetting(cx, ScriptedSetup::declaring(target_declaration()));

        assert!(
            !mounted
                .page
                .read_with(cx, |page, _| page.has_stored_secret())
        );
    }

    #[gpui::test]
    fn confirmed_forget_drops_saved_target(cx: &mut TestAppContext) {
        let mounted = forgetting(cx, ScriptedSetup::declaring(target_declaration()));

        assert_eq!(
            mounted
                .page
                .read_with(cx, |page, _| page.targets.shown().cloned()),
            None
        );
    }

    #[gpui::test]
    fn confirmed_forget_reports_removal(cx: &mut TestAppContext) {
        let mounted = forgetting(cx, ScriptedSetup::declaring(target_declaration()));

        assert_eq!(
            status_title(cx, &mounted),
            Some(tr!("integration_setup_forgotten"))
        );
    }

    #[gpui::test]
    fn failed_forget_keeps_stored_secret(cx: &mut TestAppContext) {
        let mounted = forgetting(
            cx,
            ScriptedSetup::declaring(target_declaration())
                .forgets_with(Err(SetupFailure::new(text("vault is read-only")))),
        );

        assert!(
            mounted
                .page
                .read_with(cx, |page, _| page.has_stored_secret())
        );
    }

    #[gpui::test]
    fn failed_forget_reports_failure(cx: &mut TestAppContext) {
        let mounted = forgetting(
            cx,
            ScriptedSetup::declaring(target_declaration())
                .forgets_with(Err(SetupFailure::new(text("vault is read-only")))),
        );

        assert_eq!(
            status_title(cx, &mounted),
            Some(tr!("integration_setup_forget_failed"))
        );
    }

    fn saved_password() -> StoredSetup {
        StoredSetup {
            values: BTreeMap::from([
                (
                    HOST.to_owned(),
                    QuickActionFieldValue::Text("saved-host".to_owned()),
                ),
                (
                    TOKEN.to_owned(),
                    QuickActionFieldValue::Text("saved-password".to_owned()),
                ),
            ]),
            ..stored_token()
        }
    }

    #[gpui::test]
    fn submit_after_confirmed_forget_sends_blank_secret(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(optional_secret_declaration()).storing(saved_password()),
        );
        mounted.page.update(cx, |page, cx| {
            page.request_forget(cx);
            page.confirm_forget(cx);
        });
        settle_until(cx, &mounted.rt, |cx| {
            mounted.page.read_with(cx, |page, _| page.is_idle())
        });

        mounted.page.update(cx, |page, cx| page.on_submit(cx));
        settle(cx, &mounted.rt);

        let drafts = mounted.setup.committed_drafts();
        assert_eq!(
            drafts
                .iter()
                .map(|draft| (draft.text(HOST), draft.text(TOKEN)))
                .collect::<Vec<_>>(),
            vec![("saved-host", "")]
        );
    }

    #[rstest]
    #[case::done(Ok(()), REMOVE_DONE)]
    #[case::failed(Err(SetupFailure::new(text("vault is read-only"))), REMOVE_FAILED)]
    fn declared_texts_word_forget_status(
        #[case] outcome: forge_platform_core::SetupOutcome<()>,
        #[case] expected: &str,
    ) {
        let mut cx = TestAppContext::single();

        let mounted = forgetting(
            &mut cx,
            ScriptedSetup::declaring(worded_declaration()).forgets_with(outcome),
        );

        assert_eq!(status_title(&mut cx, &mounted).as_deref(), Some(expected));
    }

    #[gpui::test]
    fn forget_request_without_stored_secret_is_ignored(cx: &mut TestAppContext) {
        let mounted = mounted(cx, ScriptedSetup::declaring(target_declaration()));

        mounted.page.update(cx, |page, cx| page.request_forget(cx));

        assert!(!mounted.page.read_with(cx, |page, _| page.forget_pending));
    }

    #[gpui::test]
    fn cancelled_forget_leaves_nothing_pending(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(target_declaration()).storing(stored_token()),
        );

        mounted.page.update(cx, |page, cx| {
            page.request_forget(cx);
            page.cancel_forget(cx);
        });

        assert!(!mounted.page.read_with(cx, |page, _| page.forget_pending));
    }
}

mod rejected_field {
    use super::*;

    #[derive(Clone, Copy)]
    enum Attempt {
        Test,
        Connect,
    }

    fn start(cx: &mut TestAppContext, mounted: &Mounted, attempt: Attempt) {
        mounted.page.update(cx, |page, cx| match attempt {
            Attempt::Test => page.on_test(cx),
            Attempt::Connect => page.on_submit(cx),
        });
        settle(cx, &mounted.rt);
    }

    fn marked(cx: &mut TestAppContext, mounted: &Mounted) -> Option<String> {
        mounted
            .page
            .read_with(cx, |page, _| page.rejected_field().map(str::to_owned))
    }

    fn rejected_by(cx: &mut TestAppContext, setup: ScriptedSetup, attempt: Attempt) -> Mounted {
        let mounted = mounted(cx, setup);
        start(cx, &mounted, attempt);
        mounted
    }

    fn connect_rejecting_host() -> ScriptedSetup {
        ScriptedSetup::declaring(endpoint_declaration()).commits([failed_on(Some(HOST))])
    }

    #[rstest]
    #[case::by_probe(with_probe_failing_on(Some(HOST)), Attempt::Test)]
    #[case::by_commit(connect_rejecting_host(), Attempt::Connect)]
    fn failure_marks_named_field(#[case] setup: ScriptedSetup, #[case] attempt: Attempt) {
        let mut cx = TestAppContext::single();

        let mounted = rejected_by(&mut cx, setup, attempt);

        assert_eq!(marked(&mut cx, &mounted).as_deref(), Some(HOST));
    }

    #[gpui::test]
    fn editing_marked_field_clears_mark(cx: &mut TestAppContext) {
        let mounted = rejected_by(cx, with_probe_failing_on(Some(HOST)), Attempt::Test);

        typed(cx, &mounted, HOST, "studio.lan");

        assert_eq!(marked(cx, &mounted), None);
    }

    #[gpui::test]
    fn editing_other_field_keeps_mark(cx: &mut TestAppContext) {
        let mounted = rejected_by(cx, with_probe_failing_on(Some(HOST)), Attempt::Test);

        typed(cx, &mounted, PORT, "4455");

        assert_eq!(marked(cx, &mounted).as_deref(), Some(HOST));
    }

    #[rstest]
    #[case::test_after_failed_connect(connect_rejecting_host(), Attempt::Connect, Attempt::Test)]
    #[case::connect_after_failed_test(
        with_probe_failing_on(Some(HOST)),
        Attempt::Test,
        Attempt::Connect
    )]
    fn new_attempt_clears_mark(
        #[case] setup: ScriptedSetup,
        #[case] failing: Attempt,
        #[case] next: Attempt,
    ) {
        let mut cx = TestAppContext::single();
        let mounted = rejected_by(&mut cx, setup, failing);

        start(&mut cx, &mounted, next);

        assert_eq!(marked(&mut cx, &mounted), None);
    }
}

mod stored_read_back {
    use super::*;

    #[rstest]
    #[case::text(QuickActionFieldValue::Text("studio.lan".to_owned()), Some("studio.lan"))]
    #[case::int(QuickActionFieldValue::Int(8001), Some("8001"))]
    #[case::toggle(QuickActionFieldValue::Toggle(true), None)]
    fn input_text_renders_stored_value(
        #[case] value: QuickActionFieldValue,
        #[case] expected: Option<&str>,
    ) {
        assert_eq!(input_text(&value).as_deref(), expected);
    }

    #[gpui::test]
    fn stored_values_fill_their_inputs(cx: &mut TestAppContext) {
        let mounted = mounted(
            cx,
            ScriptedSetup::declaring(endpoint_declaration()).storing(StoredSetup {
                values: BTreeMap::from([
                    (
                        HOST.to_owned(),
                        QuickActionFieldValue::Text("studio.lan".to_owned()),
                    ),
                    (PORT.to_owned(), QuickActionFieldValue::Int(4455)),
                ]),
                ..StoredSetup::default()
            }),
        );

        assert_eq!(
            (
                content_of(cx, &mounted, HOST),
                content_of(cx, &mounted, PORT)
            ),
            (Some("studio.lan".to_owned()), Some("4455".to_owned()))
        );
    }
}

mod lacks_required_secret {
    use super::*;

    fn optional_token() -> SetupDeclaration {
        SetupDeclaration {
            fields: vec![SetupField {
                field: plain_field(TOKEN, QuickActionFieldKind::Text),
                ..token_field(false, SecretReveal::StoredValue)
            }],
            ..SetupDeclaration::default()
        }
    }

    fn required_plain() -> SetupDeclaration {
        SetupDeclaration {
            fields: vec![SetupField {
                field: plain_field(HOST, QuickActionFieldKind::Text).required(),
                ..endpoint_field(HOST)
            }],
            ..SetupDeclaration::default()
        }
    }

    #[rstest]
    #[case::required_secret_missing(token_declaration(false), StoredSetup::default(), true)]
    #[case::required_secret_stored(token_declaration(false), stored_token(), false)]
    #[case::optional_secret_missing(optional_token(), StoredSetup::default(), false)]
    #[case::required_plain_field_missing(required_plain(), StoredSetup::default(), false)]
    fn reports_missing_required_secret(
        #[case] declaration: SetupDeclaration,
        #[case] stored: StoredSetup,
        #[case] expected: bool,
    ) {
        assert_eq!(
            super::super::lacks_required_secret(&declaration, &stored),
            expected
        );
    }
}

pub(super) mod shown {
    use super::*;

    pub(in crate::setup_page) fn shown_page(
        setup: ScriptedSetup,
        mode: SetupMode,
        interact: impl FnOnce(&Entity<SetupPage>, &mut VisualTestContext) + 'static,
    ) -> Arc<LaidOutText> {
        shown_texts(move |cx| {
            install_presentation(cx);
            cx.update(|cx| cx.set_global(Toasts::new()));
            let rt = runtime();
            let setup = setup.shared();
            let page = cx.new(|cx| SetupPage::new(launch(&setup, &rt, mode), cx));
            let (_, vcx) = open_under_root(cx, |_| page.clone());
            vcx.run_until_parked();
            pump(&rt);
            vcx.run_until_parked();
            interact(&page, vcx);
            vcx.run_until_parked();
            pump(&rt);
            vcx.run_until_parked();
        })
    }

    fn shown_connect(setup: ScriptedSetup) -> Arc<LaidOutText> {
        shown_page(setup, SetupMode::Connect, |_, _| {})
    }

    fn fragment(value: &str, tone: SetupFragmentTone) -> SetupFragment {
        SetupFragment {
            text: text(value),
            tone,
        }
    }

    fn guided() -> ScriptedSetup {
        ScriptedSetup::declaring(SetupDeclaration {
            guide: Some(SetupGuide {
                intro: text("Prepare the app first"),
                steps: vec![
                    SetupGuideStep {
                        fragments: vec![
                            fragment("Open", SetupFragmentTone::Plain),
                            fragment("Tools", SetupFragmentTone::Path),
                            fragment("Enable", SetupFragmentTone::Control),
                        ],
                    },
                    SetupGuideStep {
                        fragments: vec![
                            fragment("Port", SetupFragmentTone::Plain),
                            fragment("4455", SetupFragmentTone::DefaultValue),
                            fragment("ws://", SetupFragmentTone::Code),
                        ],
                    },
                ],
            }),
            ..endpoint_declaration()
        })
    }

    #[test]
    fn guide_renders_every_declared_piece() {
        let texts = shown_connect(guided());
        let missing: Vec<&str> = [
            "Prepare the app first",
            "1.",
            "2.",
            "Open",
            "Tools",
            "Enable",
            "4455",
            "ws://",
        ]
        .into_iter()
        .filter(|piece| !texts.shows(piece))
        .collect();

        assert_eq!(missing, Vec::<&str>::new());
    }

    #[test]
    fn guide_fragment_splits_into_words() {
        let texts = shown_connect(ScriptedSetup::declaring(SetupDeclaration {
            guide: Some(SetupGuide {
                intro: text("intro"),
                steps: vec![SetupGuideStep {
                    fragments: vec![fragment("Tools  WebSocket", SetupFragmentTone::Path)],
                }],
            }),
            ..endpoint_declaration()
        }));

        assert!(texts.shows("Tools") && texts.shows("WebSocket"));
    }

    #[rstest]
    #[case::nothing_stored(StoredSetup::default(), false)]
    #[case::presence_only_secret_stored(stored_token(), true)]
    fn saved_secret_replaces_subtitle(#[case] stored: StoredSetup, #[case] expected: bool) {
        let texts = shown_connect(
            ScriptedSetup::declaring(SetupDeclaration {
                subtitle: Some(text(SUBTITLE)),
                ..token_declaration(false)
            })
            .storing(stored),
        );

        assert_eq!(
            texts.shows(&tr_in_english("integration_setup_secret_saved_subtitle")),
            expected
        );
    }

    #[test]
    fn declared_subtitle_renders_without_saved_secret() {
        let texts = shown_connect(ScriptedSetup::declaring(SetupDeclaration {
            subtitle: Some(text(SUBTITLE)),
            ..token_declaration(false)
        }));

        assert!(texts.shows(SUBTITLE));
    }

    #[test]
    fn stored_value_secret_keeps_declared_subtitle() {
        let texts = shown_connect(
            ScriptedSetup::declaring(SetupDeclaration {
                subtitle: Some(text(SUBTITLE)),
                fields: vec![token_field(false, SecretReveal::StoredValue)],
                ..token_declaration(false)
            })
            .storing(stored_token()),
        );

        assert!(!texts.shows(&tr_in_english("integration_setup_secret_saved_subtitle")));
    }

    fn with_fact() -> ScriptedSetup {
        ScriptedSetup::declaring(SetupDeclaration {
            facts: vec![forge_platform_core::SetupFact {
                label: text("Plugin name"),
                value: text("forge"),
            }],
            ..endpoint_declaration()
        })
    }

    #[rstest]
    #[case::label("PLUGIN NAME")]
    #[case::value("forge")]
    fn fact_renders_declared_piece(#[case] piece: &str) {
        assert!(shown_connect(with_fact()).shows(piece), "{piece}");
    }

    #[rstest]
    #[case::connect(SetupMode::Connect, true)]
    #[case::settings(SetupMode::Settings, false)]
    fn first_attempt_hint_renders_only_when_connecting(
        #[case] mode: SetupMode,
        #[case] expected: bool,
    ) {
        let texts = shown_page(
            ScriptedSetup::declaring(SetupDeclaration {
                first_attempt_hint: Some(text(FIRST_ATTEMPT_HINT)),
                ..endpoint_declaration()
            }),
            mode,
            |_, _| {},
        );

        assert_eq!(texts.shows(FIRST_ATTEMPT_HINT), expected);
    }

    #[rstest]
    #[case::connect(SetupMode::Connect, "integration_setup_btn_connect")]
    #[case::settings(SetupMode::Settings, "integration_setup_btn_save_reconnect")]
    fn submit_label_follows_mode(#[case] mode: SetupMode, #[case] key: &str) {
        let texts = shown_page(
            ScriptedSetup::declaring(endpoint_declaration()),
            mode,
            |_, _| {},
        );

        assert!(texts.shows(&tr_in_english(key)));
    }

    #[test]
    fn settings_mode_breadcrumb_ends_in_settings() {
        let texts = shown_page(
            ScriptedSetup::declaring(endpoint_declaration()),
            SetupMode::Settings,
            |_, _| {},
        );

        assert!(texts.shows(&tr_in_english("integration_setup_settings_crumb")));
    }

    #[test]
    fn target_texts_render_before_listing() {
        let texts =
            shown_connect(ScriptedSetup::declaring(target_declaration()).storing(stored_token()));
        let missing: Vec<&str> = [SHOWN_TARGET_LABEL, TARGET_HINT, LOAD_IDLE]
            .into_iter()
            .filter(|piece| !texts.shows(piece))
            .collect();

        assert_eq!(missing, Vec::<&str>::new());
    }

    #[test]
    fn listed_targets_switch_submit_to_declared_confirm() {
        let texts = shown_page(
            ScriptedSetup::declaring(target_declaration())
                .storing(stored_token())
                .probes(listing(&[OTHER_TARGET])),
            SetupMode::Connect,
            |page, vcx| page.update(vcx, |page, cx| page.on_test(cx)),
        );

        assert!(texts.shows(CONFIRM));
    }

    #[test]
    fn listed_targets_render_their_titles() {
        let texts = shown_page(
            ScriptedSetup::declaring(target_declaration())
                .storing(stored_token())
                .probes(listing(&[SAVED_TARGET, OTHER_TARGET])),
            SetupMode::Connect,
            |page, vcx| page.update(vcx, |page, cx| page.on_test(cx)),
        );

        assert!(texts.shows(SAVED_TARGET) && texts.shows(OTHER_TARGET));
    }

    fn shown_forget_confirm(declaration: SetupDeclaration) -> Arc<LaidOutText> {
        shown_page(
            ScriptedSetup::declaring(declaration).storing(stored_token()),
            SetupMode::Connect,
            |page, vcx| page.update(vcx, |page, cx| page.request_forget(cx)),
        )
    }

    #[test]
    fn forget_confirm_renders_declared_forget_body() {
        assert!(shown_forget_confirm(target_declaration()).shows(FORGET_BODY));
    }

    #[test]
    fn forget_confirm_without_target_texts_renders_generic_body() {
        let texts = shown_forget_confirm(token_declaration(false));

        install_language(Language::En);
        assert!(texts.shows(&tr!("integration_setup_forget_body", service = SCRIPTED)));
    }

    #[rstest]
    #[case::secret_stored(stored_token(), true)]
    #[case::nothing_stored(StoredSetup::default(), false)]
    fn forget_button_follows_stored_secrets_without_secret_field(
        #[case] stored: StoredSetup,
        #[case] expected: bool,
    ) {
        let texts = shown_connect(
            ScriptedSetup::declaring(SetupDeclaration {
                forgets: true,
                ..endpoint_declaration()
            })
            .storing(stored),
        );

        assert_eq!(
            texts.shows(&tr_in_english("integration_setup_forget")),
            expected
        );
    }

    #[test]
    fn forget_button_renders_declared_action() {
        let texts =
            shown_connect(ScriptedSetup::declaring(worded_declaration()).storing(stored_token()));

        assert!(texts.shows(REMOVE_ACTION), "{:?}", texts.lines());
    }

    #[rstest]
    #[case::title(REMOVE_TITLE)]
    #[case::body_over_target_body(REMOVE_BODY)]
    fn forget_confirm_renders_declared_text(#[case] piece: &str) {
        assert!(
            shown_forget_confirm(worded_declaration()).shows(piece),
            "{piece}"
        );
    }

    #[test]
    fn forget_confirm_without_declared_texts_renders_generic_title() {
        let texts = shown_forget_confirm(token_declaration(false));

        assert!(texts.shows(&tr_in_english("integration_setup_forget_title")));
    }

    fn tr_in_english(key: &str) -> String {
        crate::test_support::message_in(Language::En, key)
    }
}
