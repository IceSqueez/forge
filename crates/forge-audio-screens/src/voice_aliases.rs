use forge_components::FONT_LABEL;
use forge_components::FONT_META;
use forge_components::FONT_ROLE_BADGE;
use forge_components::FONT_ROW;
use forge_components::SEARCH_FIELD_WIDTH;
use forge_components::design_rems;
use forge_components::focus_inside_modal;
use forge_integration_presence::platform_color;
use forge_ui_base::RepoFailure;
use std::future::Future;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, BORDER_THIN, ColumnWidth, Confirm, ConfirmTone, DataRow, Density, FONT_XS,
    FONT_XXS, ForgePalette, Icon, KeyActivated, Picker, PickerEvent, PickerItem, PickerLabels,
    Radius, SearchState, Spacing, ToastKind, avatar_tile, badge, card, column, confirm_modal,
    data_table, dropdown, empty_state, error_row, error_row_with_retry, hash_accent, icon, overlay,
    primary_button_with_icon, radius, scaled, segment, segmented, spacing, status_dot, toolbar_row,
    tr, virtual_table, with_alpha,
};
use forge_speak_queue::{AliasKey, SpeakCommand, SpeakQueueHandle};
use forge_speech_types::AliasState;
use forge_speech_types::{AliasId, AssignmentStrategy, EngineId, TtsVoice, VoiceAlias, VoiceId};
use forge_storage::{SettingsRepo, StorageError, ViewerRepo, VoiceAliasRepo};
use forge_tts_core::engine_display_name;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FontWeight, Rems, Rgba, SharedString,
    Subscription, UniformListScrollHandle, Window, div, prelude::*, px,
};

use crate::audio_failure::speak_failure;
use crate::tts_engine_roster::load_engine_roster;
use crate::voice_alias_form::{
    AliasForm, AliasFormEvent, AliasIdentity, AliasScope, AliasValues, alias_key_scope,
    format_optional_number,
};
use crate::voice_alias_store::{
    ListedAlias, list_aliases, names_unknown_youtube_viewer, save_alias, viewer_id_key,
};
use crate::voice_test_text::{
    default_voice_test_text, spoken_voice_test_text, voice_preview_request,
};
use forge_components::PushToast;
use forge_form_kit::voice_row_sublabel;
use forge_ui_base::{LoadNotice, NoticeWidth, load_notice};
use forge_ui_base::{Loadable, SnapshotWriter, WriteOutcome};

mod rendering;

const ACTIONS_W: gpui::Rems = design_rems(90.0);
const AVATAR: gpui::Rems = design_rems(22.0);
const TABLE_RADIUS: gpui::Rems = design_rems(8.0);
const ROLE_BADGE_FS: Rems = FONT_ROLE_BADGE;
const ENGINE_GLYPH: gpui::Rems = design_rems(12.0);
const ACTION_GLYPH: gpui::Rems = design_rems(13.0);
const BANNER_ICON: gpui::Rems = design_rems(18.0);
const ROW_PAD_V: gpui::Pixels = px(9.0);
const ROW_PAD_H: gpui::Pixels = px(12.0);
const ROW_HOVER_ALPHA: f32 = 0.08;
const HEADER_PAD_V: gpui::Pixels = px(7.0);
const HEADER_PAD_H: gpui::Pixels = px(12.0);
const FOOTER_PAD_TOP: gpui::Pixels = px(8.0);
const VOICE_FS: Rems = FONT_LABEL;
const META_FS: Rems = FONT_META;
const PAGE_PAD_H: gpui::Pixels = px(18.0);
const PAGE_GAP_V: gpui::Pixels = px(12.0);
const BANNER_PAD_V: gpui::Pixels = px(12.0);
const BANNER_PAD_H: gpui::Pixels = px(14.0);
const BANNER_HEADING_MIN_W: gpui::Rems = design_rems(220.0);
const BANNER_GAP: gpui::Pixels = px(14.0);
const BANNER_TITLE_FS: Rems = FONT_ROW;
const BANNER_TITLE_MB: gpui::Rems = design_rems(1.0);
const PLATFORM_DOT: gpui::Rems = design_rems(6.0);
const PLATFORM_BADGE_PAD_V: gpui::Pixels = px(1.0);

const VIEWER_GROW: f32 = 1.4;
const VOICE_GROW: f32 = 1.6;
const PITCH_GROW: f32 = 0.8;
const SPEED_GROW: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StrategyChoice {
    DeterministicByName,
    Random,
    SingleVoice,
}

struct SingleVoice {
    voice_id: VoiceId,
    engine_id: EngineId,
}

struct VoicePicker {
    picker: Entity<Picker>,
    voices: Arc<Vec<TtsVoice>>,
    _sub: Subscription,
}

impl StrategyChoice {
    const ALL: [StrategyChoice; 3] = [
        StrategyChoice::DeterministicByName,
        StrategyChoice::Random,
        StrategyChoice::SingleVoice,
    ];

    fn label(self) -> String {
        match self {
            StrategyChoice::DeterministicByName => tr!("tts_aliases_strategy_deterministic"),
            StrategyChoice::Random => tr!("tts_aliases_strategy_random"),
            StrategyChoice::SingleVoice => tr!("tts_aliases_strategy_single"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            StrategyChoice::DeterministicByName => "deterministic",
            StrategyChoice::Random => "random",
            StrategyChoice::SingleVoice => "single",
        }
    }
}

struct AliasRow {
    id: AliasId,
    viewer_id: String,
    viewer_name: String,
    platform: AliasScope,
    engine_id: String,
    engine_label: String,
    voice_id: String,
    pitch_semitones: Option<f32>,
    rate_multiplier: Option<f32>,
    blocked: bool,
    known_viewer: bool,
}

pub(crate) struct VoiceAliasesView {
    repo: Arc<dyn VoiceAliasRepo>,
    viewer_repo: Arc<dyn ViewerRepo>,
    settings: Arc<dyn SettingsRepo>,
    speak: Option<SpeakQueueHandle>,
    rt_handle: tokio::runtime::Handle,
    list_load: Loadable<()>,
    strategy: Loadable<StrategyChoice>,
    strategy_writer: SnapshotWriter,
    strategy_error: Option<String>,
    single_voice: Option<SingleVoice>,
    voice_picker: Option<VoicePicker>,
    aliases: Vec<AliasRow>,
    visible: Vec<usize>,
    total_count: usize,
    viewer_count: usize,
    search: SearchState,
    table_scroll: UniformListScrollHandle,
    form: Option<Entity<AliasForm>>,
    _form_sub: Option<Subscription>,
    pending_delete: Confirm<AliasId>,
    _search_sub: Subscription,
}

impl VoiceAliasesView {
    pub(crate) fn new(
        repo: Arc<dyn VoiceAliasRepo>,
        viewer_repo: Arc<dyn ViewerRepo>,
        settings: Arc<dyn SettingsRepo>,
        speak: Option<SpeakQueueHandle>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = SearchState::new(cx, tr!("tts_aliases_search_placeholder"));
        let search_sub = cx.subscribe(search.field(), |this: &mut Self, _input, event, cx| {
            if this.search.on_changed(event) {
                this.rebuild_visible();
                cx.notify();
            }
        });

        let strategy_writer = SnapshotWriter::new(&rt_handle);
        let mut view = Self {
            repo,
            viewer_repo,
            settings,
            speak,
            rt_handle,
            list_load: Loadable::Loading,
            strategy: Loadable::Loading,
            strategy_writer,
            strategy_error: None,
            single_voice: None,
            voice_picker: None,
            aliases: Vec::new(),
            visible: Vec::new(),
            total_count: 0,
            viewer_count: 0,
            search,
            table_scroll: UniformListScrollHandle::new(),
            form: None,
            _form_sub: None,
            pending_delete: Confirm::default(),
            _search_sub: search_sub,
        };
        view.reload(cx);
        view.load_strategy(cx);
        view
    }

