use forge_components::{
    ForgePalette, GlyphArt, GridPickerGroup, GridPickerItem, GridPickerItemState, GridScope,
    GridSection, Icon, tr,
};
use forge_registry::{TriggerCategory, TriggerKindDescriptor, TriggerRegistry};
use gpui::SharedString;
use std::collections::HashMap;

use crate::form_kit::kind_copy::{trigger_name, trigger_summary};
use crate::form_kit::trigger_platform::TriggerPlatform;

pub(crate) fn build_kind_groups(
    registry: &TriggerRegistry,
    palette: &ForgePalette,
) -> (Vec<GridPickerGroup>, HashMap<SharedString, String>) {
    let kinds: Vec<PickableKind<'_>> = registry
        .all()
        .map(|descriptor| PickableKind {
            platform: TriggerPlatform::from_kind_id(descriptor.id(), registry),
            subgroup: subgroup_of(descriptor.category()),
            name: trigger_name(descriptor),
            descriptor,
        })
        .collect();

    let mut groups: Vec<GridPickerGroup> = Vec::new();
    let mut picks: HashMap<SharedString, String> = HashMap::new();
    let sections = TriggerPlatform::ordered()
        .into_iter()
        .map(Some)
        .chain([None]);

    for platform in sections {
        let section = section_of(platform.as_ref(), palette);
        for category in CATEGORY_ORDER {
            let mut members: Vec<&PickableKind<'_>> = kinds
                .iter()
                .filter(|kind| kind.platform == platform && kind.subgroup == category)
                .collect();
            if members.is_empty() {
                continue;
            }
            members.sort_by(|a, b| {
                a.name
                    .cmp(&b.name)
                    .then_with(|| a.descriptor.id().cmp(b.descriptor.id()))
            });

            let mut items = Vec::with_capacity(members.len());
            for kind in members {
                let id = SharedString::from(format!("kind-{}", kind.descriptor.id()));
                picks.insert(id.clone(), kind.descriptor.id().to_owned());
                items.push(GridPickerItem {
                    id,
                    glyph: GlyphArt::Icon(Icon::from_name(kind.descriptor.icon_name())),
                    tint: section.dot_color,
                    name: kind.name.clone().into(),
                    desc: trigger_summary(kind.descriptor).into(),
                    state: GridPickerItemState::Normal,
                    keywords: kind.descriptor.search_text().to_owned().into(),
                    matches: None,
                });
            }
            groups.push(GridPickerGroup {
                label: category_label(category),
                dot_color: section.dot_color,
                scope: GridScope::Section(section.clone()),
                items,
            });
        }
    }

    (groups, picks)
}

struct PickableKind<'a> {
    platform: Option<TriggerPlatform>,
    subgroup: TriggerCategory,
    name: String,
    descriptor: &'a dyn TriggerKindDescriptor,
}

const OTHER_SECTION: &str = "other";

fn section_of(platform: Option<&TriggerPlatform>, palette: &ForgePalette) -> GridSection {
    match platform {
        Some(platform) => GridSection {
            key: platform.element_key().into(),
            label: platform.display().into(),
            dot_color: platform.dot(palette),
        },
        None => GridSection {
            key: OTHER_SECTION.into(),
            label: tr!("trigger_cat_other").into(),
            dot_color: palette.text_muted,
        },
    }
}

fn subgroup_of(category: TriggerCategory) -> TriggerCategory {
    match category {
        TriggerCategory::Integration => TriggerCategory::Ungrouped,
        other => other,
    }
}

const CATEGORY_ORDER: [TriggerCategory; 20] = [
    TriggerCategory::Chat,
    TriggerCategory::Subscriptions,
    TriggerCategory::Bits,
    TriggerCategory::Raids,
    TriggerCategory::ChannelPoints,
    TriggerCategory::Polls,
    TriggerCategory::Predictions,
    TriggerCategory::Hype,
    TriggerCategory::Charity,
    TriggerCategory::Donations,
    TriggerCategory::Goals,
    TriggerCategory::Clips,
    TriggerCategory::Streams,
    TriggerCategory::Users,
    TriggerCategory::Moderation,
    TriggerCategory::Integration,
    TriggerCategory::Timer,
    TriggerCategory::Server,
    TriggerCategory::Core,
    TriggerCategory::Ungrouped,
];

