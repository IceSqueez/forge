use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use forge_components::{Toasts, tr};
use forge_events::ConnectionState;
use forge_host::PreConnectionPorts;
use forge_platform_core::{BuiltinControl, ControlOutcome, CredentialState, HeaderAction};
use forge_types::RecoverMutex;
use gpui::{Entity, TestAppContext};
use rstest::rstest;

use super::quick_action_bridge::{
    LiveControl, ShiftingActions, open_detail_signing_in_with, setup_ports,
};
use super::*;
use crate::test_support::{
    LaidOutText, ScriptedSetup, install_language, open_under_root, pump, runtime, shown_texts,
    test_backend,
};

const INTEGRATION: &str = "discord";

fn open_offline(
    cx: &mut TestAppContext,
    rt: &tokio::runtime::Runtime,
    actions: &Arc<ShiftingActions>,
    control: Option<Arc<dyn BuiltinControl>>,
    pre_connection: PreConnectionPorts,
) -> Entity<IntegrationDetail> {
    let mut object = actions.object();
    object.control = control;
    let (backend, _writes) = test_backend();
    open_detail_signing_in_with(
        cx,
        rt,
        object,
        sign_out_over(
            backend.credentials_repo(),
            PlatformCredentialManagers::default(),
            Arc::new(NoSlots),
        ),
        pre_connection,
    )
}

mod offered_header_actions {
    use super::*;
    use HeaderAction::{Disconnect, Reconnect};
    use forge_events::ConnectionState::{Connected, Connecting, Disconnected, Reconnecting};

    #[rstest]
    #[case::nothing_declared(&[], vec![Reconnect])]
    #[case::ahead_of_declared_actions(&[Disconnect], vec![Reconnect, Disconnect])]
    #[case::declared_reconnect_kept_in_place(&[Disconnect, Reconnect], vec![Disconnect, Reconnect])]
    fn disconnected_with_control_offers_single_reconnect(
        #[case] declared: &[HeaderAction],
        #[case] offered: Vec<HeaderAction>,
    ) {
        assert_eq!(
            offered_for(
                INTEGRATION,
                Disconnected,
                true,
                CredentialState::Valid,
                declared
            ),
            offered
        );
    }

    #[rstest]
    #[case::connected(INTEGRATION, Connected, true, CredentialState::Valid)]
    #[case::connecting(INTEGRATION, Connecting, true, CredentialState::Valid)]
    #[case::reconnecting(INTEGRATION, Reconnecting, true, CredentialState::Valid)]
    #[case::no_control_handle(INTEGRATION, Disconnected, false, CredentialState::Valid)]
    #[case::credential_recovery_pending("obs", Disconnected, true, CredentialState::Rejected)]
    fn adds_no_reconnect(
        #[case] integration: &'static str,
        #[case] connection: ConnectionState,
        #[case] has_control: bool,
        #[case] credential: CredentialState,
    ) {
        assert_eq!(
            offered_for(integration, connection, has_control, credential, &[]),
            Vec::<HeaderAction>::new()
        );
    }

    fn offered_for(
        integration: &'static str,
        connection: ConnectionState,
        has_control: bool,
        credential: CredentialState,
        declared: &[HeaderAction],
    ) -> Vec<HeaderAction> {
        let actions = ShiftingActions::for_integration(integration, "x");
        actions.report_connection(connection);
        actions.report_credential(credential);
        for action in declared {
            actions.offer_header_action(action.clone());
        }
        let offered = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = Arc::clone(&offered);
        shown_texts(move |cx| {
            let rt = runtime();
            let _enter = rt.enter();
            let control = has_control.then(|| Arc::new(LiveControl) as Arc<dyn BuiltinControl>);
            let view = open_offline(cx, &rt, &actions, control, PreConnectionPorts::default());
            *seen.lock_recover() = view.read_with(cx, |detail, _| detail.offered_header_actions());
        });
        offered.lock_recover().clone()
    }
}

mod disconnected_hint {
    use super::*;

    type Hint = fn() -> String;

    fn connect_or_settings() -> String {
        tr!("integration_state_disconnected_connect_or_settings")
    }

    fn connect_only() -> String {
        tr!("integration_state_disconnected_detail")
    }

    fn settings_only() -> String {
        tr!("integration_state_disconnected_settings")
    }

