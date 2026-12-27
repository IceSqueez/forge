use std::collections::HashMap;

use forge_speech_types::{
    AliasId, AliasState, AssignmentStrategy, EngineId, IgnoreProfile, LanguageCode,
    SynthesisDefaults, TtsVoice, VoiceAlias, VoiceId,
};
use forge_types::PlatformId;
use sha2::{Digest, Sha256};

use super::alias_key::split_stored;
use super::language::voice_speaks_language;
use crate::SpeakRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceSkip {
    BlockedByAlias,
    NoVoicesAvailable,
    VoiceOverrideNotFound,
}

#[derive(Debug, Clone)]
pub enum ResolveResult {
    Speak {
        voice_id: VoiceId,
        engine_id: EngineId,
        pitch: f32,
        rate: f32,
    },
    Skip {
        reason: VoiceSkip,
    },
}

#[derive(Clone)]
pub struct VoiceAliasResolver {
    aliases: Vec<VoiceAlias>,
    lowered_handles: Vec<(Option<PlatformId>, String)>,
    strategy: AssignmentStrategy,
    profile: IgnoreProfile,
    defaults: SynthesisDefaults,
    engine_defaults: HashMap<EngineId, SynthesisDefaults>,
}

impl VoiceAliasResolver {
    pub fn new(
        aliases: Vec<VoiceAlias>,
        strategy: AssignmentStrategy,
        profile: IgnoreProfile,
        defaults: SynthesisDefaults,
    ) -> Self {
        Self {
            lowered_handles: lowered_handles_of(&aliases),
            aliases,
            strategy,
            profile,
            defaults,
            engine_defaults: HashMap::new(),
        }
    }

    pub fn aliases(&self) -> &[VoiceAlias] {
        &self.aliases
    }

    pub fn set_engine_defaults(&mut self, engine_defaults: HashMap<EngineId, SynthesisDefaults>) {
        self.engine_defaults = engine_defaults;
    }

    pub(crate) fn set_engine_default(&mut self, engine_id: EngineId, defaults: SynthesisDefaults) {
        self.engine_defaults.insert(engine_id, defaults);
    }

    pub fn strategy(&self) -> &AssignmentStrategy {
        &self.strategy
    }

    pub(crate) fn set_strategy(&mut self, strategy: AssignmentStrategy) {
        self.strategy = strategy;
    }

    pub(crate) fn set_alias(&mut self, alias: VoiceAlias) {
        match self
            .aliases
            .iter_mut()
            .find(|existing| existing.alias_key == alias.alias_key)
        {
            Some(existing) => *existing = alias,
            None => self.aliases.push(alias),
        }
        self.lowered_handles = lowered_handles_of(&self.aliases);
    }

    pub(crate) fn replace_aliases(&mut self, aliases: Vec<VoiceAlias>) {
        self.lowered_handles = lowered_handles_of(&aliases);
        self.aliases = aliases;
    }

    pub(crate) fn remove_alias(&mut self, id: &AliasId) {
        self.aliases.retain(|alias| &alias.id != id);
        self.lowered_handles = lowered_handles_of(&self.aliases);
    }

    pub(crate) fn switch_alias(&mut self, key: &str, engine_id: EngineId, voice_id: VoiceId) {
        let lowered = key.to_lowercase();
        let (_, lowered_handle) = split_stored(&lowered);
        let target = self
            .aliases
            .iter()
            .position(|alias| alias.alias_key == key)
            .or_else(|| {
                [lowered.as_str(), lowered_handle]
                    .into_iter()
                    .find_map(|candidate| {
                        self.aliases
                            .iter()
                            .position(|alias| alias.alias_key.to_lowercase() == candidate)
                    })
            });
        if let Some(existing) = target.map(|index| &mut self.aliases[index]) {
            existing.engine_id = engine_id;
            existing.voice_id = voice_id;
            existing.state = AliasState::Active;
        }
    }

    fn defaults_for(&self, engine_id: &EngineId) -> SynthesisDefaults {
        self.engine_defaults
            .get(engine_id)
            .copied()
            .unwrap_or(self.defaults)
    }

    pub(crate) fn active_alias_engine(
        &self,
        viewer_id: &str,
        viewer_name: &str,
    ) -> Option<&EngineId> {
        self.alias_for(viewer_id, viewer_name)
            .filter(|alias| alias.state == AliasState::Active)
            .map(|alias| &alias.engine_id)
    }

