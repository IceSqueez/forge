use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use forge_events::SenderRole;
use forge_platform_core::test_support::{
    DeviceCodeEnding, RoleCall, ScriptedAccountRoles, ScriptedDeviceCodeSignIn, connected_as,
    role_status, role_text, scripted_operation, scripted_role,
};
use forge_platform_core::{
    AccountRoleFailure, AccountRoleId, AccountRoleRemediation, AccountRoleSignIn, AccountRoleState,
    AccountRoleStatus, AccountSenderLine, DeviceAuthEnd, IntegrationAccountRoles,
};
use forge_storage::Language;
use forge_types::{PlatformId, UserText, VerbatimText};
use gpui::{AppContext as _, Entity, TestAppContext};
use rstest::rstest;

use super::{AccountRolesLaunch, AccountRolesView, PrimarySignInRequested, RoleTask};
use crate::connect_flow::ConnectFlowEvent;
use crate::test_support::{
    ClickArea, LaidOutText, click_until, in_test_app, install_language, install_presentation,
    open_under_root, pump, runtime, settle_until, shown_texts, shown_texts_watching,
};
use forge_test_support::HANG_GUARD;

const BOT: &str = "bot";
const MODERATE: &str = "moderate";
const BOT_ACCOUNT: &str = "forgebot";
const FALLBACK: &str = "Messages go out as the streamer.";
const REMEDIATION_NOTE: &str = "The bot is not a moderator.";
const FAILURE: &str = "Twitch refused the change.";

fn verbatim(text: &str) -> UserText {
    VerbatimText::new(text).into()
}

fn bot_role() -> forge_platform_core::AccountRoleDeclaration {
    let mut role = scripted_role(BOT, Some(SenderRole::Bot));
    role.operations.push(scripted_operation(MODERATE));
    role
}

fn bot_roles() -> ScriptedAccountRoles {
    ScriptedAccountRoles::declaring([bot_role()])
}

fn device_code_sign_in(ending: DeviceCodeEnding) -> AccountRoleSignIn {
    AccountRoleSignIn::DeviceCode(ScriptedDeviceCodeSignIn::ending(ending).shared())
}

fn signing_in_roles(ending: DeviceCodeEnding) -> ScriptedAccountRoles {
    bot_roles().signs_in_with(BOT, device_code_sign_in(ending))
}

fn needs_moderator(state: AccountRoleState) -> AccountRoleStatus {
    AccountRoleStatus {
        state,
        remediations: vec![AccountRoleRemediation {
            operation: MODERATE.to_owned(),
            note: verbatim(REMEDIATION_NOTE),
        }],
    }
}

fn reauth_required(fallback: Option<&str>) -> AccountRoleState {
    AccountRoleState::ReauthRequired {
        account: BOT_ACCOUNT.to_owned(),
        fallback: fallback.map(verbatim),
    }
}

fn bot_id() -> AccountRoleId {
    AccountRoleId::new(BOT)
}

struct Mounted {
    view: Entity<AccountRolesView>,
    roles: Arc<ScriptedAccountRoles>,
    rt: tokio::runtime::Runtime,
}

