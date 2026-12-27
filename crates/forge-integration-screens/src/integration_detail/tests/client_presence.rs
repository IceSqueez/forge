use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use forge_components::Toasts;
use forge_host::test_support::PlatformCredentialManagers;
use forge_host::{BuiltinRegistry, PreConnectionPorts};
use forge_types::IntegrationId;
use gpui::{Entity, Subscription, TestAppContext};

use super::quick_action_bridge::{
    LiveControl, ShiftingActions, open_detail_signing_in_with, setup_ports,
};
use super::setup_link::{
    SCRIPTED, emit_from_page, open_settings, opened, token_declaration, token_stored,
};
use super::sign_out::{LockedStoredRows, ScriptedCredentials, erasing_detail_over, warnings};
use super::{NoSlots, sign_out_over};
use crate::integration_detail::{
    IntegrationClientRetired, IntegrationDetail, IntegrationSignedOut,
};
use crate::setup_page::{SetupCommitted, SetupPageEvent};
use crate::test_support::{FORMAT_ISOLATES, ScriptedSetup, install_language, pump, runtime};

struct Followed {
    detail: Entity<IntegrationDetail>,
    client: Arc<ShiftingActions>,
    registry: BuiltinRegistry,
    retired: Rc<Cell<usize>>,
    _retired_sub: Subscription,
}

impl Followed {
    fn retirements(&self) -> usize {
        self.retired.get()
    }

    fn change_registry(&self, cx: &mut TestAppContext, change: impl FnOnce(&BuiltinRegistry)) {
        change(&self.registry);
        cx.run_until_parked();
    }

    fn remove_client(&self, cx: &mut TestAppContext) {
        let id = self.client.object().status.id().clone();
        self.change_registry(cx, |registry| registry.remove(&id));
    }
}

fn follow(
    cx: &mut TestAppContext,
    detail: Entity<IntegrationDetail>,
    client: Arc<ShiftingActions>,
) -> Followed {
    let registry = BuiltinRegistry::default();
    registry.install(client.object());
    let retired = Rc::new(Cell::new(0));
    let seen = Rc::clone(&retired);
    let retired_sub = cx.update(|cx| {
        cx.subscribe(&detail, move |_, _: &IntegrationClientRetired, _| {
            seen.set(seen.get() + 1);
        })
    });
    detail.update(cx, |detail, cx| {
        detail.follow_registry(registry.clone(), cx)
    });
    cx.run_until_parked();
    Followed {
        detail,
        client,
        registry,
        retired,
        _retired_sub: retired_sub,
    }
}

fn followed(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Followed {
    let client = ShiftingActions::for_integration(SCRIPTED, "x");
    let detail = opened(
        cx,
        rt,
        &client,
        true,
        ScriptedSetup::declaring(token_declaration()).storing(token_stored()),
    );
    follow(cx, detail, client)
}

mod without_setup_page {
    use super::*;

    #[gpui::test]
    fn removed_client_is_announced(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = followed(cx, &rt);

        followed.remove_client(cx);

        assert_eq!(followed.retirements(), 1);
    }

    #[gpui::test]
    fn later_registry_change_after_retirement_announces_nothing_more(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = followed(cx, &rt);
        followed.remove_client(cx);

        let other = ShiftingActions::for_integration("other", "x");
        followed.change_registry(cx, |registry| registry.install(other.object()));

        assert_eq!(followed.retirements(), 1);
    }

    #[gpui::test]
    fn client_replaced_by_different_object_is_announced(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = followed(cx, &rt);

        let replacement = ShiftingActions::for_integration(SCRIPTED, "x");
        followed.change_registry(cx, |registry| registry.install(replacement.object()));

        assert_eq!(followed.retirements(), 1);
    }

    #[gpui::test]
    fn reinstalling_same_client_announces_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = followed(cx, &rt);
        let same = followed.client.object();

        followed.change_registry(cx, |registry| registry.install(same));

        assert_eq!(followed.retirements(), 0);
    }
}

mod with_setup_page_open {
    use super::*;

    fn retired_under_open_setup(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Followed {
        let followed = followed(cx, rt);
        open_settings(cx, &followed.detail);
        followed.remove_client(cx);
        followed
    }

    #[gpui::test]
    fn removed_client_is_not_announced_while_page_is_open(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();

        let followed = retired_under_open_setup(cx, &rt);

        assert_eq!(followed.retirements(), 0);
    }

    #[gpui::test]
    fn closing_page_announces_retirement(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = retired_under_open_setup(cx, &rt);

        emit_from_page(cx, &followed.detail, |cx| cx.emit(SetupPageEvent::Closed));

        assert_eq!(followed.retirements(), 1);
    }

    #[gpui::test]
    fn closing_page_with_client_still_registered_announces_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = followed(cx, &rt);
        open_settings(cx, &followed.detail);

        emit_from_page(cx, &followed.detail, |cx| cx.emit(SetupPageEvent::Closed));

        assert_eq!(followed.retirements(), 0);
    }

    #[gpui::test]
    fn committing_page_announces_no_retirement(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = retired_under_open_setup(cx, &rt);

        emit_from_page(cx, &followed.detail, |cx| cx.emit(SetupCommitted));

        assert_eq!(followed.retirements(), 0);
    }

    mod disconnect_after_retirement {
        use super::*;

