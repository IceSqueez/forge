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