impl Mounted {
    fn on_view<T>(
        &self,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut AccountRolesView, &mut gpui::Context<AccountRolesView>) -> T,
    ) -> T {
        let _enter = self.rt.enter();
        self.view.update(cx, act)
    }

    fn read<T>(&self, cx: &mut TestAppContext, read: impl FnOnce(&AccountRolesView) -> T) -> T {
        self.view.read_with(cx, |view, _| read(view))
    }

    fn sign_out(&self, cx: &mut TestAppContext) {
        self.on_view(cx, |view, cx| view.sign_out(&bot_id(), cx));
    }

    fn moderate(&self, cx: &mut TestAppContext) {
        self.on_view(cx, |view, cx| view.run_operation(&bot_id(), MODERATE, cx));
    }

    fn start_sign_in(&self, cx: &mut TestAppContext) {
        self.on_view(cx, |view, cx| view.start_sign_in(&bot_id(), cx));
        cx.run_until_parked();
    }

    fn busy(&self, cx: &mut TestAppContext) -> Option<RoleTask> {
        self.read(cx, |view| {
            view.progress
                .get(&bot_id())
                .and_then(|progress| progress.busy.clone())
        })
    }

    fn problem(&self, cx: &mut TestAppContext) -> Option<super::RoleProblem> {
        self.read(cx, |view| {
            view.progress
                .get(&bot_id())
                .and_then(|progress| progress.problem.clone())
        })
    }

    fn signing_in(&self, cx: &mut TestAppContext) -> bool {
        self.read(cx, |view| {
            view.progress
                .get(&bot_id())
                .is_some_and(|progress| progress.sign_in.is_some())
        })
    }

    fn sign_in_flow(
        &self,
        cx: &mut TestAppContext,
    ) -> Option<Entity<crate::connect_flow::ConnectFlow>> {
        self.read(cx, |view| {
            view.progress
                .get(&bot_id())
                .and_then(|progress| progress.sign_in.as_ref())
                .map(|sign_in| sign_in.flow.clone())
        })
    }

    fn finish_tasks(&self, cx: &mut TestAppContext) {
        settle_until(cx, &self.rt, |cx| self.busy(cx).is_none());
    }

    fn publish(&self, cx: &mut TestAppContext, status: AccountRoleStatus) {
        self.roles.set_status(BOT, status);
        cx.run_until_parked();
    }
}

fn mount_on(
    cx: &mut TestAppContext,
    roles: ScriptedAccountRoles,
    platform: Option<PlatformId>,
) -> Mounted {
    install_language(Language::En);
    let rt = runtime();
    let roles = roles.shared();
    let launch = AccountRolesLaunch {
        port: Arc::clone(&roles) as Arc<dyn IntegrationAccountRoles>,
        platform,
        display_name: "Twitch".to_owned(),
        rt_handle: rt.handle().clone(),
    };
    let view = {
        let _enter = rt.enter();
        cx.new(|cx| AccountRolesView::new(launch, cx))
    };
    Mounted { view, roles, rt }
}

fn mount(cx: &mut TestAppContext, roles: ScriptedAccountRoles) -> Mounted {
    mount_on(cx, roles, Some(PlatformId::Twitch))
}

fn failed(text: &str) -> AccountRoleFailure {
    AccountRoleFailure::Failed(verbatim(text))
}

mod activity {
    use super::*;

    #[rstest]
    #[case::absent(AccountRoleState::Absent, false)]
    #[case::connected(connected_as(BOT_ACCOUNT), true)]
    #[case::reauth_required(reauth_required(None), true)]
    fn follows_published_account_state(#[case] state: AccountRoleState, #[case] active: bool) {
        in_test_app(move |cx| {
            let mounted = mount(cx, bot_roles());

            mounted.publish(cx, role_status(state));

            assert_eq!(mounted.read(cx, AccountRolesView::has_activity), active);
        });
    }

    #[gpui::test]
    fn is_active_while_sign_in_is_open(cx: &mut TestAppContext) {
        let mounted = mount(cx, signing_in_roles(DeviceCodeEnding::AwaitingCancel));

        mounted.start_sign_in(cx);

        assert!(mounted.read(cx, AccountRolesView::has_activity));
    }

    #[gpui::test]
    fn is_active_while_task_runs(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles());

        mounted.sign_out(cx);

        assert!(mounted.read(cx, AccountRolesView::has_activity));
    }

    #[gpui::test]
    fn is_inactive_with_only_problem_left(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles().runs(MODERATE, Err(failed(FAILURE))));
        mounted.moderate(cx);
        mounted.finish_tasks(cx);

        assert!(!mounted.read(cx, AccountRolesView::has_activity));
    }
}

mod sign_in {
    use super::*;

    #[gpui::test]
    fn start_embeds_connect_flow(cx: &mut TestAppContext) {
        let mounted = mount(cx, signing_in_roles(DeviceCodeEnding::AwaitingCancel));

        mounted.start_sign_in(cx);

        assert!(mounted.signing_in(cx));
    }

    #[gpui::test]
    fn start_does_nothing_without_platform(cx: &mut TestAppContext) {
        let mounted = mount_on(cx, signing_in_roles(DeviceCodeEnding::AwaitingCancel), None);

        mounted.start_sign_in(cx);

        assert!(!mounted.signing_in(cx));
    }

