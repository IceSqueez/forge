#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]
use crate::common::{BLANK_KIND, CHAT_KIND, GOAL_KIND, LATEST_KIND};

use std::collections::BTreeSet;

use forge_overlay::PreviewComposition;
use forge_overlay::config::{AUTHOR, HEADLINE, LABEL, MESSAGE, SUBLINE, TARGET, VALUE};
use forge_overlay::kinds::alert::AlertOverlayKind;
use forge_overlay::{
    ContentFeed, DeliveryDisposition, OverlayConfig, OverlayKindDescriptor, SectionedField,
};
use forge_overlay::{
    EventWiringTrigger, OverlayKindRegistry, PageAssets, accepts_event_wiring, order_curated_first,
    register_builtin_kinds, suggested_content,
};
use forge_registry::{ActorRole, ActorSlot, CanonicalVariable, TriggerVariable, VariableStanding};
use forge_types::{DeclaredVariable, SynthesisHint, Variant, VariantKind};
use rstest::rstest;

const CURATED_IN_PICKER_ORDER: &[&str] = &[
    "twitch.support.subscriber",
    "twitch.support.resubscriber",
    "twitch.support.gift_sub",
    "twitch.support.cheer",
    "donation.received",
    "twitch.channel.raid_received",
    "twitch.channel.follow",
    "twitch.channel_points.redemption",
];

const UNCURATED: &str = "stub.uncurated";
const STUB_LABEL: &str = "Something happened";

struct Retuned {
    feed: ContentFeed,
    draws: bool,
}

impl OverlayKindDescriptor for Retuned {
    fn id(&self) -> &str {
        "overlay.retuned"
    }

    fn label(&self) -> forge_types::MessageCode {
        AlertOverlayKind.label()
    }

    fn summary(&self) -> forge_types::MessageCode {
        AlertOverlayKind.summary()
    }

    fn icon_name(&self) -> &str {
        AlertOverlayKind.icon_name()
    }

    fn delivery_disposition(&self) -> DeliveryDisposition {
        AlertOverlayKind.delivery_disposition()
    }

    fn content_feed(&self) -> ContentFeed {
        self.feed
    }

    fn order_sensitive(&self) -> bool {
        AlertOverlayKind.order_sensitive()
    }

    fn config_schema_version(&self) -> u32 {
        AlertOverlayKind.config_schema_version()
    }

    fn default_config(&self) -> OverlayConfig {
        AlertOverlayKind.default_config()
    }

    fn config_fields(&self) -> Vec<SectionedField> {
        AlertOverlayKind.config_fields()
    }

    fn page_assets(&self) -> PageAssets {
        AlertOverlayKind.page_assets()
    }

    fn preview(
        &self,
        config: &OverlayConfig,
        language: forge_types::NamesLanguage,
    ) -> PreviewComposition {
        AlertOverlayKind.preview(config, language)
    }

    fn has_visual_page(&self) -> bool {
        self.draws
    }
}

fn builtin_kinds() -> OverlayKindRegistry {
    let mut reg = OverlayKindRegistry::new();
    register_builtin_kinds(&mut reg).expect("the builtin overlay kinds register");
    reg
}

fn canonical(canonical: CanonicalVariable) -> TriggerVariable {
    TriggerVariable::canonical(canonical)
}

fn declared(name: &str, kind: VariantKind, synthesis: Option<SynthesisHint>) -> DeclaredVariable {
    DeclaredVariable {
        name: name.to_owned(),
        kind,
        synthesis,
    }
}

fn event_specific(
    name: &str,
    kind: VariantKind,
    synthesis: Option<SynthesisHint>,
) -> TriggerVariable {
    TriggerVariable {
        declared: declared(name, kind, synthesis),
        standing: VariableStanding::EventSpecific,
    }
}

