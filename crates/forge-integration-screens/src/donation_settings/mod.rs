use std::sync::Arc;
use std::time::Duration;

use forge_components::{InputEvent, TextInput, tr};
use forge_platform_core::{AccountTarget, SavedAccount, TokenCheck};
use forge_storage::{CredentialsRepo, SettingsRepo, has_credentials_for};
use gpui::{AppContext as _, Context, Entity, Subscription, Window};

use forge_host::donation_services::DonationService;
use forge_ui_base::{ErrorSink, SnapshotWriter, WriteOutcome};

mod problem;
mod render;

use problem::{TokenProblem, problem_message};
pub(crate) use render::remove_confirm;

const TOKEN_FONT_SIZE: gpui::Rems = forge_components::FONT_XS;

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
    pub(crate) service: DonationService,
    pub(crate) credentials: Arc<dyn CredentialsRepo>,
    pub(crate) settings: Arc<dyn SettingsRepo>,
    pub(crate) rt_handle: tokio::runtime::Handle,
}

pub(crate) struct DonationSettingsView {
    launch: DonationSettingsLaunch,
    token: Entity<TextInput>,
    token_revealed: bool,
    has_token: Option<bool>,
    busy: Option<Busy>,
    outcome: Option<Outcome>,
    jars: Vec<AccountTarget>,
    jar_source: Option<JarSource>,
    picked_jar: Option<String>,
    saved_jar: Option<String>,
    poll_interval: Option<Duration>,
    poll_writer: SnapshotWriter,
    remove_pending: bool,
    _token_sub: Subscription,
}

impl DonationSettingsView {
    pub(crate) fn new(launch: DonationSettingsLaunch, cx: &mut Context<Self>) -> Self {
        let token = cx.new(|cx| {
            TextInput::new(tr!("donation_token_placeholder"), cx)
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
        let poll_writer = SnapshotWriter::new(&launch.rt_handle);
        let mut view = Self {
            launch,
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
            poll_writer,
            remove_pending: false,
            _token_sub: token_sub,
        };
        view.load_stored(cx);
        view
    }

    fn service_name(&self) -> &'static str {
        self.launch.service.setup().brand_name()
    }

    fn picks_a_target(&self) -> bool {
        self.launch.service.setup().picks_a_target()
    }

    pub(crate) fn focus_token(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.token.update(cx, |input, cx| input.focus(window, cx));
    }

    fn load_stored(&mut self, cx: &mut Context<Self>) {
        let credentials = Arc::clone(&self.launch.credentials);
        let service = self.launch.service.clone();
        let settings = Arc::clone(&self.launch.settings);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move {
                let present = has_credentials_for(credentials.as_ref(), service.id()).await;
                let jar = service.setup().stored_target().await;
                let interval = service.shown_poll_interval(settings.as_ref()).await;
                (present, jar, interval)
            },
            |this, (present, jar, interval), cx| {
                match present {
                    Ok(present) => this.has_token = Some(present),
                    Err(error) => {
                        tracing::warn!(error = %error, "could not tell whether a donation token is stored");
                    }
                }
                this.saved_jar = jar;
                this.poll_interval = interval;
                cx.notify();
            },
            cx,
        );
    }

    fn draft_token(&self, cx: &gpui::App) -> String {
        self.token.read(cx).content().trim().to_owned()
    }

    fn can_check(&self, cx: &gpui::App) -> bool {
        if self.busy.is_some() {
            return false;
        }
        let pasted = !self.draft_token(cx).is_empty();
        if self.picks_a_target() {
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
        let page = self.launch.service.setup().token_page();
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

    fn fail(&mut self, problem: &TokenProblem, cx: &mut Context<Self>) {
        self.busy = None;
        self.outcome = Some(Outcome::Problem(problem_message(
            problem,
            self.service_name(),
        )));
        cx.notify();
    }

    fn check_token(&mut self, cx: &mut Context<Self>) {
        if !self.can_check(cx) {
            return;
        }
        let setup = self.launch.service.setup();
        let raw = self.draft_token(cx);
        let source = if raw.is_empty() {
            JarSource::Stored
        } else {
            JarSource::Pasted
        };
        let busy = if setup.picks_a_target() {
            Busy::LoadingJars
        } else {
            Busy::Checking
        };
        self.begin(busy, cx);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move {
                match source {
                    JarSource::Pasted => setup.check_token(&raw).await,
                    JarSource::Stored => setup.stored_targets().await.map(TokenCheck::Targets),
                }
            },
            move |this, result, cx| match result {
                Ok(TokenCheck::Account { nickname }) => {
                    this.busy = None;
                    this.outcome = Some(Outcome::Success(token_works_line(nickname)));
                    cx.notify();
                }
                Ok(TokenCheck::Targets(targets)) => this.apply_jars(source, targets, cx),
                Err(problem) => this.fail(&problem, cx),
            },
            cx,
        );
    }

    fn apply_jars(&mut self, source: JarSource, jars: Vec<AccountTarget>, cx: &mut Context<Self>) {
        self.busy = None;
        self.outcome = jars
            .is_empty()
            .then(|| Outcome::Problem(tr!("donation_jar_none")));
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
        let setup = self.launch.service.setup();
        let raw = self.draft_token(cx);
        let target = self.picked_jar.clone();
        let source = self.jar_source;
        if setup.picks_a_target() && target.is_none() {
            return;
        }
        self.begin(Busy::Saving, cx);
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move {
                match (source, target) {
                    (Some(JarSource::Stored) | None, Some(target)) => {
                        setup.select_target(&target).await
                    }
                    (_, target) => setup.save_token(&raw, target.as_deref()).await,
                }
            },
            |this, result, cx| match result {
                Ok(SavedAccount::Account { nickname }) => {
                    this.token_saved(token_saved_line(nickname), None, cx);
                }
                Ok(SavedAccount::Target(target)) => {
                    let line = tr!("donation_jar_saved", jar = jar_title(&target));
                    this.token_saved(line, Some(target.id), cx);
                }
                Err(problem) => this.fail(&problem, cx),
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
        let setup = self.launch.service.setup();
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move { setup.remove_token().await },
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
                Err(problem) => this.fail(&problem, cx),
            },
            cx,
        );
    }

    fn set_poll_interval(&mut self, requested: Duration, cx: &mut Context<Self>) {
        let Some(applied) = self.launch.service.apply_poll_interval(requested) else {
            return;
        };
        self.poll_interval = Some(applied);
        let settings = Arc::clone(&self.launch.settings);
        let service = self.launch.service.clone();
        self.poll_writer.write(
            async move { service.keep_poll_interval(settings.as_ref(), applied).await },
            |_, outcome, _| {
                if let WriteOutcome::Failed(error) = outcome {
                    tracing::warn!(%error, "could not keep the donation poll interval");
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

fn jar_title(jar: &AccountTarget) -> String {
    jar.title
        .clone()
        .unwrap_or_else(|| tr!("donation_jar_untitled"))
}

fn token_works_line(nickname: Option<String>) -> String {
    match nickname {
        Some(name) => tr!("donation_token_works_as", name = name),
        None => tr!("donation_token_works"),
    }
}

fn token_saved_line(nickname: Option<String>) -> String {
    match nickname {
        Some(name) => tr!("donation_token_saved_as", name = name),
        None => tr!("donation_token_saved"),
    }
}