    #[gpui::test]
    fn start_does_nothing_without_sign_in_port(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles());

        mounted.start_sign_in(cx);

        assert!(!mounted.signing_in(cx));
    }

    #[gpui::test]
    fn start_clears_previous_problem(cx: &mut TestAppContext) {
        let mounted = mount(
            cx,
            signing_in_roles(DeviceCodeEnding::AwaitingCancel).runs(MODERATE, Err(failed(FAILURE))),
        );
        mounted.moderate(cx);
        mounted.finish_tasks(cx);

        mounted.start_sign_in(cx);

        assert_eq!(mounted.problem(cx), None);
    }

    #[gpui::test]
    fn role_connecting_ends_open_sign_in(cx: &mut TestAppContext) {
        let mounted = mount(cx, signing_in_roles(DeviceCodeEnding::AwaitingCancel));
        mounted.start_sign_in(cx);

        mounted.publish(cx, role_status(connected_as(BOT_ACCOUNT)));

        assert!(!mounted.signing_in(cx));
    }

    #[gpui::test]
    fn status_change_without_connection_keeps_sign_in_open(cx: &mut TestAppContext) {
        let mounted = mount(cx, signing_in_roles(DeviceCodeEnding::AwaitingCancel));
        mounted.start_sign_in(cx);

        mounted.publish(cx, role_status(reauth_required(None)));

        assert!(mounted.signing_in(cx));
    }

    #[gpui::test]
    fn granted_sign_in_closes_embedded_flow(cx: &mut TestAppContext) {
        let mounted = mount(cx, signing_in_roles(DeviceCodeEnding::Granted));
        mounted.start_sign_in(cx);

        settle_until(cx, &mounted.rt, |cx| !mounted.signing_in(cx));

        assert!(!mounted.signing_in(cx));
    }

    #[gpui::test]
    fn leaving_flow_closes_embedded_flow(cx: &mut TestAppContext) {
        let mounted = mount(cx, signing_in_roles(DeviceCodeEnding::AwaitingCancel));
        mounted.start_sign_in(cx);
        let flow = mounted.sign_in_flow(cx).expect("an open sign-in");

        flow.update(cx, |_, cx| cx.emit(ConnectFlowEvent::Leave));
        cx.run_until_parked();

        assert!(!mounted.signing_in(cx));
    }
}

mod tasks {
    use super::*;

    #[gpui::test]
    fn running_task_refuses_second_task(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles());

        mounted.sign_out(cx);
        mounted.moderate(cx);
        mounted.finish_tasks(cx);

        assert_eq!(mounted.roles.calls(), vec![RoleCall::SignOut(bot_id())]);
    }

    #[gpui::test]
    fn sign_out_shows_busy_until_outcome_arrives(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles());

        mounted.sign_out(cx);

        assert_eq!(mounted.busy(cx), Some(RoleTask::SignOut));
    }

    #[gpui::test]
    fn successful_sign_out_leaves_no_problem(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles());

        mounted.sign_out(cx);
        mounted.finish_tasks(cx);

        assert_eq!(mounted.problem(cx), None);
    }

    #[gpui::test]
    fn failed_sign_out_surfaces_producer_text(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles().signs_out_with(Err(failed(FAILURE))));

        mounted.sign_out(cx);
        mounted.finish_tasks(cx);

        assert_eq!(
            mounted.problem(cx),
            Some(super::super::RoleProblem {
                operation: None,
                text: FAILURE.to_owned(),
                primary_sign_in: false,
            })
        );
    }

    #[gpui::test]
    fn operation_shows_busy_until_outcome_arrives(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles().runs(MODERATE, Ok(())));

        mounted.moderate(cx);

        assert_eq!(
            mounted.busy(cx),
            Some(RoleTask::Operation(MODERATE.to_owned()))
        );
    }

    #[rstest]
    #[case::failed(failed(FAILURE), FAILURE, false)]
    #[case::primary_sign_in_required(
        AccountRoleFailure::PrimarySignInRequired(verbatim(FAILURE)),
        FAILURE,
        true
    )]
    #[case::unsupported(
        AccountRoleFailure::Unsupported,
        "This account does not offer that action.",
        false
    )]
    fn failed_operation_surfaces_problem_for_its_operation(
        #[case] failure: AccountRoleFailure,
        #[case] text: &'static str,
        #[case] primary_sign_in: bool,
    ) {
        in_test_app(move |cx| {
            let mounted = mount(cx, bot_roles().runs(MODERATE, Err(failure)));

            mounted.moderate(cx);
            mounted.finish_tasks(cx);

            assert_eq!(
                mounted.problem(cx),
                Some(super::super::RoleProblem {
                    operation: Some(MODERATE.to_owned()),
                    text: text.to_owned(),
                    primary_sign_in,
                })
            );
        });
    }

    #[gpui::test]
    fn primary_sign_in_request_reaches_subscriber(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles());
        let requested = Rc::new(Cell::new(false));
        let seen = Rc::clone(&requested);
        let _subscription = cx.update(|cx| {
            cx.subscribe(&mounted.view, move |_, _: &PrimarySignInRequested, _| {
                seen.set(true)
            })
        });

        mounted.on_view(cx, |view, cx| view.request_primary_sign_in(cx));

        assert!(requested.get());
    }
}

