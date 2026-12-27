mod panes;
mod test_text;
mod voice_filters;

use forge_components::FONT_LABEL;
use forge_components::FONT_META;
use forge_components::FONT_MICRO;
use forge_components::design_rems;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, BORDER_THIN, DISABLED_OPACITY, Density, FONT_MD, FONT_XS, FONT_XXS,
    ForgePalette, Icon, InputEvent, KeyActivated, PushToast, Radius, Spacing, TextArea, ToastKind,
    avatar_tile, card, empty_state, error_row_with_retry, ghost_button_with_icon, hash_accent,
    icon, radius, section_label, slider, spacing, status_dot, toggle, tr,
};
use forge_speak_queue::{SpeakCommand, SpeakQueueHandle};
use forge_speech_types::SynthesisDefaults;
use forge_speech_types::{EngineId, TtsVoice, VoiceId};
use forge_storage::{CredentialsRepo, EngineParams, SettingsRepo, StorageError};
use forge_tts_cloud::CloudGateways;
use forge_tts_core::EngineClass;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FontWeight, Rgba, SharedString, Subscription,
    Window, div, prelude::*, px,
};

use crate::audio_failure::speak_failure;
use crate::cloud_credentials::{
    CloudCredentialsView, CloudEngineKind, CloudEngineRegistered, stored_region,
};
use crate::tts_engine_roster::{
    RosterEngine, engine_class_label, load_engine_roster, voice_descriptor_label,
};
use crate::voice_listing::VoiceListing;
use crate::voice_test_text::{
    default_voice_test_text, spoken_voice_test_text, voice_preview_request,
};
use forge_ui_base::RepoFailure;
use forge_ui_base::{
    Debounced, ErrorSink, Generation, Loadable, SLIDER_PERSIST_DEBOUNCE, SnapshotWriter,
    WriteOutcome,
};
use voice_filters::VoiceBrowser;

const RAIL_W: gpui::Rems = design_rems(240.0);
const TILE: gpui::Rems = design_rems(36.0);
const AVATAR: gpui::Rems = design_rems(26.0);
const PARAM_LABEL_W: gpui::Rems = design_rems(60.0);
const PARAM_VALUE_W: gpui::Rems = design_rems(60.0);
const STATUS_DOT: gpui::Rems = design_rems(7.0);
const PLUS_GLYPH: gpui::Rems = design_rems(12.0);
const PITCH_MIN_SEMITONES: f32 = -12.0;
const PITCH_MAX_SEMITONES: f32 = 12.0;
const SPEED_MIN: f32 = 0.5;
const SPEED_MAX: f32 = 2.0;
const GAIN_MIN: f32 = 0.0;
const GAIN_MAX: f32 = 1.0;
const TILE_GLYPH: gpui::Rems = design_rems(18.0);
const PLAY_GLYPH: gpui::Rems = design_rems(14.0);
const GRID_COLS: usize = 3;

struct ParamsSave {
    engine_id: String,
    ticket: u64,
    params: EngineParams,
}

#[derive(PartialEq)]
enum Selection {
    None,
    Engine(usize),
    Adding(CloudEngineKind),
}

pub(crate) struct TtsEnginesView {
    credentials: Arc<dyn CredentialsRepo>,
    settings: Arc<dyn SettingsRepo>,
    speak: Option<SpeakQueueHandle>,
    rt_handle: tokio::runtime::Handle,
    engines: Vec<RosterEngine>,
    selected: Selection,
    disabled: Loadable<HashSet<String>>,
    disabled_writer: SnapshotWriter,
    params: Loadable<EngineParams>,
    params_saves: HashMap<String, Generation>,
    params_writers: HashMap<String, SnapshotWriter>,
    add_open: bool,
    regions: HashMap<String, String>,
    cloud: Entity<CloudCredentialsView>,
    test_text: Entity<TextArea>,
    test_text_load: Loadable<()>,
    test_text_debounce: Debounced,
    voices: VoiceBrowser,
    refreshing_voices: bool,
    _subs: Vec<Subscription>,
}

impl TtsEnginesView {
    pub(crate) fn new(
        cloud_gateways: CloudGateways,
        credentials: Arc<dyn CredentialsRepo>,
        settings: Arc<dyn SettingsRepo>,
        speak: Option<SpeakQueueHandle>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let cloud = cx.new(|cx| {
            CloudCredentialsView::new(
                cloud_gateways,
                Arc::clone(&credentials),
                rt_handle.clone(),
                speak.clone(),
                cx,
            )
        });
        let sub = cx.subscribe(
            &cloud,
            |this, _entity, event: &CloudEngineRegistered, cx| {
                this.on_engine_registered(&event.0, cx);
            },
        );
        let test_text = test_text::new_input(cx);
        let test_text_sub = cx.subscribe(&test_text, |this, _input, event: &InputEvent, cx| {
            if let InputEvent::Changed(_) = event {
                this.save_test_text(cx);
            }
        });

        let voices = VoiceBrowser::new(cx);
        let voice_search_sub = cx.subscribe(
            voices.search.field(),
            |this, _input, event: &InputEvent, cx| this.on_voice_search_event(event, cx),
        );

        let mut view = Self {
            engines: load_engine_roster(speak.as_ref()),
            credentials,
            settings,
            speak,
            disabled_writer: SnapshotWriter::new(&rt_handle),
            rt_handle,
            selected: Selection::None,
            disabled: Loadable::Loading,
            params: Loadable::Loading,
            params_saves: HashMap::new(),
            params_writers: HashMap::new(),
            add_open: false,
            regions: HashMap::new(),
            cloud,
            test_text,
            test_text_load: Loadable::Loading,
            test_text_debounce: Debounced::new(SLIDER_PERSIST_DEBOUNCE),
            voices,
            refreshing_voices: false,
            _subs: vec![sub, test_text_sub, voice_search_sub],
        };
        view.load_disabled(cx);
        view.load_test_text(cx);
        view
    }