    fn load_strategy(&mut self, cx: &mut Context<Self>) {
        self.strategy = Loadable::Loading;
        let repo = Arc::clone(&self.repo);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { repo.get_strategy().await },
            |this, result: Result<AssignmentStrategy, StorageError>, cx| {
                if let Err(error) = &result {
                    tracing::warn!(%error, "failed to load the voice assignment strategy");
                }
                if let Ok(strategy) = &result {
                    this.single_voice = single_voice_of(strategy);
                }
                this.strategy = Loadable::settled(result.map(|s| choice_from_strategy(&s)));
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn retry_strategy(&mut self, cx: &mut Context<Self>) {
        self.strategy_error = None;
        self.load_strategy(cx);
    }

    fn strategy_write_settled(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        match outcome {
            WriteOutcome::Written => self.strategy_error = None,
            WriteOutcome::Superseded => {}
            WriteOutcome::Failed(error) => {
                self.strategy_error = Some(error.text());
                self.load_strategy(cx);
            }
        }
    }

    fn retry_load(&mut self, cx: &mut Context<Self>) {
        self.list_load = Loadable::Loading;
        self.reload(cx);
        cx.notify();
    }

    fn on_list_load_failed(&mut self, failure: RepoFailure, cx: &mut Context<Self>) {
        if !self.aliases.is_empty() {
            self.on_repo_error(&failure, cx);
        }
        self.list_load = Loadable::Failed(failure);
        cx.notify();
    }

    fn reload(&self, cx: &mut Context<Self>) {
        let repo = Arc::clone(&self.repo);
        let viewer_repo = Arc::clone(&self.viewer_repo);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let aliases = list_aliases(repo.as_ref(), viewer_repo.as_ref())
                    .await
                    .map_err(RepoFailure::from)?;
                let viewers = viewer_repo.count().await.map_err(RepoFailure::from)?;
                Ok::<_, RepoFailure>((aliases, viewers))
            },
            |this, result, cx| match result {
                Ok((aliases, viewers)) => this.apply_loaded(aliases, viewers, cx),
                Err(failure) => this.on_list_load_failed(failure, cx),
            },
            cx,
        );
    }

    fn spawn_write(
        &self,
        work: impl Future<Output = Result<Vec<ListedAlias>, RepoFailure>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        forge_ui_base::run_async(
            &self.rt_handle,
            work,
            |this, result, cx| match result {
                Ok(aliases) => this.apply_aliases(aliases, cx),
                Err(failure) => this.on_repo_error(&failure, cx),
            },
            cx,
        );
    }

    fn apply_loaded(&mut self, aliases: Vec<ListedAlias>, viewers: u64, cx: &mut Context<Self>) {
        self.viewer_count = usize::try_from(viewers).unwrap_or(usize::MAX);
        self.set_roster(aliases);
        cx.notify();
    }

    fn apply_aliases(&mut self, aliases: Vec<ListedAlias>, cx: &mut Context<Self>) {
        self.set_roster(aliases);
        cx.notify();
    }

    fn set_roster(&mut self, aliases: Vec<ListedAlias>) {
        self.total_count = aliases.len();
        self.aliases = aliases.into_iter().map(row_from_alias).collect();
        self.rebuild_visible();
        self.list_load = Loadable::Loaded(());
    }

    fn row_by_id(&self, id: &AliasId) -> Option<&AliasRow> {
        self.aliases.iter().find(|row| row.id == *id)
    }

    fn rebuild_visible(&mut self) {
        self.visible = self
            .aliases
            .iter()
            .enumerate()
            .filter(|(_, a)| self.search.matches(&a.viewer_name))
            .map(|(index, _)| index)
            .collect();
    }

    fn on_repo_error(&mut self, failure: &RepoFailure, cx: &mut Context<Self>) {
        tracing::warn!(error = %failure, "voice aliases operation failed");
        let message = failure.text();
        cx.push_toast(
            ToastKind::Error,
            tr!("tts_aliases_operation_failed", error = message.as_str()),
        );
        cx.notify();
    }

    fn choose_strategy(
        &mut self,
        choice: StrategyChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            StrategyChoice::SingleVoice => self.open_voice_picker(window, cx),
            other => self.set_strategy(other, cx),
        }
    }

    fn set_strategy(&mut self, choice: StrategyChoice, cx: &mut Context<Self>) {
        let strategy = match choice {
            StrategyChoice::DeterministicByName => AssignmentStrategy::DeterministicByName,
            StrategyChoice::Random => AssignmentStrategy::Random,
            StrategyChoice::SingleVoice => return,
        };
        self.persist_strategy(strategy, cx);
    }

