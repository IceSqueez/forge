use super::*;
use forge_components::tr;
use forge_form_kit::ChoiceOption;
use forge_form_kit::dependent_options_key;
use forge_form_kit::donation_provider_options;
use forge_form_kit::engine_voice_options;
use forge_host::integration_catalog::declaration_of;
use forge_overlay::clip_reference;
use forge_registry::CHAT_TARGET_OPTIONS_KEY;
use forge_registry::DONATION_PROVIDER_OPTIONS_KEY;
use forge_registry::FormSchemaSource;
use forge_registry::SOUNDBOARD_CLIP_OPTIONS_KEY as CLIP_OPTIONS_KEY;
use forge_registry::{
    ACTION_OPTIONS_KEY, GLOBAL_OPTIONS_KEY, OVERLAY_OPTIONS_KEY, OVERLAY_SOUND_OPTIONS_KEY,
    QUEUE_OPTIONS_KEY, SCRIPT_OPTIONS_KEY, TRIGGER_INSTANCE_OPTIONS_KEY,
};
use forge_soundboard::ClipLibrary;
use forge_speak_queue::SpeakQueueHandle;
use forge_speech_types::{
    ALIAS_OPTIONS_KEY, ENGINE_OPTIONS_KEY, ENGINE_VOICE_OPTIONS_KEY, VOICE_OPTIONS_PREFIX,
    VoiceAlias,
};
use forge_storage::{GlobalsRepo, OverlayRepo, QueueRepo, ScriptRepo, StoredClip};
use forge_types::PlatformId;
use gpui::Context;
use std::collections::HashMap;

struct SelectOptionsFetch {
    options: HashMap<String, Vec<ChoiceOption>>,
    failed_keys: Vec<&'static str>,
    overlay_kind_by_identity: HashMap<String, String>,
    concurrent_queue_ids: HashSet<String>,
    unavailable_clip_ids: HashSet<String>,
}

fn loaded_options<T, E: std::fmt::Display>(
    result: Result<T, E>,
    key: &'static str,
    failed_keys: &mut Vec<&'static str>,
) -> Option<T> {
    match result {
        Ok(listed) => Some(listed),
        Err(error) => {
            tracing::warn!(%error, options = key, "picker options failed to load");
            failed_keys.push(key);
            None
        }
    }
}

fn mark_unavailable_clips(clips: &mut [ChoiceOption], unavailable: &HashSet<String>, suffix: &str) {
    for ChoiceOption { value, label } in clips.iter_mut() {
        if unavailable.contains(value) {
            *label = format!("{label} - {suffix}");
        }
    }
}

fn show_sound_choices(clips: &[StoredClip]) -> impl Iterator<Item = ChoiceOption> {
    std::iter::once(ChoiceOption::new(
        String::new(),
        tr!("actions_overlay_show_sound_own"),
    ))
    .chain(
        clips
            .iter()
            .map(|clip| ChoiceOption::new(clip_reference(&clip.id.to_string()), clip.name.clone())),
    )
}

fn chat_target_choices() -> impl Iterator<Item = ChoiceOption> {
    std::iter::once(ChoiceOption::new(
        String::new(),
        tr!("actions_chat_target_every_platform"),
    ))
    .chain(PlatformId::ALL.into_iter().map(|platform| {
        let label = declaration_of(&platform.integration_id())
            .map_or(platform.as_str(), |declaration| declaration.brand_name);
        ChoiceOption::new(platform.as_str(), label)
    }))
}

fn alias_choices(aliases: &[VoiceAlias]) -> impl Iterator<Item = ChoiceOption> {
    aliases.iter().map(|alias| {
        let label = if alias.viewer_name.trim().is_empty() {
            alias.alias_key.clone()
        } else {
            alias.viewer_name.clone()
        };
        ChoiceOption::new(alias.alias_key.clone(), label)
    })
}

struct SelectOptionSources {
    action_repo: Arc<dyn ActionRepo>,
    queue_repo: Arc<dyn QueueRepo>,
    trigger_instance_repo: Arc<dyn TriggerInstanceRepo>,
    script_repo: Arc<dyn ScriptRepo>,
    clip_library: Arc<ClipLibrary>,
    globals_repo: Arc<dyn GlobalsRepo>,
    overlay_repo: Arc<dyn OverlayRepo>,
    overlay_schema: Arc<overlay_schema::OverlayContentSchema>,
    speak: Option<SpeakQueueHandle>,
}