fn category_label(category: TriggerCategory) -> SharedString {
    match category {
        TriggerCategory::Chat => tr!("trigger_cat_chat"),
        TriggerCategory::Subscriptions => tr!("trigger_cat_subscriptions"),
        TriggerCategory::Bits => tr!("trigger_cat_bits"),
        TriggerCategory::Raids => tr!("trigger_cat_raids"),
        TriggerCategory::Moderation => tr!("trigger_cat_moderation"),
        TriggerCategory::ChannelPoints => tr!("trigger_cat_channel_points"),
        TriggerCategory::Polls => tr!("trigger_cat_polls"),
        TriggerCategory::Predictions => tr!("trigger_cat_predictions"),
        TriggerCategory::Hype => tr!("trigger_cat_hype"),
        TriggerCategory::Charity => tr!("trigger_cat_charity"),
        TriggerCategory::Donations => tr!("trigger_cat_donations"),
        TriggerCategory::Goals => tr!("trigger_cat_goals"),
        TriggerCategory::Clips => tr!("trigger_cat_clips"),
        TriggerCategory::Streams => tr!("trigger_cat_streams"),
        TriggerCategory::Users => tr!("trigger_cat_users"),
        TriggerCategory::Core => tr!("trigger_cat_core"),
        TriggerCategory::Server => tr!("triggers_create_cat_server"),
        TriggerCategory::Timer => tr!("triggers_create_cat_timer"),
        TriggerCategory::Ungrouped | TriggerCategory::Integration => tr!("trigger_cat_other"),
    }
    .into()
}

#[cfg(test)]
mod tests {
    use gpui::Rgba;

    use super::*;
    use crate::form_kit::trigger_platform::platform_dot_color;

    fn stub_registry(kinds: &[(&str, TriggerCategory)]) -> TriggerRegistry {
        crate::test_support::trigger_registry(
            kinds
                .iter()
                .map(|(id, category)| {
                    crate::test_support::StubTrigger::new(
                        id,
                        id,
                        *category,
                        crate::test_support::Declares::Nothing,
                    )
                })
                .collect(),
        )
    }

    fn sectioned(registry: &TriggerRegistry) -> Vec<(String, String, Vec<String>)> {
        let (groups, _) = build_kind_groups(registry, &forge_components::FORGE_DEFAULT);
        groups
            .into_iter()
            .map(|group| {
                (
                    group.scope.name().unwrap_or_default().to_owned(),
                    group.label.to_string(),
                    group.items.iter().map(|item| item.id.to_string()).collect(),
                )
            })
            .collect()
    }

    fn section_keys(registry: &TriggerRegistry) -> Vec<String> {
        let mut keys: Vec<String> = sectioned(registry)
            .into_iter()
            .map(|(key, _, _)| key)
            .collect();
        keys.dedup();
        keys
    }

    #[test]
    fn the_kind_picker_orders_platforms_first_then_built_in_sources_and_other_last() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let registry = stub_registry(&[
            ("stub.loose", TriggerCategory::Chat),
            ("core.startup", TriggerCategory::Core),
            ("script.exec", TriggerCategory::Core),
            ("timer.tick", TriggerCategory::Timer),
            ("donation.received", TriggerCategory::Donations),
            ("obs.scene_changed", TriggerCategory::Integration),
            ("kick.chat", TriggerCategory::Chat),
            ("youtube.chat", TriggerCategory::Chat),
            ("twitch.chat", TriggerCategory::Chat),
        ]);

