use std::sync::Mutex;

use forge_storage::StorageError;
use forge_tts_pipeline::{EmoteTreatment, PipelineConfig};
use gpui::{TestAppContext, px};

use super::add_filter_modal::ReplaceKind;
use super::filter_edits::{set_emote_to_word, set_strip_twitch_emotes};
use super::filter_options::{
    ModalStage, OutputOpt, OutputPreset, SkipPreset, SkipRule, parse_max_duration,
};
use super::preview::MarkTint;
use super::preview::SPOKEN_QUOTE;
use super::stage_cards::replacement_meta;
use super::*;
use crate::test_support::{install_presentation, press_undo, pump, runtime};
use forge_components::{ToastKind, Toasts};
use forge_speak_queue::{ReplacementSource, configured_skip_prefix};
use forge_storage::{BlocklistMode, FilterRuleKind, SkipRegex};
use forge_tts_pipeline::{AppliedReplacement, PipelineResult, ReplacementOrigin};
use rstest::rstest;
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
enum LoadFault {
    Unreachable,
    UndecodableRuleRow,
    SettingsUnreadable,
}

const STORE_UNREACHABLE: &str = "filters store unreachable";
const STORE_READ_ONLY: &str = "filters store is read-only";

impl LoadFault {
    fn error(self) -> StorageError {
        match self {
            LoadFault::Unreachable | LoadFault::SettingsUnreadable => StorageError::Connection {
                reason: STORE_UNREACHABLE.to_owned(),
            },
            LoadFault::UndecodableRuleRow => StorageError::Serialization(
                serde_json::from_str::<FilterRuleKind>(r#"{"kind":"vanished"}"#).unwrap_err(),
            ),
        }
    }
}

#[derive(Default)]
struct RecordingFilters {
    stored_rules: Mutex<Vec<FilterRule>>,
    replaced: Mutex<Vec<Vec<FilterRule>>>,
    saved: Mutex<Vec<TtsPipelineSettings>>,
    load_fault: Mutex<Option<LoadFault>>,
    load_gate: Mutex<Option<Arc<tokio::sync::Notify>>>,
    write_fails: std::sync::atomic::AtomicBool,
    loads: std::sync::atomic::AtomicUsize,
}

impl RecordingFilters {
    fn storing(rules: Vec<FilterRule>) -> Arc<Self> {
        Arc::new(Self {
            stored_rules: Mutex::new(rules),
            ..Self::default()
        })
    }

    fn failing_loads(self: Arc<Self>, fault: LoadFault) -> Arc<Self> {
        *self.load_fault.lock().unwrap() = Some(fault);
        self
    }

    fn heal(&self) {
        *self.load_fault.lock().unwrap() = None;
    }

    fn writes(&self) -> usize {
        self.replaced.lock().unwrap().len() + self.saved.lock().unwrap().len()
    }