impl SelectOptionsFetch {
    fn seeded() -> Self {
        Self {
            options: HashMap::from([
                (
                    DONATION_PROVIDER_OPTIONS_KEY.to_owned(),
                    donation_provider_options(),
                ),
                (
                    CHAT_TARGET_OPTIONS_KEY.to_owned(),
                    chat_target_choices().collect(),
                ),
            ]),
            failed_keys: Vec::new(),
            overlay_kind_by_identity: HashMap::new(),
            concurrent_queue_ids: HashSet::new(),
            unavailable_clip_ids: HashSet::new(),
        }
    }

    fn listed<T, E: std::fmt::Display>(
        &mut self,
        result: Result<T, E>,
        key: &'static str,
    ) -> Option<T> {
        loaded_options(result, key, &mut self.failed_keys)
    }

    fn put(&mut self, key: &str, entries: impl Iterator<Item = ChoiceOption>) {
        self.options.insert(key.to_owned(), entries.collect());
    }
}

impl SelectOptionSources {
    async fn fetch(self) -> SelectOptionsFetch {
        let mut fetch = SelectOptionsFetch::seeded();
        self.add_actions(&mut fetch).await;
        self.add_queues(&mut fetch).await;
        self.add_trigger_instances(&mut fetch).await;
        self.add_scripts(&mut fetch).await;
        self.add_clips(&mut fetch).await;
        self.add_globals(&mut fetch).await;
        self.add_overlays(&mut fetch).await;
        self.add_speech(&mut fetch);
        fetch
    }

    async fn add_actions(&self, fetch: &mut SelectOptionsFetch) {
        if let Some(actions) = fetch.listed(self.action_repo.list().await, ACTION_OPTIONS_KEY) {
            fetch.put(
                ACTION_OPTIONS_KEY,
                actions
                    .into_iter()
                    .map(|a| ChoiceOption::new(a.id.to_string(), a.name)),
            );
        }
    }

    async fn add_queues(&self, fetch: &mut SelectOptionsFetch) {
        if let Some(queues) = fetch.listed(self.queue_repo.list().await, QUEUE_OPTIONS_KEY) {
            fetch.concurrent_queue_ids = queues
                .iter()
                .filter(|q| !q.is_serial())
                .map(|q| q.id.to_string())
                .collect();
            fetch.put(
                QUEUE_OPTIONS_KEY,
                queues
                    .into_iter()
                    .map(|q| ChoiceOption::new(q.id.to_string(), q.name)),
            );
        }
    }

    async fn add_trigger_instances(&self, fetch: &mut SelectOptionsFetch) {
        if let Some(instances) = fetch.listed(
            self.trigger_instance_repo.list_all().await,
            TRIGGER_INSTANCE_OPTIONS_KEY,
        ) {
            fetch.put(
                TRIGGER_INSTANCE_OPTIONS_KEY,
                instances
                    .into_iter()
                    .map(|ti| ChoiceOption::new(ti.id.to_string(), ti.name)),
            );
        }
    }

    async fn add_scripts(&self, fetch: &mut SelectOptionsFetch) {
        if let Some(scripts) = fetch.listed(self.script_repo.list().await, SCRIPT_OPTIONS_KEY) {
            fetch.put(
                SCRIPT_OPTIONS_KEY,
                scripts
                    .into_iter()
                    .map(|s| ChoiceOption::new(s.name.clone(), s.name)),
            );
        }
    }

    async fn add_clips(&self, fetch: &mut SelectOptionsFetch) {
        let Some(clips) = fetch.listed(self.clip_library.list().await, CLIP_OPTIONS_KEY) else {
            fetch.failed_keys.push(OVERLAY_SOUND_OPTIONS_KEY);
            return;
        };
        fetch.unavailable_clip_ids = self
            .clip_library
            .availability_of(&clips)
            .await
            .into_iter()
            .filter(|(_, availability)| !availability.is_playable())
            .map(|(id, _)| id.to_string())
            .collect();
        fetch.put(OVERLAY_SOUND_OPTIONS_KEY, show_sound_choices(&clips));
        fetch.put(
            CLIP_OPTIONS_KEY,
            clips
                .into_iter()
                .map(|c| ChoiceOption::new(c.id.to_string(), c.name)),
        );
    }

    async fn add_globals(&self, fetch: &mut SelectOptionsFetch) {
        if let Some(globals) = fetch.listed(self.globals_repo.list().await, GLOBAL_OPTIONS_KEY) {
            fetch.put(
                GLOBAL_OPTIONS_KEY,
                globals
                    .into_iter()
                    .map(|g| ChoiceOption::new(g.name.clone(), g.name)),
            );
        }
    }

