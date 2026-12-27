use std::sync::Arc;
use std::time::Duration;

use forge_components::{InputEvent, TextInput, tr};
use forge_host::declaration_of;
use forge_platform_core::{
    IntegrationSetup, QuickActionFieldKind, QuickActionFieldValue, SetupDeclaration, SetupDraft,
    SetupFailure, SetupField, SetupProgress, SetupStep, SetupSuccess, SetupTarget,
};
use forge_types::{IntegrationId, UserText};
use forge_ui_base::{ErrorSink, user_text_string};
use futures_util::StreamExt as _;
use gpui::{AppContext as _, Context, Entity, Subscription, Window};

mod render;

pub(crate) use render::remove_confirm;

const TOKEN_FONT_SIZE: gpui::Rems = forge_components::FONT_XS;
const LINE_JOINER: &str = " ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Checking,
    Saving,
    LoadingJars,
    Removing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Success(String),
    Problem(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JarSource {
    Pasted,
    Stored,
}

pub(crate) struct DonationSettingsLaunch {
    pub(crate) integration: IntegrationId,
    pub(crate) setup: Arc<dyn IntegrationSetup>,
    pub(crate) rt_handle: tokio::runtime::Handle,
}

pub(crate) struct DonationSettingsView {
    launch: DonationSettingsLaunch,
    declaration: SetupDeclaration,
    service_name: String,
    token: Entity<TextInput>,
    token_revealed: bool,
    has_token: Option<bool>,
    busy: Option<Busy>,
    outcome: Option<Outcome>,
    jars: Vec<SetupTarget>,
    jar_source: Option<JarSource>,
    picked_jar: Option<String>,
    saved_jar: Option<String>,
    poll_interval: Option<Duration>,
    remove_pending: bool,
    _token_sub: Subscription,
}

impl DonationSettingsView {
    pub(crate) fn new(launch: DonationSettingsLaunch, cx: &mut Context<Self>) -> Self {
        let declaration = launch.setup.declaration();
        let service_name = declaration_of(&launch.integration).map_or_else(
            || launch.integration.as_str().to_owned(),
            |declaration| declaration.brand_name.to_owned(),
        );
        let placeholder = declaration
            .secret_field()
            .and_then(|field| field.field.placeholder.as_ref())
            .map(user_text_string)
            .unwrap_or_default();
        let token = cx.new(|cx| {
            TextInput::new(placeholder, cx)
                .plain()
                .mono()
                .with_font_size(TOKEN_FONT_SIZE)
                .secure(true)
        });
        let token_sub = cx.subscribe(&token, |this, _input, event: &InputEvent, cx| {
            if let InputEvent::Changed(_) = event {
                this.on_token_edited(cx);
            }
        });
        let mut view = Self {
            launch,
            declaration,
            service_name,
            token,
            token_revealed: false,
            has_token: None,
            busy: None,
            outcome: None,
            jars: Vec::new(),
            jar_source: None,
            picked_jar: None,
            saved_jar: None,
            poll_interval: None,
            remove_pending: false,
            _token_sub: token_sub,
        };
        view.load_stored(cx);
        view
    }

    fn service_name(&self) -> &str {
        &self.service_name
    }

    fn picks_a_target(&self) -> bool {
        self.declaration.target_choice.is_some()
    }

    fn token_setup_field(&self) -> Option<&SetupField> {
        self.declaration.secret_field()
    }

    fn token_key(&self) -> Option<String> {
        self.token_setup_field()
            .map(|field| field.field.key.clone())
    }

    fn stored_token_reusable(&self) -> bool {
        self.token_setup_field()
            .and_then(|field| field.secret)
            .is_some_and(|secret| secret.blank_keeps_stored)
    }

    fn poll_key(&self) -> Option<&str> {
        self.declaration
            .live_settings
            .iter()
            .find(|setting| matches!(setting.kind, QuickActionFieldKind::Int { .. }))
            .map(|setting| setting.key.as_str())
    }

    pub(crate) fn focus_token(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.token.update(cx, |input, cx| input.focus(window, cx));
    }

    fn load_stored(&mut self, cx: &mut Context<Self>) {
        let setup = Arc::clone(&self.launch.setup);
        let token_key = self.token_key();
        let poll_key = self.poll_key().map(str::to_owned);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move { setup.stored().await },
            move |this, stored, cx| {
                match stored {
                    Ok(stored) => {
                        this.has_token =
                            Some(token_key.is_some_and(|key| stored.stored_secrets.contains(&key)));
                        this.saved_jar = stored.target;
                        this.poll_interval = poll_key
                            .and_then(|key| stored.live_values.get(&key).and_then(interval_of));
                    }
                    Err(failure) => {
                        tracing::warn!(%failure, "could not read the stored donation setup");
                    }
                }
                cx.notify();
            },
            cx,
        );
    }

    fn draft_token(&self, cx: &gpui::App) -> String {
        self.token.read(cx).content().trim().to_owned()
    }

    fn draft(&self, token: String, target: Option<String>) -> SetupDraft {
        SetupDraft {
            values: self
                .token_key()
                .map(|key| (key, QuickActionFieldValue::Text(token)))
                .into_iter()
                .collect(),
            target,
        }
    }

    fn can_check(&self, cx: &gpui::App) -> bool {
        if self.busy.is_some() {
            return false;
        }
        let pasted = !self.draft_token(cx).is_empty();
        if self.stored_token_reusable() {
            pasted || self.has_token == Some(true)
        } else {
            pasted
        }
    }

    fn can_save(&self, cx: &gpui::App) -> bool {
        if self.busy.is_some() {
            return false;
        }
        let pasted = !self.draft_token(cx).is_empty();
        if !self.picks_a_target() {
            return pasted;
        }
        let Some(picked) = &self.picked_jar else {
            return false;
        };
        let changes_something =
            self.jar_source == Some(JarSource::Pasted) || self.saved_jar.as_ref() != Some(picked);
        match self.jar_source {
            Some(JarSource::Pasted) => pasted && changes_something,
            Some(JarSource::Stored) => self.has_token == Some(true) && changes_something,
            None => false,
        }
    }

    fn shown_jar(&self) -> Option<&String> {
        self.picked_jar.as_ref().or(self.saved_jar.as_ref())
    }

    fn on_token_edited(&mut self, cx: &mut Context<Self>) {
        self.outcome = None;
        if self.jar_source == Some(JarSource::Pasted) {
            self.jars.clear();
            self.jar_source = None;
            self.picked_jar = None;
        }
        cx.notify();
    }

    fn toggle_reveal(&mut self, cx: &mut Context<Self>) {
        self.token_revealed = !self.token_revealed;
        let secure = !self.token_revealed;
        self.token
            .update(cx, |input, cx| input.set_secure(secure, cx));
        cx.notify();
    }

    fn open_token_page(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self
            .token_setup_field()
            .and_then(|field| field.link.as_ref())
            .map(|link| link.url)
        else {
            return;
        };
        forge_ui_base::open_external(
            &self.launch.rt_handle,
            page,
            ErrorSink::Toast,
            tr!("integration_open_url_failed"),
            cx,
        );
    }

    fn begin(&mut self, busy: Busy, cx: &mut Context<Self>) {
        self.busy = Some(busy);
        self.outcome = None;
        cx.notify();
    }

    fn fail(&mut self, failure: &SetupFailure, cx: &mut Context<Self>) {
        self.busy = None;
        self.outcome = Some(Outcome::Problem(user_text_string(&failure.message)));
        cx.notify();
    }

    fn settle_without_outcome(&mut self, cx: &mut Context<Self>) {
        self.busy = None;
        cx.notify();
    }

    fn check_token(&mut self, cx: &mut Context<Self>) {
        if !self.can_check(cx) {
            return;
        }
        let raw = self.draft_token(cx);
        let source = if raw.is_empty() {
            JarSource::Stored
        } else {
            JarSource::Pasted
        };
        let busy = if self.picks_a_target() {
            Busy::LoadingJars
        } else {
            Busy::Checking
        };
        let progress = Arc::clone(&self.launch.setup).probe(self.draft(raw, None));
        self.begin(busy, cx);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            settled_step(progress),
            move |this, step, cx| match step {
                Some(SetupStep::ChooseTarget { targets }) => this.apply_jars(source, targets, cx),
                Some(SetupStep::Succeeded(success)) => {
                    this.busy = None;
                    this.outcome = Some(Outcome::Success(success_line(&success)));
                    cx.notify();
                }
                Some(SetupStep::Failed(failure)) => this.fail(&failure, cx),
                Some(SetupStep::Busy | SetupStep::AwaitingOutside { .. }) | None => {
                    this.settle_without_outcome(cx);
                }
            },
            cx,
        );
    }

    fn apply_jars(&mut self, source: JarSource, jars: Vec<SetupTarget>, cx: &mut Context<Self>) {
        self.busy = None;
        self.outcome = jars
            .is_empty()
            .then_some(self.declaration.target_choice.as_ref())
            .flatten()
            .map(|choice| Outcome::Problem(user_text_string(&choice.none_available)));
        let keep = self
            .saved_jar
            .clone()
            .filter(|saved| jars.iter().any(|jar| &jar.id == saved));
        let only = match jars.as_slice() {
            [jar] => Some(jar.id.clone()),
            _ => None,
        };
        self.picked_jar = keep.or(only);
        self.jars = jars;
        self.jar_source = Some(source);
        cx.notify();
    }

    fn pick_jar(&mut self, jar_id: String, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.picked_jar = Some(jar_id);
        self.outcome = None;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if !self.can_save(cx) {
            return;
        }
        let target = self.picked_jar.clone();
        if self.picks_a_target() && target.is_none() {
            return;
        }
        let reuses_stored = self.picks_a_target() && self.jar_source != Some(JarSource::Pasted);
        let raw = if reuses_stored {
            String::new()
        } else {
            self.draft_token(cx)
        };
        let progress = Arc::clone(&self.launch.setup).commit(self.draft(raw, target));
        self.begin(Busy::Saving, cx);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            settled_step(progress),
            |this, step, cx| match step {
                Some(SetupStep::Succeeded(success)) => {
                    let line = success_line(&success);
                    this.token_saved(line, success.saved_target, cx);
                }
                Some(SetupStep::Failed(failure)) => this.fail(&failure, cx),
                Some(
                    SetupStep::Busy
                    | SetupStep::AwaitingOutside { .. }
                    | SetupStep::ChooseTarget { .. },
                )
                | None => this.settle_without_outcome(cx),
            },
            cx,
        );
    }

    fn token_saved(&mut self, line: String, jar: Option<String>, cx: &mut Context<Self>) {
        self.busy = None;
        self.has_token = Some(true);
        self.outcome = Some(Outcome::Success(line));
        if jar.is_some() {
            self.saved_jar = jar;
            self.picked_jar = None;
            if self.jar_source == Some(JarSource::Pasted) {
                self.jar_source = Some(JarSource::Stored);
            }
        }
        self.token.update(cx, |input, cx| input.clear(cx));
        cx.notify();
    }

    fn request_remove(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.has_token != Some(true) {
            return;
        }
        self.remove_pending = true;
        cx.notify();
    }

    fn cancel_remove(&mut self, cx: &mut Context<Self>) {
        self.remove_pending = false;
        cx.notify();
    }

    fn confirm_remove(&mut self, cx: &mut Context<Self>) {
        if !self.remove_pending {
            return;
        }
        self.remove_pending = false;
        self.begin(Busy::Removing, cx);
        let setup = Arc::clone(&self.launch.setup);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move { setup.forget().await },
            |this, result, cx| match result {
                Ok(()) => {
                    this.busy = None;
                    this.has_token = Some(false);
                    this.jars.clear();
                    this.jar_source = None;
                    this.picked_jar = None;
                    this.saved_jar = None;
                    this.outcome = Some(Outcome::Success(tr!("donation_token_removed")));
                    cx.notify();
                }
                Err(failure) => this.fail(&failure, cx),
            },
            cx,
        );
    }

    fn set_poll_interval(&mut self, requested: Duration, cx: &mut Context<Self>) {
        let Some(key) = self.poll_key().map(str::to_owned) else {
            return;
        };
        let Ok(requested_secs) = i64::try_from(requested.as_secs()) else {
            return;
        };
        self.poll_interval = Some(requested);
        let setup = Arc::clone(&self.launch.setup);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move {
                setup
                    .adjust(&key, QuickActionFieldValue::Int(requested_secs))
                    .await
            },
            |this, applied, cx| match applied {
                Ok(applied) => {
                    if let Some(applied) = interval_of(&applied) {
                        this.poll_interval = Some(applied);
                        cx.notify();
                    }
                }
                Err(failure) => {
                    tracing::warn!(%failure, "could not change the donation poll interval");
                }
            },
            cx,
        );
        cx.notify();
    }

    fn is_remove_pending(&self) -> bool {
        self.remove_pending
    }
}