mod remediation {
    use super::*;

    fn failed_moderation(cx: &mut TestAppContext) -> Mounted {
        let mounted = mount(cx, bot_roles().runs(MODERATE, Err(failed(FAILURE))));
        mounted.publish(cx, needs_moderator(connected_as(BOT_ACCOUNT)));
        mounted.moderate(cx);
        mounted.finish_tasks(cx);
        mounted
    }

    #[gpui::test]
    fn disappearing_remediation_clears_its_operation_problem(cx: &mut TestAppContext) {
        let mounted = failed_moderation(cx);

        mounted.publish(cx, role_status(connected_as(BOT_ACCOUNT)));

        assert_eq!(mounted.problem(cx), None);
    }

    #[gpui::test]
    fn pending_remediation_keeps_its_operation_problem(cx: &mut TestAppContext) {
        let mounted = failed_moderation(cx);

        mounted.publish(cx, needs_moderator(reauth_required(None)));

        assert!(mounted.problem(cx).is_some());
    }

    #[gpui::test]
    fn disappearing_remediation_keeps_sign_out_problem(cx: &mut TestAppContext) {
        let mounted = mount(cx, bot_roles().signs_out_with(Err(failed(FAILURE))));
        mounted.publish(cx, needs_moderator(connected_as(BOT_ACCOUNT)));
        mounted.sign_out(cx);
        mounted.finish_tasks(cx);

        mounted.publish(cx, role_status(connected_as(BOT_ACCOUNT)));

        assert!(mounted.problem(cx).is_some());
    }
}

mod rendering {
    use super::*;

    fn shown(
        roles: impl FnOnce() -> ScriptedAccountRoles + 'static,
        act: impl FnOnce(&Mounted, &mut TestAppContext) + 'static,
    ) -> Arc<LaidOutText> {
        shown_texts(move |cx| {
            install_presentation(cx);
            let mounted = mount(cx, roles());
            act(&mounted, cx);
            let view = mounted.view.clone();
            let (_, vcx) = open_under_root(cx, |_| view);
            vcx.run_until_parked();
            pump(&mounted.rt);
            vcx.run_until_parked();
        })
    }

    fn shown_with_status(status: AccountRoleStatus) -> Arc<LaidOutText> {
        shown(bot_roles, move |mounted, cx| mounted.publish(cx, status))
    }

    #[test]
    fn absent_role_shows_its_sign_in_card() {
        let shown = shown(
            || signing_in_roles(DeviceCodeEnding::AwaitingCancel),
            |_, _| {},
        );
        let missing: Vec<String> = ["title", "absent", "intro", "sign in"]
            .into_iter()
            .map(|key| role_text(BOT, key))
            .filter(|text| !shown.shows(text))
            .collect();

        assert_eq!(missing, Vec::<String>::new(), "{:?}", shown.lines());
    }

    #[test]
    fn absent_role_hides_sign_in_button_without_sign_in_port() {
        let shown = shown_with_status(role_status(AccountRoleState::Absent));

        assert!(!shown.shows(&role_text(BOT, "sign in")));
    }

