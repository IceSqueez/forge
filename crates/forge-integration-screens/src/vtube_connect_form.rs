use forge_components::FONT_META;
use forge_components::design_rems;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, Density, ForgePalette, Icon, PushToast, TextInput, ToastKind, pulse_dot,
    scaled, tr,
};
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDraft, SetupFailure, SetupStep, SetupSuccess,
    StoredSetup,
};
use forge_ui_base::user_text_string;
use forge_vtube::PLUGIN_NAME;
use forge_vtube::vocabulary::setup_fields::{HOST, PORT};
use gpui::{
    AnyElement, App, AsyncApp, Context, Entity, EventEmitter, Focusable, Rems, Rgba, Subscription,
    Task, WeakEntity, Window, div, prelude::*,
};
use tokio::sync::mpsc;

use crate::connect_scaffold::{
    AttemptStatus, ConnectFlag, ConnectFlagSpec, ConnectFlags, EndpointFields, FIELD_BLOCK_GAP,
    FormButtons, StripContent, StripLook, box_frame, endpoint_input, endpoint_row, field_label,
    flag_rows, form_buttons, mono_box_text, outcome_strip, stored_text, strip_frame, strip_icon,
};
use crate::setup_progress::{settled_step, steps_on_runtime};
use forge_vtube::{VTUBE_AUTO_RECONNECT, VTUBE_CONNECT_ON_LAUNCH};

const DEFAULT_HOST: &str = "localhost";
pub(crate) const DEFAULT_PORT: u16 = 8001;
const LINE_JOINER: &str = " · ";

const IDLE_TEXT_SIZE: Rems = FONT_META;
const ACTIVE_DOT: Rems = design_rems(8.0);

const IDLE_LOOK: StripLook = StripLook {
    gap: design_rems(9.0),
    pad_v: design_rems(8.0),
    pad_h: design_rems(11.0),
};
const ACTIVE_LOOK: StripLook = StripLook {
    gap: design_rems(10.0),
    pad_v: design_rems(10.0),
    pad_h: design_rems(12.0),
};

const FLAGS: ConnectFlagSpec = ConnectFlagSpec {
    auto_reconnect: &VTUBE_AUTO_RECONNECT,
    connect_on_launch: &VTUBE_CONNECT_ON_LAUNCH,
    auto_reconnect_id: "vtube-connect-auto-reconnect",
    connect_on_launch_id: "vtube-connect-on-launch",
    auto_reconnect_label: || tr!("vtube_connect_auto_reconnect_label"),
    auto_reconnect_hint: || tr!("vtube_connect_auto_reconnect_hint"),
    connect_on_launch_label: || tr!("vtube_connect_on_launch_label"),
    connect_on_launch_hint: || tr!("vtube_connect_on_launch_hint"),
    save_failed: || tr!("vtube_connect_settings_save_failed"),
};

pub struct VTubeConnected;

enum Status {
    Idle,
    AwaitingApproval(String),
    Attempt(AttemptStatus),
}

fn success_detail(success: &SetupSuccess) -> String {
    success
        .lines
        .iter()
        .map(user_text_string)
        .collect::<Vec<_>>()
        .join(LINE_JOINER)
}

pub(crate) struct VTubeConnectForm {
    rt_handle: tokio::runtime::Handle,
    setup: Arc<dyn IntegrationSetup>,
    host: Entity<TextInput>,
    port: Entity<TextInput>,
    flags: ConnectFlags,
    status: Status,
    testing: bool,
    attempt: Option<Task<gpui::Result<()>>>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<VTubeConnected> for VTubeConnectForm {}

impl VTubeConnectForm {
    pub(crate) fn new(
        rt_handle: tokio::runtime::Handle,
        setup: Arc<dyn IntegrationSetup>,
        cx: &mut Context<Self>,
    ) -> Self {
        let host = cx.new(|cx| endpoint_input(DEFAULT_HOST, cx));
        let port = cx.new(|cx| endpoint_input(DEFAULT_PORT.to_string(), cx));

        let subs = vec![
            cx.observe(&host, |_, _, cx| cx.notify()),
            cx.observe(&port, |_, _, cx| cx.notify()),
        ];

        let mut form = Self {
            rt_handle,
            setup,
            host,
            port,
            flags: ConnectFlags::default(),
            status: Status::Idle,
            testing: false,
            attempt: None,
            _subs: subs,
        };
        form.load_prefill(cx);
        form
    }

    fn busy(&self) -> bool {
        self.testing || self.attempt.is_some()
    }