    #[rstest]
    #[case::connect_and_settings(true, true, Some(connect_or_settings as Hint))]
    #[case::connect_only(true, false, Some(connect_only as Hint))]
    #[case::settings_only(false, true, Some(settings_only as Hint))]
    #[case::neither(false, false, None)]
    fn names_only_offered_controls(
        #[case] has_control: bool,
        #[case] has_settings: bool,
        #[case] hint: Option<Hint>,
    ) {
        let texts = shown_offline(has_control, has_settings);

        install_language(forge_storage::Language::En);
        let shown: Vec<String> = [connect_or_settings(), connect_only(), settings_only()]
            .into_iter()
            .filter(|line| texts.shows(line))
            .collect();
        let expected: Vec<String> = hint.map(|line| line()).into_iter().collect();
        assert_eq!(shown, expected);
    }

    fn shown_offline(has_control: bool, has_settings: bool) -> Arc<LaidOutText> {
        shown_texts(move |cx| {
            let rt = runtime();
            let _enter = rt.enter();
            let actions = ShiftingActions::for_integration(INTEGRATION, "x");
            actions.report_connection(ConnectionState::Disconnected);
            let mut pre_connection = PreConnectionPorts::default();
            if has_settings {
                actions.offer_header_action(HeaderAction::Settings);
                pre_connection = setup_ports(INTEGRATION, ScriptedSetup::committing([]));
            }
            let control = has_control.then(|| Arc::new(LiveControl) as Arc<dyn BuiltinControl>);
            let view = open_offline(cx, &rt, &actions, control, pre_connection);
            let (_, vcx) = open_under_root(cx, |_| view.clone());
            vcx.run_until_parked();
        })
    }
}

mod reconnect_button {
    use super::*;

    #[derive(Default)]
    struct CountedControl(AtomicUsize);

    #[async_trait]
    impl BuiltinControl for CountedControl {
        async fn reconnect(&self) -> ControlOutcome {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        async fn disconnect(&self) -> ControlOutcome {
            Ok(())
        }
        async fn refresh_token(&self) -> ControlOutcome {
            Ok(())
        }
    }

    #[rstest]
    #[case::disconnected(ConnectionState::Disconnected, (true, false))]
    #[case::connecting(ConnectionState::Connecting, (false, true))]
    #[case::reconnecting(ConnectionState::Reconnecting, (false, true))]
    #[case::connected(ConnectionState::Connected, (false, true))]
    fn label_follows_connection_state(
        #[case] connection: ConnectionState,
        #[case] connect_and_reconnect_shown: (bool, bool),
    ) {
        let texts = shown_texts(move |cx| {
            let rt = runtime();
            let _enter = rt.enter();
            let actions = ShiftingActions::for_integration(INTEGRATION, "x");
            actions.report_connection(connection);
            actions.offer_header_action(HeaderAction::Reconnect);
            let view = open_offline(cx, &rt, &actions, None, PreConnectionPorts::default());
            let (_, vcx) = open_under_root(cx, |_| view.clone());
            vcx.run_until_parked();
        });

        install_language(forge_storage::Language::En);
        assert_eq!(
            (
                texts.shows(&tr!("integration_connect")),
                texts.shows(&tr!("widget_header_action_reconnect")),
            ),
            connect_and_reconnect_shown
        );
    }

    const CONNECT_TAB_STOP: usize = 2;

    #[gpui::test]
    fn enter_on_focused_connect_reconnects_once(cx: &mut TestAppContext) {
        let rt = runtime();
        let _enter = rt.enter();
        cx.update(|cx| cx.set_global(Toasts::new()));
        let actions = ShiftingActions::for_integration(INTEGRATION, "x");
        actions.report_connection(ConnectionState::Disconnected);
        let control = Arc::new(CountedControl::default());
        let view = open_offline(
            cx,
            &rt,
            &actions,
            Some(Arc::clone(&control) as Arc<dyn BuiltinControl>),
            PreConnectionPorts::default(),
        );
        let (_, vcx) = open_under_root(cx, |_| view.clone());

        for _ in 0..CONNECT_TAB_STOP {
            vcx.update(|window, cx| window.focus_next(cx));
            vcx.run_until_parked();
        }
        press_enter(vcx);
        pump(&rt);
        vcx.run_until_parked();

        assert_eq!(control.0.load(Ordering::SeqCst), 1);
    }

    fn press_enter(vcx: &mut gpui::VisualTestContext) {
        vcx.simulate_keystrokes("enter");
        vcx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").expect("a valid keystroke"),
        });
        vcx.run_until_parked();
    }
}