    #[rstest]
    #[case::account(BOT_ACCOUNT.to_owned())]
    #[case::sign_out_button(role_text(BOT, "sign out"))]
    fn connected_role_shows_account_with_sign_out(#[case] text: String) {
        let shown = shown_with_status(role_status(connected_as(BOT_ACCOUNT)));

        assert!(shown.shows(&text), "{text}: {:?}", shown.lines());
    }

    #[test]
    fn reauth_required_role_shows_recovery_card() {
        let shown = shown(
            || signing_in_roles(DeviceCodeEnding::AwaitingCancel),
            |mounted, cx| mounted.publish(cx, role_status(reauth_required(Some(FALLBACK)))),
        );
        let missing: Vec<String> = [
            role_text(BOT, "reauth status"),
            role_text(BOT, "reauth detail"),
            FALLBACK.to_owned(),
            role_text(BOT, "reauth action"),
        ]
        .into_iter()
        .filter(|text| !shown.shows(text))
        .collect();

        assert_eq!(missing, Vec::<String>::new(), "{:?}", shown.lines());
    }

    #[rstest]
    #[case::note(REMEDIATION_NOTE.to_owned())]
    #[case::operation_button("run moderate".to_owned())]
    fn pending_remediation_shows_note_with_its_operation(#[case] text: String) {
        let shown = shown_with_status(needs_moderator(connected_as(BOT_ACCOUNT)));

        assert!(shown.shows(&text), "{text}: {:?}", shown.lines());
    }

    #[test]
    fn remediation_for_undeclared_operation_is_hidden() {
        let shown = shown_with_status(AccountRoleStatus {
            state: connected_as(BOT_ACCOUNT),
            remediations: vec![AccountRoleRemediation {
                operation: "unknown".to_owned(),
                note: verbatim(REMEDIATION_NOTE),
            }],
        });

        assert!(!shown.shows(REMEDIATION_NOTE));
    }

    #[test]
    fn running_operation_shows_busy_label() {
        let shown = shown(
            || bot_roles().runs(MODERATE, Ok(())),
            |mounted, cx| {
                mounted.publish(cx, needs_moderator(connected_as(BOT_ACCOUNT)));
                mounted.moderate(cx);
            },
        );

        assert!(shown.shows("run moderate busy"), "{:?}", shown.lines());
    }

    #[test]
    fn running_sign_out_shows_busy_label() {
        let shown = shown(bot_roles, |mounted, cx| {
            mounted.publish(cx, role_status(connected_as(BOT_ACCOUNT)));
            mounted.sign_out(cx);
        });

        assert!(
            shown.shows(&format!("{} busy", role_text(BOT, "sign out"))),
            "{:?}",
            shown.lines()
        );
    }

    #[test]
    fn failed_operation_shows_problem_text() {
        let shown = shown(
            || bot_roles().runs(MODERATE, Err(failed(FAILURE))),
            |mounted, cx| {
                mounted.publish(cx, needs_moderator(connected_as(BOT_ACCOUNT)));
                mounted.moderate(cx);
                mounted.finish_tasks(cx);
            },
        );

        assert!(shown.shows(FAILURE), "{:?}", shown.lines());
    }

    #[test]
    fn primary_sign_in_failure_offers_primary_sign_in_button() {
        let shown = shown(
            || {
                bot_roles().runs(
                    MODERATE,
                    Err(AccountRoleFailure::PrimarySignInRequired(verbatim(FAILURE))),
                )
            },
            |mounted, cx| {
                mounted.publish(cx, needs_moderator(connected_as(BOT_ACCOUNT)));
                mounted.moderate(cx);
                mounted.finish_tasks(cx);
            },
        );

        assert!(
            shown.shows(&role_text(BOT, "primary sign in")),
            "{:?}",
            shown.lines()
        );
    }

    #[rstest]
    #[case::header_status(role_text(BOT, "signing in"))]
    #[case::advice(role_text(BOT, "sign in advice"))]
    fn open_sign_in_shows_role_advice(#[case] text: String) {
        let shown = shown(
            || signing_in_roles(DeviceCodeEnding::AwaitingCancel),
            |mounted, cx| mounted.start_sign_in(cx),
        );

        assert!(shown.shows(&text), "{text}: {:?}", shown.lines());
    }