    fn load_prefill(&mut self, cx: &mut Context<Self>) {
        let setup = Arc::clone(&self.setup);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { setup.stored().await },
            |this, stored, cx| match stored {
                Ok(stored) => this.apply_prefill(&stored, cx),
                Err(failure) => {
                    tracing::warn!(%failure, "vtube stored connection settings could not be read");
                }
            },
            cx,
        );
    }

    fn apply_prefill(&mut self, stored: &StoredSetup, cx: &mut Context<Self>) {
        for (input, key) in [(&self.host, HOST), (&self.port, PORT)] {
            if let Some(text) = stored_text(stored, key) {
                input.update(cx, |input, cx| input.set_content(text, cx));
            }
        }
        self.flags = ConnectFlags::stored(stored, &FLAGS);
        cx.notify();
    }

    fn draft(&self, cx: &Context<Self>) -> SetupDraft {
        let text = |input: &Entity<TextInput>| {
            QuickActionFieldValue::Text(input.read(cx).content().to_owned())
        };
        SetupDraft {
            values: [
                (HOST.to_owned(), text(&self.host)),
                (PORT.to_owned(), text(&self.port)),
            ]
            .into(),
            target: None,
        }
    }

    fn on_toggle_flag(&mut self, flag: ConnectFlag, cx: &mut Context<Self>) {
        let value = self.flags.flip(flag);
        let setup = Arc::clone(&self.setup);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                setup
                    .adjust(FLAGS.key(flag), QuickActionFieldValue::Toggle(value))
                    .await
            },
            |_, applied, cx| {
                if let Err(failure) = applied {
                    tracing::warn!(%failure, "vtube connection flag could not be changed");
                    cx.push_toast(ToastKind::Error, (FLAGS.save_failed)());
                }
            },
            cx,
        );
        cx.notify();
    }

    fn mark_rejected_field(&mut self, failure: Option<&SetupFailure>, cx: &mut Context<Self>) {
        let rejected = failure.and_then(|failure| failure.field.as_deref());
        for (input, key) in [(&self.host, HOST), (&self.port, PORT)] {
            input.update(cx, |input, cx| input.set_invalid(rejected == Some(key), cx));
        }
    }

    fn failure_status(
        &mut self,
        failure: &SetupFailure,
        title: String,
        cx: &mut Context<Self>,
    ) -> Status {
        self.mark_rejected_field(Some(failure), cx);
        Status::Attempt(AttemptStatus::Failure {
            title: if failure.field.is_some() {
                tr!("vtube_connect_error_title")
            } else {
                title
            },
            detail: user_text_string(&failure.message),
        })
    }

    fn on_test(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let progress = Arc::clone(&self.setup).probe(self.draft(cx));
        self.testing = true;
        self.status = Status::Attempt(AttemptStatus::Busy(tr!("vtube_connect_testing")));
        forge_ui_base::run_async(
            &self.rt_handle,
            settled_step(progress),
            |this, step, cx| this.apply_probe(step, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_probe(&mut self, step: Option<SetupStep>, cx: &mut Context<Self>) {
        self.testing = false;
        self.mark_rejected_field(None, cx);
        self.status = match step {
            Some(SetupStep::Succeeded(success)) => Status::Attempt(AttemptStatus::Success {
                title: tr!("vtube_connect_test_successful"),
                detail: success_detail(&success),
            }),
            Some(SetupStep::Failed(failure)) => {
                self.failure_status(&failure, tr!("vtube_connect_test_failed"), cx)
            }
            _ => Status::Idle,
        };
        cx.notify();
    }

    fn on_submit(&mut self, cx: &mut Context<Self>) {
        if self.attempt.is_some() {
            self.cancel_attempt(cx);
        } else {
            self.on_connect(cx);
        }
    }

    fn cancel_attempt(&mut self, cx: &mut Context<Self>) {
        self.attempt = None;
        self.status = Status::Idle;
        cx.notify();
    }

    fn on_connect(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let progress = Arc::clone(&self.setup).commit(self.draft(cx));
        self.mark_rejected_field(None, cx);
        self.status = Status::Attempt(AttemptStatus::Busy(tr!("vtube_connect_connecting")));
        let steps = steps_on_runtime(&self.rt_handle, progress);
        self.attempt = Some(cx.spawn(async move |this, cx| follow_commit(steps, this, cx).await));
        cx.notify();
    }

    fn apply_commit_step(&mut self, step: SetupStep, cx: &mut Context<Self>) {
        match step {
            SetupStep::Busy => {}
            SetupStep::AwaitingOutside { prompt } => {
                self.status = Status::AwaitingApproval(user_text_string(&prompt));
            }
            SetupStep::Succeeded(_) => {
                self.attempt = None;
                self.status = Status::Idle;
                cx.emit(VTubeConnected);
            }
            SetupStep::Failed(failure) => {
                self.attempt = None;
                self.status = self.failure_status(&failure, tr!("vtube_connect_failed"), cx);
            }
            SetupStep::ChooseTarget { .. } => self.cancel_attempt(cx),
        }
        cx.notify();
    }

    fn status_strip(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        match &self.status {
            Status::Idle => idle_strip(palette, density, cx),
            Status::AwaitingApproval(prompt) => outcome_strip(
                StripContent {
                    accent: palette.warning,
                    indicator: pulsing_dot(palette.warning),
                    title: tr!("vtube_connect_awaiting_title"),
                    detail: Some((prompt.clone(), palette.text_faint)),
                },
                ACTIVE_LOOK,
                palette,
                density,
                cx,
            ),
            Status::Attempt(attempt) => attempt.strip(ACTIVE_LOOK, palette, density, cx),
        }
    }
}

impl Render for VTubeConnectForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();

        let endpoint = endpoint_row(
            EndpointFields {
                host_label: tr!("vtube_connect_field_host"),
                port_label: tr!("vtube_connect_field_port"),
                host: &self.host,
                port: &self.port,
                host_focused: self.host.focus_handle(cx).is_focused(window),
                port_focused: self.port.focus_handle(cx).is_focused(window),
            },
            &palette,
            density,
            cx,
        );

        let plugin_field = div()
            .w_full()
            .flex()
            .flex_col()
            .mb(scaled(FIELD_BLOCK_GAP, density))
            .child(field_label(
                tr!("vtube_connect_field_plugin"),
                None,
                &palette,
                density,
                cx,
            ))
            .child(
                box_frame(&palette, density)
                    .border_color(palette.border_input)
                    .child(mono_box_text(PLUGIN_NAME, &palette, cx)),
            );

        let flag_rows = flag_rows(&FLAGS, self.flags, &palette, Self::on_toggle_flag, cx);
        let (submit_glyph, submit_label) = if self.attempt.is_some() {
            (Icon::X, tr!("common_cancel"))
        } else {
            (Icon::Plug, tr!("vtube_connect_btn_connect"))
        };
        let buttons = form_buttons(
            FormButtons {
                test_id: "vtube-connect-test",
                submit_id: "vtube-connect-submit",
                test_label: tr!("vtube_connect_btn_test"),
                submit_glyph,
                submit_label,
                test_disabled: self.busy(),
                submit_disabled: self.testing,
            },
            &palette,
            Self::on_test,
            Self::on_submit,
            cx,
        );

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(endpoint)
            .child(plugin_field)
            .children(flag_rows)
            .child(self.status_strip(&palette, density, cx))
            .child(buttons)
    }
}

