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