    fn loads(&self) -> usize {
        self.loads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl TtsFiltersRepo for RecordingFilters {
    async fn list_rules(&self) -> Result<Vec<FilterRule>, StorageError> {
        self.loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let gate = self.load_gate.lock().unwrap().take();
        if let Some(gate) = gate {
            gate.notified().await;
        }
        let fault = *self.load_fault.lock().unwrap();
        match fault {
            Some(LoadFault::Unreachable | LoadFault::UndecodableRuleRow) => {
                Err(fault.unwrap().error())
            }
            _ => Ok(self.stored_rules.lock().unwrap().clone()),
        }
    }

    async fn replace_rules(&self, rules: &[FilterRule]) -> Result<(), StorageError> {
        if self.write_fails.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(StorageError::Connection {
                reason: STORE_READ_ONLY.to_owned(),
            });
        }
        self.replaced.lock().unwrap().push(rules.to_vec());
        *self.stored_rules.lock().unwrap() = rules.to_vec();
        Ok(())
    }

    async fn get_pipeline_settings(&self) -> Result<TtsPipelineSettings, StorageError> {
        let fault = *self.load_fault.lock().unwrap();
        match fault {
            Some(LoadFault::SettingsUnreadable) => Err(LoadFault::SettingsUnreadable.error()),
            _ => Ok(TtsPipelineSettings::default()),
        }
    }

    async fn set_pipeline_settings(
        &self,
        settings: &TtsPipelineSettings,
    ) -> Result<(), StorageError> {
        self.saved.lock().unwrap().push(settings.clone());
        Ok(())
    }
}

fn initial_config() -> PipelineConfigHandle {
    PipelineConfigHandle::new(
        forge_speak_queue::build_config(&[], &TtsPipelineSettings::default())
            .dropping_invalid()
            .0,
    )
}

fn filters_view(cx: &mut TestAppContext) -> Entity<TtsFiltersView> {
    install_presentation(cx);
    let rt = runtime();
    let view = cx.update(|cx| {
        cx.new(|cx| {
            TtsFiltersView::new(
                Arc::new(RecordingFilters::default()),
                None,
                Shared::new(Vec::new()),
                None,
                rt.handle().clone(),
                cx,
            )
        })
    });
    pump(&rt);
    cx.run_until_parked();
    view
}

fn view_over(
    repo: &Arc<RecordingFilters>,
    rt: &tokio::runtime::Runtime,
    cx: &mut TestAppContext,
) -> Entity<TtsFiltersView> {
    let repo = Arc::clone(repo);
    let view = cx.update(|cx| {
        cx.new(|cx| {
            TtsFiltersView::new(
                repo,
                None,
                Shared::new(Vec::new()),
                None,
                rt.handle().clone(),
                cx,
            )
        })
    });
    settle(rt, cx);
    view
}

fn settle(rt: &tokio::runtime::Runtime, cx: &mut TestAppContext) {
    crate::test_support::settle_runtime_work(cx, rt);
}

fn stored_rules() -> Vec<FilterRule> {
    let mut rules = vec![
        filter_row(true, blocked(&["gtfo"])),
        filter_row(true, literal("thanks", "дякую")),
    ];
    for (position, (rule, id)) in rules.iter_mut().zip(["block", "thanks"]).enumerate() {
        rule.id = id.to_owned();
        rule.position = position as u32;
    }
    rules
}

type Edit = fn(&mut TtsFiltersView, &mut Context<TtsFiltersView>);

#[derive(Clone, Copy, Debug)]
enum EditPath {
    ToggleSkipRule,
    ToggleOutput,
    RemoveSkipRegex,
    SwitchBlocklistMode,
    RemoveBlockedWord,
    ToggleRule,
    DeleteRule,
    AddSkipPreset,
    AddOutputPreset,
    AddBlockedWords,
    AddReplacement,
}

impl EditPath {
    fn run(self, v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        match self {
            EditPath::ToggleSkipRule => v.toggle_skip(SkipRule::ContainsUrl, cx),
            EditPath::ToggleOutput => v.toggle_output(OutputOpt::ReadName, cx),
            EditPath::RemoveSkipRegex => v.remove_skip_regex(0, cx),
            EditPath::SwitchBlocklistMode => v.set_blocklist_mode(BlocklistMode::Suppress, cx),
            EditPath::RemoveBlockedWord => v.remove_blocklist_word(0, 0, cx),
            EditPath::ToggleRule => v.toggle_rule(0, cx),
            EditPath::DeleteRule => v.delete_rule(0, cx),
            EditPath::AddSkipPreset => {
                v.apply_skip_preset(SkipPreset::Url, String::new(), cx);
            }
            EditPath::AddOutputPreset => {
                v.apply_output_preset(OutputPreset::Name, "", cx);
            }
            EditPath::AddBlockedWords => {
                v.apply_blocklist_words(vec!["nope".to_owned()], BlocklistMode::Censor, cx);
            }
            EditPath::AddReplacement => {
                v.apply_replacement(
                    ReplaceKind::Text,
                    "gg".to_owned(),
                    "good game".to_owned(),
                    false,
                    cx,
                );
            }
        }
    }
}

fn filter_row(enabled: bool, kind: FilterRuleKind) -> FilterRule {
    FilterRule {
        id: String::new(),
        name: String::new(),
        enabled,
        position: 0,
        kind,
    }
}

fn literal(pattern: &str, replacement: &str) -> FilterRuleKind {
    FilterRuleKind::Literal {
        pattern: pattern.into(),
        replacement: replacement.into(),
        match_inside_words: false,
    }
}

fn blocked(words: &[&str]) -> FilterRuleKind {
    FilterRuleKind::Blocklist {
        words: words.iter().map(|w| (*w).to_owned()).collect(),
        mode: BlocklistMode::Censor,
    }
}

fn applied(range: Range<usize>, origin: ReplacementOrigin) -> AppliedReplacement {
    AppliedReplacement {
        output_range: range,
        original: String::new(),
        replacement: String::new(),
        origin,
    }
}

fn live_view(
    repo: &Arc<RecordingFilters>,
    handle: &PipelineConfigHandle,
    rt: &tokio::runtime::Runtime,
    cx: &mut TestAppContext,
) -> Entity<TtsFiltersView> {
    let repo = Arc::clone(repo);
    let handle = handle.clone();
    let view = cx.update(|cx| {
        cx.new(|cx| {
            TtsFiltersView::new(
                repo,
                Some(handle),
                Shared::new(Vec::new()),
                None,
                rt.handle().clone(),
                cx,
            )
        })
    });
    pump(rt);
    cx.run_until_parked();
    view
}

fn stored_with_disabled_bad_regex() -> Vec<FilterRule> {
    let mut rules = stored_rules();
    let mut bad = filter_row(
        false,
        FilterRuleKind::Regex {
            pattern: "(bad".to_owned(),
            replacement: String::new(),
        },
    );
    bad.id = "bad".to_owned();
    bad.position = rules.len() as u32;
    rules.push(bad);
    rules
}

fn blocklist_rule(mode: BlocklistMode) -> FilterRule {
    filter_row(
        true,
        FilterRuleKind::Blocklist {
            words: vec!["gtfo".to_owned()],
            mode,
        },
    )
}

fn blocklist_words(view: &Entity<TtsFiltersView>, cx: &mut TestAppContext) -> Vec<Vec<String>> {
    view.read_with(cx, |v, _| {
        v.shown()
            .rules
            .iter()
            .filter_map(|rule| match &rule.kind {
                FilterRuleKind::Blocklist { words, .. } => Some(words.clone()),
                _ => None,
            })
            .collect()
    })
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn emote_flags(view: &Entity<TtsFiltersView>, cx: &mut TestAppContext) -> (bool, bool) {
    view.read_with(cx, |v, _| {
        (
            v.output_flag(OutputOpt::EmoteWord),
            v.output_flag(OutputOpt::StripTwitchEmotes),
        )
    })
}

mod failed_load {
    use super::*;

    #[rstest]
    fn edit_writes_nothing(
        #[values(
            LoadFault::Unreachable,
            LoadFault::UndecodableRuleRow,
            LoadFault::SettingsUnreadable
        )]
        fault: LoadFault,
        #[values(
            EditPath::ToggleSkipRule,
            EditPath::ToggleOutput,
            EditPath::RemoveSkipRegex,
            EditPath::SwitchBlocklistMode,
            EditPath::RemoveBlockedWord,
            EditPath::ToggleRule,
            EditPath::DeleteRule,
            EditPath::AddSkipPreset,
            EditPath::AddOutputPreset,
            EditPath::AddBlockedWords,
            EditPath::AddReplacement
        )]
        edit: EditPath,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let repo = RecordingFilters::storing(stored_rules()).failing_loads(fault);
            let view = view_over(&repo, &rt, cx);

            view.update(cx, |v, cx| edit.run(v, cx));
            settle(&rt, cx);

            assert_eq!(repo.writes(), 0);
        });
    }

    #[rstest]
    #[case::unreachable(LoadFault::Unreachable)]
    #[case::undecodable_rule_row(LoadFault::UndecodableRuleRow)]
    #[case::settings_unreadable(LoadFault::SettingsUnreadable)]
    fn failure_stays_shown_after_edit(#[case] fault: LoadFault) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            let shown = crate::test_support::shown_in_english(fault.error());
            install_presentation(cx);
            let rt = runtime();
            let repo = RecordingFilters::storing(stored_rules()).failing_loads(fault);
            let view = view_over(&repo, &rt, cx);

            view.update(cx, |v, cx| v.toggle_rule(0, cx));
            settle(&rt, cx);

            let failure = view.read_with(cx, |v, _| v.filters.failure());
            assert_eq!(failure, Some(shown));
        });
    }

    #[gpui::test]
    fn retry_lands_stored_filters(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(stored_rules()).failing_loads(LoadFault::Unreachable);
        let view = view_over(&repo, &rt, cx);
        repo.heal();

        view.update(cx, |v, cx| v.retry_load(cx));
        settle(&rt, cx);

        let landed = view.read_with(cx, |v, _| v.filters.loaded().map(|f| f.rules.clone()));
        assert_eq!(landed, Some(stored_rules()));
    }

    #[gpui::test]
    fn edit_after_retry_persists(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(stored_rules()).failing_loads(LoadFault::Unreachable);
        let view = view_over(&repo, &rt, cx);
        repo.heal();
        view.update(cx, |v, cx| v.retry_load(cx));
        settle(&rt, cx);

        view.update(cx, |v, cx| v.toggle_rule(0, cx));
        settle(&rt, cx);

        let mut expected = stored_rules();
        expected[0].enabled = false;
        assert_eq!(repo.replaced.lock().unwrap().clone(), vec![expected]);
    }
}

mod pending_load {
    use super::*;

    fn gated_view(
        rt: &tokio::runtime::Runtime,
        cx: &mut TestAppContext,
    ) -> (
        Arc<RecordingFilters>,
        Arc<tokio::sync::Notify>,
        Entity<TtsFiltersView>,
    ) {
        install_presentation(cx);
        let repo = RecordingFilters::storing(stored_rules());
        let gate = Arc::new(tokio::sync::Notify::new());
        *repo.load_gate.lock().unwrap() = Some(Arc::clone(&gate));
        let view = view_over(&repo, rt, cx);
        (repo, gate, view)
    }