fn legacy(name: &str, superseded_by: CanonicalVariable) -> TriggerVariable {
    TriggerVariable {
        declared: declared(name, VariantKind::String, Some(SynthesisHint::Message)),
        standing: VariableStanding::Legacy(superseded_by),
    }
}

fn lines(kind_id: &str, label: &str, variables: &[TriggerVariable]) -> (String, String) {
    let content = suggested_content(
        &AlertOverlayKind,
        &EventWiringTrigger {
            kind_id,
            label,
            variables,
        },
    );
    (text_at(&content, HEADLINE), text_at(&content, SUBLINE))
}

fn text_at(content: &OverlayConfig, key: &str) -> String {
    content
        .get(key)
        .and_then(Variant::as_str)
        .unwrap_or_else(|| panic!("the suggestion left {key} unfilled"))
        .to_owned()
}

fn chat_suggestion(variables: &[TriggerVariable]) -> OverlayConfig {
    let kinds = builtin_kinds();
    let chat = kinds.get(CHAT_KIND).expect("the chat kind ships");
    suggested_content(
        chat,
        &EventWiringTrigger {
            kind_id: UNCURATED,
            label: STUB_LABEL,
            variables,
        },
    )
}

fn name_of(variable: &TriggerVariable) -> &str {
    variable.declared.name.as_str()
}

fn principal(slot: ActorSlot) -> TriggerVariable {
    canonical(CanonicalVariable::actor(ActorRole::Principal, slot))
}

mod accepts {
    use super::*;

    #[test]
    fn requires_delivery_feed_and_visual_page() {
        let accepted: Vec<(ContentFeed, bool)> = [ContentFeed::Deliveries, ContentFeed::LatestSlot]
            .into_iter()
            .flat_map(|feed| [false, true].map(move |draws| (feed, draws)))
            .filter(|(feed, draws)| {
                accepts_event_wiring(&Retuned {
                    feed: *feed,
                    draws: *draws,
                })
            })
            .collect();

        assert_eq!(accepted, vec![(ContentFeed::Deliveries, true)]);
    }

    #[test]
    fn refuses_only_blank_and_latest() {
        let kinds = builtin_kinds();
        let refused: BTreeSet<&str> = kinds
            .all()
            .filter(|kind| !accepts_event_wiring(*kind))
            .map(OverlayKindDescriptor::id)
            .collect();

        assert_eq!(refused, BTreeSet::from([BLANK_KIND, LATEST_KIND]));
    }
}

mod suggestion {
    use super::*;

    fn tokens(names: &[&str]) -> Vec<TriggerVariable> {
        names
            .iter()
            .map(|name| match *name {
                "user_name" => principal(ActorSlot::Name),
                "user_id" => principal(ActorSlot::Id),
                "message" => canonical(CanonicalVariable::MessageText),
                "tier" => canonical(CanonicalVariable::SubTier),
                other => panic!("no fixture for {other}"),
            })
            .collect()
    }

    #[rstest]
    #[case::actor_and_detail(&["user_name", "message"], "%user_name%", "Something happened: %message_text%")]
    #[case::actor_only(&["user_name", "tier"], "%user_name%", STUB_LABEL)]
    #[case::detail_only(&["message"], STUB_LABEL, "%message_text%")]
    #[case::neither(&["user_id"], STUB_LABEL, STUB_LABEL)]
    fn derives_wording(#[case] variables: &[&str], #[case] headline: &str, #[case] subline: &str) {
        assert_eq!(
            lines(UNCURATED, STUB_LABEL, &tokens(variables)),
            (headline.to_owned(), subline.to_owned())
        );
    }