    fn load_disabled(&mut self, cx: &mut Context<Self>) {
        self.disabled = Loadable::Loading;
        let settings = Arc::clone(&self.settings);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { forge_storage::disabled_tts_engines(settings.as_ref()).await },
            |this, result: Result<Vec<String>, StorageError>, cx| {
                if let Err(error) = &result {
                    tracing::warn!(%error, "failed to load the disabled TTS engines");
                }
                this.disabled = Loadable::settled(result.map(|ids| ids.into_iter().collect()));
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn rollback_disabled(&mut self, cx: &mut Context<Self>) {
        self.disabled = Loadable::Loading;
        let settings = Arc::clone(&self.settings);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { forge_storage::disabled_tts_engines(settings.as_ref()).await },
            |this, result: Result<Vec<String>, StorageError>, cx| {
                if let Err(error) = &result {
                    tracing::warn!(%error, "failed to reload the disabled TTS engines");
                }
                this.disabled = Loadable::settled(result.map(|ids| ids.into_iter().collect()));
                this.resync_live_engines(cx);
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn resync_live_engines(&self, cx: &mut Context<Self>) {
        let (Some(disabled), Some(speak)) = (self.disabled.loaded(), self.speak.clone()) else {
            return;
        };
        let commands: Vec<SpeakCommand> = self
            .engines
            .iter()
            .map(|engine| {
                SpeakCommand::SetEngineEnabled(
                    EngineId(engine.id.clone()),
                    !disabled.contains(&engine.id),
                )
            })
            .collect();
        forge_ui_base::report_failure(
            &self.rt_handle,
            async move {
                for command in commands {
                    speak.send(command).await?;
                }
                Ok::<(), forge_speak_queue::SpeakError>(())
            },
            ErrorSink::Toast,
            tr!("tts_engines_toggle_failed"),
            cx,
        );
    }

    fn load_params(&mut self, engine_id: String, cx: &mut Context<Self>) {
        self.params = Loadable::Loading;
        let settings = Arc::clone(&self.settings);
        let requested = engine_id.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { forge_storage::engine_params(settings.as_ref(), &requested).await },
            move |this, result: Result<EngineParams, StorageError>, cx| {
                if this.selected_engine_id().as_deref() != Some(engine_id.as_str()) {
                    return;
                }
                if let Err(error) = &result {
                    tracing::warn!(%error, engine = %engine_id, "failed to load TTS engine params");
                }
                this.params = Loadable::settled(result);
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn retry_params(&mut self, cx: &mut Context<Self>) {
        if let Some(engine_id) = self.selected_engine_id() {
            self.load_params(engine_id, cx);
        }
    }

    fn catalog(&self) -> Arc<Vec<TtsVoice>> {
        self.speak
            .as_ref()
            .map(|h| h.available_voices())
            .unwrap_or_default()
    }

    fn voice_listing(&mut self, catalog: &Arc<Vec<TtsVoice>>) -> Rc<VoiceListing> {
        let engine_id = self.selected_engine_id().unwrap_or_default();
        self.voices
            .cache
            .listing(catalog, &engine_id, &self.voices.filter)
    }

    fn select_engine(&mut self, index: usize, cx: &mut Context<Self>) {
        let previous_engine = self.selected_engine_id();
        self.selected = Selection::Engine(index);
        if self.selected_engine_id() != previous_engine {
            self.reset_voice_filters(cx);
        }
        self.add_open = false;
        let kind = self
            .engines
            .get(index)
            .and_then(|e| CloudEngineKind::from_engine_id(&e.id));
        self.cloud
            .update(cx, |cloud, cx| cloud.set_active(kind, cx));
        if let Some(engine) = self.engines.get(index) {
            let id = engine.id.clone();
            self.ensure_region_loaded(&id, cx);
            self.load_params(id, cx);
        }
        cx.notify();
    }

    fn selected_engine_id(&self) -> Option<String> {
        match self.selected {
            Selection::Engine(index) => self.engines.get(index).map(|e| e.id.clone()),
            _ => None,
        }
    }

    fn toggle_add_picker(&mut self, cx: &mut Context<Self>) {
        self.add_open = !self.add_open;
        cx.notify();
    }

    fn choose_add(&mut self, kind: CloudEngineKind, cx: &mut Context<Self>) {
        self.selected = Selection::Adding(kind);
        self.add_open = false;
        self.cloud
            .update(cx, |cloud, cx| cloud.set_active(Some(kind), cx));
        cx.notify();
    }

    fn toggle_engine(&mut self, engine_id: String, cx: &mut Context<Self>) {
        let Some(disabled) = self.disabled.loaded_mut() else {
            return;
        };
        if !disabled.remove(&engine_id) {
            disabled.insert(engine_id.clone());
        }
        let now_enabled = !disabled.contains(&engine_id);
        let ids: Vec<String> = disabled.iter().cloned().collect();
        if let Some(speak) = self.speak.clone() {
            let eid = EngineId(engine_id);
            forge_ui_base::report_failure(
                &self.rt_handle,
                async move {
                    speak
                        .send(SpeakCommand::SetEngineEnabled(eid, now_enabled))
                        .await
                },
                ErrorSink::Toast,
                tr!("tts_engines_toggle_failed"),
                cx,
            );
        }
        let settings = Arc::clone(&self.settings);
        self.disabled_writer.write(
            async move { forge_storage::set_disabled_tts_engines(settings.as_ref(), &ids).await },
            Self::disabled_write_settled,
            cx,
        );
        cx.notify();
    }

    fn disabled_write_settled(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        if let WriteOutcome::Failed(error) = outcome {
            cx.push_toast(
                ToastKind::Error,
                tr!(
                    "tts_engines_persist_disabled_failed_reason",
                    reason = error.text()
                ),
            );
            self.rollback_disabled(cx);
        }
    }

    fn edit_params(&mut self, edit: impl FnOnce(&mut EngineParams), cx: &mut Context<Self>) {
        let Some(engine_id) = self.selected_engine_id() else {
            return;
        };
        let Some(params) = self.params.loaded_mut() else {
            return;
        };
        edit(params);
        let params = *params;
        let ticket = self
            .params_saves
            .entry(engine_id.clone())
            .or_default()
            .next();
        let pending = ParamsSave {
            engine_id,
            ticket,
            params,
        };
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { tokio::time::sleep(SLIDER_PERSIST_DEBOUNCE).await },
            move |this, (), cx| this.save_params(pending, cx),
            cx,
        );
        cx.notify();
    }

    fn set_pitch(&mut self, value: f32, cx: &mut Context<Self>) {
        self.edit_params(
            |p| p.pitch_semitones = value.clamp(PITCH_MIN_SEMITONES, PITCH_MAX_SEMITONES),
            cx,
        );
    }

    fn set_speed(&mut self, value: f32, cx: &mut Context<Self>) {
        self.edit_params(
            |p| p.rate_multiplier = value.clamp(SPEED_MIN, SPEED_MAX),
            cx,
        );
    }

    fn set_engine_volume(&mut self, value: f32, cx: &mut Context<Self>) {
        self.edit_params(|p| p.gain = value.clamp(GAIN_MIN, GAIN_MAX), cx);
    }

    fn save_params(&mut self, pending: ParamsSave, cx: &mut Context<Self>) {
        let ParamsSave {
            engine_id,
            ticket,
            params,
        } = pending;
        if !self
            .params_saves
            .get(&engine_id)
            .is_some_and(|saves| saves.is_current(ticket))
        {
            return;
        }
        let speak = self.speak.clone();
        let settings = Arc::clone(&self.settings);
        let eid = EngineId(engine_id.clone());
        let handle = self.rt_handle.clone();
        self.params_writers
            .entry(engine_id.clone())
            .or_insert_with(|| SnapshotWriter::new(&handle))
            .write(
                async move {
                    forge_storage::set_engine_params(settings.as_ref(), &eid.0, params)
                        .await
                        .map_err(RepoFailure::from)?;
                    if let Some(speak) = speak {
                        let defaults = SynthesisDefaults {
                            pitch_semitones: params.pitch_semitones,
                            rate_multiplier: params.rate_multiplier,
                        };
                        speak
                            .send(SpeakCommand::SetEngineParams(eid, defaults, params.gain))
                            .await
                            .map_err(speak_failure)?;
                    }
                    Ok::<(), RepoFailure>(())
                },
                move |this, outcome, cx| this.params_write_settled(&engine_id, outcome, cx),
                cx,
            );
    }

    fn params_write_settled(
        &mut self,
        engine_id: &str,
        outcome: WriteOutcome,
        cx: &mut Context<Self>,
    ) {
        if let WriteOutcome::Failed(error) = outcome {
            cx.push_toast(
                ToastKind::Error,
                tr!("tts_engines_persist_params_failed", reason = error.text()),
            );
            if self.selected_engine_id().as_deref() == Some(engine_id) {
                self.load_params(engine_id.to_owned(), cx);
            }
        }
    }

    pub(crate) fn refresh_engine_roster(&mut self, cx: &mut Context<Self>) {
        let selected_engine = self.selected_engine_id();
        self.engines = load_engine_roster(self.speak.as_ref());
        if let Selection::Engine(_) = self.selected {
            self.selected = selected_engine
                .and_then(|id| self.engines.iter().position(|engine| engine.id == id))
                .map_or(Selection::None, Selection::Engine);
        }
        cx.notify();
    }

    fn refresh_voices(&mut self, cx: &mut Context<Self>) {
        if self.refreshing_voices {
            return;
        }
        let Some(handle) = self.speak.clone() else {
            cx.push_toast(ToastKind::Error, tr!("tts_dashboard_queue_unavailable"));
            return;
        };
        self.refreshing_voices = true;
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { handle.refresh_voice_catalog().await },
            |this, result, cx| {
                this.refreshing_voices = false;
                if let Err(error) = result {
                    tracing::warn!(%error, "voice catalog refresh failed");
                    cx.push_toast(ToastKind::Error, tr!("tts_dashboard_queue_unavailable"));
                }
                cx.notify();
            },
            cx,
        );
        cx.notify();
    }

    fn on_engine_registered(&mut self, engine_id: &EngineId, cx: &mut Context<Self>) {
        self.engines = load_engine_roster(self.speak.as_ref());
        if let Some(index) = self.engines.iter().position(|e| e.id == engine_id.0) {
            self.selected = Selection::Engine(index);
            self.load_params(engine_id.0.clone(), cx);
        }
        self.regions.remove(&engine_id.0);
        self.ensure_region_loaded(&engine_id.0.clone(), cx);
        cx.notify();
    }

    fn ensure_region_loaded(&mut self, engine_id: &str, cx: &mut Context<Self>) {
        if self.regions.contains_key(engine_id) {
            return;
        }
        let Some(kind) = CloudEngineKind::from_engine_id(engine_id) else {
            return;
        };
        let repo = Arc::clone(&self.credentials);
        let id = engine_id.to_owned();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { stored_region(repo.as_ref(), kind).await },
            move |this, region: Result<Option<String>, RepoFailure>, cx| match region {
                Ok(Some(region)) => {
                    this.regions.insert(id, region);
                    cx.notify();
                }
                Ok(None) => {}
                Err(failure) => {
                    tracing::warn!(engine = %id, error = %failure.text(), "could not read the cloud engine region");
                }
            },
            cx,
        );
    }

    fn preview_voice(&self, engine_id: String, voice_id: String, cx: &mut Context<Self>) {
        let Some(speak) = self.speak.clone() else {
            tracing::warn!("voice preview dropped - speak queue unavailable");
            return;
        };
        let text = spoken_voice_test_text(
            self.test_text.read(cx).content(),
            &default_voice_test_text(),
        );
        let voice = (EngineId(engine_id), VoiceId(voice_id));
        let request = voice_preview_request(text, String::new(), String::new(), Some(voice));
        forge_ui_base::report_failure(
            &self.rt_handle,
            async move { speak.send(SpeakCommand::Preview(request)).await },
            ErrorSink::Toast,
            tr!("tts_aliases_preview_failed"),
            cx,
        );
    }

    fn configured_cloud_kinds(&self) -> HashSet<&'static str> {
        self.engines
            .iter()
            .filter_map(|e| CloudEngineKind::from_engine_id(&e.id).map(|k| k.key()))
            .collect()
    }
}

impl Render for TtsEnginesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        let catalog = self.catalog();

        let voices = self.voice_listing(&catalog);

        let list = self.engine_list(&catalog, &palette, density, cx);
        let detail = self.detail_pane(&voices, &palette, density, cx);

        div()
            .size_full()
            .flex()
            .flex_row()
            .bg(palette.base)
            .child(list)
            .child(detail)
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "render helper takes each displayed value and handler separately"
)]
fn param_row(
    label: impl Into<SharedString>,
    value_text: impl Into<SharedString>,
    value: f32,
    min: f32,
    max: f32,
    id: &'static str,
    on_change: impl Fn(&f32, &mut Window, &mut gpui::App) + 'static,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Md, density))
        .py(spacing(Spacing::Xs, density))
        .child(
            div()
                .w(PARAM_LABEL_W)
                .flex_shrink_0()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .child(slider(value, min, max, palette).on_change(id, on_change)),
        )
        .child(
            div()
                .w(PARAM_VALUE_W)
                .flex_shrink_0()
                .text_right()
                .font_family(cx.mono_family())
                .text_size(FONT_LABEL)
                .text_color(palette.text_primary)
                .child(value_text.into()),
        )
}

