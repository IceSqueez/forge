mod attempt;
mod form;
mod live;
mod page;
mod targets;
#[cfg(test)]
mod tests;
mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use forge_components::{InputEvent, PushToast, TextInput, ToastKind, tr};
use forge_host::declaration_of;
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldValue, SetupDeclaration, SetupDraft, SetupField, SetupSecret,
    StoredSetup,
};
use forge_types::IntegrationId;
use forge_ui_base::{ErrorSink, NavRequested, user_text_string};
use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task, Window};

use self::form::{AttemptStatus, setup_input};
use self::targets::TargetPick;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupMode {
    Connect,
    Settings,
}

pub(crate) struct SetupLaunch {
    pub(crate) integration: IntegrationId,
    pub(crate) setup: Arc<dyn IntegrationSetup>,
    pub(crate) rt_handle: tokio::runtime::Handle,
    pub(crate) mode: SetupMode,
    pub(crate) offers_disconnect: bool,
}

pub struct SetupCommitted;

pub(crate) enum SetupPageEvent {
    Closed,
    DisconnectRequested,
}

struct FieldInput {
    key: String,
    input: Entity<TextInput>,
    secret: Option<SetupSecret>,
    revealed: bool,
}

enum Work {
    Idle,
    Testing,
    Committing { _attempt: Task<gpui::Result<()>> },
    Forgetting,
}

pub struct SetupPage {
    launch: SetupLaunch,
    declaration: SetupDeclaration,
    service_name: String,
    inputs: Vec<FieldInput>,
    stored_secrets: BTreeSet<String>,
    live_values: BTreeMap<String, QuickActionFieldValue>,
    targets: TargetPick,
    status: Option<AttemptStatus>,
    rejected_field: Option<String>,
    work: Work,
    forget_pending: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<NavRequested> for SetupPage {}
impl EventEmitter<SetupCommitted> for SetupPage {}
impl EventEmitter<SetupPageEvent> for SetupPage {}

pub(crate) fn lacks_required_secret(declaration: &SetupDeclaration, stored: &StoredSetup) -> bool {
    declaration
        .fields
        .iter()
        .filter(|field| field.field.required && field.secret.is_some())
        .any(|field| !stored.stored_secrets.contains(&field.field.key))
}

fn input_text(value: &QuickActionFieldValue) -> Option<String> {
    match value {
        QuickActionFieldValue::Text(text) => Some(text.clone()),
        QuickActionFieldValue::Int(number) => Some(number.to_string()),
        QuickActionFieldValue::Toggle(_) => None,
    }
}

impl SetupPage {
    pub fn connect(
        integration: IntegrationId,
        setup: Arc<dyn IntegrationSetup>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(
            SetupLaunch {
                integration,
                setup,
                rt_handle,
                mode: SetupMode::Connect,
                offers_disconnect: false,
            },
            cx,
        )
    }

    pub(crate) fn new(launch: SetupLaunch, cx: &mut Context<Self>) -> Self {
        let declaration = launch.setup.declaration();
        let service_name = declaration_of(&launch.integration).map_or_else(
            || launch.integration.as_str().to_owned(),
            |declaration| declaration.brand_name.to_owned(),
        );
        let mut subs = Vec::new();
        let inputs = declaration
            .fields
            .iter()
            .map(|field| Self::field_input(field, &mut subs, cx))
            .collect();
        let mut page = Self {
            launch,
            declaration,
            service_name,
            inputs,
            stored_secrets: BTreeSet::new(),
            live_values: BTreeMap::new(),
            targets: TargetPick::default(),
            status: None,
            rejected_field: None,
            work: Work::Idle,
            forget_pending: false,
            _subs: subs,
        };
        page.load_stored(cx);
        page
    }