    #[rstest]
    fn edit_writes_nothing(
        #[values(
            EditPath::ToggleSkipRule,
            EditPath::ToggleOutput,
            EditPath::RemoveSkipRegex,
            EditPath::SwitchBlocklistMode,
            EditPath::RemoveBlockedWord,
            EditPath::ToggleRule,
            EditPath::DeleteRule,
            EditPath::AddSkipPreset,
            EditPath::AddOutputPreset,
            EditPath::AddBlockedWords,
            EditPath::AddReplacement
        )]
        edit: EditPath,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            let rt = runtime();
            let (repo, _gate, view) = gated_view(&rt, cx);

            view.update(cx, |v, cx| edit.run(v, cx));
            settle(&rt, cx);

            assert_eq!(repo.writes(), 0);
        });
    }

    #[rstest]
    fn load_lands_intact_after_edit(
        #[values(
            EditPath::ToggleSkipRule,
            EditPath::ToggleOutput,
            EditPath::RemoveSkipRegex,
            EditPath::SwitchBlocklistMode,
            EditPath::RemoveBlockedWord,
            EditPath::ToggleRule,
            EditPath::DeleteRule,
            EditPath::AddSkipPreset,
            EditPath::AddOutputPreset,
            EditPath::AddBlockedWords,
            EditPath::AddReplacement
        )]
        edit: EditPath,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            let rt = runtime();
            let (_repo, gate, view) = gated_view(&rt, cx);
            view.update(cx, |v, cx| edit.run(v, cx));
            settle(&rt, cx);

            gate.notify_one();
            settle(&rt, cx);

            let landed = view.read_with(cx, |v, _| v.filters.loaded().map(|f| f.rules.clone()));
            assert_eq!(landed, Some(stored_rules()));
        });
    }
}

mod failed_write {
    use super::*;

    fn read_only_view(
        rt: &tokio::runtime::Runtime,
        cx: &mut TestAppContext,
    ) -> (Arc<RecordingFilters>, Entity<TtsFiltersView>) {
        install_presentation(cx);
        let repo = RecordingFilters::storing(stored_rules());
        repo.write_fails
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let view = view_over(&repo, rt, cx);
        view.update(cx, |v, cx| v.toggle_rule(0, cx));
        settle(rt, cx);
        (repo, view)
    }

    #[gpui::test]
    fn reports_store_error(cx: &mut TestAppContext) {
        let read_only = crate::test_support::shown_in_english(StorageError::Connection {
            reason: STORE_READ_ONLY.to_owned(),
        });
        let rt = runtime();
        let (_repo, view) = read_only_view(&rt, cx);

        let save_error = view.read_with(cx, |v, _| v.save_error.clone());
        assert_eq!(save_error, Some(read_only));
    }

    #[gpui::test]
    fn reloads_stored_filters(cx: &mut TestAppContext) {
        let rt = runtime();
        let (repo, view) = read_only_view(&rt, cx);

        let shown = view.read_with(cx, |v, _| v.filters.loaded().map(|f| f.rules.clone()));
        assert_eq!((repo.loads(), shown), (2, Some(stored_rules())));
    }
}

mod preview_marks {
    use super::*;

    const TEXT: &str = "ok дякую link";
    const RULE: ReplacementOrigin = ReplacementOrigin::ReplacementRuleIndex(0);

    #[rstest]
    #[case::in_range(vec![applied(14..18, RULE)], vec![(14, 18)])]
    #[case::past_end(vec![applied(14..19, RULE)], vec![])]
    #[case::empty(vec![applied(4..4, RULE)], vec![])]
    #[case::splits_char(vec![applied(4..13, RULE)], vec![])]
    #[case::overlaps_previous_mark(
        vec![applied(3..13, RULE), applied(12..18, RULE)],
        vec![(3, 13)]
    )]
    #[case::touches_previous_mark(
        vec![applied(3..13, RULE), applied(13..18, RULE)],
        vec![(3, 13), (13, 18)]
    )]
    #[case::unknown_source_does_not_shadow_next_mark(
        vec![
            applied(3..13, ReplacementOrigin::ReplacementRuleIndex(7)),
            applied(3..13, RULE),
        ],
        vec![(3, 13)]
    )]
    fn keep_only_ranges_fitting_text(
        #[case] marks: Vec<AppliedReplacement>,
        #[case] kept: Vec<(usize, usize)>,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            let view = filters_view(cx);
            view.update(cx, |v, _| {
                v.filters.loaded_mut().unwrap().rules = vec![filter_row(true, literal("a", "b"))]
            });

            let ranges: Vec<(usize, usize)> = view.read_with(cx, |v, _| {
                v.preview_marks(TEXT, &marks, &[ReplacementSource::FilterRule(0)])
                    .into_iter()
                    .map(|mark| (mark.range.start, mark.range.end))
                    .collect()
            });

            assert_eq!(ranges, kept);
        });
    }
}

mod mark_tint {
    use super::*;

    #[rstest]
    #[case::url_mode(ReplacementOrigin::ReplacementRuleIndex(0), Some(MarkTint::UrlMode))]
    #[case::blocked_word(ReplacementOrigin::BlockedWordIndex(0), Some(MarkTint::Blocklist))]
    #[case::first_enabled_replacement_row(
        ReplacementOrigin::ReplacementRuleIndex(1),
        Some(MarkTint::ReplacementRow(1))
    )]
    #[case::second_enabled_replacement_row(
        ReplacementOrigin::ReplacementRuleIndex(2),
        Some(MarkTint::ReplacementRow(2))
    )]
    #[case::unknown_source(ReplacementOrigin::ReplacementRuleIndex(3), None)]
    fn follows_replacement_origin(
        #[case] origin: ReplacementOrigin,
        #[case] expected: Option<MarkTint>,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            let view = filters_view(cx);
            view.update(cx, |v, _| {
                v.filters.loaded_mut().unwrap().rules = vec![
                    filter_row(false, literal("off", "x")),
                    filter_row(true, blocked(&["gtfo"])),
                    filter_row(
                        true,
                        FilterRuleKind::Regex {
                            pattern: r"\d+".into(),
                            replacement: "#".into(),
                        },
                    ),
                    filter_row(true, literal("thanks", "дякую")),
                ];
            });
            let sources = [
                ReplacementSource::UrlMode,
                ReplacementSource::FilterRule(2),
                ReplacementSource::FilterRule(3),
            ];

            let tint = view.read_with(cx, |v, _| v.mark_tint(origin, &sources));

            assert_eq!(tint, expected);
        });
    }
}

mod spoken_marks {
    use super::*;

    fn speaking_view(cx: &mut TestAppContext) -> Entity<TtsFiltersView> {
        crate::test_support::install_language(forge_storage::Language::En);
        let view = filters_view(cx);
        view.update(cx, |v, cx| {
            let filters = v.filters.loaded_mut().unwrap();
            filters.rules = vec![
                filter_row(true, blocked(&["gtfo"])),
                filter_row(true, literal("thanks", "дякую")),
            ];
            filters.settings.url_mode = forge_storage::UrlMode::Replace;
            v.preview_input.update(cx, |input, cx| {
                input.set_content("GG GTFO!!! check https://x.y/z thanks", cx)
            });
            v.refresh_preview(cx);
        });
        view
    }