fn idle_strip(palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
    strip_frame(IDLE_LOOK, palette, density)
        .border_color(palette.border_regular)
        .child(strip_icon(Icon::Clock, palette.text_faint))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(IDLE_TEXT_SIZE)
                .text_color(palette.text_muted)
                .child(tr!("vtube_connect_idle_hint")),
        )
        .into_any_element()
}

fn pulsing_dot(tint: Rgba) -> AnyElement {
    pulse_dot("vtube-connect-awaiting-pulse", tint, ACTIVE_DOT).into_any_element()
}

async fn follow_commit(
    mut steps: mpsc::UnboundedReceiver<SetupStep>,
    this: WeakEntity<VTubeConnectForm>,
    cx: &mut AsyncApp,
) -> gpui::Result<()> {
    while let Some(step) = steps.recv().await {
        let settled = step.is_settled();
        this.update(cx, |form, cx| form.apply_commit_step(step, cx))?;
        if settled {
            return Ok(());
        }
    }
    this.update(cx, |form, cx| form.cancel_attempt(cx))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use forge_platform_core::SetupFailure;
    use forge_types::VerbatimText;
    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::{
        ScriptedSetup, install_language, install_presentation, pump, pump_until, runtime,
    };

    const PROMPT: &str = "Allow the plugin inside VTube Studio";

    struct Mounted {
        form: Entity<VTubeConnectForm>,
        setup: Arc<ScriptedSetup>,
        rt: tokio::runtime::Runtime,
    }

    fn mounted_form(
        cx: &mut TestAppContext,
        commit_steps: impl IntoIterator<Item = SetupStep>,
    ) -> Mounted {
        install_presentation(cx);
        install_language(forge_storage::Language::En);
        let rt = runtime();
        let setup = ScriptedSetup::committing(commit_steps);
        let form = cx.new(|cx| {
            VTubeConnectForm::new(
                rt.handle().clone(),
                Arc::clone(&setup) as Arc<dyn IntegrationSetup>,
                cx,
            )
        });
        pump(&rt);
        cx.run_until_parked();
        Mounted { form, setup, rt }
    }

    fn submitted(
        cx: &mut TestAppContext,
        commit_steps: impl IntoIterator<Item = SetupStep>,
    ) -> Mounted {
        let mounted = mounted_form(cx, commit_steps);
        mounted.form.update(cx, |form, cx| form.on_submit(cx));
        pump(&mounted.rt);
        cx.run_until_parked();
        mounted
    }

    fn failed_on(field: Option<&str>) -> SetupStep {
        SetupStep::Failed(SetupFailure {
            message: VerbatimText::new("refused").into(),
            field: field.map(str::to_owned),
        })
    }

    fn failure_title(mounted: &Mounted, cx: &mut TestAppContext) -> Option<String> {
        mounted.form.read_with(cx, |form, _| match &form.status {
            Status::Attempt(AttemptStatus::Failure { title, .. }) => Some(title.clone()),
            _ => None,
        })
    }

    mod cancel {
        use super::*;

        #[gpui::test]
        fn returns_form_to_idle(cx: &mut TestAppContext) {
            let mounted = submitted(cx, [SetupStep::Busy]);

            mounted.form.update(cx, |form, cx| form.on_submit(cx));

            mounted.form.read_with(cx, |form, _| {
                assert!(form.attempt.is_none() && matches!(form.status, Status::Idle));
            });
        }

        #[gpui::test]
        fn drops_commit_progress(cx: &mut TestAppContext) {
            let mounted = submitted(cx, [SetupStep::Busy]);

            mounted.form.update(cx, |form, cx| form.on_submit(cx));
            cx.run_until_parked();

            pump_until(&mounted.rt, || mounted.setup.commit_dropped());
        }
    }

    #[gpui::test]
    fn closing_form_drops_commit_progress(cx: &mut TestAppContext) {
        let Mounted { form, setup, rt } = submitted(cx, [SetupStep::Busy]);

        drop(form);
        cx.update(|_| {});
        cx.run_until_parked();

        pump_until(&rt, || setup.commit_dropped());
    }

    #[gpui::test]
    fn submitting_while_test_runs_starts_no_attempt(cx: &mut TestAppContext) {
        let mounted = mounted_form(cx, [SetupStep::Busy]);
        mounted.form.update(cx, |form, cx| form.on_test(cx));

        mounted.form.update(cx, |form, cx| form.on_submit(cx));

        mounted.form.read_with(cx, |form, _| {
            assert!(form.testing && form.attempt.is_none())
        });
    }

    #[gpui::test]
    fn approval_prompt_shows_while_awaiting_outside(cx: &mut TestAppContext) {
        let mounted = submitted(
            cx,
            [
                SetupStep::Busy,
                SetupStep::AwaitingOutside {
                    prompt: VerbatimText::new(PROMPT).into(),
                },
            ],
        );

        mounted.form.read_with(cx, |form, _| {
            assert!(matches!(&form.status, Status::AwaitingApproval(prompt) if prompt == PROMPT));
        });
    }

    #[gpui::test]
    fn succeeded_step_announces_connection(cx: &mut TestAppContext) {
        let connected = Rc::new(Cell::new(false));
        let mounted = mounted_form(
            cx,
            [
                SetupStep::Busy,
                SetupStep::Succeeded(SetupSuccess::default()),
            ],
        );
        let seen = Rc::clone(&connected);
        let _subscription = cx.update(|cx| {
            cx.subscribe(&mounted.form, move |_, _: &VTubeConnected, _| {
                seen.set(true)
            })
        });

        mounted.form.update(cx, |form, cx| form.on_submit(cx));
        pump(&mounted.rt);
        cx.run_until_parked();

        assert!(connected.get());
    }

    mod failure_title {
        use super::*;

        #[gpui::test]
        fn names_invalid_input_when_failure_points_at_field(cx: &mut TestAppContext) {
            let mounted = submitted(cx, [SetupStep::Busy, failed_on(Some(HOST))]);

            assert_eq!(
                failure_title(&mounted, cx),
                Some(tr!("vtube_connect_error_title"))
            );
        }

        #[gpui::test]
        fn names_failed_connection_when_failure_has_no_field(cx: &mut TestAppContext) {
            let mounted = submitted(cx, [SetupStep::Busy, failed_on(None)]);

            assert_eq!(
                failure_title(&mounted, cx),
                Some(tr!("vtube_connect_failed"))
            );
        }
    }
}