    pub(crate) fn resolve(
        &self,
        request: &SpeakRequest,
        language: Option<LanguageCode>,
        catalog: &[TtsVoice],
    ) -> ResolveResult {
        if let Some(voice_id) = &request.voice_override {
            return self.overridden_voice(voice_id, request.engine_override.as_ref(), catalog);
        }

        if let Some(alias) = self.alias_for(&request.viewer_id, &request.viewer_name) {
            return match alias.state {
                AliasState::Blocked => ResolveResult::Skip {
                    reason: VoiceSkip::BlockedByAlias,
                },
                AliasState::Active => self.speak(
                    alias.voice_id.clone(),
                    alias.engine_id.clone(),
                    alias.pitch_semitones,
                    alias.rate_multiplier,
                ),
            };
        }

        match &self.strategy {
            AssignmentStrategy::Single {
                voice_id,
                engine_id,
            } => self.speak(voice_id.clone(), engine_id.clone(), None, None),
            AssignmentStrategy::DeterministicByName => {
                let pool = scoped_pool(catalog, language, request.engine_override.as_ref());
                self.pick_from_pool(&pool, || stable_name_hash(&request.viewer_name))
            }
            AssignmentStrategy::Random => {
                let pool = scoped_pool(catalog, language, request.engine_override.as_ref());
                self.pick_from_pool(&pool, rand::random::<u64>)
            }
        }
    }

    fn overridden_voice(
        &self,
        voice_id: &VoiceId,
        engine_override: Option<&EngineId>,
        catalog: &[TtsVoice],
    ) -> ResolveResult {
        let engine_id = engine_override.cloned().or_else(|| {
            catalog
                .iter()
                .find(|voice| &voice.id == voice_id)
                .map(|voice| voice.engine_id.clone())
        });
        match engine_id {
            Some(engine_id) => self.speak(voice_id.clone(), engine_id, None, None),
            None => ResolveResult::Skip {
                reason: VoiceSkip::VoiceOverrideNotFound,
            },
        }
    }

    fn pick_from_pool(&self, pool: &[&TtsVoice], draw: impl FnOnce() -> u64) -> ResolveResult {
        let mut eligible: Vec<(usize, &TtsVoice)> = pool
            .iter()
            .copied()
            .filter(|voice| self.profile.is_eligible(voice))
            .enumerate()
            .collect();
        if eligible.is_empty() {
            return ResolveResult::Skip {
                reason: VoiceSkip::NoVoicesAvailable,
            };
        }

        let position = (draw() as usize) % eligible.len();
        let (_, (_, voice), _) = eligible
            .select_nth_unstable_by(position, |a, b| a.1.id.0.cmp(&b.1.id.0).then(a.0.cmp(&b.0)));
        self.speak(voice.id.clone(), voice.engine_id.clone(), None, None)
    }

    fn speak(
        &self,
        voice_id: VoiceId,
        engine_id: EngineId,
        pitch: Option<f32>,
        rate: Option<f32>,
    ) -> ResolveResult {
        let engine_defaults = self.defaults_for(&engine_id);
        ResolveResult::Speak {
            voice_id,
            engine_id,
            pitch: pitch.unwrap_or(engine_defaults.pitch_semitones),
            rate: rate.unwrap_or(engine_defaults.rate_multiplier),
        }
    }

    fn alias_for(&self, viewer_id: &str, viewer_name: &str) -> Option<&VoiceAlias> {
        let lowered_name = viewer_name.to_lowercase();
        let (viewer_platform, _) = split_stored(viewer_id);
        let named_on = |platform: Option<PlatformId>| {
            self.lowered_handles
                .iter()
                .position(|(alias_platform, handle)| {
                    *alias_platform == platform && *handle == lowered_name
                })
                .map(|index| &self.aliases[index])
        };
        self.aliases
            .iter()
            .find(|alias| alias.alias_key == viewer_id)
            .or_else(|| viewer_platform.and_then(|platform| named_on(Some(platform))))
            .or_else(|| named_on(None))
    }
}

fn lowered_handles_of(aliases: &[VoiceAlias]) -> Vec<(Option<PlatformId>, String)> {
    aliases
        .iter()
        .map(|alias| {
            let (platform, handle) = split_stored(&alias.alias_key);
            (platform, handle.to_lowercase())
        })
        .collect()
}