    fn spoken(preview: &CachedPreview) -> String {
        match &preview.result {
            PipelineResult::Speak(spoken) => spoken.clone(),
            _ => String::new(),
        }
    }

    #[gpui::test]
    fn shift_past_opening_quote(cx: &mut TestAppContext) {
        let view = speaking_view(cx);

        let (marked, expected) = view.read_with(cx, |v, _| {
            let preview = v.cached_preview.as_ref().unwrap();
            let marked: Vec<Range<usize>> = v
                .spoken_marks(preview, &spoken(preview))
                .into_iter()
                .map(|mark| mark.range)
                .collect();
            let shift = SPOKEN_QUOTE.len();
            let expected: Vec<Range<usize>> = preview
                .stages
                .last()
                .unwrap()
                .replacements
                .iter()
                .map(|r| r.output_range.start + shift..r.output_range.end + shift)
                .collect();
            (marked, expected)
        });

        assert_eq!(marked, expected);
    }

    #[gpui::test]
    fn tint_by_replacement_source(cx: &mut TestAppContext) {
        let view = speaking_view(cx);

        let tints: Vec<MarkTint> = view.read_with(cx, |v, _| {
            let preview = v.cached_preview.as_ref().unwrap();
            v.spoken_marks(preview, &spoken(preview))
                .into_iter()
                .map(|mark| mark.tint)
                .collect()
        });

        assert_eq!(
            tints,
            vec![
                MarkTint::Blocklist,
                MarkTint::UrlMode,
                MarkTint::ReplacementRow(0)
            ]
        );
    }

    #[gpui::test]
    fn empty_when_text_is_not_final_stage_output(cx: &mut TestAppContext) {
        let view = filters_view(cx);
        view.update(cx, |v, cx| {
            v.filters.loaded_mut().unwrap().rules =
                vec![filter_row(true, literal("thanks", "дякую"))];
            v.preview_input
                .update(cx, |input, cx| input.set_content("thanks", cx));
            v.refresh_preview(cx);
        });

        let marks = view.read_with(cx, |v, _| {
            let preview = v.cached_preview.as_ref().unwrap();
            v.spoken_marks(preview, "дякую!")
        });

        assert!(marks.is_empty(), "{marks:?}");
    }
}

mod output_toggle {
    use super::*;

    type Live = fn(&PipelineConfig) -> bool;
    type Saved = fn(&TtsPipelineSettings) -> bool;

    #[rstest]
    #[case::strip_twitch_emotes(OutputOpt::StripTwitchEmotes, |s: &TtsPipelineSettings| s.strip_twitch_emotes, false)]
    #[case::strip_reward_emotes(OutputOpt::StripRewardEmotes, |s: &TtsPipelineSettings| s.strip_reward_emotes, false)]
    #[case::strip_emoji(OutputOpt::StripEmoji, |s: &TtsPipelineSettings| s.strip_emoji, true)]
    fn stores_flipped_flag(#[case] opt: OutputOpt, #[case] saved: Saved, #[case] flipped: bool) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let repo = RecordingFilters::storing(Vec::new());
            let view = live_view(&repo, &initial_config(), &rt, cx);

            view.update(cx, |v, cx| v.toggle_output(opt, cx));
            settle(&rt, cx);

            assert_eq!(repo.saved.lock().unwrap().last().map(saved), Some(flipped));
        });
    }

    #[rstest]
    #[case::strip_twitch_emotes(
        OutputOpt::StripTwitchEmotes,
        |c: &PipelineConfig| c.output.emote_treatment == EmoteTreatment::StripTwitch,
        false
    )]
    #[case::strip_reward_emotes(OutputOpt::StripRewardEmotes, |c: &PipelineConfig| c.strip_reward_emotes, false)]
    #[case::strip_emoji(OutputOpt::StripEmoji, |c: &PipelineConfig| c.output.strip_emoji, true)]
    fn reaches_live_pipeline_config(
        #[case] opt: OutputOpt,
        #[case] live: Live,
        #[case] flipped: bool,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let handle = initial_config();
            let view = live_view(&RecordingFilters::storing(Vec::new()), &handle, &rt, cx);

            view.update(cx, |v, cx| v.toggle_output(opt, cx));
            settle(&rt, cx);

            assert_eq!(live(&handle.load()), flipped);
        });
    }
}

mod emote_to_word_setter {
    use super::*;

    fn settings(word: bool, strip: bool) -> TtsPipelineSettings {
        TtsPipelineSettings {
            output_emote_to_word: word,
            strip_twitch_emotes: strip,
            ..TtsPipelineSettings::default()
        }
    }

    #[rstest]
    #[case::on_over_word(true, false, true)]
    #[case::on_over_strip(false, true, true)]
    #[case::on_over_keep(false, false, true)]
    #[case::off_over_word(true, false, false)]
    #[case::off_over_strip(false, true, false)]
    fn stores_requested_value(#[case] word: bool, #[case] strip: bool, #[case] to_word: bool) {
        let mut s = settings(word, strip);

        set_emote_to_word(&mut s, to_word);

        assert_eq!(s.output_emote_to_word, to_word);
    }

    #[rstest]
    #[case::on_over_word(true, false, true)]
    #[case::on_over_strip(false, true, true)]
    #[case::on_over_keep(false, false, true)]
    #[case::off_over_word(true, false, false)]
    #[case::off_over_strip(false, true, false)]
    fn clears_strip_twitch(#[case] word: bool, #[case] strip: bool, #[case] to_word: bool) {
        let mut s = settings(word, strip);

        set_emote_to_word(&mut s, to_word);

        assert!(!s.strip_twitch_emotes);
    }
}

mod strip_twitch_setter {
    use super::*;

    fn settings(word: bool, strip: bool) -> TtsPipelineSettings {
        TtsPipelineSettings {
            output_emote_to_word: word,
            strip_twitch_emotes: strip,
            ..TtsPipelineSettings::default()
        }
    }

    #[rstest]
    #[case::on_over_word(true, false, true)]
    #[case::on_over_keep(false, false, true)]
    #[case::on_over_strip(false, true, true)]
    #[case::off_over_word(true, false, false)]
    #[case::off_over_strip(false, true, false)]
    fn stores_requested_value(#[case] word: bool, #[case] strip: bool, #[case] enable: bool) {
        let mut s = settings(word, strip);

        set_strip_twitch_emotes(&mut s, enable);

        assert_eq!(s.strip_twitch_emotes, enable);
    }

    #[rstest]
    #[case::over_word(true, false)]
    #[case::over_keep(false, false)]
    #[case::over_strip(false, true)]
    fn enabling_clears_emote_to_word(#[case] word: bool, #[case] strip: bool) {
        let mut s = settings(word, strip);

        set_strip_twitch_emotes(&mut s, true);

        assert!(!s.output_emote_to_word);
    }