    async fn add_overlays(&self, fetch: &mut SelectOptionsFetch) {
        if let Some(overlays) = fetch.listed(self.overlay_repo.list().await, OVERLAY_OPTIONS_KEY) {
            fetch.put(
                OVERLAY_OPTIONS_KEY,
                overlays
                    .iter()
                    .filter(|o| self.overlay_schema.takes_sends(&o.kind_id))
                    .map(|o| ChoiceOption::new(o.id.to_string(), o.display_name.clone())),
            );
            fetch.overlay_kind_by_identity = overlays
                .into_iter()
                .map(|o| (o.id.to_string(), o.kind_id))
                .collect();
        }
    }

    fn add_speech(&self, fetch: &mut SelectOptionsFetch) {
        let Some(speak) = &self.speak else {
            return;
        };
        fetch.put(
            ENGINE_OPTIONS_KEY,
            speak
                .registered_engine_ids()
                .into_iter()
                .map(|id| ChoiceOption::new(id.0.clone(), id.0)),
        );
        let voices = speak.available_voices();
        for voice in voices.iter() {
            fetch
                .options
                .entry(dependent_options_key(
                    VOICE_OPTIONS_PREFIX,
                    &voice.engine_id.0,
                ))
                .or_default()
                .push(ChoiceOption::new(voice.id.0.clone(), voice.name.clone()));
        }
        fetch.options.insert(
            ENGINE_VOICE_OPTIONS_KEY.to_owned(),
            engine_voice_options(&voices),
        );
        fetch.put(
            ALIAS_OPTIONS_KEY,
            alias_choices(speak.resolver_snapshot().aliases()),
        );
    }
}

impl ActionEditor {
    pub(in crate::actions_screen) fn fetch_select_options(&self, cx: &mut Context<Self>) {
        let sources = SelectOptionSources {
            action_repo: Arc::clone(&self.deps.action_repo),
            queue_repo: Arc::clone(&self.deps.queue_repo),
            trigger_instance_repo: Arc::clone(&self.deps.trigger_instance_repo),
            script_repo: Arc::clone(&self.deps.script_repo),
            clip_library: Arc::clone(&self.deps.clip_library),
            globals_repo: Arc::clone(&self.deps.globals_repo),
            overlay_repo: Arc::clone(&self.deps.overlay_repo),
            overlay_schema: Arc::clone(&self.overlay_schema),
            speak: self.deps.speak.clone(),
        };
        let ticket = self.choices.select_options_gen.next();
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            sources.fetch(),
            move |this, fetch, cx| {
                if this.choices.select_options_gen.is_current(ticket) {
                    this.on_select_options_fetched(fetch, cx);
                }
            },
            cx,
        );
    }

    fn on_select_options_fetched(&mut self, fetch: SelectOptionsFetch, cx: &mut Context<Self>) {
        let SelectOptionsFetch {
            mut options,
            failed_keys,
            overlay_kind_by_identity,
            concurrent_queue_ids,
            unavailable_clip_ids,
        } = fetch;
        if let Some(clips) = options.get_mut(CLIP_OPTIONS_KEY) {
            mark_unavailable_clips(
                clips,
                &unavailable_clip_ids,
                &tr!("soundboard_pad_source_missing"),
            );
        }
        if !failed_keys.contains(&OVERLAY_OPTIONS_KEY) {
            self.overlay_schema = Arc::new(
                self.overlay_schema
                    .with_identities(overlay_kind_by_identity),
            );
        }
        if !failed_keys.contains(&QUEUE_OPTIONS_KEY) {
            self.concurrent_queue_ids = concurrent_queue_ids;
        }
        for key in &failed_keys {
            if let Some(previous) = self.choices.select_options.remove(*key) {
                options.insert((*key).to_owned(), previous);
            }
        }
        let failed_anew = !failed_keys.is_empty() && !self.choices.select_options_failed;
        self.choices.select_options_failed = !failed_keys.is_empty();
        if failed_anew {
            cx.push_toast(ToastKind::Error, tr!("action_editor_options_load_failed"));
        }
        self.choices.select_options = options;
        self.choices
            .select_options
            .extend(self.choices.integration_options.clone());
        if let Some(form) = self.modals.sub_form.clone() {
            let schema = Arc::clone(&self.overlay_schema) as Arc<dyn FormSchemaSource>;
            let merged = self.choices.select_options.clone();
            form.update(cx, |form, cx| {
                form.apply_options(&merged, cx);
                form.set_schema(schema, cx);
            });
        }
        cx.notify();
    }
}