    fn field_input(
        field: &SetupField,
        subs: &mut Vec<Subscription>,
        cx: &mut Context<Self>,
    ) -> FieldInput {
        let placeholder = field
            .field
            .placeholder
            .as_ref()
            .map(user_text_string)
            .unwrap_or_default();
        let secure = field.secret.is_some();
        let input = cx.new(|cx| setup_input(placeholder, cx).secure(secure));
        let key = field.field.key.clone();
        subs.push(cx.observe(&input, |_, _, cx| cx.notify()));
        subs.push(
            cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
                if let InputEvent::Changed(_) = event {
                    this.on_field_edited(&key, cx);
                }
            }),
        );
        FieldInput {
            key: field.field.key.clone(),
            input,
            secret: field.secret,
            revealed: false,
        }
    }

    pub(crate) fn focus_first_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.inputs.first() {
            field.input.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn is_idle(&self) -> bool {
        matches!(self.work, Work::Idle)
    }

    fn has_stored_secret(&self) -> bool {
        self.inputs
            .iter()
            .any(|field| field.secret.is_some() && self.stored_secrets.contains(&field.key))
    }

    fn typed(&self, field: &FieldInput, cx: &App) -> String {
        field.input.read(cx).content().trim().to_owned()
    }

    fn typed_secret(&self, cx: &App) -> String {
        self.inputs
            .iter()
            .find(|field| field.secret.is_some())
            .map(|field| self.typed(field, cx))
            .unwrap_or_default()
    }

    fn required_secrets(&self) -> impl Iterator<Item = &FieldInput> {
        self.inputs.iter().filter(|field| {
            field.secret.is_some()
                && self
                    .declaration
                    .fields
                    .iter()
                    .any(|declared| declared.field.key == field.key && declared.field.required)
        })
    }

    fn can_test(&self, cx: &App) -> bool {
        self.is_idle()
            && self.required_secrets().all(|field| {
                let reusable = field.secret.is_some_and(|secret| secret.blank_keeps_stored)
                    && self.stored_secrets.contains(&field.key);
                !self.typed(field, cx).is_empty() || reusable
            })
    }

    fn can_commit(&self, cx: &App) -> bool {
        if !self.is_idle() {
            return false;
        }
        if self.declaration.target_choice.is_some() {
            return self
                .targets
                .can_commit(!self.typed_secret(cx).is_empty(), self.has_stored_secret());
        }
        self.required_secrets()
            .all(|field| !self.typed(field, cx).is_empty())
    }

    fn draft(&self, reuse_stored: bool, target: Option<String>, cx: &App) -> SetupDraft {
        SetupDraft {
            values: self
                .inputs
                .iter()
                .map(|field| {
                    let text = if reuse_stored && field.secret.is_some() {
                        String::new()
                    } else {
                        field.input.read(cx).content().to_owned()
                    };
                    (field.key.clone(), QuickActionFieldValue::Text(text))
                })
                .collect(),
            target,
        }
    }

    fn load_stored(&mut self, cx: &mut Context<Self>) {
        let setup = Arc::clone(&self.launch.setup);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move { setup.stored().await },
            |this, stored, cx| match stored {
                Ok(stored) => this.apply_stored(stored, cx),
                Err(failure) => {
                    tracing::warn!(%failure, "stored integration setup could not be read");
                }
            },
            cx,
        );
    }

    fn apply_stored(&mut self, stored: StoredSetup, cx: &mut Context<Self>) {
        for field in &self.inputs {
            if let Some(text) = stored.values.get(&field.key).and_then(input_text) {
                field
                    .input
                    .update(cx, |input, cx| input.set_content(text, cx));
            }
        }
        self.stored_secrets = stored.stored_secrets;
        self.live_values = stored.live_values;
        self.targets.saved = stored.target;
        cx.notify();
    }

    pub(crate) fn rejected_field(&self) -> Option<&str> {
        self.rejected_field.as_deref()
    }

    fn on_field_edited(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.rejected_field.as_deref() == Some(key) {
            self.rejected_field = None;
            cx.notify();
        }
        let secret = self
            .inputs
            .iter()
            .any(|field| field.key == key && field.secret.is_some());
        if !secret {
            return;
        }
        if self.is_idle() {
            self.status = None;
        }
        self.targets.drop_pasted();
        cx.notify();
    }

    fn on_toggle_reveal(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(field) = self.inputs.iter_mut().find(|field| field.key == key) else {
            return;
        };
        field.revealed = !field.revealed;
        let secure = !field.revealed;
        field
            .input
            .update(cx, |input, cx| input.set_secure(secure, cx));
        cx.notify();
    }

    fn on_open_link(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(url) = self
            .declaration
            .fields
            .iter()
            .find(|field| field.field.key == key)
            .and_then(|field| field.link.as_ref())
            .map(|link| link.url)
        else {
            return;
        };
        forge_ui_base::open_external(
            &self.launch.rt_handle,
            url,
            ErrorSink::Toast,
            tr!("integration_open_url_failed"),
            cx,
        );
    }

    fn adjust_live(&mut self, key: String, value: QuickActionFieldValue, cx: &mut Context<Self>) {
        self.live_values.insert(key.clone(), value.clone());
        let setup = Arc::clone(&self.launch.setup);
        let service = self.service_name.clone();
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move {
                let applied = setup.adjust(&key, value).await;
                (key, applied)
            },
            move |this, (key, applied), cx| match applied {
                Ok(applied) => {
                    this.live_values.insert(key, applied);
                    cx.notify();
                }
                Err(failure) => {
                    tracing::warn!(%failure, "integration live setting could not be changed");
                    cx.push_toast(
                        ToastKind::Error,
                        tr!("integration_setup_setting_save_failed", service = service),
                    );
                }
            },
            cx,
        );
        cx.notify();
    }

    fn on_close(&mut self, cx: &mut Context<Self>) {
        cx.emit(SetupPageEvent::Closed);
    }

    fn on_disconnect(&mut self, cx: &mut Context<Self>) {
        cx.emit(SetupPageEvent::DisconnectRequested);
    }

    fn request_forget(&mut self, cx: &mut Context<Self>) {
        if !self.is_idle() || !self.has_stored_secret() {
            return;
        }
        self.forget_pending = true;
        cx.notify();
    }

    fn cancel_forget(&mut self, cx: &mut Context<Self>) {
        self.forget_pending = false;
        cx.notify();
    }

    fn confirm_forget(&mut self, cx: &mut Context<Self>) {
        if !self.forget_pending {
            return;
        }
        self.forget_pending = false;
        self.work = Work::Forgetting;
        self.status = None;
        let setup = Arc::clone(&self.launch.setup);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move { setup.forget().await },
            |this, forgotten, cx| this.apply_forget(forgotten, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_forget(
        &mut self,
        forgotten: forge_platform_core::SetupOutcome<()>,
        cx: &mut Context<Self>,
    ) {
        self.work = Work::Idle;
        match forgotten {
            Ok(()) => {
                for field in &self.inputs {
                    if field.secret.is_some() && self.stored_secrets.contains(&field.key) {
                        field
                            .input
                            .update(cx, |input, cx| input.set_content(String::new(), cx));
                    }
                }
                self.stored_secrets.clear();
                self.targets = TargetPick::default();
                self.status = Some(AttemptStatus::Success {
                    title: self.declaration.forget_texts.as_ref().map_or_else(
                        || tr!("integration_setup_forgotten"),
                        |texts| user_text_string(&texts.done),
                    ),
                    detail: None,
                });
            }
            Err(failure) => {
                self.status = Some(AttemptStatus::Failure {
                    title: self.declaration.forget_texts.as_ref().map_or_else(
                        || tr!("integration_setup_forget_failed"),
                        |texts| user_text_string(&texts.failed),
                    ),
                    detail: user_text_string(&failure.message),
                });
            }
        }
        cx.notify();
    }
}