    #[test]
    fn refused_sign_in_shows_role_refused_text() {
        let refused = role_text(BOT, "refused account");
        let expected = refused.clone();
        let shown = shown_texts_watching(move |cx, texts| {
            install_presentation(cx);
            let mounted = mount(
                cx,
                signing_in_roles(DeviceCodeEnding::Ended(DeviceAuthEnd::Refused)),
            );
            mounted.start_sign_in(cx);
            let view = mounted.view.clone();
            let (_, vcx) = open_under_root(cx, |_| view);
            let deadline = Instant::now() + HANG_GUARD;
            while !texts.shows(&expected) && Instant::now() < deadline {
                pump(&mounted.rt);
                vcx.run_until_parked();
            }
        });

        assert!(shown.shows(&refused), "{:?}", shown.lines());
    }

    #[test]
    fn sender_line_shows_who_chat_goes_out_as() {
        let shown = shown(bot_roles, |mounted, cx| {
            mounted.roles.publish(|snapshot| {
                snapshot.sender = Some(AccountSenderLine {
                    label: verbatim("Sent as"),
                    account: "@streamer".to_owned(),
                    role: verbatim("streamer account"),
                });
            });
            cx.run_until_parked();
        });
        let missing: Vec<&str> = ["Sent as", "@streamer", "streamer account"]
            .into_iter()
            .filter(|text| !shown.shows(text))
            .collect();

        assert_eq!(missing, Vec::<&str>::new(), "{:?}", shown.lines());
    }
}

mod operation_buttons {
    use super::*;

    const HELPER: &str = "helper";
    const ANNOUNCE: &str = "announce";
    const VIP: &str = "vip";

    fn needs(operations: &[&str]) -> AccountRoleStatus {
        AccountRoleStatus {
            state: connected_as(BOT_ACCOUNT),
            remediations: operations
                .iter()
                .map(|operation| AccountRoleRemediation {
                    operation: (*operation).to_owned(),
                    note: verbatim(REMEDIATION_NOTE),
                })
                .collect(),
        }
    }

    fn operated(roles: &ScriptedAccountRoles) -> BTreeSet<(String, String)> {
        roles
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                RoleCall::Operation(role, operation) => Some((role.to_string(), operation)),
                RoleCall::SignOut(_) => None,
            })
            .collect()
    }

    #[test]
    fn stay_separately_clickable_when_roles_declare_different_operation_counts() {
        in_test_app(|cx| {
            install_presentation(cx);
            let mut bot = bot_role();
            bot.operations.push(scripted_operation(VIP));
            let mut helper = scripted_role(HELPER, None);
            helper.operations.push(scripted_operation(ANNOUNCE));
            let mounted = mount(
                cx,
                ScriptedAccountRoles::declaring([bot, helper])
                    .runs(MODERATE, Ok(()))
                    .runs(VIP, Ok(()))
                    .runs(ANNOUNCE, Ok(())),
            );
            mounted.roles.set_status(BOT, needs(&[MODERATE, VIP]));
            mounted.roles.set_status(HELPER, needs(&[ANNOUNCE]));
            cx.run_until_parked();
            let view = mounted.view.clone();
            let (_, vcx) = open_under_root(cx, |_| view);
            vcx.run_until_parked();
            let every_button: BTreeSet<(String, String)> =
                [(BOT, MODERATE), (BOT, VIP), (HELPER, ANNOUNCE)]
                    .into_iter()
                    .map(|(role, operation)| (role.to_owned(), operation.to_owned()))
                    .collect();
            let cards = ClickArea {
                x: 0.0..1920.0,
                y: 0.0..400.0,
                step_x: 24.0,
                step_y: 10.0,
            };

            let _enter = mounted.rt.enter();
            click_until(vcx, &cards, |vcx| {
                settle_until(vcx, &mounted.rt, |cx| {
                    mounted.read(cx, |view| {
                        view.progress
                            .values()
                            .all(|progress| progress.busy.is_none())
                    })
                });
                operated(&mounted.roles) == every_button
            });

            assert_eq!(operated(&mounted.roles), every_button);
        });
    }
}