async fn settled_step(mut progress: SetupProgress) -> Option<SetupStep> {
    let mut last = None;
    while let Some(step) = progress.next().await {
        let settled = step.is_settled();
        last = Some(step);
        if settled {
            break;
        }
    }
    last
}

fn interval_of(value: &QuickActionFieldValue) -> Option<Duration> {
    match value {
        QuickActionFieldValue::Int(secs) => u64::try_from(*secs).ok().map(Duration::from_secs),
        _ => None,
    }
}

fn success_line(success: &SetupSuccess) -> String {
    success
        .lines
        .iter()
        .map(user_text_string)
        .collect::<Vec<_>>()
        .join(LINE_JOINER)
}

fn jar_title(jar: &SetupTarget) -> String {
    user_text_string(&jar.title)
}

fn user_texts(texts: &[UserText]) -> Vec<String> {
    texts.iter().map(user_text_string).collect()
}

#[cfg(test)]
mod tests {
    use forge_storage::CredentialsRepo;
    use forge_storage::test_support::MemoryCredentials;
    use forge_types::VerbatimText;

    use forge_donatello::{DONATELLO_CREDENTIAL_ID, DonatelloConfig, DonatelloProvider};
    use forge_monobank::{MonobankConfig, MonobankProvider, MonobankRateLimits};
    use forge_platform_core::PlatformEndpoints;

    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::{
        alive_tasks, install_presentation, runtime, settle_until, settle_until_tasks_drain_to,
    };