        assert_eq!(
            section_keys(&registry),
            [
                "twitch", "youtube", "kick", "obs", "donation", "timer", "script", "core", "other",
            ]
        );
    }

    #[test]
    fn the_kind_picker_orders_the_groups_inside_a_section_by_the_canonical_category_order() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let registry = stub_registry(&[
            ("twitch.ban", TriggerCategory::Moderation),
            ("twitch.raid", TriggerCategory::Raids),
            ("twitch.chat", TriggerCategory::Chat),
        ]);

        let firsts: Vec<String> = sectioned(&registry)
            .into_iter()
            .map(|(_, _, ids)| ids[0].clone())
            .collect();

        assert_eq!(
            firsts,
            ["kind-twitch.chat", "kind-twitch.raid", "kind-twitch.ban"]
        );
    }

    #[test]
    fn subscription_kinds_of_different_platforms_land_in_different_sections() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let registry = stub_registry(&[
            ("kick.sub", TriggerCategory::Subscriptions),
            ("youtube.sub", TriggerCategory::Subscriptions),
            ("twitch.sub", TriggerCategory::Subscriptions),
        ]);

        let placed: Vec<(String, Vec<String>)> = sectioned(&registry)
            .into_iter()
            .map(|(key, _, ids)| (key, ids))
            .collect();

        assert_eq!(
            placed,
            [
                ("twitch", "kind-twitch.sub"),
                ("youtube", "kind-youtube.sub"),
                ("kick", "kind-kick.sub"),
            ]
            .map(|(key, id)| (key.to_owned(), vec![id.to_owned()]))
        );
    }

    #[test]
    fn integration_kinds_share_the_other_subgroup_of_their_section() {
        crate::app::i18n::install_language(forge_storage::Language::En);
        let registry = stub_registry(&[
            ("obs.b_loose", TriggerCategory::Ungrouped),
            ("obs.a_owned", TriggerCategory::Integration),
        ]);

        assert_eq!(
            sectioned(&registry),
            [(
                "obs".to_owned(),
                "Other".to_owned(),
                vec!["kind-obs.a_owned".to_owned(), "kind-obs.b_loose".to_owned()],
            )]
        );
    }

    #[test]
    fn kind_cards_are_tinted_with_their_platform_color() {
        let registry = stub_registry(&[
            ("kick.chat", TriggerCategory::Chat),
            ("twitch.chat", TriggerCategory::Chat),
        ]);
        let palette = forge_components::FORGE_DEFAULT;
        let expected =
            ["twitch.chat", "kick.chat"].map(|id| platform_dot_color(id, &registry, &palette));
        assert_ne!(expected[0], expected[1]);

        let (groups, _) = build_kind_groups(&registry, &palette);
        let tints: Vec<Rgba> = groups
            .iter()
            .flat_map(|group| group.items.iter().map(|item| item.tint))
            .collect();

        assert_eq!(tints, expected);
    }

    #[test]
    fn every_registered_trigger_kind_can_be_picked_when_creating_a_trigger() {
        let mut registry = forge_registry::TriggerRegistry::new();
        forge_runtime::register_core_triggers(&mut registry).unwrap();
        forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
        forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
        forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
        forge_obs::register_obs_triggers(&mut registry).unwrap();
        forge_vtube::register_vtube_triggers(&mut registry).unwrap();
        forge_midi::register_midi_triggers(&mut registry).unwrap();
        forge_monobank::register_monobank_triggers(&mut registry).unwrap();

        let (_, picks) = build_kind_groups(&registry, &forge_components::FORGE_DEFAULT);

        let unreachable: Vec<&str> = registry
            .all()
            .map(|descriptor| descriptor.id())
            .filter(|id| !picks.values().any(|picked| picked == id))
            .collect();
        assert_eq!(unreachable, Vec::<&str>::new());
    }

    fn successor(category: TriggerCategory) -> Option<TriggerCategory> {
        use TriggerCategory as C;
        match category {
            C::Chat => Some(C::Subscriptions),
            C::Subscriptions => Some(C::Bits),
            C::Bits => Some(C::Raids),
            C::Raids => Some(C::Moderation),
            C::Moderation => Some(C::ChannelPoints),
            C::ChannelPoints => Some(C::Polls),
            C::Polls => Some(C::Predictions),
            C::Predictions => Some(C::Hype),
            C::Hype => Some(C::Charity),
            C::Charity => Some(C::Donations),
            C::Donations => Some(C::Goals),
            C::Goals => Some(C::Clips),
            C::Clips => Some(C::Streams),
            C::Streams => Some(C::Users),
            C::Users => Some(C::Integration),
            C::Integration => Some(C::Core),
            C::Core => Some(C::Server),
            C::Server => Some(C::Timer),
            C::Timer => Some(C::Ungrouped),
            C::Ungrouped => None,
        }
    }

    #[test]
    fn every_trigger_category_has_a_place_in_the_kind_picker() {
        let every_category: Vec<TriggerCategory> =
            std::iter::successors(Some(TriggerCategory::Chat), |c| successor(*c)).collect();

        let missing: Vec<TriggerCategory> = every_category
            .iter()
            .copied()
            .filter(|category| !CATEGORY_ORDER.contains(category))
            .collect();

        assert_eq!(
            (missing, CATEGORY_ORDER.len()),
            (Vec::new(), every_category.len())
        );
    }
}