fn scoped_pool<'a>(
    catalog: &'a [TtsVoice],
    language: Option<LanguageCode>,
    engine_override: Option<&EngineId>,
) -> Vec<&'a TtsVoice> {
    let in_language: Vec<&TtsVoice> = language
        .map(|code| {
            catalog
                .iter()
                .filter(|voice| voice_speaks_language(voice, code))
                .collect()
        })
        .unwrap_or_default();
    let candidates: Vec<&TtsVoice> = if in_language.is_empty() {
        catalog.iter().collect()
    } else {
        in_language
    };

    let Some(engine_id) = engine_override else {
        return candidates;
    };
    let on_engine: Vec<&TtsVoice> = candidates
        .into_iter()
        .filter(|voice| &voice.engine_id == engine_id)
        .collect();
    if on_engine.is_empty() {
        catalog
            .iter()
            .filter(|voice| &voice.engine_id == engine_id)
            .collect()
    } else {
        on_engine
    }
}

fn stable_name_hash(viewer_name: &str) -> u64 {
    let digest = Sha256::digest(viewer_name.as_bytes());
    let mut prefix = [0u8; size_of::<u64>()];
    prefix.copy_from_slice(&digest[..size_of::<u64>()]);
    u64::from_le_bytes(prefix)
}

#[cfg(test)]
mod tests {
    use forge_speech_types::VoiceGender;
    use rstest::rstest;

    use super::*;
    use crate::{Priority, RequestId};

    fn voice(id: &str, engine: &str, locale: &str) -> TtsVoice {
        TtsVoice {
            id: VoiceId(id.into()),
            name: id.into(),
            locale: locale.into(),
            gender: VoiceGender::Neutral,
            engine_id: EngineId(engine.into()),
            is_neural: false,
            sample_rate_hint: 22_050,
        }
    }

    fn piper_voices(ids: &[&str]) -> Vec<TtsVoice> {
        ids.iter().map(|id| voice(id, "piper", "en-US")).collect()
    }

    fn bilingual_catalog() -> Vec<TtsVoice> {
        vec![
            voice("alpha-en", "alpha", "en-US"),
            voice("alpha-uk", "alpha", "uk-UA"),
            voice("beta-uk", "beta", "uk_UA"),
        ]
    }

    fn request(viewer_id: &str, viewer_name: &str) -> SpeakRequest {
        SpeakRequest {
            request_id: RequestId::new(),
            viewer_id: viewer_id.into(),
            viewer_name: viewer_name.into(),
            text: "hello".into(),
            priority: Priority::Normal,
            engine_override: None,
            voice_override: None,
            source_event_id: None,
            is_reward: false,
            target: None,
            message_emotes: Default::default(),
        }
    }