    fn open_voice_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.strategy.is_loaded() {
            return;
        }
        let voices = self.available_voices();
        if voices.is_empty() {
            self.strategy_error = Some(tr!("tts_aliases_strategy_no_voices"));
            cx.notify();
            return;
        }
        let items = voices
            .iter()
            .enumerate()
            .map(|(index, voice)| PickerItem {
                id: index.to_string().into(),
                label: voice.name.clone().into(),
                sublabel: Some(voice_row_sublabel(voice).into()),
                icon: None,
            })
            .collect();
        let labels = PickerLabels {
            placeholder: tr!("tts_aliases_strategy_voice_search").into(),
            empty: tr!("widget_picker_no_results").into(),
        };
        let picker = cx.new(|cx| Picker::new(labels, items, cx));
        let sub = cx.subscribe(&picker, Self::on_voice_picker_event);
        picker.update(cx, |p, cx| p.focus(window, cx));
        self.strategy_error = None;
        self.voice_picker = Some(VoicePicker {
            picker,
            voices,
            _sub: sub,
        });
        cx.notify();
    }

    fn available_voices(&self) -> Arc<Vec<TtsVoice>> {
        self.speak
            .as_ref()
            .map(|speak| speak.available_voices())
            .unwrap_or_default()
    }

    fn on_voice_picker_event(
        &mut self,
        _picker: Entity<Picker>,
        event: &PickerEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.voice_picker.take() else {
            return;
        };
        if let PickerEvent::Selected(id) = event
            && let Some(voice) = id
                .parse::<usize>()
                .ok()
                .and_then(|ix| pending.voices.get(ix))
        {
            self.persist_strategy(
                AssignmentStrategy::Single {
                    voice_id: voice.id.clone(),
                    engine_id: voice.engine_id.clone(),
                },
                cx,
            );
        }
        cx.notify();
    }

    fn close_voice_picker(&mut self, cx: &mut Context<Self>) {
        self.voice_picker = None;
        cx.notify();
    }

    fn persist_strategy(&mut self, strategy: AssignmentStrategy, cx: &mut Context<Self>) {
        if !self.strategy.is_loaded() {
            return;
        }
        if let Some(current) = self.strategy.loaded_mut() {
            *current = choice_from_strategy(&strategy);
        }
        self.single_voice = single_voice_of(&strategy);
        let repo = Arc::clone(&self.repo);
        let speak = self.speak.clone();
        self.strategy_writer.write(
            async move {
                repo.set_strategy(&strategy).await?;
                if let Some(handle) = speak
                    && let Err(error) = handle.send(SpeakCommand::SetStrategy(strategy)).await
                {
                    tracing::warn!(%error, "voice strategy hot-reload failed");
                }
                Ok::<(), StorageError>(())
            },
            Self::strategy_write_settled,
            cx,
        );
        cx.notify();
    }

    fn open_assign(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let roster = load_engine_roster(self.speak.as_ref());
        let voices = self.available_voices();
        let form = cx.new(|cx| {
            AliasForm::new(
                None,
                None,
                false,
                AliasValues::default(),
                roster,
                voices,
                cx,
            )
        });
        self.mount_form(form, window, cx);
    }

    fn open_edit(&mut self, id: &AliasId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.row_by_id(id) else {
            return;
        };
        let identity = AliasIdentity {
            key: row.viewer_id.clone(),
            name: row.viewer_name.clone(),
            platform: row.platform,
        };
        let values = AliasValues {
            engine: Some(row.engine_id.clone()),
            voice: row.voice_id.clone(),
            pitch: format_optional_number(row.pitch_semitones),
            rate: format_optional_number(row.rate_multiplier),
            blocked: row.blocked,
        };
        let id = row.id.clone();
        let roster = load_engine_roster(self.speak.as_ref());
        let voices = self.available_voices();
        let form = cx.new(|cx| {
            AliasForm::new(
                Some(id),
                Some(identity),
                row.known_viewer,
                values,
                roster,
                voices,
                cx,
            )
        });
        self.mount_form(form, window, cx);
    }

    fn mount_form(&mut self, form: Entity<AliasForm>, window: &mut Window, cx: &mut Context<Self>) {
        focus_inside_modal(window, cx, |window, cx| {
            form.update(cx, |f, cx| f.focus(window, cx))
        });
        self._form_sub = Some(cx.subscribe(&form, Self::on_form_event));
        self.form = Some(form);
        cx.notify();
    }

    fn on_form_event(
        &mut self,
        _form: Entity<AliasForm>,
        event: &AliasFormEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            AliasFormEvent::Submit(alias) => self.persist(alias.clone(), cx),
            AliasFormEvent::Cancel => self.close_form(cx),
        }
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        self._form_sub = None;
        cx.notify();
    }

    fn persist(&mut self, alias: VoiceAlias, cx: &mut Context<Self>) {
        if let Some(form) = self.form.as_ref() {
            form.update(cx, |f, cx| f.set_saving(true, cx));
        }
        cx.notify();

        let repo = Arc::clone(&self.repo);
        let viewer_repo = Arc::clone(&self.viewer_repo);
        let speak = self.speak.clone();
        let (replaces_existing, typed_viewer) = self.form.as_ref().map_or((false, false), |form| {
            let form = form.read(cx);
            (form.is_editing(), form.names_the_viewer())
        });
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                let alias = if typed_viewer {
                    VoiceAlias {
                        alias_key: viewer_id_key(viewer_repo.as_ref(), alias.alias_key).await?,
                        ..alias
                    }
                } else {
                    alias
                };
                if typed_viewer
                    && names_unknown_youtube_viewer(viewer_repo.as_ref(), &alias.alias_key).await?
                {
                    return Ok(None);
                }
                save_alias(repo.as_ref(), speak.as_ref(), &alias, replaces_existing).await?;
                list_aliases(repo.as_ref(), viewer_repo.as_ref())
                    .await
                    .map(Some)
            },
            |this, result, cx| match result {
                Ok(Some(aliases)) => {
                    this.apply_aliases(aliases, cx);
                    this.close_form(cx);
                }
                Ok(None) => {
                    if let Some(form) = this.form.as_ref() {
                        form.update(cx, |f, cx| f.set_saving(false, cx));
                    }
                    cx.push_toast(ToastKind::Error, tr!("tts_aliases_youtube_viewer_unknown"));
                    cx.notify();
                }
                Err(error) => {
                    if let Some(form) = this.form.as_ref() {
                        form.update(cx, |f, cx| f.set_saving(false, cx));
                    }
                    if matches!(error, StorageError::AliasViewerTaken) {
                        tracing::warn!(error = %error, "voice alias viewer already taken");
                        cx.push_toast(ToastKind::Error, tr!("tts_aliases_viewer_taken"));
                        cx.notify();
                    } else {
                        this.on_repo_error(&error.into(), cx);
                    }
                }
            },
            cx,
        );
    }

    fn preview(&self, id: &AliasId, cx: &mut Context<Self>) {
        let Some(row) = self.row_by_id(id) else {
            return;
        };
        if row.blocked {
            return;
        }
        let Some(handle) = self.speak.clone() else {
            return;
        };
        let viewer_id = row.viewer_id.clone();
        let viewer_name = row.viewer_name.clone();
        let default_text = default_voice_test_text();
        let settings = Arc::clone(&self.settings);
        forge_ui_base::report_failure(
            &self.rt_handle,
            async move {
                let stored = forge_storage::voice_test_text(settings.as_ref())
                    .await
                    .map_err(RepoFailure::from)?;
                let text = spoken_voice_test_text(stored.as_deref().unwrap_or(""), &default_text);
                let request = voice_preview_request(text, viewer_id, viewer_name, None);
                handle
                    .send(SpeakCommand::Preview(request))
                    .await
                    .map_err(speak_failure)
            },
            forge_ui_base::ErrorSink::Toast,
            tr!("tts_aliases_preview_failed"),
            cx,
        );
    }

    fn request_delete(&mut self, id: AliasId, cx: &mut Context<Self>) {
        self.pending_delete.request(id);
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.pending_delete.cancel();
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_delete.take() else {
            return;
        };
        let Some(row) = self.row_by_id(&pending) else {
            cx.notify();
            return;
        };
        let id = row.id.clone();
        cx.notify();

        let repo = Arc::clone(&self.repo);
        let viewer_repo = Arc::clone(&self.viewer_repo);
        let speak = self.speak.clone();
        self.spawn_write(
            async move {
                repo.delete(&id).await.map_err(RepoFailure::from)?;
                if let Some(handle) = speak
                    && let Err(e) = handle.send(SpeakCommand::RemoveAlias(id)).await
                {
                    tracing::warn!(error = %e, "voice alias hot-reload (remove) failed");
                }
                list_aliases(repo.as_ref(), viewer_repo.as_ref())
                    .await
                    .map_err(RepoFailure::from)
            },
            cx,
        );
    }

    fn voice_label(&self, voice: &SingleVoice) -> String {
        self.available_voices()
            .iter()
            .find(|known| known.id == voice.voice_id && known.engine_id == voice.engine_id)
            .map_or_else(|| voice.voice_id.0.clone(), |known| known.name.clone())
    }
}

fn row_from_alias(listed: ListedAlias) -> AliasRow {
    let ListedAlias {
        alias: a,
        known_viewer,
    } = listed;
    let engine = a.engine_id.0;
    let engine_label = engine_display_name(&engine).to_owned();
    let voice = a.voice_id.0;
    let platform = alias_key_scope(&AliasKey::parse(&a.alias_key));
    AliasRow {
        id: a.id,
        viewer_id: a.alias_key,
        viewer_name: a.viewer_name,
        platform,
        engine_id: engine,
        engine_label,
        voice_id: voice,
        pitch_semitones: a.pitch_semitones,
        rate_multiplier: a.rate_multiplier,
        blocked: matches!(a.state, AliasState::Blocked),
        known_viewer,
    }
}

fn single_voice_of(strategy: &AssignmentStrategy) -> Option<SingleVoice> {
    match strategy {
        AssignmentStrategy::Single {
            voice_id,
            engine_id,
        } => Some(SingleVoice {
            voice_id: voice_id.clone(),
            engine_id: engine_id.clone(),
        }),
        AssignmentStrategy::DeterministicByName | AssignmentStrategy::Random => None,
    }
}

fn choice_from_strategy(strategy: &AssignmentStrategy) -> StrategyChoice {
    match strategy {
        AssignmentStrategy::DeterministicByName => StrategyChoice::DeterministicByName,
        AssignmentStrategy::Random => StrategyChoice::Random,
        AssignmentStrategy::Single { .. } => StrategyChoice::SingleVoice,
    }
}

#[cfg(test)]
mod tests {
    use forge_types::RecoverMutex;
    use forge_ui_base::test_support::in_test_app;
    use rstest::rstest;

    use forge_components::ThemeId;
    use forge_speech_types::{EngineId, VoiceId};
    use forge_storage::{DataProvider, Language};
    use gpui::{TestAppContext, VisualTestContext};
    use tempfile::TempDir;

    use super::*;
    use crate::test_support::install_language;
    use forge_storage::settings::core_settings::TTS_VOICE_TEST_TEXT;

    use crate::test_support::{
        LiveAliases, alias_shape, error_toasts, live_alias, runtime, sandboxed_provider,
        settle_until, spawn_speak_queue,
    };
    use forge_components::Presentation;
    use forge_components::Toasts;