    const SAVED_JAR: &str = "jar-saved";
    const OTHER_JAR: &str = "jar-other";
    const PASTED: &str = "pasted-token";

    type Build = fn(&Arc<MemoryCredentials>) -> (IntegrationId, Arc<dyn IntegrationSetup>);

    fn saved_monobank() -> MemoryCredentials {
        MemoryCredentials::holding(
            forge_monobank::MONOBANK_CREDENTIAL_ID,
            &format!(r#"{{"token":"stored-token","jar_id":"{SAVED_JAR}"}}"#),
        )
    }

    fn saved_donatello() -> MemoryCredentials {
        MemoryCredentials::holding(DONATELLO_CREDENTIAL_ID, "stored-token")
    }

    fn monobank(vault: &Arc<MemoryCredentials>) -> (IntegrationId, Arc<dyn IntegrationSetup>) {
        let config = MonobankConfig::new(&PlatformEndpoints::default());
        let gateways = forge_monobank::monobank_gateways(&config, MonobankRateLimits::official())
            .expect("the gateways build offline");
        (
            forge_monobank::MONOBANK_INTEGRATION.id,
            Arc::new(MonobankProvider::new(
                config,
                Arc::clone(vault) as Arc<dyn CredentialsRepo>,
                gateways,
                Arc::new(forge_events::test_support::NullPublisher),
            )),
        )
    }

    fn donatello(vault: &Arc<MemoryCredentials>) -> (IntegrationId, Arc<dyn IntegrationSetup>) {
        let config = DonatelloConfig::new(&PlatformEndpoints::default());
        let gateway =
            forge_donatello::donatello_gateway(&config, forge_donatello::default_rate_limiter())
                .expect("the gateway builds offline");
        (
            forge_donatello::DONATELLO_INTEGRATION.id,
            Arc::new(DonatelloProvider::new(
                config,
                Arc::clone(vault) as Arc<dyn CredentialsRepo>,
                gateway,
                Arc::new(forge_events::test_support::NullPublisher),
            )),
        )
    }

    fn open(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        build: Build,
        vault: &Arc<MemoryCredentials>,
    ) -> Entity<DonationSettingsView> {
        install_presentation(cx);
        let (integration, setup) = build(vault);
        let launch = DonationSettingsLaunch {
            integration,
            setup,
            rt_handle: rt.handle().clone(),
        };
        let view = cx.new(|cx| DonationSettingsView::new(launch, cx));
        settle_until(cx, rt, |cx| {
            view.read_with(cx, |view, _| view.has_token.is_some())
        });
        view
    }

    fn type_token(cx: &mut TestAppContext, view: &Entity<DonationSettingsView>, text: &str) {
        let token = view.read_with(cx, |view, _| view.token.clone());
        token.update(cx, |input, cx| {
            input.set_content(text.to_owned(), cx);
            cx.emit(InputEvent::Changed(text.to_owned().into()));
        });
        cx.run_until_parked();
    }

    fn jar(id: &str) -> SetupTarget {
        SetupTarget {
            id: id.to_owned(),
            title: VerbatimText::new(id).into(),
            details: Vec::new(),
        }
    }

    fn jars(ids: &[&str]) -> Vec<SetupTarget> {
        ids.iter().map(|id| jar(id)).collect()
    }

    #[gpui::test]
    fn the_check_button_needs_a_pasted_token_unless_monobank_already_holds_one(
        cx: &mut TestAppContext,
    ) {
        let rt = runtime();
        let cases: [(Build, MemoryCredentials, &str, bool, &str); 5] = [
            (
                monobank,
                saved_monobank(),
                "",
                true,
                "monobank lists the jars of the saved token",
            ),
            (
                monobank,
                MemoryCredentials::default(),
                "",
                false,
                "monobank with nothing saved or pasted",
            ),
            (
                monobank,
                MemoryCredentials::default(),
                PASTED,
                true,
                "monobank with a pasted token",
            ),
            (
                donatello,
                saved_donatello(),
                "",
                false,
                "donatello only checks a pasted token",
            ),
            (
                donatello,
                MemoryCredentials::default(),
                "  ",
                false,
                "whitespace is not a token",
            ),
        ];

        for (build, vault, field, expected, case) in cases {
            let vault = Arc::new(vault);
            let view = open(cx, &rt, build, &vault);
            type_token(cx, &view, field);

            assert_eq!(
                view.read_with(cx, |view, cx| view.can_check(cx)),
                expected,
                "{case}"
            );
        }
    }

    #[gpui::test]
    fn nothing_can_be_checked_or_saved_while_a_request_runs(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = open(cx, &rt, donatello, &Arc::new(MemoryCredentials::default()));
        type_token(cx, &view, PASTED);

        view.update(cx, |view, _| view.busy = Some(Busy::Checking));

        assert_eq!(
            view.read_with(cx, |view, cx| (view.can_check(cx), view.can_save(cx))),
            (false, false)
        );
    }

    #[gpui::test]
    fn donatello_can_be_saved_only_with_a_pasted_token(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = open(cx, &rt, donatello, &Arc::new(saved_donatello()));

        for (field, expected) in [("", false), ("   ", false), (PASTED, true)] {
            type_token(cx, &view, field);
            assert_eq!(
                view.read_with(cx, |view, cx| view.can_save(cx)),
                expected,
                "{field:?}"
            );
        }
    }

    #[gpui::test]
    fn monobank_can_be_saved_only_when_it_would_change_the_stored_choice(cx: &mut TestAppContext) {
        let rt = runtime();
        let cases = [
            (
                JarSource::Stored,
                "",
                Some(SAVED_JAR),
                false,
                "the saved jar again",
            ),
            (
                JarSource::Stored,
                "",
                Some(OTHER_JAR),
                true,
                "another jar of the saved token",
            ),
            (JarSource::Stored, "", None, false, "no jar picked"),
            (
                JarSource::Pasted,
                PASTED,
                Some(SAVED_JAR),
                true,
                "a new token for the same jar",
            ),
            (
                JarSource::Pasted,
                "",
                Some(OTHER_JAR),
                false,
                "pasted jars after the field was emptied",
            ),
        ];

        for (source, field, picked, expected, case) in cases {
            let view = open(cx, &rt, monobank, &Arc::new(saved_monobank()));
            type_token(cx, &view, field);
            view.update(cx, |view, cx| {
                view.apply_jars(source, jars(&[SAVED_JAR, OTHER_JAR]), cx);
                view.picked_jar = picked.map(str::to_owned);
            });

            assert_eq!(
                view.read_with(cx, |view, cx| view.can_save(cx)),
                expected,
                "{case}"
            );
        }
    }

    #[gpui::test]
    fn monobank_without_a_saved_token_cannot_save_a_stored_listing(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = open(cx, &rt, monobank, &Arc::new(MemoryCredentials::default()));

        view.update(cx, |view, cx| {
            view.apply_jars(JarSource::Stored, jars(&[OTHER_JAR]), cx);
        });

        assert!(!view.read_with(cx, |view, cx| view.can_save(cx)));
    }

    #[gpui::test]
    fn loading_jars_preselects_the_saved_jar_or_the_only_one(cx: &mut TestAppContext) {
        let rt = runtime();
        let cases = [
            (
                &[OTHER_JAR, SAVED_JAR][..],
                Some(SAVED_JAR),
                "the saved jar stays selected",
            ),
            (
                &[OTHER_JAR][..],
                Some(OTHER_JAR),
                "a single jar is selected for the user",
            ),
            (
                &[OTHER_JAR, "jar-third"][..],
                None,
                "a choice between unsaved jars is left open",
            ),
        ];

        for (listed, expected, case) in cases {
            let view = open(cx, &rt, monobank, &Arc::new(saved_monobank()));

            view.update(cx, |view, cx| {
                view.apply_jars(JarSource::Stored, jars(listed), cx)
            });

            view.read_with(cx, |view, _| {
                assert_eq!(view.picked_jar.as_deref(), expected, "{case}");
                assert_eq!(view.outcome, None, "{case}");
            });
        }
    }

    #[gpui::test]
    fn an_account_without_jars_is_reported_and_leaves_nothing_selected(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = open(cx, &rt, monobank, &Arc::new(saved_monobank()));
        view.update(cx, |view, _| view.busy = Some(Busy::LoadingJars));

        view.update(cx, |view, cx| {
            view.apply_jars(JarSource::Stored, Vec::new(), cx)
        });

        view.read_with(cx, |view, _| {
            let none_available = view
                .declaration
                .target_choice
                .as_ref()
                .map(|choice| user_text_string(&choice.none_available));
            assert_eq!(view.picked_jar, None);
            assert_eq!(view.busy, None);
            assert_eq!(view.outcome, none_available.map(Outcome::Problem));
        });
    }

    #[gpui::test]
    fn editing_the_token_drops_jars_loaded_from_the_pasted_one_only(cx: &mut TestAppContext) {
        let rt = runtime();
        for (source, kept) in [(JarSource::Pasted, false), (JarSource::Stored, true)] {
            let view = open(cx, &rt, monobank, &Arc::new(saved_monobank()));
            type_token(cx, &view, PASTED);
            view.update(cx, |view, cx| {
                view.apply_jars(source, jars(&[OTHER_JAR]), cx);
            });

            type_token(cx, &view, "pasted-token-edited");

            view.read_with(cx, |view, _| {
                assert_eq!(!view.jars.is_empty(), kept, "{source:?}");
                assert_eq!(view.picked_jar.is_some(), kept, "{source:?}");
            });
        }
    }

    #[gpui::test]
    fn confirming_a_removal_nobody_asked_for_removes_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let vault = Arc::new(saved_donatello());
        let view = open(cx, &rt, donatello, &vault);
        let background_tasks = alive_tasks(&rt);

        view.update(cx, |view, cx| view.confirm_remove(cx));
        settle_until_tasks_drain_to(cx, &rt, background_tasks);

        assert!(!vault.ids().is_empty(), "the stored token was deleted");
        view.read_with(cx, |view, _| {
            assert_eq!(view.has_token, Some(true));
            assert_eq!(view.busy, None);
        });
    }

    #[gpui::test]
    fn a_requested_removal_once_confirmed_forgets_the_token_and_the_jar(cx: &mut TestAppContext) {
        let rt = runtime();
        let vault = Arc::new(saved_monobank());
        let view = open(cx, &rt, monobank, &vault);

        view.update(cx, |view, cx| {
            view.request_remove(cx);
            view.confirm_remove(cx);
        });
        settle_until(cx, &rt, |cx| {
            view.read_with(cx, |view, _| view.has_token == Some(false))
        });

        assert!(vault.ids().is_empty());
        view.read_with(cx, |view, _| assert_eq!(view.shown_jar(), None));
    }
}