    fn alias(key: &str, voice: &str, state: AliasState) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::generate(),
            alias_key: key.into(),
            viewer_name: key.into(),
            engine_id: EngineId("piper".into()),
            voice_id: VoiceId(voice.into()),
            pitch_semitones: None,
            rate_multiplier: None,
            state,
        }
    }

    fn active(key: &str, voice: &str) -> VoiceAlias {
        alias(key, voice, AliasState::Active)
    }

    fn single(voice: &str) -> AssignmentStrategy {
        AssignmentStrategy::Single {
            voice_id: VoiceId(voice.into()),
            engine_id: EngineId("piper".into()),
        }
    }

    fn resolver_with(
        aliases: Vec<VoiceAlias>,
        strategy: AssignmentStrategy,
        profile: IgnoreProfile,
    ) -> VoiceAliasResolver {
        VoiceAliasResolver::new(aliases, strategy, profile, SynthesisDefaults::default())
    }

    fn deterministic() -> VoiceAliasResolver {
        resolver_with(
            vec![],
            AssignmentStrategy::DeterministicByName,
            IgnoreProfile::default(),
        )
    }

    fn excluding_voice(id: &str) -> IgnoreProfile {
        IgnoreProfile {
            excluded_voice_ids: vec![VoiceId(id.into())],
            excluded_locales: vec![],
        }
    }

    fn language(code: &str) -> LanguageCode {
        LanguageCode::from_locale(code).unwrap()
    }

    fn outcome(result: ResolveResult) -> Result<String, VoiceSkip> {
        match result {
            ResolveResult::Speak { voice_id, .. } => Ok(voice_id.0),
            ResolveResult::Skip { reason } => Err(reason),
        }
    }

    fn spoken(result: ResolveResult) -> String {
        outcome(result).unwrap_or_else(|reason| panic!("expected Speak, skipped: {reason:?}"))
    }

    fn voice_for(aliases: Vec<VoiceAlias>, viewer_id: &str, viewer_name: &str) -> String {
        let resolver = resolver_with(aliases, single("default-voice"), IgnoreProfile::default());
        spoken(resolver.resolve(&request(viewer_id, viewer_name), None, &[]))
    }

    fn pitch_and_rate(result: ResolveResult) -> (f32, f32) {
        match result {
            ResolveResult::Speak { pitch, rate, .. } => (pitch, rate),
            ResolveResult::Skip { reason } => panic!("expected Speak, skipped: {reason:?}"),
        }
    }

    fn pooled(name: &str) -> AssignmentStrategy {
        match name {
            "random" => AssignmentStrategy::Random,
            _ => AssignmentStrategy::DeterministicByName,
        }
    }

    mod strategy {
        use super::*;

        #[rstest]
        #[case::deterministic("deterministic")]
        #[case::random("random")]
        fn pooled_skips_with_no_voices_when_catalog_is_empty(#[case] strategy: &str) {
            let resolver = resolver_with(vec![], pooled(strategy), IgnoreProfile::default());

            assert_eq!(
                outcome(resolver.resolve(&request("uid", "anyone"), None, &[])),
                Err(VoiceSkip::NoVoicesAvailable)
            );
        }

        #[test]
        fn single_speaks_its_voice_when_catalog_is_empty() {
            let resolver = resolver_with(vec![], single("only-voice"), IgnoreProfile::default());

            assert_eq!(
                outcome(resolver.resolve(&request("uid", "anyone"), None, &[])),
                Ok("only-voice".to_owned())
            );
        }

        #[test]
        fn single_speaks_its_voice_when_ignore_profile_excludes_it() {
            let resolver =
                resolver_with(vec![], single("only-voice"), excluding_voice("only-voice"));

            assert_eq!(
                outcome(resolver.resolve(
                    &request("uid", "anyone"),
                    None,
                    &piper_voices(&["only-voice"])
                )),
                Ok("only-voice".to_owned())
            );
        }

        #[rstest]
        #[case::engine_with_defaults("alpha", (4.0, 0.5))]
        #[case::engine_without_defaults("beta", (1.0, 1.25))]
        fn voice_pitch_and_rate_fall_back_from_engine_to_global_defaults(
            #[case] engine: &str,
            #[case] expected: (f32, f32),
        ) {
            let mut resolver = VoiceAliasResolver::new(
                vec![],
                AssignmentStrategy::DeterministicByName,
                IgnoreProfile::default(),
                SynthesisDefaults {
                    pitch_semitones: 1.0,
                    rate_multiplier: 1.25,
                },
            );
            resolver.set_engine_defaults(HashMap::from([(
                EngineId("alpha".into()),
                SynthesisDefaults {
                    pitch_semitones: 4.0,
                    rate_multiplier: 0.5,
                },
            )]));

            assert_eq!(
                pitch_and_rate(resolver.resolve(
                    &request("uid", "nova"),
                    None,
                    &[voice("v", engine, "en-US")]
                )),
                expected
            );
        }

        #[rstest]
        #[case::alice("alice", "voice-4")]
        #[case::bob("bob", "voice-6")]
        #[case::cyrillic("Зірка", "voice-1")]
        fn deterministic_pins_same_voice_for_name_across_processes(
            #[case] viewer_name: &str,
            #[case] expected: &str,
        ) {
            let catalog: Vec<TtsVoice> = (0..7)
                .map(|i| voice(&format!("voice-{i}"), "piper", "en-US"))
                .collect();

            assert_eq!(
                spoken(deterministic().resolve(&request("same-uid", viewer_name), None, &catalog)),
                expected
            );
        }

        #[rstest]
        fn deterministic_ignores_catalog_order(#[values(1, 2, 3, 4, 5, 6)] rotation: usize) {
            let sorted: Vec<TtsVoice> = (0..7)
                .map(|i| voice(&format!("voice-{i}"), "piper", "en-US"))
                .collect();
            let resolver = deterministic();
            let req = request("uid-x", "constname");
            let expected = spoken(resolver.resolve(&req, None, &sorted));
            let mut shuffled = sorted.clone();
            shuffled.rotate_left(rotation);
            shuffled.swap(0, rotation);

            assert_eq!(spoken(resolver.resolve(&req, None, &shuffled)), expected);
        }
    }

    mod ignore_profile {
        use super::*;

        #[rstest]
        #[case::deterministic("deterministic")]
        #[case::random("random")]
        fn pooled_strategy_never_picks_excluded_voice(#[case] strategy: &str) {
            let catalog = piper_voices(&["excluded", "valid-1", "valid-2"]);
            let resolver = resolver_with(vec![], pooled(strategy), excluding_voice("excluded"));
            for i in 0..100 {
                let voice = spoken(resolver.resolve(
                    &request(&format!("uid-{i}"), &format!("viewer{i}")),
                    None,
                    &catalog,
                ));

                assert_ne!(voice, "excluded", "viewer{i}");
            }
        }

        #[test]
        fn skips_with_no_voices_when_every_pool_voice_is_excluded() {
            let resolver = resolver_with(
                vec![],
                AssignmentStrategy::DeterministicByName,
                excluding_voice("only-voice"),
            );

            assert_eq!(
                outcome(resolver.resolve(
                    &request("uid-y", "viewer"),
                    None,
                    &piper_voices(&["only-voice"])
                )),
                Err(VoiceSkip::NoVoicesAvailable)
            );
        }
    }

    mod alias {
        use super::*;

        #[test]
        fn blocked_alias_skips_its_viewer_when_catalog_is_populated() {
            let resolver = resolver_with(
                vec![alias("blocked-uid", "some-voice", AliasState::Blocked)],
                AssignmentStrategy::DeterministicByName,
                IgnoreProfile::default(),
            );

            assert_eq!(
                outcome(resolver.resolve(
                    &request("blocked-uid", "BlockedViewer"),
                    None,
                    &piper_voices(&["voice-a", "voice-b"])
                )),
                Err(VoiceSkip::BlockedByAlias)
            );
        }

        #[rstest]
        #[case::other_name("other-uid", "OtherViewer")]
        #[case::blocked_name_under_other_key("other-uid", "BlockedViewer")]
        fn blocked_alias_leaves_viewer_with_other_key_speaking(
            #[case] viewer_id: &str,
            #[case] name: &str,
        ) {
            let mut blocked = alias("blocked-uid", "some-voice", AliasState::Blocked);
            blocked.viewer_name = "BlockedViewer".into();
            let resolver = resolver_with(
                vec![blocked],
                AssignmentStrategy::DeterministicByName,
                IgnoreProfile::default(),
            );

            assert_eq!(
                outcome(resolver.resolve(
                    &request(viewer_id, name),
                    None,
                    &piper_voices(&["voice-a"])
                )),
                Ok("voice-a".to_owned())
            );
        }

        fn pinned_resolver() -> VoiceAliasResolver {
            let mut pinned = active("pinned_user", "pinned-voice");
            pinned.pitch_semitones = Some(2.0);
            pinned.rate_multiplier = Some(1.5);
            resolver_with(
                vec![pinned],
                AssignmentStrategy::Random,
                IgnoreProfile::default(),
            )
        }

        #[test]
        fn active_alias_outranks_strategy() {
            assert_eq!(
                spoken(pinned_resolver().resolve(
                    &request("pinned_user", "PinnedUser"),
                    None,
                    &piper_voices(&["other-voice"]),
                )),
                "pinned-voice"
            );
        }

        #[test]
        fn active_alias_carries_its_pitch_and_rate() {
            assert_eq!(
                pitch_and_rate(pinned_resolver().resolve(
                    &request("pinned_user", "PinnedUser"),
                    None,
                    &piper_voices(&["other-voice"]),
                )),
                (2.0, 1.5)
            );
        }

        #[test]
        fn alias_without_pitch_or_rate_takes_its_engine_defaults() {
            let mut resolver = resolver_with(
                vec![active("nova", "pinned-voice")],
                AssignmentStrategy::DeterministicByName,
                IgnoreProfile::default(),
            );
            resolver.set_engine_default(
                EngineId("piper".into()),
                SynthesisDefaults {
                    pitch_semitones: -3.0,
                    rate_multiplier: 0.75,
                },
            );

            assert_eq!(
                pitch_and_rate(resolver.resolve(&request("nova", "nova"), None, &[])),
                (-3.0, 0.75)
            );
        }

        #[test]
        fn exact_viewer_id_key_wins_over_name_key() {
            let voice = voice_for(
                vec![
                    active("aurora", "name-voice"),
                    active("twitch:77", "id-voice"),
                ],
                "twitch:77",
                "Aurora",
            );

            assert_eq!(voice, "id-voice");
        }

        #[rstest]
        #[case::lower_viewer("NovaFox", "novafox")]
        #[case::upper_viewer("novafox", "NOVAFOX")]
        #[case::cyrillic("Зірка", "зІРКА")]
        fn display_name_key_matches_ignoring_case(#[case] key: &str, #[case] name: &str) {
            let voice = voice_for(vec![active(key, "alias-voice")], "kick:9", name);

            assert_eq!(voice, "alias-voice");
        }

        #[rstest]
        #[case::name_with_suffix("twitch:2", "aurora2")]
        #[case::name_prefix("twitch:2", "auror")]
        #[case::empty_name("twitch:2", "")]
        #[case::system_viewer("system", "Forge")]
        fn unmatched_viewer_gets_strategy_voice(#[case] viewer_id: &str, #[case] name: &str) {
            let voice = voice_for(vec![active("aurora", "alias-voice")], viewer_id, name);

            assert_eq!(voice, "default-voice");
        }

        #[rstest]
        #[case::scoped_on_platform("twitch:Alice", "twitch:1", "alice", "alias-voice")]
        #[case::scoped_on_platform_any_case("twitch:Alice", "twitch:1", "ALICE", "alias-voice")]
        #[case::scoped_on_kick("twitch:Alice", "kick:1", "alice", "default-voice")]
        #[case::scoped_on_youtube("twitch:Alice", "youtube:1", "alice", "default-voice")]
        #[case::scoped_on_unscoped_id("twitch:Alice", "1", "alice", "default-voice")]
        #[case::bare_on_kick("Alice", "kick:1", "alice", "alias-voice")]
        #[case::bare_on_youtube("Alice", "youtube:1", "alice", "alias-voice")]
        #[case::bare_on_unscoped_id("Alice", "1", "alice", "alias-voice")]
        fn platform_scoped_key_applies_only_on_its_platform(
            #[case] key: &str,
            #[case] viewer_id: &str,
            #[case] name: &str,
            #[case] expected: &str,
        ) {
            let voice = voice_for(vec![active(key, "alias-voice")], viewer_id, name);

            assert_eq!(voice, expected);
        }

        #[rstest]
        #[case::unknown_platform_any_case(
            "discord:Alice",
            "twitch:1",
            "DISCORD:alice",
            "alias-voice"
        )]
        #[case::unknown_platform_on_kick("discord:Alice", "kick:1", "discord:alice", "alias-voice")]
        #[case::unknown_platform_handle_only("discord:Alice", "twitch:1", "alice", "default-voice")]
        #[case::capitalized_platform("Twitch:Alice", "twitch:1", "twitch:alice", "alias-voice")]
        #[case::capitalized_platform_handle_only(
            "Twitch:Alice",
            "twitch:1",
            "alice",
            "default-voice"
        )]
        #[case::colon_in_name("Mr: X", "youtube:1", "mr: x", "alias-voice")]
        #[case::colon_in_name_handle_only("Mr: X", "youtube:1", " x", "default-voice")]
        fn unknown_prefix_key_matches_whole_key_as_bare_name_ignoring_case(
            #[case] key: &str,
            #[case] viewer_id: &str,
            #[case] name: &str,
            #[case] expected: &str,
        ) {
            let voice = voice_for(vec![active(key, "alias-voice")], viewer_id, name);

            assert_eq!(voice, expected);
        }

        #[rstest]
        #[case::own_platform("twitch:1", "scoped-voice")]
        #[case::other_platform("kick:1", "bare-voice")]
        #[case::unscoped_id("1", "bare-voice")]
        fn scoped_key_outranks_bare_key_on_its_platform(
            #[case] viewer_id: &str,
            #[case] expected: &str,
            #[values(true, false)] scoped_first: bool,
        ) {
            let mut aliases = vec![
                active("Alice", "bare-voice"),
                active("twitch:Alice", "scoped-voice"),
            ];
            if scoped_first {
                aliases.reverse();
            }

            assert_eq!(voice_for(aliases, viewer_id, "alice"), expected);
        }

        #[test]
        fn exact_viewer_id_key_outranks_platform_scoped_name_key() {
            let voice = voice_for(
                vec![
                    active("twitch:Alice", "scoped-voice"),
                    active("twitch:1", "id-voice"),
                ],
                "twitch:1",
                "alice",
            );

            assert_eq!(voice, "id-voice");
        }
    }

    mod voice_override {
        use super::*;

        fn overriding(voice: &str) -> SpeakRequest {
            let mut req = request("nova", "nova");
            req.voice_override = Some(VoiceId(voice.into()));
            req
        }

        #[test]
        fn takes_its_engine_from_catalog() {
            let resolved =
                match deterministic().resolve(&overriding("beta-uk"), None, &bilingual_catalog()) {
                    ResolveResult::Speak {
                        voice_id,
                        engine_id,
                        ..
                    } => Some((voice_id.0, engine_id.0)),
                    ResolveResult::Skip { .. } => None,
                };

            assert_eq!(resolved, Some(("beta-uk".to_owned(), "beta".to_owned())));
        }

        #[test]
        fn skips_when_voice_is_absent_from_catalog() {
            assert_eq!(
                outcome(deterministic().resolve(&overriding("ghost"), None, &bilingual_catalog())),
                Err(VoiceSkip::VoiceOverrideNotFound)
            );
        }

        #[test]
        fn outranks_detected_language() {
            assert_eq!(
                spoken(deterministic().resolve(
                    &overriding("alpha-en"),
                    Some(language("uk")),
                    &bilingual_catalog()
                )),
                "alpha-en"
            );
        }
    }

    mod detected_language {
        use super::*;

        #[rstest]
        #[case::ukrainian("zoryana", "uk", "-uk")]
        #[case::english("nova", "en", "-en")]
        fn narrows_resolution_to_voices_speaking_it(
            #[case] viewer: &str,
            #[case] code: &str,
            #[case] suffix: &str,
        ) {
            let voice = spoken(deterministic().resolve(
                &request(viewer, viewer),
                Some(language(code)),
                &bilingual_catalog(),
            ));

            assert!(voice.ends_with(suffix), "{viewer} in {code} got {voice}");
        }

        #[test]
        fn falls_back_to_full_catalog_when_no_voice_speaks_it() {
            let catalog = vec![voice("alpha-en", "alpha", "en-US")];

            assert_eq!(
                spoken(deterministic().resolve(
                    &request("nova", "nova"),
                    Some(language("uk")),
                    &catalog
                )),
                "alpha-en"
            );
        }

        #[test]
        fn yields_to_explicit_alias() {
            let resolver = resolver_with(
                vec![active("nova", "alpha-en")],
                AssignmentStrategy::DeterministicByName,
                IgnoreProfile::default(),
            );

            assert_eq!(
                spoken(resolver.resolve(
                    &request("nova", "nova"),
                    Some(language("uk")),
                    &bilingual_catalog()
                )),
                "alpha-en"
            );
        }
    }

    mod engine_override {
        use super::*;

        fn on_engine(viewer: &str, engine: &str) -> SpeakRequest {
            let mut req = request(viewer, viewer);
            req.engine_override = Some(EngineId(engine.into()));
            req
        }

        #[test]
        fn intersects_with_detected_language() {
            assert_eq!(
                spoken(deterministic().resolve(
                    &on_engine("mira", "alpha"),
                    Some(language("uk")),
                    &bilingual_catalog()
                )),
                "alpha-uk"
            );
        }

        #[test]
        fn falls_back_to_engine_alone_when_intersection_with_language_is_empty() {
            assert_eq!(
                spoken(deterministic().resolve(
                    &on_engine("nova", "beta"),
                    Some(language("en")),
                    &bilingual_catalog()
                )),
                "beta-uk"
            );
        }

        #[test]
        fn skips_with_no_voices_when_engine_has_none() {
            assert_eq!(
                outcome(deterministic().resolve(
                    &on_engine("nova", "gamma"),
                    None,
                    &bilingual_catalog()
                )),
                Err(VoiceSkip::NoVoicesAvailable)
            );
        }
    }

    mod alias_changes {
        use super::*;

        type Mutation = fn(&mut VoiceAliasResolver, &AliasId);

        #[rstest]
        #[case::initial(|_: &mut VoiceAliasResolver, _: &AliasId| {}, "twitch:1", "KITCAT", "second-voice")]
        #[case::set_adds_handle(
            |r: &mut VoiceAliasResolver, _: &AliasId| r.set_alias(active("Zirka", "added-voice")),
            "kick:2",
            "ZIRKA",
            "added-voice",
        )]
        #[case::remove_drops_handle(
            |r: &mut VoiceAliasResolver, first: &AliasId| r.remove_alias(first),
            "kick:3",
            "novafox",
            "default-voice",
        )]
        #[case::remove_keeps_other_handles(
            |r: &mut VoiceAliasResolver, first: &AliasId| r.remove_alias(first),
            "twitch:1",
            "kitcat",
            "second-voice",
        )]
        #[case::set_replaces_same_key(
            |r: &mut VoiceAliasResolver, _: &AliasId| r.set_alias(active("twitch:KitCat", "replaced-voice")),
            "twitch:1",
            "kitcat",
            "replaced-voice",
        )]
        #[case::replace_all_drops_old_handles(
            |r: &mut VoiceAliasResolver, _: &AliasId| r.replace_aliases(vec![active("Aurora", "swapped-voice")]),
            "twitch:1",
            "kitcat",
            "default-voice",
        )]
        #[case::replace_all_adds_new_handles(
            |r: &mut VoiceAliasResolver, _: &AliasId| r.replace_aliases(vec![active("Aurora", "swapped-voice")]),
            "kick:4",
            "AURORA",
            "swapped-voice",
        )]
        fn lowered_handles_follow_change(
            #[case] change: Mutation,
            #[case] viewer_id: &str,
            #[case] name: &str,
            #[case] expected: &str,
        ) {
            let first = active("NovaFox", "first-voice");
            let mut resolver = resolver_with(
                vec![first.clone(), active("twitch:KitCat", "second-voice")],
                single("default-voice"),
                IgnoreProfile::default(),
            );

            change(&mut resolver, &first.id);

            assert_eq!(
                spoken(resolver.resolve(&request(viewer_id, name), None, &[])),
                expected
            );
        }
    }

    mod active_alias_engine {
        use super::*;

        #[rstest]
        #[case::exact_viewer_id("twitch:123", "anyone", Some("piper"))]
        #[case::scoped_name("twitch:555", "Alice", Some("elevenlabs"))]
        #[case::scoped_name_on_other_platform("youtube:555", "Alice", None)]
        #[case::bare_name_any_case("kick:9", "DAVE", Some("azure"))]
        #[case::bare_key_as_viewer_id("dave", "someone-else", Some("azure"))]
        #[case::blocked_alias("twitch:bob", "bob", None)]
        #[case::no_alias("twitch:777", "nobody", None)]
        #[case::empty_viewer("", "", None)]
        fn follows_active_alias_lookup(
            #[case] viewer_id: &str,
            #[case] viewer_name: &str,
            #[case] expected: Option<&str>,
        ) {
            let engine_alias = |key: &str, engine: &str, state: AliasState| VoiceAlias {
                engine_id: EngineId(engine.into()),
                ..alias(key, "v", state)
            };
            let resolver = resolver_with(
                vec![
                    engine_alias("twitch:123", "piper", AliasState::Active),
                    engine_alias("twitch:alice", "elevenlabs", AliasState::Active),
                    engine_alias("dave", "azure", AliasState::Active),
                    engine_alias("twitch:bob", "openai", AliasState::Blocked),
                ],
                AssignmentStrategy::DeterministicByName,
                IgnoreProfile::default(),
            );

            assert_eq!(
                resolver
                    .active_alias_engine(viewer_id, viewer_name)
                    .map(|engine| engine.0.as_str()),
                expected
            );
        }
    }

    #[test]
    fn switch_alias_with_unknown_prefix_does_not_fall_back_to_bare_handle() {
        let mut resolver = resolver_with(
            vec![active("Alice", "old-voice")],
            single("default-voice"),
            IgnoreProfile::default(),
        );

        resolver.switch_alias(
            "discord:Alice",
            EngineId("piper".into()),
            VoiceId("new-voice".into()),
        );

        assert_eq!(resolver.aliases()[0].voice_id.0, "old-voice");
    }
}