fn engine_status_color(class: EngineClass, palette: &ForgePalette) -> Rgba {
    match class {
        EngineClass::System => palette.info,
        EngineClass::Local | EngineClass::Cloud => palette.success,
    }
}

fn engine_glyph(class: EngineClass) -> Icon {
    match class {
        EngineClass::Cloud => Icon::Cloud,
        EngineClass::Local | EngineClass::System => Icon::Cpu,
    }
}

fn engine_voice_count(catalog: &[TtsVoice], engine_id: &str) -> usize {
    catalog
        .iter()
        .filter(|v| v.engine_id.0 == engine_id)
        .count()
}

fn voice_initial(name: &str) -> String {
    name.chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use forge_types::Secret;
    use std::cell::RefCell;

    use forge_components::Toasts;
    use forge_storage::Language;
    use forge_storage::settings::core_settings::{
        TTS_DISABLED_ENGINES, TTS_ENGINE_PARAMS, TTS_VOICE_TEST_TEXT,
    };
    use forge_tts_core::{
        ENGINE_ID_ESPEAK_NG, ENGINE_ID_PIPER, TtsEngine, TtsEngineFactory, TtsError, TtsRegistry,
    };
    use forge_ui_base::test_support::in_test_app;
    use gpui::{Entity, TestAppContext};
    use rstest::rstest;
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        ReadFault, SETTINGS_READ_FAILED, SettingWrite, TestBackend, error_toasts,
        install_presentation, runtime, spawn_speak_queue, spawn_speak_queue_with_registry,
        test_backend, writes_to,
    };

    const ESPEAK: usize = 0;
    const PIPER: usize = 1;
    const STORED_PIPER: EngineParams = EngineParams {
        pitch_semitones: 4.0,
        rate_multiplier: 1.5,
        gain: 0.5,
    };
    const STORED_ESPEAK: EngineParams = EngineParams {
        pitch_semitones: -6.0,
        rate_multiplier: 0.75,
        gain: 0.25,
    };

    struct NeverCreated(&'static str);

    impl TtsEngineFactory for NeverCreated {
        fn engine_id(&self) -> EngineId {
            EngineId(self.0.to_owned())
        }

        fn class(&self) -> forge_tts_core::EngineClass {
            forge_tts_core::EngineClass::Local
        }

        fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
            Err(TtsError::AuthFailed {
                reason: "the engines pane never builds an engine".to_owned(),
            })
        }
    }

    fn engines_registry() -> TtsRegistry {
        let mut registry = TtsRegistry::new();
        for id in [ENGINE_ID_PIPER, ENGINE_ID_ESPEAK_NG] {
            registry.register(Arc::new(NeverCreated(id)));
        }
        registry
    }

    fn params_key(engine_id: &str) -> String {
        TTS_ENGINE_PARAMS.member_key(engine_id).unwrap()
    }

    fn undecodable(key: &str) -> String {
        crate::test_support::shown_in_english(StorageError::UndecodableSetting {
            key: key.to_owned(),
        })
    }

    fn unreachable() -> String {
        crate::test_support::shown_in_english(StorageError::Connection {
            reason: SETTINGS_READ_FAILED.to_owned(),
        })
    }

    struct EnginesRig {
        rt: tokio::runtime::Runtime,
        backend: Arc<TestBackend>,
        writes: RefCell<UnboundedReceiver<SettingWrite>>,
    }

    impl EnginesRig {
        fn new(cx: &mut TestAppContext) -> Self {
            install_language(Language::En);
            install_presentation(cx);
            cx.update(|cx| cx.set_global(Toasts::new()));
            let rt = crate::test_support::paused_runtime();
            let (backend, writes) = test_backend();
            backend.seed_raw_family(
                &TTS_ENGINE_PARAMS,
                ENGINE_ID_PIPER,
                &serde_json::to_string(&STORED_PIPER).unwrap(),
            );
            backend.seed_raw_family(
                &TTS_ENGINE_PARAMS,
                ENGINE_ID_ESPEAK_NG,
                &serde_json::to_string(&STORED_ESPEAK).unwrap(),
            );
            Self {
                rt,
                backend,
                writes: RefCell::new(writes),
            }
        }

        fn open(
            &self,
            speak: Option<SpeakQueueHandle>,
            cx: &mut TestAppContext,
        ) -> Entity<TtsEnginesView> {
            let speak = speak.or_else(|| {
                let _runtime = self.rt.enter();
                Some(spawn_speak_queue_with_registry(engines_registry()))
            });
            let credentials = self.backend.credentials_repo();
            let settings = self.backend.settings_repo();
            let handle = self.rt.handle().clone();
            let view = cx.update(|cx| {
                cx.new(|cx| {
                    TtsEnginesView::new(
                        CloudGateways::new(),
                        credentials,
                        settings,
                        speak,
                        handle,
                        cx,
                    )
                })
            });
            self.settle(cx);
            view
        }

        fn settle(&self, cx: &mut TestAppContext) {
            crate::test_support::settle_paused_runtime_work(cx, &self.rt);
        }

        fn past_the_save_debounce(&self, cx: &mut TestAppContext) {
            self.settle(cx);
            self.rt
                .block_on(tokio::time::advance(SLIDER_PERSIST_DEBOUNCE * 2));
            self.settle(cx);
        }

        fn writes_to(&self, key: &str) -> Vec<String> {
            writes_to(&mut self.writes.borrow_mut(), key)
        }

        fn written_params(&self, engine_id: &str) -> Vec<EngineParams> {
            self.writes_to(&params_key(engine_id))
                .iter()
                .map(|raw| serde_json::from_str(raw).unwrap())
                .collect()
        }
    }

    type Edit = fn(&mut TtsEnginesView, &mut Context<TtsEnginesView>);

    fn drag_pitch(view: &mut TtsEnginesView, cx: &mut Context<TtsEnginesView>) {
        view.set_pitch(3.0, cx);
    }

    fn drag_speed(view: &mut TtsEnginesView, cx: &mut Context<TtsEnginesView>) {
        view.set_speed(1.25, cx);
    }

    fn drag_volume(view: &mut TtsEnginesView, cx: &mut Context<TtsEnginesView>) {
        view.set_engine_volume(0.75, cx);
    }

    fn select(
        view: &Entity<TtsEnginesView>,
        index: usize,
        rig: &EnginesRig,
        cx: &mut TestAppContext,
    ) {
        view.update(cx, |v, cx| v.select_engine(index, cx));
        rig.settle(cx);
    }

    fn shown_params(
        view: &Entity<TtsEnginesView>,
        cx: &mut TestAppContext,
    ) -> Option<EngineParams> {
        view.read_with(cx, |v, _| v.params.loaded().copied())
    }

    fn shown_disabled(
        view: &Entity<TtsEnginesView>,
        cx: &mut TestAppContext,
    ) -> Option<Vec<String>> {
        view.read_with(cx, |v, _| {
            v.disabled.loaded().map(|set| {
                let mut ids: Vec<String> = set.iter().cloned().collect();
                ids.sort();
                ids
            })
        })
    }

    enum Fault {
        Unreachable,
        Undecodable,
        Pending,
    }

    enum FaultTarget {
        DisabledEngines,
        Params(&'static str),
    }

    fn apply_fault(rig: &EnginesRig, target: &FaultTarget, fault: &Fault) -> Option<String> {
        let key = &match target {
            FaultTarget::DisabledEngines => TTS_DISABLED_ENGINES.name().to_owned(),
            FaultTarget::Params(engine_id) => params_key(engine_id),
        };
        match fault {
            Fault::Unreachable => {
                rig.backend.fault_reads(key, ReadFault::Fails);
                Some(unreachable())
            }
            Fault::Undecodable => {
                match target {
                    FaultTarget::DisabledEngines => {
                        rig.backend.seed_raw(&TTS_DISABLED_ENGINES, "not json")
                    }
                    FaultTarget::Params(engine_id) => {
                        rig.backend
                            .seed_raw_family(&TTS_ENGINE_PARAMS, engine_id, "not json")
                    }
                }
                Some(undecodable(key))
            }
            Fault::Pending => {
                rig.backend
                    .fault_reads(key, ReadFault::Held(Arc::new(tokio::sync::Notify::new())));
                None
            }
        }
    }

    mod roster {
        use super::*;

        #[test]
        fn lists_each_shipped_engine_with_product_name_and_class() {
            let gateways = forge_tts_cloud::CloudGateways::new();
            let factories: [Arc<dyn TtsEngineFactory>; 8] = [
                Arc::new(forge_tts_piper::PiperEngineFactory {
                    piper_binary: "piper".into(),
                    voices_dir: "voices".into(),
                    timeout: std::time::Duration::from_secs(1),
                }),
                Arc::new(forge_tts_espeak::EspeakEngineFactory::default()),
                Arc::new(forge_tts_sapi::SapiEngineFactory),
                Arc::new(forge_tts_avspeech::AvSpeechEngineFactory),
                Arc::new(forge_tts_cloud::azure::AzureEngineFactory::new(
                    forge_tts_cloud::credentials::AzureCredentials {
                        api_key: Secret::new("key"),
                        region: "westeurope".into(),
                        base_url: None,
                    },
                    &gateways,
                )),
                Arc::new(forge_tts_cloud::elevenlabs::ElevenLabsEngineFactory::new(
                    forge_tts_cloud::credentials::ElevenLabsCredentials {
                        api_key: Secret::new("key"),
                        base_url: None,
                    },
                    &gateways,
                )),
                Arc::new(forge_tts_cloud::openai::OpenAiEngineFactory::new(
                    forge_tts_cloud::credentials::OpenAiCredentials {
                        api_key: Secret::new("key"),
                        base_url: None,
                    },
                    &gateways,
                )),
                Arc::new(forge_tts_cloud::polly::PollyEngineFactory::new(
                    forge_tts_cloud::credentials::PollyCredentials {
                        access_key_id: Secret::new("id"),
                        secret_access_key: Secret::new("secret"),
                        region: "eu-west-1".into(),
                        base_url: None,
                    },
                    &gateways,
                )),
            ];
            let mut registry = TtsRegistry::new();
            for factory in factories {
                registry.register(factory);
            }
            let rt = runtime();
            let speak = {
                let _runtime = rt.enter();
                spawn_speak_queue_with_registry(registry)
            };

            let roster: Vec<(String, String, EngineClass)> = load_engine_roster(Some(&speak))
                .into_iter()
                .map(|engine| (engine.id, engine.name, engine.class))
                .collect();

            let expected = [
                ("azure", "Azure Speech", EngineClass::Cloud),
                ("elevenlabs", "ElevenLabs", EngineClass::Cloud),
                ("espeak-ng", "eSpeak-NG", EngineClass::Local),
                ("nsspeech", "Apple AVSpeech", EngineClass::System),
                ("openai", "OpenAI TTS", EngineClass::Cloud),
                ("piper", "Piper", EngineClass::Local),
                ("polly", "Amazon Polly", EngineClass::Cloud),
                ("sapi", "Microsoft SAPI 5", EngineClass::System),
            ]
            .map(|(id, name, class)| (id.to_owned(), name.to_owned(), class));
            assert_eq!(roster, expected);
        }
    }

    fn test_text(view: &Entity<TtsEnginesView>, cx: &mut TestAppContext) -> String {
        view.read_with(cx, |v, cx| v.test_text.read(cx).content().to_owned())
    }

    fn stored_test_text(rig: &EnginesRig) -> Option<String> {
        let settings = rig.backend.settings_repo();
        rig.rt
            .block_on(forge_storage::voice_test_text(settings.as_ref()))
            .unwrap()
    }

    fn type_test_text(view: &Entity<TtsEnginesView>, text: &str, cx: &mut TestAppContext) {
        view.update(cx, |v, cx| {
            v.test_text.update(cx, |input, cx| {
                input.clear(cx);
                input.insert_at_caret(text, cx);
            });
        });
    }

    struct GatedListing {
        gate: Arc<tokio::sync::Semaphore>,
        listings: Arc<std::sync::atomic::AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl TtsEngine for GatedListing {
        fn engine_id(&self) -> &EngineId {
            static ID: std::sync::LazyLock<EngineId> =
                std::sync::LazyLock::new(|| EngineId(ENGINE_ID_PIPER.to_owned()));
            &ID
        }

        async fn list_voices(&self) -> Result<Vec<forge_speech_types::TtsVoice>, TtsError> {
            let call = self
                .listings
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if call > 0 {
                drop(self.gate.acquire().await.unwrap());
            }
            Ok(Vec::new())
        }

        async fn synthesize(
            &self,
            _request: forge_tts_core::SynthesisRequest,
        ) -> Result<forge_speech_types::PcmBuffer, TtsError> {
            Err(TtsError::AuthFailed {
                reason: "the engines pane never synthesizes".to_owned(),
            })
        }
    }

    struct GatedListingFactory {
        gate: Arc<tokio::sync::Semaphore>,
        listings: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl TtsEngineFactory for GatedListingFactory {
        fn engine_id(&self) -> EngineId {
            EngineId(ENGINE_ID_PIPER.to_owned())
        }

        fn class(&self) -> forge_tts_core::EngineClass {
            forge_tts_core::EngineClass::Local
        }

        fn create(&self) -> Result<Box<dyn TtsEngine>, TtsError> {
            Ok(Box::new(GatedListing {
                gate: Arc::clone(&self.gate),
                listings: Arc::clone(&self.listings),
            }))
        }
    }

    struct GatedRefresh {
        view: Entity<TtsEnginesView>,
        gate: Arc<tokio::sync::Semaphore>,
        listings: Arc<std::sync::atomic::AtomicUsize>,
    }

    fn open_with_gated_refresh(rig: &EnginesRig, cx: &mut TestAppContext) -> GatedRefresh {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let listings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut registry = TtsRegistry::new();
        registry.register(Arc::new(GatedListingFactory {
            gate: Arc::clone(&gate),
            listings: Arc::clone(&listings),
        }));
        let speak = {
            let _runtime = rig.rt.enter();
            spawn_speak_queue_with_registry(registry)
        };
        let view = rig.open(Some(speak), cx);
        let gated = GatedRefresh {
            view,
            gate,
            listings,
        };
        gated.settle_until_listings_begun(1, rig, cx);
        gated
    }

    impl GatedRefresh {
        fn listings_begun(&self) -> usize {
            self.listings.load(std::sync::atomic::Ordering::SeqCst)
        }

        fn settle_until_listings_begun(
            &self,
            begun: usize,
            rig: &EnginesRig,
            cx: &mut TestAppContext,
        ) {
            crate::test_support::settle_until(cx, &rig.rt, |_| self.listings_begun() >= begun);
        }

        fn settle_until_idle(&self, rig: &EnginesRig, cx: &mut TestAppContext) {
            crate::test_support::settle_until(cx, &rig.rt, |cx| !refreshing(&self.view, cx));
        }
    }

    fn refreshing(view: &Entity<TtsEnginesView>, cx: &mut TestAppContext) -> bool {
        view.read_with(cx, |v, _| v.refreshing_voices)
    }

    mod disabled_engines {
        use super::*;

        #[rstest]
        #[case::unreachable(Fault::Unreachable)]
        #[case::undecodable(Fault::Undecodable)]
        #[case::pending(Fault::Pending)]
        fn toggle_writes_nothing_until_load(#[case] fault: Fault) {
            in_test_app(move |cx| {
                let rig = EnginesRig::new(cx);
                let reason = apply_fault(&rig, &FaultTarget::DisabledEngines, &fault);
                let view = rig.open(None, cx);

                view.update(cx, |v, cx| v.toggle_engine(ENGINE_ID_PIPER.to_owned(), cx));
                rig.settle(cx);

                let failure = view.read_with(cx, |v, _| v.disabled.failure());
                assert_eq!(
                    (rig.writes_to(TTS_DISABLED_ENGINES.name()), failure),
                    (Vec::<String>::new(), reason)
                );
            });
        }

        #[gpui::test]
        fn toggle_persists_after_retried_load(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let _runtime = rig.rt.enter();
            rig.backend
                .fault_reads(TTS_DISABLED_ENGINES.name(), ReadFault::Fails);
            let view = rig.open(None, cx);
            rig.backend.heal_reads(TTS_DISABLED_ENGINES.name());

            view.update(cx, |v, cx| v.load_disabled(cx));
            rig.settle(cx);
            view.update(cx, |v, cx| v.toggle_engine(ENGINE_ID_PIPER.to_owned(), cx));
            rig.settle(cx);

            assert_eq!(
                rig.writes_to(TTS_DISABLED_ENGINES.name()),
                vec![serde_json::to_string(&[ENGINE_ID_PIPER]).unwrap()]
            );
        }

        fn failed_toggle(
            cx: &mut TestAppContext,
        ) -> (EnginesRig, Entity<TtsEnginesView>, SpeakQueueHandle) {
            let rig = EnginesRig::new(cx);
            let speak = {
                let _runtime = rig.rt.enter();
                spawn_speak_queue_with_registry(engines_registry())
            };
            rig.backend.fail_writes(TTS_DISABLED_ENGINES.name());
            let view = rig.open(Some(speak.clone()), cx);

            view.update(cx, |v, cx| v.toggle_engine(ENGINE_ID_PIPER.to_owned(), cx));
            rig.settle(cx);
            rig.settle(cx);
            (rig, view, speak)
        }

        #[gpui::test]
        fn failed_write_toasts(cx: &mut TestAppContext) {
            let _failed = failed_toggle(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
        }

        #[gpui::test]
        fn failed_write_reloads_stored_set(cx: &mut TestAppContext) {
            let (_rig, view, _speak) = failed_toggle(cx);

            assert_eq!(shown_disabled(&view, cx), Some(Vec::new()));
        }

        #[gpui::test]
        fn failed_write_resyncs_live_queue(cx: &mut TestAppContext) {
            let (_rig, _view, speak) = failed_toggle(cx);

            assert!(speak.disabled_engines().is_empty());
        }
    }

    mod params {
        use super::*;

        #[rstest]
        #[case::unreachable(Fault::Unreachable)]
        #[case::undecodable(Fault::Undecodable)]
        #[case::pending(Fault::Pending)]
        fn slider_writes_nothing_until_load(
            #[case] fault: Fault,
            #[values(drag_pitch as Edit, drag_speed as Edit, drag_volume as Edit)] edit: Edit,
        ) {
            in_test_app(move |cx| {
                let rig = EnginesRig::new(cx);
                let _runtime = rig.rt.enter();
                let reason = apply_fault(&rig, &FaultTarget::Params(ENGINE_ID_PIPER), &fault);
                let view = rig.open(None, cx);
                select(&view, PIPER, &rig, cx);

                view.update(cx, edit);
                rig.past_the_save_debounce(cx);

                let failure = view.read_with(cx, |v, _| v.params.failure());
                assert_eq!(
                    (rig.written_params(ENGINE_ID_PIPER), failure),
                    (Vec::new(), reason)
                );
            });
        }

        #[gpui::test]
        fn slider_persists_after_retried_load(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let _runtime = rig.rt.enter();
            let key = params_key(ENGINE_ID_PIPER);
            rig.backend.fault_reads(&key, ReadFault::Fails);
            let view = rig.open(None, cx);
            select(&view, PIPER, &rig, cx);
            rig.backend.heal_reads(&key);

            view.update(cx, |v, cx| v.retry_params(cx));
            rig.settle(cx);
            view.update(cx, |v, cx| v.set_pitch(-2.0, cx));
            rig.past_the_save_debounce(cx);

            assert_eq!(
                rig.written_params(ENGINE_ID_PIPER),
                vec![EngineParams {
                    pitch_semitones: -2.0,
                    ..STORED_PIPER
                }]
            );
        }

        #[gpui::test]
        fn drops_load_landing_after_other_engine_selected(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let gate = Arc::new(tokio::sync::Notify::new());
            let key = params_key(ENGINE_ID_PIPER);
            rig.backend
                .fault_reads(&key, ReadFault::Held(Arc::clone(&gate)));
            let view = rig.open(None, cx);

            select(&view, PIPER, &rig, cx);
            select(&view, ESPEAK, &rig, cx);
            rig.backend.heal_reads(&key);
            gate.notify_one();
            rig.settle(cx);

            assert_eq!(shown_params(&view, cx), Some(STORED_ESPEAK));
        }

        fn failed_slider_write(
            edit: Edit,
            cx: &mut TestAppContext,
        ) -> (EnginesRig, Entity<TtsEnginesView>) {
            let rig = EnginesRig::new(cx);
            let view = {
                let _runtime = rig.rt.enter();
                rig.backend.fail_writes(&params_key(ENGINE_ID_PIPER));
                let view = rig.open(None, cx);
                select(&view, PIPER, &rig, cx);

                view.update(cx, edit);
                rig.past_the_save_debounce(cx);
                view
            };
            (rig, view)
        }

        #[rstest]
        fn failed_write_toasts(
            #[values(drag_pitch as Edit, drag_speed as Edit, drag_volume as Edit)] edit: Edit,
        ) {
            in_test_app(move |cx| {
                let _failed = failed_slider_write(edit, cx);

                assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
            });
        }

        #[rstest]
        fn failed_write_reloads_stored_params(
            #[values(drag_pitch as Edit, drag_speed as Edit, drag_volume as Edit)] edit: Edit,
        ) {
            in_test_app(move |cx| {
                let (_rig, view) = failed_slider_write(edit, cx);

                assert_eq!(shown_params(&view, cx), Some(STORED_PIPER));
            });
        }
    }

    mod test_text {
        use super::*;

        #[gpui::test]
        fn shows_default_while_nothing_is_stored(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);

            assert_eq!(
                test_text(&rig.open(None, cx), cx),
                default_voice_test_text()
            );
        }

        #[gpui::test]
        fn shows_stored_text(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            rig.backend
                .seed_raw(&TTS_VOICE_TEST_TEXT, "Стара збережена фраза.");

            assert_eq!(test_text(&rig.open(None, cx), cx), "Стара збережена фраза.");
        }

        #[gpui::test]
        fn stores_edit_once_after_debounce(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let _runtime = rig.rt.enter();
            let view = rig.open(None, cx);

            type_test_text(&view, "Пер", cx);
            type_test_text(&view, "Перша фраза.", cx);
            rig.past_the_save_debounce(cx);

            assert_eq!(
                rig.writes_to(TTS_VOICE_TEST_TEXT.name()),
                vec!["Перша фраза."]
            );
        }

        #[gpui::test]
        fn forgets_stored_text_when_box_is_cleared(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let _runtime = rig.rt.enter();
            rig.backend.seed_raw(&TTS_VOICE_TEST_TEXT, "Перша фраза.");
            let view = rig.open(None, cx);

            type_test_text(&view, "   ", cx);
            rig.past_the_save_debounce(cx);

            assert_eq!(stored_test_text(&rig), None);
        }

        fn failed_write(cx: &mut TestAppContext) -> (EnginesRig, Entity<TtsEnginesView>) {
            let rig = EnginesRig::new(cx);
            let view = {
                let _runtime = rig.rt.enter();
                rig.backend.fail_writes(TTS_VOICE_TEST_TEXT.name());
                let view = rig.open(None, cx);

                type_test_text(&view, "Не збережеться.", cx);
                rig.past_the_save_debounce(cx);
                view
            };
            (rig, view)
        }

        #[gpui::test]
        fn failed_write_toasts(cx: &mut TestAppContext) {
            let _failed = failed_write(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)), 1);
        }

        #[gpui::test]
        fn failed_write_keeps_typed_text(cx: &mut TestAppContext) {
            let (_rig, view) = failed_write(cx);

            assert_eq!(test_text(&view, cx), "Не збережеться.");
        }

        #[gpui::test]
        fn edit_writes_nothing_until_stored_text_loads(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let _runtime = rig.rt.enter();
            rig.backend
                .fault_reads(TTS_VOICE_TEST_TEXT.name(), ReadFault::Fails);
            let view = rig.open(None, cx);

            type_test_text(&view, "Затре збережене.", cx);
            rig.past_the_save_debounce(cx);

            let failure = view.read_with(cx, |v, _| v.test_text_load.failure());
            assert_eq!(
                (rig.writes_to(TTS_VOICE_TEST_TEXT.name()), failure),
                (Vec::<String>::new(), Some(unreachable()))
            );
        }
    }

    mod voice_preview {
        use super::*;

        #[gpui::test]
        fn enqueues_box_text(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let _runtime = rig.rt.enter();
            let (speak, mut events, _aliases) = spawn_speak_queue(Vec::new());
            let view = rig.open(Some(speak), cx);

            type_test_text(&view, "Привіт, це перевірка.", cx);
            view.update(cx, |v, cx| {
                v.preview_voice(ENGINE_ID_PIPER.to_owned(), "any-voice".to_owned(), cx);
            });
            rig.settle(cx);

            let enqueued = rig.rt.block_on(async {
                loop {
                    if let forge_speak_queue::SpeakEvent::Enqueued { text, .. } =
                        events.recv().await.unwrap()
                    {
                        return text;
                    }
                }
            });
            assert_eq!(enqueued, "Привіт, це перевірка.");
        }
    }

    mod refresh_voices {
        use super::*;

        #[gpui::test]
        fn stays_busy_until_every_engine_answered(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let gated = open_with_gated_refresh(&rig, cx);

            gated.view.update(cx, |v, cx| v.refresh_voices(cx));
            gated.settle_until_listings_begun(2, &rig, cx);
            rig.settle(cx);
            let while_listing = refreshing(&gated.view, cx);
            gated.gate.add_permits(1);
            gated.settle_until_idle(&rig, cx);

            assert!(while_listing);
        }

        #[gpui::test]
        fn second_click_while_busy_starts_no_listing(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let gated = open_with_gated_refresh(&rig, cx);

            gated.view.update(cx, |v, cx| v.refresh_voices(cx));
            gated.settle_until_listings_begun(2, &rig, cx);
            gated.view.update(cx, |v, cx| v.refresh_voices(cx));
            rig.settle(cx);
            gated.gate.add_permits(2);
            gated.settle_until_idle(&rig, cx);

            assert_eq!(
                gated.listings_begun(),
                2,
                "startup listing plus exactly one refresh"
            );
        }

        fn open_without_queue(rig: &EnginesRig, cx: &mut TestAppContext) -> Entity<TtsEnginesView> {
            let credentials = rig.backend.credentials_repo();
            let settings = rig.backend.settings_repo();
            let handle = rig.rt.handle().clone();
            let view = cx.update(|cx| {
                cx.new(|cx| {
                    TtsEnginesView::new(
                        CloudGateways::new(),
                        credentials,
                        settings,
                        None,
                        handle,
                        cx,
                    )
                })
            });
            rig.settle(cx);
            view
        }

        #[gpui::test]
        fn toasts_without_speak_queue(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let view = open_without_queue(&rig, cx);
            let toasts_before = cx.update(|cx| error_toasts(cx));

            view.update(cx, |v, cx| v.refresh_voices(cx));
            rig.settle(cx);

            assert_eq!(cx.update(|cx| error_toasts(cx)) - toasts_before, 1);
        }

        #[gpui::test]
        fn stays_idle_without_speak_queue(cx: &mut TestAppContext) {
            let rig = EnginesRig::new(cx);
            let view = open_without_queue(&rig, cx);

            view.update(cx, |v, cx| v.refresh_voices(cx));
            rig.settle(cx);

            assert!(!refreshing(&view, cx));
        }
    }
}