    #[rstest]
    #[case::over_word(true, false, true)]
    #[case::over_strip(false, true, false)]
    fn disabling_keeps_emote_to_word(#[case] word: bool, #[case] strip: bool, #[case] kept: bool) {
        let mut s = settings(word, strip);

        set_strip_twitch_emotes(&mut s, false);

        assert_eq!(s.output_emote_to_word, kept);
    }
}

mod both_emote_flags_row {
    use super::*;

    fn both_flags_view(
        rt: &tokio::runtime::Runtime,
        cx: &mut TestAppContext,
    ) -> (Arc<RecordingFilters>, Entity<TtsFiltersView>) {
        install_presentation(cx);
        let repo = RecordingFilters::storing(Vec::new());
        let view = view_over(&repo, rt, cx);
        view.update(cx, |v, _| {
            let settings = &mut v.filters.loaded_mut().unwrap().settings;
            settings.output_emote_to_word = true;
            settings.strip_twitch_emotes = true;
        });
        (repo, view)
    }

    #[gpui::test]
    fn shows_strip_twitch_off(cx: &mut TestAppContext) {
        let rt = runtime();
        let (_repo, view) = both_flags_view(&rt, cx);

        assert_eq!(emote_flags(&view, cx), (true, false));
    }

    #[gpui::test]
    fn turning_word_off_clears_both_stored_flags(cx: &mut TestAppContext) {
        let rt = runtime();
        let (repo, view) = both_flags_view(&rt, cx);

        view.update(cx, |v, cx| v.toggle_output(OutputOpt::EmoteWord, cx));
        settle(&rt, cx);

        let saved = repo
            .saved
            .lock()
            .unwrap()
            .last()
            .map(|s| (s.output_emote_to_word, s.strip_twitch_emotes));
        assert_eq!(saved, Some((false, false)));
    }
}

mod output_preset {
    use super::*;

    #[gpui::test]
    fn emote_turns_word_on_over_strip_twitch(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(Vec::new());
        let view = view_over(&repo, &rt, cx);
        view.update(cx, |v, _| {
            let settings = &mut v.filters.loaded_mut().unwrap().settings;
            settings.output_emote_to_word = false;
            settings.strip_twitch_emotes = true;
        });

        let applied = view.update(cx, |v, cx| {
            v.apply_output_preset(OutputPreset::Emote, "", cx)
        });
        settle(&rt, cx);

        assert_eq!((applied, emote_flags(&view, cx)), (true, (true, false)));
    }
}

mod switchable_row {
    use super::*;

    type Seed = fn(&mut TtsPipelineSettings);
    type State = fn(&TtsPipelineSettings) -> Option<bool>;

    fn prefix_state(settings: &TtsPipelineSettings) -> Option<bool> {
        configured_skip_prefix(settings).map(|_| settings.skip_prefix_enabled)
    }

    fn seed_custom_prefix(s: &mut TtsPipelineSettings) {
        s.skip_prefix = Some("#".to_owned());
    }

    fn seed_bang_prefix(s: &mut TtsPipelineSettings) {
        s.skip_starts_with_bang = true;
    }

    fn seed_skip_regex(s: &mut TtsPipelineSettings) {
        s.skip_custom_regexes = vec![SkipRegex::enabled("^a$")];
    }

    fn seed_max_duration(s: &mut TtsPipelineSettings) {
        s.output_max_duration_secs = Some(30);
    }

    fn seed_language_aware_voice(s: &mut TtsPipelineSettings) {
        s.output_language_aware_voice = forge_storage::LanguageAwareVoice::On;
    }

    fn toggle_prefix(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.toggle_skip_prefix(cx)
    }

    fn remove_prefix(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.clear_skip_prefix(cx)
    }

    fn toggle_regex(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.toggle_skip_regex(0, cx)
    }

    fn remove_regex(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.remove_skip_regex(0, cx)
    }

    fn regex_state(s: &TtsPipelineSettings) -> Option<bool> {
        s.skip_custom_regexes.first().map(|regex| regex.enabled)
    }

    fn toggle_duration(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.toggle_output_max_duration(cx)
    }

    fn remove_duration(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.clear_output_max_duration(cx)
    }

    fn duration_state(s: &TtsPipelineSettings) -> Option<bool> {
        s.output_max_duration_secs
            .map(|_| s.output_max_duration_enabled)
    }

    fn toggle_lang(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.toggle_output_lang(cx)
    }

    fn remove_lang(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.clear_output_lang(cx)
    }

    fn lang_state(s: &TtsPipelineSettings) -> Option<bool> {
        s.output_language_aware_voice.into()
    }

    fn stored_states(seed: Seed, steps: Vec<Edit>, state: State) -> Vec<Option<bool>> {
        let saved = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let collected = std::rc::Rc::clone(&saved);
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let repo = RecordingFilters::storing(Vec::new());
            let view = view_over(&repo, &rt, cx);
            view.update(cx, |v, _| {
                seed(&mut v.filters.loaded_mut().unwrap().settings)
            });
            for step in steps {
                view.update(cx, step);
                settle(&rt, cx);
                collected
                    .borrow_mut()
                    .push(repo.saved.lock().unwrap().last().and_then(state));
            }
        });
        saved.take()
    }

    #[rstest]
    #[case::custom_prefix(seed_custom_prefix as Seed, toggle_prefix as Edit, prefix_state as State)]
    #[case::bang_prefix(seed_bang_prefix as Seed, toggle_prefix as Edit, prefix_state as State)]
    #[case::skip_regex(seed_skip_regex as Seed, toggle_regex as Edit, regex_state as State)]
    #[case::max_duration(seed_max_duration as Seed, toggle_duration as Edit, duration_state as State)]
    #[case::language_aware_voice(
        seed_language_aware_voice as Seed,
        toggle_lang as Edit,
        lang_state as State
    )]
    fn switch_flips_stored_state(#[case] seed: Seed, #[case] toggle: Edit, #[case] state: State) {
        let saved = stored_states(seed, vec![toggle, toggle, toggle], state);

        assert_eq!(saved, [Some(false), Some(true), Some(false)]);
    }

    #[rstest]
    #[case::custom_prefix(seed_custom_prefix as Seed, toggle_prefix as Edit, remove_prefix as Edit, prefix_state as State)]
    #[case::bang_prefix(seed_bang_prefix as Seed, toggle_prefix as Edit, remove_prefix as Edit, prefix_state as State)]
    #[case::skip_regex(seed_skip_regex as Seed, toggle_regex as Edit, remove_regex as Edit, regex_state as State)]
    #[case::max_duration(
        seed_max_duration as Seed,
        toggle_duration as Edit,
        remove_duration as Edit,
        duration_state as State
    )]
    #[case::language_aware_voice(
        seed_language_aware_voice as Seed,
        toggle_lang as Edit,
        remove_lang as Edit,
        lang_state as State
    )]
    fn remove_drops_switched_off_row(
        #[case] seed: Seed,
        #[case] toggle: Edit,
        #[case] remove: Edit,
        #[case] state: State,
    ) {
        let saved = stored_states(seed, vec![toggle, remove], state);

        assert_eq!(saved.last(), Some(&None));
    }
}