        fn disconnected(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Followed {
            let followed = retired_under_open_setup(cx, rt);
            emit_from_page(cx, &followed.detail, |cx| {
                cx.emit(SetupPageEvent::DisconnectRequested)
            });
            followed
        }

        #[gpui::test]
        fn announces_retirement(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();

            let followed = disconnected(cx, &rt);

            assert_eq!(followed.retirements(), 1);
        }

        #[gpui::test]
        fn asks_no_confirmation(cx: &mut TestAppContext) {
            let rt = runtime();
            let _enter = rt.enter();

            let followed = disconnected(cx, &rt);

            assert!(!followed.detail.read_with(cx, |detail, _| {
                detail.modals.pending_disconnect.is_pending()
            }));
        }
    }
}

mod during_sign_out {
    use super::*;

    fn settle(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) {
        cx.run_until_parked();
        pump(rt);
        cx.run_until_parked();
    }

    fn start_sign_out(cx: &mut TestAppContext, detail: &Entity<IntegrationDetail>) {
        detail.update(cx, |detail, cx| {
            detail.request_disconnect(cx);
            detail.confirm_disconnect(cx);
        });
        cx.run_until_parked();
    }

    fn signing_out(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        id: &'static str,
        delete_fails: bool,
        pre_connection: PreConnectionPorts,
    ) -> Followed {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let client = ShiftingActions::for_integration(id, "x");
        let mut object = client.object();
        object.control = Some(Arc::new(LiveControl));
        let detail = open_detail_signing_in_with(
            cx,
            rt,
            object,
            sign_out_over(
                ScriptedCredentials::new(delete_fails, None),
                PlatformCredentialManagers::default(),
                Arc::new(NoSlots),
            ),
            pre_connection,
        );
        let followed = follow(cx, detail, client);
        start_sign_out(cx, &followed.detail);
        followed
    }

    fn retired_mid_sign_out(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        id: &'static str,
        delete_fails: bool,
    ) -> Followed {
        let followed = signing_out(cx, rt, id, delete_fails, PreConnectionPorts::default());
        followed.remove_client(cx);
        followed
    }

    fn connect_flow_open(cx: &mut TestAppContext, followed: &Followed) -> bool {
        followed
            .detail
            .read_with(cx, |detail, _| detail.sign_in.connect.is_some())
    }

    #[gpui::test]
    fn removed_client_is_not_announced_before_outcome(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();

        let followed = retired_mid_sign_out(cx, &rt, "kick", false);

        assert_eq!(followed.retirements(), 0);
    }

    #[gpui::test]
    fn closing_setup_page_before_outcome_announces_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let setup = ScriptedSetup::declaring(token_declaration()).storing(token_stored());
        let followed = signing_out(cx, &rt, "obs", false, setup_ports("obs", setup.shared()));
        open_settings(cx, &followed.detail);
        followed.remove_client(cx);

        emit_from_page(cx, &followed.detail, |cx| cx.emit(SetupPageEvent::Closed));

        assert_eq!(followed.retirements(), 0);
    }

    #[gpui::test]
    fn chat_platform_success_announces_retirement_instead_of_connect_flow(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = retired_mid_sign_out(cx, &rt, "kick", false);

        settle(cx, &rt);

        assert_eq!(
            (followed.retirements(), connect_flow_open(cx, &followed)),
            (1, false)
        );
    }

    #[gpui::test]
    fn failed_sign_out_announces_retirement(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = retired_mid_sign_out(cx, &rt, "kick", true);

        settle(cx, &rt);

        assert_eq!(followed.retirements(), 1);
    }

    #[gpui::test]
    fn non_chat_success_announces_only_sign_out(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        let followed = retired_mid_sign_out(cx, &rt, "obs", false);
        let signed_out = Rc::new(Cell::new(0));
        let seen = Rc::clone(&signed_out);
        let _signed_out_sub = cx.update(|cx| {
            cx.subscribe(&followed.detail, move |_, _: &IntegrationSignedOut, _| {
                seen.set(seen.get() + 1);
            })
        });

        settle(cx, &rt);

        assert_eq!((followed.retirements(), signed_out.get()), (0, 1));
    }

    #[gpui::test]
    fn pending_erasure_warning_survives_retirement_that_drops_detail(cx: &mut TestAppContext) {
        install_language(forge_storage::Language::En);
        let rt = runtime();
        let _enter = rt.enter();
        let client = ShiftingActions::for_integration("youtube", "x");
        let detail = erasing_detail_over(
            cx,
            &rt,
            &client,
            Arc::new(LockedStoredRows),
            PreConnectionPorts::default(),
        )
        .view;
        let registry = BuiltinRegistry::default();
        registry.install(client.object());
        let name = detail.read_with(cx, |detail, _| detail.shown.display_name.clone());
        let shown = Rc::new(RefCell::new(None::<Entity<IntegrationDetail>>));
        let held = Rc::clone(&shown);
        let _drop_on_retirement = cx.update(|cx| {
            cx.subscribe(&detail, move |_, _: &IntegrationClientRetired, _| {
                held.borrow_mut().take();
            })
        });
        detail.update(cx, |detail, cx| {
            detail.follow_registry(registry.clone(), cx)
        });
        start_sign_out(cx, &detail);
        *shown.borrow_mut() = Some(detail);
        registry.remove(&IntegrationId::new("youtube"));
        cx.run_until_parked();

        settle(cx, &rt);

        let expected =
            forge_components::tr!("integration_sign_out_data_erasure_pending", name = name)
                .replace(FORMAT_ISOLATES, "");
        let shown_warnings: Vec<String> = warnings(cx)
            .iter()
            .map(|toast| toast.replace(FORMAT_ISOLATES, ""))
            .collect();
        assert_eq!(shown_warnings, vec![expected]);
    }
}