    #[rstest]
    #[case::no_synthesis_hint(event_specific("redeemed_at", VariantKind::Datetime, None))]
    #[case::actor_slot(principal(ActorSlot::Login))]
    #[case::legacy_twin(legacy("cheer_message", CanonicalVariable::MessageText))]
    fn skips_as_detail(#[case] skipped: TriggerVariable) {
        let detail = event_specific(
            "reward_title",
            VariantKind::String,
            Some(SynthesisHint::Message),
        );
        let variables = vec![principal(ActorSlot::Name), skipped, detail];

        assert_eq!(
            lines(UNCURATED, STUB_LABEL, &variables).1,
            format!("{STUB_LABEL}: %reward_title%")
        );
    }

    fn goal_suggestion() -> (OverlayConfig, OverlayConfig) {
        let kinds = builtin_kinds();
        let goal = kinds.get(GOAL_KIND).expect("the goal kind ships");
        let content = suggested_content(
            goal,
            &EventWiringTrigger {
                kind_id: UNCURATED,
                label: STUB_LABEL,
                variables: &[canonical(CanonicalVariable::MessageText)],
            },
        );
        (content, goal.look_defaults())
    }

    #[test]
    fn goal_uses_look_defaults_for_value_and_target() {
        let (content, defaults) = goal_suggestion();

        assert_eq!(
            [VALUE, TARGET].map(|key| content.get(key)),
            [VALUE, TARGET].map(|key| defaults.get(key)),
        );
    }

    #[test]
    fn goal_leaves_empty_label_unset() {
        assert!(!goal_suggestion().0.contains_key(LABEL));
    }

    #[rstest]
    #[case::headline(HEADLINE)]
    #[case::subline(SUBLINE)]
    fn goal_sets_no_line(#[case] key: &str) {
        assert!(!goal_suggestion().0.contains_key(key));
    }

    #[rstest]
    #[case::prefers_display_name(&[ActorSlot::Login, ActorSlot::Name], ActorSlot::Name)]
    #[case::falls_back_to_login(&[ActorSlot::Login], ActorSlot::Login)]
    fn chat_author_token(#[case] offered: &[ActorSlot], #[case] expected: ActorSlot) {
        let variables: Vec<TriggerVariable> = offered.iter().map(|slot| principal(*slot)).collect();

        assert_eq!(
            text_at(&chat_suggestion(&variables), AUTHOR),
            format!("%{}%", name_of(&principal(expected)))
        );
    }

    #[test]
    fn chat_author_absent_without_actor() {
        assert!(
            !chat_suggestion(&[canonical(CanonicalVariable::MessageText)]).contains_key(AUTHOR)
        );
    }

    #[test]
    fn chat_message_uses_message_token() {
        let message = canonical(CanonicalVariable::MessageText);

        assert_eq!(
            text_at(&chat_suggestion(std::slice::from_ref(&message)), MESSAGE),
            format!("%{}%", name_of(&message))
        );
    }

    #[rstest]
    #[case::without_message(vec![principal(ActorSlot::Name)])]
    #[case::without_variables(Vec::new())]
    fn chat_message_falls_back_to_label(#[case] variables: Vec<TriggerVariable>) {
        assert_eq!(text_at(&chat_suggestion(&variables), MESSAGE), STUB_LABEL);
    }
}

mod ordering {
    use super::*;

    #[rstest]
    #[case::shuffle_a([7, 0, 6, 1, 5, 2, 4, 3])]
    #[case::shuffle_b([3, 2, 4, 1, 5, 0, 6, 7])]
    fn lifts_curated_rows_first(#[case] shuffle: [usize; 8]) {
        let tail = ["zzz.last", "aaa.first", "mmm.middle"];
        let expected: Vec<String> = CURATED_IN_PICKER_ORDER
            .iter()
            .chain(tail.iter())
            .map(|id| (*id).to_owned())
            .collect();
        let mut offered: Vec<String> = shuffle
            .iter()
            .map(|index| CURATED_IN_PICKER_ORDER[*index].to_owned())
            .chain(tail.iter().map(|id| (*id).to_owned()))
            .collect();

        order_curated_first(&mut offered, |id| id.as_str());

        assert_eq!(offered, expected);
    }
}