mod switched_off_row {
    use super::*;

    type Flag = fn(&TtsPipelineSettings) -> bool;
    type Seed = fn(&mut TtsPipelineSettings);

    fn prefix_on(s: &TtsPipelineSettings) -> bool {
        s.skip_prefix_enabled
    }

    fn duration_on(s: &TtsPipelineSettings) -> bool {
        s.output_max_duration_enabled
    }

    fn seed_prefix_off(s: &mut TtsPipelineSettings) {
        s.skip_prefix = Some("#".to_owned());
        s.skip_prefix_enabled = false;
    }

    fn seed_duration_off(s: &mut TtsPipelineSettings) {
        s.output_max_duration_secs = Some(30);
        s.output_max_duration_enabled = false;
    }

    fn remove_prefix(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.clear_skip_prefix(cx)
    }

    fn add_prefix(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.apply_skip_preset(SkipPreset::Prefix, "$".to_owned(), cx);
    }

    fn remove_duration(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.clear_output_max_duration(cx)
    }

    fn add_duration(v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
        v.apply_output_preset(OutputPreset::MaxDur, "45", cx);
    }

    #[rstest]
    #[case::prefix_removed(seed_prefix_off as Seed, remove_prefix as Edit, prefix_on as Flag)]
    #[case::prefix_added(seed_prefix_off as Seed, add_prefix as Edit, prefix_on as Flag)]
    #[case::duration_removed(seed_duration_off as Seed, remove_duration as Edit, duration_on as Flag)]
    #[case::duration_added(seed_duration_off as Seed, add_duration as Edit, duration_on as Flag)]
    fn switch_is_on_after_edit(#[case] seed: Seed, #[case] edit: Edit, #[case] flag: Flag) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let repo = RecordingFilters::storing(Vec::new());
            let view = view_over(&repo, &rt, cx);
            view.update(cx, |v, _| {
                seed(&mut v.filters.loaded_mut().unwrap().settings)
            });

            view.update(cx, edit);
            settle(&rt, cx);

            assert_eq!(repo.saved.lock().unwrap().last().map(flag), Some(true));
        });
    }

    const SWITCH_SCAN_WINDOW: f32 = 1400.0;
    const SWITCH_COLUMN_END: f32 = 60.0;
    const SWITCH_COLUMN_STEP: f32 = 12.0;
    const SWITCH_ROW_STEP: f32 = 6.0;

    #[gpui::test]
    fn bang_row_click_switches_it_back_on(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(Vec::new());
        let handle = rt.handle().clone();
        let (view, vcx) = cx.add_window_view(|_, cx| {
            TtsFiltersView::new(
                repo.clone(),
                None,
                Shared::new(Vec::new()),
                None,
                handle,
                cx,
            )
        });
        crate::test_support::settle_runtime_work(vcx, &rt);
        vcx.simulate_resize(gpui::size(px(SWITCH_SCAN_WINDOW), px(SWITCH_SCAN_WINDOW)));
        view.update(vcx, |v, cx| {
            let settings = &mut v.filters.loaded_mut().unwrap().settings;
            settings.skip_starts_with_bang = true;
            settings.skip_prefix_enabled = false;
            cx.notify();
        });
        vcx.run_until_parked();

        let mut y = 0.0;
        'scan: while y < SWITCH_SCAN_WINDOW {
            let mut x = 0.0;
            while x < SWITCH_COLUMN_END {
                vcx.simulate_click(gpui::point(px(x), px(y)), gpui::Modifiers::none());
                let switched = view.read_with(vcx, |v, _| {
                    let settings = &v.shown().settings;
                    settings.skip_prefix_enabled || !settings.skip_starts_with_bang
                });
                if switched {
                    break 'scan;
                }
                x += SWITCH_COLUMN_STEP;
            }
            y += SWITCH_ROW_STEP;
        }

        let bang = view.read_with(vcx, |v, _| {
            let settings = &v.shown().settings;
            (settings.skip_prefix_enabled, settings.skip_starts_with_bang)
        });
        assert_eq!(bang, (true, true));
    }
}

mod bad_regex {
    use super::*;

    #[derive(Clone, Copy)]
    enum BadRow {
        SkipRegex,
        FilterRule,
    }

    impl BadRow {
        fn stored(self) -> Vec<FilterRule> {
            match self {
                BadRow::SkipRegex => Vec::new(),
                BadRow::FilterRule => stored_with_disabled_bad_regex(),
            }
        }

        fn seed(self, v: &mut TtsFiltersView) {
            if let BadRow::SkipRegex = self {
                v.filters.loaded_mut().unwrap().settings.skip_custom_regexes = vec![SkipRegex {
                    pattern: "(bad".to_owned(),
                    enabled: false,
                }];
            }
        }

        fn switch_on(self, v: &mut TtsFiltersView, cx: &mut Context<TtsFiltersView>) {
            match self {
                BadRow::SkipRegex => v.toggle_skip_regex(0, cx),
                BadRow::FilterRule => v.toggle_rule(stored_rules().len(), cx),
            }
        }

        fn enabled(self, v: &TtsFiltersView) -> bool {
            match self {
                BadRow::SkipRegex => v.shown().settings.skip_custom_regexes[0].enabled,
                BadRow::FilterRule => v.shown().rules[stored_rules().len()].enabled,
            }
        }
    }

    #[rstest]
    #[case::skip_regex(BadRow::SkipRegex)]
    #[case::filter_rule(BadRow::FilterRule)]
    fn switching_on_is_refused(#[case] row: BadRow) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let repo = RecordingFilters::storing(row.stored());
            let view = view_over(&repo, &rt, cx);
            view.update(cx, |v, _| row.seed(v));

            view.update(cx, |v, cx| row.switch_on(v, cx));
            settle(&rt, cx);

            let (enabled, refused) =
                view.read_with(cx, |v, _| (row.enabled(v), v.save_error.is_some()));
            assert_eq!((enabled, refused, repo.writes()), (false, true, 0));
        });
    }

    #[gpui::test]
    fn refusal_does_not_block_next_valid_edit(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(stored_with_disabled_bad_regex());
        let view = view_over(&repo, &rt, cx);
        let bad_row = stored_rules().len();
        view.update(cx, |v, cx| v.toggle_rule(bad_row, cx));
        settle(&rt, cx);

        view.update(cx, |v, cx| v.toggle_rule(0, cx));
        settle(&rt, cx);

        let (cleared, first_rule_on) = view.read_with(cx, |v, _| {
            (v.save_error.is_none(), v.shown().rules[0].enabled)
        });
        assert_eq!(
            (cleared, first_rule_on, repo.writes() > 0),
            (true, false, true)
        );
    }

    #[gpui::test]
    fn replacement_with_bad_pattern_is_refused(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(stored_rules());
        let view = view_over(&repo, &rt, cx);

        let applied = view.update(cx, |v, cx| {
            v.apply_replacement(
                ReplaceKind::Regex,
                "(bad".to_owned(),
                String::new(),
                false,
                cx,
            )
        });
        settle(&rt, cx);

        let rows = view.read_with(cx, |v, _| v.shown().rules.len());
        assert_eq!(
            (applied, rows, repo.writes()),
            (false, stored_rules().len(), 0)
        );
    }
}

