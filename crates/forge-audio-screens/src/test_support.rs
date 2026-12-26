use forge_speak_queue::{FilterMappingError, SpeakError};
use forge_speech_types::{AliasState, VoiceAlias};
use forge_tts_core::TtsError;
use forge_ui_base::RepoFailure;

pub fn tts_failure(error: TtsError) -> RepoFailure {
    crate::audio_failure::tts_failure(error)
}

pub fn speak_failure(error: SpeakError) -> RepoFailure {
    crate::audio_failure::speak_failure(error)
}

pub fn filter_mapping_failure(error: FilterMappingError) -> RepoFailure {
    crate::audio_failure::filter_mapping_failure(error)
}

#[derive(Debug, Clone, PartialEq)]
pub struct AliasShape {
    pub id: String,
    pub viewer_id: String,
    pub viewer_name: String,
    pub engine_id: String,
    pub voice_id: String,
    pub pitch_semitones: Option<f32>,
    pub rate_multiplier: Option<f32>,
    pub state: AliasState,
}

pub fn alias_shape(alias: &VoiceAlias) -> AliasShape {
    AliasShape {
        id: alias.id.as_str().to_owned(),
        viewer_id: alias.alias_key.clone(),
        viewer_name: alias.viewer_name.clone(),
        engine_id: alias.engine_id.0.clone(),
        voice_id: alias.voice_id.0.clone(),
        pitch_semitones: alias.pitch_semitones,
        rate_multiplier: alias.rate_multiplier,
        state: alias.state.clone(),
    }
}

#[cfg(test)]
pub(crate) use fixtures::*;

#[cfg(test)]
mod fixtures {
    use forge_storage::Language;
    use forge_types::{COMMON_MESSAGES, MessageCatalog};

    pub(crate) use forge_host::test_support::{
        LiveAliases, ReadFault, SETTINGS_READ_FAILED, SETTINGS_WRITE_FAILED, SettingWrite,
        TestBackend, alive_tasks, live_alias, paused_runtime, pump, pump_until, runtime,
        sandboxed_provider, spawn_speak_queue, spawn_speak_queue_listing,
        spawn_speak_queue_never_listing, spawn_speak_queue_with_registry, test_backend, writes_to,
        yield_until,
    };
    pub(crate) use forge_integration_presence::test_support::{lifecycle_switch, switch_lifecycle};
    pub(crate) use forge_ui_base::test_support::{
        error_toasts, install_presentation, press_undo, settle_paused_runtime_work,
        settle_runtime_work, settle_until, settle_until_tasks_drain_to,
    };

    use crate::locale_fragment;

    const PRODUCER_CATALOGS: [MessageCatalog; 5] = [
        COMMON_MESSAGES,
        forge_ui_base::REPO_MESSAGES,
        forge_audio::AUDIO_MESSAGES,
        forge_soundboard::vocabulary::messages::SOUNDBOARD_MESSAGES,
        forge_speak_queue::vocabulary::messages::SPEAK_MESSAGES,
    ];

    fn own_catalogs(lang: Language) -> Vec<&'static str> {
        [
            locale_fragment(lang),
            forge_ui_base::locale_fragment(lang),
            forge_binding_capture::locale_fragment(lang),
            forge_integration_presence::locale_fragment(lang),
            forge_form_kit::locale_fragment(lang),
        ]
        .into_iter()
        .chain(PRODUCER_CATALOGS.iter().map(|catalog| match lang {
            Language::En => catalog.en_ftl,
            Language::Uk => catalog.uk_ftl,
        }))
        .collect()
    }

    pub(crate) fn install_language(lang: Language) {
        forge_ui_base::install_integration_declarations(
            forge_host::integration_catalog::declarations(),
        );
        forge_components::install_thread_language(
            forge_ui_base::catalog_language(lang),
            &own_catalogs(lang),
        );
    }

    pub(crate) fn shown_in_english<F>(failure: F) -> String
    where
        F: Into<forge_ui_base::RepoFailure> + std::fmt::Display,
    {
        forge_ui_base::test_support::shown_in_english(install_language, failure)
    }
}