    fn test_settings() -> Arc<dyn SettingsRepo> {
        crate::test_support::test_backend().0.settings_repo()
    }

    struct Fixture {
        backend: Arc<dyn DataProvider>,
        _sandbox: TempDir,
        resolver: LiveAliases,
        view: Entity<VoiceAliasesView>,
    }

    struct Services {
        backend: Arc<dyn DataProvider>,
        sandbox: TempDir,
        speak: forge_speak_queue::SpeakQueueHandle,
        resolver: LiveAliases,
    }

    impl Services {
        fn view(
            &self,
            rt: &tokio::runtime::Runtime,
            cx: &mut Context<VoiceAliasesView>,
        ) -> VoiceAliasesView {
            VoiceAliasesView::new(
                self.backend.voice_alias_repo(),
                self.backend.viewer_repo(),
                self.backend.settings_repo(),
                Some(self.speak.clone()),
                rt.handle().clone(),
                cx,
            )
        }

        fn into_fixture(self, view: Entity<VoiceAliasesView>) -> Fixture {
            Fixture {
                backend: self.backend,
                _sandbox: self.sandbox,
                resolver: self.resolver,
                view,
            }
        }
    }

    fn keyed(id: &str, viewer_id: &str, voice: &str) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::from_string(id.to_owned()),
            voice_id: VoiceId(voice.to_owned()),
            ..stored_alias(viewer_id, viewer_id)
        }
    }

    fn services(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        seeded: Vec<VoiceAlias>,
    ) -> Services {
        services_seeing(cx, rt, seeded, &[])
    }

    fn services_seeing(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        seeded: Vec<VoiceAlias>,
        viewers: &[(forge_types::PlatformId, &str, &str)],
    ) -> Services {
        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let (backend, sandbox) = rt.block_on(sandboxed_provider()).into_parts();
        let repo = backend.voice_alias_repo();
        for alias in &seeded {
            rt.block_on(repo.upsert(alias)).expect("seed alias");
        }
        let viewer_repo = backend.viewer_repo();
        for (platform, viewer_id, username) in viewers {
            rt.block_on(viewer_repo.record_messages(&[forge_storage::ViewerMessage {
                platform: *platform,
                viewer_id: (*viewer_id).to_owned(),
                username: (*username).to_owned(),
            }]))
            .expect("seed viewer");
        }
        let (speak, _events, resolver) = rt.block_on(async { spawn_speak_queue(seeded) });
        Services {
            backend,
            sandbox,
            speak,
            resolver,
        }
    }

    fn mount(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        seeded: Vec<VoiceAlias>,
    ) -> Fixture {
        let services = services(cx, rt, seeded);
        let view = cx.update(|cx| cx.new(|cx| services.view(rt, cx)));
        services.into_fixture(view)
    }

    fn mount_in_window<'a>(
        cx: &'a mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        seeded: Vec<VoiceAlias>,
    ) -> (Fixture, &'a mut VisualTestContext) {
        mount_in_window_seeing(cx, rt, seeded, &[])
    }

    fn mount_in_window_seeing<'a>(
        cx: &'a mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        seeded: Vec<VoiceAlias>,
        viewers: &[(forge_types::PlatformId, &str, &str)],
    ) -> (Fixture, &'a mut VisualTestContext) {
        let services = services_seeing(cx, rt, seeded, viewers);
        let (view, vcx) = cx.add_window_view(|_window, cx| services.view(rt, cx));
        vcx.update(|window, cx| {
            window.activate_window();
            forge_components::bind_text_input_keys(cx);
        });
        (services.into_fixture(view), vcx)
    }

    fn live_alias_for(fixture: &Fixture, viewer_id: &str) -> Option<VoiceAlias> {
        live_alias(&fixture.resolver, viewer_id)
    }

    mod persist {
        use super::*;

        #[gpui::test]
        fn hot_reloads_alias_under_stored_id_when_saved_under_fresh_id(cx: &mut TestAppContext) {
            let rt = runtime();
            let fixture = mount(cx, &rt, vec![keyed("stored", "twitch:alice", "old-voice")]);

            fixture.view.update(cx, |view, cx| {
                view.persist(keyed("fresh", "twitch:alice", "new-voice"), cx)
            });
            settle_until(cx, &rt, |_| {
                live_alias_for(&fixture, "twitch:alice")
                    .is_some_and(|alias| alias.voice_id.0 == "new-voice")
            });

            let live = live_alias_for(&fixture, "twitch:alice").expect("live alias");
            assert_eq!(live.id.as_str(), "stored");
        }

        #[gpui::test]
        fn toasts_viewer_taken_when_viewer_held_by_another_alias(cx: &mut TestAppContext) {
            let rt = runtime();
            let fixture = mount(
                cx,
                &rt,
                vec![
                    keyed("a", "twitch:alice", "voice-a"),
                    keyed("b", "twitch:bob", "voice-b"),
                ],
            );

            fixture.view.update(cx, |view, cx| {
                view.persist(keyed("a", "twitch:bob", "voice-edited"), cx)
            });
            settle_until(cx, &rt, |cx| cx.update(|cx| error_toasts(cx)) > 0);

            assert_eq!(toast_messages(cx), [tr!("tts_aliases_viewer_taken")]);
        }
    }

    fn toast_messages(cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .map(|toast| toast.message.to_string())
                .collect()
        })
    }

    fn unknown_viewer(alias: VoiceAlias) -> ListedAlias {
        ListedAlias {
            alias,
            known_viewer: false,
        }
    }

    fn stored_ids(fixture: &Fixture, rt: &tokio::runtime::Runtime) -> Vec<String> {
        let mut ids = rt
            .block_on(fixture.backend.voice_alias_repo().list())
            .expect("list")
            .into_iter()
            .map(|alias| alias.id.as_str().to_owned())
            .collect::<Vec<_>>();
        ids.sort();
        ids
    }

    fn mount_loaded(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        seeded: Vec<VoiceAlias>,
    ) -> Fixture {
        let fixture = mount(cx, rt, seeded);
        let view = fixture.view.clone();
        settle_until(cx, rt, |cx| {
            view.read_with(cx, |view, _| !view.aliases.is_empty())
        });
        fixture
    }

    mod confirm_delete {
        use super::*;

        #[gpui::test]
        fn deletes_chosen_alias_when_list_was_reordered(cx: &mut TestAppContext) {
            let rt = runtime();
            let alice = keyed("a", "twitch:alice", "voice-a");
            let bob = keyed("b", "twitch:bob", "voice-b");
            let fixture = mount_loaded(cx, &rt, vec![alice.clone(), bob.clone()]);

            fixture.view.update(cx, |view, cx| {
                view.request_delete(AliasId::from_string("b".to_owned()), cx);
                view.apply_aliases(vec![unknown_viewer(bob), unknown_viewer(alice)], cx);
                view.confirm_delete(cx);
            });
            settle_until(cx, &rt, |_| stored_ids(&fixture, &rt).len() == 1);

            assert_eq!(stored_ids(&fixture, &rt), ["a"]);
        }

        #[gpui::test]
        fn deletes_nothing_when_alias_left_list(cx: &mut TestAppContext) {
            let rt = runtime();
            let alice = keyed("a", "twitch:alice", "voice-a");
            let bob = keyed("b", "twitch:bob", "voice-b");
            let fixture = mount_loaded(cx, &rt, vec![alice.clone(), bob]);

            fixture.view.update(cx, |view, cx| {
                view.request_delete(AliasId::from_string("b".to_owned()), cx);
                view.apply_aliases(vec![unknown_viewer(alice)], cx);
                view.confirm_delete(cx);
            });
            cx.run_until_parked();

            assert_eq!(stored_ids(&fixture, &rt), ["a", "b"]);
        }
    }

    fn stored_alias(viewer_id: &str, viewer_name: &str) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::generate(),
            alias_key: viewer_id.to_owned(),
            viewer_name: viewer_name.to_owned(),
            engine_id: EngineId("piper".to_owned()),
            voice_id: VoiceId("amy".to_owned()),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Active,
        }
    }

    fn seeded_a1(viewer_id: &str) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::from_string("a1".to_owned()),
            ..stored_alias(viewer_id, "")
        }
    }

    fn open_edit_and_append_x(
        fixture: &Fixture,
        vcx: &mut VisualTestContext,
        rt: &tokio::runtime::Runtime,
    ) {
        let view = fixture.view.clone();
        settle_until(vcx, rt, |cx| {
            view.read_with(cx, |view, _| !view.aliases.is_empty())
        });
        vcx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.open_edit(&AliasId::from_string("a1".to_owned()), window, cx)
            })
        });
        vcx.run_until_parked();
        vcx.simulate_input("x");
        vcx.simulate_keystrokes("enter");
    }

    fn stored_keys(fixture: &Fixture, rt: &tokio::runtime::Runtime) -> Vec<String> {
        rt.block_on(fixture.backend.voice_alias_repo().list())
            .expect("list")
            .into_iter()
            .map(|alias| alias.alias_key)
            .collect()
    }

    mod edit {
        use super::*;

        use forge_types::PlatformId;

        #[rstest]
        #[case::id_key_whose_viewer_is_known(
            "twitch:141981764",
            vec![(PlatformId::Twitch, "141981764", "alice")],
            "twitch:141981764"
        )]
        #[case::typed_name_of_one_known_viewer(
            "twitch:alice",
            vec![(PlatformId::Twitch, "999", "alicex")],
            "twitch:999"
        )]
        #[case::typed_youtube_name_of_one_known_viewer(
            "youtube:alice",
            vec![(PlatformId::YouTube, "UCz", "alicex")],
            "youtube:UCz"
        )]
        #[case::id_key_of_unknown_viewer("twitch:141981764", vec![], "twitch:141981764x")]
        #[case::typed_name_of_unknown_viewer("twitch:alice", vec![], "twitch:alicex")]
        fn saves_under_locked_or_resolved_key(
            #[case] viewer_id: &'static str,
            #[case] viewers: Vec<(PlatformId, &'static str, &'static str)>,
            #[case] saved_under: &'static str,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let (fixture, vcx) =
                    mount_in_window_seeing(cx, &rt, vec![seeded_a1(viewer_id)], &viewers);
                let view = fixture.view.clone();

                open_edit_and_append_x(&fixture, vcx, &rt);
                settle_until(vcx, &rt, |cx| {
                    view.read_with(cx, |view, _| view.form.is_none())
                });

                assert_eq!(stored_keys(&fixture, &rt), [saved_under]);
            });
        }

        fn edit_unknown_youtube_name(
            cx: &mut TestAppContext,
            rt: &tokio::runtime::Runtime,
        ) -> Fixture {
            let (fixture, vcx) = mount_in_window(cx, rt, vec![seeded_a1("youtube:alice")]);
            open_edit_and_append_x(&fixture, vcx, rt);
            settle_until(vcx, rt, |cx| cx.update(|cx| error_toasts(cx)) > 0);
            fixture
        }

        #[gpui::test]
        fn toasts_unknown_youtube_viewer_when_typed_name_matches_nobody(cx: &mut TestAppContext) {
            let rt = runtime();
            let _fixture = edit_unknown_youtube_name(cx, &rt);

            assert_eq!(
                toast_messages(cx),
                [tr!("tts_aliases_youtube_viewer_unknown")]
            );
        }

        #[gpui::test]
        fn keeps_stored_key_when_typed_youtube_name_matches_nobody(cx: &mut TestAppContext) {
            let rt = runtime();
            let fixture = edit_unknown_youtube_name(cx, &rt);

            assert_eq!(stored_keys(&fixture, &rt), ["youtube:alice"]);
        }

        #[gpui::test]
        fn keeps_form_open_when_typed_youtube_name_matches_nobody(cx: &mut TestAppContext) {
            let rt = runtime();
            let fixture = edit_unknown_youtube_name(cx, &rt);

            assert!(fixture.view.read_with(cx, |view, _| view.form.is_some()));
        }

        #[gpui::test]
        fn keeps_blocked_state_and_tuning_when_renamed(cx: &mut TestAppContext) {
            let rt = runtime();
            let seeded = VoiceAlias {
                id: AliasId::from_string("a1".to_owned()),
                engine_id: EngineId("elevenlabs".to_owned()),
                pitch_semitones: Some(-2.5),
                rate_multiplier: Some(1.25),
                state: AliasState::Blocked,
                ..stored_alias("twitch:alice", "alice")
            };
            let (fixture, vcx) = mount_in_window(cx, &rt, vec![seeded.clone()]);

            open_edit_and_append_x(&fixture, vcx, &rt);
            let repo = fixture.backend.voice_alias_repo();
            let saved = || rt.block_on(repo.list()).expect("list");
            settle_until(vcx, &rt, |_| {
                saved()
                    .iter()
                    .any(|alias| alias.alias_key == "twitch:alicex")
            });

            let renamed = VoiceAlias {
                alias_key: "twitch:alicex".to_owned(),
                viewer_name: "alicex".to_owned(),
                ..seeded
            };
            assert_eq!(
                saved().iter().map(alias_shape).collect::<Vec<_>>(),
                [alias_shape(&renamed)]
            );
        }
    }

    const UNDECODABLE_STRATEGY: &str = "strategy: not a known shape";

    #[derive(Default, Clone, Copy, Debug)]
    enum StrategyRead {
        #[default]
        Stored,
        Unreachable,
        Undecodable,
    }

    impl StrategyRead {
        fn failure(self) -> Result<(), StorageError> {
            match self {
                Self::Stored => Ok(()),
                Self::Unreachable => Err(StorageError::Connection {
                    reason: crate::test_support::SETTINGS_READ_FAILED.to_owned(),
                }),
                Self::Undecodable => Err(StorageError::Parse(UNDECODABLE_STRATEGY.to_owned())),
            }
        }
    }

    #[derive(Default)]
    struct StrategyStore {
        stored: AssignmentStrategy,
        read: StrategyRead,
        read_gate: Option<Arc<tokio::sync::Notify>>,
        writes_fail: bool,
        writes: Vec<AssignmentStrategy>,
    }

    #[derive(Default)]
    struct FakeStrategyRepo(std::sync::Mutex<StrategyStore>);

    impl FakeStrategyRepo {
        fn holding(stored: AssignmentStrategy) -> Arc<Self> {
            let repo = Self::default();
            repo.lock().stored = stored;
            Arc::new(repo)
        }

        fn lock(&self) -> std::sync::MutexGuard<'_, StrategyStore> {
            self.0.lock_recover()
        }

        fn writes(&self) -> Vec<AssignmentStrategy> {
            std::mem::take(&mut self.lock().writes)
        }
    }

    #[async_trait::async_trait]
    impl VoiceAliasRepo for FakeStrategyRepo {
        async fn list(&self) -> Result<Vec<VoiceAlias>, StorageError> {
            Ok(Vec::new())
        }

        async fn list_portable(&self) -> Result<Vec<VoiceAlias>, StorageError> {
            Err(StorageError::Connection {
                reason: "unavailable".to_owned(),
            })
        }

        async fn upsert(&self, alias: &VoiceAlias) -> Result<VoiceAlias, StorageError> {
            Ok(alias.clone())
        }

        async fn delete(&self, _id: &AliasId) -> Result<(), StorageError> {
            Ok(())
        }

        async fn find_by_alias_key(
            &self,
            _viewer_id: &str,
        ) -> Result<Option<VoiceAlias>, StorageError> {
            Ok(None)
        }

        async fn get_strategy(&self) -> Result<AssignmentStrategy, StorageError> {
            let gate = self.lock().read_gate.clone();
            if let Some(gate) = gate {
                gate.notified().await;
            }
            let store = self.lock();
            store.read.failure()?;
            Ok(store.stored.clone())
        }

        async fn set_strategy(&self, strategy: &AssignmentStrategy) -> Result<(), StorageError> {
            let mut store = self.lock();
            if store.writes_fail {
                return Err(StorageError::Connection {
                    reason: crate::test_support::SETTINGS_WRITE_FAILED.to_owned(),
                });
            }
            store.stored = strategy.clone();
            store.writes.push(strategy.clone());
            Ok(())
        }

        async fn get_ignore_profile(
            &self,
        ) -> Result<forge_speech_types::IgnoreProfile, StorageError> {
            Ok(forge_speech_types::IgnoreProfile::default())
        }
    }

    struct StrategyHarness {
        rt: tokio::runtime::Runtime,
        repo: Arc<FakeStrategyRepo>,
    }

    impl StrategyHarness {
        fn new(stored: AssignmentStrategy, cx: &mut TestAppContext) -> Self {
            install_language(Language::En);
            cx.update(|cx| {
                cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
                cx.set_global(Toasts::new());
            });
            Self {
                rt: runtime(),
                repo: FakeStrategyRepo::holding(stored),
            }
        }

        fn open(&self, cx: &mut TestAppContext) -> Entity<VoiceAliasesView> {
            let mut viewers = forge_storage::MockViewerRepo::new();
            viewers.expect_count().returning(|| Ok(0));
            let repo = Arc::clone(&self.repo) as Arc<dyn VoiceAliasRepo>;
            let handle = self.rt.handle().clone();
            let view = cx.update(|cx| {
                cx.new(|cx| {
                    VoiceAliasesView::new(
                        repo,
                        Arc::new(viewers),
                        test_settings(),
                        None,
                        handle,
                        cx,
                    )
                })
            });
            self.settle(cx);
            view
        }

        fn settle(&self, cx: &mut TestAppContext) {
            crate::test_support::settle_runtime_work(cx, &self.rt);
        }
    }

    fn shown_strategy(
        view: &Entity<VoiceAliasesView>,
        cx: &mut TestAppContext,
    ) -> Option<StrategyChoice> {
        view.read_with(cx, |view, _| view.strategy.loaded().copied())
    }

    mod strategy {
        use super::*;

        fn harness_failing_read(cx: &mut TestAppContext, read: StrategyRead) -> StrategyHarness {
            let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
            harness.repo.lock().read = read;
            harness
        }

        #[rstest]
        #[case::unreachable(StrategyRead::Unreachable)]
        #[case::undecodable(StrategyRead::Undecodable)]
        fn pick_writes_nothing_after_failed_load(
            #[case] read: StrategyRead,
            #[values(StrategyChoice::DeterministicByName, StrategyChoice::Random)]
            choice: StrategyChoice,
        ) {
            in_test_app(move |cx| {
                let harness = harness_failing_read(cx, read);
                let view = harness.open(cx);

                view.update(cx, |view, cx| view.set_strategy(choice, cx));
                harness.settle(cx);

                assert_eq!(harness.repo.writes(), Vec::new());
            });
        }

        #[rstest]
        #[case::unreachable(StrategyRead::Unreachable)]
        #[case::undecodable(StrategyRead::Undecodable)]
        fn pick_keeps_load_failure_shown(#[case] read: StrategyRead) {
            in_test_app(move |cx| {
                let reason = crate::test_support::shown_in_english(
                    read.failure().expect_err("faulty read fails"),
                );
                let harness = harness_failing_read(cx, read);
                let view = harness.open(cx);

                view.update(cx, |view, cx| {
                    view.set_strategy(StrategyChoice::DeterministicByName, cx)
                });
                harness.settle(cx);

                assert_eq!(
                    view.read_with(cx, |view, _| view.strategy.failure()),
                    Some(reason)
                );
            });
        }

        fn pick_while_load_pending(
            cx: &mut TestAppContext,
            choice: StrategyChoice,
        ) -> (
            StrategyHarness,
            Entity<VoiceAliasesView>,
            Arc<tokio::sync::Notify>,
        ) {
            let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
            let gate = Arc::new(tokio::sync::Notify::new());
            harness.repo.lock().read_gate = Some(Arc::clone(&gate));
            let view = harness.open(cx);
            view.update(cx, |view, cx| view.set_strategy(choice, cx));
            harness.settle(cx);
            (harness, view, gate)
        }

        #[rstest]
        fn pick_writes_nothing_while_load_pending(
            #[values(StrategyChoice::DeterministicByName, StrategyChoice::Random)]
            choice: StrategyChoice,
        ) {
            in_test_app(move |cx| {
                let (harness, _view, _gate) = pick_while_load_pending(cx, choice);

                assert_eq!(harness.repo.writes(), Vec::new());
            });
        }

        #[rstest]
        fn load_lands_intact_after_pick_while_pending(
            #[values(StrategyChoice::DeterministicByName, StrategyChoice::Random)]
            choice: StrategyChoice,
        ) {
            in_test_app(move |cx| {
                let (harness, view, gate) = pick_while_load_pending(cx, choice);

                harness.repo.lock().read_gate = None;
                gate.notify_one();
                harness.settle(cx);

                assert_eq!(shown_strategy(&view, cx), Some(StrategyChoice::Random));
            });
        }

        fn retried_after_failed_load(
            cx: &mut TestAppContext,
        ) -> (StrategyHarness, Entity<VoiceAliasesView>) {
            let harness = harness_failing_read(cx, StrategyRead::Unreachable);
            let view = harness.open(cx);
            harness.repo.lock().read = StrategyRead::Stored;
            view.update(cx, |view, cx| view.retry_strategy(cx));
            harness.settle(cx);
            (harness, view)
        }

        #[gpui::test]
        fn retry_after_failed_load_restores_stored_strategy(cx: &mut TestAppContext) {
            let (_harness, view) = retried_after_failed_load(cx);

            assert_eq!(shown_strategy(&view, cx), Some(StrategyChoice::Random));
        }

        #[gpui::test]
        fn pick_persists_after_retry(cx: &mut TestAppContext) {
            let (harness, view) = retried_after_failed_load(cx);

            view.update(cx, |view, cx| {
                view.set_strategy(StrategyChoice::DeterministicByName, cx)
            });
            harness.settle(cx);

            assert_eq!(
                harness.repo.writes(),
                vec![AssignmentStrategy::DeterministicByName]
            );
        }

        fn failed_save(cx: &mut TestAppContext) -> Entity<VoiceAliasesView> {
            let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
            harness.repo.lock().writes_fail = true;
            let view = harness.open(cx);
            view.update(cx, |view, cx| {
                view.set_strategy(StrategyChoice::DeterministicByName, cx)
            });
            harness.settle(cx);
            view
        }

        #[gpui::test]
        fn failed_save_shows_error(cx: &mut TestAppContext) {
            let view = failed_save(cx);

            let read_only = crate::test_support::shown_in_english(StorageError::Connection {
                reason: crate::test_support::SETTINGS_WRITE_FAILED.to_owned(),
            });
            assert_eq!(
                view.read_with(cx, |view, _| view.strategy_error.clone()),
                Some(read_only)
            );
        }

        #[gpui::test]
        fn failed_save_reloads_stored_strategy(cx: &mut TestAppContext) {
            let view = failed_save(cx);

            assert_eq!(shown_strategy(&view, cx), Some(StrategyChoice::Random));
        }
    }

    const ENGINE: &str = "test-engine";

    fn listed_voice(id: &str, name: &str) -> TtsVoice {
        TtsVoice {
            id: VoiceId(id.to_owned()),
            name: name.to_owned(),
            locale: "en-US".to_owned(),
            gender: forge_speech_types::VoiceGender::Neutral,
            engine_id: EngineId(ENGINE.to_owned()),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    fn single(id: &str) -> AssignmentStrategy {
        AssignmentStrategy::Single {
            voice_id: VoiceId(id.to_owned()),
            engine_id: EngineId(ENGINE.to_owned()),
        }
    }

    impl StrategyHarness {
        fn speak_listing(&self, voices: Vec<TtsVoice>) -> SpeakQueueHandle {
            crate::test_support::spawn_speak_queue_listing(
                &self.rt,
                &EngineId(ENGINE.to_owned()),
                voices,
            )
        }

        fn open_in_window<'a>(
            &self,
            speak: Option<SpeakQueueHandle>,
            cx: &'a mut TestAppContext,
        ) -> (Entity<VoiceAliasesView>, &'a mut VisualTestContext) {
            let mut viewers = forge_storage::MockViewerRepo::new();
            viewers.expect_count().returning(|| Ok(0));
            let repo = Arc::clone(&self.repo) as Arc<dyn VoiceAliasRepo>;
            let handle = self.rt.handle().clone();
            let (view, vcx) = cx.add_window_view(|_window, cx| {
                VoiceAliasesView::new(repo, Arc::new(viewers), test_settings(), speak, handle, cx)
            });
            self.settle(vcx);
            (view, vcx)
        }
    }

    fn pick_single_voice(view: &Entity<VoiceAliasesView>, vcx: &mut VisualTestContext) {
        view.update_in(vcx, |view, window, cx| {
            view.choose_strategy(StrategyChoice::SingleVoice, window, cx)
        });
    }

    fn answer_picker(
        view: &Entity<VoiceAliasesView>,
        event: PickerEvent,
        vcx: &mut VisualTestContext,
    ) {
        let picker = view.read_with(vcx, |view, _| {
            view.voice_picker.as_ref().map(|open| open.picker.clone())
        });
        picker
            .expect("the voice picker is open")
            .update(vcx, |_, cx| cx.emit(event));
    }

    fn picker_open(view: &Entity<VoiceAliasesView>, cx: &mut TestAppContext) -> bool {
        view.read_with(cx, |view, _| view.voice_picker.is_some())
    }

    fn sublabel_voice(view: &Entity<VoiceAliasesView>, cx: &mut TestAppContext) -> Option<String> {
        view.read_with(cx, |view, _| {
            view.single_voice
                .as_ref()
                .map(|voice| view.voice_label(voice))
        })
    }

    #[derive(Clone, Copy, Debug)]
    enum NoVoices {
        NoQueue,
        EmptyListing,
    }

    #[derive(Clone, Copy, Debug)]
    enum PickerClose {
        Cancelled,
        Dismissed,
    }

    mod voice_picker {
        use super::*;

        fn pick_single_without_voices(
            harness: &StrategyHarness,
            source: NoVoices,
            cx: &mut TestAppContext,
        ) -> Entity<VoiceAliasesView> {
            let speak = match source {
                NoVoices::NoQueue => None,
                NoVoices::EmptyListing => Some(harness.speak_listing(Vec::new())),
            };
            let (view, vcx) = harness.open_in_window(speak, cx);
            pick_single_voice(&view, vcx);
            harness.settle(vcx);
            view
        }

        #[rstest]
        #[case::no_queue(NoVoices::NoQueue)]
        #[case::empty_listing(NoVoices::EmptyListing)]
        fn explains_refusal_when_no_voice_is_available(#[case] source: NoVoices) {
            in_test_app(move |cx| {
                let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
                let view = pick_single_without_voices(&harness, source, cx);

                assert_eq!(
                    view.read_with(cx, |view, _| view.strategy_error.clone()),
                    Some("No voices are available yet. Enable a TTS engine first.".to_owned())
                );
            });
        }

        #[rstest]
        #[case::no_queue(NoVoices::NoQueue)]
        #[case::empty_listing(NoVoices::EmptyListing)]
        fn changes_nothing_when_no_voice_is_available(#[case] source: NoVoices) {
            in_test_app(move |cx| {
                let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
                let view = pick_single_without_voices(&harness, source, cx);

                assert_eq!(
                    (
                        picker_open(&view, cx),
                        harness.repo.writes(),
                        shown_strategy(&view, cx)
                    ),
                    (false, Vec::new(), Some(StrategyChoice::Random))
                );
            });
        }

        fn chosen_second_voice(
            cx: &mut TestAppContext,
        ) -> (StrategyHarness, Entity<VoiceAliasesView>, bool) {
            let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
            let speak = harness.speak_listing(vec![
                listed_voice("first", "First"),
                listed_voice("second", "Second"),
            ]);
            let (view, vcx) = harness.open_in_window(Some(speak), cx);
            pick_single_voice(&view, vcx);
            let opened = picker_open(&view, vcx);
            answer_picker(&view, PickerEvent::Selected("1".into()), vcx);
            harness.settle(vcx);
            (harness, view, opened)
        }

        #[gpui::test]
        fn opens_on_single_voice_pick(cx: &mut TestAppContext) {
            let (_harness, _view, opened) = chosen_second_voice(cx);

            assert!(opened);
        }

        #[gpui::test]
        fn stores_exactly_chosen_voice(cx: &mut TestAppContext) {
            let (harness, _view, _) = chosen_second_voice(cx);

            assert_eq!(harness.repo.writes(), vec![single("second")]);
        }

        #[gpui::test]
        fn closes_after_choice(cx: &mut TestAppContext) {
            let (_harness, view, _) = chosen_second_voice(cx);

            assert!(!picker_open(&view, cx));
        }

        #[gpui::test]
        fn shows_chosen_voice_as_single_voice_strategy(cx: &mut TestAppContext) {
            let (_harness, view, _) = chosen_second_voice(cx);

            assert_eq!(
                (shown_strategy(&view, cx), sublabel_voice(&view, cx)),
                (Some(StrategyChoice::SingleVoice), Some("Second".to_owned()))
            );
        }

        fn closed_without_choice(
            cx: &mut TestAppContext,
            close: PickerClose,
        ) -> (StrategyHarness, Entity<VoiceAliasesView>) {
            let harness = StrategyHarness::new(single("stored"), cx);
            let speak = harness.speak_listing(vec![listed_voice("stored", "Stored")]);
            let (view, vcx) = harness.open_in_window(Some(speak), cx);
            pick_single_voice(&view, vcx);
            match close {
                PickerClose::Cancelled => answer_picker(&view, PickerEvent::Cancelled, vcx),
                PickerClose::Dismissed => view.update(vcx, |view, cx| view.close_voice_picker(cx)),
            }
            harness.settle(vcx);
            (harness, view)
        }

        #[rstest]
        #[case::cancelled(PickerClose::Cancelled)]
        #[case::dismissed(PickerClose::Dismissed)]
        fn closes_without_writing_when_left_without_choice(#[case] close: PickerClose) {
            in_test_app(move |cx| {
                let (harness, view) = closed_without_choice(cx, close);

                assert_eq!(
                    (picker_open(&view, cx), harness.repo.writes()),
                    (false, Vec::new())
                );
            });
        }

        #[gpui::test]
        fn cancel_keeps_stored_single_voice(cx: &mut TestAppContext) {
            let (_harness, view) = closed_without_choice(cx, PickerClose::Cancelled);

            assert_eq!(
                (shown_strategy(&view, cx), sublabel_voice(&view, cx)),
                (Some(StrategyChoice::SingleVoice), Some("Stored".to_owned()))
            );
        }

        #[rstest]
        #[case::out_of_range_index("7")]
        #[case::non_numeric("not-a-number")]
        fn writes_nothing_when_answer_names_no_listed_voice(#[case] answer: &'static str) {
            in_test_app(move |cx| {
                let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
                let speak = harness.speak_listing(vec![listed_voice("first", "First")]);
                let (view, vcx) = harness.open_in_window(Some(speak), cx);
                pick_single_voice(&view, vcx);

                answer_picker(&view, PickerEvent::Selected(answer.into()), vcx);
                harness.settle(vcx);

                assert_eq!(
                    (picker_open(&view, vcx), harness.repo.writes()),
                    (false, Vec::new())
                );
            });
        }

        #[rstest]
        #[case::by_name_when_listed(listed_voice("stored", "Stored Voice"), "Stored Voice")]
        #[case::by_id_when_engine_gone(listed_voice("other", "Other"), "stored")]
        fn shows_stored_voice(#[case] listed: TtsVoice, #[case] expected: &'static str) {
            in_test_app(move |cx| {
                let harness = StrategyHarness::new(single("stored"), cx);
                let speak = harness.speak_listing(vec![listed]);
                let (view, vcx) = harness.open_in_window(Some(speak), cx);

                assert_eq!(
                    (shown_strategy(&view, vcx), sublabel_voice(&view, vcx)),
                    (Some(StrategyChoice::SingleVoice), Some(expected.to_owned()))
                );
            });
        }

        #[gpui::test]
        fn failed_voice_write_reloads_stored_strategy(cx: &mut TestAppContext) {
            let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
            harness.repo.lock().writes_fail = true;
            let speak = harness.speak_listing(vec![listed_voice("first", "First")]);
            let (view, vcx) = harness.open_in_window(Some(speak), cx);
            pick_single_voice(&view, vcx);

            answer_picker(&view, PickerEvent::Selected("0".into()), vcx);
            harness.settle(vcx);

            assert_eq!(
                (shown_strategy(&view, vcx), sublabel_voice(&view, vcx)),
                (Some(StrategyChoice::Random), None)
            );
        }

        #[gpui::test]
        fn stays_shut_until_strategy_has_loaded(cx: &mut TestAppContext) {
            let harness = StrategyHarness::new(AssignmentStrategy::Random, cx);
            harness.repo.lock().read = StrategyRead::Unreachable;
            let speak = harness.speak_listing(vec![listed_voice("first", "First")]);
            let (view, vcx) = harness.open_in_window(Some(speak), cx);

            pick_single_voice(&view, vcx);

            assert!(!picker_open(&view, vcx));
        }
    }

    const FLAKY_VIEWER: &str = "twitch:alice";

    struct FlakyAliases {
        view: Entity<VoiceAliasesView>,
        lists_fail: Arc<std::sync::atomic::AtomicBool>,
        rt: tokio::runtime::Runtime,
    }

    fn aliases_listing(
        cx: &mut TestAppContext,
        lists_fail: bool,
        speak: Option<SpeakQueueHandle>,
        rt: tokio::runtime::Runtime,
    ) -> FlakyAliases {
        aliases_listing_over(cx, lists_fail, test_settings(), speak, rt)
    }

    fn aliases_listing_over(
        cx: &mut TestAppContext,
        lists_fail: bool,
        settings: Arc<dyn SettingsRepo>,
        speak: Option<SpeakQueueHandle>,
        rt: tokio::runtime::Runtime,
    ) -> FlakyAliases {
        use std::sync::atomic::{AtomicBool, Ordering};

        install_language(Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
            cx.set_global(Toasts::new());
        });
        let lists_fail = Arc::new(AtomicBool::new(lists_fail));
        let failing = Arc::clone(&lists_fail);
        let mut repo = forge_storage::MockVoiceAliasRepo::new();
        repo.expect_list().returning(move || {
            if failing.load(Ordering::SeqCst) {
                Err(StorageError::Connection {
                    reason: "database is locked".to_owned(),
                })
            } else {
                Ok(vec![keyed("a", FLAKY_VIEWER, "voice-a")])
            }
        });
        repo.expect_get_strategy()
            .returning(|| Ok(AssignmentStrategy::Random));
        let mut viewers = forge_storage::MockViewerRepo::new();
        viewers.expect_count().returning(|| Ok(0));
        viewers.expect_get().returning(|_, _| Ok(None));
        let handle = rt.handle().clone();
        let view = cx.update(|cx| {
            cx.new(|cx| {
                VoiceAliasesView::new(
                    Arc::new(repo),
                    Arc::new(viewers),
                    settings,
                    speak,
                    handle,
                    cx,
                )
            })
        });
        FlakyAliases {
            view,
            lists_fail,
            rt,
        }
    }

    impl FlakyAliases {
        fn wait_for(
            &self,
            cx: &mut TestAppContext,
            mut reached: impl FnMut(&mut TestAppContext) -> bool,
        ) {
            crate::test_support::pump_until(&self.rt, || {
                cx.run_until_parked();
                reached(cx)
            });
        }

        fn load_failed(&self, cx: &mut TestAppContext) -> bool {
            self.view
                .read_with(cx, |view, _| view.list_load.failure().is_some())
        }

        fn rows(&self, cx: &mut TestAppContext) -> usize {
            self.view.read_with(cx, |view, _| view.aliases.len())
        }
    }

    mod list_load {
        use super::*;

        fn failed_listing(cx: &mut TestAppContext) -> FlakyAliases {
            let listing = aliases_listing(cx, true, None, runtime());
            listing.wait_for(cx, |cx| listing.load_failed(cx));
            listing
        }

        #[gpui::test]
        fn failure_raises_no_toast(cx: &mut TestAppContext) {
            let _listing = failed_listing(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 0);
        }

        #[gpui::test]
        fn failure_leaves_loading_state(cx: &mut TestAppContext) {
            let listing = failed_listing(cx);

            assert!(
                !listing
                    .view
                    .read_with(cx, |view, _| matches!(view.list_load, Loadable::Loading))
            );
        }

        fn retried_after_recovery(cx: &mut TestAppContext) -> (FlakyAliases, bool) {
            let listing = failed_listing(cx);
            listing
                .lists_fail
                .store(false, std::sync::atomic::Ordering::SeqCst);
            listing.view.update(cx, |view, cx| view.retry_load(cx));
            let still_failed = listing.load_failed(cx);
            (listing, still_failed)
        }

        #[gpui::test]
        fn retry_clears_failure_immediately(cx: &mut TestAppContext) {
            let (_listing, still_failed) = retried_after_recovery(cx);

            assert!(!still_failed);
        }

        #[gpui::test]
        fn retry_lands_aliases_without_failure(cx: &mut TestAppContext) {
            let (listing, _) = retried_after_recovery(cx);

            listing.wait_for(cx, |cx| listing.rows(cx) == 1);

            assert!(!listing.load_failed(cx));
        }

        #[gpui::test]
        fn retry_failing_again_raises_no_toast(cx: &mut TestAppContext) {
            let listing = failed_listing(cx);

            listing.view.update(cx, |view, cx| view.retry_load(cx));
            listing.wait_for(cx, |cx| listing.load_failed(cx));

            assert_eq!(cx.update(|cx| error_toasts(cx)), 0);
        }
    }

    mod preview {
        use super::*;

        #[gpui::test]
        fn toasts_failure_when_speech_queue_refuses(cx: &mut TestAppContext) {
            let queue_runtime = runtime();
            let (speak, _events, _resolver) =
                queue_runtime.block_on(async { spawn_speak_queue(Vec::new()) });
            drop(queue_runtime);
            let listing = aliases_listing(cx, false, Some(speak), runtime());
            listing.wait_for(cx, |cx| listing.rows(cx) == 1);

            listing.view.update(cx, |view, cx| {
                view.preview(&AliasId::from_string("a".to_owned()), cx);
            });
            listing.wait_for(cx, |cx| cx.update(|cx| error_toasts(cx)) == 1);

            assert_eq!(toast_messages(cx), [tr!("tts_aliases_preview_failed")]);
        }

        #[gpui::test]
        fn speaks_stored_test_text(cx: &mut TestAppContext) {
            let rt = runtime();
            let (speak, mut events, _resolver) =
                rt.block_on(async { spawn_speak_queue(Vec::new()) });
            let (backend, _writes) = crate::test_support::test_backend();
            backend.seed_raw(&TTS_VOICE_TEST_TEXT, "Стара збережена фраза.");
            let listing = aliases_listing_over(cx, false, backend.settings_repo(), Some(speak), rt);
            listing.wait_for(cx, |cx| listing.rows(cx) == 1);

            listing.view.update(cx, |view, cx| {
                view.preview(&AliasId::from_string("a".to_owned()), cx);
            });
            let enqueued = listing.rt.block_on(async {
                loop {
                    if let forge_speak_queue::SpeakEvent::Enqueued { text, .. } =
                        events.recv().await.unwrap()
                    {
                        return text;
                    }
                }
            });

            assert_eq!(enqueued, "Стара збережена фраза.");
        }
    }
}