mod blocklist_mode {
    use super::*;

    #[gpui::test]
    fn picking_held_mode_writes_nothing(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(vec![blocklist_rule(BlocklistMode::Censor)]);
        let view = view_over(&repo, &rt, cx);

        view.update(cx, |v, cx| v.set_blocklist_mode(BlocklistMode::Censor, cx));
        settle(&rt, cx);

        assert_eq!(repo.writes(), 0);
    }

    #[gpui::test]
    fn picking_held_mode_heals_rule_stored_with_other_mode(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(vec![blocklist_rule(BlocklistMode::Suppress)]);
        let view = view_over(&repo, &rt, cx);

        view.update(cx, |v, cx| v.set_blocklist_mode(BlocklistMode::Censor, cx));
        settle(&rt, cx);

        let stored = repo.stored_rules.lock().unwrap().clone();
        assert!(
            matches!(
                stored.as_slice(),
                [FilterRule {
                    kind: FilterRuleKind::Blocklist {
                        mode: BlocklistMode::Censor,
                        ..
                    },
                    ..
                }]
            ),
            "{stored:?}"
        );
    }
}

mod add_modal {
    use super::*;

    #[rstest]
    #[case::untouched(0, Some(false))]
    #[case::toggled_once(1, Some(true))]
    #[case::toggled_twice(2, Some(false))]
    fn text_replacement_keeps_inside_words_choice(
        #[case] toggles: usize,
        #[case] expected: Option<bool>,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            let view = filters_view(cx);
            view.update(cx, |v, cx| v.open_add_modal(ModalStage::Replace, cx));
            let modal = view.read_with(cx, |v, _| v.add_modal.clone().unwrap());

            modal.update(cx, |m, cx| {
                m.replace_from
                    .update(cx, |input, cx| input.set_content("gg", cx));
                for _ in 0..toggles {
                    m.toggle_replace_inside_words(cx);
                }
                m.submit(cx);
            });
            cx.run_until_parked();

            let added = view.read_with(cx, |v, _| match v.shown().rules.last().map(|r| &r.kind) {
                Some(FilterRuleKind::Literal {
                    match_inside_words, ..
                }) => Some(*match_inside_words),
                _ => None,
            });
            assert_eq!(added, expected);
        });
    }
}

mod literal_badge {
    use super::*;

    #[rstest]
    #[case::inside_words(true, tr!("tts_filters_badge_text_inside_words"))]
    #[case::whole_words(false, tr!("tts_filters_badge_text"))]
    fn names_scope(#[case] match_inside_words: bool, #[case] expected: String) {
        let rule = filter_row(
            true,
            FilterRuleKind::Literal {
                pattern: "gg".into(),
                replacement: "X".into(),
                match_inside_words,
            },
        );

        assert_eq!(replacement_meta(&rule), expected);
    }
}

mod parse_max_duration {
    use super::*;

    #[rstest]
    #[case::lower_bound("1", 1)]
    #[case::upper_bound("600", 600)]
    #[case::inside_range("30", 30)]
    #[case::padded("  45  ", 45)]
    fn accepts_whole_seconds_in_range(#[case] raw: &str, #[case] expected: u32) {
        assert_eq!(super::parse_max_duration(raw), Some(expected));
    }

    #[rstest]
    #[case::below_lower_bound("0")]
    #[case::above_upper_bound("601")]
    #[case::empty("")]
    #[case::blank("   ")]
    #[case::letters("abc")]
    #[case::negative("-5")]
    #[case::fraction("3.5")]
    #[case::unit_suffix("30s")]
    #[case::exponent("1e2")]
    #[case::non_ascii_digits("٣٠")]
    fn rejects_invalid_input(#[case] raw: &str) {
        assert_eq!(super::parse_max_duration(raw), None);
    }
}

mod blocklist_words {
    use super::*;

    fn two_word_view(
        rt: &tokio::runtime::Runtime,
        cx: &mut TestAppContext,
    ) -> Entity<TtsFiltersView> {
        install_presentation(cx);
        let mut rules = stored_rules();
        rules[0].kind = blocked(&["gtfo", "noob"]);
        view_over(&RecordingFilters::storing(rules), rt, cx)
    }

    #[gpui::test]
    fn removing_word_keeps_remaining_words(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = two_word_view(&rt, cx);

        view.update(cx, |v, cx| v.remove_blocklist_word(0, 0, cx));
        settle(&rt, cx);

        assert_eq!(super::blocklist_words(&view, cx), vec![owned(&["noob"])]);
    }

    #[gpui::test]
    fn removing_out_of_range_word_changes_nothing(cx: &mut TestAppContext) {
        let rt = runtime();
        let view = two_word_view(&rt, cx);

        view.update(cx, |v, cx| v.remove_blocklist_word(0, 7, cx));
        settle(&rt, cx);

        assert_eq!(
            super::blocklist_words(&view, cx),
            vec![owned(&["gtfo", "noob"])]
        );
    }

    #[gpui::test]
    fn removing_last_word_drops_rule(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let view = view_over(&RecordingFilters::storing(stored_rules()), &rt, cx);

        view.update(cx, |v, cx| v.remove_blocklist_word(0, 0, cx));
        settle(&rt, cx);

        let remaining: Vec<(String, u32)> = view.read_with(cx, |v, _| {
            v.shown()
                .rules
                .iter()
                .map(|rule| (rule.id.clone(), rule.position))
                .collect()
        });
        assert_eq!(remaining, vec![("thanks".to_owned(), 0)]);
    }

    #[rstest]
    #[case::into_existing_rule(stored_rules(), owned(&["GTFO", "noob", "NOOB"]))]
    #[case::into_new_rule(Vec::new(), owned(&["gtfo", "GTFO", "noob"]))]
    fn adding_merges_case_insensitively(
        #[case] stored: Vec<FilterRule>,
        #[case] added: Vec<String>,
    ) {
        forge_ui_base::test_support::in_test_app(move |cx| {
            install_presentation(cx);
            let rt = runtime();
            let view = view_over(&RecordingFilters::storing(stored), &rt, cx);

            view.update(cx, |v, cx| {
                v.apply_blocklist_words(added, BlocklistMode::Suppress, cx)
            });
            settle(&rt, cx);

            assert_eq!(
                super::blocklist_words(&view, cx),
                vec![owned(&["gtfo", "noob"])]
            );
        });
    }

    #[gpui::test]
    fn adding_is_accepted(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let view = view_over(&RecordingFilters::storing(stored_rules()), &rt, cx);

        let accepted = view.update(cx, |v, cx| {
            v.apply_blocklist_words(owned(&["noob"]), BlocklistMode::Suppress, cx)
        });

        assert!(accepted);
    }

    #[gpui::test]
    fn adding_switches_to_new_mode(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let view = view_over(&RecordingFilters::storing(stored_rules()), &rt, cx);

        view.update(cx, |v, cx| {
            v.apply_blocklist_words(owned(&["noob"]), BlocklistMode::Suppress, cx)
        });
        settle(&rt, cx);

        let modes = view.read_with(cx, |v, _| {
            let rule_mode = v.shown().rules.iter().find_map(|rule| match rule.kind {
                FilterRuleKind::Blocklist { mode, .. } => Some(mode),
                _ => None,
            });
            (v.shown().settings.blocklist_mode, rule_mode)
        });
        assert_eq!(
            modes,
            (BlocklistMode::Suppress, Some(BlocklistMode::Suppress))
        );
    }

    #[gpui::test]
    fn adding_none_writes_nothing(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let repo = RecordingFilters::storing(stored_rules());
        let view = view_over(&repo, &rt, cx);

        let accepted = view.update(cx, |v, cx| {
            v.apply_blocklist_words(Vec::new(), BlocklistMode::Suppress, cx)
        });
        settle(&rt, cx);

        assert_eq!((accepted, repo.writes()), (false, 0));
    }

    #[gpui::test]
    fn first_word_creates_rule_after_existing_ones(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let rules = vec![stored_rules().remove(1)];
        let view = view_over(&RecordingFilters::storing(rules), &rt, cx);

        view.update(cx, |v, cx| {
            v.apply_blocklist_words(owned(&["gtfo"]), BlocklistMode::Suppress, cx)
        });
        settle(&rt, cx);

        let rows = view.read_with(cx, |v, _| {
            v.shown()
                .rules
                .iter()
                .map(|rule| {
                    let words = match &rule.kind {
                        FilterRuleKind::Blocklist { words, .. } => Some(words.clone()),
                        _ => None,
                    };
                    (rule.position, words)
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(rows, vec![(0, None), (1, Some(owned(&["gtfo"])))]);
    }
}

mod preview_text {
    use super::*;

    fn spoken_preview(view: &Entity<TtsFiltersView>, cx: &mut TestAppContext) -> Option<String> {
        view.read_with(cx, |v, _| {
            v.cached_preview
                .as_ref()
                .and_then(|preview| match &preview.result {
                    PipelineResult::Speak(spoken) => Some(spoken.clone()),
                    _ => None,
                })
        })
    }

    fn type_in_preview(view: &Entity<TtsFiltersView>, text: &str, cx: &mut TestAppContext) {
        view.update(cx, |v, cx| {
            v.preview_input.update(cx, |input, cx| {
                input.clear(cx);
                input.insert_at_caret(text, cx);
            });
        });
        cx.run_until_parked();
    }

    #[gpui::test]
    fn typing_runs_config_from_last_refresh(cx: &mut TestAppContext) {
        let view = filters_view(cx);
        view.update(cx, |v, cx| {
            v.filters.loaded_mut().unwrap().rules =
                vec![filter_row(true, literal("thanks", "дякую"))];
            v.refresh_preview(cx);
            v.filters.loaded_mut().unwrap().rules.clear();
        });

        type_in_preview(&view, "thanks", cx);

        assert_eq!(spoken_preview(&view, cx).as_deref(), Some("дякую"));
    }

    #[gpui::test]
    fn keystroke_after_edit_runs_edited_config(cx: &mut TestAppContext) {
        install_presentation(cx);
        let rt = runtime();
        let view = view_over(&RecordingFilters::storing(Vec::new()), &rt, cx);
        view.update(cx, |v, cx| {
            v.apply_replacement(
                ReplaceKind::Text,
                "thanks".to_owned(),
                "дякую".to_owned(),
                false,
                cx,
            );
        });

        type_in_preview(&view, "thanks", cx);

        assert_eq!(spoken_preview(&view, cx).as_deref(), Some("дякую"));
    }

    #[gpui::test]
    fn emptying_text_drops_cached_result(cx: &mut TestAppContext) {
        let view = filters_view(cx);
        type_in_preview(&view, "hello", cx);

        view.update(cx, |v, cx| {
            v.preview_input.update(cx, |input, cx| input.clear(cx));
            v.rerun_preview(cx);
        });

        assert!(view.read_with(cx, |v, _| v.cached_preview.is_none()));
    }
}

mod rule_removal_undo {
    use super::*;

    fn undo_toasts(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| {
            cx.global::<Toasts>()
                .items()
                .iter()
                .filter(|toast| toast.kind == ToastKind::Undo)
                .count()
        })
    }

    struct UndoRig {
        rt: tokio::runtime::Runtime,
        repo: Arc<RecordingFilters>,
        view: Entity<TtsFiltersView>,
    }

    impl UndoRig {
        fn mount(rules: Vec<FilterRule>, cx: &mut TestAppContext) -> Self {
            install_presentation(cx);
            cx.update(|cx| cx.set_global(Toasts::new()));
            let rt = runtime();
            let repo = RecordingFilters::storing(rules);
            let view = view_over(&repo, &rt, cx);
            Self { rt, repo, view }
        }

        fn delete(&self, index: usize, cx: &mut TestAppContext) {
            self.view.update(cx, |v, cx| v.delete_rule(index, cx));
            settle(&self.rt, cx);
        }

        fn undo(&self, cx: &mut TestAppContext) {
            press_undo(cx);
            settle(&self.rt, cx);
        }

        fn stored(&self) -> Vec<FilterRule> {
            self.repo.stored_rules.lock().unwrap().clone()
        }
    }

    fn rules_with_enabled_bad_regex() -> Vec<FilterRule> {
        let mut rules = stored_with_disabled_bad_regex();
        if let Some(bad) = rules.last_mut() {
            bad.enabled = true;
        }
        rules
    }

    #[gpui::test]
    fn undo_stores_rule_back_on_its_own_row(cx: &mut TestAppContext) {
        let rig = UndoRig::mount(stored_rules(), cx);
        rig.delete(0, cx);

        rig.undo(cx);

        assert_eq!(rig.stored(), stored_rules());
    }

    #[gpui::test]
    fn undo_out_of_order_keeps_every_rule_when_its_row_is_gone(cx: &mut TestAppContext) {
        let rig = UndoRig::mount(stored_rules(), cx);
        rig.delete(1, cx);
        rig.delete(0, cx);

        rig.undo(cx);
        rig.undo(cx);

        assert_eq!(rig.stored(), stored_rules());
    }

    #[gpui::test]
    fn removal_breaking_filters_is_refused(cx: &mut TestAppContext) {
        let rules = rules_with_enabled_bad_regex();
        let rig = UndoRig::mount(rules.clone(), cx);

        rig.delete(0, cx);

        assert_eq!((rig.repo.writes(), rig.stored()), (0, rules));
    }

    #[gpui::test]
    fn refused_removal_offers_no_undo(cx: &mut TestAppContext) {
        let rig = UndoRig::mount(rules_with_enabled_bad_regex(), cx);

        rig.delete(0, cx);

        assert_eq!(undo_toasts(cx), 0);
    }
}
